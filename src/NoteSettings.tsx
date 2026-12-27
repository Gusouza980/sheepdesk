// Configurações do atalho que anota uma tarefa de qualquer lugar.
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { IconEdit } from "./Icons";
import Shortcut from "./Shortcut";
import { tr } from "./i18n";

type Status = { on: boolean; keys: string; error: string; shot_on: boolean; shot_keys: string; shot_error: string; wayland: boolean; command: string };

export default function NoteSettings() {
  const [s, setS] = useState<Status | null>(null);
  const [error, setError] = useState("");
  useEffect(() => void invoke<Status>("note_status").then(setS, (e) => setError(String(e))), []);
  const save = (shot: boolean) => (on: boolean, keys: string) => {
    setError("");
    invoke<Status>("note_set", { shot, on, keys }).then(setS, (e) => setError(String(e)));
  };
  const problems = error ? [error] : [s?.error, s?.shot_error].filter(Boolean);
  return (
    <section className="settings-section" id="quick-note">
      <div className="section-head"><div className="section-title"><IconEdit size={17} /><h2>{tr.quickNote.title}</h2></div></div>
      <div className="card stack">
        <p className="muted small">{tr.quickNote.about}</p>
        {s && (s.wayland ? (
          <p className="small wrap">{tr.quickNote.wayland} <code>{s.command}</code></p>
        ) : (
          <>
            <div className="row">
              <Shortcut label={tr.quickNote.shortcut} on={s.on} keys={s.keys} save={save(false)} />
              <span className="grow" />
              <button type="button" onClick={() => void invoke("note_open")}>{tr.quickNote.open}</button>
            </div>
            <div className="row"><Shortcut label={tr.quickNote.shotShortcut} on={s.shot_on} keys={s.shot_keys} save={save(true)} /></div>
            <p className="muted small">{tr.quickNote.shotAbout}</p>
          </>
        ))}
        {problems.map((p) => <div key={p} role="alert" className="error small wrap">{p}</div>)}
      </div>
    </section>
  );
}
