-- Execuções e trabalhos no celular.
--
-- O celular vê a execução das fases (fase, tarefas, consumo) e os trabalhos do projeto, pede a revisão
-- por outra IA, abre o PR e pode parar uma execução. Começar uma execução não existe aqui: isso só se
-- faz no computador, porque o ralph trabalha com acesso total a ele.
--
-- O andamento chega em `work_info`, na batida. O resto são pedidos em `pr_requests`, com uma chave
-- própria (`work_enabled`), desligada por padrão e que exige os PRs liberados.

alter table public.remote_projects
  add column work_enabled boolean not null default false,
  add column work_info jsonb check (work_info is null or (jsonb_typeof(work_info) = 'object' and octet_length(work_info::text) <= 4096));

alter table public.pr_requests drop constraint pr_requests_kind_check;
alter table public.pr_requests add constraint pr_requests_kind_check
  check (kind in ('list', 'detail', 'diff', 'review', 'tasks', 'comment', 'project_tasks', 'task_create', 'task_move',
                  'works', 'work', 'work_diff', 'work_review', 'work_ship', 'run_stop'));

create function public.work_id_ok(p jsonb) returns boolean
language sql immutable security invoker set search_path = '' as $$
  select coalesce(jsonb_typeof(p -> 'id') = 'string' and (p ->> 'id') ~ '^[A-Za-z0-9_-]{1,100}$', false);
$$;
revoke execute on function public.work_id_ok(jsonb) from public, anon;
grant execute on function public.work_id_ok(jsonb) to authenticated;

create or replace function public.pr_params_ok(p_kind text, p jsonb) returns boolean
language sql immutable security invoker set search_path = '' as $$
  select coalesce(case p_kind
    when 'list' then true
    when 'project_tasks' then true
    when 'works' then true
    when 'run_stop' then jsonb_typeof(p -> 'run') = 'number' and (p ->> 'run') ~ '^[0-9]{1,15}$' and (p ->> 'run')::bigint >= 1
    when 'work' then public.work_id_ok(p)
    when 'work_review' then public.work_id_ok(p)
    when 'work_diff' then public.work_id_ok(p)
      and jsonb_typeof(p -> 'path') = 'string' and char_length(p ->> 'path') between 1 and 1000
    when 'work_ship' then public.work_id_ok(p)
      and jsonb_typeof(p -> 'token') = 'string' and (p ->> 'token') ~ '^[0-9a-f]{16,128}$'
      and jsonb_typeof(p -> 'title') = 'string' and char_length(p ->> 'title') <= 200
      and jsonb_typeof(p -> 'body') = 'string' and char_length(p ->> 'body') <= 60000
      and jsonb_typeof(p -> 'draft') = 'boolean' and jsonb_typeof(p -> 'leave_out') = 'boolean'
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
    if new.kind in ('works', 'work', 'work_diff', 'work_review', 'work_ship', 'run_stop') and not exists (
         select 1 from public.remote_projects
          where id = new.project_id and machine_id = new.machine_id and pr_enabled and work_enabled) then
      raise exception 'acompanhar trabalhos pelo celular não está liberado para este projeto';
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
    if new.kind = 'work_review' then
      if exists (select 1 from public.pr_requests
                  where project_id = new.project_id and kind = 'work_review' and status in ('pending', 'running')) then
        raise exception 'já existe uma revisão em andamento neste projeto' using errcode = '23505';
      end if;
      if (select count(*) from public.pr_requests
           where owner_id = new.owner_id and kind = 'work_review' and created_at > now() - interval '24 hours') >= 10 then
        raise exception 'limite de 10 revisões de trabalho pelo celular por dia';
      end if;
    elsif new.kind = 'work_ship' then
      if exists (select 1 from public.pr_requests
                  where project_id = new.project_id and kind = 'work_ship' and status in ('pending', 'running')) then
        raise exception 'já existe um envio em andamento neste projeto' using errcode = '23505';
      end if;
      if (select count(*) from public.pr_requests
           where owner_id = new.owner_id and kind = 'work_ship' and created_at > now() - interval '24 hours') >= 30 then
        raise exception 'limite de 30 envios de trabalho pelo celular por dia';
      end if;
    elsif new.kind = 'review' then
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

-- A preferência nova dos avisos.
create or replace function public.push_prefs_ok(p jsonb) returns boolean
language sql immutable security invoker set search_path = '' as $$
  select jsonb_typeof(p) = 'object'
     and octet_length(p::text) <= 512
     and not exists (
       select 1 from jsonb_each(p) e
        where e.key not in ('ia', 'aprovacao', 'pr_revisao', 'acesso_total', 'resumo', 'execucao')
           or jsonb_typeof(e.value) <> 'boolean');
$$;

-- O diff de um trabalho também some em uma hora.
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
   where machine_id = p_machine and kind in ('diff', 'work_diff') and result is not null
     and created_at < now() - interval '1 hour';
  delete from public.pr_requests
   where machine_id = p_machine and created_at < now() - interval '24 hours';
  delete from public.daily_digests
   where machine_id = p_machine and updated_at < now() - interval '24 hours';
  update public.machines set last_seen = now() where id = p_machine;
  return found;
end $$;

create or replace function public.sheepdesk_schema_version() returns integer
language sql stable security invoker set search_path = '' as $$
  select 14;
$$;
