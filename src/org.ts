import { invoke } from "@tauri-apps/api/core";
import { language, locale, tr } from "./i18n";
import type { Mfa } from "./RemoteMfa";
import type { Approval, LibraryState, VersionStatus } from "./library";
import type { DeliveryState, Method, NoteKind, Shared, TaskMode } from "./flow";
import type { WorkState } from "./work";
import type { Dismissed, Policy, ReviewState } from "./team";
import type { Severity } from "./ai";

export type Role = "admin" | "lead" | "dev";
export type TeamRole = "lead" | "dev";
export type Schema =
  | { state: "unknown" | "missing" | "current" }
  | { state: "outdated" | "newer" | "app_too_old"; version: number };

export type Member = { user_id: string; name: string; email: string; role: Role; joined_at: string };
export type Team = { id: string; name: string; members: { user_id: string; role: TeamRole }[] };
export type TeamProject = { id: string; name: string; repo_key: string; clone_url: string; everyone: boolean; teams: string[] };
export type Invite = { id: string; email: string; role: Role; team_id: string | null; team_role: TeamRole; expires_at: string; expired: boolean };
export type Audit = { id: number; at: string; actor_name: string; event: string; target: string; details: Record<string, never> };

export type View = {
  organization: { id: string; name: string; require_mfa: boolean; created_at: string };
  members: Member[];
  teams: Team[];
  projects: TeamProject[];
  invites: Invite[];
  audit: Audit[];
  /** Vazio enquanto o banco da organização está na versão 1. */
  review?: ReviewState | null;
  /** Vazio até a versão 3. */
  skills?: LibraryState | null;
  /** Vazio até a versão 4. */
  work?: WorkState | null;
  /** Vazio até a versão 5. */
  delivery?: DeliveryState | null;
  /** Vazio até a versão 6. O resumo para a tela vem de `configsApi.overview`. */
  configs?: object | null;
};

export type Membership = { id: string; name: string; role: Role; mfa_required: boolean };

export type OrgStatus = {
  server_url: string;
  server_key: string;
  signed_in: boolean;
  email: string;
  user_id: string;
  needs_code: boolean;
  relogin: "two_steps" | "ended" | null;
  mfa: Mfa;
  schema: Schema;
  schema_required: number;
  orgs: Membership[];
  org: string;
  view: View | null;
  admin: { without_mfa: string[]; strangers: number } | null;
  read_at: number;
  offline: string | null;
  founder: string | null;
};

export type Checks = {
  schema: Schema;
  signups: boolean;
  email_login: boolean;
  confirm_email: boolean;
  anonymous: boolean;
  hook: "on" | "off" | "other" | "unknown" | null;
  hook_name: string;
};

export type Local = { project: string; linked: number | null; differs: boolean; matches: number[] };
export type AboutMe = { profile: Omit<Member, "user_id">; teams: { name: string; role: TeamRole }[]; audit: Audit[];
  claims?: { project: string; number: number; since: string }[];
  pre_reviews?: { project: string; branch: string; at: string; open_counts: Record<Severity, number>; dismissed: Dismissed[] }[];
  skills?: { name: string; number: number; status: VersionStatus; at: string }[];
  handoffs?: { id: string; title: string; project: string; sent: boolean; at: string; closed: boolean }[];
  replies?: { title: string; body: string; at: string }[];
  dailies?: { id: string; team: string; day: string; body: string; blockers: string }[];
  incidents?: { id: string; title: string; project: string; opened: boolean; owner: boolean; at: string; closed: boolean }[];
  incident_notes?: { title: string; kind: NoteKind | "opened" | "closed" | "reopened"; body: string; at: string }[];
  computers?: { id: string; name: string; at: string }[];
  configs?: { project: string; number: number; at: string }[];
  /** A partir da versão 7: as versões que a pessoa pôde abrir. */
  config_reads?: { project: string; numbers: number[] }[];
  /** A partir da versão 8. */
  recipes?: { project: string; at: string }[];
};

/** Executa um comando que devolve o estado novo; `false` se falhou (o erro já aparece na tela). */
export type Run = (command: string, args?: Record<string, unknown>) => Promise<boolean>;

