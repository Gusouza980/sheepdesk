//! Anotar uma tarefa de qualquer lugar: um atalho do sistema abre uma janelinha por cima do que a pessoa
//! está fazendo. Vale com o app aberto, minimizado ou na bandeja.
//!
//! No Wayland um programa não pode escutar o teclado inteiro: lá o caminho é um atalho do próprio sistema
//! que rode `sheepdesk --nova-tarefa`.

use crate::digest::{load_key, store_key};
use crate::{blocking, db, task_images, tasks, App};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

pub const WINDOW: &str = "note";
pub const FLAG: &str = "--nova-tarefa";
const PREFS: &str = "quick-note";
const PROJECT: &str = "quick-note-project";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub on: bool,
    pub keys: String,
    /// O atalho que já traz o retrato da tela.
    pub shot_on: bool,
    pub shot_keys: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { on: true, keys: "Ctrl+Alt+N".into(), shot_on: true, shot_keys: "Ctrl+Alt+P".into() }
    }
}

fn prefs(db: &rusqlite::Connection) -> Prefs {
    load_key(db, PREFS).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub(crate) fn wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t == "wayland")
}

/// Um atalho sem Ctrl, Alt ou Super tiraria uma tecla comum de todos os programas.
pub(crate) fn check(keys: &str) -> Result<(), String> {
    let parts: Vec<String> = keys.split('+').map(|p| p.trim().to_lowercase()).collect();
    if !parts.iter().any(|p| matches!(p.as_str(), "ctrl" | "control" | "alt" | "super" | "cmd" | "commandorcontrol")) {
        return Err(ts!("Use Ctrl, Alt ou Super junto com outra tecla.", "Use Ctrl, Alt or Super together with another key.").into());
    }
    keys.parse::<tauri_plugin_global_shortcut::Shortcut>().map(|_| ()).map_err(|_| ts!("Este atalho não é válido.", "This shortcut is not valid.").into())
}

fn same(a: &str, b: &str) -> bool {
    let read = |k: &str| k.parse::<tauri_plugin_global_shortcut::Shortcut>().ok();
    read(a).is_some_and(|x| read(b) == Some(x))
}

/// Se um dos atalhos da anotação já é este.
pub fn uses(db: &rusqlite::Connection, keys: &str) -> bool {
    let p = prefs(db);
    (p.on && same(&p.keys, keys)) || (p.shot_on && same(&p.shot_keys, keys))
}

/// Liga os dois atalhos no lugar dos anteriores. Cada um com o seu erro: um ocupado não desliga o outro.
fn apply(handle: &AppHandle, p: &Prefs) -> [String; 2] {
    let all = handle.global_shortcut();
    let _ = all.unregister_all();
    if wayland() {
        return Default::default();
    }
    let one = |on: bool, keys: &str, run: fn(&AppHandle)| -> Result<(), String> {
        if !on {
            return Ok(());
        }
        check(keys)?;
        if keys.parse::<tauri_plugin_global_shortcut::Shortcut>().is_ok_and(|s| all.is_registered(s)) {
            return Err(ts!("Os dois atalhos precisam ser diferentes.", "The two shortcuts must be different.").into());
        }
        all.on_shortcut(keys, move |app, _, event| {
            if event.state == ShortcutState::Pressed {
                run(app);
            }
        })
        .map_err(|_| tr!("{keys} já está em uso por outro programa. Escolha outro atalho.", "{keys} is already used by another program. Choose another shortcut."))
    };
    [one(p.on, &p.keys, open).err().unwrap_or_default(), one(p.shot_on, &p.shot_keys, open_with_shot).err().unwrap_or_default()]
}

/// Ao abrir o app. Um atalho ocupado não impede nada: Configurações mostra o motivo.
pub fn start(a: &App) {
    let p = prefs(&a.db.lock().unwrap());
    *a.note_error.lock().unwrap() = apply(&a.handle, &p);
    if std::env::args().any(|x| x == FLAG) {
        open(&a.handle);
    }
}

