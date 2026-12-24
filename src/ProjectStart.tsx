// No kit do projeto: o modelo do `.env` (só nomes) e os primeiros passos de quem entra.
import { useState } from "react";
import { IconPlus, IconTrash } from "./Icons";
import type { OrgStatus, View } from "./org";
import { workApi, type EnvVar } from "./work";
import { tr } from "./i18n";

type Props = { view: View; project: string; edits: boolean; busy: boolean; hasFolder: boolean; setStatus: (s: OrgStatus) => void };

export default function ProjectStart(props: Props) {
  if (!props.view.work) return <div className="banner warning small"><span className="grow">{tr.work.needsUpdate}</span></div>;
  return <><Model {...props} /><Steps {...props} /></>;
}

function Model({ view, project, edits, busy, hasFolder, setStatus }: Props) {
  const saved = view.work!.env.filter((v) => v.project_id === project).map(({ file, name, note }) => ({ file, name, note }));
  const [vars, setVars] = useState<EnvVar[]>(saved);
  const [note, setNote] = useState("");
  const [error, setError] = useState("");
  const [working, setWorking] = useState(false);
  const clean = vars.filter((v) => v.name.trim()).map((v) => ({ file: v.file.trim() || ".env", name: v.name.trim(), note: v.note.trim() }));
  const changed = JSON.stringify(clean) !== JSON.stringify(saved);
  const set = (i: number, part: Partial<EnvVar>) => setVars(vars.map((v, n) => (n === i ? { ...v, ...part } : v)));

  async function run(work: () => Promise<void>) {
    setWorking(true);
    setError("");
    setNote("");
    try {
      await work();
    } catch (e) {
      setError(String(e));
    } finally {
      setWorking(false);
    }
  }
  const pull = () => run(async () => {
    const found = (await workApi.envNames(project)).filter((v) => !clean.some((c) => c.file === v.file && c.name === v.name));
    setVars([...clean, ...found]);
    setNote(tr.work.modelPulled(found.length));
  });

  return (
    <section className="card">
      <strong className="card-title">{tr.work.modelTitle}</strong>
      <p className="muted small org-p">{tr.work.modelText}</p>
      {error && <div className="banner danger small" role="alert">{error}</div>}
      {note && <p className="small org-p" role="status">{note}</p>}
      {vars.length === 0 && <p className="muted small org-p">{tr.work.modelEmpty}</p>}
      {!edits && vars.length > 0 && (
        <ul className="lib-list">{vars.map((v) => <li key={`${v.file}:${v.name}`} className="small"><code>{v.name}</code> <span className="muted">{v.file}{v.note && ` · ${v.note}`}</span></li>)}</ul>
      )}
      {edits && vars.length > 0 && (
        <div className="work-model">
          <span className="muted small">{tr.work.modelName}</span><span className="muted small">{tr.work.modelNote}</span><span className="muted small">{tr.work.modelFile}</span><span />
          {vars.map((v, i) => [
            <input key={`n${i}`} className="mono" aria-label={tr.work.modelName} maxLength={100} spellCheck={false} placeholder="DB_PASSWORD" value={v.name} onChange={(e) => set(i, { name: e.target.value })} />,
            <input key={`d${i}`} aria-label={tr.work.modelNote} maxLength={200} placeholder={tr.work.modelNoteHint} value={v.note} onChange={(e) => set(i, { note: e.target.value })} />,
            <input key={`f${i}`} className="mono" aria-label={tr.work.modelFile} maxLength={120} spellCheck={false} placeholder=".env" value={v.file} onChange={(e) => set(i, { file: e.target.value })} />,
            <button key={`x${i}`} type="button" className="ghost icon-btn" title={tr.common.remove} aria-label={`${tr.common.remove}: ${v.name}`} onClick={() => setVars(vars.filter((_, n) => n !== i))}><IconTrash size={14} /></button>,
          ])}
        </div>
      )}
      {edits && (
        <div className="row between">
          <div className="row">
            <button type="button" className="ghost" onClick={() => setVars([...vars, { file: vars.at(-1)?.file ?? ".env", name: "", note: "" }])}><IconPlus size={14} />{tr.work.modelAdd}</button>
            {hasFolder && <button type="button" className="ghost" disabled={working} onClick={() => void pull()}>{tr.work.modelPull}</button>}
          </div>
          <button type="button" className="primary" disabled={busy || working || !changed} onClick={() => void run(async () => { setStatus(await workApi.saveEnv(project, clean)); setVars(clean); })}>{working ? tr.common.saving : tr.common.save}</button>
        </div>
      )}
    </section>
  );
}

function Steps({ view, project, edits, busy, setStatus }: Props) {
  const saved = view.work!.steps.find((s) => s.project_id === project)?.body ?? "";
  const [body, setBody] = useState(saved);
  const [error, setError] = useState("");
  const [working, setWorking] = useState(false);

  async function save() {
    setWorking(true);
    setError("");
    try {
      setStatus(await workApi.saveSteps(project, body));
    } catch (e) {
      setError(String(e));
    } finally {
      setWorking(false);
    }
  }
  return (
    <section className="card">
      <strong className="card-title">{tr.work.stepsTitle}</strong>
      <p className="muted small org-p">{tr.work.stepsText}</p>
      {error && <div className="banner danger small" role="alert">{error}</div>}
      {edits ? (
        <>
          <textarea aria-label={tr.work.stepsTitle} rows={5} maxLength={4000} placeholder={tr.work.stepsHint} value={body} onChange={(e) => setBody(e.target.value)} />
          <div className="row end"><button type="button" className="primary" disabled={busy || working || body.trim() === saved} onClick={() => void save()}>{working ? tr.common.saving : tr.common.save}</button></div>
        </>
      ) : <p className="small org-p work-text">{saved || tr.work.stepsEmpty}</p>}
    </section>
  );
}
