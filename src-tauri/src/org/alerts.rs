//! Os avisos da organização neste computador: a leitura de tempos em tempos, o que já foi avisado ou
//! visto e quando notificar.
//!
//! Só roda com uma conta conectada e os avisos ligados. O que já foi avisado fica no banco local e
//! some quando a pessoa sai, troca de organização ou deixa de ser membro. Nada disto vai para o
//! celular, para o Supabase pessoal nem para o banco da organização.

use super::inbox::{self, Found, Item, Kind};
use super::*;
use crate::digest::{load_key, store_key, Clock};
use crate::forge_review::Entry;
use crate::team_review::{self, Read, Wait};
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::sync::Condvar;
use tauri::{Emitter, Manager};

/// `org_alert_sources`: as leituras que já aconteceram uma vez. A primeira de cada uma não avisa.
pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS org_alerts (server TEXT NOT NULL, org TEXT NOT NULL, user TEXT NOT NULL, item TEXT NOT NULL,
  notified INTEGER NOT NULL DEFAULT 0, seen INTEGER NOT NULL DEFAULT 0, last INTEGER NOT NULL, PRIMARY KEY (server, org, user, item));
CREATE TABLE IF NOT EXISTS org_alert_sources (server TEXT NOT NULL, org TEXT NOT NULL, user TEXT NOT NULL, source TEXT NOT NULL, PRIMARY KEY (server, org, user, source));";

const PREFS: &str = "org-alerts";
/// Sem pressa ao abrir o app.
const START: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(300);
/// Com erro, o intervalo dobra até aqui.
const LONGEST: Duration = Duration::from_secs(3600);
/// De quanto em quanto tempo se lê tudo da organização, e não só o que muda a toda hora.
const FULL_SECS: u64 = 1800;
/// Uma fila lida há menos que isto não é consultada de novo.
const FRESH: Duration = Duration::from_secs(240);
const FRESH_SCREEN: Duration = Duration::from_secs(60);
/// Projetos por rodada em segundo plano, do lido há mais tempo para o mais novo.
const PER_PASS: usize = 12;
/// Um item que sumiu é lembrado por este tempo: se voltar, não avisa outra vez.
const KEEP_DAYS: i64 = 120;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub on: bool,
    /// Os tipos que não avisam. Continuam na caixa.
    pub off: Vec<Kind>,
    pub quiet: bool,
    /// Minutos desde a meia-noite. O silêncio pode atravessar a meia-noite.
    pub from: u32,
    pub to: u32,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { on: true, off: Vec::new(), quiet: false, from: 20 * 60, to: 8 * 60 }
    }
}

impl Prefs {
    fn check(&self) -> Result<(), String> {
        if self.from >= 24 * 60 || self.to >= 24 * 60 {
            return Err(ts!("Horário inválido", "Invalid time").into());
        }
        if self.quiet && self.from == self.to {
            return Err(ts!("O silêncio precisa começar e terminar em horários diferentes.", "Quiet hours need to start and end at different times.").into());
        }
        Ok(())
    }

    fn silent(&self, minutes: u32) -> bool {
        self.quiet && if self.from < self.to { (self.from..self.to).contains(&minutes) } else { minutes >= self.from || minutes < self.to }
    }
}

fn prefs(db: &Connection) -> Prefs {
    load_key(db, PREFS).and_then(|t| serde_json::from_str::<Prefs>(&t).ok()).filter(|p| p.check().is_ok()).unwrap_or_default()
}

// O que já foi lido --------------------------------------------------------------------------------

struct Held {
    until: Instant,
    fails: u32,
    /// O serviço pediu para esperar: nem a tela insiste.
    limit: bool,
    text: String,
}

#[derive(Default)]
struct Memory {
    queues: HashMap<String, Read>,
    /// O trabalho local de cada projeto, para as colisões. Nunca sai daqui.
    mine: HashMap<String, collide::Mine>,
    held: HashMap<String, Held>,
    /// Epoch da última verificação completa. 0: nenhuma nesta execução.
    checked_at: i64,
}

