//! Mini cliente HTTP local por projeto.

use crate::{blocking, App};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::State;

const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS http_requests (
        id INTEGER PRIMARY KEY,
        project_id INTEGER NOT NULL,
        name TEXT NOT NULL,
        method TEXT NOT NULL,
        url TEXT NOT NULL,
        headers TEXT NOT NULL DEFAULT '[]',
        body TEXT NOT NULL DEFAULT '',
        updated_at INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS http_vars (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        project_id INTEGER NOT NULL,
        env TEXT NOT NULL,
        key TEXT NOT NULL,
        value TEXT NOT NULL,
        secret INTEGER NOT NULL DEFAULT 0,
        UNIQUE(project_id, env, key)
    );";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HeaderPair {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedRequest {
    pub id: i64,
    pub name: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<HeaderPair>,
    pub body: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HttpResponse {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<HeaderPair>,
    pub body: String,
    pub elapsed_ms: u64,
    pub size_bytes: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HttpVar {
    pub id: i64,
    pub env: String,
    pub key: String,
    pub value: String,
    pub secret: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ParsedRequest {
    pub name: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<HeaderPair>,
    pub body: String,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Valida e normaliza o método HTTP permitido.
pub fn valid_method(method: &str) -> Result<String, String> {
    let normalized = method.trim().to_ascii_uppercase();
    match normalized.as_str() {
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS" => Ok(normalized),
        "" => Err(ts!("Informe o método HTTP", "Enter the HTTP method").into()),
        _ => Err(tr!("Método HTTP não suportado: {normalized}", "Unsupported HTTP method: {normalized}")),
    }
}

/// Valida e normaliza uma URL HTTP/HTTPS informada pelo usuário.
pub fn valid_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(ts!("Informe a URL da requisição", "Enter the request URL").into());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(ts!("A URL não pode conter espaços ou quebras de linha", "The URL cannot contain spaces or line breaks").into());
    }
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| ts!("A URL deve começar com http:// ou https://", "The URL must start with http:// or https://").to_string())?;
    if rest.is_empty() || rest.starts_with('/') {
        return Err(ts!("Informe o host na URL", "Enter the host in the URL").into());
    }
    Ok(trimmed.to_string())
}

/// Valida uma URL HTTP/HTTPS ou um template começando por `{{variavel}}`.
pub fn valid_url_template(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(ts!("Informe a URL da requisição", "Enter the request URL").into());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(ts!("A URL não pode conter espaços ou quebras de linha", "The URL cannot contain spaces or line breaks").into());
    }
    if trimmed.starts_with("{{") {
        let Some(end) = trimmed.find("}}") else {
            return Err(ts!("Placeholder de URL malformado (esperado {{variavel}})", "Malformed URL placeholder (expected {{variable}})").into());
        };
        if end == 2 {
            return Err(ts!("Placeholder de URL vazio ({{}})", "Empty URL placeholder ({{}})").into());
        }
        return Ok(trimmed.to_string());
    }
    valid_url(trimmed)
}

fn valid_var_env(env: &str) -> Result<String, String> {
    let trimmed = env.trim();
    if trimmed.is_empty() {
        return Err(ts!("Informe o ambiente da variável", "Enter the variable's environment").into());
    }
    if trimmed.chars().any(char::is_control) {
        return Err(ts!("Ambiente contém caracteres inválidos", "The environment contains invalid characters").into());
    }
    Ok(trimmed.to_string())
}

fn valid_var_key(key: &str) -> Result<String, String> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err(ts!("Informe o nome da variável", "Enter the variable name").into());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Err(
            ts!("A chave da variável deve conter apenas letras, números, '_', '-' ou '.'", "The variable key must contain only letters, numbers, '_', '-' or '.'").into(),
        );
    }
    Ok(trimmed.to_string())
}

fn agent() -> ureq::Agent {
    #[allow(deprecated)]
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(30)))
        .user_agent("SheepDesk")
        .build()
        .into()
}

fn send_with(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    headers: &[HeaderPair],
    body: &str,
) -> Result<HttpResponse, String> {
    let method = valid_method(method)?;
    let url = valid_url(url)?;

    let mut request = ureq::http::Request::builder()
        .method(method.as_str())
        .uri(&url);

    let mut has_content_type = false;
    for pair in headers {
        let key = pair.key.trim();
        if key.is_empty() {
            continue;
        }
        if key.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
        request = request.header(key, pair.value.as_str());
    }

    let start = Instant::now();
    let mut response = if !body.is_empty() {
        let trimmed_body = body.trim_start();
        if !has_content_type && (trimmed_body.starts_with('{') || trimmed_body.starts_with('[')) {
            request = request.header("Content-Type", "application/json");
        }
        let req = request
            .body(body.to_string())
            .map_err(|e| tr!("Requisição inválida: {e}", "Invalid request: {e}"))?;
        agent.run(req)
    } else {
        let req = request
            .body(())
            .map_err(|e| tr!("Requisição inválida: {e}", "Invalid request: {e}"))?;
        agent.run(req)
    }
    .map_err(|e| tr!("Falha na requisição HTTP: {e}", "HTTP request failed: {e}"))?;

    let status = response.status().as_u16();
    let status_text = response.status().canonical_reason().unwrap_or("").to_string();
    let resp_headers: Vec<HeaderPair> = response
        .headers()
        .iter()
        .map(|(k, v)| HeaderPair {
            key: k.as_str().to_string(),
            value: String::from_utf8_lossy(v.as_bytes()).into_owned(),
        })
        .collect();

    let mut raw = Vec::new();
    response
        .body_mut()
        .with_config()
        .limit((MAX_BODY_BYTES + 2) as u64)
        .reader()
        .take((MAX_BODY_BYTES + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|e| tr!("Falha ao ler resposta HTTP: {e}", "Failed to read the HTTP response: {e}"))?;

    let elapsed_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);

    let truncated = raw.len() > MAX_BODY_BYTES;
    if truncated {
        raw.truncate(MAX_BODY_BYTES);
    }
    let size_bytes = raw.len();
    let mut resp_body = String::from_utf8_lossy(&raw).into_owned();
    if !truncated {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&resp_body) {
            if let Ok(pretty) = serde_json::to_string_pretty(&json) {
                resp_body = pretty;
            }
        }
    }

    Ok(HttpResponse {
        status,
        status_text,
        headers: resp_headers,
        body: resp_body,
        elapsed_ms,
        size_bytes,
        truncated,
    })
}

