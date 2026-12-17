-- PRs, code review e tarefas pelo celular.
--
-- O celular grava um pedido (listar PRs, abrir um PR, o diff de um arquivo, rodar o review,
-- criar tarefas, comentar no PR ou ler as tarefas). O computador pega, confere tudo de novo
-- localmente, executa e grava a resposta. O token do GitHub/GitLab e a IA nunca saem dele.
--
-- Quem decide se o projeto aceita é o computador (remote.json). O banco só confere que o
-- computador oferece agora (pr_enabled), força o estado inicial, trava campos e transições,
-- e limita: um review vivo por projeto, 10 reviews e 50 comentários por dia, um comentário a
-- cada 10 segundos. Respostas: diff some em 1 hora, o resto em 24 horas (na batida).

alter table public.remote_projects
  add column pr_enabled boolean not null default false,
  -- Só contagens para o cartão do projeto (PRs abertos, pedem revisão, tarefas por coluna).
  add column pr_info jsonb check (pr_info is null or (jsonb_typeof(pr_info) = 'object' and octet_length(pr_info::text) <= 4096));

create table public.pr_requests (
  id uuid primary key default gen_random_uuid(),
  machine_id uuid not null,
  owner_id uuid not null default auth.uid(),
  project_id uuid not null,
  kind text not null check (kind in ('list', 'detail', 'diff', 'review', 'tasks', 'comment', 'project_tasks')),
  params jsonb not null default '{}'::jsonb
    check (jsonb_typeof(params) = 'object' and octet_length(params::text) <= 262144),
  status text not null default 'pending'
    check (status in ('pending', 'running', 'done', 'failed', 'cancelled', 'expired')),
  progress text check (char_length(progress) <= 400),
  result jsonb check (result is null or octet_length(result::text) <= 1500000),
  error text check (char_length(error) <= 2000),
  cancel_requested boolean not null default false,
  created_at timestamptz not null default now(),
  expires_at timestamptz not null default now() + interval '5 minutes',
  started_at timestamptz,
  finished_at timestamptz,
  updated_at timestamptz not null default now(),
  foreign key (project_id, machine_id, owner_id)
    references public.remote_projects (id, machine_id, owner_id) on delete cascade
);

create index on public.pr_requests (project_id, machine_id, owner_id);
create index pr_requests_owner_recent on public.pr_requests (owner_id, kind, created_at);
create index pr_requests_pending on public.pr_requests (machine_id, created_at) where status = 'pending';
create index pr_requests_machine_created on public.pr_requests (machine_id, created_at);
-- Um review vivo por projeto, mesmo com dois toques ou dois aparelhos.
create unique index pr_requests_one_review on public.pr_requests (project_id)
  where kind = 'review' and status in ('pending', 'running');

-- Parâmetros de cada tipo: o computador confere de novo, aqui só barra o que é obviamente errado.
create function public.pr_params_ok(p_kind text, p jsonb) returns boolean
language sql immutable security invoker set search_path = '' as $$
  select coalesce(case p_kind
    when 'list' then true
    when 'project_tasks' then true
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

create function public.pr_requests_guard() returns trigger
language plpgsql set search_path = '' as $$
declare
  allowed text[];
begin
  if tg_op = 'INSERT' then
    if not exists (select 1 from public.remote_projects
                    where id = new.project_id and machine_id = new.machine_id and pr_enabled) then
      raise exception 'PRs pelo celular não estão liberados para este projeto';
    end if;
    if not public.pr_params_ok(new.kind, new.params) then
      raise exception 'pedido inválido';
    end if;
    -- Uma trava por dono: dois aparelhos ao mesmo tempo não passam dos limites.
    perform pg_advisory_xact_lock(hashtextextended('pr-requests:' || new.owner_id::text, 0));
    -- Pedidos que o computador nunca viu não contam nem travam o próximo.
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
  -- Os horários são sempre os do servidor.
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
  -- A resposta só chega junto com o "pronto"; depois, só pode ser apagada (limpeza).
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

create trigger pr_requests_guard before insert or update on public.pr_requests
for each row execute function public.pr_requests_guard();

alter table public.pr_requests enable row level security;
create policy pr_requests_owner on public.pr_requests for all to authenticated
  using ((select auth.uid()) = owner_id) with check ((select auth.uid()) = owner_id);
revoke all on public.pr_requests from anon, authenticated;
grant select, insert, update, delete on public.pr_requests to authenticated;

-- Entrega ao computador no máximo um pedido válido, marcando-o como em execução.
create function public.claim_pr_request(p_machine uuid) returns setof public.pr_requests
language plpgsql security invoker set search_path = '' as $$
begin
  update public.pr_requests set status = 'expired'
   where machine_id = p_machine and status = 'pending' and expires_at <= now();
  return query
    update public.pr_requests r set status = 'running'
     where r.id = (
       select id from public.pr_requests
        where machine_id = p_machine and status = 'pending' and expires_at > now()
        order by created_at
        for update skip locked
        limit 1)
    returning r.*;
end $$;

revoke execute on function public.pr_requests_guard() from public, anon, authenticated;
-- O gatilho roda com o papel de quem grava: a conferência dos parâmetros precisa estar ao alcance dele.
revoke execute on function public.claim_pr_request(uuid), public.pr_params_ok(text, jsonb) from public, anon;
grant execute on function public.claim_pr_request(uuid), public.pr_params_ok(text, jsonb) to authenticated;

-- Limpeza na batida: o diff some em 1 hora; os pedidos (com lista, review, texto do comentário
-- e descrição dos PRs) em 1 dia. O resto continua como na migração anterior.
create or replace function public.heartbeat(p_machine uuid) returns boolean
language plpgsql security invoker set search_path = '' as $$
begin
  update public.commands set result = null
   where machine_id = p_machine and action = 'logs' and result is not null
     and created_at < now() - interval '1 hour';
  delete from public.ai_tasks
   where machine_id = p_machine and created_at < now() - interval '24 hours'
     and status in ('done', 'failed', 'cancelled', 'expired', 'discarded');
  update public.ai_tasks set diff = null, summary = null, files = null
   where machine_id = p_machine and created_at < now() - interval '24 hours';
  delete from public.ai_events
   where machine_id = p_machine and kind = 'output' and created_at < now() - interval '1 hour';
  delete from public.ai_events
   where machine_id = p_machine and created_at < now() - interval '24 hours';
  delete from public.ai_approvals
   where machine_id = p_machine and created_at < now() - interval '24 hours';
  update public.ai_sessions set diff = null, summary = null, files = null
   where machine_id = p_machine and created_at < now() - interval '24 hours'
     and (diff is not null or summary is not null or files is not null);
  delete from public.ai_sessions
   where machine_id = p_machine and created_at < now() - interval '24 hours'
     and status in ('ended', 'failed', 'cancelled', 'expired');
  update public.pr_requests set result = null
   where machine_id = p_machine and kind = 'diff' and result is not null
     and created_at < now() - interval '1 hour';
  delete from public.pr_requests
   where machine_id = p_machine and created_at < now() - interval '24 hours';
  update public.machines set last_seen = now() where id = p_machine;
  return found;
end $$;
