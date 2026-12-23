//! Repositórios do GitHub e GitLab da conta conectada e a clonagem deles para a máquina.

use crate::runner::{self, Location, Runner};
use crate::{blocking, db, git, github, gitlab, profiles, App};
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
const CANCELLED: crate::i18n::Msg = msg!("Clonagem cancelada.", "Cloning canceled.");
/// Entrega o token ao git sem pôr na linha de comando nem gravar no repositório.
fn helper_script(git_user: &str) -> String {
    format!("!f() {{ test \"$1\" = get && echo username={git_user} && echo \"password=$SHEEPDESK_TOKEN\"; }}; f")
}

#[derive(Serialize)]
pub struct Repos {
    repos: Vec<github::Repository>,
    /// "dono/nome" em minúsculas -> id do projeto que já o tem como `origin`.
    local: HashMap<String, i64>,
}

/// Lê o `origin` direto do arquivo, para não chamar o git uma vez por projeto.
fn origin_of(config: &str, gitlab_host: &str) -> Option<(String, String)> {
    let raw = origin_url(config)?;
    if let Some((owner, name)) = github::parse_remote(raw) {
        return Some(("github".into(), format!("{owner}/{name}").to_lowercase()));
    }
    let (_, owner, name) = gitlab::parse_remote(raw, gitlab_host)?;
    Some(("gitlab".into(), format!("{owner}/{name}").to_lowercase()))
}

pub fn origin_url(config: &str) -> Option<&str> {
    let mut inside = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[remote \"origin\"]";
        } else if inside {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == "url" {
                    return Some(value.trim());
                }
            }
        }
    }
    None
}

fn local_projects(a: &App, provider: &str, gitlab_host: &str) -> Result<HashMap<String, i64>, String> {
    let projects = db::list(&a.db.lock().unwrap())?;
    Ok(projects
        .iter()
        .filter_map(|p| {
            let location = a.load(p, false).ok()?.location;
            let config = std::fs::read_to_string(Path::new(&location.host_dir).join(".git").join("config")).ok()?;
            let (kind, slug) = origin_of(&config, gitlab_host)?;
            (kind == provider).then_some((slug, p.id))
        })
        .collect())
}

#[tauri::command]
pub async fn github_repos(app: State<'_, App>) -> Result<Repos, String> {
    blocking(app, |a| {
        let (client, source) = a.github(None)?;
        if source == "anonimo" {
            return Err("sem-login".into());
        }
        let repos = client.repositories()?;
        let local = local_projects(&a, "github", "gitlab.com")?;
        Ok(Repos { repos, local })
    })
    .await
}