/// Executa uma requisição HTTP única usando o agente configurado.
pub fn send(
    method: &str,
    url: &str,
    headers: &[HeaderPair],
    body: &str,
) -> Result<HttpResponse, String> {
    send_with(&agent(), method, url, headers, body)
}

fn map_row(r: &rusqlite::Row) -> rusqlite::Result<SavedRequest> {
    let headers_json: String = r.get(4)?;
    let headers = serde_json::from_str(&headers_json).unwrap_or_default();
    Ok(SavedRequest {
        id: r.get(0)?,
        name: r.get(1)?,
        method: r.get(2)?,
        url: r.get(3)?,
        headers,
        body: r.get(5)?,
        updated_at: r.get(6)?,
    })
}

pub fn list(db: &Connection, project_id: i64) -> Result<Vec<SavedRequest>, String> {
    let mut stmt = db
        .prepare(
            "SELECT id, name, method, url, headers, body, updated_at
             FROM http_requests
             WHERE project_id = ?1
             ORDER BY updated_at DESC, id DESC",
        )
        .map_err(err)?;
    let rows = stmt.query_map([project_id], map_row).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

#[allow(clippy::too_many_arguments)]
pub fn save(
    db: &Connection,
    id: Option<i64>,
    project_id: i64,
    name: &str,
    method: &str,
    url: &str,
    headers: &[HeaderPair],
    body: &str,
) -> Result<Vec<SavedRequest>, String> {
    let method = valid_method(method)?;
    let url = valid_url_template(url)?;
    let name = if name.trim().is_empty() {
        format!("{method} {url}")
    } else {
        name.trim().to_string()
    };
    let headers_json = serde_json::to_string(headers).map_err(|e| e.to_string())?;
    let updated_at = now_unix();

    match id {
        Some(id) => {
            let changed = db
                .execute(
                    "UPDATE http_requests
                     SET project_id = ?2, name = ?3, method = ?4, url = ?5, headers = ?6, body = ?7, updated_at = ?8
                     WHERE id = ?1",
                    params![id, project_id, name, method, url, headers_json, body, updated_at],
                )
                .map_err(err)?;
            if changed == 0 {
                return Err(ts!("Requisição não encontrada", "Request not found").into());
            }
        }
        None => {
            db.execute(
                "INSERT INTO http_requests (project_id, name, method, url, headers, body, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![project_id, name, method, url, headers_json, body, updated_at],
            )
            .map_err(err)?;
        }
    }
    list(db, project_id)
}

pub fn delete(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM http_requests WHERE id = ?1", [id])
        .map(|_| ())
        .map_err(err)
}

/// O SQLite reaproveita ids: requisições e variáveis salvas precisam sair junto com o projeto.
pub fn forget_project(db: &Connection, project_id: i64) -> Result<(), String> {
    db.execute("DELETE FROM http_requests WHERE project_id = ?1", [project_id])
        .map_err(err)?;
    db.execute("DELETE FROM http_vars WHERE project_id = ?1", [project_id])
        .map_err(err)?;
    Ok(())
}

fn map_var_row(r: &rusqlite::Row) -> rusqlite::Result<HttpVar> {
    Ok(HttpVar {
        id: r.get(0)?,
        env: r.get(1)?,
        key: r.get(2)?,
        value: r.get(3)?,
        secret: r.get::<_, i64>(4)? != 0,
    })
}

pub fn list_vars(db: &Connection, project_id: i64) -> Result<Vec<HttpVar>, String> {
    let mut stmt = db
        .prepare(
            "SELECT id, env, key, value, secret
             FROM http_vars
             WHERE project_id = ?1
             ORDER BY env ASC, key ASC, id ASC",
        )
        .map_err(err)?;
    let rows = stmt.query_map([project_id], map_var_row).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn save_var(
    db: &Connection,
    project_id: i64,
    env: &str,
    key: &str,
    value: &str,
    secret: bool,
) -> Result<Vec<HttpVar>, String> {
    let env = valid_var_env(env)?;
    let key = valid_var_key(key)?;
    db.execute(
        "INSERT INTO http_vars (project_id, env, key, value, secret)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(project_id, env, key) DO UPDATE SET
             value = excluded.value,
             secret = excluded.secret",
        params![project_id, env, key, value, i64::from(secret)],
    )
    .map_err(err)?;
    list_vars(db, project_id)
}

pub fn delete_var(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM http_vars WHERE id = ?1", [id])
        .map(|_| ())
        .map_err(err)
}

pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn tokenize_shell(raw: &str) -> Result<Vec<String>, String> {
    let chars: Vec<char> = raw.chars().collect();
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];

        if ch == '\\' {
            if i + 1 < chars.len() && chars[i + 1] == '\n' {
                i += 2;
                continue;
            }
            if i + 2 < chars.len() && chars[i + 1] == '\r' && chars[i + 2] == '\n' {
                i += 3;
                continue;
            }
            in_token = true;
            if i + 1 < chars.len() {
                current.push(chars[i + 1]);
                i += 2;
            } else {
                current.push('\\');
                i += 1;
            }
            continue;
        }

        if ch.is_whitespace() {
            if in_token {
                tokens.push(std::mem::take(&mut current));
                in_token = false;
            }
            i += 1;
            continue;
        }

        // ANSI-C quoting: $'...'
        if ch == '$' && i + 1 < chars.len() && chars[i + 1] == '\'' {
            in_token = true;
            i += 2;
            loop {
                if i >= chars.len() {
                    return Err(ts!("Aspas simples ($'...') não fechadas no comando cURL", "Unclosed single quotes ($'...') in the cURL command").into());
                }
                if chars[i] == '\'' {
                    i += 1;
                    break;
                }
                if chars[i] == '\\' && i + 1 < chars.len() {
                    let esc = chars[i + 1];
                    match esc {
                        'n' => current.push('\n'),
                        'r' => current.push('\r'),
                        't' => current.push('\t'),
                        '\\' => current.push('\\'),
                        '\'' => current.push('\''),
                        '"' => current.push('"'),
                        '0' => current.push('\0'),
                        'x' => {
                            let mut hex = String::new();
                            let mut j = i + 2;
                            while j < chars.len() && hex.len() < 2 && chars[j].is_ascii_hexdigit() {
                                hex.push(chars[j]);
                                j += 1;
                            }
                            if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                                current.push(byte as char);
                                i = j;
                                continue;
                            }
                            current.push('x');
                        }
                        other => current.push(other),
                    }
                    i += 2;
                } else {
                    current.push(chars[i]);
                    i += 1;
                }
            }
            continue;
        }

        if ch == '\'' {
            in_token = true;
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                current.push(chars[i]);
                i += 1;
            }
            if i >= chars.len() {
                return Err(ts!("Aspas simples não fechadas no comando cURL", "Unclosed single quotes in the cURL command").into());
            }
            i += 1;
            continue;
        }

        if ch == '"' {
            in_token = true;
            i += 1;
            loop {
                if i >= chars.len() {
                    return Err(ts!("Aspas duplas não fechadas no comando cURL", "Unclosed double quotes in the cURL command").into());
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                if chars[i] == '\\' && i + 1 < chars.len() {
                    let next = chars[i + 1];
                    if next == '\n' {
                        i += 2;
                        continue;
                    }
                    if next == '\r' && i + 2 < chars.len() && chars[i + 2] == '\n' {
                        i += 3;
                        continue;
                    }
                    match next {
                        '"' | '\\' | '$' | '`' => {
                            current.push(next);
                            i += 2;
                        }
                        other => {
                            current.push('\\');
                            current.push(other);
                            i += 2;
                        }
                    }
                } else {
                    current.push(chars[i]);
                    i += 1;
                }
            }
            continue;
        }

        in_token = true;
        current.push(ch);
        i += 1;
    }

    if in_token {
        tokens.push(current);
    }
    Ok(tokens)
}

