//! "Entrar no time": o que falta para trabalhar em cada projeto da equipe, neste computador.
//!
//! Ler o estado não executa nada do repositório. Clonar, subir containers, gravar o `.env` e instalar
//! o kit são ações separadas, cada uma com um clique da pessoa. O que já foi feito fica só no banco
//! local: a organização não sabe quem fez o quê.

use super::envmodel::{self, FileState, Plan, Var};
use super::*;
use crate::agent_skills::pack;
use crate::db;
use rusqlite::{params, Connection};

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS org_progress (server TEXT NOT NULL, org TEXT NOT NULL, project TEXT NOT NULL, step TEXT NOT NULL, PRIMARY KEY (server, org, project, step));";

#[derive(Debug, PartialEq, Serialize)]
pub struct Step {
    id: String,
    text: String,
}

#[derive(Serialize)]
pub struct Entry {
    project: String,
    /// O endereço que seria clonado, já conferido. Vazio: o cadastrado não é aceito (e `problem` diz por quê).
    address: String,
    problem: String,
    local: Option<i64>,
    path: String,
    /// A pasta ligada é de outro repositório.
    differs: bool,
    files: Vec<FileState>,
    docker: bool,
    steps: Vec<Step>,
    /// A receita da equipe, se houver.
    setup: Option<recipes::Progress>,
    /// O que a pessoa já marcou: `hidden`, `env`, `containers`, `kit`, `config:<versão>`, `setup:<receita>` ou o id de um passo.
    done: Vec<String>,
}

/// Um passo por linha. O id vem do texto: um passo reescrito volta a ficar por fazer.
fn steps(body: &str) -> Vec<Step> {
    body.lines()
        .map(|l| pack::visible(l.trim().trim_start_matches(['-', '*']).trim()).0)
        .filter(|l| !l.is_empty())
        .map(|text| Step { id: format!("step:{}", &work::token(&[&text])[..16]), text })
        .collect()
}

pub(super) fn model(work: &Value, project: &str) -> Vec<Var> {
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    work["env"].as_array().into_iter().flatten().filter(|e| e["project_id"] == project).map(|e| Var { file: text(&e["file"]), name: text(&e["name"]), note: pack::visible(&text(&e["note"])).0 }).collect()
}

fn marks(db: &Connection, (server, org): &(String, String), project: &str) -> Result<Vec<String>, String> {
    let mut q = db.prepare("SELECT step FROM org_progress WHERE server = ?1 AND org = ?2 AND project = ?3 ORDER BY step").map_err(|e| e.to_string())?;
    let rows = q.query_map(params![server, org, project], |r| r.get(0)).and_then(|r| r.collect()).map_err(|e| e.to_string());
    rows
}

fn mark(db: &Connection, (server, org): &(String, String), project: &str, step: &str, done: bool) -> Result<(), String> {
    let id = step.strip_prefix("step:").or(step.strip_prefix("setup:")).is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    let config = step.strip_prefix("config:").is_some_and(|n| (1..=9).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()));
    if !id && !config && !["hidden", "env", "containers", "kit"].contains(&step) {
        return Err(ts!("Passo desconhecido", "Unknown step").into());
    }
    let sql = if done { "INSERT OR IGNORE INTO org_progress (server, org, project, step) VALUES (?1, ?2, ?3, ?4)" } else { "DELETE FROM org_progress WHERE server = ?1 AND org = ?2 AND project = ?3 AND step = ?4" };
    db.execute(sql, params![server, org, project, step]).map(|_| ()).map_err(|e| e.to_string())
}

/// A pessoa marcou este passo como feito.
pub(super) fn marked(a: &App, project: &str, step: &str) -> Result<bool, String> {
    Ok(marks(&a.db.lock().unwrap(), &scope(a)?, project)?.iter().any(|m| m == step))
}

fn scope(a: &App) -> Result<(String, String), String> {
    Ok((a.org.server()?.url, a.org.org_id()?))
}

