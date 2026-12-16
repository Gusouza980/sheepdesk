//! Worktrees criados fora do SheepDesk (app do Claude, Cursor, `git worktree add` à mão).
//! Só leitura: os repositórios vêm dos projetos cadastrados e das pastas do histórico das IAs.

use super::{blocking, cursor, scan_local_cli_sessions};
use crate::{db, git, runner::Runner, App};
use serde::Serialize;
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::State;

#[derive(Debug, Serialize)]
pub struct ExternalWorktree {
    path: String,
    branch: Option<String>,
    head: String,
    repo_name: String,
    repo_path: String,
    project_id: Option<i64>,
    origin: &'static str,
    /// `None` quando o git não conseguiu ler o worktree (pasta apagada, por exemplo).
    changed_files: Option<usize>,
}

fn origin_of(path: &str) -> &'static str {
    let p = path.replace('\\', "/");
    if p.contains("/.claude/worktrees/") {
        "Claude Code"
    } else if p.contains("/.cursor/worktrees/") {
        "Cursor"
    } else if p.contains("/.codex/worktrees/") {
        "Codex"
    } else {
        "Git"
    }
}

/// Sobe a partir de `dir` até o repositório principal que tenha worktrees vinculados.
fn repo_with_worktrees(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|p| p.join(".git").join("worktrees").is_dir())
        .map(Path::to_path_buf)
}

fn collect(a: &App) -> Result<Vec<ExternalWorktree>, String> {
    let (projects, own): (Vec<db::Project>, HashSet<String>) = {
        let db = a.db.lock().unwrap();
        let mut stmt = db
            .prepare("SELECT worktree_path FROM ai_agent_sessions")
            .map_err(|e| e.to_string())?;
        let own = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .flatten()
            .collect();
        (db::list(&db)?, own)
    };

    let mut repos: Vec<(git::Repo, Option<&db::Project>)> = Vec::new();
    let mut seen_dirs = HashSet::new();
    for project in &projects {
        let Ok(repo) = a.repo(project.id) else { continue };
        if seen_dirs.insert(repo.dir().to_string()) {
            repos.push((repo, Some(project)));
        }
    }

    let mut cwds: BTreeSet<String> = scan_local_cli_sessions(400).into_iter().map(|s| s.cwd).collect();
    cwds.extend(cursor::sessions(300).into_iter().map(|s| s.cwd));
    for cwd in cwds {
        let Some(root) = repo_with_worktrees(Path::new(&cwd)) else { continue };
        let dir = root.to_string_lossy().into_owned();
        if seen_dirs.insert(dir.clone()) {
            repos.push((git::Repo::at(Runner::Native, dir), None));
        }
    }

    let mut out = Vec::new();
    let mut seen_paths = HashSet::new();
    for (repo, project) in repos {
        let Ok(list) = repo.worktree_list() else { continue };
        let main = list.iter().find(|w| w.main).map_or(repo.dir().to_string(), |w| w.path.clone());
        let repo_name = project.map(|p| p.name.clone()).unwrap_or_else(|| {
            main.rsplit(['/', '\\']).next().unwrap_or(&main).to_string()
        });
        for wt in list {
            if wt.main || wt.bare || own.contains(&wt.path) || !seen_paths.insert(wt.path.clone()) {
                continue;
            }
            let changed_files = git::Repo::at(repo.runner().clone(), wt.path.clone())
                .status()
                .ok()
                .map(|st| st.head.files.len());
            out.push(ExternalWorktree {
                origin: origin_of(&wt.path),
                path: wt.path,
                branch: wt.branch,
                head: wt.head,
                repo_name: repo_name.clone(),
                repo_path: main.clone(),
                project_id: project.map(|p| p.id),
                changed_files,
            });
        }
    }
    out.sort_by(|a, b| (&a.repo_name, &a.path).cmp(&(&b.repo_name, &b.path)));
    Ok(out)
}

#[tauri::command]
pub async fn ai_external_worktrees(app: State<'_, App>) -> Result<Vec<ExternalWorktree>, String> {
    blocking(app, |a| collect(&a)).await
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(t) if t.is_dir() => dir_size(&entry.path()),
            Ok(t) if t.is_file() => entry.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// Separado da listagem porque percorrer alguns GB demora. Só mede pastas que são worktrees vinculados.
#[tauri::command]
pub async fn ai_external_worktree_size(app: State<'_, App>, path: String) -> Result<Option<u64>, String> {
    blocking(app, move |_| {
        let dir = Path::new(&path);
        Ok(dir.join(".git").is_file().then(|| dir_size(dir)))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconhece_a_origem_pelo_caminho() {
        assert_eq!(origin_of("/home/u/app/.claude/worktrees/x"), "Claude Code");
        assert_eq!(origin_of(r"C:\app\.cursor\worktrees\x"), "Cursor");
        assert_eq!(origin_of("/home/u/app-feat"), "Git");
    }

    #[test]
    fn acha_o_repositorio_a_partir_de_uma_subpasta() {
        let root = std::env::temp_dir().join(format!("sheepdesk-extwt-{}", std::process::id()));
        let inside = root.join(".claude").join("worktrees").join("x");
        fs::create_dir_all(root.join(".git").join("worktrees")).unwrap();
        fs::create_dir_all(&inside).unwrap();
        let found = repo_with_worktrees(&inside);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(found, Some(root));
    }
}
