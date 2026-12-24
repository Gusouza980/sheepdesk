-- SheepDesk, banco da ORGANIZAÇÃO, versão 3: biblioteca de skills e kit do repositório.
--
-- Uma skill roda na máquina de quem a instala, então o que alguém publica é tratado como não confiável:
-- 1. O app confere tudo antes de enviar e de novo antes de instalar. Aqui se confere outra vez, porque
--    quem publica pode não usar o app: caminhos, tamanhos, quantidade e o que é executável.
-- 2. A versão nunca muda depois de publicada. O hash é calculado aqui, a aprovação vale para ele, e o
--    app o recalcula com o que baixou.
-- 3. O que espera aprovação só é visto por quem publicou e por quem decide.
--
-- Só acrescenta: apps que conhecem as versões 1 e 2 continuam funcionando.

-- Conferências ----------------------------------------------------------------------------------

-- Caminho que serve em qualquer sistema, sem sair da pasta. É o mesmo cálculo de `pack::safe_path`, no
-- app: um teste compara os dois. Só ASCII: um nome não pode se passar por outro.
create function sheepdesk_org.safe_path(p_path text) returns boolean
language sql immutable set search_path = '' as $$
  select p_path is not null and octet_length(p_path) between 1 and 240
     and p_path ~ '^[A-Za-z0-9._+@(),= /-]+$'
     and p_path !~ '(^|/)(/|$)'
     and p_path !~ '(^|/)[ -]'
     and p_path !~ '[ .](/|$)'
     and p_path !~ '[^/]{101}'
     and cardinality(string_to_array(p_path, '/')) <= 8
     -- Nomes reservados do Windows.
     and p_path !~* '(^|/)(con|prn|aux|nul|com[0-9]|lpt[0-9]) *(\.[^/]*)?(/|$)'
     -- O que o app ignora no disco não pode chegar escondido.
     and p_path !~* '(^|/)(\.git|__pycache__|node_modules|\.ds_store|thumbs\.db|desktop\.ini)(/|$)'
     and p_path !~* '\.py[co]$'
     -- Arquivos que costumam guardar segredo.
     and p_path !~* '(^|/)\.env(\.(?!(example|sample|template|dist)$)[^/]*)?$'
     and p_path !~* '(^|/)(\.netrc|\.npmrc|\.pypirc|\.pgpass|\.git-credentials|\.htpasswd|id_(rsa|dsa|ecdsa|ed25519)[^/]*)$'
     and p_path !~* '\.(env|pem|key|p12|pfx|jks|keystore|kdbx|ppk|p8)$'
     and p_path !~* '(^|/)(\.ssh|\.aws|\.gnupg|\.kube|\.?secrets)/';
$$;

-- Pode executar código? O que não é claramente um documento conta como sim.
create function sheepdesk_org.runs_code(p_path text, p_content bytea) returns boolean
language sql immutable set search_path = '' as $$
  select substring(p_content from 1 for 2) = '\x2321'::bytea
      or p_path ~* '(^|/)(package|composer|hooks|settings|settings\.local|\.?mcp)\.json$'
      or (p_path !~* '\.(md|markdown|txt|rst|csv|tsv|json|jsonl|yaml|yml|toml|xml|png|jpe?g|gif|webp|ttf|otf|woff2?|pdf)$'
          and p_path !~* '(^|/)(license|licence|notice|readme|changelog|authors)$');
$$;

-- O SKILL.md pede para rodar comandos ao carregar, ou libera ferramentas sem perguntar? O YAML aceita
-- escrever a mesma chave com escapes, então qualquer barra invertida ali também conta.
create function sheepdesk_org.skill_commands(p_text text) returns boolean
language sql immutable set search_path = '' as $$
  select strpos(p_text, '!`') > 0 or p_text ~ '(^|\n)[ \t>]*```!'
      or coalesce(substring(p_text from '^\uFEFF??---[^\n]*?\n(.*?\n)---') ~* '(hooks|allowed-tools|\\)', true);
$$;

-- Tabelas ------------------------------------------------------------------------------------

