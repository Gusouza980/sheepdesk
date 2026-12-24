//! O daily do time: a pessoa escreve (ou edita um rascunho) e publica. Nada sai sozinho.
//!
//! O rascunho usa o que o resumo do dia já junta, só dos projetos que o time escolhido vê, e sem tempo,
//! contagem, uso de IA nem o que outra pessoa fez.

use super::work::{self, incoming, outgoing};
use super::*;
use crate::digest::{Digest, Kind};
use std::collections::HashMap;

/// Os nomes dos projetos que o time vê: os dele e os de toda a organização.
fn visible_to(snapshot: &Value, team: &str) -> Vec<(String, String, String)> {
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    snapshot["projects"].as_array().into_iter().flatten()
        .filter(|p| p["everyone"] == true || p["teams"].as_array().is_some_and(|t| t.iter().any(|x| x == team)))
        .map(|p| (text(&p["id"]), text(&p["repo_key"]), text(&p["name"])))
        .collect()
}

/// `names`: id local -> nome na organização. O que não estiver aqui não entra.
fn draft(d: &Digest, names: &HashMap<i64, String>) -> String {
    let mut yesterday: Vec<String> = Vec::new();
    for c in &d.yesterday.commits {
        if let Some(name) = names.get(&c.project) {
            yesterday.extend(c.subjects.iter().map(|s| format!("- {name}: {s}")));
        }
    }
    for t in d.yesterday.tasks.iter().filter(|t| t.done) {
        if let Some(name) = names.get(&t.project) {
            yesterday.push(format!("- {name}: {}", t.title));
        }
    }
    let mut today: Vec<String> = Vec::new();
    for t in d.yesterday.tasks.iter().filter(|t| !t.done) {
        if let Some(name) = names.get(&t.project) {
            today.push(format!("- {name}: {}", t.title));
        }
    }
    for i in &d.need.items {
        let Some(name) = names.get(&i.project) else { continue };
        today.push(match i.kind {
            Kind::TaskOverdue | Kind::TaskToday => format!("- {name}: {}", i.title),
            Kind::Review => tr!("- {name}: revisar \"{}\"", "- {name}: review \"{}\"", i.title),
            Kind::PullBlocked => tr!("- {name}: ajustar \"{}\"", "- {name}: fix \"{}\"", i.title),
            // Aprovação e fim de tarefa da IA, mudanças locais e o resto não dizem respeito ao time.
            _ => continue,
        });
    }
    let mut out = String::new();
    for (title, mut lines) in [(ts!("Ontem", "Yesterday"), yesterday), (ts!("Hoje", "Today"), today)] {
        let mut seen = std::collections::HashSet::new();
        lines.retain(|l| seen.insert(l.clone()));
        lines.truncate(12);
        if !lines.is_empty() {
            out.push_str(&format!("{title}:\n{}\n\n", lines.join("\n")));
        }
    }
    outgoing(&out).0.chars().take(4000).collect()
}

#[derive(Serialize)]
pub struct Drafted {
    day: String,
    body: String,
}

#[tauri::command]
pub async fn org_daily_draft(app: State<'_, App>, team: String) -> Result<Drafted, String> {
    blocking(app, move |a| {
        work::state(&a)?;
        let projects = a.org.view.lock().unwrap().snapshot.as_ref().map(|s| visible_to(s, &team)).unwrap_or_default();
        let keys: Vec<(String, String)> = projects.iter().map(|(id, key, _)| (id.clone(), key.clone())).collect();
        let mut names = HashMap::new();
        for (local, (_, _, name)) in links::local(&a, &keys)?.iter().zip(&projects) {
            // A pasta ligada que é de outro repositório fica de fora: pode ser um projeto pessoal.
            for id in local.same() {
                names.insert(id, name.clone());
            }
        }
        let digest = if names.is_empty() { None } else { Some(crate::digest::collect(&a, false)?) };
        let day = match &digest {
            Some(d) => d.day.clone(),
            None => crate::digest::Clock::now()?.day,
        };
        Ok(Drafted { day, body: digest.map(|d| draft(&d, &names)).unwrap_or_default() })
    })
    .await
}

#[derive(Serialize)]
pub struct Published {
    /// Falso: algo com cara de segredo foi trocado e nada saiu. A pessoa confere e publica de novo.
    sent: bool,
    body: String,
    blockers: String,
}

fn ready(body: &str, blockers: &str) -> (Published, bool) {
    let ((body, a), (blockers, b)) = (outgoing(body), outgoing(blockers));
    (Published { sent: !a && !b, body, blockers }, a || b)
}

#[tauri::command]
pub async fn org_daily_publish(app: State<'_, App>, team: String, day: String, body: String, blockers: String) -> Result<Published, String> {
    blocking(app, move |a| {
        let (out, hidden) = ready(&body, &blockers);
        if !hidden {
            work::ask(&a, "sheepdesk_org_publish_daily", json!({ "p_team": team, "p_day": day, "p_body": out.body, "p_blockers": out.blockers }))?;
        }
        Ok(out)
    })
    .await
}

#[tauri::command]
pub async fn org_daily_delete(app: State<'_, App>, id: String) -> Result<(), String> {
    blocking(app, move |a| work::ask(&a, "sheepdesk_org_delete_daily", json!({ "p_daily": id })).map(|_| ())).await
}

/// Os dailies de um dia, lidos agora. Não ficam em disco.
#[tauri::command]
pub async fn org_dailies(app: State<'_, App>, day: String) -> Result<Value, String> {
    blocking(app, move |a| {
        work::state(&a)?;
        let mut list = work::ask(&a, "sheepdesk_org_dailies", json!({ "p_day": day }))?;
        incoming(&mut list);
        Ok(list)
    })
    .await
}

#[cfg(test)]
#[path = "daily_tests.rs"]
mod tests;
