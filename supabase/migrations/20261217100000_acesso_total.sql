-- Acesso total (degraus 2, 3 e 4 da IA pelo celular).
--
-- Quem decide o que é permitido é o computador, a partir da configuração local dele.
-- O banco só guarda o que o computador oferece (ai_modes, para o celular montar a tela)
-- e trava estados e campos, como defesa extra.

-- O que o computador oferece agora. Nulo com o Acesso total desligado.
alter table public.remote_projects add column ai_modes jsonb;

-- "Parar tudo" pelo celular: o computador confere a cada ciclo.
alter table public.machines add column stop_requested_at timestamptz;

create function public.machines_guard() returns trigger
language plpgsql set search_path = '' as $$
begin
  -- O horário do pedido de parada é sempre o do servidor.
  if tg_op = 'INSERT' then
    new.stop_requested_at := null;
  elsif new.stop_requested_at is distinct from old.stop_requested_at then
    new.stop_requested_at := now();
  end if;
  return new;
end $$;

create trigger machines_guard before insert or update on public.machines
for each row execute function public.machines_guard();

-- Tarefas: onde a IA trabalha (cópia ou pasta real) e se pode rodar comandos.
alter table public.ai_tasks add column mode text not null default 'copy' check (mode in ('copy', 'folder'));
alter table public.ai_tasks add column commands boolean not null default false;
alter table public.ai_tasks drop constraint ai_tasks_request_check;
alter table public.ai_tasks add constraint ai_tasks_request_check
  check (request in ('open_pr', 'discard', 'followup', 'keep'));

-- Sessões completas: uma conversa com o Claude Code na pasta do projeto.
create table public.ai_sessions (
  id uuid primary key default gen_random_uuid(),
  machine_id uuid not null,
  owner_id uuid not null default auth.uid(),
  project_id uuid not null,
  prompt text not null check (char_length(prompt) between 1 and 4000),
  status text not null default 'pending'
    check (status in ('pending', 'running', 'idle', 'ended', 'failed', 'cancelled', 'expired')),
  jailed boolean,
  progress text check (char_length(progress) <= 400),
  error text check (char_length(error) <= 2000),
  interrupt_requested boolean not null default false,
  end_requested boolean not null default false,
  created_at timestamptz not null default now(),
  expires_at timestamptz not null default now() + interval '5 minutes',
  updated_at timestamptz not null default now(),
  unique (id, machine_id, owner_id),
  foreign key (project_id, machine_id, owner_id)
    references public.remote_projects (id, machine_id, owner_id) on delete cascade
);

create index on public.ai_sessions (project_id, machine_id, owner_id);
create index ai_sessions_pending on public.ai_sessions (machine_id, created_at) where status = 'pending';
create unique index ai_sessions_one_open_per_project on public.ai_sessions (project_id)
  where status in ('pending', 'running', 'idle');

-- O que acontece na conversa: mensagens do celular, texto da IA, ferramentas e saídas.
create table public.ai_events (
  id bigint generated always as identity primary key,
  session_id uuid not null,
  machine_id uuid not null,
  owner_id uuid not null default auth.uid(),
  kind text not null check (kind in ('user', 'assistant', 'tool', 'output', 'status', 'error')),
  text text not null check (char_length(text) between 1 and 8000),
  handled boolean not null default false,
  created_at timestamptz not null default now(),
  foreign key (session_id, machine_id, owner_id)
    references public.ai_sessions (id, machine_id, owner_id) on delete cascade
);

create index on public.ai_events (session_id, machine_id, owner_id);
create index ai_events_by_session on public.ai_events (session_id, id);

-- Pedidos de permissão: o computador cria, o celular responde uma vez, antes do prazo.
create table public.ai_approvals (
  id uuid primary key default gen_random_uuid(),
  machine_id uuid not null,
  owner_id uuid not null default auth.uid(),
  project_id uuid not null,
  task_id uuid references public.ai_tasks (id) on delete cascade,
  session_id uuid references public.ai_sessions (id) on delete cascade,
  tool text not null check (char_length(tool) between 1 and 100),
  summary text not null check (char_length(summary) between 1 and 4000),
  status text not null default 'pending'
    check (status in ('pending', 'approved', 'denied', 'expired', 'cancelled')),
  remember boolean not null default false,
  created_at timestamptz not null default now(),
  expires_at timestamptz not null default now() + interval '5 minutes',
  decided_at timestamptz,
  check (num_nonnulls(task_id, session_id) = 1),
  foreign key (project_id, machine_id, owner_id)
    references public.remote_projects (id, machine_id, owner_id) on delete cascade
);

create index on public.ai_approvals (project_id, machine_id, owner_id);
create index on public.ai_approvals (task_id);
create index on public.ai_approvals (session_id);
create index ai_approvals_pending on public.ai_approvals (machine_id) where status = 'pending';

