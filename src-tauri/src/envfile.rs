//! Arquivos `.env` do projeto: achar, criar a partir do exemplo e editar.

use crate::{blocking, App};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::State;

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS env_presets (
        id INTEGER PRIMARY KEY,
        project_id INTEGER NOT NULL,
        file TEXT NOT NULL,
        name TEXT NOT NULL,
        content TEXT NOT NULL,
        updated_at INTEGER NOT NULL,
        UNIQUE (project_id, file, name)
    );";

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

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct EnvDiffEntry {
    pub key: String,
    pub current: Option<String>,
    pub example: Option<String>,
    pub status: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct EnvPreset {
    pub id: i64,
    pub name: String,
    pub file: String,
    pub content: String,
    pub updated_at: i64,
}

fn is_env_name(name: &str) -> bool {
    name == ".env" || name.starts_with(".env.") || name.ends_with(".env")
}

/// Separa `x.env.example` em (`x.env`, posição da terminação).
fn example_of(name: &str) -> Option<(&str, usize)> {
    EXAMPLES.iter().enumerate().find_map(|(i, end)| name.strip_suffix(end).filter(|n| is_env_name(n)).map(|n| (n, i)))
}

/// Só aceita um `.env` dentro da pasta do projeto, sem atalhos para fora.
pub(crate) fn resolve(root: &Path, file: &str) -> Result<PathBuf, String> {
    let parts: Vec<&str> = file.split('/').collect();
    let inside = parts.iter().all(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains(['\\', ':']));
    if !inside || !parts.last().is_some_and(|n| is_env_name(n)) {
        return Err(ts!("Arquivo .env inválido", "Invalid .env file").into());
    }
    let mut path = root.to_path_buf();
    for part in parts {
        path.push(part);
        if path.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(tr!("`{file}` passa por um link simbólico; edite pelo terminal.", "`{file}` goes through a symbolic link; edit it in the terminal."));
        }
    }
    Ok(path)
}

/// Texto com quebras de linha `\n` e se o arquivo usava `\r\n`.
pub(crate) fn read_text(path: &Path) -> Result<(String, bool), String> {
    let size = path.metadata().map_err(|e| tr!("Não foi possível ler o arquivo: {e}", "Could not read the file: {e}"))?.len();
    if size > LIMIT {
        return Err(ts!("O arquivo é grande demais para editar aqui", "The file is too large to edit here").into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| tr!("Não foi possível ler o arquivo: {e}", "Could not read the file: {e}"))?;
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

/// Extrai pares `(chave, valor)` ignorando comentários `#` e linhas vazias, aceitando `export ` e mantendo a última ocorrência de cada chave.
pub fn parse_pairs(text: &str) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for line in text.lines() {
        let trimmed = line.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let body = trimmed
            .strip_prefix("export ")
            .or_else(|| trimmed.strip_prefix("export\t"))
            .unwrap_or(trimmed);
        let Some((raw_key, raw_val)) = body.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        let valid = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
        if !valid {
            continue;
        }
        let val = raw_val.trim().to_string();
        if let Some(&pos) = index.get(key) {
            pairs[pos].1 = val;
        } else {
            index.insert(key.to_string(), pairs.len());
            pairs.push((key.to_string(), val));
        }
    }
    pairs
}

fn diff_pairs(current_text: &str, example_text: &str) -> Vec<EnvDiffEntry> {
    let current = parse_pairs(current_text);
    let example = parse_pairs(example_text);
    let cur_map: HashMap<&str, &str> = current.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let ex_keys: HashSet<&str> = example.iter().map(|(k, _)| k.as_str()).collect();

    let mut entries = Vec::with_capacity(example.len() + current.len());
    for (key, ex_val) in &example {
        let entry = match cur_map.get(key.as_str()) {
            None => EnvDiffEntry {
                key: key.clone(),
                current: None,
                example: Some(ex_val.clone()),
                status: "missing".into(),
            },
            Some(&cur_val) if cur_val == ex_val => EnvDiffEntry {
                key: key.clone(),
                current: Some(cur_val.to_string()),
                example: Some(ex_val.clone()),
                status: "same".into(),
            },
            Some(&cur_val) => EnvDiffEntry {
                key: key.clone(),
                current: Some(cur_val.to_string()),
                example: Some(ex_val.clone()),
                status: "different".into(),
            },
        };
        entries.push(entry);
    }
    for (key, cur_val) in current {
        if !ex_keys.contains(key.as_str()) {
            entries.push(EnvDiffEntry {
                key,
                current: Some(cur_val),
                example: None,
                status: "extra".into(),
            });
        }
    }
    entries
}

fn diff_example(root: &Path, file: &str) -> Result<Vec<EnvDiffEntry>, String> {
    let target = resolve(root, file)?;
    let example = scan(root)
        .into_iter()
        .find(|f| f.path == file)
        .and_then(|f| f.example)
        .ok_or_else(|| ts!("Não há um arquivo de exemplo para este .env", "There is no example file for this .env").to_string())?;
    let (example_text, _) = read_text(&root.join(&example))?;
    let current_text = if target.exists() { read_text(&target)?.0 } else { String::new() };
    Ok(diff_pairs(&current_text, &example_text))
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
    resolve(root, file)?;
    let content = if from_example {
        let example = scan(root)
            .into_iter()
            .find(|f| f.path == file)
            .and_then(|f| f.example)
            .ok_or(ts!("Não há um arquivo de exemplo para este .env", "There is no example file for this .env"))?;
        std::fs::read(root.join(example)).map_err(|e| tr!("Não foi possível ler o exemplo: {e}", "Could not read the example: {e}"))?
    } else {
        Vec::new()
    };
    create_with(root, file, &content)
}

/// Cria o arquivo com este conteúdo (nunca substitui um que já existe).
pub(crate) fn create_with(root: &Path, file: &str, content: &[u8]) -> Result<(), String> {
    let path = resolve(root, file)?;
    let mut target = std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => tr!("`{file}` já existe", "`{file}` already exists"),
        _ => tr!("Não foi possível criar `{file}`: {e}", "Could not create `{file}`: {e}"),
    })?;
    target.write_all(content).map_err(|e| tr!("Não foi possível gravar `{file}`: {e}", "Could not save `{file}`: {e}"))
}

