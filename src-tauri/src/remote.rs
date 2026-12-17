//! Acesso remoto: o app consulta uma fila de pedidos no Supabase e executa,
//! de uma lista fechada de ações, os que o dono mandou de outro aparelho.

use crate::{blocking, App};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::State;

const URL: &str = "https://vvdfoyalznemkhiqftjs.supabase.co";
/// Chave pública (publishable): quem protege os dados são o login e as regras de RLS.
const KEY: &str = "sb_publishable_vxOPHrxe3Rfl3cW2OjWczg_sfWYEVzm";
const TOKEN: &str = "remote-refresh-token";

/// O que fica em disco. O token de sessão vai para o cofre do sistema, não para cá.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    enabled: bool,
    email: String,
    machine_id: String,
    machine_name: String,
    /// Projetos liberados: id local -> id no Supabase.
    projects: BTreeMap<i64, String>,
}

#[derive(Default)]
struct Session {
    access: String,
    valid_until: Option<Instant>,
}

#[derive(Clone)]
pub struct Remote {
    path: PathBuf,
    base: String,
    config: Arc<Mutex<Config>>,
    /// Também serializa as renovações: o refresh token muda a cada uso.
    session: Arc<Mutex<Session>>,
    error: Arc<Mutex<Option<String>>>,
    secrets: crate::secrets::Secrets,
}

#[derive(Deserialize)]
struct Command {
    id: String,
    project_id: String,
    action: String,
    service: Option<String>,
}

/// O que um pedido pode provocar nesta máquina.
trait Host: Clone + Send + 'static {
    /// Sobe o projeto local, informando as linhas de saída conforme chegam.
    fn up(&self, id: i64, service: Option<String>, observer: &dyn Fn(&[String])) -> Result<(), String>;
    fn cancel(&self, id: i64);
}

impl Host for App {
    fn up(&self, id: i64, service: Option<String>, observer: &dyn Fn(&[String])) -> Result<(), String> {
        if let Some(name) = &service {
            let loaded = self.load(&self.project(id)?, true)?;
            if !loaded.config?.services.contains_key(name) {
                return Err("Esse serviço não existe no projeto".into());
            }
        }
        match self.up_observed(id, service, observer)?.first() {
            Some(c) => Err(format!("Porta {} em uso por {}", c.port, c.used_by)),
            None => Ok(()),
        }
    }

    fn cancel(&self, id: i64) {
        self.composing.cancel(id);
    }
}

impl Remote {
    pub fn new(data_dir: &std::path::Path, secrets: crate::secrets::Secrets) -> Self {
        let path = data_dir.join("remote.json");
        let config = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Remote {
            path,
            base: URL.into(),
            config: Arc::new(Mutex::new(config)),
            session: Default::default(),
            error: Default::default(),
            secrets,
        }
    }

    /// Com o acesso ligado, fechar a janela precisa manter o app vivo.
    pub fn enabled(&self) -> bool {
        self.config.lock().unwrap().enabled
    }

    fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    fn update(&self, change: impl FnOnce(&mut Config)) -> Result<(), String> {
        let mut config = self.config.lock().unwrap();
        change(&mut config);
        let text = serde_json::to_string_pretty(&*config).map_err(|e| e.to_string())?;
        std::fs::write(&self.path, text).map_err(|e| e.to_string())
    }

    fn token_request(&self, grant: &str, body: Value) -> Result<Value, String> {
        let mut res = crate::http::agent()
            .post(format!("{}/auth/v1/token?grant_type={grant}", self.base))
            .header("apikey", KEY)
            .header("content-type", "application/json")
            .send(body.to_string())
            .map_err(|e| format!("Sem conexão com o servidor: {e}"))?;
        let ok = res.status().is_success();
        let text = res.body_mut().read_to_string().map_err(|e| e.to_string())?;
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if !ok {
            let message = ["msg", "error_description", "message"].iter().find_map(|k| value[k].as_str());
            return Err(message.unwrap_or("O servidor recusou o login").to_string());
        }
        Ok(value)
    }

    fn keep(&self, session: &mut Session, value: &Value) -> Result<(), String> {
        let access = value["access_token"].as_str().ok_or("Resposta de login sem token")?;
        let refresh = value["refresh_token"].as_str().ok_or("Resposta de login sem token")?;
        self.secrets.set(TOKEN, refresh)?;
        session.access = access.to_string();
        let lifetime = value["expires_in"].as_u64().unwrap_or(3600).saturating_sub(120);
        session.valid_until = Some(Instant::now() + Duration::from_secs(lifetime));
        Ok(())
    }

