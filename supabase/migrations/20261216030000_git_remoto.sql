-- Branch, commits pendentes e se há alterações locais. Nulo enquanto o Git não estiver liberado.
alter table public.remote_projects add column git jsonb;

alter table public.commands drop constraint commands_action_check;
alter table public.commands add constraint commands_action_check
  check (action in ('up', 'down', 'restart_service', 'logs', 'git_pull', 'git_pull_up'));
