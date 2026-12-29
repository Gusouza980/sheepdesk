//! A conexão com a organização: um projeto Supabase da equipe, separado do acesso remoto pessoal,
//! com login, sessão, segunda etapa e versão de banco próprios.
//!
//! Quem decide o que cada um vê e faz é o banco (supabase-org/migrations). Aqui só se pede e se
//! mostra. Sem organização configurada, nada daqui vai à rede; com ela, quando a tela é aberta,
//! atualizada ou usada e, com os avisos ligados, de tempos em tempos (`alerts`). O último estado lido
//! fica em disco para funcionar sem internet, e é apagado ao sair ou ao deixar de ser membro.

pub mod alerts;
pub mod collide;
mod config_disk;
mod config_files;
mod config_seal;
pub mod configs;
pub mod daily;
pub mod deploys;
mod envmodel;
mod flow;
pub mod handoff;
mod inbox;
pub mod incidents;
mod invite;
pub mod library;
mod links;
pub mod metrics;
pub mod onboard;
pub mod recipes;
pub mod repo;
mod server;
mod standards;
pub mod teamservers;
pub mod tickets;
mod work;

use crate::i18n::Msg;
use crate::remote::mfa::{self, AuthError, Enroll, Lost, Mfa};
use crate::remote::server::{get, missing, Server};
use crate::remote::{token_of, TIMEOUT};
use crate::{blocking, App};
use invite::Invite;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::State;

pub use alerts::SCHEMA as ALERTS_SCHEMA;
pub use config_disk::UNDO_SCHEMA as CONFIG_UNDO_SCHEMA;
pub use config_seal::SCHEMA as CONFIG_SCHEMA;
pub use library::SCHEMA as LIBRARY_SCHEMA;
pub use links::SCHEMA as LINKS_SCHEMA;
pub use onboard::SCHEMA as PROGRESS_SCHEMA;
pub use standards::{local_of, project_of, release_review, save_pre_review, team_projects, Policy, TeamProject};

/// O projeto saiu do SheepDesk (o SQLite reaproveita ids).
pub fn forget_project(db: &rusqlite::Connection, id: i64) -> Result<(), String> {
    links::forget_project(db, id)?;
    config_disk::forget_undo(db, id)
}

const TOKEN: &str = "org-refresh-token";
pub const SAME_PROJECT: Msg = msg!("O acesso remoto pessoal e a organização não podem usar o mesmo projeto Supabase: quem administra a organização leria os seus dados pessoais. Use um projeto para cada um.", "Personal remote access and the organization cannot use the same Supabase project: whoever manages the organization would be able to read your personal data. Use one project for each.");
const NOT_CONFIGURED: Msg = msg!("Nenhuma organização configurada", "No organization set up");
const SIGNED_OUT: Msg = msg!("Entre na conta da organização", "Sign in to the organization account");
const ENDED: Msg = msg!("A sessão da organização terminou neste computador. Entre de novo.", "The organization session ended on this computer. Sign in again.");
const EXISTS: Msg = msg!("Este e-mail já tem conta neste projeto. Use a senha dela. Se não foi você que a criou, avise quem administra a organização.", "This email already has an account in this project. Use its password. If you didn't create it, tell whoever manages the organization.");

/// O que fica em disco. O token de sessão vai para o cofre do sistema.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    server: Option<Server>,
    email: String,
    /// A conta conectada. Vazio: fora.
    user_id: String,
    /// A organização escolhida, quando a pessoa está em mais de uma neste projeto.
    org: String,
    relogin: Option<Lost>,
}

#[derive(Default)]
struct Session {
    access: String,
    valid_until: Option<Instant>,
}

/// O último estado lido, também em disco.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct View {
    /// De quem é: outra conta ou outro projeto não reaproveita.
    owner: String,
    read_at: u64,
    orgs: Vec<Membership>,
    snapshot: Option<Value>,
    admin: Option<Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Membership {
    id: String,
    name: String,
    role: String,
    /// A organização exige a segunda etapa e esta conta ainda não a tem.
    mfa_required: bool,
}

/// Senha aceita, esperando o código do autenticador.
#[derive(Clone)]
struct Waiting {
    server: Server,
    access: String,
    factors: Vec<String>,
    email: String,
    /// O convite (código e nome) a entregar depois de entrar.
    accept: Option<(String, String)>,
    since: Instant,
}

#[derive(Debug)]
enum Fail {
    /// Rede ou servidor fora do ar: vale o último estado lido.
    Offline(String),
    Said(String),
}

impl Fail {
    fn text(self) -> String {
        match self {
            Fail::Offline(t) | Fail::Said(t) => t,
        }
    }
}

impl From<Fail> for String {
    fn from(f: Fail) -> String {
        f.text()
    }
}

#[derive(Clone)]
pub struct Org {
    path: PathBuf,
    cache: PathBuf,
    config: Arc<Mutex<Config>>,
    session: Arc<Mutex<Session>>,
    secrets: crate::secrets::Secrets,
    view: Arc<Mutex<View>>,
    waiting: Arc<Mutex<Option<Waiting>>>,
    /// O convite do primeiro administrador: e-mail e código. Só na memória; o SQL leva o hash.
    founder: Arc<Mutex<Option<(String, String)>>>,
    mfa: Arc<Mutex<Mfa>>,
    schema: Arc<Mutex<server::Schema>>,
    offline: Arc<Mutex<Option<String>>>,
    /// Uma operação de rede por vez: uma leitura lenta não grava por cima de uma saída da conta.
    gate: Arc<Mutex<()>>,
    /// As últimas versões das configurações da equipe baixadas: (qual, resposta do banco). Encriptadas.
    configs: Arc<Mutex<Vec<(String, Arc<Value>)>>>,
    /// O que os avisos já leram nesta execução.
    pub watch: alerts::Watch,
}

