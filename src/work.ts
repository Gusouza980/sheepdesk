// Trabalho em equipe: entrar no time, passar o bastão e o daily. Tipos e comandos.
import { invoke } from "@tauri-apps/api/core";
import type { OrgStatus, View } from "./org";
import type { StepView } from "./setup";
import { tr } from "./i18n";

export type EnvVar = { file: string; name: string; note: string };
export type Handoff = {
  id: string;
  project_id: string;
  sender_id: string;
  to_user: string | null;
  /** Sem pessoa e sem time: os líderes. */
  to_team: string | null;
  kind: "handoff" | "help";
  title: string;
  branch: string;
  created_at: string;
  closed_at: string | null;
  replies: number;
};
export type WorkState = { env: (EnvVar & { project_id: string })[]; steps: { project_id: string; body: string }[]; /** A partir da versão 8. O conteúdo conferido vem de `workApi.recipe`. */ recipes?: object[]; handoffs: Handoff[] };
export type TeamRecipe = { number: number; author: string; at: string; steps: StepView[]; problem: string };

export type EnvFileState = {
  file: string;
  exists: boolean;
  example: string | null;
  missing: { name: string; note: string; default: string }[];
  git: "ignored" | "exposed" | "tracked" | "no_git";
  problem: string;
};
export type JoinEntry = {
  project: string;
  address: string;
  problem: string;
  local: number | null;
  path: string;
  differs: boolean;
  files: EnvFileState[];
  docker: boolean;
  steps: { id: string; text: string }[];
  setup: { id: string; steps: number; containers: boolean; problem: string; state: "new" | "changed" | "started" | "done" } | null;
  done: string[];
};
export type EnvValue = { name: string; value: string };
export type EnvPlan = { file: string; creates: boolean; from: string | null; lines: { name: string; text: string; how: "new" | "filled" }[]; kept: string[]; git: EnvFileState["git"]; token: string };
export type Containers = { local: number; command: string; folder: string; services: { name: string; image: string; ports: number[] }[]; files: [string, string][] };

export type HandoffTexts = { title: string; branch: string; problem: string; error: string; tried: string; summary: string };
export type HandoffDraft = HandoffTexts & { project: string; user: string | null; team: string | null; kind: Handoff["kind"] };
export type HandoffPreview = HandoffTexts & { hidden: string[]; token: string };
export type HandoffBody = HandoffTexts & { id: string; project_id: string; replies: { id: string; author_id: string; body: string; at: string }[] };
export type Place = { current: string; dirty: boolean; branch: "here" | "local" | "remote" | "missing" };
export type Conversation = { id: string; cli: string; title: string; updated_at: number };
export type Daily = { id: string; team_id: string; user_id: string; day: string; body: string; blockers: string };

export const workApi = {
  join: () => invoke<JoinEntry[]>("org_join_state"),
  mark: (project: string, step: string, done: boolean) => invoke<void>("org_join_mark", { project, step, done }),
  envPlan: (project: string, file: string, values: EnvValue[]) => invoke<EnvPlan>("org_env_plan", { project, file, values }),
  envWrite: (project: string, file: string, values: EnvValue[], token: string) => invoke<void>("org_env_write", { project, file, values, token }),
  containers: (project: string) => invoke<Containers>("org_containers_plan", { project }),
  envNames: (project: string) => invoke<EnvVar[]>("org_kit_env_names", { project }),
  saveEnv: (project: string, vars: EnvVar[]) => invoke<OrgStatus>("org_save_kit_env", { project, vars }),
  saveSteps: (project: string, body: string) => invoke<OrgStatus>("org_save_kit_steps", { project, body }),
  recipe: (project: string) => invoke<TeamRecipe | null>("org_recipe", { project }),
  publishRecipe: (project: string, hash: string, number: number) => invoke<OrgStatus>("org_publish_recipe", { project, hash, number }),
  removeRecipe: (project: string, number: number) => invoke<OrgStatus>("org_remove_recipe", { project, number }),

  preview: (draft: HandoffDraft) => invoke<HandoffPreview>("org_handoff_preview", { draft }),
  send: (draft: HandoffDraft, token: string) => invoke<OrgStatus>("org_handoff_send", { draft, token }),
  read: (id: string) => invoke<HandoffBody>("org_handoff_read", { id }),
  reply: (id: string, body: string) => invoke<{ sent: boolean; body: string; status: OrgStatus | null }>("org_handoff_reply", { id, body }),
  close: (id: string, closed: boolean) => invoke<OrgStatus>("org_handoff_close", { id, closed }),
  remove: (id: string) => invoke<OrgStatus>("org_handoff_delete", { id }),
  place: (local: number, branch: string) => invoke<Place>("org_handoff_place", { local, branch }),
  switchTo: (local: number, branch: string) => invoke<Place>("org_handoff_switch", { local, branch }),
  fetch: (local: number) => invoke<string>("git_sync", { id: local, action: "fetch" }),
  prompt: (id: string) => invoke<string>("org_handoff_prompt", { id }),
  conversations: (project: string) => invoke<Conversation[]>("org_handoff_conversations", { project }),
  summary: (project: string, id: string, cli: string) => invoke<string>("org_handoff_summary", { project, id, cli }),

  draft: (team: string) => invoke<{ day: string; body: string }>("org_daily_draft", { team }),
  publish: (team: string, day: string, body: string, blockers: string) => invoke<{ sent: boolean; body: string; blockers: string }>("org_daily_publish", { team, day, body, blockers }),
  removeDaily: (id: string) => invoke<void>("org_daily_delete", { id }),
  dailies: (day: string) => invoke<Daily[]>("org_dailies", { day }),
};

export const memberName = (view: View, id: string | null) => view.members.find((m) => m.user_id === id)?.name ?? tr.work.someone;

export function recipient(view: View, h: { to_user: string | null; to_team: string | null }) {
  if (h.to_user) return memberName(view, h.to_user);
  if (h.to_team) return view.teams.find((t) => t.id === h.to_team)?.name ?? tr.work.teams;
  return tr.work.leads;
}

/** Passagens abertas que esperam por esta pessoa. */
export const waiting = (view: View, me: string) => (view.work?.handoffs ?? []).filter((h) => !h.closed_at && h.sender_id !== me);

/** O dia do calendário deste computador, AAAA-MM-DD, `offset` dias à frente. */
export function localDay(offset = 0) {
  const d = new Date();
  d.setDate(d.getDate() + offset);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}
