//! Infraestrutura local do projeto: caixa de entrada (Mailpit / Mailhog / Mailcatcher)
//! e monitoramento de filas & workers (RabbitMQ, Laravel Queue/Horizon, BullMQ/Bull).

use crate::docker;
use crate::redis::{self, RedisService};
use crate::runner::Location;
use crate::{blocking, sail, App};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tauri::State;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MailService {
    pub service: String,
    pub kind: String,
    pub port: u16,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MailMessage {
    pub id: String,
    pub from: String,
    pub to: String,
    pub subject: String,
    pub created: String,
    pub snippet: String,
    pub read: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MailDetail {
    pub id: String,
    pub from: String,
    pub to: String,
    pub subject: String,
    pub created: String,
    pub text: String,
    pub html: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct QueueStat {
    pub engine: String,
    pub name: String,
    pub pending: i64,
    pub active: i64,
    pub failed: i64,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct InfraOverview {
    pub redis: Vec<RedisService>,
    pub mail: Vec<MailService>,
    pub queues_available: Vec<String>,
}

fn short_error(msg: &str) -> String {
    let lines: Vec<&str> = msg.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() {
        return ts!("indisponível", "unavailable").into();
    }
    lines[lines.len().saturating_sub(2)..].join(" ")
}

fn image_name(image: &str) -> String {
    image
        .split('@')
        .next()
        .and_then(|s| s.rsplit('/').next())
        .and_then(|s| s.split(':').next())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn mail_kind_of(service: &str, image: &str) -> Option<&'static str> {
    let img_base = image_name(image);
    let img_lower = image.to_ascii_lowercase();
    let svc_lower = service.to_ascii_lowercase();
    for (needle, kind) in [
        ("mailpit", "mailpit"),
        ("mailhog", "mailhog"),
        ("mailcatcher", "mailcatcher"),
    ] {
        if img_base.contains(needle) || img_lower.contains(needle) || svc_lower.contains(needle) {
            return Some(kind);
        }
    }
    None
}

fn resolve_mail_port(svc: &docker::Service, service_name: &str, kind: &str, overrides: &docker::Overrides) -> u16 {
    let preferred = svc
        .ports
        .iter()
        .filter_map(|p| {
            let published = p.published?;
            (p.target == 8025 || p.target == 1080 || published == 8025 || published == 1080)
                .then(|| docker::effective_port(overrides, service_name, published))
        })
        .next();
    if let Some(port) = preferred {
        return port;
    }

    let first_non_smtp = svc
        .ports
        .iter()
        .filter_map(|p| {
            let published = p.published?;
            (p.target != 1025 && published != 1025)
                .then(|| docker::effective_port(overrides, service_name, published))
        })
        .next();
    if let Some(port) = first_non_smtp {
        return port;
    }

    let default_port = if kind == "mailcatcher" { 1080 } else { 8025 };
    docker::effective_port(overrides, service_name, default_port)
}

fn detect_mail_services(config: &docker::Config, overrides: &docker::Overrides) -> Vec<MailService> {
    config
        .services
        .iter()
        .filter_map(|(name, svc)| {
            let kind = mail_kind_of(name, &svc.image)?;
            let port = resolve_mail_port(svc, name, kind, overrides);
            Some(MailService {
                service: name.clone(),
                kind: kind.to_string(),
                port,
            })
        })
        .collect()
}

fn is_rabbitmq_service(name: &str, svc: &docker::Service) -> bool {
    let img = image_name(&svc.image);
    img == "rabbitmq"
        || svc.image.to_ascii_lowercase().contains("rabbitmq")
        || (svc.image == docker::LOCAL_BUILD && name.to_ascii_lowercase().contains("rabbitmq"))
}

fn has_bull_dependency(host_dir: &str) -> bool {
    let Ok(pkg) = std::fs::read_to_string(Path::new(host_dir).join("package.json")) else {
        return false;
    };
    pkg.contains("\"bullmq\"") || pkg.contains("\"bull\"")
}

fn has_laravel_artisan(host_dir: &str) -> bool {
    Path::new(host_dir).join("artisan").is_file()
}

fn has_laravel_horizon(host_dir: &str) -> bool {
    let Ok(composer) = std::fs::read_to_string(Path::new(host_dir).join("composer.json")) else {
        return false;
    };
    composer.contains("\"laravel/horizon\"")
}

fn valid_service(service: &str) -> Result<(), String> {
    if service.is_empty()
        || service.starts_with('-')
        || service.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(ts!("Serviço inválido", "Invalid service").into());
    }
    Ok(())
}

fn valid_msg_id(msg_id: &str) -> Result<&str, String> {
    let id = msg_id.trim();
    if id.is_empty()
        || id.contains(['/', '\\', '?', '#', '\0'])
        || id.contains("..")
        || id.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(ts!("Identificador de mensagem inválido", "Invalid message identifier").into());
    }
    Ok(id)
}

fn mail_agent() -> ureq::Agent {
    #[allow(deprecated)]
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_recv_response(Some(Duration::from_secs(5)))
        .timeout_recv_body(Some(Duration::from_secs(10)))
        .user_agent("SheepDesk")
        .build()
        .into()
}

fn http_call(agent: &ureq::Agent, method: &str, url: &str) -> Result<(u16, String), String> {
    let req = ureq::http::Request::builder()
        .method(method)
        .uri(url)
        .body(())
        .map_err(|e| tr!("Requisição inválida: {e}", "Invalid request: {e}"))?;
    let mut resp = agent
        .run(req)
        .map_err(|e| tr!("Não foi possível conectar ao servidor de e-mail: {e}", "Could not connect to the mail server: {e}"))?;
    let status = resp.status().as_u16();
    let body = resp
        .body_mut()
        .with_config()
        .limit(10 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| tr!("Falha ao ler resposta de e-mail: {e}", "Failed to read the mail response: {e}"))?;
    Ok((status, body))
}

fn http_get_ok(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    let (status, body) = http_call(agent, "GET", url)?;
    if (200..300).contains(&status) {
        Ok(body)
    } else {
        Err(tr!("Servidor de e-mail respondeu HTTP {status}", "The mail server responded HTTP {status}"))
    }
}

fn http_delete_ok(agent: &ureq::Agent, url: &str) -> Result<(), String> {
    let (status, _) = http_call(agent, "DELETE", url)?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(tr!("Falha ao limpar e-mails: HTTP {status}", "Failed to clear the emails: HTTP {status}"))
    }
}

fn make_snippet(text: &str) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(160).collect()
}