/// O que a tela mostra. Montado sem rede.
#[derive(Serialize)]
pub struct Status {
    server_url: String,
    server_key: String,
    signed_in: bool,
    email: String,
    user_id: String,
    needs_code: bool,
    relogin: Option<Lost>,
    mfa: Mfa,
    schema: server::Schema,
    schema_required: u32,
    orgs: Vec<Membership>,
    org: String,
    view: Option<Value>,
    admin: Option<Value>,
    /// Quando o que está na tela foi lido, em segundos desde 1970 (0 = nunca).
    read_at: u64,
    /// Por que a última leitura não chegou ao servidor.
    offline: Option<String>,
    founder: Option<String>,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Erro do Auth, com o que muda nesta tela em relação ao acesso remoto.
fn auth_fail(e: AuthError) -> Fail {
    if e.status == 0 || e.status >= 500 {
        // O gancho quebrado também responde 500, mas aí o texto do Auth é o que ajuda.
        return if e.text.contains("hook") { Fail::Said(tr!("O gancho do cadastro falhou no projeto da organização. Avise quem administra. ({})", "The sign-up hook failed in the organization's project. Tell whoever manages it. ({})", e.text)) } else { Fail::Offline(e.text) };
    }
    if let Some(text) = server::text_of(&e.text) {
        return Fail::Said(text);
    }
    Fail::Said(match e.code.as_str() {
        "user_already_exists" | "email_exists" => EXISTS.into(),
        "weak_password" => ts!("Senha fraca para as regras deste projeto. Use uma mais longa, misturando letras, números e símbolos.", "Password too weak for this project's rules. Use a longer one, mixing letters, numbers, and symbols.").into(),
        "signup_disabled" | "email_provider_disabled" => ts!("O cadastro está fechado neste projeto. Quem administra a organização precisa ligá-lo (só convidados conseguem usar).", "Sign-up is closed in this project. Whoever manages the organization needs to turn it on (only invited people can use it).").into(),
        "captcha_failed" => ts!("Este projeto pede CAPTCHA no login, e o app não tem como responder. Quem administra precisa desligá-lo: em supabase.com, em Authentication › Attack Protection; no próprio servidor, na variável GOTRUE_SECURITY_CAPTCHA_ENABLED.", "This project requires CAPTCHA at sign-in, which the app cannot answer. Whoever manages it needs to turn it off: on supabase.com, in Authentication › Attack Protection; on your own server, in the GOTRUE_SECURITY_CAPTCHA_ENABLED variable.").into(),
        "insufficient_aal" => server::text_of("sheepdesk_org:needs_code").unwrap_or_default(),
        code if e.is_final() && !(code == "invalid_grant" && e.text.contains("credentials")) => ENDED.into(),
        _ => e.into(),
    })
}

fn check_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(server::text_of("sheepdesk_org:bad_name").unwrap_or_default());
    }
    Ok(name.into())
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| e.to_string())
}

impl Org {
    pub fn new(data_dir: &Path, secrets: crate::secrets::Secrets) -> Self {
        let (path, cache) = (data_dir.join("org.json"), data_dir.join("org-cache.json"));
        let read = |p: &Path| std::fs::read_to_string(p).ok();
        let mut config: Config = read(&path).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        config.server = config.server.and_then(Server::checked);
        if config.server.is_none() {
            config = Config::default();
        }
        let view: View = read(&cache).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let view = if !config.user_id.is_empty() && view.owner == owner(&config) { view } else { View::default() };
        Org {
            path,
            cache,
            config: Arc::new(Mutex::new(config)),
            session: Default::default(),
            secrets,
            view: Arc::new(Mutex::new(view)),
            waiting: Default::default(),
            founder: Default::default(),
            mfa: Default::default(),
            schema: Default::default(),
            offline: Default::default(),
            gate: Default::default(),
            configs: Default::default(),
            watch: Default::default(),
        }
    }

    fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    fn update(&self, change: impl FnOnce(&mut Config)) -> Result<(), String> {
        let mut config = self.config.lock().unwrap();
        change(&mut config);
        write_private(&self.path, &serde_json::to_string_pretty(&*config).map_err(|e| e.to_string())?)
    }

    /// A organização já usa este projeto Supabase?
    pub fn uses(&self, other: &Server) -> bool {
        self.config().server.is_some_and(|s| s.same_project(other))
    }

    fn server(&self) -> Result<Server, String> {
        self.config().server.ok_or_else(|| NOT_CONFIGURED.into())
    }

    fn status(&self) -> Status {
        let config = self.config();
        let view = self.view.lock().unwrap().clone();
        let (server_url, server_key) = config.server.map(|s| (s.url, s.key)).unwrap_or_default();
        Status {
            server_url,
            server_key,
            signed_in: !config.user_id.is_empty() && config.relogin.is_none(),
            email: config.email,
            user_id: config.user_id,
            needs_code: self.waiting.lock().unwrap().as_ref().is_some_and(|w| w.since.elapsed() < mfa::PATIENCE),
            relogin: config.relogin,
            mfa: *self.mfa.lock().unwrap(),
            schema: *self.schema.lock().unwrap(),
            schema_required: server::SCHEMA,
            orgs: view.orgs,
            org: config.org,
            view: view.snapshot,
            admin: view.admin,
            read_at: view.read_at,
            offline: self.offline.lock().unwrap().clone(),
            founder: self.founder.lock().unwrap().as_ref().map(|f| f.0.clone()),
        }
    }

    // Sessão ------------------------------------------------------------------------------------

    fn keep(&self, server: &Server, session: &mut Session, value: &Value) -> Result<(), Fail> {
        let token = |k: &str| value[k].as_str().filter(|t| !t.is_empty()).ok_or_else(|| Fail::Said(ts!("Resposta de login sem token", "Login response without a token").into()));
        let (access, refresh) = (token("access_token")?, token("refresh_token")?);
        let two_steps = mfa::two_steps_done(access);
        let has = mfa::verified(&value["user"]).next().is_some();
        if has && !two_steps {
            return Err(self.ended(session, Lost::TwoSteps));
        }
        *self.mfa.lock().unwrap() = if has { Mfa::On } else { Mfa::Off };
        // Junto do endereço a que pertence: nunca é enviado a outro.
        self.secrets.set(TOKEN, &format!("{} {refresh}", server.url)).map_err(Fail::Said)?;
        session.access = access.into();
        let lifetime = value["expires_in"].as_u64().unwrap_or(3600).saturating_sub(120);
        session.valid_until = Some(Instant::now() + Duration::from_secs(lifetime));
        Ok(())
    }

    /// A sessão deixou de valer: esquece o que foi lido e pede para entrar de novo.
    fn ended(&self, session: &mut Session, why: Lost) -> Fail {
        *session = Session::default();
        let _ = self.secrets.delete(TOKEN);
        let _ = self.update(|c| c.relogin = (!c.user_id.is_empty()).then_some(why));
        self.clear_view();
        *self.mfa.lock().unwrap() = Mfa::Unknown;
        Fail::Said(match why {
            Lost::TwoSteps => server::text_of("sheepdesk_org:needs_code").unwrap_or_default(),
            Lost::Ended => ENDED.into(),
        })
    }

    fn clear_view(&self) {
        *self.view.lock().unwrap() = View::default();
        self.configs.lock().unwrap().clear();
        let _ = std::fs::remove_file(&self.cache);
    }

