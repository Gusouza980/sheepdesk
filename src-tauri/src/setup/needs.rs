//! O que a receita usa e não está neste computador. Só olha e avisa: não instala, não impede de rodar e não
//! executa nada do projeto. Um passo anterior pode instalar o que falta.

use super::recipe::{Os, Step, What};
use super::{is_windows, Location};
use crate::ai::{self, Tool};
use crate::doctor::{self, Check, State};
use crate::runner::Runner;
use serde::Serialize;

#[derive(Serialize)]
pub struct Need {
    name: String,
    #[serde(flatten)]
    check: Check,
    /// Os passos que o usam.
    steps: Vec<usize>,
}

impl Need {
    /// "docker: Instalado, mas não está rodando".
    pub fn told(&self) -> String {
        format!("{}: {}", self.name, self.check.text())
    }
}

/// Os programas chamados em uma linha de comando. Na dúvida, deixa de fora: um aviso falso atrapalha mais.
pub fn programs(command: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    // A próxima palavra é um programa.
    let mut first = true;
    let mut before = ' ';
    let mut chars = command.chars().chain([' ']).peekable();
    while let Some(c) = chars.next() {
        let ends = match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
                word.push(c);
                false
            }
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.push(c);
                false
            }
            // Em `2>&1` e `&>arquivo` o `&` não separa comandos.
            None if c == '&' && (before == '>' || before == '<' || chars.peek() == Some(&'>')) => {
                word.push(c);
                false
            }
            None if c.is_whitespace() || ";|&()".contains(c) => true,
            None => {
                word.push(c);
                false
            }
        };
        before = c;
        if !ends {
            continue;
        }
        if word.starts_with('#') {
            break;
        }
        if first && !word.is_empty() {
            let name = word.split_once('=').map_or(word.as_str(), |(n, _)| n);
            let sets = name.len() < word.len() && !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            let passes = ["env", "exec", "time", "nohup", "command", "if", "then", "else", "elif", "do", "while", "until", "!", "{"].contains(&word.as_str());
            if !sets && !passes {
                first = false;
                let plain = word.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c)) && word.chars().any(|c| c.is_ascii_alphabetic()) && !word.starts_with(['-', '.']);
                if plain && !out.contains(&word) {
                    out.push(word.clone());
                }
            }
        }
        word.clear();
        if !c.is_whitespace() {
            first = true;
        }
    }
    out
}

/// O que os passos usam, na ordem em que aparece. O que já está feito ou é de outro sistema não conta.
pub fn used(steps: &[Step], windows: bool, exists: &dyn Fn(&str) -> bool) -> Vec<(String, Vec<usize>)> {
    let mut all: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        if step.os == if windows { Os::Linux } else { Os::Windows } {
            continue;
        }
        let names = match &step.what {
            What::Command { done_if, .. } if !done_if.is_empty() && exists(done_if) => continue,
            What::Containers | What::Command { service: Some(_), .. } | What::Keep { service: Some(_), .. } => vec!["docker".to_string()],
            What::Command { command, .. } | What::Keep { command, .. } => programs(command),
            What::Wait { .. } | What::Manual { .. } => continue,
        };
        for name in names {
            match all.iter_mut().find(|(n, _)| *n == name) {
                Some((_, at)) => at.push(i),
                None => all.push((name, vec![i])),
            }
        }
    }
    all
}

/// Dos nomes, os que não existem aqui, vistos pelo mesmo shell que roda os passos.
fn missing(location: &Location, names: &[&str]) -> Result<Vec<String>, String> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    if is_windows(location) {
        // Estes são do próprio `cmd`: não existem como arquivo.
        const BUILT_IN: &[&str] = &["cd", "chdir", "echo", "set", "copy", "call", "mkdir", "md", "del", "erase", "rd", "rmdir", "type", "move", "ren", "rename", "start", "exit", "for", "rem", "pushd", "popd", "setlocal", "endlocal", "mklink", "ver", "cls", "dir"];
        return Ok(names.iter().filter(|n| !BUILT_IN.contains(&n.to_ascii_lowercase().as_str()) && doctor::ask_at(&location.runner, "where", &[n]).is_err()).map(|n| n.to_string()).collect());
    }
    // O que o perfil da pessoa escrever ao abrir o shell não se confunde com a resposta.
    const MARK: &str = "sheepdesk-missing:";
    let script = format!("{}for p in \"$@\"; do command -v -- \"$p\" >/dev/null 2>&1 || echo \"{MARK}$p\"; done; echo {MARK}", ai::prelude());
    let args: Vec<&str> = ["-lc", &script, "_"].into_iter().chain(names.iter().copied()).collect();
    let out = doctor::ask_at(&location.runner, "bash", &args)?;
    let found: Vec<String> = out.lines().filter_map(|l| l.trim().strip_prefix(MARK).map(String::from)).collect();
    // Sem o fim, o shell saiu antes de olhar tudo.
    if found.last().is_none_or(|l| !l.is_empty()) {
        return Err(ts!("Não foi possível conferir os programas deste computador.", "Could not check the programs on this computer.").into());
    }
    Ok(found.into_iter().filter(|n| names.contains(&n.as_str())).collect())
}

