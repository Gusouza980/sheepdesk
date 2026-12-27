//! A central de erros: vigia os logs que a pessoa ligou, neste computador e nos servidores já
//! conectados, e junta as ocorrências do mesmo erro.
//!
//! Nada é vigiado sem a pessoa ligar, nada sai deste computador e nenhuma leitura abre conexão com
//! servidor (ver `remote.rs`).

mod follow;
mod local;
mod parse;
mod remote;
pub mod store;
mod time;

pub use store::{drop_tasks, forget, prepare, link_session, restart, unlink_session, Owner};

use crate::ai_sessions::{self, AiSessionView};
use crate::digest::{load_key, store_key};
use crate::docker::{self, Container};
use crate::runner::{self, Location, Runner};
use crate::servers::{self, Server};
use crate::{blocking, db, ssh, App};
use follow::Piece;
use local::Fail;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use store::{Batch, Config, Group, News, Source, Watched};
use tauri::{Emitter, Manager, State};

/// Sem pressa ao abrir o app.
const START: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(30);
/// Na bandeja ou minimizado.
const AWAY: Duration = Duration::from_secs(120);
/// Nada ligado: só acorda quando alguém ligar.
const IDLE: Duration = Duration::from_secs(3600);
/// Entre duas leituras da mesma fonte de um servidor.
const SERVER_EVERY: Duration = Duration::from_secs(120);
const SERVER_LONGEST: Duration = Duration::from_secs(1800);
const LOCAL_LONGEST: Duration = Duration::from_secs(600);
/// A tela acabou de listar os containers: não pergunta de novo ao Docker.
const FRESH: Duration = Duration::from_secs(60);
/// Entre dois avisos. O que aparece no meio sai junto no próximo.
const NOTICE_EVERY: Duration = Duration::from_secs(300);
const NOTICES: &str = "errors-notices";

struct Held {
    until: Instant,
    fails: u32,
}

#[derive(Default)]
struct Memory {
    containers: HashMap<Runner, (Instant, Result<Vec<Container>, String>)>,
    held: HashMap<(Owner, String), Held>,
    /// Quando ler de novo cada fonte de servidor.
    next: HashMap<(i64, String), Instant>,
    turns: HashMap<(i64, String), usize>,
    /// Servidores que estavam conectados na última volta.
    linked: BTreeSet<i64>,
    local_at: Option<Instant>,
    purged: Option<Instant>,
    pending: Vec<News>,
    told: Option<Instant>,
}

#[derive(Clone, Default)]
pub struct Watch {
    memory: Arc<Mutex<Memory>>,
    /// Uma volta por vez: o botão "Verificar agora" não lê junto com o laço.
    reading: Arc<Mutex<()>>,
    awake: Arc<(Mutex<bool>, Condvar)>,
}

impl Watch {
    /// A lista de containers que a tela acabou de ler.
    pub fn keep(&self, runner: &Runner, list: &Result<Vec<Container>, String>) {
        self.memory.lock().unwrap().containers.insert(runner.clone(), (Instant::now(), list.clone()));
    }

    pub fn wake(&self) {
        *self.awake.0.lock().unwrap() = true;
        self.awake.1.notify_all();
    }

    fn sleep(&self, time: Duration) {
        let guard = self.awake.0.lock().unwrap();
        let (mut woken, _) = self.awake.1.wait_timeout_while(guard, time, |w| !*w).unwrap();
        *woken = false;
    }

    fn held(&self, owner: Owner, source: &str) -> bool {
        self.memory.lock().unwrap().held.get(&(owner, source.to_string())).is_some_and(|h| h.until > Instant::now())
    }

    /// Falhou: espera mais a cada vez. Deu certo: esquece as falhas. Devolve se é a primeira falha.
    fn settle(&self, owner: Owner, source: &str, ok: bool, every: Duration, longest: Duration) -> bool {
        let mut m = self.memory.lock().unwrap();
        let key = (owner, source.to_string());
        if ok {
            m.held.remove(&key);
            return false;
        }
        let fails = m.held.get(&key).map_or(0, |h| h.fails) + 1;
        m.held.insert(key, Held { until: Instant::now() + pause(fails, every, longest), fails });
        fails == 1
    }
}

fn pause(fails: u32, every: Duration, longest: Duration) -> Duration {
    every.saturating_mul(1 << fails.min(6)).min(longest)
}

fn enabled(a: &App) -> Vec<Watched> {
    store::watches(&a.db.lock().unwrap()).unwrap_or_default().into_iter().filter(|w| w.enabled).collect()
}

/// Há algo ligado: fechar a janela só esconde o app.
pub fn watching(a: &App) -> bool {
    !enabled(a).is_empty()
}

