// Tela "Organização". Sem organização configurada, só apresenta as opções e não usa a rede.
import { invoke } from "@tauri-apps/api/core";
import { FormEvent, useCallback, useEffect, useState } from "react";
import type { InitialLaunch } from "./AiSessionsTab";
import type { Project } from "./api";
import { IconRefresh } from "./Icons";
import Library from "./LibraryScreen";
import OrgEntry from "./OrgEntry";
import { NameField } from "./OrgFields";
import { InviteDialog, OrgInvites, OrgMembers, OrgTeams } from "./OrgPeople";
import OrgProjects from "./OrgProjects";
import OrgDaily from "./OrgDaily";
import OrgCollisions from "./OrgCollisions";
import OrgDeploys from "./OrgDeploys";
import OrgHandoffs from "./OrgHandoffs";
import OrgInbox from "./OrgInbox";
import OrgIncidents from "./OrgIncidents";
import OrgJoin from "./OrgJoin";
import OrgMetrics from "./OrgMetrics";
import OrgServers from "./OrgServers";
import OrgTasks from "./OrgTasks";
import TeamQueue from "./TeamQueue";
import TeamRules from "./TeamRules";
import { AuditList, OrgSettings, OrgYou } from "./OrgYou";
import RemoteMfa, { RemoteCode } from "./RemoteMfa";
import { Action, Local, orgApi, OrgStatus, Run, roleName, when } from "./org";
import { inboxApi, onInboxChange, type InboxItem } from "./inbox";
import { waiting } from "./work";
import { tr } from "./i18n";

type Tab = "inbox" | "review" | "collisions" | "metrics" | "tasks" | "incidents" | "deploys" | "servers" | "handoffs" | "daily" | "join" | "rules" | "skills" | "members" | "teams" | "projects" | "invites" | "activity" | "you" | "settings";
/** Os grupos da barra e o que há dentro de cada um. As abas continuam com os mesmos nomes. */
const GROUPS: { id: string; name: () => string; tabs: Tab[] }[] = [
  { id: "inbox", name: () => tr.inbox.tab, tabs: ["inbox"] },
  { id: "review", name: () => tr.inbox.groupReview, tabs: ["review", "collisions", "metrics", "rules"] },
  { id: "work", name: () => tr.inbox.groupWork, tabs: ["tasks", "handoffs", "daily", "incidents"] },
  { id: "projects", name: () => tr.inbox.groupProjects, tabs: ["join", "skills", "deploys", "servers", "projects"] },
  { id: "team", name: () => tr.inbox.groupTeam, tabs: ["members", "teams", "invites", "activity"] },
  { id: "you", name: () => tr.inbox.groupYou, tabs: ["you", "settings"] },
];
/** Aonde ir dentro da organização. `n` recomeça a aba com o item já aberto. */
type Target = Pick<InboxItem, "project" | "target"> & { kind: InboxItem["kind"] | "config" };
type Place = { tab: Tab; n: number; item?: Target };
type Props = {
  /** Muda quando a pessoa clica em uma notificação: volta para a caixa. */
  home: number;
  projects: Project[];
  openProject: (id: number) => void;
  changed: () => void;
  startWithAi: (launch: InitialLaunch) => void;
  openSettings: () => void;
  openServers: () => void;
};

