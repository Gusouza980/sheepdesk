//! Diagnóstico do ambiente: o que o SheepDesk usa neste computador e como resolver o que falta.
//!
//! Só olha: nada é instalado, corrigido nem enviado, e nenhuma IA é chamada. Cada item tem o seu
//! tempo limite. O texto copiado vai para relatos públicos, então o que vem de fora passa por `clean`.

use crate::ai::{self, Tool};
use crate::runner::{self, Runner};
use crate::{assistant::GitHubStatus, blocking, App};
use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::Duration;
use tauri::State as Managed;

/// Um programa que não responde é encerrado; as contas dependem da internet e têm o prazo do item.
const PROGRAM: Duration = Duration::from_secs(10);
const ITEM: Duration = Duration::from_secs(25);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Ok,
    /// Falta, mas o app funciona sem.
    Optional,
    Attention,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Check {
    id: String,
    state: State,
    text: String,
    /// Como resolver, em uma frase. Vazio: não há o que fazer.
    fix: String,
    /// Para a pessoa copiar e rodar: o app nunca executa.
    command: String,
    link: String,
    /// A mensagem original do programa, já sem dados pessoais.
    detail: String,
}

impl Check {
    pub(crate) fn new(state: State, text: impl Into<String>) -> Check {
        Check { id: String::new(), state, text: text.into(), fix: String::new(), command: String::new(), link: String::new(), detail: String::new() }
    }
    pub(crate) fn fix(mut self, fix: &str, command: impl Into<String>) -> Check {
        self.fix = fix.into();
        self.command = command.into();
        self
    }
    pub(crate) fn link(mut self, link: &str) -> Check {
        self.link = link.into();
        self
    }
    pub(crate) fn text(&self) -> &str {
        &self.text
    }
    pub(crate) fn fine(&self) -> bool {
        self.state == State::Ok
    }
    fn detail(mut self, raw: &str, private: &Private) -> Check {
        let line: String = raw.lines().map(str::trim).filter(|l| !l.is_empty()).take(3).collect::<Vec<_>>().join(" ");
        self.detail = clean(&line, private).chars().take(300).collect();
        self
    }
}

#[derive(Serialize)]
pub struct Item {
    id: &'static str,
    group: &'static str,
    name: &'static str,
}

const CLIS: [(&str, &str, &str); 4] =
    [("claude-cli", "Claude Code", "claude"), ("codex-cli", "OpenAI Codex", "codex"), ("cursor-cli", "Cursor", "cursor-agent"), ("gemini-cli", "Gemini CLI", "gemini")];

fn items(enterprise: bool) -> Vec<Item> {
    let mut all = vec![("git", "base", "Git"), ("docker", "base", "Docker")];
    if cfg!(windows) {
        all.push(("wsl", "base", "WSL"));
    }
    all.push(("github", "accounts", ts!("Conta do GitHub", "GitHub account")));
    if enterprise {
        all.push(("enterprise", "accounts", "GitHub Enterprise"));
    }
    all.extend([("gitlab", "accounts", ts!("Conta do GitLab", "GitLab account")), ("gh", "accounts", "GitHub CLI (gh)"), ("glab", "accounts", "GitLab CLI (glab)")]);
    all.extend(CLIS.map(|(id, name, _)| (id, "ai", name)));
    all.into_iter().map(|(id, group, name)| Item { id, group, name }).collect()
}

// ---------------------------------------------------------------- limpeza

/// O que não pode aparecer num relato público.
#[derive(Clone, Default)]
pub(crate) struct Private {
    homes: Vec<String>,
    user: String,
    /// Nomes e pastas dos projetos.
    projects: Vec<String>,
}

