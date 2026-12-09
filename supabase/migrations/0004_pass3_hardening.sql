-- Chairside Pass 3 schema hardening migration.
-- Adds raw_candidates.license_tier with deterministic backfill, adds
-- sources.is_general_feed, widens sources.source_kind CHECK constraint for
-- gov_uk_search_api and pmc_oa_query, aligns public.admin_transition_story
-- supportive-care slot reservation with admin-stories/index.ts (2-slot target
-- dynamically capped by available in_review supportive-care drafts), and
-- upgrades the vetted clinical source catalog.

-- 1. Add license_tier to public.raw_candidates and backfill existing rows
alter table public.raw_candidates
  add column if not exists license_tier text not null default 'restricted'
    constraint raw_candidates_license_tier_check
    check (license_tier in ('public_domain', 'open_access', 'restricted'));

comment on column public.raw_candidates.license_tier is
  'Copyright/TDM tier for raw_text retention: public_domain, open_access, or restricted.';

update public.raw_candidates
set license_tier = case
  when raw_text_purge_after is null
   and (
     (
       external_url ~* '^https?://[^/]*\.gov(/|:|\?|$)'
       and external_url !~* '^https?://(pubmed|pmc)\.ncbi\.nlm\.nih\.gov(/|:|\?|$)'
     )
     or external_url ~* '^https?://([^/]*\.)?(gov\.uk|ema\.europa\.eu|canada\.ca)(/|:|\?|$)'
   ) then 'public_domain'
  when raw_text_purge_after is null then 'open_access'
  else 'restricted'
end;

-- 2. Add is_general_feed and widen public.sources.source_kind CHECK constraint
alter table public.sources
  add column if not exists is_general_feed boolean not null default false;

do $$
declare
  v_conname text;
begin
  for v_conname in
    select conname
    from pg_constraint
    where conrelid = 'public.sources'::regclass
      and contype = 'c'
      and pg_get_constraintdef(oid) ilike '%source_kind%'
  loop
    execute format('alter table public.sources drop constraint if exists %I', v_conname);
  end loop;

  alter table public.sources
    add constraint sources_source_kind_check
    check (
      source_kind in (
        'api',
        'rss',
        'atom',
        'html',
        'reference',
        'pubmed_query',
        'europe_pmc_query',
        'gov_uk_search_api',
        'pmc_oa_query'
      )
    );
end $$;

-- 3. Replace public.admin_transition_story so supportive-care slot reservation
--    matches admin-stories/index.ts 1-to-1 (cap 6, target supportive reserve 2,
--    dynamically bounded by supportive-care drafts currently in_review).
create or replace function public.admin_transition_story(
  p_story_id uuid,
  p_action text,
  p_actor_user_id uuid,
  p_expected_updated_at timestamptz,
  p_edition_date date default null,
  p_audit_note text default null,
  p_explicit_retraction_resolution boolean default false,
  p_correction_note text default null,
  p_retraction_outcome text default 'retracted'
)
returns public.stories
language plpgsql
security definer
set search_path = public
as $$
declare
  v_clean_audit_note text := nullif(btrim(coalesce(p_audit_note, '')), '');
  v_clean_correction_note text := nullif(btrim(coalesce(p_correction_note, '')), '');
  v_story public.stories%rowtype;
  v_updated public.stories%rowtype;
  v_target_edition_date date;
  v_published_count integer := 0;
  v_supportive_count integer := 0;
  v_remaining_slots integer := 0;
  v_needed_supportive integer := 0;
  v_supportive_in_review_count integer := 0;
  v_effective_reserve integer := 0;
  v_effective_is_supportive boolean := false;
  v_evidence_score integer := 0;
  v_relevance_score integer := 0;
  v_readability_score integer := 0;
  v_hope_score integer := 0;
