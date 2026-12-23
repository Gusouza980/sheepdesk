// Membros, convites e times da organização.
import { FormEvent, useState } from "react";
import { IconCopy, IconEdit, IconPlus, IconTrash, IconX } from "./Icons";
import { Action, OrgStatus, Role, Team, TeamRole, View, day, orgApi, roleName, when } from "./org";
import { tr } from "./i18n";

export type OrgProps = {
  status: OrgStatus;
  view: View;
  role: Role;
  busy: boolean;
  act: (action: Action) => Promise<boolean>;
  /** Como `act`, para quem mostra o erro ali mesmo (diálogos): devolve o texto dele, ou "". */
  attempt: (action: Action) => Promise<string>;
};
const ROLES: Role[] = ["admin", "lead", "dev"];
const what = (role: Role) => ({ admin: tr.org.adminDoes, lead: tr.org.leadDoes, dev: tr.org.devDoes })[role];

function RoleHelp() {
  return (
    <dl className="org-facts small">
      {ROLES.map((r) => [
        <dt key={r}>{roleName(r)}</dt>,
        <dd key={`${r}-text`} className="muted">{what(r)}</dd>,
      ])}
    </dl>
  );
}

export function OrgMembers({ status, view, role, busy, act, invite }: OrgProps & { invite: () => void }) {
  const admin = role === "admin";
  const admins = view.members.filter((m) => m.role === "admin").length;

  function change(user: string, name: string, next: Role) {
    const text = user === status.user_id ? tr.org.demoteSelfConfirm : tr.org.changeRoleConfirm(name, roleName(next));
    if (window.confirm(text)) void act({ kind: "set_role", user, role: next });
  }

  return (
    <div className="stack">
      <div className="row between">
        <span className="muted small">{tr.org.membersCount(view.members.length)}</span>
        {admin && (
          <button type="button" className="primary" onClick={invite}>
            <IconPlus size={14} />
            {tr.org.invitePerson}
          </button>
        )}
      </div>
      <div className="list">
        {view.members.map((m) => {
          const self = m.user_id === status.user_id;
          const teams = view.teams.filter((t) => t.members.some((x) => x.user_id === m.user_id));
          const last = m.role === "admin" && admins === 1;
          return (
            <div key={m.user_id} className="service">
              <div className="grow org-who">
                <div className="row">
                  <strong>{m.name}</strong>
                  {self && <span className="tag">{tr.org.you}</span>}
                  {!admin && <span className="tag">{roleName(m.role)}</span>}
                  {status.admin?.without_mfa.includes(m.user_id) && (
                    <span className="tag warn" title={tr.org.noMfaTitle}>{tr.org.noMfa}</span>
                  )}
                </div>
                <div className="muted small">{m.email} · {tr.org.since(day(m.joined_at))}</div>
              </div>
              {teams.map((t) => (
                <span key={t.id} className="chip">{t.name}</span>
              ))}
              {admin && (
                <>
                  <select
                    aria-label={`${tr.org.role}: ${m.name}`}
                    value={m.role}
                    disabled={busy || last}
                    title={last ? tr.org.leaveLastAdmin : what(m.role)}
                    onChange={(e) => change(m.user_id, m.name, e.target.value as Role)}
                  >
                    {ROLES.map((r) => (
                      <option key={r} value={r}>{roleName(r)}</option>
                    ))}
                  </select>
                  <button
                    type="button"
                    className="ghost icon-btn"
                    disabled={busy || self}
                    title={tr.org.removeMember}
                    aria-label={`${tr.org.removeMember}: ${m.name}`}
                    onClick={() => window.confirm(tr.org.removeMemberConfirm(m.name)) && void act({ kind: "remove_member", user: m.user_id })}
                  >
                    <IconTrash size={14} />
                  </button>
                </>
              )}
            </div>
          );
        })}
      </div>
      <RoleHelp />
    </div>
  );
}