impl Private {
    fn of(a: &App) -> Private {
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let projects = crate::db::list(&a.db.lock().unwrap()).unwrap_or_default();
        Private {
            homes: ["HOME", "USERPROFILE"].into_iter().filter_map(env).collect(),
            user: ["USER", "USERNAME"].into_iter().find_map(env).unwrap_or_default(),
            projects: projects.into_iter().flat_map(|p| [p.path, p.name]).collect(),
        }
    }
}

/// Troca `word` inteira, sem diferenciar maiúsculas.
fn replace_word(text: &str, word: &str, with: &str) -> String {
    // Uma letra só apagaria palavras comuns.
    if word.chars().count() < 2 {
        return text.into();
    }
    let (lower, word) = (text.to_ascii_lowercase(), word.to_ascii_lowercase());
    let inside = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut out = String::new();
    let mut copied = 0;
    for (at, found) in lower.match_indices(&word) {
        let end = at + found.len();
        if inside(text[..at].chars().next_back()) || inside(text[end..].chars().next()) {
            continue;
        }
        out.push_str(&text[copied..at]);
        out.push_str(with);
        copied = end;
    }
    out + &text[copied..]
}

/// Pastas de usuário de qualquer pessoa: "/home/ana/x" vira "~/x".
pub(crate) fn hide_homes(text: &str) -> String {
    let mut out = text.to_string();
    for root in ["/home/", "/Users/", "\\Users\\"] {
        let mut from = 0;
        while let Some(at) = out[from..].find(root).map(|i| i + from) {
            let name = at + root.len();
            let end = out[name..].find(|c: char| "/\\:;,'\"()<>".contains(c) || c.is_whitespace()).map_or(out.len(), |i| i + name);
            // "C:\Users\ana": a letra do disco sai junto.
            let start = if root.starts_with('\\') && out[..at].ends_with(':') { at.saturating_sub(2) } else { at };
            out.replace_range(start..end, "~");
            from = start + 1;
        }
    }
    out
}

/// Endereços: com "://", IP, "nome:porta" ou nome com pontos. Arquivos e versões ficam.
fn is_address(word: &str) -> bool {
    if word.contains("://") {
        // O endereço local do Docker ajuda a entender o erro e não diz nada da pessoa.
        return !word.starts_with("unix://") && !word.starts_with("npipe://");
    }
    if ["github.com", "api.github.com", "gitlab.com"].contains(&word) || word.contains(['/', '\\']) && !word.contains(':') {
        return false;
    }
    let (host, port) = word.rsplit_once(':').filter(|(_, p)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())).map_or((word, false), |(h, _)| (h, true));
    if port && !host.is_empty() || host.matches(':').count() >= 2 {
        return true;
    }
    let parts: Vec<&str> = host.split('.').collect();
    let named = |p: &&str| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    if parts.len() < 2 || !parts.iter().all(|p| named(p)) {
        return false;
    }
    let last = parts[parts.len() - 1];
    let ip = parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok());
    ip || last.len() >= 2 && last.chars().all(char::is_alphabetic) && !["sock", "json", "yml", "yaml", "toml", "exe", "go", "sh", "conf", "env"].contains(&last)
}

fn clean(text: &str, private: &Private) -> String {
    let mut text = crate::sqlguard::mask_emails(&crate::remote::hide_secrets(text));
    // A pasta do projeto antes da pasta do usuário, senão ela deixa de ser encontrada.
    let mut projects = private.projects.clone();
    projects.sort_by_key(|p| std::cmp::Reverse(p.len()));
    for p in &projects {
        text = replace_word(&text, p, ts!("[projeto]", "[project]"));
    }
    for home in &private.homes {
        text = replace_word(&text, home.trim_end_matches(['/', '\\']), "~");
    }
    text = hide_homes(&text);
    let mut out = String::new();
    for piece in text.split_inclusive(|c: char| c.is_whitespace() || "\"'(),;=<>`|".contains(c)) {
        let word = piece.trim_end_matches(|c: char| c.is_whitespace() || "\"'(),;=<>`|".contains(c)).trim_end_matches(['.', ':']);
        if is_address(word) {
            out.push_str(ts!("[endereço]", "[address]"));
            out.push_str(&piece[word.len()..]);
        } else {
            out.push_str(piece);
        }
    }
    replace_word(&out, &private.user, ts!("[usuário]", "[user]"))
}

