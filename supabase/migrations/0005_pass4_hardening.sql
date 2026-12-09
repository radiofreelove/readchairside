-- Chairside Pass 4 schema and source catalog hardening migration.
-- 1. Aligns public.admin_transition_story v_supportive_in_review_count parity
--    with v_supportive_count (retraction_status = 'clear' and
--    (is_supportive_care = true or cancer_tag = 'Supportive Care')).
-- 2. Retires/replaces the HTTP 404 NCI Research & Survivorship Blog Series feed
--    safely with respect to raw_candidates foreign keys.
-- 3. Upserts 3 live-verified HTTP 200 public-domain feeds (NCI CRCHD, NCI CGH,
--    and UK MHRA Drug Safety Update JSON API).
-- 4. Upgrades Europe PMC Open Access Oncology API to a fast permissive
--    CC-BY/CC0 title-scoped query with synonym=FALSE and updates NCBI PMC
--    config with an explicit CC-BY/CC0 license_filter.

-- 1. Replace public.admin_transition_story preserving exact signature and
--    permissions while fixing v_supportive_in_review_count parity.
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
      and retraction_status = 'clear'
      and (is_supportive_care = true or cancer_tag = 'Supportive Care')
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

-- 2. Replace or deactivate the HTTP 404 NCI Research & Survivorship Blog Series feed
--    safely with respect to any existing raw_candidates foreign keys.
update public.sources
set
  name = 'NCI Cancer Health Disparities & Survivorship Blog RSS',
  feed_url = 'https://www.cancer.gov/PublishedContent/RSS/about-nci/organization/crchd/blog.rss',
  source_kind = 'rss',
  jurisdiction = 'US_FDA',
  requires_primary_doi = false,
  is_general_feed = false,
  config = '{"publisher": "NCI", "is_supportive_care": true}'::jsonb,
  active = true
where feed_url = 'https://www.cancer.gov/PublishedContent/RSS/syndication/rss/blog-series.rss'
  and not exists (
    select 1
    from public.raw_candidates rc
    where rc.source_id = public.sources.id
  )
  and not exists (
    select 1
    from public.sources s2
    where s2.feed_url = 'https://www.cancer.gov/PublishedContent/RSS/about-nci/organization/crchd/blog.rss'
      and s2.id <> public.sources.id
  );

update public.sources
set
  active = false,
  config = config || '{"deactivated_reason": "http_404_retired"}'::jsonb
where feed_url = 'https://www.cancer.gov/PublishedContent/RSS/syndication/rss/blog-series.rss'
   or name = 'NCI Research & Survivorship Blog Series';

-- 3. Upgrade Europe PMC Open Access Oncology API in place for fast (~1.4s)
--    100% permissive CC-BY / CC0 retrieval with synonym=FALSE.
update public.sources
set
  name = 'Europe PMC Open Access Oncology API',
  feed_url = 'https://www.ebi.ac.uk/europepmc/webservices/rest/search?synonym=FALSE&query=(SRC%3AMED)%20AND%20(OPEN_ACCESS%3AY)%20AND%20(LICENSE%3A%22cc%20by%22%20OR%20LICENSE%3A%22cc0%22)%20AND%20(PUB_TYPE%3A%22Randomized%20Controlled%20Trial%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20III%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20II%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%22%20OR%20PUB_TYPE%3A%22Practice%20Guideline%22%20OR%20PUB_TYPE%3A%22Guideline%22)%20AND%20(TITLE%3A(cancer%20OR%20carcinoma%20OR%20oncology%20OR%20tumor%20OR%20tumour%20OR%20leukemia%20OR%20leukaemia%20OR%20lymphoma%20OR%20myeloma%20OR%20melanoma%20OR%20sarcoma%20OR%20glioma%20OR%20chemotherapy%20OR%20immunotherapy%20OR%20%22supportive%20care%22%20OR%20palliative))',
  source_kind = 'europe_pmc_query',
  jurisdiction = 'GLOBAL_TRIAL',
  requires_primary_doi = false,
  is_general_feed = false,
  config = '{"open_access_only": true, "synonym": false, "query_filter": "OPEN_ACCESS:Y", "query": "(SRC:MED) AND (OPEN_ACCESS:Y) AND (LICENSE:\"cc by\" OR LICENSE:\"cc0\") AND (PUB_TYPE:\"Randomized Controlled Trial\" OR PUB_TYPE:\"Clinical Trial, Phase III\" OR PUB_TYPE:\"Clinical Trial, Phase II\" OR PUB_TYPE:\"Clinical Trial\" OR PUB_TYPE:\"Practice Guideline\" OR PUB_TYPE:\"Guideline\") AND (TITLE:(cancer OR carcinoma OR oncology OR tumor OR tumour OR leukemia OR leukaemia OR lymphoma OR myeloma OR melanoma OR sarcoma OR glioma OR chemotherapy OR immunotherapy OR \"supportive care\" OR palliative))", "pubmed_fallback": true, "result_type": "core", "page_size": 25}'::jsonb,
  active = true