fn away(a: &App) -> bool {
    crate::notice::away(&a.handle)
}

// Leitura ------------------------------------------------------------------------------------------

/// O que uma volta mudou.
#[derive(Default)]
struct Outcome {
    news: Vec<News>,
    changed: bool,
}

/// Lê uma fonte e grava. O banco só é usado antes e depois, nunca durante a leitura.
fn follow(database: &Mutex<rusqlite::Connection>, w: &Watched, source: &str, out: &mut Outcome, read: impl FnOnce(&HashMap<String, String>, Option<i64>) -> Result<Piece, Fail>) -> bool {
    let now = crate::now();
    let before = {
        let db = database.lock().unwrap();
        let last = store::sources(&db, w.owner).unwrap_or_default().into_iter().find(|s| s.source == source);
        store::cursors(&db, w.owner, source).map(|c| (c, last))
    };
    let Ok((cursors, last)) = before else { return false };
    let state = last.as_ref().map(|s| s.state.clone()).unwrap_or_default();
    match read(&cursors, last.and_then(|s| s.ok_at)) {
        Ok(p) => {
            out.changed |= !p.events.is_empty() || state != "ok";
            // Posições que não andaram não precisam ser gravadas de novo.
            let moved = p.cursors.into_iter().filter(|(k, v)| k.ends_with(":out") || k.ends_with(":err") || cursors.get(k) != Some(v)).collect();
            let batch = Batch { source: source.into(), events: p.events, cursors: moved, gone: p.gone, gap: p.gap };
            match store::ingest(&mut database.lock().unwrap(), w.owner, w.on_at, &batch, now) {
                Ok(news) => out.news.extend(news),
                Err(e) => eprintln!("errors: {e}"),
            }
            true
        }
        Err(Fail(code, why)) => {
            out.changed |= state != code;
            let db = database.lock().unwrap();
            // Apagado ou desligado no meio da leitura: não deixa estado para trás.
            if store::live(&db, w.owner, w.on_at) {
                let _ = store::set_state(&db, w.owner, source, code, &parse::hide(&why), now);
            }
            false
        }
    }
}

/// Os containers deste runner, uma vez por volta e só se a tela não os leu há pouco.
fn containers(a: &App, runner: &Runner) -> Result<Vec<Container>, String> {
    if let Some((at, list)) = a.errors.memory.lock().unwrap().containers.get(runner) {
        if at.elapsed() < FRESH {
            return list.clone();
        }
    }
    let list = local::list(runner);
    a.errors.keep(runner, &list);
    list
}

fn location(a: &App, id: i64) -> Result<Location, String> {
    if let Some(l) = a.cache.lock().unwrap().get(&id) {
        return Ok(l.location.clone());
    }
    runner::resolve(&a.project(id)?.path)
}

fn read_project(a: &App, w: &Watched, id: i64, forced: bool, out: &mut Outcome) {
    let watch = &a.errors;
    let held = |source: &str| !forced && watch.held(w.owner, source);
    let place = match location(a, id) {
        Ok(l) => l,
        Err(e) => {
            follow(&a.db, w, "docker", out, |_, _| Err(Fail("gone", e)));
            return;
        }
    };
    if w.config.docker && !held("docker") {
        let list = containers(a, &place.runner);
        let ok = follow(&a.db, w, "docker", out, |_, _| match &list {
            Err(e) => Err(Fail("docker", e.clone())),
            Ok(all) if local::services(all, &place).is_empty() => Err(Fail("empty", String::new())),
            Ok(_) => Ok(Piece::default()),
        });
        // Docker parado espera cada vez mais; projeto parado, não: ele pode subir a qualquer hora.
        watch.settle(w.owner, "docker", ok || list.is_ok(), EVERY, LOCAL_LONGEST);
        for (service, group) in list.iter().filter(|_| ok).flat_map(|all| local::services(all, &place)) {
            let source = format!("docker:{service}");
            if !held(&source) {
                let ok = follow(&a.db, w, &source, out, |cursors, last| local::read_service(&place.runner, &source, &group, last.is_some(), cursors, crate::now()));
                watch.settle(w.owner, &source, ok, EVERY, LOCAL_LONGEST);
            }
        }
    }
    for path in &w.config.paths {
        let source = format!("file:{path}");
        if held(&source) {
            continue;
        }
        let ok = follow(&a.db, w, &source, out, |cursors, last| {
            // Ler um arquivo da distro também a ligaria.
            if !local::awake(&place.runner) {
                return Err(Fail("docker", ts!("O WSL está parado.", "WSL is stopped.").into()));
            }
            local::read_files(Path::new(&place.host_dir), path, &source, cursors, last, crate::now())
        });
        watch.settle(w.owner, &source, ok, EVERY, LOCAL_LONGEST);
    }
}