/// Grava o texto. `base` é o que foi lido: se o arquivo mudou depois, nada é gravado.
pub(crate) fn save(root: &Path, file: &str, content: &str, base: Option<&str>) -> Result<(), String> {
    let path = resolve(root, file)?;
    let (current, windows) = read_text(&path)?;
    if base.is_some_and(|b| b != current) {
        return Err(CHANGED.into());
    }
    let content = content.replace("\r\n", "\n");
    let content = if windows { content.replace('\n', "\r\n") } else { content };
    std::fs::write(&path, content).map_err(|e| tr!("Não foi possível gravar `{file}`: {e}", "Could not save `{file}`: {e}"))
}

pub const CHANGED: crate::i18n::Msg = msg!("O arquivo mudou fora do SheepDesk.", "The file changed outside SheepDesk.");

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

fn db_err(e: rusqlite::Error) -> String {
    e.to_string()
}

pub fn forget_project(db: &Connection, project_id: i64) -> Result<(), String> {
    db.execute("DELETE FROM env_presets WHERE project_id = ?1", [project_id])
        .map(|_| ())
        .map_err(db_err)
}

fn list_presets(db: &Connection, project_id: i64, file: &str) -> Result<Vec<EnvPreset>, String> {
    let mut stmt = db
        .prepare(
            "SELECT id, name, file, content, updated_at
             FROM env_presets
             WHERE project_id = ?1 AND file = ?2
             ORDER BY name COLLATE NOCASE, id",
        )
        .map_err(db_err)?;
    let rows = stmt
        .query_map(params![project_id, file], |r| {
            Ok(EnvPreset {
                id: r.get(0)?,
                name: r.get(1)?,
                file: r.get(2)?,
                content: r.get(3)?,
                updated_at: r.get(4)?,
            })
        })
        .map_err(db_err)?;
    rows.collect::<Result<_, _>>().map_err(db_err)
}

fn save_preset(
    db: &Connection,
    project_id: i64,
    file: &str,
    name: &str,
    content: &str,
    updated_at: i64,
) -> Result<Vec<EnvPreset>, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ts!("Informe o nome do preset", "Enter the preset name").into());
    }
    if content.len() as u64 > LIMIT {
        return Err(ts!("O conteúdo do preset é grande demais", "The preset content is too large").into());
    }
    db.execute(
        "INSERT INTO env_presets (project_id, file, name, content, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (project_id, file, name) DO UPDATE SET
             content = excluded.content,
             updated_at = excluded.updated_at",
        params![project_id, file, name, content, updated_at],
    )
    .map_err(db_err)?;
    list_presets(db, project_id, file)
}

