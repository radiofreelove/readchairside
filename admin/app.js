"use strict";

// Chairside Clinical Review Workbench (The Editor).
//
// Security and clinical invariants:
// - Live mode authenticates against Supabase Auth (password, magic link with
//   ?redirect_to, or Cloudflare-Access-safe 6-digit email OTP code) + TOTP MFA
//   enrollment/challenge via user.factors from GET /auth/v1/user, with automatic
//   JWT refresh before expiry.
// - All editorial reads/writes route by default to same-origin /api/admin/stories
//   (chairside-admin-api Cloudflare Worker, configurable via /admin/config.js),
//   enforcing public.editor_allowlist, MFA aal2 on writes, chairside-validator
//   (with editor_grounding_notes), expected_updated_at optimistic concurrency,
//   and the atomic admin_transition_story PostgreSQL RPC.
// - Demo mode (?demo=1) runs strictly offline with an explicit
//   "DEMO MODE - NO CHANGES SAVED" banner across all 5 triage views.
// - Zero raw HTML sink assignments anywhere (DOM constructed exclusively via
//   createElement and textContent); every dynamic link validates https: and uses
//   rel="noopener noreferrer".

const CANCER_TAGS = [
  "Breast",
  "Lung",
  "Colorectal & GI",
  "Blood & Marrow",
  "Prostate",
  "Gynecologic",
  "Melanoma",
  "Kidney & Bladder",
  "Brain & CNS",
  "Head & Neck",
  "Sarcoma",
  "Other & Multi-Cancer",
  "Supportive Care"
];

const EVIDENCE_STAGES = [
  "fda_approval",
  "phase_3_trial",
  "phase_2_trial",
  "phase_1_trial",
  "real_world_outcomes",
  "supportive_care_guideline"
];

const JURISDICTIONS = [
  "US_FDA",
  "GLOBAL_TRIAL",
  "EU_EMA",
  "UK_MHRA",
  "HEALTH_CANADA"
];

const APPROVAL_PATHWAYS = [
  "regular",
  "accelerated",
  "not_applicable"
];

const DEFAULT_FIELD_LIMITS = {
  badge: { maxWords: 12 },
  headline: { maxWords: 24, maxSentences: 1 },
  layer1: { maxWords: 100, maxSentences: 4 },
  layer2: { maxWords: 160, maxSentences: 6 },
  study_context: { maxWords: 140, maxSentences: 5 }
};

const PAGE_LIMIT = 50;

const DEMO_STORIES = [
  {
    id: "demo-1",
    status: "in_review",
    retraction_status: "clear",
    updated_at: "2026-12-08T10:00:00.000Z",
    edition_date: "2026-12-08",
    source_name: "U.S. FDA Oncology Approvals",
    source_published_at: "2026-12-07T16:00:00.000Z",
    badge: "FDA Approval \u00B7 Melanoma",
    cancer_tag: "Melanoma",
    evidence_stage: "fda_approval",
    jurisdiction: "US_FDA",
    approval_pathway: "accelerated",
    is_supportive_care: false,
    headline: "FDA grants accelerated approval to lifileucel for advanced melanoma",
    why_it_matters:
      "Lifileucel gives adults whose melanoma grew after immunotherapy and targeted therapy a treatment made from their own tumor-infiltrating immune cells. In the study of 153 patients, 31.5% saw tumors shrink or disappear.",
    layer_two_body:
      "Doctors collect immune cells (T cells) from a tumor sample, grow them in a lab, and return them by intravenous infusion after short-course chemotherapy and interleukin-2. Treatment takes place at specialized centers with monitoring for fever, low blood counts, capillary leak syndrome, and heart or lung reactions.",
    study_context:
      "Study context and limits: Open-label Phase II C-144-01 study (NCT02360579), 153 patients, objective response rate 31.5% in 73 patients at the recommended dose. Because this accelerated approval relied on tumor response without a control group, confirmatory trials continue.",
    primary_source_label: "U.S. FDA summary",
    primary_source_url:
      "https://www.fda.gov/drugs/resources-information-approved-drugs/fda-grants-accelerated-approval-lifileucel-unresectable-or-metastatic-melanoma",
    raw_source:
      "FDA accelerated approval summary for lifileucel. Phase II study C-144-01 (NCT02360579), 153 patients, objective response rate 31.5 percent among 73 patients in Cohort 4 after prior therapy.",
    extracted_ids: { nct: "NCT02360579" },
    scores: { evidence_stage: 21, human_relevance: 20, readability: 22, constructive_hope: 19 },
    reasoning: "FDA accelerated approval with confirmed Phase II C-144-01 response rate (31.5%) and plain-English explanation of TIL infusion logistics.",
    hard_fail_reasons: [],
    validator_warnings: [],
    vet_attempts: 1,
    last_vet_error: null,
    editor_grounding_notes: "",
    correction_note: "",
    editorial_transitions: []
  },
  {
    id: "demo-2",
    status: "in_review",
    retraction_status: "clear",
    updated_at: "2026-12-08T10:05:00.000Z",
    edition_date: "2026-12-08",
    source_name: "PubMed Clinical Oncology",
    source_published_at: "2026-12-06T00:00:00.000Z",
    badge: "Phase III Trial \u00B7 Supportive Care",
    cancer_tag: "Supportive Care",
    evidence_stage: "phase_3_trial",
    jurisdiction: "GLOBAL_TRIAL",
    approval_pathway: "not_applicable",
    is_supportive_care: true,
    headline: "Cooling therapy during taxane chemotherapy reduced nerve symptoms in hands and feet",
    why_it_matters:
      "Nerve pain and numbness (peripheral neuropathy) from taxane chemotherapy can last for months. Cooling gloves and socks worn during infusion lowered moderate-to-severe nerve symptoms to 18% compared with 31% in controls.",
    layer_two_body:
      "Cooling narrows blood vessels in the hands and feet while intravenous chemotherapy peaks, reducing how much medicine reaches sensitive nerve endings. Nurses check skin comfort and circulation throughout each infusion session.",
    study_context:
      "Study context and limits: Phase III randomized study, 402 patients, moderate-to-severe neuropathy 18% compared with 31%. Results apply to taxane chemotherapy regimens and do not replace dose adjustments when symptoms emerge.",
    primary_source_label: "PubMed record",
    primary_source_url: "https://pubmed.ncbi.nlm.nih.gov/40201011/",
    raw_source:
      "Phase III study of cryocompression during taxane chemotherapy. 402 patients. Moderate to severe neuropathy 18 percent compared with 31 percent in the control group.",
    extracted_ids: { pmid: "40201011", doi: "10.1200/JCO.2025.40201011" },
    scores: { evidence_stage: 20, human_relevance: 24, readability: 21, constructive_hope: 22 },
    reasoning: "Directly actionable supportive-care Phase III trial with clear absolute risk reduction (18% vs 31%).",
    hard_fail_reasons: [],
    validator_warnings: [],
    vet_attempts: 1,
    last_vet_error: null,
    editor_grounding_notes: "",
    correction_note: "",
    editorial_transitions: []
  },
  {
    id: "demo-quar-1",
    status: "quarantined_auto",
    retraction_status: "clear",
    updated_at: "2026-12-08T09:15:00.000Z",
    edition_date: null,
    source_name: "PubMed Clinical Oncology",
    source_published_at: null,
    raw_source_published_at: "2026-12-05T00:00:00.000Z",
    badge: "Phase III Trial \u00B7 Breast Cancer",
    cancer_tag: "Breast",
    evidence_stage: "phase_3_trial",
    jurisdiction: "GLOBAL_TRIAL",
    approval_pathway: "not_applicable",
    is_supportive_care: false,
    headline: "Oral SERD therapy extends progression-free survival in ESR1-mutant breast cancer",
    why_it_matters:
      "For adults whose estrogen-receptor-positive breast cancer developed an ESR1 mutation after hormone therapy, switching to an oral SERD lowered progression risk by 38% and kept median progression-free survival at 5.6 months compared with 2.9 months on standard hormone therapy.",
    layer_two_body:
      "Selective estrogen receptor degraders (SERDs) are daily pills that break down mutated estrogen receptors driving tumor growth. Common side effects included mild nausea, joint aches, and fatigue, monitored during routine clinic follow-ups.",
    study_context:
      "Study context and limits: Phase III randomized trial NCT04975308, 442 patients, median progression-free survival 5.6 months vs 2.9 months (HR 0.62). Overall survival follow-up remains ongoing.",
    primary_source_label: "PubMed record",
    primary_source_url: "https://pubmed.ncbi.nlm.nih.gov/39990012/",
    raw_source:
      "Phase III trial NCT04975308 in ESR1-mutant ER-positive breast cancer (442 patients). Abstract notes HR 0.62 favoring oral SERD.",
    extracted_ids: { pmid: "39990012", nct: "NCT04975308", doi: "10.1056/NEJMoa2401122" },
    scores: { evidence_stage: 21, human_relevance: 20, readability: 18, constructive_hope: 19 },
    code_scores: {
      evidence_stage_score: 21,
      human_relevance_score: 20,
      readability_score: 18,
      constructive_hope_score: 19,
      composite_score: 78
    },
    model_self_scores: {
      evidence_stage_score: 23,
      human_relevance_score: 21,
      readability_score: 20,
      constructive_hope_score: 21,
      composite_score: 85
    },
    reasoning:
      "Auto-quarantined because full-paper median PFS figures (5.6 vs 2.9 months) were verified from the PDF supplement rather than the truncated RSS abstract. [Deterministic audit: scores clamped 85 -> 78]",
    hard_fail_reasons: [
      "number_not_grounded_in_source:5.6",
      "number_not_grounded_in_source:2.9"
    ],
    validator_warnings: [
      "Verify median PFS 5.6 vs 2.9 months in Editor Grounding Notes before rescuing to Pending Review."
    ],
    vet_attempts: 1,
    last_vet_error: "post_validator quarantined ungrounded figures 5.6 and 2.9",
    editor_grounding_notes: "Full paper Table 2 reports median PFS 5.6 months vs 2.9 months in ESR1-mutant subgroup.",
    correction_note: "",
    editorial_transitions: []
  },
  {
    id: "demo-flag-1",
    status: "published",
    retraction_status: "flagged",
    updated_at: "2026-12-08T08:30:00.000Z",
    edition_date: "2026-12-07",
    source_name: "PubMed Clinical Oncology",
    source_published_at: "2026-12-01T00:00:00.000Z",
    badge: "Phase II Trial \u00B7 Colorectal & GI",
    cancer_tag: "Colorectal & GI",
    evidence_stage: "phase_2_trial",
    jurisdiction: "GLOBAL_TRIAL",
    approval_pathway: "not_applicable",
    is_supportive_care: false,
    headline: "Neoadjuvant immunotherapy regimen evaluated in locally advanced rectal cancer",
    why_it_matters:
      "In this Phase II cohort of 84 patients with mismatch-repair-deficient rectal cancer, 71% achieved a complete clinical response without immediate surgery.",
    layer_two_body:
      "Infusions every three weeks aim to help immune cells clear rectal tumors before radiation or surgery. Patients undergo close MRI and endoscopy surveillance.",
    study_context:
      "Study context and limits: Single-arm Phase II trial NCT04165772, 84 patients, complete clinical response 71% at 12 months. Confirmatory long-term durability data are still pending.",
    primary_source_label: "PubMed record",
    primary_source_url: "https://pubmed.ncbi.nlm.nih.gov/38812244/",
    raw_source:
      "Phase II study NCT04165772 in dMMR rectal cancer. 84 patients, 71% complete clinical response at 12 months.",
    extracted_ids: { pmid: "38812244", nct: "NCT04165772", doi: "10.1056/NEJMoa2309901" },
    scores: { evidence_stage: 19, human_relevance: 21, readability: 21, constructive_hope: 20 },
    reasoning: "Retraction sweep detected a Crossref erratum/update notice on DOI 10.1056/NEJMoa2309901 requiring editor triage.",
    hard_fail_reasons: ["retraction_sweep:crossref_updated_by_notice"],
    validator_warnings: ["Confirm whether publisher notice is a minor erratum (safe to clear) or expression of concern/retraction."],
    vet_attempts: 1,
    last_vet_error: null,
    editor_grounding_notes: "",
    correction_note: "",
    editorial_transitions: []
  },
  {
    id: "demo-pub-1",
    status: "published",
    retraction_status: "clear",
    updated_at: "2026-12-08T07:00:00.000Z",
    edition_date: "2026-12-08",
    source_name: "PubMed Clinical Oncology",
    source_published_at: "2026-12-04T00:00:00.000Z",
    badge: "Phase III Trial \u00B7 Supportive Care",
    cancer_tag: "Supportive Care",
    evidence_stage: "phase_3_trial",
    jurisdiction: "GLOBAL_TRIAL",
    approval_pathway: "not_applicable",
    is_supportive_care: true,
    headline: "Low-dose 5 mg olanzapine reduced delayed nausea after cisplatin chemotherapy",
    why_it_matters:
      "In a randomized Phase III trial of 710 enrolled patients, adding a low 5 mg evening dose of olanzapine to standard three-drug anti-nausea medicine improved complete nausea control to 79% compared with 66% with placebo.",
    layer_two_body:
      "Olanzapine tablets taken on days 1 to 4 target multiple nausea signals that peak 24 to 120 hours after cisplatin infusion. Using 5 mg instead of 10 mg kept severe sleepiness rare while preserving symptom control.",
    study_context:
      "Study context and limits: Phase III double-blind J-FORCE trial, 705 evaluable patients (280/354 [79%] vs 231/351 [66%]; p < 0.0001). Applies to cisplatin solid-tumor regimens.",
    primary_source_label: "PubMed record",
    primary_source_url: "https://pubmed.ncbi.nlm.nih.gov/31838011/",
    raw_source:
      "J-FORCE randomized Phase III trial, 710 enrolled, 705 analyzed, delayed complete response 79% (280/354) vs 66% (231/351).",
    extracted_ids: { pmid: "31838011", doi: "10.1016/S1470-2045(19)30678-3" },
    scores: { evidence_stage: 23, human_relevance: 24, readability: 22, constructive_hope: 23 },
    reasoning: "Landmark randomized Phase III supportive-care trial with complete absolute counts and p-value.",
    hard_fail_reasons: [],
    validator_warnings: [],
    vet_attempts: 1,
    last_vet_error: null,
    editor_grounding_notes: "",
    correction_note: "",
    editorial_transitions: []
  }
];

