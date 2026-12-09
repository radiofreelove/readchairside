-- Chairside single-event science-desk migration:
-- 1. Reclassify the cumulative FDA conversion ledger as a reference source.
-- 2. Purge any unapproved (in_review / quarantined_auto) hub, archive,
--    roundup, or non-clinical institutional stories without touching published rows.
-- 3. Mark matching pending_vet rows in raw_candidates as rejected_prefilter.

-- 1. Reclassify cumulative FDA conversion ledger source.
update public.sources
set
  source_kind = 'reference',
  config = '{"consumer": "reference_ledger", "approval_pathway": "regular", "purpose": "historical_conversion_ledger"}'::jsonb
where feed_url = 'https://www.fda.gov/drugs/cancer-approvals/verified-clinical-benefit-cancer-accelerated-approvals';

-- 2. Purge unapproved hub/roundup/non-clinical cards from public.stories
--    (never touching status = 'published', 'rejected_human', or 'archived').
do $$
declare
  v_doomed_ids uuid[];
begin
  select array_agg(s.id)
  into v_doomed_ids
  from public.stories s
  where s.status in ('in_review', 'quarantined_auto')
    and (
      s.primary_source_url ~* '/(verified-clinical-benefit-cancer-accelerated-approvals|ongoing-cancer-accelerated-approvals|withdrawn-cancer-accelerated-approvals|other-cancer-accelerated-approvals|oncology-cancerhematologic-malignancies-approval-notifications)(/|\?|#|$)'
      or s.primary_source_url ~* '(^|//|\.)(archive-it\.org|web\.archive\.org)(/|:|\?|#|$)'
      or s.primary_source_url ~* '/government/collections(/|\?|#|$)'
      or s.headline ~* '\y(multiple|several|various|numerous)\s+(cancer\s+|oncology\s+)?(therapies|treatments|drugs|medicines|agents|approvals)\y'
      or s.headline ~* 'meeting\s+highlights\s+from\s+the'
      or s.headline ~* '\y(a\s+conversation\s+with|q\s*&\s*a\s+with|interview\s+with)\y'
      or s.headline ~* '\y(reflections\s+on\s+progress|top\s+priorities\s+from|year\s+in\s+review)\y'
      or s.headline ~* '\y(swears\s+in|sworn\s+in\s+as\s+director|named\s+director\s+of|appointed\s+director)\y'
      or s.headline ~* '\y(funding\s+opportunity|doubles\s+.*\s+research\s+funding|grant\s+awards?\s+announced)\y'
      or s.headline ~* '#medsafetyweek\y'
      or s.headline ~* '\y(regulatory\s+sandbox\s+for\s+ai|work[-\s]sharing\s+initiatives?|innovative\s+devices\s+access\s+pathway|use\s+of\s+real[-\s]world\s+data\s+in\s+clinical\s+studies\s+to\s+support\s+regulatory\s+decisions)\y'
      or exists (
        select 1
        from public.raw_candidates rc
        where rc.id = s.raw_candidate_id
          and (
            rc.external_url ~* '/(verified-clinical-benefit-cancer-accelerated-approvals|ongoing-cancer-accelerated-approvals|withdrawn-cancer-accelerated-approvals|other-cancer-accelerated-approvals|oncology-cancerhematologic-malignancies-approval-notifications)(/|\?|#|$)'
            or rc.external_url ~* '(^|//|\.)(archive-it\.org|web\.archive\.org)(/|:|\?|#|$)'
            or rc.external_url ~* '/government/collections(/|\?|#|$)'
            or rc.title ~* '\y(multiple|several|various|numerous)\s+(cancer\s+|oncology\s+)?(therapies|treatments|drugs|medicines|agents|approvals)\y'
            or rc.title ~* 'meeting\s+highlights\s+from\s+the'
            or rc.title ~* '\y(a\s+conversation\s+with|q\s*&\s*a\s+with|interview\s+with)\y'
            or rc.title ~* '\y(reflections\s+on\s+progress|top\s+priorities\s+from|year\s+in\s+review)\y'
            or rc.title ~* '\y(swears\s+in|sworn\s+in\s+as\s+director|named\s+director\s+of|appointed\s+director)\y'
            or rc.title ~* '\y(funding\s+opportunity|doubles\s+.*\s+research\s+funding|grant\s+awards?\s+announced)\y'
            or rc.title ~* '#medsafetyweek\y'
            or rc.title ~* '\y(regulatory\s+sandbox\s+for\s+ai|work[-\s]sharing\s+initiatives?|innovative\s+devices\s+access\s+pathway|use\s+of\s+real[-\s]world\s+data\s+in\s+clinical\s+studies\s+to\s+support\s+regulatory\s+decisions)\y'
          )
      )
    );

  if coalesce(array_length(v_doomed_ids, 1), 0) > 0 then
    update public.curation_audit_logs
    set story_id = null
    where story_id = any(v_doomed_ids);

    delete from public.stories
    where id = any(v_doomed_ids)
      and status in ('in_review', 'quarantined_auto');
  end if;
end $$;

-- 3. Mark matching pending_vet rows in raw_candidates as rejected_prefilter.
update public.raw_candidates
set ingest_status = 'rejected_prefilter'
where ingest_status = 'pending_vet'
  and (
    external_url ~* '/(verified-clinical-benefit-cancer-accelerated-approvals|ongoing-cancer-accelerated-approvals|withdrawn-cancer-accelerated-approvals|other-cancer-accelerated-approvals|oncology-cancerhematologic-malignancies-approval-notifications)(/|\?|#|$)'
    or external_url ~* '(^|//|\.)(archive-it\.org|web\.archive\.org)(/|:|\?|#|$)'
    or external_url ~* '/government/collections(/|\?|#|$)'
    or title ~* '\y(multiple|several|various|numerous)\s+(cancer\s+|oncology\s+)?(therapies|treatments|drugs|medicines|agents|approvals)\y'
    or title ~* 'meeting\s+highlights\s+from\s+the'
    or title ~* '\y(a\s+conversation\s+with|q\s*&\s*a\s+with|interview\s+with)\y'
    or title ~* '\y(reflections\s+on\s+progress|top\s+priorities\s+from|year\s+in\s+review)\y'
    or title ~* '\y(swears\s+in|sworn\s+in\s+as\s+director|named\s+director\s+of|appointed\s+director)\y'
    or title ~* '\y(funding\s+opportunity|doubles\s+.*\s+research\s+funding|grant\s+awards?\s+announced)\y'
    or title ~* '#medsafetyweek\y'
    or title ~* '\y(regulatory\s+sandbox\s+for\s+ai|work[-\s]sharing\s+initiatives?|innovative\s+devices\s+access\s+pathway|use\s+of\s+real[-\s]world\s+data\s+in\s+clinical\s+studies\s+to\s+support\s+regulatory\s+decisions)\y'
  );
