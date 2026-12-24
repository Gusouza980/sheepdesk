//! O que falta publicar: por ambiente, o que foi mesclado desde o que está no ar.
//!
//! O SheepDesk não publica nada e não presume como o time publica. Cada ambiente diz de onde sai "o que
//! está no ar": a tag mais nova que casa com um padrão, a ponta de uma branch, ou o commit que quem
//! lidera marcou. O resto é lido do GitHub/GitLab na hora e não é guardado.

use super::flow::{self, plain, Site};
use super::*;
use crate::forge_flow::{mainline, CommitInfo, Merged, Range};
use std::collections::{BTreeSet, HashMap};

/// Um PR mesclado, ou um commit que entrou sem PR.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    /// O commit em que entrou na linha principal: é ele que se marca como publicado.
    sha: String,
    number: Option<u64>,
    title: String,
    url: String,
    /// Epoch.
    at: i64,
}

#[derive(Debug, Serialize)]
pub struct Env {
    id: String,
    /// O que está no ar: a tag, a branch ou o commit curto. Vazio: não se sabe ainda.
    published: String,
    /// De onde sai o que vai para o ambiente.
    source: String,
    /// Do mais novo para o mais antigo. Sem nada publicado, os últimos da branch, para marcar o começo.
    rows: Vec<Row>,
    /// Há mais do que o serviço devolve de uma vez.
    more: bool,
    /// O que está no ar tem commits que a branch de origem não tem.
    ahead: usize,
    error: Option<String>,
}

/// `*` vale por qualquer trecho, inclusive vazio.
fn glob(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = name.strip_prefix(first) else { return false };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else { return rest.is_empty() };
    for p in parts {
        let Some(at) = rest.find(p) else { return false };
        rest = &rest[at + p.len()..];
    }
    rest.ends_with(last)
}

/// O número e o título que o serviço escreve no commit de merge ou de squash.
fn from_message(message: &str) -> Option<(u64, String)> {
    let mut lines = message.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next()?;
    let digits = |s: &str| s.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u64>().ok();
    if let Some(rest) = first.strip_prefix("Merge pull request #") {
        let number = digits(rest)?;
        return Some((number, lines.next().unwrap_or(first).into()));
    }
    if let Some(rest) = first.strip_suffix(')').and_then(|f| f.rsplit_once("(#")) {
        let number = rest.1.parse().ok()?;
        return Some((number, rest.0.trim().into()));
    }
    if first.starts_with("Merge branch ") {
        let number = message.lines().find_map(|l| l.trim().strip_prefix("See merge request ")).and_then(|l| l.rsplit_once('!')).and_then(|(_, n)| digits(n))?;
        return Some((number, lines.next().unwrap_or(first).into()));
    }
    None
}

/// Uma linha por PR, na ordem em que entraram, do mais novo para o mais antigo.
fn rows(commits: &[CommitInfo], merged: &[Merged]) -> Vec<Row> {
    let by: HashMap<&str, &Merged> = merged.iter().flat_map(|m| m.shas.iter().map(move |s| (s.as_str(), m))).filter(|(s, _)| !s.is_empty()).collect();
    let numbers: HashMap<u64, &Merged> = merged.iter().map(|m| (m.number, m)).collect();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for c in mainline(commits) {
        let named = from_message(&c.message);
        let pull = by.get(c.sha.as_str()).copied().or_else(|| named.as_ref().and_then(|(n, _)| numbers.get(n)).copied());
        let (number, title, url) = match (pull, named) {
            (Some(m), _) => (Some(m.number), m.title.clone(), m.url.clone()),
            (None, Some((n, title))) => (Some(n), title, String::new()),
            (None, None) => (None, c.message.lines().next().unwrap_or("").to_string(), String::new()),
        };
        // Mesclado por rebase, um PR vira vários commits seguidos.
        if number.is_some_and(|n| !seen.insert(n)) {
            continue;
        }
        out.push(Row { sha: c.sha.clone(), number, title: plain(&title), url, at: c.at });
    }
    out
}