create table public.org_skill_settings (
  org_id uuid primary key references public.organizations (id) on delete cascade,
  -- never: publicar já deixa disponível. scripts: espera aprovação se algo puder executar código.
  -- always: sempre espera. Quem pode aprovar publica direto; versão nova da skill de outra pessoa sempre espera.
  approval text not null default 'scripts' check (approval in ('never', 'scripts', 'always')),
  updated_at timestamptz not null default now()
);

-- Sem time nem projeto: de toda a organização.
create table public.org_skills (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null references public.organizations (id) on delete cascade,
  team_id uuid,
  project_id uuid,
  name text not null check (char_length(name) <= 64 and name ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
  -- Sem chave estrangeira: a skill sobrevive à saída de quem a criou.
  created_by uuid not null,
  created_at timestamptz not null default now(),
  archived_at timestamptz,
  check (team_id is null or project_id is null),
  unique (org_id, id),
  -- Por alcance: dizer "já existe" contaria a um time o que outro tem.
  unique nulls not distinct (org_id, team_id, project_id, name),
  foreign key (org_id, team_id) references public.org_teams (org_id, id) on delete cascade,
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade
);
create index org_skills_team on public.org_skills (org_id, team_id);
create index org_skills_project on public.org_skills (org_id, project_id);

create table public.org_skill_versions (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null,
  skill_id uuid not null,
  number integer not null check (number > 0),
  -- SHA-256 da lista "sha256  caminho", uma linha por arquivo, em ordem: a saída do `sha256sum`.
  hash text not null check (hash ~ '^[0-9a-f]{64}$'),
  description text not null check (char_length(description) between 1 and 1536),
  changelog text not null default '' check (char_length(changelog) <= 600),
  files integer not null check (files between 1 and 200),
  bytes integer not null check (bytes between 1 and 4194304),
  runs_code boolean not null,
  status text not null check (status in ('pending', 'approved', 'rejected', 'withdrawn')),
  author_id uuid not null,
  created_at timestamptz not null default now(),
  decided_by uuid,
  decided_at timestamptz,
  withdrawn_by uuid,
  withdrawn_at timestamptz,
  -- Por que foi recusada ou retirada.
  reason text not null default '' check (char_length(reason) <= 300),
  unique (skill_id, number),
  unique (skill_id, id),
  unique (org_id, id),
  foreign key (org_id, skill_id) references public.org_skills (org_id, id) on delete cascade
);

create table public.org_skill_files (
  org_id uuid not null,
  version_id uuid not null,
  path text not null check (sheepdesk_org.safe_path(path)),
  content bytea not null check (octet_length(content) <= 1048576),
  primary key (version_id, path),
  foreign key (org_id, version_id) references public.org_skill_versions (org_id, id) on delete cascade
);
-- Num disco que não diferencia maiúsculas, um arquivo cobriria o outro.
create unique index org_skill_files_case on public.org_skill_files (version_id, lower(path));

-- As skills que o projeto pede, cada uma numa versão exata. As regras do kit são as de `org_rules`.
create table public.org_kit_skills (
  org_id uuid not null,
  project_id uuid not null,
  skill_id uuid not null,
  version_id uuid not null,
  added_at timestamptz not null default now(),
  primary key (project_id, skill_id),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade,
  foreign key (org_id, skill_id) references public.org_skills (org_id, id) on delete cascade,
  foreign key (skill_id, version_id) references public.org_skill_versions (skill_id, id) on delete cascade
);
create index org_kit_skills_version on public.org_kit_skills (skill_id, version_id);

-- A versão publicada não muda, nem por engano no SQL Editor. Só anda a situação dela, e só para a frente.
create function sheepdesk_org.keep_version() returns trigger
language plpgsql set search_path = '' as $$
begin
  if tg_table_name = 'org_skill_versions' then
    if (new.id, new.org_id, new.skill_id, new.number, new.hash, new.description, new.changelog, new.files, new.bytes, new.runs_code, new.author_id, new.created_at)
         is not distinct from
       (old.id, old.org_id, old.skill_id, old.number, old.hash, old.description, old.changelog, old.files, old.bytes, old.runs_code, old.author_id, old.created_at)
       and (old.status, new.status) in (('pending', 'approved'), ('pending', 'rejected'), ('pending', 'withdrawn'), ('approved', 'withdrawn')) then
      return new;
    end if;
  end if;
  raise exception 'sheepdesk_org:immutable';
end $$;
create trigger org_skill_versions_keep before update on public.org_skill_versions for each row execute function sheepdesk_org.keep_version();
create trigger org_skill_files_keep before update on public.org_skill_files for each row execute function sheepdesk_org.keep_version();

revoke all on public.org_skill_settings, public.org_skills, public.org_skill_versions, public.org_skill_files, public.org_kit_skills from public, anon, authenticated;
grant select on public.org_skill_settings, public.org_skills, public.org_skill_versions, public.org_skill_files, public.org_kit_skills to authenticated;

alter table public.org_skill_settings enable row level security;
alter table public.org_skills enable row level security;
alter table public.org_skill_versions enable row level security;
alter table public.org_skill_files enable row level security;
alter table public.org_kit_skills enable row level security;

-- As skills em que quem chama aprova, arquiva e retira: quem cuida do time ou do projeto delas.
create function sheepdesk_org.managed_skills() returns setof uuid
language sql stable security definer set search_path = '' as $$
  select s.id from public.org_skills s
   where s.org_id in (select sheepdesk_org.orgs('{admin,lead}'))
      or (s.org_id in (select sheepdesk_org.orgs('{dev}')) and (
        exists (select 1 from public.org_team_members m where m.team_id = s.team_id and m.org_id = s.org_id and m.user_id = auth.uid() and m.role = 'lead')
        or exists (select 1 from public.org_projects p where p.id = s.project_id and p.org_id = s.org_id
                    and sheepdesk_org.can_edit_project(s.org_id, 'dev', p.everyone,
                          (select coalesce(array_agg(t.team_id), '{}') from public.org_project_teams t where t.project_id = p.id)))));
$$;

create policy org_skill_settings_read on public.org_skill_settings for select to authenticated
  using (org_id in (select sheepdesk_org.orgs('{admin,lead,dev}')));
-- Quem vê o time ou o projeto vê as skills dele: as consultas já passam pelo RLS de lá.
create policy org_skills_read on public.org_skills for select to authenticated
  using (org_id in (select sheepdesk_org.orgs('{admin,lead,dev}'))
    and (team_id is null or team_id in (select t.id from public.org_teams t))
    and (project_id is null or project_id in (select p.id from public.org_projects p)));
-- Retirada continua listada, para avisar quem a instalou.
create policy org_skill_versions_read on public.org_skill_versions for select to authenticated
  using (skill_id in (select s.id from public.org_skills s)
    and (status = 'approved' or (status = 'withdrawn' and decided_at is not null) or author_id = auth.uid()
         or skill_id in (select sheepdesk_org.managed_skills())));
-- O conteúdo, só do que está disponível (ou de quem publicou, ou de quem decide).
create policy org_skill_files_read on public.org_skill_files for select to authenticated
  using (version_id in (select v.id from public.org_skill_versions v
    where v.status = 'approved' or v.author_id = auth.uid() or v.skill_id in (select sheepdesk_org.managed_skills())));
create policy org_kit_skills_read on public.org_kit_skills for select to authenticated
  using (project_id in (select p.id from public.org_projects p));

-- Peças internas -------------------------------------------------------------------------------

-- Confere se o alcance (time, projeto ou a organização) é de quem chama. Verdadeiro: também decide nele.
create function sheepdesk_org.require_skill_scope(p_org uuid, p_team uuid, p_project uuid) returns boolean
language plpgsql security definer set search_path = '' as $$
declare
  v_role text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  v_team_role text;
  v_everyone boolean;
begin
  if p_project is not null then
    perform sheepdesk_org.require_project(p_org, p_project);
    select p.everyone into v_everyone from public.org_projects p where p.id = p_project;
    return sheepdesk_org.can_edit_project(p_org, v_role, v_everyone,
      (select coalesce(array_agg(t.team_id), '{}') from public.org_project_teams t where t.project_id = p_project));
  end if;
  if p_team is not null then
    select m.role into v_team_role from public.org_team_members m where m.team_id = p_team and m.org_id = p_org and m.user_id = auth.uid();
    if not exists (select 1 from public.org_teams t where t.id = p_team and t.org_id = p_org) or (v_role = 'dev' and v_team_role is null) then
      raise exception 'sheepdesk_org:not_found';
    end if;
    return v_role in ('admin', 'lead') or v_team_role = 'lead';
  end if;
  return v_role in ('admin', 'lead');
end $$;

create function sheepdesk_org.clean_text(p_text text, p_max integer) returns text
language sql immutable set search_path = '' as $$
  select left(btrim(regexp_replace(replace(coalesce(p_text, ''), E'\r\n', E'\n'), '[\u0001-\u0009\u000B-\u001F\u007F]', ' ', 'g'), E' \n'), p_max);
$$;

-- Publicar ----------------------------------------------------------------------------------------

create function public.sheepdesk_org_save_skill_settings(p_org uuid, p_approval text) returns void
language plpgsql security definer set search_path = '' as $$
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead}');
  begin
    insert into public.org_skill_settings (org_id, approval) values (p_org, p_approval)
    on conflict (org_id) do update set approval = excluded.approval, updated_at = now();
  exception when check_violation or not_null_violation then
    raise exception 'sheepdesk_org:bad_approval';
  end;
  perform sheepdesk_org.log(p_org, 'skill.settings', null, '', jsonb_build_object('approval', p_approval));
