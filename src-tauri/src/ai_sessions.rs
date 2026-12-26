//! Gerenciamento de sessões de agentes de IA em worktrees isolados (Mission Control).
//!
//! Cada sessão cria (ou reaproveita) um git worktree dedicado fora da pasta principal
//! do projeto, monta o comando inicial para o PTY e acompanha alterações, diff, merge
//! e limpeza sem bloquear a thread da interface.

use crate::ai;
use crate::db;
use crate::git::{self, Commit, FileChange, Repo};
use crate::review::{self, Review};
use crate::runner::{Location, Runner};
use crate::work::{self, IssueRef, Work};
use crate::work_start::{self, Flow, Place};
use crate::work_clean::{clean, clean_session, session_loss, Target};
use crate::{blocking, App};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::State;

pub fn prepare(db: &Connection) -> Result<(), String> {
    // As conversas nascem e somem com os trabalhos.
    db.execute_batch(crate::work_talk::SCHEMA).map_err(err)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS ai_agent_sessions (
            id TEXT PRIMARY KEY,
            project_id INTEGER NOT NULL,
            agent TEXT NOT NULL,
            model TEXT NOT NULL DEFAULT '',
            branch TEXT NOT NULL,
            base_branch TEXT NOT NULL,
            worktree_path TEXT NOT NULL,
            prompt TEXT NOT NULL DEFAULT '',
            permission_mode TEXT NOT NULL DEFAULT 'default',
            task_id INTEGER,
            status TEXT NOT NULL DEFAULT 'running',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            arena_id TEXT
        );
        CREATE TABLE IF NOT EXISTS ai_session_reviews (
            session_id TEXT PRIMARY KEY,
            reviewer_provider TEXT NOT NULL,
            reviewer_model TEXT NOT NULL DEFAULT '',
            data TEXT NOT NULL,
            fix_prompt TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            code TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS ai_playbooks (
            project_id INTEGER PRIMARY KEY,
            enabled INTEGER NOT NULL DEFAULT 0,
            run_tests INTEGER NOT NULL DEFAULT 1,
            custom_command TEXT NOT NULL DEFAULT '',
            updated_at INTEGER NOT NULL
        );",
    )
    .map_err(err)?;
    db.execute_batch(crate::work::SCHEMA).map_err(err)?;
    // Uma revisão de antes desta coluna não diz em qual código foi feita: conta como desatualizada.
    match db.execute("ALTER TABLE ai_session_reviews ADD COLUMN code TEXT NOT NULL DEFAULT ''", []) {
        Err(e) if !e.to_string().contains("duplicate column") => return Err(err(e)),
        _ => {}
    }

    let cols: Vec<String> = {
        let mut stmt = db.prepare("PRAGMA table_info(ai_agent_sessions)").map_err(err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        rows
    };
    if !cols.iter().any(|c| c == "arena_id") {
        db.execute("ALTER TABLE ai_agent_sessions ADD COLUMN arena_id TEXT", [])
            .map_err(err)?;
    }
    Ok(())
}

const MAX_DIFF_BYTES: usize = 200 * 1024;
const MAX_SESSIONS_LIST: usize = 60;
/// Quantas são olhadas ao procurar as de uma tarefa ou issue.
const MAX_SESSIONS_READ: usize = 500;
const VERSION_TIMEOUT: Duration = Duration::from_secs(3);

static ID_SEQ: AtomicU64 = AtomicU64::new(1);

const CLI_DEFS: [(&str, &str, &str); 4] = [
    ("claude", "Claude Code", "claude"),
    ("codex", "OpenAI Codex", "codex"),
    ("cursor", "Cursor Agent", "cursor-agent"),
    ("gemini", "Gemini CLI", "gemini"),
];

/// Informações de disponibilidade e versão de uma CLI de agente de IA.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AiCliInfo {
    pub id: String,
    pub name: String,
    pub command: String,
    pub available: bool,
    pub version: String,
}

/// Registro persistido de uma sessão de agente em `ai_agent_sessions`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AiSessionRecord {
    pub id: String,
    pub project_id: i64,
    pub agent: String,
    pub model: String,
    pub branch: String,
    pub base_branch: String,
    pub worktree_path: String,
    pub prompt: String,
    pub permission_mode: String,
    pub task_id: Option<i64>,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub arena_id: Option<String>,
}

/// Resultado do lançamento paralelo em Modo Arena (2 agentes/worktrees competindo).
#[derive(Debug, Clone, Serialize)]
pub struct ArenaLaunchResult {
    pub arena_id: String,
    pub session_a: LaunchSessionResult,
    pub session_b: LaunchSessionResult,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectPlaybook {
    pub project_id: i64,
    pub enabled: bool,
    pub run_tests: bool,
    pub custom_command: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlaybookRunResult {
    pub ok: bool,
    pub summary: String,
    pub tests_ok: Option<bool>,
    pub command_ok: Option<bool>,
    pub output: String,
    pub duration_ms: u64,
}

/// Resposta da criação de sessão: registro salvo e comando pronto para abrir no terminal PTY.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LaunchSessionResult {
    pub session: AiSessionRecord,
    pub launch_command: String,
}

/// Visão enriquecida para o painel Mission Control, com status leve do worktree.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AiSessionView {
    pub id: String,
    pub project_id: i64,
    pub project_name: String,
    pub agent: String,
    pub model: String,
    pub branch: String,
    pub base_branch: String,
    pub worktree_path: String,
    pub prompt: String,
    pub permission_mode: String,
    pub task_id: Option<i64>,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub changed_files: usize,
    pub insertions: u32,
    pub deletions: u32,
    /// O trabalho é na pasta do projeto: ela nunca é removida.
    pub in_project: bool,
    /// O ralph está executando fases nele agora.
    pub running: bool,
    pub worktree_exists: bool,
    pub ahead_commits: usize,
    pub arena_id: Option<String>,
    pub work: work::WorkView,
}

/// Resultado da revisão cruzada (Cross-AI Review) de um worktree por outro provedor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreeCrossReview {
    pub session_id: String,
    pub reviewer_provider: String,
    pub reviewer_model: String,
    pub review: Review,
    pub fix_prompt: String,
    pub created_at: i64,
    /// O código que foi revisado. Vazio: não se sabe.
    #[serde(default)]
    pub code: String,
}

/// Revisão completa das alterações de um worktree para o modal de diff e merge.
#[derive(Debug, Serialize)]
pub struct WorktreeReview {
    pub session_id: String,
    pub branch: String,
    pub base_branch: String,
    pub files: Vec<FileChange>,
    pub diff: String,
    pub commits: Vec<Commit>,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

pub(crate) fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub(crate) fn next_session_id() -> String {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("ai-{now_ms}-{seq}")
}

/// Remove sessões e playbooks vinculados quando um projeto é excluído do SheepDesk.
pub fn forget_project(db: &Connection, project_id: i64) -> Result<(), String> {
    db.execute(
        "DELETE FROM ai_session_reviews WHERE session_id IN (SELECT id FROM ai_agent_sessions WHERE project_id = ?1)",
        [project_id],
    )
    .map_err(err)?;
    db.execute("DELETE FROM ai_session_work WHERE session_id IN (SELECT id FROM ai_agent_sessions WHERE project_id = ?1)", [project_id])
        .map_err(err)?;
    db.execute("DELETE FROM ai_playbooks WHERE project_id = ?1", [project_id])
        .map_err(err)?;
    db.execute("DELETE FROM ai_agent_sessions WHERE project_id = ?1", [project_id])
        .map(|_| ())
        .map_err(err)
}

fn validate_agent(agent: &str) -> Result<&'static str, String> {
    match agent {
        "claude" => Ok("claude"),
        "codex" => Ok("codex"),
        "cursor" => Ok("cursor-agent"),
        "gemini" => Ok("gemini"),
        _ => Err(tr!("Agente de IA desconhecido: {agent}", "Unknown AI agent: {agent}")),
    }
}

fn validate_permission_mode(mode: &str) -> Result<&'static str, String> {
    match mode {
        "plan" => Ok("plan"),
        "default" => Ok("default"),
        "auto" => Ok("auto"),
        _ => Err(tr!("Modo de permissão inválido: {mode}", "Invalid permission mode: {mode}")),
    }
}

fn validate_session_status(status: &str) -> Result<&'static str, String> {
    match status {
        "running" => Ok("running"),
        "waiting" => Ok("waiting"),
        "done" => Ok("done"),
        "merged" => Ok("merged"),
        "archived" => Ok("archived"),
        _ => Err(tr!("Status de sessão inválido: {status}", "Invalid session status: {status}")),
    }
}

fn validate_model(model: &str) -> Result<String, String> {
    let model = model.trim();
    if model.is_empty() {
        return Ok(String::new());
    }
    let valid = !model.starts_with('-')
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._:/[]".contains(&b));
    if !valid {
        return Err(tr!("Nome de modelo inválido: {model}", "Invalid model name: {model}"));
    }
    Ok(model.to_string())
}