#[derive(Clone, Default)]
pub struct Watch {
    memory: Arc<Mutex<Memory>>,
    /// Uma leitura das filas por vez: a tela e o laço não repetem a mesma consulta.
    reading: Arc<Mutex<()>>,
    awake: Arc<(Mutex<bool>, Condvar)>,
}

impl Watch {
    /// A tela acabou de ler esta fila: os avisos a aproveitam.
    pub fn keep(&self, project: &str, read: Read) {
        let mut m = self.memory.lock().unwrap();
        m.held.remove(project);
        m.queues.insert(project.into(), read);
    }

    /// Algo mudou neste projeto por aqui: a próxima verificação lê de novo.
    pub fn stale(&self, project: &str) {
        self.memory.lock().unwrap().queues.remove(project);
    }

    fn wake(&self) {
        *self.awake.0.lock().unwrap() = true;
        self.awake.1.notify_all();
    }

    fn sleep(&self, time: Duration) {
        let guard = self.awake.0.lock().unwrap();
        let (mut woken, _) = self.awake.1.wait_timeout_while(guard, time, |w| !*w).unwrap();
        *woken = false;
    }
}

/// 5, 10, 20, 40 e depois 60 minutos.
fn pause(fails: u32) -> Duration {
    EVERY.saturating_mul(1 << fails.min(6)).min(LONGEST)
}

/// Os projetos a consultar agora, do lido há mais tempo para o mais novo.
fn due(m: &Memory, projects: &[TeamProject], fresh: Duration, screen: bool) -> Vec<TeamProject> {
    let now = Instant::now();
    let held = |p: &TeamProject| m.held.get(&p.id).is_some_and(|h| h.until > now && (h.limit || !screen));
    let mut out: Vec<&TeamProject> = projects.iter().filter(|p| !held(p) && m.queues.get(&p.id).is_none_or(|r| r.at.elapsed() >= fresh)).collect();
    out.sort_by_key(|p| m.queues.get(&p.id).map(|r| r.at));
    out.into_iter().take(if screen { usize::MAX } else { PER_PASS }).cloned().collect()
}

fn read_queues(a: &App, screen: bool) -> Result<(), String> {
    let watch = &a.org.watch;
    let _one = watch.reading.lock().unwrap_or_else(|e| e.into_inner());
    let projects = team_projects(a)?;
    let list = {
        let mut m = watch.memory.lock().unwrap();
        let here = |id: &String| projects.iter().any(|p| p.id == *id);
        m.queues.retain(|id, _| here(id));
        m.held.retain(|id, _| here(id));
        due(&m, &projects, if screen { FRESH_SCREEN } else { FRESH }, screen)
    };
    for group in list.chunks(4) {
        std::thread::scope(|s| {
            for p in group {
                s.spawn(|| {
                    let before = watch.memory.lock().unwrap().queues.get(&p.id).cloned();
                    match team_review::quick_queue(a, p, before.as_ref()) {
                        Ok(read) => watch.keep(&p.id, read),
                        Err(w) => hold(&mut watch.memory.lock().unwrap(), &p.id, w),
                    }
                });
            }
        });
    }
    let mine = collide::all_mine(a, &projects);
    let mut m = watch.memory.lock().unwrap();
    m.mine = mine;
    m.checked_at = crate::now();
    Ok(())
}

/// Atualiza agora as filas que não foram lidas no último minuto.
pub fn read_now(a: &App) -> Result<(), String> {
    read_queues(a, true)
}

/// A fila de um projeto como foi lida por último, ou por que não deu para ler.
pub fn queue_of(a: &App, project: &str) -> Result<Vec<Entry>, String> {
    let m = a.org.watch.memory.lock().unwrap();
    match (m.held.get(project), m.queues.get(project)) {
        (None, Some(r)) => Ok(r.entries.clone()),
        (held, _) => Err(held.map_or_else(|| ts!("Os PRs deste projeto ainda não foram lidos.", "This project's PRs have not been read yet.").to_string(), |h| h.text.clone())),
    }
}

