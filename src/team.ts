// Revisão em equipe: tipos, comandos e os pedidos à IA em andamento.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useSyncExternalStore } from "react";
import type { Finding, Pull, PullFile, Severity } from "./ai";
import { isBackendMessage, tr } from "./i18n";
import type { OrgStatus, View } from "./org";

export type Verdict = "comment" | "approve" | "changes";
export type Turn = "draft" | "waiting" | "again" | "changes" | "approved";
export type Signal = "large" | "migration" | "auth" | "dependencies" | "pipeline" | "no_tests";
export type Reviewers = "anyone" | "leads" | "codeowners";
export type PreMode = "off" | "recommended" | "required";
export type BlockLevel = "none" | Severity;

export type Opinion = { author: string; verdict: Verdict; at: string; sha: string; body: string; url: string };
export type Entry = {
  number: number;
  title: string;
  url: string;
  author: string;
  mine: boolean;
  created_at: string;
  since: string;
  head: string;
  base: string;
  head_sha: string;
  additions: number;
  deletions: number;
  files: number;
  ci: "ok" | "failed" | "running" | "none";
  requested: boolean;
  turn: Turn;
  opinions: Opinion[];
  rounds: number;
  open_threads: number;
  signals: Signal[];
  owner: boolean | null;
};
export type QueueProject = { project: string; forge: "" | "GitHub" | "GitLab"; entries: Entry[]; error: string | null };

export type Thread = {
  id: string;
  path: string | null;
  line: number | null;
  old_side: boolean;
  resolved: boolean | null;
  outdated: boolean;
  url: string;
  notes: { author: string; body: string; at: string }[];
};
export type DraftItem = { id: string; path: string; line: number | null; body: string; severity: Severity | null; proposed: boolean };
export type Draft = { items: DraftItem[]; body: string; head_sha: string; ai_at: number };
export type AiReview = { head_sha: string; at: number; provider: string; model: string; summary: string; skipped: string[]; unparsed: string[]; items: DraftItem[] };
export type Detail = {
  forge: "GitHub" | "GitLab";
  pull: Pull;
  files: PullFile[];
  talk: { opinions: Opinion[]; threads: Thread[] };
  me: string;
  draft: Draft;
  ai: AiReview | null;
  last: { sha: string; at: string } | null;
  signals: Signal[];
};
export type LineNote = { path: string; line: number; body: string };
export type Policy = { reviewers: Reviewers; pre_review: PreMode; block_severity: BlockLevel; max_lines: number | null };

export type PreReview = {
  head_sha: string;
  base: string;
  at: number;
  provider: string;
  model: string;
  summary: string;
  skipped: string[];
  unparsed: string[];
  findings: Finding[];
  dismissed: Record<string, string>;
};
export type PreState = {
  project: string | null;
  name: string;
  policy: Policy & { can_review: boolean };
  rules: number;
  branch: string;
  head_sha: string;
  dirty: boolean;
  result: PreReview | null;
  block: "missing" | "stale" | "open" | null;
};

/** O que o banco da organização guarda sobre a revisão. */
export type ReviewState = {
  settings: ({ project_id: string | null } & Policy)[];
  rules: Rule[];
  claims: { project_id: string; number: number; user_id: string; since: string }[];
  pre_reviews: { project_id: string; branch: string; user_id: string; head_sha: string; at: string; open_counts: Record<Severity, number>; dismissed: Dismissed[] }[];
};
export type Rule = { id: string; project_id: string | null; body: string; source_url: string | null; active: boolean; created_at: string };
export type Dismissed = { severity: Severity; title: string; file: string; line: number | null; reason: string };

export const teamApi = {
  queue: () => invoke<QueueProject[]>("team_queue"),
  pull: (project: string, number: number) => invoke<Detail>("team_pull", { project, number }),
  since: (project: string, number: number, from: string) => invoke<{ files: PullFile[]; rewritten: boolean }>("team_since", { project, number, from }),
  saveDraft: (project: string, number: number, draft: Draft) => invoke("team_draft_save", { project, number, draft }),
  send: (args: { project: string; number: number; headSha: string; verdict: Verdict; body: string; notes: LineNote[] }) =>
    invoke<{ url: string | null; warning: string | null }>("team_send_review", args),
  reply: (project: string, number: number, thread: string, body: string, resolve: boolean | null) => invoke("team_reply", { project, number, thread, body, resolve }),
  fixPrompt: (project: string, number: number, threads: string[]) => invoke<string>("team_fix_prompt", { project, number, threads }),
  preState: (id: number, branch: string) => invoke<PreState>("pre_review_state", { id, branch }),
  preDismiss: (id: number, branch: string, index: number, reason: string | null) => invoke<PreState>("pre_review_dismiss", { id, branch, index, reason }),
  openAt: (id: number, relPath: string, line: number) => invoke("open_editor_at", { id, relPath, line, editorId: null }),
};

