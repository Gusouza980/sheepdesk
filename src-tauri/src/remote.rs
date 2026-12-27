//! Acesso remoto: o app consulta uma fila de pedidos no Supabase e executa,
//! de uma lista fechada de ações, os que o dono mandou de outro aparelho.

use crate::{blocking, App};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::State;

#[path = "remote_ai.rs"]
mod ai;
pub(crate) use ai::{home as ai_home, locate_claude, login_file, sh_ok, PROBE as BWRAP_PROBE};
#[path = "remote_full.rs"]
mod full;
pub(crate) use full::HIDDEN;
#[path = "remote_pr.rs"]
mod pr;
#[path = "remote_push.rs"]
mod push;
#[path = "remote_work.rs"]
pub(crate) mod works;
#[path = "remote_mfa.rs"]
pub(crate) mod mfa;
#[path = "remote_digest.rs"]
mod digests;
pub use digests::DigestPhone;
#[path = "remote_server.rs"]
pub(crate) mod server;
use server::Server;

const TOKEN: &str = "remote-refresh-token";
const CHANGED: crate::i18n::Msg = msg!("A conta ou o projeto do acesso remoto mudou", "The remote access account or project changed");
/// As chamadas são pequenas: se uma demora mais que isso, a conexão morreu.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(15);

/// O que fica em disco. O token de sessão vai para o cofre do sistema, não para cá.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    /// O projeto Supabase do usuário. Vazio: acesso remoto desligado, sem nenhuma chamada de rede.
    server: Option<Server>,
    /// Endereço da PWA do usuário, só para mostrar na tela.
    pwa: String,
    /// Há liberações guardadas de antes de o projeto ser configurável (ou de antes da troca de
    /// endereço sem ter entrado): falta entrar de novo para saber se são deste projeto.
    relogin: bool,
    /// Por que é preciso entrar de novo, quando foi a sessão que deixou de valer.
    relogin_why: Option<mfa::Lost>,
    enabled: bool,
    email: String,
    machine_id: String,
    machine_name: String,
    /// Projetos liberados: id local -> id no Supabase.
    projects: BTreeMap<i64, String>,
    /// Entre os liberados, os que também deixam ler os logs.
    logs: BTreeSet<i64>,
    /// Entre os liberados, os que também deixam ver a branch e atualizar pelo Git.
    git: BTreeSet<i64>,
    /// Entre os liberados, os que também aceitam tarefas de IA.
    ai: BTreeSet<i64>,
    /// Acesso total. Só muda por comando do próprio app, nunca pelo que vem do servidor.
    full: bool,
    /// Até quando o Acesso total vale, em segundos desde 1970 (0 = sem prazo).
    full_until: u64,
    /// Prazo escolhido, em horas (0 = nunca). Vazio = 8.
    full_hours: Option<u32>,
    /// O que cada projeto pode fazer com o Acesso total ligado.
    ai_full: BTreeMap<i64, full::ProjectFull>,
    /// Entre os liberados, os que deixam ver PRs, fazer code review, comentar no PR e ler as
    /// tarefas pelo celular. Separado da IA e do Acesso total.
    pr: BTreeSet<i64>,
    /// Entre os com PRs liberados, os que deixam criar e mover tarefas pelo celular.
    tasks: BTreeSet<i64>,
    /// Entre os com PRs liberados, os que deixam acompanhar e parar execuções, e revisar e enviar trabalhos.
    work: BTreeSet<i64>,
    /// Responder à IA pelo celular. Exige `work`.
    #[serde(default)]
    reply: BTreeSet<i64>,
    /// Avisos no celular com o app fechado (Web Push), enviados por este computador.
    push: bool,
}

#[derive(Default)]
struct Session {
    access: String,
    valid_until: Option<Instant>,
}

#[derive(Clone)]
pub struct Remote {
    path: PathBuf,
    config: Arc<Mutex<Config>>,
    /// Também serializa as renovações: o refresh token muda a cada uso.
    session: Arc<Mutex<Session>>,
    error: Arc<Mutex<Option<String>>>,
    secrets: crate::secrets::Secrets,
    /// Projetos com um pedido em execução: um de cada vez por projeto.
    busy: Arc<Mutex<BTreeSet<i64>>>,
    /// Pedidos que este processo pegou e ainda não terminou de reportar.
    in_flight: Arc<Mutex<BTreeSet<String>>>,
    /// Acesso total: "Parar tudo", o que está rodando e as aprovações em espera.
    full: full::State,
    /// PRs e code review pelo celular: pedidos em execução e contagens do cartão.
    pr: pr::State,
    /// Trabalhos pelo celular: o consumo já lido das execuções.
    work: works::Spent,
    /// Avisos no celular: o que já foi avisado, o teto por hora e quantos aparelhos.
    push: push::State,
    /// Resumo do dia: o que está em andamento e o que a IA fez.
    digest: digests::State,
    /// O que se sabe da versão do banco, e quando foi conferido.
    schema: Arc<Mutex<(server::Schema, Option<Instant>)>>,
    /// Verificação em duas etapas: o que se sabe da conta, login esperando o código, sessão recusada.
    mfa: mfa::State,
    /// Sobe a cada saída da conta ou troca de projeto. Um trabalho começado antes (`pin`) perde o
    /// acesso: nada de um projeto vai parar no outro.
    epoch: Arc<AtomicU64>,
    pin: Option<u64>,
}

#[derive(Deserialize)]
struct Command {
    id: String,
    project_id: String,
    action: String,
    service: Option<String>,
}

/// As únicas coisas que um pedido pode provocar nesta máquina.
#[derive(Clone, Debug, PartialEq)]
enum Action {
    Up(Option<String>),
    Down,
    Restart(String),
    Logs(String),
    Pull,
    PullUp,
}

impl Action {
    fn parse(action: &str, service: Option<String>) -> Result<Self, String> {
        match (action, service) {
            ("up", service) => Ok(Action::Up(service)),
            ("down", None) => Ok(Action::Down),
            ("restart_service", Some(s)) => Ok(Action::Restart(s)),
            ("logs", Some(s)) => Ok(Action::Logs(s)),
            ("git_pull", None) => Ok(Action::Pull),
            ("git_pull_up", None) => Ok(Action::PullUp),
            _ => Err(ts!("Pedido inválido", "Invalid request").into()),
        }
    }

    fn service(&self) -> Option<&String> {
        match self {
            Action::Up(s) => s.as_ref(),
            Action::Down | Action::Pull | Action::PullUp => None,
            Action::Restart(s) | Action::Logs(s) => Some(s),
        }
    }
}

trait Host: Clone + Send + 'static {
    /// Executa a ação no projeto local, informando as linhas de saída conforme chegam.
    /// O texto devolvido vira o resultado do pedido (hoje, só os logs devolvem algo).
    fn run(&self, id: i64, action: &Action, observer: &dyn Fn(&[String])) -> Result<Option<String>, String>;
    fn cancel(&self, id: i64);
}

impl Host for App {
    fn run(&self, id: i64, action: &Action, observer: &dyn Fn(&[String])) -> Result<Option<String>, String> {
        // O Git não depende do compose: resolve antes de carregar o Docker.
        if matches!(action, Action::Pull | Action::PullUp) {
            observer(&[ts!("Atualizando o código...", "Updating the code...").to_string()]);
            let summary = update_code(&self.repo(id)?)?;
            // Sem compose, "atualizar e subir" é só atualizar: não há containers para subir.
            // Se nem der para ler o projeto, segue como antes e o erro aparece ao subir.
            let has_compose = self.load(&self.project(id)?, false).map_or(true, |l| l.has_compose);
            if *action == Action::PullUp && !has_compose {
                return Ok(Some(format!("{summary} {}", without_compose_note())));
            }
            if *action == Action::PullUp {
                match self.up_observed(id, None, observer) {
                    Ok(conflicts) => {
                        if let Some(c) = conflicts.first() {
                            return Err(tr!("{summary} Mas não subiu: porta {} em uso por {}", "{summary} But it did not start: port {} in use by {}", c.port, c.used_by));
                        }
                    }
                    Err(e) if e == crate::compose_run::CANCELLED => return Err(e),
                    Err(e) => return Err(tr!("{summary} Mas não subiu:\n{e}", "{summary} But it did not start:\n{e}")),
                }
            }
            return Ok(Some(summary));
        }
        let project = self.project(id)?;
        let loaded = self.load(&project, true)?;
        gate_without_compose(action, loaded.has_compose)?;
        if let Some(name) = action.service() {
            if name.starts_with('-') || !loaded.config.clone()?.services.contains_key(name) {
                return Err(ts!("Esse serviço não existe no projeto", "This service does not exist in the project").into());
            }
        }
        match action {
            Action::Up(service) => {
                if let Some(c) = self.up_observed(id, service.clone(), observer)?.first() {
                    return Err(tr!("Porta {} em uso por {}", "Port {} in use by {}", c.port, c.used_by));
                }
            }
            Action::Pull | Action::PullUp => unreachable!(),
            Action::Down => self.compose_live(&project, &loaded, &["down"], observer)?,
            Action::Restart(service) => self.compose_live(&project, &loaded, &["restart", service], observer)?,
            Action::Logs(service) => {
                let location = &loaded.location;
                let args = ["compose", "logs", "--no-color", "--tail", "100", service.as_str()];
                let (program, args) = crate::sail::docker(&crate::sail::env(location), &args);
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                let text = location.runner.run_combined(Some(&location.exec_dir), program, &args)?;
                return Ok(Some(if text.trim().is_empty() { ts!("Sem logs.", "No logs.").into() } else { text }));
            }
        }
        Ok(None)
    }

