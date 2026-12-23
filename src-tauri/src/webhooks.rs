//! Catcher HTTP/1.1 local em `127.0.0.1` para inspecionar webhooks recebidos.

use crate::httpclient::HeaderPair;
use serde::Serialize;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_HITS: usize = 100;
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 256 * 1024;
const RESPONSE_200: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 27\r\nConnection: close\r\n\r\n{\"ok\":true,\"captured\":true}";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WebhookHit {
    pub id: u64,
    pub received_at: i64,
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: Vec<HeaderPair>,
    pub body: String,
    pub remote_addr: String,
    pub size_bytes: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WebhookStatus {
    pub running: bool,
    pub port: Option<u16>,
    pub url: Option<String>,
    pub count: usize,
}

struct RunningServer {
    port: u16,
    stop: Arc<AtomicBool>,
    handle: thread::JoinHandle<()>,
}

static SERVER: LazyLock<Mutex<Option<RunningServer>>> = LazyLock::new(|| Mutex::new(None));
/// Ring buffer mantido em ordem cronológica reversa (requisições mais recentes no índice 0, máx. 100).
static HITS: LazyLock<Mutex<Vec<WebhookHit>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn find_header_end(buf: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i + 1 < buf.len() {
        if i + 3 < buf.len() && &buf[i..i + 4] == b"\r\n\r\n" {
            return Some((i, 4));
        }
        if &buf[i..i + 2] == b"\n\n" {
            return Some((i, 2));
        }
        i += 1;
    }
    None
}

fn extract_content_length(head_bytes: &[u8]) -> usize {
    let head = String::from_utf8_lossy(head_bytes);
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                return v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }
    0
}

/// Faz o parsing de uma requisição HTTP/1.1 bruta para `WebhookHit`.
pub fn parse_http_request(raw: &[u8], remote_addr: &str) -> Result<WebhookHit, String> {
    let (head_end, sep_len) = find_header_end(raw)
        .ok_or_else(|| ts!("Requisição HTTP sem terminador de cabeçalho", "HTTP request without a header terminator").to_string())?;

    let head = String::from_utf8_lossy(&raw[..head_end]);
    let mut lines = head.lines();
    let request_line = lines
        .next()
        .ok_or_else(|| ts!("Linha de requisição HTTP ausente", "Missing HTTP request line").to_string())?;

    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ts!("Método HTTP ausente", "Missing HTTP method").to_string())?
        .to_ascii_uppercase();
    let target = parts.next().unwrap_or("/");
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.to_string(), String::new()),
    };

    let mut headers = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            if !key.is_empty() {
                headers.push(HeaderPair {
                    key: key.to_string(),
                    value: v.trim().to_string(),
                });
            }
        }
    }

    let body_raw = &raw[head_end + sep_len..];
    let capped = body_raw.len().min(MAX_BODY_BYTES);
    let body_slice = &body_raw[..capped];
    let size_bytes = body_slice.len();
    let body = String::from_utf8_lossy(body_slice).into_owned();

    Ok(WebhookHit {
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        received_at: now_unix(),
        method,
        path,
        query,
        headers,
        body,
        remote_addr: remote_addr.to_string(),
        size_bytes,
    })
}

fn push_hit(hit: WebhookHit) {
    let mut hits = HITS.lock().unwrap();
    hits.insert(0, hit);
    if hits.len() > MAX_HITS {
        hits.truncate(MAX_HITS);
    }
}

fn handle_connection(mut stream: TcpStream, remote_addr: String) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];

    let header_info = loop {
        if let Some(found) = find_header_end(&buf) {
            break Some(found);
        }
        if buf.len() >= MAX_HEADER_BYTES {
            break None;
        }
        match stream.read(&mut chunk) {
            Ok(0) => break None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(_) => break None,
        }
    };

    let Some((head_end, sep_len)) = header_info else {
        return;
    };

    let content_len = extract_content_length(&buf[..head_end]).min(MAX_BODY_BYTES);
    let total_needed = head_end + sep_len + content_len;

    while buf.len() < total_needed {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                break;
            }
            Err(_) => break,
        }
    }

    if buf.len() > total_needed {
        buf.truncate(total_needed);
    }

    if let Ok(hit) = parse_http_request(&buf, &remote_addr) {
        push_hit(hit);
        let _ = stream.write_all(RESPONSE_200);
        let _ = stream.flush();
    }
}

fn serve_loop(listener: TcpListener, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, addr)) => handle_connection(stream, addr.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(25));
            }
        }
    }
}

fn stop_existing() {
    let running = SERVER.lock().unwrap().take();
    if let Some(server) = running {
        server.stop.store(true, Ordering::Relaxed);
        let _ = server.handle.join();
    }
}

/// Encerra o listener de webhooks ativo ao sair da aplicação.
pub fn shutdown_all() {
    stop_existing();
}

