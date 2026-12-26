//! Entregar um trabalho: o que vai no PR, o envio (sempre depois de uma confirmação) e a leitura do PR
//! no GitHub e no GitLab. Nunca força um push.

use crate::ai_sessions::{self as sessions, AiSessionRecord};
use crate::assistant::{ci_word, failed_jobs_log, is_ci_failure, with_context, Forge};
use crate::forge_review::{absent, text, web, Verdict};
use crate::git::{Commit, Repo};
use crate::github::{self, GitHub, Pull};
use crate::gitlab::{self, GitLab};
use crate::team_review::{fix_prompt, tight};
use crate::work::{self, fix_text, hex, title_of, unsent, PullRef};
use crate::{blocking, App};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use tauri::{Emitter, State};

// Ler o PR -----------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub(crate) enum Look<'a> {
    Number(u64),
    /// A branch e o commit em que ela está aqui.
    Branch(&'a str, &'a str),
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// Entre os PRs de uma branch: o aberto, ou um encerrado que levou exatamente este commit. Um nome de
/// branch reaproveitado não pode herdar o PR antigo.
fn pick(found: Vec<(Pull, bool)>, sha: &str) -> Option<(Pull, bool)> {
    let mine: Vec<_> = found.into_iter().filter(|(p, _)| p.same_repo != Some(false)).collect();
    let at = mine.iter().position(|(p, _)| p.state == "open").or_else(|| mine.iter().position(|(p, _)| !sha.is_empty() && p.head_sha == sha))?;
    mine.into_iter().nth(at)
}

fn joined(words: impl Iterator<Item = &'static str>) -> &'static str {
    let all: HashSet<&str> = words.collect();
    [("failure", "failed"), ("running", "running"), ("success", "ok")].into_iter().find(|(w, _)| all.contains(w)).map_or("none", |(_, out)| out)
}

fn reference(provider: &str, p: &Pull, merged: bool, now: i64) -> PullRef {
    PullRef {
        provider: provider.into(),
        number: p.number,
        title: p.title.clone(),
        url: web(&Value::String(p.url.clone())),
        state: if merged { "merged" } else if p.state == "open" { "open" } else { "closed" }.into(),
        draft: p.draft,
        head_sha: p.head_sha.clone(),
        ci: "none".into(),
        review: "waiting".into(),
        read_at: now,
    }
}

impl GitHub {
    fn work_pull(&self, owner: &str, repo: &str, look: Look) -> Result<Option<(Pull, bool)>, String> {
        let one = |v: &Value| (github::pull(v), v["merged_at"].is_string());
        match look {
            Look::Number(n) => self.call("GET", &format!("/repos/{owner}/{repo}/pulls/{n}"), None).map(|v| Some(one(&v))),
            Look::Branch(name, sha) => {
                let head = github::percent_encode(&format!("{owner}:{name}"));
                let all = self.call("GET", &format!("/repos/{owner}/{repo}/pulls?state=all&head={head}&sort=created&direction=desc&per_page=10"), None)?;
                // O filtro é do serviço; confere de novo porque um valor recusado traria a lista inteira.
                Ok(pick(list(&all).map(one).filter(|(p, _)| p.head == name).collect(), sha))
            }
        }
    }

    fn work_ci(&self, owner: &str, repo: &str, sha: &str) -> Result<&'static str, String> {
        let all = match self.call("GET", &format!("/repos/{owner}/{repo}/actions/runs?head_sha={sha}&per_page=50"), None) {
            Err(e) if absent(&e) => return Ok("none"),
            other => other?,
        };
        // A lista vem do mais novo para o mais velho: vale a última execução de cada workflow.
        let mut seen = HashSet::new();
        Ok(joined(list(&all["workflow_runs"]).filter(|r| seen.insert(text(&r["name"]))).map(|r| ci_word(&text(&r["status"]), r["conclusion"].as_str()))))
    }

    fn work_review(&self, owner: &str, repo: &str, p: &Pull) -> Result<&'static str, String> {
        let all = self.call("GET", &format!("/repos/{owner}/{repo}/pulls/{}/reviews?per_page=100", p.number), None)?;
        if github::changes_pending(&all, &p.requested_reviewers) {
            return Ok("changes");
        }
        let mut last = HashMap::new();
        list(&all).filter(|r| matches!(r["state"].as_str(), Some("APPROVED" | "DISMISSED" | "CHANGES_REQUESTED"))).for_each(|r| {
            last.insert(text(&r["user"]["login"]), r["state"] == "APPROVED");
        });
        Ok(if last.values().any(|ok| *ok) { "approved" } else { "waiting" })
    }
}

