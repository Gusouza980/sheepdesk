//! Relatório automático de horas trabalhadas, commits e sessões de IA (Timesheet).

use crate::git::Commit;
use crate::{blocking, db, git, now, App};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashMap;
use tauri::State;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TimesheetTask {
    pub id: i64,
    pub title: String,
    pub status: i64,
    pub seconds: i64,
    pub due_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TimesheetProject {
    pub project_id: i64,
    pub project_name: String,
    pub workspace: String,
    pub total_seconds: i64,
    pub tasks: Vec<TimesheetTask>,
    pub commits_count: usize,
    pub recent_commits: Vec<String>,
    pub ai_sessions_count: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TimesheetReport {
    pub days: u32,
    pub since: i64,
    pub until: i64,
    pub total_seconds: i64,
    pub total_commits: usize,
    pub total_ai_sessions: usize,
    pub projects: Vec<TimesheetProject>,
    pub markdown: String,
    pub csv: String,
}

fn format_hours(seconds: i64) -> String {
    let mins = (seconds.max(0)) / 60;
    let h = mins / 60;
    let m = mins % 60;
    if h > 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{m}m")
    }
}

fn csv_escape(cell: &str) -> String {
    if cell.contains([',', '"', '\n', '\r']) {
        let escaped = cell.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        cell.to_string()
    }
}

fn table_exists(db: &Connection, name: &str) -> bool {
    db.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [name],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0)
        > 0
}

