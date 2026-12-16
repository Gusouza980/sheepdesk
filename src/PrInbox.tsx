import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { InitialLaunch } from "./AiSessionsTab";
import type { Badge, Pull, Severity } from "./ai";
import { SEVERITIES, SEVERITY_NAMES } from "./ai";
import {
  IconAlert,
  IconCheck,
  IconClock,
  IconExternalLink,
  IconFolder,
  IconGitBranch,
  IconGitHub,
  IconGitLab,
  IconPullRequest,
  IconRefresh,
  IconSearch,
  IconSparkles,
  IconX,
} from "./Icons";
import { ago } from "./PullRequests";

export type GlobalPullItem = {
  project_id: number;
  project_name: string;
  provider: string;
  repository: string;
  pull: Pull;
  badge: Badge | null;
  is_mine: boolean;
  review_requested: boolean;
  ci_status: string | null;
  ci_conclusion: string | null;
};

export type GlobalPullsReport = {
  items: GlobalPullItem[];
  current_users: Record<string, string>;
  checked_projects: number;
  errors: string[];
};

type InboxFilter = "all" | "review" | "mine" | "ci-fail" | "draft";

type Props = {
  /** Projetos com serviço rodando, na ordem da barra lateral. */
  activeProjectIds: number[];
  onOpenProjectPrs: (projectId: number) => void;
  onStartWithAi: (launch: InitialLaunch) => void;
  onOpenSettings: () => void;
};

const CACHE_TTL_MS = 60_000;
let cachedReport: { data: GlobalPullsReport; at: number } | null = null;

function isCiFailed(conclusion: string | null): boolean {
  if (!conclusion) return false;
  return ["failure", "failed", "timed_out", "startup_failure", "action_required"].includes(conclusion.toLowerCase());
}

function isCiRunning(status: string | null): boolean {
  if (!status) return false;
  return ["in_progress", "queued", "waiting", "pending", "requested", "running", "preparing"].includes(status.toLowerCase());
}

function ciBadge(status: string | null, conclusion: string | null) {
  if (isCiFailed(conclusion)) return { cls: "pill err-pill", label: "CI falhou", icon: "fail" as const };
  if (conclusion?.toLowerCase() === "success") return { cls: "pill ok-pill", label: "CI OK", icon: "ok" as const };
  if (isCiRunning(status)) return { cls: "pill stale", label: "CI rodando", icon: "run" as const };
  return null;
}

