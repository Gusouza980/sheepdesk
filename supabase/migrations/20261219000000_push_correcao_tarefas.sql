-- Avisos no celular (Web Push), "Corrigir com IA" num PR e criar/mover tarefas pelo celular.
--
-- 1. Avisos: o computador gera o par de chaves VAPID, guarda a privada só nele e publica aqui a
--    pública (push_config). O celular grava a assinatura dele (push_subscriptions). Quem envia é o
--    computador, direto ao serviço de push; nenhuma chave privada passa por este banco.
-- 2. Corrigir com IA: uma tarefa de IA (ai_tasks) com `pr_fix` (número do PR, fontes e uma
--    instrução opcional). Sempre na cópia, sem comandos, sem escolher branch: o computador monta o
--    prompt e parte da branch do PR. Pedido novo `push_fix` (enviar a correção ao PR).
-- 3. Tarefas: pedidos `task_create` e `task_move` em pr_requests, só com a chave nova do projeto
--    (`tasks_enabled`, desligada por padrão) e com limite por hora.
--
-- Como sempre, o computador confere tudo de novo antes de executar.

-- ---------------------------------------------------------------------------------- 1. Avisos

create table public.push_config (
  user_id uuid primary key default auth.uid() references auth.users (id) on delete cascade,
  -- O computador que envia os avisos (o último que ligou "Avisos no celular").
  machine_id uuid not null,
  vapid_public_key text not null check (vapid_public_key ~ '^B[A-Za-z0-9_-]{86}$'),
  updated_at timestamptz not null default now(),
  -- Só um computador do próprio dono; sair da conta no computador apaga a chave junto.
  foreign key (machine_id, user_id) references public.machines (id, owner_id) on delete cascade
);

create index on public.push_config (machine_id);

create function public.push_prefs_ok(p jsonb) returns boolean
language sql immutable security invoker set search_path = '' as $$
  select jsonb_typeof(p) = 'object'
     and octet_length(p::text) <= 512
     and not exists (
       select 1 from jsonb_each(p) e
        where e.key not in ('ia', 'aprovacao', 'pr_revisao', 'acesso_total')
           or jsonb_typeof(e.value) <> 'boolean');
$$;

create table public.push_subscriptions (
  id uuid primary key default gen_random_uuid(),
  user_id uuid not null default auth.uid() references auth.users (id) on delete cascade,
  endpoint text not null check (char_length(endpoint) between 20 and 1000 and endpoint ~ '^https://[^\s]+$'),
  p256dh text not null check (p256dh ~ '^B[A-Za-z0-9_-]{86}$'),
  auth text not null check (auth ~ '^[A-Za-z0-9_-]{22}$'),
  -- A chave pública VAPID com que a assinatura foi feita: o computador só envia às dele.
  server_key text not null check (server_key ~ '^B[A-Za-z0-9_-]{86}$'),
  label text check (char_length(label) <= 80),
  prefs jsonb not null default '{}'::jsonb check (public.push_prefs_ok(prefs)),
  -- "Enviar teste" pedido pelo celular (horário do servidor) e atendido pelo computador.
  test_requested_at timestamptz,
  tested_at timestamptz,
  created_at timestamptz not null default now(),
  last_ok_at timestamptz,
  updated_at timestamptz not null default now(),
  unique (user_id, endpoint)
);

create index push_subscriptions_user on public.push_subscriptions (user_id);