end $$;

-- Publica uma versão. Sem `p_skill`, cria a skill no time, no projeto ou na organização. `p_files`:
-- [{path, content}], com o conteúdo em base64. `p_hash` é o que a pessoa conferiu na tela.
create function public.sheepdesk_org_publish_skill(p_org uuid, p_skill uuid, p_team uuid, p_project uuid, p_name text, p_description text, p_changelog text, p_files jsonb, p_hash text) returns jsonb
language plpgsql security definer set search_path = '' as $$
declare
  v_manages boolean;
  v_skill public.org_skills;
  v_approval text;
  v_paths text[];
  v_contents bytea[];
  v_text text;
  v_hash text;
  v_bytes bigint;
  v_code boolean;
  v_pending boolean;
  v_number integer;
  v_version uuid;
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  if p_skill is null then
    if p_team is not null and p_project is not null then
      raise exception 'sheepdesk_org:bad_package';
    end if;
    v_manages := sheepdesk_org.require_skill_scope(p_org, p_team, p_project);
  else
    select * into v_skill from public.org_skills s where s.id = p_skill and s.org_id = p_org;
    if not found then
      raise exception 'sheepdesk_org:not_found';
    end if;
    v_manages := sheepdesk_org.require_skill_scope(p_org, v_skill.team_id, v_skill.project_id);
    if v_skill.archived_at is not null then
      raise exception 'sheepdesk_org:skill_archived';
    end if;
    if v_skill.name is distinct from p_name then
      raise exception 'sheepdesk_org:bad_package';
    end if;
  end if;

  -- O pacote.
  if jsonb_typeof(p_files) is distinct from 'array' or jsonb_array_length(p_files) not between 1 and 200 or pg_column_size(p_files) > 8388608 then
    raise exception 'sheepdesk_org:package_limits';
  end if;
  begin
    select array_agg(f.item ->> 'path' order by (f.item ->> 'path') collate "C"), array_agg(decode(f.item ->> 'content', 'base64') order by (f.item ->> 'path') collate "C")
      into v_paths, v_contents from jsonb_array_elements(p_files) f (item);
  exception when data_exception or invalid_parameter_value then
    raise exception 'sheepdesk_org:bad_package';
  end;
  if exists (select 1 from unnest(v_paths) x (path) where not sheepdesk_org.safe_path(x.path))
     or (select count(distinct lower(x.path)) from unnest(v_paths) x (path)) <> cardinality(v_paths)
     -- Uma pasta não pode ter o nome de um arquivo, nem aparecer com duas grafias.
     or (with dirs as (
           select array_to_string((string_to_array(x.path, '/'))[1:n], '/') as dir
             from unnest(v_paths) x (path), generate_series(1, cardinality(string_to_array(x.path, '/')) - 1) n)
         select count(distinct dir) <> count(distinct lower(dir)) or coalesce(bool_or(lower(dir) in (select lower(p) from unnest(v_paths) p)), false) from dirs) then
    raise exception 'sheepdesk_org:bad_path';
  end if;
  if exists (select 1 from unnest(v_contents) c where c is null) then
    raise exception 'sheepdesk_org:bad_package';
  end if;
  select sum(octet_length(c)) into v_bytes from unnest(v_contents) c;
  if v_bytes not between 1 and 4194304 or exists (select 1 from unnest(v_contents) c where octet_length(c) > 1048576) then
    raise exception 'sheepdesk_org:package_limits';
  end if;
  begin
    select convert_from(x.content, 'UTF8') into v_text from unnest(v_paths, v_contents) x (path, content) where x.path = 'SKILL.md';
  exception when data_exception then
    raise exception 'sheepdesk_org:bad_package';
  end;
  select encode(sha256(convert_to(string_agg(encode(sha256(x.content), 'hex') || '  ' || x.path || E'\n', '' order by x.path collate "C"), 'UTF8')), 'hex'),
         bool_or(sheepdesk_org.runs_code(x.path, x.content))
    into v_hash, v_code from unnest(v_paths, v_contents) x (path, content);
  if v_text is null or v_hash is distinct from p_hash then
    raise exception 'sheepdesk_org:bad_package';
  end if;
  v_code := v_code or sheepdesk_org.skill_commands(v_text);

  -- Um limite por organização: uma conta não enche o banco de todos.
  if (select coalesce(sum(v.bytes), 0) + v_bytes from public.org_skill_versions v where v.org_id = p_org) > 209715200
     or (p_skill is null and (select count(*) from public.org_skills s where s.org_id = p_org) >= 300) then
    raise exception 'sheepdesk_org:library_full';
  end if;

  if p_skill is null then
    begin
      insert into public.org_skills (org_id, team_id, project_id, name, created_by) values (p_org, p_team, p_project, p_name, auth.uid()) returning * into v_skill;
    exception
      when unique_violation then raise exception 'sheepdesk_org:skill_exists';
      when check_violation or not_null_violation then raise exception 'sheepdesk_org:bad_package';
    end;
  end if;
  if (select v.hash from public.org_skill_versions v where v.skill_id = v_skill.id and v.status in ('pending', 'approved') order by v.number desc limit 1) = v_hash then
    raise exception 'sheepdesk_org:same_version';
  end if;

  select s.approval into v_approval from public.org_skill_settings s where s.org_id = p_org;
  v_approval := coalesce(v_approval, 'scripts');
  v_pending := not v_manages and (v_approval = 'always' or (v_approval = 'scripts' and v_code) or v_skill.created_by <> auth.uid());
  select coalesce(max(v.number), 0) + 1 into v_number from public.org_skill_versions v where v.skill_id = v_skill.id;
  begin
    insert into public.org_skill_versions (org_id, skill_id, number, hash, description, changelog, files, bytes, runs_code, status, author_id, decided_by, decided_at)
    values (p_org, v_skill.id, v_number, v_hash, sheepdesk_org.clean_text(p_description, 1536), sheepdesk_org.clean_text(p_changelog, 600), cardinality(v_paths), v_bytes, v_code,
      case when v_pending then 'pending' else 'approved' end, auth.uid(), case when not v_pending then auth.uid() end, case when not v_pending then now() end)
    returning id into v_version;
    insert into public.org_skill_files (org_id, version_id, path, content) select p_org, v_version, x.path, x.content from unnest(v_paths, v_contents) x (path, content);
  exception when check_violation or not_null_violation then
    raise exception 'sheepdesk_org:bad_package';
  end;
  perform sheepdesk_org.log(p_org, 'skill.published', v_skill.id, v_skill.name, jsonb_build_object('version', v_number, 'hash', v_hash, 'pending', v_pending, 'code', v_code));
  return jsonb_build_object('skill', v_skill.id, 'version', v_version, 'number', v_number, 'pending', v_pending);
