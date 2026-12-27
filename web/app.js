// Telas do SheepDesk no celular. Usa as peças de ui.js (carregado antes).
"use strict";

// O projeto Supabase de quem publicou esta página: config.js é escrito quando o container sobe
// (web/40-sheepdesk-config.sh). A chave é a pública: quem protege os dados são o login e o RLS.
const CONFIG = window.SHEEPDESK_CONFIG || { problem: "missing" };
const URL_BASE = CONFIG.url || "", KEY = CONFIG.key || "";
const READY = !!(URL_BASE && KEY);
const STORE = "sheepdesk-session";
// A versão do banco que esta página espera (um teste do app confere com as migrações).
const SCHEMA = 15;

let session = savedSession();
let timer, refreshing, sending = false, lastPaint = "", latest = [];
const drafts = new Map(), diffs = new Map(), diffErrors = new Map();
// Conversas: eventos já baixados por conversa ({ last, list }).
const talks = new Map();
// Pedidos à IA no computador que o usuário já fechou (não voltam ao reabrir).
const CLOSED = "sheepdesk-fechadas";
const closed = new Set(JSON.parse(localStorage.getItem(CLOSED) || "[]"));
// Último estado visto de cada pedido, para avisar quando termina.
const seenStatus = new Map();

// ---------------- Projeto ----------------

// A sessão guardada só vale para o projeto dela. As de antes não diziam de qual projeto eram, mas
// o próprio token diz quem o emitiu. De outro projeto (ou sem como saber): descarta, junto com a
// assinatura de avisos, que era do computador de lá.
function savedSession() {
  let saved = null;
  try { saved = JSON.parse(localStorage.getItem(STORE) || "null"); } catch { /* estragada */ }
  if (!saved) return null;
  if (!READY) return null;
  if (saved.url === URL_BASE) return saved;
  if (!saved.url && issuer(saved.access) === `${URL_BASE}/auth/v1`) return { ...saved, url: URL_BASE };
  localStorage.removeItem(STORE);
  localStorage.removeItem("sheepdesk-fechadas");
  navigator.serviceWorker?.getRegistration()
    .then((reg) => reg?.pushManager?.getSubscription())
    .then((sub) => sub?.unsubscribe())
    .catch(() => {});
  return null;
}

function issuer(token) {
  try { return JSON.parse(atob(token.split(".")[1].replace(/-/g, "+").replace(/_/g, "/"))).iss; } catch { return null; }
}

const PROBLEMS = ["missing", "missing-url", "missing-key", "bad-url", "bad-key", "secret-key"];

function showSetup() {
  const item = (name, text) => el("li", {}, [el("code", { textContent: name }), el("span", { className: "muted", textContent: text })]);
  $("setup").replaceChildren(
    el("h2", { textContent: msg("setup.title") }),
    el("p", { className: CONFIG.problem === "secret-key" ? "error-text" : "", textContent: msg(`setup.${PROBLEMS.includes(CONFIG.problem) ? CONFIG.problem : "missing"}`) }),
    el("ul", {}, [
      item("SUPABASE_URL", msg("setup.urlHint")),
      item("SUPABASE_PUBLISHABLE_KEY", msg("setup.keyHint")),
    ]),
    el("p", { className: "muted", textContent: msg("setup.where") }),
    el("a", { className: "button-link", href: msg("setup.guideUrl"), target: "_blank", rel: "noopener noreferrer" }, [el("span", { textContent: msg("setup.guide") }), icon("external")]),
  );
}

// Confere a versão do banco ao entrar, de hora em hora, ou a cada minuto enquanto faltar algo.
// `version`: null enquanto não se sabe; 0 se o banco nem tem a função.
const schema = { at: 0, ok: false, version: null };
async function checkSchema() {
  if (Date.now() - schema.at < (schema.ok ? 3600_000 : 60_000)) return;
  schema.at = Date.now();
  let version = null;
  try {
    version = await rest("rpc/sheepdesk_schema_version", "POST", {});
  } catch (e) {
    if (e.code !== "PGRST202") { schema.at = 0; return; } // sem internet ou sessão: tenta no próximo ciclo
  }
  schema.ok = version === SCHEMA;
  schema.version = Number(version) || 0;
  showSchema();
}
function showSchema() {
  const box = $("schema");
  box.hidden = schema.ok || schema.version == null;
  if (!box.hidden) box.textContent = msg(schema.version > SCHEMA ? "schema.newer" : "schema.older");
}

// ---------------- Servidor ----------------