create function public.push_subscriptions_guard() returns trigger
language plpgsql set search_path = '' as $$
begin
  if tg_op = 'INSERT' then
    perform pg_advisory_xact_lock(hashtextextended('push-subs:' || new.user_id::text, 0));
    if (select count(*) from public.push_subscriptions where user_id = new.user_id) >= 10 then
      raise exception 'limite de 10 aparelhos com avisos; desative um antes';
    end if;
    new.created_at := now();
    new.updated_at := now();
    new.last_ok_at := null;
    new.tested_at := null;
    new.test_requested_at := null;
    return new;
  end if;
  -- O endereço e as chaves não mudam: para trocar, apaga e cria de novo.
  if (new.user_id, new.endpoint, new.p256dh, new.auth, new.server_key, new.created_at)
     is distinct from (old.user_id, old.endpoint, old.p256dh, old.auth, old.server_key, old.created_at) then
    raise exception 'a assinatura não pode ser alterada; crie outra';
  end if;
  new.updated_at := now();
  -- Pedido de teste: o horário é sempre o do servidor e no máximo um a cada 30 segundos.
  if new.test_requested_at is distinct from old.test_requested_at then
    if new.test_requested_at is null then
      raise exception 'o pedido de teste não pode ser apagado';
    end if;
    if old.test_requested_at is not null and old.test_requested_at > now() - interval '30 seconds' then
      raise exception 'espere 30 segundos entre um teste e outro';
    end if;
    new.test_requested_at := now();
  end if;
  if new.tested_at is distinct from old.tested_at and new.tested_at is not null then
    new.tested_at := now();
  end if;
  if new.last_ok_at is distinct from old.last_ok_at and new.last_ok_at is not null then
    new.last_ok_at := now();
  end if;
  return new;
end $$;

create trigger push_subscriptions_guard before insert or update on public.push_subscriptions
for each row execute function public.push_subscriptions_guard();

create function public.push_config_guard() returns trigger
language plpgsql set search_path = '' as $$
begin
  new.updated_at := now();
  return new;
end $$;

create trigger push_config_guard before insert or update on public.push_config
for each row execute function public.push_config_guard();

alter table public.push_config enable row level security;
alter table public.push_subscriptions enable row level security;
create policy push_config_owner on public.push_config for all to authenticated
  using ((select auth.uid()) = user_id) with check ((select auth.uid()) = user_id);
create policy push_subscriptions_owner on public.push_subscriptions for all to authenticated
  using ((select auth.uid()) = user_id) with check ((select auth.uid()) = user_id);
revoke all on public.push_config, public.push_subscriptions from anon, authenticated;
grant select, insert, update, delete on public.push_config, public.push_subscriptions to authenticated;
revoke execute on function public.push_subscriptions_guard(), public.push_config_guard() from public, anon, authenticated;
revoke execute on function public.push_prefs_ok(jsonb) from public, anon;
grant execute on function public.push_prefs_ok(jsonb) to authenticated;

-- ---------------------------------------------------------------------------------- 3. Tarefas

alter table public.remote_projects add column tasks_enabled boolean not null default false;

alter table public.pr_requests drop constraint pr_requests_kind_check;
alter table public.pr_requests add constraint pr_requests_kind_check
  check (kind in ('list', 'detail', 'diff', 'review', 'tasks', 'comment', 'project_tasks', 'task_create', 'task_move'));

create or replace function public.pr_params_ok(p_kind text, p jsonb) returns boolean
language sql immutable security invoker set search_path = '' as $$
  select coalesce(case p_kind
    when 'list' then true
    when 'project_tasks' then true
    when 'task_create' then
      jsonb_typeof(p -> 'title') = 'string' and char_length(btrim(p ->> 'title')) between 1 and 200
      and (p -> 'notes' is null or (jsonb_typeof(p -> 'notes') = 'string' and char_length(p ->> 'notes') <= 4000))
      and (p -> 'priority' is null or jsonb_typeof(p -> 'priority') = 'null'
           or (p ->> 'priority') in ('urgente', 'alto', 'medio', 'baixo'))
      and (p -> 'column' is null or (jsonb_typeof(p -> 'column') = 'number' and (p ->> 'column') in ('0', '1', '2', '3')))
      and (p -> 'due' is null or jsonb_typeof(p -> 'due') = 'null'
           or (jsonb_typeof(p -> 'due') = 'string' and (p ->> 'due') ~ '^\d{4}-\d{2}-\d{2}$'))
    when 'task_move' then
      jsonb_typeof(p -> 'id') = 'number' and (p ->> 'id') ~ '^[0-9]{1,15}$' and (p ->> 'id')::bigint >= 1
      and jsonb_typeof(p -> 'column') = 'number' and (p ->> 'column') in ('0', '1', '2', '3')
    else jsonb_typeof(p -> 'number') = 'number'
      and (p ->> 'number') ~ '^[0-9]{1,10}$'
      and (p ->> 'number')::bigint between 1 and 2147483647
      and case p_kind
        when 'detail' then true
        when 'review' then true
        when 'diff' then jsonb_typeof(p -> 'path') = 'string' and char_length(p ->> 'path') between 1 and 1000
        when 'tasks' then jsonb_typeof(p -> 'indexes') = 'array' and jsonb_array_length(p -> 'indexes') between 1 and 200
        when 'comment' then jsonb_typeof(p -> 'indexes') = 'array' and jsonb_array_length(p -> 'indexes') between 1 and 200
          and jsonb_typeof(p -> 'body') = 'string' and char_length(btrim(p ->> 'body')) between 1 and 60000
          and (p -> 'repeat' is null or jsonb_typeof(p -> 'repeat') = 'boolean')
        else false end
  end, false);