    fn cancel(&self, id: i64) {
        self.composing.cancel(id);
    }
}

/// Complemento do resumo quando o celular pede "atualizar e subir" num projeto sem compose.
fn without_compose_note() -> &'static str {
    ts!("Este projeto não usa Docker, então não há o que subir.", "This project does not use Docker, so there is nothing to start.")
}

/// Sem compose, só o Git faz sentido; subir, parar, reiniciar e logs voltam com a mensagem
/// neutra, sem chamar o Docker.
fn gate_without_compose(action: &Action, has_compose: bool) -> Result<(), String> {
    if has_compose || matches!(action, Action::Pull | Action::PullUp) {
        Ok(())
    } else {
        Err(crate::docker::NO_COMPOSE.into())
    }
}

/// Traz os commits novos da branch atual, e só quando dá para fazer sem decidir nada:
/// sem alterações locais e sem divergência.
fn update_code(repo: &crate::git::Repo) -> Result<String, String> {
    repo.fetch().map_err(|e| without_credentials(&e))?;
    let head = repo.status()?.head;
    if head.upstream.is_none() {
        return Err(tr!("A branch {} não acompanha nenhuma branch remota.", "The branch {} does not track any remote branch.", head.branch));
    }
    if head.behind == 0 {
        return Ok(tr!("{} já está atualizada.", "{} is already up to date.", head.branch));
    }
    if head.files.iter().any(|f| !f.untracked) {
        return Err(ts!("Há alterações não commitadas no computador. Nada foi atualizado.", "There are uncommitted changes on the computer. Nothing was updated.").into());
    }
    if head.ahead > 0 {
        return Err(tr!("A branch {} divergiu da remota. Resolva no computador; nada foi atualizado.", "The branch {} diverged from the remote. Resolve it on the computer; nothing was updated.", head.branch));
    }
    repo.pull().map_err(|e| without_credentials(&e))?;
    let plural = if head.behind == 1 { ts!("commit novo", "new commit") } else { ts!("commits novos", "new commits") };
    Ok(tr!("{} {plural} em {}.", "{} {plural} in {}.", head.behind, head.branch))
}

/// Erros do Git citam a URL do remoto, que pode trazer usuário e token.
fn without_credentials(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("://") {
        let (before, after) = rest.split_at(start + 3);
        out.push_str(before);
        let end = after.find(|c: char| c == '/' || c.is_whitespace() || c == '\'').unwrap_or(after.len());
        rest = match after[..end].rfind('@') {
            Some(at) => &after[at + 1..],
            None => after,
        };
    }
    out + rest
}

/// O refresh token guardado, só se for deste endereço. O formato antigo (sem endereço) não diz de
/// qual projeto é, então não é usado em nenhum.
pub(crate) fn token_of<'a>(saved: &'a str, url: &str) -> Option<&'a str> {
    saved.split_once(' ').filter(|(origin, token)| *origin == url && !token.is_empty()).map(|(_, token)| token)
}

/// Senhas e tokens que apareçam num texto saem antes de ele ir a outro lugar.
pub(crate) fn hide_secrets(text: &str) -> String {
    full::redact(text)
}

fn tail(text: &str, max: usize) -> String {
    let skip = text.chars().count().saturating_sub(max);
    text.chars().skip(skip).collect()
}

impl Remote {
    pub fn new(data_dir: &std::path::Path, secrets: crate::secrets::Secrets) -> Self {
        let path = data_dir.join("remote.json");
        let config = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let config = Self::sane(config);
        Remote {
            path,
            config: Arc::new(Mutex::new(config)),
            session: Default::default(),
            error: Default::default(),
            secrets,
            busy: Default::default(),
            in_flight: Default::default(),
            full: Default::default(),
            pr: Default::default(),
            work: Default::default(),
            push: Default::default(),
            digest: Default::default(),
            schema: Default::default(),
            mfa: Default::default(),
            epoch: Default::default(),
            pin: None,
        }
    }

    /// Sem projeto configurado (ou com um que não passa na conferência), nada fica ligado. As
    /// liberações antigas esperam o usuário entrar de novo.
    fn sane(mut config: Config) -> Config {
        config.server = config.server.and_then(Server::checked);
        if config.server.is_none() && !config.machine_id.is_empty() {
            config.relogin = true;
        }
        if config.server.is_none() || config.relogin {
            config.enabled = false;
            config.full = false;
            config.full_until = 0;
        }
        config
    }

    /// Uma cópia que só vale enquanto a conta e o projeto forem os de agora.
    fn pinned(&self) -> Self {
        Remote { pin: Some(self.pin.unwrap_or_else(|| self.epoch.load(Ordering::SeqCst))), ..self.clone() }
    }

    fn stale(&self) -> bool {
        self.pin.is_some_and(|p| p != self.epoch.load(Ordering::SeqCst))
    }

    /// O acesso remoto pessoal já usa este projeto Supabase?
    pub(crate) fn uses(&self, other: &Server) -> bool {
        self.config.lock().unwrap().server.as_ref().is_some_and(|s| s.same_project(other))
    }

    /// Com o acesso ligado, fechar a janela precisa manter o app vivo.
    pub fn enabled(&self) -> bool {
        self.config().enabled
    }

    fn config(&self) -> Config {
        // Um trabalho de antes da troca vê o acesso desligado e se encerra.
        if self.stale() {
            return Config::default();
        }
        self.config.lock().unwrap().clone()
    }

    fn update(&self, change: impl FnOnce(&mut Config)) -> Result<(), String> {
        if self.stale() {
            return Err(CHANGED.into());
        }
        let mut config = self.config.lock().unwrap();
        change(&mut config);
        let text = serde_json::to_string_pretty(&*config).map_err(|e| e.to_string())?;
        std::fs::write(&self.path, text).map_err(|e| e.to_string())
    }

    fn token_request(server: &Server, grant: &str, body: Value) -> Result<Value, mfa::AuthError> {
        mfa::auth(server, "POST", &format!("token?grant_type={grant}"), None, body)
    }

    fn keep(&self, server: &Server, session: &mut Session, value: &Value) -> Result<(), String> {
        let access = value["access_token"].as_str().ok_or(ts!("Resposta de login sem token", "Login response without a token"))?;
        let refresh = value["refresh_token"].as_str().ok_or(ts!("Resposta de login sem token", "Login response without a token"))?;
        self.note_session(value)?;
        // O token vai para o cofre junto do endereço a que pertence: nunca é enviado a outro.
        self.secrets.set(TOKEN, &format!("{} {refresh}", server.url))?;
        session.access = access.to_string();
        let lifetime = value["expires_in"].as_u64().unwrap_or(3600).saturating_sub(120);
        session.valid_until = Some(Instant::now() + Duration::from_secs(lifetime));
        Ok(())
    }

    /// O projeto e um token válido dele, lidos juntos: a troca de projeto espera esta trava, então
    /// o token de um nunca sai para o endereço do outro.
    fn access(&self) -> Result<(Server, String), String> {
        let mut session = self.session.lock().unwrap();
        if self.stale() {
            return Err(CHANGED.into());
        }
        let server = self.config.lock().unwrap().server.clone().ok_or(server::NOT_CONFIGURED)?;
        self.check_lost()?;
        if session.valid_until.is_some_and(|t| t > Instant::now()) {
            return Ok((server, session.access.clone()));
        }
        let saved = self.secrets.get(TOKEN).unwrap_or_default();
        let refresh = token_of(&saved, &server.url).ok_or(ts!("Entre na sua conta para usar o acesso remoto", "Sign in to your account to use remote access"))?;
        let value = Self::token_request(&server, "refresh_token", json!({ "refresh_token": refresh })).map_err(|e| self.refresh_failed(e))?;
        self.keep(&server, &mut session, &value)?;
        Ok((server, session.access.clone()))
    }

    /// Chamada à API REST do Supabase, já autenticada.
    fn rest(&self, method: &str, path: &str, body: Value) -> Result<Value, String> {
        self.rest_with(method, path, body, "return=representation")
    }

