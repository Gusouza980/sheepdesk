const URL_BASE = "https://vvdfoyalznemkhiqftjs.supabase.co";
// Chave pública (publishable): quem protege os dados são o login e as regras de RLS.
const KEY = "sb_publishable_vxOPHrxe3Rfl3cW2OjWczg_sfWYEVzm";
const STORE = "sheepdesk-session";

const $ = (id) => document.getElementById(id);
let session = JSON.parse(localStorage.getItem(STORE) || "null");
let timer, refreshing, sending = false, lastPaint = "", selected = null, latest = [];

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
  return card;
}

function paint(machines) {
  latest = machines;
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
      "machines?select=id,name,last_seen,remote_projects(id,machine_id,name,services,logs_enabled,git,commands(id,action,service,status,progress,result,cancel_requested,expires_at))" +
      "&order=last_seen.desc&remote_projects.order=name&remote_projects.commands.order=created_at.desc&remote_projects.commands.limit=1");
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