fn full_sha(sha: &str) -> bool {
    matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn no_branch(name: &str) -> String {
    tr!("A branch {name} não existe mais no repositório. Ajuste o ambiente.", "Branch {name} no longer exists in the repository. Adjust the environment.")
}

fn read(site: &Site, env: &Value, main: &str) -> Result<Env, String> {
    let text = |k: &str| env[k].as_str().unwrap_or("").to_string();
    let source = Some(text("source")).filter(|s| !s.is_empty()).unwrap_or_else(|| main.into());
    let mut out = Env { id: text("id"), published: String::new(), source: source.clone(), rows: Vec::new(), more: false, ahead: 0, error: None };
    let head = site.ask(|c, o, n| c.branch_tip(o, n, &source))?.ok_or_else(|| no_branch(&source))?;
    let published = match text("method").as_str() {
        "tag" => {
            let wanted = text("ref");
            // Só a tag que já está no servidor conta.
            site.ask(|c, o, n| c.tags(o, n))?.into_iter().find(|t| glob(&wanted, &t.name)).map(|t| (t.name, t.sha))
        }
        "branch" => {
            let name = text("ref");
            let sha = site.ask(|c, o, n| c.branch_tip(o, n, &name))?.ok_or_else(|| no_branch(&name))?;
            Some((name, sha))
        }
        _ => Some(text("published_sha")).filter(|s| full_sha(s)).map(|s| (s.chars().take(8).collect(), s)),
    };
    let Some((label, sha)) = published else {
        let last = site.ask(|c, o, n| c.last_commits(o, n, &source))?;
        let merged = merged_since(site, &last)?;
        out.rows = rows(&last, &merged).into_iter().take(20).collect();
        return Ok(out);
    };
    out.published = plain(&label);
    if sha == head {
        return Ok(out);
    }
    let range: Range = site.ask(|c, o, n| c.compare(o, n, &sha, &head))?;
    let merged = merged_since(site, &range.commits)?;
    out.rows = rows(&range.commits, &merged);
    out.more = range.more;
    out.ahead = mainline(&site.ask(|c, o, n| c.compare(o, n, &head, &sha))?.commits).len();
    Ok(out)
}

fn merged_since(site: &Site, commits: &[CommitInfo]) -> Result<Vec<Merged>, String> {
    let Some(oldest) = commits.iter().map(|c| c.at).filter(|t| *t > 0).min() else { return Ok(Vec::new()) };
    site.ask(|c, o, n| c.merged_with_commits(o, n, oldest - 86_400))
}

/// Os ambientes de um projeto, lidos agora do GitHub/GitLab.
#[tauri::command]
pub async fn org_deploys(app: State<'_, App>, project: String) -> Result<Vec<Env>, String> {
    blocking(app, move |a| {
        let p = crate::team_review::team_project(&a, &project)?;
        let state = flow::state(&a)?;
        let envs: Vec<&Value> = state["environments"].as_array().into_iter().flatten().filter(|e| e["project_id"] == project.as_str()).collect();
        if envs.is_empty() {
            return Ok(Vec::new());
        }
        let site = Site::roomy(&a, &p)?;
        let main = site.ask(|c, o, n| c.default_branch(o, n))?;
        Ok(envs
            .into_iter()
            .map(|e| {
                // Um ambiente mal configurado não esconde os outros.
                read(&site, e, &main).unwrap_or_else(|why| Env { id: e["id"].as_str().unwrap_or("").into(), published: String::new(), source: main.clone(), rows: Vec::new(), more: false, ahead: 0, error: Some(why) })
            })
            .collect())
    })
    .await
}

/// O que o banco também confere: nome de tag com `*`, ou de branch.
pub fn check_ref(method: &str, name: &str) -> Result<(), String> {
    let ok = match method {
        "manual" => true,
        "branch" => handoff::branch_ok(name),
        "tag" => !name.contains("**") && handoff::branch_ok(&name.replace('*', "x")),
        _ => false,
    };
    if ok { Ok(()) } else { Err(ts!("Informe a tag (com * no lugar do que muda, como v*) ou a branch deste ambiente.", "Enter the tag (with * in place of what changes, like v*) or the branch of this environment.").into()) }
}

/// Só marca o que a tela mostrou, pelo commit inteiro.
pub fn check_sha(sha: &str) -> Result<(), String> {
    if full_sha(sha) { Ok(()) } else { Err(server::text_of("sheepdesk_org:bad_environment").unwrap_or_default()) }
}

#[cfg(test)]
#[path = "deploys_tests.rs"]
mod tests;
