import { invoke } from "@tauri-apps/api/core";
import { ReactNode, useCallback, useEffect, useState } from "react";
import { api, Project, ServiceStat, Task } from "./api";
import { formatMoment, type ProviderLimits } from "./AiSubscriptionLimits";
import { clock, elapsed } from "./Board";
import { IconCalendar, IconChevronRight, IconClock, IconPause, IconPlay, IconRefresh } from "./Icons";
import { counts, reason, useQueue, working } from "./queue";
import { decimal, isoDate, locale, tr } from "./i18n";

/** Algo que espera a pessoa fora desta tela. */
export type Attention = { id: string; icon: ReactNode; text: string; danger?: boolean; open: () => void };

type Props = {
  projects: Project[];
  tasks: Task[];
  attention: Attention[];
  ai: { open: number; waiting: number };
  onOpenTasks: () => void;
  onOpenTask: (task: Task) => void;
  onOpenProject: (id: number) => void;
  onStartTimer: (taskId: number) => void;
  onStopTimer: () => void;
  onOpenStandup: () => void;
  onOpenTimesheet: () => void;
  onOpenAi: (tab: "sessions" | "usage") => void;
};

const PRIORITY_RANK: Record<NonNullable<Task["priority"]>, number> = { urgente: 0, alto: 1, medio: 2, baixo: 3 };
const MEM_MULTIPLIERS: Record<string, number> = { b: 1, kib: 1024, kb: 1000, mib: 1024 ** 2, mb: 1000 ** 2, gib: 1024 ** 3, gb: 1000 ** 3, tib: 1024 ** 4, tb: 1000 ** 4 };

function parseMemBytes(memRaw: string): number {
  const match = (memRaw.split("/")[0] ?? "").trim().match(/^([\d.]+)\s*(TiB|GiB|MiB|KiB|TB|GB|MB|KB|B)\b/i);
  const value = match ? parseFloat(match[1]) : NaN;
  return Number.isFinite(value) ? value * (MEM_MULTIPLIERS[match![2].toLowerCase()] ?? 0) : 0;
}

function formatBytes(bytes: number): string {
  if (bytes >= 1024 ** 3) return `${decimal(bytes / 1024 ** 3, 2)} GiB`;
  if (bytes >= 1024 ** 2) return `${Math.round(bytes / 1024 ** 2)} MiB`;
  return `${Math.round(bytes / 1024)} KiB`;
}

/** CPU e memória somadas do que está no ar, com a série de CPU para o gráfico. */
export function usage(stats: Record<string, ServiceStat>, history: Record<string, { cpu: number[] }>) {
  const list = Object.values(stats);
  const entries = Object.values(history);
  const length = entries.reduce((max, e) => Math.max(max, e.cpu.length), 0);
  const series = Array.from({ length }, (_, i) => entries.reduce((sum, e) => sum + (e.cpu[i - (length - e.cpu.length)] || 0), 0));
  return {
    measured: list.length > 0,
    cpu: decimal(list.reduce((sum, s) => sum + (parseFloat(s.cpu) || 0), 0), 1),
    memory: formatBytes(list.reduce((sum, s) => sum + parseMemBytes(s.mem), 0)),
    series,
  };
}

/** "3h 05m", "42m". */
export function hours(seconds: number) {
  const minutes = Math.round(Math.max(0, seconds) / 60);
  const h = Math.floor(minutes / 60);
  return h > 0 ? `${h}h ${String(minutes % 60).padStart(2, "0")}m` : `${minutes}m`;
}

function todayIso(): string {
  const now = new Date();
  const two = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
}

function taskTier(task: Task, today: string): number {
  if (task.due_date && task.due_date < today) return 0;
  if (task.due_date && task.due_date === today) return 1;
  if (task.running_since !== null || task.status === 1) return 2;
  if (task.status === 2) return 3;
  return 4;
}

const DAYS = 7;
type DayRow = { day: number; project_id: number; seconds: number };

/** O início de cada um dos últimos 14 dias no fuso daqui, e o fim de hoje. */
function dayBounds() {
  const start = new Date();
  start.setHours(0, 0, 0, 0);
  return Array.from({ length: DAYS * 2 + 1 }, (_, i) => {
    const day = new Date(start);
    day.setDate(start.getDate() - (DAYS * 2 - 1) + i);
    return Math.floor(day.getTime() / 1000);
  });
}

// A tela abre toda hora: o último resultado aparece na hora e é trocado quando o novo chega.
let weekSeen: { from: number; rows: DayRow[] } | null = null;

