//! Cadastro de projetos em SQLite.

use crate::docker::Overrides;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Project {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub overrides: Overrides,
    pub workspace: String,
}

#[derive(Clone, Debug, Serialize, serde::Deserialize, PartialEq)]
pub struct Workspace {
    pub name: String,
    pub color: String,
}

/// Comando que o "Iniciar ambiente" abre em um terminal próprio.
#[derive(Clone, Debug, Serialize)]
pub struct SavedCommand {
    pub id: i64,
    pub label: String,
    pub command: String,
    pub shell: String,
    pub service: Option<String>,
}

#[derive(Clone, Debug, Serialize, serde::Deserialize, PartialEq)]
pub struct PortLabel {
    pub port: u16,
    pub label: String,
    pub path: String,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

pub fn open(file: &Path) -> Result<Connection, String> {
    let db = Connection::open(file).map_err(err)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS projects (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            path TEXT NOT NULL UNIQUE,
            port_overrides TEXT NOT NULL DEFAULT '{}'
        );
        CREATE TABLE IF NOT EXISTS commands (
            id INTEGER PRIMARY KEY,
            project_id INTEGER NOT NULL,
            label TEXT NOT NULL,
            command TEXT NOT NULL,
            shell TEXT NOT NULL,
            service TEXT
        );
        CREATE TABLE IF NOT EXISTS locked_branches (
            project_id INTEGER NOT NULL,
            name TEXT NOT NULL,
            PRIMARY KEY (project_id, name)
        );
        CREATE TABLE IF NOT EXISTS dismissed_env (
            project_id INTEGER NOT NULL,
            path TEXT NOT NULL,
            PRIMARY KEY (project_id, path)
        );
        CREATE TABLE IF NOT EXISTS port_labels (
            project_id INTEGER NOT NULL,
            port INTEGER NOT NULL,
            label TEXT NOT NULL,
            path TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (project_id, port)
        );
        CREATE TABLE IF NOT EXISTS workspaces (
            name TEXT PRIMARY KEY,
            color TEXT NOT NULL DEFAULT '#39ff14'
        );",
    )
    .map_err(err)?;

