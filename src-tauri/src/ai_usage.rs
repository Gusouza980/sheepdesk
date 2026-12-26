//! Telemetria de consumo, estimativa de custos e leitura de histórico local das CLIs de IA.

use crate::ai::Usage;
use crate::db::{self, Project};
use crate::{blocking, App};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::State;

pub(crate) mod limits;

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS ai_usage_logs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        project_id INTEGER,
        provider TEXT NOT NULL,
        model TEXT NOT NULL,
        action TEXT NOT NULL,
        input_tokens INTEGER NOT NULL DEFAULT 0,
        output_tokens INTEGER NOT NULL DEFAULT 0,
        cache_read_tokens INTEGER NOT NULL DEFAULT 0,
        cache_write_tokens INTEGER NOT NULL DEFAULT 0,
        cost_usd REAL NOT NULL DEFAULT 0,
        latency_ms INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS ai_budgets (
        key TEXT PRIMARY KEY,
        daily_usd REAL,
        monthly_usd REAL,
        daily_tokens INTEGER,
        monthly_tokens INTEGER,
        window_5h_tokens_limit INTEGER,
        window_7d_tokens_limit INTEGER
    );";

/// Cria as tabelas de telemetria/orçamento e garante migração idempotente das colunas de tokens.
pub fn prepare(db: &Connection) -> Result<(), String> {
    db.execute_batch(SCHEMA).map_err(err)?;
    let existing: HashSet<String> = {
        let mut stmt = db.prepare("PRAGMA table_info(ai_budgets)").map_err(err)?;
        let cols = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        cols
    };
    for col in [
        "daily_tokens",
        "monthly_tokens",
        "window_5h_tokens_limit",
        "window_7d_tokens_limit",
    ] {
        if !existing.contains(col) {
            db.execute(&format!("ALTER TABLE ai_budgets ADD COLUMN {col} INTEGER"), [])
                .map_err(err)?;
        }
    }
    Ok(())
}

/// Sessão local lida dos arquivos `.jsonl`/`.json` do Claude Code, Codex CLI ou Gemini CLI.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub(crate) struct LocalCliSession {
    #[allow(dead_code)]
    pub id: String,
    pub cli: String,
    pub cwd: String,
    #[allow(dead_code)]
    pub title: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cost_usd: f64,
    #[allow(dead_code)]
    pub messages_count: usize,
    pub started_at: i64,
    pub duration_secs: u64,
    pub updated_at: i64,
    /// Arquivo de um subagente: compartilha o `id` da sessão principal.
    pub subagent: bool,
    /// Eventos individuais: `(timestamp, model, input, output, cache_read, cache_write, cost_usd)`.
    pub daily: Vec<(i64, String, u64, u64, u64, u64, f64)>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AiBudget {
    pub daily_usd: Option<f64>,
    pub monthly_usd: Option<f64>,
    pub daily_tokens: Option<u64>,
    pub monthly_tokens: Option<u64>,
    pub window_5h_tokens_limit: Option<u64>,
    pub window_7d_tokens_limit: Option<u64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DailyUsage {
    pub date: String,
    pub requests: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_tokens: u64,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BreakdownRow {
    pub label: String,
    pub requests: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_tokens: u64,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UsageSummary {
    pub days: u32,
    pub total_cost_usd: f64,
    pub today_cost_usd: f64,
    pub today_tokens: u64,
    pub month_cost_usd: f64,
    pub month_tokens: u64,
    pub projected_month_cost_usd: f64,
    pub window_5h_tokens: u64,
    pub window_5h_cost_usd: f64,
    pub window_7d_tokens: u64,
    pub window_7d_cost_usd: f64,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
    pub total_cache_read_tokens: u64,
    pub total_cache_write_tokens: u64,
    pub cache_hit_rate: f64,
    pub total_requests: usize,
    /// Há chave de API cadastrada. Sem ela (e sem gasto via API), a tela esconde os custos.
    pub api_configured: bool,
    pub budget: AiBudget,
    pub by_day: Vec<DailyUsage>,
    pub by_provider: Vec<BreakdownRow>,
    pub by_model: Vec<BreakdownRow>,
    pub by_project: Vec<BreakdownRow>,
    pub by_source: Vec<BreakdownRow>,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Preserva o histórico financeiro quando um projeto é removido do cadastro.
pub fn forget_project(db: &Connection, project_id: i64) -> Result<(), String> {
    db.execute("UPDATE ai_usage_logs SET project_id = NULL WHERE project_id = ?1", [project_id])
        .map(|_| ())
        .map_err(err)
}

fn is_o_series(m: &str, name: &str) -> bool {
    m == name
        || m.starts_with(&format!("{name}-"))
        || m.contains(&format!("-{name}"))
        || m.contains(&format!("/{name}"))
}

/// Preços de tabela da API da Anthropic, em USD por milhão de tokens:
/// `(entrada, saída, leitura de cache, escrita de cache de 5 min)`.
/// Aliases sem versão ("opus", "sonnet"...) usam o modelo atual da família.
fn claude_rates(m: &str, prompt_tokens: u64) -> Option<(f64, f64, f64, f64)> {
    let m = m.replace('.', "-");
    let has = |ids: &[&str]| ids.iter().any(|id| m.contains(id));
    let rates = if has(&["fable", "mythos"]) {
        if has(&["fable-5-2", "mythos-5-2"]) || m == "fable" || m == "mythos" {
            (8.0, 40.0, 0.20, 10.0)
        } else {
            (10.0, 50.0, 1.00, 12.50)
        }
    } else if m.contains("opus") {
        if has(&["opus-5-5", "opus-5-6"]) || m == "opus" {
            (4.0, 20.0, 0.20, 5.0)
        } else if has(&["opus-5", "opus-4-5", "opus-4-6", "opus-4-7", "opus-4-8"]) {
            (5.0, 25.0, 0.50, 6.25)
        } else {
            (15.0, 75.0, 1.50, 18.75)
        }
    } else if m.contains("sonnet") {
        if has(&["sonnet-5-5", "sonnet-5-6"]) || m == "sonnet" {
            (2.0, 10.0, 0.10, 2.50)
        } else if m.contains("sonnet-5") {
            (2.0, 10.0, 0.20, 2.50)
        } else {
            (3.0, 15.0, 0.30, 3.75)
        }
    } else if m.contains("haiku") {
        if m.contains("haiku-5-5") || m == "haiku" {
            if prompt_tokens > 100_000 {
                (0.50, 2.50, 0.05, 0.625)
            } else {
                (0.10, 0.50, 0.01, 0.125)
            }
        } else if m.contains("haiku-4-5") {
            (1.0, 5.0, 0.10, 1.25)
        } else {
            (0.80, 4.0, 0.08, 1.00)
        }
    } else {
        return None;
    };
    Some(rates)
}

/// Estima o custo em dólares (USD) a partir do modelo e da contagem de tokens.
pub fn estimate_cost_usd(model: &str, input: u64, output: u64, cache_read: u64, cache_write: u64) -> f64 {
    let m = model.to_ascii_lowercase();
    let (in_rate, out_rate, cache_read_rate, cache_write_rate) = if let Some(rates) =
        claude_rates(&m, input + cache_read + cache_write)
    {
        rates
    } else if m.contains("gpt-4o-mini") || m.contains("gpt-5-mini") || m.contains("o4-mini") || m.contains("o3-mini") {
        (0.15, 0.60, 0.075, 0.0)
    } else if m.contains("gpt-4o") || m.contains("gpt-4.1") || m.contains("gpt-5") || m.contains("codex") {
        (2.50, 10.0, 1.25, 0.0)
    } else if is_o_series(&m, "o1") || is_o_series(&m, "o3") {
        (15.0, 60.0, 0.0, 0.0)
    } else if m.contains("gemini") {
        if m.contains("flash") {
            (0.10, 0.40, 0.0, 0.0)
        } else {
            (1.25, 5.0, 0.0, 0.0)
        }
    } else {
        (2.0, 8.0, 0.20, 0.0)
    };

    (input as f64 * in_rate
        + output as f64 * out_rate
        + cache_read as f64 * cache_read_rate
        + cache_write as f64 * cache_write_rate)
        / 1_000_000.0
}

/// Quando a CLI não devolve contagem de tokens, estima a partir do tamanho de entrada/saída.
pub fn usage_or_estimate(usage: Usage, prompt_chars: usize, output_chars: usize) -> Usage {
    if usage.input_tokens + usage.output_tokens == 0 {
        Usage {
            input_tokens: (prompt_chars as u64 / 4).max(1),
            output_tokens: (output_chars as u64 / 4).max(1),
            cache_read_tokens: usage.cache_read_tokens,
            cache_write_tokens: usage.cache_write_tokens,
        }
    } else {
        usage
    }
}

/// Registra uma chamada de IA no histórico SQLite sem interromper o fluxo em caso de falha.
pub fn record_usage(
    db: &Connection,
    project_id: Option<i64>,
    provider: &str,
    model: &str,
    action: &str,
    usage: Usage,
    latency_ms: u64,
) {
    record_usage_at(db, project_id, provider, model, action, usage, latency_ms, now_unix());
}

/// Quem respondeu e quanto gastou.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Spent {
    pub provider: String,
    pub model: String,
    pub usage: Usage,
    /// A ferramenta não informou o consumo: os tokens saem do tamanho do texto.
    pub estimated: bool,
}

impl Spent {
    /// O custo pela tabela de preços. Chamada pelo login da ferramenta sai da assinatura: não tem.
    pub(crate) fn cost_usd(&self) -> f64 {
        if is_login_provider(&self.provider) {
            return 0.0;
        }
        let u = self.usage;
        estimate_cost_usd(&self.model, u.input_tokens, u.output_tokens, u.cache_read_tokens, u.cache_write_tokens)
    }
}

/// `ask_measured` para quem só precisa da resposta.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ask_tracked(
    db: &Mutex<Connection>,
    project_id: Option<i64>,
    provider_id: &str,
    model: &str,
    effort: &str,
    action_label: &str,
    system: &str,
    user: &str,
    context: &crate::ai::Context,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize),
    fallback: Option<(&str, &str)>,
) -> Result<String, String> {
    ask_measured(db, project_id, provider_id, model, effort, action_label, system, user, context, cancel, progress, fallback).map(|(answer, _)| answer)
}

/// Executa `ai::ask_with_usage` (com fallback automático em caso de cota/rate limit),
/// mede latência e registra consumo/custo no SQLite.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ask_measured(
    db: &Mutex<Connection>,
    project_id: Option<i64>,
    provider_id: &str,
    model: &str,
    effort: &str,
    action_label: &str,
    system: &str,
    user: &str,
    context: &crate::ai::Context,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize),
    fallback: Option<(&str, &str)>,
) -> Result<(String, Spent), String> {
    let started = Instant::now();
    let (answer, raw_usage, used_provider, used_model, used_action, elapsed_ms) =
        match crate::ai::ask_with_usage(provider_id, model, effort, system, user, context, cancel, progress) {
            Ok((answer, raw_usage)) => {
                let effective_model = if model.trim().is_empty() {
                    provider_id.trim().to_string()
                } else {
                    model.trim().to_string()
                };
                (
                    answer,
                    raw_usage,
                    provider_id.trim().to_string(),
                    effective_model,
                    action_label.to_string(),
                    started.elapsed().as_millis() as u64,
                )
            }
            Err(primary_err) => {
                let can_fallback = !cancel.load(Ordering::Relaxed)
                    && crate::assistant::is_quota_or_rate_limit_error(&primary_err);
                if can_fallback {
                    if let Some((fb_provider, fb_model)) = fallback {
                        let fb_provider = fb_provider.trim();
                        let fb_model = fb_model.trim();
                        if !fb_provider.is_empty()
                            && (fb_provider != provider_id.trim() || fb_model != model.trim())
                        {
                            let fb_started = Instant::now();
                            match crate::ai::ask_with_usage(
                                fb_provider,
                                fb_model,
                                "",
                                system,
                                user,
                                context,
                                cancel,
                                progress,
                            ) {
                                Ok((answer, raw_usage)) => {
                                    let effective_fb_model = if fb_model.is_empty() {
                                        fb_provider.to_string()
                                    } else {
                                        fb_model.to_string()
                                    };
                                    let fb_action = if action_label.trim().is_empty() {
                                        "fallback".to_string()
                                    } else {
                                        format!("{action_label}_fallback")
                                    };
                                    (
                                        answer,
                                        raw_usage,
                                        fb_provider.to_string(),
                                        effective_fb_model,
                                        fb_action,
                                        fb_started.elapsed().as_millis() as u64,
                                    )
                                }
                                Err(fb_err) => {
                                    return Err(tr!(
                                        "Provedor principal ({provider_id}) atingiu cota/rate limit ({primary_err}); fallback ({fb_provider}) também falhou: {fb_err}", "The main provider ({provider_id}) hit its quota/rate limit ({primary_err}); the fallback ({fb_provider}) also failed: {fb_err}"
                                    ));
                                }
                            }
                        } else {
                            return Err(primary_err);
                        }
                    } else {
                        return Err(primary_err);
                    }
                } else {
                    return Err(primary_err);
                }
            }
        };

    let estimated = raw_usage.input_tokens + raw_usage.output_tokens == 0;
    let resolved_usage = usage_or_estimate(raw_usage, system.len() + user.len(), answer.len());
    if let Ok(conn) = db.lock() {
        record_usage(
            &conn,
            project_id,
            &used_provider,
            &used_model,
            &used_action,
            resolved_usage,
            elapsed_ms,
        );
    }
    Ok((answer, Spent { provider: used_provider, model: used_model, usage: resolved_usage, estimated }))
}

