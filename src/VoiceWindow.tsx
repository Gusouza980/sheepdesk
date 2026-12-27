// A janelinha dos comandos de voz: ouvindo, entendendo e o que foi entendido, antes de fazer.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { IconCheck, IconMic } from "./Icons";
import { tr } from "./i18n";
import type { VoiceCmd, VoiceView } from "./voice";

const close = () => void invoke("voice_close");
const again = () => void invoke("voice_listen");

function label(cmd: VoiceCmd, names: [number, string][], doing = false) {
  const t = doing ? tr.voice.doing : tr.voice.actions;
  if (cmd.action === "screen") return t.screen(tr.voice.screens[cmd.screen as keyof typeof tr.voice.screens] ?? cmd.screen ?? "");
  return t[cmd.action](names.find(([id]) => id === cmd.project)?.[1] ?? "?");
}

export default function VoiceWindow() {
  const [view, setView] = useState<VoiceView>({ phase: "idle" });
  const [done, setDone] = useState("");
  const [error, setError] = useState("");
  const bar = useRef<HTMLSpanElement>(null);
  const shownAt = useRef(0);

  useEffect(() => {
    const show = (v: VoiceView) => {
      shownAt.current = Date.now();
      setDone("");
      setError("");
      setView(v);
    };
    const offs = [listen<VoiceView>("voice-view", (e) => show(e.payload)), listen<number>("voice-level", (e) => bar.current?.style.setProperty("--level", String(Math.min(1, e.payload * 2.5))))];
    // O que já aconteceu enquanto a janelinha abria.
    void invoke<VoiceView>("voice_view").then((v) => setView((old) => (old.phase === "idle" ? v : old)));
    return () => offs.forEach((o) => void o.then((f) => f()));
  }, []);

  const acted = done || (view.phase === "heard" && view.answer.kind === "do");
  useEffect(() => {
    if (!acted) return;
    const t = window.setTimeout(close, 1400);
    return () => window.clearTimeout(t);
  }, [acted, view]);

  async function choose(cmd: VoiceCmd, names: [number, string][]) {
    // Um Enter que já vinha a caminho, de outro programa, não pode confirmar nada.
    if (done || Date.now() - shownAt.current < 500) return;
    try {
      await invoke("voice_run", { cmd });
      setDone(label(cmd, names, true));
    } catch (e) {
      setError(String(e));
    }
  }

  function keys(e: React.KeyboardEvent) {
    if (e.key === "Escape") return close();
    if (view.phase === "listening" && !view.hold && e.key === "Enter") {
      e.preventDefault();
      return void invoke("voice_finish");
    }
    if (view.phase !== "heard" || view.answer.kind !== "ask" || e.ctrlKey || e.altKey) return;
    const pick = view.answer.options[Number(e.key) - 1];
    if (pick) {
      e.preventDefault();
      void choose(pick, view.names);
    }
  }

  // Sem um elemento em foco, o teclado não chega aqui.
  const box = useRef<HTMLElement>(null);
  useEffect(() => {
    const target = box.current?.querySelector<HTMLElement>("[data-first]") ?? box.current;
    target?.focus();
  }, [view]);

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
              <strong className="ok row" role="status"><IconCheck size={16} />{done || (answer.kind === "do" && label(answer.cmd, view.names, true))}</strong>
            ) : answer.kind === "ask" ? (
              <>
                <strong>{answer.options.length > 1 ? tr.voice.which : tr.voice.isThis}</strong>
                {answer.options.map((o, i) => (
                  <button key={i} type="button" className={"voice-option" + (o.action === "down" ? " danger" : "")} data-first={i === 0 && answer.options.length === 1 ? "" : undefined} onClick={() => void choose(o, view.names)}>
                    {answer.options.length > 1 && <span className="mono muted">{i + 1}</span>}
                    <span className="wrap">{label(o, view.names)}</span>
                  </button>
                ))}
              </>
            ) : (
              <strong className="wrap" role="status">{answer.kind === "project" ? tr.voice.needProject : answer.kind === "later" ? tr.voice.later : tr.voice.nothing}</strong>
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