begin
  if p_story_id is null then
    raise exception 'VALIDATION_ERROR: p_story_id is required.'
      using errcode = '22023';
  end if;

  if p_actor_user_id is null then
    raise exception 'VALIDATION_ERROR: p_actor_user_id is required.'
      using errcode = '22023';
  end if;

  if p_expected_updated_at is null then
    raise exception 'VALIDATION_ERROR: p_expected_updated_at is required.'
      using errcode = '22023';
  end if;

  if p_action is null or p_action not in (
    'approve',
    'reject',
    'archive',
    'rescue_quarantine',
    'confirm_retraction',
    'clear_retraction_flag'
  ) then
    raise exception 'VALIDATION_ERROR: unsupported action %.', coalesce(p_action, '<null>')
      using errcode = '22023';
  end if;

  -- Serialize edition-cap checks per edition date before row locking to prevent
  -- phantom reads and lock-order inversions during concurrent editorial approvals.
  if p_action = 'approve' and p_edition_date is not null then
    perform pg_advisory_xact_lock(
      hashtext('chairside_edition_cap'),
      hashtext(p_edition_date::text)
    );
  end if;

  select *
  into v_story
  from public.stories
  where id = p_story_id
  for update;

  if not found then
    raise exception 'NOT_FOUND: story % does not exist.', p_story_id
      using errcode = 'P0002';
  end if;

  if v_story.updated_at is distinct from p_expected_updated_at then
    raise exception 'CONFLICT: story was modified concurrently; refresh and retry.'
      using errcode = '40001';
  end if;

  select
    cal.evidence_stage_score,
    cal.human_relevance_score,
    cal.readability_score,
    cal.constructive_hope_score
  into
    v_evidence_score,
    v_relevance_score,
    v_readability_score,
    v_hope_score
  from public.curation_audit_logs cal
  where (
    cal.story_id = p_story_id
    or (v_story.raw_candidate_id is not null and cal.raw_candidate_id = v_story.raw_candidate_id)
  )
    and cal.event_type = 'ai_vet'
  order by cal.created_at desc
  limit 1;

  v_evidence_score := coalesce(v_evidence_score, 0);
  v_relevance_score := coalesce(v_relevance_score, 0);
  v_readability_score := coalesce(v_readability_score, 0);
  v_hope_score := coalesce(v_hope_score, 0);

  if p_action = 'approve' then
    if v_story.status not in ('in_review', 'published') then
      raise exception 'INVALID_TRANSITION: cannot approve story from status %.', v_story.status
        using errcode = 'P0001';
    end if;

    v_target_edition_date := coalesce(
      p_edition_date,
      v_story.edition_date,
      (now() at time zone 'UTC')::date
    );

    if p_edition_date is null or p_edition_date <> v_target_edition_date then
      perform pg_advisory_xact_lock(
        hashtext('chairside_edition_cap'),
        hashtext(v_target_edition_date::text)
      );
    end if;

    if v_story.retraction_status in ('retracted', 'withdrawn') then
      raise exception 'INVALID_TRANSITION: cannot approve story with retraction_status %.',
        v_story.retraction_status
        using errcode = 'P0001';
    end if;

    if v_story.retraction_status = 'flagged'
       and (not coalesce(p_explicit_retraction_resolution, false) or v_clean_audit_note is null) then
      raise exception 'RETRACTION_FLAGGED: flagged story requires p_explicit_retraction_resolution = true and non-empty p_audit_note.'
        using errcode = 'P0001';
    end if;

    perform 1
    from public.stories
    where edition_date = v_target_edition_date
      and status = 'published'
      and id <> p_story_id
    order by id
    for update;

    select
      count(*) filter (where retraction_status = 'clear'),
      count(*) filter (
        where retraction_status = 'clear'
          and (is_supportive_care or cancer_tag = 'Supportive Care')
      )
    into v_published_count, v_supportive_count
    from public.stories
    where edition_date = v_target_edition_date
      and status = 'published'
      and id <> p_story_id;

    v_remaining_slots := 6 - v_published_count;
    if v_remaining_slots <= 0 then
      raise exception 'EDITION_CAP_REACHED: edition % already has 6 clear published stories.',
        v_target_edition_date
        using errcode = 'P0001';
    end if;

    select count(*)
    into v_supportive_in_review_count
    from public.stories
    where status = 'in_review'
      and is_supportive_care = true
      and id <> p_story_id;

    v_needed_supportive := greatest(0, 2 - v_supportive_count);
    v_effective_reserve := least(
      v_remaining_slots,
      v_needed_supportive,
      v_supportive_in_review_count
    );
    v_effective_is_supportive := (
      v_story.is_supportive_care
      or v_story.cancer_tag = 'Supportive Care'
    );

    if not v_effective_is_supportive
       and v_remaining_slots <= v_effective_reserve
       and v_effective_reserve > 0 then
      raise exception 'SUPPORTIVE_CARE_RESERVED: remaining slot(s) in edition % are reserved for supportive care (% supportive-care slot(s) reserved out of % remaining).',
        v_target_edition_date,
        v_effective_reserve,
        v_remaining_slots
        using errcode = 'P0001';
    end if;

    update public.stories
    set
      status = 'published',
      edition_date = v_target_edition_date,
      reviewed_by = p_actor_user_id,
      reviewed_at = now(),
      published_at = coalesce(published_at, now()),
      archived_at = null,
      retraction_status = 'clear',
      retraction_checked_at = case
        when v_story.retraction_status = 'flagged' then now()
        else retraction_checked_at
      end,
      correction_note = coalesce(v_clean_correction_note, correction_note)
    where id = p_story_id
    returning * into v_updated;

    if v_story.raw_candidate_id is not null then
      update public.raw_candidates
      set raw_text_purge_after = coalesce(raw_text_purge_after, now() + interval '14 days')
      where id = v_story.raw_candidate_id;
    end if;

  elsif p_action = 'reject' then
    if v_story.status not in ('in_review', 'quarantined_auto') then
      raise exception 'INVALID_TRANSITION: cannot reject story from status %.', v_story.status
        using errcode = 'P0001';
    end if;

    update public.stories
    set
      status = 'rejected_human',
      reviewed_by = p_actor_user_id,
      reviewed_at = now()
    where id = p_story_id
    returning * into v_updated;

    if v_story.raw_candidate_id is not null then
      update public.raw_candidates
      set raw_text_purge_after = coalesce(raw_text_purge_after, now() + interval '14 days')
      where id = v_story.raw_candidate_id;
    end if;

  elsif p_action = 'archive' then
    if v_story.status not in ('published', 'in_review') then
      raise exception 'INVALID_TRANSITION: cannot archive story from status %.', v_story.status
        using errcode = 'P0001';
    end if;

    update public.stories
    set
      status = 'archived',
      archived_at = now(),
      reviewed_by = p_actor_user_id,
      reviewed_at = now()
    where id = p_story_id
    returning * into v_updated;

  elsif p_action = 'rescue_quarantine' then
    -- Note: public.editorial_status uses 'in_review' (not 'pending_review') for the human review queue.
    if v_story.status <> 'quarantined_auto' then
      raise exception 'INVALID_TRANSITION: rescue_quarantine requires status quarantined_auto, got %.',
        v_story.status
        using errcode = 'P0001';
    end if;

    update public.stories
    set
      status = 'in_review',
      reviewed_by = p_actor_user_id,
      reviewed_at = now()
    where id = p_story_id
    returning * into v_updated;

  elsif p_action = 'confirm_retraction' then
    if p_retraction_outcome is null or p_retraction_outcome not in ('retracted', 'withdrawn') then
      raise exception 'VALIDATION_ERROR: p_retraction_outcome must be retracted or withdrawn.'
        using errcode = '22023';
    end if;

    if coalesce(v_clean_audit_note, v_clean_correction_note) is null then
      raise exception 'VALIDATION_ERROR: confirm_retraction requires a non-empty audit or correction note.'
        using errcode = '22023';
    end if;

    update public.stories
    set
      retraction_status = p_retraction_outcome,
      retraction_checked_at = now(),
      status = case
        when v_story.status = 'published' then 'archived'::public.editorial_status
        else v_story.status
      end,
      archived_at = case
        when v_story.status = 'published' then coalesce(v_story.archived_at, now())
        else v_story.archived_at
      end,
      correction_note = coalesce(v_clean_correction_note, v_clean_audit_note, v_story.correction_note),
      reviewed_by = p_actor_user_id,
      reviewed_at = now()
    where id = p_story_id
    returning * into v_updated;

  elsif p_action = 'clear_retraction_flag' then
    if v_story.retraction_status <> 'flagged' then
      raise exception 'INVALID_TRANSITION: clear_retraction_flag requires retraction_status flagged, got %.',
        v_story.retraction_status
        using errcode = 'P0001';
    end if;

    if v_clean_audit_note is null then
      raise exception 'VALIDATION_ERROR: clear_retraction_flag requires a non-empty p_audit_note.'
        using errcode = '22023';
    end if;

    update public.stories
    set
      retraction_status = 'clear',
      retraction_checked_at = now(),
      correction_note = coalesce(v_clean_correction_note, v_story.correction_note),
      reviewed_by = p_actor_user_id,
      reviewed_at = now()
    where id = p_story_id
    returning * into v_updated;
  end if;

  insert into public.curation_audit_logs (
    raw_candidate_id,
    story_id,
    evidence_stage_score,
    human_relevance_score,
    readability_score,
    constructive_hope_score,
    hard_fail_triggered,
    hard_fail_reasons,
    validator_warnings,
    raw_llm_json,
    event_type,
    editorial_action,
    actor_user_id,
    audit_note,
    previous_status,
    new_status,
    previous_retraction_status,
    new_retraction_status
  ) values (
    v_story.raw_candidate_id,
    v_updated.id,
    v_evidence_score,
    v_relevance_score,
    v_readability_score,
    v_hope_score,
    false,
    '{}'::text[],
    '{}'::text[],
    jsonb_build_object(
      'action', p_action,
      'actor_user_id', p_actor_user_id,
      'expected_updated_at', p_expected_updated_at,
      'edition_date', v_updated.edition_date,
      'explicit_retraction_resolution', coalesce(p_explicit_retraction_resolution, false),
      'previous_status', v_story.status,
      'new_status', v_updated.status,
      'previous_retraction_status', v_story.retraction_status,
      'new_retraction_status', v_updated.retraction_status,
      'audit_note', coalesce(v_clean_audit_note, v_clean_correction_note)
    ),
    'editorial_transition',
    p_action,
    p_actor_user_id,
    coalesce(v_clean_audit_note, v_clean_correction_note),
    v_story.status,
    v_updated.status,
    v_story.retraction_status,
    v_updated.retraction_status
  );

  return v_updated;
