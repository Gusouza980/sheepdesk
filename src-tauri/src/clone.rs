//! Repositórios do GitHub da conta conectada e a clonagem deles para a máquina.

use crate::runner::{self, Location, Runner};
use crate::{blocking, db, git, github, profiles, App};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::State;

const JOB: &str = "clone";
const CANCELLED: &str = "Clonagem cancelada.";
/// Entrega o token ao git sem pôr na linha de comando nem gravar no repositório.
const HELPER: &str = "!f() { test \"$1\" = get && echo username=x-access-token && echo \"password=$SHEEPDESK_TOKEN\"; }; f";

#[derive(Serialize)]
pub struct Repos {
    repos: Vec<github::Repository>,
    /// "dono/nome" em minúsculas -> id do projeto que já o tem como `origin`.
    local: HashMap<String, i64>,
}

/// Lê o `origin` direto do arquivo, para não chamar o git uma vez por projeto.
fn origin_of(config: &str) -> Option<String> {
    let mut inside = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[remote \"origin\"]";
        } else if inside {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == "url" {
                    let (owner, name) = github::parse_remote(value.trim())?;
                    return Some(format!("{owner}/{name}").to_lowercase());
                }
            }
        }
    }
    None
}

#[tauri::command]
pub async fn github_repos(app: State<'_, App>) -> Result<Repos, String> {
    blocking(app, |a| {
        let (client, source) = a.github(None)?;
        if source == "anonimo" {
            return Err("sem-login".into());
        }
        let repos = client.repositories()?;
        let projects = db::list(&a.db.lock().unwrap())?;
        let local = projects
            .iter()
            .filter_map(|p| {
                let location = a.load(p, false).ok()?.location;
                let config = std::fs::read_to_string(Path::new(&location.host_dir).join(".git").join("config")).ok()?;
                Some((origin_of(&config)?, p.id))
            })
            .collect();
        Ok(Repos { repos, local })
    })
    .await
}

#[derive(Deserialize, Clone)]
pub struct CloneRequest {
    owner: String,
    name: String,
    /// Pasta onde o projeto será criado, como o usuário a digitou.
    parent: String,
    folder: String,
    add: bool,
    /// Perfil existente que recebe o projeto.
    profile: Option<i64>,
    /// Nome de um perfil novo.
    new_profile: Option<String>,
}

#[derive(Serialize)]
pub struct Cloned {
    path: String,
    project: Option<i64>,
    /// O clone deu certo, mas o perfil não pôde ser salvo.
    warning: Option<String>,
}

