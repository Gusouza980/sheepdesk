// Confere os idiomas da página. Sem dependências: `node --test web/i18n.test.mjs`.
// O arquivo não vai para o container (o Dockerfile lista o que copia).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const catalog = (lang) => new Function(`${read(`i18n-${lang}.js`)}; return CATALOG_${lang.toUpperCase()};`)();
const pt = catalog("pt"), en = catalog("en");
const html = read("index.html");
const scripts = readdirSync(new URL(".", import.meta.url)).filter((f) => f.endsWith(".js") && !/^i18n-/.test(f));
const vars = (text) => [...new Set(text.match(/\{\w+\}/g) || [])].sort();

// Separa um arquivo JS em textos fixos ("...", '...', e os pedaços de `...`) e código, sem
// comentários nem expressões regulares.
function literals(code) {
  const found = [];
  let i = 0, before = "";
  const add = (text, start) => found.push({ text, before: code.slice(Math.max(0, start - 60), start), line: code.slice(0, start).split("\n").length });
  function walk(end) {
    let depth = 0;
    while (i < code.length) {
      const c = code[i], two = code.slice(i, i + 2);
      if (two === "//") { while (i < code.length && code[i] !== "\n") i++; continue; }
      if (two === "/*") { i = code.indexOf("*/", i) + 2; continue; }
      if (c === '"' || c === "'") {
        const start = i++;
        while (code[i] !== c) i += code[i] === "\\" ? 2 : 1;
        add(code.slice(start + 1, i++), start);
        before = '"';
        continue;
      }
      if (c === "`") {
        let start = i, from = ++i;
        while (code[i] !== "`") {
          if (code[i] === "\\") i += 2;
          else if (code.slice(i, i + 2) === "${") { add(code.slice(from, i), start); i += 2; walk("}"); from = i; }
          else i++;
        }
        add(code.slice(from, i++), start);
        before = "`";
        continue;
      }
      if (c === "/" && /[(,=:[!&|?{};>]|^$/.test(before)) {
        let set = false;
        for (i++; code[i] !== "/" || set; i++) {
          if (code[i] === "\\") i++;
          else if (code[i] === "[") set = true;
          else if (code[i] === "]") set = false;
        }
        i++;
        before = "/";
        continue;
      }
      if (end && c === "{") depth++;
      if (end && c === end && depth-- === 0) { i++; return; }
      if (!/\s/.test(c)) before = c;
      i++;
    }
  }
  walk(null);
  return found;
}

test("os dois catálogos têm as mesmas chaves, completas", () => {
  assert.deepEqual(Object.keys(pt).filter((k) => !(k in en)), [], "faltam em i18n-en.js");
  assert.deepEqual(Object.keys(en).filter((k) => !(k in pt)), [], "faltam em i18n-pt.js");
  for (const key of Object.keys(pt)) {
    assert.ok(pt[key].trim() && en[key].trim(), `${key} está vazia`);
    // {n} pode faltar numa das formas ("O achado ficou..."); o resto tem de bater.
    assert.deepEqual(vars(pt[key]), vars(en[key]), `${key}: os {valores} não batem`);
    const pair = key.replace(/\.(one|other)$/, (_, f) => (f === "one" ? ".other" : ".one"));
    assert.ok(pair in pt, `${key} não tem o par ${pair}`);
  }
});

test("nenhuma chave repetida num catálogo", () => {
  for (const lang of ["pt", "en"]) {
    const keys = [...read(`i18n-${lang}.js`).matchAll(/^ {2}"([^"]+)":/gm)].map((m) => m[1]);
    assert.deepEqual(keys.filter((k, i) => keys.indexOf(k) !== i), []);
    assert.equal(keys.length, Object.keys(lang === "pt" ? pt : en).length);
  }
});

test("toda chave usada existe, e toda chave existente é usada", () => {
  const code = scripts.map(read).join("\n");
  const used = new Set(), prefixes = new Set(["db."]); // db.*: achadas pelo texto (dbMessage)
  for (const [, key] of html.matchAll(/data-i18n(?:-label)?="([^"]+)"/g)) used.add(key);
  // A chave pode vir de uma escolha: msg(late ? "task.was" : "task.due", ...).
  for (const [, plural, args] of code.matchAll(/\bmsg(N?)\(((?:[^(),`"]|"[^"]*")*?)(?=[,)])/g)) {
    // Numa escolha, o que vem antes do ? é a condição (pode comparar textos), não uma chave.
    for (const [, key] of args.replace(/^[^?]*\?/, "").matchAll(/"([^"]+)"/g)) for (const k of plural ? [`${key}.one`, `${key}.other`] : [key]) used.add(k);
  }
  for (const [, prefix] of code.matchAll(/\bmsgN?\(`([\w.]+)\$\{/g)) prefixes.add(prefix);
  for (const [, key] of code.matchAll(/msg\([^;\n]*?\? "([a-z]+\.[\w.]+)" : "[a-z]+\.[\w.]+"/g)) used.add(key);
  for (const [, key] of code.matchAll(/msg\([^;\n]*?\? "[a-z]+\.[\w.]+" : "([a-z]+\.[\w.]+)"/g)) used.add(key);
  assert.ok(used.size > 300, `só ${used.size} chaves encontradas: a busca quebrou?`);
  assert.deepEqual([...used].filter((k) => !(k in pt)), [], "usadas sem existir");
  for (const p of prefixes) assert.ok(Object.keys(pt).some((k) => k.startsWith(p)), `nenhuma chave começa com ${p}`);
  assert.deepEqual(Object.keys(pt).filter((k) => !used.has(k) && ![...prefixes].some((p) => k.startsWith(p))), [], "sobrando no catálogo");
});

// Textos que valem nos dois idiomas, ou que não são texto de tela.
const NEUTRAL = new Set(["SheepDesk", "Issue", "SUPABASE_URL", "SUPABASE_PUBLISHABLE_KEY", "PR", "PRs", "CI", "Git"]);
const PORTUGUESE = /[áàâãéêíóôõúçÁÀÂÃÉÊÍÓÔÕÚÇ]|\b(?:não|nao|para|você|voce|com|sem|uma?|dos?|das?|nos?|nas?|pelo|pela|este|esta|esse|essa|foi|mais|abrir|fechar|enviar|voltar|cancelar|tentar|parar|computador|projeto|tarefas?|pedido|celular|aviso|hoje|ontem|agora|nenhum[a]?)\b/i;
// Códigos em português gravados no banco, em rotas, em chaves do aparelho ou em classes do CSS.
const CODES = /^(?:#\/p\/|\/?tarefas\/|\/resumo|sheepdesk-[a-z-]+|a-fazer|:tarefas-fase|:trabalhos-prontos|:opcoes-tarefa|ontem|sem|[a-z]+:[a-z-]*|(?:nt|pr|sem|dg):.*|urgente|alto|medio|baixo|celular)$/;

test("nenhum texto em português fora do catálogo", () => {
  const left = [];
  for (const file of [...scripts, "sw.js"]) {
    for (const { text, line } of literals(read(file))) if (PORTUGUESE.test(text) && !CODES.test(text)) left.push(`${file}:${line}: ${text}`);
  }
  assert.deepEqual([...new Set(left)], []);
});

test("nenhum texto fixo onde a tela mostra texto", () => {
  // Aqui vale para qualquer idioma: um texto em inglês escrito no código também é erro.
  const shown = /(?:textContent|placeholder|title|subtitle|text|ok|toast|label|"aria-label"|"content")\s*[:=]\s*(?:[^,;{}\n]*\?\s*(?:[^,;{}\n]*:\s*)?)?$|(?:toast|showError|new Error|need\(\w+,|empty|topbar|line|confirm|alert)\(\s*$|need\(\w+, $/;
  const left = [];
  for (const file of scripts) {
    for (const { text, before, line } of literals(read(file))) {
      if (/\p{L}{2}/u.test(text) && !NEUTRAL.has(text.replace(/[^\p{L}_]+/gu, "")) && shown.test(before) && !/^[\w-]+(?:\.[\w-]+)+$/.test(text)) left.push(`${file}:${line}: ${text}`);
    }
  }
  assert.deepEqual(left, []);
});

test("o index.html não tem texto próprio", () => {
  const body = html.slice(html.indexOf("<body>")).replace(/<!--[\s\S]*?-->/g, "");
  const texts = [...body.matchAll(/>([^<]+)</g)].map((m) => m[1].trim()).filter((t) => /\p{L}/u.test(t));
  assert.deepEqual(texts, ["SheepDesk", "PT", "EN"]);
  const attrs = [...body.matchAll(/\s(?:aria-label|title|placeholder|alt)="([^"]+)"/g)].map((m) => m[1]).filter((t) => /\p{L}/u.test(t));
  assert.deepEqual(attrs, ["Português", "English"]);
});

test("toda mensagem do banco tem tradução", (t) => {
  const dir = new URL("../supabase/migrations/", import.meta.url);
  let files;
  try { files = readdirSync(dir); } catch { return t.skip("sem as migrações"); }
  const known = new Set(Object.keys(pt).filter((k) => k.startsWith("db.")).map((k) => pt[k].replace(/\{\w+\}/g, "%")));
  const missing = new Set();
  for (const file of files) {
    const sql = readFileSync(new URL(file, dir), "utf8");
    for (const [, text] of sql.matchAll(/(?:raise exception|message\s*=)\s*'((?:[^']|'')+)'/gi)) if (!known.has(text.replaceAll("''", "'"))) missing.add(text);
  }
  assert.deepEqual([...missing], [], "inclua uma chave db.* com o texto igual ao da migração");
});

test("todo arquivo da página vai para o container", () => {
  const copied = read("Dockerfile").match(/^COPY (.+) \/usr\/share\/nginx\/html\/$/m)[1].split(" ");
  for (const [, src] of html.matchAll(/<script src="([^"]+)"/g)) if (src !== "config.js") assert.ok(copied.includes(src), `${src} falta no Dockerfile`);
});
