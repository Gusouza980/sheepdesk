// Planejamento com o bc-harness. O Rust lê os documentos, confere o plugin e conversa com o Claude Code.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect } from "react";
import type { Check } from "./Doctor";
import type { IssueRef } from "./job";
import { notifyAway } from "./notifications";
import { closeSession, openTerminal, select, sessionsOf, type Session } from "./terminals";
import { tr } from "./i18n";

export type Step = "description" | "stories" | "database" | "phases" | "plan" | "recon" | "triage";
export const SURFACE = ".spec/security/SURFACE.md";
export const FIXES = ".spec/security/FIXES.md";
export type DocState = "missing" | "invalid" | "stale" | "ready";
export type HarnessDoc = { path: string; name: string; state: DocState; problems: string[] };
export type Feature = { slug: string; title: string; docs: HarnessDoc[] };
export type TalkStatus = "running" | "waiting" | "failed" | "canceled" | "interrupted" | "terminal";
export type Talk = {
  id: number;
  project_id: number;
  step: Step;
  feature: string;
  request: string;
  status: TalkStatus;
  error: string;
  /** A mensagem que ficou sem resposta. */
  pending: string;
  cost: number;
  created_at: number;
  updated_at: number;
  /** De onde veio o pedido da melhoria. */
  task_id: number | null;
  issue: IssueRef | null;
};
export type Overview = {
  unsupported: string | null;
  ready: boolean;
  version: string;
  project: { step: Step; doc: HarnessDoc }[];
  features: Feature[];
  /** Os documentos da auditoria de segurança. */
  security: HarnessDoc[];
  talks: Talk[];
  progress: boolean;
  /** A última execução de cada arquivo de fases. */
  runs: Run[];
};
export type Finding = { key: string; id: string; phase: number; title: string; confirmed: boolean; severity: string; note: string };
/** Uma causa do relatório, com os achados que vêm dela. */
export type Cause = { id: string; title: string; severity: string; confidence: string; findings: string[]; cause: string; impact: string; exploit: string; fix: string; decision: string; reason: string; resolved: boolean; phase: number | null };
export type Security = {
  /** Mapa, acessos, caminho das requisições, ambiente, relatório e correções, nesta ordem. */
  docs: HarnessDoc[];
  items: number;
  phases: number;
  audited: number[];
  sandbox: "missing" | "invalid" | "unapproved" | "stale" | "ready";
  sandbox_problems: string[];
  findings: Finding[];
  causes: Cause[];
  untriaged: number;
  resolved: number;
  docker: boolean;
  protection: boolean;
};
export type SetupItem = { id: string; name: string; check: Check };
export type DocContent = { path: string; text: string; hash: string };
export type TalkView = {
  talk: Talk;
  messages: { role: "person" | "ai" | "start"; text: string }[];
  history: boolean;
  activity: { text: string; tool: string; target: string; started_at: number } | null;
};
export type RunStatus = "running" | "done" | "failed" | "stopped" | "interrupted";
export type Run = {
  id: number;
  path: string;
  engine: string;
  model: string;
  first: number;
  /** 0: até o fim. */
  last: number;
  test_cmd: string;
  branch: string;
  status: RunStatus;
  reason: string;
  started_at: number;
  ended_at: number | null;
  work: string;
  /** Nulo: ainda não foi lido. */
  tokens: number | null;
  cost: number | null;
};
export type RunPhase = { num: number; title: string; status: string; gates: string[]; tasks: { title: string; status: string }[]; stop: RunStop | null };
/** O plano pede uma aprovação antes desta fase. `file` é onde ela fica registrada, se o plano diz. */
export type RunStop = { text: string; file: string; missing: boolean };
export type RunLive = { status: string; phase: number; cycle: number; cycles: number; activity: string; last_error: string };
export type RunView = {
  run: Run;
  phases: RunPhase[];
  live: RunLive | null;
  log: string;
  commits: { hash: string; subject: string }[];
  /** O que ficou sem commit. */
  left: string[];
  history: Run[];
  /** O trabalho desta execução ainda existe. */
  work: boolean;
};
export type RunBefore = {
  branch: string;
  needs_branch: boolean;
  suggested: string;
  exists: boolean;
  /** O repositório ainda não tem nenhum commit. */
  no_commits: boolean;
  plan_files: string[];
  other_files: string[];
  test_cmd: string;
  sail: boolean;
  engines: string[];
  phases: RunPhase[];
  outside: boolean;
  /** O plano nasceu desta issue. */
  issue: IssueRef | null;
};
export type RunOptions = { engine: string; model: string; first: number; all: boolean; until?: number; test_cmd: string; branch: string; commit_plan: boolean; full?: boolean; accepted: boolean };
type RunChanged = { project: number; path: string; status: RunStatus | "waiting" | "phase" };
type Changed = { project: number; talk: number; step: Step; status: TalkStatus };

