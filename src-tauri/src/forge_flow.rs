//! O que o trabalho da equipe lê do GitHub e do GitLab além dos reviews: issues, tags, branches, o que
//! há entre dois pontos e o que já foi mesclado. Os dois serviços ficam com a mesma cara aqui.
//!
//! Títulos, textos e nomes foram escritos por terceiros: são dado, nunca ordem.

use crate::assistant::Forge;
use crate::forge_review::{absent, epoch, github_opinion, gitlab_talk, nodes, same, text, Opinion, Verdict};
use crate::github::{self, GitHub, Issue};
use crate::gitlab::{self, percent_encode, GitLab};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// Páginas de 100 lidas de cada lista.
const PAGES: usize = 3;
/// PRs mesclados lidos por projeto para as métricas.
const FLOW_GITHUB: usize = 200;
/// No GitLab cada MR custa duas consultas.
const FLOW_GITLAB: usize = 40;

/// O começo e o fim de uma lista: `more` diz se o serviço tem mais do que veio.
#[derive(Debug, Clone)]
pub struct Listed<T> {
    pub items: Vec<T>,
    pub more: bool,
}

impl<T> Default for Listed<T> {
    fn default() -> Self {
        Listed { items: Vec::new(), more: false }
    }
}

/// A ponta de uma branch ou de uma tag.
#[derive(Debug, Clone, PartialEq)]
pub struct Tip {
    pub name: String,
    pub sha: String,
    pub at: i64,
    pub author: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommitInfo {
    pub sha: String,
    pub parents: Vec<String>,
    pub message: String,
    pub at: i64,
}

/// O que `head` tem e `base` não tem.
#[derive(Debug, Clone, Default)]
pub struct Range {
    pub commits: Vec<CommitInfo>,
    pub more: bool,
    pub files: Vec<String>,
}

/// Um PR mesclado e os commits em que ele pode ter entrado.
#[derive(Debug, Clone, PartialEq)]
pub struct Merged {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub shas: Vec<String>,
}

/// Um PR mesclado, para as métricas de fluxo. Sem `Serialize` de propósito: o autor só serve para
/// contar quantas pessoas há na amostra, e não pode sair deste computador nem chegar à tela.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub author: String,
    pub merged: i64,
    /// Segundos entre pedir e receber o primeiro review de outra pessoa.
    pub first_review: Option<i64>,
    pub to_merge: i64,
    /// Quantas vezes pediram mudanças.
    pub rounds: u64,
    pub lines: u64,
}

fn list(v: &Value) -> impl DoubleEndedIterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn https(v: &Value) -> String {
    v.as_str().filter(|u| u.starts_with("https://") || u.starts_with("http://")).unwrap_or_default().to_string()
}

fn no_login(name: &str) -> String {
    tr!("Conecte o {name} em IA e integrações para mudar issues.", "Connect {name} in AI and integrations to change issues.")
}

/// A linha principal: do commit mais novo para trás, sempre pelo primeiro pai. Os commits que vieram de
/// dentro de uma branch mesclada ficam de fora, porque o merge já os representa.
pub fn mainline(commits: &[CommitInfo]) -> Vec<&CommitInfo> {
    let by: HashMap<&str, &CommitInfo> = commits.iter().map(|c| (c.sha.as_str(), c)).collect();
    let parents: HashSet<&str> = commits.iter().flat_map(|c| c.parents.iter().map(String::as_str)).collect();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut at = commits.iter().rev().find(|c| !parents.contains(c.sha.as_str()));
    while let Some(c) = at.filter(|c| seen.insert(c.sha.as_str())) {
        out.push(c);
        at = c.parents.first().and_then(|p| by.get(p.as_str())).copied();
    }
    out
}

/// Os serviços trocam de lista quando algo é apagado: a falta de um item não derruba o resto.
fn optional<T: Default>(result: Result<T, String>) -> Result<T, String> {
    match result {
        Err(e) if absent(&e) => Ok(T::default()),
        other => other,
    }
}

