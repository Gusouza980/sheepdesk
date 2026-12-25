//! Servidores (projetos online), etapa 1: cadastro, conexão segura, logs e status, só leitura.
//!
//! Nada aqui escreve no servidor, nada é comando livre e nada vai para a IA. Toda operação
//! remota é uma das fixas abaixo, montada com argumentos validados (veja `ssh.rs`), e fica
//! anotada no registro de auditoria (tipo, servidor, resultado e tamanho; nunca o conteúdo).

use crate::logdirs::{self, LogFile};
use crate::ssh::{self, Captured, Limits, Ssh, Target};
use crate::{blocking, now, App};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;
use tauri::State;

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS servers (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        host TEXT NOT NULL,
        port INTEGER NOT NULL DEFAULT 22,
        user TEXT NOT NULL,
        key_path TEXT NOT NULL DEFAULT '',
        environment TEXT NOT NULL DEFAULT 'producao',
        config TEXT NOT NULL DEFAULT '{}',
        ai_allowed INTEGER NOT NULL DEFAULT 0,
        fingerprints TEXT NOT NULL DEFAULT '',
        last_connected INTEGER,
        last_error TEXT NOT NULL DEFAULT '',
        created_at INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE IF NOT EXISTS server_projects (
        server_id INTEGER NOT NULL,
        project_id INTEGER NOT NULL,
        PRIMARY KEY (server_id, project_id)
    );";

pub const ENVIRONMENTS: &[&str] = &["producao", "homologacao", "teste"];
const MAX_LINES: u32 = 5000;
const MAX_LINE_CHARS: usize = 4000;
const MAX_CONTAINERS: usize = 20;

/// Uma fonte de log liberada: container, projeto do compose, unidade do systemd, arquivo ou pasta
/// de log (`dir`: a pasta já fica liberada e o app lista os arquivos dela).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LogSource {
    pub kind: String,
    pub value: String,
    /// Só em `dir`: padrão de nome opcional (`laravel-*.log`), aplicado no computador.
    pub pattern: String,
}

/// O que fica na coluna `config` (o que está liberado no servidor).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Allowed {
    sources: Vec<LogSource>,
    log_dirs: Vec<String>,
    project_dir: String,
    docker_sudo: bool,
    /// Pastas de código liberadas para "Arquivos" (além da pasta do projeto e das de log).
    code_dirs: Vec<String>,
    /// Bancos liberados (somente leitura). As senhas ficam no cofre do sistema.
    databases: Vec<crate::serverdb::DbConfig>,
    /// Como o usuário chega ao servidor (`VIAS`). Vazio em cadastros antigos: direto.
    via: String,
}

/// "direto" (pela internet), "tailscale" ou "wireguard". Só informa a tela: o app não mexe na VPN.
pub const VIAS: &[&str] = &["direto", "tailscale", "wireguard"];

#[derive(Default, Clone, Debug, Serialize, PartialEq)]
pub struct Server {
    pub id: i64,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub key_path: String,
    pub environment: String,
    pub sources: Vec<LogSource>,
    pub log_dirs: Vec<String>,
    pub project_dir: String,
    pub docker_sudo: bool,
    pub code_dirs: Vec<String>,
    pub databases: Vec<crate::serverdb::DbConfig>,
    /// Bancos com senha guardada no cofre (só os ids; a senha nunca sai do cofre para o front).
    pub db_passwords: Vec<String>,
    /// "Permitir que a IA veja dados deste servidor": sem ela, nada deste servidor vai à IA.
    pub ai_allowed: bool,
    /// "tipo SHA256:..." das chaves confirmadas.
    pub fingerprints: Vec<String>,
    pub last_connected: Option<i64>,
    pub last_error: String,
    pub project_ids: Vec<i64>,
    /// Há uma conexão aberta agora.
    pub connected: bool,
    pub via: String,
    /// Estado da conexão única (para o botão Conectar, a pausa e a queda).
    pub link: ssh::LinkView,
}

impl Server {
    pub fn target(&self) -> Target {
        Target { id: self.id, host: self.host.clone(), port: self.port, user: self.user.clone(), key_path: self.key_path.clone() }
    }

    /// Pastas liberadas para "Arquivos": a do projeto, as de log e as de código (sem repetir).
    pub fn roots(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for d in std::iter::once(&self.project_dir).chain(&self.code_dirs).chain(&self.log_dirs) {
            if !d.is_empty() && !all.contains(d) {
                all.push(d.clone());
            }
        }
        all
    }