fn format_mailpit_addr(val: &Value) -> String {
    let addr = val.get("Address").or_else(|| val.get("address")).and_then(Value::as_str).unwrap_or("").trim();
    let name = val.get("Name").or_else(|| val.get("name")).and_then(Value::as_str).unwrap_or("").trim();
    if name.is_empty() {
        addr.to_string()
    } else if addr.is_empty() {
        name.to_string()
    } else {
        format!("{name} <{addr}>")
    }
}

fn format_mailpit_to(val: Option<&Value>) -> String {
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(format_mailpit_addr)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

/// Interpreta o JSON de listagem do Mailpit (`GET /api/v1/messages?limit=50`).
pub fn parse_mailpit_messages(json: &str) -> Result<Vec<MailMessage>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| tr!("JSON inválido do Mailpit: {e}", "Invalid JSON from Mailpit: {e}"))?;
    let items = v
        .get("messages")
        .or_else(|| v.get("Messages"))
        .and_then(Value::as_array)
        .ok_or_else(|| ts!("Resposta do Mailpit sem lista de mensagens", "Mailpit response without a message list").to_string())?;
    Ok(items
        .iter()
        .filter_map(|m| {
            let id = m.get("ID").or_else(|| m.get("id")).and_then(Value::as_str)?.to_string();
            let from = m.get("From").or_else(|| m.get("from")).map(format_mailpit_addr).unwrap_or_default();
            let to = format_mailpit_to(m.get("To").or_else(|| m.get("to")));
            let subject = m.get("Subject").or_else(|| m.get("subject")).and_then(Value::as_str).unwrap_or("").to_string();
            let created = m.get("Created").or_else(|| m.get("created")).and_then(Value::as_str).unwrap_or("").to_string();
            let snippet = m.get("Snippet").or_else(|| m.get("snippet")).and_then(Value::as_str).unwrap_or("").to_string();
            let read = m.get("Read").or_else(|| m.get("read")).and_then(Value::as_bool).unwrap_or(false);
            Some(MailMessage { id, from, to, subject, created, snippet, read })
        })
        .collect())
}

