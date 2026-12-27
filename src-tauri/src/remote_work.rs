//! Execuções das fases e trabalhos pelo celular. O andamento da execução vai junto com a batida, em
//! `work_info`; o resto são pedidos na mesma fila dos PRs, com uma chave própria por projeto.
//!
//! O celular vê, para uma execução, pede a revisão por outra IA e abre o PR. Começar uma execução não
//! existe aqui: o ralph trabalha com acesso total ao computador, e quem aceita isso está na frente dele.
//!
//! Submódulo de `remote`: usa a fila de `remote_pr`, o login e o registro de auditoria de lá.

use super::*;
use crate::ai_sessions as sessions;
use crate::harness::phone;
use crate::ssh::cut;
use crate::work;
use crate::work_ship as delivery;
use crate::work_talk;
use std::sync::atomic::AtomicBool;

/// Ler o que a IA gastou percorre as sessões dela no disco: não a cada batida.
const SPENT_EVERY: Duration = Duration::from_secs(60);
const PATCH_MAX: usize = 200_000;
const FILES_MAX: usize = 500;

/// O último consumo lido de cada execução em andamento, e quando.
#[derive(Clone, Default)]
pub(super) struct Spent {
    known: Arc<Mutex<BTreeMap<i64, (Instant, Option<(u64, f64)>)>>>,
}

/// Um envio pedido pelo celular, já conferido. `token` assina o que a pessoa viu na tela.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Ship {
    pub id: String,
    pub token: String,
    pub title: String,
    pub body: String,
    pub draft: bool,
    pub leave_out: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum WorkAction {
    List,
    Detail(String),
    Diff(String, String),
    Review(String),
    Ship(Ship),
    /// `turn`: a hora da pergunta que a pessoa leu. Se a conversa andou, a resposta não vale.
    Reply { id: String, turn: i64, text: String },
    Stop(i64),
}

impl WorkAction {
    /// `None`: não é um pedido de trabalho. Tudo o que vem do servidor é tratado como hostil.
    pub fn parse(kind: &str, params: &Value) -> Option<Result<Self, String>> {
        let bad = || ts!("Pedido inválido", "Invalid request").to_string();
        let id = || params["id"].as_str().filter(|i| (1..=100).contains(&i.len()) && i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).map(String::from).ok_or_else(bad);
        Some(match kind {
            "works" => Ok(WorkAction::List),
            "work" => id().map(WorkAction::Detail),
            "work_review" => id().map(WorkAction::Review),
            "work_diff" => id().and_then(|id| match params["path"].as_str().filter(|p| pr::valid_path(p)) {
                Some(path) => Ok(WorkAction::Diff(id, path.into())),
                None => Err(ts!("Arquivo inválido", "Invalid file").into()),
            }),
            "work_reply" => (|| {
                let text = pr::clean_text(params["text"].as_str().ok_or_else(bad)?, 8000, true)?;
                if text.trim().is_empty() {
                    return Err(ts!("Escreva a resposta.", "Write the answer.").into());
                }
                Ok(WorkAction::Reply { id: id()?, turn: params["turn"].as_i64().filter(|t| *t > 0).ok_or_else(bad)?, text })
            })(),
            "run_stop" => params["run"].as_i64().filter(|r| *r > 0).map(WorkAction::Stop).ok_or_else(bad),
            "work_ship" => (|| {
                let flag = |key: &str| params[key].as_bool().ok_or_else(bad);
                let token = params["token"].as_str().filter(|t| (16..=128).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_hexdigit())).ok_or_else(bad)?;
                Ok(WorkAction::Ship(Ship {
                    id: id()?,
                    token: token.into(),
                    title: pr::clean_text(params["title"].as_str().ok_or_else(bad)?, 200, false)?,
                    body: pr::clean_text(params["body"].as_str().ok_or_else(bad)?, 60_000, true)?,
                    draft: flag("draft")?,
                    leave_out: flag("leave_out")?,
                }))
            })(),
            _ => return None,
        })
    }

    /// O que vai para a auditoria. Ler não entra.
    pub fn audit(&self) -> Option<String> {
        match self {
            WorkAction::Review(id) => Some(tr!("Revisar o trabalho {id} com outra IA", "Review work {id} with another AI")),
            WorkAction::Ship(s) => Some(tr!("Enviar o trabalho {} para o PR", "Send work {} to the PR", s.id)),
            WorkAction::Reply { id, .. } => Some(tr!("Responder à IA no trabalho {id}", "Answer the AI in work {id}")),
            WorkAction::Stop(run) => Some(tr!("Parar a execução {run}", "Stop run {run}")),
            _ => None,
        }
    }
}