fn delete_preset(db: &Connection, preset_id: i64) -> Result<(), String> {
    db.execute("DELETE FROM env_presets WHERE id = ?1", [preset_id])
        .map(|_| ())
        .map_err(db_err)
}

fn get_preset_content(db: &Connection, project_id: i64, preset_id: i64) -> Result<String, String> {
    db.query_row(
        "SELECT content FROM env_presets WHERE id = ?1 AND project_id = ?2",
        params![preset_id, project_id],
        |r| r.get(0),
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => ts!("Preset não encontrado", "Preset not found").into(),
        other => other.to_string(),
    })
}

fn apply_preset_file(root: &Path, file: &str, content: &str) -> Result<(), String> {
    let path = resolve(root, file)?;
    let windows = if path.exists() { read_text(&path)?.1 } else { false };
    let normalized = content.replace("\r\n", "\n");
    let output = if windows { normalized.replace('\n', "\r\n") } else { normalized };
    std::fs::write(&path, output).map_err(|e| tr!("Não foi possível gravar `{file}`: {e}", "Could not save `{file}`: {e}"))
}

#[tauri::command]
pub async fn env_diff_example(app: State<'_, App>, id: i64, file: String) -> Result<Vec<EnvDiffEntry>, String> {
    blocking(app, move |a| diff_example(&a.env_root(id)?, &file)).await
}

#[tauri::command]
pub async fn env_presets(app: State<'_, App>, id: i64, file: String) -> Result<Vec<EnvPreset>, String> {
    blocking(app, move |a| {
        resolve(&a.env_root(id)?, &file)?;
        list_presets(&a.db.lock().unwrap(), id, &file)
    })
    .await
}

#[tauri::command]
pub async fn env_save_preset(
    app: State<'_, App>,
    id: i64,
    file: String,
    name: String,
    content: String,
) -> Result<Vec<EnvPreset>, String> {
    blocking(app, move |a| {
        resolve(&a.env_root(id)?, &file)?;
        save_preset(&a.db.lock().unwrap(), id, &file, &name, &content, crate::now())
    })
    .await
}

#[tauri::command]
pub async fn env_delete_preset(app: State<'_, App>, preset_id: i64) -> Result<(), String> {
    blocking(app, move |a| delete_preset(&a.db.lock().unwrap(), preset_id)).await
}