    pub fn env_label(&self) -> &'static str {
        match self.environment.as_str() {
            "producao" => ts!("produção", "production"),
            "homologacao" => ts!("homologação", "staging"),
            _ => ts!("teste", "test"),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ServerInput {
    pub id: Option<i64>,
    pub name: String,
    pub host: String,
    pub port: i64,
    pub user: String,
    pub key_path: String,
    pub environment: String,
    pub sources: Vec<LogSource>,
    pub log_dirs: Vec<String>,
    pub project_dir: String,
    pub docker_sudo: bool,
    pub code_dirs: Vec<String>,
    pub databases: Vec<crate::serverdb::DbConfig>,
    pub ai_allowed: bool,
    pub project_ids: Vec<i64>,
    pub via: String,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

// ---------------------------------------------------------------------------------------
// Validação do cadastro.

/// Confere tudo e devolve a versão limpa. Fontes de arquivo precisam estar nas pastas liberadas.
pub fn validate(input: &ServerInput) -> Result<ServerInput, String> {
    let mut out = input.clone();
    out.name = input.name.trim().to_string();
    if out.name.is_empty() || out.name.chars().count() > 80 || out.name.chars().any(char::is_control) {
        return Err(ts!("Dê um nome ao servidor (até 80 caracteres).", "Give the server a name (up to 80 characters).").into());
    }
    out.host = input.host.trim().to_string();
    out.user = input.user.trim().to_string();
    out.key_path = input.key_path.trim().to_string();
    let port = if input.port == 0 { 22 } else { input.port };
    ssh::valid_port(port)?;
    out.port = port;
    ssh::valid_host(&out.host)?;
    ssh::valid_user(&out.user)?;
    ssh::valid_key_path(&out.key_path)?;
    if !ENVIRONMENTS.contains(&input.environment.as_str()) {
        return Err(ts!("Escolha o ambiente: produção, homologação ou teste.", "Choose the environment: production, staging or test.").into());
    }
    out.via = if input.via.is_empty() { "direto".into() } else { input.via.clone() };
    if !VIAS.contains(&out.via.as_str()) {
        return Err(ts!("Escolha como chegar ao servidor: direto pela internet, Tailscale ou WireGuard.", "Choose how to reach the server: directly over the internet, Tailscale or WireGuard.").into());
    }
    out.project_dir = match input.project_dir.trim() {
        "" => String::new(),
        dir => ssh::valid_allowed_dir(dir)?,
    };
    out.code_dirs = Vec::new();
    for dir in input.code_dirs.iter().map(|d| d.trim()).filter(|d| !d.is_empty()) {
        // As mesmas regras das pastas de log: nada de /, /etc, /home inteira, pastas de segredo...
        let dir = ssh::valid_allowed_dir(dir)?;
        if !out.code_dirs.contains(&dir) {
            out.code_dirs.push(dir);
        }
    }
    if out.code_dirs.len() > 10 {
        return Err(ts!("No máximo 10 pastas de código.", "At most 10 code folders.").into());
    }
    out.databases = crate::serverdb::validate_all(&input.databases)?;
    if input.sources.len() > 30 {
        return Err(ts!("No máximo 30 fontes de log.", "At most 30 log sources.").into());
    }
    // Uma pasta de log cadastrada como fonte já fica liberada (sem repetir a pasta em dois lugares).
    let dir_sources = input.sources.iter().filter(|s| s.kind == "dir").map(|s| s.value.trim());
    out.log_dirs = Vec::new();
    for dir in input.log_dirs.iter().map(|d| d.trim()).chain(dir_sources).filter(|d| !d.is_empty()) {
        let dir = ssh::valid_allowed_dir(dir)?;
        if !out.log_dirs.contains(&dir) {
            out.log_dirs.push(dir);
        }
    }
    if out.log_dirs.len() > 20 {
        return Err(ts!("No máximo 20 pastas de log.", "At most 20 log folders.").into());
    }
    out.sources = Vec::new();
    for s in &input.sources {
        let value = s.value.trim().to_string();
        let mut pattern = String::new();
        let value = match s.kind.as_str() {
            "container" => ssh::valid_container(&value).map(|_| value)?,
            "compose" => ssh::valid_compose_project(&value).map(|_| value)?,
            "unit" => ssh::valid_unit(&value).map(|_| value)?,
            "file" => {
                let path = ssh::clean_remote_path(&value)?;
                if ssh::secret_path(&path) {
                    return Err(tr!("\"{path}\" parece um arquivo de segredo e não pode ser lido.", "\"{path}\" looks like a secret file and cannot be read."));
                }
                if allowed_dir_for(&path, &out.log_dirs, &out.project_dir).is_none() {
                    return Err(tr!("O arquivo \"{path}\" precisa estar dentro de uma pasta liberada.", "The file \"{path}\" must be inside an allowed folder."));
                }
                path
            }
            "dir" => {
                if value.is_empty() {
                    return Err(ts!("Informe o caminho da pasta de log (ex.: /srv/loja/storage/logs).", "Enter the path of the log folder (e.g. /srv/shop/storage/logs).").into());
                }
                pattern = logdirs::valid_pattern(&s.pattern)?;
                ssh::valid_allowed_dir(&value)?
            }
            _ => return Err(ts!("Tipo de fonte de log inválido.", "Invalid log source type.").into()),
        };
        let source = LogSource { kind: s.kind.clone(), value, pattern };
        if !out.sources.contains(&source) {
            out.sources.push(source);
        }
    }
    Ok(out)
}

pub(crate) fn allowed_dir_for(path: &str, log_dirs: &[String], project_dir: &str) -> Option<String> {
    log_dirs
        .iter()
        .map(String::as_str)
        .chain((!project_dir.is_empty()).then_some(project_dir))
        .find(|d| ssh::inside(path, d) && path != *d)
        .map(str::to_string)
}

// ---------------------------------------------------------------------------------------
// Banco local.

fn row(r: &rusqlite::Row) -> rusqlite::Result<Server> {
    let allowed: Allowed = serde_json::from_str(&r.get::<_, String>(7)?).unwrap_or_default();
    let fingerprints: String = r.get(9)?;
    Ok(Server {
        id: r.get(0)?,
        name: r.get(1)?,
        host: r.get(2)?,
        port: u16::try_from(r.get::<_, i64>(3)?).unwrap_or(22),
        user: r.get(4)?,
        key_path: r.get(5)?,
        environment: r.get(6)?,
        sources: allowed.sources,
        log_dirs: allowed.log_dirs,
        project_dir: allowed.project_dir,
        docker_sudo: allowed.docker_sudo,
        code_dirs: allowed.code_dirs,
        databases: allowed.databases,
        via: if VIAS.contains(&allowed.via.as_str()) { allowed.via } else { "direto".into() },
        link: Default::default(),
        db_passwords: Vec::new(),
        ai_allowed: r.get::<_, i64>(8)? != 0,
        fingerprints: fingerprints.lines().filter(|l| !l.is_empty()).map(str::to_string).collect(),
        last_connected: r.get(10)?,
        last_error: r.get(11)?,
        project_ids: Vec::new(),
        connected: false,
    })
}

const SELECT: &str = "SELECT id, name, host, port, user, key_path, environment, config, ai_allowed, fingerprints, last_connected, last_error FROM servers";

fn with_projects(db: &Connection, mut s: Server) -> Result<Server, String> {
    let mut stmt = db.prepare("SELECT project_id FROM server_projects WHERE server_id = ?1 ORDER BY project_id").map_err(err)?;
    s.project_ids = stmt.query_map([s.id], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    Ok(s)
}

pub fn list(db: &Connection) -> Result<Vec<Server>, String> {
    let mut stmt = db.prepare(&format!("{SELECT} ORDER BY name COLLATE NOCASE")).map_err(err)?;
    let rows: Vec<Server> = stmt.query_map([], row).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    rows.into_iter().map(|s| with_projects(db, s)).collect()
}

pub fn get(db: &Connection, id: i64) -> Result<Server, String> {
    let s = db.query_row(&format!("{SELECT} WHERE id = ?1"), [id], row).map_err(|_| ts!("Servidor não encontrado.", "Server not found.").to_string())?;
    with_projects(db, s)
}

/// Cria ou atualiza. Devolve o servidor salvo e se o destino (host/porta) mudou.
pub fn save(db: &Connection, input: &ServerInput) -> Result<(Server, bool), String> {
    let clean = validate(input)?;
    let allowed = Allowed {
        sources: clean.sources.clone(),
        log_dirs: clean.log_dirs.clone(),
        project_dir: clean.project_dir.clone(),
        docker_sudo: clean.docker_sudo,
        code_dirs: clean.code_dirs.clone(),
        databases: clean.databases.clone(),
        via: clean.via.clone(),
    };
    let config = serde_json::to_string(&allowed).map_err(|e| e.to_string())?;
    let (id, moved) = match clean.id {
        Some(id) => {
            let old = get(db, id)?;
            let moved = old.host != clean.host || i64::from(old.port) != clean.port;
            db.execute(
                "UPDATE servers SET name = ?1, host = ?2, port = ?3, user = ?4, key_path = ?5, environment = ?6, config = ?7, ai_allowed = ?8 WHERE id = ?9",
                params![clean.name, clean.host, clean.port, clean.user, clean.key_path, clean.environment, config, clean.ai_allowed, id],
            )
            .map_err(err)?;
            if moved {
                // Outro destino: a impressão digital confirmada não vale mais.
                db.execute("UPDATE servers SET fingerprints = '', last_connected = NULL, last_error = '' WHERE id = ?1", [id]).map_err(err)?;
            }
            (id, moved)
        }
        None => {
            db.execute(
                "INSERT INTO servers (name, host, port, user, key_path, environment, config, ai_allowed, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![clean.name, clean.host, clean.port, clean.user, clean.key_path, clean.environment, config, clean.ai_allowed, now()],
            )
            .map_err(err)?;
            (db.last_insert_rowid(), false)
        }
    };
    db.execute("DELETE FROM server_projects WHERE server_id = ?1", [id]).map_err(err)?;
    for pid in &clean.project_ids {
        // Só projetos que existem.
        db.execute("INSERT OR IGNORE INTO server_projects (server_id, project_id) SELECT ?1, id FROM projects WHERE id = ?2", params![id, pid])
            .map_err(err)?;
    }
    Ok((get(db, id)?, moved))
}

pub fn delete(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM server_projects WHERE server_id = ?1", [id]).map_err(err)?;
    crate::errors::forget(db, crate::errors::Owner::Server(id))?;
    db.execute("DELETE FROM servers WHERE id = ?1", [id]).map(|_| ()).map_err(err)
}

pub fn forget_project(db: &Connection, project_id: i64) -> Result<(), String> {
    db.execute("DELETE FROM server_projects WHERE project_id = ?1", [project_id]).map(|_| ()).map_err(err)
}

fn set_fingerprints(db: &Connection, id: i64, keys: &[ssh::HostKey]) -> Result<(), String> {
    let text: Vec<String> = keys.iter().map(|k| format!("{} {}", k.kind, k.fingerprint)).collect();
    db.execute("UPDATE servers SET fingerprints = ?1 WHERE id = ?2", params![text.join("\n"), id]).map(|_| ()).map_err(err)
}

pub(crate) fn set_result(db: &Connection, id: i64, result: &Result<(), String>) {
    // Recusado aqui mesmo (desconectado, pausado): não é um erro do servidor.
    if result.as_ref().is_err_and(|e| ssh::local_refusal(e)) {
        return;
    }
    let _ = match result {
        Ok(()) => db.execute("UPDATE servers SET last_connected = ?1, last_error = '' WHERE id = ?2", params![now(), id]),
        Err(e) => db.execute("UPDATE servers SET last_error = ?1 WHERE id = ?2", params![ssh::cut(e, 600), id]),
    };
}

// ---------------------------------------------------------------------------------------
// Leitura da saída (sempre dado não confiável).

/// Junta, limpa e esconde segredos; corta linhas longas demais.
fn clean_lines(lines: Vec<String>) -> Vec<String> {
    let joined = lines.iter().map(|l| ssh::cut(&ssh::sanitize(l), MAX_LINE_CHARS)).collect::<Vec<_>>().join("\n");
    crate::remote::redact(&joined).lines().map(str::to_string).collect()
}

/// `2024-01-15T10:00:00+0000` (journalctl) vira `2024-01-15T10:00:00+00:00`.
pub(crate) fn iso_offset(token: &str) -> String {
    let b = token.as_bytes();
    let n = b.len();
    let looks = n >= 24 && token.get(..4).is_some_and(|y| y.bytes().all(|c| c.is_ascii_digit())) && b.get(10) == Some(&b'T');
    if looks && (b[n - 5] == b'+' || b[n - 5] == b'-') && b[n - 4..].iter().all(u8::is_ascii_digit) {
        return format!("{}:{}", &token[..n - 2], &token[n - 2..]);
    }
    token.to_string()
}

fn timestamp_key(line: &str) -> &str {
    let first = line.split(' ').next().unwrap_or("");
    if first.len() >= 20 && first.as_bytes().get(10) == Some(&b'T') { first } else { "" }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ContainerRow {
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
}

fn field(v: &Value, key: &str, max: usize) -> String {
    ssh::cut(&ssh::sanitize(v.get(key).and_then(Value::as_str).unwrap_or("")), max)
}

/// `docker ps --format '{{json .}}'`: uma linha JSON por container.
pub fn parse_docker_ps(text: &str) -> Vec<ContainerRow> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .map(|v| ContainerRow { name: field(&v, "Names", 128), image: field(&v, "Image", 200), state: field(&v, "State", 40), status: field(&v, "Status", 120) })
        .take(300)
        .collect()
}

/// Containers de um projeto do compose: (nome, serviço). Nomes fora do padrão são ignorados.
pub fn parse_compose_containers(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .filter_map(|v| {
            let name = v.get("Names")?.as_str()?.to_string();
            ssh::valid_container(&name).ok()?;
            let labels = v.get("Labels").and_then(Value::as_str).unwrap_or("");
            let service = labels
                .split(',')
                .find_map(|kv| kv.strip_prefix("com.docker.compose.service="))
                .map(|s| ssh::cut(&ssh::sanitize(s), 60))
                .unwrap_or_else(|| name.clone());
            Some((name, service))
        })
        .take(MAX_CONTAINERS)
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DiskRow {
    pub mount: String,
    pub size_kb: u64,
    pub used_kb: u64,
    pub avail_kb: u64,
    pub percent: u8,
}

/// `df -P -k`, sem os sistemas de arquivos de mentira (tmpfs, overlay...).
pub fn parse_df(text: &str) -> Vec<DiskRow> {
    const PSEUDO: &[&str] = &["tmpfs", "devtmpfs", "overlay", "shm", "udev", "none", "efivarfs", "squashfs"];
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let fs = f.next()?;
            let (size, used, avail, pct) = (f.next()?.parse().ok()?, f.next()?.parse().ok()?, f.next()?.parse().ok()?, f.next()?);
            let mount = ssh::sanitize(&f.collect::<Vec<_>>().join(" "));
            let pseudo = PSEUDO.contains(&fs) || ["/dev", "/run", "/sys", "/proc", "/snap/"].iter().any(|p| mount.starts_with(p));
            if pseudo || !mount.starts_with('/') {
                return None;
            }
            Some(DiskRow { mount: ssh::cut(&mount, 200), size_kb: size, used_kb: used, avail_kb: avail, percent: pct.trim_end_matches('%').parse().unwrap_or(0) })
        })
        .take(30)
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Memory {
    pub total_kb: u64,
    pub available_kb: u64,
    pub swap_total_kb: u64,
    pub swap_free_kb: u64,
}

pub fn parse_meminfo(text: &str) -> Option<Memory> {
    let get = |key: &str| {
        text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':')?.split_whitespace().next()?.parse::<u64>().ok())
    };
    Some(Memory { total_kb: get("MemTotal")?, available_kb: get("MemAvailable")?, swap_total_kb: get("SwapTotal").unwrap_or(0), swap_free_kb: get("SwapFree").unwrap_or(0) })
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UnitRow {
    pub name: String,
    pub state: String,
}

pub fn parse_is_active(units: &[String], text: &str) -> Result<Vec<UnitRow>, String> {
    let states: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if states.len() != units.len() {
        return Err(ts!("Resposta inesperada do systemctl.", "Unexpected response from systemctl.").into());
    }
    Ok(units.iter().zip(states).map(|(u, s)| UnitRow { name: u.clone(), state: ssh::cut(&ssh::sanitize(s), 30) }).collect())
}

/// Hash de commit (SHA-1 ou SHA-256), e nada mais.
pub fn valid_sha(text: &str) -> bool {
    (text.len() == 40 || text.len() == 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Identity {
    pub user: String,
    pub uid: Option<u32>,
    pub groups: Vec<String>,
    pub warnings: Vec<String>,
}

/// Saída do `id`: quem é o usuário e se ele tem poder demais.
pub fn parse_id(text: &str) -> Identity {
    let text = ssh::sanitize(text);
    let mut id = Identity::default();
    for part in text.split_whitespace() {
        if let Some(rest) = part.strip_prefix("uid=") {
            id.uid = rest.split('(').next().and_then(|n| n.parse().ok());
            id.user = rest.split_once('(').map(|(_, n)| n.trim_end_matches(')').to_string()).unwrap_or_default();
        } else if let Some(rest) = part.strip_prefix("groups=") {
            id.groups = rest.split(',').filter_map(|g| Some(g.split_once('(')?.1.trim_end_matches(')').to_string())).take(100).collect();
        }
    }
    if id.uid == Some(0) {
        id.warnings.push(ts!("Você está conectando como root. Use um usuário dedicado só leitura (veja o roteiro).", "You are connecting as root. Use a dedicated read-only user (see the guide).").into());
    }
    if id.groups.iter().any(|g| g == "docker") {
        id.warnings.push(ts!("O usuário está no grupo docker, que equivale a root no servidor. Tire-o do grupo e use a regra do sudoers do roteiro.", "The user is in the docker group, which is equivalent to root on the server. Remove it from the group and use the sudoers rule from the guide.").into());
    }
    if let Some(g) = id.groups.iter().find(|g| ["sudo", "wheel", "admin"].contains(&g.as_str())) {
        id.warnings.push(tr!("O usuário tem sudo geral (grupo {g}). Use um usuário sem sudo geral.", "The user has general sudo (group {g}). Use a user without general sudo."));
    }
    id
}

// ---------------------------------------------------------------------------------------
// Operações fixas.

pub(crate) const LOGS: Limits = Limits { timeout: Duration::from_secs(30), max_bytes: 4 * 1024 * 1024 };
pub(crate) const SMALL: Limits = Limits { timeout: Duration::from_secs(20), max_bytes: 512 * 1024 };

pub(crate) fn docker<'a>(s: &Server, args: &[&'a str]) -> Vec<&'a str> {
    let mut all: Vec<&str> = if s.docker_sudo { vec!["sudo", "-n", "docker"] } else { vec!["docker"] };
    all.extend_from_slice(args);
    all
}

/// Falha do comando remoto (o ssh conectou, o comando reclamou).
pub(crate) fn remote_failed(out: &Captured, port: u16) -> Option<String> {
    (out.code != Some(0) && out.code.is_some()).then(|| ssh::friendly(if out.stderr.trim().is_empty() { &out.stdout } else { &out.stderr }, port))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LogsView {
    pub source: String,
    pub lines: Vec<String>,
    /// Linhas antes do filtro.
    pub total: usize,
    pub bytes: usize,
    pub truncated: bool,
    pub note: Option<String>,
    /// Pasta de log: os arquivos encontrados agora (mais recente primeiro).
    pub files: Option<Vec<LogFile>>,
    /// Pasta de log: o arquivo lido (relativo à pasta). `None` se a pasta não tem arquivo legível.
    pub file: Option<String>,
}

pub struct LogQuery {
    pub source: usize,
    pub lines: u32,
    pub since_minutes: Option<u32>,
    pub filter: String,
    /// Pasta de log: o arquivo escolhido (da listagem). `None`: o mais recente.
    pub file: Option<String>,
}

/// `tail` de um arquivo dentro de uma pasta liberada. O caminho é resolvido no servidor
/// (`realpath`) e conferido de novo: o destino real tem de continuar dentro da pasta (também
/// resolvida e ainda liberável) e não pode ser segredo.
fn tail_file(ssh: &Ssh, s: &Server, path: &str, dir: &str, n: &str) -> Result<(Vec<String>, usize, bool), String> {
    let path = ssh::clean_remote_path(path)?;
    if ssh::secret_path(&path) {
        return Err(ts!("Esse arquivo parece guardar segredos e não é lido.", "This file seems to hold secrets and is not read.").into());
    }
    if !ssh::inside(&path, dir) || path == dir {
        return Err(ts!("O arquivo não está dentro da pasta liberada.", "The file is not inside the allowed folder.").into());
    }
    let real = ssh.exec(&s.target(), &ssh::realpath_args(&[&path, dir])?, SMALL)?;
    if let Some(e) = remote_failed(&real, s.port) {
        return Err(e);
    }
    let resolved: Vec<&str> = real.stdout.lines().map(str::trim).collect();
    let (Some(file), Some(base)) = (resolved.first(), resolved.get(1)) else {
        return Err(ts!("Resposta inesperada ao conferir o caminho do arquivo.", "Unexpected response while checking the file path.").into());
    };
    let file = ssh::clean_remote_path(file)?;
    let base = ssh::clean_remote_path(base)?;
    if !ssh::inside(&file, &base) || file == base || ssh::secret_path(&file) || ssh::valid_allowed_dir(&base).is_err() {
        return Err(ts!("O arquivo aponta (por link) para fora da pasta liberada ou para um arquivo de segredo. Leitura recusada.", "The file points (through a link) to outside the allowed folder or to a secret file. Read refused.").into());
    }
    let out = ssh.exec(&s.target(), &["tail", "-n", n, "--", &file], LOGS)?;
    if let Some(e) = remote_failed(&out, s.port) {
        return Err(e);
    }
    let label = path.rsplit('/').next().unwrap_or(ts!("arquivo", "file")).to_string();
    let lines = out.stdout.lines().map(|l| format!("{label} | {l}")).collect();
    Ok((lines, out.bytes(), out.truncated))
}

fn docker_logs(ssh: &Ssh, s: &Server, container: &str, label: &str, n: &str, since: &Option<String>) -> Result<(Vec<String>, usize, bool), String> {
    ssh::valid_container(container)?;
    let mut args = vec!["logs", "--timestamps", "--tail", n];
    if let Some(since) = since {
        args.extend(["--since", since.as_str()]);
    }
    args.extend(["--", container]);
    let out = ssh.exec(&s.target(), &docker(s, &args), LOGS)?;
    if let Some(e) = remote_failed(&out, s.port) {
        return Err(e);
    }
    let lines = out.stdout.lines().chain(out.stderr.lines()).map(|l| format!("{label} | {l}")).collect();
    Ok((lines, out.bytes(), out.truncated))
}

pub fn fetch_logs(ssh: &Ssh, s: &Server, q: &LogQuery) -> Result<LogsView, String> {
    let source = s.sources.get(q.source).ok_or(ts!("Fonte de log não encontrada no cadastro do servidor.", "Log source not found in the server settings."))?.clone();
    let n_lines = q.lines.clamp(1, MAX_LINES);
    let n = n_lines.to_string();
    let since_epoch = q.since_minutes.map(|m| now() - i64::from(m.clamp(1, 7 * 24 * 60)) * 60);
    let since = since_epoch.map(|e| e.to_string());
    let mut view = LogsView { source: format!("{}: {}", source.kind, source.value), ..Default::default() };
    let mut raw: Vec<String> = Vec::new();
    let mut sort = false;
    match source.kind.as_str() {
        "container" => {
            let (lines, bytes, cut) = docker_logs(ssh, s, &source.value, &source.value, &n, &since)?;
            (raw, view.bytes, view.truncated, sort) = (lines, bytes, cut, true);
        }
        "compose" => {
            ssh::valid_compose_project(&source.value)?;
            let filter = format!("label=com.docker.compose.project={}", source.value);
            let out = ssh.exec(&s.target(), &docker(s, &["ps", "-a", "--filter", &filter, "--format", "{{json .}}"]), SMALL)?;
            if let Some(e) = remote_failed(&out, s.port) {
                return Err(e);
            }
            let containers = parse_compose_containers(&out.stdout);
            if containers.is_empty() {
                view.note = Some(tr!("Nenhum container do projeto \"{}\" no servidor.", "No container of the project \"{}\" on the server.", source.value));
            }
            for (name, service) in containers {
                let (lines, bytes, cut) = docker_logs(ssh, s, &name, &service, &n, &since)?;
                raw.extend(lines);
                view.bytes += bytes;
                view.truncated |= cut;
            }
            sort = true;
        }
        "unit" => {
            ssh::valid_unit(&source.value)?;
            let unit = format!("--unit={}", source.value);
            let lines = format!("--lines={n}");
            let mut args = vec!["journalctl", unit.as_str(), lines.as_str(), "--no-pager", "--quiet", "--output=short-iso"];
            let since_arg = since_epoch.map(|e| format!("--since=@{e}"));
            if let Some(a) = &since_arg {
                args.push(a);
            }
            let out = ssh.exec(&s.target(), &args, LOGS)?;
            if let Some(e) = remote_failed(&out, s.port) {
                return Err(e);
            }
            raw = out
                .stdout
                .lines()
                .map(|l| match l.split_once(' ') {
                    Some((ts, rest)) => format!("{} | {} {rest}", source.value, iso_offset(ts)),
                    None => format!("{} | {l}", source.value),
                })
                .collect();
            (view.bytes, view.truncated) = (out.bytes(), out.truncated);
        }
        "file" => {
            let path = ssh::clean_remote_path(&source.value)?;
            let dir = allowed_dir_for(&path, &s.log_dirs, &s.project_dir).ok_or(ts!("O arquivo não está mais dentro de uma pasta liberada.", "The file is no longer inside an allowed folder."))?;
            if ssh::secret_path(&path) {
                return Err(ts!("Esse arquivo parece guardar segredos e não é lido.", "This file seems to hold secrets and is not read.").into());
            }
            let (lines, bytes, cut) = tail_file(ssh, s, &path, &dir, &n)?;
            (raw, view.bytes, view.truncated) = (lines, bytes, cut);
            if q.since_minutes.is_some() {
                view.note = Some(ts!("Arquivos não têm filtro por horário: mostrando as últimas linhas.", "Files have no time filter: showing the last lines.").into());
            }
        }
        "dir" => {
            // Lista de novo a cada leitura: o log diário vira à meia-noite e o "mais recente" acompanha.
            let (listing, base) = logdirs::list_dir(ssh, &s.target(), &source.value, &source.pattern)?;
            let chosen = logdirs::choose(&listing, q.file.as_deref())?.cloned();
            let mut notes: Vec<String> = listing.note.iter().cloned().collect();
            if let Some(file) = &chosen {
                let path = format!("{base}/{}", file.name);
                let (lines, bytes, cut) = tail_file(ssh, s, &path, &base, &n)?;
                (raw, view.bytes, view.truncated) = (lines, bytes, cut);
                if q.since_minutes.is_some() {
                    notes.push(ts!("Arquivos não têm filtro por horário: mostrando as últimas linhas.", "Files have no time filter: showing the last lines.").into());
                }
            } else if !listing.files.is_empty() {
                notes.push(ts!("Só há arquivos compactados (.gz) nesta pasta: eles não são lidos.", "There are only compressed files (.gz) in this folder: they are not read.").into());
            }
            view.file = chosen.map(|f| f.name);
            view.files = Some(listing.files);
            view.note = (!notes.is_empty()).then(|| notes.join(" "));
        }
        _ => return Err(ts!("Tipo de fonte de log inválido.", "Invalid log source type.").into()),
    }
    if sort {
        // Junta stdout e stderr (e vários containers) pela data de cada linha.
        raw.sort_by(|a, b| {
            let key = |l: &str| l.split_once(" | ").map(|(_, rest)| timestamp_key(rest).to_string()).unwrap_or_default();
            key(a).cmp(&key(b))
        });
    }
    let skip = raw.len().saturating_sub(n_lines as usize);
    let lines = clean_lines(raw.into_iter().skip(skip).collect());
    view.total = lines.len();
    let filter = q.filter.trim().to_lowercase();
    // O filtro é aplicado aqui, no computador: nada de texto do usuário vai para o servidor.
    view.lines = if filter.is_empty() { lines } else { lines.into_iter().filter(|l| l.to_lowercase().contains(&filter)).collect() };
    Ok(view)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Piece<T> {
    pub value: Option<T>,
    pub error: Option<String>,
}

impl<T> Piece<T> {
    fn from(result: Result<T, String>) -> Self {
        match result {
            Ok(v) => Piece { value: Some(v), error: None },
            Err(e) => Piece { value: None, error: Some(e) },
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CommitView {
    pub remote: String,
    pub local: Option<String>,
    pub same: Option<bool>,
    /// Commits do local que o servidor ainda não tem.
    pub server_behind: Option<u32>,
    /// Commits do servidor que o local não tem.
    pub server_ahead: Option<u32>,
    /// "mesmo", "atras" (o servidor está atrás do local), "frente", "divergiu", "desconhecido"
    /// (o commit do servidor não existe no repositório local) ou "sem_local" (sem projeto com Git).
    pub relation: String,
    pub note: Option<String>,
}

/// A relação entre o commit do servidor e o local, em uma palavra (o front escreve a frase).
pub fn relation(local: &Option<String>, remote: &str, behind: Option<u32>, ahead: Option<u32>) -> &'static str {
    match local {
        None => "sem_local",
        Some(l) if l.eq_ignore_ascii_case(remote) => "mesmo",
        Some(_) => match (behind, ahead) {
            (Some(b), Some(a)) if b > 0 && a > 0 => "divergiu",
            (Some(b), Some(0)) if b > 0 => "atras",
            (Some(0), Some(a)) if a > 0 => "frente",
            (Some(_), Some(_)) => "mesmo",
            _ => "desconhecido",
        },
    }
}

/// A relação em português, para resumos (linha do tempo, auditoria).
pub fn relation_label(rel: &str) -> &'static str {
    match rel {
        "mesmo" => ts!("mesmo commit do local", "same commit as the local one"),
        "atras" => ts!("servidor atrás do local", "server behind the local one"),
        "frente" => ts!("servidor à frente do local", "server ahead of the local one"),
        "divergiu" => ts!("servidor e local divergiram", "server and local diverged"),
        "desconhecido" => ts!("commit do servidor desconhecido no local", "server commit unknown locally"),
        _ => ts!("sem comparação com o local", "no comparison with the local one"),
    }
}

/// `git rev-parse HEAD` na pasta do projeto do servidor, comparado com o local.
/// Devolve também os bytes recebidos. Só leitura: nada de fetch, nada escrito.
pub fn fetch_commit(ssh: &Ssh, s: &Server, local: &dyn Fn(&str) -> (Option<String>, Option<u32>, Option<u32>)) -> Result<(CommitView, usize), String> {
    if s.project_dir.is_empty() {
        return Err(ts!("Informe a pasta do projeto no servidor para comparar com o commit local.", "Enter the project folder on the server to compare with the local commit.").into());
    }
    let dir = ssh::clean_remote_path(&s.project_dir)?;
    let safe = format!("safe.directory={dir}");
    let out = ssh.exec(&s.target(), &["git", "-c", &safe, "-C", &dir, "rev-parse", "--verify", "HEAD"], SMALL)?;
    if let Some(e) = remote_failed(&out, s.port) {
        return Err(e);
    }
    let remote = out.stdout.trim().to_lowercase();
    // Saída do servidor: só vale se for um hash de verdade (ela é usada no git local).
    if !valid_sha(&remote) {
        return Err(ts!("Resposta inesperada do git no servidor.", "Unexpected response from git on the server.").into());
    }
    let (local, behind, ahead) = local(&remote);
    let same = local.as_ref().map(|l| l.eq_ignore_ascii_case(&remote));
    let rel = relation(&local, &remote, behind, ahead);
    let note = match rel {
        "sem_local" => Some(ts!("Associe este servidor a um projeto com Git para comparar com o commit local.", "Link this server to a Git project to compare with the local commit.").into()),
        "desconhecido" => Some(ts!("O commit do servidor não existe no seu repositório local: ele pode ser de uma branch que você ainda não baixou (o SheepDesk não faz fetch sozinho).", "The server commit does not exist in your local repository: it may be from a branch you have not downloaded yet (SheepDesk does not fetch on its own).").into()),
        _ => None,
    };
    Ok((CommitView { remote, local, same, server_behind: behind, server_ahead: ahead, relation: rel.to_string(), note }, out.bytes()))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct StatusView {
    pub containers: Option<Piece<Vec<ContainerRow>>>,
    pub units: Option<Piece<Vec<UnitRow>>>,
    pub disks: Piece<Vec<DiskRow>>,
    pub memory: Piece<Memory>,
    pub commit: Option<Piece<CommitView>>,
    pub bytes: usize,
}

/// Status do servidor. `local` lê o commit local e conta a distância até o do servidor.
pub fn fetch_status(ssh: &Ssh, s: &Server, local: &dyn Fn(&str) -> (Option<String>, Option<u32>, Option<u32>)) -> Result<StatusView, String> {
    let t = s.target();
    let mut view = StatusView::default();
    // Primeiro o disco: se nem conectar, a falha vale para o status inteiro.
    let df = ssh.exec(&t, &["env", "LC_ALL=C", "df", "-P", "-k"], SMALL)?;
    view.bytes += df.bytes();
    view.disks = Piece::from(match remote_failed(&df, s.port) {
        Some(e) if df.stdout.trim().is_empty() => Err(e),
        _ => Ok(parse_df(&df.stdout)),
    });
    view.memory = Piece::from(ssh.exec(&t, &["cat", "/proc/meminfo"], SMALL).and_then(|out| {
        view.bytes += out.bytes();
        parse_meminfo(&out.stdout).ok_or_else(|| remote_failed(&out, s.port).unwrap_or(ts!("Não foi possível ler a memória.", "Could not read the memory.").into()))
    }));
    if s.sources.iter().any(|x| x.kind == "container" || x.kind == "compose") {
        view.containers = Some(Piece::from(ssh.exec(&t, &docker(s, &["ps", "--format", "{{json .}}"]), SMALL).and_then(|out| {
            view.bytes += out.bytes();
            match remote_failed(&out, s.port) {
                Some(e) => Err(e),
                None => Ok(parse_docker_ps(&out.stdout)),
            }
        })));
    }
    let units: Vec<String> = s.sources.iter().filter(|x| x.kind == "unit").map(|x| x.value.clone()).collect();
    if !units.is_empty() {
        let mut args = vec!["systemctl", "is-active", "--"];
        for u in &units {
            ssh::valid_unit(u)?;
            args.push(u);
        }
        // "inativo" também sai com código diferente de 0: só a saída importa.
        view.units = Some(Piece::from(ssh.exec(&t, &args, SMALL).and_then(|out| {
            view.bytes += out.bytes();
            parse_is_active(&units, &out.stdout).map_err(|e| if out.stderr.trim().is_empty() { e } else { ssh::friendly(&out.stderr, s.port) })
        })));
    }
    if !s.project_dir.is_empty() {
        view.commit = Some(Piece::from(fetch_commit(ssh, s, local).map(|(c, b)| {
            view.bytes += b;
            c
        })));
    }
    Ok(view)
}

/// Commit local do projeto e a distância (em commits) até o do servidor.
pub(crate) fn local_commit(app: &App, project_id: Option<i64>, remote: &str) -> (Option<String>, Option<u32>, Option<u32>) {
    let Some(project) = project_id.and_then(|id| app.project(id).ok()) else { return (None, None, None) };
    let Ok(location) = crate::runner::resolve(&project.path) else { return (None, None, None) };
    let local = crate::git::head_commit(&location.host_dir).filter(|c| valid_sha(c));
    if local.is_none() || !valid_sha(remote) || local.as_deref() == Some(remote) {
        let zero = local.as_ref().map(|_| 0);
        return (local, zero, zero);
    }
    let git = |args: &[&str]| location.runner.run(Some(&location.exec_dir), "git", args);
    let exists = git(&["cat-file", "-e", &format!("{remote}^{{commit}}")]).is_ok();
    if !exists {
        return (local, None, None);
    }
    let count = |range: String| git(&["rev-list", "--count", &range]).ok().and_then(|t| t.trim().parse().ok());
    (local, count(format!("{remote}..HEAD")), count(format!("HEAD..{remote}")))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CommitLine {
    pub sha: String,
    pub author: String,
    pub date: i64,
    pub subject: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CommitRange {
    /// Commits do local que o servidor não tem (`servidor..HEAD`).
    pub missing_on_server: Vec<CommitLine>,
    /// Commits do servidor que o local não tem (`HEAD..servidor`).
    pub only_on_server: Vec<CommitLine>,
    pub truncated: bool,
}

const COMMITS_MAX: usize = 200;

/// `git log` LOCAL entre o commit do servidor e o HEAD. Nada de rede (sem fetch) e nada escrito.
pub fn parse_log(text: &str) -> Vec<CommitLine> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.splitn(4, '\x1f');
            let (sha, author, date, subject) = (f.next()?, f.next()?, f.next()?, f.next().unwrap_or(""));
            valid_sha(sha).then(|| CommitLine {
                sha: sha.to_string(),
                author: ssh::cut(&ssh::sanitize(author), 80),
                date: date.trim().parse().unwrap_or(0),
                subject: ssh::cut(&ssh::sanitize(subject), 200),
            })
        })
        .collect()
}

fn commit_range(app: &App, project_id: i64, remote: &str) -> Result<CommitRange, String> {
    if !valid_sha(remote) {
        return Err(ts!("Commit inválido.", "Invalid commit.").into());
    }
    let project = app.project(project_id)?;
    let location = crate::runner::resolve(&project.path)?;
    let git = |args: &[&str]| location.runner.run(Some(&location.exec_dir), "git", args);
    if git(&["cat-file", "-e", &format!("{remote}^{{commit}}")]).is_err() {
        return Err(ts!("O commit do servidor não existe no seu repositório local (o SheepDesk não faz fetch sozinho: rode um fetch se quiser comparar).", "The server commit does not exist in your local repository (SheepDesk does not fetch on its own: run a fetch if you want to compare).").into());
    }
    let max = format!("--max-count={}", COMMITS_MAX + 1);
    let log = |range: String| -> Result<Vec<CommitLine>, String> {
        git(&["log", "--no-color", &max, "--format=%H%x1f%an%x1f%at%x1f%s", &range, "--"]).map(|t| parse_log(&t))
    };
    let mut missing = log(format!("{remote}..HEAD"))?;
    let mut only = log(format!("HEAD..{remote}"))?;
    let truncated = missing.len() > COMMITS_MAX || only.len() > COMMITS_MAX;
    missing.truncate(COMMITS_MAX);
    only.truncate(COMMITS_MAX);
    Ok(CommitRange { missing_on_server: missing, only_on_server: only, truncated })
}

// ---------------------------------------------------------------------------------------
// Comandos do Tauri.

pub(crate) fn ssh_of(app: &App) -> Ssh {
    Ssh::for_app(&app.data_dir)
}

fn with_state(ssh: &Ssh, mut s: Server) -> Server {
    s.link = ssh.link(&s.target());
    s.connected = !ssh.blocked() && s.link.state == "conectado";
    s
}

/// Marca quais bancos têm senha no cofre (consulta o cofre; a senha não sai dele).
fn with_vault(app: &App, mut s: Server) -> Server {
    s.db_passwords = s.databases.iter().filter(|d| app.secrets.get_vault(&crate::serverdb::vault_name(s.id, &d.id)).is_some()).map(|d| d.id.clone()).collect();
    s
}

pub(crate) fn load(app: &App, id: i64) -> Result<Server, String> {
    get(&app.db.lock().unwrap(), id)
}

pub(crate) fn audit(app: &App, s: &Server, what: &str, result: &Result<String, String>) {
    let text = match result {
        Ok(r) => r.clone(),
        Err(e) => tr!("falhou: {}", "failed: {}", ssh::headline(e)),
    };
    app.remote.audit_server(&s.name, s.env_label(), what, &ssh::cut(&text, 200));
}

pub(crate) fn size(bytes: usize) -> String {
    if bytes >= 1024 * 1024 { format!("{:.1} MB", bytes as f64 / 1048576.0) } else { format!("{:.1} KB", bytes as f64 / 1024.0) }
}

#[derive(Serialize)]
pub struct ServersView {
    servers: Vec<Server>,
    /// "Desconectar tudo" ativo: nenhuma operação até religar.
    blocked: bool,
}

#[tauri::command]
pub async fn servers_list(app: State<'_, App>) -> Result<ServersView, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let servers = list(&a.db.lock().unwrap())?;
        Ok(ServersView { servers: servers.into_iter().map(|s| with_vault(&a, with_state(&ssh, s))).collect(), blocked: ssh.blocked() })
    })
    .await
}

#[tauri::command]
pub async fn server_save(app: State<'_, App>, input: ServerInput) -> Result<Server, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let old = input.id.and_then(|id| load(&a, id).ok());
        let (saved, moved) = save(&a.db.lock().unwrap(), &input)?;
        if let Some(old) = &old {
            // Outro destino, usuário ou chave: a conexão antiga não é reaproveitada.
            if old.target().host != saved.host || old.port != saved.port || old.user != saved.user || old.key_path != saved.key_path {
                ssh.close(&old.target(), ssh::End::Internal);
                crate::investigate::stop_server(&a, saved.id, ts!("O endereço ou o usuário do servidor mudou: a conexão foi fechada.", "The server address or user changed: the connection was closed."));
            }
            if moved {
                ssh.forget(saved.id)?;
                crate::errors::restart(&a.db.lock().unwrap(), crate::errors::Owner::Server(saved.id))?;
            }
        }
        // Banco tirado do cadastro: a senha dele sai do cofre.
        if let Some(old) = &old {
            for d in old.databases.iter().filter(|d| !saved.databases.iter().any(|n| n.id == d.id)) {
                let _ = a.secrets.delete(&crate::serverdb::vault_name(saved.id, &d.id));
            }
        }
        let what = if old.is_some() { ts!("Servidor alterado", "Server changed") } else { ts!("Servidor cadastrado", "Server registered") };
        audit(&a, &saved, what, &Ok(if moved { ts!("endereço mudou: impressão digital esquecida", "address changed: fingerprint forgotten").into() } else { ts!("salvo", "saved").into() }));
        Ok(with_vault(&a, with_state(&ssh, saved)))
    })
    .await
}

#[tauri::command]
pub async fn server_delete(app: State<'_, App>, id: i64) -> Result<(), String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        ssh.close(&s.target(), ssh::End::Internal);
        crate::investigate::stop_server(&a, id, ts!("O servidor foi removido.", "The server was removed."));
        ssh.forget(id)?;
        for d in &s.databases {
            let _ = a.secrets.delete(&crate::serverdb::vault_name(id, &d.id));
        }
        delete(&a.db.lock().unwrap(), id)?;
        audit(&a, &s, ts!("Servidor removido", "Server removed"), &Ok(ts!("removido", "removed").into()));
        Ok(())
    })
    .await
}

