-- SheepDesk, banco da ORGANIZAÇÃO: membros, papéis, times, projetos e convites.
-- É outro projeto Supabase, separado do acesso remoto pessoal (supabase/migrations).
--
-- Como a segurança funciona:
-- 1. As tabelas são só de leitura para quem está logado, e o RLS decide linha a linha. Gravar só
--    pelas funções `public.sheepdesk_org_*`, que conferem o papel aqui, a cada chamada.
-- 2. O papel é lido da tabela na hora, nunca do token: quem foi removido perde o acesso no mesmo
--    instante, mesmo com o token no prazo.
-- 3. Ter conta no projeto não dá nada. Só vira membro quem entrega um código de convite válido,
--    então um cadastro indevido (gancho desligado) não vê nem faz nada.
-- 4. O que é interno fica no esquema `sheepdesk_org`, que a API não publica.
--
-- Erros: `sheepdesk_org:<código>`. O código é estável e o app traduz; um teste confere que todos
-- têm tradução. Migração nova só acrescenta: apps mais antigos continuam usando o que já existe.

create schema sheepdesk_org;
revoke all on schema sheepdesk_org from public;

-- Tabelas ------------------------------------------------------------------------------------

create table public.organizations (
  id uuid primary key default gen_random_uuid(),
  name text not null check (name = btrim(name) and char_length(name) between 1 and 80),
  -- Só entra quem tem a verificação em duas etapas ativa e passou por ela.
  require_mfa boolean not null default false,
  created_at timestamptz not null default now()
);
-- Sem ser único: dizer "já existe" contaria a uma organização o nome de outra.
create index organizations_name on public.organizations (lower(name));

create table public.org_members (
  org_id uuid not null references public.organizations (id) on delete cascade,
  user_id uuid not null references auth.users (id) on delete cascade,
  name text not null check (name = btrim(name) and char_length(name) between 1 and 80),
  -- O e-mail do convite. Trocar o e-mail da conta depois não muda o que a equipe vê.
  email text not null,
  -- admin: tudo. lead: times e projetos de toda a organização. dev: lê o que é dele.
  role text not null check (role in ('admin', 'lead', 'dev')),
  joined_at timestamptz not null default now(),
  primary key (org_id, user_id)
);
create index org_members_user on public.org_members (user_id);

create table public.org_teams (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null references public.organizations (id) on delete cascade,
  name text not null check (name = btrim(name) and char_length(name) between 1 and 80),
  created_at timestamptz not null default now(),
  unique (org_id, id)
);
create unique index org_teams_name on public.org_teams (org_id, lower(name));

-- As chaves compostas impedem ligar uma pessoa ou um projeto a um time de outra organização.
create table public.org_team_members (
  org_id uuid not null,
  team_id uuid not null,
  user_id uuid not null,
  role text not null default 'dev' check (role in ('lead', 'dev')),
  added_at timestamptz not null default now(),
  primary key (team_id, user_id),
  foreign key (org_id, team_id) references public.org_teams (org_id, id) on delete cascade,
  foreign key (org_id, user_id) references public.org_members (org_id, user_id) on delete cascade
);
create index org_team_members_user on public.org_team_members (user_id);
create index org_team_members_member on public.org_team_members (org_id, user_id);

create table public.org_projects (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null references public.organizations (id) on delete cascade,
  name text not null check (name = btrim(name) and char_length(name) between 1 and 80),
  -- O repositório, igual para SSH e HTTPS: "gitlab.empresa.com/grupo/sub/projeto". Quem normaliza é o app.
  repo_key text not null check (char_length(repo_key) <= 400 and repo_key ~ '^[a-z0-9]([a-z0-9.-]*[a-z0-9])?(/[a-z0-9._~+-]+)+$' and repo_key !~ '/\.{1,2}(/|$)'),
  -- De onde clonar, sem usuário nem senha (menos o usuário do SSH).
  clone_url text not null check (char_length(clone_url) <= 500 and clone_url ~ '^((https?://|ssh://([A-Za-z0-9._][A-Za-z0-9._-]*@)?)[A-Za-z0-9][A-Za-z0-9.-]*(:[0-9]{1,5})?/|[A-Za-z0-9._][A-Za-z0-9._-]*@[A-Za-z0-9][A-Za-z0-9.-]*:)[A-Za-z0-9._~+/-]+$'),
  -- Visível a toda a organização. Falso: só aos times ligados (e a administradores e leads gerais).
  everyone boolean not null default false,
  created_at timestamptz not null default now(),
  unique (org_id, id),
  unique (org_id, repo_key)
);

create table public.org_project_teams (
  org_id uuid not null,
  project_id uuid not null,
  team_id uuid not null,
  primary key (project_id, team_id),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade,
  foreign key (org_id, team_id) references public.org_teams (org_id, id) on delete cascade
);
create index org_project_teams_team on public.org_project_teams (org_id, team_id);