end;
$$;

revoke all on function public.admin_transition_story(
  uuid,
  text,
  uuid,
  timestamptz,
  date,
  text,
  boolean,
  text,
  text
) from public, anon, authenticated;

grant execute on function public.admin_transition_story(
  uuid,
  text,
  uuid,
  timestamptz,
  date,
  text,
  boolean,
  text,
  text
) to service_role;

-- 4. Upgrade public.sources catalog in place (preserving existing source IDs / FKs)
--    and upsert the 5 newly vetted active sources.

-- 4a. Tag existing general regulatory feeds so prefilter applies oncology topic filtering.
update public.sources
set is_general_feed = true
where feed_url in (
  'https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/biologics/rss.xml',
  'https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/press-releases/rss.xml',
  'https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/medwatch/rss.xml',
  'https://api.fda.gov/drug/drugsfda.json',
  'https://www.ema.europa.eu/en/news.xml',
  'https://www.gov.uk/drug-safety-update.atom',
  'https://www.nice.org.uk/guidance/published?ngt=Technology%20appraisal%20guidance'
);

-- 4b. Deactivate the 2 broken/blocked feeds (UK NICE WAF 403 and 23.34 MB unpaginated Health Canada NOC dump).
update public.sources
set
  active = false,
  is_general_feed = true,
  config = config || '{"deactivated_reason": "waf_403_blocked"}'::jsonb