// GitHub -------------------------------------------------------------------------------------------

const REFS: &str = "query($o:String!,$r:String!,$p:String!){repository(owner:$o,name:$r){refs(refPrefix:$p,first:100,orderBy:{field:TAG_COMMIT_DATE,direction:DESC}){nodes{name target{__typename oid
... on Commit{committedDate author{name user{login}}} ... on Tag{target{oid ... on Commit{committedDate}}}}}}}}";

const FLOW: &str = "query($o:String!,$r:String!,$after:String){repository(owner:$o,name:$r){pullRequests(states:MERGED,first:50,after:$after,orderBy:{field:UPDATED_AT,direction:DESC}){pageInfo{hasNextPage endCursor} nodes{
createdAt mergedAt updatedAt additions deletions author{login __typename}
timelineItems(itemTypes:[READY_FOR_REVIEW_EVENT],last:1){nodes{... on ReadyForReviewEvent{createdAt}}}
reviews(first:50){nodes{author{login __typename} state submittedAt url commit{oid}}}}}}}";

fn github_commit(v: &Value) -> CommitInfo {
    CommitInfo {
        sha: text(&v["sha"]),
        parents: list(&v["parents"]).map(|p| text(&p["sha"])).collect(),
        message: text(&v["commit"]["message"]),
        at: epoch(v["commit"]["committer"]["date"].as_str().unwrap_or("")),
    }
}

/// Quanto levou, a partir de quando o PR ficou pronto para revisar. Só conta o review de outra pessoa.
fn sample(author: &str, created: i64, ready: i64, merged: i64, opinions: &[Opinion], lines: u64) -> Sample {
    let start = created.max(ready.min(merged));
    let first = opinions.iter().filter(|o| !same(&o.author, author) && !o.at.is_empty()).map(|o| epoch(&o.at)).filter(|at| *at > 0 && *at <= merged).min();
    Sample {
        author: author.to_ascii_lowercase(),
        merged,
        first_review: first.map(|at| (at - start).max(0)),
        to_merge: (merged - start).max(0),
        rounds: opinions.iter().filter(|o| o.verdict == Verdict::Changes).count() as u64,
        lines,
    }
}

fn github_sample(v: &Value) -> Option<Sample> {
    if v["author"]["__typename"] == "Bot" {
        return None;
    }
    let at = |v: &Value| v.as_str().map(epoch).filter(|t| *t > 0);
    let opinions: Vec<Opinion> = nodes(&v["reviews"]).filter(|r| r["author"]["__typename"] != "Bot").filter_map(github_opinion).collect();
    let ready = nodes(&v["timelineItems"]).filter_map(|e| at(&e["createdAt"])).max().unwrap_or(0);
    let lines = v["additions"].as_u64().unwrap_or(0) + v["deletions"].as_u64().unwrap_or(0);
    Some(sample(v["author"]["login"].as_str().unwrap_or("ghost"), at(&v["createdAt"])?, ready, at(&v["mergedAt"])?, &opinions, lines))
}

impl GitHub {
    fn flow_issues(&self, owner: &str, repo: &str) -> Result<Listed<Issue>, String> {
        let mut out = Listed::default();
        for page in 1..=PAGES {
            let value = self.call("GET", &format!("/repos/{owner}/{repo}/issues?state=open&sort=updated&direction=desc&per_page=100&page={page}"), None)?;
            out.more = list(&value).count() == 100;
            // A mesma lista traz os PRs.
            out.items.extend(list(&value).filter(|v| v.get("pull_request").is_none()).map(github::issue));
            if !out.more {
                break;
            }
        }
        Ok(out)
    }

