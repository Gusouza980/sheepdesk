import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { api, Conflict, PortRow, Profile, Project, Snapshot, Update } from "./api";
import TerminalsTab, { runSavedCommands, shellName } from "./TerminalsTab";
import AppVersion from "./AppVersion";
import EditorButton from "./EditorButton";
import GitTab from "./GitTab";
import Profiles, { plan } from "./Profiles";
import Updates, { useUpdates } from "./Updates";
import AiSettings from "./AiSettings";
import PullRequests from "./PullRequests";
import EnvTab, { EnvNotice, hasEnvDraft, useEnv } from "./Env";
import Repos, { useCloneJob } from "./Repos";
import Logs from "./Logs";
import Explain, { ExplainRequest } from "./Explain";
import DatabaseTab, { useDbServices } from "./Database";
import Board, { clock, elapsed, useTasks } from "./Board";
import { closeProjectSessions, getVersion, openTerminal, sessionsOf, subscribe } from "./terminals";

const running = (p: Project) => p.services.filter((s) => s.state === "running").length;
const level = (p: Project) => (running(p) === 0 ? "off" : running(p) === p.services.length ? "on" : "partial");

type Pending = { id: number; service: string | null; environment: boolean; conflicts: Conflict[] };
type Tab = "containers" | "logs" | "db" | "env" | "terminals" | "git" | "prs" | "tasks";

