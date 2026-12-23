import { useCallback, useEffect, useRef, useState } from "react";
import { api, Project, ProjectScript, SavedCommand } from "./api";
import { IconCode, IconColumns, IconPlay, IconPlus, IconRefresh, IconTerminal, IconTrash, IconX } from "./Icons";
import { activeSession, closeSession, GENERAL, openTerminal, select, Session, sessionsOf, Shell } from "./terminals";
import { tr } from "./i18n";

export const shellName = (p: { env: string }) => (p.env === "Windows" ? "PowerShell" : "Terminal");

/** Abre os comandos salvos que ainda não estão rodando. Devolve quantos o projeto tem. */
export async function runSavedCommands(projectId: number) {
  const commands = await api.listCommands(projectId);
  const running = new Set(sessionsOf(projectId).filter((s) => !s.exited).map((s) => s.title));
  commands.filter((c) => !running.has(c.label)).forEach((c) => runCommand(projectId, c));
  return commands.length;
}

function runCommand(projectId: number, c: SavedCommand) {
  openTerminal({ projectId, title: c.label, shell: c.shell as Shell, service: c.service, command: c.command });
}

export function Screen({ session }: { session: Session }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const node = box.current!;
    node.replaceChildren(session.el);
    if (!session.term.element) session.term.open(session.el);
    const observer = new ResizeObserver(() => session.fit.fit());
    observer.observe(node);
    session.fit.fit();
    session.term.focus();
    return () => observer.disconnect();
  }, [session]);
  return <div ref={box} className="term-box" />;
}

export default function TerminalsTab({ project }: { project: Project }) {
  return (
    <>
      <TerminalPanel project={project} />
      <DetectedScripts project={project} />
      <Commands project={project} />
    </>
  );
}

/** Terminais do sistema, fora de qualquer projeto. */
export function GeneralTerminals() {
  return <TerminalPanel project={{ id: GENERAL, env: navigator.userAgent.includes("Windows") ? "Windows" : "Linux" }} />;
}

