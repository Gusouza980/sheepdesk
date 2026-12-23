//! Biblioteca de snippets e runbooks parametrizados (`{{variavel}}`), globais ou por projeto.

use crate::{blocking, now, App};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::State;

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS runbook_snippets (
        id TEXT PRIMARY KEY,
        project_id INTEGER,
        title TEXT NOT NULL,
        category TEXT NOT NULL DEFAULT 'geral',
        description TEXT NOT NULL DEFAULT '',
        command TEXT NOT NULL,
        target TEXT NOT NULL DEFAULT 'terminal',
        service TEXT,
        favorite INTEGER NOT NULL DEFAULT 0,
        updated_at INTEGER NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_runbook_snippets_project ON runbook_snippets(project_id);";

static SNIPPET_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SnippetItem {
    pub id: String,
    pub project_id: Option<i64>,
    pub title: String,
    pub category: String,
    pub description: String,
    pub command: String,
    /// `terminal`, `container` ou `clipboard`
    pub target: String,
    pub service: Option<String>,
    pub favorite: bool,
    pub variables: Vec<String>,
    pub updated_at: i64,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

pub fn forget_project(db: &Connection, project_id: i64) -> Result<(), String> {
    db.execute("DELETE FROM runbook_snippets WHERE project_id = ?1", [project_id])
        .map(|_| ())
        .map_err(err)
}

/// Extrai os nomes únicos de variáveis `{{nome}}` na ordem em que aparecem no comando.
pub fn extract_variables(template: &str) -> Vec<String> {
    let mut vars = Vec::new();
    let mut cursor = 0usize;
    while let Some(rel_open) = template[cursor..].find("{{") {
        let open = cursor + rel_open + 2;
        let Some(rel_close) = template[open..].find("}}") else {
            break;
        };
        let close = open + rel_close;
        let key = template[open..close].trim();
        if !key.is_empty() && !key.contains('\n') && !vars.iter().any(|v| v == key) {
            vars.push(key.to_string());
        }
        cursor = close + 2;
    }
    vars
}

/// Substitui variáveis `{{nome}}` em passagem única sem re-expandir os valores preenchidos.
pub fn render_variables(template: &str, values: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut cursor = 0usize;
    while let Some(rel_open) = template[cursor..].find("{{") {
        let open = cursor + rel_open;
        out.push_str(&template[cursor..open]);
        let after_open = open + 2;
        if let Some(rel_close) = template[after_open..].find("}}") {
            let close = after_open + rel_close;
            let key = template[after_open..close].trim();
            if let Some(val) = values.get(key) {
                out.push_str(val);
            } else {
                out.push_str(&template[open..close + 2]);
            }
            cursor = close + 2;
        } else {
            out.push_str(&template[open..]);
            return out;
        }
    }
    out.push_str(&template[cursor..]);
    out
}

fn validate_target(target: &str) -> Result<&'static str, String> {
    match target.trim() {
        "" | "terminal" => Ok("terminal"),
        "container" => Ok("container"),
        "clipboard" => Ok("clipboard"),
        other => Err(tr!("Destino de execução desconhecido: {other}", "Unknown run target: {other}")),
    }
}

fn row_to_item(r: &rusqlite::Row) -> rusqlite::Result<SnippetItem> {
    let command: String = r.get(5)?;
    let variables = extract_variables(&command);
    Ok(SnippetItem {
        id: r.get(0)?,
        project_id: r.get(1)?,
        title: r.get(2)?,
        category: r.get(3)?,
        description: r.get(4)?,
        command,
        target: r.get(6)?,
        service: r.get(7)?,
        favorite: r.get::<_, i64>(8)? != 0,
        variables,
        updated_at: r.get(9)?,
    })
}

pub fn list_snippets_db(db: &Connection, project_id: Option<i64>) -> Result<Vec<SnippetItem>, String> {
    let mut stmt = match project_id {
        Some(pid) => {
            let mut s = db
                .prepare(
                    "SELECT id, project_id, title, category, description, command, target, service, favorite, updated_at
                     FROM runbook_snippets
                     WHERE project_id IS NULL OR project_id = ?1
                     ORDER BY favorite DESC, (project_id IS NOT NULL) DESC, title COLLATE NOCASE",
                )
                .map_err(err)?;
            let rows = s.query_map([pid], row_to_item).map_err(err)?;
            return rows.collect::<Result<Vec<_>, _>>().map_err(err);
        }
        None => db
            .prepare(
                "SELECT id, project_id, title, category, description, command, target, service, favorite, updated_at
                 FROM runbook_snippets
                 ORDER BY favorite DESC, project_id IS NOT NULL, title COLLATE NOCASE",
            )
            .map_err(err)?,
    };
    let rows = stmt.query_map([], row_to_item).map_err(err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(err)
}

#[allow(clippy::too_many_arguments)]
pub fn save_snippet_db(
    db: &Connection,
    id: Option<&str>,
    project_id: Option<i64>,
    title: &str,
    category: &str,
    description: &str,
    command: &str,
    target: &str,
    service: Option<&str>,
    favorite: bool,
    ts: i64,
) -> Result<SnippetItem, String> {
    let clean_title = title.trim();
    if clean_title.is_empty() {
        return Err(ts!("Informe o título do snippet/runbook.", "Enter the snippet/runbook title.").into());
    }
    let clean_cmd = command.trim();
    if clean_cmd.is_empty() {
        return Err(ts!("Informe o comando do snippet/runbook.", "Enter the snippet/runbook command.").into());
    }
    let clean_target = validate_target(target)?;
    let clean_cat = {
        let c = category.trim();
        if c.is_empty() { "geral" } else { c }
    };
    let clean_desc = description.trim();
    let clean_service = service.map(str::trim).filter(|s| !s.is_empty());
    let final_id = match id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(existing) => existing.to_string(),
        None => format!("snip-{ts}-{}", SNIPPET_SEQ.fetch_add(1, Ordering::Relaxed)),
    };
    let fav: i64 = if favorite { 1 } else { 0 };

    db.execute(
        "INSERT OR REPLACE INTO runbook_snippets
         (id, project_id, title, category, description, command, target, service, favorite, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            final_id,
            project_id,
            clean_title,
            clean_cat,
            clean_desc,
            clean_cmd,
            clean_target,
            clean_service,
            fav,
            ts
        ],
    )
    .map_err(err)?;

    Ok(SnippetItem {
        id: final_id,
        project_id,
        title: clean_title.to_string(),
        category: clean_cat.to_string(),
        description: clean_desc.to_string(),
        command: clean_cmd.to_string(),
        target: clean_target.to_string(),
        service: clean_service.map(str::to_string),
        favorite,
        variables: extract_variables(clean_cmd),
        updated_at: ts,
    })
}

pub fn delete_snippet_db(db: &Connection, id: &str) -> Result<(), String> {
    db.execute("DELETE FROM runbook_snippets WHERE id = ?1", [id.trim()])
        .map(|_| ())
        .map_err(err)
}

#[tauri::command]
pub async fn snippets_list(app: State<'_, App>, project_id: Option<i64>) -> Result<Vec<SnippetItem>, String> {
    blocking(app, move |a| list_snippets_db(&a.db.lock().unwrap(), project_id)).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn snippet_save(
    app: State<'_, App>,
    id: Option<String>,
    project_id: Option<i64>,
    title: String,
    category: String,
    description: String,
    command: String,
    target: String,
    service: Option<String>,
    favorite: bool,
) -> Result<SnippetItem, String> {
    blocking(app, move |a| {
        save_snippet_db(
            &a.db.lock().unwrap(),
            id.as_deref(),
            project_id,
            &title,
            &category,
            &description,
            &command,
            &target,
            service.as_deref(),
            favorite,
            now(),
        )
    })
    .await
}

#[tauri::command]
pub async fn snippet_delete(app: State<'_, App>, id: String) -> Result<(), String> {
    blocking(app, move |a| delete_snippet_db(&a.db.lock().unwrap(), &id)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrai_e_renderiza_variaveis_e_crud_sqlite() {
        let cmd = "php artisan tinker --execute=\"User::find({{user_id}}); // {{user_id}} {{env}}\"";
        assert_eq!(extract_variables(cmd), vec!["user_id", "env"]);

        let mut vals = HashMap::new();
        vals.insert("user_id".into(), "42".into());
        vals.insert("env".into(), "{{user_id}}".into());
        assert_eq!(
            render_variables(cmd, &vals),
            "php artisan tinker --execute=\"User::find(42); // 42 {{user_id}}\""
        );

        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();

        let s1 = save_snippet_db(
            &db,
            None,
            None,
            "Limpar cache Laravel",
            "artisan",
            "Executa optimize:clear",
            "php artisan optimize:clear --env={{env}}",
            "container",
            Some("app"),
            true,
            100,
        )
        .unwrap();
        assert_eq!(s1.variables, vec!["env"]);

        let s2 = save_snippet_db(
            &db,
            None,
            Some(9),
            "Reset fila do projeto",
            "docker",
            "",
            "docker compose restart {{service}}",
            "terminal",
            None,
            false,
            200,
        )
        .unwrap();

        let p9 = list_snippets_db(&db, Some(9)).unwrap();
        assert_eq!(p9.len(), 2);
        assert_eq!(p9[0].id, s1.id); // favorito vem primeiro

        let p1 = list_snippets_db(&db, Some(1)).unwrap();
        assert_eq!(p1.len(), 1); // apenas o global

        forget_project(&db, 9).unwrap();
        assert_eq!(list_snippets_db(&db, None).unwrap().len(), 1);

        delete_snippet_db(&db, &s1.id).unwrap();
        assert!(list_snippets_db(&db, None).unwrap().is_empty());
        let _ = s2;
    }
}