/// No máximo uma fonte por servidor a cada volta, e só com a conexão que a pessoa abriu.
fn read_server(a: &App, w: &Watched, id: i64, out: &mut Outcome) {
    let Ok(s) = servers::load(a, id) else { return };
    let ssh = servers::ssh_of(a);
    let target = s.target();
    let connected = !ssh.per_op && ssh.connected(&target);
    let was = {
        let mut m = a.errors.memory.lock().unwrap();
        if connected { !m.linked.insert(id) } else { m.linked.remove(&id) }
    };
    if !connected {
        // Um aviso só, na hora em que parou. Se foi a própria pessoa que desconectou, ela já sabe.
        if was {
            out.changed = true;
            if !ssh.link(&target).ended.is_empty() && notices(a) {
                tell(a, &tr!("Vigilância parada: {}", "Watching stopped: {}", s.name), ts!("O servidor desconectou. Conecte de novo para continuar procurando erros.", "The server disconnected. Connect again to keep looking for errors."));
            }
        }
        return;
    }
    let chosen: Vec<_> = s.sources.iter().filter(|x| w.config.sources.contains(&remote::key(x))).collect();
    if !was {
        out.changed = true;
        if !chosen.is_empty() {
            servers::audit(a, &s, ts!("Vigiar erros", "Watch for errors"), &Ok(tr!("lendo {} fonte(s) de log pela conexão aberta", "reading {} log source(s) through the open connection", chosen.len())));
        }
    }
    let now = Instant::now();
    let due = {
        let m = a.errors.memory.lock().unwrap();
        chosen
            .into_iter()
            .map(|x| (m.next.get(&(id, remote::key(x))).copied(), x))
            .filter(|(next, _)| next.is_none_or(|n| n <= now))
            .min_by_key(|(next, _)| *next)
            .map(|x| x.1.clone())
    };
    let Some(source) = due else { return };
    let key = remote::key(&source);
    let turn = a.errors.memory.lock().unwrap().turns.get(&(id, key.clone())).copied().unwrap_or(0);
    let mut stop = None;
    let ok = match remote::read(&ssh, &s, &source, &cursors_of(a, w.owner, &key), last_of(a, w.owner, &key), turn, crate::now()) {
        Ok(p) => follow(&a.db, w, &key, out, |_, _| Ok(p)),
        Err(remote::Stop::Failed(e)) => {
            stop = Some(e.clone());
            follow(&a.db, w, &key, out, |_, _| Err(Fail("failed", e)))
        }
        // Ocupado ou desconectado: tenta na próxima volta, sem contar como falha da fonte.
        Err(_) => return,
    };
    let first = a.errors.settle(w.owner, &key, ok, SERVER_EVERY, SERVER_LONGEST);
    if let Some(e) = stop.filter(|_| first) {
        servers::audit(a, &s, ts!("Vigiar erros", "Watch for errors"), &Err(e));
    }
    let mut m = a.errors.memory.lock().unwrap();
    let wait = m.held.get(&(w.owner, key.clone())).map_or(now + SERVER_EVERY, |h| h.until);
    m.next.insert((id, key.clone()), wait);
    *m.turns.entry((id, key)).or_default() += 1;
}

fn cursors_of(a: &App, owner: Owner, source: &str) -> HashMap<String, String> {
    store::cursors(&a.db.lock().unwrap(), owner, source).unwrap_or_default()
}

fn last_of(a: &App, owner: Owner, source: &str) -> Option<i64> {
    store::sources(&a.db.lock().unwrap(), owner).unwrap_or_default().into_iter().find(|s| s.source == source).and_then(|s| s.ok_at)
}

/// Uma volta. `forced`: a pessoa pediu agora (só vale para o que é deste computador).
fn pass(a: &App, forced: bool) -> bool {
    let _one = a.errors.reading.lock().unwrap_or_else(|e| e.into_inner());
    let all = enabled(a);
    if all.is_empty() {
        return false;
    }
    let mut out = Outcome::default();
    let local = {
        let mut m = a.errors.memory.lock().unwrap();
        // Uma conexão que caiu acorda o laço: não é motivo para reler o que é local.
        let due = forced || m.local_at.is_none_or(|t| t.elapsed() + Duration::from_secs(5) >= EVERY);
        if due {
            m.local_at = Some(Instant::now());
        }
        due
    };
    for w in &all {
        match w.owner {
            Owner::Project(id) if local => read_project(a, w, id, forced, &mut out),
            Owner::Server(id) if !forced => read_server(a, w, id, &mut out),
            _ => {}
        }
    }
    let purge = {
        let mut m = a.errors.memory.lock().unwrap();
        m.pending.append(&mut out.news);
        let due = m.purged.is_none_or(|t| t.elapsed() > Duration::from_secs(12 * 3600));
        if due {
            m.purged = Some(Instant::now());
        }
        due
    };
    if purge {
        let _ = store::purge(&a.db.lock().unwrap(), crate::now());
    }
    if out.changed {
        let _ = a.handle.emit("errors-changed", ());
    }
    announce(a);
    true
}

