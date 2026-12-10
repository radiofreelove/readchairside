//! Request/response wire models, edition capacity math, date/timestamp normalizers, and story
//! serialization for `/admin/app.js` (`0273c97` + `0008` parity).

use chrono::{DateTime, NaiveDate, SecondsFormat, TimeZone, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};

use crate::{DEFAULT_LIST_LIMIT, EDITION_CAP, MAX_LIST_LIMIT, SUPPORTIVE_CARE_RESERVE};

/// Tri-state field representation distinguishing omitted JSON properties (`Absent`),
/// explicit JSON `null` (`Null`), and provided values (`Value(T)`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PatchField<T> {
    #[default]
    Absent,
    Null,
    Value(T),
}

impl<T> PatchField<T> {
    /// Returns `true` when the key was present in the JSON payload (`Null` or `Value`).
    #[must_use]
    pub const fn is_present(&self) -> bool {
        !matches!(self, Self::Absent)
    }

    /// Borrows the inner value when `Self::Value`.
    #[must_use]
    pub const fn as_value(&self) -> Option<&T> {
        match self {
            Self::Value(v) => Some(v),
            Self::Absent | Self::Null => None,
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for PatchField<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let opt = Option::<T>::deserialize(deserializer)?;
        Ok(match opt {
            None => Self::Null,
            Some(v) => Self::Value(v),
        })
    }
}

/// Canonical editorial actions supported by `/api/admin/stories`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminAction {
    List,
    AuthStatus,
    SourcesHealth,
    Edit,
    SaveEdits,
    Approve,
    EditAndApprove,
    Reject,
    Archive,
    AddCorrection,
    RescueQuarantine,
    ConfirmRetraction,
    ClearRetractionFlag,
    DismissAllQuarantined,
    RequeueVetFailed,
}

impl AdminAction {
    /// Parses an action token from request JSON or query dispatch.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "list" => Some(Self::List),
            "auth_status" => Some(Self::AuthStatus),
            "sources_health" => Some(Self::SourcesHealth),
            "edit" => Some(Self::Edit),
            "save_edits" => Some(Self::SaveEdits),
            "approve" | "publish" => Some(Self::Approve),
            "edit_and_approve" => Some(Self::EditAndApprove),
            "reject" => Some(Self::Reject),
            "archive" | "unpublish" => Some(Self::Archive),
            "add_correction" => Some(Self::AddCorrection),
            "rescue_quarantine" => Some(Self::RescueQuarantine),
            "confirm_retraction" | "retract" => Some(Self::ConfirmRetraction),
            "clear_retraction_flag" => Some(Self::ClearRetractionFlag),
            "dismiss_all_quarantined" => Some(Self::DismissAllQuarantined),
            "requeue_vet_failed" => Some(Self::RequeueVetFailed),
            _ => None,
        }
    }

    /// Canonical wire action name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::AuthStatus => "auth_status",
            Self::SourcesHealth => "sources_health",
            Self::Edit => "edit",
            Self::SaveEdits => "save_edits",
            Self::Approve => "approve",
            Self::EditAndApprove => "edit_and_approve",
            Self::Reject => "reject",
            Self::Archive => "archive",
            Self::AddCorrection => "add_correction",
            Self::RescueQuarantine => "rescue_quarantine",
            Self::ConfirmRetraction => "confirm_retraction",
            Self::ClearRetractionFlag => "clear_retraction_flag",
            Self::DismissAllQuarantined => "dismiss_all_quarantined",
            Self::RequeueVetFailed => "requeue_vet_failed",
        }
    }

    /// Returns `true` for non-mutating read actions (`list`, `auth_status`, `sources_health`).
    #[must_use]
    pub const fn is_read_only(self) -> bool {
        matches!(self, Self::List | Self::AuthStatus | Self::SourcesHealth)
    }

    /// Returns `true` for bulk queue actions that strictly require `POST` (rejecting `PATCH` with `405`).
    #[must_use]
    pub const fn requires_post(self) -> bool {
        matches!(self, Self::DismissAllQuarantined | Self::RequeueVetFailed)
    }
}

/// Normalized status filter mapping UI tab filters to PostgREST predicates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusFilter {
    pub canonical: &'static str,
    pub postgrest_filter: &'static str,
}