    fn flow_issue(&self, owner: &str, repo: &str, number: u64) -> Result<Issue, String> {
        let value = self.call("GET", &format!("/repos/{owner}/{repo}/issues/{number}"), None)?;
        if value.get("pull_request").is_some() {
            return Err(tr!("#{number} é um PR, não uma issue.", "#{number} is a PR, not an issue."));
        }
        Ok(github::issue(&value))
    }

    fn flow_change(&self, owner: &str, repo: &str, number: Option<u64>, body: Value) -> Result<Issue, String> {
        let (method, path) = match number {
            Some(n) => ("PATCH", format!("/repos/{owner}/{repo}/issues/{n}")),
            None => ("POST", format!("/repos/{owner}/{repo}/issues")),
        };
        self.call(method, &path, Some(&body)).map(|v| github::issue(&v))
    }

    fn flow_people(&self, owner: &str, repo: &str) -> Result<Vec<String>, String> {
        let value = self.call("GET", &format!("/repos/{owner}/{repo}/assignees?per_page=100"), None)?;
        Ok(list(&value).map(|u| text(&u["login"])).filter(|l| !l.is_empty()).collect())
    }

    fn flow_refs(&self, owner: &str, repo: &str, prefix: &str) -> Result<Vec<Tip>, String> {
        let data = self.graphql(REFS, json!({ "o": owner, "r": repo, "p": prefix }))?;
        Ok(nodes(&data["repository"]["refs"])
            .map(|r| {
                // Tag anotada aponta para um objeto que aponta para o commit.
                let target = if r["target"]["__typename"] == "Tag" { &r["target"]["target"] } else { &r["target"] };
                let author = r["target"]["author"]["user"]["login"].as_str().or_else(|| r["target"]["author"]["name"].as_str()).unwrap_or_default();
                Tip { name: text(&r["name"]), sha: text(&target["oid"]), at: epoch(target["committedDate"].as_str().unwrap_or("")), author: author.into() }
            })
            .filter(|t| !t.sha.is_empty())
            .collect())
    }

    fn flow_branch(&self, owner: &str, repo: &str, name: &str) -> Result<String, String> {
        self.call("GET", &format!("/repos/{owner}/{repo}/branches/{}", percent_encode(name)), None).map(|v| text(&v["commit"]["sha"]))
    }

    fn flow_compare(&self, owner: &str, repo: &str, base: &str, head: &str) -> Result<Range, String> {
        let mut out = Range::default();
        for page in 1..=PAGES {
            let value = self.call("GET", &format!("/repos/{owner}/{repo}/compare/{}...{}?per_page=100&page={page}", percent_encode(base), percent_encode(head)), None)?;
            if page == 1 {
                out.files = list(&value["files"]).flat_map(|f| [text(&f["filename"]), text(&f["previous_filename"])]).filter(|p| !p.is_empty()).collect();
            }
            let count = list(&value["commits"]).count();
            out.commits.extend(list(&value["commits"]).map(github_commit));
            out.more = value["total_commits"].as_u64().unwrap_or(0) > out.commits.len() as u64;
            if !out.more || count == 0 {
                break;
            }
        }
        Ok(out)
    }

    fn flow_commits(&self, owner: &str, repo: &str, branch: &str) -> Result<Vec<CommitInfo>, String> {
        let value = self.call("GET", &format!("/repos/{owner}/{repo}/commits?sha={}&per_page=50", percent_encode(branch)), None)?;
        // Do mais antigo para o mais novo, como na comparação.
        Ok(list(&value).map(github_commit).rev().collect())
    }

    fn flow_merged(&self, owner: &str, repo: &str, since: i64) -> Result<Vec<Merged>, String> {
        let mut out = Vec::new();
        for page in 1..=PAGES {
            let value = self.call("GET", &format!("/repos/{owner}/{repo}/pulls?state=closed&sort=updated&direction=desc&per_page=100&page={page}"), None)?;
            out.extend(list(&value).filter(|v| v["merged_at"].is_string()).map(|v| Merged {
                number: v["number"].as_u64().unwrap_or(0),
                title: text(&v["title"]),
                url: https(&v["html_url"]),
                shas: vec![text(&v["merge_commit_sha"])],
            }));
            let old = list(&value).last().is_none_or(|v| epoch(v["updated_at"].as_str().unwrap_or("")) < since);
            if old || list(&value).count() < 100 {
                break;
            }
        }
        Ok(out)
    }

