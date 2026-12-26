//! Liga a execução das fases ao trabalho: uma branch executada na pasta do projeto é um trabalho como os
//! outros, com revisão e PR. Aqui também se lê o que a execução gastou.

use super::run::{self, Run};
use super::{docs, logs, security, talk};
use crate::ai_sessions::{self as sessions, AiSessionRecord};
use crate::git::Repo;
use crate::runner::Runner;
use crate::work::{self, Check, IssueRef};
use crate::App;
use rusqlite::{params, Connection};
use std::path::Path;

fn feature(path: &str) -> Option<&str> {
    path.strip_prefix(".spec/features/")?.split('/').next()
}

/// A tarefa e a issue de onde veio este plano.
pub fn origin(db: &Connection, project: i64, path: &str) -> Result<(Option<i64>, Option<IssueRef>), String> {
    let Some(slug) = feature(path) else { return Ok((None, None)) };
    let found = talk::list(db, project)?.into_iter().find(|t| t.feature == slug && (t.task_id.is_some() || t.issue.is_some()));
    Ok(found.map_or((None, None), |t| (t.task_id, t.issue)))
}

pub fn title(root: &Path, path: &str) -> String {
    if path == security::SURFACE {
        return ts!("Auditoria de segurança", "Security audit").into();
    }
    if path == security::FIXES {
        return ts!("Correções de segurança", "Security fixes").into();
    }
    let named = feature(path).and_then(|slug| docs::features(root).into_iter().find(|f| f.slug == slug)).map(|f| f.title);
    named.unwrap_or_else(|| ts!("Plano do projeto", "Project plan").into())
}

/// O trabalho desta branch na pasta do projeto: o que já existe, ou um novo se ele já foi entregue.
pub fn adopt(db: &Connection, project: i64, dir: &str, title: &str, run: &Run) -> Result<String, String> {
    let (task, issue) = origin(db, project, &run.path)?;
    let ids: Vec<String> = {
        let mut stmt = db.prepare("SELECT id FROM ai_agent_sessions WHERE project_id = ?1 AND branch = ?2 AND worktree_path = ?3 ORDER BY created_at DESC, id DESC").map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![project, run.branch, dir], |r| r.get(0)).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?
    };
    for id in ids {
        let delivered = sessions::get_session(db, &id)?.status == "merged" || work::load(db, &id)?.pull.is_some_and(|p| p.state == "merged");
        if !delivered {
            db.execute("UPDATE ai_agent_sessions SET agent = ?2, model = ?3, task_id = COALESCE(task_id, ?4) WHERE id = ?1", params![id, run.engine, run.model, task]).map_err(|e| e.to_string())?;
            sessions::set_status(db, &id, "running")?;
            work::change(db, &id, |w| {
                w.plan.clone_from(&run.path);
                w.issue = w.issue.take().or(issue);
            })?;
            return Ok(id);
        }
    }
    if run.base.is_empty() || run.base == run.branch {
        return Ok(String::new());
    }
    let now = sessions::now_unix();
    let session = AiSessionRecord {
        id: sessions::next_session_id(),
        project_id: project,
        agent: run.engine.clone(),
        model: run.model.clone(),
        branch: run.branch.clone(),
        base_branch: run.base.clone(),
        worktree_path: dir.into(),
        prompt: title.into(),
        // O acesso total é só do ralph: abrir a IA depois, para corrigir algo, volta a pedir permissão.
        permission_mode: "default".into(),
        task_id: task,
        status: "running".into(),
        created_at: now,
        updated_at: now,
        arena_id: None,
    };
    sessions::insert_session(db, &session)?;
    work::change(db, &session.id, |w| {
        w.plan.clone_from(&run.path);
        w.issue = issue;
    })?;
    Ok(session.id)
}

/// Os testes que o ralph acabou de rodar valem para o código que ele deixou no commit.
pub fn tests(logs: &Path, run: &Run, dir: &str) -> Option<Check> {
    if run.status != "done" || !run.tested {
        return None;
    }
    let repo = Repo::at(Runner::Native, dir.into());
    let code = work::code_of(&repo, dir).ok().filter(|c| *c == run.end_commit)?;
    let label = if run.test_cmd.is_empty() { run::test_command(Path::new(dir)) } else { run.test_cmd.clone() };
    Some(Check { label, ok: true, output: work::tidy_output(&run::last_test(logs, run.id)), code, at: sessions::now_unix(), ..Default::default() })
}

/// Chamado uma vez, quando a execução termina.
pub fn finish(a: &App, run: &Run) {
    let session = sessions::get_session(&a.db.lock().unwrap(), &run.work);
    if let Ok(s) = session {
        let check = tests(&logs(a), run, &s.worktree_path);
        let db = a.db.lock().unwrap();
        let _ = sessions::set_status(&db, &s.id, if run.status == "done" { "done" } else { "waiting" });
        if let Some(check) = check {
            let _ = work::change(&db, &s.id, |w| w.tests = Some(check));
        }
    }
    measure(a, run.clone());
}

/// Como começam os pedidos do ralph nesta versão. Outra conversa na mesma pasta não entra na conta.
pub fn asked_by_ralph(first: &str) -> bool {
    first.starts_with("RALPH_VERIFY") || first.starts_with("RALPH_SECURITY_") || first.starts_with(pt!("Voce e um desenvolvedor senior "))
}

pub fn spent(a: &App, run: &Run, until: i64) -> Option<(u64, f64)> {
    let dir: String = a.db.lock().unwrap().query_row("SELECT path FROM projects WHERE id = ?1", [run.project_id], |r| r.get(0)).ok()?;
    Some(crate::ai_usage::spent_in(&dir, run.started_at, until, asked_by_ralph))
}

/// Lê o que as sessões desta execução gastaram e guarda: o histórico das IAs pode ser apagado depois.
pub fn measure(a: &App, mut run: Run) -> Run {
    let Some(end) = run.ended_at else { return run };
    let Some((tokens, cost)) = spent(a, &run, end) else { return run };
    (run.tokens, run.cost) = (Some(tokens as i64), Some(cost));
    let _ = run::set_spent(&a.db.lock().unwrap(), run.id, tokens, cost);
    run
}
