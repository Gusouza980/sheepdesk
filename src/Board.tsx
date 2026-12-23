import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState } from "react";
import { SEVERITY_NAMES } from "./ai";
import { api, GitBranch, Project, Task } from "./api";
import { IconCalendar, IconCheck, IconClock, IconGitBranch, IconGitHub, IconPause, IconPlay, IconPlus, IconSparkles, IconTrash } from "./Icons";
import IssuesModal from "./IssuesModal";

export const COLUMNS = ["A fazer", "Em andamento", "Em revisão", "Concluído"];

export const elapsed = (t: Task) =>
  t.seconds + (t.running_since ? Math.max(0, Math.floor(Date.now() / 1000) - t.running_since) : 0);

export function clock(total: number) {
  const two = (n: number) => String(n).padStart(2, "0");
  return `${two(Math.floor(total / 3600))}:${two(Math.floor(total / 60) % 60)}:${two(total % 60)}`;
}

function todayIso() {
  const now = new Date();
  const two = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
}

function formatDate(iso: string) {
  const parts = iso.split("-");
  if (parts.length !== 3) return iso;
  return `${parts[2]}/${parts[1]}/${parts[0]}`;
}

function dueState(dueDate: string, status: number): { cls: string; label: string } {
  if (status < 3) {
    const today = todayIso();
    if (dueDate < today) {
      const [, m, d] = dueDate.split("-");
      return { cls: "due-overdue", label: `Atrasada · ${d}/${m}` };
    }
    if (dueDate === today) return { cls: "due-today", label: "Hoje" };
  }
  return { cls: "due-ok", label: formatDate(dueDate) };
}

/** Tarefas de todos os projetos; redesenha a cada segundo enquanto há cronômetro. */
export function useTasks(onError: (message: string) => void) {
  const [tasks, setTasks] = useState<Task[]>([]);
  const [, setTick] = useState(0);
  const running = tasks.find((t) => t.running_since);

  const reload = useCallback(async () => {
    try {
      setTasks(await api.listTasks());
    } catch (e) {
      onError(String(e));
    }
  }, [onError]);

  useEffect(() => {
    reload();
  }, [reload]);

  // Tarefas criadas ou movidas pelo celular aparecem sem precisar reabrir o quadro.
  useEffect(() => {
    const off = listen("tasks-changed", () => void reload());
    return () => void off.then((stop) => stop());
  }, [reload]);

  useEffect(() => {
    if (!running) return;
    const timer = setInterval(() => setTick((n) => n + 1), 1000);
    return () => clearInterval(timer);
  }, [running?.id]);

  /** Executa uma alteração e recarrega a lista. */
  const change = useCallback(
    async (work: () => Promise<unknown>) => {
      try {
        await work();
      } catch (e) {
        onError(String(e));
      }
      await reload();
    },
    [reload, onError],
  );

  return { tasks, running, reload, change };
}

type Props = {
  projects: Project[];
  /** Definido no quadro de um projeto; ausente no quadro geral. */
  project?: Project;
  /** Tarefa a abrir ao entrar. */
  initialTask?: number;
  onInitialOpened?: () => void;
  store: ReturnType<typeof useTasks>;
  /** Chamado quando o quadro cria ou troca de branch. */
  onGit: () => void;
  openSettings?: () => void;
  onStartWithAi?: (task: Task) => void;
};