async function token(grant, body) {
  const res = await fetch(`${URL_BASE}/auth/v1/token?grant_type=${grant}`, {
    method: "POST",
    headers: { apikey: KEY, "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const data = await res.json();
  if (!res.ok) {
    const error = new Error(data.error_code === "invalid_credentials" || data.msg === "Invalid login credentials" ? msg("login.wrong") : data.msg || data.error_description || msg("login.refused"));
    error.status = res.status;
    throw error;
  }
  // Conta com autenticador: sem o código, esta sessão não serve e não é guardada.
  if (MFA.needsCode(data)) {
    if (session) signOut();
    MFA.wait(data.access_token, data.user);
    const error = new Error(msg("code.need"));
    error.needsCode = true;
    throw error;
  }
  saveSession(data);
}

function saveSession(data) {
  session = { access: data.access_token, refresh: data.refresh_token, until: Date.now() + (data.expires_in - 120) * 1000, url: URL_BASE };
  localStorage.setItem(STORE, JSON.stringify(session));
}

function signOut() {
  session = null;
  fixSeen.clear();
  Object.assign(schema, { at: 0, ok: false, version: null });
  $("schema").hidden = true;
  localStorage.removeItem(STORE);
  clearTimeout(timer);
  lastPaint = "";
  if (sheet) hideSheet();
  PR.signedOut();
  DIGEST.signedOut();
  MFA.signedOut();
  $("machines").replaceChildren();
  render();
}

async function access() {
  if (session && Date.now() < session.until) return session.access;
  // O refresh token muda a cada uso: uma renovação por vez.
  refreshing ??= token("refresh_token", { refresh_token: session?.refresh })
    .catch((e) => {
      if (e.status === 400 || e.status === 401) signOut();
      else if (e.needsCode) render();
      throw e;
    })
    .finally(() => (refreshing = null));
  await refreshing;
  return session.access;
}

async function rest(path, method = "GET", body) {
  const bearer = await access();
  const res = await fetch(`${URL_BASE}/rest/v1/${path}`, {
    method,
    headers: { apikey: KEY, authorization: `Bearer ${bearer}`, "content-type": "application/json", prefer: "return=representation" },
    body: body && JSON.stringify(body),
  });
  if (!res.ok) {
    if (res.status === 401 && session) session.until = 0;
    const data = await res.json().catch(() => ({}));
    // A conta tem segunda etapa e esta sessão não passou por ela.
    if (data.code === "PT403") MFA.stepUp(bearer);
    if (data.code === "23505") throw new Error(msg("err.busyProject"));
    // A tabela não existe: o SQL de instalação ainda não foi executado neste projeto.
    const error = new Error(data.code === "PGRST205" ? msg("err.noTables") : dbMessage(data.message) || msg("err.status", { status: res.status }));
    error.code = data.code;
    throw error;
  }
  return res.json();
}

// Faz uma ação: um toque por vez, botão em "carregando", aviso curto no fim ou erro claro.
async function act(work, { ok = null, button = null } = {}) {
  if (sending) return;
  sending = true;
  showError();
  if (button) { button.disabled = true; button.classList.add("busy"); button.setAttribute("aria-busy", "true"); }
  try {
    await work();
    if (ok) toast(ok);
  } catch (e) {
    showError(e.message);
  }
  if (button) { button.disabled = false; button.classList.remove("busy"); button.removeAttribute("aria-busy"); }
  sending = false;
  lastPaint = "";
  tick();
}

// Validação de campo: mensagem e o foco volta para o campo.
function need(area, message) {
  showError(message);
  area.focus();
}

// ---------------- Peças compartilhadas ----------------

const chip = (label, cls) => el("span", { className: `state ${cls}`, textContent: label });

function clock(since, until) {
  const node = el("span", { className: "elapsed" });
  node.dataset.since = since;
  node.dataset.until = until || "";
  node.textContent = clockText(node);
  return node;
}

function elapsed(ms) {
  const s = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60;
  return h ? `${h}:${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}` : `${m}:${String(r).padStart(2, "0")}`;
}

function clockText(node) {
  const since = Date.parse(node.dataset.since), until = node.dataset.until ? Date.parse(node.dataset.until) : Date.now();
  return Number.isNaN(since) ? "" : elapsed(until - since);
}

// Ditado por voz: usa o reconhecimento do próprio navegador (em Chrome/Android o áudio vai ao
// serviço de voz do Google; o SheepDesk e o Supabase só recebem o texto que você enviar).
let dictating = null;

function stopDictating() {
  try { dictating?.rec.stop(); } catch { /* já parou */ }
}

function micButton(area) {
  const Speech = window.SpeechRecognition || window.webkitSpeechRecognition;
  if (!Speech) return null;
  const label = el("span", { className: "mic-label", textContent: msg("mic.listening") });
  const btn = el("button", { type: "button", className: "mic", title: msg("mic.title"), attrs: { "aria-label": msg("mic.start"), "aria-pressed": "false" } }, [icon("mic"), label]);
  btn.dataset.mic = "1";
  const set = (on) => {
    btn.classList.toggle("on", on);
    btn.setAttribute("aria-pressed", String(on));
    btn.setAttribute("aria-label", on ? msg("mic.stop") : msg("mic.start"));
  };
  btn.onclick = () => {
    if (dictating?.btn === btn) return stopDictating();
    stopDictating();
    const rec = new Speech();
    rec.lang = LOCALE;
    rec.continuous = true;
    rec.interimResults = true;
    const base = area.value && !/\s$/.test(area.value) ? area.value + " " : area.value;
    rec.onresult = (event) => {
      let said = "";
      for (let i = 0; i < event.results.length; i++) said += event.results[i][0].transcript;
      area.value = (base + said).slice(0, area.maxLength > 0 ? area.maxLength : 4000);
      area.dispatchEvent(new Event("input"));
    };
    rec.onerror = (event) => {
      const why = { "not-allowed": msg("mic.allow"), "service-not-allowed": msg("mic.allow"), network: msg("mic.network"), "audio-capture": msg("mic.none") }[event.error];
      if (why) showError(why);
    };
    rec.onend = () => {
      set(false);
      if (dictating?.rec === rec) dictating = null;
    };
    dictating = { rec, btn };
    set(true);
    showError("");
    try { rec.start(); } catch { rec.onend(); }
  };
  return btn;
}

// Caixa de texto com o ditado e o botão de enviar lado a lado.
function composer(area, button) {
  return el("div", { className: "composer" }, [area, el("div", { className: "composer-actions" }, [micButton(area), button])]);
}

function textarea(key, placeholder, rows = 3) {
  const area = el("textarea", { rows, maxLength: 4000, placeholder, value: drafts.get(key) || "", attrs: { "aria-label": placeholder } });
  area.oninput = () => drafts.set(key, area.value);
  return area;
}

function sendButton(text, disabled, onclick, cls = "primary") {
  return el("button", { type: "button", className: `${cls} send`, disabled, onclick }, [el("span", { textContent: text }), icon("send")]);
}

function summaryBlock(text, title = msg("summary.ai")) {
  if (!text) return null;
  const long = text.length > 360 || text.split("\n").length > 7;
  return el("div", { className: "summary-box" }, [
    el("div", { className: "label", textContent: msg("summary.label") }),
    el("div", { className: "summary" + (long ? " clamp" : ""), textContent: text }),
    long ? el("button", { type: "button", className: "link-btn", textContent: msg("summary.full"), onclick: (e) => textSheet(() => ({ title, text }), null, e) }) : null,
  ]);
}

// ---------------- Arquivos alterados e diff (folha) ----------------

const CODES = () => ({ M: ["M", msg("file.modified"), "mod"], A: ["A", msg("file.new"), "add"], D: ["D", msg("file.deleted"), "del"], R: ["R", msg("file.renamed"), "mod"], C: ["C", msg("file.copied"), "add"], "?": ["?", msg("file.untracked"), "add"], U: ["U", msg("file.conflict"), "del"] });
const codeOf = (code) => CODES()[(code || "M").trim()[0]] || [String(code || "?").slice(0, 1), String(code || ""), "mod"];

function totals(files) {
  const has = files.some((f) => f.add != null || f.del != null);
  return has ? { add: files.reduce((n, f) => n + (f.add || 0), 0), del: files.reduce((n, f) => n + (f.del || 0), 0) } : null;
}

function statNode(add, del) {
  return el("span", { className: "stat" }, [el("span", { className: "plus", textContent: `+${fmt(add)}` }), el("span", { className: "minus", textContent: `−${fmt(del)}` })]);
}

// source() devolve o estado atual: { files, running, diffKey, diffPath, title }.
function filesButton(source, key) {
  const { files, running } = source();
  if (!files?.length) return el("p", { className: "muted", textContent: running ? msg("files.noneYet") : msg("files.none") });
  const t = totals(files);
  const count = msgN("files.changed", files.length, { more: files.length >= 200 ? "+" : "" });
  const risky = files.filter((f) => f.risky).length;
  const btn = el("button", { type: "button", className: "files-btn", attrs: { "aria-haspopup": "dialog" }, onclick: () => openFiles(source, key) }, [
    icon("file"),
    el("span", { className: "grow" }, [
      el("span", { className: "files-count", textContent: count + (running ? ` ${msg("files.soFar")}` : "") }),
      t ? statNode(t.add, t.del) : null,
      risky ? el("span", { className: "files-risk", textContent: msgN("files.risky", risky) }) : null,
    ]),
    icon("chevron"),
  ]);
  btn.dataset.key = key;
  return btn;
}

function loadDiff(src) {
  if (src.running || !src.diffKey || diffs.has(src.diffKey)) return;
  diffs.set(src.diffKey, null);
  diffErrors.delete(src.diffKey);
  rest(src.diffPath).then((rows) => {
    diffs.set(src.diffKey, rows[0]?.diff ?? "");
  }).catch((e) => {
    diffs.delete(src.diffKey);
    diffErrors.set(src.diffKey, e.message);
  }).finally(refreshSheet);
}

function openFiles(source, key) {
  let last = source();
  openSheet((view, ctx) => {
    const src = source() || last;
    last = src;
    const files = src.files || [];
    loadDiff(src);
    if (view == null) {
      const t = totals(files);
      return {
        title: msg("files.title"),
        subtitle: [msgN("common.file", files.length), t && `+${fmt(t.add)} −${fmt(t.del)}`, src.running && msg("files.working")].filter(Boolean).join(" · "),
        tall: true,
        body: el("ul", { className: "file-list", attrs: { role: "list" } }, files.map((f) => {
          const [letter, name, cls] = codeOf(f.code);
          const cut = f.path.lastIndexOf("/");
          return el("li", {}, [el("button", { type: "button", className: "file-row" + (f.risky ? " risky" : ""), onclick: () => ctx.go(f.path) }, [
            el("span", { className: `code ${cls}`, textContent: letter, title: name, attrs: { "aria-label": name } }),
            el("span", { className: "file-name" }, [
              el("span", { className: "base", textContent: f.path.slice(cut + 1) }),
              el("span", { className: "dir", textContent: cut > 0 ? f.path.slice(0, cut) : msg("files.root") }),
              f.risky ? el("span", { className: "file-risk", textContent: msg("files.riskyHint") }) : null,
            ]),
            f.add != null || f.del != null ? statNode(f.add ?? 0, f.del ?? 0) : null,
            icon("chevron"),
          ])]);
        })),
      };
    }
    const f = files.find((x) => x.path === view) || { path: view, code: "M" };
    const cut = f.path.lastIndexOf("/");
    const [, name] = codeOf(f.code);
    let body;
    if (src.running) body = el("p", { className: "muted pad", textContent: msg("diff.whenDone") });
    else if (diffErrors.has(src.diffKey)) body = el("div", { className: "pad stack" }, [
      el("p", { className: "error-text", textContent: msg("diff.failed", { error: diffErrors.get(src.diffKey) }) }),
      el("button", { type: "button", className: "secondary", textContent: msg("common.retry"), onclick: () => { diffErrors.delete(src.diffKey); refreshSheet(); } }),
    ]);
    else if (diffs.get(src.diffKey) == null) body = el("p", { className: "muted pad loading", textContent: msg("diff.loading") });
    else {
      const part = fileDiff(diffs.get(src.diffKey), f.path);
      body = el("div", {}, [
        el("div", { className: "diff-tools" }, [wrapToggle(refreshSheet)]),
        part ? diffView(part.lines) : el("p", { className: "muted pad", textContent: msg("diff.none") }),
      ]);
    }
    return {
      title: f.path.slice(cut + 1),
      subtitle: [name, cut > 0 ? f.path.slice(0, cut) : null, f.add != null || f.del != null ? `+${fmt(f.add ?? 0)} −${fmt(f.del ?? 0)}` : null].filter(Boolean).join(" · "),
      back: true, tall: true, body,
    };
  }, { opener: key, tall: true });
}

// ---------------- Linha do tempo (folha) ----------------

function eventView(e) {
  if (e.kind === "output") {
    const failed = e.code != null && e.code !== 0;
    return el("div", { className: `ev out${failed ? " bad" : ""}` }, [
      el("div", { className: "ev-code", textContent: e.code == null ? msg("tl.output") : failed ? msg("tl.failed", { code: e.code }) : msg("tl.ok") }),
      el("pre", { className: "output", textContent: e.text }),
    ]);
  }
  return el("div", { className: `ev ${e.kind}`, textContent: e.kind === "tool" ? `› ${e.text}` : e.text });
}

function timelineItems(s) {
  const log = talks.get(s.id) || { list: [] };
  return [{ kind: "user", text: s.prompt }, ...log.list];
}

function findSession(id) {
  for (const m of latest) for (const p of m.remote_projects) if (p.ai_sessions?.[0]?.id === id) return p.ai_sessions[0];
  return null;
}
function findTask(id) {
  for (const m of latest) for (const p of m.remote_projects) if (p.ai_tasks?.[0]?.id === id) return p.ai_tasks[0];
  return null;
}

function timeline(s, title) {
  const items = timelineItems(s);
  const key = `tl:${s.id}`;
  const open = () => openSheet(() => {
    const now = findSession(s.id) || s;
    const all = timelineItems(now);
    const shown = all.slice(-200);
    return {
      title, tall: true, bottom: true,
      subtitle: all.length > shown.length ? msg("tl.last", { n: fmt(shown.length), total: fmt(all.length) }) : msgN("common.item", all.length),
      body: el("div", { className: "events" }, shown.map(eventView)),
    };
  }, { opener: key });
  const btn = el("button", { type: "button", className: "link-row", attrs: { "aria-haspopup": "dialog" }, onclick: open }, [
    icon("list"), el("span", { className: "grow", textContent: `${title} (${fmt(items.length)})` }), icon("chevron"),
  ]);
  btn.dataset.key = key;
  return el("div", { className: "timeline" }, [el("div", { className: "events preview" }, items.slice(-3).map(eventView)), btn]);
}

// ---------------- Comandos do projeto (subir, parar, logs) ----------------

const LABELS = {
  pending: () => msg("job.waiting"),
  running: (c) => ({ git_pull: msg("job.pulling"), git_pull_up: msg("job.pullingUp"), up: msg("job.starting"), down: msg("job.stopping"), restart_service: msg("job.restarting", { service: c.service }), logs: msg("job.readingLogs", { service: c.service }) })[c.action],
  done: (c) => ({ git_pull: msg("job.pulled"), git_pull_up: msg("job.pulledUp"), up: msg("job.up"), down: msg("job.down"), restart_service: msg("job.restarted", { service: c.service }), logs: msg("job.logs", { service: c.service }) })[c.action],
  failed: () => msg("job.failed"),
  cancelled: () => msg("state.canceled"),
  expired: () => msg("job.noReply2"),
};
// Tabelas de texto são funções: o idioma pode mudar com a página aberta.
const JOB_CHIP = () => ({ pending: [msg("state.queued"), "pending"], running: [msg("state.running"), "running"], done: [msg("state.done"), "done"], failed: [msg("state.failed"), "failed"], cancelled: [msg("state.canceled"), "stopped"], expired: [msg("state.noReply"), "expired"] });

function send(project, action, service, button, ok) {
  act(() => rest("commands", "POST", { machine_id: project.machine_id, project_id: project.id, action, service: service ?? null }), { button, ok });
}

function cancel(command, button) {
  act(async () => {
    // Na fila, cancela direto; se o computador já pegou, pede para ele parar.
    const path = `commands?id=eq.${command.id}&status=eq.`;
    const done = await rest(path + "pending", "PATCH", { status: "cancelled" });
    if (!done.length) await rest(path + "running", "PATCH", { cancel_requested: true });
  }, { button, ok: msg("common.cancelAsked") });
}

function jobView(command, on) {
  let status = command.status;
  if (status === "pending" && Date.parse(command.expires_at) < Date.now()) status = "expired";
  const busy = status === "pending" || status === "running";
  const text = status === "running" && !on ? msg("job.offline") : LABELS[status](command);
  const detail = status === "running" ? command.progress : command.result;
  const lines = detail ? detail.split("\n") : [];
  const key = `job:${command.id}`;
  const box = el("div", { className: `job ${status}`, attrs: { "aria-live": "polite" } }, [
    el("div", { className: "row" }, [chip(...JOB_CHIP()[status]), el("span", { className: "grow job-text", textContent: text })]),
  ]);
  if (detail) box.append(el("pre", { className: "job-out", textContent: lines.slice(-5).join("\n") }));
  const actions = el("div", { className: "row actions" });
  if (detail && (lines.length > 5 || detail.length > 400)) {
    const title = command.action === "logs" ? msg("job.logs", { service: command.service }) : text;
    const b = el("button", { type: "button", className: "secondary", attrs: { "aria-haspopup": "dialog" }, onclick: () => textSheet(() => {
      const c = latestCommand(command.id) || command;
      const d = (c.status === "running" ? c.progress : c.result) || detail;
      return { title, subtitle: msgN("common.line", d.split("\n").length), text: d, mono: true, bottom: true };
    }, key) }, [icon("list"), el("span", { textContent: command.action === "logs" ? msg("job.fullLogs") : msg("job.fullOutput") })]);
    b.dataset.key = key;
    actions.append(b);
  }
  if (busy) {
    const stopping = command.cancel_requested;
    actions.append(el("button", { type: "button", className: "secondary", textContent: stopping ? msg("common.canceling") : msg("common.cancel"), disabled: stopping, onclick: (e) => cancel(command, e.currentTarget) }));
  }
  if (actions.children.length) box.append(actions);
  return { box, busy };
}

function latestCommand(id) {
  for (const m of latest) for (const p of m.remote_projects) if (p.commands?.[0]?.id === id) return p.commands[0];
  return null;
}

function gitSummary(git) {
  if (git.error) return git.error;
  const parts = [];
  if (git.behind) parts.push(msgN("git.behind", git.behind));
  if (git.ahead) parts.push(msgN("git.ahead", git.ahead));
  if (git.dirty) parts.push(msg("git.dirty"));
  if (!parts.length) parts.push(msg("git.clean"));
  return parts.join(" · ");
}

function serviceSheet(project, s, locked, on) {
  const key = `svc:${project.id}/${s.name}`;
  openSheet(() => {
    const live = (s.state || "").toLowerCase() === "running";
    return {
      title: s.name,
      subtitle: `${project.name} · ${live ? msg("svc.up") : s.state || msg("svc.down")}`,
      body: el("div", { className: "stack pad" }, [
        locked ? el("p", { className: "muted", textContent: on ? msg("svc.wait") : msg("svc.offline") }) : null,
        el("button", { type: "button", className: "secondary big", disabled: locked, onclick: () => { closeSheet(); send(project, "restart_service", s.name, null, msg("svc.restarting", { service: s.name })); } }, [el("span", { textContent: msg("svc.restart", { service: s.name }) })]),
        project.logs_enabled
          ? el("button", { type: "button", className: "secondary big", disabled: locked, onclick: () => { closeSheet(); send(project, "logs", s.name, null, msg("svc.askLogs", { service: s.name })); } }, [el("span", { textContent: msg("svc.logs") })])
          : el("p", { className: "muted", textContent: msg("svc.logsOff") }),
      ]),
    };
  }, { opener: key });
}

// ---------------- IA ----------------

const OPEN_TASK = ["pending", "running", "review", "finishing"];
const OPEN_SESSION = ["pending", "running", "idle"];

const AI_LABELS = () => ({
  pending: msg("ai.waiting"),
  running: msg("ai.working"),
  finishing: msg("ai.finishing"),
  cancelled: msg("ai.canceled"),
  expired: msg("ai.noReply"),
  discarded: msg("ai.discarded"),
  failed: msg("job.failed"),
  done: msg("ai.prOpened"),
});
const TASK_CHIP = () => ({ pending: [msg("state.queued"), "pending"], running: [msg("state.running"), "running"], finishing: [msg("state.finishing"), "running"], review: [msg("state.toReview"), "review"], done: [msg("state.prOpen"), "done"], failed: [msg("state.failed"), "failed"], cancelled: [msg("state.canceledTask"), "stopped"], expired: [msg("state.noReply"), "expired"], discarded: [msg("state.discarded"), "stopped"] });

// O que a IA do projeto está fazendo agora (usado no cabeçalho e no corpo da seção).
function aiModel(project) {
  const task = project.ai_tasks?.[0];
  const s = project.ai_sessions?.[0];
  const modes = project.ai_modes || null;
  const state = task && !(task.status === "pending" && Date.parse(task.expires_at) < Date.now()) ? task.status : task && "expired";
  const open = OPEN_TASK.includes(state);
  const talking = !!s && OPEN_SESSION.includes(s.status) && !(s.status === "pending" && Date.parse(s.expires_at) < Date.now());
  // Com uma conversa aberta, a tarefa anterior (já encerrada) sai da frente.
  const showTask = !!task && (open || !talking);
  const keep = !!s && s.mode === "direct" && !closed.has(s.id);
  const showSession = !!s && (talking || talks.has(s.id) || keep);
  return { task, state, open, s, talking, showTask, showSession, modes, approvals: (project.ai_approvals || []).filter((a) => a.status === "pending") };
}

function aiMeta(m) {
  if (m.approvals.length) return chip(msg("ai.approvalPending"), "running");
  if (m.showSession) {
    const [label, cls] = m.s.mode === "direct" ? directState(m.s) : sessionState(m.s);
    const node = el("span", { className: "meta-row" }, [chip(label, cls)]);
    if (m.s.status === "running" && m.s.turn_started_at) node.append(clock(m.s.turn_started_at));
    return node;
  }
  if (m.showTask) {
    const [label, cls] = m.state === "done" && m.task.mode === "folder" ? [msg("state.kept"), "done"] : m.state === "done" && m.task.pr_fix ? [msg("state.sentToPr"), "done"] : TASK_CHIP()[m.state] || [m.state, "pending"];
    return chip(label, cls);
  }
  return m.modes ? el("span", { className: "badge", textContent: msg("ai.fullAccess") }) : null;
}

function patchTask(task, from, body, opts) {
  act(() => rest(`ai_tasks?id=eq.${task.id}&status=eq.${from}`, "PATCH", body), opts);
}

function cancelTask(task, button) {
  act(async () => {
    const path = `ai_tasks?id=eq.${task.id}&status=eq.`;
    const done = await rest(path + "pending", "PATCH", { status: "cancelled" });
    if (!done.length) await rest(path + "running", "PATCH", { cancel_requested: true });
  }, { button, ok: msg("common.cancelAsked") });
}

function aiView(project, on) {
  const m = aiModel(project);
  const box = el("div", { className: "stack" });
  if (m.showTask) box.append(taskView(m.task, m.state, on));
  if (m.showSession) box.append(m.s.mode === "direct" ? directView(project, m.s, m.talking, on) : sessionView(project, m.s, m.talking, on));
  if (!m.open && !m.talking) {
    if (m.showTask || m.showSession) box.append(el("hr"));
    if (m.modes?.direct) {
      box.append(directStart(project, on));
      // Os modos de antes continuam aqui, como opção.
      box.append(disclosure({ key: `${project.id}:seguro`, title: msg("ai.safeMode"), className: "sub", body: taskForm(project, on, m.modes) }));
    } else box.append(...taskForm(project, on, m.modes));
  }
  return box;
}

// Estados de uma correção de PR que já foram vistos (para recarregar o PR quando for enviada).
const fixSeen = new Map();

function taskView(task, state, on) {
  if (task.pr_fix) return fixSummary(task, state, on);
  const box = el("div", { className: "stack" });
  const where = task.mode === "folder" ? (task.commands ? msg("ai.where.folderCmd") : msg("ai.where.folder")) : task.commands ? msg("ai.where.copyCmd") : msg("ai.where.copy");
  box.append(el("div", { className: "muted", textContent: where }));
  const offline = !on && (state === "running" || state === "finishing");
  if (offline) box.append(el("div", { className: "warn", textContent: msg("ai.offlineTask") }));
  else if (state === "review" && task.request) box.append(el("div", { className: "now", textContent: msg("ai.finishing") }));
  else if (["pending", "finishing", "expired", "cancelled", "discarded"].includes(state)) box.append(el("div", { className: "muted", textContent: AI_LABELS()[state] }));
  if (task.progress && state === "running") box.append(el("div", { className: "now", textContent: msg("ai.now", { what: task.progress }) }));
  if ((state === "failed" || state === "discarded" || state === "done") && task.error) box.append(el("div", { className: "err-box", textContent: task.error }));
  if (state === "done" && task.mode !== "folder" && task.summary) box.append(summaryBlock(task.summary));
  if (state === "done" && /^https:\/\//.test(task.pr_url || "")) {
    box.append(el("a", { className: "button-link primary", href: task.pr_url, target: "_blank", rel: "noopener noreferrer" }, [el("span", { textContent: msg("ai.openPull") }), icon("external")]));
    box.append(el("div", { className: "muted url", textContent: task.pr_url }));
  }
  if (state === "pending" || state === "running")
    box.append(el("button", { type: "button", className: "danger", textContent: task.cancel_requested ? msg("common.canceling") : msg("ai.cancelTask"), disabled: task.cancel_requested, onclick: (e) => cancelTask(task, e.currentTarget) }));
  if (state === "review" && !task.request) box.append(reviewView(task, !on));
  return box;
}

// Correção de PR no cartão do projeto: o acompanhamento completo fica na tela do PR.
function fixSummary(task, state, on) {
  const n = task.pr_fix.number;
  const project = findProjectOfTask(task.id);
  const box = el("div", { className: "stack" }, [el("div", { className: "muted", textContent: msg("ai.fixOf", { number: n }) })]);
  if (state === "running" && task.progress) box.append(el("div", { className: "now", textContent: msg("ai.now", { what: task.progress }) }));
  else if (state === "review" && !task.request) box.append(el("div", { className: "muted", textContent: msg("ai.fixReady") }));
  else if (state === "done") box.append(el("div", { className: "muted", textContent: msg("ai.fixSent", { number: n }) }));
  else if (AI_LABELS()[state] && state !== "running") box.append(el("div", { className: "muted", textContent: AI_LABELS()[state] }));
  if ((state === "failed" || state === "discarded") && task.error) box.append(el("div", { className: "err-box", textContent: task.error }));
  if (!on && (state === "running" || state === "finishing")) box.append(el("div", { className: "warn", textContent: msg("ai.fixOffline") }));
  if (project) box.append(el("button", { type: "button", className: state === "review" ? "primary" : "secondary", onclick: () => PR.openLink(`#/p/${project}/pr/${n}/resumo`) }, [el("span", { textContent: state === "review" ? msg("ai.reviewInPr") : msg("ai.openPrN", { number: n }) }), icon("chevron")]));
  return box;
}

function findProjectOfTask(id) {
  for (const m of latest) for (const p of m.remote_projects) if (p.ai_tasks?.[0]?.id === id) return p.id;
  return null;
}

function reviewView(task, locked) {
  const box = el("div", { className: "stack" });
  const files = task.files || [];
  if (task.error) box.append(el("div", { className: "err-box", textContent: task.error }));
  box.append(summaryBlock(task.summary) || el("p", { className: "muted", textContent: msg("summary.none") }));
  box.append(filesButton(() => {
    const t = findTask(task.id) || task;
    return { files: t.files || [], running: false, diffKey: `${t.id}/${t.updated_at}`, diffPath: `ai_tasks?id=eq.${t.id}&select=diff` };
  }, `files:${task.id}`));
  // A decisão fica presa no rodapé da tela enquanto o resultado está à vista.
  const decide = el("div", { className: "decide" });
  if (task.mode === "folder") {
    decide.append(
      el("button", { type: "button", className: "danger", textContent: msg("ai.undo"), disabled: locked || !files.length, onclick: async (e) => {
        const b = e.currentTarget;
        if (await confirmSheet({ title: msg("ai.undoTitle"), text: msg("ai.undoText"), ok: msg("ai.undo") }))
          patchTask(task, "review", { request: "discard" }, { button: b, ok: msg("ai.undoSent") });
      } }),
      el("button", { type: "button", className: "primary", textContent: msg("ai.keep"), disabled: locked, onclick: async (e) => {
        const b = e.currentTarget;
        if (await confirmSheet({ title: msg("ai.keepTitle"), text: msg("ai.keepText"), ok: msg("ai.keepOk"), danger: false }))
          patchTask(task, "review", { request: "keep" }, { button: b, ok: msg("ai.keepSent") });
      } }),
    );
  } else {
    decide.append(
      el("button", { type: "button", className: "danger", textContent: msg("ai.discard"), disabled: locked, onclick: async (e) => {
        const b = e.currentTarget;
        if (await confirmSheet({ title: msg("ai.discardTitle"), text: msg("ai.discardText"), ok: msg("ai.discard") }))
          patchTask(task, "review", { request: "discard" }, { button: b, ok: msg("ai.discardSent") });
      } }),
      el("button", { type: "button", className: "primary", textContent: msg("ai.openPr"), disabled: locked || !files.length, onclick: async (e) => {
        const b = e.currentTarget;
        if (await confirmSheet({ title: msg("ai.openPrTitle"), text: msg("ai.openPrText"), ok: msg("ai.openPr"), danger: false }))
          patchTask(task, "review", { request: "open_pr" }, { button: b, ok: msg("ai.openPrSent") });
      } }),
    );
  }
  box.append(decide);
  const area = textarea(`f${task.id}`, msg("ai.adjustHint"), 2);
  box.append(composer(area, sendButton(msg("ai.adjust"), locked, (e) => {
    const text = area.value.trim();
    if (!text) return need(area, msg("ai.adjustNeed"));
    drafts.delete(`f${task.id}`);
    patchTask(task, "review", { request: "followup", followup: text }, { button: e.currentTarget, ok: msg("ai.adjustSent") });
  }, "secondary")));
  return box;
}

// O pedido de sempre (cópia ou pasta, com ou sem comandos) e a conversa com aprovação.
function taskForm(project, on, modes) {
  const area = textarea(project.id, msg("ai.taskHint"), 4);
  const info = project.ai_info || {};
  const names = info.branches || [];
  const wanted = drafts.get(`b${project.id}`);
  const chosen = names.includes(wanted) ? wanted : info.current || info.default;
  const pick = el("select", { disabled: !names.length }, names.map((n) => el("option", { value: n, textContent: n === info.current ? msg("ai.branchNow", { branch: n }) : n, selected: n === chosen })));
  pick.onchange = () => drafts.set(`b${project.id}`, pick.value);
  // Onde a IA trabalha: só aparecem as opções que o computador oferece agora.
  const folder = !!modes?.folder && drafts.get(`m${project.id}`) === "folder";
  const where = el("select", {}, [
    el("option", { value: "copy", textContent: msg("ai.optCopy"), selected: !folder }),
    ...(modes?.folder ? [el("option", { value: "folder", textContent: msg("ai.optFolder"), selected: folder })] : []),
  ]);
  where.onchange = () => { drafts.set(`m${project.id}`, where.value); lastPaint = ""; paint(latest); };
  const commands = el("input", { type: "checkbox", checked: drafts.get(`c${project.id}`) === "1" });
  commands.onchange = () => drafts.set(`c${project.id}`, commands.checked ? "1" : "");
  const options = [];
  if (modes?.folder) options.push(el("label", { className: "field" }, [el("span", { textContent: msg("ai.whereLabel") }), where]));
  if (!folder) options.push(el("label", { className: "field" }, [el("span", { textContent: msg("ai.fromBranch") }), pick]));
  if (modes?.commands) options.push(el("label", { className: "check" }, [commands, el("span", { textContent: msg("ai.canRun") })]));
  const optMeta = [folder ? msg("ai.metaFolder") : msg("ai.metaCopy"), !folder && chosen, modes?.commands && commands.checked ? msg("ai.metaCmd") : null].filter(Boolean).join(" · ");
  const nodes = [
    el("div", { className: "form-title", textContent: msg("ai.askTask") }),
    area,
    disclosure({ key: `${project.id}:opcoes-tarefa`, title: msg("ai.options"), meta: el("span", { className: "muted", textContent: optMeta }), className: "sub", body: options }),
    el("div", { className: "composer-actions" }, [micButton(area), sendButton(msg("ai.askAi"), !on, (e) => {
      const text = area.value.trim();
      if (!text) return need(area, msg("ai.taskNeed"));
      drafts.delete(project.id);
      const body = { machine_id: project.machine_id, project_id: project.id, prompt: text, base_branch: !folder && names.length ? pick.value : null };
      if (folder) body.mode = "folder";
      if (modes?.commands && commands.checked) body.commands = true;
      act(() => rest("ai_tasks", "POST", body), { button: e.currentTarget, ok: msg("ai.taskSent") });
    })]),
  ];
  if (modes?.session) {
    const talk = textarea(`t${project.id}`, msg("ai.firstMsg"), 2);
    nodes.push(disclosure({ key: `${project.id}:conversa`, title: msg("ai.orTalk"), className: "sub", body: [
      el("p", { className: modes.jailed ? "muted" : "warn", textContent: modes.jailed ? msg("ai.talkJailed") : msg("ai.talkFree") }),
      composer(talk, sendButton(msg("ai.talkStart"), !on, (e) => {
        const text = talk.value.trim();
        if (!text) return need(talk, msg("ai.firstMsgNeed"));
        drafts.delete(`t${project.id}`);
        act(async () => {
          const rows = await rest("ai_sessions", "POST", { machine_id: project.machine_id, project_id: project.id, prompt: text });
          if (rows[0]) talks.set(rows[0].id, { last: 0, list: [] });
        }, { button: e.currentTarget, ok: msg("ai.talkStarted") });
      }, "secondary")),
    ] }));
  }
  return nodes;
}

// ---------------- Pedir à IA no computador ----------------

function askNotify() {
  if ("Notification" in window && Notification.permission === "default") Notification.requestPermission().catch(() => {});
}

function directStart(project, on) {
  const info = project.ai_info || {};
  const key = `d${project.id}`;
  const area = textarea(key, msg("direct.hint"), 4);
  const ask = el("input", { type: "checkbox", checked: drafts.get(`a${project.id}`) === "1" });
  const meta = el("span", { className: "muted", textContent: ask.checked ? msg("direct.asks") : msg("direct.free") });
  ask.onchange = () => { drafts.set(`a${project.id}`, ask.checked ? "1" : ""); meta.textContent = ask.checked ? msg("direct.asks") : msg("direct.free"); };
  return el("div", { className: "stack" }, [
    el("div", {}, [
      el("div", { className: "form-title", textContent: msg("direct.title") }),
      el("p", { className: "muted", textContent: info.current ? msg("direct.text", { branch: info.current }) : msg("direct.textCurrent") }),
    ]),
    area,
    disclosure({ key: `${project.id}:opcoes`, title: msg("ai.options"), meta, className: "sub", body: [
      el("label", { className: "check" }, [ask, el("span", { textContent: msg("direct.askFirst") })]),
    ] }),
    el("div", { className: "composer-actions" }, [micButton(area), sendButton(msg("direct.send"), !on, (e) => {
      const text = area.value.trim();
      if (!text) return need(area, msg("direct.need"));
      askNotify();
      act(async () => {
        const rows = await rest("ai_sessions", "POST", { machine_id: project.machine_id, project_id: project.id, prompt: text, mode: "direct", ask: ask.checked });
        drafts.delete(key);
        if (rows[0]) talks.set(rows[0].id, { last: 0, list: [] });
      }, { button: e.currentTarget, ok: msg("direct.sent") });
    })]),
  ]);
}

function directState(s) {
  let status = s.status;
  if (status === "pending" && Date.parse(s.expires_at) < Date.now()) status = "expired";
  if (status === "pending") return [msg("state.queued"), "pending"];
  if (status === "running") return [msg("state.running"), "running"];
  if (status === "expired") return [msg("state.noReply"), "expired"];
  if (status === "failed" || s.last_result === "failed") return [msg("state.failed"), "failed"];
  if (status === "cancelled" || s.last_result === "stopped") return [msg("state.stopped"), "stopped"];
  if (status === "idle") return [msg("state.finished"), "done"];
  return [s.last_result === "done" ? msg("state.finishedEnded") : msg("state.ended"), "done"];
}

function endSession(s, button, text) {
  confirmSheet({ title: msg("talk.endTitle"), text, ok: msg("talk.endOk") }).then((yes) => {
    if (!yes) return;
    act(async () => {
      const done = await rest(`ai_sessions?id=eq.${s.id}&status=eq.pending`, "PATCH", { status: "cancelled" });
      if (!done.length) await rest(`ai_sessions?id=eq.${s.id}&status=in.(running,idle)`, "PATCH", { end_requested: true });
    }, { button, ok: msg("talk.ending") });
  });
}

function interruptButton(s, label, busyLabel) {
  if (s.status !== "running") return null;
  return el("button", { type: "button", className: "danger small", disabled: s.interrupt_requested, onclick: (e) =>
    act(() => rest(`ai_sessions?id=eq.${s.id}&status=eq.running`, "PATCH", { interrupt_requested: true }), { button: e.currentTarget, ok: msg("talk.stopSent") }),
  }, [icon("stop"), el("span", { textContent: s.interrupt_requested ? busyLabel : label })]);
}

function directView(project, s, talking, on) {
  const box = el("div", { className: "stack" });
  const mode = s.branch ? msg("direct.mode", { branch: s.branch, approval: s.ask ? msg("direct.asksCmd") : msg("direct.free") }) : msg("direct.modeCurrent");
  const line = el("div", { className: "muted grow" }, [mode]);
  // Trabalhando, o relógio fica no cabeçalho da seção; no fim, aqui mostra quanto durou.
  if (s.turn_started_at && s.status !== "pending" && s.status !== "running") line.append(` · ${msg("direct.took")} `, clock(s.turn_started_at, s.turn_ended_at || s.updated_at));
  box.append(el("div", { className: "row top" }, [line, interruptButton(s, msg("direct.stop"), msg("job.stopping"))]));
  if (s.status === "pending") box.append(el("div", { className: "muted", textContent: Date.parse(s.expires_at) < Date.now() ? msg("common.noReply5") : msg("job.waiting") }));
  if (!on && talking) box.append(el("div", { className: "warn", textContent: msg("direct.offline") }));
  box.append(el("div", { className: "prompt-quote" }, [el("span", { className: "label", textContent: msg("direct.request") }), el("span", { className: "clamp2", textContent: s.prompt })]));
  if (s.status === "running" && s.progress) box.append(el("div", { className: "now", textContent: msg("ai.now", { what: s.progress }) }));
  const running = s.status === "running" || s.status === "pending";
  if (s.status !== "pending") box.append(filesButton(() => {
    const n = findSession(s.id) || s;
    const run = n.status === "running" || n.status === "pending";
    return { files: n.files || [], running: run, diffKey: `${n.id}/${n.turn}/${n.status}`, diffPath: `ai_sessions?id=eq.${n.id}&select=diff` };
  }, `files:${s.id}`));
  if (!running && s.summary) box.append(summaryBlock(s.summary));
  if (s.error && !talking) box.append(el("div", { className: "err-box", textContent: s.error }));
  box.append(timeline(s, msg("tl.title")));
  if (talking) {
    const area = textarea(`s${s.id}`, s.status === "running" ? msg("direct.msgLater") : msg("direct.msg"), 2);
    box.append(composer(area, sendButton(msg("talk.send"), !on, (e) => {
      const text = area.value.trim();
      if (!text) return need(area, msg("talk.need"));
      act(async () => {
        await rest("ai_events", "POST", { session_id: s.id, machine_id: project.machine_id, kind: "user", text });
        drafts.delete(`s${s.id}`);
      }, { button: e.currentTarget, ok: msg("talk.sent") });
    })));
    box.append(el("button", { type: "button", className: "link-btn danger-text", textContent: s.end_requested ? msg("talk.endingShort") : msg("talk.end"), disabled: s.end_requested, onclick: (e) =>
      endSession(s, e.currentTarget, msg("direct.endText")) }));
  } else {
    box.append(el("button", { type: "button", className: "secondary", textContent: msg("common.close"), onclick: () => {
      closed.add(s.id);
      localStorage.setItem(CLOSED, JSON.stringify([...closed].slice(-50)));
      talks.delete(s.id); lastPaint = ""; paint(latest);
      toast(msg("direct.closed"));
    } }));
  }
  return box;
}

function sessionState(s) {
  let status = s.status;
  if (status === "pending" && Date.parse(s.expires_at) < Date.now()) status = "expired";
  return { pending: [msg("state.queued"), "pending"], running: [msg("state.running"), "running"], idle: [msg("state.yourTurn"), "review"], ended: [msg("state.ended"), "stopped"], failed: [msg("state.failed"), "failed"], cancelled: [msg("state.canceledTask"), "stopped"], expired: [msg("state.noReply"), "expired"] }[status] || [status, "pending"];
}

function sessionView(project, s, talking, on) {
  const box = el("div", { className: "stack" });
  box.append(el("div", { className: "row" }, [el("span", { className: "muted grow", textContent: s.jailed === false ? msg("talk.free") : msg("talk.jailed") }), interruptButton(s, msg("talk.interrupt"), msg("talk.interrupting")) || ""]));
  if (!on && talking) box.append(el("div", { className: "warn", textContent: msg("talk.offline") }));
  else if (s.status === "pending") box.append(el("div", { className: "muted", textContent: msg("talk.waiting") }));
  if (s.jailed === false) box.append(el("div", { className: "warn", textContent: msg("talk.freeWarn") }));
  if (s.status === "running" && s.progress) box.append(el("div", { className: "now", textContent: msg("ai.now", { what: s.progress }) }));
  box.append(timeline(s, msg("tl.talk")));
  if (s.error && !talking) box.append(el("div", { className: "err-box", textContent: s.error }));
  if (talking) {
    const area = textarea(`s${s.id}`, s.status === "running" ? msg("talk.msgLater") : msg("talk.msg"), 2);
    box.append(composer(area, sendButton(msg("talk.send"), !on, (e) => {
      const text = area.value.trim();
      if (!text) return need(area, msg("talk.need"));
      drafts.delete(`s${s.id}`);
      act(() => rest("ai_events", "POST", { session_id: s.id, machine_id: project.machine_id, kind: "user", text }), { button: e.currentTarget, ok: msg("talk.sent") });
    })));
    box.append(el("button", { type: "button", className: "link-btn danger-text", textContent: s.end_requested ? msg("talk.endingShort") : msg("talk.end"), disabled: s.end_requested, onclick: (e) =>
      endSession(s, e.currentTarget, msg("talk.endText")) }));
  } else {
    box.append(el("button", { type: "button", className: "secondary", textContent: msg("talk.close"), onclick: () => { talks.delete(s.id); lastPaint = ""; paint(latest); } }));
  }
  return box;
}

// ---------------- Aprovações ----------------

function left(approval) {
  const s = Math.max(0, Math.round((Date.parse(approval.expires_at) - Date.now()) / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

function approvalsView(project, on) {
  return (project.ai_approvals || []).filter((a) => a.status === "pending").map((a) => {
    const expired = Date.parse(a.expires_at) < Date.now();
    const edit = ["Edit", "Write", "MultiEdit", "NotebookEdit"].includes(a.tool);
    const verb = a.tool === "Bash" ? msg("appr.run") : edit ? msg("appr.edit") : a.tool === "Read" ? msg("appr.read") : msg("appr.use", { tool: a.tool });
    const remember = a.tool === "Bash" ? msg("appr.keepCmd") : edit ? msg("appr.keepEdit") : msg("appr.keep");
    const answer = (status, keep, button, ok) => act(async () => {
      const rows = await rest(`ai_approvals?id=eq.${a.id}&status=eq.pending`, "PATCH", { status, remember: keep });
      if (!rows.length) throw new Error(msg("appr.gone"));
    }, { button, ok });
    const count = el("span", { className: "countdown", textContent: expired ? msg("appr.expired") : msg("appr.left", { time: left(a) }) });
    count.dataset.expires = a.expires_at;
    return el("div", { className: "approval", attrs: { role: "group", "aria-label": verb } }, [
      el("div", { className: "row" }, [el("b", { className: "grow", textContent: verb }), count]),
      el("pre", { textContent: a.summary }),
      el("div", { className: "row actions" }, [
        el("button", { type: "button", className: "secondary", textContent: msg("appr.deny"), disabled: expired, onclick: (e) => answer("denied", false, e.currentTarget, msg("appr.denied")) }),
        el("button", { type: "button", className: "primary", textContent: msg("appr.approve"), disabled: !on || expired, onclick: (e) => answer("approved", false, e.currentTarget, msg("appr.approved")) }),
      ]),
      el("button", { type: "button", className: "link-btn", textContent: `${remember} ${msg(a.session_id ? "appr.onlyTalk" : "appr.onlyTask")}`, disabled: !on || expired, onclick: (e) => answer("approved", true, e.currentTarget, msg("appr.kept")) }),
    ]);
  });
}

// ---------------- Computador e projetos ----------------

function hasLive(machine) {
  return machine.remote_projects.some((p) => p.ai_modes || (p.ai_approvals || []).length ||
    OPEN_TASK.includes(p.ai_tasks?.[0]?.status) || OPEN_SESSION.includes(p.ai_sessions?.[0]?.status));
}

async function stopAll(machine, button) {
  const yes = await confirmSheet({ title: msg("stop.title", { machine: machine.name }), ok: msg("stop.all"), opener: `stop:${machine.id}`,
    text: msg("stop.text") });
  if (!yes) return;
  act(async () => {
    const m = machine.id, errors = [];
    const steps = [
      [`machines?id=eq.${m}`, { stop_requested_at: new Date().toISOString() }],
      [`ai_approvals?machine_id=eq.${m}&status=eq.pending`, { status: "cancelled" }],
      [`ai_sessions?machine_id=eq.${m}&status=eq.pending`, { status: "cancelled" }],
      [`ai_sessions?machine_id=eq.${m}&status=in.(running,idle)`, { end_requested: true }],
      [`ai_tasks?machine_id=eq.${m}&status=eq.pending`, { status: "cancelled" }],
      [`ai_tasks?machine_id=eq.${m}&status=eq.running`, { cancel_requested: true }],
    ];
    for (const [path, body] of steps) await rest(path, "PATCH", body).catch((e) => errors.push(e.message));
    if (errors.length) throw new Error(msg("stop.partial", { error: errors[0] }));
  }, { button, ok: msg("talk.stopSent") });
}

function projectView(project, on, single) {
  const job = project.commands[0] && jobView(project.commands[0], on);
  const locked = !on || !!job?.busy;
  const services = project.services || [];
  const live = services.filter((s) => (s.state || "").toLowerCase() === "running").length;
  // Sem serviços e sem Git, o cartão explica por que não há botões.
  const sub = [services.length ? msg("svc.count", { live, total: services.length }) : null, project.git && !project.git.error ? project.git.branch : null].filter(Boolean).join(" · ")
    || (services.length || project.ai_enabled || project.pr_enabled ? "" : msg("svc.noDocker"));
  const card = el("article", { className: "card", attrs: { "aria-label": project.name, "data-pid": project.id } }, [
    el("div", { className: "card-head" }, [el("h3", { textContent: project.name }), sub ? el("div", { className: "muted", textContent: sub }) : null]),
  ]);
  // Decisões urgentes primeiro, fora das seções recolhíveis.
  card.append(...approvalsView(project, on));
  if (job) card.append(job.box);
  // PRs e tarefas: telas próprias, abertas por estas duas linhas.
  if (project.pr_enabled) card.append(PR.links(project));

  if (project.ai_enabled) {
    const m = aiModel(project);
    const active = m.open || m.talking || m.showSession || m.approvals.length > 0;
    card.append(disclosure({ key: `${project.id}:ia`, def: single || active, title: msg("ai.title"), meta: aiMeta(m), body: [aiView(project, on)] }));
  }

  // Sem serviços (projeto sem Docker, ou compose que não pôde ser lido), não há o que subir nem parar.
  const docker = services.length > 0;
  const svcBody = [
    el("div", { className: "row actions" }, [
      el("button", { type: "button", className: "primary", textContent: msg("svc.start"), disabled: locked, onclick: (e) => send(project, "up", null, e.currentTarget, msg("sent.up")) }),
      el("button", { type: "button", className: "danger", textContent: msg("svc.stop"), disabled: locked, onclick: async (e) => {
        const b = e.currentTarget;
        if (await confirmSheet({ title: msg("svc.stopTitle", { project: project.name }), text: msg("svc.stopText"), ok: msg("svc.stopOk") })) send(project, "down", null, b, msg("sent.down"));
      } }),
    ]),
    services.length
      ? el("div", { className: "services" }, services.map((s) => {
        const b = el("button", { type: "button", className: "svc", attrs: { "aria-haspopup": "dialog" }, onclick: () => serviceSheet(project, s, locked, on) }, [
          el("i", { className: "dot" + ((s.state || "").toLowerCase() === "running" ? " on" : ""), attrs: { "aria-hidden": "true" } }),
          el("span", { textContent: s.name }),
          el("span", { className: "sr", textContent: ` (${msg((s.state || "").toLowerCase() === "running" ? "svc.up" : "svc.down")})` }),
        ]);
        b.dataset.key = `svc:${project.id}/${s.name}`;
        return b;
      }))
      : el("p", { className: "muted", textContent: msg("svc.none") }),
    services.length ? el("p", { className: "hint", textContent: msg("svc.hint") }) : null,
  ];
  if (docker) card.append(disclosure({ key: `${project.id}:svc`, def: !project.ai_enabled, title: msg("svc.title"), meta: el("span", { className: "muted", textContent: msg("svc.meta", { live, total: services.length }) }), body: svcBody }));

  if (project.git) {
    card.append(disclosure({ key: `${project.id}:git`, def: false, title: "Git", meta: el("span", { className: "muted ellipsis", textContent: project.git.error ? msg("common.error") : `${project.git.branch} · ${gitSummary(project.git)}` }), body: [
      el("div", { className: project.git.error ? "err-box" : "muted", textContent: project.git.error ? project.git.error : msg("git.branch", { branch: project.git.branch, summary: gitSummary(project.git) }) }),
      el("div", { className: "row actions" }, [
        el("button", { type: "button", className: "secondary", textContent: msg("git.pull"), disabled: locked, onclick: (e) => send(project, "git_pull", null, e.currentTarget, msg("sent.pull")) }),
        docker ? el("button", { type: "button", className: "secondary", textContent: msg("git.pullUp"), disabled: locked, onclick: (e) => send(project, "git_pull_up", null, e.currentTarget, msg("sent.pullUp")) }) : null,
      ]),
    ] }));
  }
  return card;
}

// Aberto por um aviso (#/p/<projeto>): rola até o cartão e abre a seção da IA.
let wantFocus = null;
function focusOn(pid) {
  wantFocus = pid;
  setOpen(`${pid}:ia`, true);
  lastPaint = "";
}
function focusProject() {
  if (!wantFocus) return;
  const card = document.querySelector(`[data-pid="${CSS.escape(wantFocus)}"]`);
  if (!card) return;
  wantFocus = null;
  card.scrollIntoView({ block: "start" });
  card.querySelector(".disc-btn")?.focus({ preventScroll: true });
}

function empty(title, text) {
  return el("div", { className: "empty" }, [el("b", { textContent: title }), el("p", { className: "muted", textContent: text })]);
}

function paint(machines) {
  latest = machines;
  // Numa tela de PRs, de tarefas ou do resumo do dia, quem desenha é prs.js.
  if (PR.tick()) return;
  // Quem está digitando (ou ditando) não pode perder o texto nem o foco por uma atualização.
  if (document.activeElement?.tagName === "TEXTAREA" && $("machines").contains(document.activeElement)) return;
  if (dictating || document.activeElement?.dataset?.mic) return;
  const snapshot = JSON.stringify(machines) + machines.map((m) => online(m)).join() + [...talks.values()].map((t) => t.last).join() + Math.floor(Date.now() / 15000);
  if (snapshot === lastPaint) return;
  lastPaint = snapshot;
  const y = scrollY;
  const nodes = machines.map((machine) => {
    const on = online(machine);
    const head = el("div", { className: "machine-head" }, [
      el("span", { className: "dot" + (on ? " on" : ""), attrs: { "aria-hidden": "true" } }),
      el("div", { className: "grow" }, [
        el("h2", { textContent: machine.name }),
        el("div", { className: "muted", textContent: on ? msg("home.online") : msg("home.offline", { ago: ago(machine.last_seen) }) }),
      ]),
    ]);
    if (hasLive(machine)) {
      const b = el("button", { type: "button", className: "danger small", onclick: (e) => stopAll(machine, e.currentTarget) }, [icon("power"), el("span", { textContent: msg("stop.all") })]);
      b.dataset.key = `stop:${machine.id}`;
      head.append(b);
    }
    const section = el("section", { className: "machine", attrs: { "aria-label": machine.name } }, [head]);
    const single = machine.remote_projects.length === 1;
    section.append(...machine.remote_projects.map((project) => projectView(project, on, single)));
    if (!machine.remote_projects.length)
      section.append(empty(msg("home.noProjects"), msg("home.noProjectsText")));
    return section;
  });
  if (!nodes.length) nodes.push(empty(msg("home.noComputer"), msg("home.noComputerText")));
  else {
    const digest = DIGEST.entry();
    if (digest) nodes.unshift(digest);
    nodes.push(MFA.card());
    if (typeof PUSH !== "undefined") nodes.push(PUSH.card());
  }
  $("machines").replaceChildren(...nodes);
  focusProject();
  $("machines").setAttribute("aria-busy", "false");
  scrollTo(0, y);
  refreshSheet();
}

function online(machine) {
  return Date.now() - Date.parse(machine.last_seen) < 40000;
}

// Baixa as mensagens novas das conversas abertas (e das que acabaram de terminar).
// Na primeira vez (celular reaberto), traz as 200 mais recentes; depois, só as novas.
async function loadTalks(machines) {
  for (const m of machines) for (const p of m.remote_projects) {
    const s = p.ai_sessions?.[0];
    if (!s) continue;
    const open = OPEN_SESSION.includes(s.status);
    const keep = s.mode === "direct" && !closed.has(s.id);
    if (!open && !talks.has(s.id) && !keep) continue;
    const log = talks.get(s.id) || { last: 0, list: [], done: false };
    if (log.done) continue;
    const fields = "select=id,kind,text,code";
    const rows = log.last
      ? await rest(`ai_events?session_id=eq.${s.id}&id=gt.${log.last}&order=id.asc&limit=200&${fields}`)
      : (await rest(`ai_events?session_id=eq.${s.id}&order=id.desc&limit=200&${fields}`)).reverse();
    for (const e of rows) if (e.id > log.last) { log.list.push(e); log.last = e.id; }
    if (log.list.length > 400) log.list.splice(0, log.list.length - 400);
    if (!open) log.done = true;
    talks.set(s.id, log);
  }
}

// Avisa quando um pedido à IA no computador termina: título da aba, vibração e notificação
// (se o navegador deixar). Só com a página aberta: não há push com ela fechada.
function notifyDone(machines) {
  for (const m of machines) for (const p of m.remote_projects) {
    const s = p.ai_sessions?.[0];
    if (!s || s.mode !== "direct") continue;
    const before = seenStatus.get(s.id);
    seenStatus.set(s.id, s.status);
    if (!(before === "running" || before === "pending") || s.status === "running" || s.status === "pending") continue;
    const [label, cls] = directState(s);
    document.title = `${s.status === "idle" && cls === "done" ? "✓" : "!"} ${label} · SheepDesk`;
    toast(msg("home.aiIn", { project: p.name, state: label }));
    try { navigator.vibrate?.(200); } catch {}
    if ("Notification" in window && Notification.permission === "granted") {
      try { new Notification(msg("home.aiOnPc", { state: label }), { body: p.name, tag: s.id }); } catch {}
    }
  }
}

function working() {
  return latest.some((m) => m.remote_projects.some((p) => {
    const s = p.ai_sessions?.[0];
    return s?.mode === "direct" && (s.status === "running" || s.status === "pending");
  }));
}

let ticking = false;
async function tick() {
  clearTimeout(timer);
  // Com a aba em segundo plano, só continua olhando se a IA estiver trabalhando (para avisar no fim).
  if (!session || ticking || (document.hidden && !working())) return;
  ticking = true;
  try {
    await checkSchema();
    const machines = await rest(
      "machines?select=id,name,last_seen,remote_projects(id,machine_id,name,services,logs_enabled,git,ai_enabled,ai_info,ai_modes,pr_enabled,pr_info,tasks_enabled," + (schema.version >= 14 ? "work_enabled,work_info," : "") + (schema.version >= 15 ? "reply_enabled," : "") + "ai_tasks(id,status,request,progress,summary,files,branch,pr_url,error,cancel_requested,expires_at,updated_at,mode,commands,turn,pr_fix,fix_info),ai_sessions(id,status,prompt,progress,error,jailed,interrupt_requested,end_requested,expires_at,mode,ask,branch,files,summary,last_result,turn,turn_started_at,turn_ended_at,updated_at),ai_approvals(id,tool,summary,status,expires_at,task_id,session_id),commands(id,action,service,status,progress,result,cancel_requested,expires_at))" +
      "&order=last_seen.desc&remote_projects.order=name&remote_projects.commands.order=created_at.desc&remote_projects.commands.limit=1&remote_projects.ai_tasks.order=created_at.desc&remote_projects.ai_tasks.limit=1" +
      "&remote_projects.ai_sessions.order=created_at.desc&remote_projects.ai_sessions.limit=1&remote_projects.ai_approvals.status=eq.pending&remote_projects.ai_approvals.order=created_at.asc");
    await loadTalks(machines).catch(() => {});
    notifyDone(machines);
    if (typeof PUSH !== "undefined") PUSH.load();
    MFA.load();
    DIGEST.loadHome();
    if (session) paint(machines);
    if ($("error").dataset.poll) { delete $("error").dataset.poll; showError(); }
  } catch (e) {
    if (session) { $("error").dataset.poll = "1"; showError(navigator.onLine ? e.message : msg("common.offlineRetry")); }
  }
  ticking = false;
  if (session) timer = setTimeout(tick, document.hidden ? 10000 : 3000);
}

function render() {
  $("setup").hidden = READY;
  const waiting = READY && !session && !!MFA.waiting();
  $("code").hidden = !waiting;
  if (waiting && document.activeElement !== $("code").code) $("code").code.focus();
  if (!READY) {
    showSetup();
    $("login").hidden = $("machines").hidden = $("logout").hidden = true;
    return;
  }
  $("login").hidden = !!session || waiting;
  $("machines").hidden = $("logout").hidden = !session;
  // prs.js carrega depois deste arquivo: na primeira chamada ele ainda não existe.
  if (session && typeof PR !== "undefined" && PR.route.name !== "home") PR.show();
  if (session && !$("machines").children.length) $("machines").replaceChildren(el("p", { className: "muted loading", textContent: msg("home.loading") }));
  if (session) tick();
}

$("login").onsubmit = async (event) => {
  event.preventDefault();
  const form = event.target, button = form.querySelector("button");
  button.disabled = true;
  button.classList.add("busy");
  showError();
  try {
    await token("password", { email: form.email.value.trim(), password: form.password.value });
    form.reset();
    render();
  } catch (e) {
    if (e.needsCode) { form.reset(); render(); }
    else showError(e.message);
  }
  button.disabled = false;
  button.classList.remove("busy");
};
$("code").onsubmit = async (event) => {
  event.preventDefault();
  const form = event.target, button = form.querySelector(".primary");
  if (button.disabled) return;
  button.disabled = true;
  button.classList.add("busy");
  showError();
  try {
    await MFA.confirm(form.code.value);
    render();
  } catch (e) {
    if (e.restart) render();
    showError(e.message);
  }
  form.reset();
  if (!form.hidden) form.code.focus();
  button.disabled = false;
  button.classList.remove("busy");
};
$("code-back").onclick = () => { MFA.forget(); $("code").reset(); showError(); render(); };
$("logout").onclick = async () => {
  showError();
  const b = $("logout");
  b.disabled = true;
  // Este aparelho para de receber avisos antes de sair (precisa da sessão para apagar a assinatura).
  if (typeof PUSH !== "undefined") await PUSH.beforeSignOut();
  b.disabled = false;
  signOut();
};
$("error-close").onclick = () => showError();
// Troca de idioma, sem recarregar: o que estava sendo escrito fica (os rascunhos não mudam).
for (const button of document.querySelectorAll("[data-lang]")) button.onclick = () => {
  if (button.dataset.lang === LANG) return;
  localStorage.setItem(LANG_KEY, button.dataset.lang);
  stopDictating();
  useLang(button.dataset.lang);
  showError();
  showSchema();
  lastPaint = "";
  if (latest.length) paint(latest);
  else $("machines").replaceChildren();
  render();
};
// Relógios e prazos andam sozinhos, sem redesenhar a tela.
setInterval(() => {
  for (const c of document.querySelectorAll(".elapsed")) c.textContent = clockText(c);
  for (const c of document.querySelectorAll(".countdown")) if (Date.parse(c.dataset.expires) > Date.now()) c.textContent = msg("appr.left", { time: left({ expires_at: c.dataset.expires }) });
}, 1000);
const resetTitle = () => { if (!document.hidden) document.title = "SheepDesk"; };
document.addEventListener("click", resetTitle);
document.addEventListener("visibilitychange", () => setTimeout(resetTitle, 4000));
document.addEventListener("visibilitychange", tick);
render();