fn next_flag_value(flag: &str, inline: Option<&str>, tokens: &[String], idx: &mut usize) -> Result<String, String> {
    if let Some(v) = inline {
        return Ok(v.to_string());
    }
    if *idx + 1 < tokens.len() {
        *idx += 1;
        return Ok(tokens[*idx].clone());
    }
    Err(tr!("A opção {flag} requer um argumento", "The option {flag} requires an argument"))
}

/// Faz o parsing de um comando cURL para `ParsedRequest`.
pub fn parse_curl(raw: &str) -> Result<ParsedRequest, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ts!("Informe um comando cURL", "Enter a cURL command").into());
    }

    let mut tokens = tokenize_shell(trimmed)?;
    if tokens
        .first()
        .is_some_and(|t| t.eq_ignore_ascii_case("curl") || t.eq_ignore_ascii_case("curl.exe"))
    {
        tokens.remove(0);
    }
    if tokens.is_empty() {
        return Err(ts!("Comando cURL sem parâmetros", "cURL command without parameters").into());
    }

    let mut explicit_method: Option<String> = None;
    let mut force_get = false;
    let mut has_data = false;
    let mut headers: Vec<HeaderPair> = Vec::new();
    let mut body = String::new();
    let mut url: Option<String> = None;
    let mut after_double_dash = false;

    let mut i = 0;
    while i < tokens.len() {
        let tok = &tokens[i];
        if after_double_dash {
            if url.is_none() {
                url = Some(tok.clone());
            }
            i += 1;
            continue;
        }
        if tok == "--" {
            after_double_dash = true;
            i += 1;
            continue;
        }

        let (flag, inline_val) = if tok.starts_with("--") {
            match tok.split_once('=') {
                Some((f, v)) => (f, Some(v)),
                None => (tok.as_str(), None),
            }
        } else if tok.starts_with('-') && tok.len() > 2 {
            // Forma curta compacta: -XPOST, -H..., -d..., -u..., -A...
            let prefix = &tok[..2];
            if matches!(prefix, "-X" | "-H" | "-d" | "-u" | "-A") {
                (prefix, Some(&tok[2..]))
            } else {
                (tok.as_str(), None)
            }
        } else {
            (tok.as_str(), None)
        };

        match flag {
            "-X" | "--request" => {
                let val = next_flag_value(flag, inline_val, &tokens, &mut i)?;
                explicit_method = Some(val);
            }
            "-H" | "--header" => {
                let val = next_flag_value(flag, inline_val, &tokens, &mut i)?;
                if let Some((k, v)) = val.split_once(':') {
                    let key = k.trim();
                    if !key.is_empty() {
                        headers.push(HeaderPair {
                            key: key.to_string(),
                            value: v.trim().to_string(),
                        });
                    }
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-urlencode" => {
                let val = next_flag_value(flag, inline_val, &tokens, &mut i)?;
                has_data = true;
                if !body.is_empty() {
                    body.push('&');
                }
                body.push_str(&val);
            }
            "-G" | "--get" => {
                force_get = true;
            }
            "-u" | "--user" => {
                let val = next_flag_value(flag, inline_val, &tokens, &mut i)?;
                let encoded = base64_encode(val.as_bytes());
                headers.push(HeaderPair {
                    key: "Authorization".into(),
                    value: format!("Basic {encoded}"),
                });
            }
            "-A" | "--user-agent" => {
                let val = next_flag_value(flag, inline_val, &tokens, &mut i)?;
                headers.push(HeaderPair {
                    key: "User-Agent".into(),
                    value: val,
                });
            }
            "--url" => {
                let val = next_flag_value(flag, inline_val, &tokens, &mut i)?;
                url = Some(val);
            }
            // Flags conhecidas sem argumento.
            "-s" | "--silent" | "-S" | "--show-error" | "-i" | "--include" | "-L"
            | "--location" | "--compressed" | "-k" | "--insecure" | "-v" | "--verbose"
            | "-f" | "--fail" | "--fail-with-body" | "-I" | "--head" | "-N"
            | "--no-buffer" | "-g" | "--globoff" | "--http1.1" | "--http2" | "-4" | "-6"
            | "--tr-encoding" | "--location-trusted" => {}
            // Flags conhecidas que consomem um argumento, para não confundir com a URL.
            "--connect-timeout" | "--max-time" | "-m" | "--retry" | "--retry-delay"
            | "--retry-max-time" | "-o" | "--output" | "-x" | "--proxy" | "-U"
            | "--proxy-user" | "-b" | "--cookie" | "-c" | "--cookie-jar" | "-e"
            | "--referer" | "--resolve" | "--cacert" | "--cert" | "--key"
            | "--interface" | "--limit-rate" | "-w" | "--write-out" | "-F" | "--form" => {
                let _ = next_flag_value(flag, inline_val, &tokens, &mut i)?;
            }
            other if other.starts_with('-') => {}
            _ => {
                if url.is_none() {
                    url = Some(tok.clone());
                }
            }
        }
        i += 1;
    }

    let raw_url = url.ok_or_else(|| ts!("Nenhuma URL encontrada no comando cURL", "No URL found in the cURL command").to_string())?;
    let url = valid_url_template(&raw_url)?;

    let method = if let Some(m) = explicit_method {
        valid_method(&m)?
    } else if force_get {
        "GET".to_string()
    } else if has_data {
        "POST".to_string()
    } else {
        "GET".to_string()
    };

    Ok(ParsedRequest {
        name: format!("{method} {url}"),
        method,
        url,
        headers,
        body,
    })
}

