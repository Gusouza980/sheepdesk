// A janelinha dos comandos de voz: ouvindo, entendendo e o que foi entendido, antes de fazer.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { IconCheck, IconMic } from "./Icons";
import { tr } from "./i18n";
import type { VoiceCmd, VoiceHeard, VoiceView } from "./voice";

const close = () => void invoke("voice_close");
const again = () => void invoke("voice_listen");

const nameOf = (list: [number, string][], id: number | null) => list.find(([x]) => x === id)?.[1] ?? "?";

function label(cmd: VoiceCmd, view: VoiceHeard, doing = false) {
  const t = doing ? tr.voice.doing : tr.voice.actions;
  if (cmd.action === "screen") return t.screen(tr.voice.screens[cmd.screen as keyof typeof tr.voice.screens] ?? cmd.screen ?? "");
  if (cmd.action === "stop") return t.stop();
  if (cmd.action === "start") return t.start(nameOf(view.tasks, cmd.task));
  const project = nameOf(view.names, cmd.project);
  return cmd.action === "branch" ? t.branch(project, cmd.branch?.name ?? "?") : t[cmd.action](project);
}

/** O que a pessoa precisa saber antes de trocar de branch, e se a troca pode acontecer. */
function before(cmd: VoiceCmd, view: VoiceHeard): { text: string; off: boolean } | null {
  if (cmd.action !== "branch") return null;
  const place = view.places.find((p) => p.project === cmd.project);
  if (!place) return null;
  if (place.blocked) return { text: place.blocked, off: true };
  if (place.branch === cmd.branch?.name) return { text: tr.voice.alreadyThere, off: true };
  return { text: [tr.voice.now(place.branch), place.files > 0 && tr.voice.carries(place.files)].filter(Boolean).join(" "), off: false };
}