fn record_usage_at(
    db: &Connection,
    project_id: Option<i64>,
    provider: &str,
    model: &str,
    action: &str,
    usage: Usage,
    latency_ms: u64,
    created_at: i64,
) {
    let cost_usd = estimate_cost_usd(
        model,
        usage.input_tokens,
        usage.output_tokens,
        usage.cache_read_tokens,
        usage.cache_write_tokens,
    );
    let _ = db.execute(
        "INSERT INTO ai_usage_logs (
            project_id, provider, model, action,
            input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
            cost_usd, latency_ms, created_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            project_id,
            provider,
            model,
            action,
            usage.input_tokens as i64,
            usage.output_tokens as i64,
            usage.cache_read_tokens as i64,
            usage.cache_write_tokens as i64,
            cost_usd,
            latency_ms as i64,
            created_at,
        ],
    );
}

// ---------------------------------------------------------------- datas ISO-8601 UTC

/// Converte timestamp ISO-8601 (`YYYY-MM-DDTHH:MM:SS[.fff][Z|+HH:MM|-HH:MM]`) em epoch Unix UTC.
fn parse_iso_epoch_secs(iso: &str) -> Option<i64> {
    let trimmed = iso.trim();
    let (date, rest) = trimmed.split_once('T')?;

    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    if d.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let (hms_and_frac, tz_offset_secs) = if let Some(base) = rest.strip_suffix('Z') {
        (base, 0_i64)
    } else if let Some(pos) = rest.rfind(['+', '-']) {
        let (base, tz) = rest.split_at(pos);
        let sign = if tz.starts_with('-') { -1_i64 } else { 1_i64 };
        let tz_digits = &tz[1..];
        let (oh, om) = if let Some((h, m)) = tz_digits.split_once(':') {
            (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?)
        } else if tz_digits.len() == 4 {
            (tz_digits[..2].parse::<i64>().ok()?, tz_digits[2..].parse::<i64>().ok()?)
        } else {
            return None;
        };
        if !(0..=23).contains(&oh) || !(0..=59).contains(&om) {
            return None;
        }
        (base, sign * (oh * 3_600 + om * 60))
    } else {
        (rest, 0_i64)
    };

    let hms = hms_and_frac.split_once('.').map_or(hms_and_frac, |(t, _)| t);
    let mut t = hms.split(':');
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
    Some(days * 86_400 + hour * 3_600 + min * 60 + sec - tz_offset_secs)
}

/// Converte epoch Unix UTC em `(ano, mês, dia)`.
fn ymd_from_unix(secs: i64) -> (i64, i64, i64) {
    let z = secs.div_euclid(86_400) + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m, d)
}

/// Converte epoch Unix UTC em data `YYYY-MM-DD`.
fn date_from_unix(secs: i64) -> String {
    let (year, m, d) = ymd_from_unix(secs);
    format!("{year:04}-{m:02}-{d:02}")
}

fn days_in_month(year: i64, month: i64) -> u32 {
    let is_leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

// ---------------------------------------------------------------- leitura de logs locais das CLIs

#[derive(Clone, Copy)]
enum CliKind {
    Claude,
    Codex,
    Gemini,
}

fn home_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |p: PathBuf| {
        if !p.as_os_str().is_empty() && seen.insert(p.clone()) {
            dirs.push(p);
        }
    };

    if let Some(home) = std::env::var_os("HOME") {
        push(PathBuf::from(home));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        push(PathBuf::from(profile));
    }
    #[cfg(windows)]
    {
        for home in wsl_homes() {
            push(home);
        }
    }
    dirs
}

#[cfg(windows)]
fn wsl_homes() -> Vec<PathBuf> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(out) = std::process::Command::new("wsl.exe")
        .args(["-l", "-q"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = if out.stdout.len() >= 2
        && out.stdout.iter().skip(1).step_by(2).filter(|b| **b == 0).count() > out.stdout.len() / 4
    {
        let units: Vec<u16> = out
            .stdout
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let mut homes = Vec::new();
    for distro in text.lines().map(|l| l.trim().trim_matches('\0')).filter(|l| !l.is_empty()) {
        for base in [
            format!(r"\\wsl.localhost\{distro}\home"),
            format!(r"\\wsl$\{distro}\home"),
        ] {
            let Ok(entries) = fs::read_dir(&base) else { continue };
            let mut found = false;
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                    homes.push(entry.path());
                    found = true;
                }
            }
            if found {
                break;
            }
        }
    }
    homes
}

fn collect_cli_files(
    dir: &Path,
    kind: CliKind,
    ext: &str,
    required_parent: Option<&str>,
    depth: usize,
    max_depth: usize,
    out: &mut Vec<(i64, CliKind, PathBuf)>,
) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            if depth < max_depth {
                collect_cli_files(&path, kind, ext, required_parent, depth + 1, max_depth, out);
            }
        } else if ft.is_file() && path.extension().and_then(|e| e.to_str()) == Some(ext) {
            if let Some(req) = required_parent {
                let parent_name = path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str());
                if parent_name != Some(req) {
                    continue;
                }
            }
            let mtime = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            out.push((mtime, kind, path));
        }
    }
}

fn track_ts(min_ts: &mut i64, max_ts: &mut i64, ts: Option<i64>) {
    if let Some(t) = ts.filter(|t| *t > 0) {
        *min_ts = if *min_ts == 0 { t } else { (*min_ts).min(t) };
        *max_ts = (*max_ts).max(t);
    }
}

fn session_duration(min_ts: i64, max_ts: i64) -> (i64, u64) {
    let duration_secs = if min_ts > 0 && max_ts > min_ts {
        max_ts.saturating_sub(min_ts) as u64
    } else {
        0
    };
    (min_ts, duration_secs)
}

fn parse_json_timestamp(v: &Value) -> Option<i64> {
    if let Some(s) = v.as_str() {
        return parse_iso_epoch_secs(s);
    }
    if let Some(n) = v.as_i64() {
        if n <= 0 {
            return None;
        }
        return Some(if n > 10_000_000_000 { n / 1000 } else { n });
    }
    if let Some(f) = v.as_f64() {
        if !f.is_finite() || f <= 0.0 {
            return None;
        }
        let n = f as i64;
        return Some(if n > 10_000_000_000 { n / 1000 } else { n });
    }
    None
}

fn is_ignored_prompt(text: &str) -> bool {
    let t = text.trim();
    t.is_empty()
        || t.starts_with("<command-name>")
        || t.starts_with("<local-command-stdout>")
        || t.starts_with("<system-reminder>")
        || t.starts_with("<environment_context>")
        || t.starts_with("<user_instructions>")
        || t.starts_with("# AGENTS.md")
        || t.starts_with("[Request interrupted")
}

