// Telas do SheepDesk no celular. Usa as peças de ui.js (carregado antes).
"use strict";

// O projeto Supabase de quem publicou esta página: config.js é escrito quando o container sobe
// (web/40-sheepdesk-config.sh). A chave é a pública: quem protege os dados são o login e o RLS.
const CONFIG = window.SHEEPDESK_CONFIG || { problem: "missing" };
const URL_BASE = CONFIG.url || "", KEY = CONFIG.key || "";
const READY = !!(URL_BASE && KEY);
const STORE = "sheepdesk-session";
// A versão do banco que esta página espera (um teste do app confere com as migrações).
const SCHEMA = 13;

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

const PROBLEMS = {
  missing: "Defina as duas variáveis abaixo no serviço que publica esta página.",
  "missing-url": "Falta a variável SUPABASE_URL.",
  "missing-key": "Falta a variável SUPABASE_PUBLISHABLE_KEY.",
  "bad-url": "SUPABASE_URL não é válida. Use só o endereço do projeto, com https:// e sem nada depois do domínio.",
  "bad-key": "SUPABASE_PUBLISHABLE_KEY não é uma chave pública do Supabase.",
  "secret-key": "SUPABASE_PUBLISHABLE_KEY está com uma chave SECRETA. Ela não foi publicada aqui, mas troque-a no painel do Supabase por segurança e use a publishable.",
};

