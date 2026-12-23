//! Verificação em duas etapas da conta do acesso remoto (TOTP, pelo MFA do Supabase Auth):
//! ativar, desativar, pedir o código no login e parar tudo quando a sessão deste computador deixa
//! de valer. Quem exige a segunda etapa é o banco (`sheepdesk_mfa_ok`); aqui ela só é cumprida.
//!
//! O segredo do autenticador passa direto do Auth para a tela: não é guardado, anotado na
//! auditoria nem repetido em mensagem de erro. Sessão só com senha, numa conta com segunda etapa,
//! fica na memória até o código chegar e nunca vai para o cofre.
//!
//! Submódulo de `remote`. A conexão da organização (`crate::org`) usa as mesmas peças do Auth.

use super::*;

/// Código com que o banco recusa uma sessão sem a segunda etapa.
const REFUSED: &str = "PT403";
const NAME: &str = "SheepDesk";
/// Senha digitada e código nunca enviado: a espera acaba.
pub(crate) const PATIENCE: Duration = Duration::from_secs(600);
pub(crate) const START_OVER: crate::i18n::Msg = msg!("O login expirou antes do código. Digite o e-mail e a senha de novo.", "The login expired before the code. Enter the email and password again.");
const ENDED: crate::i18n::Msg = msg!("A sessão deste computador terminou. Entre de novo em Acesso remoto.", "This computer's session ended. Sign in again in Remote access.");
const TWO_STEPS: crate::i18n::Msg = msg!("Esta conta pede verificação em duas etapas. Entre de novo em Acesso remoto, com o código do autenticador.", "This account requires two-step verification. Sign in again in Remote access, with the code from the authenticator.");

/// Por que a sessão deste computador deixou de valer.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Lost {
    /// A conta tem segunda etapa e esta sessão não passou por ela.
    TwoSteps,
    /// O Auth encerrou a sessão (saída em outro aparelho, segunda etapa ativada, usuário apagado).
    Ended,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mfa {
    #[default]
    Unknown,
    On,
    Off,
}

/// Login com a senha aceita, esperando o código.
#[derive(Clone)]
struct Waiting {
    server: Server,
    access: String,
    factors: Vec<String>,
    email: String,
    name: String,
    since: Instant,
}

#[derive(Clone, Default)]
pub(super) struct State {
    lost: Arc<Mutex<Option<Lost>>>,
    known: Arc<Mutex<Mfa>>,
    waiting: Arc<Mutex<Option<Waiting>>>,
}

/// Erro do Auth, com o código que diz o que fazer.
#[derive(Debug)]
pub(crate) struct AuthError {
    pub status: u16,
    pub code: String,
    pub text: String,
}

impl AuthError {
    /// A sessão acabou de vez: insistir não adianta. O resto (rede, 429, 5xx) é passageiro.
    pub(crate) fn is_final(&self) -> bool {
        matches!(self.status, 400 | 401 | 403)
            && matches!(
                self.code.as_str(),
                "refresh_token_not_found" | "refresh_token_already_used" | "session_not_found" | "session_expired" | "user_not_found" | "user_banned" | "invalid_grant"
            )
    }
}

