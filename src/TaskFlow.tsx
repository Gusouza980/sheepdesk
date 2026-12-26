// O fluxo de um trabalho que começa numa tarefa: onde a IA trabalha, o que acontece com o cartão e o resumo de tudo antes do sim.
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { IconAlert, IconCheck } from "./Icons";
import { tr } from "./i18n";

export type Place = "worktree" | "branch" | "current";
/** O que a tela manda para o Rust. Os aceites nunca são guardados. */
export type Flow = { place: Place; accept_main: boolean; accept_full: boolean; timer: boolean; advance: boolean };
export type FlowInfo = { branch: string; shared: boolean; main: string; files: number; busy: string | null };
export type Kept = { place: Place; agent: string; model: string; mode: "plan" | "default" | "auto"; timer: boolean; advance: boolean };

export const PLACES: Place[] = ["worktree", "branch", "current"];
const key = (project: number) => `task-flow:${project}`;

export function keptFlow(project: number): Partial<Kept> {
  try {
    const kept = JSON.parse(localStorage.getItem(key(project)) ?? "{}");
    return PLACES.includes(kept.place) ? kept : { ...kept, place: undefined };
  } catch {
    return {};
  }
}

export const keepFlow = (project: number, flow: Kept) => localStorage.setItem(key(project), JSON.stringify(flow));

export function useFlowInfo(project: number, on: boolean) {
  const [info, setInfo] = useState<FlowInfo | null>(null);
  const [failed, setFailed] = useState("");
  useEffect(() => {
    if (!on) return;
    let live = true;
    const load = () => invoke<FlowInfo>("ai_flow_info", { projectId: project }).then((i) => live && (setInfo(i), setFailed("")), (e) => live && setFailed(String(e)));
    setInfo(null);
    void load();
    // A pessoa pode ter ido guardar as mudanças em outra janela.
    window.addEventListener("focus", load);
    return () => {
      live = false;
      window.removeEventListener("focus", load);
    };
  }, [project, on]);
  return { info, failed };
}

/** Por que este lugar não serve agora. Vazio: serve. */
export function blockedPlace(place: Place, info: FlowInfo | null): string {
  if (place === "worktree" || !info) return "";
  if (info.busy) return info.busy;
  if (info.files > 0) return tr.taskFlow.dirty(info.files);
  if (place === "current" && !info.branch) return tr.taskFlow.noBranch;
  return "";
}

export function PlacePicker({ place, setPlace, info, failed, busy, accepted, setAccepted }: { place: Place; setPlace: (p: Place) => void; info: FlowInfo | null; failed: string; busy: boolean; accepted: boolean; setAccepted: (on: boolean) => void }) {
  const why = blockedPlace(place, info);
  return (
    <div className="flow-places" role="radiogroup" aria-label={tr.taskFlow.where}>
      <span>{tr.taskFlow.where}</span>
      {PLACES.map((p) => (
        <label key={p} className={"flow-place" + (place === p ? " active" : "")}>
          <input type="radio" name="flow-place" checked={place === p} disabled={busy} onChange={() => setPlace(p)} />
          <span>
            <strong>{p === "current" && info?.branch ? tr.taskFlow.currentNamed(info.branch) : tr.taskFlow.place[p]}</strong>
            <span className="muted small">{tr.taskFlow.placeText[p]}</span>
          </span>
        </label>
      ))}
      {(why || failed) && <div className="banner danger small"><IconAlert size={15} /><span className="grow wrap">{why || failed}</span></div>}
      {!why && place === "current" && info?.shared && (
        <div className="banner warning small">
          <label className="check"><input type="checkbox" checked={accepted} disabled={busy} onChange={(e) => setAccepted(e.target.checked)} />{tr.taskFlow.acceptMain(info.branch)}</label>
        </div>
      )}
    </div>
  );
}

/** Uma frase por passo, na ordem em que acontecem. */
export function Steps({ steps }: { steps: string[] }) {
  return (
    <section className="flow-steps">
      <strong className="small">{tr.taskFlow.happens}</strong>
      <ol className="small">{steps.map((s) => <li key={s}><IconCheck size={13} />{s}</li>)}</ol>
    </section>
  );
}