where (
    name = 'Europe PMC Open Access Oncology API'
    or source_kind = 'europe_pmc_query'
    or feed_url like 'https://www.ebi.ac.uk/europepmc/webservices/rest/search%'
  )
  and not exists (
    select 1
    from public.sources s2
    where s2.feed_url = 'https://www.ebi.ac.uk/europepmc/webservices/rest/search?synonym=FALSE&query=(SRC%3AMED)%20AND%20(OPEN_ACCESS%3AY)%20AND%20(LICENSE%3A%22cc%20by%22%20OR%20LICENSE%3A%22cc0%22)%20AND%20(PUB_TYPE%3A%22Randomized%20Controlled%20Trial%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20III%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20II%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%22%20OR%20PUB_TYPE%3A%22Practice%20Guideline%22%20OR%20PUB_TYPE%3A%22Guideline%22)%20AND%20(TITLE%3A(cancer%20OR%20carcinoma%20OR%20oncology%20OR%20tumor%20OR%20tumour%20OR%20leukemia%20OR%20leukaemia%20OR%20lymphoma%20OR%20myeloma%20OR%20melanoma%20OR%20sarcoma%20OR%20glioma%20OR%20chemotherapy%20OR%20immunotherapy%20OR%20%22supportive%20care%22%20OR%20palliative))'
      and s2.id <> public.sources.id
  );

-- 4. Upgrade NCBI PMC Open-Access Oncology & Supportive Care config with
--    explicit permissive CC-BY / CC0 license_filter at esearch time.
update public.sources
set
  config = config || '{"license_filter": "(\"cc by license\"[Filter] OR \"cc0 license\"[Filter])"}'::jsonb,
  active = true
where name = 'NCBI PMC Open-Access Oncology & Supportive Care'
   or (
     feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi'
     and (
       source_kind = 'pmc_oa_query'
       or config->>'db' = 'pmc'
       or config->>'adapter' = 'pmc_oa_query'
     )
   );

-- 5. Upsert the 3 live-verified HTTP 200 public-domain feeds and upgraded
--    Europe PMC and NCBI PMC sources.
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
    'NCI Cancer Health Disparities & Survivorship Blog RSS',
    'https://www.cancer.gov/PublishedContent/RSS/about-nci/organization/crchd/blog.rss',
    'rss',
    'US_FDA',
    false,
    false,
    '{"publisher": "NCI", "is_supportive_care": true}'::jsonb,
    true
  ),
  (
    'NCI Center for Global Health Oncology Blog RSS',
    'https://www.cancer.gov/PublishedContent/RSS/about-nci/organization/cgh/blog.rss',
    'rss',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"publisher": "NCI"}'::jsonb,
    true
  ),
  (
    'UK MHRA Drug Safety Update JSON API',
    'https://www.gov.uk/api/search.json?filter_format=drug_safety_update&order=-public_timestamp&count=15&fields=title,link,description,public_timestamp',
    'gov_uk_search_api',
    'UK_MHRA',
    false,
    true,
    '{"adapter": "gov_uk_search_api", "regulator": "MHRA", "safety_alerts": true}'::jsonb,
    true
  ),
  (
    'Europe PMC Open Access Oncology API',
    'https://www.ebi.ac.uk/europepmc/webservices/rest/search?synonym=FALSE&query=(SRC%3AMED)%20AND%20(OPEN_ACCESS%3AY)%20AND%20(LICENSE%3A%22cc%20by%22%20OR%20LICENSE%3A%22cc0%22)%20AND%20(PUB_TYPE%3A%22Randomized%20Controlled%20Trial%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20III%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20II%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%22%20OR%20PUB_TYPE%3A%22Practice%20Guideline%22%20OR%20PUB_TYPE%3A%22Guideline%22)%20AND%20(TITLE%3A(cancer%20OR%20carcinoma%20OR%20oncology%20OR%20tumor%20OR%20tumour%20OR%20leukemia%20OR%20leukaemia%20OR%20lymphoma%20OR%20myeloma%20OR%20melanoma%20OR%20sarcoma%20OR%20glioma%20OR%20chemotherapy%20OR%20immunotherapy%20OR%20%22supportive%20care%22%20OR%20palliative))',
    'europe_pmc_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"open_access_only": true, "synonym": false, "query_filter": "OPEN_ACCESS:Y", "query": "(SRC:MED) AND (OPEN_ACCESS:Y) AND (LICENSE:\"cc by\" OR LICENSE:\"cc0\") AND (PUB_TYPE:\"Randomized Controlled Trial\" OR PUB_TYPE:\"Clinical Trial, Phase III\" OR PUB_TYPE:\"Clinical Trial, Phase II\" OR PUB_TYPE:\"Clinical Trial\" OR PUB_TYPE:\"Practice Guideline\" OR PUB_TYPE:\"Guideline\") AND (TITLE:(cancer OR carcinoma OR oncology OR tumor OR tumour OR leukemia OR leukaemia OR lymphoma OR myeloma OR melanoma OR sarcoma OR glioma OR chemotherapy OR immunotherapy OR \"supportive care\" OR palliative))", "pubmed_fallback": true, "result_type": "core", "page_size": 25}'::jsonb,
    true
  ),
  (
    'NCBI PMC Open-Access Oncology & Supportive Care',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"adapter": "pmc_oa_query", "db": "pmc", "reldate": 45, "reldate_days": 45, "datetype": "edat", "retmax": 15, "open_access_only": true, "license_filter": "(\"cc by license\"[Filter] OR \"cc0 license\"[Filter])", "journals": ["Lancet Oncol", "J Clin Oncol", "JAMA Oncol", "Ann Oncol", "Nat Med", "NEJM Evid", "ESMO Open", "JCO Oncol Pract", "J Immunother Cancer", "Blood Adv", "Support Care Cancer", "J Pain Symptom Manage"]}'::jsonb,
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
