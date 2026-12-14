//! Banco de dados do projeto: console, backup e restauração.
//!
//! Tudo roda dentro do container, com as credenciais que ele já tem nas variáveis de
//! ambiente: o SheepDesk não lê nem guarda senha nenhuma.

use crate::runner::Location;
use crate::{blocking, sail, App};
use serde::Serialize;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tauri::State;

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
}

/// O nome do banco vai na variável `SD_DB`, nunca dentro do texto do comando.
fn script(engine: Engine, action: Action) -> String {
    let (prefix, body) = match engine {
        Engine::Postgres => (
            PG,
            match action {
                Action::List => r#"echo "${POSTGRES_DB:-$U}"; exec psql -U "$U" -d template1 -Atc "SELECT datname FROM pg_database WHERE NOT datistemplate ORDER BY 1""#,
                Action::Dump => r#"exec pg_dump -U "$U" "$SD_DB""#,
                Action::Recreate => r#"exec psql -U "$U" -d template1 -v ON_ERROR_STOP=1 -q -c "DROP DATABASE IF EXISTS \"$SD_DB\" WITH (FORCE)" -c "CREATE DATABASE \"$SD_DB\"""#,
                Action::Load => r#"exec psql -U "$U" -d "$SD_DB" -v ON_ERROR_STOP=1 -q -o /dev/null"#,
            },
        ),
        Engine::MySql => (
            MY,
            match action {
                Action::List => r#"echo "${MYSQL_DATABASE:-$MARIADB_DATABASE}"; exec "$CLI" -u"$U" -N -B -e "SHOW DATABASES""#,
                Action::Dump => r#"exec "$DUMP" -u"$U" --single-transaction --no-tablespaces --routines --triggers --events --hex-blob "$SD_DB""#,
                Action::Recreate => r#"exec "$CLI" -u"$U" -e "DROP DATABASE IF EXISTS \`$SD_DB\`; CREATE DATABASE \`$SD_DB\`""#,
                Action::Load => r#"exec "$CLI" -u"$U" "$SD_DB""#,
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
}

/// `serviço~banco~quando~tipo.sql`: `~` não aparece em nomes de serviço nem de banco.
fn parse_backup(file: &str, size: u64) -> Option<Backup> {
    let parts: Vec<&str> = file.strip_suffix(".sql")?.split('~').collect();
    let [service, database, created, kind] = parts[..] else { return None };
    Some(Backup {
        file: file.into(),
        service: service.into(),
        database: database.into(),
        created: created.parse().ok()?,
        size,
        automatic: kind == "auto",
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
        let failed = |e: std::io::Error| format!("Não foi possível falar com o banco: {e}");
        let mut command = self.command(action, database);
        command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(failed)?;
        let writer = input.zip(child.stdin.take()).map(|(mut file, mut pipe)| {
            std::thread::spawn(move || std::io::copy(&mut file, &mut pipe).map(|_| ()))
        });
        let mut stderr = child.stderr.take().ok_or("sem saída de erro")?;
        let errors = std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = stderr.read_to_end(&mut text);
            String::from_utf8_lossy(&text).trim().to_string()
        });
        let mut stdout = child.stdout.take().ok_or("sem saída")?;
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
            return Err(format!("O arquivo não foi lido até o fim: {e}"));
        }
        Ok(text)
    }

    fn backup(&self, folder: &Path, database: &str, automatic: bool, now: u64) -> Result<Backup, String> {
        std::fs::create_dir_all(folder).map_err(|e| format!("Não foi possível criar a pasta de backups: {e}"))?;
        let kind = if automatic { "auto" } else { "manual" };
        let mut created = now;
        let target = |at: u64| folder.join(format!("{}~{database}~{at}~{kind}.sql", self.service));
        while target(created).exists() {
            created += 1;
        }
        let partial = target(created).with_extension("part");
        let done = File::create(&partial)
            .map_err(|e| format!("Não foi possível criar o backup: {e}"))
            .and_then(|mut file| self.run(Action::Dump, database, None, Some(&mut file)))
            .and_then(|_| {
                let size = partial.metadata().map(|m| m.len()).unwrap_or(0);
                if size == 0 {
                    return Err("O banco não devolveu nada: o backup não foi salvo.".into());
                }
                std::fs::rename(&partial, target(created)).map_err(|e| format!("Não foi possível salvar o backup: {e}"))?;
                Ok(size)
            });
        match done {
            Ok(size) => {
                let file = target(created).file_name().unwrap_or_default().to_string_lossy().into_owned();
                parse_backup(&file, size).ok_or_else(|| "Nome de backup inválido".into())
            }
            Err(e) => {
                let _ = std::fs::remove_file(&partial);
                Err(e)
            }
        }
    }

    fn replace(&self, database: &str, source: &Path) -> Result<(), String> {
        let file = File::open(source).map_err(|e| format!("Não foi possível abrir o arquivo: {e}"))?;
        self.run(Action::Recreate, database, None, None)?;
        self.run(Action::Load, database, Some(file), None)?;
        Ok(())
    }

    /// Apaga o banco e o recria a partir do arquivo. O estado anterior é salvo antes e,
    /// se o arquivo falhar, volta sozinho.
    fn restore(&self, folder: &Path, database: &str, source: &Path, now: u64) -> Result<Backup, String> {
        if source.metadata().map(|m| !m.is_file() || m.len() == 0).unwrap_or(true) {
            return Err("O arquivo de backup está vazio ou não existe".into());
        }
        let safety = self
            .backup(folder, database, true, now)
            .map_err(|e| format!("Nada foi alterado: não consegui salvar o estado atual antes.\n{e}"))?;
        if let Err(problem) = self.replace(database, source) {
            return Err(match self.replace(database, &folder.join(&safety.file)) {
                Ok(()) => format!("A restauração falhou e o banco voltou ao estado anterior.\n{problem}"),
                Err(e) => format!("A restauração falhou e o estado anterior não voltou sozinho. Ele está no backup automático da lista.\n{problem}\n{e}"),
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
            .ok_or("Este serviço não é um banco que o SheepDesk conheça")?;
        if service.starts_with('-') || service.contains('~') {
            return Err("Serviço inválido".into());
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
                return Err("Já há um backup ou uma restauração em andamento neste projeto".into());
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

/// Os serviços do compose que são bancos.
#[tauri::command]
pub async fn db_services(app: State<'_, App>, id: i64) -> Result<Vec<DbService>, String> {
    blocking(app, move |a| {
        let config = a.load(&a.project(id)?, false)?.config;
        Ok(config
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
            .collect())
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
        let database = a.database(id, &service)?;
        let out = database.run(Action::List, "", None, None)?;
        let mut lines = out.lines().map(str::trim);
        let default = lines.next().unwrap_or_default().to_string();
        let names = lines.filter(|n| valid_database(n)).map(String::from).collect();
        Ok(Databases { names, default, console: console(database.engine) })
    })
    .await
}

#[tauri::command]
pub async fn db_backups(app: State<'_, App>, id: i64) -> Result<Vec<Backup>, String> {
    blocking(app, move |a| Ok(list_backups(&a.backups_folder(id)?))).await
}

#[tauri::command]
pub async fn db_backup(app: State<'_, App>, id: i64, service: String, database: String) -> Result<Backup, String> {
    blocking(app, move |a| {
        if !valid_database(&database) {
            return Err("Banco inválido".into());
        }
        let target = a.database(id, &service)?;
        let folder = a.backups_folder(id)?;
        a.exclusive(id, || target.backup(&folder, &database, false, crate::now() as u64))
    })
    .await
}

/// `source` é o nome de um backup da lista ou o caminho completo de um arquivo `.sql`.
#[tauri::command]
pub async fn db_restore(app: State<'_, App>, id: i64, service: String, database: String, source: String) -> Result<Backup, String> {
    blocking(app, move |a| {
        if !valid_database(&database) {
            return Err("Banco inválido".into());
        }
        let target = a.database(id, &service)?;
        let folder = a.backups_folder(id)?;
        let file = if parse_backup(&source, 0).is_some() && !source.contains(['/', '\\']) {
            folder.join(&source)
        } else {
            PathBuf::from(&source)
        };
        a.exclusive(id, || target.restore(&folder, &database, &file, crate::now() as u64))
    })
    .await
}

fn backup_path(folder: &Path, file: &str) -> Result<PathBuf, String> {
    if parse_backup(file, 0).is_none() || file.contains(['/', '\\']) {
        return Err("Backup inválido".into());
    }
    Ok(folder.join(file))
}

#[tauri::command]
pub async fn db_delete_backup(app: State<'_, App>, id: i64, file: String) -> Result<(), String> {
    blocking(app, move |a| {
        std::fs::remove_file(backup_path(&a.backups_folder(id)?, &file)?).map_err(|e| format!("Não foi possível excluir: {e}"))
    })
    .await
}

/// Caminho completo, para mostrar o arquivo na pasta.
#[tauri::command]
pub async fn db_backup_path(app: State<'_, App>, id: i64, file: String) -> Result<String, String> {
    blocking(app, move |a| Ok(backup_path(&a.backups_folder(id)?, &file)?.to_string_lossy().into_owned())).await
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
    }
}
