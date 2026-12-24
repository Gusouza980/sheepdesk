// Tela "Organização". Sem organização configurada, só apresenta as opções e não usa a rede.
import { invoke } from "@tauri-apps/api/core";
import { FormEvent, useCallback, useEffect, useState } from "react";
import type { InitialLaunch } from "./AiSessionsTab";
import type { Project } from "./api";
import { IconRefresh } from "./Icons";
import Library from "./Library";
import OrgEntry from "./OrgEntry";
import { NameField } from "./OrgFields";
import { InviteDialog, OrgInvites, OrgMembers, OrgTeams } from "./OrgPeople";
import OrgProjects from "./OrgProjects";
import OrgDaily from "./OrgDaily";
import OrgHandoffs from "./OrgHandoffs";
import OrgJoin from "./OrgJoin";
import TeamQueue from "./TeamQueue";
import TeamRules from "./TeamRules";
import { AuditList, OrgSettings, OrgYou } from "./OrgYou";
import RemoteMfa, { RemoteCode } from "./RemoteMfa";
import { Action, Local, orgApi, OrgStatus, Run, roleName, when } from "./org";
import { waiting } from "./work";
import { tr } from "./i18n";

type Tab = "review" | "handoffs" | "daily" | "join" | "rules" | "skills" | "members" | "teams" | "projects" | "invites" | "activity" | "you" | "settings";
type Props = {
  projects: Project[];
  openProject: (id: number) => void;
  changed: () => void;
  startWithAi: (launch: InitialLaunch) => void;
  openSettings: () => void;
};

export default function OrgScreen({ projects, openProject, changed, startWithAi, openSettings }: Props) {
  const [status, setStatus] = useState<OrgStatus | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [tab, setTab] = useState<Tab>("review");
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
    { id: "review", label: tr.team.tabReview },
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
  const shown = tabs.some((t) => t.id === tab) ? tab : "review";

  return (
    <div className="stack">
      {problem}
      {old}
      {admin && status.schema.state === "outdated" && (
        <div className="banner warning small">
          <span className="grow">{tr.org.schemaOutdated(status.schema.version, status.schema_required)}</span>
          <button type="button" onClick={() => setTab("settings")}>{tr.org.tabSettings}</button>
        </div>
      )}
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

      <div className="tabs" role="tablist">
        {tabs.map((t) => (
          <button key={t.id} type="button" role="tab" aria-selected={shown === t.id} className={shown === t.id ? "active" : ""} onClick={() => setTab(t.id)}>
            {t.label}
            {t.count !== undefined && <span className="tab-count">{t.count}</span>}
          </button>
        ))}
      </div>

      {/* A chave recomeça os campos ao trocar de organização. */}
      <div key={status.org} className="org-main">
        {shown === "review" && <TeamQueue {...props} projects={projects} local={local} refresh={() => run("org_refresh")} startWithAi={startWithAi} openSettings={openSettings} />}
        {shown === "handoffs" && <OrgHandoffs {...props} projects={projects} local={local} setStatus={setStatus} openProject={openProject} startWithAi={startWithAi} goJoin={() => setTab("join")} />}
        {shown === "daily" && <OrgDaily {...props} />}
        {shown === "join" && <OrgJoin {...props} projects={projects} local={local} openProject={openProject} changed={changed} onError={setError} />}
        {shown === "rules" && <TeamRules {...props} />}
        {shown === "skills" && <Library {...props} local={local} setStatus={setStatus} onError={setError} />}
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
