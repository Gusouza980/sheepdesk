import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  IconAlert,
  IconCalendar,
  IconCheck,
  IconChevronRight,
  IconEdit,
  IconGitBranch,
  IconPlus,
  IconPullRequest,
  IconRefresh,
  IconSettings,
  IconSparkles,
  IconSun,
  IconTasks,
  IconUsers,
} from "./Icons";
import type { ErrorCounts } from "./errors";
import Empty from "./Empty";
import { statusText, type RoutineRun } from "./routines";
import { locale, tr } from "./i18n";

type Kind =
  | "approval"
  | "review"
  | "pull_blocked"
  | "task_overdue"
  | "task_today"
  | "ai_done"
  | "ai_failed"
  | "merged"
  | "commits"
  | "dirty"
  | "unpushed"
  | "behind";

export type DigestTarget =
  | { type: "project" | "git" }
  | { type: "session"; id?: string }
  | { type: "pull"; number: number }
  | { type: "task"; id: number; column: number };

export type DigestItem = {
  kind: Kind;
  project: number;
  name: string;
  title: string;
  detail: string;
  lines: string[];
  at: number | null;
  target: DigestTarget;
};

type Section = { items: DigestItem[]; total: number };

export type Digest = {
  day: string;
  generated_at: number;
  need: Section;
  happened: Section;
  remember: Section;
  yesterday: {
    commits: { project: number; name: string; count: number; subjects: string[] }[];
    tasks: { project: number; name: string; title: string; done: boolean; seconds: number }[];
    seconds: number;
  };
  fetched: { project: number; name: string; at: number | null }[];
  missing: { project: number; name: string; source: "git" | "pulls"; reason: string; detail: string }[];
  projects: number;
  /** Só existe aqui: o resumo do celular não leva isto. */
  errors: ErrorCounts;
  /** Também só aqui: o que as rotinas rodaram desde o último resumo. */
  routines: RoutineRun[];
};

type Prefs = { auto_open: boolean; push: boolean; push_at: number; ai: boolean };
type Setup = { prefs: Prefs; phone: { connected: boolean; push: boolean; devices: number | null; ready: boolean | null } };

const KINDS: Record<Kind, { label: string; tone: string; icon: typeof IconTasks }> = {
  approval: { get label() { return tr.digest.aiApproval; }, tone: "warn", icon: IconSparkles },
  review: { get label() { return tr.digest.reviewRequested; }, tone: "info", icon: IconPullRequest },
  pull_blocked: { get label() { return tr.digest.yourPr; }, tone: "danger", icon: IconPullRequest },
  task_overdue: { get label() { return tr.digest.overdueTask; }, tone: "danger", icon: IconTasks },
  task_today: { get label() { return tr.digest.taskDueToday; }, tone: "warn", icon: IconTasks },
  ai_done: { get label() { return tr.digest.aiFinished; }, tone: "ok", icon: IconSparkles },
  ai_failed: { get label() { return tr.digest.aiFailed; }, tone: "danger", icon: IconSparkles },
  merged: { get label() { return tr.digest.prMerged; }, tone: "ok", icon: IconCheck },
  commits: { get label() { return tr.digest.commitsFromOthers; }, tone: "", icon: IconUsers },
  dirty: { get label() { return tr.digest.uncommitted; }, tone: "", icon: IconEdit },
  unpushed: { get label() { return tr.digest.notPushed; }, tone: "", icon: IconGitBranch },
  behind: { get label() { return tr.digest.branchBehind; }, tone: "", icon: IconGitBranch },
};

/** Quantos itens cada bloco mostra antes do "Ver mais". */
const SHORT = 8;

// O último resumo e o parágrafo do dia ficam prontos para a próxima visita à tela.
let last: Digest | null = null;
let lastIntro: { day: string; text: string } | null = null;

const plural = (n: number, one: string, many: string) => `${n.toLocaleString(locale())} ${n === 1 ? one : many}`;
const toTime = (minutes: number) => `${String(Math.floor(minutes / 60)).padStart(2, "0")}:${String(minutes % 60).padStart(2, "0")}`;

function spent(seconds: number) {
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  return h ? `${h} h${m ? ` ${m} min` : ""}` : `${m} min`;
}

