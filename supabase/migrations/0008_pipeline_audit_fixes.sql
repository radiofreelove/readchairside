-- Chairside pipeline audit fixes migration (0008):
-- 1. Add 'vet_failed' to public.editorial_status so repeated content-block
--    failures persist without constraint errors.
-- 2. Add source fetch health tracking columns on public.sources.
-- 3. Add newest-first partial index on pending_vet candidates.
-- 4. Expire stale pending_vet backlog and heal recent infra/config-penalized rows.
-- 5. Add service-role-only helper RPCs for stale expiry and requeueing.

alter type public.editorial_status add value if not exists 'vet_failed';

alter table public.sources
  add column if not exists last_attempted_at timestamptz,
  add column if not exists last_fetch_status text,
  add column if not exists last_fetch_error text,
  add column if not exists consecutive_failures integer not null default 0;

do $$
begin
  if not exists (
    select 1
    from pg_constraint
    where conrelid = 'public.sources'::regclass
      and conname = 'sources_last_fetch_status_check'
  ) then
    alter table public.sources
      add constraint sources_last_fetch_status_check
      check (last_fetch_status is null or last_fetch_status in ('ok', 'error'));
  end if;

  if not exists (
    select 1
    from pg_constraint
    where conrelid = 'public.sources'::regclass
      and conname = 'sources_consecutive_failures_check'
  ) then
    alter table public.sources
      add constraint sources_consecutive_failures_check
      check (consecutive_failures >= 0);
  end if;
end $$;

comment on column public.sources.last_attempted_at is
  'Timestamp of the most recent ingest-feeds fetch attempt (success or error).';
comment on column public.sources.last_fetch_status is
  'Outcome of the latest ingest-feeds attempt: ok or error.';
comment on column public.sources.last_fetch_error is
  'Truncated error message when the latest ingest-feeds attempt failed.';
comment on column public.sources.consecutive_failures is
  'Consecutive failed ingest-feeds attempts since the last healthy fetch.';

create index if not exists idx_raw_candidates_pending_freshness
  on public.raw_candidates (source_published_at desc nulls last, fetched_at desc)
  where ingest_status = 'pending_vet';

-- Expire stale pending_vet backlog beyond editorial freshness windows (30d standard, 90d guideline).
update public.raw_candidates
set
  ingest_status = 'rejected_prefilter',
  status = 'quarantined_auto',
  last_vet_error = 'expired_before_vet:migration_0008_freshness_sweep'
where ingest_status = 'pending_vet'
  and (
    source_published_at < now() - interval '90 days'
    or (
      source_published_at < now() - interval '30 days'
      and (coalesce(title, '') || ' ' || coalesce(raw_text, '')) !~*
        '\m(guideline|guidelines|practice\s+guideline|consensus\s+statement|cochrane|systematic\s+review)\M'
    )
  );

-- Requeue recent candidates that lost attempts or hit vet_failed solely due to
-- transient infrastructure, timeout, rate-limit, JSON-parse, or retired-model 404 errors.
update public.raw_candidates
set
  ingest_status = 'pending_vet',
  status = 'quarantined_auto',
  vet_attempts = 0,
  last_vet_error = null
where coalesce(source_published_at, fetched_at) >= now() - interval '30 days'
  and vet_attempts > 0
  and (
    ingest_status in ('pending_vet', 'vetted_fail', 'vet_failed')
    or status::text = 'vet_failed'
  )
  and coalesce(last_vet_error, '') ~*
    '(401|403|404|429|500|502|503|504|RESOURCE_EXHAUSTED|UNAVAILABLE|NOT_FOUND|DEADLINE_EXCEEDED|TimeoutError|AbortError|timed out|SyntaxError|JSON|finishReason=MAX_TOKENS)';

create or replace function public.requeue_vet_failed_candidates(
  p_max_age_days integer default 30
)
returns integer
language plpgsql
security definer
set search_path = public
as $$
declare
  v_days integer := greatest(1, least(coalesce(p_max_age_days, 30), 90));
  v_updated integer := 0;
begin
  update public.raw_candidates
  set
    ingest_status = 'pending_vet',
    status = 'quarantined_auto',
    vet_attempts = 0,
    last_vet_error = null
  where (
    status::text = 'vet_failed'
    or ingest_status = 'vet_failed'
    or (ingest_status = 'vetted_fail' and vet_attempts >= 3)
  )
    and coalesce(source_published_at, fetched_at) >=
      now() - make_interval(days => v_days);

  get diagnostics v_updated = row_count;
  return v_updated;
end;
$$;

revoke all on function public.requeue_vet_failed_candidates(integer)
  from public, anon, authenticated;
grant execute on function public.requeue_vet_failed_candidates(integer)
  to service_role;

create or replace function public.expire_stale_pending_candidates(
  p_now timestamptz default now()
)
returns integer
language plpgsql
security definer
set search_path = public
as $$
declare
  v_now timestamptz := coalesce(p_now, now());
  v_updated integer := 0;
begin
  update public.raw_candidates
  set
    ingest_status = 'rejected_prefilter',
    status = 'quarantined_auto',
    last_vet_error = 'expired_before_vet:stale_backlog_sweep'
  where ingest_status = 'pending_vet'
    and (
      coalesce(source_published_at, fetched_at) < v_now - interval '90 days'
      or (
        coalesce(source_published_at, fetched_at) < v_now - interval '30 days'
        and (coalesce(title, '') || ' ' || coalesce(raw_text, '')) !~*
          '\m(guideline|guidelines|practice\s+guideline|consensus\s+statement|cochrane|systematic\s+review)\M'
      )
    );

  get diagnostics v_updated = row_count;
  return v_updated;
end;
$$;

revoke all on function public.expire_stale_pending_candidates(timestamptz)
  from public, anon, authenticated;
grant execute on function public.expire_stale_pending_candidates(timestamptz)
  to service_role;