#[tauri::command]
pub async fn env_apply_preset(app: State<'_, App>, id: i64, file: String, preset_id: i64) -> Result<(), String> {
    blocking(app, move |a| {
        let root = a.env_root(id)?;
        resolve(&root, &file)?;
        let content = {
            let db = a.db.lock().unwrap();
            get_preset_content(&db, id, preset_id)?
        };
        apply_preset_file(&root, &file, &content)?;
        let _ = crate::db::set_env_dismissed(&a.db.lock().unwrap(), id, &file, false);
        a.cache.lock().unwrap().remove(&id);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn env_diff_projects(
    app: State<'_, App>,
    left_project_id: i64,
    left_file: String,
    right_project_id: i64,
    right_file: String,
) -> Result<Vec<EnvDiffEntry>, String> {
    blocking(app, move |a| {
        let left_root = a.env_root(left_project_id)?;
        let right_root = a.env_root(right_project_id)?;
        let left_path = resolve(&left_root, &left_file)?;
        let right_path = resolve(&right_root, &right_file)?;
        let left_text = if left_path.exists() { read_text(&left_path)?.0 } else { String::new() };
        let right_text = if right_path.exists() { read_text(&right_path)?.0 } else { String::new() };
        Ok(diff_pairs(&left_text, &right_text))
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

    #[test]
    fn extrai_pares_ignorando_comentarios_e_mantendo_ultima_ocorrencia() {
        let raw = "\u{feff}# comentário\n\nAPP_NAME = SheepDesk \nexport DB_HOST=localhost\nAPP_NAME=NovoNome\nINVALID KEY=1\nNO_EQUALS\nEMPTY=\n";
        assert_eq!(
            parse_pairs(raw),
            vec![
                ("APP_NAME".into(), "NovoNome".into()),
                ("DB_HOST".into(), "localhost".into()),
                ("EMPTY".into(), String::new()),
            ]
        );
    }

    #[test]
    fn calcula_diff_com_exemplo() {
        let root = std::env::temp_dir().join(format!("sheepdesk-env-diff-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join(".env.example"),
            "APP_NAME=App\nDB_HOST=localhost\nSECRET_KEY=changeme\n",
        )
        .unwrap();
        std::fs::write(root.join(".env"), "APP_NAME=App\nexport DB_HOST=db\nEXTRA_VAR=42\n").unwrap();

        let entries = diff_example(&root, ".env").unwrap();
        assert_eq!(
            entries,
            vec![
                EnvDiffEntry {
                    key: "APP_NAME".into(),
                    current: Some("App".into()),
                    example: Some("App".into()),
                    status: "same".into(),
                },
                EnvDiffEntry {
                    key: "DB_HOST".into(),
                    current: Some("db".into()),
                    example: Some("localhost".into()),
                    status: "different".into(),
                },
                EnvDiffEntry {
                    key: "SECRET_KEY".into(),
                    current: None,
                    example: Some("changeme".into()),
                    status: "missing".into(),
                },
                EnvDiffEntry {
                    key: "EXTRA_VAR".into(),
                    current: Some("42".into()),
                    example: None,
                    status: "extra".into(),
                },
            ]
        );

        std::fs::write(root.join(".env.local"), "A=1\n").unwrap();
        assert!(diff_example(&root, ".env.local").is_err());

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn crud_presets_e_aplicacao() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();

        assert!(save_preset(&db, 1, ".env", "  ", "A=1", 100).is_err());
        let saved = save_preset(&db, 1, ".env", "Local", "APP_ENV=local\n", 100).unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].name, "Local");
        assert_eq!(saved[0].updated_at, 100);

        let updated = save_preset(&db, 1, ".env", "Local", "APP_ENV=dev\nDEBUG=true\n", 200).unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].content, "APP_ENV=dev\nDEBUG=true\n");
        assert_eq!(updated[0].updated_at, 200);

        save_preset(&db, 1, ".env", "Staging", "APP_ENV=staging\n", 250).unwrap();
        save_preset(&db, 2, ".env", "Outro", "X=1\n", 300).unwrap();
        assert_eq!(list_presets(&db, 1, ".env").unwrap().len(), 2);

        let preset_id = updated[0].id;
        assert_eq!(get_preset_content(&db, 1, preset_id).unwrap(), "APP_ENV=dev\nDEBUG=true\n");
        assert!(get_preset_content(&db, 2, preset_id).is_err());

        let root = std::env::temp_dir().join(format!("sheepdesk-env-preset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        // Cria arquivo novo quando ainda não existe.
        apply_preset_file(&root, ".env", "APP_ENV=dev\nDEBUG=true\n").unwrap();
        assert_eq!(std::fs::read_to_string(root.join(".env")).unwrap(), "APP_ENV=dev\nDEBUG=true\n");

        // Preserva CRLF quando o arquivo existente usa CRLF.
        std::fs::write(root.join(".env"), "OLD=1\r\n").unwrap();
        apply_preset_file(&root, ".env", "APP_ENV=dev\nDEBUG=true\n").unwrap();
        assert_eq!(std::fs::read_to_string(root.join(".env")).unwrap(), "APP_ENV=dev\r\nDEBUG=true\r\n");

        std::fs::remove_dir_all(&root).unwrap();

        delete_preset(&db, preset_id).unwrap();
        assert_eq!(list_presets(&db, 1, ".env").unwrap().len(), 1);

        forget_project(&db, 1).unwrap();
        assert!(list_presets(&db, 1, ".env").unwrap().is_empty());
        assert_eq!(list_presets(&db, 2, ".env").unwrap().len(), 1);
    }

    #[test]
    fn diff_entre_arquivos_env() {
        let diff = diff_pairs("APP_ENV=local\nONLY_LEFT=1\nDB_HOST=db\n", "APP_ENV=prod\nDB_HOST=db\nONLY_RIGHT=2\n");
        let by_key: HashMap<&str, &EnvDiffEntry> = diff.iter().map(|d| (d.key.as_str(), d)).collect();
        assert_eq!(by_key["APP_ENV"].status, "different");
        assert_eq!(by_key["DB_HOST"].status, "same");
        assert_eq!(by_key["ONLY_RIGHT"].status, "missing");
        assert_eq!(by_key["ONLY_LEFT"].status, "extra");
    }
}