export function OrgInvites({ view, busy, act, invite }: OrgProps & { invite: () => void }) {
  return (
    <div className="stack">
      <div className="row between">
        <span className="muted small grow">{tr.org.inviteText}</span>
        <button type="button" className="primary" onClick={invite}>
          <IconPlus size={14} />
          {tr.org.invitePerson}
        </button>
      </div>
      {view.invites.length === 0 ? (
        <div className="empty"><p className="muted">{tr.org.invitesEmpty}</p></div>
      ) : (
        <div className="list">
          {view.invites.map((i) => {
            const team = view.teams.find((t) => t.id === i.team_id);
            return (
              <div key={i.id} className="service">
                <div className="grow org-who">
                  <div className="row">
                    <strong>{i.email}</strong>
                    <span className="tag">{roleName(i.role)}</span>
                    {team && <span className="chip">{team.name}{i.team_role === "lead" && ` · ${tr.org.leader}`}</span>}
                  </div>
                  <div className={i.expired ? "small danger-text" : "muted small"}>{i.expired ? tr.org.expired : tr.org.expires(when(i.expires_at))}</div>
                </div>
                <button type="button" className="ghost" disabled={busy} onClick={() => window.confirm(tr.org.revokeConfirm(i.email)) && void act({ kind: "revoke_invite", invite: i.id })}>
                  {tr.org.revoke}
                </button>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

/** Cria o convite e mostra o texto uma única vez. */
export function InviteDialog({ teams, close, changed }: { teams: Team[]; close: () => void; changed: (status: OrgStatus) => void }) {
  const [email, setEmail] = useState("");
  const [role, setRole] = useState<Role>("dev");
  const [team, setTeam] = useState("");
  const [leads, setLeads] = useState(false);
  const [days, setDays] = useState(7);
  const [made, setMade] = useState<{ text: string; email: string; expires_at: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError("");
    try {
      const done = await orgApi.invite({ email, role, team: team || null, teamRole: leads && team ? "lead" : "dev", days });
      setMade(done);
      changed(done.status);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(made!.text);
      setCopied(true);
    } catch (e) {
      setError(tr.org.couldNotCopy(String(e)));
    }
  }

  return (
    <div className="overlay">
      <form className="modal" role="dialog" aria-modal="true" onSubmit={submit} onKeyDown={(e) => e.key === "Escape" && !made && close()}>
        <h2>{made ? tr.org.inviteReady(made.email) : tr.org.inviteTitle}</h2>
        {error && <div className="banner danger small" role="alert">{error}</div>}
        {made ? (
          <>
            <p className="small">{tr.org.inviteReadyText(when(made.expires_at))}</p>
            <textarea readOnly rows={6} className="mono org-invite-text" value={made.text} onFocus={(e) => e.target.select()} aria-label={tr.org.pasteInvite} />
            <div className="row end">
              <button type="button" className="ghost" onClick={close}>{tr.common.close}</button>
              <button type="button" className="primary" autoFocus onClick={() => void copy()}>
                <IconCopy size={14} />
                {copied ? tr.common.copied : tr.org.copyInvite}
              </button>
            </div>
          </>
        ) : (
          <>
            <p className="muted small">{tr.org.inviteText}</p>
            <label>
              {tr.org.email}
              <input required autoFocus type="email" value={email} onChange={(e) => setEmail(e.target.value)} />
            </label>
            <label>
              {tr.org.role}
              <select value={role} onChange={(e) => setRole(e.target.value as Role)}>
                {[...ROLES].reverse().map((r) => <option key={r} value={r}>{roleName(r)}</option>)}
              </select>
              <span className="muted small">{what(role)}</span>
            </label>
            {teams.length > 0 && (
              <label>
                {tr.org.teamOptional}
                <select value={team} onChange={(e) => setTeam(e.target.value)}>
                  <option value="">{tr.org.noTeam}</option>
                  {teams.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
                </select>
              </label>
            )}
            {team && (
              <label className="check">
                <input type="checkbox" checked={leads} onChange={(e) => setLeads(e.target.checked)} />
                {tr.org.leadsTeam}
              </label>
            )}
            <label>
              {tr.org.validFor}
              <select value={days} onChange={(e) => setDays(Number(e.target.value))}>
                {[1, 3, 7, 14, 30].map((d) => <option key={d} value={d}>{tr.org.days(d)}</option>)}
              </select>
            </label>
            <div className="row end">
              <button type="button" onClick={close}>{tr.common.cancel}</button>
              <button type="submit" className="primary" disabled={busy}>{busy ? tr.common.creating : tr.org.createInvite}</button>
            </div>
          </>
        )}
      </form>
    </div>
  );
}

export function OrgTeams({ status, view, role, busy, act }: OrgProps) {
  const manager = role !== "dev";
  const [name, setName] = useState("");
  const [renaming, setRenaming] = useState<{ id: string; name: string } | null>(null);
  const nameOf = (id: string) => view.members.find((m) => m.user_id === id)?.name ?? "?";

  async function create(e: FormEvent) {
    e.preventDefault();
    if (await act({ kind: "save_team", team: null, name })) setName("");
  }
  async function rename(e: FormEvent) {
    e.preventDefault();
    if (renaming && (await act({ kind: "save_team", team: renaming.id, name: renaming.name }))) setRenaming(null);
  }

  return (
    <div className="stack">
      <p className="muted small org-p">{tr.org.teamsHelp}</p>
      {manager && (
        <form className="toolbar-card" onSubmit={create}>
          <input className="grow" required maxLength={80} value={name} onChange={(e) => setName(e.target.value)} placeholder={tr.org.teamName} aria-label={tr.org.newTeam} />
          <button type="submit" className="primary" disabled={busy}>
            <IconPlus size={14} />
            {tr.org.create}
          </button>
        </form>
      )}
      {view.teams.length === 0 && <div className="empty"><p className="muted">{manager ? tr.org.teamsEmpty : tr.org.teamsEmptyMember}</p></div>}
      <div className="cards">
        {view.teams.map((t) => {
          const leads = t.members.some((m) => m.user_id === status.user_id && m.role === "lead");
          const edits = manager || leads;
          const put = (user: string, r: TeamRole | null) => void act({ kind: "set_team_member", team: t.id, user, role: r });
          const outside = view.members.filter((m) => !t.members.some((x) => x.user_id === m.user_id));
          const people = [...t.members].sort((a, b) => Number(b.role === "lead") - Number(a.role === "lead") || nameOf(a.user_id).localeCompare(nameOf(b.user_id)));
          return (
            <section key={t.id} className="card">
              {renaming?.id === t.id ? (
                <form className="row" onSubmit={rename}>
                  <input className="grow" autoFocus required maxLength={80} value={renaming.name} aria-label={tr.org.teamName} onChange={(e) => setRenaming({ id: t.id, name: e.target.value })} onKeyDown={(e) => e.key === "Escape" && setRenaming(null)} />
                  <button type="submit" className="primary" disabled={busy}>{tr.common.save}</button>
                </form>
              ) : (
                <div className="row">
                  <strong className="card-title grow">{t.name}</strong>
                  {manager && (
                    <>
                      <button type="button" className="ghost icon-btn" title={tr.org.renameTeam} aria-label={`${tr.org.renameTeam}: ${t.name}`} onClick={() => setRenaming({ id: t.id, name: t.name })}>
                        <IconEdit size={14} />
                      </button>
                      <button type="button" className="ghost icon-btn" disabled={busy} title={tr.org.deleteTeam} aria-label={`${tr.org.deleteTeam}: ${t.name}`} onClick={() => window.confirm(tr.org.deleteTeamConfirm(t.name)) && void act({ kind: "delete_team", team: t.id })}>
                        <IconTrash size={14} />
                      </button>
                    </>
                  )}
                </div>
              )}
              <ul className="org-team">
                {people.length === 0 && <li className="muted small">{tr.org.teamEmpty}</li>}
                {people.map((m) => (
                  <li key={m.user_id}>
                    <span className="grow">{nameOf(m.user_id)}</span>
                    {manager ? (
                      <button type="button" className={"org-lead" + (m.role === "lead" ? " on" : "")} aria-pressed={m.role === "lead"} disabled={busy} title={m.role === "lead" ? tr.org.removeLeader : tr.org.makeLeader} onClick={() => put(m.user_id, m.role === "lead" ? "dev" : "lead")}>
                        {tr.org.leader}
                      </button>
                    ) : (
                      m.role === "lead" && <span className="tag">{tr.org.leader}</span>
                    )}
                    {edits && (manager || m.role === "dev") && (
                      <button type="button" className="ghost icon-btn" disabled={busy} title={tr.org.removeFromTeam(nameOf(m.user_id))} aria-label={tr.org.removeFromTeam(nameOf(m.user_id))} onClick={() => put(m.user_id, null)}>
                        <IconX size={13} />
                      </button>
                    )}
                  </li>
                ))}
              </ul>
              {edits && outside.length > 0 && (
                <select value="" disabled={busy} aria-label={`${tr.org.addPerson} ${t.name}`} onChange={(e) => e.target.value && put(e.target.value, "dev")}>
                  <option value="">{tr.org.addPerson}</option>
                  {outside.map((m) => <option key={m.user_id} value={m.user_id}>{m.name}</option>)}
                </select>
              )}
            </section>
          );
        })}
      </div>
    </div>
  );
}
