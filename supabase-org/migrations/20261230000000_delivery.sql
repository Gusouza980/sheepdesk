-- SheepDesk, banco da ORGANIZAÇÃO, versão 5: tarefas, publicação, servidores do time e incidentes.
--
-- 1. Tarefas: guarda só ONDE o time as acompanha (issues do GitHub/GitLab ou um endereço). O conteúdo
--    das issues, quem é responsável por cada uma e o que alguém está fazendo não vêm para cá.
-- 2. Ambientes: como saber o que está publicado em cada um. Publicar continua fora do SheepDesk.
-- 3. Servidores: nome, endereço, porta, ambiente, pastas de log e o nome do banco. Não existe coluna de
--    usuário, chave, senha nem texto de conexão: cada pessoa usa os dela, no próprio computador.
-- 4. Incidentes: ao encerrar, a causa e a correção ficam como base de soluções. Os trechos de log somem
--    90 dias depois de encerrado.
--
-- Colisões e métricas de fluxo não têm tabela: são calculadas em cada computador, do GitHub/GitLab.
-- Nada aqui mede uma pessoa, e isso é de propósito.
--
-- Só acrescenta: apps que conhecem as versões 1 a 4 continuam funcionando.

-- Conferências ----------------------------------------------------------------------------------

-- O endereço vira argumento do ssh no computador de quem importa, que confere de novo (`ssh::valid_host`).
create function sheepdesk_org.host_ok(p_host text) returns boolean
language sql immutable set search_path = '' as $$
  select p_host is not null and char_length(p_host) <= 253
     and (p_host ~ '^[A-Za-z0-9][A-Za-z0-9-]{0,62}(\.[A-Za-z0-9][A-Za-z0-9-]{0,62})*$' or p_host ~ '^[0-9A-Fa-f:][0-9A-Fa-f:.]*:[0-9A-Fa-f:.]*$');
$$;

-- Pasta de log: caminho completo, sem espaço, aspas nem trecho começando com ponto ou hífen, e nunca as
-- pastas do sistema. O app confere mais (`ssh::valid_allowed_dir`), ao salvar e ao importar.
create function sheepdesk_org.log_dirs_ok(p_dirs text[]) returns boolean
language sql immutable set search_path = '' as $$
  select p_dirs is not null and cardinality(p_dirs) <= 10 and coalesce(array_ndims(p_dirs), 1) = 1
     and not exists (select 1 from unnest(p_dirs) d
                      where d is null or char_length(d) > 200
                         or d !~ '^(/[A-Za-z0-9_@+][A-Za-z0-9_@+.-]*){2,}$'
                         or d ~ '^/(etc|root|proc|sys|dev|boot|run)/' or d ~ '^/var/lib/docker(/|$)');
$$;

-- Para comparar textos sem diferença de maiúsculas e de acentos comuns. O app faz o mesmo (`incidents::fold`).
create function sheepdesk_org.fold(p_text text) returns text
language sql immutable set search_path = '' as $$
  select translate(lower(coalesce(p_text, '')), 'áàâãäéèêëíìîïóòôõöúùûüçñ', 'aaaaaeeeeiiiiooooouuuucn');
$$;

-- Tabelas ---------------------------------------------------------------------------------------

-- Sem projeto: o padrão da organização. Sem linha nenhuma: issues.
create table public.org_task_settings (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null references public.organizations (id) on delete cascade,
  project_id uuid,
  mode text not null check (mode in ('issues', 'link')),
  url text not null default '' check (url = '' or (char_length(url) <= 500 and url ~ '^https://[A-Za-z0-9][^[:space:]@\\"''<>\u0001-\u001F\u007F]*$')),
  updated_at timestamptz not null default now(),
  unique nulls not distinct (org_id, project_id),
  check ((mode = 'link') = (url <> '')),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade
);

