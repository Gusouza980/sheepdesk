import { ReactNode, useState } from "react";
import { IconChevronRight, IconPin, IconSearch, IconSidebar, SheepLogo } from "./Icons";
import { tr } from "./i18n";

export type SideItem = {
  id: string;
  label: string;
  icon: ReactNode;
  active?: boolean;
  open: () => void;
  /** Só o que pede uma ação da pessoa. `warn`: aparece mesmo com a ferramenta recolhida. */
  badge?: { text: string | number; title?: string; warn?: boolean };
  /** Algo em andamento, sem pedir nada. */
  live?: string;
  /** Substitui o ponto enquanto algo termina. */
  busy?: string;
};

const RAIL = "sidebar.rail";
const PINNED = "sidebar.pinned";
const MORE = "sidebar.more";
const DEFAULT_PINNED = ["ai-hub", "terminals"];

/** O menu reduzido a ícones. Fica gravado neste computador. */
export function useRail() {
  const [rail, setRail] = useState(() => localStorage.getItem(RAIL) === "true");
  return [
    rail,
    (value: boolean) => {
      localStorage.setItem(RAIL, String(value));
      setRail(value);
    },
  ] as const;
}

export function SideBrand({ rail, setRail, children }: { rail: boolean; setRail: (v: boolean) => void; children?: ReactNode }) {
  const label = rail ? tr.app.expandMenu : tr.app.collapseMenu;
  return (
    <div className="brand">
      <SheepLogo size={32} />
      {!rail && (
        <div className="brand-text">
          <span className="brand-name">
            Sheep<span className="brand-accent">Desk</span>
          </span>
          <span className="brand-sub">DEV COCKPIT</span>
        </div>
      )}
      {!rail && children}
      <button className="ghost icon-btn" title={label} aria-label={label} aria-expanded={!rail} onClick={() => setRail(!rail)}>
        <IconSidebar size={15} />
      </button>
    </div>
  );
}

export function SideSearch({ rail, openPalette, openSearch }: { rail: boolean; openPalette: () => void; openSearch: () => void }) {
  return (
    <button
      className="nav side-run"
      onClick={(e) => (e.shiftKey ? openSearch() : openPalette())}
      title={tr.app.searchOrRunTitle}
      aria-label={rail ? tr.app.searchOrRun : undefined}
    >
      <IconSearch size={16} />
      {!rail && (
        <>
          <span className="grow ellipsis">{tr.app.searchOrRun}</span>
          <span className="kbd-hint">Ctrl+K</span>
        </>
      )}
    </button>
  );
}

export function SideLink({ item, rail }: { item: SideItem; rail: boolean }) {
  const { badge, live, busy } = item;
  const state = badge?.title ?? busy ?? live;
  return (
    <button
      className={"nav" + (item.active ? " active" : "")}
      aria-current={item.active ? "page" : undefined}
      aria-label={rail ? [item.label, state].filter(Boolean).join(": ") : undefined}
      title={rail ? [item.label, state].filter(Boolean).join(": ") : undefined}
      onClick={item.open}
    >
      {item.icon}
      {!rail && <span className="grow ellipsis">{item.label}</span>}
      {busy ? (
        <span className="spinner" title={busy} />
      ) : badge ? (
        <span className={"nav-badge" + (badge.warn ? " warn" : "")} title={badge.title}>
          {rail && typeof badge.text !== "number" ? "!" : badge.text}
        </span>
      ) : live ? (
        <span className="nav-live" title={live} />
      ) : null}
    </button>
  );
}

function readPinned(): string[] {
  const saved = localStorage.getItem(PINNED);
  return saved === null ? DEFAULT_PINNED : saved.split(",").filter(Boolean);
}

/** As ferramentas fixadas e, recolhidas, as outras. */
export function SideTools({ items, rail }: { items: SideItem[]; rail: boolean }) {
  const [pinned, setPinned] = useState(readPinned);
  const [more, setMore] = useState(() => localStorage.getItem(MORE) === "true");
  // A que está aberta ou precisa da pessoa não some por não estar fixada.
  const needed = (i: SideItem) => pinned.includes(i.id) || !!i.active || !!i.busy || !!i.badge?.warn;
  const hidden = items.filter((i) => !needed(i)).length;

  const togglePin = (id: string) => {
    const next = pinned.includes(id) ? pinned.filter((p) => p !== id) : [...pinned, id];
    localStorage.setItem(PINNED, next.join(","));
    setPinned(next);
  };
  const toggleMore = () => {
    localStorage.setItem(MORE, String(!more));
    setMore(!more);
  };
  const label = more ? tr.app.fewerTools : tr.app.moreTools(hidden);

  return (
    <div className="side-tools">
      {!rail && <div className="side-head">{tr.app.toolsMenu}</div>}
      {items
        .filter((i) => more || needed(i))
        .map((i) => {
          const on = pinned.includes(i.id);
          const pin = on ? tr.app.unpinTool(i.label) : tr.app.pinTool(i.label);
          return (
            <div className={"side-tool" + (i.badge?.warn ? " needs" : "")} key={i.id}>
              <SideLink item={i} rail={rail} />
              {!rail && (
                <button className={"ghost icon-btn side-pin" + (on ? " on" : "")} title={pin} aria-label={pin} aria-pressed={on} onClick={() => togglePin(i.id)}>
                  <IconPin size={13} />
                </button>
              )}
            </div>
          );
        })}
      {(more || hidden > 0) && (
        <button className="nav side-more" aria-expanded={more} title={rail ? label : undefined} aria-label={rail ? label : undefined} onClick={toggleMore}>
          <IconChevronRight size={14} className={more ? "turned" : undefined} />
          {!rail && <span className="grow">{label}</span>}
        </button>
      )}
    </div>
  );
}