$$;

create or replace function public.pr_requests_guard() returns trigger
language plpgsql set search_path = '' as $$
declare
  allowed text[];
begin
  if tg_op = 'INSERT' then
    if not exists (select 1 from public.remote_projects
                    where id = new.project_id and machine_id = new.machine_id and pr_enabled) then
      raise exception 'PRs pelo celular não estão liberados para este projeto';
    end if;
    if new.kind in ('task_create', 'task_move') and not exists (
         select 1 from public.remote_projects
          where id = new.project_id and machine_id = new.machine_id and pr_enabled and tasks_enabled) then
      raise exception 'criar e mover tarefas pelo celular não está liberado para este projeto';
    end if;
    if not public.pr_params_ok(new.kind, new.params) then
      raise exception 'pedido inválido';
    end if;
    perform pg_advisory_xact_lock(hashtextextended('pr-requests:' || new.owner_id::text, 0));
    update public.pr_requests set status = 'expired'
     where project_id = new.project_id and status = 'pending' and expires_at <= now();
    if (select count(*) from public.pr_requests
         where owner_id = new.owner_id and created_at > now() - interval '1 hour') >= 600 then
      raise exception 'limite de 600 pedidos de PR por hora';
    end if;
    if (select count(*) from public.pr_requests
         where project_id = new.project_id and status = 'pending') >= 20 then
      raise exception 'há pedidos demais na fila deste projeto; espere o computador responder';
    end if;
    if new.kind = 'review' then
      if exists (select 1 from public.pr_requests
                  where project_id = new.project_id and kind = 'review' and status in ('pending', 'running')) then
        raise exception 'já existe um code review em andamento neste projeto' using errcode = '23505';
      end if;
      if (select count(*) from public.pr_requests
           where owner_id = new.owner_id and kind = 'review' and created_at > now() - interval '24 hours') >= 10 then
        raise exception 'limite de 10 code reviews pelo celular por dia';
      end if;
    elsif new.kind = 'comment' then
      if exists (select 1 from public.pr_requests
                  where owner_id = new.owner_id and kind = 'comment' and created_at > now() - interval '10 seconds') then
        raise exception 'espere 10 segundos entre um comentário e outro';
      end if;
      if (select count(*) from public.pr_requests
           where owner_id = new.owner_id and kind = 'comment' and created_at > now() - interval '24 hours') >= 50 then
        raise exception 'limite de 50 comentários no PR pelo celular por dia';
      end if;
    elsif new.kind = 'task_create' then
      if (select count(*) from public.pr_requests
           where owner_id = new.owner_id and kind = 'task_create' and created_at > now() - interval '1 hour') >= 30 then
        raise exception 'limite de 30 tarefas criadas pelo celular por hora';
      end if;
    elsif new.kind = 'task_move' then
      if (select count(*) from public.pr_requests
           where owner_id = new.owner_id and kind = 'task_move' and created_at > now() - interval '1 hour') >= 120 then
        raise exception 'limite de 120 tarefas movidas pelo celular por hora';
      end if;
    end if;
    new.status := 'pending';
    new.progress := null;
    new.result := null;
    new.error := null;
    new.cancel_requested := false;
    new.created_at := now();
    new.expires_at := now() + interval '5 minutes';
    new.started_at := null;
    new.finished_at := null;
    new.updated_at := now();
    return new;
  end if;

  if (new.machine_id, new.owner_id, new.project_id, new.kind, new.params, new.created_at, new.expires_at)
     is distinct from
     (old.machine_id, old.owner_id, old.project_id, old.kind, old.params, old.created_at, old.expires_at) then
    raise exception 'um pedido não pode ser alterado depois de criado';
  end if;
  new.updated_at := now();
  new.started_at := old.started_at;
  new.finished_at := old.finished_at;
  if new.status <> old.status then
    allowed := case old.status
      when 'pending' then array['running', 'cancelled', 'expired']
      when 'running' then array['done', 'failed', 'cancelled']
      else array[]::text[] end;
    if not (new.status = any (allowed)) then
      raise exception 'mudança de estado não permitida: % para %', old.status, new.status;
    end if;
    if new.status = 'running' then
      new.started_at := now();
    elsif new.status in ('done', 'failed', 'cancelled', 'expired') then
      new.finished_at := now();
    end if;
  end if;
  if new.result is distinct from old.result and new.result is not null
     and not (old.status = 'running' and new.status = 'done') then
    raise exception 'a resposta só pode ser gravada ao terminar o pedido';
  end if;
  if new.progress is distinct from old.progress and new.progress is not null and new.status <> 'running' then
    raise exception 'andamento só enquanto o pedido roda';
  end if;
  if old.cancel_requested and not new.cancel_requested then
    raise exception 'o pedido de cancelamento não pode ser desfeito';
  end if;
  if new.cancel_requested and not old.cancel_requested and old.status not in ('pending', 'running') then
    raise exception 'este pedido já terminou';
  end if;
  return new;