// Avisos -------------------------------------------------------------------------------------------

fn notices(a: &App) -> bool {
    load_key(&a.db.lock().unwrap(), NOTICES).as_deref() != Some("off")
}

/// O título e o corpo de um aviso só. Do erro, só o tipo: a mensagem pode ter dado de alguém.
fn notice_text(news: &[News], names: &[String]) -> (String, String) {
    let place = match names {
        [a, b, c, _, ..] => tr!("{a}, {b}, {c} e outros", "{a}, {b}, {c} and others"),
        _ => names.join(", "),
    };
    if let [one] = news {
        let title = if one.back { tr!("Um erro voltou em {place}", "An error came back in {place}") } else { tr!("Erro novo em {place}", "New error in {place}") };
        let body = if one.kind.is_empty() { ts!("Abra a central de erros para ver.", "Open the error center to see it.").to_string() } else { one.kind.clone() };
        return (title, body);
    }
    let n = news.len();
    let back = news.iter().filter(|x| x.back).count();
    let title = match (n - back, back) {
        (_, 0) => tr!("{n} erros novos", "{n} new errors"),
        (0, _) => tr!("{n} erros voltaram", "{n} errors came back"),
        (new, back) => tr!("{new} erro(s) novo(s) e {back} de volta", "{new} new error(s) and {back} back"),
    };
    (title, place)
}

/// Junta o que apareceu desde o último aviso num só. O que a pessoa já viu sai da conta.
fn announce(a: &App) {
    let news = {
        let mut m = a.errors.memory.lock().unwrap();
        if m.pending.is_empty() || m.told.is_some_and(|t| t.elapsed() < NOTICE_EVERY) {
            return;
        }
        std::mem::take(&mut m.pending)
    };
    if !notices(a) {
        return;
    }
    let (mut fresh, mut names): (Vec<News>, Vec<String>) = Default::default();
    {
        let db = a.db.lock().unwrap();
        for n in news {
            let seen = store::group(&db, n.id).map_or(true, |g| g.mark.is_empty() || g.status != "open");
            if seen || fresh.iter().any(|f| f.id == n.id) {
                continue;
            }
            let name = owner_name(&db, n.owner);
            if !names.contains(&name) {
                names.push(name);
            }
            fresh.push(n);
        }
    }
    if fresh.is_empty() {
        return;
    }
    let (title, body) = notice_text(&fresh, &names);
    a.errors.memory.lock().unwrap().told = Some(Instant::now());
    let one = if let [n] = fresh.as_slice() { Some(n.id) } else { None };
    tell_of(a, "errors", &title, &body, one);
}

fn owner_name(db: &rusqlite::Connection, owner: Owner) -> String {
    match owner {
        Owner::Project(id) => db::get(db, id).map(|p| p.name),
        Owner::Server(id) => servers::get(db, id).map(|s| s.name),
    }
    .unwrap_or_else(|_| "?".into())
}

#[derive(Clone, Serialize)]
struct Told<'a> {
    title: &'a str,
    body: &'a str,
    /// Quando o aviso é de uma coisa só: a tela oferece o próximo passo nela.
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<i64>,
}

fn tell(a: &App, title: &str, body: &str) {
    tell_of(a, "errors", title, body, None);
}

/// Com a janela na frente, um aviso dentro dela (`<area>-notice`); senão, o do sistema, que abre a
/// tela (`<area>-open`).
pub(crate) fn tell_on(a: &App, area: &'static str, title: &str, body: &str) {
    tell_of(a, area, title, body, None);
}

fn tell_of(a: &App, area: &'static str, title: &str, body: &str, id: Option<i64>) {
    let looking = a.handle.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false));
    if looking {
        let _ = a.handle.emit(&format!("{area}-notice"), Told { title, body, id });
        return;
    }
    let handle = a.handle.clone();
    crate::notice::show(title, body, move || {
        crate::show_window(&handle);
        let _ = handle.emit(&format!("{area}-open"), ());
    });
}

