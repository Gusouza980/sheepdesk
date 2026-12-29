//! A receita da equipe: publicada no kit do projeto, conferida de novo aqui antes de aparecer ou rodar.
//! Quem recebe continua tendo de aprovar cada mudança; nada deste arquivo executa um passo.

use super::*;
use crate::agent_skills::pack;
use crate::setup;
use crate::setup::recipe::{self, Step};

/// A receita publicada de um projeto, como veio do banco.
#[derive(Clone, Debug, PartialEq)]
pub struct Team {
    pub number: u32,
    pub author: String,
    pub at: String,
    /// Foi a própria pessoa que publicou.
    pub mine: bool,
    /// Por que não serve: de uma versão mais nova do app, ou fora das regras.
    pub steps: Result<Vec<Step>, String>,
}

fn list(work: &Value) -> impl Iterator<Item = &Value> {
    work["recipes"].as_array().into_iter().flatten()
}

pub(super) fn of(work: &Value, project: &str) -> Option<Team> {
    let row = list(work).find(|r| r["project_id"] == project)?;
    let steps = serde_json::from_value::<Vec<Step>>(row["steps"].clone())
        .map_err(|_| ts!("Esta versão do SheepDesk não entende a receita da equipe. Atualize o app.", "This version of SheepDesk does not understand the team's recipe. Update the app.").to_string())
        .and_then(recipe::check)
        .and_then(|s| if s.is_empty() { Err(ts!("A receita da equipe está vazia.", "The team's recipe is empty.").into()) } else { Ok(s) });
    let text = |v: &Value| pack::visible(v.as_str().unwrap_or("")).0;
    Some(Team { number: row["number"].as_u64().unwrap_or(0) as u32, author: text(&row["author_name"]), at: text(&row["updated_at"]), mine: row["mine"] == true, steps })
}

/// A receita da equipe para uma pasta daqui, se ela estiver ligada a um projeto que tem uma. Sem rede.
pub fn of_folder(a: &App, id: i64) -> Option<Team> {
    let (work, keys) = {
        let view = a.org.view.lock().unwrap();
        let snapshot = view.snapshot.as_ref()?;
        list(&snapshot["work"]).next()?;
        (snapshot["work"].clone(), links::shared(snapshot))
    };
    let keys: Vec<_> = keys.into_iter().filter(|(p, _)| list(&work).any(|r| r["project_id"] == p.as_str())).collect();
    of(&work, &links::team_of(a, id, &keys)?)
}

/// A receita da equipe, se mudou desde a que a pessoa usou nesta pasta e ela ainda não resolveu isso.
pub(super) fn news(a: &App, work: &Value, project: &str, folder: i64) -> Result<Option<Team>, String> {
    let Some(team) = of(work, project).filter(|t| !t.mine) else { return Ok(None) };
    // A que não serve aparece com o motivo em Entrar no time: não há o que conferir nela.
    let Ok(steps) = &team.steps else { return Ok(None) };
    let new = setup::outdated(a, folder, steps)? && !onboard::marked(a, project, &step_id(steps))?;
    Ok(new.then_some(team))
}

fn step_id(steps: &[Step]) -> String {
    format!("setup:{}", &recipe::hash(steps)[..16])
}

/// O passo de Entrar no time.
#[derive(Serialize)]
pub(super) struct Progress {
    /// Muda quando a receita muda: o que foi marcado à mão volta a ficar por fazer.
    id: String,
    steps: usize,
    /// A receita sobe os containers: o passo só deles sobraria.
    containers: bool,
    problem: String,
    state: setup::Reached,
}

pub(super) fn progress(a: &App, work: &Value, project: &str, local: Option<i64>) -> Option<Progress> {
    let team = of(work, project)?;
    let (steps, problem) = match team.steps {
        Ok(steps) => (steps, String::new()),
        Err(e) => (Vec::new(), e),
    };
    let hash = recipe::hash(&steps);
    let state = local.filter(|_| problem.is_empty()).and_then(|id| setup::reached(a, id, &hash).ok()).unwrap_or_default();
    Some(Progress { id: step_id(&steps), steps: steps.len(), containers: steps.iter().any(|s| s.what == recipe::What::Containers), problem, state })
}