/// Falhou: espera mais a cada vez, ou até quando o serviço disse.
fn hold(m: &mut Memory, project: &str, why: Wait) {
    let fails = m.held.get(project).map_or(0, |h| h.fails);
    let limit = why.until.map(|t| Duration::from_secs((t - crate::now()).clamp(0, 7200) as u64));
    m.held.insert(project.into(), Held { until: Instant::now() + limit.unwrap_or_else(|| pause(fails)), fails: fails + 1, limit: limit.is_some(), text: why.text });
}

// A caixa ------------------------------------------------------------------------------------------

/// De quem são as marcas: servidor, organização e conta.
#[derive(Clone, Debug, PartialEq)]
struct Scope {
    server: String,
    org: String,
    user: String,
}

/// Quem está conectado. `None`: ninguém, ou fora de qualquer organização.
fn scope(a: &App) -> Option<Scope> {
    let c = a.org.config();
    let server = c.server?.url;
    (!c.user_id.is_empty() && !c.org.is_empty()).then_some(Scope { server, org: c.org, user: c.user_id })
}

/// Tudo o que espera a pessoa, com o que já foi lido. Sem rede.
fn collect(a: &App) -> Result<Found, String> {
    let mut found = Found::default();
    let Some(snapshot) = a.org.view.lock().unwrap().snapshot.clone() else { return Ok(found) };
    let me = a.org.config().user_id;
    let projects = team_projects(a)?;
    let keys: Vec<(String, String)> = projects.iter().map(|p| (p.id.clone(), p.key.clone())).collect();
    let local = links::local(a, &keys)?;
    let folders: Vec<(String, i64)> = local.iter().filter_map(|l| Some((l.project().to_string(), l.folder()?))).collect();
    // Uma pasta que não dá para ler não esconde o resto da caixa.
    let needs = library::needs(a, &folders).unwrap_or_default();

    let mut org = inbox::shared(&snapshot, &me);
    org.extend(needs.updates.iter().map(|(version, name)| inbox::update(version, name)));
    found.add("org".into(), org);

    // `None`: a pessoa disse que não trabalha neste projeto.
    let steps: Vec<Option<Vec<String>>> = projects.iter().map(|p| onboard::undone(a, &snapshot["work"], &p.id)).collect::<Result<_, _>>()?;
    for (p, steps) in projects.iter().zip(&steps) {
        let entries = a.org.watch.memory.lock().unwrap().queues.get(&p.id).map(|r| r.entries.clone());
        let Some(entries) = entries else { continue };
        let sent = team_review::sent_reviews(&a.db.lock().unwrap(), &p.id);
        let mut items = inbox::pulls(p, &entries, &snapshot["review"]["claims"], &me, &sent);
        // Nele, só o que pediram a ela pelo nome.
        items.retain(|i| i.direct || steps.is_some());
        found.add(format!("pr:{}", p.id), items);
        let mine = a.org.watch.memory.lock().unwrap().mine.get(&p.id).cloned();
        // Sem pasta aqui, ou longe do trabalho da pessoa: a lista vazia tira os avisos antigos.
        let mine = mine.filter(|_| steps.is_some()).unwrap_or_default();
        found.add(format!("collision:{}", p.id), collide::items(p, &entries, &mine));
    }
    // Também na pasta do mesmo repositório que a pessoa ainda não ligou: é assim que quem adicionou o projeto por
    // fora de Entrar no time descobre que há configurações.
    let mut had = std::collections::BTreeMap::new();
    for ((p, l), steps) in projects.iter().zip(&local).zip(&steps) {
        if steps.is_some() && !l.differs() && l.folder().is_some() {
            had.insert(p.id.clone(), onboard::applied_number(a, &p.id)?);
        }
    }
    let ids: Vec<String> = projects.iter().map(|p| p.id.clone()).collect();
    found.add("configs".into(), inbox::configs(&snapshot, configs::news(a, &snapshot["configs"], &ids, &had)?));
    // Só nos projetos cuja pasta a pessoa ligou, e que ela não deixou de lado.
    for ((p, l), steps) in projects.iter().zip(&local).zip(steps).filter(|((_, l), _)| !l.differs()) {
        let Some(folder) = l.linked().and_then(|id| a.project(id).ok()) else { continue };
        let Some(steps) = steps else { continue };
        let Ok(location) = crate::runner::resolve(&folder.path) else { continue };
        let env = inbox::env_missing(&snapshot["work"], &p.id, Path::new(&location.host_dir));
        let skills = needs.missing.get(&p.id).cloned().unwrap_or_default();
        let recipe = recipes::news(a, &snapshot["work"], &p.id, folder.id)?;
        found.add(inbox::recipe_source(&p.id), recipe.map(|t| inbox::recipe(p, &t)).into_iter().collect());
        found.add(format!("kit:{}", p.id), inbox::kit(p, &skills, &env, &steps).into_iter().collect());
    }
    found.sort();
    Ok(found)
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Tell,
    /// Silêncio: o que é novo espera, e sai junto quando ele acabar.
    Wait,
    /// A pessoa está olhando a caixa: já sabe.
    Shown,
}