export const harnessApi = {
  overview: (project: number) => invoke<Overview>("harness_overview", { project }),
  setup: (project: number) => invoke<SetupItem[]>("harness_setup", { project }),
  install: () => invoke<void>("harness_install"),
  read: (project: number, path: string) => invoke<DocContent>("harness_doc_read", { project, path }),
  save: (project: number, path: string, text: string, hash: string) => invoke<DocContent>("harness_doc_save", { project, path, text, hash }),
  start: (project: number, step: Step, text: string, seed?: PlanSeed) => invoke<number>("harness_talk_start", { project, step, text, task: seed?.taskId ?? null, issue: seed?.issue ?? null }),
  requestText: (seed: PlanSeed) => invoke<string>("harness_request_text", { ...seed.about, issue: seed.issue ?? null }),
  talk: (id: number) => invoke<TalkView>("harness_talk", { id }),
  send: (id: number, text: string) => invoke<void>("harness_talk_send", { id, text }),
  retry: (id: number) => invoke<void>("harness_talk_retry", { id }),
  cancel: (id: number) => invoke<void>("harness_talk_cancel", { id }),
  remove: (id: number) => invoke<void>("harness_talk_remove", { id }),
  run: (project: number, path: string, id: number | null) => invoke<RunView | null>("harness_run", { project, path, id }),
  runBefore: (project: number, path: string) => invoke<RunBefore>("harness_run_before", { project, path }),
  runStart: (project: number, path: string, options: RunOptions) => invoke<number>("harness_run_start", { project, path, options }),
  runStop: (project: number) => invoke<void>("harness_run_stop", { project }),
  firstCommit: (project: number, files: string[]) => invoke<void>("harness_first_commit", { project, files }),
  security: (project: number) => invoke<Security>("harness_security", { project }),
  runLeft: (id: number, keep: boolean, files: string[]) => invoke<void>("harness_run_left", { id, keep, files }),
};

// ---------------------------------------------------------------- chegar de outra tela

/** A tarefa ou a issue que vira um plano. */
export type PlanSeed = { taskId?: number; issue?: IssueRef; about: { title: string; body: string } };
type Visit = { seed: PlanSeed } | { run: { path: string; title: string } };
const visits = new Map<number, Visit>();
/** O que a aba Planejamento mostra na próxima vez que abrir neste projeto. */
export const visitPlanning = (project: number, visit: Visit) => void visits.set(project, visit);
export const visitOf = (project: number) => visits.get(project);
export const endVisit = (project: number) => void visits.delete(project);
export const seedKey = (s: PlanSeed) => (s.issue ? `issue${s.issue.number}` : s.taskId != null ? `task${s.taskId}` : "access");
export const sameOrigin = (t: Talk, s: PlanSeed) => t.step === "plan" && ((s.taskId != null && t.task_id === s.taskId) || (!!s.issue && t.issue?.number === s.issue.number));

