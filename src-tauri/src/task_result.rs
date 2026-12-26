//! O que saiu do trabalho e a pessoa quis guardar na tarefa: os PRs e o resumo. Fica na própria tarefa,
//! separado da descrição, e continua lá depois que o trabalho é limpo.

use crate::ai_sessions as sessions;
use crate::work::{self, PullRef};
use crate::{blocking, App};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, State};

const SUMMARY_MAX: usize = 20_000;
const PULLS_MAX: usize = 30;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskPull {
    pub provider: String,
    pub number: u64,
    pub title: String,
    /// Também é o que diferencia um PR do outro.
    pub url: String,
    /// "open", "closed" ou "merged".
    pub state: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskResult {
    pub pulls: Vec<TaskPull>,
    pub summary: String,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

pub fn get(db: &Connection, task: i64) -> Result<TaskResult, String> {
    let json: Option<Option<String>> = db.query_row("SELECT result FROM tasks WHERE id = ?1", [task], |r| r.get(0)).optional().map_err(err)?;
    let json = json.ok_or(ts!("Esta tarefa não existe mais.", "This task no longer exists."))?;
    Ok(json.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default())
}

fn put(db: &Connection, task: i64, result: &TaskResult) -> Result<(), String> {
    let json = (*result != TaskResult::default()).then(|| serde_json::to_string(result)).transpose().map_err(|e| e.to_string())?;
    db.execute("UPDATE tasks SET result = ?2 WHERE id = ?1", params![task, json]).map(|_| ()).map_err(err)
}

/// Guarda o resumo, sem os segredos reconhecidos. Vazio apaga.
pub fn save_summary(db: &Connection, task: i64, text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.chars().count() > SUMMARY_MAX {
        return Err(tr!("O resumo passou de {SUMMARY_MAX} caracteres.", "The summary is over {SUMMARY_MAX} characters."));
    }
    let mut result = get(db, task)?;
    result.summary = crate::remote::hide_secrets(text);
    put(db, task, &result)
}

fn kept(p: &PullRef) -> TaskPull {
    TaskPull { provider: p.provider.clone(), number: p.number, title: crate::remote::hide_secrets(&p.title), url: p.url.clone(), state: p.state.clone() }
}

/// Guarda o PR na tarefa, ou atualiza o que já estava lá.
pub fn save_pull(db: &Connection, task: i64, pull: &PullRef) -> Result<(), String> {
    // O link é aberto no navegador depois.
    if !pull.url.starts_with("https://") && !pull.url.starts_with("http://") {
        return Err(ts!("Este PR não tem um link para guardar.", "This PR has no link to save.").into());
    }
    let mut result = get(db, task)?;
    match result.pulls.iter().position(|p| p.url == pull.url) {
        Some(i) => result.pulls[i] = kept(pull),
        None if result.pulls.len() >= PULLS_MAX => return Err(ts!("Esta tarefa já tem PRs demais guardados.", "This task already has too many saved PRs.").into()),
        None => result.pulls.push(kept(pull)),
    }
    put(db, task, &result)
}

pub fn remove_pull(db: &Connection, task: i64, url: &str) -> Result<(), String> {
    let mut result = get(db, task)?;
    result.pulls.retain(|p| p.url != url);
    put(db, task, &result)
}

/// O PR do trabalho foi lido de novo: se a pessoa o guardou, a tarefa acompanha. Nunca guarda um novo.
pub fn follow(db: &Connection, task: i64, pull: &PullRef) -> Result<bool, String> {
    let mut result = get(db, task)?;
    let Some(p) = result.pulls.iter_mut().find(|p| p.url == pull.url) else { return Ok(false) };
    let next = kept(pull);
    if *p == next {
        return Ok(false);
    }
    *p = next;
    put(db, task, &result).map(|_| true)
}

fn told(a: &App, edit: impl FnOnce(&Connection) -> Result<(), String>) -> Result<(), String> {
    edit(&a.db.lock().unwrap())?;
    let _ = a.handle.emit("tasks-changed", ());
    Ok(())
}

#[tauri::command]
pub async fn task_result_summary(app: State<'_, App>, id: i64, text: String) -> Result<(), String> {
    blocking(app, move |a| told(&a, |db| save_summary(db, id, &text))).await
}

/// `session`: o trabalho cujo PR vai para a tarefa dele.
#[tauri::command]
pub async fn task_result_pull(app: State<'_, App>, session: String) -> Result<(), String> {
    blocking(app, move |a| {
        told(&a, |db| {
            let task = sessions::get_session(db, &session)?.task_id.ok_or(ts!("Este trabalho não é de uma tarefa.", "This work does not belong to a task."))?;
            let pull = work::load(db, &session)?.pull.ok_or(ts!("Este trabalho ainda não tem PR.", "This work has no PR yet."))?;
            save_pull(db, task, &pull)
        })
    })
    .await
}

#[tauri::command]
pub async fn task_result_remove_pull(app: State<'_, App>, id: i64, url: String) -> Result<(), String> {
    blocking(app, move |a| told(&a, |db| remove_pull(db, id, &url))).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks;

    fn db() -> (Connection, i64) {
        let db = Connection::open_in_memory().unwrap();
        tasks::prepare(&db).unwrap();
        let id = tasks::add(&db, 1, "Login", "o pedido", None).unwrap();
        (db, id)
    }

    fn pull(number: u64, state: &str) -> PullRef {
        PullRef { provider: "github".into(), number, title: format!("PR {number}"), url: format!("https://example.com/pull/{number}"), state: state.into(), ..Default::default() }
    }

    #[test]
    fn o_resultado_nao_toca_na_descricao_e_nao_guarda_segredo() {
        let (db, id) = db();
        save_summary(&db, id, "  Troquei a senha.\nDB_PASSWORD=superSecreta123  ").unwrap();
        let t = tasks::list(&db).unwrap().remove(0);
        assert_eq!(t.notes, "o pedido");
        assert!(t.result.summary.starts_with("Troquei a senha.") && !t.result.summary.contains("superSecreta123"), "{}", t.result.summary);
        // Editar a tarefa, mudar de projeto e abrir o app de novo mantêm o que foi guardado.
        save_pull(&db, id, &pull(7, "open")).unwrap();
        tasks::update(&db, id, 2, "Outro", "outro pedido", None).unwrap();
        tasks::prepare(&db).unwrap();
        let t = tasks::list(&db).unwrap().remove(0);
        assert_eq!((t.result.pulls.len(), t.result.summary.is_empty()), (1, false));
        // Apagar o texto apaga o resumo e só ele.
        save_summary(&db, id, " ").unwrap();
        assert_eq!(get(&db, id).unwrap().pulls.len(), 1);
        assert!(save_summary(&db, id, &"a".repeat(SUMMARY_MAX + 1)).is_err());
        assert!(save_summary(&db, 99, "x").is_err());
    }

    #[test]
    fn uma_tarefa_guarda_mais_de_um_pr_e_nao_repete() {
        let (db, id) = db();
        save_pull(&db, id, &pull(1, "closed")).unwrap();
        save_pull(&db, id, &pull(2, "open")).unwrap();
        save_pull(&db, id, &pull(2, "merged")).unwrap();
        let of = || get(&db, id).unwrap().pulls.into_iter().map(|p| (p.number, p.state)).collect::<Vec<_>>();
        assert_eq!(of(), [(1, "closed".to_string()), (2, "merged".to_string())]);
        remove_pull(&db, id, "https://example.com/pull/1").unwrap();
        assert_eq!(of(), [(2, "merged".to_string())]);
        assert!(save_pull(&db, id, &PullRef { url: "javascript:alert(1)".into(), ..pull(3, "open") }).is_err());
    }

    #[test]
    fn so_acompanha_o_pr_que_a_pessoa_guardou() {
        let (db, id) = db();
        assert!(!follow(&db, id, &pull(1, "open")).unwrap());
        assert_eq!(get(&db, id).unwrap(), TaskResult::default());
        save_pull(&db, id, &pull(1, "open")).unwrap();
        assert!(!follow(&db, id, &pull(1, "open")).unwrap());
        assert!(follow(&db, id, &pull(1, "merged")).unwrap());
        assert_eq!(get(&db, id).unwrap().pulls[0].state, "merged");
    }

    #[test]
    fn continua_na_tarefa_depois_de_limpar_o_trabalho() {
        let (db, id) = db();
        sessions::prepare(&db).unwrap();
        db.execute("INSERT INTO ai_agent_sessions (id, project_id, agent, branch, base_branch, worktree_path, prompt, task_id, status, created_at, updated_at) VALUES ('s', 1, 'claude', 'b', 'main', '/x', '', ?1, 'done', 1, 1)", [id]).unwrap();
        save_pull(&db, id, &pull(5, "open")).unwrap();
        save_summary(&db, id, "Feito.").unwrap();
        // Ler o PR de novo pelo trabalho atualiza a tarefa.
        work::change(&db, "s", |w| w.pull = Some(pull(5, "merged"))).unwrap();
        assert_eq!(get(&db, id).unwrap().pulls[0].state, "merged");
        sessions::delete_session_db(&db, "s").unwrap();
        let r = get(&db, id).unwrap();
        assert_eq!((r.summary.as_str(), r.pulls[0].number), ("Feito.", 5));
    }
}