end $$;

-- Aprova ou recusa. `p_hash`: o conteúdo que a pessoa leu, para não aprovar outra coisa.
create function public.sheepdesk_org_decide_skill(p_org uuid, p_version uuid, p_hash text, p_approve boolean, p_reason text) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_version public.org_skill_versions;
  v_skill public.org_skills;
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  select * into v_version from public.org_skill_versions v where v.id = p_version and v.org_id = p_org;
  select * into v_skill from public.org_skills s where s.id = v_version.skill_id;
  if v_skill.id is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  if not sheepdesk_org.require_skill_scope(p_org, v_skill.team_id, v_skill.project_id) then
    raise exception 'sheepdesk_org:forbidden';
  end if;
  if v_version.status <> 'pending' or p_approve is null then
    raise exception 'sheepdesk_org:not_pending';
  end if;
  if v_version.hash is distinct from p_hash then
    raise exception 'sheepdesk_org:bad_package';
  end if;
  update public.org_skill_versions v
     set status = case when p_approve then 'approved' else 'rejected' end, decided_by = auth.uid(), decided_at = now(), reason = sheepdesk_org.clean_text(p_reason, 300)
   where v.id = p_version;
  perform sheepdesk_org.log(p_org, case when p_approve then 'skill.approved' else 'skill.rejected' end, v_skill.id, v_skill.name, jsonb_build_object('version', v_version.number, 'hash', v_version.hash));