    fn access(&self) -> Result<(Server, String), Fail> {
        let mut session = self.session.lock().unwrap();
        let config = self.config();
        let server = config.server.ok_or_else(|| Fail::Said(NOT_CONFIGURED.into()))?;
        if config.user_id.is_empty() || config.relogin.is_some() {
            return Err(Fail::Said(SIGNED_OUT.into()));
        }
        if session.valid_until.is_some_and(|t| t > Instant::now()) {
            return Ok((server, session.access.clone()));
        }
        let saved = self.secrets.get(TOKEN).unwrap_or_default();
        let Some(refresh) = token_of(&saved, &server.url) else {
            return Err(self.ended(&mut session, Lost::Ended));
        };
        match mfa::auth(&server, "POST", "token?grant_type=refresh_token", None, json!({ "refresh_token": refresh })) {
            Ok(value) => self.keep(&server, &mut session, &value)?,
            Err(e) if e.is_final() => return Err(self.ended(&mut session, Lost::Ended)),
            Err(e) => return Err(auth_fail(e)),
        }
        Ok((server, session.access.clone()))
    }

    /// Chama uma função do banco com a conta conectada.
    fn rpc(&self, name: &str, args: Value) -> Result<Value, Fail> {
        self.rpc_within(name, args, TIMEOUT)
    }

    fn rpc_within(&self, name: &str, args: Value, timeout: Duration) -> Result<Value, Fail> {
        self.send(&format!("rpc/{name}"), Some(args), timeout)
    }

    /// Lê linhas de uma tabela. O banco devolve só as que esta conta pode ver.
    fn rows(&self, path: &str) -> Result<Vec<Value>, Fail> {
        Ok(self.send(path, None, TIMEOUT)?.as_array().cloned().unwrap_or_default())
    }

    /// Com corpo, chama uma função; sem, só lê.
    fn send(&self, path: &str, body: Option<Value>, timeout: Duration) -> Result<Value, Fail> {
        let mut again = true;
        loop {
            let (server, token) = self.access()?;
            let (agent, url) = (crate::http::agent_with(Some(timeout)), format!("{}/rest/v1/{path}", server.url));
            let bearer = format!("Bearer {token}");
            let sent = match &body {
                Some(args) => agent.post(url).header("apikey", &server.key).header("authorization", bearer).header("content-type", "application/json").send(args.to_string()),
                None => agent.get(url).header("apikey", &server.key).header("authorization", bearer).call(),
            };
            let mut res = sent.map_err(|e| Fail::Offline(tr!("Sem conexão com o servidor: {e}", "No connection to the server: {e}")))?;
            let status = res.status().as_u16();
            let text = res.body_mut().read_to_string().map_err(|e| Fail::Offline(e.to_string()))?;
            let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if (200..300).contains(&status) {
                return Ok(body);
            }
            if status == 401 && again {
                // O relógio deste computador pode estar atrasado: renova o token uma vez.
                again = false;
                self.session.lock().unwrap().valid_until = None;
                continue;
            }
            if status == 429 || status >= 500 {
                return Err(Fail::Offline(tr!("O projeto da organização não respondeu (código {status}).", "The organization's project did not respond (code {status}).")));
            }
            if missing(&body) {
                return Err(Fail::Said(ts!("O banco da organização está desatualizado para isso. Quem administra precisa rodar o SQL de atualização.", "The organization's database is too old for this. Whoever manages it needs to run the update SQL.").into()));
            }
            let message = crate::http::error_message(&text);
            return Err(Fail::Said(server::text_of(&message).unwrap_or(message)));
        }
    }

    // Leitura -----------------------------------------------------------------------------------

    /// Lê tudo de novo. Sem internet, fica o último estado, com o motivo em `offline`.
    fn refresh(&self) -> Result<(), String> {
        let done = self.read();
        *self.offline.lock().unwrap() = None;
        match done {
            Err(Fail::Offline(why)) => {
                *self.offline.lock().unwrap() = Some(why);
                Ok(())
            }
            other => other.map_err(Fail::text),
        }
    }

    fn read(&self) -> Result<(), Fail> {
        let server = self.server().map_err(Fail::Said)?;
        let schema = server::schema(&server)?;
        *self.schema.lock().unwrap() = schema;
        match schema {
            server::Schema::Missing => return Err(Fail::Said(server::NOT_INSTALLED.into())),
            server::Schema::AppTooOld(_) => return Err(Fail::Said(server::APP_TOO_OLD.into())),
            _ => {}
        }
        let orgs = self.memberships()?;
        let config = self.config();
        let chosen = orgs.iter().find(|o| o.id == config.org).or(orgs.first()).cloned();
        let id = chosen.as_ref().map(|o| o.id.clone()).unwrap_or_default();
        if id != config.org {
            self.update(|c| c.org = id.clone()).map_err(Fail::Said)?;
        }
        let mut view = View { owner: owner(&config), read_at: now(), orgs, ..Default::default() };
        if let Some(org) = chosen.filter(|o| !o.mfa_required) {
            view.snapshot = Some(self.rpc("sheepdesk_org_snapshot", json!({ "p_org": org.id }))?).filter(|s| s["organization"].is_object());
            // Banco ainda na versão 1: a revisão funciona só com o que o Git informa.
            if let Some(snapshot) = view.snapshot.as_mut().filter(|_| !matches!(schema, server::Schema::Outdated(1))) {
                snapshot["review"] = self.rpc("sheepdesk_org_review_state", json!({ "p_org": org.id }))?;
            }
            if let Some(snapshot) = view.snapshot.as_mut().filter(|_| !matches!(schema, server::Schema::Outdated(..=2))) {
                snapshot["skills"] = self.rpc("sheepdesk_org_skills_state", json!({ "p_org": org.id }))?;
            }
            if let Some(snapshot) = view.snapshot.as_mut().filter(|_| !matches!(schema, server::Schema::Outdated(..=3))) {
                snapshot["work"] = self.work(&org.id)?;
            }
            // A versão 5: tarefas, ambientes, servidores e incidentes.
            if let Some(snapshot) = view.snapshot.as_mut().filter(|_| !matches!(schema, server::Schema::Outdated(..=4))) {
                snapshot["delivery"] = self.rpc("sheepdesk_org_delivery_state", json!({ "p_org": org.id }))?;
            }
            // A versão 6: configurações da equipe. Só quem publicou o quê e quem foi liberado.
            if let Some(snapshot) = view.snapshot.as_mut().filter(|_| !matches!(schema, server::Schema::Outdated(..=5))) {
                snapshot["configs"] = self.rpc("sheepdesk_org_config_state", json!({ "p_org": org.id }))?;
            }
            if org.role == "admin" {
                view.admin = Some(self.rpc("sheepdesk_org_admin_info", json!({ "p_org": org.id }))?);
            }
        }
        let _ = write_private(&self.cache, &serde_json::to_string(&view).unwrap_or_default());
        *self.view.lock().unwrap() = view;
        Ok(())
    }

