//! Thin `workers-rs` (`wasm32-unknown-unknown`) adapter bridging Cloudflare Workers `#[event(fetch)]`,
//! `worker::Env` secrets, and `worker::Fetch` to the target-independent `chairside-admin-api` core.

use chairside_types::CANONICAL_PUBLIC_ORIGIN;
use chrono::{DateTime, Utc};
use worker::{
    Context, Env, Fetch, Headers, Method, Request, RequestInit, Response, Result as WorkerResult,
    event, wasm_bindgen::JsValue,
};

use crate::handler::{AdminRuntimeOptions, handle_request_with_transport};
use crate::http::{
    AdminHttpRequest, AdminHttpResponse, BoxFuture, HttpTransport, MAX_ADMIN_REQUEST_BODY_BYTES,
    OutboundHttpRequest, OutboundHttpResponse, TransportError,
};
use crate::supabase::SupabaseAdminConfig;

/// Stateless `worker::Fetch` implementation of [`HttpTransport`].
pub struct WorkerFetchTransport;

fn parse_worker_method(method: &str) -> Result<Method, TransportError> {
    match method.trim().to_ascii_uppercase().as_str() {
        "GET" => Ok(Method::Get),
        "POST" => Ok(Method::Post),
        "PATCH" => Ok(Method::Patch),
        "PUT" => Ok(Method::Put),
        "DELETE" => Ok(Method::Delete),
        "HEAD" => Ok(Method::Head),
        "OPTIONS" => Ok(Method::Options),
        other => Err(TransportError::InvalidRequest(format!(
            "unsupported outbound HTTP method: {other}"
        ))),
    }
}

impl HttpTransport for WorkerFetchTransport {
    fn send<'a>(
        &'a self,
        req: OutboundHttpRequest,
    ) -> BoxFuture<'a, Result<OutboundHttpResponse, TransportError>> {
        Box::pin(async move {
            let method = parse_worker_method(&req.method)?;
            let headers = Headers::new();
            for (k, v) in &req.headers {
                headers
                    .set(k, v)
                    .map_err(|err| TransportError::InvalidRequest(err.to_string()))?;
            }

            let mut init = RequestInit::new();
            init.with_method(method);
            init.with_headers(headers);
            if let Some(ref body_str) = req.body {
                init.with_body(Some(JsValue::from_str(body_str)));
            }

            let worker_req = Request::new_with_init(&req.url, &init)
                .map_err(|err| TransportError::InvalidRequest(err.to_string()))?;

            let mut worker_res = Fetch::Request(worker_req)
                .send()
                .await
                .map_err(|err| TransportError::Network(err.to_string()))?;

            let status = worker_res.status_code();
            let mut resp_headers = Vec::new();
            for (k, v) in worker_res.headers().entries() {
                resp_headers.push((k, v));
            }
            let body = worker_res
                .text()
                .await
                .map_err(|err| TransportError::Network(err.to_string()))?;

            Ok(OutboundHttpResponse {
                status,
                headers: resp_headers,
                body,
            })
        })
    }
}

fn read_env_secret_or_var(env: &Env, name: &str) -> Option<String> {
    env.secret(name)
        .map(|s| s.to_string())
        .or_else(|_| env.var(name).map(|v| v.to_string()))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn current_wasm_utc() -> DateTime<Utc> {
    let millis_f64 = js_sys::Date::now();
    let millis = if millis_f64.is_finite() && millis_f64 > 0.0 {
        millis_f64 as i64
    } else {
        0
    };
    DateTime::<Utc>::from_timestamp_millis(millis).unwrap_or_default()
}

fn to_worker_response(resp: AdminHttpResponse) -> WorkerResult<Response> {
    let headers = Headers::new();
    for (k, v) in &resp.headers {
        headers.set(k, v)?;
    }

    let base = match resp.body {
        Some(body) => Response::ok(body)?,
        None => Response::empty()?,
    };

    Ok(base.with_status(resp.status).with_headers(headers))
}

#[event(fetch)]
pub async fn fetch(mut req: Request, env: Env, _ctx: Context) -> WorkerResult<Response> {
    let method_str = req.method().to_string();
    let url_str = match req.url() {
        Ok(u) => u.to_string(),
        Err(_) => req.path(),
    };

    let mut inbound = AdminHttpRequest::new(method_str.as_str(), url_str);
    let mut declared_len: Option<usize> = None;
    for (k, v) in req.headers().entries() {
        if k.eq_ignore_ascii_case("content-length") {
            declared_len = v.trim().parse::<usize>().ok();
        }
        inbound = inbound.with_header(k, v);
    }

    if inbound.method.is_state_changing() {
        if declared_len.is_some_and(|len| len > MAX_ADMIN_REQUEST_BODY_BYTES) {
            let oversized = "x".repeat(MAX_ADMIN_REQUEST_BODY_BYTES + 1);
            inbound = inbound.with_body(oversized);
        } else {
            let bytes = req.bytes().await?;
            if bytes.len() > MAX_ADMIN_REQUEST_BODY_BYTES {
                let oversized = "x".repeat(MAX_ADMIN_REQUEST_BODY_BYTES + 1);
                inbound = inbound.with_body(oversized);
            } else if !bytes.is_empty() {
                let body_text = String::from_utf8_lossy(&bytes).into_owned();
                inbound = inbound.with_body(body_text);
            }
        }
    }

    let raw_supabase_url = read_env_secret_or_var(&env, "SUPABASE_URL").unwrap_or_default();
    let raw_service_role_key =
        read_env_secret_or_var(&env, "SUPABASE_SERVICE_ROLE_KEY").unwrap_or_default();
    let raw_anon_key = read_env_secret_or_var(&env, "SUPABASE_ANON_KEY");
    let config = SupabaseAdminConfig::new_https(
        &raw_supabase_url,
        &raw_service_role_key,
        raw_anon_key.as_deref(),
    );

    let allowed_origin = Some(
        read_env_secret_or_var(&env, "ADMIN_ALLOWED_ORIGIN")
            .unwrap_or_else(|| String::from(CANONICAL_PUBLIC_ORIGIN)),
    );
    let require_mfa = read_env_secret_or_var(&env, "ADMIN_REQUIRE_MFA")
        .is_none_or(|val| !val.eq_ignore_ascii_case("false"));

    let options = AdminRuntimeOptions {
        allowed_origin,
        require_mfa,
        now: current_wasm_utc(),
    };

    let transport = WorkerFetchTransport;
    let admin_resp = handle_request_with_transport(&inbound, config, &transport, &options).await;
    to_worker_response(admin_resp)
}
