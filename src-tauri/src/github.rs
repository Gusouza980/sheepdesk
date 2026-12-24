//! Pull requests do repositório `origin`, pela API do GitHub.

use crate::http;
use crate::runner::Runner;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

#[derive(Debug, Serialize, Clone, Default)]
pub struct RateLimit {
    pub remaining: Option<u32>,
    pub limit: Option<u32>,
    pub reset: Option<i64>,
}

static ETAG_CACHE: LazyLock<Mutex<HashMap<(String, String), (String, Value)>>> = LazyLock::new(Default::default);
static RATE_LIMITS: LazyLock<Mutex<HashMap<String, RateLimit>>> = LazyLock::new(Default::default);

fn hash_token(token: Option<&str>) -> String {
    let Some(t) = token else { return "anon".into() };
    let mut h: u64 = 0xcbf29ce484222325;
    for b in t.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn repo_prefix(path: &str) -> Option<String> {
    let rest = path.strip_prefix("/repos/")?;
    let mut parts = rest.split('/');
    Some(format!("/repos/{}/{}", parts.next()?, parts.next()?))
}

/// O endereço do GraphQL, que no GitHub Enterprise não fica junto do resto da API.
pub const GRAPHQL: &str = "/graphql";

/// Dono e nome do repositório a partir do endereço do remoto.
pub fn parse_remote(url: &str) -> Option<(String, String)> {
    parse_remote_at(url, "github.com")
}

/// Como `parse_remote`, para o servidor `host` (GitHub Enterprise).
pub fn parse_remote_at(url: &str, wanted: &str) -> Option<(String, String)> {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    let path = if let Some((_, rest)) = url.strip_prefix("git@").and_then(|r| r.split_once(':')).filter(|(host, _)| !url.contains("://") && host.eq_ignore_ascii_case(wanted)) {
        rest
    } else {
        let rest = url.split_once("://")?.1;
        // Pode haver usuário (e até token) antes do endereço.
        let rest = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
        let (host, path) = rest.split_once('/')?;
        let host = host.split(':').next()?;
        let host = host.to_ascii_lowercase();
        if host != wanted && !(wanted == "github.com" && matches!(host.as_str(), "www.github.com" | "ssh.github.com")) {
            return None;
        }
        path
    };
    let (owner, name) = path.split_once('/')?;
    let valid = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && s != "..";
    (valid(owner) && valid(name)).then(|| (owner.to_string(), name.to_string()))
}

/// O servidor do GitHub Enterprise configurado: vazio, "github.empresa.com" ou o endereço inteiro.
pub fn enterprise_host(input: &str) -> Result<Option<String>, String> {
    let text = input.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let host = text.strip_prefix("https://").unwrap_or(text).trim_end_matches('/').to_ascii_lowercase();
    let host = host.strip_suffix("/api/v3").unwrap_or(&host).to_string();
    let label = |l: &str| !l.is_empty() && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !host.contains('.') || host.len() > 253 || !host.split('.').all(label) {
        return Err(ts!("Endereço do GitHub Enterprise inválido. Use só o servidor, com https (ex.: github.empresa.com).", "Invalid GitHub Enterprise address. Use just the server, over https (e.g. github.company.com).").into());
    }
    if matches!(host.as_str(), "github.com" | "www.github.com" | "api.github.com") {
        return Err(ts!("O github.com já funciona sem isso. Aqui vai só o servidor do GitHub Enterprise da empresa.", "github.com already works without this. This is only for your company's GitHub Enterprise server.").into());
    }
    Ok(Some(host))
}

/// Token do `gh`, se ele estiver instalado e conectado.
pub fn gh_token() -> Option<String> {
    gh_token_at("github.com")
}

/// `host` já passou por `enterprise_host`: não tem como virar opção nem comando.
pub fn gh_token_at(host: &str) -> Option<String> {
    let trim = |t: String| Some(t.trim().to_string()).filter(|t| !t.is_empty());
    let mut args = vec!["auth", "token"];
    if host != "github.com" {
        args.extend(["--hostname", host]);
    }
    if let Ok(token) = Runner::Native.run(None, "gh", &args) {
        return trim(token);
    }
    if cfg!(windows) {
        let distro = crate::runner::default_distro().ok()?;
        return Runner::Wsl(distro).run(None, "bash", &["-lc", &format!("gh {}", args.join(" "))]).ok().and_then(trim);
    }
    None
}

/// Senha que o próprio Git já usa para o github.com. Só com a opção ligada pelo usuário.
pub fn git_token(runner: &Runner) -> Option<String> {
    git_token_at(runner, "github.com")
}

pub fn git_token_at(runner: &Runner, host: &str) -> Option<String> {
    let input = format!("protocol=https\nhost={host}\n\n");
    let input = input.as_str();
    // Sem janelas de login: se não houver credencial guardada, simplesmente falha.
    let args = ["-c", "credential.interactive=false", "credential", "fill"];
    let output = match runner {
        Runner::Native => runner.run_with_input(None, "git", &args, Some(input)),
        Runner::Wsl(_) => {
            let mut all = vec!["GIT_TERMINAL_PROMPT=0", "GCM_INTERACTIVE=never", "git"];
            all.extend(args);
            runner.run_with_input(None, "env", &all, Some(input))
        }
    };
    output.ok()?.lines().find_map(|l| l.strip_prefix("password=").map(str::to_string))
}

#[derive(Debug, Serialize, Clone)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub head: String,
    pub base: String,
    pub head_sha: String,
    pub draft: bool,
    pub state: String,
    pub updated_at: String,
    pub url: String,
    pub body: String,
    /// Só vêm na consulta de um PR específico.
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
    pub changed_files: Option<u64>,
    pub commits: Option<u64>,
    pub requested_reviewers: Vec<String>,
    /// A branch de origem está no mesmo repositório (não é de um fork). `None` se a API não disse.
    pub same_repo: Option<bool>,
}

