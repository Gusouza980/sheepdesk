-- SheepDesk, banco da ORGANIZAÇÃO, versão 6: configurações da equipe.
--
-- 1. O conteúdo chega encriptado e o banco não tem a chave. Nem o nome dos arquivos aparece: só tamanho,
--    data, quem publicou e quem foi liberado.
-- 2. Cada computador registra duas chaves públicas. A liberação é manual: alguém que pode publicar, e que
--    já abre o conteúdo, encripta a chave da versão para o computador que pediu.
-- 3. As assinaturas são conferidas no app, não aqui: quem controla o banco é justamente de quem elas
--    protegem. Por isso as chaves públicas de quem publicou e de quem liberou ficam copiadas na linha, e
--    continuam lá depois que a pessoa sai.
--
-- Só acrescenta: apps que conhecem as versões 1 a 5 continuam funcionando.

-- Conferências ----------------------------------------------------------------------------------

-- Chave pública P-256 sem compressão. Se o ponto é da curva, quem confere é o app.
create function sheepdesk_org.key_ok(p_key bytea) returns boolean
language sql immutable set search_path = '' as $$
  select p_key is not null and octet_length(p_key) = 65 and get_byte(p_key, 0) = 4;
$$;

-- Base64 vindo do app. Nulo: não é base64.
create function sheepdesk_org.from_base64(p_text text) returns bytea
language plpgsql immutable set search_path = '' as $$
begin
  return decode(p_text, 'base64');
exception when others then
  return null;
end $$;

create function sheepdesk_org.to_base64(p_bytes bytea) returns text
language sql immutable set search_path = '' as $$
  select translate(encode(p_bytes, 'base64'), E'\n', '');
$$;

-- Tabelas ---------------------------------------------------------------------------------------

create table public.org_devices (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null,
  user_id uuid not null,
  name text not null check (name = btrim(name) and char_length(name) between 1 and 80 and name !~ '[\u0001-\u001F\u007F]'),
  receive_key bytea not null check (sheepdesk_org.key_ok(receive_key)),
  sign_key bytea not null check (sheepdesk_org.key_ok(sign_key)),
  created_at timestamptz not null default now(),
  unique (org_id, id),
  unique (org_id, receive_key),
  unique (org_id, sign_key),
  check (receive_key <> sign_key),
  foreign key (org_id, user_id) references public.org_members (org_id, user_id) on delete cascade
);
create index org_devices_member on public.org_devices (org_id, user_id);

-- Quem publica sem editar o projeto: desenvolvedores escolhidos por quem edita.
create table public.org_config_publishers (
  org_id uuid not null,
  project_id uuid not null,
  user_id uuid not null,
  primary key (project_id, user_id),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade,
  foreign key (org_id, user_id) references public.org_members (org_id, user_id) on delete cascade
);
create index org_config_publishers_member on public.org_config_publishers (org_id, user_id);

-- A linha fica mesmo sem o conteúdo: o número nunca volta, e o app percebe se o banco andar para trás.
create table public.org_config_versions (
  org_id uuid not null,
  project_id uuid not null,
  number integer not null check (number > 0),
  hash bytea not null check (octet_length(hash) = 32),
  size integer not null check (size > 0),
  signature bytea not null check (octet_length(signature) = 64),
  -- Sem chave estrangeira: a assinatura precisa continuar conferível depois que a pessoa sai.
  author_id uuid not null,
  author_name text not null,
  author_receive_key bytea not null check (sheepdesk_org.key_ok(author_receive_key)),
  author_sign_key bytea not null check (sheepdesk_org.key_ok(author_sign_key)),
  created_at timestamptz not null default now(),
  -- O conteúdo saiu: passou das cinco últimas ou alguém excluiu.
  removed_at timestamptz,
  primary key (project_id, number),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade
);
create index org_config_versions_org on public.org_config_versions (org_id);

