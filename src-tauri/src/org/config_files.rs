//! Configurações da equipe: o que pode entrar em um pacote e o formato dele antes de encriptar.
//!
//! Vale qualquer arquivo de configuração dentro da pasta do projeto, não só o `.env`. O pacote é conferido
//! ao sair e de novo ao chegar: o banco guarda bytes encriptados e não tem como recusar nada.

use super::envmodel;
use crate::agent_skills::pack;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_FILES: usize = 50;
pub const MAX_FILE: usize = 1024 * 1024;
pub const MAX_TOTAL: usize = 4 * 1024 * 1024;
const MAX_PERSONAL: usize = 200;
/// A lista de arquivos, antes do conteúdo deles.
const MAX_MANIFEST: usize = 128 * 1024;
const MAGIC: &[u8; 4] = b"SDC1";

/// O lugar de um valor que cada pessoa preenche no próprio computador: `{{sheepdesk:NOME}}`.
pub const MARK: &str = "{{sheepdesk:";

#[derive(Clone, PartialEq)]
pub struct File {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// O conteúdo é segredo: nem num `{:?}` de erro ele aparece.
impl std::fmt::Debug for File {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} ({} bytes)", self.path, self.bytes.len())
    }
}

/// Um valor pessoal: o nome usado nos marcadores e onde consegui-lo. Nunca o valor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Personal {
    pub name: String,
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub files: Vec<File>,
    pub personal: Vec<Personal>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: String,
    size: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    files: Vec<Entry>,
    personal: Vec<Personal>,
}

fn last(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase()
}

/// O login e as chaves de cada pessoa: não são configuração do projeto.
fn personal_login(path: &str) -> bool {
    let name = last(path);
    ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].iter().any(|k| name.starts_with(k))
        || [".git-credentials", ".netrc", "_netrc"].contains(&name.as_str())
        || path.split('/').any(|p| [".ssh", ".gnupg"].contains(&p.to_ascii_lowercase().as_str()))
}

/// Por que este caminho não pode ser compartilhado. Não olha o disco: links simbólicos e o que o Git já
/// acompanha são conferidos na hora de ler e de gravar.
pub fn refused(path: &str) -> Option<String> {
    if personal_login(path) {
        Some(tr!("`{}` guarda um acesso pessoal. Cada pessoa usa o seu.", "`{}` holds personal access. Each person uses their own.", pack::visible(path).0))
    } else if !pack::portable(path) {
        Some(tr!("`{}` não pode ser compartilhado: o caminho precisa ficar na pasta do projeto, fora do .git, e servir em Linux e Windows.", "`{}` cannot be shared: the path must be inside the project folder, outside .git, and work on Linux and Windows.", pack::visible(path).0))
    } else {
        None
    }
}

pub fn is_env(path: &str) -> bool {
    let name = last(path);
    name == ".env" || name.starts_with(".env.") || name.ends_with(".env")
}

/// Variáveis que fazem outro programa carregar ou executar algo.
fn risky_variable(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    n.starts_with("DYLD_")
        || n.starts_with("NPM_CONFIG_")
        || n.starts_with("GIT_CONFIG")
        || [
            "NODE_OPTIONS", "LD_PRELOAD", "LD_LIBRARY_PATH", "LD_AUDIT", "PATH", "BASH_ENV", "ENV", "PROMPT_COMMAND", "PYTHONSTARTUP", "PYTHONPATH", "PYTHONHOME", "PERL5OPT", "PERL5LIB", "RUBYOPT",
            "RUBYLIB", "JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS", "MAVEN_OPTS", "GRADLE_OPTS", "PHP_INI_SCAN_DIR", "PHPRC", "DOTNET_STARTUP_HOOKS", "COMPOSE_FILE", "COMPOSE_ENV_FILES", "DOCKER_HOST",
            "GIT_SSH", "GIT_SSH_COMMAND", "GIT_EXTERNAL_DIFF", "GIT_ASKPASS", "EDITOR", "VISUAL", "PAGER", "BROWSER", "SHELL",
        ]
        .contains(&n.as_str())
}

