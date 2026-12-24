// O daily do time: cada pessoa escreve e publica o seu. Sem hora, sem contagem e sem "quem falta".
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { IconArrowLeft, IconChevronRight, IconEdit, IconSparkles, IconTrash } from "./Icons";
import { notify } from "./notifications";
import type { OrgProps } from "./OrgPeople";
import type { View } from "./org";
import { localDay, memberName, workApi, type Daily } from "./work";
import { isoDate, tr } from "./i18n";

const TEAM = "org-daily-team";

export default function OrgDaily({ view, status }: OrgProps) {
  const mine = view.teams.filter((t) => t.members.some((m) => m.user_id === status.user_id));
  const [team, setTeam] = useState(() => mine.find((t) => t.id === localStorage.getItem(TEAM))?.id ?? mine[0]?.id ?? "");
  const [back, setBack] = useState(0);
  const [list, setList] = useState<Daily[] | null>(null);
  const [error, setError] = useState("");
  const day = localDay(-back);
  const ready = !!view.work;

  const reload = useCallback(async () => {
    if (!ready) return;
    setError("");
    await workApi.dailies(day).then(setList, (e) => setError(String(e)));
  }, [day, ready]);
  // Só trocar de dia limpa a tela: uma leitura nova da organização não pode levar o texto em edição.
  useEffect(() => setList(null), [day]);
  useEffect(() => void reload(), [reload, status.read_at]);

  if (!ready) return <div className="banner warning small"><span className="grow">{tr.work.needsUpdate}</span></div>;
  const names = (a: Daily, b: Daily) => memberName(view, a.user_id).localeCompare(memberName(view, b.user_id));
  const blocked = (list ?? []).filter((d) => d.blockers).sort(names);
  const own = list?.find((d) => d.team_id === team && d.user_id === status.user_id) ?? null;

  return (
    <div className="stack">
      <p className="muted small org-p lib-help">{tr.work.dailyHelp} {tr.work.dailyRetention}</p>
      <div className="row">
        <button type="button" className="ghost icon-btn" disabled={back >= 30} title={tr.work.dayBefore} aria-label={tr.work.dayBefore} onClick={() => setBack(back + 1)}><IconArrowLeft size={14} /></button>
        <strong>{back === 0 ? tr.common.today : isoDate(day)}</strong>
        <button type="button" className="ghost icon-btn" disabled={back === 0} title={tr.work.dayAfter} aria-label={tr.work.dayAfter} onClick={() => setBack(back - 1)}><IconChevronRight size={14} /></button>
      </div>
      {error && <div className="banner danger small" role="alert">{error}</div>}
      {mine.length === 0 && <p className="muted small org-p">{tr.work.dailyNoTeam}</p>}
      {team && list && (back === 0 || own) && (
        <Mine key={`${team}:${day}:${own?.id ?? ""}`} view={view} team={team} day={day} own={own} reload={reload} pick={mine.length > 1 && (
          <label className="row small">
            {tr.work.dailyTeam}
            <select value={team} onChange={(e) => { localStorage.setItem(TEAM, e.target.value); setTeam(e.target.value); }}>
              {mine.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
            </select>
          </label>
        )} />
      )}
      {!list && !error && <p className="muted">{tr.common.loading}</p>}
      {list && list.length === 0 && <div className="empty"><p className="muted">{tr.work.dailyEmpty}</p></div>}
      {blocked.length > 0 && (
        <section className="card work-blocked">
          <strong className="card-title">{tr.work.dailyBlocked}</strong>
          <ul className="lib-list">
            {blocked.map((d) => <li key={d.id}><strong>{memberName(view, d.user_id)}</strong> <span className="muted small">{teamName(view, d)}</span><div className="work-text">{d.blockers}</div></li>)}
          </ul>
        </section>
      )}
      {view.teams.map((t) => {
        const of = (list ?? []).filter((d) => d.team_id === t.id && d.body && d.id !== own?.id).sort(names);
        return of.length > 0 && (
          <section key={t.id} className="card">
            <strong className="card-title">{t.name}</strong>
            <ul className="lib-list">
              {of.map((d) => <li key={d.id}><strong>{memberName(view, d.user_id)}</strong><div className="work-text">{d.body}</div></li>)}
            </ul>
          </section>
        );
      })}
    </div>
  );
}

const teamName = (view: View, d: Daily) => view.teams.find((t) => t.id === d.team_id)?.name ?? "";

function Mine({ view, team, day, own, pick, reload }: { view: View; team: string; day: string; own: Daily | null; pick: ReactNode; reload: () => Promise<void> }) {
  const [editing, setEditing] = useState(!own);
  const [body, setBody] = useState(own?.body ?? "");
  const [blockers, setBlockers] = useState(own?.blockers ?? "");
  const [busy, setBusy] = useState<"" | "draft" | "save">("");
  const [note, setNote] = useState("");
  const [error, setError] = useState("");

  async function run(what: "draft" | "save", work: () => Promise<void>) {
    setBusy(what);
    setError("");
    setNote("");
    try {
      await work();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy("");
    }
  }
  const publish = () => run("save", async () => {
    const done = await workApi.publish(team, day, body, blockers);
    setBody(done.body);
    setBlockers(done.blockers);
    if (!done.sent) return setNote(tr.work.dailyHidden);
    notify(tr.work.dailyPublished, undefined, "success");
    setEditing(false);
    await reload();
  });
  const draft = () => run("draft", async () => {
    if (body.trim() && !window.confirm(tr.work.dailyReplace)) return;
    const made = await workApi.draft(team);
    if (made.body) setBody(made.body);
    else setNote(tr.work.dailyDraftEmpty);
  });

  return (
    <section className="card">
      <div className="row between">
        <strong className="card-title">{tr.work.dailyMine}</strong>
        <div className="row">
          {pick}
          {own && !editing && <button type="button" className="ghost" onClick={() => setEditing(true)}><IconEdit size={14} />{tr.common.edit}</button>}
          {own && <button type="button" className="ghost" disabled={busy !== ""} onClick={() => window.confirm(tr.work.dailyRemoveConfirm) && void run("save", async () => { await workApi.removeDaily(own.id); await reload(); })}><IconTrash size={14} />{tr.work.remove}</button>}
        </div>
      </div>
      {error && <div className="banner danger small" role="alert">{error}</div>}
      {!editing ? (
        <div className="stack">
          <div className="work-text">{own?.body}</div>
          {own?.blockers && <div className="work-text lib-warn">{tr.work.dailyBlockers}: {own.blockers}</div>}
        </div>
      ) : (
        <form className="stack work-form" onSubmit={(e) => { e.preventDefault(); void publish(); }}>
          <label>{tr.work.dailyBody}<textarea rows={7} maxLength={4000} value={body} onChange={(e) => setBody(e.target.value)} /></label>
          <div className="row">
            <button type="button" disabled={busy !== ""} onClick={() => void draft()}><IconSparkles size={14} />{busy === "draft" ? tr.work.dailyDrafting : tr.work.dailyDraft}</button>
            <span className="muted small grow">{tr.work.dailyDraftHint}</span>
          </div>
          <label>{tr.work.dailyBlockers}<textarea rows={2} maxLength={1000} placeholder={tr.work.dailyBlockersHint} value={blockers} onChange={(e) => setBlockers(e.target.value)} /></label>
          {note && <p className="small org-p lib-warn" role="alert">{note}</p>}
          <p className="muted small org-p">{tr.work.dailyWho(view.teams.find((t) => t.id === team)?.name ?? "")}</p>
          <div className="row end">
            {own && <button type="button" disabled={busy !== ""} onClick={() => { setBody(own.body); setBlockers(own.blockers); setNote(""); setEditing(false); }}>{tr.common.cancel}</button>}
            <button type="submit" className="primary" disabled={busy !== "" || !(body + blockers).trim()}>{busy === "save" ? tr.common.saving : own ? tr.work.dailySave : tr.work.dailyPublish}</button>
          </div>
        </form>
      )}
    </section>
  );
}