/// As configurações da equipe, nesta versão, já estão na pasta. Uma versão nova volta a ficar por fazer.
pub(super) fn applied(a: &App, project: &str, number: u32) -> Result<(), String> {
    not_applied(a, project)?;
    mark(&a.db.lock().unwrap(), &scope(a)?, project, &format!("config:{number}"), true)
}

/// A versão das configurações que esta máquina tem.
pub(super) fn applied_number(a: &App, project: &str) -> Result<Option<u32>, String> {
    Ok(newest_config(&marks(&a.db.lock().unwrap(), &scope(a)?, project)?))
}

fn newest_config(done: &[String]) -> Option<u32> {
    done.iter().filter_map(|d| d.strip_prefix("config:")?.parse().ok()).max()
}

pub(super) fn not_applied(a: &App, project: &str) -> Result<(), String> {
    let (server, org) = scope(a)?;
    a.db.lock().unwrap().execute("DELETE FROM org_progress WHERE server = ?1 AND org = ?2 AND project = ?3 AND step LIKE 'config:%'", params![server, org, project]).map(|_| ()).map_err(|e| e.to_string())
}

/// Os passos que faltam marcar, para quem usa a lista deste projeto (já marcou algum). `None`: a pessoa
/// deixou o projeto de lado.
pub(super) fn undone(a: &App, work: &Value, project: &str) -> Result<Option<Vec<String>>, String> {
    let done = marks(&a.db.lock().unwrap(), &scope(a)?, project)?;
    Ok(left(work, project, &done))
}

fn left(work: &Value, project: &str, done: &[String]) -> Option<Vec<String>> {
    if done.iter().any(|d| d == "hidden") {
        return None;
    }
    let body = work["steps"].as_array().into_iter().flatten().find(|s| s["project_id"] == project).and_then(|s| s["body"].as_str()).unwrap_or("");
    let uses = done.iter().any(|d| d.starts_with("step:"));
    Some(steps(body).into_iter().map(|s| s.id).filter(|id| uses && !done.contains(id)).collect())
}

fn entry(a: &App, project: &TeamProject, here: &links::Local, state: &Value, done: Vec<String>) -> Entry {
    let (address, problem) = match repo::parse(&project.clone_url, Some(&a.gitlab_base_url())) {
        Ok(r) => (r.url, String::new()),
        Err(e) => (String::new(), e),
    };
    let body = state["steps"].as_array().into_iter().flatten().find(|s| s["project_id"] == project.id.as_str()).and_then(|s| s["body"].as_str()).unwrap_or("");
    let folder = here.linked().and_then(|id| a.project(id).ok());
    let location = folder.as_ref().and_then(|p| crate::runner::resolve(&p.path).ok());
    let local = folder.as_ref().map(|p| p.id).filter(|_| !here.differs());
    Entry {
        project: project.id.clone(),
        address,
        problem,
        local: folder.as_ref().map(|p| p.id),
        path: folder.map(|p| p.path).unwrap_or_default(),
        differs: here.differs(),
        // Só depois de a pessoa ligar a pasta: antes disso não é certo que ela seja deste projeto.
        files: location.as_ref().filter(|_| !here.differs()).map(|l| envmodel::files(l, &model(state, &project.id))).unwrap_or_default(),
        docker: location.is_some_and(|l| crate::docker::has_compose(&l.host_dir)),
        steps: steps(body),
        setup: recipes::progress(a, state, &project.id, local),
        done,
    }
}

/// O roteiro de todos os projetos que a pessoa vê. Sem rede e sem Docker.
#[tauri::command]
pub async fn org_join_state(app: State<'_, App>) -> Result<Vec<Entry>, String> {
    blocking(app, |a| {
        let (state, scope, projects) = (work::state(&a)?, scope(&a)?, team_projects(&a)?);
        let keys: Vec<(String, String)> = projects.iter().map(|p| (p.id.clone(), p.key.clone())).collect();
        let here = links::local(&a, &keys)?;
        projects
            .iter()
            .zip(&here)
            .map(|(p, l)| {
                let done = marks(&a.db.lock().unwrap(), &scope, &p.id)?;
                Ok(entry(&a, p, l, &state, done))
            })
            .collect()
    })
    .await
}