fn https(url: &str) -> Option<&str> {
    url.starts_with("https://").then_some(url)
}

fn pull_json(p: &work::PullRef) -> Value {
    json!({ "number": p.number, "title": cut(&p.title, 300), "url": https(&p.url), "state": p.state, "draft": p.draft, "ci": p.ci, "review": p.review })
}

/// A pergunta da IA, quando a conversa parou à espera da pessoa. `can`: dá para responder daqui; se a IA
/// mexeu no histórico do Git, é preciso olhar no computador antes.
fn ask_json(t: &work_talk::Talk) -> Option<Value> {
    if t.status != "waiting" {
        return None;
    }
    let text = if t.summary.trim().is_empty() { &t.error } else { &t.summary };
    Some(json!({ "turn": t.updated_at, "why": t.why, "can": t.why != "moved", "text": cut(&hide_secrets(text), 6000) }))
}

/// O trabalho em poucas linhas. A etapa é a de terminal fechado, a não ser que o ralph esteja nele.
fn brief(v: &sessions::AiSessionView) -> Value {
    let stage = if v.running { &v.work.stages.working } else { &v.work.stages.off };
    json!({
        "id": v.id,
        "title": cut(&v.work.title, 300),
        "task": v.work.task_title.as_deref().map(|t| cut(t, 300)),
        "issue": v.work.issue.as_ref().map(|i| json!({ "number": i.number, "url": https(&i.url) })),
        "branch": cut(&v.branch, 200),
        "base": cut(&v.base_branch, 200),
        "agent": v.agent,
        "running": v.running,
        "in_project": v.in_project,
        "folder": v.worktree_exists,
        "files": v.changed_files,
        "commits": v.ahead_commits,
        "unsent": v.work.unsent,
        "step": stage.step,
        "why": stage.why,
        "tests": v.work.tests,
        "tests_label": v.work.check.as_ref().map(|c| cut(&c.label, 200)),
        "trial": v.work.trial,
        "review": v.work.review,
        "findings": v.work.findings,
        "pull": v.work.pull.as_ref().map(pull_json),
        "ask": v.work.talk.as_ref().and_then(ask_json),
        "updated_at": v.updated_at,
    })
}

fn review_json(r: &sessions::WorktreeCrossReview) -> Value {
    let findings: Vec<Value> = r.review.findings.iter().enumerate().take(200).map(|(index, f)| json!({
        "index": index,
        "severity": f.severity,
        "file": cut(&f.file, 300),
        "line": f.line,
        "title": cut(&f.title, 300),
        "description": cut(&f.description, 6000),
        "suggestion": f.suggestion.as_deref().map(|s| cut(s, 6000)),
    })).collect();
    json!({
        "provider": r.reviewer_provider,
        "model": r.reviewer_model,
        "created_at": r.created_at,
        "summary": cut(&r.review.summary, 8000),
        "findings": findings,
        "total": r.review.findings.len(),
        "unparsed": r.review.unparsed.iter().take(5).map(|s| cut(s, 6000)).collect::<Vec<_>>(),
    })
}

