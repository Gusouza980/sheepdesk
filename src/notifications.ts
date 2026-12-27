import { invoke } from "@tauri-apps/api/core";
import { useSyncExternalStore } from "react";

export type ToastKind = "info" | "success" | "warn" | "danger";
export type ToastAction = { label: string; run: () => void };
export type ToastItem = { id: number; title: string; body?: string; kind: ToastKind; actions?: ToastAction[] };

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

/** Um aviso no canto da janela. Com botões, fica mais tempo: a pessoa precisa ler e decidir. */
export function notify(title: string, body?: string, kind: ToastKind = "info", actions?: ToastAction[]) {
  const id = ++nextId;
  items = [...items.slice(-4), { id, title, body, kind, actions }];
  emit();
  window.setTimeout(() => dismissToast(id), actions ? 30_000 : kind === "danger" ? 8000 : 5000);
}

/**
 * Para o que não pode esperar a pessoa voltar (a IA terminou, um container caiu): com a janela na
 * bandeja ou minimizada, sai também pelo sistema. O clique abre o app.
 */
export function notifyAway(title: string, body: string, kind: ToastKind) {
  notify(title, body, kind);
  invoke("notify_away", { title, body }).catch(() => {});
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
