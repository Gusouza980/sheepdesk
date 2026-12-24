// Pedaços que as telas de tarefas, publicação, servidores, incidentes e métricas dividem.
import { useEffect, useState } from "react";
import { IconAlert, IconRefresh } from "./Icons";
import { flowApi, levelName, projectName, type Solution } from "./flow";
import type { View } from "./org";
import { day } from "./org";
import { tr } from "./i18n";

export const NeedsUpdate = () => <div className="banner warning small"><span className="grow">{tr.flow.needsUpdate}</span></div>;

export const Failed = ({ text }: { text: string }) => text ? <div className="banner danger small" role="alert"><span className="grow wrap">{text}</span></div> : null;

/** Um projeto que não pôde ser lido: os outros continuam na tela. */
export function NotRead({ name, text, openSettings }: { name: string; text: string; openSettings: () => void }) {
  return (
    <div className="banner warning small">
      <IconAlert size={15} />
      <span className="grow wrap"><b>{name}</b>: {text}</span>
      <button type="button" onClick={openSettings}>{tr.common.aiIntegrations}</button>
    </div>
  );
}

export function Reload({ loading, load }: { loading: boolean; load: () => Promise<void> }) {
  return <button type="button" className="ghost" disabled={loading} onClick={() => void load()}><IconRefresh size={14} />{loading ? tr.common.refreshing : tr.common.refresh}</button>;
}

export function ProjectPick({ view, value, set, all }: { view: View; value: string; set: (id: string) => void; all?: string }) {
  if (view.projects.length < 2) return null;
  return (
    <select aria-label={tr.common.project} value={value} onChange={(e) => set(e.target.value)}>
      {all && <option value="">{all}</option>}
      {view.projects.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
    </select>
  );
}

/** Só texto: nada do que outra pessoa escreveu vira link ou HTML. */
export function SolutionText({ of }: { of: { error: string; cause: string; fix: string } }) {
  return (
    <dl className="work-facts">
      {of.error && <><dt>{tr.flow.errorShown}</dt><dd className="work-text mono">{of.error}</dd></>}
      {of.cause && <><dt>{tr.flow.cause}</dt><dd className="work-text">{of.cause}</dd></>}
      {of.fix && <><dt>{tr.flow.fix}</dt><dd className="work-text">{of.fix}</dd></>}
    </dl>
  );
}

/** Soluções do time parecidas com o que está sendo descrito. Uma falha aqui não atrapalha quem escreve. */
export function Similar({ view, text }: { view: View; text: string }) {
  const [found, setFound] = useState<Solution[]>([]);
  const ready = !!view.delivery && text.trim().length >= 8;
  useEffect(() => {
    if (!ready) return setFound([]);
    let live = true;
    const timer = window.setTimeout(() => void flowApi.solutions(text, true).then((s) => live && setFound(s), () => live && setFound([])), 900);
    return () => { live = false; window.clearTimeout(timer); };
  }, [text, ready]);
  if (found.length === 0) return null;
  return (
    <div className="flow-similar" role="status">
      <strong className="small">{tr.flow.similar}</strong>
      {found.map((s) => (
        <details key={s.id}>
          <summary>{s.title} <span className="muted small">{projectName(view, s.project_id)} · {levelName(s.severity)} · {day(s.closed_at)}</span></summary>
          <SolutionText of={s} />
        </details>
      ))}
    </div>
  );
}
