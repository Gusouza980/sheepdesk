// Acusa texto em português escrito direto na interface, fora dos catálogos de src/i18n/messages.
//
// Como decide: o vocabulário vem dos próprios catálogos (palavras que existem nos textos em
// português e em nenhum texto em inglês), mais qualquer palavra com acento do português. Olha
// textos de JSX, atributos e literais de string; comentários ficam de fora.
import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join, relative } from "node:path";
import { parseAst } from "vite";

const src = fileURLToPath(new URL("../src", import.meta.url));

/** O que fica em português de propósito: arquivo → trechos exatos. Diga o motivo ao acrescentar. */
const ALLOWED = {
  // Textos do Rust reconhecidos nos dois idiomas.
  "i18n/backend.ts": "*",
  // Nome do workspace padrão no banco; a tela mostra o traduzido.
  "workspace.ts": ["Pessoal"],
  // Níveis que as ferramentas de auditoria e a IA podem devolver.
  "AuditModal.tsx": ["média"],
  // Marca do backend, não é texto.
  "servers.ts": ["CONFIRMAR_PRODUCAO"],
  // Nome do idioma no próprio idioma.
  "LanguageSettings.tsx": ["Português"],
  // Endereço da janelinha dos comandos de voz.
  "main.tsx": ["#voz"],
  // Nome do arquivo do guia.
  "RemoteServer.tsx": ["acesso-remoto"],
  "org.ts": ["organizacao"],
};

/** Atributos que não aparecem na tela. */
const HIDDEN = new Set(["className", "key", "id", "type", "role", "name", "href", "src", "htmlFor", "value", "kind", "via", "style", "d", "autoComplete", "inputMode"]);

const files = (dir) =>
  readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? files(join(dir, e.name)) : /\.tsx?$/.test(e.name) ? [join(dir, e.name)] : [],
  );
const parse = (path, text) => parseAst(text, { lang: path.endsWith("x") ? "tsx" : "ts" }, path);
const words = (text) => text.toLowerCase().match(/\p{L}{2,}/gu) ?? [];

/** Visita os textos da árvore. `where` diz se o texto está à vista (JSX) ou pode ser um código. */
function visit(node, where, report) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) return node.forEach((n) => visit(n, where, report));
  switch (node.type) {
    case "ImportDeclaration":
    case "ExportAllDeclaration":
    case "TSTypeAliasDeclaration":
    case "TSInterfaceDeclaration":
    case "TSTypeAnnotation":
    case "TSLiteralType":
    case "TSTypeParameterInstantiation":
      return;
    case "JSXText":
      return report(node, node.value, "seen");
    case "JSXAttribute":
      return visit(node.value, HIDDEN.has(node.name.name) ? "hidden" : "seen", report);
    case "JSXExpressionContainer":
      return visit(node.expression, where === "hidden" ? where : "seen", report);
    case "CallExpression":
    case "NewExpression":
      visit(node.callee, "code", report);
      return visit(node.arguments, "code", report);
    case "BinaryExpression": {
      const compares = /^[!=]==?$/.test(node.operator);
      visit(node.left, compares ? "code" : where, report);
      return visit(node.right, compares ? "code" : where, report);
    }
    case "ConditionalExpression":
      visit(node.test, "code", report);
      visit(node.consequent, where, report);
      return visit(node.alternate, where, report);
    case "Property":
      return visit(node.value, "code", report);
    case "Literal":
      if (typeof node.value === "string") report(node, node.value, where);
      return;
    case "TemplateElement":
      return report(node, node.value.cooked ?? node.value.raw, where);
  }
  for (const [key, value] of Object.entries(node)) if (key !== "type" && value && typeof value === "object") visit(value, where, report);
}

// Vocabulário: o que só existe nos textos em português dos catálogos.
const pt = new Set();
const en = new Set(["us"]); // "US$" e "en-US"
for (const path of files(join(src, "i18n/messages"))) {
  const calls = [];
  (function find(node) {
    if (!node || typeof node !== "object") return;
    if (node.type === "CallExpression" && node.callee.name === "messages") calls.push(node);
    else Object.values(node).forEach(find);
  })(parse(path, readFileSync(path, "utf8")));
  for (const { arguments: args } of calls)
    args.forEach((arg, i) => visit(arg, "code", (_, text) => words(text).forEach((w) => (i ? en : pt).add(w))));
}
const onlyPortuguese = (w) => /[ãõçáàâéêíóôú]/.test(w) || (pt.has(w) && !en.has(w));

let found = 0;
for (const path of files(src)) {
  const name = relative(src, path).replaceAll("\\", "/");
  if (name.startsWith("i18n/messages/") || ALLOWED[name] === "*") continue;
  const code = readFileSync(path, "utf8");
  visit(parse(path, code), "code", (node, text, where) => {
    if (where === "hidden") return;
    // Uma palavra só, minúscula e fora do JSX é um código ("rodando", "sem_local"), não um texto.
    // Espaço em volta ou reticências denunciam pedaço de frase ("usada ${x}", "lendo...").
    if (where === "code" && /^[a-z0-9_:./-]+$/.test(text) && !text.endsWith("...")) return;
    const hits = words(text).filter(onlyPortuguese);
    if (!hits.length || ALLOWED[name]?.includes(text)) return;
    found++;
    const line = code.slice(0, node.start).split("\n").length;
    console.error(`src/${name}:${line}  ${JSON.stringify(text.trim().slice(0, 90))}  (${[...new Set(hits)].slice(0, 4).join(", ")})`);
  });
}
if (found) {
  console.error(`\n${found} texto(s) em português fora dos catálogos. Leve-os para src/i18n/messages, nos dois idiomas,\nou inclua a exceção em scripts/check-i18n.mjs.`);
  process.exit(1);
}
