//! O que altera arquivos: ligar/desligar, criar, editar, levar para outra IA e lixeira.
//! Cada operação refaz as conferências na hora; o que a tela manda é só um pedido.

use super::config::{self, hex, MISSING};
use super::files::{self, FileEntry, Listing};
use super::frontmatter::{self, Problem};
use super::inventory::{self, Scanned};
use super::places::{self, Env, Origin, Root, AIS};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Uma alteração por vez, para a conferência e a gravação não se cruzarem.
static BUSY: Mutex<()> = Mutex::new(());

const MAX_TEXT: usize = 512 * 1024;

fn lock() -> std::sync::MutexGuard<'static, ()> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}

fn backups(env: &Env) -> PathBuf {
    env.store.join("copias")
}

fn get(env: &Env, id: &str) -> Result<(Vec<Root>, Scanned), String> {
    let roots = places::roots(env);
    let (root, found) = places::locate(&roots, id)?;
    let known = places::known_dirs(&roots);
    Ok((roots, inventory::scan_one(&root, found, &known)))
}

/// Pasta real, só quando o conteúdo pode ser aberto.
fn content_dir(s: &Scanned) -> Result<PathBuf, String> {
    match &s.found.real {
        None => Err("Link quebrado: a pasta de destino não existe.".into()),
        Some(_) if s.outside => Err("É um link para fora das pastas de skills conhecidas; o app não abre o conteúdo.".into()),
        Some(dir) => Ok(dir.clone()),
    }
}

// ---------------------------------------------------------------- ver

#[derive(Debug, Clone, Serialize)]
pub struct Detail {
    pub text: String,
    pub body: String,
    pub revision: String,
    pub files: Vec<FileEntry>,
    pub hidden: usize,
    pub truncated: bool,
}

pub fn detail(env: &Env, id: &str) -> Result<Detail, String> {
    let (_, s) = get(env, id)?;
    let dir = content_dir(&s)?;
    let text = inventory::read_skill_md(&dir)?;
    Ok(Detail {
        body: frontmatter::parse(&text).body,
        revision: config::revision(text.as_bytes()),
        text,
        files: s.listing.files,
        hidden: s.listing.hidden,
        truncated: s.listing.truncated,
    })
}

pub fn file(env: &Env, id: &str, rel: &str) -> Result<files::FileText, String> {
    let parts = places::safe_rel(rel)?;
    let (_, s) = get(env, id)?;
    files::read(&content_dir(&s)?, &parts)
}

// ---------------------------------------------------------------- ligar e desligar

#[derive(Debug, Clone, Serialize)]
pub struct Written {
    pub path: String,
    /// Cópia de segurança do arquivo como estava antes.
    pub backup: Option<String>,
}

fn write_config(env: &Env, path: &Path, revision: &str, edit: impl Fn(&str) -> Result<String, String>) -> Result<Written, String> {
    let (text, current) = config::read_text(path)?.unwrap_or((String::new(), MISSING.into()));
    if current != revision {
        return Err(format!("{} mudou desde a última leitura. Atualize a lista e tente de novo; nada foi gravado.", places::shown(env, path)));
    }
    let out = edit(&text)?;
    let backup = if out == text { None } else { config::replace(path, &out, &current, &backups(env))? };
    Ok(Written { path: places::shown(env, path), backup: backup.map(|b| places::plain(&b)) })
}

