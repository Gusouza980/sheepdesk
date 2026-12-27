// No kit do projeto: quem publica as configurações, quem pediu liberação e quem já abre.
import { useCallback, useEffect, useState } from "react";
import ConfigPublish from "./ConfigPublish";
import { Code, CodeCheck } from "./ConfigParts";
import { configsApi, type Computer, type ConfigOverview, type Confirm } from "./configs";
import { IconAlert } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { notify } from "./notifications";
import { when, type OrgStatus, type View } from "./org";
import { memberName } from "./work";
import { tr } from "./i18n";

type Props = { view: View; project: string; hasFolder: boolean; setStatus: (s: OrgStatus) => void };

export default function TeamConfigs({ view, project, hasFolder, setStatus }: Props) {
  const [all, setAll] = useState<ConfigOverview | null>(null);
  const [publishing, setPublishing] = useState(false);
  const [releasing, setReleasing] = useState<Computer | null>(null);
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
      {it?.publishes && all?.code && it.number > 0 && <div className="row"><span className="muted small">{tr.configs.yourCode}</span><Code code={all.code} /></div>}
      {publishing && <ConfigPublish view={view} project={project} close={() => { setPublishing(false); reload(); }} done={(s) => { setPublishing(false); setStatus(s); reload(); }} />}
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