// ---------------------------------------------------------------- programas

/// "git version 2.43.0" vira "2.43.0".
fn version(text: &str) -> String {
    text.split(|c: char| !c.is_ascii_digit() && c != '.')
        .map(|v| v.trim_matches('.'))
        .find(|v| v.contains('.'))
        .unwrap_or_default()
        .to_string()
}

fn installed(version: &str) -> String {
    if version.is_empty() { ts!("Instalado", "Installed").into() } else { tr!("Versão {version}", "Version {version}") }
}

fn ask(tool: &Tool, args: &[&str]) -> Result<String, String> {
    ask_at(&tool.runner, &tool.path, args)
}

pub(crate) fn ask_at(runner: &Runner, program: &str, args: &[&str]) -> Result<String, String> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut command = runner.build(None, program, args);
    // Grupo próprio: o prazo encerra também o que o programa abriu.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let started = std::time::Instant::now();
    match ai::execute(command, "", PROGRAM, &AtomicBool::new(false), &mut |_| {}) {
        Ok((true, out, _)) => Ok(out),
        Ok((false, out, errors)) => Err(if errors.trim().is_empty() { out } else { errors }),
        Err(_) if started.elapsed() >= PROGRAM => Err(slow().into()),
        Err(e) => Err(e),
    }
}

fn slow() -> &'static str {
    ts!("Não respondeu a tempo", "Did not respond in time")
}

fn in_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// O comando de instalação do sistema da pessoa; vazio quando não se sabe qual é.
pub(crate) fn install(deb: &str, rpm: &str, arch: &str, windows: &str) -> String {
    let found = |program: &str| !cfg!(windows) && in_path(program);
    if cfg!(windows) {
        format!("winget install --id {windows} -e")
    } else if found("apt-get") {
        format!("sudo apt install {deb}")
    } else if found("dnf") {
        format!("sudo dnf install {rpm}")
    } else if found("pacman") {
        format!("sudo pacman -S {arch}")
    } else {
        String::new()
    }
}

fn git(private: &Private) -> Check {
    let Some(tool) = ai::find_tool("git") else {
        return Check::new(State::Attention, ts!("Não encontrado", "Not found"))
            .fix(ts!("O SheepDesk precisa do Git para branches, commits e clones.", "SheepDesk needs Git for branches, commits and clones."), install("git", "git", "git", "Git.Git"))
            .link("https://git-scm.com/downloads");
    };
    let found = match ask(&tool, &["--version"]) {
        Ok(out) => version(&out),
        Err(e) => return failed(&e, private),
    };
    // Só interessa se há um valor: ele não sai daqui.
    let has = |key: &str| ask(&tool, &["config", "--global", "--get", key]).is_ok_and(|v| !v.trim().is_empty());
    git_identity(&found, has("user.name"), has("user.email"))
}

fn git_identity(found: &str, name: bool, email: bool) -> Check {
    let found = installed(found);
    if name && email {
        return Check::new(State::Ok, tr!("{found}, com nome e e-mail configurados", "{found}, with name and email set"));
    }
    let mut commands = Vec::new();
    if !name {
        commands.push(ts!("git config --global user.name \"Seu nome\"", "git config --global user.name \"Your name\""));
    }
    if !email {
        commands.push(ts!("git config --global user.email \"voce@exemplo.com\"", "git config --global user.email \"you@example.com\""));
    }
    let missing = match (name, email) {
        (false, false) => ts!("sem nome e e-mail", "no name or email"),
        (false, _) => ts!("sem nome", "no name"),
        _ => ts!("sem e-mail", "no email"),
    };
    Check::new(State::Attention, format!("{found}, {missing}")).fix(ts!("O Git pede os dois para fazer commits. Troque pelos seus e rode.", "Git needs both to commit. Replace with yours and run."), commands.join("\n"))
}