/// Normalizes a `status` query/body filter string into canonical status and PostgREST predicate.
#[must_use]
pub fn normalize_status_filter(raw: Option<&str>) -> Option<StatusFilter> {
    let value = raw.unwrap_or("pending_review").trim();
    match value {
        "" | "pending_review" | "in_review" => Some(StatusFilter {
            canonical: "pending_review",
            postgrest_filter: "status=eq.in_review",
        }),
        "quarantined_auto" => Some(StatusFilter {
            canonical: "quarantined_auto",
            postgrest_filter: "status=eq.quarantined_auto",
        }),
        "published" => Some(StatusFilter {
            canonical: "published",
            postgrest_filter: "status=eq.published",
        }),
        "retraction_flagged" => Some(StatusFilter {
            canonical: "retraction_flagged",
            postgrest_filter: "retraction_status=eq.flagged",
        }),
        "retracted" => Some(StatusFilter {
            canonical: "retracted",
            postgrest_filter: "retraction_status=in.(retracted,withdrawn)",
        }),
        "rejected" | "rejected_human" => Some(StatusFilter {
            canonical: "rejected",
            postgrest_filter: "status=eq.rejected_human",
        }),
        "archived" => Some(StatusFilter {
            canonical: "archived",
            postgrest_filter: "status=eq.archived",
        }),
        "vet_failed" => Some(StatusFilter {
            canonical: "vet_failed",
            postgrest_filter: "status=eq.vet_failed",
        }),
        _ => None,
    }
}

/// Joined `public.raw_candidates` projection attached to admin story records.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawCandidateRow {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub raw_text: Option<String>,
    #[serde(default)]
    pub external_url: String,
    #[serde(default)]
    pub fetched_at: Option<String>,
    #[serde(default)]
    pub source_published_at: Option<String>,
    #[serde(default)]
    pub vet_attempts: Option<i32>,
    #[serde(default)]
    pub last_vet_error: Option<String>,
    #[serde(default)]
    pub extracted_ids: Option<Value>,
    #[serde(default)]
    pub license_tier: Option<String>,
    #[serde(default)]
    pub ingest_status: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
}

/// PostgREST foreign-key embed wrapper (`object` or `[object]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum JoinedRawCandidate {
    Single(Box<RawCandidateRow>),
    Many(Vec<RawCandidateRow>),
}

impl JoinedRawCandidate {
    /// Extracts the first joined [`RawCandidateRow`] when present.
    #[must_use]
    pub fn into_first(self) -> Option<RawCandidateRow> {
        match self {
            Self::Single(row) => Some(*row),
            Self::Many(rows) => rows.into_iter().next(),
        }
    }

    /// Borrows the first joined [`RawCandidateRow`] when present.
    #[must_use]
    pub fn as_first(&self) -> Option<&RawCandidateRow> {
        match self {
            Self::Single(row) => Some(row.as_ref()),
            Self::Many(rows) => rows.first(),
        }
    }
}

fn default_primary_source_label() -> String {
    String::from("Read the primary source")
}

/// Full `public.stories` database row (including internal editorial columns and optional joined `raw_candidates`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryRow {
    pub id: String,
    #[serde(default)]
    pub raw_candidate_id: Option<String>,
    pub badge: String,
    pub cancer_tag: String,
    pub headline: String,
    pub why_it_matters: String,
    pub layer_two_body: String,
    pub study_context: String,
    #[serde(default = "default_primary_source_label")]
    pub primary_source_label: String,
    pub primary_source_url: String,
    pub evidence_stage: String,
    pub status: String,
    #[serde(default)]
    pub nod_count: Option<i64>,
    #[serde(default)]
    pub published_at: Option<String>,
    pub source_name: String,
    #[serde(default)]
    pub edition_date: Option<String>,
    #[serde(default)]
    pub source_published_at: Option<String>,
    pub jurisdiction: String,
    pub approval_pathway: String,
    #[serde(default)]
    pub is_supportive_care: bool,
    #[serde(default)]
    pub reviewed_by: Option<String>,
    #[serde(default)]
    pub reviewed_at: Option<String>,
    #[serde(default)]
    pub archived_at: Option<String>,
    pub retraction_status: String,
    #[serde(default)]
    pub retraction_checked_at: Option<String>,
    #[serde(default)]
    pub correction_note: Option<String>,
    #[serde(default)]
    pub editor_grounding_notes: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default, skip_serializing)]
    pub raw_candidates: PatchField<JoinedRawCandidate>,
}

