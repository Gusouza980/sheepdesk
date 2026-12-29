// A receita em edição: um cartão por passo, com só os campos do tipo dele.
import { IconPlus, IconTrash, IconChevronRight } from "./Icons";
import { blank } from "./SetupDialog";
import type { Kind, Os, Step, View } from "./setup";
import { tr } from "./i18n";

const KINDS: Kind[] = ["command", "containers", "keep", "wait", "manual"];
const MAX = 20;

/** Troca o tipo sem perder o que serve para os dois. */
function as(kind: Kind, s: Step): Step {
  const base = { name: s.name, os: s.os };
  const command = "command" in s ? s.command : "";
  const service = "service" in s ? s.service : null;
  switch (kind) {
    case "command": return { ...base, kind, command, service, done_if: "", wipes: false, retry: 0 };
    case "keep": return { ...base, kind, command, service };
    case "containers": return { ...base, kind };
    case "wait": return { ...base, kind, url: "http://localhost:", status: 0, seconds: 120 };
    case "manual": return { ...base, kind, text: "" };
  }
}

type Props = { steps: Step[]; set: (s: Step[]) => void; view: View; note: string; busy: boolean; back: () => void; save: () => void };

export default function SetupEditor({ steps, set, view, note, busy, back, save }: Props) {
  const put = (i: number, part: Partial<Step>) => set(steps.map((s, n) => (n === i ? ({ ...s, ...part } as Step) : s)));
  const move = (i: number, by: number) => {
    const next = [...steps];
    [next[i], next[i + by]] = [next[i + by], next[i]];
    set(next);
  };
  const number = (v: string) => Math.max(0, Math.min(9999, Number.parseInt(v, 10) || 0));

  return (
    <>
      {note && <p className="small org-p" role="status">{note}</p>}
      <ol className="setup-steps">
        {steps.map((s, i) => (
          <li key={i} className="setup-edit" aria-label={tr.setup.step(i + 1)}>
            <div className="setup-fields">
              <label className="setup-name">{tr.setup.name}<input maxLength={80} value={s.name} onChange={(e) => put(i, { name: e.target.value })} /></label>
              <label title={tr.setup.kindHints[s.kind]}>{tr.setup.kind}
                <select value={s.kind} onChange={(e) => set(steps.map((x, n) => (n === i ? as(e.target.value as Kind, x) : x)))}>
                  {KINDS.filter((k) => k !== "containers" || view.docker || s.kind === k).map((k) => <option key={k} value={k}>{tr.setup.kinds[k]}</option>)}
                </select>
              </label>
              <label>{tr.setup.os}
                <select value={s.os} onChange={(e) => put(i, { os: e.target.value as Os })}>
                  <option value="any">{tr.setup.anyOs}</option><option value="linux">{tr.setup.linux}</option><option value="windows">{tr.setup.windows}</option>
                </select>
              </label>
              <div className="row setup-tools">
                <button type="button" className="ghost icon-btn setup-up" disabled={i === 0} title={tr.setup.up} aria-label={`${tr.setup.up}: ${s.name || tr.setup.step(i + 1)}`} onClick={() => move(i, -1)}><IconChevronRight size={14} /></button>
                <button type="button" className="ghost icon-btn setup-down" disabled={i === steps.length - 1} title={tr.setup.down} aria-label={`${tr.setup.down}: ${s.name || tr.setup.step(i + 1)}`} onClick={() => move(i, 1)}><IconChevronRight size={14} /></button>
                <button type="button" className="ghost icon-btn" title={tr.common.remove} aria-label={tr.setup.removeStep(s.name || String(i + 1))} onClick={() => set(steps.filter((_, n) => n !== i))}><IconTrash size={14} /></button>
              </div>
            </div>
            <span className="muted small">{tr.setup.kindHints[s.kind]}</span>
            {(s.kind === "command" || s.kind === "keep") && (
              <div className="setup-fields">
                <label className="setup-wide">{tr.setup.command}<input className="mono" maxLength={1000} spellCheck={false} value={s.command} onChange={(e) => put(i, { command: e.target.value })} /></label>
                {(view.services.length > 0 || s.service) && (
                  <label>{tr.setup.where}
                    <select value={s.service ?? ""} onChange={(e) => put(i, { service: e.target.value || null })}>
                      <option value="">{tr.setup.machine}</option>
                      {[...new Set([...view.services, ...(s.service ? [s.service] : [])])].map((n) => <option key={n} value={n}>{n}</option>)}
                    </select>
                  </label>
                )}
              </div>
            )}
            {s.kind === "command" && (
              <div className="setup-fields">
                <label>{tr.setup.doneIf}<input className="mono" maxLength={200} spellCheck={false} placeholder={tr.setup.doneIfHint} value={s.done_if} onChange={(e) => put(i, { done_if: e.target.value })} /></label>
                <label>{tr.setup.retryFor}<input inputMode="numeric" disabled={s.wipes} value={s.retry || ""} placeholder="0" onChange={(e) => put(i, { retry: number(e.target.value) })} /></label>
                <label className="check setup-check"><input type="checkbox" checked={s.wipes} onChange={(e) => put(i, { wipes: e.target.checked })} /><span>{tr.setup.wipesField}</span></label>
              </div>
            )}
            {s.kind === "wait" && (
              <div className="setup-fields">
                <label className="setup-wide">{tr.setup.url}<input className="mono" maxLength={300} spellCheck={false} value={s.url} onChange={(e) => put(i, { url: e.target.value })} /></label>
                <label>{tr.setup.status}<input inputMode="numeric" placeholder={tr.setup.anyStatus} value={s.status || ""} onChange={(e) => put(i, { status: number(e.target.value) })} /></label>
                <label>{tr.setup.seconds}<input inputMode="numeric" value={s.seconds || ""} onChange={(e) => put(i, { seconds: number(e.target.value) })} /></label>
              </div>
            )}
            {s.kind === "manual" && <label className="setup-wide">{tr.setup.manualText}<input maxLength={500} value={s.text} onChange={(e) => put(i, { text: e.target.value })} /></label>}
          </li>
        ))}
      </ol>
      <div className="row between setup-foot">
        <button type="button" className="ghost" disabled={steps.length >= MAX} onClick={() => set([...steps, blank(view)])}><IconPlus size={14} />{tr.setup.add}</button>
        <div className="row">
          <button type="button" disabled={busy} onClick={back}>{tr.common.cancel}</button>
          <button type="button" className="primary" disabled={busy} onClick={save}>{busy ? tr.common.saving : tr.common.save}</button>
        </div>
      </div>
    </>
  );
}