const DEMO_SOURCES_HEALTH = [
  {
    id: "src-fda-oncology",
    name: "U.S. FDA Oncology Approvals",
    source_kind: "html",
    jurisdiction: "US_FDA",
    requires_primary_doi: false,
    is_active: true,
    url: "https://www.fda.gov/drugs/resources-information-approved-drugs/oncology-cancer-hematologic-malignancies-approval-notifications",
    recent_candidates_7d: 5,
    recent_candidates_30d: 18,
    pending_vet_count: 0,
    vetted_pass_count: 14,
    vetted_fail_count: 4,
    vet_failed_count: 0,
    error_count: 0,
    last_fetched_at: "2026-12-08T06:15:00.000Z",
    last_attempted_at: "2026-12-08T06:15:00.000Z",
    last_fetch_status: "ok",
    last_fetch_error: null,
    consecutive_failures: 0,
    last_vet_error: null
  },
  {
    id: "src-pubmed-onc",
    name: "PubMed Clinical Oncology",
    source_kind: "pubmed_query",
    jurisdiction: "GLOBAL_TRIAL",
    requires_primary_doi: true,
    is_active: true,
    url: "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/",
    recent_candidates_7d: 24,
    recent_candidates_30d: 92,
    pending_vet_count: 2,
    vetted_pass_count: 31,
    vetted_fail_count: 58,
    vet_failed_count: 1,
    error_count: 1,
    last_fetched_at: "2026-12-08T06:12:00.000Z",
    last_attempted_at: "2026-12-08T06:12:00.000Z",
    last_fetch_status: "ok",
    last_fetch_error: null,
    consecutive_failures: 0,
    last_vet_error: "Transient HTTP 429 on abstract enrichment (retried via Europe PMC)"
  }
];

const IS_DEMO = new URLSearchParams(window.location.search).get("demo") === "1";

const state = {
  tab: "pending_review",
  archiveFilter: "published",
  offset: 0,
  limit: PAGE_LIMIT,
  hasMore: false,
  stories: [],
  sourcesHealth: [],
  fieldLimits: { ...DEFAULT_FIELD_LIMITS },
  editedIds: new Set(),
  selectedId: null,
  previewLayer: "layer1",
  editionQuota: null,
  session: null,
  authStatus: null,
  mfaChallenge: null,
  mfaEnrollFactorId: null,
  refreshPromise: null,
  refreshTimer: null,
  pendingConfirm: null,
  busy: false
};

const DEFAULT_ADMIN_API_URL = "/api/admin/stories";

function getRuntimeConfig() {
  const cfg = window.__CHAIRSIDE_ADMIN_CONFIG__;
  return cfg && typeof cfg === "object" ? cfg : {};
}

function getMetaContent(name) {
  const el = document.querySelector('meta[name="' + name + '"]');
  return el ? (el.getAttribute("content") || "").trim() : "";
}

function safeAdminApiUrl(rawUrl) {
  if (!rawUrl || typeof rawUrl !== "string") return null;
  const trimmed = rawUrl.trim();
  if (!trimmed) return null;
  if (trimmed.startsWith("/") && !trimmed.startsWith("//")) {
    return trimmed.replace(/\/+$/, "") || "/";
  }
  try {
    const parsed = new URL(trimmed);
    const isLocalOverride =
      parsed.protocol === "http:" &&
      (parsed.hostname === "localhost" || parsed.hostname === "127.0.0.1");
    if ((parsed.protocol !== "https:" && !isLocalOverride) || !parsed.hostname) {
      return null;
    }
    return parsed.href.replace(/\/+$/, "");
  } catch {
    return null;
  }
}

function getAdminApiUrl() {
  const runtimeCfg = getRuntimeConfig();
  const inputEl = document.getElementById("admin-api-url");
  const inputVal = inputEl ? inputEl.value.trim() : "";
  const storedVal = window.sessionStorage.getItem("chairside_admin_api_url") || "";
  const runtimeVal =
    typeof runtimeCfg.adminApiUrl === "string" ? runtimeCfg.adminApiUrl.trim() : "";
  const metaVal = getMetaContent("chairside-admin-api-url");
  const candidate =
    storedVal || inputVal || runtimeVal || metaVal || DEFAULT_ADMIN_API_URL;
  return safeAdminApiUrl(candidate);
}

function getSupabaseConfig() {
  const runtimeCfg = getRuntimeConfig();
  const runtimeUrl =
    typeof runtimeCfg.supabaseUrl === "string" ? runtimeCfg.supabaseUrl.trim() : "";
  const runtimeAnonKey =
    typeof runtimeCfg.supabaseAnonKey === "string"
      ? runtimeCfg.supabaseAnonKey.trim()
      : "";
  const url =
    runtimeUrl ||
    getMetaContent("chairside-supabase-url") ||
    window.sessionStorage.getItem("chairside_supabase_url") ||
    document.getElementById("supabase-url").value.trim();
  const anonKey =
    runtimeAnonKey ||
    getMetaContent("chairside-supabase-anon-key") ||
    window.sessionStorage.getItem("chairside_supabase_anon_key") ||
    document.getElementById("supabase-anon-key").value.trim();
  return {
    url: url.replace(/\/+$/, ""),
    anonKey
  };
}

function saveSupabaseConfig(url, anonKey, adminApiUrl) {
  if (url) window.sessionStorage.setItem("chairside_supabase_url", url);
  if (anonKey) window.sessionStorage.setItem("chairside_supabase_anon_key", anonKey);
  if (typeof adminApiUrl === "string") {
    const cleaned = safeAdminApiUrl(adminApiUrl);
    if (cleaned && cleaned !== DEFAULT_ADMIN_API_URL) {
      window.sessionStorage.setItem("chairside_admin_api_url", cleaned);
    } else if (!adminApiUrl.trim() || cleaned === DEFAULT_ADMIN_API_URL) {
      window.sessionStorage.removeItem("chairside_admin_api_url");
    }
  }
}

function effectiveSourcePublishedAt(story) {
  if (!story || typeof story !== "object") return null;
  const primary =
    typeof story.source_published_at === "string" && story.source_published_at.trim()
      ? story.source_published_at.trim()
      : null;
  if (primary) return primary;
  const rawFallback =
    typeof story.raw_source_published_at === "string" &&
      story.raw_source_published_at.trim()
      ? story.raw_source_published_at.trim()
      : null;
  return rawFallback;
}

function normalizeStoryRecord(story) {
  if (!story || typeof story !== "object") return story;
  return {
    ...story,
    source_published_at: effectiveSourcePublishedAt(story)
  };
}

function formatSubscoresLine(label, sub) {
  if (!sub || typeof sub !== "object") return null;
  const ev = sub.evidence_stage_score ?? sub.evidence_stage;
  const rel = sub.human_relevance_score ?? sub.human_relevance;
  const rd = sub.readability_score ?? sub.readability;
  const hope = sub.constructive_hope_score ?? sub.constructive_hope;
  if (
    typeof ev !== "number" &&
    typeof rel !== "number" &&
    typeof rd !== "number" &&
    typeof hope !== "number"
  ) {
    return null;
  }
  const comp =
    typeof sub.composite_score === "number"
      ? sub.composite_score
      : Number(ev ?? 0) + Number(rel ?? 0) + Number(rd ?? 0) + Number(hope ?? 0);
  return (
    label +
    " " +
    comp +
    "/100 (E " +
    (ev ?? "–") +
    " · R " +
    (rel ?? "–") +
    " · Rd " +
    (rd ?? "–") +
    " · H " +
    (hope ?? "–") +
    ")"
  );
}

function extractDeterministicAuditNote(story) {
  if (!story || typeof story !== "object") return null;
  if (
    typeof story.deterministic_audit_note === "string" &&
    story.deterministic_audit_note.trim()
  ) {
    return story.deterministic_audit_note.trim();
  }
  if (typeof story.reasoning === "string") {
    const match = story.reasoning.match(/\[Deterministic audit:[^\]]+\]/);
    if (match) return match[0];
  }
  return null;
}

const EDITOR_SESSION_STORAGE_KEY = "chairside_editor_session_v1";

function saveStoredEditorSession(session) {
  if (IS_DEMO || !session || !session.access_token) return;
  try {
    window.sessionStorage.setItem(
      EDITOR_SESSION_STORAGE_KEY,
      JSON.stringify({
        access_token: session.access_token,
        refresh_token: session.refresh_token || null,
        expires_at: session.expires_at || null,
        aal: session.aal || "aal1"
      })
    );
  } catch {
    // Ignore sessionStorage errors.
  }
}

function clearStoredEditorSession() {
  try {
    window.sessionStorage.removeItem(EDITOR_SESSION_STORAGE_KEY);
  } catch {
    // Ignore sessionStorage errors.
  }
}

function loadStoredEditorSession() {
  try {
    const raw = window.sessionStorage.getItem(EDITOR_SESSION_STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (
      !parsed ||
      typeof parsed !== "object" ||
      typeof parsed.access_token !== "string" ||
      !parsed.access_token
    ) {
      clearStoredEditorSession();
      return null;
    }
    return {
      access_token: parsed.access_token,
      refresh_token:
        typeof parsed.refresh_token === "string" && parsed.refresh_token
          ? parsed.refresh_token
          : null,
      expires_at:
        typeof parsed.expires_at === "number" && Number.isFinite(parsed.expires_at)
          ? parsed.expires_at
          : null,
      aal: parsed.aal === "aal2" ? "aal2" : "aal1"
    };
  } catch {
    clearStoredEditorSession();
    return null;
  }
}

function safeHttpsUrl(rawUrl) {
  if (!rawUrl || typeof rawUrl !== "string") return null;
  try {
    const parsed = new URL(rawUrl.trim());
    if (parsed.protocol !== "https:" || !parsed.hostname) return null;
    return parsed.href;
  } catch {
    return null;
  }
}

function decodeJwtPayload(token) {
  if (!token || typeof token !== "string") return null;
  const parts = token.split(".");
  if (parts.length !== 3 || !parts[1]) return null;
  try {
    const normalized = parts[1].replace(/-/g, "+").replace(/_/g, "/");
    const padded = normalized.padEnd(
      normalized.length + ((4 - (normalized.length % 4)) % 4),
      "="
    );
    const binary = window.atob(padded);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) {
      bytes[i] = binary.charCodeAt(i);
    }
    const decoded = new TextDecoder().decode(bytes);
    const parsed = JSON.parse(decoded);
    return parsed && typeof parsed === "object" ? parsed : null;
  } catch {
    return null;
  }
}

function normalizeSession(raw, previousSession) {
  const accessToken = raw?.access_token || previousSession?.access_token || "";
  const claims = decodeJwtPayload(accessToken);
  const expMs = typeof claims?.exp === "number"
    ? claims.exp * 1000
    : (typeof raw?.expires_at === "number"
      ? (raw.expires_at > 1e12 ? raw.expires_at : raw.expires_at * 1000)
      : Date.now() + Number(raw?.expires_in || 3600) * 1000);
  const aal = claims?.aal === "aal2"
    ? "aal2"
    : (raw?.aal === "aal2" ? "aal2" : "aal1");

  const session = {
    access_token: accessToken,
    refresh_token: raw?.refresh_token || previousSession?.refresh_token || null,
    expires_at: expMs,
    aal,
    user: raw?.user || previousSession?.user || null
  };
  saveStoredEditorSession(session);
  return session;
}

function clearRefreshTimer() {
  if (state.refreshTimer) {
    window.clearTimeout(state.refreshTimer);
    state.refreshTimer = null;
  }
}

function scheduleTokenRefresh() {
  clearRefreshTimer();
  if (IS_DEMO || !state.session?.refresh_token || !state.session?.expires_at) {
    return;
  }
  const msUntilRefresh = Math.max(
    5000,
    state.session.expires_at - Date.now() - 90000
  );
  state.refreshTimer = window.setTimeout(() => {
    refreshAccessToken().catch(() => {
      showAuthPanel("Session expired. Sign in again.");
    });
  }, msUntilRefresh);
}

