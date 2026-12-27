//! O modelo do `.env` de um projeto (só nomes) e o preenchimento do arquivo neste computador.
//!
//! O valor digitado nunca sai daqui: o banco da organização não tem onde guardá-lo, e nenhum comando
//! deste arquivo fala com a rede.

use super::work::{token, STALE};
use crate::envfile;
use crate::runner::Location;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// As três conferências abaixo são as mesmas do banco (`env_file_ok`, `env_name_ok`, `env_note_ok`).
pub fn safe_file(file: &str) -> bool {
    let parts: Vec<&str> = file.split('/').collect();
    let (Some(name), folders) = (parts.last(), &parts[..parts.len() - 1]) else { return false };
    let word = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let folder = |s: &&str| !s.is_empty() && !s.starts_with('.') && !s.ends_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    let named = name.strip_prefix(".env").is_some_and(|rest| rest.is_empty() || rest.strip_prefix('.').is_some_and(|r| r.split('.').all(word))) || name.strip_suffix(".env").is_some_and(word);
    file.len() <= 120 && folders.len() <= 3 && folders.iter().all(folder) && named && !example(name)
}

fn example(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    [".example", ".sample", ".dist", ".template"].iter().any(|e| low.ends_with(e))
}

pub fn safe_name(name: &str) -> bool {
    let b = name.as_bytes();
    let valid = (1..=100).contains(&b.len()) && !b[0].is_ascii_digit() && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_');
    let aws = b.len() == 20 && (name.starts_with("AKIA") || name.starts_with("ASIA")) && b.iter().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase());
    // Uma chave colada no lugar do nome.
    let key = b.len() >= 20 && b.iter().any(u8::is_ascii_lowercase) && b.iter().any(u8::is_ascii_uppercase) && b.iter().any(u8::is_ascii_digit);
    valid && !aws && !key
}

pub fn safe_note(note: &str) -> bool {
    let userinfo = note.match_indices("://").any(|(i, _)| note[i + 3..].split([' ', '/']).next().is_some_and(|host| host.contains('@')));
    let long = note
        .split(|c: char| !(c.is_ascii_alphanumeric() || "_+-".contains(c)))
        .any(|w| w.len() >= 20 && w.bytes().any(|b| b.is_ascii_alphabetic()) && w.bytes().any(|b| b.is_ascii_digit()));
    note.chars().count() <= 200 && !note.chars().any(|c| c < ' ' || c == '\u{7f}' || c == '=') && !note.contains("-----") && !userinfo && !long
}

/// Uma linha do modelo. Um campo a mais (um valor, por exemplo) é erro, não é ignorado.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Var {
    pub file: String,
    pub name: String,
    #[serde(default)]
    pub note: String,
}

/// Recusa antes de sair do computador o que o banco recusaria, e o que tem cara de segredo.
pub fn check(vars: &[Var]) -> Result<(), String> {
    for v in vars {
        if !safe_file(&v.file) {
            return Err(tr!("`{}` não serve como arquivo do modelo. Use um caminho como .env ou api/.env.", "`{}` cannot be a template file. Use a path like .env or api/.env.", v.file));
        }
        if !safe_name(&v.name) {
            return Err(tr!("`{}` não é um nome de variável. Coloque só o nome, sem o valor.", "`{}` is not a variable name. Enter only the name, without the value.", crate::digest::cut(&crate::remote::hide_secrets(&v.name), 40)));
        }
        if !safe_note(&v.note) || crate::remote::hide_secrets(&v.note) != v.note {
            return Err(tr!("A descrição de {} parece ter um valor. Diga onde conseguir o valor, sem escrevê-lo.", "The description of {} seems to contain a value. Say where to get the value without writing it.", v.name));
        }
    }
    Ok(())
}