    fn flow_samples(&self, owner: &str, repo: &str, since: i64) -> Result<Listed<Sample>, String> {
        let mut out = Listed::default();
        let mut after = Value::Null;
        let mut read = 0;
        loop {
            let data = self.graphql(FLOW, json!({ "o": owner, "r": repo, "after": after }))?;
            let pulls = &data["repository"]["pullRequests"];
            read += nodes(pulls).count();
            out.items.extend(nodes(pulls).filter_map(github_sample).filter(|s| s.merged >= since));
            // Pela data de mudança: quando ela passa do período, a de merge também passou.
            let old = nodes(pulls).last().is_none_or(|v| epoch(v["updatedAt"].as_str().unwrap_or("")) < since);
            if old || pulls["pageInfo"]["hasNextPage"] != true {
                return Ok(out);
            }
            if read >= FLOW_GITHUB {
                out.more = true;
                return Ok(out);
            }
            after = pulls["pageInfo"]["endCursor"].clone();
        }
    }
}

// GitLab -------------------------------------------------------------------------------------------

fn gitlab_commit(v: &Value) -> CommitInfo {
    let message = v["message"].as_str().or_else(|| v["title"].as_str()).unwrap_or_default().to_string();
    CommitInfo { sha: text(&v["id"]), parents: list(&v["parent_ids"]).map(text).collect(), message, at: epoch(v["committed_date"].as_str().or_else(|| v["created_at"].as_str()).unwrap_or("")) }
}

/// Os tokens de projeto e de grupo viram usuários com este formato.
fn gitlab_bot(user: &str) -> bool {
    (user.starts_with("project_") || user.starts_with("group_")) && user.contains("_bot")
}

impl GitLab {
    fn flow_issues(&self, owner: &str, repo: &str) -> Result<Listed<Issue>, String> {
        let proj = gitlab::project_id(owner, repo)?;
        let mut out = Listed::default();
        for page in 1..=PAGES {
            let value = self.call("GET", &format!("/projects/{proj}/issues?state=opened&order_by=updated_at&sort=desc&per_page=100&page={page}"), None)?;
            out.more = list(&value).count() == 100;
            out.items.extend(list(&value).map(gitlab::issue));
            if !out.more {
                break;
            }
        }
        Ok(out)
    }

    fn flow_issue(&self, owner: &str, repo: &str, number: u64) -> Result<Issue, String> {
        let proj = gitlab::project_id(owner, repo)?;
        self.call("GET", &format!("/projects/{proj}/issues/{number}"), None).map(|v| gitlab::issue(&v))
    }

    fn flow_change(&self, owner: &str, repo: &str, number: Option<u64>, body: Value) -> Result<Issue, String> {
        let proj = gitlab::project_id(owner, repo)?;
        let (method, path) = match number {
            Some(n) => ("PUT", format!("/projects/{proj}/issues/{n}")),
            None => ("POST", format!("/projects/{proj}/issues")),
        };
        self.call(method, &path, Some(&body)).map(|v| gitlab::issue(&v))
    }

    fn members(&self, owner: &str, repo: &str) -> Result<Vec<(String, u64)>, String> {
        let proj = gitlab::project_id(owner, repo)?;
        let all = self.pages(&format!("/projects/{proj}/members/all"), PAGES)?;
        Ok(all.iter().filter(|m| m["state"] == "active").filter_map(|m| Some((m["username"].as_str()?.to_string(), m["id"].as_u64()?))).filter(|(u, _)| !gitlab_bot(u)).collect())
    }

