// Verificação em duas etapas: o código no login e ativar/desativar pelo celular.
//
// Quem exige a segunda etapa é o banco (sheepdesk_mfa_ok). O login só com a senha, numa conta que
// tem autenticador, fica nesta aba por 10 minutos esperando o código e nunca vira a sessão salva.
// O segredo do autenticador só existe na folha aberta: não é guardado nem escrito em lugar nenhum.
"use strict";

const MFA = (() => {
  const WAITING = "sheepdesk-codigo";
  const PATIENCE = 600_000;
  const UUID = /^[0-9a-f-]{36}$/;
  // Código de erro do Auth -> texto (só os que o usuário pode resolver).
  const errorText = (code) => ({
    mfa_verification_failed: msg("mfa.wrong"),
    mfa_challenge_expired: msg("mfa.expired"),
    mfa_ip_address_mismatch: msg("mfa.moved"),
    mfa_totp_enroll_not_enabled: msg("mfa.disabled"),
    mfa_totp_verify_not_enabled: msg("mfa.disabled"),
    too_many_enrolled_mfa_factors: msg("mfa.tooMany"),
  })[code];
  // "on", "off" ou "" (ainda não se sabe).
  const st = { known: "", at: 0 };

  async function call(method, path, access, body) {
    const res = await fetch(`${URL_BASE}/auth/v1/${path}`, {
      method,
      headers: { apikey: KEY, authorization: `Bearer ${access}`, "content-type": "application/json" },
      body: body && JSON.stringify(body),
    });
    const data = await res.json().catch(() => ({}));
    if (res.ok) return data;
    const code = data.error_code || data.code;
    const error = new Error(errorText(code) || (res.status === 429 ? msg("mfa.rate") : data.msg || msg("err.status", { status: res.status })));
    error.code = code;
    error.status = res.status;
    throw error;
  }

  const claims = (token) => { try { return JSON.parse(atob(token.split(".")[1].replace(/-/g, "+").replace(/_/g, "/"))); } catch { return {}; } };
  const verified = (user) => (user?.factors || []).filter((f) => f.status === "verified");
  const done = (token) => claims(token).aal === "aal2";

  // Esta resposta do Auth ainda precisa do código?
  const needsCode = (data) => verified(data.user).length > 0 && !done(data.access_token);

  function wait(access, user) {
    const factors = verified(user).filter((f) => f.factor_type === "totp" && UUID.test(f.id)).map((f) => f.id);
    if (!factors.length) throw new Error(msg("mfa.unsupported"));
    // Só nesta aba: trocar para o autenticador pode recarregar a página, e a senha não é pedida de novo.
    sessionStorage.setItem(WAITING, JSON.stringify({ access, factors, at: Date.now(), url: URL_BASE }));
  }

  function waiting() {
    let w = null;
    try { w = JSON.parse(sessionStorage.getItem(WAITING) || "null"); } catch { /* estragado */ }
    if (w && w.url === URL_BASE && Date.now() - w.at < PATIENCE) return w;
    sessionStorage.removeItem(WAITING);
    return null;
  }
  const forget = () => sessionStorage.removeItem(WAITING);

  function cleanCode(text) {
    const code = text.replace(/\s/g, "");
    if (!/^\d{6}$/.test(code)) throw new Error(msg("mfa.sixDigits"));
    return code;
  }

  // Confere o código e devolve a sessão nova. Com mais de um autenticador, tenta cada um.
  async function verify(access, factors, text) {
    const code = cleanCode(text);
    let last;
    for (const id of factors) {
      const challenge = await call("POST", `factors/${id}/challenge`, access, {});
      try {
        return await call("POST", `factors/${id}/verify`, access, { challenge_id: challenge.id, code });
      } catch (e) {
        if (e.code !== "mfa_verification_failed") throw e;
        last = e;
      }
    }
    throw last;
  }

  // Segundo passo do login.
  async function confirm(text) {
    cleanCode(text);
    const w = waiting();
    if (!w) throw Object.assign(new Error(msg("mfa.loginExpired")), { restart: true });
    try {
      saveSession(await verify(w.access, w.factors, text));
    } catch (e) {
      if (e.status === 401 || e.status === 403) { forget(); e.message = msg("mfa.loginExpired"); e.restart = true; }
      throw e;
    }
    forget();
    st.known = "on";
  }

  // O banco recusou a sessão salva: ela é de antes da segunda etapa. Se o Auth ainda a reconhece,
  // basta o código; senão (o normal: ativar encerra as outras sessões), senha e código.
  let stepping = null;
  function stepUp(access) {
    return stepping ??= (async () => {
      let user = null;
      try { user = await call("GET", "user", access); } catch (e) { if (!e.status) return; /* sem internet: tenta no próximo ciclo */ }
      if (!session || session.access !== access) return;
      signOut();
      try { if (user && verified(user).length) { wait(access, user); render(); return; } } catch (e) { showError(e.message); return; }
      showError(msg("mfa.nowRequired"));
    })().finally(() => { stepping = null; });
  }

  async function load(force = false) {
    if (!session || (!force && Date.now() - st.at < 600_000)) return;
    st.at = Date.now();
    try {
      st.known = verified(await call("GET", "user", await access())).length ? "on" : "off";
    } catch { st.at = 0; }
    redraw();
  }

  function redraw() {
    const old = document.getElementById("duas-etapas");
    if (old) old.replaceWith(card());
  }

  const codeInput = (value, oninput) => el("input", {
    type: "text", className: "code-input", value, maxLength: 7, placeholder: "000000", oninput: (e) => oninput(e.target.value),
    attrs: { inputmode: "numeric", autocomplete: "one-time-code", pattern: "[0-9 ]*", "aria-label": msg("code.field") },
  });

  // Folha com um campo de código e um botão; o erro aparece dentro dela.
  function codeSheet({ title, intro, ok, cls, work, onClose }) {
    let code = "", error = "", busy = false;
    const go = async () => {
      if (busy) return;
      busy = true; error = "";
      renderSheet(true);
      const mine = sheet;
      try {
        await work(code);
        if (sheet === mine) closeSheet();
        await load(true);
        toast(ok.toast);
      } catch (e) { error = e.message; code = ""; }
      busy = false;
      if (sheet === mine && error) { renderSheet(true); document.querySelector("#sheet .code-input")?.focus(); }
    };
    openSheet(() => ({
      title,
      body: el("div", { className: "stack pad" }, [
        ...intro(),
        el("label", { className: "field" }, [el("span", { textContent: msg("code.field") }), codeInput(code, (v) => { code = v; })]),
        error ? el("div", { className: "err-box", attrs: { role: "alert" }, textContent: error }) : null,
        el("button", { type: "button", className: `${cls} big${busy ? " busy" : ""}`, disabled: busy, onclick: go }, [el("span", { textContent: ok.label })]),
      ]),
    }), { opener: "mfa", onClose });
  }

  async function activate(button) {
    const yes = await confirmSheet({ title: msg("mfa.onTitle"), ok: msg("mfa.continue"), danger: false, opener: "mfa",
      text: msg("mfa.onText") });
    if (!yes) return;
    // A folha da confirmação ainda está fechando (histórico do navegador).
    await new Promise((r) => setTimeout(r, 350));
    let made;
    act(async () => {
      if (!schema.ok) throw new Error(msg("mfa.dbFirst"));
      const token = await access();
      const user = await call("GET", "user", token);
      if (verified(user).length) { await load(true); throw new Error(msg("mfa.already")); }
      for (const f of user.factors || []) if (f.status === "unverified" && f.friendly_name === "SheepDesk" && UUID.test(f.id)) await call("DELETE", `factors/${f.id}`, token);
      made = await call("POST", "factors", token, { factor_type: "totp", friendly_name: "SheepDesk", issuer: "SheepDesk" });
      const { secret, uri } = made.totp || {};
      if (!UUID.test(made.id || "") || !/^[A-Z2-7]{16,128}$/.test(secret || "") || !/^otpauth:\/\/totp\//.test(uri || "")) throw new Error(msg("mfa.badEnroll"));
      codeSheet({
        title: msg("mfa.enroll"), cls: "primary", ok: { label: msg("mfa.confirmOn"), toast: msg("mfa.isOn") },
        intro: () => [
          el("p", { className: "muted", textContent: msg("mfa.step1") }),
          el("a", { className: "button-link secondary big", href: uri }, [el("span", { textContent: msg("mfa.openApp") }), icon("external")]),
          el("p", { className: "muted", textContent: msg("mfa.orCopy") }),
          el("code", { className: "secret", textContent: secret.match(/.{1,4}/g).join(" ") }),
          el("button", { type: "button", className: "secondary", textContent: msg("mfa.copy"), onclick: () => navigator.clipboard.writeText(secret).then(() => toast(msg("mfa.copied")), () => showError(msg("mfa.copyFailed"))) }),
          el("p", { className: "muted", textContent: msg("mfa.step2") }),
        ],
        work: async (code) => saveSession(await verify(await access(), [made.id], code)),
        onClose: () => { made = null; },
      });
    }, { button });
  }

  function deactivate() {
    codeSheet({
      title: msg("mfa.offTitle"), cls: "danger-solid", ok: { label: msg("push.deactivate"), toast: msg("mfa.isOff") },
      intro: () => [el("p", { className: "muted", textContent: msg("mfa.offText") })],
      work: async (code) => {
        const factors = verified(await call("GET", "user", await access())).filter((f) => f.factor_type === "totp" && UUID.test(f.id)).map((f) => f.id);
        if (!factors.length) return;
        saveSession(await verify(await access(), factors, code));
        for (const id of factors) await call("DELETE", `factors/${id}`, session.access);
        session.until = 0; // o próximo token já vem com o nível certo
      },
    });
  }

  function card() {
    const on = st.known === "on";
    const full = latest.some((m) => m.remote_projects.some((p) => p.ai_modes));
    const line = (text, cls = "muted") => el("p", { className: cls, textContent: text });
    const body = on
      ? [line(msg("mfa.onInfo")), el("button", { type: "button", className: "secondary", textContent: msg("push.deactivate"), onclick: deactivate })]
      : [
        full ? line(msg("mfa.fullRisk"), "warn") : null,
        line(msg("mfa.why")),
        el("button", { type: "button", className: "primary big", onclick: (e) => activate(e.currentTarget) }, [el("span", { textContent: msg("mfa.turnOn") })]),
      ];
    const meta = on ? chip(msg("mfa.active"), "done") : st.known === "off" ? chip(msg("mfa.inactive"), full ? "failed" : "muted-chip") : null;
    const section = el("section", { className: "card notices", id: "duas-etapas", hidden: !st.known, attrs: { "aria-label": msg("mfa.title") } }, [
      disclosure({ key: "duas-etapas", def: st.known === "off" && full, title: msg("mfa.short"), meta, body }),
    ]);
    section.querySelector(".disc-btn").dataset.key = "mfa";
    return section;
  }

  function signedOut() { st.known = ""; st.at = 0; }

  return { needsCode, wait, waiting, forget, confirm, stepUp, load, card, signedOut };
})();
