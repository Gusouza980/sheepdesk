//! Configurações da equipe: o que sai da pasta de quem publica e o que entra na de quem recebe.
//!
//! - Nada aqui fala com a rede nem executa o que leu.
//! - Um caminho só vale depois de conferido no disco: sem links simbólicos, e nunca um arquivo que o Git
//!   acompanha.
//! - A gravação é presa à prévia: se algo mudou entre uma e outra, nada é gravado.

use super::config_files::{self as pack_files, File, Package, Personal};
use super::envmodel;
use super::work::{token, STALE};
use crate::agent_skills::pack;
use crate::envfile;
use crate::runner::{Location, Runner};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const SKIP: [&str; 13] = ["node_modules", "vendor", "target", "dist", "build", "storage", "coverage", "venv", ".venv", ".next", ".nuxt", ".cache", ".gradle"];
const MAX_VALUE: usize = 8000;

pub(super) fn hex(bytes: &[u8]) -> String {
    super::config_seal::hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

// Disco -------------------------------------------------------------------------------------------

/// O lugar de um arquivo dentro da pasta, sem passar por link nenhum.
fn locate(root: &Path, path: &str) -> Result<PathBuf, String> {
    if let Some(why) = pack_files::refused(path) {
        return Err(why);
    }
    let parts: Vec<&str> = path.split('/').collect();
    let mut full = root.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        full.push(part);
        let Ok(meta) = full.symlink_metadata() else { continue };
        let last = i + 1 == parts.len();
        if meta.file_type().is_symlink() {
            return Err(tr!("`{path}` passa por um link simbólico, então não é lido nem gravado.", "`{path}` goes through a symbolic link, so it is neither read nor written."));
        }
        if if last { !meta.is_file() } else { !meta.is_dir() } {
            return Err(tr!("`{path}` não é um arquivo comum nesta pasta.", "`{path}` is not a regular file in this folder."));
        }
    }
    Ok(full)
}

/// Não segue um link trocado entre a conferência e a abertura.
fn no_links(options: &mut std::fs::OpenOptions) -> &mut std::fs::OpenOptions {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options
}

fn read(root: &Path, path: &str) -> Result<Option<Vec<u8>>, String> {
    let full = locate(root, path)?;
    if full.symlink_metadata().is_err() {
        return Ok(None);
    }
    let failed = |e: std::io::Error| tr!("Não foi possível ler `{path}`: {e}", "Could not read `{path}`: {e}");
    let file = no_links(std::fs::OpenOptions::new().read(true)).open(&full).map_err(failed)?;
    let mut bytes = Vec::new();
    file.take(pack_files::MAX_FILE as u64 + 1).read_to_end(&mut bytes).map_err(failed)?;
    if bytes.len() > pack_files::MAX_FILE {
        return Err(tr!("`{path}` passa de 1 MB.", "`{path}` is over 1 MB."));
    }
    Ok(Some(bytes))
}

/// Cria (com as pastas que faltam) ou troca o conteúdo, sem mudar as permissões de um que já existe.
fn put(root: &Path, path: &str, bytes: &[u8], exists: bool) -> Result<(), String> {
    let failed = |e: std::io::Error| tr!("Não foi possível gravar `{path}`: {e}", "Could not save `{path}`: {e}");
    let mut folder = root.to_path_buf();
    for part in path.split('/').rev().skip(1).collect::<Vec<_>>().into_iter().rev() {
        folder.push(part);
        if folder.symlink_metadata().is_err() {
            std::fs::create_dir(&folder).map_err(failed)?;
        }
    }
    let full = locate(root, path)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    if exists { options.truncate(true) } else { options.create_new(true) };
    no_links(&mut options).open(full).and_then(|mut f| f.write_all(bytes)).map_err(failed)
}

// Git -----------------------------------------------------------------------------------------------

/// O que o Git faria com cada arquivo: `ignored`, `exposed`, `tracked` ou `no_git`. Um Git que não
/// responde é erro: sem ele, não dá para saber o que já faz parte do repositório.
fn git_states(location: &Location, paths: &[&str]) -> Result<BTreeMap<String, &'static str>, String> {
    let all = |state: &'static str| paths.iter().map(|p| (p.to_string(), state)).collect();
    let repo = crate::git::locate(location)?;
    let dir = repo.dir().to_string();
    let git = |args: &[&str]| repo.runner().run(Some(&dir), "git", args);
    if let Err(e) = git(&["rev-parse", "--is-inside-work-tree"]) {
        return if Path::new(&location.host_dir).join(".git").exists() { Err(e) } else { Ok(all("no_git")) };
    }
    let mut out: BTreeMap<String, &'static str> = all("exposed");
    for some in paths.chunks(50) {
        // Sem diferenciar maiúsculas: no Windows seria o mesmo arquivo.
        let specs: Vec<String> = some.iter().map(|p| format!(":(icase){p}")).collect();
        let args: Vec<&str> = ["ls-files", "-z", "--"].into_iter().chain(specs.iter().map(String::as_str)).collect();
        let tracked: BTreeSet<String> = git(&args)?.split('\0').map(str::to_ascii_lowercase).collect();
        // Sai com 1 quando nenhum é ignorado.
        let args: Vec<&str> = ["check-ignore", "--"].into_iter().chain(some.iter().copied()).collect();
        let ignored = git(&args).unwrap_or_default();
        let ignored: BTreeSet<&str> = ignored.lines().map(|l| l.trim_matches('"')).collect();
        for p in some {
            let low = p.to_ascii_lowercase();
            // Um arquivo do repositório no lugar de uma pasta (um submódulo, por exemplo) também conta.
            if tracked.iter().any(|t| *t == low || !t.is_empty() && low.starts_with(&format!("{t}/"))) {
                out.insert(p.to_string(), "tracked");
            } else if ignored.contains(p) {
                out.insert(p.to_string(), "ignored");
            }
        }
    }
    Ok(out)
}