fn validate_branch_name(name: &str, label: &str) -> Result<String, String> {
    let name = name.trim();
    let invalid = name.is_empty()
        || name == "@"
        || name.starts_with('-')
        || name.starts_with('/')
        || name.ends_with('/')
        || name.ends_with('.')
        || name.contains("//")
        || name.contains("..")
        || name.contains("@{")
        || name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c))
        || name
            .split('/')
            .any(|seg| seg.is_empty() || seg.starts_with('.') || seg.ends_with(".lock"));
    if invalid {
        return Err(tr!("{label} inválida: {name}", "Invalid {label}: {name}"));
    }
    Ok(name.to_string())
}

/// Remove caracteres de controle perigosos preservando quebras `\n` e `\t`.
fn sanitize_prompt(prompt: &str) -> String {
    let normalized = prompt.replace("\r\n", "\n");
    normalized
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || (!c.is_control() && c != '\x7f'))
        .collect()
}

/// Escapa um argumento com aspas simples POSIX seguras contra injeção de shell.
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Monta o comando interativo da CLI para execução dentro do PTY no worktree.
pub fn build_launch_command(
    agent: &str,
    model: &str,
    permission_mode: &str,
    prompt: &str,
) -> Result<String, String> {
    let binary = validate_agent(agent)?;
    let mode = validate_permission_mode(permission_mode)?;
    let model = validate_model(model)?;
    let clean_prompt = sanitize_prompt(prompt);
    let has_prompt = !clean_prompt.trim().is_empty();

    let mut parts: Vec<String> = vec![binary.to_string()];

    if !model.is_empty() {
        parts.push("--model".into());
        let formatted_model = if model.contains(['[', ']']) {
            shell_quote(&model)
        } else {
            model
        };
        parts.push(formatted_model);
    }

    match agent {
        "claude" => {
            if mode == "plan" {
                parts.push("--permission-mode".into());
                parts.push("plan".into());
            } else if mode == "auto" {
                parts.push("--dangerously-skip-permissions".into());
            }
            if has_prompt {
                if clean_prompt.starts_with('-') {
                    parts.push("--".into());
                }
                parts.push(shell_quote(&clean_prompt));
            }
        }
        "codex" => {
            if mode == "plan" {
                parts.push("--sandbox".into());
                parts.push("read-only".into());
            } else if mode == "auto" {
                parts.push("--full-auto".into());
            }
            if has_prompt {
                if clean_prompt.starts_with('-') {
                    parts.push("--".into());
                }
                parts.push(shell_quote(&clean_prompt));
            }
        }
        "cursor" => {
            if mode == "plan" {
                parts.push("--mode".into());
                parts.push("ask".into());
            } else if mode == "auto" {
                parts.push("--force".into());
            }
            if has_prompt {
                if clean_prompt.starts_with('-') {
                    parts.push("--".into());
                }
                parts.push(shell_quote(&clean_prompt));
            }
        }
        "gemini" => {
            if mode == "auto" {
                parts.push("--yolo".into());
            }
            if has_prompt {
                let effective_prompt = if mode == "plan" {
                    tr!(
                        "Modo planejamento (não altere arquivos; analise o código e proponha um plano primeiro):\n\n{clean_prompt}", "Planning mode (do not change files; analyze the code and propose a plan first):\n\n{clean_prompt}"
                    )
                } else {
                    clean_prompt
                };
                parts.push("-i".into());
                parts.push(shell_quote(&effective_prompt));
            } else if mode == "plan" {
                parts.push("-i".into());
                parts.push(shell_quote(
                    ts!("Modo planejamento (não altere arquivos; analise o código e proponha um plano primeiro).", "Planning mode (do not change files; analyze the code and propose a plan first)."),
                ));
            }
        }
        _ => unreachable!(),
    }

    Ok(parts.join(" "))
}

fn split_parent_and_name(path: &str) -> Option<(String, String, char)> {
    let sep = if path.contains('\\') && !path.contains('/') {
        '\\'
    } else {
        '/'
    };
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None;
    }
    let idx = trimmed.rfind(['/', '\\'])?;
    let parent = &trimmed[..idx];
    let name = &trimmed[idx + 1..];
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let parent_str = if parent.is_empty() && path.starts_with('/') {
        "/".to_string()
    } else if parent.is_empty() {
        return None;
    } else {
        parent.to_string()
    };
    Some((parent_str, name.to_string(), sep))
}

fn slugify_branch(branch: &str) -> Result<String, String> {
    let trimmed = branch.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || trimmed.contains(['\0', '\n', '\r'])
    {
        return Err(tr!("Branch inválida para caminho de worktree: {branch}", "Invalid branch for a worktree path: {branch}"));
    }

    let mut slug = String::with_capacity(trimmed.len());
    let mut prev_dash = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            slug.push(ch);
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let slug = slug.trim_matches('-');
    let slug: String = slug.chars().take(100).collect();
    let slug = slug.trim_end_matches('-').to_string();
    if slug.is_empty() {
        return Err(tr!("Branch inválida para caminho de worktree: {branch}", "Invalid branch for a worktree path: {branch}"));
    }
    Ok(slug)
}

/// Constrói `<parent_of_repo>/.sheepdesk-worktrees/<repo_name>/<safe_slug_of_branch>`.
/// Bloqueia `..`, caracteres de controle e qualquer escape para fora de `.sheepdesk-worktrees`.
pub fn safe_worktree_path(repo_dir: &str, branch: &str) -> Result<String, String> {
    let repo_trimmed = repo_dir.trim();
    if repo_trimmed.is_empty()
        || repo_trimmed.starts_with('-')
        || repo_trimmed.contains(['\0', '\n', '\r'])
        || repo_trimmed
            .split(['/', '\\'])
            .any(|seg| seg == "..")
    {
        return Err(tr!("Caminho de repositório inválido: {repo_dir}", "Invalid repository path: {repo_dir}"));
    }

    let (parent, repo_name, sep) = split_parent_and_name(repo_trimmed)
        .ok_or_else(|| tr!("Não foi possível determinar a pasta pai do repositório: {repo_dir}", "Could not determine the parent folder of the repository: {repo_dir}"))?;

    if repo_name == ".sheepdesk-worktrees" {
        return Err(ts!("Não é permitido aninhar worktree dentro de .sheepdesk-worktrees", "Nesting a worktree inside .sheepdesk-worktrees is not allowed").into());
    }

    let slug = slugify_branch(branch)?;
    let prefix = if parent == "/" {
        String::new()
    } else {
        parent
    };
    let full = format!("{prefix}{sep}.sheepdesk-worktrees{sep}{repo_name}{sep}{slug}");

    if full
        .split(['/', '\\'])
        .any(|seg| seg == ".." || seg == ".")
    {
        return Err(ts!("Caminho de worktree inseguro", "Unsafe worktree path").into());
    }
    Ok(full)
}

pub(crate) fn probe_cli_version(tool: &ai::Tool) -> String {
    let mut cmd = if cfg!(windows) && tool.runner == Runner::Native {
        tool.runner.build(None, &tool.path, &["--version"])
    } else {
        let script = format!("{}\"$0\" \"$@\"", ai::prelude());
        tool.runner
            .build(None, "bash", &["-lc", &script, &tool.path, "--version"])
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let Ok(mut child) = cmd.spawn() else {
        return String::new();
    };

    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() >= VERSION_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return String::new();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(_) => return String::new(),
        }
    }

    let mut out = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_end(&mut out);
    }
    let mut text = String::from_utf8_lossy(&out).trim().to_string();
    if text.is_empty() {
        let mut err_buf = Vec::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_end(&mut err_buf);
        }
        text = String::from_utf8_lossy(&err_buf).trim().to_string();
    }

    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .chars()
        .take(120)
        .collect()
}

fn session_from_row(r: &rusqlite::Row) -> rusqlite::Result<AiSessionRecord> {
    Ok(AiSessionRecord {
        id: r.get(0)?,
        project_id: r.get(1)?,
        agent: r.get(2)?,
        model: r.get(3)?,
        branch: r.get(4)?,
        base_branch: r.get(5)?,
        worktree_path: r.get(6)?,
        prompt: r.get(7)?,
        permission_mode: r.get(8)?,
        task_id: r.get(9)?,
        status: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
        arena_id: r.get(13)?,
    })
}

const SELECT_SESSION: &str = "
    SELECT id, project_id, agent, model, branch, base_branch, worktree_path,
           prompt, permission_mode, task_id, status, created_at, updated_at, arena_id
    FROM ai_agent_sessions";

pub(crate) fn insert_session(db: &Connection, record: &AiSessionRecord) -> Result<(), String> {
    db.execute(
        "INSERT INTO ai_agent_sessions (
            id, project_id, agent, model, branch, base_branch, worktree_path,
            prompt, permission_mode, task_id, status, created_at, updated_at, arena_id
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            record.id,
            record.project_id,
            record.agent,
            record.model,
            record.branch,
            record.base_branch,
            record.worktree_path,
            record.prompt,
            record.permission_mode,
            record.task_id,
            record.status,
            record.created_at,
            record.updated_at,
            record.arena_id,
        ],
    )
    .map(|_| ())
    .map_err(err)
}

