const URL_BASE = "https://vvdfoyalznemkhiqftjs.supabase.co";
// Chave pública (publishable): quem protege os dados são o login e as regras de RLS.
const KEY = "sb_publishable_vxOPHrxe3Rfl3cW2OjWczg_sfWYEVzm";
const STORE = "sheepdesk-session";

const $ = (id) => document.getElementById(id);
let session = JSON.parse(localStorage.getItem(STORE) || "null");
let timer, refreshing, sending = false, lastPaint = "", selected = null, latest = [];
const drafts = new Map(), diffs = new Map(), opened = new Set();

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
  const box = el("div", { className: "ai" });
  const state = task && !(task.status === "pending" && Date.parse(task.expires_at) < Date.now()) ? task.status : task && "expired";
  const open = state === "pending" || state === "running" || state === "review" || state === "finishing";
  box.append(el("div", { className: "muted", textContent: "IA" }));
  if (task) {
    const label = state === "review" && task.request ? "O computador está cuidando do seu pedido..." : AI_LABELS[state] || "";
    if (state !== "review") box.append(el("div", { className: `job ${state}`, textContent: !on && (state === "running" || state === "finishing") ? "O computador ficou offline no meio da tarefa. Quando ele voltar, o resultado aparece aqui." : label }));
    if (task.progress && state === "running") box.append(el("pre", { className: "summary", textContent: task.progress }));
    if (state === "failed" && task.error) box.append(el("pre", { className: "summary", textContent: task.error }));
    if (state === "done" && /^https:\/\//.test(task.pr_url || "")) box.append(el("a", { href: task.pr_url, target: "_blank", rel: "noopener noreferrer", textContent: task.pr_url }));
    if (state === "pending" || state === "running")
      box.append(el("button", { textContent: task.cancel_requested ? "Cancelando..." : "Cancelar", disabled: task.cancel_requested, onclick: () => cancelTask(task) }));
    if (state === "review") box.append(task.request ? el("div", { className: "job running", textContent: label }) : reviewView(task, !on));
  }
  if (!open) {
    const area = el("textarea", { rows: 3, maxLength: 4000, placeholder: "O que a IA deve fazer neste projeto?", value: drafts.get(project.id) || "" });
    area.oninput = () => drafts.set(project.id, area.value);
    const info = project.ai_info || {};
    const names = info.branches || [];
    const wanted = drafts.get(`b${project.id}`);
    const pick = el("select", { disabled: !names.length }, names.map((n) => el("option", { value: n, textContent: n === info.current ? `${n} (a atual no computador)` : n, selected: n === (names.includes(wanted) ? wanted : info.current || info.default) })));
    pick.onchange = () => drafts.set(`b${project.id}`, pick.value);
    box.append(
      el("label", { className: "muted", textContent: "Partir da branch" }, [pick]),
      area,
      el("button", { className: "primary", textContent: "Pedir para a IA", disabled: !on, onclick: () => {
        const text = area.value.trim();
        if (!text) return showError("Escreva a tarefa.");
        drafts.delete(project.id);
        act(() => rest("ai_tasks", "POST", { machine_id: project.machine_id, project_id: project.id, prompt: text, base_branch: names.length ? pick.value : null }));
      } }),
    );
  }
  return box;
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

function paint(machines) {
  latest = machines;
  // Quem está digitando não pode perder o texto nem o foco por uma atualização.
  if (document.activeElement?.tagName === "TEXTAREA" && $("machines").contains(document.activeElement)) return;
  const snapshot = JSON.stringify(machines) + machines.map((m) => online(m)).join() + selected;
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
      ...machine.remote_projects.map((project) => projectView(project, on)),
    ]);
    if (!machine.remote_projects.length)
      section.append(el("p", { className: "muted", textContent: "Nenhum projeto liberado neste computador." }));
    return section;
  });
  if (!nodes.length) nodes.push(el("p", { className: "muted", textContent: "Nenhum computador conectado. Entre em Acesso remoto no SheepDesk." }));
  $("machines").replaceChildren(...nodes);
}

function online(machine) {
  return Date.now() - Date.parse(machine.last_seen) < 40000;
}

let ticking = false;
async function tick() {
  clearTimeout(timer);
  if (!session || document.hidden || ticking) return;
  ticking = true;
  try {
    const machines = await rest(
      "machines?select=id,name,last_seen,remote_projects(id,machine_id,name,services,logs_enabled,git,ai_enabled,ai_info,ai_tasks(id,status,request,progress,summary,files,branch,pr_url,error,cancel_requested,expires_at,updated_at),commands(id,action,service,status,progress,result,cancel_requested,expires_at))" +
      "&order=last_seen.desc&remote_projects.order=name&remote_projects.commands.order=created_at.desc&remote_projects.commands.limit=1&remote_projects.ai_tasks.order=created_at.desc&remote_projects.ai_tasks.limit=1");
    if (session) paint(machines);
    if ($("error").dataset.poll) { delete $("error").dataset.poll; showError(); }
  } catch (e) {
    if (session) { $("error").dataset.poll = "1"; showError(navigator.onLine ? e.message : "Sem internet"); }
  }
  ticking = false;
  if (session) timer = setTimeout(tick, 3000);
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
document.addEventListener("visibilitychange", tick);
render();