async function refreshAccessToken() {
  if (!state.session?.refresh_token) {
    throw new Error("No refresh token available.");
  }
  if (state.refreshPromise) {
    return await state.refreshPromise;
  }

  state.refreshPromise = (async () => {
    const data = await supabaseAuthRequest("/auth/v1/token?grant_type=refresh_token", {
      method: "POST",
      body: JSON.stringify({ refresh_token: state.session.refresh_token })
    });
    state.session = normalizeSession(data, state.session);
    saveStoredEditorSession(state.session);
    scheduleTokenRefresh();
    return state.session;
  })();

  try {
    return await state.refreshPromise;
  } finally {
    state.refreshPromise = null;
  }
}

async function ensureFreshSession() {
  if (!state.session?.access_token) {
    throw new Error("Missing active authenticated editor session.");
  }
  if (
    state.session.refresh_token &&
    state.session.expires_at &&
    Date.now() >= state.session.expires_at - 60000
  ) {
    try {
      await refreshAccessToken();
    } catch {
      showAuthPanel("Session expired. Please sign in again.");
      throw new Error("Session expired.");
    }
  }
}

function buildSourceLink(rawUrl, label) {
  const validHref = safeHttpsUrl(rawUrl);
  if (!validHref) {
    const blocked = document.createElement("span");
    blocked.className = "blocked-url";
    blocked.textContent = "Blocked unsafe source URL (HTTPS required)";
    return blocked;
  }
  const link = document.createElement("a");
  link.className = "source-link";
  link.href = validHref;
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  link.textContent = (label || "Primary source") + " \u2197";
  return link;
}

function cleanDoi(rawDoi) {
  if (!rawDoi || typeof rawDoi !== "string") return null;
  const trimmed = rawDoi.trim().replace(/^https?:\/\/(?:dx\.)?doi\.org\//i, "");
  const cleaned = trimmed.replace(/[.,;)\]]+$/, "");
  return /^10\.\d{4,9}\/\S+$/.test(cleaned) ? cleaned : null;
}

function extractClinicalIdentifiers(story) {
  const dois = new Set();
  const pmids = new Set();
  const ncts = new Set();

  const ids = story.extracted_ids && typeof story.extracted_ids === "object"
    ? story.extracted_ids
    : null;
  if (ids) {
    for (const val of [ids.doi, ...(Array.isArray(ids.dois) ? ids.dois : [])]) {
      const c = cleanDoi(val);
      if (c) dois.add(c);
    }
    for (const val of [ids.pmid, ...(Array.isArray(ids.pmids) ? ids.pmids : [])]) {
      if (val && /^\d{4,10}$/.test(String(val).trim())) {
        pmids.add(String(val).trim());
      }
    }
    for (const val of [
      ids.nct,
      ids.nct_id,
      ...(Array.isArray(ids.ncts) ? ids.ncts : [])
    ]) {
      if (val && /^NCT\d{8}$/i.test(String(val).trim())) {
        ncts.add(String(val).trim().toUpperCase());
      }
    }
  }

  const haystacks = [
    story.primary_source_url || "",
    story.study_context || "",
    story.raw_source || "",
    story.editor_grounding_notes || ""
  ];

  for (const text of haystacks) {
    if (!text) continue;
    const doiMatches = text.match(/10\.\d{4,9}\/[-._;()/:A-Za-z0-9]+/g) || [];
    for (const m of doiMatches) {
      const c = cleanDoi(m);
      if (c) dois.add(c);
    }
    const pubmedMatches = text.match(/pubmed\.ncbi\.nlm\.nih\.gov\/(\d{4,10})/gi) || [];
    for (const m of pubmedMatches) {
      const num = m.match(/(\d{4,10})/);
      if (num) pmids.add(num[1]);
    }
    const pmidMatches = text.match(/\bPMID[:\s]+(\d{4,10})\b/gi) || [];
    for (const m of pmidMatches) {
      const num = m.match(/(\d{4,10})/);
      if (num) pmids.add(num[1]);
    }
    const nctMatches = text.match(/\bNCT\d{8}\b/gi) || [];
    for (const m of nctMatches) {
      ncts.add(m.toUpperCase());
    }
  }

  return {
    dois: Array.from(dois),
    pmids: Array.from(pmids),
    ncts: Array.from(ncts)
  };
}

function buildIdentifierPillLink(labelText, rawUrl) {
  const validHref = safeHttpsUrl(rawUrl);
  if (!validHref) return null;
  const link = document.createElement("a");
  link.className = "id-link";
  link.href = validHref;
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  link.textContent = labelText + " \u2197";
  return link;
}

function countWords(text) {
  if (!text || typeof text !== "string") return 0;
  const tokens = text.trim().split(/\s+/).filter(Boolean);
  return tokens.length;
}

function countSentences(text) {
  if (!text || typeof text !== "string") return 0;
  const trimmed = text.trim();
  if (!trimmed) return 0;
  const masked = trimmed
    .replace(/(\d)\.(\d)/g, "$1\u0000$2")
    .replace(/\b(?:U\.S|e\.g|i\.e|et al|vs|Dr|Prof|St|No|Fig|approx)\./gi, (m) =>
      m.replace(/\./g, "\u0000")
    );
  const segments = masked
    .split(/[.!?]+(?:\s+|$)/)
    .map((s) => s.trim())
    .filter(Boolean);
  return Math.max(1, segments.length);
}

function mergeFieldLimits(serverLimits) {
  if (!serverLimits || typeof serverLimits !== "object") {
    return { ...DEFAULT_FIELD_LIMITS };
  }
  return {
    badge: serverLimits.badge || DEFAULT_FIELD_LIMITS.badge,
    headline: serverLimits.headline || DEFAULT_FIELD_LIMITS.headline,
    layer1: serverLimits.layer1 || DEFAULT_FIELD_LIMITS.layer1,
    layer2: serverLimits.layer2 || DEFAULT_FIELD_LIMITS.layer2,
    study_context: serverLimits.study_context || DEFAULT_FIELD_LIMITS.study_context
  };
}

function updateCounterElement(counterEl, controlEl, text, limitKey) {
  if (!counterEl) return;
  const words = countWords(text);
  const sentences = countSentences(text);

  if (limitKey === "correction_note") {
    counterEl.textContent = words + " words";
    counterEl.classList.remove("is-over-limit");
    controlEl.classList.remove("is-over-limit");
    return;
  }

  const rule = state.fieldLimits[limitKey];
  if (!rule) {
    counterEl.textContent = words + " words";
    return;
  }

  const parts = [words + "/" + rule.maxWords + " words"];
  let over = words > rule.maxWords;
  if (typeof rule.maxSentences === "number") {
    parts.push(sentences + "/" + rule.maxSentences + (rule.maxSentences === 1 ? " sentence" : " sentences"));
    if (sentences > rule.maxSentences) over = true;
  }
  counterEl.textContent = parts.join(" \u00B7 ") + (over ? " (Over limit)" : "");
  counterEl.classList.toggle("is-over-limit", over);
  controlEl.classList.toggle("is-over-limit", over);
}

function showNotice(message, tone) {
  const box = document.getElementById("workbench-notice");
  const textEl = document.getElementById("workbench-notice-text");
  if (!message) {
    box.hidden = true;
    textEl.textContent = "";
    box.className = "workbench-notice";
    return;
  }
  textEl.textContent = message;
  box.className = "workbench-notice" + (tone ? " is-" + tone : "");
  box.hidden = false;
}

function setAuthStatus(message) {
  document.getElementById("auth-status").textContent = message || "";
}

function compositeScore(story) {
  if (typeof story.composite_score === "number") return story.composite_score;
  const s = story.scores;
  if (!s) return null;
  return s.evidence_stage + s.human_relevance + s.readability + s.constructive_hope;
}

function autoGrow(textarea) {
  textarea.style.height = "auto";
  textarea.style.height = textarea.scrollHeight + "px";
}

function getVisibleStories() {
  if (IS_DEMO) {
    if (state.tab === "pending_review") {
      return state.stories
        .filter((s) => s.status === "in_review")
        .sort((a, b) => {
          const scoreA = compositeScore(a);
          const scoreB = compositeScore(b);
          if (typeof scoreA === "number" && typeof scoreB === "number") {
            if (scoreB !== scoreA) return scoreB - scoreA;
          } else if (typeof scoreA === "number") {
            return -1;
          } else if (typeof scoreB === "number") {
            return 1;
          }
          const dateA = a.created_at || a.updated_at || "";
          const dateB = b.created_at || b.updated_at || "";
          return dateB.localeCompare(dateA);
        });
    }
    if (state.tab === "quarantined_auto") {
      return state.stories.filter((s) => s.status === "quarantined_auto");
    }
    if (state.tab === "retraction_flagged") {
      return state.stories.filter((s) => s.retraction_status === "flagged");
    }
    if (state.tab === "published") {
      const targetStatus = state.archiveFilter === "rejected"
        ? "rejected_human"
        : state.archiveFilter;
      return state.stories.filter((s) => s.status === targetStatus);
    }
    return [];
  }
  return state.stories;
}

function getSelectedStory() {
  return getVisibleStories().find((s) => s.id === state.selectedId) || null;
}

function updateSelectedBarAndButtons() {
  const isSourcesTab = state.tab === "sources_health";
  const selected = isSourcesTab ? null : getSelectedStory();

  document.getElementById("action-bar").hidden = isSourcesTab;
  document.getElementById("preview-column").hidden = isSourcesTab;
  document.getElementById("workbench").classList.toggle("is-full-width", isSourcesTab);

  const pageIndicator = document.getElementById("page-indicator");
  const prevBtn = document.getElementById("btn-prev-page");
  const nextBtn = document.getElementById("btn-next-page");
  document.getElementById("pagination-controls").hidden = isSourcesTab;
  if (!isSourcesTab) {
    const pageNum = Math.floor(state.offset / state.limit) + 1;
    pageIndicator.textContent = "Page " + pageNum;
    prevBtn.disabled = state.busy || state.offset <= 0;
    nextBtn.disabled = state.busy || !state.hasMore;
  }

  if (isSourcesTab) return;

  const titleEl = document.getElementById("selected-title");
  titleEl.textContent = selected ? selected.headline : "None selected";

  document.getElementById("actions-pending_review").hidden = state.tab !== "pending_review";
  document.getElementById("actions-quarantined_auto").hidden = state.tab !== "quarantined_auto";
  document.getElementById("actions-retraction_flagged").hidden = state.tab !== "retraction_flagged";
  document.getElementById("actions-published").hidden = state.tab !== "published";

  const hasSelection = Boolean(selected) && !state.busy;
  const isEdited = Boolean(selected && state.editedIds.has(selected.id));

  document.getElementById("btn-save-draft").disabled = !hasSelection || !isEdited;
  document.getElementById("btn-reject").disabled = !hasSelection;
  const approveBtn = document.getElementById("btn-approve");
  approveBtn.disabled = !hasSelection;
  approveBtn.textContent = isEdited ? "Save & Approve" : "Approve";

  document.getElementById("btn-rescue-quarantine").disabled = !hasSelection;
  document.getElementById("btn-reject-quarantine").disabled = !hasSelection;
  document.getElementById("btn-dismiss-all-quarantine").disabled =
    state.tab !== "quarantined_auto" ||
    getVisibleStories().length === 0 ||
    state.busy;

  document.getElementById("btn-confirm-retraction").disabled = !hasSelection;
  document.getElementById("btn-clear-retraction").disabled = !hasSelection;

  document.getElementById("btn-save-correction").disabled = !hasSelection;
  document.getElementById("btn-archive").disabled = !hasSelection;
}

function renderMobilePreview() {
  const frame = document.getElementById("mobile-preview");
  frame.textContent = "";
  const story = getSelectedStory();

  if (!story) {
    const empty = document.createElement("p");
    empty.className = "preview-placeholder";
    empty.textContent =
      "Select a story card to preview how it appears in the infusion-chair reader.";
    frame.appendChild(empty);
    return;
  }

  const badge = document.createElement("p");
  badge.className = "preview-badge";
  badge.textContent = story.badge || "";
  frame.appendChild(badge);

  const pills = document.createElement("div");
  pills.className = "preview-pills";
  for (const text of [
    story.cancer_tag,
    story.jurisdiction,
    story.approval_pathway !== "not_applicable"
      ? "Pathway: " + story.approval_pathway
      : null,
    story.is_supportive_care ? "Supportive Care Slot" : null,
    story.edition_date ? "Edition: " + story.edition_date : null
  ]) {
    if (!text) continue;
    const pill = document.createElement("span");
    pill.className = "preview-pill";
    pill.textContent = text;
    pills.appendChild(pill);
  }
  frame.appendChild(pills);

  const headline = document.createElement("h3");
  headline.className = "preview-headline";
  headline.textContent = story.headline || "";
  frame.appendChild(headline);

  if (story.correction_note && story.correction_note.trim()) {
    const corr = document.createElement("div");
    corr.className = "preview-correction";
    corr.textContent = "Editorial note: " + story.correction_note.trim();
    frame.appendChild(corr);
  }

  const l1Title = document.createElement("p");
  l1Title.className = "preview-section-title";
  l1Title.textContent = "Why it matters (Layer 1)";
  const l1Body = document.createElement("p");
  l1Body.className = "preview-body";
  l1Body.textContent = story.why_it_matters || "";
  frame.append(l1Title, l1Body);

  if (state.previewLayer === "layer2") {
    const l2Title = document.createElement("p");
    l2Title.className = "preview-section-title";
    l2Title.textContent = "How it works & side effects (Layer 2)";
    const l2Body = document.createElement("p");
    l2Body.className = "preview-body";
    l2Body.textContent = story.layer_two_body || "";

    const ctx = document.createElement("div");
    ctx.className = "preview-context";
    ctx.textContent = story.study_context || "";
    frame.append(l2Title, l2Body, ctx);
  }

  frame.appendChild(
    buildSourceLink(story.primary_source_url, story.primary_source_label)
  );
}