function useWeek(key: string) {
  const bounds = dayBounds();
  const [rows, setRows] = useState<DayRow[] | null>(weekSeen?.from === bounds[0] ? weekSeen.rows : null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    api.timeByDay(bounds).then(
      (next) => {
        weekSeen = { from: bounds[0], rows: next };
        if (live) {
          setRows(next);
          setFailed(false);
        }
      },
      () => live && setFailed(true),
    );
    return () => {
      live = false;
    };
  }, [key, bounds[0]]);
  return { bounds, rows, failed };
}

const LIMITS_AGE = 10 * 60 * 1000;
let limitsSeen: { at: number; list: ProviderLimits[] } | null = null;

/** Os limites vêm da rede: uma leitura a cada dez minutos, depois de a tela aparecer, ou a pedido. */
function useLimits() {
  const [list, setList] = useState<ProviderLimits[] | null>(limitsSeen?.list ?? null);
  const [loading, setLoading] = useState(false);
  const load = useCallback((force: boolean) => {
    setLoading(true);
    invoke<ProviderLimits[]>("ai_subscription_limits", { force })
      .then(
        (next) => {
          limitsSeen = { at: Date.now(), list: next };
          setList(next);
        },
        () => setList((old) => old ?? []),
      )
      .finally(() => setLoading(false));
  }, []);
  useEffect(() => {
    if (limitsSeen && Date.now() - limitsSeen.at < LIMITS_AGE) return;
    const timer = setTimeout(() => load(false), 1200);
    return () => clearTimeout(timer);
  }, [load]);
  return { list, loading, load };
}

