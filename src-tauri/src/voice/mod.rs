//! Comandos de voz: segurar um atalho, falar e o app fazer. Desenho e medições em
//! docs/plano-comandos-de-voz.md.
//!
//! Aqui ficam o estado e a janelinha; quem faz a ação é a janela principal, pelos mesmos caminhos dos botões.

pub mod hear;
mod kit;
mod listen;

use crate::digest::{load_key, store_key};
use crate::{blocking, db, App};
use hear::{Action, Answer, Cmd, World};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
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
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { on: false, keys: "Ctrl+Alt+V".into() }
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
    Heard { said: Vec<String>, answer: Answer, names: Vec<(i64, String)> },
    Problem { text: String },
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
    let projects = db::list(&a.db.lock().unwrap())?.into_iter().map(|p| hear::Project { id: p.id, name: p.name }).collect::<Vec<_>>();
    let here = Some(a.voice.here.load(Ordering::SeqCst)).filter(|id| projects.iter().any(|p| p.id == *id));
    Ok(World { projects, here })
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
            .and_then(|w| {
                let said = listen::transcribe(&a.data_dir, &raw, &hear::hint(&w))?;
                let answer = hear::understand(&said, &w);
                Ok(View::Heard { said, answer, names: w.projects.into_iter().map(|p| (p.id, p.name)).collect() })
            })
            .unwrap_or_else(|text| View::Problem { text });
        // Fechou a janelinha ou já falou de novo: isto não vale mais.
        if turn != a.voice.turn.load(Ordering::SeqCst) || a.handle.get_webview_window(WINDOW).is_none() {
            return;
        }
        show(&a, view.clone());
        if let View::Heard { answer: Answer::Do { cmd }, .. } = view {
            if let Err(text) = run(&a, cmd) {
                show(&a, View::Problem { text });
            }
        }
    });
}

/// Entrega o comando à janela principal, que o faz pelo mesmo caminho dos botões.
fn run(a: &App, cmd: Cmd) -> Result<(), String> {
    if !cmd.known() {
        return Err(ts!("Comando desconhecido.", "Unknown command.").into());
    }
    if let Some(id) = cmd.project {
        db::get(&a.db.lock().unwrap(), id)?;
    }
    // Containers sobem e descem sem tirar a pessoa do que está fazendo.
    if !matches!(cmd.action, Action::Up | Action::Down) {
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
        .inner_size(460.0, 260.0)
        .min_inner_size(380.0, 220.0)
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
}

fn status(a: &App) -> Status {
    let v = &a.voice;
    Status {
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
        let next = Prefs { on, keys: keys.trim().to_string() };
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
    cancel(&app);
    if let Some(w) = app.handle.get_webview_window(WINDOW) {
        let _ = w.destroy();
    }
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