impl GitLab {
    /// O MR e o estado do último pipeline dele.
    fn work_pull(&self, owner: &str, repo: &str, look: Look) -> Result<Option<(Pull, bool, &'static str)>, String> {
        let proj = gitlab::project_id(owner, repo)?;
        let number = match look {
            Look::Number(n) => n,
            Look::Branch(name, sha) => {
                let all = self.call("GET", &format!("/projects/{proj}/merge_requests?state=all&source_branch={}&order_by=created_at&sort=desc&per_page=10", gitlab::percent_encode(name)), None)?;
                match pick(list(&all).map(|v| (gitlab::pull(v), false)).filter(|(p, _)| p.head == name).collect(), sha) {
                    Some((p, _)) => p.number,
                    None => return Ok(None),
                }
            }
        };
        let v = self.call("GET", &format!("/projects/{proj}/merge_requests/{number}"), None)?;
        let ci = v["head_pipeline"]["status"].as_str().map_or("neutral", |s| match s {
            "waiting_for_resource" | "scheduled" => "running",
            s => ci_word(s, Some(s)),
        });
        Ok(Some((gitlab::pull(&v), v["state"] == "merged", joined([ci].into_iter()))))
    }

    fn work_review(&self, owner: &str, repo: &str, number: u64) -> Result<&'static str, String> {
        let people = self.reviewers(owner, repo, number)?;
        let any = |word: &str| people.iter().any(|(_, state)| state == word);
        if any("requested_changes") {
            return Ok("changes");
        }
        if any("approved") {
            return Ok("approved");
        }
        // Quem aprova sem ser revisor só aparece aqui.
        let v = self.call("GET", &format!("/projects/{}/merge_requests/{number}/approvals", gitlab::project_id(owner, repo)?), None)?;
        Ok(if list(&v["approved_by"]).next().is_some() { "approved" } else { "waiting" })
    }
}

/// O PR como está agora. CI e revisão que não deu para ler ficam "unknown", nunca um "ok" inventado.
pub(crate) fn read_pull(client: &Forge, owner: &str, repo: &str, look: Look, now: i64) -> Result<Option<PullRef>, String> {
    let provider = client.provider_id();
    let or = |r: Result<&'static str, String>| r.unwrap_or("unknown").to_string();
    Ok(match client {
        Forge::GitHub(c) => c.work_pull(owner, repo, look)?.map(|(p, merged)| {
            let mut out = reference(provider, &p, merged, now);
            if out.state == "open" {
                out.ci = or(c.work_ci(owner, repo, &p.head_sha));
                out.review = or(c.work_review(owner, repo, &p));
            }
            out
        }),
        Forge::GitLab(c) => c.work_pull(owner, repo, look)?.map(|(p, merged, ci)| {
            let mut out = reference(provider, &p, merged, now);
            if out.state == "open" {
                out.ci = ci.into();
                out.review = or(c.work_review(owner, repo, p.number));
            }
            out
        }),
    })
}

#[derive(Debug, Default, Serialize)]
pub struct Refreshed {
    changed: bool,
    /// Trabalho e por que o PR dele não foi lido.
    errors: Vec<(String, String)>,
    /// O que merece um aviso: trabalho, título e "merged", "ci_failed" ou "changes".
    news: Vec<(String, String, &'static str)>,
}

/// O que mudou de importante entre duas leituras.
pub(crate) fn news(before: Option<&PullRef>, now: &PullRef) -> Option<&'static str> {
    let b = before.filter(|b| b.number == now.number)?;
    if now.state == "merged" && b.state != "merged" {
        return Some("merged");
    }
    if now.ci == "failed" && b.ci != "failed" {
        return Some("ci_failed");
    }
    (now.review == "changes" && b.review != "changes").then_some("changes")
}