    /// Como `rest`, escolhendo o cabeçalho `Prefer` (ex.: ignorar duplicados ao reenviar).
    fn rest_with(&self, method: &str, path: &str, body: Value, prefer: &str) -> Result<Value, String> {
        let (status, value) = self.rest_raw(method, path, body, prefer)?;
        if !(200..300).contains(&status) {
            return Err(match &value {
                Value::String(text) => crate::http::error_message(text),
                other => crate::http::error_message(&other.to_string()),
            });
        }
        Ok(value)
    }

    /// Devolve o código e o corpo, para quem precisa saber por que falhou.
    fn rest_raw(&self, method: &str, path: &str, body: Value, prefer: &str) -> Result<(u16, Value), String> {
        let (server, token) = self.access()?;
        let agent = crate::http::agent_with(Some(TIMEOUT));
        let url = format!("{}/rest/v1/{path}", server.url);
        let bearer = format!("Bearer {token}");
        let sent = match method {
            "GET" => agent.get(url).header("apikey", &server.key).header("authorization", bearer).call(),
            "DELETE" => agent.delete(url).header("apikey", &server.key).header("authorization", bearer).call(),
            _ => {
                let request = if method == "PATCH" { agent.patch(url) } else { agent.post(url) };
                request
                    .header("apikey", &server.key)
                    .header("authorization", bearer)
                    .header("content-type", "application/json")
                    .header("prefer", prefer)
                    .send(body.to_string())
            }
        };
        let mut res = sent.map_err(|e| tr!("Sem conexão com o servidor: {e}", "No connection to the server: {e}"))?;
        let status = res.status();
        let text = res.body_mut().read_to_string().map_err(|e| e.to_string())?;
        if status.as_u16() == 401 && !self.stale() {
            self.session.lock().unwrap().valid_until = None;
        }
        // Erro que não é JSON (um proxy no caminho) segue como texto.
        let fallback = if status.is_success() { Value::Null } else { Value::String(text.clone()) };
        let value = serde_json::from_str(&text).unwrap_or(fallback);
        self.note_refusal(status.as_u16(), &value, &token);
        Ok((status.as_u16(), value))
    }

    fn finish(&self, command: &str, status: &str, result: Option<String>) {
        // O resultado importa: insiste até a conexão voltar. Só desiste se desligarem o acesso remoto.
        let path = format!("commands?id=eq.{command}&status=eq.running");
        let body = json!({ "status": status, "result": result });
        while self.enabled() {
            if self.rest("PATCH", &path, body.clone()).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(if cfg!(test) { 10 } else { 5000 }));
        }
    }

    /// Encerra os pedidos que constam como em execução mas que este processo não está
    /// executando: o app reiniciou, ou a resposta se perdeu logo depois de pegar o pedido.
    fn reconcile(&self) -> Result<(), String> {
        let machine = self.config().machine_id;
        let running = self.rest("GET", &format!("commands?machine_id=eq.{machine}&status=eq.running&select=id"), Value::Null)?;
        for row in running.as_array().into_iter().flatten() {
            let Some(id) = row["id"].as_str() else { continue };
            if self.in_flight.lock().unwrap().contains(id) {
                continue;
            }
            let body = json!({ "status": "failed", "result": ts!("O SheepDesk reiniciou ou perdeu a conexão no meio deste pedido. Confira o projeto e tente de novo.", "SheepDesk restarted or lost the connection in the middle of this request. Check the project and try again.") });
            self.rest("PATCH", &format!("commands?id=eq.{id}&status=eq.running"), body)?;
        }
        Ok(())
    }

    fn execute<H: Host>(&self, host: &H, command: Command) {
        let config = self.config();
        let Some(local) = config.projects.iter().find(|(_, id)| **id == command.project_id).map(|(k, _)| *k) else {
            return self.finish(&command.id, "failed", Some(ts!("Este projeto não está liberado neste computador", "This project is not allowed on this computer").into()));
        };
        let action = match Action::parse(&command.action, command.service.clone()) {
            Ok(action) => action,
            Err(e) => return self.finish(&command.id, "failed", Some(e)),
        };
        if matches!(action, Action::Logs(_)) && !config.logs.contains(&local) {
            return self.finish(&command.id, "failed", Some(ts!("Os logs deste projeto não estão liberados neste computador", "The logs of this project are not allowed on this computer").into()));
        }
        if matches!(action, Action::Pull | Action::PullUp) && !config.git.contains(&local) {
            return self.finish(&command.id, "failed", Some(ts!("O Git deste projeto não está liberado neste computador", "Git for this project is not allowed on this computer").into()));
        }
        if !self.busy.lock().unwrap().insert(local) {
            return self.finish(&command.id, "failed", Some(ts!("Já existe uma ação em andamento neste projeto", "There is already an action in progress in this project").into()));
        }
        let latest: Arc<Mutex<Option<String>>> = Default::default();
        let worker = {
            let (host, latest) = (host.clone(), latest.clone());
            std::thread::spawn(move || {
                host.run(local, &action, &|lines| {
                    if let Some(line) = lines.iter().rev().find(|l| !l.trim().is_empty()) {
                        *latest.lock().unwrap() = Some(line.trim().chars().take(300).collect());
                    }
                })
            })
        };
        let mut reported = None;
        while !worker.is_finished() {
            std::thread::sleep(Duration::from_millis(if cfg!(test) { 50 } else { 2000 }));
            let now = latest.lock().unwrap().clone();
            let path = format!("commands?id=eq.{}", command.id);
            let row = if now != reported {
                reported = now.clone();
                self.rest("PATCH", &path, json!({ "progress": now }))
            } else {
                self.rest("GET", &format!("{path}&select=cancel_requested"), Value::Null)
            };
            if row.is_ok_and(|r| r[0]["cancel_requested"] == true) {
                host.cancel(local);
            }
        }
        let outcome = worker.join().unwrap_or_else(|_| Err(ts!("Falha inesperada ao executar o pedido", "Unexpected failure while running the request").into()));
        self.busy.lock().unwrap().remove(&local);
        match outcome {
            Ok(output) => self.finish(&command.id, "done", output.map(|text| tail(&text, 20_000))),
            Err(e) if e == crate::compose_run::CANCELLED => self.finish(&command.id, "cancelled", None),
            // O fim da mensagem é onde o Docker diz o que deu errado.
            Err(e) => self.finish(&command.id, "failed", Some(tail(&e, 2000))),
        }
    }

    /// Pega no máximo um pedido da fila e começa a executá-lo.
    fn poll<H: Host>(&self, host: &H) -> Result<Option<std::thread::JoinHandle<()>>, String> {
        let machine = self.config().machine_id;
        let claimed = self.rest("POST", "rpc/claim_command", json!({ "p_machine": machine }))?;
        let Some(row) = claimed.get(0) else { return Ok(None) };
        let command: Command = serde_json::from_value(row.clone()).map_err(|e| e.to_string())?;
        let (remote, host) = (self.pinned(), host.clone());
        let id = command.id.clone();
        self.in_flight.lock().unwrap().insert(id.clone());
        Ok(Some(std::thread::spawn(move || {
            remote.execute(&host, command);
            remote.in_flight.lock().unwrap().remove(&id);
        })))
    }
}

fn publish_services(app: &App, remote: &Remote) -> Result<(), String> {
    let config = remote.config();
    if config.projects.is_empty() {
        return Ok(());
    }
    for project in app.snapshot(false)?.projects {
        let Some(remote_id) = config.projects.get(&project.id) else { continue };
        let services: Vec<Value> =
            project.services.iter().map(|s| json!({ "name": s.name, "state": s.state })).collect();
        let git = if config.git.contains(&project.id) { git_state(app, project.id) } else { Value::Null };
        let ai_info = if config.ai.contains(&project.id) { app.repo(project.id).map(|r| ai::branch_info(&r)).unwrap_or(Value::Null) } else { Value::Null };
        let ai_modes = full::modes_json(&config, project.id);
        let mut body = json!({ "name": project.name, "services": services, "logs_enabled": config.logs.contains(&project.id), "git": git, "ai_enabled": config.ai.contains(&project.id), "ai_info": ai_info, "ai_modes": ai_modes });
        // Só vai quando a chave está ligada: assim um servidor sem a coluna nova continua funcionando.
        if config.pr.contains(&project.id) {
            body["pr_enabled"] = json!(true);
            body["pr_info"] = remote.pr_info(project.id, app.remote_task_counts(project.id).ok());
        }
        if config.tasks.contains(&project.id) && config.pr.contains(&project.id) {
            body["tasks_enabled"] = json!(true);
        }
        if config.work.contains(&project.id) && config.pr.contains(&project.id) {
            body["work_enabled"] = json!(true);
            body["work_info"] = remote.work_info(app, project.id);
            if config.reply.contains(&project.id) {
                body["reply_enabled"] = json!(true);
            }
        }
        remote.rest("PATCH", &format!("remote_projects?id=eq.{remote_id}"), body)?;
    }
    Ok(())
}

