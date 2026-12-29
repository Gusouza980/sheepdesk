//! Healthchecks HTTP configuráveis por projeto.

use crate::{blocking, App};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::State;

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS healthchecks (
        id INTEGER PRIMARY KEY,
        project_id INTEGER NOT NULL,
        label TEXT NOT NULL,
        url TEXT NOT NULL,
        expected_status INTEGER NOT NULL DEFAULT 200
    );";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HealthCheck {
    pub id: i64,
    pub project_id: i64,
    pub label: String,
    pub url: String,
    pub expected_status: u16,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HealthResult {
    pub id: i64,
    pub ok: bool,
    pub status: Option<u16>,
    pub latency_ms: u64,
    pub error: Option<String>,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Valida e normaliza uma URL HTTP/HTTPS informada pelo usuário.
pub fn valid_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(ts!("Informe a URL do healthcheck", "Enter the healthcheck URL").into());
    }
    if trimmed.chars().any(char::is_whitespace) {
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

fn valid_status(status: u16) -> Result<u16, String> {
    if !(100..=599).contains(&status) {
        return Err(ts!("O status esperado deve estar entre 100 e 599", "The expected status must be between 100 and 599").into());
    }
    Ok(status)
}

fn agent() -> ureq::Agent {
    #[allow(deprecated)]
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_recv_response(Some(Duration::from_secs(4)))
        .timeout_recv_body(Some(Duration::from_secs(4)))
        .user_agent("SheepDesk")
        .build()
        .into()
}

/// O status de um endereço deste computador, sem seguir redirecionamentos nem passar por proxy. O certificado
/// de desenvolvimento costuma ser próprio, e nada é enviado: não é conferido.
pub fn local_status(url: &str) -> Result<u16, String> {
    #[allow(deprecated)]
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .disable_verification(true)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(10)))
        .user_agent("SheepDesk")
        .build()
        .into();
    agent.get(url).call().map(|r| r.status().as_u16()).map_err(|e| e.to_string())
}

fn probe_with(agent: &ureq::Agent, check: &HealthCheck) -> HealthResult {
    let url = match valid_url(&check.url) {
        Ok(u) => u,
        Err(e) => {
            return HealthResult {
                id: check.id,
                ok: false,
                status: None,
                latency_ms: 0,
                error: Some(e),
            };
        }
    };
    let start = Instant::now();
    let res = agent.get(&url).call();
    let latency_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    match res {
        Ok(resp) => {
            let code = resp.status().as_u16();
            let status = Some(code);
            HealthResult {
                id: check.id,
                ok: status == Some(check.expected_status),
                status,
                latency_ms,
                error: None,
            }
        }
        Err(e) => HealthResult {
            id: check.id,
            ok: false,
            status: None,
            latency_ms,
            error: Some(e.to_string()),
        },
    }
}

/// Executa uma verificação HTTP GET única contra o endpoint configurado.
#[cfg_attr(not(test), allow(dead_code))]
pub fn probe(check: &HealthCheck) -> HealthResult {
    probe_with(&agent(), check)
}

fn map_row(r: &rusqlite::Row) -> rusqlite::Result<HealthCheck> {
    Ok(HealthCheck {
        id: r.get(0)?,
        project_id: r.get(1)?,
        label: r.get(2)?,
        url: r.get(3)?,
        expected_status: r.get::<_, i64>(4)? as u16,
    })
}

pub fn list(db: &Connection, project_id: Option<i64>) -> Result<Vec<HealthCheck>, String> {
    match project_id {
        Some(pid) => {
            let mut stmt = db
                .prepare("SELECT id, project_id, label, url, expected_status FROM healthchecks WHERE project_id = ?1 ORDER BY id")
                .map_err(err)?;
            let rows = stmt.query_map([pid], map_row).map_err(err)?;
            rows.collect::<Result<_, _>>().map_err(err)
        }
        None => {
            let mut stmt = db
                .prepare("SELECT id, project_id, label, url, expected_status FROM healthchecks ORDER BY project_id, id")
                .map_err(err)?;
            let rows = stmt.query_map([], map_row).map_err(err)?;
            rows.collect::<Result<_, _>>().map_err(err)
        }
    }
}

pub fn save(
    db: &Connection,
    id: Option<i64>,
    project_id: i64,
    label: &str,
    url: &str,
    expected_status: u16,
) -> Result<Vec<HealthCheck>, String> {
    let url = valid_url(url)?;
    let expected_status = valid_status(expected_status)?;
    let label = if label.trim().is_empty() {
        url.clone()
    } else {
        label.trim().to_string()
    };
    match id {
        Some(id) => {
            let changed = db
                .execute(
                    "UPDATE healthchecks SET project_id = ?2, label = ?3, url = ?4, expected_status = ?5 WHERE id = ?1",
                    params![id, project_id, label, url, expected_status as i64],
                )
                .map_err(err)?;
            if changed == 0 {
                return Err(ts!("Healthcheck não encontrado", "Healthcheck not found").into());
            }
        }
        None => {
            db.execute(
                "INSERT INTO healthchecks (project_id, label, url, expected_status) VALUES (?1, ?2, ?3, ?4)",
                params![project_id, label, url, expected_status as i64],
            )
            .map_err(err)?;
        }
    }
    list(db, Some(project_id))
}

pub fn delete(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM healthchecks WHERE id = ?1", [id])
        .map(|_| ())
        .map_err(err)
}

