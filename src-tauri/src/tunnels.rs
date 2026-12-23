//! Túneis públicos temporários (Cloudflare Tunnel e ngrok) para expor portas locais.

use crate::ai;
use crate::{blocking, App};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::State;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TunnelProvider {
    pub id: String,
    pub name: String,
    pub available: bool,
    pub install_hint: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ActiveTunnel {
    pub port: u16,
    pub provider: String,
    pub public_url: String,
    pub project_id: Option<i64>,
}

struct TunnelProc {
    child: Child,
    info: ActiveTunnel,
    stopping: Arc<AtomicBool>,
}

static TUNNELS: LazyLock<Mutex<HashMap<u16, TunnelProc>>> = LazyLock::new(Default::default);

/// Extrai a URL `https://[a-zA-Z0-9-]+\.trycloudflare\.com` de uma linha de log do `cloudflared`.
pub fn extract_cloudflared_url(line: &str) -> Option<String> {
    const PREFIX: &str = "https://";
    const SUFFIX: &str = ".trycloudflare.com";

    let mut rest = line;
    while let Some(idx) = rest.find(PREFIX) {
        let after = &rest[idx + PREFIX.len()..];
        let sub_len = after
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
            .count();
        if sub_len > 0 {
            let rem = &after[sub_len..];
            if let Some(tail) = rem.strip_prefix(SUFFIX) {
                let host_continues = tail
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
                if !host_continues {
                    let sub = &after[..sub_len];
                    return Some(format!("{PREFIX}{sub}{SUFFIX}"));
                }
            }
        }
        rest = after;
    }
    None
}

fn addr_matches_port(addr: &str, port: u16) -> bool {
    let trimmed = addr.trim().trim_end_matches('/');
    if let Ok(p) = trimmed.parse::<u16>() {
        return p == port;
    }
    trimmed
        .rsplit_once(':')
        .and_then(|(_, raw)| raw.parse::<u16>().ok())
        .is_some_and(|p| p == port)
}

/// Extrai `tunnels[].public_url` da resposta JSON de `http://127.0.0.1:4040/api/tunnels`,
/// preferindo endereços `https://`.
pub fn extract_ngrok_url(json: &str, port: u16) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    let tunnels = v.get("tunnels")?.as_array()?;
    let has_any_addr = tunnels
        .iter()
        .any(|t| t.pointer("/config/addr").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()));

    let mut fallback_http: Option<String> = None;
    for t in tunnels {
        let Some(url) = t.get("public_url").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if url.is_empty() {
            continue;
        }
        if has_any_addr {
            let matches = t
                .pointer("/config/addr")
                .and_then(Value::as_str)
                .is_some_and(|addr| addr_matches_port(addr, port));
            if !matches {
                continue;
            }
        }
        if url.starts_with("https://") {
            return Some(url.to_string());
        }
        if fallback_http.is_none() && url.starts_with("http://") {
            fallback_http = Some(url.to_string());
        }
    }
    fallback_http
}

fn ngrok_agent() -> ureq::Agent {
    #[allow(deprecated)]
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(2)))
        .timeout_recv_response(Some(Duration::from_secs(2)))
        .timeout_recv_body(Some(Duration::from_secs(2)))
        .user_agent("SheepDesk")
        .build()
        .into()
}

fn fetch_ngrok_tunnels(agent: &ureq::Agent) -> Option<String> {
    let req = ureq::http::Request::builder()
        .method("GET")
        .uri("http://127.0.0.1:4040/api/tunnels")
        .body(())
        .ok()?;
    let mut resp = agent.run(req).ok()?;
    if !(200..300).contains(&resp.status().as_u16()) {
        return None;
    }
    resp.body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_string()
        .ok()
}

fn spawn_stderr_reader(stderr: std::process::ChildStderr) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        let mut line = Vec::new();
        loop {
            line.clear();
            match (&mut reader).take(64 * 1024).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&line)
                        .trim_end_matches(['\r', '\n'])
                        .to_string();
                    // Continua drenando o pipe até o fim do processo para evitar SIGPIPE.
                    let _ = tx.send(text);
                }
            }
        }
    });
    rx
}

