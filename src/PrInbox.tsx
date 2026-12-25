import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useMemo, useState } from "react";
import Empty from "./Empty";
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
  IconPlus,
  IconPullRequest,
  IconRefresh,
  IconSearch,
  IconSparkles,
  IconX,
} from "./Icons";
import { ago } from "./PullRequests";
import { tr } from "./i18n";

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
  signed_in: boolean;
  errors: string[];
};

type InboxFilter = "all" | "review" | "mine" | "ci-fail" | "draft";

type Props = {
  hasProjects: boolean;
  addProject: () => void;
  openRepos: () => void;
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
  if (isCiFailed(conclusion)) return { cls: "pill err-pill", label: tr.pulls.ciFailed, icon: "fail" as const };
  if (conclusion?.toLowerCase() === "success") return { cls: "pill ok-pill", label: "CI OK", icon: "ok" as const };
  if (isCiRunning(status)) return { cls: "pill stale", label: tr.pulls.ciRunning, icon: "run" as const };
  return null;
}

export default function PrInbox({ hasProjects, addProject, openRepos, activeProjectIds, onOpenProjectPrs, onStartWithAi, onOpenSettings }: Props) {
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

  if (!hasProjects)
    return (
      <Empty icon={<IconPullRequest size={30} />} title={tr.start.pullsTitle} text={tr.start.pullsNoProject}>
        <button type="button" className="primary" onClick={addProject}>
          <IconPlus size={14} />
          {tr.app.addProject}
        </button>
      </Empty>
    );

  return (
    <div className="section-block pr-inbox">
      <div className="toolbar-card wrap">
        <div className="row grow">
          <IconPullRequest size={17} className="ok" />
          <strong>{tr.pulls.globalPrMrInbox}</strong>
          {report && (
            <span className="muted small">
              {tr.pulls.openIn(items.length, report.checked_projects)}{" "}
              {report.checked_projects === 1 ? tr.pulls.repository : tr.pulls.repositories}
            </span>
          )}
        </div>

        <div className="side-search" style={{ minWidth: 220 }}>
          <IconSearch size={13} />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={tr.pulls.filterByTitleAuthorNumberBranch}
            aria-label={tr.pulls.filterPullRequests}
          />
        </div>

        <select
          aria-label={tr.pulls.filterPrsByProject}
          value={projectFilter}
          onChange={(e) => setProjectFilter(e.target.value)}
        >
          <option value="all">{tr.common.allProjects}</option>
          {projectOptions.map(([id, name]) => (
            <option key={id} value={String(id)}>
              {name}
            </option>
          ))}
        </select>

        <button type="button" className="ghost" disabled={loading} onClick={() => void load(true)}>
          {loading ? <span className="spinner" aria-hidden="true" /> : <IconRefresh size={14} />}
          {tr.common.refresh}
        </button>
      </div>

      <div className="row wrap chips">
        <button type="button" className={"pick" + (filter === "all" ? " active" : "")} onClick={() => setFilter("all")}>
          {tr.pulls.all(counts.all)}
        </button>
        <button type="button" className={"pick" + (filter === "review" ? " active" : "")} onClick={() => setFilter("review")}>
          {tr.pulls.waitingForMyReview(counts.review)}
        </button>
        <button type="button" className={"pick" + (filter === "mine" ? " active" : "")} onClick={() => setFilter("mine")}>
          {tr.pulls.myPrs(counts.mine)}
        </button>
        <button type="button" className={"pick" + (filter === "ci-fail" ? " active" : "")} onClick={() => setFilter("ci-fail")}>
          {tr.pulls.ciFailing(counts.ciFail)}
        </button>
        <button type="button" className={"pick" + (filter === "draft" ? " active" : "")} onClick={() => setFilter("draft")}>
          {tr.pulls.drafts(counts.draft)}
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
            <strong>{tr.pulls.someRepositoriesCouldNotBeChecked}</strong>
            <div className="muted small wrap">{report.errors.join(" · ")}</div>
          </div>
          <button type="button" className="ghost" onClick={onOpenSettings}>
            {tr.pulls.setUpIntegrations}
          </button>
        </div>
      )}

      {loading && !report ? (
        <div className="empty">
          <span className="spinner" />
          <div className="muted">{tr.pulls.fetchingPrsAndPipelinesFromAll}</div>
        </div>
      ) : report && items.length === 0 ? (
        report.checked_projects === 0 ? (
          <Empty icon={<IconPullRequest size={30} />} title={tr.start.pullsTitle} text={tr.start.pullsNoRemote}>
            <button type="button" className="primary" onClick={openRepos}>{tr.start.clone}</button>
          </Empty>
        ) : !report.signed_in ? (
          <Empty icon={<IconPullRequest size={30} />} title={tr.start.pullsNoAccount} text={tr.start.pullsNoAccountText}>
            <button type="button" className="primary" onClick={onOpenSettings}>{tr.start.connectAccount}</button>
          </Empty>
        ) : report.errors.length === 0 ? (
          <Empty icon={<IconCheck size={30} />} title={tr.start.pullsNone} text={tr.start.pullsNoneText(report.checked_projects)} />
        ) : null
      ) : filtered.length === 0 ? (
        report && (
          <div className="empty">
            <IconPullRequest size={26} className="muted" />
            <strong>{tr.pulls.noPrsMrsMatchThisFilter}</strong>
            <p className="muted small">{tr.pulls.tryClearingProjectOrTextFilter}</p>
          </div>
        )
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
                  {item.review_requested && <span className="pill badge-warn">{tr.pulls.reviewRequested}</span>}
                  {item.is_mine && <span className="pill ok-pill">{tr.pulls.myPr}</span>}
                  {p.draft && <span className="pill">{tr.common.draft}</span>}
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
                    <span>{tr.pulls.reviewers(p.requested_reviewers.join(", "))}</span>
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
                    {tr.pulls.openTheProjectsPrs}
                  </button>
                  <button
                    type="button"
                    className="ghost"
                    onClick={() =>
                      onStartWithAi({
                        projectId: item.project_id,
                        branch: p.head,
                        prompt: tr.pulls.workOnPrFromBranchCheck({ numberText: p.number, title: p.title, head: p.head, base: p.base }),
                      })
                    }
                  >
                    <IconSparkles size={14} />
                    {tr.pulls.workWithAi}
                  </button>
                  <button type="button" className="ghost" onClick={() => void openUrl(p.url)}>
                    <IconExternalLink size={14} />
                    {tr.pulls.openOn2} {isGitLab ? "GitLab" : "GitHub"}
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