fn parse_mailpit_detail(json: &str) -> Result<MailDetail, String> {
    let m: Value = serde_json::from_str(json).map_err(|e| tr!("JSON inválido do Mailpit: {e}", "Invalid JSON from Mailpit: {e}"))?;
    let id = m.get("ID").or_else(|| m.get("id")).and_then(Value::as_str).unwrap_or("").to_string();
    let from = m.get("From").or_else(|| m.get("from")).map(format_mailpit_addr).unwrap_or_default();
    let to = format_mailpit_to(m.get("To").or_else(|| m.get("to")));
    let subject = m.get("Subject").or_else(|| m.get("subject")).and_then(Value::as_str).unwrap_or("").to_string();
    let created = m
        .get("Created")
        .or_else(|| m.get("Date"))
        .or_else(|| m.get("created"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let text = m.get("Text").or_else(|| m.get("text")).and_then(Value::as_str).unwrap_or("").to_string();
    let html = m.get("HTML").or_else(|| m.get("html")).and_then(Value::as_str).unwrap_or("").to_string();
    Ok(MailDetail { id, from, to, subject, created, text, html })
}

fn mailhog_header(headers: &Value, key: &str) -> Option<String> {
    headers
        .get(key)
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
        .filter(|s| !s.is_empty())
}

fn format_mailhog_path(val: &Value) -> String {
    let mailbox = val.get("Mailbox").and_then(Value::as_str).unwrap_or("");
    let domain = val.get("Domain").and_then(Value::as_str).unwrap_or("");
    if mailbox.is_empty() && domain.is_empty() {
        String::new()
    } else {
        format!("{mailbox}@{domain}")
    }
}

fn extract_mailhog_mime_parts(part: &Value, text: &mut String, html: &mut String) {
    if let Some(parts) = part.pointer("/MIME/Parts").or_else(|| part.get("Parts")).and_then(Value::as_array) {
        for sub in parts {
            extract_mailhog_mime_parts(sub, text, html);
        }
        return;
    }
    let ctype = part
        .get("Headers")
        .and_then(|h| mailhog_header(h, "Content-Type"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let body = part.get("Body").and_then(Value::as_str).unwrap_or("");
    if body.is_empty() {
        return;
    }
    if ctype.contains("text/html") {
        if html.is_empty() {
            *html = body.to_string();
        }
    } else if ctype.contains("text/plain") || ctype.is_empty() {
        if text.is_empty() {
            *text = body.to_string();
        }
    }
}

fn extract_mailhog_bodies(m: &Value) -> (String, String) {
    let mut text = String::new();
    let mut html = String::new();
    if m.get("MIME").is_some() {
        extract_mailhog_mime_parts(m, &mut text, &mut html);
    }
    if text.is_empty() && html.is_empty() {
        let body = m.pointer("/Content/Body").and_then(Value::as_str).unwrap_or("");
        let ctype = m
            .pointer("/Content/Headers")
            .and_then(|h| mailhog_header(h, "Content-Type"))
            .unwrap_or_default()
            .to_ascii_lowercase();
        if ctype.contains("text/html") {
            html = body.to_string();
        } else {
            text = body.to_string();
        }
    }
    (text, html)
}

fn extract_mailhog_meta(m: &Value) -> (String, String, String, String) {
    let headers = m.pointer("/Content/Headers").unwrap_or(&Value::Null);
    let from = mailhog_header(headers, "From")
        .or_else(|| m.get("From").map(format_mailhog_path).filter(|s| !s.is_empty()))
        .unwrap_or_default();
    let to = mailhog_header(headers, "To")
        .or_else(|| {
            m.get("To").and_then(Value::as_array).map(|arr| {
                arr.iter()
                    .map(format_mailhog_path)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
        })
        .unwrap_or_default();
    let subject = mailhog_header(headers, "Subject").unwrap_or_default();
    let created = m.get("Created").and_then(Value::as_str).unwrap_or("").to_string();
    (from, to, subject, created)
}

/// Interpreta o JSON de listagem do Mailhog (`GET /api/v2/messages?limit=50`).
pub fn parse_mailhog_messages(json: &str) -> Result<Vec<MailMessage>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| tr!("JSON inválido do Mailhog: {e}", "Invalid JSON from Mailhog: {e}"))?;
    let items = v
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| ts!("Resposta do Mailhog sem lista de mensagens", "Mailhog response without a message list").to_string())?;
    Ok(items
        .iter()
        .filter_map(|m| {
            let id = m.get("ID").and_then(Value::as_str)?.to_string();
            let (from, to, subject, created) = extract_mailhog_meta(m);
            let (text, html) = extract_mailhog_bodies(m);
            let snippet = if !text.is_empty() {
                make_snippet(&text)
            } else {
                make_snippet(&html)
            };
            Some(MailMessage { id, from, to, subject, created, snippet, read: false })
        })
        .collect())
}

fn parse_mailhog_detail(json: &str) -> Result<MailDetail, String> {
    let m: Value = serde_json::from_str(json).map_err(|e| tr!("JSON inválido do Mailhog: {e}", "Invalid JSON from Mailhog: {e}"))?;
    let id = m.get("ID").and_then(Value::as_str).unwrap_or("").to_string();
    let (from, to, subject, created) = extract_mailhog_meta(&m);
    let (text, html) = extract_mailhog_bodies(&m);
    Ok(MailDetail { id, from, to, subject, created, text, html })
}

fn extract_mailcatcher_meta(m: &Value) -> Option<(String, String, String, String, String)> {
    let id = m.get("id").and_then(|v| {
        v.as_str()
            .map(String::from)
            .or_else(|| v.as_i64().map(|n| n.to_string()))
    })?;
    let from = m.get("sender").and_then(Value::as_str).unwrap_or("").to_string();
    let to = m
        .get("recipients")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
        .unwrap_or_default();
    let subject = m.get("subject").and_then(Value::as_str).unwrap_or("").to_string();
    let created = m.get("created_at").and_then(Value::as_str).unwrap_or("").to_string();
    Some((id, from, to, subject, created))
}

fn parse_mailcatcher_messages(json: &str) -> Result<Vec<MailMessage>, String> {
    let items: Vec<Value> = serde_json::from_str(json).map_err(|e| tr!("JSON inválido do Mailcatcher: {e}", "Invalid JSON from Mailcatcher: {e}"))?;
    Ok(items
        .into_iter()
        .filter_map(|m| {
            let (id, from, to, subject, created) = extract_mailcatcher_meta(&m)?;
            Some(MailMessage { id, from, to, subject, created, snippet: String::new(), read: false })
        })
        .collect())
}

fn parse_mailcatcher_detail(meta_json: &str, text: String, html: String) -> Result<MailDetail, String> {
    let m: Value = serde_json::from_str(meta_json).map_err(|e| tr!("JSON inválido do Mailcatcher: {e}", "Invalid JSON from Mailcatcher: {e}"))?;
    let (id, from, to, subject, created) = extract_mailcatcher_meta(&m)
        .unwrap_or_else(|| (String::new(), String::new(), String::new(), String::new(), String::new()));
    Ok(MailDetail { id, from, to, subject, created, text, html })
}

/// Interpreta a saída de `rabbitmqctl list_queues -q name messages messages_ready messages_unacknowledged consumers`.
pub fn parse_rabbitmq_queues(output: &str) -> Vec<QueueStat> {
    let mut stats = Vec::new();
    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("Listing queues") || line.starts_with("Timeout") {
            continue;
        }
        let cols: Vec<&str> = if line.contains('\t') {
            line.split('\t').map(str::trim).collect()
        } else {
            line.split_whitespace().collect()
        };
        if cols.len() < 4 {
            continue;
        }
        let name = cols[0];
        if name.is_empty() {
            continue;
        }
        let (pending, active, consumers) = if cols.len() >= 5 {
            let Ok(_total) = cols[1].parse::<i64>() else { continue };
            let Ok(ready) = cols[2].parse::<i64>() else { continue };
            let Ok(unacked) = cols[3].parse::<i64>() else { continue };
            let Ok(cons) = cols[4].parse::<i64>() else { continue };
            (ready, unacked, cons)
        } else {
            let Ok(ready) = cols[1].parse::<i64>() else { continue };
            let Ok(unacked) = cols[2].parse::<i64>() else { continue };
            let Ok(cons) = cols[3].parse::<i64>() else { continue };
            (ready, unacked, cons)
        };
        let status = if consumers > 0 { "active" } else { "idle" }.to_string();
        stats.push(QueueStat {
            engine: "rabbitmq".into(),
            name: name.to_string(),
            pending,
            active,
            failed: 0,
            status,
        });
    }
    stats
}

fn parse_bull_lines(output: &str) -> Vec<QueueStat> {
    #[derive(Default)]
    struct Counts {
        pending: i64,
        active: i64,
        failed: i64,
    }
    let mut by_queue: BTreeMap<String, Counts> = BTreeMap::new();
    for raw in output.lines() {
        let line = raw.trim();
        let Some((key, val_str)) = line.split_once('\t') else { continue };
        let Ok(val) = val_str.trim().parse::<i64>() else { continue };
        let Some(rest) = key.strip_prefix("bull:") else { continue };
        let Some((qname, bucket)) = rest.rsplit_once(':') else { continue };
        if qname.is_empty() {
            continue;
        }
        let entry = by_queue.entry(qname.to_string()).or_default();
        match bucket {
            "wait" | "waiting" => entry.pending += val,
            "active" => entry.active += val,
            "failed" => entry.failed += val,
            _ => {}
        }
    }
    by_queue
        .into_iter()
        .map(|(name, c)| {
            let status = if c.active > 0 {
                "active"
            } else if c.pending > 0 {
                "pending"
            } else {
                "idle"
            }
            .to_string();
            QueueStat {
                engine: "bullmq".into(),
                name,
                pending: c.pending,
                active: c.active,
                failed: c.failed,
                status,
            }
        })
        .collect()
}

fn run_artisan(
    location: &Location,
    env: &[String],
    app_service: Option<&str>,
    args: &[&str],
) -> Result<String, String> {
    match app_service {
        Some(svc) => {
            let mut dc_args = vec!["compose", "exec", "-T", svc, "php", "artisan"];
            dc_args.extend_from_slice(args);
            let (bin, full_args) = sail::docker(env, &dc_args);
            let refs: Vec<&str> = full_args.iter().map(String::as_str).collect();
            location.runner.run(Some(&location.exec_dir), bin, &refs)
        }
        None => {
            let mut full = vec!["artisan"];
            full.extend_from_slice(args);
            location.runner.run(Some(&location.exec_dir), "php", &full)
        }
    }
}

fn collect_rabbitmq_stats(
    location: &Location,
    env: &[String],
    services: &[String],
) -> Vec<QueueStat> {
    let mut out = Vec::new();
    for svc in services {
        let args = [
            "compose",
            "exec",
            "-T",
            svc.as_str(),
            "rabbitmqctl",
            "list_queues",
            "-q",
            "name",
            "messages",
            "messages_ready",
            "messages_unacknowledged",
            "consumers",
        ];
        let (bin, full_args) = sail::docker(env, &args);
        let refs: Vec<&str> = full_args.iter().map(String::as_str).collect();
        match location.runner.run(Some(&location.exec_dir), bin, &refs) {
            Ok(raw) => {
                let parsed = parse_rabbitmq_queues(&raw);
                if parsed.is_empty() {
                    out.push(QueueStat {
                        engine: "rabbitmq".into(),
                        name: svc.clone(),
                        pending: 0,
                        active: 0,
                        failed: 0,
                        status: "idle".into(),
                    });
                } else {
                    out.extend(parsed);
                }
            }
            Err(e) => {
                out.push(QueueStat {
                    engine: "rabbitmq".into(),
                    name: svc.clone(),
                    pending: 0,
                    active: 0,
                    failed: 0,
                    status: format!("offline: {}", short_error(&e)),
                });
            }
        }
    }
    out
}

fn collect_laravel_stats(
    location: &Location,
    env: &[String],
    all_services: &[String],
) -> Vec<QueueStat> {
    let app_svc = sail::app_service(&location.host_dir, all_services).or_else(|| {
        ["app", "php", "laravel", "laravel.test", "web", "backend", "api"]
            .iter()
            .find_map(|p| all_services.iter().find(|s| s.as_str() == *p).cloned())
    });

    let horizon_status = if has_laravel_horizon(&location.host_dir) {
        match run_artisan(location, env, app_svc.as_deref(), &["horizon:status", "--no-ansi"]) {
            Ok(raw) => {
                let lower = raw.to_ascii_lowercase();
                if lower.contains("running") {
                    Some("running".to_string())
                } else if lower.contains("paused") {
                    Some("paused".to_string())
                } else if lower.contains("inactive") {
                    Some("inactive".to_string())
                } else {
                    Some(raw.trim().to_string())
                }
            }
            Err(e) => Some(format!("offline: {}", short_error(&e))),
        }
    } else {
        None
    };

    match run_artisan(location, env, app_svc.as_deref(), &["queue:failed", "--json", "--no-ansi"]) {
        Ok(raw) => {
            let trimmed = raw.trim();
            let parsed: Result<Vec<Value>, _> = serde_json::from_str(trimmed);
            match parsed {
                Ok(jobs) => {
                    let mut failed_by_queue: BTreeMap<String, i64> = BTreeMap::new();
                    for job in jobs {
                        let q = job
                            .get("queue")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("default")
                            .to_string();
                        *failed_by_queue.entry(q).or_default() += 1;
                    }
                    let status = horizon_status.unwrap_or_else(|| "ok".into());
                    if failed_by_queue.is_empty() {
                        vec![QueueStat {
                            engine: "laravel".into(),
                            name: "default".into(),
                            pending: 0,
                            active: 0,
                            failed: 0,
                            status,
                        }]
                    } else {
                        failed_by_queue
                            .into_iter()
                            .map(|(name, failed)| QueueStat {
                                engine: "laravel".into(),
                                name,
                                pending: 0,
                                active: 0,
                                failed,
                                status: status.clone(),
                            })
                            .collect()
                    }
                }
                Err(_) => vec![QueueStat {
                    engine: "laravel".into(),
                    name: "default".into(),
                    pending: 0,
                    active: 0,
                    failed: 0,
                    status: horizon_status.unwrap_or_else(|| "ok".into()),
                }],
            }
        }
        Err(e) => vec![QueueStat {
            engine: "laravel".into(),
            name: "default".into(),
            pending: 0,
            active: 0,
            failed: 0,
            status: horizon_status.unwrap_or_else(|| format!("offline: {}", short_error(&e))),
        }],
    }
}

const BULL_SCAN_SCRIPT: &str = r#"CLI="$(command -v valkey-cli || command -v redis-cli)"
[ -n "$CLI" ] || { echo "$SD_NO_CLI" >&2; exit 1; }
AUTH="${REDISCLI_AUTH:-${VALKEYCLI_AUTH:-$REDIS_PASSWORD}}"
[ -n "$AUTH" ] && export REDISCLI_AUTH="$AUTH"
set -f
NL='
'
for suffix in wait active failed; do
  cursor="0"
  iters=0
  while :; do
    out="$("$CLI" --raw SCAN "$cursor" MATCH "bull:*:$suffix" COUNT 200)" || exit 1
    next_cursor=""
    first=1
    OLD_IFS="$IFS"
    IFS="$NL"
    for line in $out; do
      if [ "$first" -eq 1 ]; then
        next_cursor="$line"
        first=0
        continue
      fi
      [ -n "$line" ] || continue
      ktype="$("$CLI" --raw TYPE "$line")" || continue
      case "$ktype" in
        list) cnt="$("$CLI" --raw LLEN "$line")" || cnt="0" ;;
        zset) cnt="$("$CLI" --raw ZCARD "$line")" || cnt="0" ;;
        set)  cnt="$("$CLI" --raw SCARD "$line")" || cnt="0" ;;
        *)    cnt="0" ;;
      esac
      printf '%s\t%s\n' "$line" "$cnt"
    done
    IFS="$OLD_IFS"
    cursor="$next_cursor"
    iters=$((iters + 1))
    if [ -z "$cursor" ] || [ "$cursor" = "0" ] || [ "$iters" -ge 50 ]; then
      break
    fi
  done