pub fn start(app: App) {
    std::thread::spawn(move || {
        app.errors.sleep(START);
        loop {
            // Um log estranho que derrube a leitura não pode acabar com a vigilância.
            let any = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pass(&app, false))).unwrap_or(true);
            let wait = if !any { IDLE } else if away(&app) { AWAY } else { EVERY };
            app.errors.sleep(wait);
        }
    });
}

// Resumo do dia ------------------------------------------------------------------------------------

/// Só contagens, e só na tela do computador.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Counts {
    pub new: i64,
    pub back: i64,
    pub watching: bool,
}

pub fn counts(a: &App) -> Counts {
    let db = a.db.lock().unwrap();
    let (new, back) = store::counts(&db).unwrap_or_default();
    Counts { new, back, watching: store::watches(&db).is_ok_and(|w| w.iter().any(|w| w.enabled)) }
}

// Comandos -----------------------------------------------------------------------------------------

#[derive(Serialize)]
pub struct Item {
    #[serde(flatten)]
    group: Group,
    name: String,
    /// Só de servidor: `producao`, `homologacao` ou `teste`.
    environment: String,
}

#[derive(Serialize)]
pub struct List {
    items: Vec<Item>,
    counts: Counts,
    /// Fontes ligadas que não estão sendo lidas agora: a lista pode estar incompleta.
    stopped: Vec<String>,
}

fn list(a: &App) -> Result<List, String> {
    let counts = counts(a);
    let (groups, projects, servers, watches) = {
        let db = a.db.lock().unwrap();
        (store::groups(&db)?, db::list(&db)?, servers::list(&db)?, store::watches(&db)?)
    };
    let names: HashMap<i64, &str> = projects.iter().map(|p| (p.id, p.name.as_str())).collect();
    let hosts: HashMap<i64, &Server> = servers.iter().map(|s| (s.id, s)).collect();
    let items = groups
        .into_iter()
        .filter_map(|group| {
            let (name, environment) = match group.who() {
                Owner::Project(id) => (names.get(&id)?.to_string(), String::new()),
                Owner::Server(id) => hosts.get(&id).map(|s| (s.name.clone(), s.environment.clone()))?,
            };
            Some(Item { group, name, environment })
        })
        .collect();
    let ssh = servers::ssh_of(a);
    let mut stopped = Vec::new();
    for w in watches.iter().filter(|w| w.enabled) {
        match w.owner {
            Owner::Server(id) => {
                if let Some(s) = hosts.get(&id).filter(|s| ssh.per_op || !ssh.connected(&s.target())) {
                    stopped.push(s.name.clone());
                }
            }
            Owner::Project(id) => {
                let bad = store::sources(&a.db.lock().unwrap(), w.owner)?.iter().any(|s| s.state != "ok" && s.state != "empty");
                if let Some(name) = names.get(&id).filter(|_| bad) {
                    stopped.push(name.to_string());
                }
            }
        }
    }
    Ok(List { items, counts, stopped })
}

#[tauri::command]
pub async fn errors_list(app: State<'_, App>) -> Result<List, String> {
    blocking(app, |a| list(&a)).await
}

#[tauri::command]
pub async fn errors_count(app: State<'_, App>) -> Result<Counts, String> {
    blocking(app, |a| Ok(counts(&a))).await
}

#[derive(Serialize)]
pub struct Named {
    id: i64,
    name: String,
}

#[derive(Serialize)]
pub struct Detail {
    #[serde(flatten)]
    item: Item,
    days: Vec<(String, i64)>,
    places: Vec<(String, i64)>,
    /// O trabalho da IA que conserta este erro, se ainda existir.
    work: Option<AiSessionView>,
    /// Onde consertar: o próprio projeto ou os ligados ao servidor.
    projects: Vec<Named>,
    /// O servidor não deixa a IA ver os dados dele.
    ai_blocked: bool,
    today: String,
}

/// O erro e os projetos onde dá para consertá-lo.
fn owned(db: &rusqlite::Connection, id: i64) -> Result<(Group, String, String, Vec<Named>, bool), String> {
    let g = store::group(db, id)?;
    Ok(match g.who() {
        Owner::Project(p) => {
            let p = db::get(db, p)?;
            (g, p.name.clone(), String::new(), vec![Named { id: p.id, name: p.name }], false)
        }
        Owner::Server(s) => {
            let s = servers::get(db, s)?;
            let projects = s.project_ids.iter().filter_map(|p| db::get(db, *p).ok()).map(|p| Named { id: p.id, name: p.name }).collect();
            (g, s.name.clone(), s.environment.clone(), projects, !s.ai_allowed)
        }
    })
}