/// Faz o Git ignorar estes arquivos só nesta máquina, em `.git/info/exclude`.
fn exclude(location: &Location, paths: &[&str]) -> Result<(), String> {
    let repo = crate::git::locate(location)?;
    let dir = repo.dir().to_string();
    let git = |args: &[&str]| repo.runner().run(Some(&dir), "git", args).map(|t| t.trim_end_matches(['\r', '\n']).to_string());
    let (prefix, file) = (git(&["rev-parse", "--show-prefix"])?, git(&["rev-parse", "--git-path", "info/exclude"])?);
    let escaped: String = prefix.chars().flat_map(|c| "\\*?[".contains(c).then_some('\\').into_iter().chain([c])).collect();
    let text = paths.iter().fold(String::from("\n# SheepDesk\n"), |all, p| format!("{all}/{escaped}{p}\n"));
    if let Runner::Native = repo.runner() {
        let file = Path::new(&dir).join(file);
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        return std::fs::OpenOptions::new().append(true).create(true).open(file).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| e.to_string());
    }
    let folder = file.rsplit_once('/').map_or(".", |(f, _)| f);
    repo.runner().run(Some(&dir), "mkdir", &["-p", folder])?;
    repo.runner().run_with_input(Some(&dir), "tee", &["-a", &file], Some(&text)).map(|_| ())
}

// O formato de cada arquivo ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Env,
    Text,
    Binary,
}

fn kind(path: &str, bytes: &[u8]) -> Kind {
    match std::str::from_utf8(bytes) {
        Ok(t) if !t.contains('\0') => if pack_files::is_env(path) { Kind::Env } else { Kind::Text },
        _ => Kind::Binary,
    }
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap_or("")
}

/// Um trecho de `.env`: uma variável, com todas as linhas do valor dela, ou uma linha qualquer.
#[derive(Debug, PartialEq)]
struct Span<'a> {
    name: Option<&'a str>,
    /// Com a quebra de linha do fim.
    raw: &'a str,
}

/// Posição logo depois das aspas que fecham, se fecham neste texto.
fn closes(text: &str, quote: char) -> bool {
    let mut escaped = false;
    text.chars().any(|c| {
        let end = c == quote && !escaped;
        escaped = c == '\\' && !escaped && quote == '"';
        end
    })
}

fn after_equals(raw: &str) -> &str {
    raw.split_once('=').map_or("", |(_, v)| v)
}

/// Um valor entre aspas pode ocupar várias linhas (uma chave privada, por exemplo). Elas andam juntas: senão,
/// marcar a variável como pessoal deixaria o resto do valor sair.
fn spans(text: &str) -> Vec<Span<'_>> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let starts: Vec<usize> = lines.iter().scan(0, |at, l| { let s = *at; *at += l.len(); Some(s) }).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_start_matches('\u{feff}').trim();
        let name = Some(line).filter(|l| !l.starts_with('#')).and_then(|l| {
            let l = l.strip_prefix("export ").or_else(|| l.strip_prefix("export\t")).unwrap_or(l);
            let key = l.split_once('=')?.0.trim();
            (!key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')).then_some(key)
        });
        let mut end = i;
        if name.is_some() {
            let value = after_equals(line).trim_start();
            if let Some(quote) = value.chars().next().filter(|c| "\"'`".contains(*c)) {
                if !closes(&value[1..], quote) {
                    end = (i + 1..lines.len()).find(|n| closes(lines[*n], quote)).unwrap_or(i);
                }
            }
        }
        out.push(Span { name, raw: &text[starts[i]..starts[end] + lines[end].len()] });
        i = end + 1;
    }
    out
}

fn value_of(raw: &str) -> String {
    after_equals(raw).trim().replace("\r\n", "\n")
}

fn mark(name: &str) -> String {
    format!("{}{name}}}}}", pack_files::MARK)
}

/// O marcador é o valor inteiro?
fn whole(value: &str) -> Option<&str> {
    value.strip_prefix(pack_files::MARK)?.strip_suffix("}}").filter(|n| envmodel::safe_name(n))
}

/// Um trecho com o nome de cada marcador e o texto entre eles: `a {{X}} b` vira ["a ", " b"] e ["X"].
fn pieces(line: &str) -> (Vec<&str>, Vec<&str>) {
    let mut parts = line.split(pack_files::MARK);
    let (mut literals, mut names) = (vec![parts.next().unwrap_or("")], Vec::new());
    for rest in parts {
        let (name, after) = rest.split_once("}}").unwrap_or((rest, ""));
        names.push(name);
        literals.push(after);
    }
    (literals, names)
}

fn json(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".json")
}

/// O valor do jeito que o arquivo o escreve, e de volta.
fn inside(path: &str, value: &str) -> String {
    if json(path) { serde_json::to_string(value).map(|t| t[1..t.len() - 1].to_string()).unwrap_or_default() } else { value.into() }
}

fn outside(path: &str, value: &str) -> Option<String> {
    if json(path) { serde_json::from_str(&format!("\"{value}\"")).ok() } else { Some(value.into()) }
}

/// Os valores pessoais que já estão no arquivo desta máquina, achados pelo texto em volta de cada marcador.
/// Um lugar que não dá para reconhecer com certeza fica de fora.
fn recover(path: &str, template: &str, mine: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut unsure = BTreeSet::new();
    for line in template.lines().filter(|l| l.contains(pack_files::MARK)) {
        let (literals, names) = pieces(line);
        let known = |t: &str| t.chars().any(char::is_alphanumeric);
        let found: Vec<Vec<&str>> = if literals.iter().any(|l| known(l)) { mine.lines().filter_map(|l| fit(&literals, l)).collect() } else { vec![] };
        for (i, name) in names.iter().enumerate() {
            match found.as_slice() {
                [one] if !one[i].contains(pack_files::MARK) => {
                    let value = outside(path, one[i]).filter(|v| !v.is_empty());
                    let Some(value) = value else { unsure.insert(name.to_string()); continue };
                    if out.insert(name.to_string(), value.clone()).is_some_and(|old| old != value) {
                        unsure.insert(name.to_string());
                    }
                }
                _ => { unsure.insert(name.to_string()); }
            }
        }
    }
    out.retain(|n, _| !unsure.contains(n));
    out
}

/// O que ocupa o lugar dos marcadores, se a linha tem o mesmo texto em volta deles.
fn fit<'a>(literals: &[&str], line: &'a str) -> Option<Vec<&'a str>> {
    let mut rest = line.strip_prefix(literals[0])?;
    let mut out = Vec::new();
    for (i, literal) in literals.iter().enumerate().skip(1) {
        let at = if i + 1 == literals.len() { rest.len().checked_sub(literal.len()).filter(|_| rest.ends_with(literal))? } else { rest.find(literal)? };
        out.push(&rest[..at]);
        rest = &rest[at + literal.len()..];
    }
    Some(out)
}