/// `public.curation_audit_logs` database row (`ai_vet` and `editorial_transition` events).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLogRow {
    #[serde(default)]
    pub story_id: Option<String>,
    #[serde(default)]
    pub raw_candidate_id: Option<String>,
    #[serde(default)]
    pub evidence_stage_score: i32,
    #[serde(default)]
    pub human_relevance_score: i32,
    #[serde(default)]
    pub readability_score: i32,
    #[serde(default)]
    pub constructive_hope_score: i32,
    #[serde(default)]
    pub composite_score: Option<i32>,
    #[serde(default)]
    pub hard_fail_triggered: bool,
    #[serde(default)]
    pub hard_fail_reasons: Vec<String>,
    #[serde(default)]
    pub validator_warnings: Vec<String>,
    #[serde(default)]
    pub raw_llm_json: Option<Value>,
    #[serde(default)]
    pub event_type: Option<String>,
    #[serde(default)]
    pub editorial_action: Option<String>,
    #[serde(default)]
    pub actor_user_id: Option<String>,
    #[serde(default)]
    pub audit_note: Option<String>,
    #[serde(default)]
    pub previous_status: Option<String>,
    #[serde(default)]
    pub new_status: Option<String>,
    #[serde(default)]
    pub previous_retraction_status: Option<String>,
    #[serde(default)]
    pub new_retraction_status: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
}

/// Aggregated source ingestion & vetting health record (`?view=sources_health`, migration `0008`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceHealthItem {
    pub id: String,
    pub name: String,
    pub source_kind: String,
    pub jurisdiction: String,
    pub requires_primary_doi: bool,
    pub is_active: bool,
    pub url: Option<String>,
    pub recent_candidates_7d: usize,
    pub recent_candidates_30d: usize,
    pub pending_vet_count: usize,
    pub vetted_pass_count: usize,
    pub vetted_fail_count: usize,
    pub vet_failed_count: usize,
    pub error_count: usize,
    pub last_fetched_at: Option<String>,
    pub last_attempted_at: Option<String>,
    pub last_fetch_status: Option<String>,
    pub last_fetch_error: Option<String>,
    pub consecutive_failures: i64,
    pub last_vet_error: Option<String>,
}

/// Minimal published-story projection used for edition cap (`6`) and `2`-slot supportive-care checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditionPublishedRow {
    pub id: String,
    #[serde(default)]
    pub is_supportive_care: bool,
    #[serde(default)]
    pub cancer_tag: Option<String>,
    #[serde(default)]
    pub retraction_status: Option<String>,
}

/// Daily edition quota breakdown returned in `editionQuota` (`camelCase` for `/admin/app.js`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditionQuota {
    pub edition_date: String,
    pub cap: usize,
    pub published_total: usize,
    pub published_supportive_care: usize,
    pub supportive_care_reserve_target: usize,
    pub supportive_in_review_count: usize,
    pub effective_supportive_reserve: usize,
    pub reserved_supportive_remaining: usize,
    pub general_slots_remaining: usize,
}

/// Outcome of [`check_edition_capacity`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditionCapacityCheck {
    pub allowed: bool,
    pub reason: Option<&'static str>,
    pub message: Option<String>,
    pub quota: EditionQuota,
}