    fn member_id(&self, owner: &str, repo: &str, user: &str) -> Result<u64, String> {
        self.members(owner, repo)?.into_iter().find(|(u, _)| same(u, user)).map(|(_, id)| id).ok_or_else(|| tr!("@{user} não faz parte deste projeto no GitLab.", "@{user} is not part of this project on GitLab."))
    }

    fn flow_tags(&self, owner: &str, repo: &str) -> Result<Vec<Tip>, String> {
        let proj = gitlab::project_id(owner, repo)?;
        let value = self.call("GET", &format!("/projects/{proj}/repository/tags?order_by=updated&sort=desc&per_page=100"), None)?;
        Ok(list(&value).map(|t| Tip { name: text(&t["name"]), sha: text(&t["commit"]["id"]), at: epoch(t["commit"]["created_at"].as_str().unwrap_or("")), author: String::new() }).filter(|t| !t.sha.is_empty()).collect())
    }

    fn flow_branches(&self, owner: &str, repo: &str) -> Result<Vec<Tip>, String> {
        let proj = gitlab::project_id(owner, repo)?;
        let all = self.pages(&format!("/projects/{proj}/repository/branches"), PAGES)?;
        let mut out: Vec<Tip> = all
            .iter()
            .filter(|b| b["merged"] != true)
            .map(|b| Tip { name: text(&b["name"]), sha: text(&b["commit"]["id"]), at: epoch(b["commit"]["committed_date"].as_str().or_else(|| b["commit"]["created_at"].as_str()).unwrap_or("")), author: text(&b["commit"]["author_name"]) })
            .collect();
        out.sort_by_key(|b| std::cmp::Reverse(b.at));
        Ok(out)
    }

    fn flow_branch(&self, owner: &str, repo: &str, name: &str) -> Result<String, String> {
        let proj = gitlab::project_id(owner, repo)?;
        self.call("GET", &format!("/projects/{proj}/repository/branches/{}", percent_encode(name)), None).map(|v| text(&v["commit"]["id"]))
    }

    fn flow_compare(&self, owner: &str, repo: &str, base: &str, head: &str) -> Result<Range, String> {
        let proj = gitlab::project_id(owner, repo)?;
        let value = self.call("GET", &format!("/projects/{proj}/repository/compare?from={}&to={}", percent_encode(base), percent_encode(head)), None)?;
        Ok(Range {
            commits: list(&value["commits"]).map(gitlab_commit).collect(),
            more: value["compare_timeout"] == true,
            files: list(&value["diffs"]).flat_map(|f| [text(&f["new_path"]), text(&f["old_path"])]).filter(|p| !p.is_empty()).collect::<std::collections::BTreeSet<_>>().into_iter().collect(),
        })
    }

    fn flow_commits(&self, owner: &str, repo: &str, branch: &str) -> Result<Vec<CommitInfo>, String> {
        let proj = gitlab::project_id(owner, repo)?;
        let value = self.call("GET", &format!("/projects/{proj}/repository/commits?ref_name={}&per_page=50", percent_encode(branch)), None)?;
        Ok(list(&value).map(gitlab_commit).rev().collect())
    }

    fn merged_page(&self, proj: &str, page: usize) -> Result<Vec<Value>, String> {
        let value = self.call("GET", &format!("/projects/{proj}/merge_requests?state=merged&order_by=updated_at&sort=desc&per_page=100&page={page}"), None)?;
        Ok(value.as_array().cloned().unwrap_or_default())
    }

