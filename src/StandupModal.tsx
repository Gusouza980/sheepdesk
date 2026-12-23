import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import {
  IconAlert,
  IconCheck,
  IconChevronRight,
  IconClock,
  IconCopy,
  IconGitBranch,
  IconRefresh,
  IconSparkles,
  IconTasks,
  IconX,
} from "./Icons";
import { tr } from "./i18n";

export type DailyCommit = {
  project: string;
  hash: string;
  author: string;
  date: string;
  subject: string;
};

export type DailyTask = {
  project: string;
  title: string;
  status: number;
  seconds_today: number;
  completed_today: boolean;
  branch: string | null;
};

export type DailyContext = {
  hours: number;
  commits: DailyCommit[];
  tasks: DailyTask[];
  total_seconds_today: number;
};

type WindowOption = { hours: 24 | 48 | 168; label: string };

const WINDOWS: WindowOption[] = [
  { hours: 24, get label() { return tr.tasks.last24h; } },
  { hours: 48, get label() { return tr.tasks.last48h; } },
  { hours: 168, get label() { return tr.tasks.last7Days; } },
];

const taskStatusLabels = () => [tr.tasks.toDo, tr.common.inProgress, tr.common.inReview, tr.tasks.done];

function formatDuration(totalSeconds: number): string {
  const safe = Math.max(0, Math.floor(totalSeconds));
  const hours = Math.floor(safe / 3600);
  const minutes = Math.floor((safe % 3600) / 60);
  if (hours > 0 && minutes > 0) return `${hours}h ${minutes}min`;
  if (hours > 0) return `${hours}h`;
  if (minutes > 0) return `${minutes}min`;
  return safe > 0 ? `${safe}s` : "0min";
}

function buildLocalStandup(ctx: DailyContext, extraNotes: string): string {
  const windowLabel = WINDOWS.find((w) => w.hours === ctx.hours)?.label ?? tr.tasks.lastH(ctx.hours);
  const lines: string[] = [`**Daily / Standup (${windowLabel})**`, ""];

  const completedTasks = ctx.tasks.filter((t) => t.completed_today || t.status === 3);
  const activeTasks = ctx.tasks.filter((t) => !t.completed_today && t.status < 3);

  lines.push(tr.tasks.doneProgress);
  if (completedTasks.length === 0 && ctx.commits.length === 0) {
    lines.push(tr.tasks.noDeliveriesOrCommitsRecordedIn);
  } else {
    for (const task of completedTasks) {
      const timeTag = task.seconds_today > 0 ? ` (${formatDuration(task.seconds_today)})` : "";
      const branchTag = task.branch ? ` [\`${task.branch}\`]` : "";
      lines.push(`- [${task.project}] ${task.title}${branchTag}${timeTag}`);
    }
    const commitsByProject = new Map<string, DailyCommit[]>();
    for (const commit of ctx.commits) {
      const list = commitsByProject.get(commit.project) ?? [];
      list.push(commit);
      commitsByProject.set(commit.project, list);
    }
    for (const [project, list] of commitsByProject.entries()) {
      for (const c of list.slice(0, 8)) {
        lines.push(`- [${project}] Commit \`${c.hash.slice(0, 7)}\`: ${c.subject}`);
      }
      if (list.length > 8) {
        lines.push(tr.tasks.andMoreCommits(project, list.length - 8));
      }
    }
  }

  lines.push("", tr.tasks.inProgressNextSteps);
  if (activeTasks.length === 0) {
    lines.push(tr.tasks.noOpenTasksListedRightNow);
  } else {
    for (const task of activeTasks) {
      const statusLabel = taskStatusLabels()[task.status] ?? tr.tasks.open;
      const timeTag = task.seconds_today > 0 ? ` · ${formatDuration(task.seconds_today)}` : "";
      const branchTag = task.branch ? ` (\`${task.branch}\`)` : "";
      lines.push(`- [${task.project}] ${task.title} — ${statusLabel}${branchTag}${timeTag}`);
    }
  }

  if (ctx.total_seconds_today > 0) {
    lines.push("", tr.tasks.timeLogged(formatDuration(ctx.total_seconds_today)));
  }

  const trimmedNotes = extraNotes.trim();
  if (trimmedNotes) {
    lines.push("", tr.tasks.notesBlockers, trimmedNotes);
  }

  return lines.join("\n");
}

