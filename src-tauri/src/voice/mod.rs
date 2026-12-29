//! Comandos de voz: segurar um atalho, falar e o app fazer. Desenho e medições em
//! docs/plano-comandos-de-voz.md.
//!
//! Aqui ficam o estado e a janelinha; quem faz a ação é a janela principal, pelos mesmos caminhos dos botões.

pub mod hear;
mod help;
mod kit;
mod listen;
pub mod names;

use crate::digest::{load_key, store_key};
use crate::{blocking, db, App};
use hear::{Action, Answer, Cmd, Lang, World};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

pub const WINDOW: &str = "voice";
const PREFS: &str = "voice";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub on: bool,
    pub keys: String,
    /// O idioma da fala, que não é o do app.
    pub lang: Lang,
    /// Oferecer a ajuda da IA quando nada foi entendido.
    pub help: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { on: false, keys: "Ctrl+Alt+V".into(), lang: Lang::Pt, help: false }
    }
}

#[derive(Clone, Default, Serialize)]
#[serde(tag = "phase", rename_all = "lowercase")]
enum View {
    #[default]
    Idle,
    /// `hold`: pelo atalho, soltar termina. Pelo botão, um clique termina.
    Listening { hold: bool },
    Thinking,
    Heard(Box<Heard>),
    Problem { text: String },
}

#[derive(Clone, Serialize)]
struct Heard {
    said: Vec<String>,
    answer: Answer,
    names: Vec<(i64, String)>,
    /// O título das tarefas que aparecem nas opções.
    tasks: Vec<(i64, String)>,
    /// Para trocar de branch: como está cada projeto das opções.
    places: Vec<Place>,
    /// Dizer qual é o projeto certo adianta.
    fixable: bool,
    /// Depois de uma correção: os nomes que podem virar apelido deste projeto.
    teach: Option<(i64, Vec<String>)>,
    /// A ajuda da IA está ligada e pode servir.
    help: bool,
}

#[derive(Clone, Serialize)]
struct Place {
    project: i64,
    branch: String,
    /// Arquivos alterados sem commit: vão junto na troca.
    files: usize,
    /// Por que não dá para trocar agora.
    blocked: String,
}

enum Order {
    Press,
    Click,
    Finish,
    Full(u64),
    Cancel,
}

#[derive(Default)]
pub struct Voice {
    view: Mutex<View>,
    orders: Mutex<Option<Sender<Order>>>,
    /// Cada fala tem um número: o que chega de uma anterior é descartado.
    turn: AtomicU64,
    here: AtomicI64,
    error: Mutex<String>,
    installing: AtomicBool,
    stop: AtomicBool,
    seen: AtomicU64,
    /// A última fala, para corrigir ou pedir ajuda. Só na memória.
    last: Mutex<Vec<String>>,
    asking: Mutex<Arc<AtomicBool>>,
}

