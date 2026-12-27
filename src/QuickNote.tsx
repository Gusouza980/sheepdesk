// A janelinha que o atalho abre por cima de qualquer programa: escrever, colar uma captura e voltar.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { IconPlus } from "./Icons";
import TaskImages, { imageBytes, pastedImages } from "./TaskImages";
import { tr } from "./i18n";

const close = () => void invoke("note_close");

export default function QuickNote() {
  const [projects, setProjects] = useState<{ id: number; name: string }[] | null>(null);
  const [project, setProject] = useState(0);
  const [title, setTitle] = useState("");
  const [notes, setNotes] = useState("");
  const [images, setImages] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [error, setError] = useState("");
  const first = useRef<HTMLInputElement>(null);

  useEffect(() => {
    invoke<{ list: { id: number; name: string }[]; last: number | null }>("note_projects").then(
      (p) => {
        setProjects(p.list);
        setProject(p.last ?? p.list[0]?.id ?? 0);
      },
      (e) => setError(String(e)),
    );
  }, []);
  // O retrato da tela, quando foi esse o atalho. Com a janelinha já aberta, ele chega depois.
  useEffect(() => {
    const take = () => void invoke<string | null>("note_shot").then(
      (shot) => shot && setImages((old) => [...old, shot]),
      (e) => setError(tr.quickNote.shotFailed(String(e))),
    );
    take();
    const off = listen("note-shot", take);
    return () => void off.then((f) => f());
  }, []);
  useEffect(() => first.current?.focus(), [projects]);

  async function save() {
    if (busy || saved || !title.trim() || !project) return;
    setBusy(true);
    setError("");
    try {
      await invoke("note_save", { projectId: project, title, notes, images: images.map(imageBytes) });
      setSaved(true);
      window.setTimeout(close, 700);
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  function keys(e: React.KeyboardEvent) {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      void save();
    } else if (e.key === "Escape") {
      // Um Esc sem querer não joga fora o que já foi escrito.
      if (leaving || !(title.trim() || notes.trim() || images.length)) close();
      else setLeaving(true);
    } else setLeaving(false);
  }

  if (projects && !projects.length) return <main className="quick-note"><p>{tr.quickNote.noProjects}</p><button type="button" onClick={close}>{tr.common.close}</button></main>;
  return (
    <form
      className="quick-note"
      aria-label={tr.quickNote.title}
      onSubmit={(e) => { e.preventDefault(); void save(); }}
      onKeyDown={keys}
      onPaste={(e) => void pastedImages(e).then((all) => all.length && setImages((old) => [...old, ...all]), (x) => setError(String(x)))}
    >
      <input ref={first} className="note-title" aria-label={tr.common.title} placeholder={tr.quickNote.what} value={title} maxLength={300} disabled={busy} onChange={(e) => setTitle(e.target.value)} />
      <textarea className="note-text" aria-label={tr.common.description} placeholder={tr.quickNote.more} value={notes} disabled={busy} onChange={(e) => setNotes(e.target.value)} />
      <TaskImages images={images} busy={busy} remove={(i) => setImages(images.filter((_, n) => n !== i))} />
      {error && <div className="error small wrap" role="alert">{error}</div>}
      <div className="row">
        <select className="grow" aria-label={tr.common.project} value={project} disabled={busy || !projects} onChange={(e) => setProject(Number(e.target.value))}>
          {projects?.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
        <button type="submit" className="primary" disabled={busy || !title.trim() || !project}><IconPlus size={14} />{tr.quickNote.save}</button>
      </div>
      <div className={"small " + (saved ? "ok" : leaving ? "warn" : "muted")} role="status">{saved ? tr.quickNote.saved : leaving ? tr.quickNote.leave : tr.quickNote.keys}</div>
    </form>
  );
}
