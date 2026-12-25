// O que as telas de sessões de IA têm em comum: nomes, modos de permissão, branch sugerida e datas.
import { locale, tr } from "./i18n";

export const AGENTS: { id: string; label: string }[] = [
  { id: "claude", label: "Claude Code" },
  { id: "codex", label: "Codex" },
  { id: "cursor", label: "Cursor" },
  { id: "gemini", label: "Gemini" },
];

export const PERMISSION_MODES: { id: "plan" | "default" | "auto"; label: string; badge: string; hint: string }[] = [
  {
    id: "plan",
    get label() { return tr.aiSessions.readOnlyPlan; },
    get badge() { return tr.aiSessions.readOnly; },
    get hint() { return tr.aiSessions.analyzesAndProposesChangesWithoutAutomatically; },
  },
  {
    id: "default",
    get label() { return tr.aiSessions.defaultWithConfirmations; },
    get badge() { return tr.common.default2; },
    get hint() { return tr.aiSessions.asksForApprovalBeforeRunningCommands; },
  },
  {
    id: "auto",
    get label() { return tr.aiSessions.autonomousInIsolatedWorktree; },
    get badge() { return tr.aiSessions.autonomous; },
    get hint() { return tr.aiSessions.runsWithFullAutonomyInsideIsolated; },
  },
];

export function agentLabel(agent: string): string {
  const found = AGENTS.find((a) => a.id === agent);
  return found ? found.label : agent;
}

export function permissionInfo(mode: string) {
  const found = PERMISSION_MODES.find((m) => m.id === mode);
  if (found) return found;
  return { id: mode, label: mode, badge: mode, hint: "" };
}

export function slugify(raw: string): string {
  return raw
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 32)
    .replace(/-+$/, "");
}

export function suggestBranchName(prompt?: string): string {
  const slug = prompt ? slugify(prompt) : "";
  if (slug) return `ai/feat-${slug}`;
  const stamp = new Date().toISOString().slice(11, 16).replace(":", "");
  return `ai/feat-${stamp}`;
}

export function formatTimestamp(ts: number): string {
  if (!ts) return tr.common.now;
  const ms = ts < 1_000_000_000_000 ? ts * 1000 : ts;
  const diffSec = Math.max(0, Math.floor((Date.now() - ms) / 1000));
  if (diffSec < 60) return tr.common.now;
  if (diffSec < 3600) return tr.common.minAgo(Math.floor(diffSec / 60));
  if (diffSec < 86400) return tr.common.hAgo(Math.floor(diffSec / 3600));
  return new Date(ms).toLocaleDateString(locale());
}
