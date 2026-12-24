// A fila de revisão: os PRs abertos de todos os projetos da equipe, agrupados por quem tem a vez.
import { lazy, Suspense, useCallback, useEffect, useMemo, useState } from "react";
import type { Project } from "./api";
import type { InitialLaunch } from "./AiSessionsTab";
import { IconAlert, IconCheck, IconClock, IconPullRequest, IconRefresh } from "./Icons";
import type { OrgProps } from "./OrgPeople";
import type { Local } from "./org";
import { ago } from "./PullRequests";
import { canReview, Entry, policyOf, QueueProject, Signal, teamApi, Turn } from "./team";
import { tr } from "./i18n";

const TeamPull = lazy(() => import("./TeamPull"));

type Props = OrgProps & {
  projects: Project[];
  local: Local[];
  refresh: () => Promise<unknown>;
  startWithAi: (launch: InitialLaunch) => void;
  openSettings: () => void;
  /** O PR a abrir ao entrar. */
  start?: { project: string; number: number };
};
type Item = Entry & { project: string; forge: QueueProject["forge"] };
type Filter = "all" | "asked" | "mine";

// A última leitura fica guardada: voltar à tela não espera a rede. Trocar de organização a descarta.
let cache: { org: string; at: number; data: QueueProject[] } | null = null;
const FRESH = 60_000;

export const signalName = (s: Signal) =>
  ({
    large: tr.team.signalLarge,
    migration: tr.team.signalMigration,
    auth: tr.team.signalAuth,
    dependencies: tr.team.signalDependencies,
    pipeline: tr.team.signalPipeline,
    no_tests: tr.team.signalNoTests,
  })[s];

export function turnName(turn: Turn, mine: boolean) {
  if (turn === "changes") return mine ? tr.team.turnChangesMine : tr.team.turnChanges;
  return { draft: tr.common.draft, waiting: tr.team.turnWaiting, again: tr.team.turnAgain, approved: tr.team.turnApproved }[turn];
}

export default function TeamQueue(props: Props) {
  const { status, view, projects, local, act, attempt, busy, refresh } = props;
  const [data, setData] = useState<QueueProject[] | null>(cache?.org === status.org ? cache.data : null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const [filter, setFilter] = useState<Filter>("all");
  const [only, setOnly] = useState("");
  const [open, setOpen] = useState<{ project: string; number: number } | null>(props.start && view.projects.some((p) => p.id === props.start!.project) ? props.start : null);

  const load = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const list = await teamApi.queue();
      cache = { org: status.org, at: Date.now(), data: list };
      setData(list);
    } catch (e) {
      setError(String(e));
    }
    setLoading(false);
  }, [status.org]);
  useEffect(() => {
    if (view.projects.length && (cache?.org !== status.org || Date.now() - cache.at > FRESH)) void load();
  }, [load, status.org, view.projects.length]);

  const nameOf = (id: string) => view.projects.find((p) => p.id === id)?.name ?? "";
  const items = useMemo(() => {
    const all: Item[] = (data ?? []).flatMap((q) => q.entries.map((e) => ({ ...e, project: q.project, forge: q.forge })));
    // Quem espera há mais tempo primeiro.
    return all
      .filter((e) => view.projects.some((p) => p.id === e.project) && (!only || e.project === only) && (filter === "all" || (filter === "mine" ? e.mine : e.requested)))
      .sort((a, b) => a.since.localeCompare(b.since));
  }, [data, view.projects, only, filter]);

  const others = items.filter((e) => !e.mine);
  const mine = items.filter((e) => e.mine);
  const groups: { id: string; title: string; hint: string; items: Item[]; closed?: boolean }[] = [
    { id: "review", title: tr.team.groupReview, hint: tr.team.groupReviewHint, items: others.filter((e) => e.turn === "waiting" || e.turn === "again") },
    { id: "mine", title: tr.team.groupMine, hint: tr.team.groupMineHint, items: mine },
    { id: "author", title: tr.team.groupAuthor, hint: tr.team.groupAuthorHint, items: others.filter((e) => e.turn === "changes") },
    { id: "approved", title: tr.team.groupApproved, hint: tr.team.groupApprovedHint, items: others.filter((e) => e.turn === "approved") },
    { id: "draft", title: tr.team.groupDraft, hint: tr.team.groupDraftHint, items: others.filter((e) => e.turn === "draft"), closed: true },
  ];
  const failed = (data ?? []).filter((q) => q.error && view.projects.some((p) => p.id === q.project));

  if (!view.projects.length)
    return (
      <div className="empty">
        <IconPullRequest size={30} className="muted" />
        <h2>{tr.team.noProjects}</h2>
        <p className="muted">{tr.team.noProjectsText}</p>
      </div>
    );

  return (
    <div className="stack">
      <div className="row between team-bar">
        <div className="row">
          <div className="segmented" role="group" aria-label={tr.team.filter}>
            {(["all", "asked", "mine"] as const).map((f) => (
              <button key={f} type="button" aria-pressed={filter === f} className={filter === f ? "active" : ""} onClick={() => setFilter(f)}>
                {{ all: tr.team.filterAll, asked: tr.team.filterAsked, mine: tr.team.filterMine }[f]}
              </button>
            ))}
          </div>
          {view.projects.length > 1 && (
            <select aria-label={tr.team.project} value={only} onChange={(e) => setOnly(e.target.value)}>
              <option value="">{tr.team.allProjects}</option>
              {view.projects.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          )}
        </div>
        <button type="button" className="ghost" disabled={loading} onClick={() => void load()}>
          <IconRefresh size={14} />
          {loading ? tr.team.readingQueue : tr.team.refreshQueue}
        </button>
      </div>

      {error && <div className="banner danger small" role="alert"><span className="grow wrap">{error}</span></div>}
      {failed.map((q) => (
        <div key={q.project} className="banner warning small">
          <IconAlert size={15} />
          <span className="grow wrap"><b>{nameOf(q.project)}</b>: {q.error}</span>
          <button type="button" onClick={props.openSettings}>{tr.common.aiIntegrations}</button>
        </div>
      ))}
      {!data && !error && <p className="muted small org-p"><span className="spinner" /> {tr.team.readingQueue}</p>}
      {data && items.length === 0 && failed.length < data.length && (
        <div className="empty">
          <IconCheck size={28} className="ok" />
          <p>{filter === "all" ? tr.team.queueEmpty : tr.team.queueEmptyFilter}</p>
        </div>
      )}

      {groups.map((g) => {
        if (!g.items.length) return null;
        const rows = (
          <ul className="team-list">
            {g.items.map((e) => (
              <Row key={`${e.project}:${e.number}`} entry={e} props={props} name={nameOf(e.project)} open={() => setOpen({ project: e.project, number: e.number })} />
            ))}
          </ul>
        );
        const title = <><strong>{g.title}</strong> <span className="tab-count">{g.items.length}</span> <span className="muted small">{g.hint}</span></>;
        return g.closed ? (
          <details key={g.id} className="team-group"><summary>{title}</summary>{rows}</details>
        ) : (
          <section key={g.id} className="team-group"><h3>{title}</h3>{rows}</section>
        );
      })}

      {open && (
        <Suspense fallback={null}>
          <TeamPull
            key={`${open.project}:${open.number}`}
            {...{ status, view, act, attempt, busy, role: props.role, projects, local }}
            project={view.projects.find((p) => p.id === open.project)!}
            number={open.number}
            startWithAi={props.startWithAi}
            openSettings={props.openSettings}
            close={(changed) => {
              setOpen(null);
              if (changed) void Promise.all([load(), refresh()]);
            }}
          />
        </Suspense>
      )}
    </div>
  );
}

