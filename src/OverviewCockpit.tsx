import { HealthCheck, HealthResult, Project, ServiceStat, Task } from "./api";
import {
  IconAlert,
  IconArchive,
  IconCalendar,
  IconCheck,
  IconChevronRight,
  IconClock,
  IconCpu,
  IconPlay,
  IconShield,
  IconSparkles,
  IconTasks,
} from "./Icons";
import Sparkline from "./Sparkline";

type Props = {
  projects: Project[];
  stats: Record<string, ServiceStat>;
  statsHistory: Record<string, { cpu: number[]; memPct: number[] }>;
  healthChecks: HealthCheck[];
  healthResults: Record<number, HealthResult>;
  tasks: Task[];
  onOpenTasks: () => void;
  onOpenProject: (id: number) => void;
  onStartTimer: (taskId: number) => void;
  onOpenStandup: () => void;
  onOpenCleanup: () => void;
  onOpenSettings: () => void;
};

const PRIORITY_RANK: Record<NonNullable<Task["priority"]>, number> = {
  urgente: 0,
  alto: 1,
  medio: 2,
  baixo: 3,
};

const MEM_MULTIPLIERS: Record<string, number> = {
  b: 1,
  kib: 1024,
  kb: 1000,
  mib: 1024 ** 2,
  mb: 1000 ** 2,
  gib: 1024 ** 3,
  gb: 1000 ** 3,
  tib: 1024 ** 4,
  tb: 1000 ** 4,
};

function todayIso(): string {
  const now = new Date();
  const two = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
}

function formatShortDate(iso: string): string {
  const parts = iso.split("-");
  if (parts.length !== 3) return iso;
  return `${parts[2]}/${parts[1]}`;
}

function parseMemBytes(memRaw: string): number {
  const used = memRaw.split("/")[0]?.trim() ?? "";
  const match = used.match(/^([\d.]+)\s*(TiB|GiB|MiB|KiB|TB|GB|MB|KB|B)\b/i);
  if (!match) return 0;
  const value = parseFloat(match[1]);
  const unit = match[2].toLowerCase();
  if (!Number.isFinite(value)) return 0;
  return value * (MEM_MULTIPLIERS[unit] ?? 0);
}