export default function App() {
  const [data, setData] = useState<Snapshot | null>(null);
  const [selected, setSelected] = useState<number | null>(null);
  const [busy, setBusy] = useState<Set<number>>(new Set());
  /** `project`: de quem é o erro; sem ele não dá para pedir explicação. */
  const [failure, setFailure] = useState<{ text: string; project: number | null }>({ text: "", project: null });
  const error = failure.text;
  const setError = useCallback((text: string) => setFailure({ text, project: null }), []);
  const [pending, setPending] = useState<Pending | null>(null);
  const [adding, setAdding] = useState(false);
  const [tab, setTab] = useState<Tab>("containers");
  /** Telas que não pertencem a um projeto. */
  const [screen, setScreen] = useState<"tasks" | "settings" | "repos" | null>(null);
  const allTasks = screen === "tasks";
  const settings = screen === "settings";
  const repos = screen === "repos";
  const cloneJob = useCloneJob();
  const [explaining, setExplaining] = useState<ExplainRequest | null>(null);
  const store = useTasks(setError);
  const { updates, reload: reloadUpdates } = useUpdates();
  const [activating, setActivating] = useState(false);
  const loading = useRef(false);
  // Redesenha quando um terminal abre, fecha ou encerra.
  useSyncExternalStore(subscribe, getVersion);

  const reload = useCallback(async (refresh = false) => {
    // Evita empilhar consultas quando o Docker está lento.
    if (loading.current && !refresh) return;
    loading.current = true;
    try {
      setData(await api.snapshot(refresh));
    } catch (e) {
      setError(String(e));
    } finally {
      loading.current = false;
    }
  }, []);

  useEffect(() => {
    reload(true);
    const timer = setInterval(() => {
      if (!document.hidden) reload();
    }, 4000);
    return () => clearInterval(timer);
  }, [reload]);

  /** Executa uma ação marcando o projeto como ocupado e atualizando no final. */
  async function act(id: number, work: () => Promise<void>) {
    setBusy((b) => new Set(b).add(id));
    setError("");
    try {
      await work();
    } catch (e) {
      setFailure({ text: String(e), project: id });
    }
    await reload(true);
    setBusy((b) => {
      const next = new Set(b);
      next.delete(id);
      return next;
    });
  }

  /** `environment`: depois de subir, abre também os comandos salvos do projeto. */
  async function start(id: number, service: string | null, environment = false) {
    const conflicts = await api.up(id, service);
    setPending(conflicts.length ? { id, service, environment, conflicts } : null);
    if (!conflicts.length && environment) {
      await runSavedCommands(id);
      setTab("terminals");
    }
  }

  const up = (id: number, service: string | null) => act(id, () => start(id, service));
  const down = (id: number) => act(id, () => api.down(id));
  const toggle = (p: Project) => (level(p) === "off" ? up(p.id, null) : down(p.id));

  /** Derruba o que está fora do perfil e sobe o ambiente dos projetos dele. */
  async function activate(profile: Profile) {
    if (!data) return;
    const { stop, start } = plan(profile, data.projects);
    const ids = [...stop, ...start].map((p) => p.id);
    setActivating(true);
    setBusy((b) => new Set([...b, ...ids]));
    setError("");
    setPending(null);
    const problems: string[] = [];
    let blocked: Pending | null = null;
    // Primeiro libera portas e memória.
    for (const p of stop) {
      try {
        closeProjectSessions(p.id);
        if (running(p)) await api.down(p.id);
      } catch (e) {
        problems.push(`${p.name}: ${e}`);
      }
    }
    for (const p of start) {
      try {
        const conflicts = await api.up(p.id, null);
        if (conflicts.length) {
          blocked ??= { id: p.id, service: null, environment: true, conflicts };
          problems.push(`${p.name}: porta ${conflicts[0].port} em uso por ${conflicts[0].used_by}`);
        } else {
          await runSavedCommands(p.id);
        }
      } catch (e) {
        problems.push(`${p.name}: ${e}`);
      }
    }
    setPending(blocked);
    setError(problems.join("\n"));
    await reload(true);
    setBusy((b) => new Set([...b].filter((id) => !ids.includes(id))));
    setActivating(false);
  }

  async function runUpdate(id: number, update: Update, command: string) {
    openTerminal({
      projectId: id,
      title: update.command,
      shell: update.service ? "container" : "default",
      service: update.service,
      command,
    });
    setTab("terminals");
    await dismissUpdate(id, update);
  }

  async function dismissUpdate(id: number, update: Update) {
    try {
      await api.acceptUpdate(id, update.key);
    } catch (e) {
      setError(String(e));
    }
    await reloadUpdates();
  }

  const project = screen ? undefined : data?.projects.find((p) => p.id === selected);
  const openProject = (id: number | null) => {
    setScreen(null);
    setSelected(id);
  };
  const total = data?.projects.filter((p) => level(p) !== "off").length ?? 0;
  const conflict = pending?.conflicts[0];

  /** `service`: inclui os logs dele; `logs`: texto já em mãos (a aba Logs). */
  function explain(target: Project, what: { service?: string; error?: string; logs?: string }) {
    setExplaining({
      projectId: target.id,
      title: what.service ? `Explicar o serviço ${what.service}` : "Explicar o erro",
      collect: async () => {
        const logs = what.logs ?? (await invoke<string>("logs_tail", { id: target.id, service: what.service ?? null }).catch(() => ""));
        const services = target.services.map((s) => `${s.name} (${s.image}): ${s.state}`).join("\n");
        return [
          `Ambiente: ${target.env}`,
          services && `Serviços:\n${services}`,
          what.service && `Serviço com problema: ${what.service}`,
          (what.error || target.error) && `Erro mostrado:\n${what.error || target.error}`,
          logs.trim() && `Logs:\n${logs.trim()}`,
        ]
          .filter(Boolean)
          .join("\n\n");
      },
    });
  }

  return (
    <div className="layout">
      <nav>
        <div className="brand">SheepDesk</div>
        <button className={"nav" + (!project && !screen ? " active" : "")} onClick={() => openProject(null)}>
          Visão geral
        </button>
        <button className={"nav" + (allTasks ? " active" : "")} onClick={() => setScreen("tasks")}>
          Todas as tarefas
        </button>
        <button className={"nav" + (settings ? " active" : "")} onClick={() => setScreen("settings")}>
          IA e integrações
        </button>
        <button className={"nav" + (repos ? " active" : "")} onClick={() => setScreen("repos")}>
          <span className="grow">Repositórios do GitHub</span>
          {cloneJob?.running && <span className="muted small">clonando...</span>}
        </button>
        <div className="label">Projetos</div>
        {data?.projects.map((p) => (
          <button key={p.id} className={"nav" + (p.id === project?.id ? " active" : "")} onClick={() => openProject(p.id)}>
            <span className={"dot " + level(p)} />
            <span className="grow">{p.name}</span>
            {updates[p.id] && (
              <span className="update-mark" title="Há atualizações pendentes">
                ↻
              </span>
            )}
            {sessionsOf(p.id).some((s) => !s.exited) && (
              <span className="muted small mono" title="Terminais abertos">
                &gt;_
              </span>
            )}
            <span className="muted small">{p.env}</span>
          </button>
        ))}
        <button className="dashed" onClick={() => setAdding(true)}>
          + Adicionar projeto
        </button>
        <AppVersion />
      </nav>

      <main>
        <header>
          <div>
            <h1>{project ? project.name : allTasks ? "Todas as tarefas" : settings ? "IA e integrações" : repos ? "Repositórios do GitHub" : "Visão geral"}</h1>
            <div className="mono muted small">
              {project
                ? `${project.path} · ${project.env}${project.branch ? ` · ${project.branch}` : ""}`
                : settings
                  ? "Modelos, logins, chaves, GitHub e skills"
                  : repos
                  ? "Pesquise, clone e adicione ao SheepDesk"
                  : allTasks
                  ? "Quadro de todos os projetos"
                  : data
                  ? `${total} de ${data.projects.length} projetos no ar · ${data.ports.length} portas em uso`
                  : "Consultando o Docker..."}
            </div>
          </div>
          <div className="row">
            {store.running && (
              <button className="pause" title="Parar o cronômetro" onClick={() => store.change(api.stopTimer)}>
                Parar · <span className="mono">{clock(elapsed(store.running))}</span> {store.running.title}
              </button>
            )}
            <button onClick={() => reload(true)}>Atualizar</button>
            {project && <EditorButton projectId={project.id} onError={setError} />}
            {project && (
              <button
                className={level(project) === "off" ? "start" : "stop"}
                disabled={busy.has(project.id)}
                onClick={() => toggle(project)}
              >
                {busy.has(project.id) ? "Aguarde..." : level(project) === "off" ? "Subir" : "Derrubar"}
              </button>
            )}
            {project && (
              <button
                className="primary"
                disabled={busy.has(project.id)}
                onClick={() => act(project.id, () => start(project.id, null, true))}
              >
                Iniciar ambiente
              </button>
            )}
          </div>
        </header>

        {error && (
          <div role="alert" className="banner danger">
            <pre className="grow">{error}</pre>
            {project && failure.project === project.id && <button onClick={() => explain(project, { error })}>Explicar com IA</button>}
            <button onClick={() => setError("")}>Fechar</button>
          </div>
        )}

        {pending && conflict && (
          <div role="alert" className="banner warning">
            <div className="grow">
              A porta {conflict.port} já está em uso por <b>{conflict.used_by}</b>. O serviço <b>{conflict.service}</b> não
              pode subir nela.
            </div>
            <button
              className="primary"
              onClick={() =>
                act(pending.id, async () => {
                  await api.changePort(pending.id, conflict.service, conflict.port, conflict.suggested);
                  await start(pending.id, pending.service, pending.environment);
                })
              }
            >
              Usar a porta {conflict.suggested}
            </button>
            {conflict.container_id && (
              <button
                onClick={() =>
                  act(pending.id, async () => {
                    await api.stopContainer(pending.id, conflict.container_id!);
                    await start(pending.id, pending.service, pending.environment);
                  })
                }
              >
                Parar {conflict.used_by}
              </button>
            )}
            <button onClick={() => setPending(null)}>Cancelar</button>
          </div>
        )}

        {data && allTasks && <Board projects={data.projects} store={store} onGit={() => reload(true)} />}

        {settings && <AiSettings />}

        {data && repos && (
          <Repos
            projects={data.projects}
            openSettings={() => setScreen("settings")}
            openProject={(id) => {
              setTab("containers");
              openProject(id);
            }}
            changed={() => reload(true)}
          />
        )}

        {data && !screen && data.projects.length === 0 && (
          <div className="empty">
            <p>Nenhum projeto cadastrado.</p>
            <button className="primary" onClick={() => setAdding(true)}>
              Adicionar o primeiro projeto
            </button>
          </div>
        )}

        {data && !screen && !project && data.projects.length > 0 && (
          <>
            <Profiles projects={data.projects} busy={activating} activate={activate} onError={setError} />
            <h2>Projetos</h2>
            <Overview data={data} busy={busy} toggle={toggle} openProject={openProject} />
          </>
        )}

        {project && (
          <Updates
            project={project}
            items={updates[project.id] ?? []}
            run={(update, command) => runUpdate(project.id, update, command)}
            dismiss={(update) => dismissUpdate(project.id, update)}
          />
        )}

        {project && (
          <ProjectPage
            key={project.id}
            project={project}
            busy={busy.has(project.id)}
            tab={tab}
            setTab={setTab}
            openSettings={() => setScreen("settings")}
            projects={data!.projects}
            store={store}
            reload={() => reload(true)}
            up={(service) => up(project.id, service)}
            stop={(service) => act(project.id, () => api.stopService(project.id, service))}
            resetPorts={() => act(project.id, () => api.resetPorts(project.id))}
            applyEnv={() => up(project.id, null)}
            explain={(what) => explain(project, what)}
            remove={() =>
              act(project.id, async () => {
                closeProjectSessions(project.id);
                await api.removeProject(project.id);
                await store.reload();
                setSelected(null);
              })
            }
          />
        )}
      </main>

      {explaining && (
        <Explain request={explaining} openSettings={() => setScreen("settings")} close={() => setExplaining(null)} />
      )}

      {adding && (
        <AddProject
          close={() => setAdding(false)}
          added={async (id) => {
            setAdding(false);
            await reload(true);
            openProject(id);
          }}
        />
      )}
    </div>
  );
}

