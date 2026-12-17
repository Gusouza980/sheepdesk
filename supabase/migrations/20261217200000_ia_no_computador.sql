-- "Pedir à IA no computador" (Acesso total): uma conversa na pasta real do projeto, na branch
-- atual, sem jaula e com terminal, que não pede aprovação (a menos que o celular peça) e conta
-- ao celular o que está fazendo e o que mudou na pasta.
--
-- Quem decide se o modo vale é o computador (remote.json). O banco só confere que o
-- computador o oferece agora (ai_modes.direct), trava campos e guarda o relógio de cada vez.

alter table public.ai_sessions
  add column mode text not null default 'chat' check (mode in ('chat', 'direct')),
  -- Pedir aprovação ao celular antes de comandos (na conversa de antes é sempre assim).
  add column ask boolean not null default true,
  add column branch text check (char_length(branch) <= 200),
  add column summary text check (char_length(summary) <= 8000),
  add column files jsonb check (files is null or (jsonb_typeof(files) = 'array'
    and jsonb_array_length(files) <= 200 and pg_column_size(files) <= 131072)),
  add column diff text check (char_length(diff) <= 300000),
  add column last_result text check (last_result in ('done', 'failed', 'stopped')),
  add column turn integer not null default 0,
  add column turn_started_at timestamptz,
  add column turn_ended_at timestamptz;

-- Número do evento dado pelo computador: reenviar depois de uma queda não duplica.
alter table public.ai_events
  add column seq bigint check (seq > 0),
  add column code integer check (code between -1 and 1000000),
  add constraint ai_events_session_seq unique (session_id, seq);

create or replace function public.ai_sessions_guard() returns trigger
language plpgsql set search_path = '' as $$
declare
  allowed text[];
begin
  if tg_op = 'INSERT' then
    if new.mode = 'direct' then
      if not public.ai_mode_offered(new.project_id, new.machine_id, 'direct') then
        raise exception 'este computador não oferece a IA no computador agora';
      end if;
    elsif not public.ai_mode_offered(new.project_id, new.machine_id, 'session') then
      raise exception 'este computador não oferece conversa com a IA agora';
    end if;
    if (select count(*) from public.ai_sessions
         where owner_id = new.owner_id and created_at > now() - interval '24 hours') >= 40 then
      raise exception 'limite de 40 conversas com a IA por dia';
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
    new.branch := null;
    new.summary := null;
    new.files := null;
    new.diff := null;
    new.last_result := null;
    new.turn := 0;
    new.turn_started_at := null;
    new.turn_ended_at := null;
    new.created_at := now();
    new.expires_at := now() + interval '5 minutes';
    new.updated_at := now();
    return new;
  end if;

  if (new.machine_id, new.owner_id, new.project_id, new.prompt, new.mode, new.ask, new.created_at, new.expires_at)
     is distinct from
     (old.machine_id, old.owner_id, old.project_id, old.prompt, old.mode, old.ask, old.created_at, old.expires_at) then
    raise exception 'uma conversa não pode ser alterada depois de criada';
  end if;
  new.updated_at := now();
  -- O relógio de cada vez é sempre o do servidor.
  new.turn := old.turn;
  new.turn_started_at := old.turn_started_at;
  new.turn_ended_at := old.turn_ended_at;
  if new.status <> old.status then
    allowed := case old.status
      when 'pending' then array['running', 'cancelled', 'expired']
      when 'running' then array['idle', 'ended', 'failed', 'cancelled']
      when 'idle' then array['running', 'ended', 'failed', 'cancelled']
      else array[]::text[] end;
    if not (new.status = any (allowed)) then
      raise exception 'mudança de estado não permitida: % para %', old.status, new.status;
    end if;
    if new.status = 'running' then
      new.turn := old.turn + 1;
      new.turn_started_at := now();
      new.turn_ended_at := null;
    elsif old.status = 'running' then
      new.turn_ended_at := now();
    end if;
  end if;
  if old.status not in ('pending', 'running', 'idle')
     and (new.interrupt_requested and not old.interrupt_requested or new.end_requested and not old.end_requested) then
    raise exception 'esta conversa já terminou';
  end if;
  return new;
end $$;

create or replace function public.ai_events_guard() returns trigger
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
  if (new.session_id, new.machine_id, new.owner_id, new.kind, new.text, new.seq, new.code, new.created_at)
     is distinct from (old.session_id, old.machine_id, old.owner_id, old.kind, old.text, old.seq, old.code, old.created_at)
     or (old.handled and not new.handled) then
    raise exception 'um evento não pode ser alterado';
  end if;
  return new;
end $$;

revoke execute on function public.ai_sessions_guard(), public.ai_events_guard() from public, anon, authenticated;

-- Limpeza na batida: saída de comandos some em 1 hora; o resto (diffs e resumos inclusive), em 1 dia.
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
  update public.machines set last_seen = now() where id = p_machine;
  return found;
end $$;
