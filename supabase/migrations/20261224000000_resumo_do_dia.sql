-- Resumo do dia no celular.
--
-- Uma linha por computador: o celular pede (`request_digest`), o computador monta o resumo com o
-- que as permissões de cada projeto liberam e grava aqui. O último fica legível com o computador
-- desligado, por até 24 horas. Desligar uma permissão no computador apaga a linha na hora.
--
-- O aviso das manhãs usa os aparelhos que já recebem avisos, com uma preferência nova ('resumo').

create table public.daily_digests (
  machine_id uuid primary key,
  owner_id uuid not null default auth.uid() references auth.users (id) on delete cascade,
  -- Quando o celular pediu um resumo novo, e quando o computador respondeu (horários do servidor).
  requested_at timestamptz,
  generated_at timestamptz,
  content jsonb check (content is null or (jsonb_typeof(content) = 'object' and octet_length(content::text) <= 400000)),
  error text check (char_length(error) <= 500),
  updated_at timestamptz not null default now(),
  -- Só um computador do próprio dono; sair da conta no computador apaga o resumo junto.
  foreign key (machine_id, owner_id) references public.machines (id, owner_id) on delete cascade
);

create index on public.daily_digests (owner_id);

-- Os horários são sempre os do servidor: o relógio do computador e o do celular podem divergir.
create function public.daily_digests_guard() returns trigger
language plpgsql set search_path = '' as $$
begin
  if tg_op = 'UPDATE' and (new.machine_id, new.owner_id) is distinct from (old.machine_id, old.owner_id) then
    raise exception 'o resumo não muda de computador';
  end if;
  if new.requested_at is not null and (tg_op = 'INSERT' or new.requested_at is distinct from old.requested_at) then
    new.requested_at := now();
  end if;
  if new.generated_at is not null and (tg_op = 'INSERT' or new.generated_at is distinct from old.generated_at) then
    new.generated_at := now();
  end if;
  new.updated_at := now();
  return new;
end $$;

create trigger daily_digests_guard before insert or update on public.daily_digests
for each row execute function public.daily_digests_guard();

alter table public.daily_digests enable row level security;
create policy daily_digests_owner on public.daily_digests for all to authenticated
  using ((select auth.uid()) = owner_id) with check ((select auth.uid()) = owner_id);
create policy daily_digests_mfa on public.daily_digests as restrictive for all to authenticated
  using ((select public.sheepdesk_mfa_ok())) with check ((select public.sheepdesk_mfa_ok()));
revoke all on public.daily_digests from anon, authenticated;
grant select, insert, update, delete on public.daily_digests to authenticated;
revoke execute on function public.daily_digests_guard() from public, anon, authenticated;

-- "Atualizar" no celular. Um pedido ainda sem resposta não é refeito por 20 segundos.
create function public.request_digest(p_machine uuid) returns timestamptz
language sql security invoker set search_path = '' as $$
  insert into public.daily_digests as d (machine_id, requested_at) values (p_machine, now())
  on conflict (machine_id) do update set requested_at = case
    when d.requested_at > now() - interval '20 seconds' and (d.generated_at is null or d.generated_at < d.requested_at)
    then d.requested_at else now() end
  returning requested_at;
$$;

revoke execute on function public.request_digest(uuid) from public, anon;
grant execute on function public.request_digest(uuid) to authenticated;

-- A preferência nova dos avisos.
create or replace function public.push_prefs_ok(p jsonb) returns boolean
language sql immutable security invoker set search_path = '' as $$
  select jsonb_typeof(p) = 'object'
     and octet_length(p::text) <= 512
     and not exists (
       select 1 from jsonb_each(p) e
        where e.key not in ('ia', 'aprovacao', 'pr_revisao', 'acesso_total', 'resumo')
           or jsonb_typeof(e.value) <> 'boolean');
$$;

-- A batida também apaga o resumo com mais de 24 horas.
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
  delete from public.daily_digests
   where machine_id = p_machine and updated_at < now() - interval '24 hours';
  update public.machines set last_seen = now() where id = p_machine;
  return found;
end $$;

create or replace function public.sheepdesk_schema_version() returns integer
language sql stable security invoker set search_path = '' as $$
  select 13;
$$;
