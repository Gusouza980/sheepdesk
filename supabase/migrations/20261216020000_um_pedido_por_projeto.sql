-- Um pedido aberto por projeto, mesmo com dois toques ou dois aparelhos ao mesmo tempo.
create unique index commands_one_open_per_project
  on public.commands (project_id) where status in ('pending', 'running');

-- Um pedido vencido que o computador nunca viu não pode travar os próximos.
create function public.commands_expire_stale() returns trigger
language plpgsql security invoker set search_path = '' as $$
begin
  update public.commands set status = 'expired'
   where project_id = new.project_id and status = 'pending' and expires_at <= now();
  return new;
end $$;

revoke execute on function public.commands_expire_stale() from public, anon, authenticated;

create trigger commands_expire_stale before insert on public.commands
for each row execute function public.commands_expire_stale();