fn prefs(db: &rusqlite::Connection) -> Prefs {
    load_key(db, PREFS).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// O atalho da voz, se estiver em uso.
pub fn keys(db: &rusqlite::Connection) -> Option<String> {
    Some(prefs(db)).filter(|p| p.on).map(|p| p.keys)
}

fn send(a: &App, order: Order) {
    if let Some(tx) = &*a.voice.orders.lock().unwrap() {
        let _ = tx.send(order);
    }
}

pub fn start(a: &App) {
    let (tx, rx) = channel();
    *a.voice.orders.lock().unwrap() = Some(tx);
    let app = a.clone();
    // Uma fila só: apertar e soltar chegam sempre nesta ordem.
    std::thread::spawn(move || {
        let mut now: Option<(listen::Recording, bool)> = None;
        for order in rx {
            match order {
                Order::Press | Order::Click => {
                    let hold = matches!(order, Order::Press);
                    // O microfone da fala anterior desliga antes de ligar de novo.
                    drop(now.take());
                    now = begin(&app, hold).map(|r| (r, hold));
                }
                Order::Full(turn) if turn != app.voice.turn.load(Ordering::SeqCst) => {}
                Order::Finish | Order::Full(_) => {
                    if let Some((rec, hold)) = now.take() {
                        finish(&app, rec, hold);
                    }
                }
                Order::Cancel => {
                    now = None;
                    app.voice.turn.fetch_add(1, Ordering::SeqCst);
                    app.voice.asking.lock().unwrap().store(true, Ordering::SeqCst);
                    app.voice.last.lock().unwrap().clear();
                    *app.voice.view.lock().unwrap() = View::Idle;
                }
            }
        }
    });
    rearm(a);
}

/// Liga de novo o atalho da voz. A anotação desliga todos ao trocar os dela.
pub fn rearm(a: &App) {
    let p = prefs(&a.db.lock().unwrap());
    let result = if p.on && kit::ready(&a.data_dir) { listen_keys(a, &p.keys) } else { Ok(()) };
    *a.voice.error.lock().unwrap() = result.err().unwrap_or_default();
}

fn listen_keys(a: &App, keys: &str) -> Result<(), String> {
    if crate::quick_note::wayland() {
        return Ok(());
    }
    crate::quick_note::check(keys)?;
    let state = a.clone();
    a.handle
        .global_shortcut()
        .on_shortcut(keys, move |_, _, event| {
            send(&state, if event.state == ShortcutState::Pressed { Order::Press } else { Order::Finish });
        })
        .map_err(|_| tr!("{keys} já está em uso. Escolha outro atalho.", "{keys} is already in use. Choose another shortcut."))
}

fn show(a: &App, view: View) {
    *a.voice.view.lock().unwrap() = view.clone();
    let _ = a.handle.emit_to(WINDOW, "voice-view", view);
}

fn begin(a: &App, hold: bool) -> Option<listen::Recording> {
    let turn = a.voice.turn.fetch_add(1, Ordering::SeqCst) + 1;
    a.voice.asking.lock().unwrap().store(true, Ordering::SeqCst);
    if !kit::ready(&a.data_dir) {
        window(&a.handle);
        show(a, View::Problem { text: ts!("Baixe os modelos de voz em Configurações antes de usar.", "Download the voice models in Settings before using it.").into() });
        return None;
    }
    let (level, full) = (a.clone(), a.clone());
    // Grava primeiro: abrir a janelinha leva um instante, e a pessoa já está falando.
    let rec = listen::record(
        move |v| {
            let _ = level.handle.emit_to(WINDOW, "voice-level", v);
        },
        move || send(&full, Order::Full(turn)),
    );
    let view = match &rec {
        Ok(_) => View::Listening { hold },
        Err(e) => View::Problem { text: e.clone() },
    };
    *a.voice.view.lock().unwrap() = view.clone();
    window(&a.handle);
    show(a, view);
    rec.ok()
}

fn world(a: &App) -> Result<World, String> {
    let db = a.db.lock().unwrap();
    let known = names::list(&db)?;
    let of = |id: i64| known.iter().filter(|n| n.project == id).map(|n| n.name.clone()).collect();
    let projects = db::list(&db)?.into_iter().map(|p| hear::Project { aliases: of(p.id), id: p.id, name: p.name }).collect::<Vec<_>>();
    let here = Some(a.voice.here.load(Ordering::SeqCst)).filter(|id| projects.iter().any(|p| p.id == *id));
    let mut tasks = crate::tasks::list(&db)?;
    let timing = tasks.iter().any(|t| t.running_since.is_some());
    tasks.retain(|t| t.status != crate::tasks::DONE && t.running_since.is_none());
    tasks.sort_by_key(|t| std::cmp::Reverse(t.id));
    let tasks = tasks.into_iter().map(|t| hear::Task { doing: t.status == crate::tasks::DOING, id: t.id, project: t.project_id, title: t.title }).collect();
    let app = a.clone();
    let seen: Mutex<std::collections::HashMap<i64, Vec<hear::Branch>>> = Mutex::default();
    let branches = move |id: i64| {
        let mut seen = seen.lock().unwrap();
        // Sem Git, ou com o Git falhando, não há branch para escolher: a troca nem é oferecida.
        seen.entry(id).or_insert_with(|| app.repo(id).and_then(|r| r.branches()).unwrap_or_default().into_iter().map(|b| hear::Branch { name: b.name, remote: b.remote }).collect()).clone()
    };
    Ok(World { projects, here, lang: prefs(&db).lang, tasks, timing, branches: Box::new(branches), fixed: None })
}

/// Tudo o que a janelinha precisa para mostrar a resposta e confirmar.
fn told(a: &App, said: Vec<String>, answer: Answer, w: &mut World, helped: bool) -> View {
    let options: &[Cmd] = match &answer {
        Answer::Ask { options } => options,
        Answer::Do { cmd } => std::slice::from_ref(cmd),
        _ => &[],
    };
    let tasks = w.tasks.iter().filter(|t| options.iter().any(|o| o.task == Some(t.id))).map(|t| (t.id, t.title.clone())).collect();
    let mut places: Vec<Place> = Vec::new();
    for id in options.iter().filter(|o| o.action == Action::Branch).filter_map(|o| o.project) {
        if places.iter().any(|p| p.project == id) {
            continue;
        }
        let place = a.repo(id).and_then(|r| r.changes()).map(|h| (h.branch, h.files.len()));
        let blocked = place.as_ref().err().cloned().or_else(|| crate::work_start::free(a, id, "").err()).unwrap_or_default();
        let (branch, files) = place.unwrap_or_default();
        places.push(Place { project: id, branch, files, blocked });
    }
    let teach = w.fixed.and_then(|id| {
        let mine = |n: &String| w.projects.iter().any(|p| hear::same(&p.name, n) || p.aliases.iter().any(|x| hear::same(x, n)));
        let new: Vec<String> = hear::leftover(&said, w, &answer).into_iter().filter(|n| !mine(n)).collect();
        (!new.is_empty() && matches!(answer, Answer::Ask { .. })).then_some((id, new))
    });
    let about_project = matches!(answer, Answer::Nothing | Answer::NoBranch { .. } | Answer::Project) || options.iter().any(|o| o.project.is_some());
    let fixable = !helped && w.fixed.is_none() && about_project && !matches!(answer, Answer::Do { .. }) && {
        w.fixed = w.projects.first().map(|p| p.id);
        let any = w.fixed.is_some() && !matches!(hear::understand(&said, w), Answer::Nothing | Answer::Idle | Answer::NoTask | Answer::Task { .. });
        w.fixed = None;
        any
    };
    let help = !helped && matches!(answer, Answer::Nothing | Answer::NoBranch { .. } | Answer::Project) && prefs(&a.db.lock().unwrap()).help;
    let names = w.projects.iter().map(|p| (p.id, p.name.clone())).collect();
    View::Heard(Box::new(Heard { said, answer, names, tasks, places, fixable, teach, help }))
}

fn finish(a: &App, rec: listen::Recording, hold: bool) {
    let short = rec.since.elapsed() < Duration::from_millis(400);
    let turn = a.voice.turn.load(Ordering::SeqCst);
    let raw = rec.finish();
    let problem = if short && hold {
        Some(ts!("Segure o atalho enquanto fala e solte no fim.", "Hold the shortcut while you speak and release it at the end."))
    } else if listen::silent(&raw) {
        Some(ts!("Não ouvi nada. Veja o volume do microfone nas configurações de som do sistema.", "I heard nothing. Check the microphone volume in the system sound settings."))
    } else {
        None
    };
    if let Some(text) = problem {
        return show(a, View::Problem { text: text.into() });
    }
    show(a, View::Thinking);
    let a = a.clone();
    // Fora da fila: apertar o atalho de novo descarta esta fala e começa outra.
    std::thread::spawn(move || {
        let view = world(&a)
            .and_then(|mut w| {
                let said = listen::transcribe(&a.data_dir, &raw, &hear::hint(&w), w.lang)?;
                let answer = hear::understand(&said, &w);
                *a.voice.last.lock().unwrap() = said.clone();
                Ok(told(&a, said, answer, &mut w, false))
            })
            .unwrap_or_else(|text| View::Problem { text });
        deliver(&a, turn, view);
    });
}

/// Mostra a resposta e faz o que não precisa de confirmação.
fn deliver(a: &App, turn: u64, view: View) {
    // Fechou a janelinha ou já falou de novo: isto não vale mais.
    if turn != a.voice.turn.load(Ordering::SeqCst) || a.handle.get_webview_window(WINDOW).is_none() {
        return;
    }
    if let View::Heard(h) = &view {
        if let Answer::Task { draft } = &h.answer {
            // A janelinha da voz sai da frente antes do retrato da tela.
            close(a);
            if draft.shot {
                std::thread::sleep(Duration::from_millis(250));
            }
            let mut said: Vec<&String> = h.said.iter().filter(|s| !s.is_empty()).collect();
            said.dedup();
            return crate::quick_note::dictated(a, draft.clone(), said.first().map(|s| s.to_string()).unwrap_or_default());
        }
    }
    show(a, view.clone());
    if let View::Heard(h) = view {
        if let Answer::Do { cmd } = h.answer {
            if let Err(text) = run(a, cmd) {
                show(a, View::Problem { text });
            }
        }
    }
}

fn close(a: &App) {
    cancel(a);
    if let Some(w) = a.handle.get_webview_window(WINDOW) {
        let _ = w.destroy();
    }
}

/// Entrega o comando à janela principal, que o faz pelo mesmo caminho dos botões.
fn run(a: &App, cmd: Cmd) -> Result<(), String> {
    if !cmd.known() {
        return Err(ts!("Comando desconhecido.", "Unknown command.").into());
    }
    if let Some(id) = cmd.project {
        db::get(&a.db.lock().unwrap(), id)?;
    }
    // Só o que é para ver tira a pessoa do que está fazendo.
    if matches!(cmd.action, Action::Open | Action::Logs | Action::Screen) {
        crate::show_window(&a.handle);
    }
    a.handle.emit_to("main", "voice-run", cmd).map_err(|e| e.to_string())
}

fn window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(WINDOW) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let made = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("index.html#voz".into()))
        .title(ts!("Comando de voz", "Voice command"))
        .inner_size(480.0, 400.0)
        .min_inner_size(380.0, 240.0)
        .center()
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(true)
        .build();
    if let Err(e) = made {
        eprintln!("voice: {e}");
    }
}