/// Anota o que apareceu e devolve o que merece aviso agora.
fn settle(db: &mut Connection, s: &Scope, found: &Found, prefs: &Prefs, mode: Mode, now: i64) -> Result<Vec<Item>, String> {
    let fail = |e: rusqlite::Error| e.to_string();
    let tx = db.transaction().map_err(fail)?;
    let mut fresh = Vec::new();
    {
        let mut first = HashSet::new();
        for source in &found.sources {
            if tx.execute("INSERT OR IGNORE INTO org_alert_sources (server, org, user, source) VALUES (?1, ?2, ?3, ?4)", params![s.server, s.org, s.user, source]).map_err(fail)? == 1 {
                first.insert(source.as_str());
            }
        }
        for item in &found.items {
            // Uma colisão só fica na caixa: quem está no meio do trabalho não precisa ser interrompido.
            let quiet = mode == Mode::Shown || item.kind == Kind::Collision || first.contains(item.source.as_str()) || prefs.off.contains(&item.kind);
            let mut new = false;
            for key in &item.keys {
                tx.execute("INSERT INTO org_alerts (server, org, user, item, last) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO UPDATE SET last = ?5", params![s.server, s.org, s.user, key, now]).map_err(fail)?;
                if quiet || mode == Mode::Tell {
                    // Marca antes de mostrar: na dúvida, um aviso a menos, nunca dois.
                    new |= tx.execute("UPDATE org_alerts SET notified = 1 WHERE server = ?1 AND org = ?2 AND user = ?3 AND item = ?4 AND notified = 0 AND seen = 0", params![s.server, s.org, s.user, key]).map_err(fail)? == 1;
                }
            }
            if new && !quiet {
                fresh.push(item.clone());
            }
        }
    }
    tx.execute("DELETE FROM org_alerts WHERE last < ?1", [now - KEEP_DAYS * 86_400]).map_err(fail)?;
    tx.commit().map_err(fail)?;
    Ok(fresh)
}

fn seen(db: &Connection, s: &Scope) -> Result<HashSet<String>, String> {
    let mut q = db.prepare("SELECT item FROM org_alerts WHERE server = ?1 AND org = ?2 AND user = ?3 AND seen = 1").map_err(|e| e.to_string())?;
    let rows = q.query_map(params![s.server, s.org, s.user], |r| r.get(0)).and_then(|r| r.collect()).map_err(|e| e.to_string());
    rows
}