/// Inicia o catcher HTTP local em `127.0.0.1` na porta informada (ou porta efêmera se `None`/`Some(0)`).
#[tauri::command]
pub fn webhook_start(port: Option<u16>) -> Result<WebhookStatus, String> {
    let target_port = match port {
        None | Some(0) => 0,
        Some(p) if p >= 1024 => p,
        Some(_) => {
            return Err(ts!("A porta deve estar entre 1024 e 65535 (ou 0 para automática)", "The port must be between 1024 and 65535 (or 0 for automatic)").into());
        }
    };

    stop_existing();

    let listener = TcpListener::bind(("127.0.0.1", target_port))
        .map_err(|e| tr!("Falha ao iniciar servidor de webhooks na porta {target_port}: {e}", "Failed to start the webhook server on port {target_port}: {e}"))?;
    let actual_port = listener
        .local_addr()
        .map_err(|e| tr!("Falha ao obter porta local do servidor de webhooks: {e}", "Failed to get the local port of the webhook server: {e}"))?
        .port();
    listener
        .set_nonblocking(true)
        .map_err(|e| tr!("Falha ao configurar listener non-blocking: {e}", "Failed to set up the non-blocking listener: {e}"))?;

    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);
    let handle = thread::spawn(move || serve_loop(listener, stop_flag));

    *SERVER.lock().unwrap() = Some(RunningServer {
        port: actual_port,
        stop,
        handle,
    });

    Ok(webhook_status())
}

/// Para o servidor de webhooks local, se estiver ativo.
#[tauri::command]
pub fn webhook_stop() -> Result<(), String> {
    stop_existing();
    Ok(())
}

/// Retorna o estado atual do catcher local e a contagem de hits capturados.
#[tauri::command]
pub fn webhook_status() -> WebhookStatus {
    let port = SERVER.lock().unwrap().as_ref().map(|s| s.port);
    let count = HITS.lock().unwrap().len();
    WebhookStatus {
        running: port.is_some(),
        port,
        url: port.map(|p| format!("http://127.0.0.1:{p}")),
        count,
    }
}

/// Lista os webhooks capturados em ordem cronológica reversa (mais recentes primeiro).
#[tauri::command]
pub fn webhook_list() -> Vec<WebhookHit> {
    HITS.lock().unwrap().clone()
}

/// Limpa o buffer de webhooks capturados.
#[tauri::command]
pub fn webhook_clear() {
    HITS.lock().unwrap().clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_http_request_extrai_metodo_path_query_headers_e_body() {
        let raw = b"POST /hook/stripe?env=dev&retry=1 HTTP/1.1\r\nHost: 127.0.0.1:9000\r\nContent-Type: application/json\r\nX-Signature: sig_123\r\nContent-Length: 17\r\n\r\n{\"event\":\"paid\"}!";
        let hit = parse_http_request(raw, "127.0.0.1:54321").unwrap();
        assert_eq!(hit.method, "POST");
        assert_eq!(hit.path, "/hook/stripe");
        assert_eq!(hit.query, "env=dev&retry=1");
        assert_eq!(hit.remote_addr, "127.0.0.1:54321");
        assert_eq!(hit.body, "{\"event\":\"paid\"}!");
        assert_eq!(hit.size_bytes, 17);
        assert!(hit
            .headers
            .iter()
            .any(|h| h.key == "X-Signature" && h.value == "sig_123"));

        // Suporta também delimitador \n\n sem \r.
        let lf_only = b"GET /health HTTP/1.1\nX-Ping: 1\n\n";
        let hit2 = parse_http_request(lf_only, "127.0.0.1:1111").unwrap();
        assert_eq!(hit2.method, "GET");
        assert_eq!(hit2.path, "/health");
        assert!(hit2.query.is_empty());
        assert!(hit2.body.is_empty());
        assert_eq!(hit2.size_bytes, 0);

        assert!(parse_http_request(b"GET /incomplete HTTP/1.1\r\n", "127.0.0.1:1").is_err());
    }

    #[test]
    fn captura_real_via_loopback_e_encerra_limpo() {
        assert!(webhook_start(Some(80)).is_err());

        webhook_clear();
        let status = webhook_start(None).unwrap();
        assert!(status.running);
        let port = status.port.unwrap();
        assert_eq!(status.url.as_deref(), Some(format!("http://127.0.0.1:{port}").as_str()));

        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let payload = r#"{"ok":123}"#;
        let req = format!(
            "POST /hook?a=1 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            payload.len(),
            payload
        );
        stream.write_all(req.as_bytes()).unwrap();
        stream.flush().unwrap();

        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains(r#"{"ok":true,"captured":true}"#));

        let hits = webhook_list();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].method, "POST");
        assert_eq!(hits[0].path, "/hook");
        assert_eq!(hits[0].query, "a=1");
        assert_eq!(hits[0].body, payload);
        assert_eq!(hits[0].size_bytes, payload.len());

        let after_hit = webhook_status();
        assert!(after_hit.running);
        assert!(after_hit.count >= 1);

        webhook_clear();
        assert!(webhook_list().is_empty());

        webhook_stop().unwrap();
        let stopped = webhook_status();
        assert!(!stopped.running);
        assert!(stopped.port.is_none());
        assert!(stopped.url.is_none());
    }
}