    /// As organizações desta conta, agora.
    fn memberships(&self) -> Result<Vec<Membership>, Fail> {
        let me = self.rpc("sheepdesk_org_me", json!({}))?;
        if me["state"] == "needs_code" {
            return Err(self.ended(&mut self.session.lock().unwrap(), Lost::TwoSteps));
        }
        // "forte" só com a segunda etapa cumprida: ativada em outro computador, aparece aqui também.
        *self.mfa.lock().unwrap() = if me["state"] == "strong" { Mfa::On } else { Mfa::Off };
        Ok(serde_json::from_value(me["orgs"].clone()).unwrap_or_default())
    }

    /// O kit e as passagens. `talk` diz quem respondeu cada passagem aberta e quando, sem o texto.
    fn work(&self, org: &str) -> Result<Value, Fail> {
        let mut work = self.rpc("sheepdesk_org_work_state", json!({ "p_org": org }))?;
        let answered = work["handoffs"].as_array().into_iter().flatten().any(|h| h["closed_at"].is_null() && h["replies"].as_u64().unwrap_or(0) > 0);
        if answered {
            let rows = self.rows(&format!("org_handoff_replies?select=handoff_id,author_id,at&org_id=eq.{org}&order=at.desc&limit=1000"))?;
            work["talk"] = inbox::talk(&work, &rows);
        }
        Ok(work)
    }

    /// A leitura dos avisos: só o que muda a toda hora, em duas a cinco consultas pequenas. `false`:
    /// falta o resto ou mudou algo maior (organização, papel), e é preciso ler tudo.
    fn read_light(&self) -> Result<bool, Fail> {
        let schema = *self.schema.lock().unwrap();
        let version = match schema {
            server::Schema::Unknown | server::Schema::Missing | server::Schema::AppTooOld(_) => return Ok(false),
            server::Schema::Outdated(v) => v,
            _ => server::SCHEMA,
        };
        let known = self.view.lock().unwrap().clone();
        let org = self.config().org;
        if known.snapshot.is_none() || self.memberships()? != known.orgs {
            return Ok(false);
        }
        let work = if version >= 4 { Some(self.work(&org)?) } else { None };
        let claims = if version >= 2 { Some(self.rows(&format!("org_review_claims?select=project_id,number,user_id,since&org_id=eq.{org}&since=gte.{}", crate::team_review::iso(crate::now() - 14 * 86_400)))?) } else { None };
        // Quem pediu liberação está parado, esperando.
        let configs = if version >= 6 { Some(self.rpc("sheepdesk_org_config_state", json!({ "p_org": org }))?) } else { None };
        let mut view = self.view.lock().unwrap();
        let Some(snapshot) = view.snapshot.as_mut() else { return Ok(false) };
        if let Some(work) = work {
            snapshot["work"] = work;
        }
        if let Some(configs) = configs {
            snapshot["configs"] = configs;
        }
        if let Some(claims) = claims {
            snapshot["review"]["claims"] = json!(claims);
        }
        let _ = write_private(&self.cache, &serde_json::to_string(&*view).unwrap_or_default());
        Ok(true)
    }

    /// Lê em segundo plano, sem mexer no que a tela diz quando falha. Devolve se leu tudo.
    fn read_quietly(&self, full: bool) -> Result<bool, Fail> {
        let _turn = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        if !full && self.read_light()? {
            return Ok(false);
        }
        self.read()?;
        *self.offline.lock().unwrap() = None;
        Ok(true)
    }

    /// Uma mudança no banco, seguida de uma leitura nova.
    fn change(&self, name: &str, args: Value) -> Result<Value, String> {
        let done = self.rpc(name, args)?;
        self.refresh()?;
        Ok(done)
    }

    // Entrar e sair -----------------------------------------------------------------------------

