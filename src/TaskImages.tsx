// As capturas de uma tarefa: colar, ver em tamanho maior e tirar.
import { useState } from "react";
import { IconX } from "./Icons";
import { tr } from "./i18n";

/** As imagens que estão sendo coladas, como `data:`. Texto colado segue o caminho normal. */
export async function pastedImages(e: React.ClipboardEvent): Promise<string[]> {
  const files = [...e.clipboardData.items].filter((i) => i.kind === "file" && i.type.startsWith("image/")).map((i) => i.getAsFile()).filter((f): f is File => !!f);
  if (!files.length) return [];
  e.preventDefault();
  return Promise.all(files.map((f) => new Promise<string>((done, fail) => {
    const reader = new FileReader();
    reader.onload = () => done(String(reader.result));
    reader.onerror = () => fail(reader.error);
    reader.readAsDataURL(f);
  })));
}

/** Só o conteúdo: é o que o Rust recebe. */
export const imageBytes = (data: string) => data.slice(data.indexOf(",") + 1);

export default function TaskImages({ images, remove, busy }: { images: string[]; remove: (index: number) => void; busy?: boolean }) {
  const [open, setOpen] = useState<number | null>(null);
  if (!images.length) return null;
  return (
    <div className="task-images">
      {images.map((src, i) => (
        <span key={i} className={"task-image" + (open === i ? " is-open" : "")}>
          <button type="button" className="ghost" aria-expanded={open === i} aria-label={tr.quickNote.seeImage(i + 1)} onClick={() => setOpen(open === i ? null : i)}><img src={src} alt={tr.quickNote.image(i + 1)} /></button>
          <button type="button" className="task-image-x" disabled={busy} title={tr.quickNote.removeImage(i + 1)} aria-label={tr.quickNote.removeImage(i + 1)} onClick={() => { setOpen(null); remove(i); }}><IconX size={12} /></button>
        </span>
      ))}
    </div>
  );
}