type Values = BTreeMap<String, String>;

/// Troca os marcadores. O segundo valor são os que ficaram sem valor.
fn fill(path: &str, template: &str, values: &Values) -> (String, BTreeSet<String>) {
    let (literals, names) = pieces(template);
    let (mut out, mut missing) = (literals[0].to_string(), BTreeSet::new());
    for (name, after) in names.iter().zip(&literals[1..]) {
        match values.get(*name) {
            Some(v) => out.push_str(&inside(path, v)),
            None => {
                missing.insert(name.to_string());
                out.push_str(&mark(name));
            }
        }
        out.push_str(after);
    }
    (out, missing)
}

/// Um trecho de `.env` pronto para gravar. Marcador sem valor no lugar do valor inteiro vira variável vazia,
/// que é como um `.env` diz "falta preencher"; no meio de um valor, impede gravar.
fn fill_env(raw: &str, values: &Values) -> (String, BTreeSet<String>) {
    let value = value_of(raw);
    let Some(name) = whole(&value) else { return fill(".env", raw, values) };
    let end = &raw[raw.trim_end_matches(['\r', '\n']).len()..];
    let key = raw.split_once('=').map_or("", |(k, _)| k);
    let value = values.get(name).map(|v| envmodel::quoted(v)).unwrap_or_default();
    (format!("{key}={value}{end}"), BTreeSet::new())
}

// Publicar --------------------------------------------------------------------------------------------

#[derive(Debug, PartialEq, Serialize)]
pub struct Candidate {
    pub path: String,
    pub size: u64,
    pub git: &'static str,
}

fn looks_config(path: &str) -> bool {
    let low = path.to_ascii_lowercase();
    let name = low.rsplit('/').next().unwrap_or("");
    let ends = |all: &[&str]| all.iter().any(|e| name.ends_with(e));
    let data = ends(&[".json", ".jsonc", ".yml", ".yaml", ".toml", ".ini", ".cfg", ".conf", ".config", ".properties", ".xml", ".pem", ".crt", ".cer", ".key", ".p12", ".pfx", ".jks", ".keystore", ".local"]);
    let code = ends(&[".php", ".js", ".cjs", ".mjs", ".ts", ".py", ".rb"]) && ["config", "local", "settings"].iter().any(|w| low.contains(w));
    let dot = [".npmrc", ".yarnrc", ".envrc", ".tool-versions"].contains(&name);
    !ends(&["-lock.json", ".tsbuildinfo", ".log"]) && (pack_files::is_env(path) || data || code || dot)
}

/// Arquivos desta pasta com cara de configuração e que não estão no repositório. É só uma sugestão.
pub fn candidates(location: &Location) -> Result<Vec<Candidate>, String> {
    let root = Path::new(&location.host_dir);
    let mut found: BTreeSet<String> = envfile::scan(root).into_iter().filter(|f| f.exists).map(|f| f.path).collect();
    let repo = crate::git::locate(location)?;
    for args in [&["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--directory"][..], &["ls-files", "-z", "--others", "--exclude-standard"]] {
        let listed = repo.runner().run(Some(repo.dir()), "git", args).unwrap_or_default();
        for path in listed.split('\0').filter(|p| !p.is_empty() && !p.split('/').any(|part| SKIP.contains(&part))) {
            // Uma pasta inteira ignorada vem só com o nome: olha o primeiro nível dela.
            match path.strip_suffix('/') {
                Some(folder) => found.extend(std::fs::read_dir(root.join(folder)).into_iter().flatten().flatten().take(200).filter_map(|e| Some(format!("{folder}/{}", e.file_name().to_str()?)))),
                None => { found.insert(path.into()); }
            }
        }
    }
    let kept: Vec<(String, u64)> = found
        .into_iter()
        .filter(|p| looks_config(p))
        .filter_map(|p| {
            let size = locate(root, &p).ok()?.symlink_metadata().ok()?.len();
            (size <= pack_files::MAX_FILE as u64).then_some((p, size))
        })
        .take(200)
        .collect();
    let git = git_states(location, &kept.iter().map(|k| k.0.as_str()).collect::<Vec<_>>())?;
    Ok(kept.into_iter().map(|(path, size)| Candidate { git: git[&path], path, size }).filter(|c| c.git != "tracked").collect())
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Variable {
    pub name: String,
    pub value: String,
    /// Era pessoal na última versão.
    pub personal: bool,
    pub note: String,
}

/// Um arquivo da pasta de quem publica, pronto para dizer o que nele é pessoal.
#[derive(Debug, PartialEq, Serialize)]
pub struct Source {
    pub path: String,
    pub kind: Kind,
    pub size: usize,
    pub git: &'static str,
    pub runs: Vec<String>,
    pub vars: Vec<Variable>,
    /// Já com os marcadores da última versão, quando dá para reconhecer o lugar deles.
    pub text: Option<String>,
    /// Como está no disco, para recomeçar as marcas.
    pub raw: Option<String>,
    pub personal: Vec<Personal>,
    /// Eram pessoais neste arquivo e o lugar não foi reconhecido.
    pub lost: Vec<String>,
}

fn must_read(location: &Location, path: &str) -> Result<(Vec<u8>, &'static str), String> {
    let bytes = read(Path::new(&location.host_dir), path)?.ok_or_else(|| tr!("`{path}` não existe na sua pasta.", "`{path}` does not exist in your folder."))?;
    let git = git_states(location, &[path])?[path];
    if git == "tracked" {
        return Err(tr!("`{path}` já faz parte do repositório: quem clonar o projeto o recebe pelo Git.", "`{path}` is already part of the repository: whoever clones the project gets it from Git."));
    }
    Ok((bytes, git))
}

pub fn source(location: &Location, path: &str, last: Option<&Package>) -> Result<Source, String> {
    let (bytes, git) = must_read(location, path)?;
    let kind = kind(path, &bytes);
    let old = last.and_then(|p| p.files.iter().find(|f| f.path == path)).filter(|f| std::str::from_utf8(&f.bytes).is_ok()).map(|f| text(&f.bytes));
    let note = |name: &str| last.and_then(|p| p.personal.iter().find(|x| x.name == name)).map(|p| p.note.clone()).unwrap_or_default();
    let mut out = Source { path: path.into(), kind, size: bytes.len(), git, runs: pack_files::runs(&File { path: path.into(), bytes: bytes.clone() }), vars: vec![], text: None, raw: None, personal: vec![], lost: vec![] };
    match kind {
        Kind::Env => {
            let before: BTreeMap<&str, String> = old.map(spans).unwrap_or_default().into_iter().filter_map(|s| Some((s.name?, value_of(s.raw)))).collect();
            for s in spans(text(&bytes)) {
                let Some(name) = s.name else { continue };
                let marked = before.get(name).and_then(|v| whole(v));
                let var = Variable { name: name.into(), value: value_of(s.raw), personal: marked.is_some(), note: marked.map(note).unwrap_or_default() };
                // Repetida: vale a última, como quem lê o arquivo faz.
                match out.vars.iter_mut().find(|v| v.name == name) {
                    Some(v) => *v = var,
                    None => out.vars.push(var),
                }
            }
        }
        Kind::Text => {
            let mine = text(&bytes).replace("\r\n", "\n");
            out.raw = Some(mine.clone());
            let template = old.unwrap_or("").replace("\r\n", "\n");
            let known = recover(path, &template, &mine);
            let mut lines: Vec<String> = mine.split('\n').map(str::to_string).collect();
            for line in template.lines().filter(|l| l.contains(pack_files::MARK)) {
                let (literals, names) = pieces(line);
                if names.iter().all(|n| known.contains_key(*n)) {
                    if let Some(at) = lines.iter().position(|l| fit(&literals, l).is_some()) {
                        lines[at] = line.into();
                    }
                }
            }
            let mine = lines.join("\n");
            let now = pack_files::marks(&mine).unwrap_or_default();
            out.lost = pack_files::marks(&template).unwrap_or_default().into_iter().filter(|n| !now.contains(n)).collect();
            out.personal = now.into_iter().map(|name| Personal { note: note(&name), name }).collect();
            out.text = Some(mine);
        }
        Kind::Binary => {}
    }
    Ok(out)
}

/// O que a pessoa decidiu sobre um arquivo.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selected {
    pub path: String,
    /// O texto com os marcadores. Só para arquivo de texto que não é `.env`; sem ele, vai como está no disco.
    #[serde(default)]
    pub text: Option<String>,
    /// Em `.env`, as variáveis pessoais; no resto, a descrição de cada marcador.
    #[serde(default)]
    pub personal: Vec<Personal>,
}