#[tauri::command]
pub async fn org_join_mark(app: State<'_, App>, project: String, step: String, done: bool) -> Result<(), String> {
    blocking(app, move |a| {
        let scope = scope(&a)?;
        mark(&a.db.lock().unwrap(), &scope, &project, &step, done)?;
        alerts::changed(&a);
        Ok(())
    })
    .await
}

/// A pasta que a pessoa ligou a este projeto. Uma pasta de outro repositório não serve.
pub(super) fn folder(a: &App, project: &str) -> Result<i64, String> {
    let project = team_projects(a)?.into_iter().find(|p| p.id == project).ok_or_else(|| server::text_of("sheepdesk_org:not_found").unwrap_or_default())?;
    links::local(a, &[(project.id, project.key)])?.first().filter(|l| !l.differs()).and_then(links::Local::linked).ok_or_else(|| ts!("Ligue primeiro uma pasta deste computador ao projeto.", "First link a folder on this computer to the project.").into())
}

pub(super) fn place(a: &App, project: &str) -> Result<(i64, crate::runner::Location), String> {
    let id = folder(a, project)?;
    Ok((id, crate::runner::resolve(&a.project(id)?.path)?))
}

#[tauri::command]
pub async fn org_env_plan(app: State<'_, App>, project: String, file: String, values: Vec<envmodel::Value>) -> Result<Plan, String> {
    blocking(app, move |a| envmodel::plan(&place(&a, &project)?.1, &file, &values)).await
}

#[tauri::command]
pub async fn org_env_write(app: State<'_, App>, project: String, file: String, values: Vec<envmodel::Value>, token: String) -> Result<(), String> {
    blocking(app, move |a| {
        let (id, location) = place(&a, &project)?;
        envmodel::write(&location, &file, &values, &token)?;
        let _ = db::set_env_dismissed(&a.db.lock().unwrap(), id, &file, false);
        // O compose lê o .env: o que estava em cache ficou velho.
        a.cache.lock().unwrap().remove(&id);
        alerts::changed(&a);
        Ok(())
    })
    .await
}

#[derive(Serialize)]
pub struct Containers {
    local: i64,
    command: String,
    folder: String,
    services: Vec<ServiceView>,
    /// Os arquivos do Compose da pasta, como estão no repositório.
    files: Vec<(String, String)>,
}

#[derive(Serialize)]
pub struct ServiceView {
    name: String,
    /// Vazio: a imagem é construída aqui, com o Dockerfile do repositório.
    image: String,
    ports: Vec<u16>,
}

/// O que subir os containers vai executar. Só lê o Compose, não sobe nada.
#[tauri::command]
pub async fn org_containers_plan(app: State<'_, App>, project: String) -> Result<Containers, String> {
    blocking(app, move |a| {
        let id = folder(&a, &project)?;
        let loaded = a.load(&a.project(id)?, true)?;
        loaded.require_compose()?;
        let config = loaded.config.clone()?;
        let dir = Path::new(&loaded.location.host_dir);
        let read = |name: &&str| std::fs::read_to_string(dir.join(name)).ok().map(|t| (name.to_string(), pack::visible(&t).0.chars().take(40_000).collect()));
        Ok(Containers {
            local: id,
            command: "docker compose up -d".into(),
            folder: loaded.location.exec_dir.clone(),
            services: config.services.iter().map(|(name, s)| ServiceView {
                name: name.clone(),
                image: if s.image == crate::docker::LOCAL_BUILD { String::new() } else { s.image.clone() },
                ports: s.ports.iter().filter_map(|p| p.published).collect(),
            }).collect(),
            files: crate::docker::COMPOSE_FILES.iter().filter_map(read).collect(),
        })
    })
    .await
}

// O que o lead edita -----------------------------------------------------------------------------