/// O SQLite reaproveita ids: os healthchecks precisam sair junto com o projeto.
pub fn forget_project(db: &Connection, project_id: i64) -> Result<(), String> {
    db.execute("DELETE FROM healthchecks WHERE project_id = ?1", [project_id])
        .map(|_| ())
        .map_err(err)
}

#[tauri::command]
pub async fn health_list(app: State<'_, App>, project_id: Option<i64>) -> Result<Vec<HealthCheck>, String> {
    blocking(app, move |a| list(&a.db.lock().unwrap(), project_id)).await
}

#[tauri::command]
pub async fn health_save(
    app: State<'_, App>,
    id: Option<i64>,
    project_id: i64,
    label: String,
    url: String,
    expected_status: u16,
) -> Result<Vec<HealthCheck>, String> {
    blocking(app, move |a| save(&a.db.lock().unwrap(), id, project_id, &label, &url, expected_status)).await
}

#[tauri::command]
pub async fn health_delete(app: State<'_, App>, id: i64) -> Result<(), String> {
    blocking(app, move |a| delete(&a.db.lock().unwrap(), id)).await
}

#[tauri::command]
pub async fn health_check_all(app: State<'_, App>, project_id: Option<i64>) -> Result<Vec<HealthResult>, String> {
    blocking(app, move |a| {
        // Lê e solta o lock antes de iniciar qualquer chamada HTTP.
        let checks = {
            let db = a.db.lock().unwrap();
            list(&db, project_id)?
        };
        if checks.is_empty() {
            return Ok(Vec::new());
        }
        let agent = &agent();
        let results = std::thread::scope(|s| {
            let handles: Vec<_> = checks.iter().map(|c| s.spawn(move || probe_with(agent, c))).collect();
            handles
                .into_iter()
                .zip(checks.iter())
                .map(|(h, c)| {
                    h.join().unwrap_or_else(|_| HealthResult {
                        id: c.id,
                        ok: false,
                        status: None,
                        latency_ms: 0,
                        error: Some(ts!("Falha interna ao verificar URL", "Internal failure while checking the URL").into()),
                    })
                })
                .collect()
        });
        Ok(results)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn valida_urls_de_healthcheck() {
        assert_eq!(valid_url("  https://localhost:8080/health  ").unwrap(), "https://localhost:8080/health");
        assert_eq!(valid_url("http://127.0.0.1:3000").unwrap(), "http://127.0.0.1:3000");
        assert!(valid_url("").is_err());
        assert!(valid_url("   ").is_err());
        assert!(valid_url("ftp://example.com").is_err());
        assert!(valid_url("localhost:8080").is_err());
        assert!(valid_url("http://").is_err());
        assert!(valid_url("http:///health").is_err());
        assert!(valid_url("https://example.com/a b").is_err());
        assert!(valid_url("https://example.com\n/health").is_err());
    }

    #[test]
    fn crud_e_forget_project_em_memoria() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();

        assert!(save(&db, None, 1, "API", "ftp://local", 200).is_err());
        assert!(save(&db, None, 1, "API", "http://localhost:8080/health", 99).is_err());
        assert!(save(&db, None, 1, "API", "http://localhost:8080/health", 600).is_err());

        // Label vazio usa a própria URL normalizada.
        let p1 = save(&db, None, 1, "  ", "  http://localhost:8080/health ", 200).unwrap();
        assert_eq!(p1.len(), 1);
        assert_eq!(p1[0].label, "http://localhost:8080/health");
        assert_eq!(p1[0].url, "http://localhost:8080/health");
        assert_eq!(p1[0].expected_status, 200);

        let id1 = p1[0].id;
        let updated = save(&db, Some(id1), 1, "API Principal", "https://localhost:8443/up", 204).unwrap();
        assert_eq!(updated[0].label, "API Principal");
        assert_eq!(updated[0].url, "https://localhost:8443/up");
        assert_eq!(updated[0].expected_status, 204);

        // Atualizar id inexistente falha claramente.
        assert!(save(&db, Some(9999), 1, "X", "http://localhost/x", 200).is_err());

        save(&db, None, 2, "Worker", "http://localhost:9000/ready", 200).unwrap();
        assert_eq!(list(&db, None).unwrap().len(), 2);
        assert_eq!(list(&db, Some(1)).unwrap().len(), 1);
        assert_eq!(list(&db, Some(2)).unwrap().len(), 1);

        delete(&db, id1).unwrap();
        assert!(list(&db, Some(1)).unwrap().is_empty());
        assert_eq!(list(&db, Some(2)).unwrap().len(), 1);

        forget_project(&db, 2).unwrap();
        assert!(list(&db, None).unwrap().is_empty());
    }

    #[test]
    fn sonda_endpoint_local_com_ureq() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            for body_status in ["HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok", "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 4\r\nConnection: close\r\n\r\nfail"] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                stream.write_all(body_status.as_bytes()).unwrap();
            }
        });

        let check_ok = HealthCheck {
            id: 1,
            project_id: 1,
            label: "Local".into(),
            url: format!("http://{addr}/health"),
            expected_status: 200,
        };
        let r1 = probe(&check_ok);
        assert!(r1.ok);
        assert_eq!(r1.status, Some(200));
        assert!(r1.error.is_none());

        let r2 = probe(&check_ok);
        assert!(!r2.ok);
        assert_eq!(r2.status, Some(503));
        assert!(r2.error.is_none());

        server.join().unwrap();
    }
}
