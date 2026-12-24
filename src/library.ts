// Biblioteca de skills da organização e kit dos projetos: tipos, comandos e o que está desatualizado aqui.
import { invoke } from "@tauri-apps/api/core";
import type { AiId, SkillTarget } from "./agentSkills";
import type { OrgStatus, View } from "./org";
import { canSetStandards } from "./team";
import { tr } from "./i18n";

export type Approval = "never" | "scripts" | "always";
export type VersionStatus = "pending" | "approved" | "rejected" | "withdrawn";
export type SkillVersion = {
  id: string;
  number: number;
  hash: string;
  description: string;
  changelog: string;
  files: number;
  bytes: number;
  runs_code: boolean;
  status: VersionStatus;
  author_id: string;
  created_at: string;
  decided_by: string | null;
  decided_at: string | null;
  withdrawn_at: string | null;
  reason: string;
};
export type LibrarySkill = {
  id: string;
  team_id: string | null;
  project_id: string | null;
  name: string;
  created_by: string;
  archived: boolean;
  /** Quem usa este computador aprova, arquiva e retira nesta skill. */
  manages: boolean;
  /** Da mais nova para a mais antiga. */
  versions: SkillVersion[];
};
export type KitSkill = { project_id: string; skill_id: string; version_id: string };
export type LibraryState = { approval: Approval; skills: LibrarySkill[]; kit: KitSkill[] };

export type Here = {
  skill: string;
  name: string;
  root_id: string;
  ai: AiId;
  place: string;
  project_id: number | null;
  path: string;
  state: "installed" | "modified" | "other" | "link" | "gone";
  version: string | null;
  number: number | null;
  pinned: boolean;
};
export type LocalLibrary = { here: Here[]; targets: SkillTarget[] };

export type FileFlag = "script" | "commands" | "binary" | "hidden" | "network" | "credentials";
export type FileReview = {
  path: string;
  size: number;
  state: "added" | "changed" | "removed" | "same";
  text: string | null;
  diff: string | null;
  flags: FileFlag[];
  sha256: string;
};
export type PublishPlan = {
  name: string;
  description: string;
  hash: string;
  bytes: number;
  runs_code: boolean;
  files: FileReview[];
  against: number | null;
  left_out: { path: string; why: "secret" | "link" | "junk" | "special" }[];
  suspects: { path: string; line: number; preview: string }[];
  problems: string[];
};
export type VersionReview = { version: string; hash: string; against: number | null; files: FileReview[] };
export type Place = { root_id: string; path: string; state: "new" | "same" | "clean" | "modified" | "other" | "link"; seen_by: AiId[]; token: string; base: string };
export type ItemPlan = {
  version: string;
  skill: string;
  name: string;
  number: number;
  hash: string;
  runs_code: boolean;
  changes: [number, string][];
  places: Place[];
  reviews: { base: string; files: FileReview[] }[];
};
export type Chosen = { version: string; root_id: string; token: string; overwrite: boolean };
export type Done = { version: string; name: string; root_id: string; error: string | null; replaced: string | null };
export type RulesFile = "AGENTS.md" | "CLAUDE.md";
export type RulesPlan = { file: RulesFile; path: string; state: "absent" | "outdated" | "current"; diff: string; token: string };

export const libraryApi = {
  local: () => invoke<LocalLibrary>("library_local"),
  pin: (skill: string, rootId: string, pinned: boolean) => invoke<LocalLibrary>("library_pin", { skill, rootId, pinned }),
  publishPlan: (id: string, skill: string | null) => invoke<PublishPlan>("library_publish_plan", { id, skill }),
  publish: (publish: { id: string; skill: string | null; team: string | null; project: string | null; changelog: string; hash: string; checked: boolean }) =>
    invoke<{ number: number; pending: boolean; status: OrgStatus }>("library_publish", { publish }),
  review: (version: string) => invoke<VersionReview>("library_review", { version }),
  installPlan: (versions: string[], roots: string[]) => invoke<ItemPlan[]>("library_install_plan", { versions, roots }),
  install: (items: Chosen[]) => invoke<Done[]>("library_install", { items }),
  rulesPlan: (project: string, file: RulesFile) => invoke<RulesPlan>("library_rules_plan", { project, file }),
  rulesWrite: (project: string, file: RulesFile, token: string) => invoke<RulesPlan>("library_rules_write", { project, file, token }),
};