function TerminalPanel({ project }: { project: { id: number; env: string } }) {
  const sessions = sessionsOf(project.id);
  const current = activeSession(project.id);
  const [split, setSplit] = useState(false);
  const [rightKey, setRightKey] = useState<number | null>(null);

  const open = (shell: Shell, name: string, targetSide?: "right") => {
    openTerminal({ projectId: project.id, title: `${name} ${sessions.length + 1}`, shell });
    if (targetSide === "right" && current) {
      const latest = sessionsOf(project.id).pop();
      if (latest) {
        setRightKey(latest.key);
        select(current);
      }
    }
  };

  const rightCandidates = sessions.filter((s) => s.key !== current?.key);
  const rightSession = rightCandidates.find((s) => s.key === rightKey) ?? rightCandidates[0] ?? null;

  return (
      <section className="term-panel">
        <div className="row term-tabs">
          {sessions.map((s) => (
            <span key={s.key} className={"term-tab" + (s === current ? " active" : "")}>
              <button onClick={() => select(s)}>
                <span className={"dot " + (s.exited ? "off" : "on")} />
                {s.title}
                {s.exited ? tr.terminals.ended : ""}
              </button>
              <button aria-label={tr.terminals.close(s.title)} onClick={() => closeSession(s)}>
                <IconX size={13} />
              </button>
            </span>
          ))}
          <button className="dashed" onClick={() => open("default", shellName(project))}>
            <IconPlus size={14} />
            {shellName(project)}
          </button>
          {project.env === "Windows" && (
            <button className="dashed" onClick={() => open("wsl", "WSL")}>
              <IconPlus size={14} />
              WSL
            </button>
          )}
          <span className="grow" />
          <button
            className={split ? "toggled" : "ghost"}
            title={tr.terminals.showTwoTerminalsSideBySide}
            onClick={() => setSplit((v) => !v)}
          >
            <IconColumns size={14} />
            {split ? tr.terminals.singleView : tr.terminals.splitView}
          </button>
        </div>
        {!current ? (
          <div className="term-box empty" style={{ border: 0, borderRadius: 0 }}>
            <IconTerminal size={28} className="muted" />
            <div className="muted">
              {project.id === GENERAL ? tr.terminals.noOpenTerminalsNewOnesStart : tr.terminals.noOpenTerminalsInThisProject}
            </div>
            <button className="start" onClick={() => open("default", shellName(project))}>
              <IconPlus size={14} />
              {tr.terminals.open(shellName(project))}
            </button>
          </div>
        ) : !split ? (
          <Screen session={current} />
        ) : (
          <div className="term-split">
            <div className="term-pane">
              <div className="term-pane-head">
                <span className={"dot " + (current.exited ? "off" : "on")} />
                <strong className="grow ellipsis">{current.title}</strong>
                <span className="muted small">{tr.common.left}</span>
              </div>
              <Screen session={current} />
            </div>
            <div className="term-pane">
              <div className="term-pane-head">
                {rightCandidates.length > 0 ? (
                  <>
                    <span className={"dot " + (rightSession?.exited ? "off" : "on")} />
                    <select
                      aria-label={tr.terminals.rightTerminal}
                      className="grow"
                      value={rightSession?.key ?? ""}
                      onChange={(e) => setRightKey(Number(e.target.value))}
                    >
                      {rightCandidates.map((s) => (
                        <option key={s.key} value={s.key}>
                          {s.title}
                        </option>
                      ))}
                    </select>
                  </>
                ) : (
                  <strong className="grow muted">{tr.terminals.rightPanel}</strong>
                )}
                <span className="muted small">{tr.common.right}</span>
              </div>
              {rightSession ? (
                <Screen session={rightSession} />
              ) : (
                <div className="term-box empty" style={{ border: 0, borderRadius: 0 }}>
                  <IconColumns size={26} className="muted" />
                  <div className="muted small">{tr.terminals.openAnotherTerminalToUseSide}</div>
                  <button className="start" onClick={() => open("default", shellName(project), "right")}>
                    <IconPlus size={14} />
                    {tr.terminals.openHere(shellName(project))}
                  </button>
                </div>
              )}
            </div>
          </div>
        )}
      </section>
  );
}

