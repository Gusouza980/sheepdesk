// A caixa "Para você" e os avisos da organização: tipos, comandos e o número do menu.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { notify } from "./notifications";
import { tr } from "./i18n";

export const KINDS = ["review", "again", "changes", "approved", "handoff", "reply", "skill_approval", "skill_update", "kit", "collision", "config_request", "config", "config_left", "recipe"] as const;
export type InboxKind = (typeof KINDS)[number];
export type InboxItem = {
  kind: InboxKind;
  /** O que identifica cada novidade: um item do kit junta várias. */
  keys: string[];
  /** O projeto da equipe. Vazio: não é de um projeto. */
  project: string;
  project_name: string;
  title: string;
  /** Número do PR, passagem, versão ou projeto. */
  target: string;
  who: string;
  /** Pedido à pessoa pelo nome, não ao time. */
  direct: boolean;
  /** 0: alguém está parado esperando. 1: vale fazer hoje. 2: quando puder. */
  level: 0 | 1 | 2;
  since: string;
  seen: boolean;
};
/** Minutos desde a meia-noite. `off`: os tipos que não notificam. */
export type AlertPrefs = { on: boolean; off: InboxKind[]; quiet: boolean; from: number; to: number };
export type Inbox = {
  items: InboxItem[];
  count: number;
  problems: { project: string; text: string }[];
  prefs: AlertPrefs;
  /** Segundos desde 1970. 0: as filas de PR ainda não foram lidas. */
  checked_at: number;
};

export const inboxApi = {
  /** Sem rede. `shown`: a pessoa está olhando, então nada disto vira notificação. */
  get: (shown: boolean) => invoke<Inbox>("org_inbox", { shown }),
  check: () => invoke<Inbox>("org_inbox_check"),
  see: (keys: string[], seen: boolean) => invoke<Inbox>("org_inbox_see", { keys, seen }),
  prefs: (prefs: AlertPrefs) => invoke<Inbox>("org_inbox_prefs", { prefs }),
};

/** Chama `reload` quando a caixa pode ter mudado, juntando as mudanças que chegam em seguida. */
export function onInboxChange(reload: () => void) {
  let timer = 0;
  const off = listen("org-inbox", () => {
    window.clearTimeout(timer);
    timer = window.setTimeout(reload, 250);
  }).catch(() => () => {});
  return () => {
    window.clearTimeout(timer);
    void off.then((f) => f());
  };
}

/** O número do menu. `open`: a pessoa clicou numa notificação. */
export function useInboxCount(open: () => void) {
  const [count, setCount] = useState(0);
  useEffect(() => {
    // Sem organização a resposta é vazia e nada vai à rede.
    const reload = () => void inboxApi.get(false).then((i) => setCount(i.count), () => {});
    reload();
    return onInboxChange(reload);
  }, []);
  useEffect(() => {
    const offs = [
      listen("org-open", open),
      listen<{ title: string; body: string }>("org-notice", ({ payload }) => notify(payload.title, payload.body)),
    ].map((p) => p.catch(() => () => {}));
    return () => offs.forEach((p) => void p.then((off) => off()));
  }, [open]);
  return count;
}

export const kindName = (k: InboxKind) =>
  ({
    review: tr.inbox.kindReview,
    again: tr.inbox.kindAgain,
    changes: tr.inbox.kindChanges,
    approved: tr.inbox.kindApproved,
    handoff: tr.inbox.kindHandoff,
    reply: tr.inbox.kindReply,
    skill_approval: tr.inbox.kindSkillApproval,
    skill_update: tr.inbox.kindSkillUpdate,
    kit: tr.inbox.kindKit,
    collision: tr.inbox.kindCollision,
    config_request: tr.inbox.kindConfigRequest,
    config: tr.inbox.kindConfig,
    config_left: tr.inbox.kindConfigLeft,
    recipe: tr.inbox.kindRecipe,
  })[k];
