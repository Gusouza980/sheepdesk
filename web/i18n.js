// Idioma da página: português (pt-BR) ou inglês. Carregado depois dos dois catálogos (i18n-pt.js e
// i18n-en.js) e antes de tudo o mais. Um teste (i18n.test.mjs) confere que os catálogos têm as
// mesmas chaves e que não sobrou texto fora deles.
//
// O que vem do computador (resultados, erros, avisos) já chega no idioma dele e aparece como vem.
"use strict";

const CATALOGS = { pt: CATALOG_PT, en: CATALOG_EN };
const LANG_KEY = "sheepdesk-idioma";
let LANG = "en", LOCALE = "en-US", pluralRules, relativeTime;

// A escolha guardada neste aparelho; sem ela, o primeiro idioma do navegador que a página fala.
function wantedLang() {
  const saved = localStorage.getItem(LANG_KEY);
  if (CATALOGS[saved]) return saved;
  for (const tag of navigator.languages || [navigator.language]) {
    const lang = String(tag).slice(0, 2).toLowerCase();
    if (CATALOGS[lang]) return lang;
  }
  return "en";
}

function useLang(lang) {
  LANG = lang;
  // Datas, números e ditado em inglês seguem a variante do navegador (en-GB, en-AU...).
  LOCALE = lang === "pt" ? "pt-BR" : (navigator.languages || []).find((tag) => /^en-[A-Z]{2}$/.test(tag)) || "en-US";
  pluralRules = new Intl.PluralRules(LOCALE);
  relativeTime = new Intl.RelativeTimeFormat(LOCALE, { style: "narrow" });
  document.documentElement.lang = lang === "pt" ? "pt-BR" : "en";
  translatePage();
}

// Texto do catálogo, com {nome} trocado pelo valor.
function msg(key, vars) {
  const text = CATALOGS[LANG][key] ?? key;
  return vars ? text.replace(/\{(\w+)\}/g, (whole, name) => vars[name] ?? whole) : text;
}

// Texto com contagem: usa `chave.one` ou `chave.other`; {n} já entra formatado.
function msgN(key, n, vars) {
  // Pela regra do Intl, zero em português é singular ("0 arquivo"); no uso comum, é plural.
  const form = n !== 0 && pluralRules.select(n) === "one" ? "one" : "other";
  return msg(`${key}.${form}`, { n: fmt(n), ...vars });
}

const fmt = (n) => Number(n || 0).toLocaleString(LOCALE);

// O que está fixo no index.html.
function translatePage() {
  for (const node of document.querySelectorAll("[data-i18n]")) node.textContent = msg(node.dataset.i18n);
  for (const node of document.querySelectorAll("[data-i18n-label]")) node.setAttribute("aria-label", msg(node.dataset.i18nLabel));
  for (const node of document.querySelectorAll("[data-lang]")) node.setAttribute("aria-pressed", String(node.dataset.lang === LANG));
}

// ---------------- Datas e tempos ----------------

function ago(when) {
  const m = Math.round((Date.now() - Date.parse(when)) / 60000);
  if (!Number.isFinite(m)) return "";
  if (m < 1) return msg("time.justNow");
  const h = Math.round(m / 60);
  const text = m < 60 ? relativeTime.format(-m, "minute") : h < 24 ? relativeTime.format(-h, "hour") : relativeTime.format(-Math.round(h / 24), "day");
  return text.replace(/\.$/, ""); // "há 5 min.": o ponto sobra no meio da frase
}

// "23/12" ou "Dec 23": em inglês, o mês por extenso evita a dúvida entre dia e mês.
const dayMonth = (when) => new Date(when).toLocaleDateString(LOCALE, LANG === "pt" ? { day: "2-digit", month: "2-digit" } : { day: "numeric", month: "short" });
const fullDate = (when) => new Date(when).toLocaleDateString(LOCALE, LANG === "pt" ? undefined : { dateStyle: "medium" });
const timeOfDay = (when) => new Date(when).toLocaleTimeString(LOCALE, { hour: LANG === "pt" ? "2-digit" : "numeric", minute: "2-digit" });

// ---------------- Mensagens do banco ----------------

// As regras do banco respondem em português (supabase/migrations) e sem um código por mensagem.
// Em inglês, a mensagem conhecida é trocada pela tradução; a desconhecida aparece como veio.
let dbPatterns = null;
function dbMessage(text) {
  if (LANG === "pt" || typeof text !== "string") return text;
  dbPatterns ??= Object.entries(CATALOG_PT).filter(([key]) => key.startsWith("db.")).map(([key, pt]) =>
    [key, new RegExp("^" + pt.replace(/[.*+?^$()|[\]\\]/g, "\\$&").replace(/\{(\w+)\}/g, "(?<$1>.+?)") + "$")]);
  for (const [key, pattern] of dbPatterns) {
    const found = text.match(pattern);
    if (found) return msg(key, found.groups);
  }
  return text;
}

useLang(wantedLang());