fn failed(error: &str, private: &Private) -> Check {
    Check::new(State::Attention, ts!("Encontrado, mas não funcionou", "Found, but it did not work")).fix(ts!("Rode o programa em um terminal para ver o que acontece.", "Run the program in a terminal to see what happens."), "").detail(error, private)
}

pub(crate) fn docker(tool: Option<Tool>, private: &Private) -> Check {
    let Some(tool) = tool else {
        return Check::new(State::Optional, ts!("Não instalado", "Not installed"))
            .fix(ts!("Só é preciso para projetos com containers. O guia oficial mostra como instalar.", "Only needed for projects with containers. The official guide shows how to install it."), if cfg!(windows) { install("", "", "", "Docker.DockerDesktop") } else { String::new() })
            .link("https://docs.docker.com/get-started/get-docker/");
    };
    match ask(&tool, &["version", "--format", "{{.Server.Version}}"]) {
        Ok(out) => docker_compose(&version(&out), ask(&tool, &["compose", "version", "--short"]).ok().as_deref()),
        Err(e) => docker_problem(&e, private),
    }
}

fn docker_compose(server: &str, compose: Option<&str>) -> Check {
    let server = installed(server);
    match compose {
        Some(c) => Check::new(State::Ok, tr!("{server}, respondendo, com docker compose {}", "{server}, responding, with docker compose {}", version(c))),
        None => Check::new(State::Attention, tr!("{server}, respondendo, mas sem o docker compose", "{server}, responding, but without docker compose"))
            .fix(ts!("Instale o pacote docker-compose-plugin (ou docker-compose-v2, no Docker do Ubuntu).", "Install the docker-compose-plugin package (or docker-compose-v2, for Ubuntu's own Docker)."), "")
            .link("https://docs.docker.com/compose/install/"),
    }
}

fn docker_problem(error: &str, private: &Private) -> Check {
    let text = error.to_lowercase();
    if text.contains("permission denied") {
        return Check::new(State::Attention, ts!("Instalado, mas o seu usuário não tem permissão", "Installed, but your user has no permission"))
            .fix(ts!("Rode o comando, saia do sistema e entre de novo. Ele dá ao seu usuário poder de administrador pelo Docker.", "Run the command, sign out of the system and back in. It gives your user administrator power through Docker."), "sudo usermod -aG docker $USER")
            .detail(error, private);
    }
    let stopped = ["cannot connect", "is the docker daemon running", "failed to connect", "error during connect", "no such file"].iter().any(|p| text.contains(p));
    if !stopped {
        return failed(error, private);
    }
    let check = Check::new(State::Attention, ts!("Instalado, mas não está rodando", "Installed, but not running"));
    if cfg!(windows) || text.contains("desktop") {
        check.fix(ts!("Abra o Docker Desktop e espere ele iniciar.", "Open Docker Desktop and wait for it to start."), "")
    } else {
        check.fix(ts!("Inicie o serviço do Docker.", "Start the Docker service."), "sudo systemctl start docker")
    }
    .detail(error, private)
}

fn wsl() -> Check {
    match runner::default_distro() {
        Ok(_) => Check::new(State::Ok, ts!("Instalado, com uma distro pronta", "Installed, with a distro ready")),
        Err(_) => Check::new(State::Optional, ts!("Sem nenhuma distro", "No distro found")).fix(ts!("Só é preciso para projetos que ficam no Linux do Windows.", "Only needed for projects that live in Windows' Linux."), "wsl --install"),
    }
}

