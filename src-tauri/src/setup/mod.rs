//! Preparar ambiente: leva o projeto do clone até responder, passo a passo.
//!
//! Só executa a receita que a pessoa aprovou, comparada pelo conteúdo. A receita, a aprovação e o andamento
//! ficam no banco local; a saída dos comandos, só na memória.

mod drive;
mod help;
mod needs;
pub(crate) mod recipe;
#[cfg(test)]
mod tests;

use crate::compose_run::{self, CANCELLED};
use crate::runner::{Location, Runner};
use crate::{ai, blocking, health, sail, App};
use drive::{Action, Halt, Run, State as Mark, Status, World};
use recipe::{Step, What};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Emitter, State};

/// `team`: o hash da receita da equipe de onde a daqui veio. Vazio: é só deste computador.
pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS setup_recipes (
        project_id INTEGER PRIMARY KEY,
        steps TEXT NOT NULL,
        approved TEXT NOT NULL DEFAULT '',
        team TEXT NOT NULL DEFAULT ''
    );
    CREATE TABLE IF NOT EXISTS setup_runs (
        project_id INTEGER PRIMARY KEY,
        hash TEXT NOT NULL,
        run TEXT NOT NULL
    );";

const LOG_LINES: usize = 500;
const LOG_LINE: usize = 2000;
/// Quanto a tela tem para abrir o terminal de um passo que fica no ar.
const OPENING: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Log {
    lines: VecDeque<String>,
    /// Quantas linhas do começo saíram.
    cut: usize,
}

#[derive(Default)]
struct Live {
    cancel: AtomicBool,
    /// A resposta da tela ao pedido de abrir um terminal: passo e erro.
    opened: Mutex<Option<(usize, String)>>,
}

#[derive(Clone, Default)]
pub struct Setup {
    live: Arc<Mutex<HashMap<i64, Arc<Live>>>>,
    logs: Arc<Mutex<HashMap<(i64, usize), Log>>>,
}

impl Setup {
    pub fn any(&self) -> bool {
        !self.live.lock().unwrap().is_empty()
    }

