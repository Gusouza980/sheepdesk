//! A ligação entre um projeto da equipe e uma pasta deste computador. Fica só no banco local: a
//! organização nunca sabe onde (nem se) alguém tem o projeto.

use super::repo::{self, Repo};
use crate::{db, App};
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS org_links (team_project TEXT PRIMARY KEY, project_id INTEGER NOT NULL);";

#[derive(Debug, PartialEq, Serialize)]
pub struct Local {
    project: String,
    linked: Option<i64>,
    /// O `origin` da pasta ligada é de outro repositório.
    differs: bool,
    /// Projetos daqui com o mesmo repositório.
    matches: Vec<i64>,
}

impl Local {
    pub fn project(&self) -> &str {
        &self.project
    }

    pub fn linked(&self) -> Option<i64> {
        self.linked
    }

    /// As pastas que são mesmo deste repositório.
    pub fn same(&self) -> Vec<i64> {
        self.matches.clone()
    }

    pub fn differs(&self) -> bool {
        self.differs
    }

    /// A pasta ligada, ou a que é do mesmo repositório.
    pub fn folder(&self) -> Option<i64> {
        self.linked.or_else(|| self.matches.first().copied())
    }

    /// A pasta é deste projeto?
    pub fn is(&self, id: i64) -> bool {
        self.linked == Some(id) || self.matches.contains(&id)
    }
}

/// (id, repositório) dos projetos da equipe no último estado lido.
pub fn shared(snapshot: &Value) -> Vec<(String, String)> {
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    snapshot["projects"].as_array().into_iter().flatten().map(|p| (text(&p["id"]), text(&p["repo_key"]))).collect()
}

/// O repositório de uma pasta, lido do arquivo do Git (sem abrir um processo por projeto).
pub fn origin(path: &str, gitlab_base: &str) -> Option<Repo> {
    let location = crate::runner::resolve(path).ok()?;
    let config = std::fs::read_to_string(Path::new(&location.host_dir).join(".git").join("config")).ok()?;
    repo::parse(crate::clone::origin_url(&config)?, Some(gitlab_base)).ok()
}

fn linked(db: &Connection, team_project: &str) -> Option<i64> {
    db.query_row("SELECT project_id FROM org_links WHERE team_project = ?1", [team_project], |r| r.get(0)).ok()
}

pub fn local(a: &App, projects: &[(String, String)]) -> Result<Vec<Local>, String> {
    let here = db::list(&a.db.lock().unwrap())?;
    let base = a.gitlab_base_url();
    let origins: Vec<(i64, Option<Repo>)> = here.iter().map(|p| (p.id, origin(&p.path, &base))).collect();
    let db = a.db.lock().unwrap();
    Ok(projects.iter().map(|(id, key)| find(id, key, linked(&db, id), &origins)).collect())
}

/// O projeto da equipe a que esta pasta está ligada, se o repositório dela for mesmo o dele.
pub fn team_of(a: &App, id: i64, projects: &[(String, String)]) -> Option<String> {
    let path = a.project(id).ok()?.path;
    let linked: Vec<_> = {
        let db = a.db.lock().unwrap();
        projects.iter().filter(|(p, _)| linked(&db, p) == Some(id)).collect()
    };
    let here = linked.first().and_then(|_| origin(&path, &a.gitlab_base_url()))?;
    linked.into_iter().find(|(_, key)| repo::same(&here, key)).map(|(p, _)| p.clone())
}

fn find(id: &str, key: &str, linked: Option<i64>, origins: &[(i64, Option<Repo>)]) -> Local {
    let same = |o: &Option<Repo>| o.as_ref().is_some_and(|o| repo::same(o, key));
    let current = origins.iter().find(|(i, _)| Some(*i) == linked);
    Local {
        project: id.into(),
        linked: current.map(|(i, _)| *i),
        differs: current.is_some_and(|(_, o)| !same(o)),
        matches: origins.iter().filter(|(_, o)| same(o)).map(|(i, _)| *i).collect(),
    }
}

pub fn link(a: &App, team_project: &str, key: &str, local: i64, force: bool) -> Result<(), String> {
    let project = a.project(local)?;
    let same = origin(&project.path, &a.gitlab_base_url()).is_some_and(|o| repo::same(&o, key));
    if !same && !force {
        return Err(tr!("A pasta de {} não é deste repositório ({key}).", "The folder of {} is not from this repository ({key}).", project.name));
    }
    save(&a.db.lock().unwrap(), team_project, local)
}

fn save(db: &Connection, team_project: &str, local: i64) -> Result<(), String> {
    db.execute("INSERT OR REPLACE INTO org_links (team_project, project_id) VALUES (?1, ?2)", params![team_project, local]).map(|_| ()).map_err(|e| e.to_string())
}

pub fn unlink(db: &Connection, team_project: &str) -> Result<(), String> {
    db.execute("DELETE FROM org_links WHERE team_project = ?1", [team_project]).map(|_| ()).map_err(|e| e.to_string())
}

/// O projeto saiu do SheepDesk (o SQLite reaproveita ids).
pub fn forget_project(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM org_links WHERE project_id = ?1", [id]).map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liga_por_repositorio_e_avisa_quando_a_pasta_e_de_outro() {
        let origins = vec![(1, repo::parse("git@github.com:Time/Api.git", None).ok()), (2, None), (3, repo::parse("https://github.com/time/api", None).ok()), (4, repo::parse("https://github.com/time/web", None).ok())];
        let got = find("p", "github.com/time/api", None, &origins);
        assert_eq!(got, Local { project: "p".into(), linked: None, differs: false, matches: vec![1, 3] });
        assert!(!find("p", "github.com/time/api", Some(1), &origins).differs);
        assert!(find("p", "github.com/time/api", Some(4), &origins).differs);
        assert_eq!(find("p", "github.com/time/api", Some(9), &origins).linked, None, "o projeto local não existe mais");

        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        save(&db, "p", 1).unwrap();
        save(&db, "p", 3).unwrap();
        assert_eq!(linked(&db, "p"), Some(3));
        forget_project(&db, 3).unwrap();
        assert_eq!(linked(&db, "p"), None);
    }
}
