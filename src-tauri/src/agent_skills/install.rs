//! Colocar neste computador uma skill que veio da equipe. A prévia mostra tudo; a gravação só vale
//! para exatamente o que foi mostrado e nada que já existia se perde: vai para a lixeira do app.

use super::config::{self, hex, MISSING};
use super::ops::{self, Shared};
use super::pack::{self, FileReview, Local, Package};
use super::places::{self, Env, AIS};
use super::{files, inventory};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// O que se sabe sobre a pasta de destino.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// Hash de todas as versões publicadas desta skill.
    pub versions: Vec<String>,
    /// O app instalou esta skill nesta pasta.
    pub recorded: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    pub root_id: String,
    pub path: String,
    /// `new`, `same` (já é esta versão), `clean` (outra versão, sem mudança local), `modified`
    /// (mudada aqui), `other` (outra skill com o mesmo nome) ou `link`.
    pub state: &'static str,
    pub seen_by: Vec<&'static str>,
    pub token: String,
    /// O que está na pasta agora. Lugares iguais dividem a mesma revisão.
    pub base: String,
}

pub struct Prepared {
    pub place: Place,
    pub dest: PathBuf,
    current: Package,
}

impl Prepared {
    pub fn review(&self, package: &Package) -> Vec<FileReview> {
        pack::review(package, &self.current)
    }
}

/// O conteúdo de uma pasta, e se ela tem algo que não faz parte do pacote (sobras do sistema não contam).
fn content(dir: &Path) -> (Local, bool) {
    let local = pack::read_local(dir);
    let extra = !local.problems.is_empty() || local.left_out.iter().any(|l| l.why != "junk");
    (local, extra)
}

/// A versão que está na pasta: uma das conhecidas, sem nada a mais nem a menos.
pub fn version_in<'a>(dir: &Path, versions: &'a [String]) -> Option<&'a str> {
    let (local, extra) = content(dir);
    if extra {
        return None;
    }
    let (exact, lf) = (local.package.hash(), local.package.hash_lf());
    versions.iter().find(|v| **v == exact).or_else(|| versions.iter().find(|v| **v == lf)).map(String::as_str)
}

/// A pasta de uma skill num dos lugares em que o app grava. `None`: não há nada lá.
pub fn existing(env: &Env, root: &places::Root, name: &str) -> Option<(PathBuf, bool)> {
    let dir = root.dir.join(name);
    let meta = fs::symlink_metadata(&dir).ok()?;
    if root.project.and_then(|p| env.projects.get(p)).is_some_and(|p| !places::stays_inside(&p.dir, &root.dir)) {
        return None;
    }
    Some((dir, meta.is_symlink()))
}

pub fn plan(env: &Env, root_id: &str, name: &str, package: &Package, known: &Known) -> Result<Prepared, String> {
    package.check(name)?;
    let roots = places::roots(env);
    let root = ops::writable_root(env, &roots, root_id)?;
    let dest = root.dir.join(name);
    let mut current = Package::default();
    let (state, base) = match fs::symlink_metadata(&dest) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ("new", String::new()),
        Err(e) => return Err(tr!("Não foi possível ler {}: {e}", "Could not read {}: {e}", places::shown(env, &dest))),
        // O conteúdo do link não é aberto: ele sai inteiro para a lixeira.
        Ok(meta) if meta.is_symlink() => ("link", format!("link {}", fs::read_link(&dest).map_err(|e| e.to_string())?.to_string_lossy())),
        Ok(meta) if !meta.is_dir() => return Err(tr!("{} existe e não é uma pasta.", "{} exists and is not a folder.", places::shown(env, &dest))),
        Ok(_) => {
            let (local, extra) = content(&dest);
            let hash = local.package.hash();
            let state = if !extra && (hash == package.hash() || local.package.hash_lf() == package.hash()) {
                "same"
            } else if !extra && (known.versions.contains(&hash) || known.versions.contains(&local.package.hash_lf())) {
                "clean"
            } else if known.recorded {
                "modified"
            } else {
                "other"
            };
            // O que ficou de fora também faz parte do que foi mostrado.
            let rest = format!("{hash} {:?} {:?}", local.left_out, local.problems);
            current = local.package;
            (state, hex(&Sha256::digest(rest.as_bytes())))
        }
    };
    let mut token = Sha256::new();
    for part in [root_id, name, &package.hash(), state, &base] {
        token.update((part.len() as u64).to_le_bytes());
        token.update(part.as_bytes());
    }
    let place = Place {
        root_id: root_id.into(),
        path: places::shown(env, &dest),
        state,
        seen_by: AIS.into_iter().filter(|ai| places::sees(ai, root, name, 1) && (*ai != "gemini" || inventory::present(env, root.home, ai))).collect(),
        token: hex(&token.finalize()),
        base,
    };
    Ok(Prepared { place, dest, current })
}