function selectCard(storyId) {
  if (state.selectedId === storyId) {
    updateSelectedBarAndButtons();
    return;
  }
  state.selectedId = storyId;
  for (const card of document.querySelectorAll(".candidate")) {
    const isMatch = card.dataset.id === storyId;
    card.classList.toggle("is-selected", isMatch);
    if (isMatch) {
      card.setAttribute("aria-current", "true");
    } else {
      card.removeAttribute("aria-current");
    }
  }
  updateSelectedBarAndButtons();
  renderMobilePreview();
}

function buildSelectField(controlId, labelText, options, currentValue, onChange) {
  const wrap = document.createElement("div");
  const label = document.createElement("label");
  label.htmlFor = controlId;
  label.textContent = labelText;

  const select = document.createElement("select");
  select.id = controlId;

  for (const optVal of options) {
    const opt = document.createElement("option");
    opt.value = optVal;
    opt.textContent = optVal;
    if (optVal === currentValue) opt.selected = true;
    select.appendChild(opt);
  }

  select.addEventListener("change", () => onChange(select.value));
  wrap.append(label, select);
  return wrap;
}

function buildLabeledInputField(controlId, labelText, type, value, placeholder, onInput) {
  const wrap = document.createElement("div");
  const label = document.createElement("label");
  label.htmlFor = controlId;
  label.textContent = labelText;

  const input = document.createElement("input");
  input.type = type;
  input.id = controlId;
  input.value = value || "";
  if (placeholder) input.placeholder = placeholder;
  input.addEventListener("input", () => onInput(input.value));
  wrap.append(label, input);
  return wrap;
}

function formatEditionQuotaLine(q, prefixLabel) {
  const cap = typeof q.cap === "number" ? q.cap : 6;
  const publishedTotal = typeof q.publishedTotal === "number" ? q.publishedTotal : 0;
  const publishedSupportive = typeof q.publishedSupportiveCare === "number"
    ? q.publishedSupportiveCare
    : 0;
  const reserveTarget = typeof q.supportiveCareReserveTarget === "number"
    ? q.supportiveCareReserveTarget
    : 2;
  const effectiveReserve = typeof q.effectiveSupportiveReserve === "number"
    ? q.effectiveSupportiveReserve
    : (typeof q.reservedSupportiveRemaining === "number"
      ? q.reservedSupportiveRemaining
      : 0);
  const inReviewSupportive = typeof q.supportiveInReviewCount === "number"
    ? q.supportiveInReviewCount
    : null;
  const remainingSlots = Math.max(0, cap - publishedTotal);

  const head = (prefixLabel || ("Edition " + q.editionDate)) + ": " +
    publishedTotal + "/" + cap + " published";

  if (remainingSlots === 0) {
    return head + " (edition cap reached; Supportive Care: " +
      publishedSupportive + "/" + reserveTarget + ")";
  }

  if (effectiveReserve > 0) {
    const slotWord = effectiveReserve === 1 ? "slot" : "slots";
    const queueNote = inReviewSupportive !== null
      ? ", " + inReviewSupportive + " in queue"
      : "";
    return head + " (" + effectiveReserve + " " + slotWord +
      " reserved for queued Supportive Care; Supportive Care: " +
      publishedSupportive + "/" + reserveTarget + queueNote + ")";
  }

  if (publishedSupportive >= reserveTarget) {
    return head + " (Supportive Care target met: " +
      publishedSupportive + "/" + reserveTarget + ", all remaining slots open)";
  }

  if (inReviewSupportive !== null) {
    const draftWord = inReviewSupportive === 1 ? "draft" : "drafts";
    return head + " (" + inReviewSupportive + " supportive-care " + draftWord +
      " in queue, all " + cap + " slots open)";
  }

  return head + " (Supportive Care: " + publishedSupportive + "/" +
    reserveTarget + ", 0 slots reserved)";
}

function renderStatusLines(visibleCount) {
  const modeLine = document.getElementById("mode-line");
  const tabLabels = {
    pending_review: "pending review",
    quarantined_auto: "quarantined",
    retraction_flagged: "retraction flagged",
    published: state.archiveFilter,
    sources_health: "sources health"
  };
  const viewName = tabLabels[state.tab] || state.tab;
  const itemLabel = state.tab === "sources_health" ? "sources" : "stories";
  modeLine.textContent =
    (IS_DEMO ? "Demo Mode" : "Live Mode") +
    " \u00B7 " + visibleCount + " " + itemLabel + " (" + viewName + ")";

  const quotaLine = document.getElementById("quota-line");
  if (state.editionQuota) {
    quotaLine.hidden = false;
    quotaLine.textContent = formatEditionQuotaLine(state.editionQuota);
  } else if (IS_DEMO) {
    quotaLine.hidden = false;
    const demoPub = state.stories.filter(
      (s) => s.status === "published" && s.retraction_status === "clear"
    );
    const demoSupp = demoPub.filter(
      (s) => s.is_supportive_care || s.cancer_tag === "Supportive Care"
    ).length;
    const demoSuppInReview = state.stories.filter(
      (s) => s.status === "in_review" && (s.is_supportive_care || s.cancer_tag === "Supportive Care")
    ).length;
    const remainingSlots = Math.max(0, 6 - demoPub.length);
    const neededSupportive = Math.max(0, 2 - demoSupp);
    const effectiveReserve = Math.min(remainingSlots, neededSupportive, demoSuppInReview);
    quotaLine.textContent = formatEditionQuotaLine(
      {
        editionDate: "Demo",
        cap: 6,
        publishedTotal: demoPub.length,
        publishedSupportiveCare: demoSupp,
        supportiveCareReserveTarget: 2,
        supportiveInReviewCount: demoSuppInReview,
        effectiveSupportiveReserve: effectiveReserve,
        reservedSupportiveRemaining: effectiveReserve
      },
      "Demo Edition"
    );
  } else {
    quotaLine.hidden = true;
  }
}

function renderSourcesHealth() {
  const queueEl = document.getElementById("queue");
  const healthEl = document.getElementById("sources-health-section");
  const emptyEl = document.getElementById("empty");
  queueEl.hidden = true;
  queueEl.textContent = "";
  healthEl.hidden = false;
  healthEl.textContent = "";

  const sources = IS_DEMO ? DEMO_SOURCES_HEALTH : state.sourcesHealth;
  if (!sources || sources.length === 0) {
    emptyEl.hidden = false;
    emptyEl.textContent = "No sources found in public.sources.";
    renderStatusLines(0);
    updateSelectedBarAndButtons();
    return;
  }

  emptyEl.hidden = true;

  const failingActiveCount = sources.filter(
    (s) => s.is_active && ((s.consecutive_failures ?? 0) > 0 || s.last_fetch_status === "error")
  ).length;
  const totalVetFailedCount = sources.reduce(
    (acc, s) => acc + Number(s.vet_failed_count ?? 0),
    0
  );

  const toolbar = document.createElement("div");
  toolbar.className = "sources-toolbar";
  const summaryLine = document.createElement("p");
  summaryLine.className = "sources-toolbar-summary" +
    (failingActiveCount > 0 ? " is-degraded" : "");
  summaryLine.textContent = failingActiveCount > 0
    ? failingActiveCount + " active source(s) failing fetch · " + totalVetFailedCount + " vet_failed in last 30d"
    : "All active sources healthy · " + totalVetFailedCount + " vet_failed in last 30d";
  toolbar.appendChild(summaryLine);

  const requeueBtn = document.createElement("button");
  requeueBtn.type = "button";
  requeueBtn.className = "secondary-btn";
  requeueBtn.textContent = "Requeue failed vet candidates (30d)";
  requeueBtn.disabled = state.busy;
  requeueBtn.addEventListener("click", async () => {
    if (IS_DEMO) {
      showNotice("Demo mode: requeue_vet_failed requires a live Supabase session.", "error");
      return;
    }
    state.busy = true;
    requeueBtn.disabled = true;
    try {
      const res = await callAdminStories({
        method: "POST",
        payload: { action: "requeue_vet_failed", maxAgeDays: 30 }
      });
      const count = Number(res.requeuedCount ?? 0);
      showNotice("Requeued " + count + " failed vet candidate(s) for fresh vetting.", "success");
      await loadSourcesHealth({ preserveNotice: true });
    } catch (err) {
      showNotice("Could not requeue failed candidates: " + err.message, "error");
    } finally {
      state.busy = false;
      updateSelectedBarAndButtons();
    }
  });
  toolbar.appendChild(requeueBtn);
  healthEl.appendChild(toolbar);

  const grid = document.createElement("div");
  grid.className = "sources-grid";

  for (const src of sources) {
    const card = document.createElement("article");
    card.className = "source-card";

    const head = document.createElement("div");
    head.className = "source-card-head";
    const title = document.createElement("h2");
    title.textContent = src.name || "Unnamed source";
    const badgeWrap = document.createElement("div");
    badgeWrap.className = "badge-group";

    const activePill = document.createElement("span");
    activePill.className = "status-pill " + (src.is_active ? "is-active" : "is-danger");
    activePill.textContent = src.is_active ? "ACTIVE" : "INACTIVE";
    badgeWrap.appendChild(activePill);

    const hasFetchError = src.is_active &&
      ((src.consecutive_failures ?? 0) > 0 || src.last_fetch_status === "error");
    if (hasFetchError) {
      const fetchErrPill = document.createElement("span");
      fetchErrPill.className = "status-pill is-danger";
      fetchErrPill.textContent = "FETCH ERROR (" + (src.consecutive_failures || 1) + "x)";
      badgeWrap.appendChild(fetchErrPill);
    }

    head.append(title, badgeWrap);
    card.appendChild(head);

    const meta = document.createElement("p");
    meta.className = "sub";
    meta.textContent =
      (src.source_kind || "unknown") + " \u00B7 " + (src.jurisdiction || "GLOBAL_TRIAL") +
      (src.requires_primary_doi ? " \u00B7 Requires primary DOI" : "");
    card.appendChild(meta);

    if (src.url) {
      const linkWrap = document.createElement("div");
      linkWrap.appendChild(buildSourceLink(src.url, "Source endpoint"));
      card.appendChild(linkWrap);
    }

    const stats = document.createElement("div");
    stats.className = "source-stats";
    const entries = [
      ["7d ingested", String(src.recent_candidates_7d ?? 0)],
      ["30d ingested", String(src.recent_candidates_30d ?? 0)],
      ["Vetted pass", String(src.vetted_pass_count ?? 0)],
      ["Pending vet", String(src.pending_vet_count ?? 0)],
      ["Vetted fail", String(src.vetted_fail_count ?? 0)],
      ["Vet errors", String(src.error_count ?? src.vet_failed_count ?? 0)]
    ];
    for (const [k, v] of entries) {
      const cell = document.createElement("div");
      cell.className = "source-stat";
      cell.textContent = k + ": ";
      const strong = document.createElement("strong");
      strong.textContent = v;
      cell.appendChild(strong);
      stats.appendChild(cell);
    }
    card.appendChild(stats);

    const lastFetch = document.createElement("p");
    lastFetch.className = "sub";
    lastFetch.textContent = "Last fetched: " +
      (src.last_fetched_at ? src.last_fetched_at.replace("T", " ").slice(0, 19) + " UTC" : "Never");
    card.appendChild(lastFetch);

    if (src.last_attempted_at && src.last_attempted_at !== src.last_fetched_at) {
      const lastAttempt = document.createElement("p");
      lastAttempt.className = "sub";
      lastAttempt.textContent = "Last attempted: " +
        src.last_attempted_at.replace("T", " ").slice(0, 19) + " UTC";
      card.appendChild(lastAttempt);
    }

    if (src.last_fetch_error) {
      const fetchErrBox = document.createElement("p");
      fetchErrBox.className = "source-error";
      fetchErrBox.textContent = "Ingest fetch error: " + src.last_fetch_error;
      card.appendChild(fetchErrBox);
    }

    if (src.last_vet_error) {
      const errBox = document.createElement("p");
      errBox.className = "source-error";
      errBox.textContent = "Latest vet error: " + src.last_vet_error;
      card.appendChild(errBox);
    }

    grid.appendChild(card);
  }

  healthEl.appendChild(grid);
  renderStatusLines(sources.length);
  updateSelectedBarAndButtons();
}