/** As mudanças que o banco confere: uma por função dele. */
export type Action =
  | { kind: "update"; name: string; require_mfa: boolean }
  | { kind: "update_me"; name: string }
  | { kind: "revoke_invite"; invite: string }
  | { kind: "set_role"; user: string; role: Role }
  | { kind: "remove_member"; user: string }
  | { kind: "leave" }
  | { kind: "save_team"; team: string | null; name: string }
  | { kind: "delete_team"; team: string }
  | { kind: "set_team_member"; team: string; user: string; role: TeamRole | null }
  | { kind: "save_project"; project: string | null; name: string; address: string; everyone: boolean; teams: string[] }
  | { kind: "delete_project"; project: string }
  /** Tudo vazio: o projeto volta a usar o padrão da organização. */
  | ({ kind: "save_review_settings"; project: string | null } & { [K in keyof Policy]: Policy[K] | null })
  | { kind: "save_rule"; rule: string | null; project: string | null; body: string; source_url: string | null; active: boolean }
  | { kind: "delete_rule"; rule: string }
  | { kind: "claim_review"; project: string; number: number; take: boolean }
  | { kind: "release_review"; project: string; number: number }
  | { kind: "save_skill_settings"; approval: Approval }
  | { kind: "decide_skill"; version: string; hash: string; approve: boolean; reason: string }
  | { kind: "withdraw_skill"; version: string; reason: string }
  | { kind: "archive_skill"; skill: string; archived: boolean }
  | { kind: "delete_skill"; skill: string }
  /** Sem versão: tira do kit. */
  | { kind: "set_kit_skill"; project: string; skill: string; version: string | null }
  /** Sem `mode`: volta ao padrão. */
  | { kind: "save_task_settings"; project: string | null; mode: TaskMode | null; url: string }
  | { kind: "save_environment"; environment: string | null; project: string; name: string; method: Method; ref: string; source: string }
  | { kind: "delete_environment"; environment: string }
  | { kind: "mark_published"; environment: string; sha: string }
  | { kind: "save_server"; server: string | null; project: string | null; shared: Shared }
  | { kind: "delete_server"; server: string };

export const orgApi = {
  check: () => invoke<Checks>("org_check"),
  schemaSql: () => invoke<string>("org_schema_sql"),
  founderSql: (org: string, email: string) => invoke<string>("org_founder_sql", { org, email }),
  readInvite: (text: string) => invoke<{ url: string; email: string }>("org_read_invite", { text }),
  invite: (args: { email: string; role: Role; team: string | null; teamRole: TeamRole; days: number }) =>
    invoke<{ text: string; email: string; expires_at: string; status: OrgStatus }>("org_invite", args),
  aboutMe: () => invoke<AboutMe>("org_about_me"),
  local: () => invoke<Local[]>("org_local"),
  link: (project: string, local: number, force: boolean) => invoke("org_link", { project, local, force }),
  unlink: (project: string) => invoke("org_unlink", { project }),
  repoOf: (local: number) => invoke<{ address: string; name: string; alias: boolean }>("org_repo_of", { local }),
};

export const roleName = (role: Role) => tr.org[role];
export const guideUrl = () => `https://github.com/Gusouza980/sheepdesk/blob/main/docs/${language() === "en" ? "organization" : "organizacao"}.md`;

/** Supabase no próprio servidor? Pelo endereço, a menos que a pessoa tenha dito (há domínio próprio no hospedado). */
export function isSelfHosted(server: string) {
  if (!server || /^https:\/\/[a-z0-9]+\.supabase\.co$/.test(server)) return false;
  return localStorage.getItem(`org-hosting:${server}`) !== "hosted";
}
export const saySelfHosted = (server: string, own: boolean) => localStorage.setItem(`org-hosting:${server}`, own ? "own" : "hosted");

/** A página do painel do Supabase. No próprio servidor, o Studio abre no mesmo endereço, com o projeto "default". */
export function dashboard(server: string, page: string, own: boolean) {
  if (own) return `${server}/project/default/${page}`;
  const ref = /^https:\/\/([a-z0-9]+)\.supabase\.co$/.exec(server)?.[1];
  return ref ? `https://supabase.com/dashboard/project/${ref}/${page}` : "https://supabase.com/dashboard";
}

export const when = (at: string | number) =>
  new Date(typeof at === "number" ? at * 1000 : at).toLocaleString(locale(), { dateStyle: "short", timeStyle: "short" });
export const day = (at: string) => new Date(at).toLocaleDateString(locale());