-- À parte, para que só quem foi liberado leia os bytes, mesmo encriptados.
create table public.org_config_contents (
  org_id uuid not null,
  project_id uuid not null,
  number integer not null,
  -- 4 MB de arquivos, mais a lista deles e a etiqueta da encriptação.
  content bytea not null check (octet_length(content) between 29 and 4400000),
  primary key (project_id, number),
  foreign key (project_id, number) references public.org_config_versions (project_id, number) on delete cascade
);
create index org_config_contents_org on public.org_config_contents (org_id);

create table public.org_config_requests (
  org_id uuid not null,
  project_id uuid not null,
  device_id uuid not null,
  created_at timestamptz not null default now(),
  primary key (project_id, device_id),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade,
  foreign key (org_id, device_id) references public.org_devices (org_id, id) on delete cascade
);
create index org_config_requests_device on public.org_config_requests (org_id, device_id);

create table public.org_config_grants (
  org_id uuid not null,
  project_id uuid not null,
  number integer not null,
  device_id uuid not null,
  -- A chave da versão, encriptada para este computador.
  wrapped bytea not null check (octet_length(wrapped) = 113),
  signature bytea not null check (octet_length(signature) = 64),
  granter_id uuid not null,
  granter_name text not null,
  granter_receive_key bytea not null check (sheepdesk_org.key_ok(granter_receive_key)),
  granter_sign_key bytea not null check (sheepdesk_org.key_ok(granter_sign_key)),
  created_at timestamptz not null default now(),
  primary key (project_id, number, device_id),
  foreign key (project_id, number) references public.org_config_versions (project_id, number) on delete cascade,
  foreign key (org_id, device_id) references public.org_devices (org_id, id) on delete cascade
);
create index org_config_grants_device on public.org_config_grants (org_id, device_id);

revoke all on public.org_devices, public.org_config_publishers, public.org_config_versions, public.org_config_contents, public.org_config_requests, public.org_config_grants from public, anon, authenticated;
grant select on public.org_devices, public.org_config_publishers, public.org_config_versions, public.org_config_contents, public.org_config_requests, public.org_config_grants to authenticated;

alter table public.org_devices enable row level security;
alter table public.org_config_publishers enable row level security;
alter table public.org_config_versions enable row level security;
alter table public.org_config_contents enable row level security;
alter table public.org_config_requests enable row level security;
alter table public.org_config_grants enable row level security;

-- Quem vê o quê -----------------------------------------------------------------------------------

-- Os projetos que uma pessoa da organização vê, seja ela quem chama ou não.
create function sheepdesk_org.sees_project(p_org uuid, p_project uuid, p_user uuid) returns boolean
language sql stable security definer set search_path = '' as $$
  select exists (
    select 1 from public.org_projects p join public.org_members m on m.org_id = p.org_id
     where p.id = p_project and p.org_id = p_org and m.user_id = p_user
       and (m.role in ('admin', 'lead') or p.everyone or exists (
         select 1 from public.org_project_teams x join public.org_team_members t on t.team_id = x.team_id
          where x.project_id = p.id and t.org_id = p_org and t.user_id = p_user)));
$$;

-- Os projetos em que quem chama publica e libera: os que edita e os que lhe deram, enquanto os vê.
create function sheepdesk_org.config_projects() returns setof uuid
language sql stable security definer set search_path = '' as $$
  select p.id
    from public.org_projects p
    join public.org_members m on m.org_id = p.org_id and m.user_id = auth.uid()
   where p.org_id in (select sheepdesk_org.orgs('{admin,lead,dev}'))
     and sheepdesk_org.sees_project(p.org_id, p.id, auth.uid())
     and (sheepdesk_org.can_edit_project(p.org_id, m.role, p.everyone,
            (select coalesce(array_agg(t.team_id), '{}') from public.org_project_teams t where t.project_id = p.id))
       or exists (select 1 from public.org_config_publishers c where c.project_id = p.id and c.user_id = auth.uid()));
$$;

-- Os computadores de quem chama.
create function sheepdesk_org.my_devices() returns setof uuid
language sql stable security definer set search_path = '' as $$
  select d.id from public.org_devices d
   where d.user_id = auth.uid() and d.org_id in (select sheepdesk_org.orgs('{admin,lead,dev}'));
