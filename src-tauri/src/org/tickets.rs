//! As tarefas da equipe. O GitHub/GitLab continua sendo a verdade: as issues são lidas de lá com o login
//! de quem usa o app, e nada delas vai para o banco da organização, que só sabe onde o time as acompanha.
//!
//! Criar, atribuir e fechar é sempre a pedido, uma issue por vez. Começar uma tarefa cria uma branch
//! local e se recusa a trocar de branch enquanto houver trabalho sem commit.

use super::flow::{self, plain, Site};
use super::handoff::branch_ok;
use super::work::{outgoing, token, STALE};
use super::*;
use crate::assistant::issue_branch_slug;
use crate::git::Repo;
use crate::github::{Issue, Pull};

/// Onde um projeto acompanha as tarefas: o que foi escolhido nele, o padrão da organização ou issues.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Where {
    /// "issues" ou "link".
    mode: String,
    url: String,
}

fn place_of(delivery: &Value, project: &str) -> Where {
    let rows = || delivery["tasks"].as_array().into_iter().flatten();
    let found = rows().find(|r| r["project_id"] == project).or_else(|| rows().find(|r| r["project_id"].is_null()));
    let text = |k: &str| found.and_then(|r| r[k].as_str()).unwrap_or("").to_string();
    // O endereço foi escrito por outra pessoa: fora de https, não vira link.
    match found {
        Some(_) if text("mode") == "link" && link_ok(&text("url")) => Where { mode: "link".into(), url: text("url") },
        _ => Where { mode: "issues".into(), url: String::new() },
    }
}

/// O mesmo que o banco confere.
pub fn link_ok(url: &str) -> bool {
    url.len() <= 500 && url.strip_prefix("https://").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_alphanumeric())) && !url.chars().any(|c| c.is_whitespace() || c.is_control() || "@\\\"'<>".contains(c))
}

