//! A conversa de um trabalho: a IA responde dentro do app, e o app decide pelo que ela disse e pelo que
//! está na pasta em que pé a tarefa está. Na dúvida, nunca diz que terminou.
//!
//! A conversa roda com a proteção do Claude Code e nunca recebe acesso total. Quem faz o commit é o app.

use crate::ai::Tool;
use crate::ai_sessions::{self as sessions, AiSessionRecord};
use crate::claude_talk::{self as engine, as_answer, uuid, Activity, Call, Live, Lives, IDLE, NO_TOOLS};
use crate::git::Repo;
use crate::harness::history::{self, Message};
use crate::quota::Quota;
use crate::runner::Runner;
use crate::work::{self, Check, Work};
use crate::{blocking, task_queue, tasks, work_start, App};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Emitter, State};

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS ai_session_talks (
        session_id TEXT PRIMARY KEY,
        claude TEXT NOT NULL UNIQUE,
        status TEXT NOT NULL,
        why TEXT NOT NULL DEFAULT '',
        summary TEXT NOT NULL DEFAULT '',
        error TEXT NOT NULL DEFAULT '',
        pending TEXT NOT NULL DEFAULT '',
        cost REAL NOT NULL DEFAULT 0,
        code TEXT NOT NULL DEFAULT '',
        updated_at INTEGER NOT NULL,
        unpriced INTEGER NOT NULL DEFAULT 0
    );";

/// Uma suíte que passa disto está presa em alguma coisa.
const TESTS_LIMIT: Duration = Duration::from_secs(30 * 60);
/// O que se guarda da saída dos testes enquanto rodam: o fim é o que importa.
const TESTS_KEPT: usize = 1024 * 1024;

const OPEN: &str = "<task-status>";
const CLOSE: &str = "</task-status>";
/// O texto que passou na prova com a IA de verdade (docs/plano-tarefas-com-ia.md).
const NOTE: &str = r#"You are working on one task of this project for a person who is not watching. Work only inside this folder. Do not commit, push or change branches: the app does that. Change files with the editing tools: shell scripts that write files may be denied, and nobody can approve them here. If something essential is missing or ambiguous, ask in plain text instead of guessing.
End EVERY reply with exactly one block, as the very last thing, on its own lines:
<task-status>
{"state":"done|question|blocked","summary":"...","commit":"..."}
</task-status>
done: the task is complete. question: you need an answer from the person before going on. blocked: something outside your control stops you. summary: for done, what changed in the WHOLE task so far (not only in this reply), how, and what was left out; otherwise what you need. commit: only for done with changed files, a one-line commit message for everything not committed yet, in the style of this repository's history. Valid JSON, in the language of the person. Never mention the block."#;

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

// O bloco final ------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    Done,
    Question,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Block {
    pub state: Said,
    pub summary: String,
    #[serde(default)]
    pub commit: String,
}

/// O que vem antes do bloco e o bloco, se ele é mesmo a última coisa do texto. A IA pode citar um no
/// meio, ou dentro do próprio resumo: vale o que se lê inteiro até o fim.
fn split(text: &str) -> Option<(&str, Block)> {
    let body = text.trim_end().strip_suffix(CLOSE)?;
    body.rmatch_indices(OPEN).find_map(|(at, _)| {
        let block: Block = serde_json::from_str(body[at + OPEN.len()..].trim()).ok()?;
        (!block.summary.trim().is_empty()).then_some((&text[..at], block))
    })
}

pub fn read_block(text: &str) -> Option<Block> {
    split(text).map(|(_, block)| block)
}

/// A resposta como a pessoa a lê.
fn shown(text: &str) -> String {
    match split(text) {
        Some((before, block)) if before.trim().is_empty() => block.summary,
        Some((before, _)) => before.trim_end().into(),
        None => text.into(),
    }
}

/// O texto que ainda está chegando: esconde também um bloco pela metade.
fn shown_live(text: &str) -> String {
    let cut = match text.rfind(OPEN) {
        Some(at) if !text[at..].contains(CLOSE) || split(text).is_some() => at,
        _ => (2..OPEN.len()).rev().find(|n| text.ends_with(&OPEN[..*n])).map_or(text.len(), |n| text.len() - n),
    };
    text[..cut].trim_end().into()
}

