-- Branch de partida da tarefa de IA, e a lista de branches que o computador oferece ao celular.
alter table public.ai_tasks add column base_branch text check (char_length(base_branch) <= 200);
alter table public.remote_projects add column ai_info jsonb;

create or replace function public.ai_tasks_guard() returns trigger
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

  if (new.machine_id, new.owner_id, new.project_id, new.prompt, new.base_branch, new.created_at, new.expires_at)
     is distinct from
     (old.machine_id, old.owner_id, old.project_id, old.prompt, old.base_branch, old.created_at, old.expires_at) then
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
  if new.request is distinct from old.request and new.request is not null and old.status <> 'review' then
    raise exception 'só dá para pedir algo depois que a IA terminar';
  end if;
  return new;
end $$;