const MAX_OPENAPI_ENDPOINTS: usize = 150;

fn resolve_json_ref<'a>(
    doc: &'a serde_json::Value,
    val: &'a serde_json::Value,
    depth: u8,
) -> &'a serde_json::Value {
    if depth == 0 {
        return val;
    }
    if let Some(reference) = val.get("$ref").and_then(|v| v.as_str()) {
        if let Some(pointer) = reference.strip_prefix('#') {
            if let Some(target) = doc.pointer(pointer) {
                return resolve_json_ref(doc, target, depth - 1);
            }
        }
    }
    val
}

fn synthetic_json_from_schema(
    doc: &serde_json::Value,
    schema: &serde_json::Value,
    depth: u8,
) -> serde_json::Value {
    if depth == 0 {
        return serde_json::Value::Null;
    }
    let schema = resolve_json_ref(doc, schema, 6);

    if let Some(ex) = schema.get("example") {
        return ex.clone();
    }
    if let Some(def) = schema.get("default") {
        return def.clone();
    }
    if let Some(first_enum) = schema
        .get("enum")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
    {
        return first_enum.clone();
    }
    if let Some(all_of) = schema.get("allOf").and_then(|v| v.as_array()) {
        let mut merged = serde_json::Map::new();
        for part in all_of {
            if let serde_json::Value::Object(obj) =
                synthetic_json_from_schema(doc, part, depth - 1)
            {
                for (k, v) in obj {
                    merged.insert(k, v);
                }
            }
        }
        if !merged.is_empty() {
            return serde_json::Value::Object(merged);
        }
    }

    let schema_type = schema.get("type").and_then(|v| v.as_str());
    if schema_type == Some("object") || (schema_type.is_none() && schema.get("properties").is_some()) {
        let mut map = serde_json::Map::new();
        if let Some(props) = schema.get("properties").and_then(|v| v.as_object()) {
            for (k, prop_schema) in props {
                map.insert(
                    k.clone(),
                    synthetic_json_from_schema(doc, prop_schema, depth - 1),
                );
            }
        }
        return serde_json::Value::Object(map);
    }

    match schema_type {
        Some("array") => {
            if let Some(items) = schema.get("items") {
                serde_json::Value::Array(vec![synthetic_json_from_schema(doc, items, depth - 1)])
            } else {
                serde_json::Value::Array(Vec::new())
            }
        }
        Some("integer") => serde_json::Value::Number(0.into()),
        Some("number") => serde_json::json!(0.0),
        Some("boolean") => serde_json::Value::Bool(false),
        Some("string") => {
            let sample = match schema.get("format").and_then(|v| v.as_str()) {
                Some("email") => "user@example.com",
                Some("uuid") => "00000000-0000-0000-0000-000000000000",
                Some("date-time") => "2026-01-01T00:00:00Z",
                Some("date") => "2026-01-01",
                _ => "",
            };
            serde_json::Value::String(sample.into())
        }
        _ => serde_json::Value::Object(serde_json::Map::new()),
    }
}

