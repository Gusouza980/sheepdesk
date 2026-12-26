// A fila de tarefas para a IA: o que vem do Rust e os avisos. Quem decide o que começa é o Rust.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState } from "react";
import { notifyAway } from "./notifications";
import type { TalkStatus, WorkTalk } from "./talk";
import type { Flow } from "./TaskFlow";
import { tr } from "./i18n";

export const MOST = 10;
export const LEAST = 0.25;
/** A conversa com proteção só existe no Linux. */
export const queueWorks = () => navigator.userAgent.includes("Linux") && !navigator.userAgent.includes("Android");

export type QueueItem = {
  id: number;
  project_id: number;
  task_id: number;
  title: string;
  model: string;
  branch: string;
  state: "waiting" | "started" | "out" | "left";
  note: "" | keyof typeof tr.taskQueue.out;
  error: string;
  session_id: string | null;
  /** Os da conversa. */
  status: "" | TalkStatus;
  why: WorkTalk["why"];
  summary: string;
  cost: number;
};
export type Queue = {
  id: number;
  status: "running" | "paused" | "done";
  why: "" | keyof typeof tr.taskQueue.why;
  error: string;
  max_task: number;
  max_total: number;
  cost: number;
  items: QueueItem[];
};
export type NewItem = { project_id: number; task_id: number; title: string; notes: string; model: string; prompt: string; branch: string; base: string; flow: Flow };

export const queueApi = {
  view: () => invoke<Queue | null>("task_queue"),
  add: (items: NewItem[], maxTask: number, maxTotal: number) => invoke<{ task_id: number; text: string }[]>("task_queue_add", { items, maxTask, maxTotal }),
  pause: () => invoke<void>("task_queue_pause"),
  stop: () => invoke<void>("task_queue_stop"),
  resume: () => invoke<void>("task_queue_resume"),
  remove: (item: number) => invoke<void>("task_queue_remove", { item }),
  move: (item: number, up: boolean) => invoke<void>("task_queue_move", { item, up }),
  limits: (maxTask: number, maxTotal: number) => invoke<void>("task_queue_limits", { maxTask, maxTotal }),
  close: () => invoke<void>("task_queue_close"),
};

export const working = (i: QueueItem) => i.state === "started" && (i.status === "running" || i.status === "checking");
/** Parou por um problema geral: a fila tenta de novo ao continuar. */
export const stuck = (i: QueueItem) => i.state === "started" && (i.status === "interrupted" || (i.status === "failed" && ["quota", "login", "service"].includes(i.why)));

export function counts(q: Queue) {
  const on = q.items.filter((i) => i.state === "started" || i.state === "left");
  const ready = on.filter((i) => i.status === "done").length;
  const you = on.filter((i) => i.status === "waiting" || i.status === "terminal").length;
  const failed = on.filter((i) => ["failed", "canceled", "interrupted"].includes(i.status)).length;
  return tr.taskQueue.counts(ready, you, failed, q.items.filter((i) => i.state === "waiting" || i.state === "out").length);
}

export function useQueue() {
  const [queue, setQueue] = useState<Queue | null>(null);
  const load = useCallback(() => queueApi.view().then(setQueue, () => {}), []);
  useEffect(() => {
    void load();
    const off = listen("task-queue", () => void load()).catch(() => () => {});
    return () => void off.then((f) => f());
  }, [load]);
  return { queue, reload: load };
}

/** Avisa quando a fila acaba ou para sozinha. Quem pausou já sabe. */
export function useQueueNotices() {
  const { queue } = useQueue();
  const [seen, setSeen] = useState<{ id: number; status: string } | null>(null);
  useEffect(() => {
    if (!queue) return;
    if (seen?.id === queue.id && seen.status === "running") {
      if (queue.status === "done") notifyAway(tr.taskQueue.noticeDone, counts(queue), "success");
      if (queue.status === "paused" && queue.why && queue.why !== "person") notifyAway(tr.taskQueue.noticePaused, tr.taskQueue.why[queue.why], "warn");
    }
    setSeen({ id: queue.id, status: queue.status });
  }, [queue]);
}
