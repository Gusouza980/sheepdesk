import TaskImages, { imageBytes, pastedImages } from "./TaskImages";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useState } from "react";
import { SEVERITY_NAMES } from "./ai";
import { api, GitBranch, Project, Task } from "./api";
import { IconCalendar, IconCheck, IconClock, IconGitBranch, IconGitHub, IconPause, IconPlay, IconPlus, IconPullRequest, IconSparkles, IconTasks, IconTrash, IconX } from "./Icons";
import Empty from "./Empty";
import type { AiSessionView, InitialLaunch } from "./AiSessionsTab";
import IssuesModal from "./IssuesModal";
import { stageOf, taskLaunch, useTaskWorks } from "./job";
import { MOST, queueWorks, useQueue } from "./queue";
import PrepWindow, { usePrep } from "./TaskPrep";
import QueueSetup from "./QueueSetup";
import { QueueBar, QueueWindow } from "./TaskQueue";
import { openTalk } from "./talk";
import { WorkChip } from "./WorkSteps";
import { isoDate, locale, tr } from "./i18n";

const columns = () => [tr.tasks.toDo, tr.common.inProgress, tr.common.inReview, tr.tasks.done];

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

function dueState(dueDate: string, status: number): { cls: string; label: string } {
  if (status < 3) {
    const today = todayIso();
    if (dueDate < today) {
      return { cls: "due-overdue", label: tr.tasks.overdue(isoDate(dueDate, false)) };
    }
    if (dueDate === today) return { cls: "due-today", label: tr.common.today };
  }
  return { cls: "due-ok", label: isoDate(dueDate) };
}

