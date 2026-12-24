-- SheepDesk, banco da ORGANIZAÇÃO, versão 4: entrada de gente nova, passagem de bastão e daily do time.
--
-- 1. O kit do projeto ganha o modelo do `.env` e os primeiros passos. O modelo só tem nome e descrição:
--    não existe coluna de valor, e texto com cara de valor é recusado aqui, porque quem edita pode não
--    usar o app. Quem fez cada passo não vem para cá.
-- 2. A passagem de bastão só é vista por quem enviou e por quem recebeu. Some 30 dias depois de
--    encerrada, ou 90 dias depois de enviada.
-- 3. O daily é escrito e publicado pela própria pessoa, por time, e some em 30 dias. Guarda o dia, não a
--    hora. Não há tempo, contagem nem uso de IA em nenhuma coluna, e isso é de propósito.
--
-- Só acrescenta: apps que conhecem as versões 1 a 3 continuam funcionando.

-- Conferências ----------------------------------------------------------------------------------

-- O arquivo do modelo: um `.env` dentro do projeto, nunca um arquivo de exemplo. É o mesmo cálculo de
-- `envmodel::safe_file`, no app: um teste compara os dois, e as duas funções abaixo também.
create function sheepdesk_org.env_file_ok(p_file text) returns boolean
language sql immutable set search_path = '' as $$
  select p_file is not null and char_length(p_file) <= 120
     and p_file ~ '^([A-Za-z0-9_-][A-Za-z0-9._-]*/){0,3}(\.env(\.[A-Za-z0-9_-]+)*|[A-Za-z0-9_-]+\.env)$'
     and p_file !~ '\./'
     and p_file !~* '\.(example|sample|dist|template)$';
$$;

-- Nome de variável. Uma chave colada no lugar do nome costuma misturar maiúsculas, minúsculas e números.
create function sheepdesk_org.env_name_ok(p_name text) returns boolean
language sql immutable set search_path = '' as $$
  select p_name is not null and p_name ~ '^[A-Za-z_][A-Za-z0-9_]{0,99}$'
     and p_name !~ '^(AKIA|ASIA)[0-9A-Z]{16}$'
     and not (char_length(p_name) >= 20 and p_name ~ '[a-z]' and p_name ~ '[A-Z]' and p_name ~ '[0-9]');
$$;

-- Descrição: uma linha, sem atribuição, sem endereço com senha e sem palavra comprida com letra e número.
create function sheepdesk_org.env_note_ok(p_note text) returns boolean
language sql immutable set search_path = '' as $$
  select p_note is not null and char_length(p_note) <= 200
     and p_note !~ '[\u0001-\u001F\u007F=]'
     and p_note !~ '-----'
     and p_note !~ '://[^ /]*@'
     and not exists (select 1 from regexp_split_to_table(p_note, '[^A-Za-z0-9_+-]+') w (word)
                      where char_length(w.word) >= 20 and w.word ~ '[A-Za-z]' and w.word ~ '[0-9]');
$$;

-- Tabelas ---------------------------------------------------------------------------------------

create table public.org_kit_env (
  org_id uuid not null,
  project_id uuid not null,
  file text not null check (sheepdesk_org.env_file_ok(file)),
  name text not null check (sheepdesk_org.env_name_ok(name)),
  note text not null default '' check (sheepdesk_org.env_note_ok(note)),
  position integer not null check (position between 1 and 200),
  primary key (project_id, file, name),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade
);
create index org_kit_env_org on public.org_kit_env (org_id);

-- Um passo por linha.
create table public.org_kit_steps (
  org_id uuid not null,
  project_id uuid primary key,
  body text not null check (body = btrim(body, E' \n') and char_length(body) between 1 and 4000 and body !~ '[\u0001-\u0008\u000B-\u001F\u007F]'),
  updated_at timestamptz not null default now(),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade
);
create index org_kit_steps_org on public.org_kit_steps (org_id);