/// Passo 2 do assistente: mostra a impressão digital (ainda sem logar). Uma conexão por leitura:
/// `kind` (ecdsa, rsa) só quando o servidor não tem ed25519 e o usuário pede.
#[tauri::command]
pub async fn server_scan(app: State<'_, App>, id: i64, kind: Option<String>) -> Result<ssh::Scan, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        ssh.take_rate(id)?;
        let result = ssh.scan(&s.target(), kind.as_deref());
        audit(&a, &s, ts!("Ler impressão digital", "Read fingerprint"), &result.as_ref().map(|r| tr!("chave {} ({})", "key {} ({})", r.status, r.kind)).map_err(Clone::clone));
        if result.as_ref().is_err_and(|e| !ssh::local_refusal(e)) {
            audit_pause(&a, &ssh, &s);
        }
        if let Err(e) = &result {
            set_result(&a.db.lock().unwrap(), id, &Err(e.clone()));
        }
        result
    })
    .await
}

/// O usuário conferiu e confirmou a impressão digital: só então ela vai para o known_hosts do app.
#[tauri::command]
pub async fn server_trust(app: State<'_, App>, id: i64, fingerprints: Vec<String>) -> Result<Server, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        let result = ssh.trust(id, &fingerprints);
        audit(&a, &s, ts!("Confirmar impressão digital", "Confirm fingerprint"), &result.as_ref().map(|k| tr!("{} chave(s) confirmada(s)", "{} key(s) confirmed", k.len())).map_err(Clone::clone));
        set_fingerprints(&a.db.lock().unwrap(), id, &result?)?;
        Ok(with_vault(&a, with_state(&ssh, load(&a, id)?)))
    })
    .await
}