/// Lê os PRs destes trabalhos. `max_age`: segundos em que uma leitura ainda serve; zero lê sempre.
#[tauri::command]
pub async fn ai_work_refresh(app: State<'_, App>, ids: Vec<String>, max_age: i64) -> Result<Refreshed, String> {
    blocking(app, move |a| {
        let now = sessions::now_unix();
        let mut out = Refreshed::default();
        let mut forges: HashMap<i64, Result<(Forge, String, String, String), String>> = HashMap::new();
        for id in ids.into_iter().take(60) {
            let (s, w) = {
                let db = a.db.lock().unwrap();
                match sessions::get_session(&db, &id) {
                    Ok(s) => (s, work::load(&db, &id)?),
                    Err(_) => continue,
                }
            };
            // Um PR que saia da `main` não é deste trabalho.
            if work::in_place(&s) {
                continue;
            }
            let last = w.pull.as_ref().map_or(0, |p| p.read_at).max(w.looked_at);
            if w.pull.as_ref().is_some_and(|p| p.state == "merged") || (max_age > 0 && now - last < max_age) {
                continue;
            }
            let Ok(repo) = a.repo(s.project_id) else { continue };
            let sha = repo.branch_sha(&s.branch).ok().flatten().unwrap_or_default();
            let look = match &w.pull {
                Some(p) if p.state == "open" => Look::Number(p.number),
                // Só procura por um PR feito por fora quando a branch já foi enviada.
                _ => {
                    let sent = repo.remote_name().is_ok_and(|r| repo.rev(&format!("{r}/{}", s.branch)).is_ok());
                    match &w.pull {
                        Some(p) if !sent => Look::Number(p.number),
                        None if !sent => continue,
                        _ => Look::Branch(&s.branch, &sha),
                    }
                }
            };
            let forge = forges.entry(s.project_id).or_insert_with(|| a.forge_of(s.project_id).map(|(c, source, o, n)| (c.quick(), source, o, n)));
            let (client, source, owner, name) = match forge {
                Ok(f) => f,
                // Um remoto que não é GitHub nem GitLab não é um erro: só não há PR para ler.
                Err(e) => {
                    if w.pull.is_some() {
                        out.errors.push((id, e.clone()));
                    }
                    continue;
                }
            };
            if max_age > 0 && tight(client.rate_limit(), now).is_some() {
                out.errors.push((id, ts!("Perto do limite de consultas do serviço. O app espera renovar.", "Close to the service's request limit. The app is waiting for it to reset.").into()));
                continue;
            }
            match read_pull(client, owner, name, look, now) {
                Ok(found) => {
                    if let Some(p) = &found {
                        if let Some(kind) = news(w.pull.as_ref(), p) {
                            out.news.push((id.clone(), format!("#{} {}", p.number, p.title), kind));
                        }
                    }
                    // Sem achar pela branch, o que já se sabia continua valendo.
                    let next = found.or_else(|| w.pull.clone().map(|p| PullRef { read_at: now, ..p }));
                    out.changed |= next != w.pull;
                    // Só na virada: um ajuste em andamento num PR já aberto não volta para a revisão sozinho.
                    let turned = next.as_ref().filter(|p| w.pull.as_ref().is_none_or(|old| old.state != p.state));
                    let column = turned.as_ref().and_then(|p| match p.state.as_str() {
                        "merged" => Some(crate::tasks::DONE),
                        "open" => Some(crate::tasks::REVIEW),
                        _ => None,
                    });
                    let turned = turned.is_some();
                    work::change(&a.db.lock().unwrap(), &id, |w| {
                        w.pull = next;
                        w.looked_at = now;
                    })?;
                    if let Some(column) = column {
                        a.card_goes(&id, column);
                    }
                    if turned {
                        let _ = a.handle.emit("tasks-changed", ());
                    }
                }
                Err(e) => out.errors.push((id, with_context(e, owner, name, source))),
            }
        }
        Ok(out)
    })
    .await
}