pub fn toggle(env: &Env, id: &str, ai: &str, enabled: bool, revision: &str) -> Result<Written, String> {
    let _busy = lock();
    let (_, s) = get(env, id)?;
    if !s.root.writable() {
        return Err(inventory::read_only(&s));
    }
    if !places::sees(ai, &s.root, &s.found.rel, s.found.depth) {
        return Err(format!("{} não lê esta pasta.", inventory::ai_name(ai)));
    }
    let home = &env.homes[s.root.home].dir;
    match ai {
        "claude" => {
            let path = match s.root.project.and_then(|p| env.projects.get(p)) {
                None => home.join(".claude").join("settings.json"),
                Some(project) => {
                    let path = project.dir.join(".claude").join("settings.local.json");
                    if fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) || !places::stays_inside(&project.dir, &path) {
                        return Err("O .claude/settings.local.json do projeto passa por um link; o app não grava nele.".into());
                    }
                    path
                }
            };
            write_config(env, &path, revision, |text| {
                if !enabled {
                    return config::set_override(text, &s.folder, Some("off"));
                }
                // Tirar a entrada basta, a não ser que outro arquivo também desligue.
                let without = config::set_override(text, &s.folder, None)?;
                let mut configs = inventory::load_configs(env);
                let slot = match s.root.project {
                    Some(p) => &mut configs.projects[p].local,
                    None => &mut configs.homes[s.root.home].claude,
                };
                slot.data = config::parse_json(&without);
                match inventory::claude_override(&configs, s.root.home, s.root.project, &s.folder).as_deref() {
                    None | Some("on") => Ok(without),
                    Some(_) => config::set_override(text, &s.folder, Some("on")),
                }
            })
        }
        "codex" => {
            let path = home.join(".codex").join("config.toml");
            write_config(env, &path, revision, |text| config::set_rule(text, &s.codex_paths(), &s.name(), enabled))
        }
        _ => Err(format!("{} não tem um jeito oficial e conferido de desligar uma skill.", inventory::ai_name(ai))),
    }
}

// ---------------------------------------------------------------- criar e editar

pub fn validate(text: &str, folder: &str) -> Vec<Problem> {
    let mut out = frontmatter::check(&frontmatter::parse(text), folder);
    if text.len() > MAX_TEXT {
        out.insert(0, frontmatter::error("O texto passa de 512 KB."));
    }
    out
}

fn accept(text: &str, folder: &str) -> Result<(), String> {
    match validate(text, folder).into_iter().find(|p| p.level == "error") {
        Some(p) => Err(p.text),
        None => Ok(()),
    }
}

/// Raiz onde o app pode escrever, conferida contra links que saem do projeto.
fn writable_root<'a>(env: &Env, roots: &'a [Root], id: &str) -> Result<&'a Root, String> {
    let root = roots.iter().find(|r| r.id == id && r.writable()).ok_or("Destino inválido.")?;
    if let Some(project) = root.project.and_then(|p| env.projects.get(p)) {
        if !project.dir.is_dir() {
            return Err("A pasta do projeto não existe.".into());
        }
        if !places::stays_inside(&project.dir, &root.dir) {
            return Err("A pasta de skills do projeto é um link para fora dele; o app não grava lá.".into());
        }
    }
    Ok(root)
}

fn absent(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err()
}

pub fn create(env: &Env, root_id: &str, name: &str, description: &str, body: &str) -> Result<String, String> {
    let _busy = lock();
    let name = name.trim();
    frontmatter::check_name(name)?;
    let text = frontmatter::compose(name, description, body);
    accept(&text, name)?;
    if body.trim().is_empty() {
        return Err("Escreva as instruções da skill.".into());
    }
    let roots = places::roots(env);
    let root = writable_root(env, &roots, root_id)?;
    let dir = root.dir.join(name);
    if !absent(&dir) {
        return Err(format!("Já existe {}. Escolha outro nome ou edite a que existe.", places::shown(env, &dir)));
    }
    let fail = |e: std::io::Error| format!("Não foi possível criar a skill: {e}");
    // Monta ao lado e troca o nome no fim: a IA nunca vê uma skill pela metade.
    let temp = root.dir.join(format!(".sheepdesk-{}", config::unique()));
    fs::create_dir_all(&temp).map_err(fail)?;
    let result = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp.join("SKILL.md"))
        .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|_| f.sync_all()))
        .map_err(fail)
        .and_then(|_| if absent(&dir) { fs::rename(&temp, &dir).map_err(fail) } else { Err("A pasta apareceu durante a criação; nada foi alterado.".into()) });
    if let Err(e) = result {
        let _ = fs::remove_dir_all(&temp);
        return Err(e);
    }
    Ok(format!("{root_id}|{name}"))
}

