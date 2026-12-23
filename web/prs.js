// PRs, code review e tarefas do projeto pelo celular: telas próprias com histórico (hash),
// pedidos ao computador pela tabela pr_requests e a folha de comentário. Usa ui.js e app.js.
// Todo texto que vem do servidor entra como texto (textContent); links, só https.
"use strict";

const PR = (() => {
  // ---------------- Rotas ----------------
  // #/resumo (digest.js) · #/p/<projeto>/prs · #/p/<projeto>/pr/<número>/<aba> · #/p/<projeto>/tarefas/<coluna>
  const TABS = ["resumo", "arquivos", "review"];
  const COLS = ["a-fazer", "andamento", "revisao", "concluido"];
  const COL_NAMES = ["A fazer", "Em andamento", "Em revisão", "Concluído"];
  const COL_EMPTY = ["Nada a fazer neste projeto.", "Nada em andamento.", "Nada em revisão.", "Nada concluído ainda."];

  function parse(hash) {
    const h = String(hash || "").replace(/^#\/?/, "");
    if (h === "resumo") return { name: "digest" };
    let m = h.match(/^p\/([\w-]{1,64})\/prs$/);
    if (m) return { name: "prs", pid: m[1] };
    m = h.match(/^p\/([\w-]{1,64})\/pr\/(\d{1,10})(?:\/(\w+))?$/);
    if (m && +m[2] >= 1) return { name: "pr", pid: m[1], number: +m[2], tab: TABS.includes(m[3]) ? m[3] : "resumo" };
    m = h.match(/^p\/([\w-]{1,64})\/tarefas(?:\/([\w-]+))?$/);
    if (m) return { name: "tasks", pid: m[1], col: Math.max(0, COLS.indexOf(m[2])) };
    // #/p/<projeto>: a tela inicial, com o cartão do projeto à vista (links dos avisos).
    m = h.match(/^p\/([\w-]{1,64})$/);
    if (m) return { name: "home", focus: m[1] };
    return { name: "home" };
  }
  const hashOf = (r) => r.name === "digest" ? "#/resumo" : r.name === "prs" ? `#/p/${r.pid}/prs`
    : r.name === "pr" ? `#/p/${r.pid}/pr/${r.number}/${r.tab}`
    : r.name === "tasks" ? `#/p/${r.pid}/tarefas/${COLS[r.col]}` : "#/";

  let route = parse(location.hash);
  if (route.focus) { focusOn(route.focus); history.replaceState(null, "", "#/"); }
  // Quantas telas foram empilhadas por este carregamento da página (para o Voltar).
  let depth = 0;
  let homeY = 0;
  const sameScreen = (a, b) => a.name === b.name && a.pid === b.pid && a.number === b.number;

  function go(next) {
    if (route.name === "home") homeY = scrollY;
    depth++;
    history.pushState({ screen: hashOf(next) }, "", hashOf(next));
    route = next;
    show(true);
  }
  // Troca de aba ou de coluna: não cria entrada nova no histórico.
  function swap(next) {
    history.replaceState(history.state, "", hashOf(next));
    route = next;
    show(false);
  }
  // Abre a tela de um link (aviso tocado com o app aberto, ou botão de outra tela).
  function openLink(hash) {
    const next = parse(hash);
    if (sheet) hideSheet();
    if (next.name === "home") {
      if (next.focus) focusOn(next.focus);
      if (route.name !== "home") { history.replaceState(null, "", "#/"); route = { name: "home" }; depth = 0; }
      show(true);
      return;
    }
    if (sameScreen(next, route)) swap(next);
    else go(next);
  }

  // Atalhos do resumo do dia: a tela entra no histórico, e o Voltar traz o resumo de volta.
  function goTo(hash) {
    const next = parse(hash);
    if (next.focus) { focusOn(next.focus); next.focus = null; }
    go(next);
  }
  let wantTask = null; // tarefa a abrir assim que o quadro chegar
  function openTask(pid, id, col) {
    wantTask = { pid, id };
    goTo(`#/p/${pid}/tarefas/${col}`);
  }
  // O quadro chegou: abre a folha da tarefa pedida, na coluna em que ela está agora.
  function openWanted(w) {
    if (!wantTask) return;
    if (route.name !== "tasks" || route.pid !== wantTask.pid) { wantTask = null; return; }
    const entry = cache.get(`tasks:${route.pid}`), data = entry?.result;
    if (!data) return;
    const col = (data.columns || []).findIndex((list) => list.some((t) => t.id === wantTask.id));
    const live = entry.status === "loading" || (LIVE.includes(entry.status) && !expired(entry));
    if (col < 0) {
      if (live) return; // era o quadro antigo; o novo está vindo
      wantTask = null;
      toast("Esta tarefa não está mais no quadro.");
      return;
    }
    const task = data.columns[col].find((t) => t.id === wantTask.id);
    wantTask = null;
    if (col !== route.col) swap({ ...route, col });
    taskSheet(w, task, data);
  }

  function back() {
    if (depth > 0) history.back();
    else { history.replaceState(null, "", "#/"); route = { name: "home" }; show(true); }
  }
  addEventListener("popstate", () => {
    const next = parse(location.hash);
    if (sameScreen(next, route) && next.tab === route.tab && next.col === route.col) return;
    // Voltar de uma folha não muda de tela (ui.js cuida dela).
    if (history.state?.sheet) return;
    depth = Math.max(0, depth - 1);
    const fresh = !sameScreen(next, route);
    route = next;
    show(fresh);
  });

  // ---------------- Dados (pedidos ao computador) ----------------

  const cache = new Map();      // chave -> { id, status, progress, error, result, at, ... }
  const waiting = new Map();    // id do pedido -> { key, done(result), fail(msg) }
  const selection = new Map();  // "pid:número" -> Set de índices
  const hiddenLevels = new Map(); // "pid:número" -> Set de níveis ocultos
  const filters = new Map();    // pid -> filtro da lista
  const FRESH = 60_000;
  const LIVE = ["pending", "running"];

  function where(pid) {
    for (const m of latest) for (const p of m.remote_projects) if (p.id === pid) return { project: p, machine: m, on: online(m) };
    return null;
  }

  function expired(row) {
    return row?.status === "pending" && Date.parse(row.expires_at) < Date.now();
  }

  // Cria um pedido e acompanha até terminar. `done` recebe a resposta.
  async function ask(project, kind, params, key, done, fail) {
    const rows = await rest("pr_requests", "POST", { machine_id: project.machine_id, project_id: project.id, kind, params });
    const row = rows[0] || {};
    const prev = cache.get(key);
    cache.set(key, { ...row, status: row.status || "pending", result: prev?.result ?? null, at: prev?.at || 0, error: null });
    waiting.set(row.id, { key, done, fail });
    schedule(200);
    return row;
  }

  // Busca o último pedido do mesmo tipo (de outra visita, de outro aparelho) antes de pedir de novo.
  async function lastOf(pid, kind, extra = "") {
    const rows = await rest(`pr_requests?project_id=eq.${pid}&kind=eq.${kind}${extra}&order=created_at.desc&limit=1&select=id,status,progress,error,params,result,cancel_requested,created_at,expires_at,started_at,finished_at`);
    return rows[0] || null;
  }

  function adopt(key, row) {
    if (!row) return;
    const live = LIVE.includes(row.status) && !expired(row);
    cache.set(key, { ...row, at: row.status === "done" ? Date.parse(row.finished_at || row.created_at) : cache.get(key)?.at || 0, result: row.result ?? cache.get(key)?.result ?? null });
    if (live && !waiting.has(row.id)) waiting.set(row.id, { key });
  }

  // Lista, PR ou tarefas: mostra o que já há e pede de novo se estiver velho.
  async function load(pid, kind, key, params, extra, force, maxAge = FRESH) {
    const w = where(pid);
    if (!w) return;
    let entry = cache.get(key);
    if (!entry) {
      cache.set(key, { status: "loading", at: 0 });
      try {
        adopt(key, await lastOf(pid, kind, extra));
      } catch (e) {
        cache.set(key, { status: "failed", error: e.message, at: 0 });
        return refresh();
      }
      entry = cache.get(key);
      if (entry?.status === "loading") cache.delete(key);
      entry = cache.get(key);
    }
    const busy = entry && LIVE.includes(entry.status) && !expired(entry);
    const old = !entry || !entry.at || Date.now() - entry.at > maxAge || entry.status === "failed" || entry.status === "expired" || expired(entry);
    if (!busy && (force || old)) {
      try {
        await ask(w.project, kind, params, key);
      } catch (e) {
        const now = cache.get(key) || {};
        cache.set(key, { ...now, status: "failed", error: e.message });
      }
    }
    refresh();
  }

  let pollTimer = null, polling = false;
  function schedule(ms = 1500) {
    clearTimeout(pollTimer);
    pollTimer = setTimeout(poll, ms);
  }

  async function poll() {
    if (polling || !session) return;
    const ids = [...waiting.keys()].filter((id) => id && !/[^\w-]/.test(id));
    if (!ids.length) return;
    polling = true;
    try {
      const rows = await rest(`pr_requests?id=in.(${ids.join(",")})&select=id,status,progress,error,cancel_requested,created_at,expires_at,started_at,finished_at,params`);
      for (const row of rows) {
        const w = waiting.get(row.id);
        if (!w) continue;
        const now = cache.get(w.key) || {};
        if (row.status === "done") {
          const [full] = await rest(`pr_requests?id=eq.${row.id}&select=result`);
          waiting.delete(row.id);
          cache.set(w.key, { ...now, ...row, result: full?.result ?? null, at: Date.now(), error: null });
          w.done?.(full?.result ?? null);
        } else if (LIVE.includes(row.status) && !expired(row)) {
          cache.set(w.key, { ...now, ...row, result: now.result ?? null });
        } else {
          waiting.delete(row.id);
          const why = row.status === "cancelled" ? "Cancelado." : expired(row) || row.status === "expired" ? "O computador não respondeu em 5 minutos. Ele está ligado, com o acesso remoto ativo?" : row.error || "Não deu certo.";
          cache.set(w.key, { ...now, ...row, status: expired(row) ? "expired" : row.status, error: why, result: now.result ?? null });
          w.fail?.(why, row.status);
        }
      }
      for (const id of ids) if (!rows.some((r) => r.id === id)) waiting.delete(id);
    } catch (e) {
      showError(navigator.onLine ? e.message : "Sem internet. Tentando de novo…");
    }
    polling = false;
    refresh();
    if (waiting.size) schedule(document.hidden ? 6000 : 1500);
  }

  // ---------------- Peças ----------------

  const SEV = { urgente: ["Urgente", "urgentes"], alto: ["Alto", "altos"], medio: ["Médio", "médios"], baixo: ["Baixo", "baixos"] };
  const LEVELS = Object.keys(SEV);
  const sevName = (s) => SEV[s]?.[0] || "Outro";

  function https(url) {
    return typeof url === "string" && /^https:\/\/[^\s<>"']+$/.test(url) ? url : null;
  }

  function extLink(url, label) {
    const safe = https(url);
    if (!safe) return null;
    return el("a", { className: "button-link secondary ext", href: safe, target: "_blank", rel: "noopener noreferrer" }, [el("span", { textContent: label }), icon("external")]);
  }

  // Markdown básico e seguro: parágrafos, títulos, listas, citação, código e links https.
  // Nada vira HTML: cada pedaço é um elemento criado aqui com textContent.
  function inline(text) {
    const out = [];
    const re = /(`[^`\n]+`)|(\*\*[^*\n]+\*\*)|(!?\[[^\]\n]*\]\((?:[^()\s]|\([^()\s]*\))+\))|(https:\/\/[^\s<>()"']+)/g;
    let last = 0, m;
    while ((m = re.exec(text))) {
      if (m.index > last) out.push(document.createTextNode(text.slice(last, m.index)));
      const t = m[0];
      if (m[1]) out.push(el("code", { textContent: t.slice(1, -1) }));
      else if (m[2]) out.push(el("strong", { textContent: t.slice(2, -2) }));
      else if (m[3]) {
        const [, label, url] = t.match(/^!?\[([^\]]*)\]\(((?:[^()\s]|\([^()\s]*\))+)\)$/) || [];
        const img = t.startsWith("!");
        const safe = https(url);
        const shown = img ? `[imagem${label ? `: ${label}` : ""}]` : label || url;
        out.push(safe ? el("a", { href: safe, target: "_blank", rel: "noopener noreferrer nofollow", textContent: shown }) : document.createTextNode(shown));
      } else {
        const url = t.replace(/[.,;:!?]+$/, "");
        out.push(el("a", { href: url, target: "_blank", rel: "noopener noreferrer nofollow", textContent: url }));
        if (url.length < t.length) out.push(document.createTextNode(t.slice(url.length)));
      }
      last = m.index + t.length;
    }
    if (last < text.length) out.push(document.createTextNode(text.slice(last)));
    return out;
  }

  function md(text, max = 20000) {
    const root = el("div", { className: "md" });
    const src = String(text || "").slice(0, max).replace(/\r\n?/g, "\n").replace(/<!--[\s\S]*?-->/g, "");
    const lines = src.split("\n");
    let para = [];
    const flush = () => { if (para.length) root.append(el("p", {}, inline(para.join(" ")))); para = []; };
    const item = /^\s*([-*+]|\d{1,3}[.)])\s+(.*)$/;
    for (let i = 0; i < lines.length;) {
      const line = lines[i];
      const fence = line.match(/^\s*(```|~~~)/);
      if (fence) {
        flush();
        const buf = [];
        i++;
        while (i < lines.length && !lines[i].trim().startsWith(fence[1])) buf.push(lines[i++]);
        i++;
        root.append(el("pre", { className: "md-code", attrs: { tabindex: "0" } }, [el("code", { textContent: buf.join("\n") })]));
        continue;
      }
      if (!line.trim()) { flush(); i++; continue; }
      const h = line.match(/^\s{0,3}#{1,6}\s+(.*?)\s*#*\s*$/);
      if (h) { flush(); root.append(el("p", { className: "md-h" }, inline(h[1]))); i++; continue; }
      if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) { flush(); root.append(el("hr")); i++; continue; }
      if (item.test(line)) {
        flush();
        const ordered = /\d/.test(line.match(item)[1]);
        const list = el(ordered ? "ol" : "ul");
        let m;
        while (i < lines.length && (m = lines[i].match(item))) {
          const box = m[2].match(/^\[([ xX])\]\s+(.*)$/);
          list.append(el("li", {}, box ? [box[1] === " " ? "☐ " : "☑ ", ...inline(box[2])] : inline(m[2])));
          i++;
        }
        root.append(list);
        continue;
      }
      if (/^\s*>/.test(line)) {
        flush();
        const buf = [];
        while (i < lines.length && /^\s*>/.test(lines[i])) buf.push(lines[i++].replace(/^\s*>\s?/, ""));
        root.append(el("blockquote", {}, inline(buf.join(" "))));
        continue;
      }
      para.push(line.trim());
      i++;
    }
    flush();
    if (src.length >= max) root.append(el("p", { className: "muted", textContent: "… (texto cortado)" }));
    return root;
  }

  function ciChip(ci) {
    if (!ci) return null;
    const [label, cls] = { success: ["CI ok", "done"], failure: ["CI falhou", "failed"], running: ["CI rodando", "running"] }[ci.state] || [];
    return label ? chip(label, cls) : null;
  }

  function reviewChip(review) {
    if (!review) return chip("Sem review", "muted-chip");
    if (review.stale) return chip("Desatualizado", "stopped");
    const counts = review.counts || {};
    const parts = LEVELS.filter((l) => counts[l]).map((l) => `${counts[l]} ${counts[l] === 1 ? SEV[l][0].toLowerCase() : SEV[l][1]}`);
    return chip(parts.length ? `Revisado: ${parts.slice(0, 2).join(" · ")}` : "Revisado: sem problemas", "review");
  }

  function topbar(title, sub, onRefresh, busy) {
    const refreshBtn = onRefresh ? el("button", { type: "button", className: "icon-btn" + (busy ? " busy" : ""), disabled: busy, onclick: onRefresh, attrs: { "aria-label": "Atualizar" } }, [icon("refresh")]) : null;
    if (refreshBtn) refreshBtn.dataset.key = "scr:refresh";
    const b = el("button", { type: "button", className: "icon-btn", onclick: back, attrs: { "aria-label": "Voltar" } }, [icon("back")]);
    b.dataset.key = "scr:back";
    return el("div", { className: "topbar" }, [
      b,
      el("div", { className: "top-titles" }, [el("h2", { textContent: title, tabIndex: -1 }), sub ? el("div", { className: "top-sub", textContent: sub }) : null]),
      refreshBtn,
    ]);
  }

  function updated(entry, doing) {
    if (entry && LIVE.includes(entry.status) && !expired(entry)) {
      return el("div", { className: "updated muted loading", textContent: entry.status === "pending" ? doing.pending : doing.running });
    }
    if (entry?.at) return el("div", { className: "updated muted", textContent: `Atualizado ${ago(new Date(entry.at).toISOString())}` });
    return null;
  }

  function failure(entry, retry) {
    if (!entry || !["failed", "expired", "cancelled"].includes(entry.status)) return null;
    return el("div", { className: "err-box stack-sm" }, [
      el("span", { textContent: entry.error || "Não deu certo." }),
      retry ? el("button", { type: "button", className: "secondary", textContent: "Tentar de novo", onclick: retry }) : null,
    ]);
  }

  function offline(w) {
    return w && !w.on ? el("div", { className: "warn-box", textContent: "O computador está offline. Os pedidos esperam até 5 minutos na fila; o que já foi baixado continua aqui." }) : null;
  }

  // ---------------- Cartão do projeto (tela inicial) ----------------

  function links(project) {
    const info = project.pr_info || {};
    const prMeta = info.prs == null ? "ver os abertos" : [`${fmt(info.prs)}`, info.review_requested ? `${fmt(info.review_requested)} ${info.review_requested === 1 ? "pede" : "pedem"} sua revisão` : null].filter(Boolean).join(" · ");
    const t = Array.isArray(info.tasks) ? info.tasks : null;
    const taskMeta = !t ? "ver o quadro" : t[1] ? `${fmt(t[1])} em andamento` : t[0] ? `${fmt(t[0])} a fazer` : t[2] ? `${fmt(t[2])} em revisão` : "nenhuma aberta";
    const row = (key, ic, title, meta, onclick) => {
      const b = el("button", { type: "button", className: "link-row sum-row", onclick }, [
        icon(ic), el("span", { className: "sum-title", textContent: title }), el("span", { className: "sum-meta grow", textContent: meta }), icon("chevron"),
      ]);
      b.dataset.key = key;
      return b;
    };
    return el("div", { className: "sum-links" }, [
      row(`sum:prs:${project.id}`, "pr", "PRs abertos", prMeta, () => go({ name: "prs", pid: project.id })),
      row(`sum:tasks:${project.id}`, "tasks", "Tarefas", taskMeta, () => go({ name: "tasks", pid: project.id, col: t && !t[1] && t[0] ? 0 : 1 })),
    ]);
  }

  // ---------------- Lista de PRs ----------------

  const FILTERS = [["todos", "Todos"], ["revisao", "Pedem minha revisão"], ["meus", "Meus"], ["ci", "CI falhando"]];
  const pass = (f, p) => f === "revisao" ? p.review_requested : f === "meus" ? p.mine : f === "ci" ? p.ci?.state === "failure" : true;

  function listScreen(w) {
    const pid = route.pid;
    const key = `list:${pid}`;
    const entry = cache.get(key);
    const data = entry?.result;
    const pulls = data?.pulls || [];
    const busy = entry && (entry.status === "loading" || (LIVE.includes(entry.status) && !expired(entry)));
    const nodes = [topbar("PRs abertos", [w.project.name, data?.repository].filter(Boolean).join(" · "), () => load(pid, "list", key, {}, "", true), busy)];
    const body = el("div", { className: "screen-body stack" });
    nodes.push(body);
    body.append(...[offline(w)].filter(Boolean));
    const f = filters.get(pid) || "todos";
    const chips = el("div", { className: "chips", attrs: { role: "group", "aria-label": "Filtrar PRs" } }, FILTERS.map(([id, label]) => {
      const n = pulls.filter((p) => pass(id, p)).length;
      const b = el("button", { type: "button", className: "chip-btn" + (f === id ? " on" : ""), attrs: { "aria-pressed": String(f === id) }, onclick: () => { filters.set(pid, id); refresh(true); } },
        [el("span", { textContent: label }), data ? el("span", { className: "count", textContent: fmt(n) }) : null]);
      b.dataset.key = `filter:${id}`;
      return b;
    }));
    body.append(chips);
    const up = updated(entry, { pending: "Esperando o computador…", running: "Buscando os PRs no computador…" });
    if (up) body.append(up);
    const fail = failure(entry, () => load(pid, "list", key, {}, "", true));
    if (fail) body.append(fail);
    if (!data) {
      if (!fail) body.append(el("p", { className: "muted loading pad-y", textContent: "Buscando os PRs abertos no computador…" }));
      return nodes;
    }
    if ((f === "revisao" || f === "meus") && !data.login_known)
      body.append(el("p", { className: "hint", textContent: "O computador não sabe qual é a sua conta no GitHub/GitLab (conecte em IA e integrações). Por isso este filtro fica vazio." }));
    const shown = pulls.filter((p) => pass(f, p));
    if (!pulls.length) body.append(empty("Nenhum PR aberto neste projeto", "Quando alguém abrir um PR, ele aparece aqui. Toque em Atualizar para buscar de novo."));
    else if (!shown.length) body.append(empty("Nenhum PR neste filtro", "Escolha outro filtro acima."));
    body.append(el("ul", { className: "pr-list", attrs: { role: "list" } }, shown.map((p) => {
      const b = el("button", { type: "button", className: "pr-card", onclick: () => go({ name: "pr", pid, number: p.number, tab: "resumo" }) }, [
        el("div", { className: "pr-title" }, [el("span", { className: "num", textContent: `#${p.number}` }), el("span", { className: "clamp2", textContent: p.title })]),
        el("div", { className: "pr-sub" }, [el("span", { className: "ellipsis", textContent: p.author }), el("span", { className: "branch ellipsis", textContent: `${p.head} → ${p.base}` })]),
        el("div", { className: "pr-chips" }, [
          p.draft ? chip("Rascunho", "muted-chip") : null,
          ciChip(p.ci),
          reviewChip(p.review),
          p.review_requested ? chip("Pede sua revisão", "review") : null,
          p.additions != null ? statNode(p.additions, p.deletions ?? 0) : null,
        ]),
      ]);
      b.dataset.key = `pr:${p.number}`;
      return el("li", {}, [b]);
    })));
    if (data.total > pulls.length) body.append(el("p", { className: "hint", textContent: `Mostrando ${fmt(pulls.length)} de ${fmt(data.total)} PRs abertos.` }));
    return nodes;
  }

  // ---------------- Tela do PR ----------------

  function detailKey(r = route) { return `detail:${r.pid}:${r.number}`; }
  function loadDetail(force) {
    return load(route.pid, "detail", detailKey(), { number: route.number }, `&params->>number=eq.${route.number}`, force);
  }

  function prScreen(w) {
    const { pid, number, tab } = route;
    const entry = cache.get(detailKey());
    const d = entry?.result;
    const fromList = cache.get(`list:${pid}`)?.result?.pulls?.find((p) => p.number === number);
    const pull = d?.pull || fromList;
    const busy = entry && (entry.status === "loading" || (LIVE.includes(entry.status) && !expired(entry)));
    const nodes = [topbar(`PR #${number}`, d?.repository || w.project.name, () => loadDetail(true), busy)];
    const body = el("div", { className: "screen-body stack" });
    nodes.push(body);
    body.append(...[offline(w)].filter(Boolean));
    if (pull) {
      body.append(el("div", { className: "pr-head" }, [
        el("h3", { className: "pr-h", textContent: pull.title }),
        el("div", { className: "muted pr-meta" }, [el("span", { textContent: pull.author }), el("span", { className: "branch", textContent: ` · ${pull.head} → ${pull.base}` })]),
        el("div", { className: "pr-chips" }, [
          chip(pull.draft ? "Rascunho" : "Aberto", pull.draft ? "muted-chip" : "done"),
          ciChip(d ? d.ci : pull.ci),
          d ? el("span", { className: "muted small-t", textContent: plural(d.files_total, "arquivo", "arquivos") }) : null,
          pull.additions != null ? statNode(pull.additions, pull.deletions ?? 0) : null,
        ]),
        extLink(pull.url, d?.forge === "GitLab" ? "Abrir no GitLab" : "Abrir no GitHub"),
      ]));
    }
    const up = updated(entry, { pending: "Esperando o computador…", running: "Abrindo o PR no computador…" });
    if (up) body.append(up);
    const fail = failure(entry, () => loadDetail(true));
    if (fail) body.append(fail);
    if (!d) {
      if (!fail) body.append(el("p", { className: "muted loading pad-y", textContent: "Abrindo o PR no computador…" }));
      return nodes;
    }
    body.append(...fixBlock(w, d));
    const counts = d.review?.findings?.length;
    const tabs = el("div", { className: "tabs", attrs: { role: "tablist", "aria-label": "Partes do PR" } }, TABS.map((t) => {
      const label = { resumo: "Resumo", arquivos: `Arquivos (${fmt(d.files_total)})`, review: counts != null ? `Review (${fmt(counts)})` : "Review" }[t];
      const b = el("button", { type: "button", className: "tab" + (t === tab ? " on" : ""), textContent: label, attrs: { role: "tab", "aria-selected": String(t === tab) }, onclick: () => swap({ ...route, tab: t }) });
      b.dataset.key = `tab:${t}`;
      return b;
    }));
    body.append(tabs);
    const panel = el("div", { className: "tab-panel stack", attrs: { role: "tabpanel" } });
    body.append(panel);
    if (tab === "resumo") panel.append(...summaryTab(d));
    else if (tab === "arquivos") panel.append(filesTab(w, d));
    else panel.append(...reviewTab(w, d));
    // A decisão sobre a correção fica presa ao pé da tela enquanto se lê o PR.
    const bar = fixBar(w, d);
    if (bar) body.append(bar);
    return nodes;
  }

  function summaryTab(d) {
    const out = [];
    if (d.ci) {
      const word = { success: "passou", failure: "falhou", running: "está rodando" }[d.ci.state] || "sem resultado";
      out.push(el("div", { className: `ci-line ${d.ci.state}` }, [el("span", { className: "grow", textContent: `CI ${d.ci.name ? `(${d.ci.name}) ` : ""}${word}` }), extLink(d.ci.url, "Ver")]));
    } else out.push(el("div", { className: "muted", textContent: "Nenhuma execução de CI encontrada para esta branch." }));
    const text = d.pull.body?.trim();
    out.push(el("div", { className: "label", textContent: "Descrição" }));
    out.push(text ? md(text) : el("p", { className: "muted", textContent: "O autor não escreveu descrição." }));
    return out;
  }

  function filesTab(w, d) {
    const files = d.files || [];
    if (!files.length) return el("p", { className: "muted", textContent: "Nenhum arquivo alterado." });
    const list = el("ul", { className: "file-list in-card", attrs: { role: "list" } }, files.map((f) => {
      const [letter, name, cls] = codeOf(f.code);
      const cut = f.path.lastIndexOf("/");
      const b = el("button", { type: "button", className: "file-row", attrs: { "aria-haspopup": "dialog" }, onclick: () => openDiff(w, d, f) }, [
        el("span", { className: `code ${cls}`, textContent: letter, title: name, attrs: { "aria-label": name } }),
        el("span", { className: "file-name" }, [
          el("span", { className: "base", textContent: f.path.slice(cut + 1) }),
          el("span", { className: "dir", textContent: cut > 0 ? f.path.slice(0, cut) : "pasta raiz" }),
        ]),
        statNode(f.add ?? 0, f.del ?? 0),
        icon("chevron"),
      ]);
      b.dataset.key = `file:${f.path}`;
      return el("li", {}, [b]);
    }));
    return el("div", { className: "stack" }, [list, d.files_total > files.length ? el("p", { className: "hint", textContent: `Mostrando ${fmt(files.length)} de ${fmt(d.files_total)} arquivos.` }) : null]);
  }

  // O diff de um arquivo, buscado só quando aberto, na mesma folha dos diffs da IA.
  function openDiff(w, d, f, line = null) {
    const pid = route.pid, number = route.number;
    const key = `diff:${pid}:${number}:${d.pull.head_sha}:${f.path}`;
    const fetchIt = (force) => {
      const e = cache.get(key);
      if (!force && e && e.status !== "failed" && e.status !== "expired") return;
      ask(w.project, "diff", { number, path: f.path }, key).catch((err) => cache.set(key, { status: "failed", error: err.message })).finally(refreshSheet);
    };
    fetchIt(false);
    const cut = f.path.lastIndexOf("/");
    openSheet(() => {
      const e = cache.get(key);
      let body;
      if (e?.status === "done" && e.result) {
        const patch = e.result.patch || "";
        body = el("div", {}, [
          el("div", { className: "diff-tools" }, [line ? el("span", { className: "muted grow", textContent: `Achado na linha ${line}` }) : null, wrapToggle(refreshSheet)]),
          patch ? diffView(patch.split("\n")) : el("p", { className: "muted pad", textContent: "Sem diff para este arquivo (binário, grande demais ou só renomeado)." }),
          e.result.truncated ? el("p", { className: "hint pad", textContent: "Diff cortado por tamanho: veja o resto no computador." }) : null,
        ]);
      } else if (e && ["failed", "expired", "cancelled"].includes(e.status)) {
        body = el("div", { className: "pad stack" }, [
          el("p", { className: "error-text", textContent: `Não consegui baixar o diff: ${e.error || "erro"}` }),
          el("button", { type: "button", className: "secondary", textContent: "Tentar de novo", onclick: () => { fetchIt(true); refreshSheet(); } }),
        ]);
      } else body = el("p", { className: "muted pad loading", textContent: e?.status === "running" ? "Baixando o diff no computador…" : "Pedindo o diff ao computador…" });
      return { title: f.path.slice(cut + 1), subtitle: [codeOf(f.code)[1], cut > 0 ? f.path.slice(0, cut) : null, `+${fmt(f.add ?? 0)} −${fmt(f.del ?? 0)}`].filter(Boolean).join(" · "), tall: true, body };
    }, { opener: `file:${f.path}`, tall: true });
  }

  // ---------------- Aba Review ----------------

  const selKey = () => `${route.pid}:${route.number}`;
  const selected = () => selection.get(selKey()) || new Set();

  function liveReview() {
    const e = cache.get(`review:${route.pid}`);
    return e && LIVE.includes(e.status) && !expired(e) ? e : null;
  }

  function startReview(w, d, button) {
    act(async () => {
      await ask(w.project, "review", { number: route.number }, `review:${route.pid}`, (result) => {
        const det = cache.get(detailKey());
        if (det?.result && result?.review) det.result.review = result.review;
        selection.delete(selKey());
        const list = cache.get(`list:${route.pid}`);
        if (list) list.at = 0; // os selos da lista mudaram
        toast("Code review pronto");
        try { navigator.vibrate?.(150); } catch {}
      }, (why, status) => { if (status !== "cancelled") toast("O code review não terminou"); });
    }, { button, ok: "Code review pedido ao computador" });
  }

  function cancelReview(e, button) {
    act(async () => {
      const done = await rest(`pr_requests?id=eq.${e.id}&status=eq.pending`, "PATCH", { status: "cancelled" });
      if (!done.length) await rest(`pr_requests?id=eq.${e.id}&status=eq.running`, "PATCH", { cancel_requested: true });
      cache.set(`review:${route.pid}`, { ...e, cancel_requested: true });
      schedule(300);
    }, { button, ok: "Cancelamento pedido" });
  }

  function progressBlock(e) {
    const stage = e.status === "pending" ? "Esperando o computador pegar o pedido…" : e.progress || "Começando…";
    const part = (e.progress || "").match(/parte (\d+) de (\d+)/);
    const bar = el("progress", { className: "bar", max: part ? +part[2] + 1 : 1, attrs: { "aria-label": "Andamento do code review" } });
    if (part) bar.value = +part[1] - 0.5;
    else if (/Organizando/.test(stage)) { bar.max = 1; bar.value = 0.95; }
    const since = e.started_at || e.created_at;
    const box = el("div", { className: "review-live stack", attrs: { "aria-live": "polite" } }, [
      el("div", { className: "row" }, [chip(e.status === "pending" ? "Na fila" : "Revisando", "running"), el("span", { className: "grow" }), since ? clock(since) : null]),
      bar,
      el("div", { className: "now", textContent: stage }),
      el("button", { type: "button", className: "danger", textContent: e.cancel_requested ? "Cancelando…" : "Cancelar", disabled: !!e.cancel_requested, onclick: (ev) => cancelReview(e, ev.currentTarget) }),
    ]);
    return box;
  }

  function reviewTab(w, d) {
    const out = [];
    const live = liveReview();
    const mine = live && Number(live.params?.number) === route.number;
    const last = cache.get(`review:${route.pid}`);
    if (mine) {
      out.push(progressBlock(live));
      out.push(el("p", { className: "hint", textContent: "Roda no computador, com a IA configurada lá. Pode fechar o app: o resultado fica guardado." }));
      return out;
    }
    const other = live && !mine ? el("div", { className: "warn-box", textContent: `Outro code review está em andamento neste projeto (PR #${live.params?.number}). Espere ele terminar.` }) : null;
    const desk = d.running ? el("div", { className: "warn-box", textContent: "O code review deste PR está rodando no computador. Atualize daqui a pouco." }) : null;
    const lastFail = last && Number(last.params?.number) === route.number && ["failed", "expired"].includes(last.status) ? el("div", { className: "err-box", textContent: last.error || "O code review não terminou." }) : null;
    const runBtn = (label, cls) => {
      const b = el("button", { type: "button", className: `${cls} big`, disabled: !w.on || !!live || d.running, onclick: (e) => startReview(w, d, e.currentTarget) }, [icon("spark"), el("span", { textContent: label })]);
      b.dataset.key = "review:run";
      return b;
    };
    const r = d.review;
    if (!r) {
      out.push(other, desk, lastFail);
      out.push(el("div", { className: "empty-review stack" }, [
        el("b", { textContent: "Este PR ainda não foi revisado." }),
        el("p", { className: "muted", textContent: "O computador lê o diff com a IA e separa os problemas em Urgente, Alto, Médio e Baixo. Você escolhe o que vira tarefa ou comentário." }),
        d.using ? el("p", { className: "muted", textContent: `Usando ${d.using}.` }) : null,
        runBtn("Fazer code review", "primary"),
        !w.on ? el("p", { className: "hint", textContent: "O computador precisa estar online." }) : null,
      ]));
      return out.filter(Boolean);
    }
    if (r.head_sha && d.pull.head_sha && r.head_sha !== d.pull.head_sha) {
      out.push(el("div", { className: "warn-box stack-sm" }, [
        el("span", { textContent: "O PR recebeu commits depois deste review: os achados podem estar velhos." }),
        runBtn("Revisar de novo", "secondary"),
      ]));
    }
    out.push(other, desk, lastFail);
    const findings = r.findings || [];
    const hidden = hiddenLevels.get(selKey()) || new Set();
    out.push(el("div", { className: "sev-grid", attrs: { role: "group", "aria-label": "Filtrar por nível" } }, LEVELS.map((l) => {
      const n = findings.filter((f) => f.severity === l).length;
      const b = el("button", { type: "button", className: `sev-card ${l}` + (hidden.has(l) ? " off" : "") + (n ? "" : " zero"), attrs: { "aria-pressed": String(!hidden.has(l)), "aria-label": `${SEV[l][0]}: ${n}. ${hidden.has(l) ? "Oculto" : "Visível"}` }, onclick: () => {
        const next = new Set(hidden);
        if (!next.delete(l)) next.add(l);
        hiddenLevels.set(selKey(), next);
        refresh(true);
      } }, [el("b", { textContent: fmt(n) }), el("span", { textContent: SEV[l][0] })]);
      b.dataset.key = `sev:${l}`;
      return b;
    })));
    if (r.summary) {
      const long = r.summary.length > 280 || r.summary.split("\n").length > 4;
      out.push(el("div", { className: "summary-box" }, [
        el("div", { className: "label", textContent: "Parecer" }),
        el("div", { className: "summary" + (long ? " clamp4" : ""), textContent: r.summary }),
        long ? el("button", { type: "button", className: "link-btn", textContent: "Ler tudo", onclick: () => textSheet(() => ({ title: "Parecer do code review", text: r.summary }), null) }) : null,
      ]));
    }
    out.push(el("div", { className: "muted small-t", textContent: [r.provider, r.model, r.created_at ? ago(new Date(r.created_at * 1000).toISOString()) : null].filter(Boolean).join(" · ") }));
    if (r.unparsed?.length) out.push(el("div", { className: "warn-box", textContent: "Parte da resposta da IA veio fora do formato e não virou achado. Veja no computador." }));
    if (!findings.length) {
      out.push(empty("Nenhum problema encontrado", "A IA não apontou nada neste PR."));
      return out.filter(Boolean);
    }
    const shown = findings.filter((f) => !hidden.has(f.severity));
    const sel = selected();
    const allOn = shown.length > 0 && shown.every((f) => sel.has(f.index));
    const selAll = el("button", { type: "button", className: "link-btn", textContent: allOn ? "Limpar seleção" : `Selecionar visíveis (${fmt(shown.length)})`, disabled: !shown.length, onclick: () => {
      const next = new Set(sel);
      for (const f of shown) allOn ? next.delete(f.index) : next.add(f.index);
      selection.set(selKey(), next);
      refresh(true);
    } });
    selAll.dataset.key = "sel:all";
    out.push(el("div", { className: "row between" }, [el("span", { className: "muted", textContent: plural(shown.length, "achado", "achados") + (hidden.size ? " visíveis" : "") }), selAll]));
    if (!shown.length) out.push(el("p", { className: "muted", textContent: "Todos os níveis estão ocultos. Toque nos contadores acima para mostrar." }));
    out.push(el("ul", { className: "finding-list" + (sel.size ? " with-bar" : ""), attrs: { role: "list" } }, shown.map((f) => findingRow(w, d, f, sel))));
    out.push(el("button", { type: "button", className: "link-btn", textContent: "Fazer o review de novo", disabled: !w.on || !!live || d.running, onclick: (e) => startReview(w, d, e.currentTarget) }));
    if (sel.size && !fixBar(w, d)) out.push(actionBar(w, d, findings.filter((f) => sel.has(f.index))));
    return out.filter(Boolean);
  }

  function marks(f) {
    return [f.task_id ? chip("Tarefa criada", "done") : null, f.commented_at ? chip("Comentado", "review") : null];
  }

  function findingRow(w, d, f, sel) {
    const box = el("input", { type: "checkbox", checked: sel.has(f.index), attrs: { "aria-label": `Selecionar: ${f.title || "achado"}` } });
    box.dataset.key = `chk:${f.index}`;
    box.onchange = () => {
      const next = new Set(selected());
      box.checked ? next.add(f.index) : next.delete(f.index);
      selection.set(selKey(), next);
      refresh(true);
    };
    const place = f.file ? `${f.file}${f.line != null ? `:${f.line}` : ""}` : "";
    const open = el("button", { type: "button", className: "finding-body", attrs: { "aria-haspopup": "dialog" }, onclick: () => findingSheet(w, d, f) }, [
      el("span", { className: "f-title clamp2", textContent: f.title || f.description || "Achado" }),
      place ? el("span", { className: "f-place", textContent: place }) : null,
      el("span", { className: "f-marks" }, [el("span", { className: `sev-tag ${f.severity}`, textContent: sevName(f.severity) }), ...marks(f)]),
    ]);
    open.dataset.key = `finding:${f.index}`;
    return el("li", { className: `finding-row ${f.severity}` + (sel.has(f.index) ? " picked" : "") }, [el("label", { className: "f-check" }, [box]), open]);
  }

  function findingSheet(w, d, f) {
    const file = (d.files || []).find((x) => x.path === f.file);
    openSheet(() => {
      const now = cache.get(detailKey())?.result?.review?.findings?.find((x) => x.index === f.index) || f;
      const isSel = selected().has(f.index);
      return {
        title: now.title || "Achado",
        subtitle: [sevName(now.severity), now.file ? `${now.file}${now.line != null ? `:${now.line}` : ""}` : null].filter(Boolean).join(" · "),
        tall: true,
        body: el("div", { className: "pad stack" }, [
          el("div", { className: "f-marks" }, [el("span", { className: `sev-tag ${now.severity}`, textContent: sevName(now.severity) }), ...marks(now)]),
          now.description ? md(now.description, 8000) : null,
          now.suggestion ? el("div", { className: "label", textContent: "Sugestão" }) : null,
          now.suggestion ? md(now.suggestion, 8000) : null,
        ]),
        footer: el("div", { className: "row actions" }, [
          file ? el("button", { type: "button", className: "secondary", textContent: "Ver no diff", onclick: () => openDiff(w, d, file, now.line) }) : null,
          el("button", { type: "button", className: isSel ? "secondary" : "primary", textContent: isSel ? "Tirar da seleção" : "Selecionar", onclick: () => {
            const next = new Set(selected());
            isSel ? next.delete(f.index) : next.add(f.index);
            selection.set(selKey(), next);
            refresh(true);
            closeSheet();
          } }),
        ]),
      };
    }, { opener: `finding:${f.index}`, tall: true });
  }

  function actionBar(w, d, chosen) {
    const fresh = chosen.filter((f) => !f.task_id);
    const tasksBtn = el("button", { type: "button", className: "secondary", disabled: !w.on || !fresh.length, onclick: (e) => createTasks(w, d, fresh, e.currentTarget) }, [el("span", { textContent: fresh.length ? `Criar ${fresh.length === 1 ? "tarefa" : "tarefas"}` : "Já são tarefas" })]);
    tasksBtn.dataset.key = "bar:tasks";
    const commentBtn = el("button", { type: "button", className: "primary", disabled: !w.on, onclick: () => commentSheet(w, d, chosen) }, [el("span", { textContent: "Comentar no PR" })]);
    commentBtn.dataset.key = "bar:comment";
    return el("div", { className: "action-bar", attrs: { role: "region", "aria-label": "Ações com os achados escolhidos" } }, [
      el("div", { className: "bar-count", textContent: plural(chosen.length, "selecionado", "selecionados") }),
      el("div", { className: "row actions" }, [tasksBtn, commentBtn]),
    ]);
  }

  function createTasks(w, d, fresh, button) {
    const number = route.number, pid = route.pid;
    act(async () => {
      await ask(w.project, "tasks", { number, indexes: fresh.map((f) => f.index) }, `tasks-make:${pid}:${number}`, (result) => {
        const det = cache.get(`detail:${pid}:${number}`);
        for (const t of result?.tasks || []) {
          const f = det?.result?.review?.findings?.find((x) => x.index === t.index);
          if (f) f.task_id = t.task_id;
        }
        selection.delete(`${pid}:${number}`);
        const n = result?.created ?? 0;
        toast(n ? `${n === 1 ? "1 tarefa criada" : `${n} tarefas criadas`} em “A fazer”` : "Esses achados já tinham tarefa");
        cache.delete(`tasks:${pid}`);
      }, (why) => showError(`Não criei as tarefas: ${why}`));
    }, { button, ok: "Pedindo ao computador para criar as tarefas…" });
  }

  // ---------------- Folha "Comentar no PR" ----------------

  function commentText(findings) {
    const n = findings.length;
    let out = `### Code review: ${n} ${n === 1 ? "apontamento" : "apontamentos"}\n`;
    const groups = [...LEVELS.map((l) => [SEV[l][0], findings.filter((f) => f.severity === l)]), ["Outros", findings.filter((f) => !SEV[f.severity])]];
    for (const [label, g] of groups) {
      if (!g.length) continue;
      out += `\n#### ${label} (${g.length})\n`;
      for (const f of g) out += "\n" + (f.md || `**${f.title}**\n\n${f.description || ""}\n`);
    }
    return out + "\n---\n_Comentário gerado a partir do code review feito com IA no SheepDesk. Confira antes de aplicar._\n";
  }

  function commentSheet(w, d, chosen) {
    const max = d.comment_max || 60000;
    const pid = route.pid, number = route.number;
    const already = chosen.filter((f) => f.commented_at);
    const s = { step: "edit", repeat: false, error: "", url: null, posted: 0 };
    const area = el("textarea", { rows: 12, maxLength: max, className: "comment-area", value: commentText(chosen), attrs: { "aria-label": "Texto do comentário (pode editar)", spellcheck: "false" } });
    const counter = el("div", { className: "counter muted", attrs: { "aria-live": "polite" } });
    const count = () => {
      const n = [...area.value.trim()].length;
      counter.textContent = `${fmt(n)} de ${fmt(max)} caracteres`;
      counter.classList.toggle("over", n > max || n === 0);
    };
    area.oninput = count;
    count();
    const mic = micButton(area);
    // Mudança de passo: redesenha mesmo com o campo em foco (ele perde o foco de propósito).
    const redraw = () => { area.blur(); if (sheet) renderSheet(true); };
    const repeatBox = el("input", { type: "checkbox" });
    repeatBox.onchange = () => { s.repeat = repeatBox.checked; s.error = ""; redraw(); };

    function post(button) {
      const body = area.value.trim();
      s.step = "sending";
      s.error = "";
      stopDictating();
      redraw();
      ask(w.project, "comment", { number, indexes: chosen.map((f) => f.index), body, repeat: s.repeat }, `comment:${pid}:${number}`, (result) => {
        const det = cache.get(`detail:${pid}:${number}`);
        for (const i of result?.commented || []) {
          const f = det?.result?.review?.findings?.find((x) => x.index === i);
          if (f) f.commented_at = result.at || Math.floor(Date.now() / 1000);
        }
        selection.delete(`${pid}:${number}`);
        s.step = "done";
        s.url = https(result?.url);
        s.posted = (result?.commented || []).length;
        toast("Comentário postado no PR");
        redraw();
      }, (why) => {
        s.step = "edit";
        s.error = why;
        redraw();
      }).catch((e) => {
        s.step = "edit";
        s.error = e.message;
        redraw();
      });
      void button;
    }

    openSheet(() => {
      const target = d.target || `PR #${number}`;
      if (s.step === "done") {
        return {
          title: "Comentário postado",
          subtitle: target,
          body: el("div", { className: "pad stack" }, [
            el("p", { className: "sheet-text-plain", textContent: `Postado com o seu nome. ${s.posted === 1 ? "O achado ficou marcado como comentado." : `Os ${s.posted} achados ficaram marcados como comentados.`}` }),
            s.url ? el("a", { className: "button-link primary", href: s.url, target: "_blank", rel: "noopener noreferrer" }, [el("span", { textContent: "Abrir o comentário" }), icon("external")]) : el("p", { className: "muted", textContent: "O GitHub/GitLab não informou o endereço do comentário; ele está no fim da conversa do PR." }),
          ]),
          footer: el("div", { className: "row actions" }, [el("button", { type: "button", className: "secondary", textContent: "Fechar", onclick: closeSheet })]),
        };
      }
      const sending = s.step === "sending";
      const n = [...area.value.trim()].length;
      const blocked = !n || n > max || (already.length && !s.repeat);
      area.disabled = sending;
      const body = el("div", { className: "pad stack" }, [
        el("div", { className: "dest" }, [
          el("span", { className: "label", textContent: "Vai para" }),
          el("b", { textContent: target }),
          el("span", { className: "muted", textContent: "Visível para quem vê o PR. Sai com o seu nome, como se você postasse do computador." }),
        ]),
        already.length ? el("label", { className: "check warn-box" }, [repeatBox, el("span", { textContent: `${already.length === 1 ? "1 achado escolhido já foi comentado" : `${already.length} achados escolhidos já foram comentados`} neste PR. Comentar de novo mesmo assim.` })]) : null,
        el("p", { className: "hint", textContent: "O texto veio da IA lendo o código do PR: revise e edite antes de postar. Menções (@) da IA não notificam ninguém." }),
        el("div", { className: "label", textContent: "Prévia do comentário (pode editar)" }),
        area,
        el("div", { className: "row between" }, [counter, mic]),
        s.error ? el("div", { className: "err-box", attrs: { role: "alert" }, textContent: s.error }) : null,
      ]);
      let footer;
      if (s.step === "confirm" || sending) {
        footer = el("div", { className: "stack-sm" }, [
          el("p", { className: "confirm-q", textContent: `Postar agora, com o seu nome, no ${target}?` }),
          el("div", { className: "row actions" }, [
            el("button", { type: "button", className: "secondary", textContent: "Voltar", disabled: sending, onclick: () => { s.step = "edit"; redraw(); } }),
            el("button", { type: "button", className: "primary" + (sending ? " busy" : ""), disabled: sending, attrs: sending ? { "aria-busy": "true" } : {}, onclick: (e) => post(e.currentTarget) }, [el("span", { textContent: sending ? "Postando…" : "Postar comentário" })]),
          ]),
        ]);
      } else {
        footer = el("div", { className: "row actions" }, [
          el("button", { type: "button", className: "secondary", textContent: "Cancelar", onclick: closeSheet }),
          el("button", { type: "button", className: "primary", disabled: blocked || !where(pid)?.on, onclick: () => { s.step = "confirm"; s.error = ""; redraw(); } }, [el("span", { textContent: "Comentar no PR" })]),
        ]);
      }
      return { title: "Comentar no PR", subtitle: plural(chosen.length, "achado", "achados"), tall: true, body, footer };
    }, { opener: "bar:comment" });
  }

  // ---------------- Tarefas do projeto (só leitura) ----------------

  function dueInfo(due) {
    if (!due) return null;
    const day = Date.parse(`${due}T23:59:59`);
    if (Number.isNaN(day)) return null;
    const late = day < Date.now();
    const label = new Date(`${due}T12:00:00`).toLocaleDateString("pt-BR", { day: "2-digit", month: "2-digit" });
    return { late, text: late ? `Venceu ${label}` : `Vence ${label}` };
  }

  function spent(t, data) {
    let secs = t.seconds || 0;
    if (t.running_since) secs += Math.max(0, (data.now || 0) - t.running_since) + Math.floor((Date.now() - (cache.get(`tasks:${route.pid}`)?.at || Date.now())) / 1000);
    const h = Math.floor(secs / 3600), m = Math.floor((secs % 3600) / 60);
    return h ? `${h} h ${String(m).padStart(2, "0")} min` : `${m} min`;
  }

  function taskChips(t) {
    const due = dueInfo(t.due_date);
    return [
      t.priority ? el("span", { className: `sev-tag ${t.priority}`, textContent: sevName(t.priority) }) : null,
      due ? chip(due.text, due.late ? "failed" : "muted-chip") : null,
      t.running_since ? el("span", { className: "running-tag" }, [el("i", { className: "pulse", attrs: { "aria-hidden": "true" } }), el("span", { textContent: "Cronômetro rodando" })]) : null,
      t.pr ? chip(`PR #${t.pr.number}`, "review") : null,
      t.origin === "celular" ? chip("Criada pelo celular", "muted-chip") : null,
    ];
  }

  function tasksScreen(w) {
    const pid = route.pid;
    const key = `tasks:${pid}`;
    const entry = cache.get(key);
    const data = entry?.result;
    const busy = entry && (entry.status === "loading" || (LIVE.includes(entry.status) && !expired(entry)));
    const nodes = [topbar("Tarefas", w.project.name, () => load(pid, "project_tasks", key, {}, "", true), busy)];
    const body = el("div", { className: "screen-body stack" });
    nodes.push(body);
    body.append(...[offline(w)].filter(Boolean));
    const counts = data?.counts || [];
    body.append(el("div", { className: "segmented", attrs: { role: "tablist", "aria-label": "Colunas do quadro" } }, COL_NAMES.map((name, i) => {
      const b = el("button", { type: "button", className: "seg" + (i === route.col ? " on" : ""), attrs: { role: "tab", "aria-selected": String(i === route.col) }, onclick: () => swap({ ...route, col: i }) },
        [el("span", { className: "seg-name", textContent: name }), el("span", { className: "seg-count", textContent: data ? fmt(counts[i] || 0) : "–" })]);
      b.dataset.key = `col:${i}`;
      return b;
    })));
    const up = updated(entry, { pending: "Esperando o computador…", running: "Lendo as tarefas no computador…" });
    if (up) body.append(up);
    const fail = failure(entry, () => load(pid, "project_tasks", key, {}, "", true));
    if (fail) body.append(fail);
    if (!data) {
      if (!fail) body.append(el("p", { className: "muted loading pad-y", textContent: "Lendo as tarefas no computador…" }));
      return nodes;
    }
    const writable = !!w.project.tasks_enabled;
    const op = opBanner(pid);
    if (op) body.append(op);
    const list = data.columns?.[route.col] || [];
    if (!list.length) body.append(empty(COL_EMPTY[route.col], writable ? "Toque em Nova tarefa para criar uma aqui." : "As tarefas são criadas e movidas no SheepDesk do computador (ou a partir dos achados de um code review)."));
    body.append(el("ul", { className: "task-list" + (writable ? " with-fab" : ""), attrs: { role: "list" } }, list.map((t) => {
      const b = el("button", { type: "button", className: "task-card" + (t.priority ? ` ${t.priority}` : ""), attrs: { "aria-haspopup": "dialog" }, onclick: () => taskSheet(w, t, data) }, [
        el("span", { className: "t-title clamp2", textContent: t.title }),
        el("span", { className: "f-marks" }, taskChips(t)),
      ]);
      b.dataset.key = `task:${t.id}`;
      if (!writable) return el("li", {}, [b]);
      const move = el("button", { type: "button", className: "icon-btn move-btn", disabled: !w.on || taskOps.get(pid)?.status === "sending", attrs: { "aria-label": `Mover: ${t.title}`, "aria-haspopup": "dialog" }, onclick: () => moveSheet(w, t, route.col) }, [icon("move")]);
      move.dataset.key = `move:${t.id}`;
      return el("li", { className: "task-row" }, [b, move]);
    })));
    if ((counts[route.col] || 0) > list.length) body.append(el("p", { className: "hint", textContent: `Mostrando ${fmt(list.length)} de ${fmt(counts[route.col])}.` }));
    if (writable) {
      body.append(el("p", { className: "hint", textContent: "Criar e mover daqui; editar e apagar continuam no computador." }));
      const fab = el("button", { type: "button", className: "fab primary", disabled: !w.on, attrs: { "aria-haspopup": "dialog" }, onclick: () => newTaskSheet(w) }, [icon("plus"), el("span", { textContent: "Nova tarefa" })]);
      fab.dataset.key = "task:new";
      nodes.push(fab);
    } else body.append(el("p", { className: "hint", textContent: "Só leitura. Para criar e mover daqui, marque “Criar e mover tarefas pelo celular” neste projeto no computador." }));
    return nodes;
  }

  function taskSheet(w, t, data) {
    const col = route.col;
    const writable = !!w.project.tasks_enabled;
    openSheet(() => ({
      title: t.title,
      subtitle: COL_NAMES[route.col],
      tall: true,
      body: el("div", { className: "pad stack" }, [
        el("div", { className: "f-marks" }, taskChips(t)),
        el("div", { className: "kv" }, [el("span", { className: "label", textContent: "Tempo registrado" }), el("span", { textContent: spent(t, data) + (t.running_since ? " (rodando agora)" : "") })]),
        t.due_date ? el("div", { className: "kv" }, [el("span", { className: "label", textContent: "Prazo" }), el("span", { textContent: new Date(`${t.due_date}T12:00:00`).toLocaleDateString("pt-BR") })]) : null,
        t.branch ? el("div", { className: "kv" }, [el("span", { className: "label", textContent: "Branch" }), el("span", { className: "mono-t", textContent: t.branch })]) : null,
        el("div", { className: "label", textContent: "Notas" }),
        t.notes?.trim() ? el("div", { className: "notes", textContent: t.notes }) : el("p", { className: "muted", textContent: "Sem notas." }),
        t.pr ? extLink(t.pr.url, `Abrir o PR #${t.pr.number}`) : null,
      ]),
      footer: writable ? el("div", { className: "row actions" }, [
        el("button", { type: "button", className: "secondary", disabled: !w.on, onclick: () => { closeSheet(); setTimeout(() => moveSheet(w, t, col), 60); } }, [icon("move"), el("span", { textContent: "Mover para…" })]),
        col !== 3 ? el("button", { type: "button", className: "primary", disabled: !w.on, onclick: () => {
          closeSheet();
          taskRequest(w, "task_move", { id: t.id, column: 3 }, { sending: `Concluindo “${short(t.title)}”…`, failed: `Não concluí “${short(t.title)}”`, ok: "Tarefa concluída" }).catch(() => {});
        } }, [icon("check"), el("span", { textContent: "Concluir" })]) : null,
      ]) : null,
    }), { opener: `task:${t.id}`, tall: true });
  }


  // ---------------- Corrigir com IA ----------------
  // Uma tarefa de IA (ai_tasks) com pr_fix: o computador monta o prompt, cria uma cópia isolada
  // na branch do PR e roda a IA sem terminal. O envio ao PR é um pedido à parte (push_fix).

  const LIVE_TASK = ["pending", "running", "review", "finishing"];

  function taskState(t) {
    return t.status === "pending" && Date.parse(t.expires_at) < Date.now() ? "expired" : t.status;
  }

  function fixTaskOf(w) {
    const t = w.project.ai_tasks?.[0];
    return t?.pr_fix && Number(t.pr_fix.number) === route.number ? t : null;
  }

  // Outra IA viva no projeto (tarefa ou conversa) impede começar a correção.
  function aiBusy(w) {
    const t = w.project.ai_tasks?.[0];
    const s = w.project.ai_sessions?.[0];
    return (t && LIVE_TASK.includes(taskState(t))) || (s && ["pending", "running", "idle"].includes(s.status) && !(s.status === "pending" && Date.parse(s.expires_at) < Date.now()));
  }

  function fixBlock(w, d) {
    const task = fixTaskOf(w);
    if (task && !(closed.has(task.id) && !LIVE_TASK.includes(taskState(task)))) return [fixCard(w, d, task)];
    const findings = d.review?.findings || [];
    const ciFailed = d.ci?.state === "failure";
    if (!ciFailed && !findings.length) return [];
    if (!w.project.ai_enabled) {
      return [el("p", { className: "hint", textContent: "Para pedir à IA que corrija este PR daqui, marque “Permitir IA” neste projeto no SheepDesk do computador." })];
    }
    const busy = aiBusy(w);
    const what = [ciFailed ? "o CI falhou" : null, findings.length ? plural(findings.length, "achado no review", "achados no review") : null].filter(Boolean).join(" · ");
    const b = el("button", { type: "button", className: "primary", disabled: !w.on || busy, onclick: () => fixSheet(w, d) }, [icon("spark"), el("span", { textContent: "Corrigir com IA" })]);
    b.dataset.key = "fix:open";
    return [el("div", { className: "fix-offer" }, [
      el("div", { className: "grow" }, [el("b", { textContent: "Pedir uma correção" }), el("div", { className: "muted small-t", textContent: what.charAt(0).toUpperCase() + what.slice(1) })]),
      b,
      busy ? el("p", { className: "hint wide", textContent: "Já há uma IA trabalhando neste projeto. Espere ela terminar." }) : !w.on ? el("p", { className: "hint wide", textContent: "O computador precisa estar online." }) : null,
    ])];
  }

  const FIX_CHIP = { pending: ["Na fila", "pending"], running: ["Corrigindo", "running"], finishing: ["Enviando", "running"], review: ["Para revisar", "review"], done: ["Enviada ao PR", "done"], failed: ["Falhou", "failed"], cancelled: ["Parada", "stopped"], expired: ["Sem resposta", "expired"], discarded: ["Descartada", "stopped"] };

  function fixCard(w, d, task) {
    const state = taskState(task);
    const info = task.fix_info || {};
    const n = route.number;
    // Quando a correção é enviada, o PR mudou: renova o detalhe (o CI volta a rodar).
    const before = fixSeen.get(task.id);
    fixSeen.set(task.id, state);
    if (before && before !== "done" && state === "done") {
      const det = cache.get(detailKey());
      if (det) det.at = 0;
      const list = cache.get(`list:${route.pid}`);
      if (list) list.at = 0;
      setTimeout(() => kick(), 0);
    }
    const [label, cls] = FIX_CHIP[state] || [state, "pending"];
    const box = el("section", { className: `fix-card ${state}`, attrs: { "aria-label": "Correção com IA", "aria-live": "polite" } }, [
      el("div", { className: "row" }, [icon("spark"), el("b", { className: "grow", textContent: "Correção com IA" }), chip(label, cls)]),
    ]);
    const add = (...nodes) => box.append(...nodes.filter(Boolean));
    if (state === "pending") add(el("div", { className: "muted", textContent: "Esperando o computador pegar o pedido…" }));
    if (state === "running") {
      add(el("div", { className: "now", textContent: task.progress ? `Agora: ${task.progress}` : "Preparando a cópia na branch do PR…" }));
      add(el("p", { className: "hint", textContent: "Numa cópia isolada, na branch do PR, sem terminal e sem os seus segredos." }));
    }
    if ((state === "running" || state === "finishing") && !w.on) add(el("div", { className: "warn", textContent: "O computador ficou offline. Quando ele voltar, o resultado aparece aqui." }));
    if (state === "pending" || state === "running") {
      const stop = el("button", { type: "button", className: "danger", disabled: !!task.cancel_requested, onclick: (e) => cancelTask(task, e.currentTarget) }, [icon("stop"), el("span", { textContent: task.cancel_requested ? "Parando…" : "Parar" })]);
      stop.dataset.key = "fix:stop";
      add(stop);
    }
    if (state === "finishing" || (state === "review" && task.request)) add(el("div", { className: "now loading", textContent: task.request === "push_fix" ? `Enviando a correção para ${info.head || "a branch do PR"}…` : "O computador está cuidando do seu pedido…" }));
    if (state === "review" && !task.request) {
      if (task.error) add(el("div", { className: "err-box", attrs: { role: "alert" }, textContent: task.error }));
      add(summaryBlock(task.summary, "Resumo da correção") || el("p", { className: "muted", textContent: "A IA terminou sem resumo." }));
      add(filesButton(() => {
        const t = fixTaskOf(where(route.pid) || w) || task;
        return { files: t.files || [], running: false, diffKey: `${t.id}/${t.updated_at}`, diffPath: `ai_tasks?id=eq.${t.id}&select=diff` };
      }, `files:${task.id}`));
      add(el("p", { className: "hint", textContent: "Confira os arquivos. A decisão (enviar ou descartar) está no pé da tela." }));
    }

    if (state === "done") {
      const commits = info.commits || 1;
      add(el("div", { className: "ok-box" }, [icon("check"), el("span", { textContent: `Enviada: ${plural(commits, "commit", "commits")} em ${info.head || "a branch do PR"}. O CI deve rodar de novo; toque em Atualizar daqui a pouco.` })]));
    }
    if (["failed", "cancelled", "expired", "discarded"].includes(state)) {
      const why = state === "failed" ? task.error || "A correção não terminou." : state === "expired" ? "O computador não respondeu em 5 minutos." : state === "discarded" ? "Descartada. Nada foi enviado ao PR." : "Parada. Nada foi enviado ao PR.";
      add(el("div", { className: state === "failed" ? "err-box" : "muted", textContent: why }));
    }
    if (!LIVE_TASK.includes(state)) {
      const close = el("button", { type: "button", className: "link-btn", textContent: "Fechar", onclick: () => {
        closed.add(task.id);
        localStorage.setItem(CLOSED, JSON.stringify([...closed].slice(-50)));
        refresh(true);
      } });
      close.dataset.key = "fix:close";
      add(close);
    }
    return box;
  }

  // Barra fixa no pé com Descartar e Enviar correção ao PR (só com a correção pronta para revisar).
  function fixBar(w, d) {
    const task = fixTaskOf(w);
    if (!task || taskState(task) !== "review" || task.request) return null;
    const info = task.fix_info || {};
    const files = (task.files || []).length;
    const discard = el("button", { type: "button", className: "danger", disabled: !w.on, onclick: async (e) => {
      const b = e.currentTarget;
      if (await confirmSheet({ title: "Descartar a correção?", text: "A cópia e a branch da IA são apagadas. Nada é enviado ao PR.", ok: "Descartar", opener: "fix:discard" }))
        patchTask(task, "review", { request: "discard" }, { button: b, ok: "Correção descartada" });
    } }, [el("span", { textContent: "Descartar" })]);
    discard.dataset.key = "fix:discard";
    const send = el("button", { type: "button", className: "primary", disabled: !w.on || !files, onclick: () => pushSheet(w, task) }, [el("span", { textContent: "Enviar correção ao PR" })]);
    send.dataset.key = "fix:send";
    const what = [plural(info.commits || 1, "commit", "commits"), plural(files, "arquivo", "arquivos")].join(" · ");
    return el("div", { className: "action-bar fix-bar", attrs: { role: "region", "aria-label": "Decidir sobre a correção" } }, [
      el("div", { className: "bar-count", textContent: `Correção pronta · ${what}` }),
      el("div", { className: "row actions" }, [discard, send]),
    ]);
  }

  function fixSheet(w, d) {
    const findings = d.review?.findings || [];
    const sel = selected();
    const picked = sel.size ? findings.filter((f) => sel.has(f.index)) : findings.filter((f) => f.severity === "urgente" || f.severity === "alto");
    const ciFailed = d.ci?.state === "failure";
    const st = { ci: ciFailed, findings: picked.length > 0, sending: false, error: "" };
    const note = el("textarea", { rows: 3, maxLength: 2000, placeholder: "Ex.: não mude a API pública; prefira corrigir o teste", value: drafts.get(`fix:${route.pid}:${route.number}`) || "", attrs: { "aria-label": "Instrução extra (opcional)" } });
    note.oninput = () => drafts.set(`fix:${route.pid}:${route.number}`, note.value);
    const mic = micButton(note);
    const redraw = () => { if (sheet) renderSheet(true); };
    const counts = LEVELS.map((l) => [l, picked.filter((f) => f.severity === l).length]).filter(([, n]) => n).map(([l, n]) => `${n} ${n === 1 ? SEV[l][0].toLowerCase() : SEV[l][1]}`).join(" · ");
    const option = (key, on, disabled, title, sub, extra) => {
      const box = el("input", { type: "checkbox", checked: on && !disabled, disabled });
      box.dataset.key = `fix:${key}`;
      box.onchange = () => { st[key] = box.checked; st.error = ""; redraw(); };
      return el("label", { className: "opt-card" + (disabled ? " off" : "") }, [box, el("span", { className: "grow" }, [el("b", { textContent: title }), el("span", { className: "muted small-t", textContent: sub }), extra || null])]);
    };
    const pr = route.number, pid = route.pid;
    function start(button) {
      const body = { machine_id: w.project.machine_id, project_id: w.project.id, prompt: `Corrigir o PR #${pr}`,
        pr_fix: { number: pr, ci: st.ci && ciFailed, findings: st.findings ? picked.map((f) => f.index) : [], ...(note.value.trim() ? { note: note.value.trim() } : {}) } };
      st.sending = true; st.error = "";
      stopDictating();
      note.blur();
      redraw();
      rest("ai_tasks", "POST", body).then(() => {
        drafts.delete(`fix:${pid}:${pr}`);
        closeSheet();
        toast("Correção pedida ao computador");
        window.tick();
      }).catch((e) => { st.sending = false; st.error = e.message; redraw(); });
      void button;
    }
    openSheet(() => {
      const chosen = (st.ci && ciFailed) || (st.findings && picked.length);
      const pick = el("button", { type: "button", className: "link-btn", textContent: sel.size ? "Escolher outros achados" : "Escolher os achados", onclick: () => { closeSheet(); setTimeout(() => swap({ ...route, tab: "review" }), 50); } });
      return {
        title: "Corrigir com IA",
        subtitle: `PR #${pr} · ${d.pull.head}`,
        tall: true,
        body: el("div", { className: "pad stack" }, [
          el("p", { className: "hint", textContent: "Roda numa cópia isolada, na branch do PR, sem terminal e sem os seus segredos. Nada vai para o PR sem a sua confirmação." }),
          el("div", { className: "label", textContent: "O que corrigir" }),
          option("ci", st.ci, !ciFailed, "CI que falhou", ciFailed ? `O computador lê o fim do log do job que falhou${d.ci?.name ? ` (${d.ci.name})` : ""}.` : "O CI desta branch não está falhando."),
          option("findings", st.findings, !picked.length, picked.length ? `Achados do review (${picked.length})` : "Achados do review", picked.length ? `${sel.size ? "Os selecionados" : "Urgentes e altos"}: ${counts}` : findings.length ? "Nenhum achado escolhido." : "Este PR ainda não tem review.", findings.length ? pick : null),
          el("div", { className: "label", textContent: "Instrução extra (opcional)" }),
          note,
          el("div", { className: "row between" }, [el("span", { className: "hint", textContent: "Até 2 mil caracteres." }), mic]),
          st.error ? el("div", { className: "err-box", attrs: { role: "alert" }, textContent: st.error }) : null,
        ]),
        footer: el("div", { className: "row actions" }, [
          el("button", { type: "button", className: "secondary", textContent: "Cancelar", disabled: st.sending, onclick: closeSheet }),
          el("button", { type: "button", className: "primary" + (st.sending ? " busy" : ""), disabled: st.sending || !chosen || !where(pid)?.on, attrs: st.sending ? { "aria-busy": "true" } : {}, onclick: (e) => start(e.currentTarget) }, [icon("spark"), el("span", { textContent: "Começar" })]),
        ]),
      };
    }, { opener: "fix:open", tall: true });
  }

  // Confirmação do envio em dois toques, com o destino em texto claro.
  function pushSheet(w, task) {
    const info = task.fix_info || {};
    const st = { step: "ask" };
    const files = (task.files || []).length;
    const commits = info.commits || 1;
    const target = `${info.head || "a branch do PR"}`;
    const repo = info.repository ? ` em ${info.repository}` : "";
    openSheet(() => ({
      title: "Enviar correção ao PR",
      subtitle: `PR #${route.number}`,
      body: el("div", { className: "pad stack" }, [
        el("p", { className: "sheet-text-plain" }, [
          `Enviar ${plural(commits, "commit", "commits")} com ${plural(files, "arquivo", "arquivos")} para `,
          el("code", { className: "branch", textContent: target }),
          ` do PR #${route.number}${repo}.`,
        ]),
        el("p", { className: "hint", textContent: "Push normal, sem forçar. Se o PR recebeu commits desde que a correção começou, nada é enviado. O commit sai com o seu nome do Git neste computador." }),
      ]),
      footer: st.step === "ask"
        ? el("div", { className: "row actions" }, [
          el("button", { type: "button", className: "secondary", textContent: "Cancelar", onclick: closeSheet }),
          el("button", { type: "button", className: "primary", onclick: () => { st.step = "confirm"; renderSheet(true); } }, [el("span", { textContent: "Enviar correção" })]),
        ])
        : el("div", { className: "stack-sm" }, [
          el("p", { className: "confirm-q", textContent: `Confirmar o envio para ${target}?` }),
          el("div", { className: "row actions" }, [
            el("button", { type: "button", className: "secondary", textContent: "Voltar", onclick: () => { st.step = "ask"; renderSheet(true); } }),
            el("button", { type: "button", className: "primary", onclick: (e) => { closeSheet(); patchTask(task, "review", { request: "push_fix" }, { button: e.currentTarget, ok: "Enviando a correção ao PR" }); } }, [el("span", { textContent: "Confirmar envio" })]),
          ]),
        ]),
    }), { opener: "fix:send" });
  }

  // ---------------- Criar e mover tarefas ----------------
  // Pedidos task_create e task_move (pr_requests). O computador confere tudo e devolve o quadro.

  const taskOps = new Map(); // pid -> { status: "sending"|"failed", text, retry }
  const PRIOS = [[null, "Sem"], ["baixo", "Baixo"], ["medio", "Médio"], ["alto", "Alto"], ["urgente", "Urgente"]];

  function applyBoard(pid, result) {
    const key = `tasks:${pid}`;
    if (result?.columns) cache.set(key, { ...(cache.get(key) || {}), status: "done", result, at: Date.now(), error: null });
    else { const e = cache.get(key); if (e) e.at = 0; }
  }

  const short = (text) => (text.length > 40 ? text.slice(0, 39).trimEnd() + "…" : text);

  function taskRequest(w, kind, params, { sending, failed, ok }, onDone) {
    const pid = route.pid;
    const op = () => {
      taskOps.set(pid, { status: "sending", text: sending });
      refresh(true);
      return ask(w.project, kind, params, `${kind}:${pid}`, (result) => {
        taskOps.delete(pid);
        applyBoard(pid, result);
        toast(ok);
        onDone?.(result);
        refresh(true);
      }, (why) => {
        taskOps.set(pid, { status: "failed", text: `${failed}: ${why}`, retry: op });
        refresh(true);
      }).catch((e) => {
        taskOps.set(pid, { status: "failed", text: e.message, retry: op });
        refresh(true);
        throw e;
      });
    };
    return op();
  }

  function whenClosed(fn) {
    const t = setInterval(() => { if (!sheet) { clearInterval(t); fn(); } }, 40);
    setTimeout(() => clearInterval(t), 3000);
  }

  function newTaskSheet(w) {
    const pid = route.pid;
    const dk = (k) => `nt:${pid}:${k}`;
    const st = { priority: drafts.get(dk("p")) ?? null, column: Number(drafts.get(dk("c")) ?? route.col), sending: false, error: "" };
    const title = el("textarea", { rows: 2, maxLength: 200, className: "title-area", placeholder: "Ex.: Arrumar o botão de exportar no celular", value: drafts.get(dk("t")) || "", attrs: { "aria-label": "Título da tarefa" } });
    // Ao escrever (ou ditar) o título, o aviso de "escreva o título" sai sem redesenhar a folha.
    const clearError = () => { if (st.error && !st.retry) { st.error = ""; document.querySelector("#sheet .err-box")?.remove(); } };
    title.oninput = () => {
      if (/\n/.test(title.value)) title.value = title.value.replace(/\n/g, " ");
      drafts.set(dk("t"), title.value);
      clearError();
    };
    title.onkeydown = (e) => { if (e.key === "Enter") e.preventDefault(); };
    const notes = el("textarea", { rows: 4, maxLength: 4000, placeholder: "Detalhes, passos, links (opcional)", value: drafts.get(dk("n")) || "", attrs: { "aria-label": "Notas da tarefa" } });
    notes.oninput = () => drafts.set(dk("n"), notes.value);
    const due = el("input", { type: "date", value: drafts.get(dk("d")) || "", attrs: { "aria-label": "Prazo (opcional)" } });
    due.onchange = () => drafts.set(dk("d"), due.value);
    const micTitle = micButton(title), micNotes = micButton(notes);
    const redraw = () => { if (sheet) renderSheet(true); };
    function create(button) {
      const text = title.value.trim();
      if (!text) { st.error = "Escreva o título da tarefa."; st.retry = false; redraw(); title.focus(); return; }
      st.sending = true; st.error = ""; st.retry = false;
      stopDictating();
      title.blur(); notes.blur();
      redraw();
      const params = { title: text, column: st.column };
      if (notes.value.trim()) params.notes = notes.value.trim();
      if (st.priority) params.priority = st.priority;
      if (due.value) params.due = due.value;
      ask(w.project, "task_create", params, `task_create:${pid}`, (result) => {
        ["t", "n", "d", "p", "c"].forEach((k) => drafts.delete(dk(k)));
        applyBoard(pid, result);
        closeSheet();
        toast(`Tarefa criada em “${COL_NAMES[st.column]}”`);
        // Troca de coluna só depois que a folha saiu do histórico (senão o Voltar desfaz a troca).
        whenClosed(() => {
          if (route.name === "tasks" && route.pid === pid && route.col !== st.column) swap({ ...route, col: st.column });
          else refresh(true);
        });
      }, (why) => { st.sending = false; st.retry = true; st.error = `Não criei a tarefa: ${why}`; redraw(); }).catch((e) => { st.sending = false; st.retry = true; st.error = e.message; redraw(); });
      void button;
    }
    openSheet(() => {
      title.disabled = notes.disabled = due.disabled = st.sending;
      const prio = el("div", { className: "chips wrap", attrs: { role: "radiogroup", "aria-label": "Prioridade" } }, PRIOS.map(([value, label]) => {
        const on = st.priority === value;
        const b = el("button", { type: "button", className: "chip-btn prio" + (value ? ` ${value}` : "") + (on ? " on" : ""), disabled: st.sending, attrs: { role: "radio", "aria-checked": String(on) }, onclick: () => { st.priority = value; drafts.set(dk("p"), value); redraw(); } }, [el("span", { textContent: label })]);
        b.dataset.key = `prio:${value || "sem"}`;
        return b;
      }));
      const cols = el("div", { className: "segmented pick", attrs: { role: "radiogroup", "aria-label": "Coluna" } }, COL_NAMES.map((name, i) => {
        const b = el("button", { type: "button", className: "seg" + (i === st.column ? " on" : ""), disabled: st.sending, attrs: { role: "radio", "aria-checked": String(i === st.column) }, onclick: () => { st.column = i; drafts.set(dk("c"), String(i)); redraw(); } }, [el("span", { className: "seg-name", textContent: name })]);
        b.dataset.key = `ncol:${i}`;
        return b;
      }));
      return {
        title: "Nova tarefa",
        subtitle: w.project.name,
        tall: true,
        body: el("div", { className: "pad stack" }, [
          el("div", { className: "label", textContent: "Título" }),
          el("div", { className: "with-mic" }, [title, micTitle]),
          el("div", { className: "label", textContent: "Notas" }),
          el("div", { className: "with-mic" }, [notes, micNotes]),
          el("div", { className: "label", textContent: "Prioridade" }),
          prio,
          el("div", { className: "label", textContent: "Coluna" }),
          cols,
          el("label", { className: "field" }, [el("span", { textContent: "Prazo (opcional)" }), due]),
          st.error ? el("div", { className: "err-box", attrs: { role: "alert" }, textContent: st.error }) : null,
        ]),
        footer: el("div", { className: "row actions" }, [
          el("button", { type: "button", className: "secondary", textContent: "Cancelar", disabled: st.sending, onclick: closeSheet }),
          el("button", { type: "button", className: "primary" + (st.sending ? " busy" : ""), disabled: st.sending || !where(pid)?.on, attrs: st.sending ? { "aria-busy": "true" } : {}, onclick: (e) => create(e.currentTarget) }, [el("span", { textContent: st.retry && !st.sending ? "Tentar de novo" : "Criar" })]),
        ]),
      };
    }, { opener: "task:new", tall: true });
  }

  function moveSheet(w, t, from) {
    openSheet(() => ({
      title: "Mover para…",
      subtitle: t.title,
      body: el("ul", { className: "col-pick", attrs: { role: "list" } }, COL_NAMES.map((name, i) => {
        const current = i === from;
        const b = el("button", { type: "button", className: "col-row" + (current ? " current" : ""), disabled: current || !w.on, onclick: () => {
          closeSheet();
          taskRequest(w, "task_move", { id: t.id, column: i }, { sending: `Movendo “${short(t.title)}” para ${name}…`, failed: `Não movi “${short(t.title)}”`, ok: `Movida para ${name}` }).catch(() => {});
        } }, [
          el("span", { className: "grow", textContent: name }),
          current ? el("span", { className: "muted small-t", textContent: "Atual" }) : icon("chevron"),
        ]);
        b.dataset.key = `col-to:${i}`;
        return el("li", {}, [b]);
      })),
    }), { opener: `move:${t.id}` });
  }

  function opBanner(pid) {
    const op = taskOps.get(pid);
    if (!op) return null;
    if (op.status === "sending") return el("div", { className: "now loading", attrs: { role: "status" }, textContent: op.text });
    return el("div", { className: "err-box stack-sm", attrs: { role: "alert" } }, [
      el("span", { textContent: op.text }),
      el("div", { className: "row actions" }, [
        el("button", { type: "button", className: "secondary", textContent: "Dispensar", onclick: () => { taskOps.delete(pid); refresh(true); } }),
        op.retry ? el("button", { type: "button", className: "secondary", textContent: "Tentar de novo", onclick: () => op.retry().catch(() => {}) }) : null,
      ]),
    ]);
  }

  // ---------------- Desenho ----------------

  let lastScreen = "";

  function screenData() {
    if (route.name === "digest") return DIGEST.snapshot() + Math.floor(Date.now() / 30000);
    const r = route;
    const pick = (k) => cache.get(k);
    const keys = r.name === "prs" ? [`list:${r.pid}`] : r.name === "pr" ? [detailKey(), `review:${r.pid}`, `list:${r.pid}`] : [`tasks:${r.pid}`];
    const proj = where(r.pid)?.project;
    return JSON.stringify([hashOf(r), keys.map(pick), [...selected()], [...(hiddenLevels.get(selKey()) || [])], filters.get(r.pid), where(r.pid)?.on, proj?.pr_enabled, proj?.tasks_enabled, proj?.ai_enabled,
      proj?.ai_tasks?.[0], (proj?.ai_sessions?.[0] || {}).status, taskOps.get(r.pid), Math.floor(Date.now() / 30000)]);
  }

  function refresh(force = false) {
    if (route.name === "home" || !session) return;
    if (sheet) refreshSheet();
    const root = $("screen");
    // Quem está digitando ou ditando não perde o foco.
    if (dictating || (document.activeElement?.tagName === "TEXTAREA" && root.contains(document.activeElement))) return;
    const snap = screenData();
    if (!force && snap === lastScreen) return;
    lastScreen = snap;
    const w = where(route.pid);
    const y = scrollY;
    const focusKey = root.contains(document.activeElement) ? document.activeElement?.dataset?.key : null;
    let nodes;
    if (route.name === "digest") nodes = DIGEST.screen();
    else if (!w) {
      nodes = latest.length || !$("machines").querySelector(".loading")
        ? [topbar("Projeto", null, null), el("div", { className: "screen-body" }, [empty("Projeto não encontrado", "Ele não está mais liberado neste computador.")])]
        : [topbar("Carregando…", null, null), el("p", { className: "muted loading pad-y", textContent: "Carregando…" })];
    } else if (!w.project.pr_enabled) {
      nodes = [topbar(w.project.name, null, null), el("div", { className: "screen-body" }, [empty("PRs pelo celular desligados", "No SheepDesk do computador, em Acesso remoto, marque “PRs e code review pelo celular” neste projeto.")])];
    } else nodes = route.name === "prs" ? listScreen(w) : route.name === "pr" ? prScreen(w) : tasksScreen(w);
    root.replaceChildren(...nodes);
    scrollTo(0, y);
    if (focusKey) root.querySelector(`[data-key="${CSS.escape(focusKey)}"]`)?.focus({ preventScroll: true });
    if (w?.project.pr_enabled) openWanted(w);
  }

  // Entra numa tela (ou volta à inicial).
  function show(fresh) {
    const home = route.name === "home" || !session;
    $("screen").hidden = home;
    $("machines").hidden = !session || !home;
    document.querySelector("#app > header").hidden = !home;
    document.documentElement.classList.toggle("on-screen", !home);
    if (home) {
      lastPaint = "";
      if (session) paint(latest);
      if (fresh && !wantFocus) scrollTo(0, homeY);
      $("screen").replaceChildren();
      return;
    }
    lastScreen = "";
    if (fresh) scrollTo(0, 0);
    if (route.name === "digest") DIGEST.kick(true); else kick();
    refresh(true);
    if (fresh) $("screen").querySelector(".topbar h2")?.focus?.({ preventScroll: true });
  }

  // Pede o que a tela precisa (se ainda não pediu).
  // `maxAge`: ao entrar na tela, renova o que tem mais de 1 minuto; parado nela, de 5 em 5.
  function kick(maxAge = FRESH) {
    const w = where(route.pid);
    if (!w || !w.project.pr_enabled) return;
    if (route.name === "prs") load(route.pid, "list", `list:${route.pid}`, {}, "", false, maxAge);
    else if (route.name === "tasks") load(route.pid, "project_tasks", `tasks:${route.pid}`, {}, "", false, maxAge);
    else if (route.name === "pr") {
      load(route.pid, "detail", detailKey(), { number: route.number }, `&params->>number=eq.${route.number}`, false, maxAge);
      const k = `review:${route.pid}`;
      if (!cache.has(k)) {
        cache.set(k, { status: "loading" });
        lastOf(route.pid, "review").then((row) => {
          if (row) {
            adopt(k, row);
            const w2 = waiting.get(row.id);
            if (w2 && !w2.done) w2.done = (result) => {
              const det = cache.get(`detail:${route.pid}:${row.params?.number}`);
              if (det?.result && result?.review) det.result.review = result.review;
            };
            schedule(300);
          } else cache.delete(k);
          refresh();
        }).catch(() => cache.delete(k));
      }
    }
    if (waiting.size) schedule(1500);
  }

  // Chamado a cada atualização dos computadores (app.js).
  function tick() {
    if (route.name === "home") return false;
    if (route.name === "digest") DIGEST.kick(); else kick(5 * 60_000);
    refresh();
    return true;
  }

  function signedOut() {
    cache.clear(); waiting.clear(); selection.clear(); hiddenLevels.clear(); filters.clear(); taskOps.clear();
    clearTimeout(pollTimer);
    if (route.name !== "home") { history.replaceState(null, "", "#/"); route = { name: "home" }; }
    $("screen").hidden = true;
    $("screen").replaceChildren();
    document.querySelector("#app > header").hidden = false;
    document.documentElement.classList.remove("on-screen");
  }

  document.addEventListener("visibilitychange", () => { if (!document.hidden && waiting.size) schedule(200); });

  return {
    links, tick, show: () => show(true), signedOut, md, openLink, topbar, refresh, go: goTo, openTask,
    get route() { return route; },
  };
})();

// Página aberta direto numa tela (recarregada, ou link salvo): entra nela.
if (session && PR.route.name !== "home") PR.show();
