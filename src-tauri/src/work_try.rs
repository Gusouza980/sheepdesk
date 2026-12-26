//! Testar na prática: como abrir o projeto na pasta do trabalho e o que a pessoa achou. O projeto roda num
//! terminal do app; aqui só se sugere o comando e se guarda a opinião, com o código em que ela vale.

use crate::ai_sessions as sessions;
use crate::work::{self, Trial};
use crate::{blocking, db, docker, sail, scripts, App};
use serde::Serialize;
use std::path::Path;
use tauri::State;

const NOTES: usize = 4000;
/// Scripts que costumam deixar o projeto no ar, na ordem em que são sugeridos.
const NAMES: &[&str] = &["dev", "start", "serve", "develop", "preview"];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Launch {
    pub label: String,
    pub command: String,
    /// "default" ou "container", como nos terminais.
    pub shell: String,
    pub service: Option<String>,
}

/// Os scripts da pasta do trabalho primeiro; depois, os comandos salvos no projeto.
pub(crate) fn launches(dir: &Path, sail: Option<&str>, saved: Vec<db::SavedCommand>) -> Vec<Launch> {
    let found = scripts::detect(dir, sail);
    let mut out: Vec<Launch> = Vec::new();
    let mut add = |l: Launch| {
        if !out.iter().any(|o| (&o.command, &o.shell, &o.service) == (&l.command, &l.shell, &l.service)) {
            out.push(l);
        }
    };
    for name in NAMES {
        for s in found.iter().filter(|s| s.name == *name) {
            let shell = if s.service.is_some() { "container" } else { "default" };
            add(Launch { label: s.command.clone(), command: s.command.clone(), shell: shell.into(), service: s.service.clone() });
        }
    }
    // Com o Sail, quem serve o site é o container.
    if sail.is_none() && dir.join("artisan").is_file() {
        add(Launch { label: "php artisan serve".into(), command: "php artisan serve".into(), shell: "default".into(), service: None });
    }
    for c in saved {
        add(Launch { label: c.label, command: c.command, shell: c.shell, service: c.service });
    }
    out
}

pub(crate) fn opinion(ok: bool, notes: &str) -> Result<String, String> {
    let notes = notes.trim();
    if !ok && notes.is_empty() {
        return Err(ts!("Escreva o que precisa mudar.", "Write what needs to change.").into());
    }
    if notes.chars().count() > NOTES {
        return Err(tr!("O texto passa de {NOTES} caracteres.", "The text is over {NOTES} characters."));
    }
    Ok(notes.into())
}

#[tauri::command]
pub async fn ai_session_try_options(app: State<'_, App>, id: String) -> Result<Vec<Launch>, String> {
    blocking(app, move |a| {
        let (s, at) = sessions::resolve_session_worktree(&a, &id)?;
        let services: Vec<String> = if docker::has_compose(&at.host_dir) {
            a.load(&a.project(s.project_id)?, false)?.config.map(|c| c.services.keys().cloned().collect()).unwrap_or_default()
        } else {
            Vec::new()
        };
        let sail = sail::app_service(&at.host_dir, &services);
        let saved = db::commands(&a.db.lock().unwrap(), s.project_id)?;
        Ok(launches(Path::new(&at.host_dir), sail.as_deref(), saved))
    })
    .await
}

/// Guarda o que a pessoa achou. Vale para o código de agora: mudou, precisa testar de novo.
#[tauri::command]
pub async fn ai_session_trial(app: State<'_, App>, id: String, ok: bool, notes: String) -> Result<(), String> {
    blocking(app, move |a| {
        let notes = opinion(ok, &notes)?;
        let (s, at) = sessions::resolve_session_worktree(&a, &id)?;
        sessions::idle(&a, &s)?;
        let code = work::code_of(&crate::git::locate(&at)?, &at.host_dir)?;
        let trial = Trial { ok, notes, code, at: sessions::now_unix() };
        work::change(&a.db.lock().unwrap(), &id, |w| w.trial = Some(trial))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sugere_o_que_deixa_o_projeto_no_ar_sem_repetir() {
        let dir = std::env::temp_dir().join(format!("sheepdesk-try-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("package.json"), r#"{"scripts":{"build":"x","preview":"x","dev":"vite","test":"x"}}"#).unwrap();
        std::fs::write(dir.join("artisan"), "").unwrap();
        let saved = |label: &str, command: &str| db::SavedCommand { id: 1, label: label.into(), command: command.into(), shell: "default".into(), service: None };
        let all = launches(&dir, None, vec![saved("Repetido", "npm run dev"), saved("Fila", "php artisan queue:work")]);
        let names: Vec<_> = all.iter().map(|l| l.command.as_str()).collect();
        assert_eq!(names, ["npm run dev", "npm run preview", "php artisan serve", "php artisan queue:work"]);
        assert!(!launches(&dir, Some("laravel.test"), vec![]).iter().any(|l| l.command.contains("serve")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pedir_mudanca_exige_dizer_o_que() {
        assert!(opinion(false, "  ").is_err());
        assert!(opinion(false, &"x".repeat(NOTES + 1)).is_err());
        assert_eq!(opinion(true, " ").unwrap(), "");
        assert_eq!(opinion(false, " botão azul ").unwrap(), "botão azul");
    }
}