$$;

-- Os computadores que pediram ou têm liberação em um projeto que quem chama publica.
create function sheepdesk_org.config_devices() returns setof uuid
language sql stable security definer set search_path = '' as $$
  select r.device_id from public.org_config_requests r where r.project_id in (select sheepdesk_org.config_projects())
  union
  select g.device_id from public.org_config_grants g where g.project_id in (select sheepdesk_org.config_projects());
$$;

create policy org_devices_read on public.org_devices for select to authenticated
  using (id in (select sheepdesk_org.my_devices()) or id in (select sheepdesk_org.config_devices()));
create policy org_config_publishers_read on public.org_config_publishers for select to authenticated
  using (project_id in (select p.id from public.org_projects p));
create policy org_config_versions_read on public.org_config_versions for select to authenticated
  using (project_id in (select p.id from public.org_projects p));
-- Precisa ver o projeto agora: a liberação antiga não vale para quem saiu do time.
create policy org_config_grants_read on public.org_config_grants for select to authenticated
  using (project_id in (select p.id from public.org_projects p)
    and (device_id in (select sheepdesk_org.my_devices()) or project_id in (select sheepdesk_org.config_projects())));
create policy org_config_requests_read on public.org_config_requests for select to authenticated
  using (project_id in (select p.id from public.org_projects p)
    and (device_id in (select sheepdesk_org.my_devices()) or project_id in (select sheepdesk_org.config_projects())));
create policy org_config_contents_read on public.org_config_contents for select to authenticated
  using (project_id in (select p.id from public.org_projects p)
    and exists (select 1 from public.org_config_grants g
                 where g.project_id = org_config_contents.project_id and g.number = org_config_contents.number and g.device_id in (select sheepdesk_org.my_devices())));

-- Peças internas -------------------------------------------------------------------------------

-- O nome do projeto, se quem chama pode publicar e liberar nele.
create function sheepdesk_org.require_config(p_org uuid, p_project uuid) returns text
language plpgsql security definer set search_path = '' as $$
begin
  perform sheepdesk_org.require_project(p_org, p_project);
  if p_project not in (select sheepdesk_org.config_projects()) then
    raise exception 'sheepdesk_org:forbidden';
  end if;
  return (select p.name from public.org_projects p where p.id = p_project);
end $$;

-- Um computador de quem chama.
create function sheepdesk_org.require_device(p_org uuid, p_device uuid) returns public.org_devices
language plpgsql security definer set search_path = '' as $$
declare
  v_device public.org_devices;
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  select * into v_device from public.org_devices d where d.id = p_device and d.org_id = p_org and d.user_id = auth.uid();
  if not found then
    raise exception 'sheepdesk_org:device_unknown';
  end if;
  return v_device;
end $$;

-- Guarda uma liberação feita pelo computador `p_by`.
create function sheepdesk_org.keep_grant(p_org uuid, p_project uuid, p_number integer, p_device uuid, p_by public.org_devices, p_wrapped text, p_signature text) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_user uuid;
begin
  select d.user_id into v_user from public.org_devices d where d.id = p_device and d.org_id = p_org;
  if v_user is null or not sheepdesk_org.sees_project(p_org, p_project, v_user) then
    raise exception 'sheepdesk_org:cannot_release';
  end if;
  begin
    insert into public.org_config_grants (org_id, project_id, number, device_id, wrapped, signature, granter_id, granter_name, granter_receive_key, granter_sign_key)
    values (p_org, p_project, p_number, p_device, sheepdesk_org.from_base64(p_wrapped), sheepdesk_org.from_base64(p_signature), p_by.user_id,
      (select m.name from public.org_members m where m.org_id = p_org and m.user_id = p_by.user_id), p_by.receive_key, p_by.sign_key);
  exception
    when check_violation or not_null_violation then raise exception 'sheepdesk_org:bad_config';
    when unique_violation then raise exception 'sheepdesk_org:already_released';
  end;
end $$;