fn extract_openapi_base_url(doc: &serde_json::Value) -> String {
    if let Some(server_url) = doc
        .get("servers")
        .and_then(|s| s.as_array())
        .and_then(|arr| arr.first())
        .and_then(|s| s.get("url"))
        .and_then(|u| u.as_str())
    {
        let trimmed = server_url.trim().trim_end_matches('/');
        if trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("{{")
        {
            return trimmed.to_string();
        }
        if trimmed.starts_with('/') {
            return format!("{{{{base_url}}}}{trimmed}");
        }
        if !trimmed.is_empty() {
            return format!("https://{trimmed}");
        }
    }

    let host = doc
        .get("host")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let base_path = doc
        .get("basePath")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .trim_end_matches('/');
    let scheme = doc
        .get("schemes")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
        .unwrap_or("https");

    if !host.is_empty() {
        let base_path = if base_path.is_empty() || base_path.starts_with('/') {
            base_path.to_string()
        } else {
            format!("/{base_path}")
        };
        format!("{scheme}://{host}{base_path}")
    } else if !base_path.is_empty() {
        let base_path = if base_path.starts_with('/') {
            base_path.to_string()
        } else {
            format!("/{base_path}")
        };
        format!("{{{{base_url}}}}{base_path}")
    } else {
        "{{base_url}}".to_string()
    }
}

fn extract_json_body(doc: &serde_json::Value, op: &serde_json::Value) -> Option<String> {
    // OpenAPI 3.x requestBody
    if let Some(rb) = op.get("requestBody") {
        let rb = resolve_json_ref(doc, rb, 4);
        if let Some(content) = rb.get("content").and_then(|v| v.as_object()) {
            let media = content.get("application/json").or_else(|| {
                content
                    .iter()
                    .find(|(k, _)| k.to_ascii_lowercase().contains("json"))
                    .map(|(_, v)| v)
            });
            if let Some(media) = media {
                let sample = media
                    .get("example")
                    .cloned()
                    .or_else(|| {
                        media
                            .get("examples")
                            .and_then(|v| v.as_object())
                            .and_then(|m| m.values().next())
                            .and_then(|ex| resolve_json_ref(doc, ex, 4).get("value"))
                            .cloned()
                    })
                    .or_else(|| {
                        media
                            .get("schema")
                            .map(|s| synthetic_json_from_schema(doc, s, 5))
                    });
                if let Some(val) = sample {
                    return serde_json::to_string_pretty(&val).ok();
                }
            }
        }
    }

    // Swagger 2.0 parameter in: body
    if let Some(params_arr) = op.get("parameters").and_then(|v| v.as_array()) {
        for p in params_arr {
            let p = resolve_json_ref(doc, p, 4);
            if p.get("in").and_then(|v| v.as_str()) == Some("body") {
                let sample = p
                    .get("example")
                    .cloned()
                    .or_else(|| {
                        p.get("schema")
                            .map(|s| synthetic_json_from_schema(doc, s, 5))
                    });
                if let Some(val) = sample {
                    return serde_json::to_string_pretty(&val).ok();
                }
            }
        }
    }

    None
}

/// Importa endpoints de uma especificação OpenAPI 3.x ou Swagger 2.0 em JSON (máx. 150).
pub fn parse_openapi_json(raw: &str) -> Result<Vec<ParsedRequest>, String> {
    let doc: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| tr!("JSON OpenAPI/Swagger inválido: {e}", "Invalid OpenAPI/Swagger JSON: {e}"))?;
    let paths = doc
        .get("paths")
        .and_then(|v| v.as_object())
        .ok_or_else(|| ts!("Especificação OpenAPI/Swagger inválida: campo 'paths' ausente", "Invalid OpenAPI/Swagger specification: the 'paths' field is missing").to_string())?;

    let base_url = extract_openapi_base_url(&doc);
    let methods = ["get", "post", "put", "patch", "delete", "head", "options"];
    let mut out = Vec::new();

    'outer: for (path_key, path_item) in paths {
        let Some(path_obj) = path_item.as_object() else {
            continue;
        };
        let path_clean = if path_key.starts_with('/') {
            path_key.clone()
        } else {
            format!("/{path_key}")
        };
        let full_url = format!("{base_url}{path_clean}");

        for m in methods {
            let Some(op) = path_obj.get(m) else {
                continue;
            };
            let method = m.to_ascii_uppercase();
            let name = op
                .get("summary")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    op.get("operationId")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
                .map(str::to_string)
                .unwrap_or_else(|| format!("{method} {path_clean}"));

            let mut headers = Vec::new();
            let body = if let Some(json_body) = extract_json_body(&doc, op) {
                headers.push(HeaderPair {
                    key: "Content-Type".into(),
                    value: "application/json".into(),
                });
                json_body
            } else {
                String::new()
            };

            let url = valid_url_template(&full_url)?;
            out.push(ParsedRequest {
                name,
                method,
                url,
                headers,
                body,
            });
            if out.len() >= MAX_OPENAPI_ENDPOINTS {
                break 'outer;
            }
        }
    }

    Ok(out)
}