fn see(db: &Connection, s: &Scope, keys: &[String], on: bool, now: i64) -> Result<(), String> {
    for key in keys {
        db.execute(
            "INSERT INTO org_alerts (server, org, user, item, notified, seen, last) VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6) ON CONFLICT DO UPDATE SET notified = 1, seen = ?5",
            params![s.server, s.org, s.user, key, on, now],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Esquece o que não é de quem está conectado agora. Devolve se havia algo.
fn purge(db: &Connection, s: Option<&Scope>) -> Result<bool, String> {
    let (server, org, user) = s.map_or(("", "", ""), |s| (&s.server, &s.org, &s.user));
    let mut gone = 0;
    for table in ["org_alerts", "org_alert_sources"] {
        gone += db.execute(&format!("DELETE FROM {table} WHERE server <> ?1 OR org <> ?2 OR user <> ?3"), params![server, org, user]).map_err(|e| e.to_string())?;
    }
    Ok(gone > 0)
}

/// Depois de qualquer mudança na conta: saiu, foi removida ou trocou de organização, some tudo o que
/// era de lá. Uma sessão que só expirou continua lembrando o que já avisou.
pub fn tidy(a: &App) {
    let now = scope(a);
    if purge(&a.db.lock().unwrap(), now.as_ref()).unwrap_or(false) || now.is_none() {
        *a.org.watch.memory.lock().unwrap() = Memory::default();
        a.org.watch.wake();
    }
    changed(a);
}

/// A caixa pode ter mudado: o menu e a tela releem.
pub fn changed(a: &App) {
    let _ = a.handle.emit("org-inbox", ());
}

/// A pessoa abriu a passagem: a resposta que esperava leitura foi lida.
pub fn opened_handoff(a: &App, id: &str) {
    let at = a.org.view.lock().unwrap().snapshot.as_ref().and_then(|s| s["work"]["talk"][id]["at"].as_str().map(String::from));
    if let (Some(s), Some(at)) = (scope(a), at) {
        let _ = see(&a.db.lock().unwrap(), &s, &[inbox::reply_key(id, &at)], true, crate::now());
        changed(a);
    }
}

#[derive(Serialize)]
pub struct Shown {
    #[serde(flatten)]
    item: Item,
    seen: bool,
}

#[derive(Serialize)]
pub struct Problem {
    project: String,
    text: String,
}

#[derive(Serialize)]
pub struct Inbox {
    items: Vec<Shown>,
    /// Os que ainda não foram vistos: é o número do menu.
    count: usize,
    /// Os projetos cuja fila de PRs não pôde ser lida.
    problems: Vec<Problem>,
    prefs: Prefs,
    /// Epoch. 0: as filas ainda não foram lidas.
    checked_at: i64,
}

fn inbox_of(a: &App, shown: bool) -> Result<Inbox, String> {
    let found = collect(a)?;
    let looking = shown && looking(a);
    let mut db = a.db.lock().unwrap();
    let prefs = prefs(&db);
    let marks = match scope(a) {
        Some(s) => {
            // Aberta por trás de outra janela ou na bandeja, a caixa não conta como vista.
            if looking {
                settle(&mut db, &s, &found, &prefs, Mode::Shown, crate::now())?;
            }
            seen(&db, &s)?
        }
        None => HashSet::new(),
    };
    drop(db);
    let items: Vec<Shown> = found.items.into_iter().map(|item| Shown { seen: item.keys.iter().all(|k| marks.contains(k)), item }).collect();
    let m = a.org.watch.memory.lock().unwrap();
    let mut problems: Vec<Problem> = m.held.iter().map(|(p, h)| Problem { project: p.clone(), text: h.text.clone() }).collect();
    problems.sort_by(|a, b| a.project.cmp(&b.project));
    Ok(Inbox { count: items.iter().filter(|i| !i.seen).count(), items, problems, prefs, checked_at: m.checked_at })
}

// O laço -------------------------------------------------------------------------------------------

fn active(a: &App) -> bool {
    scope(a).is_some() && a.org.config().relogin.is_none() && prefs(&a.db.lock().unwrap()).on
}

/// Fechar a janela deixa o app na bandeja: há avisos para dar.
pub fn watching(a: &App) -> bool {
    active(a)
}

fn pass(a: &App) -> Result<(), String> {
    let age = now().abs_diff(a.org.view.lock().unwrap().read_at);
    let done = a.org.read_quietly(age > FULL_SECS);
    // Também com erro: a leitura pode ter descoberto que a pessoa não é mais membro.
    if done.is_err() {
        tidy(a);
    }
    done.map_err(Fail::text)?;
    let s = scope(a);
    purge(&a.db.lock().unwrap(), s.as_ref())?;
    let Some(s) = s.filter(|_| a.org.view.lock().unwrap().snapshot.is_some()) else {
        tidy(a);
        return Ok(());
    };
    read_queues(a, false)?;
    let found = collect(a)?;
    let fresh = {
        let mut db = a.db.lock().unwrap();
        let prefs = prefs(&db);
        // A pessoa pode ter saído ou desligado os avisos durante a leitura.
        if !prefs.on || scope(a).as_ref() != Some(&s) {
            return Ok(());
        }
        let mode = if prefs.silent(Clock::now()?.minutes) { Mode::Wait } else { Mode::Tell };
        settle(&mut db, &s, &found, &prefs, mode, crate::now())?
    };
    if let Some((title, body)) = inbox::notice(&fresh) {
        tell(a, &title, &body);
    }
    changed(a);
    Ok(())
}

#[derive(Clone, Serialize)]
struct Told<'a> {
    title: &'a str,
    body: &'a str,
}

fn looking(a: &App) -> bool {
    a.handle.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false))
}