end $$;

-- ---------------------------------------------------------------------------------- 2. Corrigir com IA

alter table public.ai_tasks
  -- O que o celular pediu: { number, ci, findings: [índices], note }. Imutável.
  add column pr_fix jsonb,
  -- O que o computador conta sobre a correção (repositório, branch do PR, commits, arquivos).
  add column fix_info jsonb check (fix_info is null or (jsonb_typeof(fix_info) = 'object' and octet_length(fix_info::text) <= 4096));

alter table public.ai_tasks drop constraint ai_tasks_request_check;
alter table public.ai_tasks add constraint ai_tasks_request_check
  check (request in ('open_pr', 'discard', 'followup', 'keep', 'push_fix'));

create function public.ai_fix_ok(p jsonb) returns boolean
language sql immutable security invoker set search_path = '' as $$
  select coalesce(
    jsonb_typeof(p) = 'object'
    and octet_length(p::text) <= 8192
    and not exists (select 1 from jsonb_object_keys(p) k where k not in ('number', 'ci', 'findings', 'note'))
    and jsonb_typeof(p -> 'number') = 'number'
    and (p ->> 'number') ~ '^[0-9]{1,10}$'
    and (p ->> 'number')::bigint between 1 and 2147483647
    and jsonb_typeof(p -> 'ci') = 'boolean'
    and jsonb_typeof(p -> 'findings') = 'array'
    and jsonb_array_length(p -> 'findings') <= 50
    and not exists (select 1 from jsonb_array_elements(p -> 'findings') f
                     where jsonb_typeof(f) <> 'number' or f::text !~ '^[0-9]{1,4}$')
    and (p -> 'note' is null or (jsonb_typeof(p -> 'note') = 'string' and char_length(p ->> 'note') <= 2000))
    and ((p ->> 'ci')::boolean or jsonb_array_length(p -> 'findings') > 0),
  false);
$$;

revoke execute on function public.ai_fix_ok(jsonb) from public, anon;
grant execute on function public.ai_fix_ok(jsonb) to authenticated;

create or replace function public.ai_tasks_guard() returns trigger
language plpgsql set search_path = '' as $$
declare
  allowed text[];