/// Esquecer a chave salva: decisão explícita do usuário (ex.: o servidor foi reinstalado).
#[tauri::command]
pub async fn server_forget_key(app: State<'_, App>, id: i64) -> Result<Server, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        ssh.close(&s.target(), ssh::End::Internal);
        crate::investigate::stop_server(&a, id, ts!("A impressão digital do servidor foi esquecida: a conexão foi fechada.", "The server fingerprint was forgotten: the connection was closed."));
        ssh.forget(id)?;
        set_fingerprints(&a.db.lock().unwrap(), id, &[])?;
        audit(&a, &s, ts!("Esquecer impressão digital", "Forget fingerprint"), &Ok(ts!("esquecida pelo usuário", "forgotten by the user").into()));
        Ok(with_vault(&a, with_state(&ssh, load(&a, id)?)))
    })
    .await
}

/// Anota a pausa, se a última falha pausou o servidor.
fn audit_pause(app: &App, ssh: &Ssh, s: &Server) {
    let link = ssh.link(&s.target());
    if link.state == "pausado" {
        audit(app, s, ts!("Pausa", "Pause"), &Ok(tr!("{} Novo Conectar em {} s", "{} Connect available again in {} s", link.message, link.retry_in)));
    }
}

/// O botão Conectar: o único jeito de abrir a conexão. Nada mais no app chama isto.
#[tauri::command]
pub async fn server_connect(app: State<'_, App>, id: i64) -> Result<Server, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        let result = ssh.connect(&s.target());
        audit(&a, &s, ts!("Conectar", "Connect"), &result.as_ref().map(|new| if *new { ts!("conexão aberta", "connection opened").into() } else { ts!("já estava conectado", "was already connected").into() }).map_err(Clone::clone));
        if result.as_ref().is_err_and(|e| !ssh::local_refusal(e)) {
            audit_pause(&a, &ssh, &s);
        }
        set_result(&a.db.lock().unwrap(), id, &result.as_ref().map(|_| ()).map_err(Clone::clone));
        result?;
        Ok(with_vault(&a, with_state(&ssh, load(&a, id)?)))
    })
    .await
}

#[tauri::command]
pub async fn server_disconnect(app: State<'_, App>, id: i64) -> Result<Server, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        crate::investigate::stop_server(&a, id, ts!("Você desconectou o servidor.", "You disconnected from the server."));
        ssh.close(&s.target(), ssh::End::User);
        audit(&a, &s, ts!("Desconectar", "Disconnect"), &Ok(ts!("conexão fechada pelo usuário", "connection closed by the user").into()));
        Ok(with_vault(&a, with_state(&ssh, s)))
    })
    .await
}

/// Na abertura do app: limpa sobras e passa a ouvir o fim das conexões (queda, inatividade, sem
/// resposta) para anotar, parar a investigação e avisar a tela na hora. Nada é reconectado.
pub fn start(app: &App) {
    let ssh = ssh_of(app);
    ssh.clean_orphans();
    let app = app.clone();
    ssh.on_end(move |id, end, message| {
        let what = match end {
            ssh::End::Idle => ts!("Conexão fechada por inatividade", "Connection closed due to inactivity"),
            ssh::End::Unresponsive => ts!("Pausa", "Pause"),
            _ => ts!("Queda da conexão", "Connection dropped"),
        };
        if let Ok(s) = load(&app, id) {
            audit(&app, &s, what, &Ok(ssh::headline(message).to_string()));
        }
        crate::investigate::stop_server(&app, id, ts!("A conexão com o servidor foi encerrada: a investigação parou. Nada é reconectado sozinho.", "The connection to the server ended: the investigation stopped. Nothing reconnects on its own."));
        let _ = tauri::Emitter::emit(&app.handle, "servers-changed", id);
        app.errors.wake();
    });
}

#[derive(Serialize)]
pub struct TestView {
    identity: Identity,
    server: Server,
}

/// Confere quem é o usuário, pela conexão já aberta (o assistente chama `server_connect` antes).
#[tauri::command]
pub async fn server_test(app: State<'_, App>, id: i64) -> Result<TestView, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        ssh.take_rate(id)?;
        let result = ssh.exec(&s.target(), &["id"], SMALL).and_then(|out| match remote_failed(&out, s.port) {
            Some(e) => Err(e),
            None => Ok(parse_id(&out.stdout)),
        });
        audit(&a, &s, ts!("Testar conexão", "Test connection"), &result.as_ref().map(|i| tr!("conectado como {}, {} aviso(s)", "connected as {}, {} warning(s)", i.user, i.warnings.len())).map_err(Clone::clone));
        set_result(&a.db.lock().unwrap(), id, &result.as_ref().map(|_| ()).map_err(Clone::clone));
        let identity = result?;
        Ok(TestView { identity, server: with_vault(&a, with_state(&ssh, load(&a, id)?)) })
    })
    .await
}

#[tauri::command]
pub async fn server_logs(
    app: State<'_, App>,
    id: i64,
    source: usize,
    lines: u32,
    since_minutes: Option<u32>,
    filter: Option<String>,
    file: Option<String>,
) -> Result<LogsView, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        ssh.take_rate(id)?;
        let q = LogQuery { source, lines, since_minutes, filter: filter.unwrap_or_default(), file };
        let result = fetch_logs(&ssh, &s, &q);
        let what = match s.sources.get(source) {
            Some(src) => tr!("Logs: {} {} ({} linhas{})", "Logs: {} {} ({} lines{})", src.kind, src.value, q.lines.clamp(1, MAX_LINES), since_minutes.map(|m| tr!(", últimos {m} min", ", last {m} min")).unwrap_or_default()),
            None => "Logs".into(),
        };
        // Só o nome do arquivo lido (nunca o conteúdo nem o filtro).
        let done = |v: &LogsView| match &v.file {
            Some(f) => tr!("ok, {}, {} linhas, {}", "ok, {}, {} lines, {}", ssh::cut(&ssh::sanitize(f), 80), v.total, size(v.bytes)),
            None => tr!("ok, {} linhas, {}", "ok, {} lines, {}", v.total, size(v.bytes)),
        };
        audit(&a, &s, &what, &result.as_ref().map(done).map_err(Clone::clone));
        set_result(&a.db.lock().unwrap(), id, &result.as_ref().map(|_| ()).map_err(Clone::clone));
        result
    })
    .await
}

/// Lista uma pasta de log (o "Testar pasta" do cadastro). A pasta passa pelas mesmas regras do
/// cadastro, mesmo que ainda não esteja salva.
#[tauri::command]
pub async fn server_list_dir(app: State<'_, App>, id: i64, dir: String, pattern: Option<String>) -> Result<logdirs::DirListing, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        ssh.take_rate(id)?;
        let dir = ssh::valid_allowed_dir(&dir)?;
        let result = logdirs::list_dir(&ssh, &s.target(), &dir, pattern.as_deref().unwrap_or("")).map(|(l, _)| l);
        audit(&a, &s, &tr!("Listar pasta de log {dir}", "List log folder {dir}"), &result.as_ref().map(|l| tr!("ok, {} arquivo(s)", "ok, {} file(s)", l.total)).map_err(Clone::clone));
        set_result(&a.db.lock().unwrap(), id, &result.as_ref().map(|_| ()).map_err(Clone::clone));
        result
    })
    .await
}

#[tauri::command]
pub async fn server_status(app: State<'_, App>, id: i64, project_id: Option<i64>) -> Result<StatusView, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        ssh.take_rate(id)?;
        // Só compara com projeto associado a este servidor.
        let project_id = project_for(&s, project_id);
        let result = fetch_status(&ssh, &s, &|remote| local_commit(&a, project_id, remote));
        audit(&a, &s, ts!("Status (disco, memória, containers, serviços, commit)", "Status (disk, memory, containers, services, commit)"), &result.as_ref().map(|v| format!("ok, {}", size(v.bytes))).map_err(Clone::clone));
        set_result(&a.db.lock().unwrap(), id, &result.as_ref().map(|_| ()).map_err(Clone::clone));
        result
    })
    .await
}

