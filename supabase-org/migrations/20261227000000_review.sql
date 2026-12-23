-- SheepDesk, banco da ORGANIZAÇÃO, versão 2: revisão de código em equipe.
--
-- PR, comentário, review e aprovação ficam no GitHub/GitLab. Aqui, só o que não tem lugar lá:
-- como o time revisa, as regras do time, quem está revisando agora e o resultado do pré-review.
-- Nada de código-fonte nem de diff, e nada de tempo ou de uso de IA por pessoa.
--
-- Só acrescenta: apps que conhecem a versão 1 continuam funcionando.

-- Tabelas ------------------------------------------------------------------------------------

-- Como o time revisa. Sem projeto: o padrão da organização. Com projeto: o que vale só nele.
create table public.org_review_settings (
  org_id uuid not null references public.organizations (id) on delete cascade,
  project_id uuid,
  -- leads: administradores, tech leads e quem lidera um time do projeto. codeowners: os donos de
  -- cada pasta, pelo arquivo CODEOWNERS do repositório (quem confere é o app).
  reviewers text not null default 'anyone' check (reviewers in ('anyone', 'leads', 'codeowners')),
  pre_review text not null default 'recommended' check (pre_review in ('off', 'recommended', 'required')),
  -- Apontamento do pré-review deste nível para cima, sem correção nem motivo, impede pedir revisão.
  block_severity text not null default 'none' check (block_severity in ('none', 'urgente', 'alto', 'medio', 'baixo')),
  -- Acima disto (linhas somadas e removidas) o app chama o PR de grande. Vazio: o padrão do app.
  max_lines integer check (max_lines between 10 and 100000),
  updated_at timestamptz not null default now(),
  unique nulls not distinct (org_id, project_id),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade
);

-- As regras que a IA de todos segue ao revisar. Sem projeto: valem em toda a organização.
create table public.org_rules (
  id uuid primary key default gen_random_uuid(),
  org_id uuid not null references public.organizations (id) on delete cascade,
  project_id uuid,
  body text not null check (body = btrim(body) and char_length(body) between 1 and 600),
  -- O comentário de onde a regra saiu, se saiu de um.
  source_url text check (char_length(source_url) <= 500 and source_url ~ '^https?://[^[:space:]<>"]+$'),
  active boolean not null default true,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade
);
create index org_rules_org on public.org_rules (org_id, project_id);

-- "Estou revisando": uma pessoa por PR. Some ao enviar o review, ao soltar ou depois de 14 dias.
create table public.org_review_claims (
  org_id uuid not null,
  project_id uuid not null,
  number bigint not null check (number between 1 and 1000000000),
  user_id uuid not null,
  since timestamptz not null default now(),
  primary key (project_id, number),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade,
  foreign key (org_id, user_id) references public.org_members (org_id, user_id) on delete cascade
);
create index org_review_claims_member on public.org_review_claims (org_id, user_id);

-- O último pré-review de cada branch, que o autor compartilha ao abrir o PR. Some em 90 dias.
create table public.org_pre_reviews (
  org_id uuid not null,
  project_id uuid not null,
  branch text not null check (char_length(branch) between 1 and 250),
  user_id uuid not null,
  -- O commit analisado: se a branch andou depois, a tela diz.
  head_sha text not null check (head_sha ~ '^[0-9a-f]{40}([0-9a-f]{24})?$'),
  at timestamptz not null default now(),
  -- O que ficou em aberto, por nível: {"urgente": 0, "alto": 1, "medio": 2, "baixo": 0}.
  open_counts jsonb not null,
  -- O que o autor marcou como "não se aplica": [{severity, title, file, line, reason}]. Sem código.
  dismissed jsonb not null default '[]',
  primary key (project_id, branch),
  foreign key (org_id, project_id) references public.org_projects (org_id, id) on delete cascade,
  foreign key (org_id, user_id) references public.org_members (org_id, user_id) on delete cascade
);
create index org_pre_reviews_member on public.org_pre_reviews (org_id, user_id);

revoke all on public.org_review_settings, public.org_rules, public.org_review_claims, public.org_pre_reviews from public, anon, authenticated;
grant select on public.org_review_settings, public.org_rules, public.org_review_claims, public.org_pre_reviews to authenticated;

alter table public.org_review_settings enable row level security;
alter table public.org_rules enable row level security;
alter table public.org_review_claims enable row level security;
alter table public.org_pre_reviews enable row level security;

-- Quem vê o projeto vê o que é dele: a consulta a `org_projects` já passa pelo RLS de lá.
create policy org_review_settings_read on public.org_review_settings for select to authenticated
  using (org_id in (select sheepdesk_org.orgs('{admin,lead,dev}')) and (project_id is null or project_id in (select p.id from public.org_projects p)));
