//! A conversa de uma etapa: uma chamada do Claude Code por mensagem, sempre na mesma sessão.
//!
//! O id da sessão é escolhido aqui antes da primeira chamada: se ela travar ou o app fechar, ainda se
//! sabe qual conversa continuar. A conversa nunca recebe acesso total ao computador.

use crate::work::IssueRef;
use super::docs::{self, Step};
use super::history;
use crate::ai::Tool;
use crate::claude_talk::{self as engine, Call, Lives, NO_TOOLS, SANDBOX};
pub use crate::claude_talk::{as_answer, uuid, Activity, IDLE, INHERITED};
use rusqlite::{params, Connection, Row};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS harness_talks (id INTEGER PRIMARY KEY AUTOINCREMENT, project_id INTEGER NOT NULL, step TEXT NOT NULL, feature TEXT NOT NULL DEFAULT '', request TEXT NOT NULL DEFAULT '',
  session TEXT NOT NULL UNIQUE, status TEXT NOT NULL, error TEXT NOT NULL DEFAULT '', pending TEXT NOT NULL DEFAULT '', cost REAL NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS harness_talks_of ON harness_talks (project_id, id);";
/// Entraram depois: de onde veio o pedido da melhoria.
const ADDED: [&str; 2] = ["task_id INTEGER", "issue TEXT"];

/// Num comando composto a permissão não casa, e aqui não há a quem pedir.
const ALONE: &str = "Run each plugin check script (check-*.sh) by itself, as one simple command, never joined with other commands: compound commands may be denied, and nobody can approve them here.";

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

#[derive(Clone, Debug, Serialize)]
pub struct Talk {
    pub id: i64,
    pub project_id: i64,
    pub step: Step,
    /// A melhoria que esta conversa criou, quando já se sabe.
    pub feature: String,
    /// O arquivo com o pedido da melhoria.
    pub request: String,
    #[serde(skip)]
    pub session: String,
    /// running, waiting, failed, canceled, interrupted ou terminal.
    pub status: String,
    pub error: String,
    /// A mensagem que ainda não teve resposta: é o que "Tentar de novo" usa.
    pub pending: String,
    /// O Claude Code informa o total da conversa, não o de cada resposta.
    pub cost: f64,
    pub created_at: i64,
    pub updated_at: i64,
    /// A tarefa e a issue de onde veio o pedido.
    pub task_id: Option<i64>,
    pub issue: Option<IssueRef>,
}

const COLUMNS: &str = "id, project_id, step, feature, request, session, status, error, pending, cost, created_at, updated_at, task_id, issue";

fn row(r: &Row) -> rusqlite::Result<Talk> {
    Ok(Talk {
        id: r.get(0)?,
        project_id: r.get(1)?,
        step: Step::of(&r.get::<_, String>(2)?),
        feature: r.get(3)?,
        request: r.get(4)?,
        session: r.get(5)?,
        status: r.get(6)?,
        error: r.get(7)?,
        pending: r.get(8)?,
        cost: r.get(9)?,
        created_at: r.get(10)?,
        updated_at: r.get(11)?,
        task_id: r.get(12)?,
        issue: r.get::<_, Option<String>>(13)?.and_then(|i| serde_json::from_str(&i).ok()),
    })
}

/// Ao abrir o app nada está rodando: o que ficou marcado assim foi interrompido. Nada é reenviado.
pub fn prepare(db: &Connection) -> Result<(), String> {
    db.execute_batch(SCHEMA).map_err(err)?;
    super::add_columns(db, "harness_talks", &ADDED)?;
    db.execute("UPDATE harness_talks SET status = 'interrupted' WHERE status = 'running'", []).map_err(err)?;
    db.execute("UPDATE harness_talks SET status = 'waiting' WHERE status = 'terminal'", []).map(|_| ()).map_err(err)
}

pub fn list(db: &Connection, project: i64) -> Result<Vec<Talk>, String> {
    let mut stmt = db.prepare(&format!("SELECT {COLUMNS} FROM harness_talks WHERE project_id = ?1 ORDER BY id DESC")).map_err(err)?;
    let rows = stmt.query_map([project], row).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn get(db: &Connection, id: i64) -> Result<Talk, String> {
    db.query_row(&format!("SELECT {COLUMNS} FROM harness_talks WHERE id = ?1"), [id], row).map_err(|_| ts!("Esta conversa não existe mais.", "This conversation no longer exists.").into())
}

pub fn create(db: &Connection, project: i64, step: Step, request: &str, message: &str) -> Result<i64, String> {
    let now = crate::now();
    db.execute(
        "INSERT INTO harness_talks (project_id, step, request, session, status, pending, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, 'canceled', ?5, ?6, ?6)",
        params![project, step.id(), request, uuid(), message, now],
    )
    .map_err(err)?;
    Ok(db.last_insert_rowid())
}

pub fn set_origin(db: &Connection, id: i64, task: Option<i64>, issue: Option<&IssueRef>) -> Result<(), String> {
    let issue = issue.map(serde_json::to_string).transpose().map_err(|e| e.to_string())?;
    db.execute("UPDATE harness_talks SET task_id = ?2, issue = ?3 WHERE id = ?1", params![id, task, issue]).map(|_| ()).map_err(err)
}

// ---------------------------------------------------------------- a chamada

#[derive(Clone)]
pub struct Launch {
    pub claude: Tool,
    pub plugin: PathBuf,
    pub dir: String,
    /// A pasta onde o Claude Code guarda o histórico.
    pub home: PathBuf,
    /// Sem ela a IA confere os documentos lendo, porque os comandos ficam bloqueados.
    pub sandbox: bool,
    pub idle: Duration,
}

pub fn args(launch: &Launch, session: &str, resume: bool) -> Vec<String> {
    let plugin = launch.plugin.to_string_lossy();
    let mut all = vec!["--plugin-dir", &plugin, "--strict-mcp-config", "--permission-mode", "acceptEdits", "--permission-prompts", "none", "--disallowedTools", NO_TOOLS];
    // Os conferidores do kit só leem ou escrevem na própria auditoria, e continuam dentro da proteção.
    let gates: Vec<String> = ["surface", "triage"]
        .iter()
        .flat_map(|g| ["", "\""].map(|q| format!("Bash(bash {q}{plugin}/scripts/check-{g}.sh{q}:*)")))
        .collect();
    let gates = gates.join(",");
    if launch.sandbox {
        all.extend(["--settings", SANDBOX, "--allowedTools", &gates]);
    }
    let note = format!("{} {}", crate::i18n::reply_note(), ALONE);
    all.extend(["--append-system-prompt", &note, if resume { "--resume" } else { "--session-id" }, session]);
    all.extend(["-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages"]);
    all.into_iter().map(String::from).collect()
}

// ---------------------------------------------------------------- as conversas em andamento

type Db = Arc<Mutex<Connection>>;
/// Chamado quando uma resposta termina, de qualquer jeito.
pub type Notify = Arc<dyn Fn(&Talk) + Send + Sync>;

#[derive(Clone, Default)]
pub struct Talks {
    live: Lives<i64>,
}

impl Talks {
    pub fn any(&self) -> bool {
        self.live.any()
    }

    pub fn busy(&self, project: i64) -> bool {
        self.live.busy(project)
    }

    pub fn activity(&self, id: i64) -> Option<Activity> {
        self.live.activity(&id)
    }

    /// Uma por projeto: as etapas mexem nos mesmos documentos.
    pub fn say(&self, db: &Db, launch: Launch, id: i64, message: String, notify: Notify) -> Result<(), String> {
        let (talk, live) = {
            let mut all = self.live.lock();
            let db = db.lock().unwrap();
            let talk = get(&db, id)?;
            if talk.status == "terminal" {
                return Err(ts!("Esta conversa está aberta no terminal.", "This conversation is open in the terminal.").into());
            }
            if all.values().any(|l| l.project == talk.project_id) {
                return Err(ts!("O Claude ainda está respondendo neste projeto. Espere ou cancele.", "Claude is still answering in this project. Wait or cancel.").into());
            }
            db.execute("UPDATE harness_talks SET status = 'running', error = '', pending = ?2, updated_at = ?3 WHERE id = ?1", params![id, message, crate::now()]).map_err(err)?;
            let live = engine::Live::new(talk.project_id);
            all.insert(id, live.clone());
            (talk, live)
        };
        let (db, all) = (db.clone(), self.live.clone());
        std::thread::spawn(move || {
            let root = PathBuf::from(&launch.dir);
            let before = docs::slugs(&root);
            let resume = history::file(&launch.home, &talk.session).is_some();
            let mut feature: Option<String> = None;
            let call = Call { claude: &launch.claude, dir: &launch.dir, args: args(&launch, &talk.session, resume), idle: launch.idle, limit: None, no_mentions: false };
            let end = engine::exchange(&call, &message, &live, &mut |tool, file| {
                if let Some((slug, _)) = file.strip_prefix(".spec/features/").and_then(|r| r.split_once('/')) {
                    if matches!(tool, "Write" | "Edit") {
                        feature.get_or_insert(slug.into());
                    }
                }
            });
            if talk.step == Step::Plan && talk.feature.is_empty() {
                // Os subagentes também criam a pasta.
                let mut new = docs::slugs(&root).into_iter().filter(|s| !before.contains(s));
                feature = feature.or_else(|| new.next().filter(|_| new.next().is_none()));
            } else {
                feature = None;
            }
            {
                // Nesta ordem de travas, como em `say`.
                let mut all = all.lock();
                let db = db.lock().unwrap();
                let _ = db.execute(
                    "UPDATE harness_talks SET status = ?2, error = ?3, cost = COALESCE(?4, cost), feature = COALESCE(?5, feature), pending = CASE WHEN ?2 = 'waiting' THEN '' ELSE pending END, updated_at = ?6 WHERE id = ?1",
                    params![id, end.status, end.error, end.cost, feature, crate::now()],
                );
                all.remove(&id);
            }
            let now = get(&db.lock().unwrap(), id);
            if let Ok(talk) = now {
                notify(&talk);
            }
        });
        Ok(())
    }

    pub fn cancel(&self, id: i64) {
        self.live.cancel(&id);
    }

    pub fn cancel_project(&self, project: i64) {
        self.live.cancel_project(project);
    }

    pub fn shutdown(&self) {
        self.live.shutdown();
    }
}

/// O que "Tentar de novo" manda: a mesma mensagem, ou um pedido para continuar se ela já tinha chegado.
pub fn again(talk: &Talk, home: &std::path::Path) -> Result<String, String> {
    if talk.pending.is_empty() {
        return Err(ts!("Não há mensagem para mandar de novo.", "There is no message to send again.").into());
    }
    let arrived = history::read(home, &talk.session).is_some_and(|m| history::received(&m, &talk.pending));
    Ok(if arrived { ts!("Continue de onde parou.", "Continue where you left off.").into() } else { talk.pending.clone() })
}

pub fn set_terminal(db: &Connection, id: i64, on: bool) -> Result<(), String> {
    let (sql, refused) = if on {
        ("UPDATE harness_talks SET status = 'terminal' WHERE id = ?1 AND status <> 'running'", ts!("Espere a resposta terminar, ou cancele, antes de abrir no terminal.", "Wait for the answer to finish, or cancel it, before opening in the terminal."))
    } else {
        ("UPDATE harness_talks SET status = 'waiting', pending = '', error = '' WHERE id = ?1 AND status = 'terminal'", "")
    };
    let changed = db.execute(sql, [id]).map_err(err)?;
    if changed == 0 && on { Err(refused.into()) } else { Ok(()) }
}

/// Tira da lista. O histórico continua no Claude Code.
pub fn remove(db: &Connection, id: i64) -> Result<(), String> {
    match db.execute("DELETE FROM harness_talks WHERE id = ?1 AND status <> 'running'", [id]).map_err(err)? {
        0 => Err(ts!("Cancele a resposta antes de tirar a conversa da lista.", "Cancel the answer before removing the conversation from the list.").into()),
        _ => Ok(()),
    }
}

pub fn forget_project(db: &Connection, project: i64) -> Result<(), String> {
    db.execute("DELETE FROM harness_talks WHERE project_id = ?1", [project]).map(|_| ()).map_err(err)
}
