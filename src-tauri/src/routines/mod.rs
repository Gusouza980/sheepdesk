//! Rotinas agendadas: verificações que a pessoa marca para dias e horas fixos. O resultado fica neste
//! computador e quem age sobre ele é a pessoa.
//!
//! Uma rotina só lê. A auditoria roda `audit`, que não instala; o Git é lido como está aqui, sem
//! fetch; e o pedido livre lê uma cópia do código dentro da jaula (ver `free.rs`).
//!
//! Dois laços: um põe na fila o que chegou a hora, o outro roda a fila, uma execução por vez. Os
//! limites são conferidos em `run.rs`, logo antes da chamada à IA.

pub(crate) mod collect;
pub(crate) mod free;
mod run;
mod store;

pub use store::{forget_project, Run, SCHEMA};

use crate::digest::Clock;
use crate::i18n::Msg;
use crate::{ai_usage, assistant, audit, blocking, digest, App};
use collect::Material;
use run::{Failed, Hands, Stop};
use rusqlite::Connection;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use store::{Draft, Job, Kind, Limits, Mark, News, Routine};
use tauri::{Emitter, State};

/// Sem pressa ao abrir o app: é aqui que roda a hora perdida.
const START: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(20);

/// O que está rodando agora e o sinal que acorda a fila.
#[derive(Clone, Default)]
pub struct Watch {
    current: Arc<Mutex<Option<(i64, Stop)>>>,
    wake: Arc<(Mutex<bool>, Condvar)>,
}

impl Watch {
    fn wake(&self) {
        *self.wake.0.lock().unwrap() = true;
        self.wake.1.notify_all();
    }

    fn wait(&self) {
        let mut woken = self.wake.0.lock().unwrap();
        while !*woken {
            woken = self.wake.1.wait(woken).unwrap();
        }
        *woken = false;
    }