/// Evaluates the daily 6-story edition cap and dynamic 2-slot supportive-care reservation
/// (`admin-stories/index.ts` `checkEditionCapacity` & `0005` `admin_transition_story` 1-to-1 parity).
#[must_use]
pub fn check_edition_capacity(
    edition_date: &str,
    story_id: &str,
    is_supportive_care: bool,
    published_today: &[EditionPublishedRow],
    supportive_in_review_count: usize,
) -> EditionCapacityCheck {
    let others: Vec<&EditionPublishedRow> = published_today
        .iter()
        .filter(|s| {
            if s.id == story_id {
                return false;
            }
            if let Some(ref ret) = s.retraction_status
                && ret != "clear"
            {
                return false;
            }
            true
        })
        .collect();

    let published_total = others.len();
    let published_supportive_care = others
        .iter()
        .filter(|s| s.is_supportive_care || s.cancer_tag.as_deref() == Some("Supportive Care"))
        .count();

    let remaining_slots = EDITION_CAP.saturating_sub(published_total);
    let needed_supportive = SUPPORTIVE_CARE_RESERVE.saturating_sub(published_supportive_care);
    let effective_supportive_reserve = remaining_slots
        .min(needed_supportive)
        .min(supportive_in_review_count);
    let reserved_supportive_remaining = effective_supportive_reserve;
    let general_slots_remaining = remaining_slots.saturating_sub(effective_supportive_reserve);

    let quota = EditionQuota {
        edition_date: edition_date.to_owned(),
        cap: EDITION_CAP,
        published_total,
        published_supportive_care,
        supportive_care_reserve_target: SUPPORTIVE_CARE_RESERVE,
        supportive_in_review_count,
        effective_supportive_reserve,
        reserved_supportive_remaining,
        general_slots_remaining,
    };

    if published_total >= EDITION_CAP {
        return EditionCapacityCheck {
            allowed: false,
            reason: Some("edition_cap_reached"),
            message: Some(format!(
                "Daily edition cap ({EDITION_CAP}) reached for {edition_date}. Archive an existing published story or schedule for another edition date."
            )),
            quota,
        };
    }

    if !is_supportive_care
        && remaining_slots <= effective_supportive_reserve
        && effective_supportive_reserve > 0
    {
        return EditionCapacityCheck {
            allowed: false,
            reason: Some("supportive_care_slots_reserved"),
            message: Some(format!(
                "Slot reserved for supportive-care story ({effective_supportive_reserve} supportive-care slot(s) reserved out of {remaining_slots} remaining for {edition_date})."
            )),
            quota,
        };
    }

    EditionCapacityCheck {
        allowed: true,
        reason: None,
        message: None,
        quota,
    }
}

/// Partial edits object submitted on `edit`, `save_edits`, `add_correction`, `edit_and_approve`, or `rescue_quarantine`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct AdminStoryEdits {
    #[serde(default)]
    pub headline: Option<String>,
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub layer1: Option<String>,
    #[serde(default)]
    pub why_it_matters: Option<String>,
    #[serde(default)]
    pub layer2: Option<String>,
    #[serde(default)]
    pub layer_two_body: Option<String>,
    #[serde(default)]
    pub study_context: Option<String>,
    #[serde(default)]
    pub primary_source_url: Option<String>,
    #[serde(default)]
    pub cancer_tag: Option<String>,
    #[serde(default)]
    pub evidence_stage: Option<String>,
    #[serde(default)]
    pub jurisdiction: Option<String>,
    #[serde(default)]
    pub approval_pathway: Option<String>,
    #[serde(default)]
    pub is_supportive_care: Option<bool>,
    #[serde(default)]
    pub correction_note: PatchField<Value>,
    #[serde(default)]
    pub edition_date: PatchField<Value>,
    #[serde(default)]
    pub source_name: PatchField<Value>,
    #[serde(default)]
    pub source_published_at: PatchField<Value>,
    #[serde(default)]
    pub editor_grounding_notes: PatchField<Value>,
    #[serde(default)]
    pub retraction_status: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
}

impl AdminStoryEdits {
    /// Returns `true` when at least one property was supplied inside `edits`.
    #[must_use]
    pub const fn has_any_field(&self) -> bool {
        self.headline.is_some()
            || self.badge.is_some()
            || self.layer1.is_some()
            || self.why_it_matters.is_some()
            || self.layer2.is_some()
            || self.layer_two_body.is_some()
            || self.study_context.is_some()
            || self.primary_source_url.is_some()
            || self.cancer_tag.is_some()
            || self.evidence_stage.is_some()
            || self.jurisdiction.is_some()
            || self.approval_pathway.is_some()
            || self.is_supportive_care.is_some()
            || self.correction_note.is_present()
            || self.edition_date.is_present()
            || self.source_name.is_present()
            || self.source_published_at.is_present()
            || self.editor_grounding_notes.is_present()
            || self.retraction_status.is_some()
            || self.status.is_some()
    }
}