impl From<AuthError> for String {
    fn from(e: AuthError) -> String {
        match e.code.as_str() {
            "invalid_credentials" => ts!("E-mail ou senha incorretos.", "Wrong email or password.").into(),
            "mfa_verification_failed" => ts!("Código incorreto ou vencido. Digite o que aparece agora no autenticador. Se continuar, confira se a data e a hora do celular estão no automático.", "Wrong or expired code. Enter the one showing now in the authenticator. If it persists, check that the phone's date and time are set automatically.").into(),
            "mfa_challenge_expired" | "mfa_ip_address_mismatch" => ts!("A verificação expirou ou a conexão mudou no meio. Digite o código que aparece agora.", "The verification expired or the connection changed midway. Enter the code showing now.").into(),
            "mfa_verification_rejected" => ts!("O projeto recusou a verificação. Entre de novo.", "The project refused the verification. Sign in again.").into(),
            "mfa_totp_enroll_not_enabled" | "mfa_totp_verify_not_enabled" => ts!("A verificação por aplicativo está desligada neste projeto. No painel do Supabase, em Authentication › Multi-Factor, deixe TOTP (App Authenticator) como Enabled.", "App-based verification is turned off in this project. In the Supabase dashboard, under Authentication › Multi-Factor, set TOTP (App Authenticator) to Enabled.").into(),
            "too_many_enrolled_mfa_factors" => ts!("Esta conta já tem autenticadores demais. Remova os antigos no painel do Supabase.", "This account already has too many authenticators. Remove the old ones in the Supabase dashboard.").into(),
            "insufficient_aal" => TWO_STEPS.into(),
            // Auth antigo: o mesmo código para senha errada e renovação vencida.
            "invalid_grant" if e.text.contains("credentials") => ts!("E-mail ou senha incorretos.", "Wrong email or password.").into(),
            _ if e.status == 429 => ts!("Tentativas demais. Espere um minuto e tente de novo.", "Too many attempts. Wait a minute and try again.").into(),
            _ if e.is_final() => ENDED.into(),
            _ => e.text,
        }
    }
}

/// O que a tela precisa para cadastrar o autenticador. Não é guardado em lugar nenhum.
#[derive(Serialize)]
pub struct Enroll {
    factor: String,
    secret: String,
    /// O QR code, linha a linha, em 0 e 1: a tela desenha os quadrados, sem SVG nem HTML de fora.
    qr: Vec<String>,
}

/// Chamada ao Auth. O erro nunca traz o corpo enviado.
pub(crate) fn auth(server: &Server, method: &str, path: &str, token: Option<&str>, body: Value) -> Result<Value, AuthError> {
    let failed = |text: String| AuthError { status: 0, code: String::new(), text };
    let agent = crate::http::agent_with(Some(TIMEOUT));
    let url = format!("{}/auth/v1/{path}", server.url);
    let bearer = format!("Bearer {}", token.unwrap_or(&server.key));
    let sent = match method {
        "GET" | "DELETE" => {
            let request = if method == "GET" { agent.get(url) } else { agent.delete(url) };
            let request = request.header("apikey", &server.key);
            if token.is_some() { request.header("authorization", bearer).call() } else { request.call() }
        }
        _ => {
            let request = if method == "PUT" { agent.put(url) } else { agent.post(url) };
            let request = request.header("apikey", &server.key).header("content-type", "application/json");
            let request = if token.is_some() { request.header("authorization", bearer) } else { request };
            request.send(body.to_string())
        }
    };
    let mut res = sent.map_err(|e| failed(tr!("Sem conexão com o servidor: {e}", "No connection to the server: {e}")))?;
    let status = res.status();
    let text = res.body_mut().read_to_string().map_err(|e| failed(e.to_string()))?;
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(value);
    }
    let pick = |keys: &[&str]| keys.iter().find_map(|k| value[*k].as_str()).map(str::to_string);
    Err(AuthError {
        status: status.as_u16(),
        // O nome do campo mudou entre versões do Auth.
        code: pick(&["error_code", "code", "error"]).unwrap_or_default(),
        text: pick(&["msg", "error_description", "message"]).unwrap_or_else(|| tr!("O servidor recusou (código {})", "The server refused (code {})", status.as_u16())),
    })
}

/// O nível da sessão, lido do próprio token (só para decidir a tela: quem confere é o servidor).
pub(crate) fn two_steps_done(access: &str) -> bool {
    let claims = access.split('.').nth(1).and_then(|p| crate::webpush::b64url_decode(p).ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    claims.is_some_and(|c| c["aal"] == "aal2")
}

pub(crate) fn verified(user: &Value) -> impl Iterator<Item = &Value> {
    user["factors"].as_array().into_iter().flatten().filter(|f| f["status"] == "verified")
}

pub(crate) fn totp_ids(user: &Value) -> Vec<String> {
    verified(user).filter(|f| f["factor_type"] == "totp").filter_map(|f| f["id"].as_str()).filter(|i| ai::valid_id(i)).map(str::to_string).collect()
}

pub(crate) fn check_code(text: &str) -> Result<String, String> {
    let code: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()) {
        Ok(code)
    } else {
        Err(ts!("O código tem 6 números. Digite o que aparece agora no autenticador.", "The code has 6 digits. Enter the one showing now in the authenticator.").into())
    }
}