/// Onde encontrar os mais comuns. O comando é só para copiar.
fn advice(name: &str, native: bool) -> Check {
    let check = Check::new(State::Attention, ts!("Não encontrado", "Not found"));
    let system = |deb, rpm, arch, windows| if native { doctor::install(deb, rpm, arch, windows) } else { String::new() };
    let (link, command) = match name {
        "node" | "npm" | "npx" => ("https://nodejs.org/en/download", String::new()),
        "pnpm" => ("https://pnpm.io/installation", "npm install -g pnpm".into()),
        "yarn" => ("https://yarnpkg.com/getting-started/install", String::new()),
        "bun" | "bunx" => ("https://bun.sh/docs/installation", String::new()),
        "php" => ("https://www.php.net/manual/install.php", String::new()),
        "composer" => ("https://getcomposer.org/download/", String::new()),
        "python3" | "python" | "pip" | "pip3" => ("https://www.python.org/downloads/", String::new()),
        "poetry" => ("https://python-poetry.org/docs/#installation", String::new()),
        "uv" | "uvx" => ("https://docs.astral.sh/uv/getting-started/installation/", String::new()),
        "ruby" | "bundle" | "gem" => ("https://www.ruby-lang.org/en/documentation/installation/", String::new()),
        "go" => ("https://go.dev/doc/install", String::new()),
        "cargo" | "rustc" => ("https://www.rust-lang.org/tools/install", String::new()),
        "java" | "javac" => ("https://adoptium.net/", String::new()),
        "mvn" => ("https://maven.apache.org/install.html", String::new()),
        "dotnet" => ("https://dotnet.microsoft.com/download", String::new()),
        "git" => ("https://git-scm.com/downloads", system("git", "git", "git", "Git.Git")),
        "make" => ("", if cfg!(windows) { String::new() } else { system("make", "make", "make", "") }),
        _ => return check.fix(ts!("Instale antes de preparar, ou confira se um passo anterior já faz isso.", "Install it before setting up, or check whether an earlier step already does it."), ""),
    };
    check.fix(ts!("Instale na versão que o projeto pede.", "Install the version the project asks for."), command).link(link)
}

pub fn find(steps: &[Step], location: &Location, exists: &dyn Fn(&str) -> bool) -> Result<Vec<Need>, String> {
    let used = used(steps, is_windows(location), exists);
    let names: Vec<&str> = used.iter().map(|(n, _)| n.as_str()).collect();
    let missing = missing(location, &names)?;
    Ok(used
        .into_iter()
        .filter_map(|(name, steps)| {
            let gone = missing.contains(&name);
            let check = if name == "docker" {
                // Instalado e parado também impede: aqui vale o diagnóstico inteiro.
                Some(doctor::docker((!gone).then(|| Tool { runner: location.runner.clone(), path: "docker".into() }), &Default::default())).filter(|c| !c.fine())
            } else {
                gone.then(|| advice(&name, location.runner == Runner::Native))
            };
            check.map(|check| Need { name, check, steps })
        })
        .collect())
}

/// O sistema onde os passos rodam, para a mensagem à IA.
pub fn system(location: &Location) -> &'static str {
    match location.runner {
        Runner::Wsl(_) => "Linux (WSL)",
        Runner::Native if cfg!(windows) => "Windows",
        Runner::Native if cfg!(target_os = "macos") => "macOS",
        Runner::Native => "Linux",
    }
}