/// Optional inner `payload` parameters (`0273c97` `payload` parameter contract compatibility).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct NestedActionPayload {
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default, alias = "max_age_days")]
    pub max_age_days: Option<Value>,
    #[serde(default, rename = "maxAgeDays")]
    pub max_age_days_camel: Option<Value>,
    #[serde(default, rename = "auditNote", alias = "audit_note")]
    pub audit_note: Option<String>,
}

/// Deserialized JSON body for `POST` and `PATCH` requests to `/api/admin/stories`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct AdminActionBody {
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub limit: Option<Value>,
    #[serde(default)]
    pub offset: Option<Value>,
    #[serde(default, rename = "storyId", alias = "story_id")]
    pub story_id: Option<String>,
    #[serde(default, rename = "editionDate", alias = "edition_date")]
    pub edition_date: PatchField<Value>,
    #[serde(default, rename = "maxAgeDays")]
    pub max_age_days_camel: Option<Value>,
    #[serde(default)]
    pub max_age_days: Option<Value>,
    #[serde(default)]
    pub expected_updated_at: Option<String>,
    #[serde(default, rename = "expectedUpdatedAt")]
    pub expected_updated_at_camel: Option<String>,
    #[serde(default)]
    pub edits: Option<AdminStoryEdits>,
    #[serde(default, rename = "correctionNote", alias = "correction_note")]
    pub correction_note: PatchField<Value>,
    #[serde(default, rename = "auditNote")]
    pub audit_note_camel: Option<String>,
    #[serde(default)]
    pub audit_note: Option<String>,
    #[serde(default, rename = "explicitRetractionResolution")]
    pub explicit_retraction_resolution_camel: Option<bool>,
    #[serde(default)]
    pub explicit_retraction_resolution: Option<bool>,
    #[serde(default, rename = "retractionOutcome")]
    pub retraction_outcome_camel: Option<String>,
    #[serde(default)]
    pub retraction_outcome: Option<String>,
    #[serde(default)]
    pub payload: Option<NestedActionPayload>,
}

impl AdminActionBody {
    /// Unwraps an outer `{ "payload": { ... } }` envelope if a caller nested the full body under `payload`.
    pub fn parse_from_raw_json(raw: &str) -> Result<Self, serde_json::Error> {
        let val: Value = serde_json::from_str(raw)?;
        if let Some(obj) = val.as_object()
            && obj.get("action").is_none()
            && let Some(inner) = obj.get("payload")
            && inner.is_object()
        {
            return serde_json::from_value(inner.clone());
        }
        serde_json::from_value(val)
    }

    /// Resolves `auditNote` / `audit_note` trimmed to non-empty text.
    #[must_use]
    pub fn resolved_audit_note(&self) -> Option<String> {
        self.audit_note_camel
            .as_deref()
            .or(self.audit_note.as_deref())
            .or_else(|| self.payload.as_ref().and_then(|p| p.audit_note.as_deref()))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    /// Resolves `expected_updated_at` / `expectedUpdatedAt` trimmed to non-empty text.
    #[must_use]
    pub fn resolved_expected_updated_at(&self) -> Option<String> {
        self.expected_updated_at
            .as_deref()
            .or(self.expected_updated_at_camel.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    /// Resolves `explicitRetractionResolution` / `explicit_retraction_resolution`.
    #[must_use]
    pub fn resolved_explicit_retraction_resolution(&self) -> bool {
        self.explicit_retraction_resolution_camel
            .or(self.explicit_retraction_resolution)
            .unwrap_or(false)
    }

    /// Resolves `maxAgeDays` / `max_age_days` (including nested `payload.maxAgeDays`), clamped to `1..=90` (default `30`).
    #[must_use]
    pub fn resolved_max_age_days(&self) -> u32 {
        let candidate = self
            .max_age_days_camel
            .as_ref()
            .or(self.max_age_days.as_ref())
            .or_else(|| {
                self.payload
                    .as_ref()
                    .and_then(|p| p.max_age_days_camel.as_ref().or(p.max_age_days.as_ref()))
            });

        let parsed = candidate.and_then(|v| {
            v.as_i64()
                .or_else(|| {
                    v.as_f64()
                        .filter(|f| f.is_finite())
                        .map(|f| f.round() as i64)
                })
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
        });

        match parsed {
            Some(n) if n > 0 => u32::try_from(n.clamp(1, 90)).unwrap_or(30),
            _ => 30,
        }
    }
}

/// Parameters forwarded to `public.admin_transition_story`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TransitionStoryParams {
    pub story_id: String,
    pub action: String,
    pub actor_user_id: String,
    pub expected_updated_at: String,
    pub edition_date: Option<String>,
    pub audit_note: Option<String>,
    pub explicit_retraction_resolution: bool,
    pub correction_note: Option<String>,
    pub retraction_outcome: String,
}

/// Paginated story list returned by the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListStoriesResult {
    pub stories: Vec<StoryRow>,
    pub has_more: bool,
}

/// Outcome of `dismiss_all_quarantined`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DismissQuarantinedResult {
    pub dismissed_count: usize,
    pub story_ids: Vec<String>,
}