create policy org_rules_read on public.org_rules for select to authenticated
  using (org_id in (select sheepdesk_org.orgs('{admin,lead,dev}')) and (project_id is null or project_id in (select p.id from public.org_projects p)));
create policy org_review_claims_read on public.org_review_claims for select to authenticated
  using (project_id in (select p.id from public.org_projects p));
create policy org_pre_reviews_read on public.org_pre_reviews for select to authenticated
  using (project_id in (select p.id from public.org_projects p));

-- Peças internas -------------------------------------------------------------------------------

-- O papel de quem chama, se o projeto está ao seu alcance. Chame no lugar de `require_role`.
create function sheepdesk_org.require_project(p_org uuid, p_project uuid) returns text
language plpgsql security definer set search_path = '' as $$
declare
  v_role text := sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
begin
  if not exists (
    select 1 from public.org_projects p
     where p.id = p_project and p.org_id = p_org
       and (v_role in ('admin', 'lead') or p.everyone or exists (
         select 1 from public.org_project_teams x join public.org_team_members m on m.team_id = x.team_id
          where x.project_id = p.id and m.org_id = p_org and m.user_id = auth.uid()))) then
    raise exception 'sheepdesk_org:not_found';
  end if;
  return v_role;
end $$;

-- Decide como o projeto é revisado e as regras dele: quem pode editar o projeto. Sem projeto, é de
-- toda a organização: só administradores e leads gerais. Devolve o nome do projeto.
create function sheepdesk_org.require_standards(p_org uuid, p_project uuid) returns text
language plpgsql security definer set search_path = '' as $$
declare
  v_role text;
  v_project public.org_projects;
begin
  if p_project is null then
    perform sheepdesk_org.require_role(p_org, '{admin,lead}');
    return null;
  end if;
  v_role := sheepdesk_org.require_project(p_org, p_project);
  select * into v_project from public.org_projects p where p.id = p_project;
  if not sheepdesk_org.can_edit_project(p_org, v_role, v_project.everyone,
       (select coalesce(array_agg(t.team_id), '{}') from public.org_project_teams t where t.project_id = p_project)) then
    raise exception 'sheepdesk_org:forbidden';
  end if;
  return v_project.name;
end $$;

-- Configuração e regras ---------------------------------------------------------------------------

-- `p_reviewers` vazio, com projeto: volta a valer o padrão da organização.
create function public.sheepdesk_org_save_review_settings(p_org uuid, p_project uuid, p_reviewers text, p_pre_review text, p_block text, p_max_lines integer) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_project text := sheepdesk_org.require_standards(p_org, p_project);
begin
  if p_reviewers is null then
    if p_project is null then
      raise exception 'sheepdesk_org:bad_settings';
    end if;
    delete from public.org_review_settings s where s.org_id = p_org and s.project_id = p_project;
    if found then
      perform sheepdesk_org.log(p_org, 'review.settings_reset', p_project, v_project);
    end if;
    return;
  end if;
  begin
    insert into public.org_review_settings (org_id, project_id, reviewers, pre_review, block_severity, max_lines)
    values (p_org, p_project, p_reviewers, p_pre_review, p_block, p_max_lines)
    on conflict (org_id, project_id) do update
      set reviewers = excluded.reviewers, pre_review = excluded.pre_review, block_severity = excluded.block_severity,
          max_lines = excluded.max_lines, updated_at = now();
  exception when check_violation or not_null_violation then
    raise exception 'sheepdesk_org:bad_settings';
  end;
  perform sheepdesk_org.log(p_org, 'review.settings', p_project, v_project,
    jsonb_build_object('reviewers', p_reviewers, 'pre_review', p_pre_review, 'block', p_block, 'max_lines', p_max_lines));
end $$;

-- Cria (`p_rule` vazio) ou edita uma regra. Mudar de projeto exige poder nos dois.
create function public.sheepdesk_org_save_rule(p_org uuid, p_rule uuid, p_project uuid, p_body text, p_source text, p_active boolean) returns uuid
language plpgsql security definer set search_path = '' as $$
declare
  v_project text := sheepdesk_org.require_standards(p_org, p_project);
  -- Quebras de linha ficam; outros caracteres de controle, não.
  v_body text := btrim(regexp_replace(replace(coalesce(p_body, ''), E'\r\n', E'\n'), '[\u0001-\u0009\u000B-\u001F\u007F]', ' ', 'g'), E' \n');
  v_old public.org_rules;
  v_id uuid := p_rule;