    pub fn stop(&self, id: i64) {
        if let Some(live) = self.live.lock().unwrap().get(&id) {
            live.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Ao fechar o app: para os passos e espera os processos deles saírem.
    pub fn shutdown(&self) {
        for live in self.live.lock().unwrap().values() {
            live.cancel.store(true, Ordering::Relaxed);
        }
        let since = Instant::now();
        while self.any() && since.elapsed() < Duration::from_secs(8) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn push(&self, id: i64, step: usize, lines: &[String]) {
        let mut logs = self.logs.lock().unwrap();
        let log = logs.entry((id, step)).or_default();
        for line in lines {
            log.lines.push_back(crate::tests_runner::strip_ansi(line).chars().take(LOG_LINE).collect());
            if log.lines.len() > LOG_LINES {
                log.lines.pop_front();
                log.cut += 1;
            }
        }
    }

    fn clear(&self, id: i64, step: Option<usize>) {
        self.logs.lock().unwrap().retain(|(p, s), _| *p != id || step.is_some_and(|x| x != *s));
    }
}

// Banco -------------------------------------------------------------------------------------------

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

#[derive(Default)]
struct Saved {
    steps: Vec<Step>,
    /// A última receita aprovada. Vale só se for igual à de agora.
    approved: Option<Vec<Step>>,
    /// O hash da receita da equipe de onde esta veio.
    team: String,
}

impl Saved {
    fn ready(&self) -> bool {
        !self.steps.is_empty() && self.approved.as_ref() == Some(&self.steps)
    }

    /// A pessoa não montou nem mudou nada aqui: acompanhar a equipe não perde trabalho dela.
    fn untouched(&self) -> bool {
        self.steps.is_empty() || recipe::hash(&self.steps) == self.team
    }
}

fn saved(db: &Connection, id: i64) -> Result<Saved, String> {
    let row: Option<(String, String, String)> = db.query_row("SELECT steps, approved, team FROM setup_recipes WHERE project_id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(err)?;
    let Some((steps, approved, team)) = row else { return Ok(Saved::default()) };
    // Uma receita que esta versão não entende não roda, nem vira outra coisa.
    let steps = serde_json::from_str(&steps).map_err(|_| ts!("A receita guardada não pôde ser lida nesta versão do app.", "The saved recipe could not be read by this version of the app.").to_string())?;
    Ok(Saved { steps, approved: serde_json::from_str(&approved).ok(), team })
}

fn json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| e.to_string())
}

fn save(db: &Connection, id: i64, steps: &[Step]) -> Result<(), String> {
    db.execute("INSERT INTO setup_recipes (project_id, steps) VALUES (?1, ?2) ON CONFLICT(project_id) DO UPDATE SET steps = ?2", params![id, json(&steps)?]).map(|_| ()).map_err(err)
}

/// Troca a receita daqui pela da equipe. A aprovação anterior fica só para mostrar o que mudou.
fn take(db: &Connection, id: i64, steps: &[Step]) -> Result<(), String> {
    save(db, id, steps)?;
    from_team(db, id, &recipe::hash(steps))
}

fn from_team(db: &Connection, id: i64, hash: &str) -> Result<(), String> {
    db.execute("UPDATE setup_recipes SET team = ?2 WHERE project_id = ?1", params![id, hash]).map(|_| ()).map_err(err)
}

/// Até onde este computador foi com a receita da equipe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reached {
    #[default]
    New,
    /// Já preparou com outra versão dela.
    Changed,
    Started,
    Done,
}

fn how_far(db: &Connection, id: i64, team: &str, live: bool) -> Result<Reached, String> {
    let now = saved(db, id)?;
    let hash = recipe::hash(&now.steps);
    // Quem partiu desta receita e ajustou algo aqui também conta.
    if hash == team || now.team == team {
        if let Some(run) = last(db, id, &hash, live)?.filter(|_| now.ready()) {
            return Ok(if run.status == Status::Done { Reached::Done } else { Reached::Started });
        }
    }
    Ok(if now.approved.is_some_and(|a| !a.is_empty() && recipe::hash(&a) != team) { Reached::Changed } else { Reached::New })
}

pub fn reached(a: &App, id: i64, team: &str) -> Result<Reached, String> {
    let live = a.setup.live.lock().unwrap().contains_key(&id);
    how_far(&a.db.lock().unwrap(), id, team, live)
}

/// A equipe mudou a receita que a pessoa já usou aqui. Quem só tem uma própria não conta.
fn moved_on(db: &Connection, id: i64, team: &str) -> Result<bool, String> {
    Ok(!saved(db, id)?.team.is_empty() && how_far(db, id, team, false)? == Reached::Changed)
}

pub fn outdated(a: &App, id: i64, team: &[Step]) -> Result<bool, String> {
    moved_on(&a.db.lock().unwrap(), id, &recipe::hash(team))
}

/// A receita desta pasta, se ainda for a que a pessoa viu.
pub fn ready_to_share(a: &App, id: i64, hash: &str) -> Result<Vec<Step>, String> {
    let steps = recipe::check(saved(&a.db.lock().unwrap(), id)?.steps)?;
    if steps.is_empty() || recipe::hash(&steps) != hash {
        return Err(changed());
    }
    Ok(steps)
}

/// Publicada: daqui em diante, a deste computador é a da equipe.
pub fn shared(a: &App, id: i64, hash: &str) -> Result<(), String> {
    from_team(&a.db.lock().unwrap(), id, hash)
}

/// Guarda o que a pessoa viu e aceitou. Se a receita já é outra, não aprova nada.
fn approve(db: &Connection, id: i64, hash: &str) -> Result<(), String> {
    let now = saved(db, id)?;
    if now.steps.is_empty() || recipe::hash(&now.steps) != hash {
        return Err(changed());
    }
    db.execute("UPDATE setup_recipes SET approved = steps WHERE project_id = ?1", [id]).map(|_| ()).map_err(err)
}

/// O andamento guardado, se ainda for desta receita. Sem ninguém executando, "rodando" quer dizer que o app fechou.
fn last(db: &Connection, id: i64, hash: &str, live: bool) -> Result<Option<Run>, String> {
    let row: Option<String> = db.query_row("SELECT run FROM setup_runs WHERE project_id = ?1 AND hash = ?2", params![id, hash], |r| r.get(0)).optional().map_err(err)?;
    let mut run: Option<Run> = row.and_then(|r| serde_json::from_str(&r).ok());
    if let Some(run) = run.as_mut().filter(|r| !live && r.status == Status::Running) {
        run.status = Status::Interrupted;
        if let Some(s) = run.states.get_mut(run.at) {
            *s = Mark::Stopped;
        }
    }
    Ok(run)
}

fn store(db: &Connection, id: i64, hash: &str, run: &Run) -> Result<(), String> {
    // O fim da saída pode ter segredos: o erro completo fica só na memória.
    let run = Run { error: String::new(), ..run.clone() };
    db.execute("INSERT INTO setup_runs (project_id, hash, run) VALUES (?1, ?2, ?3) ON CONFLICT(project_id) DO UPDATE SET hash = ?2, run = ?3", params![id, hash, json(&run)?]).map(|_| ()).map_err(err)
}

pub fn forget_project(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM setup_recipes WHERE project_id = ?1", [id]).map_err(err)?;
    db.execute("DELETE FROM setup_runs WHERE project_id = ?1", [id]).map(|_| ()).map_err(err)
}

fn changed() -> String {
    ts!("A receita mudou. Confira os passos e aprove de novo.", "The recipe changed. Check the steps and approve again.").into()
}

fn busy() -> String {
    ts!("O preparo deste projeto está em andamento. Pare antes de continuar.", "This project's setup is in progress. Stop it before continuing.").into()
}

// Execução ----------------------------------------------------------------------------------------

fn is_windows(location: &Location) -> bool {
    cfg!(windows) && location.runner == Runner::Native
}

/// O comando de um passo, na pasta do projeto. Sem entrada: o que pedir resposta falha em vez de travar.
fn on_machine(location: &Location, command: &str) -> Command {
    #[cfg(windows)]
    if location.runner == Runner::Native {
        use std::os::windows::process::CommandExt;
        let mut cmd = location.runner.build(Some(&location.exec_dir), "cmd", &[]);
        // As aspas do comando chegam como foram escritas.
        cmd.raw_arg(format!("/D /S /C \"{command}\""));
        return cmd;
    }
    // Aberto pelo menu, o app não herda o PATH do terminal (nvm, npm global).
    let script = format!("{}\n{command}", ai::PRELUDE);
    location.runner.build(Some(&location.exec_dir), "bash", &["-lc", &script])
}

/// Parar o `docker compose exec` não para o processo lá dentro: o passo deixa o número dele para ser parado.
fn in_service(location: &Location, env: &[String], service: &str, command: &str, token: &str) -> Command {
    let script = format!("echo $$ > \"/tmp/$0\" 2>/dev/null; trap 'rm -f \"/tmp/$0\"' EXIT\n{command}");
    exec(location, env, service, &script, token)
}

fn exec(location: &Location, env: &[String], service: &str, script: &str, token: &str) -> Command {
    let (program, args) = sail::docker(env, &["compose", "exec", "-T", service, "sh", "-c", script, token]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    location.runner.build(Some(&location.exec_dir), program, &args)
}

const KILL: &str = "p=$(cat \"/tmp/$0\") || exit 0; rm -f \"/tmp/$0\"; kill -TERM -- \"-$p\" 2>/dev/null || kill -TERM \"$p\" 2>/dev/null; exit 0";

fn command(location: &Location, command: &str, service: Option<&str>, cancel: &AtomicBool, emit: &dyn Fn(Vec<String>)) -> Result<(), String> {
    let Some(service) = service else {
        return compose_run::stream(on_machine(location, command), None, "shell", cancel, emit);
    };
    let env = sail::env(location);
    let token = format!("sheepdesk-{:016x}", rand_token());
    let result = compose_run::stream(in_service(location, &env, service, command, &token), None, "Docker", cancel, emit);
    if result.as_ref().is_err_and(|e| *e == CANCELLED) {
        let _ = exec(location, &env, service, KILL, &token).output();
    }
    result
}

fn rand_token() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// Espera até `seconds`, atento ao cancelamento.
fn pause(cancel: &AtomicBool, wait: Duration) -> Result<(), Halt> {
    let since = Instant::now();
    while since.elapsed() < wait {
        if cancel.load(Ordering::Relaxed) {
            return Err(Halt::Cancelled);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn repeat(seconds: u32, cancel: &AtomicBool, note: &dyn Fn(&str), mut attempt: impl FnMut() -> Result<(), String>) -> Result<(), Halt> {
    let since = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Halt::Cancelled);
        }
        let error = match attempt() {
            Ok(()) => return Ok(()),
            Err(e) if e == CANCELLED => return Err(Halt::Cancelled),
            Err(e) => e,
        };
        if since.elapsed() >= Duration::from_secs(seconds.into()) {
            return Err(Halt::Failed(error));
        }
        note(&error);
        pause(cancel, Duration::from_secs(2))?;
    }
}

fn wait_for(url: &str, status: u16, seconds: u32, cancel: &AtomicBool, log: &dyn Fn(String)) -> Result<(), Halt> {
    // Conferido de novo: é a última barreira antes da rede.
    let url = recipe::local_url(url).ok_or_else(|| Halt::Failed(changed()))?;
    let mut said = String::new();
    log(format!("GET {url}"));
    let result = repeat(seconds, cancel, &|_| {}, || {
        let now = match health::local_status(url.as_str()) {
            Ok(code) if code == status || (status == 0 && code < 400) => {
                log(format!("HTTP {code}"));
                return Ok(());
            }
            Ok(code) => format!("HTTP {code}"),
            Err(e) => e,
        };
        // Repetir a mesma resposta a cada tentativa só encheria a saída.
        if now != said {
            log(now.clone());
            said = now.clone();
        }
        Err(now)
    });
    match result {
        Err(Halt::Failed(e)) => Err(Halt::Failed(tr!("{url} não respondeu como esperado em {seconds} segundos. Última resposta: {e}", "{url} did not respond as expected within {seconds} seconds. Last response: {e}"))),
        other => other,
    }
}

struct Real<'a> {
    app: &'a App,
    id: i64,
    hash: &'a str,
    location: Location,
    live: &'a Live,
}

#[derive(Clone, Serialize)]
struct Output {
    project: i64,
    step: usize,
}

#[derive(Clone, Serialize)]
struct Terminal<'a> {
    project: i64,
    step: usize,
    name: &'a str,
    command: &'a str,
    service: Option<&'a str>,
}

