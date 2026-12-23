//! Perfis de trabalho: conjuntos de projetos e scripts que sobem juntos.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS profiles (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        projects TEXT NOT NULL DEFAULT '[]',
        scripts TEXT NOT NULL DEFAULT '[]'
    );";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProfileScript {
    pub project_id: i64,
    pub label: String,
    pub command: String,
    pub shell: String,
    pub service: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub projects: Vec<i64>,
    pub scripts: Vec<ProfileScript>,
    pub wait_health: bool,
    pub boot_timeout_secs: u32,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Cria a tabela e acrescenta colunas em bancos de versões anteriores.
pub fn prepare(db: &Connection) -> Result<(), String> {
    db.execute_batch(SCHEMA).map_err(err)?;
    let cols: Vec<String> = {
        let mut stmt = db.prepare("PRAGMA table_info(profiles)").map_err(err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        rows
    };
    if !cols.iter().any(|c| c == "scripts") {
        db.execute("ALTER TABLE profiles ADD COLUMN scripts TEXT NOT NULL DEFAULT '[]'", [])
            .map_err(err)?;
    }
    if !cols.iter().any(|c| c == "wait_health") {
        db.execute("ALTER TABLE profiles ADD COLUMN wait_health INTEGER NOT NULL DEFAULT 0", [])
            .map_err(err)?;
    }
    if !cols.iter().any(|c| c == "boot_timeout_secs") {
        db.execute("ALTER TABLE profiles ADD COLUMN boot_timeout_secs INTEGER NOT NULL DEFAULT 45", [])
            .map_err(err)?;
    }
    Ok(())
}

pub fn list(db: &Connection) -> Result<Vec<Profile>, String> {
    let mut stmt = db
        .prepare("SELECT id, name, projects, scripts, wait_health, boot_timeout_secs FROM profiles ORDER BY name COLLATE NOCASE")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Profile {
                id: r.get(0)?,
                name: r.get(1)?,
                projects: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
                scripts: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
                wait_health: r.get::<_, i64>(4).unwrap_or(0) != 0,
                boot_timeout_secs: r.get::<_, i64>(5).unwrap_or(45).clamp(5, 300) as u32,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn normalize_scripts(projects: &[i64], scripts: &[ProfileScript]) -> Result<Vec<ProfileScript>, String> {
    let mut cleaned = Vec::new();
    for script in scripts {
        if !projects.contains(&script.project_id) {
            continue;
        }
        let command = script.command.trim();
        if command.is_empty() {
            return Err(ts!("Informe o comando do script", "Enter the script command").into());
        }
        let label = script.label.trim();
        let label = if label.is_empty() { command } else { label };
        let shell = script.shell.trim();
        let shell = if shell.is_empty() { "default" } else { shell };
        if !matches!(shell, "default" | "wsl" | "container") {
            return Err(tr!("Shell inválido para o script: {shell}", "Invalid shell for the script: {shell}"));
        }
        let service = script
            .service
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(ref svc) = service {
            if svc.starts_with('-') || svc.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err(tr!("Serviço inválido no script: {svc}", "Invalid service in the script: {svc}"));
            }
        }
        if shell == "container" && service.is_none() {
            return Err(ts!("Informe o serviço do container para o script", "Enter the container service for the script").into());
        }
        cleaned.push(ProfileScript {
            project_id: script.project_id,
            label: label.to_string(),
            command: command.to_string(),
            shell: shell.to_string(),
            service,
        });
    }
    Ok(cleaned)
}

/// Cria um perfil ou, com `id`, altera o existente mantendo configuração de Stack atual se houver.
pub fn save(
    db: &Connection,
    id: Option<i64>,
    name: &str,
    projects: &[i64],
    scripts: &[ProfileScript],
) -> Result<(), String> {
    let (wait_health, boot_timeout_secs) = match id {
        Some(existing_id) => list(db)?
            .into_iter()
            .find(|p| p.id == existing_id)
            .map_or((false, 45), |p| (p.wait_health, p.boot_timeout_secs)),
        None => (false, 45),
    };
    save_stack(db, id, name, projects, scripts, wait_health, boot_timeout_secs)
}

/// Cria ou atualiza um perfil/stack com ordem dos projetos e espera por healthcheck.
pub fn save_stack(
    db: &Connection,
    id: Option<i64>,
    name: &str,
    projects: &[i64],
    scripts: &[ProfileScript],
    wait_health: bool,
    boot_timeout_secs: u32,
) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ts!("Informe o nome do perfil", "Enter the profile name").into());
    }
    if projects.is_empty() {
        return Err(ts!("Escolha ao menos um projeto", "Choose at least one project").into());
    }
    let clean_scripts = normalize_scripts(projects, scripts)?;
    let projects_json = serde_json::to_string(projects).map_err(|e| e.to_string())?;
    let scripts_json = serde_json::to_string(&clean_scripts).map_err(|e| e.to_string())?;
    let timeout = boot_timeout_secs.clamp(5, 300) as i64;
    let wait_flag = i64::from(wait_health);
    match id {
        Some(id) => db.execute(
            "UPDATE profiles SET name = ?2, projects = ?3, scripts = ?4, wait_health = ?5, boot_timeout_secs = ?6 WHERE id = ?1",
            params![id, name, projects_json, scripts_json, wait_flag, timeout],
        ),
        None => db.execute(
            "INSERT INTO profiles (name, projects, scripts, wait_health, boot_timeout_secs) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![name, projects_json, scripts_json, wait_flag, timeout],
        ),
    }
    .map(|_| ())
    .map_err(err)
}

