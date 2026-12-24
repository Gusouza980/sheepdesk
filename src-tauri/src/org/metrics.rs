//! Métricas de fluxo: quanto um PR espera, quanto leva até o merge, quantas voltas dá e de que tamanho é.
//!
//! São do time, nunca de uma pessoa. O autor de cada PR só é usado para contar quantas pessoas há na
//! amostra e não sai desta parte do programa. Com poucos PRs, o número não diz nada; com poucas pessoas,
//! diria quem é: nos dois casos nada é mostrado. Nada é gravado, nem aqui nem na organização.

use super::flow::{each, Site};
use super::*;
use crate::forge_flow::{Listed, Sample};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

pub const MIN_PULLS: usize = 5;
pub const MIN_PEOPLE: usize = 3;
const FRESH: Duration = Duration::from_secs(1800);

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Flow {
    /// Menos de `MIN_PULLS` PRs mesclados no período.
    FewPulls,
    /// Menos de `MIN_PEOPLE` autores: um número aqui seria de alguém.
    FewPeople,
    Ok {
        pulls: usize,
        /// Segundos, o valor do meio. Vazio: poucos PRs receberam review de outra pessoa.
        first_review: Option<i64>,
        to_merge: i64,
        /// Quantos em cada cem PRs entraram sem ninguém pedir mudanças.
        no_changes: u32,
        /// Pedidos de mudança por PR, em média.
        rounds: f64,
        /// Linhas somadas e removidas, o valor do meio.
        lines: u64,
        /// Só os PRs mais recentes do período entraram na conta.
        partial: bool,
    },
}

fn median<T: Copy + Ord>(mut list: Vec<T>) -> Option<T> {
    list.sort_unstable();
    list.get(list.len().checked_sub(1)? / 2).copied()
}

pub fn flow(samples: &[&Sample], partial: bool) -> Flow {
    if samples.len() < MIN_PULLS {
        return Flow::FewPulls;
    }
    if samples.iter().map(|s| s.author.as_str()).collect::<HashSet<_>>().len() < MIN_PEOPLE {
        return Flow::FewPeople;
    }
    let reviewed: Vec<i64> = samples.iter().filter_map(|s| s.first_review).collect();
    let n = samples.len();
    Flow::Ok {
        pulls: n,
        first_review: if reviewed.len() >= MIN_PULLS { median(reviewed) } else { None },
        to_merge: median(samples.iter().map(|s| s.to_merge).collect()).unwrap_or(0),
        no_changes: (samples.iter().filter(|s| s.rounds == 0).count() * 100 / n) as u32,
        rounds: (samples.iter().map(|s| s.rounds).sum::<u64>() as f64 * 10.0 / n as f64).round() / 10.0,
        lines: median(samples.iter().map(|s| s.lines).collect()).unwrap_or(0),
        partial,
    }
}

type Read = (Instant, Arc<Listed<Sample>>);
/// Por organização, projeto e período, só enquanto o app está aberto.
static CACHE: LazyLock<Mutex<HashMap<(String, i64), Read>>> = LazyLock::new(Default::default);

fn samples(a: &App, p: &TeamProject, days: i64) -> Result<Arc<Listed<Sample>>, String> {
    let key = (format!("{}:{}", p.id, p.key), days);
    if let Some((_, list)) = CACHE.lock().unwrap().get(&key).filter(|(at, _)| at.elapsed() < FRESH) {
        return Ok(list.clone());
    }
    let list = Arc::new(Site::roomy(a, p)?.ask(|c, o, n| c.samples(o, n, crate::now() - days * 86_400))?);
    let mut cache = CACHE.lock().unwrap();
    cache.retain(|_, (at, _)| at.elapsed() < FRESH);
    cache.insert(key, (Instant::now(), list.clone()));
    Ok(list)
}

#[derive(Serialize)]
pub struct ProjectFlow {
    project: String,
    flow: Option<Flow>,
    error: Option<String>,
}

#[derive(Serialize)]
pub struct Metrics {
    /// Os projetos pedidos, juntos.
    all: Flow,
    projects: Vec<ProjectFlow>,
}

/// `projects`: os de um time ou os escolhidos. Só os que esta conta vê entram.
#[tauri::command]
pub async fn org_flow(app: State<'_, App>, projects: Vec<String>, days: i64) -> Result<Metrics, String> {
    blocking(app, move |a| {
        if ![14, 30, 90].contains(&days) {
            return Err(ts!("Período inválido", "Invalid period").into());
        }
        let wanted: Vec<TeamProject> = team_projects(&a)?.into_iter().filter(|p| projects.contains(&p.id)).collect();
        let read = each(&wanted, |p| (p.id.clone(), samples(&a, p, days)));
        let good: Vec<&Arc<Listed<Sample>>> = read.iter().filter_map(|(_, r)| r.as_ref().ok()).collect();
        let together: Vec<&Sample> = good.iter().flat_map(|l| &l.items).collect();
        Ok(Metrics {
            all: flow(&together, good.iter().any(|l| l.more)),
            projects: read
                .iter()
                .map(|(id, r)| ProjectFlow {
                    project: id.clone(),
                    flow: r.as_ref().ok().map(|l| flow(&l.items.iter().collect::<Vec<_>>(), l.more)),
                    error: r.as_ref().err().cloned(),
                })
                .collect(),
        })
    })
    .await
}

#[cfg(test)]
#[path = "metrics_tests.rs"]
mod tests;