function renderQueue() {
  if (state.tab === "sources_health") {
    renderSourcesHealth();
    return;
  }

  const queue = document.getElementById("queue");
  const healthEl = document.getElementById("sources-health-section");
  const emptyEl = document.getElementById("empty");
  healthEl.hidden = true;
  healthEl.textContent = "";
  queue.hidden = false;
  queue.textContent = "";

  const visible = getVisibleStories();
  if (!visible.some((s) => s.id === state.selectedId)) {
    state.selectedId = visible.length > 0 ? visible[0].id : null;
  }

  visible.forEach((story, idx) => {
    const card = document.createElement("article");
    card.className = "candidate" + (story.id === state.selectedId ? " is-selected" : "");
    card.dataset.id = story.id;
    card.tabIndex = 0;
    if (story.id === state.selectedId) {
      card.setAttribute("aria-current", "true");
    }

    const metaRow = document.createElement("div");
    metaRow.className = "meta-row";

    const badgeGroup = document.createElement("div");
    badgeGroup.className = "badge-group";
    const badge = document.createElement("span");
    badge.className = "badge";
    badge.textContent = story.badge || "";

    const selectedPill = document.createElement("span");
    selectedPill.className = "selected-pill";
    selectedPill.textContent = "SELECTED";
    badgeGroup.append(badge, selectedPill);

    const hardFails = story.hard_fail_reasons || [];
    const isFreeTierManualDraft = hardFails.includes(
      "free_tier_closed_access_manual_draft"
    );

    if (story.license_tier) {
      const licPill = document.createElement("span");
      const tier = String(story.license_tier).toLowerCase();
      if (tier === "public_domain") {
        licPill.className = "status-pill is-clear";
        licPill.textContent = "PUBLIC DOMAIN";
      } else if (tier === "open_access") {
        licPill.className = "status-pill is-clear";
        licPill.textContent = "OPEN ACCESS";
      } else {
        licPill.className = "status-pill is-amber";
        licPill.textContent = "CLOSED ACCESS";
      }
      badgeGroup.appendChild(licPill);
    }

    if (story.retraction_status && story.retraction_status !== "clear") {
      const retPill = document.createElement("span");
      retPill.className = "status-pill is-flagged";
      retPill.textContent = "RETRACTION: " + story.retraction_status.toUpperCase();
      badgeGroup.appendChild(retPill);
    }
    if (story.status === "quarantined_auto") {
      const qPill = document.createElement("span");
      qPill.className = "status-pill is-quarantined";
      qPill.textContent = isFreeTierManualDraft
        ? "MANUAL DRAFT ($0 LICENSE GUARD)"
        : "AUTO-QUARANTINED";
      badgeGroup.appendChild(qPill);
    }

    const pos = document.createElement("span");
    pos.className = "position";
    pos.textContent = (state.offset + idx + 1) + " (" + (idx + 1) + " of " + visible.length + ")";
    metaRow.append(badgeGroup, pos);
    card.appendChild(metaRow);

    const title = document.createElement("h2");
    title.textContent = story.headline || "";
    card.appendChild(title);

    const verifyBar = document.createElement("div");
    verifyBar.className = "verify-bar";
    const scoreEl = document.createElement("span");
    scoreEl.className = "composite-score";
    const comp = compositeScore(story);
    scoreEl.textContent = isFreeTierManualDraft
      ? "Manual draft required ($0 license guard)"
      : (comp !== null
        ? "Science Editor score \u00B7 " + comp + "/100"
        : "Verified source");
    verifyBar.append(
      scoreEl,
      buildSourceLink(story.primary_source_url, story.primary_source_label || story.source_name)
    );
    card.appendChild(verifyBar);

    const ids = extractClinicalIdentifiers(story);
    if (ids.dois.length > 0 || ids.pmids.length > 0 || ids.ncts.length > 0) {
      const idRow = document.createElement("div");
      idRow.className = "id-links-row";
      for (const doi of ids.dois) {
        const el = buildIdentifierPillLink(
          "DOI " + doi,
          "https://doi.org/" + encodeURIComponent(doi).replace(/%2F/g, "/")
        );
        if (el) idRow.appendChild(el);
      }
      for (const pmid of ids.pmids) {
        const el = buildIdentifierPillLink(
          "PMID " + pmid,
          "https://pubmed.ncbi.nlm.nih.gov/" + encodeURIComponent(pmid) + "/"
        );
        if (el) idRow.appendChild(el);
      }
      for (const nct of ids.ncts) {
        const el = buildIdentifierPillLink(
          nct,
          "https://clinicaltrials.gov/study/" + encodeURIComponent(nct)
        );
        if (el) idRow.appendChild(el);
      }
      if (idRow.childNodes.length > 0) card.appendChild(idRow);
    }

    if (isFreeTierManualDraft) {
      const guardBox = document.createElement("div");
      guardBox.className = "diagnostic-box";
      const gTitle = document.createElement("span");
      gTitle.className = "diagnostic-title";
      gTitle.textContent = "Free-tier zero-copyright-leakage guard ($0 manual draft)";
      const gText = document.createElement("span");
      gText.textContent =
        "Closed-access publisher text was not sent to the Google AI Studio Free Tier, and no public-domain ClinicalTrials.gov results record was available. Open the linked primary publication above, replace the placeholder fields with verified plain-English copy, and rescue to Pending Review when ready.";
      guardBox.append(gTitle, gText);
      card.appendChild(guardBox);
    }

    const selfComposite =
      story.model_self_scores &&
        typeof story.model_self_scores.composite_score === "number"
        ? story.model_self_scores.composite_score
        : null;
    const codeComposite =
      story.code_scores &&
        typeof story.code_scores.composite_score === "number"
        ? story.code_scores.composite_score
        : null;
    const hasCeilingNote =
      selfComposite !== null && comp !== null && selfComposite !== comp;
    const auditNote = extractDeterministicAuditNote(story);
    const codeScoresLine = formatSubscoresLine("Code ceiling", story.code_scores);
    const modelScoresLine = formatSubscoresLine("Model self-score", story.model_self_scores);

    if (story.reasoning || hasCeilingNote || auditNote || codeScoresLine || modelScoresLine) {
      const reasonBox = document.createElement("div");
      reasonBox.className = "diagnostic-box";
      const rTitle = document.createElement("span");
      rTitle.className = "diagnostic-title";
      rTitle.textContent = "Science Editor rationale & deterministic audit";
      reasonBox.appendChild(rTitle);
      if (hasCeilingNote || auditNote) {
        const clampNote = document.createElement("p");
        clampNote.className = "diagnostic-clamp-note";
        const ceilingParts = [];
        if (hasCeilingNote) {
          ceilingParts.push(
            "Deterministic ceiling applied: AI self-score " +
              selfComposite +
              "/100" +
              (codeComposite !== null ? " · Code ceiling " + codeComposite + "/100" : "") +
              " -> Final " +
              comp +
              "/100"
          );
        }
        if (auditNote) {
          ceilingParts.push(auditNote);
        }
        clampNote.textContent = ceilingParts.join(" · ");
        reasonBox.appendChild(clampNote);
      }
      if (codeScoresLine || modelScoresLine) {
        const subscoresEl = document.createElement("p");
        subscoresEl.className = "diagnostic-subscores";
        subscoresEl.textContent = [codeScoresLine, modelScoresLine]
          .filter(Boolean)
          .join(" · ");
        reasonBox.appendChild(subscoresEl);
      }
      if (story.reasoning) {
        const rText = document.createElement("span");
        rText.textContent = story.reasoning;
        reasonBox.appendChild(rText);
      }
      card.appendChild(reasonBox);
    }

    if (hardFails.length > 0 || story.last_vet_error) {
      const diagBox = document.createElement("div");
      diagBox.className = "diagnostic-box is-danger";
      const dTitle = document.createElement("span");
      dTitle.className = "diagnostic-title";
      dTitle.textContent =
        "Quarantine / vetting diagnostics" +
        (story.vet_attempts ? " (attempts: " + story.vet_attempts + ")" : "");
      const parts = [];
      if (hardFails.length > 0) parts.push("Hard-fail triggers: " + hardFails.join(", "));
      if (story.last_vet_error) parts.push("Error: " + story.last_vet_error);
      const dText = document.createElement("span");
      dText.textContent = parts.join(" \u00B7 ");
      diagBox.append(dTitle, dText);
      card.appendChild(diagBox);
    }

    for (const warning of story.warnings || story.validator_warnings || []) {
      const box = document.createElement("p");
      box.className = "warning";
      box.textContent = warning;
      card.appendChild(box);
    }

    const markEdited = () => {
      state.editedIds.add(story.id);
      selectCard(story.id);
      updateSelectedBarAndButtons();
      renderMobilePreview();
    };

    const textInputs = [
      ["Headline", "headline", "input", "headline"],
      ["Badge", "badge", "input", "badge"],
      ["Plain-English summary (Why this matters \u00B7 Layer 1)", "why_it_matters", "textarea", "layer1"],
      ["Plain-English breakdown \u00B7 Layer 2", "layer_two_body", "textarea", "layer2"],
      ["Study context and limits \u00B7 Layer 2", "study_context", "textarea", "study_context"],
      ["Editor grounding notes (verified full-paper figures missing from RSS abstract)", "editor_grounding_notes", "textarea", null],
      ["Correction / editorial note (optional)", "correction_note", "textarea", "correction_note"]
    ];

    for (const [labelText, key, kind, limitKey] of textInputs) {
      const ctrlId = "story-" + story.id + "-" + key;
      const labelRow = document.createElement("div");
      labelRow.className = "field-label-row";
      const lab = document.createElement("label");
      lab.htmlFor = ctrlId;
      lab.textContent = labelText;
      labelRow.appendChild(lab);

      let counterEl = null;
      if (limitKey) {
        counterEl = document.createElement("span");
        counterEl.className = "field-counter";
        counterEl.id = ctrlId + "-counter";
        labelRow.appendChild(counterEl);
      }

      let ctrl;
      if (kind === "input") {
        ctrl = document.createElement("input");
        ctrl.type = "text";
        ctrl.id = ctrlId;
        ctrl.value = story[key] || "";
        ctrl.addEventListener("input", () => {
          story[key] = ctrl.value;
          if (key === "headline") title.textContent = ctrl.value;
          if (key === "badge") badge.textContent = ctrl.value;
          updateCounterElement(counterEl, ctrl, ctrl.value, limitKey);
          markEdited();
        });
      } else {
        ctrl = document.createElement("textarea");
        ctrl.rows = 1;
        ctrl.id = ctrlId;
        ctrl.value = story[key] || "";
        ctrl.addEventListener("input", () => {
          story[key] = ctrl.value;
          autoGrow(ctrl);
          updateCounterElement(counterEl, ctrl, ctrl.value, limitKey);
          markEdited();
        });
      }

      if (counterEl) {
        ctrl.setAttribute("aria-describedby", counterEl.id);
        updateCounterElement(counterEl, ctrl, ctrl.value, limitKey);
      }
      card.append(labelRow, ctrl);
    }

    const metaGrid = document.createElement("div");
    metaGrid.className = "meta-grid";
    metaGrid.append(
      buildSelectField("story-" + story.id + "-cancer_tag", "Cancer category", CANCER_TAGS, story.cancer_tag, (val) => {
        story.cancer_tag = val;
        markEdited();
      }),
      buildSelectField("story-" + story.id + "-evidence_stage", "Evidence stage", EVIDENCE_STAGES, story.evidence_stage, (val) => {
        story.evidence_stage = val;
        markEdited();
      }),
      buildSelectField("story-" + story.id + "-jurisdiction", "Jurisdiction", JURISDICTIONS, story.jurisdiction, (val) => {
        story.jurisdiction = val;
        markEdited();
      }),
      buildSelectField("story-" + story.id + "-approval_pathway", "Approval pathway", APPROVAL_PATHWAYS, story.approval_pathway, (val) => {
        story.approval_pathway = val;
        markEdited();
      }),
      buildLabeledInputField(
        "story-" + story.id + "-source_name",
        "Source name",
        "text",
        story.source_name || "",
        "Publisher or registry name",
        (val) => {
          story.source_name = val;
          markEdited();
        }
      ),
      buildLabeledInputField(
        "story-" + story.id + "-source_published_at",
        "Source published date",
        "text",
        (effectiveSourcePublishedAt(story) || "").slice(0, 10),
        "YYYY-MM-DD",
        (val) => {
          const trimmed = val.trim();
          story.source_published_at = trimmed || null;
          if (!trimmed) {
            story.raw_source_published_at = null;
          }
          markEdited();
        }
      ),
      buildLabeledInputField(
        "story-" + story.id + "-edition_date",
        "Edition date",
        "date",
        story.edition_date ? story.edition_date.slice(0, 10) : "",
        "",
        (val) => {
          story.edition_date = val.trim() || null;
          markEdited();
        }
      )
    );
    card.appendChild(metaGrid);

    const suppRow = document.createElement("div");
    suppRow.className = "checkbox-row";
    const suppCheck = document.createElement("input");
    suppCheck.type = "checkbox";
    suppCheck.id = "supp-" + story.id;
    suppCheck.checked = Boolean(story.is_supportive_care);
    suppCheck.addEventListener("change", () => {
      story.is_supportive_care = suppCheck.checked;
      markEdited();
    });
    const suppLabel = document.createElement("label");
    suppLabel.htmlFor = suppCheck.id;
    suppLabel.textContent = "Supportive care slot (counts toward reserved 2/6 edition cap)";
    suppRow.append(suppCheck, suppLabel);
    card.appendChild(suppRow);

    if (story.scores) {
      const scores = document.createElement("div");
      scores.className = "scores";
      const breakdown = [
        "Evidence " + story.scores.evidence_stage + "/25",
        "Relevance " + story.scores.human_relevance + "/25",
        "Readability " + story.scores.readability + "/25",
        "Hope " + story.scores.constructive_hope + "/25"
      ];
      for (const text of breakdown) {
        const item = document.createElement("span");
        item.textContent = text;
        scores.appendChild(item);
      }
      card.appendChild(scores);
    }

    const drawer = document.createElement("details");
    const summary = document.createElement("summary");
    summary.textContent = "Raw source excerpt & audit history";
    const raw = document.createElement("p");
    raw.textContent = story.raw_source || "No raw source excerpt attached (seeded sample story).";
    drawer.append(summary, raw);

    if (Array.isArray(story.editorial_transitions) && story.editorial_transitions.length > 0) {
      const histTitle = document.createElement("p");
      histTitle.textContent = "Recent editorial audit log:";
      const histList = document.createElement("ul");
      histList.className = "audit-list";
      for (const t of story.editorial_transitions) {
        const li = document.createElement("li");
        li.textContent =
          (t.created_at ? t.created_at.slice(0, 19).replace("T", " ") + " UTC \u00B7 " : "") +
          (t.editorial_action || "transition") +
          (t.previous_status && t.new_status ? " (" + t.previous_status + " -> " + t.new_status + ")" : "") +
          (t.audit_note ? ": " + t.audit_note : "");
        histList.appendChild(li);
      }
      drawer.append(histTitle, histList);
    }

    card.appendChild(drawer);

    card.addEventListener("click", () => selectCard(story.id));
    card.addEventListener("focusin", () => selectCard(story.id));

    queue.appendChild(card);
  });

  for (const area of queue.querySelectorAll("textarea")) {
    autoGrow(area);
  }

  emptyEl.hidden = visible.length !== 0;
  emptyEl.textContent = "Queue clear. Every story in this view has been reviewed.";
  renderStatusLines(visible.length);
  updateSelectedBarAndButtons();
  renderMobilePreview();
}