/// Separa o diff por arquivo: caminho, linhas a mais, a menos e o texto.
pub(super) fn split_diff(diff: &str) -> Vec<(String, u32, u32, String)> {
    let mut out: Vec<(String, u32, u32, String)> = Vec::new();
    let mut inside = false;
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            inside = false;
            // Com os prefixos fixos, o nome novo é o que vem depois do último " b/".
            let path = line.rsplit_once(" b/").map_or("", |(_, p)| p).trim_end_matches('"');
            out.push((path.into(), 0, 0, String::new()));
        }
        let Some(file) = out.last_mut() else { continue };
        if !inside {
            if let Some(path) = line.strip_prefix("+++ b/") {
                file.0 = path.trim_end_matches('\t').into();
            }
        }
        inside |= line.starts_with("@@");
        if inside && line.starts_with('+') {
            file.1 += 1;
        } else if inside && line.starts_with('-') {
            file.2 += 1;
        }
        file.3.push_str(line);
        file.3.push('\n');
    }
    out
}

fn letter(patch: &str) -> &'static str {
    let head = patch.split("\n@@").next().unwrap_or("");
    [("\nnew file mode", "A"), ("\ndeleted file mode", "D"), ("\nrename from", "R")].into_iter().find(|(mark, _)| head.contains(mark)).map_or("M", |(_, l)| l)
}

/// O que o PR levaria: só o que tem commit, contra a base.
fn branch_diff(a: &App, s: &sessions::AiSessionRecord) -> Result<Vec<(String, u32, u32, String)>, String> {
    let repo = a.repo(s.project_id)?;
    let start = if work::in_place(s) { work::load(&a.db.lock().unwrap(), &s.id)?.start } else { String::new() };
    let base = work::since(s, &start);
    Ok(split_diff(&repo.diff_branch(base.strip_prefix("origin/").unwrap_or(base), &s.branch)?))
}

/// O trabalho, só se for deste projeto: um projeto liberado não abre os outros.
fn owned(a: &App, local: i64, id: &str) -> Result<sessions::AiSessionRecord, String> {
    sessions::get_session(&a.db.lock().unwrap(), id).ok().filter(|s| s.project_id == local).ok_or_else(|| ts!("Este trabalho não existe mais neste projeto.", "This work no longer exists in this project.").into())
}

fn list(a: &App, local: i64) -> Result<Value, String> {
    let works: Vec<Value> = sessions::views(a, |s, _| s.project_id == local)?.iter().take(40).map(brief).collect();
    // Fora do Linux não há execuções, mas os trabalhos existem.
    let mut out = phone::runs(a, local).unwrap_or_else(|_| json!({ "runs": [], "phases": [] }));
    out["works"] = json!(works);
    Ok(out)
}

fn detail(a: &App, local: i64, id: &str) -> Result<Value, String> {
    let s = owned(a, local, id)?;
    let view = sessions::views(a, |v, _| v.id == id)?.into_iter().next().ok_or(ts!("Este trabalho não existe mais neste projeto.", "This work no longer exists in this project."))?;
    let files = branch_diff(a, &s).unwrap_or_default();
    let review = sessions::get_cross_review_db(&a.db.lock().unwrap(), id)?;
    let review_with = a.settings()?.review;
    let mut out = brief(&view);
    let list: Vec<Value> = files.iter().take(FILES_MAX).map(|(path, add, del, patch)| json!({ "path": cut(path, 1000), "code": letter(patch), "add": add, "del": del })).collect();
    out["changes"] = json!(list);
    out["changes_total"] = json!(files.len());
    out["verdict"] = json!(review.as_ref().map(review_json));
    out["using"] = json!(crate::ai::provider(&review_with.provider).map(|p| if review_with.model.is_empty() { p.name.to_string() } else { format!("{} · {}", p.name, review_with.model) }).unwrap_or_default());
    // Sem remoto, ou sem commits, não há o que enviar: a tela mostra o motivo.
    match delivery::plan(a, id) {
        Ok(plan) => out["ship"] = json!(plan),
        Err(e) => out["ship_error"] = json!(cut(&e, 500)),
    }
    Ok(out)
}

