// IA e pull requests: tipos, comandos e os pedidos em andamento.
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useSyncExternalStore } from "react";
import { isBackendMessage, tr } from "./i18n";

export type AiKind = "review" | "summary";
export type Severity = "urgente" | "alto" | "medio" | "baixo";
export const SEVERITIES: Severity[] = ["urgente", "alto", "medio", "baixo"];
export const SEVERITY_NAMES: Record<Severity, string> = { get urgente() { return tr.aiSettings.urgent; }, get alto() { return tr.aiSettings.high; }, get medio() { return tr.aiSettings.medium; }, get baixo() { return tr.aiSettings.low; } };

export type Action = { provider: string; model: string; effort?: string };
export type Settings = {
  review: Action;
  summary: Action;
  explain: Action;
  commit: Action;
  compatible_url: string;
  github_auth: string;
  github_orgs: string[];
  use_git_login: boolean;
  /** Servidor do GitHub Enterprise. Vazio: só o github.com. */
  github_enterprise: string;
  gitlab_url: string;
  gitlab_auth: string;
  gitlab_groups: string[];
  use_gitlab_git_login: boolean;
  review_skill: string | null;
  summary_skill: string | null;
  commit_skill: string | null;
  active_profile?: string;
  fallback_enabled?: boolean;
  fallback?: Action;
};
export type Provider = { id: string; name: string; kind: "cli" | "api"; has_key: boolean; models: string[] };
export type SettingsView = {
  settings: Settings;
  providers: Provider[];
  default_review_skill: string;
  default_summary_skill: string;
  default_commit_skill: string;
  review_format: string;
  has_github_token: boolean;
  has_gitlab_token: boolean;
  has_enterprise_token: boolean;
};
export type CliStatus = { installed: boolean; place: string | null; logged_in: boolean | null; detail: string };
export type RateLimit = { remaining: number | null; limit: number | null; reset: number | null };
export type GitHubStatus = { source: string; login: string | null; error: string | null; rate_limit: RateLimit | null };
export type PrDraft = { title: string; body: string };
export type CiRun = {
  id: number;
  name: string;
  status: string;
  conclusion: string | null;
  branch: string;
  event: string;
  url: string;
  created_at: string;
  updated_at: string;
  duration_secs: number | null;
};
export type CiJob = {
  id: number;
  name: string;
  status: string;
  conclusion: string | null;
  url: string;
  failed_steps: string[];
};
export type DailyCommit = { project: string; hash: string; author: string; date: string; subject: string };
export type DailyTask = {
  project: string;
  title: string;
  status: number;
  seconds_today: number;
  completed_today: boolean;
  branch: string | null;
};
export type DailyContext = { hours: number; commits: DailyCommit[]; tasks: DailyTask[]; total_seconds_today: number };
export type GitHubIssue = {
  number: number;
  title: string;
  state: string;
  author: string;
  assignees: string[];
  labels: string[];
  url: string;
  body: string;
  updated_at: string;
};

export type Pull = {
  number: number;
  title: string;
  author: string;
  head: string;
  base: string;
  head_sha: string;
  draft: boolean;
  state: string;
  updated_at: string;
  url: string;
  body: string;
  additions: number | null;
  deletions: number | null;
  changed_files: number | null;
  commits: number | null;
  requested_reviewers?: string[];
};
export type PullFile = {
  filename: string;
  previous_filename: string | null;
  status: string;
  additions: number;
  deletions: number;
  patch: string | null;
};
export type Badge = { review: Partial<Record<Severity, number>> | null; review_sha: string | null; summary_sha: string | null };
export type Pulls = {
  provider?: "github" | "gitlab" | string;
  repository: string;
  source: string;
  pulls: Pull[];
  badges: Record<number, Badge>;
  rate_limit: RateLimit | null;
};
export type Finding = {
  severity: Severity;
  file: string;
  line: number | null;
  title: string;
  description: string;
  suggestion: string | null;
  task_id: number | null;
  /** Quando foi comentado no PR (segundos desde 1970). */
  commented_at?: number | null;
};
export type CommentPreview = { body: string; target: string; already: number[]; max: number };
export type CommentPosted = { url: string | null; commented: number[]; at: number };
export type Stored = {
  provider: string;
  model: string;
  head_sha: string;
  created_at: number;
  skipped: string[];
  review: { summary: string; findings: Finding[]; unparsed: string[] } | null;
  markdown: string | null;
  published_at: number | null;
  edited: boolean;
};

