// O trabalho: uma sessão de IA com tarefa, verificações e PR. A etapa vem pronta do Rust; aqui só se
// escolhe qual mostrar, conforme o terminal.
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import type { AiSessionView, InitialLaunch } from "./AiSessionsTab";
import type { Task } from "./api";
import { notify, notifyAway } from "./notifications";
import { agentLabel } from "./sessionInfo";
import { aiSessionById, openTerminal, type Shell } from "./terminals";
import { tr } from "./i18n";

export type Step = "working" | "check" | "you" | "pull" | "done";
export type Why = keyof typeof tr.job.why;
export type Next = keyof typeof tr.job.next;
export type Mark = "ok" | "failed" | "stale" | "missing" | "none";
export type Stage = { step: Step; why: Why; next: Next };
export type IssueRef = { number: number; title: string; url: string };
export type PullRef = {
  provider: string;
  number: number;
  title: string;
  url: string;
  state: "open" | "closed" | "merged";
  draft: boolean;
  head_sha: string;
  ci: "ok" | "failed" | "running" | "none" | "unknown";
  review: "waiting" | "changes" | "approved" | "unknown";
  read_at: number;
};
export type WorkView = {
  title: string;
  task_title: string | null;
  task_done: boolean;
  issue: IssueRef | null;
  tests: Mark;
  check: { label: string; ok: boolean; passed: number; failed: number; output: string; moved: boolean; at: number } | null;
  /** O que a pessoa achou ao testar na prática. */
  trial: Mark;
  trial_note: { ok: boolean; notes: string; at: number } | null;
  review: Mark;
  review_at: number | null;
  findings: number;
  pull: PullRef | null;
  unsent: number;
  playbook: boolean;
  /** O arquivo de fases, quando quem trabalha é o ralph. */
  plan: string;
  /** A branch já existia antes do trabalho. */
  borrowed: boolean;
  stages: { off: Stage; working: Stage; waiting: Stage };
};
export type Launch = { label: string; command: string; shell: Shell; service: string | null };
export type FixSource = "trial" | "tests" | "review" | "ci" | "comments";
export type Plan = {
  branch: string;
  remote: string;
  base: string;
  base_missing: boolean;
  head_sha: string;
  commits: { hash: string; author: string; date: string; subject: string }[];
  unsent: number;
  behind: boolean;
  dirty: string[];
  token: string;
  place: string;
  forge: string;
  pull: PullRef | null;
  title: string;
  body: string;
  closes: string | null;
};
export type Loss = { files: string[]; files_total: number; commits: string[]; commits_total: number; unread: string | null; token: string };

export const workApi = {
  prompt: (projectId: number, title: string, body: string, issue: IssueRef | null) => invoke<string>("ai_work_prompt", { projectId, title, body, issue }),
  find: (projectId: number, taskId: number | null, issue: number | null) => invoke<AiSessionView[]>("ai_work_find", { projectId, taskId, issue }),
  tasks: () => invoke<AiSessionView[]>("ai_work_tasks"),
  refresh: (ids: string[], maxAge: number) => invoke<{ changed: boolean; errors: [string, string][]; news: [string, string, keyof typeof tr.job.news][] }>("ai_work_refresh", { ids, maxAge }),
  plan: (id: string) => invoke<Plan>("ai_session_ship_plan", { id }),
  ship: (id: string, token: string, leaveOut: boolean, title: string, body: string, draft: boolean) => invoke<PullRef>("ai_session_ship", { id, token, leaveOut, title, body, draft }),
  commit: (id: string, message: string) => invoke<void>("ai_session_commit", { id, message }),
  loss: (id: string, removeWorktree: boolean, deleteBranch: boolean) => invoke<Loss>("ai_session_loss", { id, removeWorktree, deleteBranch }),
  clean: (id: string, removeWorktree: boolean, deleteBranch: boolean, accept: string | null) => invoke<void>("ai_session_cleanup", { id, removeWorktree, deleteBranch, accept }),
  fixText: (id: string, source: FixSource) => invoke<string>("ai_session_fix_text", { id, source }),
  tryOptions: (id: string) => invoke<Launch[]>("ai_session_try_options", { id }),
  trial: (id: string, ok: boolean, notes: string) => invoke<void>("ai_session_trial", { id, ok, notes }),
  resume: (id: string, prompt: string) => invoke<string>("ai_session_resume", { id, prompt }),
  openEditor: (id: string, editor: string) => invoke<void>("ai_session_open_editor", { id, editor }),
};

