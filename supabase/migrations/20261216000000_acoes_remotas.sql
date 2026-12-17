-- Ações remotas: computadores, projetos liberados e a fila de pedidos.

create table public.machines (
  id uuid primary key default gen_random_uuid(),
  owner_id uuid not null default auth.uid() references auth.users (id) on delete cascade,
  name text not null check (char_length(name) between 1 and 120),
  last_seen timestamptz not null default now(),
  unique (id, owner_id)
);

create table public.remote_projects (
  id uuid primary key default gen_random_uuid(),
  machine_id uuid not null,
  owner_id uuid not null default auth.uid(),
  name text not null check (char_length(name) between 1 and 200),
  services jsonb not null default '[]'::jsonb,
  unique (id, machine_id, owner_id),
  foreign key (machine_id, owner_id) references public.machines (id, owner_id) on delete cascade
);

create table public.commands (
  id uuid primary key default gen_random_uuid(),
  machine_id uuid not null,
  owner_id uuid not null default auth.uid(),
  project_id uuid not null,
  action text not null check (action in ('up', 'down', 'restart_service', 'logs')),
  service text check (char_length(service) <= 200),
  status text not null default 'pending'
    check (status in ('pending', 'running', 'done', 'failed', 'cancelled', 'expired')),
  progress text,
  result text,
  cancel_requested boolean not null default false,
  created_at timestamptz not null default now(),
  expires_at timestamptz not null default now() + interval '2 minutes',
  -- O pedido só pode apontar para um projeto do mesmo dono e do mesmo computador.
  foreign key (project_id, machine_id, owner_id)
    references public.remote_projects (id, machine_id, owner_id) on delete cascade
);

create index on public.machines (owner_id);
create index on public.remote_projects (machine_id, owner_id);
create index on public.commands (project_id, machine_id, owner_id);
create index commands_pending on public.commands (machine_id, created_at) where status = 'pending';

-- Validade e estado inicial são do servidor; o que foi pedido não muda depois.
create function public.commands_guard() returns trigger
language plpgsql set search_path = '' as $$
begin
  if tg_op = 'INSERT' then
    new.status := 'pending';
    new.progress := null;
    new.result := null;
    new.cancel_requested := false;
    new.created_at := now();
    new.expires_at := now() + interval '2 minutes';
  elsif (new.machine_id, new.owner_id, new.project_id, new.action, new.service, new.created_at, new.expires_at)
        is distinct from
        (old.machine_id, old.owner_id, old.project_id, old.action, old.service, old.created_at, old.expires_at) then
    raise exception 'um pedido não pode ser alterado depois de criado';
  elsif old.status in ('done', 'failed', 'cancelled', 'expired') and new.status <> old.status then
    raise exception 'um pedido encerrado não pode ser reaberto';
  elsif old.status = 'running' and new.status = 'pending' then
    raise exception 'um pedido em execução não volta para a fila';
  end if;
  return new;
end $$;

create trigger commands_guard before insert or update on public.commands
for each row execute function public.commands_guard();

alter table public.machines enable row level security;
alter table public.remote_projects enable row level security;
alter table public.commands enable row level security;

create policy machines_owner on public.machines for all to authenticated
  using ((select auth.uid()) = owner_id) with check ((select auth.uid()) = owner_id);
create policy remote_projects_owner on public.remote_projects for all to authenticated
  using ((select auth.uid()) = owner_id) with check ((select auth.uid()) = owner_id);
create policy commands_owner on public.commands for all to authenticated
  using ((select auth.uid()) = owner_id) with check ((select auth.uid()) = owner_id);

revoke all on public.machines, public.remote_projects, public.commands from anon, authenticated;
grant select, insert, update, delete on public.machines, public.remote_projects, public.commands to authenticated;

-- O computador diz que está vivo, com o relógio do servidor.
create function public.heartbeat(p_machine uuid) returns boolean
language sql security invoker set search_path = '' as $$
  with touched as (
    update public.machines set last_seen = now() where id = p_machine returning 1
  )
  select exists (select 1 from touched);
$$;

-- Entrega no máximo um pedido válido ao computador, marcando-o como em execução.
create function public.claim_command(p_machine uuid) returns setof public.commands
language plpgsql security invoker set search_path = '' as $$
begin
  update public.commands set status = 'expired'
   where machine_id = p_machine and status = 'pending' and expires_at <= now();
  return query
    update public.commands c set status = 'running'
     where c.id = (
       select id from public.commands
        where machine_id = p_machine and status = 'pending' and expires_at > now()
        order by created_at
        for update skip locked
        limit 1)
    returning c.*;
end $$;

revoke execute on function public.heartbeat(uuid), public.claim_command(uuid) from public, anon;
grant execute on function public.heartbeat(uuid), public.claim_command(uuid) to authenticated;