/// Algo para quem publica olhar antes de confirmar.
#[derive(Debug, PartialEq, Serialize)]
pub struct Notice {
    /// `lost`: era pessoal na última versão e agora vai para a equipe. `repeats`: o valor marcado como
    /// pessoal também aparece neste arquivo.
    pub kind: &'static str,
    pub name: String,
    pub path: String,
}

pub struct Built {
    pub package: Package,
    pub notices: Vec<Notice>,
    pub git: BTreeMap<String, &'static str>,
}

/// O nome do marcador de uma variável. Uma variável com ponto (`spring.senha`) também precisa de um.
fn marker_name(variable: &str) -> String {
    let name: String = variable.chars().map(|c| if c == '.' { '_' } else { c }).collect();
    if envmodel::safe_name(&name) { name } else { format!("VALOR_{}", &token(&[variable])[..6].to_ascii_uppercase()) }
}

/// Lê os arquivos de novo e monta exatamente o que sairia.
pub fn build(location: &Location, selected: &[Selected], last: Option<&Package>) -> Result<Built, String> {
    let mut package = Package::default();
    let mut git = BTreeMap::new();
    // Nome do marcador, valor nesta máquina.
    let mut private: BTreeMap<String, String> = BTreeMap::new();
    let mut lost = Vec::new();
    let add = |package: &mut Package, name: &str, note: &str| {
        let note = note.trim().to_string();
        match package.personal.iter_mut().find(|p| p.name == name) {
            Some(p) if p.note.is_empty() => p.note = note,
            Some(_) => {}
            None => package.personal.push(Personal { name: name.into(), note }),
        }
    };
    for s in selected {
        let (bytes, state) = must_read(location, &s.path)?;
        git.insert(s.path.clone(), state);
        let sent = match kind(&s.path, &bytes) {
            Kind::Env => {
                let mut out = String::new();
                let mut names: BTreeMap<&str, String> = BTreeMap::new();
                for span in spans(text(&bytes)) {
                    let Some((name, chosen)) = span.name.and_then(|n| Some((n, s.personal.iter().find(|p| p.name == n)?))) else {
                        out.push_str(span.raw);
                        continue;
                    };
                    let value = envmodel::unquote(&value_of(span.raw));
                    // A mesma variável em outro arquivo, com outro valor, é outra pergunta.
                    let marker = names.entry(name).or_insert_with(|| {
                        let base = marker_name(name);
                        (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}_{n}") }).find(|m| private.get(m).is_none_or(|v| *v == value)).unwrap_or(base)
                    }).clone();
                    let end = &span.raw[span.raw.trim_end_matches(['\r', '\n']).len()..];
                    out.push_str(&format!("{}={}{end}", span.raw.split_once('=').map_or("", |(k, _)| k), mark(&marker)));
                    add(&mut package, &marker, &chosen.note);
                    private.insert(marker, value);
                }
                if let Some(p) = s.personal.iter().find(|p| !names.contains_key(p.name.as_str())) {
                    return Err(tr!("{} não está mais em `{}`. Abra o arquivo de novo.", "{} is no longer in `{}`. Open the file again.", p.name, s.path));
                }
                out.into_bytes()
            }
            Kind::Text => {
                let windows = text(&bytes).contains("\r\n");
                let mine = text(&bytes).replace("\r\n", "\n");
                let edited = s.text.as_ref().map(|t| t.replace("\r\n", "\n")).filter(|t| *t != mine);
                let shown = edited.as_deref().unwrap_or(&mine);
                for name in pack_files::marks(shown).map_err(|e| format!("{}: {e}", s.path))? {
                    add(&mut package, &name, s.personal.iter().find(|p| p.name == name).map_or("", |p| &p.note));
                }
                private.extend(recover(&s.path, shown, &mine));
                match edited {
                    Some(t) if windows => t.replace('\n', "\r\n").into_bytes(),
                    Some(t) => t.into_bytes(),
                    None => bytes,
                }
            }
            Kind::Binary => bytes,
        };
        lost.extend(no_longer_personal(&s.path, &sent, last));
        package.files.push(File { path: s.path.clone(), bytes: sent });
    }
    package.check()?;
    let mut notices = lost;
    for (name, value) in private.iter().filter(|(_, v)| v.len() >= 6) {
        for f in package.files.iter().filter(|f| f.bytes.windows(value.len()).any(|w| w == value.as_bytes())) {
            notices.push(Notice { kind: "repeats", name: name.clone(), path: f.path.clone() });
        }
    }
    Ok(Built { package, notices, git })
}

