# Clinical validation and scoring

`chairside-validator` holds every clinical and editorial rule. The pipeline runs it on model drafts, and the admin Worker runs it again on every editor edit, so a story cannot reach readers without passing it. Full reference: [`docs/CLINICAL_VALIDATION_AND_PIPELINE.md`](https://github.com/radiofreelove/readchairside/blob/main/docs/CLINICAL_VALIDATION_AND_PIPELINE.md).

## Prefilter reason codes

| Code | Meaning |
| --- | --- |
| `paywalled_stat_plus`, `paywall_or_stub_snippet` | Paywall teaser or fewer than 40 substantive words |
| `hospital_promotional_marketing` | Hospital promotion |
| `press_wire` | PR Newswire, Business Wire, GlobeNewswire, EurekAlert, Accesswire |
| `blocked_index_or_roundup` | Hub, index, archive, or multi-drug roundup |
| `epidemiology_scare_headline` | Population-risk scare headline |
| `blocked_protocol`, `blocked_erratum`, `blocked_commentary`, `blocked_recall` | Not a results report |
| `non_oncology_general_feed` | Off-topic item from a general feed |
| `preclinical_title`, `preclinical_no_human_markers` | Animal or cell-line only |
| `missing_published_date`, `invalid_future_published_date` | Undated or dated far in the future |
| `stale_item_over_30d`, `stale_guideline_over_90d` | Outside the freshness window |

## Draft validation

`validate_draft` returns `{ valid, errors, warnings, draft }`.

**Source URL lock.** `primary_source_url` is replaced with the candidate's original `external_url`, which must be a valid `https://` URL. Editors cannot point a story at a different page.

**Banned stems.** Twelve rules, each with only the listed exceptions:

| Rule | Allowed clinical uses |
| --- | --- |
| `cure` | none |
| `miracle` | none |
| `breakthrough` | breakthrough pain (including cancer pain), nausea, emesis, seizures, bleeding, infections, hemolysis; "breakthrough therapy designation"; "FDA breakthrough therapy" |
| `game_changer`, `magic_bullet`, `silver_bullet`, `war_on_cancer` | none |
| `fighting` | "infection-fighting white blood cells" or "neutrophils" |
| `battling`, `warrior`, `lose_the_battle`, `revolutionary` | none |

**Typography.** No `!`, no em or en dashes, no curly quotes, no leftover placeholders like `[TBD]`.

**Length budgets.**

| Field | Words | Sentences |
| --- | --- | --- |
| badge | 12 | none |
| headline | 24 | 1 |
| layer 1 (why it matters) | 100 | 4 |
| layer 2 | 160 | 6 |
| study context | 140 | 5 |
| correction note | 80 | none |

**Numeric grounding.** Every number in the draft must be in the source (title and text, ClinicalTrials.gov text, registered primary outcomes, or the editor's grounding notes). Both sides are normalized first: `.68` to `0.68`, `1,074` to `1074`, `24.0` to `24`, Roman and Arabic phase and stage numerals with sub-labels, number words, and "half" (as 50 or 0.5) only for cohort proportions, never "half-life". `95% CI` values are masked.

**Units and endpoints.** Percentages, hazard ratios, and durations must match the same unit in the source. A hazard-ratio complement, `100 * (1 - HR)`, is allowed only in a sentence that talks about relative risk or `HR`. Each number is attributed to `OS`, `PFS`, `EFS`, `RESPONSE`, or `SAFETY_AE` by sentence, so a PFS figure cannot be described as survival. `X vs Y` pairs must appear together in the source and keep their direction.

**Absolute figures.** Relative-reduction or `HR` framing requires an absolute number somewhere in the draft, and in Layer 1 itself when the headline or Layer 1 uses that framing. Headlines that bundle several therapies are rejected.

## Scoring

Four subscores, each `0..=25`, are computed from the source by code and compared with the model's self-scores. The final value of each is `min(code, model)`.

| Subscore | Code basis |
| --- | --- |
| Evidence stage | Verified evidence stage (the model's claim can be downgraded) |
| Human relevance | Patient presence, randomization, efficacy or safety content, disease specificity, cohort size |
| Readability | Sentence length, layer lengths, unexplained acronyms, jargon |
| Constructive hope | Regulatory or guideline status, safety relevance, verified survival benefit, effect size |

**Overall survival check.** `has_verified_survival_benefit` needs one source sentence with a positive, mature OS result. "Per os" (oral dosing) is rewritten to "by mouth" first, and sentences that are negated, immature, secondary-only, or show `HR >= 0.95`, `p >= 0.05`, or a confidence interval crossing 1 are ignored.

**Caps.**

- Surrogate-only results (PFS, ORR) with a median gain under 3.0 months and no `HR` or `HR >= 0.78`, and with no OS benefit, approval, guideline, safety alert, or supportive-care benefit, are capped at 14 hope points (`marginal_surrogate_magnitude_cap`).
- Phase 1 and real-world studies under 40 participants are capped at 15 (`early_small_cohort_hope_cap`).

**The gate.**

```rust
composite >= 76 && evidence_stage_score >= 15 && constructive_hope_score >= 18 && !hard_fail_triggered
```

A capped hope score of 14 cannot pass, so marginal surrogate-only results do not reach the automated review queue.

**Audit note.** When code lowers a stage or score, the rationale gets a suffix such as `[Deterministic audit: stage phase_3_trial -> phase_2_trial; scores clamped 88 -> 80 (hope 22 -> 14: marginal_surrogate_magnitude_cap)]`, which editors see on the card.

## Tests

The validator has 43 tests across [`post_validator_parity.rs`](https://github.com/radiofreelove/readchairside/blob/main/crates/chairside-validator/tests/post_validator_parity.rs), [`prefilter_and_scorer_parity.rs`](https://github.com/radiofreelove/readchairside/blob/main/crates/chairside-validator/tests/prefilter_and_scorer_parity.rs), [`pass6_regressions.rs`](https://github.com/radiofreelove/readchairside/blob/main/crates/chairside-validator/tests/pass6_regressions.rs), and unit tests. Most are table-driven and cover each exception and survival pattern above.