// O que fica guardado ------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Talk {
    pub session_id: String,
    #[serde(skip)]
    pub claude: String,
    /// running, checking (o app roda os passos), waiting, done, failed, canceled, interrupted ou terminal.
    pub status: String,
    /// waiting: question, blocked, unclear ou moved. done: confirm. failed: tests, commit, budget, time, quota, login ou service.
    /// "moved" também acompanha uma resposta que parou: a IA mexeu no histórico do Git.
    pub why: String,
    /// O da tarefa inteira, nas palavras da IA.
    pub summary: String,
    pub error: String,
    /// A mensagem que ainda não teve resposta.
    pub pending: String,
    /// O Claude Code informa o total da conversa, não o de cada resposta.
    pub cost: f64,
    /// A última resposta parou sem dizer quanto gastou: `cost` está menor do que o real.
    #[serde(skip)]
    pub unpriced: bool,
    /// O código em que os passos ao terminar já rodaram e passaram.
    #[serde(skip)]
    pub code: String,
    pub updated_at: i64,
}

/// Ao abrir o app nada está rodando. Nada é reenviado.
pub fn prepare(db: &Connection) -> Result<(), String> {
    db.execute_batch(SCHEMA).map_err(err)?;
    if db.prepare("SELECT unpriced FROM ai_session_talks").is_err() {
        db.execute("ALTER TABLE ai_session_talks ADD COLUMN unpriced INTEGER NOT NULL DEFAULT 0", []).map_err(err)?;
    }
    db.execute("UPDATE ai_session_talks SET status = 'interrupted', unpriced = 1 WHERE status IN ('running', 'checking')", []).map_err(err)?;
    db.execute("UPDATE ai_session_talks SET status = 'waiting', why = 'unclear', pending = '' WHERE status = 'terminal'", []).map(|_| ()).map_err(err)
}

pub fn find(db: &Connection, id: &str) -> Result<Option<Talk>, String> {
    db.query_row("SELECT session_id, claude, status, why, summary, error, pending, cost, code, updated_at, unpriced FROM ai_session_talks WHERE session_id = ?1", [id], |r| {
        Ok(Talk {
            session_id: r.get(0)?,
            claude: r.get(1)?,
            status: r.get(2)?,
            why: r.get(3)?,
            summary: r.get(4)?,
            error: r.get(5)?,
            pending: r.get(6)?,
            cost: r.get(7)?,
            code: r.get(8)?,
            updated_at: r.get(9)?,
            unpriced: r.get(10)?,
        })
    })
    .optional()
    .map_err(err)
}

pub fn get(db: &Connection, id: &str) -> Result<Talk, String> {
    find(db, id)?.ok_or_else(|| ts!("Este trabalho não tem conversa no app.", "This work has no conversation in the app.").into())
}

/// `code`: como a pasta estava antes de a IA começar.
pub fn create(db: &Connection, id: &str, message: &str, code: &str) -> Result<(), String> {
    db.execute(
        "INSERT INTO ai_session_talks (session_id, claude, status, pending, code, updated_at) VALUES (?1, ?2, 'canceled', ?3, ?4, ?5)",
        params![id, uuid(), message, code, crate::now()],
    )
    .map(|_| ())
    .map_err(err)
}

/// O conteúdo é o mesmo, agora num commit: os passos que já passaram continuam valendo.
pub fn committed(db: &Connection, id: &str, before: &str, after: &str) -> Result<(), String> {
    db.execute("UPDATE ai_session_talks SET code = ?3 WHERE session_id = ?1 AND code = ?2", params![id, before, after]).map_err(err)?;
    db.execute("UPDATE ai_session_talks SET why = '' WHERE session_id = ?1 AND status = 'done' AND why = 'confirm'", [id]).map(|_| ()).map_err(err)
}

pub fn forget(db: &Connection, id: &str) -> Result<(), String> {
    db.execute("DELETE FROM ai_session_talks WHERE session_id = ?1", [id]).map(|_| ()).map_err(err)
}

pub fn forget_project(db: &Connection, project: i64) -> Result<(), String> {
    db.execute("DELETE FROM ai_session_talks WHERE session_id IN (SELECT id FROM ai_agent_sessions WHERE project_id = ?1)", [project]).map(|_| ()).map_err(err)
}

// O cartão -----------------------------------------------------------------------------------------