async function supabaseAuthRequest(path, options) {
  const cfg = getSupabaseConfig();
  if (!safeHttpsUrl(cfg.url) || !cfg.anonKey) {
    throw new Error("Enter a valid HTTPS Supabase URL and anon key.");
  }
  const res = await fetch(cfg.url + path, {
    ...options,
    headers: {
      apikey: cfg.anonKey,
      "Content-Type": "application/json",
      ...(options.headers || {})
    }
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    const err = new Error(
      data.error_description || data.msg || data.error || ("Auth HTTP " + res.status)
    );
    err.status = res.status;
    throw err;
  }
  return data;
}

const CLOUDFLARE_ACCESS_SESSION_EXPIRED_MESSAGE =
  "Your Cloudflare Access session expired. Reload /admin/ to sign in again.";

async function callAdminStories({ method = "POST", query = "", payload = null, body = null }, allowRetry = true) {
  const requestPayload = payload !== null ? payload : body;
  const cfg = getSupabaseConfig();
  const adminApiUrl = getAdminApiUrl();
  if (!adminApiUrl) {
    throw new Error("Missing or unsafe Admin API endpoint URL.");
  }
  await ensureFreshSession();

  const headers = {
    Authorization: "Bearer " + state.session.access_token
  };
  if (cfg.anonKey) {
    headers.apikey = cfg.anonKey;
  }
  const fetchOptions = { method, headers };
  if (requestPayload !== null && method !== "GET") {
    headers["Content-Type"] = "application/json";
    fetchOptions.body = JSON.stringify(requestPayload);
  }
  // Cloudflare Access guards same-origin /api/admin/* at the edge. When its session cookie has
  // expired, Access answers with a 302/303 to <team>.cloudflareaccess.com/cdn-cgi/access/login/,
  // which the /admin/ CSP connect-src would block mid-redirect. Stop at the redirect instead and
  // tell the editor how to sign in again.
  const sameOriginAdminApi = adminApiUrl.startsWith("/");
  if (sameOriginAdminApi) {
    fetchOptions.redirect = "manual";
  }

  const res = await fetch(adminApiUrl + query, fetchOptions);
  if (sameOriginAdminApi && (res.type === "opaqueredirect" || res.status === 302 || res.status === 303)) {
    const err = new Error(CLOUDFLARE_ACCESS_SESSION_EXPIRED_MESSAGE);
    err.status = res.status || 302;
    err.code = "cloudflare_access_session_expired";
    throw err;
  }
  if (res.status === 401 && allowRetry && state.session?.refresh_token) {
    await refreshAccessToken();
    return await callAdminStories({ method, query, payload: requestPayload }, false);
  }

  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    const details = Array.isArray(data.errors) && data.errors.length
      ? " (" + data.errors.join("; ") + ")"
      : "";
    const err = new Error((data.message || data.error || ("HTTP " + res.status)) + details);
    err.status = res.status;
    err.code = data.code || data.error || "";
    err.data = data;
    throw err;
  }
  return data;
}

async function loadSourcesHealth({ preserveNotice = false } = {}) {
  state.busy = true;
  updateSelectedBarAndButtons();
  try {
    const data = await callAdminStories({ method: "GET", query: "?view=sources_health" });
    state.sourcesHealth = data.sources || [];
    if (data.auth_status) state.authStatus = data.auth_status;
    if (!preserveNotice) showNotice("", null);
    renderQueue();
  } catch (err) {
    showNotice("Could not load sources health: " + err.message, "error");
  } finally {
    state.busy = false;
    updateSelectedBarAndButtons();
  }
}

async function loadLiveStories({ preserveNotice = false } = {}) {
  if (state.tab === "sources_health") {
    return await loadSourcesHealth({ preserveNotice });
  }

  state.busy = true;
  updateSelectedBarAndButtons();
  try {
    const status = state.tab === "published" ? state.archiveFilter : state.tab;
    const params = new URLSearchParams({
      status,
      limit: String(state.limit),
      offset: String(state.offset)
    });
    const data = await callAdminStories({
      method: "GET",
      query: "?" + params.toString()
    });
    state.stories = Array.isArray(data.stories)
      ? data.stories.map((s) => normalizeStoryRecord(s))
      : [];
    state.hasMore = Boolean(data.pagination?.hasMore);
    state.editionQuota = data.editionQuota || null;
    if (data.fieldLimits) state.fieldLimits = mergeFieldLimits(data.fieldLimits);
    if (data.auth_status) state.authStatus = data.auth_status;
    state.editedIds.clear();
    state.selectedId = state.stories[0]?.id ?? null;
    if (!preserveNotice) showNotice("", null);
    renderQueue();
  } catch (err) {
    showNotice("Could not load stories: " + err.message, "error");
  } finally {
    state.busy = false;
    updateSelectedBarAndButtons();
  }
}

function revealAuthShell(modeText) {
  document.getElementById("auth-panel").hidden = false;
  document.getElementById("workbench-tabs").hidden = true;
  document.getElementById("list-controls").hidden = true;
  document.getElementById("workbench").hidden = true;
  document.getElementById("action-bar").hidden = true;
  document.getElementById("mode-line").textContent = modeText;

  const cfg = getSupabaseConfig();
  const urlInput = document.getElementById("supabase-url");
  const keyInput = document.getElementById("supabase-anon-key");
  const adminApiInput = document.getElementById("admin-api-url");
  if (cfg.url && !urlInput.value) urlInput.value = cfg.url;
  if (cfg.anonKey && !keyInput.value) keyInput.value = cfg.anonKey;
  if (adminApiInput && !adminApiInput.value) adminApiInput.value = getAdminApiUrl();
  if (!cfg.url || !cfg.anonKey) {
    document.getElementById("supabase-config-drawer").open = true;
  }
}

function showLoginFormOnly() {
  document.getElementById("login-form").hidden = false;
  document.getElementById("email-otp-form").hidden = false;
  document.getElementById("mfa-form").hidden = true;
  document.getElementById("mfa-enroll-form").hidden = true;
}

async function startTotpChallenge(factorId, accessToken) {
  revealAuthShell("Live Mode \u00B7 Two-factor verification required");
  const challenge = await supabaseAuthRequest(
    "/auth/v1/factors/" + encodeURIComponent(factorId) + "/challenge",
    {
      method: "POST",
      headers: { Authorization: "Bearer " + accessToken },
      body: JSON.stringify({})
    }
  );
  state.mfaChallenge = { factorId, challengeId: challenge.id };
  document.getElementById("login-form").hidden = true;
  document.getElementById("email-otp-form").hidden = true;
  document.getElementById("mfa-enroll-form").hidden = true;
  document.getElementById("mfa-form").hidden = false;
  setAuthStatus("TOTP factor detected. Enter your 6-digit authenticator code to unlock editorial writes.");
  document.getElementById("mfa-code").value = "";
  document.getElementById("mfa-code").focus();
}

async function startTotpEnrollment(accessToken) {
  revealAuthShell("Live Mode \u00B7 Two-factor verification required");
  const enrollRes = await supabaseAuthRequest("/auth/v1/factors", {
    method: "POST",
    headers: { Authorization: "Bearer " + accessToken },
    body: JSON.stringify({
      factor_type: "totp",
      friendly_name: "Chairside Editor " + new Date().toISOString().slice(0, 19)
    })
  });
  state.mfaEnrollFactorId = enrollRes.id;
  document.getElementById("mfa-enroll-secret").value = enrollRes.totp?.secret || "";
  document.getElementById("mfa-enroll-uri").value = enrollRes.totp?.uri || "";
  document.getElementById("login-form").hidden = true;
  document.getElementById("email-otp-form").hidden = true;
  document.getElementById("mfa-form").hidden = true;
  document.getElementById("mfa-enroll-form").hidden = false;
  setAuthStatus("TOTP enrollment required before editing. Add the setup key to your authenticator app and enter a 6-digit code.");
  document.getElementById("mfa-enroll-code").value = "";
  document.getElementById("mfa-enroll-code").focus();
}

async function checkMfaOrEnterWorkbench(authData) {
  state.session = normalizeSession(authData, state.session);
  saveStoredEditorSession(state.session);
  scheduleTokenRefresh();

  try {
    let user;
    try {
      user = await supabaseAuthRequest("/auth/v1/user", {
        method: "GET",
        headers: { Authorization: "Bearer " + state.session.access_token }
      });
    } catch (userErr) {
      if (userErr.status === 401 && state.session?.refresh_token) {
        await refreshAccessToken();
        user = await supabaseAuthRequest("/auth/v1/user", {
          method: "GET",
          headers: { Authorization: "Bearer " + state.session.access_token }
        });
      } else {
        throw userErr;
      }
    }
    state.session = normalizeSession({ ...state.session, user }, state.session);
    saveStoredEditorSession(state.session);

    const statusRes = await callAdminStories({ method: "GET", query: "?view=auth_status" });
    state.authStatus = statusRes.auth_status || null;
    if (statusRes.fieldLimits) {
      state.fieldLimits = mergeFieldLimits(statusRes.fieldLimits);
    }

    const factors = Array.isArray(user?.factors) ? user.factors : [];
    const verifiedTotp = factors.find(
      (f) => f && f.status === "verified" && (!f.factor_type || f.factor_type === "totp")
    );
    const verifiedFactorId =
      verifiedTotp?.id || state.authStatus?.verified_totp_factor_ids?.[0] || null;

    if (verifiedFactorId && state.session.aal !== "aal2") {
      await startTotpChallenge(verifiedFactorId, state.session.access_token);
      return;
    }

    if (state.authStatus?.needs_mfa_enrollment) {
      await startTotpEnrollment(state.session.access_token);
      return;
    }

    if (state.authStatus && !state.authStatus.can_write) {
      revealAuthShell("Live Mode \u00B7 Sign-in required");
      showLoginFormOnly();
      setAuthStatus("Multi-factor verification (aal2) is required to access editor controls.");
      return;
    }

    enterLiveWorkbench();
  } catch (err) {
    if (err.status === 403 || err.status === 401) {
      clearRefreshTimer();
      clearStoredEditorSession();
      state.session = null;
      state.authStatus = null;
      document.getElementById("session-controls").hidden = true;
      document.getElementById("session-aal-pill").hidden = true;
    }
    state.mfaChallenge = null;
    state.mfaEnrollFactorId = null;
    revealAuthShell("Live Mode \u00B7 Sign-in required");
    showLoginFormOnly();
    setAuthStatus("Authentication check failed: " + err.message);
  }
}

function enterLiveWorkbench() {
  document.getElementById("auth-panel").hidden = true;
  document.getElementById("mfa-form").hidden = true;
  document.getElementById("mfa-enroll-form").hidden = true;
  document.getElementById("login-form").hidden = false;
  document.getElementById("email-otp-form").hidden = false;
  document.getElementById("session-controls").hidden = false;
  document.getElementById("session-email").textContent =
    state.session?.user?.email || "Authenticated editor";
  const aalPill = document.getElementById("session-aal-pill");
  const aalLabel = state.authStatus?.aal || state.session?.aal || "aal1";
  aalPill.hidden = false;
  aalPill.textContent = aalLabel.toUpperCase();
  document.getElementById("workbench-tabs").hidden = false;
  document.getElementById("list-controls").hidden = false;
  document.getElementById("workbench").hidden = false;
  loadLiveStories();
}

function showAuthPanel(statusMsg) {
  clearRefreshTimer();
  clearStoredEditorSession();
  state.session = null;
  state.authStatus = null;
  state.mfaChallenge = null;
  state.mfaEnrollFactorId = null;
  revealAuthShell("Live Mode \u00B7 Sign-in required");
  showLoginFormOnly();
  document.getElementById("session-controls").hidden = true;
  document.getElementById("session-aal-pill").hidden = true;
  setAuthStatus(statusMsg || "");

  const cfg = getSupabaseConfig();
  if (cfg.url) document.getElementById("supabase-url").value = cfg.url;
  if (cfg.anonKey) document.getElementById("supabase-anon-key").value = cfg.anonKey;
  const adminApiInput = document.getElementById("admin-api-url");
  if (adminApiInput) adminApiInput.value = getAdminApiUrl();
  if (!cfg.url || !cfg.anonKey) {
    document.getElementById("supabase-config-drawer").open = true;
  }
}