function showSetup() {
  const item = (name, text) => el("li", {}, [el("code", { textContent: name }), el("span", { className: "muted", textContent: text })]);
  $("setup").replaceChildren(
    el("h2", { textContent: "Falta configurar esta página" }),
    el("p", { className: CONFIG.problem === "secret-key" ? "error-text" : "", textContent: PROBLEMS[CONFIG.problem] || PROBLEMS.missing }),
    el("ul", {}, [
      item("SUPABASE_URL", "O endereço do seu projeto, como https://abcdefgh.supabase.co"),
      item("SUPABASE_PUBLISHABLE_KEY", "A chave que começa com sb_publishable_. Nunca a secreta."),
    ]),
    el("p", { className: "muted", textContent: "No EasyPanel, ficam em Environment do serviço; no Docker, use -e. Depois, publique ou reinicie e recarregue esta página." }),
    el("a", { className: "button-link", href: "https://github.com/Gusouza980/sheepdesk/blob/main/docs/acesso-remoto.md", target: "_blank", rel: "noopener noreferrer" }, [el("span", { textContent: "Ver o passo a passo" }), icon("external")]),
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
  const box = $("schema");
  box.hidden = schema.ok;
  if (!schema.ok) box.textContent = version > SCHEMA
    ? "O banco do seu projeto é mais novo que esta página. Publique a versão nova da página."
    : "O banco do seu projeto Supabase precisa ser instalado ou atualizado. No SheepDesk do computador, abra Acesso remoto, copie o SQL e rode no editor SQL do Supabase.";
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
    const error = new Error(data.msg === "Invalid login credentials" ? "E-mail ou senha incorretos." : data.msg || data.error_description || "O servidor recusou o login");
    error.status = res.status;
    throw error;
  }
  // Conta com autenticador: sem o código, esta sessão não serve e não é guardada.
  if (MFA.needsCode(data)) {
    if (session) signOut();
    MFA.wait(data.access_token, data.user);
    const error = new Error("Digite o código do autenticador.");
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
    if (data.code === "23505") throw new Error("Já tem uma ação em andamento neste projeto. Espere ela terminar.");
    // A tabela não existe: o SQL de instalação ainda não foi executado neste projeto.
    const error = new Error(data.code === "PGRST205" ? "O banco deste projeto ainda não tem as tabelas do SheepDesk." : data.message || `Erro ${res.status}`);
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

function ago(when) {
  const m = Math.round((Date.now() - Date.parse(when)) / 60000);
  if (!Number.isFinite(m)) return "";
  if (m < 1) return "agora há pouco";
  if (m < 60) return `há ${m} min`;
  const h = Math.round(m / 60);
  if (h < 24) return `há ${h} h`;
  const d = Math.round(h / 24);
  return d === 1 ? "há 1 dia" : `há ${d} dias`;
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
  const label = el("span", { className: "mic-label", textContent: "Ouvindo… toque para parar" });
  const btn = el("button", { type: "button", className: "mic", title: "Ditar por voz (português)", attrs: { "aria-label": "Ditar por voz", "aria-pressed": "false" } }, [icon("mic"), label]);
  btn.dataset.mic = "1";
  const set = (on) => {
    btn.classList.toggle("on", on);
    btn.setAttribute("aria-pressed", String(on));
    btn.setAttribute("aria-label", on ? "Parar ditado" : "Ditar por voz");
  };
  btn.onclick = () => {
    if (dictating?.btn === btn) return stopDictating();
    stopDictating();
    const rec = new Speech();
    rec.lang = "pt-BR";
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
      const why = { "not-allowed": "Permita o microfone para este site no navegador.", "service-not-allowed": "Permita o microfone para este site no navegador.", network: "O ditado precisa de internet.", "audio-capture": "Não encontrei o microfone." }[event.error];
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

function summaryBlock(text, title = "Resumo da IA") {
  if (!text) return null;
  const long = text.length > 360 || text.split("\n").length > 7;
  return el("div", { className: "summary-box" }, [
    el("div", { className: "label", textContent: "Resumo" }),
    el("div", { className: "summary" + (long ? " clamp" : ""), textContent: text }),
    long ? el("button", { type: "button", className: "link-btn", textContent: "Ler resumo completo", onclick: (e) => textSheet(() => ({ title, text }), null, e) }) : null,
  ]);
}

// ---------------- Arquivos alterados e diff (folha) ----------------

const CODES = { M: ["M", "Modificado", "mod"], A: ["A", "Novo", "add"], D: ["D", "Apagado", "del"], R: ["R", "Renomeado", "mod"], C: ["C", "Copiado", "add"], "?": ["?", "Novo, fora do Git", "add"], U: ["U", "Em conflito", "del"] };
const codeOf = (code) => CODES[(code || "M").trim()[0]] || [String(code || "?").slice(0, 1), String(code || ""), "mod"];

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
  if (!files?.length) return el("p", { className: "muted", textContent: running ? "Nenhum arquivo alterado até agora." : "A IA não alterou nenhum arquivo." });
  const t = totals(files);
  const count = `${fmt(files.length)}${files.length >= 200 ? "+" : ""} ${files.length === 1 ? "arquivo alterado" : "arquivos alterados"}`;
  const risky = files.filter((f) => f.risky).length;
  const btn = el("button", { type: "button", className: "files-btn", attrs: { "aria-haspopup": "dialog" }, onclick: () => openFiles(source, key) }, [
    icon("file"),
    el("span", { className: "grow" }, [
      el("span", { className: "files-count", textContent: count + (running ? " até agora" : "") }),
      t ? statNode(t.add, t.del) : null,
      risky ? el("span", { className: "files-risk", textContent: risky === 1 ? "1 roda código ou configura o projeto" : `${risky} rodam código ou configuram o projeto` }) : null,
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
        title: "Arquivos alterados",
        subtitle: [plural(files.length, "arquivo", "arquivos"), t && `+${fmt(t.add)} −${fmt(t.del)}`, src.running && "a IA ainda está trabalhando"].filter(Boolean).join(" · "),
        tall: true,
        body: el("ul", { className: "file-list", attrs: { role: "list" } }, files.map((f) => {
          const [letter, name, cls] = codeOf(f.code);
          const cut = f.path.lastIndexOf("/");
          return el("li", {}, [el("button", { type: "button", className: "file-row" + (f.risky ? " risky" : ""), onclick: () => ctx.go(f.path) }, [
            el("span", { className: `code ${cls}`, textContent: letter, title: name, attrs: { "aria-label": name } }),
            el("span", { className: "file-name" }, [
              el("span", { className: "base", textContent: f.path.slice(cut + 1) }),
              el("span", { className: "dir", textContent: cut > 0 ? f.path.slice(0, cut) : "pasta raiz" }),
              f.risky ? el("span", { className: "file-risk", textContent: "Roda código ou configura o projeto: leia com atenção" }) : null,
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
    if (src.running) body = el("p", { className: "muted pad", textContent: "O diff fica pronto quando a IA terminar esta vez." });
    else if (diffErrors.has(src.diffKey)) body = el("div", { className: "pad stack" }, [
      el("p", { className: "error-text", textContent: `Não consegui baixar o diff: ${diffErrors.get(src.diffKey)}` }),
      el("button", { type: "button", className: "secondary", textContent: "Tentar de novo", onclick: () => { diffErrors.delete(src.diffKey); refreshSheet(); } }),
    ]);
    else if (diffs.get(src.diffKey) == null) body = el("p", { className: "muted pad loading", textContent: "Carregando o diff…" });
    else {
      const part = fileDiff(diffs.get(src.diffKey), f.path);
      body = el("div", {}, [
        el("div", { className: "diff-tools" }, [wrapToggle(refreshSheet)]),
        part ? diffView(part.lines) : el("p", { className: "muted pad", textContent: "Sem diff para este arquivo (binário, grande demais ou ignorado pelo Git)." }),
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
      el("div", { className: "ev-code", textContent: e.code == null ? "Saída" : failed ? `Falhou (código ${e.code})` : "Ok (código 0)" }),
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
      subtitle: all.length > shown.length ? `Últimos ${fmt(shown.length)} de ${fmt(all.length)} itens` : plural(all.length, "item", "itens"),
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
  pending: () => "Esperando o computador pegar o pedido…",
  running: (c) => ({ git_pull: "Atualizando o código…", git_pull_up: "Atualizando e subindo…", up: "Subindo…", down: "Parando…", restart_service: `Reiniciando ${c.service}…`, logs: `Lendo os logs de ${c.service}…` })[c.action],
  done: (c) => ({ git_pull: "Código atualizado", git_pull_up: "Atualizado e no ar", up: "No ar", down: "Projeto parado", restart_service: `${c.service} reiniciado`, logs: `Logs de ${c.service}` })[c.action],
  failed: () => "Não deu certo",
  cancelled: () => "Cancelado",
  expired: () => "O computador não respondeu em 2 minutos",
};
const JOB_CHIP = { pending: ["Na fila", "pending"], running: ["Executando", "running"], done: ["Pronto", "done"], failed: ["Falhou", "failed"], cancelled: ["Cancelado", "stopped"], expired: ["Sem resposta", "expired"] };

function send(project, action, service, button, ok) {
  act(() => rest("commands", "POST", { machine_id: project.machine_id, project_id: project.id, action, service: service ?? null }), { button, ok });
}

function cancel(command, button) {
  act(async () => {
    // Na fila, cancela direto; se o computador já pegou, pede para ele parar.
    const path = `commands?id=eq.${command.id}&status=eq.`;
    const done = await rest(path + "pending", "PATCH", { status: "cancelled" });
    if (!done.length) await rest(path + "running", "PATCH", { cancel_requested: true });
  }, { button, ok: "Cancelamento pedido" });
}

function jobView(command, on) {
  let status = command.status;
  if (status === "pending" && Date.parse(command.expires_at) < Date.now()) status = "expired";
  const busy = status === "pending" || status === "running";
  const text = status === "running" && !on ? "O computador ficou offline no meio do pedido. Quando ele voltar, o resultado aparece aqui." : LABELS[status](command);
  const detail = status === "running" ? command.progress : command.result;
  const lines = detail ? detail.split("\n") : [];
  const key = `job:${command.id}`;
  const box = el("div", { className: `job ${status}`, attrs: { "aria-live": "polite" } }, [
    el("div", { className: "row" }, [chip(...JOB_CHIP[status]), el("span", { className: "grow job-text", textContent: text })]),
  ]);
  if (detail) box.append(el("pre", { className: "job-out", textContent: lines.slice(-5).join("\n") }));
  const actions = el("div", { className: "row actions" });
  if (detail && (lines.length > 5 || detail.length > 400)) {
    const title = command.action === "logs" ? `Logs de ${command.service}` : text;
    const b = el("button", { type: "button", className: "secondary", attrs: { "aria-haspopup": "dialog" }, onclick: () => textSheet(() => {
      const c = latestCommand(command.id) || command;
      const d = (c.status === "running" ? c.progress : c.result) || detail;
      return { title, subtitle: plural(d.split("\n").length, "linha", "linhas"), text: d, mono: true, bottom: true };
    }, key) }, [icon("list"), el("span", { textContent: command.action === "logs" ? "Ver logs completos" : "Ver saída completa" })]);
    b.dataset.key = key;
    actions.append(b);
  }
  if (busy) {
    const stopping = command.cancel_requested;
    actions.append(el("button", { type: "button", className: "secondary", textContent: stopping ? "Cancelando…" : "Cancelar", disabled: stopping, onclick: (e) => cancel(command, e.currentTarget) }));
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
  if (git.behind) parts.push(git.behind === 1 ? "1 commit novo" : `${git.behind} commits novos`);
  if (git.ahead) parts.push(git.ahead === 1 ? "1 commit não enviado" : `${git.ahead} commits não enviados`);
  if (git.dirty) parts.push("alterações não commitadas");
  if (!parts.length) parts.push("em dia");
  return parts.join(" · ");
}

function serviceSheet(project, s, locked, on) {
  const key = `svc:${project.id}/${s.name}`;
  openSheet(() => {
    const live = (s.state || "").toLowerCase() === "running";
    return {
      title: s.name,
      subtitle: `${project.name} · ${live ? "no ar" : s.state || "parado"}`,
      body: el("div", { className: "stack pad" }, [
        locked ? el("p", { className: "muted", textContent: on ? "Espere a ação atual do projeto terminar." : "O computador está offline." }) : null,
        el("button", { type: "button", className: "secondary big", disabled: locked, onclick: () => { closeSheet(); send(project, "restart_service", s.name, null, `Reiniciando ${s.name}`); } }, [el("span", { textContent: `Reiniciar ${s.name}` })]),
        project.logs_enabled
          ? el("button", { type: "button", className: "secondary big", disabled: locked, onclick: () => { closeSheet(); send(project, "logs", s.name, null, `Pedindo os logs de ${s.name}`); } }, [el("span", { textContent: "Ver logs" })])
          : el("p", { className: "muted", textContent: "Para ver os logs, marque “Permitir ver logs” no SheepDesk do computador." }),
      ]),
    };
  }, { opener: key });
}

// ---------------- IA ----------------

const OPEN_TASK = ["pending", "running", "review", "finishing"];
const OPEN_SESSION = ["pending", "running", "idle"];

const AI_LABELS = {
  pending: "Esperando o computador pegar a tarefa…",
  running: "A IA está trabalhando…",
  finishing: "O computador está cuidando do seu pedido…",
  cancelled: "Tarefa cancelada",
  expired: "O computador não respondeu em 5 minutos",
  discarded: "Tarefa descartada",
  failed: "Não deu certo",
  done: "Pull request aberto",
};
const TASK_CHIP = { pending: ["Na fila", "pending"], running: ["Executando", "running"], finishing: ["Finalizando", "running"], review: ["Para revisar", "review"], done: ["PR aberto", "done"], failed: ["Falhou", "failed"], cancelled: ["Cancelada", "stopped"], expired: ["Sem resposta", "expired"], discarded: ["Descartada", "stopped"] };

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
  if (m.approvals.length) return chip("Aprovação pendente", "running");
  if (m.showSession) {
    const [label, cls] = m.s.mode === "direct" ? directState(m.s) : sessionState(m.s);
    const node = el("span", { className: "meta-row" }, [chip(label, cls)]);
    if (m.s.status === "running" && m.s.turn_started_at) node.append(clock(m.s.turn_started_at));
    return node;
  }
  if (m.showTask) {
    const [label, cls] = m.state === "done" && m.task.mode === "folder" ? ["Mantida", "done"] : m.state === "done" && m.task.pr_fix ? ["Enviada ao PR", "done"] : TASK_CHIP[m.state] || [m.state, "pending"];
    return chip(label, cls);
  }
  return m.modes ? el("span", { className: "badge", textContent: "Acesso total" }) : null;
}

function patchTask(task, from, body, opts) {
  act(() => rest(`ai_tasks?id=eq.${task.id}&status=eq.${from}`, "PATCH", body), opts);
}

function cancelTask(task, button) {
  act(async () => {
    const path = `ai_tasks?id=eq.${task.id}&status=eq.`;
    const done = await rest(path + "pending", "PATCH", { status: "cancelled" });
    if (!done.length) await rest(path + "running", "PATCH", { cancel_requested: true });
  }, { button, ok: "Cancelamento pedido" });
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
      box.append(disclosure({ key: `${project.id}:seguro`, title: "Modo seguro: cópia isolada", className: "sub", body: taskForm(project, on, m.modes) }));
    } else box.append(...taskForm(project, on, m.modes));
  }
  return box;
}

// Estados de uma correção de PR que já foram vistos (para recarregar o PR quando for enviada).
const fixSeen = new Map();

function taskView(task, state, on) {
  if (task.pr_fix) return fixSummary(task, state, on);
  const box = el("div", { className: "stack" });
  const where = task.mode === "folder" ? (task.commands ? "Na pasta do projeto, com comandos" : "Na pasta do projeto") : task.commands ? "Numa cópia, com comandos" : "Numa cópia isolada";
  box.append(el("div", { className: "muted", textContent: where }));
  const offline = !on && (state === "running" || state === "finishing");
  if (offline) box.append(el("div", { className: "warn", textContent: "O computador ficou offline no meio da tarefa. Quando ele voltar, o resultado aparece aqui." }));
  else if (state === "review" && task.request) box.append(el("div", { className: "now", textContent: "O computador está cuidando do seu pedido…" }));
  else if (["pending", "finishing", "expired", "cancelled", "discarded"].includes(state)) box.append(el("div", { className: "muted", textContent: AI_LABELS[state] }));
  if (task.progress && state === "running") box.append(el("div", { className: "now", textContent: `Agora: ${task.progress}` }));
  if ((state === "failed" || state === "discarded" || state === "done") && task.error) box.append(el("div", { className: "err-box", textContent: task.error }));
  if (state === "done" && task.mode !== "folder" && task.summary) box.append(summaryBlock(task.summary));
  if (state === "done" && /^https:\/\//.test(task.pr_url || "")) {
    box.append(el("a", { className: "button-link primary", href: task.pr_url, target: "_blank", rel: "noopener noreferrer" }, [el("span", { textContent: "Abrir o pull request" }), icon("external")]));
    box.append(el("div", { className: "muted url", textContent: task.pr_url }));
  }
  if (state === "pending" || state === "running")
    box.append(el("button", { type: "button", className: "danger", textContent: task.cancel_requested ? "Cancelando…" : "Cancelar tarefa", disabled: task.cancel_requested, onclick: (e) => cancelTask(task, e.currentTarget) }));
  if (state === "review" && !task.request) box.append(reviewView(task, !on));
  return box;
}

// Correção de PR no cartão do projeto: o acompanhamento completo fica na tela do PR.
function fixSummary(task, state, on) {
  const n = task.pr_fix.number;
  const project = findProjectOfTask(task.id);
  const box = el("div", { className: "stack" }, [el("div", { className: "muted", textContent: `Correção do PR #${n} · cópia isolada, na branch do PR` })]);
  if (state === "running" && task.progress) box.append(el("div", { className: "now", textContent: `Agora: ${task.progress}` }));
  else if (state === "review" && !task.request) box.append(el("div", { className: "muted", textContent: "Pronta para você revisar e decidir se envia ao PR." }));
  else if (state === "done") box.append(el("div", { className: "muted", textContent: `Enviada ao PR #${n}.` }));
  else if (AI_LABELS[state] && state !== "running") box.append(el("div", { className: "muted", textContent: AI_LABELS[state] }));
  if ((state === "failed" || state === "discarded") && task.error) box.append(el("div", { className: "err-box", textContent: task.error }));
  if (!on && (state === "running" || state === "finishing")) box.append(el("div", { className: "warn", textContent: "O computador ficou offline no meio da correção." }));
  if (project) box.append(el("button", { type: "button", className: state === "review" ? "primary" : "secondary", onclick: () => PR.openLink(`#/p/${project}/pr/${n}/resumo`) }, [el("span", { textContent: state === "review" ? "Revisar no PR" : `Abrir o PR #${n}` }), icon("chevron")]));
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
  box.append(summaryBlock(task.summary) || el("p", { className: "muted", textContent: "A IA terminou sem resumo." }));
  box.append(filesButton(() => {
    const t = findTask(task.id) || task;
    return { files: t.files || [], running: false, diffKey: `${t.id}/${t.updated_at}`, diffPath: `ai_tasks?id=eq.${t.id}&select=diff` };
  }, `files:${task.id}`));
  // A decisão fica presa no rodapé da tela enquanto o resultado está à vista.
  const decide = el("div", { className: "decide" });
  if (task.mode === "folder") {
    decide.append(
      el("button", { type: "button", className: "danger", textContent: "Desfazer", disabled: locked || !files.length, onclick: async (e) => {
        const b = e.currentTarget;
        if (await confirmSheet({ title: "Desfazer as alterações?", text: "Desfaz na pasta do projeto o que a IA mudou. Arquivos que você mexeu depois ficam como estão.", ok: "Desfazer" }))
          patchTask(task, "review", { request: "discard" }, { button: b, ok: "Pedido para desfazer enviado" });
      } }),
      el("button", { type: "button", className: "primary", textContent: "Manter alterações", disabled: locked, onclick: async (e) => {
        const b = e.currentTarget;
        if (await confirmSheet({ title: "Manter as alterações?", text: "O que a IA mudou fica na pasta do projeto.", ok: "Manter", danger: false }))
          patchTask(task, "review", { request: "keep" }, { button: b, ok: "Alterações mantidas" });
      } }),
    );
  } else {
    decide.append(
      el("button", { type: "button", className: "danger", textContent: "Descartar", disabled: locked, onclick: async (e) => {
        const b = e.currentTarget;
        if (await confirmSheet({ title: "Descartar o trabalho da IA?", text: "A cópia e a branch da IA são apagadas. Nada é enviado ao GitHub.", ok: "Descartar" }))
          patchTask(task, "review", { request: "discard" }, { button: b, ok: "Trabalho descartado" });
      } }),
      el("button", { type: "button", className: "primary", textContent: "Abrir PR", disabled: locked || !files.length, onclick: async (e) => {
        const b = e.currentTarget;
        if (await confirmSheet({ title: "Abrir o pull request?", text: "Envia a branch ao GitHub e abre um pull request como rascunho.", ok: "Abrir PR", danger: false }))
          patchTask(task, "review", { request: "open_pr" }, { button: b, ok: "Abrindo o pull request" });
      } }),
    );
  }
  box.append(decide);
  const area = textarea(`f${task.id}`, "Pedir um ajuste (a IA continua de onde parou)", 2);
  box.append(composer(area, sendButton("Pedir ajuste", locked, (e) => {
    const text = area.value.trim();
    if (!text) return need(area, "Escreva o que ajustar.");
    drafts.delete(`f${task.id}`);
    patchTask(task, "review", { request: "followup", followup: text }, { button: e.currentTarget, ok: "Ajuste pedido" });
  }, "secondary")));
  return box;
}

// O pedido de sempre (cópia ou pasta, com ou sem comandos) e a conversa com aprovação.
function taskForm(project, on, modes) {
  const area = textarea(project.id, "O que a IA deve fazer neste projeto?", 4);
  const info = project.ai_info || {};
  const names = info.branches || [];
  const wanted = drafts.get(`b${project.id}`);
  const chosen = names.includes(wanted) ? wanted : info.current || info.default;
  const pick = el("select", { disabled: !names.length }, names.map((n) => el("option", { value: n, textContent: n === info.current ? `${n} (a atual no computador)` : n, selected: n === chosen })));
  pick.onchange = () => drafts.set(`b${project.id}`, pick.value);
  // Onde a IA trabalha: só aparecem as opções que o computador oferece agora.
  const folder = !!modes?.folder && drafts.get(`m${project.id}`) === "folder";
  const where = el("select", {}, [
    el("option", { value: "copy", textContent: "Numa cópia (o resultado vira PR)", selected: !folder }),
    ...(modes?.folder ? [el("option", { value: "folder", textContent: "Na pasta do projeto (sem PR)", selected: folder })] : []),
  ]);
  where.onchange = () => { drafts.set(`m${project.id}`, where.value); lastPaint = ""; paint(latest); };
  const commands = el("input", { type: "checkbox", checked: drafts.get(`c${project.id}`) === "1" });
  commands.onchange = () => drafts.set(`c${project.id}`, commands.checked ? "1" : "");
  const options = [];
  if (modes?.folder) options.push(el("label", { className: "field" }, [el("span", { textContent: "Onde a IA trabalha" }), where]));
  if (!folder) options.push(el("label", { className: "field" }, [el("span", { textContent: "Partir da branch" }), pick]));
  if (modes?.commands) options.push(el("label", { className: "check" }, [commands, el("span", { textContent: "Pode rodar comandos (testes, lint, build). Os outros pedem a sua aprovação aqui." })]));
  const optMeta = [folder ? "Na pasta" : "Numa cópia", !folder && chosen, modes?.commands && commands.checked ? "com comandos" : null].filter(Boolean).join(" · ");
  const nodes = [
    el("div", { className: "form-title", textContent: "Pedir uma tarefa" }),
    area,
    disclosure({ key: `${project.id}:opcoes-tarefa`, title: "Opções", meta: el("span", { className: "muted", textContent: optMeta }), className: "sub", body: options }),
    el("div", { className: "composer-actions" }, [micButton(area), sendButton("Pedir para a IA", !on, (e) => {
      const text = area.value.trim();
      if (!text) return need(area, "Escreva a tarefa.");
      drafts.delete(project.id);
      const body = { machine_id: project.machine_id, project_id: project.id, prompt: text, base_branch: !folder && names.length ? pick.value : null };
      if (folder) body.mode = "folder";
      if (modes?.commands && commands.checked) body.commands = true;
      act(() => rest("ai_tasks", "POST", body), { button: e.currentTarget, ok: "Tarefa enviada ao computador" });
    })]),
  ];
  if (modes?.session) {
    const talk = textarea(`t${project.id}`, "Primeira mensagem da conversa", 2);
    nodes.push(disclosure({ key: `${project.id}:conversa`, title: "Ou começar uma conversa", className: "sub", body: [
      el("p", { className: modes.jailed ? "muted" : "warn", textContent: modes.jailed ? "Conversa na pasta do projeto, na jaula. Cada ação fora da lista liberada pede aprovação aqui." : "Conversa SEM jaula: a IA enxerga o computador todo. Cada ação fora da lista liberada pede aprovação aqui." }),
      composer(talk, sendButton("Começar conversa", !on, (e) => {
        const text = talk.value.trim();
        if (!text) return need(talk, "Escreva a primeira mensagem.");
        drafts.delete(`t${project.id}`);
        act(async () => {
          const rows = await rest("ai_sessions", "POST", { machine_id: project.machine_id, project_id: project.id, prompt: text });
          if (rows[0]) talks.set(rows[0].id, { last: 0, list: [] });
        }, { button: e.currentTarget, ok: "Conversa iniciada" });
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
  const area = textarea(key, "O que a IA deve fazer no computador?", 4);
  const ask = el("input", { type: "checkbox", checked: drafts.get(`a${project.id}`) === "1" });
  const meta = el("span", { className: "muted", textContent: ask.checked ? "pede aprovação" : "sem pedir aprovação" });
  ask.onchange = () => { drafts.set(`a${project.id}`, ask.checked ? "1" : ""); meta.textContent = ask.checked ? "pede aprovação" : "sem pedir aprovação"; };
  const where = info.current ? `na branch ${info.current}` : "na branch atual";
  return el("div", { className: "stack" }, [
    el("div", {}, [
      el("div", { className: "form-title", textContent: "Pedir à IA no computador" }),
      el("p", { className: "muted", textContent: `Na pasta real do projeto, ${where}, com terminal e sem jaula, como se você tivesse digitado lá. Ela não troca de branch sem você pedir.` }),
    ]),
    area,
    disclosure({ key: `${project.id}:opcoes`, title: "Opções", meta, className: "sub", body: [
      el("label", { className: "check" }, [ask, el("span", { textContent: "Pedir minha aprovação antes de comandos" })]),
    ] }),
    el("div", { className: "composer-actions" }, [micButton(area), sendButton("Pedir à IA", !on, (e) => {
      const text = area.value.trim();
      if (!text) return need(area, "Escreva o pedido.");
      askNotify();
      act(async () => {
        const rows = await rest("ai_sessions", "POST", { machine_id: project.machine_id, project_id: project.id, prompt: text, mode: "direct", ask: ask.checked });
        drafts.delete(key);
        if (rows[0]) talks.set(rows[0].id, { last: 0, list: [] });
      }, { button: e.currentTarget, ok: "Pedido enviado ao computador" });
    })]),
  ]);
}

function directState(s) {
  let status = s.status;
  if (status === "pending" && Date.parse(s.expires_at) < Date.now()) status = "expired";
  if (status === "pending") return ["Na fila", "pending"];
  if (status === "running") return ["Executando", "running"];
  if (status === "expired") return ["Sem resposta", "expired"];
  if (status === "failed" || s.last_result === "failed") return ["Falhou", "failed"];
  if (status === "cancelled" || s.last_result === "stopped") return ["Parada", "stopped"];
  if (status === "idle") return ["Concluída", "done"];
  return [s.last_result === "done" ? "Concluída · encerrada" : "Encerrada", "done"];
}

function endSession(s, button, text) {
  confirmSheet({ title: "Encerrar a conversa?", text, ok: "Encerrar" }).then((yes) => {
    if (!yes) return;
    act(async () => {
      const done = await rest(`ai_sessions?id=eq.${s.id}&status=eq.pending`, "PATCH", { status: "cancelled" });
      if (!done.length) await rest(`ai_sessions?id=eq.${s.id}&status=in.(running,idle)`, "PATCH", { end_requested: true });
    }, { button, ok: "Encerrando a conversa" });
  });
}

function interruptButton(s, label, busyLabel) {
  if (s.status !== "running") return null;
  return el("button", { type: "button", className: "danger small", disabled: s.interrupt_requested, onclick: (e) =>
    act(() => rest(`ai_sessions?id=eq.${s.id}&status=eq.running`, "PATCH", { interrupt_requested: true }), { button: e.currentTarget, ok: "Pedido de parada enviado" }),
  }, [icon("stop"), el("span", { textContent: s.interrupt_requested ? busyLabel : label })]);
}

function directView(project, s, talking, on) {
  const box = el("div", { className: "stack" });
  const mode = s.branch ? `Pasta real · branch ${s.branch} · ${s.ask ? "pede aprovação antes de comandos" : "sem pedir aprovação"}` : "Na pasta real do projeto, na branch atual";
  const line = el("div", { className: "muted grow" }, [mode]);
  // Trabalhando, o relógio fica no cabeçalho da seção; no fim, aqui mostra quanto durou.
  if (s.turn_started_at && s.status !== "pending" && s.status !== "running") line.append(" · levou ", clock(s.turn_started_at, s.turn_ended_at || s.updated_at));
  box.append(el("div", { className: "row top" }, [line, interruptButton(s, "Parar", "Parando…")]));
  if (s.status === "pending") box.append(el("div", { className: "muted", textContent: Date.parse(s.expires_at) < Date.now() ? "O computador não respondeu em 5 minutos." : "Esperando o computador pegar o pedido…" }));
  if (!on && talking) box.append(el("div", { className: "warn", textContent: "O computador ficou offline. Quando ele voltar, o pedido continua aqui." }));
  box.append(el("div", { className: "prompt-quote" }, [el("span", { className: "label", textContent: "Pedido" }), el("span", { className: "clamp2", textContent: s.prompt })]));
  if (s.status === "running" && s.progress) box.append(el("div", { className: "now", textContent: `Agora: ${s.progress}` }));
  const running = s.status === "running" || s.status === "pending";
  if (s.status !== "pending") box.append(filesButton(() => {
    const n = findSession(s.id) || s;
    const run = n.status === "running" || n.status === "pending";
    return { files: n.files || [], running: run, diffKey: `${n.id}/${n.turn}/${n.status}`, diffPath: `ai_sessions?id=eq.${n.id}&select=diff` };
  }, `files:${s.id}`));
  if (!running && s.summary) box.append(summaryBlock(s.summary));
  if (s.error && !talking) box.append(el("div", { className: "err-box", textContent: s.error }));
  box.append(timeline(s, "Linha do tempo"));
  if (talking) {
    const area = textarea(`s${s.id}`, s.status === "running" ? "Nova mensagem (vai quando a IA terminar esta vez)" : "Nova mensagem na mesma conversa", 2);
    box.append(composer(area, sendButton("Enviar", !on, (e) => {
      const text = area.value.trim();
      if (!text) return need(area, "Escreva a mensagem.");
      act(async () => {
        await rest("ai_events", "POST", { session_id: s.id, machine_id: project.machine_id, kind: "user", text });
        drafts.delete(`s${s.id}`);
      }, { button: e.currentTarget, ok: "Mensagem enviada" });
    })));
    box.append(el("button", { type: "button", className: "link-btn danger-text", textContent: s.end_requested ? "Encerrando…" : "Encerrar conversa", disabled: s.end_requested, onclick: (e) =>
      endSession(s, e.currentTarget, "A IA para e esta conversa não pode ser retomada. O que ela alterou fica na pasta.") }));
  } else {
    box.append(el("button", { type: "button", className: "secondary", textContent: "Fechar", onclick: () => {
      closed.add(s.id);
      localStorage.setItem(CLOSED, JSON.stringify([...closed].slice(-50)));
      talks.delete(s.id); lastPaint = ""; paint(latest);
      toast("Resultado fechado");
    } }));
  }
  return box;
}

function sessionState(s) {
  let status = s.status;
  if (status === "pending" && Date.parse(s.expires_at) < Date.now()) status = "expired";
  return { pending: ["Na fila", "pending"], running: ["Executando", "running"], idle: ["Sua vez", "review"], ended: ["Encerrada", "stopped"], failed: ["Falhou", "failed"], cancelled: ["Cancelada", "stopped"], expired: ["Sem resposta", "expired"] }[status] || [status, "pending"];
}

function sessionView(project, s, talking, on) {
  const box = el("div", { className: "stack" });
  box.append(el("div", { className: "row" }, [el("span", { className: "muted grow", textContent: s.jailed === false ? "Conversa sem jaula" : "Conversa na jaula, com aprovação" }), interruptButton(s, "Interromper", "Interrompendo…") || ""]));
  if (!on && talking) box.append(el("div", { className: "warn", textContent: "O computador ficou offline. Quando ele voltar, a conversa continua aqui." }));
  else if (s.status === "pending") box.append(el("div", { className: "muted", textContent: "Esperando o computador abrir a conversa…" }));
  if (s.jailed === false) box.append(el("div", { className: "warn", textContent: "Sem jaula: a IA enxerga o computador todo." }));
  if (s.status === "running" && s.progress) box.append(el("div", { className: "now", textContent: `Agora: ${s.progress}` }));
  box.append(timeline(s, "Conversa"));
  if (s.error && !talking) box.append(el("div", { className: "err-box", textContent: s.error }));
  if (talking) {
    const area = textarea(`s${s.id}`, s.status === "running" ? "Mensagem (vai quando a IA terminar esta vez)" : "Mensagem para a IA", 2);
    box.append(composer(area, sendButton("Enviar", !on, (e) => {
      const text = area.value.trim();
      if (!text) return need(area, "Escreva a mensagem.");
      drafts.delete(`s${s.id}`);
      act(() => rest("ai_events", "POST", { session_id: s.id, machine_id: project.machine_id, kind: "user", text }), { button: e.currentTarget, ok: "Mensagem enviada" });
    })));
    box.append(el("button", { type: "button", className: "link-btn danger-text", textContent: s.end_requested ? "Encerrando…" : "Encerrar conversa", disabled: s.end_requested, onclick: (e) =>
      endSession(s, e.currentTarget, "A IA para e a conversa não pode ser retomada.") }));
  } else {
    box.append(el("button", { type: "button", className: "secondary", textContent: "Fechar conversa", onclick: () => { talks.delete(s.id); lastPaint = ""; paint(latest); } }));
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
    const verb = a.tool === "Bash" ? "A IA quer rodar" : edit ? "A IA quer editar" : a.tool === "Read" ? "A IA quer ler" : `A IA quer usar ${a.tool}`;
    const remember = a.tool === "Bash" ? "Aprovar e lembrar este comando" : edit ? "Aprovar e liberar edições no projeto" : "Aprovar e lembrar";
    const answer = (status, keep, button, ok) => act(async () => {
      const rows = await rest(`ai_approvals?id=eq.${a.id}&status=eq.pending`, "PATCH", { status, remember: keep });
      if (!rows.length) throw new Error("Este pedido já foi respondido ou expirou.");
    }, { button, ok });
    const count = el("span", { className: "countdown", textContent: expired ? "expirou" : `responda em ${left(a)}` });
    count.dataset.expires = a.expires_at;
    return el("div", { className: "approval", attrs: { role: "group", "aria-label": verb } }, [
      el("div", { className: "row" }, [el("b", { className: "grow", textContent: verb }), count]),
      el("pre", { textContent: a.summary }),
      el("div", { className: "row actions" }, [
        el("button", { type: "button", className: "secondary", textContent: "Negar", disabled: expired, onclick: (e) => answer("denied", false, e.currentTarget, "Negado") }),
        el("button", { type: "button", className: "primary", textContent: "Aprovar", disabled: !on || expired, onclick: (e) => answer("approved", false, e.currentTarget, "Aprovado") }),
      ]),
      el("button", { type: "button", className: "link-btn", textContent: `${remember} (só nesta ${a.session_id ? "conversa" : "tarefa"})`, disabled: !on || expired, onclick: (e) => answer("approved", true, e.currentTarget, "Aprovado e lembrado") }),
    ]);
  });
}

// ---------------- Computador e projetos ----------------

function hasLive(machine) {
  return machine.remote_projects.some((p) => p.ai_modes || (p.ai_approvals || []).length ||
    OPEN_TASK.includes(p.ai_tasks?.[0]?.status) || OPEN_SESSION.includes(p.ai_sessions?.[0]?.status));
}

async function stopAll(machine, button) {
  const yes = await confirmSheet({ title: `Parar tudo em ${machine.name}?`, ok: "Parar tudo", opener: `stop:${machine.id}`,
    text: "A IA é interrompida, as conversas são encerradas e os pedidos de aprovação, negados. O Acesso total continua como está: só dá para desligá-lo no computador." });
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
    if (errors.length) throw new Error(`Nem tudo foi parado: ${errors[0]}`);
  }, { button, ok: "Pedido de parada enviado" });
}

function projectView(project, on, single) {
  const job = project.commands[0] && jobView(project.commands[0], on);
  const locked = !on || !!job?.busy;
  const services = project.services || [];
  const live = services.filter((s) => (s.state || "").toLowerCase() === "running").length;
  // Sem serviços e sem Git, o cartão explica por que não há botões.
  const sub = [services.length ? `${live} de ${services.length} no ar` : null, project.git && !project.git.error ? project.git.branch : null].filter(Boolean).join(" · ")
    || (services.length || project.ai_enabled || project.pr_enabled ? "" : "Sem serviços Docker neste projeto.");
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
    card.append(disclosure({ key: `${project.id}:ia`, def: single || active, title: "IA", meta: aiMeta(m), body: [aiView(project, on)] }));
  }

  // Sem serviços (projeto sem Docker, ou compose que não pôde ser lido), não há o que subir nem parar.
  const docker = services.length > 0;
  const svcBody = [
    el("div", { className: "row actions" }, [
      el("button", { type: "button", className: "primary", textContent: "Subir", disabled: locked, onclick: (e) => send(project, "up", null, e.currentTarget, "Pedido enviado: subir") }),
      el("button", { type: "button", className: "danger", textContent: "Parar", disabled: locked, onclick: async (e) => {
        const b = e.currentTarget;
        if (await confirmSheet({ title: `Parar o ${project.name}?`, text: "Os containers do projeto serão removidos; os volumes ficam.", ok: "Parar projeto" })) send(project, "down", null, b, "Pedido enviado: parar");
      } }),
    ]),
    services.length
      ? el("div", { className: "services" }, services.map((s) => {
        const b = el("button", { type: "button", className: "svc", attrs: { "aria-haspopup": "dialog" }, onclick: () => serviceSheet(project, s, locked, on) }, [
          el("i", { className: "dot" + ((s.state || "").toLowerCase() === "running" ? " on" : ""), attrs: { "aria-hidden": "true" } }),
          el("span", { textContent: s.name }),
          el("span", { className: "sr", textContent: (s.state || "").toLowerCase() === "running" ? " (no ar)" : " (parado)" }),
        ]);
        b.dataset.key = `svc:${project.id}/${s.name}`;
        return b;
      }))
      : el("p", { className: "muted", textContent: "Nenhum serviço encontrado." }),
    services.length ? el("p", { className: "hint", textContent: "Toque num serviço para reiniciar ou ver os logs." }) : null,
  ];
  if (docker) card.append(disclosure({ key: `${project.id}:svc`, def: !project.ai_enabled, title: "Serviços", meta: el("span", { className: "muted", textContent: `${live}/${services.length} no ar` }), body: svcBody }));

  if (project.git) {
    card.append(disclosure({ key: `${project.id}:git`, def: false, title: "Git", meta: el("span", { className: "muted ellipsis", textContent: project.git.error ? "erro" : `${project.git.branch} · ${gitSummary(project.git)}` }), body: [
      el("div", { className: project.git.error ? "err-box" : "muted", textContent: project.git.error ? project.git.error : `Branch ${project.git.branch}: ${gitSummary(project.git)}` }),
      el("div", { className: "row actions" }, [
        el("button", { type: "button", className: "secondary", textContent: "Atualizar", disabled: locked, onclick: (e) => send(project, "git_pull", null, e.currentTarget, "Pedido enviado: atualizar") }),
        docker ? el("button", { type: "button", className: "secondary", textContent: "Atualizar e subir", disabled: locked, onclick: (e) => send(project, "git_pull_up", null, e.currentTarget, "Pedido enviado: atualizar e subir") }) : null,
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
        el("div", { className: "muted", textContent: on ? "Online" : `Offline · visto ${ago(machine.last_seen)}` }),
      ]),
    ]);
    if (hasLive(machine)) {
      const b = el("button", { type: "button", className: "danger small", onclick: (e) => stopAll(machine, e.currentTarget) }, [icon("power"), el("span", { textContent: "Parar tudo" })]);
      b.dataset.key = `stop:${machine.id}`;
      head.append(b);
    }
    const section = el("section", { className: "machine", attrs: { "aria-label": machine.name } }, [head]);
    const single = machine.remote_projects.length === 1;
    section.append(...machine.remote_projects.map((project) => projectView(project, on, single)));
    if (!machine.remote_projects.length)
      section.append(empty("Nenhum projeto liberado", "No SheepDesk do computador, em Acesso remoto, marque os projetos que o celular pode ver."));
    return section;
  });
  if (!nodes.length) nodes.push(empty("Nenhum computador conectado", "No SheepDesk do computador, abra Acesso remoto e entre com esta mesma conta."));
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
    const [label] = directState(s);
    document.title = `${label === "Concluída" ? "✓" : "!"} ${label} · SheepDesk`;
    toast(`IA em ${p.name}: ${label}`);
    try { navigator.vibrate?.(200); } catch {}
    if ("Notification" in window && Notification.permission === "granted") {
      try { new Notification(`IA no computador: ${label}`, { body: p.name, tag: s.id }); } catch {}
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
      "machines?select=id,name,last_seen,remote_projects(id,machine_id,name,services,logs_enabled,git,ai_enabled,ai_info,ai_modes,pr_enabled,pr_info,tasks_enabled,ai_tasks(id,status,request,progress,summary,files,branch,pr_url,error,cancel_requested,expires_at,updated_at,mode,commands,turn,pr_fix,fix_info),ai_sessions(id,status,prompt,progress,error,jailed,interrupt_requested,end_requested,expires_at,mode,ask,branch,files,summary,last_result,turn,turn_started_at,turn_ended_at,updated_at),ai_approvals(id,tool,summary,status,expires_at,task_id,session_id),commands(id,action,service,status,progress,result,cancel_requested,expires_at))" +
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
    if (session) { $("error").dataset.poll = "1"; showError(navigator.onLine ? e.message : "Sem internet. Tentando de novo…"); }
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
  if (session && !$("machines").children.length) $("machines").replaceChildren(el("p", { className: "muted loading", textContent: "Carregando os computadores…" }));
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
// Relógios e prazos andam sozinhos, sem redesenhar a tela.
setInterval(() => {
  for (const c of document.querySelectorAll(".elapsed")) c.textContent = clockText(c);
  for (const c of document.querySelectorAll(".countdown")) if (Date.parse(c.dataset.expires) > Date.now()) c.textContent = `responda em ${left({ expires_at: c.dataset.expires })}`;
}, 1000);
const resetTitle = () => { if (!document.hidden) document.title = "SheepDesk"; };
document.addEventListener("click", resetTitle);
document.addEventListener("visibilitychange", () => setTimeout(resetTitle, 4000));
document.addEventListener("visibilitychange", tick);
render();
