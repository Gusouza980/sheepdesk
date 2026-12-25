import { workspaceLabel } from "./workspace";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import type { Project } from "./api";
import { IconAlert, IconCheck, IconClock, IconCopy, IconDownload, IconRefresh, IconX } from "./Icons";
import Empty from "./Empty";
import { tr } from "./i18n";

type TimesheetTask = {
  id: number;
  title: string;
  status: number;
  seconds: number;
  due_date: string | null;
};

type TimesheetProject = {
  project_id: number;
  project_name: string;
  workspace: string;
  total_seconds: number;
  tasks: TimesheetTask[];
  commits_count: number;
  recent_commits: string[];
  ai_sessions_count: number;
};

type TimesheetReport = {
  days: number;
  since: number;
  until: number;
  total_seconds: number;
  total_commits: number;
  total_ai_sessions: number;
  projects: TimesheetProject[];
  markdown: string;
  csv: string;
};

type Props = {
  projects: Project[];
  currentProjectId: number | null;
  openTasks: () => void;
  onClose: () => void;
};

function fmtDuration(seconds: number): string {
  const mins = Math.floor(Math.max(0, seconds) / 60);
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  return h > 0 ? `${h}h ${String(m).padStart(2, "0")}m` : `${m}m`;
}

function downloadText(filename: string, content: string, mime: string) {
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}

export default function TimesheetModal({ projects, currentProjectId, openTasks, onClose }: Props) {
  const [days, setDays] = useState(7);
  const [projectId, setProjectId] = useState<number | null>(currentProjectId);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [report, setReport] = useState<TimesheetReport | null>(null);
  const [copied, setCopied] = useState(false);

  async function load(d = days, pid = projectId) {
    setBusy(true);
    setError("");
    try {
      const res = await invoke<TimesheetReport>("timesheet_report", {
        days: d,
        projectId: pid,
      });
      setReport(res);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  useEffect(() => {
    void load(days, projectId);
  }, [days, projectId]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  async function copyMarkdown() {
    if (!report) return;
    await navigator.clipboard.writeText(report.markdown).catch(() => {});
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1800);
  }

  const activeProjects = (report?.projects ?? []).filter(
    (p) => p.total_seconds > 0 || p.commits_count > 0 || p.ai_sessions_count > 0,
  );

  return (
    <div className="backdrop" onClick={onClose}>
      <div className="dialog compare-dialog" onClick={(e) => e.stopPropagation()}>
        <header>
          <IconClock size={16} className="accent" />
          <h3>{tr.common.timesheetWeeklyReport}</h3>
          <button type="button" className="ghost icon-btn" aria-label={tr.common.close} onClick={onClose} style={{ marginLeft: "auto" }}>
            <IconX size={15} />
          </button>
        </header>

        <div className="dialog-body stack">
          <div className="row between wrap">
            <div className="row">
              <div className="seg">
                {[7, 14, 30].map((d) => (
                  <button key={d} type="button" className={days === d ? "on" : ""} onClick={() => setDays(d)}>
                    {tr.tasks.days(d)}
                  </button>
                ))}
              </div>
              <select
                value={projectId ?? ""}
                onChange={(e) => setProjectId(e.target.value ? Number(e.target.value) : null)}
              >
                <option value="">{tr.common.allProjects}</option>
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>{p.name} ({workspaceLabel(p.workspace)})</option>
                ))}
              </select>
            </div>

            <div className="row">
              <button type="button" className="ghost" disabled={busy} onClick={() => void load()}>
                <IconRefresh size={14} className={busy ? "spin" : ""} /> {tr.common.refresh}
              </button>
              <button type="button" disabled={!report} onClick={copyMarkdown}>
                {copied ? <IconCheck size={14} className="ok" /> : <IconCopy size={14} />}
                {copied ? tr.common.copied : tr.tasks.copyMarkdown}
              </button>
              <button
                type="button"
                disabled={!report}
                onClick={() => report && downloadText(`timesheet-${days}d.md`, report.markdown, "text/markdown")}
              >
                <IconDownload size={14} /> .md
              </button>
              <button
                type="button"
                className="primary"
                disabled={!report}
                onClick={() => report && downloadText(`timesheet-${days}d.csv`, report.csv, "text/csv;charset=utf-8")}
              >
                <IconDownload size={14} /> .csv
              </button>
            </div>
          </div>

          {error && (
            <div className="banner danger small">
              <IconAlert size={14} />
              <span className="grow wrap">{error}</span>
            </div>
          )}

          {report && (
            <>
              <div className="timesheet-kpis">
                <div className="card">
                  <span className="small muted">{tr.tasks.hoursLogged}</span>
                  <strong className="kpi-val accent">{fmtDuration(report.total_seconds)}</strong>
                </div>
                <div className="card">
                  <span className="small muted">{tr.tasks.commitsInThePeriod}</span>
                  <strong className="kpi-val">{report.total_commits}</strong>
                </div>
                <div className="card">
                  <span className="small muted">{tr.tasks.aiSessions}</span>
                  <strong className="kpi-val">{report.total_ai_sessions}</strong>
                </div>
              </div>

              {activeProjects.length === 0 ? (
                <Empty icon={<IconClock size={30} />} title={tr.tasks.noActivityRecordedInThisPeriod} text={tr.start.timesheetText}>
                  <button type="button" className="primary" onClick={openTasks}>{tr.start.openTasks}</button>
                </Empty>
              ) : (
                <div className="stack">
                  {activeProjects.map((p) => (
                    <div key={p.project_id} className="card stack">
                      <div className="row between">
                        <div className="row">
                          <strong>{p.project_name}</strong>
                          <span className="tag">{workspaceLabel(p.workspace)}</span>
                        </div>
                        <div className="row chips">
                          <span className="chip mono accent">{fmtDuration(p.total_seconds)}</span>
                          <span className="chip">{p.commits_count} commits</span>
                          <span className="chip">{tr.tasks.ai(p.ai_sessions_count)}</span>
                        </div>
                      </div>
                      {p.tasks.length > 0 && (
                        <ul className="timesheet-tasks">
                          {p.tasks.map((t) => (
                            <li key={t.id} className="row between small">
                              <span>{t.title}</span>
                              <span className="mono muted">{fmtDuration(t.seconds)}</span>
                            </li>
                          ))}
                        </ul>
                      )}
                      {p.recent_commits.length > 0 && (
                        <div className="small muted">
                          {p.recent_commits.slice(0, 4).map((c, idx) => (
                            <div key={idx} className="mono truncate">{c}</div>
                          ))}
                        </div>
                      )}
                    </div>
                  ))}
                </div>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
