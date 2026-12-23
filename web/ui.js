// Peças de interface sem regra de negócio: elementos, ícones, avisos, folha (bottom sheet),
// confirmação, seções recolhíveis e o desenho do diff. Carregado antes de app.js.
"use strict";

const $ = (id) => document.getElementById(id);

// Cria um elemento. Texto vindo do servidor entra sempre como textContent (nunca innerHTML).
// `attrs` vira setAttribute (aria-*, role); o resto vai direto nas propriedades.
function el(tag, props = {}, children = []) {
  const { attrs, ...rest } = props;
  const node = Object.assign(document.createElement(tag), rest);
  if (attrs) for (const [k, v] of Object.entries(attrs)) if (v != null) node.setAttribute(k, v);
  node.append(...children.filter((c) => c != null && c !== false && c !== ""));
  return node;
}

// Ícones de traço, desenhados aqui mesmo (SVG no DOM, sem arquivo externo).
const ICONS = {
  mic: "M12 3a3 3 0 0 0-3 3v5a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21",
  send: "M5 12h13M12.5 6l6 6-6 6",
  close: "M6 6l12 12M18 6L6 18",
  chevron: "M9.5 6l6 6-6 6",
  back: "M14.5 6l-6 6 6 6",
  down: "M6 9.5l6 6 6-6",
  external: "M14 4h6v6M20 4l-9 9M18 14v6H4V6h6",
  stop: "M7 7h10v10H7z",
  file: "M7 3h7l5 5v13H7zM14 3v5h5",
  list: "M9 6h11M9 12h11M9 18h11M4.5 6h.01M4.5 12h.01M4.5 18h.01",
  wrap: "M4 6h16M4 12h13a3 3 0 0 1 0 6h-4M15 16l-2 2 2 2M4 18h5",
  power: "M12 3v9M6.3 7a8 8 0 1 0 11.4 0",
  refresh: "M20 11a8 8 0 0 0-14.5-4.6M4 5v4h4M4 13a8 8 0 0 0 14.5 4.6M20 19v-4h-4",
  pr: "M6 3.5v11M6 20.5a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM18 7.5a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM18 7.5V12a4 4 0 0 1-4 4H8",
  tasks: "M4 5h4v4H4zM4 15h4v4H4zM11 7h9M11 17h9M5 7l1 1 2-2",
  spark: "M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8zM19 16l.7 2.3L22 19l-2.3.7L19 22l-.7-2.3L16 19l2.3-.7z",
  plus: "M12 5v14M5 12h14",
  bell: "M6 16v-5a6 6 0 0 1 12 0v5l1.5 2h-15zM10 20.5a2 2 0 0 0 4 0",
  move: "M7 4v16M3.5 7.5L7 4l3.5 3.5M17 20V4M13.5 16.5L17 20l3.5-3.5",
  sun: "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4",
  check: "M5 12.5l4.5 4.5L19 7",
};
function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("class", "icon");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", ICONS[name]);
  svg.append(path);
  return svg;
}

const fmt = (n) => Number(n || 0).toLocaleString("pt-BR");
const plural = (n, one, many) => `${fmt(n)} ${n === 1 ? one : many}`;

// ---------------- Avisos ----------------

function showError(message) {
  $("error-text").textContent = message || "";
  $("error").hidden = !message;
}

let toastTimer;
function toast(message) {
  const t = $("toast");
  t.textContent = message;
  t.classList.add("show");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.classList.remove("show"); t.textContent = ""; }, 2600);
}

// ---------------- Seções recolhíveis (lembradas no aparelho) ----------------

const OPEN_KEY = "sheepdesk-abertos";
const openState = JSON.parse(localStorage.getItem(OPEN_KEY) || "{}");
const isOpen = (key, def) => (key in openState ? openState[key] : def);
function setOpen(key, value) {
  openState[key] = value;
  localStorage.setItem(OPEN_KEY, JSON.stringify(openState));
}

function disclosure({ key, def = false, title, meta = null, body, className = "" }) {
  const open = isOpen(key, def);
  const id = "d-" + key.replace(/[^a-z0-9]/gi, "-");
  const btn = el("button", { type: "button", className: "disc-btn", attrs: { "aria-expanded": String(open), "aria-controls": id } }, [
    el("span", { className: "disc-title", textContent: title }),
    el("span", { className: "disc-meta" }, meta ? [meta] : []),
    icon("down"),
  ]);
  btn.dataset.key = "disc:" + key;
  const region = el("div", { className: "disc-body", id, hidden: !open }, body);
  btn.onclick = () => {
    const now = region.hidden;
    region.hidden = !now;
    btn.setAttribute("aria-expanded", String(now));
    setOpen(key, now);
  };
  return el("section", { className: `disc ${className}` }, [btn, region]);
}