pub(crate) fn get_session(db: &Connection, id: &str) -> Result<AiSessionRecord, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err(ts!("Informe o identificador da sessão", "Enter the session identifier").into());
    }
    db.query_row(&format!("{SELECT_SESSION} WHERE id = ?1"), [id], session_from_row)
        .optional()
        .map_err(err)?
        .ok_or_else(|| ts!("Sessão de IA não encontrada", "AI session not found").to_string())
}

fn list_sessions_db(db: &Connection, limit: usize) -> Result<Vec<AiSessionRecord>, String> {
    let mut stmt = db
        .prepare(&format!(
            "{SELECT_SESSION} ORDER BY updated_at DESC, created_at DESC LIMIT ?1"
        ))
        .map_err(err)?;
    let rows = stmt
        .query_map([limit as i64], session_from_row)
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn update_session_status_db(
    db: &Connection,
    id: &str,
    status: &str,
    updated_at: i64,
) -> Result<(), String> {
    let id = id.trim();
    if id.is_empty() {
        return Err(ts!("Informe o identificador da sessão", "Enter the session identifier").into());
    }
    let status = validate_session_status(status)?;
    let affected = db
        .execute(
            "UPDATE ai_agent_sessions SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![status, updated_at, id],
        )
        .map_err(err)?;
    if affected == 0 {
        return Err(ts!("Sessão de IA não encontrada", "AI session not found").into());
    }
    Ok(())
}

pub(crate) fn delete_session_db(db: &Connection, id: &str) -> Result<(), String> {
    let id = id.trim();
    if id.is_empty() {
        return Err(ts!("Informe o identificador da sessão", "Enter the session identifier").into());
    }
    db.execute("DELETE FROM ai_session_reviews WHERE session_id = ?1", [id])
        .map_err(err)?;
    db.execute("DELETE FROM ai_session_work WHERE session_id = ?1", [id])
        .map_err(err)?;
    crate::work_talk::forget(db, id)?;
    // Um erro que aponte para um trabalho apagado só deixa de mostrá-lo: não impede apagar.
    let _ = crate::errors::unlink_session(db, id);
    db.execute("DELETE FROM ai_agent_sessions WHERE id = ?1", [id])
        .map(|_| ())
        .map_err(err)
}

fn save_cross_review_db(db: &Connection, item: &WorktreeCrossReview) -> Result<(), String> {
    let data = serde_json::to_string(&item.review).map_err(|e| e.to_string())?;
    db.execute(
        "INSERT OR REPLACE INTO ai_session_reviews (session_id, reviewer_provider, reviewer_model, data, fix_prompt, created_at, code)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            item.session_id,
            item.reviewer_provider,
            item.reviewer_model,
            data,
            item.fix_prompt,
            item.created_at,
            item.code,
        ],
    )
    .map(|_| ())
    .map_err(err)
}

pub(crate) fn get_cross_review_db(db: &Connection, session_id: &str) -> Result<Option<WorktreeCrossReview>, String> {
    let row: Option<(String, String, String, String, i64, String)> = db
        .query_row(
            "SELECT reviewer_provider, reviewer_model, data, fix_prompt, created_at, code FROM ai_session_reviews WHERE session_id = ?1",
            [session_id.trim()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()
        .map_err(err)?;
    Ok(row.and_then(|(reviewer_provider, reviewer_model, data, fix_prompt, created_at, code)| {
        let review: Review = serde_json::from_str(&data).ok()?;
        Some(WorktreeCrossReview {
            session_id: session_id.trim().to_string(),
            reviewer_provider,
            reviewer_model,
            review,
            fix_prompt,
            created_at,
            code,
        })
    }))
}

fn build_cross_review_fix_prompt(review: &Review, session: &AiSessionRecord) -> String {
    let actionable: Vec<&review::Finding> = review
        .findings
        .iter()
        .filter(|f| matches!(f.severity.as_str(), "urgente" | "alto" | "medio"))
        .collect();
    if actionable.is_empty() {
        return String::new();
    }
    let mut out = tr!(
        "Revise e corrija os seguintes pontos apontados no Cross-Review da branch `{}` (base `{}`):\n", "Review and fix the following points raised in the Cross-Review of the branch `{}` (base `{}`):\n",
        session.branch, session.base_branch
    );
    for (idx, f) in actionable.iter().enumerate() {
        let loc = match f.line {
            Some(line) if !f.file.is_empty() => format!("{}:{line}", f.file),
            _ if !f.file.is_empty() => f.file.clone(),
            _ => ts!("geral", "general").into(),
        };
        out.push_str(&tr!(
            "\n{}. [{}] {} ({})\n   Problema: {}", "\n{}. [{}] {} ({})\n   Problem: {}",
            idx + 1,
            review::severity_tag(&f.severity),
            f.title,
            loc,
            f.description
        ));
        if let Some(sug) = f.suggestion.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            out.push_str(&tr!("\n   Sugestão: {sug}", "\n   Suggestion: {sug}"));
        }
        out.push('\n');
    }
    out.push_str(ts!("\nApós corrigir, execute os testes relevantes no worktree para confirmar que tudo passa.", "\nAfter fixing, run the relevant tests in the worktree to confirm everything passes."));
    out
}

pub(crate) fn host_dir_for_runner(runner: &Runner, exec_path: &str) -> String {
    match runner {
        Runner::Native => exec_path.to_string(),
        Runner::Wsl(distro) => format!(r"\\wsl.localhost\{distro}{}", exec_path.replace('/', "\\")),
    }
}

fn worktree_location(runner: &Runner, wt_path: &str) -> Location {
    Location {
        runner: runner.clone(),
        exec_dir: wt_path.to_string(),
        host_dir: host_dir_for_runner(runner, wt_path),
    }
}

pub(crate) fn worktree_exists_on_disk(runner: &Runner, wt_path: &str) -> bool {
    if wt_path.trim().is_empty() {
        return false;
    }
    let host_dir = host_dir_for_runner(runner, wt_path);
    Path::new(&host_dir).is_dir()
}

pub(crate) fn open_worktree_repo(runner: &Runner, wt_path: &str) -> Result<Repo, String> {
    git::locate(&worktree_location(runner, wt_path))
}

/// O trabalho é feito na pasta do próprio projeto, e não numa worktree. Só o endereço decide, comparado
/// depois de resolver atalhos: é isto que impede apagar o projeto.
pub(crate) fn at_home(repo: &Repo, path: &str) -> bool {
    let real = |p: &str| Path::new(&host_dir_for_runner(repo.runner(), p)).canonicalize().ok();
    paths_match(repo.dir(), path) || real(path).is_some_and(|p| real(repo.dir()) == Some(p))
}

/// A pasta existe e está com este trabalho: a do projeto pode estar em outra branch.
pub(crate) fn at_hand(repo: &Repo, s: &AiSessionRecord) -> bool {
    worktree_exists_on_disk(repo.runner(), &s.worktree_path) && (!at_home(repo, &s.worktree_path) || repo.head().is_ok_and(|h| h.branch == s.branch))
}

pub(crate) fn working() -> String {
    ts!("A IA está trabalhando aqui agora. Espere ou cancele a resposta.", "The AI is working here right now. Wait or cancel the answer.").into()
}

/// O ralph ou a IA da conversa estão trabalhando nesta pasta: mexer agora se misturaria com o que fazem.
pub(crate) fn idle(a: &App, s: &AiSessionRecord) -> Result<(), String> {
    if a.work_talks.active(&s.id) {
        return Err(working());
    }
    if a.repo(s.project_id).is_ok_and(|r| at_home(&r, &s.worktree_path)) {
        if a.harness_runs.busy(s.project_id) {
            return Err(crate::harness::running());
        }
        work_start::no_talk(a, s.project_id, &s.id)?;
    }
    Ok(())
}

pub(crate) fn resolve_session_worktree(a: &App, id: &str) -> Result<(AiSessionRecord, Location), String> {
    let session = {
        let db = a.db.lock().unwrap();
        get_session(&db, id)?
    };
    if session.worktree_path.trim().is_empty() {
        return Err(ts!("Esta sessão não possui um worktree configurado", "This session has no worktree configured").into());
    }
    let repo = a.repo(session.project_id)?;
    if !worktree_exists_on_disk(repo.runner(), &session.worktree_path) {
        return Err(ts!("O worktree desta sessão não existe mais no disco", "This session's worktree no longer exists on disk").into());
    }
    if !at_hand(&repo, &session) {
        return Err(tr!("Este trabalho está na branch `{}`, e a pasta do projeto está em outra. Troque de branch na aba Git.", "This work is on branch `{}`, and the project folder is on another one. Switch branches in the Git tab.", session.branch));
    }
    let location = worktree_location(repo.runner(), &session.worktree_path);
    Ok((session, location))
}

pub(crate) fn validate_pr_request(
    title: &str,
    branch: &str,
    base_branch: &str,
) -> Result<(String, String, String), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err(ts!("Informe o título do Pull Request.", "Enter the Pull Request title.").into());
    }
    let branch = validate_branch_name(branch, "Branch")?;
    let base_branch = validate_branch_name(base_branch, ts!("Branch base", "Base branch"))?;
    if branch == base_branch {
        return Err(ts!("A branch da sessão precisa ser diferente da branch base para abrir o PR.", "The session branch must be different from the base branch to open the PR.").into());
    }
    Ok((title.to_string(), branch, base_branch))
}