/// O `gh` e o `glab`: um jeito de conectar a conta, não uma exigência.
fn forge_cli(name: &'static str, private: &Private, install: String, link: &str, signed_in: impl FnOnce() -> bool) -> Check {
    let Some(tool) = ai::find_tool(name) else {
        return Check::new(State::Optional, ts!("Não instalado", "Not installed"))
            .fix(ts!("Se preferir, conecte a conta com um token em Configurações.", "If you prefer, connect the account with a token in Settings."), install)
            .link(link);
    };
    let found = match ask(&tool, &["--version"]) {
        Ok(out) => installed(&version(&out)),
        Err(e) => return failed(&e, private),
    };
    if !cfg!(windows) && !in_path(name) {
        return Check::new(State::Attention, tr!("{found}, mas o app não consegue usar", "{found}, but the app cannot use it"))
            .fix(ts!("A pasta dele só está no PATH do terminal. Saia do sistema e entre de novo, ou instale pelo gerenciador de pacotes.", "Its folder is only in the terminal's PATH. Sign out of the system and back in, or install it with the package manager."), "");
    }
    if signed_in() {
        return Check::new(State::Ok, tr!("{found}, conectado", "{found}, signed in"));
    }
    Check::new(State::Optional, tr!("{found}, sem conta", "{found}, not signed in")).fix(ts!("Entre por aqui para o app usar esse login.", "Sign in here for the app to use this login."), format!("{name} auth login"))
}

fn account(status: Result<GitHubStatus, String>, private: &Private) -> Check {
    let error = match status {
        Ok(s) if s.login.is_some() => {
            let how = match s.source.as_str() {
                "gh" | "glab" => tr!("pelo {}", "through {}", s.source),
                "git" => ts!("pela credencial do Git", "through the Git credential").into(),
                _ => ts!("pelo token salvo no app", "through the token saved in the app").into(),
            };
            return Check::new(State::Ok, tr!("Conectada {how}", "Connected {how}"));
        }
        Ok(s) => s.error,
        Err(e) => Some(e),
    };
    match error {
        Some(e) => Check::new(State::Attention, ts!("O login não funcionou", "The login did not work")).fix(ts!("Confira a internet e o login em Configurações.", "Check your connection and the login in Settings."), "").detail(&e, private),
        None => Check::new(State::Optional, ts!("Não conectada", "Not connected")).fix(ts!("Conecte para ver PRs e clonar os seus repositórios.", "Connect it to see PRs and clone your repositories."), ""),
    }
}

fn ai_cli(a: &App, id: &str, private: &Private) -> Check {
    let Some((_, _, command)) = CLIS.iter().find(|c| c.0 == id) else {
        return Check::new(State::Attention, ts!("Item desconhecido", "Unknown item"));
    };
    let Some(tool) = ai::find_tool(command) else {
        return Check::new(State::Optional, ts!("Não instalado", "Not installed")).fix(ts!("Instale se quiser usar esta IA. Uma já basta.", "Install it if you want to use this AI. One is enough."), "");
    };
    let found = installed(&version(&crate::ai_sessions::probe_cli_version(&tool)));
    let Ok(provider) = ai::provider(id) else {
        return Check::new(State::Ok, found).fix(ts!("O login dele só aparece ao abrir uma sessão.", "Its login only shows when you open a session."), "");
    };
    let status = ai::cli_status(provider, &a.data_dir.join("ai-sandbox"));
    match status.logged_in {
        Some(true) => Check::new(State::Ok, tr!("{found}, conectado", "{found}, signed in")),
        Some(false) => Check::new(State::Attention, tr!("{found}, sem conta", "{found}, not signed in")).fix(ts!("Entre com a sua conta em Configurações.", "Sign in with your account in Settings."), ""),
        None => failed(&status.detail, private),
    }
}