// ---------------- Folha (bottom sheet) ----------------
// Abre por cima da tela, com o fundo travado (inert + sem rolagem). Fecha pelo botão, tocando
// fora, com Esc ou com o Voltar do celular (cada folha empilha uma entrada no histórico; a
// visão de um arquivo empilha mais uma). `build(view, ctx)` devolve { title, subtitle, back,
// body, footer, bottom } e é chamado de novo a cada atualização dos dados (refreshSheet).

let sheet = null, sheetSeq = 0;

function openSheet(build, { opener = null, tall = false, onClose = null } = {}) {
  // Uma folha abrindo por cima de outra ("Ver no diff" num achado) reaproveita a entrada do
  // histórico: assim o Voltar não para numa folha que já não existe.
  const replacing = !!sheet && !!history.state?.sheet;
  if (sheet) hideSheet();
  sheet = { id: ++sheetSeq, build, view: null, depth: 1, opener, onClose, tall };
  if (replacing) history.replaceState({ sheet: sheet.id, view: null }, "");
  else history.pushState({ sheet: sheet.id, view: null }, "");
  $("app").inert = true;
  document.documentElement.classList.add("locked");
  const root = $("sheet");
  root.hidden = false;
  renderSheet(false);
  root.querySelector(".sheet-panel").focus({ preventScroll: true });
}

function sheetCtx() {
  return {
    go(view) {
      history.pushState({ sheet: sheet.id, view }, "");
      sheet.depth = 2;
      sheet.view = view;
      renderSheet(false);
    },
    back: () => history.back(),
    close: closeSheet,
  };
}

function renderSheet(keep) {
  const s = sheet;
  const spec = s.build(s.view, sheetCtx());
  if (!spec) return closeSheet();
  const root = $("sheet");
  const oldBody = root.querySelector(".sheet-body");
  const top = keep && oldBody ? oldBody.scrollTop : 0;
  const atEnd = !oldBody || oldBody.scrollHeight - oldBody.scrollTop - oldBody.clientHeight < 40;
  const head = el("div", { className: "sheet-head" }, [
    spec.back ? el("button", { type: "button", className: "icon-btn", onclick: () => history.back(), attrs: { "aria-label": "Voltar à lista" } }, [icon("back")]) : null,
    el("div", { className: "sheet-titles" }, [
      el("h2", { id: "sheet-title", textContent: spec.title }),
      spec.subtitle ? el("div", { className: "sheet-sub", textContent: spec.subtitle }) : null,
    ]),
    el("button", { type: "button", className: "sheet-close", onclick: closeSheet }, [icon("close"), el("span", { textContent: "Fechar" })]),
  ]);
  const body = el("div", { className: "sheet-body" }, [spec.body]);
  const old = root.querySelector(".sheet-panel");
  const panel = el("div", { className: "sheet-panel" + (s.tall || spec.tall ? " tall" : "") + (old ? " still" : ""), tabIndex: -1, attrs: { role: "dialog", "aria-modal": "true", "aria-labelledby": "sheet-title" } },
    [el("div", { className: "grabber", attrs: { "aria-hidden": "true" } }), head, body, spec.footer ? el("div", { className: "sheet-foot" }, [spec.footer]) : null]);
  // Redesenho com os dados novos: o foco fica no mesmo lugar (o painel ou o mesmo botão).
  const focusables = (root) => [...root.querySelectorAll("button, a, [tabindex]")];
  const hadFocus = old && old.contains(document.activeElement);
  const focusAt = hadFocus ? focusables(old).indexOf(document.activeElement) : -1;
  if (old) {
    old.replaceWith(panel);
  } else root.replaceChildren(el("div", { className: "sheet-backdrop", onclick: closeSheet }), panel);
  if (spec.bottom && (!keep || atEnd)) body.scrollTop = body.scrollHeight;
  else body.scrollTop = top;
  const same = focusAt >= 0 && focusables(panel)[focusAt];
  if (same) same.focus({ preventScroll: true });
  else if (hadFocus || !keep) panel.focus({ preventScroll: true });
}

// Atualização dos dados: não redesenha a folha com alguém digitando ou ditando nela
// (o campo perderia o foco e o teclado fecharia).
function refreshSheet() {
  if (!sheet) return;
  const a = document.activeElement;
  if ((a?.tagName === "TEXTAREA" || a?.classList.contains("code-input")) && $("sheet").contains(a)) return;
  if (typeof dictating !== "undefined" && dictating && $("sheet").contains(dictating.btn)) return;
  renderSheet(true);
}

function closeSheet() {
  if (!sheet) return;
  const s = sheet;
  history.go(-s.depth);
  // Se o histórico não responder (raro), fecha assim mesmo.
  setTimeout(() => { if (sheet === s) hideSheet(); }, 500);
}