export default function PrInbox({ activeProjectIds, onOpenProjectPrs, onStartWithAi, onOpenSettings }: Props) {
  const [report, setReport] = useState<GlobalPullsReport | null>(() => cachedReport?.data ?? null);
  const [loading, setLoading] = useState(!cachedReport);
  const [error, setError] = useState("");
  const [filter, setFilter] = useState<InboxFilter>("mine");
  // null = o usuário ainda não escolheu; vale o primeiro projeto ativo com PRs.
  const [pickedProject, setProjectFilter] = useState<string | null>(null);
  const [query, setQuery] = useState("");

  const load = useCallback(async (force = false) => {
    if (!force && cachedReport && Date.now() - cachedReport.at < CACHE_TTL_MS) {
      setReport(cachedReport.data);
      setLoading(false);
      return;
    }
    setLoading(true);
    setError("");
    try {
      const next = await invoke<GlobalPullsReport>("global_pulls_inbox");
      cachedReport = { data: next, at: Date.now() };
      setReport(next);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load(false);
  }, [load]);

  const items = report?.items ?? [];

  const projectOptions = useMemo(() => {
    const map = new Map<number, string>();
    for (const item of items) {
      map.set(item.project_id, item.project_name);
    }
    return [...map.entries()].sort((a, b) => a[1].localeCompare(b[1]));
  }, [items]);

  const defaultProject = activeProjectIds.find((id) => projectOptions.some(([pid]) => pid === id));
  const projectFilter = pickedProject ?? (defaultProject === undefined ? "all" : String(defaultProject));

  const counts = useMemo(() => {
    let all = 0;
    let review = 0;
    let mine = 0;
    let ciFail = 0;
    let draft = 0;
    for (const item of items) {
      if (projectFilter !== "all" && String(item.project_id) !== projectFilter) continue;
      all++;
      if (item.review_requested) review++;
      if (item.is_mine) mine++;
      if (isCiFailed(item.ci_conclusion)) ciFail++;
      if (item.pull.draft) draft++;
    }
    return { all, review, mine, ciFail, draft };
  }, [items, projectFilter]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return items.filter((item) => {
      if (projectFilter !== "all" && String(item.project_id) !== projectFilter) return false;
      if (filter === "review" && !item.review_requested) return false;
      if (filter === "mine" && !item.is_mine) return false;
      if (filter === "ci-fail" && !isCiFailed(item.ci_conclusion)) return false;
      if (filter === "draft" && !item.pull.draft) return false;
      if (!q) return true;
      return (
        item.project_name.toLowerCase().includes(q) ||
        item.repository.toLowerCase().includes(q) ||
        item.pull.title.toLowerCase().includes(q) ||
        item.pull.author.toLowerCase().includes(q) ||
        item.pull.head.toLowerCase().includes(q) ||
        String(item.pull.number).includes(q)
      );
    });
  }, [items, filter, projectFilter, query]);

  return (
    <div className="section-block pr-inbox">
      <div className="toolbar-card wrap">
        <div className="row grow">
          <IconPullRequest size={17} className="ok" />
          <strong>Inbox Global de PRs &amp; MRs</strong>
          {report && (
            <span className="muted small">
              {items.length} abertos em {report.checked_projects}{" "}
              {report.checked_projects === 1 ? "repositório" : "repositórios"}
            </span>
          )}
        </div>

        <div className="side-search" style={{ minWidth: 220 }}>
          <IconSearch size={13} />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Filtrar título, autor, #número, branch..."
            aria-label="Filtrar pull requests"
          />
        </div>

        <select
          aria-label="Filtrar PRs por projeto"
          value={projectFilter}
          onChange={(e) => setProjectFilter(e.target.value)}
        >
          <option value="all">Todos os projetos</option>
          {projectOptions.map(([id, name]) => (
            <option key={id} value={String(id)}>
              {name}
            </option>
          ))}
        </select>

        <button type="button" className="ghost" disabled={loading} onClick={() => void load(true)}>
          {loading ? <span className="spinner" aria-hidden="true" /> : <IconRefresh size={14} />}
          Atualizar
        </button>
      </div>

      <div className="row wrap chips">
        <button type="button" className={"pick" + (filter === "all" ? " active" : "")} onClick={() => setFilter("all")}>
          Todos ({counts.all})
        </button>
        <button type="button" className={"pick" + (filter === "review" ? " active" : "")} onClick={() => setFilter("review")}>
          Aguardando meu review ({counts.review})
        </button>
        <button type="button" className={"pick" + (filter === "mine" ? " active" : "")} onClick={() => setFilter("mine")}>
          Meus PRs ({counts.mine})
        </button>
        <button type="button" className={"pick" + (filter === "ci-fail" ? " active" : "")} onClick={() => setFilter("ci-fail")}>
          CI com falha ({counts.ciFail})
        </button>
        <button type="button" className={"pick" + (filter === "draft" ? " active" : "")} onClick={() => setFilter("draft")}>
          Rascunhos ({counts.draft})
        </button>
      </div>

      {error && (
        <div className="banner danger" role="alert">
          <IconAlert size={16} />
          <span className="grow">{error}</span>
        </div>
      )}

      {report && report.errors.length > 0 && (
        <div className="banner warning small">
          <IconAlert size={15} />
          <div className="grow">
            <strong>Alguns repositórios não puderam ser consultados:</strong>
            <div className="muted small wrap">{report.errors.join(" · ")}</div>
          </div>
          <button type="button" className="ghost" onClick={onOpenSettings}>
            Configurar integrações
          </button>
        </div>
      )}

      {loading && !report ? (
        <div className="empty">
          <span className="spinner" />
          <div className="muted">Consultando PRs e pipelines de todos os projetos...</div>
        </div>
      ) : filtered.length === 0 ? (
        <div className="empty">
          <IconPullRequest size={26} className="muted" />
          <strong>Nenhum PR/MR encontrado neste filtro</strong>
          <p className="muted small">
            {items.length === 0
              ? "Nenhum Pull Request ou Merge Request aberto nos repositórios conectados."
              : "Tente limpar o filtro de projeto ou texto para ver todos os PRs."}
          </p>
        </div>
      ) : (
        <div className="card-stack">
          {filtered.map((item) => {
            const p = item.pull;
            const isGitLab = item.provider === "gitlab";
            const ci = ciBadge(item.ci_status, item.ci_conclusion);
            const reviewCounts = item.badge?.review
              ? SEVERITIES.filter((s) => (item.badge?.review?.[s] ?? 0) > 0).map(
                  (s) => [s, item.badge!.review![s]!] as [Severity, number],
                )
              : [];

            return (
              <div key={`${item.project_id}:${p.number}`} className="panel pr-inbox-card">
                <div className="row wrap" style={{ gap: 8 }}>
                  <span className="tag">
                    {isGitLab ? <IconGitLab size={12} /> : <IconGitHub size={12} />}
                    {item.project_name}
                  </span>
                  <span className="chip mono small">#{p.number}</span>
                  {item.review_requested && <span className="pill badge-warn">Review solicitado</span>}
                  {item.is_mine && <span className="pill ok-pill">Meu PR</span>}
                  {p.draft && <span className="pill">Rascunho</span>}
                  {ci && (
                    <span className={ci.cls}>
                      {ci.icon === "ok" && <IconCheck size={11} />}
                      {ci.icon === "fail" && <IconX size={11} />}
                      {ci.icon === "run" && <IconClock size={11} />}
                      {ci.label}
                    </span>
                  )}
                  <span className="muted small" style={{ marginLeft: "auto" }}>
                    @{p.author} · {ago(p.updated_at)}
                  </span>
                </div>

                <div className="row wrap" style={{ gap: 8, marginTop: 6 }}>
                  <strong className="grow">{p.title}</strong>
                </div>

                <div className="row wrap small muted" style={{ gap: 8, marginTop: 6 }}>
                  <span className="mono">{item.repository}</span>
                  <span className="row mono">
                    <IconGitBranch size={12} />
                    {p.head} → {p.base}
                  </span>
                  {p.requested_reviewers && p.requested_reviewers.length > 0 && (
                    <span>Revisores: {p.requested_reviewers.join(", ")}</span>
                  )}
                  {reviewCounts.map(([sev, count]) => (
                    <span key={sev} className={"pill " + (sev === "urgente" || sev === "alto" ? "err-pill" : "stale")}>
                      {SEVERITY_NAMES[sev]}: {count}
                    </span>
                  ))}
                </div>

                <div className="card-foot" style={{ marginTop: 10 }}>
                  <button type="button" className="primary" onClick={() => onOpenProjectPrs(item.project_id)}>
                    <IconFolder size={14} />
                    Abrir PRs do projeto
                  </button>
                  <button
                    type="button"
                    className="ghost"
                    onClick={() =>
                      onStartWithAi({
                        projectId: item.project_id,
                        branch: p.head,
                        prompt: `Trabalhar no PR #${p.number} (${p.title}) da branch ${p.head} -> ${p.base}. Verifique pendências, CI e alterações necessárias.`,
                      })
                    }
                  >
                    <IconSparkles size={14} />
                    Trabalhar com IA
                  </button>
                  <button type="button" className="ghost" onClick={() => void openUrl(p.url)}>
                    <IconExternalLink size={14} />
                    Abrir no {isGitLab ? "GitLab" : "GitHub"}
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