function Overview(props: {
  data: Snapshot;
  busy: Set<number>;
  toggle: (p: Project) => void;
  openProject: (id: number) => void;
}) {
  return (
    <>
      <div className="cards">
        {props.data.projects.map((p) => (
          <section key={p.id} className="card">
            <div className="row">
              <span className={"dot " + level(p)} />
              <strong className="grow">{p.name}</strong>
              <span className="tag">{p.env}</span>
            </div>
            <div className="mono muted small wrap">{p.path}</div>
            <div className="row">
              <span className="mono small grow wrap">{p.branch ?? "sem Git"}</span>
              <span className="muted">
                {running(p)}/{p.services.length} containers
              </span>
            </div>
            <div className="row chips">
              {p.services
                .filter((s) => s.state === "running")
                .flatMap((s) => s.ports)
                .map((port, i) => (
                  <span key={i} className="chip mono">
                    :{port}
                  </span>
                ))}
            </div>
            {p.error && <div className="error small wrap">{p.error.split("\n")[0]}</div>}
            <div className="row">
              <button
                className={level(p) === "off" ? "start" : "stop"}
                disabled={props.busy.has(p.id)}
                onClick={() => props.toggle(p)}
              >
                {props.busy.has(p.id) ? "Aguarde..." : level(p) === "off" ? "Subir" : "Derrubar"}
              </button>
              <button onClick={() => props.openProject(p.id)}>Abrir</button>
            </div>
          </section>
        ))}
      </div>
      <Ports rows={props.data.ports} />
    </>
  );
}

