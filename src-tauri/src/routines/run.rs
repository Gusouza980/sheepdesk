//! Uma execução, do começo ao fim: coleta, confere se há novidade, reserva a chamada, pergunta e grava.

use super::collect::{clean, read_answer, Material};
use super::store::{self, Job, Mark, News, Outcome};
use crate::ai_usage::{self, LocalCliSession, Spent};
use crate::digest::Clock;
use rusqlite::Connection;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// O que uma execução faz fora do banco. Nos testes, um de mentira.
pub trait Hands {
    fn collect(&self, job: &Job, before: Option<&Mark>, stop: &Stop) -> Result<Material, String>;
    fn ask(&self, job: &Job, m: &Material, stop: &Stop) -> Result<(String, Spent), Failed>;
    /// O consumo que as próprias CLIs registraram, para o orçamento. Lento: vem sem segurar o banco.
    fn sessions(&self) -> Vec<LocalCliSession>;
    fn clock(&self) -> Result<Clock, String>;
}

/// A IA não respondeu. O que ela gastou até ali, quando dá para saber.
#[derive(Debug, Default)]
pub struct Failed {
    pub why: String,
    pub spent: Option<Spent>,
}

impl From<String> for Failed {
    fn from(why: String) -> Self {
        Failed { why, spent: None }
    }
}

/// Para uma execução: a pessoa pediu, ou passou do tempo.
#[derive(Clone, Default)]
pub struct Stop {
    pub flag: Arc<AtomicBool>,
    late: Arc<AtomicBool>,
}

impl Stop {
    /// Liga o prazo. Vale até o retorno ser solto.
    fn after(&self, limit: Duration) -> mpsc::Sender<()> {
        let (send, wait) = mpsc::channel();
        let stop = self.clone();
        std::thread::spawn(move || {
            if wait.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
                stop.late.store(true, Ordering::SeqCst);
                stop.flag.store(true, Ordering::SeqCst);
            }
        });
        send
    }

    pub fn stopped(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// Roda e grava. Devolve o que avisar.
pub fn run(db: &Mutex<Connection>, job: &Job, hands: &impl Hands, stop: &Stop, limit: Duration) -> Result<Vec<News>, String> {
    let timer = stop.after(limit);
    let mut o = outcome(db, job, hands, stop);
    drop(timer);
    if o.status == "failed" && stop.late.load(Ordering::SeqCst) {
        o.summary = tr!("Passou do limite de {} minuto(s) e foi interrompida.", "It went over the limit of {} minute(s) and was stopped.", limit.as_secs() / 60);
    }
    for text in [&mut o.summary, &mut o.answer, &mut o.facts] {
        *text = crate::digest::cut(&clean(text), 60_000);
    }
    store::finish(&mut db.lock().unwrap(), job, &o, crate::now())
}

fn failed(why: String, m: Option<Material>) -> Outcome {
    Outcome { status: "failed", summary: why, facts: m.map(|m| m.facts).unwrap_or_default(), ..Default::default() }
}

fn outcome(db: &Mutex<Connection>, job: &Job, hands: &impl Hands, stop: &Stop) -> Outcome {
    let r = &job.routine;
    let before = match store::mark(&db.lock().unwrap(), r.id, job.project) {
        Ok(b) => b,
        Err(e) => return failed(e, None),
    };
    let m = match hands.collect(job, before.as_ref(), stop) {
        Ok(m) => m,
        Err(e) => return failed(e, None),
    };
    if stop.stopped() {
        return failed(ts!("Interrompida.", "Stopped.").into(), Some(m));
    }
    if let Some(why) = m.broken.clone() {
        return failed(why, Some(m));
    }
    let done = |status, attention, summary: &str, answer: String, spent, ai| Outcome {
        status,
        attention,
        summary: summary.into(),
        answer,
        facts: m.facts.clone(),
        spent,
        mark: Some(Mark { keys: m.keys.clone(), ai }),
    };
    if let Some(text) = &m.nothing {
        return done("ok", false, text, String::new(), None, true);
    }
    // Quem ligou a IA depois ainda não tem a análise do que já estava lá.
    let asks = r.what.ai && !m.ask.user.is_empty();
    let seen = before.as_ref().is_some_and(|b| b.ai);
    if !m.fresh(before.as_ref()) && (seen || !asks) {
        return done("same", false, &m.same, String::new(), None, seen);
    }
    if !asks {
        return done(if m.attention { "found" } else { "ok" }, m.attention, &m.summary, String::new(), None, false);
    }
    match reserve(db, job, hands) {
        Err(e) => return failed(e, Some(m)),
        // O que já foi coletado continua valendo; só a análise ficou para depois.
        Ok(Err(why)) => {
            let summary = if m.attention { tr!("{} A IA não analisou: {why}", "{} The AI did not analyze it: {why}", m.summary) } else { tr!("Não rodou: {why}", "Did not run: {why}") };
            return Outcome { status: "blocked", attention: m.attention, summary, facts: m.facts, ..Default::default() };
        }
        Ok(Ok(())) => {}
    }
    match hands.ask(job, &m, stop) {
        Err(f) => Outcome { spent: f.spent, ..failed(f.why, Some(m)) },
        Ok((answer, spent)) => match read_answer(r.what.kind, &m, &answer) {
            Ok((summary, text, attention)) => done(if attention { "found" } else { "ok" }, attention, &summary, text, Some(spent), true),
            Err(why) => Outcome { answer, spent: Some(spent), ..failed(why, Some(m)) },
        },
    }
}

/// Confere o orçamento e o teto, e reserva a chamada. Sem conseguir conferir, não chama.
fn reserve(db: &Mutex<Connection>, job: &Job, hands: &impl Hands) -> Result<Result<(), String>, String> {
    let clock = hands.clock()?;
    // Os logs das CLIs demoram a ler: só quando há meta de tokens.
    let tokens = ai_usage::counts_sessions(&db.lock().unwrap());
    let sessions = if tokens { hands.sessions() } else { Vec::new() };
    let mut db = db.lock().unwrap();
    let over = ai_usage::over_budget(&db, clock.now, sessions)?;
    store::claim(&mut db, job.run, &clock, over)
}