export default function VoiceWindow() {
  const [view, setView] = useState<VoiceView>({ phase: "idle" });
  const [done, setDone] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const bar = useRef<HTMLSpanElement>(null);
  const shownAt = useRef(0);

  useEffect(() => {
    const show = (v: VoiceView) => {
      shownAt.current = Date.now();
      setDone("");
      setError("");
      setBusy(false);
      setView(v);
    };
    const offs = [listen<VoiceView>("voice-view", (e) => show(e.payload)), listen<number>("voice-level", (e) => bar.current?.style.setProperty("--level", String(Math.min(1, e.payload * 2.5))))];
    // O que já aconteceu enquanto a janelinha abria.
    void invoke<VoiceView>("voice_view").then((v) => setView((old) => (old.phase === "idle" ? v : old)));
    return () => offs.forEach((o) => void o.then((f) => f()));
  }, []);

  const heard = view.phase === "heard" ? view : null;
  const teach = done ? heard?.teach : null;
  const acted = done || (view.phase === "heard" && view.answer.kind === "do");
  useEffect(() => {
    // Com um apelido a oferecer, a janelinha espera a resposta.
    if (!acted || teach) return;
    const t = window.setTimeout(close, 1400);
    return () => window.clearTimeout(t);
  }, [acted, view]);

  async function choose(cmd: VoiceCmd, from: VoiceHeard) {
    // Um Enter que já vinha a caminho, de outro programa, não pode confirmar nada.
    if (done || busy || before(cmd, from)?.off || Date.now() - shownAt.current < 500) return;
    try {
      await invoke("voice_run", { cmd });
      setDone(label(cmd, from, true));
    } catch (e) {
      setError(String(e));
    }
  }

  /** O que demora ou muda a resposta: a nova chega pelo mesmo aviso da fala. */
  async function call(command: string, args?: Record<string, unknown>) {
    setBusy(true);
    setError("");
    try {
      await invoke(command, args);
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  }

  function keys(e: React.KeyboardEvent) {
    if (e.key === "Escape") return close();
    if (view.phase === "listening" && !view.hold && e.key === "Enter") {
      e.preventDefault();
      return void invoke("voice_finish");
    }
    if (view.phase !== "heard" || view.answer.kind !== "ask" || e.ctrlKey || e.altKey || (e.target as HTMLElement).tagName === "SELECT") return;
    const pick = view.answer.options[Number(e.key) - 1];
    if (pick) {
      e.preventDefault();
      void choose(pick, view);
    }
  }

  // Sem um elemento em foco, o teclado não chega aqui.
  const box = useRef<HTMLElement>(null);
  useEffect(() => {
    const target = box.current?.querySelector<HTMLElement>("[data-first]") ?? box.current;
    target?.focus();
  }, [view, done]);

  const said = view.phase === "heard" ? view.said.filter((s, i, all) => s && all.indexOf(s) === i) : [];
  const answer = view.phase === "heard" ? view.answer : null;
  return (
    <main ref={box} className="voice-window" tabIndex={-1} onKeyDown={keys} aria-label={tr.voice.title}>
      {(view.phase === "listening" || view.phase === "idle") && (
        <div className="voice-center">
          <span ref={bar} className={"voice-mic" + (view.phase === "listening" ? " on" : "")}><IconMic size={30} /></span>
          <strong role="status">{view.phase === "listening" ? tr.voice.speak : tr.voice.opening}</strong>
          {view.phase === "listening" && (view.hold ? <span className="muted small">{tr.voice.release}</span> : <button type="button" className="primary" data-first onClick={() => void invoke("voice_finish")}>{tr.voice.finish}</button>)}
        </div>
      )}
      {view.phase === "thinking" && <div className="voice-center"><span className="voice-mic"><IconMic size={30} /></span><strong role="status">{tr.voice.thinking}</strong></div>}
      {view.phase === "problem" && (
        <div className="voice-center">
          <span className="wrap" role="alert">{view.text}</span>
          <div className="row"><button type="button" onClick={close}>{tr.common.close}</button><button type="button" className="primary" data-first onClick={again}>{tr.voice.again}</button></div>
        </div>
      )}
      {view.phase === "heard" && answer && (
        <>
          <div className="stack grow">
            {acted ? (
              <strong className="ok row" role="status"><IconCheck size={16} />{done || (answer.kind === "do" && label(answer.cmd, view, true))}</strong>
            ) : answer.kind === "ask" ? (
              <>
                <strong>{answer.options.length > 1 ? tr.voice.which : tr.voice.isThis}</strong>
                {answer.options.map((o, i) => {
                  const note = before(o, view);
                  return (
                    <button key={i} type="button" className={"voice-option" + (o.action === "down" ? " danger" : "")} disabled={busy || note?.off} data-first={i === 0 && answer.options.length === 1 && !note?.off ? "" : undefined} onClick={() => void choose(o, view)}>
                      {answer.options.length > 1 && <span className="mono muted">{i + 1}</span>}
                      <span className="voice-what"><span className="wrap">{label(o, view)}</span>{note && <span className="small muted wrap">{note.text}</span>}</span>
                    </button>
                  );
                })}
              </>
            ) : (
              <strong className="wrap" role="status">{answer.kind === "nobranch" ? tr.voice.noBranch(nameOf(view.names, answer.project)) : answer.kind === "project" ? tr.voice.needProject : answer.kind === "idle" ? tr.voice.noTimer : answer.kind === "notask" ? tr.voice.noTask : tr.voice.nothing}</strong>
            )}
            {teach && (
              <div className="stack">
                <span className="wrap">{tr.voice.teach(teach[1].map((n) => `“${n}”`).join(` ${tr.voice.or} `), nameOf(view.names, teach[0]))}</span>
                <div className="row"><button type="button" onClick={close}>{tr.voice.notNow}</button><button type="button" className="primary" data-first disabled={busy} onClick={() => void call("voice_alias_add", { project: teach[0], names: teach[1] }).then((ok) => ok && close())}>{tr.voice.teachSave}</button></div>
              </div>
            )}
            {!acted && (view.fixable || view.help) && (
              <div className="row voice-more">
                {view.fixable && (
                  <select aria-label={tr.voice.otherProject} value="" disabled={busy} onChange={(e) => void call("voice_fix", { project: Number(e.target.value) })}>
                    <option value="" disabled>{tr.voice.otherProject}</option>
                    {view.names.map(([id, name]) => <option key={id} value={id}>{name}</option>)}
                  </select>
                )}
                {view.help && <button type="button" disabled={busy} onClick={() => void call("voice_help")}>{busy ? tr.voice.asking : tr.voice.askAi}</button>}
              </div>
            )}
            {error && <div role="alert" className="error small wrap">{error}</div>}
            {said.length > 0 && <div className="muted small wrap">{tr.voice.heard} {said.map((s) => `“${s}”`).join(` ${tr.voice.or} `)}</div>}
          </div>
          {!acted && <div className="row"><button type="button" onClick={close}>{tr.common.cancel}</button><span className="grow" /><button type="button" data-first={answer.kind !== "ask" ? "" : undefined} onClick={again}><IconMic size={14} />{tr.voice.again}</button></div>}
        </>
      )}
    </main>
  );
}