-- Um ambiente de um projeto e de onde sai "o que está publicado".
create table public.org_environments (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null,
  project_id uuid not null,
  name text not null check (name = btrim(name) and char_length(name) between 1 and 40 and name !~ '[\u0001-\u001F\u007F]'),
  -- A tag mais recente que casa, a ponta de uma branch, ou o commit marcado por quem lidera.
  method text not null check (method in ('tag', 'branch', 'manual')),
  ref text not null default '' check (char_length(ref) <= 200 and (ref = '' or ref ~ '^[A-Za-z0-9*_][A-Za-z0-9*._/+@#-]*$') and strpos(ref, '..') = 0 and strpos(ref, '**') = 0),
  -- De onde sai o que vai para este ambiente. Vazio: a branch principal do repositório.
  source text not null default '' check (char_length(source) <= 200 and (source = '' or source ~ '^[A-Za-z0-9_][A-Za-z0-9._/+@#-]*$') and strpos(source, '..') = 0),
  published_sha text check (published_sha ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'),
  published_at timestamptz,
  position integer not null default 0,
  check ((method = 'manual') = (ref = '')),
  check (method <> 'branch' or strpos(ref, '*') = 0),
  check (method = 'manual' or published_sha is null),
  check ((published_sha is null) = (published_at is null)),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade
);
create index org_environments_project on public.org_environments (org_id, project_id);
create unique index org_environments_name on public.org_environments (project_id, lower(name));

-- Sem projeto: de toda a organização.
create table public.org_servers (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null references public.organizations (id) on delete cascade,
  project_id uuid,
  name text not null check (name = btrim(name) and char_length(name) between 1 and 80 and name !~ '[\u0001-\u001F\u007F]' and strpos(name, '://') = 0),
  host text not null check (sheepdesk_org.host_ok(host)),
  port integer not null default 22 check (port between 1 and 65535),
  environment text not null check (environment in ('producao', 'homologacao', 'teste')),
  log_dirs text[] not null default '{}' check (sheepdesk_org.log_dirs_ok(log_dirs)),
  db_engine text not null default '' check (db_engine in ('', 'postgres', 'mysql', 'mariadb')),
  -- Só o nome: um texto de conexão não cabe aqui.
  db_name text not null default '' check (db_name = '' or (char_length(db_name) <= 63 and db_name ~ '^[A-Za-z0-9_][A-Za-z0-9_.-]*$')),
  updated_at timestamptz not null default now(),
  check ((db_engine = '') = (db_name = '')),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade
);
create index org_servers_project on public.org_servers (org_id, project_id);

create table public.org_incidents (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null,
  project_id uuid not null,
  title text not null check (title = btrim(title) and char_length(title) between 1 and 120 and title !~ '[\u0001-\u001F\u007F]'),
  environment text not null default '' check (environment = btrim(environment) and char_length(environment) <= 40 and environment !~ '[\u0001-\u001F\u007F]'),
  severity text not null check (severity in ('critical', 'high', 'medium', 'low')),
  -- Quem saiu da organização some daqui; o registro, que é do time, fica.
  created_by uuid,
  owner_id uuid,
  error text not null default '' check (char_length(error) <= 8000 and error !~ '[\u0001-\u0008\u000B-\u001F\u007F]'),
  cause text not null default '' check (char_length(cause) <= 4000 and cause !~ '[\u0001-\u0008\u000B-\u001F\u007F]'),
  fix text not null default '' check (char_length(fix) <= 4000 and fix !~ '[\u0001-\u0008\u000B-\u001F\u007F]'),
  opened_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  closed_at timestamptz,
  unique (org_id, id),
  check (closed_at is null or btrim(fix, E' \n\t') <> ''),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade,
  foreign key (org_id, created_by) references public.org_members (org_id, user_id) on delete set null (created_by),
  foreign key (org_id, owner_id) references public.org_members (org_id, user_id) on delete set null (owner_id)
);
create index org_incidents_project on public.org_incidents (org_id, project_id);
create index org_incidents_creator on public.org_incidents (org_id, created_by);
create index org_incidents_owner on public.org_incidents (org_id, owner_id);

-- A linha do tempo.
create table public.org_incident_notes (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null,
  incident_id uuid not null,
  author_id uuid,
  kind text not null check (kind in ('opened', 'closed', 'reopened', 'note', 'log', 'investigation')),
  body text not null default '' check (char_length(body) <= 8000 and body !~ '[\u0001-\u0008\u000B-\u001F\u007F]'),
  at timestamptz not null default now(),
  check ((kind in ('opened', 'closed', 'reopened')) = (btrim(body, E' \n\t') = '')),
  foreign key (org_id, incident_id) references public.org_incidents (org_id, id) on delete cascade,
  foreign key (org_id, author_id) references public.org_members (org_id, user_id) on delete set null (author_id)
);
create index org_incident_notes_incident on public.org_incident_notes (org_id, incident_id);
create index org_incident_notes_author on public.org_incident_notes (org_id, author_id);

revoke all on public.org_task_settings, public.org_environments, public.org_servers, public.org_incidents, public.org_incident_notes from public, anon, authenticated;
grant select on public.org_task_settings, public.org_environments, public.org_servers, public.org_incidents, public.org_incident_notes to authenticated;

alter table public.org_task_settings enable row level security;
alter table public.org_environments enable row level security;
alter table public.org_servers enable row level security;
alter table public.org_incidents enable row level security;
alter table public.org_incident_notes enable row level security;

-- Quem vê o quê: quem vê o projeto. O que é de toda a organização, qualquer membro.
create policy org_task_settings_read on public.org_task_settings for select to authenticated
  using (project_id in (select p.id from public.org_projects p) or (project_id is null and org_id in (select sheepdesk_org.orgs('{admin,lead,dev}'))));
create policy org_environments_read on public.org_environments for select to authenticated
  using (project_id in (select p.id from public.org_projects p));
create policy org_servers_read on public.org_servers for select to authenticated
  using (project_id in (select p.id from public.org_projects p) or (project_id is null and org_id in (select sheepdesk_org.orgs('{admin,lead,dev}'))));
create policy org_incidents_read on public.org_incidents for select to authenticated
  using (project_id in (select p.id from public.org_projects p));
create policy org_incident_notes_read on public.org_incident_notes for select to authenticated
  using (incident_id in (select i.id from public.org_incidents i where kind <> 'log' or i.closed_at is null or i.closed_at >= now() - interval '90 days'));

-- Trechos de log que passaram do prazo saem do banco na próxima escrita. Antes disso, já não são lidos.
create function sheepdesk_org.purge_incidents(p_org uuid) returns void
language sql security definer set search_path = '' as $$
  delete from public.org_incident_notes n using public.org_incidents i
   where n.org_id = p_org and i.id = n.incident_id and n.kind = 'log' and i.closed_at < now() - interval '90 days';
$$;

-- O incidente, se quem chama vê o projeto dele.
create function sheepdesk_org.require_incident(p_org uuid, p_incident uuid) returns public.org_incidents
language plpgsql security definer set search_path = '' as $$
declare
  v_found public.org_incidents;
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  select * into v_found from public.org_incidents i where i.id = p_incident and i.org_id = p_org;
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  perform sheepdesk_org.require_project(p_org, v_found.project_id);
  return v_found;
end $$;

-- O responsável precisa ver o projeto.
create function sheepdesk_org.check_owner(p_org uuid, p_project uuid, p_owner uuid) returns void
language plpgsql security definer set search_path = '' as $$
begin
  if p_owner is not null and not exists (
    select 1 from public.org_members m join public.org_projects p on p.org_id = m.org_id and p.id = p_project
     where m.org_id = p_org and m.user_id = p_owner
       and (m.role in ('admin', 'lead') or p.everyone or exists (
         select 1 from public.org_project_teams x join public.org_team_members t on t.team_id = x.team_id
          where x.project_id = p_project and t.org_id = p_org and t.user_id = p_owner))) then
    raise exception 'sheepdesk_org:cannot_own';
  end if;
end $$;

-- Tarefas: onde o time as acompanha ----------------------------------------------------------------

-- `p_mode` vazio: volta ao padrão (o da organização ou, nela, issues).
create function public.sheepdesk_org_save_task_settings(p_org uuid, p_project uuid, p_mode text, p_url text) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_project text := sheepdesk_org.require_standards(p_org, p_project);
begin
  if p_mode is null then
    delete from public.org_task_settings s where s.org_id = p_org and s.project_id is not distinct from p_project;
  else
    begin
      insert into public.org_task_settings (org_id, project_id, mode, url)
      values (p_org, p_project, p_mode, case when p_mode = 'link' then coalesce(btrim(p_url), '') else '' end)
      on conflict (org_id, project_id) do update set mode = excluded.mode, url = excluded.url, updated_at = now();
    exception when check_violation then
      raise exception 'sheepdesk_org:bad_tasks';
    end;
  end if;
  perform sheepdesk_org.log(p_org, 'tasks.settings', p_project, v_project, jsonb_build_object('mode', p_mode));
end $$;

-- Ambientes ------------------------------------------------------------------------------------------

create function public.sheepdesk_org_save_environment(p_org uuid, p_environment uuid, p_project uuid, p_name text, p_method text, p_ref text, p_source text) returns uuid
language plpgsql security definer set search_path = '' as $$
declare
  v_project text;
  v_old public.org_environments;
  v_id uuid := p_environment;
begin
  if p_project is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  v_project := sheepdesk_org.require_standards(p_org, p_project);
  if p_environment is not null then
    select * into v_old from public.org_environments e where e.id = p_environment and e.org_id = p_org and e.project_id = p_project;
    if not found then
      raise exception 'sheepdesk_org:not_found';
    end if;
  elsif (select count(*) from public.org_environments e where e.project_id = p_project) >= 10 then
    raise exception 'sheepdesk_org:too_many_environments';
  end if;
  begin
    if p_environment is null then
      insert into public.org_environments (org_id, project_id, name, method, ref, source, position)
      values (p_org, p_project, btrim(p_name), p_method, case when p_method = 'manual' then '' else coalesce(btrim(p_ref), '') end, coalesce(btrim(p_source), ''),
              (select coalesce(max(e.position), 0) + 1 from public.org_environments e where e.project_id = p_project))
      returning id into v_id;
    else
      -- Trocar a forma de saber o que está publicado apaga a marca manual.
      update public.org_environments e
         set name = btrim(p_name), method = p_method, ref = case when p_method = 'manual' then '' else coalesce(btrim(p_ref), '') end, source = coalesce(btrim(p_source), ''),
             published_sha = case when p_method = 'manual' then e.published_sha end, published_at = case when p_method = 'manual' then e.published_at end
       where e.id = p_environment;
    end if;
  exception
    when check_violation or not_null_violation then raise exception 'sheepdesk_org:bad_environment';
    when unique_violation then raise exception 'sheepdesk_org:environment_exists';
  end;
  perform sheepdesk_org.log(p_org, 'environment.saved', p_project, v_project, jsonb_build_object('name', btrim(p_name), 'method', p_method));
  return v_id;
end $$;

create function public.sheepdesk_org_delete_environment(p_org uuid, p_environment uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_old public.org_environments;
  v_project text;
begin
  select * into v_old from public.org_environments e where e.id = p_environment and e.org_id = p_org;
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  v_project := sheepdesk_org.require_standards(p_org, v_old.project_id);
  delete from public.org_environments e where e.id = p_environment;
  perform sheepdesk_org.log(p_org, 'environment.deleted', v_old.project_id, v_project, jsonb_build_object('name', v_old.name));
end $$;

-- "Publicado até aqui". Só registra: nada é publicado por isto.
create function public.sheepdesk_org_mark_published(p_org uuid, p_environment uuid, p_sha text) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_old public.org_environments;
  v_project text;
begin
  select * into v_old from public.org_environments e where e.id = p_environment and e.org_id = p_org;
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  v_project := sheepdesk_org.require_standards(p_org, v_old.project_id);
  if v_old.method <> 'manual' or p_sha is null then
    raise exception 'sheepdesk_org:bad_environment';
  end if;
  begin
    update public.org_environments e set published_sha = p_sha, published_at = now() where e.id = p_environment;
  exception when check_violation then
    raise exception 'sheepdesk_org:bad_environment';
  end;
  perform sheepdesk_org.log(p_org, 'environment.published', v_old.project_id, v_project, jsonb_build_object('name', v_old.name, 'sha', left(p_sha, 10)));
end $$;

-- Servidores ----------------------------------------------------------------------------------------------

create function public.sheepdesk_org_save_server(p_org uuid, p_server uuid, p_project uuid, p_name text, p_host text, p_port integer, p_environment text, p_log_dirs text[], p_db_engine text, p_db_name text) returns uuid
language plpgsql security definer set search_path = '' as $$
declare
  v_project text := sheepdesk_org.require_standards(p_org, p_project);
  v_old public.org_servers;
  v_id uuid := p_server;
begin
  if p_server is not null then
    select * into v_old from public.org_servers s where s.id = p_server and s.org_id = p_org;
    if not found then
      raise exception 'sheepdesk_org:not_found';
    end if;
    if v_old.project_id is distinct from p_project then
      perform sheepdesk_org.require_standards(p_org, v_old.project_id);
    end if;
  elsif (select count(*) from public.org_servers s where s.org_id = p_org) >= 200 then
    raise exception 'sheepdesk_org:too_many_servers';
  end if;
  begin
    if p_server is null then
      insert into public.org_servers (org_id, project_id, name, host, port, environment, log_dirs, db_engine, db_name)
      values (p_org, p_project, btrim(p_name), p_host, p_port, p_environment, coalesce(p_log_dirs, '{}'), coalesce(p_db_engine, ''), coalesce(p_db_name, ''))
      returning id into v_id;
    else
      update public.org_servers s
         set project_id = p_project, name = btrim(p_name), host = p_host, port = p_port, environment = p_environment, log_dirs = coalesce(p_log_dirs, '{}'),
             db_engine = coalesce(p_db_engine, ''), db_name = coalesce(p_db_name, ''), updated_at = now()
       where s.id = p_server;
    end if;
  exception when check_violation or not_null_violation then
    raise exception 'sheepdesk_org:bad_server';
  end;
  perform sheepdesk_org.log(p_org, case when p_server is null then 'server.created' else 'server.updated' end, v_id, btrim(p_name),
    jsonb_build_object('project', v_project, 'host', p_host, 'from', nullif(v_old.host, p_host)));
  return v_id;
end $$;

create function public.sheepdesk_org_delete_server(p_org uuid, p_server uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_old public.org_servers;
begin
  select * into v_old from public.org_servers s where s.id = p_server and s.org_id = p_org;
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  perform sheepdesk_org.require_standards(p_org, v_old.project_id);
  delete from public.org_servers s where s.id = p_server;
  perform sheepdesk_org.log(p_org, 'server.deleted', p_server, v_old.name);
end $$;

-- Incidentes --------------------------------------------------------------------------------------------------

create function public.sheepdesk_org_open_incident(p_org uuid, p_project uuid, p_title text, p_environment text, p_severity text, p_owner uuid, p_error text) returns uuid
language plpgsql security definer set search_path = '' as $$
declare
  v_role text := sheepdesk_org.require_project(p_org, p_project);
  v_id uuid;
begin
  perform sheepdesk_org.purge_incidents(p_org);
  perform sheepdesk_org.check_owner(p_org, p_project, p_owner);
  if (select count(*) from public.org_incidents i where i.org_id = p_org) >= 2000 then
    raise exception 'sheepdesk_org:too_many_incidents';
  end if;
  begin
    insert into public.org_incidents (org_id, project_id, title, environment, severity, created_by, owner_id, error)
    values (p_org, p_project, btrim(p_title), btrim(coalesce(p_environment, '')), p_severity, auth.uid(), p_owner, coalesce(p_error, ''))
    returning id into v_id;
  exception when check_violation or not_null_violation then
    raise exception 'sheepdesk_org:bad_incident';
  end;
  insert into public.org_incident_notes (org_id, incident_id, author_id, kind) values (p_org, v_id, auth.uid(), 'opened');
  return v_id;
end $$;

-- `p_seen`: a versão que a pessoa tinha na tela. Se outra mudou antes, nada é gravado por cima.
create function public.sheepdesk_org_update_incident(p_org uuid, p_incident uuid, p_seen timestamptz, p_title text, p_environment text, p_severity text, p_owner uuid, p_error text, p_cause text, p_fix text) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_old public.org_incidents := sheepdesk_org.require_incident(p_org, p_incident);
begin
  if v_old.updated_at is distinct from p_seen then
    raise exception 'sheepdesk_org:incident_changed';
  end if;
  if p_owner is distinct from v_old.owner_id then
    perform sheepdesk_org.check_owner(p_org, v_old.project_id, p_owner);
  end if;
  if v_old.closed_at is not null and btrim(coalesce(p_fix, ''), E' \n\t') = '' then
    raise exception 'sheepdesk_org:needs_fix';
  end if;
  begin
    update public.org_incidents i
       set title = btrim(p_title), environment = btrim(coalesce(p_environment, '')), severity = p_severity, owner_id = p_owner,
           error = coalesce(p_error, ''), cause = coalesce(p_cause, ''), fix = coalesce(p_fix, ''), updated_at = clock_timestamp()
     where i.id = p_incident;
  exception when check_violation or not_null_violation then
    raise exception 'sheepdesk_org:bad_incident';
  end;
end $$;

-- Encerrar exige a correção: é ela que ajuda o próximo.
create function public.sheepdesk_org_close_incident(p_org uuid, p_incident uuid, p_closed boolean) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_old public.org_incidents := sheepdesk_org.require_incident(p_org, p_incident);
  v_closed boolean := coalesce(p_closed, true);
begin
  if (v_old.closed_at is not null) = v_closed then
    return;
  end if;
  if v_closed and btrim(v_old.fix, E' \n\t') = '' then
    raise exception 'sheepdesk_org:needs_fix';
  end if;
  update public.org_incidents i set closed_at = case when v_closed then now() end, updated_at = clock_timestamp() where i.id = p_incident;
  insert into public.org_incident_notes (org_id, incident_id, author_id, kind) values (p_org, p_incident, auth.uid(), case when v_closed then 'closed' else 'reopened' end);
  perform sheepdesk_org.purge_incidents(p_org);
end $$;

create function public.sheepdesk_org_add_incident_note(p_org uuid, p_incident uuid, p_kind text, p_body text) returns uuid
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_incident public.org_incidents := sheepdesk_org.require_incident(p_org, p_incident);
  v_id uuid;
begin
  if p_kind is null or p_kind not in ('note', 'log', 'investigation') then
    raise exception 'sheepdesk_org:bad_incident';
  end if;
  if v_incident.closed_at is not null then
    raise exception 'sheepdesk_org:incident_closed';
  end if;
  if (select count(*) from public.org_incident_notes n where n.incident_id = p_incident) >= 200 then
    raise exception 'sheepdesk_org:too_many_notes';
  end if;
  begin
    insert into public.org_incident_notes (org_id, incident_id, author_id, kind, body) values (p_org, p_incident, auth.uid(), p_kind, p_body) returning id into v_id;
  exception when check_violation or not_null_violation then
    raise exception 'sheepdesk_org:bad_incident';
  end;
  return v_id;
end $$;

-- Quem escreveu apaga o que escreveu; quem edita o projeto, qualquer texto (um segredo que passou, por exemplo).
create function public.sheepdesk_org_delete_incident_note(p_org uuid, p_note uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_note public.org_incident_notes;
  v_incident public.org_incidents;
begin
  select * into v_note from public.org_incident_notes n where n.id = p_note and n.org_id = p_org and n.kind in ('note', 'log', 'investigation');
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  v_incident := sheepdesk_org.require_incident(p_org, v_note.incident_id);
  if v_note.author_id is distinct from auth.uid() then
    perform sheepdesk_org.require_standards(p_org, v_incident.project_id);
  end if;
  delete from public.org_incident_notes n where n.id = p_note;
end $$;

create function public.sheepdesk_org_delete_incident(p_org uuid, p_incident uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_old public.org_incidents := sheepdesk_org.require_incident(p_org, p_incident);
begin
  -- Depois de encerrado é do time: só quem edita o projeto apaga.
  if v_old.closed_at is not null or v_old.created_by is distinct from auth.uid() then
    perform sheepdesk_org.require_standards(p_org, v_old.project_id);
  end if;
  delete from public.org_incidents i where i.id = p_incident;
  perform sheepdesk_org.log(p_org, 'incident.deleted', p_incident, v_old.title);
end $$;

-- Leitura ----------------------------------------------------------------------------------------------

-- O que acompanha o estado da organização. Dos incidentes, só a lista: o conteúdo é buscado ao abrir e
-- não fica em disco. Entram os abertos e os encerrados há pouco; os outros, pela busca de soluções.
create function public.sheepdesk_org_delivery_state(p_org uuid) returns jsonb
language sql stable security invoker set search_path = '' as $$
  select jsonb_build_object(
    'tasks', coalesce((select jsonb_agg(jsonb_build_object('project_id', s.project_id, 'mode', s.mode, 'url', s.url)) from public.org_task_settings s where s.org_id = p_org), '[]'),
    'environments', coalesce((select jsonb_agg(jsonb_build_object('id', e.id, 'project_id', e.project_id, 'name', e.name, 'method', e.method, 'ref', e.ref, 'source', e.source,
                                       'published_sha', e.published_sha, 'published_at', e.published_at) order by e.project_id, e.position, lower(e.name))
                                from public.org_environments e where e.org_id = p_org), '[]'),
    'servers', coalesce((select jsonb_agg(jsonb_build_object('id', s.id, 'project_id', s.project_id, 'name', s.name, 'host', s.host, 'port', s.port, 'environment', s.environment,
                                  'log_dirs', s.log_dirs, 'db_engine', s.db_engine, 'db_name', s.db_name) order by lower(s.name), s.id)
                           from public.org_servers s where s.org_id = p_org), '[]'),
    'incidents', coalesce((select jsonb_agg(jsonb_build_object('id', i.id, 'project_id', i.project_id, 'title', i.title, 'environment', i.environment, 'severity', i.severity,
                                    'created_by', i.created_by, 'owner_id', i.owner_id, 'opened_at', i.opened_at, 'closed_at', i.closed_at) order by i.opened_at desc)
                             from (select * from public.org_incidents x where x.org_id = p_org and (x.closed_at is null or x.closed_at >= now() - interval '30 days')
                                    order by x.closed_at nulls first, x.opened_at desc limit 300) i), '[]'));
$$;

create function public.sheepdesk_org_incident(p_org uuid, p_incident uuid) returns jsonb
language sql stable security invoker set search_path = '' as $$
  select jsonb_build_object('id', i.id, 'project_id', i.project_id, 'title', i.title, 'environment', i.environment, 'severity', i.severity, 'created_by', i.created_by, 'owner_id', i.owner_id,
           'error', i.error, 'cause', i.cause, 'fix', i.fix, 'opened_at', i.opened_at, 'updated_at', i.updated_at, 'closed_at', i.closed_at,
           'notes', coalesce((select jsonb_agg(jsonb_build_object('id', n.id, 'author_id', n.author_id, 'kind', n.kind, 'body', n.body, 'at', n.at) order by n.at, n.id)
                                from public.org_incident_notes n where n.incident_id = i.id), '[]'))
    from public.org_incidents i where i.org_id = p_org and i.id = p_incident;
$$;

-- A base de soluções: os incidentes encerrados em que aparecem as palavras, dos mais parecidos para os
-- menos. Sem palavras, os encerrados por último. As palavras não ficam guardadas.
create function public.sheepdesk_org_solutions(p_org uuid, p_words text[]) returns jsonb
language sql stable security invoker set search_path = '' as $$
  with words as (
    select distinct sheepdesk_org.fold(w) as word from unnest(p_words[1:20]) w where char_length(w) between 2 and 60
  ), texts as (
    select i.*, sheepdesk_org.fold(i.title) as t, sheepdesk_org.fold(i.error) as e, sheepdesk_org.fold(i.cause || ' ' || i.fix) as c
      from public.org_incidents i where i.org_id = p_org and i.closed_at is not null
  ), found as (
    select x.*, s.score, s.hits
      from texts x cross join lateral (
        select coalesce(sum(case when strpos(x.t, w.word) > 0 then 3 when strpos(x.e, w.word) > 0 then 2 when strpos(x.c, w.word) > 0 then 1 else 0 end), 0) as score,
               count(*) filter (where strpos(x.t, w.word) > 0 or strpos(x.e, w.word) > 0 or strpos(x.c, w.word) > 0) as hits
          from words w) s
     where s.hits > 0 or not exists (select 1 from words)
     order by s.score desc, x.closed_at desc limit 30
  )
  select coalesce(jsonb_agg(jsonb_build_object('id', f.id, 'project_id', f.project_id, 'title', f.title, 'environment', f.environment, 'severity', f.severity, 'error', left(f.error, 600),
           'cause', f.cause, 'fix', f.fix, 'closed_at', f.closed_at, 'hits', f.hits) order by f.score desc, f.closed_at desc), '[]')
    from found f;
$$;

-- "O que a equipe vê sobre mim", agora com os incidentes.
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
    'audit', coalesce((select jsonb_agg(jsonb_build_object('id', a.id, 'at', a.at, 'actor_name', a.actor_name, 'event', a.event, 'target', a.target, 'details', a.details) order by a.id desc)
                         from (select * from public.org_audit a where a.org_id = p_org and auth.uid() in (a.actor_id, a.target_id) order by a.id desc limit 200) a), '[]'));
end $$;

create or replace function public.sheepdesk_org_schema() returns jsonb
language sql stable security invoker set search_path = '' as $$
  select '{"version": 5, "min_app": 1}'::jsonb;
$$;

-- Permissões -------------------------------------------------------------------------------------

revoke execute on function
  sheepdesk_org.host_ok(text),
  sheepdesk_org.log_dirs_ok(text[]),
  sheepdesk_org.fold(text),
  sheepdesk_org.purge_incidents(uuid),
  sheepdesk_org.require_incident(uuid, uuid),
  sheepdesk_org.check_owner(uuid, uuid, uuid),
  public.sheepdesk_org_save_task_settings(uuid, uuid, text, text),
  public.sheepdesk_org_save_environment(uuid, uuid, uuid, text, text, text, text),
  public.sheepdesk_org_delete_environment(uuid, uuid),
  public.sheepdesk_org_mark_published(uuid, uuid, text),
  public.sheepdesk_org_save_server(uuid, uuid, uuid, text, text, integer, text, text[], text, text),
  public.sheepdesk_org_delete_server(uuid, uuid),
  public.sheepdesk_org_open_incident(uuid, uuid, text, text, text, uuid, text),
  public.sheepdesk_org_update_incident(uuid, uuid, timestamptz, text, text, text, uuid, text, text, text),
  public.sheepdesk_org_close_incident(uuid, uuid, boolean),
  public.sheepdesk_org_add_incident_note(uuid, uuid, text, text),
  public.sheepdesk_org_delete_incident_note(uuid, uuid),
  public.sheepdesk_org_delete_incident(uuid, uuid),
  public.sheepdesk_org_delivery_state(uuid),
  public.sheepdesk_org_incident(uuid, uuid),
  public.sheepdesk_org_solutions(uuid, text[])
from public, anon, authenticated, service_role;

-- Usada pela busca, que roda com a permissão de quem pergunta. Só compara texto.
grant execute on function sheepdesk_org.fold(text) to authenticated;

grant execute on function
  public.sheepdesk_org_save_task_settings(uuid, uuid, text, text),
  public.sheepdesk_org_save_environment(uuid, uuid, uuid, text, text, text, text),
  public.sheepdesk_org_delete_environment(uuid, uuid),
  public.sheepdesk_org_mark_published(uuid, uuid, text),
  public.sheepdesk_org_save_server(uuid, uuid, uuid, text, text, integer, text, text[], text, text),
  public.sheepdesk_org_delete_server(uuid, uuid),
  public.sheepdesk_org_open_incident(uuid, uuid, text, text, text, uuid, text),
  public.sheepdesk_org_update_incident(uuid, uuid, timestamptz, text, text, text, uuid, text, text, text),
  public.sheepdesk_org_close_incident(uuid, uuid, boolean),
  public.sheepdesk_org_add_incident_note(uuid, uuid, text, text),
  public.sheepdesk_org_delete_incident_note(uuid, uuid),
  public.sheepdesk_org_delete_incident(uuid, uuid),
  public.sheepdesk_org_delivery_state(uuid),
  public.sheepdesk_org_incident(uuid, uuid),
  public.sheepdesk_org_solutions(uuid, text[])
to authenticated;