/// A janelinha fechou pelo X, ou a principal está fechando: o microfone não pode continuar ligado.
pub fn cancel(a: &App) {
    send(a, Order::Cancel);
}

#[derive(Serialize)]
pub struct Status {
    #[serde(flatten)]
    prefs: Prefs,
    supported: bool,
    wayland: bool,
    ready: bool,
    error: String,
    installing: bool,
    seen: u64,
    total: u64,
    aliases: Vec<names::Alias>,
    projects: Vec<(i64, String)>,
    /// Quem responderia a ajuda da IA.
    helper: String,
}

fn status(a: &App) -> Status {
    let v = &a.voice;
    let (aliases, projects) = {
        let db = a.db.lock().unwrap();
        (names::list(&db).unwrap_or_default(), db::list(&db).unwrap_or_default().into_iter().map(|p| (p.id, p.name)).collect())
    };
    let helper = a.settings().ok().and_then(|s| crate::ai::provider(&s.explain.provider).ok()).map(|p| p.name.to_string()).unwrap_or_default();
    Status {
        aliases,
        projects,
        helper,
        prefs: prefs(&a.db.lock().unwrap()),
        supported: kit::supported(),
        wayland: crate::quick_note::wayland(),
        ready: kit::ready(&a.data_dir),
        error: v.error.lock().unwrap().clone(),
        installing: v.installing.load(Ordering::SeqCst),
        seen: v.seen.load(Ordering::SeqCst),
        total: kit::total(),
    }
}

