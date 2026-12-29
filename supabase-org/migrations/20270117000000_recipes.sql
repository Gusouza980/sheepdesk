-- SheepDesk, banco da ORGANIZAÇÃO, versão 8: a receita que prepara o ambiente de um projeto.
--
-- São comandos que vão rodar no computador de outras pessoas. Só quem edita o kit publica, e o app de quem
-- recebe mostra tudo e pede aprovação antes de executar. O banco confere o formato; as regras do conteúdo
-- (sem administrador, só endereço local, sem senha) o app confere ao publicar e de novo ao receber.
--
-- Só acrescenta: apps que conhecem as versões 1 a 7 continuam funcionando.

-- Formato -----------------------------------------------------------------------------------------

-- Um texto de um passo: uma linha, sem caractere de controle e sem endereço com senha.
create function sheepdesk_org.recipe_text_ok(p_value jsonb, p_min integer, p_max integer) returns boolean
language sql immutable set search_path = '' as $$
  select coalesce(jsonb_typeof(p_value) = 'string' and char_length(p_value #>> '{}') between p_min and p_max
     and (p_value #>> '{}') !~ '[\u0001-\u001F\u007F]' and (p_value #>> '{}') !~ '-----' and (p_value #>> '{}') !~ '://[^ /]*@', false);
$$;

create function sheepdesk_org.recipe_number_ok(p_value jsonb, p_min integer, p_max integer) returns boolean
language sql immutable set search_path = '' as $$
  select coalesce(case when jsonb_typeof(p_value) = 'number' and (p_value #>> '{}') ~ '^[0-9]{1,4}$' then (p_value #>> '{}')::integer between p_min and p_max end, false);
$$;

-- De 1 a 20 passos, cada um só com os campos do seu tipo. Campo a mais é recusado, em vez de ignorado.
create function sheepdesk_org.recipe_ok(p_steps jsonb) returns boolean
language plpgsql immutable set search_path = '' as $$
declare
  s jsonb;
  v_fields text[];
begin
  if p_steps is null or jsonb_typeof(p_steps) <> 'array' or jsonb_array_length(p_steps) not between 1 and 20 then
    return false;
  end if;
  for s in select value from jsonb_array_elements(p_steps) loop
    if jsonb_typeof(s) <> 'object' then
      return false;
    end if;
    v_fields := case s ->> 'kind'
      when 'command' then array['command', 'service', 'done_if', 'wipes', 'retry']
      when 'keep' then array['command', 'service']
      when 'containers' then array[]::text[]
      when 'wait' then array['url', 'status', 'seconds']
      when 'manual' then array['text']
    end;
    if v_fields is null or not s ?& (array['name', 'os'] || v_fields)
       or exists (select 1 from jsonb_object_keys(s) k where k <> all (array['kind', 'name', 'os'] || v_fields))
       or not sheepdesk_org.recipe_text_ok(s -> 'name', 1, 80) or (s -> 'os') not in ('"any"', '"linux"', '"windows"') then
      return false;
    end if;
    if s ? 'command' and not (sheepdesk_org.recipe_text_ok(s -> 'command', 1, 1000)
       and (s -> 'service' = 'null' or (sheepdesk_org.recipe_text_ok(s -> 'service', 1, 100) and s ->> 'service' ~ '^[A-Za-z0-9._][A-Za-z0-9._-]*$'))) then
      return false;
    end if;
    if s ->> 'kind' = 'command' and not (sheepdesk_org.recipe_text_ok(s -> 'done_if', 0, 200) and jsonb_typeof(s -> 'wipes') = 'boolean'
       and sheepdesk_org.recipe_number_ok(s -> 'retry', 0, 600)) then
      return false;
    end if;
    if s ->> 'kind' = 'wait' and not (sheepdesk_org.recipe_text_ok(s -> 'url', 1, 300) and sheepdesk_org.recipe_number_ok(s -> 'status', 0, 599)
       and sheepdesk_org.recipe_number_ok(s -> 'seconds', 1, 600)) then
      return false;
    end if;
    if s ->> 'kind' = 'manual' and not sheepdesk_org.recipe_text_ok(s -> 'text', 1, 500) then
      return false;
    end if;
  end loop;
  return true;
end $$;

-- Tabela ------------------------------------------------------------------------------------------

-- Uma por projeto. `number` só serve para duas pessoas não publicarem uma por cima da outra sem ver.
create table public.org_kit_recipes (
  org_id uuid not null,
  project_id uuid primary key,
  number integer not null check (number > 0),
  steps jsonb not null check (sheepdesk_org.recipe_ok(steps)),
  author_id uuid not null,
  author_name text not null,
  updated_at timestamptz not null default now(),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade
);
create index org_kit_recipes_org on public.org_kit_recipes (org_id);

revoke all on public.org_kit_recipes from public, anon, authenticated;
grant select on public.org_kit_recipes to authenticated;
alter table public.org_kit_recipes enable row level security;
create policy org_kit_recipes_read on public.org_kit_recipes for select to authenticated
  using (project_id in (select p.id from public.org_projects p));

-- Publicar ----------------------------------------------------------------------------------------

-- `p_number`: a que a pessoa tinha na tela (0: nenhuma). Lista vazia tira a receita.
create function public.sheepdesk_org_save_kit_recipe(p_org uuid, p_project uuid, p_steps jsonb, p_number integer) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_project text;
  v_now integer;
  v_name text;
begin
  if p_project is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  v_project := sheepdesk_org.require_standards(p_org, p_project);
  -- Uma de cada vez, também quando ainda não há receita.
  perform 1 from public.org_projects p where p.id = p_project for update;
  select k.number into v_now from public.org_kit_recipes k where k.project_id = p_project;
  if coalesce(v_now, 0) is distinct from p_number then
    raise exception 'sheepdesk_org:recipe_moved';
  end if;
  if p_steps = '[]' then
    delete from public.org_kit_recipes k where k.project_id = p_project;
  elsif not sheepdesk_org.recipe_ok(p_steps) then
    raise exception 'sheepdesk_org:bad_recipe';
  else
    select m.name into v_name from public.org_members m where m.org_id = p_org and m.user_id = auth.uid();
    insert into public.org_kit_recipes (org_id, project_id, number, steps, author_id, author_name) values (p_org, p_project, 1, p_steps, auth.uid(), v_name)
    on conflict (project_id) do update set number = public.org_kit_recipes.number + 1, steps = excluded.steps, author_id = excluded.author_id,
      author_name = excluded.author_name, updated_at = now();
  end if;
  perform sheepdesk_org.log(p_org, 'kit.recipe', p_project, v_project, jsonb_build_object('count', jsonb_array_length(p_steps)));
end $$;

-- Leitura -----------------------------------------------------------------------------------------

-- O mesmo da versão 4, mais as receitas.
create or replace function public.sheepdesk_org_work_state(p_org uuid) returns jsonb
language sql stable security invoker set search_path = '' as $$
  select jsonb_build_object(
    'env', coalesce((select jsonb_agg(jsonb_build_object('project_id', e.project_id, 'file', e.file, 'name', e.name, 'note', e.note) order by e.project_id, e.position)
                       from public.org_kit_env e where e.org_id = p_org), '[]'),
    'steps', coalesce((select jsonb_agg(jsonb_build_object('project_id', s.project_id, 'body', s.body))
                         from public.org_kit_steps s where s.org_id = p_org), '[]'),
    'recipes', coalesce((select jsonb_agg(jsonb_build_object('project_id', k.project_id, 'number', k.number, 'steps', k.steps, 'author_name', k.author_name, 'mine', k.author_id is not distinct from auth.uid(), 'updated_at', k.updated_at))
                           from public.org_kit_recipes k where k.org_id = p_org), '[]'),
    'handoffs', coalesce((select jsonb_agg(jsonb_build_object('id', h.id, 'project_id', h.project_id, 'sender_id', h.sender_id, 'to_user', h.to_user, 'to_team', h.to_team,
                                   'kind', h.kind, 'title', h.title, 'branch', h.branch, 'created_at', h.created_at, 'closed_at', h.closed_at,
                                   'replies', (select count(*) from public.org_handoff_replies r where r.handoff_id = h.id)) order by h.created_at desc)
                            from (select * from public.org_handoffs x where x.org_id = p_org order by x.created_at desc limit 300) h), '[]'));
$$;

-- "O que a equipe vê sobre mim", agora com as receitas que a pessoa publicou.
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
    'recipes', coalesce((select jsonb_agg(jsonb_build_object('project', p.name, 'at', k.updated_at) order by lower(p.name))
                           from public.org_kit_recipes k join public.org_projects p on p.id = k.project_id where k.org_id = p_org and k.author_id = auth.uid()), '[]'),
    'config_reads', coalesce((select jsonb_agg(jsonb_build_object('project', x.name, 'numbers', x.numbers) order by lower(x.name))
                                from (select p.name, jsonb_agg(r.number order by r.number) as numbers from public.org_config_readers r join public.org_projects p on p.id = r.project_id
                                       where r.org_id = p_org and r.user_id = auth.uid() group by p.id, p.name) x), '[]'),
    'audit', coalesce((select jsonb_agg(jsonb_build_object('id', a.id, 'at', a.at, 'actor_name', a.actor_name, 'event', a.event, 'target', a.target, 'details', a.details) order by a.id desc)
                         from (select * from public.org_audit a where a.org_id = p_org and auth.uid() in (a.actor_id, a.target_id) order by a.id desc limit 200) a), '[]'));
end $$;

create or replace function public.sheepdesk_org_schema() returns jsonb
language sql stable security invoker set search_path = '' as $$
  select '{"version": 8, "min_app": 1}'::jsonb;
$$;

-- Permissões -------------------------------------------------------------------------------------

revoke execute on function
  sheepdesk_org.recipe_text_ok(jsonb, integer, integer),
  sheepdesk_org.recipe_number_ok(jsonb, integer, integer),
  sheepdesk_org.recipe_ok(jsonb),
  public.sheepdesk_org_save_kit_recipe(uuid, uuid, jsonb, integer)
from public, anon, authenticated, service_role;

grant execute on function public.sheepdesk_org_save_kit_recipe(uuid, uuid, jsonb, integer) to authenticated;