done"#;

fn collect_bull_stats(
    location: &Location,
    env: &[String],
    redis_service: &str,
) -> Vec<QueueStat> {
    match redis::run_in_service(location, env, redis_service, &[], &BULL_SCAN_SCRIPT.replace("$SD_NO_CLI", ts!("valkey-cli ou redis-cli não encontrado", "valkey-cli or redis-cli not found"))) {
        Ok(raw) => {
            let parsed = parse_bull_lines(&raw);
            if parsed.is_empty() {
                vec![QueueStat {
                    engine: "bullmq".into(),
                    name: "default".into(),
                    pending: 0,
                    active: 0,
                    failed: 0,
                    status: "idle".into(),
                }]
            } else {
                parsed
            }
        }
        Err(e) => vec![QueueStat {
            engine: "bullmq".into(),
            name: redis_service.to_string(),
            pending: 0,
            active: 0,
            failed: 0,
            status: format!("offline: {}", short_error(&e)),
        }],
    }
}

impl App {
    fn mail_service(&self, id: i64, service: &str) -> Result<MailService, String> {
        valid_service(service)?;
        let project = self.project(id)?;
        let loaded = self.load(&project, false)?;
        let config = loaded.config?;
        detect_mail_services(&config, &project.overrides)
            .into_iter()
            .find(|m| m.service == service)
            .ok_or_else(|| ts!("Serviço de e-mail local não encontrado no compose", "Local mail service not found in the compose").to_string())
    }
}