/// A IA começou, ou a pessoa pediu ajustes: o cartão vai para "em andamento" de onde estiver.
pub fn card_starts(db: &Connection, id: &str, now: i64) -> Result<(), String> {
    let (s, w) = (sessions::get_session(db, id)?, work::load(db, id)?);
    let Some(task) = s.task_id.filter(|t| w.advance && tasks::exists(db, *t)) else { return Ok(()) };
    if tasks::status_of(db, task) != Some(tasks::DOING) {
        tasks::move_to(db, task, tasks::DOING, None, now)?;
    }
    work::change(db, id, |w| w.card = Some(tasks::DOING))
}

/// Leva o cartão adiante, se ele ainda está onde o app o deixou: a mão da pessoa vale mais.
pub fn card_goes(db: &Connection, id: &str, to: i64, now: i64) -> Result<bool, String> {
    let (s, w) = (sessions::get_session(db, id)?, work::load(db, id)?);
    let Some(task) = s.task_id.filter(|_| w.advance) else { return Ok(false) };
    let at = tasks::status_of(db, task);
    if at.is_none() || at != w.card || at == Some(to) {
        return Ok(false);
    }
    tasks::move_to(db, task, to, None, now)?;
    work::change(db, id, |w| w.card = Some(to))?;
    Ok(true)
}

// A chamada ----------------------------------------------------------------------------------------

#[derive(Clone)]
pub struct Launch {
    pub claude: Tool,
    pub runner: Runner,
    /// A pasta do trabalho, como quem executa a vê e como o app a vê.
    pub dir: String,
    pub host: String,
    /// Onde o Claude Code guarda o histórico.
    pub home: PathBuf,
    /// É a pasta do próprio projeto: a pessoa também pode ter mexido nela.
    pub shared: bool,
    /// O pedido traz texto de outras pessoas.
    pub from_issue: bool,
    /// A pasta com as capturas da tarefa, quando há: a IA só as abre com esta permissão.
    pub images: Option<String>,
    pub idle: Duration,
    pub tests_limit: Duration,
}

/// De onde cada linguagem baixa dependências. Só o que o projeto usa é liberado, e só a pedido.
pub fn registries(root: &Path) -> Vec<String> {
    let has = |names: &[&str]| names.iter().any(|n| root.join(n).is_file());
    let mut out: Vec<&str> = Vec::new();
    if has(&["package.json"]) {
        out.push("registry.npmjs.org");
        if has(&["yarn.lock"]) {
            out.push("registry.yarnpkg.com");
        }
    }
    if has(&["composer.json"]) {
        out.extend(["repo.packagist.org", "api.github.com", "codeload.github.com"]);
    }
    if has(&["requirements.txt", "pyproject.toml", "Pipfile"]) {
        out.extend(["pypi.org", "files.pythonhosted.org"]);
    }
    if has(&["go.mod"]) {
        out.extend(["proxy.golang.org", "sum.golang.org"]);
    }
    if has(&["Cargo.toml"]) {
        out.extend(["index.crates.io", "static.crates.io"]);
    }
    out.into_iter().map(String::from).collect()
}

fn protection(domains: &[String]) -> String {
    let mut all: serde_json::Value = serde_json::from_str(engine::SANDBOX).unwrap_or_default();
    if !domains.is_empty() {
        all["sandbox"]["network"] = serde_json::json!({ "allowedDomains": domains });
    }
    all.to_string()
}

pub fn args(model: &str, domains: &[String], claude: &str, resume: bool, budget: f64) -> Vec<String> {
    let mut all: Vec<String> = ["--strict-mcp-config", "--permission-mode", "acceptEdits", "--permission-prompts", "none", "--disallowedTools", NO_TOOLS].map(String::from).into();
    all.extend(["--settings".into(), protection(domains)]);
    if !model.is_empty() {
        all.extend(["--model".into(), model.into()]);
    }
    if budget > 0.0 {
        all.extend(["--max-budget-usd".into(), format!("{budget:.4}")]);
    }
    all.extend(["--append-system-prompt".into(), format!("{NOTE}\n{}", crate::i18n::reply_note())]);
    all.extend([if resume { "--resume" } else { "--session-id" }.into(), claude.into()]);
    all.extend(["-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages"].map(String::from));
    all
}