fn no_longer_personal(path: &str, sent: &[u8], last: Option<&Package>) -> Vec<Notice> {
    let names = |bytes: &[u8]| std::str::from_utf8(bytes).ok().and_then(|t| pack_files::marks(t).ok()).unwrap_or_default();
    let (Some(old), now) = (last.and_then(|p| p.files.iter().find(|f| f.path == path)), names(sent)) else { return vec![] };
    names(&old.bytes).into_iter().filter(|n| !now.contains(n)).map(|name| Notice { kind: "lost", name, path: path.into() }).collect()
}

/// O que sai, arquivo por arquivo, comparado com a última versão.
#[derive(Debug, PartialEq, Serialize)]
pub struct Outgoing {
    pub path: String,
    pub kind: Kind,
    pub size: usize,
    pub sha256: String,
    pub git: &'static str,
    pub runs: Vec<String>,
    /// `new`, `changed` ou `same`.
    pub state: &'static str,
    pub text: Option<String>,
}

pub fn outgoing(built: &Built, last: Option<&Package>) -> Vec<Outgoing> {
    built.package.files.iter().map(|f| {
        let old = last.and_then(|p| p.files.iter().find(|o| o.path == f.path));
        let kind = kind(&f.path, &f.bytes);
        Outgoing {
            path: f.path.clone(),
            kind,
            size: f.bytes.len(),
            sha256: hex(&f.bytes),
            git: built.git.get(&f.path).copied().unwrap_or("no_git"),
            runs: pack_files::runs(f),
            state: match old { None => "new", Some(o) if o.bytes == f.bytes => "same", Some(_) => "changed" },
            text: (kind != Kind::Binary).then(|| pack::visible(text(&f.bytes)).0),
        }
    }).collect()
}

// Receber -----------------------------------------------------------------------------------------------