-- Sem pessoa e sem time: vai para os leads (administradores, tech leads e quem lidera time do projeto).
create table public.org_handoffs (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null,
  project_id uuid not null,
  sender_id uuid not null,
  to_user uuid,
  to_team uuid,
  kind text not null check (kind in ('handoff', 'help')),
  title text not null check (title = btrim(title) and char_length(title) between 1 and 120 and title !~ '[\u0001-\u001F\u007F]'),
  -- Vira argumento do Git no computador de quem recebe, que confere de novo.
  branch text not null default '' check (branch = '' or (char_length(branch) <= 250 and branch ~ '^[^-[:space:]~^:?*\\\u0001-\u001F\u007F][^[:space:]~^:?*\\\u0001-\u001F\u007F]*$' and strpos(branch, '..') = 0 and strpos(branch, '[') = 0)),
  problem text not null default '' check (char_length(problem) <= 4000 and problem !~ '[\u0001-\u0008\u000B-\u001F\u007F]'),
  error text not null default '' check (char_length(error) <= 8000 and error !~ '[\u0001-\u0008\u000B-\u001F\u007F]'),
  tried text not null default '' check (char_length(tried) <= 4000 and tried !~ '[\u0001-\u0008\u000B-\u001F\u007F]'),
  summary text not null default '' check (char_length(summary) <= 8000 and summary !~ '[\u0001-\u0008\u000B-\u001F\u007F]'),
  created_at timestamptz not null default now(),
  closed_at timestamptz,
  unique (org_id, id),
  check (num_nonnulls(to_user, to_team) <= 1 and to_user is distinct from sender_id),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade,
  foreign key (org_id, sender_id) references public.org_members (org_id, user_id) on delete cascade,
  foreign key (org_id, to_user) references public.org_members (org_id, user_id) on delete cascade,
  foreign key (org_id, to_team) references public.org_teams (org_id, id) on delete cascade
);
create index org_handoffs_project on public.org_handoffs (org_id, project_id);
create index org_handoffs_sender on public.org_handoffs (org_id, sender_id);
create index org_handoffs_user on public.org_handoffs (org_id, to_user);
create index org_handoffs_team on public.org_handoffs (org_id, to_team);

create table public.org_handoff_replies (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null,
  handoff_id uuid not null,
  author_id uuid not null,
  body text not null check (char_length(btrim(body, E' \n\t')) >= 1 and char_length(body) <= 4000 and body !~ '[\u0001-\u0008\u000B-\u001F\u007F]'),
  at timestamptz not null default now(),
  foreign key (org_id, handoff_id) references public.org_handoffs (org_id, id) on delete cascade,
  foreign key (org_id, author_id) references public.org_members (org_id, user_id) on delete cascade
);
create index org_handoff_replies_handoff on public.org_handoff_replies (org_id, handoff_id);
create index org_handoff_replies_author on public.org_handoff_replies (org_id, author_id);

-- Um por pessoa, time e dia. Sem hora: a que horas alguém escreveu não interessa a ninguém.
create table public.org_dailies (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null,
  team_id uuid not null,
  user_id uuid not null,
  day date not null,
  body text not null default '' check (char_length(body) <= 4000 and body !~ '[\u0001-\u0008\u000B-\u001F\u007F]'),
  blockers text not null default '' check (char_length(blockers) <= 1000 and blockers !~ '[\u0001-\u0008\u000B-\u001F\u007F]'),
  unique (team_id, user_id, day),
  check (btrim(body || blockers, E' \n\t') <> ''),
  foreign key (org_id, team_id) references public.org_teams (org_id, id) on delete cascade,
  foreign key (org_id, user_id) references public.org_members (org_id, user_id) on delete cascade
);
create index org_dailies_day on public.org_dailies (org_id, day);
create index org_dailies_user on public.org_dailies (org_id, user_id);

revoke all on public.org_kit_env, public.org_kit_steps, public.org_handoffs, public.org_handoff_replies, public.org_dailies from public, anon, authenticated;
grant select on public.org_kit_env, public.org_kit_steps, public.org_handoffs, public.org_handoff_replies, public.org_dailies to authenticated;

alter table public.org_kit_env enable row level security;
alter table public.org_kit_steps enable row level security;
alter table public.org_handoffs enable row level security;
alter table public.org_handoff_replies enable row level security;
alter table public.org_dailies enable row level security;

-- Quem vê o quê -----------------------------------------------------------------------------------