#[tauri::command]
pub async fn http_send(
    app: State<'_, App>,
    method: String,
    url: String,
    headers: Vec<HeaderPair>,
    body: String,
) -> Result<HttpResponse, String> {
    blocking(app, move |_| send(&method, &url, &headers, &body)).await
}

#[tauri::command]
pub async fn http_list(app: State<'_, App>, project_id: i64) -> Result<Vec<SavedRequest>, String> {
    blocking(app, move |a| list(&a.db.lock().unwrap(), project_id)).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn http_save(
    app: State<'_, App>,
    id: Option<i64>,
    project_id: i64,
    name: String,
    method: String,
    url: String,
    headers: Vec<HeaderPair>,
    body: String,
) -> Result<Vec<SavedRequest>, String> {
    blocking(app, move |a| {
        save(&a.db.lock().unwrap(), id, project_id, &name, &method, &url, &headers, &body)
    })
    .await
}

#[tauri::command]
pub async fn http_delete(app: State<'_, App>, id: i64) -> Result<(), String> {
    blocking(app, move |a| delete(&a.db.lock().unwrap(), id)).await
}

#[tauri::command]
pub async fn http_list_vars(
    app: State<'_, App>,
    project_id: i64,
) -> Result<Vec<HttpVar>, String> {
    blocking(app, move |a| list_vars(&a.db.lock().unwrap(), project_id)).await
}

#[tauri::command]
pub async fn http_save_var(
    app: State<'_, App>,
    project_id: i64,
    env: String,
    key: String,
    value: String,
    secret: bool,
) -> Result<Vec<HttpVar>, String> {
    blocking(app, move |a| {
        save_var(&a.db.lock().unwrap(), project_id, &env, &key, &value, secret)
    })
    .await
}

#[tauri::command]
pub async fn http_delete_var(app: State<'_, App>, id: i64) -> Result<(), String> {
    blocking(app, move |a| delete_var(&a.db.lock().unwrap(), id)).await
}

#[tauri::command]
pub async fn http_parse_curl(raw: String) -> Result<ParsedRequest, String> {
    parse_curl(&raw)
}

#[tauri::command]
pub async fn http_import_openapi(
    app: State<'_, App>,
    source: String,
) -> Result<Vec<ParsedRequest>, String> {
    blocking(app, move |_| {
        let trimmed = source.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            let url = valid_url(trimmed)?;
            let req = ureq::http::Request::builder()
                .method("GET")
                .uri(&url)
                .body(())
                .map_err(|e| tr!("URL OpenAPI inválida: {e}", "Invalid OpenAPI URL: {e}"))?;
            let mut resp = agent()
                .run(req)
                .map_err(|e| tr!("Falha ao baixar OpenAPI: {e}", "Failed to download OpenAPI: {e}"))?;
            let status = resp.status();
            if !status.is_success() {
                return Err(tr!("Falha ao baixar OpenAPI (HTTP {})", "Failed to download OpenAPI (HTTP {})", status.as_u16()));
            }
            const MAX_OPENAPI_BYTES: usize = 4 * 1024 * 1024;
            let mut raw = Vec::new();
            resp.body_mut()
                .with_config()
                .limit((MAX_OPENAPI_BYTES + 2) as u64)
                .reader()
                .take((MAX_OPENAPI_BYTES + 1) as u64)
                .read_to_end(&mut raw)
                .map_err(|e| tr!("Falha ao ler OpenAPI: {e}", "Failed to read OpenAPI: {e}"))?;
            if raw.len() > MAX_OPENAPI_BYTES {
                return Err(ts!("Arquivo OpenAPI excede o limite de 4 MB", "The OpenAPI file exceeds the 4 MB limit").into());
            }
            let text = String::from_utf8(raw)
                .map_err(|_| ts!("Resposta OpenAPI não está em UTF-8 válido", "The OpenAPI response is not valid UTF-8").to_string())?;
            parse_openapi_json(&text)
        } else {
            parse_openapi_json(trimmed)
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn valida_metodos_e_urls() {
        for m in ["get", " POST ", "Put", "patch", "DELETE", "head", "options"] {
            assert!(valid_method(m).is_ok());
        }
        assert_eq!(valid_method(" post ").unwrap(), "POST");
        assert!(valid_method("").is_err());
        assert!(valid_method("TRACE").is_err());
        assert!(valid_method("CONNECT").is_err());

        assert_eq!(
            valid_url("  https://localhost:8080/api/v1  ").unwrap(),
            "https://localhost:8080/api/v1"
        );
        assert_eq!(
            valid_url("http://127.0.0.1:3000").unwrap(),
            "http://127.0.0.1:3000"
        );
        assert!(valid_url("").is_err());
        assert!(valid_url("   ").is_err());
        assert!(valid_url("ftp://example.com").is_err());
        assert!(valid_url("localhost:8080").is_err());
        assert!(valid_url("http://").is_err());
        assert!(valid_url("http:///api").is_err());
        assert!(valid_url("https://example.com/a b").is_err());
        assert!(valid_url("https://example.com\n/api").is_err());
    }

    #[test]
    fn crud_e_forget_project_em_memoria() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();

        assert!(save(&db, None, 1, "Inválido", "FOO", "http://localhost:8080", &[], "").is_err());
        assert!(save(&db, None, 1, "Inválido", "GET", "ftp://localhost", &[], "").is_err());

        let headers = vec![HeaderPair {
            key: "Authorization".into(),
            value: "Bearer token".into(),
        }];
        let p1 = save(
            &db,
            None,
            1,
            "  ",
            "post",
            "  http://localhost:8080/users ",
            &headers,
            r#"{"name":"Ana"}"#,
        )
        .unwrap();
        assert_eq!(p1.len(), 1);
        assert_eq!(p1[0].name, "POST http://localhost:8080/users");
        assert_eq!(p1[0].method, "POST");
        assert_eq!(p1[0].url, "http://localhost:8080/users");
        assert_eq!(p1[0].headers, headers);
        assert_eq!(p1[0].body, r#"{"name":"Ana"}"#);
        assert!(p1[0].updated_at > 0);

        let id1 = p1[0].id;
        let updated = save(
            &db,
            Some(id1),
            1,
            "Criar Usuário",
            "PUT",
            "https://localhost:8443/users/1",
            &[],
            r#"{"name":"Bia"}"#,
        )
        .unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].id, id1);
        assert_eq!(updated[0].name, "Criar Usuário");
        assert_eq!(updated[0].method, "PUT");
        assert_eq!(updated[0].url, "https://localhost:8443/users/1");
        assert!(updated[0].headers.is_empty());

        // Atualizar id inexistente falha claramente.
        assert!(save(&db, Some(9999), 1, "X", "GET", "http://localhost/x", &[], "").is_err());

        save(&db, None, 2, "Listar", "GET", "http://localhost:9000/items", &[], "").unwrap();
        assert_eq!(list(&db, 1).unwrap().len(), 1);
        assert_eq!(list(&db, 2).unwrap().len(), 1);

        delete(&db, id1).unwrap();
        assert!(list(&db, 1).unwrap().is_empty());
        assert_eq!(list(&db, 2).unwrap().len(), 1);

        forget_project(&db, 2).unwrap();
        assert!(list(&db, 2).unwrap().is_empty());
    }

    #[test]
    fn envia_requisicao_local_e_formata_json() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut req_bytes = Vec::new();
            let mut buf = [0u8; 2048];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        req_bytes.extend_from_slice(&buf[..n]);
                        if req_bytes.windows(b"{\"ping\":true}".len()).any(|w| w == b"{\"ping\":true}") {
                            break;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => break,
                    Err(e) => panic!("erro lendo requisição de teste: {e}"),
                }
            }
            let req_raw = String::from_utf8_lossy(&req_bytes).to_string();
            assert!(req_raw.starts_with("POST /echo HTTP/1.1\r\n"));
            let req_lower = req_raw.to_ascii_lowercase();
            assert!(req_lower.contains("x-custom: 42\r\n"));
            assert!(req_lower.contains("content-type: application/json\r\n"));
            assert!(req_raw.ends_with(r#"{"ping":true}"#));

            let body = r#"{"ok":true,"items":[1,2]}"#;
            let resp = format!(
                "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nX-Server: sheepdesk-test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).unwrap();
        });

        let resp = send(
            "post",
            &format!("http://{addr}/echo"),
            &[
                HeaderPair {
                    key: "X-Custom".into(),
                    value: "42".into(),
                },
                HeaderPair {
                    key: "  ".into(),
                    value: "ignored".into(),
                },
            ],
            r#"{"ping":true}"#,
        )
        .unwrap();

        assert_eq!(resp.status, 201);
        assert_eq!(resp.status_text, "Created");
        assert!(!resp.truncated);
        assert_eq!(resp.size_bytes, r#"{"ok":true,"items":[1,2]}"#.len());
        assert!(resp.elapsed_ms < 5000);
        assert!(resp
            .headers
            .iter()
            .any(|h| h.key.eq_ignore_ascii_case("x-server") && h.value == "sheepdesk-test"));
        assert_eq!(
            resp.body,
            serde_json::to_string_pretty(&serde_json::json!({
                "ok": true,
                "items": [1, 2]
            }))
            .unwrap()
        );

        server.join().unwrap();
    }

    #[test]
    fn trunca_resposta_acima_de_2mb() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let payload = vec![b'a'; MAX_BODY_BYTES + 128];
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            stream.write_all(header.as_bytes()).unwrap();
            stream.write_all(&payload).unwrap();
        });

        let resp = send("GET", &format!("http://{addr}/big"), &[], "").unwrap();
        assert_eq!(resp.status, 200);
        assert!(resp.truncated);
        assert_eq!(resp.size_bytes, MAX_BODY_BYTES);
        assert_eq!(resp.body.len(), MAX_BODY_BYTES);

        server.join().unwrap();
    }

    #[test]
    fn crud_http_vars_e_forget_project() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();

        assert!(save_var(&db, 1, "  ", "base_url", "http://localhost", false).is_err());
        assert!(save_var(&db, 1, "dev", "   ", "http://localhost", false).is_err());
        assert!(save_var(&db, 1, "dev", "bad key!", "123", false).is_err());

        let vars = save_var(&db, 1, " dev ", "base_url", "http://localhost:3000", false).unwrap();
        assert_eq!(vars.len(), 1);
        assert_eq!(vars[0].env, "dev");
        assert_eq!(vars[0].key, "base_url");
        assert_eq!(vars[0].value, "http://localhost:3000");
        assert!(!vars[0].secret);

        let vars = save_var(&db, 1, "dev", "api.token-1", "s3cr3t", true).unwrap();
        assert_eq!(vars.len(), 2);

        // Upsert atualiza valor e flag secret na mesma chave/ambiente.
        let vars = save_var(&db, 1, "dev", "base_url", "https://api.local", true).unwrap();
        assert_eq!(vars.len(), 2);
        let updated = vars.iter().find(|v| v.key == "base_url").unwrap();
        assert_eq!(updated.value, "https://api.local");
        assert!(updated.secret);

        // Salvar requisição com template {{base_url}} também funciona.
        let saved_reqs = save(
            &db,
            None,
            1,
            "Com variável",
            "GET",
            "{{base_url}}/users",
            &[],
            "",
        )
        .unwrap();
        assert_eq!(saved_reqs[0].url, "{{base_url}}/users");
        assert!(valid_url_template("{{}}/users").is_err());
        assert!(valid_url_template("{{base_url").is_err());

        // Outro projeto isolado.
        save_var(&db, 2, "prod", "TOKEN", "abc", true).unwrap();
        assert_eq!(list_vars(&db, 2).unwrap().len(), 1);

        delete_var(&db, updated.id).unwrap();
        assert_eq!(list_vars(&db, 1).unwrap().len(), 1);

        forget_project(&db, 1).unwrap();
        assert!(list_vars(&db, 1).unwrap().is_empty());
        assert!(list(&db, 1).unwrap().is_empty());
        assert_eq!(list_vars(&db, 2).unwrap().len(), 1);
    }

    #[test]
    fn parse_curl_post_json_multilinha_com_headers_e_basic_auth() {
        let cmd = r#"curl -s -L -X POST \
            'https://api.example.com/v1/users' \
            -H 'Content-Type: application/json' \
            -H "X-Trace: abc-123" \
            -u 'alice:secret' \
            --connect-timeout 5 \
            -d '{"name":"Ana","active":true}'"#;

        let parsed = parse_curl(cmd).unwrap();
        assert_eq!(parsed.method, "POST");
        assert_eq!(parsed.url, "https://api.example.com/v1/users");
        assert_eq!(parsed.body, r#"{"name":"Ana","active":true}"#);
        assert!(parsed
            .headers
            .iter()
            .any(|h| h.key == "Content-Type" && h.value == "application/json"));
        assert!(parsed
            .headers
            .iter()
            .any(|h| h.key == "X-Trace" && h.value == "abc-123"));
        assert!(parsed
            .headers
            .iter()
            .any(|h| h.key == "Authorization" && h.value == "Basic YWxpY2U6c2VjcmV0"));

        // Infere POST quando há -d sem -X, e suporta placeholder {{var}} na URL + $'...' + -G.
        let inferred = parse_curl(r#"curl --data-raw $'a=1\nb=2' {{base_url}}/hook"#).unwrap();
        assert_eq!(inferred.method, "POST");
        assert_eq!(inferred.url, "{{base_url}}/hook");
        assert_eq!(inferred.body, "a=1\nb=2");

        let forced_get = parse_curl("curl -G -d 'q=rust' https://example.com/search").unwrap();
        assert_eq!(forced_get.method, "GET");
        assert_eq!(forced_get.url, "https://example.com/search");
    }

    #[test]
    fn parse_openapi_3_e_swagger_2() {
        let openapi3 = r##"{
            "openapi": "3.0.3",
            "servers": [{ "url": "https://api.acme.dev/v2/" }],
            "paths": {
                "/users": {
                    "get": {
                        "summary": "Listar usuários"
                    },
                    "post": {
                        "operationId": "createUser",
                        "requestBody": {
                            "content": {
                                "application/json": {
                                    "schema": { "$ref": "#/components/schemas/NewUser" }
                                }
                            }
                        }
                    }
                }
            },
            "components": {
                "schemas": {
                    "NewUser": {
                        "type": "object",
                        "properties": {
                            "name": { "type": "string", "example": "Maria" },
                            "age": { "type": "integer" }
                        }
                    }
                }
            }
        }"##;

        let reqs3 = parse_openapi_json(openapi3).unwrap();
        assert_eq!(reqs3.len(), 2);
        assert_eq!(reqs3[0].method, "GET");
        assert_eq!(reqs3[0].name, "Listar usuários");
        assert_eq!(reqs3[0].url, "https://api.acme.dev/v2/users");
        assert!(reqs3[0].body.is_empty());

        assert_eq!(reqs3[1].method, "POST");
        assert_eq!(reqs3[1].name, "createUser");
        assert_eq!(reqs3[1].url, "https://api.acme.dev/v2/users");
        assert!(reqs3[1]
            .headers
            .iter()
            .any(|h| h.key == "Content-Type" && h.value == "application/json"));
        let body_val: serde_json::Value = serde_json::from_str(&reqs3[1].body).unwrap();
        assert_eq!(body_val["name"], "Maria");
        assert_eq!(body_val["age"], 0);

        let swagger2 = r#"{
            "swagger": "2.0",
            "host": "pet.local:8080",
            "basePath": "/api",
            "schemes": ["http"],
            "paths": {
                "/orders": {
                    "post": {
                        "summary": "Criar pedido",
                        "parameters": [
                            {
                                "in": "body",
                                "name": "body",
                                "schema": {
                                    "type": "object",
                                    "properties": {
                                        "total": { "type": "number" },
                                        "paid": { "type": "boolean" }
                                    }
                                }
                            }
                        ]
                    }
                }
            }
        }"#;

        let reqs2 = parse_openapi_json(swagger2).unwrap();
        assert_eq!(reqs2.len(), 1);
        assert_eq!(reqs2[0].method, "POST");
        assert_eq!(reqs2[0].name, "Criar pedido");
        assert_eq!(reqs2[0].url, "http://pet.local:8080/api/orders");
        assert!(reqs2[0]
            .headers
            .iter()
            .any(|h| h.key == "Content-Type" && h.value == "application/json"));
        let body2: serde_json::Value = serde_json::from_str(&reqs2[0].body).unwrap();
        assert_eq!(body2["total"], 0.0);
        assert_eq!(body2["paid"], false);
    }
}
