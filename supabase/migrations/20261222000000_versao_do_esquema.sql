-- Versão do esquema: o app e a PWA conferem se o banco tem tudo o que eles usam.
--
-- O número é a quantidade de migrações já aplicadas (esta é a 11ª). Cada migração nova deve
-- terminar recriando esta função com o próximo número; um teste do app confere isso.
-- Só quem entrou na conta pode ler; quem não tem essa função e tem as tabelas está na versão 10.

create or replace function public.sheepdesk_schema_version() returns integer
language sql stable security invoker set search_path = '' as $$
  select 11;
$$;

revoke execute on function public.sheepdesk_schema_version() from public, anon;
grant execute on function public.sheepdesk_schema_version() to authenticated;