export default function Board({ projects, project, initialTask, onInitialOpened, store, onGit, openSettings, onStartWithAi }: Props) {
  const [branching, setBranching] = useState<number | null>(null);
  const [issuesOpen, setIssuesOpen] = useState(false);
  const [title, setTitle] = useState("");
  const [dueDate, setDueDate] = useState("");
  const [creating, setCreating] = useState(false);
  const [filter, setFilter] = useState<number | 0>(0);
  const [target, setTarget] = useState<number | 0>(0);
  const [editing, setEditing] = useState<number | null>(initialTask ?? null);
  useEffect(() => {
    if (initialTask) onInitialOpened?.();
  }, []);
  const [dragging, setDragging] = useState<number | null>(null);

  const scope = project?.id ?? filter;
  const shown = store.tasks.filter((t) => !scope || t.project_id === scope);
  const destination = project?.id ?? (filter || target || projects[0]?.id);
  const nameOf = (id: number) => projects.find((p) => p.id === id)?.name ?? "—";
  const edited = store.tasks.find((t) => t.id === editing);
  const starting = store.tasks.find((t) => t.id === branching);
  const hasGit = (id: number) => !!projects.find((p) => p.id === id)?.branch;
  const currentBranch = (id: number) => projects.find((p) => p.id === id)?.branch;

  const move = (id: number, status: number, before: number | null = null) =>
    store.change(() => api.moveTask(id, status, before));

  function drop(e: React.DragEvent, status: number, before: number | null) {
    e.preventDefault();
    e.stopPropagation();
    if (dragging !== null) move(dragging, status, before);
    setDragging(null);
  }

  if (!projects.length) return <div className="empty muted">Cadastre um projeto para criar tarefas.</div>;

  return (
    <>
      <form
        className="toolbar-card"
        onSubmit={(e) => {
          e.preventDefault();
          if (!title.trim() || !destination) return;
          store.change(async () => {
            await api.addTask(destination, title, "", dueDate || null);
            setTitle("");
            setDueDate("");
          });
        }}
      >
        <input
          aria-label="Nova tarefa"
          className="grow"
          placeholder={`Nova tarefa em ${nameOf(destination)}...`}
          value={title}
          onChange={(e) => setTitle(e.target.value)}
        />
        <input
          type="date"
          aria-label="Prazo da nova tarefa"
          title="Prazo (opcional)"
          value={dueDate}
          onChange={(e) => setDueDate(e.target.value)}
        />
        {!project && (
          <>
            {!filter && (
              <select aria-label="Projeto da nova tarefa" value={destination} onChange={(e) => setTarget(Number(e.target.value))}>
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </select>
            )}
            <select aria-label="Filtrar por projeto" value={filter} onChange={(e) => setFilter(Number(e.target.value))}>
              <option value={0}>Todos os projetos</option>
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  Só {p.name}
                </option>
              ))}
            </select>
          </>
        )}
        <button className="primary" disabled={!title.trim()}>
          <IconPlus size={14} />
          Adicionar
        </button>
        <button
          type="button"
          title="Criar tarefa com descrição e prazo"
          onClick={() => setCreating(true)}
        >
          Detalhes...
        </button>
        {destination > 0 && (
          <button
            type="button"
            title={`Importar issues abertas do GitHub em ${nameOf(destination)}`}
            onClick={() => setIssuesOpen(true)}
          >
            <IconGitHub size={14} />
            Importar Issues
          </button>
        )}
        <span className="pill">
          <IconClock size={12} className="ok" />
          <span className="mono">{clock(shown.reduce((sum, t) => sum + elapsed(t), 0))}</span>
        </span>
      </form>

      <div className="board">
        {COLUMNS.map((column, status) => {
          const list = shown.filter((t) => t.status === status);
          return (
            <section key={column} className="column" data-col={status} onDragOver={(e) => e.preventDefault()} onDrop={(e) => drop(e, status, null)}>
              <div className="row">
                <strong className="grow">{column}</strong>
                <span className="section-count">{list.length}</span>
              </div>
              {list.map((t) => {
                const due = t.due_date ? dueState(t.due_date, t.status) : null;
                return (
                  <article
                    key={t.id}
                    className={"task" + (t.running_since ? " running" : "")}
                    draggable
                    onDragStart={(e) => {
                      e.dataTransfer.setData("text/plain", String(t.id));
                      setDragging(t.id);
                    }}
                    onDragEnd={() => setDragging(null)}
                    onDragOver={(e) => e.preventDefault()}
                    onDrop={(e) => drop(e, status, t.id)}
                  >
                    <button className="title" title="Editar" onClick={() => setEditing(t.id)}>
                      {t.title}
                    </button>
                    {t.notes.trim() && <div className="task-desc muted small">{t.notes}</div>}
                    <div className="row">
                      {t.priority && <span className={"pill sev " + t.priority}>{SEVERITY_NAMES[t.priority]}</span>}
                      {t.origin === "celular" && <span className="pill">pelo celular</span>}
                      {due && (
                        <span className={"due-pill " + due.cls} title={`Prazo: ${formatDate(t.due_date!)}`}>
                          <IconCalendar size={11} />
                          {due.label}
                        </span>
                      )}
                    </div>
                    <div className="row small muted">
                      <span className="grow wrap">
                        {[project ? "" : nameOf(t.project_id), t.completed_at && new Date(t.completed_at * 1000).toLocaleDateString("pt-BR")]
                          .filter(Boolean)
                          .join(" · ")}
                      </span>
                      <span className={"mono" + (t.running_since ? " ok" : "")}>{clock(elapsed(t))}</span>
                    </div>
                    {t.branch ? (
                      <div className="row small">
                        <button
                          className="branch mono grow"
                          title={currentBranch(t.project_id) === t.branch ? "Você está nesta branch" : "Mudar para esta branch"}
                          disabled={currentBranch(t.project_id) === t.branch}
                          onClick={async () => {
                            await store.change(() => api.gitSwitch(t.project_id, t.branch!, false));
                            onGit();
                          }}
                        >
                          <IconGitBranch size={12} /> {t.branch}
                        </button>
                        {t.commits.length > 0 && <span className="muted">{t.commits.length} commit(s)</span>}
                      </div>
                    ) : (
                      status < 3 &&
                      hasGit(t.project_id) && (
                        <button className="branch" onClick={() => setBranching(t.id)}>
                          <IconGitBranch size={12} /> Iniciar com branch
                        </button>
                      )
                    )}
                    <div className="row actions">
                      {t.running_since ? (
                        <button className="pause grow" onClick={() => store.change(api.stopTimer)}>
                          <IconPause size={13} />
                          Pausar
                        </button>
                      ) : (
                        <button className="grow" onClick={() => store.change(() => api.startTimer(t.id))}>
                          <IconPlay size={13} />
                          Cronometrar
                        </button>
                      )}
                      <button aria-label="Mover para a coluna anterior" disabled={status === 0} onClick={() => move(t.id, status - 1)}>
                        ←
                      </button>
                      {status < 3 && (
                        <>
                          <button aria-label="Mover para a próxima coluna" onClick={() => move(t.id, status + 1)}>
                            →
                          </button>
                          {onStartWithAi && hasGit(t.project_id) && (
                            <button
                              type="button"
                              className="pick"
                              title="Iniciar tarefa com agente de IA em worktree isolado"
                              onClick={() => {
                                if (!t.running_since) void store.change(() => api.startTimer(t.id));
                                onStartWithAi(t);
                              }}
                            >
                              <IconSparkles size={13} />
                            </button>
                          )}
                          <button className="start" aria-label="Concluir" title="Concluir" onClick={() => move(t.id, 3)}>
                            <IconCheck size={14} />
                          </button>
                        </>
                      )}
                    </div>
                  </article>
                );
              })}
            </section>
          );
        })}
      </div>

      {creating && (
        <CreateTask
          projects={projects}
          fixedProject={project}
          initialProjectId={destination}
          initialTitle={title}
          initialDueDate={dueDate}
          store={store}
          close={(created) => {
            setCreating(false);
            if (created) {
              setTitle("");
              setDueDate("");
            }
          }}
        />
      )}

      {edited && <EditTask key={edited.id} task={edited} projects={projects} store={store} close={() => setEditing(null)} />}

      {starting && <StartBranch key={starting.id} task={starting} store={store} onGit={onGit} close={() => setBranching(null)} />}

      {issuesOpen && destination > 0 && (
        <IssuesModal
          projectId={destination}
          projectName={nameOf(destination)}
          close={() => setIssuesOpen(false)}
          openSettings={openSettings ?? (() => {})}
          onImported={(createdBranch) => {
            store.reload();
            if (createdBranch) onGit();
          }}
        />
      )}
    </>
  );
}

