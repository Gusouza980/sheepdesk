-- Verificação em duas etapas (o MFA do Supabase Auth).
--
-- Conta com um fator VERIFICADO só acessa dados do SheepDesk numa sessão aal2 (senha + código).
-- Conta sem fator continua como antes. A exigência mora aqui, e não nas telas: quem tem só a
-- senha fala direto com a API. O fator é lido a cada consulta, então uma sessão aal1 antiga
-- deixa de valer no instante em que ele é verificado, mesmo com o token ainda no prazo.
--
-- Como cobre tudo: cada tabela ganha uma política RESTRITIVA (soma-se à do dono com "e"), e todas
-- as funções do SheepDesk que leem ou gravam são `security invoker`, ou seja, passam por elas.
-- Tabela nova precisa da própria política `<tabela>_mfa`; um teste do app confere isso.

-- A regra não pode ser instalada pela metade: se o fator não puder ser lido, para aqui.
do $$
begin
  if to_regclass('auth.mfa_factors') is null then
    raise exception 'O Auth deste projeto não tem verificação em duas etapas (falta auth.mfa_factors). Nada foi alterado.';
  end if;
end $$;

-- Verdadeiro se esta sessão pode usar os dados; senão, recusa com um código que o app reconhece.
-- `security definer`: quem está logado não lê auth.mfa_factors. Só olha a conta de quem chamou.
-- `row_security = off`: se um dia o RLS passar a esconder os fatores deste dono, dá erro (fecha)
-- em vez de parecer que não há fator (abriria).
create function public.sheepdesk_mfa_ok() returns boolean
language plpgsql stable security definer set search_path = '' set row_security = off as $$
begin
  if (select auth.uid()) is null then
    return false;
  end if;
  if coalesce((select auth.jwt()) ->> 'aal', '') = 'aal2' then
    return true;
  end if;
  if exists (select 1 from auth.mfa_factors f where f.user_id = (select auth.uid()) and f.status = 'verified') then
    raise exception using errcode = 'PT403',
      message = 'Esta conta usa verificação em duas etapas: entre de novo com o código do autenticador.';
  end if;
  return true;
end $$;

revoke execute on function public.sheepdesk_mfa_ok() from public, anon;
grant execute on function public.sheepdesk_mfa_ok() to authenticated;

-- Confere agora que o dono da função lê os fatores (senão, tudo seria recusado depois).
do $$
begin
  set local row_security = off;
  perform 1 from auth.mfa_factors limit 1;
  set local row_security = on;
end $$;

create policy machines_mfa on public.machines as restrictive for all to authenticated
  using ((select public.sheepdesk_mfa_ok())) with check ((select public.sheepdesk_mfa_ok()));
create policy remote_projects_mfa on public.remote_projects as restrictive for all to authenticated
  using ((select public.sheepdesk_mfa_ok())) with check ((select public.sheepdesk_mfa_ok()));
create policy commands_mfa on public.commands as restrictive for all to authenticated
  using ((select public.sheepdesk_mfa_ok())) with check ((select public.sheepdesk_mfa_ok()));
create policy ai_tasks_mfa on public.ai_tasks as restrictive for all to authenticated
  using ((select public.sheepdesk_mfa_ok())) with check ((select public.sheepdesk_mfa_ok()));
create policy ai_sessions_mfa on public.ai_sessions as restrictive for all to authenticated
  using ((select public.sheepdesk_mfa_ok())) with check ((select public.sheepdesk_mfa_ok()));
create policy ai_events_mfa on public.ai_events as restrictive for all to authenticated
  using ((select public.sheepdesk_mfa_ok())) with check ((select public.sheepdesk_mfa_ok()));
create policy ai_approvals_mfa on public.ai_approvals as restrictive for all to authenticated
  using ((select public.sheepdesk_mfa_ok())) with check ((select public.sheepdesk_mfa_ok()));
create policy pr_requests_mfa on public.pr_requests as restrictive for all to authenticated
  using ((select public.sheepdesk_mfa_ok())) with check ((select public.sheepdesk_mfa_ok()));
create policy push_config_mfa on public.push_config as restrictive for all to authenticated
  using ((select public.sheepdesk_mfa_ok())) with check ((select public.sheepdesk_mfa_ok()));
create policy push_subscriptions_mfa on public.push_subscriptions as restrictive for all to authenticated
  using ((select public.sheepdesk_mfa_ok())) with check ((select public.sheepdesk_mfa_ok()));

create or replace function public.sheepdesk_schema_version() returns integer
language sql stable security invoker set search_path = '' as $$
  select 12;
$$;
