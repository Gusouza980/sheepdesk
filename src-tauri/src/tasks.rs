//! Tarefas, ordem no kanban e tempo registrado.

use crate::git::Commit;
use crate::task_result::TaskResult;
use crate::work::IssueRef;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// Colunas do kanban: 0 a fazer, 1 em andamento, 2 em revisão, 3 concluído.
pub const DOING: i64 = 1;
pub const REVIEW: i64 = 2;
pub const DONE: i64 = 3;

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS tasks (
        id INTEGER PRIMARY KEY,
        project_id INTEGER NOT NULL,
        title TEXT NOT NULL,
        notes TEXT NOT NULL DEFAULT '',
        status INTEGER NOT NULL DEFAULT 0,
        position INTEGER NOT NULL DEFAULT 0,
        completed_at INTEGER
    );
    CREATE TABLE IF NOT EXISTS time_entries (
        id INTEGER PRIMARY KEY,
        task_id INTEGER NOT NULL,
        started_at INTEGER NOT NULL,
        ended_at INTEGER
    );";

/// Cria as tabelas e acrescenta colunas que bancos de versões anteriores não têm.
pub fn prepare(db: &Connection) -> Result<(), String> {
    db.execute_batch(SCHEMA).map_err(err)?;
    for column in ["branch", "base", "commits", "priority", "due_date", "origin", "result"] {
        match db.execute(&format!("ALTER TABLE tasks ADD COLUMN {column} TEXT"), []) {
            Err(e) if !e.to_string().contains("duplicate column") => return Err(err(e)),
            _ => {}
        }
    }
    match db.execute("ALTER TABLE tasks ADD COLUMN issue TEXT", []) {
        Ok(_) => find_issues(db),
        Err(e) if e.to_string().contains("duplicate column") => Ok(()),
        Err(e) => Err(err(e)),
    }
}

/// Antes desta coluna, só o formato do texto dizia que a tarefa veio de uma issue. Roda uma vez.
fn find_issues(db: &Connection) -> Result<(), String> {
    let found: Vec<(i64, IssueRef)> = {
        let mut stmt = db.prepare("SELECT id, title, notes FROM tasks WHERE title LIKE '#%' AND notes LIKE 'Issue: http%'").map_err(err)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).map_err(err)?;
        rows.filter_map(Result::ok).filter_map(|(id, title, notes)| Some((id, issue_in(&title, &notes)?))).collect()
    };
    found.iter().try_for_each(|(id, issue)| set_issue(db, *id, issue))
}

fn issue_in(title: &str, notes: &str) -> Option<IssueRef> {
    let (number, title) = title.strip_prefix('#')?.split_once(':')?;
    let url = notes.strip_prefix("Issue: ")?.split_whitespace().next()?;
    Some(IssueRef { number: number.parse().ok()?, title: title.trim().into(), url: url.into() })
}

/// Guarda de que issue a tarefa veio: editar o texto não muda quem o escreveu.
pub fn set_issue(db: &Connection, id: i64, issue: &IssueRef) -> Result<(), String> {
    let json = serde_json::to_string(issue).map_err(|e| e.to_string())?;
    db.execute("UPDATE tasks SET issue = ?2 WHERE id = ?1", params![id, json]).map(|_| ()).map_err(err)
}

pub fn from_issue(db: &Connection, id: i64) -> bool {
    db.query_row("SELECT issue IS NOT NULL FROM tasks WHERE id = ?1", [id], |r| r.get(0)).unwrap_or(false)
}

