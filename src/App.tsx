import { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import ComposeProgress from "./ComposeProgress";
import RemoteModal from "./RemoteModal";
import FullAccessBar from "./FullAccessBar";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, Conflict, HealthCheck, HealthResult, PortLabel, PortRow, Profile, Project, ServiceStat, Snapshot, Update, usesDocker, Workspace } from "./api";
import TerminalsTab, { GeneralTerminals, runSavedCommands, shellName } from "./TerminalsTab";
import { DEFAULT_WORKSPACE, workspaceLabel } from "./workspace";
import AddProject from "./AddProject";
import AppVersion from "./AppVersion";
import Empty from "./Empty";
import Welcome, { useWelcome, type WelcomePlace } from "./Welcome";
import { SideBrand, SideLink, SideProjects, SideSearch, SideTools, useRail, type SideItem } from "./Sidebar";
import EditorButton from "./EditorButton";
import HealthChecks from "./HealthChecks";
import InfraTab, { useInfraOverview } from "./InfraTab";
import Profiles, { plan } from "./Profiles";
import Updates, { useUpdates } from "./Updates";
import EnvTab, { EnvNotice, hasEnvDraft, useEnv } from "./Env";
import Repos, { useCloneJob } from "./Repos";
import Logs from "./Logs";
import Explain, { ExplainRequest } from "./Explain";
import DatabaseTab, { useDbServices } from "./Database";
import Board, { clock, elapsed, useTasks } from "./Board";
import CommandPalette, { PaletteAction } from "./CommandPalette";
import OverviewCockpit, { usage, type Attention } from "./OverviewCockpit";
import Sparkline from "./Sparkline";
import type { DigestItem } from "./DigestScreen";
import type { AiHubTab } from "./AiHub";
import type { AiSessionView, InitialLaunch } from "./AiSessionsTab";
import { offerWatch, useErrorCount } from "./errors";
import { useRoutineCount } from "./routines";
import { needsAnswer, stageOf } from "./job";
import type { SnippetItem } from "./SnippetsModal";
import type { ActiveTunnel } from "./TunnelModal";
import type { VoiceCmd } from "./voice";
import { dismissToast, notify, notifyAway, useToasts } from "./notifications";
import { serversApi, type Server } from "./servers";
import SetupDialog from "./SetupDialog";
import { setupView, useSetupEvents, useSetupVersion } from "./setup";
import { aiSessions, closeProjectSessions, GENERAL, getVersion, openTerminal, sessionsOf, subscribe } from "./terminals";

const TaskStart = lazy(() => import("./TaskStart"));
const WorkTalk = lazy(() => import("./WorkTalk"));
const DigestScreen = lazy(() => import("./DigestScreen"));
const PlanningTab = lazy(() => import("./PlanningTab"));
const GitTab = lazy(() => import("./GitTab"));
const HttpClient = lazy(() => import("./HttpClient"));
const AiSettings = lazy(() => import("./AiSettings"));
const PullRequests = lazy(() => import("./PullRequests"));
const AuditModal = lazy(() => import("./AuditModal"));
const DockerCleanup = lazy(() => import("./DockerCleanup"));
const StandupModal = lazy(() => import("./StandupModal"));
const AiHub = lazy(() => import("./AiHub"));
const ContainerFilesModal = lazy(() => import("./ContainerFilesModal"));
const DockerResources = lazy(() => import("./DockerResources"));
const GlobalSearchModal = lazy(() => import("./GlobalSearchModal"));
const ProjectChatDrawer = lazy(() => import("./ProjectChatDrawer"));
const TestRunnerTab = lazy(() => import("./TestRunnerTab"));
const TunnelModal = lazy(() => import("./TunnelModal"));
const PrInbox = lazy(() => import("./PrInbox"));
const ErrorsScreen = lazy(() => import("./ErrorsScreen"));
const RoutinesScreen = lazy(() => import("./RoutinesScreen"));
const UnifiedLogs = lazy(() => import("./UnifiedLogs"));
const SnippetsScreen = lazy(() => import("./SnippetsModal"));
const RunSnippetModal = lazy(() => import("./SnippetsModal").then((m) => ({ default: m.RunSnippetModal })));
const CompareModal = lazy(() => import("./CompareModal"));
const TimesheetModal = lazy(() => import("./TimesheetModal"));
const ServersScreen = lazy(() => import("./ServersScreen"));
const OrgScreen = lazy(() => import("./OrgScreen"));
const OnlinePanel = lazy(() => import("./OnlinePanel"));
import {
  IconAlert,
  IconCalendar,
  IconArchive,
  IconBell,
  IconBox,
  IconCheck,
  IconChevronRight,
  IconClock,
  IconCode,
  IconColumns,
  IconCommand,
  IconCpu,
  IconEdit,
  IconDatabase,
  IconEnv,
  IconExternalLink,
  IconFolder,
  IconGitBranch,
  IconGitHub,
  IconGlobe,
  IconHammer,
  IconLayers,
  IconLogs,
  IconServer,
  IconSettings,
  IconOverview,
  IconMic,
  IconPause,
  IconPlay,
  IconPlug,
  IconPlus,
  IconPullRequest,
  IconRefresh,
  IconRotateCcw,
  IconSearch,
  IconShield,
  IconSparkles,
  IconSun,
  IconStop,
  IconTag,
  IconTasks,
  IconTerminal,
  IconTrash,
  IconUsers,
  IconX,
  IconZap,
  SheepLogo,
} from "./Icons";
import { useHarnessNotices } from "./harness";
import { openTalk, useOpenTalk, useTalkNotices } from "./talk";
import { useQueueNotices } from "./queue";
import { usePrepNotices } from "./TaskPrep";
import { useInboxCount } from "./inbox";
import { isBackendMessage, language, tr } from "./i18n";

const portUrl = (port: number, label?: PortLabel) => `http://localhost:${port}${label?.path ?? ""}`;

const running = (p: Project) => p.services.filter((s) => s.state === "running").length;
const level = (p: Project) => (running(p) === 0 ? "off" : running(p) === p.services.length ? "on" : "partial");
/** Bolinha do projeto: sem Docker, nem "no ar" nem "parado". */
const dot = (p: Project) => (usesDocker(p) ? level(p) : "none");

type Pending = { id: number; service: string | null; environment: boolean; conflicts: Conflict[] };

type Tab = "containers" | "logs" | "db" | "infra" | "env" | "http" | "tests" | "terminals" | "git" | "prs" | "tasks" | "plan" | "online";
/** Abas que só existem com compose. */
const DOCKER_TABS: Tab[] = ["containers", "logs", "infra"];