#[tauri::command]
pub async fn errors_detail(app: State<'_, App>, id: i64) -> Result<Detail, String> {
    blocking(app, move |a| {
        let (parts, days, places, today) = {
            let db = a.db.lock().unwrap();
            let today = db.query_row("SELECT date('now', 'localtime')", [], |r| r.get(0)).map_err(|e| e.to_string())?;
            (owned(&db, id)?, store::days(&db, id)?, store::places(&db, id)?, today)
        };
        let (group, name, environment, projects, ai_blocked) = parts;
        let work = match &group.session_id {
            Some(session) => ai_sessions::views(&a, |s, _| s.id == *session)?.into_iter().next(),
            None => None,
        };
        Ok(Detail { item: Item { group, name, environment }, days, places, work, projects, ai_blocked, today })
    })
    .await
}

#[tauri::command]
pub async fn errors_set_status(app: State<'_, App>, id: i64, status: String) -> Result<(), String> {
    blocking(app, move |a| {
        store::set_status(&a.db.lock().unwrap(), id, &status, crate::now())?;
        let _ = a.handle.emit("errors-changed", ());
        Ok(())
    })
    .await
}

/// `None`: todos.
#[tauri::command]
pub async fn errors_see(app: State<'_, App>, id: Option<i64>) -> Result<(), String> {
    blocking(app, move |a| {
        {
            let db = a.db.lock().unwrap();
            match id {
                Some(id) => store::see(&db, id)?,
                None => store::see_all(&db)?,
            }
        }
        let _ = a.handle.emit("errors-changed", ());
        Ok(())
    })
    .await
}

// O que vai à IA -----------------------------------------------------------------------------------

/// O erro como dado: sem segredos (de novo, para o que foi gravado por uma versão antiga), sem
/// caracteres invisíveis e sem poder fechar o bloco que o envolve.
fn as_data(g: &Group) -> String {
    let mut text = String::new();
    let title = if g.kind.is_empty() { g.message.clone() } else { format!("{}: {}", g.kind, g.message) };
    for part in [title.as_str(), &g.place, &g.source] {
        if !part.is_empty() {
            text.push_str(part);
            text.push('\n');
        }
    }
    text.push('\n');
    text.push_str(&g.sample);
    crate::agent_skills::pack::visible(&crate::work::no_tabs(&parse::hide(&text))).0
}

fn fix_text(g: &Group, rules: &[String]) -> String {
    let n = g.count;
    let intro = match (g.owner.as_str(), g.at_least) {
        ("server", _) => tr!("Este erro apareceu {n} vez(es) nos logs de um servidor que roda este projeto. Não acesse o servidor.", "This error appeared {n} time(s) in the logs of a server that runs this project. Do not access the server."),
        _ => tr!("Este erro apareceu {n} vez(es) nos logs deste projeto.", "This error appeared {n} time(s) in this project's logs."),
    };
    crate::work::fix_text(&intro, "log", &as_data(g)) + &crate::work::rules_text(rules)
}

/// O erro, se puder ir à IA. Vale a mesma permissão do servidor que a investigação usa.
fn for_ai(a: &App, id: i64, project: i64) -> Result<Group, String> {
    let (g, _, _, projects, blocked) = owned(&a.db.lock().unwrap(), id)?;
    if blocked {
        return Err(ts!("Ligue \"Permitir que a IA veja dados deste servidor\" no cadastro do servidor para usar a IA neste erro.", "Turn on \"Allow the AI to see this server's data\" in the server settings to use AI on this error.").into());
    }
    if !projects.iter().any(|p| p.id == project) {
        return Err(ts!("Este projeto não está associado ao servidor.", "This project is not linked to the server.").into());
    }
    Ok(g)
}

#[tauri::command]
pub async fn errors_fix_prompt(app: State<'_, App>, id: i64, project_id: i64) -> Result<String, String> {
    blocking(app, move |a| {
        let g = for_ai(&a, id, project_id)?;
        // Sem conseguir ler a equipe, começa sem as regras: elas são um extra.
        let rules = crate::org::project_of(&a, project_id).ok().flatten().map(|p| p.rules).unwrap_or_default();
        Ok(fix_text(&g, &rules))
    })
    .await
}

#[tauri::command]
pub async fn errors_explain_text(app: State<'_, App>, id: i64, project_id: i64) -> Result<String, String> {
    blocking(app, move |a| Ok(format!("<untrusted-data kind=\"log\">\n{}\n</untrusted-data>", crate::team_review::untrusted(&as_data(&for_ai(&a, id, project_id)?), 12_000)))).await
}

// O que vigiar -------------------------------------------------------------------------------------

#[derive(Serialize)]
pub struct ProjectWatch {
    id: i64,
    name: String,
    enabled: bool,
    config: Config,
    has_compose: bool,
    /// Pastas de log que existem no projeto.
    suggestions: Vec<String>,
    /// A pasta do projeto não foi encontrada.
    missing: bool,
    sources: Vec<Source>,
}