/** Avisa quando uma resposta termina, mesmo em outra tela ou com o app na bandeja. */
export function useHarnessNotices(name: (project: number) => string) {
  useEffect(() => {
    const off = listen<Changed>("harness-changed", ({ payload: c }) => {
      if (c.status === "waiting") notifyAway(tr.harness.answered, `${name(c.project)}: ${tr.harness.stepName(c.step)}`, "info");
      if (c.status === "failed") notifyAway(tr.harness.answerFailed, `${name(c.project)}: ${tr.harness.stepName(c.step)}`, "warn");
    }).catch(() => () => {});
    const runs = listen<RunChanged>("harness-run", ({ payload: r }) => {
      const audit = r.path === SURFACE;
      if (r.status === "done") notifyAway(audit ? tr.harnessSecurity.noticeDone : tr.harnessRun.noticeDone, name(r.project), "info");
      if (r.status === "failed") notifyAway(audit ? tr.harnessSecurity.noticeFailed : tr.harnessRun.noticeFailed, name(r.project), "warn");
      if (r.status === "waiting") notifyAway(tr.harnessRun.noticeWaiting, name(r.project), "warn");
    }).catch(() => () => {});
    return () => void [off, runs].forEach((o) => o.then((f) => f()));
  }, [name]);
}

export function onHarnessChanged(project: number, changed: () => void) {
  const off = listen<Changed>("harness-changed", ({ payload }) => payload.project === project && changed()).catch(() => () => {});
  return () => void off.then((f) => f());
}

export function onAnyRunChanged(changed: () => void) {
  const off = listen<RunChanged>("harness-run", changed).catch(() => () => {});
  return () => void off.then((f) => f());
}

export function onRunChanged(project: number, changed: () => void) {
  const off = listen<RunChanged>("harness-run", ({ payload }) => payload.project === project && changed()).catch(() => () => {});
  return () => void off.then((f) => f());
}

// ---------------------------------------------------------------- a conversa no terminal

const inTerminal = new Map<number, Session>();

/** O terminal desta conversa, enquanto ele existir. */
export function talkTerminal(talk: Talk): Session | undefined {
  const session = inTerminal.get(talk.id);
  return session && !session.exited && sessionsOf(talk.project_id).includes(session) ? session : undefined;
}

export async function openTalkTerminal(talk: Talk) {
  const command = await invoke<string>("harness_talk_terminal", { id: talk.id, on: true });
  // `exec`: ao sair do Claude o terminal termina, e a conversa volta para o app.
  inTerminal.set(talk.id, openTerminal({ projectId: talk.project_id, title: tr.harness.stepName(talk.step), shell: "default", command: `exec ${command}` }));
}

export function showTalkTerminal(talk: Talk) {
  const session = talkTerminal(talk);
  if (session) select(session);
}

export async function leaveTalkTerminal(talk: Talk) {
  const session = talkTerminal(talk);
  if (session) closeSession(session);
  inTerminal.delete(talk.id);
  await invoke<string>("harness_talk_terminal", { id: talk.id, on: false });
}

const preparing = new Map<number, Session>();

/** O terminal que prepara o ambiente isolado, enquanto ele existir. */
export function sandboxTerminal(project: number): Session | undefined {
  const session = preparing.get(project);
  return session && !session.exited && sessionsOf(project).includes(session) ? session : undefined;
}

export async function openSandboxTerminal(project: number) {
  const command = await invoke<string>("harness_sandbox_command", { project });
  preparing.set(project, openTerminal({ projectId: project, title: tr.harnessSecurity.sandbox, shell: "default", command: `exec ${command}` }));
}

/** O nome da melhoria enquanto ela não tem documento: vem do arquivo do pedido. */
export const requestName = (talk: Talk) => talk.request.split("/").pop()?.replace(/\.md$/, "").replace(/-/g, " ") ?? "";

// ---------------------------------------------------------------- rascunhos

const key = (id: number | string) => `harness.draft.${id}`;
/** O que a pessoa digitou e ainda não enviou sobrevive a trocar de tela e a fechar o app. */
export const draftOf = (id: number | string) => localStorage.getItem(key(id)) ?? "";
type DocDraft = { text: string; hash: string };
/** A edição de um documento, com a versão de que ela partiu. */
export function docDraftOf(project: number, path: string): DocDraft | null {
  try {
    return JSON.parse(draftOf(`doc.${project}.${path}`)) as DocDraft;
  } catch {
    return null;
  }
}
export const keepDocDraft = (project: number, path: string, draft: DocDraft | null) => keepDraft(`doc.${project}.${path}`, draft ? JSON.stringify(draft) : "");
export function keepDraft(id: number | string, text: string) {
  if (text) localStorage.setItem(key(id), text);
  else localStorage.removeItem(key(id));
}