fn push_tail(tail: &mut Vec<String>, line: String) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return;
    }
    if tail.len() >= 10 {
        tail.remove(0);
    }
    tail.push(trimmed.to_string());
}

fn start_cloudflared(port: u16) -> Result<(Child, String), String> {
    let tool = ai::find_tool("cloudflared").ok_or_else(|| {
        ts!("O comando `cloudflared` não foi encontrado. Instale-o para abrir túneis Cloudflare.", "The command `cloudflared` was not found. Install it to open Cloudflare tunnels.").to_string()
    })?;
    let target = format!("http://127.0.0.1:{port}");
    let args = ["tunnel", "--no-autoupdate", "--url", target.as_str()];
    let mut cmd = tool.runner.build(None, &tool.path, &args);
    cmd.stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);

    let mut child = cmd
        .spawn()
        .map_err(|e| tr!("Não foi possível iniciar o cloudflared: {e}", "Could not start cloudflared: {e}"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| ts!("Não foi possível ler a saída do cloudflared", "Could not read the cloudflared output").to_string())?;
    let rx = spawn_stderr_reader(stderr);

    let deadline = Instant::now() + Duration::from_secs(15);
    let mut tail = Vec::new();

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            ai::kill(&mut child);
            let detail = if tail.is_empty() {
                String::new()
            } else {
                tr!(" Detalhes: {}", " Details: {}", tail.join(" | "))
            };
            return Err(tr!(
                "Tempo esgotado (15s) aguardando a URL pública do cloudflared.{detail}", "Timed out (15s) waiting for the cloudflared public URL.{detail}"
            ));
        }

        match rx.recv_timeout(remaining.min(Duration::from_millis(250))) {
            Ok(line) => {
                if let Some(url) = extract_cloudflared_url(&line) {
                    return Ok((child, url));
                }
                push_tail(&mut tail, line);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Ok(Some(status)) = child.try_wait() {
                    while let Ok(line) = rx.try_recv() {
                        push_tail(&mut tail, line);
                    }
                    let detail = if tail.is_empty() {
                        tr!("código {status}", "code {status}")
                    } else {
                        tail.join(" | ")
                    };
                    return Err(tr!("O cloudflared encerrou inesperadamente: {detail}", "cloudflared exited unexpectedly: {detail}"));
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let status = child
                    .wait()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|_| "desconhecido".into());
                let detail = if tail.is_empty() {
                    tr!("código {status}", "code {status}")
                } else {
                    tail.join(" | ")
                };
                return Err(tr!("O cloudflared encerrou antes de publicar o túnel: {detail}", "cloudflared exited before publishing the tunnel: {detail}"));
            }
        }
    }
}

