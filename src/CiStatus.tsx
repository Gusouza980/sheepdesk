import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  IconAlert,
  IconCheck,
  IconChevronRight,
  IconClock,
  IconExternalLink,
  IconGitBranch,
  IconPlay,
  IconRefresh,
  IconX,
} from "./Icons";

export type CiRun = {
  id: number;
  name: string;
  status: string;
  conclusion: string | null;
  branch: string;
  event: string;
  url: string;
  created_at: string;
  updated_at: string;
  duration_secs: number | null;
};

export type CiJob = {
  id: number;
  name: string;
  status: string;
  conclusion: string | null;
  url: string;
  failed_steps: string[];
};

type Props = {
  projectId: number;
  branch?: string | null;
  provider?: string;
  openSettings?: () => void;
};

function formatDuration(secs: number | null): string | null {
  if (secs == null || !Number.isFinite(secs) || secs < 0) return null;
  const total = Math.round(secs);
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  if (hours > 0) return `${hours}h ${minutes}m`;
  if (minutes > 0) return `${minutes}m ${seconds}s`;
  return `${seconds}s`;
}

function formatAgo(iso: string): string {
  const time = new Date(iso).getTime();
  if (!Number.isFinite(time)) return "";
  const minutes = Math.floor((Date.now() - time) / 60_000);
  if (minutes < 1) return "agora";
  if (minutes < 60) return `há ${minutes} min`;
  if (minutes < 60 * 24) return `há ${Math.floor(minutes / 60)} h`;
  const days = Math.floor(minutes / 1440);
  return days < 30 ? `há ${days} dia${days > 1 ? "s" : ""}` : new Date(iso).toLocaleDateString("pt-BR");
}

function isRunningStatus(status: string): boolean {
  const s = status.toLowerCase();
  return (
    s === "in_progress" ||
    s === "queued" ||
    s === "waiting" ||
    s === "pending" ||
    s === "requested" ||
    s === "running" ||
    s === "created" ||
    s === "preparing" ||
    s === "waiting_for_resource"
  );
}

function statusInfo(status: string, conclusion: string | null) {
  const s = status.toLowerCase();
  const c = conclusion?.toLowerCase() ?? null;

  if (isRunningStatus(s)) {
    const label = s === "queued" || s === "waiting" || s === "pending" ? "Na fila" : "Em execução";
    return {
      running: true,
      label,
      pillClass: "pill stale ci-status-running",
      borderColor: "var(--warn-border)",
    };
  }

  if (c === "success") {
    return {
      running: false,
      kind: "success" as const,
      label: "Sucesso",
      pillClass: "pill ok-pill",
      borderColor: "var(--accent-border)",
    };
  }

  if (c === "cancelled" || c === "canceled") {
    return {
      running: false,
      kind: "cancelled" as const,
      label: "Cancelado",
      pillClass: "pill err-pill",
      borderColor: "var(--danger-border)",
    };
  }

  if (c === "failure" || c === "failed" || c === "timed_out" || c === "startup_failure" || c === "action_required") {
    return {
      running: false,
      kind: "failure" as const,
      label: c === "timed_out" ? "Tempo esgotado" : "Falhou",
      pillClass: "pill err-pill",
      borderColor: "var(--danger-border)",
    };
  }

  if (c === "skipped" || c === "neutral" || c === "stale") {
    return {
      running: false,
      kind: "neutral" as const,
      label: c === "skipped" ? "Ignorado" : c === "stale" ? "Obsoleto" : "Neutro",
      pillClass: "pill",
      borderColor: "var(--line)",
    };
  }

  return {
    running: false,
    kind: "neutral" as const,
    label: conclusion || status || "Desconhecido",
    pillClass: "pill",
    borderColor: "var(--line)",
  };
}

