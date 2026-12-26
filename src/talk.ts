// A conversa de um trabalho dentro do app: o que vem do Rust, os avisos e qual delas está aberta.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useSyncExternalStore } from "react";
import type { AiSessionView } from "./AiSessionsTab";
import { notifyAway } from "./notifications";
import { agentLabel } from "./sessionInfo";
import { openTerminal } from "./terminals";
import { tr } from "./i18n";

export type TalkStatus = "running" | "checking" | "waiting" | "done" | "failed" | "canceled" | "interrupted" | "terminal";
export type WorkTalk = {
  session_id: string;
  status: TalkStatus;
  /** waiting: question, blocked, unclear ou moved. done: confirm. failed: tests, commit, budget, time, quota, login ou service. */
  why: "" | "question" | "blocked" | "unclear" | "moved" | "confirm" | "tests" | "commit" | "budget" | "time" | "quota" | "login" | "service";
  summary: string;
  error: string;
  pending: string;
  cost: number;
  updated_at: number;
};
export type WorkTalkView = {
  talk: WorkTalk;
  messages: { role: "person" | "ai" | "start"; text: string }[];
  history: boolean;
  activity: { text: string; tool: string; target: string; started_at: number } | null;
};
type Changed = { id: string; project: number; title: string; status: TalkStatus; why: WorkTalk["why"]; /** A fila está andando: ela avisa no fim. */ queued: boolean };

export const talkApi = {
  view: (id: string) => invoke<WorkTalkView>("ai_talk", { id }),
  work: (id: string) => invoke<AiSessionView | null>("ai_work_one", { id }),
  send: (id: string, text: string) => invoke<void>("ai_talk_send", { id, text }),
  retry: (id: string) => invoke<void>("ai_talk_retry", { id }),
  cancel: (id: string) => invoke<void>("ai_talk_cancel", { id }),
};

/** O estado em poucas palavras, para o cartão e para a conversa. */
export const talkState = (t: WorkTalk) => tr.workTalk.state[t.status === "running" || t.status === "checking" || t.status === "terminal" ? "working" : t.status === "waiting" ? "you" : t.status === "done" || t.status === "failed" ? t.status : "stopped"];

export async function talkInTerminal(s: AiSessionView) {
  const command = await invoke<string>("ai_talk_terminal", { id: s.id });
  // `exec`: ao sair do Claude o terminal termina, e a conversa volta para o app.
  return openTerminal({ projectId: s.project_id, title: `${agentLabel(s.agent)} · ${s.branch}`, shell: "default", cwd: s.worktree_path, command: `exec ${command}`, aiSessionId: s.id, agent: s.agent });
}

export function onTalkChanged(changed: () => void) {
  const off = listen<Changed>("work-talk", changed).catch(() => () => {});
  return () => void off.then((f) => f());
}

/** Avisa quando a IA termina ou precisa da pessoa. Quem cancelou já sabe. */
export function useTalkNotices() {
  useEffect(() => {
    const off = listen<Changed>("work-talk", ({ payload: c }) => {
      if (c.queued && c.status !== "waiting" && c.why !== "confirm") return;
      if (c.status === "done") notifyAway(c.why === "confirm" ? tr.workTalk.noticeConfirm : tr.workTalk.noticeDone, c.title, "success");
      if (c.status === "waiting") notifyAway(tr.workTalk.noticeYou, c.title, "warn");
      if (c.status === "failed") notifyAway(c.why === "tests" ? tr.workTalk.noticeTests : tr.workTalk.noticeFailed, c.title, "danger");
    }).catch(() => () => {});
    return () => void off.then((f) => f());
  }, []);
}

// A conversa aberta fica por cima de qualquer tela: abrir não tira a pessoa de onde está.
let open: string | null = null;
const listeners = new Set<() => void>();
export function openTalk(id: string | null) {
  open = id;
  listeners.forEach((l) => l());
}
export const useOpenTalk = () =>
  useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => void listeners.delete(l);
    },
    () => open,
  );
