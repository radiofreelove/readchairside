//! Editorial validation, clinical grounding context, Science Editor LLM schema,
//! and deterministic scoring models shared across pipeline, admin Worker, and validator.

use serde::{Deserialize, Serialize};

use crate::enums::{ApprovalPathway, CancerTag, EvidenceStage, Jurisdiction};
use crate::story::PublishedStory;

/// Word and optional sentence ceiling for an editorial prose field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldLimit {
    pub max_words: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_sentences: Option<usize>,
}

/// Complete field limit table mirrored to `/admin/` and enforced by `chairside-validator`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldLimits {
    pub badge: FieldLimit,
    pub headline: FieldLimit,
    pub layer1: FieldLimit,
    pub layer2: FieldLimit,
    pub study_context: FieldLimit,
}

/// Locked Chairside editorial word and sentence ceilings (`_shared/post_validator.ts`).
pub const DEFAULT_FIELD_LIMITS: FieldLimits = FieldLimits {
    badge: FieldLimit {
        max_words: 12,
        max_sentences: None,
    },
    headline: FieldLimit {
        max_words: 24,
        max_sentences: Some(1),
    },
    layer1: FieldLimit {
        max_words: 100,
        max_sentences: Some(4),
    },
    layer2: FieldLimit {
        max_words: 160,
        max_sentences: Some(6),
    },
    study_context: FieldLimit {
        max_words: 140,
        max_sentences: Some(5),
    },
};

/// Maximum word count permitted in a `correction_note`.
pub const MAX_CORRECTION_NOTE_WORDS: usize = 80;

/// Untrusted or human-edited story draft input submitted to `chairside-validator`.
///
/// Accepts both LLM field names (`layer1`, `layer2`) and database column names
/// (`why_it_matters`, `layer_two_body`), as well as raw string enum candidates so
/// `validate_draft` can report structured `*:invalid_enum:<value>` diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryDraftInput {
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub headline: Option<String>,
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
}

impl From<&PublishedStory> for StoryDraftInput {
    fn from(story: &PublishedStory) -> Self {
        Self {
            badge: Some(story.badge.clone()),
            headline: Some(story.headline.clone()),
            layer1: Some(story.why_it_matters.clone()),
            why_it_matters: None,
            layer2: Some(story.layer_two_body.clone()),
            layer_two_body: None,
            study_context: Some(story.study_context.clone()),
            primary_source_url: Some(story.primary_source_url.clone()),
            cancer_tag: Some(String::from(story.cancer_tag.as_str())),
            evidence_stage: Some(String::from(story.evidence_stage.as_str())),
            jurisdiction: Some(String::from(story.jurisdiction.as_str())),
            approval_pathway: Some(String::from(story.approval_pathway.as_str())),
            is_supportive_care: Some(story.is_supportive_care),
        }
    }
}

impl From<&ScienceEditorOutput> for StoryDraftInput {
    fn from(output: &ScienceEditorOutput) -> Self {
        Self {
            badge: Some(output.badge.clone()),
            headline: Some(output.headline.clone()),
            layer1: Some(output.layer1.clone()),
            why_it_matters: None,
            layer2: Some(output.layer2.clone()),
            layer_two_body: None,
            study_context: Some(output.study_context.clone()),
            primary_source_url: Some(output.primary_source_url.clone()),
            cancer_tag: Some(String::from(output.cancer_tag.as_str())),
            evidence_stage: Some(String::from(output.evidence_stage.as_str())),
            jurisdiction: Some(String::from(output.jurisdiction.as_str())),
            approval_pathway: Some(String::from(output.approval_pathway.as_str())),
            is_supportive_care: Some(output.is_supportive_care),
        }
    }
}

/// Normalized, URL-locked story draft produced by `validate_draft`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryDraft {
    pub badge: String,
    pub headline: String,
    pub layer1: String,
    pub layer2: String,
    pub study_context: String,
    pub primary_source_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancer_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_stage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jurisdiction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval_pathway: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_supportive_care: Option<bool>,
}

impl StoryDraft {
    /// Parses `cancer_tag` into a strongly typed [`CancerTag`] when valid.
    #[must_use]
    pub fn parsed_cancer_tag(&self) -> Option<CancerTag> {
        self.cancer_tag.as_deref().and_then(CancerTag::from_wire)
    }

    /// Parses `evidence_stage` into a strongly typed [`EvidenceStage`] when valid.
    #[must_use]
    pub fn parsed_evidence_stage(&self) -> Option<EvidenceStage> {
        self.evidence_stage
            .as_deref()
            .and_then(EvidenceStage::from_wire)
    }

    /// Parses `jurisdiction` into a strongly typed [`Jurisdiction`] when valid.
    #[must_use]
    pub fn parsed_jurisdiction(&self) -> Option<Jurisdiction> {
        self.jurisdiction
            .as_deref()
            .and_then(Jurisdiction::from_wire)
    }