/// Visão geral da infraestrutura do projeto: Redis, caixas de e-mail locais e filas detectadas.
#[tauri::command]
pub async fn infra_overview(app: State<'_, App>, id: i64) -> Result<InfraOverview, String> {
    blocking(app, move |a| {
        let project = a.project(id)?;
        let loaded = a.load(&project, false)?;
        let config = loaded.config?;
        let redis_svcs = redis::detect_services(&config);
        let mail = detect_mail_services(&config, &project.overrides);

        let mut queues_available = Vec::new();
        if config.services.iter().any(|(name, svc)| is_rabbitmq_service(name, svc)) {
            queues_available.push("rabbitmq".to_string());
        }
        if has_laravel_artisan(&loaded.location.host_dir) {
            queues_available.push("laravel".to_string());
        }
        if !redis_svcs.is_empty() && has_bull_dependency(&loaded.location.host_dir) {
            queues_available.push("bullmq".to_string());
        }

        Ok(InfraOverview {
            redis: redis_svcs,
            mail,
            queues_available,
        })
    })
    .await
}

/// Lista as mensagens da caixa de entrada local (Mailpit / Mailhog / Mailcatcher).
#[tauri::command]
pub async fn mail_messages(app: State<'_, App>, id: i64, service: String) -> Result<Vec<MailMessage>, String> {
    blocking(app, move |a| {
        let mail = a.mail_service(id, &service)?;
        let agent = mail_agent();
        let base = format!("http://127.0.0.1:{}", mail.port);
        match mail.kind.as_str() {
            "mailpit" => {
                let body = http_get_ok(&agent, &format!("{base}/api/v1/messages?limit=50"))?;
                parse_mailpit_messages(&body)
            }
            "mailhog" => {
                let body = http_get_ok(&agent, &format!("{base}/api/v2/messages?limit=50"))?;
                parse_mailhog_messages(&body)
            }
            "mailcatcher" => {
                let body = http_get_ok(&agent, &format!("{base}/messages"))?;
                parse_mailcatcher_messages(&body)
            }
            other => Err(tr!("Tipo de servidor de e-mail não suportado: {other}", "Unsupported mail server type: {other}")),
        }
    })
    .await
}

