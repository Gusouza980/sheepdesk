// Transforma a saída do `git diff` em linhas prontas para desenhar.
import hljs from "highlight.js/lib/core";
import bash from "highlight.js/lib/languages/bash";
import css from "highlight.js/lib/languages/css";
import dockerfile from "highlight.js/lib/languages/dockerfile";
import go from "highlight.js/lib/languages/go";
import ini from "highlight.js/lib/languages/ini";
import java from "highlight.js/lib/languages/java";
import javascript from "highlight.js/lib/languages/javascript";
import json from "highlight.js/lib/languages/json";
import markdown from "highlight.js/lib/languages/markdown";
import php from "highlight.js/lib/languages/php";
import phpTemplate from "highlight.js/lib/languages/php-template";
import python from "highlight.js/lib/languages/python";
import rust from "highlight.js/lib/languages/rust";
import scss from "highlight.js/lib/languages/scss";
import sql from "highlight.js/lib/languages/sql";
import typescript from "highlight.js/lib/languages/typescript";
import xml from "highlight.js/lib/languages/xml";
import yaml from "highlight.js/lib/languages/yaml";
import { tr } from "./i18n";

const languages = { bash, css, dockerfile, go, ini, java, javascript, json, markdown, php, "php-template": phpTemplate, python, rust, scss, sql, typescript, xml, yaml };
Object.entries(languages).forEach(([name, language]) => hljs.registerLanguage(name, language));

const BY_EXTENSION: Record<string, string> = {
  sh: "bash", css: "css", go: "go", ini: "ini", toml: "ini", env: "ini", conf: "ini", java: "java",
  js: "javascript", jsx: "javascript", mjs: "javascript", cjs: "javascript", json: "json", lock: "json",
  md: "markdown", php: "php", py: "python", rs: "rust", scss: "scss", sql: "sql", ts: "typescript",
  tsx: "typescript", html: "xml", xml: "xml", vue: "xml", svg: "xml", yml: "yaml", yaml: "yaml",
};

export function languageOf(path: string): string | null {
  const name = path.split("/").pop()!.toLowerCase();
  if (name.endsWith(".blade.php")) return "php-template";
  if (name === "dockerfile" || name.startsWith("dockerfile.")) return "dockerfile";
  if (name === ".env" || name.startsWith(".env.")) return "ini";
  // Um arquivo chamado "x.constructor" não pode achar propriedades do próprio objeto.
  const extension = name.split(".").pop()!;
  return Object.prototype.hasOwnProperty.call(BY_EXTENSION, extension) ? BY_EXTENSION[extension] : null;
}

export type Line = { kind: "context" | "add" | "del"; old: number | null; new: number | null; text: string; html: string };
export type Hunk = { header: string; lines: Line[] };
export type Parsed = { hunks: Hunk[]; added: number; removed: number; note: string | null };

const escape = (text: string) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

/** Divide o HTML colorido por linha, reabrindo em cada uma os trechos que atravessam a quebra. */
export function splitHighlighted(html: string): string[] {
  const open: string[] = [];
  return html.split("\n").map((line) => {
    const start = open.join("");
    for (const tag of line.match(/<\/?span[^>]*>/g) ?? []) {
      if (tag.startsWith("</")) open.pop();
      else open.push(tag);
    }
    return start + line + "</span>".repeat(open.length);
  });
}

function paint(lines: string[], language: string | null): string[] {
  const code = lines.join("\n");
  // Arquivos enormes ficam sem cor para a tela não travar.
  if (!language || code.length > 200_000) return lines.map(escape);
  return splitHighlighted(hljs.highlight(code, { language, ignoreIllegals: true }).value);
}

/** Um arquivo inteiro, linha a linha, com realce pela extensão (HTML já escapado pelo highlight.js). */
export function highlightLines(text: string, path: string): string[] {
  return paint(text.split("\n"), languageOf(path));
}

/** Cada lado do trecho é colorido inteiro, para comentários e textos de várias linhas. */
function highlight(hunk: Hunk, language: string | null) {
  // Sem a marca de abertura, o PHP seria colorido como HTML puro.
  const old = hunk.lines.filter((l) => l.kind !== "add");
  const now = hunk.lines.filter((l) => l.kind !== "del");
  for (const side of [old, now]) {
    const open = language === "php" && !side.some((l) => l.text.includes("<?php"));
    const source = side.map((l) => l.text);
    const painted = paint(open ? ["<?php", ...source] : source, language);
    side.forEach((line, i) => (line.html = painted[i + (open ? 1 : 0)] ?? ""));
  }
}