/// Este arquivo pode fazer o computador executar algo? Diz o motivo: `variable:NOME`, `tool` (configura uma
/// ferramenta que executa comandos) ou `code`. Vazio não é garantia. Na dúvida, avisa.
pub fn runs(file: &File) -> Vec<String> {
    let (path, name) = (file.path.to_ascii_lowercase(), last(&file.path));
    if is_env(&file.path) && !file.bytes.starts_with(b"#!") {
        let names: BTreeSet<String> = crate::envfile::parse_pairs(&String::from_utf8_lossy(&file.bytes)).into_iter().map(|(n, _)| n).filter(|n| risky_variable(n)).collect();
        return names.into_iter().map(|n| format!("variable:{n}")).collect();
    }
    let folders: Vec<&str> = path.split('/').rev().skip(1).collect();
    let yaml = name.ends_with(".yml") || name.ends_with(".yaml");
    let tool = [".vscode", ".idea", ".devcontainer", ".github", ".gitlab", ".husky", ".claude", ".cursor", ".codex", ".gemini", ".cargo", ".yarn", ".mvn", ".config"].iter().any(|f| folders.contains(f))
        || yaml && ["compose", "docker-compose", ".gitlab-ci", ".pre-commit-config", "lefthook", ".lefthook", "taskfile", ".yarnrc", "pnpm-workspace", "azure-pipelines", "bitbucket-pipelines"].iter().any(|n| name.starts_with(n))
        || ["mise.toml", ".mise.toml", "pyproject.toml", "cargo.toml", "netlify.toml", "deno.json", "deno.jsonc", "nx.json", "project.json", "launchsettings.json", "launch.json", "tasks.json", "devcontainer.json", "nodemon.json", "pom.xml", "build.xml"].contains(&name.as_str())
        || [".npmrc", ".yarnrc", ".envrc", ".gitconfig", ".gitmodules", ".tool-versions"].contains(&name.as_str());
    // Certificados e cofres de chave de teste são dados.
    let data = ["pem", "crt", "cer", "der", "key", "p12", "pfx", "jks", "keystore"].iter().any(|e| name.ends_with(&format!(".{e}"))) && !file.bytes.starts_with(b"#!");
    if tool {
        vec!["tool".into()]
    } else if !data && pack::runs_code(&file.path, &file.bytes) {
        vec!["code".into()]
    } else {
        vec![]
    }
}

/// Os nomes dos marcadores de um texto. Marcador incompleto ou com nome inválido é erro: gravado como está,
/// viraria um valor errado no arquivo.
pub fn marks(text: &str) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    for rest in text.split(MARK).skip(1) {
        let name = rest.split_once("}}").map(|(n, _)| n).filter(|n| envmodel::safe_name(n));
        out.insert(name.ok_or_else(|| ts!("Há um marcador {{sheepdesk:...}} incompleto ou com nome inválido. Use letras, números e _.", "There is an incomplete {{sheepdesk:...}} marker or one with an invalid name. Use letters, numbers and _."))?.to_string());
    }
    Ok(out)
}