/// Roda o comando de teste da pessoa. `Err`: alguém mandou parar.
fn run_tests(launch: &Launch, command: &str, live: &Live) -> Result<(bool, String), &'static str> {
    let script = format!("exec 2>&1; {}{}\n{command}", crate::ai::prelude(), engine::INHERITED);
    let mut child = match engine::grouped(&launch.runner, &launch.dir, &script, &[]).spawn() {
        Ok(child) => child,
        Err(e) => return Ok((false, e.to_string())),
    };
    drop(child.stdin.take());
    let kept = Arc::new(Mutex::new(Vec::new()));
    let reader = child.stdout.take().map(|mut out| {
        let kept = kept.clone();
        std::thread::spawn(move || {
            let mut piece = [0u8; 16 * 1024];
            while let Ok(n) = out.read(&mut piece) {
                if n == 0 {
                    break;
                }
                let mut all = kept.lock().unwrap();
                all.extend_from_slice(&piece[..n]);
                let extra = all.len().saturating_sub(TESTS_KEPT);
                all.drain(..extra);
            }
        })
    });
    let started = Instant::now();
    let end = loop {
        if let Some(status) = live.stopped() {
            break Err(status);
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok((status.success(), String::new())),
            Ok(None) if started.elapsed() > launch.tests_limit => break Ok((false, tr!("Os testes passaram de {} minutos e foram parados.", "The tests took more than {} minutes and were stopped.", (launch.tests_limit.as_secs() / 60).max(1)))),
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => break Ok((false, e.to_string())),
        }
    };
    // Pelo grupo, também quando deu certo: um servidor aberto pelos testes não pode sobrar.
    crate::ai::kill(&mut child);
    if let Some(reader) = reader {
        let _ = reader.join();
    }
    let (ok, note) = end?;
    let text = String::from_utf8_lossy(&kept.lock().unwrap()).into_owned();
    Ok((ok, [text.trim_end(), note.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n")))
}

// Depois da resposta -------------------------------------------------------------------------------

struct Outcome {
    status: &'static str,
    why: &'static str,
    error: String,
    /// O código em que os passos passaram.
    code: Option<String>,
}

fn outcome(status: &'static str, why: &'static str) -> Outcome {
    Outcome { status, why, error: String::new(), code: None }
}

fn failed(why: &'static str, error: String) -> Outcome {
    Outcome { error, ..outcome("failed", why) }
}

/// A branch e o commit da pasta. `None`: não deu para ler.
fn position(repo: &Repo) -> Option<(String, String)> {
    Some((repo.changes().ok()?.branch, repo.head_sha().ok()?))
}

type Db = Arc<Mutex<Connection>>;

struct Turn<'a> {
    db: &'a Db,
    launch: &'a Launch,
    session: &'a AiSessionRecord,
    work: &'a Work,
    talk: &'a Talk,
    live: &'a Live,
    notify: &'a Notify,
}

impl Turn<'_> {
    fn repo(&self) -> Repo {
        Repo::at(self.launch.runner.clone(), self.launch.dir.clone())
    }

    /// Os passos que a pessoa escolheu para quando a IA termina. Não rodam de novo sobre o mesmo código.
    fn steps(&self, block: &Block) -> Result<Outcome, String> {
        let (repo, host) = (self.repo(), self.launch.host.as_str());
        let id = self.session.id.as_str();
        let steps = self.work.steps.clone().unwrap_or_default();
        let code = work::code_of(&repo, host)?;
        let waits = steps.commit && !repo.changes()?.files.is_empty();
        if code == self.talk.code {
            // Nada mudou desde então, mas um commit pode ainda estar esperando a pessoa.
            return Ok(outcome("done", if waits { "confirm" } else { "" }));
        }
        let command = steps.command.trim();
        if steps.tests && !command.is_empty() {
            self.db.lock().unwrap().execute("UPDATE ai_session_talks SET status = 'checking', updated_at = ?2 WHERE session_id = ?1", params![id, crate::now()]).map_err(err)?;
            *self.live.activity.lock().unwrap() = Activity { target: command.into(), started_at: crate::now(), ..Default::default() };
            self.tell();
            let mut stopped = None;
            let ran = work::checked_in(self.db, id, &repo, host, || match run_tests(self.launch, command, self.live) {
                Ok(ran) => Ok(ran),
                Err(status) => {
                    stopped = Some(status);
                    Err(String::new())
                }
            }, |(ok, output)| Some(Check { label: command.into(), ok: *ok, output: output.clone(), ..Default::default() }));
            if let Some(status) = stopped {
                return Ok(outcome(status, ""));
            }
            if !ran?.0 {
                return Ok(failed("tests", ts!("Os testes não passaram, então nada foi para commit.", "The tests did not pass, so nothing was committed.").into()));
            }
        }
        let after = work::code_of(&repo, host)?;
        if !waits {
            return Ok(Outcome { code: Some(after), ..outcome("done", "") });
        }
        // Na pasta do projeto não dá para saber quem mudou cada arquivo; e o que os testes deixaram para
        // trás não é o que a IA fez. Nos dois casos quem decide é a pessoa.
        if self.launch.shared || after != code {
            return Ok(Outcome { code: Some(after), ..outcome("done", "confirm") });
        }
        if let Some(status) = self.live.stopped() {
            return Ok(outcome(status, ""));
        }
        match work::commit_work(self.db, id, &repo, host, &self.session.branch, &message(self.session, self.work, block, &self.title())) {
            Ok(()) => Ok(Outcome { code: Some(work::code_of(&repo, host)?), ..outcome("done", "") }),
            Err(e) => Ok(failed("commit", tr!("O commit não foi feito: {}", "The commit was not made: {}", crate::ssh::cut(&crate::remote::redact(e.trim()), 600)))),
        }
    }

    fn title(&self) -> String {
        work::task_title(&self.db.lock().unwrap(), self.session.task_id).unwrap_or_default()
    }

    fn tell(&self) {
        let now = get(&self.db.lock().unwrap(), &self.session.id);
        if let Ok(talk) = now {
            (self.notify)(&talk);
        }
    }
}