fn ensure_worktree_parent(runner: &Runner, wt_path: &str) {
    let Some((parent, _, _)) = split_parent_and_name(wt_path) else {
        return;
    };
    match runner {
        Runner::Native => {
            let _ = std::fs::create_dir_all(&parent);
        }
        Runner::Wsl(_) => {
            let _ = runner.run(None, "mkdir", &["-p", &parent]);
        }
    }
}

pub(crate) fn paths_match(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.trim().trim_end_matches(['/', '\\']).replace('\\', "/");
    if cfg!(windows) {
        norm(a).eq_ignore_ascii_case(&norm(b))
    } else {
        norm(a) == norm(b)
    }
}

fn truncate_utf8(mut text: String, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text.push_str(ts!("\n\n... (diff truncado em 200 KB)\n", "\n\n... (diff truncated at 200 KB)\n"));
    text
}

/// Muda o estado sem desfazer um merge: o terminal fecha depois dele e avisaria "terminou".
pub(crate) fn set_status(db: &Connection, id: &str, status: &str) -> Result<(), String> {
    if status == "done" && get_session(db, id)?.status == "merged" {
        return Ok(());
    }
    update_session_status_db(db, id, status, now_unix())
}

/// Verifica as CLIs de agentes de IA instaladas (Claude, Codex, Cursor, Gemini).
#[tauri::command]
pub async fn ai_cli_tools(app: State<'_, App>) -> Result<Vec<AiCliInfo>, String> {
    blocking(app, move |_| {
        let tools = CLI_DEFS
            .iter()
            .map(|(id, name, cmd)| match ai::find_tool(cmd) {
                Some(tool) => AiCliInfo {
                    id: (*id).into(),
                    name: (*name).into(),
                    command: (*cmd).into(),
                    available: true,
                    version: probe_cli_version(&tool),
                },
                None => AiCliInfo {
                    id: (*id).into(),
                    name: (*name).into(),
                    command: (*cmd).into(),
                    available: false,
                    version: String::new(),
                },
            })
            .collect();
        Ok(tools)
    })
    .await
}

/// A pasta à parte da branch. Se já existe, é usada como está.
fn add_worktree(repo: &Repo, branch: &str, base_branch: &str) -> Result<String, String> {
    let wt_path = safe_worktree_path(repo.dir(), branch)?;
    let existing_worktrees = repo.worktree_list().unwrap_or_default();
    let already_exists = existing_worktrees
        .iter()
        .any(|wt| paths_match(&wt.path, &wt_path))
        || worktree_exists_on_disk(repo.runner(), &wt_path);

    if !already_exists {
        ensure_worktree_parent(repo.runner(), &wt_path);
        let branch_exists = repo.rev(branch).is_ok();
        if branch_exists {
            repo.worktree_add(&wt_path, branch, false, None)?;
        } else if let Err(first_err) =
            repo.worktree_add(&wt_path, branch, true, Some(base_branch))
        {
            if first_err.contains("already exists") {
                repo.worktree_add(&wt_path, branch, false, None)?;
            } else {
                return Err(first_err);
            }
        }
    }
    Ok(wt_path)
}

/// O nome já tem branch ou pasta. Quem não tem a pessoa olhando não pode aproveitar o que sobrou ali.
pub(crate) fn name_in_use(repo: &Repo, branch: &str) -> Result<bool, String> {
    let branch = validate_branch_name(branch, "Branch")?;
    let path = safe_worktree_path(repo.dir(), &branch)?;
    Ok(repo.branch_sha(&branch)?.is_some() || repo.worktree_list()?.iter().any(|w| paths_match(&w.path, &path)) || Path::new(&host_dir_for_runner(repo.runner(), &path)).exists())
}

/// O trabalho de uma tarefa da fila: sempre com o Claude, com proteção e em pasta nova. Quem chama registra.
pub(crate) fn queued(repo: &Repo, project_id: i64, task: i64, model: &str, branch: &str, base: &str, prompt: &str) -> Result<AiSessionRecord, String> {
    let model = validate_model(model)?;
    let branch = validate_branch_name(branch, "Branch")?;
    let base_branch = validate_branch_name(base, ts!("Branch base", "Base branch"))?;
    repo.rev(&base_branch)?;
    let worktree_path = add_worktree(repo, &branch, &base_branch)?;
    let now = now_unix();
    Ok(AiSessionRecord {
        id: next_session_id(),
        project_id,
        agent: "claude".into(),
        model,
        branch,
        base_branch,
        worktree_path,
        prompt: sanitize_prompt(prompt),
        permission_mode: "default".into(),
        task_id: Some(task),
        status: "running".into(),
        created_at: now,
        updated_at: now,
        arena_id: None,
    })
}

#[allow(clippy::too_many_arguments)]
fn create_session_sync(
    a: &App,
    project_id: i64,
    agent: &str,
    model: &str,
    branch: &str,
    base_branch: &str,
    prompt: &str,
    permission_mode: &str,
    task_id: Option<i64>,
    arena_id: Option<String>,
    flow: &Flow,
) -> Result<LaunchSessionResult, String> {
    let agent = agent.trim().to_string();
    let permission_mode = permission_mode.trim().to_string();
    let model = validate_model(model)?;
    let branch = validate_branch_name(branch, "Branch")?;
    let base_branch = validate_branch_name(base_branch, ts!("Branch base", "Base branch"))?;
    let prompt_clean = sanitize_prompt(prompt);
    let launch_command = build_launch_command(&agent, &model, &permission_mode, &prompt_clean)?;

    let repo = a.repo(project_id)?;
    let (branch, base_branch, wt_path, start) = if flow.place == Place::Worktree {
        let path = add_worktree(&repo, &branch, &base_branch)?;
        (branch, base_branch, path, String::new())
    } else {
        work_start::free(a, project_id, "")?;
        let locked = crate::db::locked_branches(&a.db.lock().unwrap(), project_id)?;
        let ready = work_start::prepare(&repo, &locked, flow.place, &branch, &base_branch, flow.accept_main)?;
        (ready.branch, ready.base, repo.dir().to_string(), ready.start)
    };

    let now = now_unix();
    let session = AiSessionRecord {
        id: next_session_id(),
        project_id,
        agent,
        model,
        branch,
        base_branch,
        worktree_path: wt_path,
        prompt: prompt_clean,
        permission_mode,
        task_id,
        status: "running".into(),
        created_at: now,
        updated_at: now,
        arena_id,
    };

    {
        let db = a.db.lock().unwrap();
        insert_session(&db, &session)?;
        if !start.is_empty() {
            work::change(&db, &session.id, |w| w.start = start)?;
        }
    }

    Ok(LaunchSessionResult {
        session,
        launch_command,
    })
}

/// Cria um worktree isolado para a tarefa/branch e registra a sessão de IA no SQLite.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ai_worktree_create_session(
    app: State<'_, App>,
    project_id: i64,
    agent: String,
    model: String,
    branch: String,
    base_branch: String,
    prompt: String,
    permission_mode: String,
    task_id: Option<i64>,
    issue: Option<IssueRef>,
    error_id: Option<i64>,
    flow: Flow,
) -> Result<LaunchSessionResult, String> {
    blocking(app, move |a| {
        let from_issue = issue.is_some() || task_id.is_some_and(|t| crate::tasks::from_issue(&a.db.lock().unwrap(), t));
        work_start::full_access(&permission_mode, from_issue, flow.accept_full)?;
        if flow.talk {
            work_start::can_talk(&agent, &permission_mode, &flow)?;
        }
        let made = create_session_sync(
            &a,
            project_id,
            &agent,
            &model,
            &branch,
            &base_branch,
            &prompt,
            &permission_mode,
            task_id,
            None,
            &flow,
        )?;
        if let Some(task) = task_id {
            let db = a.db.lock().unwrap();
            // O trabalho já existe: o cartão parado não é motivo para dizer que ele falhou.
            let _ = crate::tasks::begin(&db, task, flow.timer, flow.advance, now_unix());
            if flow.advance {
                let _ = work::change(&db, &made.session.id, |w| w.advance = true).and_then(|_| crate::work_talk::card_starts(&db, &made.session.id, now_unix()));
            }
        }
        if issue.is_some() {
            work::change(&a.db.lock().unwrap(), &made.session.id, |w| w.issue = issue)?;
        }
        if let Some(id) = error_id {
            crate::errors::link_session(&a.db.lock().unwrap(), id, &made.session.id)?;
        }
        if flow.talk {
            work_start::talk(&a, &made.session, &flow)?;
        }
        Ok(made)
    })
    .await
}