pub fn save(env: &Env, id: &str, text: &str, revision: &str) -> Result<Written, String> {
    let _busy = lock();
    let (roots, s) = get(env, id)?;
    inventory::editable(&s, &roots)?;
    let dir = content_dir(&s)?;
    let current = inventory::read_skill_md(&dir)?;
    // O editor da tela troca CRLF por LF; o arquivo continua no formato em que estava.
    let crlf = current.contains("\r\n") && !current.replace("\r\n", "").contains('\n');
    let text = if crlf { text.replace("\r\n", "\n").replace('\n', "\r\n") } else { text.to_string() };
    accept(&text, &s.folder)?;
    let path = dir.join("SKILL.md");
    let backup = config::replace(&path, &text, revision, &backups(env))?;
    Ok(Written { path: places::shown(env, &path), backup: backup.map(|b| places::plain(&b)) })
}

// ---------------------------------------------------------------- usar em outra IA

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SharePlan {
    pub mode: String,
    pub from: String,
    pub to: String,
    pub files: Vec<FileEntry>,
    pub bytes: u64,
    /// Arquivos com cara de segredo que ficam de fora.
    pub hidden: usize,
    /// Links de dentro da skill que ficam de fora.
    pub skipped_links: Vec<String>,
    /// Já existe algo no destino: `same` ou `different`.
    pub conflict: Option<&'static str>,
    pub seen_by: Vec<&'static str>,
    pub warnings: Vec<String>,
    /// Trava: aplicar só vale para exatamente o que foi mostrado.
    pub token: String,
}

struct Prepared {
    plan: SharePlan,
    source: PathBuf,
    dest: PathBuf,
    listing: Listing,
}

fn prepare(env: &Env, id: &str, target: &str, mode: &str) -> Result<Prepared, String> {
    let (roots, s) = get(env, id)?;
    let source = content_dir(&s)?;
    inventory::read_skill_md(&source)?;
    let root = writable_root(env, &roots, target)?;
    let link = match mode {
        "copy" => false,
        "link" if !env.links => return Err("Link simbólico não está disponível neste sistema; use a cópia.".into()),
        "link" if !s.root.writable() => return Err("Esta skill muda de pasta quando a origem atualiza; use a cópia.".into()),
        "link" => true,
        _ => return Err("Modo inválido.".into()),
    };
    let folder = s.folder.as_str();
    if places::safe_rel(folder).is_err() || folder.starts_with('.') || folder.eq_ignore_ascii_case("synced") {
        return Err("O nome da pasta desta skill não serve no destino.".into());
    }
    let dest = root.dir.join(folder);
    let dest_real = fs::canonicalize(&dest).ok();
    if dest == s.found.path || dest_real.as_ref() == Some(&source) {
        return Err("A skill já está nesse destino.".into());
    }
    if root.dir.starts_with(&source) || fs::canonicalize(&root.dir).is_ok_and(|r| r.starts_with(&source)) {
        return Err("O destino fica dentro da própria skill.".into());
    }
    let print = files::fingerprint(&source, &s.listing).ok_or("A skill é grande demais para copiar por aqui (limite de 2000 arquivos ou 50 MB).")?;
    let exists = !absent(&dest);
    let dest_print = if exists {
        let is_link = fs::symlink_metadata(&dest).is_ok_and(|m| m.is_symlink());
        if is_link { Some("link".to_string()) } else { files::fingerprint(&dest, &files::list(&dest)) }
    } else {
        None
    };
    let seen_by: Vec<&'static str> = AIS
        .into_iter()
        .filter(|ai| places::sees(ai, root, folder, 1) && (*ai != "gemini" || inventory::present(env, root.home, ai)))
        .collect();

    let mut warnings = Vec::new();
    let same_place = root.home == s.root.home && (s.root.project.is_none() || s.root.project == root.project);
    let already: Vec<&str> = seen_by
        .iter()
        .copied()
        .filter(|ai| same_place && places::sees(ai, &s.root, &s.found.rel, s.found.depth))
        .map(inventory::ai_name)
        .collect();
    if !already.is_empty() {
        warnings.push(format!("{} já lê a skill de onde ela está e passará a ver duas com o mesmo nome.", inventory::join(&already)));
    }
    if link {
        warnings.push("O link aponta para a skill original: editar uma muda a outra, e remover a original quebra o link.".into());
        if root.project.is_some() && root.project != s.root.project {
            warnings.push("O link leva a uma pasta desta máquina; se for para o Git, não funciona para outras pessoas.".into());
        }
    }
    let scripts = s.listing.files.iter().filter(|f| f.script).count();
    if scripts > 0 {
        warnings.push(format!("Inclui {scripts} {} que a IA pode executar.", if scripts == 1 { "script" } else { "scripts" }));
    }
    let files: Vec<FileEntry> = if link { Vec::new() } else { s.listing.files.iter().filter(|f| !f.link).cloned().collect() };
    let mut token = Sha256::new();
    for part in [id, target, mode, &print, &dest_print.clone().unwrap_or_default(), if exists { "1" } else { "0" }] {
        token.update((part.len() as u64).to_le_bytes());
        token.update(part.as_bytes());
    }
    let plan = SharePlan {
        mode: mode.into(),
        from: places::shown(env, &source),
        to: places::shown(env, &dest),
        bytes: files.iter().map(|f| f.size).sum(),
        files,
        hidden: if link { 0 } else { s.listing.hidden },
        skipped_links: if link { Vec::new() } else { s.listing.files.iter().filter(|f| f.link).map(|f| f.path.clone()).collect() },
        conflict: exists.then(|| if dest_print.as_ref() == Some(&print) { "same" } else { "different" }),
        seen_by,
        warnings,
        token: hex(&token.finalize()),
    };
    Ok(Prepared { plan, source, dest, listing: s.listing })
}