/// Grava os arquivos numa pasta nova. Só quem começa com `#!` ganha permissão de execução.
fn write_all(dir: &Path, package: &Package) -> Result<(), String> {
    let fail = |e: std::io::Error| tr!("Não foi possível gravar: {e}", "Could not save: {e}");
    fs::create_dir(dir).map_err(fail)?;
    for file in &package.files {
        let parts: Vec<&str> = file.path.split('/').collect();
        let path = files::dir_of(dir, &parts);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(fail)?;
        }
        let mut out = fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(fail)?;
        out.write_all(&file.bytes).and_then(|_| out.sync_all()).map_err(fail)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if file.bytes.starts_with(b"#!") { 0o755 } else { 0o644 };
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).map_err(fail)?;
        }
    }
    Ok(())
}

/// Instala o pacote revisado. `overwrite`: a pessoa aceitou trocar o que não é uma versão intacta.
pub fn apply(env: &Env, root_id: &str, name: &str, package: &Package, known: &Known, token: &str, overwrite: bool) -> Result<(Shared, PathBuf), String> {
    let _busy = ops::lock();
    let p = plan(env, root_id, name, package, known)?;
    if p.place.token != token {
        return Err(ts!("A skill ou o destino mudou depois da revisão. Confira de novo; nada foi gravado.", "The skill or the destination changed after the review. Check again; nothing was saved.").into());
    }
    let id = format!("{root_id}|{name}");
    if p.place.state == "same" {
        return Ok((Shared { id, replaced: None }, p.dest));
    }
    if !["new", "clean"].contains(&p.place.state) && !overwrite {
        return Err(ts!("O que está na pasta não é uma versão publicada desta skill. Confirme a troca para continuar.", "What is in the folder is not a published version of this skill. Confirm the replacement to continue.").into());
    }
    let fail = |e: std::io::Error| tr!("Não foi possível gravar: {e}", "Could not save: {e}");
    let parent = p.dest.parent().ok_or(ts!("Destino inválido.", "Invalid destination."))?;
    fs::create_dir_all(parent).map_err(fail)?;
    // Monta ao lado e troca o nome no fim: a IA nunca vê uma skill pela metade.
    let temp = parent.join(format!(".sheepdesk-{}", config::unique()));
    let made = write_all(&temp, package).and_then(|_| {
        if pack::read_local(&temp).package.hash() == package.hash() {
            Ok(())
        } else {
            Err(ts!("O que foi gravado não confere com o pacote; nada foi instalado.", "What was saved does not match the package; nothing was installed.").into())
        }
    });
    let clean = || {
        let _ = fs::remove_dir_all(&temp);
    };
    if let Err(e) = made {
        clean();
        return Err(e);
    }
    let mut replaced = None;
    if p.place.state != "new" {
        match ops::discard(env, root_id, name, &p.dest, "substituida") {
            Ok(item) => replaced = Some(item),
            Err(e) => {
                clean();
                return Err(e);
            }
        }
    }
    let done = if ops::absent(&p.dest) { fs::rename(&temp, &p.dest).map_err(fail) } else { Err(ts!("O destino apareceu durante a instalação; nada foi alterado.", "The destination appeared during the installation; nothing was changed.").into()) };
    if let Err(e) = done {
        clean();
        if let Some(item) = &replaced {
            let _ = ops::put_back(env, item);
        }
        return Err(e);
    }
    Ok((Shared { id, replaced }, p.dest))
}

// ---------------------------------------------------------------- regras no repositório

const OPEN: &str = "<!-- sheepdesk:team-rules -->";
const CLOSE: &str = "<!-- /sheepdesk:team-rules -->";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RulesPlan {
    pub file: String,
    pub path: String,
    /// `absent`, `outdated` ou `current`.
    pub state: &'static str,
    pub diff: String,
    pub token: String,
    #[serde(skip)]
    text: String,
    #[serde(skip)]
    revision: String,
}