fn diff(a: &App, local: i64, id: &str, path: &str) -> Result<Value, String> {
    let files = branch_diff(a, &owned(a, local, id)?)?;
    let (path, add, del, patch) = files.into_iter().find(|f| f.0 == path).ok_or(ts!("Este arquivo não faz parte do trabalho.", "This file is not part of the work."))?;
    let end = (0..=patch.len().min(PATCH_MAX)).rev().find(|i| patch.is_char_boundary(*i)).unwrap_or(0);
    Ok(json!({ "path": path, "code": letter(&patch), "add": add, "del": del, "patch": patch[..end], "truncated": end < patch.len() }))
}

impl App {
    /// Atende um pedido do celular sobre os trabalhos do projeto `local`.
    pub(super) fn remote_work(&self, local: i64, action: &WorkAction, cancel: &AtomicBool) -> Result<Value, String> {
        match action {
            WorkAction::List => list(self, local),
            WorkAction::Detail(id) => detail(self, local, id),
            WorkAction::Diff(id, path) => diff(self, local, id, path),
            WorkAction::Review(id) => {
                let s = owned(self, local, id)?;
                sessions::idle(self, &s)?;
                let review = self.settings()?.review;
                let done = sessions::cross_review(self, id, &review.provider, &review.model, &review.effort, None, cancel)?;
                Ok(json!({ "verdict": review_json(&done) }))
            }
            WorkAction::Ship(s) => {
                owned(self, local, &s.id)?;
                let pull = delivery::ship(self, &s.id, &s.token, s.leave_out, &s.title, &s.body, s.draft)?;
                Ok(json!({ "pull": pull_json(&pull) }))
            }
            WorkAction::Reply { id, turn, text } => {
                owned(self, local, id)?;
                let talk = work_talk::find(&self.db.lock().unwrap(), id)?;
                if !talk.as_ref().and_then(ask_json).is_some_and(|q| q["can"] == true && q["turn"] == *turn) {
                    return Err(ts!("A conversa mudou desde que você abriu. Leia de novo antes de responder.", "The conversation changed since you opened it. Read it again before answering.").into());
                }
                work_talk::answer(self, id, text)?;
                Ok(json!({ "sent": true }))
            }
            WorkAction::Stop(run) => phone::stop(self, local, *run).map(|_| json!({ "stopping": run })),
        }
    }
}

impl Remote {
    /// O andamento da execução deste projeto, para a batida.
    pub(super) fn work_info(&self, a: &App, local: i64) -> Value {
        json!({
            "run": phone::live(a, local, |run| {
                let last = self.work.known.lock().unwrap().get(&run.id).copied();
                if let Some((_, spent)) = last.filter(|(at, _)| at.elapsed() < SPENT_EVERY) {
                    return spent;
                }
                let spent = phone::spent(a, run);
                let mut all = self.work.known.lock().unwrap();
                all.retain(|_, (at, _)| at.elapsed() < SPENT_EVERY * 10);
                all.insert(run.id, (Instant::now(), spent));
                spent
            }),
        })
    }

    /// O que uma execução tem de importante vira um aviso. Parada pela pessoa ou pelo fim do app, não.
    pub(crate) fn run_news(&self, run: &crate::harness::Run, status: &str, name: &str) -> Option<std::thread::JoinHandle<()>> {
        let title = match status {
            "done" => ts!("Execução das fases concluída", "Phases run finished"),
            "failed" => ts!("A execução das fases parou", "The phases run stopped"),
            "waiting" => ts!("Execução esperando o limite de uso", "Run waiting for the usage limit"),
            _ => return None,
        };
        let local = run.project_id;
        if !self.config().work.contains(&local) {
            return None;
        }
        let link = self.project_link(local, "/trabalhos");
        let notice = push::Notice { kind: push::Kind::Execucao, title: title.into(), project: Some(name.into()), tag: format!("execucao-{local}"), link, only: None };
        // A espera pelo limite pode ir e voltar: um aviso por hora basta.
        let ttl = if status == "waiting" { 3600 } else { 7 * 24 * 3600 };
        self.notify(notice, Some((format!("execucao:{}:{status}", run.id), ttl)))
    }
}

