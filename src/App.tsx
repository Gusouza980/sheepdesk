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
import {
  IconAlert,
  IconBox,
  IconChevronRight,
  IconDatabase,
  IconEnv,
  IconFolder,
  IconGitBranch,
  IconGitHub,
  IconLogs,
  IconOverview,
  IconPause,
  IconPlay,
  IconPlug,
  IconPlus,
  IconPullRequest,
  IconRefresh,
  IconRotateCcw,
  IconSearch,
  IconSparkles,
  IconStop,
  IconTasks,
  IconTerminal,
  IconTrash,
  IconX,
  IconZap,
  SheepLogo,
} from "./Icons";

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
  const [projectQuery, setProjectQuery] = useState("");
  const [stoppingPorts, setStoppingPorts] = useState<Set<string>>(new Set());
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
  }, [setError]);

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

  async function stopPort(row: PortRow) {
    setStoppingPorts((prev) => new Set(prev).add(row.container_id));
    setError("");
    try {
      await api.stopPortContainer(row.container_id, row.engine);
    } catch (e) {
      setError(String(e));
    }
    await reload(true);
    setStoppingPorts((prev) => {
      const next = new Set(prev);
      next.delete(row.container_id);
      return next;
    });
  }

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
  const openTasksCount = store.tasks.filter((t) => t.status < 3).length;
  const filteredProjects = data?.projects.filter((p) =>
    !projectQuery.trim() || `${p.name} ${p.env} ${p.branch ?? ""}`.toLowerCase().includes(projectQuery.toLowerCase()),
  );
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
        <div className="brand">
          <SheepLogo size={32} />
          <div className="brand-text">
            <span className="brand-name">
              Sheep<span className="brand-accent">Desk</span>
            </span>
            <span className="brand-sub">DEV COCKPIT</span>
          </div>
          {data && data.projects.length > 0 && (
            <span className="brand-pill" title={`${total} de ${data.projects.length} projetos no ar`}>
              {total}/{data.projects.length}
            </span>
          )}
        </div>

        <div className="nav-group">
          <button className={"nav" + (!project && !screen ? " active" : "")} onClick={() => openProject(null)}>
            <IconOverview size={16} />
            <span className="grow">Visão geral</span>
          </button>
          <button className={"nav" + (allTasks ? " active" : "")} onClick={() => setScreen("tasks")}>
            <IconTasks size={16} />
            <span className="grow">Todas as tarefas</span>
            {openTasksCount > 0 && <span className="nav-badge">{openTasksCount}</span>}
          </button>
          <button className={"nav" + (repos ? " active" : "")} onClick={() => setScreen("repos")}>
            <IconGitHub size={16} />
            <span className="grow">Repositórios</span>
            {cloneJob?.running && <span className="spinner" title="Clonando..." />}
          </button>
          <button className={"nav" + (settings ? " active" : "")} onClick={() => setScreen("settings")}>
            <IconSparkles size={16} />
            <span className="grow">IA e integrações</span>
          </button>
        </div>

        <div className="side-head">
          <span className="grow">Projetos</span>
          {data && <span className="count">{data.projects.length}</span>}
          <button
            className="ghost icon-btn"
            title="Adicionar projeto"
            aria-label="Adicionar projeto"
            onClick={() => setAdding(true)}
          >
            <IconPlus size={14} />
          </button>
        </div>

        {data && data.projects.length > 4 && (
          <div className="side-search">
            <IconSearch size={13} />
            <input
              aria-label="Filtrar projetos"
              placeholder="Filtrar projetos..."
              value={projectQuery}
              onChange={(e) => setProjectQuery(e.target.value)}
            />
          </div>
        )}

        <div className="side-projects">
          {filteredProjects?.map((p) => (
            <button key={p.id} className={"nav" + (p.id === project?.id ? " active" : "")} onClick={() => openProject(p.id)}>
              <span className={"dot " + level(p)} />
              <span className="grow ellipsis">{p.name}</span>
              {updates[p.id] && (
                <span className="update-mark" title="Há atualizações pendentes">
                  ↻
                </span>
              )}
              {sessionsOf(p.id).some((s) => !s.exited) && (
                <span className="ok small mono" title="Terminais abertos">
                  &gt;_
                </span>
              )}
              <span className="muted small">{p.env}</span>
            </button>
          ))}
        </div>

        <button className="dashed nav-add" onClick={() => setAdding(true)}>
          <IconPlus size={15} />
          Adicionar projeto
        </button>

        <AppVersion />
      </nav>

      <main>
        <header className="topbar">
          <div className="topbar-title">
            <h1>{project ? project.name : allTasks ? "Todas as tarefas" : settings ? "IA e integrações" : repos ? "Repositórios do GitHub" : "Visão geral"}</h1>
            <div className="topbar-meta">
              {project ? (
                <>
                  <span className="meta-pill" title={project.path}>
                    <IconFolder size={12} />
                    {project.path}
                  </span>
                  <span className="meta-pill">{project.env}</span>
                  {project.branch && (
                    <span className="meta-pill neon">
                      <IconGitBranch size={12} />
                      {project.branch}
                    </span>
                  )}
                </>
              ) : settings ? (
                <span>Modelos, logins, chaves, GitHub e skills</span>
              ) : repos ? (
                <span>Pesquise, clone e adicione ao SheepDesk</span>
              ) : allTasks ? (
                <span>Quadro consolidado de todos os projetos</span>
              ) : data ? (
                <span>
                  {total} de {data.projects.length} projetos no ar · {data.ports.length} portas em uso
                </span>
              ) : (
                <span>Consultando o Docker...</span>
              )}
            </div>
          </div>

          <div className="row">
            {store.running && (
              <button className="pause" title="Parar o cronômetro" onClick={() => store.change(api.stopTimer)}>
                <IconPause size={14} />
                <span className="mono">{clock(elapsed(store.running))}</span>
                <span>{store.running.title}</span>
              </button>
            )}
            <button onClick={() => reload(true)}>
              <IconRefresh size={15} />
              Atualizar
            </button>
            {project && <EditorButton projectId={project.id} onError={setError} />}
            {project && (
              <button
                className={level(project) === "off" ? "start" : "stop"}
                disabled={busy.has(project.id)}
                onClick={() => toggle(project)}
              >
                {level(project) === "off" ? <IconPlay size={14} /> : <IconStop size={14} />}
                {busy.has(project.id) ? "Aguarde..." : level(project) === "off" ? "Subir" : "Derrubar"}
              </button>
            )}
            {project && (
              <button
                className="primary"
                disabled={busy.has(project.id)}
                onClick={() => act(project.id, () => start(project.id, null, true))}
              >
                <IconZap size={15} />
                Iniciar ambiente
              </button>
            )}
          </div>
        </header>

        <div className="content">
          {error && (
            <div role="alert" className="banner danger">
              <IconAlert size={17} />
              <pre className="grow">{error}</pre>
              {project && failure.project === project.id && (
                <button onClick={() => explain(project, { error })}>
                  <IconSparkles size={14} />
                  Explicar com IA
                </button>
              )}
              <button className="ghost" onClick={() => setError("")}>
                <IconX size={14} />
                Fechar
              </button>
            </div>
          )}

          {pending && conflict && (
            <div role="alert" className="banner warning">
              <IconAlert size={17} />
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
              <button className="ghost" onClick={() => setPending(null)}>
                Cancelar
              </button>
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
              <SheepLogo size={48} />
              <h2>Nenhum projeto cadastrado</h2>
              <p className="muted">Adicione uma pasta com Docker Compose ou clone um repositório do GitHub para começar.</p>
              <div className="row center">
                <button className="primary" onClick={() => setAdding(true)}>
                  <IconPlus size={15} />
                  Adicionar o primeiro projeto
                </button>
                <button onClick={() => setScreen("repos")}>
                  <IconGitHub size={15} />
                  Clonar do GitHub
                </button>
              </div>
            </div>
          )}

          {data && !screen && !project && data.projects.length > 0 && (
            <>
              <OverviewStats
                data={data}
                openTasksCount={openTasksCount}
                openTasks={() => setScreen("tasks")}
              />
              <Profiles projects={data.projects} busy={activating} activate={activate} onError={setError} />
              <div className="section-block">
                <div className="section-head">
                  <div className="section-title">
                    <IconBox size={17} />
                    <h2>Projetos</h2>
                    <span className="section-count">{data.projects.length}</span>
                  </div>
                  <button className="dashed" onClick={() => setAdding(true)}>
                    <IconPlus size={14} />
                    Novo projeto
                  </button>
                </div>
                <Overview
                  data={data}
                  busy={busy}
                  toggle={toggle}
                  openProject={openProject}
                  stoppingPorts={stoppingPorts}
                  stopPort={stopPort}
                />
              </div>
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
        </div>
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

function OverviewStats({
  data,
  openTasksCount,
  openTasks,
}: {
  data: Snapshot;
  openTasksCount: number;
  openTasks: () => void;
}) {
  const activeProjects = data.projects.filter((p) => level(p) !== "off").length;
  const totalServices = data.projects.reduce((sum, p) => sum + p.services.length, 0);
  const runningServices = data.projects.reduce((sum, p) => sum + running(p), 0);
  const pct = data.projects.length ? Math.round((activeProjects / data.projects.length) * 100) : 0;

  return (
    <section className="stats-grid" aria-label="Resumo do ambiente">
      <div className="stat-card">
        <div className="stat-top">
          <span>Projetos no ar</span>
          <span className={"stat-icon" + (activeProjects > 0 ? " neon" : "")}>
            <IconOverview size={15} />
          </span>
        </div>
        <div className="stat-val mono">
          {activeProjects}
          <span className="muted small"> / {data.projects.length}</span>
        </div>
        <div className="meter">
          <div className="meter-fill" style={{ width: `${pct}%` }} />
        </div>
      </div>

      <div className="stat-card">
        <div className="stat-top">
          <span>Containers ativos</span>
          <span className={"stat-icon" + (runningServices > 0 ? " neon" : "")}>
            <IconBox size={15} />
          </span>
        </div>
        <div className="stat-val mono">
          {runningServices}
          <span className="muted small"> / {totalServices}</span>
        </div>
        <div className="stat-sub">{runningServices === 0 ? "Nenhum serviço em execução" : "Containers rodando agora"}</div>
      </div>

      <div className="stat-card">
        <div className="stat-top">
          <span>Portas expostas</span>
          <span className={"stat-icon" + (data.ports.length > 0 ? " neon" : "")}>
            <IconPlug size={15} />
          </span>
        </div>
        <div className="stat-val mono">{data.ports.length}</div>
        <div className="stat-sub">{data.ports.length ? "Mapeadas em localhost" : "Todas as portas livres"}</div>
      </div>

      <button className="stat-card clickable" onClick={openTasks}>
        <div className="stat-top">
          <span>Tarefas abertas</span>
          <span className="stat-icon">
            <IconTasks size={15} />
          </span>
        </div>
        <div className="stat-val mono">{openTasksCount}</div>
        <div className="stat-sub row">
          <span className="grow">Abrir quadro geral</span>
          <IconChevronRight size={13} />
        </div>
      </button>
    </section>
  );
}

function Overview(props: {
  data: Snapshot;
  busy: Set<number>;
  toggle: (p: Project) => void;
  openProject: (id: number) => void;
  stoppingPorts: Set<string>;
  stopPort: (row: PortRow) => void;
}) {
  return (
    <>
      <div className="cards">
        {props.data.projects.map((p) => {
          const st = level(p);
          const upCount = running(p);
          const pct = p.services.length ? Math.round((upCount / p.services.length) * 100) : 0;
          const ports = p.services.filter((s) => s.state === "running").flatMap((s) => s.ports);

          return (
            <section key={p.id} className={"card" + (st === "on" ? " running" : st === "partial" ? " partial" : "")}>
              <div className="row">
                <span className={"dot " + st} />
                <strong className="card-title grow ellipsis">{p.name}</strong>
                <span className={"status-badge " + st}>{st === "on" ? "No ar" : st === "partial" ? "Parcial" : "Parado"}</span>
                <span className="tag">{p.env}</span>
              </div>

              <div className="mono muted small ellipsis" title={p.path}>
                {p.path}
              </div>

              <div className="row small">
                <span className="mono grow ellipsis muted">
                  <IconGitBranch size={13} /> {p.branch ?? "sem Git"}
                </span>
                <span className="mono muted">
                  {upCount}/{p.services.length} containers
                </span>
              </div>

              <div className="meter">
                <div className="meter-fill" style={{ width: `${pct}%` }} />
              </div>

              <div className="row chips">
                {ports.map((port, i) => (
                  <span key={i} className="port-chip">
                    :{port}
                  </span>
                ))}
                {!ports.length && <span className="muted small">Sem portas ativas</span>}
              </div>

              {p.error && <div className="error small wrap">{p.error.split("\n")[0]}</div>}

              <div className="card-foot">
                <button
                  className={st === "off" ? "start" : "stop"}
                  disabled={props.busy.has(p.id)}
                  onClick={() => props.toggle(p)}
                >
                  {st === "off" ? <IconPlay size={14} /> : <IconStop size={14} />}
                  {props.busy.has(p.id) ? "Aguarde..." : st === "off" ? "Subir" : "Derrubar"}
                </button>
                <span className="grow" />
                <button onClick={() => props.openProject(p.id)}>
                  Abrir
                  <IconChevronRight size={14} />
                </button>
              </div>
            </section>
          );
        })}
      </div>
      <Ports rows={props.data.ports} stopping={props.stoppingPorts} stop={props.stopPort} />
    </>
  );
}

function Ports({
  rows,
  stopping,
  stop,
}: {
  rows: PortRow[];
  stopping: Set<string>;
  stop: (row: PortRow) => void;
}) {
  if (!rows.length) return null;
  return (
    <div className="section-block">
      <div className="section-head">
        <div className="section-title">
          <IconPlug size={17} />
          <h2>Portas em uso</h2>
          <span className="section-count">{rows.length}</span>
        </div>
      </div>
      <table>
        <thead>
          <tr>
            <th scope="col">Porta</th>
            <th scope="col">Projeto</th>
            <th scope="col">Serviço</th>
            <th scope="col">Ação</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r, i) => {
            const busy = stopping.has(r.container_id);
            return (
              <tr key={i}>
                <th scope="row">
                  <span className="port-chip">localhost:{r.port}</span>
                </th>
                <td>{r.project}</td>
                <td className="mono muted">
                  {r.service}
                  {r.container_name && r.container_name !== r.service && (
                    <span className="muted small"> ({r.container_name})</span>
                  )}
                </td>
                <td>
                  <button
                    className="stop"
                    disabled={busy || !r.container_id}
                    title={`Parar container ${r.container_name || r.service}`}
                    onClick={() => stop(r)}
                  >
                    <IconStop size={13} />
                    {busy ? "Parando..." : "Derrubar"}
                  </button>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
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
  const termCount = sessionsOf(p.id).length;
  const pendingTasks = props.store.tasks.filter((t) => t.project_id === p.id && t.status < 3).length;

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
          <IconAlert size={17} />
          <pre className="grow">{p.error}</pre>
          <button onClick={() => props.explain({})}>
            <IconSparkles size={14} />
            Explicar com IA
          </button>
        </div>
      )}

      <div className="tabs">
        <button className={props.tab === "containers" ? "active" : ""} onClick={() => props.setTab("containers")}>
          <IconBox size={15} />
          Containers
          <span className="tab-count">
            {running(p)}/{p.services.length}
          </span>
        </button>
        <button className={props.tab === "logs" ? "active" : ""} onClick={() => props.setTab("logs")}>
          <IconLogs size={15} />
          Logs
        </button>
        {databases.length > 0 && (
          <button className={props.tab === "db" ? "active" : ""} onClick={() => props.setTab("db")}>
            <IconDatabase size={15} />
            Banco
          </button>
        )}
        <button className={props.tab === "env" ? "active" : ""} onClick={() => props.setTab("env")}>
          <IconEnv size={15} />
          .env{hasEnvDraft(p.id) ? " •" : ""}
        </button>
        <button className={props.tab === "terminals" ? "active" : ""} onClick={() => props.setTab("terminals")}>
          <IconTerminal size={15} />
          Terminais
          {termCount > 0 && <span className="tab-count">{termCount}</span>}
        </button>
        <button className={props.tab === "git" ? "active" : ""} onClick={() => props.setTab("git")}>
          <IconGitBranch size={15} />
          Git
        </button>
        <button className={props.tab === "prs" ? "active" : ""} onClick={() => props.setTab("prs")}>
          <IconPullRequest size={15} />
          Pull Requests
        </button>
        <button className={props.tab === "tasks" ? "active" : ""} onClick={() => props.setTab("tasks")}>
          <IconTasks size={15} />
          Tarefas
          {pendingTasks > 0 && <span className="tab-count">{pendingTasks}</span>}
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

      {props.tab === "containers" && (
        <div className="list">
          {p.services.map((s) => {
            const on = s.state === "running";
            const restarting = s.state === "restarting";
            return (
              <div key={s.name} className="service">
                <span className={"dot " + (on ? "on" : restarting ? "partial" : "off")} />
                <div className="grow">
                  <strong>{s.name}</strong>
                  <div className="mono muted small">{s.image}</div>
                </div>
                <span className={"status-badge " + (on ? "on" : restarting ? "partial" : "")}>
                  {on ? "Rodando" : restarting ? "Reiniciando" : "Parado"}
                </span>
                {(s.state === "exited" || restarting || s.state === "dead") && (
                  <button title="Analisar por que este serviço caiu" onClick={() => props.explain({ service: s.name })}>
                    <IconSparkles size={14} />
                    Explicar com IA
                  </button>
                )}
                <div className="row ports">
                  {s.ports.length ? (
                    s.ports.map((x, idx) => (
                      <span key={idx} className={on ? "port-chip" : "chip mono"}>
                        localhost:{x}
                      </span>
                    ))
                  ) : (
                    <span className="muted small mono">interna</span>
                  )}
                </div>
                <button
                  disabled={!on}
                  title={on ? "Abrir terminal dentro do container" : "Inicie o serviço para abrir um terminal"}
                  onClick={() => {
                    openTerminal({ projectId: p.id, title: s.name, shell: "container", service: s.name });
                    props.setTab("terminals");
                  }}
                >
                  <IconTerminal size={14} />
                  Terminal
                </button>
                <button
                  onClick={() => {
                    setLogService(s.name);
                    props.setTab("logs");
                  }}
                >
                  <IconLogs size={14} />
                  Logs
                </button>
                <button
                  className={on ? "stop" : "start"}
                  disabled={props.busy}
                  onClick={() => (on ? props.stop(s.name) : props.up(s.name))}
                >
                  {on ? <IconStop size={14} /> : <IconPlay size={14} />}
                  {on ? "Parar" : "Iniciar"}
                </button>
              </div>
            );
          })}
        </div>
      )}

      <div className="project-footer">
        {p.has_overrides && (
          <button onClick={props.resetPorts}>
            <IconRotateCcw size={14} />
            Restaurar portas originais
          </button>
        )}
        <span className="grow" />
        {confirming ? (
          <>
            <span className="muted small">
              Remover do SheepDesk? A pasta e os containers não são alterados, mas as tarefas e o tempo registrado serão apagados.
            </span>
            <button className="stop" onClick={props.remove}>
              <IconTrash size={14} />
              Remover
            </button>
            <button onClick={() => setConfirming(false)}>Cancelar</button>
          </>
        ) : (
          <button className="ghost" onClick={() => setConfirming(true)}>
            <IconTrash size={14} />
            Remover projeto
          </button>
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
        <div className="row">
          <IconFolder size={18} className="ok" />
          <h2 className="grow">Adicionar projeto</h2>
        </div>
        <div className="muted small">Selecione a pasta raiz do projeto contendo o arquivo docker-compose.</div>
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
              <IconFolder size={14} />
              Escolher
            </button>
          </div>
        </label>
        <label>
          Nome
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder="Meu projeto" />
        </label>
        {error && <div className="error small">{error}</div>}
        <div className="row end">
          <button type="button" onClick={close}>
            Cancelar
          </button>
          <button className="primary" disabled={saving}>
            <IconPlus size={14} />
            Adicionar
          </button>
        </div>
      </form>
    </div>
  );
}
