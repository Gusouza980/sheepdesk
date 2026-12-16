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
        "" => Err("Informe o método HTTP".into()),
        _ => Err(format!("Método HTTP não suportado: {normalized}")),
    }
}

/// Valida e normaliza uma URL HTTP/HTTPS informada pelo usuário.
pub fn valid_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Informe a URL da requisição".into());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err("A URL não pode conter espaços ou quebras de linha".into());
    }
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| "A URL deve começar com http:// ou https://".to_string())?;
    if rest.is_empty() || rest.starts_with('/') {
        return Err("Informe o host na URL".into());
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
            .map_err(|e| format!("Requisição inválida: {e}"))?;
        agent.run(req)
    } else {
        let req = request
            .body(())
            .map_err(|e| format!("Requisição inválida: {e}"))?;
        agent.run(req)
    }
    .map_err(|e| format!("Falha na requisição HTTP: {e}"))?;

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
        .map_err(|e| format!("Falha ao ler resposta HTTP: {e}"))?;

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
    let url = valid_url(url)?;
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
                return Err("Requisição não encontrada".into());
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

/// O SQLite reaproveita ids: as requisições salvas precisam sair junto com o projeto.
pub fn forget_project(db: &Connection, project_id: i64) -> Result<(), String> {
    db.execute("DELETE FROM http_requests WHERE project_id = ?1", [project_id])
        .map(|_| ())
        .map_err(err)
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
}
