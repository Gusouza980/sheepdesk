// Escolher um atalho do sistema apertando as teclas.
import { useState } from "react";
import { tr } from "./i18n";

/** "Ctrl+Alt+N" a partir da tecla. `null`: ainda só tem Ctrl, Alt ou Shift. */
function combo(e: React.KeyboardEvent) {
  const key = /^Key[A-Z]$/.test(e.code) ? e.code.slice(3) : /^Digit\d$/.test(e.code) ? e.code.slice(5) : /^(F\d{1,2}|Space|Comma|Period|Slash|Semicolon|Insert|Home|End|PageUp|PageDown)$/.test(e.code) ? e.code : null;
  if (!key) return null;
  return [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super", key].filter(Boolean).join("+");
}

export default function Shortcut({ label, on, keys, save }: { label: string; on: boolean; keys: string; save: (on: boolean, keys: string) => void }) {
  const [listening, setListening] = useState(false);
  return (
    <>
      <label className="check"><input type="checkbox" checked={on} onChange={(e) => save(e.target.checked, keys)} />{label}</label>
      <button
        type="button"
        className="mono"
        disabled={!on}
        aria-label={tr.quickNote.change(label, keys)}
        onClick={() => setListening(true)}
        onBlur={() => setListening(false)}
        onKeyDown={(e) => {
          if (!listening || e.key === "Tab") return;
          e.preventDefault();
          e.stopPropagation();
          if (e.key === "Escape") return setListening(false);
          const next = combo(e);
          if (!next) return;
          setListening(false);
          save(true, next);
        }}
      >{listening ? tr.quickNote.press : keys}</button>
    </>
  );
}
