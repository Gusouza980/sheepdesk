import { useSyncExternalStore } from "react";

export type ToastKind = "info" | "success" | "warn" | "danger";
export type ToastItem = { id: number; title: string; body?: string; kind: ToastKind };

let nextId = 0;
let items: ToastItem[] = [];
const listeners = new Set<() => void>();

function emit() {
  listeners.forEach((l) => l());
}

export function dismissToast(id: number) {
  items = items.filter((t) => t.id !== id);
  emit();
}

export function notify(title: string, body?: string, kind: ToastKind = "info") {
  const id = ++nextId;
  items = [...items.slice(-4), { id, title, body, kind }];
  emit();
  window.setTimeout(() => dismissToast(id), kind === "danger" ? 8000 : 5000);

  if (document.hidden && "Notification" in window) {
    if (Notification.permission === "granted") {
      new Notification(title, { body });
    } else if (Notification.permission === "default") {
      Notification.requestPermission().then((perm) => {
        if (perm === "granted") new Notification(title, { body });
      });
    }
  }
}

export function useToasts() {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => void listeners.delete(l);
    },
    () => items,
  );
}
