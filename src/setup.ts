// Preparar ambiente: o estado de cada projeto, fora do React para continuar valendo ao trocar de tela.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useSyncExternalStore } from "react";
import { closeSession, openTerminal, type Session } from "./terminals";
import { tr } from "./i18n";

export type Os = "any" | "linux" | "windows";
export type What =
  | { kind: "command"; command: string; service: string | null; done_if: string; wipes: boolean; retry: number }
  | { kind: "keep"; command: string; service: string | null }
  | { kind: "containers" }
  | { kind: "wait"; url: string; status: number; seconds: number }
  | { kind: "manual"; text: string };
export type Step = { name: string; os: Os } & What;
export type Kind = What["kind"];
/** `destroys`: pede confirmação própria. `fresh`: não estava, assim, na última receita aprovada. */
export type StepView = Step & { destroys: boolean; fresh: boolean };
export type Mark = "todo" | "running" | "done" | "already" | "skipped" | "other" | "failed" | "stopped";
export type Status = "running" | "manual" | "confirm" | "failed" | "stopped" | "interrupted" | "done";
export type Run = { status: Status; at: number; states: Mark[]; since: number };
export type View = {
  /** A receita publicada no kit, quando a pasta está ligada a um projeto da equipe. `mine`: a daqui partiu dela. */
  team: { author: string; at: string; problem: string; same: boolean; mine: boolean } | null;
  steps: StepView[];
  hash: string;
  approved: boolean;
  changed: boolean;
  run: Run | null;
  live: boolean;
  services: string[];
  docker: boolean;
  folder: string;
};
/** O que a receita usa e falta (ou não responde) neste computador. */
export type Need = { name: string; text: string; fix: string; command: string; link: string; steps: number[] };
export type Log = { lines: string[]; cut: number };
export type Action = { do: "start"; all: boolean } | { do: "resume" } | { do: "done" | "skip" | "confirm"; step: number };

const views = new Map<number, View>();
const logs = new Map<string, Log>();
const listeners = new Set<() => void>();
let version = 0;
function changed() {
  version++;
  listeners.forEach((l) => l());
}
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};

type Notice = (id: number, view: View) => void;
/** Chamado quando um preparo para de rodar, por qualquer motivo. */
let ended: Notice = () => {};
const keep = (id: number, view: View) => {
  const was = views.get(id)?.live;
  views.set(id, view);
  changed();
  if (was && !view.live) ended(id, view);
  return view;
};
/** Só a leitura mais nova vale: duas ao mesmo tempo podem voltar fora de ordem. */
const asked = new Map<number, number>();
async function read(id: number) {
  const turn = (asked.get(id) ?? 0) + 1;
  asked.set(id, turn);
  const view = await invoke<View>("setup_state", { id });
  if (asked.get(id) === turn) keep(id, view);
}
const act = async (id: number, name: string, args: Record<string, unknown>) => {
  asked.set(id, (asked.get(id) ?? 0) + 1);
  const view = keep(id, await invoke<View>(name, { id, ...args }));
  // Um passo rápido pode ter terminado enquanto esta resposta vinha.
  if (view.live) void read(id).catch(() => {});
  return view;
};

export const setupApi = {
  read,
  suggest: (id: number) => invoke<Step[]>("setup_suggest", { id }),
  save: (id: number, steps: Step[]) => act(id, "setup_save", { steps }),
  useTeam: (id: number) => act(id, "setup_use_team", {}),
  approve: (id: number, hash: string) => act(id, "setup_approve", { hash }),
  run: (id: number, hash: string, action: Action) => {
    if (action.do === "start") for (const key of [...logs.keys()]) if (key.startsWith(`${id}:`)) logs.delete(key);
    return act(id, "setup_run", { hash, action });
  },
  /** Pode levar alguns segundos: pergunta ao Docker. Não executa nenhum passo. */
  needs: (id: number) => invoke<Need[]>("setup_needs", { id }),
  /** O que iria para a IA, para a pessoa conferir. Não envia. */
  helpText: (id: number, hash: string) => invoke<string>("setup_help_text", { id, hash }),
  stop: (id: number) => invoke("setup_stop", { id }),
};

const reading = new Set<string>();
export async function readLog(id: number, step: number) {
  const key = `${id}:${step}`;
  if (reading.has(key)) return;
  reading.add(key);
  try {
    logs.set(key, await invoke<Log>("setup_log", { id, step }));
    changed();
  } finally {
    reading.delete(key);
  }
}

export const setupView = (id: number) => views.get(id);
export const setupLog = (id: number, step: number) => logs.get(`${id}:${step}`);
export const setupLive = (id: number) => !!views.get(id)?.live;
export const useSetupVersion = () => useSyncExternalStore(subscribe, () => version);

/** Terminais que um preparo abriu: refazer o passo troca o antigo, que seguraria a porta. */
const kept = new Map<string, Session>();

type Ask = { project: number; step: number; name: string; command: string; service: string | null };
async function openKept(ask: Ask) {
  const key = `${ask.project}:${ask.service ?? ""}:${ask.command}`;
  const before = kept.get(key);
  if (before) closeSession(before);
  let error = "";
  try {
    const session = openTerminal({ projectId: ask.project, title: ask.name, shell: ask.service ? "container" : "default", service: ask.service, command: ask.command });
    kept.set(key, session);
    while (session.backend == null && !session.exited) await new Promise((r) => setTimeout(r, 100));
    if (session.exited) error = tr.setup.terminalFailed;
  } catch (e) {
    error = String(e);
  }
  await invoke("setup_opened", { id: ask.project, step: ask.step, error });
}

/** Liga os avisos do app. Uma vez só, na raiz. */
export function useSetupEvents(onEnded: Notice) {
  ended = onEnded;
  useEffect(() => {
    const offs = [
      listen<number>("setup-changed", ({ payload: id }) => {
        void read(id).then(() => {
          const run = views.get(id)?.run;
          if (run) void readLog(id, run.at).catch(() => {});
        }, () => {});
      }),
      listen<{ project: number; step: number }>("setup-output", ({ payload }) => void readLog(payload.project, payload.step).catch(() => {})),
      listen<Ask>("setup-terminal", ({ payload }) => void openKept(payload).catch(() => {})),
    ];
    return () => offs.forEach((o) => void o.then((off) => off(), () => {}));
  }, []);
}