-- Tira o conteúdo e as liberações. A linha da versão fica.
create function sheepdesk_org.empty_config(p_project uuid, p_number integer) returns void
language sql security definer set search_path = '' as $$
  delete from public.org_config_contents c where c.project_id = p_project and c.number = p_number;
  delete from public.org_config_grants g where g.project_id = p_project and g.number = p_number;
  update public.org_config_versions v set removed_at = now() where v.project_id = p_project and v.number = p_number and v.removed_at is null;
$$;

-- Computadores ------------------------------------------------------------------------------------

-- Registra as chaves públicas deste computador. De novo com as mesmas chaves: devolve o mesmo.
create function public.sheepdesk_org_add_device(p_org uuid, p_name text, p_receive_key text, p_sign_key text) returns uuid
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_name text := sheepdesk_org.clean_name(p_name);
  v_receive bytea := sheepdesk_org.from_base64(p_receive_key);
  v_sign bytea := sheepdesk_org.from_base64(p_sign_key);
  v_id uuid;
begin
  select d.id into v_id from public.org_devices d where d.org_id = p_org and d.user_id = auth.uid() and d.receive_key = v_receive and d.sign_key = v_sign;
  if found then
    return v_id;
  end if;
  if (select count(*) from public.org_devices d where d.org_id = p_org and d.user_id = auth.uid()) >= 10 then
    raise exception 'sheepdesk_org:too_many_devices';
  end if;
  begin
    insert into public.org_devices (org_id, user_id, name, receive_key, sign_key) values (p_org, auth.uid(), v_name, v_receive, v_sign) returning id into v_id;
  exception when check_violation or not_null_violation or unique_violation then
    raise exception 'sheepdesk_org:bad_device';
  end;
  perform sheepdesk_org.log(p_org, 'device.added', auth.uid(), v_name);
  return v_id;
end $$;