export const ai = {
  settings: () => invoke<SettingsView>("ai_settings"),
  saveSettings: (settings: Settings) => invoke<void>("ai_save_settings", { settings }),
  setKey: (name: string, value: string) => invoke<void>("ai_set_key", { name, value }),
  cliStatus: (provider: string) => invoke<CliStatus>("ai_cli_status", { provider }),
  models: (provider: string) => invoke<string[]>("ai_models", { provider }),
  login: (provider: string, cols: number, rows: number, onOutput: Channel<ArrayBuffer | null>) =>
    invoke<number>("ai_login", { provider, cols, rows, onOutput }),
  enterpriseStatus: () => invoke<GitHubStatus | null>("github_enterprise_status"),
  githubStatus: () => invoke<GitHubStatus>("github_status"),
  gitlabStatus: () => invoke<GitHubStatus>("gitlab_status"),
  pulls: (id: number) => invoke<Pulls>("pulls", { id }),
  pullDetail: (id: number, number: number) => invoke<{ pull: Pull; files: PullFile[] }>("pull_detail", { id, number }),
  results: (id: number, number: number) => invoke<{ review: Stored | null; summary: Stored | null }>("pr_results", { id, number }),
  createTasks: (id: number, number: number, indexes: number[], url: string) =>
    invoke<number>("review_create_tasks", { id, number, indexes, url }),
  commentPreview: (id: number, number: number, indexes: number[]) =>
    invoke<CommentPreview>("review_comment_preview", { id, number, indexes }),
  postComment: (id: number, number: number, indexes: number[], body: string, repeat: boolean) =>
    invoke<CommentPosted>("review_post_comment", { id, number, indexes, body, repeat }),
  saveSummary: (id: number, number: number, markdown: string) => invoke<void>("save_summary", { id, number, markdown }),
  publishSummary: (id: number, number: number, mode: "comment" | "description") =>
    invoke<void>("publish_summary", { id, number, mode }),
  setOrgToken: (org: string, value: string) => invoke<string[]>("ai_set_org_token", { org, value }),
  setGitLabGroupToken: (group: string, value: string) => invoke<string[]>("ai_set_gitlab_group_token", { group, value }),
  commitMessage: (id: number) => invoke<string>("ai_commit_message", { id }),
  draftPr: (id: number, base: string) => invoke<PrDraft>("ai_draft_pr", { id, base }),
  createPr: (id: number, title: string, body: string, base: string, draft: boolean) =>
    invoke<Pull>("github_create_pr", { id, title, body, base, draft }),
  ciRuns: (id: number, branch: string | null = null) => invoke<CiRun[]>("ci_runs", { id, branch }),
  ciRunJobs: (id: number, runId: number) => invoke<CiJob[]>("ci_run_jobs", { id, runId }),
  dailyContext: (hours = 24) => invoke<DailyContext>("daily_context", { hours }),
  dailyStandup: (hours = 24, extraNotes = "") => invoke<string>("ai_daily_standup", { hours, extraNotes }),
  githubIssues: (id: number, onlyMine = false) => invoke<GitHubIssue[]>("github_issues", { id, onlyMine }),
  importGithubIssue: (
    id: number,
    number: number,
    title: string,
    url: string,
    body: string,
    createBranch: boolean,
    base: string | null = null,
  ) => invoke<number>("import_github_issue", { id, number, title, url, body, createBranch, base }),
};

// Os pedidos demoram: ficam aqui, fora do React, para continuarem ao trocar de tela.
export type Job = { kind: AiKind; stage: string; chars: number; started: number; running: boolean; error: string | null };

const jobs = new Map<string, Job>();
const listeners = new Set<() => void>();
let version = 0;

const keyOf = (id: number, number: number, kind: AiKind) => `${id}:${number}:${kind}`;

function changed() {
  version++;
  listeners.forEach((l) => l());
}

listen<{ key: string; stage: string; chars: number }>("ai-progress", ({ payload }) => {
  const job = jobs.get(payload.key);
  if (!job?.running) return;
  jobs.set(payload.key, { ...job, stage: payload.stage, chars: payload.chars });
  changed();
});

export function startJob(id: number, number: number, kind: AiKind) {
  const key = keyOf(id, number, kind);
  if (jobs.get(key)?.running) return;
  jobs.set(key, { kind, stage: tr.aiSettings.preparing, chars: 0, started: Date.now(), running: true, error: null });
  changed();
  invoke("ai_run", { id, number, kind }).then(
    () => {
      jobs.delete(key);
      changed();
    },
    (e) => {
      const error = String(e);
      if (isBackendMessage(error, "aiCanceled")) jobs.delete(key);
      else jobs.set(key, { ...jobs.get(key)!, running: false, error });
      changed();
    },
  );
}

export const cancelJob = (id: number, number: number, kind: AiKind) => invoke("ai_cancel", { id, number, kind });

export function dismissJob(id: number, number: number, kind: AiKind) {
  jobs.delete(keyOf(id, number, kind));
  changed();
}

/** Redesenha quem usa sempre que um pedido muda. */
export function useJobs() {
  useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    () => version,
  );
  return (id: number, number: number, kind: AiKind) => jobs.get(keyOf(id, number, kind));
}

/** Como instalar cada ferramenta de IA. O app só mostra: quem roda é a pessoa. */
export const AI_INSTALL: Record<string, { windows: string; linux: string }> = {
  "claude-cli": { windows: "irm https://claude.ai/install.ps1 | iex", linux: "curl -fsSL https://claude.ai/install.sh | bash" },
  "cursor-cli": { windows: "irm 'https://cursor.com/install?win32=true' | iex", linux: "curl https://cursor.com/install -fsS | bash" },
  "codex-cli": { windows: "npm install -g @openai/codex", linux: "curl -fsSL https://chatgpt.com/codex/install.sh | sh" },
  "gemini-cli": { windows: "npm install -g @google/gemini-cli", linux: "npm install -g @google/gemini-cli" },
};