impl Real<'_> {
    fn lines(&self, step: usize, lines: &[String]) {
        if !lines.is_empty() {
            self.app.setup.push(self.id, step, lines);
            let _ = self.app.handle.emit("setup-output", Output { project: self.id, step });
        }
    }

    /// A tela abre o terminal: é lá que ele vive, e a pessoa o vê e fecha como os outros.
    fn keep(&self, at: usize, step: &Step, command: &str, service: Option<&str>) -> Result<(), Halt> {
        *self.live.opened.lock().unwrap() = None;
        let ask = Terminal { project: self.id, step: at, name: &step.name, command, service };
        self.app.handle.emit("setup-terminal", ask).map_err(|e| Halt::Failed(e.to_string()))?;
        let since = Instant::now();
        while since.elapsed() < OPENING {
            if let Some((_, error)) = self.live.opened.lock().unwrap().take().filter(|(step, _)| *step == at) {
                return if error.is_empty() { Ok(()) } else { Err(Halt::Failed(error)) };
            }
            pause(&self.live.cancel, Duration::from_millis(100))?;
        }
        Err(Halt::Failed(ts!("O terminal não abriu.", "The terminal did not open.").into()))
    }

    fn containers(&self, at: usize) -> Result<(), Halt> {
        let over = AtomicBool::new(false);
        let result = std::thread::scope(|s| {
            // O `up` tem o seu próprio cancelamento, que só existe depois que ele começa.
            s.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    if self.live.cancel.load(Ordering::Relaxed) {
                        self.app.composing.cancel(self.id);
                    }
                    std::thread::sleep(Duration::from_millis(150));
                }
            });
            let result = self.app.up_observed(self.id, None, &|lines| self.lines(at, lines));
            over.store(true, Ordering::Relaxed);
            result
        });
        if self.live.cancel.load(Ordering::Relaxed) {
            return Err(Halt::Cancelled);
        }
        match result {
            Err(e) if e == CANCELLED => Err(Halt::Cancelled),
            Err(e) => Err(Halt::Failed(e)),
            Ok(conflicts) if conflicts.is_empty() => Ok(()),
            Ok(conflicts) => Err(Halt::Failed(
                conflicts
                    .iter()
                    .map(|c| {
                        let (port, used, service) = (c.port, &c.used_by, &c.service);
                        tr!("A porta {port}, do serviço {service}, já está em uso por {used}.", "Port {port}, from service {service}, is already in use by {used}.")
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            )),
        }
    }
}