function Ports({ rows }: { rows: PortRow[] }) {
  if (!rows.length) return null;
  return (
    <>
      <h2>Portas em uso</h2>
      <table>
        <thead>
          <tr>
            <th scope="col">Porta</th>
            <th scope="col">Projeto</th>
            <th scope="col">Serviço</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r, i) => (
            <tr key={i}>
              <th scope="row" className="mono">
                {r.port}
              </th>
              <td>{r.project}</td>
              <td className="mono">{r.service}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}

function ProjectPage(props: {
  project: Project;
  busy: boolean;
  tab: Tab;
  setTab: (tab: Tab) => void;
  openSettings: () => void;
  projects: Project[];
  store: ReturnType<typeof useTasks>;
  reload: () => void;
  up: (service: string) => void;
  stop: (service: string) => void;
  resetPorts: () => void;
  /** Recria o que mudou depois de editar o .env. */
  applyEnv: () => void;
  explain: (what: { service?: string; error?: string; logs?: string }) => void;
  remove: () => void;
}) {
  const p = props.project;
  const [logService, setLogService] = useState("");
  const [confirming, setConfirming] = useState(false);
  const envStore = useEnv(p.id, p.error);
  const databases = useDbServices(p.id, p.error);
  const [envFile, setEnvFile] = useState<string | null>(null);

  return (
    <>
      <EnvNotice
        projectId={p.id}
        store={envStore}
        changed={props.reload}
        edit={(file) => {
          setEnvFile(file);
          props.setTab("env");
        }}
      />
      {p.error && (
        <div className="banner danger">
          <pre className="grow">{p.error}</pre>
          <button onClick={() => props.explain({})}>Explicar com IA</button>
        </div>
      )}
      <div className="tabs">
        <button className={props.tab === "containers" ? "active" : ""} onClick={() => props.setTab("containers")}>
          Containers
        </button>
        <button className={props.tab === "logs" ? "active" : ""} onClick={() => props.setTab("logs")}>
          Logs
        </button>
        {databases.length > 0 && (
          <button className={props.tab === "db" ? "active" : ""} onClick={() => props.setTab("db")}>
            Banco
          </button>
        )}
        <button className={props.tab === "env" ? "active" : ""} onClick={() => props.setTab("env")}>
          .env{hasEnvDraft(p.id) ? " •" : ""}
        </button>
        <button className={props.tab === "terminals" ? "active" : ""} onClick={() => props.setTab("terminals")}>
          Terminais ({sessionsOf(p.id).length})
        </button>
        <button className={props.tab === "git" ? "active" : ""} onClick={() => props.setTab("git")}>
          Git
        </button>
        <button className={props.tab === "prs" ? "active" : ""} onClick={() => props.setTab("prs")}>
          Pull Requests
        </button>
        <button className={props.tab === "tasks" ? "active" : ""} onClick={() => props.setTab("tasks")}>
          Tarefas ({props.store.tasks.filter((t) => t.project_id === p.id && t.status < 3).length})
        </button>
      </div>

      {props.tab === "logs" && (
        <Logs
          projectId={p.id}
          services={p.services.map((s) => s.name)}
          service={logService}
          select={setLogService}
          running={running(p)}
          explain={(logs) => props.explain({ service: logService || undefined, logs })}
        />
      )}

      {props.tab === "db" && databases.length > 0 && (
        <DatabaseTab
          projectId={p.id}
          databases={databases}
          services={p.services}
          start={props.up}
          console={(service, command) => {
            openTerminal({ projectId: p.id, title: `banco (${service})`, shell: "container", service, command });
            props.setTab("terminals");
          }}
        />
      )}

      {props.tab === "env" && (
        <EnvTab
          projectId={p.id}
          store={envStore}
          initial={envFile}
          running={running(p) > 0}
          changed={props.reload}
          apply={props.applyEnv}
        />
      )}

      {props.tab === "terminals" && <TerminalsTab project={p} />}

      {props.tab === "tasks" && <Board projects={props.projects} project={p} store={props.store} onGit={props.reload} />}

      {props.tab === "prs" && <PullRequests project={p} openSettings={props.openSettings} tasksChanged={props.store.reload} />}

      {props.tab === "git" && (
        <GitTab
          project={p}
          openTerminal={() => {
            openTerminal({ projectId: p.id, title: shellName(p), shell: "default" });
            props.setTab("terminals");
          }}
        />
      )}

      {props.tab === "containers" && <div className="list">
        {p.services.map((s) => {
          const on = s.state === "running";
          return (
            <div key={s.name} className="service">
              <span className={"dot " + (on ? "on" : s.state === "restarting" ? "partial" : "off")} />
              <div className="grow">
                <strong>{s.name}</strong>
                <div className="mono muted small">{s.image}</div>
              </div>
              <span className="muted state">{on ? "Rodando" : s.state === "restarting" ? "Reiniciando" : "Parado"}</span>
              {(s.state === "exited" || s.state === "restarting" || s.state === "dead") && (
                <button title="Analisar por que este serviço caiu" onClick={() => props.explain({ service: s.name })}>
                  Explicar com IA
                </button>
              )}
              <span className="mono ports">
                {s.ports.length ? s.ports.map((x) => `localhost:${x}`).join(" ") : "interna"}
              </span>
              <button
                disabled={!on}
                title={on ? "Abrir terminal dentro do container" : "Inicie o serviço para abrir um terminal"}
                onClick={() => {
                  openTerminal({ projectId: p.id, title: s.name, shell: "container", service: s.name });
                  props.setTab("terminals");
                }}
              >
                Terminal
              </button>
              <button
                onClick={() => {
                  setLogService(s.name);
                  props.setTab("logs");
                }}
              >
                Logs
              </button>
              <button
                className={on ? "stop" : "start"}
                disabled={props.busy}
                onClick={() => (on ? props.stop(s.name) : props.up(s.name))}
              >
                {on ? "Parar" : "Iniciar"}
              </button>
            </div>
          );
        })}
      </div>}

      <div className="row">
        {p.has_overrides && <button onClick={props.resetPorts}>Restaurar portas originais</button>}
        {confirming ? (
          <>
            <span className="muted">Remover do SheepDesk? A pasta e os containers não são alterados, mas as tarefas e o tempo registrado do projeto serão apagados.</span>
            <button className="stop" onClick={props.remove}>
              Remover
            </button>
            <button onClick={() => setConfirming(false)}>Cancelar</button>
          </>
        ) : (
          <button onClick={() => setConfirming(true)}>Remover projeto</button>
        )}
      </div>
    </>
  );
}

function AddProject({ close, added }: { close: () => void; added: (id: number) => void }) {
  const [name, setName] = useState("");
  const [path, setPath] = useState("");
  /** `project`: de quem é o erro; sem ele não dá para pedir explicação. */
  const [failure, setFailure] = useState<{ text: string; project: number | null }>({ text: "", project: null });
  const error = failure.text;
  const setError = useCallback((text: string) => setFailure({ text, project: null }), []);
  const [saving, setSaving] = useState(false);

  async function pick() {
    const dir = await open({ directory: true });
    if (!dir) return;
    setPath(dir);
    setName((n) => n || dir.split(/[\\/]/).filter(Boolean).pop() || "");
  }

  async function save(e: React.FormEvent) {
    e.preventDefault();
    setSaving(true);
    try {
      added(await api.addProject(name, path));
    } catch (err) {
      setError(String(err));
      setSaving(false);
    }
  }

  return (
    <div className="overlay">
      <form className="modal" onSubmit={save} onKeyDown={(e) => e.key === "Escape" && close()}>
        <h2>Adicionar projeto</h2>
        <label>
          Pasta (com o arquivo compose)
          <div className="row">
            <input
              className="grow mono"
              value={path}
              onChange={(e) => setPath(e.target.value)}
              placeholder={navigator.userAgent.includes("Windows") ? "C:\\projetos\\app ou ~/projetos/app" : "~/projetos/app"}
              autoFocus
            />
            <button type="button" onClick={pick}>
              Escolher
            </button>
          </div>
        </label>
        <label>
          Nome
          <input value={name} onChange={(e) => setName(e.target.value)} />
        </label>
        {error && <div className="error">{error}</div>}
        <div className="row end">
          <button type="button" onClick={close}>
            Cancelar
          </button>
          <button className="primary" disabled={saving}>
            Adicionar
          </button>
        </div>
      </form>
    </div>
  );
}