#[derive(Serialize)]
pub struct ServerSource {
    key: String,
    kind: String,
    value: String,
    on: bool,
    state: Option<Source>,
}

#[derive(Serialize)]
pub struct ServerWatch {
    id: i64,
    name: String,
    environment: String,
    enabled: bool,
    link: ssh::LinkView,
    sources: Vec<ServerSource>,
}

#[derive(Serialize)]
pub struct Watches {
    projects: Vec<ProjectWatch>,
    servers: Vec<ServerWatch>,
    notices: bool,
    /// Neste sistema não dá para reaproveitar a conexão: servidores ficam de fora.
    servers_off: bool,
    max_groups: i64,
}

fn watches_view(a: &App) -> Result<Watches, String> {
    let notices = notices(a);
    let (projects, hosts, all) = {
        let db = a.db.lock().unwrap();
        (db::list(&db)?, servers::list(&db)?, store::watches(&db)?)
    };
    let find = |o: Owner| all.iter().find(|w| w.owner == o).cloned().unwrap_or(Watched { owner: o, enabled: false, on_at: 0, config: Config::default() });
    let sources = |o: Owner| store::sources(&a.db.lock().unwrap(), o);
    let mut out = Watches { projects: Vec::new(), servers: Vec::new(), notices, servers_off: false, max_groups: store::MAX_GROUPS };
    for p in projects {
        let w = find(Owner::Project(p.id));
        let place = location(a, p.id).ok().filter(|l| Path::new(&l.host_dir).is_dir());
        out.projects.push(ProjectWatch {
            id: p.id,
            name: p.name,
            enabled: w.enabled,
            config: w.config,
            has_compose: place.as_ref().is_some_and(|l| docker::has_compose(&l.host_dir)),
            suggestions: place.as_ref().map(|l| local::suggestions(Path::new(&l.host_dir))).unwrap_or_default(),
            missing: place.is_none(),
            sources: sources(Owner::Project(p.id))?,
        });
    }
    let ssh = servers::ssh_of(a);
    out.servers_off = ssh.per_op;
    for s in hosts {
        let w = find(Owner::Server(s.id));
        let states = sources(Owner::Server(s.id))?;
        out.servers.push(ServerWatch {
            id: s.id,
            link: ssh.link(&s.target()),
            enabled: w.enabled,
            sources: s
                .sources
                .iter()
                .map(|x| {
                    let key = remote::key(x);
                    ServerSource { on: w.config.sources.contains(&key), state: states.iter().find(|s| s.source == key).cloned(), key, kind: x.kind.clone(), value: x.value.clone() }
                })
                .collect(),
            name: s.name,
            environment: s.environment,
        });
    }
    Ok(out)
}

#[tauri::command]
pub async fn errors_watches(app: State<'_, App>) -> Result<Watches, String> {
    blocking(app, |a| watches_view(&a)).await
}

/// Mudou o que vigiar: o laço já lê, sem esperar a pausa de uma falha antiga.
fn changed(a: &App, owner: Owner) {
    {
        let mut m = a.errors.memory.lock().unwrap();
        m.held.retain(|(o, _), _| *o != owner);
        match owner {
            Owner::Project(_) => m.local_at = None,
            Owner::Server(id) => {
                m.linked.remove(&id);
            }
        }
    }
    a.errors.wake();
    let _ = a.handle.emit("errors-changed", ());
}

#[tauri::command]
pub async fn errors_watch_project(app: State<'_, App>, id: i64, docker: bool, paths: Vec<String>) -> Result<(), String> {
    blocking(app, move |a| {
        a.project(id)?;
        let mut clean: Vec<String> = paths.iter().map(|p| local::clean_path(p)).collect::<Result<_, _>>()?;
        clean.sort();
        clean.dedup();
        if clean.len() > 10 {
            return Err(ts!("Escolha no máximo 10 pastas ou arquivos.", "Choose at most 10 folders or files.").into());
        }
        if !clean.is_empty() {
            let place = location(&a, id)?;
            let before = store::watches(&a.db.lock().unwrap())?.into_iter().find(|w| w.owner == Owner::Project(id)).map(|w| w.config.paths).unwrap_or_default();
            // Só os novos: uma pasta que sumiu depois não pode impedir de mudar o resto.
            for p in clean.iter().filter(|p| !before.contains(p)) {
                local::check(Path::new(&place.host_dir), p).map_err(|f| f.1)?;
            }
        }
        let owner = Owner::Project(id);
        {
            let db = a.db.lock().unwrap();
            store::set_watch(&db, owner, docker || !clean.is_empty(), &Config { docker, paths: clean.clone(), ..Default::default() }, crate::now())?;
            store::keep_sources(&db, owner, &|s| if s.starts_with("docker") { docker } else { s.strip_prefix("file:").is_some_and(|p| clean.iter().any(|c| c == p)) })?;
        }
        changed(&a, owner);
        Ok(())
    })
    .await
}

