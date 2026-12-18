// Investigar por IA: tipos e chamadas ao backend. Somente leitura.
import { invoke } from "@tauri-apps/api/core";
import type { CommitView } from "./servers";

export type InvestigationItem = {
  n: number;
  source: "servidor" | "local";
  tool: string;
  summary: string;
  args: Record<string, unknown> | null;
  output: string;
  ok: boolean;
  ms: number;
  bytes: number;
  at: number;
};
export type InvestigationReport = {
  cause: string;
  confidence: "alta" | "media" | "baixa";
  evidence: { text: string; calls: number[] }[];
  files: { path: string; lines: string; why: string }[];
  next_steps: string[];
};
export type InvestigationSession = {
  id: string;
  server_id: number;
  project_id: number;
  status: "rodando" | "aguardando" | "parado" | "erro";
  messages: { role: "voce" | "ia" | "sistema"; text: string; at: number }[];
  timeline: InvestigationItem[];
  report: InvestigationReport | null;
  report_id: string | null;
  error: string | null;
  started_at: number;
  calls: number;
  bytes: number;
  max_calls: number;
  max_bytes: number;
  max_seconds: number;
  commit: CommitView | null;
  local_head: string | null;
};
export type SavedInvestigation = {
  id: string;
  server_id: number;
  project_id: number;
  question: string;
  report: InvestigationReport;
  timeline: InvestigationItem[];
  commit_info: string;
  status: string;
  created_at: number;
};

export const investigateApi = {
  support: () => invoke<{ ok: boolean; reason: string | null }>("investigate_support"),
  start: (serverId: number, projectId: number, question: string, confirmProduction: boolean) =>
    invoke<InvestigationSession>("investigate_start", { serverId, projectId, question, confirmProduction }),
  send: (id: string, message: string) => invoke<InvestigationSession>("investigate_send", { id, message }),
  state: (id: string) => invoke<InvestigationSession>("investigate_state", { id }),
  current: (serverId: number) => invoke<InvestigationSession | null>("investigate_current", { serverId }),
  stop: (id: string) => invoke<InvestigationSession>("investigate_stop", { id }),
  history: (serverId: number, projectId: number | null) => invoke<SavedInvestigation[]>("investigate_history", { serverId, projectId }),
  remove: (id: string) => invoke<void>("investigate_delete", { id }),
  texts: (id: string) => invoke<{ title: string; notes: string; fix_prompt: string }>("investigate_texts", { id }),
};
