import { useCallback, useEffect, useRef, useState } from "react";
import { api, Project, SavedCommand } from "./api";
import { activeSession, closeSession, openTerminal, select, Session, sessionsOf, Shell } from "./terminals";

export const shellName = (p: Project) => (p.env === "Windows" ? "PowerShell" : "Terminal");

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
  const sessions = sessionsOf(project.id);
  const current = activeSession(project.id);
  const open = (shell: Shell, name: string) =>
    openTerminal({ projectId: project.id, title: `${name} ${sessions.length + 1}`, shell });

  return (
    <>
      <section className="term-panel">
        <div className="row term-tabs">
          {sessions.map((s) => (
            <span key={s.key} className={"term-tab" + (s === current ? " active" : "")}>
              <button onClick={() => select(s)}>
                {s.title}
                {s.exited ? " (encerrado)" : ""}
              </button>
              <button aria-label={`Fechar ${s.title}`} onClick={() => closeSession(s)}>
                ×
              </button>
            </span>
          ))}
          <button className="dashed" onClick={() => open("default", shellName(project))}>
            + {shellName(project)}
          </button>
          {project.env === "Windows" && (
            <button className="dashed" onClick={() => open("wsl", "WSL")}>
              + WSL
            </button>
          )}
        </div>
        {current ? <Screen session={current} /> : <div className="term-box muted">Nenhum terminal aberto.</div>}
      </section>
      <Commands project={project} />
    </>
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
      <h2>Comandos do ambiente</h2>
      <div className="muted small">“Iniciar ambiente” sobe os containers e abre um terminal para cada comando.</div>
      {commands.map((c) => (
        <div key={c.id} className="row">
          <div className="grow">
            <strong>{c.label}</strong>
            <div className="mono muted small wrap">
              {c.command} · {describe(c)}
            </div>
          </div>
          <button className="start" onClick={() => runCommand(project.id, c)}>
            Rodar
          </button>
          <button onClick={() => api.removeCommand(c.id).then(reload)}>Remover</button>
        </div>
      ))}
      <form className="row" onSubmit={add}>
        <input aria-label="Nome do comando" placeholder="Nome (opcional)" value={label} onChange={(e) => setLabel(e.target.value)} />
        <input
          aria-label="Comando"
          className="grow mono"
          placeholder="npm run dev"
          value={command}
          onChange={(e) => setCommand(e.target.value)}
        />
        <select aria-label="Onde rodar" value={where} onChange={(e) => setWhere(e.target.value)}>
          <option value="default">{shellName(project)}</option>
          {project.env === "Windows" && <option value="wsl">WSL</option>}
          {project.services.map((s) => (
            <option key={s.name} value={"container:" + s.name}>
              container {s.name}
            </option>
          ))}
        </select>
        <button className="primary">Salvar</button>
      </form>
      {error && <div className="error small">{error}</div>}
    </section>
  );
}
