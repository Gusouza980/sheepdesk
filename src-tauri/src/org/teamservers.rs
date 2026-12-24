//! O cadastro de servidores do time. Quem lidera escreve o endereço; cada pessoa importa e usa o próprio
//! usuário e a própria chave, que ficam neste computador.
//!
//! O que vem do banco foi escrito por outra pessoa e vira argumento do ssh: passa aqui, ao salvar e de
//! novo ao importar, pelas mesmas conferências de quem cadastra à mão. Importar só grava: a primeira
//! conexão é feita pela pessoa, em Servidores, com a impressão digital à vista.

use super::flow;
use super::*;
use crate::serverdb::DbConfig;
use crate::servers::{LogSource, Server as LocalServer, ServerInput, ENVIRONMENTS};
use crate::ssh;

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Shared {
    pub name: String,
    pub host: String,
    pub port: i64,
    pub environment: String,
    pub log_dirs: Vec<String>,
    pub db_engine: String,
    pub db_name: String,
}

/// Uma pasta de log sem nada que um shell ou o ssh possam entender de outro jeito.
fn shared_dir(dir: &str) -> Result<String, String> {
    let dir = ssh::valid_allowed_dir(dir)?;
    let plain = |p: &str| p.starts_with(|c: char| c.is_ascii_alphanumeric() || "_@+".contains(c)) && p.chars().all(|c| c.is_ascii_alphanumeric() || "_@+.-".contains(c));
    if dir.len() > 200 || dir.matches('/').count() < 2 || !dir[1..].split('/').all(plain) {
        return Err(tr!("\"{dir}\" não pode ir para o cadastro do time: use só letras, números, \"_\", \".\", \"-\", \"@\" e \"+\", sem pasta escondida.", "\"{dir}\" cannot go into the team registry: use only letters, numbers, \"_\", \".\", \"-\", \"@\" and \"+\", with no hidden folder."));
    }
    Ok(dir)
}

/// Confere e limpa um cadastro, na ida e na volta.
pub fn check(s: &Shared) -> Result<Shared, String> {
    let name = s.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) || name.contains("://") {
        return Err(ts!("Dê um nome ao servidor (até 80 caracteres).", "Give the server a name (up to 80 characters).").into());
    }
    let host = s.host.trim().to_string();
    ssh::valid_host(&host)?;
    let port = if s.port == 0 { 22 } else { s.port };
    ssh::valid_port(port)?;
    if !ENVIRONMENTS.contains(&s.environment.as_str()) {
        return Err(ts!("Escolha o ambiente: produção, homologação ou teste.", "Choose the environment: production, staging or test.").into());
    }
    let mut log_dirs: Vec<String> = Vec::new();
    for dir in s.log_dirs.iter().map(|d| d.trim()).filter(|d| !d.is_empty()) {
        let dir = shared_dir(dir)?;
        if !log_dirs.contains(&dir) {
            log_dirs.push(dir);
        }
    }
    if log_dirs.len() > 10 {
        return Err(ts!("No máximo 10 pastas de log.", "At most 10 log folders.").into());
    }
    let (db_engine, db_name) = (s.db_engine.trim().to_string(), s.db_name.trim().to_string());
    let name_ok = db_name.len() <= 63 && db_name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') && db_name.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
    if !(db_engine.is_empty() && db_name.is_empty()) && !(matches!(db_engine.as_str(), "postgres" | "mysql" | "mariadb") && name_ok) {
        return Err(ts!("Informe o tipo e só o nome do banco, sem endereço, usuário nem senha.", "Enter the type and only the name of the database, without address, user or password.").into());
    }
    Ok(Shared { name, host, port, environment: s.environment.clone(), log_dirs, db_engine, db_name })
}

fn found(delivery: &Value, id: &str) -> Result<(Shared, String), String> {
    let row = delivery["servers"].as_array().into_iter().flatten().find(|s| s["id"] == id).ok_or_else(|| server::text_of("sheepdesk_org:not_found").unwrap_or_default())?;
    let shared: Shared = serde_json::from_value(row.clone()).map_err(|e| e.to_string())?;
    let clean = check(&shared).map_err(|e| tr!("Este cadastro não pode ser importado. {e}", "This entry cannot be imported. {e}"))?;
    Ok((clean, row["project_id"].as_str().unwrap_or("").into()))
}

/// O cadastro local que nasce da importação. Só entra o endereço e o que é público: usuário, chave e
/// usuário do banco são os que a pessoa digitou. A IA começa sem acesso, como em todo servidor novo.
fn input(s: &Shared, user: &str, key_path: &str, db_user: &str, projects: Vec<i64>) -> ServerInput {
    let databases = if s.db_engine.is_empty() || db_user.trim().is_empty() {
        Vec::new()
    } else {
        vec![DbConfig { id: "db1".into(), label: s.db_name.clone(), engine: s.db_engine.clone(), host: String::new(), port: 0, database: s.db_name.clone(), user: db_user.trim().into(), mask_columns: crate::sqlguard::default_mask(), mask_emails: true }]
    };
    ServerInput {
        id: None,
        name: s.name.clone(),
        host: s.host.clone(),
        port: s.port,
        user: user.into(),
        key_path: key_path.into(),
        environment: s.environment.clone(),
        sources: s.log_dirs.iter().map(|d| LogSource { kind: "dir".into(), value: d.clone(), pattern: String::new() }).collect(),
        log_dirs: s.log_dirs.clone(),
        project_dir: String::new(),
        docker_sudo: false,
        code_dirs: Vec::new(),
        databases,
        ai_allowed: false,
        project_ids: projects,
        via: "direto".into(),
    }
}

fn same(local: &LocalServer, s: &Shared) -> bool {
    local.host.eq_ignore_ascii_case(&s.host) && i64::from(local.port) == s.port
}

/// Que servidores do time já estão neste computador: do id do time para o daqui. A equipe não fica
/// sabendo quem importou.
#[tauri::command]
pub async fn org_servers_here(app: State<'_, App>) -> Result<std::collections::BTreeMap<String, i64>, String> {
    blocking(app, |a| {
        let state = flow::state(&a)?;
        let local = crate::servers::list(&a.db.lock().unwrap())?;
        let ids = state["servers"].as_array().into_iter().flatten().filter_map(|s| s["id"].as_str());
        Ok(ids.filter_map(|id| Some((id.to_string(), local.iter().find(|l| found(&state, id).is_ok_and(|(s, _)| same(l, &s)))?.id))).collect())
    })
    .await
}

#[tauri::command]
pub async fn org_server_import(app: State<'_, App>, id: String, user: String, key_path: String, db_user: String) -> Result<i64, String> {
    blocking(app, move |a| {
        let (shared, project) = found(&flow::state(&a)?, &id)?;
        let local = team_projects(&a)?.iter().find(|p| p.id == project).map(|p| local_of(&a, p)).transpose()?.flatten();
        let input = input(&shared, &user, &key_path, &db_user, local.into_iter().collect());
        let saved = {
            let db = a.db.lock().unwrap();
            if crate::servers::list(&db)?.iter().any(|l| same(l, &shared) && l.user == input.user.trim()) {
                return Err(ts!("Você já tem este servidor, com este usuário, em Servidores.", "You already have this server, with this user, in Servers.").into());
            }
            crate::servers::save(&db, &input)?.0
        };
        crate::servers::audit(&a, &saved, ts!("Servidor importado do time", "Server imported from the team"), &Ok(ts!("salvo, sem conectar", "saved, without connecting").into()));
        Ok(saved.id)
    })
    .await
}

#[cfg(test)]
#[path = "teamservers_tests.rs"]
mod tests;