-- Só os convites em aberto: usar ou cancelar apaga a linha (o registro de auditoria fica).
create table public.org_invites (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null references public.organizations (id) on delete cascade,
  email text not null check (email = lower(btrim(email)) and char_length(email) between 3 and 254 and email ~ '^[^@\s]+@[^@\s]+$'),
  role text not null check (role in ('admin', 'lead', 'dev')),
  team_id uuid,
  team_role text not null default 'dev' check (team_role in ('lead', 'dev')),
  -- SHA-256 do código. O código em si só aparece uma vez, para quem convidou; a API não lê esta coluna.
  code_hash bytea not null unique check (octet_length(code_hash) = 32),
  -- Vazio: criado pelo SQL Editor (primeiro administrador).
  created_by uuid,
  created_at timestamptz not null default now(),
  expires_at timestamptz not null,
  unique (org_id, email),
  foreign key (org_id, team_id) references public.org_teams (org_id, id) on delete set null (team_id)
);

create table public.org_audit (
  id bigint generated always as identity primary key,
  org_id uuid not null references public.organizations (id) on delete cascade,
  at timestamptz not null default now(),
  -- Sem chave estrangeira e com o nome da época: o registro sobrevive à saída da pessoa.
  actor_id uuid,
  actor_name text not null default '',
  event text not null,
  target_id uuid,
  target text not null default '',
  details jsonb not null default '{}'
);
create index org_audit_recent on public.org_audit (org_id, id desc);

-- O Supabase dá tudo a `anon` e `authenticated` por padrão em tabela nova: tira, e devolve só a leitura.
revoke all on public.organizations, public.org_members, public.org_teams, public.org_team_members,
  public.org_projects, public.org_project_teams, public.org_invites, public.org_audit from public, anon, authenticated;
grant select on public.organizations, public.org_members, public.org_teams, public.org_team_members,
  public.org_projects, public.org_project_teams, public.org_audit to authenticated;
grant select (id, org_id, email, role, team_id, team_role, created_by, created_at, expires_at) on public.org_invites to authenticated;

alter table public.organizations enable row level security;
alter table public.org_members enable row level security;
alter table public.org_teams enable row level security;
alter table public.org_team_members enable row level security;
alter table public.org_projects enable row level security;
alter table public.org_project_teams enable row level security;
alter table public.org_invites enable row level security;
alter table public.org_audit enable row level security;

-- Quem está chamando ---------------------------------------------------------------------------

-- 'none': sem login. 'needs_code': a conta tem segunda etapa e esta sessão não passou por ela.
-- 'strong': passou. 'weak': conta sem segunda etapa.
-- `row_security = off`: se o RLS um dia esconder os fatores deste dono, dá erro (fecha) em vez de
-- parecer que não há fator (abriria).
create function sheepdesk_org.session_state() returns text
language plpgsql stable security definer set search_path = '' set row_security = off as $$
declare
  v_two_steps boolean := coalesce(auth.jwt() ->> 'aal', '') = 'aal2';
begin
  if auth.uid() is null then
    return 'none';
  end if;
  if exists (select 1 from auth.mfa_factors f where f.user_id = auth.uid() and f.status = 'verified') then
    return case when v_two_steps then 'strong' else 'needs_code' end;
  end if;
  return 'weak';
end $$;

-- As organizações em que quem chama tem um dos papéis, com a segunda etapa cumprida.
create function sheepdesk_org.orgs(p_roles text[]) returns setof uuid
language sql stable security definer set search_path = '' as $$
  select m.org_id
    from public.org_members m
    join public.organizations o on o.id = m.org_id
   where m.user_id = auth.uid()
     and m.role = any (p_roles)
     and case sheepdesk_org.session_state() when 'strong' then true when 'weak' then not o.require_mfa else false end;
$$;

-- Os times de quem chama.
create function sheepdesk_org.teams() returns setof uuid
language sql stable security definer set search_path = '' as $$
  select t.team_id from public.org_team_members t
   where t.user_id = auth.uid() and t.org_id in (select sheepdesk_org.orgs('{admin,lead,dev}'));
$$;

create policy organizations_read on public.organizations for select to authenticated
  using (id in (select sheepdesk_org.orgs('{admin,lead,dev}')));
create policy org_members_read on public.org_members for select to authenticated
  using (org_id in (select sheepdesk_org.orgs('{admin,lead,dev}')));
create policy org_teams_read on public.org_teams for select to authenticated
  using (org_id in (select sheepdesk_org.orgs('{admin,lead}')) or id in (select sheepdesk_org.teams()));
create policy org_team_members_read on public.org_team_members for select to authenticated
  using (org_id in (select sheepdesk_org.orgs('{admin,lead}')) or team_id in (select sheepdesk_org.teams()));
create policy org_project_teams_read on public.org_project_teams for select to authenticated
  using (org_id in (select sheepdesk_org.orgs('{admin,lead}')) or team_id in (select sheepdesk_org.teams()));
create policy org_projects_read on public.org_projects for select to authenticated
  using (
    org_id in (select sheepdesk_org.orgs('{admin,lead}'))
    or (everyone and org_id in (select sheepdesk_org.orgs('{dev}')))
    or id in (select p.project_id from public.org_project_teams p where p.team_id in (select sheepdesk_org.teams()))
  );
create policy org_invites_read on public.org_invites for select to authenticated
  using (org_id in (select sheepdesk_org.orgs('{admin}')));
create policy org_audit_read on public.org_audit for select to authenticated
  using (org_id in (select sheepdesk_org.orgs('{admin}')));

-- Peças internas -------------------------------------------------------------------------------