fn message(s: &AiSessionRecord, w: &Work, block: &Block, task: &str) -> String {
    let line = block.commit.lines().map(str::trim).find(|l| !l.is_empty()).map(String::from).unwrap_or_else(|| work::title_of(s, w, Some(task)));
    crate::digest::cut(&crate::remote::hide_secrets(&line), 200)
}

/// Chamado a cada mudança de estado.
pub type Notify = Arc<dyn Fn(&Talk) + Send + Sync>;

#[derive(Clone, Default)]
pub struct WorkTalks {
    live: Lives<String>,
    /// A última cota que alguma resposta informou.
    quota: Arc<Mutex<Option<Quota>>>,
}

impl WorkTalks {
    pub fn any(&self) -> bool {
        self.live.any()
    }

    pub fn quota(&self) -> Option<Quota> {
        self.quota.lock().unwrap().clone()
    }

    /// A IA está respondendo, ou o app roda os passos dela.
    pub fn active(&self, id: &str) -> bool {
        self.live.lock().contains_key(id)
    }

    /// Os trabalhos em andamento de um projeto.
    pub fn of(&self, project: i64) -> Vec<String> {
        self.live.lock().iter().filter(|(_, l)| l.project == project).map(|(id, _)| id.clone()).collect()
    }

    pub fn activity(&self, id: &str) -> Option<Activity> {
        self.live.activity(id).map(|a| Activity { text: shown_live(&a.text), ..a })
    }

    pub fn cancel(&self, id: &str) {
        self.live.cancel(id);
    }

    pub fn cancel_project(&self, project: i64) {
        self.live.cancel_project(project);
    }

    pub fn shutdown(&self) {
        self.live.shutdown();
    }

