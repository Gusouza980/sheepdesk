//! Limpar um trabalho sem perder o que só existe neste computador. A recusa mora aqui, e não na tela:
//! sem o aceite do que se perde, nada é apagado.

use crate::ai_sessions::{self as sessions, AiSessionRecord};
use crate::git::{Commit, Repo};
use crate::work::{code_of, hex, Work};
use crate::{blocking, App};
use serde::Serialize;
use tauri::State;

/// Quantos nomes a tela recebe; a contagem é sempre a real.
const SHOWN: usize = 50;

pub(crate) struct Target<'a> {
    pub path: &'a str,
    pub branch: &'a str,
    pub base: &'a str,
    /// O último commit que um PR já mesclado levou. Com squash, os commits daqui não aparecem na base,
    /// mas o conteúdo está lá.
    pub merged: Option<&'a str>,
}

impl<'a> Target<'a> {
    pub fn of(s: &'a AiSessionRecord, work: &'a Work) -> Self {
        let merged = work.pull.as_ref().filter(|p| p.state == "merged" && !p.head_sha.is_empty()).map(|p| p.head_sha.as_str());
        Target { path: &s.worktree_path, branch: &s.branch, base: &s.base_branch, merged }
    }
}

/// O que deixaria de existir.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Loss {
    pub files: Vec<String>,
    pub files_total: usize,
    pub commits: Vec<String>,
    pub commits_total: usize,
    /// Não deu para conferir: na dúvida, conta como perda.
    pub unread: Option<String>,
    /// Assina exatamente esta perda. Vazio: nada se perde.
    pub token: String,
    /// Como a pasta e a branch estavam ao conferir.
    #[serde(skip)]
    pub state: String,
}

fn on_disk(repo: &Repo, path: &str) -> bool {
    sessions::worktree_exists_on_disk(repo.runner(), path)
}

pub(crate) fn loss(repo: &Repo, t: &Target, folder: bool, branch: bool) -> Result<Loss, String> {
    let mut out = Loss::default();
    let mut code = String::new();
    let mut commits: Vec<Commit> = Vec::new();
    if folder && on_disk(repo, t.path) {
        let read = || -> Result<_, String> {
            let wt = sessions::open_worktree_repo(repo.runner(), t.path)?;
            let head = wt.changes()?;
            let code = code_of(&wt, &sessions::host_dir_for_runner(repo.runner(), t.path))?;
            // Fora de uma branch, os commits somem junto com a pasta.
            let loose = if head.branch.starts_with('(') { wt.only_in(&wt.head_sha()?, &["--branches", "--remotes"])? } else { Vec::new() };
            Ok((head.files, code, loose))
        };
        match read() {
            Ok((files, stamp, loose)) => {
                code = stamp;
                out.files_total = files.len();
                out.files = files.into_iter().take(SHOWN).map(|f| f.path).collect();
                commits = loose;
            }
            Err(e) => out.unread = Some(e),
        }
    }
    if branch {
        if let Some(head) = repo.branch_sha(t.branch)? {
            out.state = head.clone();
            let delivered = t.merged.is_some_and(|sent| sent == head || repo.contains(sent, &head));
            if !delivered {
                commits.extend(repo.only_in(&head, &["--remotes", t.base])?);
            }
        }
    }
    out.state = format!("{} {code}", out.state);
    out.commits_total = commits.len();
    if out.files_total + out.commits_total > 0 || out.unread.is_some() {
        let ids = commits.iter().map(|c| c.hash.as_str()).collect::<Vec<_>>().join(" ");
        out.token = hex(&[t.path.as_bytes(), t.branch.as_bytes(), &[folder as u8, branch as u8], code.as_bytes(), ids.as_bytes(), out.unread.as_deref().unwrap_or("").as_bytes()]);
    }
    out.commits = commits.into_iter().take(SHOWN).map(|c| format!("{} {}", c.hash, c.subject)).collect();
    Ok(out)
}

fn refusal(l: &Loss, seen: bool) -> String {
    if seen {
        return ts!("O que se perderia mudou desde o aviso. Nada foi apagado. Confira de novo.", "What would be lost changed since the warning. Nothing was deleted. Check again.").into();
    }
    if let Some(e) = &l.unread {
        return tr!("Não deu para conferir se há trabalho nesta pasta, então nada foi apagado: {e}", "Could not check whether there is work in this folder, so nothing was deleted: {e}");
    }
    tr!(
        "Nada foi apagado: há trabalho que só existe aqui ({} arquivo(s) sem commit, {} commit(s) sem envio).",
        "Nothing was deleted: there is work that only exists here ({} uncommitted file(s), {} unsent commit(s)).",
        l.files_total,
        l.commits_total
    )
}