function CreateTask({
  projects,
  fixedProject,
  initialProjectId,
  initialTitle,
  initialDueDate,
  store,
  close,
}: {
  projects: Project[];
  fixedProject?: Project;
  initialProjectId: number;
  initialTitle: string;
  initialDueDate: string;
  store: Props["store"];
  close: (created: boolean) => void;
}) {
  const [title, setTitle] = useState(initialTitle);
  const [notes, setNotes] = useState("");
  const [dueDate, setDueDate] = useState(initialDueDate);
  const [projectId, setProjectId] = useState(fixedProject?.id ?? initialProjectId);
  const [saving, setSaving] = useState(false);

  async function save(e: React.FormEvent) {
    e.preventDefault();
    if (!title.trim() || !projectId) return;
    setSaving(true);
    await store.change(() => api.addTask(projectId, title, notes, dueDate || null));
    close(true);
  }

  return (
    <div className="overlay">
      <form className="modal" onSubmit={save} onKeyDown={(e) => e.key === "Escape" && close(false)}>
        <h2>Nova tarefa</h2>
        <label>
          Título
          <input value={title} onChange={(e) => setTitle(e.target.value)} autoFocus required placeholder="O que precisa ser feito?" />
        </label>
        <label>
          Descrição
          <textarea rows={5} value={notes} onChange={(e) => setNotes(e.target.value)} placeholder="Detalhes, critérios de aceite, links..." />
        </label>
        <div className="row">
          {!fixedProject && (
            <label className="grow">
              Projeto
              <select value={projectId} onChange={(e) => setProjectId(Number(e.target.value))}>
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </select>
            </label>
          )}
          <label className="grow">
            Prazo
            <div className="row">
              <input className="grow" type="date" value={dueDate} onChange={(e) => setDueDate(e.target.value)} />
              {dueDate && (
                <button type="button" className="ghost" onClick={() => setDueDate("")}>
                  Limpar
                </button>
              )}
            </div>
          </label>
        </div>
        <div className="row end">
          <button type="button" onClick={() => close(false)}>
            Cancelar
          </button>
          <button className="primary" disabled={saving || !title.trim()}>
            <IconPlus size={14} />
            Criar tarefa
          </button>
        </div>
      </form>
    </div>
  );
}