    /// Guarda (ou tira) o projeto da organização. Outro endereço é outra organização: esquece tudo.
    fn set_server(&self, server: Option<Server>) -> Result<(), String> {
        let config = self.config();
        if config.server.as_ref().map(|s| &s.url) != server.as_ref().map(|s| &s.url) {
            self.sign_out()?;
        }
        *self.schema.lock().unwrap() = Default::default();
        if server.is_none() {
            *self.config.lock().unwrap() = Config::default();
            return match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        self.update(|c| c.server = server)
    }

    fn sign_out(&self) -> Result<(), String> {
        self.cancel_code();
        // Sem internet, sai mesmo assim.
        let token = { self.session.lock().unwrap().access.clone() };
        if let (Some(server), false) = (self.config().server, token.is_empty()) {
            let _ = mfa::auth(&server, "POST", "logout?scope=local", Some(&token), json!({}));
        }
        *self.session.lock().unwrap() = Session::default();
        self.secrets.delete(TOKEN)?;
        self.clear_view();
        *self.mfa.lock().unwrap() = Mfa::Unknown;
        *self.founder.lock().unwrap() = None;
        *self.offline.lock().unwrap() = None;
        if self.config().server.is_none() {
            return Ok(());
        }
        self.update(|c| *c = Config { server: c.server.take(), ..Default::default() })
    }

    /// Entra com e-mail e senha. Com segunda etapa, espera o código.
    fn sign_in(&self, email: &str, password: &str) -> Result<(), String> {
        let server = self.server()?;
        let value = self.password(&server, email, password).map_err(|e| auth_fail(e).text())?;
        self.proceed(&server, value, email, None)
    }

    fn password(&self, server: &Server, email: &str, password: &str) -> Result<Value, AuthError> {
        mfa::auth(server, "POST", "token?grant_type=password", None, json!({ "email": email, "password": password }))
    }

    /// Cria a conta com o convite (ou entra, se ela já existe) e o entrega ao banco.
    fn join(&self, invite: &Invite, name: &str, password: &str) -> Result<(), String> {
        let name = check_name(name)?;
        let config = self.config();
        if !config.user_id.is_empty() && config.relogin.is_none() {
            return Err(ts!("Você já está conectado a uma organização. Saia dessa conta antes de usar outro convite.", "You are already signed in to an organization. Sign out of that account before using another invitation.").into());
        }
        let server = &invite.server;
        match server::schema(server).map_err(Fail::text)? {
            server::Schema::Missing => return Err(server::NOT_INSTALLED.into()),
            server::Schema::AppTooOld(_) => return Err(server::APP_TOO_OLD.into()),
            _ => {}
        }
        let settings = server::auth_settings(server)?;
        // Com confirmação por e-mail, o cadastro ficaria preso à espera de uma mensagem que não chega.
        let open = settings["disable_signup"] != true && settings["mailer_autoconfirm"] == true;
        let made = if open {
            let body = json!({ "email": invite.email, "password": password, "data": { "sheepdesk_invite": invite.code } });
            mfa::auth(server, "POST", "signup", None, body).map(Some)
        } else {
            Ok(None)
        };
        let value = match made {
            Ok(Some(value)) => value,
            Err(e) if !matches!(e.code.as_str(), "user_already_exists" | "email_exists") => return Err(auth_fail(e).text()),
            other => self.password(server, &invite.email, password).map_err(|e| match (e.code.as_str(), &other) {
                ("invalid_credentials" | "invalid_grant", Err(_)) => EXISTS.into(),
                ("invalid_credentials" | "invalid_grant", Ok(_)) => ts!("Não dá para criar contas neste projeto agora: o cadastro está fechado ou pede confirmação por e-mail. Quem administra a organização precisa conferir a montagem. Se você já tem conta aqui, confira a senha.", "Accounts cannot be created in this project right now: sign-up is closed or requires email confirmation. Whoever manages the organization needs to check the setup. If you already have an account here, check the password.").to_string(),
                _ => auth_fail(e).text(),
            })?,
        };
        // Só agora o endereço do convite é guardado: o projeto existe e aceitou o login.
        self.set_server(Some(server.clone()))?;
        self.proceed(server, value, &invite.email, Some((invite.code.clone(), name)))
    }

    fn proceed(&self, server: &Server, value: Value, email: &str, accept: Option<(String, String)>) -> Result<(), String> {
        *self.waiting.lock().unwrap() = None;
        let access = value["access_token"].as_str().unwrap_or("").to_string();
        if mfa::verified(&value["user"]).next().is_some() && !mfa::two_steps_done(&access) {
            let factors = mfa::totp_ids(&value["user"]);
            if factors.is_empty() {
                let _ = mfa::auth(server, "POST", "logout?scope=local", Some(&access), json!({}));
                return Err(ts!("Esta conta usa uma segunda etapa que o SheepDesk não atende (só aplicativo autenticador). Remova-a no painel do Supabase.", "This account uses a second step that SheepDesk does not support (authenticator app only). Remove it in the Supabase dashboard.").into());
            }
            *self.waiting.lock().unwrap() = Some(Waiting { server: server.clone(), access, factors, email: email.into(), accept, since: Instant::now() });
            return Ok(());
        }
        self.enter(server, &value, email, accept)
    }

    fn sign_in_code(&self, code: &str) -> Result<(), String> {
        let code = mfa::check_code(code)?;
        let waiting = self.waiting.lock().unwrap().clone();
        let Some(w) = waiting.filter(|w| w.since.elapsed() < mfa::PATIENCE && self.config().server.as_ref() == Some(&w.server)) else {
            *self.waiting.lock().unwrap() = None;
            return Err(mfa::START_OVER.into());
        };
        let value = match mfa::verify(&w.server, &w.access, &w.factors, &code) {
            Ok(value) => value,
            Err(e) if e.is_final() || e.code == "mfa_verification_rejected" => {
                *self.waiting.lock().unwrap() = None;
                return Err(mfa::START_OVER.into());
            }
            Err(e) => return Err(auth_fail(e).text()),
        };
        *self.waiting.lock().unwrap() = None;
        self.enter(&w.server, &value, &w.email, w.accept)
    }

    fn cancel_code(&self) {
        let waiting = self.waiting.lock().unwrap().take();
        if let Some(w) = waiting {
            let _ = mfa::auth(&w.server, "POST", "logout?scope=local", Some(&w.access), json!({}));
        }
    }

    fn enter(&self, server: &Server, value: &Value, email: &str, accept: Option<(String, String)>) -> Result<(), String> {
        let user = value["user"]["id"].as_str().unwrap_or("").to_string();
        if user.is_empty() {
            return Err(ts!("Resposta de login sem token", "Login response without a token").into());
        }
        self.keep(server, &mut self.session.lock().unwrap(), value)?;
        self.clear_view();
        self.update(|c| {
            c.org = if c.user_id == user { std::mem::take(&mut c.org) } else { String::new() };
            c.user_id = user;
            c.email = email.into();
            c.relogin = None;
        })?;
        match accept {
            Some((code, name)) => self.accept(&code, &name),
            None => self.refresh(),
        }
    }

    /// Entrega um convite com a conta já conectada.
    fn accept(&self, code: &str, name: &str) -> Result<(), String> {
        let args = json!({ "p_code": invite::clean_code(code), "p_name": check_name(name)? });
        match self.rpc("sheepdesk_org_accept_invite", args) {
            Ok(org) => {
                *self.founder.lock().unwrap() = None;
                if let Some(id) = org.as_str() {
                    self.update(|c| c.org = id.into())?;
                }
                self.refresh()
            }
            Err(e) => {
                // A conta entrou, mas não é membro: a tela oferece tentar o convite de novo.
                let _ = self.refresh();
                Err(e.text())
            }
        }
    }

    fn founder_sql(&self, org: &str, email: &str) -> Result<String, String> {
        let org = check_name(org)?;
        let email = email.trim().to_lowercase();
        if email.len() > 254 || email.split_once('@').is_none_or(|(u, d)| u.is_empty() || d.is_empty()) || email.chars().any(char::is_whitespace) {
            return Err(server::text_of("sheepdesk_org:bad_email").unwrap_or_default());
        }
        // Copiar de novo para o mesmo e-mail não troca o código: o SQL já rodado continua valendo.
        let mut founder = self.founder.lock().unwrap();
        let code = founder.take().filter(|f| f.0 == email).map_or_else(server::new_code, |f| f.1);
        let sql = server::first_admin_sql(&org, &email, &code);
        *founder = Some((email, code));
        Ok(sql)
    }

    // Segunda etapa -----------------------------------------------------------------------------

    fn account(&self) -> Result<(Server, String, Value), Fail> {
        let (server, token) = self.access()?;
        match mfa::auth(&server, "GET", "user", Some(&token), Value::Null) {
            Ok(user) => Ok((server, token, user)),
            Err(e) if e.is_final() => Err(self.ended(&mut self.session.lock().unwrap(), Lost::Ended)),
            Err(e) => Err(auth_fail(e)),
        }
    }

    fn mfa_enroll(&self) -> Result<Enroll, String> {
        let (server, token, user) = self.account()?;
        if mfa::verified(&user).next().is_some() {
            return Err(ts!("A verificação em duas etapas já está ativa nesta conta.", "Two-step verification is already active on this account.").into());
        }
        mfa::begin_enroll(&server, &token, &user)
    }

    /// Confere o código e troca a sessão pela que passou pelas duas etapas.
    fn step_up(&self, factors: &[String], code: &str) -> Result<(Server, String), String> {
        let code = mfa::check_code(code)?;
        let (server, token) = self.access()?;
        let mut session = self.session.lock().unwrap();
        let value = mfa::verify(&server, &token, factors, &code).map_err(|e| auth_fail(e).text())?;
        self.keep(&server, &mut session, &value)?;
        Ok((server, session.access.clone()))
    }

    fn mfa_disable(&self, code: &str) -> Result<(), String> {
        let (_, _, user) = self.account()?;
        let factors = mfa::totp_ids(&user);
        if !factors.is_empty() {
            let (server, token) = self.step_up(&factors, code)?;
            for factor in &factors {
                mfa::auth(&server, "DELETE", &format!("factors/{factor}"), Some(&token), Value::Null).map_err(|e| auth_fail(e).text())?;
            }
            self.session.lock().unwrap().valid_until = None;
        }
        self.refresh()
    }

    /// Troca a senha, conferindo a atual: um computador destravado não basta para tomar a conta.
    fn change_password(&self, current: &str, new: &str) -> Result<(), String> {
        let (server, token) = self.access()?;
        let checked = self.password(&server, &self.config().email, current).map_err(|e| match e.code.as_str() {
            "invalid_credentials" | "invalid_grant" => ts!("A senha atual não confere.", "The current password is wrong.").into(),
            _ => auth_fail(e).text(),
        })?;
        if let Some(extra) = checked["access_token"].as_str() {
            let _ = mfa::auth(&server, "POST", "logout?scope=local", Some(extra), json!({}));
        }
        mfa::auth(&server, "PUT", "user", Some(&token), json!({ "password": new, "current_password": current })).map_err(|e| match e.code.as_str() {
            "same_password" => ts!("A senha nova é igual à atual.", "The new password is the same as the current one.").into(),
            _ => auth_fail(e).text(),
        })?;
        Ok(())
    }

    fn org_id(&self) -> Result<String, String> {
        Some(self.config().org).filter(|o| !o.is_empty()).ok_or_else(|| server::text_of("sheepdesk_org:not_member").unwrap_or_default())
    }
}

fn owner(config: &Config) -> String {
    format!("{} {}", config.server.as_ref().map_or("", |s| &s.url), config.user_id)
}

/// Tudo o que a tela pode mudar na organização. Uma lista fechada: cada item é uma função do banco,
/// que confere o papel de quem chama.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    Update { name: String, require_mfa: bool },
    UpdateMe { name: String },
    RevokeInvite { invite: String },
    SetRole { user: String, role: String },
    RemoveMember { user: String },
    Leave,
    SaveTeam { team: Option<String>, name: String },
    DeleteTeam { team: String },
    SetTeamMember { team: String, user: String, role: Option<String> },
    SaveProject { project: Option<String>, name: String, address: String, everyone: bool, teams: Vec<String> },
    DeleteProject { project: String },
    /// Sem projeto: o padrão da organização. Com projeto e sem `reviewers`: volta ao padrão.
    SaveReviewSettings { project: Option<String>, reviewers: Option<String>, pre_review: Option<String>, block_severity: Option<String>, max_lines: Option<u32> },
    SaveRule { rule: Option<String>, project: Option<String>, body: String, source_url: Option<String>, active: bool },
    DeleteRule { rule: String },
    ClaimReview { project: String, number: u64, take: bool },
    ReleaseReview { project: String, number: u64 },
    SaveSkillSettings { approval: String },
    /// `hash`: o conteúdo que a pessoa leu antes de decidir.
    DecideSkill { version: String, hash: String, approve: bool, reason: String },
    WithdrawSkill { version: String, reason: String },
    ArchiveSkill { skill: String, archived: bool },
    DeleteSkill { skill: String },
    /// Sem versão: tira do kit.
    SetKitSkill { project: String, skill: String, version: Option<String> },
    /// Sem `mode`: volta ao padrão.
    SaveTaskSettings { project: Option<String>, mode: Option<String>, url: String },
    SaveEnvironment { environment: Option<String>, project: String, name: String, method: String, r#ref: String, source: String },
    DeleteEnvironment { environment: String },
    MarkPublished { environment: String, sha: String },
    SaveServer { server: Option<String>, project: Option<String>, shared: teamservers::Shared },
    DeleteServer { server: String },
}

impl Action {
    fn call(self, org: &str, gitlab_base: &str) -> Result<(&'static str, Value), String> {
        Ok(match self {
            Action::Update { name, require_mfa } => ("sheepdesk_org_update", json!({ "p_org": org, "p_name": name, "p_require_mfa": require_mfa })),
            Action::UpdateMe { name } => ("sheepdesk_org_update_me", json!({ "p_org": org, "p_name": name })),
            Action::RevokeInvite { invite } => ("sheepdesk_org_revoke_invite", json!({ "p_org": org, "p_invite": invite })),
            Action::SetRole { user, role } => ("sheepdesk_org_set_role", json!({ "p_org": org, "p_user": user, "p_role": role })),
            Action::RemoveMember { user } => ("sheepdesk_org_remove_member", json!({ "p_org": org, "p_user": user })),
            Action::Leave => ("sheepdesk_org_leave", json!({ "p_org": org })),
            Action::SaveTeam { team, name } => ("sheepdesk_org_save_team", json!({ "p_org": org, "p_team": team, "p_name": name })),
            Action::DeleteTeam { team } => ("sheepdesk_org_delete_team", json!({ "p_org": org, "p_team": team })),
            Action::SetTeamMember { team, user, role } => ("sheepdesk_org_set_team_member", json!({ "p_org": org, "p_team": team, "p_user": user, "p_role": role })),
            Action::SaveProject { project, name, address, everyone, teams } => {
                let repo = repo::parse_shared(&address, Some(gitlab_base))?;
                let name = if name.trim().is_empty() { repo.name.clone() } else { name };
                ("sheepdesk_org_save_project", json!({ "p_org": org, "p_project": project, "p_name": name, "p_repo_key": repo.key, "p_clone_url": repo.url, "p_everyone": everyone, "p_teams": teams }))
            }
            Action::DeleteProject { project } => ("sheepdesk_org_delete_project", json!({ "p_org": org, "p_project": project })),
            Action::SaveReviewSettings { project, reviewers, pre_review, block_severity, max_lines } => (
                "sheepdesk_org_save_review_settings",
                json!({ "p_org": org, "p_project": project, "p_reviewers": reviewers, "p_pre_review": pre_review, "p_block": block_severity, "p_max_lines": max_lines }),
            ),
            Action::SaveRule { rule, project, body, source_url, active } => {
                ("sheepdesk_org_save_rule", json!({ "p_org": org, "p_rule": rule, "p_project": project, "p_body": body, "p_source": source_url, "p_active": active }))
            }
            Action::DeleteRule { rule } => ("sheepdesk_org_delete_rule", json!({ "p_org": org, "p_rule": rule })),
            Action::ClaimReview { project, number, take } => ("sheepdesk_org_claim_review", json!({ "p_org": org, "p_project": project, "p_number": number, "p_take": take })),
            Action::ReleaseReview { project, number } => ("sheepdesk_org_release_review", json!({ "p_org": org, "p_project": project, "p_number": number })),
            Action::SaveSkillSettings { approval } => ("sheepdesk_org_save_skill_settings", json!({ "p_org": org, "p_approval": approval })),
            Action::DecideSkill { version, hash, approve, reason } => ("sheepdesk_org_decide_skill", json!({ "p_org": org, "p_version": version, "p_hash": hash, "p_approve": approve, "p_reason": reason })),
            Action::WithdrawSkill { version, reason } => ("sheepdesk_org_withdraw_skill", json!({ "p_org": org, "p_version": version, "p_reason": reason })),
            Action::ArchiveSkill { skill, archived } => ("sheepdesk_org_archive_skill", json!({ "p_org": org, "p_skill": skill, "p_archived": archived })),
            Action::DeleteSkill { skill } => ("sheepdesk_org_delete_skill", json!({ "p_org": org, "p_skill": skill })),
            Action::SetKitSkill { project, skill, version } => ("sheepdesk_org_set_kit_skill", json!({ "p_org": org, "p_project": project, "p_skill": skill, "p_version": version })),
            Action::SaveTaskSettings { project, mode, url } => {
                let url = url.trim();
                if mode.as_deref() == Some("link") && !tickets::link_ok(url) {
                    return Err(server::text_of("sheepdesk_org:bad_tasks").unwrap_or_default());
                }
                ("sheepdesk_org_save_task_settings", json!({ "p_org": org, "p_project": project, "p_mode": mode, "p_url": url }))
            }
            Action::SaveEnvironment { environment, project, name, method, r#ref, source } => {
                let (r#ref, source) = (r#ref.trim(), source.trim());
                deploys::check_ref(&method, r#ref)?;
                if !source.is_empty() {
                    deploys::check_ref("branch", source)?;
                }
                ("sheepdesk_org_save_environment", json!({ "p_org": org, "p_environment": environment, "p_project": project, "p_name": name, "p_method": method, "p_ref": r#ref, "p_source": source }))
            }
            Action::DeleteEnvironment { environment } => ("sheepdesk_org_delete_environment", json!({ "p_org": org, "p_environment": environment })),
            Action::MarkPublished { environment, sha } => {
                deploys::check_sha(&sha)?;
                ("sheepdesk_org_mark_published", json!({ "p_org": org, "p_environment": environment, "p_sha": sha }))
            }
            Action::SaveServer { server, project, shared } => {
                let s = teamservers::check(&shared)?;
                (
                    "sheepdesk_org_save_server",
                    json!({ "p_org": org, "p_server": server, "p_project": project, "p_name": s.name, "p_host": s.host, "p_port": s.port, "p_environment": s.environment, "p_log_dirs": s.log_dirs, "p_db_engine": s.db_engine, "p_db_name": s.db_name }),
                )
            }
            Action::DeleteServer { server } => ("sheepdesk_org_delete_server", json!({ "p_org": org, "p_server": server })),
        })
    }
}

// Comandos --------------------------------------------------------------------------------------

/// Roda com a vez só desta operação e devolve o estado novo.
async fn with(app: State<'_, App>, f: impl FnOnce(&App) -> Result<(), String> + Send + 'static) -> Result<Status, String> {
    blocking(app, move |a| {
        let gate = a.org.gate.clone();
        let _turn = gate.lock().unwrap_or_else(|e| e.into_inner());
        let done = f(&a);
        // Saiu, foi removida ou trocou de organização: os avisos esquecem o que era de lá.
        alerts::tidy(&a);
        done?;
        Ok(a.org.status())
    })
    .await
}

#[tauri::command]
pub fn org_status(app: State<'_, App>) -> Status {
    app.org.status()
}

#[tauri::command]
pub async fn org_refresh(app: State<'_, App>) -> Result<Status, String> {
    with(app, |a| a.org.refresh()).await
}

#[tauri::command]
pub async fn org_set_server(app: State<'_, App>, url: String, key: String) -> Result<Status, String> {
    with(app, move |a| {
        let clear = url.trim().is_empty() && key.trim().is_empty();
        let server = if clear { None } else { Some(Server::parse(&url, &key)?) };
        if server.as_ref().is_some_and(|s| a.remote.uses(s)) {
            return Err(SAME_PROJECT.into());
        }
        a.org.set_server(server)
    })
    .await
}

/// Confere cada passo da montagem no projeto.
#[tauri::command]
pub async fn org_check(app: State<'_, App>) -> Result<server::Checks, String> {
    blocking(app, |a| {
        let found = server::check(&a.org.server()?)?;
        *a.org.schema.lock().unwrap() = found.schema;
        Ok(found)
    })
    .await
}

#[tauri::command]
pub fn org_schema_sql() -> String {
    server::schema_sql()
}

/// O que está escrito num convite, para a pessoa conferir antes de criar a conta. Sem rede.
#[tauri::command]
pub fn org_read_invite(text: String) -> Result<Value, String> {
    let invite = Invite::parse(&text)?;
    Ok(json!({ "url": invite.server.url, "email": invite.email }))
}

#[tauri::command]
pub async fn org_join(app: State<'_, App>, invite: String, name: String, password: String) -> Result<Status, String> {
    with(app, move |a| {
        let invite = Invite::parse(&invite)?;
        if a.remote.uses(&invite.server) {
            return Err(SAME_PROJECT.into());
        }
        a.org.join(&invite, &name, &password)
    })
    .await
}

/// O SQL que cria a organização e o convite do primeiro administrador.
#[tauri::command]
pub fn org_founder_sql(app: State<'_, App>, org: String, email: String) -> Result<String, String> {
    app.org.founder_sql(&org, &email)
}

#[tauri::command]
pub async fn org_founder_join(app: State<'_, App>, name: String, password: String) -> Result<Status, String> {
    with(app, move |a| {
        let (email, code) = a.org.founder.lock().unwrap().clone().ok_or(ts!("Copie de novo o comando do primeiro administrador e rode-o no Supabase: o anterior não vale mais.", "Copy the first administrator's command again and run it in Supabase: the previous one is no longer valid."))?;
        a.org.join(&Invite { server: a.org.server()?, email, code }, &name, &password)
    })
    .await
}

#[tauri::command]
pub async fn org_sign_in(app: State<'_, App>, email: String, password: String) -> Result<Status, String> {
    with(app, move |a| a.org.sign_in(email.trim(), &password)).await
}

#[tauri::command]
pub async fn org_sign_in_code(app: State<'_, App>, code: String) -> Result<Status, String> {
    with(app, move |a| a.org.sign_in_code(&code)).await
}

#[tauri::command]
pub async fn org_sign_in_cancel(app: State<'_, App>) -> Result<Status, String> {
    with(app, |a| {
        a.org.cancel_code();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn org_sign_out(app: State<'_, App>) -> Result<Status, String> {
    with(app, |a| a.org.sign_out()).await
}

/// Convite para uma conta já conectada. Aceita o texto inteiro ou só o código.
#[tauri::command]
pub async fn org_accept(app: State<'_, App>, invite: String, name: String) -> Result<Status, String> {
    with(app, move |a| {
        let code = match Invite::parse(&invite) {
            Ok(i) if a.org.server()?.url != i.server.url => return Err(ts!("Este convite é de outra organização. Saia desta conta para usá-lo.", "This invitation is from another organization. Sign out of this account to use it.").into()),
            Ok(i) => i.code,
            Err(_) => invite,
        };
        a.org.accept(&code, &name)
    })
    .await
}

#[tauri::command]
pub async fn org_select(app: State<'_, App>, org: String) -> Result<Status, String> {
    with(app, move |a| {
        a.org.update(|c| c.org = org)?;
        a.org.refresh()
    })
    .await
}

#[tauri::command]
pub async fn org_do(app: State<'_, App>, action: Action) -> Result<Status, String> {
    with(app, move |a| {
        let (name, args) = action.call(&a.org.org_id()?, &a.gitlab_base_url())?;
        a.org.change(name, args).map(|_| ())
    })
    .await
}

#[derive(Serialize)]
pub struct Invited {
    text: String,
    email: String,
    expires_at: String,
    status: Status,
}

/// Cria um convite. O texto aparece só agora: o banco guarda o hash do código.
#[tauri::command]
pub async fn org_invite(app: State<'_, App>, email: String, role: String, team: Option<String>, team_role: String, days: u32) -> Result<Invited, String> {
    blocking(app, move |a| {
        let _turn = a.org.gate.lock().unwrap_or_else(|e| e.into_inner());
        let args = json!({ "p_org": a.org.org_id()?, "p_email": email, "p_role": role, "p_team": team, "p_team_role": team_role, "p_days": days });
        let made = a.org.change("sheepdesk_org_invite", args)?;
        let field = |k: &str| made[k].as_str().unwrap_or("").to_string();
        let text = Invite { server: a.org.server()?, email: field("email"), code: field("code") }.text();
        Ok(Invited { text, email: field("email"), expires_at: field("expires_at"), status: a.org.status() })
    })
    .await
}

#[tauri::command]
pub async fn org_about_me(app: State<'_, App>) -> Result<Value, String> {
    blocking(app, |a| {
        let _turn = a.org.gate.lock().unwrap_or_else(|e| e.into_inner());
        Ok(a.org.rpc("sheepdesk_org_about_me", json!({ "p_org": a.org.org_id()? }))?)
    })
    .await
}

#[tauri::command]
pub async fn org_change_password(app: State<'_, App>, current: String, new: String) -> Result<Status, String> {
    with(app, move |a| a.org.change_password(&current, &new)).await
}

#[tauri::command]
pub async fn org_mfa_enroll(app: State<'_, App>) -> Result<Enroll, String> {
    blocking(app, |a| a.org.mfa_enroll()).await
}

#[tauri::command]
pub async fn org_mfa_activate(app: State<'_, App>, factor: String, code: String) -> Result<Status, String> {
    with(app, move |a| {
        if !factor.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
            return Err(ts!("Cadastro inválido. Comece de novo.", "Invalid registration. Start again.").into());
        }
        a.org.step_up(&[factor], &code)?;
        a.org.refresh()
    })
    .await
}

#[tauri::command]
pub async fn org_mfa_discard(app: State<'_, App>, factor: String) -> Result<Status, String> {
    with(app, move |a| {
        let (server, token, user) = a.org.account()?;
        mfa::drop_pending(&server, &token, &user, &factor)
    })
    .await
}

#[tauri::command]
pub async fn org_mfa_disable(app: State<'_, App>, code: String) -> Result<Status, String> {
    with(app, move |a| a.org.mfa_disable(&code)).await
}

/// Os projetos da equipe vistos deste computador: a pasta ligada e as que parecem ser do mesmo repositório.
#[tauri::command]
pub async fn org_local(app: State<'_, App>) -> Result<Vec<links::Local>, String> {
    blocking(app, |a| {
        let projects = a.org.view.lock().unwrap().snapshot.as_ref().map(links::shared).unwrap_or_default();
        links::local(&a, &projects)
    })
    .await
}

/// Liga uma pasta a um projeto da equipe, só neste computador. Se o `origin` dela é outro
/// repositório, só com `force`.
#[tauri::command]
pub async fn org_link(app: State<'_, App>, project: String, local: i64, force: bool) -> Result<(), String> {
    blocking(app, move |a| {
        let key = a.org.view.lock().unwrap().snapshot.as_ref().map(links::shared).unwrap_or_default().into_iter().find(|(id, _)| *id == project).map(|(_, key)| key);
        let key = key.ok_or_else(|| server::text_of("sheepdesk_org:not_found").unwrap_or_default())?;
        links::link(&a, &project, &key, local, force)?;
        alerts::changed(&a);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn org_unlink(app: State<'_, App>, project: String) -> Result<(), String> {
    blocking(app, move |a| {
        links::unlink(&a.db.lock().unwrap(), &project)?;
        alerts::changed(&a);
        Ok(())
    })
    .await
}

/// O endereço do repositório de um projeto local, para cadastrá-lo na equipe.
#[tauri::command]
pub async fn org_repo_of(app: State<'_, App>, local: i64) -> Result<Value, String> {
    blocking(app, move |a| {
        let project = a.project(local)?;
        let repo = links::origin(&project.path, &a.gitlab_base_url()).ok_or(ts!("Esta pasta não tem um remoto \"origin\" que eu reconheça. Digite o endereço do repositório.", "This folder has no recognizable \"origin\" remote. Enter the repository address."))?;
        Ok(json!({ "address": if repo.alias { String::new() } else { repo.url }, "name": project.name, "alias": repo.alias }))
    })
    .await
}

#[cfg(test)]
mod tests;
