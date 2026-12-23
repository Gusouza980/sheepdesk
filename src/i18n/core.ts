import { invoke } from "@tauri-apps/api/core";
import { useSyncExternalStore, type ReactNode } from "react";

export type Language = "pt-BR" | "en";
export type LanguagePreference = "system" | Language;
export type CommitLanguage = "app" | Language;
export type LanguageInfo = { preference: LanguagePreference; effective: Language; commit: CommitLanguage };

/** Enquanto o Rust não responde, vale o idioma do navegador: pt* é português, o resto é inglês. */
const guess = (): Language => (/^pt\b/i.test(navigator.language) ? "pt-BR" : "en");

let info: LanguageInfo = { preference: "system", effective: guess(), commit: "app" };
const listeners = new Set<() => void>();

function apply(next: LanguageInfo) {
  info = next;
  document.documentElement.lang = next.effective;
  listeners.forEach((l) => l());
}
document.documentElement.lang = info.effective;

/** O idioma da tela. */
export const language = () => info.effective;

/** Para datas e números (Intl). Em inglês, respeita a região do sistema (en-GB, en-AU...). */
export const locale = () =>
  info.effective === "pt-BR" ? "pt-BR" : (navigator.languages.find((l) => /^en-/i.test(l)) ?? "en-US");

export const loadLanguage = () => invoke<LanguageInfo>("language_get").then(apply);
export const saveLanguage = (preference: LanguagePreference, commit: CommitLanguage) =>
  invoke<LanguageInfo>("language_set", { preference, commit }).then(apply);

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};

/** Redesenha o componente quando o idioma muda. A raiz usa; só precisa disto quem é `memo`. */
export const useLanguage = () => useSyncExternalStore(subscribe, () => info);

/** Escolhe a forma pelo número. O zero fica no plural nos dois idiomas ("0 itens", "0 items"). */
export function plural(n: number | null | undefined, one: string, other: string) {
  return n && new Intl.PluralRules(info.effective).select(n) === "one" ? one : other;
}

/** Número com casas decimais fixas: "1,5" em português, "1.5" em inglês. */
export const decimal = (n: number, digits: number) =>
  n.toLocaleString(locale(), { minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: false });

/** "a, b e c" / "a, b, and c". */
export const list = (items: string[]) => new Intl.ListFormat(locale()).format(items);

type Message = string | ReactNode | ((...args: never[]) => ReactNode);
type Same<P> = { readonly [K in keyof P]: P[K] extends string ? string : P[K] };

/**
 * Um grupo de textos nos dois idiomas. Faltar uma chave em qualquer um, sobrar uma ou trocar os
 * parâmetros é erro de compilação. Cada leitura (`tr.git.pushNow`) devolve o texto do idioma atual:
 * leia ao desenhar, nunca numa constante de módulo.
 */
export function messages<P extends Record<string, Message>>(pt: P, en: NoInfer<Same<P>>): Same<P> {
  const live = {};
  for (const key of Object.keys(pt)) {
    Object.defineProperty(live, key, { enumerable: true, get: () => (info.effective === "en" ? en : pt)[key] });
  }
  return live as Same<P>;
}

/** Data "AAAA-MM-DD" na ordem do idioma: 25/12 ou 25/12/2026, 12/25 ou 12/25/2026. */
export function isoDate(iso: string, year = true): string {
  if (iso.split("-").length !== 3) return iso;
  const date = new Date(`${iso}T12:00:00`);
  if (Number.isNaN(date.getTime())) return iso;
  return date.toLocaleDateString(locale(), { day: "2-digit", month: "2-digit", ...(year ? { year: "numeric" } : {}) });
}