#[derive(Debug, Serialize)]
pub struct Task {
    pub id: i64,
    pub project_id: i64,
    pub title: String,
    pub notes: String,
    pub status: i64,
    /// Soma dos períodos já encerrados.
    pub seconds: i64,
    /// Início (epoch) do cronômetro, se estiver rodando nesta tarefa.
    pub running_since: Option<i64>,
    pub completed_at: Option<i64>,
    /// Branch criada ao iniciar a tarefa e os commits feitos nela.
    pub branch: Option<String>,
    pub commits: Vec<Commit>,
    /// Nível do achado de code review que originou a tarefa.
    pub priority: Option<String>,
    pub due_date: Option<String>,
    /// De onde veio, quando não foi do app ("celular").
    pub origin: Option<String>,
    /// A issue de onde a tarefa foi importada.
    pub issue: Option<IssueRef>,
    /// O que a pessoa guardou do trabalho feito: PRs e resumo.
    pub result: TaskResult,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

pub fn list(db: &Connection) -> Result<Vec<Task>, String> {
    let mut stmt = db
        .prepare(
            "SELECT t.id, t.project_id, t.title, t.notes, t.status,
                    COALESCE(SUM(e.ended_at - e.started_at), 0),
                    MAX(CASE WHEN e.ended_at IS NULL THEN e.started_at END),
                    t.completed_at, t.branch, t.commits, t.priority, t.due_date, t.origin, t.issue, t.result
             FROM tasks t LEFT JOIN time_entries e ON e.task_id = t.id
             GROUP BY t.id ORDER BY t.status, t.position, t.id",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Task {
                id: r.get(0)?,
                project_id: r.get(1)?,
                title: r.get(2)?,
                notes: r.get(3)?,
                status: r.get(4)?,
                seconds: r.get(5)?,
                running_since: r.get(6)?,
                completed_at: r.get(7)?,
                branch: r.get(8)?,
                commits: r.get::<_, Option<String>>(9)?.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default(),
                priority: r.get(10)?,
                due_date: r.get(11)?,
                origin: r.get(12)?,
                issue: r.get::<_, Option<String>>(13)?.and_then(|j| serde_json::from_str(&j).ok()),
                result: r.get::<_, Option<String>>(14)?.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default(),
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn title_of(title: &str) -> Result<&str, String> {
    let title = title.trim();
    if title.is_empty() { Err(ts!("Informe o título da tarefa", "Enter the task title").into()) } else { Ok(title) }
}

fn clean_due_date(due_date: Option<&str>) -> Option<&str> {
    due_date.map(str::trim).filter(|s| !s.is_empty())
}

pub fn add(db: &Connection, project_id: i64, title: &str, notes: &str, due_date: Option<&str>) -> Result<i64, String> {
    db.execute(
        "INSERT INTO tasks (project_id, title, notes, due_date, position)
         VALUES (?1, ?2, ?3, ?4, (SELECT COALESCE(MAX(position), 0) + 1 FROM tasks WHERE status = 0))",
        params![project_id, title_of(title)?, notes.trim(), clean_due_date(due_date)],
    )
    .map_err(err)?;
    Ok(db.last_insert_rowid())
}

/// Tarefa criada a partir de um achado de code review.
pub fn add_finding(db: &Connection, project_id: i64, title: &str, notes: &str, priority: &str) -> Result<i64, String> {
    let id = add(db, project_id, title, notes, None)?;
    db.execute("UPDATE tasks SET priority = ?2 WHERE id = ?1", params![id, priority]).map_err(err)?;
    Ok(id)
}

/// Tarefa criada pelo celular: prioridade (a mesma escala do code review) e a origem.
pub fn add_remote(db: &Connection, project_id: i64, title: &str, notes: &str, priority: Option<&str>, due_date: Option<&str>) -> Result<i64, String> {
    let id = add(db, project_id, title, notes, due_date)?;
    db.execute("UPDATE tasks SET priority = ?2, origin = 'celular' WHERE id = ?1", params![id, priority]).map_err(err)?;
    Ok(id)
}

/// O projeto de uma tarefa (se ela existir).
pub fn project_of(db: &Connection, id: i64) -> Option<i64> {
    db.query_row("SELECT project_id FROM tasks WHERE id = ?1", [id], |r| r.get(0)).optional().ok().flatten()
}

pub fn exists(db: &Connection, id: i64) -> bool {
    db.query_row("SELECT 1 FROM tasks WHERE id = ?1", [id], |_| Ok(())).optional().is_ok_and(|r| r.is_some())
}

pub fn update(db: &Connection, id: i64, project_id: i64, title: &str, notes: &str, due_date: Option<&str>) -> Result<(), String> {
    db.execute(
        "UPDATE tasks SET title = ?3, notes = ?4, due_date = ?5,
                branch = CASE WHEN project_id = ?2 THEN branch END,
                base = CASE WHEN project_id = ?2 THEN base END,
                commits = CASE WHEN project_id = ?2 THEN commits END,
                project_id = ?2
         WHERE id = ?1",
        params![id, project_id, title_of(title)?, notes, clean_due_date(due_date)],
    )
    .map(|_| ())
    .map_err(err)
}

/// Move para uma coluna, antes de `before` ou, sem ele, no fim.
pub fn move_to(db: &Connection, id: i64, status: i64, before: Option<i64>, now: i64) -> Result<(), String> {
    if !(0..=DONE).contains(&status) {
        return Err(ts!("Coluna inválida", "Invalid column").into());
    }
    if before == Some(id) {
        return Ok(());
    }
    let tx = db.unchecked_transaction().map_err(err)?;
    let mut column: Vec<i64> = {
        let mut stmt = tx
            .prepare("SELECT id FROM tasks WHERE status = ?1 AND id <> ?2 ORDER BY position, id")
            .map_err(err)?;
        let rows = stmt.query_map(params![status, id], |r| r.get(0)).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let index = before.and_then(|b| column.iter().position(|x| *x == b)).unwrap_or(column.len());
    column.insert(index, id);
    // Concluir guarda a data; sair de "concluído" a apaga.
    tx.execute(
        "UPDATE tasks SET status = ?2,
                completed_at = CASE WHEN ?2 = ?3 THEN COALESCE(completed_at, ?4) END
         WHERE id = ?1",
        params![id, status, DONE, now],
    )
    .map_err(err)?;
    for (position, task) in column.iter().enumerate() {
        tx.execute("UPDATE tasks SET position = ?2 WHERE id = ?1", params![task, position as i64])
            .map_err(err)?;
    }
    if status == DONE {
        tx.execute("UPDATE time_entries SET ended_at = ?2 WHERE task_id = ?1 AND ended_at IS NULL", params![id, now])
            .map_err(err)?;
    }
    tx.commit().map_err(err)
}

pub fn stop_timer(db: &Connection, now: i64) -> Result<(), String> {
    db.execute("UPDATE time_entries SET ended_at = ?1 WHERE ended_at IS NULL", [now])
        .map(|_| ())
        .map_err(err)
}

/// Para o cronômetro só se ele está nesta tarefa.
pub fn stop_timer_of(db: &Connection, id: i64, now: i64) -> Result<(), String> {
    db.execute("UPDATE time_entries SET ended_at = ?2 WHERE task_id = ?1 AND ended_at IS NULL", params![id, now]).map(|_| ()).map_err(err)
}

/// A coluna em que o cartão está.
pub fn status_of(db: &Connection, id: i64) -> Option<i64> {
    db.query_row("SELECT status FROM tasks WHERE id = ?1", [id], |r| r.get(0)).optional().ok().flatten()
}

pub fn timer_running(db: &Connection) -> bool {
    db.query_row("SELECT 1 FROM time_entries WHERE ended_at IS NULL", [], |_| Ok(()))
        .optional()
        .is_ok_and(|r| r.is_some())
}

/// Só um cronômetro por vez. Começar tira a tarefa de "a fazer" ou "concluído".
pub fn start_timer(db: &Connection, id: i64, now: i64) -> Result<(), String> {
    let status: i64 = db.query_row("SELECT status FROM tasks WHERE id = ?1", [id], |r| r.get(0)).map_err(err)?;
    if status == 0 || status == DONE {
        move_to(db, id, DOING, None, now)?;
    }
    run_timer(db, id, now)
}

/// Uma IA começou a trabalhar na tarefa. Sem `advance`, o cartão fica onde está.
pub fn begin(db: &Connection, id: i64, timer: bool, advance: bool, now: i64) -> Result<(), String> {
    let status: i64 = db.query_row("SELECT status FROM tasks WHERE id = ?1", [id], |r| r.get(0)).map_err(err)?;
    if advance && status != DOING {
        move_to(db, id, DOING, None, now)?;
    }
    let counting = db.query_row("SELECT 1 FROM time_entries WHERE task_id = ?1 AND ended_at IS NULL", [id], |_| Ok(())).optional().map_err(err)?.is_some();
    if timer && !counting { run_timer(db, id, now) } else { Ok(()) }
}

fn run_timer(db: &Connection, id: i64, now: i64) -> Result<(), String> {
    stop_timer(db, now)?;
    db.execute("INSERT INTO time_entries (task_id, started_at) VALUES (?1, ?2)", params![id, now])
        .map(|_| ())
        .map_err(err)
}

/// Corrige o total lançando um ajuste, sem apagar o que já foi registrado.
pub fn set_time(db: &Connection, id: i64, seconds: i64, now: i64) -> Result<(), String> {
    if seconds < 0 {
        return Err(ts!("O tempo não pode ser negativo", "The time cannot be negative").into());
    }
    let closed: i64 = db
        .query_row(
            "SELECT COALESCE(SUM(ended_at - started_at), 0) FROM time_entries WHERE task_id = ?1",
            [id],
            |r| r.get(0),
        )
        .map_err(err)?;
    if seconds != closed {
        db.execute(
            "INSERT INTO time_entries (task_id, started_at, ended_at) VALUES (?1, ?2, ?3)",
            params![id, now, now + seconds - closed],
        )
        .map_err(err)?;
    }
    Ok(())
}

/// Projeto, branch e commit de partida de uma tarefa.
pub fn branch_of(db: &Connection, id: i64) -> Result<(i64, Option<(String, String)>), String> {
    db.query_row("SELECT project_id, branch, base FROM tasks WHERE id = ?1", [id], |r| {
        let (branch, base): (Option<String>, Option<String>) = (r.get(1)?, r.get(2)?);
        Ok((r.get(0)?, branch.zip(base)))
    })
    .map_err(err)
}

pub fn set_branch(db: &Connection, id: i64, branch: &str, base: &str) -> Result<(), String> {
    db.execute("UPDATE tasks SET branch = ?2, base = ?3, commits = NULL WHERE id = ?1", params![id, branch, base])
        .map(|_| ())
        .map_err(err)
}

pub fn set_commits(db: &Connection, id: i64, commits: &[Commit]) -> Result<(), String> {
    let json = serde_json::to_string(commits).map_err(|e| e.to_string())?;
    db.execute("UPDATE tasks SET commits = ?2 WHERE id = ?1", params![id, json]).map(|_| ()).map_err(err)
}

pub fn delete(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM time_entries WHERE task_id = ?1", [id]).map_err(err)?;
    db.execute("DELETE FROM tasks WHERE id = ?1", [id]).map(|_| ()).map_err(err)
}

pub fn delete_of_project(db: &Connection, project_id: i64) -> Result<(), String> {
    db.execute("DELETE FROM time_entries WHERE task_id IN (SELECT id FROM tasks WHERE project_id = ?1)", [project_id])
        .map_err(err)?;
    db.execute("DELETE FROM tasks WHERE project_id = ?1", [project_id]).map(|_| ()).map_err(err)
}

/// Tempo de um projeto num dia. `day` é a posição do intervalo em `bounds`.
#[derive(Debug, Serialize, PartialEq)]
pub struct DayTime {
    pub day: usize,
    pub project_id: i64,
    pub seconds: i64,
}

/// Tempo registrado por dia e por projeto. `bounds` são os inícios dos dias no fuso de quem pede, mais o fim do último.
/// O cronômetro ligado conta até `now`. Um ajuste para menos não desconta: ele não diz de que dia tirar.
pub fn time_by_day(db: &Connection, bounds: &[i64], now: i64) -> Result<Vec<DayTime>, String> {
    let mut stmt = db
        .prepare(
            "SELECT t.project_id, SUM(MAX(0, MIN(COALESCE(e.ended_at, ?3), ?2) - MAX(e.started_at, ?1))) AS secs
             FROM time_entries e JOIN tasks t ON t.id = e.task_id
             WHERE e.started_at < ?2 AND COALESCE(e.ended_at, ?3) > ?1
             GROUP BY t.project_id HAVING secs > 0 ORDER BY t.project_id",
        )
        .map_err(err)?;
    let mut out = Vec::new();
    // No máximo cinco semanas: a tela pede duas.
    for (day, pair) in bounds.windows(2).take(35).enumerate() {
        let rows = stmt.query_map(params![pair[0], pair[1], now], |r| Ok(DayTime { day, project_id: r.get(0)?, seconds: r.get(1)? })).map_err(err)?;
        for row in rows {
            out.push(row.map_err(err)?);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_por_dia_e_projeto() {
        let db = Connection::open_in_memory().unwrap();
        prepare(&db).unwrap();
        let a = add(&db, 1, "a", "", None).unwrap();
        let b = add(&db, 2, "b", "", None).unwrap();
        let entry = |task: i64, from: i64, to: Option<i64>| {
            db.execute("INSERT INTO time_entries (task_id, started_at, ended_at) VALUES (?1, ?2, ?3)", params![task, from, to]).unwrap();
        };
        entry(a, 50, Some(150)); // atravessa o começo do primeiro dia
        entry(a, 180, Some(230)); // atravessa a virada
        entry(b, 120, Some(130));
        entry(b, 250, None); // cronômetro ligado
        entry(a, 260, Some(240)); // ajuste para menos
        entry(a, 900, Some(950)); // fora do período
        let day = |day, project_id, seconds| DayTime { day, project_id, seconds };
        assert_eq!(time_by_day(&db, &[100, 200, 300], 280).unwrap(), [day(0, 1, 70), day(0, 2, 10), day(1, 1, 30), day(1, 2, 30)]);
        assert!(time_by_day(&db, &[100], 280).unwrap().is_empty());
    }

    fn titles(db: &Connection, status: i64) -> Vec<String> {
        list(db).unwrap().into_iter().filter(|t| t.status == status).map(|t| t.title).collect()
    }

    #[test]
    fn kanban_e_cronometro() {
        let db = Connection::open_in_memory().unwrap();
        prepare(&db).unwrap();
        prepare(&db).unwrap();
        assert!(add(&db, 1, "  ", "", None).is_err());
        let a = add(&db, 1, "a", "detalhes", Some("2026-12-31")).unwrap();
        let b = add(&db, 1, "b", "", None).unwrap();
        let c = add(&db, 2, "c", "", None).unwrap();
        let created_a = list(&db).unwrap().into_iter().find(|t| t.id == a).unwrap();
        assert_eq!((created_a.notes.as_str(), created_a.due_date.as_deref()), ("detalhes", Some("2026-12-31")));

        move_to(&db, c, 0, Some(a), 0).unwrap();
        assert_eq!(titles(&db, 0), ["c", "a", "b"]);

        start_timer(&db, a, 100).unwrap();
        assert_eq!(titles(&db, DOING), ["a"]);
        start_timer(&db, b, 160).unwrap();
        let tasks = list(&db).unwrap();
        let find = |id| tasks.iter().find(|t| t.id == id).unwrap();
        assert_eq!((find(a).seconds, find(a).running_since), (60, None));
        assert_eq!(find(b).running_since, Some(160));

        // Concluir encerra o cronômetro.
        move_to(&db, b, DONE, None, 190).unwrap();
        assert!(!timer_running(&db));
        let done = list(&db).unwrap().into_iter().find(|t| t.id == b).unwrap();
        assert_eq!((done.seconds, done.completed_at), (30, Some(190)));
        move_to(&db, b, 2, None, 200).unwrap();
        assert!(list(&db).unwrap().iter().all(|t| t.completed_at.is_none()));

        set_time(&db, a, 10, 300).unwrap();
        assert_eq!(list(&db).unwrap().iter().find(|t| t.id == a).unwrap().seconds, 10);

        set_branch(&db, a, "task/a", "abc").unwrap();
        assert_eq!(branch_of(&db, a).unwrap(), (1, Some(("task/a".into(), "abc".into()))));
        set_commits(&db, a, &[Commit { hash: "1".into(), author: "x".into(), date: "d".into(), subject: "s".into() }]).unwrap();
        update(&db, a, 1, "a", "", Some("2026-12-25")).unwrap();
        let updated_a = list(&db).unwrap().into_iter().find(|t| t.id == a).unwrap();
        assert_eq!(updated_a.commits.len(), 1);
        assert_eq!(updated_a.due_date.as_deref(), Some("2026-12-25"));
        update(&db, a, 2, "a", "", None).unwrap();
        assert_eq!(branch_of(&db, a).unwrap(), (2, None));
        update(&db, a, 1, "a", "", None).unwrap();

        let found = add_finding(&db, 2, "achado", "notas", "urgente").unwrap();
        assert_eq!(list(&db).unwrap().iter().find(|t| t.id == found).unwrap().priority.as_deref(), Some("urgente"));
        delete(&db, found).unwrap();
        let phone = add_remote(&db, 2, "do celular", "", Some("alto"), None).unwrap();
        let t = list(&db).unwrap().into_iter().find(|t| t.id == phone).unwrap();
        assert_eq!((t.priority.as_deref(), t.origin.as_deref(), t.status), (Some("alto"), Some("celular"), 0));
        assert_eq!((project_of(&db, phone), project_of(&db, 99_999)), (Some(2), None));
        delete(&db, phone).unwrap();
        assert!(!exists(&db, found) && exists(&db, a));

        delete_of_project(&db, 1).unwrap();
        assert_eq!(titles(&db, 0), ["c"]);
        delete(&db, c).unwrap();
        assert!(list(&db).unwrap().is_empty());
    }

    #[test]
    fn a_issue_fica_na_tarefa_mesmo_editada() {
        let db = Connection::open_in_memory().unwrap();
        // Um banco de antes da coluna.
        db.execute_batch(SCHEMA).unwrap();
        db.execute_batch(
            "INSERT INTO tasks (id, project_id, title, notes) VALUES
             (1, 1, '#12: Corrigir login', 'Issue: https://example.com/12\n\nTexto de fora'),
             (2, 1, '#1 da lista', 'Issue: https://example.com/1'), (3, 1, 'minha', 'Issue: https://example.com/3')",
        )
        .unwrap();
        prepare(&db).unwrap();
        let of = |id| list(&db).unwrap().into_iter().find(|t| t.id == id).unwrap().issue;
        assert_eq!(of(1), Some(IssueRef { number: 12, title: "Corrigir login".into(), url: "https://example.com/12".into() }));
        assert_eq!((of(2), of(3)), (None, None));
        update(&db, 1, 1, "Outro título", "outro texto", None).unwrap();
        prepare(&db).unwrap();
        assert!(from_issue(&db, 1) && !from_issue(&db, 3) && !from_issue(&db, 99));
    }

    #[test]
    fn o_cartao_anda_quando_a_ia_comeca() {
        let db = Connection::open_in_memory().unwrap();
        prepare(&db).unwrap();
        let (a, b) = (add(&db, 1, "a", "", None).unwrap(), add(&db, 1, "b", "", None).unwrap());
        let of = |id| list(&db).unwrap().into_iter().find(|t| t.id == id).map(|t| (t.status, t.running_since)).unwrap();
        begin(&db, a, false, false, 10).unwrap();
        assert_eq!(of(a), (0, None));
        begin(&db, a, true, false, 10).unwrap();
        assert_eq!(of(a), (0, Some(10)));
        // Já contando: não recomeça.
        begin(&db, a, true, true, 20).unwrap();
        assert_eq!(of(a), (DOING, Some(10)));
        move_to(&db, b, 2, None, 30).unwrap();
        begin(&db, b, true, true, 40).unwrap();
        assert_eq!((of(b), of(a)), ((DOING, Some(40)), (DOING, None)));
    }
}