/// O que a pessoa escolheu para um arquivo.
#[derive(Clone, Debug, Deserialize)]
pub struct Choice {
    pub path: String,
    pub take: bool,
    /// Em `.env`: variáveis que já têm valor aqui e devem ficar com o da equipe.
    #[serde(default)]
    pub replace: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Line {
    pub name: String,
    /// `new`, `filled` (estava vazia), `same`, `differs` (fica a sua), `replaced`, `kept` (pessoal, já preenchida)
    /// ou `empty` (pessoal, sem valor ainda).
    pub state: &'static str,
    pub mine: String,
    pub team: String,
    /// O valor daqui ainda é o que a equipe usava na versão que esta máquina tinha: só a equipe mudou.
    pub behind: bool,
}

/// Um arquivo recebido, comparado com o desta máquina.
#[derive(Debug, PartialEq, Serialize)]
pub struct Incoming {
    pub path: String,
    pub kind: Kind,
    pub size: usize,
    pub sha256: String,
    pub git: &'static str,
    pub runs: Vec<String>,
    /// `new`, `same` ou `differs`.
    pub state: &'static str,
    /// O arquivo daqui ainda é o da versão que esta máquina tinha: só a equipe mudou.
    pub behind: bool,
    /// Não pode ser gravado, e por quê.
    pub problem: String,
    pub take: bool,
    /// O que será gravado (ou, sem valores pessoais, o que veio), com caracteres invisíveis à mostra.
    pub text: Option<String>,
    pub diff: Option<String>,
    /// Só em um `.env` que já existe.
    pub lines: Vec<Line>,
    /// Valores pessoais que este arquivo usa e esta máquina ainda não tem.
    pub needs: Vec<String>,
    /// Faltam, e sem eles este arquivo não é gravado.
    pub blocked: Vec<String>,
}

pub struct Ready {
    pub view: Incoming,
    before: Option<Vec<u8>>,
    after: Vec<u8>,
}

impl Ready {
    /// Escolhido, permitido, completo e diferente do que já está aqui.
    fn writes(&self) -> bool {
        self.view.take && self.view.problem.is_empty() && self.view.blocked.is_empty() && self.before.as_deref() != Some(&self.after)
    }
}

pub struct Plan {
    pub files: Vec<Ready>,
    pub token: String,
}

impl Plan {
    /// Nada do que a pessoa escolheu ficou de fora por falta de um valor.
    pub fn complete(&self) -> bool {
        self.files.iter().all(|f| !f.view.take || f.view.blocked.is_empty())
    }
}

fn check_values(package: &Package, values: &Values) -> Result<(), String> {
    for (name, value) in values {
        if !package.personal.iter().any(|p| p.name == *name) {
            return Err(tr!("{name} não faz parte destas configurações.", "{name} is not part of these settings."));
        }
        if value.chars().any(char::is_control) || value.len() > MAX_VALUE || value.contains(pack_files::MARK) {
            return Err(tr!("O valor de {name} tem quebra de linha ou é longo demais.", "The value of {name} has a line break or is too long."));
        }
    }
    Ok(())
}

/// O último valor que a equipe dá a cada variável. Fora: as pessoais e as vazias.
fn team_values(text: &str) -> BTreeMap<&str, String> {
    let mut out = BTreeMap::new();
    for s in spans(text) {
        let Some(name) = s.name else { continue };
        let value = value_of(s.raw);
        if envmodel::empty(&value) || s.raw.contains(pack_files::MARK) {
            out.remove(name);
        } else {
            out.insert(name, envmodel::unquote(&value));
        }
    }
    out
}

/// Completa um `.env` que já existe: o que tem valor fica, a menos que a pessoa peça para trocar. `replace`
/// vazio de escolha (`None`): sugere trocar só o que ela nunca mudou desde a versão `base`.
fn merge(mine: &str, team: &str, base: Option<&str>, values: &Values, replace: Option<&[String]>) -> (String, Vec<Line>, BTreeSet<String>, BTreeSet<String>) {
    let windows = mine.contains("\r\n");
    let mut parts: Vec<(Option<String>, String)> = spans(mine).into_iter().map(|s| (s.name.map(Into::into), s.raw.to_string())).collect();
    let (mut lines, mut needs, mut blocked) = (Vec::new(), BTreeSet::new(), BTreeSet::new());
    let base = base.map(team_values).unwrap_or_default();
    let mut last: BTreeMap<&str, &str> = BTreeMap::new();
    let mut order = Vec::new();
    for s in spans(team) {
        if let Some(name) = s.name {
            if last.insert(name, s.raw).is_none() {
                order.push(name);
            }
        }
    }
    for name in order {
        let raw = last[name];
        let marks = pack_files::marks(raw).unwrap_or_default();
        let at: Vec<usize> = parts.iter().enumerate().filter(|(_, p)| p.0.as_deref() == Some(name)).map(|(i, _)| i).collect();
        let current = at.last().map(|i| value_of(&parts[*i].1)).filter(|v| !envmodel::empty(v));
        let (filled, missing) = fill_env(raw, values);
        let team_value = value_of(&filled);
        let show = |v: &str| pack::visible(v).0;
        let mut line = Line { name: name.into(), state: "same", mine: current.as_deref().map(show).unwrap_or_default(), team: if marks.is_empty() { show(&team_value) } else { String::new() }, behind: false };
        if let Some(current) = &current {
            let personal = !marks.is_empty();
            let same = envmodel::unquote(current) == envmodel::unquote(&team_value);
            line.behind = !personal && !same && base.get(name).is_some_and(|b| *b == envmodel::unquote(current));
            let swap = !personal && !same && replace.map_or(line.behind, |all| all.iter().any(|r| r == name));
            line.state = if swap { "replaced" } else if personal { "kept" } else if same { "same" } else { "differs" };
            if !swap {
                lines.push(line);
                continue;
            }
        } else {
            needs.extend(marks.iter().cloned());
            blocked.extend(missing);
            line.state = if whole(&value_of(raw)).is_some() && envmodel::empty(&team_value) { "empty" } else if at.is_empty() { "new" } else { "filled" };
        }
        lines.push(line);
        let mut block = filled.trim_end_matches(['\r', '\n']).replace("\r\n", "\n");
        if windows {
            block = block.replace('\n', "\r\n");
        }
        let end = if windows { "\r\n" } else { "\n" };
        match at.last() {
            Some(i) => {
                parts[*i].1 = block + end;
                at.iter().rev().skip(1).for_each(|i| parts[*i].1.clear());
            }
            None => {
                if let Some((_, before)) = parts.last_mut().filter(|(_, p)| !p.is_empty() && !p.ends_with('\n')) {
                    before.push_str(end);
                }
                parts.push((Some(name.into()), block + end));
            }
        }
    }
    (parts.into_iter().map(|p| p.1).collect(), lines, needs, blocked)
}

/// Só a quebra de linha não é diferença.
fn plain(b: &[u8]) -> Vec<u8> {
    std::str::from_utf8(b).map(|t| t.replace("\r\n", "\n").into_bytes()).unwrap_or_else(|_| b.to_vec())
}

fn prepare(root: &Path, f: &File, base: Option<&File>, git: &'static str, typed: &Values, choice: Option<&Choice>) -> Ready {
    let kind = kind(&f.path, &f.bytes);
    let mut view = Incoming {
        path: f.path.clone(), kind, size: f.bytes.len(), sha256: hex(&f.bytes), git, runs: pack_files::runs(f), state: "new", behind: false, problem: String::new(), take: false,
        text: None, diff: None, lines: vec![], needs: vec![], blocked: vec![],
    };
    let before = read(root, &f.path).unwrap_or_else(|e| { view.problem = e; None });
    if git == "tracked" {
        view.problem = tr!("`{}` já faz parte do repositório. O SheepDesk não grava por cima.", "`{}` is already part of the repository. SheepDesk does not write over it.", f.path);
    }
    let mine = before.as_deref().and_then(|b| std::str::from_utf8(b).ok());
    let base = base.filter(|b| self::kind(&b.path, &b.bytes) == kind);
    let old = base.filter(|_| kind != Kind::Binary).map(|b| text(&b.bytes));
    let mut after = f.bytes.clone();
    match (kind, mine) {
        (Kind::Env, Some(mine)) => {
            let (text, lines, needs, blocked) = merge(mine, text(&f.bytes), old, typed, choice.map(|c| c.replace.as_slice()));
            view.needs = needs.into_iter().collect();
            view.blocked = blocked.into_iter().collect();
            view.lines = lines;
            after = text.into_bytes();
        }
        (Kind::Env, None) => {
            let mut out = String::new();
            let mut blocked = BTreeSet::new();
            for s in spans(text(&f.bytes)) {
                let (part, missing) = if s.name.is_some() { fill_env(s.raw, typed) } else { fill(&f.path, s.raw, typed) };
                out.push_str(&part);
                blocked.extend(missing);
            }
            view.needs = pack_files::marks(text(&f.bytes)).unwrap_or_default().into_iter().collect();
            view.blocked = blocked.into_iter().collect();
            after = out.into_bytes();
        }
        (Kind::Text, _) => {
            let template = text(&f.bytes);
            // O texto em volta pode ter mudado: o da versão anterior ainda acha o valor pessoal.
            let before = mine.zip(old).map(|(m, o)| recover(&f.path, o, m)).unwrap_or_default();
            view.behind = mine.zip(old).is_some_and(|(m, o)| {
                let (was, missing) = fill(&f.path, o, &before);
                missing.is_empty() && plain(was.as_bytes()) == plain(m.as_bytes())
            });
            let known: Values = before.into_iter().chain(mine.map(|m| recover(&f.path, template, m)).unwrap_or_default()).collect();
            view.needs = pack_files::marks(template).unwrap_or_default().into_iter().filter(|n| !known.contains_key(n)).collect();
            // O digitado agora vale mais que o que já estava no arquivo.
            let values: Values = known.into_iter().chain(typed.clone()).collect();
            let (out, missing) = fill(&f.path, template, &values);
            view.blocked = missing.into_iter().collect();
            after = out.into_bytes();
        }
        (Kind::Binary, _) => view.behind = before.is_some() && before.as_deref() == base.map(|b| b.bytes.as_slice()),
    }
    if let Some(b) = &before {
        view.state = if plain(b) == plain(&after) { "same" } else { "differs" };
        if view.state == "same" {
            after = b.clone();
        } else if kind != Kind::Binary {
            let (old, new) = (mine.unwrap_or(""), text(&after));
            view.diff = mine.map(|_| pack::diff(&pack::visible(old).0, &pack::visible(new).0));
        }
    }
    view.behind &= view.state == "differs";
    view.text = (kind != Kind::Binary).then(|| pack::visible(text(&after)).0);
    // Sem escolha ainda: vem marcado o que só acrescenta e o que a pessoa nunca mudou. O que troca algo dela
    // ou pode executar código, não.
    view.take = view.problem.is_empty() && choice.map_or(view.runs.is_empty() && view.state != "same" && (view.state == "new" || view.behind || kind == Kind::Env), |c| c.take);
    Ready { view, before, after }
}

/// O que cada arquivo faria nesta máquina. `base`: a versão que ela já tinha, se ainda dá para abrir.
/// `choices` ausente: a sugestão inicial. Não grava.
pub fn plan(location: &Location, package: &Package, base: Option<&Package>, version: &str, choices: Option<&[Choice]>, values: &Values) -> Result<Plan, String> {
    let values: Values = values.iter().filter(|(_, v)| !v.is_empty()).map(|(n, v)| (n.clone(), v.clone())).collect();
    check_values(package, &values)?;
    let git = git_states(location, &package.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>())?;
    let root = Path::new(&location.host_dir);
    let none = |path: &str| Choice { path: path.into(), take: false, replace: vec![] };
    let files: Vec<Ready> = package.files.iter().map(|f| {
        let choice = choices.map(|all| all.iter().find(|c| c.path == f.path).cloned().unwrap_or_else(|| none(&f.path)));
        prepare(root, f, base.and_then(|b| b.files.iter().find(|o| o.path == f.path)), git[&f.path], &values, choice.as_ref())
    }).collect();
    let mut parts = vec![version.to_string()];
    for f in &files {
        parts.extend([f.view.path.clone(), f.writes().to_string(), f.before.as_deref().map(hex).unwrap_or_default(), hex(&f.after)]);
    }
    let token = token(&parts.iter().map(String::as_str).collect::<Vec<_>>());
    Ok(Plan { files, token })
}

// Entre versões ------------------------------------------------------------------------------------------

/// O que mudou em um arquivo de uma versão para outra. Só nomes, nenhum valor.
#[derive(Debug, PartialEq, Serialize)]
pub struct Change {
    pub path: String,
    /// `new`, `changed` ou `removed`.
    pub state: &'static str,
    /// Em um `.env`: as variáveis que entraram, mudaram e saíram.
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

/// O último trecho de cada variável, com ou sem marcador.
fn blocks(text: &str) -> BTreeMap<&str, String> {
    spans(text).into_iter().filter_map(|s| Some((s.name?, envmodel::unquote(&value_of(s.raw))))).collect()
}

pub fn changes(old: &Package, new: &Package) -> Vec<Change> {
    let find = |p: &'_ Package, path: &str| p.files.iter().position(|f| f.path == path);
    let mut out = Vec::new();
    for f in &new.files {
        let mut c = Change { path: f.path.clone(), state: "new", added: vec![], changed: vec![], removed: vec![] };
        if let Some(o) = find(old, &f.path).map(|i| &old.files[i]) {
            if plain(&o.bytes) == plain(&f.bytes) {
                continue;
            }
            c.state = "changed";
            if [o, f].iter().all(|x| kind(&x.path, &x.bytes) == Kind::Env) {
                let (was, now) = (blocks(text(&o.bytes)), blocks(text(&f.bytes)));
                c.added = now.keys().filter(|n| !was.contains_key(*n)).map(|n| n.to_string()).collect();
                c.changed = now.iter().filter(|(n, v)| was.get(*n).is_some_and(|w| w != *v)).map(|(n, _)| n.to_string()).collect();
                c.removed = was.keys().filter(|n| !now.contains_key(*n)).map(|n| n.to_string()).collect();
                // Só comentário ou ordem: nada a dizer.
                if c.added.is_empty() && c.changed.is_empty() && c.removed.is_empty() {
                    continue;
                }
            }
        }
        out.push(c);
    }
    out.extend(old.files.iter().filter(|f| find(new, &f.path).is_none()).map(|f| Change { path: f.path.clone(), state: "removed", added: vec![], changed: vec![], removed: vec![] }));
    out
}

/// Algo da equipe que uma pessoa que saiu podia ler. Só o nome.
#[derive(Debug, PartialEq, Serialize)]
pub struct Exposed {
    pub path: String,
    /// A variável. Vazio: o arquivo inteiro.
    pub name: String,
    /// `same`: ainda é o que ela conhecia. `unsure`: não deu para abrir a versão dela. `removed`: saiu das
    /// configurações, mas pode valer no serviço. `changed`: já é outro.
    pub state: &'static str,
    /// Tem cara de senha ou chave. É uma pista.
    pub secret: bool,
}

/// Parece um segredo? Pelo nome da variável, ou por uma senha dentro de um endereço.
fn secret(name: &str, value: &str) -> bool {
    let name = name.to_ascii_uppercase();
    ["SECRET", "SENHA", "TOKEN", "PASS", "PWD", "KEY", "CHAVE", "PRIVATE", "CREDENTIAL", "AUTH", "DSN", "SALT", "CERT"].iter().any(|w| name.contains(w)) || value.split_once("://").is_some_and(|(_, rest)| rest.split('/').next().is_some_and(|host| host.contains('@')))
}

/// O que cada pacote traz da equipe: por variável em um `.env`, inteiro nos outros.
fn team_items(p: &Package) -> BTreeMap<(String, String), (Vec<u8>, bool)> {
    let mut out = BTreeMap::new();
    for f in &p.files {
        match kind(&f.path, &f.bytes) {
            Kind::Env => out.extend(team_values(text(&f.bytes)).into_iter().map(|(n, v)| ((f.path.clone(), n.to_string()), (v.clone().into_bytes(), secret(n, &v))))),
            Kind::Text => {
                // Uma palavra dessas em qualquer lugar do arquivo já merece um olhar.
                let any = text(&f.bytes).lines().any(|l| secret(l, l));
                out.insert((f.path.clone(), String::new()), (plain(&f.bytes), any));
            }
            Kind::Binary => {
                out.insert((f.path.clone(), String::new()), (f.bytes.clone(), true));
            }
        }
    }
    out
}

/// O que precisa ser trocado depois que alguém sai. `seen`: as versões dela que deu para abrir. `all`: não
/// faltou nenhuma. `now`: a versão atual.
pub fn exposed(seen: &[Package], now: Option<&Package>, all: bool) -> Vec<Exposed> {
    let now = now.map(team_items).unwrap_or_default();
    let mut found: BTreeMap<(String, String), (&'static str, bool)> = BTreeMap::new();
    for (key, (value, secret)) in seen.iter().flat_map(team_items) {
        let state = match now.get(&key) {
            Some((v, _)) if *v == value => "same",
            Some(_) => "changed",
            None => "removed",
        };
        let entry = found.entry(key).or_insert((state, false));
        // Basta uma das versões dela ter o valor de hoje.
        if state == "same" {
            entry.0 = state;
        }
        entry.1 |= secret;
    }
    if !all {
        for (key, (_, secret)) in now {
            let entry = found.entry(key).or_insert(("unsure", secret));
            if entry.0 == "changed" {
                *entry = ("unsure", entry.1 | secret);
            }
        }
    }
    let mut out: Vec<Exposed> = found.into_iter().map(|((path, name), (state, secret))| Exposed { path, name, state, secret }).collect();
    let rank = |s: &str| ["same", "unsure", "removed", "changed"].iter().position(|x| *x == s);
    out.sort_by_key(|e| (rank(e.state), !e.secret));
    out
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Written {
    pub path: String,
    /// Vazio: gravado.
    pub error: String,
}

pub const UNDO_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS org_config_undo (
        project_id INTEGER NOT NULL, path TEXT NOT NULL, before BLOB, after TEXT NOT NULL, at INTEGER NOT NULL,
        PRIMARY KEY (project_id, path));";

/// Grava exatamente o que a prévia mostrou. O que havia antes fica no banco local, para desfazer. Um arquivo
/// que falha não impede os outros: a resposta diz o que aconteceu com cada um.
pub fn write(db: &Connection, id: i64, location: &Location, plan: &Plan, seen: &str, hide: &[String]) -> Result<Vec<Written>, String> {
    if plan.token != seen {
        return Err(STALE.into());
    }
    let root = Path::new(&location.host_dir);
    let going: Vec<&Ready> = plan.files.iter().filter(|f| f.writes()).collect();
    if going.is_empty() {
        return Ok(vec![]);
    }
    // Antes de gravar: um arquivo exposto ao Git nem por um instante.
    let exposed: Vec<&str> = going.iter().filter(|f| f.view.git == "exposed" && hide.contains(&f.view.path)).map(|f| f.view.path.as_str()).collect();
    if !exposed.is_empty() {
        exclude(location, &exposed).map_err(|e| tr!("Não foi possível fazer o Git ignorar os arquivos, então nada foi gravado: {e}", "Could not make Git ignore the files, so nothing was written: {e}"))?;
    }
    let failed = |e: rusqlite::Error| e.to_string();
    db.execute("DELETE FROM org_config_undo WHERE project_id = ?1", [id]).map_err(failed)?;
    let mut out = Vec::new();
    for f in going {
        let path = &f.view.path;
        let done = db
            .execute("INSERT INTO org_config_undo (project_id, path, before, after, at) VALUES (?1, ?2, ?3, ?4, ?5)", params![id, path, f.before, hex(&f.after), crate::now()])
            .map_err(failed)
            .and_then(|_| if read(root, path)? == f.before { put(root, path, &f.after, f.before.is_some()) } else { Err(envfile::CHANGED.into()) });
        // Uma gravação pela metade não tem o conteúdo esperado, então o desfazer não mexeria nela.
        if done.is_err() && read(root, path).is_ok_and(|now| now == f.before) {
            db.execute("DELETE FROM org_config_undo WHERE project_id = ?1 AND path = ?2", params![id, path]).map_err(failed)?;
        }
        out.push(Written { path: path.clone(), error: done.err().unwrap_or_default() });
    }
    Ok(out)
}

/// Por quanto tempo o conteúdo antigo fica guardado.
const KEEP: i64 = 30 * 86_400;

pub fn undoable(db: &Connection, id: i64) -> Result<Vec<String>, String> {
    db.execute("DELETE FROM org_config_undo WHERE at < ?1", [crate::now() as i64 - KEEP]).map_err(|e| e.to_string())?;
    let mut q = db.prepare("SELECT path FROM org_config_undo WHERE project_id = ?1 ORDER BY path").map_err(|e| e.to_string())?;
    let rows = q.query_map([id], |r| r.get(0)).and_then(|r| r.collect()).map_err(|e| e.to_string());
    rows
}

/// Volta os arquivos da última gravação ao que eram. Um arquivo mudado depois fica como está.
pub fn undo(db: &Connection, id: i64, root: &Path) -> Result<Vec<Written>, String> {
    let failed = |e: rusqlite::Error| e.to_string();
    let rows: Vec<(String, Option<Vec<u8>>, String)> = {
        let mut q = db.prepare("SELECT path, before, after FROM org_config_undo WHERE project_id = ?1 ORDER BY path").map_err(failed)?;
        let rows = q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).and_then(|r| r.collect()).map_err(failed)?;
        rows
    };
    let mut out = Vec::new();
    for (path, before, after) in rows {
        let done = read(root, &path).and_then(|now| match (now, &before) {
            (Some(now), Some(old)) if hex(&now) == after => put(root, &path, old, true),
            (Some(now), None) if hex(&now) == after => std::fs::remove_file(locate(root, &path)?).map_err(|e| e.to_string()),
            (None, None) => Ok(()),
            _ => Err(ts!("mudou depois de gravado, então ficou como está.", "changed after being written, so it was left as is.").into()),
        });
        if done.is_ok() {
            db.execute("DELETE FROM org_config_undo WHERE project_id = ?1 AND path = ?2", params![id, path]).map_err(failed)?;
        }
        out.push(Written { path, error: done.err().unwrap_or_default() });
    }
    Ok(out)
}

pub fn forget_undo(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM org_config_undo WHERE project_id = ?1", [id]).map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "config_disk_tests.rs"]
mod tests;