end $$;

-- Tira uma versão de circulação, para sempre: ninguém mais a instala, e quem a tem é avisado.
create function public.sheepdesk_org_withdraw_skill(p_org uuid, p_version uuid, p_reason text) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_version public.org_skill_versions;
  v_skill public.org_skills;
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  select * into v_version from public.org_skill_versions v where v.id = p_version and v.org_id = p_org;
  select * into v_skill from public.org_skills s where s.id = v_version.skill_id;
  if v_skill.id is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  if not sheepdesk_org.require_skill_scope(p_org, v_skill.team_id, v_skill.project_id) and v_version.author_id <> auth.uid() then
    raise exception 'sheepdesk_org:forbidden';
  end if;
  if v_version.status not in ('pending', 'approved') then
    raise exception 'sheepdesk_org:not_available';
  end if;
  update public.org_skill_versions v set status = 'withdrawn', withdrawn_by = auth.uid(), withdrawn_at = now(), reason = sheepdesk_org.clean_text(p_reason, 300) where v.id = p_version;
  perform sheepdesk_org.log(p_org, 'skill.withdrawn', v_skill.id, v_skill.name, jsonb_build_object('version', v_version.number, 'hash', v_version.hash));
end $$;

-- Arquivada, sai da biblioteca e não recebe versão nova. Quem já instalou continua com ela.
create function public.sheepdesk_org_archive_skill(p_org uuid, p_skill uuid, p_archived boolean) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_skill public.org_skills;
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  select * into v_skill from public.org_skills s where s.id = p_skill and s.org_id = p_org;
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  if not sheepdesk_org.require_skill_scope(p_org, v_skill.team_id, v_skill.project_id) and v_skill.created_by <> auth.uid() then
    raise exception 'sheepdesk_org:forbidden';
  end if;
  if (v_skill.archived_at is not null) = coalesce(p_archived, false) then
    return;
  end if;
  update public.org_skills s set archived_at = case when p_archived then now() end where s.id = p_skill;
  perform sheepdesk_org.log(p_org, case when p_archived then 'skill.archived' else 'skill.restored' end, p_skill, v_skill.name);
