//! Depois de um pull ou troca de branch, percebe o que precisa ser instalado ou migrado.
//!
//! Para cada projeto fica guardada uma "foto" das dependências e o commit em que ela foi
//! tirada. Se os arquivos mudam junto com o commit, sugerimos o comando; se mudam com o
//! mesmo commit, foi o próprio usuário editando, e a foto só é atualizada.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS project_state (
        project_id INTEGER PRIMARY KEY,
        head TEXT NOT NULL,
        files TEXT NOT NULL
    );";

/// Chave `tipo|subpasta` e o que foi visto: o hash do lock ou os nomes das migrations.
pub type Files = BTreeMap<String, Vec<String>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub head: String,
    pub files: Files,
}

#[derive(Debug, Serialize)]
pub struct Update {
    pub key: String,
    pub reason: String,
    pub command: String,
    /// Container sugerido; `None` roda no terminal da pasta.
    pub service: Option<String>,
    /// Serviço em que o comando precisa rodar como `sail`.
    pub sail: Option<String>,
}

const LOCKS: [(&str, &str); 4] = [
    ("composer", "composer.lock"),
    ("npm", "package-lock.json"),
    ("yarn", "yarn.lock"),
    ("pnpm", "pnpm-lock.yaml"),
];

/// FNV-1a: estável entre versões, ao contrário do hasher padrão.
fn hash(bytes: &[u8]) -> String {
    let h = bytes.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3));
    format!("{h:016x}")
}