begin
  if p_rule is not null then
    select * into v_old from public.org_rules r where r.id = p_rule and r.org_id = p_org;
    if not found then
      raise exception 'sheepdesk_org:not_found';
    end if;
    if v_old.project_id is distinct from p_project then
      perform sheepdesk_org.require_standards(p_org, v_old.project_id);
    end if;
  elsif (select count(*) from public.org_rules r where r.org_id = p_org) >= 200 then
    raise exception 'sheepdesk_org:too_many_rules';
  end if;
  begin
    if p_rule is null then
      insert into public.org_rules (org_id, project_id, body, source_url, active)
      values (p_org, p_project, v_body, nullif(btrim(p_source), ''), coalesce(p_active, true)) returning id into v_id;
    else
      update public.org_rules r set project_id = p_project, body = v_body, active = coalesce(p_active, r.active), updated_at = now() where r.id = p_rule;
    end if;
  exception when check_violation then
    raise exception 'sheepdesk_org:bad_rule';
  end;
  perform sheepdesk_org.log(p_org, case when p_rule is null then 'rule.created' else 'rule.updated' end, v_id, left(v_body, 120),
    jsonb_build_object('project', v_project, 'active', coalesce(p_active, v_old.active, true)));
  return v_id;
end $$;

create function public.sheepdesk_org_delete_rule(p_org uuid, p_rule uuid) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_old public.org_rules;
begin
  perform sheepdesk_org.require_role(p_org, '{admin,lead,dev}');
  select * into v_old from public.org_rules r where r.id = p_rule and r.org_id = p_org;
  if not found then
    raise exception 'sheepdesk_org:not_found';
  end if;
  perform sheepdesk_org.require_standards(p_org, v_old.project_id);
  delete from public.org_rules r where r.id = p_rule;
  perform sheepdesk_org.log(p_org, 'rule.deleted', p_rule, left(v_old.body, 120));
end $$;

-- Quem está revisando ------------------------------------------------------------------------------

-- Pega o PR. Se outra pessoa já pegou, só troca com `p_take`. Não vai para a auditoria: ela é de
-- ações administrativas, não do dia de cada um.
create function public.sheepdesk_org_claim_review(p_org uuid, p_project uuid, p_number bigint, p_take boolean) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_role text := sheepdesk_org.require_project(p_org, p_project);
  v_who text;
begin
  select s.reviewers into v_who from public.org_review_settings s
   where s.org_id = p_org and (s.project_id = p_project or s.project_id is null)
   order by s.project_id nulls last limit 1;
  if v_who = 'leads' and v_role = 'dev' and not exists (
    select 1 from public.org_project_teams x join public.org_team_members m on m.team_id = x.team_id
     where x.project_id = p_project and m.org_id = p_org and m.user_id = auth.uid() and m.role = 'lead') then
    raise exception 'sheepdesk_org:not_reviewer';
  end if;
  delete from public.org_review_claims c where c.org_id = p_org and c.since < now() - interval '14 days';
  if not coalesce(p_take, false) and exists (
    select 1 from public.org_review_claims c where c.project_id = p_project and c.number = p_number and c.user_id <> auth.uid()) then
    raise exception 'sheepdesk_org:claimed';
  end if;
  begin
    insert into public.org_review_claims as c (org_id, project_id, number, user_id) values (p_org, p_project, p_number, auth.uid())
    on conflict (project_id, number) do update set user_id = excluded.user_id, since = now() where c.user_id <> excluded.user_id;
  exception when check_violation or not_null_violation then
    raise exception 'sheepdesk_org:not_found';
  end;
end $$;

-- Solta o que é seu. Se não era, não faz nada.
create function public.sheepdesk_org_release_review(p_org uuid, p_project uuid, p_number bigint) returns void
language plpgsql security definer set search_path = '' as $$
begin
  perform sheepdesk_org.require_project(p_org, p_project);
  delete from public.org_review_claims c where c.project_id = p_project and c.number = p_number and c.user_id = auth.uid();
end $$;

-- Pré-review ---------------------------------------------------------------------------------------

-- Só os campos conhecidos são guardados, cada um no seu tamanho: não há por onde entrar código.
create function public.sheepdesk_org_save_pre_review(p_org uuid, p_project uuid, p_branch text, p_head text, p_open jsonb, p_dismissed jsonb) returns void
language plpgsql security definer set search_path = '' as $$
declare
  v_open jsonb;
  v_dismissed jsonb;
