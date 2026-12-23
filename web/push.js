// Avisos no celular com o app fechado (Web Push). O computador envia; aqui o aparelho só se
// inscreve, escolhe os tipos de aviso e pede um teste. Usa ui.js e app.js.
//
// A assinatura (endereço do serviço de push e as chaves do aparelho) fica no Supabase, visível
// só para a sua conta. O aviso diz só o tipo e o projeto, nunca código, comando ou arquivo.
"use strict";

const PUSH = (() => {
  const TYPES = [
    ["ia", "IA concluída ou com falha"],
    ["aprovacao", "Aprovação esperando"],
    ["pr_revisao", "PR pedindo sua revisão"],
    ["resumo", "Resumo do dia"],
    ["acesso_total", "Acesso total expirou ou foi parado"],
  ];
  // O banco de antes do resumo recusa a preferência dele.
  const types = () => TYPES.filter(([key]) => key !== "resumo" || DIGEST.supported());
  const KEY_RE = /^B[A-Za-z0-9_-]{86}$/;
  const AUTH_RE = /^[A-Za-z0-9_-]{22}$/;

  // config: { vapid_public_key } do computador; row: a assinatura deste aparelho no servidor.
  const st = { loaded: false, config: null, row: null, sub: null, checkedAt: 0, error: "", busy: "", testAt: 0 };

  const supported = () => "serviceWorker" in navigator && "PushManager" in window && "Notification" in window;
  const iOS = () => /iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  const standalone = () => navigator.standalone === true || matchMedia("(display-mode: standalone)").matches;

  function b64ToBytes(text) {
    const b64 = text.replace(/-/g, "+").replace(/_/g, "/");
    const raw = atob(b64 + "=".repeat((4 - (b64.length % 4)) % 4));
    return Uint8Array.from(raw, (c) => c.charCodeAt(0));
  }

  // Nome curto do aparelho, para reconhecer na lista (sem nada pessoal).
  function deviceLabel() {
    const ua = navigator.userAgent;
    const os = /Android/.test(ua) ? "Android" : iOS() ? "iPhone/iPad" : /Windows/.test(ua) ? "Windows" : /Mac/.test(ua) ? "Mac" : /Linux/.test(ua) ? "Linux" : "Aparelho";
    const browser = /Edg\//.test(ua) ? "Edge" : /Firefox\//.test(ua) ? "Firefox" : /Chrome\//.test(ua) ? "Chrome" : /Safari\//.test(ua) ? "Safari" : "navegador";
    return `${os} · ${browser}`;
  }

  async function registration() {
    return (await navigator.serviceWorker.getRegistration()) || null;
  }

  // Lê o estado (a cada minuto, ou na hora depois de uma ação).
  async function load(force = false) {
    if (!session || !supported()) { st.loaded = true; return; }
    if (!force && Date.now() - st.checkedAt < 60_000) return;
    st.checkedAt = Date.now();
    try {
      const [config] = await rest("push_config?select=vapid_public_key,updated_at");
      st.config = config && KEY_RE.test(config.vapid_public_key || "") ? config : null;
      const reg = await registration();
      st.sub = reg ? await reg.pushManager.getSubscription() : null;
      st.row = null;
      if (st.sub) {
        const rows = await rest("push_subscriptions?select=id,endpoint,prefs,label,server_key,last_ok_at,test_requested_at,tested_at");
        st.row = rows.find((r) => r.endpoint === st.sub.endpoint) || null;
      }
      st.error = "";
    } catch (e) {
      st.error = e.message;
    }
    st.loaded = true;
    redraw();
  }

  function redraw() {
    const old = document.getElementById("avisos");
    if (!old) return;
    if (old.contains(document.activeElement) && document.activeElement?.tagName === "INPUT" && st.busy) return;
    old.replaceWith(card());
  }

  async function run(label, work, ok) {
    if (st.busy) return;
    st.busy = label;
    st.error = "";
    showError();
    redraw();
    try {
      await work();
      if (ok) toast(ok);
    } catch (e) {
      st.error = e.message || "Não deu certo.";
    }
    st.busy = "";
    await load(true);
  }

  // Ativar: tem de vir de um toque (o navegador só pede permissão assim).
  function activate() {
    run("activate", async () => {
      const permission = await Notification.requestPermission();
      if (permission !== "granted") throw new Error(permission === "denied" ? "As notificações foram bloqueadas para este site. Libere nas configurações do navegador." : "Permissão de notificação não concedida.");
      const reg = await navigator.serviceWorker.register("sw.js");
      await navigator.serviceWorker.ready;
      const key = st.config.vapid_public_key;
      let sub = await reg.pushManager.getSubscription();
      // Assinatura antiga com a chave de outro computador: troca.
      if (sub && st.row?.server_key !== key) { await sub.unsubscribe().catch(() => {}); sub = null; }
      if (!sub) sub = await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: b64ToBytes(key) });
      const json = sub.toJSON();
      const p256dh = json.keys?.p256dh || "", auth = json.keys?.auth || "";
      if (!/^https:\/\/\S+$/.test(json.endpoint || "") || !KEY_RE.test(p256dh) || !AUTH_RE.test(auth)) {
        await sub.unsubscribe().catch(() => {});
        throw new Error("Este navegador devolveu uma assinatura que não reconheço.");
      }
      const rows = await rest("push_subscriptions?select=id,endpoint");
      for (const r of rows.filter((r) => r.endpoint === json.endpoint)) await rest(`push_subscriptions?id=eq.${r.id}`, "DELETE");
      await rest("push_subscriptions", "POST", {
        endpoint: json.endpoint, p256dh, auth, server_key: key, label: deviceLabel(),
        prefs: Object.fromEntries(types().map(([key]) => [key, true])),
      });
    }, "Avisos ativados neste aparelho");
  }

  function deactivate() {
    run("deactivate", async () => {
      if (st.row) await rest(`push_subscriptions?id=eq.${st.row.id}`, "DELETE");
      await st.sub?.unsubscribe().catch(() => {});
    }, "Avisos desativados neste aparelho");
  }

  function sendTest() {
    run("test", async () => {
      await rest(`push_subscriptions?id=eq.${st.row.id}`, "PATCH", { test_requested_at: new Date().toISOString() });
      st.testAt = Date.now();
    }, "Teste pedido ao computador");
  }

  function setPref(key, on) {
    const prefs = { ...(st.row?.prefs || {}), [key]: on };
    run("pref", () => rest(`push_subscriptions?id=eq.${st.row.id}`, "PATCH", { prefs }), on ? "Aviso ligado" : "Aviso desligado");
  }

  // Ao sair da conta: este aparelho para de receber (apaga a assinatura e desinscreve).
  async function beforeSignOut() {
    try {
      const reg = supported() ? await registration() : null;
      const sub = reg ? await reg.pushManager.getSubscription() : null;
      if (sub && session) {
        const rows = await rest("push_subscriptions?select=id,endpoint");
        for (const r of rows.filter((r) => r.endpoint === sub.endpoint)) await rest(`push_subscriptions?id=eq.${r.id}`, "DELETE");
      }
      await sub?.unsubscribe();
    } catch { /* sem internet: o computador apaga a assinatura quando ela morrer (410) */ }
    st.row = null; st.sub = null; st.config = null; st.loaded = false; st.checkedAt = 0;
  }

  function state() {
    if (!supported()) return "unsupported";
    if (iOS() && !standalone()) return "ios";
    if (!st.loaded) return "loading";
    if (!st.config) return "off";
    if (Notification.permission === "denied") return "denied";
    if (st.sub && st.row && st.row.server_key === st.config.vapid_public_key) return "on";
    return "ready";
  }

  function card() {
    const s = state();
    const meta = { on: ["Ativados", "done"], ready: ["Desligados", "muted-chip"], off: ["Desligados no computador", "muted-chip"], denied: ["Bloqueados", "failed"] }[s];
    const body = [];
    const line = (text, cls = "muted") => el("p", { className: cls, textContent: text });
    if (s === "unsupported") body.push(line("Este navegador não recebe avisos com o app fechado."));
    else if (s === "ios") {
      body.push(line("No iPhone, os avisos só funcionam com o SheepDesk na tela de início."));
      body.push(line("No Safari, toque em Compartilhar › Adicionar à Tela de Início e abra por lá.", "hint"));
    } else if (s === "loading") body.push(el("p", { className: "muted loading", textContent: "Conferindo…" }));
    else if (s === "off") body.push(line("Ligue “Avisos no celular” no SheepDesk do computador, em Acesso remoto. Depois, volte aqui para ativar."));
    else if (s === "denied") body.push(line("As notificações estão bloqueadas para este site. Libere nas configurações do navegador e volte aqui."));
    else if (s === "ready") {
      body.push(line("Receba um aviso mesmo com o app fechado quando a IA terminar, uma aprovação estiver esperando ou um PR pedir sua revisão, e o resumo do dia no horário escolhido."));
      const b = el("button", { type: "button", className: "primary big" + (st.busy === "activate" ? " busy" : ""), disabled: !!st.busy, onclick: activate }, [icon("bell"), el("span", { textContent: "Ativar notificações" })]);
      b.dataset.key = "push:activate";
      body.push(b);
      body.push(line("O aviso traz só o tipo e o nome do projeto (no resumo, só contagens), nunca código, comando ou arquivo.", "hint"));
    } else {
      body.push(el("div", { className: "row" }, [icon("bell"), el("span", { className: "grow", textContent: "Ativados neste aparelho" })]));
      const prefs = st.row.prefs || {};
      body.push(el("div", { className: "push-prefs", attrs: { role: "group", "aria-label": "Quais avisos receber" } }, types().map(([key, label]) => {
        const box = el("input", { type: "checkbox", checked: prefs[key] !== false, disabled: !!st.busy });
        box.dataset.key = `push:${key}`;
        box.onchange = () => setPref(key, box.checked);
        return el("label", { className: "check" }, [box, el("span", { textContent: label })]);
      })));
      const tested = st.row.tested_at && st.row.test_requested_at && st.row.tested_at >= st.row.test_requested_at;
      const waiting = st.row.test_requested_at && !tested;
      if (waiting) body.push(line("Teste pedido. O computador envia em alguns segundos (precisa estar ligado).", "hint"));
      else if (tested && Date.now() - Date.parse(st.row.tested_at) < 10 * 60_000) body.push(line("Teste enviado pelo computador. Não chegou? Confira se as notificações do navegador estão ligadas.", "hint"));
      const testBtn = el("button", { type: "button", className: "secondary" + (st.busy === "test" ? " busy" : ""), disabled: !!st.busy || Date.now() - st.testAt < 30_000, onclick: sendTest }, [el("span", { textContent: "Enviar teste" })]);
      testBtn.dataset.key = "push:test";
      const offBtn = el("button", { type: "button", className: "danger" + (st.busy === "deactivate" ? " busy" : ""), disabled: !!st.busy, onclick: deactivate }, [el("span", { textContent: "Desativar" })]);
      offBtn.dataset.key = "push:off";
      body.push(el("div", { className: "row actions" }, [testBtn, offBtn]));
    }
    if (st.error) body.push(el("div", { className: "err-box", attrs: { role: "alert" }, textContent: st.error }));
    const section = el("section", { className: "card notices", id: "avisos", attrs: { "aria-label": "Avisos no celular" } }, [
      disclosure({ key: "avisos", def: s === "ready", title: "Avisos no celular", meta: meta ? chip(meta[0], meta[1]) : null, body }),
    ]);
    return section;
  }

  // Tocar num aviso com o app aberto: o service worker manda a tela para abrir.
  if ("serviceWorker" in navigator) {
    navigator.serviceWorker.addEventListener("message", (event) => {
      if (event.data?.type === "sheepdesk-open" && typeof event.data.url === "string" && typeof PR !== "undefined") PR.openLink(event.data.url);
    });
  }

  return { card, load, beforeSignOut, get state() { return state(); } };
})();