pub fn build_report_from_db(
    db: &Connection,
    days: u32,
    since: i64,
    until: i64,
    project_id: Option<i64>,
    commits_by_project: &HashMap<i64, Vec<Commit>>,
) -> Result<TimesheetReport, String> {
    let all_projects = db::list(db)?;
    let selected: Vec<db::Project> = all_projects
        .into_iter()
        .filter(|p| project_id.is_none_or(|pid| p.id == pid))
        .collect();

    let has_tasks = table_exists(db, "tasks") && table_exists(db, "time_entries");
    let has_sessions = table_exists(db, "ai_agent_sessions");

    let mut report_projects = Vec::with_capacity(selected.len());
    let mut total_seconds = 0i64;
    let mut total_commits = 0usize;
    let mut total_ai_sessions = 0usize;

    for proj in selected {
        let mut proj_tasks = Vec::new();
        let mut proj_seconds = 0i64;

        if has_tasks {
            let mut stmt = db
                .prepare(
                    "SELECT t.id, t.title, t.status, t.due_date,
                            COALESCE(SUM(MAX(0, MIN(COALESCE(e.ended_at, ?2), ?2) - MAX(e.started_at, ?1))), 0) AS secs
                     FROM tasks t
                     JOIN time_entries e ON e.task_id = t.id
                     WHERE t.project_id = ?3
                       AND e.started_at <= ?2
                       AND COALESCE(e.ended_at, ?2) >= ?1
                     GROUP BY t.id
                     HAVING secs > 0
                     ORDER BY secs DESC, t.id ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![since, until, proj.id], |r| {
                    Ok(TimesheetTask {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        status: r.get(2)?,
                        due_date: r.get(3)?,
                        seconds: r.get(4)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            for item in rows {
                let task = item.map_err(|e| e.to_string())?;
                proj_seconds += task.seconds;
                proj_tasks.push(task);
            }
        }

        let ai_sessions_count: usize = if has_sessions {
            db.query_row(
                "SELECT COUNT(*) FROM ai_agent_sessions WHERE project_id = ?1 AND created_at >= ?2 AND created_at <= ?3",
                params![proj.id, since, until],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as usize
        } else {
            0
        };

        let commits = commits_by_project.get(&proj.id).map(Vec::as_slice).unwrap_or(&[]);
        let commits_count = commits.len();
        let recent_commits: Vec<String> = commits
            .iter()
            .take(8)
            .map(|c| format!("{} {} ({})", c.hash, c.subject, c.date))
            .collect();

        total_seconds += proj_seconds;
        total_commits += commits_count;
        total_ai_sessions += ai_sessions_count;

        report_projects.push(TimesheetProject {
            project_id: proj.id,
            project_name: proj.name,
            workspace: proj.workspace,
            total_seconds: proj_seconds,
            tasks: proj_tasks,
            commits_count,
            recent_commits,
            ai_sessions_count,
        });
    }

    report_projects.sort_by(|a, b| {
        b.total_seconds
            .cmp(&a.total_seconds)
            .then_with(|| b.commits_count.cmp(&a.commits_count))
            .then_with(|| a.project_name.to_lowercase().cmp(&b.project_name.to_lowercase()))
    });

    let mut md = String::new();
    md.push_str(&tr!("# Timesheet — Últimos {days} dias\n\n", "# Timesheet — Last {days} days\n\n"));
    md.push_str(&tr!(
        "- **Horas registradas:** {} ({:.2}h)\n- **Commits:** {}\n- **Sessões de IA:** {}\n\n", "- **Recorded hours:** {} ({:.2}h)\n- **Commits:** {}\n- **AI sessions:** {}\n\n",
        format_hours(total_seconds),
        (total_seconds as f64) / 3600.0,
        total_commits,
        total_ai_sessions
    ));

    let mut csv = String::from("project,workspace,task,hours,seconds,commits,ai_sessions\n");

    for p in &report_projects {
        if p.total_seconds == 0 && p.commits_count == 0 && p.ai_sessions_count == 0 {
            continue;
        }
        md.push_str(&format!(
            "## {} ({})\n",
            p.project_name, p.workspace
        ));
        md.push_str(&tr!(
            "- Tempo: **{}** | Commits: **{}** | Sessões IA: **{}**\n", "- Time: **{}** | Commits: **{}** | AI sessions: **{}**\n",
            format_hours(p.total_seconds),
            p.commits_count,
            p.ai_sessions_count
        ));
        if p.tasks.is_empty() {
            csv.push_str(&format!(
                "{},{},{},{:.2},{},{},{}\n",
                csv_escape(&p.project_name),
                csv_escape(&p.workspace),
                csv_escape(ts!("(sem tarefa cronometrada)", "(no timed task)")),
                (p.total_seconds as f64) / 3600.0,
                p.total_seconds,
                p.commits_count,
                p.ai_sessions_count
            ));
        } else {
            md.push_str(ts!("- **Tarefas:**\n", "- **Tasks:**\n"));
            for (idx, t) in p.tasks.iter().enumerate() {
                let due = t.due_date.as_deref().filter(|d| !d.is_empty()).map(|d| tr!(" · prazo {d}", " · due {d}")).unwrap_or_default();
                md.push_str(&format!("  - {} — **{}**{due}\n", t.title, format_hours(t.seconds)));
                csv.push_str(&format!(
                    "{},{},{},{:.2},{},{},{}\n",
                    csv_escape(&p.project_name),
                    csv_escape(&p.workspace),
                    csv_escape(&t.title),
                    (t.seconds as f64) / 3600.0,
                    t.seconds,
                    if idx == 0 { p.commits_count } else { 0 },
                    if idx == 0 { p.ai_sessions_count } else { 0 }
                ));
            }
        }
        if !p.recent_commits.is_empty() {
            md.push_str(ts!("- **Commits recentes:**\n", "- **Recent commits:**\n"));
            for c in &p.recent_commits {
                md.push_str(&format!("  - `{c}`\n"));
            }
        }
        md.push('\n');
    }

    Ok(TimesheetReport {
        days,
        since,
        until,
        total_seconds,
        total_commits,
        total_ai_sessions,
        projects: report_projects,
        markdown: md,
        csv,
    })
}

#[tauri::command]
pub async fn timesheet_report(
    app: State<'_, App>,
    days: u32,
    project_id: Option<i64>,
) -> Result<TimesheetReport, String> {
    blocking(app, move |a| {
        let days = days.clamp(1, 365);
        let until = now();
        let since = until.saturating_sub(i64::from(days) * 86_400);
        let projects: Vec<db::Project> = {
            let db = a.db.lock().unwrap();
            db::list(&db)?
        };
        let mut commits_by_project: HashMap<i64, Vec<Commit>> = HashMap::new();
        for p in projects {
            if project_id.is_some_and(|pid| p.id != pid) {
                continue;
            }
            if let Ok(loaded) = a.load(&p, false) {
                if let Ok(repo) = git::locate(&loaded.location) {
                    if let Ok(Some(root)) = repo.at_root() {
                        if let Ok(commits) = root.commits_since(since, 100) {
                            commits_by_project.insert(p.id, commits);
                        }
                    }
                }
            }
        }
        let db = a.db.lock().unwrap();
        build_report_from_db(&db, days, since, until, project_id, &commits_by_project)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agrega_horas_commits_markdown_e_csv() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE projects (id INTEGER PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE, port_overrides TEXT NOT NULL DEFAULT '{}', workspace TEXT NOT NULL DEFAULT 'Pessoal');",
        )
        .unwrap();
        crate::tasks::prepare(&db).unwrap();
        crate::ai_sessions::prepare(&db).unwrap();

        let pid = db::add(&db, "API \"Core\", V1", "/tmp/api-core").unwrap();
        db.execute(
            "INSERT INTO tasks (id, project_id, title, status, position) VALUES (1, ?1, 'Corrigir \"auth\", urgente', 1, 0)",
            [pid],
        )
        .unwrap();
        // Periodo [1000, 2000]: entrada começou em 800 e terminou em 1600 -> interseção [1000, 1600] = 600s.
        db.execute(
            "INSERT INTO time_entries (task_id, started_at, ended_at) VALUES (1, 800, 1600)",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO ai_agent_sessions (id, project_id, agent, branch, base_branch, worktree_path, created_at, updated_at) VALUES ('s1', ?1, 'claude', 'feat/x', 'main', '/tmp/wt', 1500, 1500)",
            [pid],
        )
        .unwrap();

        let mut commits = HashMap::new();
        commits.insert(
            pid,
            vec![Commit {
                hash: "abc1234".into(),
                author: "Dev".into(),
                date: "2026-12-16".into(),
                subject: "feat: login".into(),
            }],
        );

        let rep = build_report_from_db(&db, 7, 1000, 2000, None, &commits).unwrap();
        assert_eq!(rep.total_seconds, 600);
        assert_eq!(rep.total_commits, 1);
        assert_eq!(rep.total_ai_sessions, 1);
        assert!(rep.markdown.contains("Corrigir \"auth\", urgente"));
        assert!(rep.csv.contains("\"API \"\"Core\"\", V1\""));
        assert!(rep.csv.contains("\"Corrigir \"\"auth\"\", urgente\""));
    }
}