fn git_state(app: &App, id: i64) -> Value {
    match app.repo(id).and_then(|repo| repo.status()) {
        Ok(status) => json!({
            "branch": status.head.branch,
            "behind": status.head.behind,
            "ahead": status.head.ahead,
            "dirty": status.head.files.iter().any(|f| !f.untracked),
        }),
        Err(_) => json!({ "error": ts!("Não foi possível ler o Git deste projeto", "Could not read this project's Git") }),
    }
}

/// Sem um fetch de vez em quando, o celular nunca saberia que há commits novos.
fn start_fetching(app: App) {
    std::thread::spawn(move || {
        let mut last: BTreeMap<i64, Instant> = BTreeMap::new();
        loop {
            let config = app.remote.config();
            last.retain(|id, _| config.git.contains(id));
            if config.enabled {
                for id in &config.git {
                    let due = last.get(id).is_none_or(|t| t.elapsed() > Duration::from_secs(300));
                    if due && !app.remote.busy.lock().unwrap().contains(id) {
                        if let Ok(repo) = app.repo(*id) {
                            let _ = repo.fetch();
                        }
                        last.insert(*id, Instant::now());
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

/// O cartão do projeto no celular mostra quantos PRs estão abertos: renova de tempos em tempos,
/// fora do laço principal (uma API lenta não pode atrasar a batida).
fn start_counting_prs(app: App) {
    std::thread::spawn(move || loop {
        for id in app.remote.pr_counts_due() {
            if let Ok((total, requested)) = app.remote_pr_counts(id) {
                if app.remote.config().pr.contains(&id) {
                    app.remote.set_pr_counts(id, total, requested.len());
                    // Aviso no celular só para os PRs que passaram a pedir a sua revisão.
                    let name = app.project(id).map(|p| p.name).unwrap_or_default();
                    app.remote.push_review_requests(id, &name, &requested);
                }
            }
        }
        std::thread::sleep(Duration::from_secs(30));
    });
}

/// Mesmo com o acesso remoto desligado, cópias esquecidas por mais de um dia são apagadas.
fn start_sweeping(app: App) {
    std::thread::spawn(move || loop {
        app.remote.sweep_old(&app);
        std::thread::sleep(Duration::from_secs(600));
    });
}

/// O idioma mudou: refaz a dica da bandeja na hora.
pub fn redraw_tooltip(app: &App) {
    show_full_state(app, &mut String::new());
}

/// Mostra na bandeja quando o Acesso total está ligado ou a IA trabalha pelo celular.
fn show_full_state(app: &App, shown: &mut String) {
    let config = app.remote.config();
    let live = app.remote.full.live.lock().unwrap().len();
    let label = match (full::full_on(&config, full::now()), live) {
        (false, 0) => "SheepDesk".to_string(),
        (true, 0) => ts!("SheepDesk — Acesso total ligado", "SheepDesk — Full access on").to_string(),
        (_, n) => tr!("SheepDesk — Acesso total: {n} {} da IA em andamento", "SheepDesk — Full access: {n} AI {} in progress", if n == 1 { ts!("trabalho", "job") } else { ts!("trabalhos", "jobs") }),
    };
    if *shown != label {
        if let Some(tray) = app.handle.tray_by_id("main") {
            let _ = tray.set_tooltip(Some(label.as_str()));
        }
        *shown = label;
    }
}

/// Laço em segundo plano. Parado enquanto o acesso remoto estiver desligado.
pub fn start(app: App) {
    start_fetching(app.clone());
    start_sweeping(app.clone());
    start_counting_prs(app.clone());
    std::thread::spawn(move || {
        let mut beat: Option<Instant> = None;
        let mut shown = String::new();
        loop {
            // A sessão deste computador foi recusada: para tudo e espera o dono entrar de novo.
            app.remote.stop_if_lost();
            let remote = app.remote.pinned();
            // O prazo do Acesso total vale com ou sem internet.
            if remote.check_expiry() {
                beat = None;
            }
            show_full_state(&app, &mut shown);
            let config = remote.config();
            if !config.enabled || config.machine_id.is_empty() {
                beat = None;
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
            let result = (|| -> Result<(), String> {
                if beat.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
                    remote.schema_beat()?;
                    let alive = remote.rest("POST", "rpc/heartbeat", json!({ "p_machine": config.machine_id }))?;
                    if alive != true {
                        return Err(ts!("Este computador não está mais cadastrado. Saia e entre de novo.", "This computer is no longer registered. Sign out and sign in again.").into());
                    }
                    remote.reconcile()?;
                    remote.reconcile_ai(&app)?;
                    remote.reconcile_approvals()?;
                    if !config.pr.is_empty() {
                        remote.reconcile_pr()?;
                    }
                    publish_services(&app, &remote)?;
                    remote.push_beat()?;
                    beat = Some(Instant::now());
                }
                // "Parar tudo" do celular: a cada ciclo, mesmo com tarefas rodando.
                remote.check_remote_stop()?;
                remote.poll(&app)?;
                remote.poll_ai(&app)?;
                remote.poll_sessions(&app)?;
                remote.poll_pr(&app)?;
                remote.digest_cycle(&app);
                Ok(())
            })();
            let failed = result.is_err();
            if !remote.stale() {
                *remote.error.lock().unwrap() = result.err();
            }
            std::thread::sleep(Duration::from_secs(if failed { 10 } else { 3 }));
        }
    });
}

#[derive(Serialize)]
pub struct Status {
    /// O projeto Supabase do usuário (a chave é a pública). Vazio = não configurado.
    server_url: String,
    server_key: String,
    pwa_url: String,
    /// Falta entrar de novo para reaproveitar as liberações guardadas.
    relogin: bool,
    relogin_why: Option<mfa::Lost>,
    /// Senha aceita: falta o código do autenticador.
    needs_code: bool,
    mfa: mfa::Mfa,
    schema: server::Schema,
    schema_required: u32,
    signed_in: bool,
    email: String,
    enabled: bool,
    machine_name: String,
    projects: Vec<i64>,
    logs: Vec<i64>,
    git: Vec<i64>,
    ai: Vec<i64>,
    pr: Vec<i64>,
    tasks: Vec<i64>,
    work: Vec<i64>,
    reply: Vec<i64>,
    /// Avisos no celular ligados neste computador, e quantos aparelhos recebem (contado na batida).
    push: bool,
    push_devices: Option<usize>,
    error: Option<String>,
    /// Acesso total ligado e dentro do prazo.
    full: bool,
    /// Até quando (segundos desde 1970; 0 = sem prazo).
    full_until: u64,
    full_hours: u32,
    full_choices: Vec<u32>,
    ai_full: BTreeMap<i64, full::ProjectFull>,
    default_allowed: Vec<String>,
    live: Vec<full::Live>,
    linux: bool,
}

fn status_of(remote: &Remote) -> Status {
    let config = remote.config();
    let (server_url, server_key) = config.server.clone().map(|s| (s.url, s.key)).unwrap_or_default();
    Status {
        server_url,
        server_key,
        pwa_url: config.pwa,
        relogin: config.relogin,
        relogin_why: config.relogin_why,
        needs_code: remote.waiting_code(),
        mfa: remote.mfa_known(),
        schema: remote.schema.lock().unwrap().0,
        schema_required: server::SCHEMA,
        signed_in: !config.machine_id.is_empty() && !config.relogin,
        email: config.email,
        enabled: config.enabled,
        machine_name: config.machine_name,
        projects: config.projects.keys().copied().collect(),
        logs: config.logs.iter().copied().collect(),
        git: config.git.iter().copied().collect(),
        ai: config.ai.iter().copied().collect(),
        pr: config.pr.iter().copied().collect(),
        tasks: config.tasks.iter().copied().collect(),
        work: config.work.iter().copied().collect(),
        reply: config.reply.iter().copied().collect(),
        push: config.push,
        push_devices: *remote.push.devices.lock().unwrap(),
        error: remote.error.lock().unwrap().clone(),
        full: config.full && (config.full_until == 0 || full::now() < config.full_until),
        full_until: config.full_until,
        full_hours: config.full_hours.unwrap_or(8),
        full_choices: full::HOURS.to_vec(),
        ai_full: config.ai_full.clone(),
        default_allowed: full::DEFAULT_ALLOWED.iter().map(|s| s.to_string()).collect(),
        live: remote.full.live.lock().unwrap().values().cloned().collect(),
        linux: cfg!(target_os = "linux"),
    }
}

#[tauri::command]
pub fn remote_status(app: State<'_, App>) -> Status {
    status_of(&app.remote)
}

/// Guarda (ou tira, com tudo vazio) o projeto Supabase do usuário. Outro endereço é outro
/// projeto: sai da conta, para o que estiver rodando e esquece o que era do anterior.
#[tauri::command]
pub async fn remote_set_server(app: State<'_, App>, url: String, key: String, pwa: String) -> Result<Status, String> {
    blocking(app, move |a| {
        let clear = [&url, &key, &pwa].iter().all(|t| t.trim().is_empty());
        let server = if clear { None } else { Some(Server::parse(&url, &key)?) };
        let pwa = if pwa.trim().is_empty() { String::new() } else { server::check_url(&pwa, ts!("Endereço da PWA", "PWA address"))? };
        if server.as_ref().is_some_and(|s| a.org.uses(s)) {
            return Err(crate::org::SAME_PROJECT.into());
        }
        a.remote.set_server(&a, server, pwa)?;
        Ok(status_of(&a.remote))
    })
    .await
}

/// "Testar conexão": endereço, chave, cadastro público e, com a conta conectada, a versão do banco.
#[tauri::command]
pub async fn remote_check_server(app: State<'_, App>) -> Result<server::Check, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        let config = remote.config();
        let mut found = server::check(&config.server.ok_or(server::NOT_CONFIGURED)?)?;
        if !config.machine_id.is_empty() && !config.relogin {
            found.schema = remote.read_schema()?;
            remote.read_mfa()?;
        }
        Ok(found)
    })
    .await
}

/// O SQL para colar no editor do Supabase: completo, ou só o que falta a partir da versão `from`.
#[tauri::command]
pub fn remote_schema_sql(from: Option<u32>) -> String {
    server::schema_sql(from.filter(|v| *v < server::SCHEMA).unwrap_or(0))
}

impl Remote {
    fn set_server<H: ai::AiHost>(&self, host: &H, server: Option<Server>, pwa: String) -> Result<(), String> {
        let config = self.config();
        let same = config.server.as_ref().map(|s| &s.url) == server.as_ref().map(|s| &s.url);
        if !same && !config.machine_id.is_empty() && !config.relogin {
            self.disconnect(host)?;
        }
        // A trava da sessão segura quem estiver lendo o token: ninguém vê um projeto com a sessão do outro.
        let mut session = self.session.lock().unwrap();
        if !same {
            *session = Session::default();
            self.secrets.delete(TOKEN)?;
            self.epoch.fetch_add(1, Ordering::SeqCst);
        }
        self.update(|c| {
            c.server = server;
            c.pwa = pwa;
            let kept = std::mem::take(c);
            *c = Self::sane(kept);
        })?;
        self.mfa_forget();
        *self.schema.lock().unwrap() = Default::default();
        *self.error.lock().unwrap() = None;
        Ok(())
    }

    /// Entra na conta do projeto configurado (com segunda etapa, só depois do código) e cadastra este computador. Com liberações guardadas
    /// (`relogin`), só as mantém se o computador delas existir neste projeto, nesta conta.
    fn sign_in<H: ai::AiHost>(&self, host: &H, email: &str, password: &str, name: &str) -> Result<(), String> {
        let server = self.config().server.ok_or(server::NOT_CONFIGURED)?;
        let value = Self::token_request(&server, "password", json!({ "email": email, "password": password }))?;
        if self.wait_for_code(&server, &value, email, name)? {
            return Ok(());
        }
        self.enter(host, &server, &value, email, name)
    }

    /// Guarda a sessão recém-aberta e cadastra (ou reencontra) este computador.
    fn enter<H: ai::AiHost>(&self, host: &H, server: &Server, value: &Value, email: &str, name: &str) -> Result<(), String> {
        {
            let mut session = self.session.lock().unwrap();
            // O projeto foi trocado enquanto o login respondia.
            if self.config().server.as_ref() != Some(server) {
                return Err(CHANGED.into());
            }
            self.keep(server, &mut session, value)?;
        }
        let remote = self.pinned();
        let done = (|| -> Result<(), String> {
            if remote.read_schema()? == server::Schema::Missing {
                return Err(server::NOT_INSTALLED.into());
            }
            let old = remote.config();
            if old.relogin && ai::valid_id(&old.machine_id) {
                let rows = remote.rest("PATCH", &format!("machines?id=eq.{}", old.machine_id), json!({ "name": name }))?;
                if rows[0]["id"].as_str() == Some(old.machine_id.as_str()) {
                    return remote.update(|c| {
                        c.relogin = false;
                        c.relogin_why = None;
                        c.email = email.into();
                        c.machine_name = name.into();
                    });
                }
            }
            let rows = remote.rest("POST", "machines", json!({ "name": name }))?;
            let id = rows[0]["id"].as_str().ok_or(ts!("O servidor não devolveu o id do computador", "The server did not return the computer id"))?.to_string();
            if old.relogin {
                // As liberações guardadas eram de outro projeto ou de outra conta.
                remote.cleanup_all(host, None);
                let _ = remote.push_delete_key();
                remote.push_forget();
                remote.digest_forget();
            }
            remote.update(|c| {
                *c = Config { server: c.server.take(), pwa: std::mem::take(&mut c.pwa), email: email.into(), machine_id: id, machine_name: name.into(), ..Default::default() };
            })
        })();
        if done.is_err() && !remote.stale() {
            *self.session.lock().unwrap() = Session::default();
            let _ = self.secrets.delete(TOKEN);
        }
        done
    }

    /// Sai da conta: interrompe a IA e os pedidos, tira este computador do servidor e esquece tudo
    /// o que era desta conta (sessão, liberações, chave e fila dos avisos). O projeto continua.
    fn disconnect<H: ai::AiHost>(&self, host: &H) -> Result<(), String> {
        let config = self.config();
        self.update(|c| c.enabled = false)?;
        self.full.stop.fetch_add(1, Ordering::SeqCst);
        self.cancel_pr(None);
        self.cleanup_all(host, None);
        if !config.machine_id.is_empty() && !config.relogin {
            // Sem internet, sai mesmo assim; a linha órfã só aparece como offline.
            if config.push {
                let _ = self.push_drop_devices();
            }
            let _ = self.rest("DELETE", &format!("machines?id=eq.{}", config.machine_id), Value::Null);
        }
        let mut session = self.session.lock().unwrap();
        self.secrets.delete(TOKEN)?;
        // A chave dos avisos sai junto (a pública some do servidor com o computador).
        let _ = self.push_delete_key();
        *session = Session::default();
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.push_forget();
        self.digest_forget();
        self.push.watch.lock().unwrap().clear();
        *self.full.last_stop.lock().unwrap() = None;
        self.update(|c| *c = Config { server: c.server.take(), pwa: std::mem::take(&mut c.pwa), ..Default::default() })?;
        self.mfa_forget();
        *self.schema.lock().unwrap() = Default::default();
        *self.error.lock().unwrap() = None;
        Ok(())
    }
}

#[tauri::command]
pub async fn remote_sign_in(app: State<'_, App>, email: String, password: String, machine_name: String) -> Result<Status, String> {
    blocking(app, move |a| {
        let name = machine_name.trim();
        if name.is_empty() {
            return Err(ts!("Dê um nome para este computador", "Give this computer a name").into());
        }
        a.remote.sign_in(&a, email.trim(), &password, name)?;
        Ok(status_of(&a.remote))
    })
    .await
}

#[tauri::command]
pub async fn remote_sign_out(app: State<'_, App>) -> Result<Status, String> {
    blocking(app, move |a| {
        a.remote.disconnect(&a)?;
        Ok(status_of(&a.remote))
    })
    .await
}

#[tauri::command]
pub fn remote_set_enabled(app: State<'_, App>, enabled: bool) -> Result<Status, String> {
    let config = app.remote.config();
    if enabled && (config.server.is_none() || config.machine_id.is_empty() || config.relogin) {
        return Err(ts!("Entre na sua conta antes de aceitar pedidos", "Sign in to your account before accepting requests").into());
    }
    app.remote.update(|c| c.enabled = enabled)?;
    Ok(status_of(&app.remote))
}

#[tauri::command]
pub async fn remote_set_project(app: State<'_, App>, id: i64, shared: bool) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        let config = remote.config();
        match (shared, config.projects.get(&id)) {
            (true, None) => {
                let body = json!({ "machine_id": config.machine_id, "name": a.project(id)?.name });
                let rows = remote.rest("POST", "remote_projects", body)?;
                let uuid = rows[0]["id"].as_str().ok_or(ts!("O servidor não devolveu o id do projeto", "The server did not return the project id"))?.to_string();
                remote.update(|c| {
                    c.projects.insert(id, uuid);
                })?;
            }
            (false, Some(uuid)) => {
                let uuid = uuid.clone();
                // Primeiro revoga aqui: mesmo se o servidor não responder, nada mais executa.
                remote.update(|c| {
                    c.projects.remove(&id);
                    c.logs.remove(&id);
                    c.git.remove(&id);
                    c.ai.remove(&id);
                    c.ai_full.remove(&id);
                    c.pr.remove(&id);
                    c.tasks.remove(&id);
                    c.work.remove(&id);
                    c.reply.remove(&id);
                })?;
                remote.digest_clear();
                remote.cancel_pr(Some(id));
                remote.cleanup_all(&a, Some(id));
                // Apaga também os pedidos de PR do projeto (em cascata no banco).
                remote.rest("DELETE", &format!("remote_projects?id=eq.{uuid}"), Value::Null)?;
            }
            _ => {}
        }
        Ok(status_of(remote))
    })
    .await
}

#[tauri::command]
pub async fn remote_set_logs(app: State<'_, App>, id: i64, allowed: bool) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        let Some(uuid) = remote.config().projects.get(&id).cloned() else {
            return Err(ts!("Libere o projeto antes de liberar os logs", "Allow the project before allowing the logs").into());
        };
        // Vale aqui na hora; o servidor só precisa saber para mostrar o botão.
        remote.update(|c| {
            if allowed {
                c.logs.insert(id);
            } else {
                c.logs.remove(&id);
            }
        })?;
        remote.rest("PATCH", &format!("remote_projects?id=eq.{uuid}"), json!({ "logs_enabled": allowed }))?;
        Ok(status_of(remote))
    })
    .await
}