function EditTask({ task, projects, store, close }: { task: Task; projects: Project[]; store: Props["store"]; close: () => void }) {
  const [title, setTitle] = useState(task.title);
  const [notes, setNotes] = useState(task.notes);
  const [dueDate, setDueDate] = useState(task.due_date ?? "");
  const [projectId, setProjectId] = useState(task.project_id);
  const initial = Math.round(task.seconds / 60);
  const [minutes, setMinutes] = useState(String(initial));
  const [confirming, setConfirming] = useState(false);

  useEffect(() => {
    if (task.branch) store.change(() => api.refreshTaskCommits(task.id));
  }, [task.id]);

  async function save(e: React.FormEvent) {
    e.preventDefault();
    await store.change(async () => {
      await api.updateTask(task.id, projectId, title, notes, dueDate || null);
      // Só ajusta o tempo se o campo mudou, para não arredondar os segundos.
      if (Number(minutes) !== initial) await api.setTaskTime(task.id, Number(minutes) * 60);
    });
    close();
  }

  return (
    <div className="overlay">
      <form className="modal" onSubmit={save} onKeyDown={(e) => e.key === "Escape" && close()}>
        <h2>Tarefa</h2>
        <label>
          Título
          <input value={title} onChange={(e) => setTitle(e.target.value)} autoFocus required />
        </label>
        <label>
          Descrição / Anotações
          <textarea rows={task.priority ? 12 : 5} value={notes} onChange={(e) => setNotes(e.target.value)} />
        </label>
        <div className="row">
          <label className="grow">
            Projeto
            <select value={projectId} onChange={(e) => setProjectId(Number(e.target.value))}>
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>
          <label className="grow">
            Prazo
            <div className="row">
              <input className="grow" type="date" value={dueDate} onChange={(e) => setDueDate(e.target.value)} />
              {dueDate && (
                <button type="button" className="ghost" onClick={() => setDueDate("")}>
                  Limpar
                </button>
              )}
            </div>
          </label>
        </div>
        <label>
          {task.running_since ? "Tempo registrado em minutos (pause o cronômetro para ajustar)" : "Tempo registrado em minutos"}
          <input type="number" min={0} step={1} disabled={!!task.running_since} value={minutes} onChange={(e) => setMinutes(e.target.value)} />
        </label>
        {task.branch && (
          <div className="commits">
            <div className="muted small mono">⎇ {task.branch}</div>
            {task.commits.length ? (
              task.commits.map((c) => (
                <div key={c.hash} className="commit-item small wrap">
                  <span className="mono ok">{c.hash}</span>
                  <span>{c.subject}</span>
                </div>
              ))
            ) : (
              <div className="small muted">Nenhum commit nesta branch ainda.</div>
            )}
          </div>
        )}
        <div className="row">
          {confirming ? (
            <button
              type="button"
              className="stop"
              onClick={async () => {
                await store.change(() => api.deleteTask(task.id));
                close();
              }}
            >
              Confirmar exclusão
            </button>
          ) : (
            <button type="button" onClick={() => setConfirming(true)}>
              <IconTrash size={14} />
              Excluir
            </button>
          )}
          <span className="grow" />
          <button type="button" onClick={close}>
            Cancelar
          </button>
          <button className="primary">Salvar</button>
        </div>
      </form>
    </div>
  );
}

