//! Histórico de sessões CLI com `--resume`, handoff entre IAs e gerenciamento de regras/MCP do projeto.

use crate::ai_usage::{ask_tracked, scan_local_cli_sessions, LocalCliSession};
use crate::db::{self, Project};
use crate::runner::{self, Location, Runner};
use crate::{blocking, git, App};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::UNIX_EPOCH;
use tauri::State;

mod cursor;
pub mod worktrees;

/// Lista fixa de arquivos de regras/MCP permitidos para leitura e escrita no projeto.
pub const ALLOWED_RULE_FILES: [&str; 5] = [
    "CLAUDE.md",
    "AGENTS.md",
    ".cursorrules",
    ".gemini/GEMINI.md",
    ".mcp.json",
];

const MAX_DIFF_CHARS: usize = 12_000;
const MAX_HANDOFF_BRIEF_CHARS: usize = 3_500;
const MAX_EXCERPT_MESSAGES: usize = 8;
const MAX_MESSAGE_CHARS: usize = 500;

const HANDOFF_SKILL: crate::i18n::Msg = msg!("\
Você é um assistente técnico especialista em continuidade de tarefas entre agentes de código (Claude Code, Codex, Cursor e Gemini).\n\
Com base EXCLUSIVAMENTE no contexto fornecido (diretório, branch, arquivos modificados, diff e trechos recentes da sessão),\n\
gere um resumo de handoff claro, objetivo e estruturado em Markdown (pt-BR) contendo:\n\
1. Objetivo atual da tarefa\n\
2. O que já foi alterado ou investigado\n\
3. Arquivos principais envolvidos\n\
4. Próximos passos recomendados para continuar sem perder contexto\n\
Não invente arquivos, comandos ou alterações que não estejam no contexto.", "\
You are a technical assistant specialized in handing tasks over between coding agents (Claude Code, Codex, Cursor and Gemini).\n\
Based EXCLUSIVELY on the context provided (directory, branch, modified files, diff and recent excerpts of the session),\n\
write a clear, objective and structured handoff summary in Markdown, in English, containing:\n\
1. Current goal of the task\n\
2. What has already been changed or investigated\n\
3. Main files involved\n\
4. Recommended next steps to continue without losing context\n\
Do not invent files, commands or changes that are not in the context.");

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CliSessionSummary {
    pub id: String,
    pub cli: String,
    pub project_id: Option<i64>,
    pub project_name: Option<String>,
    pub cwd: String,
    pub title: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cost_usd: f64,
    pub messages_count: usize,
    pub started_at: i64,
    pub updated_at: i64,
    pub duration_secs: u64,
    pub resume_command: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HandoffPayload {
    pub summary_markdown: String,
    pub target_command: String,
    pub cwd: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RuleFileInfo {
    pub filename: String,
    pub exists: bool,
    pub content: String,
    pub size_bytes: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct McpServerInfo {
    pub name: String,
    pub source: String,
    pub command: String,
    pub transport: String,
}

// ---------------------------------------------------------------- validação e caminhos

/// Valida identificador de sessão aceitando apenas `[a-zA-Z0-9_-]` sem `-` inicial.
fn validate_session_id(id: &str) -> Result<&str, String> {
    let trimmed = id.trim();
    let valid = !trimmed.is_empty()
        && !trimmed.starts_with('-')
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !valid {
        return Err(tr!("ID de sessão inválido: {trimmed}", "Invalid session ID: {trimmed}"));
    }
    Ok(trimmed)
}

/// Constrói o comando `--resume` validado para a CLI de origem.
pub fn build_resume_command(cli: &str, id: &str) -> Result<String, String> {
    let safe_id = validate_session_id(id)?;
    match cli.trim() {
        "claude" => Ok(format!("claude --resume {safe_id}")),
        "codex" => Ok(format!("codex resume {safe_id}")),
        "gemini" => Ok(format!("gemini --resume {safe_id}")),
        "cursor" => Ok(format!("cursor-agent --resume {safe_id}")),
        other => Err(tr!("CLI não suporta resume: {other}", "The CLI does not support resume: {other}")),
    }
}

/// Valida que o nome de arquivo de regra pertence exatamente à whitelist fixa.
pub fn validate_rule_filename(filename: &str) -> Result<&'static str, String> {
    ALLOWED_RULE_FILES
        .iter()
        .copied()
        .find(|allowed| *allowed == filename)
        .ok_or_else(|| tr!("Arquivo de regra não permitido: {filename}", "Rule file not allowed: {filename}"))
}

fn validate_cwd_input(cwd: &str) -> Result<String, String> {
    let trimmed = cwd.trim();
    if trimmed.contains('\0') {
        return Err(ts!("Diretório inválido", "Invalid directory").into());
    }
    let has_parent_segment = trimmed
        .split(['/', '\\'])
        .any(|seg| seg == "..");
    if has_parent_segment {
        return Err(ts!("Diretório não pode conter '..'", "The directory cannot contain '..'").into());
    }
    Ok(trimmed.to_string())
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

fn match_project(cwd: &str, projects: &[Project]) -> Option<(i64, String)> {
    let cwd_variants = normalize_path_variants(cwd);
    if cwd_variants.is_empty() {
        return None;
    }
    let mut best: Option<(usize, i64, &str)> = None;
    for project in projects {
        for pv in normalize_path_variants(&project.path) {
            if cwd_variants.iter().any(|cv| is_path_prefix(cv, &pv)) {
                let len = pv.len();
                if best.is_none_or(|(best_len, _, _)| len > best_len) {
                    best = Some((len, project.id, project.name.as_str()));
                }
            }
        }
    }
    best.map(|(_, id, name)| (id, name.to_string()))
}

pub(crate) fn home_dirs() -> Vec<PathBuf> {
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
    for distro in text
        .lines()
        .map(|l| l.trim().trim_matches('\0'))
        .filter(|l| !l.is_empty())
    {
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

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        tr!("{head}\n... [truncado]", "{head}\n... [truncated]")
    } else {
        head
    }
}

fn truncate_inline(text: &str, max_chars: usize) -> String {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = clean.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

// ---------------------------------------------------------------- leitura/gravação WSL-safe

fn read_project_file(location: &Location, filename: &str) -> Result<Option<String>, String> {
    match &location.runner {
        Runner::Wsl(_) => match location.runner.run(Some(&location.exec_dir), "cat", &["--", filename]) {
            Ok(content) => Ok(Some(content)),
            Err(_) => Ok(None),
        },
        Runner::Native => {
            let path = Path::new(&location.host_dir).join(filename);
            match fs::read_to_string(&path) {
                Ok(content) => Ok(Some(content)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(tr!("Falha ao ler {filename}: {e}", "Failed to read {filename}: {e}")),
            }
        }
    }
}

fn write_project_file(location: &Location, filename: &str, content: &str) -> Result<(), String> {
    match &location.runner {
        Runner::Wsl(_) => {
            location.runner.run_with_input(
                Some(&location.exec_dir),
                "sh",
                &["-c", r##"mkdir -p "$(dirname "$1")" && cat > "$1""##, "sh", filename],
                Some(content),
            )?;
            Ok(())
        }
        Runner::Native => {
            let path = Path::new(&location.host_dir).join(filename);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| tr!("Falha ao criar diretório para {filename}: {e}", "Failed to create the directory for {filename}: {e}"))?;
            }
            fs::write(&path, content.as_bytes())
                .map_err(|e| tr!("Falha ao gravar {filename}: {e}", "Failed to save {filename}: {e}"))
        }
    }
}

// ---------------------------------------------------------------- comando 1: ai_cli_sessions

/// Junta a sessão principal e os arquivos dos seus subagentes em uma entrada só.
fn merge_sessions(sessions: Vec<LocalCliSession>) -> Vec<LocalCliSession> {
    let mut merged: BTreeMap<(String, String), LocalCliSession> = BTreeMap::new();
    for mut session in sessions {
        let key = (session.cli.clone(), session.id.clone());
        let Some(current) = merged.get_mut(&key) else {
            merged.insert(key, session);
            continue;
        };
        if current.subagent && !session.subagent {
            std::mem::swap(current, &mut session);
        }
        current.input_tokens += session.input_tokens;
        current.output_tokens += session.output_tokens;
        current.cache_read_tokens += session.cache_read_tokens;
        current.cache_write_tokens += session.cache_write_tokens;
        current.cost_usd += session.cost_usd;
        current.updated_at = current.updated_at.max(session.updated_at);
        if session.started_at > 0 && (current.started_at <= 0 || session.started_at < current.started_at) {
            current.started_at = session.started_at;
        }
        if current.started_at > 0 {
            current.duration_secs = current.duration_secs.max((current.updated_at - current.started_at).max(0) as u64);
        }
    }
    merged.into_values().collect()
}

fn build_session_summaries(
    sessions: Vec<LocalCliSession>,
    projects: &[Project],
    limit: Option<u32>,
) -> Vec<CliSessionSummary> {
    let max_items = limit.unwrap_or(100).clamp(1, 300) as usize;
    let mut sorted = merge_sessions(sessions);
    sorted.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
    // O limite vale por CLI, para uma não esconder as outras.
    let mut per_cli: BTreeMap<String, usize> = BTreeMap::new();
    sorted.retain(|s| {
        let count = per_cli.entry(s.cli.clone()).or_default();
        *count += 1;
        *count <= max_items
    });

    sorted
        .into_iter()
        .map(|s| {
            let (project_id, project_name) = match match_project(&s.cwd, projects) {
                Some((id, name)) => (Some(id), Some(name)),
                None => (None, None),
            };
            let resume_command = if s.cli == "cursor" && !cursor::resumable(&s.id) {
                String::new()
            } else {
                build_resume_command(&s.cli, &s.id).unwrap_or_default()
            };
            CliSessionSummary {
                id: s.id,
                cli: s.cli,
                project_id,
                project_name,
                cwd: s.cwd,
                title: s.title,
                model: s.model,
                input_tokens: s.input_tokens,
                output_tokens: s.output_tokens,
                cache_read_tokens: s.cache_read_tokens,
                cost_usd: s.cost_usd,
                messages_count: s.messages_count,
                started_at: s.started_at,
                updated_at: s.updated_at,
                duration_secs: s.duration_secs,
                resume_command,
            }
        })
        .collect()
}

/// Lista sessões locais do Claude Code, Codex CLI e Gemini CLI com comando `--resume` validado.
#[tauri::command]
pub async fn ai_cli_sessions(
    app: State<'_, App>,
    limit: Option<u32>,
) -> Result<Vec<CliSessionSummary>, String> {
    blocking(app, move |a| {
        let projects = {
            let db = a.db.lock().unwrap();
            db::list(&db)?
        };
        let mut sessions = scan_local_cli_sessions(400);
        sessions.extend(cursor::sessions(300));
        Ok(build_session_summaries(sessions, &projects, limit))
    })
    .await
}

// ---------------------------------------------------------------- comando 2: ai_build_handoff

#[derive(Debug, Default)]
struct HandoffContext {
    cwd: String,
    branch: Option<String>,
    modified_files: Vec<String>,
    diff_excerpt: String,
    session_cli: Option<String>,
    session_title: Option<String>,
    session_model: Option<String>,
    recent_excerpts: Vec<String>,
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

fn extract_jsonl_text(content: Option<&Value>) -> Option<String> {
    let content = content?;
    if let Some(s) = content.as_str() {
        return if is_ignored_prompt(s) {
            None
        } else {
            Some(s.to_string())
        };
    }
    let arr = content.as_array()?;
    let mut parts = Vec::new();
    for item in arr {
        let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
        if kind == "tool_result"
            || kind == "thinking"
            || kind == "tool_use"
            || item.get("thought").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        if let Some(text) = item.get("text").and_then(Value::as_str) {
            if !is_ignored_prompt(text) {
                parts.push(text);
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionCli {
    Claude,
    Codex,
    Gemini,
}

fn collect_session_candidates(
    dir: &Path,
    kind: SessionCli,
    depth: usize,
    max_depth: usize,
    out: &mut Vec<(i64, SessionCli, PathBuf)>,
) {
    let expected_ext = match kind {
        SessionCli::Claude | SessionCli::Codex => "jsonl",
        SessionCli::Gemini => "json",
    };
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            if depth < max_depth {
                collect_session_candidates(&path, kind, depth + 1, max_depth, out);
            }
        } else if ft.is_file() && path.extension().and_then(|e| e.to_str()) == Some(expected_ext) {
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

fn file_matches_session_id(path: &Path, kind: SessionCli, target_id: &str) -> bool {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if kind == SessionCli::Gemini {
        if stem == target_id || stem.ends_with(&format!("-{target_id}")) {
            return true;
        }
        let Ok(raw) = fs::read_to_string(path) else { return false };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else { return false };
        return val
            .get("sessionId")
            .or_else(|| val.get("session_id"))
            .and_then(Value::as_str)
            == Some(target_id);
    }
    if stem == target_id || stem.ends_with(&format!("-{target_id}")) {
        return true;
    }
    let Ok(file) = fs::File::open(path) else { return false };
    let reader = BufReader::new(file);
    for line in reader.lines().take(20) {
        let Ok(line) = line else { continue };
        let Ok(val) = serde_json::from_str::<Value>(line.trim()) else { continue };
        let found = match kind {
            SessionCli::Claude => val.get("sessionId").and_then(Value::as_str),
            SessionCli::Codex => val.pointer("/payload/id").and_then(Value::as_str),
            SessionCli::Gemini => None,
        };
        if found == Some(target_id) {
            return true;
        }
    }
    false
}

fn extract_recent_excerpts_from_gemini_json(path: &Path) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(path) else { return Vec::new() };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else { return Vec::new() };
    let Some(msgs) = val.get("messages").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut messages = Vec::new();
    for msg in msgs {
        let role = msg
            .get("type")
            .or_else(|| msg.get("role"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let label = match role {
            "user" => ts!("Usuário", "User"),
            "gemini" | "model" | "assistant" => ts!("Assistente", "Assistant"),
            _ => continue,
        };
        if let Some(text) = extract_jsonl_text(msg.get("content").or_else(|| msg.get("parts"))) {
            messages.push(format!("- **{label}**: {}", truncate_inline(&text, MAX_MESSAGE_CHARS)));
        }
    }

    if messages.len() > MAX_EXCERPT_MESSAGES {
        messages.split_off(messages.len() - MAX_EXCERPT_MESSAGES)
    } else {
        messages
    }
}

fn extract_recent_excerpts_from_jsonl(path: &Path, kind: SessionCli) -> Vec<String> {
    if kind == SessionCli::Gemini {
        return extract_recent_excerpts_from_gemini_json(path);
    }
    let Ok(file) = fs::File::open(path) else { return Vec::new() };
    let reader = BufReader::new(file);
    let mut messages: Vec<String> = Vec::new();

    for line in reader.lines() {
        let Ok(line) = line else { continue };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else { continue };
        let top_type = val.get("type").and_then(Value::as_str).unwrap_or("");

        match kind {
            SessionCli::Claude => {
                if top_type == "user" {
                    let is_meta = val.get("isMeta").and_then(Value::as_bool).unwrap_or(false);
                    if !is_meta {
                        if let Some(text) = extract_jsonl_text(val.pointer("/message/content")) {
                            messages.push(tr!("- **Usuário**: {}", "- **User**: {}", truncate_inline(&text, MAX_MESSAGE_CHARS)));
                        }
                    }
                } else if top_type == "assistant" {
                    if let Some(text) = extract_jsonl_text(val.pointer("/message/content")) {
                        messages.push(tr!("- **Assistente**: {}", "- **Assistant**: {}", truncate_inline(&text, MAX_MESSAGE_CHARS)));
                    }
                }
            }
            SessionCli::Codex => {
                let payload_type = val.pointer("/payload/type").and_then(Value::as_str).unwrap_or("");
                if top_type == "response_item" && payload_type == "message" {
                    let role = val.pointer("/payload/role").and_then(Value::as_str).unwrap_or("");
                    if matches!(role, "user" | "assistant") {
                        if let Some(text) = extract_jsonl_text(val.pointer("/payload/content")) {
                            let label = if role == "user" { ts!("Usuário", "User") } else { ts!("Assistente", "Assistant") };
                            messages.push(format!("- **{label}**: {}", truncate_inline(&text, MAX_MESSAGE_CHARS)));
                        }
                    }
                } else if top_type == "event_msg" && payload_type == "user_message" {
                    if let Some(msg) = val.pointer("/payload/message").and_then(Value::as_str) {
                        if !is_ignored_prompt(msg) {
                            messages.push(tr!("- **Usuário**: {}", "- **User**: {}", truncate_inline(msg, MAX_MESSAGE_CHARS)));
                        }
                    }
                } else if top_type == "event_msg" && payload_type == "agent_message" {
                    if let Some(msg) = val.pointer("/payload/message").and_then(Value::as_str) {
                        if !is_ignored_prompt(msg) {
                            messages.push(tr!("- **Assistente**: {}", "- **Assistant**: {}", truncate_inline(msg, MAX_MESSAGE_CHARS)));
                        }
                    }
                }
            }
            SessionCli::Gemini => {}
        }
    }

    if messages.len() > MAX_EXCERPT_MESSAGES {
        messages.split_off(messages.len() - MAX_EXCERPT_MESSAGES)
    } else {
        messages
    }
}

fn find_session_excerpts_in(
    claude_roots: &[PathBuf],
    codex_roots: &[PathBuf],
    gemini_roots: &[PathBuf],
    session_id: &str,
    cli_hint: Option<&str>,
) -> Vec<String> {
    let mut files = Vec::new();
    let check_claude = cli_hint.is_none_or(|c| c == "claude");
    let check_codex = cli_hint.is_none_or(|c| c == "codex");
    let check_gemini = cli_hint.is_none_or(|c| c == "gemini");

    if check_claude {
        for root in claude_roots {
            collect_session_candidates(root, SessionCli::Claude, 0, 4, &mut files);
        }
    }
    if check_codex {
        for root in codex_roots {
            collect_session_candidates(root, SessionCli::Codex, 0, 5, &mut files);
        }
    }
    if check_gemini {
        for root in gemini_roots {
            collect_session_candidates(root, SessionCli::Gemini, 0, 4, &mut files);
        }
    }
    // A conversa principal vem antes dos arquivos de subagentes, que têm o mesmo id.
    let is_subagent = |path: &Path| path.components().any(|c| c.as_os_str() == "subagents");
    files.sort_by(|a, b| is_subagent(&a.2).cmp(&is_subagent(&b.2)).then(b.0.cmp(&a.0)));
    files.truncate(400);

    for (_, kind, path) in files {
        if file_matches_session_id(&path, kind, session_id) {
            return extract_recent_excerpts_from_jsonl(&path, kind);
        }
    }
    Vec::new()
}

fn find_session_excerpts(session_id: &str, cli_hint: Option<&str>) -> Vec<String> {
    if cli_hint == Some("cursor") {
        return cursor::excerpts(session_id);
    }
    let homes = home_dirs();
    let claude_roots: Vec<PathBuf> = homes.iter().map(|h| h.join(".claude").join("projects")).collect();
    let codex_roots: Vec<PathBuf> = homes.iter().map(|h| h.join(".codex").join("sessions")).collect();
    let gemini_roots: Vec<PathBuf> = homes.iter().map(|h| h.join(".gemini").join("tmp")).collect();
    find_session_excerpts_in(&claude_roots, &codex_roots, &gemini_roots, session_id, cli_hint)
}

/// As conversas feitas na pasta de um projeto, da mais recente para a mais antiga.
pub(crate) fn sessions_of(a: &App, project: i64) -> Result<Vec<CliSessionSummary>, String> {
    let projects = db::list(&a.db.lock().unwrap())?;
    let mut sessions = scan_local_cli_sessions(400);
    sessions.extend(cursor::sessions(300));
    Ok(build_session_summaries(sessions, &projects, Some(300)).into_iter().filter(|s| s.project_id == Some(project)).collect())
}

/// As últimas mensagens de uma conversa: só o que as duas partes escreveram, sem ferramentas nem diff.
pub(crate) fn excerpts_of(id: &str, cli: &str) -> Result<Vec<String>, String> {
    Ok(find_session_excerpts(validate_session_id(id)?, Some(cli)))
}

fn format_file_change(f: &git::FileChange) -> String {
    let tag = if f.conflict {
        "C"
    } else if f.untracked {
        "?"
    } else {
        match f.code {
            ' ' => "M",
            other => {
                return format!("- `[{other}]` {}", f.path);
            }
        }
    };
    format!("- `[{tag}]` {}", f.path)
}

fn collect_git_context(cwd: &str, ctx: &mut HandoffContext) {
    if cwd.trim().is_empty() {
        return;
    }
    let Ok(location) = runner::resolve(cwd) else { return };
    if !Path::new(&location.host_dir).is_dir() {
        return;
    }
    let Ok(Some(repo)) = git::locate(&location).and_then(|r| r.at_root()) else {
        return;
    };
    if let Ok(status) = repo.status() {
        if !status.head.branch.is_empty() {
            ctx.branch = Some(status.head.branch);
        }
        ctx.modified_files = status
            .head
            .files
            .iter()
            .take(50)
            .map(format_file_change)
            .collect();
    }

    let mut diff_parts = Vec::new();
    if let Ok(staged) = repo.staged_diff() {
        if !staged.trim().is_empty() {
            diff_parts.push(staged);
        }
    }
    if let Ok(unstaged) = repo.runner().run(
        Some(repo.dir()),
        "git",
        &["diff", "--no-color", "--no-ext-diff", "-M", "--"],
    ) {
        if !unstaged.trim().is_empty() {
            diff_parts.push(unstaged);
        }
    }
    if !diff_parts.is_empty() {
        ctx.diff_excerpt = truncate_chars(&diff_parts.join("\n"), MAX_DIFF_CHARS);
    }
}

fn build_fallback_handoff_markdown(ctx: &HandoffContext) -> String {
    let dir_label = if ctx.cwd.is_empty() { ts!("(não informado)", "(not provided)") } else { &ctx.cwd };
    let branch_label = ctx.branch.as_deref().unwrap_or(ts!("(sem repositório Git)", "(no Git repository)"));

    let mut out = tr!(
        "## Handoff de Contexto\n\n\
         - **Diretório**: `{dir_label}`\n\
         - **Branch**: `{branch_label}`\n", "## Context handoff\n\n\
         - **Directory**: `{dir_label}`\n\
         - **Branch**: `{branch_label}`\n"
    );

    if let Some(cli) = ctx.session_cli.as_deref().filter(|s| !s.is_empty()) {
        let model = ctx.session_model.as_deref().filter(|s| !s.is_empty()).unwrap_or(ts!("padrão", "default"));
        out.push_str(&tr!("- **Sessão anterior**: `{cli}` ({model})\n", "- **Previous session**: `{cli}` ({model})\n"));
    }

    out.push_str(ts!("\n### Arquivos modificados\n", "\n### Modified files\n"));
    if ctx.modified_files.is_empty() {
        out.push_str(ts!("- Nenhuma alteração pendente no working tree.\n", "- No pending changes in the working tree.\n"));
    } else {
        for line in &ctx.modified_files {
            out.push_str(line);
            out.push('\n');
        }
    }

    out.push_str(ts!("\n### Resumo / Última atividade\n", "\n### Summary / Latest activity\n"));
    let mut has_activity = false;
    if let Some(title) = ctx.session_title.as_deref().filter(|s| !s.is_empty()) {
        out.push_str(&tr!("- **Tarefa inicial**: {title}\n", "- **Initial task**: {title}\n"));
        has_activity = true;
    }
    if !ctx.recent_excerpts.is_empty() {
        for msg in &ctx.recent_excerpts {
            out.push_str(msg);
            out.push('\n');
        }
        has_activity = true;
    }
    if !ctx.diff_excerpt.is_empty() {
        let preview = truncate_chars(&ctx.diff_excerpt, 2_000);
        out.push_str(&tr!("\n#### Trecho do diff\n```diff\n{preview}\n```\n", "\n#### Diff excerpt\n```diff\n{preview}\n```\n"));
        has_activity = true;
    }
    if !has_activity {
        out.push_str(ts!("- Sem histórico de sessão ou alterações pendentes registradas.\n", "- No session history or pending changes recorded.\n"));
    }

    out
}

fn build_handoff_brief(summary_markdown: &str) -> String {
    let body = truncate_chars(summary_markdown.trim(), MAX_HANDOFF_BRIEF_CHARS);
    tr!("Continue a tarefa a partir do seguinte handoff de contexto:\n\n{body}", "Continue the task from the following context handoff:\n\n{body}")
}

/// Monta resumo de handoff (offline ou via IA configurada) e comando pronto para abrir outra CLI.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn ai_build_handoff(
    app: State<'_, App>,
    project_id: Option<i64>,
    cwd: String,
    session_id: Option<String>,
    cli: Option<String>,
    target_agent: String,
    use_ai_summary: bool,
) -> Result<HandoffPayload, String> {
    blocking(app, move |a| {
        // Valida o agente alvo antes de qualquer operação de rede ou disco.
        crate::ai_sessions::build_launch_command(&target_agent, "", "default", "")?;

        let clean_sid = match session_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(sid) => Some(validate_session_id(sid)?.to_string()),
            None => None,
        };
        let clean_cli = cli
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let mut resolved_cwd = validate_cwd_input(&cwd)?;
        if resolved_cwd.is_empty() {
            if let Some(pid) = project_id {
                resolved_cwd = a.project(pid)?.path;
            }
        }

        let mut ctx = HandoffContext {
            cwd: resolved_cwd.clone(),
            session_cli: clean_cli.clone(),
            ..Default::default()
        };

        if let Some(sid) = clean_sid.as_deref() {
            let mut sessions = merge_sessions(scan_local_cli_sessions(400));
            sessions.extend(cursor::sessions(300));
            if let Some(found) = sessions.into_iter().find(|s| {
                s.id == sid && clean_cli.as_deref().is_none_or(|c| c == s.cli)
            }) {
                if ctx.cwd.is_empty() && !found.cwd.is_empty() {
                    ctx.cwd = found.cwd.clone();
                    resolved_cwd = found.cwd;
                }
                if ctx.session_cli.is_none() {
                    ctx.session_cli = Some(found.cli);
                }
                if !found.title.is_empty() {
                    ctx.session_title = Some(found.title);
                }
                if !found.model.is_empty() {
                    ctx.session_model = Some(found.model);
                }
            }
            ctx.recent_excerpts = find_session_excerpts(sid, ctx.session_cli.as_deref());
        }

        let git_cwd = ctx.cwd.clone();
        collect_git_context(&git_cwd, &mut ctx);
        let fallback_markdown = build_fallback_handoff_markdown(&ctx);

        let summary_markdown = if use_ai_summary {
            let settings = a.settings()?;
            let action = &settings.summary;
            let ai_ctx = a.ai_context(&settings);
            let fb = settings
                .fallback_enabled
                .then_some((settings.fallback.provider.as_str(), settings.fallback.model.as_str()));
            let cancel = AtomicBool::new(false);
            let raw_ctx = if ctx.diff_excerpt.is_empty() {
                fallback_markdown.clone()
            } else {
                tr!(
                    "{fallback_markdown}\n\n### Diff completo (até {MAX_DIFF_CHARS} chars)\n```diff\n{}\n```", "{fallback_markdown}\n\n### Full diff (up to {MAX_DIFF_CHARS} chars)\n```diff\n{}\n```",
                    ctx.diff_excerpt
                )
            };
            ask_tracked(
                &a.db,
                project_id,
                &action.provider,
                &action.model,
                &action.effort,
                "handoff",
                &HANDOFF_SKILL,
                &raw_ctx,
                &ai_ctx,
                &cancel,
                &mut |_| {},
                fb,
            )?
        } else {
            fallback_markdown
        };

        let brief = build_handoff_brief(&summary_markdown);
        let target_command =
            crate::ai_sessions::build_launch_command(&target_agent, "", "default", &brief)?;

        Ok(HandoffPayload {
            summary_markdown,
            target_command,
            cwd: resolved_cwd,
        })
    })
    .await
}

// ---------------------------------------------------------------- comandos 3 e 4: regras do projeto

/// Lista os arquivos permitidos de regras/MCP do projeto, informando existência e conteúdo.
#[tauri::command]
pub async fn ai_project_rules_list(
    app: State<'_, App>,
    project_id: i64,
) -> Result<Vec<RuleFileInfo>, String> {
    blocking(app, move |a| {
        let project = a.project(project_id)?;
        let location = a.load(&project, false)?.location;

        let mut files = Vec::with_capacity(ALLOWED_RULE_FILES.len());
        for filename in ALLOWED_RULE_FILES {
            match read_project_file(&location, filename)? {
                Some(content) => {
                    let size_bytes = content.len();
                    files.push(RuleFileInfo {
                        filename: filename.to_string(),
                        exists: true,
                        content,
                        size_bytes,
                    });
                }
                None => files.push(RuleFileInfo {
                    filename: filename.to_string(),
                    exists: false,
                    content: String::new(),
                    size_bytes: 0,
                }),
            }
        }
        Ok(files)
    })
    .await
}

/// Salva um arquivo da whitelist de regras/MCP do projeto de forma segura para Windows, Linux e WSL.
#[tauri::command]
pub async fn ai_project_rule_save(
    app: State<'_, App>,
    project_id: i64,
    filename: String,
    content: String,
) -> Result<(), String> {
    blocking(app, move |a| {
        let safe_name = validate_rule_filename(&filename)?;
        if safe_name == ".mcp.json" && !content.trim().is_empty() {
            serde_json::from_str::<Value>(&content)
                .map_err(|e| tr!("JSON inválido em .mcp.json: {e}", "Invalid JSON in .mcp.json: {e}"))?;
        }

        let project = a.project(project_id)?;
        let location = a.load(&project, false)?.location;
        write_project_file(&location, safe_name, &content)
    })
    .await
}

// ---------------------------------------------------------------- comando 5: ai_project_mcp_servers

fn format_mcp_entry(name: String, source: &str, obj: &serde_json::Map<String, Value>) -> McpServerInfo {
    let url = obj
        .get("url")
        .or_else(|| obj.get("serverUrl"))
        .or_else(|| obj.get("httpUrl"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");

    let explicit_transport = obj
        .get("type")
        .or_else(|| obj.get("transport"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if !url.is_empty() {
        let transport = explicit_transport
            .map(str::to_string)
            .unwrap_or_else(|| {
                if url.to_ascii_lowercase().contains("/sse") {
                    "sse".to_string()
                } else {
                    "http".to_string()
                }
            });
        return McpServerInfo {
            name,
            source: source.to_string(),
            command: url.to_string(),
            transport,
        };
    }

    let cmd = obj
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let args: Vec<&str> = obj
        .get("args")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();

    let command = if args.is_empty() {
        cmd.to_string()
    } else if cmd.is_empty() {
        args.join(" ")
    } else {
        format!("{cmd} {}", args.join(" "))
    };

    let transport = explicit_transport.unwrap_or("stdio").to_string();

    McpServerInfo {
        name,
        source: source.to_string(),
        command,
        transport,
    }
}

fn parse_mcp_servers_map(map_val: Option<&Value>, source: &str, out: &mut Vec<McpServerInfo>) {
    let Some(obj) = map_val.and_then(Value::as_object) else { return };
    for (name, val) in obj {
        if let Some(entry) = val.as_object() {
            out.push(format_mcp_entry(name.clone(), source, entry));
        }
    }
}

/// Faz parse da chave `mcpServers` de um `.mcp.json`.
pub fn parse_mcp_json(raw: &str, source: &str) -> Vec<McpServerInfo> {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    parse_mcp_servers_map(val.get("mcpServers"), source, &mut out);
    out
}

/// Faz parse do `~/.claude.json` lendo `mcpServers` globais e específicos do projeto.
pub fn parse_claude_json(raw: &str, project_paths: &[String]) -> Vec<McpServerInfo> {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    parse_mcp_servers_map(val.get("mcpServers"), "~/.claude.json (global)", &mut out);

    let project_variants: Vec<String> = project_paths
        .iter()
        .flat_map(|p| normalize_path_variants(p))
        .collect();

    if let Some(projects_obj) = val.get("projects").and_then(Value::as_object) {
        for (path_key, entry) in projects_obj {
            let key_variants = normalize_path_variants(path_key);
            let matches = key_variants
                .iter()
                .any(|kv| project_variants.iter().any(|pv| kv == pv));
            if matches {
                parse_mcp_servers_map(
                    entry.get("mcpServers"),
                    ts!("~/.claude.json (projeto)", "~/.claude.json (project)"),
                    &mut out,
                );
            }
        }
    }
    out
}

#[derive(Default)]
struct TomlMcpEntry {
    command: String,
    args: Vec<String>,
    url: String,
    transport: String,
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '#' => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn unquote_toml_str(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        let inner = &t[1..t.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return Some(out);
    }
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        return Some(t[1..t.len() - 1].to_string());
    }
    None
}

fn split_toml_header(inner: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;

    for ch in inner.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if in_double {
            current.push(ch);
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            current.push(ch);
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_double = true;
                current.push(ch);
            }
            '\'' => {
                in_single = true;
                current.push(ch);
            }
            '.' => {
                let seg = current.trim();
                let cleaned = unquote_toml_str(seg).unwrap_or_else(|| seg.to_string());
                if !cleaned.is_empty() {
                    parts.push(cleaned);
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    let seg = current.trim();
    let cleaned = unquote_toml_str(seg).unwrap_or_else(|| seg.to_string());
    if !cleaned.is_empty() {
        parts.push(cleaned);
    }
    parts
}

fn parse_toml_string_array(raw: &str) -> Vec<String> {
    let t = raw.trim();
    let Some(inner) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let mut current = String::new();
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;

    for ch in inner.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if in_double {
            current.push(ch);
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            current.push(ch);
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_double = true;
                current.push(ch);
            }
            '\'' => {
                in_single = true;
                current.push(ch);
            }
            ',' => {
                if let Some(s) = unquote_toml_str(&current) {
                    items.push(s);
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    if let Some(s) = unquote_toml_str(&current) {
        items.push(s);
    }
    items
}

fn bracket_balance(text: &str) -> i32 {
    let mut bal = 0_i32;
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for ch in text.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '[' => bal += 1,
            ']' => bal -= 1,
            _ => {}
        }
    }
    bal
}

/// Faz parse das seções `[mcp_servers.<nome>]` do `~/.codex/config.toml` sem dependências extras.
pub fn parse_codex_config_toml(raw: &str, source: &str) -> Vec<McpServerInfo> {
    let mut servers: BTreeMap<String, TomlMcpEntry> = BTreeMap::new();
    let mut current_server: Option<String> = None;
    let mut pending_key: Option<String> = None;
    let mut pending_val = String::new();

    let apply_kv = |server_name: &str, key: &str, val: &str, map: &mut BTreeMap<String, TomlMcpEntry>| {
        let entry = map.entry(server_name.to_string()).or_default();
        match key {
            "command" => {
                if let Some(s) = unquote_toml_str(val) {
                    entry.command = s;
                }
            }
            "args" => {
                entry.args = parse_toml_string_array(val);
            }
            "url" => {
                if let Some(s) = unquote_toml_str(val) {
                    entry.url = s;
                }
            }
            "type" | "transport" => {
                if let Some(s) = unquote_toml_str(val) {
                    entry.transport = s;
                }
            }
            _ => {}
        }
    };

    for raw_line in raw.lines() {
        let cleaned = strip_toml_comment(raw_line).trim();
        if cleaned.is_empty() {
            continue;
        }

        if let Some(key) = pending_key.take() {
            pending_val.push(' ');
            pending_val.push_str(cleaned);
            if bracket_balance(&pending_val) <= 0 {
                if let Some(server) = current_server.as_deref() {
                    apply_kv(server, &key, &pending_val, &mut servers);
                }
                pending_val.clear();
            } else {
                pending_key = Some(key);
            }
            continue;
        }

        if cleaned.starts_with('[') && cleaned.ends_with(']') && !cleaned.starts_with("[[") {
            let inner = &cleaned[1..cleaned.len() - 1];
            let segs = split_toml_header(inner);
            if segs.len() == 2 && segs[0] == "mcp_servers" {
                let name = segs[1].clone();
                servers.entry(name.clone()).or_default();
                current_server = Some(name);
            } else {
                current_server = None;
            }
            continue;
        }

        let Some(server) = current_server.as_deref() else {
            continue;
        };
        let Some((k, v)) = cleaned.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if val.starts_with('[') && bracket_balance(val) > 0 {
            pending_key = Some(key.to_string());
            pending_val = val.to_string();
        } else {
            apply_kv(server, key, val, &mut servers);
        }
    }

    servers
        .into_iter()
        .map(|(name, entry)| {
            if !entry.url.is_empty() {
                let transport = if !entry.transport.is_empty() {
                    entry.transport
                } else if entry.url.to_ascii_lowercase().contains("/sse") {
                    "sse".to_string()
                } else {
                    "http".to_string()
                };
                McpServerInfo {
                    name,
                    source: source.to_string(),
                    command: entry.url,
                    transport,
                }
            } else {
                let command = if entry.args.is_empty() {
                    entry.command
                } else if entry.command.is_empty() {
                    entry.args.join(" ")
                } else {
                    format!("{} {}", entry.command, entry.args.join(" "))
                };
                let transport = if entry.transport.is_empty() {
                    "stdio".to_string()
                } else {
                    entry.transport
                };
                McpServerInfo {
                    name,
                    source: source.to_string(),
                    command,
                    transport,
                }
            }
        })
        .collect()
}

/// Lista servidores MCP configurados no projeto (`.mcp.json`), `~/.claude.json` e `~/.codex/config.toml`.
#[tauri::command]
pub async fn ai_project_mcp_servers(
    app: State<'_, App>,
    project_id: i64,
) -> Result<Vec<McpServerInfo>, String> {
    blocking(app, move |a| {
        let project = a.project(project_id)?;
        let location = a.load(&project, false)?.location;

        let mut servers = Vec::new();

        if let Some(raw_mcp) = read_project_file(&location, ".mcp.json")? {
            servers.extend(parse_mcp_json(&raw_mcp, ".mcp.json"));
        }

        let project_paths = vec![
            project.path,
            location.host_dir.clone(),
            location.exec_dir.clone(),
        ];

        for home in home_dirs() {
            let claude_json_path = home.join(".claude.json");
            if let Ok(raw_claude) = fs::read_to_string(&claude_json_path) {
                servers.extend(parse_claude_json(&raw_claude, &project_paths));
            }

            let codex_toml_path = home.join(".codex").join("config.toml");
            if let Ok(raw_codex) = fs::read_to_string(&codex_toml_path) {
                servers.extend(parse_codex_config_toml(&raw_codex, "~/.codex/config.toml"));
            }
        }

        Ok(servers)
    })
    .await
}

// ---------------------------------------------------------------- testes unitários

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let uniq = format!(
            "sheepdesk-ai-history-{name}-{}",
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        );
        let dir = std::env::temp_dir().join(uniq);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn junta_subagentes_na_sessao_principal() {
        let session = |subagent: bool, title: &str, updated_at: i64| LocalCliSession {
            id: "mesma".into(),
            cli: "claude".into(),
            cwd: "/srv/x".into(),
            title: title.into(),
            model: String::new(),
            input_tokens: 10,
            output_tokens: 1,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            cost_usd: 0.0,
            messages_count: 1,
            started_at: updated_at,
            updated_at,
            duration_secs: 0,
            subagent,
            daily: Vec::new(),
        };
        let out = build_session_summaries(
            vec![session(true, "sub", 30), session(false, "principal", 10), session(true, "sub 2", 20)],
            &[],
            None,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "principal");
        assert_eq!(out[0].input_tokens, 30);
        assert_eq!(out[0].updated_at, 30);
    }

    #[test]
    fn valida_whitelist_e_rejeita_path_traversal() {
        for allowed in ALLOWED_RULE_FILES {
            assert_eq!(validate_rule_filename(allowed).unwrap(), allowed);
        }
        assert!(validate_rule_filename("../.env").is_err());
        assert!(validate_rule_filename("foo.txt").is_err());
        assert!(validate_rule_filename("/CLAUDE.md").is_err());
        assert!(validate_rule_filename(".gemini/../.env").is_err());
        assert!(validate_rule_filename("CLAUDE.md ").is_err());
    }

    #[test]
    fn parser_mcp_json_stdio_e_http_sse() {
        let raw = r##"{
            "mcpServers": {
                "filesystem": {
                    "command": "npx",
                    "args": ["-y", "@modelcontextprotocol/server-filesystem", "/tmp"]
                },
                "docs_sse": {
                    "type": "sse",
                    "url": "https://mcp.example.com/sse"
                },
                "api_http": {
                    "url": "https://api.example.com/mcp"
                }
            }
        }"##;

        let parsed = parse_mcp_json(raw, ".mcp.json");
        assert_eq!(parsed.len(), 3);

        let api = parsed.iter().find(|s| s.name == "api_http").unwrap();
        assert_eq!(api.transport, "http");
        assert_eq!(api.command, "https://api.example.com/mcp");
        assert_eq!(api.source, ".mcp.json");

        let sse = parsed.iter().find(|s| s.name == "docs_sse").unwrap();
        assert_eq!(sse.transport, "sse");
        assert_eq!(sse.command, "https://mcp.example.com/sse");

        let fs_srv = parsed.iter().find(|s| s.name == "filesystem").unwrap();
        assert_eq!(fs_srv.transport, "stdio");
        assert_eq!(
            fs_srv.command,
            "npx -y @modelcontextprotocol/server-filesystem /tmp"
        );
    }

    #[test]
    fn parser_claude_json_global_e_projeto() {
        let raw = r##"{
            "mcpServers": {
                "global_srv": { "command": "uvx", "args": ["mcp-global"] }
            },
            "projects": {
                "/home/user/meu-app": {
                    "mcpServers": {
                        "proj_srv": { "type": "http", "url": "http://localhost:8080/mcp" }
                    }
                },
                "/home/user/outro-app": {
                    "mcpServers": {
                        "ignored_srv": { "command": "node", "args": ["other.js"] }
                    }
                }
            }
        }"##;

        let parsed = parse_claude_json(raw, &["/home/user/meu-app/".to_string()]);
        assert_eq!(parsed.len(), 2);
        assert!(parsed
            .iter()
            .any(|s| s.name == "global_srv" && s.source == "~/.claude.json (global)"));
        assert!(parsed
            .iter()
            .any(|s| s.name == "proj_srv" && s.source == "~/.claude.json (projeto)" && s.transport == "http"));
        assert!(!parsed.iter().any(|s| s.name == "ignored_srv"));
    }

    #[test]
    fn parser_codex_config_toml_secoes_e_subtabelas() {
        let raw = r##"
model = "gpt-5"

[mcp_servers.foo]
command = "npx"
args = [
  "-y",
  "@upstash/context7-mcp", # comentário inline
]

[mcp_servers.foo.env]
API_KEY = "segredo"

[mcp_servers."remote-sse"]
url = "https://mcp.example.com/sse"
type = "sse"

[profiles.default]
approval_policy = "on-request"
"##;

        let parsed = parse_codex_config_toml(raw, "~/.codex/config.toml");
        assert_eq!(parsed.len(), 2);

        let foo = parsed.iter().find(|s| s.name == "foo").unwrap();
        assert_eq!(foo.transport, "stdio");
        assert_eq!(foo.command, "npx -y @upstash/context7-mcp");
        assert_eq!(foo.source, "~/.codex/config.toml");

        let remote = parsed.iter().find(|s| s.name == "remote-sse").unwrap();
        assert_eq!(remote.transport, "sse");
        assert_eq!(remote.command, "https://mcp.example.com/sse");
    }

    #[test]
    fn gera_resume_command_valido_e_rejeita_inseguros() {
        assert_eq!(
            build_resume_command("claude", "550e8400-e29b-41d4-a716-446655440000").unwrap(),
            "claude --resume 550e8400-e29b-41d4-a716-446655440000"
        );
        assert_eq!(
            build_resume_command("codex", "rollout_2026-01").unwrap(),
            "codex resume rollout_2026-01"
        );
        assert_eq!(
            build_resume_command("gemini", "abc123").unwrap(),
            "gemini --resume abc123"
        );
        assert!(build_resume_command("claude", "").is_err());
        assert!(build_resume_command("claude", "-rf").is_err());
        assert!(build_resume_command("claude", "abc;rm -rf /").is_err());
        assert!(build_resume_command("codex", "../etc/passwd").is_err());
        assert!(build_resume_command("gemini", "-rf").is_err());
        assert!(build_resume_command("cursor", "-rf").is_err());
    }

    #[test]
    fn handoff_offline_fallback_e_associacao_projeto_sqlite() {
        let dir = temp_dir("handoff-offline");
        let claude_root = dir.join(".claude").join("projects").join("proj");
        fs::create_dir_all(&claude_root).unwrap();
        let jsonl = claude_root.join("sess-123.jsonl");
        fs::write(
            &jsonl,
            concat!(
                r##"{"type":"user","sessionId":"sess-123","cwd":"/srv/meu-repo","message":{"content":"Corrigir bug no login"}}"##,
                "\n",
                r##"{"type":"assistant","sessionId":"sess-123","message":{"content":[{"type":"text","text":"Encontrei o problema no middleware JWT."}]}}"##,
                "\n"
            ),
        )
        .unwrap();

        let excerpts = find_session_excerpts_in(
            &[dir.join(".claude").join("projects")],
            &[],
            &[],
            "sess-123",
            Some("claude"),
        );
        assert_eq!(excerpts.len(), 2);
        assert!(excerpts[0].contains("Corrigir bug no login"));
        assert!(excerpts[1].contains("middleware JWT"));

        let ctx = HandoffContext {
            cwd: "/srv/meu-repo".into(),
            branch: Some("feat/auth-fix".into()),
            modified_files: vec!["- `[M]` src/auth.rs".into()],
            diff_excerpt: "+let ok = verify_jwt(token);".into(),
            session_cli: Some("claude".into()),
            session_title: Some("Corrigir bug no login".into()),
            session_model: Some("claude-sonnet-4".into()),
            recent_excerpts: excerpts,
        };
        let md = build_fallback_handoff_markdown(&ctx);
        assert!(md.contains("`/srv/meu-repo`"));
        assert!(md.contains("`feat/auth-fix`"));
        assert!(md.contains("src/auth.rs"));
        assert!(md.contains("middleware JWT"));

        let brief = build_handoff_brief(&md);
        let cmd = crate::ai_sessions::build_launch_command("codex", "", "default", &brief).unwrap();
        assert!(cmd.starts_with("codex "));
        assert!(cmd.contains("feat/auth-fix"));

        // Valida também o match de projeto em SQLite :memory:
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE projects (id INTEGER PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE, port_overrides TEXT NOT NULL DEFAULT '{}', workspace TEXT NOT NULL DEFAULT 'Pessoal');",
        )
        .unwrap();
        db::add(&conn, "MeuRepo", "/srv/meu-repo").unwrap();
        let projects = db::list(&conn).unwrap();

        let summaries = build_session_summaries(
            vec![LocalCliSession {
                id: "sess-123".into(),
                cli: "claude".into(),
                cwd: "/srv/meu-repo/sub".into(),
                title: "Corrigir bug no login".into(),
                model: "claude-sonnet-4".into(),
                input_tokens: 100,
                output_tokens: 50,
                cache_read_tokens: 10,
                cache_write_tokens: 0,
                cost_usd: 0.01,
                messages_count: 2,
                started_at: 1_699_999_700,
                updated_at: 1_700_000_000,
                duration_secs: 300,
                subagent: false,
                daily: Vec::new(),
            }],
            &projects,
            Some(10),
        );
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].project_name.as_deref(), Some("MeuRepo"));
        assert_eq!(summaries[0].started_at, 1_699_999_700);
        assert_eq!(summaries[0].updated_at, 1_700_000_000);
        assert_eq!(summaries[0].duration_secs, 300);
        assert_eq!(summaries[0].resume_command, "claude --resume sess-123");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gemini_excerpts_e_propagacao_duracao_sessao() {
        let dir = temp_dir("gemini-excerpts");
        let chats_dir = dir.join("projhash").join("chats");
        fs::create_dir_all(&chats_dir).unwrap();
        let json_path = chats_dir.join("session-2026-01-01T10-00-gem01.json");
        fs::write(
            &json_path,
            r##"{
                "sessionId": "gem-sess-01",
                "messages": [
                    { "type": "user", "content": "Analise o módulo de cache" },
                    { "type": "info", "content": "Mensagem informativa ignorada" },
                    { "type": "gemini", "content": [{ "text": "O cache usa HashMap em memória." }] }
                ]
            }"##,
        )
        .unwrap();

        let excerpts = find_session_excerpts_in(&[], &[], &[dir.clone()], "gem-sess-01", Some("gemini"));
        assert_eq!(excerpts.len(), 2);
        assert!(excerpts[0].contains("Analise o módulo de cache"));
        assert!(excerpts[1].contains("HashMap em memória"));

        // Sessão inexistente retorna vazio graciosamente sem erro.
        let missing = find_session_excerpts_in(&[], &[], &[dir.clone()], "nao-existe", Some("gemini"));
        assert!(missing.is_empty());

        let summaries = build_session_summaries(
            vec![LocalCliSession {
                id: "gem-sess-01".into(),
                cli: "gemini".into(),
                cwd: "/srv/outro".into(),
                title: "Analise o módulo de cache".into(),
                model: "gemini-2.5-pro".into(),
                input_tokens: 200,
                output_tokens: 80,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                cost_usd: 0.02,
                messages_count: 2,
                started_at: 1_700_000_000,
                updated_at: 1_700_000_420,
                duration_secs: 420,
                subagent: false,
                daily: Vec::new(),
            }],
            &[],
            Some(10),
        );
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].started_at, 1_700_000_000);
        assert_eq!(summaries[0].duration_secs, 420);
        assert_eq!(summaries[0].resume_command, "gemini --resume gem-sess-01");

        let _ = fs::remove_dir_all(&dir);
    }
}