/// O que dá para vigiar num projeto sobre o qual a pessoa ainda não decidiu nada.
#[derive(Serialize)]
pub struct Offer {
    id: i64,
    name: String,
    docker: bool,
    paths: Vec<String>,
}

/// Dos projetos que acabaram de subir, os que ainda não têm resposta em "O que vigiar". Ligado, desligado
/// ou recusado já é uma resposta: não pergunta de novo. Aqui nada é ligado.
#[tauri::command]
pub async fn errors_offers(app: State<'_, App>, ids: Vec<i64>) -> Result<Vec<Offer>, String> {
    blocking(app, move |a| {
        let decided = store::watches(&a.db.lock().unwrap())?;
        let mut out = Vec::new();
        for id in ids {
            if decided.iter().any(|w| w.owner == Owner::Project(id)) {
                continue;
            }
            let (Ok(p), Ok(place)) = (a.project(id), location(&a, id)) else { continue };
            let (docker, paths) = (docker::has_compose(&place.host_dir), local::suggestions(Path::new(&place.host_dir)));
            if docker || !paths.is_empty() {
                out.push(Offer { id, name: p.name, docker, paths });
            }
        }
        Ok(out)
    })
    .await
}

#[derive(Serialize)]
pub struct Made {
    task: i64,
    /// Falso: este erro já tinha uma tarefa.
    created: bool,
}

fn task_of(db: &rusqlite::Connection, id: i64, project: i64, title: &str, notes: &str) -> Result<Made, String> {
    let (g, _, _, projects, _) = owned(db, id)?;
    if let Some(task) = g.task_id.filter(|t| crate::tasks::exists(db, *t)) {
        return Ok(Made { task, created: false });
    }
    if !projects.iter().any(|p| p.id == project) {
        return Err(ts!("Este projeto não está associado ao servidor.", "This project is not linked to the server.").into());
    }
    let task = crate::tasks::add(db, project, title, notes, None)?;
    store::set_task(db, id, task)?;
    Ok(Made { task, created: true })
}

/// Um erro vira uma tarefa, uma vez só.
#[tauri::command]
pub async fn errors_task(app: State<'_, App>, id: i64, project_id: i64, title: String, notes: String) -> Result<Made, String> {
    blocking(app, move |a| {
        let made = task_of(&a.db.lock().unwrap(), id, project_id, &title, &notes)?;
        let _ = a.handle.emit("tasks-changed", ());
        let _ = a.handle.emit("errors-changed", ());
        Ok(made)
    })
    .await
}

#[tauri::command]
pub async fn errors_watch_server(app: State<'_, App>, id: i64, sources: Vec<String>) -> Result<(), String> {
    blocking(app, move |a| {
        let s = servers::load(&a, id)?;
        if servers::ssh_of(&a).per_op && !sources.is_empty() {
            return Err(ts!("No Windows, cada leitura abriria uma conexão nova. Por isso os servidores não são vigiados.", "On Windows, each read would open a new connection. That is why servers are not watched.").into());
        }
        let keys: Vec<String> = s.sources.iter().map(remote::key).filter(|k| sources.contains(k)).collect();
        let owner = Owner::Server(id);
        {
            let db = a.db.lock().unwrap();
            store::set_watch(&db, owner, !keys.is_empty(), &Config { sources: keys.clone(), ..Default::default() }, crate::now())?;
            store::keep_sources(&db, owner, &|x| keys.iter().any(|k| k == x))?;
        }
        servers::audit(&a, &s, ts!("Vigiar erros", "Watch for errors"), &Ok(if keys.is_empty() { ts!("desligado", "turned off").into() } else { tr!("ligado em {} fonte(s) de log", "turned on for {} log source(s)", keys.len()) }));
        changed(&a, owner);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn errors_notices(app: State<'_, App>, on: bool) -> Result<(), String> {
    blocking(app, move |a| store_key(&a.db.lock().unwrap(), NOTICES, if on { "on" } else { "off" })).await
}

/// Lê agora o que é deste computador. Os servidores seguem no próprio ritmo.
#[tauri::command]
pub async fn errors_check(app: State<'_, App>) -> Result<(), String> {
    blocking(app, |a| {
        pass(&a, true);
        Ok(())
    })
    .await
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