end $$;

-- Apaga de vez, com o conteúdo de todas as versões (um segredo publicado por engano, por exemplo).
-- Só depois de arquivar, e só quem decide.
create function public.sheepdesk_org_delete_skill(p_org uuid, p_skill uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_skill public.org_skills;
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  select * into v_skill from public.org_skills s where s.id = p_skill and s.org_id = p_org;
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  if not sheepdesk_org.require_skill_scope(p_org, v_skill.team_id, v_skill.project_id) then
    raise exception 'sheepdesk_org:forbidden';
  end if;
  if v_skill.archived_at is null then
    raise exception 'sheepdesk_org:archive_first';
  end if;
  delete from public.org_skills s where s.id = p_skill;
  perform sheepdesk_org.log(p_org, 'skill.deleted', p_skill, v_skill.name);
end $$;

-- Kit do repositório --------------------------------------------------------------------------------

-- Põe a skill no kit nesta versão (ou troca a versão). Sem versão, tira.
create function public.sheepdesk_org_set_kit_skill(p_org uuid, p_project uuid, p_skill uuid, p_version uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_project text := sheepdesk_org.require_standards(p_org, p_project);
  v_skill public.org_skills;
  v_number integer;
begin
  if p_project is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  select * into v_skill from public.org_skills s where s.id = p_skill and s.org_id = p_org;
  if p_version is null then
    delete from public.org_kit_skills k where k.project_id = p_project and k.skill_id = p_skill;
    if found then
      perform sheepdesk_org.log(p_org, 'kit.removed', p_project, v_project, jsonb_build_object('skill', v_skill.name));
    end if;
    return;
  end if;
  if v_skill.id is null then
    raise exception 'sheepdesk_org:not_found';
  end if;
  perform sheepdesk_org.require_skill_scope(p_org, v_skill.team_id, v_skill.project_id);
  select v.number into v_number from public.org_skill_versions v where v.id = p_version and v.skill_id = p_skill and v.status = 'approved';
  if not found or v_skill.archived_at is not null then
    raise exception 'sheepdesk_org:not_available';
  end if;
  -- Quem vê o projeto precisa conseguir ver a skill.
  if (v_skill.project_id is not null and v_skill.project_id <> p_project)
     or (v_skill.team_id is not null and (
       (select p.everyone from public.org_projects p where p.id = p_project)
       or exists (select 1 from public.org_project_teams t where t.project_id = p_project and t.team_id <> v_skill.team_id))) then
    raise exception 'sheepdesk_org:kit_scope';
  end if;
  if (select count(*) from public.org_kit_skills k where k.project_id = p_project and k.skill_id <> p_skill) >= 50 then
    raise exception 'sheepdesk_org:kit_full';
  end if;
  insert into public.org_kit_skills (org_id, project_id, skill_id, version_id) values (p_org, p_project, p_skill, p_version)
  on conflict (project_id, skill_id) do update set version_id = excluded.version_id, added_at = now();
  perform sheepdesk_org.log(p_org, 'kit.skill', p_project, v_project, jsonb_build_object('skill', v_skill.name, 'version', v_number));
end $$;

-- Leituras do app ----------------------------------------------------------------------------------

-- A biblioteca, sem o conteúdo dos arquivos. `security invoker`: quem decide o que sai é o RLS.
create function public.sheepdesk_org_skills_state(p_org uuid) returns jsonb
language sql stable security invoker set search_path = '' as $$
  select jsonb_build_object(
    'approval', coalesce((select s.approval from public.org_skill_settings s where s.org_id = p_org), 'scripts'),
    'skills', coalesce((select jsonb_agg(jsonb_build_object('id', s.id, 'team_id', s.team_id, 'project_id', s.project_id, 'name', s.name, 'created_by', s.created_by,
                          'archived', s.archived_at is not null, 'manages', s.id in (select sheepdesk_org.managed_skills()), 'versions',
                          coalesce((select jsonb_agg(jsonb_build_object('id', v.id, 'number', v.number, 'hash', v.hash, 'description', v.description, 'changelog', v.changelog, 'files', v.files, 'bytes', v.bytes,
                                      'runs_code', v.runs_code, 'status', v.status, 'author_id', v.author_id, 'created_at', v.created_at, 'decided_by', v.decided_by, 'decided_at', v.decided_at, 'withdrawn_at', v.withdrawn_at, 'reason', v.reason) order by v.number desc)
                                      from public.org_skill_versions v where v.skill_id = s.id), '[]')) order by s.name, s.id)
                          from public.org_skills s where s.org_id = p_org), '[]'),
    'kit', coalesce((select jsonb_agg(jsonb_build_object('project_id', k.project_id, 'skill_id', k.skill_id, 'version_id', k.version_id) order by k.added_at, k.skill_id)
                       from public.org_kit_skills k where k.org_id = p_org), '[]'));
$$;

-- Os arquivos de uma versão, em base64. Vazio: não existe ou não está disponível para quem pede.
create function public.sheepdesk_org_skill_files(p_org uuid, p_version uuid) returns jsonb
language sql stable security invoker set search_path = '' as $$
  select coalesce(jsonb_agg(jsonb_build_object('path', f.path, 'content', translate(encode(f.content, 'base64'), E'\n', '')) order by f.path collate "C"), '[]')
    from public.org_skill_files f where f.org_id = p_org and f.version_id = p_version;
$$;

-- "O que a equipe vê sobre mim", agora com o que a pessoa publicou.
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
    'audit', coalesce((select jsonb_agg(jsonb_build_object('id', a.id, 'at', a.at, 'actor_name', a.actor_name, 'event', a.event, 'target', a.target, 'details', a.details) order by a.id desc)
                         from (select * from public.org_audit a where a.org_id = p_org and auth.uid() in (a.actor_id, a.target_id) order by a.id desc limit 200) a), '[]'));
end $$;

create or replace function public.sheepdesk_org_schema() returns jsonb
language sql stable security invoker set search_path = '' as $$
  select '{"version": 3, "min_app": 1}'::jsonb;
$$;

-- Permissões -------------------------------------------------------------------------------------

revoke execute on function
  sheepdesk_org.safe_path(text),
  sheepdesk_org.runs_code(text, bytea),
  sheepdesk_org.skill_commands(text),
  sheepdesk_org.keep_version(),
  sheepdesk_org.managed_skills(),
  sheepdesk_org.require_skill_scope(uuid, uuid, uuid),
  sheepdesk_org.clean_text(text, integer),
  public.sheepdesk_org_save_skill_settings(uuid, text),
  public.sheepdesk_org_publish_skill(uuid, uuid, uuid, uuid, text, text, text, jsonb, text),
  public.sheepdesk_org_decide_skill(uuid, uuid, text, boolean, text),
  public.sheepdesk_org_withdraw_skill(uuid, uuid, text),
  public.sheepdesk_org_archive_skill(uuid, uuid, boolean),
  public.sheepdesk_org_delete_skill(uuid, uuid),
  public.sheepdesk_org_set_kit_skill(uuid, uuid, uuid, uuid),
  public.sheepdesk_org_skills_state(uuid),
  public.sheepdesk_org_skill_files(uuid, uuid)
from public, anon, authenticated, service_role;

-- Usada pelas políticas: diz só o que é de quem pergunta.
grant execute on function sheepdesk_org.managed_skills() to authenticated;

grant execute on function
  public.sheepdesk_org_save_skill_settings(uuid, text),
  public.sheepdesk_org_publish_skill(uuid, uuid, uuid, uuid, text, text, text, jsonb, text),
  public.sheepdesk_org_decide_skill(uuid, uuid, text, boolean, text),
  public.sheepdesk_org_withdraw_skill(uuid, uuid, text),
  public.sheepdesk_org_archive_skill(uuid, uuid, boolean),
  public.sheepdesk_org_delete_skill(uuid, uuid),
  public.sheepdesk_org_set_kit_skill(uuid, uuid, uuid, uuid),
  public.sheepdesk_org_skills_state(uuid),
  public.sheepdesk_org_skill_files(uuid, uuid)
to authenticated;
