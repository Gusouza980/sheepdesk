-- SheepDesk, banco da ORGANIZAÇÃO, versão 7: o que trocar quando alguém sai.
--
-- Quando uma pessoa sai, os computadores e as liberações dela somem. Sem um registro à parte, quem fica não
-- sabe quais versões das configurações ela podia abrir, e portanto o que precisa ser trocado. Aqui fica só isso:
-- pessoa, projeto e número da versão. O conteúdo continua encriptado, e quem compara os valores é o app.
--
-- Só acrescenta: apps que conhecem as versões 1 a 6 continuam funcionando.

-- Tabelas ---------------------------------------------------------------------------------------

-- Quem já pôde abrir cada versão. Sem chave estrangeira para a pessoa: o registro existe para depois da saída.
create table public.org_config_readers (
  org_id uuid not null,
  project_id uuid not null,
  number integer not null,
  user_id uuid not null,
  user_name text not null,
  at timestamptz not null default now(),
  primary key (project_id, number, user_id),
  foreign key (project_id, number) references public.org_config_versions (project_id, number) on delete cascade
);
create index org_config_readers_org on public.org_config_readers (org_id, user_id);

-- Até qual versão alguém já disse que trocou os valores que a pessoa conhecia. Se ela voltar e sair de novo,
-- só as versões seguintes contam.
create table public.org_config_settled (
  org_id uuid not null,
  project_id uuid not null,
  user_id uuid not null,
  number integer not null check (number > 0),
  by_id uuid not null,
  at timestamptz not null default now(),
  primary key (project_id, user_id),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade
);
create index org_config_settled_org on public.org_config_settled (org_id);

revoke all on public.org_config_readers, public.org_config_settled from public, anon, authenticated;
grant select on public.org_config_readers, public.org_config_settled to authenticated;
alter table public.org_config_readers enable row level security;
alter table public.org_config_settled enable row level security;

create policy org_config_readers_read on public.org_config_readers for select to authenticated
  using (project_id in (select sheepdesk_org.config_projects()));
create policy org_config_settled_read on public.org_config_settled for select to authenticated
  using (project_id in (select sheepdesk_org.config_projects()));

-- Registrar ---------------------------------------------------------------------------------------

-- Toda liberação passa por `org_config_grants`, ao publicar e ao liberar. Revogar não apaga o registro: a
-- pessoa pode ter baixado antes.
create function sheepdesk_org.keep_reader() returns trigger
language plpgsql security definer set search_path = '' as $$
begin
  insert into public.org_config_readers (org_id, project_id, number, user_id, user_name)
  select new.org_id, new.project_id, new.number, m.user_id, m.name
    from public.org_devices d join public.org_members m on m.org_id = d.org_id and m.user_id = d.user_id
   where d.id = new.device_id and d.org_id = new.org_id
  on conflict do nothing;
  return null;
end $$;
create trigger org_config_grants_reader after insert on public.org_config_grants for each row execute function sheepdesk_org.keep_reader();

insert into public.org_config_readers (org_id, project_id, number, user_id, user_name)
select distinct g.org_id, g.project_id, g.number, m.user_id, m.name
  from public.org_config_grants g
  join public.org_devices d on d.id = g.device_id and d.org_id = g.org_id
  join public.org_members m on m.org_id = d.org_id and m.user_id = d.user_id
on conflict do nothing;

-- Quem saiu -----------------------------------------------------------------------------------------

-- Quem não vê mais o projeto e abria versões que ninguém deu por trocadas. Só para quem publica nele.
create function sheepdesk_org.config_left(p_org uuid) returns table (project_id uuid, user_id uuid, user_name text, numbers integer[])
language sql stable security definer set search_path = '' as $$
  select r.project_id, r.user_id, (array_agg(r.user_name order by r.number desc))[1], array_agg(r.number order by r.number)
    from public.org_config_readers r
    left join public.org_config_settled s on s.project_id = r.project_id and s.user_id = r.user_id
   where r.org_id = p_org and r.project_id in (select sheepdesk_org.config_projects())
     and r.number > coalesce(s.number, 0)
   group by r.project_id, r.user_id
  having not sheepdesk_org.sees_project(p_org, r.project_id, r.user_id);
$$;

-- Os valores que a pessoa conhecia até a versão `p_number` foram trocados. Quem diz é quem publica.
create function public.sheepdesk_org_settle_config(p_org uuid, p_project uuid, p_user uuid, p_number integer) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_project text := sheepdesk_org.require_config(p_org, p_project);
  v_name text;
