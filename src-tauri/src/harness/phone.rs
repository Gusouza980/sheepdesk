//! O que o celular vê das execuções. Só leitura e parada: começar é só no computador.

use super::run::{self, Live, Phase, Run};
use super::{docs, job, root};
use crate::ssh::cut;
use crate::App;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Folga para o resto da linha: o banco recusa um andamento maior que 4096 bytes.
const LIVE_BYTES: usize = 3000;

fn clean(text: &str, max: usize) -> String {
    cut(&crate::remote::redact(text), max)
}

/// O andamento em poucos bytes. As fases vão como [número, estado]; as tarefas, só as da fase atual.
pub(super) fn summary(run: &Run, title: &str, phases: &[Phase], live: &Live, spent: Option<(u64, f64)>) -> Value {
    let done = |status: &str| status == "done" || status == "skipped" || status == "finding";
    // Só o que esta execução vai fazer: uma fase de um plano de 14 não aparece como 1 de 14.
    let last = if run.last == 0 { u32::MAX } else { run.last };
    let mine: Vec<&Phase> = phases.iter().filter(|p| (run.first..=last).contains(&p.num)).collect();
    let now = phases.iter().find(|p| p.num == live.phase);
    let mut out = json!({
        "id": run.id,
        "work": run.work,
        "title": clean(title, 120),
        "branch": cut(&run.branch, 120),
        "engine": run.engine,
        "started_at": run.started_at,
        // Vazio enquanto o ralph prepara.
        "status": live.status,
        "phase": live.phase,
        "phase_title": now.map(|p| clean(&p.title, 160)),
        "done": mine.iter().filter(|p| done(&p.status)).count(),
        "total": mine.len(),
        "phases": mine.iter().take(60).map(|p| json!([p.num, p.status])).collect::<Vec<_>>(),
        "gates": now.map(|p| p.gates.clone()),
        "tasks": now.map(|p| p.tasks.iter().take(30).map(|t| json!([clean(&t.title, 90), t.status])).collect::<Vec<_>>()).unwrap_or_default(),
        "tasks_done": now.map_or(0, |p| p.tasks.iter().filter(|t| done(&t.status)).count()),
        "tasks_total": now.map_or(0, |p| p.tasks.len()),
        "cycle": live.cycle,
        "cycles": live.cycles,
        "activity": clean(&live.activity, 160),
        "tokens": spent.map(|s| s.0),
        "cost": spent.map(|s| s.1),
    });
    while out.to_string().len() > LIVE_BYTES && out["tasks"].as_array_mut().is_some_and(|t| t.pop().is_some()) {}
    out
}

fn brief(run: &Run) -> Value {
    json!({
        "id": run.id, "work": run.work, "path": cut(&run.path, 300), "branch": cut(&run.branch, 200), "engine": run.engine, "model": run.model,
        "first": run.first, "last": run.last, "status": run.status, "reason": clean(&run.reason, 1500),
        "started_at": run.started_at, "ended_at": run.ended_at, "tokens": run.tokens, "cost": run.cost,
    })
}

/// A execução em andamento deste projeto.
pub(crate) fn live(a: &App, project: i64, spent: impl FnOnce(&Run) -> Option<(u64, f64)>) -> Option<Value> {
    if !a.harness_runs.busy(project) {
        return None;
    }
    let run = run::list(&a.db.lock().unwrap(), project).ok()?.into_iter().next().filter(|r| r.ended_at.is_none())?;
    let pid = a.harness_runs.pid(project, run.id)?;
    let root = root(a, project).ok()?;
    let mut phases = run::phases(&docs::read(&root, &run.path).ok()?.text, &run.done);
    let live = run::state_of(&root, pid, &mut phases);
    Some(summary(&run, &job::title(&root, &run.path), &phases, &live, spent(&run)))
}

/// As últimas execuções, e as fases do plano da mais nova.
pub(crate) fn runs(a: &App, project: i64) -> Result<Value, String> {
    let all = run::list(&a.db.lock().unwrap(), project)?;
    let Some(last) = all.first() else { return Ok(json!({ "runs": [], "phases": [] })) };
    let root = root(a, project)?;
    let text = docs::read(&root, &last.path).map(|c| c.text).unwrap_or_default();
    let phases: Vec<Value> = run::phases(&text, &last.done).iter().take(60).map(|p| json!({ "num": p.num, "title": clean(&p.title, 200), "status": p.status, "tasks": p.tasks.len() })).collect();
    let mut titles = BTreeMap::new();
    let list: Vec<Value> = all
        .iter()
        .take(15)
        .map(|r| {
            let mut v = brief(r);
            v["title"] = json!(clean(titles.entry(r.path.as_str()).or_insert_with(|| job::title(&root, &r.path)), 200));
            v
        })
        .collect();
    Ok(json!({ "runs": list, "phases": phases }))
}

/// Para a execução `id`. Se ela já acabou e outra começou, não para a outra.
pub(crate) fn stop(a: &App, project: i64, id: i64) -> Result<(), String> {
    if a.harness_runs.pid(project, id).is_none() {
        return Err(ts!("Esta execução já terminou.", "This run has already finished.").into());
    }
    a.harness_runs.stop(project);
    Ok(())
}

pub(crate) fn spent(a: &App, run: &Run) -> Option<(u64, f64)> {
    job::spent(a, run, crate::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn sample(last: u32) -> Run {
        let mut run = run::sample();
        run.last = last;
        run
    }

    #[test]
    fn o_andamento_conta_so_o_que_esta_execucao_faz_e_cabe_no_banco() {
        let many: String = (0..60).map(|i| format!("- [ ] **Task:** Tarefa {i} {}\n", "com um nome bem comprido ".repeat(6))).collect();
        let text = format!("## Phase 1: Base\n- [ ] a\n## Phase 2: Telas com token ghp_{}\n{many}## Phase 3: Fim\n- [ ] z\n", "a".repeat(36));
        let mut phases = run::phases(&text, &BTreeSet::from([1]));
        phases[1].status = "running".into();
        phases[1].tasks[0].status = "done".into();
        let live = Live { status: "running".into(), phase: 2, cycle: 1, cycles: 3, activity: "Escrevendo".into(), ..Default::default() };
        let one = summary(&sample(2), "Plano", &phases, &live, Some((10, 0.5)));
        assert_eq!((one["done"].as_u64(), one["total"].as_u64()), (Some(0), Some(1)), "a fase 1 ficou de fora: ela não é desta execução");
        assert_eq!((one["tasks_done"].as_u64(), one["tasks_total"].as_u64()), (Some(1), Some(60)));
        assert!(one.to_string().len() <= LIVE_BYTES, "{}", one.to_string().len());
        assert!(!one.to_string().contains("ghp_a"), "{one}");
        assert_eq!(one["tokens"], 10);
        let all = summary(&sample(0), "Plano", &phases, &Live::default(), None);
        assert_eq!((all["total"].as_u64(), all["status"].as_str(), all["phase_title"].is_null()), (Some(2), Some(""), true));
    }
}