export function parseDiff(text: string, path: string): Parsed {
  const result: Parsed = { hunks: [], added: 0, removed: 0, note: null };
  let hunk: Hunk | null = null;
  let oldLine = 0;
  let newLine = 0;
  for (const raw of text.replace(/\n$/, "").split("\n")) {
    const header = raw.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?(.*)$/);
    if (header) {
      oldLine = Number(header[1]);
      newLine = Number(header[2]);
      hunk = { header: header[3], lines: [] };
      result.hunks.push(hunk);
      continue;
    }
    if (!hunk) {
      if (raw.startsWith("Binary files")) result.note = tr.git.binaryFileThereIsNoText;
      else if (raw.startsWith("@@@")) result.note = tr.git.fileInConflictResolveItIn;
      else if (raw.startsWith("rename from ")) result.note = tr.git.renamedFrom(raw.slice(12));
      continue;
    }
    const mark = raw[0];
    if (mark === "\\") continue;
    const content = raw.slice(1).replace(/\r$/, "");
    if (mark === "+") {
      result.added++;
      hunk.lines.push({ kind: "add", old: null, new: newLine++, text: content, html: "" });
    } else if (mark === "-") {
      result.removed++;
      hunk.lines.push({ kind: "del", old: oldLine++, new: null, text: content, html: "" });
    } else {
      hunk.lines.push({ kind: "context", old: oldLine++, new: newLine++, text: content, html: "" });
    }
  }
  const language = languageOf(path);
  result.hunks.forEach((h) => highlight(h, language));
  markChanges(result.hunks);
  return result;
}

export type Row = { left: Line | null; right: Line | null };

/** Coloca lado a lado as linhas removidas e as que entraram no lugar delas. */
export function pairLines(lines: Line[]): Row[] {
  const rows: Row[] = [];
  let removed: Line[] = [];
  let added: Line[] = [];
  const flush = () => {
    for (let i = 0; i < Math.max(removed.length, added.length); i++) rows.push({ left: removed[i] ?? null, right: added[i] ?? null });
    removed = [];
    added = [];
  };
  for (const line of lines) {
    if (line.kind === "del") {
      if (added.length) flush();
      removed.push(line);
    } else if (line.kind === "add") added.push(line);
    else {
      flush();
      rows.push({ left: line, right: line });
    }
  }
  flush();
  return rows;
}

/** O trecho que difere entre duas versões de uma linha: [início, fim] em cada uma. */
export function changedRange(a: string, b: string): [[number, number], [number, number]] | null {
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (end < a.length - start && end < b.length - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  // Linhas quase inteiramente diferentes não ganham nada com o destaque.
  if (start + end < Math.min(a.length, b.length) * 0.3) return null;
  return [
    [start, a.length - end],
    [start, b.length - end],
  ];
}

/** Envolve em <mark> os caracteres [from, to) do texto, sem quebrar as tags do destaque. */
export function markRange(html: string, from: number, to: number): string {
  if (to <= from) return html;
  let out = "";
  let position = 0;
  let marking = false;
  for (const token of html.match(/<[^>]*>|&[^;]+;|[^<&]/g) ?? []) {
    const tag = token.startsWith("<");
    const inside = !tag && position >= from && position < to;
    if (marking && (tag || !inside)) {
      out += "</mark>";
      marking = false;
    }
    if (inside && !marking) {
      out += "<mark>";
      marking = true;
    }
    out += token;
    if (!tag) position++;
  }
  return marking ? out + "</mark>" : out;
}

function markChanges(hunks: Hunk[]) {
  for (const hunk of hunks) {
    for (const { left, right } of pairLines(hunk.lines)) {
      if (!left || !right || left === right) continue;
      const range = changedRange(left.text, right.text);
      if (!range) continue;
      left.html = markRange(left.html, ...range[0]);
      right.html = markRange(right.html, ...range[1]);
    }
  }
}