pub fn share_plan(env: &Env, id: &str, target: &str, mode: &str) -> Result<SharePlan, String> {
    prepare(env, id, target, mode).map(|p| p.plan)
}

#[derive(Debug, Clone, Serialize)]
pub struct Shared {
    pub id: String,
    /// Item da lixeira com o que estava no destino, quando houve substituição.
    pub replaced: Option<String>,
}

pub fn share_apply(env: &Env, id: &str, target: &str, mode: &str, token: &str, overwrite: bool) -> Result<Shared, String> {
    let _busy = lock();
    let p = prepare(env, id, target, mode)?;
    if p.plan.token != token {
        return Err("A skill ou o destino mudou depois da prévia. Confira de novo; nada foi gravado.".into());
    }
    if p.plan.conflict.is_some() && !overwrite {
        return Err("Já existe uma skill com esse nome no destino.".into());
    }
    let fail = |e: std::io::Error| format!("Não foi possível gravar: {e}");
    let parent = p.dest.parent().ok_or("Destino inválido.")?;
    let temp = parent.join(format!(".sheepdesk-{}", config::unique()));
    fs::create_dir_all(parent).map_err(fail)?;
    let made = if mode == "link" { files::make_link(&p.source, &temp).map_err(fail) } else { files::copy_listed(&p.source, &temp, &p.listing) };
    let clean = || {
        let _ = files::remove_link(&temp).or_else(|_| fs::remove_dir_all(&temp));
    };
    if let Err(e) = made {
        clean();
        return Err(e);
    }
    let folder = p.dest.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut replaced = None;
    if p.plan.conflict.is_some() {
        match discard(env, target, &folder, &p.dest, "substituida") {
            Ok(item) => replaced = Some(item),
            Err(e) => {
                clean();
                return Err(e);
            }
        }
    }
    if !absent(&p.dest) {
        clean();
        return Err("O destino apareceu durante a cópia; nada foi alterado.".into());
    }
    if let Err(e) = fs::rename(&temp, &p.dest) {
        clean();
        // Devolve o que estava lá.
        if let Some(item) = &replaced {
            let _ = put_back(env, item);
        }
        return Err(fail(e));
    }
    Ok(Shared { id: format!("{target}|{folder}"), replaced })
}

// ---------------------------------------------------------------- lixeira

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrashItem {
    pub id: String,
    pub name: String,
    pub root_id: String,
    pub rel: String,
    /// Caminho de origem, só para mostrar.
    pub path: String,
    pub removed_at: i64,
    /// `removida` ou `substituida`.
    pub reason: String,
    /// Destino, quando o item era um link.
    pub link: Option<String>,
}

fn trash_dir(env: &Env) -> PathBuf {
    env.store.join("lixeira")
}

fn trash_item(env: &Env, id: &str) -> Result<(PathBuf, TrashItem), String> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return Err("Item inválido.".into());
    }
    let dir = trash_dir(env).join(id);
    let raw = fs::read_to_string(dir.join("item.json")).map_err(|_| "Esse item não está mais na lixeira.")?;
    let item: TrashItem = serde_json::from_str(&raw).map_err(|_| "O registro desse item está danificado.")?;
    if item.id != id {
        return Err("O registro desse item está danificado.".into());
    }
    Ok((dir, item))
}