pub(crate) fn examine(a: &App, id: &str) -> Check {
    let private = Private::of(a);
    match id {
        "git" => git(&private),
        "docker" => docker(ai::find_tool("docker"), &private),
        "wsl" => wsl(),
        "github" => account(a.github_account(), &private),
        "gitlab" => account(a.gitlab_account(), &private),
        "enterprise" => account(a.enterprise_account().and_then(|s| s.ok_or_else(String::new)), &private),
        "gh" => forge_cli("gh", &private, install("gh", "gh", "github-cli", "GitHub.cli"), "https://cli.github.com", || crate::github::gh_token().is_some()),
        "glab" => forge_cli("glab", &private, install("glab", "glab", "glab", "GLab.GLab"), "https://gitlab.com/gitlab-org/cli", || {
            crate::gitlab::normalize_base_url(&a.gitlab_base_url()).is_ok_and(|(_, host)| crate::gitlab::glab_token(&host, true).is_some())
        }),
        _ => ai_cli(a, id, &private),
    }
}

/// O item que passar do prazo termina sozinho em segundo plano, sem segurar a tela.
fn within(limit: Duration, work: impl FnOnce() -> Check + Send + 'static) -> Check {
    let (send, done) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(work());
    });
    done.recv_timeout(limit)
        .unwrap_or_else(|_| Check::new(State::Attention, slow()).fix(ts!("Verifique de novo. Se continuar, rode o programa em um terminal.", "Check again. If it keeps happening, run the program in a terminal."), ""))
}

// ---------------------------------------------------------------- texto para relatar

fn system() -> String {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let name = if cfg!(windows) {
        Runner::Native.run(None, "cmd", &["/C", "ver"]).unwrap_or_default().trim().to_string()
    } else {
        let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).unwrap_or(std::env::consts::OS).trim_matches('"').to_string()
    };
    let kind = if env("APPIMAGE").is_empty() { "" } else { "AppImage" };
    [name.as_str(), std::env::consts::ARCH, &env("XDG_CURRENT_DESKTOP"), &env("XDG_SESSION_TYPE"), kind].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ")
}

fn report(system: &str, items: &[Item], checks: &[Check]) -> String {
    let mut out = tr!("SheepDesk {}\nSistema: {system}\nIdioma: {}\n", "SheepDesk {}\nSystem: {system}\nLanguage: {}\n", env!("CARGO_PKG_VERSION"), crate::i18n::lang().code());
    for item in items {
        let Some(c) = checks.iter().find(|c| c.id == item.id) else { continue };
        let state = match c.state {
            State::Ok => "ok",
            State::Optional => ts!("opcional", "optional"),
            State::Attention => ts!("atenção", "attention"),
        };
        out += &format!("- {} [{state}]: {}", item.name, c.text);
        if !c.detail.is_empty() {
            out += &format!(" ({})", c.detail);
        }
        out.push('\n');
    }
    out
}

#[tauri::command]
pub async fn doctor_items(app: Managed<'_, App>) -> Result<Vec<Item>, String> {
    blocking(app, |a| Ok(items(a.enterprise_host().is_some()))).await
}

#[tauri::command]
pub async fn doctor_check(app: Managed<'_, App>, id: String) -> Result<Check, String> {
    blocking(app, move |a| {
        let wanted = id.clone();
        Ok(Check { id, ..within(ITEM, move || examine(&a, &wanted)) })
    })
    .await
}

