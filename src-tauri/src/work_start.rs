//! Onde um trabalho de IA acontece: numa worktree, numa branch nova ou na branch em que o projeto está.
//! As recusas moram aqui, e vêm antes da primeira mudança na pasta.

use crate::ai_sessions::{self as sessions, AiSessionRecord};
use crate::git::Repo;
use crate::harness::run::{main_branch, protected, sail, test_command};
use crate::work::Steps;
use crate::work_talk;
use crate::{blocking, App};
use serde::{Deserialize, Serialize};
use tauri::State;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Uma branch numa pasta à parte.
    #[default]
    Worktree,
    /// Uma branch nova na pasta do projeto.
    Branch,
    /// A branch em que o projeto já está.
    Current,
}

/// O que a pessoa escolheu na tela. Os aceites valem só para este começo.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Flow {
    pub place: Place,
    /// Trabalhar direto na branch principal ou numa protegida.
    pub accept_main: bool,
    /// Deixar a IA agir sem pedir permissão.
    pub accept_full: bool,
    /// Contar o tempo na tarefa.
    pub timer: bool,
    /// Mover o cartão da tarefa junto com o trabalho.
    pub advance: bool,
    /// Conversar no app, em vez de abrir no terminal.
    pub talk: bool,
    /// Ao terminar: rodar este comando e fazer o commit.
    pub tests: bool,
    pub test_cmd: String,
    pub commit: bool,
    /// Liberar os endereços de onde o projeto baixa dependências.
    pub installs: bool,
}

/// A pasta do projeto, pronta para a IA.
#[derive(Debug, PartialEq)]
pub struct Ready {
    pub branch: String,
    /// Igual à branch: não há PR a abrir.
    pub base: String,
    /// O commit de partida, quando a base não serve para dizer o que mudou.
    pub start: String,
}

fn dirty() -> String {
    ts!("A pasta do projeto tem mudanças sem commit, que se misturariam com as da IA. Faça commit ou guarde-as antes.", "The project folder has uncommitted changes, which would mix with the AI's. Commit or put them away first.").into()
}

/// Confere tudo e só então cria ou troca de branch. `branch`: a que a tela mostrou.
pub fn prepare(repo: &Repo, locked: &[String], place: Place, branch: &str, base: &str, accepted: bool) -> Result<Ready, String> {
    let head = repo.changes()?;
    let start = repo.head_sha().map_err(|_| ts!("O projeto ainda não tem commits. Faça o primeiro na aba Git.", "The project has no commits yet. Make the first one in the Git tab.").to_string())?;
    if !head.files.is_empty() {
        return Err(dirty());
    }
    if place == Place::Current {
        if head.branch.starts_with('(') {
            return Err(ts!("O projeto não está em uma branch. Escolha uma na aba Git.", "The project is not on a branch. Choose one in the Git tab.").into());
        }
        if head.branch != branch {
            return Err(tr!("O projeto agora está em `{}`, e não em `{branch}`. Confira e tente de novo.", "The project is now on `{}`, not on `{branch}`. Check and try again.", head.branch));
        }
        let shared = protected(repo, locked, branch);
        if shared && !accepted {
            return Err(tr!("Confirme que a IA pode trabalhar direto em `{branch}`.", "Confirm that the AI may work directly on `{branch}`."));
        }
        let main = main_branch(repo);
        let base = if shared || main.is_empty() { branch.to_string() } else { main };
        return Ok(Ready { branch: branch.into(), base, start });
    }
    if protected(repo, locked, branch) {
        return Err(tr!("`{branch}` é a branch principal ou está protegida. Escolha outro nome.", "`{branch}` is the main branch or is protected. Choose another name."));
    }
    if branch == base {
        return Err(ts!("A branch nova precisa ser diferente da base.", "The new branch must be different from the base.").into());
    }
    repo.rev(base)?;
    match repo.branch_sha(branch)? {
        Some(_) if head.branch == branch => {}
        Some(_) => repo.switch_to(branch)?,
        None => repo.create_branch(branch, base)?,
    }
    Ok(Ready { branch: branch.into(), base: base.into(), start: String::new() })
}