-- Tira um computador, com os pedidos e as liberações dele. O próprio, ou qualquer um para quem administra.
create function public.sheepdesk_org_remove_device(p_org uuid, p_device uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_role text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_old public.org_devices;
begin
  delete from public.org_devices d where d.id = p_device and d.org_id = p_org and (d.user_id = auth.uid() or v_role = 'admin') returning * into v_old;
  if v_old.id is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  perform sheepdesk_org.log(p_org, 'device.removed', v_old.user_id, v_old.name);
end $$;

-- Publicar -----------------------------------------------------------------------------------------

-- Deixa (ou não) um desenvolvedor publicar e liberar neste projeto. Só quem edita o projeto decide.
create function public.sheepdesk_org_set_config_publisher(p_org uuid, p_project uuid, p_user uuid, p_allowed boolean) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_project text;
  v_member text;
begin
  if p_project is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  v_project := sheepdesk_org.require_standards(p_org, p_project);
  select m.name into v_member from public.org_members m where m.org_id = p_org and m.user_id = p_user;
  if v_member is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  if coalesce(p_allowed, false) then
    if not sheepdesk_org.sees_project(p_org, p_project, p_user) then
      raise exception 'sheepdesk_org:cannot_release';
    end if;
    insert into public.org_config_publishers (org_id, project_id, user_id) values (p_org, p_project, p_user) on conflict do nothing;
  else
    delete from public.org_config_publishers c where c.project_id = p_project and c.user_id = p_user;
  end if;
  if found then
    perform sheepdesk_org.log(p_org, case when p_allowed then 'config.publisher_added' else 'config.publisher_removed' end, p_user, v_member, jsonb_build_object('project', v_project));
  end if;
end $$;

-- Publica uma versão inteira. `p_number` é a que quem publica preparou: se outra pessoa publicou antes, ela
-- é recusada em vez de se sobrepor. `p_grants`: [{device, wrapped, signature}], com o próprio computador.
create function public.sheepdesk_org_publish_config(p_org uuid, p_project uuid, p_device uuid, p_number integer, p_content text, p_signature text, p_grants jsonb) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_project text := sheepdesk_org.require_config(p_org, p_project);
  v_device public.org_devices := sheepdesk_org.require_device(p_org, p_device);
  v_content bytea := sheepdesk_org.from_base64(p_content);
  v_grant jsonb;
  v_old integer;
begin
  if p_number is distinct from (select coalesce(max(v.number), 0) + 1 from public.org_config_versions v where v.project_id = p_project) then
    raise exception 'sheepdesk_org:config_moved';
  end if;
  if p_grants is null or jsonb_typeof(p_grants) <> 'array' or jsonb_array_length(p_grants) not between 1 and 500
     or exists (select 1 from jsonb_array_elements(p_grants) g
                 where jsonb_typeof(g) <> 'object' or coalesce(g ->> 'device', '') !~ '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$')
     or not exists (select 1 from jsonb_array_elements(p_grants) g where g ->> 'device' = p_device::text) then
    raise exception 'sheepdesk_org:bad_config';
  end if;
  begin
    insert into public.org_config_versions (org_id, project_id, number, hash, size, signature, author_id, author_name, author_receive_key, author_sign_key)
    values (p_org, p_project, p_number, sha256(v_content), octet_length(v_content), sheepdesk_org.from_base64(p_signature), auth.uid(),
      (select m.name from public.org_members m where m.org_id = p_org and m.user_id = auth.uid()), v_device.receive_key, v_device.sign_key);
    insert into public.org_config_contents (org_id, project_id, number, content) values (p_org, p_project, p_number, v_content);
  exception when check_violation or not_null_violation then
    raise exception 'sheepdesk_org:bad_config';
  end;
  for v_grant in select g from jsonb_array_elements(p_grants) g loop
    perform sheepdesk_org.keep_grant(p_org, p_project, p_number, (v_grant ->> 'device')::uuid, v_device, v_grant ->> 'wrapped', v_grant ->> 'signature');
  end loop;
  -- Quem entrou nesta versão não precisa mais pedir.
  delete from public.org_config_requests r where r.project_id = p_project
     and r.device_id in (select g.device_id from public.org_config_grants g where g.project_id = p_project and g.number = p_number);
  for v_old in select v.number from public.org_config_versions v where v.project_id = p_project and v.number <= p_number - 5 and v.removed_at is null loop
    perform sheepdesk_org.empty_config(p_project, v_old);
  end loop;
  perform sheepdesk_org.log(p_org, 'config.published', p_project, v_project, jsonb_build_object('number', p_number, 'released', jsonb_array_length(p_grants)));
end $$;

-- Exclui de vez o conteúdo de uma versão, publicada por engano, por exemplo.
create function public.sheepdesk_org_delete_config(p_org uuid, p_project uuid, p_number integer) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_project text := sheepdesk_org.require_config(p_org, p_project);
begin
  if not exists (select 1 from public.org_config_versions v where v.project_id = p_project and v.number = p_number and v.removed_at is null) then
    raise exception 'sheepdesk_org:not_found';
  end if;
  perform sheepdesk_org.empty_config(p_project, p_number);
  perform sheepdesk_org.log(p_org, 'config.deleted', p_project, v_project, jsonb_build_object('number', p_number));
end $$;

-- Pedir e liberar ---------------------------------------------------------------------------------

create function public.sheepdesk_org_request_config(p_org uuid, p_project uuid, p_device uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_role text := sheepdesk_org.require_project(p_org, p_project);
  v_device public.org_devices := sheepdesk_org.require_device(p_org, p_device);
  v_number integer := (select max(v.number) from public.org_config_versions v where v.project_id = p_project and v.removed_at is null);
begin
  if v_number is null then
    raise exception 'sheepdesk_org:no_config';
  end if;
  if exists (select 1 from public.org_config_grants g where g.project_id = p_project and g.number = v_number and g.device_id = p_device) then
    raise exception 'sheepdesk_org:already_released';
  end if;
  insert into public.org_config_requests (org_id, project_id, device_id) values (p_org, p_project, p_device) on conflict do nothing;
  if found then
    perform sheepdesk_org.log(p_org, 'config.requested', p_project, (select p.name from public.org_projects p where p.id = p_project), jsonb_build_object('device', v_device.name));
  end if;
end $$;

-- Libera a versão atual para um computador que pediu. `p_by` é o computador de quem libera, que precisa abrir
-- a mesma versão.
create function public.sheepdesk_org_release_config(p_org uuid, p_project uuid, p_number integer, p_device uuid, p_by uuid, p_wrapped text, p_signature text) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_project text := sheepdesk_org.require_config(p_org, p_project);
  v_by public.org_devices := sheepdesk_org.require_device(p_org, p_by);
  v_to public.org_devices;
begin
  if p_number is distinct from (select max(v.number) from public.org_config_versions v where v.project_id = p_project and v.removed_at is null) then
    raise exception 'sheepdesk_org:config_moved';
  end if;
  if not exists (select 1 from public.org_config_grants g where g.project_id = p_project and g.number = p_number and g.device_id = p_by) then
    raise exception 'sheepdesk_org:not_released';
  end if;
  -- Só quem pediu: a liberação é uma resposta, não um envio.
  delete from public.org_config_requests r where r.project_id = p_project and r.device_id = p_device;
  if not found then
    raise exception 'sheepdesk_org:not_requested';
  end if;
  perform sheepdesk_org.keep_grant(p_org, p_project, p_number, p_device, v_by, p_wrapped, p_signature);
  select * into v_to from public.org_devices d where d.id = p_device;
  perform sheepdesk_org.log(p_org, 'config.released', v_to.user_id, (select m.name from public.org_members m where m.org_id = p_org and m.user_id = v_to.user_id),
    jsonb_build_object('project', v_project, 'number', p_number, 'device', v_to.name));
end $$;

-- Tira o pedido e todas as liberações de um computador neste projeto. Vale para o próprio e para quem
-- publica. O que já foi baixado continua com a pessoa.
create function public.sheepdesk_org_revoke_config(p_org uuid, p_project uuid, p_device uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_role text := sheepdesk_org.require_project(p_org, p_project);
  v_device public.org_devices;
  v_found integer;
  v_count integer;
begin
  select * into v_device from public.org_devices d where d.id = p_device and d.org_id = p_org
     and (d.user_id = auth.uid() or p_project in (select sheepdesk_org.config_projects()));
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  delete from public.org_config_requests r where r.project_id = p_project and r.device_id = p_device;
  get diagnostics v_found = row_count;
  delete from public.org_config_grants g where g.project_id = p_project and g.device_id = p_device;
  get diagnostics v_count = row_count;
  if v_found + v_count = 0 then
    raise exception 'sheepdesk_org:not_found';
  end if;
  perform sheepdesk_org.log(p_org, 'config.revoked', v_device.user_id, (select m.name from public.org_members m where m.org_id = p_org and m.user_id = v_device.user_id),
    jsonb_build_object('project', (select p.name from public.org_projects p where p.id = p_project), 'device', v_device.name));
end $$;

-- Leitura -----------------------------------------------------------------------------------------

-- O que acompanha o estado da organização, sem conteúdo. O RLS decide o que cada um vê. `eligible`: a
-- pessoa daquele computador ainda vê o projeto, então pode entrar na próxima versão.
create function public.sheepdesk_org_config_state(p_org uuid) returns jsonb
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
                          from public.org_config_grants g where g.org_id = p_org), '[]'));
