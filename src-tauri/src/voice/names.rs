//! Os apelidos que a pessoa ensina: "data sento" é o datacenter. Ficam só neste computador.

use super::hear;
use rusqlite::{params, Connection};
use serde::Serialize;

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS voice_aliases (
        name TEXT PRIMARY KEY,
        project_id INTEGER NOT NULL
    );";
const MOST: usize = 10;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Alias {
    pub name: String,
    pub project: i64,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

pub fn list(db: &Connection) -> Result<Vec<Alias>, String> {
    let mut q = db.prepare("SELECT name, project_id FROM voice_aliases ORDER BY name").map_err(err)?;
    let all = q.query_map([], |r| Ok(Alias { name: r.get(0)?, project: r.get(1)? })).map_err(err)?;
    all.collect::<Result<_, _>>().map_err(err)
}

/// Um apelido nunca vale para dois projetos, nem toma o nome de outro.
pub fn add(db: &Connection, project: i64, text: &str, lang: hear::Lang) -> Result<(), String> {
    let name = hear::alias(text, lang)?;
    let known = crate::db::list(db)?;
    if !known.iter().any(|p| p.id == project) {
        return Err(ts!("O projeto não está mais no SheepDesk.", "The project is no longer in SheepDesk.").into());
    }
    let title = |id: i64| known.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
    let all = list(db)?;
    let owner = all.iter().find(|a| hear::same(&a.name, &name)).map(|a| a.project).or_else(|| known.iter().find(|p| hear::same(&p.name, &name)).map(|p| p.id));
    match owner {
        Some(id) if id == project => return Ok(()),
        Some(id) => return Err(tr!("“{name}” já é um nome de {}.", "“{name}” is already a name for {}.", title(id))),
        None => {}
    }
    if all.iter().filter(|a| a.project == project).count() >= MOST {
        return Err(ts!("Este projeto já tem 10 apelidos. Apague um antes.", "This project already has 10 nicknames. Delete one first.").into());
    }
    db.execute("INSERT INTO voice_aliases (name, project_id) VALUES (?1, ?2)", params![name, project]).map(|_| ()).map_err(err)
}

pub fn remove(db: &Connection, name: &str) -> Result<(), String> {
    db.execute("DELETE FROM voice_aliases WHERE name = ?1", [name]).map(|_| ()).map_err(err)
}

pub fn forget_project(db: &Connection, project: i64) -> Result<(), String> {
    db.execute("DELETE FROM voice_aliases WHERE project_id = ?1", [project]).map(|_| ()).map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hear::Lang::Pt;

    #[test]
    fn apelido_vale_para_um_projeto_so() {
        let db = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        let (a, b) = (crate::db::add(&db, "datacenter", "/a").unwrap(), crate::db::add(&db, "portal", "/b").unwrap());
        add(&db, a, "Data Sento!", Pt).unwrap();
        assert_eq!(list(&db).unwrap(), [Alias { name: "data sento".into(), project: a }]);
        // De novo para o mesmo: nada muda. Para outro, ou com o nome de outro: recusa.
        add(&db, a, "datasento", Pt).unwrap();
        assert!(add(&db, b, "data sento", Pt).is_err() && add(&db, b, "data center", Pt).is_err());
        for bad in ["o", "projeto", "os containers", "um dois tres quatro cinco seis", "", "x".repeat(50).as_str()] {
            assert!(add(&db, a, bad, Pt).is_err(), "{bad}");
        }
        assert!(add(&db, 99, "outro nome", Pt).is_err());
        assert_eq!(list(&db).unwrap().len(), 1);
        crate::db::remove(&db, a).unwrap();
        assert!(list(&db).unwrap().is_empty());
        add(&db, b, "data sento", Pt).unwrap();
        remove(&db, "data sento").unwrap();
        assert!(list(&db).unwrap().is_empty());
    }
}
