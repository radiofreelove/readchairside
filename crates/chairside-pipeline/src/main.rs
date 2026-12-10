#![forbid(unsafe_code)]

use std::process::ExitCode;
use std::sync::Arc;

use chairside_pipeline::error::PipelineError;
use chairside_pipeline::http::{
    BoxFuture, HttpTransport, ReqwestSsrfTransport, Sleeper, TokioSleeper,
};
use chairside_pipeline::ingest::{AdapterContext, IngestOptions, run_ingest};
use chairside_pipeline::prompt::CandidatePromptInput;
use chairside_pipeline::retractions::{
    DEFAULT_RETRACTION_BATCH_SIZE, RetractionOptions, run_check_retractions,
};
use chairside_pipeline::sources::default_verified_source_registry;
use chairside_pipeline::supabase::{
    InsertOptions, SupabaseConfig, SupabaseRestClient, SupabaseStore,
};
use chairside_pipeline::vet::{
    DEFAULT_VET_BATCH_SIZE, HttpScienceEditorModelCaller, LlmConfig, LlmError, ModelCaller,
    VetCandidateRow, VetOptions, run_vet,
};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CliCommand {
    Ingest,
    Vet,
    CheckRetractions,
    All,
}

#[derive(Debug, Clone)]
struct CliArgs {
    command: CliCommand,
    dry_run: bool,
    batch_size: Option<usize>,
    requeue_vet_failed: bool,
    requeue_max_age_days: u32,
    help: bool,
}

fn usage_text() -> &'static str {
    "Usage:
  chairside-pipeline ingest [--dry-run]
  chairside-pipeline vet [--batch-size 12] [--dry-run] [--requeue-vet-failed] [--requeue-max-age-days 30]
  chairside-pipeline check-retractions [--batch-size 400] [--dry-run]
  chairside-pipeline all [--batch-size 12] [--dry-run]"
}

fn parse_cli_args(raw_args: &[String]) -> Result<CliArgs, PipelineError> {
    if raw_args.is_empty() {
        return Err(PipelineError::CliUsage(format!(
            "missing subcommand\n\n{}",
            usage_text()
        )));
    }

    if raw_args
        .iter()
        .any(|a| a == "--help" || a == "-h" || a == "help")
    {
        return Ok(CliArgs {
            command: CliCommand::Ingest,
            dry_run: true,
            batch_size: None,
            requeue_vet_failed: false,
            requeue_max_age_days: 30,
            help: true,
        });
    }

    let command = match raw_args[0].as_str() {
        "ingest" => CliCommand::Ingest,
        "vet" => CliCommand::Vet,
        "check-retractions" | "retractions" => CliCommand::CheckRetractions,
        "all" => CliCommand::All,
        other => {
            return Err(PipelineError::CliUsage(format!(
                "unknown subcommand '{other}'\n\n{}",
                usage_text()
            )));
        }
    };

    let mut dry_run = false;
    let mut batch_size: Option<usize> = None;
    let mut requeue_vet_failed = false;
    let mut requeue_max_age_days: u32 = 30;

    let mut idx = 1usize;
    while idx < raw_args.len() {
        let arg = raw_args[idx].as_str();
        if arg == "--dry-run" {
            dry_run = true;
            idx += 1;
        } else if arg == "--requeue-vet-failed" {
            requeue_vet_failed = true;
            idx += 1;
        } else if arg == "--batch-size" {
            let Some(val_str) = raw_args.get(idx + 1) else {
                return Err(PipelineError::CliUsage(String::from(
                    "--batch-size requires a positive integer value",
                )));
            };
            let parsed = val_str.parse::<usize>().map_err(|_| {
                PipelineError::CliUsage(format!("invalid --batch-size value: '{val_str}'"))
            })?;
            if parsed == 0 {
                return Err(PipelineError::CliUsage(String::from(
                    "--batch-size must be >= 1",
                )));
            }
            batch_size = Some(parsed);
            idx += 2;
        } else if let Some(val_str) = arg.strip_prefix("--batch-size=") {
            let parsed = val_str.parse::<usize>().map_err(|_| {
                PipelineError::CliUsage(format!("invalid --batch-size value: '{val_str}'"))
            })?;
            if parsed == 0 {
                return Err(PipelineError::CliUsage(String::from(
                    "--batch-size must be >= 1",
                )));
            }
            batch_size = Some(parsed);
            idx += 1;
        } else if arg == "--requeue-max-age-days" {
            let Some(val_str) = raw_args.get(idx + 1) else {
                return Err(PipelineError::CliUsage(String::from(
                    "--requeue-max-age-days requires an integer value",
                )));
            };
            requeue_max_age_days = val_str.parse::<u32>().map_err(|_| {
                PipelineError::CliUsage(format!(
                    "invalid --requeue-max-age-days value: '{val_str}'"
                ))
            })?;
            idx += 2;
        } else if let Some(val_str) = arg.strip_prefix("--requeue-max-age-days=") {
            requeue_max_age_days = val_str.parse::<u32>().map_err(|_| {
                PipelineError::CliUsage(format!(
                    "invalid --requeue-max-age-days value: '{val_str}'"
                ))
            })?;
            idx += 1;
        } else {
            return Err(PipelineError::CliUsage(format!(
                "unrecognized argument '{arg}'\n\n{}",
                usage_text()
            )));
        }
    }

    Ok(CliArgs {
        command,
        dry_run,
        batch_size,
        requeue_vet_failed,
        requeue_max_age_days,
        help: false,
    })
}

