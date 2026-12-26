//! Limites de uso das assinaturas (janelas de 5 h e semanal) das IAs autenticadas por login.
//!
//! - Codex: pergunta ao `codex app-server` (não envia mensagem a modelo, não gasta cota). Se
//!   falhar, usa os `rate_limits` que o CLI grava nos eventos `token_count` das sessões locais.
//! - Claude Code e Cursor: consulta o mesmo endpoint de uso que o CLI consulta, com o token de
//!   login guardado por ele. Os endpoints não são documentados. O token só é lido e enviado ao
//!   próprio provedor, nunca renovado, gravado ou devolvido ao frontend.

use super::{collect_cli_files, home_dirs, now_unix, parse_iso_epoch_secs, CliKind};
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LimitWindow {
    pub label: String,
    pub used_percent: f64,
    /// Instante do reset, em segundos desde a época. Ausente se a janela ainda não começou.
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProviderLimits {
    pub id: &'static str,
    pub name: &'static str,
    pub plan: Option<String>,
    pub windows: Vec<LimitWindow>,
    pub read_at: Option<i64>,
    pub error: Option<String>,
}

impl ProviderLimits {
    fn failed(id: &'static str, name: &'static str, error: impl Into<String>) -> Self {
        Self { id, name, plan: None, windows: Vec::new(), read_at: None, error: Some(error.into()) }
    }
}

const CLAUDE: (&str, &str) = ("claude", "Claude Code");
const CODEX: (&str, &str) = ("codex", "OpenAI Codex");
const CURSOR: (&str, &str) = ("cursor", "Cursor");

fn codex_window_label(minutes: i64) -> String {
    match minutes {
        300 => ts!("5 horas", "5 hours").into(),
        10_080 => ts!("Semanal", "Weekly").into(),
        m if m > 0 && m % 1_440 == 0 => tr!("{} dias", "{} days", m / 1_440),
        m if m > 0 && m % 60 == 0 => tr!("{} horas", "{} hours", m / 60),
        m => format!("{m} min"),
    }
}

fn parse_codex_line(line: &str) -> Option<ProviderLimits> {
    if !line.contains("rate_limits") {
        return None;
    }
    let val: Value = serde_json::from_str(line).ok()?;
    if val.pointer("/payload/type")?.as_str()? != "token_count" {
        return None;
    }
    let limits = val.pointer("/payload/rate_limits")?;
    if limits.get("limit_id").and_then(Value::as_str).is_some_and(|id| id != "codex") {
        return None;
    }
    let read_at = parse_iso_epoch_secs(val.get("timestamp")?.as_str()?)?;
    let mut windows = Vec::new();
    for key in ["primary", "secondary"] {
        let Some(w) = limits.get(key) else { continue };
        let Some(used) = w.get("used_percent").and_then(Value::as_f64) else { continue };
        let resets_at = w.get("resets_at").and_then(Value::as_i64).or_else(|| {
            w.get("resets_in_seconds").and_then(Value::as_i64).map(|s| read_at + s)
        });
        windows.push(LimitWindow {
            label: codex_window_label(w.get("window_minutes").and_then(Value::as_i64).unwrap_or(0)),
            used_percent: used,
            resets_at,
        });
    }
    if windows.is_empty() {
        return None;
    }
    Some(ProviderLimits {
        id: CODEX.0,
        name: CODEX.1,
        plan: limits.get("plan_type").and_then(Value::as_str).map(str::to_string),
        windows,
        read_at: Some(read_at),
        error: None,
    })
}

fn codex_limits_in(roots: &[PathBuf]) -> ProviderLimits {
    let mut files = Vec::new();
    for root in roots {
        collect_cli_files(root, CliKind::Codex, "jsonl", None, 0, 5, &mut files);
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let mut best: Option<ProviderLimits> = None;
    for (mtime, _, path) in files.into_iter().take(40) {
        // Arquivo modificado antes da melhor leitura não pode ter uma mais nova.
        if best.as_ref().and_then(|b| b.read_at).is_some_and(|t| mtime < t) {
            break;
        }
        let Ok(file) = fs::File::open(&path) else { continue };
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            if let Some(found) = parse_codex_line(&line) {
                if best.as_ref().is_none_or(|b| found.read_at >= b.read_at) {
                    best = Some(found);
                }
            }
        }
    }
    best.unwrap_or_else(|| {
        ProviderLimits::failed(CODEX.0, CODEX.1, ts!("Nenhuma leitura encontrada. Use o Codex CLI logado uma vez e atualize.", "No reading found. Use the signed-in Codex CLI once and refresh."))
    })
}

fn parse_codex_live(result: &Value, now: i64) -> Option<ProviderLimits> {
    let limits = result.get("rateLimits")?;
    let windows: Vec<LimitWindow> = ["primary", "secondary"]
        .into_iter()
        .filter_map(|key| {
            let w = limits.get(key)?;
            Some(LimitWindow {
                label: codex_window_label(w.get("windowDurationMins").and_then(Value::as_i64).unwrap_or(0)),
                used_percent: w.get("usedPercent")?.as_f64()?,
                resets_at: w.get("resetsAt").and_then(Value::as_i64),
            })
        })
        .collect();
    if windows.is_empty() {
        return None;
    }
    Some(ProviderLimits {
        id: CODEX.0,
        name: CODEX.1,
        plan: limits.get("planType").and_then(Value::as_str).map(str::to_string),
        windows,
        read_at: Some(now),
        error: None,
    })
}

#[cfg(unix)]
fn fetch_codex_live() -> Option<ProviderLimits> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut command = Command::new("bash");
    command
        .arg("-c")
        .arg(format!("{}exec codex app-server", crate::ai::prelude()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::appimage::clean(&mut command);
    let mut child = command.spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            if tx.send(message).is_err() {
                break;
            }
        }
    });

    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let wait_for = |id: i64| -> Option<Value> {
        loop {
            let message = rx.recv_timeout(deadline.checked_duration_since(std::time::Instant::now())?).ok()?;
            if message.get("id").and_then(Value::as_i64) == Some(id) {
                return message.get("result").cloned();
            }
        }
    };
    let result = (|| {
        writeln!(stdin, r#"{{"id":1,"method":"initialize","params":{{"clientInfo":{{"name":"sheepdesk","version":"{}"}}}}}}"#, env!("CARGO_PKG_VERSION")).ok()?;
        wait_for(1)?;
        writeln!(stdin, r#"{{"method":"initialized"}}"#).ok()?;
        writeln!(stdin, r#"{{"id":2,"method":"account/rateLimits/read"}}"#).ok()?;
        wait_for(2)
    })();
    let _ = child.kill();
    let _ = child.wait();
    parse_codex_live(&result?, now_unix())
}

#[cfg(not(unix))]
fn fetch_codex_live() -> Option<ProviderLimits> {
    None
}

fn codex_limits() -> ProviderLimits {
    fetch_codex_live().unwrap_or_else(|| {
        let roots: Vec<PathBuf> =
            home_dirs().iter().map(|h| h.join(".codex").join("sessions")).collect();
        codex_limits_in(&roots)
    })
}

fn parse_claude_windows(body: &Value) -> Vec<LimitWindow> {
    [
        ("five_hour", ts!("5 horas", "5 hours")),
        ("seven_day", ts!("Semanal", "Weekly")),
        ("seven_day_opus", ts!("Semanal · Opus", "Weekly · Opus")),
        ("seven_day_sonnet", ts!("Semanal · Sonnet", "Weekly · Sonnet")),
    ]
    .into_iter()
    .filter_map(|(key, label)| {
        let w = body.get(key)?;
        Some(LimitWindow {
            label: label.into(),
            used_percent: w.get("utilization")?.as_f64()?,
            resets_at: w.get("resets_at").and_then(Value::as_str).and_then(parse_iso_epoch_secs),
        })
    })
    .collect()
}

/// `(token, plano, expiração em ms)` a partir do conteúdo de `.credentials.json`.
fn parse_claude_credentials(raw: &str) -> Option<(String, Option<String>, Option<i64>)> {
    let val: Value = serde_json::from_str(raw).ok()?;
    let oauth = val.get("claudeAiOauth")?;
    let token = oauth.get("accessToken")?.as_str().filter(|t| !t.is_empty())?.to_string();
    Some((
        token,
        oauth.get("subscriptionType").and_then(Value::as_str).map(str::to_string),
        oauth.get("expiresAt").and_then(Value::as_i64),
    ))
}

fn claude_credentials_path() -> Option<PathBuf> {
    let custom = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    custom
        .into_iter()
        .chain(home_dirs().into_iter().map(|h| h.join(".claude")))
        .map(|dir| dir.join(".credentials.json"))
        .find(|p| Path::is_file(p))
}

fn fetch_claude_limits() -> ProviderLimits {
    let fail = |msg: String| ProviderLimits::failed(CLAUDE.0, CLAUDE.1, msg);
    let Some((token, plan, expires_ms)) = claude_credentials_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|raw| parse_claude_credentials(&raw))
    else {
        return fail(ts!("Login do Claude Code não encontrado nesta máquina.", "Claude Code login not found on this machine.").into());
    };
    let now = now_unix();
    let expired = ts!("O login do Claude Code expirou. Abra o Claude Code para renová-lo e atualize.", "The Claude Code login expired. Open Claude Code to renew it and refresh.");
    if expires_ms.is_some_and(|ms| ms / 1_000 <= now) {
        return fail(expired.into());
    }
    let response = crate::http::agent()
        .get("https://api.anthropic.com/api/oauth/usage")
        .config()
        .timeout_global(Some(Duration::from_secs(15)))
        .max_redirects(0)
        .build()
        .header("Authorization", &format!("Bearer {token}"))
        .header("anthropic-beta", "oauth-2025-04-20")
        .call();
    let mut response = match response {
        Ok(r) => r,
        Err(_) => return fail(ts!("Não foi possível consultar os limites do Claude. Verifique a conexão.", "Could not check the Claude limits. Check the connection.").into()),
    };
    match response.status().as_u16() {
        200 => {}
        401 | 403 => return fail(expired.into()),
        429 => return fail(ts!("Muitas consultas seguidas. Tente de novo em alguns minutos.", "Too many checks in a row. Try again in a few minutes.").into()),
        code => return fail(tr!("A consulta de limites do Claude respondeu {code}.", "The Claude limits check responded {code}.")),
    }
    let body: Option<Value> = response
        .body_mut()
        .read_to_string()
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    let windows = body.as_ref().map(parse_claude_windows).unwrap_or_default();
    if windows.is_empty() {
        return fail(ts!("A resposta de limites do Claude veio em um formato desconhecido.", "The Claude limits response came in an unknown format.").into());
    }
    ProviderLimits { id: CLAUDE.0, name: CLAUDE.1, plan, windows, read_at: Some(now), error: None }
}

fn parse_cursor_windows(body: &Value) -> Vec<LimitWindow> {
    let Some(plan) = body.get("planUsage") else { return Vec::new() };
    // int64 vem como texto no JSON do protobuf, em milissegundos.
    let resets_at = body
        .get("billingCycleEnd")
        .and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))
        .filter(|ms| *ms > 0)
        .map(|ms| ms / 1_000);
    let spent = plan.get("includedSpend").and_then(Value::as_f64).unwrap_or(0.0);
    let limit = plan.get("limit").and_then(Value::as_f64).unwrap_or(0.0);
    let total = plan
        .get("totalPercentUsed")
        .and_then(Value::as_f64)
        .or_else(|| (limit > 0.0).then(|| spent / limit * 100.0));
    [
        (ts!("Mensal · incluído", "Monthly · included"), total),
        (ts!("Mensal · Auto", "Monthly · Auto"), plan.get("autoPercentUsed").and_then(Value::as_f64)),
        (ts!("Mensal · modelos por API", "Monthly · API models"), plan.get("apiPercentUsed").and_then(Value::as_f64)),
    ]
    .into_iter()
    .filter_map(|(label, used)| {
        Some(LimitWindow { label: label.into(), used_percent: used?, resets_at })
    })
    .collect()
}