function buildEditsPayload(story) {
  return {
    headline: story.headline,
    badge: story.badge,
    layer1: story.why_it_matters,
    layer2: story.layer_two_body,
    study_context: story.study_context,
    cancer_tag: story.cancer_tag,
    evidence_stage: story.evidence_stage,
    jurisdiction: story.jurisdiction,
    approval_pathway: story.approval_pathway,
    is_supportive_care: Boolean(story.is_supportive_care),
    source_name: story.source_name || "",
    source_published_at: effectiveSourcePublishedAt(story),
    edition_date: story.edition_date || null,
    editor_grounding_notes: story.editor_grounding_notes ? story.editor_grounding_notes.trim() : null,
    correction_note: story.correction_note ? story.correction_note.trim() : null
  };
}

function openConfirmDialog(actionType) {
  if (actionType === "dismiss_all_quarantined") {
    const visible = getVisibleStories();
    if (visible.length === 0) return;

    state.pendingConfirm = { actionType: "dismiss_all_quarantined", storyId: null };
    document.getElementById("confirm-action-line").textContent =
      "Reject all auto-quarantined stories (moves entire quarantine queue to Rejected status)";
    document.getElementById("confirm-story-meta").textContent =
      "Quarantined (Auto) | Bulk action";
    document.getElementById("confirm-story-headline").textContent = state.hasMore
      ? ("All auto-quarantined stories (" + visible.length + "+ currently queued)")
      : ("All " + visible.length + " auto-quarantined " + (visible.length === 1 ? "story" : "stories") + " in this queue");

    const warningEl = document.getElementById("confirm-warning");
    warningEl.hidden = true;
    warningEl.textContent = "";

    document.getElementById("confirm-retraction-outcome-group").hidden = true;
    document.getElementById("confirm-audit-note-group").hidden = true;
    document.getElementById("confirm-audit-note").value = "";
    const errorEl = document.getElementById("confirm-error");
    errorEl.hidden = true;
    errorEl.textContent = "";

    document.getElementById("confirm-submit-btn").className = "danger-btn";

    const dialog = document.getElementById("confirm-dialog");
    dialog.returnValue = "";
    dialog.showModal();
    return;
  }

  const story = getSelectedStory();
  if (!story) return;

  const labels = {
    approve: state.editedIds.has(story.id)
      ? "Save edits and publish this story to the edition"
      : "Approve and publish this story to the edition",
    reject: "Reject this story (moves to Rejected status)",
    archive: "Archive this published story (removes from live mobile feed)",
    add_correction: "Save story edits and correction note",
    rescue_quarantine: "Rescue auto-quarantined story into Pending Review queue",
    confirm_retraction: "Confirm retraction/withdrawal and archive this story immediately",
    clear_retraction_flag: "Verified clear: restore flagged story to clear retraction_status"
  };

  state.pendingConfirm = { actionType, storyId: story.id };
  document.getElementById("confirm-action-line").textContent = labels[actionType] || actionType;
  document.getElementById("confirm-story-meta").textContent =
    (story.badge || "") + " \u00B7 " + (story.cancer_tag || "") +
    (story.is_supportive_care ? " \u00B7 Supportive Care" : "");
  document.getElementById("confirm-story-headline").textContent = story.headline || "";

  const warningEl = document.getElementById("confirm-warning");
  const allWarnings = story.warnings || story.validator_warnings || [];
  if ((actionType === "approve" || actionType === "rescue_quarantine") && allWarnings.length > 0) {
    warningEl.hidden = false;
    warningEl.textContent = "Note: " + allWarnings[0];
  } else if (actionType === "approve" && story.retraction_status === "flagged") {
    warningEl.hidden = false;
    warningEl.textContent = "Retraction-flagged story: provide a non-empty audit note confirming resolution.";
  } else {
    warningEl.hidden = true;
    warningEl.textContent = "";
  }

  const outcomeGroup = document.getElementById("confirm-retraction-outcome-group");
  const noteGroup = document.getElementById("confirm-audit-note-group");
  const noteLabel = document.getElementById("confirm-audit-note-label");
  const noteInput = document.getElementById("confirm-audit-note");
  const errorEl = document.getElementById("confirm-error");

  outcomeGroup.hidden = actionType !== "confirm_retraction";
  const needsAuditInput =
    actionType === "confirm_retraction" ||
    actionType === "clear_retraction_flag" ||
    actionType === "rescue_quarantine" ||
    (actionType === "approve" && story.retraction_status === "flagged");
  noteGroup.hidden = !needsAuditInput;

  const auditRequired =
    actionType === "confirm_retraction" ||
    actionType === "clear_retraction_flag" ||
    (actionType === "approve" && story.retraction_status === "flagged");
  noteLabel.textContent = auditRequired
    ? "Editorial audit note (required)"
    : "Editorial audit note (optional)";
  noteInput.value = "";
  errorEl.hidden = true;
  errorEl.textContent = "";

  const submitBtn = document.getElementById("confirm-submit-btn");
  submitBtn.className =
    actionType === "reject" || actionType === "archive" || actionType === "confirm_retraction"
      ? "danger-btn"
      : "primary";

  const dialog = document.getElementById("confirm-dialog");
  dialog.returnValue = "";
  dialog.showModal();
  if (!noteGroup.hidden) {
    noteInput.focus();
  }
}

async function handleSaveDraft() {
  const story = getSelectedStory();
  if (!story) return;

  if (IS_DEMO) {
    state.editedIds.delete(story.id);
    showNotice("Demo Mode: saved draft edits locally for \"" + story.headline + "\" (not persisted).", "success");
    renderQueue();
    return;
  }

  state.busy = true;
  updateSelectedBarAndButtons();
  try {
    const res = await callAdminStories({
      method: "PATCH",
      payload: {
        action: "edit",
        storyId: story.id,
        expected_updated_at: story.updated_at,
        edits: buildEditsPayload(story)
      }
    });
    if (res.story) {
      story.updated_at = res.story.updated_at ?? story.updated_at;
    }
    state.editedIds.delete(story.id);
    showNotice("Saved draft edits for \"" + story.headline + "\".", "success");
    await loadLiveStories({ preserveNotice: true });
  } catch (err) {
    handleActionError(err);
  } finally {
    state.busy = false;
    updateSelectedBarAndButtons();
  }
}

function handleActionError(err) {
  if (err.code === "mfa_aal2_required") {
    showAuthPanel("Two-factor authentication (TOTP aal2) is required before saving or transitioning stories.");
    if (state.session) checkMfaOrEnterWorkbench(state.session);
    return;
  }
  if (err.status === 409 || err.code === "conflict") {
    showNotice(
      "Conflict or transition blocked: " + err.message + " Click Refresh to load the latest story revision.",
      "error"
    );
    return;
  }
  showNotice("Action rejected by server: " + err.message, "error");
}

async function executeConfirmedDecision(dialogOptions = {}) {
  const pending = state.pendingConfirm;
  state.pendingConfirm = null;
  if (!pending) return;

  if (pending.actionType === "dismiss_all_quarantined") {
    if (IS_DEMO) {
      let dismissedCount = 0;
      for (const s of state.stories) {
        if (s.status === "quarantined_auto") {
          s.status = "rejected_human";
          state.editedIds.delete(s.id);
          dismissedCount += 1;
        }
      }
      state.offset = 0;
      state.selectedId = null;
      showNotice(
        "Demo Mode: rejected " + dismissedCount + " quarantined " + (dismissedCount === 1 ? "story" : "stories") + " (not saved).",
        "success"
      );
      renderQueue();
      return;
    }

    state.busy = true;
    updateSelectedBarAndButtons();
    try {
      const res = await callAdminStories({
        method: "POST",
        payload: { action: "dismiss_all_quarantined" }
      });
      const count = typeof res.dismissedCount === "number" ? res.dismissedCount : 0;
      for (const s of state.stories) {
        if (s.status === "quarantined_auto") {
          state.editedIds.delete(s.id);
        }
      }
      state.offset = 0;
      state.selectedId = null;
      showNotice(
        "Rejected " + count + " auto-quarantined " + (count === 1 ? "story" : "stories") + ".",
        "success"
      );
      await loadLiveStories({ preserveNotice: true });
    } catch (err) {
      handleActionError(err);
    } finally {
      state.busy = false;
      updateSelectedBarAndButtons();
    }
    return;
  }

  const story = state.stories.find((s) => s.id === pending.storyId);
  if (!story) return;

  const auditNote = (dialogOptions.auditNote || "").trim();
  const retractionOutcome = dialogOptions.retractionOutcome || "retracted";

  if (IS_DEMO) {
    if (pending.actionType === "approve") {
      story.status = "published";
      story.retraction_status = "clear";
      showNotice("Demo Mode: published \"" + story.headline + "\" (not saved).", "success");
    } else if (pending.actionType === "reject") {
      story.status = "rejected_human";
      showNotice("Demo Mode: rejected \"" + story.headline + "\" (not saved).", "success");
    } else if (pending.actionType === "archive") {
      story.status = "archived";
      showNotice("Demo Mode: archived \"" + story.headline + "\" (not saved).", "success");
    } else if (pending.actionType === "add_correction") {
      showNotice("Demo Mode: saved correction note locally (not saved).", "success");
    } else if (pending.actionType === "rescue_quarantine") {
      story.status = "in_review";
      showNotice("Demo Mode: rescued \"" + story.headline + "\" to Pending Review (not saved).", "success");
    } else if (pending.actionType === "confirm_retraction") {
      story.retraction_status = retractionOutcome;
      if (story.status === "published") story.status = "archived";
      story.correction_note = auditNote || story.correction_note;
      showNotice("Demo Mode: confirmed " + retractionOutcome + " and archived story (not saved).", "success");
    } else if (pending.actionType === "clear_retraction_flag") {
      story.retraction_status = "clear";
      showNotice("Demo Mode: cleared retraction flag locally (not saved).", "success");
    }
    state.editedIds.delete(story.id);
    renderQueue();
    return;
  }

  state.busy = true;
  updateSelectedBarAndButtons();
  try {
    let payload;
    const base = {
      storyId: story.id,
      expected_updated_at: story.updated_at
    };

    if (pending.actionType === "approve") {
      const hasEdits = state.editedIds.has(story.id);
      payload = {
        ...base,
        action: hasEdits ? "edit_and_approve" : "approve",
        editionDate: story.edition_date || undefined,
        ...(hasEdits ? { edits: buildEditsPayload(story) } : {}),
        ...(story.retraction_status === "flagged"
          ? { explicitRetractionResolution: true, auditNote }
          : {})
      };
    } else if (pending.actionType === "add_correction") {
      payload = {
        ...base,
        action: "add_correction",
        correctionNote: story.correction_note || "",
        edits: buildEditsPayload(story)
      };
    } else if (pending.actionType === "rescue_quarantine") {
      payload = {
        ...base,
        action: "rescue_quarantine",
        ...(auditNote ? { auditNote } : {}),
        ...(state.editedIds.has(story.id) ? { edits: buildEditsPayload(story) } : {})
      };
    } else if (pending.actionType === "confirm_retraction") {
      payload = {
        ...base,
        action: "confirm_retraction",
        retractionOutcome,
        auditNote,
        correctionNote: story.correction_note && story.correction_note.trim()
          ? story.correction_note.trim()
          : auditNote
      };
    } else if (pending.actionType === "clear_retraction_flag") {
      payload = {
        ...base,
        action: "clear_retraction_flag",
        auditNote,
        ...(story.correction_note && story.correction_note.trim()
          ? { correctionNote: story.correction_note.trim() }
          : {})
      };
    } else {
      payload = {
        ...base,
        action: pending.actionType
      };
    }

    const res = await callAdminStories({ method: "POST", payload });
    if (res.editionQuota) state.editionQuota = res.editionQuota;
    showNotice("Saved decision for \"" + story.headline + "\".", "success");
    await loadLiveStories({ preserveNotice: true });
  } catch (err) {
    handleActionError(err);
  } finally {
    state.busy = false;
    updateSelectedBarAndButtons();
  }
}

function switchTab(nextTab) {
  state.tab = nextTab;
  state.offset = 0;

  for (const btn of document.querySelectorAll("#workbench-tabs .tab")) {
    const active = btn.dataset.tab === nextTab;
    btn.classList.toggle("is-active", active);
    btn.setAttribute("aria-selected", String(active));
  }

  document.getElementById("published-subfilter-wrap").hidden = nextTab !== "published";

  if (IS_DEMO) {
    renderQueue();
  } else {
    loadLiveStories();
  }
}

async function copyInputValue(inputId, label) {
  const value = document.getElementById(inputId).value;
  if (!value) return;
  try {
    await navigator.clipboard.writeText(value);
    setAuthStatus(label + " copied to clipboard.");
  } catch {
    setAuthStatus("Select and copy the " + label.toLowerCase() + " field manually.");
  }
}

