//! Exportação e importação portátil de configurações dos projetos, perfis e IA.
//!
//! Nunca exporta tokens ou chaves guardadas no cofre (`secrets`).

use crate::db::PortLabel;
use crate::docker::Overrides;
use crate::profiles::ProfileScript;
use crate::{blocking, App};
use rusqlite::{params, params_from_iter, types::Value as SqlValue, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use tauri::State;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct CommandBackup {
    pub label: String,
    pub command: String,
    pub shell: String,
    pub service: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HealthBackup {
    pub label: String,
    pub url: String,
    pub expected_status: u16,
}

impl Default for HealthBackup {
    fn default() -> Self {
        Self {
            label: String::new(),
            url: String::new(),
            expected_status: 200,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HttpBackup {
    pub name: String,
    pub method: String,
    pub url: String,
    pub headers: serde_json::Value,
    pub body: String,
    pub updated_at: i64,
}

impl Default for HttpBackup {
    fn default() -> Self {
        Self {
            name: String::new(),
            method: String::new(),
            url: String::new(),
            headers: serde_json::Value::Array(Vec::new()),
            body: String::new(),
            updated_at: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct QueryBackup {
    pub name: String,
    pub sql: String,
    pub favorite: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ProjectBackup {
    pub name: String,
    pub path: String,
    pub workspace: String,
    pub overrides: Overrides,
    pub port_labels: Vec<PortLabel>,
    pub locked_branches: Vec<String>,
    pub dismissed_env: Vec<String>,
    pub commands: Vec<CommandBackup>,
    pub healthchecks: Vec<HealthBackup>,
    pub http_requests: Vec<HttpBackup>,
    pub db_queries: Vec<QueryBackup>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ProfileScriptBackup {
    pub project_path: String,
    pub label: String,
    pub command: String,
    pub shell: String,
    pub service: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ProfileBackup {
    pub name: String,
    pub project_paths: Vec<String>,
    pub scripts: Vec<ProfileScriptBackup>,
    pub wait_health: bool,
    pub boot_timeout_secs: u32,
}

impl Default for ProfileBackup {
    fn default() -> Self {
        Self {
            name: String::new(),
            project_paths: Vec::new(),
            scripts: Vec::new(),
            wait_health: false,
            boot_timeout_secs: 45,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct SkillBackup {
    pub name: String,
    pub description: String,
    pub prompt: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct SnippetBackup {
    pub title: String,
    pub category: String,
    pub command: String,
    pub target: String,
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PlaybookBackup {
    pub project_path: String,
    pub enabled: bool,
    pub run_tests: bool,
    pub custom_command: String,
}

impl Default for PlaybookBackup {
    fn default() -> Self {
        Self {
            project_path: String::new(),
            enabled: false,
            run_tests: true,
            custom_command: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ConfigBackup {
    pub version: u32,
    pub exported_at: i64,
    pub projects: Vec<ProjectBackup>,
    pub profiles: Vec<ProfileBackup>,
    pub ai_settings: Option<serde_json::Value>,
    pub workspaces: Vec<crate::db::Workspace>,
    pub ai_skills: Vec<SkillBackup>,
    pub snippets: Vec<SnippetBackup>,
    pub playbooks: Vec<PlaybookBackup>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SyncStatus {
    pub gist_id: Option<String>,
    pub gist_url: Option<String>,
    pub last_sync_at: Option<i64>,
    pub has_github_token: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ImportSummary {
    pub projects_added: usize,
    pub projects_matched: usize,
    pub profiles_saved: usize,
    pub commands_added: usize,
    pub healthchecks_added: usize,
    pub http_requests_added: usize,
    pub queries_added: usize,
    pub ai_settings_restored: bool,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

fn table_columns(db: &Connection, table: &str) -> Result<HashSet<String>, String> {
    // `table` só recebe nomes fixos deste módulo.
    let mut stmt = db.prepare(&format!("PRAGMA table_info({table})")).map_err(err)?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(1)).map_err(err)?;
    rows.collect::<Result<HashSet<String>, _>>().map_err(err)
}

fn has_parent_dir(path: &str) -> bool {
    path.split(['/', '\\']).any(|seg| seg == "..")
}

fn valid_project_path(path: &str) -> Result<String, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(ts!("Caminho de projeto vazio no backup", "Empty project path in the backup").into());
    }
    if has_parent_dir(trimmed) {
        return Err(tr!("Caminho de projeto inválido no backup: {trimmed}", "Invalid project path in the backup: {trimmed}"));
    }
    Ok(trimmed.to_string())
}

fn valid_http_method(method: &str) -> Result<String, String> {
    let normalized = method.trim().to_ascii_uppercase();
    match normalized.as_str() {
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS" => Ok(normalized),
        "" => Err(ts!("Método HTTP vazio no backup", "Empty HTTP method in the backup").into()),
        _ => Err(tr!("Método HTTP inválido no backup: {normalized}", "Invalid HTTP method in the backup: {normalized}")),
    }
}

fn is_secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    matches!(k.as_str(), "api_key" | "apikey" | "token" | "secret" | "password" | "secrets")
        || k.ends_with("_key")
        || k.ends_with("_token")
        || k.ends_with("_secret")
        || k.ends_with("_password")
}

fn strip_secret_keys(val: serde_json::Value) -> serde_json::Value {
    match val {
        serde_json::Value::Object(map) => {
            let cleaned = map
                .into_iter()
                .filter(|(k, _)| !is_secret_key(k))
                .map(|(k, v)| (k, strip_secret_keys(v)))
                .collect();
            serde_json::Value::Object(cleaned)
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.into_iter().map(strip_secret_keys).collect())
        }
        other => other,
    }
}

fn parse_headers_value(raw: Option<String>) -> serde_json::Value {
    let Some(text) = raw else {
        return serde_json::Value::Array(Vec::new());
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return serde_json::Value::Array(Vec::new());
    }
    serde_json::from_str(trimmed).unwrap_or_else(|_| serde_json::Value::String(trimmed.to_string()))
}

fn serialize_headers_value(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::Null => "[]".to_string(),
        serde_json::Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() { "[]".to_string() } else { trimmed.to_string() }
        }
        other => serde_json::to_string(other).unwrap_or_else(|_| "[]".to_string()),
    }
}

fn in_savepoint<T>(db: &Connection, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    db.execute_batch("SAVEPOINT sheepdesk_config_import").map_err(err)?;
    match work() {
        Ok(val) => {
            db.execute_batch("RELEASE SAVEPOINT sheepdesk_config_import").map_err(err)?;
            Ok(val)
        }
        Err(e) => {
            let _ = db.execute_batch(
                "ROLLBACK TO SAVEPOINT sheepdesk_config_import; RELEASE SAVEPOINT sheepdesk_config_import",
            );
            Err(e)
        }
    }
}

fn list_projects_raw(db: &Connection) -> Result<Vec<(i64, String, String, Overrides, String)>, String> {
    let cols = table_columns(db, "projects")?;
    if cols.is_empty() {
        return Ok(Vec::new());
    }
    if cols.contains("port_overrides") && cols.contains("workspace") {
        let projects = crate::db::list(db)?;
        Ok(projects
            .into_iter()
            .map(|p| (p.id, p.name, p.path, p.overrides, p.workspace))
            .collect())
    } else if cols.contains("port_overrides") {
        let mut stmt = db
            .prepare("SELECT id, name, path, port_overrides FROM projects ORDER BY name COLLATE NOCASE")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
                    "Pessoal".to_string(),
                ))
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    } else {
        let mut stmt = db
            .prepare("SELECT id, name, path FROM projects ORDER BY name COLLATE NOCASE")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, Overrides::default(), "Pessoal".to_string())))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }
}

fn export_port_labels(db: &Connection, project_id: i64) -> Result<Vec<PortLabel>, String> {
    let cols = table_columns(db, "port_labels")?;
    if cols.is_empty() {
        return Ok(Vec::new());
    }
    if cols.contains("path") {
        crate::db::port_labels(db, project_id)
    } else {
        let mut stmt = db
            .prepare("SELECT port, label FROM port_labels WHERE project_id = ?1 ORDER BY port")
            .map_err(err)?;
        let rows = stmt
            .query_map([project_id], |r| {
                Ok(PortLabel {
                    port: r.get::<_, i64>(0)? as u16,
                    label: r.get(1)?,
                    path: String::new(),
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }
}

fn export_commands(db: &Connection, project_id: i64) -> Result<Vec<CommandBackup>, String> {
    let cols = table_columns(db, "commands")?;
    if cols.is_empty() {
        return Ok(Vec::new());
    }
    if cols.contains("service") {
        let items = crate::db::commands(db, project_id)?;
        Ok(items
            .into_iter()
            .map(|c| CommandBackup {
                label: c.label,
                command: c.command,
                shell: c.shell,
                service: c.service,
            })
            .collect())
    } else {
        let mut stmt = db
            .prepare("SELECT label, command, shell FROM commands WHERE project_id = ?1 ORDER BY id")
            .map_err(err)?;
        let rows = stmt
            .query_map([project_id], |r| {
                Ok(CommandBackup {
                    label: r.get(0)?,
                    command: r.get(1)?,
                    shell: r.get(2)?,
                    service: None,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }
}

fn export_healthchecks(db: &Connection, project_id: i64) -> Result<Vec<HealthBackup>, String> {
    let cols = table_columns(db, "healthchecks")?;
    if cols.is_empty() {
        return Ok(Vec::new());
    }
    if cols.contains("expected_status") {
        let items = crate::health::list(db, Some(project_id))?;
        Ok(items
            .into_iter()
            .map(|h| HealthBackup {
                label: h.label,
                url: h.url,
                expected_status: h.expected_status,
            })
            .collect())
    } else {
        let mut stmt = db
            .prepare("SELECT label, url FROM healthchecks WHERE project_id = ?1 ORDER BY id")
            .map_err(err)?;
        let rows = stmt
            .query_map([project_id], |r| {
                Ok(HealthBackup {
                    label: r.get(0)?,
                    url: r.get(1)?,
                    expected_status: 200,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }
}

fn export_http_requests(db: &Connection, project_id: i64) -> Result<Vec<HttpBackup>, String> {
    let cols = table_columns(db, "http_requests")?;
    if cols.is_empty() {
        return Ok(Vec::new());
    }
    let name_col = if cols.contains("name") {
        "name"
    } else if cols.contains("label") {
        "label"
    } else {
        "''"
    };
    let method_col = if cols.contains("method") { "method" } else { "'GET'" };
    let url_col = if cols.contains("url") { "url" } else { "''" };
    let headers_col = if cols.contains("headers") { "headers" } else { "'[]'" };
    let body_col = if cols.contains("body") { "body" } else { "''" };
    let time_col = if cols.contains("updated_at") {
        "updated_at"
    } else if cols.contains("created_at") {
        "created_at"
    } else {
        "0"
    };
    let order_col = if cols.contains("id") { "id" } else { "rowid" };
    let sql = format!(
        "SELECT {name_col}, {method_col}, {url_col}, {headers_col}, {body_col}, {time_col} \
         FROM http_requests WHERE project_id = ?1 ORDER BY {order_col}"
    );
    let mut stmt = db.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map([project_id], |r| {
            Ok(HttpBackup {
                name: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                method: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                url: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                headers: parse_headers_value(r.get::<_, Option<String>>(3)?),
                body: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                updated_at: r.get::<_, Option<i64>>(5)?.unwrap_or(0),
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn export_db_queries(db: &Connection, project_id: i64) -> Result<Vec<QueryBackup>, String> {
    let cols = table_columns(db, "db_queries")?;
    if cols.is_empty() {
        return Ok(Vec::new());
    }
    let fav_col = if cols.contains("favorite") { "favorite" } else { "0" };
    let created_col = if cols.contains("created_at") { "created_at" } else { "0" };
    let order_col = if cols.contains("id") { "id" } else { "rowid" };
    let sql = format!(
        "SELECT name, sql, {fav_col}, {created_col} \
         FROM db_queries WHERE project_id = ?1 ORDER BY {order_col}"
    );
    let mut stmt = db.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map([project_id], |r| {
            Ok(QueryBackup {
                name: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                sql: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                favorite: r.get::<_, Option<i64>>(2)?.unwrap_or(0) != 0,
                created_at: r.get::<_, Option<i64>>(3)?.unwrap_or(0),
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn export_profiles(db: &Connection, id_to_path: &HashMap<i64, String>) -> Result<Vec<ProfileBackup>, String> {
    let cols = table_columns(db, "profiles")?;
    if cols.is_empty() {
        return Ok(Vec::new());
    }
    let raw_profiles = if cols.contains("scripts") && cols.contains("wait_health") {
        crate::profiles::list(db)?
    } else if cols.contains("scripts") {
        let mut stmt = db
            .prepare("SELECT id, name, projects, scripts FROM profiles ORDER BY name COLLATE NOCASE")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(crate::profiles::Profile {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    projects: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
                    scripts: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
                    wait_health: false,
                    boot_timeout_secs: 45,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    } else {
        let mut stmt = db
            .prepare("SELECT id, name, projects FROM profiles ORDER BY name COLLATE NOCASE")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(crate::profiles::Profile {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    projects: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
                    scripts: Vec::new(),
                    wait_health: false,
                    boot_timeout_secs: 45,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };

    let mut out = Vec::new();
    for p in raw_profiles {
        let mut seen = HashSet::new();
        let mut project_paths = Vec::new();
        for pid in p.projects {
            if let Some(path) = id_to_path.get(&pid) {
                if seen.insert(path.clone()) {
                    project_paths.push(path.clone());
                }
            }
        }
        if project_paths.is_empty() {
            continue;
        }
        let scripts = p
            .scripts
            .into_iter()
            .filter_map(|s| {
                let project_path = id_to_path.get(&s.project_id)?.clone();
                Some(ProfileScriptBackup {
                    project_path,
                    label: s.label,
                    command: s.command,
                    shell: s.shell,
                    service: s.service,
                })
            })
            .collect();
        out.push(ProfileBackup {
            name: p.name,
            project_paths,
            scripts,
            wait_health: p.wait_health,
            boot_timeout_secs: p.boot_timeout_secs,
        });
    }
    Ok(out)
}

fn export_workspaces(db: &Connection) -> Result<Vec<crate::db::Workspace>, String> {
    let cols = table_columns(db, "workspaces")?;
    if cols.is_empty() {
        return Ok(Vec::new());
    }
    crate::db::list_workspaces(db)
}

fn export_skills(db: &Connection) -> Result<Vec<SkillBackup>, String> {
    let cols = table_columns(db, "ai_skills")?;
    if cols.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = db
        .prepare("SELECT name, description, content, kind FROM ai_skills WHERE project_id IS NULL ORDER BY kind, name COLLATE NOCASE")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(SkillBackup {
                name: r.get(0)?,
                description: r.get(1)?,
                prompt: r.get(2)?,
                kind: r.get(3)?,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn export_snippets(db: &Connection, id_to_path: &HashMap<i64, String>) -> Result<Vec<SnippetBackup>, String> {
    let cols = table_columns(db, "runbook_snippets")?;
    if cols.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = db
        .prepare("SELECT project_id, title, category, command, target FROM runbook_snippets ORDER BY title COLLATE NOCASE")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| {
            let pid: Option<i64> = r.get(0)?;
            Ok((
                pid,
                SnippetBackup {
                    title: r.get(1)?,
                    category: r.get(2)?,
                    command: r.get(3)?,
                    target: r.get(4)?,
                    project_path: None,
                },
            ))
        })
        .map_err(err)?;
    let mut out = Vec::new();
    for item in rows {
        let (pid, mut s) = item.map_err(err)?;
        if let Some(pid) = pid {
            let Some(path) = id_to_path.get(&pid) else { continue };
            s.project_path = Some(path.clone());
        }
        out.push(s);
    }
    Ok(out)
}

fn export_playbooks(db: &Connection, id_to_path: &HashMap<i64, String>) -> Result<Vec<PlaybookBackup>, String> {
    let cols = table_columns(db, "ai_playbooks")?;
    if cols.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = db
        .prepare("SELECT project_id, enabled, run_tests, custom_command FROM ai_playbooks ORDER BY project_id")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)? != 0,
                r.get::<_, i64>(2)? != 0,
                r.get::<_, String>(3)?,
            ))
        })
        .map_err(err)?;
    let mut out = Vec::new();
    for item in rows {
        let (pid, enabled, run_tests, custom_command) = item.map_err(err)?;
        let Some(project_path) = id_to_path.get(&pid).cloned() else {
            continue;
        };
        out.push(PlaybookBackup {
            project_path,
            enabled,
            run_tests,
            custom_command,
        });
    }
    Ok(out)
}

fn export_ai_settings(db: &Connection) -> Result<Option<serde_json::Value>, String> {
    let cols = table_columns(db, "settings")?;
    if cols.is_empty() {
        return Ok(None);
    }
    let text: Option<String> = db
        .query_row("SELECT value FROM settings WHERE key = 'ai'", [], |r| r.get(0))
        .optional()
        .map_err(err)?;
    let Some(raw) = text else {
        return Ok(None);
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Ok(None);
    };
    if !val.is_object() {
        return Ok(None);
    }
    Ok(Some(strip_secret_keys(val)))
}

/// Exporta toda a configuração do banco para JSON portátil (sem tokens/segredos).
pub fn export_from_db(db: &Connection, now: i64) -> Result<String, String> {
    let raw_projects = list_projects_raw(db)?;
    let has_locked = !table_columns(db, "locked_branches")?.is_empty();
    let has_dismissed = !table_columns(db, "dismissed_env")?.is_empty();

    let mut id_to_path = HashMap::with_capacity(raw_projects.len());
    let mut projects = Vec::with_capacity(raw_projects.len());

    for (id, name, path, overrides, workspace) in raw_projects {
        id_to_path.insert(id, path.clone());
        let port_labels = export_port_labels(db, id)?;
        let locked_branches = if has_locked {
            crate::db::locked_branches(db, id)?
        } else {
            Vec::new()
        };
        let mut dismissed_env: Vec<String> = if has_dismissed {
            crate::db::dismissed_env(db, id)?.into_iter().collect()
        } else {
            Vec::new()
        };
        dismissed_env.sort();
        let commands = export_commands(db, id)?;
        let healthchecks = export_healthchecks(db, id)?;
        let http_requests = export_http_requests(db, id)?;
        let db_queries = export_db_queries(db, id)?;

        projects.push(ProjectBackup {
            name,
            path,
            workspace,
            overrides,
            port_labels,
            locked_branches,
            dismissed_env,
            commands,
            healthchecks,
            http_requests,
            db_queries,
        });
    }

    let profiles = export_profiles(db, &id_to_path)?;
    let ai_settings = export_ai_settings(db)?;
    let workspaces = export_workspaces(db)?;
    let ai_skills = export_skills(db)?;
    let snippets = export_snippets(db, &id_to_path)?;
    let playbooks = export_playbooks(db, &id_to_path)?;

    let backup = ConfigBackup {
        version: 1,
        exported_at: now,
        projects,
        profiles,
        ai_settings,
        workspaces,
        ai_skills,
        snippets,
        playbooks,
    };
    serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())
}

fn merge_overrides(db: &Connection, project_id: i64, incoming: &Overrides) -> Result<(), String> {
    if incoming.is_empty() {
        return Ok(());
    }
    let cols = table_columns(db, "projects")?;
    if !cols.contains("port_overrides") {
        return Ok(());
    }
    let mut merged = crate::db::get(db, project_id)?.overrides;
    let mut changed = false;
    for (service, ports) in incoming {
        let service = service.trim();
        if service.is_empty() || service.starts_with('-') {
            continue;
        }
        let target = merged.entry(service.to_string()).or_default();
        for (&orig, &mapped) in ports {
            if let std::collections::btree_map::Entry::Vacant(slot) = target.entry(orig) {
                slot.insert(mapped);
                changed = true;
            }
        }
    }
    if changed {
        crate::db::set_overrides(db, project_id, &merged)?;
    }
    Ok(())
}

fn import_port_labels(db: &Connection, project_id: i64, items: &[PortLabel]) -> Result<(), String> {
    if items.is_empty() {
        return Ok(());
    }
    let cols = table_columns(db, "port_labels")?;
    if cols.is_empty() {
        return Ok(());
    }
    let mut existing_ports: HashSet<u16> = export_port_labels(db, project_id)?
        .into_iter()
        .map(|l| l.port)
        .collect();
    for pl in items {
        if pl.port == 0 || (pl.label.trim().is_empty() && pl.path.trim().is_empty()) {
            continue;
        }
        if !existing_ports.insert(pl.port) {
            continue;
        }
        if cols.contains("path") {
            crate::db::set_port_label(db, project_id, pl.port, &pl.label, &pl.path)?;
        } else {
            let label = pl.label.trim();
            let final_label = if label.is_empty() { format!(":{}", pl.port) } else { label.to_string() };
            db.execute(
                "INSERT OR IGNORE INTO port_labels (project_id, port, label) VALUES (?1, ?2, ?3)",
                params![project_id, pl.port as i64, final_label],
            )
            .map_err(err)?;
        }
    }
    Ok(())
}

fn import_locked_branches(db: &Connection, project_id: i64, branches: &[String]) -> Result<(), String> {
    if branches.is_empty() || table_columns(db, "locked_branches")?.is_empty() {
        return Ok(());
    }
    let mut existing: HashSet<String> = crate::db::locked_branches(db, project_id)?.into_iter().collect();
    for branch in branches {
        let name = branch.trim();
        if name.is_empty() {
            continue;
        }
        if name.starts_with('-') || name.chars().any(char::is_control) {
            return Err(tr!("Branch bloqueada inválida no backup: {name}", "Invalid locked branch in the backup: {name}"));
        }
        if existing.insert(name.to_string()) {
            crate::db::set_branch_lock(db, project_id, name, true)?;
        }
    }
    Ok(())
}

fn import_dismissed_env(db: &Connection, project_id: i64, paths: &[String]) -> Result<(), String> {
    if paths.is_empty() || table_columns(db, "dismissed_env")?.is_empty() {
        return Ok(());
    }
    let mut existing = crate::db::dismissed_env(db, project_id)?;
    for raw in paths {
        let p = raw.trim();
        if p.is_empty() {
            continue;
        }
        if has_parent_dir(p) {
            return Err(tr!("Caminho de .env inválido no backup: {p}", "Invalid .env path in the backup: {p}"));
        }
        if existing.insert(p.to_string()) {
            crate::db::set_env_dismissed(db, project_id, p, true)?;
        }
    }
    Ok(())
}

fn normalize_command_fields(
    raw_label: &str,
    raw_command: &str,
    raw_shell: &str,
    raw_service: Option<&str>,
) -> Result<(String, String, String, Option<String>), String> {
    let command = raw_command.trim();
    if command.is_empty() {
        return Err(ts!("Comando vazio no backup", "Empty command in the backup").into());
    }
    let label = raw_label.trim();
    let label = if label.is_empty() { command } else { label };
    let shell = raw_shell.trim();
    let shell = if shell.is_empty() { "default" } else { shell };
    if !matches!(shell, "default" | "wsl" | "container") {
        return Err(tr!("Shell inválido no backup: {shell}", "Invalid shell in the backup: {shell}"));
    }
    let service = raw_service
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref svc) = service {
        if svc.starts_with('-') || svc.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(tr!("Serviço inválido no backup: {svc}", "Invalid service in the backup: {svc}"));
        }
    }
    if shell == "container" && service.is_none() {
        return Err(ts!("Serviço do container ausente para script em container no backup", "Missing container service for a script that runs in a container, in the backup").into());
    }
    Ok((label.to_string(), command.to_string(), shell.to_string(), service))
}

fn import_commands(db: &Connection, project_id: i64, items: &[CommandBackup]) -> Result<usize, String> {
    if items.is_empty() {
        return Ok(0);
    }
    let cols = table_columns(db, "commands")?;
    if cols.is_empty() {
        return Ok(0);
    }
    let mut existing = export_commands(db, project_id)?;
    let mut added = 0usize;
    for cmd in items {
        let (label, command, shell, service) =
            normalize_command_fields(&cmd.label, &cmd.command, &cmd.shell, cmd.service.as_deref())?;
        if existing.iter().any(|c| {
            c.label == label && c.command == command && c.shell == shell && c.service == service
        }) {
            continue;
        }
        if cols.contains("service") {
            crate::db::add_command(db, project_id, &label, &command, &shell, service.as_deref())?;
        } else {
            db.execute(
                "INSERT INTO commands (project_id, label, command, shell) VALUES (?1, ?2, ?3, ?4)",
                params![project_id, label, command, shell],
            )
            .map_err(err)?;
        }
        existing.push(CommandBackup { label, command, shell, service });
        added += 1;
    }
    Ok(added)
}

fn import_healthchecks(db: &Connection, project_id: i64, items: &[HealthBackup]) -> Result<usize, String> {
    if items.is_empty() {
        return Ok(0);
    }
    let cols = table_columns(db, "healthchecks")?;
    if cols.is_empty() {
        return Ok(0);
    }
    let mut existing = export_healthchecks(db, project_id)?;
    let mut added = 0usize;
    for hc in items {
        let url = crate::health::valid_url(&hc.url)?;
        if !(100..=599).contains(&hc.expected_status) {
            return Err(tr!("Status esperado inválido no healthcheck: {}", "Invalid expected status in the healthcheck: {}", hc.expected_status));
        }
        let label = if hc.label.trim().is_empty() {
            url.clone()
        } else {
            hc.label.trim().to_string()
        };
        if existing
            .iter()
            .any(|h| h.label == label && h.url == url && h.expected_status == hc.expected_status)
        {
            continue;
        }
        if cols.contains("expected_status") {
            crate::health::save(db, None, project_id, &label, &url, hc.expected_status)?;
        } else {
            db.execute(
                "INSERT INTO healthchecks (project_id, label, url) VALUES (?1, ?2, ?3)",
                params![project_id, label, url],
            )
            .map_err(err)?;
        }
        existing.push(HealthBackup {
            label,
            url,
            expected_status: hc.expected_status,
        });
        added += 1;
    }
    Ok(added)
}

fn import_http_requests(
    db: &Connection,
    project_id: i64,
    items: &[HttpBackup],
    now: i64,
) -> Result<usize, String> {
    if items.is_empty() {
        return Ok(0);
    }
    let cols = table_columns(db, "http_requests")?;
    if cols.is_empty() || !cols.contains("project_id") || !cols.contains("method") || !cols.contains("url") {
        return Ok(0);
    }
    let name_col = if cols.contains("name") {
        Some("name")
    } else if cols.contains("label") {
        Some("label")
    } else {
        None
    };

    let select_name = name_col.unwrap_or("''");
    let select_sql = format!("SELECT {select_name}, method, url FROM http_requests WHERE project_id = ?1");
    let mut stmt = db.prepare(&select_sql).map_err(err)?;
    let mut existing: Vec<(String, String, String)> = stmt
        .query_map([project_id], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                r.get::<_, Option<String>>(1)?.unwrap_or_default().to_ascii_uppercase(),
                r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            ))
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;

    let mut added = 0usize;
    for req in items {
        let method = valid_http_method(&req.method)?;
        let url = crate::health::valid_url(&req.url)?;
        let name = if req.name.trim().is_empty() {
            format!("{method} {url}")
        } else {
            req.name.trim().to_string()
        };
        if existing.iter().any(|(n, m, u)| n == &name && m == &method && u == &url) {
            continue;
        }
        let timestamp = if req.updated_at > 0 { req.updated_at } else { now };
        let mut insert_cols = vec!["project_id", "method", "url"];
        let mut values: Vec<SqlValue> = vec![
            project_id.into(),
            method.clone().into(),
            url.clone().into(),
        ];
        if let Some(nc) = name_col {
            insert_cols.push(nc);
            values.push(name.clone().into());
        }
        if cols.contains("headers") {
            insert_cols.push("headers");
            values.push(serialize_headers_value(&req.headers).into());
        }
        if cols.contains("body") {
            insert_cols.push("body");
            values.push(req.body.clone().into());
        }
        if cols.contains("updated_at") {
            insert_cols.push("updated_at");
            values.push(timestamp.into());
        }
        if cols.contains("created_at") {
            insert_cols.push("created_at");
            values.push(timestamp.into());
        }
        let placeholders: Vec<String> = (1..=insert_cols.len()).map(|i| format!("?{i}")).collect();
        let insert_sql = format!(
            "INSERT INTO http_requests ({}) VALUES ({})",
            insert_cols.join(", "),
            placeholders.join(", ")
        );
        db.execute(&insert_sql, params_from_iter(values)).map_err(err)?;
        existing.push((name, method, url));
        added += 1;
    }
    Ok(added)
}

fn import_db_queries(
    db: &Connection,
    project_id: i64,
    items: &[QueryBackup],
    now: i64,
) -> Result<usize, String> {
    if items.is_empty() {
        return Ok(0);
    }
    let cols = table_columns(db, "db_queries")?;
    if cols.is_empty() || !cols.contains("project_id") || !cols.contains("name") || !cols.contains("sql") {
        return Ok(0);
    }
    let mut existing: Vec<(String, String)> = export_db_queries(db, project_id)?
        .into_iter()
        .map(|q| (q.name, q.sql))
        .collect();

    let mut added = 0usize;
    for q in items {
        let name = q.name.trim();
        if name.is_empty() {
            return Err(ts!("Nome de consulta SQL vazio no backup", "Empty SQL query name in the backup").into());
        }
        if q.sql.trim().is_empty() {
            return Err(ts!("SQL vazio em consulta salva no backup", "Empty SQL in a saved query in the backup").into());
        }
        if existing.iter().any(|(n, s)| n == name && s.trim() == q.sql.trim()) {
            continue;
        }
        let created_at = if q.created_at > 0 { q.created_at } else { now };
        let mut insert_cols = vec!["project_id", "name", "sql"];
        let mut values: Vec<SqlValue> = vec![
            project_id.into(),
            name.to_string().into(),
            q.sql.clone().into(),
        ];
        if cols.contains("favorite") {
            insert_cols.push("favorite");
            values.push((if q.favorite { 1i64 } else { 0i64 }).into());
        }
        if cols.contains("created_at") {
            insert_cols.push("created_at");
            values.push(created_at.into());
        }
        let placeholders: Vec<String> = (1..=insert_cols.len()).map(|i| format!("?{i}")).collect();
        let insert_sql = format!(
            "INSERT INTO db_queries ({}) VALUES ({})",
            insert_cols.join(", "),
            placeholders.join(", ")
        );
        db.execute(&insert_sql, params_from_iter(values)).map_err(err)?;
        existing.push((name.to_string(), q.sql.clone()));
        added += 1;
    }
    Ok(added)
}

fn import_profiles(
    db: &Connection,
    profiles: &[ProfileBackup],
    path_to_id: &HashMap<String, i64>,
) -> Result<usize, String> {
    if profiles.is_empty() {
        return Ok(0);
    }
    let cols = table_columns(db, "profiles")?;
    if cols.is_empty() {
        return Ok(0);
    }
    let has_scripts = cols.contains("scripts");
    let has_wait_health = cols.contains("wait_health");
    let mut existing = if has_scripts && has_wait_health {
        crate::profiles::list(db)?
    } else if has_scripts {
        let mut stmt = db
            .prepare("SELECT id, name, projects, scripts FROM profiles ORDER BY name COLLATE NOCASE")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(crate::profiles::Profile {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    projects: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
                    scripts: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
                    wait_health: false,
                    boot_timeout_secs: 45,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    } else {
        let mut stmt = db
            .prepare("SELECT id, name, projects FROM profiles ORDER BY name COLLATE NOCASE")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(crate::profiles::Profile {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    projects: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
                    scripts: Vec::new(),
                    wait_health: false,
                    boot_timeout_secs: 45,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };

    let mut saved = 0usize;
    for p in profiles {
        let name = p.name.trim();
        if name.is_empty() {
            return Err(ts!("Nome de perfil vazio no backup", "Empty profile name in the backup").into());
        }
        let mut project_ids = Vec::new();
        let mut seen_ids = HashSet::new();
        for raw_path in &p.project_paths {
            let path = valid_project_path(raw_path)?;
            if let Some(&pid) = path_to_id.get(&path) {
                if seen_ids.insert(pid) {
                    project_ids.push(pid);
                }
            }
        }
        if project_ids.is_empty() {
            continue;
        }

        let mut scripts = Vec::new();
        for s in &p.scripts {
            let path = valid_project_path(&s.project_path)?;
            let Some(&pid) = path_to_id.get(&path) else {
                continue;
            };
            if !seen_ids.contains(&pid) {
                continue;
            }
            let (label, command, shell, service) =
                normalize_command_fields(&s.label, &s.command, &s.shell, s.service.as_deref())?;
            let script = ProfileScript {
                project_id: pid,
                label,
                command,
                shell,
                service,
            };
            if !scripts.contains(&script) {
                scripts.push(script);
            }
        }

        if let Some(found) = existing.iter_mut().find(|e| e.name.eq_ignore_ascii_case(name)) {
            let mut merged_projects = found.projects.clone();
            for pid in project_ids {
                if !merged_projects.contains(&pid) {
                    merged_projects.push(pid);
                }
            }
            let mut merged_scripts = found.scripts.clone();
            for script in scripts {
                if !merged_scripts.contains(&script) {
                    merged_scripts.push(script);
                }
            }
            let timeout = p.boot_timeout_secs.clamp(5, 300);
            let meta_changed = has_wait_health && (p.wait_health != found.wait_health || timeout != found.boot_timeout_secs);
            if merged_projects != found.projects || (has_scripts && merged_scripts != found.scripts) || meta_changed {
                if has_wait_health {
                    crate::profiles::save_stack(
                        db,
                        Some(found.id),
                        &found.name,
                        &merged_projects,
                        &merged_scripts,
                        p.wait_health || found.wait_health,
                        if p.wait_health { timeout } else { found.boot_timeout_secs },
                    )?;
                } else if has_scripts {
                    crate::profiles::save(db, Some(found.id), &found.name, &merged_projects, &merged_scripts)?;
                } else {
                    let projects_json = serde_json::to_string(&merged_projects).map_err(|e| e.to_string())?;
                    db.execute(
                        "UPDATE profiles SET projects = ?2 WHERE id = ?1",
                        params![found.id, projects_json],
                    )
                    .map_err(err)?;
                }
                found.projects = merged_projects;
                found.scripts = merged_scripts;
                if p.wait_health {
                    found.wait_health = true;
                    found.boot_timeout_secs = timeout;
                }
                saved += 1;
            }
        } else {
            let timeout = p.boot_timeout_secs.clamp(5, 300);
            if has_wait_health {
                crate::profiles::save_stack(db, None, name, &project_ids, &scripts, p.wait_health, timeout)?;
            } else if has_scripts {
                crate::profiles::save(db, None, name, &project_ids, &scripts)?;
            } else {
                let projects_json = serde_json::to_string(&project_ids).map_err(|e| e.to_string())?;
                db.execute(
                    "INSERT INTO profiles (name, projects) VALUES (?1, ?2)",
                    params![name, projects_json],
                )
                .map_err(err)?;
            }
            existing.push(crate::profiles::Profile {
                id: db.last_insert_rowid(),
                name: name.to_string(),
                projects: project_ids,
                scripts,
                wait_health: p.wait_health,
                boot_timeout_secs: timeout,
            });
            saved += 1;
        }
    }
    Ok(saved)
}

fn import_workspaces(db: &Connection, workspaces: &[crate::db::Workspace]) -> Result<(), String> {
    if workspaces.is_empty() || table_columns(db, "workspaces")?.is_empty() {
        return Ok(());
    }
    for ws in workspaces {
        if !ws.name.trim().is_empty() {
            crate::db::save_workspace(db, &ws.name, &ws.color)?;
        }
    }
    Ok(())
}

fn import_skills(db: &Connection, skills: &[SkillBackup], now: i64) -> Result<(), String> {
    if skills.is_empty() || table_columns(db, "ai_skills")?.is_empty() {
        return Ok(());
    }
    let mut existing: HashSet<(String, String)> = {
        let mut stmt = db
            .prepare("SELECT name, kind FROM ai_skills WHERE project_id IS NULL")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (idx, s) in skills.iter().enumerate() {
        let name = s.name.trim();
        let kind = if s.kind.trim().is_empty() { "custom" } else { s.kind.trim() };
        if name.is_empty() || s.prompt.trim().is_empty() {
            continue;
        }
        if !existing.insert((name.to_string(), kind.to_string())) {
            continue;
        }
        let slug: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let id = format!("import-skill-{now}-{idx}");
        db.execute(
            "INSERT INTO ai_skills (id, project_id, name, slug, kind, description, content, updated_at)
             VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, name, slug, kind, s.description, s.prompt, now],
        )
        .map_err(err)?;
    }
    Ok(())
}

fn import_snippets(
    db: &Connection,
    snippets: &[SnippetBackup],
    path_to_id: &HashMap<String, i64>,
    now: i64,
) -> Result<(), String> {
    if snippets.is_empty() || table_columns(db, "runbook_snippets")?.is_empty() {
        return Ok(());
    }
    let mut existing: HashSet<(Option<i64>, String, String)> = {
        let mut stmt = db
            .prepare("SELECT project_id, title, command FROM runbook_snippets")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (idx, s) in snippets.iter().enumerate() {
        let title = s.title.trim();
        let command = s.command.trim();
        if title.is_empty() || command.is_empty() {
            continue;
        }
        let pid = match s.project_path.as_deref() {
            Some(raw) => {
                let path = valid_project_path(raw)?;
                let Some(&id) = path_to_id.get(&path) else { continue };
                Some(id)
            }
            None => None,
        };
        if !existing.insert((pid, title.to_string(), command.to_string())) {
            continue;
        }
        let category = if s.category.trim().is_empty() { "geral" } else { s.category.trim() };
        let target = if s.target.trim().is_empty() { "terminal" } else { s.target.trim() };
        let id = format!("import-snippet-{now}-{idx}");
        db.execute(
            "INSERT INTO runbook_snippets (id, project_id, title, category, description, command, target, service, favorite, updated_at)
             VALUES (?1, ?2, ?3, ?4, '', ?5, ?6, NULL, 0, ?7)",
            params![id, pid, title, category, command, target, now],
        )
        .map_err(err)?;
    }
    Ok(())
}

fn import_playbooks(
    db: &Connection,
    playbooks: &[PlaybookBackup],
    path_to_id: &HashMap<String, i64>,
    now: i64,
) -> Result<(), String> {
    if playbooks.is_empty() || table_columns(db, "ai_playbooks")?.is_empty() {
        return Ok(());
    }
    for pb in playbooks {
        let path = valid_project_path(&pb.project_path)?;
        let Some(&pid) = path_to_id.get(&path) else {
            continue;
        };
        db.execute(
            "INSERT OR IGNORE INTO ai_playbooks (project_id, enabled, run_tests, custom_command, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![pid, i64::from(pb.enabled), i64::from(pb.run_tests), pb.custom_command, now],
        )
        .map_err(err)?;
    }
    Ok(())
}

fn import_ai_settings(db: &Connection, ai_settings: Option<&serde_json::Value>) -> Result<bool, String> {
    let Some(raw) = ai_settings else {
        return Ok(false);
    };
    if !raw.is_object() {
        return Err(ts!("Configuração de IA inválida no backup", "Invalid AI configuration in the backup").into());
    }
    let cols = table_columns(db, "settings")?;
    if cols.is_empty() {
        return Ok(false);
    }
    let cleaned = strip_secret_keys(raw.clone());
    let current = export_ai_settings(db)?;
    if current.as_ref() == Some(&cleaned) {
        return Ok(false);
    }
    let text = serde_json::to_string(&cleaned).map_err(|e| e.to_string())?;
    db.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('ai', ?1)", [text])
        .map_err(err)?;
    Ok(true)
}

/// Importa um JSON de configuração para o banco de forma transacional e idempotente.
pub fn import_into_db(db: &Connection, json: &str, now: i64) -> Result<ImportSummary, String> {
    let backup: ConfigBackup =
        serde_json::from_str(json).map_err(|e| tr!("Arquivo de configuração inválido: {e}", "Invalid configuration file: {e}"))?;
    if backup.version != 1 {
        return Err(tr!("Versão de backup não suportada: {}", "Unsupported backup version: {}", backup.version));
    }

    in_savepoint(db, || {
        let mut summary = ImportSummary::default();
        import_workspaces(db, &backup.workspaces)?;
        let proj_cols = table_columns(db, "projects")?;
        let mut path_to_id: HashMap<String, i64> = list_projects_raw(db)?
            .into_iter()
            .map(|(id, _, path, _, _)| (path, id))
            .collect();

        for proj in &backup.projects {
            let name = proj.name.trim();
            if name.is_empty() {
                return Err(ts!("Nome de projeto vazio no backup", "Empty project name in the backup").into());
            }
            let path = valid_project_path(&proj.path)?;
            let project_id = if let Some(&existing_id) = path_to_id.get(&path) {
                summary.projects_matched += 1;
                merge_overrides(db, existing_id, &proj.overrides)?;
                existing_id
            } else {
                let id = crate::db::add(db, name, &path)?;
                summary.projects_added += 1;
                if !proj.overrides.is_empty() && proj_cols.contains("port_overrides") {
                    crate::db::set_overrides(db, id, &proj.overrides)?;
                }
                if !proj.workspace.trim().is_empty() && proj_cols.contains("workspace") {
                    let _ = crate::db::set_project_workspace(db, id, &proj.workspace);
                }
                path_to_id.insert(path.clone(), id);
                id
            };

            import_port_labels(db, project_id, &proj.port_labels)?;
            import_locked_branches(db, project_id, &proj.locked_branches)?;
            import_dismissed_env(db, project_id, &proj.dismissed_env)?;
            summary.commands_added += import_commands(db, project_id, &proj.commands)?;
            summary.healthchecks_added += import_healthchecks(db, project_id, &proj.healthchecks)?;
            summary.http_requests_added += import_http_requests(db, project_id, &proj.http_requests, now)?;
            summary.queries_added += import_db_queries(db, project_id, &proj.db_queries, now)?;
        }

        summary.profiles_saved = import_profiles(db, &backup.profiles, &path_to_id)?;
        summary.ai_settings_restored = import_ai_settings(db, backup.ai_settings.as_ref())?;
        import_skills(db, &backup.ai_skills, now)?;
        import_snippets(db, &backup.snippets, &path_to_id, now)?;
        import_playbooks(db, &backup.playbooks, &path_to_id, now)?;
        Ok(summary)
    })
}

const SYNC_FILENAME: &str = "sheepdesk-config.json";

fn read_sync_meta(db: &Connection, has_github_token: bool) -> SyncStatus {
    let get = |k: &str| -> Option<String> {
        db.query_row("SELECT value FROM settings WHERE key = ?1", [k], |r| r.get::<_, String>(0))
            .optional()
            .ok()
            .flatten()
            .filter(|s| !s.trim().is_empty())
    };
    let last_sync_at = get("sync_last_at").and_then(|s| s.parse::<i64>().ok());
    SyncStatus {
        gist_id: get("sync_gist_id"),
        gist_url: get("sync_gist_url"),
        last_sync_at,
        has_github_token,
    }
}

fn save_sync_meta(db: &Connection, gist_id: &str, gist_url: &str, synced_at: i64) -> Result<(), String> {
    for (k, v) in [
        ("sync_gist_id", gist_id.to_string()),
        ("sync_gist_url", gist_url.to_string()),
        ("sync_last_at", synced_at.to_string()),
    ] {
        db.execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)", params![k, v])
            .map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn config_sync_status(app: State<'_, App>) -> Result<SyncStatus, String> {
    blocking(app, move |a| {
        let has_token = a.github(None).is_ok_and(|(_, src)| src != "anonimo");
        let db = a.db.lock().unwrap();
        Ok(read_sync_meta(&db, has_token))
    })
    .await
}

#[tauri::command]
pub async fn config_sync_push(app: State<'_, App>, gist_id: Option<String>) -> Result<SyncStatus, String> {
    blocking(app, move |a| {
        let (gh, src) = a.github(None)?;
        if src == "anonimo" {
            return Err(ts!("Conecte sua conta GitHub (token ou gh CLI) em Configurações para usar o Sync via Gist.", "Connect your GitHub account (token or gh CLI) in Settings to use Sync via Gist.").into());
        }
        let ts = crate::now();
        let json = {
            let db = a.db.lock().unwrap();
            export_from_db(&db, ts)?
        };
        let existing_id = gist_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| read_sync_meta(&a.db.lock().unwrap(), true).gist_id);
        let desc = ts!("SheepDesk — Backup de configurações (sem segredos)", "SheepDesk — Settings backup (no secrets)");
        let info = match existing_id {
            Some(id) => gh.update_gist(&id, desc, SYNC_FILENAME, &json)?,
            None => gh.create_secret_gist(desc, SYNC_FILENAME, &json)?,
        };
        let db = a.db.lock().unwrap();
        save_sync_meta(&db, &info.id, &info.url, ts)?;
        Ok(read_sync_meta(&db, true))
    })
    .await
}

#[tauri::command]
pub async fn config_sync_pull(app: State<'_, App>, gist_id: String) -> Result<ImportSummary, String> {
    blocking(app, move |a| {
        let (gh, src) = a.github(None)?;
        if src == "anonimo" {
            return Err(ts!("Conecte sua conta GitHub (token ou gh CLI) em Configurações para usar o Sync via Gist.", "Connect your GitHub account (token or gh CLI) in Settings to use Sync via Gist.").into());
        }
        let fetched = gh.get_gist(&gist_id, SYNC_FILENAME)?;
        let ts = crate::now();
        let db = a.db.lock().unwrap();
        let summary = import_into_db(&db, &fetched.content, ts)?;
        save_sync_meta(&db, &fetched.info.id, &fetched.info.url, ts)?;
        Ok(summary)
    })
    .await
}

#[tauri::command]
pub async fn export_config(app: State<'_, App>) -> Result<String, String> {
    blocking(app, move |a| export_from_db(&a.db.lock().unwrap(), crate::now())).await
}

#[tauri::command]
pub async fn import_config(app: State<'_, App>, json: String) -> Result<ImportSummary, String> {
    blocking(app, move |a| import_into_db(&a.db.lock().unwrap(), &json, crate::now())).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const HTTP_REQUESTS_SCHEMA: &str = "
        CREATE TABLE IF NOT EXISTS http_requests (
            id INTEGER PRIMARY KEY,
            project_id INTEGER NOT NULL,
            name TEXT NOT NULL,
            method TEXT NOT NULL,
            url TEXT NOT NULL,
            headers TEXT NOT NULL DEFAULT '[]',
            body TEXT NOT NULL DEFAULT '',
            updated_at INTEGER NOT NULL
        );";

    fn open_full_memory_db() -> Connection {
        let db = crate::db::open(Path::new(":memory:")).unwrap();
        db.execute_batch(HTTP_REQUESTS_SCHEMA).unwrap();
        db
    }

    #[test]
    fn round_trip_e_importacao_idempotente() {
        let src = open_full_memory_db();

        let p_api = crate::db::add(&src, "API", "/work/api").unwrap();
        let p_web = crate::db::add(&src, "Web", "/work/web").unwrap();

        let mut overrides = Overrides::new();
        overrides.entry("postgres".into()).or_default().insert(5432, 5439);
        crate::db::set_overrides(&src, p_api, &overrides).unwrap();
        crate::db::set_port_label(&src, p_api, 8000, "API", "docs").unwrap();
        crate::db::set_branch_lock(&src, p_api, "main", true).unwrap();
        crate::db::set_env_dismissed(&src, p_api, ".env", true).unwrap();
        crate::db::add_command(&src, p_api, "worker", "php artisan queue:work", "container", Some("app")).unwrap();
        crate::db::add_command(&src, p_web, "dev", "npm run dev", "default", None).unwrap();

        crate::health::save(&src, None, p_api, "Health", "http://localhost:8000/up", 200).unwrap();
        src.execute(
            "INSERT INTO http_requests (project_id, name, method, url, headers, body, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                p_api,
                "Listar usuários",
                "GET",
                "http://localhost:8000/api/users",
                r#"[{"key":"Accept","value":"application/json"}]"#,
                "",
                1_700_000_050i64,
            ],
        )
        .unwrap();
        src.execute(
            "INSERT INTO db_queries (project_id, name, sql, favorite, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![p_api, "Ativos", "SELECT id, email FROM users WHERE active = 1;", 1i64, 1_700_000_060i64],
        )
        .unwrap();

        crate::profiles::save(
            &src,
            None,
            "Stack Completa",
            &[p_api, p_web],
            &[
                ProfileScript {
                    project_id: p_api,
                    label: "queue".into(),
                    command: "php artisan queue:work".into(),
                    shell: "container".into(),
                    service: Some("app".into()),
                },
                ProfileScript {
                    project_id: p_web,
                    label: "dev".into(),
                    command: "npm run dev".into(),
                    shell: "default".into(),
                    service: None,
                },
            ],
        )
        .unwrap();

        src.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('ai', ?1)",
            [r#"{"review":{"provider":"claude-cli","model":"sonnet"},"compatible_url":"http://localhost:11434/v1","api_key":"nao-deve-ir"}"#],
        )
        .unwrap();

        let exported = export_from_db(&src, 1_700_000_100).unwrap();
        assert!(!exported.contains("nao-deve-ir"));

        let parsed: ConfigBackup = serde_json::from_str(&exported).unwrap();
        assert_eq!(parsed.version, 1);
        assert_eq!(parsed.exported_at, 1_700_000_100);
        assert_eq!(parsed.projects.len(), 2);
        assert_eq!(parsed.profiles.len(), 1);
        assert_eq!(parsed.profiles[0].project_paths, vec!["/work/api", "/work/web"]);
        assert_eq!(parsed.profiles[0].scripts[0].project_path, "/work/api");
        assert!(parsed.ai_settings.is_some());

        // Importa para um banco novo já com um projeto existente em ID diferente para validar remapeamento.
        let dst = open_full_memory_db();
        let existing_other = crate::db::add(&dst, "Outro", "/work/outro").unwrap();
        assert_eq!(existing_other, 1);

        let first = import_into_db(&dst, &exported, 1_700_000_200).unwrap();
        assert_eq!(
            first,
            ImportSummary {
                projects_added: 2,
                projects_matched: 0,
                profiles_saved: 1,
                commands_added: 2,
                healthchecks_added: 1,
                http_requests_added: 1,
                queries_added: 1,
                ai_settings_restored: true,
            }
        );

        let dst_projects = crate::db::list(&dst).unwrap();
        assert_eq!(dst_projects.len(), 3);
        let dst_api = dst_projects.iter().find(|p| p.path == "/work/api").unwrap();
        let dst_web = dst_projects.iter().find(|p| p.path == "/work/web").unwrap();
        assert_ne!(dst_api.id, p_api);
        assert_eq!(dst_api.overrides, overrides);
        assert_eq!(
            crate::db::port_labels(&dst, dst_api.id).unwrap(),
            vec![PortLabel {
                port: 8000,
                label: "API".into(),
                path: "/docs".into(),
            }]
        );
        assert_eq!(crate::db::locked_branches(&dst, dst_api.id).unwrap(), vec!["main".to_string()]);
        assert!(crate::db::dismissed_env(&dst, dst_api.id).unwrap().contains(".env"));
        assert_eq!(crate::db::commands(&dst, dst_api.id).unwrap().len(), 1);
        assert_eq!(crate::db::commands(&dst, dst_web.id).unwrap().len(), 1);
        assert_eq!(crate::health::list(&dst, Some(dst_api.id)).unwrap().len(), 1);

        let dst_profiles = crate::profiles::list(&dst).unwrap();
        assert_eq!(dst_profiles.len(), 1);
        assert_eq!(dst_profiles[0].projects, vec![dst_api.id, dst_web.id]);
        assert_eq!(dst_profiles[0].scripts[0].project_id, dst_api.id);
        assert_eq!(dst_profiles[0].scripts[1].project_id, dst_web.id);

        // Segunda importação do mesmo backup precisa ser 100% idempotente.
        let second = import_into_db(&dst, &exported, 1_700_000_300).unwrap();
        assert_eq!(
            second,
            ImportSummary {
                projects_added: 0,
                projects_matched: 2,
                profiles_saved: 0,
                commands_added: 0,
                healthchecks_added: 0,
                http_requests_added: 0,
                queries_added: 0,
                ai_settings_restored: false,
            }
        );

        let re_exported = export_from_db(&dst, 1_700_000_100).unwrap();
        let re_parsed: ConfigBackup = serde_json::from_str(&re_exported).unwrap();
        assert_eq!(re_parsed.profiles, parsed.profiles);
        assert_eq!(re_parsed.ai_settings, parsed.ai_settings);
    }

    #[test]
    fn valida_versao_seguranca_e_rollback_transacional() {
        let db = open_full_memory_db();

        let bad_version = serde_json::to_string(&ConfigBackup {
            version: 2,
            ..Default::default()
        })
        .unwrap();
        assert!(import_into_db(&db, &bad_version, 100).is_err());

        let missing_version = r#"{"projects":[]}"#;
        assert!(import_into_db(&db, missing_version, 100).is_err());

        // Se o segundo projeto tiver caminho inválido (`..`), o primeiro projeto também sofre rollback.
        let atomic_fail = serde_json::to_string(&ConfigBackup {
            version: 1,
            exported_at: 100,
            projects: vec![
                ProjectBackup {
                    name: "Valido".into(),
                    path: "/work/valido".into(),
                    ..Default::default()
                },
                ProjectBackup {
                    name: "Invalido".into(),
                    path: "/work/../evil".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        })
        .unwrap();
        assert!(import_into_db(&db, &atomic_fail, 100).is_err());
        assert!(crate::db::list(&db).unwrap().is_empty());

        let bad_ai = serde_json::to_string(&ConfigBackup {
            version: 1,
            exported_at: 100,
            ai_settings: Some(serde_json::json!(["nao-objeto"])),
            ..Default::default()
        })
        .unwrap();
        assert!(import_into_db(&db, &bad_ai, 100).is_err());
    }

    #[test]
    fn round_trip_workspaces_playbooks_e_stack_wait_health() {
        let src = open_full_memory_db();
        crate::db::save_workspace(&src, "Cliente X", "#ffaa00").unwrap();
        let pid = crate::db::add(&src, "StackApp", "/work/stackapp").unwrap();
        crate::db::set_project_workspace(&src, pid, "Cliente X").unwrap();
        crate::profiles::save_stack(&src, None, "Orquestrada", &[pid], &[], true, 90).unwrap();
        crate::ai_sessions::save_playbook_db(&src, pid, true, true, "npm run lint", 1000).unwrap();

        let json = export_from_db(&src, 1000).unwrap();
        let dst = open_full_memory_db();
        import_into_db(&dst, &json, 1001).unwrap();

        let ws = crate::db::list_workspaces(&dst).unwrap();
        assert!(ws.iter().any(|w| w.name == "Cliente X" && w.color == "#ffaa00"));
        let imported_proj = crate::db::list(&dst).unwrap().into_iter().next().unwrap();
        assert_eq!(imported_proj.workspace, "Cliente X");
        let prof = crate::profiles::list(&dst).unwrap().into_iter().next().unwrap();
        assert!(prof.wait_health);
        assert_eq!(prof.boot_timeout_secs, 90);
        let pb = crate::ai_sessions::get_playbook_db(&dst, imported_proj.id).unwrap();
        assert!(pb.enabled);
        assert_eq!(pb.custom_command, "npm run lint");
    }

    #[test]
    fn trata_banco_legado_sem_http_requests_e_colunas_opcionais() {
        let legacy = Connection::open_in_memory().unwrap();
        legacy
            .execute_batch(
                "CREATE TABLE projects (id INTEGER PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE);
                 CREATE TABLE commands (id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, label TEXT NOT NULL, command TEXT NOT NULL, shell TEXT NOT NULL);
                 CREATE TABLE port_labels (project_id INTEGER NOT NULL, port INTEGER NOT NULL, label TEXT NOT NULL, PRIMARY KEY (project_id, port));
                 CREATE TABLE profiles (id INTEGER PRIMARY KEY, name TEXT NOT NULL, projects TEXT NOT NULL DEFAULT '[]');
                 INSERT INTO projects (id, name, path) VALUES (1, 'Legado', '/work/legado');
                 INSERT INTO commands (project_id, label, command, shell) VALUES (1, 'dev', 'npm start', 'default');
                 INSERT INTO port_labels (project_id, port, label) VALUES (1, 3000, 'Web');
                 INSERT INTO profiles (name, projects) VALUES ('Padrao', '[1]');",
            )
            .unwrap();

        let json = export_from_db(&legacy, 500).unwrap();
        let backup: ConfigBackup = serde_json::from_str(&json).unwrap();
        assert_eq!(backup.projects.len(), 1);
        assert!(backup.projects[0].http_requests.is_empty());
        assert_eq!(backup.projects[0].commands.len(), 1);
        assert_eq!(backup.projects[0].commands[0].service, None);
        assert_eq!(backup.projects[0].port_labels[0].path, "");
        assert_eq!(backup.profiles.len(), 1);
        assert!(backup.ai_settings.is_none());

        // Importa de volta em outro banco legado sem `http_requests` nem colunas novas.
        let legacy_dst = Connection::open_in_memory().unwrap();
        legacy_dst
            .execute_batch(
                "CREATE TABLE projects (id INTEGER PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE);
                 CREATE TABLE commands (id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, label TEXT NOT NULL, command TEXT NOT NULL, shell TEXT NOT NULL);
                 CREATE TABLE port_labels (project_id INTEGER NOT NULL, port INTEGER NOT NULL, label TEXT NOT NULL, PRIMARY KEY (project_id, port));
                 CREATE TABLE profiles (id INTEGER PRIMARY KEY, name TEXT NOT NULL, projects TEXT NOT NULL DEFAULT '[]');",
            )
            .unwrap();

        let summary = import_into_db(&legacy_dst, &json, 600).unwrap();
        assert_eq!(summary.projects_added, 1);
        assert_eq!(summary.commands_added, 1);
        assert_eq!(summary.profiles_saved, 1);
        assert_eq!(summary.http_requests_added, 0);
    }
}