impl World for Real<'_> {
    fn exists(&self, path: &str) -> bool {
        exists(Path::new(&self.location.host_dir), path)
    }

    fn act(&self, at: usize, step: &Step) -> Result<(), Halt> {
        self.app.setup.clear(self.id, Some(at));
        let cancel = &self.live.cancel;
        if cancel.load(Ordering::Relaxed) {
            return Err(Halt::Cancelled);
        }
        match &step.what {
            What::Command { command: c, service, retry, .. } => {
                let note = |_: &str| self.lines(at, &[ts!("— não deu certo ainda; tentando de novo —", "— not working yet; trying again —").to_string()]);
                repeat(*retry, cancel, &note, || command(&self.location, c, service.as_deref(), cancel, &|lines| self.lines(at, &lines)).map_err(|e| if e.is_empty() { ts!("O comando falhou sem dizer o motivo.", "The command failed without giving a reason.").into() } else { e }))
            }
            What::Keep { command, service } => self.keep(at, step, command, service.as_deref()),
            What::Containers => self.containers(at),
            What::Wait { url, status, seconds } => wait_for(url, *status, *seconds, cancel, &|line| self.lines(at, &[line])),
            // Quem para nele é o andamento.
            What::Manual { .. } => Ok(()),
        }
    }

    fn note(&self, run: &Run) {
        let _ = store(&self.app.db.lock().unwrap(), self.id, self.hash, run);
        // O motivo que não saiu na saída (uma porta ocupada, o prazo que acabou) aparece no fim dela.
        let lines: Vec<String> = run.error.lines().map(|l| crate::tests_runner::strip_ansi(l).chars().take(LOG_LINE).collect()).collect();
        let said = |last: &String| self.app.setup.logs.lock().unwrap().get(&(self.id, run.at)).is_some_and(|l| l.lines.contains(last));
        if lines.last().is_some_and(|last| !said(last)) {
            self.app.setup.push(self.id, run.at, &lines);
        }
        let _ = self.app.handle.emit("setup-changed", self.id);
    }

    fn now(&self) -> i64 {
        crate::now()
    }
}