/// Projeto associado a este servidor (o pedido, ou o único associado).
pub(crate) fn project_for(s: &Server, project_id: Option<i64>) -> Option<i64> {
    project_id.filter(|p| s.project_ids.contains(p)).or_else(|| (s.project_ids.len() == 1).then(|| s.project_ids[0]))
}

/// Só o commit implantado (mais leve que o status inteiro).
#[tauri::command]
pub async fn server_commit(app: State<'_, App>, id: i64, project_id: Option<i64>) -> Result<CommitView, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        ssh.take_rate(id)?;
        let project_id = project_for(&s, project_id);
        let result = fetch_commit(&ssh, &s, &|remote| local_commit(&a, project_id, remote)).map(|(c, _)| c);
        audit(&a, &s, ts!("Commit implantado (git rev-parse HEAD)", "Deployed commit (git rev-parse HEAD)"), &result.as_ref().map(|c| format!("ok, {}", c.relation)).map_err(Clone::clone));
        set_result(&a.db.lock().unwrap(), id, &result.as_ref().map(|_| ()).map_err(Clone::clone));
        result
    })
    .await
}

/// Os commits entre o do servidor e o HEAD local, lidos só no repositório local.
#[tauri::command]
pub async fn server_commit_log(app: State<'_, App>, id: i64, project_id: Option<i64>, remote: String) -> Result<CommitRange, String> {
    blocking(app, move |a| {
        let s = load(&a, id)?;
        let project_id = project_for(&s, project_id).ok_or(ts!("Associe este servidor a um projeto com Git.", "Link this server to a Git project."))?;
        commit_range(&a, project_id, remote.trim())
    })
    .await
}

/// Pastas liberadas para "Arquivos".
#[tauri::command]
pub async fn server_files_roots(app: State<'_, App>, id: i64) -> Result<Vec<String>, String> {
    blocking(app, move |a| Ok(load(&a, id)?.roots())).await
}

#[tauri::command]
pub async fn server_files_list(app: State<'_, App>, id: i64, root: String, path: String) -> Result<crate::files::Listing, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        ssh.take_rate(id)?;
        let result = crate::files::list(&ssh, &s.target(), &s.roots(), &root, &path);
        let shown = format!("{}/{}", ssh::cut(&ssh::sanitize(root.trim_end_matches('/')), 120), ssh::cut(&ssh::sanitize(path.trim_matches('/')), 200));
        audit(&a, &s, &tr!("Arquivos: listar {shown}", "Files: list {shown}"), &result.as_ref().map(|l| tr!("ok, {} itens", "ok, {} items", l.entries.len())).map_err(Clone::clone));
        set_result(&a.db.lock().unwrap(), id, &result.as_ref().map(|_| ()).map_err(Clone::clone));
        result
    })
    .await
}

#[tauri::command]
pub async fn server_file_read(app: State<'_, App>, id: i64, root: String, path: String, offset: Option<u64>) -> Result<crate::files::FileView, String> {
    blocking(app, move |a| {
        let ssh = ssh_of(&a);
        let s = load(&a, id)?;
        ssh.take_rate(id)?;
        let offset = offset.unwrap_or(0);
        let result = crate::files::read(&ssh, &s.target(), &s.roots(), &root, &path, offset);
        let shown = format!("{}/{}", ssh::cut(&ssh::sanitize(root.trim_end_matches('/')), 120), ssh::cut(&ssh::sanitize(path.trim_matches('/')), 200));
        // Só o nome, a posição e o tamanho: nunca o conteúdo.
        let done = |f: &crate::files::FileView| {
            if f.binary { ts!("binário, não lido", "binary, not read").to_string() } else { format!("ok, {}{}", size(f.content.len()), if f.redacted { ts!(", segredos escondidos", ", secrets hidden") } else { "" }) }
        };
        audit(&a, &s, &tr!("Arquivos: ler {shown} (a partir do byte {offset})", "Files: read {shown} (from byte {offset})"), &result.as_ref().map(done).map_err(Clone::clone));
        set_result(&a.db.lock().unwrap(), id, &result.as_ref().map(|_| ()).map_err(Clone::clone));
        result
    })
    .await
}

/// Fecha todas as conexões, interrompe o que estiver rodando e bloqueia novas até religar.
#[tauri::command]
pub async fn servers_disconnect_all(app: State<'_, App>) -> Result<(), String> {
    blocking(app, move |a| {
        // Consultas ao banco e investigações por IA também param; a confirmação de produção zera.
        crate::serverdb::forget_confirmations();
        crate::investigate::stop_all(&a);
        ssh_of(&a).disconnect_all()?;
        a.remote.audit_server("-", ts!("todos", "all"), ts!("Desconectar tudo", "Disconnect all"), ts!("conexões fechadas e bloqueadas", "connections closed and blocked"));
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn servers_reconnect(app: State<'_, App>) -> Result<(), String> {
    blocking(app, move |a| {
        ssh_of(&a).unblock()?;
        a.remote.audit_server("-", ts!("todos", "all"), ts!("Religar conexões", "Turn connections back on"), ts!("liberadas pelo usuário", "allowed by the user"));
        Ok(())
    })
    .await
}

/// Ao sair do app: fecha as conexões abertas.
pub fn shutdown(app: &App) {
    ssh_of(app).close_all(ssh::End::Internal);
}

// Usa `ssh`, scripts e permissões do Unix.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::ssh::tests::{fake, ssh_in, temp};

    fn input() -> ServerInput {
        ServerInput {
            id: None,
            name: "Loja produção".into(),
            host: "app.exemplo.com".into(),
            port: 22,
            user: "sheepdesk-ro".into(),
            key_path: String::new(),
            environment: "producao".into(),
            sources: vec![
                LogSource { kind: "container".into(), value: "loja-web-1".into(), ..Default::default() },
                LogSource { kind: "unit".into(), value: "nginx.service".into(), ..Default::default() },
                LogSource { kind: "file".into(), value: "/srv/loja/storage/logs/laravel.log".into(), ..Default::default() },
                LogSource { kind: "compose".into(), value: "loja".into(), ..Default::default() },
            ],
            log_dirs: vec!["/srv/loja/storage/logs".into()],
            project_dir: "/srv/loja".into(),
            docker_sudo: true,
            code_dirs: vec![],
            databases: vec![],
            ai_allowed: false,
            project_ids: vec![],
            via: String::new(),
        }
    }

    fn server() -> Server {
        let db = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        save(&db, &input()).unwrap().0
    }

    #[test]
    fn cadastro_valida_e_persiste() {
        let db = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        let pid = crate::db::add(&db, "loja", "/home/a/loja").unwrap();
        let mut i = input();
        i.project_ids = vec![pid, 999];
        let (s, moved) = save(&db, &i).unwrap();
        assert!(!moved);
        assert_eq!(s.project_ids, vec![pid]);
        assert_eq!(s.sources.len(), 4);
        assert!(s.docker_sudo && !s.ai_allowed);
        assert_eq!(list(&db).unwrap().len(), 1);
        // Editar só o nome não muda o destino; mudar o host esquece a impressão digital.
        set_fingerprints(&db, s.id, &[ssh::parse_key_line(&format!("x ssh-ed25519 {}", ssh::tests::KEY_A)).unwrap()]).unwrap();
        let mut edit = i.clone();
        edit.id = Some(s.id);
        edit.name = "Loja".into();
        let (s2, moved) = save(&db, &edit).unwrap();
        assert!(!moved);
        assert_eq!(s2.fingerprints.len(), 1);
        edit.host = "novo.exemplo.com".into();
        let (s3, moved) = save(&db, &edit).unwrap();
        assert!(moved);
        assert!(s3.fingerprints.is_empty());
        // Projeto removido sai da associação.
        crate::db::remove(&db, pid).unwrap();
        assert!(get(&db, s.id).unwrap().project_ids.is_empty());
        delete(&db, s.id).unwrap();
        assert!(list(&db).unwrap().is_empty());
        // Nenhuma coluna de senha ou chave privada.
        let cols: Vec<String> = db.prepare("PRAGMA table_info(servers)").unwrap().query_map([], |r| r.get(1)).unwrap().map(Result::unwrap).collect();
        assert!(!cols.iter().any(|c| c.contains("pass") || c.contains("secret") || c == "key"));
    }

    #[test]
    fn via_vpn_e_so_um_rotulo_e_cadastro_antigo_continua_direto() {
        let db = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        let mut i = input();
        i.via = "tailscale".into();
        i.host = "100.101.102.103".into();
        let (s, _) = save(&db, &i).unwrap();
        assert_eq!(get(&db, s.id).unwrap().via, "tailscale");
        i.via = "outra; rm".into();
        assert!(save(&db, &i).is_err());
        // Cadastro de antes desta versão: a configuração não tem "via".
        db.execute("UPDATE servers SET config = '{\"project_dir\":\"/srv/loja\"}' WHERE id = ?1", [s.id]).unwrap();
        let old = get(&db, s.id).unwrap();
        assert_eq!((old.via.as_str(), old.project_dir.as_str()), ("direto", "/srv/loja"));
        // Recusa local não vira "último erro" do servidor.
        set_result(&db, s.id, &Err(ssh::NOT_CONNECTED.into()));
        assert_eq!(get(&db, s.id).unwrap().last_error, "");
        set_result(&db, s.id, &Err("Tempo esgotado: x".into()));
        assert_eq!(get(&db, s.id).unwrap().last_error, "Tempo esgotado: x");
    }

    #[test]
    fn cadastro_recusa_entradas_hostis() {
        let bad = |f: &dyn Fn(&mut ServerInput)| {
            let mut i = input();
            f(&mut i);
            validate(&i).is_err()
        };
        assert!(bad(&|i| i.host = "-oProxyCommand=id".into()));
        assert!(bad(&|i| i.host = "app.exemplo.com\nProxyCommand id".into()));
        assert!(bad(&|i| i.user = "root -o x".into()));
        assert!(bad(&|i| i.port = 0x1_0000));
        assert!(bad(&|i| i.key_path = "../id_rsa".into()));
        assert!(bad(&|i| i.environment = "prod".into()));
        assert!(bad(&|i| i.name = " ".into()));
        assert!(bad(&|i| i.sources[0].value = "web;rm -rf /".into()));
        assert!(bad(&|i| i.sources[0].value = "$(id)".into()));
        assert!(bad(&|i| i.sources[1].value = "nginx service".into()));
        assert!(bad(&|i| i.sources[2].value = "/srv/loja/storage/logs/../../.env".into()));
        assert!(bad(&|i| i.sources[2].value = "/etc/passwd".into()));
        assert!(bad(&|i| i.sources[2].value = "/srv/loja/.env".into()));
        assert!(bad(&|i| i.sources[2].value = "/srv/loja".into()));
        assert!(bad(&|i| i.sources[0].kind = "shell".into()));
        assert!(bad(&|i| i.log_dirs = vec!["/".into()]));
        assert!(bad(&|i| i.log_dirs = vec!["/etc".into()]));
        assert!(bad(&|i| i.project_dir = "/root/app".into()));
        assert!(!bad(&|_| {}));
    }

    #[test]
    fn le_a_saida_do_servidor_como_dado() {
        let ps = "{\"Names\":\"loja-web-1\",\"Image\":\"loja:1\",\"State\":\"running\",\"Status\":\"Up 3 hours\",\"Labels\":\"com.docker.compose.project=loja,com.docker.compose.service=web\"}\nlixo\n{\"Names\":\"x;rm\",\"Labels\":\"\"}";
        let rows = parse_docker_ps(ps);
        assert_eq!(rows[0], ContainerRow { name: "loja-web-1".into(), image: "loja:1".into(), state: "running".into(), status: "Up 3 hours".into() });
        // Nome hostil vindo do servidor não vira argumento de outro comando.
        assert_eq!(parse_compose_containers(ps), vec![("loja-web-1".to_string(), "web".to_string())]);

        let df = "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/sda1 100 40 60 40% /\ntmpfs 10 0 10 0% /run\noverlay 5 1 4 20% /var/lib/docker/overlay2/x\n/dev/sdb1 200 150 50 75% /mnt/dados com espaço\n";
        let disks = parse_df(df);
        assert_eq!(disks.len(), 2);
        assert_eq!(disks[1].mount, "/mnt/dados com espaço");
        assert_eq!(disks[1].percent, 75);

        let mem = parse_meminfo("MemTotal:  2048 kB\nMemFree: 1 kB\nMemAvailable: 1024 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n").unwrap();
        assert_eq!((mem.total_kb, mem.available_kb), (2048, 1024));
        assert!(parse_meminfo("nada").is_none());

        assert_eq!(parse_is_active(&["a".into(), "b".into()], "active\ninactive\n").unwrap()[1].state, "inactive");
        assert!(parse_is_active(&["a".into()], "active\nactive\n").is_err());

        let id = parse_id("uid=1001(sheepdesk-ro) gid=1001(sheepdesk-ro) groups=1001(sheepdesk-ro),999(docker),27(sudo)\n");
        assert_eq!(id.user, "sheepdesk-ro");
        assert_eq!(id.groups, vec!["sheepdesk-ro", "docker", "sudo"]);
        assert_eq!(id.warnings.len(), 2);
        assert!(parse_id("uid=0(root) gid=0(root) groups=0(root)").warnings[0].contains("root"));
        assert!(parse_id("uid=1001(ro) gid=1001(ro) groups=1001(ro)").warnings.is_empty());

        assert_eq!(iso_offset("2024-01-15T10:00:00+0000"), "2024-01-15T10:00:00+00:00");
        assert_eq!(iso_offset("2024-01-15T10:00:00.123456-0300"), "2024-01-15T10:00:00.123456-03:00");
        assert_eq!(iso_offset("abc"), "abc");
        assert!(valid_sha(&"a".repeat(40)) && !valid_sha("HEAD") && !valid_sha(&format!("{};id", "a".repeat(36))));
    }

    /// Um ssh falso que responde conforme o comando remoto (o último argumento).
    #[cfg(unix)]
    fn fake_server(dir: &std::path::Path) -> Ssh {
        let body = r#"
for last; do :; done
case "$last" in
  *"'ps' '-a'"*) echo '{"Names":"loja-web-1","Labels":"com.docker.compose.service=web"}'; echo '{"Names":"loja-db-1","Labels":"com.docker.compose.service=db"}' ;;
  *"'logs'"*"'loja-web-1'"*) printf '2024-01-01T10:00:02.000000000Z GET / 200\n2024-01-01T10:00:04.000000000Z \033[31mERROR\033[0m DB_PASSWORD=hunter2\n'; printf '2024-01-01T10:00:03.000000000Z aviso no stderr\n' >&2 ;;
  *"'logs'"*"'loja-db-1'"*) printf '2024-01-01T10:00:01.000000000Z db pronto\n' ;;
  *"'journalctl'"*) printf '2024-01-01T10:00:00+0000 srv nginx[1]: start\n' ;;
  *"'realpath'"*)
    # Como o shell do servidor faria: desfaz as aspas (e confere que nada é executado).
    eval "set -- $last"; shift 1
    case "$1" in
      */link.log|*/link-fora.log) printf '/etc/shadow\n%s\n' "$2" ;;
      /srv/sumiu) echo "realpath: /srv/sumiu: No such file or directory" >&2; exit 1 ;;
      /srv/linkdir) echo /etc ;;
      *) printf '%s\n' "$@" ;;
    esac ;;
  *"'find'"*)
    eval "set -- $last"
    case "$2" in
      /srv/vazia) ;;
      /srv/fechada) echo "find: '/srv/fechada': Permission denied" >&2; exit 1 ;;
      /srv/loja/storage/logs)
        printf '%s\n' \
          "100 1765990000 $2/laravel-2026-12-16.log" \
          "300 1766050000 $2/laravel-2026-12-18.log" \
          "200 1766000000 $2/laravel-2026-12-17.log" \
          "40 1765900000 $2/laravel-2026-12-01.log.gz" \
          "9 1766060000 $2/.env" \
          "9 1766060000 $2/oauth-private.key" \
          "9 1765000000 $2/link-fora.log" \
          "7 1765800000 $2/nome com espaço; \$(id) -o.log" \
          "5 1765700000 $2/worker/saida.out"
        echo "find: '$2/privada': Permission denied" >&2; exit 1 ;;
    esac ;;
  *"'tail'"*) printf 'linha 1\nlinha 2 token=abc123456\n' ;;
  *"'df'"*) printf 'Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/sda1 100 40 60 40%% /\n' ;;
  *"'/proc/meminfo'"*) printf 'MemTotal: 100 kB\nMemAvailable: 50 kB\n' ;;
  *"'ps' '--format'"*) echo '{"Names":"loja-web-1","Image":"loja","State":"running","Status":"Up"}' ;;
  *"'is-active'"*) printf 'active\n'; exit 3 ;;
  *"'rev-parse'"*) echo 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' ;;
  *) echo "comando inesperado: $last" >&2; exit 1 ;;