    fn flow_merged(&self, owner: &str, repo: &str, since: i64) -> Result<Vec<Merged>, String> {
        let proj = gitlab::project_id(owner, repo)?;
        let mut out = Vec::new();
        for page in 1..=PAGES {
            let value = self.merged_page(&proj, page)?;
            out.extend(value.iter().map(|v| Merged {
                number: v["iid"].as_u64().unwrap_or(0),
                title: text(&v["title"]),
                url: https(&v["web_url"]),
                shas: ["merge_commit_sha", "squash_commit_sha", "sha"].iter().filter_map(|k| v[*k].as_str()).map(String::from).collect(),
            }));
            let old = value.last().is_none_or(|v| epoch(v["updated_at"].as_str().unwrap_or("")) < since);
            if old || value.len() < 100 {
                break;
            }
        }
        Ok(out)
    }

    fn flow_samples(&self, owner: &str, repo: &str, since: i64) -> Result<Listed<Sample>, String> {
        let proj = gitlab::project_id(owner, repo)?;
        let at = |v: &Value| v.as_str().map(epoch).filter(|t| *t > 0);
        let recent: Vec<Value> = self.merged_page(&proj, 1)?.into_iter().filter(|v| at(&v["merged_at"]).is_some_and(|t| t >= since) && !gitlab_bot(v["author"]["username"].as_str().unwrap_or(""))).collect();
        let mut out = Listed { items: Vec::new(), more: recent.len() > FLOW_GITLAB };
        let one = |v: &Value| -> Result<Option<Sample>, String> {
            let (Some(number), Some(created), Some(merged)) = (v["iid"].as_u64(), at(&v["created_at"]), at(&v["merged_at"])) else { return Ok(None) };
            let author = v["author"]["username"].as_str().unwrap_or("ghost");
            let talk = self.pages(&format!("/projects/{proj}/merge_requests/{number}/discussions"), 2)?;
            // Deixou de ser rascunho: o GitLab só conta isto em uma nota dele.
            let notes = talk.iter().flat_map(|d| list(&d["notes"])).filter(|n| n["system"] == true);
            let ready = notes.filter(|n| n["body"].as_str().is_some_and(|b| b.contains("as **ready**"))).filter_map(|n| at(&n["created_at"])).max().unwrap_or(0);
            let mut opinions = gitlab_talk(&talk, &[], "", "").opinions;
            opinions.retain(|o| !gitlab_bot(&o.author));
            let lines = self.files(owner, repo, number)?.iter().map(|f| f.additions + f.deletions).sum();
            Ok(Some(sample(author, created, ready, merged, &opinions, lines)))
        };
        for group in recent.iter().take(FLOW_GITLAB).collect::<Vec<_>>().chunks(4) {
            let done: Vec<_> = std::thread::scope(|s| {
                let jobs: Vec<_> = group.iter().map(|v| s.spawn(|| one(v))).collect();
                jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err("?".into()))).collect()
            });
            for sample in done {
                out.items.extend(sample?);
            }
        }
        Ok(out)
    }
}

// Os dois --------------------------------------------------------------------------------------------

macro_rules! both {
    ($self:ident, $c:ident => $e:expr) => {
        match $self {
            Forge::GitHub($c) => $e,
            Forge::GitLab($c) => $e,
        }
    };
}

impl Forge {
    pub fn issues(&self, owner: &str, repo: &str) -> Result<Listed<Issue>, String> {
        both!(self, c => c.flow_issues(owner, repo))
    }

    pub fn issue(&self, owner: &str, repo: &str, number: u64) -> Result<Issue, String> {
        both!(self, c => c.flow_issue(owner, repo, number))
    }

    /// Quem pode ser responsável por uma issue.
    pub fn people(&self, owner: &str, repo: &str) -> Result<Vec<String>, String> {
        match self {
            Forge::GitHub(c) => c.flow_people(owner, repo),
            Forge::GitLab(c) => c.members(owner, repo).map(|m| m.into_iter().map(|(u, _)| u).collect()),
        }
    }

    fn signed_in(&self) -> Result<(), String> {
        self.token().map(|_| ()).ok_or_else(|| no_login(self.label()))
    }