-- As passagens que quem chama enviou ou recebeu, dentro do prazo. Quem recebe precisa ver o projeto.
create function sheepdesk_org.my_handoffs() returns setof uuid
language sql stable security definer set search_path = '' as $$
  select h.id
    from public.org_handoffs h
    join public.org_projects p on p.id = h.project_id
   where h.org_id in (select sheepdesk_org.orgs('{admin,lead,dev}'))
     and (h.closed_at is null or h.closed_at >= now() - interval '30 days')
     and h.created_at >= now() - interval '90 days'
     and (h.sender_id = auth.uid() or (
       (p.everyone or h.org_id in (select sheepdesk_org.orgs('{admin,lead}'))
         or exists (select 1 from public.org_project_teams x where x.project_id = p.id and x.team_id in (select sheepdesk_org.teams())))
       and (h.to_user = auth.uid()
         or h.to_team in (select sheepdesk_org.teams())
         or (h.to_user is null and h.to_team is null and (
           h.org_id in (select sheepdesk_org.orgs('{admin,lead}'))
           or exists (select 1 from public.org_project_teams x join public.org_team_members m on m.team_id = x.team_id
                       where x.project_id = p.id and m.user_id = auth.uid() and m.role = 'lead'))))));
$$;

create policy org_kit_env_read on public.org_kit_env for select to authenticated
  using (project_id in (select p.id from public.org_projects p));
create policy org_kit_steps_read on public.org_kit_steps for select to authenticated
  using (project_id in (select p.id from public.org_projects p));
create policy org_handoffs_read on public.org_handoffs for select to authenticated
  using (id in (select sheepdesk_org.my_handoffs()));
create policy org_handoff_replies_read on public.org_handoff_replies for select to authenticated
  using (handoff_id in (select sheepdesk_org.my_handoffs()));
-- O time e os leads. Quem saiu do time continua vendo (e podendo apagar) o que escreveu nele.
create policy org_dailies_read on public.org_dailies for select to authenticated
  using (day >= current_date - 30 and (
    org_id in (select sheepdesk_org.orgs('{admin,lead}'))
    or team_id in (select sheepdesk_org.teams())
    or (user_id = auth.uid() and org_id in (select sheepdesk_org.orgs('{admin,lead,dev}')))));

-- O que passou do prazo sai do banco na próxima escrita de qualquer pessoa. Antes disso, já não é lido.
create function sheepdesk_org.purge_work(p_org uuid) returns void
language sql security definer set search_path = '' as $$
  delete from public.org_handoffs h where h.org_id = p_org and (h.closed_at < now() - interval '30 days' or h.created_at < now() - interval '90 days');
  delete from public.org_dailies d where d.org_id = p_org and d.day < current_date - 30;
$$;

-- A passagem, se quem chama a enviou ou recebeu.
create function sheepdesk_org.require_handoff(p_org uuid, p_handoff uuid) returns public.org_handoffs
language plpgsql security definer set search_path = '' as $$
declare
  v_found public.org_handoffs;
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  select * into v_found from public.org_handoffs h
   where h.id = p_handoff and h.org_id = p_org and h.id in (select sheepdesk_org.my_handoffs());
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  return v_found;
end $$;

-- Kit: modelo do .env e primeiros passos ------------------------------------------------------------

-- Troca o modelo inteiro. `p_vars`: [{"file", "name", "note"}]. Qualquer outro campo é recusado, para que
-- um valor mandado por engano pare aqui em vez de ser ignorado em silêncio.
create function public.sheepdesk_org_save_kit_env(p_org uuid, p_project uuid, p_vars jsonb) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_project text;
begin
  if p_project is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  v_project := sheepdesk_org.require_standards(p_org, p_project);
  if p_vars is null or jsonb_typeof(p_vars) <> 'array' or jsonb_array_length(p_vars) > 200 then
    raise exception 'sheepdesk_org:bad_env';
  end if;
  if exists (select 1 from jsonb_array_elements(p_vars) v
              where jsonb_typeof(v) <> 'object'
                 or exists (select 1 from jsonb_each(case when jsonb_typeof(v) = 'object' then v else '{}' end) f
                             where f.key not in ('file', 'name', 'note') or jsonb_typeof(f.value) <> 'string')) then
    raise exception 'sheepdesk_org:bad_env';
  end if;
  delete from public.org_kit_env e where e.project_id = p_project;
  begin
    insert into public.org_kit_env (org_id, project_id, file, name, note, position)
    select p_org, p_project, v.value ->> 'file', v.value ->> 'name', btrim(coalesce(v.value ->> 'note', '')), v.ordinality
      from jsonb_array_elements(p_vars) with ordinality v;
  exception
    when check_violation or not_null_violation then raise exception 'sheepdesk_org:bad_env';
    when unique_violation then raise exception 'sheepdesk_org:env_repeated';
  end;
  perform sheepdesk_org.log(p_org, 'kit.env', p_project, v_project, jsonb_build_object('count', jsonb_array_length(p_vars)));