/// Lança dois agentes em worktrees isolados paralelos (Modo Arena) com o mesmo prompt.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ai_arena_launch(
    app: State<'_, App>,
    project_id: i64,
    base_branch: String,
    prompt: String,
    permission_mode: String,
    agent_a: String,
    model_a: String,
    agent_b: String,
    model_b: String,
) -> Result<ArenaLaunchResult, String> {
    blocking(app, move |a| {
        if prompt.trim().is_empty() {
            return Err(ts!("Informe a tarefa/prompt para os dois agentes da Arena.", "Enter the task/prompt for the two Arena agents.").into());
        }
        let tag = now_unix() % 100_000;
        let arena_id = format!("arena-{}-{}", now_unix(), ID_SEQ.fetch_add(1, Ordering::Relaxed));
        let branch_a = format!("arena/{tag}-a-{}", agent_a.trim().to_ascii_lowercase());
        let branch_b = format!("arena/{tag}-b-{}", agent_b.trim().to_ascii_lowercase());

        let session_a = create_session_sync(
            &a,
            project_id,
            &agent_a,
            &model_a,
            &branch_a,
            &base_branch,
            &prompt,
            &permission_mode,
            None,
            Some(arena_id.clone()),
            &Flow::default(),
        )?;
        let session_b = match create_session_sync(
            &a,
            project_id,
            &agent_b,
            &model_b,
            &branch_b,
            &base_branch,
            &prompt,
            &permission_mode,
            None,
            Some(arena_id.clone()),
            &Flow::default(),
        ) {
            Ok(res) => res,
            Err(e) => {
                // Acabou de nascer: não há o que perder, e se houver a limpeza recusa e conta.
                return Err(match clean_session(&a, &session_a.session.id, true, true, None) {
                    Ok(()) => e,
                    Err(left) => format!("{e}\n{left}"),
                });
            }
        };

        Ok(ArenaLaunchResult {
            arena_id,
            session_a,
            session_b,
        })
    })
    .await
}

/// As sessões que `want` escolhe, as mexidas por último primeiro, com a etapa de cada trabalho.
pub(crate) fn views(a: &App, want: impl Fn(&AiSessionRecord, &Work) -> bool) -> Result<Vec<AiSessionView>, String> {
    let (rows, names) = {
        let db = a.db.lock().unwrap();
        let mut rows = Vec::new();
        for s in list_sessions_db(&db, MAX_SESSIONS_READ)? {
            let inputs = work::inputs(&db, &s)?;
            if want(&s, &inputs.work) {
                rows.push((s, inputs));
            }
        }
        rows.truncate(MAX_SESSIONS_LIST);
        (rows, db::list(&db)?.into_iter().map(|p| (p.id, p.name)).collect::<HashMap<i64, String>>())
    };
    let mut repos: HashMap<i64, Option<Repo>> = HashMap::new();
    for (s, _) in &rows {
        repos.entry(s.project_id).or_insert_with(|| a.repo(s.project_id).ok());
    }
    let mut out = Vec::with_capacity(rows.len());
    let mut rows = rows.into_iter().peekable();
    while rows.peek().is_some() {
        // Poucas por vez: cada uma são alguns comandos do git.
        let group: Vec<_> = rows.by_ref().take(6).collect();
        let done = std::thread::scope(|scope| {
            let jobs: Vec<_> = group.into_iter().map(|(s, i)| {
                let (repo, names) = (repos[&s.project_id].as_ref(), &names);
                scope.spawn(move || view_of(a, repo, names, s, i))
            }).collect();
            jobs.into_iter().filter_map(|j| j.join().ok()).collect::<Vec<_>>()
        });
        out.extend(done);
    }
    Ok(out)
}

fn view_of(a: &App, repo: Option<&Repo>, names: &HashMap<i64, String>, s: AiSessionRecord, inputs: work::Inputs) -> AiSessionView {
    let runner = repo.map_or(Runner::Native, |r| r.runner().clone());
    let in_project = repo.is_some_and(|r| at_home(r, &s.worktree_path));
    let worktree_exists = repo.map_or_else(|| worktree_exists_on_disk(&runner, &s.worktree_path), |r| at_hand(r, &s));
    let running = (in_project && worktree_exists && a.harness_runs.busy(s.project_id)) || a.work_talks.active(&s.id);
    let inputs = work::Inputs { talk: inputs.talk.map(|t| crate::work_talk::settled(a, t)), ..inputs };
    let host = host_dir_for_runner(&runner, &s.worktree_path);
    let wt = worktree_exists.then(|| open_worktree_repo(&runner, &s.worktree_path).ok()).flatten();
    let compare = inputs.work.tests.is_some() || inputs.review.is_some() || inputs.work.trial.is_some();
    let seen = work::Seen { home: in_project, ..work::see(repo, wt.as_ref().map(|r| (r, host.as_str())), &s, &inputs.work, compare) };
    let has_tests = inputs.playbook || !crate::tests_runner::detect_frameworks(Path::new(&host), None).is_empty();
    let team = || a.pre_review_word(s.project_id, &repo?.branch_sha(&s.branch).ok()??, &s.branch);
    let work = work::view(&s, inputs, &seen, has_tests, team);
    AiSessionView {
        project_name: names.get(&s.project_id).cloned().unwrap_or_else(|| ts!("Projeto removido", "Project removed").into()),
        id: s.id,
        project_id: s.project_id,
        agent: s.agent,
        model: s.model,
        branch: s.branch,
        base_branch: s.base_branch,
        worktree_path: s.worktree_path,
        prompt: s.prompt,
        permission_mode: s.permission_mode,
        task_id: s.task_id,
        status: s.status,
        created_at: s.created_at,
        updated_at: s.updated_at,
        changed_files: seen.files,
        insertions: seen.insertions,
        deletions: seen.deletions,
        worktree_exists,
        in_project,
        running,
        ahead_commits: seen.ahead,
        arena_id: s.arena_id,
        work,
    }
}

/// Lista as últimas sessões de IA, cada uma com a etapa do trabalho.
#[tauri::command]
pub async fn ai_sessions_list(app: State<'_, App>) -> Result<Vec<AiSessionView>, String> {
    blocking(app, |a| views(&a, |_, _| true)).await
}

/// Atualiza o status de uma sessão (`running`, `waiting`, `done`, `merged`, `archived`).
#[tauri::command]
pub async fn ai_session_update_status(
    app: State<'_, App>,
    id: String,
    status: String,
) -> Result<(), String> {
    let status = validate_session_status(status.trim())?.to_string();
    blocking(app, move |a| {
        set_status(&a.db.lock().unwrap(), &id, &status)
    })
    .await
}

pub(crate) fn collect_worktree_diff(
    wt_repo: &Repo,
    session: &AiSessionRecord,
    start: &str,
) -> Result<(Vec<FileChange>, String, Vec<Commit>), String> {
    let base = work::since(session, start);
    let files = wt_repo.status()?.head.files;
    let commits = wt_repo
        .between(base, &session.branch)
        .unwrap_or_default();

    let mut chunks: Vec<String> = Vec::new();
    let mut total_bytes = 0usize;

    let branch_diff = wt_repo.diff_range(base).unwrap_or_default();
    if !branch_diff.trim().is_empty() {
        total_bytes += branch_diff.len();
        chunks.push(branch_diff);
    }

    if total_bytes < MAX_DIFF_BYTES {
        let working_diff = wt_repo
            .runner()
            .run(
                Some(wt_repo.dir()),
                "git",
                &["diff", "--no-color", "--no-ext-diff", "-M", "HEAD", "--"],
            )
            .unwrap_or_default();
        if !working_diff.trim().is_empty() {
            total_bytes += working_diff.len();
            chunks.push(working_diff);
        }
    }

    if total_bytes < MAX_DIFF_BYTES {
        for file in files.iter().filter(|f| f.untracked) {
            if total_bytes >= MAX_DIFF_BYTES {
                break;
            }
            if let Ok(untracked_diff) = wt_repo.diff(&file.path, None, false, true, false) {
                if !untracked_diff.trim().is_empty() {
                    total_bytes += untracked_diff.len();
                    chunks.push(untracked_diff);
                }
            }
        }
    }

    let diff = truncate_utf8(chunks.join("\n"), MAX_DIFF_BYTES);
    Ok((files, diff, commits))
}

/// Coleta arquivos alterados, diff unificado (até 200 KB) e commits do worktree da sessão.
#[tauri::command]
pub async fn ai_session_diff(app: State<'_, App>, id: String) -> Result<WorktreeReview, String> {
    blocking(app, move |a| {
        let (session, location) = resolve_session_worktree(&a, &id)?;
        let wt_repo = git::locate(&location)?;
        let start = work::load(&a.db.lock().unwrap(), &session.id)?.start;
        let (files, diff, commits) = collect_worktree_diff(&wt_repo, &session, &start)?;

        Ok(WorktreeReview {
            session_id: session.id,
            branch: session.branch,
            base_branch: session.base_branch,
            files,
            diff,
            commits,
        })
    })
    .await
}

