// Resumo do dia: o que precisa de você agora, juntando os projetos liberados. O computador monta
// (com as permissões de cada projeto) e grava em `daily_digests`; aqui só se pede e se mostra.
// Usa ui.js, app.js e as telas de prs.js. Texto do servidor entra sempre como textContent.
"use strict";

const DIGEST = (() => {
  // A versão do banco em que a tabela apareceu.
  const NEEDS = 13;
  const FRESH = 5 * 60_000;
  // O computador espera até 25 s pelos projetos lentos; passou muito disso, não vem.
  const PATIENCE = 90_000;
  const SHORT = 5;

  const KINDS = {
    approval: ["Aprovação da IA", "spark", "amber"],
    review: ["Revisão pedida", "pr", "blue"],
    pull_blocked: ["Seu PR", "pr", "red"],
    task_overdue: ["Tarefa atrasada", "tasks", "red"],
    task_today: ["Tarefa de hoje", "tasks", "amber"],
    ai_done: ["IA concluiu", "spark", "green"],
    ai_failed: ["IA falhou", "spark", "red"],
    merged: ["PR mesclado", "check", "green"],
    commits: ["Commits de outras pessoas", "list", ""],
    dirty: ["Sem commit", "file", ""],
    unpushed: ["Sem push", "send", ""],
    behind: ["Branch atrasada", "down", ""],
  };
  const COLS = ["a-fazer", "andamento", "revisao", "concluido"];

  const rows = new Map();   // computador -> { requested_at, generated_at, content, error }
  const asked = new Map();  // computador -> { at, since, error }
  const wide = new Set();   // blocos abertos por inteiro
  let picked = null, readAt = 0, reading = false, readError = "", loaded = false, timer = null;

  const supported = () => schema.version == null ? null : schema.version >= NEEDS;
  const time = (when) => new Date(when).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
  const sameDay = (a, b) => new Date(a).toDateString() === new Date(b).toDateString();

  // "hoje às 08:00", "ontem às 18:20", "12/12 às 09:10".
  function moment(when) {
    const now = Date.now();
    const day = sameDay(when, now) ? "hoje" : sameDay(when, now - 86_400_000) ? "ontem" : new Date(when).toLocaleDateString("pt-BR", { day: "2-digit", month: "2-digit" });
    return `${day} às ${time(when)}`;
  }

  function current() {
    return latest.find((m) => m.id === picked) || latest.find(online) || latest[0] || null;
  }

  const stale = (row) => !row?.generated_at || Date.now() - Date.parse(row.generated_at) > FRESH || !sameDay(row.generated_at, Date.now());
  const waitingFor = (id) => { const a = asked.get(id); return !!a && !a.error; };

  // ---------------- Dados ----------------

  async function read(id) {
    const [head] = await rest(`daily_digests?machine_id=eq.${id}&select=requested_at,generated_at,error`);
    const old = rows.get(id);
    if (!head) { rows.delete(id); return; }
    if (old && old.content !== undefined && old.generated_at === head.generated_at) Object.assign(old, head);
    else {
      const [full] = await rest(`daily_digests?machine_id=eq.${id}&select=requested_at,generated_at,content,error`);
      if (full) rows.set(id, full); else rows.delete(id);
    }
    const a = asked.get(id), row = rows.get(id);
    if (a?.at && row?.generated_at && Date.parse(row.generated_at) >= Date.parse(a.at)) asked.delete(id);
  }

  async function request(id) {
    asked.set(id, { since: Date.now() });
    try {
      const at = await rest("rpc/request_digest", "POST", { p_machine: id });
      if (asked.has(id)) asked.get(id).at = at;
    } catch (e) {
      asked.set(id, { error: e.message });
    }
  }

  // Lê o último resumo e, se estiver velho, pede um novo ao computador.
  async function load(force = false) {
    const machine = current();
    if (!machine || !session || !supported() || reading) return;
    const id = machine.id, first = !rows.has(id);
    reading = true;
    readAt = Date.now();
    try {
      await read(id);
      readError = "";
      const a = asked.get(id);
      if (a && !a.error && Date.now() - a.since > PATIENCE) a.error = "O computador não respondeu. Ele está ligado, com o SheepDesk aberto?";
      if (online(machine) && !waitingFor(id) && (force || (stale(rows.get(id)) && !a?.error))) await request(id);
    } catch (e) {
      readError = navigator.onLine ? e.message : "";
    }
    reading = false;
    loaded = true;
    if (first || force || waitingFor(id)) again();
    PR.refresh();
  }

  function again() {
    clearTimeout(timer);
    timer = setTimeout(() => { if (visible() && !document.hidden) load(); }, 1500);
  }

  const visible = () => session && PR.route.name === "digest";

  // Chamado a cada atualização dos computadores (3 s) e ao entrar na tela.
  function kick(enter = false) {
    const id = current()?.id;
    if (!id) return;
    if (enter && asked.get(id)?.error) asked.delete(id);
    if (enter || !rows.has(id) || waitingFor(id) || Date.now() - readAt > 15_000) {
      if (enter || Date.now() - readAt > 1400) load();
    }
  }

  // ---------------- Atalhos ----------------

  function open(item) {
    const t = item.target || {};
    if (t.type === "pull" && Number.isInteger(t.number)) PR.go(`#/p/${item.project}/pr/${t.number}/resumo`);
    else if (t.type === "task" && Number.isInteger(t.id)) PR.openTask(item.project, t.id, COLS[t.column] || COLS[0]);
    else PR.go(`#/p/${item.project}`);
  }

  // ---------------- Peças ----------------

  function itemRow(item, key, fetches) {
    // Estes dois só enxergam até o último fetch: o item diz de quando ele é.
    const fetch = ["commits", "behind"].includes(item.kind) && fetches.find((f) => f.project === item.project);
    const [label, ic, tone] = KINDS[item.kind] || ["Aviso", "list", ""];
    const lines = Array.isArray(item.lines) ? item.lines : [];
    const b = el("button", { type: "button", className: "dg-item", onclick: () => open(item) }, [
      el("span", { className: `dg-ic ${tone}`, attrs: { "aria-hidden": "true" } }, [icon(ic)]),
      el("span", { className: "dg-text" }, [
        el("span", { className: "dg-kind" }, [el("b", { className: tone, textContent: label }), el("span", { className: "ellipsis", textContent: item.name })]),
        el("span", { className: "dg-title clamp2", textContent: item.title }),
        item.detail ? el("span", { className: "dg-detail clamp2", textContent: item.detail }) : null,
        ...lines.slice(0, 3).map((l) => el("span", { className: "dg-line ellipsis", textContent: l })),
        fetch ? el("span", { className: "dg-line faint", textContent: fetch.at ? `Último fetch: ${moment(fetch.at * 1000)}` : "Sem fetch desde o clone" }) : null,
      ]),
      icon("chevron"),
    ]);
    b.dataset.key = key;
    return el("li", {}, [b]);
  }

  function block(id, title, data, none, fetches, extra = []) {
    const items = data?.items || [], total = data?.total || 0;
    const all = wide.has(id), shown = all ? items : items.slice(0, SHORT);
    const nodes = [el("h3", { className: "dg-h", id: `dg-${id}` }, [el("span", { textContent: title }), el("span", { className: "dg-count", textContent: fmt(total), attrs: { "aria-label": plural(total, "item", "itens") } })])];
    if (!items.length) nodes.push(el("p", { className: "dg-none", textContent: none }));
    else {
      const box = el("div", { className: "card dg-card" }, [el("ul", { attrs: { role: "list" } }, shown.map((i, n) => itemRow(i, `dg:${id}:${n}`, fetches)))]);
      if (items.length > SHORT) {
        const more = el("button", { type: "button", className: "dg-more", attrs: { "aria-expanded": String(all) }, onclick: () => { if (all) wide.delete(id); else wide.add(id); PR.refresh(true); } }, [el("span", { textContent: all ? "Mostrar menos" : `Ver mais ${fmt(items.length - SHORT)}` })]);
        more.dataset.key = `dg:more:${id}`;
        box.append(more);
      }
      nodes.push(box);
      if (total > items.length && all) nodes.push(el("p", { className: "hint", textContent: `Mostrando ${fmt(items.length)} de ${fmt(total)}. O resto está no SheepDesk do computador.` }));
    }
    return el("section", { className: "dg-block", attrs: { "aria-labelledby": `dg-${id}` } }, [...nodes, ...extra.filter(Boolean)]);
  }

  function spent(secs) {
    const h = Math.floor(secs / 3600), m = Math.floor((secs % 3600) / 60);
    return h ? `${h} h${m ? ` ${m} min` : ""}` : `${m} min`;
  }

  // Um cartão recolhido, com uma linha por projeto ou tarefa.
  function details(key, title, meta, body) {
    return el("div", { className: "card dg-fold" }, [disclosure({ key: `resumo:${key}`, title, meta: el("span", { className: "muted", textContent: meta }), body })]);
  }

  function yesterday(y) {
    const commits = y?.commits || [], tasks = y?.tasks || [];
    const count = commits.reduce((n, c) => n + (c.count || 0), 0);
    if (!count && !tasks.length) return null;
    const meta = [count ? plural(count, "commit", "commits") : null, tasks.length ? plural(tasks.length, "tarefa", "tarefas") : null, y.seconds >= 60 ? spent(y.seconds) : null].filter(Boolean).join(" · ");
    return details("ontem", "Feito ontem", meta, [
      ...tasks.map((t) => el("div", { className: "dg-done" }, [
        el("span", { className: "clamp2", textContent: t.title }),
        el("span", { className: "muted small-t", textContent: [t.name, t.done ? "concluída" : null, t.seconds >= 60 ? spent(t.seconds) : null].filter(Boolean).join(" · ") }),
      ])),
      ...commits.map((c) => el("div", { className: "dg-done" }, [
        el("span", { textContent: plural(c.count, "commit", "commits") }),
        el("span", { className: "muted small-t", textContent: c.name }),
        ...(c.subjects || []).slice(0, 5).map((s) => el("span", { className: "dg-line ellipsis", textContent: s })),
      ])),
    ]);
  }

  // "Atrasadas" e "commits de outras pessoas" só enxergam até o último fetch: diz até quando.
  function fetched(list) {
    if (!list?.length) return null;
    const when = (f) => f.at ? moment(f.at * 1000) : "sem fetch desde o clone";
    const note = "Branches atrasadas e commits de outras pessoas valem até o último fetch de cada projeto no computador. O resumo não busca nada da rede.";
    if (list.length === 1) return el("p", { className: "hint", textContent: `Branches atrasadas e commits de outras pessoas: até o último fetch no computador (${list[0].name}, ${when(list[0])}).` });
    const old = list.reduce((a, f) => ((f.at || 0) < (a.at || 0) ? f : a));
    return details("fetch", "Último fetch", old.at ? `mais antigo: ${new Date(old.at * 1000).toLocaleDateString("pt-BR", { day: "2-digit", month: "2-digit" })}` : "um projeto sem fetch", [
      el("p", { className: "hint", textContent: note }),
      ...[...list].sort((a, b) => (a.at || 0) - (b.at || 0)).map((f) => el("div", { className: "row between dg-pair" }, [el("span", { className: "ellipsis", textContent: f.name }), el("span", { className: "muted small-t", textContent: when(f) })])),
    ]);
  }

  function missing(list) {
    if (!list?.length) return null;
    const n = new Set(list.map((m) => m.project)).size;
    return el("div", { className: "card dg-fold dg-missing", attrs: { role: "status" } }, [disclosure({
      key: "resumo:faltou", title: n === 1 ? `Faltaram dados: ${list[0].name}` : `Faltaram dados de ${fmt(n)} projetos`,
      body: list.map((m) => el("div", { className: "dg-done" }, [
        el("span", { textContent: m.name }),
        el("span", { className: "muted small-t", textContent: `${m.source === "pulls" ? "PRs" : "Git"}: ${m.reason}` }),
      ])),
    })]);
  }

  function footnotes(c, machine) {
    const locked = c.locked || {}, notes = [];
    const parts = [locked.pr ? `${plural(locked.pr, "projeto", "projetos")} sem PRs e tarefas` : null, locked.git ? `${plural(locked.git, "projeto", "projetos")} sem o Git` : null].filter(Boolean);
    if (parts.length) notes.push(`Fora deste resumo: ${parts.join(" e ")}. Libere em Acesso remoto, no computador.`);
    if (Number.isInteger(c.notice)) {
      const at = `${String(Math.floor(c.notice / 60)).padStart(2, "0")}:${String(c.notice % 60).padStart(2, "0")}`;
      const on = typeof PUSH !== "undefined" && PUSH.state === "on";
      notes.push(`Aviso todo dia às ${at}, com ${machine.name} ligado.${on ? "" : " Para receber neste aparelho, ative os avisos no fim da tela inicial."}`);
    } else notes.push("O aviso diário está desligado no computador. Ligue em Resumo do dia › Ajustes.");
    return el("div", { className: "dg-foot" }, notes.map((t) => el("p", { className: "hint", textContent: t })));
  }

  function headline(c) {
    const n = c.need?.total || 0;
    const rest = [c.happened?.total ? plural(c.happened.total, "novidade desde ontem", "novidades desde ontem") : null, c.remember?.total ? plural(c.remember.total, "lembrete", "lembretes") : null].filter(Boolean).join(" · ");
    return el("div", { className: "dg-head" }, [
      el("p", { className: "dg-big", textContent: n ? `${fmt(n)} ${n === 1 ? "item precisa" : "itens precisam"} de você` : "Nada precisa de você agora" }),
      rest ? el("p", { className: "muted", textContent: rest }) : null,
    ]);
  }

  // ---------------- Tela ----------------

  function screen() {
    const machine = current();
    const row = machine && rows.get(machine.id), c = row?.content, a = machine && asked.get(machine.id);
    const busy = !!machine && waitingFor(machine.id);
    const date = c?.day && /^\d{4}-\d{2}-\d{2}$/.test(c.day) ? new Date(`${c.day}T12:00:00`).toLocaleDateString("pt-BR", { weekday: "long", day: "numeric", month: "long" }) : "";
    const sub = date ? date[0].toUpperCase() + date.slice(1) : "Todos os projetos";
    const can = supported() && machine && online(machine);
    const body = el("div", { className: "screen-body dg" });
    const nodes = [PR.topbar("Resumo do dia", sub, can ? () => { asked.delete(machine.id); load(true); PR.refresh(true); } : null, busy), body];
    if (supported() === false) {
      body.append(empty("Falta atualizar o banco", "O resumo do dia só funciona com o banco atualizado, como explica o aviso acima. O resto do app continua funcionando."));
      return nodes;
    }
    if (!machine && $("machines").querySelector(".loading")) { body.append(el("p", { className: "muted loading pad-y", textContent: "Carregando…" })); return nodes; }
    if (!machine) { body.append(empty("Nenhum computador conectado", "No SheepDesk do computador, abra Acesso remoto e entre com esta mesma conta.")); return nodes; }
    if (latest.length > 1) body.append(el("div", { className: "chips", attrs: { role: "group", "aria-label": "Computador" } }, latest.map((m) => {
      const on = m.id === machine.id;
      const b = el("button", { type: "button", className: "chip-btn" + (on ? " on" : ""), attrs: { "aria-pressed": String(on) }, onclick: () => { picked = m.id; kick(true); PR.refresh(true); } }, [el("span", { className: "dot" + (online(m) ? " on" : ""), attrs: { "aria-hidden": "true" } }), el("span", { textContent: m.name })]);
      b.dataset.key = `dg:pc:${m.id}`;
      return b;
    })));

    const status = [];
    if (busy) status.push(el("p", { className: "updated muted loading", attrs: { role: "status" }, textContent: c ? `Atualizando… Este é de ${moment(row.generated_at)}.` : "Juntando os projetos no computador…" }));
    else if (c && online(machine)) status.push(el("p", { className: "updated muted", textContent: `Atualizado ${ago(row.generated_at)}` }));
    if (!online(machine)) status.push(el("div", { className: "warn-box", textContent: c ? `${machine.name} está offline. Este resumo é de ${moment(row.generated_at)}.` : `${machine.name} está offline. O resumo é montado nele: ligue o computador e volte aqui.` }));
    const problem = a?.error || (!busy && row?.error) || readError;
    if (problem) status.push(el("div", { className: "err-box stack-sm", attrs: { role: "alert" } }, [
      el("span", { textContent: problem }),
      can ? el("button", { type: "button", className: "secondary", textContent: "Tentar de novo", onclick: () => { asked.delete(machine.id); load(true); PR.refresh(true); } }) : null,
    ]));
    if (c) body.append(headline(c));
    if (status.length) body.append(el("div", { className: "stack-sm" }, status));
    if (!c) {
      if (!status.length) body.append(el("p", { className: "muted loading pad-y", textContent: "Buscando o resumo…" }));
      return nodes;
    }
    if (c.intro) body.append(el("section", { className: "dg-intro", attrs: { "aria-label": "Por onde começar" } }, [
      el("span", { className: "dg-kind" }, [icon("spark"), el("b", { textContent: "Por onde começar" }), el("span", { textContent: "escrito pela IA" })]),
      el("p", { textContent: c.intro }),
    ]));
    const past = c.fetched || [];
    const lost = missing(c.missing);
    if (lost) body.append(lost);
    body.append(
      block("need", "Precisa de você", c.need, "Nenhuma revisão, PR travado, tarefa vencendo ou aprovação esperando.", past),
      block("happened", "Aconteceu desde ontem", c.happened, "Nada novo desde ontem.", past),
      block("remember", "Não esqueça", c.remember, "Tudo commitado, enviado e em dia.", past, [yesterday(c.yesterday), fetched(c.fetched)]),
      footnotes(c, machine),
    );
    return nodes;
  }

  // O que muda o desenho da tela.
  function snapshot() {
    const m = current();
    return JSON.stringify([m?.id, m && online(m), latest.map((x) => [x.id, x.name, online(x)]), m && rows.get(m.id), m && asked.get(m.id), readError, loaded, supported(), typeof PUSH !== "undefined" && PUSH.state]);
  }

  // ---------------- Entrada na tela inicial ----------------

  let home = null, homeAt = 0;
  // Só os números, a cada minuto.
  async function loadHome() {
    if (!session || !supported() || Date.now() - homeAt < 60_000) return;
    homeAt = Date.now();
    try {
      const list = await rest("daily_digests?select=machine_id,generated_at,need:content->need->>total&generated_at=not.is.null&order=generated_at.desc&limit=5");
      const next = list.find((r) => r.machine_id === current()?.id) || list[0] || null;
      if (JSON.stringify(next) !== JSON.stringify(home)) { home = next; lastPaint = ""; }
    } catch { /* a entrada aparece sem os números */ }
  }

  function entry() {
    if (!supported()) return null;
    // O que a tela do resumo já baixou pode ser mais novo que a consulta de cada minuto.
    const seen = rows.get(current()?.id);
    const last = seen?.content && (!home || seen.generated_at >= home.generated_at) ? { generated_at: seen.generated_at, need: seen.content.need?.total } : home;
    const today = last && sameDay(last.generated_at, Date.now()) && last.need != null;
    const n = Number(last?.need || 0);
    const text = today ? (n ? `${fmt(n)} ${n === 1 ? "item precisa" : "itens precisam"} de você` : "Nada precisa de você agora") : "O que precisa de você, em todos os projetos";
    const b = el("button", { type: "button", className: "card dg-entry", onclick: () => PR.go("#/resumo") }, [
      el("span", { className: "dg-ic green", attrs: { "aria-hidden": "true" } }, [icon("sun")]),
      el("span", { className: "dg-text" }, [el("b", { textContent: "Resumo do dia" }), el("span", { className: "muted", textContent: text })]),
      icon("chevron"),
    ]);
    b.dataset.key = "home:resumo";
    return b;
  }

  function signedOut() {
    rows.clear(); asked.clear(); wide.clear();
    clearTimeout(timer);
    picked = home = null; readAt = homeAt = 0; readError = ""; loaded = false;
  }

  document.addEventListener("visibilitychange", () => { if (!document.hidden && visible()) kick(true); });

  return { screen, snapshot, kick, entry, loadHome, signedOut, supported };
})();