#[tauri::command]
pub async fn remote_set_git(app: State<'_, App>, id: i64, allowed: bool) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        let Some(uuid) = remote.config().projects.get(&id).cloned() else {
            return Err(ts!("Libere o projeto antes de liberar o Git", "Allow the project before allowing Git").into());
        };
        remote.update(|c| {
            if allowed {
                c.git.insert(id);
            } else {
                c.git.remove(&id);
            }
        })?;
        if !allowed {
            remote.digest_clear();
        }
        let git = if allowed { git_state(&a, id) } else { Value::Null };
        remote.rest("PATCH", &format!("remote_projects?id=eq.{uuid}"), json!({ "git": git }))?;
        Ok(status_of(remote))
    })
    .await
}

#[tauri::command]
pub async fn remote_set_ai(app: State<'_, App>, id: i64, allowed: bool) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        let Some(uuid) = remote.config().projects.get(&id).cloned() else {
            return Err(ts!("Libere o projeto antes de liberar a IA", "Allow the project before allowing the AI").into());
        };
        if allowed {
            ai::check_support()?;
        }
        remote.update(|c| {
            if allowed {
                c.ai.insert(id);
            } else {
                c.ai.remove(&id);
                c.ai_full.remove(&id);
            }
        })?;
        if !allowed {
            remote.digest_clear();
            remote.cleanup_all(&a, Some(id));
        }
        remote.rest("PATCH", &format!("remote_projects?id=eq.{uuid}"), json!({ "ai_enabled": allowed, "ai_modes": full::modes_json(&remote.config(), id) }))?;
        Ok(status_of(remote))
    })
    .await
}

