-- Chairside Pass 2 schema hardening migration.
-- Adds source jurisdiction/config metadata, raw_candidates poison-pill & TDM
-- retention tracking, H-B1 public.published_stories view + column-level
-- privilege lockdown (blocking anon/authenticated reads of reviewed_by and
-- internal editorial columns), hot operational indexes, atomic
-- public.admin_transition_story RPC, and purge_expired_raw_candidate_texts().

-- 1. Expand public.sources metadata and source_kind constraint for global registry
alter table public.sources
  add column if not exists jurisdiction text not null default 'GLOBAL_TRIAL'
    constraint sources_jurisdiction_check
    check (jurisdiction in ('US_FDA', 'GLOBAL_TRIAL', 'EU_EMA', 'UK_MHRA', 'HEALTH_CANADA')),
  add column if not exists requires_primary_doi boolean not null default false,
  add column if not exists config jsonb not null default '{}'::jsonb;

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
    check (source_kind in ('api', 'rss', 'atom', 'html', 'reference', 'pubmed_query', 'europe_pmc_query'));
end $$;

-- 2. Harden public.raw_candidates with source timestamps, poison-pill counters, and TDM purge window
alter table public.raw_candidates
  add column if not exists source_published_at timestamptz,
  add column if not exists vet_attempts integer not null default 0
    constraint raw_candidates_vet_attempts_check
    check (vet_attempts >= 0),
  add column if not exists last_vet_error text,
  add column if not exists raw_text_purge_after timestamptz;

-- Note: raw_candidates.status is the editorial_status enum from 0001_initial_schema.sql,
-- whereas raw_candidates.ingest_status (added in 0002_hardening.sql) is the text queue
-- state column constrained by raw_candidates_ingest_status_check.
do $$
declare
  v_conname text;
begin
  for v_conname in
    select conname
    from pg_constraint
    where conrelid = 'public.raw_candidates'::regclass
      and contype = 'c'
      and pg_get_constraintdef(oid) ilike '%ingest_status%'
  loop
    execute format('alter table public.raw_candidates drop constraint if exists %I', v_conname);
  end loop;

  alter table public.raw_candidates
    add constraint raw_candidates_ingest_status_check
    check (
      ingest_status in (
        'pending_vet',
        'vetted_pass',
        'vetted_fail',
        'skipped_duplicate',
        'vet_failed',
        'vetted',
        'rejected_prefilter',
        'duplicate'
      )
    );
end $$;

-- 3. Add editor_grounding_notes and enforce H-B1 public view + column-level privilege boundary
alter table public.stories
  add column if not exists editor_grounding_notes text;

-- Safe public reader projection (23 columns). Excludes internal editorial/audit
-- columns: raw_candidate_id, reviewed_by, reviewed_at, archived_at,
-- retraction_checked_at, and editor_grounding_notes.
create or replace view public.published_stories
  with (security_invoker = true)
as
select
  id,
  edition_date,
  status,
  badge,
  cancer_tag,
  headline,
  why_it_matters,
  layer_two_body,
  study_context,
  primary_source_label,
  primary_source_url,
  source_name,
  source_published_at,
  evidence_stage,
  jurisdiction,
  approval_pathway,
  is_supportive_care,
  nod_count,
  retraction_status,
  correction_note,
  published_at,
  created_at,
  updated_at
from public.stories
where status = 'published'
  and retraction_status = 'clear';

revoke all on public.published_stories from public, anon, authenticated;
grant select on public.published_stories to anon, authenticated;

-- Immediately revoke table-level SELECT on public.stories from anon/authenticated and
-- grant column-level SELECT strictly on the 23 safe public columns so reviewed_by
-- (auth.users UUID) and internal audit timestamps can never be queried directly.
-- Note: GET /rest/v1/published_stories?select=*... works immediately via
-- security_invoker = true + column-level grants; Prompt 6 switches Flutter
-- CachedRestFeedRepository from /rest/v1/stories?select=* to /rest/v1/published_stories?select=*
-- (since PostgreSQL rejects SELECT * on a table without table-level SELECT).
revoke select on table public.stories from anon, authenticated;
grant select (
  id,
  edition_date,
  status,
  badge,
  cancer_tag,
  headline,
  why_it_matters,
  layer_two_body,
  study_context,
  primary_source_label,
  primary_source_url,
  source_name,
  source_published_at,
  evidence_stage,
  jurisdiction,
  approval_pathway,
  is_supportive_care,
  nod_count,
  retraction_status,
  correction_note,
  published_at,
  created_at,
  updated_at
) on table public.stories to anon, authenticated;

-- 4. Extend public.curation_audit_logs for editorial transition audit records
alter table public.curation_audit_logs
  add column if not exists event_type text not null default 'ai_vet'
    constraint curation_audit_logs_event_type_check
    check (event_type in ('ai_vet', 'editorial_transition')),
  add column if not exists editorial_action text,
  add column if not exists actor_user_id uuid,
  add column if not exists audit_note text,
  add column if not exists previous_status public.editorial_status,
  add column if not exists new_status public.editorial_status,
  add column if not exists previous_retraction_status text,
  add column if not exists new_retraction_status text;

-- 5. Hot operational indexes
create index if not exists idx_stories_status_edition_date
  on public.stories (status, edition_date desc);

create index if not exists idx_curation_audit_logs_story_id
  on public.curation_audit_logs (story_id, created_at desc);

create index if not exists idx_raw_candidates_pending_vet
  on public.raw_candidates (ingest_status, vet_attempts, fetched_at asc);

-- 6. Atomic editorial story transition RPC (service_role only)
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
  v_story_is_supportive boolean := false;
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

    v_needed_supportive := greatest(0, 1 - v_supportive_count);
    v_story_is_supportive := (v_story.is_supportive_care or v_story.cancer_tag = 'Supportive Care');

    if v_needed_supportive > 0
       and not v_story_is_supportive
       and v_remaining_slots <= v_needed_supportive then
      raise exception 'SUPPORTIVE_CARE_RESERVED: remaining slot(s) in edition % are reserved for supportive care.',
        v_target_edition_date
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

-- 7. Maintenance function to purge expired raw candidate texts (service_role only)
create or replace function public.purge_expired_raw_candidate_texts()
returns integer
language plpgsql
security definer
set search_path = public
as $$
declare
  v_purged_count integer := 0;
begin
  update public.raw_candidates
  set raw_text = '[purged post-editorial-decision per TDM retention policy]'
  where raw_text_purge_after is not null
    and raw_text_purge_after <= now()
    and ingest_status <> 'pending_vet'
    and raw_text <> '[purged post-editorial-decision per TDM retention policy]';

  get diagnostics v_purged_count = row_count;
  return v_purged_count;
end;
$$;

revoke all on function public.purge_expired_raw_candidate_texts() from public, anon, authenticated;
grant execute on function public.purge_expired_raw_candidate_texts() to service_role;
