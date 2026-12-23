//! Banco de dados do projeto: console, backup e restauração.
//!
//! Tudo roda dentro do container, com as credenciais que ele já tem nas variáveis de
//! ambiente: o SheepDesk não lê nem guarda senha nenhuma.

use crate::git;
use crate::runner::Location;
use crate::{blocking, sail, App};
use rusqlite::{params, Connection, OpenFlags};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;
use tauri::State;

pub fn prepare(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS db_backup_notes (
            project_id INTEGER NOT NULL,
            file TEXT NOT NULL,
            label TEXT NOT NULL,
            branch TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (project_id, file)
        );
        CREATE TABLE IF NOT EXISTS db_queries (
            id INTEGER PRIMARY KEY,
            project_id INTEGER NOT NULL,
            name TEXT NOT NULL,
            sql TEXT NOT NULL,
            favorite INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );",
    )
    .map_err(|e| e.to_string())?;

    let cols: Vec<String> = {
        let mut stmt = db.prepare("PRAGMA table_info(db_backup_notes)").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        rows
    };
    if !cols.iter().any(|c| c == "branch") {
        db.execute("ALTER TABLE db_backup_notes ADD COLUMN branch TEXT NOT NULL DEFAULT ''", [])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// O SQLite reaproveita ids: notas de backup e consultas salvas saem junto com o projeto.
pub fn forget_project(db: &Connection, project_id: i64) -> Result<(), String> {
    db.execute("DELETE FROM db_backup_notes WHERE project_id = ?1", [project_id])
        .map_err(|e| e.to_string())?;
    db.execute("DELETE FROM db_queries WHERE project_id = ?1", [project_id])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Engine {
    Postgres,
    MySql,
}

/// Reconhece o banco pelo nome da imagem (sem registro, pasta nem versão).
fn engine_of(image: &str) -> Option<Engine> {
    let name = image.split('@').next()?.rsplit('/').next()?.split(':').next()?;
    match name {
        "postgres" | "postgis" | "pgvector" => Some(Engine::Postgres),
        "mysql" | "mariadb" | "mysql-server" | "percona" | "percona-server" => Some(Engine::MySql),
        _ => None,
    }
}

const PG: &str = r#"export PGPASSWORD="${PGPASSWORD:-$POSTGRES_PASSWORD}"; U="${POSTGRES_USER:-postgres}"; "#;
const MY: &str = r#"R="${MYSQL_ROOT_PASSWORD:-$MARIADB_ROOT_PASSWORD}"; if [ -n "$R$MYSQL_ALLOW_EMPTY_PASSWORD$MARIADB_ALLOW_EMPTY_ROOT_PASSWORD" ]; then U=root; export MYSQL_PWD="$R"; else U="${MYSQL_USER:-$MARIADB_USER}"; export MYSQL_PWD="${MYSQL_PASSWORD:-$MARIADB_PASSWORD}"; fi; CLI="$(command -v mariadb || command -v mysql)"; DUMP="$(command -v mariadb-dump || command -v mysqldump)"; "#;

#[derive(Clone, Copy)]
enum Action {
    /// A primeira linha é o banco padrão; as outras, os existentes.
    List,
    Dump,
    Recreate,
    Load,
    QueryCsv,
    CreateDb,
}

/// O nome do banco vai na variável `SD_DB`, nunca dentro do texto do comando.
fn script(engine: Engine, action: Action) -> String {
    let (prefix, body) = match engine {
        Engine::Postgres => (
            PG,
            match action {
                Action::List => r#"echo "${POSTGRES_DB:-$U}"; exec psql -U "$U" -d template1 -Atc "SELECT datname FROM pg_database WHERE NOT datistemplate ORDER BY 1""#,
                Action::Dump => r#"exec pg_dump -U "$U" "$SD_DB""#,
                Action::Recreate => r#"q() { psql -U "$U" -d template1 -v ON_ERROR_STOP=1 -q "$@"; }; if [ "$(q -Atc "SHOW server_version_num")" -ge 130000 ]; then q -c "DROP DATABASE IF EXISTS \"$SD_DB\" WITH (FORCE)"; else q -c "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '$SD_DB' AND pid <> pg_backend_pid()" -o /dev/null && q -c "DROP DATABASE IF EXISTS \"$SD_DB\""; fi && q -c "CREATE DATABASE \"$SD_DB\"""#,
                Action::CreateDb => r#"exec psql -U "$U" -d template1 -v ON_ERROR_STOP=1 -q -c "CREATE DATABASE \"$SD_DB\"""#,
                Action::Load => r#"exec psql -U "$U" -d "$SD_DB" -v ON_ERROR_STOP=1 -q -o /dev/null"#,
                Action::QueryCsv => r#"exec psql -U "$U" -d "$SD_DB" --csv -P null=NULL -v ON_ERROR_STOP=1"#,
            },
        ),
        Engine::MySql => (
            MY,
            match action {
                Action::List => r#"echo "${MYSQL_DATABASE:-$MARIADB_DATABASE}"; exec "$CLI" -u"$U" -N -B -e "SHOW DATABASES""#,
                Action::Dump => r#"exec "$DUMP" -u"$U" --single-transaction --no-tablespaces --routines --triggers --events --hex-blob "$SD_DB""#,
                Action::Recreate => r#"exec "$CLI" -u"$U" -e "DROP DATABASE IF EXISTS \`$SD_DB\`; CREATE DATABASE \`$SD_DB\`""#,
                Action::CreateDb => r#"exec "$CLI" -u"$U" -e "CREATE DATABASE \`$SD_DB\`""#,
                Action::Load => r#"exec "$CLI" -u"$U" "$SD_DB""#,
                Action::QueryCsv => r#"exec "$CLI" -u"$U" --batch --raw "$SD_DB""#,
            },
        ),
    };
    format!("{prefix}{body}")
}

fn console(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres => r#"PGPASSWORD="${PGPASSWORD:-$POSTGRES_PASSWORD}" psql -U "${POSTGRES_USER:-postgres}" -d "${POSTGRES_DB:-${POSTGRES_USER:-postgres}}""#,
        Engine::MySql => r#"R="${MYSQL_ROOT_PASSWORD:-$MARIADB_ROOT_PASSWORD}"; U=root; [ -n "$R" ] || { U="${MYSQL_USER:-$MARIADB_USER}"; R="${MYSQL_PASSWORD:-$MARIADB_PASSWORD}"; }; MYSQL_PWD="$R" "$(command -v mariadb || command -v mysql)" -u"$U" "${MYSQL_DATABASE:-$MARIADB_DATABASE}""#,
    }
}

fn valid_database(name: &str) -> bool {
    const SYSTEM: [&str; 6] = ["mysql", "information_schema", "performance_schema", "sys", "template0", "template1"];
    !name.is_empty()
        && !name.starts_with('-')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !SYSTEM.contains(&name)
}

fn valid_ident(name: &str) -> bool {
    !name.is_empty() && name.len() <= 128 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// O banco que a linha manda criar, apagar ou usar.
fn database_in(engine: Engine, line: &str) -> Option<String> {
    let line = line.trim_start_matches('\u{feff}').trim_start();
    let lower = line.to_ascii_lowercase();
    let rest = ["create database", "drop database", "create schema", "drop schema", "use ", "\\connect ", "\\c "]
        .iter()
        .filter(|command| match engine {
            // No Postgres, "schema" fica dentro do banco e "use" não existe.
            Engine::Postgres => !command.ends_with("schema") && **command != "use ",
            Engine::MySql => !command.starts_with('\\'),
        })
        .find(|command| lower.starts_with(*command))
        .map(|command| &line[command.len()..])?;
    let mut words = rest.split_whitespace().peekable();
    // Pula "IF [NOT] EXISTS" e os comentários condicionais do mysqldump.
    while let Some(word) = words.peek() {
        let skip = word.starts_with("/*") || word.ends_with("*/") || ["if", "not", "exists"].iter().any(|w| word.eq_ignore_ascii_case(w));
        if !skip {
            break;
        }
        words.next();
    }
    let name = words.next()?.trim_end_matches(';').trim_matches(['`', '"', '\'']);
    Some(name.to_string())
}

/// Um arquivo que aponta para outro banco escreveria nele, sem backup: é recusado.
fn other_database(engine: Engine, source: &Path, target: &str) -> Result<Option<String>, String> {
    let failed = |e: std::io::Error| tr!("Não foi possível ler o arquivo: {e}", "Could not read the file: {e}");
    let mut reader = BufReader::new(File::open(source).map_err(failed)?);
    let mut line = Vec::new();
    let mut data = false;
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line).map_err(failed)? == 0 {
            return Ok(None);
        }
        // Nas linhas de dados do Postgres qualquer texto pode aparecer.
        if data {
            data = !line.starts_with(b"\\.");
            continue;
        }
        let start = String::from_utf8_lossy(&line[..line.len().min(400)]);
        data = engine == Engine::Postgres && start.starts_with("COPY ") && start.trim_end().ends_with("FROM stdin;");
        if let Some(name) = database_in(engine, &start).filter(|name| name != target) {
            return Ok(Some(name));
        }
    }
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Backup {
    file: String,
    service: String,
    database: String,
    /// Segundos desde 1970.
    created: u64,
    size: u64,
    /// Feito sozinho, antes de uma restauração.
    automatic: bool,
    pub label: Option<String>,
    pub branch: Option<String>,
    pub engine: Option<String>,
}

/// `serviço~banco~quando~tipo.{sql,sqlite}`: `~` não aparece em nomes de serviço nem de banco.
fn parse_backup(file: &str, size: u64) -> Option<Backup> {
    let (stem, ext) = if let Some(s) = file.strip_suffix(".sql") {
        (s, "sql")
    } else if let Some(s) = file.strip_suffix(".sqlite") {
        (s, "sqlite")
    } else {
        return None;
    };
    let parts: Vec<&str> = stem.split('~').collect();
    let [service, database, created, kind] = parts[..] else { return None };
    Some(Backup {
        file: file.into(),
        service: service.into(),
        database: database.into(),
        created: created.parse().ok()?,
        size,
        automatic: kind == "auto",
        label: None,
        branch: None,
        engine: Some(if ext == "sqlite" { "SQLite" } else { "SQL" }.into()),
    })
}

const SQLITE_SERVICE_PREFIX: &str = "sqlite:";

fn sanitize_sqlite_db_tag(rel_path: &str) -> String {
    let tag: String = rel_path
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if tag.is_empty() { "sqlite".into() } else { tag }
}

fn detect_sqlite_files(host_dir: impl AsRef<Path>) -> Vec<String> {
    let host_dir = host_dir.as_ref();
    const SKIP_DIRS: [&str; 10] = [
        ".git",
        "node_modules",
        "vendor",
        "target",
        "dist",
        "build",
        ".next",
        ".cache",
        "tmp",
        ".sheepdesk-worktrees",
    ];
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![(host_dir.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut sorted: Vec<_> = entries.flatten().collect();
        sorted.sort_by_key(|e| e.file_name());
        for entry in sorted {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if ft.is_dir() {
                if depth < 3 && !SKIP_DIRS.contains(&name.as_str()) {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let is_sqlite = lower.ends_with(".sqlite") || lower.ends_with(".sqlite3") || lower.ends_with(".db");
            if is_sqlite {
                if let Ok(rel) = path.strip_prefix(host_dir) {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    if seen.insert(rel_str.clone()) {
                        found.push(rel_str);
                        if found.len() >= 12 {
                            return found;
                        }
                    }
                }
            }
        }
    }
    found.sort();
    found
}

fn resolve_sqlite_file(host_dir: impl AsRef<Path>, service: &str) -> Result<(String, PathBuf), String> {
    let host_dir = host_dir.as_ref();
    let rel = service
        .strip_prefix(SQLITE_SERVICE_PREFIX)
        .ok_or_else(|| ts!("Serviço SQLite inválido", "Invalid SQLite service").to_string())?
        .trim()
        .replace('\\', "/");
    if rel.is_empty() {
        return Err(ts!("Arquivo SQLite não informado", "SQLite file not provided").into());
    }
    let p = Path::new(&rel);
    if p.is_absolute() || p.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(ts!("Caminho do arquivo SQLite inválido", "Invalid SQLite file path").into());
    }
    let full = host_dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    if !full.is_file() {
        return Err(tr!("Arquivo SQLite não encontrado: {rel}", "SQLite file not found: {rel}"));
    }
    Ok((rel, full))
}

fn backup_sqlite(folder: &Path, rel_path: &str, db_file: &Path, automatic: bool, now: u64) -> Result<Backup, String> {
    std::fs::create_dir_all(folder).map_err(|e| tr!("Não foi possível criar a pasta de backups: {e}", "Could not create the backups folder: {e}"))?;
    let db_tag = sanitize_sqlite_db_tag(rel_path);
    let kind = if automatic { "auto" } else { "manual" };
    let mut created = now;
    let target = |at: u64| folder.join(format!("sqlite~{db_tag}~{at}~{kind}.sqlite"));
    while target(created).exists() {
        created += 1;
    }
    // Faz checkpoint do WAL quando possível para garantir snapshot consistente.
    if let Ok(conn) = Connection::open(db_file) {
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }
    let dest = target(created);
    let partial = dest.with_extension("part");
    if let Err(e) = std::fs::copy(db_file, &partial) {
        let _ = std::fs::remove_file(&partial);
        return Err(tr!("Não foi possível copiar o banco SQLite: {e}", "Could not copy the SQLite database: {e}"));
    }
    if let Err(e) = std::fs::rename(&partial, &dest) {
        let _ = std::fs::remove_file(&partial);
        return Err(tr!("Não foi possível salvar o snapshot SQLite: {e}", "Could not save the SQLite snapshot: {e}"));
    }
    let size = dest.metadata().map(|m| m.len()).unwrap_or(0);
    let file = dest.file_name().unwrap_or_default().to_string_lossy().into_owned();
    parse_backup(&file, size).ok_or_else(|| ts!("Nome de backup inválido", "Invalid backup name").into())
}

fn restore_sqlite(folder: &Path, rel_path: &str, db_file: &Path, source: &Path, now: u64) -> Result<Backup, String> {
    if source.metadata().map(|m| !m.is_file() || m.len() == 0).unwrap_or(true) {
        return Err(ts!("O arquivo de snapshot SQLite está vazio ou não existe", "The SQLite snapshot file is empty or does not exist").into());
    }
    let mut header = [0u8; 16];
    let n = File::open(source)
        .and_then(|mut f| f.read(&mut header))
        .map_err(|e| tr!("Não foi possível ler o snapshot: {e}", "Could not read the snapshot: {e}"))?;
    if n < 15 || !header.starts_with(b"SQLite format 3") {
        return Err(ts!("Este arquivo não é um banco SQLite válido para restauração.", "This file is not a valid SQLite database to restore.").into());
    }
    let safety = backup_sqlite(folder, rel_path, db_file, true, now)
        .map_err(|e| tr!("Nada foi alterado: não consegui salvar o estado atual antes.\n{e}", "Nothing was changed: could not save the current state first.\n{e}"))?;
    for suffix in ["-wal", "-shm"] {
        let sidecar = PathBuf::from(format!("{}{suffix}", db_file.to_string_lossy()));
        let _ = std::fs::remove_file(sidecar);
    }
    let staged = db_file.with_extension("restore-part");
    std::fs::copy(source, &staged).map_err(|e| {
        let _ = std::fs::remove_file(&staged);
        tr!("Não foi possível copiar o snapshot: {e}", "Could not copy the snapshot: {e}")
    })?;
    if let Err(e) = std::fs::rename(&staged, db_file) {
        let _ = std::fs::remove_file(&staged);
        return Err(tr!("Não foi possível restaurar o arquivo SQLite: {e}", "Could not restore the SQLite file: {e}"));
    }
    Ok(safety)
}

fn format_sqlite_value(v: rusqlite::types::ValueRef<'_>) -> String {
    match v {
        rusqlite::types::ValueRef::Null => "NULL".into(),
        rusqlite::types::ValueRef::Integer(i) => i.to_string(),
        rusqlite::types::ValueRef::Real(f) => f.to_string(),
        rusqlite::types::ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        rusqlite::types::ValueRef::Blob(bytes) => format!("<{} bytes>", bytes.len()),
    }
}

fn run_sqlite_query(db_file: &Path, sql: &str) -> Result<QueryResult, String> {
    let conn = Connection::open(db_file).map_err(|e| tr!("Não foi possível abrir o SQLite: {e}", "Could not open SQLite: {e}"))?;
    let started = Instant::now();
    let trimmed = sql.trim();
    let mut stmt = match conn.prepare(trimmed) {
        Ok(s) => s,
        Err(_) => {
            conn.execute_batch(trimmed).map_err(|e| e.to_string())?;
            return Ok(QueryResult {
                columns: vec![ts!("Resultado", "Result").into()],
                rows: vec![vec!["OK".into()]],
                elapsed_ms: started.elapsed().as_millis() as u64,
                truncated: false,
            });
        }
    };
    let col_count = stmt.column_count();
    if col_count == 0 {
        drop(stmt);
        conn.execute_batch(trimmed).map_err(|e| e.to_string())?;
        return Ok(QueryResult {
            columns: vec![ts!("Resultado", "Result").into()],
            rows: vec![vec!["OK".into()]],
            elapsed_ms: started.elapsed().as_millis() as u64,
            truncated: false,
        });
    }
    let columns: Vec<String> = stmt.column_names().into_iter().map(str::to_string).collect();
    let mut rows_iter = stmt.query([]).map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    let mut truncated = false;
    while let Some(row) = rows_iter.next().map_err(|e| e.to_string())? {
        if rows.len() >= MAX_QUERY_ROWS {
            truncated = true;
            break;
        }
        let mut line = Vec::with_capacity(col_count);
        for i in 0..col_count {
            let val = row.get_ref(i).map_err(|e| e.to_string())?;
            line.push(format_sqlite_value(val));
        }
        rows.push(line);
    }
    Ok(QueryResult {
        columns,
        rows,
        elapsed_ms: started.elapsed().as_millis() as u64,
        truncated,
    })
}

fn list_backups(folder: &Path) -> Vec<Backup> {
    let mut all: Vec<Backup> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| parse_backup(&entry.file_name().to_string_lossy(), entry.metadata().ok()?.len()))
        .collect();
    all.sort_by(|a, b| (b.created, &b.file).cmp(&(a.created, &a.file)));
    all
}

/// Pasta dos backups de um projeto. Usa o caminho, e não o id, que o SQLite reaproveita.
fn folder_name(name: &str, path: &str) -> String {
    let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).take(40).collect();
    format!("{name}-{hash:016x}")
}

struct Database {
    location: Location,
    env: Vec<String>,
    service: String,
    engine: Engine,
}

impl Database {
    fn command(&self, action: Action, database: &str) -> Command {
        let variable = format!("SD_DB={database}");
        let script = script(self.engine, action);
        let args = ["compose", "exec", "-T", "-e", &variable, &self.service, "sh", "-c", &script];
        let (program, args) = sail::docker(&self.env, &args);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.location.runner.build(Some(&self.location.exec_dir), program, &args)
    }

    /// Roda ligando a entrada ou a saída a um arquivo, sem carregar o conteúdo na memória.
    fn run(&self, action: Action, database: &str, input: Option<File>, output: Option<&mut File>) -> Result<String, String> {
        self.run_stream(action, database, input, output)
    }

    fn run_stream<R: Read + Send + 'static>(
        &self,
        action: Action,
        database: &str,
        input: Option<R>,
        output: Option<&mut File>,
    ) -> Result<String, String> {
        let failed = |e: std::io::Error| tr!("Não foi possível falar com o banco: {e}", "Could not reach the database: {e}");
        let mut command = self.command(action, database);
        command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(failed)?;
        let writer = input.zip(child.stdin.take()).map(|(mut source, mut pipe)| {
            std::thread::spawn(move || std::io::copy(&mut source, &mut pipe).map(|_| ()))
        });
        let mut stderr = child.stderr.take().ok_or(ts!("sem saída de erro", "no error output"))?;
        let errors = std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = stderr.read_to_end(&mut text);
            String::from_utf8_lossy(&text).trim().to_string()
        });
        let mut stdout = child.stdout.take().ok_or(ts!("sem saída", "no output"))?;
        let mut text = String::new();
        let copied = match output {
            Some(file) => std::io::copy(&mut stdout, file).map(|_| ()),
            None => stdout.read_to_string(&mut text).map(|_| ()),
        };
        if copied.is_err() {
            let _ = child.kill();
        }
        let status = child.wait().map_err(failed)?;
        let errors = errors.join().unwrap_or_default();
        let written = writer.map(|w| w.join().unwrap_or(Ok(())));
        copied.map_err(failed)?;
        if !status.success() {
            let lines: Vec<&str> = errors.lines().collect();
            return Err(lines[lines.len().saturating_sub(6)..].join("\n"));
        }
        if let Some(Err(e)) = written {
            return Err(tr!("O arquivo não foi lido até o fim: {e}", "The file was not read to the end: {e}"));
        }
        Ok(text)
    }

    /// Executa SQL arbitrário via stdin no cliente do banco.
    fn run_sql(&self, database: &str, sql: &str) -> Result<String, String> {
        let input = Cursor::new(sql.as_bytes().to_vec());
        self.run_stream(Action::QueryCsv, database, Some(input), None)
    }

    fn backup(&self, folder: &Path, database: &str, automatic: bool, now: u64) -> Result<Backup, String> {
        std::fs::create_dir_all(folder).map_err(|e| tr!("Não foi possível criar a pasta de backups: {e}", "Could not create the backups folder: {e}"))?;
        let kind = if automatic { "auto" } else { "manual" };
        let mut created = now;
        let target = |at: u64| folder.join(format!("{}~{database}~{at}~{kind}.sql", self.service));
        while target(created).exists() {
            created += 1;
        }
        let partial = target(created).with_extension("part");
        let done = File::create(&partial)
            .map_err(|e| tr!("Não foi possível criar o backup: {e}", "Could not create the backup: {e}"))
            .and_then(|mut file| self.run(Action::Dump, database, None, Some(&mut file)))
            .and_then(|_| {
                let size = partial.metadata().map(|m| m.len()).unwrap_or(0);
                if size == 0 {
                    return Err(ts!("O banco não devolveu nada: o backup não foi salvo.", "The database returned nothing: the backup was not saved.").into());
                }
                std::fs::rename(&partial, target(created)).map_err(|e| tr!("Não foi possível salvar o backup: {e}", "Could not save the backup: {e}"))?;
                Ok(size)
            });
        match done {
            Ok(size) => {
                let file = target(created).file_name().unwrap_or_default().to_string_lossy().into_owned();
                parse_backup(&file, size).ok_or_else(|| ts!("Nome de backup inválido", "Invalid backup name").into())
            }
            Err(e) => {
                let _ = std::fs::remove_file(&partial);
                Err(e)
            }
        }
    }

    fn load_file(&self, database: &str, source: &Path) -> Result<(), String> {
        let file = File::open(source).map_err(|e| tr!("Não foi possível abrir o arquivo: {e}", "Could not open the file: {e}"))?;
        self.run(Action::Load, database, Some(file), None).map(|_| ())
    }

    fn exists(&self, database: &str) -> bool {
        self.run(Action::List, "", None, None).is_ok_and(|out| out.lines().skip(1).any(|l| l.trim() == database))
    }

    /// Apaga o banco e o recria a partir do arquivo. O estado anterior é salvo antes e,
    /// se o arquivo falhar, volta sozinho.
    fn restore(&self, folder: &Path, database: &str, source: &Path, now: u64) -> Result<Backup, String> {
        if source.metadata().map(|m| !m.is_file() || m.len() == 0).unwrap_or(true) {
            return Err(ts!("O arquivo de backup está vazio ou não existe", "The backup file is empty or does not exist").into());
        }
        if let Some(other) = other_database(self.engine, source, database)? {
            return Err(tr!("Nada foi alterado: este arquivo mexe no banco `{other}`, e não só em `{database}`. Escolha o banco certo ou tire essas linhas do arquivo.", "Nothing was changed: this file touches the database `{other}`, not only `{database}`. Choose the right database or remove those lines from the file."));
        }
        let safety = self
            .backup(folder, database, true, now)
            .map_err(|e| tr!("Nada foi alterado: não consegui salvar o estado atual antes.\n{e}", "Nothing was changed: could not save the current state first.\n{e}"))?;
        let recreated = self.run(Action::Recreate, database, None, None);
        if let Err(problem) = &recreated {
            if self.exists(database) {
                return Err(tr!("Nada foi alterado: não foi possível recriar o banco.\n{problem}", "Nothing was changed: could not recreate the database.\n{problem}"));
            }
        }
        if let Err(problem) = recreated.and_then(|_| self.load_file(database, source)) {
            let previous = folder.join(&safety.file);
            let back = self.run(Action::Recreate, database, None, None).and_then(|_| self.load_file(database, &previous));
            return Err(match back {
                Ok(()) => tr!("A restauração falhou e o banco voltou ao estado anterior.\n{problem}", "The restore failed and the database went back to its previous state.\n{problem}"),
                Err(e) => tr!("A restauração falhou e o estado anterior não voltou sozinho. Ele está no backup automático da lista.\n{problem}\n{e}", "The restore failed and the previous state did not come back on its own. It is in the automatic backup in the list.\n{problem}\n{e}"),
            });
        }
        Ok(safety)
    }
}

