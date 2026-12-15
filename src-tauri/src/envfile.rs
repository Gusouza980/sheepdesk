//! Arquivos `.env` do projeto: achar, criar a partir do exemplo e editar.

use crate::{blocking, App};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::State;

const LIMIT: u64 = 1024 * 1024;
/// Terminações que marcam um arquivo de exemplo, em ordem de preferência.
const EXAMPLES: [&str; 4] = [".example", ".sample", ".dist", ".template"];
const SKIP: [&str; 6] = ["node_modules", "vendor", "target", "dist", "build", "storage"];

#[derive(Serialize, Debug, PartialEq)]
pub struct EnvFile {
    /// Relativo à pasta do projeto, com `/`.
    pub path: String,
    pub exists: bool,
    pub example: Option<String>,
    /// Variáveis do exemplo que o arquivo não define.
    pub missing: Vec<String>,
    pub dismissed: bool,
}

fn is_env_name(name: &str) -> bool {
    name == ".env" || name.starts_with(".env.") || name.ends_with(".env")
}

/// Separa `x.env.example` em (`x.env`, posição da terminação).
fn example_of(name: &str) -> Option<(&str, usize)> {
    EXAMPLES.iter().enumerate().find_map(|(i, end)| name.strip_suffix(end).filter(|n| is_env_name(n)).map(|n| (n, i)))
}

/// Só aceita um `.env` dentro da pasta do projeto, sem atalhos para fora.
fn resolve(root: &Path, file: &str) -> Result<PathBuf, String> {
    let parts: Vec<&str> = file.split('/').collect();
    let inside = parts.iter().all(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains(['\\', ':']));
    if !inside || !parts.last().is_some_and(|n| is_env_name(n)) {
        return Err("Arquivo .env inválido".into());
    }
    let mut path = root.to_path_buf();
    for part in parts {
        path.push(part);
        if path.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!("`{file}` passa por um link simbólico; edite pelo terminal."));
        }
    }
    Ok(path)
}

/// Texto com quebras de linha `\n` e se o arquivo usava `\r\n`.
fn read_text(path: &Path) -> Result<(String, bool), String> {
    let size = path.metadata().map_err(|e| format!("Não foi possível ler o arquivo: {e}"))?.len();
    if size > LIMIT {
        return Err("O arquivo é grande demais para editar aqui".into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("Não foi possível ler o arquivo: {e}"))?;
    let windows = text.contains("\r\n");
    Ok((text.replace("\r\n", "\n"), windows))
}

fn keys(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim_start_matches('\u{feff}').trim();
            let (key, _) = line.strip_prefix("export ").unwrap_or(line).split_once('=')?;
            let key = key.trim();
            let valid = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
            valid.then_some(key)
        })
        .collect()
}

/// Os `.env` da raiz e das subpastas imediatas, existentes ou só com exemplo.
pub fn scan(root: &Path) -> Vec<EnvFile> {
    let mut folders = vec![String::new()];
    let entries = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten();
    for entry in entries(root) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().is_ok_and(|t| t.is_dir()) && !name.starts_with('.') && !SKIP.contains(&name.as_str()) {
            folders.push(format!("{name}/"));
        }
    }
    folders.sort();

    let mut all = Vec::new();
    for folder in folders {
        // nome do .env -> (existe, melhor exemplo)
        let mut found: BTreeMap<String, (bool, Option<(usize, String)>)> = BTreeMap::new();
        for entry in entries(&root.join(&folder)) {
            if !entry.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some((target, rank)) = example_of(&name) {
                let best = &mut found.entry(target.to_string()).or_default().1;
                if best.as_ref().is_none_or(|(current, _)| rank < *current) {
                    *best = Some((rank, name));
                }
            } else if is_env_name(&name) {
                found.entry(name).or_default().0 = true;
            }
        }
        for (name, (exists, example)) in found {
            let path = format!("{folder}{name}");
            let example = example.map(|(_, e)| format!("{folder}{e}"));
            let text = |relative: &str| read_text(&root.join(relative)).map(|(t, _)| t).unwrap_or_default();
            let missing = match (&example, exists) {
                (Some(example), true) => {
                    let (mine, model) = (text(&path), text(example));
                    let have = keys(&mine);
                    keys(&model).into_iter().filter(|k| !have.contains(k)).map(String::from).collect()
                }
                _ => Vec::new(),
            };
            all.push(EnvFile { path, exists, example, missing, dismissed: false });
        }
    }
    all
}