fn truncate_title(text: &str, max_chars: usize) -> String {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = clean.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

fn extract_text_content(content: Option<&Value>) -> Option<String> {
    let content = content?;
    if let Some(s) = content.as_str() {
        return Some(s.to_string());
    }
    if let Some(parts_val) = content.get("parts") {
        return extract_text_content(Some(parts_val));
    }
    let arr = content.as_array()?;
    let mut parts = Vec::new();
    for item in arr {
        let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
        if item_type == "tool_result" {
            continue;
        }
        if let Some(text) = item.get("text").and_then(Value::as_str).or_else(|| item.as_str()) {
            if !is_ignored_prompt(text) {
                parts.push(text);
            }
        }
    }
    if parts.is_empty() { None } else { Some(parts.join(" ")) }
}

struct ClaudeMsg {
    order: usize,
    ts: i64,
    model: String,
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
}

fn parse_claude_session(path: &Path, fallback_mtime: i64) -> Option<LocalCliSession> {
    let file = fs::File::open(path).ok()?;
    let reader = BufReader::new(file);

    let mut session_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string();
    let mut cwd = String::new();
    let mut title = String::new();
    let mut min_ts = 0_i64;
    let mut max_ts = 0_i64;
    let mut user_messages = 0_usize;
    let mut dedup: HashMap<String, ClaudeMsg> = HashMap::new();

    for (line_idx, line) in reader.lines().enumerate() {
        let Ok(line) = line else { continue };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else { continue };

        let ts = val
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_iso_epoch_secs);
        track_ts(&mut min_ts, &mut max_ts, ts);
        if cwd.is_empty() {
            if let Some(c) = val.get("cwd").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                cwd = c.to_string();
            }
        }
        if let Some(sid) = val.get("sessionId").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            session_id = sid.to_string();
        }

        let msg_type = val.get("type").and_then(Value::as_str).unwrap_or("");
        if msg_type == "user" {
            let is_meta = val.get("isMeta").and_then(Value::as_bool).unwrap_or(false);
            if !is_meta {
                if let Some(text) = extract_text_content(val.pointer("/message/content")) {
                    if !is_ignored_prompt(&text) {
                        user_messages += 1;
                        if title.is_empty() {
                            title = truncate_title(&text, 120);
                        }
                    }
                }
            }
        }

        if let Some(usage) = val.pointer("/message/usage").filter(|u| u.is_object()) {
            let input = usage.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
            let output = usage.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
            let cache_read = usage.get("cache_read_input_tokens").and_then(Value::as_u64).unwrap_or(0);
            let cache_write = usage.get("cache_creation_input_tokens").and_then(Value::as_u64).unwrap_or(0);
            let model = val
                .pointer("/message/model")
                .and_then(Value::as_str)
                .unwrap_or("");
            if model == "<synthetic>" && input + output + cache_read + cache_write == 0 {
                continue;
            }
            let key = val
                .pointer("/message/id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| val.get("requestId").and_then(Value::as_str).filter(|s| !s.is_empty()))
                .map(str::to_string)
                .unwrap_or_else(|| format!("line-{line_idx}"));

            let entry = dedup.entry(key).or_insert_with(|| ClaudeMsg {
                order: line_idx,
                ts: 0,
                model: String::new(),
                input: 0,
                output: 0,
                cache_read: 0,
                cache_write: 0,
            });
            if let Some(t) = ts {
                entry.ts = entry.ts.max(t);
            }
            if !model.is_empty() && model != "<synthetic>" {
                entry.model = model.to_string();
            }
            entry.input = entry.input.max(input);
            entry.output = entry.output.max(output);
            entry.cache_read = entry.cache_read.max(cache_read);
            entry.cache_write = entry.cache_write.max(cache_write);
        }
    }

    let mut msgs: Vec<ClaudeMsg> = dedup.into_values().collect();
    msgs.sort_by_key(|m| (m.ts, m.order));

    let updated_at = if max_ts > 0 { max_ts } else { fallback_mtime };
    let mut daily = Vec::new();
    let mut latest_model = String::new();
    let mut total_input = 0_u64;
    let mut total_output = 0_u64;
    let mut total_cache_read = 0_u64;
    let mut total_cache_write = 0_u64;
    let mut total_cost = 0.0_f64;

    for m in msgs {
        if m.input + m.output + m.cache_read + m.cache_write == 0 {
            continue;
        }
        let ev_ts = if m.ts > 0 { m.ts } else { updated_at };
        let ev_model = if m.model.is_empty() { "claude".to_string() } else { m.model };
        let cost = estimate_cost_usd(&ev_model, m.input, m.output, m.cache_read, m.cache_write);
        total_input += m.input;
        total_output += m.output;
        total_cache_read += m.cache_read;
        total_cache_write += m.cache_write;
        total_cost += cost;
        latest_model = ev_model.clone();
        daily.push((ev_ts, ev_model, m.input, m.output, m.cache_read, m.cache_write, cost));
    }

    if daily.is_empty() && title.is_empty() {
        return None;
    }

    let messages_count = user_messages + daily.len();
    let (started_at, duration_secs) = session_duration(min_ts, max_ts);
    Some(LocalCliSession {
        id: session_id,
        cli: "claude".into(),
        cwd,
        title,
        model: latest_model,
        input_tokens: total_input,
        output_tokens: total_output,
        cache_read_tokens: total_cache_read,
        cache_write_tokens: total_cache_write,
        cost_usd: total_cost,
        messages_count,
        started_at,
        duration_secs,
        updated_at,
        subagent: false,
        daily,
    })
}

/// Retorna `(entrada sem cache, entrada em cache, saída)`. No Codex, `input_tokens`
/// já inclui `cached_input_tokens`, então o cache é descontado para não contar duas vezes.
fn read_codex_usage_tuple(u: &Value) -> (u64, u64, u64) {
    let input = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cached = u.get("cached_input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let output = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
    (input.saturating_sub(cached), cached, output)
}

fn parse_codex_session(path: &Path, fallback_mtime: i64) -> Option<LocalCliSession> {
    let file = fs::File::open(path).ok()?;
    let reader = BufReader::new(file);

    let mut session_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string();
    let mut cwd = String::new();
    let mut title = String::new();
    let mut current_model = String::new();
    let mut min_ts = 0_i64;
    let mut max_ts = 0_i64;
    let mut user_messages = 0_usize;
    let mut prev_total: Option<(u64, u64, u64)> = None;
    let mut daily = Vec::new();
    let mut total_input = 0_u64;
    let mut total_output = 0_u64;
    let mut total_cache_read = 0_u64;
    let mut total_cost = 0.0_f64;

    for line in reader.lines() {
        let Ok(line) = line else { continue };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else { continue };

        let ts = val
            .get("timestamp")
            .and_then(Value::as_str)
            .or_else(|| val.pointer("/payload/timestamp").and_then(Value::as_str))
            .and_then(parse_iso_epoch_secs);
        track_ts(&mut min_ts, &mut max_ts, ts);

        if cwd.is_empty() {
            if let Some(c) = val
                .pointer("/payload/cwd")
                .and_then(Value::as_str)
                .or_else(|| val.get("cwd").and_then(Value::as_str))
                .filter(|s| !s.is_empty())
            {
                cwd = c.to_string();
            }
        }

        let top_type = val.get("type").and_then(Value::as_str).unwrap_or("");
        match top_type {
            "session_meta" => {
                if let Some(id) = val.pointer("/payload/id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    session_id = id.to_string();
                }
                if let Some(c) = val.pointer("/payload/cwd").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    cwd = c.to_string();
                }
                if current_model.is_empty() {
                    if let Some(m) = val.pointer("/payload/model").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                        current_model = m.to_string();
                    }
                }
            }
            "turn_context" => {
                if let Some(m) = val.pointer("/payload/model").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    current_model = m.to_string();
                }
            }
            "response_item" => {
                let payload_type = val.pointer("/payload/type").and_then(Value::as_str).unwrap_or("");
                let role = val.pointer("/payload/role").and_then(Value::as_str).unwrap_or("");
                if payload_type == "message" && role == "user" {
                    if let Some(text) = extract_text_content(val.pointer("/payload/content")) {
                        if !is_ignored_prompt(&text) {
                            user_messages += 1;
                            if title.is_empty() {
                                title = truncate_title(&text, 120);
                            }
                        }
                    }
                }
            }
            _ => {}
        }

        let payload_type = val.pointer("/payload/type").and_then(Value::as_str).unwrap_or("");
        if top_type == "event_msg" && payload_type == "user_message" {
            if let Some(msg) = val.pointer("/payload/message").and_then(Value::as_str) {
                if !is_ignored_prompt(msg) {
                    user_messages += 1;
                    if title.is_empty() {
                        title = truncate_title(msg, 120);
                    }
                }
            }
        }

        if (top_type == "event_msg" && payload_type == "token_count") || top_type == "token_count" {
            let Some(info) = val.pointer("/payload/info").or_else(|| val.get("info")).filter(|v| v.is_object()) else {
                continue;
            };
            if let Some(m) = info
                .get("model")
                .or_else(|| info.get("model_name"))
                .or_else(|| val.pointer("/payload/model"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                current_model = m.to_string();
            }

            let total_usage = info.get("total_token_usage").filter(|v| v.is_object());
            let last_usage = info.get("last_token_usage").filter(|v| v.is_object());

            let (d_in, d_cached, d_out) = match (total_usage, last_usage) {
                (Some(tu), Some(lu)) => {
                    let tot = read_codex_usage_tuple(tu);
                    if prev_total == Some(tot) {
                        continue;
                    }
                    prev_total = Some(tot);
                    read_codex_usage_tuple(lu)
                }
                (None, Some(lu)) => read_codex_usage_tuple(lu),
                (Some(tu), None) => {
                    let tot = read_codex_usage_tuple(tu);
                    let delta = match prev_total {
                        Some(p) if tot.0 >= p.0 && tot.1 >= p.1 && tot.2 >= p.2 => {
                            (tot.0 - p.0, tot.1 - p.1, tot.2 - p.2)
                        }
                        _ => tot,
                    };
                    prev_total = Some(tot);
                    delta
                }
                (None, None) => (0, 0, 0),
            };

            if d_in + d_cached + d_out > 0 {
                let ev_ts = ts.unwrap_or_else(|| if max_ts > 0 { max_ts } else { fallback_mtime });
                let ev_model = if current_model.is_empty() {
                    "codex".to_string()
                } else {
                    current_model.clone()
                };
                let cost = estimate_cost_usd(&ev_model, d_in, d_out, d_cached, 0);
                total_input += d_in;
                total_output += d_out;
                total_cache_read += d_cached;
                total_cost += cost;
                daily.push((ev_ts, ev_model, d_in, d_out, d_cached, 0, cost));
            }
        }
    }

    if daily.is_empty() && title.is_empty() {
        return None;
    }

    let updated_at = if max_ts > 0 { max_ts } else { fallback_mtime };
    let messages_count = user_messages + daily.len();
    let (started_at, duration_secs) = session_duration(min_ts, max_ts);
    Some(LocalCliSession {
        id: session_id,
        cli: "codex".into(),
        cwd,
        title,
        model: current_model,
        input_tokens: total_input,
        output_tokens: total_output,
        cache_read_tokens: total_cache_read,
        cache_write_tokens: 0,
        cost_usd: total_cost,
        messages_count,
        started_at,
        duration_secs,
        updated_at,
        subagent: false,
        daily,
    })
}