where feed_url like 'https://www.nice.org.uk/guidance/published%'
   or name = 'NICE Oncology Technology Appraisals';

update public.sources
set
  active = false,
  is_general_feed = false,
  config = config || '{"deactivated_reason": "unpaginated_23mb_dump"}'::jsonb
where feed_url = 'https://health-products.canada.ca/api/notice-of-compliance/noticeofcompliancemain/?lang=en&type=json'
   or name = 'Health Canada Notice of Compliance (NOC) API';

-- 4c. Update openFDA Drug Shortages API in place to include sort=update_date:desc&limit=100.
update public.sources
set
  feed_url = 'https://api.fda.gov/drug/shortages.json?sort=update_date:desc&limit=100',
  source_kind = 'api',
  jurisdiction = 'US_FDA',
  requires_primary_doi = false,
  is_general_feed = false,
  config = '{"is_supportive_care": true, "topic": "drug_shortages", "sort": "update_date:desc", "limit": 100}'::jsonb,
  active = true
where (
    name = 'openFDA Drug Shortages API'
    or feed_url in (
      'https://api.fda.gov/drug/shortages.json',
      'https://api.fda.gov/drug/shortages.json?sort=update_date:desc&limit=100'
    )
  )
  and not exists (
    select 1
    from public.sources s2
    where s2.feed_url = 'https://api.fda.gov/drug/shortages.json?sort=update_date:desc&limit=100'
      and s2.id <> public.sources.id
  );

-- 4d. Update all 5 PubMed queries in place to enforce reldate=45 and datetype=edat.
update public.sources
set
  feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%22Cochrane%20Database%20Syst%20Rev%22%5Bta%5D%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%22protocol%22%5Bti%5D%20NOT%20%22withdrawn%22%5Bti%5D',
  source_kind = 'pubmed_query',
  jurisdiction = 'GLOBAL_TRIAL',
  requires_primary_doi = false,
  is_general_feed = false,
  config = '{"tier": "1A", "reldate": 45, "reldate_days": 45, "datetype": "edat"}'::jsonb,
  active = true
where (
    name = 'PubMed Tier 1A Completed Cochrane Oncology & Supportive Care Reviews'
    or feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&retmax=25&term=%22Cochrane%20Database%20Syst%20Rev%22%5Bta%5D%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%22protocol%22%5Bti%5D%20NOT%20%22withdrawn%22%5Bti%5D'
  )
  and not exists (
    select 1
    from public.sources s2
    where s2.feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%22Cochrane%20Database%20Syst%20Rev%22%5Bta%5D%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%22protocol%22%5Bti%5D%20NOT%20%22withdrawn%22%5Bti%5D'
      and s2.id <> public.sources.id
  );

update public.sources
set
  feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D',
  source_kind = 'pubmed_query',
  jurisdiction = 'GLOBAL_TRIAL',
  requires_primary_doi = false,
  is_general_feed = false,
  config = '{"tier": "1B", "reldate": 45, "reldate_days": 45, "datetype": "edat"}'::jsonb,
  active = true
where (
    name = 'PubMed Tier 1B Clinical Oncology Journals'
    or feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D'
  )
  and not exists (
    select 1
    from public.sources s2
    where s2.feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D'
      and s2.id <> public.sources.id
  );