impl Package {
    /// Tudo o que pode ser conferido sem o disco. Vale para quem publica e para quem recebe.
    pub fn check(&self) -> Result<(), String> {
        if self.files.is_empty() {
            return Err(ts!("Escolha pelo menos um arquivo.", "Choose at least one file.").into());
        }
        let total: usize = self.files.iter().map(|f| f.bytes.len()).sum();
        if self.files.len() > MAX_FILES || total > MAX_TOTAL || self.files.iter().any(|f| f.bytes.len() > MAX_FILE) {
            return Err(ts!("O limite é de 50 arquivos, 1 MB cada e 4 MB ao todo.", "The limit is 50 files, 1 MB each and 4 MB in total.").into());
        }
        // No Windows, `A.json` e `a.json` são o mesmo arquivo, e um arquivo não pode ser também uma pasta.
        let mut paths = BTreeSet::new();
        for f in &self.files {
            if let Some(why) = refused(&f.path) {
                return Err(why);
            }
            if !paths.insert(f.path.to_ascii_lowercase()) {
                return Err(tr!("`{}` aparece duas vezes.", "`{}` appears twice.", f.path));
            }
        }
        for p in &paths {
            if p.match_indices('/').any(|(i, _)| paths.contains(&p[..i])) {
                return Err(tr!("`{p}` usa como pasta o nome de outro arquivo.", "`{p}` uses another file's name as a folder."));
            }
        }
        let mut names = BTreeSet::new();
        for p in &self.personal {
            if !envmodel::safe_name(&p.name) || !names.insert(p.name.clone()) || self.personal.len() > MAX_PERSONAL {
                return Err(ts!("A lista de valores pessoais tem um nome inválido ou repetido.", "The list of personal values has an invalid or repeated name.").into());
            }
            if p.note.chars().count() > 200 || p.note.chars().any(char::is_control) {
                return Err(tr!("A descrição de {} é longa demais ou tem quebra de linha.", "The description of {} is too long or has a line break.", p.name));
            }
        }
        let mut used = BTreeSet::new();
        for f in &self.files {
            // Binário vai inteiro: não há onde pôr marcador.
            if let Ok(text) = std::str::from_utf8(&f.bytes) {
                used.extend(marks(text).map_err(|e| format!("{}: {e}", f.path))?);
            }
        }
        if used != names {
            return Err(ts!("Os marcadores dos arquivos e a lista de valores pessoais não são os mesmos.", "The markers in the files and the list of personal values are not the same.").into());
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        self.check()?;
        let manifest = Manifest { files: self.files.iter().map(|f| Entry { path: f.path.clone(), size: f.bytes.len() }).collect(), personal: self.personal.clone() };
        let head = serde_json::to_vec(&manifest).map_err(|e| e.to_string())?;
        if head.len() > MAX_MANIFEST {
            return Err(ts!("As descrições somadas são longas demais.", "The descriptions are too long in total.").into());
        }
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&(head.len() as u32).to_be_bytes());
        out.extend_from_slice(&head);
        self.files.iter().for_each(|f| out.extend_from_slice(&f.bytes));
        Ok(out)
    }

    /// Lê um pacote já desencriptado. Sobra, falta ou campo desconhecido recusa o pacote inteiro.
    pub fn decode(bytes: &[u8]) -> Result<Package, String> {
        let bad = || String::from(ts!("O pacote de configurações está em um formato que este app não conhece. Atualize o SheepDesk ou peça uma nova publicação.", "The settings package is in a format this app does not know. Update SheepDesk or ask for a new version to be published."));
        let rest = bytes.strip_prefix(MAGIC).ok_or_else(bad)?;
        let (size, rest) = rest.split_at_checked(4).ok_or_else(bad)?;
        let size = u32::from_be_bytes(size.try_into().map_err(|_| bad())?) as usize;
        let (head, mut rest) = rest.split_at_checked(size).filter(|_| size <= MAX_MANIFEST).ok_or_else(bad)?;
        let manifest: Manifest = serde_json::from_slice(head).map_err(|_| bad())?;
        let mut files = Vec::new();
        for e in manifest.files {
            let (mine, others) = rest.split_at_checked(e.size).ok_or_else(bad)?;
            files.push(File { path: e.path, bytes: mine.to_vec() });
            rest = others;
        }
        if !rest.is_empty() {
            return Err(bad());
        }
        let package = Package { files, personal: manifest.personal };
        package.check()?;
        Ok(package)
    }
}

#[cfg(test)]
#[path = "config_files_tests.rs"]
pub(super) mod tests;
