import { ReactNode, useEffect, useRef, useState } from "react";
import { IconChevronRight, IconLayers, IconPin, IconPlus, IconRefresh, IconSearch, IconSidebar, IconTerminal, SheepLogo } from "./Icons";
import type { Project, Workspace } from "./api";
import { DEFAULT_WORKSPACE, workspaceLabel } from "./workspace";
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

export function SideBrand({ rail, setRail }: { rail: boolean; setRail: (v: boolean) => void }) {
  const label = rail ? tr.app.expandMenu : tr.app.collapseMenu;
  return (
    <div className="brand">
      <SheepLogo size={28} />
      {!rail && (
        <span className="brand-name">
          Sheep<span className="brand-accent">Desk</span>
        </span>
      )}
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

type ProjectMarks = {
  active: (p: Project) => boolean;
  /** Classe do ponto: no ar, parcial, parado ou sem Docker. */
  status: (p: Project) => string;
  updates: (p: Project) => boolean;
  terminals: (p: Project) => boolean;
  open: (id: number) => void;
};

/** Um projeto: o ponto diz se está no ar. No menu reduzido, as iniciais. */
function SideProject({ project: p, rail, marks }: { project: Project; rail: boolean; marks: ProjectMarks }) {
  const row = useRef<HTMLButtonElement>(null);
  const active = marks.active(p);
  // O projeto aberto fica à vista, também quando foi aberto por outro caminho.
  useEffect(() => {
    if (active) row.current?.scrollIntoView({ block: "nearest" });
  }, [active]);
  const title = [p.name, p.branch].filter(Boolean).join(" · ");
  const words = p.name.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  const initials = words.length > 1 ? [...words[0]][0] + [...words[words.length - 1]][0] : [...(words[0] ?? "?")].slice(0, 2).join("");
  return (
    <button ref={row} className={"nav side-project" + (active ? " active" : "")} aria-current={active ? "page" : undefined} aria-label={rail ? title : undefined} title={title} onClick={() => marks.open(p.id)}>
      {rail ? (
        <span className="side-avatar" aria-hidden="true">
          {initials}
          <span className={"dot " + marks.status(p)} />
        </span>
      ) : (
        <>
          <span className="side-dot">
            <span className={"dot " + marks.status(p)} />
          </span>
          <span className="grow ellipsis">{p.name}</span>
          {marks.updates(p) && (
            <span className="side-mark warn" title={tr.app.thereArePendingUpdates}>
              <IconRefresh size={12} />
            </span>
          )}
          {marks.terminals(p) && (
            <span className="side-mark" title={tr.app.openTerminals}>
              <IconTerminal size={12} />
            </span>
          )}
        </>
      )}
    </button>
  );
}

const GROUPS = "sidebar.closedGroups";
/** A partir daqui a lista ganha o campo de filtro. */
const FILTER_FROM = 9;

/** Os projetos, agrupados por espaço de trabalho quando há mais de um. */
export function SideProjects({ projects, workspaces, rail, add, manage, ...marks }: ProjectMarks & {
  projects: Project[];
  workspaces: Workspace[];
  rail: boolean;
  add: () => void;
  manage: () => void;
}) {
  const [query, setQuery] = useState("");
  const [closed, setClosed] = useState<string[]>(() => (localStorage.getItem(GROUPS) ?? "").split("\n").filter(Boolean));
  const toggle = (name: string) => {
    const next = closed.includes(name) ? closed.filter((n) => n !== name) : [...closed, name];
    localStorage.setItem(GROUPS, next.join("\n"));
    setClosed(next);
  };
  // No menu reduzido não há campo: um filtro esquecido esconderia projetos sem explicação.
  const text = rail ? "" : query.trim().toLowerCase();
  const shown = projects.filter((p) => !text || `${p.name} ${p.branch ?? ""}`.toLowerCase().includes(text));
  const space = (p: Project) => p.workspace || DEFAULT_WORKSPACE;
  const names = [...new Set([...workspaces.map((w) => w.name), ...shown.map(space)])];
  const groups = names.map((name) => ({ name, items: shown.filter((p) => space(p) === name) })).filter((g) => g.items.length > 0);
  const grouped = groups.length > 1;

  return (
    <div className="side-section side-projects">
      <div className="side-head">
        {!rail && <span className="grow">{tr.app.projects}</span>}
        {!rail && (
          <button className="ghost icon-btn" title={tr.app.manageWorkspaces} aria-label={tr.app.manageWorkspaces} onClick={manage}>
            <IconLayers size={14} />
          </button>
        )}
        <button className="ghost icon-btn" title={tr.app.addProject} aria-label={tr.app.addProject} onClick={add}>
          <IconPlus size={14} />
        </button>
      </div>
      {!rail && projects.length >= FILTER_FROM && (
        <div className="side-search">
          <IconSearch size={13} />
          <input aria-label={tr.app.filterProjects} placeholder={tr.app.filterProjects} value={query} onChange={(e) => setQuery(e.target.value)} />
        </div>
      )}
      {!rail && projects.length === 0 && <p className="side-empty">{tr.app.noProjectsYet}</p>}
      {!rail && projects.length > 0 && shown.length === 0 && <p className="side-empty">{tr.app.noProjectMatches}</p>}
      {groups.map((g) => {
        const open = rail || !!text || !closed.includes(g.name);
        const color = workspaces.find((w) => w.name === g.name)?.color;
        const up = g.items.filter((p) => ["on", "partial"].includes(marks.status(p))).length;
        return (
          <div className="side-group" key={g.name}>
            {grouped && !rail && (
              <button className="nav side-group-head" aria-expanded={open} onClick={() => toggle(g.name)}>
                <IconChevronRight size={12} className={open ? "turned" : undefined} />
                <span className="ws-dot" style={{ background: color }} />
                <span className="grow ellipsis">{workspaceLabel(g.name)}</span>
                <span className="side-count" title={up > 0 ? tr.app.groupRunning(up, g.items.length) : undefined}>
                  {up > 0 && !open ? `${up}/${g.items.length}` : g.items.length}
                </span>
              </button>
            )}
            {g.items
              .filter((p) => open || marks.active(p))
              .map((p) => (
                <SideProject key={p.id} project={p} rail={rail} marks={marks} />
              ))}
          </div>
        );
      })}
    </div>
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
    <div className="side-section side-tools">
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