update public.sources
set
  feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%20OR%20%22Systematic%20Review%22%5Bpt%5D%20OR%20%22Meta-Analysis%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D',
  source_kind = 'pubmed_query',
  jurisdiction = 'GLOBAL_TRIAL',
  requires_primary_doi = false,
  is_general_feed = false,
  config = '{"tier": "1C", "reldate": 45, "reldate_days": 45, "datetype": "edat", "is_supportive_care": true}'::jsonb,
  active = true
where (
    name = 'PubMed Tier 1C Supportive Care Journals'
    or feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%20OR%20%22Systematic%20Review%22%5Bpt%5D%20OR%20%22Meta-Analysis%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D'
  )
  and not exists (
    select 1
    from public.sources s2
    where s2.feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%20OR%20%22Systematic%20Review%22%5Bpt%5D%20OR%20%22Meta-Analysis%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D'
      and s2.id <> public.sources.id
  );

update public.sources
set
  feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22carcinoma%22%5Btiab%5D%20OR%20%22leukemia%22%5Btiab%5D%20OR%20%22lymphoma%22%5Btiab%5D%20OR%20%22myeloma%22%5Btiab%5D%20OR%20%22melanoma%22%5Btiab%5D%20OR%20%22sarcoma%22%5Btiab%5D%20OR%20%22glioma%22%5Btiab%5D%20OR%20%22tumor%22%5Btiab%5D%20OR%20%22tumour%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22immunotherapy%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29',
  source_kind = 'pubmed_query',
  jurisdiction = 'GLOBAL_TRIAL',
  requires_primary_doi = false,
  is_general_feed = false,
  config = '{"tier": "1B-Epub", "lane": "epub_ahead_of_print", "reldate": 45, "reldate_days": 45, "datetype": "edat"}'::jsonb,
  active = true
where (
    name = 'PubMed Tier 1B-Epub Clinical Oncology Ahead-of-Print'
    or feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=10&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22carcinoma%22%5Btiab%5D%20OR%20%22leukemia%22%5Btiab%5D%20OR%20%22lymphoma%22%5Btiab%5D%20OR%20%22myeloma%22%5Btiab%5D%20OR%20%22melanoma%22%5Btiab%5D%20OR%20%22sarcoma%22%5Btiab%5D%20OR%20%22glioma%22%5Btiab%5D%20OR%20%22tumor%22%5Btiab%5D%20OR%20%22tumour%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22immunotherapy%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29'
  )
  and not exists (
    select 1
    from public.sources s2
    where s2.feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22carcinoma%22%5Btiab%5D%20OR%20%22leukemia%22%5Btiab%5D%20OR%20%22lymphoma%22%5Btiab%5D%20OR%20%22myeloma%22%5Btiab%5D%20OR%20%22melanoma%22%5Btiab%5D%20OR%20%22sarcoma%22%5Btiab%5D%20OR%20%22glioma%22%5Btiab%5D%20OR%20%22tumor%22%5Btiab%5D%20OR%20%22tumour%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22immunotherapy%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29'
      and s2.id <> public.sources.id
  );

update public.sources
set
  feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22radiation%22%5Btiab%5D%20OR%20%22palliative%22%5Btiab%5D%20OR%20%22supportive%20care%22%5Btiab%5D%20OR%20%22survivorship%22%5Btiab%5D%20OR%20%22neutropenia%22%5Btiab%5D%20OR%20%22nausea%22%5Btiab%5D%20OR%20%22neuropathy%22%5Btiab%5D%20OR%20%22pain%22%5Btiab%5D%20OR%20%22fatigue%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22systematic%20review%22%5Btiab%5D%20OR%20%22meta-analysis%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29',
  source_kind = 'pubmed_query',
  jurisdiction = 'GLOBAL_TRIAL',
  requires_primary_doi = false,
  is_general_feed = false,
  config = '{"tier": "1C-Epub", "lane": "epub_ahead_of_print", "reldate": 45, "reldate_days": 45, "datetype": "edat", "is_supportive_care": true}'::jsonb,
  active = true
where (
    name = 'PubMed Tier 1C-Epub Supportive Care Ahead-of-Print'
    or feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=10&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22radiation%22%5Btiab%5D%20OR%20%22palliative%22%5Btiab%5D%20OR%20%22supportive%20care%22%5Btiab%5D%20OR%20%22survivorship%22%5Btiab%5D%20OR%20%22neutropenia%22%5Btiab%5D%20OR%20%22nausea%22%5Btiab%5D%20OR%20%22neuropathy%22%5Btiab%5D%20OR%20%22pain%22%5Btiab%5D%20OR%20%22fatigue%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22systematic%20review%22%5Btiab%5D%20OR%20%22meta-analysis%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29'
  )
  and not exists (
    select 1
    from public.sources s2
    where s2.feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22radiation%22%5Btiab%5D%20OR%20%22palliative%22%5Btiab%5D%20OR%20%22supportive%20care%22%5Btiab%5D%20OR%20%22survivorship%22%5Btiab%5D%20OR%20%22neutropenia%22%5Btiab%5D%20OR%20%22nausea%22%5Btiab%5D%20OR%20%22neuropathy%22%5Btiab%5D%20OR%20%22pain%22%5Btiab%5D%20OR%20%22fatigue%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22systematic%20review%22%5Btiab%5D%20OR%20%22meta-analysis%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29'
      and s2.id <> public.sources.id
  );