/// Outcome of `requeue_vet_failed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequeueVetFailedResult {
    pub requeued_count: usize,
    pub candidate_ids: Vec<String>,
}

/// Serializes a [`StoryRow`], its latest `ai_vet` [`AuditLogRow`], joined [`RawCandidateRow`],
/// and recent `editorial_transition` logs into the exact JSON card object expected by `/admin/app.js`
/// (`0273c97` parity including `code_scores`, `model_self_scores`, and NULL `source_published_at` fallback).
#[must_use]
pub fn serialize_story_for_admin(
    story: &StoryRow,
    ai_audit: Option<&AuditLogRow>,
    raw_candidate: Option<&RawCandidateRow>,
    transitions: &[AuditLogRow],
) -> Value {
    let scores = ai_audit.map(|a| {
        json!({
            "evidence_stage": a.evidence_stage_score,
            "human_relevance": a.human_relevance_score,
            "readability": a.readability_score,
            "constructive_hope": a.constructive_hope_score,
        })
    });

    let composite_score = ai_audit.map(|a| {
        a.composite_score.unwrap_or(
            a.evidence_stage_score
                + a.human_relevance_score
                + a.readability_score
                + a.constructive_hope_score,
        )
    });

    let llm_obj = ai_audit
        .and_then(|a| a.raw_llm_json.as_ref())
        .and_then(Value::as_object);

    let code_scores = llm_obj
        .and_then(|o| o.get("code_scores"))
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or(Value::Null);

    let model_self_scores = llm_obj
        .and_then(|o| o.get("model_self_scores"))
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or(Value::Null);

    let reasoning = llm_obj
        .and_then(|o| o.get("reasoning"))
        .and_then(Value::as_str)
        .map(str::to_owned);

    // `0273c97` NULL `source_published_at` fallback parity: fall back to `raw_candidates.source_published_at`
    // whenever `stories.source_published_at` is NULL or blank.
    let effective_source_published_at = story
        .source_published_at
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            raw_candidate
                .and_then(|rc| rc.source_published_at.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        });

    let transition_views: Vec<Value> = transitions
        .iter()
        .take(5)
        .map(|t| {
            json!({
                "editorial_action": t.editorial_action,
                "actor_user_id": t.actor_user_id,
                "audit_note": t.audit_note,
                "previous_status": t.previous_status,
                "new_status": t.new_status,
                "previous_retraction_status": t.previous_retraction_status,
                "new_retraction_status": t.new_retraction_status,
                "created_at": t.created_at,
            })
        })
        .collect();

    let mut map = Map::new();
    map.insert(String::from("id"), json!(story.id));
    map.insert(
        String::from("raw_candidate_id"),
        json!(story.raw_candidate_id),
    );
    map.insert(String::from("badge"), json!(story.badge));
    map.insert(String::from("cancer_tag"), json!(story.cancer_tag));
    map.insert(String::from("headline"), json!(story.headline));
    map.insert(String::from("why_it_matters"), json!(story.why_it_matters));
    map.insert(String::from("layer_two_body"), json!(story.layer_two_body));
    map.insert(String::from("study_context"), json!(story.study_context));
    map.insert(
        String::from("primary_source_label"),
        json!(story.primary_source_label),
    );
    map.insert(
        String::from("primary_source_url"),
        json!(story.primary_source_url),
    );
    map.insert(String::from("evidence_stage"), json!(story.evidence_stage));
    map.insert(String::from("status"), json!(story.status));
    if let Some(nods) = story.nod_count {
        map.insert(String::from("nod_count"), json!(nods));
    }
    map.insert(String::from("published_at"), json!(story.published_at));
    map.insert(String::from("source_name"), json!(story.source_name));
    map.insert(String::from("edition_date"), json!(story.edition_date));
    map.insert(
        String::from("source_published_at"),
        json!(effective_source_published_at),
    );
    map.insert(String::from("jurisdiction"), json!(story.jurisdiction));
    map.insert(
        String::from("approval_pathway"),
        json!(story.approval_pathway),
    );
    map.insert(
        String::from("is_supportive_care"),
        json!(story.is_supportive_care),
    );
    map.insert(String::from("reviewed_by"), json!(story.reviewed_by));
    map.insert(String::from("reviewed_at"), json!(story.reviewed_at));
    map.insert(String::from("archived_at"), json!(story.archived_at));
    map.insert(
        String::from("retraction_status"),
        json!(story.retraction_status),
    );
    map.insert(
        String::from("retraction_checked_at"),
        json!(story.retraction_checked_at),
    );
    map.insert(
        String::from("correction_note"),
        json!(story.correction_note),
    );
    map.insert(
        String::from("editor_grounding_notes"),
        json!(story.editor_grounding_notes),
    );
    if let Some(ref created) = story.created_at {
        map.insert(String::from("created_at"), json!(created));
    }
    map.insert(String::from("updated_at"), json!(story.updated_at));
    map.insert(String::from("layer1"), json!(story.why_it_matters));
    map.insert(String::from("layer2"), json!(story.layer_two_body));
    map.insert(String::from("scores"), scores.unwrap_or(Value::Null));
    map.insert(String::from("composite_score"), json!(composite_score));
    map.insert(String::from("code_scores"), code_scores);
    map.insert(String::from("model_self_scores"), model_self_scores);
    map.insert(
        String::from("hard_fail_triggered"),
        json!(ai_audit.is_some_and(|a| a.hard_fail_triggered)),
    );
    map.insert(
        String::from("hard_fail_reasons"),
        json!(ai_audit.map_or(&[][..], |a| a.hard_fail_reasons.as_slice())),
    );
    map.insert(
        String::from("validator_warnings"),
        json!(ai_audit.map_or(&[][..], |a| a.validator_warnings.as_slice())),
    );
    map.insert(String::from("reasoning"), json!(reasoning));
    map.insert(
        String::from("raw_source"),
        json!(raw_candidate.and_then(|rc| rc.raw_text.as_deref())),
    );
    map.insert(
        String::from("raw_title"),
        json!(raw_candidate.map(|rc| rc.title.as_str())),
    );
    map.insert(
        String::from("raw_external_url"),
        json!(raw_candidate.map(|rc| rc.external_url.as_str())),
    );
    map.insert(
        String::from("raw_fetched_at"),
        json!(raw_candidate.and_then(|rc| rc.fetched_at.as_deref())),
    );
    map.insert(
        String::from("raw_source_published_at"),
        json!(raw_candidate.and_then(|rc| rc.source_published_at.as_deref())),
    );
    map.insert(
        String::from("vet_attempts"),
        json!(raw_candidate.and_then(|rc| rc.vet_attempts).unwrap_or(0)),
    );
    map.insert(
        String::from("last_vet_error"),
        json!(raw_candidate.and_then(|rc| rc.last_vet_error.as_deref())),
    );
    map.insert(
        String::from("extracted_ids"),
        raw_candidate
            .and_then(|rc| rc.extracted_ids.clone())
            .unwrap_or(Value::Null),
    );
    map.insert(
        String::from("license_tier"),
        json!(raw_candidate.and_then(|rc| rc.license_tier.as_deref())),
    );
    map.insert(
        String::from("editorial_transitions"),
        Value::Array(transition_views),
    );

    Value::Object(map)
}