begin
  select l.user_name into v_name from sheepdesk_org.config_left(p_org) l where l.project_id = p_project and l.user_id = p_user and p_number = any (l.numbers);
  if v_name is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  insert into public.org_config_settled as s (org_id, project_id, user_id, number, by_id) values (p_org, p_project, p_user, p_number, auth.uid())
  on conflict (project_id, user_id) do update set number = greatest(s.number, excluded.number), by_id = excluded.by_id, at = now();
  perform sheepdesk_org.log(p_org, 'config.settled', p_user, v_name, jsonb_build_object('project', v_project));
end $$;

-- Leitura -----------------------------------------------------------------------------------------

-- O mesmo da versão 6, mais quem saiu.
create or replace function public.sheepdesk_org_config_state(p_org uuid) returns jsonb
language sql stable security invoker set search_path = '' as $$
  select jsonb_build_object(
    'publishes', coalesce((select jsonb_agg(p.id) from public.org_projects p where p.org_id = p_org and p.id in (select sheepdesk_org.config_projects())), '[]'),
    'publishers', coalesce((select jsonb_agg(jsonb_build_object('project_id', c.project_id, 'user_id', c.user_id)) from public.org_config_publishers c where c.org_id = p_org), '[]'),
    'devices', coalesce((select jsonb_agg(jsonb_build_object('id', d.id, 'user_id', d.user_id, 'name', d.name, 'receive_key', sheepdesk_org.to_base64(d.receive_key), 'sign_key', sheepdesk_org.to_base64(d.sign_key), 'created_at', d.created_at) order by d.created_at)
                           from public.org_devices d where d.org_id = p_org), '[]'),
    'versions', coalesce((select jsonb_agg(jsonb_build_object('project_id', v.project_id, 'number', v.number, 'size', v.size, 'author_id', v.author_id, 'author_name', v.author_name, 'created_at', v.created_at) order by v.project_id, v.number desc)
                            from public.org_config_versions v where v.org_id = p_org and v.removed_at is null), '[]'),
    'requests', coalesce((select jsonb_agg(jsonb_build_object('project_id', r.project_id, 'device_id', r.device_id, 'created_at', r.created_at) order by r.created_at)
                            from public.org_config_requests r where r.org_id = p_org), '[]'),
    'grants', coalesce((select jsonb_agg(jsonb_build_object('project_id', g.project_id, 'number', g.number, 'device_id', g.device_id, 'granter_id', g.granter_id, 'granter_name', g.granter_name,
                                 'eligible', sheepdesk_org.sees_project(p_org, g.project_id, (select d.user_id from public.org_devices d where d.id = g.device_id))))
                          from public.org_config_grants g where g.org_id = p_org), '[]'),
    'left', coalesce((select jsonb_agg(jsonb_build_object('project_id', l.project_id, 'user_id', l.user_id, 'name', l.user_name, 'numbers', l.numbers) order by lower(l.user_name))
                        from sheepdesk_org.config_left(p_org) l), '[]'));
$$;

