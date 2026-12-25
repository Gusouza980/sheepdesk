//! O que as rotinas guardam no banco deste computador. Nada disto sai daqui.
//!
//! Uma execução só grava o resultado se a linha dela ainda estiver em `running`: apagar, desligar ou
//! editar a rotina tira a linha desse estado na mesma transação.

use crate::digest::{armed, due, load_key, store_key, Clock};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS routines (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, kind TEXT NOT NULL, projects TEXT NOT NULL, days INTEGER NOT NULL, at INTEGER NOT NULL,
  ai INTEGER NOT NULL, provider TEXT NOT NULL, model TEXT NOT NULL, effort TEXT NOT NULL, switch_ai INTEGER NOT NULL, prompt TEXT NOT NULL, enabled INTEGER NOT NULL, paused INTEGER NOT NULL DEFAULT 0,
  fails INTEGER NOT NULL DEFAULT 0, last_day INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS routine_runs (id INTEGER PRIMARY KEY AUTOINCREMENT, routine_id INTEGER NOT NULL, project_id INTEGER NOT NULL, batch INTEGER NOT NULL, manual INTEGER NOT NULL, status TEXT NOT NULL,
  attention INTEGER NOT NULL DEFAULT 0, summary TEXT NOT NULL DEFAULT '', answer TEXT NOT NULL DEFAULT '', facts TEXT NOT NULL DEFAULT '', queued_at INTEGER NOT NULL, started_at INTEGER, ended_at INTEGER,
  provider TEXT NOT NULL DEFAULT '', model TEXT NOT NULL DEFAULT '', tokens INTEGER NOT NULL DEFAULT 0, cost REAL NOT NULL DEFAULT 0, estimated INTEGER NOT NULL DEFAULT 0, dismissed INTEGER NOT NULL DEFAULT 0, task_id INTEGER);
CREATE INDEX IF NOT EXISTS routine_runs_of ON routine_runs (routine_id, project_id, id);
CREATE TABLE IF NOT EXISTS routine_marks (routine_id INTEGER NOT NULL, project_id INTEGER NOT NULL, keys TEXT NOT NULL, ai INTEGER NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (routine_id, project_id));
CREATE TABLE IF NOT EXISTS routine_ai (run_id INTEGER PRIMARY KEY, at INTEGER NOT NULL);";

/// Execuções guardadas por rotina.
const KEEP: i64 = 100;
/// Falhas seguidas que pausam.
pub const MAX_FAILS: i64 = 3;
const LIMITS: &str = "routines-limits";
const SEEN: &str = "routines-digest";

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Deps,
    Errors,
    Week,
    Review,
    Free,
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::Deps => "deps",
            Kind::Errors => "errors",
            Kind::Week => "week",
            Kind::Review => "review",
            Kind::Free => "free",
        }
    }

    fn of(id: &str) -> Kind {
        match id {
            "deps" => Kind::Deps,
            "errors" => Kind::Errors,
            "week" => Kind::Week,
            "review" => Kind::Review,
            _ => Kind::Free,
        }
    }

    /// Sem IA estes não têm resultado.
    pub fn needs_ai(self) -> bool {
        !matches!(self, Kind::Deps | Kind::Errors)
    }
}

/// O que a pessoa escolhe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub name: String,
    pub kind: Kind,
    pub projects: Vec<i64>,
    /// Um bit por dia da semana; o bit 0 é a segunda.
    pub days: u8,
    /// Minutos desde a meia-noite.
    pub at: u32,
    pub ai: bool,
    pub provider: String,
    pub model: String,
    pub effort: String,
    /// Com a cota esgotada, usar a IA alternativa das configurações.
    pub switch_ai: bool,
    pub prompt: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Routine {
    pub id: i64,
    #[serde(flatten)]
    pub what: Draft,
    pub enabled: bool,
    /// Parou sozinha depois de falhar seguidas vezes.
    pub paused: bool,
    #[serde(skip)]
    pub last_day: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub ai_per_day: u32,
    pub minutes: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { ai_per_day: 5, minutes: 10 }
    }
}

