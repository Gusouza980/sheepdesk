// A caixa "Para você": o que espera uma ação da pessoa, e os avisos deste computador.
import { useCallback, useEffect, useState } from "react";
import { IconBell, IconCheck, IconClock, IconRefresh, IconAlert } from "./Icons";
import { type AlertPrefs, type Inbox, inboxApi, type InboxItem, KINDS, kindName, onInboxChange } from "./inbox";
import type { OrgProps } from "./OrgPeople";
import { ago } from "./PullRequests";
import { list, tr } from "./i18n";

type Props = OrgProps & { open: (item: InboxItem) => void; onError: (text: string) => void; openSettings: () => void };

const FRESH = 60;
const clock = (m: number) => `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
const minutes = (t: string) => {
  const [h, m] = t.split(":").map(Number);
  return Number.isFinite(h) && Number.isFinite(m) ? h * 60 + m : null;
};

export default function OrgInbox({ view, open, onError, openSettings }: Props) {
  const [data, setData] = useState<Inbox | null>(null);
  const [reading, setReading] = useState(false);
  const [settings, setSettings] = useState(false);
  const fail = useCallback((e: unknown) => onError(String(e)), [onError]);

  const check = useCallback(async () => {
    setReading(true);
    await inboxApi.check().then(setData, fail);
    setReading(false);
  }, [fail]);
  useEffect(() => {
    // Primeiro o que já se sabe; as filas de PR só se a última leitura envelheceu.
    inboxApi.get(true).then((i) => {
      setData(i);
      if (Date.now() / 1000 - i.checked_at > FRESH) void check();
    }, fail);
    const reload = () => void inboxApi.get(true).then(setData, () => {});
    const off = onInboxChange(reload);
    // Só conta como mostrado com o app na frente: ao voltar para ele, mostra de novo.
    window.addEventListener("focus", reload);
    return () => {
      off();
      window.removeEventListener("focus", reload);
    };
  }, [check, fail]);

  if (!data) return <p className="muted small org-p"><span className="spinner" /> {tr.common.loading}</p>;

  const see = (items: InboxItem[], on: boolean) => void inboxApi.see(items.flatMap((i) => i.keys), on).then(setData, fail);
  const save = (part: Partial<AlertPrefs>) => void inboxApi.prefs({ ...data.prefs, ...part }).then(setData, fail);
  const fresh = data.items.filter((i) => !i.seen);
  const seen = data.items.filter((i) => i.seen);
  const levels = [tr.inbox.level0, tr.inbox.level1, tr.inbox.level2];
  const names = data.problems.flatMap((p) => view.projects.find((x) => x.id === p.project)?.name ?? []);
  const row = (i: InboxItem) => <Row key={i.keys[0]} item={i} open={() => open(i)} see={(on) => see([i], on)} />;

  return (
    <div className="stack">
      <div className="row between team-bar">
        <span className="muted small" role="status">
          {reading ? <><span className="spinner" /> {tr.inbox.reading}</> : data.checked_at > 0 && tr.inbox.checked(ago(new Date(data.checked_at * 1000).toISOString()))}
        </span>
        <div className="row">
          {fresh.length > 1 && <button type="button" className="ghost" onClick={() => see(fresh, true)}><IconCheck size={14} />{tr.inbox.markAll}</button>}
          <button type="button" className="ghost" disabled={reading} onClick={() => void check()}><IconRefresh size={14} />{tr.inbox.checkNow}</button>
          <button type="button" aria-expanded={settings} onClick={() => setSettings(!settings)}><IconBell size={14} />{data.prefs.on ? tr.inbox.alertsOn : tr.inbox.alertsOff}</button>
        </div>
      </div>
      {settings && <Alerts prefs={data.prefs} save={save} />}
      {names.length > 0 && (
        <div className="banner warning small" title={data.problems.map((p) => p.text).join("\n")}>
          <IconAlert size={15} />
          <span className="grow wrap">{tr.inbox.notRead(list(names))} {data.problems[0].text}</span>
          <button type="button" onClick={openSettings}>{tr.common.appSettings}</button>
        </div>
      )}

      {fresh.length === 0 && !(reading && data.items.length === 0) && (
        <div className="empty">
          <IconCheck size={28} className="ok" />
          <h2>{seen.length > 0 ? tr.inbox.allSeen : tr.inbox.empty}</h2>
          <p className="muted">{seen.length > 0 ? tr.inbox.allSeenText : tr.inbox.emptyText}</p>
        </div>
      )}
      {levels.map((title, level) => {
        const items = fresh.filter((i) => i.level === level);
        return items.length > 0 && (
          <section key={level} className="team-group">
            <h3><strong>{title}</strong> <span className="tab-count">{items.length}</span></h3>
            <ul className="team-list">{items.map(row)}</ul>
          </section>
        );
      })}
      {seen.length > 0 && (
        <details className="team-group">
          <summary><strong>{tr.inbox.seen(seen.length)}</strong> <span className="muted small">{tr.inbox.seenHint}</span></summary>
          <ul className="team-list">{seen.map(row)}</ul>
        </details>
      )}
    </div>
  );
}

function Row({ item: i, open, see }: { item: InboxItem; open: () => void; see: (on: boolean) => void }) {
  const pull = i.kind === "review" || i.kind === "again" || i.kind === "changes" || i.kind === "approved" || i.kind === "collision";
  const steps = i.keys.filter((k) => k.startsWith(`kit:${i.project}:step:`)).length;
  const named = i.keys.length - steps;
  const kit = [named > 0 && tr.inbox.missing(i.title, named - Math.min(named, 4)), steps > 0 && tr.inbox.steps(steps)].filter(Boolean).join(". ");
  // Quem pediu mudanças ou aprovou, contra de quem é o PR ou a passagem.
  const who = i.who && (i.kind === "changes" || i.kind === "approved" || i.kind === "skill_approval" ? tr.inbox.by(i.who) : tr.inbox.from(i.who));
  const config = i.kind === "config_request" ? tr.inbox.configRequest(i.who || tr.work.someone) : i.kind === "config_left" ? tr.inbox.configLeft(i.who || tr.work.someone) : i.kind === "config" ? (i.target === "ask" ? tr.inbox.configAsk : tr.inbox.configOpen) : i.kind === "recipe" ? tr.inbox.recipe(i.who || tr.work.someone) : "";
  return (
    <li className="inbox-item">
      <button type="button" className="team-row" onClick={open}>
        <span className={"team-turn" + (i.seen ? "" : i.kind === "changes" ? " is-changes" : i.level === 0 ? " is-waiting" : "")}>{kindName(i.kind)}</span>
        <span className="team-what">
          <span className="team-title"><b>{i.kind === "kit" || config ? i.project_name : i.title}</b>{pull && <> <span className="muted mono">#{i.target}</span></>}</span>
          <span className="muted small">
            {config || (i.kind === "kit" ? kit : [i.project_name, who, i.kind === "review" && (i.direct ? tr.inbox.askedYou : tr.inbox.askedTeam)].filter(Boolean).join(" · "))}
          </span>
        </span>
        {i.since ? <span className="team-when small" title={new Date(i.since).toLocaleString()}><IconClock size={12} /> {ago(i.since)}</span> : <span />}
      </button>
      <button type="button" className="ghost inbox-see" onClick={() => see(!i.seen)}>{i.seen ? tr.inbox.markUnseen : tr.inbox.markSeen}</button>
    </li>
  );
}

function Alerts({ prefs, save }: { prefs: AlertPrefs; save: (part: Partial<AlertPrefs>) => void }) {
  const [from, setFrom] = useState(clock(prefs.from));
  const [to, setTo] = useState(clock(prefs.to));
  const commit = () => {
    const [a, b] = [minutes(from), minutes(to)];
    if (a !== null && b !== null && (a !== prefs.from || b !== prefs.to)) save({ from: a, to: b });
  };
  const time = (label: string, value: string, set: (v: string) => void) => (
    <input type="time" aria-label={label} value={value} disabled={!prefs.on || !prefs.quiet} onChange={(e) => set(e.target.value)} onBlur={commit} onKeyDown={(e) => e.key === "Enter" && commit()} />
  );
  return (
    <section className="card stack inbox-alerts">
      <strong className="card-title">{tr.inbox.alertsTitle}</strong>
      <p className="muted small org-p lib-help">{tr.inbox.alertsText}</p>
      <label className="check"><input type="checkbox" checked={prefs.on} onChange={(e) => save({ on: e.target.checked })} />{tr.inbox.alertsSwitch}</label>
      <fieldset className="inbox-kinds" disabled={!prefs.on}>
        <legend><b>{tr.inbox.alertsWhich}</b><br />{tr.inbox.alertsWhichText}</legend>
        {KINDS.filter((k) => k !== "collision").map((k) => (
          <label key={k} className="check">
            <input type="checkbox" checked={!prefs.off.includes(k)} onChange={(e) => save({ off: e.target.checked ? prefs.off.filter((x) => x !== k) : [...prefs.off, k] })} />
            {kindName(k)}
          </label>
        ))}
      </fieldset>
      <div>
        <div className="row inbox-quiet">
          <label className="check"><input type="checkbox" checked={prefs.quiet} disabled={!prefs.on} onChange={(e) => save({ quiet: e.target.checked })} />{tr.inbox.quiet}</label>
          {time(tr.inbox.quietFrom, from, setFrom)}
          <span>{tr.inbox.quietTo}</span>
          {time(tr.inbox.quietEnd, to, setTo)}
        </div>
        <p className="muted small org-p">{tr.inbox.quietText}</p>
      </div>
      <p className="muted small org-p lib-help">{tr.inbox.alertsPrivate}</p>
    </section>
  );
}