/// Tenta descobrir o diretório do projeto a partir de `.gemini/tmp/<hash>/`.
fn resolve_gemini_cwd_from_path(path: &Path) -> Option<String> {
    let chats_dir = path.parent()?;
    let hash_dir = if chats_dir.file_name().and_then(|n| n.to_str()) == Some("chats") {
        chats_dir.parent()?
    } else {
        chats_dir
    };

    if let Ok(root_txt) = fs::read_to_string(hash_dir.join(".project_root")) {
        let trimmed = root_txt.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }

    let hash_name = hash_dir.file_name().and_then(|n| n.to_str())?;
    let tmp_dir = hash_dir.parent()?;
    let gemini_dir = tmp_dir.parent()?;
    let projects_raw = fs::read_to_string(gemini_dir.join("projects.json")).ok()?;
    let projects_json: Value = serde_json::from_str(&projects_raw).ok()?;
    if let Some(map) = projects_json.get("projects").and_then(Value::as_object) {
        for (proj_path, slug) in map {
            if slug.as_str() == Some(hash_name) && !proj_path.trim().is_empty() {
                return Some(proj_path.clone());
            }
        }
    }
    if let Some(proj_path) = projects_json.get(hash_name).and_then(Value::as_str) {
        if !proj_path.trim().is_empty() {
            return Some(proj_path.to_string());
        }
    }
    None
}

fn read_gemini_msg_tokens(msg: &Value) -> (u64, u64, u64) {
    if let Some(t) = msg.get("tokens").filter(|v| v.is_object()) {
        let input = t.get("input").and_then(Value::as_u64).unwrap_or(0);
        let output = t.get("output").and_then(Value::as_u64).unwrap_or(0);
        let thoughts = t.get("thoughts").and_then(Value::as_u64).unwrap_or(0);
        let cached = t.get("cached").and_then(Value::as_u64).unwrap_or(0);
        return (input, output + thoughts, cached);
    }
    if let Some(u) = msg.get("usageMetadata").filter(|v| v.is_object()) {
        let input = u.get("promptTokenCount").and_then(Value::as_u64).unwrap_or(0);
        let candidates = u.get("candidatesTokenCount").and_then(Value::as_u64).unwrap_or(0);
        let thoughts = u.get("thoughtsTokenCount").and_then(Value::as_u64).unwrap_or(0);
        let cached = u.get("cachedContentTokenCount").and_then(Value::as_u64).unwrap_or(0);
        return (input, candidates + thoughts, cached);
    }
    (0, 0, 0)
}

