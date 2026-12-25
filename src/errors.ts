// Central de erros: o que o Rust agrupou dos logs vigiados. Nada disto sai do computador.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import type { AiSessionView } from "./AiSessionsTab";
import { notify } from "./notifications";
import type { Environment, Server } from "./servers";
import { tr } from "./i18n";

export type ErrorStatus = "open" | "resolved" | "ignored";
export type ErrorItem = {
  id: number;
  owner: "project" | "server";
  owner_id: number;
  name: string;
  environment: Environment | "";
  source: string;
  kind: string;
  message: string;
  place: string;
  sample: string;
  status: ErrorStatus;
  mark: "new" | "back" | "";
  at_least: boolean;
  count: number;
  first_at: number;
  last_at: number;
  session_id: string | null;
};
export type ErrorCounts = { new: number; back: number; watching: boolean };
export type ErrorList = { items: ErrorItem[]; counts: ErrorCounts; stopped: string[] };
export type ErrorDetail = ErrorItem & {
  days: [string, number][];
  places: [string, number][];
  work: AiSessionView | null;
  projects: { id: number; name: string }[];
  ai_blocked: boolean;
  today: string;
};
export type SourceState = { source: string; state: string; detail: string; read_at: number; ok_at: number | null; gap: boolean; full: number };
export type ProjectWatch = {
  id: number;
  name: string;
  enabled: boolean;
  config: { docker: boolean; paths: string[] };
  has_compose: boolean;
  suggestions: string[];
  missing: boolean;
  sources: SourceState[];
};
export type ServerWatch = {
  id: number;
  name: string;
  environment: Environment;
  enabled: boolean;
  link: Server["link"];
  sources: { key: string; kind: string; value: string; on: boolean; state: SourceState | null }[];
};
export type Watches = { projects: ProjectWatch[]; servers: ServerWatch[]; notices: boolean; servers_off: boolean; max_groups: number };

export const errorsApi = {
  list: () => invoke<ErrorList>("errors_list"),
  count: () => invoke<ErrorCounts>("errors_count"),
  detail: (id: number) => invoke<ErrorDetail>("errors_detail", { id }),
  setStatus: (id: number, status: ErrorStatus) => invoke<void>("errors_set_status", { id, status }),
  see: (id: number | null) => invoke<void>("errors_see", { id }),
  fixPrompt: (id: number, projectId: number) => invoke<string>("errors_fix_prompt", { id, projectId }),
  explainText: (id: number, projectId: number) => invoke<string>("errors_explain_text", { id, projectId }),
  watches: () => invoke<Watches>("errors_watches"),
  watchProject: (id: number, docker: boolean, paths: string[]) => invoke<void>("errors_watch_project", { id, docker, paths }),
  watchServer: (id: number, sources: string[]) => invoke<void>("errors_watch_server", { id, sources }),
  notices: (on: boolean) => invoke<void>("errors_notices", { on }),
  check: () => invoke<void>("errors_check"),
};

export function onErrorsChange(run: () => void) {
  const off = listen("errors-changed", run).catch(() => () => {});
  return () => void off.then((f) => f());
}

/** Novos e que voltaram, para o menu. `open`: clicaram na notificação do sistema. */
export function useErrorCount(open: () => void) {
  const [count, setCount] = useState(0);
  useEffect(() => {
    const reload = () => void errorsApi.count().then((c) => setCount(c.new + c.back), () => {});
    reload();
    return onErrorsChange(reload);
  }, []);
  useEffect(() => {
    const offs = [
      listen("errors-open", open),
      listen<{ title: string; body: string }>("errors-notice", ({ payload }) => notify(payload.title, payload.body, "warn")),
    ].map((p) => p.catch(() => () => {}));
    return () => offs.forEach((p) => void p.then((off) => off()));
  }, [open]);
  return count;
}

/** `Illuminate\Database\QueryException` -> `QueryException`. */
export const shortKind = (kind: string) => kind.split(/[\\.$]/).filter(Boolean).pop() ?? kind;

export const errorTitle = (e: { kind: string; message: string }) => (e.kind ? shortKind(e.kind) : e.message || tr.errors.noMessage);

/** `docker:web`, `compose:loja/web`, `file:storage/logs`: a fonte com palavras. */
export function sourceLabel(source: string) {
  const at = source.indexOf(":");
  const [kind, value] = [source.slice(0, at), source.slice(at + 1)];
  if (kind === "docker" || kind === "container") return tr.errors.sourceContainer(value);
  if (kind === "unit") return tr.errors.sourceUnit(value);
  return value;
}

/** Título e texto de uma tarefa a partir do erro. Fica só no quadro deste computador. */
export function errorTask(e: ErrorDetail) {
  const title = [tr.errors.fixTitle(errorTitle(e)), e.kind && e.message].filter(Boolean).join(": ");
  return {
    title: title.length > 120 ? title.slice(0, 119) + "…" : title,
    notes: [tr.errors.taskNotes(e.name, e.count), e.place, "```\n" + e.sample.replace(/```/g, "'''").slice(0, 3000) + "\n```"].filter(Boolean).join("\n\n"),
  };
}