    /// Parses `approval_pathway` into a strongly typed [`ApprovalPathway`] when valid.
    #[must_use]
    pub fn parsed_approval_pathway(&self) -> Option<ApprovalPathway> {
        self.approval_pathway
            .as_deref()
            .and_then(ApprovalPathway::from_wire)
    }
}

/// Combined clinical grounding corpus passed to `chairside-validator`, unifying
/// `vet-candidates` and `admin-stories` (`0273c97+` parity).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundingContext {
    /// Candidate or baseline study title.
    #[serde(default)]
    pub title: Option<String>,
    /// Candidate `raw_text` (`None`, empty, or `"[purged...]"` after 14-day TDM retention purge).
    #[serde(default)]
    pub raw_source_text: Option<String>,
    /// Authoritative `https://` source URL to which `primary_source_url` is locked verbatim.
    pub external_url: String,
    /// Optional ISO-8601 publication/fetch timestamp used to ground the publication year.
    #[serde(default)]
    pub published_at: Option<String>,
    /// Optional editor-supplied verification notes (`stories.editor_grounding_notes`).
    #[serde(default)]
    pub editor_grounding_notes: Option<String>,
    /// Optional public-domain ClinicalTrials.gov v2 summary stored on free-tier restricted drafts.
    #[serde(default)]
    pub ct_gov_grounding_text: Option<String>,
    /// Optional ClinicalTrials.gov v2 registered `primaryOutcomes` lines.
    #[serde(default)]
    pub registered_primary_outcomes: Vec<String>,
    /// Optional persisted story prose baseline used when `raw_candidates.raw_text` was purged after 14 days
    /// and no `ct_gov_grounding_text` corpus exists.
    #[serde(default)]
    pub persisted_story_baseline: Option<String>,
    /// When `true`, skips numeric grounding (used only for legacy stories with neither `raw_candidate_id`
    /// nor `ct_gov_grounding_text`, matching `admin-stories` `!hasSourceCorpus`).
    #[serde(default)]
    pub skip_number_grounding: bool,
}

impl GroundingContext {
    /// Constructs a grounding context from an authoritative URL and raw candidate text.
    #[must_use]
    pub fn new(external_url: impl Into<String>, raw_source_text: impl Into<String>) -> Self {
        Self {
            title: None,
            raw_source_text: Some(raw_source_text.into()),
            external_url: external_url.into(),
            published_at: None,
            editor_grounding_notes: None,
            ct_gov_grounding_text: None,
            registered_primary_outcomes: Vec::new(),
            persisted_story_baseline: None,
            skip_number_grounding: false,
        }
    }

    /// Constructs the exact `admin-stories` (`0273c97+`) grounding context for human edits,
    /// approvals, corrections, and quarantine rescues.
    ///
    /// Precedence matches `admin-stories/index.ts` `validateAndBuildStoryPatch`:
    /// 1. When `ct_gov_grounding_text` is non-empty, uses `ct_gov_grounding_text` instead of
    ///    withheld/purged `raw_candidate_text`.
    /// 2. Else when `has_raw_candidate` is `true` and `raw_candidate_text` is empty or starts with
    ///    `"[purged"`, falls back to `persisted_story_baseline`.
    /// 3. Else when neither `has_raw_candidate` nor `ct_gov_grounding_text` is present, sets
    ///    `skip_number_grounding = true`.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn for_admin_story(
        external_url: impl Into<String>,
        title: Option<String>,
        has_raw_candidate: bool,
        raw_candidate_text: Option<String>,
        published_at: Option<String>,
        editor_grounding_notes: Option<String>,
        ct_gov_grounding_text: Option<String>,
        registered_primary_outcomes: Vec<String>,
        persisted_story_baseline: Option<String>,
    ) -> Self {
        let clean_ct = ct_gov_grounding_text
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let has_source_corpus = has_raw_candidate || clean_ct.is_some();

        let clean_raw = if clean_ct.is_some() {
            None
        } else {
            raw_candidate_text
        };

        Self {
            title,
            raw_source_text: clean_raw,
            external_url: external_url.into(),
            published_at,
            editor_grounding_notes,
            ct_gov_grounding_text: clean_ct,
            registered_primary_outcomes,
            persisted_story_baseline,
            skip_number_grounding: !has_source_corpus,
        }
    }
}

/// Deterministic post-LLM and human-edit validation outcome (`_shared/post_validator.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationResult {
    pub valid: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub draft: StoryDraft,
}

/// Flat structured JSON output contract returned by the Science Editor model (`SCIENCE_EDITOR_JSON_SCHEMA`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScienceEditorOutput {
    pub headline: String,
    pub badge: String,
    pub layer1: String,
    pub layer2: String,
    pub study_context: String,
    pub primary_source_url: String,
    pub cancer_tag: CancerTag,
    pub evidence_stage: EvidenceStage,
    pub jurisdiction: Jurisdiction,
    pub approval_pathway: ApprovalPathway,
    pub is_supportive_care: bool,
    pub evidence_stage_score: u8,
    pub human_relevance_score: u8,
    pub readability_score: u8,
    pub constructive_hope_score: u8,
    pub hard_fail_triggered: bool,
    pub hard_fail_reasons: Vec<String>,
    pub reasoning: String,
}