/// Compares optimistic-concurrency `updated_at` timestamps down to PostgreSQL microsecond precision.
#[must_use]
pub fn timestamps_match(expected: &str, actual: Option<&str>) -> bool {
    let Some(actual_str) = actual.filter(|s| !s.is_empty()) else {
        return true;
    };
    if expected == actual_str {
        return true;
    }
    let Ok(exp_dt) = DateTime::parse_from_rfc3339(expected) else {
        return false;
    };
    let Ok(act_dt) = DateTime::parse_from_rfc3339(actual_str) else {
        return false;
    };
    exp_dt.timestamp_micros() == act_dt.timestamp_micros()
}

/// Validates and normalizes an optional `YYYY-MM-DD` calendar date or ISO-8601 timestamp into
/// an ISO-8601 UTC millisecond timestamp (`YYYY-MM-DDTHH:MM:SS.sssZ`).
pub fn normalize_optional_timestamp(value: Option<&Value>) -> Result<Option<String>, String> {
    let Some(val) = value else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(raw_str) = val.as_str() else {
        return Err(String::from(
            "source_published_at must be an ISO date/timestamp string or null.",
        ));
    };
    let trimmed = raw_str.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() == 10
        && trimmed.as_bytes().get(4) == Some(&b'-')
        && trimmed.as_bytes().get(7) == Some(&b'-')
    {
        let date = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d")
            .map_err(|_| format!("Invalid source_published_at calendar date: {trimmed}"))?;
        let Some(naive_dt) = date.and_hms_opt(0, 0, 0) else {
            return Err(format!(
                "Invalid source_published_at calendar date: {trimmed}"
            ));
        };
        let utc_dt = Utc.from_utc_datetime(&naive_dt);
        return Ok(Some(utc_dt.to_rfc3339_opts(SecondsFormat::Millis, true)));
    }
    let parsed = DateTime::parse_from_rfc3339(trimmed)
        .map_err(|_| format!("Invalid source_published_at timestamp: {trimmed}"))?;
    Ok(Some(
        parsed
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true),
    ))
}