fn merge_session_sync(a: &App, id: &str, remove_worktree: bool) -> Result<String, String> {
    let session = {
        let db = a.db.lock().unwrap();
        get_session(&db, id)?
    };
    let branch = validate_branch_name(&session.branch, "Branch")?;
    let base_branch = validate_branch_name(&session.base_branch, ts!("Branch base", "Base branch"))?;

    let repo = a.repo(session.project_id)?;
    if work::in_place(&session) {
        return Err(tr!("Este trabalho foi feito direto em `{branch}`: não há o que mesclar.", "This work was done directly on `{branch}`: there is nothing to merge."));
    }
    // O merge troca a branch da pasta do projeto, seja de quem for o trabalho.
    if a.harness_runs.busy(session.project_id) {
        return Err(crate::harness::running());
    }
    work_start::no_talk(a, session.project_id, "")?;
    idle(a, &session)?;
    let home = at_home(&repo, &session.worktree_path);
    if at_hand(&repo, &session) {
        let wt_repo = open_worktree_repo(repo.runner(), &session.worktree_path)?;
        let dirty = wt_repo.status()?.head.files;
        if !dirty.is_empty() {
            return Err(
                ts!("O worktree tem alterações não commitadas. Faça commit ou descarte antes de fazer o merge.", "The worktree has uncommitted changes. Commit or discard them before merging.")
                    .into(),
            );
        }
    }

    repo.switch(&base_branch, false)?;
    let out = repo
        .runner()
        .run(Some(repo.dir()), "git", &["merge", "--no-edit", &branch])?;

    {
        let db = a.db.lock().unwrap();
        update_session_status_db(&db, &session.id, "merged", now_unix())?;
    }
    a.card_goes(&session.id, crate::tasks::DONE);

    if remove_worktree && !home {
        // O merge já entrou: a falha ao remover é contada, sem fingir que o merge falhou.
        let target = Target { path: &session.worktree_path, branch: &branch, base: &base_branch, merged: None };
        if let Err(e) = clean(&repo, &target, true, false, None) {
            return Ok(format!("{}\n{e}", out.trim()));
        }
    }

    Ok(out)
}

/// Faz merge da branch do worktree na branch base no repositório principal e atualiza o status.
#[tauri::command]
pub async fn ai_session_merge(
    app: State<'_, App>,
    id: String,
    remove_worktree: bool,
) -> Result<String, String> {
    blocking(app, move |a| merge_session_sync(&a, &id, remove_worktree)).await
}

/// Declara uma sessão vencedora da Arena (merge + remoção do worktree) e descarta a perdedora.
#[tauri::command]
pub async fn ai_arena_pick_winner(
    app: State<'_, App>,
    winner_id: String,
    loser_id: String,
    delete_loser_branch: bool,
    accept: Option<String>,
) -> Result<String, String> {
    blocking(app, move |a| {
        // Antes do merge: sem o aceite do que se descarta, nada acontece.
        let lost = session_loss(&a, &loser_id, true, delete_loser_branch)?;
        if !lost.token.is_empty() && accept.as_deref() != Some(lost.token.as_str()) {
            return Err(ts!("O que seria descartado mudou ou não foi confirmado. Nada foi feito. Confira de novo.", "What would be discarded changed or was not confirmed. Nothing was done. Check again.").into());
        }
        let out = merge_session_sync(&a, &winner_id, true)?;
        // Os commits da vencedora entraram na base: os que as duas tinham deixam de contar como perda.
        // Se ela mudou durante o merge, o aceite não vale mais e a limpeza recusa.
        let cleaned = session_loss(&a, &loser_id, true, delete_loser_branch).and_then(|now| {
            let accept = (now.state == lost.state).then_some(now.token.as_str());
            clean_session(&a, &loser_id, true, delete_loser_branch, accept)
        });
        if let Err(e) = cleaned {
            return Ok(format!("{}\n{e}", out.trim()));
        }
        Ok(out)
    })
    .await
}

pub(crate) fn get_playbook_db(db: &Connection, project_id: i64) -> Result<ProjectPlaybook, String> {
    db.query_row(
        "SELECT project_id, enabled, run_tests, custom_command, updated_at FROM ai_playbooks WHERE project_id = ?1",
        [project_id],
        |r| {
            Ok(ProjectPlaybook {
                project_id: r.get(0)?,
                enabled: r.get::<_, i64>(1)? != 0,
                run_tests: r.get::<_, i64>(2)? != 0,
                custom_command: r.get(3)?,
                updated_at: r.get(4)?,
            })
        },
    )
    .optional()
    .map_err(err)?
    .map_or_else(
        || {
            Ok(ProjectPlaybook {
                project_id,
                enabled: false,
                run_tests: true,
                custom_command: String::new(),
                updated_at: 0,
            })
        },
        Ok,
    )
}

pub(crate) fn save_playbook_db(
    db: &Connection,
    project_id: i64,
    enabled: bool,
    run_tests: bool,
    custom_command: &str,
    ts: i64,
) -> Result<ProjectPlaybook, String> {
    let clean_cmd = custom_command.trim().to_string();
    db.execute(
        "INSERT OR REPLACE INTO ai_playbooks (project_id, enabled, run_tests, custom_command, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![project_id, i64::from(enabled), i64::from(run_tests), clean_cmd, ts],
    )
    .map_err(err)?;
    Ok(ProjectPlaybook {
        project_id,
        enabled,
        run_tests,
        custom_command: clean_cmd,
        updated_at: ts,
    })
}

#[tauri::command]
pub async fn ai_playbook_get(app: State<'_, App>, project_id: i64) -> Result<ProjectPlaybook, String> {
    blocking(app, move |a| get_playbook_db(&a.db.lock().unwrap(), project_id)).await
}

#[tauri::command]
pub async fn ai_playbook_save(
    app: State<'_, App>,
    project_id: i64,
    enabled: bool,
    run_tests: bool,
    custom_command: String,
) -> Result<ProjectPlaybook, String> {
    blocking(app, move |a| {
        save_playbook_db(&a.db.lock().unwrap(), project_id, enabled, run_tests, &custom_command, now_unix())
    })
    .await
}