-- Exige um dos papéis e tranca a organização até o fim da transação: duas mudanças ao mesmo tempo
-- (dois administradores se rebaixando, por exemplo) acontecem uma depois da outra.
create function sheepdesk_org.require_role(p_org uuid, p_roles text[], p_without_mfa boolean default false) returns text
language plpgsql security definer set search_path = '' as $$
declare
  v_state text := sheepdesk_org.session_state();
  v_role text;
  v_mfa boolean;
begin
  if v_state = 'none' then
    raise exception 'sheepdesk_org:signed_out';
  end if;
  if v_state = 'needs_code' then
    raise exception 'sheepdesk_org:needs_code';
  end if;
  -- Quem não é membro não chega a trancar nada.
  if not exists (select 1 from public.org_members m where m.org_id = p_org and m.user_id = auth.uid()) then
    raise exception 'sheepdesk_org:not_member';
  end if;
  select o.require_mfa into v_mfa from public.organizations o where o.id = p_org for update;
  -- De novo, com a tranca: a pessoa pode ter sido removida enquanto esperava.
  select m.role into v_role from public.org_members m where m.org_id = p_org and m.user_id = auth.uid();
  if v_role is null then
    raise exception 'sheepdesk_org:not_member';
  end if;
  if v_mfa and v_state <> 'strong' and not p_without_mfa then
    raise exception 'sheepdesk_org:mfa_required';
  end if;
  if not v_role = any (p_roles) then
    raise exception 'sheepdesk_org:forbidden';
  end if;
  return v_role;
end $$;

create function sheepdesk_org.log(p_org uuid, p_event text, p_target_id uuid, p_target text, p_details jsonb default '{}') returns void
language sql security definer set search_path = '' as $$
  insert into public.org_audit (org_id, actor_id, actor_name, event, target_id, target, details)
  values (p_org, auth.uid(),
    coalesce((select m.name from public.org_members m where m.org_id = p_org and m.user_id = auth.uid()), ''),
    p_event, p_target_id, coalesce(p_target, ''), coalesce(p_details, '{}'));
$$;

create function sheepdesk_org.clean_name(p_name text) returns text
language plpgsql immutable set search_path = '' as $$
declare
  v_name text := btrim(regexp_replace(coalesce(p_name, ''), '[[:cntrl:][:space:]]+', ' ', 'g'));
begin
  if char_length(v_name) not between 1 and 80 then
    raise exception 'sheepdesk_org:bad_name';
  end if;
  return v_name;
end $$;

-- O código vale igual com ou sem hífens, espaços e minúsculas. Fora do formato, não há hash.
create function sheepdesk_org.code_hash(p_code text) returns bytea
language sql immutable set search_path = '' as $$
  select case when c ~ '^[0-9A-F]{32}$' then sha256(convert_to(c, 'UTF8')) end
    from (select upper(regexp_replace(left(coalesce(p_code, ''), 200), '[-[:space:]]', '', 'g')) as c) t;
$$;

-- A organização nunca fica sem administrador. Chame com a organização trancada.
create function sheepdesk_org.keep_an_admin(p_org uuid, p_user uuid) returns void
language plpgsql security definer set search_path = '' as $$
begin
  if exists (select 1 from public.org_members m where m.org_id = p_org and m.user_id = p_user and m.role = 'admin')
     and not exists (select 1 from public.org_members m where m.org_id = p_org and m.user_id <> p_user and m.role = 'admin') then
    raise exception 'sheepdesk_org:last_admin';
  end if;
end $$;

-- Convites que a pessoa criou caem com ela: senão, um administrador removido voltaria por um deles.
create function sheepdesk_org.drop_member(p_org uuid, p_user uuid) returns void
language plpgsql security definer set search_path = '' as $$
begin
  perform sheepdesk_org.keep_an_admin(p_org, p_user);
  delete from public.org_invites i where i.org_id = p_org and i.created_by = p_user;
  delete from public.org_members m where m.org_id = p_org and m.user_id = p_user;
end $$;

-- Convite e entrada ------------------------------------------------------------------------------

-- Primeiro administrador (ou recuperação, se não sobrou nenhum). Só roda no SQL Editor do Supabase,
-- por quem é dono do projeto: a API não publica este esquema e ninguém mais tem permissão. Recebe o
-- hash do código, então nem o histórico do editor guarda algo que sirva para entrar.
create function sheepdesk_org.bootstrap(p_org_name text, p_email text, p_code_hash text) returns text
language plpgsql security invoker set search_path = '' as $$
declare
  v_name text := sheepdesk_org.clean_name(p_org_name);
  v_email text := lower(btrim(p_email));
  v_org uuid;
begin
  if (select count(*) from public.organizations o where lower(o.name) = lower(v_name)) > 1 then
    raise exception 'sheepdesk_org:name_taken';
  end if;
  select o.id into v_org from public.organizations o where lower(o.name) = lower(v_name);
  if v_org is null then
    insert into public.organizations (name) values (v_name) returning id into v_org;
    perform sheepdesk_org.log(v_org, 'org.created', null, v_name);
  end if;
  insert into public.org_invites (org_id, email, role, code_hash, expires_at)
  values (v_org, v_email, 'admin', decode(p_code_hash, 'hex'), now() + interval '1 day')
  on conflict (org_id, email) do update
    set role = 'admin', team_id = null, code_hash = excluded.code_hash, created_by = null, created_at = now(), expires_at = excluded.expires_at;
  perform sheepdesk_org.log(v_org, 'invite.bootstrap', null, v_email);
  return 'ok';