/// Uma pasta vazia não conta: é o que sobra de um volume montado no container.
fn exists(root: &Path, path: &str) -> bool {
    let at = root.join(path);
    match std::fs::metadata(&at) {
        Ok(m) if m.is_dir() => std::fs::read_dir(&at).is_ok_and(|mut d| d.next().is_some()),
        Ok(_) => true,
        Err(_) => false,
    }
}

/// Começa ou continua, em segundo plano. Só a receita que está guardada, aprovada e que a tela mostrou.
fn go(a: &App, id: i64, hash: String, action: Action) -> Result<(), String> {
    let location = crate::runner::resolve(&a.project(id)?.path)?;
    if !Path::new(&location.host_dir).is_dir() {
        return Err(ts!("Pasta não encontrada", "Folder not found").into());
    }
    let live = Arc::new(Live::default());
    let (steps, mut run, confirmed) = {
        let mut all = a.setup.live.lock().unwrap();
        if all.contains_key(&id) {
            return Err(busy());
        }
        let db = a.db.lock().unwrap();
        let now = saved(&db, id)?;
        if !now.ready() || recipe::hash(&now.steps) != hash {
            return Err(changed());
        }
        // As regras podem ter mudado desde que ela foi guardada.
        let steps = recipe::check(now.steps)?;
        if recipe::hash(&steps) != hash {
            return Err(changed());
        }
        let (run, confirmed) = drive::prepare(last(&db, id, &hash, false)?, steps.len(), &action)?;
        store(&db, id, &hash, &run)?;
        all.insert(id, live.clone());
        (steps, run, confirmed)
    };
    if matches!(action, Action::Start { .. }) {
        a.setup.clear(id, None);
    }
    let app = a.clone();
    std::thread::spawn(move || {
        // Sai da lista mesmo se algo der errado aqui dentro: senão o projeto ficaria preso.
        struct Leave(App, i64);
        impl Drop for Leave {
            fn drop(&mut self) {
                self.0.setup.live.lock().unwrap().remove(&self.1);
                let _ = self.0.handle.emit("setup-changed", self.1);
            }
        }
        let _leave = Leave(app.clone(), id);
        let windows = is_windows(&location);
        let world = Real { app: &app, id, hash: &hash, location, live: &live };
        drive::drive(&steps, &mut run, confirmed, windows, &world);
    });
    Ok(())
}

// Tela --------------------------------------------------------------------------------------------

#[derive(Serialize)]
pub struct StepView {
    #[serde(flatten)]
    step: Step,
    /// Pede confirmação própria toda vez.
    destroys: bool,
    /// Não estava, assim, na última receita aprovada.
    fresh: bool,
}

