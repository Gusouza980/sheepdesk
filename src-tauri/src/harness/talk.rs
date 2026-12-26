//! A conversa de uma etapa: uma chamada do Claude Code por mensagem, sempre na mesma sessão.
//!
//! O id da sessão é escolhido aqui antes da primeira chamada: se ela travar ou o app fechar, ainda se
//! sabe qual conversa continuar. A conversa nunca recebe acesso total ao computador.

use crate::work::IssueRef;
use super::docs::{self, Step};
use super::history;
use crate::ai::Tool;
use rusqlite::{params, Connection, Row};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS harness_talks (id INTEGER PRIMARY KEY AUTOINCREMENT, project_id INTEGER NOT NULL, step TEXT NOT NULL, feature TEXT NOT NULL DEFAULT '', request TEXT NOT NULL DEFAULT '',
  session TEXT NOT NULL UNIQUE, status TEXT NOT NULL, error TEXT NOT NULL DEFAULT '', pending TEXT NOT NULL DEFAULT '', cost REAL NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS harness_talks_of ON harness_talks (project_id, id);";
/// Entraram depois: de onde veio o pedido da melhoria.
const ADDED: [&str; 2] = ["task_id INTEGER", "issue TEXT"];

/// Sem nenhum sinal por este tempo, a chamada é considerada travada. O texto chega aos poucos, então
/// uma resposta longa não cai aqui.
pub const IDLE: Duration = Duration::from_secs(10 * 60);
/// Num comando composto a permissão não casa, e aqui não há a quem pedir.
const ALONE: &str = "Run each plugin check script (check-*.sh) by itself, as one simple command, never joined with other commands: compound commands may be denied, and nobody can approve them here.";

/// Depois da resposta, quanto esperar o processo sair sozinho.
const LEAVE: Duration = Duration::from_secs(10);

/// Só estas ficam de fora: publicam ou agendam coisas, e planejar não precisa disso.
const NO_TOOLS: &str = "Artifact,ArtifactComments,ArtifactData,CronCreate,CronDelete";
/// O app pode ter sido aberto de dentro de uma sessão do Claude Code.
pub const INHERITED: &str = "unset CLAUDECODE CLAUDE_CODE_ENTRYPOINT CLAUDE_CODE_SSE_PORT CLAUDE_CODE_SESSION_ID CLAUDE_CODE_CHILD_SESSION CLAUDE_CODE_MESSAGING_TOKEN CLAUDE_CODE_MESSAGING_SOCKET; ";
const SANDBOX: &str = r#"{"sandbox":{"enabled":true,"autoAllowBashIfSandboxed":true,"allowUnsandboxedCommands":false,"failIfUnavailable":true}}"#;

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

pub fn uuid() -> String {
    let mut h = crate::investigate::random_hex(16);
    h.replace_range(12..13, "4");
    h.replace_range(16..17, "a");
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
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

/// O Claude Code trata uma mensagem que começa com "/" como comando dele.
pub fn as_answer(text: &str) -> String {
    let text = text.trim();
    if text.starts_with('/') { tr!("Resposta: {text}", "Answer: {text}") } else { text.into() }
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

fn command(launch: &Launch, session: &str, resume: bool) -> Command {
    let script = format!("{}{INHERITED}exec \"$0\" \"$@\"", crate::ai::prelude());
    let args = args(launch, session, resume);
    let mut all = vec!["-lc", script.as_str(), launch.claude.path.as_str()];
    all.extend(args.iter().map(String::as_str));
    let mut command = launch.claude.runner.build(Some(&launch.dir), "bash", &all);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    crate::ssh::die_with_app(&mut command);
    command
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Activity {
    /// O texto que está chegando.
    pub text: String,
    /// A ferramenta em uso e o arquivo, quando há.
    pub tool: String,
    pub target: String,
    pub started_at: i64,
}

#[derive(Default)]
struct Live {
    project: i64,
    cancel: AtomicBool,
    closing: AtomicBool,
    activity: Mutex<Activity>,
}

struct End {
    status: &'static str,
    error: String,
    cost: Option<f64>,
}

/// Uma linha do stream-json. Devolve o fim da resposta: se deu certo, o texto e o custo.
fn follow(line: &str, root: &str, activity: &Mutex<Activity>, feature: &mut Option<String>) -> Option<(bool, String, Option<f64>)> {
    let e: Value = serde_json::from_str(line).ok()?;
    let own = e["parent_tool_use_id"].is_null();
    match e["type"].as_str()? {
        "stream_event" if own => {
            if let Some(text) = e["event"]["delta"]["text"].as_str() {
                let mut a = activity.lock().unwrap();
                a.tool.clear();
                a.text.push_str(text);
            }
        }
        "assistant" => {
            let mut a = activity.lock().unwrap();
            if own {
                // A mensagem completa já está no histórico.
                a.text.clear();
            }
            for b in e["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool_use") {
                let input = &b["input"];
                let raw = input["file_path"].as_str().or_else(|| input["description"].as_str()).unwrap_or("");
                let rel = raw.strip_prefix(root).map(|r| r.trim_start_matches('/')).unwrap_or(raw);
                a.tool = b["name"].as_str().unwrap_or("").into();
                a.target = crate::ssh::cut(rel, 160);
                if let Some((slug, _)) = rel.strip_prefix(".spec/features/").and_then(|r| r.split_once('/')) {
                    if matches!(a.tool.as_str(), "Write" | "Edit") {
                        feature.get_or_insert(slug.into());
                    }
                }
            }
        }
        "result" => return Some((e["is_error"] != true && e["subtype"] == "success", e["result"].as_str().unwrap_or("").into(), e["total_cost_usd"].as_f64())),
        _ => {}
    }
    None
}

fn exchange(launch: &Launch, session: &str, resume: bool, message: &str, live: &Live, feature: &mut Option<String>) -> End {
    let fail = |error: String, cost| End { status: "failed", error, cost };
    let mut child = match command(launch, session, resume).spawn() {
        Ok(child) => child,
        Err(e) => return fail(tr!("Não consegui abrir o Claude Code: {e}", "Could not open Claude Code: {e}"), None),
    };
    let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        crate::ai::kill(&mut child);
        return fail(ts!("Não consegui falar com o Claude Code.", "Could not talk to Claude Code.").into(), None);
    };
    let text = message.to_string();
    std::thread::spawn(move || {
        let _ = stdin.write_all(text.as_bytes());
    });
    let errors = Arc::new(Mutex::new(String::new()));
    let kept = errors.clone();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stderr.take(64 * 1024)).lines().map_while(Result::ok) {
            let mut all = kept.lock().unwrap();
            all.push_str(&line);
            all.push('\n');
        }
    });
    let (send, lines) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(stdout);
        let mut bytes = Vec::new();
        while reader.read_until(b'\n', &mut bytes).is_ok_and(|n| n > 0) {
            if send.send(String::from_utf8_lossy(&bytes).into_owned()).is_err() {
                break;
            }
            bytes.clear();
        }
    });

    let mut heard = Instant::now();
    let mut done = None;
    let mut stop = None;
    loop {
        if live.cancel.load(Ordering::SeqCst) || live.closing.load(Ordering::SeqCst) {
            let status = if live.closing.load(Ordering::SeqCst) { "interrupted" } else { "canceled" };
            stop = Some(End { status, error: String::new(), cost: None });
            break;
        }
        if done.is_some() && heard.elapsed() > LEAVE {
            break;
        }
        if done.is_none() && heard.elapsed() > launch.idle {
            stop = Some(fail(tr!("O Claude Code ficou {} minutos sem dar sinal e foi parado.", "Claude Code gave no sign for {} minutes and was stopped.", (launch.idle.as_secs() / 60).max(1)), None));
            break;
        }
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                if let Some(end) = follow(&line, &launch.dir, &live.activity, feature) {
                    done = Some(end);
                }
                heard = Instant::now();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    // Sempre pelo grupo: um comando que a IA deixou aberto não pode sobrar.
    crate::ai::kill(&mut child);
    if let Some((true, _, cost)) = done {
        return End { status: "waiting", error: String::new(), cost };
    }
    if let Some(end) = stop {
        return end;
    }
    let (text, cost) = done.map(|(_, text, cost)| (text, cost)).unwrap_or_default();
    let detail = if text.trim().is_empty() { errors.lock().unwrap().clone() } else { text };
    let detail = crate::ssh::cut(&crate::remote::redact(detail.trim()), 600);
    fail(if detail.is_empty() { ts!("O Claude Code parou sem responder.", "Claude Code stopped without answering.").into() } else { detail }, cost)
}