export default function OrgScreen({ home, projects, openProject, changed, startWithAi, openSettings, openServers }: Props) {
  const [status, setStatus] = useState<OrgStatus | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [place, setPlace] = useState<Place>({ tab: "inbox", n: 0 });
  const setTab = useCallback((tab: Tab, item?: Target) => setPlace((p) => ({ tab, item, n: p.n + 1 })), []);
  /** A última aba usada em cada grupo: voltar ao grupo volta a ela. */
  const [last, setLast] = useState<Record<string, Tab>>({});
  const [count, setCount] = useState(0);
  const [inviting, setInviting] = useState(false);
  const [local, setLocal] = useState<Local[]>([]);

  const run: Run = useCallback(async (command, args) => {
    setBusy(true);
    setError("");
    try {
      setStatus(await invoke<OrgStatus>(command, args));
      return true;
    } catch (e) {
      setError(String(e));
      // Uma falha também pode ter mudado o estado (sessão encerrada, membro removido).
      await invoke<OrgStatus>("org_status").then(setStatus, () => {});
      return false;
    } finally {
      setBusy(false);
    }
  }, []);
  const act = useCallback((action: Action) => run("org_do", { action }), [run]);
  const attempt = useCallback(async (action: Action) => {
    setBusy(true);
    try {
      setStatus(await invoke<OrgStatus>("org_do", { action }));
      return "";
    } catch (e) {
      return String(e);
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    // Primeiro o que já se sabe, sem rede. Só com conta conectada vai buscar o resto.
    invoke<OrgStatus>("org_status").then(
      (s) => {
        setStatus(s);
        if (s.signed_in) void run("org_refresh");
      },
      (e) => setError(String(e)),
    );
  }, [run]);

  useEffect(() => {
    if (home > 0) setTab("inbox");
  }, [home, setTab]);
  // A verificação em segundo plano leu algo novo: mostra o mesmo estado dela, sem rede.
  useEffect(() => {
    const reload = () => {
      invoke<OrgStatus>("org_status").then(setStatus, () => {});
      inboxApi.get(false).then((i) => setCount(i.count), () => {});
    };
    reload();
    return onInboxChange(reload);
  }, []);

  // Que pasta daqui é de cada projeto: para abrir o arquivo e corrigir com a IA.
  useEffect(() => {
    if (status?.view) orgApi.local().then(setLocal, () => {});
  }, [status?.view, projects]);

  const problem = error && (
    <div className="banner danger" role="alert">
      <span className="grow wrap">{error}</span>
      <button type="button" className="ghost" onClick={() => setError("")}>{tr.common.close}</button>
    </div>
  );
  if (!status) return problem || <div className="muted">{tr.common.loading}</div>;

  if (status.needs_code) {
    return (
      <div className="stack org-narrow">
        {problem}
        <div className="card"><RemoteCode scope="org" busy={busy} run={run} /></div>
      </div>
    );
  }
  if (!status.signed_in) {
    return (
      <div className="stack">
        {problem}
        <OrgEntry status={status} busy={busy} run={run} onError={setError} />
      </div>
    );
  }

  const current = status.orgs.find((o) => o.id === status.org);
  const view = status.view;
  const old = status.offline && (
    <div className="banner warning small" title={status.offline}>
      <span className="grow">{status.read_at ? tr.org.offline(when(status.read_at)) : status.offline}</span>
      <button type="button" disabled={busy} onClick={() => void run("org_refresh")}>{tr.common.tryAgain2}</button>
    </div>
  );

  if (!current || (!view && !current.mfa_required)) {
    // Ainda sem nada lido (primeira leitura ou sem internet), ou fora de qualquer organização.
    if (!status.read_at) return <div className="stack">{problem}{old}{busy && <div className="muted">{tr.common.loading}</div>}<Out busy={busy} run={run} /></div>;
    return (
      <div className="stack org-narrow">
        {problem}
        {old}
        <NotMember status={status} busy={busy} run={run} />
      </div>
    );
  }
  if (current.mfa_required || !view) {
    return (
      <div className="stack org-narrow">
        {problem}
        {old}
        <div className="stack">
          <h2 className="org-h2">{tr.org.mfaRequiredTitle(current.name)}</h2>
          <p className="muted small org-p">{tr.org.mfaRequiredText}</p>
        </div>
        <RemoteMfa scope="org" mfa={status.mfa} busy={busy} run={run} onError={setError} />
        <div className="row end">
          <button type="button" className="ghost" disabled={busy} onClick={() => window.confirm(tr.org.leaveConfirm(current.name)) && void act({ kind: "leave" })}>
            {tr.org.leaveOrg}
          </button>
          <Out busy={busy} run={run} />
        </div>
      </div>
    );
  }

  const props = { status, view, role: current.role, busy, act, attempt };
  const admin = current.role === "admin";
  const tabs: { id: Tab; label: string; count?: number }[] = [
    { id: "inbox", label: tr.inbox.tab },
    { id: "review", label: tr.inbox.queue },
    { id: "collisions", label: tr.flow.tabCollisions },
    { id: "metrics", label: tr.flow.tabMetrics },
    { id: "tasks", label: tr.flow.tabTasks },
    { id: "incidents", label: tr.flow.tabIncidents, count: view.delivery?.incidents.filter((i) => !i.closed_at).length || undefined },
    { id: "deploys", label: tr.flow.tabDeploys },
    { id: "servers", label: tr.flow.tabServers, count: view.delivery?.servers.length || undefined },
    { id: "handoffs", label: tr.work.tabHandoffs, count: view.work ? waiting(view, status.user_id).length : undefined },
    { id: "daily", label: tr.work.tabDaily },
    { id: "join", label: tr.work.tabJoin },
    { id: "rules", label: tr.team.tabRules, count: view.review?.rules.filter((r) => r.active).length },
    { id: "skills", label: tr.library.tab, count: view.skills?.skills.filter((s) => !s.archived).length },
    { id: "members", label: tr.org.tabMembers, count: view.members.length },
    { id: "teams", label: tr.org.tabTeams, count: view.teams.length },
    { id: "projects", label: tr.org.tabProjects, count: view.projects.length },
    ...(admin ? ([{ id: "invites", label: tr.org.tabInvites, count: view.invites.length }, { id: "activity", label: tr.org.tabActivity }] as const) : []),
    { id: "you", label: tr.org.tabYou },
    ...(admin ? ([{ id: "settings", label: tr.org.tabSettings }] as const) : []),
  ];
  const shown = tabs.some((t) => t.id === place.tab) ? place.tab : "inbox";
  const groups = GROUPS.map((g) => ({ ...g, tabs: g.tabs.flatMap((id) => tabs.find((t) => t.id === id) ?? []) }));
  const group = groups.find((g) => g.tabs.some((t) => t.id === shown))!;
  const start = place.item;
  // Quem publica precisa saber que alguém espera, em qualquer aba.
  const asked = view.projects.map((p) => ({ p, n: view.configs?.publishes.includes(p.id) ? view.configs.requests.filter((r) => r.project_id === p.id).length : 0 })).filter((x) => x.n > 0);
  function go(tab: Tab, item?: Target) {
    const to = GROUPS.find((g) => g.tabs.includes(tab))!.id;
    setLast((l) => ({ ...l, [to]: tab }));
    setTab(tab, item);
  }
  function openItem(item: InboxItem) {
    // Uma aprovação é notícia: aberta, foi vista. O resto some quando for resolvido.
    if (item.kind === "approved") void inboxApi.see(item.keys, true).catch(() => {});
    const to: Record<InboxItem["kind"], Tab> = { review: "review", again: "review", changes: "review", approved: "review", handoff: "handoffs", reply: "handoffs", skill_approval: "skills", skill_update: "skills", kit: "join", collision: "collisions" };
    go(to[item.kind], item);
  }

  return (
    <div className="stack">
      {problem}
      {old}
      {admin && status.schema.state === "outdated" && (
        <div className="banner warning small">
          <span className="grow">{tr.org.schemaOutdated(status.schema.version, status.schema_required)}</span>
          <button type="button" onClick={() => go("settings")}>{tr.org.tabSettings}</button>
        </div>
      )}
      {asked.map(({ p, n }) => (
        <div key={p.id} className="banner info small">
          <span className="grow">{tr.configs.requestsBanner(n, p.name)}</span>
          <button type="button" onClick={() => go("skills", { kind: "config", project: p.id, target: "" })}>{tr.configs.seeRequests}</button>
        </div>
      ))}
      {status.schema.state === "newer" && <div className="banner info small">{tr.org.schemaNewer(status.schema.version, status.schema_required)}</div>}

      <div className="row between org-head">
        <div className="row">
          {status.orgs.length > 1 ? (
            <select aria-label={tr.org.whichOrg} value={status.org} disabled={busy} onChange={(e) => void run("org_select", { org: e.target.value })}>
              {status.orgs.map((o) => <option key={o.id} value={o.id}>{o.name}</option>)}
            </select>
          ) : (
            <h2 className="org-h2">{view.organization.name}</h2>
          )}
          <span className="tag">{roleName(current.role)}</span>
        </div>
        <div className="row">
          {!status.offline && <span className="muted small">{tr.org.readAt(when(status.read_at))}</span>}
          <button type="button" className="ghost" disabled={busy} onClick={() => void run("org_refresh")}>
            <IconRefresh size={14} />
            {busy ? tr.common.refreshing : tr.common.refresh}
          </button>
        </div>
      </div>

      <div className="tabs org-tabs" role="tablist">
        {groups.map((g) => (
          <button key={g.id} type="button" role="tab" aria-selected={group.id === g.id} className={group.id === g.id ? "active" : ""} onClick={() => go(g.tabs.find((t) => t.id === last[g.id])?.id ?? g.tabs[0].id)}>
            {/* Quem não administra só tem uma aba neste grupo: vale o nome dela. */}
            {g.tabs.length > 1 ? g.name() : g.tabs[0].label}
            {g.id === "inbox" && count > 0 && <span className="tab-count">{count}</span>}
          </button>
        ))}
      </div>
      {group.tabs.length > 1 && (
        <div className="segmented org-sub" role="tablist" aria-label={tr.inbox.within(group.name())}>
          {group.tabs.map((t) => (
            <button key={t.id} type="button" role="tab" aria-selected={shown === t.id} className={shown === t.id ? "active" : ""} onClick={() => go(t.id)}>
              {t.label}
              {t.count !== undefined && <span className="tab-count">{t.count}</span>}
            </button>
          ))}
        </div>
      )}

      {/* A chave recomeça os campos ao trocar de organização. */}
      <div key={`${status.org}:${place.n}`} className="org-main">
        {shown === "inbox" && <OrgInbox {...props} open={openItem} onError={setError} openSettings={openSettings} />}
        {shown === "review" && <TeamQueue {...props} start={start && { project: start.project, number: Number(start.target) }} projects={projects} local={local} refresh={() => run("org_refresh")} startWithAi={startWithAi} openSettings={openSettings} />}
        {shown === "collisions" && <OrgCollisions {...props} start={start?.project} openPull={(project, number) => go("review", { kind: "review", project, target: String(number) })} openSettings={openSettings} />}
        {shown === "metrics" && <OrgMetrics {...props} openSettings={openSettings} />}
        {shown === "tasks" && <OrgTasks {...props} openProject={openProject} goJoin={() => go("join")} openSettings={openSettings} startWithAi={startWithAi} />}
        {shown === "incidents" && <OrgIncidents {...props} local={local} setStatus={setStatus} />}
        {shown === "deploys" && <OrgDeploys {...props} />}
        {shown === "servers" && <OrgServers {...props} local={local} openServers={openServers} />}
        {shown === "handoffs" && <OrgHandoffs {...props} start={start?.target} projects={projects} local={local} setStatus={setStatus} openProject={openProject} startWithAi={startWithAi} goJoin={() => go("join")} />}
        {shown === "daily" && <OrgDaily {...props} />}
        {shown === "join" && <OrgJoin {...props} setStatus={setStatus} start={start?.project} projects={projects} local={local} openProject={openProject} changed={changed} onError={setError} />}
        {shown === "rules" && <TeamRules {...props} />}
        {shown === "skills" && <Library {...props} start={start && start.kind !== "config" ? { version: start.target, update: start.kind === "skill_update" } : undefined} kit={start?.kind === "config" ? start.project : undefined} local={local} setStatus={setStatus} onError={setError} />}
        {shown === "members" && <OrgMembers {...props} invite={() => setInviting(true)} />}
        {shown === "teams" && <OrgTeams {...props} />}
        {shown === "projects" && <OrgProjects {...props} projects={projects} openProject={openProject} changed={changed} onError={setError} />}
        {shown === "invites" && <OrgInvites {...props} invite={() => setInviting(true)} />}
        {shown === "activity" && (
          <div className="stack">
            <p className="muted small org-p">{tr.org.activityHelp}</p>
            <div className="card"><AuditList audit={view.audit} empty={tr.org.activityEmpty} /></div>
          </div>
        )}
        {shown === "you" && <OrgYou {...props} run={run} onError={setError} />}
        {shown === "settings" && <OrgSettings {...props} run={run} />}
      </div>
      {inviting && <InviteDialog teams={view.teams} close={() => setInviting(false)} changed={setStatus} />}
    </div>
  );
}

function Out({ busy, run }: { busy: boolean; run: Run }) {
  return (
    <button type="button" className="ghost" disabled={busy} onClick={() => void run("org_sign_out")}>
      {tr.org.signOut}
    </button>
  );
}

/** Conta conectada, mas sem organização: removida, ou convite ainda não aceito. */
function NotMember({ status, busy, run }: { status: OrgStatus; busy: boolean; run: Run }) {
  const [invite, setInvite] = useState("");
  const [name, setName] = useState("");
  function submit(e: FormEvent) {
    e.preventDefault();
    void run("org_accept", { invite, name });
  }
  return (
    <form className="card stack remote-form" onSubmit={submit}>
      <strong className="card-title">{tr.org.notMemberTitle}</strong>
      <p className="muted small">{tr.org.notMemberText(status.email)}</p>
      <label>
        {tr.org.inviteOrCode}
        <textarea required rows={4} className="mono org-invite-text" value={invite} onChange={(e) => setInvite(e.target.value)} spellCheck={false} />
      </label>
      <NameField value={name} onChange={setName} />
      <div className="row end">
        <Out busy={busy} run={run} />
        <button type="submit" className="primary" disabled={busy}>{busy ? tr.org.joining : tr.org.accept}</button>
      </div>
    </form>
  );
}