export default function App() {
  const [data, setData] = useState<Snapshot | null>(null);
  const [selected, setSelected] = useState<number | null>(null);
  const [busy, setBusy] = useState<Set<number>>(new Set());
  /** `project`: de quem é o erro; sem ele não dá para pedir explicação. */
  const [failure, setFailure] = useState<{ text: string; project: number | null }>({ text: "", project: null });
  const error = failure.text;
  const setError = useCallback((text: string) => setFailure({ text, project: null }), []);
  const welcome = useWelcome(data?.projects);
  const [pending, setPending] = useState<Pending | null>(null);
  const [adding, setAdding] = useState(false);
  const [tab, setTab] = useState<Tab>("containers");
  /** Telas que não pertencem a um projeto. */
  const [screen, setScreen] = useState<
    "digest" | "tasks" | "settings" | "repos" | "ai-hub" | "terminals" | "pr-inbox" | "unified-logs" | "errors" | "routines" | "snippets" | "servers" | "org" | null
  >(null);
  /** A parte de Configurações a mostrar ao abrir. */
  const [settingsAt, setSettingsAt] = useState<string | null>(null);
  const openSettingsAt = (section: string) => {
    setSettingsAt(section);
    setScreen("settings");
  };
  const digestScreen = screen === "digest";
  const [digestNeed, setDigestNeed] = useState(0);
  /** O PR ou a tarefa que um atalho do resumo pediu para abrir. */
  const [jump, setJump] = useState<{ project: number; pull?: number; task?: number } | null>(null);
  const allTasks = screen === "tasks";
  const settings = screen === "settings";
  const repos = screen === "repos";
  const aiHub = screen === "ai-hub";
  const generalTerminals = screen === "terminals";
  const prInbox = screen === "pr-inbox";
  const unifiedLogs = screen === "unified-logs";
  const errorsScreen = screen === "errors";
  const routinesScreen = screen === "routines";
  const snippetsScreen = screen === "snippets";
  const serversScreen = screen === "servers";
  const orgScreen = screen === "org";
  const sectionShown = useCallback(() => setSettingsAt(null), []);
  /** Muda a cada clique numa notificação da equipe. */
  const [orgHome, setOrgHome] = useState(0);
  const orgCount = useInboxCount(useCallback(() => {
    setScreen("org");
    setOrgHome((n) => n + 1);
  }, []));
  /** Muda a cada clique no aviso: a tela volta para a lista. */
  const [errorsHome, setErrorsHome] = useState(0);
  const errorCount = useErrorCount(useCallback(() => {
    setScreen("errors");
    setErrorsHome((n) => n + 1);
  }, []));
  const names = useRef(new Map<number, string>());
  names.current = new Map(data?.projects.map((p) => [p.id, p.name]));
  useHarnessNotices(useCallback((id: number) => names.current.get(id) ?? "", []));
  useTalkNotices();
  useQueueNotices();
  usePrepNotices();
  const talking = useOpenTalk();
  /** Muda a cada clique no aviso ou num resultado do resumo. `run`: o resultado a abrir. */
  const [routinesHome, setRoutinesHome] = useState<{ n: number; run?: number }>({ n: 0 });
  const openRoutines = useCallback((run?: number) => {
    setScreen("routines");
    setRoutinesHome((h) => ({ n: h.n + 1, run }));
  }, []);
  const routineCount = useRoutineCount(useCallback(() => openRoutines(), [openRoutines]));
  /** O servidor que a central de erros pediu para abrir. */
  const [serverAt, setServerAt] = useState<number | null>(null);
  const serverOpened = useCallback(() => setServerAt(null), []);
  const [servers, setServers] = useState<Server[]>([]);
  const [serversBlocked, setServersBlocked] = useState(false);
  const reloadServers = useCallback(() => {
    serversApi.list().then(
      (v) => {
        setServers(v.servers);
        setServersBlocked(v.blocked);
      },
      () => {},
    );
  }, []);
  useEffect(() => {
    reloadServers();
    // Só o estado local (banco do app e sockets): não conecta em servidor nenhum.
    const timer = window.setInterval(reloadServers, 15000);
    // Uma conexão caiu, ficou ociosa ou foi pausada: mostra na hora.
    const unlisten = listen("servers-changed", reloadServers).catch(() => () => {});
    return () => {
      window.clearInterval(timer);
      void unlisten.then((off) => off());
    };
  }, [reloadServers]);
  const [aiHubTab, setAiHubTab] = useState<AiHubTab>("sessions");
  const [aiLaunch, setAiLaunch] = useState<InitialLaunch | null>(null);
  const [taskLaunching, setTaskLaunching] = useState<InitialLaunch | null>(null);
  const [snippets, setSnippets] = useState<SnippetItem[]>([]);
  const [activeSnippet, setActiveSnippet] = useState<SnippetItem | null>(null);
  const cloneJob = useCloneJob();
  const [explaining, setExplaining] = useState<ExplainRequest | null>(null);
  const [rail, setRail] = useRail();
  const [stoppingPorts, setStoppingPorts] = useState<Set<string>>(new Set());
  const [stats, setStats] = useState<Record<string, ServiceStat>>({});
  const [statsHistory, setStatsHistory] = useState<Record<string, { cpu: number[]; memPct: number[] }>>({});
  const [healthChecks, setHealthChecks] = useState<HealthCheck[]>([]);
  const [healthResults, setHealthResults] = useState<Record<number, HealthResult>>({});
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [globalSearchOpen, setGlobalSearchOpen] = useState(false);
  const [cleanupOpen, setCleanupOpen] = useState(false);
  const [standupOpen, setStandupOpen] = useState(false);
  const [auditingProject, setAuditingProject] = useState<Project | null>(null);
  const [editingPort, setEditingPort] = useState<{ projectId: number; projectName: string; port: number; current?: PortLabel } | null>(null);
  const [tunnels, setTunnels] = useState<Record<number, ActiveTunnel>>({});
  const [tunneling, setTunneling] = useState<{ port: number; projectId: number | null } | null>(null);
  const [browsingFiles, setBrowsingFiles] = useState<{ projectId: number; service: string } | null>(null);
  const [chatOpen, setChatOpen] = useState(false);
  /** O projeto com o preparo do ambiente aberto. */
  const [settingUp, setSettingUp] = useState<number | null>(null);
  useSetupVersion();
  const setupNames = useRef<Project[]>([]);
  setupNames.current = data?.projects ?? [];
  useSetupEvents((id, view) => {
    void reload(true);
    const name = setupNames.current.find((p) => p.id === id)?.name;
    // Quem parou foi a própria pessoa: não há o que avisar.
    if (!name || !view.run || view.run.status === "stopped") return;
    const step = view.steps[view.run.at];
    if (view.run.status === "done") return notifyAway(tr.setup.noticeDone(name), "", "info");
    const waiting = view.run.status !== "failed";
    notifyAway(waiting ? tr.setup.noticeWaiting(name) : tr.setup.noticeFailed(name), step ? tr.setup.noticeStep(view.run.at + 1, step.name) : "", waiting ? "info" : "danger");
  });
  const [workspaces, setWorkspaces] = useState<Workspace[]>([]);
  const [activeWorkspace, setActiveWorkspace] = useState<string>("all");
  const [workspaceModalOpen, setWorkspaceModalOpen] = useState(false);
  const [remoteOpen, setRemoteOpen] = useState(false);
  const [compareOpen, setCompareOpen] = useState(false);
  const [timesheetOpen, setTimesheetOpen] = useState(false);
  const prevStates = useRef<Map<string, string>>(new Map());
  const alertedHealth = useRef<Set<string>>(new Set());
  const dueNotified = useRef<Set<number>>(new Set());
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
      const next = await api.snapshot(refresh);
      const nextMap = new Map<string, string>();
      for (const p of next.projects) {
        for (const s of p.services) {
          const key = `${p.id}:${s.name}`;
          const prev = prevStates.current.get(key);
          if (prev === "running" && (s.state === "exited" || s.state === "dead" || s.state === "restarting") && !busy.has(p.id)) {
            notifyAway(tr.app.containerWentDown(s.name), tr.app.project(p.name, s.state), "danger");
          }
          if (s.oom_killed) {
            const oomKey = `${p.id}:${s.name}:oom`;
            if (!alertedHealth.current.has(oomKey)) {
              alertedHealth.current.add(oomKey);
              notifyAway(tr.app.oomkilledIn(s.name), tr.app.projectHitItsMemoryLimit(p.name), "danger");
            }
          }
          const restarts = s.restarts ?? 0;
          if (restarts >= 3 || s.state === "restarting") {
            const crashKey = `${p.id}:${s.name}:restart:${restarts}`;
            if (!alertedHealth.current.has(crashKey)) {
              alertedHealth.current.add(crashKey);
              notifyAway(tr.app.restartsDetectedIn(s.name), tr.app.restarts(p.name, restarts), "warn");
            }
          }
          nextMap.set(key, s.state);
        }
      }
      prevStates.current = nextMap;
      setData(next);
    } catch (e) {
      setError(String(e));
    } finally {
      loading.current = false;
    }
  }, [busy, setError]);

  const upNow = useRef(false);
  upNow.current = !!data?.projects.some((p) => running(p) > 0);
  useEffect(() => {
    reload(true);
    let last = Date.now();
    const timer = setInterval(() => {
      // Com a janela na bandeja, uma vez por minuto basta para avisar que um container caiu.
      if (document.hidden && (!upNow.current || Date.now() - last < 60_000)) return;
      last = Date.now();
      reload();
    }, 4000);
    return () => clearInterval(timer);
  }, [reload]);

  const reloadWorkspaces = useCallback(() => {
    api.listWorkspaces().then(setWorkspaces, () => {});
  }, []);
  useEffect(reloadWorkspaces, [reloadWorkspaces]);

  const anyRunning = upNow.current;
  useEffect(() => {
    if (!anyRunning) {
      setStats({});
      return;
    }
    let active = true;
    const poll = () =>
      api.dockerStats().then(
        (res) => {
          if (!active) return;
          setStats(res);
          setStatsHistory((prev) => {
            const next = { ...prev };
            for (const [key, stat] of Object.entries(res)) {
              const cpu = parseFloat(stat.cpu) || 0;
              const memPct = parseFloat(stat.mem_percent) || 0;
              if (memPct >= 90 && !alertedHealth.current.has(`${key}:mem90`)) {
                alertedHealth.current.add(`${key}:mem90`);
                notifyAway(tr.app.highMemoryUsage, tr.app.usingMemory(key, stat.mem_percent), "warn");
              }
              const cur = next[key] ?? { cpu: [], memPct: [] };
              next[key] = {
                cpu: [...cur.cpu.slice(-19), cpu],
                memPct: [...cur.memPct.slice(-19), memPct],
              };
            }
            return next;
          });
        },
        () => {},
      );
    poll();
    const timer = setInterval(() => {
      if (!document.hidden) poll();
    }, 8000);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [anyRunning]);

  const refreshHealth = useCallback(async () => {
    try {
      const [checks, results] = await Promise.all([api.healthList(null), api.healthCheckAll(null)]);
      setHealthChecks(checks);
      setHealthResults((prev) => {
        const next = { ...prev };
        for (const r of results) next[r.id] = r;
        return next;
      });
    } catch {
      // Falhas pontuais de rede local não bloqueiam a UI.
    }
  }, []);

  useEffect(() => {
    refreshHealth();
    const timer = setInterval(() => {
      if (!document.hidden) refreshHealth();
    }, 30000);
    return () => clearInterval(timer);
  }, [refreshHealth]);

  const refreshTunnels = useCallback(() => {
    invoke<ActiveTunnel[]>("tunnel_list").then(
      (list) => {
        const map: Record<number, ActiveTunnel> = {};
        for (const t of list) map[t.port] = t;
        setTunnels(map);
      },
      () => {},
    );
  }, []);

  useEffect(() => {
    refreshTunnels();
    const timer = setInterval(() => {
      if (!document.hidden) refreshTunnels();
    }, 15000);
    return () => clearInterval(timer);
  }, [refreshTunnels]);

  const reloadSnippets = useCallback(() => {
    invoke<SnippetItem[]>("snippets_list", { projectId: null })
      .then(setSnippets, () => {});
  }, []);

  useEffect(() => {
    reloadSnippets();
  }, [reloadSnippets]);

  const onHealthRefresh = useCallback((list: HealthResult[]) => {
    setHealthResults((prev) => {
      const next = { ...prev };
      for (const r of list) next[r.id] = r;
      return next;
    });
    api.healthList(null).then(setHealthChecks, () => {});
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((v) => !v);
      } else if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        setGlobalSearchOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    const unlisten = listen("open-command-palette", () => setPaletteOpen(true));
    return () => {
      window.removeEventListener("keydown", onKey);
      unlisten.then((fn) => fn(), () => {});
    };
  }, []);

  useEffect(() => {
    const now = new Date();
    const two = (n: number) => String(n).padStart(2, "0");
    const today = `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
    const due = store.tasks.filter((t) => t.status < 3 && t.due_date && t.due_date <= today && !dueNotified.current.has(t.id));
    if (due.length > 0) {
      due.forEach((t) => dueNotified.current.add(t.id));
      notify(
        tr.app.tasksDueTodayOrOverdue(due.length),
        due.slice(0, 2).map((t) => t.title).join(" · "),
        "warn",
      );
    }
  }, [store.tasks]);

  /** Executa uma ação marcando o projeto como ocupado e atualizando no final. Devolve o erro, ou vazio. */
  async function act(id: number, work: () => Promise<unknown>): Promise<string> {
    let failed = "";
    setBusy((b) => new Set(b).add(id));
    setError("");
    try {
      await work();
    } catch (e) {
      // Cancelar foi escolha do usuário: não é uma falha.
      if (!isBackendMessage(e, "composeCanceled")) setFailure({ text: String(e), project: id });
      failed = String(e);
    }
    await reload(true);
    setBusy((b) => {
      const next = new Set(b);
      next.delete(id);
      return next;
    });
    return failed;
  }

  /** `environment`: depois de subir, abre também os comandos salvos do projeto. */
  async function start(id: number, service: string | null, environment = false): Promise<Conflict[]> {
    // Sem compose não há o que subir: "Iniciar ambiente" só abre os comandos salvos.
    const target = data?.projects.find((p) => p.id === id);
    const conflicts = target && !usesDocker(target) ? [] : await api.up(id, service);
    setPending(conflicts.length ? { id, service, environment, conflicts } : null);
    if (!conflicts.length && target && usesDocker(target)) void offerWatch([id]);
    if (!conflicts.length && environment) {
      await runSavedCommands(id);
      setTab("terminals");
    }
    return conflicts;
  }

  const up = (id: number, service: string | null) => act(id, () => start(id, service));
  const down = (id: number) => act(id, () => api.down(id));
  const toggle = (p: Project) => {
    if (!usesDocker(p)) return;
    return level(p) === "off" ? up(p.id, null) : down(p.id);
  };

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
        const conflicts = usesDocker(p) ? await api.up(p.id, null) : [];
        if (conflicts.length) {
          blocked ??= { id: p.id, service: null, environment: true, conflicts };
          problems.push(tr.app.portInUseBy({ name: p.name, port: conflicts[0].port, used_by: conflicts[0].used_by }));
        } else {
          await runSavedCommands(p.id);
          for (const s of (profile.scripts ?? []).filter((item) => item.project_id === p.id)) {
            openTerminal({
              projectId: p.id,
              title: s.label || s.command,
              shell: s.shell === "container" ? "container" : s.shell === "wsl" ? "wsl" : "default",
              service: s.service ?? undefined,
              command: s.command,
            });
          }
          if (profile.wait_health) {
            const ready = await api.waitProjectReady(p.id, profile.boot_timeout_secs ?? 45).catch(() => false);
            if (!ready) {
              notifyAway(tr.app.timeoutIn(p.name), tr.app.containersOrHealthChecksWereNot, "warn");
            }
          }
        }
      } catch (e) {
        problems.push(`${p.name}: ${e}`);
      }
    }
    setPending(blocked);
    void offerWatch(start.filter(usesDocker).map((p) => p.id));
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
  /** Uma tarefa começa ali mesmo, sobre o quadro; o resto passa pela Central de IAs. */
  const startWithAi = (launch: InitialLaunch) => (launch.taskId != null && launch.about && !launch.open ? setTaskLaunching(launch) : openAiHub("sessions", launch));
  const openAiHub = (nextTab: AiHubTab = "sessions", launch: InitialLaunch | null = null) => {
    setAiHubTab(nextTab);
    if (launch) setAiLaunch(launch);
    setScreen("ai-hub");
  };

  /** Um comando de voz já entendido (e confirmado, quando precisa). Usa os mesmos caminhos dos botões. */
  async function runVoice(cmd: VoiceCmd) {
    if (cmd.action === "screen") {
      if (cmd.screen === "overview") openProject(null);
      else if (cmd.screen === "ai-hub") openAiHub();
      else if (cmd.screen === "routines") openRoutines();
      else setScreen(cmd.screen as typeof screen);
      return;
    }
    if (cmd.action === "start" || cmd.action === "stop") {
      let failed = "";
      await store.change(() => (cmd.action === "start" && cmd.task ? api.startTimer(cmd.task) : api.stopTimer()).catch((e) => void (failed = String(e))));
      return failed ? notifyAway(tr.voice.failed, failed, "danger") : undefined;
    }
    const p = data?.projects.find((x) => x.id === cmd.project);
    if (!p) return notifyAway(tr.voice.failed, tr.voice.projectGone, "danger");
    if (cmd.action === "open") return openProject(p.id);
    if (cmd.action === "branch") {
      if (busy.has(p.id)) return notifyAway(tr.voice.failed, tr.voice.busy(p.name), "warn");
      const failed = await act(p.id, () => invoke("voice_switch", { project: p.id, branch: cmd.branch }));
      return failed ? notifyAway(tr.voice.failed, `${p.name}: ${failed}`, "danger") : notifyAway(p.name, tr.voice.switched(cmd.branch?.name ?? ""), "success");
    }
    if (!usesDocker(p)) return notifyAway(tr.voice.failed, tr.voice.noDocker(p.name), "warn");
    if (cmd.action === "logs") {
      openProject(p.id);
      return setTab("logs");
    }
    if (busy.has(p.id)) return notifyAway(tr.voice.failed, tr.voice.busy(p.name), "warn");
    let blocked = false;
    const failed = await act(p.id, cmd.action === "up" ? async () => void (blocked = (await start(p.id, null)).length > 0) : () => api.down(p.id));
    // Porta ocupada: a pergunta de sempre aparece na janela principal.
    if (blocked) void invoke("voice_show_main");
    else if (failed) notifyAway(tr.voice.failed, `${p.name}: ${failed}`, "danger");
    else notifyAway(p.name, cmd.action === "up" ? tr.voice.isUp : tr.voice.isDown, "success");
  }
  const voiceNow = useRef(runVoice);
  voiceNow.current = runVoice;
  useEffect(() => {
    const off = listen<VoiceCmd>("voice-run", (e) => void voiceNow.current(e.payload)).catch(() => () => {});
    return () => void off.then((f) => f());
  }, []);
  // "Suba os containers", sem nome, vale para o projeto aberto.
  const openId = project?.id ?? null;
  useEffect(() => void invoke("voice_here", { project: openId }).catch(() => {}), [openId]);

  function executeSnippet(snippet: SnippetItem, resolvedCommand?: string, targetProjectId?: number | null) {
    if (!resolvedCommand && snippet.variables.length > 0) {
      setActiveSnippet(snippet);
      return;
    }
    const cmd = resolvedCommand ?? snippet.command;
    if (snippet.target === "clipboard") {
      navigator.clipboard.writeText(cmd).catch(() => {});
      notify(tr.app.snippetCopied, snippet.title, "success");
      return;
    }
    const pid = targetProjectId !== undefined ? targetProjectId : (snippet.project_id ?? selected);
    const pidProject = pid != null ? data?.projects.find((p) => p.id === pid) : undefined;
    const useContainer =
      pid != null && snippet.target === "container" && Boolean(snippet.service) && (!pidProject || usesDocker(pidProject));
    openTerminal({
      projectId: pid ?? GENERAL,
      title: snippet.title,
      shell: useContainer ? "container" : "default",
      service: useContainer ? snippet.service ?? undefined : undefined,
      command: cmd,
    });
    if (pid != null) {
      openProject(pid);
      setTab("terminals");
    } else {
      setScreen("terminals");
    }
  }
  const activeAiList = aiSessions().filter((s) => !s.exited);
  const waitingAiCount = activeAiList.filter((s) => s.waitingInput).length;
  // O resumo do dia abre sozinho na primeira vez que o app é usado no dia: ao abrir, ou ao voltar
  // para ele noutro dia. Nunca por cima do que o usuário está fazendo (tenta no próximo foco).
  const hasProjects = (data?.projects.length ?? 0) > 0;
  const onDigest = useRef(false);
  // Nas boas-vindas o resumo também espera: a pessoa está no meio dos passos.
  onDigest.current = digestScreen || !!welcome.state;
  useEffect(() => {
    if (!hasProjects) return;
    const busy = () =>
      onDigest.current ||
      !!document.querySelector(".overlay, .backdrop, .palette-overlay, .chat-drawer-backdrop") ||
      /^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement?.tagName ?? "");
    const check = async () => {
      if (busy()) return;
      if ((await invoke<boolean>("digest_should_open").catch(() => false)) && !busy()) setScreen("digest");
    };
    void check();
    const onFocus = () => void check();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [hasProjects]);

  // Trabalhos de IA que esperam a pessoa. Ficam só nesta tela: não vão ao celular nem à nuvem.
  const [yourTurn, setYourTurn] = useState<AiSessionView[]>([]);
  useEffect(() => {
    if (digestScreen) invoke<AiSessionView[]>("ai_sessions_list").then((list) => setYourTurn(list.filter(needsAnswer)), () => {});
  }, [digestScreen]);
  const sessionItem = (projectId: number, title: string, detail: string, id?: string): DigestItem => ({
    kind: "approval",
    project: projectId,
    name: data?.projects.find((p) => p.id === projectId)?.name ?? tr.app.terminals,
    title,
    detail,
    lines: [],
    at: null,
    target: { type: "session", id },
  });
  const waitingItems: DigestItem[] = digestScreen
    ? [
        ...activeAiList.filter((s) => s.waitingInput).map((s) => sessionItem(s.projectId, tr.app.aiIsWaitingForYourReply(s.title), tr.app.sessionOpenOnThisComputer, s.aiSessionId)),
        ...yourTurn
          .filter((s) => !activeAiList.some((t) => t.aiSessionId === s.id && t.waitingInput))
          .map((s) => sessionItem(s.project_id, tr.job.waitingTitle(s.work.title), tr.job.why[stageOf(s).why], s.id)),
      ]
    : [];

  function openDigestItem(item: DigestItem) {
    const target = item.target;
    if (target.type === "session") return openAiHub("sessions", target.id ? { projectId: item.project ?? 0, open: target.id } : null);
    if (!data?.projects.some((p) => p.id === item.project)) return notify(tr.app.projectNotFound, item.name, "warn");
    setJump(target.type === "pull" ? { project: item.project, pull: target.number } : target.type === "task" ? { project: item.project, task: target.id } : null);
    setTab(target.type === "pull" ? "prs" : target.type === "task" ? "tasks" : target.type === "git" ? "git" : "containers");
    openProject(item.project);
  }

  function goFromWelcome(to: WelcomePlace) {
    if (typeof to === "object") openProject(to.project);
    else if (to === "palette") setPaletteOpen(true);
    else if (to === "ai-hub") openAiHub("sessions");
    else if (to === "repos") setScreen("repos");
    else openSettingsAt(to);
  }

  const total = data?.projects.filter((p) => level(p) !== "off").length ?? 0;
  /** Projetos que usam Docker: só eles contam em "no ar". */
  const dockerCount = data?.projects.filter(usesDocker).length ?? 0;
  // Com todos os projetos no Docker, o texto fica como sempre foi.
  const upLabel = dockerCount === (data?.projects.length ?? 0) ? tr.app.projectsRunning : tr.app.dockerProjectsRunning;
  const openTasksCount = store.tasks.filter((t) => t.status < 3).length;
  const visibleProjects = useMemo(
    () => (data?.projects ?? []).filter((p) => activeWorkspace === "all" || (p.workspace || DEFAULT_WORKSPACE) === activeWorkspace),
    [data?.projects, activeWorkspace],
  );
  const visibleSnapshot = useMemo(
    () => (data ? { ...data, projects: visibleProjects } : null),
    [data, visibleProjects],
  );
  const conflict = pending?.conflicts[0];

  const paletteActions = useMemo<PaletteAction[]>(() => {
    const list: PaletteAction[] = [
      { id: "nav:overview", group: tr.app.screen, label: tr.app.overview, icon: <IconOverview size={15} />, run: () => openProject(null) },
      { id: "nav:digest", group: tr.app.screen, label: tr.common.dailyDigest, icon: <IconSun size={15} />, run: () => setScreen("digest") },
      { id: "nav:tasks", group: tr.app.screen, label: tr.app.allTasks, icon: <IconTasks size={15} />, run: () => setScreen("tasks") },
      { id: "nav:pr-inbox", group: tr.app.screen, label: tr.app.globalPrMrInbox, icon: <IconPullRequest size={15} />, run: () => setScreen("pr-inbox") },
      { id: "nav:unified-logs", group: tr.app.screen, label: tr.app.unifiedMultiServiceLogs, icon: <IconLogs size={15} />, run: () => setScreen("unified-logs") },
      { id: "nav:errors", group: tr.app.screen, label: tr.errors.title, hint: tr.errors.watchTab, icon: <IconAlert size={15} />, run: () => setScreen("errors") },
      { id: "nav:routines", group: tr.app.screen, label: tr.routines.title, hint: tr.routines.subtitle, icon: <IconCalendar size={15} />, run: () => openRoutines() },
      { id: "nav:snippets", group: tr.app.screen, label: tr.app.parameterizedSnippetsRunbooks, icon: <IconCommand size={15} />, run: () => setScreen("snippets") },
      { id: "nav:ai-hub", group: tr.app.screen, label: tr.app.aiHubSessionsUsageHistoryRules, icon: <IconCpu size={15} />, run: () => openAiHub("sessions") },
      { id: "nav:ai-usage", group: tr.app.screen, label: tr.app.aiUsageCosts, icon: <IconSparkles size={15} />, run: () => openAiHub("usage") },
      { id: "nav:repos", group: tr.app.screen, label: tr.app.repositoriesGithubAndGitlab, icon: <IconGitHub size={15} />, run: () => setScreen("repos") },
      { id: "nav:terminals", group: tr.app.screen, label: tr.app.generalTerminals, icon: <IconTerminal size={15} />, run: () => setScreen("terminals") },
      { id: "nav:org", group: tr.app.screen, label: tr.org.title, icon: <IconUsers size={15} />, run: () => setScreen("org") },
      { id: "nav:settings", group: tr.app.screen, label: tr.common.appSettings, hint: tr.app.settingsHint, icon: <IconSettings size={15} />, run: () => setScreen("settings") },
      { id: "nav:servers", group: tr.app.screen, label: tr.common.servers, icon: <IconServer size={15} />, run: () => setScreen("servers") },
      { id: "nav:remote", group: tr.app.screen, label: tr.common.remoteAccess, icon: <IconZap size={15} />, run: () => setRemoteOpen(true) },
      { id: "nav:language", group: tr.app.system, label: tr.system.languageCommand, icon: <IconGlobe size={15} />, run: () => setScreen("settings") },
      { id: "nav:doctor", group: tr.app.system, label: tr.start.doctor, hint: tr.start.doctorHint, icon: <IconShield size={15} />, run: () => openSettingsAt("doctor") },
      { id: "nav:welcome", group: tr.app.system, label: tr.start.reviewWelcome, icon: <IconSun size={15} />, run: welcome.review },
      { id: "act:compare", group: tr.app.tools, label: tr.app.compareSchemasDbEnv, icon: <IconColumns size={15} />, run: () => setCompareOpen(true) },
      { id: "act:timesheet", group: tr.app.productivity, label: tr.common.timesheetWeeklyReport, icon: <IconClock size={15} />, run: () => setTimesheetOpen(true) },
      { id: "act:workspaces", group: tr.app.organization, label: tr.app.manageWorkspaces, icon: <IconLayers size={15} />, run: () => setWorkspaceModalOpen(true) },
      { id: "act:standup", group: tr.app.productivity, label: tr.app.dailyStandupWithAi, icon: <IconSparkles size={15} />, run: () => setStandupOpen(true) },
      { id: "act:note", group: tr.app.productivity, label: tr.quickNote.title, hint: tr.quickNote.about, icon: <IconEdit size={15} />, run: () => void invoke("note_open") },
      { id: "act:voice", group: tr.app.productivity, label: tr.voice.title, hint: tr.voice.hint, icon: <IconMic size={15} />, run: () => void invoke("voice_listen") },
      { id: "act:cleanup", group: "Docker", label: tr.app.dockerDiskCleanupPrune, icon: <IconArchive size={15} />, run: () => setCleanupOpen(true) },
      { id: "act:add-proj", group: tr.common.project, label: tr.app.addNewProject, icon: <IconPlus size={15} />, run: () => setAdding(true) },
      { id: "act:reload", group: tr.app.system, label: tr.app.refreshDockerStatus, icon: <IconRefresh size={15} />, run: () => reload(true) },
    ];
    if (store.running) {
      list.unshift({
        id: "timer:stop",
        group: tr.app.timer,
        label: tr.app.pause(store.running.title),
        hint: clock(elapsed(store.running)),
        icon: <IconPause size={15} />,
        run: () => store.change(api.stopTimer),
      });
    }
    list.unshift({
      id: "global:search",
      group: tr.app.general,
      label: tr.common.globalSearchAcrossProjects,
      hint: "Ctrl+Shift+F",
      icon: <IconSearch size={15} />,
      run: () => setGlobalSearchOpen(true),
    });
    if (project) {
      const tabs: { id: Tab; label: string }[] = [
        { id: "containers", label: "Containers" },
        { id: "logs", label: "Logs" },
        { id: "env", label: ".env" },
        { id: "infra", label: tr.app.infraRedisEmailQueues },
        { id: "http", label: "HTTP" },
        { id: "tests", label: tr.common.tests },
        { id: "terminals", label: tr.app.terminals },
        { id: "git", label: "Git" },
        { id: "prs", label: "Pull Requests" },
        { id: "tasks", label: tr.app.tasks },
        { id: "plan", label: tr.harness.tab },
      ];
      for (const t of tabs.filter((t) => usesDocker(project) || !DOCKER_TABS.includes(t.id))) {
        list.push({
          id: `tab:${t.id}`,
          group: project.name,
          label: tr.app.goToTab(t.label),
          icon: <IconChevronRight size={15} />,
          run: () => setTab(t.id),
        });
      }
      list.push({
        id: `proj:env:${project.id}`,
        group: project.name,
        label: usesDocker(project) ? tr.app.startEnvironment(project.name) : tr.app.openSavedCommandsFor(project.name),
        icon: <IconZap size={15} />,
        run: () => act(project.id, () => start(project.id, null, true)),
      });
      list.push({
        id: `proj:setup:${project.id}`,
        group: project.name,
        label: tr.setup.of(project.name),
        icon: <IconHammer size={15} />,
        run: () => setSettingUp(project.id),
      });
      list.push({
        id: `proj:audit:${project.id}`,
        group: project.name,
        label: tr.app.auditDependenciesOf(project.name),
        icon: <IconShield size={15} />,
        run: () => setAuditingProject(project),
      });
      list.push({
        id: `proj:chat:${project.id}`,
        group: project.name,
        label: tr.app.openContextualAiChatFor(project.name),
        icon: <IconSparkles size={15} />,
        run: () => setChatOpen(true),
      });
      list.push({
        id: `proj:ai-worktree:${project.id}`,
        group: project.name,
        label: tr.app.launchAiAgentInWorktreeOf(project.name),
        icon: <IconCpu size={15} />,
        run: () => openAiHub("sessions", { projectId: project.id, branch: project.branch ?? undefined }),
      });
    }
    for (const p of data?.projects ?? []) {
      list.push({
        id: `proj:open:${p.id}`,
        group: tr.app.projects,
        label: p.name,
        hint: p.branch ?? p.env,
        icon: <span className={"dot " + dot(p)} />,
        run: () => openProject(p.id),
      });
      if (usesDocker(p)) list.push({
        id: `proj:toggle:${p.id}`,
        group: "Docker",
        label: level(p) === "off" ? tr.app.start(p.name) : tr.app.stop(p.name),
        hint: p.env,
        icon: level(p) === "off" ? <IconPlay size={15} /> : <IconStop size={15} />,
        run: () => toggle(p),
      });
    }
    for (const s of snippets) {
      if (s.project_id != null && project && s.project_id !== project.id) continue;
      list.push({
        id: `snip:${s.id}`,
        group: `Runbook · ${s.category}`,
        label: s.title,
        hint: s.command,
        icon: <IconTerminal size={15} />,
        run: () => executeSnippet(s),
      });
    }
    return list;
  }, [data?.projects, project, reload, store, snippets, language()]);

  /** `service`: inclui os logs dele; `logs`: texto já em mãos (a aba Logs). */
  function explain(target: Project, what: { service?: string; error?: string; logs?: string }) {
    setExplaining({
      projectId: target.id,
      title: what.service ? tr.app.explainService(what.service) : tr.app.explainTheError,
      collect: async () => {
        const logs =
          what.logs ??
          (usesDocker(target)
            ? await invoke<string>("logs_tail", { id: target.id, service: what.service ?? null }).catch(() => "")
            : "");
        const services = target.services.map((s) => `${s.name} (${s.image}): ${s.state}`).join("\n");
        return [
          tr.common.environment(target.env),
          services && tr.app.services(services),
          what.service && tr.app.serviceWithAProblem(what.service),
          (what.error || target.error) && tr.app.errorShown(what.error || target.error),
          logs.trim() && `Logs:\n${logs.trim()}`,
        ]
          .filter(Boolean)
          .join("\n\n");
      },
    });
  }

  const openGeneral = sessionsOf(GENERAL).some((s) => !s.exited);
  const dayItems: SideItem[] = [
    { id: "overview", label: tr.app.overview, icon: <IconOverview size={16} />, active: !project && !screen, open: () => openProject(null) },
    {
      id: "digest",
      label: tr.common.dailyDigest,
      icon: <IconSun size={16} />,
      active: digestScreen,
      open: () => setScreen("digest"),
      badge: digestNeed > 0 ? { text: digestNeed, title: tr.app.itemsThatNeedYouAsOf } : undefined,
    },
    {
      id: "tasks",
      label: tr.app.tasks,
      icon: <IconTasks size={16} />,
      active: allTasks,
      open: () => setScreen("tasks"),
      badge: openTasksCount > 0 ? { text: openTasksCount, title: tr.app.openTasksCount(openTasksCount) } : undefined,
    },
    { id: "pr-inbox", label: tr.app.pullRequestsMenu, icon: <IconPullRequest size={16} />, active: prInbox, open: () => setScreen("pr-inbox") },
    {
      id: "org",
      label: tr.org.title,
      icon: <IconUsers size={16} />,
      active: orgScreen,
      open: () => setScreen("org"),
      badge: orgCount > 0 ? { text: orgCount, title: tr.inbox.menuCount(orgCount) } : undefined,
    },
  ];
  const toolItems: SideItem[] = [
    {
      id: "ai-hub",
      label: tr.common.aiHub,
      icon: <IconCpu size={16} />,
      active: aiHub,
      open: () => openAiHub("sessions"),
      badge: waitingAiCount > 0 ? { text: waitingAiCount, title: tr.app.sessionsWaitingForInput(waitingAiCount), warn: true } : undefined,
      live: activeAiList.length > 0 ? tr.app.activeAgents(activeAiList.length) : undefined,
    },
    {
      id: "terminals",
      label: tr.app.terminals,
      icon: <IconTerminal size={16} />,
      active: generalTerminals,
      open: () => setScreen("terminals"),
      live: openGeneral ? tr.app.openGeneralTerminals : undefined,
    },
    { id: "unified-logs", label: tr.app.unifiedLogs, icon: <IconLogs size={16} />, active: unifiedLogs, open: () => setScreen("unified-logs") },
    {
      id: "errors",
      label: tr.errors.title,
      icon: <IconAlert size={16} />,
      active: errorsScreen,
      open: () => setScreen("errors"),
      badge: errorCount > 0 ? { text: errorCount, title: tr.errors.menuCount(errorCount), warn: true } : undefined,
    },
    {
      id: "routines",
      label: tr.routines.title,
      icon: <IconCalendar size={16} />,
      active: routinesScreen,
      open: () => openRoutines(),
      badge: routineCount > 0 ? { text: routineCount, title: tr.routines.menuCount(routineCount), warn: true } : undefined,
    },
    {
      id: "servers",
      label: tr.common.servers,
      icon: <IconServer size={16} />,
      active: serversScreen,
      open: () => setScreen("servers"),
      badge: serversBlocked ? { text: tr.app.blocked, title: tr.app.connectionsBlockedDisconnectAll, warn: true } : undefined,
    },
    {
      id: "repos",
      label: tr.app.repositories,
      icon: <IconGitHub size={16} />,
      active: repos,
      open: () => setScreen("repos"),
      busy: cloneJob?.running ? tr.app.cloning : undefined,
    },
    { id: "snippets", label: tr.app.snippetsRunbooks, icon: <IconCode size={16} />, active: snippetsScreen, open: () => setScreen("snippets") },
    { id: "compare", label: tr.app.compareDbEnv, icon: <IconColumns size={16} />, open: () => setCompareOpen(true) },
    { id: "timesheet", label: "Timesheet", icon: <IconClock size={16} />, open: () => setTimesheetOpen(true) },
  ];
  const seen = new Set(visibleProjects.map((p) => p.id));
  const failing = healthChecks.filter((c) => seen.has(c.project_id) && healthResults[c.id] && !healthResults[c.id].ok);
  const outdated = visibleProjects.filter((p) => (updates[p.id]?.length ?? 0) > 0);
  const need = (id: string, on: unknown, icon: Attention["icon"], text: () => string, open: () => void, danger = false): Attention[] => (on ? [{ id, icon, text: text(), open, danger }] : []);
  /** O que espera a pessoa fora da Visão geral. Tudo já estava carregado para o menu. */
  const attention: Attention[] = [
    ...need("ai", waitingAiCount, <IconCpu size={14} />, () => tr.workspace.aiWaiting(waitingAiCount), () => openAiHub("sessions")),
    ...need("health", failing.length, <IconAlert size={14} />, () => (failing.length === 1 ? tr.workspace.routeDown(failing[0].label, names.current.get(failing[0].project_id) ?? "") : tr.workspace.routesDown(failing.length)), () => openProject(failing[0].project_id), true),
    ...visibleProjects.filter((p) => p.error).slice(0, 2).flatMap((p) => need(`error:${p.id}`, true, <IconAlert size={14} />, () => tr.workspace.projectError(p.name), () => openProject(p.id), true)),
    ...need("errors", errorCount, <IconAlert size={14} />, () => tr.errors.menuCount(errorCount), () => setScreen("errors")),
    ...need("routines", routineCount, <IconCalendar size={14} />, () => tr.routines.menuCount(routineCount), () => openRoutines()),
    ...need("digest", digestNeed, <IconSun size={14} />, () => tr.workspace.digestWaiting(digestNeed), () => setScreen("digest")),
    ...need("org", orgCount, <IconUsers size={14} />, () => tr.inbox.menuCount(orgCount), () => setScreen("org")),
    ...need("servers", serversBlocked, <IconServer size={14} />, () => tr.app.connectionsBlockedDisconnectAll, () => setScreen("servers")),
    ...need("updates", outdated.length, <IconRefresh size={14} />, () => (outdated.length === 1 ? tr.workspace.updatesPending(outdated[0].name) : tr.workspace.updatesPendingMany(outdated.length)), () => openProject(outdated[0].id)),
  ];
  const footItems: SideItem[] = [
    { id: "remote", label: tr.common.remoteAccess, icon: <IconZap size={16} />, open: () => setRemoteOpen(true) },
    { id: "settings", label: tr.common.appSettings, icon: <IconSettings size={16} />, active: settings, open: () => setScreen("settings") },
  ];

  return (
    <>
    {data && welcome.state === "open" && (
      <Welcome
        step={welcome.step}
        setStep={welcome.setStep}
        projects={data.projects}
        reload={() => reload(true)}
        leave={(to) => {
          welcome.pause();
          goFromWelcome(to);
        }}
        finish={(to) => {
          welcome.finish();
          if (to) goFromWelcome(to);
        }}
      />
    )}
    <div className={"layout" + (rail ? " railed" : "")} inert={welcome.state === "open"}>
      <nav className={rail ? "rail" : undefined} aria-label={tr.app.mainMenu}>
        <SideBrand rail={rail} setRail={setRail} />

        <div className="nav-group">
          <SideSearch rail={rail} openPalette={() => setPaletteOpen(true)} openSearch={() => setGlobalSearchOpen(true)} />
          {dayItems.map((i) => (
            <SideLink key={i.id} item={i} rail={rail} />
          ))}
        </div>

        <div className="side-mid">
          <SideTools items={toolItems} rail={rail} />
          <SideProjects
            projects={data?.projects ?? []}
            workspaces={workspaces}
            rail={rail}
            add={() => setAdding(true)}
            manage={() => setWorkspaceModalOpen(true)}
            active={(p) => p.id === project?.id}
            status={dot}
            updates={(p) => (updates[p.id]?.length ?? 0) > 0}
            terminals={(p) => sessionsOf(p.id).some((x) => !x.exited)}
            open={openProject}
          />
        </div>

        <div className="side-foot">
          {rail ? (
            footItems.map((i) => <SideLink key={i.id} item={i} rail />)
          ) : (
            <div className="side-foot-row">
              <SideLink item={footItems[1]} rail={false} />
              <button className="ghost icon-btn" title={footItems[0].label} aria-label={footItems[0].label} onClick={footItems[0].open}>
                {footItems[0].icon}
              </button>
            </div>
          )}
          <AppVersion rail={rail} expand={() => setRail(false)} openLanguage={() => setScreen("settings")} />
        </div>
      </nav>

      <main>
        <FullAccessBar onOpen={() => setRemoteOpen(true)} />
        <header className="topbar">
          <div className="topbar-title">
            <h1>
              {project
                ? project.name
                : digestScreen
                  ? tr.common.dailyDigest
                : allTasks
                  ? tr.app.allTasks
                  : prInbox
                    ? tr.app.pullRequestsMenu
                    : unifiedLogs
                      ? tr.app.unifiedLogs2
                      : errorsScreen
                        ? tr.errors.title
                      : routinesScreen
                        ? tr.routines.title
                      : serversScreen
                        ? tr.common.servers
                      : orgScreen
                        ? tr.org.title
                      : snippetsScreen
                        ? tr.app.snippetsRunbooks
                        : aiHub
                          ? tr.common.aiHub
                          : generalTerminals
                            ? tr.app.terminals
                            : settings
                              ? tr.common.appSettings
                              : repos
                                ? tr.app.repositories
                                : tr.app.overview}
            </h1>
            <div className="topbar-meta">
              {project ? (
                <>
                  <span className="meta-pill" title={project.path}>
                    <IconFolder size={12} />
                    {project.path}
                  </span>
                  <span className="meta-pill">{project.env}</span>
                  <select
                    aria-label={tr.app.projectWorkspace}
                    className="ws-select"
                    value={project.workspace || DEFAULT_WORKSPACE}
                    onChange={(e) => {
                      api
                        .setProjectWorkspace(project.id, e.target.value)
                        .then(() => reload(false))
                        .catch((err) => setError(String(err)));
                    }}
                  >
                    {(workspaces.length > 0 ? workspaces : [{ name: DEFAULT_WORKSPACE, color: "#39ff14" }]).map((ws) => (
                      <option key={ws.name} value={ws.name}>
                        {workspaceLabel(ws.name)}
                      </option>
                    ))}
                  </select>
                  {project.branch && (
                    <span className="meta-pill neon">
                      <IconGitBranch size={12} />
                      {project.branch}
                    </span>
                  )}
                </>
              ) : digestScreen ? (
                <span>{tr.app.whatNeedsYouNowAcrossAll}</span>
              ) : prInbox ? (
                <span>{tr.app.openPullRequestsAndMergeRequests}</span>
              ) : unifiedLogs ? (
                <span>{tr.app.realTimeTimelineCombiningMultipleServices}</span>
              ) : errorsScreen ? (
                <span>{tr.errors.subtitle}</span>
              ) : routinesScreen ? (
                <span>{tr.routines.subtitle}</span>
              ) : serversScreen ? (
                <span>{tr.app.onlineProjectsLogsAndStatusOver}</span>
              ) : orgScreen ? (
                <span>{tr.org.subtitle}</span>
              ) : snippetsScreen ? (
                <span>{tr.app.reusableParameterizedCommandsWithQuickLaunch}</span>
              ) : aiHub ? (
                <span>{tr.app.worktreeSessionsUsageCostsHistoryResume}</span>
              ) : generalTerminals ? (
                <span>{tr.app.systemTerminalsOutsideProjects}</span>
              ) : settings ? (
                <span>{tr.app.modelsLoginsKeysGithubGitlabAnd}</span>
              ) : repos ? (
                <span>{tr.app.githubAndGitlabSearchCloneAnd}</span>
              ) : allTasks ? (
                <span>{tr.app.combinedBoardForAllProjects}</span>
              ) : data ? (
                <span>
                  {dockerCount > 0 && total === 0
                    ? tr.workspace.nothingRunningOf(data.projects.length)
                    : dockerCount > 0
                    ? tr.app.ofPortsInUse({ total, dockerCount, upLabel, n: data.ports.length })
                    : tr.app.projectsNoneWithDocker(data.projects.length)}
                </span>
              ) : (
                <span>{tr.app.checkingDocker}</span>
              )}
            </div>
          </div>

          <div className="row">
            {store.running && (
              <button className="pause topbar-timer" title={`${tr.app.stopTheTimer}: ${store.running.title}`} onClick={() => store.change(api.stopTimer)}>
                <IconPause size={14} />
                <span className="mono">{clock(elapsed(store.running))}</span>
                <span className="ellipsis">{store.running.title}</span>
              </button>
            )}
            {/* Vale para a Visão geral: o menu mostra sempre todos os projetos. */}
            {!project && !screen && workspaces.length > 1 && hasProjects && (
              <select aria-label={tr.app.filterByWorkspace} className="ws-scope" value={activeWorkspace} onChange={(e) => setActiveWorkspace(e.target.value)}>
                <option value="all">{tr.app.allWorkspaces}</option>
                {workspaces.map((ws) => (
                  <option key={ws.name} value={ws.name}>
                    {workspaceLabel(ws.name)}
                  </option>
                ))}
              </select>
            )}
            {/* O resumo do dia tem o seu próprio Atualizar. */}
            {!digestScreen && (
              <button onClick={() => reload(true)}>
                <IconRefresh size={15} />
                {tr.common.refresh}
              </button>
            )}
            {project && (
              <button className={chatOpen ? "primary" : ""} onClick={() => setChatOpen((v) => !v)} title={tr.app.contextualAiChatForProject}>
                <IconSparkles size={14} />
                {tr.app.aiChat}
              </button>
            )}
            {project && <EditorButton projectId={project.id} onError={setError} />}
            {project && (
              <button title={tr.setup.hint} onClick={() => setSettingUp(project.id)}>
                {setupView(project.id)?.live ? <span className="spinner" aria-hidden="true" /> : <IconHammer size={14} />}
                {setupView(project.id)?.live ? tr.setup.running : tr.setup.title}
              </button>
            )}
            {project && usesDocker(project) && (
              <button
                className={level(project) === "off" ? "start" : "stop"}
                disabled={busy.has(project.id)}
                onClick={() => toggle(project)}
              >
                {level(project) === "off" ? <IconPlay size={14} /> : <IconStop size={14} />}
                {busy.has(project.id) ? tr.common.pleaseWait : level(project) === "off" ? tr.app.start2 : tr.app.stop2}
              </button>
            )}
            {project && (
              <button
                className="primary"
                disabled={busy.has(project.id)}
                title={usesDocker(project) ? undefined : tr.app.opensProjectsSavedCommandsInTerminals}
                onClick={() => act(project.id, () => start(project.id, null, true))}
              >
                <IconZap size={15} />
                {tr.app.startEnvironment2}
              </button>
            )}
          </div>
        </header>

        <div className="content">
          {welcome.state === "paused" && (
            <div className="banner info" role="status">
              <IconSun size={17} />
              <span className="grow">{tr.start.paused}</span>
              <button className="primary" onClick={welcome.resume}>{tr.start.resume}</button>
              <button className="ghost" onClick={welcome.finish}>{tr.start.stop}</button>
            </div>
          )}
          {error && (
            <div role="alert" className="banner danger">
              <IconAlert size={17} />
              <pre className="grow">{error}</pre>
              {project && failure.project === project.id && (
                <button onClick={() => explain(project, { error })}>
                  <IconSparkles size={14} />
                  {tr.common.explainWithAi}
                </button>
              )}
              <button className="ghost" onClick={() => setError("")}>
                <IconX size={14} />
                {tr.common.close}
              </button>
            </div>
          )}

          {pending && conflict && (
            <div role="alert" className="banner warning">
              <IconAlert size={17} />
              <div className="grow">
                {tr.app.portIsAlreadyInUseBy({ port: conflict.port, used_by: conflict.used_by, service: conflict.service })}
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
                {tr.app.usePort(conflict.suggested)}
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
                  {tr.app.stop3(conflict.used_by)}
                </button>
              )}
              <button className="ghost" onClick={() => setPending(null)}>
                {tr.common.cancel}
              </button>
            </div>
          )}

          {data && allTasks && (
            <Board
              projects={data.projects}
              store={store}
              onGit={() => reload(true)}
              addProject={() => setAdding(true)}
              openSettings={() => setScreen("settings")}
              onStartWithAi={startWithAi}
            />
          )}

          <Suspense fallback={<div className="row muted small" style={{ padding: 20 }}><span className="spinner" /><span>{tr.app.loadingScreen}</span></div>}>
            {data && aiHub && (
              <AiHub
                projects={data.projects}
                addProject={() => setAdding(true)}
                initialTab={aiHubTab}
                initialLaunch={aiLaunch}
                onConsumeInitialLaunch={() => setAiLaunch(null)}
                onFocusTerminal={(pid) => {
                  if (pid === GENERAL) return setScreen("terminals");
                  if (data.projects.some((p) => p.id === pid)) {
                    openProject(pid);
                    setTab("terminals");
                  }
                }}
                onOpenSettings={() => setScreen("settings")}
                onOpenPlanning={(project) => {
                  openProject(project);
                  setTab("plan");
                }}
                onOpenTask={(project, task) => {
                  setJump({ project, task });
                  setTab("tasks");
                  openProject(project);
                }}
              />
            )}

            {data && digestScreen && (
              <DigestScreen
                waiting={waitingItems}
                addProject={() => setAdding(true)}
                onOpen={openDigestItem}
                onNeed={setDigestNeed}
                onOpenStandup={() => setStandupOpen(true)}
                onOpenRemote={() => setRemoteOpen(true)}
                onOpenSettings={() => setScreen("settings")}
                onOpenErrors={() => setScreen("errors")}
                onOpenRoutine={openRoutines}
              />
            )}

            {data && routinesScreen && (
              <RoutinesScreen
                key={routinesHome.n}
                run={routinesHome.run}
                projects={data.projects}
                addProject={() => setAdding(true)}
                startWork={(launch) => openAiHub("sessions", launch)}
                tasksChanged={store.reload}
              />
            )}

            {data && errorsScreen && (
              <ErrorsScreen
                key={errorsHome}
                projects={data.projects}
                servers={servers}
                serversChanged={reloadServers}
                addProject={() => setAdding(true)}
                openLogs={(id) => {
                  openProject(id);
                  setTab("logs");
                }}
                openServer={(id) => {
                  setServerAt(id);
                  setScreen("servers");
                }}
                startWork={(launch) => openAiHub("sessions", launch)}
                explain={setExplaining}
              />
            )}

            {data && prInbox && (
              <PrInbox
                hasProjects={data.projects.length > 0}
                addProject={() => setAdding(true)}
                openRepos={() => setScreen("repos")}
                activeProjectIds={visibleProjects.filter((p) => running(p) > 0).map((p) => p.id)}
                onOpenProjectPrs={(pid) => {
                  openProject(pid);
                  setTab("prs");
                }}
                onStartWithAi={(launch) => openAiHub("sessions", launch)}
                onOpenSettings={() => openSettingsAt("github")}
              />
            )}

            {data && unifiedLogs && <UnifiedLogs projects={data.projects} addProject={() => setAdding(true)} />}

            {data && serversScreen && (
              <ServersScreen projects={data.projects} servers={servers} blocked={serversBlocked} changed={reloadServers} initial={serverAt} onInitialOpened={serverOpened} />
            )}

            {data && snippetsScreen && (
              <SnippetsScreen
                projects={data.projects}
                currentProjectId={selected}
                onExecuteSnippet={(s) => executeSnippet(s)}
                onChanged={reloadSnippets}
              />
            )}

            {generalTerminals && <GeneralTerminals />}

            {settings && (
              <AiSettings
                onImported={() => { reload(true); store.reload(); }}
                section={settingsAt}
                sectionShown={sectionShown}
                openWelcome={welcome.review}
              />
            )}
          </Suspense>

          {data && orgScreen && (
            <Suspense fallback={null}>
              <OrgScreen
                home={orgHome}
                projects={data.projects}
                openProject={(id) => {
                  setTab("containers");
                  openProject(id);
                }}
                setUp={setSettingUp}
                changed={() => reload(true)}
                startWithAi={(launch) => openAiHub("sessions", launch)}
                openSettings={() => setScreen("settings")}
                openServers={() => setScreen("servers")}
              />
            </Suspense>
          )}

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
            <Empty icon={<SheepLogo size={48} />} title={tr.common.noProjectsAdded} text={tr.app.addProjectFolderWithOrWithout}>
              <button className="primary" onClick={() => setAdding(true)}>
                <IconPlus size={15} />
                {tr.app.addTheFirstProject}
              </button>
              <button onClick={() => setScreen("repos")}>
                <IconGitHub size={15} />
                {tr.app.cloneFromGithub}
              </button>
              <button className="ghost" onClick={welcome.review}>{tr.start.reviewWelcome}</button>
            </Empty>
          )}

          {visibleSnapshot && !screen && !project && data && data.projects.length > 0 && (
            <>
              <OverviewCockpit
                projects={visibleProjects}
                tasks={store.tasks}
                attention={attention}
                ai={{ open: activeAiList.length, waiting: waitingAiCount }}
                onOpenTasks={() => setScreen("tasks")}
                onOpenTask={(task) => {
                  setJump({ project: task.project_id, task: task.id });
                  setTab("tasks");
                  openProject(task.project_id);
                }}
                onOpenProject={openProject}
                onStartTimer={(taskId) => store.change(() => api.startTimer(taskId))}
                onStopTimer={() => store.change(api.stopTimer)}
                onOpenStandup={() => setStandupOpen(true)}
                onOpenTimesheet={() => setTimesheetOpen(true)}
                onOpenAi={(tab) => openAiHub(tab)}
              />
              <div className="section-block">
                <div className="section-head">
                  <div className="section-title">
                    <h2>{tr.app.projects}</h2>
                    <span className="section-count">{visibleProjects.length}</span>
                    <RunningNow projects={visibleProjects} stats={stats} statsHistory={statsHistory} />
                  </div>
                  <button className="ghost" onClick={() => setCompareOpen(true)}>
                    <IconColumns size={14} />
                    {tr.app.compareDbEnv2}
                  </button>
                  <button className="ghost" onClick={() => setCleanupOpen(true)}>
                    <IconArchive size={14} />
                    {tr.common.dockerCleanup}
                  </button>
                  <button onClick={() => setAdding(true)}>
                    <IconPlus size={14} />
                    {tr.app.newProject}
                  </button>
                </div>
                <Profiles projects={data.projects} busy={activating} activate={activate} onError={setError} />
                <Overview
                  data={visibleSnapshot}
                  stats={stats}
                  healthChecks={healthChecks}
                  healthResults={healthResults}
                  busy={busy}
                  toggle={toggle}
                  openProject={openProject}
                  updates={(p) => (updates[p.id]?.length ?? 0) > 0}
                  stoppingPorts={stoppingPorts}
                  stopPort={stopPort}
                  editPort={(p, port, current) => setEditingPort({ projectId: p.id, projectName: p.name, port, current })}
                  tunnels={tunnels}
                  onOpenTunnel={(port, projectId) => setTunneling({ port, projectId })}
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
              jump={jump?.project === project.id ? jump : null}
              jumped={() => setJump(null)}
              stats={stats}
              statsHistory={statsHistory}
              healthResults={healthResults}
              onHealthRefresh={onHealthRefresh}
              busy={busy.has(project.id)}
              tab={tab}
              setTab={setTab}
              openSettings={() => setScreen("settings")}
              onFixCiWithAi={(launch) => openAiHub("sessions", launch)}
              onStartWithAi={startWithAi}
              projects={data!.projects}
              servers={servers.filter((s) => s.project_ids.includes(project.id))}
              serversBlocked={serversBlocked}
              serversChanged={reloadServers}
              openServers={() => setScreen("servers")}
              store={store}
              reload={() => reload(true)}
              up={(service) => up(project.id, service)}
              stop={(service) => act(project.id, () => api.stopService(project.id, service))}
              restart={(service) => act(project.id, () => api.restartService(project.id, service))}
              rebuild={(service) => act(project.id, () => api.rebuildService(project.id, service))}
              editPort={(port, current) => setEditingPort({ projectId: project.id, projectName: project.name, port, current })}
              tunnels={tunnels}
              onOpenTunnel={(port) => setTunneling({ port, projectId: project.id })}
              onOpenFiles={(service) => setBrowsingFiles({ projectId: project.id, service })}
              resetPorts={() => act(project.id, () => api.resetPorts(project.id))}
              applyEnv={() => up(project.id, null)}
              explain={(what) => explain(project, what)}
              audit={() => setAuditingProject(project)}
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

      {taskLaunching && data && (
        <Suspense fallback={null}>
          <TaskStart
            launch={taskLaunching}
            projects={data.projects}
            counting={store.running && store.running.id !== taskLaunching.taskId ? store.running.title : undefined}
            close={() => setTaskLaunching(null)}
            openWork={(id) => {
              setTaskLaunching(null);
              openAiHub("sessions", { projectId: taskLaunching.projectId, open: id });
            }}
            openPlanning={(id) => {
              setTaskLaunching(null);
              openProject(id);
              setTab("plan");
            }}
            talking={() => {
              setTaskLaunching(null);
              void store.reload();
              void reload(true);
            }}
            started={(id) => {
              setTaskLaunching(null);
              void store.reload();
              // A branch do projeto pode ter mudado.
              void reload(true);
              openProject(id);
              setTab("terminals");
            }}
          />
        </Suspense>
      )}

      {talking && (
        <Suspense fallback={null}>
          <WorkTalk
            key={talking}
            id={talking}
            close={() => openTalk(null)}
            openWork={(s) => {
              openTalk(null);
              openAiHub("sessions", { projectId: s.project_id, open: s.id });
            }}
            goTerminals={(id) => {
              openTalk(null);
              openProject(id);
              setTab("terminals");
            }}
          />
        </Suspense>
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

      {paletteOpen && <CommandPalette actions={paletteActions} close={() => setPaletteOpen(false)} />}

      <Suspense fallback={null}>
        {activeSnippet && (
          <RunSnippetModal
            snippet={activeSnippet}
            projects={data?.projects ?? []}
            defaultProjectId={project?.id ?? null}
            onRun={(s, finalCmd, pid) => {
              setActiveSnippet(null);
              executeSnippet(s, finalCmd, pid);
            }}
            close={() => setActiveSnippet(null)}
          />
        )}

        {globalSearchOpen && (
          <GlobalSearchModal
            projects={data?.projects ?? []}
            currentProjectId={project?.id ?? null}
            onSelectProject={(pid) => openProject(pid)}
            close={() => setGlobalSearchOpen(false)}
          />
        )}

        {cleanupOpen && <DockerCleanup close={() => setCleanupOpen(false)} changed={() => reload(true)} />}

        {standupOpen && <StandupModal close={() => setStandupOpen(false)} openSettings={() => setScreen("settings")} />}

        <ComposeProgress projects={data?.projects ?? []} />

        {remoteOpen && <RemoteModal projects={data?.projects ?? []} onClose={() => setRemoteOpen(false)} />}

        {compareOpen && (
          <CompareModal
            projects={data?.projects ?? []}
            currentProjectId={project?.id ?? null}
            onClose={() => setCompareOpen(false)}
          />
        )}

        {timesheetOpen && (
          <TimesheetModal
            projects={data?.projects ?? []}
            currentProjectId={project?.id ?? null}
            openTasks={() => {
              setTimesheetOpen(false);
              setScreen("tasks");
            }}
            onClose={() => setTimesheetOpen(false)}
          />
        )}

        {(data?.projects ?? []).filter((p) => p.id === settingUp).map((p) => (
          <SetupDialog
            key={p.id}
            project={p}
            close={() => setSettingUp(null)}
            explain={setExplaining}
            goTerminals={() => {
              setSettingUp(null);
              openProject(p.id);
              setTab("terminals");
            }}
            openTerminal={() => {
              openTerminal({ projectId: p.id, title: shellName(p), shell: "default" });
              setSettingUp(null);
              openProject(p.id);
              setTab("terminals");
            }}
          />
        ))}

        {/* Depois do preparo, que pode estar aberto por baixo. */}
        {explaining && (
          <Explain request={explaining} openSettings={() => { setSettingUp(null); setScreen("settings"); }} close={() => setExplaining(null)} />
        )}

        {auditingProject && (
          <AuditModal
            projectId={auditingProject.id}
            projectName={auditingProject.name}
            close={() => setAuditingProject(null)}
            onFixCommand={(command) => {
              openTerminal({ projectId: auditingProject.id, title: command, shell: "default", command });
              setTab("terminals");
            }}
          />
        )}

        {tunneling && (
          <TunnelModal
            port={tunneling.port}
            projectId={tunneling.projectId}
            currentTunnel={tunnels[tunneling.port]}
            close={() => setTunneling(null)}
            changed={refreshTunnels}
          />
        )}

        {browsingFiles && (
          <ContainerFilesModal
            projectId={browsingFiles.projectId}
            service={browsingFiles.service}
            close={() => setBrowsingFiles(null)}
          />
        )}

        {project && chatOpen && (
          <ProjectChatDrawer
            projectId={project.id}
            projectName={project.name}
            branch={project.branch}
            close={() => setChatOpen(false)}
            openSettings={() => {
              setChatOpen(false);
              setScreen("settings");
            }}
          />
        )}
      </Suspense>

      {editingPort && (
        <PortLabelModal
          projectId={editingPort.projectId}
          projectName={editingPort.projectName}
          port={editingPort.port}
          current={editingPort.current}
          close={() => setEditingPort(null)}
          saved={() => {
            setEditingPort(null);
            reload(true);
          }}
        />
      )}

      {workspaceModalOpen && (
        <WorkspaceManagerModal
          workspaces={workspaces}
          close={() => setWorkspaceModalOpen(false)}
          changed={() => {
            reloadWorkspaces();
            reload(false);
          }}
        />
      )}

      <ToastStack />
    </div>
    </>
  );
}

/** O que está no ar agora, ao lado do título dos projetos. Parado, não mostra zeros. */
function RunningNow({ projects, stats, statsHistory }: { projects: Project[]; stats: Record<string, ServiceStat>; statsHistory: Record<string, { cpu: number[] }> }) {
  const up = projects.filter((p) => running(p) > 0);
  if (!up.length) return <span className="running-now">{tr.workspace.nothingRunning}</span>;
  const keys = new Set(up.flatMap((p) => p.services.map((s) => `${p.id}:${s.name}`)));
  const pick = <T,>(all: Record<string, T>) => Object.fromEntries(Object.entries(all).filter(([key]) => keys.has(key)));
  const use = usage(pick(stats), pick(statsHistory));
  return (
    <span className="running-now">
      <span className="dot on" />
      {tr.workspace.runningSummary(up.length, up.reduce((sum, p) => sum + running(p), 0))}
      {use.measured && <span className="mono">{tr.workspace.cpuAndMemory(use.cpu, use.memory)}</span>}
      {use.series.length > 1 && <Sparkline values={use.series} max={Math.max(100, ...use.series)} width={72} height={18} label={tr.workspace.aggregateCpuSeries} />}
    </span>
  );
}

function Overview(props: {
  data: Snapshot;
  stats: Record<string, ServiceStat>;
  healthChecks: HealthCheck[];
  healthResults: Record<number, HealthResult>;
  busy: Set<number>;
  toggle: (p: Project) => void;
  openProject: (id: number) => void;
  updates: (p: Project) => boolean;
  stoppingPorts: Set<string>;
  stopPort: (row: PortRow) => void;
  editPort: (p: Project, port: number, current?: PortLabel) => void;
  tunnels: Record<number, ActiveTunnel>;
  onOpenTunnel: (port: number, projectId: number | null) => void;
}) {
  const portIndex = new Map<number, { project: Project; label?: PortLabel }>();
  for (const p of props.data.projects) {
    for (const s of p.services.filter((x) => x.state === "running")) {
      for (const port of s.ports) {
        portIndex.set(port, { project: p, label: p.port_labels.find((l) => l.port === port) });
      }
    }
  }

  /** Resumo dos healthchecks HTTP do projeto (com ou sem Docker). */
  const healthPill = (p: Project) => {
    const checks = props.healthChecks.filter((c) => c.project_id === p.id);
    if (!checks.length) return null;
    const tested = checks.map((c) => props.healthResults[c.id]).filter(Boolean);
    const failed = tested.filter((r) => !r.ok).length;
    const allOk = tested.length === checks.length && failed === 0;
    return (
      <span className={"pill " + (failed > 0 ? "err-pill" : allOk ? "ok-pill" : "")}>
        HTTP: {failed > 0 ? tr.app.failures(failed) : tested.length ? `${tested.length}/${checks.length} OK` : tr.app.routes(checks.length)}
      </span>
    );
  };

  // O que está no ar vem primeiro; o resto fica na ordem de sempre.
  const ordered = [...props.data.projects].sort((a, b) => Number(running(b) > 0) - Number(running(a) > 0));

  return (
    <>
      <ul className="proj-list">
        {ordered.map((p) => {
          const st = level(p);
          const docker = usesDocker(p);
          const ports = p.services.filter((s) => s.state === "running").flatMap((s) => s.ports);
          const use = usage(Object.fromEntries(p.services.flatMap((s) => (props.stats[`${p.id}:${s.name}`] ? [[s.name, props.stats[`${p.id}:${s.name}`]]] : []))), {});
          const health = healthPill(p);
          return (
            <li key={p.id} className={"proj-row" + (docker && st !== "off" ? " up" : "")}>
              <div className="proj-name">
                <span className={"dot " + dot(p)} />
                <div className="proj-name-text">
                  <span className="proj-title">
                    <button type="button" className="proj-open ellipsis" title={p.path} onClick={() => props.openProject(p.id)}>
                      {p.name}
                    </button>
                    {props.updates(p) && (
                      <span className="side-mark warn" title={tr.app.thereArePendingUpdates}>
                        <IconRefresh size={12} />
                      </span>
                    )}
                    {sessionsOf(p.id).some((x) => !x.exited) && (
                      <span className="side-mark" title={tr.app.openTerminals}>
                        <IconTerminal size={12} />
                      </span>
                    )}
                  </span>
                  <span className="proj-branch mono ellipsis" title={p.branch ?? undefined}>
                    <IconGitBranch size={11} /> {p.branch ?? tr.app.noGit}
                  </span>
                </div>
              </div>

              <div className="proj-state">
                {!docker ? (
                  <span title={tr.app.thisProjectDoesNotUseDocker}>{tr.app.noDocker}</span>
                ) : st === "off" ? (
                  tr.app.stopped
                ) : (
                  <>
                    <span className={st === "partial" ? "warn" : "proj-on"}>{st === "partial" ? tr.app.partial : tr.app.running}</span>
                    <span className="mono">{tr.workspace.containersUp(running(p), p.services.length)}</span>
                  </>
                )}
              </div>

              <div className="proj-usage mono">{use.measured && tr.workspace.cpuAndMemory(use.cpu, use.memory)}</div>

              <div className="proj-ports">
                {ports.map((port, i) => {
                  const lbl = p.port_labels.find((l) => l.port === port);
                  const url = portUrl(port, lbl);
                  const tun = props.tunnels[port];
                  return (
                    <span key={i} className="proj-port">
                      <button type="button" className="port-chip" title={tr.app.openInTheBrowser(url)} onClick={() => openUrl(url)}>
                        {lbl ? `${lbl.label} :${port}` : `:${port}`}
                        <IconExternalLink size={11} />
                      </button>
                      <button
                        type="button"
                        className={tun ? "tunnel-pill" : "ghost icon-btn"}
                        title={tun ? tr.app.tunnelActive(tun.public_url) : tr.app.exposePortThroughPublicTunnel(port)}
                        aria-label={tun ? tr.app.tunnelActive(tun.public_url) : tr.app.exposePortThroughPublicTunnel(port)}
                        onClick={() => props.onOpenTunnel(port, p.id)}
                      >
                        <IconGlobe size={11} />
                        {tun && <span>Online</span>}
                      </button>
                    </span>
                  );
                })}
                {health}
                {p.error && <span className="error small wrap">{p.error.split("\n")[0]}</span>}
              </div>

              <div className="proj-actions">
                {docker && (
                  <button disabled={props.busy.has(p.id)} onClick={() => props.toggle(p)}>
                    {st === "off" ? <IconPlay size={13} /> : <IconStop size={13} />}
                    {props.busy.has(p.id) ? tr.common.pleaseWait : st === "off" ? tr.app.start2 : tr.app.stop2}
                  </button>
                )}
                <button className="ghost icon-btn" title={tr.workspace.openProject2(p.name)} aria-label={tr.workspace.openProject2(p.name)} onClick={() => props.openProject(p.id)}>
                  <IconChevronRight size={14} />
                </button>
              </div>
            </li>
          );
        })}
      </ul>
      <Ports
        rows={props.data.ports}
        stopping={props.stoppingPorts}
        stop={props.stopPort}
        portIndex={portIndex}
        editPort={props.editPort}
        tunnels={props.tunnels}
        onOpenTunnel={props.onOpenTunnel}
      />
    </>
  );
}

function Ports({
  rows,
  stopping,
  stop,
  portIndex,
  editPort,
  tunnels,
  onOpenTunnel,
}: {
  rows: PortRow[];
  stopping: Set<string>;
  stop: (row: PortRow) => void;
  portIndex: Map<number, { project: Project; label?: PortLabel }>;
  editPort: (p: Project, port: number, current?: PortLabel) => void;
  tunnels: Record<number, ActiveTunnel>;
  onOpenTunnel: (port: number, projectId: number | null) => void;
}) {
  if (!rows.length) return null;
  return (
    <div className="section-block">
      <div className="section-head">
        <div className="section-title">
          <IconPlug size={17} />
          <h2>{tr.app.portsInUse}</h2>
          <span className="section-count">{rows.length}</span>
        </div>
      </div>
      <table>
        <thead>
          <tr>
            <th scope="col">{tr.common.port2}</th>
            <th scope="col">{tr.common.project}</th>
            <th scope="col">{tr.common.service}</th>
            <th scope="col">{tr.app.action}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r, i) => {
            const busy = stopping.has(r.container_id);
            const match = portIndex.get(r.port);
            const url = portUrl(r.port, match?.label);
            return (
              <tr key={i}>
                <th scope="row">
                  <div className="row">
                    <button type="button" className="port-chip" title={tr.app.open(url)} onClick={() => openUrl(url)}>
                      {match?.label ? `${match.label} · :${r.port}` : `localhost:${r.port}`}
                      <IconExternalLink size={11} />
                    </button>
                    <button
                      type="button"
                      className={tunnels[r.port] ? "tunnel-pill" : "ghost icon-btn"}
                      title={tunnels[r.port] ? tr.app.tunnelActive(tunnels[r.port].public_url) : tr.app.exposePortThroughPublicTunnel(r.port)}
                      onClick={() => onOpenTunnel(r.port, match?.project.id ?? null)}
                    >
                      <IconGlobe size={12} />
                      {tunnels[r.port] && <span>{tr.app.tunnel}</span>}
                    </button>
                    {match && (
                      <button
                        type="button"
                        className="ghost icon-btn"
                        title={tr.app.setPortsNicknameAndPath}
                        onClick={() => editPort(match.project, r.port, match.label)}
                      >
                        <IconTag size={12} />
                      </button>
                    )}
                  </div>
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
                    title={tr.app.stopContainer(r.container_name || r.service)}
                    onClick={() => stop(r)}
                  >
                    <IconStop size={13} />
                    {busy ? tr.common.stopping : tr.app.stop2}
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
  /** PR ou tarefa a abrir ao entrar (atalho do resumo do dia). */
  jump: { pull?: number; task?: number } | null;
  jumped: () => void;
  stats: Record<string, ServiceStat>;
  statsHistory: Record<string, { cpu: number[]; memPct: number[] }>;
  healthResults: Record<number, HealthResult>;
  onHealthRefresh: (list: HealthResult[]) => void;
  busy: boolean;
  tab: Tab;
  setTab: (tab: Tab) => void;
  openSettings: () => void;
  onFixCiWithAi: (launch: InitialLaunch) => void;
  onStartWithAi: (launch: InitialLaunch) => void;
  projects: Project[];
  /** Servidores associados a este projeto (aba Online). */
  servers: Server[];
  serversBlocked: boolean;
  serversChanged: () => void;
  openServers: () => void;
  store: ReturnType<typeof useTasks>;
  reload: () => void;
  up: (service: string) => void;
  stop: (service: string) => void;
  restart: (service: string) => void;
  rebuild: (service: string) => void;
  editPort: (port: number, current?: PortLabel) => void;
  tunnels: Record<number, ActiveTunnel>;
  onOpenTunnel: (port: number) => void;
  onOpenFiles: (service: string) => void;
  resetPorts: () => void;
  /** Recria o que mudou depois de editar o .env. */
  applyEnv: () => void;
  explain: (what: { service?: string; error?: string; logs?: string }) => void;
  audit: () => void;
  remove: () => void;
}) {
  const p = props.project;
  const [logService, setLogService] = useState("");
  const [confirming, setConfirming] = useState(false);
  const envStore = useEnv(p.id, p.error);
  const databases = useDbServices(p.id, p.error);
  const infra = useInfraOverview(p.id, p.error);
  const hasInfra = infra.redis.length > 0 || infra.mail.length > 0 || infra.queues_available.length > 0;
  const [envFile, setEnvFile] = useState<string | null>(null);
  const termCount = sessionsOf(p.id).length;
  const pendingTasks = props.store.tasks.filter((t) => t.project_id === p.id && t.status < 3).length;
  const docker = usesDocker(p);
  // Sem compose, as abas de container somem e a aba aberta passa a ser a primeira útil.
  const hidden =
    (!docker && (DOCKER_TABS.includes(props.tab) || (props.tab === "db" && databases.length === 0))) ||
    (props.tab === "online" && props.servers.length === 0);
  const tab: Tab = hidden ? (p.branch ? "git" : "terminals") : props.tab;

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
            {tr.common.explainWithAi}
          </button>
        </div>
      )}

      <div className="tabs">
        {docker && (
          <button className={tab === "containers" ? "active" : ""} onClick={() => props.setTab("containers")}>
            <IconBox size={15} />
            Containers
            <span className="tab-count">
              {running(p)}/{p.services.length}
            </span>
          </button>
        )}
        {docker && (
          <button className={tab === "logs" ? "active" : ""} onClick={() => props.setTab("logs")}>
            <IconLogs size={15} />
            Logs
          </button>
        )}
        {databases.length > 0 && (
          <button className={tab === "db" ? "active" : ""} onClick={() => props.setTab("db")}>
            <IconDatabase size={15} />
            {tr.common.database}
          </button>
        )}
        {docker && hasInfra && (
          <button className={tab === "infra" ? "active" : ""} onClick={() => props.setTab("infra")}>
            <IconLayers size={15} />
            Infra
          </button>
        )}
        <button className={tab === "env" ? "active" : ""} onClick={() => props.setTab("env")}>
          <IconEnv size={15} />
          .env{hasEnvDraft(p.id) ? " •" : ""}
        </button>
        <button className={tab === "http" ? "active" : ""} onClick={() => props.setTab("http")}>
          <IconGlobe size={15} />
          HTTP
        </button>
        <button className={tab === "tests" ? "active" : ""} onClick={() => props.setTab("tests")}>
          <IconCheck size={15} />
          {tr.common.tests}
        </button>
        <button className={tab === "terminals" ? "active" : ""} onClick={() => props.setTab("terminals")}>
          <IconTerminal size={15} />
          {tr.app.terminals}
          {termCount > 0 && <span className="tab-count">{termCount}</span>}
        </button>
        <button className={tab === "git" ? "active" : ""} onClick={() => props.setTab("git")}>
          <IconGitBranch size={15} />
          Git
        </button>
        <button className={tab === "prs" ? "active" : ""} onClick={() => props.setTab("prs")}>
          <IconPullRequest size={15} />
          Pull Requests
        </button>
        <button className={tab === "tasks" ? "active" : ""} onClick={() => props.setTab("tasks")}>
          <IconTasks size={15} />
          {tr.app.tasks}
          {pendingTasks > 0 && <span className="tab-count">{pendingTasks}</span>}
        </button>
        <button className={tab === "plan" ? "active" : ""} onClick={() => props.setTab("plan")}>
          <IconColumns size={15} />
          {tr.harness.tab}
        </button>
        {props.servers.length > 0 && (
          <button
            className={(tab === "online" ? "active " : "") + (props.servers.some((s) => s.environment === "producao") ? "tab-prod" : "")}
            onClick={() => props.setTab("online")}
          >
            <IconServer size={15} />
            Online
            {props.servers.some((s) => s.environment === "producao") && <span className="tab-count prod">PROD</span>}
          </button>
        )}
        {!docker && (
          <span
            className="tabs-note muted small"
            title={tr.app.thereIsNoComposeYamlOr}
          >
            <IconBox size={13} />
            {tr.app.thisProjectDoesNotUseDocker2}
          </span>
        )}
      </div>

      {docker && tab === "logs" && (
        <Logs
          projectId={p.id}
          services={p.services.map((s) => s.name)}
          service={logService}
          select={setLogService}
          running={running(p)}
          explain={(logs) => props.explain({ service: logService || undefined, logs })}
        />
      )}

      {tab === "db" && databases.length > 0 && (
        <DatabaseTab
          projectId={p.id}
          branch={p.branch}
          databases={databases}
          services={p.services}
          start={props.up}
          console={(service, command) => {
            openTerminal({ projectId: p.id, title: tr.app.database(service), shell: "container", service, command });
            props.setTab("terminals");
          }}
          runCommand={(title, shell, service, command) => {
            openTerminal({ projectId: p.id, title, shell, service, command });
            props.setTab("terminals");
          }}
        />
      )}

      {docker && tab === "infra" && hasInfra && (
        <InfraTab projectId={p.id} overview={infra} services={p.services} startService={props.up} />
      )}

      {tab === "env" && (
        <EnvTab
          projectId={p.id}
          store={envStore}
          initial={envFile}
          running={running(p) > 0}
          changed={props.reload}
          apply={props.applyEnv}
        />
      )}

      <Suspense fallback={<div className="row muted small" style={{ padding: 16 }}><span className="spinner" /><span>{tr.app.loadingTab}</span></div>}>
        {tab === "http" && (
          <HttpClient
            projectId={p.id}
            suggestedPorts={p.services.flatMap((s) =>
              s.ports.map((port) => {
                const lbl = p.port_labels.find((l) => l.port === port);
                return { port, label: lbl?.label || s.name, path: lbl?.path };
              }),
            )}
            onOpenTunnel={props.onOpenTunnel}
          />
        )}
        {/* Sem a aba Containers, os healthchecks HTTP ficam junto do cliente HTTP. */}
        {!docker && tab === "http" && (
          <HealthChecks projectId={p.id} suggestedPorts={[]} results={props.healthResults} onRefresh={props.onHealthRefresh} />
        )}

        {tab === "tests" && <TestRunnerTab project={p} openSettings={props.openSettings} />}

        {tab === "plan" && <PlanningTab key={p.id} project={p.id} goTerminals={() => props.setTab("terminals")} goGit={() => props.setTab("git")} openWork={(id) => props.onStartWithAi({ projectId: p.id, open: id })} />}

        {tab === "prs" && (
          <PullRequests
            project={p}
            initialPull={props.jump?.pull}
            onInitialOpened={props.jumped}
            openSettings={props.openSettings}
            tasksChanged={props.store.reload}
            onFixCiWithAi={props.onFixCiWithAi}
          />
        )}

        {tab === "git" && (
          <GitTab
            project={p}
            openSettings={props.openSettings}
            openTerminal={() => {
              openTerminal({ projectId: p.id, title: shellName(p), shell: "default" });
              props.setTab("terminals");
            }}
          />
        )}
      </Suspense>

      {tab === "terminals" && <TerminalsTab project={p} />}

      {tab === "online" && props.servers.length > 0 && (
        <Suspense fallback={<div className="row muted small" style={{ padding: 16 }}><span className="spinner" /><span>{tr.app.loadingTab}</span></div>}>
          <OnlinePanel
            servers={props.servers}
            projectId={p.id}
            blocked={props.serversBlocked}
            changed={props.serversChanged}
            onEdit={() => props.openServers()}
            onCreateTask={async (projectId, title, notes) => {
              await api.addTask(projectId, title, notes);
              await props.store.reload();
            }}
            onFixLocally={(projectId, prompt) => props.onFixCiWithAi({ projectId, prompt, branch: `${tr.app.fixInvestigation}-${Date.now().toString(36)}` })}
          />
        </Suspense>
      )}

      {tab === "tasks" && (
        <Board
          projects={props.projects}
          project={p}
          initialTask={props.jump?.task}
          onInitialOpened={props.jumped}
          store={props.store}
          onGit={props.reload}
          openSettings={props.openSettings}
          onStartWithAi={props.onStartWithAi}
        />
      )}

      {docker && tab === "containers" && (
        <>
          <div className="list">
            {p.services.map((s) => {
              const on = s.state === "running";
              const restarting = s.state === "restarting";
              const key = `${p.id}:${s.name}`;
              const stat = props.stats[key];
              const hist = props.statsHistory[key];
              const restarts = s.restarts ?? 0;
              return (
                <div key={s.name} className="service">
                  <span className={"dot " + (on ? "on" : restarting ? "partial" : "off")} />
                  <div className="grow keep-text">
                    <div className="row">
                      <strong>{s.name}</strong>
                      {stat && (
                        <span className="metric-pill">
                          <IconCpu size={11} className="ok" />
                          {stat.cpu} · {stat.mem.split(" / ")[0]}
                        </span>
                      )}
                      {hist && hist.cpu.length >= 2 && (
                        <Sparkline values={hist.cpu} max={100} warnAt={75} width={68} height={20} label={`CPU ${s.name}`} />
                      )}
                      {hist && hist.memPct.length >= 2 && (
                        <Sparkline values={hist.memPct} max={100} warnAt={80} width={68} height={20} label={`RAM ${s.name}`} />
                      )}
                      {s.oom_killed && <span className="pill err-pill">OOMKilled</span>}
                      {restarts > 0 && <span className="pill badge-warn">Restart ×{restarts}</span>}
                    </div>
                    <div className="mono muted small">{s.image}</div>
                  </div>
                <span className={"status-badge " + (on ? "on" : restarting ? "partial" : "")}>
                  {on ? tr.common.running3 : restarting ? tr.app.restarting : tr.app.stopped}
                </span>
                {(s.state === "exited" || restarting || s.state === "dead") && (
                  <button title={tr.app.analyzeWhyThisServiceWentDown} onClick={() => props.explain({ service: s.name })}>
                    <IconSparkles size={14} />
                    {tr.common.explainWithAi}
                  </button>
                )}
                <div className="row ports">
                  {s.ports.length ? (
                    s.ports.map((x, idx) => {
                      const lbl = p.port_labels.find((l) => l.port === x);
                      const url = portUrl(x, lbl);
                      return (
                        <div key={idx} className="row" style={{ gap: "4px" }}>
                          {on ? (
                            <button
                              type="button"
                              className="port-chip"
                              title={tr.app.openInTheBrowser(url)}
                              onClick={() => openUrl(url)}
                            >
                              {lbl ? `${lbl.label} :${x}` : `localhost:${x}`}
                              <IconExternalLink size={11} />
                            </button>
                          ) : (
                            <span className="chip mono">{lbl ? `${lbl.label} :${x}` : `localhost:${x}`}</span>
                          )}
                          <button
                            type="button"
                            className={props.tunnels[x] ? "tunnel-pill" : "ghost icon-btn"}
                            title={props.tunnels[x] ? tr.app.tunnelActive(props.tunnels[x].public_url) : tr.app.exposePortThroughPublicTunnel2(x)}
                            onClick={() => props.onOpenTunnel(x)}
                          >
                            <IconGlobe size={12} />
                            {props.tunnels[x] && <span>{tr.app.tunnel}</span>}
                          </button>
                          <button
                            type="button"
                            className="ghost icon-btn"
                            title={tr.app.setThisPortsNicknamePath}
                            onClick={() => props.editPort(x, lbl)}
                          >
                            <IconTag size={12} />
                          </button>
                        </div>
                      );
                    })
                  ) : (
                    <span className="muted small mono">{tr.app.internal}</span>
                  )}
                </div>
                <button
                  disabled={!on}
                  title={on ? tr.app.browseFilesInsideContainer : tr.app.startServiceToBrowseItsFiles}
                  onClick={() => props.onOpenFiles(s.name)}
                >
                  <IconFolder size={14} />
                  {tr.common.files2}
                </button>
                <button
                  disabled={!on}
                  title={on ? tr.app.openTerminalInsideContainer : tr.app.startServiceToOpenTerminal}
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
                {on && (
                  <button disabled={props.busy} title={tr.app.restartService} onClick={() => props.restart(s.name)}>
                    <IconRefresh size={13} />
                  </button>
                )}
                <button disabled={props.busy} title={tr.app.rebuildImageAndRecreateService} onClick={() => props.rebuild(s.name)}>
                  <IconHammer size={13} />
                </button>
                <button
                  className={on ? "stop" : "start"}
                  disabled={props.busy}
                  onClick={() => (on ? props.stop(s.name) : props.up(s.name))}
                >
                  {on ? <IconStop size={14} /> : <IconPlay size={14} />}
                  {on ? tr.common.stop : tr.common.start}
                </button>
              </div>
            );
          })}
          </div>
          <HealthChecks
            projectId={p.id}
            suggestedPorts={p.services.flatMap((s) =>
              s.ports.map((port) => ({
                port,
                label: p.port_labels.find((l) => l.port === port)?.label || s.name,
              })),
            )}
            results={props.healthResults}
            onRefresh={props.onHealthRefresh}
          />
          <Suspense fallback={null}>
            <DockerResources projectId={p.id} signal={running(p)} />
          </Suspense>
        </>
      )}

      <div className="project-footer">
        <button type="button" onClick={props.audit}>
          <IconShield size={14} />
          {tr.app.auditDependencies}
        </button>
        {p.has_overrides && (
          <button onClick={props.resetPorts}>
            <IconRotateCcw size={14} />
            {tr.app.restoreOriginalPorts}
          </button>
        )}
        <span className="grow" />
        {confirming ? (
          <>
            <span className="muted small">
              {tr.app.removeFromSheepdesk} {docker ? tr.app.folderAndContainersAreNotChanged : tr.app.folderIsNotChanged}{tr.app.butItsTasksAndLoggedTime}
            </span>
            <button className="stop" onClick={props.remove}>
              <IconTrash size={14} />
              {tr.common.remove}
            </button>
            <button onClick={() => setConfirming(false)}>{tr.common.cancel}</button>
          </>
        ) : (
          <button className="ghost" onClick={() => setConfirming(true)}>
            <IconTrash size={14} />
            {tr.app.removeProject}
          </button>
        )}
      </div>
    </>
  );
}

function PortLabelModal({
  projectId,
  projectName,
  port,
  current,
  close,
  saved,
}: {
  projectId: number;
  projectName: string;
  port: number;
  current?: PortLabel;
  close: () => void;
  saved: () => void;
}) {
  const [label, setLabel] = useState(current?.label ?? "");
  const [path, setPath] = useState(current?.path ?? "");
  const [busy, setBusy] = useState(false);

  async function save(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      await api.setPortLabel(projectId, port, label, path);
      saved();
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="overlay">
      <form className="modal" onSubmit={save} onKeyDown={(e) => e.key === "Escape" && close()}>
        <div className="row">
          <IconTag size={17} className="ok" />
          <h2 className="grow">
            {tr.app.port(port)} · {projectName}
          </h2>
        </div>
        <div className="muted small">{tr.app.setNicknameAndStartingPathTo}</div>
        <label>
          {tr.app.nicknameEGAppSwaggerMailpit}
          <input value={label} onChange={(e) => setLabel(e.target.value)} autoFocus placeholder="App" />
        </label>
        <label>
          {tr.app.pathOptional}
          <input className="mono" value={path} onChange={(e) => setPath(e.target.value)} placeholder={tr.app.docsOrApiHealth} />
        </label>
        <div className="row end">
          {current && (
            <button
              type="button"
              className="ghost"
              disabled={busy}
              onClick={async () => {
                setBusy(true);
                await api.setPortLabel(projectId, port, "", "");
                saved();
              }}
            >
              {tr.common.clear}
            </button>
          )}
          <span className="grow" />
          <button type="button" onClick={close}>
            {tr.common.cancel}
          </button>
          <button className="primary" disabled={busy}>
            {tr.common.save}
          </button>
        </div>
      </form>
    </div>
  );
}

function WorkspaceManagerModal({
  workspaces,
  close,
  changed,
}: {
  workspaces: Workspace[];
  close: () => void;
  changed: () => void;
}) {
  const [name, setName] = useState("");
  const [color, setColor] = useState("#39ff14");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  async function addWorkspace(e: React.FormEvent) {
    e.preventDefault();
    if (!name.trim()) return;
    setBusy(true);
    setError("");
    try {
      await api.saveWorkspace(name.trim(), color);
      setName("");
      changed();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function removeWorkspace(wsName: string) {
    setBusy(true);
    setError("");
    try {
      await api.deleteWorkspace(wsName);
      changed();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="backdrop" onClick={close}>
      <div className="dialog" onClick={(e) => e.stopPropagation()}>
        <header>
          <IconLayers size={16} className="accent" />
          <h3>Workspaces</h3>
          <button type="button" className="ghost icon-btn" aria-label={tr.common.close} onClick={close} style={{ marginLeft: "auto" }}>
            <IconX size={15} />
          </button>
        </header>
        <div className="dialog-body stack">
          <form onSubmit={addWorkspace} className="row">
            <input
              type="color"
              aria-label={tr.app.workspaceColor}
              value={color}
              onChange={(e) => setColor(e.target.value)}
              style={{ width: 38, height: 32, padding: 2 }}
            />
            <input
              className="grow"
              placeholder={tr.app.newWorkspaceEGFreelanceClient}
              value={name}
              onChange={(e) => setName(e.target.value)}
            />
            <button type="submit" className="primary" disabled={busy || !name.trim()}>
              <IconPlus size={14} /> {tr.common.save}
            </button>
          </form>

          {error && <div className="banner danger small">{error}</div>}

          <div className="stack">
            {workspaces.map((ws) => (
              <div key={ws.name} className="row between card">
                <div className="row">
                  <span className="ws-dot" style={{ background: ws.color }} />
                  <strong>{workspaceLabel(ws.name)}</strong>
                </div>
                {ws.name !== DEFAULT_WORKSPACE && (
                  <button
                    type="button"
                    className="ghost icon-btn"
                    title={tr.app.removeWorkspace}
                    disabled={busy}
                    onClick={() => removeWorkspace(ws.name)}
                  >
                    <IconTrash size={14} />
                  </button>
                )}
              </div>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}

function ToastStack() {
  const toasts = useToasts();
  if (!toasts.length) return null;
  return (
    <div className="toast-stack" aria-live="polite">
      {toasts.map((t) => (
        <div key={t.id} className={"toast-card " + t.kind}>
          <IconBell size={16} className={t.kind === "danger" ? "error" : t.kind === "warn" ? "warn" : "ok"} />
          <div className="grow">
            <strong>{t.title}</strong>
            {t.body && <div className="muted small wrap">{t.body}</div>}
            {t.actions && (
              <div className="row toast-actions">
                {t.actions.map((a, i) => <button key={a.label} type="button" className={i ? "ghost" : "primary"} onClick={() => { dismissToast(t.id); a.run(); }}>{a.label}</button>)}
              </div>
            )}
          </div>
          <button type="button" className="ghost icon-btn" aria-label={tr.app.dismissNotice} onClick={() => dismissToast(t.id)}>
            <IconX size={13} />
          </button>
        </div>
      ))}
    </div>
  );
}