    let cols: Vec<String> = {
        let mut stmt = db.prepare("PRAGMA table_info(projects)").map_err(err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        rows
    };
    if !cols.iter().any(|c| c == "workspace") {
        db.execute("ALTER TABLE projects ADD COLUMN workspace TEXT NOT NULL DEFAULT 'Pessoal'", [])
            .map_err(err)?;
    }
    let ws_count: i64 = db
        .query_row("SELECT COUNT(*) FROM workspaces", [], |r| r.get(0))
        .unwrap_or(0);
    if ws_count == 0 {
        db.execute("INSERT OR IGNORE INTO workspaces (name, color) VALUES ('Pessoal', '#39ff14')", [])
            .map_err(err)?;
        db.execute("INSERT OR IGNORE INTO workspaces (name, color) VALUES ('Trabalho', '#4fd1c5')", [])
            .map_err(err)?;
    }
    crate::tasks::prepare(&db)?;
    crate::database::prepare(&db)?;
    db.execute_batch(crate::health::SCHEMA).map_err(err)?;
    db.execute_batch(crate::setup::SCHEMA).map_err(err)?;
    db.execute_batch(crate::voice::names::SCHEMA).map_err(err)?;
    db.execute_batch(crate::envfile::SCHEMA).map_err(err)?;
    db.execute_batch(crate::httpclient::SCHEMA).map_err(err)?;
    crate::profiles::prepare(&db)?;
    db.execute_batch(crate::updates::SCHEMA).map_err(err)?;
    db.execute_batch(crate::assistant::SCHEMA).map_err(err)?;
    crate::ai_usage::prepare(&db)?;
    crate::ai_sessions::prepare(&db)?;
    crate::work_talk::prepare(&db)?;
    crate::task_queue::prepare(&db)?;
    db.execute_batch(crate::skills::SCHEMA).map_err(err)?;
    db.execute_batch(crate::snippets::SCHEMA).map_err(err)?;
    db.execute_batch(crate::servers::SCHEMA).map_err(err)?;
    db.execute_batch(crate::investigate::SCHEMA).map_err(err)?;
    db.execute_batch(crate::org::LINKS_SCHEMA).map_err(err)?;
    db.execute_batch(crate::org::LIBRARY_SCHEMA).map_err(err)?;
    db.execute_batch(crate::org::PROGRESS_SCHEMA).map_err(err)?;
    db.execute_batch(crate::org::CONFIG_SCHEMA).map_err(err)?;
    db.execute_batch(crate::org::CONFIG_UNDO_SCHEMA).map_err(err)?;
    db.execute_batch(crate::org::ALERTS_SCHEMA).map_err(err)?;
    db.execute_batch(crate::team_review::SCHEMA).map_err(err)?;
    crate::errors::prepare(&db)?;
    crate::task_prep::prepare(&db)?;
    db.execute_batch(crate::routines::SCHEMA).map_err(err)?;
    crate::harness::prepare(&db)?;
    Ok(db)
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Project> {
    Ok(Project {
        id: r.get(0)?,
        name: r.get(1)?,
        path: r.get(2)?,
        overrides: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
        workspace: r.get::<_, String>(4).unwrap_or_else(|_| "Pessoal".into()),
    })
}

const SELECT: &str = "SELECT id, name, path, port_overrides, workspace FROM projects";

pub fn list(db: &Connection) -> Result<Vec<Project>, String> {
    let mut stmt = db.prepare(&format!("{SELECT} ORDER BY name COLLATE NOCASE")).map_err(err)?;
    let rows = stmt.query_map([], row).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn get(db: &Connection, id: i64) -> Result<Project, String> {
    db.query_row(&format!("{SELECT} WHERE id = ?1"), [id], row).map_err(err)
}

pub fn add(db: &Connection, name: &str, path: &str) -> Result<i64, String> {
    db.execute("INSERT INTO projects (name, path) VALUES (?1, ?2)", params![name, path])
        .map_err(|e| if e.to_string().contains("UNIQUE") { ts!("Essa pasta já está cadastrada", "This folder is already registered").into() } else { err(e) })?;
    Ok(db.last_insert_rowid())
}

pub fn remove(db: &Connection, id: i64) -> Result<(), String> {
    // O SQLite reaproveita ids: os comandos precisam sair junto com o projeto.
    db.execute("DELETE FROM commands WHERE project_id = ?1", [id]).map_err(err)?;
    db.execute("DELETE FROM locked_branches WHERE project_id = ?1", [id]).map_err(err)?;
    db.execute("DELETE FROM dismissed_env WHERE project_id = ?1", [id]).map_err(err)?;
    db.execute("DELETE FROM port_labels WHERE project_id = ?1", [id]).map_err(err)?;
    crate::tasks::delete_of_project(db, id)?;
    crate::database::forget_project(db, id)?;
    crate::health::forget_project(db, id)?;
    crate::setup::forget_project(db, id)?;
    crate::voice::names::forget_project(db, id)?;
    crate::envfile::forget_project(db, id)?;
    crate::httpclient::forget_project(db, id)?;
    crate::profiles::forget_project(db, id)?;
    crate::updates::forget(db, id)?;
    crate::assistant::forget_project(db, id)?;
    crate::ai_usage::forget_project(db, id)?;
    crate::work_talk::forget_project(db, id)?;
    crate::ai_sessions::forget_project(db, id)?;
    crate::skills::forget_project(db, id)?;
    crate::snippets::forget_project(db, id)?;
    crate::servers::forget_project(db, id)?;
    crate::org::forget_project(db, id)?;
    crate::team_review::forget_project(db, id)?;
    crate::errors::forget(db, crate::errors::Owner::Project(id))?;
    crate::routines::forget_project(db, id)?;
    crate::harness::forget_project(db, id)?;
    db.execute("DELETE FROM projects WHERE id = ?1", [id]).map(|_| ()).map_err(err)
}

pub fn commands(db: &Connection, project_id: i64) -> Result<Vec<SavedCommand>, String> {
    let mut stmt = db
        .prepare("SELECT id, label, command, shell, service FROM commands WHERE project_id = ?1 ORDER BY id")
        .map_err(err)?;
    let rows = stmt
        .query_map([project_id], |r| {
            Ok(SavedCommand { id: r.get(0)?, label: r.get(1)?, command: r.get(2)?, shell: r.get(3)?, service: r.get(4)? })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn add_command(db: &Connection, project_id: i64, label: &str, command: &str, shell: &str, service: Option<&str>) -> Result<(), String> {
    db.execute(
        "INSERT INTO commands (project_id, label, command, shell, service) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![project_id, label, command, shell, service],
    )
    .map(|_| ())
    .map_err(err)
}

pub fn remove_command(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM commands WHERE id = ?1", [id]).map(|_| ()).map_err(err)
}

pub fn set_overrides(db: &Connection, id: i64, overrides: &Overrides) -> Result<(), String> {
    let json = serde_json::to_string(overrides).map_err(|e| e.to_string())?;
    db.execute("UPDATE projects SET port_overrides = ?1 WHERE id = ?2", params![json, id])
        .map(|_| ())
        .map_err(err)
}

pub fn locked_branches(db: &Connection, project_id: i64) -> Result<Vec<String>, String> {
    let mut stmt = db
        .prepare("SELECT name FROM locked_branches WHERE project_id = ?1 ORDER BY name COLLATE NOCASE")
        .map_err(err)?;
    let rows = stmt.query_map([project_id], |r| r.get(0)).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn set_branch_lock(db: &Connection, project_id: i64, name: &str, locked: bool) -> Result<Vec<String>, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ts!("Informe o nome da branch", "Enter the branch name").into());
    }
    if locked {
        db.execute("INSERT OR IGNORE INTO locked_branches (project_id, name) VALUES (?1, ?2)", params![project_id, name])
            .map_err(err)?;
    } else {
        db.execute("DELETE FROM locked_branches WHERE project_id = ?1 AND name = ?2", params![project_id, name])
            .map_err(err)?;
    }
    locked_branches(db, project_id)
}

pub fn dismissed_env(db: &Connection, project_id: i64) -> Result<HashSet<String>, String> {
    let mut stmt = db
        .prepare("SELECT path FROM dismissed_env WHERE project_id = ?1")
        .map_err(err)?;
    let rows = stmt.query_map([project_id], |r| r.get::<_, String>(0)).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn set_env_dismissed(db: &Connection, project_id: i64, path: &str, dismissed: bool) -> Result<(), String> {
    if dismissed {
        db.execute("INSERT OR IGNORE INTO dismissed_env (project_id, path) VALUES (?1, ?2)", params![project_id, path])
            .map(|_| ())
            .map_err(err)
    } else {
        db.execute("DELETE FROM dismissed_env WHERE project_id = ?1 AND path = ?2", params![project_id, path])
            .map(|_| ())
            .map_err(err)
    }
}

pub fn port_labels(db: &Connection, project_id: i64) -> Result<Vec<PortLabel>, String> {
    let mut stmt = db
        .prepare("SELECT port, label, path FROM port_labels WHERE project_id = ?1 ORDER BY port")
        .map_err(err)?;
    let rows = stmt
        .query_map([project_id], |r| {
            Ok(PortLabel {
                port: r.get::<_, i64>(0)? as u16,
                label: r.get(1)?,
                path: r.get(2)?,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn set_port_label(db: &Connection, project_id: i64, port: u16, label: &str, path: &str) -> Result<Vec<PortLabel>, String> {
    let label = label.trim();
    let path = path.trim();
    if label.is_empty() && path.is_empty() {
        db.execute("DELETE FROM port_labels WHERE project_id = ?1 AND port = ?2", params![project_id, port as i64])
            .map_err(err)?;
    } else {
        let final_label = if label.is_empty() { format!(":{port}") } else { label.to_string() };
        let clean_path = if path.is_empty() || path.starts_with('/') { path.to_string() } else { format!("/{path}") };
        db.execute(
            "INSERT OR REPLACE INTO port_labels (project_id, port, label, path) VALUES (?1, ?2, ?3, ?4)",
            params![project_id, port as i64, final_label, clean_path],
        )
        .map_err(err)?;
    }
    port_labels(db, project_id)
}

pub fn list_workspaces(db: &Connection) -> Result<Vec<Workspace>, String> {
    let mut stmt = db
        .prepare("SELECT name, color FROM workspaces ORDER BY (name = 'Pessoal') DESC, name COLLATE NOCASE")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| Ok(Workspace { name: r.get(0)?, color: r.get(1)? }))
        .map_err(err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(err)
}

pub fn save_workspace(db: &Connection, name: &str, color: &str) -> Result<Vec<Workspace>, String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err(ts!("Informe o nome do workspace.", "Enter the workspace name.").into());
    }
    let clean_color = {
        let c = color.trim();
        if c.starts_with('#') && (c.len() == 4 || c.len() == 7) {
            c.to_string()
        } else {
            "#39ff14".to_string()
        }
    };
    db.execute(
        "INSERT OR REPLACE INTO workspaces (name, color) VALUES (?1, ?2)",
        params![clean, clean_color],
    )
    .map_err(err)?;
    list_workspaces(db)
}

pub fn delete_workspace(db: &Connection, name: &str) -> Result<Vec<Workspace>, String> {
    let clean = name.trim();
    if clean.eq_ignore_ascii_case("Pessoal") {
        return Err(ts!("O workspace padrão 'Pessoal' não pode ser removido.", "The default workspace 'Pessoal' cannot be removed.").into());
    }
    db.execute("UPDATE projects SET workspace = 'Pessoal' WHERE workspace = ?1", [clean])
        .map_err(err)?;
    db.execute("DELETE FROM workspaces WHERE name = ?1", [clean])
        .map_err(err)?;
    list_workspaces(db)
}

pub fn set_project_workspace(db: &Connection, project_id: i64, workspace: &str) -> Result<(), String> {
    let clean = workspace.trim();
    let target = if clean.is_empty() { "Pessoal" } else { clean };
    db.execute(
        "INSERT OR IGNORE INTO workspaces (name, color) VALUES (?1, '#39ff14')",
        [target],
    )
    .map_err(err)?;
    db.execute(
        "UPDATE projects SET workspace = ?1 WHERE id = ?2",
        params![target, project_id],
    )
    .map(|_| ())
    .map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cadastra_e_persiste_troca_de_porta() {
        let db = open(Path::new(":memory:")).unwrap();
        let id = add(&db, "a", r"C:\a").unwrap();
        assert!(add(&db, "b", r"C:\a").is_err());
        let mut o = Overrides::new();
        o.entry("db".into()).or_default().insert(5432, 5433);
        set_overrides(&db, id, &o).unwrap();
        assert_eq!(get(&db, id).unwrap().overrides, o);
        add_command(&db, id, "dev", "npm run dev", "default", None).unwrap();
        assert_eq!(commands(&db, id).unwrap()[0].command, "npm run dev");
        assert_eq!(set_branch_lock(&db, id, "develop", true).unwrap(), vec!["develop".to_string()]);
        assert_eq!(set_branch_lock(&db, id, "homolog", true).unwrap(), vec!["develop".to_string(), "homolog".to_string()]);
        assert_eq!(set_branch_lock(&db, id, "develop", false).unwrap(), vec!["homolog".to_string()]);
        assert_eq!(locked_branches(&db, id).unwrap(), vec!["homolog".to_string()]);
        set_env_dismissed(&db, id, ".env", true).unwrap();
        assert!(dismissed_env(&db, id).unwrap().contains(".env"));
        set_env_dismissed(&db, id, ".env", false).unwrap();
        assert!(!dismissed_env(&db, id).unwrap().contains(".env"));
        set_env_dismissed(&db, id, ".env", true).unwrap();
        let labels = set_port_label(&db, id, 8080, "API", "docs").unwrap();
        assert_eq!(labels, vec![PortLabel { port: 8080, label: "API".into(), path: "/docs".into() }]);
        assert!(set_port_label(&db, id, 8080, "", "").unwrap().is_empty());
        set_port_label(&db, id, 3000, "Web", "").unwrap();
        remove(&db, id).unwrap();
        assert!(commands(&db, id).unwrap().is_empty());
        assert!(locked_branches(&db, id).unwrap().is_empty());
        assert!(dismissed_env(&db, id).unwrap().is_empty());
        assert!(port_labels(&db, id).unwrap().is_empty());
        assert!(list(&db).unwrap().is_empty());

        let ws = save_workspace(&db, "Cliente Acme", "#ff9900").unwrap();
        assert!(ws.iter().any(|w| w.name == "Cliente Acme"));
        let pid = add(&db, "p2", r"C:\p2").unwrap();
        set_project_workspace(&db, pid, "Cliente Acme").unwrap();
        assert_eq!(get(&db, pid).unwrap().workspace, "Cliente Acme");
        delete_workspace(&db, "Cliente Acme").unwrap();
        assert_eq!(get(&db, pid).unwrap().workspace, "Pessoal");
    }
}