/// Fora da thread dos eventos: no Windows, criar uma janela dentro dela trava o app.
pub fn open(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || window(&app));
}

/// Fotografa antes de a janelinha aparecer, para ela não sair na imagem.
fn open_with_shot(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        // Quem segura as teclas repete o atalho: um retrato por vez.
        static BUSY: Mutex<()> = Mutex::new(());
        let Ok(_one) = BUSY.try_lock() else { return };
        with_shot(&app);
    });
}

fn with_shot(app: &AppHandle) {
    let already = app.get_webview_window(WINDOW);
    if let Some(w) = &already {
        let _ = w.hide();
        // O tempo de o sistema redesenhar o que estava atrás.
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let taken = crate::screen::shot(app).map(|png| format!("data:image/png;base64,{}", crate::httpclient::base64_encode(&png)));
    *app.state::<App>().note_shot.lock().unwrap() = Some(taken);
    window(app);
    if already.is_some() {
        let _ = app.emit_to(WINDOW, "note-shot", ());
    }
}

/// Uma tarefa ditada: abre a janelinha preenchida, para a pessoa conferir e guardar.
pub fn dictated(a: &App, draft: crate::voice::hear::Draft, said: String) {
    let (shot, already) = (draft.shot, a.handle.get_webview_window(WINDOW).is_some());
    *a.note_draft.lock().unwrap() = Some(Dictated { draft, said });
    if shot { with_shot(&a.handle) } else { window(&a.handle) }
    if already {
        let _ = a.handle.emit_to(WINDOW, "note-draft", ());
    }
}

#[derive(Clone, Serialize)]
pub struct Dictated {
    #[serde(flatten)]
    draft: crate::voice::hear::Draft,
    said: String,
}

/// O que acabou de ser ditado. Sai uma vez só.
#[tauri::command]
pub async fn note_draft(app: State<'_, App>) -> Result<Option<Dictated>, String> {
    Ok(app.note_draft.lock().unwrap().take())
}

fn window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(WINDOW) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let made = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("index.html#nota".into()))
        .title(ts!("Anotar tarefa", "Note a task"))
        .inner_size(560.0, 420.0)
        .min_inner_size(420.0, 340.0)
        .center()
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(true)
        .build();
    match made {
        Ok(w) => {
            let _ = w.set_focus();
        }
        Err(e) => eprintln!("quick note: {e}"),
    }
}

/// O retrato que o atalho acabou de tirar. Sai uma vez só.
#[tauri::command]
pub async fn note_shot(app: State<'_, App>) -> Result<Option<String>, String> {
    app.note_shot.lock().unwrap().take().transpose()
}

#[derive(Serialize)]
pub struct Status {
    #[serde(flatten)]
    prefs: Prefs,
    error: String,
    shot_error: String,
    wayland: bool,
    command: String,
}

fn status(a: &App) -> Status {
    let [error, shot_error] = a.note_error.lock().unwrap().clone();
    Status { prefs: prefs(&a.db.lock().unwrap()), error, shot_error, wayland: wayland(), command: format!("sheepdesk {FLAG}") }
}

#[tauri::command]
pub async fn note_status(app: State<'_, App>) -> Result<Status, String> {
    blocking(app, |a| Ok(status(&a))).await
}