export function live(s: AiSessionView): keyof WorkView["stages"] {
  if (s.running) return "working";
  const pty = aiSessionById(s.id);
  return !pty || pty.exited ? "off" : pty.waitingInput ? "waiting" : "working";
}

export const stageOf = (s: AiSessionView) => s.work.stages[live(s)];

/** A vez é da pessoa: verificar, decidir ou destravar o PR. */
export function needsYou(s: AiSessionView) {
  const { step, why } = stageOf(s);
  return step === "check" || step === "you" || (step === "pull" && ["ci_failed", "changes_asked", "pull_unsent", "pull_uncommitted", "approved"].includes(why));
}

/** O que entra no resumo do dia: esperando uma decisão, ou com o PR travado. */
export function needsAnswer(s: AiSessionView) {
  const { step, why } = stageOf(s);
  return step === "you" || why === "ci_failed" || why === "changes_asked";
}

/** Lê os PRs e avisa do que mudou. Devolve os erros. `maxAge` em segundos; zero lê sempre. */
export async function refreshPulls(ids: string[], maxAge: number) {
  if (!ids.length) return { changed: false, errors: [] };
  const out = await workApi.refresh(ids, maxAge);
  for (const [, title, kind] of out.news) notifyAway(tr.job.news[kind], title, kind === "merged" ? "success" : "warn");
  return out;
}

/** O começo de um trabalho a partir de uma tarefa. As importadas de uma issue apontam para ela. */
export function taskLaunch(t: Task): InitialLaunch {
  const issue = t.issue ?? undefined;
  const notes = t.notes ?? "";
  // O número e o link vão à parte no pedido.
  const title = issue ? t.title.replace(new RegExp(`^#${issue.number}:\\s*`), "") : t.title;
  return {
    projectId: t.project_id,
    branch: t.branch ?? undefined,
    taskId: t.id,
    issue,
    about: { title, body: issue ? notes.replace(/^Issue: https?:\/\/\S+\s*/, "") : notes },
  };
}

/** Leva um pedido à IA. No terminal vivo o texto é colado sem Enter: se ali já for um shell, nada roda. */
export async function sendToAi(s: AiSessionView, text: string) {
  const pty = aiSessionById(s.id);
  if (!pty || pty.exited) {
    const command = await workApi.resume(s.id, text);
    openTerminal({ projectId: s.project_id, title: `${agentLabel(s.agent)} · ${s.branch}`, shell: "default", cwd: s.worktree_path, command, aiSessionId: s.id, agent: s.agent });
    return;
  }
  // Uma sequência de controle no texto poderia encerrar a colagem.
  const clean = text.replace(/\r\n?/g, "\n").replace(/\t/g, "    ").replace(/[\u0000-\u0009\u000b-\u001f\u007f-\u009f]/g, "");
  if (pty.backend != null && pty.term.modes.bracketedPasteMode) {
    pty.term.paste(clean);
    notify(tr.job.pasted, tr.job.pastedText, "success");
  } else {
    await navigator.clipboard.writeText(clean);
    notify(tr.job.copied, tr.job.copiedText);
  }
}

/** O trabalho mais recente de cada tarefa. */
export function useTaskWorks() {
  const [works, setWorks] = useState<Map<number, AiSessionView>>(new Map());
  const load = useCallback(() => {
    workApi.tasks().then((list) => {
      const map = new Map<number, AiSessionView>();
      for (const s of list) if (s.task_id != null && !map.has(s.task_id)) map.set(s.task_id, s);
      setWorks(map);
    }, () => {});
  }, []);
  useEffect(() => {
    load();
    window.addEventListener("focus", load);
    return () => window.removeEventListener("focus", load);
  }, [load]);
  return works;
}