$$;

-- Uma versão com o conteúdo encriptado e as liberações que quem chama vê. Nulo: não foi liberada para ele.
create function public.sheepdesk_org_config(p_org uuid, p_project uuid, p_number integer) returns jsonb
language sql stable security invoker set search_path = '' as $$
  select jsonb_build_object('number', v.number, 'content', sheepdesk_org.to_base64(c.content), 'signature', sheepdesk_org.to_base64(v.signature),
           'author', jsonb_build_object('user_id', v.author_id, 'name', v.author_name, 'receive_key', sheepdesk_org.to_base64(v.author_receive_key), 'sign_key', sheepdesk_org.to_base64(v.author_sign_key)),
           'grants', (select coalesce(jsonb_agg(jsonb_build_object('device_id', g.device_id, 'wrapped', sheepdesk_org.to_base64(g.wrapped), 'signature', sheepdesk_org.to_base64(g.signature),
                               'by', jsonb_build_object('user_id', g.granter_id, 'name', g.granter_name, 'receive_key', sheepdesk_org.to_base64(g.granter_receive_key), 'sign_key', sheepdesk_org.to_base64(g.granter_sign_key)))), '[]')
                        from public.org_config_grants g where g.project_id = v.project_id and g.number = v.number))
    from public.org_config_versions v join public.org_config_contents c on c.project_id = v.project_id and c.number = v.number
   where v.org_id = p_org and v.project_id = p_project and v.number = p_number;