-- Catch-all for any additional active PubMed esearch rows (e.g. custom Tier 1D rows)
update public.sources
set
  config = config || '{"reldate": 45, "reldate_days": 45, "datetype": "edat"}'::jsonb
where source_kind = 'pubmed_query'
  and active = true
  and coalesce(config->>'db', 'pubmed') = 'pubmed'
  and not (config @> '{"reldate": 45, "datetype": "edat"}'::jsonb);

-- 4e. Update Europe PMC Open Access Oncology API in place to use the fast sub-second query
--     (synonym=FALSE, SRC:MED, OPEN_ACCESS:Y, clinical trial / randomized / guideline
--     publication types, cancer/oncology/supportive-care title/journal terms, no MESH:"Neoplasms").
update public.sources
set
  feed_url = 'https://www.ebi.ac.uk/europepmc/webservices/rest/search?synonym=FALSE&query=(TITLE%3A(cancer%20OR%20carcinoma%20OR%20oncology%20OR%20tumor%20OR%20tumour%20OR%20leukemia%20OR%20leukaemia%20OR%20lymphoma%20OR%20myeloma%20OR%20melanoma%20OR%20sarcoma%20OR%20glioma%20OR%20chemotherapy%20OR%20immunotherapy%20OR%20%22supportive%20care%22%20OR%20palliative)%20OR%20JOURNAL%3A(%22Lancet%20Oncol%22%20OR%20%22J%20Clin%20Oncol%22%20OR%20%22JAMA%20Oncol%22%20OR%20%22Ann%20Oncol%22%20OR%20%22Blood%20Adv%22%20OR%20%22ESMO%20Open%22%20OR%20%22J%20Immunother%20Cancer%22%20OR%20%22Support%20Care%20Cancer%22%20OR%20%22J%20Pain%20Symptom%20Manage%22))%20AND%20(PUB_TYPE%3A%22Randomized%20Controlled%20Trial%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20III%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20II%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%22%20OR%20PUB_TYPE%3A%22Practice%20Guideline%22%20OR%20PUB_TYPE%3A%22Guideline%22)%20AND%20SRC%3AMED%20AND%20OPEN_ACCESS%3AY',
  source_kind = 'europe_pmc_query',
  jurisdiction = 'GLOBAL_TRIAL',
  requires_primary_doi = false,
  is_general_feed = false,
  config = '{"open_access_only": true, "synonym": false, "query_filter": "OPEN_ACCESS:Y", "query": "(TITLE:(cancer OR carcinoma OR oncology OR tumor OR tumour OR leukemia OR leukaemia OR lymphoma OR myeloma OR melanoma OR sarcoma OR glioma OR chemotherapy OR immunotherapy OR \"supportive care\" OR palliative) OR JOURNAL:(\"Lancet Oncol\" OR \"J Clin Oncol\" OR \"JAMA Oncol\" OR \"Ann Oncol\" OR \"Blood Adv\" OR \"ESMO Open\" OR \"J Immunother Cancer\" OR \"Support Care Cancer\" OR \"J Pain Symptom Manage\")) AND (PUB_TYPE:\"Randomized Controlled Trial\" OR PUB_TYPE:\"Clinical Trial, Phase III\" OR PUB_TYPE:\"Clinical Trial, Phase II\" OR PUB_TYPE:\"Clinical Trial\" OR PUB_TYPE:\"Practice Guideline\" OR PUB_TYPE:\"Guideline\") AND SRC:MED AND OPEN_ACCESS:Y", "pubmed_fallback": true, "result_type": "core", "page_size": 25}'::jsonb,
  active = true