-- "O que a equipe vê sobre mim", agora com as versões das configurações que a pessoa pôde abrir.
create or replace function public.sheepdesk_org_about_me(p_org uuid) returns jsonb
language plpgsql security definer set search_path = '' as $$
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  return jsonb_build_object(
    'profile', (select jsonb_build_object('name', m.name, 'email', m.email, 'role', m.role, 'joined_at', m.joined_at)
                  from public.org_members m where m.org_id = p_org and m.user_id = auth.uid()),
    'teams', coalesce((select jsonb_agg(jsonb_build_object('name', t.name, 'role', x.role) order by lower(t.name))
                         from public.org_team_members x join public.org_teams t on t.id = x.team_id where x.org_id = p_org and x.user_id = auth.uid()), '[]'),
    'claims', coalesce((select jsonb_agg(jsonb_build_object('project', p.name, 'number', c.number, 'since', c.since) order by c.since desc)
                          from public.org_review_claims c join public.org_projects p on p.id = c.project_id where c.org_id = p_org and c.user_id = auth.uid()), '[]'),
    'pre_reviews', coalesce((select jsonb_agg(jsonb_build_object('project', p.name, 'branch', r.branch, 'at', r.at, 'open_counts', r.open_counts, 'dismissed', r.dismissed) order by r.at desc)
                               from public.org_pre_reviews r join public.org_projects p on p.id = r.project_id where r.org_id = p_org and r.user_id = auth.uid()), '[]'),
    'skills', coalesce((select jsonb_agg(jsonb_build_object('name', s.name, 'number', v.number, 'status', v.status, 'at', v.created_at) order by v.created_at desc)
                          from public.org_skill_versions v join public.org_skills s on s.id = v.skill_id where v.org_id = p_org and v.author_id = auth.uid()), '[]'),
    'handoffs', coalesce((select jsonb_agg(jsonb_build_object('id', h.id, 'title', h.title, 'project', p.name, 'sent', h.sender_id = auth.uid(), 'at', h.created_at, 'closed', h.closed_at is not null) order by h.created_at desc)
                            from public.org_handoffs h join public.org_projects p on p.id = h.project_id where h.org_id = p_org and auth.uid() in (h.sender_id, h.to_user)), '[]'),
    'replies', coalesce((select jsonb_agg(jsonb_build_object('title', h.title, 'body', r.body, 'at', r.at) order by r.at desc)
                           from public.org_handoff_replies r join public.org_handoffs h on h.id = r.handoff_id where r.org_id = p_org and r.author_id = auth.uid()), '[]'),
    'dailies', coalesce((select jsonb_agg(jsonb_build_object('id', d.id, 'team', t.name, 'day', d.day, 'body', d.body, 'blockers', d.blockers) order by d.day desc, lower(t.name))
                           from public.org_dailies d join public.org_teams t on t.id = d.team_id where d.org_id = p_org and d.user_id = auth.uid()), '[]'),
    'incidents', coalesce((select jsonb_agg(jsonb_build_object('id', i.id, 'title', i.title, 'project', p.name, 'opened', i.created_by is not distinct from auth.uid(), 'owner', i.owner_id is not distinct from auth.uid(), 'at', i.opened_at, 'closed', i.closed_at is not null) order by i.opened_at desc)
                             from public.org_incidents i join public.org_projects p on p.id = i.project_id where i.org_id = p_org and auth.uid() in (i.created_by, i.owner_id)), '[]'),
    'incident_notes', coalesce((select jsonb_agg(jsonb_build_object('title', i.title, 'kind', n.kind, 'body', n.body, 'at', n.at) order by n.at desc)
                                  from public.org_incident_notes n join public.org_incidents i on i.id = n.incident_id where n.org_id = p_org and n.author_id = auth.uid()), '[]'),
    'computers', coalesce((select jsonb_agg(jsonb_build_object('id', d.id, 'name', d.name, 'at', d.created_at) order by d.created_at)
                             from public.org_devices d where d.org_id = p_org and d.user_id = auth.uid()), '[]'),
    'configs', coalesce((select jsonb_agg(jsonb_build_object('project', p.name, 'number', v.number, 'at', v.created_at) order by v.created_at desc)
                           from public.org_config_versions v join public.org_projects p on p.id = v.project_id where v.org_id = p_org and v.author_id = auth.uid()), '[]'),
    'config_reads', coalesce((select jsonb_agg(jsonb_build_object('project', x.name, 'numbers', x.numbers) order by lower(x.name))
                                from (select p.name, jsonb_agg(r.number order by r.number) as numbers from public.org_config_readers r join public.org_projects p on p.id = r.project_id
                                       where r.org_id = p_org and r.user_id = auth.uid() group by p.id, p.name) x), '[]'),
    'audit', coalesce((select jsonb_agg(jsonb_build_object('id', a.id, 'at', a.at, 'actor_name', a.actor_name, 'event', a.event, 'target', a.target, 'details', a.details) order by a.id desc)
                         from (select * from public.org_audit a where a.org_id = p_org and auth.uid() in (a.actor_id, a.target_id) order by a.id desc limit 200) a), '[]'));
end $$;

create or replace function public.sheepdesk_org_schema() returns jsonb
language sql stable security invoker set search_path = '' as $$
  select '{"version": 7, "min_app": 1}'::jsonb;
$$;

-- Permissões -------------------------------------------------------------------------------------

revoke execute on function
  sheepdesk_org.keep_reader(),
  sheepdesk_org.config_left(uuid),
  public.sheepdesk_org_settle_config(uuid, uuid, uuid, integer)
from public, anon, authenticated, service_role;

-- `config_left` é lida por `config_state`, que roda com a permissão de quem pergunta.
grant execute on function
  sheepdesk_org.config_left(uuid),
  public.sheepdesk_org_settle_config(uuid, uuid, uuid, integer)
to authenticated;