#[tauri::command]
pub async fn voice_status(app: State<'_, App>) -> Result<Status, String> {
    blocking(app, |a| Ok(status(&a))).await
}

#[tauri::command]
pub async fn voice_set(app: State<'_, App>, on: bool, keys: String) -> Result<Status, String> {
    blocking(app, move |a| {
        let before = prefs(&a.db.lock().unwrap());
        let next = Prefs { on, keys: keys.trim().to_string(), ..before.clone() };
        if next.on && crate::quick_note::uses(&a.db.lock().unwrap(), &next.keys) {
            return Err(ts!("Este atalho já é o de anotar tarefa. Escolha outro.", "This shortcut is already used to note a task. Choose another.").into());
        }
        if before.on {
            let _ = a.handle.global_shortcut().unregister(before.keys.as_str());
        }
        if next.on && kit::ready(&a.data_dir) {
            if let Err(e) = listen_keys(&a, &next.keys) {
                // O que funcionava continua funcionando.
                rearm(&a);
                return Err(e);
            }
        }
        a.voice.error.lock().unwrap().clear();
        store_key(&a.db.lock().unwrap(), PREFS, &serde_json::to_string(&next).map_err(|e| e.to_string())?)?;
        Ok(status(&a))
    })
    .await
}

/// Baixa o que falta e liga a voz. Fechar o app no meio não perde o que já veio.
#[tauri::command]
pub async fn voice_install(app: State<'_, App>) -> Result<Status, String> {
    blocking(app, |a| {
        if !kit::supported() {
            return Err(ts!("Os comandos de voz ainda só funcionam no Linux.", "Voice commands only work on Linux for now.").into());
        }
        if crate::work_start::free_space(&a.data_dir).is_some_and(|free| free < kit::total() + 300_000_000) {
            return Err(ts!("Falta espaço no disco: são precisos cerca de 1 GB livres.", "Not enough disk space: about 1 GB free is needed.").into());
        }
        if a.voice.installing.swap(true, Ordering::SeqCst) {
            return Ok(status(&a));
        }
        a.voice.stop.store(false, Ordering::SeqCst);
        let last = AtomicU64::new(0);
        let done = kit::install(&a.data_dir, &a.voice.stop, &|n| {
            a.voice.seen.store(n, Ordering::SeqCst);
            // Um aviso a cada 2 MB basta para a barra andar.
            if n.abs_diff(last.load(Ordering::Relaxed)) > 2_000_000 {
                last.store(n, Ordering::Relaxed);
                let _ = a.handle.emit_to("main", "voice-install", n);
            }
        });
        a.voice.installing.store(false, Ordering::SeqCst);
        match done {
            Err(e) if !e.is_empty() => return Err(e),
            Err(_) => return Ok(status(&a)),
            Ok(()) => {}
        }
        let next = Prefs { on: true, ..prefs(&a.db.lock().unwrap()) };
        store_key(&a.db.lock().unwrap(), PREFS, &serde_json::to_string(&next).map_err(|e| e.to_string())?)?;
        rearm(&a);
        Ok(status(&a))
    })
    .await
}