#[derive(Debug, PartialEq, Serialize)]
pub struct TaskPull {
    number: u64,
    title: String,
    url: String,
    draft: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Task {
    number: u64,
    title: String,
    url: String,
    body: String,
    author: String,
    assignees: Vec<String>,
    labels: Vec<String>,
    updated_at: String,
    /// Os PRs abertos que dizem resolver a issue, ou cuja branch leva o número dela.
    pulls: Vec<TaskPull>,
}

#[derive(Serialize)]
pub struct Board {
    project: String,
    #[serde(flatten)]
    place: Where,
    forge: &'static str,
    me: String,
    /// Há um login: dá para criar, atribuir e fechar.
    connected: bool,
    tasks: Vec<Task>,
    /// Há mais issues abertas do que as lidas.
    more: bool,
    error: Option<String>,
}

fn web(url: &str) -> String {
    if url.starts_with("https://") || url.starts_with("http://") { url.into() } else { String::new() }
}

/// `text` diz que resolve a issue `number`? Vale a palavra antes do número, como no GitHub e no GitLab.
fn closes(text: &str, number: u64) -> bool {
    const WORDS: &[&str] = &["close", "closes", "closed", "closing", "fix", "fixes", "fixed", "fixing", "resolve", "resolves", "resolved", "resolving", "implement", "implements", "implemented", "implementing"];
    let lower = text.to_ascii_lowercase();
    let mark = format!("#{number}");
    let found = lower.match_indices(&mark).any(|(at, _)| {
        let after = lower[at + mark.len()..].chars().next();
        let word = lower[..at].trim_end_matches([' ', ':']).rsplit(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("");
        let glued = lower[..at].ends_with([' ', ':']);
        !after.is_some_and(|c| c.is_ascii_digit()) && glued && WORDS.contains(&word)
    });
    found
}

/// `feat/12-login`, `12-login` ou `issue-12`.
fn named(branch: &str, number: u64) -> bool {
    let n = number.to_string();
    let last = branch.rsplit('/').next().unwrap_or("");
    last == n || last.strip_prefix(&n).is_some_and(|r| r.starts_with('-')) || last.strip_prefix("issue-").is_some_and(|r| r == n || r.strip_prefix(&n).is_some_and(|r| r.starts_with('-')))
}

fn task(i: Issue, pulls: &[Pull]) -> Task {
    let linked = pulls.iter().filter(|p| closes(&p.body, i.number) || closes(&p.title, i.number) || named(&p.head, i.number));
    Task {
        pulls: linked.map(|p| TaskPull { number: p.number, title: plain(&p.title), url: web(&p.url), draft: p.draft }).collect(),
        number: i.number,
        title: plain(&i.title),
        url: web(&i.url),
        body: crate::agent_skills::pack::visible(&i.body.chars().take(4000).collect::<String>()).0,
        author: plain(&i.author),
        assignees: i.assignees.iter().map(|a| plain(a)).collect(),
        labels: i.labels.iter().map(|l| plain(l)).collect(),
        updated_at: i.updated_at,
    }
}

fn board(a: &App, delivery: &Value, p: &TeamProject) -> Board {
    let place = place_of(delivery, &p.id);
    let mut out = Board { project: p.id.clone(), forge: "", me: String::new(), connected: false, tasks: Vec::new(), more: false, error: None, place };
    if out.place.mode == "link" {
        return out;
    }
    let done = Site::open(a, p).and_then(|site| {
        out.forge = site.client.label();
        out.connected = site.client.token().is_some();
        if out.connected {
            out.me = site.ask(|c, _, _| c.user())?;
        }
        let issues = site.ask(|c, o, n| c.issues(o, n))?;
        let pulls = site.ask(|c, o, n| c.open_pulls(o, n))?;
        out.more = issues.more;
        out.tasks = issues.items.into_iter().map(|i| task(i, &pulls)).collect();
        Ok(())
    });
    out.error = done.err();
    out
}

/// As issues abertas dos projetos ao alcance da pessoa.
#[tauri::command]
pub async fn org_tasks(app: State<'_, App>) -> Result<Vec<Board>, String> {
    blocking(app, |a| {
        let delivery = flow::state(&a)?;
        Ok(flow::each(&team_projects(&a)?, |p| board(&a, &delivery, p)))
    })
    .await
}

/// O projeto, se o time acompanha as tarefas dele por issues.
fn with_issues(a: &App, project: &str) -> Result<Site, String> {
    let p = crate::team_review::team_project(a, project)?;
    if place_of(&flow::state(a)?, project).mode != "issues" {
        return Err(ts!("O time acompanha as tarefas deste projeto em outro lugar. Atualize a tela.", "The team tracks this project's tasks somewhere else. Refresh the screen.").into());
    }
    Site::open(a, &p)
}

#[tauri::command]
pub async fn org_task_people(app: State<'_, App>, project: String) -> Result<Vec<String>, String> {
    blocking(app, move |a| {
        let mut people: Vec<String> = with_issues(&a, &project)?.ask(|c, o, n| c.people(o, n))?.iter().map(|p| plain(p)).collect();
        people.sort_by_key(|p| p.to_lowercase());
        Ok(people)
    })
    .await
}

#[derive(Clone, Debug, Deserialize)]
pub struct NewTask {
    project: String,
    title: String,
    body: String,
    assignee: Option<String>,
}

/// Exatamente o que será publicado, e onde.
#[derive(Debug, Serialize)]
pub struct TaskPreview {
    title: String,
    body: String,
    repo: String,
    forge: &'static str,
    hidden: bool,
    token: String,
}

fn drafted(d: &NewTask) -> Result<(String, String, bool, String), String> {
    let (title, a) = outgoing(&d.title.split_whitespace().collect::<Vec<_>>().join(" "));
    let (body, b) = outgoing(&d.body);
    if title.is_empty() || title.chars().count() > 200 {
        return Err(ts!("Dê um título de até 200 caracteres.", "Add a title of up to 200 characters.").into());
    }
    if body.chars().count() > 20_000 {
        return Err(ts!("A descrição passa de 20.000 caracteres.", "The description is longer than 20,000 characters.").into());
    }
    let token = token(&["issue", &d.project, &title, &body, d.assignee.as_deref().unwrap_or("")]);
    Ok((title, body, a || b, token))
}

#[tauri::command]
pub async fn org_task_preview(app: State<'_, App>, draft: NewTask) -> Result<TaskPreview, String> {
    blocking(app, move |a| {
        let site = with_issues(&a, &draft.project)?;
        let (title, body, hidden, token) = drafted(&draft)?;
        Ok(TaskPreview { title, body, hidden, token, repo: format!("{}/{}", site.owner, site.name), forge: site.client.label() })
    })
    .await
}

/// Cria a issue só se o texto ainda é o da prévia.
#[tauri::command]
pub async fn org_task_create(app: State<'_, App>, draft: NewTask, token: String) -> Result<Task, String> {
    blocking(app, move |a| {
        let (title, body, _, now) = drafted(&draft)?;
        if now != token {
            return Err(STALE.into());
        }
        let made = with_issues(&a, &draft.project)?.ask(|c, o, n| c.create_issue(o, n, &title, &body, draft.assignee.as_deref().filter(|u| !u.is_empty())))?;
        Ok(task(made, &[]))
    })
    .await
}

/// A issue como está agora no serviço, se ainda é a que a pessoa viu.
fn current(site: &Site, number: u64, seen: &[String]) -> Result<Issue, String> {
    let now = site.ask(|c, o, n| c.issue(o, n, number))?;
    if now.state != "open" {
        return Err(tr!("A issue #{number} já foi fechada. Atualize a lista.", "Issue #{number} is already closed. Refresh the list."));
    }
    let sorted = |l: &[String]| {
        let mut l: Vec<String> = l.iter().map(|x| x.to_lowercase()).collect();
        l.sort();
        l
    };
    if sorted(&now.assignees) != sorted(seen) {
        let who = if now.assignees.is_empty() { ts!("ninguém", "nobody").to_string() } else { now.assignees.join(", ") };
        return Err(tr!("Os responsáveis pela issue #{number} mudaram: agora é {who}. Nada foi alterado. Atualize a lista.", "The assignees of issue #{number} changed: it is now {who}. Nothing was changed. Refresh the list."));
    }
    Ok(now)
}

/// Troca o responsável. `seen`: os que a tela mostrava.
#[tauri::command]
pub async fn org_task_assign(app: State<'_, App>, project: String, number: u64, user: String, seen: Vec<String>) -> Result<Vec<String>, String> {
    blocking(app, move |a| {
        let site = with_issues(&a, &project)?;
        current(&site, number, &seen)?;
        site.ask(|c, o, n| c.assign_issue(o, n, number, &user)).map(|i| i.assignees)
    })
    .await
}

#[tauri::command]
pub async fn org_task_close(app: State<'_, App>, project: String, number: u64, seen: Vec<String>) -> Result<(), String> {
    blocking(app, move |a| {
        let site = with_issues(&a, &project)?;
        current(&site, number, &seen)?;
        site.ask(|c, o, n| c.close_issue(o, n, number)).map(|_| ())
    })
    .await
}

// Começar ------------------------------------------------------------------------------------------

#[derive(Debug, PartialEq, Serialize)]
pub struct Start {
    /// A pasta deste computador. Vazio: o projeto ainda não está aqui.
    local: Option<i64>,
    name: String,
    current: String,
    /// Há mudanças sem commit: a troca de branch fica bloqueada.
    dirty: bool,
    /// Fora de qualquer branch: trocar poderia deixar commits para trás.
    detached: bool,
    /// De onde a branch nova sai. Vazio: não há branch principal conhecida.
    base: String,
    branch: String,
    /// A branch já existe, aqui ou no remoto como o último fetch o viu.
    exists: bool,
}

fn detached(branch: &str) -> bool {
    branch.is_empty() || branch.starts_with('(') || branch == "HEAD"
}

fn look(repo: &Repo, branch: &str) -> Result<Start, String> {
    let status = repo.status()?;
    Ok(Start {
        local: None,
        name: String::new(),
        dirty: repo.dirty()?,
        detached: detached(&status.head.branch),
        base: repo.main_ref().unwrap_or_default(),
        exists: status.branches.iter().any(|b| b.name == if b.remote { format!("origin/{branch}") } else { branch.to_string() }),
        current: status.head.branch,
        branch: branch.into(),
    })
}

/// Cria a branch, ou só troca para ela se já existe. Nada do trabalho local é levado, guardado nem
/// descartado: com mudanças sem commit, ou fora de uma branch, não faz nada.
fn begin(repo: &Repo, branch: &str) -> Result<Start, String> {
    if !branch_ok(branch) {
        return Err(tr!("Nome de branch inválido: {branch}", "Invalid branch name: {branch}"));
    }
    let at = look(repo, branch)?;
    if at.current == branch {
        return Ok(at);
    }
    if at.dirty {
        return Err(ts!("Há mudanças sem commit nesta pasta. Faça commit ou stash antes de trocar de branch.", "This folder has uncommitted changes. Commit or stash them before switching branches.").into());
    }
    if at.detached {
        return Err(ts!("Esta pasta não está em uma branch. Crie uma branch para guardar o que há nela antes de começar outra tarefa.", "This folder is not on a branch. Create a branch to keep what is in it before starting another task.").into());
    }
    let local = || repo.status().map(|s| s.branches.iter().any(|b| !b.remote && b.name == branch));
    if local()? {
        repo.switch(branch, false)?;
        return look(repo, branch);
    }
    // Busca primeiro, para sair do código de hoje. Sem rede, sai do que já foi buscado.
    let _ = repo.fetch();
    let sent = format!("origin/{branch}");
    if repo.status()?.branches.iter().any(|b| b.remote && b.name == sent) {
        // Alguém já começou: continua do que foi enviado, em vez de abrir outra com o mesmo nome.
        repo.switch(&sent, true)?;
    } else {
        let base = repo.main_ref().ok_or(ts!("Não encontrei a branch principal do repositório nesta pasta. Busque do remoto e tente de novo.", "The repository's main branch was not found in this folder. Fetch from the remote and try again."))?;
        repo.create_branch(branch, &base)?;
    }
    look(repo, branch)
}

fn folder(a: &App, project: &str) -> Result<Option<i64>, String> {
    local_of(a, &crate::team_review::team_project(a, project)?)
}

/// O que aconteceria ao começar esta tarefa. Não muda nada.
#[tauri::command]
pub async fn org_task_place(app: State<'_, App>, project: String, number: u64, title: String) -> Result<Start, String> {
    blocking(app, move |a| {
        let branch = format!("feat/{number}-{}", issue_branch_slug(&title));
        let Some(local) = folder(&a, &project)? else {
            return Ok(Start { local: None, name: String::new(), current: String::new(), dirty: false, detached: false, base: String::new(), branch, exists: false });
        };
        let name = a.project(local)?.name;
        look(&a.repo(local)?, &branch).map(|s| Start { local: Some(local), name, ..s })
    })
    .await
}

#[tauri::command]
pub async fn org_task_start(app: State<'_, App>, project: String, branch: String) -> Result<Start, String> {
    blocking(app, move |a| {
        let local = folder(&a, &project)?.ok_or(ts!("Este projeto não tem uma pasta neste computador.", "This project has no folder on this computer."))?;
        let name = a.project(local)?.name;
        begin(&a.repo(local)?, branch.trim()).map(|s| Start { local: Some(local), name, ..s })
    })
    .await
}

#[cfg(test)]
#[path = "tickets_tests.rs"]
mod tests;
