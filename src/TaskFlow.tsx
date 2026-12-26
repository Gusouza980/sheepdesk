// O fluxo de um trabalho que começa numa tarefa: onde a IA trabalha, o que acontece com o cartão e o resumo de tudo antes do sim.
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { IconAlert, IconCheck } from "./Icons";
import { tr } from "./i18n";

export type Place = "worktree" | "branch" | "current";
/** O que a tela manda para o Rust. Os aceites nunca são guardados. */
export type Flow = { place: Place; accept_main: boolean; accept_full: boolean; timer: boolean; advance: boolean } & EndSteps;
/** Conversar no app e o que ele faz quando a IA termina. */
export type EndSteps = { talk: boolean; tests: boolean; test_cmd: string; commit: boolean; installs: boolean };
export type FlowInfo = { branch: string; shared: boolean; main: string; files: number; busy: string | null; talk: boolean; test_cmd: string; sail: boolean; registries: string[]; /** Espaço livre no disco, em bytes. */ free: number | null };
export type Kept = { place: Place; agent: string; model: string; mode: "plan" | "default" | "auto"; timer: boolean; advance: boolean } & EndSteps;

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

/** Onde acompanhar a IA e, na conversa, o que o app faz quando ela termina. */
export function EndPicker({ info, mode, agent, place, busy, end, set }: { info: FlowInfo | null; mode: string; agent: string; place: Place; busy: boolean; end: EndSteps; set: (change: Partial<EndSteps>) => void }) {
  const why = agent !== "claude" ? tr.taskFlow.talkOnlyClaude : mode !== "default" ? tr.taskFlow.talkOnlyDefault : info && !info.talk ? tr.taskFlow.talkUnsupported : "";
  return (
    <>
      <div className="flow-mode">
        {tr.taskFlow.follow}
        <div className="row">
          <button type="button" disabled={busy || !!why} aria-pressed={end.talk} className={"pick" + (end.talk ? " active" : "")} onClick={() => set({ talk: true })}>{tr.taskFlow.inTalk}</button>
          <button type="button" disabled={busy} aria-pressed={!end.talk} className={"pick" + (end.talk ? "" : " active")} onClick={() => set({ talk: false })}>{tr.taskFlow.inTerminal}</button>
        </div>
        <span className="muted small">{why || (end.talk ? tr.taskFlow.talkHint : tr.taskFlow.terminalHint)}</span>
      </div>
      {end.talk && (
        <div className="flow-mode">
          {tr.taskFlow.atEnd}
          <label className="check"><input type="checkbox" checked={end.tests} disabled={busy} onChange={(e) => set({ tests: e.target.checked })} />{tr.taskFlow.runTests}</label>
          {end.tests && (
            <>
              <input type="text" className="mono" aria-label={tr.taskFlow.testCommand} placeholder="npm test" value={end.test_cmd} disabled={busy} onChange={(e) => set({ test_cmd: e.target.value })} />
              <span className="muted small">{tr.taskFlow.testsWarn}{place === "worktree" && ` ${tr.taskFlow.testsWorktree}`}{info?.sail && ` ${tr.taskFlow.testsSail}`}</span>
            </>
          )}
          <label className="check"><input type="checkbox" checked={end.commit} disabled={busy} onChange={(e) => set({ commit: e.target.checked })} />{place === "worktree" ? tr.taskFlow.commit : tr.taskFlow.commitAsk}</label>
          {!!info?.registries.length && (
            <label className="check"><input type="checkbox" checked={end.installs} disabled={busy} onChange={(e) => set({ installs: e.target.checked })} /><span>{tr.taskFlow.installs} <span className="muted small">{tr.taskFlow.installsHint(info.registries.join(", "))}</span></span></label>
          )}
        </div>
      )}
    </>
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