#[tauri::command]
pub fn voice_install_cancel(app: State<'_, App>) {
    app.voice.stop.store(true, Ordering::SeqCst);
}

/// Apaga o programa e os modelos, e desliga a voz.
#[tauri::command]
pub async fn voice_remove(app: State<'_, App>) -> Result<Status, String> {
    blocking(app, |a| {
        if a.voice.installing.load(Ordering::SeqCst) {
            return Err(ts!("Cancele o download antes de apagar.", "Cancel the download before deleting.").into());
        }
        cancel(&a);
        let p = prefs(&a.db.lock().unwrap());
        if p.on {
            let _ = a.handle.global_shortcut().unregister(p.keys.as_str());
        }
        store_key(&a.db.lock().unwrap(), PREFS, &serde_json::to_string(&Prefs { on: false, ..p }).map_err(|e| e.to_string())?)?;
        kit::remove(&a.data_dir)?;
        a.voice.seen.store(0, Ordering::SeqCst);
        Ok(status(&a))
    })
    .await
}

#[tauri::command]
pub async fn voice_view(app: State<'_, App>) -> Result<serde_json::Value, String> {
    serde_json::to_value(&*app.voice.view.lock().unwrap()).map_err(|e| e.to_string())
}

/// Começar pelo botão, sem o atalho.
#[tauri::command]
pub fn voice_listen(app: State<'_, App>) {
    send(&app, Order::Click);
}

#[tauri::command]
pub fn voice_finish(app: State<'_, App>) {
    send(&app, Order::Finish);
}

#[tauri::command]
pub fn voice_close(app: State<'_, App>) {
    close(&app);
}

/// A opção que a pessoa escolheu na janelinha.
#[tauri::command]
pub async fn voice_run(app: State<'_, App>, cmd: Cmd) -> Result<(), String> {
    blocking(app, move |a| run(&a, cmd)).await
}