fn run_playbook(location: &Location, playbook: &ProjectPlaybook, started: Instant) -> Result<PlaybookRunResult, String> {
    let mut logs = Vec::new();
    let mut tests_ok = None;
    let mut command_ok = None;
    let mut all_ok = true;

    if playbook.run_tests {
        let fws = crate::tests_runner::detect_frameworks_in_location(location);
        if let Some(fw) = fws.first() {
            match crate::tests_runner::run_tests_in_location(location, &fw.id, false, &[], None) {
                Ok(res) => {
                    tests_ok = Some(res.ok);
                    if !res.ok {
                        all_ok = false;
                    }
                    logs.push(tr!(
                        "## Testes ({}) -> {} ({} passou, {} falhou)\n{}", "## Tests ({}) -> {} ({} passed, {} failed)\n{}",
                        fw.label,
                        if res.ok { "OK" } else { ts!("FALHOU", "FAILED") },
                        res.passed,
                        res.failed,
                        res.output
                    ));
                }
                Err(e) => {
                    tests_ok = Some(false);
                    all_ok = false;
                    logs.push(tr!("## Testes ({}) -> ERRO\n{e}", "## Tests ({}) -> ERROR\n{e}", fw.label));
                }
            }
        } else {
            logs.push(ts!("## Testes -> Nenhum framework detectado no worktree", "## Tests -> No framework detected in the worktree").into());
        }
    }

    let cmd = playbook.custom_command.trim();
    if !cmd.is_empty() {
        let (program, flag) = match location.runner {
            Runner::Native if cfg!(windows) => ("cmd", "/C"),
            _ => ("sh", "-lc"),
        };
        match location.runner.run_combined(Some(&location.exec_dir), program, &[flag, cmd]) {
            Ok(out) => {
                command_ok = Some(true);
                logs.push(tr!("## Comando (`{cmd}`) -> OK\n{out}", "## Command (`{cmd}`) -> OK\n{out}"));
            }
            Err(e) => {
                command_ok = Some(false);
                all_ok = false;
                logs.push(tr!("## Comando (`{cmd}`) -> FALHOU\n{e}", "## Command (`{cmd}`) -> FAILED\n{e}"));
            }
        }
    }

    let summary = if all_ok {
        ts!("Playbook concluído sem falhas.", "Playbook finished with no failures.")
    } else {
        ts!("Playbook encontrou falhas nas verificações.", "The playbook found failures in the checks.")
    }
    .to_string();

    Ok(PlaybookRunResult {
        ok: all_ok,
        summary,
        tests_ok,
        command_ok,
        output: logs.join("\n\n"),
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

/// Executa as verificações do Playbook pós-sessão dentro do worktree da sessão.
#[tauri::command]
pub async fn ai_session_run_playbook(
    app: State<'_, App>,
    id: String,
) -> Result<PlaybookRunResult, String> {
    blocking(app, move |a| {
        let started = Instant::now();
        let (session, location) = resolve_session_worktree(&a, &id)?;
        idle(&a, &session)?;
        let playbook = get_playbook_db(&a.db.lock().unwrap(), session.project_id)?;

        let repo = git::locate(&location)?;
        let run = || run_playbook(&location, &playbook, started);
        work::checked(&a, &id, &repo, &location.host_dir, run, |r| {
            (r.tests_ok.is_some() || r.command_ok.is_some()).then(|| work::Check { label: "Playbook".into(), ok: r.ok, output: r.output.clone(), ..Default::default() })
        })
    })
    .await
}

/// Detecta frameworks de teste disponíveis no worktree da sessão de IA.
#[tauri::command]
pub async fn ai_session_test_frameworks(
    app: State<'_, App>,
    id: String,
) -> Result<Vec<crate::tests_runner::TestFramework>, String> {
    blocking(app, move |a| {
        let (_, location) = resolve_session_worktree(&a, &id)?;
        Ok(crate::tests_runner::detect_frameworks_in_location(&location))
    })
    .await
}

/// Executa uma suíte de testes dentro do worktree da sessão de IA.
#[tauri::command]
pub async fn ai_session_run_tests(
    app: State<'_, App>,
    id: String,
    framework: String,
    changed_only: bool,
    filter: Option<String>,
) -> Result<crate::tests_runner::TestRunOutput, String> {
    blocking(app, move |a| {
        if let Some(f) = filter.as_deref() {
            crate::tests_runner::validate_filter(f)?;
        }
        let (session, location) = resolve_session_worktree(&a, &id)?;
        idle(&a, &session)?;
        let wt_repo = git::locate(&location)?;
        let changed_paths: Vec<String> = if changed_only {
            let status = wt_repo.status()?;
            status
                .head
                .files
                .into_iter()
                .filter(|f| f.code != 'D')
                .map(|f| f.path)
                .collect()
        } else {
            Vec::new()
        };

        let part = changed_only || filter.as_deref().is_some_and(|f| !f.trim().is_empty());
        work::checked(
            &a,
            &id,
            &wt_repo,
            &location.host_dir,
            || crate::tests_runner::run_tests_in_location(&location, &framework, changed_only, &changed_paths, filter.as_deref()),
            // Uma parte que passa não diz nada do resto; uma que falha, sim.
            |r| (!part || !r.ok).then(|| work::Check { label: r.framework.clone(), ok: r.ok, passed: r.passed, failed: r.failed, output: r.output.clone(), ..Default::default() }),
        )
    })
    .await
}

/// Retorna a última revisão cruzada (Cross-AI Review) salva para a sessão, se houver.
#[tauri::command]
pub async fn ai_session_cross_review_get(
    app: State<'_, App>,
    id: String,
) -> Result<Option<WorktreeCrossReview>, String> {
    blocking(app, move |a| get_cross_review_db(&a.db.lock().unwrap(), &id)).await
}

/// Executa revisão técnica das alterações do worktree usando outro provedor de IA (Cross-AI Review).
#[tauri::command]
pub async fn ai_session_cross_review(
    app: State<'_, App>,
    id: String,
    reviewer_provider: String,
    reviewer_model: String,
    reviewer_effort: Option<String>,
    skill_id: Option<String>,
) -> Result<WorktreeCrossReview, String> {
    blocking(app, move |a| cross_review(&a, &id, &reviewer_provider, &reviewer_model, &reviewer_effort.unwrap_or_default(), skill_id.as_deref(), &AtomicBool::new(false))).await
}

pub(crate) fn cross_review(a: &App, id: &str, provider: &str, model: &str, effort: &str, skill_id: Option<&str>, cancel: &AtomicBool) -> Result<WorktreeCrossReview, String> {
    let clean_provider = provider.trim().to_string();
    let _ = ai::provider(&clean_provider)?;
    let clean_model = validate_model(model)?;
    let clean_effort = effort.trim().to_string();

    let (session, location) = resolve_session_worktree(a, id)?;
    let project = a.project(session.project_id)?;
    let wt_repo = git::locate(&location)?;
    let code = work::code_of(&wt_repo, &location.host_dir)?;
    let start = work::load(&a.db.lock().unwrap(), &session.id)?.start;
    let (files, diff, commits) = collect_worktree_diff(&wt_repo, &session, &start)?;

    if diff.trim().is_empty() && files.is_empty() {
        return Err(ts!("Este worktree não possui alterações em relação à branch base para revisar.", "This worktree has no changes to review against the base branch.").into());
    }

    let settings = a.settings()?;
    let skill_text = {
        let db = a.db.lock().unwrap();
        crate::skills::resolve_by_id_or_kind(
            &db,
            &settings,
            Some(session.project_id),
            skill_id,
            "worktree_review",
        )?
    };

    let files_summary: String = files
        .iter()
        .map(|f| format!("- {} ({})", f.path, f.code))
        .collect::<Vec<_>>()
        .join("\n");
    let commits_summary: String = commits
        .iter()
        .take(20)
        .map(|c| format!("- {} {}", &c.hash[..c.hash.len().min(8)], c.subject))
        .collect::<Vec<_>>()
        .join("\n");
    let diff_slice: String = diff.chars().take(review::BATCH).collect();

    let rendered_skill = crate::skills::render_template(
        &skill_text,
        &[
            ("project", &project.name),
            ("branch", &session.branch),
            ("base_branch", &session.base_branch),
            ("agent", &session.agent),
            ("files", if files_summary.is_empty() { ts!("(nenhum)", "(none)") } else { &files_summary }),
            ("diff", if diff_slice.is_empty() { ts!("(vazio)", "(empty)") } else { &diff_slice }),
        ],
    );

    let system = format!("{rendered_skill}\n\n{}\n\n{}", review::REVIEW_FORMAT, review::GUARD);
    let user_prompt = tr!(
        "Projeto: {}\nAgente autor no worktree: {}\nBranch: {} -> {}\nTarefa inicial: {}\n\n## Commits no worktree\n{}\n\n## Arquivos alterados\n{}\n\n## Diff completo\n{}", "Project: {}\nAuthor agent in the worktree: {}\nBranch: {} -> {}\nInitial task: {}\n\n## Commits in the worktree\n{}\n\n## Changed files\n{}\n\n## Full diff\n{}",
        project.name,
        session.agent,
        session.base_branch,
        session.branch,
        if session.prompt.trim().is_empty() { ts!("(não informada)", "(not provided)") } else { session.prompt.trim() },
        if commits_summary.is_empty() { ts!("(ainda sem commits — mudanças locais)", "(no commits yet — local changes)") } else { &commits_summary },
        if files_summary.is_empty() { ts!("(nenhum)", "(none)") } else { &files_summary },
        diff_slice
    );

    let context = a.ai_context(&settings);
    let fb = settings
        .fallback_enabled
        .then_some((settings.fallback.provider.as_str(), settings.fallback.model.as_str()));
    let answer = crate::ai_usage::ask_tracked(
        &a.db,
        Some(session.project_id),
        &clean_provider,
        &clean_model,
        &clean_effort,
        "worktree_review",
        &system,
        &user_prompt,
        &context,
        cancel,
        &mut |_| {},
        fb,
    )?;

    let review = review::combine(&[answer]);
    let fix_prompt = build_cross_review_fix_prompt(&review, &session);
    let result = WorktreeCrossReview {
        session_id: session.id,
        reviewer_provider: clean_provider,
        reviewer_model: clean_model,
        review,
        fix_prompt,
        created_at: now_unix(),
        code,
    };
    save_cross_review_db(&a.db.lock().unwrap(), &result)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        prepare(&db).unwrap();
        prepare(&db).unwrap();
        db
    }

    fn sample_session(id: &str, project_id: i64, updated_at: i64) -> AiSessionRecord {
        AiSessionRecord {
            id: id.into(),
            project_id,
            agent: "claude".into(),
            model: "claude-sonnet-4-5".into(),
            branch: "feat/mission-control".into(),
            base_branch: "main".into(),
            worktree_path: "/repos/.sheepdesk-worktrees/app/feat-mission-control".into(),
            prompt: "Implementar painel".into(),
            permission_mode: "default".into(),
            task_id: Some(7),
            status: "running".into(),
            created_at: 1000,
            updated_at,
            arena_id: None,
        }
    }

    #[test]
    fn persiste_playbooks_e_arena_id() {
        let db = test_db();
        let default_pb = get_playbook_db(&db, 5).unwrap();
        assert!(!default_pb.enabled);
        assert!(default_pb.run_tests);

        save_playbook_db(&db, 5, true, true, "npm run lint", 500).unwrap();
        let saved_pb = get_playbook_db(&db, 5).unwrap();
        assert!(saved_pb.enabled);
        assert_eq!(saved_pb.custom_command, "npm run lint");

        let mut s = sample_session("arena-1", 5, 600);
        s.arena_id = Some("arena-xyz".into());
        insert_session(&db, &s).unwrap();
        assert_eq!(get_session(&db, "arena-1").unwrap().arena_id.as_deref(), Some("arena-xyz"));

        forget_project(&db, 5).unwrap();
        assert!(!get_playbook_db(&db, 5).unwrap().enabled);
    }

    #[test]
    fn valida_e_constroi_caminho_seguro_de_worktree() {
        assert_eq!(
            safe_worktree_path("/home/gustavo/work/sheepdesk", "feat/mission-control").unwrap(),
            "/home/gustavo/work/.sheepdesk-worktrees/sheepdesk/feat-mission-control"
        );
        assert_eq!(
            safe_worktree_path("/home/gustavo/work/sheepdesk/", "fix_v1.2/auth").unwrap(),
            "/home/gustavo/work/.sheepdesk-worktrees/sheepdesk/fix_v1-2-auth"
        );
        assert_eq!(
            safe_worktree_path(r"C:\work\sheepdesk", "feat/win").unwrap(),
            r"C:\work\.sheepdesk-worktrees\sheepdesk\feat-win"
        );

        assert!(safe_worktree_path("/home/gustavo/work/sheepdesk", "../../etc/passwd").is_err());
        assert!(safe_worktree_path("/home/gustavo/work/sheepdesk", "..").is_err());
        assert!(safe_worktree_path("/home/gustavo/work/sheepdesk", "-rf").is_err());
        assert!(safe_worktree_path("/home/gustavo/work/sheepdesk", "///").is_err());
        assert!(safe_worktree_path("/home/gustavo/../etc/app", "feat/x").is_err());
        assert!(safe_worktree_path("apenas_nome", "feat/x").is_err());
        assert!(safe_worktree_path("/home/gustavo/.sheepdesk-worktrees", "feat/x").is_err());
        assert!(safe_worktree_path("", "feat/x").is_err());
    }

    #[test]
    fn monta_comandos_dos_4_agentes_nos_3_modos() {
        // Claude
        assert_eq!(
            build_launch_command("claude", "claude-sonnet-4-5", "plan", "analisar").unwrap(),
            "claude --model claude-sonnet-4-5 --permission-mode plan 'analisar'"
        );
        assert_eq!(
            build_launch_command("claude", "", "default", "corrigir").unwrap(),
            "claude 'corrigir'"
        );
        assert_eq!(
            build_launch_command("claude", "opus", "auto", "").unwrap(),
            "claude --model opus --dangerously-skip-permissions"
        );

        // Codex
        assert_eq!(
            build_launch_command("codex", "gpt-5.1-codex", "plan", "ler").unwrap(),
            "codex --model gpt-5.1-codex --sandbox read-only 'ler'"
        );
        assert_eq!(
            build_launch_command("codex", "", "default", "ajustar").unwrap(),
            "codex 'ajustar'"
        );
        assert_eq!(
            build_launch_command("codex", "o3", "auto", "rodar").unwrap(),
            "codex --model o3 --full-auto 'rodar'"
        );

        // Cursor
        assert_eq!(
            build_launch_command("cursor", "sonnet-4", "plan", "revisar").unwrap(),
            "cursor-agent --model sonnet-4 --mode ask 'revisar'"
        );
        assert_eq!(
            build_launch_command("cursor", "", "default", "editar").unwrap(),
            "cursor-agent 'editar'"
        );
        assert_eq!(
            build_launch_command("cursor", "", "auto", "aplicar").unwrap(),
            "cursor-agent --force 'aplicar'"
        );

        // Gemini
        let gemini_plan = build_launch_command("gemini", "gemini-2.5-pro", "plan", "mapear").unwrap();
        assert!(gemini_plan.starts_with("gemini --model gemini-2.5-pro -i 'Modo planejamento"));
        assert!(gemini_plan.contains("mapear'"));
        assert_eq!(
            build_launch_command("gemini", "", "default", "perguntar").unwrap(),
            "gemini -i 'perguntar'"
        );
        assert_eq!(
            build_launch_command("gemini", "gemini-2.5-flash", "auto", "executar").unwrap(),
            "gemini --model gemini-2.5-flash --yolo -i 'executar'"
        );
    }

    #[test]
    fn protege_contra_shell_injection_e_entradas_invalidas() {
        let cmd = build_launch_command(
            "claude",
            "anthropic:claude[1m]",
            "default",
            "fix 'quote' && $(rm -rf /) `id`\nlinha 2\x00\x1b",
        )
        .unwrap();
        assert_eq!(
            cmd,
            "claude --model 'anthropic:claude[1m]' 'fix '\\''quote'\\'' && $(rm -rf /) `id`\nlinha 2'"
        );

        let dash_prompt = build_launch_command("codex", "", "default", "- item inicial").unwrap();
        assert_eq!(dash_prompt, "codex -- '- item inicial'");

        assert!(build_launch_command("desconhecido", "", "default", "oi").is_err());
        assert!(build_launch_command("claude", "", "yolo", "oi").is_err());
        assert!(build_launch_command("claude", "m; rm -rf /", "default", "oi").is_err());
        assert!(build_launch_command("claude", "--dangerously-skip-permissions", "default", "oi").is_err());
    }

    #[test]
    fn crud_sqlite_e_forget_project() {
        let db = test_db();
        let s1 = sample_session("ai-1", 10, 100);
        let s2 = sample_session("ai-2", 10, 300);
        let s3 = sample_session("ai-3", 20, 200);

        insert_session(&db, &s1).unwrap();
        insert_session(&db, &s2).unwrap();
        insert_session(&db, &s3).unwrap();

        assert_eq!(get_session(&db, "ai-1").unwrap(), s1);
        assert!(get_session(&db, "inexistente").is_err());

        let listed = list_sessions_db(&db, MAX_SESSIONS_LIST).unwrap();
        assert_eq!(
            listed.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            vec!["ai-2", "ai-3", "ai-1"]
        );

        update_session_status_db(&db, "ai-1", "done", 500).unwrap();
        let updated = get_session(&db, "ai-1").unwrap();
        assert_eq!(updated.status, "done");
        assert_eq!(updated.updated_at, 500);
        assert!(update_session_status_db(&db, "ai-1", "invalido", 501).is_err());
        assert!(update_session_status_db(&db, "nao-existe", "done", 501).is_err());

        forget_project(&db, 10).unwrap();
        let remaining = list_sessions_db(&db, MAX_SESSIONS_LIST).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "ai-3");

        delete_session_db(&db, "ai-3").unwrap();
        assert!(list_sessions_db(&db, MAX_SESSIONS_LIST).unwrap().is_empty());
    }

    #[test]
    fn valida_parametros_de_criacao_de_pr_e_status() {
        assert!(validate_pr_request("", "feat/x", "main").is_err());
        assert!(validate_pr_request("   \n\t  ", "feat/x", "main").is_err());
        assert!(validate_pr_request("Título", "main", "main").is_err());
        assert!(validate_pr_request("Título", "-rf", "main").is_err());
        assert!(validate_pr_request("Título", "feat/x", "feat/../main").is_err());

        let (title, branch, base) =
            validate_pr_request("  feat: adicionar testes  ", " feat/x ", " main ").unwrap();
        assert_eq!(title, "feat: adicionar testes");
        assert_eq!(branch, "feat/x");
        assert_eq!(base, "main");

        for st in ["running", "waiting", "done", "merged", "archived"] {
            assert_eq!(validate_session_status(st).unwrap(), st);
        }
        assert!(validate_session_status("unknown").is_err());
        assert!(get_session(&test_db(), "   ").is_err());
    }

    #[test]
    fn resolve_worktree_location_nativo_e_wsl() {
        let native = worktree_location(&Runner::Native, "/home/u/.sheepdesk-worktrees/app/feat-x");
        assert_eq!(native.exec_dir, "/home/u/.sheepdesk-worktrees/app/feat-x");
        assert_eq!(native.host_dir, "/home/u/.sheepdesk-worktrees/app/feat-x");

        let wsl = worktree_location(
            &Runner::Wsl("Ubuntu".into()),
            "/home/u/.sheepdesk-worktrees/app/feat-x",
        );
        assert_eq!(wsl.exec_dir, "/home/u/.sheepdesk-worktrees/app/feat-x");
        assert_eq!(
            wsl.host_dir,
            r"\\wsl.localhost\Ubuntu\home\u\.sheepdesk-worktrees\app\feat-x"
        );

        assert!(!worktree_exists_on_disk(&Runner::Native, ""));
        assert!(!worktree_exists_on_disk(&Runner::Native, "   "));
    }

    #[test]
    fn persiste_cross_review_e_monta_prompt_de_correcao() {
        let db = test_db();
        let session = sample_session("ai-cr-1", 10, 100);
        insert_session(&db, &session).unwrap();

        let rev = Review {
            summary: "Encontrado risco de null".into(),
            findings: vec![
                review::Finding {
                    severity: "alto".into(),
                    file: "src/api.rs".into(),
                    line: Some(42),
                    title: "Unwrap inseguro".into(),
                    description: "Pode entrar em pânico quando header faltar.".into(),
                    suggestion: Some("Usar ok_or_else".into()),
                    task_id: None,
                    commented_at: None,
                },
                review::Finding {
                    severity: "baixo".into(),
                    file: "src/ui.tsx".into(),
                    line: None,
                    title: "Texto opcional".into(),
                    description: "Ajuste cosmético.".into(),
                    suggestion: None,
                    task_id: None,
                    commented_at: None,
                },
            ],
            unparsed: Vec::new(),
        };

        let prompt = build_cross_review_fix_prompt(&rev, &session);
        assert!(prompt.contains("[ALTO] Unwrap inseguro (src/api.rs:42)"));
        assert!(!prompt.contains("[BAIXO]"));

        let saved = WorktreeCrossReview {
            session_id: "ai-cr-1".into(),
            reviewer_provider: "codex-cli".into(),
            reviewer_model: "o3".into(),
            review: rev,
            fix_prompt: prompt,
            created_at: 2000,
            code: "abc".into(),
        };
        save_cross_review_db(&db, &saved).unwrap();
        let loaded = get_cross_review_db(&db, "ai-cr-1").unwrap().unwrap();
        assert_eq!(loaded.reviewer_provider, "codex-cli");
        assert_eq!(loaded.review.findings.len(), 2);

        forget_project(&db, 10).unwrap();
        assert!(get_cross_review_db(&db, "ai-cr-1").unwrap().is_none());
    }
}
