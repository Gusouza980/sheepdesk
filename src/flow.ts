// Tarefas, colisões, publicação, servidores do time, incidentes e métricas: tipos e comandos.
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import type { Local, OrgStatus, View } from "./org";
import { tr } from "./i18n";

export type TaskMode = "issues" | "link";
export type Method = "tag" | "branch" | "manual";
export type Environment = { id: string; project_id: string; name: string; method: Method; ref: string; source: string; published_sha: string | null; published_at: string | null };
export type ServerPlace = "producao" | "homologacao" | "teste";
export type Shared = { name: string; host: string; port: number; environment: ServerPlace; log_dirs: string[]; db_engine: "" | "postgres" | "mysql" | "mariadb"; db_name: string };
export type TeamServer = Shared & { id: string; project_id: string | null };
export const LEVELS = ["critical", "high", "medium", "low"] as const;
export type Level = (typeof LEVELS)[number];
export type Incident = { id: string; project_id: string; title: string; environment: string; severity: Level; created_by: string | null; owner_id: string | null; opened_at: string; closed_at: string | null };

/** O que o banco da organização guarda sobre tudo isto. */
export type DeliveryState = {
  tasks: { project_id: string | null; mode: TaskMode; url: string }[];
  environments: Environment[];
  servers: TeamServer[];
  incidents: Incident[];
};

export type TaskPull = { number: number; title: string; url: string; draft: boolean };
export type Task = { number: number; title: string; url: string; body: string; author: string; assignees: string[]; labels: string[]; updated_at: string; pulls: TaskPull[] };
export type Board = { project: string; mode: TaskMode; url: string; forge: string; me: string; connected: boolean; tasks: Task[]; more: boolean; error: string | null };
export type NewTask = { project: string; title: string; body: string; assignee: string | null };
export type TaskPreview = { title: string; body: string; repo: string; forge: string; hidden: boolean; token: string };
export type Start = { local: number | null; name: string; current: string; dirty: boolean; detached: boolean; base: string; branch: string; exists: boolean };

export type Side = { number: number | null; title: string; url: string; author: string; branch: string; mine: boolean };
export type Collisions = {
  project: string;
  here: [string, number] | null;
  hits: { pull: Side; files: string[]; total: number }[];
  pairs: { a: Side; b: Side; files: string[]; total: number }[];
  partial: boolean;
  error: string | null;
  branches_error: string | null;
};

export type DeployRow = { sha: string; number: number | null; title: string; url: string; at: number };
export type Deploy = { id: string; published: string; source: string; rows: DeployRow[]; more: boolean; ahead: number; error: string | null };

export type IncidentTexts = { title: string; environment: string; severity: Level; owner: string | null; error: string; cause: string; fix: string };
export type NoteKind = "note" | "log" | "investigation";
export type IncidentNote = { id: string; author_id: string | null; kind: NoteKind | "opened" | "closed" | "reopened"; body: string; at: string };
export type IncidentBody = Incident & { error: string; cause: string; fix: string; updated_at: string; notes: IncidentNote[] };
export type Solution = { id: string; project_id: string; title: string; environment: string; severity: Level; error: string; cause: string; fix: string; closed_at: string; hits: number };
export type Investigation = { id: string; server: string; question: string; created_at: number; text: string };

export type Flow =
  | { state: "few_pulls" | "few_people" }
  | { state: "ok"; pulls: number; first_review: number | null; to_merge: number; no_changes: number; rounds: number; lines: number; partial: boolean };
export type Metrics = { all: Flow; projects: { project: string; flow: Flow | null; error: string | null }[] };

