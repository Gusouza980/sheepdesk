// "O que a equipe vê sobre você", a conta e os ajustes da organização.
import { FormEvent, useEffect, useState } from "react";
import { IconEyeOff, IconShield } from "./Icons";
import OrgSetup from "./OrgSetup";
import type { OrgProps } from "./OrgPeople";
import RemoteMfa from "./RemoteMfa";
import { AboutMe, Audit, Run, day, orgApi, roleName, when } from "./org";
import { isoDate, tr } from "./i18n";

export function AuditList({ audit, empty }: { audit: Audit[]; empty: string }) {
  if (audit.length === 0) return <p className="muted small org-p">{empty}</p>;
  return (
    <ul className="org-audit">
      {audit.map((a) => (
        <li key={a.id}>
          <time className="muted small">{when(a.at)}</time>
          <span>{tr.org.event(a.event, a.actor_name || tr.org.bySql, a.target, a.details)}</span>
        </li>
      ))}
    </ul>
  );
}

export function OrgYou({ status, view, role, busy, act, run, onError }: OrgProps & { run: Run; onError: (text: string) => void }) {
  const me = view.members.find((m) => m.user_id === status.user_id);
  const [about, setAbout] = useState<AboutMe | null>(null);
  const [failed, setFailed] = useState("");
  const [name, setName] = useState(me?.name ?? "");
  const [passwords, setPasswords] = useState<{ current: string; next: string } | null>(null);
  const [changed, setChanged] = useState(false);
  const lastAdmin = role === "admin" && view.members.filter((m) => m.role === "admin").length === 1;

  useEffect(() => {
    setFailed("");
    orgApi.aboutMe().then(setAbout, (e) => setFailed(String(e)));
  }, [view]);

  async function rename(e: FormEvent) {
    e.preventDefault();
    await act({ kind: "update_me", name });
  }

  return (
    <div className="stack">
      <section className="card">
        <div className="stack">
          <strong className="card-title">{tr.org.aboutTitle}</strong>
          <p className="muted small org-p">{tr.org.aboutText}</p>
        </div>
        {failed && <div className="banner danger small">{failed}</div>}
        {!about && !failed && <p className="muted small org-p">{tr.org.aboutLoading}</p>}
        {about && (
          <div className="org-about">
            <div>
              <h3>{tr.org.aboutAll}</h3>
              <dl className="org-facts small">
                <dt>{tr.common.name}</dt><dd>{about.profile.name}</dd>
                <dt>{tr.org.email}</dt><dd>{about.profile.email}</dd>
                <dt>{tr.org.role}</dt><dd>{roleName(about.profile.role)}</dd>
                <dt>{tr.org.joinedAt}</dt><dd>{day(about.profile.joined_at)}</dd>
              </dl>
            </div>
            <div>
              <h3>{tr.org.aboutTeamsWho}</h3>
              <dl className="org-facts small">
                <dt>{tr.org.aboutTeams}</dt>
                <dd>{about.teams.length ? about.teams.map((t) => t.name + (t.role === "lead" ? ` (${tr.org.leader})` : "")).join(", ") : tr.common.none}</dd>
              </dl>
              <p className="muted small org-p"><IconShield size={12} /> {tr.org.aboutMfa}</p>
              <p className="muted small org-p">{tr.org.aboutOwner}</p>
            </div>
            {about.claims && about.pre_reviews && (
              <div className="org-wide">
                <h3>{tr.team.aboutReview} <span className="muted">({tr.team.aboutReviewWho})</span></h3>
                {about.claims.length + about.pre_reviews.length === 0 && <p className="muted small org-p">{tr.team.aboutReviewEmpty}</p>}
                <ul className="team-plain small">
                  {about.claims.map((c) => <li key={`${c.project}:${c.number}`}>{tr.team.aboutClaim(c.project, c.number, when(c.since))}</li>)}
                  {about.pre_reviews.map((p) => (
                    <li key={`${p.project}:${p.branch}`}>
                      {tr.team.aboutPre(p.project, p.branch, when(p.at), Object.values(p.open_counts).reduce((a, b) => a + b, 0), p.dismissed.length)}
                      {p.dismissed.map((d, i) => <div key={i} className="muted">{d.title}: {d.reason}</div>)}
                    </li>
                  ))}
                </ul>
              </div>
            )}
            {about.skills && (
              <div className="org-wide">
                <h3>{tr.library.about} <span className="muted">({tr.library.aboutWho})</span></h3>
                {about.skills.length === 0 && <p className="muted small org-p">{tr.library.aboutEmpty}</p>}
                <ul className="team-plain small">
                  {about.skills.map((s) => (
                    <li key={`${s.name}:${s.number}:${s.at}`}>{tr.library.aboutItem(s.name, s.number, when(s.at))}{s.status !== "approved" && ` (${tr.library[s.status]})`}</li>
                  ))}
                </ul>
                <p className="muted small org-p">{tr.library.aboutInstalled}</p>
              </div>
            )}
            {about.handoffs && about.replies && (
              <div className="org-wide">
                <h3>{tr.work.aboutHandoffs} <span className="muted">({tr.work.aboutHandoffsWho})</span></h3>
                {about.handoffs.length + about.replies.length === 0 && <p className="muted small org-p">{tr.work.aboutEmpty}</p>}
                <ul className="team-plain small">
                  {about.handoffs.map((h) => <li key={h.id}>{(h.sent ? tr.work.aboutHandoffSent : tr.work.aboutHandoffGot)(h.title, h.project, when(h.at))}</li>)}
                  {about.replies.map((r, i) => <li key={`r${i}`}>{tr.work.aboutReply(r.title, when(r.at))}<div className="muted work-text">{r.body}</div></li>)}
                </ul>
              </div>
            )}
            {!!about.recipes?.length && (
              <div className="org-wide">
                <h3>{tr.setup.about} <span className="muted">({tr.setup.aboutWho})</span></h3>
                <ul className="team-plain small">{about.recipes.map((r) => <li key={r.project}>{tr.setup.aboutOne(r.project, when(r.at))}</li>)}</ul>
              </div>
            )}
            {about.computers && about.configs && (
              <div className="org-wide">
                <h3>{tr.configs.about} <span className="muted">({tr.configs.aboutWho})</span></h3>
                {about.computers.length + about.configs.length === 0 && <p className="muted small org-p">{tr.configs.aboutEmpty}</p>}
                <ul className="team-plain small">
                  {about.computers.map((c) => (
                    <li key={c.id}>{tr.configs.aboutComputer(c.name, when(c.at))} <button type="button" className="ghost" disabled={busy} onClick={() => window.confirm(tr.configs.aboutRemoveConfirm(c.name)) && void run("org_config_remove_device", { device: c.id })}>{tr.configs.aboutRemove}</button></li>
                  ))}
                  {about.configs.map((c) => <li key={`${c.project}:${c.number}`}>{tr.configs.aboutPublished(c.project, c.number, when(c.at))}</li>)}
                  {about.config_reads?.map((c) => <li key={`read:${c.project}`}>{tr.configs.aboutRead(c.project, c.numbers)}</li>)}
                </ul>
                <p className="muted small org-p">{tr.configs.aboutContent}</p>
              </div>
            )}
            {about.dailies && (
              <div className="org-wide">
                <h3>{tr.work.aboutDaily} <span className="muted">({tr.work.aboutDailyWho})</span></h3>
                {about.dailies.length === 0 && <p className="muted small org-p">{tr.work.aboutEmpty}</p>}
                <ul className="team-plain small">
                  {about.dailies.map((d) => (
                    <li key={d.id}>
                      {isoDate(d.day)}, {d.team}
                      <div className="muted work-text">{[d.body, d.blockers && `${tr.work.dailyBlockers}: ${d.blockers}`].filter(Boolean).join("\n")}</div>
                    </li>
                  ))}
                </ul>
                <p className="muted small org-p">{tr.work.aboutDelete} {tr.work.aboutJoin}</p>
              </div>
            )}
            {about.incidents && about.incident_notes && (
              <div className="org-wide">
                <h3>{tr.flow.about} <span className="muted">({tr.flow.aboutWho})</span></h3>
                {about.incidents.length + about.incident_notes.length === 0 && <p className="muted small org-p">{tr.flow.aboutEmpty}</p>}
                <ul className="team-plain small">
                  {about.incidents.map((i) => <li key={i.id}>{(i.opened ? tr.flow.aboutOpened : tr.flow.aboutOwner)(i.title, i.project, when(i.at))}</li>)}
                  {about.incident_notes.filter((n) => n.body).map((n, i) => <li key={`n${i}`}>{tr.flow.aboutNote(n.title, when(n.at))}<div className="muted work-text">{n.body}</div></li>)}
                </ul>
                <p className="muted small org-p">{tr.flow.aboutLeave}</p>
              </div>
            )}
            <div className="org-wide">
              <h3>{tr.org.aboutAudit} <span className="muted">({tr.org.aboutAuditWho})</span></h3>
              <AuditList audit={about.audit} empty={tr.org.aboutAuditEmpty} />
            </div>
            <div className="org-wide org-never">
              <h3><IconEyeOff size={13} /> {tr.org.aboutNever}</h3>
              <p className="muted small org-p">{tr.org.aboutNeverList}</p>
            </div>
          </div>
        )}
      </section>

      <div className="org-two">
        <div className="card remote-form">
          <strong className="card-title">{tr.org.account}</strong>
          <form onSubmit={rename}>
          <label>
            {tr.org.yourName}
            <div className="row">
              <input className="grow" required maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />
              <button type="submit" disabled={busy || name.trim() === me?.name}>{tr.common.save}</button>
            </div>
          </label>
          </form>
          {passwords ? (
            <form
              className="org-password"
              onSubmit={async (e) => {
                e.preventDefault();
                if (await run("org_change_password", { current: passwords.current, new: passwords.next })) {
                  setPasswords(null);
                  setChanged(true);
                }
              }}
            >
              <label>
                {tr.org.currentPassword}
                <input required autoFocus type="password" autoComplete="current-password" value={passwords.current} onChange={(e) => setPasswords({ ...passwords, current: e.target.value })} />
              </label>
              <label>
                {tr.org.newPassword}
                <input required minLength={6} type="password" autoComplete="new-password" value={passwords.next} onChange={(e) => setPasswords({ ...passwords, next: e.target.value })} />
              </label>
              <div className="row end">
                <button type="button" className="ghost" disabled={busy} onClick={() => setPasswords(null)}>{tr.common.cancel}</button>
                <button type="submit" className="primary" disabled={busy}>{busy ? tr.common.saving : tr.org.changePassword}</button>
              </div>
            </form>
          ) : (
            <div className="org-exit">
              <span className="muted small">{changed ? tr.org.passwordChanged : status.email}</span>
              <button type="button" disabled={busy} onClick={() => { setChanged(false); setPasswords({ current: "", next: "" }); }}>{tr.org.changePassword}</button>
            </div>
          )}
          <div className="org-exit">
            <span className="muted small">{tr.org.signOutText}</span>
            <button type="button" disabled={busy} onClick={() => void run("org_sign_out")}>{tr.org.signOut}</button>
          </div>
          <div className="org-exit">
            <span className="muted small">{lastAdmin ? tr.org.leaveLastAdmin : tr.org.leaveText}</span>
            <button type="button" className="stop" disabled={busy || lastAdmin} onClick={() => window.confirm(tr.org.leaveConfirm(view.organization.name)) && void act({ kind: "leave" })}>
              {tr.org.leaveOrg}
            </button>
          </div>
        </div>
        <RemoteMfa scope="org" mfa={status.mfa} busy={busy} run={run} onError={onError} />
      </div>
    </div>
  );
}