/// Read-only in-memory dry-run store used ONLY when `--dry-run` is invoked without Supabase
/// credentials configured in the environment.
struct UnconfiguredDryRunStore;

impl SupabaseStore for UnconfiguredDryRunStore {
    fn is_dry_run(&self) -> bool {
        true
    }

    fn select_raw<'a>(
        &'a self,
        table: &'a str,
        _query: &'a str,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        Box::pin(async move {
            if table == "sources" {
                let rows = default_verified_source_registry();
                return serde_json::to_value(rows).map_err(PipelineError::from);
            }
            Ok(Value::Array(Vec::new()))
        })
    }

    fn insert_raw<'a>(
        &'a self,
        _table: &'a str,
        _rows: Value,
        _options: InsertOptions,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        Box::pin(async { Ok(Value::Array(Vec::new())) })
    }

    fn upsert_raw<'a>(
        &'a self,
        _table: &'a str,
        _rows: Value,
        _on_conflict: &'a str,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        Box::pin(async { Ok(Value::Array(Vec::new())) })
    }

    fn update_raw<'a>(
        &'a self,
        _table: &'a str,
        _query: &'a str,
        _patch: Value,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        Box::pin(async { Ok(Value::Array(Vec::new())) })
    }

    fn rpc_raw<'a>(
        &'a self,
        _fn_name: &'a str,
        _args: Value,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        Box::pin(async { Ok(Value::Null) })
    }
}

struct MissingKeyDryRunModelCaller;

impl ModelCaller for MissingKeyDryRunModelCaller {
    fn call_model<'a>(
        &'a self,
        _candidate: &'a VetCandidateRow,
        _prompt_input: &'a CandidatePromptInput,
    ) -> BoxFuture<'a, Result<chairside_types::ScienceEditorOutput, LlmError>> {
        Box::pin(async {
            Err(LlmError::Config {
                status: 401,
                message: String::from(
                    "GEMINI_API_KEY (or LLM_API_KEY) must be configured to invoke Gemini on pending candidates",
                ),
            })
        })
    }
}

fn build_store(
    transport: Arc<dyn HttpTransport>,
    dry_run: bool,
) -> Result<Box<dyn SupabaseStore>, PipelineError> {
    match SupabaseConfig::from_env() {
        Ok(cfg) => {
            let client = SupabaseRestClient::new(cfg, transport, dry_run)?;
            Ok(Box::new(client))
        }
        Err(_err) if dry_run => {
            eprintln!(
                "::notice::SUPABASE_URL / SUPABASE_SERVICE_ROLE_KEY not set; running --dry-run against default verified source registry with zero DB writes."
            );
            Ok(Box::new(UnconfiguredDryRunStore))
        }
        Err(err) => Err(err),
    }
}

fn build_model_caller(
    transport: Arc<dyn HttpTransport>,
    sleeper: Arc<dyn Sleeper>,
    dry_run: bool,
) -> Result<Box<dyn ModelCaller>, PipelineError> {
    match LlmConfig::from_env() {
        Ok(cfg) => Ok(Box::new(HttpScienceEditorModelCaller {
            config: cfg,
            transport,
            sleeper,
            retry_delay_ms: 2_000,
        })),
        Err(_err) if dry_run => {
            eprintln!(
                "::notice::GEMINI_API_KEY / LLM_API_KEY not set in --dry-run mode; $0 deterministic checks will execute without live LLM calls."
            );
            Ok(Box::new(MissingKeyDryRunModelCaller))
        }
        Err(err) => Err(err),
    }
}