/** Tarefas de todos os projetos; redesenha a cada segundo enquanto há cronômetro. */
export function useTasks(onError: (message: string) => void) {
  const [tasks, setTasks] = useState<Task[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [, setTick] = useState(0);
  const running = tasks.find((t) => t.running_since);

  const reload = useCallback(async () => {
    try {
      setTasks(await api.listTasks());
      setLoaded(true);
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

  return { tasks, loaded, running, reload, change };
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
  addProject?: () => void;
  openSettings?: () => void;
  onStartWithAi?: (launch: InitialLaunch) => void;
};

export default function Board({ projects, project, initialTask, onInitialOpened, store, onGit, addProject, openSettings, onStartWithAi }: Props) {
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

  const works = useTaskWorks();
  /** A conversa abre por cima do quadro; com PR ou sem conversa, o que interessa está na Central de IAs. */
  const openChip = (project: number, work: AiSessionView) =>
    work.work.talk && !["pull", "done"].includes(stageOf(work).step) ? openTalk(work.id) : onStartWithAi?.({ projectId: project, open: work.id });
  const openWork = (task: number) => {
    const work = works.get(task);
    return !!work && stageOf(work).step !== "done";
  };

  const { queue, last: lastQueue, reload: reloadQueue } = useQueue();
  const [pastOpen, setPastOpen] = useState(false);
  /** As tarefas marcadas para a fila, na ordem em que foram marcadas. `null`: não está escolhendo. */
  const [picking, setPicking] = useState<number[] | null>(null);
  const [checking, setChecking] = useState(false);
  const prep = usePrep();
  const [preparing, setPreparing] = useState(false);
  const inLine = queue?.items.filter((i) => i.state === "waiting") ?? [];
  const lineOpen = !!queue && queue.status !== "done";

  const scope = project?.id ?? filter;
  const shown = store.tasks.filter((t) => !scope || t.project_id === scope);
  const destination = project?.id ?? (filter || target || projects[0]?.id);
  const nameOf = (id: number) => projects.find((p) => p.id === id)?.name ?? "—";
  const edited = store.tasks.find((t) => t.id === editing);
  const starting = store.tasks.find((t) => t.id === branching);
  const hasGit = (id: number) => !!projects.find((p) => p.id === id)?.branch;
  const currentBranch = (id: number) => projects.find((p) => p.id === id)?.branch;
  /** Por que a tarefa não pode entrar. Vazio: pode. */
  const outOfQueue = (t: Task) => (!hasGit(t.project_id) ? tr.taskQueue.noGit : openWork(t.id) ? tr.taskQueue.hasWork : "");
  const queued = (picking ?? []).map((id) => store.tasks.find((t) => t.id === id)).filter((t): t is Task => !!t && t.status < 3 && !outOfQueue(t));

  const move = (id: number, status: number, before: number | null = null) =>
    store.change(() => api.moveTask(id, status, before));

  function drop(e: React.DragEvent, status: number, before: number | null) {
    e.preventDefault();
    e.stopPropagation();
    if (dragging !== null) move(dragging, status, before);
    setDragging(null);
  }

  if (!projects.length)
    return (
      <Empty icon={<IconTasks size={30} />} title={tr.start.tasksTitle} text={tr.start.needProject}>
        {addProject && (
          <button className="primary" onClick={addProject}>
            <IconPlus size={14} />
            {tr.app.addProject}
          </button>
        )}
      </Empty>
    );
  // Sem nenhuma tarefa (e não só escondida pelo filtro), colunas vazias não dizem nada.
  const none = store.loaded && !(project ? shown : store.tasks).length;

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
          aria-label={tr.tasks.newTask}
          className="grow new-task"
          placeholder={tr.tasks.newTaskIn(nameOf(destination))}
          value={title}
          onChange={(e) => setTitle(e.target.value)}
        />
        <input
          type="date"
          aria-label={tr.tasks.newTaskDueDate}
          title={tr.tasks.dueDateOptional}
          value={dueDate}
          onChange={(e) => setDueDate(e.target.value)}
        />
        {!project && (
          <>
            {!filter && (
              <select aria-label={tr.tasks.newTaskProject} value={destination} onChange={(e) => setTarget(Number(e.target.value))}>
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </select>
            )}
            <select aria-label={tr.common.filterByProject} value={filter} onChange={(e) => setFilter(Number(e.target.value))}>
              <option value={0}>{tr.common.allProjects}</option>
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {tr.tasks.only(p.name)}
                </option>
              ))}
            </select>
          </>
        )}
        <button className="primary" disabled={!title.trim()}>
          <IconPlus size={14} />
          {tr.common.add}
        </button>
        <button
          type="button"
          title={tr.tasks.createTaskWithDescriptionAndDue}
          onClick={() => setCreating(true)}
        >
          {tr.tasks.details}
        </button>
        {destination > 0 && (
          <button
            type="button"
            title={tr.tasks.importOpenGithubIssuesInto(nameOf(destination))}
            onClick={() => setIssuesOpen(true)}
          >
            <IconGitHub size={14} />
            {tr.tasks.importIssues}
          </button>
        )}
        {onStartWithAi && queueWorks() && !picking && prep && (
          <button type="button" title={tr.taskPrep.hint} onClick={() => setPreparing(true)}>
            {prep.running ? <span className="spinner" /> : <IconCheck size={14} />}
            {prep.running ? tr.taskPrep.running(prep.done, prep.total) : tr.taskPrep.title}
          </button>
        )}
        {onStartWithAi && queueWorks() && !picking && (
          <button type="button" title={tr.taskQueue.pickHint} onClick={() => setPicking([])}>
            <IconSparkles size={14} />
            {lineOpen ? tr.taskQueue.add : tr.taskQueue.pick}
          </button>
        )}
        {!queue && lastQueue && !picking && <button type="button" className="ghost" onClick={() => setPastOpen(true)}>{tr.taskQueue.last}</button>}
        <span className="pill">
          <IconClock size={12} className="ok" />
          <span className="mono">{clock(shown.reduce((sum, t) => sum + elapsed(t), 0))}</span>
        </span>
      </form>

      {pastOpen && !queue && lastQueue && <QueueWindow key={lastQueue.id} queue={lastQueue} projects={projects} close={() => setPastOpen(false)} />}
      {queue && <QueueBar key={queue.id} queue={queue} projects={projects} />}
      {picking && (
        <section className="q-bar" aria-label={tr.taskQueue.title}>
          <IconSparkles size={16} />
          <div className="grow" role="status">
            <strong>{queued.length ? tr.taskQueue.picked(queued.length) : tr.taskQueue.title}</strong>
            <div className="small muted">{queued.length + inLine.length > MOST ? tr.taskQueue.most(MOST) : tr.taskQueue.pickHint}</div>
          </div>
          <button type="button" className="ghost" onClick={() => setPicking(null)}>{tr.common.cancel}</button>
          <button type="button" className="primary" disabled={!queued.length || queued.length + inLine.length > MOST} onClick={() => setChecking(true)}>{tr.taskQueue.review}</button>
        </section>
      )}

      {none && (
        <Empty icon={<IconTasks size={30} />} title={tr.start.tasksTitle} text={tr.start.tasksText}>
          <button className="primary" onClick={() => setCreating(true)}>
            <IconPlus size={14} />
            {tr.start.createTask}
          </button>
        </Empty>
      )}
      <div className="board" hidden={none}>
        {columns().map((column, status) => {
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
                    {picking && status < 3 && !inLine.some((i) => i.task_id === t.id) && (outOfQueue(t) ? <span className="small muted">{outOfQueue(t)}</span> : (
                      <label className="check q-pick">
                        <input
                          type="checkbox"
                          aria-label={tr.taskQueue.pickThis(t.title)}
                          checked={picking.includes(t.id)}
                          onChange={(e) => setPicking(e.target.checked ? [...picking, t.id] : picking.filter((id) => id !== t.id))}
                        />
                        {tr.taskQueue.include}
                      </label>
                    ))}
                    <button className="title" title={tr.common.edit} onClick={() => setEditing(t.id)}>
                      {t.title}
                    </button>
                    {t.notes.trim() && <div className="task-desc muted small">{t.notes}</div>}
                    <div className="row">
                      {t.priority && <span className={"pill sev " + t.priority}>{SEVERITY_NAMES[t.priority]}</span>}
                      {t.origin === "celular" && <span className="pill">{tr.tasks.fromPhone}</span>}
                      {due && (
                        <span className={"due-pill " + due.cls} title={tr.tasks.due(isoDate(t.due_date!))}>
                          <IconCalendar size={11} />
                          {due.label}
                        </span>
                      )}
                      {t.result.pulls.map((p) => <PullPill key={p.url} pull={p} />)}
                    </div>
                    <div className="row small muted">
                      <span className="grow wrap">
                        {[project ? "" : nameOf(t.project_id), t.completed_at && new Date(t.completed_at * 1000).toLocaleDateString(locale())]
                          .filter(Boolean)
                          .join(" · ")}
                      </span>
                      <span className={"mono" + (t.running_since ? " ok" : "")}>{clock(elapsed(t))}</span>
                    </div>
                    {t.branch ? (
                      <div className="row small">
                        <button
                          className="branch mono grow"
                          title={currentBranch(t.project_id) === t.branch ? tr.tasks.youAreOnThisBranch : tr.tasks.switchToThisBranch}
                          disabled={currentBranch(t.project_id) === t.branch}
                          onClick={async () => {
                            await store.change(() => api.gitSwitch(t.project_id, t.branch!, false));
                            onGit();
                          }}
                        >
                          <IconGitBranch size={12} /> {t.branch}
                        </button>
                        {t.commits.length > 0 && <span className="muted">{tr.tasks.commits(t.commits.length)}</span>}
                      </div>
                    ) : (
                      status < 3 &&
                      hasGit(t.project_id) && (
                        <button className="branch" onClick={() => setBranching(t.id)}>
                          <IconGitBranch size={12} /> {tr.tasks.startWithABranch}
                        </button>
                      )
                    )}
                    {onStartWithAi && works.has(t.id) && <WorkChip work={works.get(t.id)!} open={() => openChip(t.project_id, works.get(t.id)!)} />}
                    {inLine.some((i) => i.task_id === t.id) && <span className="pill q-place">{tr.taskQueue.position(inLine.findIndex((i) => i.task_id === t.id) + 1)}</span>}
                    {onStartWithAi && !picking && status < 3 && hasGit(t.project_id) && !openWork(t.id) && !inLine.some((i) => i.task_id === t.id) && (
                      <button type="button" className="work-ai" onClick={() => onStartWithAi(taskLaunch(t))}>
                        <IconSparkles size={13} /> {tr.taskFlow.title}
                      </button>
                    )}
                    <div className="row actions">
                      {t.running_since ? (
                        <button className="pause grow" onClick={() => store.change(api.stopTimer)}>
                          <IconPause size={13} />
                          {tr.common.pause}
                        </button>
                      ) : (
                        <button className="grow" onClick={() => store.change(() => api.startTimer(t.id))}>
                          <IconPlay size={13} />
                          {tr.tasks.startTimer}
                        </button>
                      )}
                      <button aria-label={tr.tasks.moveToPreviousColumn} disabled={status === 0} onClick={() => move(t.id, status - 1)}>
                        ←
                      </button>
                      {status < 3 && (
                        <>
                          <button aria-label={tr.tasks.moveToNextColumn} onClick={() => move(t.id, status + 1)}>
                            →
                          </button>
                          {onStartWithAi && hasGit(t.project_id) && openWork(t.id) && (
                            <button
                              type="button"
                              className="pick"
                              title={tr.taskFlow.another}
                              aria-label={tr.taskFlow.another}
                              onClick={() => onStartWithAi(taskLaunch(t))}
                            >
                              <IconSparkles size={13} />
                            </button>
                          )}
                          <button className="start" aria-label={tr.common.done} title={tr.common.done} onClick={() => move(t.id, 3)}>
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

      {preparing && prep && (
        <PrepWindow
          prep={prep}
          tasks={store.tasks}
          projects={projects}
          scope={scope}
          queueable={(t) => !outOfQueue(t) && !inLine.some((i) => i.task_id === t.id)}
          toQueue={(ids) => {
            setPreparing(false);
            setPicking(ids);
            setChecking(true);
          }}
          close={() => setPreparing(false)}
        />
      )}

      {checking && (
        <QueueSetup
          tasks={queued}
          projects={projects}
          adding={lineOpen}
          close={() => setChecking(false)}
          started={() => {
            setChecking(false);
            setPicking(null);
            void reloadQueue();
          }}
        />
      )}

      {issuesOpen && destination > 0 && (
        <IssuesModal
          projectId={destination}
          projectName={nameOf(destination)}
          close={() => setIssuesOpen(false)}
          startWithAi={onStartWithAi}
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
        <h2>{tr.tasks.newTask}</h2>
        <label>
          {tr.common.title}
          <input value={title} onChange={(e) => setTitle(e.target.value)} autoFocus required placeholder={tr.tasks.whatNeedsToBeDone} />
        </label>
        <label>
          {tr.common.description}
          <textarea rows={5} value={notes} onChange={(e) => setNotes(e.target.value)} placeholder={tr.tasks.detailsAcceptanceCriteriaLinks} />
        </label>
        <div className="row">
          {!fixedProject && (
            <label className="grow">
              {tr.common.project}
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
            {tr.tasks.dueDate}
            <div className="row">
              <input className="grow" type="date" value={dueDate} onChange={(e) => setDueDate(e.target.value)} />
              {dueDate && (
                <button type="button" className="ghost" onClick={() => setDueDate("")}>
                  {tr.common.clear}
                </button>
              )}
            </div>
          </label>
        </div>
        <div className="row end">
          <button type="button" onClick={() => close(false)}>
            {tr.common.cancel}
          </button>
          <button className="primary" disabled={saving || !title.trim()}>
            <IconPlus size={14} />
            {tr.common.createTask}
          </button>
        </div>
      </form>
    </div>
  );
}

/** Um PR guardado na tarefa. */
function PullPill({ pull: p }: { pull: Task["result"]["pulls"][number] }) {
  return (
    <button type="button" className={"pull-pill is-" + p.state} title={`${p.title} (${tr.taskResult.states[p.state]})`} aria-label={tr.taskResult.open(p.number)} onClick={() => void openUrl(p.url)}>
      <IconPullRequest size={11} />#{p.number}
    </button>
  );
}

function EditTask({ task, projects, store, close }: { task: Task; projects: Project[]; store: Props["store"]; close: () => void }) {
  // As imagens entram e saem na hora: não esperam o Salvar.
  const [images, setImages] = useState<{ name: string; data: string }[]>([]);
  const [imageError, setImageError] = useState("");
  const loadImages = () => api.taskImages(task.id).then(setImages, (e) => setImageError(String(e)));
  useEffect(() => void loadImages(), [task.id]);
  async function changeImages(work: () => Promise<unknown>) {
    setImageError("");
    await work().catch((e) => setImageError(String(e)));
    await loadImages();
  }
  const [title, setTitle] = useState(task.title);
  const [notes, setNotes] = useState(task.notes);
  const [dueDate, setDueDate] = useState(task.due_date ?? "");
  const [projectId, setProjectId] = useState(task.project_id);
  const initial = Math.round(task.seconds / 60);
  const [minutes, setMinutes] = useState(String(initial));
  const [confirming, setConfirming] = useState(false);
  const [summary, setSummary] = useState(task.result.summary);
  // Tirar um PR só vale ao salvar, como o resto da janela.
  const [gone, setGone] = useState<string[]>([]);
  const pulls = task.result.pulls.filter((p) => !gone.includes(p.url));

  useEffect(() => {
    if (task.branch) store.change(() => api.refreshTaskCommits(task.id));
  }, [task.id]);

  async function save(e: React.FormEvent) {
    e.preventDefault();
    await store.change(async () => {
      await api.updateTask(task.id, projectId, title, notes, dueDate || null);
      for (const url of gone) await api.taskResultRemovePull(task.id, url);
      if (summary.trim() !== task.result.summary) await api.taskResultSummary(task.id, summary);
      // Só ajusta o tempo se o campo mudou, para não arredondar os segundos.
      if (Number(minutes) !== initial) await api.setTaskTime(task.id, Number(minutes) * 60);
    });
    close();
  }

  return (
    <div className="overlay">
      <form className="modal" onSubmit={save} onKeyDown={(e) => e.key === "Escape" && close()} onPaste={(e) => void pastedImages(e).then((all) => (all.length ? changeImages(() => api.addTaskImages(task.id, all.map(imageBytes))) : undefined), (x) => setImageError(String(x)))}>
        <h2>{tr.tasks.task}</h2>
        <label>
          {tr.common.title}
          <input value={title} onChange={(e) => setTitle(e.target.value)} autoFocus required />
        </label>
        <label>
          {tr.tasks.descriptionNotes}
          <textarea rows={task.priority ? 12 : 5} value={notes} onChange={(e) => setNotes(e.target.value)} />
        </label>
        <TaskImages images={images.map((i) => i.data)} remove={(i) => void changeImages(() => api.removeTaskImage(task.id, images[i].name))} />
        <span className="muted small">{tr.quickNote.pasteHint}</span>
        {imageError && <div className="error small wrap" role="alert">{imageError}</div>}
        <div className="row">
          <label className="grow">
            {tr.common.project}
            <select value={projectId} onChange={(e) => setProjectId(Number(e.target.value))}>
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>
          <label className="grow">
            {tr.tasks.dueDate}
            <div className="row">
              <input className="grow" type="date" value={dueDate} onChange={(e) => setDueDate(e.target.value)} />
              {dueDate && (
                <button type="button" className="ghost" onClick={() => setDueDate("")}>
                  {tr.common.clear}
                </button>
              )}
            </div>
          </label>
        </div>
        <label>
          {task.running_since ? tr.tasks.timeLoggedInMinutesPauseTimer : tr.tasks.timeLoggedInMinutes}
          <input type="number" min={0} step={1} disabled={!!task.running_since} value={minutes} onChange={(e) => setMinutes(e.target.value)} />
        </label>
        {(pulls.length > 0 || task.result.summary) && (
          <fieldset className="task-result">
            <legend>{tr.taskResult.title}</legend>
            {pulls.map((p) => (
              <div key={p.url} className="row small">
                <PullPill pull={p} />
                <span className="grow wrap">{p.title}</span>
                <span className="muted">{tr.taskResult.states[p.state]}</span>
                <button type="button" className="ghost" title={tr.taskResult.removePull(p.number)} aria-label={tr.taskResult.removePull(p.number)} onClick={() => setGone([...gone, p.url])}><IconX size={13} /></button>
              </div>
            ))}
            {task.result.summary && <label>{tr.taskResult.summary}<textarea rows={6} value={summary} placeholder={tr.taskResult.placeholder} onChange={(e) => setSummary(e.target.value)} /></label>}
          </fieldset>
        )}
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
              <div className="small muted">{tr.tasks.noCommitsOnThisBranchYet}</div>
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
              {tr.common.confirmDeletion}
            </button>
          ) : (
            <button type="button" onClick={() => setConfirming(true)}>
              <IconTrash size={14} />
              {tr.common.delete}
            </button>
          )}
          <span className="grow" />
          <button type="button" onClick={close}>
            {tr.common.cancel}
          </button>
          <button className="primary">{tr.common.save}</button>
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
        <h2>{tr.tasks.start(task.title)}</h2>
        <label>
          {tr.common.newBranch}
          <input className="mono" value={name} onChange={(e) => setName(e.target.value)} autoFocus />
        </label>
        <label>
          {tr.tasks.basedOn}
          <select value={base} onChange={(e) => setBase(e.target.value)}>
            {branches.map((b) => (
              <option key={b.name} value={b.name}>
                {b.name}
              </option>
            ))}
          </select>
        </label>
        {changes > 0 && <div className="small muted">{tr.tasks.uncommittedChangesGoAlongToNew(changes)}</div>}
        {!branches.length && !error && <div className="small muted">{tr.tasks.readingBranchesRepositoryNeedsAtLeast}</div>}
        {error && <pre className="error small">{error}</pre>}
        <div className="row end">
          <button type="button" onClick={close}>
            {tr.common.cancel}
          </button>
          <button className="primary" disabled={saving || !base || !name.trim()}>
            <IconGitBranch size={14} />
            {tr.tasks.createBranchAndStartTimer}
          </button>
        </div>
      </form>
    </div>
  );
}
