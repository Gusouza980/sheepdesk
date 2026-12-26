// Os terminais vivem aqui, fora do React, para continuarem rodando ao trocar de tela.
import { Channel, invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { notifyAway } from "./notifications";
import { tr } from "./i18n";

export type Shell = "default" | "wsl" | "container";

/** `projectId` dos terminais que não pertencem a nenhum projeto. */
export const GENERAL = -1;

export type Session = {
  key: number;
  projectId: number;
  title: string;
  term: Terminal;
  fit: FitAddon;
  el: HTMLDivElement;
  backend: number | null;
  exited: boolean;
  cwd?: string;
  aiSessionId?: string;
  agent?: string;
  /** O trabalho que este terminal está pondo no ar para testar. */
  tryOf?: string;
  lastOutputAt: number;
  waitingInput: boolean;
};

let sessions: Session[] = [];
const active = new Map<number, number>();
const listeners = new Set<() => void>();
let version = 0;
let nextKey = 0;

// Sessões abertas por uma página anterior (recarregada) não têm mais dono.
const ready = invoke("term_close_all").catch(() => {});

function changed() {
  version++;
  listeners.forEach((l) => l());
}

export const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
export const getVersion = () => version;
export const sessionsOf = (projectId: number) => sessions.filter((s) => s.projectId === projectId);

export function activeSession(projectId: number) {
  const mine = sessionsOf(projectId);
  return mine.find((s) => s.key === active.get(projectId)) ?? mine[mine.length - 1];
}

export function select(session: Session) {
  active.set(session.projectId, session.key);
  changed();
}

export const aiSessions = () => sessions.filter((s) => !!s.aiSessionId);
export const aiSessionById = (aiSessionId: string) => sessions.find((s) => s.aiSessionId === aiSessionId);

export const trySession = (workId: string) => sessions.find((s) => s.tryOf === workId);

/** O primeiro endereço deste computador que apareceu no terminal. */
export function localUrl(session: Session) {
  const buffer = session.term.buffer.active;
  let line = "";
  for (let i = 0; i <= buffer.length; i++) {
    const row = buffer.getLine(i);
    if (row?.isWrapped) {
      line += row.translateToString(true);
      continue;
    }
    const found = line.match(/https?:\/\/(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?\]|[\w.-]+\.(?:localhost|test))(?::\d+)?(?:\/[\w./?=&%~-]*)?/i);
    if (found) return found[0].replace(/\/\/(?:0\.0\.0\.0|\[::1?\])/, "//localhost");
    line = row?.translateToString(true) ?? "";
  }
  return "";
}

export function focusAiSession(aiSessionId: string): Session | undefined {
  const session = aiSessionById(aiSessionId);
  if (!session) return undefined;
  session.waitingInput = false;
  select(session);
  return session;
}