#[derive(Debug, Serialize, Clone)]
pub struct Repository {
    pub owner: String,
    pub name: String,
    pub private: bool,
    pub fork: bool,
    pub archived: bool,
    pub description: String,
    pub language: String,
    pub pushed_at: String,
    pub url: String,
}

fn repository(v: &Value) -> Repository {
    let text = |path: &str| v.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string();
    let flag = |key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
    Repository {
        owner: text("/owner/login"),
        name: text("/name"),
        private: flag("private"),
        fork: flag("fork"),
        archived: flag("archived"),
        description: text("/description"),
        language: text("/language"),
        pushed_at: text("/pushed_at"),
        url: text("/html_url"),
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PullFile {
    pub filename: String,
    pub previous_filename: Option<String>,
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
    /// Ausente em binários e em arquivos grandes demais.
    pub patch: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
pub struct WorkflowRun {
    pub id: u64,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub branch: String,
    pub event: String,
    pub url: String,
    pub created_at: String,
    pub updated_at: String,
    pub duration_secs: Option<u64>,
}

#[derive(Debug, Serialize, Clone)]
pub struct WorkflowJob {
    pub id: u64,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub url: String,
    pub failed_steps: Vec<String>,
}

#[derive(Debug, Serialize, Clone)]
pub struct Issue {
    pub number: u64,
    pub title: String,
    pub state: String,
    pub author: String,
    pub assignees: Vec<String>,
    pub labels: Vec<String>,
    pub url: String,
    pub body: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub name: String,
    pub url: String,
    pub draft: bool,
    pub prerelease: bool,
}

/// Um PR/MR que já foi mesclado, para o resumo do dia.
#[derive(Debug, Clone, PartialEq)]
pub struct MergedPull {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub at: i64,
}

fn merged_pull(v: &Value) -> Option<MergedPull> {
    Some(MergedPull {
        number: v["number"].as_u64()?,
        title: v["title"].as_str().unwrap_or_default().to_string(),
        author: v.pointer("/user/login").and_then(Value::as_str).unwrap_or_default().to_string(),
        at: v["merged_at"].as_str().and_then(parse_iso_epoch_secs)?,
    })
}

/// Quem pediu mudanças e ainda não voltou atrás: vale o último veredito de cada pessoa. Quem já
/// foi chamado para revisar de novo (`asked_again`) não conta, porque a vez é dela.
fn changes_pending(reviews: &Value, asked_again: &[String]) -> bool {
    let mut last: std::collections::HashMap<String, bool> = Default::default();
    for r in reviews.as_array().into_iter().flatten() {
        let user = r.pointer("/user/login").and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
        match r["state"].as_str() {
            Some("CHANGES_REQUESTED") => last.insert(user, true),
            Some("APPROVED" | "DISMISSED") => last.insert(user, false),
            _ => None,
        };
    }
    last.iter().any(|(user, changes)| *changes && !asked_again.iter().any(|a| a.eq_ignore_ascii_case(user)))
}

/// Converte data ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SSZ`) em segundos desde a época Unix.
pub fn parse_iso_epoch_secs(iso: &str) -> Option<i64> {
    let s = iso.trim().strip_suffix('Z')?;
    let (date, time) = s.split_once('T')?;
    let time = time.split_once('.').map_or(time, |(t, _)| t);
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    if d.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut t = time.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let min: i64 = t.next()?.parse().ok()?;
    let sec: i64 = t.next()?.parse().ok()?;
    if t.next().is_some() || !(0..=23).contains(&hour) || !(0..=59).contains(&min) || !(0..=59).contains(&sec) {
        return None;
    }
    // Conversão civil -> dias Unix (algoritmo de Howard Hinnant).
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86_400 + hour * 3_600 + min * 60 + sec)
}

fn percent_encode(s: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn check_slug(value: &str, label: &str) -> Result<(), String> {
    let valid = !value.is_empty()
        && !value.starts_with('-')
        && value != "."
        && value != ".."
        && value.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    if valid { Ok(()) } else { Err(tr!("{label} inválido: {value}", "Invalid {label}: {value}")) }
}

fn workflow_run(v: &Value) -> WorkflowRun {
    let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let status = text("status");
    let created_at = text("created_at");
    let updated_at = text("updated_at");
    let duration_secs = if status == "completed" {
        match (parse_iso_epoch_secs(&created_at), parse_iso_epoch_secs(&updated_at)) {
            (Some(start), Some(end)) if end >= start => Some((end - start) as u64),
            _ => None,
        }
    } else {
        None
    };
    WorkflowRun {
        id: v.get("id").and_then(Value::as_u64).unwrap_or_default(),
        name: text("name"),
        status,
        conclusion: v.get("conclusion").and_then(Value::as_str).map(str::to_string),
        branch: text("head_branch"),
        event: text("event"),
        url: text("html_url"),
        created_at,
        updated_at,
        duration_secs,
    }
}

fn parse_workflow_runs(value: &Value) -> Vec<WorkflowRun> {
    value
        .get("workflow_runs")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(workflow_run).collect())
        .unwrap_or_default()
}

fn workflow_job(v: &Value) -> WorkflowJob {
    let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let failed_steps = v
        .get("steps")
        .and_then(Value::as_array)
        .map(|steps| {
            steps
                .iter()
                .filter(|s| matches!(s.get("conclusion").and_then(Value::as_str), Some("failure" | "timed_out")))
                .filter_map(|s| s.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    WorkflowJob {
        id: v.get("id").and_then(Value::as_u64).unwrap_or_default(),
        name: text("name"),
        status: text("status"),
        conclusion: v.get("conclusion").and_then(Value::as_str).map(str::to_string),
        url: text("html_url"),
        failed_steps,
    }
}

fn parse_workflow_jobs(value: &Value) -> Vec<WorkflowJob> {
    value
        .get("jobs")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(workflow_job).collect())
        .unwrap_or_default()
}

fn pull(v: &Value) -> Pull {
    let text = |path: &str| v.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string();
    let number = |key: &str| v.get(key).and_then(Value::as_u64);
    let requested_reviewers = v
        .get("requested_reviewers")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|r| r.get("login").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    Pull {
        number: number("number").unwrap_or_default(),
        title: text("/title"),
        author: text("/user/login"),
        head: text("/head/ref"),
        base: text("/base/ref"),
        head_sha: text("/head/sha"),
        draft: v.get("draft").and_then(Value::as_bool).unwrap_or(false),
        state: text("/state"),
        updated_at: text("/updated_at"),
        url: text("/html_url"),
        body: text("/body"),
        additions: number("additions"),
        deletions: number("deletions"),
        changed_files: number("changed_files"),
        commits: number("commits"),
        requested_reviewers,
        same_repo: match (v.pointer("/head/repo"), v.pointer("/base/repo/full_name").and_then(Value::as_str)) {
            // Fork apagado: a branch de origem não está em lugar nenhum que dê para enviar.
            (Some(Value::Null), _) => Some(false),
            (Some(head), Some(base)) => Some(head.get("full_name").and_then(Value::as_str) == Some(base)),
            _ => None,
        },
    }
}

pub(crate) fn issue(v: &Value) -> Issue {
    let text = |path: &str| v.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string();
    let assignees = v
        .get("assignees")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|u| u.get("login").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let labels = v
        .get("labels")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|l| l.get("name").and_then(Value::as_str).or_else(|| l.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    Issue {
        number: v.get("number").and_then(Value::as_u64).unwrap_or_default(),
        title: text("/title"),
        state: text("/state"),
        author: text("/user/login"),
        assignees,
        labels,
        url: text("/html_url"),
        body: text("/body"),
        updated_at: text("/updated_at"),
    }
}

fn parse_issues(value: &Value) -> Vec<Issue> {
    value
        .as_array()
        .map(|items| items.iter().filter(|v| v.get("pull_request").is_none()).map(issue).collect())
        .unwrap_or_default()
}

fn release_info(v: &Value) -> ReleaseInfo {
    let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let flag = |key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
    ReleaseInfo {
        tag_name: text("tag_name"),
        name: text("name"),
        url: text("html_url"),
        draft: flag("draft"),
        prerelease: flag("prerelease"),
    }
}

pub struct GitHub {
    agent: ureq::Agent,
    base: String,
    token: Option<String>,
}

impl GitHub {
    pub fn new(token: Option<String>) -> Self {
        GitHub { agent: http::agent(), base: http::base("SHEEPDESK_GITHUB_API", "https://api.github.com"), token }
    }

    /// Um servidor do GitHub Enterprise. Na nuvem com domínio próprio (ghe.com), a API tem endereço à parte.
    pub fn enterprise(host: &str, token: Option<String>) -> Self {
        let default = if host.ends_with(".ghe.com") { format!("https://api.{host}") } else { format!("https://{host}/api/v3") };
        GitHub { agent: http::agent(), base: http::base("SHEEPDESK_GITHUB_API", &default), token }
    }

    fn address(&self, path: &str) -> String {
        match self.base.strip_suffix("/v3").filter(|_| path == GRAPHQL) {
            Some(api) => format!("{api}{path}"),
            None => format!("{}{path}", self.base),
        }
    }

    /// O mesmo cliente, com um prazo para cada chamada inteira.
    pub fn with_timeout(mut self, total: std::time::Duration) -> Self {
        self.agent = http::agent_with(Some(total));
        self
    }

    /// Cliente apontado para outro endereço (testes com um servidor falso).
    #[cfg(test)]
    pub fn with_base(base: &str, token: Option<String>) -> Self {
        GitHub { agent: http::agent(), base: base.trim_end_matches('/').to_string(), token }
    }

    fn auth_key(&self) -> String {
        hash_token(self.token.as_deref())
    }

    pub fn rate_limit(&self) -> Option<RateLimit> {
        RATE_LIMITS.lock().unwrap().get(&self.auth_key()).cloned()
    }

    pub(crate) fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let url = self.address(path);
        let auth = self.auth_key();
        let cached = if method == "GET" {
            ETAG_CACHE.lock().unwrap().get(&(auth.clone(), url.clone())).cloned()
        } else {
            None
        };
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(&url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(token) = &self.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        if let Some((etag, _)) = &cached {
            request = request.header("If-None-Match", etag);
        }
        let failed = |e: &dyn std::fmt::Display| tr!("Não foi possível falar com o GitHub: {e}", "Could not reach GitHub: {e}");
        let mut response = match body {
            Some(body) => {
                let request = request.header("Content-Type", "application/json").body(body.to_string()).map_err(|e| failed(&e))?;
                self.agent.run(request)
            }
            None => self.agent.run(request.body(()).map_err(|e| failed(&e))?),
        }
        .map_err(|e| failed(&e))?;
        let status = response.status().as_u16();
        let header_u32 = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<u32>().ok());
        let header_i64 = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<i64>().ok());
        let remaining = header_u32("x-ratelimit-remaining");
        let limit = header_u32("x-ratelimit-limit");
        let reset = header_i64("x-ratelimit-reset");
        if remaining.is_some() || limit.is_some() {
            RATE_LIMITS.lock().unwrap().insert(auth.clone(), RateLimit { remaining, limit, reset });
        }
        let etag = response.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string);
        let exhausted = remaining == Some(0);

        if status == 304 {
            if let Some((_, val)) = cached {
                return Ok(val);
            }
        }

        let text = response.body_mut().with_config().limit(40 * 1024 * 1024).read_to_string().map_err(|e| failed(&e))?;
        if (200..300).contains(&status) {
            let val: Value = if text.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&text).map_err(|e| failed(&e))?
            };
            if method == "GET" {
                if let Some(etag) = etag {
                    let mut cache = ETAG_CACHE.lock().unwrap();
                    if cache.len() >= 200 {
                        cache.clear();
                    }
                    cache.insert((auth, url), (etag, val.clone()));
                }
            } else if let Some(prefix) = repo_prefix(path) {
                let needle = format!("{}{prefix}", self.base);
                ETAG_CACHE.lock().unwrap().retain(|(k_auth, k_url), _| k_auth != &auth || !k_url.starts_with(&needle));
            }
            return Ok(val);
        }
        let detail = http::error_message(&text);
        Err(match status {
            401 => ts!("O GitHub recusou o token. Confira em IA e integrações.", "GitHub refused the token. Check it in AI and integrations.").into(),
            403 | 429 if exhausted => {
                let wait = reset
                    .map(|r| {
                        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
                        let mins = ((r - now).max(60) + 59) / 60;
                        tr!(" (renova em ~{mins} min)", " (resets in ~{mins} min)")
                    })
                    .unwrap_or_default();
                match self.token {
                    Some(_) => tr!("Limite de consultas do GitHub atingido{wait}. Tente mais tarde.", "GitHub request limit reached{wait}. Try again later."),
                    None => tr!("Limite de consultas sem login atingido (60/hora){wait}. Conecte o GitHub em IA e integrações.", "Request limit without a login reached (60/hour){wait}. Connect GitHub in AI and integrations."),
                }
            }
            404 => ts!("Não encontrado no GitHub. Se o repositório é privado ou de organização, confira as permissões do token ou do GitHub CLI (gh) em IA e integrações.", "Not found on GitHub. If the repository is private or belongs to an organization, check the permissions of the token or of the GitHub CLI (gh) in AI and integrations.").into(),
            _ => tr!("O GitHub respondeu {status}: {detail}", "GitHub responded {status}: {detail}"),
        })
    }

    fn call_text(&self, path: &str) -> Result<String, String> {
        let url = format!("{}{path}", self.base);
        let mut request = ureq::http::Request::builder()
            .method("GET")
            .uri(&url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(token) = &self.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let failed = |e: &dyn std::fmt::Display| tr!("Não foi possível falar com o GitHub: {e}", "Could not reach GitHub: {e}");
        let mut response = self.agent.run(request.body(()).map_err(|e| failed(&e))?).map_err(|e| failed(&e))?;
        let status = response.status().as_u16();
        let text = response
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| failed(&e))?;
        if (200..300).contains(&status) {
            return Ok(text);
        }
        let detail = http::error_message(&text);
        Err(match status {
            401 => ts!("O GitHub recusou o token. Confira em IA e integrações.", "GitHub refused the token. Check it in AI and integrations.").into(),
            403 => tr!("Permissão negada no GitHub ({detail}). Confira se o token tem escopo para Actions.", "Permission denied on GitHub ({detail}). Check that the token has the Actions scope."),
            404 | 410 => ts!("Os logs deste job expiraram ou não estão disponíveis no GitHub.", "The logs of this job expired or are not available on GitHub.").into(),
            _ => tr!("O GitHub respondeu {status}: {detail}", "GitHub responded {status}: {detail}"),
        })
    }

    /// Login da conta conectada.
    pub fn user(&self) -> Result<String, String> {
        Ok(self.call("GET", "/user", None)?["login"].as_str().unwrap_or_default().to_string())
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// Repositórios próprios, de colaboração e de organizações, os mais recentes primeiro (até 1000).
    pub fn repositories(&self) -> Result<Vec<Repository>, String> {
        let mut all = Vec::new();
        for page in 1..=10 {
            let list = self.call("GET", &format!("/user/repos?per_page=100&sort=pushed&page={page}"), None)?;
            let items = list.as_array().ok_or(ts!("Resposta inesperada do GitHub", "Unexpected response from GitHub"))?;
            all.extend(items.iter().map(repository));
            if items.len() < 100 {
                break;
            }
        }
        Ok(all)
    }

    pub fn open_pulls(&self, owner: &str, repo: &str) -> Result<Vec<Pull>, String> {
        let list = self.call("GET", &format!("/repos/{owner}/{repo}/pulls?state=open&sort=updated&direction=desc&per_page=50"), None)?;
        Ok(list.as_array().map(|a| a.iter().map(pull).collect()).unwrap_or_default())
    }

    /// PRs mesclados desde `since` (epoch), entre os 50 fechados mais recentes.
    pub fn merged_pulls(&self, owner: &str, repo: &str, since: i64) -> Result<Vec<MergedPull>, String> {
        let list = self.call("GET", &format!("/repos/{owner}/{repo}/pulls?state=closed&sort=updated&direction=desc&per_page=50"), None)?;
        Ok(list.as_array().into_iter().flatten().filter_map(merged_pull).filter(|m| m.at >= since).collect())
    }

    /// Alguém pediu mudanças neste PR e ainda não aprovou depois.
    pub fn changes_requested(&self, owner: &str, repo: &str, pull: &Pull) -> Result<bool, String> {
        let list = self.call("GET", &format!("/repos/{owner}/{repo}/pulls/{}/reviews?per_page=100", pull.number), None)?;
        Ok(changes_pending(&list, &pull.requested_reviewers))
    }

    pub fn pull(&self, owner: &str, repo: &str, number: u64) -> Result<Pull, String> {
        self.call("GET", &format!("/repos/{owner}/{repo}/pulls/{number}"), None).map(|v| pull(&v))
    }

    /// A branch padrão do repositório.
    pub fn default_branch(&self, owner: &str, repo: &str) -> Result<String, String> {
        check_slug(owner, ts!("Dono", "Owner"))?;
        check_slug(repo, ts!("Repositório", "Repository"))?;
        let value = self.call("GET", &format!("/repos/{owner}/{repo}"), None)?;
        value["default_branch"].as_str().filter(|b| !b.is_empty()).map(str::to_string).ok_or_else(|| ts!("O GitHub não informou a branch padrão", "GitHub did not report the default branch").into())
    }

    /// Arquivos alterados. A API entrega no máximo 3000, em páginas de 100.
    pub fn files(&self, owner: &str, repo: &str, number: u64) -> Result<Vec<PullFile>, String> {
        let mut all = Vec::new();
        for page in 1..=30 {
            let value = self.call("GET", &format!("/repos/{owner}/{repo}/pulls/{number}/files?per_page=100&page={page}"), None)?;
            let items: Vec<PullFile> = serde_json::from_value(value).map_err(|e| tr!("Resposta inesperada do GitHub: {e}", "Unexpected response from GitHub: {e}"))?;
            let done = items.len() < 100;
            all.extend(items);
            if done {
                break;
            }
        }
        Ok(all)
    }

    pub fn comment(&self, owner: &str, repo: &str, number: u64, body: &str) -> Result<(), String> {
        self.post_comment(owner, repo, number, body).map(|_| ())
    }

    /// Posta um comentário geral no PR e devolve o endereço dele (só se for https).
    pub fn post_comment(&self, owner: &str, repo: &str, number: u64, body: &str) -> Result<Option<String>, String> {
        self.require_token()?;
        let value = self.call("POST", &format!("/repos/{owner}/{repo}/issues/{number}/comments"), Some(&json!({ "body": body })))?;
        Ok(value["html_url"].as_str().filter(|u| u.starts_with("https://")).map(str::to_string))
    }

    pub fn set_body(&self, owner: &str, repo: &str, number: u64, body: &str) -> Result<(), String> {
        self.require_token()?;
        self.call("PATCH", &format!("/repos/{owner}/{repo}/pulls/{number}"), Some(&json!({ "body": body }))).map(|_| ())
    }

    pub fn create_pull(
        &self,
        owner: &str,
        repo: &str,
        title: &str,
        body: &str,
        head: &str,
        base: &str,
        draft: bool,
    ) -> Result<Pull, String> {
        self.require_token()?;
        let v = self.call(
            "POST",
            &format!("/repos/{owner}/{repo}/pulls"),
            Some(&json!({ "title": title, "body": body, "head": head, "base": base, "draft": draft })),
        )?;
        Ok(pull(&v))
    }

    /// Execuções recentes do GitHub Actions, opcionalmente filtradas por branch.
    pub fn workflow_runs(&self, owner: &str, repo: &str, branch: Option<&str>) -> Result<Vec<WorkflowRun>, String> {
        check_slug(owner, ts!("Dono", "Owner"))?;
        check_slug(repo, ts!("Repositório", "Repository"))?;
        let mut path = format!("/repos/{owner}/{repo}/actions/runs?per_page=15");
        if let Some(branch) = branch.map(str::trim).filter(|b| !b.is_empty()) {
            path.push_str("&branch=");
            path.push_str(&percent_encode(branch));
        }
        let value = self.call("GET", &path, None)?;
        Ok(parse_workflow_runs(&value))
    }

    /// Jobs de uma execução do GitHub Actions, incluindo passos que falharam.
    pub fn run_jobs(&self, owner: &str, repo: &str, run_id: u64) -> Result<Vec<WorkflowJob>, String> {
        check_slug(owner, ts!("Dono", "Owner"))?;
        check_slug(repo, ts!("Repositório", "Repository"))?;
        let value = self.call("GET", &format!("/repos/{owner}/{repo}/actions/runs/{run_id}/jobs?per_page=50"), None)?;
        Ok(parse_workflow_jobs(&value))
    }

    /// Log bruto de um job do GitHub Actions.
    pub fn job_log(&self, owner: &str, repo: &str, job_id: u64) -> Result<String, String> {
        check_slug(owner, ts!("Dono", "Owner"))?;
        check_slug(repo, ts!("Repositório", "Repository"))?;
        self.call_text(&format!("/repos/{owner}/{repo}/actions/jobs/{job_id}/logs"))
    }

    /// Re-executa apenas os jobs que falharam em uma execução do GitHub Actions.
    pub fn rerun_failed_jobs(&self, owner: &str, repo: &str, run_id: u64) -> Result<(), String> {
        self.require_token()?;
        check_slug(owner, ts!("Dono", "Owner"))?;
        check_slug(repo, ts!("Repositório", "Repository"))?;
        self.call("POST", &format!("/repos/{owner}/{repo}/actions/runs/{run_id}/rerun-failed-jobs"), None)?;
        Ok(())
    }

    /// Issues abertas do repositório, opcionalmente filtradas por responsável.
    pub fn open_issues(&self, owner: &str, repo: &str, assignee: Option<&str>) -> Result<Vec<Issue>, String> {
        check_slug(owner, ts!("Dono", "Owner"))?;
        check_slug(repo, ts!("Repositório", "Repository"))?;
        let mut path = format!("/repos/{owner}/{repo}/issues?state=open&sort=updated&direction=desc&per_page=50");
        if let Some(assignee) = assignee.map(str::trim).filter(|a| !a.is_empty()) {
            path.push_str("&assignee=");
            path.push_str(&percent_encode(assignee));
        }
        let value = self.call("GET", &path, None)?;
        Ok(parse_issues(&value))
    }

    /// Cria uma release no repositório do GitHub.
    pub fn create_release(
        &self,
        owner: &str,
        repo: &str,
        tag: &str,
        name: &str,
        body: &str,
        target: Option<&str>,
        draft: bool,
        prerelease: bool,
    ) -> Result<ReleaseInfo, String> {
        self.require_token()?;
        check_slug(owner, ts!("Dono", "Owner"))?;
        check_slug(repo, ts!("Repositório", "Repository"))?;
        let tag = tag.trim();
        if tag.is_empty() {
            return Err(ts!("A tag da release não pode estar vazia.", "The release tag cannot be empty.").into());
        }
        let mut payload = json!({
            "tag_name": tag,
            "name": name,
            "body": body,
            "draft": draft,
            "prerelease": prerelease,
            "generate_release_notes": false,
        });
        if let Some(t) = target.map(str::trim).filter(|t| !t.is_empty()) {
            payload["target_commitish"] = Value::String(t.to_string());
        }
        let v = self.call("POST", &format!("/repos/{owner}/{repo}/releases"), Some(&payload))?;
        Ok(release_info(&v))
    }

    pub fn create_secret_gist(&self, description: &str, filename: &str, content: &str) -> Result<GistInfo, String> {
        self.require_token()?;
        let fname = filename.trim();
        if fname.is_empty() {
            return Err(ts!("Nome do arquivo no Gist inválido.", "Invalid Gist file name.").into());
        }
        let payload = json!({
            "description": description,
            "public": false,
            "files": {
                fname: { "content": content }
            }
        });
        let v = self.call("POST", "/gists", Some(&payload))?;
        parse_gist_info(&v)
    }

    pub fn update_gist(&self, id: &str, description: &str, filename: &str, content: &str) -> Result<GistInfo, String> {
        self.require_token()?;
        let gist_id = valid_gist_id(id)?;
        let fname = filename.trim();
        if fname.is_empty() {
            return Err(ts!("Nome do arquivo no Gist inválido.", "Invalid Gist file name.").into());
        }
        let payload = json!({
            "description": description,
            "files": {
                fname: { "content": content }
            }
        });
        let v = self.call("PATCH", &format!("/gists/{gist_id}"), Some(&payload))?;
        parse_gist_info(&v)
    }

    pub fn get_gist(&self, id: &str, filename: &str) -> Result<GistContent, String> {
        self.require_token()?;
        let gist_id = valid_gist_id(id)?;
        let v = self.call("GET", &format!("/gists/{gist_id}"), None)?;
        parse_gist_content(&v, filename)
    }

    pub(crate) fn require_token(&self) -> Result<(), String> {
        match self.token {
            Some(_) => Ok(()),
            None => Err(ts!("Para publicar no PR, conecte o GitHub em IA e integrações.", "To publish to the PR, connect GitHub in AI and integrations.").into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GistInfo {
    pub id: String,
    pub url: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GistContent {
    pub info: GistInfo,
    pub content: String,
}

fn valid_gist_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    // Aceita também URL completa do gist (ex.: https://gist.github.com/user/<id>).
    let id = match trimmed.strip_prefix("https://gist.github.com/") {
        Some(path) => path.trim_end_matches('/').rsplit('/').next().unwrap_or(path),
        None => trimmed,
    };
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(ts!("ID de Gist inválido. Informe apenas o ID ou URL do Gist.", "Invalid Gist ID. Enter only the Gist ID or URL.").into());
    }
    Ok(id.to_string())
}

fn parse_gist_info(v: &Value) -> Result<GistInfo, String> {
    let id = v
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ts!("Resposta do Gist sem identificador.", "The Gist response has no identifier.").to_string())?
        .to_string();
    let url = v
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let updated_at = v
        .get("updated_at")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok(GistInfo { id, url, updated_at })
}

fn parse_gist_content(v: &Value, filename: &str) -> Result<GistContent, String> {
    let info = parse_gist_info(v)?;
    let files = v
        .get("files")
        .and_then(Value::as_object)
        .ok_or_else(|| ts!("O Gist não contém arquivos.", "The Gist contains no files.").to_string())?;
    let entry = files
        .get(filename)
        .or_else(|| files.iter().find(|(k, _)| k.ends_with(".json")).map(|(_, val)| val))
        .ok_or_else(|| tr!("Arquivo `{filename}` não encontrado neste Gist.", "File `{filename}` not found in this Gist."))?;
    let content = entry
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| ts!("Conteúdo do arquivo no Gist não disponível.", "The file content in the Gist is not available.").to_string())?
        .to_string();
    Ok(GistContent { info, content })
}

const START: &str = "<!-- sheepdesk:resumo -->";
const END: &str = "<!-- /sheepdesk:resumo -->";

/// Junta o resumo à descrição atual, trocando um resumo anterior e preservando o resto.
pub fn merge_body(current: &str, summary: &str) -> String {
    let summary = summary.replace(START, "").replace(END, "");
    let block = format!("{START}\n{}\n{END}", summary.trim());
    // O último par completo: uma marca solta ou citada pelo autor não apaga o texto dele.
    let previous = current.rmatch_indices(START).find_map(|(start, _)| {
        current[start..].find(END).map(|end| (start, start + end + END.len()))
    });
    if let Some((start, end)) = previous {
        return format!("{}{block}{}", &current[..start], &current[end..]);
    }
    let current = current.trim_end();
    if current.is_empty() { block } else { format!("{current}\n\n{block}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_enterprise_so_no_proprio_servidor() {
        let host = |t: &str| enterprise_host(t);
        assert_eq!(host(" https://GHE.empresa.com/api/v3/ ").unwrap().as_deref(), Some("ghe.empresa.com"));
        assert_eq!(host("").unwrap(), None);
        for bad in ["github.com", "http://ghe.empresa.com", "ghe.empresa.com:8443", "--hostname", "a b.com", "ghe.com;id", "ghe..com", "localhost"] {
            assert!(host(bad).is_err(), "{bad}");
        }
        let at = |url: &str| parse_remote_at(url, "ghe.empresa.com");
        for url in ["git@ghe.empresa.com:o/r.git", "https://ghe.empresa.com/o/r", "ssh://git@ghe.empresa.com/o/r.git"] {
            assert_eq!(at(url), Some(("o".into(), "r".into())), "{url}");
        }
        for url in ["git@github.com:o/r.git", "https://ghe.empresa.com.mau.com/o/r", "https://mau.com/ghe.empresa.com/o/r", "https://ghe.empresa.com@mau.com/o/r"] {
            assert_eq!(at(url), None, "{url}");
        }
        assert_eq!(parse_remote("git@ghe.empresa.com:o/r.git"), None);
        assert_eq!(GitHub::enterprise("ghe.empresa.com", None).address(GRAPHQL), "https://ghe.empresa.com/api/graphql");
        assert_eq!(GitHub::enterprise("ghe.empresa.com", None).address("/user"), "https://ghe.empresa.com/api/v3/user");
        assert_eq!(GitHub::enterprise("time.ghe.com", None).address(GRAPHQL), "https://api.time.ghe.com/graphql");
        assert_eq!(GitHub::new(None).address(GRAPHQL), "https://api.github.com/graphql");
    }

    #[test]
    fn reconhece_o_repositorio_do_remoto() {
        let expected = Some(("Ana".to_string(), "meu.app".to_string()));
        for url in [
            "https://github.com/Ana/meu.app.git",
            "https://github.com/Ana/meu.app/",
            "https://ana:segredo@github.com/Ana/meu.app",
            "git@github.com:Ana/meu.app.git",
            "ssh://git@ssh.github.com:443/Ana/meu.app.git",
        ] {
            assert_eq!(parse_remote(url), expected, "{url}");
        }
        assert_eq!(parse_remote("https://gitlab.com/a/b.git"), None);
        assert_eq!(parse_remote("https://github.com.evil.test/a/b"), None);
        assert_eq!(parse_remote("https://github.com/a/b/c"), None);
        assert_eq!(parse_remote(r"C:\repos\x.git"), None);
    }

    #[test]
    fn mudancas_pedidas_vale_o_ultimo_veredito() {
        let r = |user: &str, state: &str| serde_json::json!({ "user": { "login": user }, "state": state });
        let pending = |list: Vec<Value>, again: &[&str]| changes_pending(&Value::Array(list), &again.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(pending(vec![r("ana", "CHANGES_REQUESTED")], &[]));
        assert!(pending(vec![r("ana", "CHANGES_REQUESTED"), r("ana", "COMMENTED")], &[]), "comentar não aprova");
        assert!(!pending(vec![r("ana", "CHANGES_REQUESTED"), r("ana", "APPROVED")], &[]));
        assert!(!pending(vec![r("ana", "CHANGES_REQUESTED")], &["Ana"]), "chamada para revisar de novo: a vez é dela");
        assert!(pending(vec![r("bia", "APPROVED"), r("ana", "CHANGES_REQUESTED")], &["bia"]));
        assert!(!pending(vec![], &[]));
    }

    #[test]
    fn so_conta_como_mesclado_quem_foi_mesclado() {
        assert_eq!(merged_pull(&serde_json::json!({ "number": 3, "title": "a", "merged_at": null })), None, "fechado sem mesclar");
        let m = merged_pull(&serde_json::json!({ "number": 3, "title": "a", "user": { "login": "bia" }, "merged_at": "1970-01-02T00:00:00Z" })).unwrap();
        assert_eq!((m.number, m.author.as_str(), m.at), (3, "bia", 86400));
    }

    #[test]
    fn resumo_nao_apaga_a_descricao() {
        let first = merge_body("Texto do autor", "resumo 1");
        assert!(first.starts_with("Texto do autor\n\n<!-- sheepdesk:resumo -->"));
        let second = merge_body(&format!("{first}\n\nnota depois"), "resumo 2");
        assert!(second.contains("resumo 2") && !second.contains("resumo 1"));
        assert!(second.starts_with("Texto do autor") && second.ends_with("nota depois"));

        // Uma marca de abertura que sobrou não faz o texto do autor sumir.
        let broken = format!("{START}\nresto\n\ntexto importante");
        let once = merge_body(&broken, "resumo 1");
        let twice = merge_body(&once, "resumo 2");
        assert!(twice.contains("texto importante") && !twice.contains("resumo 1"));
    }

    #[test]
    fn interpreta_workflow_runs_e_duracao() {
        assert_eq!(parse_iso_epoch_secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso_epoch_secs("2024-02-29T12:30:45Z"), Some(1709209845));
        assert_eq!(parse_iso_epoch_secs("invalido"), None);
        assert_eq!(percent_encode("feat/ação 1"), "feat%2Fa%C3%A7%C3%A3o%201");

        let payload = json!({
            "workflow_runs": [
                {
                    "id": 101,
                    "name": "CI",
                    "status": "completed",
                    "conclusion": "success",
                    "head_branch": "main",
                    "event": "push",
                    "html_url": "https://github.com/org/repo/actions/runs/101",
                    "created_at": "2026-04-12T10:00:00Z",
                    "updated_at": "2026-04-12T10:02:15Z"
                },
                {
                    "id": 102,
                    "name": "Deploy",
                    "status": "in_progress",
                    "conclusion": null,
                    "head_branch": "feat/x",
                    "event": "workflow_dispatch",
                    "html_url": "https://github.com/org/repo/actions/runs/102",
                    "created_at": "2026-04-12T10:05:00Z",
                    "updated_at": "2026-04-12T10:06:00Z"
                }
            ]
        });

        let runs = parse_workflow_runs(&payload);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].id, 101);
        assert_eq!(runs[0].name, "CI");
        assert_eq!(runs[0].conclusion.as_deref(), Some("success"));
        assert_eq!(runs[0].branch, "main");
        assert_eq!(runs[0].duration_secs, Some(135));
        assert_eq!(runs[1].id, 102);
        assert_eq!(runs[1].conclusion, None);
        assert_eq!(runs[1].duration_secs, None);
    }

    #[test]
    fn interpreta_run_jobs_e_passos_que_falharam() {
        let payload = json!({
            "jobs": [
                {
                    "id": 501,
                    "name": "test-linux",
                    "status": "completed",
                    "conclusion": "failure",
                    "html_url": "https://github.com/org/repo/actions/runs/101/job/501",
                    "steps": [
                        { "name": "Checkout", "conclusion": "success" },
                        { "name": "Cargo test", "conclusion": "failure" },
                        { "name": "Upload logs", "conclusion": "skipped" },
                        { "name": "Integration", "conclusion": "timed_out" }
                    ]
                },
                {
                    "id": 502,
                    "name": "lint",
                    "status": "queued",
                    "conclusion": null,
                    "html_url": "https://github.com/org/repo/actions/runs/101/job/502"
                }
            ]
        });

        let jobs = parse_workflow_jobs(&payload);
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].id, 501);
        assert_eq!(jobs[0].conclusion.as_deref(), Some("failure"));
        assert_eq!(jobs[0].failed_steps, vec!["Cargo test", "Integration"]);
        assert_eq!(jobs[1].id, 502);
        assert_eq!(jobs[1].conclusion, None);
        assert!(jobs[1].failed_steps.is_empty());
    }

    #[test]
    fn interpreta_issues_e_filtra_prs() {
        let payload = json!([
            {
                "number": 42,
                "title": "Erro ao abrir terminal WSL",
                "state": "open",
                "user": { "login": "ana" },
                "assignees": [{ "login": "bruno" }, { "login": "carla" }],
                "labels": [{ "name": "bug" }, { "name": "wsl" }],
                "html_url": "https://github.com/org/repo/issues/42",
                "body": "Passos para reproduzir...",
                "updated_at": "2026-04-12T11:00:00Z"
            },
            {
                "number": 43,
                "title": "PR retornado pelo endpoint /issues",
                "state": "open",
                "user": { "login": "dev" },
                "assignees": [],
                "labels": [],
                "html_url": "https://github.com/org/repo/pull/43",
                "body": null,
                "updated_at": "2026-04-12T11:05:00Z",
                "pull_request": { "url": "https://api.github.com/repos/org/repo/pulls/43" }
            },
            {
                "number": 44,
                "title": "Issue sem corpo nem responsáveis",
                "state": "open",
                "user": { "login": "joao" },
                "assignees": null,
                "labels": [{ "name": "enhancement" }],
                "html_url": "https://github.com/org/repo/issues/44",
                "body": null,
                "updated_at": "2026-04-12T10:30:00Z"
            }
        ]);

        let issues = parse_issues(&payload);
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].number, 42);
        assert_eq!(issues[0].title, "Erro ao abrir terminal WSL");
        assert_eq!(issues[0].state, "open");
        assert_eq!(issues[0].author, "ana");
        assert_eq!(issues[0].assignees, vec!["bruno", "carla"]);
        assert_eq!(issues[0].labels, vec!["bug", "wsl"]);
        assert_eq!(issues[0].url, "https://github.com/org/repo/issues/42");
        assert_eq!(issues[0].body, "Passos para reproduzir...");
        assert_eq!(issues[0].updated_at, "2026-04-12T11:00:00Z");

        assert_eq!(issues[1].number, 44);
        assert!(issues[1].assignees.is_empty());
        assert_eq!(issues[1].labels, vec!["enhancement"]);
        assert_eq!(issues[1].body, "");

        let gh = GitHub::new(None);
        assert!(gh.open_issues("-evil", "repo", None).is_err());
        assert!(gh.open_issues("org", "../repo", Some("ana")).is_err());
    }

    #[test]
    fn interpreta_release_do_github_e_valida_entradas() {
        let payload = json!({
            "id": 1,
            "tag_name": "v1.2.0",
            "name": "Versão 1.2.0",
            "html_url": "https://github.com/org/repo/releases/tag/v1.2.0",
            "draft": false,
            "prerelease": true,
            "body": "Notas da versão"
        });

        let rel = release_info(&payload);
        assert_eq!(
            rel,
            ReleaseInfo {
                tag_name: "v1.2.0".into(),
                name: "Versão 1.2.0".into(),
                url: "https://github.com/org/repo/releases/tag/v1.2.0".into(),
                draft: false,
                prerelease: true,
            }
        );

        let draft_payload = json!({
            "tag_name": "v1.3.0-rc1",
            "name": null,
            "html_url": "https://github.com/org/repo/releases/tag/v1.3.0-rc1",
            "draft": true
        });
        let draft_rel = release_info(&draft_payload);
        assert_eq!(draft_rel.tag_name, "v1.3.0-rc1");
        assert_eq!(draft_rel.name, "");
        assert!(draft_rel.draft);
        assert!(!draft_rel.prerelease);

        let sem_token = GitHub::new(None);
        assert!(sem_token.create_release("org", "repo", "v1.0.0", "v1.0.0", "", None, false, false).is_err());

        let com_token = GitHub::new(Some("tok".into()));
        assert!(com_token.create_release("-evil", "repo", "v1.0.0", "v1.0.0", "", None, false, false).is_err());
        assert!(com_token.create_release("org", "../repo", "v1.0.0", "v1.0.0", "", None, false, false).is_err());
        assert!(com_token.create_release("org", "repo", "   ", "v1.0.0", "", None, false, false).is_err());
    }

    #[test]
    fn valida_id_e_interpreta_gist() {
        assert_eq!(valid_gist_id("abc123def").unwrap(), "abc123def");
        assert_eq!(valid_gist_id("https://gist.github.com/user/deadbeef99").unwrap(), "deadbeef99");
        assert!(valid_gist_id("../evil").is_err());
        assert!(valid_gist_id("  ").is_err());

        let payload = json!({
            "id": "deadbeef99",
            "html_url": "https://gist.github.com/deadbeef99",
            "updated_at": "2026-12-16T18:00:00Z",
            "files": {
                "sheepdesk-config.json": {
                    "content": "{\"version\":1}"
                }
            }
        });
        let parsed = parse_gist_content(&payload, "sheepdesk-config.json").unwrap();
        assert_eq!(parsed.info.id, "deadbeef99");
        assert_eq!(parsed.content, "{\"version\":1}");
    }
}