pub fn limits(db: &Connection) -> Limits {
    load_key(db, LIMITS).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn set_limits(db: &Connection, l: Limits) -> Result<(), String> {
    if l.ai_per_day > 50 {
        return Err(ts!("O teto vai de 0 a 50 execuções por dia", "The cap goes from 0 to 50 runs per day").into());
    }
    if !(1..=20).contains(&l.minutes) {
        return Err(ts!("A duração vai de 1 a 20 minutos", "The duration goes from 1 to 20 minutes").into());
    }
    store_key(db, LIMITS, &serde_json::to_string(&l).map_err(|e| e.to_string())?)
}

/// 0 é segunda. O número corrido do dia é o dia juliano.
fn weekday(day_no: i64) -> i64 {
    day_no.rem_euclid(7)
}

fn on_day(days: u8, day_no: i64) -> bool {
    days >> weekday(day_no) & 1 == 1
}

/// Confere e arruma o que veio da tela.
pub fn check(db: &Connection, mut d: Draft) -> Result<Draft, String> {
    d.name = d.name.trim().chars().take(80).collect();
    d.prompt = d.prompt.trim().chars().take(4000).collect();
    if d.name.is_empty() {
        return Err(ts!("Dê um nome à rotina", "Give the routine a name").into());
    }
    if d.days & 0x7f == 0 {
        return Err(ts!("Escolha pelo menos um dia da semana", "Choose at least one day of the week").into());
    }
    d.days &= 0x7f;
    if d.at >= 24 * 60 {
        return Err(ts!("Horário inválido", "Invalid time").into());
    }
    let mut seen = BTreeSet::new();
    d.projects.retain(|p| seen.insert(*p));
    if d.projects.is_empty() {
        return Err(ts!("Escolha pelo menos um projeto", "Choose at least one project").into());
    }
    for p in &d.projects {
        crate::db::get(db, *p).map_err(|_| ts!("Um dos projetos não existe mais", "One of the projects no longer exists"))?;
    }
    d.ai |= d.kind.needs_ai();
    match d.kind {
        // Só o Claude Code sabe ler dentro da jaula.
        Kind::Free => {
            d.provider = "claude-cli".into();
            d.switch_ai = false;
            if d.prompt.is_empty() {
                return Err(ts!("Escreva o que a IA deve verificar", "Write what the AI should check").into());
            }
        }
        _ => d.prompt.clear(),
    }
    if d.ai {
        crate::ai::provider(&d.provider)?;
    } else {
        d.switch_ai = false;
    }
    Ok(d)
}

const FIELDS: &str = "id, name, kind, projects, days, at, ai, provider, model, effort, switch_ai, prompt, enabled, paused, last_day";

fn routine_row(r: &Row) -> rusqlite::Result<Routine> {
    Ok(Routine {
        id: r.get(0)?,
        what: Draft {
            name: r.get(1)?,
            kind: Kind::of(&r.get::<_, String>(2)?),
            projects: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
            days: r.get(4)?,
            at: r.get(5)?,
            ai: r.get(6)?,
            provider: r.get(7)?,
            model: r.get(8)?,
            effort: r.get(9)?,
            switch_ai: r.get(10)?,
            prompt: r.get(11)?,
        },
        enabled: r.get(12)?,
        paused: r.get(13)?,
        last_day: r.get(14)?,
    })
}

pub fn list(db: &Connection) -> Result<Vec<Routine>, String> {
    let mut st = db.prepare(&format!("SELECT {FIELDS} FROM routines ORDER BY name COLLATE NOCASE, id")).map_err(err)?;
    let rows = st.query_map([], routine_row).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn get(db: &Connection, id: i64) -> Result<Routine, String> {
    db.query_row(&format!("SELECT {FIELDS} FROM routines WHERE id = ?1"), [id], routine_row)
        .optional()
        .map_err(err)?
        .ok_or_else(|| ts!("Esta rotina não existe mais", "This routine no longer exists").into())
}

/// Cria (`id: None`) ou edita. Editar cancela o que estava rodando e reabre a agenda; o ponto de
/// comparação só se perde quando muda o que a rotina procura.
pub fn save(db: &mut Connection, id: Option<i64>, draft: Draft, clock: &Clock) -> Result<i64, String> {
    let d = check(db, draft)?;
    let projects = serde_json::to_string(&d.projects).map_err(|e| e.to_string())?;
    let tx = db.transaction().map_err(err)?;
    let values = params![d.name, d.kind.id(), projects, d.days, d.at, d.ai, d.provider, d.model, d.effort, d.switch_ai, d.prompt];
    let id = match id {
        None => {
            tx.execute("INSERT INTO routines (name, kind, projects, days, at, ai, provider, model, effort, switch_ai, prompt, enabled, last_day) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1, 0)", values)
                .map_err(err)?;
            let id = tx.last_insert_rowid();
            tx.execute("UPDATE routines SET last_day = ?2 WHERE id = ?1", params![id, armed(clock, d.at, None)]).map_err(err)?;
            id
        }
        Some(id) => {
            let old = get(&tx, id)?;
            if old.what.kind != d.kind {
                return Err(ts!("O modelo de uma rotina não muda. Crie outra.", "A routine's template does not change. Create another one.").into());
            }
            stop_runs(&tx, id, clock.now)?;
            tx.execute("UPDATE routines SET name = ?1, kind = ?2, projects = ?3, days = ?4, at = ?5, ai = ?6, provider = ?7, model = ?8, effort = ?9, switch_ai = ?10, prompt = ?11 WHERE id = ?12",
                params![d.name, d.kind.id(), projects, d.days, d.at, d.ai, d.provider, d.model, d.effort, d.switch_ai, d.prompt, id]).map_err(err)?;
            // Trocar o nome não tira da pessoa a execução de hoje que ainda vai acontecer.
            if old.what.at != d.at || old.what.days != d.days {
                tx.execute("UPDATE routines SET last_day = ?2 WHERE id = ?1", params![id, armed(clock, d.at, Some(old.last_day))]).map_err(err)?;
            }
            for p in old.what.projects.iter().filter(|p| !d.projects.contains(p)) {
                tx.execute("DELETE FROM routine_marks WHERE routine_id = ?1 AND project_id = ?2", params![id, p]).map_err(err)?;
            }
            id
        }
    };
    tx.commit().map_err(err)?;
    Ok(id)
}

/// Ligar de novo zera as falhas e vale daqui para a frente: a hora que já passou hoje não conta.
pub fn toggle(db: &mut Connection, id: i64, on: bool, clock: &Clock) -> Result<(), String> {
    let tx = db.transaction().map_err(err)?;
    let r = get(&tx, id)?;
    if on && r.what.projects.is_empty() {
        return Err(ts!("Escolha pelo menos um projeto", "Choose at least one project").into());
    }
    if r.enabled != on {
        stop_runs(&tx, id, clock.now)?;
        let last = if on { armed(clock, r.what.at, Some(r.last_day)) } else { r.last_day };
        tx.execute("UPDATE routines SET enabled = ?2, paused = 0, fails = 0, last_day = ?3 WHERE id = ?1", params![id, on, last]).map_err(err)?;
    }
    tx.commit().map_err(err)
}

pub fn delete(db: &mut Connection, id: i64) -> Result<(), String> {
    let tx = db.transaction().map_err(err)?;
    for table in ["routine_runs", "routine_marks"] {
        tx.execute(&format!("DELETE FROM {table} WHERE routine_id = ?1"), [id]).map_err(err)?;
    }
    tx.execute("DELETE FROM routines WHERE id = ?1", [id]).map_err(err)?;
    tx.commit().map_err(err)
}

/// O projeto saiu do app: leva os resultados e o ponto de comparação dele. A rotina que ficou sem
/// projeto é desligada.
pub fn forget_project(db: &Connection, project: i64) -> Result<(), String> {
    for table in ["routine_runs", "routine_marks"] {
        db.execute(&format!("DELETE FROM {table} WHERE project_id = ?1"), [project]).map_err(err)?;
    }
    for mut r in list(db)?.into_iter().filter(|r| r.what.projects.contains(&project)) {
        r.what.projects.retain(|p| *p != project);
        let text = serde_json::to_string(&r.what.projects).map_err(|e| e.to_string())?;
        db.execute("UPDATE routines SET projects = ?2, enabled = CASE WHEN ?3 THEN 0 ELSE enabled END WHERE id = ?1", params![r.id, text, r.what.projects.is_empty()]).map_err(err)?;
    }
    Ok(())
}

// Agenda -------------------------------------------------------------------------------------------

/// Quando roda de novo: daqui a quantos dias. `None`: desligada.
pub fn next_in(r: &Routine, clock: &Clock) -> Option<i64> {
    let handled = |day: i64| day <= r.last_day && r.last_day <= clock.day_no + 1;
    r.enabled.then(|| (0..=8).find(|n| on_day(r.what.days, clock.day_no + n) && !handled(clock.day_no + n))).flatten()
}

/// Põe na fila o que chegou a hora. O dia é anotado junto: a mesma hora não dispara duas vezes, e o
/// que se perdeu em outros dias não acumula.
pub fn schedule(db: &mut Connection, clock: &Clock) -> Result<usize, String> {
    let tx = db.transaction().map_err(err)?;
    let mut n = 0;
    for r in list(&tx)?.into_iter().filter(|r| r.enabled && on_day(r.what.days, clock.day_no) && due(clock, r.what.at, r.last_day)) {
        tx.execute("UPDATE routines SET last_day = ?2 WHERE id = ?1", params![r.id, clock.day_no]).map_err(err)?;
        // Ainda na fila (ou rodando à mão): esta vez já está atendida.
        if !active(&tx, r.id)? {
            n += queue(&tx, &r, false, clock.now)?;
        }
    }
    tx.commit().map_err(err)?;
    Ok(n)
}

pub fn active(db: &Connection, routine: i64) -> Result<bool, String> {
    db.query_row("SELECT EXISTS (SELECT 1 FROM routine_runs WHERE routine_id = ?1 AND status IN ('waiting', 'running'))", [routine], |r| r.get(0)).map_err(err)
}

/// Há trabalho na fila ou rodando, de qualquer rotina?
pub fn busy(db: &Connection) -> bool {
    db.query_row("SELECT EXISTS (SELECT 1 FROM routine_runs WHERE status IN ('waiting', 'running'))", [], |r| r.get(0)).unwrap_or(false)
}

/// Uma linha por projeto, na ordem escolhida.
fn queue(db: &Connection, r: &Routine, manual: bool, now: i64) -> Result<usize, String> {
    let batch: i64 = db.query_row("SELECT COALESCE(MAX(batch), 0) + 1 FROM routine_runs", [], |r| r.get(0)).map_err(err)?;
    for p in &r.what.projects {
        db.execute("INSERT INTO routine_runs (routine_id, project_id, batch, manual, status, queued_at) VALUES (?1, ?2, ?3, ?4, 'waiting', ?5)", params![r.id, p, batch, manual, now]).map_err(err)?;
    }
    db.execute("DELETE FROM routine_runs WHERE routine_id = ?1 AND id NOT IN (SELECT id FROM routine_runs WHERE routine_id = ?1 ORDER BY id DESC LIMIT ?2)", params![r.id, KEEP]).map_err(err)?;
    Ok(r.what.projects.len())
}

/// "Rodar agora": vale também para uma rotina desligada.
pub fn run_now(db: &mut Connection, id: i64, now: i64) -> Result<(), String> {
    let tx = db.transaction().map_err(err)?;
    let r = get(&tx, id)?;
    if r.what.projects.is_empty() {
        return Err(ts!("Escolha pelo menos um projeto", "Choose at least one project").into());
    }
    if active(&tx, id)? {
        return Err(ts!("Esta rotina já está rodando", "This routine is already running").into());
    }
    queue(&tx, &r, true, now)?;
    tx.commit().map_err(err)
}

/// Tira da fila e interrompe o que é desta rotina. Quem estiver rodando não grava mais nada.
pub fn stop_runs(db: &Connection, routine: i64, now: i64) -> Result<usize, String> {
    db.execute("UPDATE routine_runs SET status = 'canceled', ended_at = ?2 WHERE routine_id = ?1 AND status IN ('waiting', 'running')", params![routine, now]).map_err(err)
}

/// O app fechou (ou caiu) no meio: nada fica "rodando" para sempre.
pub fn interrupt(db: &Connection, now: i64) -> Result<usize, String> {
    db.execute("UPDATE routine_runs SET status = 'interrupted', ended_at = ?1 WHERE status IN ('waiting', 'running')", [now]).map_err(err)
}

// Execução -----------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub run: i64,
    pub routine: Routine,
    pub project: i64,
}

/// A próxima da fila, já marcada como rodando. Uma por vez, no app inteiro.
pub fn take(db: &mut Connection, now: i64) -> Result<Option<Job>, String> {
    let tx = db.transaction().map_err(err)?;
    if tx.query_row("SELECT EXISTS (SELECT 1 FROM routine_runs WHERE status = 'running')", [], |r| r.get(0)).map_err(err)? {
        return Ok(None);
    }
    let next: Option<(i64, i64, i64)> =
        tx.query_row("SELECT id, routine_id, project_id FROM routine_runs WHERE status = 'waiting' ORDER BY id LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(err)?;
    let Some((run, routine, project)) = next else { return Ok(None) };
    let routine = get(&tx, routine)?;
    tx.execute("UPDATE routine_runs SET status = 'running', started_at = ?2 WHERE id = ?1", params![run, now]).map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(Some(Job { run, routine, project }))
}

pub fn running(db: &Connection, run: i64) -> bool {
    db.query_row("SELECT 1 FROM routine_runs WHERE id = ?1 AND status = 'running'", [run], |_| Ok(())).is_ok()
}

/// O que já foi visto na última execução que deu certo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    pub keys: Vec<String>,
    /// A IA já analisou isto.
    pub ai: bool,
}

pub fn mark(db: &Connection, routine: i64, project: i64) -> Result<Option<Mark>, String> {
    db.query_row("SELECT keys, ai FROM routine_marks WHERE routine_id = ?1 AND project_id = ?2", params![routine, project], |r| {
        Ok(Mark { keys: serde_json::from_str(&r.get::<_, String>(0)?).unwrap_or_default(), ai: r.get(1)? })
    })
    .optional()
    .map_err(err)
}

/// Execuções com IA já gastas hoje, de todas as rotinas, mesmo as apagadas.
pub fn used_today(db: &Connection, clock: &Clock) -> Result<u32, String> {
    db.query_row("SELECT COUNT(*) FROM routine_ai WHERE at >= ?1 AND at < ?2", [clock.midnight, clock.tomorrow], |r| r.get(0)).map_err(err)
}

/// Reserva uma execução com IA. Conferir e reservar são uma transação só: dois pedidos ao mesmo tempo
/// não passam do teto. A reserva não volta se a chamada falhar, porque ela pode ter gastado.
/// `over`: o orçamento da Central de IAs já atingido.
pub fn claim(db: &mut Connection, run: i64, clock: &Clock, over: Option<String>) -> Result<Result<(), String>, String> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
    if !running(&tx, run) {
        return Ok(Err(String::new()));
    }
    if let Some(why) = over {
        return Ok(Err(why));
    }
    let limit = limits(&tx).ai_per_day;
    if limit == 0 {
        return Ok(Err(ts!("A IA está desligada nas rotinas: o teto diário é zero.", "AI is turned off in routines: the daily cap is zero.").into()));
    }
    if used_today(&tx, clock)? >= limit {
        return Ok(Err(tr!("O teto de execuções com IA por dia foi atingido ({limit}).", "The daily cap of AI runs was reached ({limit}).")));
    }
    tx.execute("INSERT OR REPLACE INTO routine_ai (run_id, at) VALUES (?1, ?2)", params![run, clock.now]).map_err(err)?;
    tx.execute("DELETE FROM routine_ai WHERE at < ?1", [clock.midnight - 40 * 86_400]).map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(Ok(()))
}