/// Validates and normalizes an optional `YYYY-MM-DD` edition date.
pub fn normalize_optional_date(value: Option<&Value>) -> Result<Option<String>, String> {
    let Some(val) = value else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(raw_str) = val.as_str() else {
        return Err(String::from("edition_date must be YYYY-MM-DD or null."));
    };
    let trimmed = raw_str.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() != 10
        || !trimmed.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return Err(String::from("editionDate must be formatted YYYY-MM-DD."));
    }
    let date = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d")
        .map_err(|_| format!("Invalid edition_date: {trimmed}"))?;
    if date.format("%Y-%m-%d").to_string() != trimmed {
        return Err(format!("Invalid edition_date: {trimmed}"));
    }
    Ok(Some(trimmed.to_owned()))
}

fn parse_strict_integer(val: &Value) -> Option<i64> {
    if let Some(i) = val.as_i64() {
        return Some(i);
    }
    if let Some(u) = val.as_u64() {
        return i64::try_from(u).ok();
    }
    if let Some(f) = val.as_f64() {
        if f.is_finite() && f.fract() == 0.0 && f >= (i64::MIN as f64) && f <= (i64::MAX as f64) {
            return Some(f as i64);
        }
        return None;
    }
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return None;
        }
        return trimmed.parse::<i64>().ok();
    }
    None
}

/// Parses and clamps `limit` (`1..=100`, default `50`) and `offset` (`>= 0`, default `0`).
pub fn parse_pagination(
    raw_limit: Option<&Value>,
    raw_offset: Option<&Value>,
) -> Result<(usize, usize), &'static str> {
    let mut limit = DEFAULT_LIST_LIMIT;
    if let Some(lim_val) = raw_limit
        && !lim_val.is_null()
        && lim_val.as_str() != Some("")
    {
        let parsed = parse_strict_integer(lim_val).ok_or("limit must be a positive integer.")?;
        if parsed < 1 {
            return Err("limit must be a positive integer.");
        }
        let as_usize = usize::try_from(parsed).unwrap_or(MAX_LIST_LIMIT);
        limit = as_usize.min(MAX_LIST_LIMIT);
    }

    let mut offset = 0usize;
    if let Some(off_val) = raw_offset
        && !off_val.is_null()
        && off_val.as_str() != Some("")
    {
        let parsed =
            parse_strict_integer(off_val).ok_or("offset must be a non-negative integer.")?;
        if parsed < 0 {
            return Err("offset must be a non-negative integer.");
        }
        offset = usize::try_from(parsed).map_err(|_| "offset must be a non-negative integer.")?;
    }

    Ok((limit, offset))
}