begin
  perform sheepdesk_org.require_project(p_org, p_project);
  delete from public.org_pre_reviews r where r.org_id = p_org and r.at < now() - interval '90 days';
  begin
    select jsonb_object_agg(l.level, least(greatest(coalesce((p_open ->> l.level)::integer, 0), 0), 9999)) into v_open
      from unnest('{urgente,alto,medio,baixo}'::text[]) l (level);
    select coalesce(jsonb_agg(jsonb_build_object(
             'severity', case when d.item ->> 'severity' in ('urgente', 'alto', 'medio', 'baixo') then d.item ->> 'severity' else 'medio' end,
             'title', left(regexp_replace(coalesce(d.item ->> 'title', ''), '[[:cntrl:]]+', ' ', 'g'), 200),
             'file', left(regexp_replace(coalesce(d.item ->> 'file', ''), '[[:cntrl:]]+', ' ', 'g'), 400),
             'line', (d.item ->> 'line')::integer,
             'reason', left(regexp_replace(coalesce(d.item ->> 'reason', ''), '[[:cntrl:]]+', ' ', 'g'), 300)) order by d.n), '[]')
      into v_dismissed
      from jsonb_array_elements(coalesce(p_dismissed, '[]')) with ordinality d (item, n) where d.n <= 50;
    insert into public.org_pre_reviews (org_id, project_id, branch, user_id, head_sha, open_counts, dismissed)
    values (p_org, p_project, p_branch, auth.uid(), p_head, v_open, v_dismissed)
    on conflict (project_id, branch) do update
      set user_id = excluded.user_id, head_sha = excluded.head_sha, at = now(), open_counts = excluded.open_counts, dismissed = excluded.dismissed;
  exception when check_violation or not_null_violation or data_exception or invalid_parameter_value then
    raise exception 'sheepdesk_org:bad_pre_review';
  end;
end $$;

-- Leituras do app ----------------------------------------------------------------------------------

-- Tudo o que a revisão mostra, junto da leitura principal. `security invoker`: quem decide é o RLS.
create function public.sheepdesk_org_review_state(p_org uuid) returns jsonb
language sql stable security invoker set search_path = '' as $$
  select jsonb_build_object(
    'settings', coalesce((select jsonb_agg(jsonb_build_object('project_id', s.project_id, 'reviewers', s.reviewers, 'pre_review', s.pre_review, 'block_severity', s.block_severity, 'max_lines', s.max_lines))
                            from public.org_review_settings s where s.org_id = p_org), '[]'),
    'rules', coalesce((select jsonb_agg(jsonb_build_object('id', r.id, 'project_id', r.project_id, 'body', r.body, 'source_url', r.source_url, 'active', r.active, 'created_at', r.created_at) order by r.created_at, r.id)
                         from public.org_rules r where r.org_id = p_org), '[]'),
    'claims', coalesce((select jsonb_agg(jsonb_build_object('project_id', c.project_id, 'number', c.number, 'user_id', c.user_id, 'since', c.since))
                          from public.org_review_claims c where c.org_id = p_org and c.since >= now() - interval '14 days'), '[]'),
    'pre_reviews', coalesce((select jsonb_agg(jsonb_build_object('project_id', r.project_id, 'branch', r.branch, 'user_id', r.user_id, 'head_sha', r.head_sha, 'at', r.at, 'open_counts', r.open_counts, 'dismissed', r.dismissed))
                               from public.org_pre_reviews r where r.org_id = p_org and r.at >= now() - interval '90 days'), '[]'));
$$;

-- "O que a equipe vê sobre mim", agora com o que a revisão guarda.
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
    'audit', coalesce((select jsonb_agg(jsonb_build_object('id', a.id, 'at', a.at, 'actor_name', a.actor_name, 'event', a.event, 'target', a.target, 'details', a.details) order by a.id desc)
                         from (select * from public.org_audit a where a.org_id = p_org and auth.uid() in (a.actor_id, a.target_id) order by a.id desc limit 200) a), '[]'));
end $$;

create or replace function public.sheepdesk_org_schema() returns jsonb
language sql stable security invoker set search_path = '' as $$
  select '{"version": 2, "min_app": 1}'::jsonb;
$$;

-- Permissões -------------------------------------------------------------------------------------

revoke execute on function
  sheepdesk_org.require_project(uuid, uuid),
  sheepdesk_org.require_standards(uuid, uuid),
  public.sheepdesk_org_save_review_settings(uuid, uuid, text, text, text, integer),
  public.sheepdesk_org_save_rule(uuid, uuid, uuid, text, text, boolean),
  public.sheepdesk_org_delete_rule(uuid, uuid),
  public.sheepdesk_org_claim_review(uuid, uuid, bigint, boolean),
  public.sheepdesk_org_release_review(uuid, uuid, bigint),
  public.sheepdesk_org_save_pre_review(uuid, uuid, text, text, jsonb, jsonb),
  public.sheepdesk_org_review_state(uuid)
from public, anon, authenticated, service_role;

grant execute on function
  public.sheepdesk_org_save_review_settings(uuid, uuid, text, text, text, integer),
  public.sheepdesk_org_save_rule(uuid, uuid, uuid, text, text, boolean),
  public.sheepdesk_org_delete_rule(uuid, uuid),
  public.sheepdesk_org_claim_review(uuid, uuid, bigint, boolean),
  public.sheepdesk_org_release_review(uuid, uuid, bigint),
  public.sheepdesk_org_save_pre_review(uuid, uuid, text, text, jsonb, jsonb),
  public.sheepdesk_org_review_state(uuid)
to authenticated;