fn parse_gemini_session(path: &Path, fallback_mtime: i64) -> Option<LocalCliSession> {
    let raw = fs::read_to_string(path).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;

    let mut session_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string();
    if let Some(sid) = val
        .get("sessionId")
        .or_else(|| val.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        session_id = sid.to_string();
    }

    let mut cwd = val
        .get("cwd")
        .or_else(|| val.get("projectRoot"))
        .or_else(|| val.get("workspace"))
        .or_else(|| val.get("workspaceRoot"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    if cwd.is_empty() {
        cwd = resolve_gemini_cwd_from_path(path).unwrap_or_default();
    }

    let mut min_ts = 0_i64;
    let mut max_ts = 0_i64;
    for key in ["startTime", "lastUpdated", "timestamp", "createdAt", "updatedAt"] {
        track_ts(&mut min_ts, &mut max_ts, val.get(key).and_then(parse_json_timestamp));
    }

    let default_model = val
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("")
        .to_string();

    let messages = val
        .get("messages")
        .or_else(|| val.get("history"))
        .and_then(Value::as_array)
        .or_else(|| val.as_array())?;

    let mut title = String::new();
    let mut latest_model = default_model.clone();
    let mut user_messages = 0_usize;
    let mut model_messages = 0_usize;
    let mut daily = Vec::new();
    let mut total_input = 0_u64;
    let mut total_output = 0_u64;
    let mut total_cache_read = 0_u64;
    let mut total_cost = 0.0_f64;

    for msg in messages {
        let msg_ts = msg
            .get("timestamp")
            .or_else(|| msg.get("lastUpdated"))
            .or_else(|| msg.get("startTime"))
            .or_else(|| msg.get("createdAt"))
            .and_then(parse_json_timestamp);
        track_ts(&mut min_ts, &mut max_ts, msg_ts);

        let role = msg
            .get("type")
            .or_else(|| msg.get("role"))
            .or_else(|| msg.get("sender"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();

        if role == "user" {
            if let Some(text) = extract_text_content(
                msg.get("content")
                    .or_else(|| msg.get("parts"))
                    .or_else(|| msg.get("text")),
            ) {
                if !is_ignored_prompt(&text) {
                    user_messages += 1;
                    if title.is_empty() {
                        title = truncate_title(&text, 120);
                    }
                }
            }
            continue;
        }

        let is_model_msg = matches!(role.as_str(), "gemini" | "model" | "assistant");
        if is_model_msg {
            model_messages += 1;
        }

        let msg_model = msg
            .get("model")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("");
        if !msg_model.is_empty() {
            latest_model = msg_model.to_string();
        }

        let (input, output, cached) = read_gemini_msg_tokens(msg);
        if input + output + cached > 0 {
            if !is_model_msg {
                model_messages += 1;
            }
            let ev_ts = msg_ts.unwrap_or_else(|| if max_ts > 0 { max_ts } else { fallback_mtime });
            let ev_model = if !msg_model.is_empty() {
                msg_model.to_string()
            } else if !latest_model.is_empty() {
                latest_model.clone()
            } else {
                "gemini".to_string()
            };
            if latest_model.is_empty() {
                latest_model = ev_model.clone();
            }
            let cost = estimate_cost_usd(&ev_model, input, output, cached, 0);
            total_input += input;
            total_output += output;
            total_cache_read += cached;
            total_cost += cost;
            daily.push((ev_ts, ev_model, input, output, cached, 0, cost));
        }
    }

    let messages_count = user_messages + model_messages;
    if daily.is_empty() && title.is_empty() && messages_count == 0 {
        return None;
    }

    let updated_at = if max_ts > 0 { max_ts } else { fallback_mtime };
    let (started_at, duration_secs) = session_duration(min_ts, max_ts);
    Some(LocalCliSession {
        id: session_id,
        cli: "gemini".into(),
        cwd,
        title,
        model: latest_model,
        input_tokens: total_input,
        output_tokens: total_output,
        cache_read_tokens: total_cache_read,
        cache_write_tokens: 0,
        cost_usd: total_cost,
        messages_count,
        started_at,
        duration_secs,
        updated_at,
        subagent: false,
        daily,
    })
}

fn scan_local_cli_sessions_in(
    claude_roots: &[PathBuf],
    codex_roots: &[PathBuf],
    gemini_roots: &[PathBuf],
    max_files: usize,
) -> Vec<LocalCliSession> {
    if max_files == 0 {
        return Vec::new();
    }
    let mut files = Vec::new();
    for root in claude_roots {
        collect_cli_files(root, CliKind::Claude, "jsonl", None, 0, 4, &mut files);
    }
    for root in codex_roots {
        collect_cli_files(root, CliKind::Codex, "jsonl", None, 0, 5, &mut files);
    }
    for root in gemini_roots {
        let required_parent = if root.file_name().and_then(|n| n.to_str()) == Some("tmp") {
            Some("chats")
        } else {
            None
        };
        collect_cli_files(root, CliKind::Gemini, "json", required_parent, 0, 5, &mut files);
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.truncate(max_files);

    let mut sessions = Vec::new();
    for (mtime, kind, path) in files {
        let parsed = match kind {
            CliKind::Claude => parse_claude_session(&path, mtime),
            CliKind::Codex => parse_codex_session(&path, mtime),
            CliKind::Gemini => parse_gemini_session(&path, mtime),
        };
        if let Some(mut session) = parsed {
            session.subagent = path.components().any(|c| c.as_os_str() == "subagents");
            sessions.push(session);
        }
    }
    sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    sessions
}

/// Tokens e custo estimado das sessões do Claude e do Codex abertas em `dir` entre `since` e `until` cuja
/// primeira mensagem `mine` reconhece, com os subagentes delas.
pub(crate) fn spent_in(dir: &str, since: i64, until: i64, mine: impl Fn(&str) -> bool) -> (u64, f64) {
    let homes = home_dirs();
    let claude = crate::harness::claude_home().join("projects");
    let codex: Vec<PathBuf> = homes.iter().map(|h| h.join(".codex").join("sessions")).collect();
    spent_of(&claude, &codex, dir, since, until, mine)
}

fn spent_of(claude: &Path, codex: &[PathBuf], dir: &str, since: i64, until: i64, mine: impl Fn(&str) -> bool) -> (u64, f64) {
    let mut files = Vec::new();
    collect_cli_files(claude, CliKind::Claude, "jsonl", None, 0, 4, &mut files);
    for root in codex {
        collect_cli_files(root, CliKind::Codex, "jsonl", None, 0, 5, &mut files);
    }
    // As datas dos arquivos e as do app têm segundos de diferença.
    let within = |t: i64| t >= since - 2 && t <= until + 5;
    let real = |p: &str| Path::new(p).canonicalize().unwrap_or_else(|_| PathBuf::from(p));
    let home = real(dir);
    let all: Vec<(bool, LocalCliSession)> = files
        .into_iter()
        .filter(|(mtime, ..)| within(*mtime))
        .filter_map(|(mtime, kind, path)| {
            let session = if matches!(kind, CliKind::Codex) { parse_codex_session(&path, mtime) } else { parse_claude_session(&path, mtime) }?;
            Some((path.components().any(|c| c.as_os_str() == "subagents"), session))
        })
        .collect();
    let ids: HashSet<&str> = all.iter().filter(|(sub, s)| !sub && within(s.started_at) && mine(&s.title) && real(&s.cwd) == home).map(|(_, s)| s.id.as_str()).collect();
    all.iter().filter(|(_, s)| ids.contains(s.id.as_str())).fold((0, 0.0), |(tokens, cost), (_, s)| {
        (tokens + s.input_tokens + s.output_tokens + s.cache_read_tokens + s.cache_write_tokens, cost + s.cost_usd)
    })
}

/// Lê as sessões mais recentes das CLIs locais (Claude Code, Codex CLI e Gemini CLI).
pub(crate) fn scan_local_cli_sessions(max_files: usize) -> Vec<LocalCliSession> {
    let homes = home_dirs();
    let claude_roots: Vec<PathBuf> = homes.iter().map(|h| h.join(".claude").join("projects")).collect();
    let codex_roots: Vec<PathBuf> = homes.iter().map(|h| h.join(".codex").join("sessions")).collect();
    let mut gemini_roots = Vec::with_capacity(homes.len() * 2);
    for h in &homes {
        gemini_roots.push(h.join(".gemini").join("tmp"));
        gemini_roots.push(h.join(".gemini").join("sessions"));
    }
    scan_local_cli_sessions_in(&claude_roots, &codex_roots, &gemini_roots, max_files)
}

// ---------------------------------------------------------------- agregação e comandos Tauri

struct DbUsageRow {
    project_id: Option<i64>,
    provider: String,
    model: String,
    action: String,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    cost_usd: f64,
    created_at: i64,
}

struct UsageEvent {
    created_at: i64,
    provider: String,
    model: String,
    source: String,
    project: String,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    cost_usd: f64,
}

fn load_budget(db: &Connection) -> Result<AiBudget, String> {
    let budget = db
        .query_row(
            "SELECT daily_usd, monthly_usd, daily_tokens, monthly_tokens,
                    window_5h_tokens_limit, window_7d_tokens_limit
             FROM ai_budgets WHERE key = 'default'",
            [],
            |r| {
                Ok(AiBudget {
                    daily_usd: r.get(0)?,
                    monthly_usd: r.get(1)?,
                    daily_tokens: r.get::<_, Option<i64>>(2)?.map(|v| v.max(0) as u64),
                    monthly_tokens: r.get::<_, Option<i64>>(3)?.map(|v| v.max(0) as u64),
                    window_5h_tokens_limit: r.get::<_, Option<i64>>(4)?.map(|v| v.max(0) as u64),
                    window_7d_tokens_limit: r.get::<_, Option<i64>>(5)?.map(|v| v.max(0) as u64),
                })
            },
        )
        .optional()
        .map_err(err)?
        .unwrap_or(AiBudget {
            daily_usd: None,
            monthly_usd: None,
            daily_tokens: None,
            monthly_tokens: None,
            window_5h_tokens_limit: None,
            window_7d_tokens_limit: None,
        });
    Ok(budget)
}

pub(crate) fn save_budget(db: &Connection, budget: &AiBudget) -> Result<AiBudget, String> {
    db.execute(
        "INSERT OR REPLACE INTO ai_budgets (
            key, daily_usd, monthly_usd,
            daily_tokens, monthly_tokens, window_5h_tokens_limit, window_7d_tokens_limit
        ) VALUES ('default', ?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            budget.daily_usd,
            budget.monthly_usd,
            budget.daily_tokens.map(|v| v as i64),
            budget.monthly_tokens.map(|v| v as i64),
            budget.window_5h_tokens_limit.map(|v| v as i64),
            budget.window_7d_tokens_limit.map(|v| v as i64),
        ],
    )
    .map_err(err)?;
    Ok(budget.clone())
}

fn validate_budget(value: Option<f64>, label: &str) -> Result<Option<f64>, String> {
    match value {
        None => Ok(None),
        Some(v) if !v.is_finite() || v < 0.0 => Err(tr!("Orçamento {label} inválido", "Invalid {label} budget")),
        Some(v) => Ok(Some(v)),
    }
}

fn validate_token_budget(value: Option<u64>, label: &str) -> Result<Option<u64>, String> {
    match value {
        None => Ok(None),
        Some(v) if v > i64::MAX as u64 => Err(tr!("Meta de tokens ({label}) inválida", "Invalid token target ({label})")),
        Some(v) => Ok(Some(v)),
    }
}

fn load_usage_rows(db: &Connection, since: i64) -> Result<Vec<DbUsageRow>, String> {
    let mut stmt = db
        .prepare(
            "SELECT project_id, provider, model, action,
                    input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
                    cost_usd, created_at
             FROM ai_usage_logs
             WHERE created_at >= ?1
             ORDER BY created_at DESC",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map([since], |r| {
            Ok(DbUsageRow {
                project_id: r.get(0)?,
                provider: r.get(1)?,
                model: r.get(2)?,
                action: r.get(3)?,
                input_tokens: r.get::<_, i64>(4)?.max(0) as u64,
                output_tokens: r.get::<_, i64>(5)?.max(0) as u64,
                cache_read_tokens: r.get::<_, i64>(6)?.max(0) as u64,
                cache_write_tokens: r.get::<_, i64>(7)?.max(0) as u64,
                cost_usd: r.get::<_, f64>(8)?.max(0.0),
                created_at: r.get(9)?,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn normalize_path_variants(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut slash = trimmed.replace('\\', "/");
    if slash.len() > 1 {
        slash = slash.trim_end_matches('/').to_string();
    }
    let lower_slash = slash.to_ascii_lowercase();
    for prefix in ["//wsl.localhost/", "//wsl$/"] {
        if let Some(rest) = lower_slash.strip_prefix(prefix) {
            if let Some(pos) = rest.find('/') {
                let linux = &slash[prefix.len() + pos..];
                return vec![linux.to_string()];
            }
        }
    }
    let mut out = vec![slash.clone()];
    let bytes = slash.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        out.push(format!("/mnt/{drive}{}", &slash[2..]));
        out.push(format!("/mnt/{drive}{}", &lower_slash[2..]));
        out.push(lower_slash);
    } else if lower_slash.starts_with("/mnt/") {
        out.push(lower_slash);
    }
    out
}

fn is_path_prefix(cwd: &str, project_path: &str) -> bool {
    if cwd == project_path {
        return true;
    }
    let prefix = if project_path == "/" {
        "/".to_string()
    } else {
        format!("{project_path}/")
    };
    cwd.starts_with(&prefix)
}

fn match_project_name(cwd: &str, projects: &[Project]) -> String {
    let cwd_variants = normalize_path_variants(cwd);
    if cwd_variants.is_empty() {
        return ts!("Sem projeto", "No project").into();
    }
    let mut best: Option<(usize, &str)> = None;
    for project in projects {
        for pv in normalize_path_variants(&project.path) {
            if cwd_variants.iter().any(|cv| is_path_prefix(cv, &pv)) {
                let len = pv.len();
                if best.is_none_or(|(best_len, _)| len > best_len) {
                    best = Some((len, &project.name));
                }
            }
        }
    }
    best.map_or_else(|| ts!("Sem projeto", "No project").into(), |(_, name)| name.to_string())
}

fn provider_label(provider: &str) -> String {
    match provider {
        "claude" => "Claude Code (CLI)".into(),
        "codex" => "Codex (CLI)".into(),
        other => crate::ai::provider(other).map_or_else(|_| other.to_string(), |p| p.name.to_string()),
    }
}

fn action_source_label(action: &str) -> String {
    let trimmed = action.trim();
    let base = trimmed.strip_suffix("_fallback").unwrap_or(trimmed);
    match base {
        "review" => "SheepDesk · Code Review".into(),
        "summary" => ts!("SheepDesk · Resumo de PR", "SheepDesk · PR Summary").into(),
        "explain" => ts!("SheepDesk · Explicar Erro", "SheepDesk · Explain Error").into(),
        "commit" => ts!("SheepDesk · Mensagem de Commit", "SheepDesk · Commit Message").into(),
        "pr_draft" => ts!("SheepDesk · Rascunho de PR", "SheepDesk · PR Draft").into(),
        "daily" => "SheepDesk · Daily".into(),
        "conflict" | "merge" => ts!("SheepDesk · Conflito Git", "SheepDesk · Git Conflict").into(),
        "changelog" => "SheepDesk · Changelog".into(),
        "chat" => ts!("SheepDesk · Chat do Projeto", "SheepDesk · Project Chat").into(),
        "tests" | "test_fix" | "test_explain" => ts!("SheepDesk · Testes", "SheepDesk · Tests").into(),
        "ci_explain" => "SheepDesk · CI/CD".into(),
        "log_correlate" => ts!("SheepDesk · Correlação de Logs", "SheepDesk · Log Correlation").into(),
        "worktree_review" => "SheepDesk · Cross-Review".into(),
        "resumo do dia" => ts!("SheepDesk · Resumo do dia", "SheepDesk · Daily Summary").into(),
        "routine" => ts!("SheepDesk · Rotinas", "SheepDesk · Routines").into(),
        "custom_skill" => "SheepDesk · Skill".into(),
        "" | "fallback" => "SheepDesk".into(),
        other => format!("SheepDesk · {other}"),
    }
}

fn is_login_provider(id: &str) -> bool {
    crate::ai::provider(id).is_ok_and(|p| p.kind == crate::ai::Kind::Cli)
}

fn add_breakdown(map: &mut HashMap<String, BreakdownRow>, label: &str, ev: &UsageEvent) {
    let entry = map.entry(label.to_string()).or_insert_with(|| BreakdownRow {
        label: label.to_string(),
        requests: 0,
        input_tokens: 0,
        output_tokens: 0,
        cache_tokens: 0,
        cost_usd: 0.0,
    });
    entry.requests += 1;
    entry.input_tokens += ev.input_tokens;
    entry.output_tokens += ev.output_tokens;
    entry.cache_tokens += ev.cache_read_tokens + ev.cache_write_tokens;
    entry.cost_usd += ev.cost_usd;
}

fn sort_breakdown(map: HashMap<String, BreakdownRow>) -> Vec<BreakdownRow> {
    let mut rows: Vec<BreakdownRow> = map.into_values().collect();
    rows.sort_by(|a, b| {
        b.cost_usd
            .total_cmp(&a.cost_usd)
            .then_with(|| b.requests.cmp(&a.requests))
            .then_with(|| a.label.cmp(&b.label))
    });
    rows
}

fn build_usage_summary(
    days: u32,
    now: i64,
    budget: AiBudget,
    projects: &[Project],
    db_rows: Vec<DbUsageRow>,
    cli_sessions: Vec<LocalCliSession>,
) -> UsageSummary {
    let days = days.clamp(1, 90);
    let today_day = now.div_euclid(86_400);
    let start_day = today_day - (days as i64 - 1);
    let period_start = start_day * 86_400;
    let month_cutoff = now - 30 * 86_400;
    let window_5h_cutoff = now - 5 * 3_600;
    let window_7d_cutoff = now - 7 * 86_400;
    let today_date = date_from_unix(now);
    let (now_year, now_month, now_day) = ymd_from_unix(now);
    let days_elapsed_in_month = now_day.max(1);
    let days_in_current_month = days_in_month(now_year, now_month);

    let project_names: HashMap<i64, &str> = projects.iter().map(|p| (p.id, p.name.as_str())).collect();
    let mut events = Vec::with_capacity(db_rows.len() + cli_sessions.len() * 4);

    for row in db_rows {
        let project = match row.project_id {
            Some(pid) => project_names
                .get(&pid)
                .map_or_else(|| ts!("Projeto removido", "Project removed").to_string(), |n| (*n).to_string()),
            None => ts!("Sem projeto", "No project").into(),
        };
        events.push(UsageEvent {
            created_at: row.created_at,
            provider: provider_label(&row.provider),
            model: if row.model.is_empty() { ts!("padrão", "default").into() } else { row.model },
            source: action_source_label(&row.action),
            project,
            input_tokens: row.input_tokens,
            output_tokens: row.output_tokens,
            cache_read_tokens: row.cache_read_tokens,
            cache_write_tokens: row.cache_write_tokens,
            // Chamadas por CLI logada saem da assinatura: contam tokens, não custo.
            cost_usd: if is_login_provider(&row.provider) { 0.0 } else { row.cost_usd },
        });
    }

    for session in cli_sessions {
        let project = match_project_name(&session.cwd, projects);
        let (provider, source) = match session.cli.as_str() {
            "claude" => ("Claude Code (CLI)".to_string(), "Claude Code (CLI)".to_string()),
            "codex" => ("Codex (CLI)".to_string(), "Codex (CLI)".to_string()),
            "gemini" => ("Gemini (CLI)".to_string(), "Gemini (CLI)".to_string()),
            other => {
                let lbl = provider_label(other);
                (lbl.clone(), lbl)
            }
        };
        for (ts, model, input, output, cache_read, cache_write, _) in session.daily {
            events.push(UsageEvent {
                created_at: ts,
                provider: provider.clone(),
                model: if model.is_empty() { session.cli.clone() } else { model },
                source: source.clone(),
                project: project.clone(),
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: cache_read,
                cache_write_tokens: cache_write,
                cost_usd: 0.0,
            });
        }
    }

    let mut daily_map: BTreeMap<String, DailyUsage> = BTreeMap::new();
    for offset in 0..days {
        let date = date_from_unix((start_day + offset as i64) * 86_400);
        daily_map.insert(
            date.clone(),
            DailyUsage {
                date,
                requests: 0,
                input_tokens: 0,
                output_tokens: 0,
                cache_tokens: 0,
                cost_usd: 0.0,
            },
        );
    }

    let mut total_cost_usd = 0.0_f64;
    let mut today_cost_usd = 0.0_f64;
    let mut today_tokens = 0_u64;
    let mut month_cost_usd = 0.0_f64;
    let mut month_tokens = 0_u64;
    let mut window_5h_tokens = 0_u64;
    let mut window_5h_cost_usd = 0.0_f64;
    let mut window_7d_tokens = 0_u64;
    let mut window_7d_cost_usd = 0.0_f64;
    let mut total_input_tokens = 0_u64;
    let mut total_output_tokens = 0_u64;
    let mut total_cache_read_tokens = 0_u64;
    let mut total_cache_write_tokens = 0_u64;
    let mut total_requests = 0_usize;

    let mut by_provider = HashMap::new();
    let mut by_model = HashMap::new();
    let mut by_project = HashMap::new();
    let mut by_source = HashMap::new();

    for ev in &events {
        let ev_date = date_from_unix(ev.created_at);
        let ev_tokens = ev.input_tokens + ev.output_tokens + ev.cache_read_tokens + ev.cache_write_tokens;
        if ev_date == today_date {
            today_cost_usd += ev.cost_usd;
            today_tokens += ev_tokens;
        }
        if ev.created_at >= month_cutoff {
            month_cost_usd += ev.cost_usd;
            month_tokens += ev_tokens;
        }
        if ev.created_at >= window_5h_cutoff {
            window_5h_tokens += ev_tokens;
            window_5h_cost_usd += ev.cost_usd;
        }
        if ev.created_at >= window_7d_cutoff {
            window_7d_tokens += ev_tokens;
            window_7d_cost_usd += ev.cost_usd;
        }
        if ev.created_at < period_start {
            continue;
        }

        total_cost_usd += ev.cost_usd;
        total_input_tokens += ev.input_tokens;
        total_output_tokens += ev.output_tokens;
        total_cache_read_tokens += ev.cache_read_tokens;
        total_cache_write_tokens += ev.cache_write_tokens;
        total_requests += 1;

        if let Some(day) = daily_map.get_mut(&ev_date) {
            day.requests += 1;
            day.input_tokens += ev.input_tokens;
            day.output_tokens += ev.output_tokens;
            day.cache_tokens += ev.cache_read_tokens + ev.cache_write_tokens;
            day.cost_usd += ev.cost_usd;
        }

        add_breakdown(&mut by_provider, &ev.provider, ev);
        add_breakdown(&mut by_model, &ev.model, ev);
        add_breakdown(&mut by_project, &ev.project, ev);
        add_breakdown(&mut by_source, &ev.source, ev);
    }

    let cache_denom = total_input_tokens + total_cache_read_tokens + total_cache_write_tokens;
    let cache_hit_rate = if cache_denom > 0 {
        total_cache_read_tokens as f64 / cache_denom as f64
    } else {
        0.0
    };
    let projected_month_cost_usd =
        (month_cost_usd / days_elapsed_in_month as f64) * days_in_current_month as f64;

    UsageSummary {
        days,
        total_cost_usd,
        today_cost_usd,
        today_tokens,
        month_cost_usd,
        month_tokens,
        projected_month_cost_usd,
        window_5h_tokens,
        window_5h_cost_usd,
        window_7d_tokens,
        window_7d_cost_usd,
        total_input_tokens,
        total_output_tokens,
        total_cache_read_tokens,
        total_cache_write_tokens,
        cache_hit_rate,
        total_requests,
        api_configured: false,
        budget,
        by_day: daily_map.into_values().collect(),
        by_provider: sort_breakdown(by_provider),
        by_model: sort_breakdown(by_model),
        by_project: sort_breakdown(by_project),
        by_source: sort_breakdown(by_source),
    }
}

/// Desde quando ler os registros para somar `days` dias, o mês e as janelas.
fn usage_cutoff(days: u32, now: i64) -> i64 {
    let cutoff = (now.div_euclid(86_400) - (days.max(30) as i64 - 1)) * 86_400;
    cutoff.min(now - 30 * 86_400).min(now - 5 * 3_600)
}

/// Há meta de tokens? Só ela depende dos logs das CLIs, que demoram a ler.
pub(crate) fn counts_sessions(db: &Connection) -> bool {
    load_budget(db).is_ok_and(|b| [b.daily_tokens, b.monthly_tokens, b.window_5h_tokens_limit, b.window_7d_tokens_limit].iter().any(|l| l.is_some_and(|l| l > 0)))
}

/// O orçamento já atingido, pela mesma soma que a Central de IAs mostra. `None`: há folga, ou não há
/// orçamento (vazio ou zero, como na tela).
pub(crate) fn over_budget(db: &Connection, now: i64, sessions: Vec<LocalCliSession>) -> Result<Option<String>, String> {
    let s = build_usage_summary(30, now, load_budget(db)?, &db::list(db)?, load_usage_rows(db, usage_cutoff(30, now))?, sessions);
    let usd = |spent: f64, limit: Option<f64>| limit.is_some_and(|l| l > 0.0 && spent >= l);
    let tokens = |spent: u64, limit: Option<u64>| limit.is_some_and(|l| l > 0 && spent >= l);
    let b = &s.budget;
    let name = if usd(s.today_cost_usd, b.daily_usd) || tokens(s.today_tokens, b.daily_tokens) {
        ts!("diário", "daily")
    } else if usd(s.month_cost_usd, b.monthly_usd) || tokens(s.month_tokens, b.monthly_tokens) {
        ts!("mensal", "monthly")
    } else if tokens(s.window_5h_tokens, b.window_5h_tokens_limit) {
        ts!("de 5 horas", "5-hour")
    } else if tokens(s.window_7d_tokens, b.window_7d_tokens_limit) {
        ts!("de 7 dias", "7-day")
    } else {
        return Ok(None);
    };
    Ok(Some(tr!("O orçamento {name} da Central de IAs foi atingido.", "The {name} budget in the AI Hub was reached.")))
}

/// Consolida o consumo e o custo estimado de IAs no período (`1..=90` dias).
#[tauri::command]
pub async fn ai_usage_summary(app: State<'_, App>, days: u32) -> Result<UsageSummary, String> {
    let days = days.clamp(1, 90);
    blocking(app, move |a| {
        let now = now_unix();

        // Solta o lock do SQLite antes de escanear os logs das CLIs em disco.
        let (budget, projects, db_rows) = {
            let db = a.db.lock().unwrap();
            (load_budget(&db)?, db::list(&db)?, load_usage_rows(&db, usage_cutoff(days, now))?)
        };

        let cli_sessions = scan_local_cli_sessions(400);
        let mut summary = build_usage_summary(days, now, budget, &projects, db_rows, cli_sessions);
        summary.api_configured = ["anthropic", "openai", "gemini", "compatible"]
            .iter()
            .any(|id| a.secrets.get(id).is_some());
        Ok(summary)
    })
    .await
}

/// Salva os limites opcionais de gasto em USD e metas de tokens.
#[tauri::command]
pub async fn ai_save_budget(
    app: State<'_, App>,
    daily_usd: Option<f64>,
    monthly_usd: Option<f64>,
    daily_tokens: Option<u64>,
    monthly_tokens: Option<u64>,
    five_hour_tokens_limit: Option<u64>,
    seven_day_tokens_limit: Option<u64>,
) -> Result<AiBudget, String> {
    let budget = AiBudget {
        daily_usd: validate_budget(daily_usd, ts!("diário", "daily"))?,
        monthly_usd: validate_budget(monthly_usd, ts!("mensal", "monthly"))?,
        daily_tokens: validate_token_budget(daily_tokens, ts!("diário", "daily"))?,
        monthly_tokens: validate_token_budget(monthly_tokens, ts!("mensal", "monthly"))?,
        window_5h_tokens_limit: validate_token_budget(five_hour_tokens_limit, ts!("janela 5h", "5h window"))?,
        window_7d_tokens_limit: validate_token_budget(seven_day_tokens_limit, ts!("janela 7d", "7d window"))?,
    };
    blocking(app, move |a| {
        let db = a.db.lock().unwrap();
        save_budget(&db, &budget)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docker::Overrides;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("sheepdesk-ai-usage-{name}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn setup_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        prepare(&db).unwrap();
        db
    }

    #[test]
    fn calcula_precos_por_modelo_e_fallback() {
        assert!(approx(estimate_cost_usd("claude-opus-4-6", 1_000_000, 1_000_000, 1_000_000, 1_000_000), 36.75));
        assert!(approx(estimate_cost_usd("claude-sonnet-4-5", 1_000_000, 1_000_000, 1_000_000, 1_000_000), 22.05));
        assert!(approx(estimate_cost_usd("claude-fable-5-2", 1_000_000, 1_000_000, 1_000_000, 1_000_000), 58.20));
        assert!(approx(estimate_cost_usd("claude-haiku-4-5", 1_000_000, 1_000_000, 1_000_000, 1_000_000), 7.35));
        assert!(approx(estimate_cost_usd("claude-opus-5-5", 1_000_000, 1_000_000, 1_000_000, 1_000_000), 29.20));
        assert!(approx(estimate_cost_usd("claude-opus-5-6", 1_000_000, 1_000_000, 1_000_000, 1_000_000), 29.20));
        assert!(approx(estimate_cost_usd("claude-sonnet-5-6", 1_000_000, 1_000_000, 1_000_000, 1_000_000), 14.60));
        assert!(approx(estimate_cost_usd("claude-opus-5", 1_000_000, 0, 0, 0), 5.0));
        assert!(approx(estimate_cost_usd("claude-opus-4-1", 1_000_000, 0, 0, 0), 15.0));
        assert!(approx(estimate_cost_usd("claude-sonnet-5-5", 1_000_000, 1_000_000, 1_000_000, 1_000_000), 14.60));
        assert!(approx(estimate_cost_usd("claude-sonnet-5", 0, 0, 1_000_000, 0), 0.20));
        assert!(approx(estimate_cost_usd("claude-fable-5-1", 1_000_000, 0, 0, 0), 10.0));
        assert!(approx(estimate_cost_usd("claude-haiku-5-5", 100_000, 0, 0, 0), 0.01));
        assert!(approx(estimate_cost_usd("claude-haiku-5-5", 200_000, 0, 0, 0), 0.10));
        assert!(approx(estimate_cost_usd("gpt-4o-mini", 1_000_000, 1_000_000, 1_000_000, 0), 0.825));
        assert!(approx(estimate_cost_usd("o4-mini", 1_000_000, 1_000_000, 0, 0), 0.75));
        assert!(approx(estimate_cost_usd("gpt-4o", 1_000_000, 1_000_000, 1_000_000, 0), 13.75));
        assert!(approx(estimate_cost_usd("gpt-5-codex", 1_000_000, 1_000_000, 1_000_000, 0), 13.75));
        assert!(approx(estimate_cost_usd("o3", 1_000_000, 1_000_000, 0, 0), 75.0));
        assert!(approx(estimate_cost_usd("gemini-2.5-flash", 1_000_000, 1_000_000, 0, 0), 0.50));
        assert!(approx(estimate_cost_usd("gemini-2.5-pro", 1_000_000, 1_000_000, 0, 0), 6.25));
        assert!(approx(estimate_cost_usd("modelo-desconhecido", 1_000_000, 1_000_000, 1_000_000, 0), 10.20));
    }

    #[test]
    fn estima_tokens_quando_cli_nao_informa() {
        let estimated = usage_or_estimate(Usage::default(), 400, 2);
        assert_eq!(
            estimated,
            Usage {
                input_tokens: 100,
                output_tokens: 1,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
            }
        );

        let real = Usage {
            input_tokens: 55,
            output_tokens: 12,
            cache_read_tokens: 10,
            cache_write_tokens: 0,
        };
        assert_eq!(usage_or_estimate(real, 9999, 9999), real);
    }

    #[test]
    fn consumo_de_uma_execucao_conta_so_as_sessoes_dela() {
        let root = std::env::temp_dir().join(format!("sheepdesk-gasto-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (claude, codex, loja) = (root.join("claude"), root.join("codex"), root.join("loja"));
        fs::create_dir_all(&loja).unwrap();
        let at = 1709209845; // 2024-02-29T12:30:45Z
        let put = |path: PathBuf, id: &str, time: &str, cwd: &Path, first: &str, mtime: i64| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let text = format!(
                "{{\"type\":\"user\",\"timestamp\":\"{time}\",\"sessionId\":\"{id}\",\"cwd\":{cwd:?},\"message\":{{\"content\":\"{first}\"}}}}\n{{\"type\":\"assistant\",\"timestamp\":\"{time}\",\"sessionId\":\"{id}\",\"message\":{{\"id\":\"m\",\"model\":\"claude-sonnet-4-5\",\"usage\":{{\"input_tokens\":100,\"output_tokens\":10,\"cache_read_input_tokens\":5}}}}}}\n"
            );
            fs::write(&path, text).unwrap();
            fs::File::options().write(true).open(&path).unwrap().set_modified(UNIX_EPOCH + std::time::Duration::from_secs(mtime as u64)).unwrap();
        };
        let now = "2024-02-29T12:30:45Z";
        put(claude.join("p/a.jsonl"), "a", now, &loja, "MARCA fase 1", at);
        put(claude.join("p/a/subagents/x.jsonl"), "a", now, &loja, "ajude", at);
        put(claude.join("p/b.jsonl"), "b", now, &loja, "conversa da pessoa", at);
        put(claude.join("p/c.jsonl"), "c", now, &root, "MARCA em outra pasta", at);
        put(claude.join("p/d.jsonl"), "d", "2024-02-29T11:00:00Z", &loja, "MARCA de antes", at - 5400);
        let read = |since, until| spent_of(&claude, &[codex.clone()], &loja.to_string_lossy(), since, until, |t| t.starts_with("MARCA"));
        let (tokens, cost) = read(at, at + 10);
        assert_eq!(tokens, 230, "a sessão e o subagente dela");
        assert!(cost > 0.0);
        assert_eq!(read(at + 60, at + 90), (0, 0.0));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn converte_datas_iso_e_epoch_utc() {
        assert_eq!(parse_iso_epoch_secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso_epoch_secs("2024-02-29T12:30:45.987Z"), Some(1709209845));
        assert_eq!(parse_iso_epoch_secs("2024-02-29T09:30:45-03:00"), Some(1709209845));
        assert_eq!(parse_iso_epoch_secs("2024-02-29T14:30:45+02:00"), Some(1709209845));
        assert_eq!(parse_iso_epoch_secs("invalido"), None);

        assert_eq!(date_from_unix(0), "1970-01-01");
        assert_eq!(date_from_unix(1709209845), "2024-02-29");
    }

    #[test]
    fn deduplica_message_id_e_extrai_titulo_do_claude_jsonl() {
        let dir = temp_dir("claude");
        let proj_dir = dir.join("proj-a");
        fs::create_dir_all(&proj_dir).unwrap();
        let file = proj_dir.join("sess-1.jsonl");
        let content = [
            r#"{"type":"user","isMeta":true,"timestamp":"2026-04-01T10:00:00Z","cwd":"/home/u/api","sessionId":"sess-1","message":{"role":"user","content":"<command-name>/clear</command-name>"}}"#,
            r#"{"type":"user","timestamp":"2026-04-01T10:00:05Z","cwd":"/home/u/api","sessionId":"sess-1","message":{"role":"user","content":"Corrija   os testes da API de pagamentos agora"}}"#,
            r#"{"type":"assistant","timestamp":"2026-04-01T10:00:10Z","sessionId":"sess-1","message":{"id":"msg_1","model":"claude-sonnet-4-5","usage":{"input_tokens":500,"output_tokens":10,"cache_read_input_tokens":100,"cache_creation_input_tokens":50}}}"#,
            r#"{"type":"assistant","timestamp":"2026-04-01T10:00:15Z","sessionId":"sess-1","message":{"id":"msg_1","model":"claude-sonnet-4-5","usage":{"input_tokens":500,"output_tokens":120,"cache_read_input_tokens":100,"cache_creation_input_tokens":50}}}"#,
            r#"{"type":"assistant","timestamp":"2026-04-01T10:01:00Z","sessionId":"sess-1","requestId":"req_2","message":{"model":"claude-haiku-4-5","usage":{"input_tokens":200,"output_tokens":40}}}"#,
        ]
        .join("\n");
        fs::write(&file, content).unwrap();

        let sessions = scan_local_cli_sessions_in(&[dir.clone()], &[], &[], 10);
        assert_eq!(sessions.len(), 1);
        let s = &sessions[0];
        assert_eq!(s.id, "sess-1");
        assert_eq!(s.cli, "claude");
        assert_eq!(s.cwd, "/home/u/api");
        assert_eq!(s.title, "Corrija os testes da API de pagamentos agora");
        assert_eq!(s.model, "claude-haiku-4-5");
        assert_eq!(s.input_tokens, 700);
        assert_eq!(s.output_tokens, 160);
        assert_eq!(s.cache_read_tokens, 100);
        assert_eq!(s.cache_write_tokens, 50);
        assert_eq!(s.daily.len(), 2);
        assert_eq!(s.messages_count, 3);
        assert_eq!(s.started_at, parse_iso_epoch_secs("2026-04-01T10:00:00Z").unwrap());
        assert_eq!(s.duration_secs, 60);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn le_codex_last_e_total_token_usage_sem_duplicar() {
        let dir = temp_dir("codex");
        let day_dir = dir.join("2026").join("04").join("01");
        fs::create_dir_all(&day_dir).unwrap();
        let file = day_dir.join("rollout-1.jsonl");
        let content = [
            r#"{"timestamp":"2026-04-01T12:00:00Z","type":"session_meta","payload":{"id":"codex-1","cwd":"/home/u/web"}}"#,
            r#"{"timestamp":"2026-04-01T12:00:01Z","type":"turn_context","payload":{"cwd":"/home/u/web","model":"gpt-5-codex"}}"#,
            r#"{"timestamp":"2026-04-01T12:00:02Z","type":"event_msg","payload":{"type":"user_message","message":"Adicionar paginação na listagem"}}"#,
            r#"{"timestamp":"2026-04-01T12:00:10Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":300,"cached_input_tokens":100,"output_tokens":50},"total_token_usage":{"input_tokens":300,"cached_input_tokens":100,"output_tokens":50}}}}"#,
            r#"{"timestamp":"2026-04-01T12:00:11Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":300,"cached_input_tokens":100,"output_tokens":50},"total_token_usage":{"input_tokens":300,"cached_input_tokens":100,"output_tokens":50}}}}"#,
            r#"{"timestamp":"2026-04-01T12:01:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":500,"cached_input_tokens":180,"output_tokens":90}}}}"#,
        ]
        .join("\n");
        fs::write(&file, content).unwrap();

        let sessions = scan_local_cli_sessions_in(&[], &[dir.clone()], &[], 10);
        assert_eq!(sessions.len(), 1);
        let s = &sessions[0];
        assert_eq!(s.id, "codex-1");
        assert_eq!(s.cli, "codex");
        assert_eq!(s.cwd, "/home/u/web");
        assert_eq!(s.title, "Adicionar paginação na listagem");
        assert_eq!(s.model, "gpt-5-codex");
        // input_tokens do Codex inclui o cache: 500 totais - 180 em cache.
        assert_eq!(s.input_tokens, 320);
        assert!(approx(s.cost_usd, 0.001925));
        assert_eq!(s.cache_read_tokens, 180);
        assert_eq!(s.output_tokens, 90);
        assert_eq!(s.daily.len(), 2);
        assert_eq!(s.started_at, parse_iso_epoch_secs("2026-04-01T12:00:00Z").unwrap());
        assert_eq!(s.duration_secs, 60);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn le_sessao_json_do_gemini_cli_com_tokens_modelo_e_duracao() {
        let dir = temp_dir("gemini");
        let tmp_root = dir.join("tmp");
        let hash_dir = tmp_root.join("abc123hash");
        let chats_dir = hash_dir.join("chats");
        fs::create_dir_all(&chats_dir).unwrap();
        fs::write(hash_dir.join(".project_root"), "/home/u/gemini-app\n").unwrap();
        // Arquivo fora de chats/ não deve ser considerado pelo scanner de tmp/
        fs::write(hash_dir.join("logs.json"), r#"{"messages":[{"type":"user","content":"ignorar"}]}"#).unwrap();

        let chat_file = chats_dir.join("session-1.json");
        let json_body = r#"{
            "sessionId": "gem-sess-42",
            "startTime": "2026-04-02T14:00:00Z",
            "lastUpdated": "2026-04-02T14:03:30Z",
            "messages": [
                {
                    "type": "user",
                    "timestamp": "2026-04-02T14:00:00Z",
                    "content": "Refatorar serviço de filas"
                },
                {
                    "type": "gemini",
                    "timestamp": "2026-04-02T14:01:00Z",
                    "model": "gemini-2.5-pro",
                    "tokens": { "input": 1000, "output": 200, "cached": 300, "thoughts": 50 }
                },
                {
                    "type": "gemini",
                    "timestamp": "2026-04-02T14:03:30Z",
                    "model": "gemini-2.5-flash",
                    "usageMetadata": { "promptTokenCount": 400, "candidatesTokenCount": 100, "cachedContentTokenCount": 50 }
                }
            ]
        }"#;
        fs::write(&chat_file, json_body).unwrap();

        let sessions_root = dir.join("sessions");
        fs::create_dir_all(&sessions_root).unwrap();
        let no_tokens_file = sessions_root.join("gem-no-tokens.json");
        fs::write(
            &no_tokens_file,
            r#"{
                "id": "gem-plain-1",
                "workspace": "/home/u/plain",
                "timestamp": "2026-04-03T10:00:00Z",
                "history": [
                    { "role": "user", "parts": [{ "text": "Explicar erro de build" }] },
                    { "role": "model", "parts": [{ "text": "Faltou importar serde" }] }
                ]
            }"#,
        )
        .unwrap();

        let sessions = scan_local_cli_sessions_in(&[], &[], &[tmp_root, sessions_root], 10);
        assert_eq!(sessions.len(), 2);

        let plain = sessions.iter().find(|s| s.id == "gem-plain-1").unwrap();
        assert_eq!(plain.cli, "gemini");
        assert_eq!(plain.cwd, "/home/u/plain");
        assert_eq!(plain.title, "Explicar erro de build");
        assert_eq!(plain.messages_count, 2);
        assert_eq!(plain.duration_secs, 0);

        let rich = sessions.iter().find(|s| s.id == "gem-sess-42").unwrap();
        assert_eq!(rich.cli, "gemini");
        assert_eq!(rich.cwd, "/home/u/gemini-app");
        assert_eq!(rich.title, "Refatorar serviço de filas");
        assert_eq!(rich.model, "gemini-2.5-flash");
        assert_eq!(rich.input_tokens, 1_400);
        assert_eq!(rich.output_tokens, 350);
        assert_eq!(rich.cache_read_tokens, 350);
        assert_eq!(rich.messages_count, 3);
        assert_eq!(rich.daily.len(), 2);
        assert_eq!(rich.started_at, parse_iso_epoch_secs("2026-04-02T14:00:00Z").unwrap());
        assert_eq!(rich.duration_secs, 210);
        assert!(rich.cost_usd > 0.0);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn migra_ai_budgets_legado_de_forma_idempotente() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE ai_budgets (
                key TEXT PRIMARY KEY,
                daily_usd REAL,
                monthly_usd REAL
            );
            INSERT INTO ai_budgets (key, daily_usd, monthly_usd) VALUES ('default', 5.5, 90.0);",
        )
        .unwrap();

        prepare(&db).unwrap();
        prepare(&db).unwrap();

        let mut stmt = db.prepare("PRAGMA table_info(ai_budgets)").unwrap();
        let cols: HashSet<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for expected in [
            "daily_tokens",
            "monthly_tokens",
            "window_5h_tokens_limit",
            "window_7d_tokens_limit",
        ] {
            assert!(cols.contains(expected), "coluna ausente: {expected}");
        }

        let loaded = load_budget(&db).unwrap();
        assert_eq!(
            loaded,
            AiBudget {
                daily_usd: Some(5.5),
                monthly_usd: Some(90.0),
                daily_tokens: None,
                monthly_tokens: None,
                window_5h_tokens_limit: None,
                window_7d_tokens_limit: None,
            }
        );
    }

    #[test]
    fn calcula_janela_7d_projecao_mensal_e_metas_de_tokens() {
        let db = setup_db();
        let budget = AiBudget {
            daily_usd: Some(10.0),
            monthly_usd: Some(200.0),
            daily_tokens: Some(100_000),
            monthly_tokens: Some(2_000_000),
            window_5h_tokens_limit: Some(50_000),
            window_7d_tokens_limit: Some(500_000),
        };
        save_budget(&db, &budget).unwrap();
        assert_eq!(load_budget(&db).unwrap(), budget);

        assert_eq!(action_source_label("test_explain"), "SheepDesk · Testes");
        assert_eq!(action_source_label("review_fallback"), "SheepDesk · Code Review");

        // 2024-02-15T12:00:00Z (ano bissexto: fevereiro tem 29 dias; dia 15 decorrido)
        let now = parse_iso_epoch_secs("2024-02-15T12:00:00Z").unwrap();
        let usage_today = Usage {
            input_tokens: 1_000,
            output_tokens: 500,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
        };
        let usage_3d = Usage {
            input_tokens: 2_000,
            output_tokens: 1_000,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
        };
        let usage_10d = Usage {
            input_tokens: 4_000,
            output_tokens: 2_000,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
        };

        record_usage_at(&db, None, "anthropic", "claude-sonnet-4-5", "test_explain", usage_today, 100, now - 60);
        record_usage_at(&db, None, "anthropic", "claude-sonnet-4-5", "review", usage_3d, 100, now - 3 * 86_400);
        record_usage_at(&db, None, "anthropic", "claude-sonnet-4-5", "chat", usage_10d, 100, now - 10 * 86_400);

        let rows = load_usage_rows(&db, now - 30 * 86_400).unwrap();
        let summary = build_usage_summary(14, now, load_budget(&db).unwrap(), &[], rows, vec![]);

        assert_eq!(summary.today_tokens, 1_500);
        assert_eq!(summary.window_5h_tokens, 1_500);
        assert_eq!(summary.window_7d_tokens, 1_500 + 3_000);
        assert_eq!(summary.month_tokens, 1_500 + 3_000 + 6_000);
        assert!(summary.window_7d_cost_usd > 0.0);
        assert!(approx(
            summary.projected_month_cost_usd,
            (summary.month_cost_usd / 15.0) * 29.0
        ));
        assert!(summary.by_source.iter().any(|s| s.label == "SheepDesk · Testes"));
    }

    #[test]
    fn persiste_logs_orcamento_e_preserva_ao_esquecer_projeto() {
        let db = setup_db();
        let ts = parse_iso_epoch_secs("2026-04-10T15:00:00Z").unwrap();
        let usage = Usage {
            input_tokens: 1_000,
            output_tokens: 500,
            cache_read_tokens: 200,
            cache_write_tokens: 0,
        };
        record_usage_at(&db, Some(7), "anthropic", "claude-sonnet-4-5", "review", usage, 1250, ts);
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM ai_usage_logs WHERE project_id = 7", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );

        forget_project(&db, 7).unwrap();
        let project_id: Option<i64> = db
            .query_row("SELECT project_id FROM ai_usage_logs LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(project_id, None);

        assert!(validate_budget(Some(-1.0), "diário").is_err());
        assert!(validate_budget(Some(f64::NAN), ts!("mensal", "monthly")).is_err());
        assert!(validate_token_budget(Some(u64::MAX), "diário").is_err());
        let expected_budget = AiBudget {
            daily_usd: Some(5.0),
            monthly_usd: Some(100.0),
            daily_tokens: Some(20_000),
            monthly_tokens: None,
            window_5h_tokens_limit: None,
            window_7d_tokens_limit: Some(150_000),
        };
        save_budget(&db, &expected_budget).unwrap();
        assert_eq!(load_budget(&db).unwrap(), expected_budget);

        let projects = vec![Project {
            id: 1,
            name: "SheepAPI".into(),
            path: "/home/u/api".into(),
            overrides: Overrides::default(),
            workspace: String::new(),
        }];
        let rows = load_usage_rows(&db, ts - 86_400).unwrap();
        let cli = vec![LocalCliSession {
            id: "s1".into(),
            cli: "claude".into(),
            cwd: "/home/u/api/backend".into(),
            title: "Tarefa".into(),
            model: "claude-sonnet-4-5".into(),
            input_tokens: 400,
            output_tokens: 100,
            cache_read_tokens: 500,
            cache_write_tokens: 0,
            cost_usd: 0.00285,
            messages_count: 2,
            started_at: ts - 600,
            duration_secs: 0,
            updated_at: ts - 600,
            subagent: false,
            daily: vec![(ts - 600, "claude-sonnet-4-5".into(), 400, 100, 500, 0, 0.00285)],
        }];
        let summary = build_usage_summary(7, ts + 60, load_budget(&db).unwrap(), &projects, rows, cli);
        assert_eq!(summary.by_day.len(), 7);
        assert_eq!(summary.total_requests, 2);
        // Só a chamada via API entra no custo; a sessão de CLI logada conta apenas tokens.
        assert!(approx(summary.total_cost_usd, estimate_cost_usd("claude-sonnet-4-5", 1_000, 500, 200, 0)));
        assert_eq!(summary.window_5h_tokens, 1_700 + 1_000);
        assert!(summary.by_project.iter().any(|p| p.label == "SheepAPI"));
        assert!(summary.by_source.iter().any(|s| s.label == "SheepDesk · Code Review"));
        assert!(summary.by_source.iter().any(|s| s.label == "Claude Code (CLI)"));
    }
}