-- O projeto oferece este modo agora? (O computador confere de novo antes de executar.)
create function public.ai_mode_offered(p_project uuid, p_machine uuid, p_mode text) returns boolean
language sql stable security invoker set search_path = '' as $$
  select exists (
    select 1 from public.remote_projects
     where id = p_project and machine_id = p_machine and ai_enabled and ai_modes is not null
       and coalesce((ai_modes ->> p_mode)::boolean, false)
       and (ai_modes ->> 'until' is null or (ai_modes ->> 'until')::timestamptz > now()));
$$;

revoke execute on function public.ai_mode_offered(uuid, uuid, text) from public, anon;
grant execute on function public.ai_mode_offered(uuid, uuid, text) to authenticated;

-- Uma IA viva por projeto, somando tarefas e sessões. A trava serializa inserções simultâneas.
create function public.ai_live_elsewhere(p_project uuid, p_table text) returns boolean
language plpgsql security invoker set search_path = '' as $$
begin
  perform pg_advisory_xact_lock(hashtextextended('ai-live:' || p_project::text, 0));
  update public.ai_tasks set status = 'expired'
   where project_id = p_project and status = 'pending' and expires_at <= now();
  update public.ai_sessions set status = 'expired'
   where project_id = p_project and status = 'pending' and expires_at <= now();
  if p_table = 'ai_tasks' then
    return exists (select 1 from public.ai_sessions
                    where project_id = p_project and status in ('pending', 'running', 'idle'));
  end if;
  return exists (select 1 from public.ai_tasks
                  where project_id = p_project and status in ('pending', 'running', 'review', 'finishing'));
end $$;

revoke execute on function public.ai_live_elsewhere(uuid, text) from public, anon;
grant execute on function public.ai_live_elsewhere(uuid, text) to authenticated;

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
    new.cancel_requested := false;
    new.created_at := now();
    new.expires_at := now() + interval '5 minutes';
    new.updated_at := now();
    return new;
  end if;

  if (new.machine_id, new.owner_id, new.project_id, new.prompt, new.base_branch, new.mode, new.commands, new.created_at, new.expires_at)
     is distinct from
     (old.machine_id, old.owner_id, old.project_id, old.prompt, old.base_branch, old.mode, old.commands, old.created_at, old.expires_at) then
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
  -- Na pasta real não há PR; na cópia não há "manter".
  if new.request is distinct from old.request
     and ((new.request = 'open_pr' and new.mode <> 'copy') or (new.request = 'keep' and new.mode <> 'folder')) then
    raise exception 'pedido não combina com o modo da tarefa';
  end if;
  return new;
end $$;

create function public.ai_sessions_guard() returns trigger
language plpgsql set search_path = '' as $$
declare
  allowed text[];
begin
  if tg_op = 'INSERT' then
    if not public.ai_mode_offered(new.project_id, new.machine_id, 'session') then
      raise exception 'este computador não oferece conversa com a IA agora';
    end if;
    if (select count(*) from public.ai_sessions
         where owner_id = new.owner_id and created_at > now() - interval '24 hours') >= 20 then
      raise exception 'limite de 20 conversas com a IA por dia';
    end if;
    if public.ai_live_elsewhere(new.project_id, 'ai_sessions') then
      raise exception 'já existe uma tarefa de IA aberta neste projeto' using errcode = '23505';
    end if;
    new.status := 'pending';
    new.jailed := null;
    new.progress := null;
    new.error := null;
    new.interrupt_requested := false;
    new.end_requested := false;
    new.created_at := now();
    new.expires_at := now() + interval '5 minutes';
    new.updated_at := now();
    return new;
  end if;

  if (new.machine_id, new.owner_id, new.project_id, new.prompt, new.created_at, new.expires_at)
     is distinct from
     (old.machine_id, old.owner_id, old.project_id, old.prompt, old.created_at, old.expires_at) then
    raise exception 'uma conversa não pode ser alterada depois de criada';
  end if;
  new.updated_at := now();
  if new.status <> old.status then
    allowed := case old.status
      when 'pending' then array['running', 'cancelled', 'expired']
      when 'running' then array['idle', 'ended', 'failed', 'cancelled']
      when 'idle' then array['running', 'ended', 'failed', 'cancelled']
      else array[]::text[] end;
    if not (new.status = any (allowed)) then
      raise exception 'mudança de estado não permitida: % para %', old.status, new.status;
    end if;
  end if;
  if old.status not in ('pending', 'running', 'idle')
     and (new.interrupt_requested and not old.interrupt_requested or new.end_requested and not old.end_requested) then
    raise exception 'esta conversa já terminou';
  end if;
  return new;
end $$;

create trigger ai_sessions_guard before insert or update on public.ai_sessions
for each row execute function public.ai_sessions_guard();

