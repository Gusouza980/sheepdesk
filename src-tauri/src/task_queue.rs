//! A fila de tarefas para a IA: uma depois da outra, cada uma na sua pasta separada (docs/plano-fila-de-tarefas.md).
//!
//! A fila só decide quem começa e quando parar. Depois que uma tarefa começa, o estado dela é o da conversa.
//! Nada aqui envia, abre PR ou faz merge.

use crate::ai_sessions as sessions;
use crate::git::Repo;
use crate::work::{self, IssueRef};
use crate::work_start::{self, Flow, Place};
use crate::work_talk::{self, Talk};
use crate::{ai_usage, blocking, claude_talk, tasks, App};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, State};

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS ai_queue (
        id INTEGER PRIMARY KEY,
        status TEXT NOT NULL,
        why TEXT NOT NULL DEFAULT '',
        error TEXT NOT NULL DEFAULT '',
        max_task REAL NOT NULL,
        max_total REAL NOT NULL,
        created_at INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS ai_queue_items (
        id INTEGER PRIMARY KEY,
        queue INTEGER NOT NULL,
        pos INTEGER NOT NULL,
        project_id INTEGER NOT NULL,
        task_id INTEGER NOT NULL,
        title TEXT NOT NULL,
        notes TEXT NOT NULL,
        model TEXT NOT NULL,
        prompt TEXT NOT NULL,
        branch TEXT NOT NULL,
        base TEXT NOT NULL,
        flow TEXT NOT NULL,
        state TEXT NOT NULL DEFAULT 'waiting',
        note TEXT NOT NULL DEFAULT '',
        error TEXT NOT NULL DEFAULT '',
        retry INTEGER NOT NULL DEFAULT 0,
        session_id TEXT,
        last_status TEXT NOT NULL DEFAULT '',
        last_why TEXT NOT NULL DEFAULT '',
        summary TEXT NOT NULL DEFAULT '',
        cost REAL NOT NULL DEFAULT 0,
        unpriced INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL
    );";

/// Mais do que isto ninguém revisa bem depois.
const MOST: usize = 10;
/// Só a primeira resposta já custa uns US$ 0,06.
const LEAST: f64 = 0.25;
/// Problemas que são de todas as tarefas, e não de uma.
const SHARED: [&str; 3] = ["quota", "login", "service"];

type Db = Arc<Mutex<Connection>>;

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Uma decisão por vez: dois avisos ao mesmo tempo não começam duas tarefas.
#[derive(Clone, Default)]
pub struct Gate {
    turn: Arc<Mutex<()>>,
    closing: Arc<AtomicBool>,
}

impl Gate {
    /// O app está saindo: nada mais começa.
    pub fn close(&self) {
        self.closing.store(true, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Queue {
    pub id: i64,
    /// running, paused ou done. As fechadas pela pessoa não aparecem.
    pub status: String,
    /// paused: person, closed, total, budget, quota, login ou service.
    pub why: String,
    pub error: String,
    pub max_task: f64,
    pub max_total: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub id: i64,
    pub project_id: i64,
    pub task_id: i64,
    pub title: String,
    #[serde(skip)]
    notes: String,
    pub model: String,
    #[serde(skip)]
    prompt: String,
    pub branch: String,
    #[serde(skip)]
    base: String,
    #[serde(skip)]
    flow: Flow,
    /// waiting, started, out (não começou) ou left (a pessoa desistiu de tentar de novo).
    pub state: String,
    /// out: gone, finished, work, changed, name ou error.
    pub note: String,
    pub error: String,
    #[serde(skip)]
    retry: bool,
    pub session_id: Option<String>,
    /// O estado da conversa; se ela já foi limpa, o último conhecido.
    pub status: String,
    pub why: String,
    pub summary: String,
    pub cost: f64,
    #[serde(skip)]
    unpriced: bool,
    #[serde(skip)]
    created_at: i64,
    /// A conversa ainda existe: limpar o trabalho a apaga.
    #[serde(skip)]
    talk: bool,
}

impl Item {
    fn going(&self) -> bool {
        self.talk && matches!(self.status.as_str(), "running" | "checking")
    }

    /// Parou por algo que não é dela: volta a tentar quando a fila continuar.
    fn stuck(&self) -> bool {
        self.talk && self.state == "started" && (self.status == "interrupted" || (self.status == "failed" && SHARED.contains(&self.why.as_str())))
    }
}

/// Ao abrir o app a fila volta parada. As conversas já foram marcadas como interrompidas.
pub fn prepare(db: &Connection) -> Result<(), String> {
    db.execute_batch(SCHEMA).map_err(err)?;
    db.execute("UPDATE ai_queue SET status = 'paused', why = 'closed', error = '' WHERE status = 'running'", []).map(|_| ()).map_err(err)
}

fn current(db: &Connection) -> Result<Option<Queue>, String> {
    db.query_row("SELECT id, status, why, error, max_task, max_total FROM ai_queue WHERE status <> 'closed' ORDER BY id DESC LIMIT 1", [], |r| {
        Ok(Queue { id: r.get(0)?, status: r.get(1)?, why: r.get(2)?, error: r.get(3)?, max_task: r.get(4)?, max_total: r.get(5)? })
    })
    .optional()
    .map_err(err)
}

fn items(db: &Connection, queue: i64) -> Result<Vec<Item>, String> {
    let mut stmt = db
        .prepare(
            "SELECT i.id, i.project_id, i.task_id, i.title, i.notes, i.model, i.prompt, i.branch, i.base, i.flow, i.state, i.note, i.error, i.retry, i.session_id,
                    COALESCE(t.status, i.last_status), COALESCE(t.why, i.last_why), COALESCE(t.summary, i.summary), COALESCE(t.cost, i.cost), COALESCE(t.unpriced, i.unpriced), i.created_at, t.session_id IS NOT NULL
             FROM ai_queue_items i LEFT JOIN ai_session_talks t ON t.session_id = i.session_id WHERE i.queue = ?1 ORDER BY i.pos, i.id",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map([queue], |r| {
            Ok(Item {
                id: r.get(0)?,
                project_id: r.get(1)?,
                task_id: r.get(2)?,
                title: r.get(3)?,
                notes: r.get(4)?,
                model: r.get(5)?,
                prompt: r.get(6)?,
                branch: r.get(7)?,
                base: r.get(8)?,
                flow: serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or_default(),
                state: r.get(10)?,
                note: r.get(11)?,
                error: r.get(12)?,
                retry: r.get(13)?,
                session_id: r.get(14)?,
                status: r.get(15)?,
                why: r.get(16)?,
                summary: r.get(17)?,
                cost: r.get(18)?,
                unpriced: r.get(19)?,
                created_at: r.get(20)?,
                talk: r.get(21)?,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// O que conta para o teto. Uma resposta que parou sem dizer o custo conta como se tivesse gastado tudo.
fn spent(queue: &Queue, items: &[Item]) -> f64 {
    items.iter().map(|i| i.cost + if i.unpriced || i.going() { queue.max_task } else { 0.0 }).sum()
}

fn pause(db: &Connection, queue: i64, why: &str, error: &str) -> Result<(), String> {
    db.execute("UPDATE ai_queue SET status = 'paused', why = ?2, error = ?3 WHERE id = ?1 AND status = 'running'", params![queue, why, error]).map(|_| ()).map_err(err)
}

fn leave_out(db: &Connection, item: i64, note: &str, error: &str) -> Result<(), String> {
    db.execute("UPDATE ai_queue_items SET state = 'out', note = ?2, error = ?3 WHERE id = ?1", params![item, note, error]).map(|_| ()).map_err(err)
}

/// O que mudou desde a conferência e impede de começar.
fn stale(db: &Connection, item: &Item) -> Result<&'static str, String> {
    let now: Option<(String, String, i64)> = db.query_row("SELECT title, notes, status FROM tasks WHERE id = ?1 AND project_id = ?2", params![item.task_id, item.project_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(err)?;
    let Some((title, notes, status)) = now else { return Ok("gone") };
    if status == tasks::DONE {
        return Ok("finished");
    }
    let begun: bool = db.query_row("SELECT EXISTS (SELECT 1 FROM ai_agent_sessions WHERE task_id = ?1 AND created_at >= ?2)", params![item.task_id, item.created_at], |r| r.get(0)).map_err(err)?;
    if begun {
        return Ok("work");
    }
    Ok(if title != item.title || notes != item.notes { "changed" } else { "" })
}

/// O que a fila usa do app.
pub trait Host {
    fn db(&self) -> &Db;
    fn repo(&self, project: i64) -> Result<Repo, String>;
    /// A conversa com proteção funciona neste computador.
    fn ready(&self) -> Result<(), String>;
    /// O orçamento da Central de IAs já atingido.
    fn over(&self) -> Result<Option<String>, String>;
    fn active(&self, id: &str) -> bool;
    fn say(&self, id: &str, text: String) -> Result<(), String>;
    /// O que "Tentar de novo" manda nesta conversa.
    fn again(&self, talk: &Talk) -> Result<String, String>;
    fn told(&self);
}

/// Decide o próximo passo. Pode ser chamada a qualquer hora: sem nada a fazer, não faz nada.
pub fn step(h: &impl Host, gate: &Gate) -> Result<(), String> {
    let _turn = gate.turn.lock().unwrap();
    let done = decide(h, gate);
    h.told();
    done
}

fn decide(h: &impl Host, gate: &Gate) -> Result<(), String> {
    loop {
        if gate.closing.load(Ordering::SeqCst) {
            return Ok(());
        }
        let (queue, items) = {
            let db = h.db().lock().unwrap();
            let Some(queue) = current(&db)?.filter(|q| q.status == "running") else { return Ok(()) };
            let items = items(&db, queue.id)?;
            (queue, items)
        };
        // Uma por vez, contando a que a pessoa está respondendo.
        if items.iter().filter_map(|i| i.session_id.as_deref()).any(|id| h.active(id)) {
            return Ok(());
        }
        let stop = |why: &str, error: &str| pause(&h.db().lock().unwrap(), queue.id, why, error);
        if let Some(item) = items.iter().find(|i| i.stuck()) {
            let id = item.session_id.as_deref().unwrap_or_default();
            let talk = work_talk::get(&h.db().lock().unwrap(), id)?;
            if !item.retry {
                return stop(if item.status == "interrupted" { "closed" } else { &item.why }, &talk.error);
            }
            h.db().lock().unwrap().execute("UPDATE ai_queue_items SET retry = 0 WHERE id = ?1", [item.id]).map_err(err)?;
            return h.again(&talk).and_then(|text| h.say(id, text)).or_else(|e| stop("service", &e));
        }
        let Some(item) = items.iter().find(|i| i.state == "waiting") else {
            h.db().lock().unwrap().execute("UPDATE ai_queue SET status = 'done', why = '', error = '' WHERE id = ?1", [queue.id]).map_err(err)?;
            return Ok(());
        };
        let left = queue.max_total - spent(&queue, &items);
        if left < LEAST {
            return stop("total", "");
        }
        // Sem conseguir conferir o orçamento, não começa.
        match h.over() {
            Ok(None) => {}
            Ok(Some(text)) | Err(text) => return stop("budget", &text),
        }
        if let Err(e) = h.ready() {
            return stop("service", &e);
        }
        let note = stale(&h.db().lock().unwrap(), item)?;
        if !note.is_empty() {
            leave_out(&h.db().lock().unwrap(), item.id, note, "")?;
            continue;
        }
        match begin(h, &queue, item, left) {
            Ok(true) => return Ok(()),
            Ok(false) => leave_out(&h.db().lock().unwrap(), item.id, "name", "")?,
            Err(e) => leave_out(&h.db().lock().unwrap(), item.id, "error", &e)?,
        }
    }
}

/// Cria a pasta, registra o trabalho e manda o pedido. `false`: o nome já está em uso.
fn begin(h: &impl Host, queue: &Queue, item: &Item, left: f64) -> Result<bool, String> {
    let repo = h.repo(item.project_id)?;
    if sessions::name_in_use(&repo, &item.branch)? {
        return Ok(false);
    }
    let s = sessions::queued(&repo, item.project_id, item.task_id, &item.model, &item.branch, &item.base, &item.prompt)?;
    let (mut steps, code) = work_start::steps(&repo, &s.worktree_path, &item.flow)?;
    steps.budget = queue.max_task.min(left);
    let message = claude_talk::as_answer(&s.prompt);
    {
        let db = h.db().lock().unwrap();
        // O trabalho e a ligação dele com a fila nascem juntos: uma queda no meio não repete a tarefa.
        let tx = db.unchecked_transaction().map_err(err)?;
        sessions::insert_session(&tx, &s)?;
        let issue: Option<IssueRef> = tx.query_row("SELECT issue FROM tasks WHERE id = ?1", [item.task_id], |r| r.get::<_, Option<String>>(0)).map_err(err)?.and_then(|i| serde_json::from_str(&i).ok());
        work::change(&tx, &s.id, |w| {
            w.steps = Some(steps);
            w.advance = item.flow.advance;
            w.issue = issue;
        })?;
        work_talk::create(&tx, &s.id, &message, &code)?;
        tx.execute("UPDATE ai_queue_items SET state = 'started', session_id = ?2 WHERE id = ?1", params![item.id, s.id]).map_err(err)?;
        tx.commit().map_err(err)?;
        let _ = work_talk::card_starts(&db, &s.id, crate::now());
    }
    let said = h.say(&s.id, message);
    let db = h.db().lock().unwrap();
    // O que faltava do teto da fila vale só para a primeira resposta.
    work::change(&db, &s.id, |w| {
        if let Some(steps) = &mut w.steps {
            steps.budget = queue.max_task;
        }
    })?;
    if let Err(e) = said {
        // Nada foi enviado: tentar de novo é seguro, e a fila para em vez de repetir o erro em cada tarefa.
        db.execute("UPDATE ai_session_talks SET status = 'failed', why = 'service', error = ?2 WHERE session_id = ?1", params![s.id, e]).map_err(err)?;
        drop(db);
        pause(&h.db().lock().unwrap(), queue.id, "service", &e)?;
    }
    Ok(true)
}

/// Guarda como a conversa parou: o trabalho pode ser limpo depois, e a fila ainda precisa contar.
fn remember(db: &Connection, t: &Talk) -> Result<bool, String> {
    db.execute(
        "UPDATE ai_queue_items SET last_status = ?2, last_why = ?3, summary = ?4, cost = ?5, unpriced = ?6 WHERE session_id = ?1",
        params![t.session_id, t.status, t.why, t.summary, t.cost, t.unpriced],
    )
    .map(|n| n > 0)
    .map_err(err)
}

/// Uma conversa mudou de estado. Se é da fila e parou, a próxima pode começar.
pub fn talked(a: &App, t: &Talk) {
    if matches!(t.status.as_str(), "running" | "checking") {
        let _ = a.handle.emit("task-queue", ());
        return;
    }
    let ours = remember(&a.db.lock().unwrap(), t).unwrap_or(false);
    if ours {
        go_on(a);
    }
}

fn go_on(a: &App) {
    let a = a.clone();
    std::thread::spawn(move || {
        if let Err(e) = step(&a, &a.task_queue) {
            // Sem conseguir decidir, para e mostra: uma fila calada pareceria que continua.
            let db = a.db.lock().unwrap();
            if let Ok(Some(q)) = current(&db) {
                let _ = pause(&db, q.id, "service", &e);
            }
            drop(db);
            a.told();
        }
    });
}

/// Fechar a janela só esconde o app: entre duas tarefas não há nenhuma conversa em andamento.
pub fn going(a: &App) -> bool {
    current(&a.db.lock().unwrap()).is_ok_and(|q| q.is_some_and(|q| q.status == "running"))
}

impl Host for App {
    fn db(&self) -> &Db {
        &self.db
    }

    fn repo(&self, project: i64) -> Result<Repo, String> {
        App::repo(self, project)
    }

    fn ready(&self) -> Result<(), String> {
        work_start::can_talk("claude", "default", &Flow::default())
    }

    fn over(&self) -> Result<Option<String>, String> {
        // Os logs das CLIs demoram a ler: só quando há meta de tokens.
        let tokens = ai_usage::counts_sessions(&self.db.lock().unwrap());
        let sessions = if tokens { ai_usage::scan_local_cli_sessions(400) } else { Vec::new() };
        ai_usage::over_budget(&self.db.lock().unwrap(), crate::now(), sessions)
    }

    fn active(&self, id: &str) -> bool {
        self.work_talks.active(id)
    }

    fn say(&self, id: &str, text: String) -> Result<(), String> {
        work_talk::say(self, id, text)
    }

    fn again(&self, talk: &Talk) -> Result<String, String> {
        work_talk::again(talk, &crate::harness::history::claude_home())
    }

    fn told(&self) {
        let _ = self.handle.emit("task-queue", ());
        let _ = self.handle.emit("tasks-changed", ());
    }
}

// O que a pessoa faz -------------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct New {
    pub project_id: i64,
    pub task_id: i64,
    /// Como a tarefa estava quando a pessoa conferiu.
    pub title: String,
    pub notes: String,
    pub model: String,
    pub prompt: String,
    pub branch: String,
    pub base: String,
    pub flow: Flow,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Problem {
    pub task_id: i64,
    pub text: String,
}

fn limits_ok(max_task: f64, max_total: f64) -> Result<(), String> {
    if !(LEAST..=100.0).contains(&max_task) || !(max_task..=1000.0).contains(&max_total) {
        return Err(tr!("Cada tarefa precisa de um limite entre US$ {:.2} e US$ 100, e o da fila não pode ser menor que o de uma tarefa.", "Each task needs a limit between US$ {:.2} and US$ 100, and the queue's cannot be lower than one task's.", LEAST));
    }
    Ok(())
}

/// Por que esta tarefa não pode entrar.
fn refusal(h: &impl Host, new: &New, others: &[(i64, i64, String)]) -> Result<Option<String>, String> {
    let f = &new.flow;
    if f.place != Place::Worktree || !f.talk || f.accept_full || f.accept_main {
        return Ok(Some(ts!("Na fila, a IA só trabalha em pasta separada, com a conversa no app e a proteção ligada.", "In the queue, the AI only works in a separate folder, with the conversation in the app and the protection on.").into()));
    }
    if new.prompt.trim().is_empty() {
        return Ok(Some(ts!("Escreva o pedido.", "Write the request.").into()));
    }
    if f.test_cmd.contains(['\n', '\r', '\0']) || (f.tests && f.test_cmd.trim().is_empty()) {
        return Ok(Some(ts!("Escreva o comando de teste em uma linha.", "Write the test command on one line.").into()));
    }
    if others.iter().any(|(_, task, _)| *task == new.task_id) {
        return Ok(Some(ts!("Esta tarefa já está na fila.", "This task is already in the queue.").into()));
    }
    let repo = h.repo(new.project_id)?;
    if others.iter().any(|(project, _, branch)| *project == new.project_id && branch == new.branch.trim()) || sessions::name_in_use(&repo, &new.branch)? {
        return Ok(Some(tr!("Já existe uma branch ou pasta com o nome `{}`. Escolha outro.", "There is already a branch or folder named `{}`. Choose another.", new.branch.trim())));
    }
    repo.rev(new.base.trim())?;
    let probe = Item { created_at: crate::now() + 1, ..Item::from(new) };
    Ok(match stale(&h.db().lock().unwrap(), &probe)? {
        "" => None,
        "changed" => Some(ts!("A tarefa mudou enquanto você conferia. Confira de novo.", "The task changed while you were checking. Check again.").into()),
        _ => Some(ts!("Esta tarefa foi concluída ou apagada.", "This task was finished or deleted.").into()),
    })
}

impl From<&New> for Item {
    fn from(n: &New) -> Item {
        Item {
            id: 0, project_id: n.project_id, task_id: n.task_id, title: n.title.clone(), notes: n.notes.clone(), model: n.model.clone(), prompt: n.prompt.clone(),
            branch: n.branch.trim().into(), base: n.base.trim().into(), flow: n.flow.clone(), state: "waiting".into(), note: String::new(), error: String::new(), retry: false,
            session_id: None, status: String::new(), why: String::new(), summary: String::new(), cost: 0.0, unpriced: false, created_at: 0, talk: false,
        }
    }
}

/// Põe as tarefas no fim da fila, ou não põe nenhuma. Sem fila aberta, começa outra.
pub fn add(h: &impl Host, gate: &Gate, new: &[New], max_task: f64, max_total: f64) -> Result<Vec<Problem>, String> {
    limits_ok(max_task, max_total)?;
    let _turn = gate.turn.lock().unwrap();
    let open = {
        let db = h.db().lock().unwrap();
        match current(&db)?.filter(|q| q.status != "done") {
            Some(q) => Some((q.id, items(&db, q.id)?)),
            None => None,
        }
    };
    let mut others: Vec<_> = open.iter().flat_map(|(_, all)| all).filter(|i| i.state == "waiting").map(|i| (i.project_id, i.task_id, i.branch.clone())).collect();
    if new.is_empty() || others.len() + new.len() > MOST {
        return Err(tr!("A fila aceita de 1 a {MOST} tarefas.", "The queue takes 1 to {MOST} tasks."));
    }
    let mut problems = Vec::new();
    for n in new {
        if let Some(text) = refusal(h, n, &others).unwrap_or_else(Some) {
            problems.push(Problem { task_id: n.task_id, text });
        }
        others.push((n.project_id, n.task_id, n.branch.trim().into()));
    }
    if !problems.is_empty() {
        return Ok(problems);
    }
    let db = h.db().lock().unwrap();
    let tx = db.unchecked_transaction().map_err(err)?;
    let now = crate::now();
    let queue = match &open {
        Some((id, _)) => {
            tx.execute("UPDATE ai_queue SET max_task = ?2, max_total = ?3 WHERE id = ?1", params![id, max_task, max_total]).map_err(err)?;
            *id
        }
        None => {
            tx.execute("UPDATE ai_queue SET status = 'closed'", []).map_err(err)?;
            tx.execute("INSERT INTO ai_queue (status, max_task, max_total, created_at) VALUES ('running', ?1, ?2, ?3)", params![max_task, max_total, now]).map_err(err)?;
            tx.last_insert_rowid()
        }
    };
    for n in new {
        let i = Item::from(n);
        tx.execute(
            "INSERT INTO ai_queue_items (queue, pos, project_id, task_id, title, notes, model, prompt, branch, base, flow, created_at)
             VALUES (?1, (SELECT COALESCE(MAX(pos), 0) + 1 FROM ai_queue_items WHERE queue = ?1), ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![queue, i.project_id, i.task_id, i.title, i.notes, i.model.trim(), i.prompt, i.branch, i.base, serde_json::to_string(&i.flow).map_err(|e| e.to_string())?, now],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(problems)
}

/// Não começa outra. A que está em andamento termina, a menos que `now`: aí devolve as que devem parar.
pub fn hold(h: &impl Host, gate: &Gate, now: bool) -> Result<Vec<String>, String> {
    let _turn = gate.turn.lock().unwrap();
    let db = h.db().lock().unwrap();
    let Some(queue) = current(&db)? else { return Ok(Vec::new()) };
    pause(&db, queue.id, "person", "")?;
    Ok(if now { items(&db, queue.id)?.into_iter().filter(Item::going).filter_map(|i| i.session_id).collect() } else { Vec::new() })
}

pub fn resume(h: &impl Host, gate: &Gate) -> Result<(), String> {
    let _turn = gate.turn.lock().unwrap();
    let db = h.db().lock().unwrap();
    let Some(queue) = current(&db)?.filter(|q| q.status == "paused") else { return Ok(()) };
    for item in items(&db, queue.id)?.iter().filter(|i| i.stuck()) {
        db.execute("UPDATE ai_queue_items SET retry = 1 WHERE id = ?1", [item.id]).map_err(err)?;
    }
    db.execute("UPDATE ai_queue SET status = 'running', why = '', error = '' WHERE id = ?1", [queue.id]).map(|_| ()).map_err(err)
}

/// Tira uma que não começou, ou desiste de tentar de novo a que parou por um problema geral.
pub fn remove(h: &impl Host, gate: &Gate, item: i64) -> Result<(), String> {
    let _turn = gate.turn.lock().unwrap();
    let db = h.db().lock().unwrap();
    let Some(queue) = current(&db)? else { return Ok(()) };
    match items(&db, queue.id)?.iter().find(|i| i.id == item) {
        Some(i) if i.state == "waiting" => db.execute("DELETE FROM ai_queue_items WHERE id = ?1", [item]).map(|_| ()).map_err(err),
        Some(i) if i.stuck() => db.execute("UPDATE ai_queue_items SET state = 'left' WHERE id = ?1", [item]).map(|_| ()).map_err(err),
        Some(_) => Err(ts!("Esta tarefa já começou. Pare-a pela conversa.", "This task has already started. Stop it from the conversation.").into()),
        None => Ok(()),
    }
}

/// Troca de lugar com a vizinha que também ainda espera.
pub fn shift(h: &impl Host, gate: &Gate, item: i64, up: bool) -> Result<(), String> {
    let _turn = gate.turn.lock().unwrap();
    let db = h.db().lock().unwrap();
    let Some(queue) = current(&db)? else { return Ok(()) };
    let waiting: Vec<i64> = items(&db, queue.id)?.into_iter().filter(|i| i.state == "waiting").map(|i| i.id).collect();
    let Some(at) = waiting.iter().position(|i| *i == item) else { return Ok(()) };
    let Some(other) = (if up { at.checked_sub(1) } else { Some(at + 1) }).and_then(|i| waiting.get(i)) else { return Ok(()) };
    let pos = |id: i64| db.query_row("SELECT pos FROM ai_queue_items WHERE id = ?1", [id], |r| r.get::<_, i64>(0)).map_err(err);
    // Lidas antes: dentro do UPDATE, a segunda linha já veria a primeira mudada.
    let (here, there) = (pos(item)?, pos(*other)?);
    db.execute("UPDATE ai_queue_items SET pos = CASE id WHEN ?1 THEN ?4 ELSE ?3 END WHERE id IN (?1, ?2)", params![item, other, here, there]).map(|_| ()).map_err(err)
}

pub fn set_limits(h: &impl Host, gate: &Gate, max_task: f64, max_total: f64) -> Result<(), String> {
    limits_ok(max_task, max_total)?;
    let _turn = gate.turn.lock().unwrap();
    h.db().lock().unwrap().execute("UPDATE ai_queue SET max_task = ?1, max_total = ?2 WHERE status IN ('running', 'paused')", params![max_task, max_total]).map(|_| ()).map_err(err)
}

/// Tira a fila da tela. As tarefas que não começaram continuam no quadro, e os trabalhos, onde estão.
pub fn close(h: &impl Host, gate: &Gate) -> Result<(), String> {
    let _turn = gate.turn.lock().unwrap();
    let db = h.db().lock().unwrap();
    let Some(queue) = current(&db)? else { return Ok(()) };
    if queue.status == "running" || items(&db, queue.id)?.iter().any(Item::going) {
        return Err(ts!("A fila ainda está trabalhando. Pare-a antes de encerrar.", "The queue is still working. Stop it before closing.").into());
    }
    db.execute("UPDATE ai_queue SET status = 'closed' WHERE id = ?1", [queue.id]).map(|_| ()).map_err(err)
}

#[derive(Debug, Serialize)]
pub struct View {
    #[serde(flatten)]
    queue: Queue,
    /// O que os trabalhos informaram até agora.
    cost: f64,
    items: Vec<Item>,
}

pub fn view(db: &Connection) -> Result<Option<View>, String> {
    let Some(queue) = current(db)? else { return Ok(None) };
    let items = items(db, queue.id)?;
    Ok(Some(View { cost: items.iter().map(|i| i.cost).sum(), queue, items }))
}

// Comandos -----------------------------------------------------------------------------------------

#[tauri::command]
pub async fn task_queue(app: State<'_, App>) -> Result<Option<View>, String> {
    blocking(app, |a| view(&a.db.lock().unwrap())).await
}

/// Devolve o que impede cada tarefa. Com algum problema, nenhuma entra.
#[tauri::command]
pub async fn task_queue_add(app: State<'_, App>, items: Vec<New>, max_task: f64, max_total: f64) -> Result<Vec<Problem>, String> {
    blocking(app, move |a| {
        a.ready()?;
        let ids: Vec<i64> = items.iter().map(|i| i.task_id).collect();
        let open: Vec<Problem> = sessions::views(&a, |s, _| s.task_id.is_some_and(|t| ids.contains(&t)))?
            .into_iter()
            .filter(|v| v.work.stages.off.step != work::Step::Done)
            .filter_map(|v| v.task_id)
            .map(|task_id| Problem { task_id, text: ts!("Esta tarefa já tem um trabalho aberto.", "This task already has an open work.").into() })
            .collect();
        if !open.is_empty() {
            return Ok(open);
        }
        let problems = add(&a, &a.task_queue, &items, max_task, max_total)?;
        if problems.is_empty() {
            go_on(&a);
        }
        Ok(problems)
    })
    .await
}

#[tauri::command]
pub async fn task_queue_pause(app: State<'_, App>) -> Result<(), String> {
    blocking(app, |a| hold(&a, &a.task_queue, false).map(|_| a.told())).await
}

#[tauri::command]
pub async fn task_queue_stop(app: State<'_, App>) -> Result<(), String> {
    blocking(app, |a| {
        for id in hold(&a, &a.task_queue, true)? {
            a.work_talks.cancel(&id);
        }
        a.told();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn task_queue_resume(app: State<'_, App>) -> Result<(), String> {
    blocking(app, |a| {
        resume(&a, &a.task_queue)?;
        a.told();
        go_on(&a);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn task_queue_remove(app: State<'_, App>, item: i64) -> Result<(), String> {
    blocking(app, move |a| remove(&a, &a.task_queue, item).map(|_| a.told())).await
}

#[tauri::command]
pub async fn task_queue_move(app: State<'_, App>, item: i64, up: bool) -> Result<(), String> {
    blocking(app, move |a| shift(&a, &a.task_queue, item, up).map(|_| a.told())).await
}

#[tauri::command]
pub async fn task_queue_limits(app: State<'_, App>, max_task: f64, max_total: f64) -> Result<(), String> {
    blocking(app, move |a| set_limits(&a, &a.task_queue, max_task, max_total).map(|_| a.told())).await
}

#[tauri::command]
pub async fn task_queue_close(app: State<'_, App>) -> Result<(), String> {
    blocking(app, |a| close(&a, &a.task_queue).map(|_| a.told())).await
}

#[cfg(all(test, target_os = "linux"))]
#[path = "task_queue_tests.rs"]
mod tests;