/// Vínculo guardado e lido do serviço para virar um pedido à IA.
pub(crate) fn pull_fix_text(a: &App, s: &AiSessionRecord, pull: Option<&PullRef>, ci: bool) -> Result<String, String> {
    let known = pull.ok_or(ts!("Este trabalho ainda não tem um PR.", "This work has no PR yet."))?;
    let (client, source, owner, name) = a.forge_of(s.project_id)?;
    let rules = crate::org::project_of(a, s.project_id).ok().flatten().map(|p| p.rules).unwrap_or_default();
    build_pull_fix(&client, &owner, &name, known.number, &rules, ci).map_err(|e| with_context(e, &owner, &name, &source))
}

pub(crate) fn build_pull_fix(client: &Forge, owner: &str, name: &str, number: u64, rules: &[String], ci: bool) -> Result<String, String> {
    let pull = client.pull(owner, name, number)?;
    if ci {
        let log = failed_jobs_log(client, owner, name, &pull)?.ok_or(ts!("O CI deste PR não está falhando agora. Atualize a tela.", "This PR's CI is not failing now. Refresh the screen."))?;
        return Ok(fix_text(&tr!("O CI do PR #{number} falhou.", "The CI of PR #{number} failed."), "ci-log", &log));
    }
    let talk = match client {
        Forge::GitHub(c) => c.talk(owner, name, number)?,
        Forge::GitLab(c) => c.talk(owner, name, number)?,
    };
    // O texto de um review também pede mudanças, mesmo sem comentário na linha.
    let bodies: Vec<_> = talk.opinions.iter().filter(|o| o.verdict == Verdict::Changes && !o.body.trim().is_empty()).map(|o| crate::forge_review::Thread {
        id: String::new(), path: None, line: None, old_side: false, resolved: None, outdated: false, url: String::new(),
        notes: vec![crate::forge_review::Note { author: o.author.clone(), body: o.body.clone(), at: o.at.clone() }],
    }).collect();
    let open: Vec<_> = talk.threads.iter().filter(|t| t.resolved != Some(true)).chain(&bodies).take(40).collect();
    if open.is_empty() {
        return Err(ts!("Não há comentários em aberto neste PR.", "There are no open comments on this PR.").into());
    }
    Ok(fix_prompt(&pull, &open, rules))
}

// Entregar -----------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sending {
    pub branch: String,
    pub remote: String,
    /// A base como o serviço a chama, sem o nome do remoto.
    pub base: String,
    /// A base não existe no remoto, pelo que o último fetch viu.
    pub base_missing: bool,
    pub head_sha: String,
    /// O que o PR terá.
    pub commits: Vec<Commit>,
    /// Quantos deles ainda não foram enviados.
    pub unsent: usize,
    /// O remoto tem commits desta branch que não estão aqui: o envio seria recusado.
    pub behind: bool,
    /// Sem commit: não vai.
    pub dirty: Vec<String>,
    /// Assina o que foi mostrado.
    pub token: String,
}

pub(crate) fn sending(repo: &Repo, wt: Option<&Repo>, branch: &str, base: &str, pull: Option<&PullRef>) -> Result<Sending, String> {
    let remote = repo.remote_name()?;
    let base = base.strip_prefix(&format!("{remote}/")).unwrap_or(base).to_string();
    let head_sha = repo.branch_sha(branch)?.ok_or_else(|| tr!("A branch `{branch}` não existe mais.", "The branch `{branch}` no longer exists."))?;
    let there = format!("{remote}/{base}");
    let base_missing = repo.rev(&there).is_err();
    let commits = repo.only_in(&head_sha, &[if base_missing { &base } else { &there }])?;
    let sent = repo.rev(&format!("{remote}/{branch}")).ok();
    let behind = sent.as_deref().is_some_and(|s| !repo.contains(&head_sha, s));
    let dirty: Vec<String> = match wt {
        Some(wt) => wt.changes()?.files.into_iter().map(|f| f.path).collect(),
        None => Vec::new(),
    };
    // O remoto pode ter perdido a branch: aí ela precisa ir de novo.
    let unsent = if sent.is_none() && pull.is_none() { commits.len() } else { unsent(repo, &head_sha, pull) };
    let token = hex(&[branch.as_bytes(), remote.as_bytes(), base.as_bytes(), head_sha.as_bytes(), dirty.join("\0").as_bytes()]);
    Ok(Sending { branch: branch.into(), remote, base, base_missing, head_sha, commits, unsent, behind, dirty, token })
}