/// Os nomes de um texto de `.env` colado ou lido: os valores são descartados aqui.
pub fn names_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (name, _) in envfile::parse_pairs(text) {
        if safe_name(&name) && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

// Preencher o arquivo ----------------------------------------------------------------------------

#[derive(Debug, PartialEq, Serialize)]
pub struct Field {
    pub name: String,
    pub note: String,
    /// O valor do arquivo de exemplo do repositório.
    pub default: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct FileState {
    pub file: String,
    pub exists: bool,
    pub example: Option<String>,
    /// O que ainda não tem valor.
    pub missing: Vec<Field>,
    /// `ignored`, `exposed` (o Git o enviaria), `tracked` (já está no Git) ou `no_git`.
    pub git: &'static str,
    pub problem: String,
}

pub fn empty(value: &str) -> bool {
    let v = value.trim();
    v.is_empty() || v.starts_with('#') || v == "\"\"" || v == "''"
}

fn read(root: &Path, file: &str) -> Result<Option<(String, bool)>, String> {
    let path = envfile::resolve(root, file)?;
    if example(file) {
        return Err(ts!("Um arquivo de exemplo vai para o Git: não é lugar de valores.", "An example file goes to Git: it is no place for values.").into());
    }
    if path.symlink_metadata().is_err() { Ok(None) } else { envfile::read_text(&path).map(Some) }
}

/// Os `.env` do projeto e do modelo, com o que falta em cada um. Só lê.
pub fn files(location: &Location, model: &[Var]) -> Vec<FileState> {
    let root = Path::new(&location.host_dir);
    let found = envfile::scan(root);
    let mut names: Vec<String> = found.iter().map(|f| f.path.clone()).collect();
    for v in model.iter().filter(|v| safe_file(&v.file)) {
        if !names.contains(&v.file) {
            names.push(v.file.clone());
        }
    }
    names.into_iter().map(|file| {
        let example = found.iter().find(|f| f.path == file).and_then(|f| f.example.clone());
        let sample = example.as_ref().and_then(|e| envfile::read_text(&root.join(e)).ok()).map(|(t, _)| envfile::parse_pairs(&t)).unwrap_or_default();
        let (current, problem) = match read(root, &file) {
            Ok(c) => (c, String::new()),
            Err(e) => (None, e),
        };
        let mine = current.as_ref().map(|(t, _)| envfile::parse_pairs(t)).unwrap_or_default();
        let get = |pairs: &[(String, String)], name: &str| pairs.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        let mut missing: Vec<Field> = Vec::new();
        let mut add = |name: &str, note: &str| {
            if !missing.iter().any(|m| m.name == name) {
                missing.push(Field { name: name.into(), note: note.into(), default: get(&sample, name).filter(|v| !empty(v)).map(|v| unquote(&v)).unwrap_or_default() });
            }
        };
        for v in model.iter().filter(|v| v.file == file && safe_name(&v.name)) {
            if get(&mine, &v.name).is_none_or(|x| empty(&x)) {
                add(&v.name, &v.note);
            }
        }
        // Do exemplo: o que o arquivo não define ou, num arquivo que ainda não existe, o que o exemplo deixa vazio.
        for (name, value) in &sample {
            if if current.is_some() { get(&mine, name).is_none() } else { empty(value) } {
                add(name, "");
            }
        }
        FileState { exists: current.is_some(), git: git_state(location, &file), file, example, missing, problem }
    }).collect()
}

/// Os nomes do modelo que ainda não têm valor aqui: (arquivo, nome). Só lê.
pub fn lacking(root: &Path, model: &[Var]) -> Vec<(String, String)> {
    let mut read_files: Vec<(&str, Option<Vec<(String, String)>>)> = Vec::new();
    let mut out = Vec::new();
    for v in model.iter().filter(|v| safe_file(&v.file) && safe_name(&v.name)) {
        if !read_files.iter().any(|(f, _)| *f == v.file) {
            // Um arquivo que não dá para ler não vira aviso: a tela "Entrar no time" diz o motivo.
            read_files.push((&v.file, read(root, &v.file).ok().map(|c| c.map(|(t, _)| envfile::parse_pairs(&t)).unwrap_or_default())));
        }
        let Some((_, Some(pairs))) = read_files.iter().find(|(f, _)| *f == v.file) else { continue };
        if pairs.iter().find(|(k, _)| *k == v.name).is_none_or(|(_, value)| empty(value)) {
            out.push((v.file.clone(), v.name.clone()));
        }
    }
    out
}

pub fn unquote(value: &str) -> String {
    let v = value.trim();
    let inside = |q: char| v.len() >= 2 && v.starts_with(q) && v.ends_with(q);
    if inside('"') || inside('\'') { v[1..v.len() - 1].to_string() } else { v.to_string() }
}

/// O Git guardaria este arquivo?
pub fn git_state(location: &Location, file: &str) -> &'static str {
    let Ok(repo) = crate::git::locate(location) else { return "no_git" };
    let dir = repo.dir().to_string();
    let git = |args: &[&str]| repo.runner().run(Some(&dir), "git", args);
    if git(&["rev-parse", "--is-inside-work-tree"]).is_err() {
        "no_git"
    } else if git(&["ls-files", "--error-unmatch", "--", file]).is_ok() {
        "tracked"
    } else if git(&["check-ignore", "-q", "--", file]).is_ok() {
        "ignored"
    } else {
        "exposed"
    }
}

/// Escreve um valor de um jeito que o dotenv, o Compose e o shell leem igual.
pub fn quoted(value: &str) -> String {
    if value.bytes().all(|b| b.is_ascii_alphanumeric() || b"_./:@%+,=-".contains(&b)) {
        value.into()
    } else if !value.contains('\'') && !value.contains('\\') {
        format!("'{value}'")
    } else {
        let mut out = String::from("\"");
        for c in value.chars() {
            if "\\\"$`".contains(c) {
                out.push('\\');
            }
            out.push(c);
        }
        out + "\""
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Value {
    pub name: String,
    pub value: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Line {
    pub name: String,
    pub text: String,
    /// Entra no fim (`new`) ou no lugar de uma linha vazia que já existe (`filled`).
    pub how: &'static str,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Plan {
    pub file: String,
    pub creates: bool,
    /// O arquivo novo começa como cópia deste exemplo.
    pub from: Option<String>,
    pub lines: Vec<Line>,
    /// Já têm valor no arquivo: ficam como estão.
    pub kept: Vec<String>,
    pub git: &'static str,
    pub token: String,
}

fn key_of(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start_matches('\u{feff}').trim();
    let line = line.strip_prefix("export ").unwrap_or(line);
    if line.starts_with('#') {
        return None;
    }
    line.split_once('=').map(|(k, v)| (k.trim(), v))
}

/// O texto novo. `creating`: a base é o exemplo, e o que a pessoa digitou vale no lugar do padrão dele.
fn apply(base: &str, values: &[Value], creating: bool) -> Result<(String, Vec<Line>, Vec<String>), String> {
    let mut lines: Vec<String> = base.lines().map(str::to_string).collect();
    let (mut done, mut kept) = (Vec::new(), Vec::new());
    for v in values.iter().filter(|v| !v.value.is_empty()) {
        let name = v.name.as_str();
        if name.is_empty() || name.as_bytes()[0].is_ascii_digit() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(tr!("Nome de variável inválido: {name}", "Invalid variable name: {name}"));
        }
        if v.value.chars().any(char::is_control) || v.value.len() > 8000 {
            return Err(tr!("O valor de {name} tem quebra de linha ou é longo demais. Edite o arquivo pela tela .env do projeto.", "The value of {name} has a line break or is too long. Edit the file in the project's .env screen."));
        }
        let at: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| key_of(l).is_some_and(|(k, _)| k == name)).map(|(i, _)| i).collect();
        if !creating && at.iter().any(|i| !empty(key_of(&lines[*i]).unwrap().1)) {
            kept.push(name.to_string());
            continue;
        }
        let text = format!("{name}={}", quoted(&v.value));
        match at.last() {
            Some(last) => {
                lines[*last] = text.clone();
                for i in at.iter().rev().skip(1) {
                    lines.remove(*i);
                }
            }
            None => lines.push(text.clone()),
        }
        done.push(Line { name: name.into(), text, how: if at.is_empty() { "new" } else { "filled" } });
    }
    Ok((lines.join("\n") + "\n", done, kept))
}

struct Ready {
    plan: Plan,
    base: Option<String>,
    text: String,
}

fn prepare(location: &Location, file: &str, values: &[Value]) -> Result<Ready, String> {
    let root = Path::new(&location.host_dir);
    let current = read(root, file)?;
    let from = if current.is_none() { envfile::scan(root).into_iter().find(|f| f.path == file).and_then(|f| f.example) } else { None };
    let base = match (&current, &from) {
        (Some((text, _)), _) => text.clone(),
        (None, Some(example)) => envfile::read_text(&root.join(example))?.0,
        _ => String::new(),
    };
    let (text, lines, kept) = apply(&base, values, current.is_none())?;
    let base = current.map(|(t, _)| t);
    let token = token(&[file, base.as_deref().unwrap_or("-"), if base.is_some() { "1" } else { "0" }, &text]);
    let plan = Plan { file: file.into(), creates: base.is_none(), from, lines, kept, git: git_state(location, file), token };
    Ok(Ready { plan, base, text })
}

/// O que seria gravado. Não grava.
pub fn plan(location: &Location, file: &str, values: &[Value]) -> Result<Plan, String> {
    prepare(location, file, values).map(|r| r.plan)
}

/// Grava exatamente o que a prévia mostrou.
pub fn write(location: &Location, file: &str, values: &[Value], seen: &str) -> Result<(), String> {
    let root = Path::new(&location.host_dir);
    let ready = prepare(location, file, values)?;
    if ready.plan.token != seen {
        return Err(STALE.into());
    }
    match &ready.base {
        Some(_) if ready.plan.lines.is_empty() => Ok(()),
        Some(base) => envfile::save(root, file, &ready.text, Some(base)),
        None => envfile::create_with(root, file, ready.text.as_bytes()),
    }
}

#[cfg(test)]
#[path = "envmodel_tests.rs"]
pub(super) mod tests;