begin
  if tg_op = 'INSERT' then
    if not exists (select 1 from public.remote_projects
                    where id = new.project_id and machine_id = new.machine_id and ai_enabled) then
      raise exception 'a IA não está liberada para este projeto';
    end if;
    if new.pr_fix is not null then
      -- Correção de PR: sempre na cópia isolada, sem comandos, partindo da branch do PR.
      if not public.ai_fix_ok(new.pr_fix) then
        raise exception 'pedido de correção inválido';
      end if;
      if not exists (select 1 from public.remote_projects
                      where id = new.project_id and machine_id = new.machine_id and ai_enabled and pr_enabled) then
        raise exception 'PRs pelo celular não estão liberados para este projeto';
      end if;
      if new.mode <> 'copy' or new.commands or new.base_branch is not null then
        raise exception 'a correção de PR só roda na cópia isolada';
      end if;
      if (select count(*) from public.ai_tasks
           where owner_id = new.owner_id and pr_fix is not null and created_at > now() - interval '24 hours') >= 10 then
        raise exception 'limite de 10 correções de PR por dia';
      end if;
      new.prompt := 'Corrigir o PR #' || (new.pr_fix ->> 'number');
    end if;
    if new.mode = 'folder' and not public.ai_mode_offered(new.project_id, new.machine_id, 'folder') then
      raise exception 'este computador não oferece a IA na pasta do projeto agora';
    end if;
    if new.commands and not public.ai_mode_offered(new.project_id, new.machine_id, 'commands') then
      raise exception 'este computador não oferece comandos para a IA agora';
    end if;
    if (select count(*) from public.ai_tasks
         where owner_id = new.owner_id and created_at > now() - interval '24 hours') >= 20 then
      raise exception 'limite de 20 tarefas de IA por dia';
    end if;
    if public.ai_live_elsewhere(new.project_id, 'ai_tasks') then
      raise exception 'já existe uma conversa com a IA aberta neste projeto' using errcode = '23505';
    end if;
    new.status := 'pending';
    new.request := null;
    new.followup := null;
    new.turn := 1;
    new.progress := null;
    new.summary := null;
    new.files := null;
    new.diff := null;
    new.branch := null;
    new.pr_url := null;
    new.error := null;
    new.fix_info := null;
    new.cancel_requested := false;
    new.created_at := now();
    new.expires_at := now() + interval '5 minutes';
    new.updated_at := now();
    return new;
  end if;

  if (new.machine_id, new.owner_id, new.project_id, new.prompt, new.base_branch, new.mode, new.commands, new.pr_fix, new.created_at, new.expires_at)
     is distinct from
     (old.machine_id, old.owner_id, old.project_id, old.prompt, old.base_branch, old.mode, old.commands, old.pr_fix, old.created_at, old.expires_at) then
    raise exception 'uma tarefa não pode ser alterada depois de criada';
  end if;
  new.updated_at := now();
  if new.status <> old.status then
    allowed := case old.status
      when 'pending' then array['running', 'cancelled', 'expired']
      when 'running' then array['review', 'failed', 'cancelled']
      when 'review' then array['finishing']
      when 'finishing' then array['review', 'running', 'done', 'discarded', 'failed']
      else array[]::text[] end;
    if not (new.status = any (allowed)) then
      raise exception 'mudança de estado não permitida: % para %', old.status, new.status;
    end if;
  end if;
  if new.request is distinct from old.request and new.request is not null and old.status <> 'review' then
    raise exception 'só dá para pedir algo depois que a IA terminar';
  end if;
  -- Na pasta real não há PR; na cópia não há "manter"; a correção de PR é enviada ao PR, não vira PR novo.
  if new.request is distinct from old.request
     and ((new.request = 'open_pr' and (new.mode <> 'copy' or new.pr_fix is not null))
          or (new.request = 'keep' and new.mode <> 'folder')
          or (new.request = 'push_fix' and new.pr_fix is null)) then
    raise exception 'pedido não combina com o modo da tarefa';
  end if;
  return new;
end $$;