fn tell(a: &App, title: &str, body: &str) {
    if looking(a) {
        // Com o app na frente, basta o aviso no canto da própria janela.
        let _ = a.handle.emit("org-notice", Told { title, body });
        return;
    }
    let handle = a.handle.clone();
    crate::notice::show(title, body, move || {
        crate::show_window(&handle);
        let _ = handle.emit("org-open", ());
    });
}

pub fn start(app: App) {
    std::thread::spawn(move || {
        let mut fails = 0;
        app.org.watch.sleep(START);
        loop {
            let next = if active(&app) {
                match pass(&app) {
                    Ok(()) => {
                        fails = 0;
                        EVERY
                    }
                    Err(_) => {
                        fails += 1;
                        pause(fails)
                    }
                }
            } else {
                EVERY
            };
            app.org.watch.sleep(next);
        }
    });
}

// Comandos -----------------------------------------------------------------------------------------

/// A caixa com o que já foi lido, sem rede. `shown`: a pessoa está olhando para ela.
#[tauri::command]
pub async fn org_inbox(app: State<'_, App>, shown: bool) -> Result<Inbox, String> {
    blocking(app, move |a| inbox_of(&a, shown)).await
}

/// Consulta agora as filas de PR que não foram lidas no último minuto.
#[tauri::command]
pub async fn org_inbox_check(app: State<'_, App>) -> Result<Inbox, String> {
    blocking(app, |a| {
        if a.org.view.lock().unwrap().snapshot.is_some() {
            read_queues(&a, true)?;
        }
        inbox_of(&a, true)
    })
    .await
}

#[tauri::command]
pub async fn org_inbox_see(app: State<'_, App>, keys: Vec<String>, seen: bool) -> Result<Inbox, String> {
    blocking(app, move |a| {
        if let Some(s) = scope(&a) {
            see(&a.db.lock().unwrap(), &s, &keys, seen, crate::now())?;
        }
        changed(&a);
        inbox_of(&a, true)
    })
    .await
}

fn save(db: &Connection, new: &Prefs) -> Result<(), String> {
    new.check()?;
    if new.on && !prefs(db).on {
        // Religou: o que juntou enquanto estava desligado não vira aviso.
        db.execute("DELETE FROM org_alert_sources", []).map_err(|e| e.to_string())?;
    }
    store_key(db, PREFS, &serde_json::to_string(new).map_err(|e| e.to_string())?)
}

#[tauri::command]
pub async fn org_inbox_prefs(app: State<'_, App>, prefs: Prefs) -> Result<Inbox, String> {
    blocking(app, move |a| {
        save(&a.db.lock().unwrap(), &prefs)?;
        a.org.watch.wake();
        inbox_of(&a, true)
    })
    .await
}

#[cfg(test)]
#[path = "alerts_tests.rs"]
mod tests;
