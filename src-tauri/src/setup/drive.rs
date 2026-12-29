//! O andamento da receita: qual passo vem agora, quando parar e quando pedir uma resposta à pessoa.
//! Nada aqui conhece o Docker, a tela ou o banco.

use super::recipe::{Os, Step, What};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Todo,
    Running,
    Done,
    /// O arquivo de "Já está feito se" existia.
    Already,
    Skipped,
    /// É de outro sistema.
    Other,
    Failed,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Running,
    /// Espera a pessoa fazer um passo manual.
    Manual,
    /// Espera a confirmação de um passo que apaga dados.
    Confirm,
    Failed,
    Stopped,
    /// O app fechou no meio.
    Interrupted,
    Done,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub status: Status,
    /// O passo da vez.
    pub at: usize,
    pub states: Vec<State>,
    #[serde(default)]
    pub error: String,
    /// Ignora o "Já está feito se".
    #[serde(default)]
    pub all: bool,
    /// Quando o passo da vez começou.
    #[serde(default)]
    pub since: i64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Action {
    Start { all: bool },
    /// Tenta de novo a partir de onde parou.
    Resume,
    Done { step: usize },
    Skip { step: usize },
    Confirm { step: usize },
}

pub enum Halt {
    Cancelled,
    Failed(String),
}

/// O mundo lá fora.
pub trait World {
    fn exists(&self, path: &str) -> bool;
    fn act(&self, at: usize, step: &Step) -> Result<(), Halt>;
    fn note(&self, run: &Run);
    fn now(&self) -> i64;
}

/// De onde a execução segue, e o passo destrutivo que a pessoa acabou de confirmar.
pub fn prepare(run: Option<Run>, steps: usize, action: &Action) -> Result<(Run, Option<usize>), String> {
    if let Action::Start { all } = action {
        return Ok((Run { status: Status::Running, at: 0, states: vec![State::Todo; steps], error: String::new(), all: *all, since: 0 }, None));
    }
    let stale = || ts!("O preparo mudou de passo. Confira de novo.", "The setup moved to another step. Check again.").to_string();
    let mut run = run.filter(|r| r.states.len() == steps && r.at < steps).ok_or_else(stale)?;
    let halted = matches!(run.status, Status::Failed | Status::Stopped | Status::Interrupted);
    let mut confirmed = None;
    match action {
        Action::Resume if halted => {}
        Action::Done { step } if *step == run.at && run.status == Status::Manual => {
            run.states[run.at] = State::Done;
            run.at += 1;
        }
        Action::Skip { step } if *step == run.at && (halted || matches!(run.status, Status::Manual | Status::Confirm)) => {
            run.states[run.at] = State::Skipped;
            run.at += 1;
        }
        Action::Confirm { step } if *step == run.at && run.status == Status::Confirm => confirmed = Some(*step),
        _ => return Err(stale()),
    }
    run.status = Status::Running;
    run.error.clear();
    Ok((run, confirmed))
}

pub fn drive(steps: &[Step], run: &mut Run, confirmed: Option<usize>, windows: bool, world: &dyn World) {
    while let Some(step) = steps.get(run.at) {
        let at = run.at;
        let settled = match (&step.os, &step.what) {
            (Os::Linux, _) if windows => Some(State::Other),
            (Os::Windows, _) if !windows => Some(State::Other),
            (_, What::Command { done_if, .. }) if !run.all && !done_if.is_empty() && world.exists(done_if) => Some(State::Already),
            _ => None,
        };
        if let Some(state) = settled {
            run.states[at] = state;
            run.at += 1;
            continue;
        }
        let ask = match step.what {
            What::Manual { .. } => Some(Status::Manual),
            _ if step.wipes() && confirmed != Some(at) => Some(Status::Confirm),
            _ => None,
        };
        if let Some(status) = ask {
            run.states[at] = State::Todo;
            run.status = status;
            return world.note(run);
        }
        run.states[at] = State::Running;
        run.since = world.now();
        world.note(run);
        match world.act(at, step) {
            Ok(()) => {
                run.states[at] = State::Done;
                run.at += 1;
            }
            Err(halt) => {
                (run.states[at], run.status, run.error) = match halt {
                    Halt::Cancelled => (State::Stopped, Status::Stopped, String::new()),
                    Halt::Failed(e) => (State::Failed, Status::Failed, e),
                };
                return world.note(run);
            }
        }
    }
    run.status = Status::Done;
    world.note(run);
}
