//! O que o time combinou sobre revisão, lido do último estado da organização: quem revisa, o
//! pré-review e as regras de cada projeto.

use super::*;

/// Como um projeto é revisado, já com o padrão da organização aplicado.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Policy {
    /// "anyone", "leads" ou "codeowners".
    pub reviewers: String,
    /// "off", "recommended" ou "required".
    pub pre_review: String,
    /// "none" ou o nível a partir do qual um apontamento aberto impede pedir revisão.
    pub block_severity: String,
    pub max_lines: Option<u32>,
    /// Quem usa este computador pode dar o veredito, pelo papel. (Por pasta, quem diz é o CODEOWNERS.)
    pub can_review: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Policy { reviewers: "anyone".into(), pre_review: "recommended".into(), block_severity: "none".into(), max_lines: None, can_review: true }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TeamProject {
    pub id: String,
    pub name: String,
    pub key: String,
    pub clone_url: String,
    pub policy: Policy,
    /// As regras ligadas que valem aqui: as da organização e as do projeto.
    pub rules: Vec<String>,
}

fn read(snapshot: &Value, me: &str) -> Vec<TeamProject> {
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let role = list(&snapshot["members"]).iter().find(|m| m["user_id"] == me).map(|m| text(&m["role"])).unwrap_or_default();
    let leading: Vec<String> = list(&snapshot["teams"]).iter().filter(|t| list(&t["members"]).iter().any(|m| m["user_id"] == me && m["role"] == "lead")).map(|t| text(&t["id"])).collect();
    let review = &snapshot["review"];
    let settings = list(&review["settings"]);
    let rules = list(&review["rules"]);
    list(&snapshot["projects"])
        .iter()
        .map(|p| {
            let own = |v: &&Value| v["project_id"] == p["id"];
            let shared = |v: &&Value| v["project_id"].is_null();
            let mut policy = Policy::default();
            if let Some(s) = settings.iter().find(own).or_else(|| settings.iter().find(shared)) {
                policy.reviewers = text(&s["reviewers"]);
                policy.pre_review = text(&s["pre_review"]);
                policy.block_severity = text(&s["block_severity"]);
                policy.max_lines = s["max_lines"].as_u64().map(|n| n as u32);
            }
            policy.can_review = policy.reviewers != "leads" || role == "admin" || role == "lead" || list(&p["teams"]).iter().any(|t| leading.iter().any(|l| t == l.as_str()));
            TeamProject {
                id: text(&p["id"]),
                name: text(&p["name"]),
                key: text(&p["repo_key"]),
                clone_url: text(&p["clone_url"]),
                policy,
                rules: rules.iter().filter(|r| r["active"] == true && (own(r) || shared(r))).map(|r| text(&r["body"])).collect(),
            }
        })
        .collect()
}

fn known(a: &App) -> Vec<TeamProject> {
    let me = a.org.config().user_id;
    a.org.view.lock().unwrap().snapshot.as_ref().map(|s| read(s, &me)).unwrap_or_default()
}

/// Os projetos da organização ao alcance desta conta.
pub fn team_projects(a: &App) -> Result<Vec<TeamProject>, String> {
    if a.org.view.lock().unwrap().snapshot.is_none() {
        return Err(SIGNED_OUT.into());
    }
    Ok(known(a))
}

/// O projeto da equipe de uma pasta deste computador: a ligação feita pela pessoa ou o mesmo
/// repositório. `None` fora de uma organização, sem ir à rede.
pub fn project_of(a: &App, local: i64) -> Result<Option<TeamProject>, String> {
    let projects = known(a);
    if projects.is_empty() {
        return Ok(None);
    }
    let keys: Vec<(String, String)> = projects.iter().map(|p| (p.id.clone(), p.key.clone())).collect();
    let id = links::local(a, &keys)?.into_iter().find(|l| l.is(local));
    Ok(id.and_then(|l| projects.into_iter().find(|p| p.id == l.project())))
}

/// A pasta deste computador que é deste projeto da equipe.
pub fn local_of(a: &App, project: &TeamProject) -> Result<Option<i64>, String> {
    Ok(links::local(a, &[(project.id.clone(), project.key.clone())])?.first().and_then(links::Local::folder))
}

fn call(a: &App, name: &str, args: Value) -> Result<(), String> {
    let _turn = a.org.gate.lock().unwrap_or_else(|e| e.into_inner());
    let mut args = args;
    args["p_org"] = json!(a.org.org_id()?);
    a.org.change(name, args).map(|_| ())
}

pub fn release_review(a: &App, project: &str, number: u64) -> Result<(), String> {
    call(a, "sheepdesk_org_release_review", json!({ "p_project": project, "p_number": number }))
}

pub fn save_pre_review(a: &App, project: &str, branch: &str, head: &str, open: Value, dismissed: Value) -> Result<(), String> {
    call(a, "sheepdesk_org_save_pre_review", json!({ "p_project": project, "p_branch": branch, "p_head": head, "p_open": open, "p_dismissed": dismissed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_padrao_da_organizacao_e_o_do_projeto() {
        let snapshot = |review: Value| {
            json!({
                "members": [{ "user_id": "eu", "role": "dev" }, { "user_id": "chefe", "role": "lead" }],
                "teams": [{ "id": "t1", "members": [{ "user_id": "eu", "role": "lead" }] }, { "id": "t2", "members": [{ "user_id": "eu", "role": "dev" }] }],
                "projects": [{ "id": "a", "name": "A", "repo_key": "github.com/o/a", "clone_url": "https://github.com/o/a.git", "teams": ["t1"] }, { "id": "b", "name": "B", "repo_key": "github.com/o/b", "clone_url": "https://github.com/o/b.git", "teams": ["t2"] }],
                "review": review
            })
        };
        // Banco na versão 1: vale o padrão do app.
        assert!(read(&snapshot(Value::Null), "eu").iter().all(|p| p.policy == Policy::default() && p.rules.is_empty()));
        let review = json!({
            "settings": [
                { "project_id": null, "reviewers": "leads", "pre_review": "required", "block_severity": "alto", "max_lines": 400 },
                { "project_id": "a", "reviewers": "anyone", "pre_review": "off", "block_severity": "none", "max_lines": null }
            ],
            "rules": [
                { "project_id": null, "active": true, "body": "geral" }, { "project_id": null, "active": false, "body": "desligada" },
                { "project_id": "b", "active": true, "body": "só do b" }
            ]
        });
        let got = read(&snapshot(review.clone()), "eu");
        assert_eq!((got[0].policy.pre_review.as_str(), got[0].policy.can_review, &got[0].rules[..]), ("off", true, &["geral".to_string()][..]));
        assert_eq!((got[1].policy.pre_review.as_str(), got[1].policy.max_lines, &got[1].rules[..]), ("required", Some(400), &["geral".to_string(), "só do b".into()][..]));
        assert!(!got[1].policy.can_review, "dev do time não é quem revisa");
        assert!(read(&snapshot(review), "chefe").iter().all(|p| p.policy.can_review));
    }
}