    /// Interrompe o que está rodando se a execução deixou de valer (rotina apagada, desligada, editada
    /// ou cancelada, projeto removido). Chamado com o banco na mão, logo depois da mudança.
    pub fn drop_stale(&self, db: &Connection) {
        if let Some((run, stop)) = &*self.current.lock().unwrap() {
            if !store::running(db, *run) {
                stop.flag.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }
}

/// Há rotina ligada ou rodando: fechar a janela só esconde o app.
pub fn watching(a: &App) -> bool {
    let db = a.db.lock().unwrap();
    store::busy(&db) || store::list(&db).is_ok_and(|l| l.iter().any(|r| r.enabled))
}

fn changed(a: &App) {
    let _ = a.handle.emit("routines-changed", ());
}

fn work_dir(a: &App) -> PathBuf {
    a.data_dir.join("routines")
}

pub fn start(app: App) {
    let _ = store::interrupt(&app.db.lock().unwrap(), crate::now());
    // Cópias que sobraram de um fechamento no meio.
    let _ = std::fs::remove_dir_all(work_dir(&app));
    let worker = app.clone();
    std::thread::spawn(move || loop {
        worker.routines.wait();
        while step(&worker) {}
    });
    std::thread::spawn(move || {
        std::thread::sleep(START);
        loop {
            if let Ok(clock) = Clock::now() {
                let n = store::schedule(&mut app.db.lock().unwrap(), &clock).unwrap_or(0);
                if n > 0 {
                    changed(&app);
                    app.routines.wake();
                }
            }
            std::thread::sleep(EVERY);
        }
    });
}

/// O app vai fechar: nada fica marcado como rodando, e a IA em andamento é encerrada.
pub fn shutdown(a: &App) {
    {
        let db = a.db.lock().unwrap();
        let _ = store::interrupt(&db, crate::now());
        a.routines.drop_stale(&db);
    }
    let began = Instant::now();
    while a.routines.current.lock().unwrap().is_some() && began.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Roda a próxima da fila. `false`: não havia.
fn step(a: &App) -> bool {
    let stop = Stop::default();
    let (job, limit) = {
        let mut db = a.db.lock().unwrap();
        let Ok(Some(job)) = store::take(&mut db, crate::now()) else { return false };
        *a.routines.current.lock().unwrap() = Some((job.run, stop.clone()));
        (job, store::limits(&db).minutes)
    };
    changed(a);
    // Um dado estranho que derrube uma execução não pode travar a fila.
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run::run(&a.db, &job, a, &stop, Duration::from_secs(u64::from(limit) * 60))));
    let news = match done {
        Ok(Ok(news)) => news,
        other => {
            let why = match other {
                Ok(Err(e)) => e,
                _ => ts!("A execução parou por um defeito do SheepDesk.", "The run stopped because of a SheepDesk defect.").to_string(),
            };
            let o = store::Outcome { status: "failed", summary: why, ..Default::default() };
            match store::finish(&mut a.db.lock().unwrap(), &job, &o, crate::now()) {
                Ok(news) => news,
                // Nem a falha deu para gravar: solta a fila.
                Err(_) => {
                    let _ = store::stop_runs(&a.db.lock().unwrap(), job.routine.id, crate::now());
                    Vec::new()
                }
            }
        }
    };
    *a.routines.current.lock().unwrap() = None;
    changed(a);
    for n in &news {
        let (title, body) = notice_text(n);
        crate::errors::tell_on(a, "routines", &title, &body);
    }
    true
}

/// Só o nome da rotina e dos projetos: nada do que ela achou.
fn notice_text(n: &News) -> (String, String) {
    let place = |names: &[String]| match names {
        [a, b, c, _, ..] => tr!("{a}, {b}, {c} e outros", "{a}, {b}, {c} and others"),
        _ => names.join(", "),
    };
    match n {
        News::Found { routine, projects } => (tr!("Rotina: {routine}", "Routine: {routine}"), place(projects)),
        News::Paused { routine, projects } => (tr!("Rotina pausada por falhas: {routine}", "Routine paused after failures: {routine}"), place(projects)),
    }
}

// O trabalho de verdade ----------------------------------------------------------------------------

fn no_repo() -> String {
    ts!("A pasta do projeto não é um repositório Git.", "The project folder is not a Git repository.").into()
}

impl Hands for App {
    fn collect(&self, job: &Job, before: Option<&Mark>, stop: &Stop) -> Result<Material, String> {
        let project = self.project(job.project)?;
        let clock = Clock::now()?;
        match job.routine.what.kind {
            Kind::Deps => {
                let loaded = self.load(&project, false)?;
                if !Path::new(&loaded.location.host_dir).is_dir() {
                    return Err(ts!("A pasta do projeto não existe", "The project folder does not exist").into());
                }
                collect::deps(&audit::audit(&loaded, &|command| audit_exec(command, stop)))
            }
            Kind::Errors => {
                let (seen, stopped) = collect::errors_of(&self.db.lock().unwrap(), project.id, &clock)?;
                Ok(collect::week_errors(&seen, &stopped))
            }
            Kind::Week => {
                let since = clock.now - collect::WEEK;
                let (commits, pulls, fetched) = match digest::open_repo(&project)? {
                    // Um repositório ainda sem commits responde com erro: é só um histórico vazio.
                    Some(repo) => {
                        let commits = if repo.head_sha().is_ok() { repo.activity(since, 400)? } else { Vec::new() };
                        (commits, self.digest_pulls(&repo, since), repo.has_remote().then(|| repo.last_fetch()).flatten())
                    }
                    None => (Vec::new(), Ok(None), None),
                };
                let mut tasks = {
                    let db = self.db.lock().unwrap();
                    assistant::collect_daily_tasks(&db, &crate::db::list(&db)?, clock.now, since)?.0
                };
                tasks.retain(|t| t.project_id == project.id);
                Ok(collect::week(&commits, &pulls, &tasks, fetched, &clock))
            }
            Kind::Review => {
                let repo = digest::open_repo(&project)?.ok_or_else(no_repo)?;
                let settings = self.settings()?;
                let skill = crate::skills::resolve_skill(&self.db.lock().unwrap(), &settings, Some(project.id), "review");
                collect::entered(&repo, before, &skill, &clock)
            }
            Kind::Free => {
                free::support()?;
                collect::free(&digest::open_repo(&project)?.ok_or_else(no_repo)?, &job.routine)
            }
        }
    }

    fn ask(&self, job: &Job, m: &Material, stop: &Stop) -> Result<(String, ai_usage::Spent), Failed> {
        let w = &job.routine.what;
        if w.kind == Kind::Free {
            return self.ask_free(job, stop);
        }
        let settings = self.settings()?;
        ai_usage::ask_measured(
            &self.db, Some(job.project), &w.provider, &w.model, &w.effort, ACTION, &m.ask.system, &m.ask.user, &self.ai_context(&settings), &stop.flag, &mut |_| {}, other_ai(w, &settings),
        )
        .map_err(Failed::from)
    }

    fn sessions(&self) -> Vec<ai_usage::LocalCliSession> {
        ai_usage::scan_local_cli_sessions(400)
    }

