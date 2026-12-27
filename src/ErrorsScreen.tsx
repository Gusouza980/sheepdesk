// Central de erros: a lista, um erro e o que vigiar. Agrupar, contar e avisar é com o Rust.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { InitialLaunch } from "./AiSessionsTab";
import type { Project } from "./api";
import Empty from "./Empty";
import ErrorWatches from "./ErrorWatches";
import type { ExplainRequest } from "./Explain";
import { IconAlert, IconArrowLeft, IconCheck, IconCopy, IconEye, IconEyeOff, IconLogs, IconRefresh, IconRotateCcw, IconSearch, IconServer, IconSparkles, IconTasks } from "./Icons";
import { errorsApi, makeTask, toTask, errorTitle, onErrorsChange, sourceLabel, type ErrorDetail, type ErrorItem, type ErrorList, type ErrorStatus } from "./errors";
import { stageOf } from "./job";
import { EnvBadge } from "./OnlinePanel";
import { ago, type Server } from "./servers";
import { isoDate, locale, tr } from "./i18n";

type Props = {
  projects: Project[];
  servers: Server[];
  serversChanged: () => void;
  openLogs: (project: number) => void;
  openServer: (id: number) => void;
  startWork: (launch: InitialLaunch) => void;
  explain: (request: ExplainRequest) => void;
  addProject: () => void;
};

const PAGE = 100;
const DAYS = 14;
const number = (n: number) => n.toLocaleString(locale());
const full = (secs: number) => new Date(secs * 1000).toLocaleString(locale(), { dateStyle: "short", timeStyle: "short" });

function Mark({ e }: { e: ErrorItem }) {
  if (e.status === "resolved") return <span className="tag">{tr.errors.isResolved}</span>;
  if (e.status === "ignored") return <span className="tag">{tr.errors.isIgnored}</span>;
  if (e.mark === "new") return <span className="tag err-new">{tr.errors.isNew}</span>;
  if (e.mark === "back") return <span className="tag warn">{tr.errors.isBack}</span>;
  return null;
}