/// Four-dimension rubric subscores (`0..=25` each) plus composite (`0..=100`), matching
/// `curation_audit_logs.raw_llm_json.{code_scores, model_self_scores}` wire format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorialSubscores {
    pub evidence_stage_score: u8,
    pub human_relevance_score: u8,
    pub readability_score: u8,
    pub constructive_hope_score: u8,
    pub composite_score: u8,
}

impl EditorialSubscores {
    /// Creates subscores and computes `composite_score` using saturating addition.
    #[must_use]
    pub const fn new(
        evidence_stage_score: u8,
        human_relevance_score: u8,
        readability_score: u8,
        constructive_hope_score: u8,
    ) -> Self {
        let composite_score = evidence_stage_score
            .saturating_add(human_relevance_score)
            .saturating_add(readability_score)
            .saturating_add(constructive_hope_score);
        Self {
            evidence_stage_score,
            human_relevance_score,
            readability_score,
            constructive_hope_score,
            composite_score,
        }
    }
}

/// Input bundle for deterministic clinical scoring (`_shared/editorial_scorer.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeterministicEvaluationInput {
    pub title: String,
    pub raw_text: String,
    pub external_url: String,
    pub model_output: ScienceEditorOutput,
    #[serde(default)]
    pub evidence_stage_hint: Option<EvidenceStage>,
    #[serde(default)]
    pub registered_primary_outcomes: Vec<String>,
}

/// Complete deterministic scoring, clamping, gate, and rationale audit result (`0273c97+`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorialScores {
    pub evidence_stage: EvidenceStage,
    pub evidence_stage_score: u8,
    pub human_relevance_score: u8,
    pub readability_score: u8,
    pub constructive_hope_score: u8,
    pub composite_score: u8,
    pub model_self_scores: EditorialSubscores,
    pub code_scores: EditorialSubscores,
    pub hard_fail_triggered: bool,
    pub hard_fail_reasons: Vec<String>,
    pub warnings: Vec<String>,
    pub passes_editorial_gate: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deterministic_audit_note: Option<String>,
    pub formatted_rationale: String,
}

impl EditorialScores {
    /// Returns the final clamped subscores as an [`EditorialSubscores`] value.
    #[must_use]
    pub const fn final_subscores(&self) -> EditorialSubscores {
        EditorialSubscores {
            evidence_stage_score: self.evidence_stage_score,
            human_relevance_score: self.human_relevance_score,
            readability_score: self.readability_score,
            constructive_hope_score: self.constructive_hope_score,
            composite_score: self.composite_score,
        }
    }

    /// Formats the complete audit log `reasoning` string, appending `[Post-validator defects: ...]`
    /// after any `[Deterministic audit: ...]` suffix when `validator_errors` is non-empty
    /// (`vet-candidates/index.ts` lines 1881-1890).
    #[must_use]
    pub fn format_rationale_with_defects(&self, validator_errors: &[String]) -> String {
        if validator_errors.is_empty() {
            return self.formatted_rationale.clone();
        }
        let defect_suffix = format!("[Post-validator defects: {}]", validator_errors.join("; "));
        if self.formatted_rationale.trim().is_empty() {
            defect_suffix
        } else {
            format!("{} {}", self.formatted_rationale.trim(), defect_suffix)
        }
    }

    /// Applies the clamped stage, clamped subscores, hard-fail reasons, and formatted rationale
    /// (including optional post-validator defects) back onto a [`ScienceEditorOutput`].
    #[must_use]
    pub fn apply_to_output(
        &self,
        output: &ScienceEditorOutput,
        validator_errors: &[String],
    ) -> ScienceEditorOutput {
        ScienceEditorOutput {
            headline: output.headline.clone(),
            badge: output.badge.clone(),
            layer1: output.layer1.clone(),
            layer2: output.layer2.clone(),
            study_context: output.study_context.clone(),
            primary_source_url: output.primary_source_url.clone(),
            cancer_tag: output.cancer_tag,
            evidence_stage: self.evidence_stage,
            jurisdiction: output.jurisdiction,
            approval_pathway: output.approval_pathway,
            is_supportive_care: output.is_supportive_care,
            evidence_stage_score: self.evidence_stage_score,
            human_relevance_score: self.human_relevance_score,
            readability_score: self.readability_score,
            constructive_hope_score: self.constructive_hope_score,
            hard_fail_triggered: self.hard_fail_triggered,
            hard_fail_reasons: self.hard_fail_reasons.clone(),
            reasoning: self.format_rationale_with_defects(validator_errors),
        }
    }
}