    fn clock(&self) -> Result<Clock, String> {
        Clock::now()
    }
}

const ACTION: &str = "routine";

/// Para onde ir com a cota esgotada. É escolha desta rotina: a troca geral, ligada ou não, vale só para
/// as outras telas.
fn other_ai<'a>(w: &Draft, settings: &'a assistant::Settings) -> Option<(&'a str, &'a str)> {
    w.switch_ai.then_some((settings.fallback.provider.as_str(), settings.fallback.model.as_str()))
}

impl App {
    fn ask_free(&self, job: &Job, stop: &Stop) -> Result<(String, ai_usage::Spent), Failed> {
        let w = &job.routine.what;
        let launch = free::support()?;
        let project = self.project(job.project)?;
        let repo = digest::open_repo(&project)?.ok_or_else(no_repo)?;
        let request = free::Request { project_dir: repo.dir(), model: &w.model, effort: &w.effort, prompt: &w.prompt, limit: Duration::from_secs(30 * 60) };
        let began = Instant::now();
        let (answer, usage) = free::run(&launch, &work_dir(self), &request, &stop.flag);
        let real = usage.input_tokens + usage.output_tokens > 0;
        let usage = match &answer {
            Ok(text) => ai_usage::usage_or_estimate(usage, w.prompt.chars().count(), text.chars().count()),
            Err(_) => usage,
        };
        let spent = (real || answer.is_ok()).then(|| ai_usage::Spent { provider: "claude-cli".into(), model: w.model.clone(), usage, estimated: !real });
        if let Some(s) = &spent {
            ai_usage::record_usage(&self.db.lock().unwrap(), Some(job.project), &s.provider, &s.model, ACTION, s.usage, began.elapsed().as_millis() as u64);
        }
        match answer {
            Ok(text) => Ok((text, spent.unwrap_or_default())),
            Err(why) => Err(Failed { why, spent }),
        }
    }
}

/// Cada comando da auditoria com prazo, e encerrado junto com a execução.
#[cfg_attr(not(unix), allow(unused_mut))]
fn audit_exec(mut command: std::process::Command, stop: &Stop) -> Result<audit::Ran, String> {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let (ok, stdout, stderr) = crate::ai::execute(command, "", Duration::from_secs(20 * 60), &stop.flag, &mut |_| {})?;
    Ok(audit::Ran { stdout: stdout.into_bytes(), stderr: stderr.into_bytes(), code: Some(if ok { 0 } else { 1 }) })
}

// Resumo do dia ------------------------------------------------------------------------------------

/// O que rodou desde o último resumo. Só na tela do computador.
pub fn digest_block(a: &App) -> Vec<Run> {
    let Ok(clock) = Clock::now() else { return Vec::new() };
    store::digest(&a.db.lock().unwrap(), &clock).unwrap_or_default()
}

pub fn digest_seen(db: &Connection, clock: &Clock) -> Result<(), String> {
    store::digest_seen(db, clock)
}

// Comandos -----------------------------------------------------------------------------------------

#[derive(Serialize)]
pub struct Item {
    #[serde(flatten)]
    routine: Routine,
    /// Daqui a quantos dias roda. Vazio: desligada.
    next_in: Option<i64>,
    active: bool,
    /// A última vez, um resultado por projeto.
    last: Vec<Run>,
}

#[derive(Serialize)]
pub struct Page {
    items: Vec<Item>,
    limits: Limits,
    used_today: u32,
    /// A IA usada na troca por cota, se a rotina permitir.
    fallback: String,
    /// 0 é segunda.
    weekday: i64,
}

fn page(a: &App) -> Result<Page, String> {
    let clock = Clock::now()?;
    let settings = a.settings()?;
    let db = a.db.lock().unwrap();
    let items = store::list(&db)?
        .into_iter()
        .map(|r| Ok(Item { next_in: store::next_in(&r, &clock), active: store::active(&db, r.id)?, last: store::last(&db, r.id)?, routine: r }))
        .collect::<Result<_, String>>()?;
    Ok(Page {
        items,
        limits: store::limits(&db),
        used_today: store::used_today(&db, &clock)?,
        fallback: crate::ai::provider(&settings.fallback.provider).map(|p| p.name.to_string()).unwrap_or_default(),
        weekday: clock.day_no.rem_euclid(7),
    })
}

/// Muda algo no banco, interrompe o que deixou de valer e avisa a tela.
async fn change<T: Send + 'static>(app: State<'_, App>, f: impl FnOnce(&mut Connection) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    blocking(app, move |a| {
        let out = {
            let mut db = a.db.lock().unwrap();
            let out = f(&mut db);
            a.routines.drop_stale(&db);
            out
        };
        changed(&a);
        a.routines.wake();
        out
    })
    .await
}