impl App {
    fn database(&self, id: i64, service: &str) -> Result<Database, String> {
        let loaded = self.load(&self.project(id)?, false)?;
        let config = loaded.config?;
        let engine = config
            .services
            .get(service)
            .and_then(|s| engine_of(&s.image))
            .ok_or(ts!("Este serviço não é um banco que o SheepDesk conheça", "This service is not a database SheepDesk knows"))?;
        if service.starts_with('-') || service.contains('~') {
            return Err(ts!("Serviço inválido", "Invalid service").into());
        }
        let env = sail::env(&loaded.location);
        Ok(Database { location: loaded.location, env, service: service.into(), engine })
    }

    fn backups_folder(&self, id: i64) -> Result<PathBuf, String> {
        let project = self.project(id)?;
        Ok(self.data_dir.join("backups").join(folder_name(&project.name, &project.path)))
    }

    /// Uma operação de banco por projeto; enquanto roda, fechar a janela não encerra o app.
    fn exclusive<T>(&self, id: i64, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let key = format!("db:{id}");
        {
            let mut jobs = self.jobs.lock().unwrap();
            if jobs.contains_key(&key) {
                return Err(ts!("Já há um backup ou uma restauração em andamento neste projeto", "A backup or a restore is already in progress in this project").into());
            }
            jobs.insert(key.clone(), Arc::new(AtomicBool::new(false)));
        }
        let result = work();
        self.jobs.lock().unwrap().remove(&key);
        result
    }
}