#[tauri::command]
pub async fn doctor_report(app: Managed<'_, App>, checks: Vec<Check>) -> Result<String, String> {
    blocking(app, move |a| Ok(report(&system(), &items(a.enterprise_host().is_some()), &checks))).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn private() -> Private {
        Private { homes: vec!["/home/ana".into()], user: "ana".into(), projects: vec!["Loja Secreta".into(), "/srv/clientes/loja".into(), "/home/ana/cofre".into()] }
    }

    #[test]
    fn o_relato_nao_leva_dados_pessoais() {
        let raw = [
            "open /home/ana/.docker/config.json: denied",
            "C:\\Users\\Ana Maria\\x C:\\Users\\bia\\.gitconfig /home/bia/y",
            "login ana@empresa.com.br recusado para ana",
            concat!("token gh", "p_abcdefghijklmnopqrstuvwxyz0123456789 e https://user:senha123@git.empresa.com/x"),
            "dial tcp 10.0.0.5:2375: lookup docker.empresa.local: no such host nas:2375 [fe80::1]:22 192.168.0.9",
            "projeto LOJA SECRETA em /srv/clientes/loja/compose.yml e /home/ana/cofre/.env",
        ];
        for line in raw {
            let mut check = failed(line, &private());
            check.id = "docker".into();
            let text = report("Linux", &items(false), &[check]).to_lowercase();
            for hidden in ["ana", "bia", "empresa", "abcdef", "senha123", "10.0.0.5", "nas:", "fe80", "192.168", "secreta", "/srv", "cofre"] {
                assert!(!text.contains(hidden), "{hidden} em {text}");
            }
        }
    }

    #[test]
    fn a_limpeza_mantem_o_que_ajuda_a_entender() {
        let said = |t: &str| clean(t, &private());
        assert_eq!(said("open /home/ana/.docker/config.json: denied"), "open ~/.docker/config.json: denied");
        assert_eq!(said("C:\\Users\\bia\\x"), "~\\x");
        assert_eq!(said("unix:///var/run/docker.sock: version 29.1.3, banana"), "unix:///var/run/docker.sock: version 29.1.3, banana");
        assert_eq!(said("tcp://10.0.0.5:2375. Is it running?"), "[endereço]. Is it running?");
        assert_eq!(said("github.com recusou"), "github.com recusou");
    }

    #[test]
    fn explica_os_problemas_do_docker() {
        let p = Private::default();
        let denied = docker_problem("permission denied while trying to connect to the Docker daemon socket at unix:///var/run/docker.sock", &p);
        assert!(denied.command.contains("usermod") && denied.state == State::Attention);
        let desktop = docker_problem("Cannot connect to the Docker daemon at unix:///home/a/.docker/desktop/docker.sock. Is the docker daemon running?", &p);
        assert!(desktop.command.is_empty() && desktop.fix.contains("Docker Desktop"));
        let stopped = docker_problem("Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?", &p);
        assert_eq!(stopped.command.is_empty(), cfg!(windows));
        assert_eq!(docker_compose("29.1.3", None).state, State::Attention);
        assert!(docker_compose("29.1.3", Some("v2.40.3\n")).text.contains("compose 2.40.3"));
    }

    #[test]
    fn o_opcional_nao_vira_problema() {
        let status = |login: Option<&str>, error: Option<&str>| Ok(GitHubStatus { source: "gh".into(), login: login.map(Into::into), error: error.map(Into::into), rate_limit: None });
        assert_eq!(account(status(None, None), &private()).state, State::Optional);
        assert_eq!(account(status(None, Some("401")), &private()).state, State::Attention);
        let ok = account(status(Some("ana-dev"), None), &private());
        assert!(ok.state == State::Ok && !ok.text.contains("ana"));
        assert_eq!(git_identity("2.43.0", true, true).state, State::Ok);
        let none = git_identity("2.43.0", true, false);
        assert!(none.command.contains("user.email") && !none.command.contains("user.name"));
    }

    #[test]
    fn le_a_versao_e_respeita_o_prazo() {
        for (text, want) in [("git version 2.43.0", "2.43.0"), ("Docker version 29.1.3, build f52", "29.1.3"), ("2.1.5 (Claude Code)", "2.1.5"), ("v2.40.3", "2.40.3"), ("nada", "")] {
            assert_eq!(version(text), want);
        }
        let late = within(Duration::from_millis(30), || {
            std::thread::sleep(Duration::from_millis(400));
            Check::new(State::Ok, "")
        });
        assert_eq!(late.state, State::Attention);
    }
}
