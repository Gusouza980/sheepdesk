alter table public.remote_projects add column logs_enabled boolean not null default false;

-- Logs podem conter segredos: o resultado some uma hora depois, na batida do computador.
create or replace function public.heartbeat(p_machine uuid) returns boolean
language plpgsql security invoker set search_path = '' as $$
begin
  update public.commands set result = null
   where machine_id = p_machine and action = 'logs' and result is not null
     and created_at < now() - interval '1 hour';
  update public.machines set last_seen = now() where id = p_machine;
  return found;
end $$;