export default function StandupModal({ close, openSettings }: { close: () => void; openSettings: () => void }) {
  const [hours, setHours] = useState<24 | 48 | 168>(24);
  const [context, setContext] = useState<DailyContext | null>(null);
  const [loadingCtx, setLoadingCtx] = useState(true);
  const [ctxError, setCtxError] = useState("");
  const [showDetails, setShowDetails] = useState(false);

  const [extraNotes, setExtraNotes] = useState("");
  const [text, setText] = useState("");
  const [generating, setGenerating] = useState(false);
  const [aiError, setAiError] = useState("");
  const [copied, setCopied] = useState(false);

  const loadContext = useCallback(async (selectedHours: number) => {
    setLoadingCtx(true);
    setCtxError("");
    try {
      const data = await invoke<DailyContext>("daily_context", { hours: selectedHours });
      setContext(data);
    } catch (e) {
      setContext(null);
      setCtxError(String(e));
    } finally {
      setLoadingCtx(false);
    }
  }, []);

  useEffect(() => {
    void loadContext(hours);
  }, [hours, loadContext]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !generating) {
        close();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [close, generating]);

  async function generateWithAi() {
    setGenerating(true);
    setAiError("");
    try {
      const generated = await invoke<string>("ai_daily_standup", { hours, extraNotes });
      setText(generated);
    } catch (e) {
      setAiError(String(e));
    } finally {
      setGenerating(false);
    }
  }

  function buildOffline() {
    if (!context) return;
    setAiError("");
    setText(buildLocalStandup(context, extraNotes));
  }

  async function copyText() {
    if (!text.trim()) return;
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2400);
    } catch (e) {
      setAiError(tr.tasks.couldNotCopy(String(e)));
    }
  }

  const commitsCount = context?.commits.length ?? 0;
  const tasksCount = context?.tasks.length ?? 0;
  const totalItems = commitsCount + tasksCount;

  return (
    <div className="overlay" onClick={(e) => e.target === e.currentTarget && !generating && close()}>
      <div
        className="modal wide"
        role="dialog"
        aria-modal="true"
        aria-label={tr.tasks.dailyAndStandup}
        onKeyDown={(e) => e.key === "Escape" && !generating && close()}
      >
        <div className="row">
          <IconSparkles size={18} className="ok" />
          <h2 className="grow">Daily / Standup</h2>
          <div className="segmented" role="group" aria-label={tr.tasks.timeWindow}>
            {WINDOWS.map((opt) => (
              <button
                key={opt.hours}
                type="button"
                className={hours === opt.hours ? "active" : ""}
                disabled={generating}
                onClick={() => setHours(opt.hours)}
              >
                {opt.label}
              </button>
            ))}
          </div>
          <button
            type="button"
            className="ghost"
            aria-label={tr.tasks.refreshContext}
            title={tr.tasks.reloadCommitsAndTasks}
            disabled={loadingCtx || generating}
            onClick={() => void loadContext(hours)}
          >
            <IconRefresh size={14} />
          </button>
          <button type="button" className="ghost" aria-label={tr.common.close} disabled={generating} onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        {ctxError && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <span className="grow small">{tr.tasks.couldNotCollectContext(ctxError)}</span>
            <button type="button" onClick={() => void loadContext(hours)}>
              {tr.common.tryAgain2}
            </button>
          </div>
        )}

        <div className="toolbar-card standup-summary">
          {loadingCtx ? (
            <div className="row muted small">
              <span>{tr.tasks.collectingCommitsAndTasksFromPeriod}</span>
            </div>
          ) : context ? (
            <>
              <div className="row wrap">
                <span className="pill">
                  <IconGitBranch size={13} className="ok" />
                  <span className="mono">{commitsCount}</span>
                  <span>{commitsCount === 1 ? "commit" : "commits"}</span>
                </span>
                <span className="pill">
                  <IconTasks size={13} className="ok" />
                  <span className="mono">{tasksCount}</span>
                  <span>{tasksCount === 1 ? tr.tasks.task2 : tr.tasks.tasks}</span>
                </span>
                <span className="pill">
                  <IconClock size={13} className="ok" />
                  <span className="mono">{formatDuration(context.total_seconds_today)}</span>
                  <span>{tr.tasks.logged}</span>
                </span>
                <span className="grow" />
                {totalItems > 0 && (
                  <button type="button" className="ghost small" onClick={() => setShowDetails((v) => !v)}>
                    <IconChevronRight
                      size={13}
                      style={{ transform: showDetails ? "rotate(90deg)" : undefined, transition: "transform 140ms ease" }}
                    />
                    {showDetails ? tr.tasks.hideItems : tr.tasks.viewCollectedItems(totalItems)}
                  </button>
                )}
              </div>

              {showDetails && totalItems > 0 && (
                <div className="standup-details">
                  {context.tasks.length > 0 && (
                    <div className="standup-list">
                      <div className="small muted">{tr.tasks.tasks2(context.tasks.length)}</div>
                      {context.tasks.map((task, idx) => (
                        <div key={`${task.project}-${task.title}-${idx}`} className="row small">
                          <span className="tag">{task.project}</span>
                          <span className="grow ellipsis">{task.title}</span>
                          {task.branch && <span className="chip mono">{task.branch}</span>}
                          <span className={"pill " + (task.completed_today || task.status === 3 ? "ok-pill" : "")}>
                            {task.completed_today ? tr.tasks.completedToday : taskStatusLabels()[task.status] ?? tr.tasks.open}
                          </span>
                          {task.seconds_today > 0 && <span className="mono muted">{formatDuration(task.seconds_today)}</span>}
                        </div>
                      ))}
                    </div>
                  )}

                  {context.commits.length > 0 && (
                    <div className="standup-list">
                      <div className="small muted">Commits ({context.commits.length})</div>
                      {context.commits.map((commit) => (
                        <div key={`${commit.project}-${commit.hash}`} className="row small">
                          <span className="tag">{commit.project}</span>
                          <span className="mono ok">{commit.hash.slice(0, 7)}</span>
                          <span className="grow ellipsis" title={commit.subject}>
                            {commit.subject}
                          </span>
                          <span className="muted">{commit.author}</span>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </>
          ) : null}
        </div>

        <label>
          {tr.tasks.extraNotesBlockersMeetings}
          <textarea
            rows={2}
            value={extraNotes}
            disabled={generating}
            onChange={(e) => setExtraNotes(e.target.value)}
            placeholder={tr.tasks.eGWaitingForReviewOn}
          />
        </label>

        <div className="row wrap">
          <button type="button" className="primary" disabled={generating || loadingCtx} onClick={() => void generateWithAi()}>
            <IconSparkles size={14} />
            {generating ? tr.common.generatingWithAi : tr.tasks.generateWithAi}
          </button>
          <button type="button" disabled={generating || loadingCtx || !context} onClick={buildOffline}>
            {tr.tasks.buildWithoutAi}
          </button>
          <span className="grow" />
          <button type="button" disabled={!text.trim()} onClick={() => void copyText()}>
            {copied ? <IconCheck size={14} className="ok" /> : <IconCopy size={14} />}
            {copied ? tr.common.copied2 : tr.tasks.copyForSlackTeams}
          </button>
        </div>

        {aiError && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <pre className="grow">{aiError}</pre>
            <button
              type="button"
              onClick={() => {
                close();
                openSettings();
              }}
            >
              {tr.common.setUpAi}
            </button>
          </div>
        )}

        <textarea
          className="mono summary-editor"
          aria-label={tr.tasks.standupText}
          spellCheck={false}
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder={tr.tasks.clickGenerateWithAiOrBuild}
        />

        <div className="row end">
          <button type="button" disabled={generating} onClick={close}>
            {tr.common.close}
          </button>
        </div>
      </div>
    </div>
  );
}