/// Lê o conteúdo completo (texto e HTML) de uma mensagem específica.
#[tauri::command]
pub async fn mail_read(
    app: State<'_, App>,
    id: i64,
    service: String,
    msg_id: String,
) -> Result<MailDetail, String> {
    blocking(app, move |a| {
        let safe_id = valid_msg_id(&msg_id)?;
        let mail = a.mail_service(id, &service)?;
        let agent = mail_agent();
        let base = format!("http://127.0.0.1:{}", mail.port);
        match mail.kind.as_str() {
            "mailpit" => {
                let body = http_get_ok(&agent, &format!("{base}/api/v1/message/{safe_id}"))?;
                parse_mailpit_detail(&body)
            }
            "mailhog" => {
                let body = http_get_ok(&agent, &format!("{base}/api/v1/messages/{safe_id}"))?;
                parse_mailhog_detail(&body)
            }
            "mailcatcher" => {
                let meta = http_get_ok(&agent, &format!("{base}/messages/{safe_id}.json"))?;
                let text = http_get_ok(&agent, &format!("{base}/messages/{safe_id}.plain")).unwrap_or_default();
                let html = http_get_ok(&agent, &format!("{base}/messages/{safe_id}.html")).unwrap_or_default();
                parse_mailcatcher_detail(&meta, text, html)
            }
            other => Err(tr!("Tipo de servidor de e-mail não suportado: {other}", "Unsupported mail server type: {other}")),
        }
    })
    .await
}