/// Cria o arquivo (nunca substitui um que já existe).
fn create(root: &Path, file: &str, from_example: bool) -> Result<(), String> {
    let path = resolve(root, file)?;
    let content = if from_example {
        let example = scan(root)
            .into_iter()
            .find(|f| f.path == file)
            .and_then(|f| f.example)
            .ok_or("Não há um arquivo de exemplo para este .env")?;
        std::fs::read(root.join(example)).map_err(|e| format!("Não foi possível ler o exemplo: {e}"))?
    } else {
        Vec::new()
    };
    let mut target = std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("`{file}` já existe"),
        _ => format!("Não foi possível criar `{file}`: {e}"),
    })?;
    target.write_all(&content).map_err(|e| format!("Não foi possível gravar `{file}`: {e}"))
}

/// Grava o texto. `base` é o que foi lido: se o arquivo mudou depois, nada é gravado.
fn save(root: &Path, file: &str, content: &str, base: Option<&str>) -> Result<(), String> {
    let path = resolve(root, file)?;
    let (current, windows) = read_text(&path)?;
    if base.is_some_and(|b| b != current) {
        return Err(CHANGED.into());
    }
    let content = content.replace("\r\n", "\n");
    let content = if windows { content.replace('\n', "\r\n") } else { content };
    std::fs::write(&path, content).map_err(|e| format!("Não foi possível gravar `{file}`: {e}"))
}

pub const CHANGED: &str = "O arquivo mudou fora do SheepDesk.";

impl App {
    fn env_root(&self, id: i64) -> Result<PathBuf, String> {
        Ok(PathBuf::from(self.load(&self.project(id)?, false)?.location.host_dir))
    }
}

#[tauri::command]
pub async fn env_files(app: State<'_, App>, id: i64) -> Result<Vec<EnvFile>, String> {
    blocking(app, move |a| {
        let mut files = scan(&a.env_root(id)?);
        let dismissed = crate::db::dismissed_env(&a.db.lock().unwrap(), id)?;
        for f in &mut files {
            f.dismissed = !f.exists && dismissed.contains(&f.path);
        }
        Ok(files)
    })
    .await
}

#[tauri::command]
pub async fn env_read(app: State<'_, App>, id: i64, file: String) -> Result<String, String> {
    blocking(app, move |a| read_text(&resolve(&a.env_root(id)?, &file)?).map(|(text, _)| text)).await
}

#[tauri::command]
pub async fn env_create(app: State<'_, App>, id: i64, file: String, from_example: bool) -> Result<(), String> {
    blocking(app, move |a| {
        create(&a.env_root(id)?, &file, from_example)?;
        let _ = crate::db::set_env_dismissed(&a.db.lock().unwrap(), id, &file, false);
        // O compose lê o .env: o que estava em cache ficou velho.
        a.cache.lock().unwrap().remove(&id);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn env_dismiss(app: State<'_, App>, id: i64, file: String, dismissed: bool) -> Result<(), String> {
    blocking(app, move |a| {
        resolve(&a.env_root(id)?, &file)?;
        crate::db::set_env_dismissed(&a.db.lock().unwrap(), id, &file, dismissed)
    })
    .await
}

#[tauri::command]
pub async fn env_save(app: State<'_, App>, id: i64, file: String, content: String, base: Option<String>) -> Result<(), String> {
    blocking(app, move |a| {
        save(&a.env_root(id)?, &file, &content, base.as_deref())?;
        a.cache.lock().unwrap().remove(&id);
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cria_do_exemplo_e_nunca_sobrescreve_sem_querer() {
        let root = std::env::temp_dir().join(format!("sheepdesk-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("api")).unwrap();
        std::fs::create_dir_all(root.join("vendor")).unwrap();
        std::fs::write(root.join(".env.example"), "# nota\r\nAPP_NAME=x\r\nexport DB_HOST=db\r\n").unwrap();
        std::fs::write(root.join("api/app.env.dist"), "A=1\n").unwrap();
        std::fs::write(root.join("vendor/.env.example"), "A=1\n").unwrap();

        let found = scan(&root);
        assert_eq!(found.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), [".env", "api/app.env"]);
        assert!(!found[0].exists && found[0].example.as_deref() == Some(".env.example"));

        create(&root, ".env", true).unwrap();
        assert!(create(&root, ".env", true).is_err());
        let (text, windows) = read_text(&root.join(".env")).unwrap();
        assert!(windows && text.starts_with("# nota\nAPP_NAME=x\n"));

        // grava mantendo CRLF e recusa se o arquivo mudou por fora
        save(&root, ".env", "APP_NAME=y\n", Some(&text)).unwrap();
        assert_eq!(std::fs::read_to_string(root.join(".env")).unwrap(), "APP_NAME=y\r\n");
        assert_eq!(save(&root, ".env", "Z=1\n", Some(&text)), Err(CHANGED.to_string()));
        assert_eq!(scan(&root)[0].missing, ["DB_HOST"]);

        for bad in ["../.env", "a/../../.env", "/etc/x.env", "C:/x.env", "compose.yaml", r"a\..\.env"] {
            assert!(resolve(&root, bad).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