/// PRs e code review pelo celular, por projeto. Desligar vale na hora aqui, cancela o que estiver
/// rodando e apaga do servidor os pedidos e respostas do projeto (com o diff e o review).
#[tauri::command]
pub async fn remote_set_pr(app: State<'_, App>, id: i64, allowed: bool) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        let Some(uuid) = remote.config().projects.get(&id).cloned() else {
            return Err(ts!("Libere o projeto antes de liberar os PRs", "Allow the project before allowing PRs").into());
        };
        remote.update(|c| {
            if allowed {
                c.pr.insert(id);
            } else {
                c.pr.remove(&id);
                c.tasks.remove(&id);
                c.work.remove(&id);
                c.reply.remove(&id);
            }
        })?;
        if allowed {
            let info = remote.pr_info(id, a.remote_task_counts(id).ok());
            remote.rest("PATCH", &format!("remote_projects?id=eq.{uuid}"), json!({ "pr_enabled": true, "pr_info": info }))?;
        } else {
            remote.digest_clear();
            remote.cancel_pr(Some(id));
            remote.rest("PATCH", &format!("remote_projects?id=eq.{uuid}"), json!({ "pr_enabled": false, "pr_info": null }))?;
            // Sem PRs, também não há tarefas pelo celular (a coluna pode não existir num servidor antigo).
            let _ = remote.rest("PATCH", &format!("remote_projects?id=eq.{uuid}"), json!({ "tasks_enabled": false }));
            let _ = remote.rest("PATCH", &format!("remote_projects?id=eq.{uuid}"), json!({ "work_enabled": false, "work_info": null }));
            let _ = remote.rest("PATCH", &format!("remote_projects?id=eq.{uuid}"), json!({ "reply_enabled": false }));
            remote.rest("DELETE", &format!("pr_requests?project_id=eq.{uuid}"), Value::Null)?;
        }
        let what = on_off(allowed);
        remote.audit(&a.project(id).map(|p| p.name).unwrap_or_default(), ts!("PR pelo celular", "PR from the phone"), ts!("PRs e code review pelo celular", "PRs and code review from your phone"), what, here());
        Ok(status_of(remote))
    })
    .await
}

/// Criar e mover tarefas pelo celular, por projeto (precisa dos PRs liberados). Desligada por padrão.
#[tauri::command]
pub async fn remote_set_tasks(app: State<'_, App>, id: i64, allowed: bool) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        let config = remote.config();
        let Some(uuid) = config.projects.get(&id).cloned() else {
            return Err(ts!("Libere o projeto antes", "Allow the project first").into());
        };
        if allowed && !config.pr.contains(&id) {
            return Err(ts!("Marque \"PRs e code review pelo celular\" neste projeto antes", "Check \"PRs and code review from your phone\" on this project first").into());
        }
        remote.update(|c| {
            if allowed {
                c.tasks.insert(id);
            } else {
                c.tasks.remove(&id);
            }
        })?;
        remote.rest("PATCH", &format!("remote_projects?id=eq.{uuid}"), json!({ "tasks_enabled": allowed }))?;
        let what = on_off(allowed);
        remote.audit(&a.project(id).map(|p| p.name).unwrap_or_default(), ts!("tarefas pelo celular", "tasks from the phone"), ts!("Criar e mover tarefas pelo celular", "Create and move tasks from the phone"), what, here());
        Ok(status_of(remote))
    })
    .await
}

/// Avisos no celular. Ligar gera (na primeira vez) o par de chaves VAPID, guarda a privada no
/// cofre deste computador e publica só a pública. Desligar tira a pública do servidor: o
/// celular para de oferecer o botão, e nada mais é enviado daqui.
#[tauri::command]
pub async fn remote_set_push(app: State<'_, App>, enabled: bool) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        if enabled && remote.config().machine_id.is_empty() {
            return Err(ts!("Entre na sua conta antes de ligar os avisos", "Sign in to your account before turning on notifications").into());
        }
        if enabled {
            remote.update(|c| c.push = true)?;
            if let Err(e) = remote.push_publish() {
                let _ = remote.update(|c| c.push = false);
                return Err(e);
            }
            // O resumo de hoje só sai se ainda não chegou a hora dele.
            crate::digest::arm(&a.db.lock().unwrap(), &crate::digest::Clock::now()?)?;
        } else {
            remote.update(|c| c.push = false)?;
            remote.push_forget();
            let machine = remote.config().machine_id;
            let _ = remote.rest("DELETE", &format!("push_config?machine_id=eq.{machine}"), Value::Null);
        }
        remote.audit("-", ts!("aviso", "notification"), ts!("Avisos no celular", "Notifications on the phone"), on_off(enabled), here());
        Ok(status_of(remote))
    })
    .await
}

/// Quem decidiu, no registro: este computador ou o celular.
fn here() -> &'static str {
    ts!("computador", "computer")
}

fn on_phone() -> &'static str {
    ts!("celular", "phone")
}

fn on_off(on: bool) -> &'static str {
    if on { ts!("ligado", "on") } else { ts!("desligado", "off") }
}

/// "Enviar teste" no app: um aviso de teste para todos os aparelhos ativos.
#[tauri::command]
pub async fn remote_push_test(app: State<'_, App>) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        if !remote.config().push {
            return Err(ts!("Ligue os avisos no celular antes", "Turn on notifications on the phone first").into());
        }
        let notice = push::Notice { kind: push::Kind::Teste, title: ts!("Teste do SheepDesk", "SheepDesk test").into(), project: Some(ts!("Os avisos estão funcionando neste aparelho.", "Notifications are working on this device.").into()), tag: "teste".into(), link: "#/".into(), only: None };
        match remote.notify(notice, None) {
            Some(t) => {
                let _ = t.join();
            }
            None => return Err(ts!("Limite de avisos por hora atingido. Tente mais tarde.", "Hourly notification limit reached. Try again later.").into()),
        }
        let _ = remote.push_beat();
        Ok(status_of(remote))
    })
    .await
}

/// "Remover aparelhos": apaga do servidor todas as assinaturas de avisos desta conta.
#[tauri::command]
pub async fn remote_push_clear(app: State<'_, App>) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        remote.rest("DELETE", "push_subscriptions?id=not.is.null", Value::Null)?;
        *remote.push.devices.lock().unwrap() = Some(0);
        remote.audit("-", ts!("aviso", "notification"), ts!("Remover aparelhos dos avisos", "Remove devices from notifications"), ts!("removidos", "removed"), here());
        Ok(status_of(remote))
    })
    .await
}