end $$;

-- Texto vazio: tira os primeiros passos.
create function public.sheepdesk_org_save_kit_steps(p_org uuid, p_project uuid, p_body text) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_project text;
  v_body text := btrim(replace(coalesce(p_body, ''), E'\r\n', E'\n'), E' \n');
begin
  if p_project is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  v_project := sheepdesk_org.require_standards(p_org, p_project);
  if v_body = '' then
    delete from public.org_kit_steps s where s.project_id = p_project;
  else
    begin
      insert into public.org_kit_steps (org_id, project_id, body) values (p_org, p_project, v_body)
      on conflict (project_id) do update set body = excluded.body, updated_at = now();
    exception when check_violation then
      raise exception 'sheepdesk_org:bad_steps';
    end;
  end if;
  perform sheepdesk_org.log(p_org, 'kit.steps', p_project, v_project);
end $$;

-- Passagem de bastão --------------------------------------------------------------------------------

-- Nada aqui vai para a auditoria: é conversa de trabalho, não ação administrativa.
create function public.sheepdesk_org_send_handoff(p_org uuid, p_project uuid, p_user uuid, p_team uuid, p_kind text, p_title text, p_branch text, p_problem text, p_error text, p_tried text, p_summary text) returns uuid
language plpgsql security definer set search_path = '' as $$
declare
  v_role text := sheepdesk_org.require_project(p_org, p_project);
  v_everyone boolean;
  v_id uuid;
begin
  perform sheepdesk_org.purge_work(p_org);
  select p.everyone into v_everyone from public.org_projects p where p.id = p_project;
  -- Quem não vê o projeto não recebe trabalho sobre ele.
  if p_user is not null and not exists (
    select 1 from public.org_members m
     where m.org_id = p_org and m.user_id = p_user and m.user_id <> auth.uid()
       and (m.role in ('admin', 'lead') or v_everyone or exists (
         select 1 from public.org_project_teams x join public.org_team_members t on t.team_id = x.team_id
          where x.project_id = p_project and t.org_id = p_org and t.user_id = p_user))) then
    raise exception 'sheepdesk_org:cannot_receive';
  end if;
  if p_team is not null and not exists (
    select 1 from public.org_teams t
     where t.id = p_team and t.org_id = p_org
       and (v_role in ('admin', 'lead') or exists (select 1 from public.org_team_members m where m.team_id = t.id and m.user_id = auth.uid()))
       and (v_everyone or exists (select 1 from public.org_project_teams x where x.project_id = p_project and x.team_id = t.id))) then
    raise exception 'sheepdesk_org:cannot_receive';
  end if;
  if (select count(*) from public.org_handoffs h where h.org_id = p_org and h.sender_id = auth.uid()) >= 100 then
    raise exception 'sheepdesk_org:too_many_handoffs';
  end if;
  begin
    insert into public.org_handoffs (org_id, project_id, sender_id, to_user, to_team, kind, title, branch, problem, error, tried, summary)
    values (p_org, p_project, auth.uid(), p_user, p_team, p_kind, p_title, coalesce(p_branch, ''), coalesce(p_problem, ''), coalesce(p_error, ''), coalesce(p_tried, ''), coalesce(p_summary, ''))
    returning id into v_id;
  exception when check_violation or not_null_violation then
    raise exception 'sheepdesk_org:bad_handoff';
  end;
  return v_id;
end $$;

create function public.sheepdesk_org_reply_handoff(p_org uuid, p_handoff uuid, p_body text) returns uuid
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_handoff public.org_handoffs := sheepdesk_org.require_handoff(p_org, p_handoff);
  v_id uuid;