#[tauri::command]
pub async fn gitlab_repos(app: State<'_, App>) -> Result<Repos, String> {
    blocking(app, |a| {
        let (client, source) = a.gitlab(None)?;
        if source == "anonimo" {
            return Err("sem-login".into());
        }
        let repos = client.repositories()?;
        let local = local_projects(&a, "gitlab", client.base_url())?;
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
    /// `"github"` (padrão) ou `"gitlab"`.
    #[serde(default)]
    provider: Option<String>,
    /// Projeto da equipe: o endereço cadastrado, de qualquer servidor Git. Vale no lugar de
    /// `owner`, `name` e `provider`.
    #[serde(default)]
    url: Option<String>,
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

fn clone_command(
    runner: &Runner,
    dir: &str,
    host_base: &str,
    url: &str,
    target: &str,
    token: Option<&str>,
    git_user: &str,
) -> Command {
    let mut args: Vec<String> = Vec::new();
    if token.is_some() {
        let helper = helper_script(git_user);
        // A primeira entrada vazia descarta os auxiliares do usuário só para este host.
        for h in [String::new(), helper] {
            args.extend(["-c".into(), format!("credential.{host_base}.helper={h}")]);
        }
    }
    args.extend(["clone", "--progress", "--", url, target].map(String::from));
    let quiet = ["GIT_TERMINAL_PROMPT=0", "GCM_INTERACTIVE=never", "SSH_ASKPASS_REQUIRE=never"];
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
    let mut child = command.spawn().map_err(|e| tr!("Não foi possível executar o git: {e}", "Could not run git: {e}"))?;
    let mut stderr = child.stderr.take().ok_or(ts!("sem saída de erro", "no error output"))?;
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
    Err(if tail.is_empty() { ts!("O git não conseguiu clonar o repositório.", "Git could not clone the repository.").into() } else { tail.join("\n") })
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
        return Err(ts!("Informe a pasta onde o projeto será criado", "Enter the folder where the project will be created").into());
    }
    let location: Location = runner::resolve(parent)?;
    if !Path::new(&location.host_dir).is_dir() {
        let made = match (&location.runner, cfg!(windows)) {
            (Runner::Native, true) => std::fs::create_dir_all(&location.host_dir).map_err(|e| e.to_string()),
            _ => location.runner.run(None, "mkdir", &["-p", "--", &location.exec_dir]).map(|_| ()),
        };
        made.map_err(|e| tr!("Não foi possível criar a pasta: {e}", "Could not create the folder: {e}"))?;
    }
    let repo = git::locate(&location)?;
    Ok(Folder { runner: repo.runner().clone(), dir: repo.dir().to_string(), host: location.host_dir })
}

/// De onde clonar um projeto da equipe. O endereço veio de outra pessoa: só passa no formato de
/// repositório por HTTP ou SSH. O token da conta conectada só vai para o servidor dela; nos demais
/// (ou sem conta conectada), vale o login que o Git desta máquina já usa.
fn shared_source(a: &App, url: &str) -> Result<(String, String, Option<String>, &'static str, &'static str), String> {
    let base = a.gitlab_base_url();
    let repo = crate::org::repo::parse(url, Some(&base))?;
    let connecting = ts!("Conectando ao repositório...", "Connecting to the repository...");
    if let Some((owner, name)) = github::parse_remote(&repo.url) {
        if let Some(token) = a.github_for(None, Some(&owner))?.0.token() {
            return Ok((format!("https://github.com/{owner}/{name}.git"), "https://github.com".into(), Some(token.into()), "x-access-token", connecting));
        }
    } else if let Some((host, (owner, name))) = a.enterprise_host().and_then(|h| github::parse_remote_at(&repo.url, &h).map(|r| (h, r))) {
        if let Some(token) = a.enterprise(None, &host)?.0.token() {
            return Ok((format!("https://{host}/{owner}/{name}.git"), format!("https://{host}"), Some(token.into()), "x-access-token", connecting));
        }
    } else if gitlab::normalize_base_url(&base).is_ok_and(|(_, host)| host.split(':').next() == Some(repo.host())) {
        if let Some((_, owner, name)) = gitlab::parse_remote(&repo.url, &base) {
            if let Some(token) = a.gitlab_for(None, None, Some(&owner))?.0.token() {
                return Ok((format!("{base}/{owner}/{name}.git"), base, Some(token.into()), "oauth2", connecting));
            }
        }
    }
    Ok((repo.url, String::new(), None, "", connecting))
}

fn clone(a: &App, request: &CloneRequest, cancel: &AtomicBool, progress: &dyn Fn(&str)) -> Result<Cloned, String> {
    let CloneRequest { owner, name, parent, folder, .. } = request;
    let provider = request.provider.as_deref().unwrap_or("github");
    let (url, host_base, token, git_user, connecting_msg) = if let Some(url) = &request.url {
        shared_source(a, url)?
    } else if provider == "gitlab" {
        let (client, _) = a.gitlab_for(None, None, Some(owner))?;
        let base_url = client.base_url().to_string();
        let url = format!("{base_url}/{owner}/{name}.git");
        let parsed = gitlab::parse_remote(&url, client.base_url());
        if parsed.as_ref().map(|(_, o, n)| (o, n)) != Some((owner, name)) {
            return Err(ts!("Repositório do GitLab inválido", "Invalid GitLab repository").into());
        }
        let token = client.token().map(str::to_string);
        (url, base_url, token, "oauth2", ts!("Conectando ao GitLab...", "Connecting to GitLab..."))
    } else {
        // Os mesmos limites de um remoto do GitHub: nada que vire opção ou outro endereço.
        let url = format!("https://github.com/{owner}/{name}.git");
        if github::parse_remote(&url).as_ref() != Some(&(owner.clone(), name.clone())) {
            return Err(ts!("Repositório inválido", "Invalid repository").into());
        }
        let token = a.github_for(None, Some(owner))?.0.token().map(str::to_string);
        (url, "https://github.com".to_string(), token, "x-access-token", ts!("Conectando ao GitHub...", "Connecting to GitHub..."))
    };
    if !valid_folder(folder) {
        return Err(ts!("Nome de pasta inválido", "Invalid folder name").into());
    }
    if request.add && request.new_profile.as_ref().is_some_and(|n| n.trim().is_empty()) {
        return Err(ts!("Informe o nome do novo perfil", "Enter the name of the new profile").into());
    }
    let place = prepare(parent)?;
    let path = join(parent, folder);
    let target = Path::new(&place.host).join(folder);
    if target.exists() {
        return Err(tr!("Já existe `{path}`. Escolha outro nome de pasta.", "`{path}` already exists. Choose another folder name."));
    }

    let temporary = format!(".{folder}.sheepdesk-{}", std::process::id());
    if Path::new(&place.host).join(&temporary).exists() {
        place.discard(&temporary);
    }
    progress(connecting_msg);
    let command = clone_command(&place.runner, &place.dir, &host_base, &url, &temporary, token.as_deref(), git_user);
    let done = run(command, cancel, progress).and_then(|()| {
        if target.exists() {
            return Err(tr!("`{path}` apareceu durante a clonagem; nada foi alterado.", "`{path}` appeared during cloning; nothing was changed."));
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
                cloned.warning = add_to_profile(&database, request, id).err().map(|e| tr!("O perfil não foi salvo: {e}", "The profile was not saved: {e}"));
            }
            Err(e) => cloned.warning = Some(tr!("Clonado, mas não adicionado ao SheepDesk: {e}", "Cloned, but not added to SheepDesk: {e}")),
        }
    }
    Ok(cloned)
}

fn add_to_profile(database: &rusqlite::Connection, request: &CloneRequest, project: i64) -> Result<(), String> {
    if let Some(name) = &request.new_profile {
        return profiles::save(database, None, name, &[project], &[]);
    }
    let Some(id) = request.profile else { return Ok(()) };
    let mut profile = profiles::list(database)?.into_iter().find(|p| p.id == id).ok_or(ts!("o perfil não existe mais", "the profile no longer exists"))?;
    profile.projects.push(project);
    profiles::save(database, Some(id), &profile.name, &profile.projects, &profile.scripts)
}

#[tauri::command]
pub async fn github_clone(app: State<'_, App>, request: CloneRequest, on_progress: Channel<String>) -> Result<Cloned, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = app.jobs.lock().unwrap();
        if jobs.contains_key(JOB) {
            return Err(ts!("Já há uma clonagem em andamento", "A clone is already in progress").into());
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
        assert_eq!(origin_of(config, "gitlab.com"), Some(("github".into(), "ana/app".into())));
        let gl_config = "[remote \"origin\"]\n\turl = git@gitlab.empresa.com:time/backend/Api.git\n";
        assert_eq!(origin_of(gl_config, "gitlab.empresa.com"), Some(("gitlab".into(), "time/backend/api".into())));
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
            let base = clone_command(
                &runner,
                if matches!(runner, Runner::Native) { "." } else { "/" },
                "https://github.com",
                "u",
                "t",
                Some("segredo-de-teste"),
                "x-access-token",
            );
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