    /// Manda uma mensagem. `ready` confere, já com a vez reservada, se a pasta está livre.
    pub fn say(&self, db: &Db, launch: Launch, id: &str, message: String, notify: Notify, ready: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let (session, live) = {
            let mut all = self.live.lock();
            let session = sessions::get_session(&db.lock().unwrap(), id)?;
            if all.contains_key(id) {
                return Err(ts!("A IA ainda está trabalhando nesta tarefa. Espere ou cancele.", "The AI is still working on this task. Wait or cancel.").into());
            }
            let live = Live::new(session.project_id);
            all.insert(id.to_string(), live.clone());
            (session, live)
        };
        let begun = ready().and_then(|_| {
            let db = db.lock().unwrap();
            let (talk, work) = (get(&db, id)?, work::load(&db, id)?);
            let now = crate::now();
            db.execute("UPDATE ai_session_talks SET status = 'running', why = '', error = '', pending = ?2, updated_at = ?3 WHERE session_id = ?1", params![id, message, now]).map_err(err)?;
            sessions::set_status(&db, id, "running")?;
            // Falar depois de "terminou" é pedir ajustes; responder a uma pergunta não mexe no cartão.
            if talk.status == "done" {
                let _ = card_starts(&db, id, now);
            }
            if let Some(task) = session.task_id.filter(|t| work.steps.as_ref().is_some_and(|s| s.timer) && !tasks::timer_running(&db) && tasks::exists(&db, *t)) {
                let _ = tasks::begin(&db, task, true, false, now);
            }
            Ok((talk, work))
        });
        let (talk, work) = match begun {
            Ok(begun) => begun,
            Err(e) => {
                self.live.lock().remove(id);
                return Err(e);
            }
        };
        let (db, all, quota) = (db.clone(), self.live.clone(), self.quota.clone());
        std::thread::spawn(move || {
            let turn = Turn { db: &db, launch: &launch, session: &session, work: &work, talk: &talk, live: &live, notify: &notify };
            turn.tell();
            let repo = turn.repo();
            let before = position(&repo);
            let resume = history::file(&launch.home, &talk.claude).is_some();
            let (domains, budget, minutes) = work.steps.as_ref().map(|s| (s.domains.clone(), s.budget, s.minutes)).unwrap_or_default();
            let mut all_args = args(&session.model, &domains, &talk.claude, resume, budget);
            if let Some(images) = &launch.images {
                all_args.splice(0..0, ["--add-dir".to_string(), images.clone()]);
            }
            let call = Call { claude: &launch.claude, dir: &launch.dir, args: all_args, idle: launch.idle, limit: (minutes > 0).then(|| Duration::from_secs(minutes as u64 * 60)), no_mentions: launch.from_issue };
            let end = engine::exchange(&call, &message, &live, &mut |_, _| {});
            if let Some(read) = live.quota.lock().unwrap().take() {
                *quota.lock().unwrap() = Some(read);
            }
            // O pedido para não mexer no Git é só um pedido: o app confere.
            let moved = before.is_none() || position(&repo) != before;
            let block = if end.status == "waiting" { read_block(&end.text) } else { None };
            let answered = end.status == "waiting";
            let result = match (&block, moved) {
                // O texto do teto só repete, em inglês, o que o motivo já diz.
                _ if !answered => Outcome { error: if end.fault == "budget" { String::new() } else { end.error }, ..outcome(end.status, if moved { "moved" } else { end.fault }) },
                (_, true) => outcome("waiting", "moved"),
                (None, _) => outcome("waiting", "unclear"),
                (Some(Block { state: Said::Question, .. }), _) => outcome("waiting", "question"),
                (Some(Block { state: Said::Blocked, .. }), _) => outcome("waiting", "blocked"),
                (Some(done), _) => turn.steps(done).unwrap_or_else(|e| failed("", crate::ssh::cut(&crate::remote::redact(e.trim()), 600))),
            };
            {
                // Nesta ordem de travas, como em `say`.
                let mut all = all.lock();
                let db = db.lock().unwrap();
                let now = crate::now();
                let summary = block.map(|b| crate::ssh::cut(crate::remote::hide_secrets(b.summary.trim()).as_str(), 6000));
                let _ = db.execute(
                    "UPDATE ai_session_talks SET status = ?2, why = ?3, error = ?4, summary = COALESCE(?5, summary), cost = COALESCE(?6, cost), code = COALESCE(?7, code), pending = CASE WHEN ?8 THEN '' ELSE pending END, updated_at = ?9, unpriced = ?10 WHERE session_id = ?1",
                    params![session.id, result.status, result.why, result.error, summary, end.cost, result.code, answered, now, end.cost.is_none()],
                );
                let _ = sessions::set_status(&db, &session.id, if result.status == "done" { "done" } else { "waiting" });
                if result.status == "done" {
                    let _ = card_goes(&db, &session.id, tasks::REVIEW, now);
                }
                if let Some(task) = session.task_id.filter(|_| work.steps.as_ref().is_some_and(|s| s.timer)) {
                    let _ = tasks::stop_timer_of(&db, task, now);
                }
                all.remove(&session.id);
            }
            turn.tell();
        });
        Ok(())
    }
}