/// A conversa no app tem as suas condições: aqui, antes de criar qualquer coisa.
pub fn can_talk(agent: &str, mode: &str, flow: &Flow) -> Result<(), String> {
    if agent.trim() != "claude" || mode.trim() != "default" {
        return Err(ts!("A conversa no app é só com o Claude e com a proteção ligada. Nos outros casos, use o terminal.", "The conversation in the app is only with Claude and with the protection on. In other cases, use the terminal.").into());
    }
    if flow.test_cmd.contains(['\n', '\r', '\0']) || (flow.tests && flow.test_cmd.trim().is_empty()) {
        return Err(ts!("Escreva o comando de teste em uma linha.", "Write the test command on one line.").into());
    }
    if !work_talk::supported() {
        return Err(ts!("A proteção dos comandos não funciona neste computador. Comece pelo terminal.", "The command protection does not work on this computer. Start in the terminal.").into());
    }
    Ok(())
}

/// As escolhas da tela como o trabalho as guarda, e como a pasta está antes de a IA começar.
pub fn steps(repo: &Repo, path: &str, flow: &Flow) -> Result<(Steps, String), String> {
    let host = sessions::host_dir_for_runner(repo.runner(), path);
    let code = crate::work::code_of(&sessions::open_worktree_repo(repo.runner(), path)?, &host)?;
    let domains = if flow.installs { work_talk::registries(std::path::Path::new(&host)) } else { Vec::new() };
    Ok((Steps { tests: flow.tests, command: flow.test_cmd.trim().into(), commit: flow.commit, timer: flow.timer, domains, budget: 0.0, minutes: 0 }, code))
}