function hideSheet() {
  const s = sheet;
  if (!s) return;
  sheet = null;
  const root = $("sheet");
  root.hidden = true;
  root.replaceChildren();
  $("app").inert = false;
  document.documentElement.classList.remove("locked");
  s.onClose?.();
  const back = s.opener && document.querySelector(`[data-key="${CSS.escape(s.opener)}"]`);
  back?.focus({ preventScroll: true });
}

addEventListener("popstate", (event) => {
  const st = event.state;
  // Entrada de uma folha que já fechou (sobrou no histórico): pula para a anterior.
  if (!sheet) { if (st?.sheet) history.back(); return; }
  if (st?.sheet === sheet.id) {
    sheet.view = st.view ?? null;
    sheet.depth = sheet.view == null ? 1 : 2;
    renderSheet(false);
  } else hideSheet();
});
addEventListener("keydown", (event) => {
  if (event.key === "Escape" && sheet) { event.preventDefault(); closeSheet(); }
});
// Uma entrada de folha que sobrou de antes de recarregar a página não vale mais.
if (history.state?.sheet) history.replaceState(null, "");

// Confirmação para ações destrutivas, no lugar do confirm() do navegador.
function confirmSheet({ title, text, ok, danger = true, opener = null }) {
  return new Promise((resolve) => {
    let answered = false;
    openSheet(() => ({
      title,
      body: el("p", { className: "sheet-text", textContent: text }),
      footer: el("div", { className: "row actions" }, [
        el("button", { type: "button", className: "secondary", textContent: "Cancelar", onclick: closeSheet }),
        el("button", { type: "button", className: danger ? "danger-solid" : "primary", textContent: ok, onclick: () => { answered = true; closeSheet(); resolve(true); } }),
      ]),
    }), { opener, onClose: () => { if (!answered) resolve(false); } });
  });
}

// Folha com um texto longo (resumo, saída de comando, logs).
function textSheet(getSpec, opener) {
  openSheet(() => {
    const spec = getSpec();
    if (!spec) return null;
    return { title: spec.title, subtitle: spec.subtitle, bottom: spec.bottom, tall: true,
      body: el("pre", { className: spec.mono ? "sheet-pre mono" : "sheet-pre", textContent: spec.text || "" }) };
  }, { opener });
}

// ---------------- Diff ----------------

function splitDiff(text) {
  const files = [];
  let cur = null;
  for (const line of text.split("\n")) {
    if (line.startsWith("diff --git ")) {
      const m = line.match(/^diff --git "?a\/(.*?)"? "?b\/(.*?)"?$/);
      cur = { a: m?.[1] || "", b: m?.[2] || "", lines: [] };
      files.push(cur);
    } else if (cur) cur.lines.push(line);
  }
  return files;
}

function fileDiff(text, path) {
  const files = splitDiff(text);
  if (!files.length) return null;
  return files.find((f) => f.b === path || f.a === path) ||
    files.find((f) => path.includes(f.b) || (f.b && f.b.endsWith(path))) || null;
}

const WRAP = "sheepdesk-quebrar-linhas";
const MAX_LINES = 3000;

function diffView(lines) {
  const box = el("div", { className: "code-diff" + (localStorage.getItem(WRAP) === "1" ? " wrap" : ""), attrs: { role: "region", "aria-label": "Diff do arquivo", tabindex: "0" } });
  let o = 0, n = 0, inHunk = false, count = 0;
  const rows = [];
  for (const line of lines) {
    if (count++ >= MAX_LINES) { rows.push(el("div", { className: "dl note" }, [el("span", { className: "ln" }), el("span", { className: "lc", textContent: `… mostrando as primeiras ${fmt(MAX_LINES)} linhas` })])); break; }
    let cls = "", num = "";
    const h = line.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
    if (h) { o = +h[1]; n = +h[2]; inHunk = true; cls = "hunk"; }
    else if (!inHunk) {
      if (!/^(new file mode|deleted file mode|rename |Binary files)/.test(line)) continue;
      cls = "meta";
    }
    else if (line.startsWith("+")) { cls = "add"; num = n++; }
    else if (line.startsWith("-")) { cls = "del"; num = o++; }
    else if (line.startsWith("\\")) cls = "meta";
    else { num = n; o++; n++; }
    rows.push(el("div", { className: "dl " + cls }, [el("span", { className: "ln", textContent: String(num) }), el("span", { className: "lc", textContent: line || " " })]));
  }
  if (!rows.length) return el("p", { className: "muted pad", textContent: "Sem linhas para mostrar (arquivo binário ou só mudou a permissão)." });
  box.append(...rows);
  return box;
}

function wrapToggle(onChange) {
  const on = localStorage.getItem(WRAP) === "1";
  return el("button", { type: "button", className: "chip-btn" + (on ? " on" : ""), attrs: { "aria-pressed": String(on) }, onclick: () => {
    localStorage.setItem(WRAP, on ? "0" : "1");
    onChange();
  } }, [icon("wrap"), el("span", { textContent: "Quebrar linhas" })]);
}