/// Qual projeto está aberto na tela.
#[tauri::command]
pub fn voice_here(app: State<'_, App>, project: Option<i64>) {
    app.voice.here.store(project.unwrap_or(0), Ordering::SeqCst);
}

/// Subir precisa de uma decisão (porta ocupada): traz a janela principal.
#[tauri::command]
pub fn voice_show_main(handle: AppHandle) {
    crate::show_window(&handle);
}

#[tauri::command]
pub async fn voice_prefer(app: State<'_, App>, lang: Lang, help: bool) -> Result<Status, String> {
    blocking(app, move |a| {
        let next = Prefs { lang, help, ..prefs(&a.db.lock().unwrap()) };
        store_key(&a.db.lock().unwrap(), PREFS, &serde_json::to_string(&next).map_err(|e| e.to_string())?)?;
        Ok(status(&a))
    })
    .await
}

fn last(a: &App) -> Result<Vec<String>, String> {
    Some(a.voice.last.lock().unwrap().clone()).filter(|s| !s.is_empty()).ok_or_else(|| ts!("Fale o comando de novo.", "Say the command again.").into())
}

/// A pessoa disse qual era o projeto: entende a mesma fala de novo, agora com ele.
#[tauri::command]
pub async fn voice_fix(app: State<'_, App>, project: i64) -> Result<(), String> {
    blocking(app, move |a| {
        let turn = a.voice.turn.load(Ordering::SeqCst);
        let (said, mut w) = (last(&a)?, world(&a)?);
        db::get(&a.db.lock().unwrap(), project)?;
        w.fixed = Some(project);
        let answer = hear::understand(&said, &w);
        deliver(&a, turn, told(&a, said, answer, &mut w, false));
        Ok(())
    })
    .await
}

/// Manda à IA o texto que está na tela. O que ela escolher ainda precisa ser confirmado.
#[tauri::command]
pub async fn voice_help(app: State<'_, App>) -> Result<(), String> {
    blocking(app, |a| {
        if !prefs(&a.db.lock().unwrap()).help {
            return Err(ts!("A ajuda da IA está desligada em Configurações.", "AI help is turned off in Settings.").into());
        }
        let turn = a.voice.turn.load(Ordering::SeqCst);
        let (said, mut w) = (last(&a)?, world(&a)?);
        let about = match hear::understand(&said, &w) {
            Answer::NoBranch { project } => vec![project],
            _ => w.here.into_iter().collect(),
        };
        let stop = Arc::new(AtomicBool::new(false));
        *a.voice.asking.lock().unwrap() = stop.clone();
        let settings = a.settings()?;
        let action = &settings.explain;
        let context = a.ai_context(&settings);
        let asked = help::request(&said, &w, &about);
        let answer = crate::ai_usage::ask_tracked(&a.db, None, &action.provider, &action.model, "low", "voice", help::RULES.get(), &asked, &context, &stop, &mut |_| {}, None)?;
        let answer = help::pick(&answer, &w).map(|cmd| Answer::Ask { options: vec![cmd] }).unwrap_or(Answer::Nothing);
        deliver(&a, turn, told(&a, said, answer, &mut w, true));
        Ok(())
    })
    .await
}

/// A troca de branch já confirmada. Confere de novo na hora: uma IA pode ter começado na pasta.
#[tauri::command]
pub async fn voice_switch(app: State<'_, App>, project: i64, branch: hear::Branch) -> Result<(), String> {
    blocking(app, move |a| {
        crate::work_start::free(&a, project, "")?;
        a.repo(project)?.switch(&branch.name, branch.remote)
    })
    .await
}

#[tauri::command]
pub async fn voice_alias_add(app: State<'_, App>, project: i64, names: Vec<String>) -> Result<Status, String> {
    blocking(app, move |a| {
        {
            let db = a.db.lock().unwrap();
            let lang = prefs(&db).lang;
            for name in names.iter().take(2) {
                names::add(&db, project, name, lang)?;
            }
        }
        Ok(status(&a))
    })
    .await
}

#[tauri::command]
pub async fn voice_alias_remove(app: State<'_, App>, name: String) -> Result<Status, String> {
    blocking(app, move |a| {
        names::remove(&a.db.lock().unwrap(), &name)?;
        Ok(status(&a))
    })
    .await
}