/// O fim de uma execução.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// `ok`, `found`, `same`, `blocked` ou `failed`.
    pub status: &'static str,
    /// Há algo para a pessoa resolver.
    pub attention: bool,
    pub summary: String,
    pub answer: String,
    pub facts: String,
    pub spent: Option<crate::ai_usage::Spent>,
    /// O novo ponto de comparação. Só quem deu certo tem.
    pub mark: Option<Mark>,
}

/// O que avisar quando a rotina termina em todos os projetos.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Found { routine: String, projects: Vec<String> },
    Paused { routine: String, projects: Vec<String> },
}

/// Grava o resultado, se a execução ainda valer.
pub fn finish(db: &mut Connection, job: &Job, o: &Outcome, now: i64) -> Result<Vec<News>, String> {
    let tx = db.transaction().map_err(err)?;
    let s = o.spent.clone().unwrap_or_default();
    let u = s.usage;
    let n = tx
        .execute(
            "UPDATE routine_runs SET status = ?2, attention = ?3, summary = ?4, answer = ?5, facts = ?6, ended_at = ?7, provider = ?8, model = ?9, tokens = ?10, cost = ?11, estimated = ?12 WHERE id = ?1 AND status = 'running'",
            params![job.run, o.status, o.attention, o.summary, o.answer, o.facts, now, s.provider, s.model, (u.input_tokens + u.output_tokens + u.cache_read_tokens + u.cache_write_tokens) as i64, s.cost_usd(), s.estimated],
        )
        .map_err(err)?;
    if n == 0 {
        return Ok(Vec::new());
    }
    if let Some(m) = &o.mark {
        let keys = serde_json::to_string(&m.keys).map_err(|e| e.to_string())?;
        tx.execute("INSERT OR REPLACE INTO routine_marks (routine_id, project_id, keys, ai, at) VALUES (?1, ?2, ?3, ?4, ?5)", params![job.routine.id, job.project, keys, m.ai, now]).map_err(err)?;
    }
    let news = settle(&tx, job)?;
    tx.commit().map_err(err)?;
    Ok(news)
}

