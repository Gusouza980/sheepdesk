// Um pull request em tela cheia: alterações, code review e resumo.
import { openUrl } from "@tauri-apps/plugin-opener";
import { ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ai,
  AiKind,
  cancelJob,
  dismissJob,
  Finding,
  Job,
  Pull,
  PullFile,
  SettingsView,
  SEVERITY_NAMES,
  startJob,
  Stored,
  useJobs,
} from "./ai";
import { Project } from "./api";
import { parseDiff } from "./diff";
import DiffView from "./DiffView";
import { IconArrowLeft, IconExternalLink, IconSparkles } from "./Icons";
import Markdown from "./Markdown";
import { ago } from "./PullRequests";
import ReviewPanel from "./ReviewPanel";
import SummaryPanel, { hasDraft } from "./SummaryPanel";
import { locale, tr } from "./i18n";

type Tab = "files" | "review" | "summary";
type Props = {
  project: Project;
  number: number;
  provider?: string;
  close: () => void;
  openSettings: () => void;
  tasksChanged: () => Promise<unknown>;
};

const fileStatus = (): Record<string, [string, string]> => ({
  added: ["A", tr.common.added],
  modified: ["M", tr.common.modified],
  removed: ["D", tr.common.removed],
  renamed: ["R", tr.common.renamed],
  copied: ["R", tr.common.copied],
  changed: ["M", tr.pulls.changed],
});

export default function PrView({ project, number, provider = "github", close, openSettings, tasksChanged }: Props) {
  const isGitLab = provider === "gitlab";
  const label = isGitLab ? "GitLab" : "GitHub";
  const shortNoun = isGitLab ? "MRs" : "PRs";
  const [data, setData] = useState<{ pull: Pull; files: PullFile[] } | null>(null);
  const [error, setError] = useState("");
  const [results, setResults] = useState<{ review: Stored | null; summary: Stored | null }>({ review: null, summary: null });
  const [view, setView] = useState<SettingsView | null>(null);
  const [tab, setTab] = useState<Tab>("files");
  const [target, setTarget] = useState<{ file: string; line: number | null } | null>(null);
  const jobOf = useJobs();
  const review = jobOf(project.id, number, "review");
  const summary = jobOf(project.id, number, "summary");
  const root = useRef<HTMLDivElement>(null);

  const load = useCallback(() => {
    setError("");
    ai.pullDetail(project.id, number).then(setData, (e) => setError(String(e)));
  }, [project.id, number]);
  const loadResults = useCallback(() => ai.results(project.id, number).then(setResults, (e) => setError(String(e))), [project.id, number]);

  useEffect(() => {
    load();
    ai.settings().then(setView, () => {});
    root.current?.focus();
  }, [load]);
  // Relê o que foi guardado quando um pedido termina.
  useEffect(() => {
    loadResults();
  }, [loadResults, review?.running, summary?.running]);

  const using = (kind: AiKind) => {
    const action = view?.settings[kind];
    const name = view?.providers.find((p) => p.id === action?.provider)?.name;
    return action && name ? `${name}${action.model ? ` · ${action.model}` : ""}` : "";
  };

  const [replacing, setReplacing] = useState(false);

  function run(kind: AiKind, confirmed = false) {
    setTab(kind);
    // Gerar de novo não apaga sem aviso um texto que você editou.
    if (kind === "summary" && !confirmed && (results.summary?.edited || hasDraft(project.id, number))) {
      setReplacing(true);
      return;
    }
    setReplacing(false);
    startJob(project.id, number, kind);
  }

  const findings = results.review?.review?.findings ?? [];
  const pull = data?.pull;

  return (
    <div
      className="viewer pr-view"
      role="dialog"
      aria-label={`Pull request ${number}`}
      tabIndex={-1}
      ref={root}
      onKeyDown={(e) => e.key === "Escape" && !(e.target as HTMLElement).closest("textarea, input") && close()}
    >
      <header>
        <button onClick={close} title={tr.pulls.backEsc}>
          <IconArrowLeft size={14} />
          {shortNoun}
        </button>
        <div className="grow">
          <div className="pr-title">
            <strong>{pull?.title ?? tr.common.loading}</strong> <span className="muted mono">#{number}</span>
          </div>
          {pull && (
            <div className="muted small wrap">
              {pull.author} · <span className="mono">{pull.head}</span> → <span className="mono">{pull.base}</span>
              {pull.commits != null && <> · {tr.pulls.commits(pull.commits)}</>} · <b className="plus">+{pull.additions ?? 0}</b>{" "}
              {tr.pulls.updated(pull.deletions ?? 0, ago(pull.updated_at))}
            </div>
          )}
        </div>
        {pull && (
          <>
            <button onClick={() => openUrl(pull.url)}>
              <IconExternalLink size={14} />
              {label}
            </button>
            <button disabled={!!summary?.running} title={using("summary")} onClick={() => run("summary")}>
              <IconSparkles size={14} />
              {results.summary ? tr.pulls.redoSummary : tr.pulls.generateSummary}
            </button>
            <button className="primary" disabled={!!review?.running} title={using("review")} onClick={() => run("review")}>
              <IconSparkles size={14} />
              {results.review ? tr.pulls.redoCodeReview : tr.common.codeReview}
            </button>
          </>
        )}
      </header>

      <div className="tabs">
        <button className={tab === "files" ? "active" : ""} onClick={() => setTab("files")}>
          {tr.common.changes(data?.files.length ?? "…")}
        </button>
        <button className={tab === "review" ? "active" : ""} onClick={() => setTab("review")}>
          {tr.common.codeReview} {review?.running ? <span className="spinner" /> : results.review ? `(${findings.length})` : ""}
        </button>
        <button className={tab === "summary" ? "active" : ""} onClick={() => setTab("summary")}>
          {tr.pulls.summary} {summary?.running ? <span className="spinner" /> : results.summary ? "✓" : ""}
        </button>
      </div>

      {error && (
        <div role="alert" className="banner danger">
          <span className="grow wrap">{error}</span>
          <button onClick={load}>{tr.common.tryAgain2}</button>
        </div>
      )}
      {replacing && (
        <div className="banner warning" role="alertdialog">
          <span className="grow">{tr.pulls.generatingAgainReplacesSummaryYouEdited}</span>
          <button onClick={() => run("summary", true)}>{tr.pulls.replace}</button>
          <button onClick={() => setReplacing(false)}>{tr.pulls.keepMine}</button>
        </div>
      )}
      {[review, summary].map(
        (job) =>
          job && (
            <JobBanner
              key={job.kind}
              job={job}
              using={using(job.kind)}
              cancel={() => cancelJob(project.id, number, job.kind)}
              dismiss={() => dismissJob(project.id, number, job.kind)}
              openSettings={() => {
                close();
                openSettings();
              }}
            />
          ),
      )}

      {!data && !error && <div className="empty muted pr-empty">{tr.pulls.downloadingThePullRequest}</div>}

      {data && tab === "files" && <Files files={data.files} findings={findings} target={target} body={data.pull.body} />}

      {data && tab === "review" && (
        <ReviewPanel
          stored={results.review}
          head={data.pull.head_sha}
          using={using("review")}
          running={!!review?.running}
          run={() => run("review")}
          files={data.files.map((f) => f.filename)}
          goTo={(finding) => {
            setTarget({ file: finding.file, line: finding.line });
            setTab("files");
          }}
          createTasks={async (indexes) => {
            const created = await ai.createTasks(project.id, number, indexes, data.pull.url);
            await Promise.all([loadResults(), tasksChanged()]);
            return created;
          }}
          commentPreview={(indexes) => ai.commentPreview(project.id, number, indexes)}
          postComment={async (indexes, body, repeat) => {
            const posted = await ai.postComment(project.id, number, indexes, body, repeat);
            await loadResults();
            return posted;
          }}
        />
      )}

      {data && (
        <SummaryPanel
          hidden={tab !== "summary"}
          projectId={project.id}
          number={number}
          stored={results.summary}
          head={data.pull.head_sha}
          using={using("summary")}
          running={!!summary?.running}
          run={() => run("summary")}
          changed={loadResults}
          published={load}
        />
      )}
    </div>
  );
}