    fn access(&self) -> Result<String, String> {
        let mut session = self.session.lock().unwrap();
        if session.valid_until.is_some_and(|t| t > Instant::now()) {
            return Ok(session.access.clone());
        }
        let refresh = self.secrets.get(TOKEN).ok_or("Entre na sua conta para usar o acesso remoto")?;
        let value = self.token_request("refresh_token", json!({ "refresh_token": refresh }))?;
        self.keep(&mut session, &value)?;
        Ok(session.access.clone())
    }

    /// Chamada à API REST do Supabase, já autenticada.
    fn rest(&self, method: &str, path: &str, body: Value) -> Result<Value, String> {
        let token = self.access()?;
        let agent = crate::http::agent();
        let url = format!("{}/rest/v1/{path}", self.base);
        let bearer = format!("Bearer {token}");
        let sent = match method {
            "GET" => agent.get(url).header("apikey", KEY).header("authorization", bearer).call(),
            "DELETE" => agent.delete(url).header("apikey", KEY).header("authorization", bearer).call(),
            _ => {
                let request = if method == "PATCH" { agent.patch(url) } else { agent.post(url) };
                request
                    .header("apikey", KEY)
                    .header("authorization", bearer)
                    .header("content-type", "application/json")
                    .header("prefer", "return=representation")
                    .send(body.to_string())
            }
        };
        let mut res = sent.map_err(|e| format!("Sem conexão com o servidor: {e}"))?;
        let status = res.status();
        let text = res.body_mut().read_to_string().map_err(|e| e.to_string())?;
        if !status.is_success() {
            if status.as_u16() == 401 {
                self.session.lock().unwrap().valid_until = None;
            }
            return Err(crate::http::error_message(&text));
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    fn finish(&self, command: &str, status: &str, result: Option<String>) {
        // O resultado importa: se a internet caiu no meio, insiste por alguns minutos.
        for _ in 0..30 {
            let body = json!({ "status": status, "result": result });
            if self.rest("PATCH", &format!("commands?id=eq.{command}"), body).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_secs(if cfg!(test) { 0 } else { 6 }));
        }
    }

    fn execute<H: Host>(&self, host: &H, command: Command) {
        let config = self.config();
        let Some(local) = config.projects.iter().find(|(_, id)| **id == command.project_id).map(|(k, _)| *k) else {
            return self.finish(&command.id, "failed", Some("Este projeto não está liberado neste computador".into()));
        };
        if command.action != "up" {
            return self.finish(&command.id, "failed", Some("Esta ação ainda não está disponível".into()));
        }
        let latest: Arc<Mutex<Option<String>>> = Default::default();
        let worker = {
            let (host, latest, service) = (host.clone(), latest.clone(), command.service.clone());
            std::thread::spawn(move || {
                host.up(local, service, &|lines| {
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
        match worker.join().unwrap_or_else(|_| Err("Falha inesperada ao subir o projeto".into())) {
            Ok(()) => self.finish(&command.id, "done", None),
            Err(e) if e == crate::compose_run::CANCELLED => self.finish(&command.id, "cancelled", None),
            Err(e) => {
                // O fim da mensagem é onde o Docker diz o que deu errado.
                let skip = e.chars().count().saturating_sub(2000);
                self.finish(&command.id, "failed", Some(e.chars().skip(skip).collect()))
            }
        }
    }

    /// Pega no máximo um pedido da fila e começa a executá-lo.
    fn poll<H: Host>(&self, host: &H) -> Result<Option<std::thread::JoinHandle<()>>, String> {
        let machine = self.config().machine_id;
        let claimed = self.rest("POST", "rpc/claim_command", json!({ "p_machine": machine }))?;
        let Some(row) = claimed.get(0) else { return Ok(None) };
        let command: Command = serde_json::from_value(row.clone()).map_err(|e| e.to_string())?;
        let (remote, host) = (self.clone(), host.clone());
        Ok(Some(std::thread::spawn(move || remote.execute(&host, command))))
    }
}

fn publish_services(app: &App) -> Result<(), String> {
    let config = app.remote.config();
    if config.projects.is_empty() {
        return Ok(());
    }
    for project in app.snapshot(false)?.projects {
        let Some(remote_id) = config.projects.get(&project.id) else { continue };
        let services: Vec<Value> =
            project.services.iter().map(|s| json!({ "name": s.name, "state": s.state })).collect();
        let body = json!({ "name": project.name, "services": services });
        app.remote.rest("PATCH", &format!("remote_projects?id=eq.{remote_id}"), body)?;
    }
    Ok(())
}

/// Laço em segundo plano. Parado enquanto o acesso remoto estiver desligado.
pub fn start(app: App) {
    std::thread::spawn(move || {
        let mut recovered = false;
        let mut beat: Option<Instant> = None;
        loop {
            let remote = app.remote.clone();
            let config = remote.config();
            if !config.enabled || config.machine_id.is_empty() {
                beat = None;
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
            let result = (|| -> Result<(), String> {
                if !recovered {
                    // Pedidos que estavam rodando quando o app fechou não vão terminar.
                    let path = format!("commands?machine_id=eq.{}&status=eq.running", config.machine_id);
                    let body = json!({ "status": "failed", "result": "O SheepDesk foi reiniciado durante a execução" });
                    remote.rest("PATCH", &path, body)?;
                    recovered = true;
                }
                if beat.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
                    let alive = remote.rest("POST", "rpc/heartbeat", json!({ "p_machine": config.machine_id }))?;
                    if alive != true {
                        return Err("Este computador não está mais cadastrado. Saia e entre de novo.".into());
                    }
                    publish_services(&app)?;
                    beat = Some(Instant::now());
                }
                remote.poll(&app)?;
                Ok(())
            })();
            let failed = result.is_err();
            *remote.error.lock().unwrap() = result.err();
            std::thread::sleep(Duration::from_secs(if failed { 10 } else { 3 }));
        }
    });
}

#[derive(Serialize)]
pub struct Status {
    signed_in: bool,
    email: String,
    enabled: bool,
    machine_name: String,
    projects: Vec<i64>,
    error: Option<String>,
}

fn status_of(remote: &Remote) -> Status {
    let config = remote.config();
    Status {
        signed_in: !config.machine_id.is_empty(),
        email: config.email,
        enabled: config.enabled,
        machine_name: config.machine_name,
        projects: config.projects.keys().copied().collect(),
        error: remote.error.lock().unwrap().clone(),
    }
}

#[tauri::command]
pub fn remote_status(app: State<'_, App>) -> Status {
    status_of(&app.remote)
}

#[tauri::command]
pub async fn remote_sign_in(app: State<'_, App>, email: String, password: String, machine_name: String) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        let name = machine_name.trim();
        if name.is_empty() {
            return Err("Dê um nome para este computador".into());
        }
        let value = remote.token_request("password", json!({ "email": email.trim(), "password": password }))?;
        remote.keep(&mut remote.session.lock().unwrap(), &value)?;
        let rows = remote.rest("POST", "machines", json!({ "name": name }))?;
        let id = rows[0]["id"].as_str().ok_or("O servidor não devolveu o id do computador")?.to_string();
        remote.update(|c| {
            *c = Config { enabled: false, email: email.trim().into(), machine_id: id, machine_name: name.into(), projects: BTreeMap::new() };
        })?;
        Ok(status_of(remote))
    })
    .await
}

#[tauri::command]
pub async fn remote_sign_out(app: State<'_, App>) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        let machine = remote.config().machine_id;
        remote.update(|c| c.enabled = false)?;
        if !machine.is_empty() {
            // Sem internet, sai mesmo assim; a linha órfã só aparece como offline.
            let _ = remote.rest("DELETE", &format!("machines?id=eq.{machine}"), Value::Null);
        }
        remote.secrets.delete(TOKEN)?;
        *remote.session.lock().unwrap() = Session::default();
        remote.update(|c| *c = Config::default())?;
        *remote.error.lock().unwrap() = None;
        Ok(status_of(remote))
    })
    .await
}

#[tauri::command]
pub fn remote_set_enabled(app: State<'_, App>, enabled: bool) -> Result<Status, String> {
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
                let uuid = rows[0]["id"].as_str().ok_or("O servidor não devolveu o id do projeto")?.to_string();
                remote.update(|c| {
                    c.projects.insert(id, uuid);
                })?;
            }
            (false, Some(uuid)) => {
                let uuid = uuid.clone();
                // Primeiro revoga aqui: mesmo se o servidor não responder, nada mais executa.
                remote.update(|c| {
                    c.projects.remove(&id);
                })?;
                remote.rest("DELETE", &format!("remote_projects?id=eq.{uuid}"), Value::Null)?;
            }
            _ => {}
        }
        Ok(status_of(remote))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    #[derive(Clone, Default)]
    struct Fake {
        calls: Arc<Mutex<Vec<(i64, Option<String>)>>>,
        outcome: Arc<Mutex<Option<String>>>,
    }

    impl Host for Fake {
        fn up(&self, id: i64, service: Option<String>, observer: &dyn Fn(&[String])) -> Result<(), String> {
            self.calls.lock().unwrap().push((id, service));
            observer(&["#6 [2/4] RUN composer install".to_string()]);
            std::thread::sleep(Duration::from_millis(400));
            self.outcome.lock().unwrap().clone().map_or(Ok(()), Err)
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
            base,
            config: Arc::new(Mutex::new(Config {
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
        assert_eq!(*host.calls.lock().unwrap(), vec![(7, None)]);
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
    fn fila_vazia_nao_faz_nada() {
        let host = Fake::default();
        run("[]", &host);
        assert!(host.calls.lock().unwrap().is_empty());
    }
}