export default function ErrorsScreen(props: Props) {
  const [tab, setTab] = useState<"list" | "watch">("list");
  const [data, setData] = useState<ErrorList | null>(null);
  const [error, setError] = useState("");
  const [open, setOpen] = useState<number | null>(null);
  const [status, setStatus] = useState<ErrorStatus>("open");
  const [origin, setOrigin] = useState("");
  const [query, setQuery] = useState("");
  const [shown, setShown] = useState(PAGE);
  const [checking, setChecking] = useState(false);
  /** A linha de onde o detalhe abriu: o foco volta para ela. */
  const from = useRef<number | null>(null);

  const load = useCallback(() => {
    errorsApi.list().then(
      (d) => {
        setData(d);
        setError("");
      },
      (e) => setError(String(e)),
    );
  }, []);
  useEffect(() => {
    load();
    // O horário e o estado das leituras mudam mesmo sem erro novo.
    const timer = window.setInterval(load, 30_000);
    const off = onErrorsChange(load);
    return () => {
      window.clearInterval(timer);
      off();
    };
  }, [load]);
  useEffect(() => {
    if (open === null && from.current !== null) {
      document.getElementById(`err-${from.current}`)?.focus();
      from.current = null;
    }
  }, [open]);

  const origins = useMemo(() => {
    const all = new Map<string, string>();
    data?.items.forEach((e) => all.set(`${e.owner}:${e.owner_id}`, e.name));
    return [...all].sort((a, b) => a[1].localeCompare(b[1]));
  }, [data]);
  const totals = useMemo(() => {
    const n = { open: 0, resolved: 0, ignored: 0 };
    data?.items.forEach((e) => n[e.status]++);
    return n;
  }, [data]);
  const list = useMemo(() => {
    const text = query.trim().toLowerCase();
    return (data?.items ?? []).filter(
      (e) => e.status === status && (!origin || origin === `${e.owner}:${e.owner_id}`) && (!text || `${e.kind} ${e.message} ${e.place} ${e.name} ${e.source}`.toLowerCase().includes(text)),
    );
  }, [data, status, origin, query]);

  async function check() {
    setChecking(true);
    try {
      await errorsApi.check();
      load();
    } catch (e) {
      setError(String(e));
    }
    setChecking(false);
  }

  if (open !== null)
    return (
      <Detail
        {...props}
        id={open}
        close={() => {
          from.current = open;
          setOpen(null);
          load();
        }}
      />
    );

  const stopped = data?.stopped.join(", ") ?? "";
  const marks = (data?.counts.new ?? 0) + (data?.counts.back ?? 0);
  return (
    <div className="stack err">
      <div className="row err-bar">
        <div className="segmented" role="group" aria-label={tr.errors.title}>
          <button type="button" aria-pressed={tab === "list"} className={tab === "list" ? "active" : ""} onClick={() => setTab("list")}>{tr.errors.listTab}</button>
          <button type="button" aria-pressed={tab === "watch"} className={tab === "watch" ? "active" : ""} onClick={() => setTab("watch")}>{tr.errors.watchTab}</button>
        </div>
        <span className="grow" />
        {tab === "list" && marks > 0 && <button type="button" className="ghost" onClick={() => void errorsApi.see(null).then(load, (e) => setError(String(e)))}>{tr.errors.seeAll}</button>}
        {tab === "list" && data?.counts.watching && (
          <button type="button" disabled={checking} onClick={() => void check()}>
            {checking ? <span className="spinner" /> : <IconRefresh size={14} />}
            {checking ? tr.errors.checking : tr.errors.check}
          </button>
        )}
      </div>

      {error && <div role="alert" className="banner danger"><IconAlert size={16} /><span className="grow">{error}</span></div>}

      {tab === "watch" ? (
        <ErrorWatches servers={props.servers} serversChanged={props.serversChanged} addProject={props.addProject} openServers={props.openServer} />
      ) : !data ? (
        !error && <div className="row muted small"><span className="spinner" /><span>{tr.app.loadingScreen}</span></div>
      ) : data.items.length === 0 ? (
        !data.counts.watching ? (
          <Empty icon={<IconAlert size={30} />} title={tr.errors.emptyTitle} text={tr.errors.emptyText}>
            <button type="button" className="primary" onClick={() => setTab("watch")}><IconEye size={14} />{tr.errors.choose}</button>
          </Empty>
        ) : stopped ? (
          <Empty icon={<IconEyeOff size={30} />} title={tr.errors.unsureTitle} text={tr.errors.unsureText(stopped)}>
            <button type="button" className="primary" onClick={() => setTab("watch")}>{tr.errors.seeWatch}</button>
          </Empty>
        ) : (
          <Empty icon={<IconCheck size={30} />} title={tr.errors.cleanTitle} text={tr.errors.cleanText} />
        )
      ) : (
        <>
          {stopped && (
            <div className="banner warning">
              <IconEyeOff size={16} />
              <span className="grow">{tr.errors.stopped(stopped)}</span>
              <button type="button" onClick={() => setTab("watch")}>{tr.errors.seeWatch}</button>
            </div>
          )}
          <div className="toolbar-card">
            <label className="err-search grow">
              <IconSearch size={14} />
              <input type="search" aria-label={tr.errors.search} placeholder={tr.errors.search} value={query} onChange={(e) => { setQuery(e.target.value); setShown(PAGE); }} />
            </label>
            {origins.length > 1 && (
              <select aria-label={tr.errors.origin} value={origin} onChange={(e) => setOrigin(e.target.value)}>
                <option value="">{tr.errors.allOrigins}</option>
                {origins.map(([key, name]) => <option key={key} value={key}>{name}</option>)}
              </select>
            )}
            <div className="segmented" role="group" aria-label={tr.errors.state}>
              {(["open", "resolved", "ignored"] as const).map((s) => (
                <button key={s} type="button" aria-pressed={status === s} className={status === s ? "active" : ""} onClick={() => { setStatus(s); setShown(PAGE); }}>
                  {tr.errors[s]} <span className="muted">{number(totals[s])}</span>
                </button>
              ))}
            </div>
          </div>

          {list.length === 0 ? (
            <div className="row muted">
              <span>{tr.errors.noneFilter}</span>
              {(query || origin) && <button type="button" className="ghost" onClick={() => { setQuery(""); setOrigin(""); }}>{tr.errors.clearFilters}</button>}
            </div>
          ) : (
            <ul className="team-list">
              {list.slice(0, shown).map((e) => (
                <li key={e.id} className="err-item">
                  <button type="button" id={`err-${e.id}`} className="team-row err-row" onClick={() => setOpen(e.id)}>
                    <span className="team-what">
                      <span className="row err-title"><b>{errorTitle(e)}</b><Mark e={e} /></span>
                      {e.kind && e.message && <span className="err-message small">{e.message}</span>}
                      <span className="row muted small err-where">
                        <span>{e.name}</span>
                        {e.environment && <EnvBadge environment={e.environment} />}
                        <span className="ellipsis">{sourceLabel(e.source)}</span>
                      </span>
                    </span>
                    <span className="err-count" title={e.at_least ? tr.errors.atLeastTitle : tr.errors.timesTitle}>
                      <b>{tr.errors.times(number(e.count), e.at_least)}</b> <span className="muted small">{tr.errors.occurrences(e.count)}</span>
                      <span className="muted small" title={full(e.last_at)}>{tr.errors.lastSeen(ago(e.last_at))}</span>
                    </span>
                  </button>
                  {e.status === "open" && (e.task_id ? <span className="muted small err-to">{tr.errors.hasTask}</span> : <button type="button" className="ghost err-to" title={tr.errors.createTaskOf(errorTitle(e))} aria-label={tr.errors.createTaskOf(errorTitle(e))} onClick={() => void toTask(e.id, () => setOpen(e.id)).then(load)}><IconTasks size={14} />{tr.errors.createTask}</button>)}
                </li>
              ))}
            </ul>
          )}
          {list.length > shown && <button type="button" onClick={() => setShown(shown + PAGE)}>{tr.errors.more(Math.min(PAGE, list.length - shown))}</button>}
        </>
      )}
    </div>
  );
}

