-- IA pelo celular: tarefas escritas no celular, executadas num worktree do computador.

alter table public.remote_projects add column ai_enabled boolean not null default false;

create table public.ai_tasks (
  id uuid primary key default gen_random_uuid(),
  machine_id uuid not null,
  owner_id uuid not null default auth.uid(),
  project_id uuid not null,
  prompt text not null check (char_length(prompt) between 1 and 4000),
  status text not null default 'pending'
    check (status in ('pending', 'running', 'review', 'finishing', 'done', 'failed', 'cancelled', 'expired', 'discarded')),
  -- O que o celular pede depois de ler o resultado.
  request text check (request in ('open_pr', 'discard', 'followup')),
  followup text check (char_length(followup) <= 4000),
  turn int not null default 1,
  progress text check (char_length(progress) <= 400),
  summary text check (char_length(summary) <= 8000),
  files jsonb,
  diff text check (char_length(diff) <= 300000),
  branch text check (char_length(branch) <= 200),
  pr_url text check (char_length(pr_url) <= 500),
  error text check (char_length(error) <= 2000),
  cancel_requested boolean not null default false,
  created_at timestamptz not null default now(),
  expires_at timestamptz not null default now() + interval '5 minutes',
  updated_at timestamptz not null default now(),
  foreign key (project_id, machine_id, owner_id)
    references public.remote_projects (id, machine_id, owner_id) on delete cascade
);

create index on public.ai_tasks (project_id, machine_id, owner_id);
create index ai_tasks_work on public.ai_tasks (machine_id, created_at)
  where status = 'pending' or (status = 'review' and request is not null);
-- Uma tarefa viva por projeto, mesmo com dois toques ou dois aparelhos.
create unique index ai_tasks_one_open_per_project on public.ai_tasks (project_id)
  where status in ('pending', 'running', 'review', 'finishing');

create function public.ai_tasks_guard() returns trigger
language plpgsql set search_path = '' as $$
declare
  allowed text[];
begin
  if tg_op = 'INSERT' then
    if not exists (select 1 from public.remote_projects
                    where id = new.project_id and machine_id = new.machine_id and ai_enabled) then
      raise exception 'a IA não está liberada para este projeto';
    end if;
    if (select count(*) from public.ai_tasks
         where owner_id = new.owner_id and created_at > now() - interval '24 hours') >= 20 then
      raise exception 'limite de 20 tarefas de IA por dia';
    end if;
    -- Uma tarefa que o computador nunca viu não pode travar a próxima.
    update public.ai_tasks set status = 'expired'
     where project_id = new.project_id and status = 'pending' and expires_at <= now();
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

  if (new.machine_id, new.owner_id, new.project_id, new.prompt, new.created_at, new.expires_at)
     is distinct from
     (old.machine_id, old.owner_id, old.project_id, old.prompt, old.created_at, old.expires_at) then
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
  -- Pedidos só fazem sentido enquanto se lê o resultado.
  if new.request is distinct from old.request and new.request is not null and old.status <> 'review' then
    raise exception 'só dá para pedir algo depois que a IA terminar';
  end if;
  return new;
end $$;

create trigger ai_tasks_guard before insert or update on public.ai_tasks
for each row execute function public.ai_tasks_guard();

alter table public.ai_tasks enable row level security;
create policy ai_tasks_owner on public.ai_tasks for all to authenticated
  using ((select auth.uid()) = owner_id) with check ((select auth.uid()) = owner_id);
revoke all on public.ai_tasks from anon, authenticated;
grant select, insert, update, delete on public.ai_tasks to authenticated;

-- Entrega ao computador uma tarefa nova ou um pedido sobre uma tarefa pronta.
create function public.claim_ai_task(p_machine uuid) returns setof public.ai_tasks
language plpgsql security invoker set search_path = '' as $$
declare
  picked uuid;
begin
  update public.ai_tasks set status = 'expired'
   where machine_id = p_machine and status = 'pending' and expires_at <= now();
  select id into picked from public.ai_tasks
   where machine_id = p_machine
     and ((status = 'pending' and expires_at > now()) or (status = 'review' and request is not null))
   order by created_at
   for update skip locked
   limit 1;
  if picked is null then
    return;
  end if;
  return query
    update public.ai_tasks t
       set status = case when t.status = 'pending' then 'running' else 'finishing' end
     where t.id = picked
    returning t.*;
end $$;

revoke execute on function public.claim_ai_task(uuid) from public, anon;
grant execute on function public.claim_ai_task(uuid) to authenticated;

-- O resultado (trechos do código) some depois de um dia, na batida do computador.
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
  update public.machines set last_seen = now() where id = p_machine;
  return found;
end $$;