/** Nome sugerido: `task/12-corrige-o-login`. */
const branchName = (t: Task) => {
  const slug = t.title
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .slice(0, 40)
    .replace(/^-+|-+$/g, "");
  return `task/${t.id}${slug && "-" + slug}`;
};

function StartBranch({ task, store, onGit, close }: { task: Task; store: Props["store"]; onGit: () => void; close: () => void }) {
  const [name, setName] = useState(branchName(task));
  const [branches, setBranches] = useState<GitBranch[]>([]);
  const [base, setBase] = useState("");
  const [changes, setChanges] = useState(0);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    api.gitStatus(task.project_id).then(
      (status) => {
        setBranches(status?.branches ?? []);
        setBase(status?.branches.find((b) => b.current)?.name ?? "");
        setChanges(status?.files.length ?? 0);
      },
      (e) => setError(String(e)),
    );
  }, [task.project_id]);

  async function start(e: React.FormEvent) {
    e.preventDefault();
    setSaving(true);
    try {
      await api.startTaskBranch(task.id, name, base);
      await store.reload();
      onGit();
      close();
    } catch (err) {
      setError(String(err));
      setSaving(false);
    }
  }

  return (
    <div className="overlay">
      <form className="modal" onSubmit={start} onKeyDown={(e) => e.key === "Escape" && close()}>
        <h2>Iniciar “{task.title}”</h2>
        <label>
          Nova branch
          <input className="mono" value={name} onChange={(e) => setName(e.target.value)} autoFocus />
        </label>
        <label>
          A partir de
          <select value={base} onChange={(e) => setBase(e.target.value)}>
            {branches.map((b) => (
              <option key={b.name} value={b.name}>
                {b.name}
              </option>
            ))}
          </select>
        </label>
        {changes > 0 && <div className="small muted">{changes} alteração(ões) ainda sem commit vão junto para a nova branch.</div>}
        {!branches.length && !error && <div className="small muted">Lendo as branches... (o repositório precisa de ao menos um commit)</div>}
        {error && <pre className="error small">{error}</pre>}
        <div className="row end">
          <button type="button" onClick={close}>
            Cancelar
          </button>
          <button className="primary" disabled={saving || !base || !name.trim()}>
            <IconGitBranch size={14} />
            Criar branch e cronometrar
          </button>
        </div>
      </form>
    </div>
  );
}