function Detail({ id, close, ...props }: Props & { id: number; close: () => void }) {
  const [e, setE] = useState<ErrorDetail | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [project, setProject] = useState<number | null>(null);
  const [copied, setCopied] = useState(false);
  const back = useRef<HTMLButtonElement>(null);

  const load = useCallback(
    () =>
      errorsApi.detail(id).then(
        (d) => {
          setE(d);
          setProject((p) => (d.projects.some((x) => x.id === p) ? p : (d.projects[0]?.id ?? null)));
        },
        (e) => setError(String(e)),
      ),
    [id],
  );
  useEffect(() => {
    // Primeiro o detalhe, com a marca de novo; depois ele deixa de contar no menu.
    void load().then(() => errorsApi.see(id).catch(() => {}));
    back.current?.focus();
  }, [id, load]);

  async function run(work: () => Promise<unknown>) {
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (x) {
      setError(String(x));
    }
    setBusy(false);
  }
  const set = (status: ErrorStatus) => void run(() => errorsApi.setStatus(id, status).then(load));

  const top = (
    <div className="row">
      <button type="button" className="ghost" ref={back} onClick={close}><IconArrowLeft size={14} />{tr.errors.back}</button>
    </div>
  );
  const problem = error && <div role="alert" className="banner danger"><IconAlert size={16} /><span className="grow">{error}</span></div>;
  if (!e) return <div className="stack err">{top}{problem || <div className="row muted small"><span className="spinner" /><span>{tr.app.loadingScreen}</span></div>}</div>;

  const server = e.owner === "server";
  const stage = e.work && stageOf(e.work);
  const merged = e.status === "open" && e.work?.work.pull?.state === "merged";
  const canAi = project !== null && !e.ai_blocked;
  const docker = e.source.startsWith("docker:");
  const openWork = () => e.work && props.startWork({ projectId: e.work.project_id, open: e.work.id });
  const fix = () =>
    run(async () => {
      if (project === null) return;
      const prompt = await errorsApi.fixPrompt(e.id, project);
      const name = errorTitle(e).toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 36);
      props.startWork({ projectId: project, prompt, branch: `fix/${name || "log"}-${e.id}`, errorId: e.id });
    });

  // A última quinzena, com os dias sem erro, para o vazio também aparecer.
  const byDay = new Map(e.days);
  const days = Array.from({ length: DAYS }, (_, i) => {
    const d = new Date(`${e.today}T12:00:00Z`);
    d.setUTCDate(d.getUTCDate() - (DAYS - 1 - i));
    const day = d.toISOString().slice(0, 10);
    return { day, n: byDay.get(day) ?? 0 };
  });
  const most = Math.max(1, ...days.map((d) => d.n));

  return (
    <div className="stack err">
      {top}
      {problem}
      <header className="err-head">
        <div className="row err-title"><h2>{errorTitle(e)}</h2><Mark e={e} /></div>
        {e.kind && e.message && <p className="err-full">{e.message}</p>}
        <div className="row muted small err-where">
          <span>{e.name}</span>
          {e.environment && <EnvBadge environment={e.environment} />}
          {e.place && <span className="mono err-place" title={e.place}>{e.place}</span>}
        </div>
      </header>

      {merged && (
        <div className="banner success">
          <IconCheck size={16} />
          <span className="grow">{tr.errors.merged}</span>
        </div>
      )}
      {server && e.ai_blocked ? (
        <div className="banner info"><IconAlert size={16} /><span className="grow">{tr.errors.aiBlocked}</span></div>
      ) : (
        server && project === null && <div className="banner info"><IconAlert size={16} /><span className="grow">{tr.errors.noProject}</span></div>
      )}

      <div className="row err-actions">
        {e.status !== "open" ? (
          <button type="button" className="primary" disabled={busy} onClick={() => set("open")}><IconRotateCcw size={14} />{tr.errors.reopen}</button>
        ) : merged ? (
          <button type="button" className="primary" disabled={busy} onClick={() => set("resolved")}><IconCheck size={14} />{tr.errors.markResolved}</button>
        ) : e.work ? (
          <button type="button" className="primary" onClick={openWork}><IconSparkles size={14} />{tr.errors.seeWork}</button>
        ) : canAi ? (
          <button type="button" className="primary" disabled={busy} onClick={() => void fix()}><IconSparkles size={14} />{tr.errors.fix}</button>
        ) : (
          server && <button type="button" className="primary" onClick={() => props.openServer(e.owner_id)}><IconServer size={14} />{tr.errors.seeServer}</button>
        )}
        {merged && <button type="button" onClick={openWork}>{tr.errors.seeWork}</button>}
        {!e.work && canAi && e.projects.length > 1 && (
          <label className="row small err-in">
            {tr.errors.fixIn}
            <select value={project ?? ""} onChange={(x) => setProject(Number(x.target.value))}>
              {e.projects.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          </label>
        )}
        {canAi && project !== null && (
          <button type="button" onClick={() => props.explain({ projectId: project, title: tr.errors.explainTitle, collect: () => errorsApi.explainText(e.id, project) })}>{tr.errors.explain}</button>
        )}
        {!server && docker && <button type="button" onClick={() => props.openLogs(e.owner_id)}><IconLogs size={14} />{tr.errors.seeLog}</button>}
        {server && canAi && <button type="button" onClick={() => props.openServer(e.owner_id)}><IconServer size={14} />{tr.errors.seeServer}</button>}
        {project !== null && (
          <button
            type="button"
            disabled={busy || !!e.task_id}
            onClick={() =>
              void run(async () => {
                await makeTask(e, project);
                await load();
              })
            }
          >
            <IconTasks size={14} />{e.task_id ? tr.errors.hasTask : tr.errors.createTask}
          </button>
        )}
        {e.status === "open" && !merged && <button type="button" disabled={busy} onClick={() => set("resolved")}><IconCheck size={14} />{tr.errors.resolve}</button>}
        {e.status === "open" && <button type="button" className="ghost" title={tr.errors.ignoreHint} disabled={busy} onClick={() => set("ignored")}>{tr.errors.ignore}</button>}
      </div>

      {e.work && stage && (
        <button type="button" className="err-work" onClick={openWork}>
          <IconSparkles size={15} />
          <span className="grow"><b>{tr.errors.workIs}: {tr.job.step[stage.step]}</b> <span className="muted small">{tr.job.why[stage.why]}</span></span>
          <span className="mono small muted ellipsis">{e.work.branch}</span>
        </button>
      )}

      <div className="err-grid">
        <dl className="err-facts">
          <div><dt>{tr.errors.total}</dt><dd title={e.at_least ? tr.errors.atLeastTitle : tr.errors.timesTitle}>{tr.errors.times(number(e.count), e.at_least)}</dd></div>
          <div><dt>{tr.errors.first}</dt><dd title={full(e.first_at)}>{ago(e.first_at)}</dd></div>
          <div><dt>{tr.errors.last}</dt><dd title={full(e.last_at)}>{ago(e.last_at)}</dd></div>
        </dl>
        <figure className="err-days">
          <figcaption className="muted small">{tr.errors.perDay} · {tr.errors.lastDays(DAYS)}</figcaption>
          <ol>
            {days.map((d) => (
              <li key={d.day} title={tr.errors.perDayText(isoDate(d.day, false), d.n)}>
                <span className="sr-only">{tr.errors.perDayText(isoDate(d.day, false), d.n)}</span>
                <i aria-hidden="true" className={d.n ? "" : "none"} style={{ height: `${d.n ? Math.max(8, (d.n / most) * 100) : 0}%` }} />
              </li>
            ))}
          </ol>
          <div className="row between muted small" aria-hidden="true"><span>{isoDate(days[0].day, false)}</span><span>{isoDate(e.today, false)}</span></div>
        </figure>
      </div>

      {e.places.length > 0 && (
        <section>
          <h3>{tr.errors.where}</h3>
          <ul className="err-places">
            {e.places.map(([source, n]) => <li key={source}><span className="ellipsis" title={source}>{sourceLabel(source)}</span><span className="muted">{number(n)}</span></li>)}
          </ul>
        </section>
      )}

      <section>
        <div className="row between">
          <h3>{tr.errors.sample}</h3>
          <button
            type="button"
            className="ghost"
            onClick={() => {
              void navigator.clipboard.writeText(e.sample);
              setCopied(true);
              window.setTimeout(() => setCopied(false), 1500);
            }}
          >
            {copied ? <IconCheck size={13} /> : <IconCopy size={13} />}{copied ? tr.common.copied : tr.errors.copy}
          </button>
        </div>
        <pre className="err-sample mono" tabIndex={0} aria-label={tr.errors.sample}>{e.sample}</pre>
        <p className="muted small">{tr.errors.sampleHint}</p>
      </section>
    </div>
  );
}