/// Apaga todas as mensagens da caixa de entrada local selecionada.
#[tauri::command]
pub async fn mail_clear(app: State<'_, App>, id: i64, service: String) -> Result<(), String> {
    blocking(app, move |a| {
        let mail = a.mail_service(id, &service)?;
        let agent = mail_agent();
        let base = format!("http://127.0.0.1:{}", mail.port);
        match mail.kind.as_str() {
            "mailpit" => http_delete_ok(&agent, &format!("{base}/api/v1/messages")),
            "mailhog" => http_delete_ok(&agent, &format!("{base}/api/v1/messages")),
            "mailcatcher" => http_delete_ok(&agent, &format!("{base}/messages")),
            other => Err(tr!("Tipo de servidor de e-mail não suportado: {other}", "Unsupported mail server type: {other}")),
        }
    })
    .await
}

/// Coleta estatísticas das filas detectadas no projeto sem derrubar as demais se um container falhar.
#[tauri::command]
pub async fn queue_stats(app: State<'_, App>, id: i64) -> Result<Vec<QueueStat>, String> {
    blocking(app, move |a| {
        let project = a.project(id)?;
        let loaded = a.load(&project, false)?;
        let config = loaded.config?;
        let env = sail::env(&loaded.location);
        let all_services: Vec<String> = config.services.keys().cloned().collect();

        let mut stats = Vec::new();

        let rabbit_services: Vec<String> = config
            .services
            .iter()
            .filter(|(name, svc)| is_rabbitmq_service(name, svc))
            .map(|(name, _)| name.clone())
            .collect();
        if !rabbit_services.is_empty() {
            stats.extend(collect_rabbitmq_stats(&loaded.location, &env, &rabbit_services));
        }

        if has_laravel_artisan(&loaded.location.host_dir) {
            stats.extend(collect_laravel_stats(&loaded.location, &env, &all_services));
        }

        let redis_svcs = redis::detect_services(&config);
        if let Some(first_redis) = redis_svcs.first() {
            if has_bull_dependency(&loaded.location.host_dir) {
                stats.extend(collect_bull_stats(&loaded.location, &env, &first_redis.service));
            }
        }

        Ok(stats)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpreta_mensagens_mailpit() {
        let payload = r#"{
            "total": 2,
            "messages": [
                {
                    "ID": "msg-1",
                    "From": { "Name": "SheepDesk", "Address": "noreply@sheepdesk.local" },
                    "To": [
                        { "Name": "Ana", "Address": "ana@example.com" },
                        { "Name": "", "Address": "ops@example.com" }
                    ],
                    "Subject": "Bem-vinda",
                    "Created": "2026-12-01T10:00:00Z",
                    "Snippet": "Olá Ana, sua conta foi criada.",
                    "Read": false
                },
                {
                    "ID": "msg-2",
                    "From": { "Name": "", "Address": "ci@example.com" },
                    "To": [],
                    "Subject": "Build OK",
                    "Created": "2026-12-01T11:00:00Z",
                    "Snippet": "Tudo certo.",
                    "Read": true
                }
            ]
        }"#;
        let msgs = parse_mailpit_messages(payload).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].id, "msg-1");
        assert_eq!(msgs[0].from, "SheepDesk <noreply@sheepdesk.local>");
        assert_eq!(msgs[0].to, "Ana <ana@example.com>, ops@example.com");
        assert_eq!(msgs[0].subject, "Bem-vinda");
        assert!(!msgs[0].read);
        assert_eq!(msgs[1].from, "ci@example.com");
        assert!(msgs[1].read);
    }

    #[test]
    fn interpreta_mensagens_mailhog() {
        let payload = r#"{
            "total": 1,
            "items": [
                {
                    "ID": "hog-123@mailhog",
                    "From": { "Mailbox": "app", "Domain": "local.test" },
                    "To": [{ "Mailbox": "dev", "Domain": "local.test" }],
                    "Created": "2026-12-01T12:30:00Z",
                    "Content": {
                        "Headers": {
                            "From": ["App <app@local.test>"],
                            "To": ["dev@local.test"],
                            "Subject": ["Reset de senha"],
                            "Content-Type": ["text/plain; charset=utf-8"]
                        },
                        "Body": "Use o código\n  991234  para continuar."
                    }
                }
            ]
        }"#;
        let msgs = parse_mailhog_messages(payload).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].id, "hog-123@mailhog");
        assert_eq!(msgs[0].from, "App <app@local.test>");
        assert_eq!(msgs[0].to, "dev@local.test");
        assert_eq!(msgs[0].subject, "Reset de senha");
        assert_eq!(msgs[0].snippet, "Use o código 991234 para continuar.");
        assert!(!msgs[0].read);
    }

    #[test]
    fn interpreta_filas_rabbitmq() {
        let out = "\
            Listing queues for vhost / ...\n\
            emails\t15\t12\t3\t2\n\
            exports\t0\t0\t0\t0\n\
            invalid_line\n\
            notifications\t4\t4\t0\t1\n";
        let queues = parse_rabbitmq_queues(out);
        assert_eq!(
            queues,
            vec![
                QueueStat {
                    engine: "rabbitmq".into(),
                    name: "emails".into(),
                    pending: 12,
                    active: 3,
                    failed: 0,
                    status: "active".into(),
                },
                QueueStat {
                    engine: "rabbitmq".into(),
                    name: "exports".into(),
                    pending: 0,
                    active: 0,
                    failed: 0,
                    status: "idle".into(),
                },
                QueueStat {
                    engine: "rabbitmq".into(),
                    name: "notifications".into(),
                    pending: 4,
                    active: 0,
                    failed: 0,
                    status: "active".into(),
                },
            ]
        );
    }

    #[test]
    fn interpreta_filas_bull_e_valida_msg_id() {
        let bull = "bull:emails:wait\t5\nbull:emails:active\t2\nbull:emails:failed\t1\nbull:pdf:wait\t0\n";
        let stats = parse_bull_lines(bull);
        assert_eq!(stats.len(), 2);
        assert_eq!(stats[0].name, "emails");
        assert_eq!(stats[0].pending, 5);
        assert_eq!(stats[0].active, 2);
        assert_eq!(stats[0].failed, 1);
        assert_eq!(stats[0].status, "active");
        assert_eq!(stats[1].name, "pdf");
        assert_eq!(stats[1].status, "idle");

        assert!(valid_msg_id("abc-123_@host").is_ok());
        assert!(valid_msg_id("").is_err());
        assert!(valid_msg_id("../secret").is_err());
        assert!(valid_msg_id("a/b").is_err());
    }
}