export function openTerminal(options: {
  projectId: number;
  title: string;
  shell: Shell;
  service?: string | null;
  command?: string;
  /** Em vez de um shell, o login da ferramenta de IA com este id. */
  login?: string;
  cwd?: string;
  aiSessionId?: string;
  agent?: string;
  tryOf?: string;
}) {
  const term = new Terminal({
    fontFamily: '"JetBrains Mono", "Cascadia Code", "Cascadia Mono", Consolas, monospace',
    fontSize: 13,
    cursorBlink: true,
    scrollback: 5000,
    theme: {
      background: "#090a0c",
      foreground: "#e8ecf2",
      cursor: "#39ff76",
      cursorAccent: "#090a0c",
      selectionBackground: "rgba(57, 255, 118, 0.25)",
      black: "#16181c",
      brightBlack: "#5a6375",
      green: "#39ff76",
      brightGreen: "#6eff9a",
      red: "#ff5c6c",
      brightRed: "#ff8a96",
      yellow: "#ffb84d",
      brightYellow: "#ffd080",
      cyan: "#38e8b0",
      brightCyan: "#73f5ca",
      blue: "#69b7ff",
      brightBlue: "#97ceff",
    },
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  // Os endereços de login abrem no navegador.
  term.loadAddon(new WebLinksAddon((_, url) => openUrl(url)));
  const el = document.createElement("div");
  el.className = "term-host";
  const session: Session = {
    key: ++nextKey,
    projectId: options.projectId,
    title: options.title,
    term,
    fit,
    el,
    backend: null,
    exited: false,
    cwd: options.cwd,
    aiSessionId: options.aiSessionId,
    agent: options.agent,
    tryOf: options.tryOf,
    lastOutputAt: Date.now(),
    waitingInput: false,
  };

  // As escritas são encadeadas para as teclas chegarem na ordem em que foram digitadas.
  let queue: Promise<unknown> = Promise.resolve();
  const send = (data: string) => {
    if (session.waitingInput) {
      session.waitingInput = false;
      changed();
    }
    queue = queue.then(() => session.backend && invoke("term_write", { term: session.backend, data })).catch(() => {});
  };
  let started: () => void;
  queue = new Promise<void>((resolve) => (started = resolve));

  term.onData(send);
  term.onResize(({ cols, rows }) => {
    if (session.backend) invoke("term_resize", { term: session.backend, cols, rows });
  });
  term.attachCustomKeyEventHandler((e) => {
    if (e.type !== "keydown" || !e.ctrlKey) return true;
    if (e.code === "KeyC" && term.hasSelection()) {
      navigator.clipboard.writeText(term.getSelection());
      term.clearSelection();
      return false;
    }
    // Deixa o navegador disparar o "colar".
    return e.code !== "KeyV";
  });

  const output = new Channel<ArrayBuffer | null>();
  output.onmessage = (chunk) => {
    if (chunk === null) {
      session.exited = true;
      session.backend = null;
      session.waitingInput = false;
      term.write(tr.terminals.n90mProcessEnded0m);
      changed();
      if (session.aiSessionId) {
        invoke("ai_session_update_status", { id: session.aiSessionId, status: "done" }).catch(() => {});
        notifyAway(tr.terminals.aiSessionFinished, session.title, "info");
      }
    } else {
      session.lastOutputAt = Date.now();
      if (session.waitingInput) {
        session.waitingInput = false;
        changed();
      }
      term.write(new Uint8Array(chunk));
    }
  };

  // Quem responde pela sessão de IA é este terminal, e não um anterior que já fechou.
  if (options.aiSessionId) for (const s of sessions) if (s.exited && s.aiSessionId === options.aiSessionId) s.aiSessionId = undefined;
  sessions = [...sessions, session];
  select(session);

  ready
    .then(() =>
      options.login
        ? invoke<number>("ai_login", { provider: options.login, cols: term.cols, rows: term.rows, onOutput: output })
        : invoke<number>("term_open", {
            id: options.projectId,
            shell: options.shell,
            service: options.service ?? null,
            cwd: options.cwd ?? null,
            work: options.aiSessionId ?? null,
            cols: term.cols,
            rows: term.rows,
            onOutput: output,
          }),
    )
    .then((backend) => {
      if (!sessions.includes(session)) return invoke("term_close", { term: backend });
      session.backend = backend;
      invoke("term_resize", { term: backend, cols: term.cols, rows: term.rows });
      started();
      // O shell precisa de um instante para começar a ler a entrada.
      if (options.command) setTimeout(() => send(options.command + "\r"), 700);
    })
    .catch((e) => {
      session.exited = true;
      session.waitingInput = false;
      term.write(`\x1b[31m${String(e)}\x1b[0m\r\n`);
      started();
      changed();
    });

  return session;
}

setInterval(() => {
  const now = Date.now();
  let anyChanged = false;
  for (const s of sessions) {
    if (s.aiSessionId && !s.exited && s.backend != null && !s.waitingInput) {
      if (now - s.lastOutputAt >= 12000) {
        s.waitingInput = true;
        anyChanged = true;
        notifyAway(tr.terminals.aiWaitingForReply, s.title, "warn");
      }
    }
  }
  if (anyChanged) changed();
}, 5000);

export function closeSession(session: Session) {
  if (session.backend) invoke("term_close", { term: session.backend });
  session.term.dispose();
  session.el.remove();
  sessions = sessions.filter((s) => s !== session);
  changed();
}

export const closeProjectSessions = (projectId: number) => sessionsOf(projectId).forEach(closeSession);
