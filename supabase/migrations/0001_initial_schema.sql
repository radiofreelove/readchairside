-- Chairside initial schema.
-- Public readers see published stories only. All writes run through
-- service-role Edge Functions. The Editor approves every story by hand.

create type evidence_stage as enum (
  'fda_approval',
  'phase_3_trial',
  'phase_2_trial',
  'phase_1_trial',
  'real_world_outcomes',
  'supportive_care_guideline'
);

create type editorial_status as enum (
  'quarantined_auto',
  'in_review',
  'published',
  'rejected_human',
  'archived'
);

create type cancer_tag as enum (
  'Breast',
  'Lung',
  'GI',
  'Blood',
  'Prostate',
  'Gynecologic',
  'Melanoma',
  'Supportive Care'
);

create table sources (
  id uuid primary key default gen_random_uuid(),
  name text not null,
  feed_url text not null unique,
  source_kind text not null check (source_kind in ('api', 'rss', 'reference')),
  active boolean not null default true,
  last_fetched_at timestamptz,
  created_at timestamptz not null default now()
);

create table raw_candidates (
  id uuid primary key default gen_random_uuid(),
  source_id uuid references sources(id),
  external_url text not null,
  external_id text,
  title text not null,
  raw_text text not null default '',
  dedupe_key text not null unique,
  story_cluster_key text not null,
  status editorial_status not null default 'quarantined_auto',
  fetched_at timestamptz not null default now(),
  created_at timestamptz not null default now()
);

create index raw_candidates_cluster_idx on raw_candidates (story_cluster_key);
create index raw_candidates_status_idx on raw_candidates (status, fetched_at desc);

create table stories (
  id uuid primary key default gen_random_uuid(),
  raw_candidate_id uuid references raw_candidates(id),
  badge text not null,
  cancer_tag cancer_tag not null,
  headline text not null,
  why_it_matters text not null,
  layer_two_body text not null,
  study_context text not null,
  primary_source_label text not null default 'Read the primary source',
  primary_source_url text not null,
  evidence_stage evidence_stage not null,
  status editorial_status not null default 'in_review',
  nod_count integer not null default 0 check (nod_count >= 0),
  published_at timestamptz,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);

create index stories_published_idx
  on stories (published_at desc)
  where status = 'published';
create index stories_tag_idx on stories (cancer_tag, published_at desc);

create table curation_audit_logs (
  id uuid primary key default gen_random_uuid(),
  raw_candidate_id uuid references raw_candidates(id),
  story_id uuid references stories(id),
  evidence_stage_score integer not null check (evidence_stage_score between 0 and 25),
  human_relevance_score integer not null check (human_relevance_score between 0 and 25),
  readability_score integer not null check (readability_score between 0 and 25),
  constructive_hope_score integer not null check (constructive_hope_score between 0 and 25),
  composite_score integer generated always as
    (evidence_stage_score + human_relevance_score + readability_score + constructive_hope_score) stored,
  hard_fail_triggered boolean not null default false,
  hard_fail_reasons text[] not null default '{}',
  validator_warnings text[] not null default '{}',
  raw_llm_json jsonb,
  created_at timestamptz not null default now()
);

create index curation_audit_candidate_idx
  on curation_audit_logs (raw_candidate_id, created_at desc);

-- One nod per story per device hash. The hash comes from a random
-- per-device token. The app never collects accounts or personal data.
create table story_nod_dedupe (
  story_id uuid not null references stories(id) on delete cascade,
  nod_hash text not null,
  created_at timestamptz not null default now(),
  primary key (story_id, nod_hash)
);

alter table sources enable row level security;
alter table raw_candidates enable row level security;
alter table stories enable row level security;
alter table curation_audit_logs enable row level security;
alter table story_nod_dedupe enable row level security;

-- Public read access covers published stories only.
create policy stories_public_read_published
  on stories for select
  to anon, authenticated
  using (status = 'published');

-- No public policies exist for sources, raw_candidates,
-- curation_audit_logs, or story_nod_dedupe. Service-role Edge Functions
-- bypass RLS and own every write path except send_quiet_nod.

-- Atomic quiet nod. The dedupe row and the counter move together, and a
-- repeat nod from the same device hash returns the current count.
create or replace function send_quiet_nod(p_story_id uuid, p_nod_hash text)
returns integer
language plpgsql
security definer
set search_path = public
as $$
declare
  v_count integer;
begin
  if p_nod_hash is null or length(p_nod_hash) < 16 then
    raise exception 'nod hash too short';
  end if;

  insert into story_nod_dedupe (story_id, nod_hash)
  values (p_story_id, p_nod_hash)
  on conflict do nothing;

  if found then
    update stories
    set nod_count = nod_count + 1
    where id = p_story_id and status = 'published'
    returning nod_count into v_count;
  else
    select nod_count into v_count from stories where id = p_story_id;
  end if;

  return coalesce(v_count, 0);
end;
$$;

revoke all on function send_quiet_nod(uuid, text) from public;
grant execute on function send_quiet_nod(uuid, text) to anon, authenticated;