esac
"#;
        let ssh_bin = fake(dir, "ssh", body);
        ssh_in(dir, &ssh_bin, "ssh-keyscan", false)
    }

    #[cfg(unix)]
    #[test]
    fn logs_de_cada_fonte_com_filtro_local_e_segredos_escondidos() {
        let dir = temp("logs");
        let ssh = fake_server(&dir);
        let s = server();
        let q = |source, filter: &str| LogQuery { source, lines: 200, since_minutes: Some(30), filter: filter.into(), file: None };

        let v = fetch_logs(&ssh, &s, &q(0, "")).unwrap();
        assert_eq!(v.lines.len(), 3);
        // Ordenado pela data (stdout e stderr juntos), sem escapes, senha escondida.
        assert!(v.lines[1].contains("aviso no stderr"));
        assert!(v.lines[2].contains("ERROR DB_PASSWORD=[oculto]"), "{:?}", v.lines);
        assert!(!v.lines.iter().any(|l| l.contains('\u{1b}') || l.contains("hunter2")));
        // Filtro local: nada do texto do usuário vai ao servidor.
        let f = fetch_logs(&ssh, &s, &q(0, "erro")).unwrap();
        assert_eq!((f.lines.len(), f.total), (1, 3));
        let args = std::fs::read_to_string(dir.join("ssh.args")).unwrap();
        assert!(!args.contains("erro"));
        assert!(args.contains("'sudo' '-n' 'docker' 'logs' '--timestamps' '--tail' '200' '--since'"));

        let c = fetch_logs(&ssh, &s, &q(3, "")).unwrap();
        assert_eq!(c.lines.first().map(String::as_str), Some("db | 2024-01-01T10:00:01.000000000Z db pronto"));
        assert!(c.lines.iter().any(|l| l.starts_with("web | ")));

        let u = fetch_logs(&ssh, &s, &q(1, "")).unwrap();
        assert_eq!(u.lines, vec!["nginx.service | 2024-01-01T10:00:00+00:00 srv nginx[1]: start"]);
        assert!(std::fs::read_to_string(dir.join("ssh.args")).unwrap().contains("'--since=@"));

        let file = fetch_logs(&ssh, &s, &q(2, "")).unwrap();
        assert_eq!(file.lines, vec!["laravel.log | linha 1", "laravel.log | linha 2 token=[oculto]"]);
        assert!(file.note.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn arquivo_com_link_para_fora_e_recusado() {
        let dir = temp("link");
        let ssh = fake_server(&dir);
        let mut s = server();
        s.sources = vec![LogSource { kind: "file".into(), value: "/srv/loja/storage/logs/link.log".into(), ..Default::default() }];
        let err = fetch_logs(&ssh, &s, &LogQuery { source: 0, lines: 10, since_minutes: None, filter: String::new(), file: None }).unwrap_err();
        assert!(err.contains("fora da pasta liberada"), "{err}");
        // Nunca chegou a pedir o tail.
        assert!(!std::fs::read_to_string(dir.join("ssh.args")).unwrap().contains("'tail'"));
        // Fonte que não existe no cadastro.
        assert!(fetch_logs(&ssh, &s, &LogQuery { source: 9, lines: 10, since_minutes: None, filter: String::new(), file: None }).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn dir_query(file: Option<&str>) -> LogQuery {
        LogQuery { source: 0, lines: 200, since_minutes: None, filter: String::new(), file: file.map(str::to_string) }
    }

    fn dir_source(dir: &str, pattern: &str) -> LogSource {
        LogSource { kind: "dir".into(), value: dir.into(), pattern: pattern.into() }
    }

    #[cfg(unix)]
    #[test]
    fn pasta_de_log_lista_e_le_o_mais_recente_ou_o_escolhido() {
        let dir = temp("pasta");
        let ssh = fake_server(&dir);
        let mut s = server();
        s.sources = vec![dir_source("/srv/loja/storage/logs", "")];
        let args = || std::fs::read_to_string(dir.join("ssh.args")).unwrap();

        let v = fetch_logs(&ssh, &s, &dir_query(None)).unwrap();
        let names: Vec<String> = v.files.as_ref().unwrap().iter().map(|f| f.name.clone()).collect();
        // Mais recente primeiro; .env, chave privada e quebras ficam de fora; .gz listado como compactado.
        assert_eq!(
            names,
            vec!["laravel-2026-12-18.log", "laravel-2026-12-17.log", "laravel-2026-12-16.log", "laravel-2026-12-01.log.gz", "nome com espaço; $(id) -o.log", "worker/saida.out", "link-fora.log"]
        );
        assert!(v.files.as_ref().unwrap()[3].compressed);
        assert_eq!(v.file.as_deref(), Some("laravel-2026-12-18.log"));
        assert_eq!(v.lines, vec!["laravel-2026-12-18.log | linha 1", "laravel-2026-12-18.log | linha 2 token=[oculto]"]);
        // Subpasta sem permissão: aviso, mas a lista vale.
        assert!(v.note.as_deref().unwrap_or("").contains("sem permissão"), "{:?}", v.note);
        let a = args();
        assert!(a.contains("'realpath' '/srv/loja/storage/logs'\n"), "{a}");
        assert!(a.contains("'find' '/srv/loja/storage/logs' '-mindepth' '1' '-maxdepth' '2' '-name' '.*' '-prune' '-o' '-type' 'f' '!' '-path' '*\n*' '-exec' 'stat' '-c' '%s %Y %n' '--' '{}' '+'"));
        assert!(a.contains("'realpath' '/srv/loja/storage/logs/laravel-2026-12-18.log' '/srv/loja/storage/logs'"));
        assert!(a.contains("'tail' '-n' '200' '--' '/srv/loja/storage/logs/laravel-2026-12-18.log'"));

        // Trocar de dia: o arquivo escolhido (que está na lista feita agora).
        let v = fetch_logs(&ssh, &s, &dir_query(Some("laravel-2026-12-17.log"))).unwrap();
        assert_eq!(v.file.as_deref(), Some("laravel-2026-12-17.log"));
        assert!(args().contains("'tail' '-n' '200' '--' '/srv/loja/storage/logs/laravel-2026-12-17.log'"));
        let v = fetch_logs(&ssh, &s, &dir_query(Some("worker/saida.out"))).unwrap();
        assert_eq!(v.lines[0], "saida.out | linha 1");

        // Nome hostil chega literal (aspas simples) e não executa nada.
        let v = fetch_logs(&ssh, &s, &dir_query(Some("nome com espaço; $(id) -o.log"))).unwrap();
        assert_eq!(v.file.as_deref(), Some("nome com espaço; $(id) -o.log"));
        assert!(args().contains("'tail' '-n' '200' '--' '/srv/loja/storage/logs/nome com espaço; $(id) -o.log'"));

        // Pedidos fora da lista, com "..", segredo, compactado ou link para fora: recusados antes do tail.
        let _ = std::fs::remove_file(dir.join("ssh.args"));
        for bad in ["../../.env", ".env", "oauth-private.key", "/etc/passwd", "a/b/c.log", "nao-existe.log", "x\n.log", "laravel-2026-12-01.log.gz"] {
            assert!(fetch_logs(&ssh, &s, &dir_query(Some(bad))).is_err(), "{bad:?}");
        }
        assert!(!args().contains("'tail'"));
        let err = fetch_logs(&ssh, &s, &dir_query(Some("link-fora.log"))).unwrap_err();
        assert!(err.contains("fora da pasta liberada"), "{err}");
        assert!(!args().contains("'tail'"));

        // Padrão por pasta: filtrado aqui, nunca enviado ao servidor.
        s.sources = vec![dir_source("/srv/loja/storage/logs", "laravel-*.log")];
        let v = fetch_logs(&ssh, &s, &dir_query(None)).unwrap();
        assert_eq!(v.files.as_ref().unwrap().len(), 3);
        assert!(!args().contains("laravel-*"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn pasta_vazia_sem_permissao_sumida_ou_link_para_fora() {
        let dir = temp("pasta-erros");
        let ssh = fake_server(&dir);
        let mut s = server();
        let mut read = |d: &str| {
            s.sources = vec![dir_source(d, "")];
            fetch_logs(&ssh, &s, &dir_query(None))
        };
        let v = read("/srv/vazia").unwrap();
        assert!(v.files.as_ref().unwrap().is_empty() && v.file.is_none() && v.lines.is_empty());
        assert!(v.note.unwrap().contains("Nenhum arquivo de log"));
        assert!(read("/srv/fechada").unwrap_err().starts_with("Sem permissão de leitura na pasta /srv/fechada"));
        assert!(read("/srv/sumiu").unwrap_err().starts_with("Pasta não encontrada no servidor: /srv/sumiu"));
        assert!(read("/srv/linkdir").unwrap_err().contains("não pode ser liberado"));
        // Pastas amplas ou de sistema nem chegam ao servidor.
        let _ = std::fs::remove_file(dir.join("ssh.args"));
        for bad in ["/", "/var", "/etc/nginx", "/root/logs", "/srv/loja/.git", "/srv/../etc", "relativa/logs"] {
            assert!(read(bad).is_err(), "{bad:?}");
        }
        assert!(!dir.join("ssh.args").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cadastro_de_pasta_libera_a_pasta_e_valida_o_padrao() {
        let mut i = input();
        i.log_dirs = vec![];
        i.sources = vec![
            // Arquivo antes da pasta: a pasta cadastrada como fonte já libera o arquivo.
            LogSource { kind: "file".into(), value: "/srv/app/logs/x.log".into(), ..Default::default() },
            dir_source(" /srv/app/logs/ ", " laravel-*.log "),
            LogSource { kind: "unit".into(), value: "nginx.service".into(), pattern: "ignorado".into() },
        ];
        let v = validate(&i).unwrap();
        assert_eq!(v.log_dirs, vec!["/srv/app/logs"]);
        assert_eq!(v.sources[1], dir_source("/srv/app/logs", "laravel-*.log"));
        assert_eq!(v.sources[2].pattern, "");
        let bad = |src: LogSource| {
            let mut i = input();
            i.sources = vec![src];
            validate(&i).is_err()
        };
        for d in ["/", "/var", "/etc", "/etc/app", "/root/x", "/srv", "/home", "/srv/app/.ssh", "/srv/app/secrets", "/srv/../x", "logs", ""] {
            assert!(bad(dir_source(d, "")), "{d:?}");
        }
        for p in ["*", "../*.log", "a/b", "$(id)", "x y"] {
            assert!(bad(dir_source("/srv/app/logs", p)), "{p:?}");
        }
        let mut many = input();
        many.sources = (0..21).map(|n| dir_source(&format!("/srv/app{n}/logs"), "")).collect();
        assert!(validate(&many).is_err());
    }

    #[test]
    fn pastas_de_codigo_com_as_mesmas_regras() {
        let mut i = input();
        i.code_dirs = vec![" /srv/loja/app/ ".into(), "/srv/loja/app".into(), "/srv/loja/config".into()];
        let v = validate(&i).unwrap();
        assert_eq!(v.code_dirs, vec!["/srv/loja/app", "/srv/loja/config"]);
        for bad in ["/", "/etc", "/home", "/root/app", "/srv/loja/.git", "/srv/loja/secrets", "/srv/../etc", "relativa", "/var"] {
            let mut i = input();
            i.code_dirs = vec![bad.into()];
            assert!(validate(&i).is_err(), "{bad:?}");
        }
        let mut many = input();
        many.code_dirs = (0..11).map(|n| format!("/srv/app{n}")).collect();
        assert!(validate(&many).is_err());
        let db = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        let mut i = input();
        i.code_dirs = vec!["/srv/loja/app".into(), "/srv/loja".into()];
        let s = save(&db, &i).unwrap().0;
        assert_eq!(s.code_dirs, vec!["/srv/loja/app", "/srv/loja"]);
        // Pastas para "Arquivos": a do projeto primeiro, sem repetir.
        assert_eq!(s.roots(), vec!["/srv/loja", "/srv/loja/app", "/srv/loja/storage/logs"]);
    }

    #[test]
    fn relacao_entre_os_commits() {
        let l = Some("b".repeat(40));
        let r = "a".repeat(40);
        assert_eq!(relation(&None, &r, None, None), "sem_local");
        assert_eq!(relation(&Some(r.to_uppercase()), &r, Some(0), Some(0)), "mesmo");
        assert_eq!(relation(&l, &r, Some(3), Some(0)), "atras");
        assert_eq!(relation(&l, &r, Some(0), Some(2)), "frente");
        assert_eq!(relation(&l, &r, Some(1), Some(2)), "divergiu");
        assert_eq!(relation(&l, &r, None, None), "desconhecido");
        let log = format!("{}\x1fAna\x1f1700000000\x1fCorrige frete \u{1b}[31m\n{}\x1fx\x1f1\x1fy\nlixo\n", "a".repeat(40), "HEAD;id");
        let parsed = parse_log(&log);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].subject, "Corrige frete ");
        assert_eq!(parsed[0].date, 1700000000);
    }

    #[test]
    fn configuracao_antiga_com_arquivo_continua_valendo() {
        let db = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        // Como a etapa 1 gravava: sem "pattern", pastas liberadas separadas.
        let old = r#"{"sources":[{"kind":"file","value":"/srv/loja/storage/logs/laravel.log"},{"kind":"container","value":"loja-web-1"}],"log_dirs":["/srv/loja/storage/logs"],"project_dir":"/srv/loja","docker_sudo":false}"#;
        db.execute(
            "INSERT INTO servers (name, host, port, user, environment, config) VALUES ('antigo', 'app.exemplo.com', 22, 'ro', 'producao', ?1)",
            [old],
        )
        .unwrap();
        let s = list(&db).unwrap().remove(0);
        assert_eq!(s.sources[0], LogSource { kind: "file".into(), value: "/srv/loja/storage/logs/laravel.log".into(), pattern: String::new() });
        assert_eq!(s.log_dirs, vec!["/srv/loja/storage/logs"]);
        // Salvar de novo (como o assistente faz) mantém tudo válido.
        let input = ServerInput {
            id: Some(s.id),
            name: s.name.clone(),
            host: s.host.clone(),
            port: 22,
            user: s.user.clone(),
            environment: s.environment.clone(),
            sources: s.sources.clone(),
            log_dirs: s.log_dirs.clone(),
            project_dir: s.project_dir.clone(),
            ..Default::default()
        };
        let (saved, _) = save(&db, &input).unwrap();
        assert_eq!(saved.sources, s.sources);
    }

    #[cfg(unix)]
    #[test]
    fn status_completo_e_commit_comparado() {
        let dir = temp("status");
        let ssh = fake_server(&dir);
        let s = server();
        let remote = "a".repeat(40);
        let v = fetch_status(&ssh, &s, &|r| {
            assert_eq!(r, remote);
            (Some("b".repeat(40)), Some(2), Some(0))
        })
        .unwrap();
        assert_eq!(v.disks.value.as_ref().unwrap()[0].percent, 40);
        assert_eq!(v.memory.value.as_ref().unwrap().available_kb, 50);
        assert_eq!(v.containers.as_ref().unwrap().value.as_ref().unwrap()[0].name, "loja-web-1");
        assert_eq!(v.units.as_ref().unwrap().value.as_ref().unwrap()[0].state, "active");
        let commit = v.commit.unwrap().value.unwrap();
        assert_eq!(commit.same, Some(false));
        assert_eq!(commit.server_behind, Some(2));
        assert_eq!(commit.relation, "atras");
        // Commit desconhecido no local e sem projeto: frases próprias.
        let (c, _) = fetch_commit(&ssh, &s, &|_| (Some("b".repeat(40)), None, None)).unwrap();
        assert_eq!(c.relation, "desconhecido");
        assert!(c.note.unwrap().contains("não faz fetch"));
        let (c, _) = fetch_commit(&ssh, &s, &|_| (None, None, None)).unwrap();
        assert_eq!(c.relation, "sem_local");
        let mut no_dir = s.clone();
        no_dir.project_dir = String::new();
        assert!(fetch_commit(&ssh, &no_dir, &|_| (None, None, None)).is_err());
        let args = std::fs::read_to_string(dir.join("ssh.args")).unwrap();
        assert!(args.contains("'git' '-c' 'safe.directory=/srv/loja' '-C' '/srv/loja' 'rev-parse' '--verify' 'HEAD'"));
        assert!(args.contains("'systemctl' 'is-active' '--' 'nginx.service'"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn status_sem_conexao_falha_inteiro_com_mensagem_clara() {
        let dir = temp("status-off");
        let bin = fake(&dir, "ssh", "echo 'ssh: connect to host app port 22: No route to host' >&2; exit 255");
        let ssh = ssh_in(&dir, &bin, "", false);
        let err = fetch_status(&ssh, &server(), &|_| (None, None, None)).unwrap_err();
        assert!(err.starts_with("Sem rota"), "{err}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Contra um sshd de verdade, isolado (container só no loopback, chave de teste):
    /// `SHEEPDESK_SSHD_PORT=22922 SHEEPDESK_SSHD_KEY=/caminho/chave cargo test -- --ignored sshd_de_verdade`.
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn sshd_de_verdade() {
        let port: u16 = std::env::var("SHEEPDESK_SSHD_PORT").expect("SHEEPDESK_SSHD_PORT").parse().unwrap();
        let key = std::env::var("SHEEPDESK_SSHD_KEY").expect("SHEEPDESK_SSHD_KEY");
        let dir = temp("real");
        let mut ssh = ssh_in(&dir, "ssh", "ssh-keyscan", true);
        ssh.pause = Duration::from_millis(1);
        let mut s = server();
        (s.host, s.port, s.user, s.key_path, s.docker_sudo) = ("127.0.0.1".into(), port, "sheepdesk-ro".into(), key, false);
        s.sources = vec![
            LogSource { kind: "file".into(), value: "/srv/loja/storage/logs/laravel.log".into(), ..Default::default() },
            LogSource { kind: "file".into(), value: "/srv/loja/storage/logs/link.log".into(), ..Default::default() },
            LogSource { kind: "container".into(), value: "loja-web-1".into(), ..Default::default() },
            LogSource { kind: "unit".into(), value: "nginx.service".into(), ..Default::default() },
        ];
        let t = s.target();
        let limits = Limits { timeout: Duration::from_secs(20), max_bytes: 64 * 1024 };

        // Sem confirmar a impressão digital, não conecta; sem conectar, nada roda.
        let err = ssh.connect(&t).unwrap_err();
        assert!(err.contains("ainda não foi confirmado"), "{err}");
        assert_eq!(ssh.exec(&t, &["id"], limits).unwrap_err(), ssh::NOT_CONNECTED);
        let scan = ssh.scan(&t, None).unwrap();
        assert_eq!(scan.status, "novo");
        let fps: Vec<String> = scan.keys.iter().map(|k| k.fingerprint.clone()).collect();
        ssh.trust(t.id, &fps).unwrap();
        assert_eq!(ssh.scan(&t, None).unwrap().status, "igual");
        ssh.connect(&t).unwrap();

        let id = parse_id(&ssh.exec(&t, &["id"], limits).unwrap().stdout);
        assert_eq!(id.user, "sheepdesk-ro");
        assert!(id.warnings.is_empty(), "{:?}", id.warnings);
        assert!(ssh.connected(&t), "ControlMaster deveria estar aberto");

        // Argumento hostil chega literal no servidor e não executa nada.
        let out = ssh.exec(&t, &["printf", "%s", "$(touch /tmp/pwned); `touch /tmp/pwned2` ' \" \n x"], limits).unwrap();
        assert_eq!(out.stdout, "$(touch /tmp/pwned); `touch /tmp/pwned2` ' \" \n x");
        let tmp = ssh.exec(&t, &["ls", "-a", "/tmp"], limits).unwrap().stdout;
        assert!(!tmp.contains("pwned"), "{tmp}");

        let q = |source| LogQuery { source, lines: 50, since_minutes: None, filter: String::new(), file: None };
        let logs = fetch_logs(&ssh, &s, &q(0)).unwrap();
        assert_eq!(logs.lines, vec!["laravel.log | linha 1", "laravel.log | ERRO conexao DB_PASSWORD=[oculto]", "laravel.log | vermelho"]);
        let err = fetch_logs(&ssh, &s, &q(1)).unwrap_err();
        assert!(err.contains("fora da pasta liberada"), "{err}");
        let err = fetch_logs(&ssh, &s, &q(2)).unwrap_err();
        assert!(err.contains("não está instalado") || err.contains("Não encontrado"), "{err}");
        let err = fetch_logs(&ssh, &s, &q(3)).unwrap_err();
        assert!(!err.is_empty());

        let status = fetch_status(&ssh, &s, &|_| (None, None, None)).unwrap();
        assert!(!status.disks.value.unwrap().is_empty());
        assert!(status.memory.value.unwrap().total_kb > 0);
        assert!(status.containers.unwrap().error.is_some());
        let commit = status.commit.unwrap();
        assert!(valid_sha(&commit.value.as_ref().expect("commit").remote), "{commit:?}");

        // Desconectar tudo fecha o ControlMaster e bloqueia.
        ssh.disconnect_all().unwrap();
        assert!(!ssh.connected(&t));
        assert!(ssh.exec(&t, &["id"], limits).unwrap_err().contains("bloqueadas"));
        ssh.unblock().unwrap();

        // A chave "muda" (o known_hosts passa a ter outra): recusado com o aviso.
        std::fs::write(ssh.known_hosts(), format!("sheepdesk-{} ssh-ed25519 {}\n", t.id, crate::ssh::tests::KEY_A)).unwrap();
        let err = ssh.connect(&t).unwrap_err();
        assert!(err.contains("MUDOU"), "{err}");
        // (Outra instância: esta já fez as 4 conexões que o app aceita por minuto.)
        let ssh = ssh_in(&dir, "ssh", "ssh-keyscan", true);
        assert_eq!(ssh.scan(&t, None).unwrap().status, "mudou");
        assert!(ssh.trust(t.id, &fps).is_err());
        ssh.close_all(crate::ssh::End::Internal);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Pastas de log contra um sshd de verdade (alpine: find, stat e realpath do busybox). Mesmo
    /// preparo do `sshd_de_verdade`, com as pastas de teste do roteiro em `docs/plano-projetos-online.md`:
    /// `SHEEPDESK_SSHD_PORT=22922 SHEEPDESK_SSHD_KEY=/caminho/chave cargo test -- --ignored sshd_pastas_de_verdade`.
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn sshd_pastas_de_verdade() {
        let port: u16 = std::env::var("SHEEPDESK_SSHD_PORT").expect("SHEEPDESK_SSHD_PORT").parse().unwrap();
        let key = std::env::var("SHEEPDESK_SSHD_KEY").expect("SHEEPDESK_SSHD_KEY");
        let dir = temp("real-pastas");
        let ssh = ssh_in(&dir, "ssh", "ssh-keyscan", true);
        let mut s = server();
        (s.host, s.port, s.user, s.key_path, s.docker_sudo) = ("127.0.0.1".into(), port, "sheepdesk-ro".into(), key, false);
        let t = s.target();
        crate::ssh::tests::trust_and_connect(&ssh, &t);
        let base = s.clone();
        let read = |d: &str, pattern: &str, file: Option<&str>| {
            let mut s = base.clone();
            s.sources = vec![dir_source(d, pattern)];
            fetch_logs(&ssh, &s, &dir_query(file))
        };

        let v = read("/srv/loja/storage/logs", "", None).unwrap();
        let names: Vec<String> = v.files.as_ref().unwrap().iter().map(|f| f.name.clone()).collect();
        assert_eq!(
            names,
            vec!["laravel-2026-12-18.log", "laravel-2026-12-17.log", "worker/saida.out", "laravel-2026-12-16.log", "nome com espaço; $(touch pwned) -o.log", "laravel-2026-12-01.log.gz"]
        );
        assert_eq!(v.file.as_deref(), Some("laravel-2026-12-18.log"));
        assert_eq!(v.lines, vec!["laravel-2026-12-18.log | [2026-12-18 08:00:00] production.ERROR: conexao DB_PASSWORD=[oculto]", "laravel-2026-12-18.log | vermelho"]);
        assert_eq!(v.files.as_ref().unwrap()[0].size, 86);
        assert!(v.note.as_deref().unwrap_or("").contains("sem permissão"), "{:?}", v.note);

        let v = read("/srv/loja/storage/logs", "", Some("laravel-2026-12-17.log")).unwrap();
        assert_eq!(v.lines, vec!["laravel-2026-12-17.log | ontem"]);
        let v = read("/srv/loja/storage/logs", "", Some("nome com espaço; $(touch pwned) -o.log")).unwrap();
        assert_eq!(v.lines, vec!["nome com espaço; $(touch pwned) -o.log | hostil"]);
        let limits = Limits { timeout: Duration::from_secs(20), max_bytes: 64 * 1024 };
        let home = ssh.exec(&t, &["ls", "-a", "/home/sheepdesk-ro", "/srv/loja/storage/logs", "/tmp"], limits).unwrap().stdout;
        assert!(!home.lines().any(|l| l == "pwned"), "{home}");
        assert!(read("/srv/loja/storage/logs", "", Some("laravel-2026-12-01.log.gz")).unwrap_err().contains("compactado"));
        assert!(read("/srv/loja/storage/logs", "", Some("link-fora.log")).unwrap_err().contains("não está mais na pasta"));
        assert!(read("/srv/loja/storage/logs", "", Some("../../../etc/passwd")).is_err());
        // Link para fora, mesmo que alguém o coloque no lugar de um arquivo da lista: o realpath recusa.
        let err = tail_file(&ssh, &s, "/srv/loja/storage/logs/link-fora.log", "/srv/loja/storage/logs", "10").unwrap_err();
        assert!(err.contains("fora da pasta liberada"), "{err}");

        assert_eq!(read("/srv/loja/storage/logs", "laravel-*.log", None).unwrap().files.unwrap().len(), 3);
        // Pasta que é link (deploy com "current" e "shared"): lê pelo caminho real.
        let v = read("/srv/atual/logs", "", None).unwrap();
        assert_eq!(v.file.as_deref(), Some("laravel-2026-12-18.log"));
        let v = read("/srv/vazia", "", None).unwrap();
        assert!(v.files.unwrap().is_empty() && v.file.is_none() && v.note.unwrap().contains("Nenhum arquivo"));
        let err = read("/srv/fechada", "", None).unwrap_err();
        assert!(err.starts_with("Sem permissão de leitura"), "{err}");
        let err = read("/srv/sumiu", "", None).unwrap_err();
        assert!(err.starts_with("Pasta não encontrada"), "{err}");
        let err = read("/srv/linkdir", "", None).unwrap_err();
        assert!(err.contains("não pode ser liberado"), "{err}");
        // Teto de quantidade: 600 arquivos, ficam os 500 mais recentes.
        let v = read("/srv/muitos", "", None).unwrap();
        assert_eq!(v.files.as_ref().unwrap().len(), logdirs::MAX_FILES);
        assert_eq!(v.file.as_deref(), Some("app-599.log"));
        assert!(v.note.unwrap().contains("mais recentes"));
        ssh.disconnect_all().unwrap();
        assert!(read("/srv/vazia", "", None).unwrap_err().contains("bloqueadas"));
        ssh.unblock().unwrap();
        ssh.close_all(crate::ssh::End::Internal);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// CONEXÃO ÚNICA contra um sshd de verdade, contando as conexões no log dele (`LogLevel=VERBOSE`,
    /// `-E` num arquivo visível daqui). Usa `docker pause`/`exec` no container de teste informado:
    /// `SHEEPDESK_SSHD_PORT=... SHEEPDESK_SSHD_KEY=... SHEEPDESK_SSHD_LOG=/pasta/sshd.log
    /// SHEEPDESK_SSHD_CONTAINER=sheepdesk-test-... SHEEPDESK_DB_PASSWORD=... cargo test -- --ignored conexao_unica_de_verdade`.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn conexao_unica_de_verdade() {
        use std::process::Command;
        let var = |n: &str| std::env::var(n).unwrap_or_else(|_| panic!("{n}"));
        let port: u16 = var("SHEEPDESK_SSHD_PORT").parse().unwrap();
        let container = var("SHEEPDESK_SSHD_CONTAINER");
        assert!(container.starts_with("sheepdesk-test-"), "só em container de teste");
        let log = var("SHEEPDESK_SSHD_LOG");
        let password = var("SHEEPDESK_DB_PASSWORD");
        // (conexões TCP, logins) vistos pelo sshd.
        let seen = || {
            std::thread::sleep(Duration::from_millis(400));
            let text = std::fs::read_to_string(&log).unwrap();
            (text.matches("Connection from ").count(), text.matches("Accepted publickey").count())
        };
        let docker = |args: &[&str]| assert!(Command::new("docker").args(args).output().unwrap().status.success(), "docker {args:?}");
        let dir = temp("real-unica");
        let mut ssh = ssh_in(&dir, "ssh", "ssh-keyscan", true);
        ssh.pause = Duration::from_millis(1);
        let mut s = server();
        (s.host, s.port, s.user, s.key_path, s.docker_sudo) = ("127.0.0.1".into(), port, "sheepdesk-ro".into(), var("SHEEPDESK_SSHD_KEY"), false);
        s.sources = vec![LogSource { kind: "file".into(), value: "/srv/loja/storage/grande.log".into(), ..Default::default() }, dir_source("/srv/loja/storage", "")];
        s.log_dirs = vec!["/srv/loja/storage".into()];
        s.ai_allowed = true;
        s.databases = vec![crate::serverdb::DbConfig { user: "leitura".into(), ..crate::serverdb::tests::pg() }];
        let t = s.target();
        let limits = Limits { timeout: Duration::from_secs(20), max_bytes: 64 * 1024 };
        let roots = s.roots();
        let none = |_: &str| (None, None, None);
        let master_pid = || -> i32 {
            let path = ssh.control_path(&t).unwrap();
            let out = Command::new("ssh").args(["-F", "/dev/null", "-o", "ProxyCommand=false", "-o", &format!("ControlPath={}", path.display()), "-O", "check", "x"]).output().unwrap();
            let text = String::from_utf8_lossy(&out.stderr).into_owned();
            text.split("pid=").nth(1).and_then(|x| x.split(')').next()).and_then(|x| x.parse().ok()).unwrap_or_else(|| panic!("{text}"))
        };
        let start = seen();
        let since = |now: (usize, usize)| (now.0 - start.0, now.1 - start.1);

        // Ler a impressão digital: uma conexão, sem login. Conectar: uma conexão, um login.
        crate::ssh::tests::trust_and_connect(&ssh, &t);
        assert_eq!(since(seen()), (2, 1));

        // Muitas operações de todos os tipos, inclusive ao mesmo tempo: nenhuma conexão a mais.
        let ops = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for worker in 0..6 {
                let (ssh, s, t, roots, password, ops) = (&ssh, &s, &t, &roots, &password, &ops);
                scope.spawn(move || {
                    for round in 0..5 {
                        let q = |source| LogQuery { source, lines: 20, since_minutes: None, filter: String::new(), file: None };
                        match (worker + round) % 6 {
                            0 => assert_eq!(fetch_logs(ssh, s, &q(0)).unwrap().lines.len(), 20),
                            1 => assert!(fetch_logs(ssh, s, &q(1)).unwrap().file.is_some()),
                            2 => assert!(fetch_status(ssh, s, &none).unwrap().commit.unwrap().value.is_some()),
                            3 => {
                                crate::files::list(ssh, t, roots, "/srv/loja", "").unwrap();
                                assert!(crate::files::read(ssh, t, roots, "/srv/loja", "app/Frete.php", 0).unwrap().redacted);
                            }
                            4 => {
                                assert_eq!(crate::serverdb::query(ssh, t, &s.databases[0], password, "SELECT id FROM clientes", None).unwrap().row_count, 3);
                                crate::serverdb::schema(ssh, t, &s.databases[0], password).unwrap();
                            }
                            _ => {
                                let pw = |_: &crate::serverdb::DbConfig| Some(password.clone());
                                let env = crate::investigate::ToolEnv { ssh, server: s, local: &none, password: &pw };
                                for (name, args) in [
                                    ("ler_logs", serde_json::json!({ "fonte": 0, "linhas": 5 })),
                                    ("status_do_servidor", serde_json::json!({})),
                                    ("commit_implantado", serde_json::json!({})),
                                    ("ler_arquivo", serde_json::json!({ "pasta": "/srv/loja", "caminho": "app/Frete.php" })),
                                    ("consultar_banco", serde_json::json!({ "banco": s.databases[0].id, "sql": "SELECT id FROM clientes" })),
                                ] {
                                    // O limite por minuto é das operações do app; aqui interessa a conexão.
                                    if let Err(e) = crate::investigate::exec_tool(&env, name, &args) {
                                        assert!(e.contains("Muitas consultas"), "{name}: {e}");
                                    }
                                }
                                assert_eq!(parse_id(&ssh.exec(t, &["id"], limits).unwrap().stdout).user, "sheepdesk-ro");
                            }
                        }
                        ops.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                });
            }
        });
        assert_eq!(since(seen()), (2, 1), "depois de {} operações", ops.into_inner());
        assert!(ssh.connected(&t));

        // Comando lento: interrompido, a sondagem usa a mesma conexão, nada pausa.
        let short = Limits { timeout: Duration::from_secs(1), max_bytes: 1024 };
        for _ in 0..3 {
            let err = ssh.exec(&t, &["sleep", "5"], short).unwrap_err();
            assert!(err.contains("continua aberta"), "{err}");
        }
        assert_eq!(since(seen()), (2, 1));

        // Mestre morto (SIGKILL): tudo falha e nenhuma conexão nova, nem chamando o ssh por fora da
        // checagem do app, com os argumentos exatos das operações.
        let mut raw = ssh.args(&t).unwrap();
        raw.push(ssh::remote_command(&["id"]));
        assert!(Command::new("ssh").args(&raw).output().unwrap().status.success());
        let pid = master_pid();
        assert!(Command::new("kill").args(["-9", &pid.to_string()]).status().unwrap().success());
        for _ in 0..5 {
            assert!(ssh.exec(&t, &["id"], limits).is_err());
            assert!(fetch_status(&ssh, &s, &none).is_err());
            let out = Command::new("ssh").args(&raw).output().unwrap();
            assert_eq!(out.status.code(), Some(255), "{}", String::from_utf8_lossy(&out.stdout));
        }
        assert_eq!((ssh.link(&t).state.as_str(), ssh.link(&t).ended.as_str()), ("desconectado", "queda"));
        std::thread::sleep(Duration::from_secs(3));
        assert_eq!(since(seen()), (2, 1));

        // O servidor derruba a conexão: mesma coisa.
        assert!(ssh.connect(&t).unwrap());
        docker(&["exec", &container, "pkill", "-f", "sshd-session: sheepdesk-ro"]);
        std::thread::sleep(Duration::from_secs(2));
        assert!(!ssh.connected(&t));
        assert_eq!(ssh.exec(&t, &["id"], limits).unwrap_err(), ssh::NOT_CONNECTED);
        assert_eq!(since(seen()), (3, 2));

        // Servidor mudo (como um firewall que descarta os pacotes): dois tempos esgotados, pausa.
        ssh.pause = Duration::from_secs(60);
        assert!(ssh.connect(&t).unwrap());
        docker(&["pause", &container]);
        let first = ssh.exec(&t, &["id"], short).unwrap_err();
        let second = ssh.exec(&t, &["id"], short).unwrap_err();
        docker(&["unpause", &container]);
        assert!(first.starts_with("Tempo esgotado") && first.contains("fail2ban"), "{first}");
        assert!(second.starts_with("Servidor não responde, pausado."), "{second}");
        assert!(!ssh.connected(&t));
        for _ in 0..5 {
            assert!(ssh.connect(&t).unwrap_err().starts_with("Servidor não responde, pausado."));
            assert!(ssh.exec(&t, &["id"], limits).is_err());
        }
        assert_eq!(since(seen()), (4, 3));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Sessões esgotadas no servidor (`MaxSessions=1`) e chaves já confirmadas de outros tipos. Mesmo
    /// preparo de `conexao_unica_de_verdade`, com um segundo sshd em `SHEEPDESK_SSHD_PORT2`/`_LOG2`.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn sessoes_esgotadas_e_chaves_antigas_de_verdade() {
        let var = |n: &str| std::env::var(n).unwrap_or_else(|_| panic!("{n}"));
        let log = var("SHEEPDESK_SSHD_LOG2");
        let count = || {
            std::thread::sleep(Duration::from_millis(400));
            std::fs::read_to_string(&log).unwrap().matches("Connection from ").count()
        };
        let dir = temp("real-sessoes");
        let ssh = ssh_in(&dir, "ssh", "ssh-keyscan", true);
        let t = Target { id: 90, host: "127.0.0.1".into(), port: var("SHEEPDESK_SSHD_PORT2").parse().unwrap(), user: "sheepdesk-ro".into(), key_path: var("SHEEPDESK_SSHD_KEY") };
        let limits = Limits { timeout: Duration::from_secs(20), max_bytes: 64 * 1024 };
        let start = count();
        crate::ssh::tests::trust_and_connect(&ssh, &t);
        let results: Vec<_> = std::thread::scope(|s| {
            let all: Vec<_> = (0..3).map(|_| s.spawn(|| ssh.exec(&t, &["sleep", "2"], limits))).collect();
            all.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let refused: Vec<_> = results.iter().filter_map(|r| r.as_ref().err()).collect();
        assert!(!refused.is_empty() && refused.iter().all(|e| e.contains("limite de sessões")), "{results:?}");
        assert!(ssh.connected(&t));
        // O ssh, quando o mestre recusa a sessão, tentaria uma conexão própria: não consegue.
        assert_eq!(count() - start, 2);
        ssh.close_all(ssh::End::User);

        // Confirmado antes (versão anterior do app) com os três tipos, ou só com ECDSA.
        let out = std::process::Command::new("ssh-keyscan").args(["-p", &t.port.to_string(), "-t", "ed25519,ecdsa,rsa", &t.host]).output().unwrap();
        let keys: Vec<ssh::HostKey> = String::from_utf8_lossy(&out.stdout).lines().filter_map(ssh::parse_key_line).collect();
        assert_eq!(keys.len(), 3);
        let ssh = ssh_in(&dir, "ssh", "ssh-keyscan", true);
        for only in ["", "ecdsa"] {
            let text: String = keys.iter().filter(|k| k.kind.contains(only)).map(|k| format!("sheepdesk-90 {} {}\n", k.kind, k.blob)).collect();
            std::fs::write(ssh.known_hosts(), text).unwrap();
            let before = count();
            ssh.connect(&t).unwrap();
            ssh.exec(&t, &["id"], limits).unwrap();
            assert_eq!(count() - before, 1);
            ssh.close_all(ssh::End::User);
        }
        assert_eq!(ssh.scan(&t, None).unwrap().status, "igual");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// O app "cai" (SIGKILL num processo que abriu a conexão): o mestre morre junto.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn mestre_nao_sobrevive_ao_app_de_verdade() {
        use std::io::{BufRead, BufReader};
        let var = |n: &str| std::env::var(n).unwrap_or_else(|_| panic!("{n}"));
        if let Ok(dir) = std::env::var("SHEEPDESK_FILHO") {
            let ssh = ssh_in(std::path::Path::new(&dir), "ssh", "ssh-keyscan", true);
            let t = Target { id: 91, host: "127.0.0.1".into(), port: var("SHEEPDESK_SSHD_PORT").parse().unwrap(), user: "sheepdesk-ro".into(), key_path: var("SHEEPDESK_SSHD_KEY") };
            crate::ssh::tests::trust_and_connect(&ssh, &t);
            eprintln!("PRONTO");
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        let dir = temp("real-queda");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "--nocapture", "servers::tests::mestre_nao_sobrevive_ao_app_de_verdade"])
            .env("SHEEPDESK_FILHO", &dir)
            .stderr(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let ready = BufReader::new(child.stderr.take().unwrap()).lines().map_while(Result::ok).any(|l| l.contains("PRONTO"));
        assert!(ready);
        // Um processo ssh com o socket desta pasta nos argumentos.
        let masters = || {
            let mark = dir.join("cm").to_string_lossy().into_owned();
            std::fs::read_dir("/proc").unwrap().flatten().filter(|e| std::fs::read(e.path().join("cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains(&mark))).count()
        };
        assert_eq!(masters(), 1);
        child.kill().unwrap();
        child.wait().unwrap();
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(masters(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