    pub fn create_issue(&self, owner: &str, repo: &str, title: &str, body: &str, assignee: Option<&str>) -> Result<Issue, String> {
        self.signed_in()?;
        match self {
            Forge::GitHub(c) => c.flow_change(owner, repo, None, json!({ "title": title, "body": body, "assignees": assignee.into_iter().collect::<Vec<_>>() })),
            Forge::GitLab(c) => {
                let ids: Vec<u64> = assignee.map(|u| c.member_id(owner, repo, u)).transpose()?.into_iter().collect();
                c.flow_change(owner, repo, None, json!({ "title": title, "description": body, "assignee_ids": ids }))
            }
        }
    }

    /// Deixa `user` como único responsável.
    pub fn assign_issue(&self, owner: &str, repo: &str, number: u64, user: &str) -> Result<Issue, String> {
        self.signed_in()?;
        let done = match self {
            Forge::GitHub(c) => c.flow_change(owner, repo, Some(number), json!({ "assignees": [user] })),
            Forge::GitLab(c) => c.flow_change(owner, repo, Some(number), json!({ "assignee_ids": [c.member_id(owner, repo, user)?] })),
        }?;
        // O GitHub aceita o pedido e ignora em silêncio quem não pode ser responsável.
        if !done.assignees.iter().any(|a| same(a, user)) {
            return Err(tr!("O {} não aceitou @{user} como responsável. Confira se a sua conta pode mudar esta issue.", "{} did not accept @{user} as the assignee. Check that your account can change this issue.", self.label()));
        }
        Ok(done)
    }

    pub fn close_issue(&self, owner: &str, repo: &str, number: u64) -> Result<Issue, String> {
        self.signed_in()?;
        match self {
            Forge::GitHub(c) => c.flow_change(owner, repo, Some(number), json!({ "state": "closed" })),
            Forge::GitLab(c) => c.flow_change(owner, repo, Some(number), json!({ "state_event": "close" })),
        }
    }

    /// As tags, da mais nova para a mais antiga.
    pub fn tags(&self, owner: &str, repo: &str) -> Result<Vec<Tip>, String> {
        match self {
            Forge::GitHub(c) => c.flow_refs(owner, repo, "refs/tags/"),
            Forge::GitLab(c) => c.flow_tags(owner, repo),
        }
    }

    /// As branches do servidor, da mexida por último para a mais parada.
    pub fn branches(&self, owner: &str, repo: &str) -> Result<Vec<Tip>, String> {
        match self {
            Forge::GitHub(c) => c.flow_refs(owner, repo, "refs/heads/"),
            Forge::GitLab(c) => c.flow_branches(owner, repo),
        }
    }

    /// O commit da ponta de uma branch. `None`: ela não existe.
    pub fn branch_tip(&self, owner: &str, repo: &str, name: &str) -> Result<Option<String>, String> {
        optional(both!(self, c => c.flow_branch(owner, repo, name)).map(Some)).map(|s| s.filter(|s| !s.is_empty()))
    }

    pub fn compare(&self, owner: &str, repo: &str, base: &str, head: &str) -> Result<Range, String> {
        both!(self, c => c.flow_compare(owner, repo, base, head))
    }

    /// Os últimos commits de uma branch, do mais antigo para o mais novo.
    pub fn last_commits(&self, owner: &str, repo: &str, branch: &str) -> Result<Vec<CommitInfo>, String> {
        both!(self, c => c.flow_commits(owner, repo, branch))
    }

    pub fn merged_with_commits(&self, owner: &str, repo: &str, since: i64) -> Result<Vec<Merged>, String> {
        both!(self, c => c.flow_merged(owner, repo, since))
    }

    pub fn samples(&self, owner: &str, repo: &str, since: i64) -> Result<Listed<Sample>, String> {
        both!(self, c => c.flow_samples(owner, repo, since))
    }
}

#[cfg(test)]
#[path = "forge_flow_tests.rs"]
mod tests;