#[tauri::command]
pub async fn note_set(app: State<'_, App>, shot: bool, on: bool, keys: String) -> Result<Status, String> {
    blocking(app, move |a| {
        let before = prefs(&a.db.lock().unwrap());
        let keys = keys.trim().to_string();
        let next = if shot { Prefs { shot_on: on, shot_keys: keys, ..before.clone() } } else { Prefs { on, keys, ..before.clone() } };
        let mine = if shot { &next.shot_keys } else { &next.keys };
        if on && crate::voice::keys(&a.db.lock().unwrap()).is_some_and(|v| same(&v, mine)) {
            return Err(ts!("Este atalho já é o dos comandos de voz. Escolha outro.", "This shortcut is already used for voice commands. Choose another.").into());
        }
        let errors = apply(&a.handle, &next);
        // O repetido aparece sempre no segundo: vale para o que a pessoa acabou de mudar.
        let clash = before != next && next.on && next.shot_on && same(&next.keys, &next.shot_keys);
        let mine = if clash { &errors[1] } else { &errors[shot as usize] };
        if !mine.is_empty() {
            let mine = mine.clone();
            // O que funcionava continua funcionando.
            *a.note_error.lock().unwrap() = apply(&a.handle, &before);
            crate::voice::rearm(&a);
            return Err(mine);
        }
        *a.note_error.lock().unwrap() = errors;
        crate::voice::rearm(&a);
        store_key(&a.db.lock().unwrap(), PREFS, &serde_json::to_string(&next).map_err(|e| e.to_string())?)?;
        Ok(status(&a))
    })
    .await
}

#[tauri::command]
pub fn note_open(handle: AppHandle) {
    open(&handle);
}

#[tauri::command]
pub fn note_close(handle: AppHandle) {
    if let Some(w) = handle.get_webview_window(WINDOW) {
        let _ = w.destroy();
    }
}

#[derive(Serialize)]
pub struct Choice {
    id: i64,
    name: String,
}

#[derive(Serialize)]
pub struct Projects {
    list: Vec<Choice>,
    /// O da última anotação.
    last: Option<i64>,
}

#[tauri::command]
pub async fn note_projects(app: State<'_, App>) -> Result<Projects, String> {
    blocking(app, |a| {
        let db = a.db.lock().unwrap();
        let list: Vec<Choice> = db::list(&db)?.into_iter().map(|p| Choice { id: p.id, name: p.name }).collect();
        let last = load_key(&db, PROJECT).and_then(|t| t.parse().ok()).filter(|id| list.iter().any(|p| p.id == *id));
        Ok(Projects { list, last })
    })
    .await
}

/// Guarda a tarefa em "A fazer". Se uma imagem não puder ser guardada, a tarefa também não fica.
fn save(db: &rusqlite::Connection, data: &std::path::Path, project: i64, title: &str, notes: &str, images: &[String]) -> Result<i64, String> {
    db::get(db, project)?;
    let id = tasks::add(db, project, title, notes, None)?;
    task_images::forget(data, id);
    if let Err(e) = task_images::add(data, id, images) {
        task_images::forget(data, id);
        tasks::delete(db, id)?;
        return Err(e);
    }
    store_key(db, PROJECT, &project.to_string())?;
    Ok(id)
}

#[tauri::command]
pub async fn note_save(app: State<'_, App>, project_id: i64, title: String, notes: String, images: Vec<String>) -> Result<i64, String> {
    blocking(app, move |a| {
        let id = save(&a.db.lock().unwrap(), &a.data_dir, project_id, &title, &notes, &images)?;
        let _ = a.handle.emit("tasks-changed", ());
        Ok(id)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atalho_precisa_de_uma_tecla_de_apoio() {
        let p = Prefs::default();
        assert!(check(&p.keys).is_ok() && check(&p.shot_keys).is_ok() && !same(&p.keys, &p.shot_keys));
        assert!(same("Ctrl+Alt+N", "alt+ctrl+n"));
        // Quem já tinha escolhido um atalho ganha o do retrato sem perder o seu.
        let old: Prefs = serde_json::from_str(r#"{"on":false,"keys":"Super+J"}"#).unwrap();
        assert_eq!((old.on, old.keys.as_str(), old.shot_on), (false, "Super+J", true));
        for bad in ["N", "Shift+N", "Ctrl+", "Ctrl+Banana", ""] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }
}