/// Confere o código com o Auth e devolve a sessão nova, já com as duas etapas.
pub(crate) fn verify(server: &Server, access: &str, factors: &[String], code: &str) -> Result<Value, AuthError> {
    let mut last = AuthError { status: 0, code: String::new(), text: ts!("Esta conta não tem autenticador cadastrado", "This account has no authenticator registered").into() };
    for factor in factors {
        let challenge = auth(server, "POST", &format!("factors/{factor}/challenge"), Some(access), json!({}))?;
        match auth(server, "POST", &format!("factors/{factor}/verify"), Some(access), json!({ "challenge_id": challenge["id"], "code": code })) {
            Ok(value) => return Ok(value),
            // Com mais de um autenticador, o código pode ser do outro.
            Err(e) if e.code == "mfa_verification_failed" => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

fn qr_rows(uri: &str) -> Result<Vec<String>, String> {
    let qr = qrcodegen::QrCode::encode_text(uri, qrcodegen::QrCodeEcc::Medium).map_err(|_| ts!("Não consegui montar o QR code. Use o código para digitar.", "Could not build the QR code. Use the code to type in."))?;
    Ok((0..qr.size()).map(|y| (0..qr.size()).map(|x| if qr.get_module(x, y) { '1' } else { '0' }).collect()).collect())
}

/// Começa o cadastro de um autenticador na conta `user`, que ainda não tem nenhum confirmado.
pub(crate) fn begin_enroll(server: &Server, token: &str, user: &Value) -> Result<Enroll, String> {
    // Cadastros começados e não confirmados, daqui ou do celular.
    for f in user["factors"].as_array().into_iter().flatten().filter(|f| f["status"] == "unverified" && f["friendly_name"] == NAME) {
        if let Some(id) = f["id"].as_str().filter(|i| ai::valid_id(i)) {
            auth(server, "DELETE", &format!("factors/{id}"), Some(token), Value::Null).map_err(String::from)?;
        }
    }
    let made = auth(server, "POST", "factors", Some(token), json!({ "factor_type": "totp", "friendly_name": NAME, "issuer": NAME })).map_err(String::from)?;
    let factor = made["id"].as_str().filter(|i| ai::valid_id(i)).ok_or(ts!("O servidor não devolveu o cadastro", "The server did not return the registration"))?.to_string();
    let secret = made["totp"]["secret"].as_str().unwrap_or("");
    let uri = made["totp"]["uri"].as_str().unwrap_or("");
    if secret.is_empty() || secret.len() > 128 || !secret.bytes().all(|b| matches!(b, b'A'..=b'Z' | b'2'..=b'7')) || !uri.starts_with("otpauth://totp/") || uri.len() > 1000 {
        return Err(ts!("O servidor devolveu um cadastro que não entendi", "The server returned a registration that could not be understood").into());
    }
    Ok(Enroll { factor, secret: secret.into(), qr: qr_rows(uri)? })
}

/// Desiste de um cadastro não confirmado. Um que já vale só sai com o código.
pub(crate) fn drop_pending(server: &Server, token: &str, user: &Value, factor: &str) -> Result<(), String> {
    let pending = user["factors"].as_array().into_iter().flatten().any(|f| f["id"] == factor && f["status"] == "unverified");
    if pending && ai::valid_id(factor) {
        auth(server, "DELETE", &format!("factors/{factor}"), Some(token), Value::Null).map_err(String::from)?;
    }
    Ok(())
}

impl Remote {
    pub(super) fn mfa_known(&self) -> Mfa {
        *self.mfa.known.lock().unwrap()
    }

    pub(super) fn waiting_code(&self) -> bool {
        self.mfa.waiting.lock().unwrap().as_ref().is_some_and(|w| w.since.elapsed() < PATIENCE)
    }

    /// Uma sessão que já foi recusada não é usada de novo.
    pub(super) fn check_lost(&self) -> Result<(), String> {
        match *self.mfa.lost.lock().unwrap() {
            None => Ok(()),
            Some(Lost::TwoSteps) => Err(TWO_STEPS.into()),
            Some(Lost::Ended) => Err(ENDED.into()),
        }
    }

    /// Conta e projeto limpos: nada do que se sabia da sessão anterior vale.
    pub(super) fn mfa_forget(&self) {
        *self.mfa.lost.lock().unwrap() = None;
        *self.mfa.known.lock().unwrap() = Mfa::Unknown;
        *self.mfa.waiting.lock().unwrap() = None;
    }

    /// Renovação recusada: se for de vez, a sessão acabou.
    pub(super) fn refresh_failed(&self, error: AuthError) -> String {
        if error.is_final() {
            *self.mfa.lost.lock().unwrap() = Some(Lost::Ended);
        }
        error.into()
    }

    /// Resposta do banco: recusou `token` por falta da segunda etapa?
    pub(super) fn note_refusal(&self, status: u16, body: &Value, token: &str) {
        if status == 403 && body["code"] == REFUSED {
            let session = self.session.lock().unwrap();
            if !self.stale() && session.access == token {
                *self.mfa.lost.lock().unwrap() = Some(Lost::TwoSteps);
            }
        }
    }

    /// Toda sessão recebida do Auth passa por aqui antes de ser guardada: sem a segunda etapa, numa
    /// conta que a tem, não serve, mesmo que o banco ainda não a exija (versão antiga).
    pub(super) fn note_session(&self, value: &Value) -> Result<(), String> {
        let done = two_steps_done(value["access_token"].as_str().unwrap_or(""));
        let has = verified(&value["user"]).next().is_some();
        if has && !done {
            *self.mfa.lost.lock().unwrap() = Some(Lost::TwoSteps);
            return Err(TWO_STEPS.into());
        }
        *self.mfa.lost.lock().unwrap() = None;
        *self.mfa.known.lock().unwrap() = if has || done { Mfa::On } else { Mfa::Off };
        Ok(())
    }

    /// No laço principal: com a sessão recusada, para o acesso remoto em vez de insistir. Desliga
    /// "Aceitar pedidos" e o Acesso total, interrompe a IA e apaga a sessão do cofre. As liberações
    /// ficam guardadas para quando o dono entrar de novo.
    pub(super) fn stop_if_lost(&self) -> bool {
        let Some(why) = *self.mfa.lost.lock().unwrap() else { return false };
        let config = self.config();
        if config.machine_id.is_empty() || config.relogin {
            return false;
        }
        let mut session = self.session.lock().unwrap();
        // Alguém entrou de novo enquanto isto esperava a trava.
        if self.mfa.lost.lock().unwrap().is_none() {
            return false;
        }
        let _ = self.update(|c| {
            c.relogin = true;
            c.relogin_why = Some(why);
            let kept = std::mem::take(c);
            *c = Self::sane(kept);
        });
        self.full.stop.fetch_add(1, Ordering::SeqCst);
        self.cancel_pr(None);
        let _ = self.secrets.delete(TOKEN);
        *session = Session::default();
        self.epoch.fetch_add(1, Ordering::SeqCst);
        *self.mfa.known.lock().unwrap() = Mfa::Unknown;
        *self.error.lock().unwrap() = None;
        self.audit("-", "-", ts!("Acesso remoto", "Remote access"), if why == Lost::TwoSteps { ts!("parado: a conta passou a pedir verificação em duas etapas", "stopped: the account now requires two-step verification") } else { ts!("parado: a sessão deste computador foi encerrada", "stopped: this computer's session was ended") }, ts!("automático", "automatic"));
        true
    }

    /// Depois da senha: se a conta tem segunda etapa, guarda o login na memória e espera o código.
    pub(super) fn wait_for_code(&self, server: &Server, value: &Value, email: &str, name: &str) -> Result<bool, String> {
        *self.mfa.waiting.lock().unwrap() = None;
        let access = value["access_token"].as_str().unwrap_or("").to_string();
        if two_steps_done(&access) || verified(&value["user"]).next().is_none() {
            return Ok(false);
        }
        let factors = totp_ids(&value["user"]);
        if factors.is_empty() {
            let _ = auth(server, "POST", "logout?scope=local", Some(&access), json!({}));
            return Err(ts!("Esta conta usa uma segunda etapa que o SheepDesk não atende (só aplicativo autenticador). Remova-a no painel do Supabase.", "This account uses a second step that SheepDesk does not support (authenticator app only). Remove it in the Supabase dashboard.").into());
        }
        *self.mfa.waiting.lock().unwrap() = Some(Waiting { server: server.clone(), access, factors, email: email.into(), name: name.into(), since: Instant::now() });
        Ok(true)
    }

    fn sign_in_code<H: ai::AiHost>(&self, host: &H, code: &str) -> Result<(), String> {
        let code = check_code(code)?;
        let waiting = self.mfa.waiting.lock().unwrap().clone();
        let current = self.config().server;
        let Some(w) = waiting.filter(|w| w.since.elapsed() < PATIENCE && current.as_ref() == Some(&w.server)) else {
            *self.mfa.waiting.lock().unwrap() = None;
            return Err(START_OVER.into());
        };
        let value = match verify(&w.server, &w.access, &w.factors, &code) {
            Ok(value) => value,
            Err(e) if e.is_final() || e.code == "mfa_verification_rejected" => {
                *self.mfa.waiting.lock().unwrap() = None;
                return Err(START_OVER.into());
            }
            Err(e) => return Err(e.into()),
        };
        *self.mfa.waiting.lock().unwrap() = None;
        self.enter(host, &w.server, &value, &w.email, &w.name)
    }

    fn cancel_code(&self) {
        let waiting = self.mfa.waiting.lock().unwrap().take();
        if let Some(w) = waiting {
            let _ = auth(&w.server, "POST", "logout?scope=local", Some(&w.access), json!({}));
        }
    }

    fn account(&self) -> Result<(Server, String, Value), String> {
        let (server, token) = self.access()?;
        let user = auth(&server, "GET", "user", Some(&token), Value::Null).map_err(|e| self.refresh_failed(e))?;
        Ok((server, token, user))
    }

    /// Pergunta ao Auth se a conta tem segunda etapa (ao abrir a tela).
    pub(super) fn read_mfa(&self) -> Result<Mfa, String> {
        let (_, token, user) = self.account()?;
        let has = verified(&user).next().is_some();
        if has && !two_steps_done(&token) {
            *self.mfa.lost.lock().unwrap() = Some(Lost::TwoSteps);
            return Err(TWO_STEPS.into());
        }
        let found = if has { Mfa::On } else { Mfa::Off };
        *self.mfa.known.lock().unwrap() = found;
        Ok(found)
    }

    fn mfa_enroll(&self) -> Result<Enroll, String> {
        // Sem a regra no banco, a segunda etapa só trancaria as telas.
        if !matches!(self.read_schema()?, server::Schema::Current | server::Schema::Newer(_)) {
            return Err(ts!("Atualize o banco antes: é ele que exige a segunda etapa. Copie o SQL de atualização, aqui em Acesso remoto, e rode no SQL Editor do Supabase.", "Update the database first: it is what enforces the second step. Copy the update SQL, here in Remote access, and run it in the Supabase SQL Editor.").into());
        }
        let (server, token, user) = self.account()?;
        if verified(&user).next().is_some() {
            *self.mfa.known.lock().unwrap() = Mfa::On;
            return Err(ts!("A verificação em duas etapas já está ativa nesta conta.", "Two-step verification is already active on this account.").into());
        }
        begin_enroll(&server, &token, &user)
    }

    /// Troca a sessão pela que o Auth devolve depois de um código certo.
    fn step_up(&self, factors: &[String], code: &str) -> Result<(Server, String), String> {
        let code = check_code(code)?;
        let (server, token) = self.access()?;
        // Ninguém renova o token no meio: o Auth troca o de renovação ao verificar.
        let mut session = self.session.lock().unwrap();
        if self.stale() || self.config.lock().unwrap().server.as_ref() != Some(&server) {
            return Err(CHANGED.into());
        }
        let value = verify(&server, &token, factors, &code).map_err(|e| self.refresh_failed(e))?;
        self.keep(&server, &mut session, &value)?;
        Ok((server, session.access.clone()))
    }

    fn mfa_activate(&self, factor: &str, code: &str) -> Result<(), String> {
        if !ai::valid_id(factor) {
            return Err(ts!("Cadastro inválido. Comece de novo.", "Invalid registration. Start again.").into());
        }
        self.step_up(&[factor.to_string()], code)?;
        self.audit("-", "-", ts!("Verificação em duas etapas", "Two-step verification"), ts!("ativada", "turned on"), here());
        Ok(())
    }

    fn mfa_discard(&self, factor: &str) -> Result<(), String> {
        let (server, token, user) = self.account()?;
        drop_pending(&server, &token, &user, factor)
    }

    fn mfa_disable(&self, code: &str) -> Result<(), String> {
        let code = check_code(code)?;
        let (_, _, user) = self.account()?;
        let factors = totp_ids(&user);
        if !factors.is_empty() {
            let (server, token) = self.step_up(&factors, &code)?;
            for factor in &factors {
                auth(&server, "DELETE", &format!("factors/{factor}"), Some(&token), Value::Null).map_err(String::from)?;
            }
            self.audit("-", "-", ts!("Verificação em duas etapas", "Two-step verification"), ts!("desativada", "turned off"), here());
            // O próximo token já vem com o nível certo.
            self.session.lock().unwrap().valid_until = None;
        }
        self.read_mfa().map(|_| ())
    }
}

/// Segundo passo do login: o código do autenticador.
#[tauri::command]
pub async fn remote_sign_in_code(app: tauri::State<'_, App>, code: String) -> Result<Status, String> {
    blocking(app, move |a| {
        a.remote.sign_in_code(&a, &code)?;
        Ok(status_of(&a.remote))
    })
    .await
}

#[tauri::command]
pub async fn remote_sign_in_cancel(app: tauri::State<'_, App>) -> Result<Status, String> {
    blocking(app, move |a| {
        a.remote.cancel_code();
        Ok(status_of(&a.remote))
    })
    .await
}

/// Começa o cadastro do autenticador. Ainda não vale: falta confirmar com um código.
#[tauri::command]
pub async fn remote_mfa_enroll(app: tauri::State<'_, App>) -> Result<Enroll, String> {
    blocking(app, move |a| a.remote.mfa_enroll()).await
}

#[tauri::command]
pub async fn remote_mfa_activate(app: tauri::State<'_, App>, factor: String, code: String) -> Result<Status, String> {
    blocking(app, move |a| {
        a.remote.mfa_activate(&factor, &code)?;
        Ok(status_of(&a.remote))
    })
    .await
}

#[tauri::command]
pub async fn remote_mfa_discard(app: tauri::State<'_, App>, factor: String) -> Result<Status, String> {
    blocking(app, move |a| {
        a.remote.mfa_discard(&factor)?;
        Ok(status_of(&a.remote))
    })
    .await
}

#[tauri::command]
pub async fn remote_mfa_disable(app: tauri::State<'_, App>, code: String) -> Result<Status, String> {
    blocking(app, move |a| {
        a.remote.mfa_disable(&code)?;
        Ok(status_of(&a.remote))
    })
    .await
}

#[cfg(test)]
#[path = "remote_mfa_tests.rs"]
mod tests;
