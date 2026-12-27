// Execuções das fases e trabalhos do projeto. O andamento vem na batida do computador
// (remote_projects.work_info); o resto são pedidos, com as mesmas peças de prs.js (`k`).
// Começar uma execução não existe aqui: o ralph tem acesso total ao computador.
"use strict";

const WORKS = (() => {
  const TABS = ["resumo", "arquivos", "revisao"];
  const stopping = new Set();   // execuções com a parada pedida
  const lastLive = new Map();   // projeto -> execução que estava em andamento
  const listKey = (pid) => `works:${pid}`;
  const workKey = (pid, id) => `work:${pid}:${id}`;
  const reviewKey = (pid) => `work_review:${pid}`;
  const iso = (secs) => new Date(secs * 1000).toISOString();
  const liveRun = (project) => project?.work_info?.run || null;
  // Um código que este catálogo não conhece (computador mais novo) não aparece cru na tela.
  const known = (text) => /^[a-z]+(?:\.\w+)+$/.test(text) ? "" : text;

  const compact = (n) => new Intl.NumberFormat(LOCALE, { notation: "compact", maximumFractionDigits: 1 }).format(n || 0);
  const dollars = (n) => new Intl.NumberFormat(LOCALE, { style: "currency", currency: "USD" }).format(n || 0);
  // Sem nada lido ainda (ou sem uso achado), não mostra um zero que parece medido.
  const usage = (r) => r?.tokens ? msg("run.usage", { tokens: compact(r.tokens), cost: dollars(r.cost) }) : null;
  const span = (r) => {
    const s = Math.max(0, (r.ended_at || 0) - r.started_at), h = Math.floor(s / 3600), m = Math.round((s % 3600) / 60);
    return h ? msg("time.hm", { h, m: String(m).padStart(2, "0") }) : msg("time.m", { m: Math.max(1, m) });
  };
  const phasesOf = (r) => r.last === 0 ? msg("run.fromOn", { n: r.first }) : r.first === r.last ? msg("run.only", { n: r.first }) : msg("run.range", { first: r.first, last: r.last });

  const RUN_CHIP = { running: "running", waiting: "stopped", done: "done", failed: "failed", stopped: "muted-chip", interrupted: "stopped" };
  const runChip = (status) => chip(known(msg(`run.status.${status}`)) || msg("run.preparing"), RUN_CHIP[status] || "running");
  const STEP_CHIP = { working: "running", check: "stopped", you: "review", pull: "review", done: "done" };
  const stepChip = (w) => chip(known(msg(`work.step.${w.step}`)), STEP_CHIP[w.step] || "muted-chip");

  // A linha do cartão do projeto.
  function summary(project) {
    const r = liveRun(project);
    if (!r) return msg("work.see");
    return r.status === "waiting" ? msg("run.status.waiting") : r.phase ? msg("run.now", { phase: r.phase, done: r.done, total: r.total }) : msg("run.preparing");
  }

  // ---------------- Execução em andamento ----------------

  function stop(k, w, r, button) {
    confirmSheet({ title: msg("run.stopTitle"), text: msg("run.stopText"), ok: msg("run.stopOk"), opener: "run:stop" }).then((yes) => {
      if (!yes) return;
      stopping.add(r.id);
      k.refresh(true);
      const undo = (why) => { stopping.delete(r.id); showError(msg("run.stopFailed", { why })); k.refresh(true); };
      k.ask(w.project, "run_stop", { run: r.id }, `run_stop:${w.project.id}`, () => toast(msg("run.stopSent")), undo).catch((e) => undo(e.message));
    });
    void button;
  }

  const MARK = { done: "check", running: "spark" };
  const taskRow = ([title, status]) => el("li", { className: `run-task ${status}` }, [
    MARK[status] ? icon(MARK[status]) : el("i", { className: "todo", attrs: { "aria-hidden": "true" } }),
    el("span", { textContent: title }),
    el("span", { className: "sr", textContent: ` (${known(msg(`run.task.${status}`)) || msg("run.task.pending")})` }),
  ]);

  function liveCard(k, w, r) {
    const asked = stopping.has(r.id);
    const bar = el("progress", { className: "bar", max: Math.max(1, r.total), attrs: { "aria-label": msg("run.progress") } });
    // A fase atual conta pelas tarefas prontas: a barra anda antes de a fase fechar.
    if (r.phase) bar.value = Math.min(r.total, r.done + (r.tasks_total && r.done < r.total ? 0.9 * r.tasks_done / r.tasks_total : 0));
    const stopBtn = el("button", { type: "button", className: "danger", disabled: asked || !w.on, textContent: asked ? msg("run.stopping") : msg("run.stop"), onclick: (e) => stop(k, w, r, e.currentTarget) });
    stopBtn.dataset.key = "run:stop";
    return el("section", { className: "run-live stack", attrs: { "aria-label": msg("run.live") } }, [
      el("div", { className: "row" }, [runChip(r.status), el("span", { className: "grow" }), clock(iso(r.started_at))]),
      el("div", { className: "stack-sm" }, [
        el("b", { className: "run-title", textContent: r.phase_title ? msg("run.phaseTitle", { n: r.phase, title: r.phase_title }) : r.title }),
        el("span", { className: "muted small-t", textContent: [r.phase_title ? r.title : null, r.branch].filter(Boolean).join(" · ") }),
      ]),
      bar,
      el("div", { className: "muted small-t", textContent: [msg("run.phasesDone", { done: r.done, total: r.total }), r.cycle > 1 ? msg("run.cycle", { n: r.cycle, max: r.cycles }) : null, usage(r)].filter(Boolean).join(" · ") }),
      r.status === "waiting" ? el("div", { className: "warn-box", textContent: msg("run.waitingText") }) : r.activity ? el("div", { className: "now", textContent: r.activity }) : null,
      r.tasks?.length ? disclosure({ key: `${w.project.id}:tarefas-fase`, def: true, title: msg("run.tasks"), meta: el("span", { className: "muted", textContent: `${fmt(r.tasks_done)}/${fmt(r.tasks_total)}` }), body: [
        el("ul", { className: "run-tasks", attrs: { role: "list" } }, r.tasks.map(taskRow)),
        r.tasks_total > r.tasks.length ? el("p", { className: "hint", textContent: msg("run.moreTasks", { n: fmt(r.tasks_total - r.tasks.length) }) }) : null,
      ] }) : null,
      stopBtn,
    ]);
  }

  function runSheet(r) {
    openSheet(() => ({
      title: r.title,
      subtitle: phasesOf(r),
      body: el("div", { className: "pad stack" }, [
        el("div", { className: "f-marks" }, [runChip(r.status)]),
        el("div", { className: "kv" }, [el("span", { className: "label", textContent: msg("task.branch") }), el("span", { className: "mono-t", textContent: r.branch })]),
        r.ended_at ? el("div", { className: "kv" }, [el("span", { className: "label", textContent: msg("run.took") }), el("span", { textContent: span(r) })]) : null,
        el("div", { className: "kv" }, [el("span", { className: "label", textContent: msg("run.used") }), el("span", { textContent: usage(r) || msg("run.noUsage") })]),
        usage(r) ? el("p", { className: "hint", textContent: msg("run.usageHint") }) : null,
        r.reason ? el("div", { className: "label", textContent: msg("run.reason") }) : null,
        r.reason ? el("div", { className: "notes", textContent: r.reason }) : null,
      ]),
    }), { opener: `run:${r.id}` });
  }

  function runRow(r) {
    const b = el("button", { type: "button", className: "task-card", attrs: { "aria-haspopup": "dialog" }, onclick: () => runSheet(r) }, [
      el("span", { className: "t-title clamp2", textContent: r.title }),
      el("span", { className: "muted small-t", textContent: [phasesOf(r), r.ended_at ? ago(iso(r.ended_at)) : null, usage(r)].filter(Boolean).join(" · ") }),
      el("span", { className: "f-marks" }, [runChip(r.status)]),
    ]);
    b.dataset.key = `run:${r.id}`;
    return el("li", {}, [b]);
  }

  // ---------------- Lista ----------------

  function workRow(k, pid, t) {
    const b = el("button", { type: "button", className: "task-card", onclick: () => k.go({ name: "work", pid, id: t.id, tab: "resumo" }) }, [
      el("span", { className: "t-title clamp2", textContent: t.title }),
      el("span", { className: "muted small-t", textContent: known(msg(`work.why.${t.why}`)) }),
      el("span", { className: "f-marks" }, [stepChip(t), t.ask ? chip(msg("ask.title"), "stopped") : null, t.pull ? chip(`PR #${t.pull.number}`, "review") : null, el("span", { className: "branch muted", textContent: t.branch })]),
    ]);
    b.dataset.key = `work:${t.id}`;
    return el("li", {}, [b]);
  }

  function listScreen(k, w) {
    const pid = w.project.id, key = listKey(pid), entry = k.cache.get(key), data = entry?.result;
    const again = () => k.load(pid, "works", key, {}, "", true);
    const body = el("div", { className: "screen-body stack" });
    body.append(...[k.offline(w)].filter(Boolean));
    const live = liveRun(w.project);
    if (live && w.on) body.append(liveCard(k, w, live));
    const up = k.updated(entry, { pending: msg("common.waitingPc"), running: msg("work.reading") });
    if (up) body.append(up);
    const fail = k.failure(entry, again);
    if (fail) body.append(fail);
    const nodes = [k.topbar(msg("work.title"), w.project.name, again, k.busy(entry)), body];
    if (!data) {
      if (!fail) body.append(el("p", { className: "muted loading pad-y", textContent: msg("work.reading") }));
      return nodes;
    }
    const open = (data.works || []).filter((t) => t.step !== "done"), done = (data.works || []).filter((t) => t.step === "done");
    body.append(el("h3", { className: "label", textContent: msg("work.open") }));
    body.append(open.length ? el("ul", { className: "task-list", attrs: { role: "list" } }, open.map((t) => workRow(k, pid, t))) : empty(msg("work.none"), msg("work.noneText")));
    if (done.length) body.append(disclosure({ key: `${pid}:trabalhos-prontos`, title: msg("work.finished"), meta: el("span", { className: "muted", textContent: fmt(done.length) }), body: [el("ul", { className: "task-list", attrs: { role: "list" } }, done.map((t) => workRow(k, pid, t)))] }));
    const past = (data.runs || []).filter((r) => r.ended_at);
    if (past.length) {
      body.append(el("h3", { className: "label", textContent: msg("run.past") }));
      body.append(el("ul", { className: "task-list", attrs: { role: "list" } }, past.map(runRow)));
    }
    body.append(el("p", { className: "hint", textContent: msg("run.startOnPc") }));
    return nodes;
  }

  // ---------------- Um trabalho ----------------

  function reload(k, pid, id) {
    k.load(pid, "work", workKey(pid, id), { id }, `&params->>id=eq.${id}`, true);
  }

  function workScreen(k, w, route) {
    const { pid, id, tab } = route, key = workKey(pid, id), entry = k.cache.get(key);
    const d = entry?.result, t = d || k.cache.get(listKey(pid))?.result?.works?.find((x) => x.id === id);
    const body = el("div", { className: "screen-body stack" });
    const nodes = [k.topbar(msg("work.word"), w.project.name, () => reload(k, pid, id), k.busy(entry)), body];
    body.append(...[k.offline(w)].filter(Boolean));
    if (t) body.append(el("div", { className: "pr-head" }, [
      el("h3", { className: "pr-h", textContent: t.title }),
      el("div", { className: "muted pr-meta" }, [el("span", { className: "branch", textContent: `${t.branch} → ${t.base}` })]),
      el("div", { className: "pr-chips" }, [stepChip(t), t.running ? chip(msg("run.status.running"), "running") : null]),
      el("p", { textContent: known(msg(`work.why.${t.why}`)) }),
    ]));
    const up = k.updated(entry, { pending: msg("common.waitingPc"), running: msg("work.reading") });
    if (up) body.append(up);
    const fail = k.failure(entry, () => reload(k, pid, id));
    if (fail) body.append(fail);
    if (!d) {
      if (!fail) body.append(el("p", { className: "muted loading pad-y", textContent: msg("work.reading") }));
      return nodes;
    }
    const found = d.verdict?.findings?.length;
    const label = { resumo: msg("summary.label"), arquivos: msg("pr.tab.files", { n: fmt(d.changes_total) }), revisao: found != null ? msg("pr.tab.reviewN", { n: fmt(found) }) : msg("pr.tab.review") };
    body.append(el("div", { className: "tabs", attrs: { role: "tablist", "aria-label": msg("work.parts") } }, TABS.map((x) => {
      const b = el("button", { type: "button", className: "tab" + (x === tab ? " on" : ""), textContent: label[x], attrs: { role: "tab", "aria-selected": String(x === tab) }, onclick: () => k.swap({ ...route, tab: x }) });
      b.dataset.key = `wtab:${x}`;
      return b;
    })));
    const panel = el("div", { className: "tab-panel stack", attrs: { role: "tabpanel" } });
    body.append(panel);
    if (tab === "arquivos") panel.append(k.fileList(d.changes || [], d.changes_total, (f) => openFile(k, w, d, f)));
    else if (tab === "revisao") panel.append(...reviewTab(k, w, d));
    else panel.append(...summaryTab(k, w, d));
    return nodes;
  }

  function openFile(k, w, d, f, line = null) {
    // O último commit entra na chave: depois de um commit novo, o diff é pedido de novo.
    k.diffSheet(w, `work_diff:${w.project.id}:${d.id}:${d.ship?.head_sha || d.updated_at}:${f.path}`, "work_diff", { id: d.id, path: f.path }, f, line);
  }

  const fact = (label, value, more) => el("div", { className: "kv" }, [el("span", { className: "label", textContent: label }), el("span", { textContent: [value, more].filter(Boolean).join(" · ") })]);

  // ---------------- Responder à IA ----------------

  const answers = new Map();    // o que foi escrito e ainda não foi enviado, por pergunta

  function askCard(k, w, d) {
    const on = !!w.project.reply_enabled, can = on && d.ask.can;
    const b = can ? el("button", { type: "button", className: "primary big", disabled: !w.on, textContent: msg("ask.reply"), attrs: { "aria-haspopup": "dialog" }, onclick: () => replySheet(k, w, d) }) : null;
    if (b) b.dataset.key = "work:reply";
    return el("section", { className: "ask-card stack", attrs: { "aria-label": msg("ask.title") } }, [
      el("b", { textContent: msg("ask.title") }),
      d.ask.text ? k.md(d.ask.text, 6000) : null,
      b || el("p", { className: "hint", textContent: msg(on ? "ask.onPc" : "ask.off") }),
    ]);
  }

  function replySheet(k, w, d) {
    const pid = w.project.id, q = d.ask, draft = `${d.id}:${q.turn}`;
    const s = { sending: false, error: "" };
    const text = el("textarea", { rows: 6, maxLength: 8000, value: answers.get(draft) || "", placeholder: msg("ask.hint"), attrs: { "aria-label": msg("ask.answer") } });
    text.oninput = () => answers.set(draft, text.value);
    const redraw = () => { document.activeElement?.blur?.(); if (sheet) renderSheet(true); };
    function send() {
      if (!text.value.trim()) { s.error = msg("ask.need"); redraw(); return; }
      s.sending = true; s.error = "";
      redraw();
      const undo = (why) => { s.sending = false; s.error = why || msg("ask.failed"); redraw(); };
      k.ask(w.project, "work_reply", { id: d.id, turn: q.turn, text: text.value.trim() }, `work_reply:${pid}`, () => {
        answers.delete(draft);
        toast(msg("ask.sent"));
        closeSheet();
        k.expire(listKey(pid));
        reload(k, pid, d.id);
      }, undo).catch((e) => undo(e.message));
    }
    openSheet(() => {
      text.disabled = s.sending;
      return {
        title: msg("ask.reply"),
        subtitle: d.title,
        tall: true,
        body: el("div", { className: "pad stack" }, [
          q.text ? k.md(q.text, 6000) : null,
          text,
          el("p", { className: "hint", textContent: msg("ask.sendHint") }),
          s.error ? el("div", { className: "err-box", attrs: { role: "alert" }, textContent: s.error }) : null,
        ]),
        footer: el("div", { className: "row actions" }, [
          el("button", { type: "button", className: "secondary", textContent: msg("common.cancel"), disabled: s.sending, onclick: closeSheet }),
          el("button", { type: "button", className: "primary" + (s.sending ? " busy" : ""), disabled: s.sending || !k.where(pid)?.on, attrs: s.sending ? { "aria-busy": "true" } : {}, onclick: send }, [el("span", { textContent: msg("ask.send") })]),
        ]),
      };
    }, { opener: "work:reply", tall: true });
  }

  function summaryTab(k, w, d) {
    const out = [], ship = d.ship, pull = d.pull;
    if (d.ask) out.push(askCard(k, w, d));
    if (d.task) out.push(fact(msg("work.task"), d.task));
    if (d.issue) out.push(k.extLink(d.issue.url, `Issue #${d.issue.number}`));
    out.push(fact(msg("work.tests"), known(msg(`work.mark.${d.tests}`)), d.tests_label));
    if (d.trial) out.push(fact(msg("work.trial"), known(msg(`work.trialMark.${d.trial}`))));
    out.push(fact(msg("work.review"), known(msg(`work.reviewMark.${d.review}`)), d.findings ? msgN("work.finding", d.findings) : null));
    if (pull) out.push(fact(`PR #${pull.number}`, known(msg(`work.pull.${pull.state}`)), pull.state === "open" ? known(msg(`work.ci.${pull.ci}`)) : null), k.extLink(pull.url, msg("ai.openPrN", { number: pull.number })));
    if (d.files) out.push(el("div", { className: "warn-box", textContent: msgN("work.dirty", d.files) }));
    if (d.running) out.push(el("div", { className: "warn-box", textContent: msg("work.running") }));
    if (d.ship_error) out.push(el("div", { className: "warn-box", textContent: d.ship_error }));
    if (ship && pull?.state !== "merged") {
      const sendOnly = !!ship.pull, nothing = sendOnly ? !ship.unsent : !ship.commits.length;
      const b = el("button", { type: "button", className: "primary big", disabled: !w.on || d.running || nothing, attrs: { "aria-haspopup": "dialog" }, onclick: () => shipSheet(k, w, d) }, [icon("pr"), el("span", { textContent: sendOnly ? msg("work.send", { number: ship.pull.number }) : msg("work.prepare") })]);
      b.dataset.key = "work:ship";
      out.push(b);
      if (nothing) out.push(el("p", { className: "hint", textContent: msg(sendOnly ? "work.allSent" : "work.noCommits") }));
    }
    return out.filter(Boolean);
  }

  // ---------------- Revisão por outra IA ----------------

  function startReview(k, w, d, button) {
    const pid = w.project.id;
    act(async () => {
      await k.ask(w.project, "work_review", { id: d.id }, reviewKey(pid), () => { toast(msg("work.reviewReady")); reload(k, pid, d.id); }, (why, status) => { if (status !== "cancelled") toast(msg("work.reviewUnfinished")); });
    }, { button, ok: msg("work.reviewAsked") });
  }

  function reviewTab(k, w, d) {
    const out = [], pid = w.project.id, last = k.cache.get(reviewKey(pid)), live = last && k.live(last) ? last : null;
    if (live) {
      const mine = live.params?.id === d.id;
      if (!mine) out.push(el("div", { className: "warn-box", textContent: msg("work.otherReview") }));
      else return [el("div", { className: "review-live stack", attrs: { "aria-live": "polite" } }, [
        el("div", { className: "row" }, [chip(live.status === "pending" ? msg("state.queued") : msg("review.reviewing"), "running"), el("span", { className: "grow" }), clock(live.started_at || live.created_at)]),
        el("progress", { className: "bar", attrs: { "aria-label": msg("review.progress") } }),
        el("button", { type: "button", className: "danger", textContent: live.cancel_requested ? msg("common.canceling") : msg("common.cancel"), disabled: !!live.cancel_requested, onclick: (e) => k.cancel(live, reviewKey(pid), e.currentTarget) }),
      ]), el("p", { className: "hint", textContent: msg("review.runsOnPc") })];
    }
    if (last && last.params?.id === d.id && ["failed", "expired"].includes(last.status)) out.push(el("div", { className: "err-box", textContent: last.error || msg("work.reviewUnfinished") }));
    const v = d.verdict;
    const run = (label, cls) => {
      const b = el("button", { type: "button", className: `${cls} big`, disabled: !w.on || !!live || d.running || !d.folder, onclick: (e) => startReview(k, w, d, e.currentTarget) }, [icon("spark"), el("span", { textContent: label })]);
      b.dataset.key = "work:review";
      return b;
    };
    if (!v) {
      out.push(el("div", { className: "empty-review stack" }, [
        el("b", { textContent: msg("work.notReviewed") }),
        el("p", { className: "muted", textContent: msg("work.reviewIntro") }),
        d.using ? el("p", { className: "muted", textContent: msg("review.using", { using: d.using }) }) : null,
        run(msg("work.reviewRun"), "primary"),
      ]));
      return out;
    }
    if (d.review === "stale") out.push(el("div", { className: "warn-box", textContent: msg("work.why.review_stale") }));
    if (v.summary) out.push(el("div", { className: "label", textContent: msg("review.opinion") }), k.md(v.summary, 8000));
    out.push(el("div", { className: "muted small-t", textContent: [v.provider, v.model, ago(iso(v.created_at))].filter(Boolean).join(" · ") }));
    if (v.unparsed?.length) out.push(el("div", { className: "warn-box", textContent: msg("review.unparsed") }));
    if (!v.findings.length) out.push(empty(msg("review.nothing"), msg("work.nothingText")));
    else out.push(el("ul", { className: "finding-list", attrs: { role: "list" } }, v.findings.map((f) => {
      const place = f.file ? `${f.file}${f.line != null ? `:${f.line}` : ""}` : "";
      const b = el("button", { type: "button", className: "finding-body", attrs: { "aria-haspopup": "dialog" }, onclick: () => findingSheet(k, w, d, f, place) }, [
        el("span", { className: "f-title clamp2", textContent: f.title || f.description || msg("review.findingWord") }),
        place ? el("span", { className: "f-place", textContent: place }) : null,
        el("span", { className: "f-marks" }, [el("span", { className: `sev-tag ${f.severity}`, textContent: k.sevName(f.severity) })]),
      ]);
      b.dataset.key = `wfinding:${f.index}`;
      return el("li", { className: `finding-row ${f.severity}` }, [b]);
    })));
    out.push(run(msg("review.again"), "secondary"));
    return out;
  }

  function findingSheet(k, w, d, f, place) {
    const file = (d.changes || []).find((x) => x.path === f.file);
    openSheet(() => ({
      title: f.title || msg("review.findingWord"),
      subtitle: [k.sevName(f.severity), place].filter(Boolean).join(" · "),
      tall: true,
      body: el("div", { className: "pad stack" }, [
        f.description ? k.md(f.description, 8000) : null,
        f.suggestion ? el("div", { className: "label", textContent: msg("review.suggestion") }) : null,
        f.suggestion ? k.md(f.suggestion, 8000) : null,
      ]),
      footer: file ? el("div", { className: "row actions" }, [el("button", { type: "button", className: "secondary", textContent: msg("review.seeDiff"), onclick: () => openFile(k, w, d, file, f.line) })]) : null,
    }), { opener: `wfinding:${f.index}`, tall: true });
  }

  // ---------------- Preparar o PR ----------------

  function shipSheet(k, w, d) {
    const p = d.ship, pid = w.project.id, sendOnly = !!p.pull;
    const s = { sending: false, done: null, error: "", draft: false, leave: false };
    const title = el("textarea", { rows: 2, maxLength: 200, className: "title-area", value: p.title || "", attrs: { "aria-label": msg("work.prTitle") } });
    title.oninput = () => { if (/\n/.test(title.value)) title.value = title.value.replace(/\n/g, " "); };
    const text = el("textarea", { rows: 7, maxLength: 60000, value: p.body || "", attrs: { "aria-label": msg("work.prBody") } });
    const redraw = () => { document.activeElement?.blur?.(); if (sheet) renderSheet(true); };
    const box = (key, label, cls = "check") => {
      const input = el("input", { type: "checkbox", checked: s[key], disabled: s.sending });
      input.onchange = () => { s[key] = input.checked; redraw(); };
      return el("label", { className: cls }, [input, el("span", { textContent: label })]);
    };
    function send() {
      if (!sendOnly && !title.value.trim()) { s.error = msg("work.titleNeed"); redraw(); return; }
      s.sending = true; s.error = "";
      redraw();
      const undo = (why) => { s.sending = false; s.error = why; redraw(); };
      k.ask(w.project, "work_ship", { id: d.id, token: p.token, title: title.value.trim(), body: text.value.trim(), draft: s.draft, leave_out: s.leave }, `work_ship:${pid}`, (result) => {
        s.sending = false; s.done = result?.pull || {};
        toast(msg("work.shipped"));
        redraw();
        reload(k, pid, d.id);
        k.expire(listKey(pid)); k.expire(`list:${pid}`);
      }, undo).catch((e) => undo(e.message));
    }
    openSheet(() => {
      title.disabled = text.disabled = s.sending;
      if (s.done) return {
        title: msg("work.shipped"),
        subtitle: p.place,
        body: el("div", { className: "pad stack" }, [el("p", { className: "sheet-text-plain", textContent: s.done.number ? `PR #${s.done.number}` : "" }), k.extLink(s.done.url, msg("ai.openPrN", { number: s.done.number }))]),
        footer: el("div", { className: "row actions" }, [el("button", { type: "button", className: "secondary", textContent: msg("common.close"), onclick: closeSheet })]),
      };
      const blocked = s.sending || !k.where(pid)?.on || (p.dirty.length > 0 && !s.leave);
      return {
        title: sendOnly ? msg("work.send", { number: p.pull.number }) : msg("work.prepare"),
        subtitle: p.place,
        tall: true,
        body: el("div", { className: "pad stack" }, [
          el("div", { className: "dest" }, [el("span", { className: "label", textContent: msg("comment.goesTo") }), el("b", { textContent: `${p.branch} → ${p.base}` }), el("span", { className: "muted", textContent: [p.place, msgN("common.commit", sendOnly ? p.unsent : p.commits.length)].filter(Boolean).join(" · ") })]),
          p.behind ? el("div", { className: "warn-box", textContent: msg("work.behind") }) : null,
          p.base_missing ? el("div", { className: "warn-box", textContent: msg("work.baseMissing", { base: p.base }) }) : null,
          d.tests !== "ok" && d.tests !== "none" ? el("div", { className: "warn-box", textContent: msg("work.testsWarn", { state: known(msg(`work.mark.${d.tests}`)) }) }) : null,
          p.dirty.length ? box("leave", msgN("work.leaveOut", p.dirty.length), "check warn-box") : null,
          sendOnly ? null : el("div", { className: "label", textContent: msg("work.prTitle") }),
          sendOnly ? null : title,
          sendOnly ? null : el("div", { className: "label", textContent: msg("work.prBody") }),
          sendOnly ? null : text,
          sendOnly ? null : box("draft", msg("work.draft")),
          el("p", { className: "hint", textContent: msg("work.shipHint") }),
          s.error ? el("div", { className: "err-box", attrs: { role: "alert" }, textContent: s.error }) : null,
        ]),
        footer: el("div", { className: "row actions" }, [
          el("button", { type: "button", className: "secondary", textContent: msg("common.cancel"), disabled: s.sending, onclick: closeSheet }),
          el("button", { type: "button", className: "primary" + (s.sending ? " busy" : ""), disabled: blocked, attrs: s.sending ? { "aria-busy": "true" } : {}, onclick: send }, [el("span", { textContent: sendOnly ? msg("work.sendOk") : msg("work.shipOk") })]),
        ]),
      };
    }, { opener: "work:ship", tall: true });
  }

  // ---------------- Dados ----------------

  // Pede o que a tela precisa. Quando uma execução começa ou termina, a lista é pedida de novo.
  function kick(k, w, route, maxAge) {
    const pid = w.project.id, now = liveRun(w.project)?.id || 0, before = lastLive.get(pid);
    lastLive.set(pid, now);
    const changed = before !== undefined && before !== now;
    if (route.name === "works") k.load(pid, "works", listKey(pid), {}, "", changed, maxAge);
    else {
      k.load(pid, "work", workKey(pid, route.id), { id: route.id }, `&params->>id=eq.${route.id}`, changed, maxAge);
      k.resume(pid, "work_review", reviewKey(pid), () => reload(k, pid, route.id));
    }
  }

  function clear() { stopping.clear(); lastLive.clear(); answers.clear(); }

  return {
    TABS, summary, kick, clear,
    keys: (route) => route.name === "works" ? [listKey(route.pid)] : [workKey(route.pid, route.id), reviewKey(route.pid)],
    snapshot: (project) => [project?.work_enabled, project?.reply_enabled, liveRun(project), [...stopping]],
    screen: (k, w, route) => route.name === "works" ? listScreen(k, w) : workScreen(k, w, route),
  };
})();
