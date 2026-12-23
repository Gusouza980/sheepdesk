import { ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { IconSearch } from "./Icons";
import { tr } from "./i18n";

export type PaletteAction = {
  id: string;
  group: string;
  label: string;
  hint?: string;
  icon?: ReactNode;
  run: () => void;
};

export default function CommandPalette({ actions, close }: { actions: PaletteAction[]; close: () => void }) {
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  const filtered = useMemo(() => {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    if (!words.length) return actions.slice(0, 30);
    return actions.filter((a) => {
      const text = `${a.group} ${a.label} ${a.hint ?? ""}`.toLowerCase();
      return words.every((w) => text.includes(w));
    });
  }, [actions, query]);

  useEffect(() => {
    setCursor(0);
  }, [query]);

  function onKeyDown(e: React.KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      setCursor((c) => (filtered.length ? (c + 1) % filtered.length : 0));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setCursor((c) => (filtered.length ? (c - 1 + filtered.length) % filtered.length : 0));
    } else if (e.key === "Enter" && filtered[cursor]) {
      e.preventDefault();
      const item = filtered[cursor];
      close();
      item.run();
    }
  }

  return (
    <div className="palette-overlay" onClick={close}>
      <div className="palette" role="dialog" aria-label={tr.workspace.commandPalette} onClick={(e) => e.stopPropagation()} onKeyDown={onKeyDown}>
        <div className="palette-head">
          <IconSearch size={16} className="ok" />
          <input
            ref={inputRef}
            aria-label={tr.workspace.searchForCommandOrProject}
            placeholder={tr.workspace.goToProjectTabDockerAction}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <span className="kbd-hint">ESC</span>
        </div>
        <div className="palette-list">
          {filtered.map((item, idx) => (
            <button
              key={item.id}
              type="button"
              className={"palette-item" + (idx === cursor ? " active" : "")}
              onMouseEnter={() => setCursor(idx)}
              onClick={() => {
                close();
                item.run();
              }}
            >
              {item.icon}
              <span className="grow ellipsis">{item.label}</span>
              {item.hint && <span className="muted small mono ellipsis">{item.hint}</span>}
              <span className="tag">{item.group}</span>
            </button>
          ))}
          {!filtered.length && <div className="muted small" style={{ padding: "14px 12px" }}>{tr.workspace.noCommandsFound}</div>}
        </div>
      </div>
    </div>
  );
}