/// Move uma skill (ou só o link) para a lixeira. O registro é gravado antes de mover.
fn discard(env: &Env, root_id: &str, rel: &str, path: &Path, reason: &str) -> Result<String, String> {
    let fail = |e: std::io::Error| format!("Não foi possível usar a lixeira do app; nada foi removido: {e}");
    let is_link = fs::symlink_metadata(path).map_err(fail)?.is_symlink();
    let id = config::unique();
    let dir = trash_dir(env).join(&id);
    fs::create_dir_all(&dir).map_err(fail)?;
    config::private(&trash_dir(env), true);
    let link = if is_link { Some(fs::read_link(path).map_err(fail)?.to_string_lossy().into_owned()) } else { None };
    let item = TrashItem {
        id: id.clone(),
        name: rel.rsplit('/').next().unwrap_or(rel).to_string(),
        root_id: root_id.into(),
        rel: rel.into(),
        path: places::shown(env, path),
        removed_at: crate::now(),
        reason: reason.into(),
        link,
    };
    let result = serde_json::to_string_pretty(&item)
        .map_err(|e| e.to_string())
        .and_then(|json| fs::write(dir.join("item.json"), json).map_err(fail))
        .and_then(|_| if is_link { files::remove_link(path).map_err(fail) } else { files::move_dir(path, &dir.join("skill")) });
    match result {
        Ok(()) => Ok(id),
        Err(e) => {
            // Se a cópia ficou completa, ela não pode ser apagada.
            if absent(&dir.join("skill")) {
                let _ = fs::remove_dir_all(&dir);
            }
            Err(e)
        }
    }
}

pub fn remove(env: &Env, id: &str) -> Result<TrashItem, String> {
    let _busy = lock();
    let (_, s) = get(env, id)?;
    if !matches!(s.root.origin, Origin::User | Origin::Project) {
        return Err(inventory::read_only(&s));
    }
    let item = discard(env, &s.root.id, &s.found.rel, &s.found.path, "removida")?;
    trash_item(env, &item).map(|(_, i)| i)
}

pub fn trash(env: &Env) -> Vec<TrashItem> {
    let mut out: Vec<TrashItem> = fs::read_dir(trash_dir(env))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| trash_item(env, &e.file_name().to_string_lossy()).ok())
        .map(|(_, item)| item)
        .collect();
    out.sort_by(|a, b| b.id.cmp(&a.id));
    out
}

fn put_back(env: &Env, id: &str) -> Result<TrashItem, String> {
    let (dir, item) = trash_item(env, id)?;
    let roots = places::roots(env);
    let stored = dir.join("skill");
    let root = writable_root(env, &roots, &item.root_id)
        .map_err(|_| format!("O lugar de origem não existe mais no app. Os arquivos estão em {}", places::plain(&stored)))?;
    let parts = places::safe_rel(&item.rel)?;
    if parts.iter().any(|p| p.starts_with('.')) {
        return Err("O registro desse item está danificado.".into());
    }
    let dest = files::dir_of(&root.dir, &parts);
    if !absent(&dest) {
        return Err(format!("Já existe outra skill em {}. Remova ou renomeie a atual antes de restaurar.", places::shown(env, &dest)));
    }
    let parent = dest.parent().ok_or("Destino inválido.")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    if !places::stays_inside(&root.dir, parent) {
        return Err("O destino passa por um link para fora da pasta de skills.".into());
    }
    match &item.link {
        Some(target) => files::make_link(Path::new(target), &dest).map_err(|e| format!("Não foi possível recriar o link: {e}"))?,
        None => files::move_dir(&stored, &dest)?,
    }
    let _ = fs::remove_dir_all(&dir);
    Ok(item)
}

pub fn restore(env: &Env, id: &str) -> Result<TrashItem, String> {
    let _busy = lock();
    put_back(env, id)
}

pub fn purge(env: &Env, id: &str) -> Result<(), String> {
    let _busy = lock();
    let (dir, _) = trash_item(env, id)?;
    fs::remove_dir_all(dir).map_err(|e| format!("Não foi possível apagar: {e}"))
}