create function public.ai_events_guard() returns trigger
language plpgsql set search_path = '' as $$
begin
  if tg_op = 'INSERT' then
    if new.kind = 'user' then
      if not exists (select 1 from public.ai_sessions
                      where id = new.session_id and status in ('pending', 'running', 'idle')) then
        raise exception 'esta conversa já terminou';
      end if;
      if (select count(*) from public.ai_events where session_id = new.session_id and kind = 'user') >= 200 then
        raise exception 'limite de 200 mensagens por conversa';
      end if;
    end if;
    if (select count(*) from public.ai_events where session_id = new.session_id) >= 5000 then
      raise exception 'limite de eventos da conversa';
    end if;
    new.handled := false;
    new.created_at := now();
    return new;
  end if;
  -- Depois de criado, só dá para marcar como lido pelo computador.
  if (new.session_id, new.machine_id, new.owner_id, new.kind, new.text, new.created_at)
     is distinct from (old.session_id, old.machine_id, old.owner_id, old.kind, old.text, old.created_at)
     or (old.handled and not new.handled) then
    raise exception 'um evento não pode ser alterado';
  end if;
  return new;
end $$;

create trigger ai_events_guard before insert or update on public.ai_events
for each row execute function public.ai_events_guard();

create function public.ai_approvals_guard() returns trigger
language plpgsql set search_path = '' as $$
begin
  if tg_op = 'INSERT' then
    new.status := 'pending';
    new.remember := false;
    new.created_at := now();
    new.expires_at := now() + interval '5 minutes';
    new.decided_at := null;
    return new;
  end if;
  if (new.machine_id, new.owner_id, new.project_id, new.task_id, new.session_id, new.tool, new.summary, new.created_at, new.expires_at)
     is distinct from
     (old.machine_id, old.owner_id, old.project_id, old.task_id, old.session_id, old.tool, old.summary, old.created_at, old.expires_at) then
    raise exception 'um pedido de permissão não pode ser alterado';
  end if;
  if new.status <> old.status then
    -- A primeira resposta vale; depois do prazo, só o computador encerra (como expirado).
    if old.status <> 'pending' then
      raise exception 'este pedido já foi respondido';
    end if;
    if new.status in ('approved', 'denied') and now() >= old.expires_at then
      raise exception 'este pedido expirou';
    end if;
    new.decided_at := now();
  elsif new.remember is distinct from old.remember or new.decided_at is distinct from old.decided_at then
    raise exception 'um pedido de permissão não pode ser alterado';
  end if;
  if new.remember and new.status <> 'approved' then
    raise exception 'só dá para lembrar uma aprovação';
  end if;
  return new;
end $$;

create trigger ai_approvals_guard before insert or update on public.ai_approvals
for each row execute function public.ai_approvals_guard();

alter table public.ai_sessions enable row level security;
alter table public.ai_events enable row level security;
alter table public.ai_approvals enable row level security;

create policy ai_sessions_owner on public.ai_sessions for all to authenticated
  using ((select auth.uid()) = owner_id) with check ((select auth.uid()) = owner_id);
create policy ai_events_owner on public.ai_events for all to authenticated
  using ((select auth.uid()) = owner_id) with check ((select auth.uid()) = owner_id);
create policy ai_approvals_owner on public.ai_approvals for all to authenticated
  using ((select auth.uid()) = owner_id) with check ((select auth.uid()) = owner_id);

revoke all on public.ai_sessions, public.ai_events, public.ai_approvals from anon, authenticated;
grant select, insert, update, delete on public.ai_sessions, public.ai_events, public.ai_approvals to authenticated;

-- Entrega ao computador uma conversa nova.
create function public.claim_ai_session(p_machine uuid) returns setof public.ai_sessions
language plpgsql security invoker set search_path = '' as $$
begin
  update public.ai_sessions set status = 'expired'
   where machine_id = p_machine and status = 'pending' and expires_at <= now();
  return query
    update public.ai_sessions s set status = 'running'
     where s.id = (
       select id from public.ai_sessions
        where machine_id = p_machine and status = 'pending' and expires_at > now()
        order by created_at
        for update skip locked
        limit 1)
    returning s.*;
end $$;

revoke execute on function public.claim_ai_session(uuid) from public, anon;
grant execute on function public.claim_ai_session(uuid) to authenticated;

revoke execute on function public.machines_guard(), public.ai_sessions_guard(), public.ai_events_guard(),
  public.ai_approvals_guard() from public, anon, authenticated;

-- Limpeza na batida: saída de comandos some em 1 hora; o resto, em 1 dia.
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
  delete from public.ai_sessions
   where machine_id = p_machine and created_at < now() - interval '24 hours'
     and status in ('ended', 'failed', 'cancelled', 'expired');
  update public.machines set last_seen = now() where id = p_machine;
  return found;
end $$;