$$;

-- "O que a equipe vê sobre mim", agora com os computadores e as configurações publicadas.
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
    'audit', coalesce((select jsonb_agg(jsonb_build_object('id', a.id, 'at', a.at, 'actor_name', a.actor_name, 'event', a.event, 'target', a.target, 'details', a.details) order by a.id desc)
                         from (select * from public.org_audit a where a.org_id = p_org and auth.uid() in (a.actor_id, a.target_id) order by a.id desc limit 200) a), '[]'));
end $$;

create or replace function public.sheepdesk_org_schema() returns jsonb
language sql stable security invoker set search_path = '' as $$
  select '{"version": 6, "min_app": 1}'::jsonb;
$$;

-- Permissões -------------------------------------------------------------------------------------

revoke execute on function
  sheepdesk_org.key_ok(bytea),
  sheepdesk_org.from_base64(text),
  sheepdesk_org.to_base64(bytea),
  sheepdesk_org.sees_project(uuid, uuid, uuid),
  sheepdesk_org.config_projects(),
  sheepdesk_org.my_devices(),
  sheepdesk_org.config_devices(),
  sheepdesk_org.require_config(uuid, uuid),
  sheepdesk_org.require_device(uuid, uuid),
  sheepdesk_org.keep_grant(uuid, uuid, integer, uuid, public.org_devices, text, text),
  sheepdesk_org.empty_config(uuid, integer),
  public.sheepdesk_org_add_device(uuid, text, text, text),
  public.sheepdesk_org_remove_device(uuid, uuid),
  public.sheepdesk_org_set_config_publisher(uuid, uuid, uuid, boolean),
  public.sheepdesk_org_publish_config(uuid, uuid, uuid, integer, text, text, jsonb),
  public.sheepdesk_org_delete_config(uuid, uuid, integer),
  public.sheepdesk_org_request_config(uuid, uuid, uuid),
  public.sheepdesk_org_release_config(uuid, uuid, integer, uuid, uuid, text, text),
  public.sheepdesk_org_revoke_config(uuid, uuid, uuid),
  public.sheepdesk_org_config_state(uuid),
  public.sheepdesk_org_config(uuid, uuid, integer)
from public, anon, authenticated, service_role;

-- Usadas pelas políticas e pelas leituras, que rodam com a permissão de quem pergunta. A primeira só
-- transforma bytes em texto; as outras dizem o que está ao alcance de quem chama.
grant execute on function
  sheepdesk_org.to_base64(bytea),
  sheepdesk_org.sees_project(uuid, uuid, uuid),
  sheepdesk_org.config_projects(),
  sheepdesk_org.my_devices(),
  sheepdesk_org.config_devices()
to authenticated;

grant execute on function
  public.sheepdesk_org_add_device(uuid, text, text, text),
  public.sheepdesk_org_remove_device(uuid, uuid),
  public.sheepdesk_org_set_config_publisher(uuid, uuid, uuid, boolean),
  public.sheepdesk_org_publish_config(uuid, uuid, uuid, integer, text, text, jsonb),
  public.sheepdesk_org_delete_config(uuid, uuid, integer),
  public.sheepdesk_org_request_config(uuid, uuid, uuid),
  public.sheepdesk_org_release_config(uuid, uuid, integer, uuid, uuid, text, text),
  public.sheepdesk_org_revoke_config(uuid, uuid, uuid),
  public.sheepdesk_org_config_state(uuid),
  public.sheepdesk_org_config(uuid, uuid, integer)
to authenticated;