/// Guarda as escolhas e manda o pedido. A partir daqui o trabalho existe: um erro fica na conversa dele.
pub fn talk(a: &App, s: &AiSessionRecord, flow: &Flow) -> Result<(), String> {
    let (steps, code) = steps(&a.repo(s.project_id)?, &s.worktree_path, flow)?;
    let message = crate::claude_talk::as_answer(&s.prompt);
    {
        let db = a.db.lock().unwrap();
        crate::work::change(&db, &s.id, |w| w.steps = Some(steps))?;
        work_talk::create(&db, &s.id, &message, &code)?;
    }
    if let Err(e) = work_talk::say(a, &s.id, message) {
        a.db.lock().unwrap().execute("UPDATE ai_session_talks SET status = 'failed', error = ?2 WHERE session_id = ?1", rusqlite::params![s.id, e]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// A IA de outra conversa está mexendo na pasta do projeto agora.
pub fn no_talk(a: &App, project: i64, except: &str) -> Result<(), String> {
    let Ok(repo) = a.repo(project) else { return Ok(()) };
    let going = a.work_talks.of(project);
    let db = a.db.lock().unwrap();
    let found = going.iter().filter(|id| *id != except).filter_map(|id| sessions::get_session(&db, id).ok()).find(|s| sessions::at_home(&repo, &s.worktree_path));
    match found {
        Some(s) => Err(tr!("A IA de uma tarefa está trabalhando na pasta deste projeto, na branch `{}`. Espere ou cancele.", "The AI of a task is working in this project's folder, on branch `{}`. Wait or cancel.", s.branch)),
        None => Ok(()),
    }
}

/// O trabalho com terminal aberto na pasta do projeto, fora `except`.
fn occupant(a: &App, project: i64, except: &str) -> Option<AiSessionRecord> {
    let open = a.terminals.works();
    let repo = a.repo(project).ok()?;
    let db = a.db.lock().unwrap();
    open.iter()
        .filter(|id| *id != except)
        .filter_map(|id| sessions::get_session(&db, id).ok())
        .find(|s| s.project_id == project && sessions::at_home(&repo, &s.worktree_path))
}

/// Na pasta do projeto trabalha um de cada vez, contando o ralph e o Planejamento.
pub fn free(a: &App, project: i64, except: &str) -> Result<(), String> {
    if a.harness_runs.busy(project) {
        return Err(crate::harness::running());
    }
    if a.harness.busy(project) {
        return Err(ts!("O Claude está respondendo no Planejamento deste projeto. Espere ou cancele.", "Claude is answering in this project's Planning. Wait or cancel.").into());
    }
    no_terminal(a, project, except)
}

pub fn no_terminal(a: &App, project: i64, except: &str) -> Result<(), String> {
    no_talk(a, project, except)?;
    match occupant(a, project, except) {
        Some(s) => Err(tr!("Já há uma IA com terminal aberto na pasta deste projeto, na branch `{}`. Termine e feche o terminal dela antes.", "There is already an AI with an open terminal in this project's folder, on branch `{}`. Finish and close its terminal first.", s.branch)),
        None => Ok(()),
    }
}

/// O acesso total pede um aceite, e o texto de outras pessoas não o recebe.
pub fn full_access(mode: &str, from_issue: bool, accepted: bool) -> Result<(), String> {
    if mode.trim() != "auto" {
        return Ok(());
    }
    if from_issue {
        return Err(ts!("Este pedido veio de uma issue, escrita por outras pessoas. A IA precisa pedir permissão para agir.", "This request came from an issue, written by other people. The AI must ask for permission to act.").into());
    }
    if !accepted {
        return Err(ts!("Confirme que a IA pode agir sem pedir permissão.", "Confirm that the AI may act without asking for permission.").into());
    }
    Ok(())
}

/// O que a tela precisa para mostrar o fluxo antes de começar.
#[derive(Debug, Serialize)]
pub struct FlowInfo {
    /// Vazia: o projeto não está numa branch.
    branch: String,
    /// A atual é a principal ou uma protegida.
    shared: bool,
    main: String,
    /// Arquivos sem commit na pasta do projeto.
    files: usize,
    /// Por que a pasta do projeto não pode ser usada agora.
    busy: Option<String>,
    /// Dá para conversar com o Claude dentro do app.
    talk: bool,
    /// O comando de teste que o projeto parece ter.
    test_cmd: String,
    sail: bool,
    /// De onde o projeto baixa dependências.
    registries: Vec<String>,
    /// Quanto cabe no disco das pastas separadas, em bytes.
    free: Option<u64>,
}

#[cfg(unix)]
pub(crate) fn free_space(dir: &std::path::Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut all: libc::statvfs = unsafe { std::mem::zeroed() };
    #[allow(clippy::unnecessary_cast)]
    (unsafe { libc::statvfs(path.as_ptr(), &mut all) } == 0).then(|| all.f_bavail as u64 * all.f_frsize as u64)
}

#[cfg(not(unix))]
pub(crate) fn free_space(_: &std::path::Path) -> Option<u64> {
    None
}

#[tauri::command]
pub async fn ai_flow_info(app: State<'_, App>, project_id: i64) -> Result<FlowInfo, String> {
    blocking(app, move |a| {
        let repo = a.repo(project_id)?;
        let locked = crate::db::locked_branches(&a.db.lock().unwrap(), project_id)?;
        let head = repo.changes()?;
        let shared = protected(&repo, &locked, &head.branch);
        let branch = if head.branch.starts_with('(') { String::new() } else { head.branch };
        let root = std::path::PathBuf::from(sessions::host_dir_for_runner(repo.runner(), repo.dir()));
        Ok(FlowInfo { free: free_space(&root), talk: work_talk::supported(), test_cmd: test_command(&root), sail: sail(&root), registries: work_talk::registries(&root), branch, shared, main: main_branch(&repo), files: head.files.len(), busy: free(&a, project_id, "").err() })
    })
    .await
}

#[cfg(test)]
#[path = "work_start_tests.rs"]
mod tests;