function JobBanner(props: { job: Job; using: string; cancel: () => void; dismiss: () => void; openSettings: () => void }) {
  const { job } = props;
  const [, setTick] = useState(0);
  useEffect(() => {
    if (!job.running) return;
    const timer = setInterval(() => setTick((n) => n + 1), 1000);
    return () => clearInterval(timer);
  }, [job.running]);
  const seconds = Math.floor((Date.now() - job.started) / 1000);
  const name = job.kind === "review" ? tr.common.codeReview : tr.pulls.summary;

  if (job.error)
    return (
      <div role="alert" className="banner danger">
        <span className="grow wrap">
          <b>{tr.pulls.notCompleted(name)}</b> {job.error}
        </span>
        <button onClick={props.openSettings}>{tr.common.aiIntegrations}</button>
        <button onClick={props.dismiss}>{tr.common.close}</button>
      </div>
    );

  return (
    <div className="banner working" role="status">
      <span className="spinner" />
      <span className="grow wrap">
        <b>{job.stage}</b>
        <span className="muted">
          {" "}
          · {props.using} · {Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, "0")}
          {job.chars > 0 && tr.pulls.charactersReceived(job.chars.toLocaleString(locale()))}
        </span>
      </span>
      <span className="muted small">{tr.pulls.youCanCloseThisScreenWork}</span>
      <button onClick={props.cancel}>{tr.common.cancel}</button>
      <span className="progress" />
    </div>
  );
}