function Row({ entry: e, name, open, props }: { entry: Item; name: string; open: () => void; props: Props }) {
  const { status, view } = props;
  const review = view.review;
  const claim = review?.claims.find((c) => c.project_id === e.project && c.number === e.number);
  const claimer = claim && (view.members.find((m) => m.user_id === claim.user_id)?.name ?? "?");
  const pre = review?.pre_reviews.find((p) => p.project_id === e.project && p.branch === e.head);
  const wanted = policyOf(view, e.project).pre_review !== "off";
  const active = e.turn === "waiting" || e.turn === "again";
  const denied = active && !e.mine && (e.owner === false || !canReview(status, view, e.project));

  return (
    <li>
      <button type="button" className="team-row" onClick={open}>
        <span className={"team-turn is-" + e.turn}>{turnName(e.turn, e.mine)}</span>
        <span className="team-what">
          <span className="team-title"><b>{e.title}</b> <span className="muted mono">#{e.number}</span></span>
          <span className="muted small">
            {name} · {e.author} · <span className="mono"><span className="plus">+{e.additions}</span> <span className="minus">−{e.deletions}</span></span> · {tr.team.files(e.files)}
            {e.rounds > 0 && <> · {tr.team.rounds(e.rounds)}</>}
            {e.open_threads > 0 && <> · {tr.team.openThreads(e.open_threads)}</>}
          </span>
          <span className="team-tags">
            {e.requested && <span className="tag team-asked">{tr.team.askedYou}</span>}
            {claimer && <span className="tag" title={ago(claim.since)}>{claim.user_id === status.user_id ? tr.team.youReviewing : tr.team.reviewing(claimer)}</span>}
            {e.ci === "failed" && <span className="tag team-bad">{tr.team.ciFailed}</span>}
            {e.ci === "running" && <span className="tag">{tr.team.ciRunning}</span>}
            {e.signals.map((s) => <span key={s} className="tag warn">{signalName(s)}</span>)}
            {wanted && review && e.turn !== "approved" && (
              pre ? <span className="tag" title={tr.team.preTagTitle}>{pre.head_sha === e.head_sha ? tr.team.preDone(Object.values(pre.open_counts).reduce((a, b) => a + b, 0)) : tr.team.preOld}</span>
                : <span className="tag">{tr.team.preNone}</span>
            )}
            {denied && <span className="tag" title={tr.team.notYoursTitle}>{tr.team.notYours}</span>}
          </span>
        </span>
        <span className="team-when small" title={new Date(e.since).toLocaleString()}>
          <IconClock size={12} /> {ago(e.since)}
        </span>
      </button>
    </li>
  );
}