impl Remote {
    /// A IA parou com uma pergunta. O aviso não leva o texto: a tela de bloqueio do celular é pública.
    pub(crate) fn ask_news(&self, local: i64, id: &str, turn: i64, name: &str) -> Option<std::thread::JoinHandle<()>> {
        if !self.config().work.contains(&local) {
            return None;
        }
        let link = self.project_link(local, &format!("/trabalho/{id}/resumo"));
        let notice = push::Notice { kind: push::Kind::Ia, title: ts!("A IA precisa de você", "The AI needs you").into(), project: Some(name.into()), tag: format!("pergunta-{id}"), link, only: None };
        self.notify(notice, Some((format!("pergunta:{id}:{turn}"), 24 * 3600)))
    }
}

/// Responder à IA pelo celular, por projeto (precisa dos trabalhos liberados). Desligada por padrão.
#[tauri::command]
pub async fn remote_set_reply(app: State<'_, App>, id: i64, allowed: bool) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        let config = remote.config();
        let Some(uuid) = config.projects.get(&id).cloned() else {
            return Err(ts!("Libere o projeto antes", "Allow the project first").into());
        };
        if allowed && !config.work.contains(&id) {
            return Err(ts!("Marque \"Acompanhar execuções e trabalhos\" neste projeto antes", "Check \"Follow runs and work\" on this project first").into());
        }
        remote.update(|c| {
            if allowed {
                c.reply.insert(id);
            } else {
                c.reply.remove(&id);
            }
        })?;
        let row = remote.rest("PATCH", &format!("remote_projects?id=eq.{uuid}"), json!({ "reply_enabled": allowed }));
        if let (Err(e), true) = (&row, allowed) {
            // Banco antigo: a chave não fica ligada pela metade.
            remote.update(|c| {
                c.reply.remove(&id);
            })?;
            return Err(e.clone());
        }
        if !allowed {
            remote.rest("DELETE", &format!("pr_requests?project_id=eq.{uuid}&kind=eq.work_reply"), Value::Null)?;
        }
        remote.audit(&a.project(id).map(|p| p.name).unwrap_or_default(), ts!("trabalhos pelo celular", "work from the phone"), ts!("Responder à IA pelo celular", "Answer the AI from the phone"), on_off(allowed), here());
        Ok(status_of(remote))
    })
    .await
}