/// Liga ou desliga o Acesso total. Só existe aqui, no app: nada do servidor chega a esta função.
#[tauri::command]
pub async fn remote_set_full(app: State<'_, App>, enabled: bool, hours: u32) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        if !full::HOURS.contains(&hours) {
            return Err(ts!("Prazo inválido", "Invalid duration").into());
        }
        if enabled {
            if remote.config().machine_id.is_empty() || remote.config().relogin {
                return Err(ts!("Entre na sua conta antes de ligar o Acesso total", "Sign in to your account before turning on Full access").into());
            }
            if !cfg!(target_os = "linux") {
                return Err(ts!("Por enquanto o Acesso total só funciona no Linux.", "For now Full access only works on Linux.").into());
            }
        }
        let was_on = full::full_on(&remote.config(), full::now());
        let until = if enabled && hours > 0 { full::now() + u64::from(hours) * 3600 } else { 0 };
        remote.update(|c| {
            c.full = enabled;
            c.full_until = until;
            c.full_hours = Some(hours);
        })?;
        let what = if enabled {
            if hours == 0 { ts!("ligado, sem prazo", "on, no time limit").to_string() } else { tr!("ligado por {hours} h", "on for {hours} h") }
        } else {
            on_off(false).to_string()
        };
        remote.audit("-", "-", ts!("Acesso total", "Full access"), &what, here());
        if was_on && !enabled {
            remote.push_full(ts!("Acesso total desligado no computador", "Full access turned off on the computer"));
        }
        // O celular fica sabendo na hora; sem internet, na próxima batida.
        let _ = publish_services(&a, remote);
        Ok(status_of(remote))
    })
    .await
}

/// O que um projeto pode fazer com o Acesso total. Também só pelo app.
#[tauri::command]
pub async fn remote_set_full_project(
    app: State<'_, App>,
    id: i64,
    folder: bool,
    commands: bool,
    session: bool,
    unjailed: bool,
    allowed: Option<Vec<String>>,
    direct: Option<bool>,
) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        let config = remote.config();
        if !config.ai.contains(&id) {
            return Err(ts!("Marque \"Permitir IA\" neste projeto antes", "Check \"Allow AI\" on this project first").into());
        }
        let allowed = match allowed {
            None => None,
            Some(list) => {
                if list.len() > 60 {
                    return Err(ts!("Lista grande demais (máximo de 60 comandos)", "List too long (at most 60 commands)").into());
                }
                let mut clean = Vec::new();
                for p in list.iter().filter(|p| !p.trim().is_empty()) {
                    let p = full::check_pattern(p)?;
                    if !clean.contains(&p) {
                        clean.push(p);
                    }
                }
                Some(clean)
            }
        };
        let direct = direct.unwrap_or(false);
        if direct && !cfg!(target_os = "linux") {
            return Err(ts!("Por enquanto a IA no computador só funciona no Linux.", "For now the AI on the computer only works on Linux.").into());
        }
        let project = full::ProjectFull { folder, commands, session, unjailed: unjailed && session, allowed, direct };
        let before = config.ai_full.get(&id).cloned().unwrap_or_default();
        remote.update(|c| {
            c.ai_full.insert(id, project.clone());
        })?;
        if before != project {
            let what = tr!(
                "IA no computador: {}, pasta: {}, comandos: {}, conversa: {}, sem jaula: {}, lista: {}", "AI on the computer: {}, folder: {}, commands: {}, conversation: {}, no sandbox: {}, list: {}",
                project.direct,
                project.folder,
                project.commands,
                project.session,
                project.unjailed,
                project.allowed.as_ref().map(|l| l.join(", ")).unwrap_or_else(|| ts!("padrão", "default").into())
            );
            remote.audit(&a.project(id).map(|p| p.name).unwrap_or_default(), "-", &tr!("Configuração: {what}", "Configuration: {what}"), ts!("alterada", "changed"), here());
        }
        let _ = publish_services(&a, remote);
        Ok(status_of(remote))
    })
    .await
}

/// "Parar tudo" no app: mata a IA na hora e, se houver internet, encerra os pedidos no servidor.
#[tauri::command]
pub async fn remote_stop_all(app: State<'_, App>) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        remote.stop_all(here());
        if !remote.config().machine_id.is_empty() {
            let _ = remote.stop_on_server();
        }
        Ok(status_of(remote))
    })
    .await
}

impl Remote {
    /// Anota uma operação feita num servidor (Projetos online): tipo, resultado e tamanho, nunca o conteúdo.
    pub fn audit_server(&self, server: &str, environment: &str, what: &str, result: &str) {
        self.audit(server, &tr!("servidor ({environment})", "server ({environment})"), what, result, here());
    }
}

/// Esconde senhas, tokens e chaves óbvios (a mesma rede de segurança do Acesso total).
pub fn redact(text: &str) -> String {
    full::redact(text)
}

#[derive(Serialize)]
pub struct AuditView {
    path: String,
    lines: Vec<String>,
}