pub fn delete(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM profiles WHERE id = ?1", [id]).map(|_| ()).map_err(err)
}

/// O SQLite reaproveita ids: um projeto removido precisa sair dos perfis e de seus scripts.
pub fn forget_project(db: &Connection, project_id: i64) -> Result<(), String> {
    for mut profile in list(db)? {
        let has_project = profile.projects.contains(&project_id);
        let has_script = profile.scripts.iter().any(|s| s.project_id == project_id);
        if has_project || has_script {
            profile.projects.retain(|p| *p != project_id);
            profile.scripts.retain(|s| s.project_id != project_id);
            let projects_json = serde_json::to_string(&profile.projects).map_err(|e| e.to_string())?;
            let scripts_json = serde_json::to_string(&profile.scripts).map_err(|e| e.to_string())?;
            db.execute(
                "UPDATE profiles SET projects = ?2, scripts = ?3 WHERE id = ?1",
                params![profile.id, projects_json, scripts_json],
            )
            .map_err(err)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepara_migra_salva_scripts_e_esquece_projetos() {
        // Simula banco legado sem a coluna `scripts`.
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE profiles (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                projects TEXT NOT NULL DEFAULT '[]'
            );
            INSERT INTO profiles (name, projects) VALUES ('legado', '[1]');",
        )
        .unwrap();
        prepare(&db).unwrap();
        prepare(&db).unwrap();

        let legacy = list(&db).unwrap();
        assert_eq!(legacy.len(), 1);
        assert!(legacy[0].scripts.is_empty());
        delete(&db, legacy[0].id).unwrap();

        // Validações de entrada.
        assert!(save(&db, None, " ", &[1], &[]).is_err());
        assert!(save(&db, None, "a", &[], &[]).is_err());
        let bad_cmd = ProfileScript {
            project_id: 1,
            label: "dev".into(),
            command: "   ".into(),
            shell: "default".into(),
            service: None,
        };
        assert!(save(&db, None, "a", &[1], &[bad_cmd]).is_err());

        let bad_shell = ProfileScript {
            project_id: 1,
            label: "dev".into(),
            command: "npm run dev".into(),
            shell: "-evil".into(),
            service: None,
        };
        assert!(save(&db, None, "a", &[1], &[bad_shell]).is_err());

        let missing_service = ProfileScript {
            project_id: 1,
            label: "artisan".into(),
            command: "php artisan queue:work".into(),
            shell: "container".into(),
            service: None,
        };
        assert!(save(&db, None, "a", &[1], &[missing_service]).is_err());

        // Salva perfil com scripts e ignora script de projeto não selecionado.
        let scripts = vec![
            ProfileScript {
                project_id: 1,
                label: " API ".into(),
                command: " npm run dev ".into(),
                shell: " ".into(),
                service: Some(" ".into()),
            },
            ProfileScript {
                project_id: 2,
                label: "".into(),
                command: "php artisan queue:work".into(),
                shell: "container".into(),
                service: Some("laravel.test".into()),
            },
            ProfileScript {
                project_id: 99,
                label: "fora".into(),
                command: "echo x".into(),
                shell: "default".into(),
                service: None,
            },
        ];
        save(&db, None, "cliente", &[1, 2], &scripts).unwrap();
        let id = list(&db).unwrap()[0].id;
        assert_eq!(list(&db).unwrap()[0].scripts.len(), 2);

        // Atualiza incluindo projeto 3 e script no projeto 3.
        let updated_scripts = vec![
            ProfileScript {
                project_id: 2,
                label: "queue".into(),
                command: "php artisan queue:work".into(),
                shell: "container".into(),
                service: Some("app".into()),
            },
            ProfileScript {
                project_id: 3,
                label: "web".into(),
                command: "pnpm dev".into(),
                shell: "wsl".into(),
                service: None,
            },
        ];
        save(&db, Some(id), "cliente x", &[2, 3], &updated_scripts).unwrap();

        // Esquecer o projeto 2 remove-o de `projects` e de `scripts`.
        forget_project(&db, 2).unwrap();
        let profile = &list(&db).unwrap()[0];
        assert_eq!(profile.name, "cliente x");
        assert_eq!(profile.projects, vec![3]);
        assert_eq!(
            profile.scripts,
            vec![ProfileScript {
                project_id: 3,
                label: "web".into(),
                command: "pnpm dev".into(),
                shell: "wsl".into(),
                service: None,
            }]
        );

        delete(&db, id).unwrap();
        assert!(list(&db).unwrap().is_empty());
    }
}