// ---------------------------------------------------------------- as conversas em andamento

type Db = Arc<Mutex<Connection>>;
/// Chamado quando uma resposta termina, de qualquer jeito.
pub type Notify = Arc<dyn Fn(&Talk) + Send + Sync>;

#[derive(Clone, Default)]
pub struct Talks {
    live: Arc<Mutex<HashMap<i64, Arc<Live>>>>,
}

impl Talks {
    pub fn any(&self) -> bool {
        !self.live.lock().unwrap().is_empty()
    }

    pub fn busy(&self, project: i64) -> bool {
        self.live.lock().unwrap().values().any(|l| l.project == project)
    }

    pub fn activity(&self, id: i64) -> Option<Activity> {
        self.live.lock().unwrap().get(&id).map(|l| l.activity.lock().unwrap().clone())
    }

    /// Uma por projeto: as etapas mexem nos mesmos documentos.
    pub fn say(&self, db: &Db, launch: Launch, id: i64, message: String, notify: Notify) -> Result<(), String> {
        let (talk, live) = {
            let mut all = self.live.lock().unwrap();
            let db = db.lock().unwrap();
            let talk = get(&db, id)?;
            if talk.status == "terminal" {
                return Err(ts!("Esta conversa está aberta no terminal.", "This conversation is open in the terminal.").into());
            }
            if all.values().any(|l| l.project == talk.project_id) {
                return Err(ts!("O Claude ainda está respondendo neste projeto. Espere ou cancele.", "Claude is still answering in this project. Wait or cancel.").into());
            }
            db.execute("UPDATE harness_talks SET status = 'running', error = '', pending = ?2, updated_at = ?3 WHERE id = ?1", params![id, message, crate::now()]).map_err(err)?;
            let live = Arc::new(Live { project: talk.project_id, activity: Mutex::new(Activity { started_at: crate::now(), ..Default::default() }), ..Default::default() });
            all.insert(id, live.clone());
            (talk, live)
        };
        let (db, all) = (db.clone(), self.live.clone());
        std::thread::spawn(move || {
            let root = PathBuf::from(&launch.dir);
            let before = docs::slugs(&root);
            let resume = history::file(&launch.home, &talk.session).is_some();
            let mut feature = None;
            let end = exchange(&launch, &talk.session, resume, &message, &live, &mut feature);
            if talk.step == Step::Plan && talk.feature.is_empty() {
                // Os subagentes também criam a pasta.
                let mut new = docs::slugs(&root).into_iter().filter(|s| !before.contains(s));
                feature = feature.or_else(|| new.next().filter(|_| new.next().is_none()));
            } else {
                feature = None;
            }
            {
                // Nesta ordem de travas, como em `say`.
                let mut all = all.lock().unwrap();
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
        if let Some(live) = self.live.lock().unwrap().get(&id) {
            live.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn cancel_project(&self, project: i64) {
        for live in self.live.lock().unwrap().values().filter(|l| l.project == project) {
            live.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// O app está saindo: espera as conversas pararem, para não deixar a IA rodando sozinha.
    pub fn shutdown(&self) {
        for live in self.live.lock().unwrap().values() {
            live.closing.store(true, Ordering::SeqCst);
        }
        let started = Instant::now();
        while self.any() && started.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(50));
        }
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