export function OrgSettings({ status, view, busy, act, run }: OrgProps & { run: Run }) {
  const { organization } = view;
  const [name, setName] = useState(organization.name);
  const pending = status.admin?.without_mfa.length ?? 0;
  const strangers = status.admin?.strangers ?? 0;
  const locked = !organization.require_mfa && status.mfa !== "on";

  return (
    <div className="stack">
      <form
        className="card remote-form"
        onSubmit={(e) => {
          e.preventDefault();
          void act({ kind: "update", name, require_mfa: organization.require_mfa });
        }}
      >
        <label>
          {tr.org.orgName}
          <div className="row">
            <input className="grow" required maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />
            <button type="submit" disabled={busy || name.trim() === organization.name}>{tr.common.save}</button>
          </div>
        </label>
        <div className="field">
          <label className="check">
            <input type="checkbox" checked={organization.require_mfa} disabled={busy || locked} onChange={(e) => void act({ kind: "update", name: organization.name, require_mfa: e.target.checked })} />
            {tr.org.requireMfa}
          </label>
          <span className="muted small">
            {tr.org.requireMfaText} {locked ? tr.org.requireMfaSelf : pending > 0 && tr.org.requireMfaPending(pending)}
          </span>
        </div>
      </form>
      <section className="card">
        <div className="stack">
          <strong className="card-title">{tr.org.setup}</strong>
          <p className="muted small org-p">{tr.org.setupHealth}</p>
        </div>
        {strangers > 0 && <div className="banner warning small">{tr.org.strangers(strangers)}</div>}
        <OrgSetup health status={status} busy={busy} run={run} />
        <p className="muted small org-p">{tr.org.recovery}</p>
      </section>
    </div>
  );
}
