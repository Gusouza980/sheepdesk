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

/// Dono e nome do repositório a partir do endereço do remoto.
pub fn parse_remote(url: &str) -> Option<(String, String)> {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    let path = if let Some(rest) = url.strip_prefix("git@github.com:") {
        rest
    } else {
        let rest = url.split_once("://")?.1;
        // Pode haver usuário (e até token) antes do endereço.
        let rest = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
        let (host, path) = rest.split_once('/')?;
        let host = host.split(':').next()?;
        if !matches!(host.to_ascii_lowercase().as_str(), "github.com" | "www.github.com" | "ssh.github.com") {
            return None;
        }
        path
    };
    let (owner, name) = path.split_once('/')?;
    let valid = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && s != "..";
    (valid(owner) && valid(name)).then(|| (owner.to_string(), name.to_string()))
}

/// Token do `gh`, se ele estiver instalado e conectado.
pub fn gh_token() -> Option<String> {
    let trim = |t: String| Some(t.trim().to_string()).filter(|t| !t.is_empty());
    if let Ok(token) = Runner::Native.run(None, "gh", &["auth", "token"]) {
        return trim(token);
    }
    if cfg!(windows) {
        let distro = crate::runner::default_distro().ok()?;
        return Runner::Wsl(distro).run(None, "bash", &["-lc", "gh auth token"]).ok().and_then(trim);
    }
    None
}

/// Senha que o próprio Git já usa para o github.com. Só com a opção ligada pelo usuário.
pub fn git_token(runner: &Runner) -> Option<String> {
    let input = "protocol=https\nhost=github.com\n\n";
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

fn pull(v: &Value) -> Pull {
    let text = |path: &str| v.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string();
    let number = |key: &str| v.get(key).and_then(Value::as_u64);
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

    fn auth_key(&self) -> String {
        hash_token(self.token.as_deref())
    }

    pub fn rate_limit(&self) -> Option<RateLimit> {
        RATE_LIMITS.lock().unwrap().get(&self.auth_key()).cloned()
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let url = format!("{}{path}", self.base);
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
        let failed = |e: &dyn std::fmt::Display| format!("Não foi possível falar com o GitHub: {e}");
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
            let val: Value = serde_json::from_str(&text).map_err(|e| failed(&e))?;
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
            401 => "O GitHub recusou o token. Confira em IA e integrações.".into(),
            403 | 429 if exhausted => {
                let wait = reset
                    .map(|r| {
                        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
                        let mins = ((r - now).max(60) + 59) / 60;
                        format!(" (renova em ~{mins} min)")
                    })
                    .unwrap_or_default();
                match self.token {
                    Some(_) => format!("Limite de consultas do GitHub atingido{wait}. Tente mais tarde."),
                    None => format!("Limite de consultas sem login atingido (60/hora){wait}. Conecte o GitHub em IA e integrações."),
                }
            }
            404 => "Não encontrado no GitHub. Se o repositório é privado ou de organização, confira as permissões do token ou do GitHub CLI (gh) em IA e integrações.".into(),
            _ => format!("O GitHub respondeu {status}: {detail}"),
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
            let items = list.as_array().ok_or("Resposta inesperada do GitHub")?;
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

    pub fn pull(&self, owner: &str, repo: &str, number: u64) -> Result<Pull, String> {
        self.call("GET", &format!("/repos/{owner}/{repo}/pulls/{number}"), None).map(|v| pull(&v))
    }

    /// Arquivos alterados. A API entrega no máximo 3000, em páginas de 100.
    pub fn files(&self, owner: &str, repo: &str, number: u64) -> Result<Vec<PullFile>, String> {
        let mut all = Vec::new();
        for page in 1..=30 {
            let value = self.call("GET", &format!("/repos/{owner}/{repo}/pulls/{number}/files?per_page=100&page={page}"), None)?;
            let items: Vec<PullFile> = serde_json::from_value(value).map_err(|e| format!("Resposta inesperada do GitHub: {e}"))?;
            let done = items.len() < 100;
            all.extend(items);
            if done {
                break;
            }
        }
        Ok(all)
    }

    pub fn comment(&self, owner: &str, repo: &str, number: u64, body: &str) -> Result<(), String> {
        self.require_token()?;
        self.call("POST", &format!("/repos/{owner}/{repo}/issues/{number}/comments"), Some(&json!({ "body": body }))).map(|_| ())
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

    fn require_token(&self) -> Result<(), String> {
        match self.token {
            Some(_) => Ok(()),
            None => Err("Para publicar no PR, conecte o GitHub em IA e integrações.".into()),
        }
    }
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
        assert!(twice.contains("texto importante") && !twice.contains("resumo 1"));    }
}