/// O que a pessoa confirmou ainda é o que há para enviar?
pub(crate) fn confirm(s: &Sending, token: &str, leave_out: bool) -> Result<(), String> {
    if s.token != token {
        return Err(ts!("O trabalho mudou depois desta tela. Nada foi enviado. Confira de novo.", "The work changed after this screen. Nothing was sent. Check again.").into());
    }
    if !s.dirty.is_empty() && !leave_out {
        return Err(tr!("Há {} arquivo(s) sem commit, que não vão no PR. Faça commit ou confirme que ficam de fora.", "There are {} uncommitted file(s), which do not go in the PR. Commit them or confirm they stay out.", s.dirty.len()));
    }
    if s.commits.is_empty() {
        return Err(ts!("Não há commits para enviar.", "There are no commits to send.").into());
    }
    Ok(())
}

pub(crate) fn send(repo: &Repo, s: &Sending) -> Result<(), String> {
    repo.push_branch(&s.remote, &s.branch).map(|_| ()).map_err(|e| {
        if s.behind || e.contains("[rejected]") {
            tr!("O remoto recusou o envio: ele tem commits que não estão aqui. Traga-os pelo terminal; o app nunca força um push.\n{e}", "The remote refused the push: it has commits that are not here. Bring them in through the terminal; the app never forces a push.\n{e}")
        } else {
            e
        }
    })
}

/// "Closes" fecha a issue nos dois serviços quando o PR entra na branch padrão.
pub(crate) fn closes(number: u64) -> String {
    format!("Closes #{number}")
}

#[derive(Serialize)]
pub struct Plan {
    #[serde(flatten)]
    sending: Sending,
    /// `dono/repositório`, ou o endereço do remoto.
    place: String,
    forge: String,
    /// O PR aberto deste trabalho: aí só se enviam os commits novos.
    pull: Option<PullRef>,
    title: String,
    body: String,
    closes: Option<String>,
}

fn title_for(s: &AiSessionRecord, w: &work::Work, task: Option<&str>, commits: &[Commit]) -> String {
    // Sem tarefa nem issue, o assunto do commit diz mais que o pedido feito à IA.
    if w.issue.is_none() && task.is_none() && commits.len() == 1 {
        return commits[0].subject.clone();
    }
    title_of(s, w, task)
}

fn gather(a: &App, id: &str) -> Result<(AiSessionRecord, work::Work, Repo, Sending), String> {
    let (s, w) = {
        let db = a.db.lock().unwrap();
        (sessions::get_session(&db, id)?, work::load(&db, id)?)
    };
    if work::in_place(&s) {
        return Err(tr!("Este trabalho foi feito direto em `{}`: não há PR a abrir.", "This work was done directly on `{}`: there is no PR to open.", s.branch));
    }
    let repo = a.repo(s.project_id)?;
    let wt = sessions::at_hand(&repo, &s).then(|| sessions::open_worktree_repo(repo.runner(), &s.worktree_path)).transpose()?;
    let open = w.pull.as_ref().filter(|p| p.state == "open");
    let sending = sending(&repo, wt.as_ref(), &s.branch, &s.base_branch, open)?;
    Ok((s, w, repo, sending))
}