#[tauri::command]
pub async fn routines_list(app: State<'_, App>) -> Result<Page, String> {
    blocking(app, |a| page(&a)).await
}

/// Resultados que esperam a pessoa.
#[tauri::command]
pub async fn routines_count(app: State<'_, App>) -> Result<i64, String> {
    blocking(app, |a| store::pending(&a.db.lock().unwrap())).await
}

#[tauri::command]
pub async fn routines_save(app: State<'_, App>, id: Option<i64>, draft: Draft) -> Result<i64, String> {
    change(app, move |db| store::save(db, id, draft, &Clock::now()?)).await
}

#[tauri::command]
pub async fn routines_toggle(app: State<'_, App>, id: i64, on: bool) -> Result<(), String> {
    change(app, move |db| store::toggle(db, id, on, &Clock::now()?)).await
}

#[tauri::command]
pub async fn routines_delete(app: State<'_, App>, id: i64) -> Result<(), String> {
    change(app, move |db| store::delete(db, id)).await
}

#[tauri::command]
pub async fn routines_run(app: State<'_, App>, id: i64) -> Result<(), String> {
    change(app, move |db| store::run_now(db, id, crate::now())).await
}

#[tauri::command]
pub async fn routines_cancel(app: State<'_, App>, id: i64) -> Result<(), String> {
    change(app, move |db| store::stop_runs(db, id, crate::now()).map(|_| ())).await
}

#[tauri::command]
pub async fn routines_limits(app: State<'_, App>, limits: Limits) -> Result<(), String> {
    change(app, move |db| store::set_limits(db, limits)).await
}

#[tauri::command]
pub async fn routines_history(app: State<'_, App>, id: i64) -> Result<Vec<Run>, String> {
    blocking(app, move |a| store::history(&a.db.lock().unwrap(), id)).await
}

#[derive(Serialize)]
pub struct Detail {
    #[serde(flatten)]
    run: Run,
    answer: String,
    facts: String,
}

#[tauri::command]
pub async fn routines_result(app: State<'_, App>, run: i64) -> Result<Detail, String> {
    blocking(app, move |a| {
        let (run, answer, facts) = store::result(&a.db.lock().unwrap(), run)?;
        Ok(Detail { run, answer, facts })
    })
    .await
}

#[tauri::command]
pub async fn routines_dismiss(app: State<'_, App>, run: i64) -> Result<(), String> {
    change(app, move |db| store::dismiss(db, run)).await
}

const TASK_NOTES: usize = 8000;
const FROM: Msg = msg!("Da rotina", "From the routine");

fn joined(summary: &str, answer: &str, facts: &str) -> String {
    [summary, answer, facts].iter().map(|t| t.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// A pessoa pediu: o resultado vira uma tarefa do projeto.
#[tauri::command]
pub async fn routines_task(app: State<'_, App>, run: i64) -> Result<i64, String> {
    change(app, move |db| {
        let (r, answer, facts) = store::result(db, run)?;
        let notes = digest::cut(&format!("{FROM} \"{}\".\n\n{}", r.routine, joined(&r.summary, &answer, &facts)), TASK_NOTES);
        store::make_task(db, run, &digest::cut(&format!("{}: {}", r.routine, r.summary), 160), &notes)
    })
    .await
}

fn fix_text(r: &Run, answer: &str, facts: &str, rules: &[String]) -> String {
    let intro = tr!("A rotina \"{}\" encontrou o que está abaixo neste projeto. Confira cada ponto no código antes de mudar: a análise pode ter errado.", "The routine \"{}\" found the following in this project. Check each point in the code before changing anything: the analysis may be wrong.", collect::clean(&r.routine));
    crate::work::fix_text(&intro, "routine", &collect::clean(&joined(&r.summary, answer, facts))) + &crate::work::rules_text(rules)
}

/// O pedido de conserto, que a pessoa ainda edita antes de começar.
#[tauri::command]
pub async fn routines_fix_prompt(app: State<'_, App>, run: i64) -> Result<String, String> {
    blocking(app, move |a| {
        let (r, answer, facts) = store::result(&a.db.lock().unwrap(), run)?;
        // Sem conseguir ler a equipe, começa sem as regras: elas são um extra.
        let rules = crate::org::project_of(&a, r.project_id).ok().flatten().map(|p| p.rules).unwrap_or_default();
        Ok(fix_text(&r, &answer, &facts, &rules))
    })
    .await
}

/// Por que o pedido livre não roda neste computador. Vazio: roda.
#[tauri::command]
pub async fn routines_free_support(app: State<'_, App>) -> Result<Option<String>, String> {
    blocking(app, |_| Ok(free::support().err())).await
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