end $$;

-- Gancho "Before User Created" do Supabase Auth: só cria conta quem traz um convite válido para
-- aquele e-mail. Não gasta o convite (o cadastro ainda pode falhar): quem gasta é a entrada.
-- A resposta é a mesma para e-mail sem convite e código errado, para não revelar quem foi convidado.
create function public.sheepdesk_org_before_user_created(event jsonb) returns jsonb
language plpgsql security definer set search_path = '' as $$
declare
  v_expires timestamptz;
  v_error text;
begin
  select i.expires_at into v_expires from public.org_invites i
   where i.code_hash = sheepdesk_org.code_hash(event #>> '{user,user_metadata,sheepdesk_invite}')
     and i.email = lower(event #>> '{user,email}');
  if not found then
    v_error := 'sheepdesk_org:invite_invalid';
  elsif v_expires <= now() then
    v_error := 'sheepdesk_org:invite_expired';
  else
    return '{}'::jsonb;
  end if;
  return jsonb_build_object('error', jsonb_build_object('http_code', 403, 'message', v_error));
end $$;

-- Troca o código pela entrada na organização. É o único caminho para virar membro.
create function public.sheepdesk_org_accept_invite(p_code text, p_name text) returns uuid
language plpgsql security definer set search_path = '' as $$
declare
  v_state text := sheepdesk_org.session_state();
  v_name text;
  v_email text;
  v_invite public.org_invites;
begin
  if v_state = 'none' then
    raise exception 'sheepdesk_org:signed_out';
  end if;
  if v_state = 'needs_code' then
    raise exception 'sheepdesk_org:needs_code';
  end if;
  v_name := sheepdesk_org.clean_name(p_name);
  -- O e-mail da conta, e não o do token, que pode ser antigo.
  select lower(u.email) into v_email from auth.users u where u.id = auth.uid();
  select * into v_invite from public.org_invites i
   where i.code_hash = sheepdesk_org.code_hash(p_code) and i.email = v_email
     for update;
  if not found then
    raise exception 'sheepdesk_org:invite_invalid';
  end if;
  if v_invite.expires_at <= now() then
    raise exception 'sheepdesk_org:invite_expired';
  end if;
  insert into public.org_members (org_id, user_id, name, email, role)
  values (v_invite.org_id, auth.uid(), v_name, v_email, v_invite.role)
  on conflict do nothing;
  if not found then
    raise exception 'sheepdesk_org:already_member';
  end if;
  if v_invite.team_id is not null then
    insert into public.org_team_members (org_id, team_id, user_id, role)
    values (v_invite.org_id, v_invite.team_id, auth.uid(), v_invite.team_role);
  end if;
  delete from public.org_invites i where i.id = v_invite.id;
  perform sheepdesk_org.log(v_invite.org_id, 'member.joined', auth.uid(), v_name, jsonb_build_object('role', v_invite.role));
  -- O Auth guarda o que veio no cadastro, código inclusive. Já não serve, mas não precisa ficar.
  begin
    update auth.users u set raw_user_meta_data = u.raw_user_meta_data - 'sheepdesk_invite'
     where u.id = auth.uid() and u.raw_user_meta_data ? 'sheepdesk_invite';
    update auth.identities i set identity_data = i.identity_data - 'sheepdesk_invite'
     where i.user_id = auth.uid() and i.identity_data ? 'sheepdesk_invite';
  exception when insufficient_privilege then
    null;
  end;
  return v_invite.org_id;
end $$;

create function public.sheepdesk_org_invite(p_org uuid, p_email text, p_role text, p_team uuid, p_team_role text, p_days integer) returns jsonb
language plpgsql security definer set search_path = '' as $$
declare
  v_email text := lower(btrim(coalesce(p_email, '')));
  v_code text;
  v_expires timestamptz;
  v_id uuid;
begin
  perform sheepdesk_org.require_role(p_org, '{admin}');
  if char_length(v_email) not between 3 and 254 or v_email !~ '^[^@\s]+@[^@\s]+$' then
    raise exception 'sheepdesk_org:bad_email';
  end if;
  if p_role is null or p_role not in ('admin', 'lead', 'dev') or coalesce(p_team_role, 'dev') not in ('lead', 'dev') then
    raise exception 'sheepdesk_org:bad_role';
  end if;
  if p_days is null or p_days not between 1 and 30 then
    raise exception 'sheepdesk_org:bad_days';
  end if;
  if p_team is not null and not exists (select 1 from public.org_teams t where t.id = p_team and t.org_id = p_org) then
    raise exception 'sheepdesk_org:not_found';
  end if;
  if exists (select 1 from public.org_members m where m.org_id = p_org and m.email = v_email) then
    raise exception 'sheepdesk_org:already_member';
  end if;
  -- 128 bits do gerador seguro do Postgres (gen_random_uuid usa pg_strong_random).
  v_code := upper(left(encode(sha256(uuid_send(gen_random_uuid()) || uuid_send(gen_random_uuid())), 'hex'), 32));
  v_expires := now() + make_interval(days => p_days);
  -- Convidar de novo troca o código: o anterior deixa de valer.
  insert into public.org_invites (org_id, email, role, team_id, team_role, code_hash, created_by, expires_at)
  values (p_org, v_email, p_role, p_team, coalesce(p_team_role, 'dev'), sheepdesk_org.code_hash(v_code), auth.uid(), v_expires)
  on conflict (org_id, email) do update
    set role = excluded.role, team_id = excluded.team_id, team_role = excluded.team_role, code_hash = excluded.code_hash,
        created_by = excluded.created_by, created_at = now(), expires_at = excluded.expires_at
  returning id into v_id;
  perform sheepdesk_org.log(p_org, 'invite.created', null, v_email, jsonb_build_object('role', p_role, 'days', p_days));
  return jsonb_build_object('id', v_id, 'email', v_email, 'code', v_code, 'expires_at', v_expires);
end $$;

create function public.sheepdesk_org_revoke_invite(p_org uuid, p_invite uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_email text;
begin
  perform sheepdesk_org.require_role(p_org, '{admin}');
  delete from public.org_invites i where i.id = p_invite and i.org_id = p_org returning i.email into v_email;
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  perform sheepdesk_org.log(p_org, 'invite.revoked', null, v_email);
end $$;

-- Organização e membros --------------------------------------------------------------------------

create function public.sheepdesk_org_update(p_org uuid, p_name text, p_require_mfa boolean) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_name text := sheepdesk_org.clean_name(p_name);
  v_old public.organizations;
begin
  perform sheepdesk_org.require_role(p_org, '{admin}');
  select * into v_old from public.organizations o where o.id = p_org;
  -- Exigir de todos sem ter a própria trancaria quem está exigindo.
  if p_require_mfa and not v_old.require_mfa and sheepdesk_org.session_state() <> 'strong' then
    raise exception 'sheepdesk_org:mfa_yourself_first';
  end if;
  update public.organizations o set name = v_name, require_mfa = coalesce(p_require_mfa, o.require_mfa) where o.id = p_org;
  if v_name <> v_old.name then
    perform sheepdesk_org.log(p_org, 'org.renamed', null, v_name, jsonb_build_object('from', v_old.name));
  end if;
  if p_require_mfa is not null and p_require_mfa <> v_old.require_mfa then
    perform sheepdesk_org.log(p_org, case when p_require_mfa then 'org.mfa_on' else 'org.mfa_off' end, null, '');
  end if;
end $$;

create function public.sheepdesk_org_update_me(p_org uuid, p_name text) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_name text := sheepdesk_org.clean_name(p_name);
  v_old text;
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  select m.name into v_old from public.org_members m where m.org_id = p_org and m.user_id = auth.uid();
  if v_old <> v_name then
    update public.org_members m set name = v_name where m.org_id = p_org and m.user_id = auth.uid();
    perform sheepdesk_org.log(p_org, 'member.renamed', auth.uid(), v_name, jsonb_build_object('from', v_old));
  end if;
end $$;

create function public.sheepdesk_org_set_role(p_org uuid, p_user uuid, p_role text) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_member public.org_members;
begin
  perform sheepdesk_org.require_role(p_org, '{admin}');
  if p_role is null or p_role not in ('admin', 'lead', 'dev') then
    raise exception 'sheepdesk_org:bad_role';
  end if;
  select * into v_member from public.org_members m where m.org_id = p_org and m.user_id = p_user;
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  if v_member.role = p_role then
    return;
  end if;
  if v_member.role = 'admin' then
    perform sheepdesk_org.keep_an_admin(p_org, p_user);
    delete from public.org_invites i where i.org_id = p_org and i.created_by = p_user;
  end if;
  update public.org_members m set role = p_role where m.org_id = p_org and m.user_id = p_user;
  perform sheepdesk_org.log(p_org, 'member.role', p_user, v_member.name, jsonb_build_object('from', v_member.role, 'role', p_role));
end $$;

create function public.sheepdesk_org_remove_member(p_org uuid, p_user uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_name text;
begin
  perform sheepdesk_org.require_role(p_org, '{admin}');
  select m.name into v_name from public.org_members m where m.org_id = p_org and m.user_id = p_user;
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  -- Antes de apagar: se a pessoa removida é quem chama, o registro ainda sabe o nome.
  perform sheepdesk_org.log(p_org, 'member.removed', p_user, v_name);
  perform sheepdesk_org.drop_member(p_org, p_user);
end $$;

-- Sair vale mesmo sem a segunda etapa que a organização exige: ninguém fica preso.
create function public.sheepdesk_org_leave(p_org uuid) returns void
language plpgsql security definer set search_path = '' as $$
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}', true);
  perform sheepdesk_org.log(p_org, 'member.left', auth.uid(), (select m.name from public.org_members m where m.org_id = p_org and m.user_id = auth.uid()));
  perform sheepdesk_org.drop_member(p_org, auth.uid());
end $$;

-- Times ------------------------------------------------------------------------------------------

create function public.sheepdesk_org_save_team(p_org uuid, p_team uuid, p_name text) returns uuid
language plpgsql security definer set search_path = '' as $$
declare
  v_name text := sheepdesk_org.clean_name(p_name);
  v_old text;
  v_id uuid := p_team;
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead}');
  if exists (select 1 from public.org_teams t where t.org_id = p_org and lower(t.name) = lower(v_name) and t.id is distinct from p_team) then
    raise exception 'sheepdesk_org:name_taken';
  end if;
  if p_team is null then
    insert into public.org_teams (org_id, name) values (p_org, v_name) returning id into v_id;
    perform sheepdesk_org.log(p_org, 'team.created', v_id, v_name);
    return v_id;
  end if;
  select t.name into v_old from public.org_teams t where t.id = p_team and t.org_id = p_org;
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  if v_old <> v_name then
    update public.org_teams t set name = v_name where t.id = p_team;
    perform sheepdesk_org.log(p_org, 'team.renamed', p_team, v_name, jsonb_build_object('from', v_old));
  end if;
  return v_id;
end $$;

-- Os projetos que eram só deste time ficam visíveis apenas a administradores e leads gerais.
create function public.sheepdesk_org_delete_team(p_org uuid, p_team uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_name text;
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead}');
  delete from public.org_teams t where t.id = p_team and t.org_id = p_org returning t.name into v_name;
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  perform sheepdesk_org.log(p_org, 'team.deleted', p_team, v_name);
end $$;

-- `p_role` vazio tira a pessoa do time. O lead de um time põe e tira desenvolvedores do próprio
-- time; escolher quem lidera é de administradores e leads gerais.
create function public.sheepdesk_org_set_team_member(p_org uuid, p_team uuid, p_user uuid, p_role text) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_team text;
  v_member text;
  v_old text;
begin
  if p_role is not null and p_role not in ('lead', 'dev') then
    raise exception 'sheepdesk_org:bad_role';
  end if;
  select t.role into v_old from public.org_team_members t where t.team_id = p_team and t.org_id = p_org and t.user_id = p_user;
  if v_mine = 'dev' and not (
    exists (select 1 from public.org_team_members t where t.team_id = p_team and t.org_id = p_org and t.user_id = auth.uid() and t.role = 'lead')
    and coalesce(v_old, 'dev') = 'dev' and coalesce(p_role, 'dev') = 'dev') then
    raise exception 'sheepdesk_org:forbidden';
  end if;
  select t.name into v_team from public.org_teams t where t.id = p_team and t.org_id = p_org;
  select m.name into v_member from public.org_members m where m.org_id = p_org and m.user_id = p_user;
  if v_team is null or v_member is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  if v_old is not distinct from p_role then
    return;
  end if;
  if p_role is null then
    delete from public.org_team_members t where t.team_id = p_team and t.user_id = p_user;
    perform sheepdesk_org.log(p_org, 'team.member_removed', p_user, v_member, jsonb_build_object('team', v_team));
  else
    insert into public.org_team_members (org_id, team_id, user_id, role) values (p_org, p_team, p_user, p_role)
    on conflict (team_id, user_id) do update set role = excluded.role;
    perform sheepdesk_org.log(p_org, case when v_old is null then 'team.member_added' else 'team.member_role' end, p_user, v_member,
      jsonb_build_object('team', v_team, 'role', p_role));
  end if;
end $$;

-- Projetos ---------------------------------------------------------------------------------------

-- Pode mexer neste projeto? Administrador e lead geral, sempre. Lead de time, só se o projeto for
-- inteiramente de times que ele lidera.
create function sheepdesk_org.can_edit_project(p_org uuid, p_role text, p_everyone boolean, p_teams uuid[]) returns boolean
language sql stable security definer set search_path = '' as $$
  select p_role in ('admin', 'lead')
      or (not p_everyone and cardinality(p_teams) > 0 and not exists (
        select 1 from unnest(p_teams) t (id)
         where not exists (select 1 from public.org_team_members m
                            where m.team_id = t.id and m.org_id = p_org and m.user_id = auth.uid() and m.role = 'lead')));
$$;

create function public.sheepdesk_org_save_project(p_org uuid, p_project uuid, p_name text, p_repo_key text, p_clone_url text, p_everyone boolean, p_teams uuid[]) returns uuid
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_name text := sheepdesk_org.clean_name(p_name);
  v_everyone boolean := coalesce(p_everyone, false);
  v_teams uuid[] := (select coalesce(array_agg(distinct t), '{}') from unnest(p_teams) t where t is not null);
  v_old public.org_projects;
  v_id uuid := p_project;
begin
  if not sheepdesk_org.can_edit_project(p_org, v_mine, v_everyone, v_teams) then
    raise exception 'sheepdesk_org:forbidden';
  end if;
  if exists (select 1 from unnest(v_teams) x (id) where not exists (select 1 from public.org_teams t where t.id = x.id and t.org_id = p_org)) then
    raise exception 'sheepdesk_org:not_found';
  end if;
  if p_project is not null then
    select * into v_old from public.org_projects p where p.id = p_project and p.org_id = p_org;
    -- Para o lead de time, projeto que ele não pode mexer é igual a projeto que não existe.
    if not found or not sheepdesk_org.can_edit_project(p_org, v_mine, v_old.everyone,
         (select coalesce(array_agg(t.team_id), '{}') from public.org_project_teams t where t.project_id = p_project)) then
      raise exception 'sheepdesk_org:not_found';
    end if;
  end if;
  if exists (select 1 from public.org_projects p where p.org_id = p_org and p.repo_key = p_repo_key and p.id is distinct from p_project) then
    raise exception 'sheepdesk_org:project_exists';
  end if;
  begin
    if p_project is null then
      insert into public.org_projects (org_id, name, repo_key, clone_url, everyone)
      values (p_org, v_name, p_repo_key, p_clone_url, v_everyone) returning id into v_id;
    else
      update public.org_projects p set name = v_name, repo_key = p_repo_key, clone_url = p_clone_url, everyone = v_everyone where p.id = p_project;
    end if;
  exception when check_violation or not_null_violation then
    raise exception 'sheepdesk_org:bad_repo';
  end;
  delete from public.org_project_teams t where t.project_id = v_id and t.team_id <> all (v_teams);
  insert into public.org_project_teams (org_id, project_id, team_id) select p_org, v_id, t from unnest(v_teams) t on conflict do nothing;
  perform sheepdesk_org.log(p_org, case when p_project is null then 'project.created' else 'project.updated' end, v_id, v_name, jsonb_build_object('repo', p_repo_key));
  return v_id;
end $$;

create function public.sheepdesk_org_delete_project(p_org uuid, p_project uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_mine text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_old public.org_projects;
begin
  select * into v_old from public.org_projects p where p.id = p_project and p.org_id = p_org;
  if not found or not sheepdesk_org.can_edit_project(p_org, v_mine, v_old.everyone,
       (select coalesce(array_agg(t.team_id), '{}') from public.org_project_teams t where t.project_id = p_project)) then
    raise exception 'sheepdesk_org:not_found';
  end if;
  delete from public.org_projects p where p.id = p_project;
  perform sheepdesk_org.log(p_org, 'project.deleted', p_project, v_old.name, jsonb_build_object('repo', v_old.repo_key));
end $$;

-- Leituras do app --------------------------------------------------------------------------------

-- Quem eu sou aqui. Responde mesmo sem a segunda etapa que a organização exige, para o app saber o
-- que pedir; aí só saem o nome da organização e o meu papel.
create function public.sheepdesk_org_me() returns jsonb
language sql stable security definer set search_path = '' as $$
  select jsonb_build_object(
    'state', s.state,
    'user_id', auth.uid(),
    'orgs', case when s.state in ('weak', 'strong') then coalesce((
      select jsonb_agg(jsonb_build_object('id', o.id, 'name', o.name, 'role', m.role, 'mfa_required', o.require_mfa and s.state <> 'strong') order by lower(o.name))
        from public.org_members m join public.organizations o on o.id = m.org_id
       where m.user_id = auth.uid()), '[]') else '[]' end)
  from (select sheepdesk_org.session_state() as state) s;
$$;

-- Tudo o que a tela mostra, numa leitura só. `security invoker`: quem decide o que sai é o RLS.
create function public.sheepdesk_org_snapshot(p_org uuid) returns jsonb
language sql stable security invoker set search_path = '' as $$
  select jsonb_build_object(
    'organization', (select jsonb_build_object('id', o.id, 'name', o.name, 'require_mfa', o.require_mfa, 'created_at', o.created_at)
                       from public.organizations o where o.id = p_org),
    'members', coalesce((select jsonb_agg(jsonb_build_object('user_id', m.user_id, 'name', m.name, 'email', m.email, 'role', m.role, 'joined_at', m.joined_at) order by lower(m.name))
                           from public.org_members m where m.org_id = p_org), '[]'),
    'teams', coalesce((select jsonb_agg(jsonb_build_object('id', t.id, 'name', t.name, 'members',
                          coalesce((select jsonb_agg(jsonb_build_object('user_id', x.user_id, 'role', x.role)) from public.org_team_members x where x.team_id = t.id), '[]')) order by lower(t.name))
                         from public.org_teams t where t.org_id = p_org), '[]'),
    'projects', coalesce((select jsonb_agg(jsonb_build_object('id', p.id, 'name', p.name, 'repo_key', p.repo_key, 'clone_url', p.clone_url, 'everyone', p.everyone, 'teams',
                          coalesce((select jsonb_agg(x.team_id) from public.org_project_teams x where x.project_id = p.id), '[]')) order by lower(p.name))
                         from public.org_projects p where p.org_id = p_org), '[]'),
    'invites', coalesce((select jsonb_agg(jsonb_build_object('id', i.id, 'email', i.email, 'role', i.role, 'team_id', i.team_id, 'team_role', i.team_role, 'created_at', i.created_at, 'expires_at', i.expires_at, 'expired', i.expires_at <= now()) order by i.created_at desc)
                         from public.org_invites i where i.org_id = p_org), '[]'),
    'audit', coalesce((select jsonb_agg(jsonb_build_object('id', a.id, 'at', a.at, 'actor_name', a.actor_name, 'event', a.event, 'target', a.target, 'details', a.details) order by a.id desc)
                         from (select * from public.org_audit a where a.org_id = p_org order by a.id desc limit 200) a), '[]'));
$$;

-- "O que a equipe vê sobre mim": as linhas do banco que falam de quem pergunta.
create function public.sheepdesk_org_about_me(p_org uuid) returns jsonb
language plpgsql security definer set search_path = '' as $$
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  return jsonb_build_object(
    'profile', (select jsonb_build_object('name', m.name, 'email', m.email, 'role', m.role, 'joined_at', m.joined_at)
                  from public.org_members m where m.org_id = p_org and m.user_id = auth.uid()),
    'teams', coalesce((select jsonb_agg(jsonb_build_object('name', t.name, 'role', x.role) order by lower(t.name))
                         from public.org_team_members x join public.org_teams t on t.id = x.team_id where x.org_id = p_org and x.user_id = auth.uid()), '[]'),
    'audit', coalesce((select jsonb_agg(jsonb_build_object('id', a.id, 'at', a.at, 'actor_name', a.actor_name, 'event', a.event, 'target', a.target, 'details', a.details) order by a.id desc)
                         from (select * from public.org_audit a where a.org_id = p_org and auth.uid() in (a.actor_id, a.target_id) order by a.id desc limit 200) a), '[]'));
end $$;

-- Só para administradores: quem ainda não ativou a segunda etapa, e quantas contas existem no
-- projeto sem pertencer a nenhuma organização (removidas, ou criadas com o gancho desligado).
create function public.sheepdesk_org_admin_info(p_org uuid) returns jsonb
language plpgsql security definer set search_path = '' set row_security = off as $$
begin
  perform sheepdesk_org.require_role(p_org, '{admin}');
  return jsonb_build_object(
    'without_mfa', coalesce((select jsonb_agg(m.user_id) from public.org_members m where m.org_id = p_org
      and not exists (select 1 from auth.mfa_factors f where f.user_id = m.user_id and f.status = 'verified')), '[]'),
    'strangers', (select count(*) from auth.users u where not exists (select 1 from public.org_members m where m.user_id = u.id)));
end $$;

-- A versão deste banco e a mais antiga que um app pode ter para usá-lo. O app compara com a dele.
-- Sem login: o assistente confere a instalação antes de existir qualquer conta. Não diz mais nada.
create function public.sheepdesk_org_schema() returns jsonb
language sql stable security invoker set search_path = '' as $$
  select '{"version": 1, "min_app": 1}'::jsonb;
$$;

-- Permissões -------------------------------------------------------------------------------------

-- Função nova nasce executável por todos: tira de todos e devolve uma a uma.
revoke execute on all functions in schema sheepdesk_org from public, anon, authenticated, service_role;
grant usage on schema sheepdesk_org to authenticated;
grant execute on function sheepdesk_org.orgs(text[]), sheepdesk_org.teams() to authenticated;

revoke execute on function
  public.sheepdesk_org_before_user_created(jsonb),
  public.sheepdesk_org_accept_invite(text, text),
  public.sheepdesk_org_invite(uuid, text, text, uuid, text, integer),
  public.sheepdesk_org_revoke_invite(uuid, uuid),
  public.sheepdesk_org_update(uuid, text, boolean),
  public.sheepdesk_org_update_me(uuid, text),
  public.sheepdesk_org_set_role(uuid, uuid, text),
  public.sheepdesk_org_remove_member(uuid, uuid),
  public.sheepdesk_org_leave(uuid),
  public.sheepdesk_org_save_team(uuid, uuid, text),
  public.sheepdesk_org_delete_team(uuid, uuid),
  public.sheepdesk_org_set_team_member(uuid, uuid, uuid, text),
  public.sheepdesk_org_save_project(uuid, uuid, text, text, text, boolean, uuid[]),
  public.sheepdesk_org_delete_project(uuid, uuid),
  public.sheepdesk_org_me(),
  public.sheepdesk_org_snapshot(uuid),
  public.sheepdesk_org_about_me(uuid),
  public.sheepdesk_org_admin_info(uuid),
  public.sheepdesk_org_schema()
from public, anon, authenticated, service_role;

grant execute on function
  public.sheepdesk_org_accept_invite(text, text),
  public.sheepdesk_org_invite(uuid, text, text, uuid, text, integer),
  public.sheepdesk_org_revoke_invite(uuid, uuid),
  public.sheepdesk_org_update(uuid, text, boolean),
  public.sheepdesk_org_update_me(uuid, text),
  public.sheepdesk_org_set_role(uuid, uuid, text),
  public.sheepdesk_org_remove_member(uuid, uuid),
  public.sheepdesk_org_leave(uuid),
  public.sheepdesk_org_save_team(uuid, uuid, text),
  public.sheepdesk_org_delete_team(uuid, uuid),
  public.sheepdesk_org_set_team_member(uuid, uuid, uuid, text),
  public.sheepdesk_org_save_project(uuid, uuid, text, text, text, boolean, uuid[]),
  public.sheepdesk_org_delete_project(uuid, uuid),
  public.sheepdesk_org_me(),
  public.sheepdesk_org_snapshot(uuid),
  public.sheepdesk_org_about_me(uuid),
  public.sheepdesk_org_admin_info(uuid)
to authenticated;
grant execute on function public.sheepdesk_org_schema() to anon, authenticated;

-- O gancho é só do serviço de Auth.
grant usage on schema public to supabase_auth_admin;
grant execute on function public.sheepdesk_org_before_user_created(jsonb) to supabase_auth_admin;