#[derive(Serialize)]
pub struct DbService {
    service: String,
    engine: &'static str,
}

/// Os serviços do compose que são bancos (mais arquivos SQLite detectados na pasta do projeto).
#[tauri::command]
pub async fn db_services(app: State<'_, App>, id: i64) -> Result<Vec<DbService>, String> {
    blocking(app, move |a| {
        let loaded = a.load(&a.project(id)?, false)?;
        let mut list: Vec<DbService> = loaded
            .config
            .map(|c| c.services)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(service, s)| {
                let engine = match engine_of(&s.image)? {
                    Engine::Postgres => "PostgreSQL",
                    Engine::MySql => "MySQL/MariaDB",
                };
                Some(DbService { service, engine })
            })
            .collect();
        for rel in detect_sqlite_files(&loaded.location.host_dir) {
            list.push(DbService {
                service: format!("{SQLITE_SERVICE_PREFIX}{rel}"),
                engine: "SQLite",
            });
        }
        Ok(list)
    })
    .await
}

#[derive(Serialize)]
pub struct Databases {
    names: Vec<String>,
    default: String,
    console: &'static str,
}

/// Pergunta ao banco (precisa estar no ar) quais existem.
#[tauri::command]
pub async fn db_databases(app: State<'_, App>, id: i64, service: String) -> Result<Databases, String> {
    blocking(app, move |a| {
        if service.starts_with(SQLITE_SERVICE_PREFIX) {
            let loaded = a.load(&a.project(id)?, false)?;
            let (rel, _) = resolve_sqlite_file(&loaded.location.host_dir, &service)?;
            return Ok(Databases {
                names: vec![rel.clone()],
                default: rel,
                console: "",
            });
        }
        let database = a.database(id, &service)?;
        let out = database.run(Action::List, "", None, None)?;
        let mut lines = out.lines().map(str::trim);
        let default = lines.next().unwrap_or_default().to_string();
        let names = lines.filter(|n| valid_database(n)).map(String::from).collect();
        Ok(Databases { names, default, console: console(database.engine) })
    })
    .await
}