/** "hoje às 08:00", "ontem às 18:20", "12/12 às 09:10". */
function moment(secs: number) {
  const d = new Date(secs * 1000);
  const yesterday = new Date();
  yesterday.setDate(yesterday.getDate() - 1);
  const day =
    d.toDateString() === new Date().toDateString()
      ? tr.digest.today
      : d.toDateString() === yesterday.toDateString()
        ? tr.digest.yesterday
        : d.toLocaleDateString(locale(), { day: "2-digit", month: "2-digit" });
  return tr.digest.at(day, d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" }));
}

type Props = {
  /** Sessões da IA abertas aqui, esperando uma resposta. */
  waiting: DigestItem[];
  addProject: () => void;
  onOpen: (item: DigestItem) => void;
  onNeed: (count: number) => void;
  onOpenStandup: () => void;
  onOpenRemote: () => void;
  onOpenSettings: () => void;
  onOpenErrors: () => void;
  /** Sem execução: a lista de rotinas. */
  onOpenRoutine: (run?: number) => void;
};

export default function DigestScreen({ waiting, addProject, onOpen, onNeed, onOpenStandup, onOpenRemote, onOpenSettings, onOpenErrors, onOpenRoutine }: Props) {
  const [digest, setDigest] = useState<Digest | null>(last);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [setup, setSetup] = useState<Setup | null>(null);
  const [adjusting, setAdjusting] = useState(false);
  const [intro, setIntro] = useState<{ text: string; busy: boolean; error: string }>({ text: "", busy: false, error: "" });
  const busy = useRef(false);
  const need = useRef(onNeed);
  need.current = onNeed;

  const load = useCallback(async (force: boolean) => {
    if (busy.current) return;
    busy.current = true;
    setLoading(true);
    try {
      last = await invoke<Digest>("digest_get", { force });
      setDigest(last);
      need.current(last.need.total);
      setError("");
    } catch (e) {
      setError(String(e));
    }
    busy.current = false;
    setLoading(false);
  }, []);

  useEffect(() => {
    // Aberto (sozinho ou pelo botão), não abre de novo hoje.
    invoke("digest_opened").catch(() => {});
    invoke<Setup>("digest_setup").then(setSetup, () => {});
    void load(false);
  }, [load]);

  const write = useCallback(async (force: boolean) => {
    setIntro((i) => ({ ...i, busy: true, error: "" }));
    try {
      const text = (await invoke<string | null>("digest_intro", { force })) ?? "";
      if (last) lastIntro = { day: last.day, text };
      setIntro({ text, busy: false, error: "" });
    } catch (e) {
      setIntro({ text: "", busy: false, error: String(e) });
    }
  }, []);

  const day = digest?.day;
  const ai = setup?.prefs.ai ?? false;
  useEffect(() => {
    if (!day || !ai) return;
    if (lastIntro?.day === day) setIntro({ text: lastIntro.text, busy: false, error: "" });
    else void write(false);
  }, [day, ai, write]);

  async function save(change: Partial<Prefs>) {
    if (!setup) return;
    const prefs = { ...setup.prefs, ...change };
    setSetup({ ...setup, prefs });
    try {
      setSetup(await invoke<Setup>("digest_save", { prefs }));
    } catch (e) {
      setError(String(e));
      setSetup(await invoke<Setup>("digest_setup").catch(() => setup));
    }
  }

  const needed: Section = {
    items: [...waiting, ...(digest?.need.items ?? [])],
    total: waiting.length + (digest?.need.total ?? 0),
  };
  const date = digest ? new Date(`${digest.day}T12:00:00`).toLocaleDateString(locale(), { weekday: "long", day: "numeric", month: "long" }) : "";
  const rest = digest
    ? [
        digest.happened.total ? plural(digest.happened.total, tr.digest.updateSinceYesterday, tr.digest.updatesSinceYesterday) : "",
        digest.remember.total ? plural(digest.remember.total, tr.digest.reminder, tr.digest.reminders) : "",
      ].filter(Boolean)
    : [];
  const fetches = new Map(digest?.fetched.map((f) => [f.project, f.at]) ?? []);

  // Sem projeto não há o que resumir. Uma IA esperando num terminal geral ainda aparece.
  if (digest?.projects === 0 && !needed.total)
    return (
      <>
        {error && <div role="alert" className="banner danger">{error}</div>}
        <Empty icon={<IconSun size={30} />} title={tr.start.digestTitle} text={tr.start.digestText}>
          <button type="button" className="primary" onClick={addProject}>
            <IconPlus size={14} />
            {tr.app.addProject}
          </button>
        </Empty>
      </>
    );

  return (
    <div className="dg">
      <div className="dg-head">
        <div className="grow">
          <p className="dg-big">
            {!digest
              ? loading
                ? tr.digest.gatheringYourProjects
                : tr.common.dailyDigest
              : needed.total
                ? tr.digest.you(plural(needed.total, tr.digest.itemNeeds, tr.digest.itemsNeed))
                : digest.errors.new + digest.errors.back > 0
                  ? tr.errors.digestLook
                  : digest.routines.some((r) => r.attention || r.status === "failed")
                    ? tr.routines.digestLook
                    : tr.digest.nothingNeedsYouRightNow}
          </p>
          <p className="muted">
            {digest
              ? [date.charAt(0).toUpperCase() + date.slice(1), ...rest, loading ? tr.digest.refreshing : tr.digest.readAt(moment(digest.generated_at))].join(" · ")
              : tr.digest.prsTasksAiAndGitFrom}
          </p>
        </div>
        <button type="button" aria-expanded={adjusting} onClick={() => setAdjusting(!adjusting)}>
          <IconSettings size={14} />
          {tr.common.settings}
        </button>
        <button type="button" disabled={loading} onClick={() => void load(true)}>
          {loading ? <span className="spinner" /> : <IconRefresh size={14} />}
          {tr.common.refresh}
        </button>
      </div>

      {error && (
        <div role="alert" className="banner danger">
          <IconAlert size={17} />
          <span className="grow">{error}</span>
        </div>
      )}

      {adjusting && setup && <Adjust setup={setup} save={save} openRemote={onOpenRemote} openSettings={onOpenSettings} />}

      {ai && (intro.busy || intro.text || intro.error) && (
        <section className="dg-intro" aria-label={tr.digest.whereToStart}>
          <div className="row between">
            <span className="row">
              <IconSparkles size={15} className="ok" />
              <strong>{tr.digest.whereToStart}</strong>
              <span className="muted small">{tr.digest.writtenByAi}</span>
            </span>
            {!intro.busy && (
              <button type="button" className="ghost" onClick={() => void write(true)}>
                {intro.error ? tr.common.tryAgain2 : tr.digest.writeAgain}
              </button>
            )}
          </div>
          {intro.busy ? <p className="muted">{tr.digest.writing}</p> : intro.error ? <p className="muted">{tr.digest.couldNotWriteIt(intro.error)}</p> : <p>{intro.text}</p>}
        </section>
      )}

      {digest && digest.missing.length > 0 && (
        <details className="dg-missing">
          <summary>
            <IconAlert size={15} />
            {plural(new Set(digest.missing.map((m) => m.project)).size, tr.digest.projectWithMissingData, tr.digest.projectsWithMissingData)}
            <span className="muted small ellipsis grow">{[...new Set(digest.missing.map((m) => m.name))].join(", ")}</span>
            <IconChevronRight size={15} className="dg-turn" />
          </summary>
          <ul>
            {digest.missing.map((m) => (
              <li key={`${m.project}:${m.source}`} title={m.detail}>
                <strong>{m.name}</strong>
                <span className="muted">
                  {m.source === "pulls" ? "PRs" : "Git"}: {m.reason}
                </span>
                {/login|signed in/i.test(m.reason) && (
                  <button type="button" className="ghost" onClick={onOpenSettings}>
                    {tr.digest.setUp}
                  </button>
                )}
              </li>
            ))}
          </ul>
        </details>
      )}

      {digest && digest.errors.new + digest.errors.back > 0 && (
        <div className="banner warning">
          <IconAlert size={16} />
          <span className="grow">
            <b>{tr.errors.digestTitle}</b>{" "}
            {[digest.errors.new && tr.errors.digestNew(digest.errors.new), digest.errors.back && tr.errors.digestBack(digest.errors.back)].filter(Boolean).join(" · ")}
          </span>
          <button type="button" onClick={onOpenErrors}>{tr.errors.digestOpen}</button>
        </div>
      )}

      {digest && (
        <div className="dg-grid">
          <div className="dg-col">
            <Block title={tr.digest.needsYou} data={needed} none={tr.digest.noReviewsBlockedPrsTasksDue} fetches={fetches} onOpen={onOpen} />
            {digest.routines.length > 0 && <Routines runs={digest.routines} onOpen={onOpenRoutine} />}
            <Yesterday data={digest.yesterday} onOpenStandup={onOpenStandup} />
          </div>
          <div className="dg-col">
            <Block title={tr.digest.happenedSinceYesterday} data={digest.happened} none={tr.digest.nothingNewSinceYesterday} fetches={fetches} onOpen={onOpen} />
            <Block title={tr.digest.dontForget} data={digest.remember} none={tr.digest.everythingCommittedPushedAndUpTo} fetches={fetches} onOpen={onOpen} />
            {digest.fetched.length > 0 && (
              <details className="dg-fetch">
                <summary>{tr.digest.asFarAsGitCanSee}</summary>
                <p className="muted small">
                  {tr.digest.branchesBehindAndCommitsFromOthers}
                </p>
                <ul>
                  {[...digest.fetched]
                    .sort((a, b) => (a.at ?? 0) - (b.at ?? 0))
                    .map((f) => (
                      <li key={f.project}>
                        <span className="ellipsis">{f.name}</span>
                        <span className="muted small">{f.at ? moment(f.at) : tr.digest.noFetchSinceClone}</span>
                      </li>
                    ))}
                </ul>
              </details>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

/** O que as rotinas rodaram desde o último resumo. Uma falha aparece como falha. */
function Routines({ runs, onOpen }: { runs: RoutineRun[]; onOpen: (run?: number) => void }) {
  return (
    <section className="dg-block">
      <h2 title={tr.routines.digestText}>
        {tr.routines.digestTitle} <span className="muted">{runs.length}</span>
      </h2>
      <div className="dg-list">
        {runs.slice(0, SHORT).map((r) => {
          const tone = r.status === "failed" ? "danger" : r.attention || r.status === "blocked" || r.status === "interrupted" ? "warn" : "";
          return (
            <button type="button" key={r.id} className="dg-item" onClick={() => onOpen(r.id)}>
              <span className={`dg-ic ${tone}`}><IconCalendar size={15} /></span>
              <span className="dg-text">
                <span className="dg-kind">
                  <b className={tone}>{statusText(r)}</b>
                  <span className="ellipsis">{r.project}</span>
                </span>
                <span className="dg-title">{r.routine}</span>
                {r.summary && <span className="dg-detail">{r.summary}</span>}
              </span>
              <IconChevronRight size={15} className="dg-go" />
            </button>
          );
        })}
        {runs.length > SHORT && <button type="button" className="dg-more" onClick={() => onOpen()}>{tr.routines.digestAll}</button>}
      </div>
    </section>
  );
}

function Block(props: { title: string; data: Section; none: string; fetches: Map<number, number | null>; onOpen: (item: DigestItem) => void }) {
  const [all, setAll] = useState(false);
  const { items, total } = props.data;
  const shown = all ? items : items.slice(0, SHORT);
  return (
    <section className="dg-block">
      <h2>
        {props.title} <span className="muted">{total}</span>
      </h2>
      {!items.length ? (
        <p className="muted">{props.none}</p>
      ) : (
        <div className="dg-list">
          {shown.map((item, n) => {
            const kind = KINDS[item.kind];
            const Icon = kind.icon;
            // Estes dois só enxergam até o último fetch: o item diz de quando ele é.
            const fetch = item.kind === "commits" || item.kind === "behind" ? props.fetches.get(item.project) : undefined;
            const detail = item.kind === "approval" && item.target.type === "project" ? tr.digest.requestedFromYourPhoneReplyThere : item.detail;
            return (
              <button type="button" key={n} className="dg-item" onClick={() => props.onOpen(item)}>
                <span className={`dg-ic ${kind.tone}`}>
                  <Icon size={15} />
                </span>
                <span className="dg-text">
                  <span className="dg-kind">
                    <b className={kind.tone}>{kind.label}</b>
                    <span className="ellipsis">{item.name}</span>
                  </span>
                  <span className="dg-title">{item.title}</span>
                  {detail && <span className="dg-detail">{detail}</span>}
                  {item.lines.slice(0, 3).map((line, i) => (
                    <span key={i} className="dg-detail ellipsis">
                      {line}
                    </span>
                  ))}
                  {fetch !== undefined && <span className="dg-detail faint">{fetch ? tr.digest.lastFetch(moment(fetch)) : tr.digest.noFetchSinceClone2}</span>}
                </span>
                <IconChevronRight size={15} className="dg-go" />
              </button>
            );
          })}
          {items.length > SHORT && (
            <button type="button" className="dg-more" aria-expanded={all} onClick={() => setAll(!all)}>
              {all ? tr.digest.showLess : tr.digest.showMore(items.length - SHORT)}
            </button>
          )}
        </div>
      )}
      {all && total > items.length && (
        <p className="muted small">
          {tr.digest.showingOf(items.length, total)}
        </p>
      )}
    </section>
  );
}

function Yesterday({ data, onOpenStandup }: { data: Digest["yesterday"]; onOpenStandup: () => void }) {
  const commits = data.commits.reduce((n, c) => n + c.count, 0);
  return (
    <section className="dg-block">
      <div className="row between">
        <h2>{tr.digest.whatYouDidYesterday}</h2>
        <button type="button" className="ghost" onClick={onOpenStandup}>
          {tr.digest.openDaily}
        </button>
      </div>
      {!commits && !data.tasks.length ? (
        <p className="muted">{tr.digest.noCommitsOrTasksRecordedYesterday}</p>
      ) : (
        <div className="dg-list dg-done">
          {data.tasks.map((t, i) => (
            <div key={`t${i}`}>
              <span>{t.title}</span>
              <span className="muted small">{[t.name, t.done ? tr.digest.completed : "", t.seconds >= 60 ? spent(t.seconds) : ""].filter(Boolean).join(" · ")}</span>
            </div>
          ))}
          {data.commits.map((c) => (
            <div key={`c${c.project}`}>
              <span>
                {plural(c.count, "commit", "commits")} <span className="muted small">{c.name}</span>
              </span>
              {c.subjects.slice(0, 5).map((s, i) => (
                <span key={i} className="muted small ellipsis">
                  {s}
                </span>
              ))}
            </div>
          ))}
        </div>
      )}
    </section>
  );
}

function Adjust(props: { setup: Setup; save: (change: Partial<Prefs>) => void; openRemote: () => void; openSettings: () => void }) {
  const { prefs, phone } = props.setup;
  const [time, setTime] = useState(toTime(prefs.push_at));
  useEffect(() => setTime(toTime(prefs.push_at)), [prefs.push_at]);
  const blocked = !phone.connected
    ? tr.digest.toReceiveItConnectYourPhone
    : phone.ready === false
      ? tr.digest.yourSupabaseDatabaseNeedsUpdateCopy
      : !phone.push
        ? tr.digest.toReceiveItAlsoTurnOn
        : phone.devices === 0
          ? tr.digest.noDeviceHasTurnedOnNotifications
          : "";

  function commit() {
    const m = time.match(/^(\d{2}):(\d{2})/);
    if (!m) return setTime(toTime(prefs.push_at));
    const at = Number(m[1]) * 60 + Number(m[2]);
    if (at !== prefs.push_at) props.save({ push_at: at });
  }

  return (
    <section className="dg-adjust" aria-label={tr.digest.dailyDigestSettings}>
      <div>
        <label className="check">
          <input type="checkbox" checked={prefs.auto_open} onChange={(e) => props.save({ auto_open: e.target.checked })} />
          {tr.digest.openFirstTimeIUseApp}
        </label>
      </div>
      <div>
        <div className="dg-when">
          <label className="check">
            <input type="checkbox" checked={prefs.push} onChange={(e) => props.save({ push: e.target.checked })} />
            {tr.digest.notifyMyPhoneAt}
          </label>
          <input type="time" aria-label={tr.digest.notificationTime} value={time} disabled={!prefs.push} onChange={(e) => setTime(e.target.value)} onBlur={commit} onKeyDown={(e) => e.key === "Enter" && commit()} />
        </div>
        <p className="muted small">
          {tr.digest.notificationOnlyCarriesCountsIfComputer}
        </p>
        {prefs.push && blocked && (
          <p className="small dg-blocked">
            {blocked}{" "}
            <button type="button" className="ghost" onClick={props.openRemote}>
              {tr.digest.openRemoteAccess}
            </button>
          </p>
        )}
      </div>
      <div>
        <label className="check">
          <input type="checkbox" checked={prefs.ai} onChange={(e) => props.save({ ai: e.target.checked })} />
          {tr.digest.writeWhereToStartWithAi}
        </label>
        <p className="muted small">
          {tr.digest.usesSummaryProviderFromYourSettings}{" "}
          <button type="button" className="ghost" onClick={props.openSettings}>
            {tr.digest.viewProvider}
          </button>
        </p>
      </div>
    </section>
  );
}