const DEFAULTS: Policy = { reviewers: "anyone", pre_review: "recommended", block_severity: "none", max_lines: null };
export const LARGE = 600;

/** O que vale num projeto: a escolha dele, ou o padrão da organização, ou o do app. */
export function policyOf(view: View, project: string | null): Policy & { own: boolean } {
  const list = view.review?.settings ?? [];
  const own = list.find((s) => s.project_id === project);
  return { ...DEFAULTS, ...(own ?? list.find((s) => s.project_id === null)), own: !!own };
}

const leads = (status: OrgStatus, view: View, teams: string[]) =>
  view.teams.some((t) => teams.includes(t.id) && t.members.some((m) => m.user_id === status.user_id && m.role === "lead"));

/** Pode mudar as regras e a configuração? Sem projeto, são as de toda a organização. O banco confere de novo. */
export function canSetStandards(status: OrgStatus, view: View, project: string | null) {
  const role = view.members.find((m) => m.user_id === status.user_id)?.role;
  if (role === "admin" || role === "lead") return true;
  const p = view.projects.find((x) => x.id === project);
  // Quem lidera um time só mexe no que é só dos times dele.
  return !!p && !p.everyone && p.teams.length > 0 && p.teams.every((t) => leads(status, view, [t]));
}

/** Pelo papel, pode aprovar ou pedir mudanças neste projeto? */
export function canReview(status: OrgStatus, view: View, project: string) {
  if (policyOf(view, project).reviewers !== "leads") return true;
  const role = view.members.find((m) => m.user_id === status.user_id)?.role;
  return role === "admin" || role === "lead" || leads(status, view, view.projects.find((p) => p.id === project)?.teams ?? []);
}

/** As regras ligadas, prontas para colar no CLAUDE.md ou no AGENTS.md. */
export const rulesText = (rules: Rule[]) => `## ${tr.team.rulesFileTitle}\n\n${rules.filter((r) => r.active).map((r) => `- ${r.body.replace(/\n/g, "\n  ")}`).join("\n")}\n`;

// Os pedidos demoram: ficam fora do React, para continuarem ao trocar de tela.
export type Job = { stage: string; chars: number; started: number; running: boolean; error: string | null };
const jobs = new Map<string, Job>();
const listeners = new Set<() => void>();
const set = (key: string, job: Job | null) => {
  if (job) jobs.set(key, job);
  else jobs.delete(key);
  listeners.forEach((l) => l());
};
listen<{ key: string; stage: string; chars: number }>("ai-progress", ({ payload }) => {
  const job = jobs.get(payload.key);
  if (job?.running) set(payload.key, { ...job, stage: payload.stage, chars: payload.chars });
});

async function start(key: string, command: string, args: Record<string, unknown>) {
  if (jobs.get(key)?.running) return;
  set(key, { stage: tr.aiSettings.preparing, chars: 0, started: Date.now(), running: true, error: null });
  try {
    await invoke(command, args);
    set(key, null);
  } catch (e) {
    const error = String(e);
    set(key, isBackendMessage(error, "aiCanceled") ? null : { ...jobs.get(key)!, running: false, error });
  }
}
export const reviewKey = (project: string, number: number) => `team:${project}:${number}`;
export const preKey = (id: number) => `pre:${id}`;
export const startReview = (project: string, number: number) => start(reviewKey(project, number), "team_ai_review", { project, number });
export const startPre = (id: number, base: string, branch: string) => start(preKey(id), "pre_review_run", { id, base, branch });
export const cancelJob = (key: string) => void invoke("team_cancel", { key });
export const dismissJob = (key: string) => set(key, null);
export function useJob(key: string) {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => void listeners.delete(l);
    },
    () => jobs.get(key),
  );
}
