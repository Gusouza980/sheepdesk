const URL_BASE = "https://vvdfoyalznemkhiqftjs.supabase.co";
// Chave pública (publishable): quem protege os dados são o login e as regras de RLS.
const KEY = "sb_publishable_vxOPHrxe3Rfl3cW2OjWczg_sfWYEVzm";
const STORE = "sheepdesk-session";

const $ = (id) => document.getElementById(id);
let session = JSON.parse(localStorage.getItem(STORE) || "null");
let timer, refreshing, sending = false, lastPaint = "", selected = null, latest = [];
const drafts = new Map(), diffs = new Map(), opened = new Set();
// Conversas: eventos já baixados por conversa ({ last, list }).
const talks = new Map();
// Pedidos à IA no computador que o usuário já fechou (não voltam ao reabrir).
const CLOSED = "sheepdesk-fechadas";
const closed = new Set(JSON.parse(localStorage.getItem(CLOSED) || "[]"));
// Último estado visto de cada pedido, para avisar quando termina.
const seenStatus = new Map();

function el(tag, props = {}, children = []) {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
}

function showError(message) {
  $("error").textContent = message || "";
  $("error").hidden = !message;
}

async function token(grant, body) {
  const res = await fetch(`${URL_BASE}/auth/v1/token?grant_type=${grant}`, {
    method: "POST",
    headers: { apikey: KEY, "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const data = await res.json();
  if (!res.ok) {
    const error = new Error(data.msg || data.error_description || "O servidor recusou o login");
    error.status = res.status;
    throw error;
  }
  session = { access: data.access_token, refresh: data.refresh_token, until: Date.now() + (data.expires_in - 120) * 1000 };
  localStorage.setItem(STORE, JSON.stringify(session));
}

function signOut() {
  session = null;
  localStorage.removeItem(STORE);
  clearTimeout(timer);
  lastPaint = "";
  $("machines").replaceChildren();
  render();
}

async function access() {
  if (session && Date.now() < session.until) return session.access;
  // O refresh token muda a cada uso: uma renovação por vez.
  refreshing ??= token("refresh_token", { refresh_token: session?.refresh })
    .catch((e) => {
      if (e.status === 400 || e.status === 401) signOut();
      throw e;
    })
    .finally(() => (refreshing = null));
  await refreshing;
  return session.access;
}

async function rest(path, method = "GET", body) {
  const res = await fetch(`${URL_BASE}/rest/v1/${path}`, {
    method,
    headers: { apikey: KEY, authorization: `Bearer ${await access()}`, "content-type": "application/json", prefer: "return=representation" },
    body: body && JSON.stringify(body),
  });
  if (!res.ok) {
    if (res.status === 401 && session) session.until = 0;
    const data = await res.json().catch(() => ({}));
    if (data.code === "23505") throw new Error("Já tem uma ação em andamento neste projeto. Espere ela terminar.");
    throw new Error(data.message || `Erro ${res.status}`);
  }
  return res.json();
}

const LABELS = {
  pending: () => "Esperando o computador pegar o pedido...",
  running: (c) => ({ git_pull: "Atualizando o código...", git_pull_up: "Atualizando e subindo...", up: "Subindo...", down: "Parando...", restart_service: `Reiniciando ${c.service}...`, logs: `Lendo os logs de ${c.service}...` })[c.action],
  done: (c) => ({ git_pull: "Código atualizado", git_pull_up: "Atualizado e no ar", up: "No ar", down: "Projeto parado", restart_service: `${c.service} reiniciado`, logs: `Logs de ${c.service}` })[c.action],
  failed: () => "Não deu certo",
  cancelled: () => "Cancelado",
  expired: () => "O computador não respondeu em 2 minutos",
};

async function act(work) {
  if (sending) return;
  sending = true;
  showError();
  try {
    await work();
  } catch (e) {
    showError(e.message);
  }
  sending = false;
  lastPaint = "";
  tick();
}

function send(project, action, service = null) {
  selected = null;
  act(() => rest("commands", "POST", { machine_id: project.machine_id, project_id: project.id, action, service }));
}

function cancel(command) {
  act(async () => {
    // Na fila, cancela direto; se o computador já pegou, pede para ele parar.
    const path = `commands?id=eq.${command.id}&status=eq.`;
    const done = await rest(path + "pending", "PATCH", { status: "cancelled" });
    if (!done.length) await rest(path + "running", "PATCH", { cancel_requested: true });
  });
}

function jobView(command, on) {
  let status = command.status;
  if (status === "pending" && Date.parse(command.expires_at) < Date.now()) status = "expired";
  const box = el("div", { className: `job ${status}` }, [el("div", { textContent: LABELS[status](command) })]);
  if (status === "running" && !on)
    box.firstChild.textContent = "O computador ficou offline no meio do pedido. Quando ele voltar, o resultado aparece aqui.";
  const detail = status === "running" ? command.progress : command.result;
  if (detail) box.append(el("pre", { textContent: detail }));
  if (status === "pending" || status === "running") {
    const stopping = command.cancel_requested;
    box.append(el("button", { textContent: stopping ? "Cancelando..." : "Cancelar", disabled: stopping, onclick: () => cancel(command) }));
  }
  return { box, busy: status === "pending" || status === "running" };
}

function gitSummary(git) {
  if (git.error) return git.error;
  const parts = [git.branch];
  if (git.behind) parts.push(git.behind === 1 ? "1 commit novo" : `${git.behind} commits novos`);
  if (git.ahead) parts.push(git.ahead === 1 ? "1 commit não enviado" : `${git.ahead} commits não enviados`);
  if (git.dirty) parts.push("alterações não commitadas");
  if (parts.length === 1) parts.push("em dia");
  return parts.join(" · ");
}

const AI_LABELS = {
  pending: "Esperando o computador pegar a tarefa...",
  running: "A IA está trabalhando...",
  finishing: "O computador está cuidando do seu pedido...",
  cancelled: "Tarefa cancelada",
  expired: "O computador não respondeu em 5 minutos",
  discarded: "Tarefa descartada",
  failed: "Não deu certo",
  done: "Pull request aberto",
};

const OPEN_TASK = ["pending", "running", "review", "finishing"];
const OPEN_SESSION = ["pending", "running", "idle"];

function patchTask(task, from, body) {
  act(() => rest(`ai_tasks?id=eq.${task.id}&status=eq.${from}`, "PATCH", body));
}

function cancelTask(task) {
  act(async () => {
    const path = `ai_tasks?id=eq.${task.id}&status=eq.`;
    const done = await rest(path + "pending", "PATCH", { status: "cancelled" });
    if (!done.length) await rest(path + "running", "PATCH", { cancel_requested: true });
  });
}

function diffView(task) {
  const key = `${task.id}/${task.updated_at}`;
  const details = el("details", { open: opened.has(task.id) }, [el("summary", { textContent: "Ver alterações" })]);
  details.ontoggle = () => {
    details.open ? opened.add(task.id) : opened.delete(task.id);
    if (details.open && !diffs.has(key)) {
      diffs.set(key, null);
      rest(`ai_tasks?id=eq.${task.id}&select=diff`).then((rows) => {
        diffs.set(key, rows[0]?.diff ?? "");
        lastPaint = "";
        paint(latest);
      }).catch((e) => { diffs.delete(key); showError(e.message); });
    }
  };
  if (details.open) {
    const text = diffs.get(key);
    if (text == null) details.append(el("p", { className: "muted", textContent: "Carregando..." }));
    else {
      const lines = text.split("\n");
      const pre = el("pre", { className: "diff" }, lines.slice(0, 3000).map((line) =>
        el("span", { className: line.startsWith("+") && !line.startsWith("+++") ? "add" : line.startsWith("-") && !line.startsWith("---") ? "del" : line.startsWith("@@") ? "hunk" : "", textContent: line || " " })));
      if (lines.length > 3000) pre.append(el("span", { className: "muted", textContent: "... mostrando as primeiras 3000 linhas" }));
      details.append(pre);
    }
  }
  return details;
}

function reviewView(task, locked) {
  const box = el("div", { className: "review" });
  if (task.error) box.append(el("div", { className: "job failed", textContent: task.error }));
  box.append(el("pre", { className: "summary", textContent: task.summary || "" }));
  const files = task.files || [];
  if (!files.length) box.append(el("p", { className: "muted", textContent: "A IA não alterou nenhum arquivo." }));
  else {
    box.append(el("ul", { className: "files" }, files.map((f) => el("li", { className: f.risky ? "risky" : "" }, [
      el("b", { textContent: f.code }), ` ${f.path}`, f.risky ? el("em", { textContent: " ⚠ roda código ou configura o projeto: leia com atenção" }) : "",
    ]))));
    box.append(diffView(task));
  }
  const draft = el("textarea", { rows: 2, maxLength: 4000, placeholder: "Pedir um ajuste (a IA continua de onde parou)", value: drafts.get(`f${task.id}`) || "" });
  draft.oninput = () => drafts.set(`f${task.id}`, draft.value);
  box.append(draft);
  box.append(el("div", { className: "row actions" }, [
    el("button", { textContent: "Pedir ajuste", disabled: locked, onclick: () => {
      const text = draft.value.trim();
      if (!text) return showError("Escreva o que ajustar.");
      drafts.delete(`f${task.id}`);
      patchTask(task, "review", { request: "followup", followup: text });
    } }),
  ]));
  if (task.mode === "folder") {
    box.append(el("div", { className: "row actions" }, [
      el("button", { className: "primary", textContent: "Manter alterações", disabled: locked, onclick: () => {
        if (confirm("Manter na pasta do projeto o que a IA mudou?")) patchTask(task, "review", { request: "keep" });
      } }),
      el("button", { textContent: "Desfazer", disabled: locked || !files.length, onclick: () => {
        if (confirm("Desfazer na pasta do projeto o que a IA mudou? Arquivos que você mexeu depois ficam como estão.")) patchTask(task, "review", { request: "discard" });
      } }),
    ]));
    return box;
  }
  box.append(el("div", { className: "row actions" }, [
    el("button", { className: "primary", textContent: "Abrir PR", disabled: locked || !files.length, onclick: () => {
      if (confirm("Enviar a branch ao GitHub e abrir um pull request como rascunho?")) patchTask(task, "review", { request: "open_pr" });
    } }),
    el("button", { textContent: "Descartar", disabled: locked, onclick: () => {
      if (confirm("Descartar o trabalho da IA? Nada será enviado ao GitHub.")) patchTask(task, "review", { request: "discard" });
    } }),
  ]));
  return box;
}

function aiView(project, on) {
  const task = project.ai_tasks?.[0];
  const session = project.ai_sessions?.[0];
  const modes = project.ai_modes || null;
  const box = el("div", { className: "ai" });
  const state = task && !(task.status === "pending" && Date.parse(task.expires_at) < Date.now()) ? task.status : task && "expired";
  const open = state === "pending" || state === "running" || state === "review" || state === "finishing";
  const talking = session && OPEN_SESSION.includes(session.status) && !(session.status === "pending" && Date.parse(session.expires_at) < Date.now());
  box.append(el("div", { className: "row" }, [
    el("div", { className: "muted grow", textContent: "IA" }),
    modes ? el("span", { className: "badge", textContent: "Acesso total" }) : "",
  ]));
  // Com uma conversa aberta, a tarefa anterior (já encerrada) sai da frente.
  const showTask = task && (open || !talking);
  if (showTask && task.mode === "folder") box.append(el("div", { className: "muted", textContent: task.commands ? "Na pasta do projeto, com comandos" : "Na pasta do projeto" }));
  else if (showTask && task.commands) box.append(el("div", { className: "muted", textContent: "Numa cópia, com comandos" }));
  if (task && (state === "running" || state === "finishing" || state === "review")) box.append(...approvalsView(project, (a) => a.task_id === task.id, on));
  if (showTask) {
    const done = state === "done" && task.mode === "folder" ? "Alterações mantidas na pasta" : null;
    const label = state === "review" && task.request ? "O computador está cuidando do seu pedido..." : done || AI_LABELS[state] || "";
    if (state !== "review") box.append(el("div", { className: `job ${state}`, textContent: !on && (state === "running" || state === "finishing") ? "O computador ficou offline no meio da tarefa. Quando ele voltar, o resultado aparece aqui." : label }));
    if (task.progress && state === "running") box.append(el("pre", { className: "summary", textContent: task.progress }));
    if ((state === "failed" || state === "discarded" || state === "done") && task.error) box.append(el("pre", { className: "summary", textContent: task.error }));
    if (state === "done" && /^https:\/\//.test(task.pr_url || "")) box.append(el("a", { href: task.pr_url, target: "_blank", rel: "noopener noreferrer", textContent: task.pr_url }));
    if (state === "pending" || state === "running")
      box.append(el("button", { textContent: task.cancel_requested ? "Cancelando..." : "Cancelar", disabled: task.cancel_requested, onclick: () => cancelTask(task) }));
    if (state === "review") box.append(task.request ? el("div", { className: "job running", textContent: label }) : reviewView(task, !on));
  }
  const direct = !!modes?.direct;
  const keep = session && session.mode === "direct" && !closed.has(session.id);
  if (session && (talking || talks.has(session.id) || keep)) box.append(session.mode === "direct" ? directView(project, session, talking, on) : sessionView(project, session, talking, on));
  if (!open && !talking) {
    if (direct) {
      box.append(directStart(project, on));
      // Os modos de antes continuam aqui, como opção.
      const safe = el("details", { className: "safe", open: opened.has(`safe${project.id}`) }, [el("summary", { textContent: "Modo seguro: cópia isolada" })]);
      safe.ontoggle = () => (safe.open ? opened.add(`safe${project.id}`) : opened.delete(`safe${project.id}`));
      safe.append(...taskForm(project, on, modes));
      box.append(safe);
    } else box.append(...taskForm(project, on, modes));
  }
  return box;
}

// O pedido de sempre (cópia ou pasta, com ou sem comandos) e a conversa com aprovação.
function taskForm(project, on, modes) {
  const nodes = [];
  {
    const area = el("textarea", { rows: 3, maxLength: 4000, placeholder: "O que a IA deve fazer neste projeto?", value: drafts.get(project.id) || "" });
    area.oninput = () => drafts.set(project.id, area.value);
    const info = project.ai_info || {};
    const names = info.branches || [];
    const wanted = drafts.get(`b${project.id}`);
    const pick = el("select", { disabled: !names.length }, names.map((n) => el("option", { value: n, textContent: n === info.current ? `${n} (a atual no computador)` : n, selected: n === (names.includes(wanted) ? wanted : info.current || info.default) })));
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
    if (modes?.folder) nodes.push(el("label", { className: "muted", textContent: "Onde a IA trabalha" }, [where]));
    if (!folder) nodes.push(el("label", { className: "muted", textContent: "Partir da branch" }, [pick]));
    if (modes?.commands) nodes.push(el("label", { className: "check" }, [commands, "Pode rodar comandos (testes, lint, build). Os outros pedem a sua aprovação aqui."]));
    nodes.push(
      area,
      el("button", { className: "primary", textContent: "Pedir para a IA", disabled: !on, onclick: () => {
        const text = area.value.trim();
        if (!text) return showError("Escreva a tarefa.");
        drafts.delete(project.id);
        const body = { machine_id: project.machine_id, project_id: project.id, prompt: text, base_branch: !folder && names.length ? pick.value : null };
        if (folder) body.mode = "folder";
        if (modes?.commands && commands.checked) body.commands = true;
        act(() => rest("ai_tasks", "POST", body));
      } }),
    );
    if (modes?.session) {
      const talk = el("textarea", { rows: 2, maxLength: 4000, placeholder: "Ou comece uma conversa com o Claude Code neste projeto", value: drafts.get(`t${project.id}`) || "" });
      talk.oninput = () => drafts.set(`t${project.id}`, talk.value);
      nodes.push(el("div", { className: "talk-start" }, [
        el("div", { className: "muted", textContent: modes.jailed ? "Conversa na pasta do projeto, na jaula. Cada ação fora da lista liberada pede aprovação aqui." : "Conversa SEM jaula: a IA enxerga o computador todo. Cada ação fora da lista liberada pede aprovação aqui." }),
        talk,
        el("button", { textContent: "Começar conversa", disabled: !on, onclick: () => {
          const text = talk.value.trim();
          if (!text) return showError("Escreva a primeira mensagem.");
          drafts.delete(`t${project.id}`);
          act(async () => {
            const rows = await rest("ai_sessions", "POST", { machine_id: project.machine_id, project_id: project.id, prompt: text });
            if (rows[0]) talks.set(rows[0].id, { last: 0, list: [] });
          });
        } }),
      ]));
    }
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
  const area = el("textarea", { rows: 3, maxLength: 4000, placeholder: "O que a IA deve fazer no computador?", value: drafts.get(key) || "" });
  area.oninput = () => drafts.set(key, area.value);
  const ask = el("input", { type: "checkbox", checked: drafts.get(`a${project.id}`) === "1" });
  ask.onchange = () => drafts.set(`a${project.id}`, ask.checked ? "1" : "");
  const where = info.current ? `na branch ${info.current} (a atual no computador)` : "na branch atual do computador";
  return el("div", { className: "direct-start" }, [
    el("b", { textContent: "Pedir à IA no computador" }),
    el("div", { className: "muted", textContent: `A IA trabalha na pasta real do projeto, ${where}, com terminal e sem jaula, como se você tivesse digitado lá. Ela não troca de branch sem você pedir.` }),
    area,
    el("label", { className: "check" }, [ask, "Pedir minha aprovação antes de comandos"]),
    el("button", { className: "primary", textContent: "Pedir à IA no computador", disabled: !on, onclick: () => {
      const text = area.value.trim();
      if (!text) return showError("Escreva o pedido.");
      askNotify();
      act(async () => {
        const rows = await rest("ai_sessions", "POST", { machine_id: project.machine_id, project_id: project.id, prompt: text, mode: "direct", ask: ask.checked });
        drafts.delete(key);
        if (rows[0]) talks.set(rows[0].id, { last: 0, list: [] });
      });
    } }),
  ]);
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

function directState(s) {
  let status = s.status;
  if (status === "pending" && Date.parse(s.expires_at) < Date.now()) status = "expired";
  if (status === "pending") return ["Na fila", "pending"];
  if (status === "running") return ["Executando", "running"];
  if (status === "expired") return ["O computador não respondeu em 5 minutos", "expired"];
  if (status === "failed" || s.last_result === "failed") return ["Falhou", "failed"];
  if (status === "cancelled" || s.last_result === "stopped") return ["Parada", "stopped"];
  if (status === "idle") return ["Concluída", "done"];
  return [s.last_result === "done" ? "Concluída · encerrada" : "Encerrada", "done"];
}

function filesView(files, running) {
  if (!files?.length) return el("p", { className: "muted", textContent: running ? "Nenhum arquivo alterado até agora." : "A IA não alterou nenhum arquivo." });
  return el("div", { className: "review" }, [
    el("div", { className: "muted", textContent: `${running ? "Arquivos alterados até agora" : "Arquivos alterados"} (${files.length}${files.length >= 200 ? "+" : ""})` }),
    el("ul", { className: "files" }, files.map((f) => el("li", { className: f.risky ? "risky" : "" }, [
      el("b", { textContent: f.code }), ` ${f.path}`,
      f.add != null || f.del != null ? el("span", { className: "stat", textContent: ` +${f.add ?? 0} −${f.del ?? 0}` }) : "",
      f.risky ? el("em", { textContent: " ⚠ roda código ou configura o projeto" }) : "",
    ]))),
  ]);
}

function sessionDiff(s) {
  const key = `${s.id}/${s.turn}/${s.status}`;
  const details = el("details", { open: opened.has(`diff${s.id}`) }, [el("summary", { textContent: "Ver alterações (diff)" })]);
  details.ontoggle = () => {
    details.open ? opened.add(`diff${s.id}`) : opened.delete(`diff${s.id}`);
    if (details.open && !diffs.has(key)) {
      diffs.set(key, null);
      rest(`ai_sessions?id=eq.${s.id}&select=diff`).then((rows) => {
        diffs.set(key, rows[0]?.diff ?? "");
        lastPaint = "";
        paint(latest);
      }).catch((e) => { diffs.delete(key); showError(e.message); });
    }
  };
  if (details.open) {
    const text = diffs.get(key);
    if (text == null) details.append(el("p", { className: "muted", textContent: "Carregando..." }));
    else if (!text) details.append(el("p", { className: "muted", textContent: "Sem diff para mostrar." }));
    else {
      const lines = text.split("\n");
      const pre = el("pre", { className: "diff" }, lines.slice(0, 3000).map((line) =>
        el("span", { className: line.startsWith("+") && !line.startsWith("+++") ? "add" : line.startsWith("-") && !line.startsWith("---") ? "del" : line.startsWith("@@") ? "hunk" : "", textContent: line || " " })));
      if (lines.length > 3000) pre.append(el("span", { className: "muted", textContent: "... mostrando as primeiras 3000 linhas" }));
      details.append(pre);
    }
  }
  return details;
}

function eventView(e) {
  if (e.kind === "output") {
    const failed = e.code != null && e.code !== 0;
    return el("div", { className: `ev out${failed ? " bad" : ""}` }, [
      el("div", { className: "code", textContent: e.code == null ? "saída" : failed ? `✗ falhou (código ${e.code})` : "✓ ok (código 0)" }),
      el("pre", { className: "ev output", textContent: e.text }),
    ]);
  }
  return el("div", { className: `ev ${e.kind}`, textContent: e.kind === "tool" ? `› ${e.text}` : e.text });
}

function directView(project, s, talking, on) {
  const [label, cls] = directState(s);
  const box = el("div", { className: "talk direct" });
  const head = el("div", { className: "row" }, [el("span", { className: `state ${cls}`, textContent: label })]);
  if (s.turn_started_at && s.status !== "pending") {
    const clock = el("span", { className: "elapsed muted" });
    clock.dataset.since = s.turn_started_at;
    clock.dataset.until = s.status === "running" ? "" : s.turn_ended_at || s.updated_at || "";
    clock.textContent = clockText(clock);
    head.append(clock);
  }
  box.append(head);
  if (!on && talking) box.append(el("div", { className: "warn", textContent: "O computador ficou offline. Quando ele voltar, o pedido continua aqui." }));
  box.append(el("div", { className: "muted", textContent: s.branch ? `Na pasta real, branch ${s.branch}${s.ask ? " · pede aprovação antes de comandos" : " · sem pedir aprovação"}` : "Na pasta real do projeto, na branch atual" }));
  if (s.status === "running" && s.progress) box.append(el("div", { className: "now", textContent: `Agora: ${s.progress}` }));
  box.append(...approvalsView(project, (a) => a.session_id === s.id, on));
  const running = s.status === "running" || s.status === "pending";
  if (s.status !== "pending") box.append(filesView(s.files, running));
  if (!running && s.summary) box.append(el("pre", { className: "summary", textContent: s.summary }));
  if (!running && s.files?.length) box.append(sessionDiff(s));
  if (s.error && !talking) box.append(el("pre", { className: "summary err", textContent: s.error }));
  const log = talks.get(s.id) || { list: [] };
  const items = [{ kind: "user", text: s.prompt }, ...log.list];
  const shown = items.slice(-120);
  const line = el("details", { className: "timeline", open: !opened.has(`tlx${s.id}`) }, [el("summary", { textContent: `Linha do tempo (${items.length})` })]);
  line.ontoggle = () => (line.open ? opened.delete(`tlx${s.id}`) : opened.add(`tlx${s.id}`));
  const list = el("div", { className: "events scroll" }, shown.map(eventView));
  line.append(list);
  box.append(line);
  // Mostra o fim da linha do tempo (o mais recente).
  requestAnimationFrame(() => { list.scrollTop = list.scrollHeight; });
  if (talking) {
    const key = `s${s.id}`;
    const area = el("textarea", { rows: 2, maxLength: 4000, placeholder: s.status === "running" ? "Nova mensagem (vai quando a IA terminar esta vez)" : "Nova mensagem na mesma conversa", value: drafts.get(key) || "" });
    area.oninput = () => drafts.set(key, area.value);
    box.append(area, el("div", { className: "row actions" }, [
      el("button", { className: "primary", textContent: "Enviar", disabled: !on, onclick: () => {
        const text = area.value.trim();
        if (!text) return showError("Escreva a mensagem.");
        act(async () => {
          await rest("ai_events", "POST", { session_id: s.id, machine_id: project.machine_id, kind: "user", text });
          drafts.delete(key);
        });
      } }),
      el("button", { textContent: s.interrupt_requested ? "Parando..." : "Parar", disabled: s.status !== "running" || s.interrupt_requested, onclick: () =>
        act(() => rest(`ai_sessions?id=eq.${s.id}&status=eq.running`, "PATCH", { interrupt_requested: true })) }),
      el("button", { textContent: s.end_requested ? "Encerrando..." : "Encerrar", disabled: s.end_requested, onclick: () => {
        if (!confirm("Encerrar? A IA para e esta conversa não pode ser retomada. O que ela alterou fica na pasta.")) return;
        act(async () => {
          const done = await rest(`ai_sessions?id=eq.${s.id}&status=eq.pending`, "PATCH", { status: "cancelled" });
          if (!done.length) await rest(`ai_sessions?id=eq.${s.id}&status=in.(running,idle)`, "PATCH", { end_requested: true });
        });
      } }),
    ]));
  } else {
    box.append(el("button", { textContent: "Fechar", onclick: () => {
      closed.add(s.id);
      localStorage.setItem(CLOSED, JSON.stringify([...closed].slice(-50)));
      talks.delete(s.id); lastPaint = ""; paint(latest);
    } }));
  }
  return box;
}

const SESSION_LABELS = {
  pending: "Esperando o computador abrir a conversa...",
  running: "A IA está trabalhando...",
  idle: "Sua vez",
  ended: "Conversa encerrada",
  failed: "A conversa parou com erro",
  cancelled: "Conversa cancelada",
  expired: "O computador não respondeu em 5 minutos",
};

function sessionView(project, session, talking, on) {
  let status = session.status;
  if (status === "pending" && Date.parse(session.expires_at) < Date.now()) status = "expired";
  const box = el("div", { className: "talk" });
  const head = !on && talking ? "O computador ficou offline. Quando ele voltar, a conversa continua aqui." : SESSION_LABELS[status] || "";
  box.append(el("div", { className: `job ${status}`, textContent: head }));
  if (session.jailed === false) box.append(el("div", { className: "warn", textContent: "Sem jaula: a IA enxerga o computador todo." }));
  const log = talks.get(session.id) || { list: [] };
  const items = [{ kind: "user", text: session.prompt }, ...log.list];
  const shown = items.slice(-80);
  if (items.length > shown.length) box.append(el("p", { className: "muted", textContent: `Mostrando as últimas ${shown.length} mensagens.` }));
  box.append(el("div", { className: "events" }, shown.map((e) => el(e.kind === "output" ? "pre" : "div", { className: `ev ${e.kind}`, textContent: e.kind === "tool" ? `› ${e.text}` : e.text }))));
  if (status === "running" && session.progress) box.append(el("div", { className: "muted", textContent: session.progress }));
  if (session.error && !talking) box.append(el("pre", { className: "summary", textContent: session.error }));
  box.append(...approvalsView(project, (a) => a.session_id === session.id, on));
  if (talking) {
    const key = `s${session.id}`;
    const area = el("textarea", { rows: 2, maxLength: 4000, placeholder: status === "running" ? "Mensagem (vai quando a IA terminar esta vez)" : "Mensagem para a IA", value: drafts.get(key) || "" });
    area.oninput = () => drafts.set(key, area.value);
    box.append(area, el("div", { className: "row actions" }, [
      el("button", { className: "primary", textContent: "Enviar", disabled: !on, onclick: () => {
        const text = area.value.trim();
        if (!text) return showError("Escreva a mensagem.");
        drafts.delete(key);
        act(() => rest("ai_events", "POST", { session_id: session.id, machine_id: project.machine_id, kind: "user", text }));
      } }),
      el("button", { textContent: session.interrupt_requested ? "Interrompendo..." : "Interromper", disabled: status !== "running" || session.interrupt_requested, onclick: () =>
        act(() => rest(`ai_sessions?id=eq.${session.id}&status=eq.running`, "PATCH", { interrupt_requested: true })) }),
      el("button", { textContent: session.end_requested ? "Encerrando..." : "Encerrar", disabled: session.end_requested, onclick: () => {
        if (!confirm("Encerrar a conversa? A IA para e a conversa não pode ser retomada.")) return;
        act(async () => {
          const done = await rest(`ai_sessions?id=eq.${session.id}&status=eq.pending`, "PATCH", { status: "cancelled" });
          if (!done.length) await rest(`ai_sessions?id=eq.${session.id}&status=in.(running,idle)`, "PATCH", { end_requested: true });
        });
      } }),
    ]));
  } else {
    box.append(el("button", { textContent: "Fechar conversa", onclick: () => { talks.delete(session.id); lastPaint = ""; paint(latest); } }));
  }
  return box;
}

function left(approval) {
  const s = Math.max(0, Math.round((Date.parse(approval.expires_at) - Date.now()) / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

function approvalsView(project, mine, on) {
  return (project.ai_approvals || []).filter((a) => a.status === "pending" && mine(a)).map((a) => {
    const expired = Date.parse(a.expires_at) < Date.now();
    const verb = a.tool === "Bash" ? "A IA quer rodar:" : ["Edit", "Write", "MultiEdit", "NotebookEdit"].includes(a.tool) ? "A IA quer editar:" : a.tool === "Read" ? "A IA quer ler:" : `A IA quer usar ${a.tool}:`;
    const remember = a.tool === "Bash" ? "Aprovar e lembrar este comando" : ["Edit", "Write", "MultiEdit", "NotebookEdit"].includes(a.tool) ? "Aprovar e liberar edições no projeto" : "Aprovar e lembrar";
    const answer = (status, keep = false) => act(async () => {
      const rows = await rest(`ai_approvals?id=eq.${a.id}&status=eq.pending`, "PATCH", { status, remember: keep });
      if (!rows.length) throw new Error("Este pedido já foi respondido ou expirou.");
    });
    return el("div", { className: "approval" }, [
      el("div", { className: "row" }, [el("b", { className: "grow", textContent: verb }), el("span", { className: "muted", textContent: expired ? "expirou" : `responda em ${left(a)}` })]),
      el("pre", { textContent: a.summary }),
      el("div", { className: "row actions" }, [
        el("button", { className: "primary", textContent: "Aprovar", disabled: !on || expired, onclick: () => answer("approved") }),
        el("button", { textContent: "Negar", disabled: expired, onclick: () => answer("denied") }),
      ]),
      el("button", { className: "subtle", textContent: `${remember} (só nesta ${a.session_id ? "conversa" : "tarefa"})`, disabled: !on || expired, onclick: () => answer("approved", true) }),
    ]);
  });
}

function hasLive(machine) {
  return machine.remote_projects.some((p) => p.ai_modes || (p.ai_approvals || []).length ||
    OPEN_TASK.includes(p.ai_tasks?.[0]?.status) || OPEN_SESSION.includes(p.ai_sessions?.[0]?.status));
}

function stopAll(machine) {
  if (!confirm(`Parar tudo em ${machine.name}? A IA é interrompida, as conversas são encerradas e os pedidos de aprovação, negados. O Acesso total continua como está: só dá para desligá-lo no computador.`)) return;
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
  });
}

function projectView(project, on) {
  const job = project.commands[0] && jobView(project.commands[0], on);
  const locked = !on || !!job?.busy;
  const services = project.services || [];
  const card = el("div", { className: "card" }, [
    el("h2", { textContent: project.name }),
    el("div", { className: "row actions" }, [
      el("button", { className: "primary", textContent: "Subir", disabled: locked, onclick: () => send(project, "up") }),
      el("button", { textContent: "Parar", disabled: locked, onclick: () => {
        if (confirm(`Parar o ${project.name}? Os containers do projeto serão removidos; os volumes ficam.`)) send(project, "down");
      } }),
    ]),
    el("div", { className: "services" }, services.map((s) => {
      const key = `${project.id}/${s.name}`;
      return el("button", { className: "chip" + (key === selected ? " selected" : ""), onclick: () => {
        selected = key === selected ? null : key;
        paint(latest);
      } }, [el("i", { className: "dot" + (s.state === "running" ? " on" : "") }), s.name]);
    })),
  ]);
  if (project.git) {
    card.append(el("div", { className: "git" }, [
      el("div", { className: "muted", textContent: gitSummary(project.git) }),
      el("div", { className: "row actions" }, [
        el("button", { textContent: "Atualizar", disabled: locked, onclick: () => send(project, "git_pull") }),
        el("button", { textContent: "Atualizar e subir", disabled: locked, onclick: () => send(project, "git_pull_up") }),
      ]),
    ]));
  }
  const service = services.find((s) => `${project.id}/${s.name}` === selected);
  if (service) {
    const row = el("div", { className: "row actions" }, [
      el("button", { textContent: `Reiniciar ${service.name}`, disabled: locked, onclick: () => send(project, "restart_service", service.name) }),
    ]);
    if (project.logs_enabled)
      row.append(el("button", { textContent: "Ver logs", disabled: locked, onclick: () => send(project, "logs", service.name) }));
    card.append(row);
    if (!project.logs_enabled)
      card.append(el("p", { className: "muted", textContent: "Para ver os logs, marque “Permitir ver logs” no SheepDesk." }));
  }
  if (job) card.append(job.box);
  if (project.ai_enabled) card.append(aiView(project, on));
  return card;
}

// Ditado por voz: usa o reconhecimento do próprio navegador (em Chrome/Android o áudio vai ao
// serviço de voz do Google; o SheepDesk e o Supabase só recebem o texto que você enviar).
let dictating = null;

function stopDictating() {
  try { dictating?.rec.stop(); } catch { /* já parou */ }
}

function addMics(root) {
  const Speech = window.SpeechRecognition || window.webkitSpeechRecognition;
  if (!Speech) return;
  for (const area of root.querySelectorAll("textarea")) {
    if (area.dataset.mic) continue;
    area.dataset.mic = "1";
    const btn = el("button", { type: "button", className: "mic", textContent: "Ditar por voz", title: "Usa o reconhecimento de voz do navegador, em português." });
    btn.dataset.mic = "1";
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
        area.value = (base + said).slice(0, 4000);
        area.dispatchEvent(new Event("input"));
      };
      rec.onerror = (event) => {
        const why = { "not-allowed": "Permita o microfone para este site no navegador.", "service-not-allowed": "Permita o microfone para este site no navegador.", network: "O ditado precisa de internet.", "audio-capture": "Não encontrei o microfone." }[event.error];
        if (why) showError(why);
      };
      rec.onend = () => {
        btn.textContent = "Ditar por voz";
        btn.classList.remove("on");
        if (dictating?.rec === rec) dictating = null;
      };
      dictating = { rec, btn };
      btn.textContent = "Parar ditado";
      btn.classList.add("on");
      showError("");
      try { rec.start(); } catch { rec.onend(); }
    };
    area.insertAdjacentElement("afterend", btn);
  }
}

function paint(machines) {
  latest = machines;
  // Quem está digitando (ou ditando) não pode perder o texto nem o foco por uma atualização.
  if (document.activeElement?.tagName === "TEXTAREA" && $("machines").contains(document.activeElement)) return;
  if (dictating || document.activeElement?.dataset?.mic) return;
  const snapshot = JSON.stringify(machines) + machines.map((m) => online(m)).join() + selected + [...talks.values()].map((t) => t.last).join() + Math.floor(Date.now() / 15000);
  if (snapshot === lastPaint) return;
  lastPaint = snapshot;
  const nodes = machines.map((machine) => {
    const on = online(machine);
    const section = el("section", { className: "machine" }, [
      el("div", { className: "row" }, [
        el("span", { className: "dot" + (on ? " on" : "") }),
        el("h2", { textContent: machine.name }),
        el("span", { className: "muted", textContent: on ? "online" : "offline" }),
      ]),
      ...(hasLive(machine) ? [el("button", { className: "danger", textContent: "Parar tudo", onclick: () => stopAll(machine) })] : []),
      ...machine.remote_projects.map((project) => projectView(project, on)),
    ]);
    if (!machine.remote_projects.length)
      section.append(el("p", { className: "muted", textContent: "Nenhum projeto liberado neste computador." }));
    return section;
  });
  if (!nodes.length) nodes.push(el("p", { className: "muted", textContent: "Nenhum computador conectado. Entre em Acesso remoto no SheepDesk." }));
  $("machines").replaceChildren(...nodes);
  addMics($("machines"));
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
    const machines = await rest(
      "machines?select=id,name,last_seen,remote_projects(id,machine_id,name,services,logs_enabled,git,ai_enabled,ai_info,ai_modes,ai_tasks(id,status,request,progress,summary,files,branch,pr_url,error,cancel_requested,expires_at,updated_at,mode,commands),ai_sessions(id,status,prompt,progress,error,jailed,interrupt_requested,end_requested,expires_at,mode,ask,branch,files,summary,last_result,turn,turn_started_at,turn_ended_at,updated_at),ai_approvals(id,tool,summary,status,expires_at,task_id,session_id),commands(id,action,service,status,progress,result,cancel_requested,expires_at))" +
      "&order=last_seen.desc&remote_projects.order=name&remote_projects.commands.order=created_at.desc&remote_projects.commands.limit=1&remote_projects.ai_tasks.order=created_at.desc&remote_projects.ai_tasks.limit=1" +
      "&remote_projects.ai_sessions.order=created_at.desc&remote_projects.ai_sessions.limit=1&remote_projects.ai_approvals.status=eq.pending&remote_projects.ai_approvals.order=created_at.asc");
    await loadTalks(machines).catch(() => {});
    notifyDone(machines);
    if (session) paint(machines);
    if ($("error").dataset.poll) { delete $("error").dataset.poll; showError(); }
  } catch (e) {
    if (session) { $("error").dataset.poll = "1"; showError(navigator.onLine ? e.message : "Sem internet"); }
  }
  ticking = false;
  if (session) timer = setTimeout(tick, document.hidden ? 10000 : 3000);
}

function render() {
  $("login").hidden = !!session;
  $("machines").hidden = $("logout").hidden = !session;
  if (session) tick();
}

$("login").onsubmit = async (event) => {
  event.preventDefault();
  const form = event.target, button = form.querySelector("button");
  button.disabled = true;
  showError();
  try {
    await token("password", { email: form.email.value.trim(), password: form.password.value });
    form.reset();
    render();
  } catch (e) {
    showError(e.message);
  }
  button.disabled = false;
};
$("logout").onclick = () => { showError(); signOut(); };
// O tempo decorrido anda sozinho, sem redesenhar a tela.
setInterval(() => { for (const c of document.querySelectorAll(".elapsed")) c.textContent = clockText(c); }, 1000);
const resetTitle = () => { if (!document.hidden) document.title = "SheepDesk"; };
document.addEventListener("click", resetTitle);
document.addEventListener("visibilitychange", () => setTimeout(resetTitle, 4000));
document.addEventListener("visibilitychange", tick);
render();