/// Os nomes das variáveis dos `.env` de um projeto daqui, para começar o modelo. Nenhum valor sai do Rust.
#[tauri::command]
pub async fn org_kit_env_names(app: State<'_, App>, project: String) -> Result<Vec<Var>, String> {
    blocking(app, move |a| {
        let root = std::path::PathBuf::from(place(&a, &project)?.1.host_dir);
        let mut out = Vec::new();
        for f in crate::envfile::scan(&root).into_iter().filter(|f| envmodel::safe_file(&f.path)) {
            let mut names = Vec::new();
            for from in f.example.iter().chain(f.exists.then_some(&f.path)) {
                let text = crate::envfile::read_text(&root.join(from)).map(|(t, _)| t).unwrap_or_default();
                names.extend(envmodel::names_in(&text).into_iter().filter(|n| !names.contains(n)).collect::<Vec<_>>());
            }
            out.extend(names.into_iter().map(|name| Var { file: f.path.clone(), name, note: String::new() }));
        }
        out.truncate(200);
        Ok(out)
    })
    .await
}

#[tauri::command]
pub async fn org_save_kit_env(app: State<'_, App>, project: String, vars: Vec<Var>) -> Result<Status, String> {
    blocking(app, move |a| {
        envmodel::check(&vars)?;
        work::change(&a, "sheepdesk_org_save_kit_env", json!({ "p_project": project, "p_vars": vars })).map(|(_, s)| s)
    })
    .await
}

#[tauri::command]
pub async fn org_save_kit_steps(app: State<'_, App>, project: String, body: String) -> Result<Status, String> {
    blocking(app, move |a| {
        let (clean, hidden) = work::outgoing(&body);
        if hidden {
            return Err(ts!("Os primeiros passos parecem ter uma senha ou um token. Diga onde consegui-lo, sem escrevê-lo.", "The first steps seem to contain a password or token. Say where to get it without writing it.").into());
        }
        work::change(&a, "sheepdesk_org_save_kit_steps", json!({ "p_project": project, "p_body": clean })).map(|(_, s)| s)
    })
    .await
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_progresso_e_retomavel_e_separado_por_organizacao() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        let (one, two) = (("https://a".to_string(), "x".to_string()), ("https://a".to_string(), "y".to_string()));
        let list = steps("- Pedir acesso ao VPN\n\n  * Ler o README  \nPedir acesso ao VPN");
        assert_eq!(list.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["Pedir acesso ao VPN", "Ler o README", "Pedir acesso ao VPN"]);
        assert_eq!(list[0].id, list[2].id);
        mark(&db, &one, "p", &list[0].id, true).unwrap();
        mark(&db, &one, "p", &list[0].id, true).unwrap();
        mark(&db, &one, "p", "env", true).unwrap();
        assert_eq!(marks(&db, &one, "p").unwrap(), ["env".to_string(), list[0].id.clone()]);
        assert!(marks(&db, &two, "p").unwrap().is_empty() && marks(&db, &one, "q").unwrap().is_empty());
        mark(&db, &one, "p", "env", false).unwrap();
        assert_eq!(marks(&db, &one, "p").unwrap(), [list[0].id.clone()]);
        assert!(mark(&db, &two, "p", "setup:0123456789abcdef", true).is_ok());
        assert!(["outra coisa", "setup:", "setup:todas", "config:", "config:x", "config:1 "].iter().all(|s| mark(&db, &one, "p", s, true).is_err()));
        mark(&db, &one, "p", "config:12", true).unwrap();
        assert_ne!(steps("Ler o README novo")[0].id, list[1].id, "passo reescrito volta a ficar por fazer");
        assert_eq!(steps("a\u{202e}b")[0].text, "a⟦U+202E⟧b");
    }

    #[test]
    fn passo_novo_so_interessa_a_quem_usa_a_lista() {
        let work = json!({ "steps": [{ "project_id": "p", "body": "um\ndois" }] });
        let ids: Vec<String> = steps("um\ndois").into_iter().map(|s| s.id).collect();
        assert_eq!(left(&work, "p", &[]), Some(vec![]));
        assert_eq!(left(&work, "p", &["env".into(), ids[0].clone()]), Some(vec![ids[1].clone()]));
        assert_eq!(left(&work, "p", &["hidden".into(), ids[0].clone()]), None);
        assert_eq!(left(&work, "outro", &ids), Some(vec![]));
    }
}