async fn execute_cli(args: CliArgs) -> Result<bool, PipelineError> {
    if args.help {
        println!("{}", usage_text());
        return Ok(false);
    }

    let transport: Arc<dyn HttpTransport> = Arc::new(ReqwestSsrfTransport::new()?);
    let sleeper: Arc<dyn Sleeper> = Arc::new(TokioSleeper);
    let store = build_store(Arc::clone(&transport), args.dry_run)?;

    match args.command {
        CliCommand::Ingest => {
            let ctx = AdapterContext::new(transport, sleeper);
            let report = run_ingest(
                Some(store.as_ref()),
                &ctx,
                &IngestOptions {
                    dry_run: args.dry_run,
                    ..IngestOptions::default()
                },
            )
            .await?;

            for err_entry in &report.source_errors {
                eprintln!(
                    "::warning::Source {} (consecutiveFailures={}) error: {}",
                    err_entry.source_name, err_entry.consecutive_failures, err_entry.error
                );
            }
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(report.should_fail_exit())
        }
        CliCommand::Vet => {
            let caller =
                build_model_caller(Arc::clone(&transport), Arc::clone(&sleeper), args.dry_run)?;
            let mut opts = VetOptions {
                batch_size: args.batch_size.unwrap_or(DEFAULT_VET_BATCH_SIZE),
                dry_run: args.dry_run,
                requeue_vet_failed: args.requeue_vet_failed,
                requeue_max_age_days: args.requeue_max_age_days,
                ..VetOptions::default()
            };
            if args.dry_run {
                opts.pace_delay_ms = 0;
            }
            let report = run_vet(
                store.as_ref(),
                transport.as_ref(),
                sleeper.as_ref(),
                caller.as_ref(),
                &opts,
            )
            .await?;

            if report.rate_limited_deferred > 0 {
                eprintln!(
                    "::warning::vet-candidates hit LLM 429 rate limit; deferred {} candidate(s) cleanly without strike penalty.",
                    report.rate_limited_deferred
                );
            }
            if report.upstream_deferred > 0 || report.transient_output_deferred > 0 {
                eprintln!(
                    "::warning::vet-candidates deferred {} upstream-error and {} transient-output candidate(s) without strike penalty.",
                    report.upstream_deferred, report.transient_output_deferred
                );
            }
            if let Some(ref cfg_err) = report.error {
                eprintln!("::error::vet-candidates systemic LLM config error: {cfg_err}");
            }
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(report.should_fail_exit())
        }
        CliCommand::CheckRetractions => {
            let opts = RetractionOptions {
                batch_size: args.batch_size.unwrap_or(DEFAULT_RETRACTION_BATCH_SIZE),
                dry_run: args.dry_run,
                ..RetractionOptions::default()
            };
            let report =
                run_check_retractions(store.as_ref(), transport, sleeper.as_ref(), &opts).await?;

            if report.should_fail_exit() {
                eprintln!(
                    "::error::check-retractions degraded: status={} fdaWithdrawnCount={} channelFailures={:?}",
                    report.status, report.fda_withdrawn_count, report.channel_failures
                );
            }
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(report.should_fail_exit())
        }
        CliCommand::All => {
            let ctx = AdapterContext::new(Arc::clone(&transport), Arc::clone(&sleeper));
            let ingest_report = run_ingest(
                Some(store.as_ref()),
                &ctx,
                &IngestOptions {
                    dry_run: args.dry_run,
                    ..IngestOptions::default()
                },
            )
            .await?;

            let caller =
                build_model_caller(Arc::clone(&transport), Arc::clone(&sleeper), args.dry_run)?;
            let mut vet_opts = VetOptions {
                batch_size: args.batch_size.unwrap_or(DEFAULT_VET_BATCH_SIZE),
                dry_run: args.dry_run,
                requeue_vet_failed: args.requeue_vet_failed,
                requeue_max_age_days: args.requeue_max_age_days,
                ..VetOptions::default()
            };
            if args.dry_run {
                vet_opts.pace_delay_ms = 0;
            }
            let vet_report = run_vet(
                store.as_ref(),
                transport.as_ref(),
                sleeper.as_ref(),
                caller.as_ref(),
                &vet_opts,
            )
            .await?;

            let ret_opts = RetractionOptions {
                batch_size: DEFAULT_RETRACTION_BATCH_SIZE,
                dry_run: args.dry_run,
                ..RetractionOptions::default()
            };
            let retraction_report =
                run_check_retractions(store.as_ref(), transport, sleeper.as_ref(), &ret_opts)
                    .await?;

            let should_fail = ingest_report.should_fail_exit()
                || vet_report.should_fail_exit()
                || retraction_report.should_fail_exit();

            let combined = json!({
                "status": if should_fail { "failed" } else { "ok" },
                "dryRun": args.dry_run,
                "ingest": ingest_report,
                "vet": vet_report,
                "checkRetractions": retraction_report,
            });
            println!("{}", serde_json::to_string_pretty(&combined)?);
            Ok(should_fail)
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    match parse_cli_args(&raw_args) {
        Ok(parsed) => match execute_cli(parsed).await {
            Ok(false) => ExitCode::SUCCESS,
            Ok(true) => ExitCode::FAILURE,
            Err(err) => {
                eprintln!("::error::{err}");
                ExitCode::FAILURE
            }
        },
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(2)
        }
    }
}