impl StepView {
    pub fn new(step: Step, before: &[Step]) -> Self {
        StepView { destroys: step.wipes(), fresh: !before.contains(&step), step }
    }
}

/// A receita da equipe diante da que está neste computador.
#[derive(Serialize)]
pub struct TeamView {
    author: String,
    at: String,
    problem: String,
    same: bool,
    /// A daqui veio desta: a diferença é só o que a pessoa mudou.
    mine: bool,
}

#[derive(Serialize)]
pub struct View {
    team: Option<TeamView>,
    steps: Vec<StepView>,
    hash: String,
    approved: bool,
    /// Já houve uma aprovação, de outra versão da receita.
    changed: bool,
    run: Option<Run>,
    /// Há um passo executando agora.
    live: bool,
    services: Vec<String>,
    docker: bool,
    folder: String,
}

fn services(a: &App, id: i64) -> Result<(Vec<String>, Vec<(String, u16, u16)>, bool, Location), String> {
    let loaded = a.load(&a.project(id)?, false)?;
    let config = loaded.config.unwrap_or_default();
    let ports = config.services.iter().flat_map(|(name, s)| s.ports.iter().filter_map(move |p| Some((name.clone(), p.published?, p.target)))).collect();
    Ok((config.services.keys().cloned().collect(), ports, loaded.has_compose, loaded.location))
}

/// Traz a receita da equipe para quem não tem uma própria. Não aprova nem executa.
fn follow(db: &Connection, id: i64, team: &[Step]) -> Result<(), String> {
    let now = saved(db, id)?;
    let same = now.steps == team;
    if (now.untouched() || same) && !(same && now.team == recipe::hash(team)) { take(db, id, team) } else { Ok(()) }
}

fn view(a: &App, id: i64) -> Result<View, String> {
    let (services, _, docker, location) = services(a, id)?;
    let team = crate::org::recipes::of_folder(a, id);
    let all = a.setup.live.lock().unwrap();
    let live = all.contains_key(&id);
    let db = a.db.lock().unwrap();
    if let Some(Ok(steps)) = team.as_ref().map(|t| &t.steps).filter(|_| !live) {
        follow(&db, id, steps)?;
    }
    drop(all);
    let now = saved(&db, id)?;
    let hash = recipe::hash(&now.steps);
    let team = team.map(|t| {
        let theirs = t.steps.as_ref().map(|s| recipe::hash(s)).unwrap_or_default();
        TeamView { author: t.author, at: t.at, same: theirs == hash, mine: !theirs.is_empty() && theirs == now.team, problem: t.steps.err().unwrap_or_default() }
    });
    let approved = now.ready();
    let run = last(&db, id, &hash, live)?;
    let before = now.approved.unwrap_or_default();
    Ok(View {
        team,
        changed: !approved && !before.is_empty(),
        steps: now.steps.into_iter().map(|step| StepView::new(step, &before)).collect(),
        hash,
        approved,
        run,
        live,
        services,
        docker,
        folder: location.exec_dir,
    })
}

#[tauri::command]
pub async fn setup_state(app: State<'_, App>, id: i64) -> Result<View, String> {
    blocking(app, move |a| view(&a, id)).await
}

/// Uma receita para começar. Lê os arquivos da pasta e não executa nada do projeto.
#[tauri::command]
pub async fn setup_suggest(app: State<'_, App>, id: i64) -> Result<Vec<Step>, String> {
    blocking(app, move |a| {
        let (services, ports, docker, location) = services(&a, id)?;
        let checks: Vec<String> = health::list(&a.db.lock().unwrap(), Some(id))?.into_iter().map(|c| c.url).collect();
        // Sem o `vendor`, o compose do Sail pode não abrir: o serviço dele tem nome conhecido.
        let named = if services.is_empty() { vec!["laravel.test".to_string()] } else { services.clone() };
        let sail = sail::app_service(&location.host_dir, &named);
        let found = recipe::Found { root: Path::new(&location.host_dir), docker, services: &services, ports: &ports, sail: sail.as_deref(), checks: &checks, windows: is_windows(&location) };
        Ok(recipe::suggest(&found))
    })
    .await
}

