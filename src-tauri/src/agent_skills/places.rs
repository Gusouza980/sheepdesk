//! Onde cada IA procura skills e quais dessas pastas o app pode alterar. Todo id que vem da tela é
//! resolvido aqui: a pasta precisa ser uma das conhecidas e o caminho não pode sair dela.

use serde::Serialize;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const AIS: [&str; 4] = ["claude", "codex", "cursor", "gemini"];
/// Skills embutidas do Codex que o Cursor ignora quando lê `.codex/skills`.
const CODEX_BUNDLED: [&str; 6] = ["imagegen", "openai-docs", "opneai-docs", "plugin-creator", "skill-creator", "skill-installer"];
const MAX_DEPTH: usize = 4;
const MAX_SKILLS: usize = 3000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Claude,
    /// `.agents/skills`, a pasta comum lida por Codex, Cursor e Gemini.
    Agents,
    Codex,
    Cursor,
    Gemini,
}

impl Tool {
    pub fn id(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Agents => "agents",
            Tool::Codex => "codex",
            Tool::Cursor => "cursor",
            Tool::Gemini => "gemini",
        }
    }

    fn folder(self) -> &'static str {
        match self {
            Tool::Claude => ".claude",
            Tool::Agents => ".agents",
            Tool::Codex => ".codex",
            Tool::Cursor => ".cursor",
            Tool::Gemini => ".gemini",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    User,
    Project,
    Plugin,
    Synced,
    System,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plugin {
    /// `nome@marketplace`, a chave usada pelas IAs nas configurações.
    pub key: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct Home {
    pub dir: PathBuf,
    /// Vazio na pasta do próprio sistema; `WSL Ubuntu (ana)` nas outras.
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct Proj {
    pub id: i64,
    pub name: String,
    pub dir: PathBuf,
    /// Índice do home cujas configurações valem para o projeto.
    pub home: usize,
}

#[derive(Debug, Clone)]
pub struct Env {
    pub homes: Vec<Home>,
    pub projects: Vec<Proj>,
    /// Pasta do app para lixeira e cópias de segurança.
    pub store: PathBuf,
    /// O sistema permite link simbólico sem privilégio.
    pub links: bool,
    /// Pastas da máquina toda, só leitura: `(ferramenta, pasta)`.
    pub machine: Vec<(Tool, PathBuf)>,
}

#[derive(Debug, Clone)]
pub struct Root {
    pub id: String,
    pub home: usize,
    pub project: Option<usize>,
    pub tool: Tool,
    pub origin: Origin,
    pub dir: PathBuf,
    pub plugin: Option<Plugin>,
}

impl Root {
    pub fn writable(&self) -> bool {
        matches!(self.origin, Origin::User | Origin::Project)
    }
}

/// `\\?\C:\x` e `\\?\UNC\srv\x` voltam à forma que as IAs e o usuário conhecem.
pub fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
}

/// O caminho como a IA o vê: dentro da distro quando o home é do WSL.
pub fn agent_path(path: &Path) -> String {
    let text = plain(path);
    crate::runner::parse_unc(&text).map_or(text, |(_, linux)| linux)
}

/// O caminho para mostrar na tela, com `~` no lugar do home.
pub fn shown(env: &Env, path: &Path) -> String {
    let path = Path::new(&plain(path)).to_path_buf();
    for home in &env.homes {
        if let Ok(rest) = path.strip_prefix(&home.dir) {
            let rest = rest.to_string_lossy().replace('\\', "/");
            return if home.label.is_empty() { format!("~/{rest}") } else { format!("{}: ~/{rest}", home.label) };
        }
    }
    plain(&path)
}

/// Resolve links do trecho que já existe e confere se tudo continua dentro de `base`.
pub fn stays_inside(base: &Path, path: &Path) -> bool {
    let Ok(base) = fs::canonicalize(base) else { return false };
    let mut existing = path;
    loop {
        match fs::symlink_metadata(existing) {
            Ok(_) => return fs::canonicalize(existing).is_ok_and(|real| real.starts_with(&base)),
            Err(_) => match existing.parent() {
                Some(parent) => existing = parent,
                None => return false,
            },
        }
    }
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.') && e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn newest(dirs: Vec<PathBuf>) -> Option<PathBuf> {
    dirs.into_iter().max_by_key(|d| fs::metadata(d).and_then(|m| m.modified()).ok())
}

/// Pastas de skills de um plugin do Claude Code: a padrão e as do manifesto, sem sair do plugin.
fn claude_plugin_dirs(plugin: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![plugin.join("skills")];
    let manifest = fs::read_to_string(plugin.join(".claude-plugin").join("plugin.json")).unwrap_or_default();
    let manifest: serde_json::Value = serde_json::from_str(&manifest).unwrap_or_default();
    let listed = match manifest.get("skills") {
        Some(serde_json::Value::String(one)) => vec![one.clone()],
        Some(serde_json::Value::Array(many)) => many.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    };
    for rel in listed {
        let rel = Path::new(rel.trim_start_matches("./")).to_path_buf();
        let dir = plugin.join(&rel);
        if rel.components().all(|c| matches!(c, Component::Normal(_))) && !rel.as_os_str().is_empty() && !dirs.contains(&dir) && stays_inside(plugin, &dir) {
            dirs.push(dir);
        }
    }
    dirs
}

fn installed_claude_plugins(home: &Path) -> Vec<(Plugin, PathBuf)> {
    let base = home.join(".claude").join("plugins");
    let mut out = Vec::new();
    let raw = fs::read_to_string(base.join("installed_plugins.json")).unwrap_or_default();
    let raw: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
    if let Some(plugins) = raw.get("plugins").and_then(|p| p.as_object()) {
        for (key, installs) in plugins {
            let name = key.split('@').next().unwrap_or(key).to_string();
            // Vale a pasta do cache pelo nome: o caminho gravado pode ser de outro sistema (WSL).
            let paths = installs.as_array().into_iter().flatten().filter_map(|i| i.get("installPath")?.as_str());
            let mut seen = Vec::new();
            for path in paths {
                let tail: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
                let Some([market, plugin, version]) = tail.last_chunk::<3>() else { continue };
                if [market, plugin, version].iter().any(|s| **s == "..") {
                    continue;
                }
                let dir = base.join("cache").join(market).join(plugin).join(version);
                if !seen.contains(&dir) && dir.is_dir() {
                    seen.push(dir.clone());
                    out.push((Plugin { key: key.clone(), name: name.clone() }, dir));
                }
            }
        }
    }
    for bucket in subdirs(&base.join("synced")) {
        for dir in subdirs(&bucket) {
            let name = file_name(&dir);
            out.push((Plugin { key: format!("{name}@claude.ai"), name }, dir));
        }
    }
    out
}

/// `cache/<marketplace>/<plugin>/<versão>`: fica a versão mais nova de cada plugin.
fn cached_plugins(base: &Path) -> Vec<(Plugin, PathBuf)> {
    let mut out: Vec<(Plugin, PathBuf)> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    for market in subdirs(base) {
        // Primeiro a pasta com nome: a numérica costuma ser a mesma versão repetida.
        let mut plugins = subdirs(&market);
        plugins.sort_by_key(|p| file_name(p).bytes().all(|b| b.is_ascii_digit()));
        for plugin in plugins {
            let Some(dir) = newest(subdirs(&plugin)) else { continue };
            // O Cursor guarda a mesma versão pelo nome e pelo número do plugin.
            let version = PathBuf::from(file_name(&market)).join(file_name(&dir));
            if seen.contains(&version) {
                continue;
            }
            let mut name = file_name(&plugin);
            for folder in [".cursor-plugin", ".codex-plugin", ".claude-plugin"] {
                let raw = fs::read_to_string(dir.join(folder).join("plugin.json")).unwrap_or_default();
                let raw: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
                if let Some(n) = raw.get("name").and_then(|n| n.as_str()) {
                    name = n.to_string();
                    break;
                }
            }
            seen.push(version);
            out.push((Plugin { key: format!("{name}@{}", file_name(&market)), name }, dir));
        }
    }
    out
}

/// Todas as pastas onde as IAs procuram skills, existam ou não.
pub fn roots(env: &Env) -> Vec<Root> {
    let mut out: Vec<Root> = Vec::new();
    for (h, home) in env.homes.iter().enumerate() {
        let mut push = |id: String, tool: Tool, origin: Origin, dir: PathBuf, plugin: Option<Plugin>| {
            out.push(Root { id: format!("h{h}:{id}"), home: h, project: None, tool, origin, dir, plugin });
        };
        for tool in [Tool::Claude, Tool::Agents, Tool::Codex, Tool::Cursor, Tool::Gemini] {
            push(tool.id().into(), tool, Origin::User, home.dir.join(tool.folder()).join("skills"), None);
        }
        for (i, bucket) in subdirs(&home.dir.join(".claude").join("skills").join("synced")).into_iter().enumerate() {
            push(format!("synced{i}"), Tool::Claude, Origin::Synced, bucket, None);
        }
        push("codex-system".into(), Tool::Codex, Origin::System, home.dir.join(".codex").join("skills").join(".system"), None);
        push("cursor-system".into(), Tool::Cursor, Origin::System, home.dir.join(".cursor").join("skills-cursor"), None);
        for (i, (plugin, dir)) in installed_claude_plugins(&home.dir).into_iter().enumerate() {
            for (j, skills) in claude_plugin_dirs(&dir).into_iter().enumerate() {
                push(format!("claude-plugin{i}.{j}"), Tool::Claude, Origin::Plugin, skills, Some(plugin.clone()));
            }
        }
        for (tool, folder) in [(Tool::Codex, ".codex"), (Tool::Cursor, ".cursor")] {
            let cache = home.dir.join(folder).join("plugins").join("cache");
            for (i, (plugin, dir)) in cached_plugins(&cache).into_iter().enumerate() {
                push(format!("{}-plugin{i}", tool.id()), tool, Origin::Plugin, dir.join("skills"), Some(plugin));
            }
        }
    }
    for (i, (tool, dir)) in env.machine.iter().enumerate() {
        out.push(Root { id: format!("m{i}"), home: 0, project: None, tool: *tool, origin: Origin::System, dir: dir.clone(), plugin: None });
    }
    for (p, project) in env.projects.iter().enumerate() {
        // Projeto cadastrado no próprio home: as pastas são as do usuário, já listadas.
        if env.homes.iter().any(|h| h.dir == project.dir) {
            continue;
        }
        for tool in [Tool::Claude, Tool::Agents, Tool::Codex, Tool::Cursor, Tool::Gemini] {
            let dir = project.dir.join(tool.folder()).join("skills");
            // Um repositório de terceiros não pode apontar a pasta de skills para fora dele.
            if stays_inside(&project.dir, &dir) {
                out.push(Root { id: format!("p{}:{}", project.id, tool.id()), home: project.home, project: Some(p), tool, origin: Origin::Project, dir, plugin: None });
            }
        }
    }
    out
}

/// Uma skill encontrada: a pasta (ou o link) dentro de uma raiz conhecida.
#[derive(Debug, Clone)]
pub struct Found {
    /// Caminho relativo à raiz, sempre com `/`.
    pub rel: String,
    pub depth: usize,
    pub path: PathBuf,
    pub link: bool,
    /// Pasta real, com os links resolvidos. `None` se o link está quebrado.
    pub real: Option<PathBuf>,
}

pub fn find(root: &Root) -> Vec<Found> {
    let mut out = Vec::new();
    walk(root, &root.dir, "", 1, &mut out);
    out
}

fn walk(root: &Root, dir: &Path, prefix: &str, depth: usize, out: &mut Vec<Found>) {
    let mut entries: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Ok(name) = entry.file_name().into_string() else { continue };
        let Ok(kind) = entry.file_type() else { continue };
        let synced = root.tool == Tool::Claude && root.writable() && depth == 1 && name.eq_ignore_ascii_case("synced");
        if name.starts_with('.') || name.contains('|') || synced || out.len() >= MAX_SKILLS {
            continue;
        }
        let path = entry.path();
        let rel = format!("{prefix}{name}");
        if kind.is_symlink() {
            let real = fs::canonicalize(&path).ok();
            // Link para arquivo solto não é skill; link quebrado aparece como problema.
            if real.as_ref().is_none_or(|r| r.is_dir() && fs::symlink_metadata(r.join("SKILL.md")).is_ok()) {
                out.push(Found { rel, depth, path, link: true, real });
            }
        } else if kind.is_dir() {
            if fs::symlink_metadata(path.join("SKILL.md")).is_ok() {
                let real = fs::canonicalize(&path).ok();
                out.push(Found { rel, depth, path, link: false, real });
            } else if depth < MAX_DEPTH {
                walk(root, &path, &format!("{rel}/"), depth + 1, out);
            }
        }
    }
}

/// As pastas conhecidas com links resolvidos: o conteúdo só é aberto dentro delas.
pub fn known_dirs(roots: &[Root]) -> Vec<PathBuf> {
    roots.iter().filter_map(|r| fs::canonicalize(&r.dir).ok()).collect()
}

pub fn is_known(known: &[PathBuf], path: &Path) -> bool {
    known.iter().any(|dir| path != dir && path.starts_with(dir))
}

/// Trecho relativo vindo da tela: só nomes comuns, sem `..`, raiz, unidade ou fluxo do NTFS.
pub fn safe_rel(rel: &str) -> Result<Vec<&str>, String> {
    let parts: Vec<&str> = rel.split('/').collect();
    let ok = parts.iter().all(|p| {
        !p.is_empty()
            && !p.contains(['\\', ':', '\0'])
            && matches!(Path::new(p).components().collect::<Vec<_>>()[..], [Component::Normal(_)])
    });
    if ok { Ok(parts) } else { Err(ts!("Caminho inválido.", "Invalid path.").into()) }
}

/// Transforma o id da tela na skill real, conferindo raiz, caminho e links.
pub fn locate(roots: &[Root], id: &str) -> Result<(Root, Found), String> {
    let gone = || ts!("Essa skill não existe mais. Atualize a lista.", "This skill no longer exists. Refresh the list.").to_string();
    let (root_id, rel) = id.split_once('|').ok_or(ts!("Skill inválida.", "Invalid skill."))?;
    let root = roots.iter().find(|r| r.id == root_id).ok_or_else(gone)?;
    let parts = safe_rel(rel)?;
    if parts.iter().any(|p| p.starts_with('.')) {
        return Err(ts!("Caminho inválido.", "Invalid path.").into());
    }
    let mut path = root.dir.clone();
    for (i, part) in parts.iter().enumerate() {
        path.push(part);
        let meta = fs::symlink_metadata(&path).map_err(|_| gone())?;
        if meta.is_symlink() && i + 1 < parts.len() {
            return Err(ts!("O caminho passa por um link; o app não segue.", "The path goes through a link; the app does not follow it.").into());
        }
    }
    let link = fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink());
    let real = fs::canonicalize(&path).ok();
    if !link && fs::symlink_metadata(path.join("SKILL.md")).is_err() {
        return Err(gone());
    }
    Ok((root.clone(), Found { rel: rel.to_string(), depth: parts.len(), path, link, real }))
}