fn valid_folder(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.starts_with('-')
        && !name.ends_with(['.', ' '])
        && !name.chars().any(|c| c.is_control() || r#"/\:*?"<>|"#.contains(c))
}

fn join(parent: &str, folder: &str) -> String {
    let base = parent.trim().trim_end_matches(['/', '\\']);
    let separator = if base.starts_with('/') || base.starts_with('~') { '/' } else { '\\' };
    format!("{base}{separator}{folder}")
}

fn clone_command(runner: &Runner, dir: &str, url: &str, target: &str, token: Option<&str>) -> Command {
    let mut args: Vec<String> = Vec::new();
    if token.is_some() {
        // A primeira entrada vazia descarta os auxiliares do usuário só para o github.com.
        for helper in ["", HELPER] {
            args.extend(["-c".into(), format!("credential.https://github.com.helper={helper}")]);
        }
    }
    args.extend(["clone", "--progress", "--", url, target].map(String::from));
    let quiet = ["GIT_TERMINAL_PROMPT=0", "GCM_INTERACTIVE=never"];
    let mut command = match runner {
        Runner::Native => {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let mut command = runner.build(Some(dir), "git", &args);
            command.envs(quiet.iter().filter_map(|v| v.split_once('=')));
            command
        }
        Runner::Wsl(_) => {
            let mut all: Vec<&str> = quiet.to_vec();
            all.push("git");
            all.extend(args.iter().map(String::as_str));
            runner.build(Some(dir), "env", &all)
        }
    };
    if let Some(token) = token {
        command.env("SHEEPDESK_TOKEN", token);
        if matches!(runner, Runner::Wsl(_)) {
            let shared = std::env::var("WSLENV").ok().filter(|v| !v.is_empty());
            command.env("WSLENV", shared.map_or("SHEEPDESK_TOKEN/u".into(), |v| format!("{v}:SHEEPDESK_TOKEN/u")));
        }
    }
    // Grupo próprio: cancelar precisa parar também os processos que o git abre.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command
}

/// Roda o clone repassando a linha de progresso mais recente.
fn run(mut command: Command, cancel: &AtomicBool, progress: &dyn Fn(&str)) -> Result<(), String> {
    command.stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| format!("Não foi possível executar o git: {e}"))?;
    let mut stderr = child.stderr.take().ok_or("sem saída de erro")?;
    let (send, chunks) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        while let Ok(n) = stderr.read(&mut buffer) {
            if n == 0 || send.send(buffer[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut pending = Vec::new();
    let mut messages: Vec<String> = Vec::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            crate::ai::kill(&mut child);
            return Err(CANCELLED.into());
        }
        match chunks.recv_timeout(Duration::from_millis(200)) {
            Ok(chunk) => {
                pending.extend(chunk);
                let mut latest = None;
                while let Some(end) = pending.iter().position(|b| *b == b'\r' || *b == b'\n') {
                    let done = pending[end] == b'\n';
                    let line: Vec<u8> = pending.drain(..=end).collect();
                    let line = String::from_utf8_lossy(&line).trim().to_string();
                    if line.is_empty() {
                        continue;
                    }
                    if done {
                        messages.push(line.clone());
                    }
                    latest = Some(line);
                }
                if let Some(line) = latest {
                    progress(&line);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if child.wait().map_err(|e| e.to_string())?.success() {
        return Ok(());
    }
    let tail = messages.split_off(messages.len().saturating_sub(5));
    Err(if tail.is_empty() { "O git não conseguiu clonar o repositório.".into() } else { tail.join("\n") })
}

/// Comandos de arquivo no mesmo lugar onde o git roda.
struct Folder {
    runner: Runner,
    dir: String,
    host: String,
}

impl Folder {
    fn linux(&self) -> bool {
        cfg!(unix) || matches!(self.runner, Runner::Wsl(_))
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        if self.linux() {
            self.runner.run(Some(&self.dir), "mv", &["-n", "-T", "--", from, to]).map(|_| ())
        } else {
            let host = Path::new(&self.host);
            std::fs::rename(host.join(from), host.join(to)).map_err(|e| e.to_string())
        }
    }

    /// Só usado na pasta temporária que este módulo criou.
    fn discard(&self, temporary: &str) {
        if self.linux() {
            let _ = self.runner.run(Some(&self.dir), "rm", &["-rf", "--", temporary]);
        } else {
            let _ = std::fs::remove_dir_all(Path::new(&self.host).join(temporary));
        }
    }
}

fn prepare(parent: &str) -> Result<Folder, String> {
    if parent.trim().is_empty() {
        return Err("Informe a pasta onde o projeto será criado".into());
    }
    let location: Location = runner::resolve(parent)?;
    if !Path::new(&location.host_dir).is_dir() {
        let made = match (&location.runner, cfg!(windows)) {
            (Runner::Native, true) => std::fs::create_dir_all(&location.host_dir).map_err(|e| e.to_string()),
            _ => location.runner.run(None, "mkdir", &["-p", "--", &location.exec_dir]).map(|_| ()),
        };
        made.map_err(|e| format!("Não foi possível criar a pasta: {e}"))?;
    }
    let repo = git::locate(&location)?;
    Ok(Folder { runner: repo.runner().clone(), dir: repo.dir().to_string(), host: location.host_dir })
}

fn clone(a: &App, request: &CloneRequest, cancel: &AtomicBool, progress: &dyn Fn(&str)) -> Result<Cloned, String> {
    let CloneRequest { owner, name, parent, folder, .. } = request;
    // Os mesmos limites de um remoto do GitHub: nada que vire opção ou outro endereço.
    let url = format!("https://github.com/{owner}/{name}.git");
    if github::parse_remote(&url).as_ref() != Some(&(owner.clone(), name.clone())) {
        return Err("Repositório inválido".into());
    }
    if !valid_folder(folder) {
        return Err("Nome de pasta inválido".into());
    }
    if request.add && request.new_profile.as_ref().is_some_and(|n| n.trim().is_empty()) {
        return Err("Informe o nome do novo perfil".into());
    }
    let place = prepare(parent)?;
    let path = join(parent, folder);
    let target = Path::new(&place.host).join(folder);
    if target.exists() {
        return Err(format!("Já existe `{path}`. Escolha outro nome de pasta."));
    }

    let token = a.github(None)?.0.token().map(str::to_string);
    let temporary = format!(".{folder}.sheepdesk-{}", std::process::id());
    if Path::new(&place.host).join(&temporary).exists() {
        place.discard(&temporary);
    }
    progress("Conectando ao GitHub...");
    let command = clone_command(&place.runner, &place.dir, &url, &temporary, token.as_deref());
    let done = run(command, cancel, progress).and_then(|()| {
        if target.exists() {
            return Err(format!("`{path}` apareceu durante a clonagem; nada foi alterado."));
        }
        place.rename(&temporary, folder)
    });
    if let Err(e) = done {
        place.discard(&temporary);
        return Err(e);
    }

    let mut cloned = Cloned { path: path.clone(), project: None, warning: None };
    if request.add {
        let database = a.db.lock().unwrap();
        match db::add(&database, folder, &path) {
            Ok(id) => {
                cloned.project = Some(id);
                cloned.warning = add_to_profile(&database, request, id).err().map(|e| format!("O perfil não foi salvo: {e}"));
            }
            Err(e) => cloned.warning = Some(format!("Clonado, mas não adicionado ao SheepDesk: {e}")),
        }
    }
    Ok(cloned)
}

fn add_to_profile(database: &rusqlite::Connection, request: &CloneRequest, project: i64) -> Result<(), String> {
    if let Some(name) = &request.new_profile {
        return profiles::save(database, None, name, &[project]);
    }
    let Some(id) = request.profile else { return Ok(()) };
    let mut profile = profiles::list(database)?.into_iter().find(|p| p.id == id).ok_or("o perfil não existe mais")?;
    profile.projects.push(project);
    profiles::save(database, Some(id), &profile.name, &profile.projects)
}

#[tauri::command]
pub async fn github_clone(app: State<'_, App>, request: CloneRequest, on_progress: Channel<String>) -> Result<Cloned, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = app.jobs.lock().unwrap();
        if jobs.contains_key(JOB) {
            return Err("Já há uma clonagem em andamento".into());
        }
        jobs.insert(JOB.into(), cancel.clone());
    }
    let jobs = app.jobs.clone();
    let result = blocking(app, move |a| {
        clone(&a, &request, &cancel, &|line| {
            let _ = on_progress.send(line.to_string());
        })
    })
    .await;
    jobs.lock().unwrap().remove(JOB);
    result
}

#[tauri::command]
pub fn github_clone_cancel(app: State<'_, App>) {
    if let Some(cancel) = app.jobs.lock().unwrap().get(JOB) {
        cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valida_pasta_e_le_o_origin() {
        for bad in ["", ".", "..", "-x", "a/b", r"a\b", "a:b", "fim."] {
            assert!(!valid_folder(bad), "{bad}");
        }
        assert!(valid_folder("meu-app_2.0"));
        assert_eq!(join("~/projetos/", "x"), "~/projetos/x");
        assert_eq!(join(r"C:\p", "x"), r"C:\p\x");
        let config = "[core]\n\turl = https://github.com/x/errado\n[remote \"origin\"]\n\turl = git@github.com:Ana/App.git\n";
        assert_eq!(origin_of(config).as_deref(), Some("ana/app"));
    }

    /// O auxiliar precisa entregar o token a um git de verdade (no WSL inclusive).
    #[test]
    #[ignore]
    fn o_git_recebe_o_token_pelo_ambiente() {
        let mut runners = vec![Runner::Native];
        if cfg!(windows) {
            runners.push(Runner::Wsl(runner::default_distro().unwrap()));
        }
        for runner in runners {
            // Mesmo ambiente do clone, trocando o comando por uma consulta à credencial.
            let base = clone_command(&runner, if matches!(runner, Runner::Native) { "." } else { "/" }, "u", "t", Some("segredo-de-teste"));
            let mut command = Command::new(base.get_program());
            let args: Vec<_> = base.get_args().collect();
            let cut = args.iter().position(|a| *a == "clone").unwrap();
            command.args(&args[..cut]).args(["credential", "fill"]);
            command.envs(base.get_envs().filter_map(|(k, v)| Some((k, v?))));
            command.stdin(Stdio::piped()).stdout(Stdio::piped());
            let mut child = command.spawn().unwrap();
            std::io::Write::write_all(&mut child.stdin.take().unwrap(), b"protocol=https\nhost=github.com\n\n").unwrap();
            let out = child.wait_with_output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(text.contains("password=segredo-de-teste"), "{runner:?}: {text}");
        }
    }

    /// Cancelar precisa parar o processo dentro da distro, não só o wsl.exe.
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn cancelar_para_o_processo_no_wsl() {
        let runner = Runner::Wsl(runner::default_distro().unwrap());
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            flag.store(true, Ordering::Relaxed);
        });
        let started = std::time::Instant::now();
        assert_eq!(run(runner.build(None, "sleep", &["41.5"]), &cancel, &|_| {}), Err(CANCELLED.into()));
        assert!(started.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_secs(1));
        assert!(runner.run(None, "pgrep", &["-f", "sleep 41.5"]).is_err(), "o processo continuou rodando");
    }
}