/// Uma regra é uma linha de texto: não abre comentário, bloco, título nem importa outro arquivo.
fn rule_line(rule: &str) -> String {
    let line = rule.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = pack::visible(&line).0.replace("<!--", "&lt;!--").replace("-->", "--&gt;");
    // `@/caminho`, `@~/x` e `@../x` fazem o Claude Code incluir um arquivo de fora do projeto.
    line.split(' ')
        .map(|word| {
            let outside = word.match_indices('@').any(|(i, _)| word[i + 1..].starts_with(['/', '~', '.', '\\'])) || word.contains('@') && word.contains("..");
            if outside { word.replace('@', "(at)") } else { word.to_string() }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn rules_block(rules: &[String], newline: &str) -> String {
    let mut lines = vec![OPEN.to_string(), ts!("## Regras da equipe", "## Team rules").into(), String::new()];
    lines.extend(rules.iter().map(|r| format!("- {}", rule_line(r))));
    lines.push(CLOSE.into());
    lines.join(newline)
}

/// Como ficaria o arquivo de instruções do repositório com as regras da equipe. Só mexe no próprio bloco.
pub fn rules_plan(env: &Env, project: i64, file: &str, rules: &[String]) -> Result<RulesPlan, String> {
    if !["AGENTS.md", "CLAUDE.md"].contains(&file) {
        return Err(ts!("Arquivo inválido.", "Invalid file.").into());
    }
    let project = env.projects.iter().find(|p| p.id == project).ok_or(ts!("A pasta do projeto não existe.", "The project folder does not exist."))?;
    let path = project.dir.join(file);
    if fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) || !places::stays_inside(&project.dir, &path) {
        return Err(tr!("{file} é um link neste projeto; o app não grava nele. Escolha o outro arquivo.", "{file} is a link in this project; the app does not write to it. Choose the other file."));
    }
    let (old, revision) = config::read_text(&path)?.unwrap_or((String::new(), MISSING.into()));
    let newline = if old.contains("\r\n") { "\r\n" } else { "\n" };
    let block = if rules.is_empty() { String::new() } else { rules_block(rules, newline) };
    let marks = (old.matches(OPEN).count(), old.matches(CLOSE).count());
    let text = match (old.find(OPEN), old.find(CLOSE)) {
        (None, None) if block.is_empty() => old.clone(),
        (None, None) if old.trim().is_empty() => format!("{block}{newline}"),
        (None, None) => format!("{}{newline}{newline}{block}{newline}", old.trim_end()),
        (Some(start), Some(end)) if start < end && marks == (1, 1) => format!("{}{block}{}", &old[..start], &old[end + CLOSE.len()..]),
        _ => return Err(tr!("As marcas do bloco de regras em {file} estão incompletas. Apague-as e tente de novo.", "The rules block markers in {file} are incomplete. Delete them and try again.")),
    };
    let state = if text == old { "current" } else if marks.0 == 0 { "absent" } else { "outdated" };
    let mut token = Sha256::new();
    for part in [file, &revision, &text] {
        token.update((part.len() as u64).to_le_bytes());
        token.update(part.as_bytes());
    }
    Ok(RulesPlan { file: file.into(), path: places::shown(env, &path), state, diff: if text == old { String::new() } else { pack::diff(&old, &text) }, token: hex(&token.finalize()), text, revision })
}

pub fn rules_write(env: &Env, project: i64, file: &str, rules: &[String], token: &str) -> Result<RulesPlan, String> {
    let _busy = ops::lock();
    let plan = rules_plan(env, project, file, rules)?;
    if plan.token != token {
        return Err(ts!("O arquivo ou as regras mudaram depois da prévia. Confira de novo; nada foi gravado.", "The file or the rules changed after the preview. Check again; nothing was saved.").into());
    }
    if plan.state != "current" {
        let project = env.projects.iter().find(|p| p.id == project).ok_or(ts!("A pasta do projeto não existe.", "The project folder does not exist."))?;
        config::replace(&project.dir.join(file), &plan.text, &plan.revision, &ops::backups(env))?;
    }
    rules_plan(env, project, file, rules)
}