/// O que "Tentar de novo" manda: a mesma mensagem, ou um pedido para continuar se ela já tinha chegado.
pub fn again(talk: &Talk, home: &Path) -> Result<String, String> {
    let go_on = ts!("Continue de onde parou.", "Continue where you left off.");
    if talk.pending.is_empty() {
        // A resposta veio, mas o app fechou (ou foi parado) no meio dos testes ou do commit.
        return if matches!(talk.status.as_str(), "canceled" | "interrupted" | "failed") { Ok(go_on.into()) } else { Err(ts!("Não há mensagem para mandar de novo.", "There is no message to send again.").into()) };
    }
    let arrived = history::read(home, &talk.claude).is_some_and(|m| history::received(&m, &talk.pending));
    Ok(if arrived { go_on.into() } else { talk.pending.clone() })
}

// Comandos -----------------------------------------------------------------------------------------

/// Dá para conversar no app: a proteção do Claude Code funciona aqui, e ele roda direto no sistema.
pub fn supported() -> bool {
    cfg!(target_os = "linux") && crate::harness::sandbox() && crate::ai::find_tool("claude").is_some()
}

fn launch(a: &App, id: &str) -> Result<(AiSessionRecord, Launch), String> {
    let (s, at) = sessions::resolve_session_worktree(a, id)?;
    if !cfg!(target_os = "linux") || !crate::harness::sandbox() {
        return Err(ts!("A proteção dos comandos não funciona neste computador. Continue no terminal.", "The command protection does not work on this computer. Continue in the terminal.").into());
    }
    let claude = crate::ai::find_tool("claude").ok_or(ts!("O Claude Code não foi encontrado.", "Claude Code was not found."))?;
    let shared = sessions::at_home(&a.repo(s.project_id)?, &s.worktree_path);
    let from_issue = {
        let db = a.db.lock().unwrap();
        work::load(&db, id)?.issue.is_some() || s.task_id.is_some_and(|t| tasks::from_issue(&db, t))
    };
    let images = s.task_id.filter(|t| !crate::task_images::list(&a.data_dir, *t).is_empty()).map(|t| crate::task_images::dir(&a.data_dir, t).to_string_lossy().into_owned());
    let launch = Launch { images, claude, runner: at.runner, dir: at.exec_dir, host: at.host_dir, home: history::claude_home(), shared, from_issue, idle: IDLE, tests_limit: TESTS_LIMIT };
    Ok((s, launch))
}

#[derive(Clone, Serialize)]
struct Changed {
    id: String,
    project: i64,
    title: String,
    status: String,
    why: String,
    /// A fila está andando e avisa por ela no fim.
    queued: bool,
}

pub fn say(a: &App, id: &str, text: String) -> Result<(), String> {
    let (s, launch) = launch(a, id)?;
    if in_terminal(a, id)? {
        return Err(ts!("Esta conversa está aberta no terminal. Feche-o para continuar aqui.", "This conversation is open in the terminal. Close it to continue here.").into());
    }
    let shared = launch.shared;
    let title = {
        let db = a.db.lock().unwrap();
        work::title_of(&s, &work::load(&db, id)?, work::task_title(&db, s.task_id).as_deref())
    };
    let (handle, project, app) = (a.handle.clone(), s.project_id, a.clone());
    let notify: Notify = Arc::new(move |t: &Talk| {
        let queued = task_queue::speaks_for(&app.db.lock().unwrap(), &t.session_id);
        let _ = handle.emit("work-talk", Changed { queued, id: t.session_id.clone(), project, title: title.clone(), status: t.status.clone(), why: t.why.clone() });
        let _ = handle.emit("tasks-changed", ());
        if t.status == "waiting" {
            let name = app.project(project).map(|p| p.name).unwrap_or_default();
            app.remote.ask_news(project, &t.session_id, t.updated_at, &name);
        }
        task_queue::talked(&app, t);
    });
    a.work_talks.say(&a.db, launch, id, text, notify, || if shared { work_start::free(a, project, id) } else { Ok(()) })
}

/// Uma mensagem da pessoa, pela tela ou pelo celular.
pub(crate) fn answer(a: &App, id: &str, text: &str) -> Result<(), String> {
    let text = as_answer(text);
    if text.is_empty() {
        return Err(ts!("Escreva uma mensagem.", "Write a message.").into());
    }
    let talk = get(&a.db.lock().unwrap(), id)?;
    if history::file(&history::claude_home(), &talk.claude).is_none() {
        return Err(ts!("O Claude Code não tem esta conversa. Se o pedido ainda não chegou a ele, use Tentar de novo; senão, comece outro trabalho nesta tarefa.", "Claude Code does not have this conversation. If the request has not reached it yet, use Try again; otherwise, start another work on this task.").into());
    }
    say(a, id, text)
}