begin
  if v_handoff.closed_at is not null then
    raise exception 'sheepdesk_org:handoff_closed';
  end if;
  if (select count(*) from public.org_handoff_replies r where r.handoff_id = p_handoff) >= 100 then
    raise exception 'sheepdesk_org:too_many_replies';
  end if;
  begin
    insert into public.org_handoff_replies (org_id, handoff_id, author_id, body) values (p_org, p_handoff, auth.uid(), p_body) returning id into v_id;
  exception when check_violation or not_null_violation then
    raise exception 'sheepdesk_org:bad_handoff';
  end;
  return v_id;
end $$;

-- Encerra ou reabre. Vale para quem enviou e para quem recebeu.
create function public.sheepdesk_org_close_handoff(p_org uuid, p_handoff uuid, p_closed boolean) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_handoff public.org_handoffs := sheepdesk_org.require_handoff(p_org, p_handoff);
begin
  update public.org_handoffs h set closed_at = case when coalesce(p_closed, true) then coalesce(h.closed_at, now()) end where h.id = v_handoff.id;
  perform sheepdesk_org.purge_work(p_org);
end $$;

-- Apaga de verdade, com as respostas, para os dois lados.
create function public.sheepdesk_org_delete_handoff(p_org uuid, p_handoff uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_handoff public.org_handoffs := sheepdesk_org.require_handoff(p_org, p_handoff);
begin
  delete from public.org_handoffs h where h.id = v_handoff.id;
end $$;

-- Daily do time ---------------------------------------------------------------------------------------

-- Publica ou troca o próprio daily do dia. O dia é o do computador da pessoa, com folga para o fuso.
create function public.sheepdesk_org_publish_daily(p_org uuid, p_team uuid, p_day date, p_body text, p_blockers text) returns uuid
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_id uuid;
begin
  if not exists (select 1 from public.org_team_members t where t.org_id = p_org and t.team_id = p_team and t.user_id = auth.uid()) then
    raise exception 'sheepdesk_org:not_found';
  end if;
  if p_day is null or p_day not between current_date - 7 and current_date + 1 then
    raise exception 'sheepdesk_org:bad_day';
  end if;
  perform sheepdesk_org.purge_work(p_org);
  begin
    insert into public.org_dailies (org_id, team_id, user_id, day, body, blockers)
    values (p_org, p_team, auth.uid(), p_day, coalesce(p_body, ''), coalesce(p_blockers, ''))
    on conflict (team_id, user_id, day) do update set body = excluded.body, blockers = excluded.blockers
    returning id into v_id;
  exception when check_violation then
    raise exception 'sheepdesk_org:bad_daily';
  end;
  return v_id;
end $$;

create function public.sheepdesk_org_delete_daily(p_org uuid, p_daily uuid) returns void
language plpgsql security definer set search_path = '' as $$
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  delete from public.org_dailies d where d.id = p_daily and d.org_id = p_org and d.user_id = auth.uid();
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
end $$;

-- Leitura ----------------------------------------------------------------------------------------------

-- O que acompanha o estado da organização: o kit e a lista de passagens, sem o conteúdo delas (que o app
-- busca ao abrir e não guarda em disco). O RLS decide o que cada um vê.
create function public.sheepdesk_org_work_state(p_org uuid) returns jsonb
language sql stable security invoker set search_path = '' as $$
  select jsonb_build_object(
    'env', coalesce((select jsonb_agg(jsonb_build_object('project_id', e.project_id, 'file', e.file, 'name', e.name, 'note', e.note) order by e.project_id, e.position)
                       from public.org_kit_env e where e.org_id = p_org), '[]'),
    'steps', coalesce((select jsonb_agg(jsonb_build_object('project_id', s.project_id, 'body', s.body))
                         from public.org_kit_steps s where s.org_id = p_org), '[]'),
    'handoffs', coalesce((select jsonb_agg(jsonb_build_object('id', h.id, 'project_id', h.project_id, 'sender_id', h.sender_id, 'to_user', h.to_user, 'to_team', h.to_team,
                                   'kind', h.kind, 'title', h.title, 'branch', h.branch, 'created_at', h.created_at, 'closed_at', h.closed_at,
                                   'replies', (select count(*) from public.org_handoff_replies r where r.handoff_id = h.id)) order by h.created_at desc)
                            from (select * from public.org_handoffs x where x.org_id = p_org order by x.created_at desc limit 300) h), '[]'));
$$;

create function public.sheepdesk_org_handoff(p_org uuid, p_handoff uuid) returns jsonb
language sql stable security invoker set search_path = '' as $$
  select jsonb_build_object('id', h.id, 'project_id', h.project_id, 'title', h.title, 'branch', h.branch, 'problem', h.problem, 'error', h.error, 'tried', h.tried, 'summary', h.summary,
           'replies', coalesce((select jsonb_agg(jsonb_build_object('id', r.id, 'author_id', r.author_id, 'body', r.body, 'at', r.at) order by r.at, r.id)
                                  from public.org_handoff_replies r where r.handoff_id = h.id), '[]'))
    from public.org_handoffs h where h.org_id = p_org and h.id = p_handoff;
$$;

-- Os dailies de um dia, dos times que quem chama vê. Só o que foi escrito: não existe "quem não publicou".
create function public.sheepdesk_org_dailies(p_org uuid, p_day date) returns jsonb
language sql stable security invoker set search_path = '' as $$
  select coalesce(jsonb_agg(jsonb_build_object('id', d.id, 'team_id', d.team_id, 'user_id', d.user_id, 'day', d.day, 'body', d.body, 'blockers', d.blockers)), '[]')
    from public.org_dailies d where d.org_id = p_org and d.day = p_day;
$$;

-- "O que a equipe vê sobre mim", agora com as passagens de bastão e os dailies.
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
    'audit', coalesce((select jsonb_agg(jsonb_build_object('id', a.id, 'at', a.at, 'actor_name', a.actor_name, 'event', a.event, 'target', a.target, 'details', a.details) order by a.id desc)
                         from (select * from public.org_audit a where a.org_id = p_org and auth.uid() in (a.actor_id, a.target_id) order by a.id desc limit 200) a), '[]'));