export default function OverviewCockpit({ projects, tasks, attention, ai, onOpenTasks, onOpenTask, onOpenProject, onStartTimer, onStopTimer, onOpenStandup, onOpenTimesheet, onOpenAi }: Props) {
  const today = todayIso();
  const projectById = new Map(projects.map((p) => [p.id, p]));
  const mine = tasks.filter((t) => projectById.has(t.project_id));
  const openTasks = mine.filter((t) => t.status < 3);
  const overdue = openTasks.filter((t) => t.due_date && t.due_date < today).length;
  const dueToday = openTasks.filter((t) => t.due_date === today).length;
  const doing = openTasks.filter((t) => t.status === 1).length;
  const focusTasks = [...openTasks]
    .sort((a, b) => {
      const tierDiff = taskTier(a, today) - taskTier(b, today);
      if (tierDiff !== 0) return tierDiff;
      if ((a.running_since !== null) !== (b.running_since !== null)) return a.running_since !== null ? -1 : 1;
      if (a.due_date && b.due_date && a.due_date !== b.due_date) return a.due_date.localeCompare(b.due_date);
      const prioA = a.priority ? PRIORITY_RANK[a.priority] : 4;
      const prioB = b.priority ? PRIORITY_RANK[b.priority] : 4;
      return prioA !== prioB ? prioA - prioB : a.id - b.id;
    })
    .slice(0, 5);
  const summary = [overdue > 0 && { text: tr.workspace.overdueCount(overdue), cls: "danger" }, dueToday > 0 && { text: tr.workspace.dueTodayCount(dueToday), cls: "warn" }, doing > 0 && { text: tr.workspace.doingCount(doing), cls: "" }].filter(
    (x): x is { text: string; cls: string } => !!x,
  );

  return (
    <section className="ov" aria-label={tr.workspace.overviewLabel}>
      {attention.length > 0 && (
        <div className="ov-needs" role="group" aria-label={tr.workspace.needsYou}>
          <span className="ov-needs-label">{tr.workspace.needsYou}</span>
          {attention.map((a) => (
            <button key={a.id} type="button" className={"ov-need" + (a.danger ? " danger" : "")} onClick={a.open}>
              {a.icon}
              <span className="ellipsis">{a.text}</span>
              <IconChevronRight size={12} />
            </button>
          ))}
        </div>
      )}

      <div className="ov-grid">
        <article className="ov-card ov-tasks">
          <header className="ov-head">
            <h2 className="grow">{tr.workspace.focusTasks}</h2>
            {openTasks.length > 0 && (
              <button type="button" className="ghost small" onClick={onOpenTasks}>
                {tr.workspace.viewAll(openTasks.length)}
                <IconChevronRight size={12} />
              </button>
            )}
          </header>
          {summary.length > 0 && (
            <p className="ov-sub">
              {summary.map((s) => (
                <span key={s.text} className={s.cls}>
                  {s.text}
                </span>
              ))}
            </p>
          )}
          {focusTasks.length === 0 ? (
            <div className="ov-empty">
              <strong>{tr.workspace.noOpenTasksRightNow}</strong>
              <span>{tr.workspace.noOpenTasksHint}</span>
              <button type="button" onClick={onOpenTasks}>
                {tr.workspace.openTasks}
              </button>
            </div>
          ) : (
            <ul className="ov-task-list">
              {focusTasks.map((task) => {
                const proj = projectById.get(task.project_id);
                const late = !!task.due_date && task.due_date < today;
                const due = late ? tr.workspace.overdue(isoDate(task.due_date!, false)) : task.due_date === today ? tr.common.today : task.due_date ? isoDate(task.due_date, false) : null;
                const spent = elapsed(task);
                return (
                  <li key={task.id} className="ov-task">
                    <div className="ov-task-main">
                      <button type="button" className="ov-task-title" onClick={() => onOpenTask(task)} title={task.title}>
                        {task.title}
                      </button>
                      <div className="ov-task-meta">
                        {proj && (
                          <button type="button" className="ov-link" onClick={() => onOpenProject(proj.id)} title={tr.workspace.openProject2(proj.name)}>
                            {proj.name}
                          </button>
                        )}
                        {due && (
                          <span className={late ? "danger" : task.due_date === today ? "warn" : undefined}>
                            <IconCalendar size={11} />
                            {due}
                          </span>
                        )}
                        {task.status === 1 && <span>{tr.common.inProgress}</span>}
                        {task.status === 2 && <span>{tr.common.inReview}</span>}
                        {spent > 0 && task.running_since === null && (
                          <span className="mono" title={tr.workspace.trackedTime}>
                            <IconClock size={11} />
                            {hours(spent)}
                          </span>
                        )}
                      </div>
                    </div>
                    {task.running_since !== null ? (
                      <button type="button" className="pause" onClick={onStopTimer} title={tr.app.stopTheTimer}>
                        <IconPause size={12} />
                        <span className="mono">{clock(spent)}</span>
                      </button>
                    ) : (
                      <button type="button" onClick={() => onStartTimer(task.id)} title={tr.workspace.startTimer} aria-label={tr.workspace.startTimer2(task.title)}>
                        <IconPlay size={12} />
                        {tr.common.start}
                      </button>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </article>

        <Week
          projects={projectById}
          tasks={mine}
          reloadKey={`${tasks.find((t) => t.running_since)?.id ?? 0}:${tasks.reduce((sum, t) => sum + t.seconds, 0)}`}
          onOpenProject={onOpenProject}
          onOpenStandup={onOpenStandup}
          onOpenTimesheet={onOpenTimesheet}
        />

        <Ai ai={ai} onOpenAi={onOpenAi} onOpenTasks={onOpenTasks} />
      </div>
    </section>
  );
}

function Week({ projects, tasks, reloadKey, onOpenProject, onOpenStandup, onOpenTimesheet }: {
  projects: Map<number, Project>;
  tasks: Task[];
  reloadKey: string;
  onOpenProject: (id: number) => void;
  onOpenStandup: () => void;
  onOpenTimesheet: () => void;
}) {
  const { bounds, rows, failed } = useWeek(reloadKey);
  const [at, setAt] = useState<number | null>(null);
  const shown = (rows ?? []).filter((r) => projects.has(r.project_id));
  const total = (from: number) => shown.filter((r) => r.day >= from && r.day < from + DAYS).reduce((sum, r) => sum + r.seconds, 0);
  const now = total(DAYS);
  const before = total(0);
  const done = (from: number, to: number) => tasks.filter((t) => t.status === 3 && t.completed_at != null && t.completed_at >= from && t.completed_at < to).length;
  const doneNow = done(bounds[DAYS], bounds[DAYS * 2]);
  const doneBefore = done(bounds[0], bounds[DAYS]);

  const days = Array.from({ length: DAYS }, (_, i) => {
    const parts = shown.filter((r) => r.day === DAYS + i).sort((a, b) => b.seconds - a.seconds);
    const date = new Date(bounds[DAYS + i] * 1000);
    return {
      seconds: parts.reduce((sum, r) => sum + r.seconds, 0),
      parts,
      weekday: date.toLocaleDateString(locale(), { weekday: "short" }).replace(".", ""),
      label: date.toLocaleDateString(locale(), { weekday: "long", day: "numeric", month: "numeric" }),
    };
  });
  // Abaixo de uma hora a escala não estica: dez minutos não viram uma coluna cheia.
  const top = Math.max(3600, ...days.map((d) => d.seconds));
  const best = days.reduce((max, d, i) => (d.seconds > days[max].seconds ? i : max), 0);

  const byProject = new Map<number, number>();
  for (const r of shown.filter((x) => x.day >= DAYS)) byProject.set(r.project_id, (byProject.get(r.project_id) ?? 0) + r.seconds);
  const ranked = [...byProject].sort((a, b) => b[1] - a[1]);
  const rest = ranked.slice(3).reduce((sum, [, s]) => sum + s, 0);

  const diff = now - before;
  const compare = before === 0 ? null : Math.abs(diff) < 60 ? tr.workspace.sameAsBefore : diff > 0 ? tr.workspace.moreThanBefore(hours(diff)) : tr.workspace.lessThanBefore(hours(-diff));

  return (
    <article className="ov-card ov-week">
      <header className="ov-head">
        <h2 className="grow">
          {tr.workspace.yourWeek} <span className="ov-head-note">{tr.workspace.last7Days}</span>
        </h2>
        <button type="button" className="ghost small" onClick={onOpenTimesheet}>
          Timesheet
        </button>
        <button type="button" className="ghost small" onClick={onOpenStandup}>
          {tr.workspace.prepareStandup}
        </button>
      </header>

      <div className="ov-figures">
        <div className="ov-figure">
          <span className="ov-figure-label">{tr.workspace.trackedTime}</span>
          <span className="ov-figure-value">{rows ? hours(now) : "–"}</span>
          {rows && compare && <span className="ov-figure-note">{compare}</span>}
        </div>
        <div className="ov-figure">
          <span className="ov-figure-label">{tr.workspace.tasksDone}</span>
          <span className="ov-figure-value">{doneNow}</span>
          {(doneNow > 0 || doneBefore > 0) && <span className="ov-figure-note">{tr.workspace.doneBefore(doneBefore)}</span>}
        </div>
      </div>

      {failed && !rows ? (
        <p className="ov-note">{tr.workspace.weekFailed}</p>
      ) : !rows ? (
        <p className="ov-note">{tr.common.loading}</p>
      ) : now === 0 ? (
        <p className="ov-note">{tr.workspace.noTimeThisWeek}</p>
      ) : (
        <>
          <div className="ov-chart" role="group" aria-label={tr.workspace.weekChart} onMouseLeave={() => setAt(null)}>
            {days.map((d, i) => {
              const last = i === DAYS - 1;
              return (
                <div
                  key={i}
                  className={"ov-col" + (last ? " today" : "") + (at === i ? " on" : "")}
                  tabIndex={0}
                  role="img"
                  aria-label={tr.workspace.dayTime(d.label, d.seconds ? hours(d.seconds) : tr.workspace.noTime)}
                  onMouseEnter={() => setAt(i)}
                  onFocus={() => setAt(i)}
                  onBlur={() => setAt(null)}
                >
                  <div className="ov-col-plot">
                    {d.seconds > 0 && (
                      <span className="ov-bar" style={{ height: `${Math.max(3, (d.seconds / top) * 100)}%` }}>
                        {(last || i === best) && at === null && <span className="ov-col-value">{hours(d.seconds)}</span>}
                      </span>
                    )}
                  </div>
                  <span className="ov-col-day">{last ? tr.common.today.toLowerCase() : d.weekday}</span>
                  {at === i && (
                    <div className={"ov-tip" + (i < 2 ? " left" : i > DAYS - 3 ? " right" : "")} aria-hidden="true">
                      <strong>{d.label}</strong>
                      <span className="mono">{d.seconds ? hours(d.seconds) : tr.workspace.noTime}</span>
                      {d.parts.length > 1 &&
                        d.parts.slice(0, 4).map((r) => (
                          <span key={r.project_id} className="ov-tip-row">
                            <span className="grow ellipsis">{projects.get(r.project_id)?.name}</span>
                            <span className="mono">{hours(r.seconds)}</span>
                          </span>
                        ))}
                    </div>
                  )}
                </div>
              );
            })}
          </div>

          {ranked.length > 1 && (
            <ul className="ov-split" aria-label={tr.workspace.byProject}>
              {ranked.slice(0, 3).map(([id, seconds]) => (
                <li key={id}>
                  <button type="button" className="ov-link ellipsis" onClick={() => onOpenProject(id)}>
                    {projects.get(id)?.name}
                  </button>
                  <span className="ov-split-bar">
                    <span style={{ width: `${(seconds / ranked[0][1]) * 100}%` }} />
                  </span>
                  <span className="mono">{hours(seconds)}</span>
                </li>
              ))}
              {rest > 0 && (
                <li>
                  <span className="ellipsis">{tr.workspace.otherProjects}</span>
                  <span className="ov-split-bar">
                    <span style={{ width: `${(rest / ranked[0][1]) * 100}%` }} />
                  </span>
                  <span className="mono">{hours(rest)}</span>
                </li>
              )}
            </ul>
          )}
        </>
      )}
    </article>
  );
}

function Ai({ ai, onOpenAi, onOpenTasks }: { ai: Props["ai"]; onOpenAi: Props["onOpenAi"]; onOpenTasks: () => void }) {
  const { queue } = useQueue();
  const { list, loading, load } = useLimits();
  const read = (list ?? []).filter((p) => !p.error && p.windows.length > 0);
  const doing = queue?.items.find(working);
  const line = !queue
    ? ""
    : queue.status === "paused"
      ? [tr.taskQueue.pausedNow, reason(queue)].filter(Boolean).join(". ")
      : queue.status === "done"
        ? [tr.taskQueue.ended, counts(queue)].filter(Boolean).join(" · ")
        : doing
          ? tr.taskQueue.working(queue.items.indexOf(doing) + 1, queue.items.length, doing.title)
          : tr.taskQueue.between;

  return (
    <article className="ov-card ov-ai">
      <header className="ov-head">
        <h2 className="grow">{tr.workspace.ai}</h2>
        <button type="button" className="ghost small" onClick={() => onOpenAi("sessions")}>
          {tr.common.aiHub}
          <IconChevronRight size={12} />
        </button>
      </header>

      <div className="ov-ai-rows">
        <button type="button" className="ov-ai-row" onClick={() => onOpenAi("sessions")}>
          <span className={"dot" + (ai.open > 0 ? " on" : "")} />
          <span className="grow">{ai.open > 0 ? tr.workspace.aiSessionsOpen(ai.open) : tr.workspace.noAiSessions}</span>
          {ai.waiting > 0 && <span className="warn">{tr.workspace.aiWaitingShort(ai.waiting)}</span>}
        </button>
        {queue && (
          <button type="button" className="ov-ai-row" onClick={onOpenTasks}>
            <span className={"dot" + (queue.status === "running" ? " on" : queue.status === "paused" ? " partial" : "")} />
            <span className="grow">
              <strong>{tr.taskQueue.title}</strong>
              <span className="ov-ai-detail">{line}</span>
            </span>
          </button>
        )}
      </div>

      <div className="ov-limits">
        <div className="ov-limits-head">
          <span className="grow">{tr.aiUsage.subscriptionLimits}</span>
          <button type="button" className="ghost icon-btn" disabled={loading} title={tr.common.refresh} aria-label={tr.common.refresh} onClick={() => load(true)}>
            {loading ? <span className="spinner" /> : <IconRefresh size={13} />}
          </button>
        </div>
        {read.map((p) => (
          <div key={p.id} className="ov-limit">
            <div className="ov-limit-name">
              {p.name}
              {p.plan && <span>{p.plan}</span>}
            </div>
            {p.windows.map((w) => {
              const expired = w.resets_at != null && w.resets_at * 1000 <= Date.now();
              const pct = Math.min(100, Math.max(0, expired ? 0 : w.used_percent));
              return (
                <div key={w.label} className="ov-limit-row" title={w.resets_at != null && !expired ? tr.aiUsage.resets(formatMoment(w.resets_at)) : undefined}>
                  <span className="ov-limit-label">{w.label}</span>
                  <span className="ov-meter" role="progressbar" aria-label={`${p.name}: ${w.label}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(pct)}>
                    <span className={pct >= 95 ? "danger" : pct >= 80 ? "warn" : undefined} style={{ width: `${pct}%` }} />
                  </span>
                  <span className="mono">{Math.round(pct)}%</span>
                  {pct >= 80 && w.resets_at != null && <span className="ov-limit-reset">{tr.aiUsage.resets(formatMoment(w.resets_at))}</span>}
                </div>
              );
            })}
          </div>
        ))}
        {list && read.length === 0 && (
          <p className="ov-note">
            {tr.workspace.limitsHint}{" "}
            <button type="button" className="link" onClick={() => onOpenAi("usage")}>
              {tr.workspace.viewUsage}
            </button>
          </p>
        )}
        {!list && <p className="ov-note">{tr.workspace.readingLimits}</p>}
      </div>
    </article>
  );
}
