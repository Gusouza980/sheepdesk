// Configurações da equipe: arquivos do projeto que alguém publica encriptados e quem chega puxa.
import { invoke } from "@tauri-apps/api/core";
import type { OrgStatus } from "./org";
import { tr } from "./i18n";

export type FileKind = "env" | "text" | "binary";
export type GitState = "ignored" | "exposed" | "tracked" | "no_git";
export type Personal = { name: string; note: string };
/** Um computador que assinou uma liberação e ninguém confirmou aqui. */
export type Confirm = { user: string; code: string };
export type Computer = { device: string; user: string; computer: string; code: string; at: string; here: boolean; eligible: boolean };
export type ConfigSummary = {
  project: string;
  /** Zero: o projeto não tem configurações. */
  number: number;
  author: string;
  at: string;
  publishes: boolean;
  mine: "none" | "requested" | "released";
  requests: Computer[];
  released: Computer[];
  /** Quem publica sem editar o projeto. */
  publishers: string[];
  /** Quem saiu e conhecia valores que ninguém deu por trocados. */
  left: { user: string; name: string; numbers: number[] }[];
  undo: string[];
};
export type ConfigOverview = { code: string; vault: string; projects: ConfigSummary[] };

export type Start = { candidates: { path: string; size: number; git: GitState }[]; last: string[]; closed: boolean; confirm: Confirm | null };
export type Source = {
  path: string;
  kind: FileKind;
  size: number;
  git: GitState;
  runs: string[];
  vars: { name: string; value: string; personal: boolean; note: string }[];
  text: string | null;
  raw: string | null;
  personal: Personal[];
  lost: string[];
};
export type Loaded = { path: string; source: Source | null; error: string };
export type Selected = { path: string; text?: string; personal: Personal[] };
export type Receiver = { device: string; user: string; computer: string; code: string; problem: "" | "left" | "unknown" | "tampered"; by: Confirm | null };
export type PublishPlan = {
  number: number;
  files: { path: string; kind: FileKind; size: number; sha256: string; git: GitState; runs: string[]; state: "new" | "changed" | "same"; text: string | null }[];
  personal: Personal[];
  notices: { kind: "lost" | "repeats"; name: string; path: string }[];
  dropped: string[];
  receivers: Receiver[];
  compared: boolean;
  token: string;
};

export type Choice = { path: string; take: boolean; replace: string[] };
export type Line = { name: string; state: "new" | "filled" | "same" | "differs" | "replaced" | "kept" | "empty"; mine: string; team: string; /** Só a equipe mudou: o daqui ainda é o da versão anterior. */ behind: boolean };
export type Change = { path: string; state: "new" | "changed" | "removed"; added: string[]; changed: string[]; removed: string[] };
export type Exposed = { path: string; name: string; state: "same" | "unsure" | "removed" | "changed"; secret: boolean };
/** O que alguém que saiu conhecia. `closed`: versões que este computador não abre. */
export type Left = { number: number; items: Exposed[]; closed: number[]; now: number; confirm: Confirm | null };
export type Incoming = {
  path: string;
  kind: FileKind;
  size: number;
  sha256: string;
  git: GitState;
  runs: string[];
  state: "new" | "same" | "differs";
  behind: boolean;
  problem: string;
  take: boolean;
  text: string | null;
  diff: string | null;
  lines: Line[];
  needs: string[];
  blocked: string[];
};
export type Opened = { state: "open"; number: number; author: string; by: string; /** A versão que esta máquina já tinha. Zero: sem comparação. */ since: number; changes: Change[]; personal: Personal[]; files: Incoming[]; token: string };
export type Pull = Opened | ({ state: "confirm" } & Confirm);
export type Written = { path: string; error: string };

export const configsApi = {
  overview: () => invoke<ConfigOverview>("org_config_overview"),
  request: (project: string) => invoke<OrgStatus>("org_config_request", { project }),
  confirm: (project: string, code: string) => invoke<void>("org_config_confirm", { project, code }),
  release: (project: string, device: string, code: string) => invoke<{ confirm: Confirm | null; status: OrgStatus }>("org_config_release", { project, device, code }),
  revoke: (project: string, device: string) => invoke<OrgStatus>("org_config_revoke", { project, device }),
  remove: (project: string, number: number) => invoke<OrgStatus>("org_config_delete", { project, number }),
  removeDevice: (device: string) => invoke<OrgStatus>("org_config_remove_device", { device }),
  publisher: (project: string, user: string, allowed: boolean) => invoke<OrgStatus>("org_config_publisher", { project, user, allowed }),
  left: (project: string, user: string) => invoke<Left>("org_config_left", { project, user }),
  settle: (project: string, user: string, number: number) => invoke<OrgStatus>("org_config_settle", { project, user, number }),
  start: (project: string) => invoke<Start>("org_config_start", { project }),
  sources: (project: string, paths: string[]) => invoke<Loaded[]>("org_config_sources", { project, paths }),
  publishPlan: (project: string, files: Selected[], skip: string[]) => invoke<PublishPlan>("org_config_publish_plan", { project, files, skip }),
  publish: (project: string, files: Selected[], skip: string[], token: string) => invoke<OrgStatus>("org_config_publish", { project, files, skip, token }),
  pull: (project: string, choices: Choice[] | null, values: Record<string, string>) => invoke<Pull>("org_config_pull", { project, choices, values }),
  write: (project: string, choices: Choice[], values: Record<string, string>, token: string, hide: string[]) => invoke<Written[]>("org_config_write", { project, choices, values, token, hide }),
  undo: (project: string) => invoke<Written[]>("org_config_undo", { project }),
};

/** Por que um arquivo pode executar algo, por extenso. */
export function runsText(runs: string[]) {
  const names = runs.filter((r) => r.startsWith("variable:")).map((r) => r.slice(9));
  if (names.length) return tr.configs.runsVariable(names.join(", "));
  return runs.includes("tool") ? tr.configs.runsTool : tr.configs.runsCode;
}
