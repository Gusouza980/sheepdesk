//! Perfis de trabalho: conjuntos de projetos que sobem juntos.

use rusqlite::{params, Connection};
use serde::Serialize;

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS profiles (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        projects TEXT NOT NULL DEFAULT '[]'
    );";

#[derive(Debug, Serialize)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub projects: Vec<i64>,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

pub fn list(db: &Connection) -> Result<Vec<Profile>, String> {
    let mut stmt = db.prepare("SELECT id, name, projects FROM profiles ORDER BY name COLLATE NOCASE").map_err(err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Profile {
                id: r.get(0)?,
                name: r.get(1)?,
                projects: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Cria um perfil ou, com `id`, altera o existente.
pub fn save(db: &Connection, id: Option<i64>, name: &str, projects: &[i64]) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Informe o nome do perfil".into());
    }
    if projects.is_empty() {
        return Err("Escolha ao menos um projeto".into());
    }
    let json = serde_json::to_string(projects).map_err(|e| e.to_string())?;
    match id {
        Some(id) => db.execute("UPDATE profiles SET name = ?2, projects = ?3 WHERE id = ?1", params![id, name, json]),
        None => db.execute("INSERT INTO profiles (name, projects) VALUES (?1, ?2)", params![name, json]),
    }
    .map(|_| ())
    .map_err(err)
}

pub fn delete(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM profiles WHERE id = ?1", [id]).map(|_| ()).map_err(err)
}

/// O SQLite reaproveita ids: um projeto removido precisa sair dos perfis.
pub fn forget_project(db: &Connection, project_id: i64) -> Result<(), String> {
    for mut profile in list(db)? {
        if profile.projects.contains(&project_id) {
            profile.projects.retain(|p| *p != project_id);
            let json = serde_json::to_string(&profile.projects).map_err(|e| e.to_string())?;
            db.execute("UPDATE profiles SET projects = ?2 WHERE id = ?1", params![profile.id, json]).map_err(err)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn salva_e_esquece_projetos() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        assert!(save(&db, None, " ", &[1]).is_err());
        assert!(save(&db, None, "a", &[]).is_err());
        save(&db, None, "cliente", &[1, 2]).unwrap();
        let id = list(&db).unwrap()[0].id;
        save(&db, Some(id), "cliente x", &[2, 3]).unwrap();
        forget_project(&db, 2).unwrap();
        let profile = &list(&db).unwrap()[0];
        assert_eq!((profile.name.as_str(), &profile.projects[..]), ("cliente x", &[3][..]));
        delete(&db, id).unwrap();
        assert!(list(&db).unwrap().is_empty());
    }
}