/// A conversa foi passada para o terminal, e ele continua aberto.
fn in_terminal(a: &App, id: &str) -> Result<bool, String> {
    let marked = get(&a.db.lock().unwrap(), id)?.status == "terminal";
    Ok(marked && a.terminals.works().iter().any(|w| w == id))
}

/// Com o terminal já fechado, o que aconteceu lá o app não sabe: a vez é da pessoa.
pub fn settled(a: &App, talk: Talk) -> Talk {
    if talk.status == "terminal" && !a.terminals.works().contains(&talk.session_id) {
        return Talk { status: "waiting".into(), why: "unclear".into(), pending: String::new(), ..talk };
    }
    talk
}

#[derive(Serialize)]
pub struct View {
    talk: Talk,
    messages: Vec<Message>,
    /// Falso: o Claude Code não tem (ou não tem mais) esta conversa.
    history: bool,
    activity: Option<Activity>,
}

#[tauri::command]
pub async fn ai_talk(app: State<'_, App>, id: String) -> Result<View, String> {
    blocking(app, move |a| {
        let activity = a.work_talks.activity(&id);
        let talk = settled(&a, get(&a.db.lock().unwrap(), &id)?);
        let messages = history::read(&history::claude_home(), &talk.claude);
        let history = messages.is_some();
        let messages = messages.unwrap_or_default().into_iter().map(|m| if m.role == "ai" { Message { text: shown(&m.text), ..m } } else { m }).collect();
        Ok(View { talk, messages, history, activity })
    })
    .await
}

#[tauri::command]
pub async fn ai_talk_send(app: State<'_, App>, id: String, text: String) -> Result<(), String> {
    blocking(app, move |a| answer(&a, &id, &text)).await
}

#[tauri::command]
pub async fn ai_talk_retry(app: State<'_, App>, id: String) -> Result<(), String> {
    blocking(app, move |a| {
        let talk = get(&a.db.lock().unwrap(), &id)?;
        say(&a, &id, again(&talk, &history::claude_home())?)
    })
    .await
}

#[tauri::command]
pub async fn ai_talk_cancel(app: State<'_, App>, id: String) -> Result<(), String> {
    blocking(app, move |a| {
        a.work_talks.cancel(&id);
        Ok(())
    })
    .await
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Passa a conversa para o terminal, com a mesma proteção. Lá a pessoa autoriza o que ficar de fora.
#[tauri::command]
pub async fn ai_talk_terminal(app: State<'_, App>, id: String) -> Result<String, String> {
    blocking(app, move |a| {
        let (s, launch) = launch(&a, &id)?;
        let (talk, work) = {
            let db = a.db.lock().unwrap();
            (get(&db, &id)?, work::load(&db, &id)?)
        };
        if history::file(&launch.home, &talk.claude).is_none() {
            return Err(ts!("Esta conversa ainda não começou no Claude Code.", "This conversation has not started in Claude Code yet.").into());
        }
        if a.work_talks.active(&id) {
            return Err(ts!("Espere a resposta terminar, ou cancele, antes de abrir no terminal.", "Wait for the answer to finish, or cancel it, before opening in the terminal.").into());
        }
        if launch.shared {
            work_start::free(&a, s.project_id, &id)?;
        }
        a.db.lock().unwrap().execute("UPDATE ai_session_talks SET status = 'terminal', why = '', error = '' WHERE session_id = ?1", [&id]).map_err(err)?;
        let model = if s.model.is_empty() { String::new() } else { format!(" --model {}", quoted(&s.model)) };
        let domains = work.steps.map(|s| s.domains).unwrap_or_default();
        // Antes de `--settings`: `--add-dir` aceita vários valores e engoliria o que viesse solto depois.
        let images = launch.images.as_deref().map(|d| format!(" --add-dir {}", quoted(d))).unwrap_or_default();
        Ok(format!("{}{images} --settings {}{model} --resume {}", quoted(&launch.claude.path), quoted(&protection(&domains)), talk.claude))
    })
    .await
}

#[cfg(all(test, target_os = "linux"))]
#[path = "work_talk_tests.rs"]
mod tests;
