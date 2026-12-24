//! Gerenciador das skills das IAs instaladas (Claude Code, Codex, Cursor e Gemini).
//!
//! Skill é conteúdo de terceiros: nada dela é executado aqui, e a tela só manda ids e textos, que
//! são conferidos de novo em `places` antes de qualquer leitura ou gravação.

mod config;
mod files;
mod frontmatter;
pub mod install;
pub mod inventory;
pub mod ops;
pub mod pack;
pub mod places;
#[cfg(test)]
mod tests;
mod usage;

use crate::{blocking, db, runner, App};
use places::{Env, Home, Proj, Tool};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::State;

/// No Windows, achar os homes do WSL chama o `wsl.exe`: guarda por alguns minutos.
fn homes() -> Vec<PathBuf> {
    static LAST: Mutex<Option<(Instant, Vec<PathBuf>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    match &*last {
        Some((at, dirs)) if at.elapsed() < Duration::from_secs(300) => dirs.clone(),
        _ => {
            let dirs = crate::ai_history::home_dirs();
            *last = Some((Instant::now(), dirs.clone()));
            dirs
        }
    }
}

fn distro(path: &Path) -> Option<(String, String)> {
    runner::parse_unc(&places::plain(path))
}

pub fn env(a: &App) -> Result<Env, String> {
    let homes: Vec<Home> = homes()
        .into_iter()
        .map(|dir| {
            let label = distro(&dir)
                .map(|(d, linux)| format!("WSL {d} ({})", linux.rsplit('/').next().unwrap_or("")))
                .unwrap_or_default();
            Home { dir, label }
        })
        .collect();
    if homes.is_empty() {
        return Err(ts!("Não foi possível achar a pasta do usuário.", "Could not find the user folder.").into());
    }
    let projects = db::list(&a.db.lock().unwrap())?;
    let projects = projects
        .into_iter()
        .filter_map(|p| {
            let dir = PathBuf::from(runner::resolve(&p.path).ok()?.host_dir);
            if !dir.is_dir() {
                return None;
            }
            // Projeto dentro do WSL segue as configurações do home daquela distro.
            let home = match distro(&dir) {
                Some((name, _)) => {
                    let same = |h: &&Home| distro(&h.dir).is_some_and(|(d, _)| d.eq_ignore_ascii_case(&name));
                    let inside = homes.iter().find(|h| same(h) && dir.starts_with(&h.dir));
                    let chosen = inside.or_else(|| homes.iter().find(same))?;
                    homes.iter().position(|h| h.dir == chosen.dir)?
                }
                None => 0,
            };
            Some(Proj { id: p.id, name: p.name, dir, home })
        })
        .collect();
    let machine = if cfg!(target_os = "linux") {
        vec![
            (Tool::Claude, PathBuf::from("/etc/claude-code/.claude/skills")),
            (Tool::Codex, PathBuf::from("/etc/codex/skills")),
        ]
    } else {
        Vec::new()
    };
    Ok(Env { homes, projects, store: a.data_dir.join("skills-das-ias"), links: cfg!(unix), machine })
}

#[tauri::command]
pub async fn agent_skills_inventory(app: State<'_, App>) -> Result<inventory::Inventory, String> {
    blocking(app, |a| Ok(inventory::build(&env(&a)?))).await
}

#[tauri::command]
pub async fn agent_skills_usage(app: State<'_, App>) -> Result<Vec<usage::Usage>, String> {
    blocking(app, |a| Ok(usage::collect(&env(&a)?))).await
}

#[tauri::command]
pub async fn agent_skill_detail(app: State<'_, App>, id: String) -> Result<ops::Detail, String> {
    blocking(app, move |a| ops::detail(&env(&a)?, &id)).await
}

#[tauri::command]
pub async fn agent_skill_file(app: State<'_, App>, id: String, path: String) -> Result<files::FileText, String> {
    blocking(app, move |a| ops::file(&env(&a)?, &id, &path)).await
}

#[tauri::command]
pub async fn agent_skill_validate(text: String, folder: String) -> Result<Vec<frontmatter::Problem>, String> {
    Ok(ops::validate(&text, &folder))
}

#[tauri::command]
pub async fn agent_skill_toggle(app: State<'_, App>, id: String, ai: String, enabled: bool, revision: String) -> Result<ops::Written, String> {
    blocking(app, move |a| ops::toggle(&env(&a)?, &id, &ai, enabled, &revision)).await
}

#[tauri::command]
pub async fn agent_skill_create(app: State<'_, App>, target: String, name: String, description: String, body: String) -> Result<String, String> {
    blocking(app, move |a| ops::create(&env(&a)?, &target, &name, &description, &body)).await
}

#[tauri::command]
pub async fn agent_skill_save(app: State<'_, App>, id: String, text: String, revision: String) -> Result<ops::Written, String> {
    blocking(app, move |a| ops::save(&env(&a)?, &id, &text, &revision)).await
}

#[tauri::command]
pub async fn agent_skill_share_plan(app: State<'_, App>, id: String, target: String, mode: String) -> Result<ops::SharePlan, String> {
    blocking(app, move |a| ops::share_plan(&env(&a)?, &id, &target, &mode)).await
}

#[tauri::command]
pub async fn agent_skill_share_apply(
    app: State<'_, App>,
    id: String,
    target: String,
    mode: String,
    token: String,
    overwrite: bool,
) -> Result<ops::Shared, String> {
    blocking(app, move |a| ops::share_apply(&env(&a)?, &id, &target, &mode, &token, overwrite)).await
}

#[tauri::command]
pub async fn agent_skill_remove(app: State<'_, App>, id: String) -> Result<ops::TrashItem, String> {
    blocking(app, move |a| ops::remove(&env(&a)?, &id)).await
}

#[tauri::command]
pub async fn agent_skills_trash(app: State<'_, App>) -> Result<Vec<ops::TrashItem>, String> {
    blocking(app, |a| Ok(ops::trash(&env(&a)?))).await
}

#[tauri::command]
pub async fn agent_skill_restore(app: State<'_, App>, id: String) -> Result<ops::TrashItem, String> {
    blocking(app, move |a| ops::restore(&env(&a)?, &id)).await
}

#[tauri::command]
pub async fn agent_skill_purge(app: State<'_, App>, id: String) -> Result<(), String> {
    blocking(app, move |a| ops::purge(&env(&a)?, &id)).await
}
