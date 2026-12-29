// Configurações dos comandos de voz: baixar o que falta, ligar, trocar o atalho, experimentar e apagar.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { IconMic } from "./Icons";
import Shortcut from "./Shortcut";
import { tr } from "./i18n";
import type { VoiceStatus } from "./voice";

const mb = (n: number) => Math.round(n / 1_000_000);

export default function VoiceSettings() {
  const [s, setS] = useState<VoiceStatus | null>(null);
  const [seen, setSeen] = useState<number | null>(null);
  const [asking, setAsking] = useState(false);
  const [error, setError] = useState("");
  const [alias, setAlias] = useState("");
  const [owner, setOwner] = useState(0);

  const read = () => invoke<VoiceStatus>("voice_status").then((v) => {
    setS(v);
    setSeen(v.installing ? v.seen : null);
    return v;
  });
  useEffect(() => {
    void read().catch((e) => setError(String(e)));
    const off = listen<number>("voice-install", (e) => setSeen(e.payload));
    return () => void off.then((f) => f());
  }, []);
  // Um download que começou antes de esta tela abrir: quem esperava a resposta já não está aqui.
  const elsewhere = s?.installing;
  useEffect(() => {
    if (!elsewhere) return;
    const t = window.setInterval(() => void read().catch(() => {}), 2000);
    return () => window.clearInterval(t);
  }, [elsewhere]);

  const run = async (command: string, args?: Record<string, unknown>) => {
    setError("");
    try {
      setS(await invoke<VoiceStatus>(command, args));
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    }
  };
  const install = async () => {
    setSeen(0);
    await run("voice_install");
    setSeen(null);
  };

  const problem = error || s?.error;
  return (
    <section className="settings-section" id="voice">
      <div className="section-head"><div className="section-title"><IconMic size={17} /><h2>{tr.voice.title}</h2></div></div>
      <div className="card stack">
        <p className="muted small">{tr.voice.about}</p>
        {s && !s.supported && <p className="small">{tr.voice.onlyLinux}</p>}
        {s?.supported && !s.ready && (seen === null ? (
          <div className="row"><span className="small wrap grow">{tr.voice.needs(mb(s.total))}</span><button type="button" className="primary" onClick={() => void install()}>{tr.voice.install}</button></div>
        ) : (
          <div className="row">
            <progress className="grow" max={s.total} value={seen} aria-label={tr.voice.installing} />
            <span className="small mono">{tr.voice.progress(mb(seen), mb(s.total))}</span>
            <button type="button" onClick={() => void invoke("voice_install_cancel")}>{tr.common.cancel}</button>
          </div>
        ))}
        {s?.supported && s.ready && (
          <>
            <div className="row">
              {s.wayland ? <span className="small wrap">{tr.voice.wayland}</span> : <Shortcut label={tr.voice.shortcut} on={s.on} keys={s.keys} save={(on, keys) => void run("voice_set", { on, keys })} />}
              <span className="grow" />
              <button type="button" onClick={() => void invoke("voice_listen")}><IconMic size={14} />{tr.voice.tryIt}</button>
            </div>
            <p className="muted small wrap">{s.lang === "en" ? tr.voice.examplesEn : tr.voice.examples}</p>
            <p className="muted small wrap">{tr.voice.safety}</p>
            <div className="row">
              <span className="small">{tr.voice.language}</span>
              <select aria-label={tr.voice.language} value={s.lang} onChange={(e) => void run("voice_prefer", { lang: e.target.value, help: s.help })}>
                <option value="pt">{tr.voice.langPt}</option>
                <option value="en">{tr.voice.langEn}</option>
              </select>
            </div>
            {s.lang === "en" && <p className="muted small wrap">{tr.voice.enNote}</p>}
            <label className="check"><input type="checkbox" checked={s.help} onChange={(e) => void run("voice_prefer", { lang: s.lang, help: e.target.checked })} />{tr.voice.aiHelp}</label>
            <p className="muted small wrap">{tr.voice.aiHelpAbout(s.helper)}</p>
            <h3>{tr.voice.aliases}</h3>
            <p className="muted small wrap">{tr.voice.aliasesAbout}</p>
            {s.aliases.length > 0 && (
              <ul className="voice-aliases">
                {s.aliases.map((a) => (
                  <li key={a.name} className="row">
                    <span className="wrap grow">“{a.name}” → {s.projects.find(([id]) => id === a.project)?.[1]}</span>
                    <button type="button" className="ghost" aria-label={tr.voice.aliasRemove(a.name)} onClick={() => void run("voice_alias_remove", { name: a.name })}>{tr.voice.remove}</button>
                  </li>
                ))}
              </ul>
            )}
            {s.projects.length > 0 && (
              <form className="row" onSubmit={(e) => { e.preventDefault(); void run("voice_alias_add", { project: owner || s.projects[0][0], names: [alias] }).then((ok) => ok && setAlias("")); }}>
                <input className="grow" aria-label={tr.voice.aliasName} placeholder={tr.voice.aliasName} value={alias} maxLength={40} onChange={(e) => setAlias(e.target.value)} />
                <select aria-label={tr.common.project} value={owner || s.projects[0][0]} onChange={(e) => setOwner(Number(e.target.value))}>
                  {s.projects.map(([id, name]) => <option key={id} value={id}>{name}</option>)}
                </select>
                <button type="submit" disabled={!alias.trim()}>{tr.common.add}</button>
              </form>
            )}
            <div className="row">
              {asking ? (
                <><span className="small wrap grow">{tr.voice.removeAsk}</span><button type="button" onClick={() => setAsking(false)}>{tr.common.cancel}</button><button type="button" className="danger" onClick={() => { setAsking(false); void run("voice_remove"); }}>{tr.voice.remove}</button></>
              ) : (
                <button type="button" className="ghost" onClick={() => setAsking(true)}>{tr.voice.removeOpen(mb(s.total))}</button>
              )}
            </div>
          </>
        )}
        {problem && <div role="alert" className="error small wrap">{problem}</div>}
      </div>
    </section>
  );
}