/// As últimas linhas do registro de auditoria do Acesso total.
#[tauri::command]
pub fn remote_audit(app: State<'_, App>) -> AuditView {
    AuditView { path: app.remote.audit_file().to_string_lossy().into_owned(), lines: app.remote.audit_tail(500) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    #[derive(Clone, Default)]
    struct Fake {
        calls: Arc<Mutex<Vec<(i64, Action)>>>,
        outcome: Arc<Mutex<Option<String>>>,
    }

    impl Host for Fake {
        fn run(&self, id: i64, action: &Action, observer: &dyn Fn(&[String])) -> Result<Option<String>, String> {
            self.calls.lock().unwrap().push((id, action.clone()));
            observer(&["#6 [2/4] RUN composer install".to_string()]);
            std::thread::sleep(Duration::from_millis(400));
            let logs = matches!(action, Action::Logs(_)).then(|| "GET /health 200".to_string());
            self.outcome.lock().unwrap().clone().map_or(Ok(logs), Err)
        }
        fn cancel(&self, _: i64) {}
    }

    /// Servidor HTTP mínimo: entrega `claim` na fila e anota o que recebe.
    fn server(claim: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0;
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                log.lock().unwrap().push(format!("{} {}", first.trim(), String::from_utf8_lossy(&body)));
                let reply = if first.contains("claim_command") { claim } else { "[]" };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
            }
        });
        (base, seen)
    }

    fn remote(base: String) -> Remote {
        let dir = std::env::temp_dir().join(format!("sheepdesk-remote-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Remote {
            path: dir.join("remote.json"),
            config: Arc::new(Mutex::new(Config {
                server: Some(Server::test(base)),
                enabled: true,
                machine_id: "m1".into(),
                projects: BTreeMap::from([(7, "p1".to_string())]),
                ..Default::default()
            })),
            session: Arc::new(Mutex::new(Session {
                access: "t".into(),
                valid_until: Some(Instant::now() + Duration::from_secs(600)),
            })),
            error: Default::default(),
            secrets: crate::secrets::Secrets::new("dev.sheepdesk.test".into(), dir),
            busy: Default::default(),
            in_flight: Default::default(),
            full: Default::default(),
            pr: Default::default(),
            work: Default::default(),
            push: Default::default(),
            digest: Default::default(),
            schema: Default::default(),
            mfa: Default::default(),
            epoch: Default::default(),
            pin: None,
        }
    }

    fn run(claim: &'static str, host: &Fake) -> String {
        let (base, seen) = server(claim);
        if let Some(worker) = remote(base).poll(host).unwrap() {
            worker.join().unwrap();
        }
        let all = seen.lock().unwrap().join("\n");
        all
    }

    #[test]
    fn pedido_de_subir_executa_e_reporta() {
        let host = Fake::default();
        let seen = run(r#"[{"id":"c1","project_id":"p1","action":"up","service":null}]"#, &host);
        assert_eq!(*host.calls.lock().unwrap(), vec![(7, Action::Up(None))]);
        assert!(seen.contains("composer install"), "{seen}");
        assert!(seen.contains(r#""status":"done""#), "{seen}");
    }

    #[test]
    fn falha_do_docker_volta_no_resultado() {
        let host = Fake::default();
        *host.outcome.lock().unwrap() = Some("Porta 3306 em uso".into());
        let seen = run(r#"[{"id":"c1","project_id":"p1","action":"up","service":null}]"#, &host);
        assert!(seen.contains(r#""status":"failed""#) && seen.contains("3306"), "{seen}");
    }

    #[test]
    fn projeto_sem_compose_so_aceita_o_git() {
        for action in [Action::Up(None), Action::Down, Action::Restart("web".into()), Action::Logs("web".into())] {
            assert_eq!(gate_without_compose(&action, false).unwrap_err(), crate::docker::NO_COMPOSE, "{action:?}");
            assert!(gate_without_compose(&action, true).is_ok(), "com compose segue como antes: {action:?}");
        }
        assert!(gate_without_compose(&Action::Pull, false).is_ok());
        assert!(gate_without_compose(&Action::PullUp, false).is_ok());
        assert!(without_compose_note().contains("não usa Docker"));
    }

    #[test]
    fn recusa_sem_compose_chega_ao_celular_como_texto_simples() {
        let host = Fake::default();
        *host.outcome.lock().unwrap() = Some(crate::docker::NO_COMPOSE.into());
        let seen = run(r#"[{"id":"c1","project_id":"p1","action":"up","service":null}]"#, &host);
        assert!(seen.contains(r#""status":"failed""#) && seen.contains("não usa Docker"), "{seen}");
    }

    #[test]
    fn projeto_nao_liberado_nao_executa() {
        let host = Fake::default();
        let seen = run(r#"[{"id":"c1","project_id":"outro","action":"up","service":null}]"#, &host);
        assert!(host.calls.lock().unwrap().is_empty());
        assert!(seen.contains(r#""status":"failed""#), "{seen}");
    }

    #[test]
    fn acao_fora_da_lista_nao_executa() {
        let host = Fake::default();
        let seen = run(r#"[{"id":"c1","project_id":"p1","action":"shell","service":"rm -rf ~"}]"#, &host);
        assert!(host.calls.lock().unwrap().is_empty());
        assert!(seen.contains(r#""status":"failed""#), "{seen}");
    }

    #[test]
    fn parar_e_reiniciar_chegam_ao_docker() {
        let host = Fake::default();
        run(r#"[{"id":"c1","project_id":"p1","action":"down","service":null}]"#, &host);
        run(r#"[{"id":"c2","project_id":"p1","action":"restart_service","service":"php"}]"#, &host);
        assert_eq!(*host.calls.lock().unwrap(), vec![(7, Action::Down), (7, Action::Restart("php".into()))]);
    }

    #[test]
    fn reiniciar_sem_servico_nao_executa() {
        let host = Fake::default();
        let seen = run(r#"[{"id":"c1","project_id":"p1","action":"restart_service","service":null}]"#, &host);
        assert!(host.calls.lock().unwrap().is_empty());
        assert!(seen.contains(r#""status":"failed""#), "{seen}");
    }

    #[test]
    fn logs_so_com_liberacao_local() {
        let claim = r#"[{"id":"c1","project_id":"p1","action":"logs","service":"php"}]"#;
        let host = Fake::default();
        let seen = run(claim, &host);
        assert!(host.calls.lock().unwrap().is_empty());
        assert!(seen.contains(r#""status":"failed""#), "{seen}");

        let (base, seen) = server(claim);
        let remote = remote(base);
        remote.config.lock().unwrap().logs.insert(7);
        remote.poll(&host).unwrap().unwrap().join().unwrap();
        assert!(seen.lock().unwrap().join("\n").contains("GET /health 200"));
    }

    #[test]
    fn um_pedido_por_projeto_de_cada_vez() {
        let host = Fake::default();
        let (base, seen) = server(r#"[{"id":"c1","project_id":"p1","action":"down","service":null}]"#);
        let remote = remote(base);
        remote.busy.lock().unwrap().insert(7);
        remote.poll(&host).unwrap().unwrap().join().unwrap();
        assert!(host.calls.lock().unwrap().is_empty());
        assert!(seen.lock().unwrap().join("\n").contains("em andamento"));
    }

    #[test]
    fn conexao_travada_nao_congela_o_agente() {
        // Wi-Fi que caiu sem fechar o socket: o servidor aceita e nunca responde.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let remote = remote(format!("http://{}", listener.local_addr().unwrap()));
        std::thread::spawn(move || {
            let mut open = Vec::new();
            for stream in listener.incoming() {
                open.push(stream);
            }
        });
        let (send, done) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(remote.rest("GET", "machines", Value::Null).is_err()));
        assert_eq!(done.recv_timeout(Duration::from_secs(25)), Ok(true), "a chamada ficou presa");
    }

    #[test]
    fn resultado_chega_mesmo_depois_de_uma_queda_longa() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let remote = remote(format!("http://{}", listener.local_addr().unwrap()));
        let delivered: Arc<Mutex<bool>> = Default::default();
        let flag = delivered.clone();
        std::thread::spawn(move || {
            for (n, stream) in listener.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let mut buffer = [0; 4096];
                let _ = stream.read(&mut buffer);
                std::thread::sleep(Duration::from_millis(5));
                let status = if n < 45 { "503 Service Unavailable" } else { "200 OK" };
                if n >= 45 {
                    *flag.lock().unwrap() = true;
                }
                let _ = write!(stream, "HTTP/1.1 {status}\r\ncontent-length: 2\r\nconnection: close\r\n\r\n[]");
            }
        });
        remote.finish("c1", "done", None);
        assert!(*delivered.lock().unwrap(), "desistiu de gravar o resultado antes de a conexão voltar");
    }

    #[test]
    fn pedido_orfao_e_encerrado_e_o_em_andamento_nao() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let remote = remote(format!("http://{}", listener.local_addr().unwrap()));
        remote.in_flight.lock().unwrap().insert("vivo".into());
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                // Lê o pedido inteiro (cabeçalhos e corpo): fechar com dados por ler derruba a
                // conexão, e o teste falhava de vez em quando.
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut request, mut length) = (String::new(), 0);
                reader.read_line(&mut request).unwrap();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                reader.read_exact(&mut vec![0; length]).unwrap();
                let reply = if request.starts_with("GET") { r#"[{"id":"vivo"},{"id":"orfao"}]"# } else { "[]" };
                log.lock().unwrap().push(request.trim_end().to_string());
                let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
            }
        });
        remote.reconcile().unwrap();
        let patches: Vec<String> = seen.lock().unwrap().iter().filter(|l| l.starts_with("PATCH")).cloned().collect();
        assert_eq!(patches.len(), 1, "{patches:?}");
        assert!(patches[0].contains("id=eq.orfao"), "{patches:?}");
    }

    #[test]
    fn git_so_com_liberacao_local() {
        let claim = r#"[{"id":"c1","project_id":"p1","action":"git_pull_up","service":null}]"#;
        let host = Fake::default();
        let seen = run(claim, &host);
        assert!(host.calls.lock().unwrap().is_empty());
        assert!(seen.contains("não está liberado"), "{seen}");

        let (base, _) = server(claim);
        let remote = remote(base);
        remote.config.lock().unwrap().git.insert(7);
        remote.poll(&host).unwrap().unwrap().join().unwrap();
        assert_eq!(*host.calls.lock().unwrap(), vec![(7, Action::PullUp)]);
    }

    #[test]
    fn erro_do_git_nao_vaza_credencial() {
        assert_eq!(
            without_credentials("fatal: unable to access 'https://fulano:segredo123@github.com/a/b.git/': 403"),
            "fatal: unable to access 'https://github.com/a/b.git/': 403"
        );
        assert_eq!(without_credentials("sem url nenhuma"), "sem url nenhuma");
    }

    #[cfg(unix)]
    #[test]
    fn atualiza_so_quando_e_seguro() {
        let root = std::env::temp_dir().join(format!("sheepdesk-remote-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let git = |dir: &str, args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(root.join(dir))
                .args(["-c", "user.name=t", "-c", "user.email=t@t.test", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        let commit = |dir: &str, file: &str, text: &str| {
            std::fs::write(root.join(dir).join(file), text).unwrap();
            git(dir, &["add", "."]);
            git(dir, &["commit", "-qm", text]);
        };
        git(".", &["init", "-q", "--bare", "origem.git"]);
        git(".", &["clone", "-q", "origem.git", "colega"]);
        git("colega", &["checkout", "-qb", "main"]);
        commit("colega", "a.txt", "um");
        git("colega", &["push", "-qu", "origin", "main"]);
        git(".", &["clone", "-q", "-b", "main", "origem.git", "notebook"]);
        let repo = crate::git::Repo::at(crate::runner::Runner::Native, root.join("notebook").display().to_string());
        let read = || std::fs::read_to_string(root.join("notebook/a.txt")).unwrap();

        assert_eq!(update_code(&repo).unwrap(), "main já está atualizada.");

        commit("colega", "a.txt", "dois");
        git("colega", &["push", "-q"]);
        assert_eq!(update_code(&repo).unwrap(), "1 commit novo em main.");
        assert_eq!(read(), "dois");

        commit("colega", "a.txt", "tres");
        git("colega", &["push", "-q"]);
        std::fs::write(root.join("notebook/a.txt"), "trabalho pela metade").unwrap();
        assert!(update_code(&repo).unwrap_err().contains("não commitadas"));
        assert_eq!(read(), "trabalho pela metade");

        git("notebook", &["checkout", "--", "a.txt"]);
        commit("notebook", "b.txt", "local");
        assert!(update_code(&repo).unwrap_err().contains("divergiu"));
        assert_eq!(read(), "dois");

        git("notebook", &["checkout", "-qb", "solta"]);
        assert!(update_code(&repo).unwrap_err().contains("não acompanha"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn fila_vazia_nao_faz_nada() {
        let host = Fake::default();
        run("[]", &host);
        assert!(host.calls.lock().unwrap().is_empty());
    }
}