function formatBytes(bytes: number): string {
  if (bytes <= 0) return "0 MiB";
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GiB`;
  if (bytes >= 1024 ** 2) return `${Math.round(bytes / 1024 ** 2)} MiB`;
  return `${Math.round(bytes / 1024)} KiB`;
}

function taskTier(task: Task, today: string): number {
  if (task.due_date && task.due_date < today) return 0;
  if (task.due_date && task.due_date === today) return 1;
  if (task.running_since !== null || task.status === 1) return 2;
  if (task.status === 2) return 3;
  return 4;
}

export default function OverviewCockpit({
  projects,
  stats,
  statsHistory,
  healthChecks,
  healthResults,
  tasks,
  onOpenTasks,
  onOpenProject,
  onStartTimer,
  onOpenStandup,
  onOpenCleanup,
  onOpenSettings,
}: Props) {
  const runningContainers = projects.reduce(
    (sum, p) => sum + p.services.filter((s) => s.state === "running").length,
    0,
  );
  const totalContainers = projects.reduce((sum, p) => sum + p.services.length, 0);

  const statList = Object.values(stats);
  const cpuTotal = statList.reduce((sum, s) => sum + (parseFloat(s.cpu) || 0), 0);
  const memTotalBytes = statList.reduce((sum, s) => sum + parseMemBytes(s.mem), 0);
  const avgMemPct =
    statList.length > 0
      ? statList.reduce((sum, s) => sum + (parseFloat(s.mem_percent) || 0), 0) / statList.length
      : 0;

  const historyEntries = Object.values(statsHistory);
  const maxLen = historyEntries.reduce((max, entry) => Math.max(max, entry.cpu.length), 0);
  const cpuSeries = Array.from({ length: maxLen }, (_, idx) =>
    historyEntries.reduce((sum, entry) => {
      const offset = idx - (maxLen - entry.cpu.length);
      return offset >= 0 ? sum + (entry.cpu[offset] || 0) : sum;
    }, 0),
  );
  const cpuSparkMax = Math.max(100, ...cpuSeries);

  const totalChecks = healthChecks.length;
  const okChecks = healthChecks.filter((c) => healthResults[c.id]?.ok).length;
  const failedChecks = healthChecks.filter((c) => {
    const res = healthResults[c.id];
    return res !== undefined && !res.ok;
  });
  const pendingChecks = totalChecks - okChecks - failedChecks.length;

  const today = todayIso();
  const projectById = new Map(projects.map((p) => [p.id, p]));
  const openTasks = tasks.filter((t) => t.status < 3);
  const focusTasks = [...openTasks]
    .sort((a, b) => {
      const tierDiff = taskTier(a, today) - taskTier(b, today);
      if (tierDiff !== 0) return tierDiff;
      if ((a.running_since !== null) !== (b.running_since !== null)) {
        return a.running_since !== null ? -1 : 1;
      }
      if (a.due_date && b.due_date && a.due_date !== b.due_date) {
        return a.due_date.localeCompare(b.due_date);
      }
      const prioA = a.priority ? PRIORITY_RANK[a.priority] : 4;
      const prioB = b.priority ? PRIORITY_RANK[b.priority] : 4;
      if (prioA !== prioB) return prioA - prioB;
      return a.id - b.id;
    })
    .slice(0, 5);

  return (
    <section className="cockpit-grid" aria-label="Cockpit operacional">
      {/* 1. Pulso de Infraestrutura */}
      <article className="card cockpit-card">
        <div className="row">
          <IconCpu size={16} className="ok" />
          <strong className="card-title grow">Pulso de Infraestrutura</strong>
          <span className="tag mono">
            {runningContainers}/{totalContainers} ativos
          </span>
        </div>

        <div className="cockpit-kpis">
          <div className="row">
            <div className="grow">
              <div className="muted small">CPU total</div>
              <div className="stat-val mono">{statList.length > 0 ? `${cpuTotal.toFixed(1)}%` : "0.0%"}</div>
            </div>
            <Sparkline
              values={cpuSeries}
              max={cpuSparkMax}
              warnAt={cpuSparkMax * 0.8}
              width={110}
              height={28}
              label="Série agregada de CPU"
            />
          </div>

          <div className="row wrap">
            <span className="metric-pill">
              RAM ~{statList.length > 0 ? formatBytes(memTotalBytes) : "0 MiB"}
              {statList.length > 0 ? ` (${avgMemPct.toFixed(1)}% méd.)` : ""}
            </span>
            <span className="metric-pill">{statList.length} proc monitorados</span>
          </div>
        </div>

        <div className="row wrap">
          {totalChecks === 0 ? (
            <span className="muted small">Nenhuma rota HTTP monitorada</span>
          ) : failedChecks.length > 0 ? (
            <>
              <span className="pill err-pill">
                <IconAlert size={12} />
                {failedChecks.length} falha(s) · {okChecks}/{totalChecks} rotas OK
              </span>
              <button
                type="button"
                className="ghost small"
                onClick={() => onOpenProject(failedChecks[0].project_id)}
                title={`Abrir projeto com falha: ${failedChecks[0].label}`}
              >
                Ver falha
                <IconChevronRight size={12} />
              </button>
            </>
          ) : (
            <span className={"pill " + (pendingChecks === 0 ? "ok-pill" : "")}>
              <IconCheck size={12} />
              {okChecks}/{totalChecks} rotas OK{pendingChecks > 0 ? ` (${pendingChecks} pendente)` : ""}
            </span>
          )}
        </div>
      </article>

      {/* 2. Foco de Hoje (Tarefas) */}
      <article className="card cockpit-card">
        <div className="row">
          <IconTasks size={16} className="ok" />
          <strong className="card-title grow">Foco de Hoje</strong>
          <button type="button" className="ghost small" onClick={onOpenTasks}>
            Ver todas ({openTasks.length})
            <IconChevronRight size={12} />
          </button>
        </div>

        {focusTasks.length === 0 ? (
          <div className="empty cockpit-empty">
            <p className="muted small">Nenhuma tarefa aberta no momento.</p>
            <button type="button" className="dashed small" onClick={onOpenTasks}>
              Abrir Tarefas
            </button>
          </div>
        ) : (
          <div className="cockpit-task-list">
            {focusTasks.map((task) => {
              const proj = projectById.get(task.project_id);
              const isOverdue = !!task.due_date && task.due_date < today;
              const isToday = !!task.due_date && task.due_date === today;
              const dueCls = isOverdue ? "due-overdue" : isToday ? "due-today" : "due-ok";
              const dueLabel = isOverdue
                ? `Atrasada · ${formatShortDate(task.due_date!)}`
                : isToday
                  ? "Hoje"
                  : task.due_date
                    ? formatShortDate(task.due_date)
                    : null;

              return (
                <div key={task.id} className="cockpit-task-item row">
                  <div className="grow" style={{ minWidth: 0 }}>
                    <button
                      type="button"
                      className="ghost cockpit-task-title ellipsis"
                      onClick={onOpenTasks}
                      title={task.title}
                    >
                      {task.title}
                    </button>
                    <div className="row wrap">
                      {proj && (
                        <button
                          type="button"
                          className="tag"
                          onClick={() => onOpenProject(proj.id)}
                          title={`Abrir projeto ${proj.name}`}
                        >
                          {proj.name}
                        </button>
                      )}
                      {dueLabel && (
                        <span className={`due-pill ${dueCls}`}>
                          <IconCalendar size={10} />
                          {dueLabel}
                        </span>
                      )}
                      {task.status === 1 && !dueLabel && <span className="pill ok-pill">Em andamento</span>}
                      {task.status === 2 && !dueLabel && <span className="pill">Em revisão</span>}
                    </div>
                  </div>
                  {task.running_since !== null ? (
                    <button
                      type="button"
                      className="pill ok-pill"
                      onClick={onOpenTasks}
                      title="Cronômetro em execução — abrir tarefas"
                    >
                      <IconClock size={11} />
                      Rodando
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="start"
                      onClick={() => onStartTimer(task.id)}
                      title="Iniciar cronômetro"
                      aria-label={`Iniciar cronômetro: ${task.title}`}
                    >
                      <IconPlay size={12} />
                      Iniciar
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </article>

      {/* 3. Atalhos Rápidos do Cockpit */}
      <article className="card cockpit-card">
        <div className="row">
          <IconSparkles size={16} className="ok" />
          <strong className="card-title grow">Atalhos Rápidos</strong>
        </div>
        <div className="muted small">Ações diárias de standup, limpeza de disco e configuração.</div>
        <div className="cockpit-actions">
          <button type="button" className="primary" onClick={onOpenStandup}>
            <IconSparkles size={14} />
            ✦ Daily / Standup
          </button>
          <button type="button" onClick={onOpenCleanup}>
            <IconArchive size={14} />
            Limpeza Docker
          </button>
          <button type="button" onClick={onOpenSettings}>
            <IconShield size={14} />
            Backup & Configurações
          </button>
        </div>
      </article>
    </section>
  );
}