function StatusIcon({ status, conclusion }: { status: string; conclusion: string | null }) {
  const info = statusInfo(status, conclusion);
  if (info.running) {
    return (
      <span
        className="spinner ci-spinner-warn"
        style={{ borderTopColor: "var(--warn)", animation: "spin 0.8s linear infinite, pulse 1s infinite alternate" }}
        aria-label={info.label}
      />
    );
  }
  if (info.kind === "success") {
    return <IconCheck size={14} className="ok" />;
  }
  if (info.kind === "cancelled") {
    return <IconX size={14} className="error" />;
  }
  if (info.kind === "failure") {
    return <IconAlert size={14} className="error" />;
  }
  return <IconClock size={14} className="muted" />;
}

function isForgeAuthOrNotFoundError(message: string): boolean {
  return /401|403|404|token|permiss|autentic|autoriz|not found|não encontrado|nao encontrado|bad credentials|remote|github|gitlab|escopo|scope/i.test(
    message,
  );
}

export default function CiStatus({ projectId, branch, provider = "github", openSettings }: Props) {
  const isGitLab = provider === "gitlab";
  const providerLabel = isGitLab ? "GitLab" : "GitHub";
  const sectionTitle = isGitLab ? "GitLab CI / Pipelines" : "GitHub Actions / CI";
  const hasBranch = Boolean(branch && branch.trim());
  const [scope, setScope] = useState<"all" | "current">("all");
  const [runs, setRuns] = useState<CiRun[] | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [expandedRunId, setExpandedRunId] = useState<number | null>(null);
  const [jobsByRun, setJobsByRun] = useState<Record<number, CiJob[]>>({});
  const [jobsLoading, setJobsLoading] = useState<Record<number, boolean>>({});
  const [jobsError, setJobsError] = useState<Record<number, string>>({});
  const requestSeq = useRef(0);

  const effectiveScope = hasBranch ? scope : "all";
  const queryBranch = effectiveScope === "current" && branch ? branch : null;

  const loadJobs = useCallback(
    async (runId: number) => {
      setJobsLoading((prev) => ({ ...prev, [runId]: true }));
      setJobsError((prev) => ({ ...prev, [runId]: "" }));
      try {
        const jobs = await invoke<CiJob[]>("ci_run_jobs", { id: projectId, runId });
        setJobsByRun((prev) => ({ ...prev, [runId]: jobs }));
      } catch (e) {
        setJobsError((prev) => ({ ...prev, [runId]: String(e) }));
      }
      setJobsLoading((prev) => ({ ...prev, [runId]: false }));
    },
    [projectId],
  );

  const loadRuns = useCallback(
    async (refreshExpanded = false) => {
      const seq = ++requestSeq.current;
      setLoading(true);
      setError("");
      try {
        const list = await invoke<CiRun[]>("ci_runs", { id: projectId, branch: queryBranch });
        if (seq !== requestSeq.current) return;
        setRuns(list);
        if (refreshExpanded && expandedRunId != null && list.some((r) => r.id === expandedRunId)) {
          loadJobs(expandedRunId);
        }
      } catch (e) {
        if (seq !== requestSeq.current) return;
        setError(String(e));
      }
      if (seq === requestSeq.current) {
        setLoading(false);
      }
    },
    [projectId, queryBranch, expandedRunId, loadJobs],
  );

  useEffect(() => {
    setExpandedRunId(null);
    setJobsByRun({});
    setJobsError({});
    setJobsLoading({});
    loadRuns(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [projectId, queryBranch]);

  function toggleRun(runId: number) {
    if (expandedRunId === runId) {
      setExpandedRunId(null);
      return;
    }
    setExpandedRunId(runId);
    if (!jobsByRun[runId] && !jobsLoading[runId]) {
      loadJobs(runId);
    }
  }

  const isAuthOr404 = Boolean(error && isForgeAuthOrNotFoundError(error));

  return (
    <section className="panel ci-status" aria-label={sectionTitle}>
      <div className="toolbar-card ci-toolbar" style={{ padding: "8px 10px" }}>
        <div className="row grow" style={{ minWidth: 180 }}>
          <IconPlay size={15} className="ok" />
          <strong>{sectionTitle}</strong>
          {runs && runs.length > 0 && <span className="tag">{runs.length}</span>}
        </div>

        {hasBranch && (
          <div className="segmented ci-filter" role="group" aria-label="Filtrar execuções de CI">
            <button
              type="button"
              className={effectiveScope === "all" ? "active" : ""}
              disabled={loading}
              onClick={() => setScope("all")}
            >
              Todas as branches
            </button>
            <button
              type="button"
              className={effectiveScope === "current" ? "active" : ""}
              disabled={loading}
              title={branch ?? undefined}
              onClick={() => setScope("current")}
            >
              Branch atual
            </button>
          </div>
        )}

        <button type="button" disabled={loading} onClick={() => loadRuns(true)}>
          {loading ? <span className="spinner" aria-hidden="true" /> : <IconRefresh size={14} />}
          {loading ? "Atualizando..." : "Atualizar"}
        </button>
      </div>

      {error && (
        <div className={"banner " + (isAuthOr404 ? "warning" : "danger")} role="alert">
          <IconAlert size={16} />
          <div className="grow small">
            {isAuthOr404 ? (
              <>
                <div>
                  {isGitLab ? (
                    <>
                      Não foi possível carregar os pipelines no GitLab (repositório não encontrado ou token sem permissão de{" "}
                      <span className="mono">read_api</span> / <span className="mono">api</span>).
                    </>
                  ) : (
                    <>
                      Não foi possível carregar o CI no GitHub (repositório não encontrado ou token sem permissão de{" "}
                      <span className="mono">Actions</span>).
                    </>
                  )}
                </div>
                <div className="muted" style={{ marginTop: 2 }}>
                  {error}
                </div>
              </>
            ) : (
              <span>{error}</span>
            )}
          </div>
          {openSettings && isAuthOr404 && (
            <button type="button" className="start" onClick={openSettings}>
              {isGitLab ? "Configurar GitLab" : "Configurar GitHub"}
            </button>
          )}
        </div>
      )}

      {!error && loading && !runs && (
        <div className="row small muted" style={{ padding: "8px 4px" }}>
          <span className="spinner" aria-hidden="true" />
          <span>{isGitLab ? "Consultando pipelines do GitLab CI..." : "Consultando execuções do GitHub Actions..."}</span>
        </div>
      )}

      {!error && runs && runs.length === 0 && !loading && (
        <div className="empty ci-empty" style={{ padding: "22px 16px" }}>
          <p className="muted small">
            {queryBranch
              ? `Nenhuma execução de CI encontrada para a branch "${queryBranch}".`
              : "Nenhuma execução de CI encontrada neste repositório."}
          </p>
        </div>
      )}

      {runs && runs.length > 0 && (
        <div className="list ci-run-list">
          {runs.map((run) => {
            const info = statusInfo(run.status, run.conclusion);
            const expanded = expandedRunId === run.id;
            const jobs = jobsByRun[run.id];
            const jobLoading = Boolean(jobsLoading[run.id]);
            const jobErr = jobsError[run.id];
            const duration = formatDuration(run.duration_secs);
            const ago = formatAgo(run.updated_at || run.created_at);

            return (
              <div key={run.id} className="ci-run-item" style={{ borderBottom: "1px solid var(--line)" }}>
                <div className="service ci-run-row" style={{ borderBottom: 0, padding: "10px 12px" }}>
                  <button
                    type="button"
                    className="ghost grow ci-run-toggle"
                    aria-expanded={expanded}
                    onClick={() => toggleRun(run.id)}
                    style={{
                      justifyContent: "flex-start",
                      textAlign: "left",
                      padding: "4px 6px",
                      minHeight: 32,
                      whiteSpace: "normal",
                    }}
                  >
                    <IconChevronRight
                      size={14}
                      className="muted"
                      style={{
                        transform: expanded ? "rotate(90deg)" : undefined,
                        transition: "transform var(--ease)",
                      }}
                    />
                    <StatusIcon status={run.status} conclusion={run.conclusion} />
                    <span className="grow" style={{ fontWeight: 600 }}>
                      {run.name}
                    </span>
                    <span className={info.pillClass}>{info.label}</span>
                  </button>

                  <div className="row ci-run-meta" style={{ gap: 6 }}>
                    {run.branch && (
                      <span className="chip mono small" title={`Branch: ${run.branch}`}>
                        <IconGitBranch size={11} style={{ marginRight: 4 }} />
                        {run.branch}
                      </span>
                    )}
                    {run.event && <span className="tag">{run.event}</span>}
                    {duration && (
                      <span className="chip mono small" title="Duração">
                        <IconClock size={11} style={{ marginRight: 4 }} />
                        {duration}
                      </span>
                    )}
                    {ago && <span className="muted small">{ago}</span>}
                    {run.url && (
                      <button
                        type="button"
                        className="icon-btn ghost"
                        title={`Abrir execução no ${providerLabel}`}
                        aria-label={`Abrir ${run.name} no ${providerLabel}`}
                        onClick={() => openUrl(run.url)}
                      >
                        <IconExternalLink size={14} />
                      </button>
                    )}
                  </div>
                </div>

                {expanded && (
                  <div
                    className="ci-run-jobs"
                    style={{
                      background: "var(--deep)",
                      borderTop: "1px solid var(--line)",
                      padding: "10px 14px 12px 34px",
                      display: "flex",
                      flexDirection: "column",
                      gap: 8,
                    }}
                  >
                    {jobLoading && (
                      <div className="row small muted">
                        <span className="spinner" aria-hidden="true" />
                        <span>Carregando jobs...</span>
                      </div>
                    )}

                    {jobErr && (
                      <div className="banner danger small" role="alert">
                        <IconAlert size={14} />
                        <span className="grow">{jobErr}</span>
                        <button type="button" className="pick" onClick={() => loadJobs(run.id)}>
                          Tentar novamente
                        </button>
                      </div>
                    )}

                    {!jobLoading && !jobErr && jobs && jobs.length === 0 && (
                      <div className="muted small">Nenhum job encontrado para esta execução.</div>
                    )}

                    {!jobLoading &&
                      !jobErr &&
                      jobs &&
                      jobs.map((job) => {
                        const jobInfo = statusInfo(job.status, job.conclusion);
                        return (
                          <div
                            key={job.id}
                            className="ci-job-row"
                            style={{
                              background: "var(--panel)",
                              border: `1px solid ${job.failed_steps.length > 0 ? "var(--danger-border)" : "var(--line)"}`,
                              borderRadius: "var(--r-md)",
                              padding: "8px 10px",
                              display: "flex",
                              flexDirection: "column",
                              gap: 6,
                            }}
                          >
                            <div className="row" style={{ gap: 8 }}>
                              <StatusIcon status={job.status} conclusion={job.conclusion} />
                              <span className="grow small" style={{ fontWeight: 600 }}>
                                {job.name}
                              </span>
                              <span className={jobInfo.pillClass}>{jobInfo.label}</span>
                              {job.url && (
                                <button
                                  type="button"
                                  className="icon-btn ghost"
                                  title={`Abrir job no ${providerLabel}`}
                                  aria-label={`Abrir job ${job.name} no ${providerLabel}`}
                                  onClick={() => openUrl(job.url)}
                                >
                                  <IconExternalLink size={13} />
                                </button>
                              )}
                            </div>

                            {job.failed_steps.length > 0 && (
                              <div
                                className="ci-failed-steps"
                                style={{
                                  background: "var(--danger-bg)",
                                  border: "1px solid var(--danger-border)",
                                  borderRadius: "var(--r-sm)",
                                  padding: "6px 10px",
                                  display: "flex",
                                  flexDirection: "column",
                                  gap: 4,
                                }}
                              >
                                <div className="row small error" style={{ gap: 6, fontWeight: 600 }}>
                                  <IconAlert size={13} />
                                  <span>Etapas com falha</span>
                                </div>
                                <ul
                                  className="mono small"
                                  style={{
                                    margin: 0,
                                    paddingLeft: 18,
                                    color: "#ffb0b8",
                                    display: "flex",
                                    flexDirection: "column",
                                    gap: 2,
                                  }}
                                >
                                  {job.failed_steps.map((step, idx) => (
                                    <li key={`${job.id}-step-${idx}`}>{step}</li>
                                  ))}
                                </ul>
                              </div>
                            )}
                          </div>
                        );
                      })}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
}