function DetectedScripts({ project }: { project: Project }) {
  const [scripts, setScripts] = useState<ProjectScript[]>([]);
  const [source, setSource] = useState("all");
  const [loading, setLoading] = useState(true);

  const load = useCallback(() => {
    setLoading(true);
    api.listProjectScripts(project.id).then(
      (list) => {
        setScripts(list);
        setLoading(false);
      },
      () => {
        setScripts([]);
        setLoading(false);
      },
    );
  }, [project.id]);

  useEffect(load, [load]);

  if (!loading && !scripts.length) return null;

  const sources = [...new Set(scripts.map((s) => s.source))];
  const shown = source === "all" ? scripts : scripts.filter((s) => s.source === source);

  const run = (s: ProjectScript) => {
    const useContainer = !!s.service && project.services.some((svc) => svc.name === s.service && svc.state === "running");
    openTerminal({
      projectId: project.id,
      title: `${s.source}: ${s.name}`,
      shell: useContainer ? "container" : "default",
      service: useContainer ? s.service : null,
      command: useContainer ? s.command : s.command.replace(/^gosu sail /, ""),
    });
  };

  return (
    <section className="commands">
      <div className="row">
        <div className="section-title">
          <IconCode size={16} />
          <h2>{tr.terminals.detectedScripts}</h2>
          <span className="section-count">{scripts.length}</span>
        </div>
        {sources.length > 1 && (
          <div className="row">
            <button type="button" className={"pick" + (source === "all" ? " active" : "")} onClick={() => setSource("all")}>
              {tr.common.all3}
            </button>
            {sources.map((src) => (
              <button key={src} type="button" className={"pick" + (source === src ? " active" : "")} onClick={() => setSource(src)}>
                {src}
              </button>
            ))}
          </div>
        )}
        <button type="button" className="ghost" title={tr.terminals.rescanScripts} onClick={load}>
          <IconRefresh size={14} />
        </button>
      </div>
      {loading && !scripts.length ? (
        <div className="muted small">{tr.terminals.lookingForScriptsInPackageJson}</div>
      ) : (
        <div className="scripts-grid">
          {shown.map((s) => (
            <div key={`${s.source}:${s.name}`} className="script-item">
              <div className="grow" style={{ minWidth: 0 }}>
                <div className="row">
                  <strong className="ellipsis">{s.name}</strong>
                  <span className="tag">{s.source}</span>
                </div>
                <div className="mono muted small ellipsis" title={s.command}>
                  {s.command}
                </div>
              </div>
              <button type="button" className="start" title={tr.terminals.run(s.command)} onClick={() => run(s)}>
                <IconPlay size={13} />
              </button>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}

function Commands({ project }: { project: Project }) {
  const [commands, setCommands] = useState<SavedCommand[]>([]);
  const [label, setLabel] = useState("");
  const [command, setCommand] = useState("");
  const [where, setWhere] = useState("default");
  const [error, setError] = useState("");

  const reload = useCallback(() => {
    api.listCommands(project.id).then(setCommands, (e) => setError(String(e)));
  }, [project.id]);
  useEffect(reload, [reload]);

  async function add(e: React.FormEvent) {
    e.preventDefault();
    const [shell, service] = where.startsWith("container:") ? ["container", where.slice(10)] : [where, null];
    try {
      await api.addCommand(project.id, label, command, shell, service);
      setLabel("");
      setCommand("");
      setError("");
      reload();
    } catch (err) {
      setError(String(err));
    }
  }

  const describe = (c: SavedCommand) =>
    c.service ? `container ${c.service}` : c.shell === "wsl" ? "WSL" : shellName(project);

  return (
    <section className="commands">
      <div className="row">
        <div className="grow">
          <h2>{tr.terminals.environmentCommands}</h2>
          <div className="muted small">{tr.terminals.startEnvironmentStartsContainersAndOpens}</div>
        </div>
        {commands.length > 0 && <span className="section-count">{commands.length}</span>}
      </div>
      {commands.map((c) => (
        <div key={c.id} className="command-row">
          <div className="grow">
            <strong>{c.label}</strong>
            <div className="mono muted small wrap">
              {c.command} · <span className="ok">{describe(c)}</span>
            </div>
          </div>
          <button className="start" onClick={() => runCommand(project.id, c)}>
            <IconPlay size={13} />
            {tr.common.run}
          </button>
          <button className="ghost" aria-label={tr.terminals.remove(c.label)} onClick={() => api.removeCommand(c.id).then(reload)}>
            <IconTrash size={14} />
          </button>
        </div>
      ))}
      <form className="row" onSubmit={add}>
        <input aria-label={tr.terminals.commandName} placeholder={tr.terminals.nameOptional} value={label} onChange={(e) => setLabel(e.target.value)} />
        <input
          aria-label={tr.common.command}
          className="grow mono"
          placeholder="npm run dev"
          value={command}
          onChange={(e) => setCommand(e.target.value)}
        />
        <select aria-label={tr.terminals.whereToRun} value={where} onChange={(e) => setWhere(e.target.value)}>
          <option value="default">{shellName(project)}</option>
          {project.env === "Windows" && <option value="wsl">WSL</option>}
          {project.services.map((s) => (
            <option key={s.name} value={"container:" + s.name}>
              container {s.name}
            </option>
          ))}
        </select>
        <button className="primary">
          <IconPlus size={14} />
          {tr.common.save}
        </button>
      </form>
      {error && <div className="error small">{error}</div>}
    </section>
  );
}