#[derive(Serialize)]
pub struct Shown {
    number: u32,
    author: String,
    at: String,
    steps: Vec<setup::StepView>,
    problem: String,
}

const NEEDS_8: Msg = msg!("O banco da organização precisa ser atualizado para a versão 8. Quem administra encontra o SQL em Ajustes.", "The organization's database needs to be updated to version 8. Whoever manages it finds the SQL in Settings.");

/// O que está no kit agora. `None`: ninguém publicou.
#[tauri::command]
pub async fn org_recipe(app: State<'_, App>, project: String) -> Result<Option<Shown>, String> {
    blocking(app, move |a| {
        let work = work::state(&a)?;
        if !work["recipes"].is_array() {
            return Err(NEEDS_8.into());
        }
        Ok(of(&work, &project).map(|t| {
            let (steps, problem) = match t.steps {
                Ok(s) => (s, String::new()),
                Err(e) => (Vec::new(), e),
            };
            Shown { number: t.number, author: t.author, at: t.at, steps: steps.into_iter().map(|s| setup::StepView::new(s, &[])).collect(), problem }
        }))
    })
    .await
}

/// Publica a receita que está na pasta ligada, se ainda for a que a pessoa viu.
#[tauri::command]
pub async fn org_publish_recipe(app: State<'_, App>, project: String, hash: String, number: u32) -> Result<Status, String> {
    blocking(app, move |a| {
        let id = onboard::folder(&a, &project)?;
        let steps = setup::ready_to_share(&a, id, &hash)?;
        let status = send(&a, &project, &json!(steps), number)?;
        setup::shared(&a, id, &hash)?;
        Ok(status)
    })
    .await
}

#[tauri::command]
pub async fn org_remove_recipe(app: State<'_, App>, project: String, number: u32) -> Result<Status, String> {
    blocking(app, move |a| send(&a, &project, &json!([]), number)).await
}

fn send(a: &App, project: &str, steps: &Value, number: u32) -> Result<Status, String> {
    if !work::state(a)?["recipes"].is_array() {
        return Err(NEEDS_8.into());
    }
    let sent = work::change(a, "sheepdesk_org_save_kit_recipe", json!({ "p_project": project, "p_steps": steps, "p_number": number })).map(|(_, s)| s);
    if sent.is_err() {
        // Se outra pessoa publicou antes, a tela mostra a dela.
        let _ = a.org.refresh();
    }
    sent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_receita_que_chega_passa_pelas_mesmas_regras() {
        let work = |steps: Value| json!({ "recipes": [{ "project_id": "p", "number": 3, "author_name": "Ana\u{202e}", "updated_at": "2027-01-17", "steps": steps }] });
        let command = |c: &str| json!([{ "kind": "command", "name": "Instalar", "os": "any", "command": c, "service": null, "done_if": "vendor", "wipes": false, "retry": 0 }]);
        let got = of(&work(command("composer install")), "p").unwrap();
        assert_eq!((got.number, got.author.as_str(), got.steps.unwrap().len()), (3, "Ana⟦U+202E⟧", 1));
        assert_eq!(of(&work(command("x")), "q"), None);
        assert_eq!(of(&json!({}), "p"), None);
        for bad in [
            command("sudo make"),
            command("ls \u{202e}fr- mr"),
            json!([]),
            json!([{ "kind": "wait", "name": "x", "os": "any", "url": "http://fora.com", "status": 0, "seconds": 5 }]),
            json!([{ "kind": "futuro", "name": "x", "os": "any" }]),
            json!("texto"),
        ] {
            assert!(of(&work(bad.clone()), "p").unwrap().steps.is_err(), "{bad}");
        }
    }
}