#[derive(Serialize, Debug, PartialEq)]
pub struct DbTable {
    pub name: String,
    pub rows_estimate: i64,
    pub size: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct DbColumn {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub default_val: Option<String>,
    pub primary_key: bool,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub elapsed_ms: u64,
    pub truncated: bool,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct SavedQuery {
    pub id: i64,
    pub name: String,
    pub sql: String,
    pub favorite: bool,
    pub created_at: i64,
}

const MAX_QUERY_ROWS: usize = 200;

fn parse_csv_rows(input: &str, max_records: usize) -> (Vec<Vec<String>>, bool) {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' if field.is_empty() => {
                    in_quotes = true;
                }
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut row));
                    if records.len() > max_records {
                        records.pop();
                        return (records, true);
                    }
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut row));
                    if records.len() > max_records {
                        records.pop();
                        return (records, true);
                    }
                }
                _ => field.push(c),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        records.push(row);
        if records.len() > max_records {
            records.pop();
            return (records, true);
        }
    }
    (records, false)
}

fn parse_tsv_rows(input: &str, max_records: usize) -> (Vec<Vec<String>>, bool) {
    let mut records = Vec::new();
    for line in input.lines() {
        if line.is_empty() && records.is_empty() {
            continue;
        }
        let row = line
            .split('\t')
            .map(|cell| if cell == r"\N" { "NULL".to_string() } else { cell.to_string() })
            .collect();
        records.push(row);
        if records.len() > max_records {
            records.pop();
            return (records, true);
        }
    }
    (records, false)
}

fn parse_rows(engine: Engine, output: &str, max_records: usize) -> (Vec<Vec<String>>, bool) {
    match engine {
        Engine::Postgres => parse_csv_rows(output, max_records),
        Engine::MySql => parse_tsv_rows(output, max_records),
    }
}

fn is_pg_command_tag(tag: &str) -> bool {
    const TAGS: [&str; 18] = [
        "INSERT ",
        "UPDATE ",
        "DELETE ",
        "CREATE ",
        "DROP ",
        "ALTER ",
        "TRUNCATE",
        "BEGIN",
        "COMMIT",
        "ROLLBACK",
        "SET",
        "GRANT",
        "REVOKE",
        "VACUUM",
        "ANALYZE",
        "DO",
        "COMMENT",
        "COPY ",
    ];
    let upper = tag.trim();
    TAGS.iter().any(|prefix| upper == prefix.trim() || upper.starts_with(prefix))
}

fn parse_query_output(engine: Engine, out: &str, elapsed_ms: u64) -> QueryResult {
    let (records, truncated) = parse_rows(engine, out, MAX_QUERY_ROWS + 1);
    let non_table = records.is_empty()
        || (engine == Engine::Postgres
            && records.iter().all(|r| r.len() == 1 && is_pg_command_tag(&r[0])));
    if non_table {
        let trimmed = out.trim();
        let message = if trimmed.is_empty() { "OK".to_string() } else { trimmed.to_string() };
        return QueryResult {
            columns: vec![ts!("Resultado", "Result").into()],
            rows: vec![vec![message]],
            elapsed_ms,
            truncated: false,
        };
    }
    let mut iter = records.into_iter();
    let columns = iter.next().unwrap_or_default();
    let rows: Vec<Vec<String>> = iter.collect();
    QueryResult { columns, rows, elapsed_ms, truncated }
}