/// `accept`: a assinatura da perda que a pessoa viu e aceitou.
pub(crate) fn clean(repo: &Repo, t: &Target, folder: bool, branch: bool, accept: Option<&str>) -> Result<(), String> {
    // Antes de tudo, e com qualquer aceite: aqui dentro está o projeto inteiro.
    if folder && sessions::at_home(repo, t.path) {
        return Err(ts!("Esta é a pasta do próprio projeto, e o app nunca a remove. Nada foi apagado.", "This is the project's own folder, and the app never removes it. Nothing was deleted.").into());
    }
    let found = loss(repo, t, folder, branch)?;
    let accepted = !found.token.is_empty();
    if accepted && accept != Some(found.token.as_str()) {
        return Err(refusal(&found, accept.is_some()));
    }
    let listed = repo.worktree_list()?;
    let head = if branch { repo.branch_sha(t.branch)? } else { None };
    if head.is_some() {
        // O git recusaria só no fim, com a pasta já removida.
        let other = listed.iter().find(|w| w.branch.as_deref() == Some(t.branch) && !(folder && sessions::paths_match(&w.path, t.path)));
        if let Some(w) = other {
            return Err(tr!("A branch `{}` está aberta em {}. Troque de branch lá, ou deixe a branch como está. Nada foi apagado.", "The branch `{}` is open in {}. Switch branches there, or keep the branch. Nothing was deleted.", t.branch, w.path));
        }
    }
    if folder {
        let known = listed.iter().any(|w| sessions::paths_match(&w.path, t.path));
        if known || on_disk(repo, t.path) {
            // Com submódulos o git só remove à força; aqui já se sabe que não há o que perder.
            let modules = std::path::Path::new(&sessions::host_dir_for_runner(repo.runner(), t.path)).join(".gitmodules").exists();
            repo.worktree_remove(t.path, accepted || modules).map_err(|e| tr!("A pasta do trabalho não foi removida: {e}", "The work folder was not removed: {e}"))?;
        }
    }
    if head.is_some() {
        if repo.branch_sha(t.branch)? != head {
            return Err(ts!("A branch recebeu commits agora e não foi apagada. Confira de novo.", "The branch just received commits and was not deleted. Check again.").into());
        }
        repo.delete_branch(t.branch, false, true)?;
    }
    Ok(())
}

/// A branch que já existia antes do trabalho não é dele.
pub(crate) fn keeps(work: &Work, branch: bool) -> Result<(), String> {
    if branch && !work.start.is_empty() {
        return Err(ts!("Esta branch já existia antes do trabalho, e a limpeza não a apaga. Nada foi apagado.", "This branch already existed before the work, and cleaning up does not delete it. Nothing was deleted.").into());
    }
    Ok(())
}

fn target(a: &App, id: &str) -> Result<(AiSessionRecord, Work), String> {
    let db = a.db.lock().unwrap();
    Ok((sessions::get_session(&db, id)?, crate::work::load(&db, id)?))
}

/// Remove o que foi pedido e, só se tudo deu certo, esquece a sessão.
pub(crate) fn clean_session(a: &App, id: &str, folder: bool, branch: bool, accept: Option<&str>) -> Result<(), String> {
    let (s, work) = target(a, id)?;
    sessions::idle(a, &s)?;
    keeps(&work, branch)?;
    if folder || branch {
        clean(&a.repo(s.project_id)?, &Target::of(&s, &work), folder, branch, accept)?;
    }
    sessions::delete_session_db(&a.db.lock().unwrap(), &s.id)
}

pub(crate) fn session_loss(a: &App, id: &str, folder: bool, branch: bool) -> Result<Loss, String> {
    let (s, work) = target(a, id)?;
    if !folder && !branch {
        return Ok(Loss::default());
    }
    keeps(&work, branch)?;
    loss(&a.repo(s.project_id)?, &Target::of(&s, &work), folder, branch)
}

/// O que se perderia. Não muda nada.
#[tauri::command]
pub async fn ai_session_loss(app: State<'_, App>, id: String, remove_worktree: bool, delete_branch: bool) -> Result<Loss, String> {
    blocking(app, move |a| session_loss(&a, &id, remove_worktree, delete_branch)).await
}

/// Remove worktree e/ou branch (se pedido) e o registro da sessão.
#[tauri::command]
pub async fn ai_session_cleanup(app: State<'_, App>, id: String, remove_worktree: bool, delete_branch: bool, accept: Option<String>) -> Result<(), String> {
    blocking(app, move |a| clean_session(&a, &id, remove_worktree, delete_branch, accept.as_deref())).await
}