export const flowApi = {
  tasks: () => invoke<Board[]>("org_tasks"),
  people: (project: string) => invoke<string[]>("org_task_people", { project }),
  previewTask: (draft: NewTask) => invoke<TaskPreview>("org_task_preview", { draft }),
  createTask: (draft: NewTask, token: string) => invoke<Task>("org_task_create", { draft, token }),
  assign: (project: string, number: number, user: string, seen: string[]) => invoke<string[]>("org_task_assign", { project, number, user, seen }),
  closeTask: (project: string, number: number, seen: string[]) => invoke("org_task_close", { project, number, seen }),
  place: (project: string, number: number, title: string) => invoke<Start>("org_task_place", { project, number, title }),
  start: (project: string, branch: string) => invoke<Start>("org_task_start", { project, branch }),
  collisions: () => invoke<Collisions[]>("org_collisions"),
  deploys: (project: string) => invoke<Deploy[]>("org_deploys", { project }),
  serversHere: () => invoke<Record<string, number>>("org_servers_here"),
  importServer: (args: { id: string; user: string; keyPath: string; dbUser: string }) => invoke<number>("org_server_import", args),
  previewIncident: (project: string, texts: IncidentTexts) => invoke<{ texts: IncidentTexts; hidden: string[]; token: string }>("org_incident_preview", { project, texts }),
  openIncident: (project: string, texts: IncidentTexts, token: string) => invoke<{ id: string; status: OrgStatus }>("org_incident_open", { project, texts, token }),
  incident: (id: string) => invoke<IncidentBody>("org_incident_read", { id }),
  /** `sent` falso: algo foi trocado e nada saiu. Os textos voltam limpos, para conferir. */
  saveIncident: (id: string, seen: string, texts: IncidentTexts) => invoke<{ sent: boolean; texts: IncidentTexts; status: OrgStatus | null }>("org_incident_save", { id, seen, texts }),
  closeIncident: (id: string, closed: boolean) => invoke<OrgStatus>("org_incident_close", { id, closed }),
  removeIncident: (id: string) => invoke<OrgStatus>("org_incident_delete", { id }),
  previewNote: (id: string, kind: NoteKind, body: string) => invoke<{ body: string; hidden: boolean; token: string }>("org_incident_note_preview", { id, kind, body }),
  addNote: (id: string, kind: NoteKind, body: string, token: string) => invoke("org_incident_note", { id, kind, body, token }),
  removeNote: (note: string) => invoke("org_incident_note_delete", { note }),
  investigations: (project: string) => invoke<Investigation[]>("org_incident_investigations", { project }),
  solutions: (text: string, suggest: boolean) => invoke<Solution[]>("org_solutions", { text, suggest }),
  metrics: (projects: string[], days: number) => invoke<Metrics>("org_flow", { projects, days }),
};

// A última leitura fica na memória: voltar à tela não espera a rede nem gasta o limite do GitHub/GitLab.
const cache = new Map<string, { at: number; data: unknown }>();
const FRESH = 120_000;

/** Lê ao entrar, se a última leitura envelheceu. `key` diz o que está sendo lido e de que organização. */
export function useLoad<T>(key: string, read: () => Promise<T>) {
  const known = cache.get(key) as { at: number; data: T } | undefined;
  const [, redraw] = useState(0);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const now = useRef(key);
  now.current = key;
  const from = useRef(read);
  from.current = read;
  const load = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const data = await from.current();
      cache.set(key, { at: Date.now(), data });
    } catch (e) {
      if (now.current === key) setError(String(e));
    }
    // Uma resposta que chegou depois de trocar de filtro fica guardada, mas não mexe na tela.
    if (now.current === key) setLoading(false);
    redraw((n) => n + 1);
  }, [key]);
  useEffect(() => {
    setError("");
    setLoading(false);
    const last = cache.get(key);
    if (!last || Date.now() - last.at > FRESH) void load();
  }, [key, load]);
  const change = useCallback((data: T) => {
    cache.set(key, { at: cache.get(key)?.at ?? 0, data });
    redraw((n) => n + 1);
  }, [key]);
  return { data: known?.data ?? null, error, loading, load, change };
}

/** Um pedido por vez, com o erro ao lado do botão que o fez. */
export function useWork() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const run = useCallback(async (work: () => Promise<unknown>) => {
    setBusy(true);
    setError("");
    try {
      await work();
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  }, []);
  return { busy, error, run, setError };
}

export const folderOf = (local: Local[], project: string) => {
  const l = local.find((x) => x.project === project);
  return l?.linked ?? l?.matches[0] ?? null;
};
export const projectName = (view: View, id: string | null) => view.projects.find((p) => p.id === id)?.name ?? "?";
/** Quem vê o projeto. O banco confere de novo. */
export const peopleOf = (view: View, project: string) => {
  const p = view.projects.find((x) => x.id === project);
  return view.members.filter((m) => p && (p.everyone || m.role !== "dev" || view.teams.some((t) => p.teams.includes(t.id) && t.members.some((x) => x.user_id === m.user_id))));
};
export const levelName = (l: Level) => tr.flow[l];
export const placeName = (e: ServerPlace) => ({ producao: tr.flow.production, homologacao: tr.flow.staging, teste: tr.flow.testing })[e];