fn backup_notes(db: &Connection, project_id: i64) -> Result<HashMap<String, (Option<String>, Option<String>)>, String> {
    let mut stmt = db
        .prepare("SELECT file, label, branch FROM db_backup_notes WHERE project_id = ?1")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([project_id], |r| {
            let file: String = r.get(0)?;
            let label: String = r.get(1)?;
            let branch: String = r.get(2)?;
            let label = (!label.trim().is_empty()).then_some(label);
            let branch = (!branch.trim().is_empty()).then_some(branch);
            Ok((file, (label, branch)))
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<HashMap<_, _>, _>>().map_err(|e| e.to_string())
}

fn set_backup_note(db: &Connection, project_id: i64, file: &str, label: &str, branch: Option<&str>) -> Result<(), String> {
    let trimmed = label.trim();
    let existing_branch: String = db
        .query_row(
            "SELECT branch FROM db_backup_notes WHERE project_id = ?1 AND file = ?2",
            params![project_id, file],
            |r| r.get(0),
        )
        .unwrap_or_default();
    let final_branch = branch.map(str::trim).unwrap_or(&existing_branch);

    if trimmed.is_empty() && final_branch.is_empty() {
        db.execute(
            "DELETE FROM db_backup_notes WHERE project_id = ?1 AND file = ?2",
            params![project_id, file],
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    } else {
        db.execute(
            "INSERT OR REPLACE INTO db_backup_notes (project_id, file, label, branch) VALUES (?1, ?2, ?3, ?4)",
            params![project_id, file, trimmed, final_branch],
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
}

fn set_backup_label(db: &Connection, project_id: i64, file: &str, label: &str) -> Result<(), String> {
    set_backup_note(db, project_id, file, label, None)
}

fn list_queries(db: &Connection, project_id: i64) -> Result<Vec<SavedQuery>, String> {
    let mut stmt = db
        .prepare(
            "SELECT id, name, sql, favorite, created_at
             FROM db_queries
             WHERE project_id = ?1
             ORDER BY favorite DESC, created_at DESC, id DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([project_id], |r| {
            Ok(SavedQuery {
                id: r.get(0)?,
                name: r.get(1)?,
                sql: r.get(2)?,
                favorite: r.get::<_, i64>(3)? != 0,
                created_at: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

fn save_query(
    db: &Connection,
    project_id: i64,
    query_id: Option<i64>,
    name: &str,
    sql: &str,
    favorite: bool,
    now: i64,
) -> Result<Vec<SavedQuery>, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ts!("Informe o nome da consulta", "Enter the query name").into());
    }
    if sql.trim().is_empty() {
        return Err(ts!("Informe o SQL da consulta", "Enter the query SQL").into());
    }
    let fav: i64 = if favorite { 1 } else { 0 };
    match query_id {
        Some(qid) => {
            db.execute(
                "UPDATE db_queries SET name = ?1, sql = ?2, favorite = ?3 WHERE id = ?4 AND project_id = ?5",
                params![name, sql, fav, qid, project_id],
            )
            .map_err(|e| e.to_string())?;
        }
        None => {
            db.execute(
                "INSERT INTO db_queries (project_id, name, sql, favorite, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![project_id, name, sql, fav, now],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    list_queries(db, project_id)
}

fn delete_query(db: &Connection, query_id: i64) -> Result<(), String> {
    db.execute("DELETE FROM db_queries WHERE id = ?1", [query_id])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn db_backups(app: State<'_, App>, id: i64) -> Result<Vec<Backup>, String> {
    blocking(app, move |a| {
        let folder = a.backups_folder(id)?;
        let mut backups = list_backups(&folder);
        let notes = backup_notes(&a.db.lock().unwrap(), id)?;
        for backup in &mut backups {
            if let Some((label, branch)) = notes.get(&backup.file) {
                backup.label = label.clone();
                backup.branch = branch.clone();
            }
        }
        Ok(backups)
    })
    .await
}

#[tauri::command]
pub async fn db_backup(
    app: State<'_, App>,
    id: i64,
    service: String,
    database: String,
    label: Option<String>,
) -> Result<Backup, String> {
    blocking(app, move |a| {
        let project = a.project(id)?;
        let loaded = a.load(&project, false)?;
        let branch = git::current_branch(&loaded.location.host_dir);
        let folder = a.backups_folder(id)?;
        let mut backup = if service.starts_with(SQLITE_SERVICE_PREFIX) {
            let (rel, db_file) = resolve_sqlite_file(&loaded.location.host_dir, &service)?;
            a.exclusive(id, || backup_sqlite(&folder, &rel, &db_file, false, crate::now() as u64))?
        } else {
            if !valid_database(&database) {
                return Err(ts!("Banco inválido", "Invalid database").into());
            }
            let target = a.database(id, &service)?;
            a.exclusive(id, || target.backup(&folder, &database, false, crate::now() as u64))?
        };
        let label_text = label.as_deref().map(str::trim).unwrap_or("");
        if !label_text.is_empty() || branch.is_some() {
            set_backup_note(&a.db.lock().unwrap(), id, &backup.file, label_text, branch.as_deref())?;
            backup.label = (!label_text.is_empty()).then(|| label_text.to_string());
            backup.branch = branch;
        }
        Ok(backup)
    })
    .await
}

#[tauri::command]
pub async fn db_label_backup(app: State<'_, App>, id: i64, file: String, label: String) -> Result<(), String> {
    blocking(app, move |a| {
        let folder = a.backups_folder(id)?;
        let _ = backup_path(&folder, &file)?;
        set_backup_label(&a.db.lock().unwrap(), id, &file, &label)
    })
    .await
}

/// `source` é o nome de um backup da lista ou o caminho completo de um arquivo `.sql` / `.sqlite`.
#[tauri::command]
pub async fn db_restore(app: State<'_, App>, id: i64, service: String, database: String, source: String) -> Result<Backup, String> {
    blocking(app, move |a| {
        let folder = a.backups_folder(id)?;
        let file = if parse_backup(&source, 0).is_some() && !source.contains(['/', '\\']) {
            folder.join(&source)
        } else {
            PathBuf::from(&source)
        };
        let project = a.project(id)?;
        let loaded = a.load(&project, false)?;
        let branch = git::current_branch(&loaded.location.host_dir);
        let mut safety = if service.starts_with(SQLITE_SERVICE_PREFIX) {
            let (rel, db_file) = resolve_sqlite_file(&loaded.location.host_dir, &service)?;
            a.exclusive(id, || restore_sqlite(&folder, &rel, &db_file, &file, crate::now() as u64))?
        } else {
            if !valid_database(&database) {
                return Err(ts!("Banco inválido", "Invalid database").into());
            }
            let target = a.database(id, &service)?;
            a.exclusive(id, || target.restore(&folder, &database, &file, crate::now() as u64))?
        };
        if let Some(ref b) = branch {
            let _ = set_backup_note(&a.db.lock().unwrap(), id, &safety.file, "", Some(b));
            safety.branch = branch;
        }
        Ok(safety)
    })
    .await
}

/// Clona um snapshot `.sql` para um novo banco de dados (não sobrescreve bancos já existentes).
#[tauri::command]
pub async fn db_clone_snapshot(
    app: State<'_, App>,
    id: i64,
    service: String,
    source: String,
    target_database: String,
) -> Result<String, String> {
    blocking(app, move |a| {
        let clean_target = target_database.trim().to_string();
        if !valid_database(&clean_target) {
            return Err(ts!("Nome de banco inválido. Use apenas letras, números, _ e -.", "Invalid database name. Use only letters, numbers, _ and -.").into());
        }
        if service.starts_with(SQLITE_SERVICE_PREFIX) {
            return Err(ts!("Clonar para outro schema só está disponível para PostgreSQL e MySQL.", "Cloning to another schema is only available for PostgreSQL and MySQL.").into());
        }
        let target = a.database(id, &service)?;
        let folder = a.backups_folder(id)?;
        let file = backup_path(&folder, &source)?;
        if file.metadata().map(|m| !m.is_file() || m.len() == 0).unwrap_or(true) {
            return Err(ts!("O arquivo de snapshot está vazio ou não existe.", "The snapshot file is empty or does not exist.").into());
        }
        if let Some(other) = other_database(target.engine, &file, &clean_target)? {
            return Err(tr!(
                "Este snapshot referencia o banco `{other}` internamente e não pode ser clonado para `{clean_target}`.", "This snapshot refers to the database `{other}` internally and cannot be cloned to `{clean_target}`."
            ));
        }
        a.exclusive(id, || {
            if target.exists(&clean_target) {
                return Err(tr!("O banco `{clean_target}` já existe. Escolha outro nome.", "The database `{clean_target}` already exists. Choose another name."));
            }
            target.run(Action::CreateDb, &clean_target, None, None)?;
            target.load_file(&clean_target, &file)?;
            Ok(tr!("Snapshot clonado para o novo banco `{clean_target}`.", "Snapshot cloned to the new database `{clean_target}`."))
        })
    })
    .await
}

fn prune_auto_backups_in(db: &Connection, folder: &Path, project_id: i64, keep: usize) -> Result<usize, String> {
    let notes = backup_notes(db, project_id)?;
    let mut autos: Vec<Backup> = list_backups(folder)
        .into_iter()
        .filter(|b| b.automatic && notes.get(&b.file).and_then(|(lbl, _)| lbl.as_ref()).is_none())
        .collect();
    if autos.len() <= keep {
        return Ok(0);
    }
    let mut removed = 0usize;
    for old in autos.drain(keep..) {
        if let Ok(path) = backup_path(folder, &old.file) {
            if std::fs::remove_file(path).is_ok() {
                let _ = db.execute(
                    "DELETE FROM db_backup_notes WHERE project_id = ?1 AND file = ?2",
                    params![project_id, old.file],
                );
                removed += 1;
            }
        }
    }
    Ok(removed)
}

/// Remove backups automáticos excedentes sem rótulo manual, mantendo os `keep` mais recentes.
#[tauri::command]
pub async fn db_prune_auto_backups(app: State<'_, App>, id: i64, keep: Option<usize>) -> Result<usize, String> {
    blocking(app, move |a| {
        let folder = a.backups_folder(id)?;
        let db = a.db.lock().unwrap();
        prune_auto_backups_in(&db, &folder, id, keep.unwrap_or(5))
    })
    .await
}

fn backup_path(folder: &Path, file: &str) -> Result<PathBuf, String> {
    if parse_backup(file, 0).is_none() || file.contains(['/', '\\']) {
        return Err(ts!("Backup inválido", "Invalid backup").into());
    }
    Ok(folder.join(file))
}

#[tauri::command]
pub async fn db_delete_backup(app: State<'_, App>, id: i64, file: String) -> Result<(), String> {
    blocking(app, move |a| {
        let path = backup_path(&a.backups_folder(id)?, &file)?;
        std::fs::remove_file(path).map_err(|e| tr!("Não foi possível excluir: {e}", "Could not delete: {e}"))?;
        a.db
            .lock()
            .unwrap()
            .execute("DELETE FROM db_backup_notes WHERE project_id = ?1 AND file = ?2", params![id, file])
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await
}

/// Caminho completo, para mostrar o arquivo na pasta.
#[tauri::command]
pub async fn db_backup_path(app: State<'_, App>, id: i64, file: String) -> Result<String, String> {
    blocking(app, move |a| Ok(backup_path(&a.backups_folder(id)?, &file)?.to_string_lossy().into_owned())).await
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ColumnDiff {
    pub name: String,
    pub status: String,
    pub left_type: Option<String>,
    pub right_type: Option<String>,
    pub left_nullable: Option<bool>,
    pub right_nullable: Option<bool>,
    pub left_pk: Option<bool>,
    pub right_pk: Option<bool>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct TableSchemaDiff {
    pub table: String,
    pub status: String,
    pub columns: Vec<ColumnDiff>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct SchemaDiffResult {
    pub tables: Vec<TableSchemaDiff>,
    pub summary_same: usize,
    pub summary_changed: usize,
    pub summary_only_left: usize,
    pub summary_only_right: usize,
}

fn list_tables_sync(a: &App, id: i64, service: &str, database: &str) -> Result<Vec<DbTable>, String> {
    if service.starts_with(SQLITE_SERVICE_PREFIX) {
        let loaded = a.load(&a.project(id)?, false)?;
        let (_, db_file) = resolve_sqlite_file(&loaded.location.host_dir, service)?;
        let conn = Connection::open_with_flags(&db_file, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| tr!("Não foi possível abrir o SQLite: {e}", "Could not open SQLite: {e}"))?;
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .map_err(|e| e.to_string())?;
        let names: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        let mut tables = Vec::with_capacity(names.len());
        for name in names {
            let rows_estimate = if valid_ident(&name) {
                conn.query_row(&format!("SELECT COUNT(*) FROM \"{name}\""), [], |r| r.get::<_, i64>(0))
                    .unwrap_or(0)
            } else {
                0
            };
            tables.push(DbTable {
                name,
                rows_estimate,
                size: "SQLite".into(),
            });
        }
        return Ok(tables);
    }
    if !valid_database(database) {
        return Err(ts!("Banco inválido", "Invalid database").into());
    }
    let target = a.database(id, service)?;
    let sql = match target.engine {
        Engine::Postgres => "SELECT c.relname, COALESCE(c.reltuples::bigint, 0), pg_size_pretty(pg_total_relation_size(c.oid)) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = 'public' AND c.relkind IN ('r','p') ORDER BY 1;",
        Engine::MySql => "SELECT table_name, COALESCE(table_rows, 0), CONCAT(ROUND((COALESCE(data_length,0)+COALESCE(index_length,0))/1024, 1), ' KB') FROM information_schema.TABLES WHERE table_schema = DATABASE() ORDER BY 1;",
    };
    let out = target.run_sql(database, sql)?;
    let (records, _) = parse_rows(target.engine, &out, usize::MAX);
    Ok(records
        .into_iter()
        .skip(1)
        .filter(|r| r.len() >= 3)
        .map(|r| DbTable {
            name: r[0].clone(),
            rows_estimate: r[1].trim().parse::<i64>().unwrap_or(0).max(0),
            size: r[2].clone(),
        })
        .collect())
}

fn list_columns_sync(a: &App, id: i64, service: &str, database: &str, table: &str) -> Result<Vec<DbColumn>, String> {
    if !valid_ident(table) {
        return Err(ts!("Tabela inválida", "Invalid table").into());
    }
    if service.starts_with(SQLITE_SERVICE_PREFIX) {
        let loaded = a.load(&a.project(id)?, false)?;
        let (_, db_file) = resolve_sqlite_file(&loaded.location.host_dir, service)?;
        let conn = Connection::open_with_flags(&db_file, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| tr!("Não foi possível abrir o SQLite: {e}", "Could not open SQLite: {e}"))?;
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_info(\"{table}\")"))
            .map_err(|e| e.to_string())?;
        let cols = stmt
            .query_map([], |r| {
                let data_type: String = r.get::<_, String>(2).unwrap_or_default();
                let notnull: i64 = r.get(3)?;
                let default_val: Option<String> = r.get(4)?;
                let pk: i64 = r.get(5)?;
                Ok(DbColumn {
                    name: r.get(1)?,
                    data_type: if data_type.is_empty() { "ANY".into() } else { data_type },
                    nullable: notnull == 0,
                    default_val,
                    primary_key: pk > 0,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        return Ok(cols);
    }
    if !valid_database(database) {
        return Err(ts!("Banco inválido", "Invalid database").into());
    }
    let target = a.database(id, service)?;
    let sql = match target.engine {
        Engine::Postgres => format!(
            "SELECT a.attname, pg_catalog.format_type(a.atttypid, a.atttypmod), CASE WHEN a.attnotnull THEN 'NO' ELSE 'YES' END, COALESCE(pg_get_expr(d.adbin, d.adrelid), ''), CASE WHEN i.indisprimary THEN 'YES' ELSE 'NO' END FROM pg_attribute a JOIN pg_class c ON c.oid = a.attrelid JOIN pg_namespace n ON n.oid = c.relnamespace LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum LEFT JOIN pg_index i ON i.indrelid = c.oid AND a.attnum = ANY(i.indkey) AND i.indisprimary WHERE n.nspname = 'public' AND c.relname = '{table}' AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum;"
        ),
        Engine::MySql => format!(
            "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COALESCE(COLUMN_DEFAULT, ''), CASE WHEN COLUMN_KEY = 'PRI' THEN 'YES' ELSE 'NO' END FROM information_schema.COLUMNS WHERE table_schema = DATABASE() AND table_name = '{table}' ORDER BY ORDINAL_POSITION;"
        ),
    };
    let out = target.run_sql(database, &sql)?;
    let (records, _) = parse_rows(target.engine, &out, usize::MAX);
    Ok(records
        .into_iter()
        .skip(1)
        .filter(|r| r.len() >= 5)
        .map(|r| DbColumn {
            name: r[0].clone(),
            data_type: r[1].clone(),
            nullable: r[2].eq_ignore_ascii_case("YES"),
            default_val: (!r[3].is_empty() && r[3] != "NULL").then(|| r[3].clone()),
            primary_key: r[4].eq_ignore_ascii_case("YES"),
        })
        .collect())
}

pub fn diff_schemas(
    left: &BTreeMap<String, Vec<DbColumn>>,
    right: &BTreeMap<String, Vec<DbColumn>>,
) -> SchemaDiffResult {
    let mut table_names: Vec<String> = left
        .keys()
        .chain(right.keys())
        .cloned()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    table_names.sort();

    let mut tables = Vec::with_capacity(table_names.len());
    let mut summary_same = 0usize;
    let mut summary_changed = 0usize;
    let mut summary_only_left = 0usize;
    let mut summary_only_right = 0usize;

    for table in table_names {
        match (left.get(&table), right.get(&table)) {
            (Some(lcols), None) => {
                summary_only_left += 1;
                let columns = lcols
                    .iter()
                    .map(|c| ColumnDiff {
                        name: c.name.clone(),
                        status: "removed".into(),
                        left_type: Some(c.data_type.clone()),
                        right_type: None,
                        left_nullable: Some(c.nullable),
                        right_nullable: None,
                        left_pk: Some(c.primary_key),
                        right_pk: None,
                    })
                    .collect();
                tables.push(TableSchemaDiff {
                    table,
                    status: "only_left".into(),
                    columns,
                });
            }
            (None, Some(rcols)) => {
                summary_only_right += 1;
                let columns = rcols
                    .iter()
                    .map(|c| ColumnDiff {
                        name: c.name.clone(),
                        status: "added".into(),
                        left_type: None,
                        right_type: Some(c.data_type.clone()),
                        left_nullable: None,
                        right_nullable: Some(c.nullable),
                        left_pk: None,
                        right_pk: Some(c.primary_key),
                    })
                    .collect();
                tables.push(TableSchemaDiff {
                    table,
                    status: "only_right".into(),
                    columns,
                });
            }
            (Some(lcols), Some(rcols)) => {
                let lmap: HashMap<&str, &DbColumn> = lcols.iter().map(|c| (c.name.as_str(), c)).collect();
                let rmap: HashMap<&str, &DbColumn> = rcols.iter().map(|c| (c.name.as_str(), c)).collect();
                let mut columns = Vec::new();
                let mut any_diff = false;

                for lc in lcols {
                    if let Some(rc) = rmap.get(lc.name.as_str()) {
                        let same = lc.data_type.eq_ignore_ascii_case(&rc.data_type)
                            && lc.nullable == rc.nullable
                            && lc.primary_key == rc.primary_key;
                        if !same {
                            any_diff = true;
                        }
                        columns.push(ColumnDiff {
                            name: lc.name.clone(),
                            status: if same { "same".into() } else { "changed".into() },
                            left_type: Some(lc.data_type.clone()),
                            right_type: Some(rc.data_type.clone()),
                            left_nullable: Some(lc.nullable),
                            right_nullable: Some(rc.nullable),
                            left_pk: Some(lc.primary_key),
                            right_pk: Some(rc.primary_key),
                        });
                    } else {
                        any_diff = true;
                        columns.push(ColumnDiff {
                            name: lc.name.clone(),
                            status: "removed".into(),
                            left_type: Some(lc.data_type.clone()),
                            right_type: None,
                            left_nullable: Some(lc.nullable),
                            right_nullable: None,
                            left_pk: Some(lc.primary_key),
                            right_pk: None,
                        });
                    }
                }
                for rc in rcols {
                    if !lmap.contains_key(rc.name.as_str()) {
                        any_diff = true;
                        columns.push(ColumnDiff {
                            name: rc.name.clone(),
                            status: "added".into(),
                            left_type: None,
                            right_type: Some(rc.data_type.clone()),
                            left_nullable: None,
                            right_nullable: Some(rc.nullable),
                            left_pk: None,
                            right_pk: Some(rc.primary_key),
                        });
                    }
                }
                let status = if any_diff {
                    summary_changed += 1;
                    "changed"
                } else {
                    summary_same += 1;
                    "same"
                };
                tables.push(TableSchemaDiff {
                    table,
                    status: status.into(),
                    columns,
                });
            }
            (None, None) => {}
        }
    }

    SchemaDiffResult {
        tables,
        summary_same,
        summary_changed,
        summary_only_left,
        summary_only_right,
    }
}

#[tauri::command]
pub async fn db_tables(app: State<'_, App>, id: i64, service: String, database: String) -> Result<Vec<DbTable>, String> {
    blocking(app, move |a| list_tables_sync(&a, id, &service, &database)).await
}

#[tauri::command]
pub async fn db_table_columns(
    app: State<'_, App>,
    id: i64,
    service: String,
    database: String,
    table: String,
) -> Result<Vec<DbColumn>, String> {
    blocking(app, move |a| list_columns_sync(&a, id, &service, &database, &table)).await
}

#[tauri::command]
pub async fn db_schema_diff(
    app: State<'_, App>,
    left_project_id: i64,
    left_service: String,
    left_database: String,
    right_project_id: i64,
    right_service: String,
    right_database: String,
) -> Result<SchemaDiffResult, String> {
    blocking(app, move |a| {
        let left_list = list_tables_sync(&a, left_project_id, &left_service, &left_database)?;
        let right_list = list_tables_sync(&a, right_project_id, &right_service, &right_database)?;
        let mut left_map = BTreeMap::new();
        for t in left_list {
            if valid_ident(&t.name) {
                let cols = list_columns_sync(&a, left_project_id, &left_service, &left_database, &t.name)?;
                left_map.insert(t.name, cols);
            }
        }
        let mut right_map = BTreeMap::new();
        for t in right_list {
            if valid_ident(&t.name) {
                let cols = list_columns_sync(&a, right_project_id, &right_service, &right_database, &t.name)?;
                right_map.insert(t.name, cols);
            }
        }
        Ok(diff_schemas(&left_map, &right_map))
    })
    .await
}

#[tauri::command]
pub async fn db_query(
    app: State<'_, App>,
    id: i64,
    service: String,
    database: String,
    sql: String,
) -> Result<QueryResult, String> {
    blocking(app, move |a| {
        if sql.trim().is_empty() {
            return Err(ts!("Informe uma consulta SQL", "Enter a SQL query").into());
        }
        if service.starts_with(SQLITE_SERVICE_PREFIX) {
            let loaded = a.load(&a.project(id)?, false)?;
            let (_, db_file) = resolve_sqlite_file(&loaded.location.host_dir, &service)?;
            return run_sqlite_query(&db_file, &sql);
        }
        if !valid_database(&database) {
            return Err(ts!("Banco inválido", "Invalid database").into());
        }
        let target = a.database(id, &service)?;
        let start = Instant::now();
        let out = target.run_sql(&database, &sql)?;
        let elapsed_ms = start.elapsed().as_millis() as u64;
        Ok(parse_query_output(target.engine, &out, elapsed_ms))
    })
    .await
}

#[tauri::command]
pub async fn db_saved_queries(app: State<'_, App>, id: i64) -> Result<Vec<SavedQuery>, String> {
    blocking(app, move |a| list_queries(&a.db.lock().unwrap(), id)).await
}

#[tauri::command]
pub async fn db_save_query(
    app: State<'_, App>,
    id: i64,
    query_id: Option<i64>,
    name: String,
    sql: String,
    favorite: bool,
) -> Result<Vec<SavedQuery>, String> {
    blocking(app, move |a| save_query(&a.db.lock().unwrap(), id, query_id, &name, &sql, favorite, crate::now())).await
}

#[tauri::command]
pub async fn db_delete_query(app: State<'_, App>, query_id: i64) -> Result<(), String> {
    blocking(app, move |a| delete_query(&a.db.lock().unwrap(), query_id)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconhece_bancos_e_nomes() {
        assert_eq!(engine_of("postgres:16-alpine"), Some(Engine::Postgres));
        assert_eq!(engine_of("postgis/postgis:16-3.4"), Some(Engine::Postgres));
        assert_eq!(engine_of("registry.local:5000/library/mariadb@sha256:abc"), Some(Engine::MySql));
        assert_eq!(engine_of("mysql/mysql-server:8.0"), Some(Engine::MySql));
        assert_eq!(engine_of("phpmyadmin"), None);
        assert_eq!(engine_of("redis:7"), None);

        for bad in ["", "-x", "a b", "a;drop", "a`b", "mysql", "template1", "a~b"] {
            assert!(!valid_database(bad), "{bad}");
        }
        assert!(valid_database("minha_loja-2"));

        let backup = parse_backup("db~loja~1700000000~auto.sql", 10).unwrap();
        assert!(backup.automatic && backup.database == "loja" && backup.created == 1_700_000_000);
        assert_eq!(parse_backup("notas.sql", 1), None);
        assert!(backup_path(Path::new("x"), "../a~b~1~auto.sql").is_err());
        assert_ne!(folder_name("Loja", "~/a"), folder_name("Loja", "~/b"));

        let my = |line| database_in(Engine::MySql, line);
        assert_eq!(my("USE `prod`;").as_deref(), Some("prod"));
        assert_eq!(my("CREATE DATABASE /*!32312 IF NOT EXISTS*/ `prod` /*!40100 DEFAULT CHARACTER SET utf8mb4 */;").as_deref(), Some("prod"));
        assert_eq!(my("drop database if exists prod;").as_deref(), Some("prod"));
        assert_eq!(my("INSERT INTO t VALUES ('use prod');"), None);
        assert_eq!(database_in(Engine::Postgres, "\\connect prod").as_deref(), Some("prod"));

        let file = std::env::temp_dir().join(format!("sheepdesk-dump-{}.sql", std::process::id()));
        std::fs::write(&file, "COPY public.t (x) FROM stdin;\ndrop database antiga\n\\.\nSELECT 1;\n").unwrap();
        assert_eq!(other_database(Engine::Postgres, &file, "loja"), Ok(None));
        std::fs::write(&file, "USE `loja`;\nDROP TABLE t;\nUSE prod;\n").unwrap();
        assert_eq!(other_database(Engine::MySql, &file, "loja"), Ok(Some("prod".into())));
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn valida_identificadores() {
        assert!(valid_ident("users"));
        assert!(valid_ident("user_roles_2024"));
        for bad in ["", "users-1", "users;drop", "a.b", "a b", "users'", &("a".repeat(129))] {
            assert!(!valid_ident(bad), "{bad}");
        }
    }

    #[test]
    fn interpreta_csv_e_tsv() {
        let csv = "id,nome,bio\n1,\"Silva, Ana\",\"linha1\nlinha2\"\n2,\"Disse \"\"oi\"\"\",\n";
        let (rows, truncated) = parse_csv_rows(csv, 10);
        assert!(!truncated);
        assert_eq!(
            rows,
            vec![
                vec!["id", "nome", "bio"],
                vec!["1", "Silva, Ana", "linha1\nlinha2"],
                vec!["2", "Disse \"oi\"", ""],
            ]
        );

        let csv_trunc = "c\n1\n2\n3\n";
        let (rows, truncated) = parse_csv_rows(csv_trunc, 3);
        assert!(truncated);
        assert_eq!(rows.len(), 3);

        let tsv = "id\tname\tnote\n1\tAna\t\\N\n2\t\ttexto\n";
        let (rows, truncated) = parse_tsv_rows(tsv, 10);
        assert!(!truncated);
        assert_eq!(
            rows,
            vec![
                vec!["id", "name", "note"],
                vec!["1", "Ana", "NULL"],
                vec!["2", "", "texto"],
            ]
        );

        let cmd_res = parse_query_output(Engine::Postgres, "UPDATE 3\n", 12);
        assert_eq!(cmd_res.columns, vec!["Resultado"]);
        assert_eq!(cmd_res.rows, vec![vec!["UPDATE 3"]]);

        let empty_res = parse_query_output(Engine::MySql, "", 5);
        assert_eq!(empty_res.columns, vec!["Resultado"]);
        assert_eq!(empty_res.rows, vec![vec!["OK"]]);
    }

    #[test]
    fn notas_de_backup_e_queries_no_sqlite() {
        let db = Connection::open_in_memory().unwrap();
        prepare(&db).unwrap();
        prepare(&db).unwrap(); // idempotente

        set_backup_note(&db, 1, "db~loja~1~manual.sql", "  Antes da migração  ", Some("feat/pagamentos")).unwrap();
        set_backup_label(&db, 2, "db~outro~1~manual.sql", "Outro").unwrap();
        let notes = backup_notes(&db, 1).unwrap();
        assert_eq!(
            notes.get("db~loja~1~manual.sql"),
            Some(&(Some("Antes da migração".into()), Some("feat/pagamentos".into())))
        );

        set_backup_note(&db, 1, "db~loja~1~manual.sql", "   ", Some("")).unwrap();
        assert!(backup_notes(&db, 1).unwrap().is_empty());

        let sqlite_snap = parse_backup("sqlite~app~1700000001~manual.sqlite", 512).unwrap();
        assert_eq!(sqlite_snap.engine.as_deref(), Some("SQLite"));
        assert!(!sqlite_snap.automatic);

        set_backup_label(&db, 1, "db~loja~2~manual.sql", "Para remover").unwrap();

        let saved = save_query(&db, 1, None, "Usuários", "SELECT * FROM users;", false, 100).unwrap();
        assert_eq!(saved.len(), 1);
        let qid = saved[0].id;
        assert_eq!(saved[0].name, "Usuários");
        assert!(!saved[0].favorite);

        let saved = save_query(&db, 1, Some(qid), "Ativos", "SELECT * FROM users WHERE active = 1;", true, 200).unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].name, "Ativos");
        assert!(saved[0].favorite);

        assert!(save_query(&db, 1, None, "   ", "SELECT 1;", false, 300).is_err());
        assert!(save_query(&db, 1, None, "Vazia", "   ", false, 300).is_err());

        delete_query(&db, qid).unwrap();
        assert!(list_queries(&db, 1).unwrap().is_empty());

        save_query(&db, 1, None, "Q1", "SELECT 1;", false, 400).unwrap();
        forget_project(&db, 1).unwrap();
        assert!(backup_notes(&db, 1).unwrap().is_empty());
        assert!(list_queries(&db, 1).unwrap().is_empty());
        assert_eq!(backup_notes(&db, 2).unwrap().len(), 1);
    }

    #[test]
    fn detecta_e_limpa_snapshots_sqlite_e_backups_automaticos() {
        let dir = std::env::temp_dir().join(format!("sheepdesk-sqlite-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("database")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules")).unwrap();
        std::fs::write(dir.join("node_modules/skip.sqlite"), b"").unwrap();
        let db_path = dir.join("database/app.sqlite");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO items (name) VALUES ('a');")
            .unwrap();
        drop(conn);

        let detected = detect_sqlite_files(&dir);
        assert_eq!(detected, vec!["database/app.sqlite"]);

        let snap_dir = dir.join("snaps");
        let snap = backup_sqlite(&snap_dir, "database/app.sqlite", &db_path, false, 1000).unwrap();
        assert_eq!(snap.engine.as_deref(), Some("SQLite"));

        let auto1 = backup_sqlite(&snap_dir, "database/app.sqlite", &db_path, true, 1001).unwrap();
        let auto2 = backup_sqlite(&snap_dir, "database/app.sqlite", &db_path, true, 1002).unwrap();
        let auto3 = backup_sqlite(&snap_dir, "database/app.sqlite", &db_path, true, 1003).unwrap();
        let mem = Connection::open_in_memory().unwrap();
        prepare(&mem).unwrap();
        set_backup_label(&mem, 9, &auto2.file, "Protegido").unwrap();

        let pruned = prune_auto_backups_in(&mem, &snap_dir, 9, 1).unwrap();
        assert_eq!(pruned, 1); // auto3 fica (keep=1), auto2 protegido, auto1 removido
        let rest: Vec<String> = list_backups(&snap_dir).into_iter().map(|b| b.file).collect();
        assert!(!rest.contains(&auto1.file));
        assert!(rest.contains(&auto2.file));
        assert!(rest.contains(&auto3.file));

        let q = run_sqlite_query(&db_path, "SELECT name FROM items").unwrap();
        assert_eq!(q.rows, vec![vec!["a"]]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compara_schemas_entre_dois_bancos() {
        let mut left = BTreeMap::new();
        left.insert(
            "users".into(),
            vec![
                DbColumn { name: "id".into(), data_type: "bigint".into(), nullable: false, default_val: None, primary_key: true },
                DbColumn { name: "email".into(), data_type: "varchar(120)".into(), nullable: false, default_val: None, primary_key: false },
                DbColumn { name: "legacy".into(), data_type: "text".into(), nullable: true, default_val: None, primary_key: false },
            ],
        );
        left.insert(
            "old_logs".into(),
            vec![DbColumn { name: "id".into(), data_type: "int".into(), nullable: false, default_val: None, primary_key: true }],
        );

        let mut right = BTreeMap::new();
        right.insert(
            "users".into(),
            vec![
                DbColumn { name: "id".into(), data_type: "BIGINT".into(), nullable: false, default_val: None, primary_key: true },
                DbColumn { name: "email".into(), data_type: "varchar(255)".into(), nullable: false, default_val: None, primary_key: false },
                DbColumn { name: "role".into(), data_type: "varchar(32)".into(), nullable: false, default_val: None, primary_key: false },
            ],
        );
        right.insert(
            "sessions".into(),
            vec![DbColumn { name: "id".into(), data_type: "uuid".into(), nullable: false, default_val: None, primary_key: true }],
        );

        let diff = diff_schemas(&left, &right);
        assert_eq!(diff.summary_same, 0);
        assert_eq!(diff.summary_changed, 1);
        assert_eq!(diff.summary_only_left, 1);
        assert_eq!(diff.summary_only_right, 1);
        let users = diff.tables.iter().find(|t| t.table == "users").unwrap();
        assert_eq!(users.status, "changed");
        assert_eq!(users.columns[0].status, "same");
        assert_eq!(users.columns[1].status, "changed");
        assert_eq!(users.columns[2].status, "removed");
        assert_eq!(users.columns[3].status, "added");
    }
}
