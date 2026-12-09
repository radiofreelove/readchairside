-- Chairside v1.0 schema hardening migration.
-- Adds ingestion tracking, clinical/editorial provenance metadata,
-- retraction-aware public RLS, 13-value cancer_tag enum, send_quiet_nod
-- lockdown for Apple "Data Not Collected" compliance, and editor_allowlist.

-- 1. Harden public.raw_candidates
alter table public.raw_candidates
  add column if not exists ingest_status text not null default 'pending_vet'
    constraint raw_candidates_ingest_status_check
    check (ingest_status in ('pending_vet', 'vetted_pass', 'vetted_fail', 'skipped_duplicate')),
  add column if not exists story_cluster_key text,
  add column if not exists extracted_ids jsonb not null default '{}'::jsonb;

alter table public.raw_candidates
  alter column story_cluster_key drop not null;

comment on column public.raw_candidates.dedupe_key is
  'Canonical URL hash strictly formatted as url:<sha256>.';

create index if not exists raw_candidates_ingest_status_fetched_idx
  on public.raw_candidates (ingest_status, fetched_at);

-- 2. Expand public.cancer_tag enum to the 13 v1.0 categories
do $$
begin
  if exists (
    select 1
    from pg_enum e
    join pg_type t on t.oid = e.enumtypid
    join pg_namespace n on n.oid = t.typnamespace
    where n.nspname = 'public'
      and t.typname = 'cancer_tag'
      and e.enumlabel = 'GI'
  ) then
    alter type public.cancer_tag rename value 'GI' to 'Colorectal & GI';
  end if;

  if exists (
    select 1
    from pg_enum e
    join pg_type t on t.oid = e.enumtypid
    join pg_namespace n on n.oid = t.typnamespace
    where n.nspname = 'public'
      and t.typname = 'cancer_tag'
      and e.enumlabel = 'Blood'
  ) then
    alter type public.cancer_tag rename value 'Blood' to 'Blood & Marrow';
  end if;
end $$;

alter type public.cancer_tag add value if not exists 'Kidney & Bladder';
alter type public.cancer_tag add value if not exists 'Brain & CNS';
alter type public.cancer_tag add value if not exists 'Head & Neck';
alter type public.cancer_tag add value if not exists 'Sarcoma';
alter type public.cancer_tag add value if not exists 'Other & Multi-Cancer';

-- 3. Add provenance, jurisdiction, editorial review, and retraction columns to public.stories
alter table public.stories
  add column if not exists source_name text not null default 'Primary Source',
  add column if not exists edition_date date,
  add column if not exists source_published_at timestamptz,
  add column if not exists jurisdiction text not null default 'US_FDA'
    constraint stories_jurisdiction_check
    check (jurisdiction in ('US_FDA', 'GLOBAL_TRIAL', 'EU_EMA', 'UK_MHRA', 'HEALTH_CANADA')),
  add column if not exists approval_pathway text not null default 'not_applicable'
    constraint stories_approval_pathway_check
    check (approval_pathway in ('regular', 'accelerated', 'not_applicable')),
  add column if not exists is_supportive_care boolean not null default false,
  add column if not exists reviewed_by uuid,
  add column if not exists reviewed_at timestamptz,
  add column if not exists archived_at timestamptz,
  add column if not exists retraction_status text not null default 'clear'
    constraint stories_retraction_status_check
    check (retraction_status in ('clear', 'flagged', 'retracted', 'withdrawn')),
  add column if not exists retraction_checked_at timestamptz,
  add column if not exists correction_note text;

-- 4. Constraints and BEFORE UPDATE trigger on public.stories
do $$
begin
  if not exists (
    select 1
    from pg_constraint
    where conname = 'stories_raw_candidate_id_key'
      and conrelid = 'public.stories'::regclass
  ) then
    alter table public.stories
      add constraint stories_raw_candidate_id_key unique (raw_candidate_id);
  end if;

  if not exists (
    select 1
    from pg_constraint
    where conname = 'stories_published_at_required_check'
      and conrelid = 'public.stories'::regclass
  ) then
    alter table public.stories
      add constraint stories_published_at_required_check
      check (status <> 'published' or published_at is not null);
  end if;

  if not exists (
    select 1
    from pg_constraint
    where conname = 'stories_primary_source_url_https_check'
      and conrelid = 'public.stories'::regclass
  ) then
    alter table public.stories
      add constraint stories_primary_source_url_https_check
      check (primary_source_url ~ '^https://');
  end if;
end $$;

create or replace function public.set_updated_at()
returns trigger
language plpgsql
set search_path = public
as $$
begin
  new.updated_at = now();
  return new;
end;
$$;

drop trigger if exists stories_set_updated_at on public.stories;
create trigger stories_set_updated_at
  before update on public.stories
  for each row
  execute function public.set_updated_at();

create index if not exists stories_published_clear_idx
  on public.stories (published_at desc)
  where status = 'published' and retraction_status = 'clear';

-- 5. Lock down send_quiet_nod for Apple "Data Not Collected" compliance
revoke execute on function public.send_quiet_nod(uuid, text)
  from public, anon, authenticated;

-- 6. Update public stories SELECT RLS policy so anon only reads clear published rows
drop policy if exists stories_public_read_published on public.stories;
create policy stories_public_read_published
  on public.stories for select
  to anon, authenticated
  using (status = 'published' and retraction_status = 'clear');

-- 7. Editor allowlist table with strict RLS (self-read for authenticated, writes via service_role)
create table if not exists public.editor_allowlist (
  user_id uuid primary key references auth.users(id) on delete cascade,
  email text not null unique,
  created_at timestamptz not null default now()
);

alter table public.editor_allowlist enable row level security;

drop policy if exists editor_allowlist_self_read on public.editor_allowlist;
create policy editor_allowlist_self_read
  on public.editor_allowlist for select
  to authenticated
  using (auth.uid() = user_id);

revoke insert, update, delete on table public.editor_allowlist from anon, authenticated;

-- 8. Widen public.sources.source_kind CHECK constraint to support explicit ingestion adapters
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
    check (source_kind in ('api', 'rss', 'reference', 'pubmed_query', 'europe_pmc_query'));
end $$;