export const latest = (s: LibrarySkill) => s.versions.find((v) => v.status === "approved") ?? null;

/** De quem é a skill: a organização, um time ou um projeto. */
export function scopeName(view: View, s: { team_id: string | null; project_id: string | null }) {
  if (s.team_id) return tr.library.scopeTeam(view.teams.find((t) => t.id === s.team_id)?.name ?? "?");
  if (s.project_id) return tr.library.scopeProject(view.projects.find((p) => p.id === s.project_id)?.name ?? "?");
  return tr.team.wholeOrg;
}

/** Publicar aqui já deixa disponível? O banco confere de novo. */
export function managesScope(status: OrgStatus, view: View, team: string | null, project: string | null) {
  if (project) return canSetStandards(status, view, project);
  if (canSetStandards(status, view, null)) return true;
  return !!team && !!view.teams.find((t) => t.id === team)?.members.some((m) => m.user_id === status.user_id && m.role === "lead");
}

/** Uma versão e onde colocá-la. Sem lugares: a pessoa escolhe. */
export type Job = { version: string; roots: string[] | null };

/**
 * O que está instalado aqui e tem versão nova. Dentro de um projeto, vale a versão do kit dele, se houver.
 * `folders`: a pasta deste computador de cada projeto da equipe.
 */
export function updates(library: LibraryState, here: Here[], folders: Map<string, number>): Job[] {
  const out = new Map<string, string[]>();
  for (const h of here) {
    if (h.state !== "installed" || h.pinned) continue;
    const skill = library.skills.find((s) => s.id === h.skill);
    if (!skill || skill.archived) continue;
    const kit = h.project_id === null ? undefined : library.kit.find((k) => k.skill_id === skill.id && folders.get(k.project_id) === h.project_id);
    const want = kit ? skill.versions.find((v) => v.id === kit.version_id && v.status === "approved") : latest(skill);
    const now = skill.versions.find((v) => v.id === h.version);
    // A versão instalada pode ser mais nova que a disponível (retirada): isso vira outro aviso.
    if (!want || !now || want.hash === now.hash || (!kit && want.number < now.number)) continue;
    out.set(want.id, [...(out.get(want.id) ?? []), h.root_id]);
  }
  return [...out].map(([version, roots]) => ({ version, roots }));
}

export type KitState = "ok" | "missing" | "outdated" | "changed" | "unavailable";
export type KitRow = { skill: LibrarySkill; version: SkillVersion; state: KitState; places: Here[] };

/** Como o kit de um projeto está neste computador: vale a skill global ou a da pasta do projeto. */
export function kitRows(library: LibraryState, here: Here[], project: string, folder: number | null): KitRow[] {
  return library.kit
    .filter((k) => k.project_id === project)
    .flatMap((k) => {
      const skill = library.skills.find((s) => s.id === k.skill_id);
      const version = skill?.versions.find((v) => v.id === k.version_id);
      if (!skill || !version) return [];
      const places = here.filter((h) => h.skill === skill.id && h.state !== "gone" && (h.project_id === null || h.project_id === folder));
      const same = places.some((h) => h.state === "installed" && skill.versions.find((v) => v.id === h.version)?.hash === version.hash);
      const state: KitState = skill.archived || version.status !== "approved" ? "unavailable"
        : same ? "ok"
        : places.some((h) => h.state === "installed") ? "outdated"
        : places.length ? "changed"
        : "missing";
      return [{ skill, version, state, places }];
    });
}