/// Trabalhos e execuções pelo celular, por projeto (precisa dos PRs liberados). Desligada por padrão.
#[tauri::command]
pub async fn remote_set_work(app: State<'_, App>, id: i64, allowed: bool) -> Result<Status, String> {
    blocking(app, move |a| {
        let remote = &a.remote;
        let config = remote.config();
        let Some(uuid) = config.projects.get(&id).cloned() else {
            return Err(ts!("Libere o projeto antes", "Allow the project first").into());
        };
        if allowed && !config.pr.contains(&id) {
            return Err(ts!("Marque \"PRs e code review pelo celular\" neste projeto antes", "Check \"PRs and code review from your phone\" on this project first").into());
        }
        remote.update(|c| {
            if allowed {
                c.work.insert(id);
            } else {
                c.work.remove(&id);
                c.reply.remove(&id);
            }
        })?;
        let info = if allowed { remote.work_info(&a, id) } else { Value::Null };
        let row = remote.rest("PATCH", &format!("remote_projects?id=eq.{uuid}"), json!({ "work_enabled": allowed, "work_info": info }));
        if let (Err(e), true) = (&row, allowed) {
            // Banco antigo: a chave não fica ligada pela metade.
            remote.update(|c| {
                c.work.remove(&id);
            })?;
            return Err(e.clone());
        }
        if !allowed {
            remote.rest("DELETE", &format!("pr_requests?project_id=eq.{uuid}&kind=in.(works,work,work_diff,work_review,work_ship,work_reply,run_stop)"), Value::Null)?;
            let _ = remote.rest("PATCH", &format!("remote_projects?id=eq.{uuid}"), json!({ "reply_enabled": false }));
        }
        remote.audit(&a.project(id).map(|p| p.name).unwrap_or_default(), ts!("trabalhos pelo celular", "work from the phone"), ts!("Acompanhar execuções e trabalhos pelo celular", "Follow runs and work from the phone"), on_off(allowed), here());
        Ok(status_of(remote))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entradas_hostis_sao_recusadas() {
        let ship = |key: &str, value: Value| {
            let mut v = json!({ "id": "ai-1-2", "token": "0123456789abcdef", "title": "T", "body": "", "draft": false, "leave_out": false });
            v[key] = value;
            v
        };
        assert!(WorkAction::parse("work_ship", &ship("title", json!(" T "))).unwrap().is_ok_and(|a| matches!(a, WorkAction::Ship(s) if s.title == "T")));
        let bad = [
            ("work", json!({})),
            ("work", json!({ "id": "../../etc" })),
            ("work", json!({ "id": "a' OR 1=1" })),
            ("work", json!({ "id": "x".repeat(101) })),
            ("work_diff", json!({ "id": "ai-1-2", "path": "../x" })),
            ("work_diff", json!({ "id": "ai-1-2", "path": "/etc/passwd" })),
            ("work_reply", json!({ "id": "ai-1-2", "turn": 5, "text": "  " })),
            ("work_reply", json!({ "id": "ai-1-2", "turn": "5", "text": "sim" })),
            ("work_reply", json!({ "id": "../x", "turn": 5, "text": "sim" })),
            ("work_reply", json!({ "id": "ai-1-2", "turn": 5, "text": "x".repeat(8001) })),
            ("run_stop", json!({ "run": 0 })),
            ("run_stop", json!({ "run": "3" })),
            ("work_ship", ship("token", json!("curto"))),
            ("work_ship", ship("token", json!("zz23456789abcdef"))),
            ("work_ship", ship("title", json!("a\nb"))),
            ("work_ship", ship("draft", json!("true"))),
            ("work_ship", ship("leave_out", Value::Null)),
            ("work_ship", ship("body", json!("x".repeat(60_001)))),
        ];
        for (kind, params) in bad {
            assert!(WorkAction::parse(kind, &params).unwrap().is_err(), "{kind} {params}");
        }
        assert!(WorkAction::parse("run_start", &json!({ "run": 1 })).is_none());
    }

    #[test]
    fn separa_o_diff_por_arquivo_sem_confundir_conteudo_com_cabecalho() {
        let diff = "diff --git a/a.txt b/a.txt\nindex 1..2 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n--- isto era um comentario SQL\n+++ b/nao-e-arquivo\n igual\ndiff --git a/novo com espaço.md b/novo com espaço.md\nnew file mode 100644\n--- /dev/null\n+++ b/novo com espaço.md\t\n@@ -0,0 +1 @@\n+oi\ndiff --git a/velho.png b/velho.png\ndeleted file mode 100644\nBinary files a/velho.png and /dev/null differ\ndiff --git a/x.rs b/y.rs\nsimilarity index 100%\nrename from x.rs\nrename to y.rs\n";
        let files: Vec<_> = split_diff(diff).into_iter().map(|(p, a, d, t)| (p, a, d, letter(&t))).collect();
        assert_eq!(files, [("a.txt".into(), 1, 1, "M"), ("novo com espaço.md".into(), 1, 0, "A"), ("velho.png".into(), 0, 0, "D"), ("y.rs".into(), 0, 0, "R")]);
    }
}
