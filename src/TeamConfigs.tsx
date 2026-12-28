// No kit do projeto: quem publica as configurações, quem pediu liberação e quem já abre.
import { useCallback, useEffect, useState } from "react";
import ConfigPublish from "./ConfigPublish";
import { Code, CodeCheck } from "./ConfigParts";
import { configsApi, type Computer, type ConfigOverview, type Confirm, type Exposed, type Left } from "./configs";
import { IconAlert } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { notify } from "./notifications";
import { when, type OrgStatus, type View } from "./org";
import { canSetStandards } from "./team";
import { memberName } from "./work";
import { tr } from "./i18n";

type Props = { status: OrgStatus; /** Edita o projeto: decide quem mais publica. */ edits: boolean; view: View; project: string; hasFolder: boolean; setStatus: (s: OrgStatus) => void };

export default function TeamConfigs({ status, edits, view, project, hasFolder, setStatus }: Props) {
  const [all, setAll] = useState<ConfigOverview | null>(null);
  const [publishing, setPublishing] = useState(false);
  const [releasing, setReleasing] = useState<Computer | null>(null);
  const [leaving, setLeaving] = useState<{ user: string; name: string } | null>(null);
  const [adding, setAdding] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const ready = !!view.configs;

  const reload = useCallback(() => {
    if (ready) configsApi.overview().then(setAll, (e) => setError(String(e)));
  }, [ready]);
  useEffect(reload, [reload, view]);

  if (!ready) return <div className="banner warning small"><span className="grow">{tr.configs.needsUpdate}</span></div>;
  const it = all?.projects.find((p) => p.project === project);
  const name = (id: string) => memberName(view, id);
  // Quem vê o projeto e ainda não publica nele.
  const place = view.projects.find((p) => p.id === project);
  const sees = (id: string) => !!place && (place.everyone || view.teams.some((t) => place.teams.includes(t.id) && t.members.some((m) => m.user_id === id)));
  const others = view.members.filter((m) => sees(m.user_id) && !it?.publishers.includes(m.user_id) && !canSetStandards({ ...status, user_id: m.user_id }, view, project));
  async function run(work: () => Promise<OrgStatus>) {
    setBusy(true);
    setError("");
    try {
      setStatus(await work());
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card">
      <div className="row between">
        <strong className="card-title">{tr.configs.title}</strong>
        {it?.publishes && hasFolder && !all?.vault && <button type="button" className="primary" onClick={() => setPublishing(true)}>{it.number ? tr.configs.publishNew : tr.configs.publishFirst}</button>}
      </div>
      {(it?.publishes ?? true) && <p className="muted small org-p">{tr.configs.help}</p>}
      {all?.vault && <div className="banner warning small"><span className="grow">{all.vault}</span></div>}
      {error && <div className="banner danger small" role="alert"><span className="grow wrap">{error}</span></div>}
      {!all && !error && <p className="muted small org-p">{tr.common.loading}</p>}
      {all && !it?.number && <p className="small org-p">{it?.publishes ? tr.configs.empty : tr.configs.emptyOther}</p>}
      {it?.publishes && !hasFolder && <p className="muted small org-p">{tr.configs.noFolder}</p>}
      {!!it?.number && (
        <div className="row between">
          <span className="small">{tr.configs.current(it.number, name(it.author), when(it.at))}</span>
          {it.publishes && <button type="button" className="ghost" disabled={busy} onClick={() => window.confirm(tr.configs.removeConfirm(it.number)) && void run(() => configsApi.remove(project, it.number))}>{tr.configs.remove}</button>}
        </div>
      )}
      {!!it?.number && !it.publishes && <p className="muted small org-p">{tr.configs.pullThere}</p>}
      {it?.publishes && it.requests.length > 0 && (
        <>
          <strong className="small">{tr.configs.requests}</strong>
          <ul className="lib-list">
            {it.requests.map((r) => (
              <li key={r.device} className="row">
                <div className="grow">{name(r.user)} <span className="muted small">{r.computer}, {tr.configs.askedAt(when(r.at))}{r.here && ` (${tr.configs.here})`}</span></div>
                <button type="button" className="ghost" disabled={busy} onClick={() => void run(() => configsApi.revoke(project, r.device))}>{tr.configs.refuse}</button>
                {!r.here && <button type="button" className="primary" disabled={busy} onClick={() => setReleasing(r)}>{tr.configs.release}</button>}
              </li>
            ))}
          </ul>
        </>
      )}
      {it?.publishes && it.released.length > 0 && (
        <>
          <strong className="small">{tr.configs.released}</strong>
          {it.released.length === 1 && <p className="muted small org-p"><IconAlert size={12} /> {tr.configs.onlyOne}</p>}
          <ul className="lib-list">
            {it.released.map((r) => (
              <li key={r.device} className="row">
                <div className="grow">{name(r.user)} <span className="muted small">{r.computer}{r.here && ` (${tr.configs.here})`}</span>{!r.eligible && <span className="small lib-warn"> {tr.configs.gone}</span>}</div>
                {!r.here && <button type="button" className="ghost" disabled={busy} onClick={() => window.confirm(tr.configs.revokeConfirm(name(r.user))) && void run(() => configsApi.revoke(project, r.device))}>{tr.configs.revoke}</button>}
              </li>
            ))}
          </ul>
        </>
      )}
      {it?.publishes && it.left.length > 0 && (
        <>
          <strong className="small">{tr.configs.left}</strong>
          <p className="muted small org-p">{tr.configs.leftText}</p>
          <ul className="lib-list">
            {it.left.map((l) => (
              <li key={l.user} className="row">
                <div className="grow">{l.name} <span className="muted small">{tr.configs.leftVersions(l.numbers)}</span></div>
                <button type="button" onClick={() => setLeaving(l)}>{tr.configs.leftSee}</button>
              </li>
            ))}
          </ul>
        </>
      )}
      {edits && it && (it.publishers.length > 0 || others.length > 0) && (
        <>
          <strong className="small">{tr.configs.publishers}</strong>
          <p className="muted small org-p">{tr.configs.publishersText}</p>
          {it.publishers.length > 0 && (
            <ul className="lib-list">
              {it.publishers.map((u) => (
                <li key={u} className="row">
                  <div className="grow">{name(u)}{!sees(u) && <span className="small lib-warn"> {tr.configs.gone}</span>}</div>
                  <button type="button" className="ghost" disabled={busy} onClick={() => void run(() => configsApi.publisher(project, u, false))}>{tr.configs.publisherRemove}</button>
                </li>
              ))}
            </ul>
          )}
          {others.length > 0 && (
            <div className="row">
              <select aria-label={tr.configs.publisherAdd} value={adding} onChange={(e) => setAdding(e.target.value)}>
                <option value="">{tr.configs.publisherWho}</option>
                {others.map((m) => <option key={m.user_id} value={m.user_id}>{m.name}</option>)}
              </select>
              <button type="button" disabled={busy || !others.some((m) => m.user_id === adding)} onClick={() => window.confirm(tr.configs.publisherConfirm(name(adding))) && void run(() => configsApi.publisher(project, adding, true)).then(() => setAdding(""))}>{tr.configs.publisherAdd}</button>
            </div>
          )}
        </>
      )}
      {it?.publishes && all?.code && it.number > 0 && <div className="row"><span className="muted small">{tr.configs.yourCode}</span><Code code={all.code} /></div>}
      {publishing && <ConfigPublish view={view} project={project} close={() => { setPublishing(false); reload(); }} done={(s) => { setPublishing(false); setStatus(s); reload(); }} />}
      {leaving && <WhoLeft view={view} project={project} who={leaving} close={() => setLeaving(null)} done={(s) => { setLeaving(null); setStatus(s); }} />}
      {releasing && <Release view={view} project={project} to={releasing} close={() => setReleasing(null)} done={(s) => { setReleasing(null); setStatus(s); }} />}
    </section>
  );
}

function Release({ view, project, to, close, done }: { view: View; project: string; to: Computer; close: () => void; done: (s: OrgStatus) => void }) {
  /** Quem liberou este computador e ainda não foi confirmado aqui. */
  const [first, setFirst] = useState<Confirm | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const who = memberName(view, to.user);

  async function run() {
    setBusy(true);
    setError("");
    try {
      if (first) {
        await configsApi.confirm(project, first.code);
        setFirst(null);
        return;
      }
      const r = await configsApi.release(project, to.device, to.code);
      if (r.confirm) return setFirst(r.confirm);
      notify(tr.configs.releasedNote(who), undefined, "success");
      done(r.status);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog title={first ? tr.configs.confirmTitle : tr.configs.releaseTitle(who)} busy={busy} close={close}>
      {first ? <CodeCheck code={first.code} text={tr.configs.confirmText(memberName(view, first.user))} /> : <CodeCheck code={to.code} text={tr.configs.compare(who)} />}
      {error && <div className="banner danger small" role="alert"><span className="grow wrap">{error}</span></div>}
      <div className="row end">
        <button type="button" disabled={busy} onClick={close}>{tr.common.cancel}</button>
        <button type="button" className="primary" disabled={busy} onClick={() => void run()}>{busy ? tr.configs.releasing : first ? tr.configs.matches : tr.configs.releaseNow}</button>
      </div>
    </Dialog>
  );
}

const STATES: Exposed["state"][] = ["same", "unsure", "removed", "changed"];

/** O que alguém que saiu conhecia, comparado com o que vale hoje. Só nomes, nenhum valor. */
function WhoLeft({ view, project, who, close, done }: { view: View; project: string; who: { user: string; name: string }; close: () => void; done: (s: OrgStatus) => void }) {
  const [data, setData] = useState<Left | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const run = useCallback(async (work: () => Promise<void>) => {
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }, []);
  const load = useCallback(async () => setData(await configsApi.left(project, who.user)), [project, who.user]);
  useEffect(() => { void run(load); }, [run, load]);

  const first = data?.confirm;
  const open = data?.items.filter((i) => i.state === "same" || i.state === "unsure").length ?? 0;
  const groups = STATES.map((state) => ({ state, items: data?.items.filter((i) => i.state === state) ?? [] })).filter((g) => g.items.length > 0);
  return (
    <Dialog title={first ? tr.configs.confirmTitle : tr.configs.leftTitle(who.name)} busy={busy} close={close}>
      {!data && !error && <p className="muted small org-p">{tr.common.loading}</p>}
      {first && <CodeCheck code={first.code} text={tr.configs.confirmText(memberName(view, first.user))} />}
      {data && !first && (
        <>
          {groups.length > 0 && <p className="org-p">{tr.configs.leftHow}</p>}
          {data.closed.length > 0 ? <div className="banner warning small"><span className="grow">{tr.configs.leftClosed(data.closed)}</span></div> : groups.length === 0 && <p className="org-p">{tr.configs.leftNothing}</p>}
          {groups.map(({ state, items }) => (
            <details key={state} open={state !== "changed"}>
              <summary><strong className="small">{tr.configs[`left_${state}`]}</strong> <span className="tab-count">{items.length}</span></summary>
              <ul className="lib-list">
                {items.map((i) => (
                  <li key={`${i.path}:${i.name}`} className="small wrap">
                    <code>{i.name || i.path}</code> <span className="muted">{i.name ? i.path : tr.configs.leftFile}</span>
                    {i.secret && state !== "changed" && <> <span className="tag warn">{tr.configs.leftSecret}</span></>}
                  </li>
                ))}
              </ul>
            </details>
          ))}
          {groups.some((g) => g.state !== "changed") && <p className="muted small org-p">{tr.configs.leftHint}</p>}
        </>
      )}
      {error && <div className="banner danger small" role="alert"><span className="grow wrap">{error}</span></div>}
      <div className="row end">
        <button type="button" disabled={busy} onClick={close}>{tr.common.close}</button>
        {first && <button type="button" className="primary" disabled={busy} onClick={() => void run(async () => { await configsApi.confirm(project, first.code); await load(); })}>{tr.configs.matches}</button>}
        {data && !first && <button type="button" className="primary" disabled={busy} onClick={() => window.confirm(tr.configs.leftDoneConfirm(who.name, open)) && void run(async () => done(await configsApi.settle(project, who.user, data.number)))}>{tr.configs.leftDone}</button>}
      </div>
    </Dialog>
  );
}