fn start_ngrok(port: u16) -> Result<(Child, String), String> {
    let tool = ai::find_tool("ngrok").ok_or_else(|| {
        ts!("O comando `ngrok` não foi encontrado. Instale-o e configure seu authtoken.", "The command `ngrok` was not found. Install it and set your authtoken.").to_string()
    })?;
    let port_str = port.to_string();
    let args = ["http", port_str.as_str()];
    let mut cmd = tool.runner.build(None, &tool.path, &args);
    cmd.stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);

    let mut child = cmd
        .spawn()
        .map_err(|e| tr!("Não foi possível iniciar o ngrok: {e}", "Could not start ngrok: {e}"))?;
    let rx = child.stderr.take().map(spawn_stderr_reader);

    let agent = ngrok_agent();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut tail = Vec::new();

    loop {
        if let Some(ref rx) = rx {
            while let Ok(line) = rx.try_recv() {
                push_tail(&mut tail, line);
            }
        }

        if let Ok(Some(status)) = child.try_wait() {
            if let Some(ref rx) = rx {
                while let Ok(line) = rx.try_recv() {
                    push_tail(&mut tail, line);
                }
            }
            let detail = if tail.is_empty() {
                tr!("código {status}", "code {status}")
            } else {
                tail.join(" | ")
            };
            return Err(tr!("O ngrok encerrou inesperadamente: {detail}", "ngrok exited unexpectedly: {detail}"));
        }

        if let Some(body) = fetch_ngrok_tunnels(&agent) {
            if let Some(url) = extract_ngrok_url(&body, port) {
                return Ok((child, url));
            }
        }

        if Instant::now() >= deadline {
            ai::kill(&mut child);
            let detail = if tail.is_empty() {
                String::new()
            } else {
                tr!(" Detalhes: {}", " Details: {}", tail.join(" | "))
            };
            return Err(tr!(
                "Tempo esgotado (10s) aguardando a URL pública do ngrok em http://127.0.0.1:4040.{detail}", "Timed out (10s) waiting for the ngrok public URL at http://127.0.0.1:4040.{detail}"
            ));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

fn available_providers() -> Vec<TunnelProvider> {
    vec![
        TunnelProvider {
            id: "cloudflared".into(),
            name: "Cloudflare Tunnel".into(),
            available: ai::find_tool("cloudflared").is_some(),
            install_hint: ts!("Instale o cloudflared (winget install Cloudflare.cloudflared / brew install cloudflared / https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/)", "Install cloudflared (winget install Cloudflare.cloudflared / brew install cloudflared / https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/)").into(),
        },
        TunnelProvider {
            id: "ngrok".into(),
            name: "ngrok".into(),
            available: ai::find_tool("ngrok").is_some(),
            install_hint: ts!("Instale o ngrok e autentique com `ngrok config add-authtoken <TOKEN>` (https://ngrok.com/download)", "Install ngrok and authenticate with `ngrok config add-authtoken <TOKEN>` (https://ngrok.com/download)").into(),
        },
    ]
}

fn stop_port(port: u16) {
    let existing = TUNNELS.lock().unwrap().remove(&port);
    if let Some(mut proc) = existing {
        proc.stopping.store(true, Ordering::Relaxed);
        ai::kill(&mut proc.child);
    }
}

/// Encerra todos os túneis ativos (chamado ao fechar o aplicativo).
pub fn shutdown_all() {
    let procs: Vec<TunnelProc> = {
        let mut map = TUNNELS.lock().unwrap();
        map.drain().map(|(_, p)| p).collect()
    };
    for mut proc in procs {
        proc.stopping.store(true, Ordering::Relaxed);
        ai::kill(&mut proc.child);
    }
}

/// Lista os provedores de túnel suportados e se estão disponíveis no sistema.
#[tauri::command]
pub async fn tunnel_providers() -> Result<Vec<TunnelProvider>, String> {
    tauri::async_runtime::spawn_blocking(available_providers)
        .await
        .map_err(|e| e.to_string())
}

/// Lista os túneis ativos no momento, removendo processos que já tenham encerrado.
#[tauri::command]
pub fn tunnel_list() -> Vec<ActiveTunnel> {
    let mut map = TUNNELS.lock().unwrap();
    map.retain(|_, proc| matches!(proc.child.try_wait(), Ok(None)));
    let mut list: Vec<ActiveTunnel> = map.values().map(|p| p.info.clone()).collect();
    list.sort_by_key(|t| t.port);
    list
}

/// Inicia um túnel público para `127.0.0.1:{port}` usando `cloudflared` ou `ngrok`.
#[tauri::command]
pub async fn tunnel_start(
    app: State<'_, App>,
    port: u16,
    provider: String,
    project_id: Option<i64>,
) -> Result<ActiveTunnel, String> {
    blocking(app, move |_| {
        if port == 0 {
            return Err(ts!("Porta inválida para túnel (use 1 a 65535)", "Invalid port for the tunnel (use 1 to 65535)").into());
        }
        if provider != "cloudflared" && provider != "ngrok" {
            return Err(ts!("Provedor de túnel inválido (use `cloudflared` ou `ngrok`)", "Invalid tunnel provider (use `cloudflared` or `ngrok`)").into());
        }

        // Se já houver um túnel na mesma porta, encerra antes de abrir o novo.
        stop_port(port);

        let (child, public_url) = match provider.as_str() {
            "cloudflared" => start_cloudflared(port)?,
            "ngrok" => start_ngrok(port)?,
            _ => unreachable!(),
        };

        let info = ActiveTunnel {
            port,
            provider,
            public_url,
            project_id,
        };
        let proc = TunnelProc {
            child,
            info: info.clone(),
            stopping: Arc::new(AtomicBool::new(false)),
        };
        let displaced = TUNNELS.lock().unwrap().insert(port, proc);
        if let Some(mut old) = displaced {
            old.stopping.store(true, Ordering::Relaxed);
            ai::kill(&mut old.child);
        }
        Ok(info)
    })
    .await
}

/// Encerra o túnel ativo na porta informada.
#[tauri::command]
pub async fn tunnel_stop(port: u16) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || stop_port(port))
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrai_url_do_cloudflared() {
        let log = "2025-05-01T12:00:00Z INF |  https://gentle-river-1234.trycloudflare.com  |";
        assert_eq!(
            extract_cloudflared_url(log).as_deref(),
            Some("https://gentle-river-1234.trycloudflare.com")
        );

        let with_slash = "Your quick Tunnel has been created! Visit it at https://alpha9-beta.trycloudflare.com/ now";
        assert_eq!(
            extract_cloudflared_url(with_slash).as_deref(),
            Some("https://alpha9-beta.trycloudflare.com")
        );

        assert_eq!(extract_cloudflared_url("http://insecure.trycloudflare.com"), None);
        assert_eq!(extract_cloudflared_url("https://.trycloudflare.com"), None);
        assert_eq!(extract_cloudflared_url("https://evil.trycloudflare.com.example.org"), None);
        assert_eq!(extract_cloudflared_url("sem url nesta linha"), None);
    }

    #[test]
    fn extrai_url_do_ngrok_preferindo_https_e_filtrando_porta() {
        let json = r#"{
            "tunnels": [
                {
                    "name": "other",
                    "public_url": "https://other-3000.ngrok-free.app",
                    "config": { "addr": "http://localhost:3000" }
                },
                {
                    "name": "web (http)",
                    "public_url": "http://web-8000.ngrok-free.app",
                    "config": { "addr": "http://127.0.0.1:8000" }
                },
                {
                    "name": "web",
                    "public_url": "https://web-8000.ngrok-free.app",
                    "config": { "addr": "http://127.0.0.1:8000" }
                }
            ]
        }"#;
        assert_eq!(
            extract_ngrok_url(json, 8000).as_deref(),
            Some("https://web-8000.ngrok-free.app")
        );
        assert_eq!(
            extract_ngrok_url(json, 3000).as_deref(),
            Some("https://other-3000.ngrok-free.app")
        );
        assert_eq!(extract_ngrok_url(json, 9000), None);

        // Fallback quando apenas HTTP está disponível.
        let only_http = r#"{"tunnels":[{"public_url":"http://demo.ngrok.io","config":{"addr":"localhost:5173"}}]}"#;
        assert_eq!(
            extract_ngrok_url(only_http, 5173).as_deref(),
            Some("http://demo.ngrok.io")
        );

        // Fixture mínima sem config.addr ainda prefere https.
        let minimal = r#"{"tunnels":[{"public_url":"http://a.ngrok.io"},{"public_url":"https://a.ngrok.io"}]}"#;
        assert_eq!(extract_ngrok_url(minimal, 80).as_deref(), Some("https://a.ngrok.io"));
        assert_eq!(extract_ngrok_url("json invalido", 80), None);
    }
}
