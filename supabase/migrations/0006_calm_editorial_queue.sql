-- Chairside Pass 5 migration: clean up auto-quarantined backlog that belongs
-- only in raw_candidates / curation_audit_logs (manual drafts, pre-LLM hard
-- fails, and true rubric rejections < 76).

do $$
declare
  v_doomed_ids uuid[];
begin
  select array_agg(s.id)
  into v_doomed_ids
  from public.stories s
  where s.status = 'quarantined_auto'
    and (
      not exists (
        select 1
        from public.curation_audit_logs cal
        where (
          cal.story_id = s.id
          or (s.raw_candidate_id is not null and cal.raw_candidate_id = s.raw_candidate_id)
        )
          and cal.hard_fail_triggered = false
          and (
            coalesce(cal.evidence_stage_score, 0)
            + coalesce(cal.human_relevance_score, 0)
            + coalesce(cal.readability_score, 0)
            + coalesce(cal.constructive_hope_score, 0)
          ) >= 76
      )
      or s.badge like 'Manual Draft Required%'
      or s.why_it_matters ilike '%[Manual draft required]%'
    );

  if coalesce(array_length(v_doomed_ids, 1), 0) > 0 then
    update public.curation_audit_logs
    set story_id = null
    where story_id = any(v_doomed_ids);

    delete from public.stories
    where id = any(v_doomed_ids);
  end if;
end $$;