where (
    name = 'Europe PMC Open Access Oncology API'
    or feed_url = 'https://www.ebi.ac.uk/europepmc/webservices/rest/search'
    or source_kind = 'europe_pmc_query'
  )
  and not exists (
    select 1
    from public.sources s2
    where s2.feed_url = 'https://www.ebi.ac.uk/europepmc/webservices/rest/search?synonym=FALSE&query=(TITLE%3A(cancer%20OR%20carcinoma%20OR%20oncology%20OR%20tumor%20OR%20tumour%20OR%20leukemia%20OR%20leukaemia%20OR%20lymphoma%20OR%20myeloma%20OR%20melanoma%20OR%20sarcoma%20OR%20glioma%20OR%20chemotherapy%20OR%20immunotherapy%20OR%20%22supportive%20care%22%20OR%20palliative)%20OR%20JOURNAL%3A(%22Lancet%20Oncol%22%20OR%20%22J%20Clin%20Oncol%22%20OR%20%22JAMA%20Oncol%22%20OR%20%22Ann%20Oncol%22%20OR%20%22Blood%20Adv%22%20OR%20%22ESMO%20Open%22%20OR%20%22J%20Immunother%20Cancer%22%20OR%20%22Support%20Care%20Cancer%22%20OR%20%22J%20Pain%20Symptom%20Manage%22))%20AND%20(PUB_TYPE%3A%22Randomized%20Controlled%20Trial%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20III%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20II%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%22%20OR%20PUB_TYPE%3A%22Practice%20Guideline%22%20OR%20PUB_TYPE%3A%22Guideline%22)%20AND%20SRC%3AMED%20AND%20OPEN_ACCESS%3AY'
      and s2.id <> public.sources.id
  );