function wireEvents() {
  for (const tabBtn of document.querySelectorAll("#workbench-tabs .tab")) {
    tabBtn.addEventListener("click", () => switchTab(tabBtn.dataset.tab));
  }

  document.getElementById("archive-filter").addEventListener("change", (e) => {
    state.archiveFilter = e.target.value;
    state.offset = 0;
    if (IS_DEMO) {
      renderQueue();
    } else {
      loadLiveStories();
    }
  });

  document.getElementById("btn-refresh").addEventListener("click", () => {
    if (!IS_DEMO) loadLiveStories();
  });

  document.getElementById("btn-prev-page").addEventListener("click", () => {
    if (state.offset <= 0) return;
    state.offset = Math.max(0, state.offset - state.limit);
    if (!IS_DEMO) loadLiveStories();
  });

  document.getElementById("btn-next-page").addEventListener("click", () => {
    if (!state.hasMore) return;
    state.offset += state.limit;
    if (!IS_DEMO) loadLiveStories();
  });

  document.getElementById("btn-dismiss-notice").addEventListener("click", () => {
    showNotice("", null);
  });

  document.getElementById("preview-layer1-btn").addEventListener("click", () => {
    state.previewLayer = "layer1";
    document.getElementById("preview-layer1-btn").classList.add("is-active");
    document.getElementById("preview-layer1-btn").setAttribute("aria-pressed", "true");
    document.getElementById("preview-layer2-btn").classList.remove("is-active");
    document.getElementById("preview-layer2-btn").setAttribute("aria-pressed", "false");
    renderMobilePreview();
  });

  document.getElementById("preview-layer2-btn").addEventListener("click", () => {
    state.previewLayer = "layer2";
    document.getElementById("preview-layer2-btn").classList.add("is-active");
    document.getElementById("preview-layer2-btn").setAttribute("aria-pressed", "true");
    document.getElementById("preview-layer1-btn").classList.remove("is-active");
    document.getElementById("preview-layer1-btn").setAttribute("aria-pressed", "false");
    renderMobilePreview();
  });

  document.getElementById("btn-save-draft").addEventListener("click", handleSaveDraft);
  document.getElementById("btn-approve").addEventListener("click", () => openConfirmDialog("approve"));
  document.getElementById("btn-reject").addEventListener("click", () => openConfirmDialog("reject"));
  document.getElementById("btn-rescue-quarantine").addEventListener("click", () => openConfirmDialog("rescue_quarantine"));
  document.getElementById("btn-reject-quarantine").addEventListener("click", () => openConfirmDialog("reject"));
  document.getElementById("btn-dismiss-all-quarantine").addEventListener("click", () => openConfirmDialog("dismiss_all_quarantined"));
  document.getElementById("btn-confirm-retraction").addEventListener("click", () => openConfirmDialog("confirm_retraction"));
  document.getElementById("btn-clear-retraction").addEventListener("click", () => openConfirmDialog("clear_retraction_flag"));
  document.getElementById("btn-save-correction").addEventListener("click", () => openConfirmDialog("add_correction"));
  document.getElementById("btn-archive").addEventListener("click", () => openConfirmDialog("archive"));

  const dialog = document.getElementById("confirm-dialog");
  document.getElementById("confirm-submit-btn").addEventListener("click", () => {
    const pending = state.pendingConfirm;
    const story = pending ? state.stories.find((s) => s.id === pending.storyId) : null;
    const noteInput = document.getElementById("confirm-audit-note");
    const outcomeSelect = document.getElementById("confirm-retraction-outcome");
    const errorEl = document.getElementById("confirm-error");
    const auditNote = noteInput.value.trim();

    const auditRequired = pending && (
      pending.actionType === "confirm_retraction" ||
      pending.actionType === "clear_retraction_flag" ||
      (pending.actionType === "approve" && story?.retraction_status === "flagged")
    );
    if (auditRequired && !auditNote) {
      errorEl.hidden = false;
      errorEl.textContent = "A non-empty editorial audit note is required for this action.";
      noteInput.focus();
      return;
    }

    errorEl.hidden = true;
    errorEl.textContent = "";
    dialog.close("confirm");
    executeConfirmedDecision({
      auditNote,
      retractionOutcome: outcomeSelect.value
    });
  });

  dialog.addEventListener("close", () => {
    if (dialog.returnValue !== "confirm") {
      state.pendingConfirm = null;
    }
    dialog.returnValue = "";
  });

  const pwdInput = document.getElementById("login-password");
  const togglePwdBtn = document.getElementById("toggle-password");
  togglePwdBtn.addEventListener("click", () => {
    const showing = pwdInput.type === "text";
    pwdInput.type = showing ? "password" : "text";
    togglePwdBtn.setAttribute("aria-pressed", String(!showing));
    togglePwdBtn.textContent = showing ? "Show" : "Hide";
  });

  document.getElementById("login-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const url = document.getElementById("supabase-url").value.trim().replace(/\/+$/, "");
    const anonKey = document.getElementById("supabase-anon-key").value.trim();
    const adminApiInput = document.getElementById("admin-api-url");
    const adminApiUrl = adminApiInput ? adminApiInput.value.trim() : "";
    const email = document.getElementById("login-email").value.trim();
    const password = document.getElementById("login-password").value;

    saveSupabaseConfig(url, anonKey, adminApiUrl);
    if (!email || !password) {
      setAuthStatus("Enter both email and password.");
      return;
    }

    setAuthStatus("Signing in...");
    try {
      const data = await supabaseAuthRequest("/auth/v1/token?grant_type=password", {
        method: "POST",
        body: JSON.stringify({ email, password })
      });
      await checkMfaOrEnterWorkbench(data);
    } catch (err) {
      setAuthStatus("Sign-in failed: " + err.message);
    }
  });

  document.getElementById("btn-magic-link").addEventListener("click", async () => {
    const url = document.getElementById("supabase-url").value.trim().replace(/\/+$/, "");
    const anonKey = document.getElementById("supabase-anon-key").value.trim();
    const adminApiInput = document.getElementById("admin-api-url");
    const adminApiUrl = adminApiInput ? adminApiInput.value.trim() : "";
    const email = document.getElementById("login-email").value.trim();
    saveSupabaseConfig(url, anonKey, adminApiUrl);

    if (!email) {
      setAuthStatus("Enter your editor email first.");
      document.getElementById("login-email").focus();
      return;
    }

    const redirectUrl = window.location.origin + window.location.pathname;
    setAuthStatus("Sending sign-in email...");
    try {
      await supabaseAuthRequest(
        "/auth/v1/otp?redirect_to=" + encodeURIComponent(redirectUrl),
        {
          method: "POST",
          body: JSON.stringify({
            email,
            create_user: false
          })
        }
      );
      setAuthStatus("Email sent. Open the magic link OR paste the 6-digit email code below.");
      document.getElementById("email-otp-code").focus();
    } catch (err) {
      setAuthStatus("Could not send email code: " + err.message);
    }
  });

  document.getElementById("email-otp-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const url = document.getElementById("supabase-url").value.trim().replace(/\/+$/, "");
    const anonKey = document.getElementById("supabase-anon-key").value.trim();
    const adminApiInput = document.getElementById("admin-api-url");
    const adminApiUrl = adminApiInput ? adminApiInput.value.trim() : "";
    const email = document.getElementById("login-email").value.trim();
    const code = document.getElementById("email-otp-code").value.trim();
    saveSupabaseConfig(url, anonKey, adminApiUrl);

    if (!email) {
      setAuthStatus("Enter your editor email above first.");
      document.getElementById("login-email").focus();
      return;
    }
    if (!/^\d{6}$/.test(code)) {
      setAuthStatus("Enter the 6-digit email sign-in code.");
      document.getElementById("email-otp-code").focus();
      return;
    }

    setAuthStatus("Verifying email code...");
    try {
      const data = await supabaseAuthRequest("/auth/v1/verify", {
        method: "POST",
        body: JSON.stringify({
          type: "email",
          email,
          token: code
        })
      });
      await checkMfaOrEnterWorkbench(data);
    } catch (err) {
      setAuthStatus("Email code verification failed: " + err.message);
    }
  });

  document.getElementById("mfa-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!state.mfaChallenge || !state.session?.access_token) return;
    const code = document.getElementById("mfa-code").value.trim();
    if (!/^\d{6}$/.test(code)) {
      setAuthStatus("Enter a 6-digit authenticator code.");
      return;
    }

    setAuthStatus("Verifying TOTP code...");
    try {
      const verified = await supabaseAuthRequest(
        "/auth/v1/factors/" + encodeURIComponent(state.mfaChallenge.factorId) + "/verify",
        {
          method: "POST",
          headers: { Authorization: "Bearer " + state.session.access_token },
          body: JSON.stringify({
            challenge_id: state.mfaChallenge.challengeId,
            code
          })
        }
      );
      state.mfaChallenge = null;
      await checkMfaOrEnterWorkbench(verified);
    } catch (err) {
      setAuthStatus("TOTP verification failed: " + err.message);
    }
  });

  document.getElementById("btn-mfa-rechallenge").addEventListener("click", async () => {
    if (!state.mfaChallenge?.factorId || !state.session?.access_token) return;
    try {
      await startTotpChallenge(state.mfaChallenge.factorId, state.session.access_token);
    } catch (err) {
      setAuthStatus("Could not request a new TOTP challenge: " + err.message);
    }
  });

  document.getElementById("btn-mfa-cancel").addEventListener("click", () => {
    showAuthPanel("");
  });

  document.getElementById("btn-copy-totp-secret").addEventListener("click", () => {
    copyInputValue("mfa-enroll-secret", "Setup key");
  });

  document.getElementById("btn-copy-totp-uri").addEventListener("click", () => {
    copyInputValue("mfa-enroll-uri", "Provisioning URI");
  });

  document.getElementById("mfa-enroll-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!state.mfaEnrollFactorId || !state.session?.access_token) return;
    const code = document.getElementById("mfa-enroll-code").value.trim();
    if (!/^\d{6}$/.test(code)) {
      setAuthStatus("Enter a 6-digit authenticator code to finish TOTP setup.");
      return;
    }

    setAuthStatus("Verifying new TOTP factor...");
    try {
      const challenge = await supabaseAuthRequest(
        "/auth/v1/factors/" + encodeURIComponent(state.mfaEnrollFactorId) + "/challenge",
        {
          method: "POST",
          headers: { Authorization: "Bearer " + state.session.access_token },
          body: JSON.stringify({})
        }
      );
      const verified = await supabaseAuthRequest(
        "/auth/v1/factors/" + encodeURIComponent(state.mfaEnrollFactorId) + "/verify",
        {
          method: "POST",
          headers: { Authorization: "Bearer " + state.session.access_token },
          body: JSON.stringify({
            challenge_id: challenge.id,
            code
          })
        }
      );
      state.mfaEnrollFactorId = null;
      await checkMfaOrEnterWorkbench(verified);
    } catch (err) {
      setAuthStatus("TOTP enrollment failed: " + err.message);
    }
  });

  document.getElementById("btn-mfa-enroll-cancel").addEventListener("click", () => {
    showAuthPanel("");
  });

  document.getElementById("btn-signout").addEventListener("click", async () => {
    if (state.session?.access_token) {
      await supabaseAuthRequest("/auth/v1/logout", {
        method: "POST",
        headers: { Authorization: "Bearer " + state.session.access_token }
      }).catch(() => {});
    }
    showAuthPanel("");
  });
}

async function init() {
  wireEvents();

  if (IS_DEMO) {
    document.getElementById("demo-banner").hidden = false;
    document.getElementById("workbench-tabs").hidden = false;
    document.getElementById("list-controls").hidden = false;
    document.getElementById("workbench").hidden = false;
    state.stories = DEMO_STORIES.map((c) =>
      normalizeStoryRecord({
        ...c,
        scores: { ...c.scores },
        code_scores: c.code_scores ? { ...c.code_scores } : null,
        model_self_scores: c.model_self_scores ? { ...c.model_self_scores } : null,
        hard_fail_reasons: [...c.hard_fail_reasons],
        validator_warnings: [...c.validator_warnings],
        extracted_ids: c.extracted_ids ? { ...c.extracted_ids } : null,
        editorial_transitions: [...c.editorial_transitions]
      })
    );
    renderQueue();
    return;
  }

  // Handle Supabase magic-link fragment callback and immediately scrub tokens from URL.
  if (window.location.hash && window.location.hash.includes("access_token=")) {
    const params = new URLSearchParams(window.location.hash.slice(1));
    const accessToken = params.get("access_token");
    const refreshToken = params.get("refresh_token");
    const expiresIn = Number(params.get("expires_in") || "3600");
    window.history.replaceState(null, "", window.location.pathname + window.location.search);
    if (accessToken) {
      try {
        await checkMfaOrEnterWorkbench({
          access_token: accessToken,
          refresh_token: refreshToken,
          expires_in: Number.isFinite(expiresIn) ? expiresIn : 3600
        });
        return;
      } catch (err) {
        showAuthPanel("Magic link sign-in failed: " + err.message);
        return;
      }
    }
  }

  const stored = loadStoredEditorSession();
  if (stored) {
    try {
      let sessionToRestore = stored;
      if (stored.expires_at && Date.now() >= stored.expires_at - 60000) {
        if (stored.refresh_token) {
          state.session = normalizeSession(stored, null);
          sessionToRestore = await refreshAccessToken();
        } else if (Date.now() >= stored.expires_at) {
          showAuthPanel("Session expired. Please sign in again.");
          return;
        }
      }
      await checkMfaOrEnterWorkbench(sessionToRestore);
      return;
    } catch (err) {
      showAuthPanel("Session expired. Please sign in again.");
      return;
    }
  }

  showAuthPanel("");
}

init();
