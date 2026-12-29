//! A receita: os passos que levam o projeto do clone até responder, e as regras do que pode entrar nela.

use crate::agent_skills::pack;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const MAX_STEPS: usize = 20;
const MAX_COMMAND: usize = 1000;
const MAX_TEXT: usize = 500;
pub const MAX_WAIT: u32 = 600;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    #[default]
    Any,
    /// Vale também para o WSL e o macOS.
    Linux,
    Windows,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum What {
    Command {
        command: String,
        #[serde(default)]
        service: Option<String>,
        /// Arquivo ou pasta que, existindo, dispensa o passo.
        #[serde(default)]
        done_if: String,
        #[serde(default)]
        wipes: bool,
        /// Falhou? Tenta de novo por até estes segundos (um banco que ainda está subindo). Zero: não repete.
        #[serde(default)]
        retry: u32,
    },
    /// Não termina sozinho: fica num terminal do app.
    Keep {
        command: String,
        #[serde(default)]
        service: Option<String>,
    },
    Containers,
    Wait {
        url: String,
        /// Zero: qualquer resposta que não seja erro.
        #[serde(default)]
        status: u16,
        seconds: u32,
    },
    Manual { text: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub name: String,
    #[serde(default)]
    pub os: Os,
    #[serde(flatten)]
    pub what: What,
}

impl Step {
    /// Apaga dados: porque quem montou disse, ou porque o app reconheceu o comando.
    pub fn wipes(&self) -> bool {
        match &self.what {
            What::Command { command, wipes, .. } => *wipes || destroys(command),
            What::Keep { command, .. } => destroys(command),
            _ => false,
        }
    }
}

/// Identifica exatamente esta receita: qualquer mudança dá outro valor.
pub fn hash(steps: &[Step]) -> String {
    let text = serde_json::to_vec(steps).unwrap_or_default();
    Sha256::digest(text).iter().map(|b| format!("{b:02x}")).collect()
}

/// As palavras de uma linha de comando, sem o caminho, onde quer que estejam na linha.
fn words(command: &str) -> Vec<String> {
    command
        .to_ascii_lowercase()
        // O shell junta `su\do` e `su""do`.
        .replace(['\\', '"', '\'', '^'], "")
        .split(|c: char| !(c.is_ascii_alphanumeric() || "._-/:".contains(c)))
        .map(|w| w.rsplit('/').next().unwrap_or(w).trim_end_matches(".exe").to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

fn asks_admin(command: &str, on_machine: bool) -> bool {
    // Dentro de um container, `su` só troca de usuário do próprio container.
    words(command).iter().any(|w| ["sudo", "doas", "pkexec", "runas", "gsudo"].contains(&w.as_str()) || (on_machine && w == "su"))
}

/// Comandos conhecidos por apagar dados. Não pega tudo, e a tela diz isso.
pub fn destroys(command: &str) -> bool {
    let w = words(command);
    let has = |x: &str| w.iter().any(|i| i == x);
    let pair = |a: &str, b: &str| w.windows(2).any(|p| p[0] == a && p[1] == b);
    let flag = |c: char| w.iter().any(|i| i.starts_with('-') && !i.starts_with("--") && i.contains(c));
    const ALONE: &[&str] = &[
        "migrate:fresh", "migrate:refresh", "migrate:reset", "db:wipe", "db:drop", "db:reset", "db:setup", "db:recreate", "--force-reset", "dropdb",
        "flushall", "flushdb", "truncate", "shred", "mkfs", "schema:drop", "doctrine:database:drop", "doctrine:schema:drop", "rmdir",
    ];
    ALONE.iter().any(|x| has(x))
        || (has("rm") && (flag('r') || flag('R') || has("--recursive")))
        || (has("down") && (has("-v") || has("--volumes")))
        || pair("migrate", "reset")
        || (has("manage.py") && has("flush"))
        || pair("volume", "rm") || pair("volume", "prune") || pair("system", "prune")
        || pair("drop", "database") || pair("drop", "table") || pair("drop", "schema")
        || (has("git") && has("clean")) || (has("git") && has("reset") && has("--hard"))
        || (has("del") && command.contains('/')) || (has("rd") && command.contains('/'))
}

/// Um caminho dentro da pasta do projeto, que só será olhado.
fn inside(path: &str) -> bool {
    path.len() <= 200 && !path.contains(['\\', ':', '\0']) && path.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

/// O endereço, se for deste computador. Não segue para fora nem leva senha.
pub fn local_url(url: &str) -> Option<tauri::Url> {
    let url = tauri::Url::parse(url).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let local = ["localhost", "127.0.0.1", "[::1]"].contains(&host.as_str()) || host.ends_with(".localhost");
    (local && ["http", "https"].contains(&url.scheme()) && url.username().is_empty() && url.password().is_none()).then_some(url)
}

fn text(value: &str, max: usize) -> Result<String, String> {
    let value = value.trim();
    if value.chars().count() > max {
        return Err(tr!("o texto passa de {max} caracteres.", "the text is over {max} characters."));
    }
    if value.contains(['\n', '\t']) || pack::visible(value).1 {
        return Err(ts!("há quebras de linha ou caracteres que não aparecem.", "it has line breaks or characters that do not show.").into());
    }
    if crate::remote::hide_secrets(value) != value {
        return Err(ts!("parece ter uma senha ou um token. Deixe o valor no .env.", "it seems to contain a password or token. Keep the value in .env.").into());
    }
    Ok(value.into())
}

fn command(value: &str, service: &Option<String>) -> Result<(String, Option<String>), String> {
    let value = text(value, MAX_COMMAND)?;
    if value.is_empty() {
        return Err(ts!("escreva o comando.", "write the command.").into());
    }
    let service = service.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    if service.as_ref().is_some_and(|s| s.len() > 100 || s.starts_with('-') || !s.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))) {
        return Err(ts!("o nome do serviço não é válido.", "the service name is not valid.").into());
    }
    if asks_admin(&value, service.is_none()) {
        return Err(ts!("não roda nada como administrador. Use um passo manual.", "nothing runs as administrator. Use a manual step.").into());
    }
    Ok((value, service))
}

fn check_one(step: Step) -> Result<Step, String> {
    let name = text(&step.name, 80)?;
    if name.is_empty() {
        return Err(ts!("dê um nome ao passo.", "name the step.").into());
    }
    let what = match step.what {
        What::Command { command: c, service, done_if, wipes, retry } => {
            let (command, service) = command(&c, &service)?;
            let done_if = text(&done_if, 200)?.trim_end_matches('/').to_string();
            if !done_if.is_empty() && !inside(&done_if) {
                return Err(ts!("“Já está feito se” aceita só um caminho dentro do projeto.", "“Already done if” only accepts a path inside the project.").into());
            }
            if retry > MAX_WAIT {
                return Err(tr!("o prazo vai até {MAX_WAIT} segundos.", "the time limit goes up to {MAX_WAIT} seconds."));
            }
            let retry = if wipes || destroys(&command) { 0 } else { retry };
            What::Command { command, service, done_if, wipes, retry }
        }
        What::Keep { command: c, service } => {
            let (command, service) = command(&c, &service)?;
            What::Keep { command, service }
        }
        What::Containers => What::Containers,
        What::Wait { url, status, seconds } => {
            let url = text(&url, 300)?;
            local_url(&url).ok_or(ts!("só aceita um endereço deste computador, como http://localhost:8000.", "it only accepts an address on this computer, such as http://localhost:8000."))?;
            if status != 0 && !(100..=599).contains(&status) {
                return Err(ts!("o status esperado vai de 100 a 599.", "the expected status goes from 100 to 599.").into());
            }
            if !(1..=MAX_WAIT).contains(&seconds) {
                return Err(tr!("o prazo vai de 1 a {MAX_WAIT} segundos.", "the time limit goes from 1 to {MAX_WAIT} seconds."));
            }
            What::Wait { url, status, seconds }
        }
        What::Manual { text: t } => {
            let t = text(&t, MAX_TEXT)?;
            if t.is_empty() {
                return Err(ts!("escreva o que a pessoa deve fazer.", "write what the person should do.").into());
            }
            What::Manual { text: t }
        }
    };
    Ok(Step { name, os: step.os, what })
}

/// A receita pronta para guardar, ou por que não serve. Vale também antes de executar.
pub fn check(steps: Vec<Step>) -> Result<Vec<Step>, String> {
    if steps.len() > MAX_STEPS {
        return Err(tr!("Uma receita tem até {MAX_STEPS} passos.", "A recipe has up to {MAX_STEPS} steps."));
    }
    steps
        .into_iter()
        .enumerate()
        .map(|(i, s)| {
            let n = i + 1;
            check_one(s).map_err(|e| tr!("Passo {n}: {e}", "Step {n}: {e}"))
        })
        .collect()
}

// Sugestões ---------------------------------------------------------------------------------------

/// O que se sabe do projeto sem executar nada.
pub struct Found<'a> {
    pub root: &'a Path,
    pub docker: bool,
    pub services: &'a [String],
    /// Portas publicadas: serviço, porta deste computador e a de dentro.
    pub ports: &'a [(String, u16, u16)],
    pub sail: Option<&'a str>,
    /// Endereços já cadastrados para checar.
    pub checks: &'a [String],
    pub windows: bool,
}

fn run(name: &str, command: String, service: Option<String>, done_if: &str, retry: u32) -> Step {
    Step { name: name.into(), os: Os::Any, what: What::Command { command, service, done_if: done_if.into(), wipes: false, retry } }
}

/// Uma receita para começar, só pelos arquivos da pasta.
pub fn suggest(p: &Found) -> Vec<Step> {
    let has = |f: &str| p.root.join(f).is_file();
    let read = |f: &str| std::fs::read_to_string(p.root.join(f)).unwrap_or_default();
    let first = |names: &[&str]| names.iter().find_map(|n| p.services.iter().find(|s| s == n).cloned());
    let install = ts!("Instalar dependências", "Install dependencies");
    let (mut before, mut after) = (Vec::new(), Vec::new());

    if has(".env.example") {
        let copy = if p.windows { "copy .env.example .env" } else { "cp .env.example .env" };
        before.push(run(ts!("Criar o .env", "Create the .env"), copy.into(), None, ".env", 0));
    }
    let names: Vec<&str> = p.services.iter().map(String::as_str).collect();
    let php = p.sail.map(String::from).or_else(|| crate::migrations::php_candidates(&names).first().filter(|_| p.docker).map(|s| s.to_string()));
    let as_sail = |c: &str| if p.sail.is_some() { format!("gosu sail {c}") } else { c.to_string() };
    if has("composer.json") {
        let label = format!("{install} (Composer)");
        if p.sail.is_some() {
            // O Sail se constrói a partir do `vendor`: sem ele, não há container onde rodar o Composer.
            let compose: String = crate::docker::COMPOSE_FILES.iter().map(|f| read(f)).collect();
            let version = compose.split("runtimes/").nth(1).map(|v| v.chars().take_while(|c| c.is_ascii_digit() || *c == '.').filter(|c| *c != '.').collect::<String>()).filter(|v| v.len() == 2).unwrap_or("84".into());
            before.push(run(&label, format!("docker run --rm -u \"$(id -u):$(id -g)\" -v \"$(pwd):/var/www/html\" -w /var/www/html laravelsail/php{version}-composer:latest composer install --ignore-platform-reqs"), None, "vendor", 0));
        } else {
            let step = run(&label, "composer install --no-interaction".into(), php.clone(), "vendor", 0);
            if php.is_some() { after.push(step) } else { before.push(step) }
        }
    }
    if has("package.json") {
        let command = if has("pnpm-lock.yaml") { "pnpm install --frozen-lockfile" } else if has("yarn.lock") { "yarn install" } else if has("bun.lock") || has("bun.lockb") { "bun install" } else if has("package-lock.json") { "npm ci" } else { "npm install" };
        let service = first(&["node", "frontend", "front", "vite"]);
        let step = run(&format!("{install} ({})", command.split(' ').next().unwrap_or("npm")), command.into(), service.clone(), "node_modules", 0);
        if service.is_some() { after.push(step) } else { before.push(step) }
    }
    for (lock, command) in [("uv.lock", "uv sync"), ("poetry.lock", "poetry install --no-interaction"), ("Gemfile.lock", "bundle install"), ("go.mod", "go mod download")] {
        if has(lock) {
            before.push(run(&format!("{install} ({})", command.split(' ').next().unwrap_or("")), command.into(), None, "", 0));
        }
    }

    let artisan = has("artisan");
    if artisan && !(p.windows && php.is_none()) {
        // Só cria a chave que falta: trocar a que existe inutiliza o que já foi encriptado com ela.
        let command = format!("grep -q '^APP_KEY=.' .env || {}", as_sail("php artisan key:generate"));
        after.push(run(ts!("Criar a chave da aplicação", "Create the application key"), command, php.clone(), "", 0));
    }
    let env = if has(".env") { read(".env") } else { read(".env.example") };
    let sqlite = artisan && env.lines().any(|l| l.trim() == "DB_CONNECTION=sqlite") && !env.lines().any(|l| l.trim().starts_with("DB_DATABASE="));
    if sqlite {
        let command = if p.windows { "type nul > database\\database.sqlite" } else { "touch database/database.sqlite" };
        before.push(run(ts!("Criar o arquivo do banco", "Create the database file"), command.into(), None, "database/database.sqlite", 0));
    }
    // Com containers, o banco pode ainda estar subindo.
    let retry = if p.docker && !sqlite { 60 } else { 0 };
    let migrate = ts!("Criar as tabelas do banco", "Create the database tables");
    let node = first(&["node", "api", "backend", "server", "app"]).filter(|_| p.docker);
    if artisan {
        after.push(run(migrate, as_sail("php artisan migrate --no-interaction"), php.clone(), "", retry));
    } else if has("prisma/schema.prisma") {
        after.push(run(migrate, "npx prisma migrate deploy".into(), node, "", retry));
    } else if ["knexfile.js", "knexfile.ts", "knexfile.mjs"].iter().any(|f| has(f)) {
        after.push(run(migrate, "npx knex migrate:latest".into(), node, "", retry));
    } else if ["drizzle.config.ts", "drizzle.config.js", "drizzle.config.mjs"].iter().any(|f| has(f)) {
        after.push(run(migrate, "npx drizzle-kit migrate".into(), node, "", retry));
    } else if has("manage.py") {
        let service = first(&["python", "django", "api", "backend", "app", "web"]);
        let command = if has("uv.lock") && service.is_none() { "uv run python manage.py migrate" } else if service.is_some() || p.windows { "python manage.py migrate" } else { "python3 manage.py migrate" };
        after.push(run(migrate, command.into(), service, "", retry));
    }

    let mut out = before;
    if p.docker {
        out.push(Step { name: ts!("Subir os containers", "Start the containers").into(), os: Os::Any, what: What::Containers });
    }
    out.extend(after);

    let mut port = None;
    if p.docker {
        const WEB: [u16; 9] = [80, 443, 3000, 8000, 8080, 5173, 4200, 5000, 9000];
        port = WEB.iter().find_map(|w| p.ports.iter().find(|(_, _, inside)| inside == w)).map(|(_, out, _)| *out);
    } else if let Some(l) = crate::work_try::launches(p.root, None, Vec::new()).into_iter().next() {
        let package = read("package.json");
        port = if l.command.contains("artisan serve") { Some(8000) } else if package.contains("\"next\"") || package.contains("\"nuxt\"") || package.contains("\"react-scripts\"") { Some(3000) } else if package.contains("\"@angular/cli\"") { Some(4200) } else if package.contains("\"vite\"") { Some(5173) } else { None };
        out.push(Step { name: ts!("Deixar o projeto no ar", "Keep the project running").into(), os: Os::Any, what: What::Keep { command: l.command, service: None } });
    }
    let url = p.checks.iter().find(|u| local_url(u).is_some()).cloned().or_else(|| port.map(|p| if p == 80 { "http://localhost".into() } else { format!("http://localhost:{p}") }));
    if let Some(url) = url {
        out.push(Step { name: ts!("Esperar o projeto responder", "Wait for the project to respond").into(), os: Os::Any, what: What::Wait { url, status: 0, seconds: 120 } });
    }
    out.truncate(MAX_STEPS);
    out
}