function Files(props: { files: PullFile[]; findings: Finding[]; target: { file: string; line: number | null } | null; body: string }) {
  const [path, setPath] = useState(props.target?.file ?? props.files[0]?.filename);
  const [split, setSplit] = useState(() => (localStorage.getItem("diff.split") ?? String(window.innerWidth >= 1100)) === "true");
  const [wrap, setWrap] = useState(() => localStorage.getItem("diff.wrap") !== "false");
  const [description, setDescription] = useState(false);
  const body = useRef<HTMLDivElement>(null);
  const file = props.files.find((f) => f.filename === path) ?? props.files[0];
  const parsed = useMemo(() => (file?.patch ? parseDiff(file.patch, file.filename) : null), [file]);

  useEffect(() => {
    if (props.target) setPath(props.target.file);
  }, [props.target]);

  // Leva até a linha do achado; sem linha, ao topo do arquivo.
  useEffect(() => {
    const box = body.current;
    if (!box) return;
    const note = props.target?.file === file?.filename ? box.querySelector<HTMLElement>(`[data-line="${props.target?.line}"]`) : null;
    box.scrollTo({ top: note ? Math.max(0, note.offsetTop - 120) : 0 });
  }, [file, props.target, split]);

  const mine = props.findings.filter((f) => f.file === file?.filename);
  const visible = new Set(parsed?.hunks.flatMap((h) => h.lines.map((l) => l.new)));
  const notes = new Map<number, ReactNode[]>();
  for (const f of mine) {
    if (f.line !== null && visible.has(f.line)) notes.set(f.line, [...(notes.get(f.line) ?? []), <Note key={notes.get(f.line)?.length ?? 0} finding={f} />]);
  }
  // Achados sem linha, ou de uma linha fora do diff, ficam no topo.
  const loose = mine.filter((f) => f.line === null || !visible.has(f.line));

  const toggle = (key: string, value: boolean, set: (v: boolean) => void) => {
    localStorage.setItem(key, String(value));
    set(value);
  };

  const folders = new Map<string, PullFile[]>();
  for (const f of props.files) {
    const folder = f.filename.slice(0, f.filename.lastIndexOf("/") + 1);
    folders.set(folder, [...(folders.get(folder) ?? []), f]);
  }

  return (
    <div className="pr-files">
      <aside>
        <div className="tree">
          {[...folders].map(([folder, list]) => (
            <div key={folder}>
              {folder && <div className="folder mono muted">{folder}</div>}
              {list.map((f) => {
                const [code, label] = fileStatus()[f.status] ?? ["M", f.status];
                const count = props.findings.filter((x) => x.file === f.filename);
                return (
                  <div key={f.filename} className={"entry" + (f === file ? " active" : "")}>
                    <button title={f.filename} onClick={() => setPath(f.filename)}>
                      <span className={"badge " + code} title={label}>
                        {code}
                      </span>
                      <span className="name grow">{f.filename.slice(folder.length)}</span>
                      {count.length > 0 && (
                        <span className={"pill sev " + count[0].severity} title={tr.pulls.codeReviewFindings}>
                          {count.length}
                        </span>
                      )}
                      <span className="stat mono">
                        <b className="plus">+{f.additions}</b> <b className="minus">−{f.deletions}</b>
                      </span>
                    </button>
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      </aside>
      <section>
        <div className="row pr-toolbar">
          <div className="mono wrap grow">
            {file?.previous_filename && <span className="muted">{file.previous_filename} → </span>}
            {file?.filename}
          </div>
          {props.body.trim() && (
            <button className={description ? "toggled" : ""} onClick={() => setDescription(!description)}>
              {tr.pulls.prDescription}
            </button>
          )}
          <div className="segmented" role="group" aria-label={tr.common.layout}>
            <button className={split ? "active" : ""} onClick={() => toggle("diff.split", true, setSplit)}>
              {tr.common.sideBySide}
            </button>
            <button className={split ? "" : "active"} onClick={() => toggle("diff.split", false, setSplit)}>
              {tr.common.unified}
            </button>
          </div>
          <label className="check small">
            <input type="checkbox" checked={wrap} onChange={(e) => toggle("diff.wrap", e.target.checked, setWrap)} />
            {tr.common.wrapLines}
          </label>
        </div>
        <div className={"code-view" + (split ? " split" : "") + (wrap ? " wrap-lines" : "")} ref={body}>
          {description && (
            <div className="note">
              <Markdown text={props.body} />
            </div>
          )}
          {loose.map((f, i) => (
            <div key={i} className="note">
              <Note finding={f} />
            </div>
          ))}
          {parsed && <DiffView key={file.filename} parsed={parsed} split={split} notes={notes} />}
          {file && !file.patch && (
            <div className="empty muted">
              {file.status === "renamed" && !file.additions && !file.deletions
                ? tr.pulls.fileRenamedNoContentChanges
                : tr.pulls.platformDoesNotShowThisFiles}
            </div>
          )}
        </div>
      </section>
    </div>
  );
}

function Note({ finding }: { finding: Finding }) {
  return (
    <div className={"finding-note " + finding.severity}>
      <div>
        <span className={"pill sev " + finding.severity}>{SEVERITY_NAMES[finding.severity]}</span> <strong>{finding.title}</strong>
        {finding.line !== null && <span className="muted small"> {tr.pulls.line(finding.line)}</span>}
      </div>
      <Markdown text={finding.description} />
    </div>
  );
}