/// A IA procura skills nesta posição? (Não diz se ela está ligada.)
pub fn sees(ai: &str, root: &Root, rel: &str, depth: usize) -> bool {
    let folder = rel.rsplit('/').next().unwrap_or(rel);
    if root.origin == Origin::Plugin {
        return root.tool.id() == ai;
    }
    if root.origin == Origin::System {
        return match ai {
            "claude" => root.tool == Tool::Claude && depth == 1,
            _ => root.tool.id() == ai,
        };
    }
    match ai {
        // Só o primeiro nível, e só a pasta dele: não lê `.agents/skills`.
        "claude" => root.tool == Tool::Claude && depth == 1,
        "codex" => matches!(root.tool, Tool::Agents | Tool::Codex),
        "cursor" => match root.tool {
            Tool::Codex => !CODEX_BUNDLED.contains(&folder),
            Tool::Gemini => false,
            _ => true,
        },
        "gemini" => matches!(root.tool, Tool::Agents | Tool::Gemini),
        _ => false,
    }
}

/// Pasta oficial em que uma skill nova deve ficar para a IA enxergar.
pub fn home_of(ai: &str) -> Option<Tool> {
    match ai {
        "claude" => Some(Tool::Claude),
        "codex" => Some(Tool::Agents),
        "cursor" => Some(Tool::Cursor),
        "gemini" => Some(Tool::Gemini),
        _ => None,
    }
}