/// Com todos os projetos terminados, conta a falha e decide o aviso.
fn settle(db: &Connection, job: &Job) -> Result<Vec<News>, String> {
    let (batch, manual): (i64, bool) = db.query_row("SELECT batch, manual FROM routine_runs WHERE id = ?1", [job.run], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    let mut st = db
        .prepare("SELECT r.status, r.attention, COALESCE(p.name, '?') FROM routine_runs r LEFT JOIN projects p ON p.id = r.project_id WHERE r.batch = ?1 AND r.routine_id = ?2 ORDER BY r.id")
        .map_err(err)?;
    let all: Vec<(String, bool, String)> = st.query_map([batch, job.routine.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    if all.iter().any(|(s, ..)| s == "waiting" || s == "running") {
        return Ok(Vec::new());
    }
    let routine = job.routine.what.name.clone();
    let mut news = Vec::new();
    let found: Vec<String> = all.iter().filter(|x| x.1).map(|x| x.2.clone()).collect();
    if !found.is_empty() {
        news.push(News::Found { routine: routine.clone(), projects: found });
    }
    let failed: Vec<String> = all.iter().filter(|x| x.0 == "failed").map(|x| x.2.clone()).collect();
    if failed.is_empty() {
        // Barrada pelo teto não é falha nem acerto.
        if all.iter().any(|x| ["ok", "found", "same"].contains(&x.0.as_str())) {
            db.execute("UPDATE routines SET fails = 0 WHERE id = ?1", [job.routine.id]).map_err(err)?;
        }
    } else if !manual {
        // Quem pediu na mão está vendo a falha.
        db.execute("UPDATE routines SET fails = fails + 1 WHERE id = ?1", [job.routine.id]).map_err(err)?;
        let paused = db.execute("UPDATE routines SET enabled = 0, paused = 1 WHERE id = ?1 AND enabled = 1 AND fails >= ?2", params![job.routine.id, MAX_FAILS]).map_err(err)?;
        if paused > 0 {
            news.push(News::Paused { routine, projects: failed });
        }
    }
    Ok(news)
}

// Histórico ---------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Run {
    pub id: i64,
    pub routine_id: i64,
    pub routine: String,
    pub kind: Kind,
    pub project_id: i64,
    pub project: String,
    pub manual: bool,
    /// `waiting`, `running`, `ok`, `found`, `same`, `blocked`, `failed`, `canceled`, `interrupted`.
    pub status: String,
    pub attention: bool,
    pub summary: String,
    pub queued_at: i64,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub provider: String,
    pub model: String,
    pub tokens: i64,
    pub cost: f64,
    pub estimated: bool,
    pub dismissed: bool,
    pub task_id: Option<i64>,
    #[serde(skip)]
    pub batch: i64,
}

const RUN: &str = "SELECT r.id, r.routine_id, o.name, o.kind, r.project_id, p.name, r.manual, r.status, r.attention, r.summary, r.queued_at, r.started_at, r.ended_at, r.provider, r.model, r.tokens, r.cost, r.estimated,
  r.dismissed, (SELECT t.id FROM tasks t WHERE t.id = r.task_id AND t.project_id = r.project_id), r.batch FROM routine_runs r JOIN routines o ON o.id = r.routine_id JOIN projects p ON p.id = r.project_id";

fn run_row(r: &Row) -> rusqlite::Result<Run> {
    Ok(Run {
        id: r.get(0)?,
        routine_id: r.get(1)?,
        routine: r.get(2)?,
        kind: Kind::of(&r.get::<_, String>(3)?),
        project_id: r.get(4)?,
        project: r.get(5)?,
        manual: r.get(6)?,
        status: r.get(7)?,
        attention: r.get(8)?,
        summary: r.get(9)?,
        queued_at: r.get(10)?,
        started_at: r.get(11)?,
        ended_at: r.get(12)?,
        provider: r.get(13)?,
        model: r.get(14)?,
        tokens: r.get(15)?,
        cost: r.get(16)?,
        estimated: r.get(17)?,
        dismissed: r.get(18)?,
        task_id: r.get(19)?,
        batch: r.get(20)?,
    })
}

fn runs(db: &Connection, rest: &str, values: impl rusqlite::Params) -> Result<Vec<Run>, String> {
    let mut st = db.prepare(&format!("{RUN} {rest}")).map_err(err)?;
    let rows = st.query_map(values, run_row).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn history(db: &Connection, routine: i64) -> Result<Vec<Run>, String> {
    runs(db, "WHERE r.routine_id = ?1 ORDER BY r.id DESC", [routine])
}

/// A última vez que a rotina rodou, um resultado por projeto.
pub fn last(db: &Connection, routine: i64) -> Result<Vec<Run>, String> {
    runs(db, "WHERE r.routine_id = ?1 AND r.batch = (SELECT MAX(batch) FROM routine_runs WHERE routine_id = ?1) ORDER BY r.id", [routine])
}

/// O resultado, a resposta da IA e os dados coletados.
pub fn result(db: &Connection, run: i64) -> Result<(Run, String, String), String> {
    let one = runs(db, "WHERE r.id = ?1", [run])?.pop().ok_or_else(|| ts!("Este resultado não existe mais", "This result no longer exists").to_string())?;
    let (answer, facts) = db.query_row("SELECT answer, facts FROM routine_runs WHERE id = ?1", [run], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    Ok((one, answer, facts))
}

/// Resultados que ainda esperam a pessoa: o mais recente de cada projeto, sem tarefa e sem dispensa.
/// "Sem novidades" depois dele não o esconde.
pub fn pending(db: &Connection) -> Result<i64, String> {
    db.query_row(
        "SELECT COUNT(*) FROM routine_runs r WHERE r.attention = 1 AND r.dismissed = 0 AND r.task_id IS NULL AND NOT EXISTS (SELECT 1 FROM routine_runs n WHERE n.routine_id = r.routine_id
         AND n.project_id = r.project_id AND n.id > r.id AND (n.attention = 1 OR n.status IN ('ok', 'found')))",
        [],
        |r| r.get(0),
    )
    .map_err(err)
}

pub fn dismiss(db: &Connection, run: i64) -> Result<(), String> {
    db.execute("UPDATE routine_runs SET dismissed = 1 WHERE id = ?1", [run]).map(|_| ()).map_err(err)
}

/// Cria a tarefa uma vez só, mesmo com dois cliques.
pub fn make_task(db: &mut Connection, run: i64, title: &str, notes: &str) -> Result<i64, String> {
    let tx = db.transaction().map_err(err)?;
    let (r, ..) = result(&tx, run)?;
    if let Some(id) = r.task_id {
        return Ok(id);
    }
    let id = crate::tasks::add(&tx, r.project_id, title, notes, None)?;
    tx.execute("UPDATE routine_runs SET task_id = ?2 WHERE id = ?1", params![run, id]).map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(id)
}

// Resumo do dia -----------------------------------------------------------------------------------

#[derive(Default, Serialize, Deserialize)]
struct Seen {
    day: String,
    /// Até onde o resumo de antes já tinha mostrado.
    since: i64,
    at: i64,
}

fn since(db: &Connection, clock: &Clock) -> i64 {
    match load_key(db, SEEN).and_then(|t| serde_json::from_str::<Seen>(&t).ok()) {
        Some(s) if s.day == clock.day => s.since,
        Some(s) => s.at,
        None => clock.yesterday,
    }
}

/// O resumo foi aberto. No mesmo dia, reabrir não esconde o que ele já mostrou.
pub fn digest_seen(db: &Connection, clock: &Clock) -> Result<(), String> {
    let seen = Seen { day: clock.day.clone(), since: since(db, clock), at: clock.now };
    store_key(db, SEEN, &serde_json::to_string(&seen).map_err(|e| e.to_string())?)
}

/// O que rodou desde o último resumo: o resultado mais recente de cada rotina em cada projeto.
pub fn digest(db: &Connection, clock: &Clock) -> Result<Vec<Run>, String> {
    runs(
        db,
        "WHERE r.ended_at > ?1 AND r.status NOT IN ('canceled', 'waiting', 'running') AND r.id = (SELECT MAX(n.id) FROM routine_runs n WHERE n.routine_id = r.routine_id AND n.project_id = r.project_id
         AND n.ended_at > ?1 AND n.status NOT IN ('canceled', 'waiting', 'running')) ORDER BY r.attention DESC, r.status = 'failed' DESC, r.id DESC",
        [since(db, clock)],
    )
}