fn simple_name(name: &str) -> bool {
    !name.starts_with('.')
        && !["vendor", "node_modules"].contains(&name)
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// Olha a raiz do projeto e as pastas logo abaixo (ex.: `frontend/`).
pub fn scan(host_dir: &str) -> Files {
    let root = Path::new(host_dir);
    let mut dirs = vec![String::new()];
    if let Ok(entries) = std::fs::read_dir(root) {
        dirs.extend(
            entries
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|name| simple_name(name)),
        );
    }
    let mut files = Files::new();
    for dir in dirs {
        let base = root.join(&dir);
        for (kind, lock) in LOCKS {
            if let Ok(bytes) = std::fs::read(base.join(lock)) {
                files.insert(format!("{kind}|{dir}"), vec![hash(&bytes)]);
            }
        }
        if base.join("artisan").is_file() {
            let mut names: Vec<String> = std::fs::read_dir(base.join("database/migrations"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n.ends_with(".php"))
                .collect();
            names.sort();
            files.insert(format!("migrate|{dir}"), names);
        }
    }
    files
}

/// Há algo novo em relação à foto. Migrations que sumiram (branch mais antiga) não contam.
fn has_new(stored: Option<&Vec<String>>, current: &[String]) -> bool {
    current.iter().any(|item| !stored.is_some_and(|s| s.contains(item)))
}

/// Devolve a foto a gravar (se mudou) e as chaves pendentes.
pub fn compare(stored: Option<&State>, head: &str, current: &Files) -> (Option<State>, Vec<String>) {
    let now = State { head: head.to_string(), files: current.clone() };
    let Some(stored) = stored else { return (Some(now), Vec::new()) };
    let pending: Vec<String> = current
        .iter()
        .filter(|(key, items)| has_new(stored.files.get(*key), items))
        .map(|(key, _)| key.clone())
        .collect();
    if pending.is_empty() || stored.head == head {
        ((*stored != now).then_some(now), Vec::new())
    } else {
        (None, pending)
    }
}

pub fn load(db: &Connection, project_id: i64) -> Result<Option<State>, String> {
    db.query_row("SELECT head, files FROM project_state WHERE project_id = ?1", [project_id], |r| {
        Ok(State { head: r.get(0)?, files: serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default() })
    })
    .optional()
    .map_err(|e| e.to_string())
}

pub fn store(db: &Connection, project_id: i64, state: &State) -> Result<(), String> {
    let files = serde_json::to_string(&state.files).map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO project_state (project_id, head, files) VALUES (?1, ?2, ?3)
         ON CONFLICT(project_id) DO UPDATE SET head = ?2, files = ?3",
        params![project_id, state.head, files],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

pub fn forget(db: &Connection, project_id: i64) -> Result<(), String> {
    db.execute("DELETE FROM project_state WHERE project_id = ?1", [project_id]).map(|_| ()).map_err(|e| e.to_string())
}

/// Monta o comando e escolhe onde rodar, entre os serviços do compose.
pub fn describe(key: &str, services: &[String], sail_service: Option<&str>) -> Option<Update> {
    let (kind, dir) = key.split_once('|')?;
    let file = LOCKS.iter().find(|(k, _)| *k == kind).map_or("database/migrations", |(_, f)| f);
    let path = if dir.is_empty() { file.to_string() } else { format!("{dir}/{file}") };
    let command = match (kind, dir) {
        ("composer", "") => "composer install".to_string(),
        ("composer", d) => format!("composer --working-dir={d} install"),
        ("npm", "") => "npm install".to_string(),
        ("npm", d) => format!("npm --prefix {d} install"),
        ("yarn", "") => "yarn install".to_string(),
        ("yarn", d) => format!("yarn --cwd {d} install"),
        ("pnpm", "") => "pnpm install".to_string(),
        ("pnpm", d) => format!("pnpm --dir {d} install"),
        ("migrate", "") => "php artisan migrate".to_string(),
        ("migrate", d) => format!("php {d}/artisan migrate"),
        _ => return None,
    };
    let preferred: &[&str] = if kind == "composer" || kind == "migrate" {
        &["app", "php", "api", "backend", "laravel.test"]
    } else {
        &["node", "frontend", "front", "vite"]
    };
    let service = sail_service
        .map(str::to_string)
        .or_else(|| preferred.iter().find_map(|p| services.iter().find(|s| *s == p).cloned()));
    Some(Update {
        key: key.to_string(),
        reason: if kind == "migrate" { tr!("Há migrations novas em {path}", "There are new migrations in {path}") } else { tr!("{path} mudou", "{path} changed") },
        command,
        service,
        sail: sail_service.map(str::to_string),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(items: &[(&str, &[&str])]) -> Files {
        items.iter().map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect())).collect()
    }

    #[test]
    fn so_sugere_quando_o_commit_muda() {
        let old = files(&[("composer|", &["1"]), ("migrate|", &["a"])]);
        let (first, pending) = compare(None, "c1", &old);
        let first = first.unwrap();
        assert!(pending.is_empty());

        // Usuário editou sem commitar: apenas atualiza a foto.
        let edited = files(&[("composer|", &["2"]), ("migrate|", &["a"])]);
        let (saved, pending) = compare(Some(&first), "c1", &edited);
        assert!(saved.is_some() && pending.is_empty());

        // Pull ou troca de branch.
        let pulled = files(&[("composer|", &["2"]), ("migrate|", &["a", "b"])]);
        let (saved, pending) = compare(Some(&first), "c2", &pulled);
        assert!(saved.is_none());
        assert_eq!(pending, ["composer|", "migrate|"]);

        // Voltar para uma branch com menos migrations não pede nada.
        let (_, pending) = compare(Some(&State { head: "c2".into(), files: pulled }), "c1", &old);
        assert_eq!(pending, ["composer|"]);
    }

    #[test]
    fn escolhe_comando_e_lugar() {
        let services = ["db".to_string(), "app".to_string()];
        let update = describe("composer|", &services, None).unwrap();
        assert_eq!((update.command.as_str(), update.service.as_deref()), ("composer install", Some("app")));
        let update = describe("npm|front", &services, None).unwrap();
        assert_eq!((update.command.as_str(), update.service), ("npm --prefix front install", None));
        assert_eq!(update.reason, "front/package-lock.json mudou");
        let update = describe("migrate|", &[], Some("laravel.test")).unwrap();
        assert_eq!(update.sail.as_deref(), Some("laravel.test"));
    }

    #[test]
    fn varre_a_raiz_e_as_subpastas() {
        let root = std::env::temp_dir().join(format!("sheepdesk-scan-{}", std::process::id()));
        std::fs::create_dir_all(root.join("database/migrations")).unwrap();
        std::fs::create_dir_all(root.join("front")).unwrap();
        std::fs::create_dir_all(root.join("node_modules")).unwrap();
        for f in ["artisan", "composer.lock", "front/package-lock.json", "node_modules/yarn.lock", "database/migrations/1.php"] {
            std::fs::write(root.join(f), "x").unwrap();
        }
        let found = scan(root.to_str().unwrap());
        assert_eq!(found.keys().collect::<Vec<_>>(), ["composer|", "migrate|", "npm|front"]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