fn cursor_token() -> Option<String> {
    let mut dirs = Vec::new();
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        dirs.push(PathBuf::from(xdg).join("cursor"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("Cursor"));
    }
    dirs.extend(home_dirs().into_iter().map(|h| h.join(".config").join("cursor")));
    dirs.into_iter().find_map(|dir| {
        let val: Value = serde_json::from_str(&fs::read_to_string(dir.join("auth.json")).ok()?).ok()?;
        Some(val.get("accessToken")?.as_str().filter(|t| !t.is_empty())?.to_string())
    })
}

fn cursor_call(token: &str, method: &str) -> Result<Value, Option<u16>> {
    let mut response = crate::http::agent()
        .post(&format!("https://api2.cursor.sh/aiserver.v1.DashboardService/{method}"))
        .config()
        .timeout_global(Some(Duration::from_secs(15)))
        .max_redirects(0)
        .build()
        .header("Authorization", &format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .header("Connect-Protocol-Version", "1")
        .send("{}")
        .map_err(|_| None)?;
    let code = response.status().as_u16();
    if code != 200 {
        return Err(Some(code));
    }
    response
        .body_mut()
        .read_to_string()
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .ok_or(Some(code))
}

fn fetch_cursor_limits() -> ProviderLimits {
    let fail = |msg: String| ProviderLimits::failed(CURSOR.0, CURSOR.1, msg);
    let Some(token) = cursor_token() else {
        return fail(ts!("Login do Cursor CLI não encontrado nesta máquina.", "Cursor CLI login not found on this machine.").into());
    };
    let body = match cursor_call(&token, "GetCurrentPeriodUsage") {
        Ok(body) => body,
        Err(None) => return fail(ts!("Não foi possível consultar os limites do Cursor. Verifique a conexão.", "Could not check the Cursor limits. Check the connection.").into()),
        Err(Some(401 | 403)) => return fail(ts!("O login do Cursor expirou. Rode `cursor-agent login` e atualize.", "The Cursor login expired. Run `cursor-agent login` and refresh.").into()),
        Err(Some(429)) => return fail(ts!("Muitas consultas seguidas. Tente de novo em alguns minutos.", "Too many checks in a row. Try again in a few minutes.").into()),
        Err(Some(200)) => return fail(ts!("A resposta de limites do Cursor veio em um formato desconhecido.", "The Cursor limits response came in an unknown format.").into()),
        Err(Some(code)) => return fail(tr!("A consulta de limites do Cursor respondeu {code}.", "The Cursor limits check responded {code}.")),
    };
    let windows = parse_cursor_windows(&body);
    if windows.is_empty() {
        return fail(ts!("O Cursor não informou limites de uso para este plano.", "Cursor did not report usage limits for this plan.").into());
    }
    let plan = cursor_call(&token, "GetPlanInfo").ok().and_then(|v| {
        Some(v.pointer("/planInfo/planName")?.as_str()?.to_string())
    });
    ProviderLimits { id: CURSOR.0, name: CURSOR.1, plan, windows, read_at: Some(now_unix()), error: None }
}

type Cache = Mutex<Option<ProviderLimits>>;

/// Evita consultar os endpoints a cada troca de aba.
fn cached(cache: &Cache, force: bool, fetch: fn() -> ProviderLimits) -> ProviderLimits {
    let mut cache = cache.lock().unwrap();
    if let Some(hit) = cache.as_ref() {
        if !force && hit.read_at.is_some_and(|t| now_unix() - t < 60) {
            return hit.clone();
        }
    }
    let fresh = fetch();
    if fresh.error.is_none() {
        *cache = Some(fresh.clone());
    }
    fresh
}

fn claude_cached(force: bool) -> ProviderLimits {
    static CACHE: Cache = Mutex::new(None);
    cached(&CACHE, force, fetch_claude_limits)
}

/// As janelas do Claude e quando foram lidas. `None`: não deu para consultar.
pub fn claude_now() -> Option<(Vec<LimitWindow>, i64)> {
    let read = claude_cached(false);
    read.read_at.filter(|_| read.error.is_none()).map(|at| (read.windows, at))
}

#[tauri::command]
pub async fn ai_subscription_limits(force: bool) -> Result<Vec<ProviderLimits>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        static CODEX_CACHE: Cache = Mutex::new(None);
        static CURSOR_CACHE: Cache = Mutex::new(None);
        std::thread::scope(|scope| {
            let cursor = scope.spawn(|| cached(&CURSOR_CACHE, force, fetch_cursor_limits));
            let codex = scope.spawn(|| cached(&CODEX_CACHE, force, codex_limits));
            let claude = claude_cached(force);
            let codex = codex.join().unwrap_or_else(|_| {
                ProviderLimits::failed(CODEX.0, CODEX.1, ts!("Falha ao consultar os limites do Codex.", "Failed to check the Codex limits."))
            });
            let cursor = cursor.join().unwrap_or_else(|_| {
                ProviderLimits::failed(CURSOR.0, CURSOR.1, ts!("Falha ao consultar os limites do Cursor.", "Failed to check the Cursor limits."))
            });
            vec![claude, codex, cursor]
        })
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn le_janelas_do_codex() {
        let line = r#"{"timestamp":"2026-04-01T12:00:00Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"limit_id":"codex","plan_type":"plus","primary":{"used_percent":11.0,"window_minutes":300,"resets_at":1775060000},"secondary":{"used_percent":45.0,"window_minutes":10080,"resets_in_seconds":60}}}}"#;
        let got = parse_codex_line(line).unwrap();
        assert_eq!(got.plan.as_deref(), Some("plus"));
        assert_eq!(got.windows[0], LimitWindow { label: "5 horas".into(), used_percent: 11.0, resets_at: Some(1775060000) });
        assert_eq!(got.windows[1], LimitWindow { label: "Semanal".into(), used_percent: 45.0, resets_at: Some(got.read_at.unwrap() + 60) });
        assert!(parse_codex_line(r#"{"payload":{"type":"token_count","rate_limits":null}}"#).is_none());
    }

    #[test]
    fn le_janelas_do_claude_ignorando_as_nulas() {
        let body = json!({
            "five_hour": {"utilization": 23.5, "resets_at": "2024-02-29T12:30:45Z"},
            "seven_day": {"utilization": 61, "resets_at": null},
            "seven_day_opus": null
        });
        assert_eq!(
            parse_claude_windows(&body),
            vec![
                LimitWindow { label: "5 horas".into(), used_percent: 23.5, resets_at: Some(1709209845) },
                LimitWindow { label: "Semanal".into(), used_percent: 61.0, resets_at: None },
            ]
        );
    }

    #[test]
    fn le_janelas_do_codex_ao_vivo() {
        let result = json!({"rateLimits": {
            "planType": "plus",
            "primary": {"usedPercent": 99, "windowDurationMins": 300, "resetsAt": 10},
            "secondary": {"usedPercent": 34, "windowDurationMins": 10080, "resetsAt": 20}
        }});
        let got = parse_codex_live(&result, 5).unwrap();
        assert_eq!(got.read_at, Some(5));
        assert_eq!(got.windows[0], LimitWindow { label: "5 horas".into(), used_percent: 99.0, resets_at: Some(10) });
        assert_eq!(got.windows[1], LimitWindow { label: "Semanal".into(), used_percent: 34.0, resets_at: Some(20) });
        assert!(parse_codex_live(&json!({}), 5).is_none());
    }

    #[test]
    fn le_janelas_do_cursor() {
        let body = json!({
            "billingCycleEnd": "1709209845000",
            "planUsage": {"includedSpend": 500, "limit": 2000, "autoPercentUsed": 12.5}
        });
        let reset = Some(1709209845);
        assert_eq!(
            parse_cursor_windows(&body),
            vec![
                LimitWindow { label: "Mensal · incluído".into(), used_percent: 25.0, resets_at: reset },
                LimitWindow { label: "Mensal · Auto".into(), used_percent: 12.5, resets_at: reset },
            ]
        );
        assert!(parse_cursor_windows(&json!({})).is_empty());
    }

    #[test]
    fn le_credenciais_do_claude() {
        let raw = r#"{"claudeAiOauth":{"accessToken":"teste","subscriptionType":"max","expiresAt":5}}"#;
        assert_eq!(parse_claude_credentials(raw), Some(("teste".into(), Some("max".into()), Some(5))));
        assert_eq!(parse_claude_credentials("{}"), None);
    }
}