#[tauri::command]
pub async fn setup_save(app: State<'_, App>, id: i64, steps: Vec<Step>) -> Result<View, String> {
    blocking(app, move |a| {
        a.project(id)?;
        let steps = recipe::check(steps)?;
        {
            let live = a.setup.live.lock().unwrap();
            if live.contains_key(&id) {
                return Err(busy());
            }
            save(&a.db.lock().unwrap(), id, &steps)?;
        }
        view(&a, id)
    })
    .await
}

/// Troca a receita daqui pela da equipe, a pedido da pessoa.
#[tauri::command]
pub async fn setup_use_team(app: State<'_, App>, id: i64) -> Result<View, String> {
    blocking(app, move |a| {
        let team = crate::org::recipes::of_folder(&a, id).ok_or(ts!("A equipe não tem mais uma receita para este projeto.", "The team no longer has a recipe for this project."))?;
        let steps = team.steps?;
        {
            let live = a.setup.live.lock().unwrap();
            if live.contains_key(&id) {
                return Err(busy());
            }
            take(&a.db.lock().unwrap(), id, &steps)?;
        }
        view(&a, id)
    })
    .await
}

#[tauri::command]
pub async fn setup_approve(app: State<'_, App>, id: i64, hash: String) -> Result<View, String> {
    blocking(app, move |a| {
        approve(&a.db.lock().unwrap(), id, &hash)?;
        // O aviso de que ela mudou já não vale.
        crate::org::alerts::changed(&a);
        view(&a, id)
    })
    .await
}

#[tauri::command]
pub async fn setup_run(app: State<'_, App>, id: i64, hash: String, action: Action) -> Result<View, String> {
    blocking(app, move |a| {
        go(&a, id, hash, action)?;
        view(&a, id)
    })
    .await
}

#[tauri::command]
pub fn setup_stop(app: State<'_, App>, id: i64) {
    app.setup.stop(id);
}

#[derive(Default, Serialize)]
pub struct LogView {
    lines: Vec<String>,
    cut: usize,
}

#[tauri::command]
pub fn setup_log(app: State<'_, App>, id: i64, step: usize) -> LogView {
    app.setup.logs.lock().unwrap().get(&(id, step)).map(|l| LogView { lines: l.lines.iter().cloned().collect(), cut: l.cut }).unwrap_or_default()
}

/// A tela abriu (ou não) o terminal que o passo pediu.
#[tauri::command]
pub fn setup_opened(app: State<'_, App>, id: i64, step: usize, error: String) {
    if let Some(live) = app.setup.live.lock().unwrap().get(&id) {
        *live.opened.lock().unwrap() = Some((step, error));
    }
}

fn needs_of(a: &App, id: i64, steps: &[Step]) -> Result<Vec<needs::Need>, String> {
    let location = crate::runner::resolve(&a.project(id)?.path)?;
    let root = location.host_dir.clone();
    needs::find(steps, &location, &|path| exists(Path::new(&root), path))
}

/// O que a receita guardada usa e falta neste computador. Não executa nenhum passo.
#[tauri::command]
pub async fn setup_needs(app: State<'_, App>, id: i64) -> Result<Vec<needs::Need>, String> {
    blocking(app, move |a| {
        let steps = saved(&a.db.lock().unwrap(), id)?.steps;
        needs_of(&a, id, &steps)
    })
    .await
}

/// O texto para a pessoa conferir antes de pedir ajuda à IA. Nada é enviado aqui.
#[tauri::command]
pub async fn setup_help_text(app: State<'_, App>, id: i64, hash: String) -> Result<String, String> {
    blocking(app, move |a| {
        let location = crate::runner::resolve(&a.project(id)?.path)?;
        let (steps, run) = {
            let db = a.db.lock().unwrap();
            (saved(&db, id)?.steps, last(&db, id, &hash, true)?)
        };
        let run = run.filter(|r| r.status == Status::Failed && recipe::hash(&steps) == hash).ok_or_else(|| ts!("O preparo não está mais parado em um erro.", "The setup is no longer stopped at an error.").to_string())?;
        let output: Vec<String> = a.setup.logs.lock().unwrap().get(&(id, run.at)).map(|l| l.lines.iter().cloned().collect()).unwrap_or_default();
        // Sem conseguir conferir os programas, o pedido vai sem isso.
        let missing: Vec<String> = needs_of(&a, id, &steps).unwrap_or_default().into_iter().map(|n| n.told()).collect();
        Ok(help::text(&steps, &run, &output, &missing, needs::system(&location), &help::secrets(Path::new(&location.host_dir))))
    })
    .await
}
