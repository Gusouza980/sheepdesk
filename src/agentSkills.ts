import { invoke } from "@tauri-apps/api/core";
import { list, locale, tr } from "./i18n";

export type AiId = "claude" | "codex" | "cursor" | "gemini";
export type AiStatus = "on" | "off" | "partial" | "manual" | "ignored" | "unknown";
export type Origin = "user" | "project" | "plugin" | "synced" | "system";

export type AiState = {
  ai: AiId;
  status: AiStatus;
  note: string;
  can_toggle: boolean;
  how: string;
  revision: string;
  effects: string[];
  tokens: number;
};

export type Problem = { level: "error" | "warn"; text: string };

export type AgentSkill = {
  id: string;
  root_id: string;
  name: string;
  folder: string;
  description: string;
  tool: string;
  origin: Origin;
  project_id: number | null;
  project_name: string | null;
  home_label: string;
  path: string;
  link: { target: string; broken: boolean; outside: boolean } | null;
  plugin: { key: string; name: string } | null;
  ais: AiState[];
  same_name: string[];
  divergent: boolean;
  linked_from: string[];
  manual_only: boolean;
  body_tokens: number;
  files: number;
  scripts: number;
  hidden: number;
  problems: Problem[];
  read_only: string;
  removable: boolean;
  modified_at: number;
};

export type SkillTarget = {
  root_id: string;
  ai: AiId;
  path: string;
  project_id: number | null;
  place: string;
  seen_by: AiId[];
};

export type Inventory = {
  skills: AgentSkill[];
  targets: SkillTarget[];
  ais: { id: AiId; present: boolean; skills: number; unknown: number; tokens: number }[];
  notices: string[];
  links: boolean;
};

export type Usage = { skill: string; ai: AiId; last: number; count: number };
export type SkillFile = { path: string; size: number; script: boolean; link: boolean; broken: boolean };
export type SkillDetail = { text: string; body: string; revision: string; files: SkillFile[]; hidden: number; truncated: boolean };
export type FileText = { text: string | null; size: number; truncated: boolean };
export type Written = { path: string; backup: string | null };
export type ShareMode = "copy" | "link";
export type SharePlan = {
  mode: ShareMode;
  from: string;
  to: string;
  files: SkillFile[];
  bytes: number;
  hidden: number;
  skipped_links: string[];
  conflict: "same" | "different" | null;
  seen_by: AiId[];
  warnings: string[];
  token: string;
};
export type TrashItem = {
  id: string;
  name: string;
  path: string;
  removed_at: number;
  reason: "removida" | "substituida";
  link: string | null;
};

export const agentSkills = {
  inventory: () => invoke<Inventory>("agent_skills_inventory"),
  usage: () => invoke<Usage[]>("agent_skills_usage"),
  detail: (id: string) => invoke<SkillDetail>("agent_skill_detail", { id }),
  file: (id: string, path: string) => invoke<FileText>("agent_skill_file", { id, path }),
  validate: (text: string, folder: string) => invoke<Problem[]>("agent_skill_validate", { text, folder }),
  toggle: (id: string, ai: AiId, enabled: boolean, revision: string) =>
    invoke<Written>("agent_skill_toggle", { id, ai, enabled, revision }),
  create: (target: string, name: string, description: string, body: string) =>
    invoke<string>("agent_skill_create", { target, name, description, body }),
  save: (id: string, text: string, revision: string) => invoke<Written>("agent_skill_save", { id, text, revision }),
  sharePlan: (id: string, target: string, mode: ShareMode) => invoke<SharePlan>("agent_skill_share_plan", { id, target, mode }),
  shareApply: (id: string, target: string, mode: ShareMode, token: string, overwrite: boolean) =>
    invoke<{ id: string; replaced: string | null }>("agent_skill_share_apply", { id, target, mode, token, overwrite }),
  remove: (id: string) => invoke<TrashItem>("agent_skill_remove", { id }),
  trash: () => invoke<TrashItem[]>("agent_skills_trash"),
  restore: (id: string) => invoke<TrashItem>("agent_skill_restore", { id }),
  purge: (id: string) => invoke<void>("agent_skill_purge", { id }),
};

export const AI_NAME: Record<AiId, string> = { claude: "Claude Code", codex: "Codex", cursor: "Cursor", gemini: "Gemini" };
export const AI_SHORT: Record<AiId, string> = { claude: "Claude", codex: "Codex", cursor: "Cursor", gemini: "Gemini" };

export const STATUS_NAME: Record<AiStatus, string> = {
  get on() { return tr.agentSkills.on; },
  get off() { return tr.agentSkills.off; },
  get partial() { return tr.agentSkills.nameOnly; },
  get manual() { return tr.agentSkills.onlyWhenCalled; },
  get ignored() { return tr.agentSkills.notLoaded; },
  get unknown() { return tr.agentSkills.statusNotConfirmed; },
};

export const ORIGIN_NAME: Record<Origin, string> = {
  get user() { return tr.agentSkills.yours; },
  get project() { return tr.agentSkills.fromTheProject; },
  get plugin() { return tr.agentSkills.fromAPlugin; },
  get synced() { return tr.agentSkills.fromClaudeAi; },
  get system() { return tr.agentSkills.builtIn; },
};

export function joinNames(items: string[]) {
  return list(items);
}

export function tokens(n: number) {
  if (n < 1000) return `~${n} tokens`;
  return tr.agentSkills.kTokens((n / 1000).toLocaleString(locale(), { maximumFractionDigits: 1 }));
}

export function bytes(n: number) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
  return `${(n / 1024 / 1024).toLocaleString(locale(), { maximumFractionDigits: 1 })} MB`;
}

export function when(seconds: number) {
  const diff = Date.now() / 1000 - seconds;
  if (diff < 3600) return tr.agentSkills.lessThan1HourAgo;
  if (diff < 86400) return tr.common.hAgo(Math.floor(diff / 3600));
  if (diff < 30 * 86400) {
    const days = Math.floor(diff / 86400);
    return days === 1 ? tr.agentSkills.n1DayAgo : tr.agentSkills.daysAgo(days);
  }
  return tr.agentSkills.onDate(new Date(seconds * 1000).toLocaleDateString(locale()));
}

/** A mesma regra do backend, para avisar enquanto a pessoa digita. O backend confere de novo. */
export function nameProblem(name: string): string {
  if (!name) return "";
  if (name.length > 64) return tr.agentSkills.useUpTo64Characters;
  if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(name)) return tr.agentSkills.useOnlyLowercaseLettersWithoutAccents;
  return "";
}