-- 4f. Upsert the upgraded sources and 5 newly vetted active sources.
--     Note: Health Canada uses canonical jurisdiction 'HEALTH_CANADA' to match
--     sources_jurisdiction_check, stories_jurisdiction_check, and science_editor_prompt.ts.
insert into public.sources (
  name,
  feed_url,
  source_kind,
  jurisdiction,
  requires_primary_doi,
  is_general_feed,
  config,
  active
) values
  (
    'PubMed Tier 1A Completed Cochrane Oncology & Supportive Care Reviews',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%22Cochrane%20Database%20Syst%20Rev%22%5Bta%5D%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%22protocol%22%5Bti%5D%20NOT%20%22withdrawn%22%5Bti%5D',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"tier": "1A", "reldate": 45, "reldate_days": 45, "datetype": "edat"}'::jsonb,
    true
  ),
  (
    'PubMed Tier 1B Clinical Oncology Journals',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"tier": "1B", "reldate": 45, "reldate_days": 45, "datetype": "edat"}'::jsonb,
    true
  ),
  (
    'PubMed Tier 1C Supportive Care Journals',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%20OR%20%22Systematic%20Review%22%5Bpt%5D%20OR%20%22Meta-Analysis%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"tier": "1C", "reldate": 45, "reldate_days": 45, "datetype": "edat", "is_supportive_care": true}'::jsonb,
    true
  ),
  (
    'PubMed Tier 1B-Epub Clinical Oncology Ahead-of-Print',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22carcinoma%22%5Btiab%5D%20OR%20%22leukemia%22%5Btiab%5D%20OR%20%22lymphoma%22%5Btiab%5D%20OR%20%22myeloma%22%5Btiab%5D%20OR%20%22melanoma%22%5Btiab%5D%20OR%20%22sarcoma%22%5Btiab%5D%20OR%20%22glioma%22%5Btiab%5D%20OR%20%22tumor%22%5Btiab%5D%20OR%20%22tumour%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22immunotherapy%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"tier": "1B-Epub", "lane": "epub_ahead_of_print", "reldate": 45, "reldate_days": 45, "datetype": "edat"}'::jsonb,
    true
  ),
  (
    'PubMed Tier 1C-Epub Supportive Care Ahead-of-Print',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22radiation%22%5Btiab%5D%20OR%20%22palliative%22%5Btiab%5D%20OR%20%22supportive%20care%22%5Btiab%5D%20OR%20%22survivorship%22%5Btiab%5D%20OR%20%22neutropenia%22%5Btiab%5D%20OR%20%22nausea%22%5Btiab%5D%20OR%20%22neuropathy%22%5Btiab%5D%20OR%20%22pain%22%5Btiab%5D%20OR%20%22fatigue%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22systematic%20review%22%5Btiab%5D%20OR%20%22meta-analysis%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"tier": "1C-Epub", "lane": "epub_ahead_of_print", "reldate": 45, "reldate_days": 45, "datetype": "edat", "is_supportive_care": true}'::jsonb,
    true
  ),
  (
    'Europe PMC Open Access Oncology API',
    'https://www.ebi.ac.uk/europepmc/webservices/rest/search?synonym=FALSE&query=(TITLE%3A(cancer%20OR%20carcinoma%20OR%20oncology%20OR%20tumor%20OR%20tumour%20OR%20leukemia%20OR%20leukaemia%20OR%20lymphoma%20OR%20myeloma%20OR%20melanoma%20OR%20sarcoma%20OR%20glioma%20OR%20chemotherapy%20OR%20immunotherapy%20OR%20%22supportive%20care%22%20OR%20palliative)%20OR%20JOURNAL%3A(%22Lancet%20Oncol%22%20OR%20%22J%20Clin%20Oncol%22%20OR%20%22JAMA%20Oncol%22%20OR%20%22Ann%20Oncol%22%20OR%20%22Blood%20Adv%22%20OR%20%22ESMO%20Open%22%20OR%20%22J%20Immunother%20Cancer%22%20OR%20%22Support%20Care%20Cancer%22%20OR%20%22J%20Pain%20Symptom%20Manage%22))%20AND%20(PUB_TYPE%3A%22Randomized%20Controlled%20Trial%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20III%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20II%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%22%20OR%20PUB_TYPE%3A%22Practice%20Guideline%22%20OR%20PUB_TYPE%3A%22Guideline%22)%20AND%20SRC%3AMED%20AND%20OPEN_ACCESS%3AY',
    'europe_pmc_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"open_access_only": true, "synonym": false, "query_filter": "OPEN_ACCESS:Y", "query": "(TITLE:(cancer OR carcinoma OR oncology OR tumor OR tumour OR leukemia OR leukaemia OR lymphoma OR myeloma OR melanoma OR sarcoma OR glioma OR chemotherapy OR immunotherapy OR \"supportive care\" OR palliative) OR JOURNAL:(\"Lancet Oncol\" OR \"J Clin Oncol\" OR \"JAMA Oncol\" OR \"Ann Oncol\" OR \"Blood Adv\" OR \"ESMO Open\" OR \"J Immunother Cancer\" OR \"Support Care Cancer\" OR \"J Pain Symptom Manage\")) AND (PUB_TYPE:\"Randomized Controlled Trial\" OR PUB_TYPE:\"Clinical Trial, Phase III\" OR PUB_TYPE:\"Clinical Trial, Phase II\" OR PUB_TYPE:\"Clinical Trial\" OR PUB_TYPE:\"Practice Guideline\" OR PUB_TYPE:\"Guideline\") AND SRC:MED AND OPEN_ACCESS:Y", "pubmed_fallback": true, "result_type": "core", "page_size": 25}'::jsonb,
    true
  ),
  (
    'openFDA Drug Shortages API',
    'https://api.fda.gov/drug/shortages.json?sort=update_date:desc&limit=100',
    'api',
    'US_FDA',
    false,
    false,
    '{"is_supportive_care": true, "topic": "drug_shortages", "sort": "update_date:desc", "limit": 100}'::jsonb,
    true
  ),
  (
    'NCBI PMC Open-Access Oncology & Supportive Care',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"adapter": "pmc_oa_query", "db": "pmc", "reldate": 45, "reldate_days": 45, "datetype": "edat", "retmax": 15, "open_access_only": true, "journals": ["Lancet Oncol", "J Clin Oncol", "JAMA Oncol", "Ann Oncol", "Nat Med", "NEJM Evid", "ESMO Open", "JCO Oncol Pract", "J Immunother Cancer", "Blood Adv", "Support Care Cancer", "J Pain Symptom Manage"]}'::jsonb,
    true
  ),
  (
    'EMA New Human Medicines (EPAR)',
    'https://www.ema.europa.eu/en/human-medicine-new.xml',
    'rss',
    'EU_EMA',
    false,
    true,
    '{"regulator": "EMA", "feed_type": "epar_new_human_medicines"}'::jsonb,
    true
  ),
  (
    'UK MHRA Oncology & Safety Search API',
    'https://www.gov.uk/api/search.json?q=cancer+OR+oncology+OR+tumour+OR+leukaemia+OR+lymphoma+OR+myeloma+OR+carcinoma&filter_organisations=medicines-and-healthcare-products-regulatory-agency&order=-public_timestamp&count=15&fields=title,link,description,public_timestamp',
    'api',
    'UK_MHRA',
    false,
    false,
    '{"adapter": "gov_uk_search_api", "regulator": "MHRA", "safety_alerts": true}'::jsonb,
    true
  ),
  (
    'Health Canada Health Product Alerts & Recalls',
    'https://recalls-rappels.canada.ca/en/feed/health-products-alerts-recalls',
    'rss',
    'HEALTH_CANADA',
    false,
    true,
    '{"regulator": "Health Canada", "safety_alerts": true}'::jsonb,
    true
  ),
  (
    'NCI Research & Survivorship Blog Series',
    'https://www.cancer.gov/PublishedContent/RSS/syndication/rss/blog-series.rss',
    'rss',
    'US_FDA',
    false,
    false,
    '{"publisher": "NCI", "is_supportive_care": true}'::jsonb,
    true
  )
on conflict (feed_url) do update set
  name = excluded.name,
  source_kind = excluded.source_kind,
  jurisdiction = excluded.jurisdiction,
  requires_primary_doi = excluded.requires_primary_doi,
  is_general_feed = excluded.is_general_feed,
  config = excluded.config,
  active = excluded.active;