/// O que será enviado, para confirmar. Não muda nada nem usa a rede.
#[tauri::command]
pub async fn ai_session_ship_plan(app: State<'_, App>, id: String) -> Result<Plan, String> {
    blocking(app, move |a| plan(&a, &id)).await
}

pub(crate) fn plan(a: &App, id: &str) -> Result<Plan, String> {
    let (s, w, repo, sending) = gather(a, id)?;
    let task = work::inputs(&a.db.lock().unwrap(), &s)?.task.map(|t| t.0);
    let (place, forge) = match a.forge_of(s.project_id) {
        Ok((c, _, owner, name)) => (format!("{owner}/{name}"), c.label().to_string()),
        Err(_) => (crate::remote::hide_secrets(&repo.remote_url().unwrap_or_default()), String::new()),
    };
    let changes = sending.commits.iter().rev().take(50).map(|c| format!("- {}", c.subject)).collect::<Vec<_>>().join("\n");
    let closes = w.issue.as_ref().map(|i| closes(i.number));
    let body = [changes, closes.clone().unwrap_or_default()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n");
    Ok(Plan { title: title_for(&s, &w, task.as_deref(), &sending.commits), body, closes, place, forge, pull: w.pull.filter(|p| p.state == "open"), sending })
}

/// Envia a branch e abre o PR, ou só envia, se ele já está aberto. `token`: o que a tela mostrou.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ai_session_ship(app: State<'_, App>, id: String, token: String, leave_out: bool, title: String, body: String, draft: bool) -> Result<PullRef, String> {
    blocking(app, move |a| ship(&a, &id, &token, leave_out, &title, &body, draft)).await
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn ship(a: &App, id: &str, token: &str, leave_out: bool, title: &str, body: &str, draft: bool) -> Result<PullRef, String> {
    let (s, w, repo, sending) = gather(a, id)?;
    sessions::idle(a, &s)?;
    confirm(&sending, token, leave_out)?;
    let now = sessions::now_unix();
    let save = |p: PullRef| -> Result<PullRef, String> {
        work::change(&a.db.lock().unwrap(), id, |w| w.pull = Some(p.clone()))?;
        a.card_goes(id, crate::tasks::REVIEW);
        Ok(p)
    };
    if let Some(p) = w.pull.filter(|p| p.state == "open") {
        send(&repo, &sending)?;
        // O CI e a revisão de antes eram do commit antigo: a tela lê de novo.
        return save(PullRef { head_sha: sending.head_sha, ci: "unknown".into(), read_at: 0, ..p });
    }
    let (title, branch, base) = sessions::validate_pr_request(title, &sending.branch, &sending.base)?;
    let (client, _, owner, name) = a.forge_of(s.project_id)?;
    if client.token().is_none() {
        return Err(tr!("Conecte o {} em Configurações para abrir o PR.", "Connect {} in Settings to open the PR.", client.label()));
    }
    // Antes de enviar: um PR barrado pela equipe não deixa a branch no remoto pela metade.
    if !draft {
        a.check_pre_review(s.project_id, &branch, &base)?;
    }
    send(&repo, &sending)?;
    let look = Look::Branch(&branch, "");
    if let Some(p) = read_pull(&client, &owner, &name, look, now).ok().flatten() {
        return save(p);
    }
    let pull = a
        .create_pull_for_branch(s.project_id, &branch, &base, &title, body, draft)
        .map_err(|e| tr!("A branch foi enviada, mas o PR não foi criado: {e}", "The branch was sent, but the PR was not created: {e}"))?;
    let _ = a.share_pre_review(s.project_id, &branch);
    save(PullRef { ci: "unknown".into(), read_at: 0, ..reference(client.provider_id(), &pull, false, now) })
}

/// Alguma execução falhou? Usado para achar os logs do PR.
pub(crate) fn failed_runs<'a>(runs: &'a [github::WorkflowRun]) -> Vec<&'a github::WorkflowRun> {
    let mut seen = HashSet::new();
    runs.iter().filter(|r| seen.insert(r.name.as_str())).filter(|r| is_ci_failure(r.conclusion.as_deref())).take(2).collect()
}