end $$;

create or replace function public.sheepdesk_org_schema() returns jsonb
language sql stable security invoker set search_path = '' as $$
  select '{"version": 4, "min_app": 1}'::jsonb;
$$;

-- Permissões -------------------------------------------------------------------------------------

revoke execute on function
  sheepdesk_org.env_file_ok(text),
  sheepdesk_org.env_name_ok(text),
  sheepdesk_org.env_note_ok(text),
  sheepdesk_org.my_handoffs(),
  sheepdesk_org.purge_work(uuid),
  sheepdesk_org.require_handoff(uuid, uuid),
  public.sheepdesk_org_save_kit_env(uuid, uuid, jsonb),
  public.sheepdesk_org_save_kit_steps(uuid, uuid, text),
  public.sheepdesk_org_send_handoff(uuid, uuid, uuid, uuid, text, text, text, text, text, text, text),
  public.sheepdesk_org_reply_handoff(uuid, uuid, text),
  public.sheepdesk_org_close_handoff(uuid, uuid, boolean),
  public.sheepdesk_org_delete_handoff(uuid, uuid),
  public.sheepdesk_org_publish_daily(uuid, uuid, date, text, text),
  public.sheepdesk_org_delete_daily(uuid, uuid),
  public.sheepdesk_org_work_state(uuid),
  public.sheepdesk_org_handoff(uuid, uuid),
  public.sheepdesk_org_dailies(uuid, date)
from public, anon, authenticated, service_role;

-- Usada pelas políticas: diz só o que é de quem pergunta.
grant execute on function sheepdesk_org.my_handoffs() to authenticated;

grant execute on function
  public.sheepdesk_org_save_kit_env(uuid, uuid, jsonb),
  public.sheepdesk_org_save_kit_steps(uuid, uuid, text),
  public.sheepdesk_org_send_handoff(uuid, uuid, uuid, uuid, text, text, text, text, text, text, text),
  public.sheepdesk_org_reply_handoff(uuid, uuid, text),
  public.sheepdesk_org_close_handoff(uuid, uuid, boolean),
  public.sheepdesk_org_delete_handoff(uuid, uuid),
  public.sheepdesk_org_publish_daily(uuid, uuid, date, text, text),
  public.sheepdesk_org_delete_daily(uuid, uuid),
  public.sheepdesk_org_work_state(uuid),
  public.sheepdesk_org_handoff(uuid, uuid),
  public.sheepdesk_org_dailies(uuid, date)
to authenticated;
