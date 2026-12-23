//! Banco do servidor, somente leitura (etapa 3).
//!
//! Caminho escolhido: o cliente do banco (`psql` ou `mysql`) roda NO SERVIDOR, pela mesma conexão
//! SSH segura das outras operações, com argv fixo. A senha e o texto da consulta vão pela entrada
//! padrão (dentro do canal cifrado do ssh): nunca em argv, no `ps`, em logs ou na auditoria. Um
//! script fixo de uma linha lê a senha da primeira linha para a variável que o cliente entende
//! (`PGPASSWORD`/`MYSQL_PWD`, que só o próprio usuário e o root enxergam) e executa o cliente; o
//! resto da entrada é o SQL. Sem túnel: o banco nunca fica acessível por uma porta no computador.
//!
//! Camadas (todas obrigatórias):
//! 1. usuário do banco só de leitura, recomendado, e um aviso se a consulta de privilégios
//!    encontrar permissão de escrita;
//! 2. sessão em modo somente leitura (`default_transaction_read_only` + `BEGIN READ ONLY` no
//!    Postgres; `SET SESSION TRANSACTION READ ONLY` + `START TRANSACTION READ ONLY` no MySQL), e
//!    `ROLLBACK` no fim;
//! 3. o filtro de `sqlguard.rs` (uma instrução SELECT/EXPLAIN/SHOW/DESCRIBE);
//! 4. tetos: linhas (cursor no Postgres, `sql_select_limit` no MySQL), tempo da instrução
//!    (`statement_timeout`, `max_execution_time`/`max_statement_time`), tempo do processo, bytes
//!    da resposta e o limite por minuto do servidor;
//! 5. mascaramento no computador, antes de mostrar e antes de ir à IA;
//! 6. esquema por consultas fixas, sem dados.

use crate::sqlguard::{self, Checked, Engine};
use crate::ssh::{self, Captured, Limits, Ssh, Target};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_ROWS: usize = 200;
pub const MAX_ROWS: usize = 1000;
/// Tempo máximo de uma instrução no banco.
pub const STATEMENT_SECS: u64 = 15;
const CELL_CHARS: usize = 4000;
const QUERY: Limits = Limits { timeout: Duration::from_secs(STATEMENT_SECS + 15), max_bytes: 2 * 1024 * 1024 };
const SCHEMA_LIMITS: Limits = Limits { timeout: Duration::from_secs(40), max_bytes: 4 * 1024 * 1024 };
/// Marca no começo do erro: o front mostra a confirmação de produção e tenta de novo.
pub const CONFIRM_NEEDED: &str = "CONFIRMAR_PRODUCAO";
const MAX_DATABASES: usize = 5;

/// Um banco liberado no servidor. A senha nunca fica aqui (fica no cofre do sistema).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DbConfig {
    /// Identificador curto ("db1"), dado pelo app.
    pub id: String,
    pub label: String,
    /// "postgres", "mysql" ou "mariadb".
    pub engine: String,
    /// Endereço DENTRO do servidor (padrão 127.0.0.1).
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    /// Nomes de coluna mascarados (lista padrão editável).
    pub mask_columns: Vec<String>,
    pub mask_emails: bool,
}

impl DbConfig {
    pub fn engine(&self) -> Result<Engine, String> {
        Engine::parse(&self.engine)
    }
}

fn valid_name(text: &str, what: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err(tr!("Informe o {what} do banco.", "Enter the database {what}."));
    }
    // Sem "=", espaço ou aspas: o psql leria "nome=valor" como texto de conexão.
    if t.len() > 63 || t.starts_with('-') || !t.chars().all(|c| c.is_ascii_alphanumeric() || "_.$-".contains(c)) {
        return Err(tr!("{} do banco inválido: use letras, números, \"_\", \".\", \"$\" ou \"-\" (sem começar com \"-\").", "Invalid database {}: use letters, numbers, \"_\", \".\", \"$\" or \"-\" (not starting with \"-\").", if crate::i18n::lang() == crate::i18n::Lang::En { what.to_string() } else { capitalize(what) }));
    }
    Ok(t.to_string())
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Confere os bancos do cadastro e dá um id aos novos.
pub fn validate_all(input: &[DbConfig]) -> Result<Vec<DbConfig>, String> {
    if input.len() > MAX_DATABASES {
        return Err(tr!("No máximo {MAX_DATABASES} bancos por servidor.", "At most {MAX_DATABASES} databases per server."));
    }
    let mut out: Vec<DbConfig> = Vec::new();
    for d in input {
        let engine = Engine::parse(d.engine.trim())?;
        let host = if d.host.trim().is_empty() { "127.0.0.1".to_string() } else { d.host.trim().to_string() };
        ssh::valid_host(&host).map_err(|e| tr!("Banco: {e}", "Database: {e}"))?;
        let port = if d.port == 0 {
            if engine == Engine::Postgres { 5432 } else { 3306 }
        } else {
            d.port
        };
        let label = d.label.trim().to_string();
        if label.chars().count() > 60 || label.chars().any(char::is_control) {
            return Err(ts!("O nome do banco no cadastro tem de ter até 60 caracteres.", "The database name in the settings must have up to 60 characters.").into());
        }
        let database = valid_name(&d.database, ts!("nome", "name"))?;
        let user = valid_name(&d.user, ts!("usuário", "user"))?;
        let id = d.id.trim().to_string();
        if !id.is_empty() && (id.len() > 20 || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')) {
            return Err(ts!("Identificador de banco inválido.", "Invalid database identifier.").into());
        }
        let mask_columns = sqlguard::valid_terms(&d.mask_columns)?;
        out.push(DbConfig {
            id,
            label: if label.is_empty() { database.clone() } else { label },
            engine: engine.name().into(),
            host,
            port,
            database,
            user,
            mask_columns,
            mask_emails: d.mask_emails,
        });
    }
    // Ids: os que vieram ficam (sem repetir); os novos recebem o próximo livre.
    let mut used: HashSet<String> = HashSet::new();
    for d in out.iter_mut() {
        if !d.id.is_empty() && !used.insert(d.id.clone()) {
            d.id.clear();
        }
    }
    let mut n = 1;
    for d in out.iter_mut().filter(|d| d.id.is_empty()) {
        while used.contains(&format!("db{n}")) {
            n += 1;
        }
        d.id = format!("db{n}");
        used.insert(d.id.clone());
    }
    Ok(out)
}

pub fn vault_name(server_id: i64, db_id: &str) -> String {
    format!("server-db-{server_id}-{db_id}")
}

pub fn valid_password(password: &str) -> Result<(), String> {
    if password.is_empty() {
        return Err(ts!("Informe a senha.", "Enter the password.").into());
    }
    if password.len() > 1024 || password.contains(['\n', '\r', '\0']) {
        return Err(ts!("A senha não pode ter quebra de linha (nem passar de 1024 caracteres).", "The password cannot have a line break (or be longer than 1024 characters).").into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// O que roda no servidor.

/// Lê a senha da primeira linha da entrada para a variável do cliente e executa o cliente (argv
/// fixo, em "$@"). Nada de texto livre: o script é este, sempre.
pub const PG_SCRIPT: &str = "IFS= read -r PGPASSWORD || exit 97; export PGPASSWORD; PGCONNECT_TIMEOUT=10; export PGCONNECT_TIMEOUT; exec \"$@\"";
pub const MY_SCRIPT: &str = "IFS= read -r MYSQL_PWD || exit 97; export MYSQL_PWD; exec \"$@\"";

/// argv no servidor (sem senha e sem SQL).
pub fn argv(cfg: &DbConfig) -> Result<Vec<String>, String> {
    let engine = cfg.engine()?;
    ssh::valid_host(&cfg.host)?;
    valid_name(&cfg.database, ts!("nome", "name"))?;
    valid_name(&cfg.user, ts!("usuário", "user"))?;
    let port = cfg.port.to_string();
    let mut a: Vec<String> = vec!["sh".into(), "-c".into()];
    match engine {
        Engine::Postgres => {
            a.push(PG_SCRIPT.into());
            a.push("sheepdesk-db".into());
            a.extend(
                ["psql", "-X", "-q", "-w", "--csv", "-P", "null=NULL", "-v", "ON_ERROR_STOP=1", "-h", &cfg.host, "-p", &port, "-U", &cfg.user, "-d", &cfg.database]
                    .map(String::from),
            );
        }
        Engine::Mysql | Engine::Mariadb => {
            a.push(MY_SCRIPT.into());
            a.push("sheepdesk-db".into());
            let db = format!("--database={}", cfg.database);
            let user = format!("--user={}", cfg.user);
            let host = format!("--host={}", cfg.host);
            let port = format!("--port={port}");
            a.extend(
                [
                    "mysql", "--no-defaults", "--protocol=TCP", &host, &port, &user, &db, "--batch", "--connect-timeout=10", "--local-infile=0",
                    "--default-character-set=utf8mb4",
                ]
                .map(String::from),
            );
        }
    }
    Ok(a)
}

/// O SQL completo enviado (depois da linha da senha). `checked` já passou pelo filtro.
pub fn script(engine: Engine, checked: &Checked, max_rows: usize) -> String {
    let fetch = max_rows + 1;
    match engine {
        Engine::Postgres => {
            let body = if checked.kind == "select" {
                // Cursor: o banco só entrega as primeiras linhas.
                format!("DECLARE sheepdesk_c NO SCROLL CURSOR FOR {};\nFETCH FORWARD {fetch} FROM sheepdesk_c;\n", checked.sql)
            } else {
                format!("{};\n", checked.sql)
            };
            format!("{}{body}ROLLBACK;\n", pg_preamble())
        }
        Engine::Mysql | Engine::Mariadb => format!("{}{};\nROLLBACK;\n", my_preamble(engine, Some(fetch)), checked.sql),
    }
}

fn pg_preamble() -> String {
    format!(
        "SET statement_timeout = '{STATEMENT_SECS}s';\nSET lock_timeout = '3s';\nSET idle_in_transaction_session_timeout = '60s';\nSET default_transaction_read_only = on;\nBEGIN READ ONLY;\n"
    )
}

fn my_preamble(engine: Engine, select_limit: Option<usize>) -> String {
    let timeout = if engine == Engine::Mariadb {
        format!("SET SESSION max_statement_time = {STATEMENT_SECS};\n")
    } else {
        format!("SET SESSION max_execution_time = {};\n", STATEMENT_SECS * 1000)
    };
    let limit = select_limit.map(|n| format!("SET SESSION sql_select_limit = {n};\n")).unwrap_or_default();
    format!("SET SESSION TRANSACTION READ ONLY;\n{timeout}SET SESSION lock_wait_timeout = 5;\n{limit}START TRANSACTION READ ONLY;\n")
}

/// Erros do cliente do banco em português.
pub fn friendly(raw: &str, cfg: &DbConfig, port: u16) -> String {
    let clean = ssh::sanitize(raw);
    let l = clean.to_lowercase();
    let has = |s: &str| l.contains(s);
    let client = if cfg.engine == "postgres" { ts!("psql (pacote postgresql-client)", "psql (postgresql-client package)") } else { ts!("mysql (pacote mysql-client ou mariadb-client)", "mysql (mysql-client or mariadb-client package)") };
    let msg = if has("caching_sha2_password") && (has("could not be loaded") || has("cannot be loaded")) {
        ts!("O cliente mysql do servidor não tem o plugin de autenticação do MySQL 8 (caching_sha2_password). Instale o pacote do conector (ex.: mariadb-connector-c no Alpine) ou use o cliente do MySQL.", "The server's mysql client does not have the MySQL 8 authentication plugin (caching_sha2_password). Install the connector package (e.g. mariadb-connector-c on Alpine) or use the MySQL client.").to_string()
    } else if has("password authentication failed") || has("access denied for user") || has("error 1045") || has("no password supplied") {
        ts!("O banco recusou o usuário ou a senha. Confira o usuário no cadastro e a senha guardada no cofre.", "The database refused the user or the password. Check the user in the settings and the password stored in the keychain.").to_string()
    } else if has("psql: not found") || has("mysql: not found") || has("command not found") || (has("exec:") && has("not found")) {
        tr!("O cliente do banco não está instalado no servidor: instale o {client}.", "The database client is not installed on the server: install {client}.")
    } else if has("connection refused") || has("can't connect") || has("could not connect") || has("error 2003") || has("error 2002") {
        tr!("O banco não respondeu em {}:{} dentro do servidor. Confira o endereço e a porta no cadastro.", "The database did not respond at {}:{} inside the server. Check the address and port in the settings.", cfg.host, cfg.port)
    } else if has("read-only transaction") || has("read only transaction") || has("error 1792") || has("cannot execute statement in a read only") {
        ts!("O banco recusou: a sessão é somente leitura (nada pode ser alterado).", "The database refused: the session is read-only (nothing can be changed).").to_string()
    } else if has("statement timeout") || has("max_execution_time") || has("max_statement_time") || has("query execution was interrupted") || has("error 3024") {
        tr!("A consulta passou de {STATEMENT_SECS} s e foi interrompida pelo banco. Use filtros ou menos linhas.", "The query went over {STATEMENT_SECS} s and was interrupted by the database. Use filters or fewer rows.")
    } else if has("permission denied for") || has("command denied") || has("error 1142") || has("error 1044") {
        ts!("Sem permissão no banco para isso (o usuário do banco não pode ler essa tabela ou visão).", "No permission in the database for this (the database user cannot read this table or view).").to_string()
    } else if has("does not exist") && has("database") || has("unknown database") {
        tr!("O banco \"{}\" não existe no servidor de banco.", "The database \"{}\" does not exist on the database server.", cfg.database)
    } else if has("syntax error") || has("error 1064") {
        ts!("Erro de sintaxe na consulta.", "Syntax error in the query.").to_string()
    } else if has("does not exist") || has("doesn't exist") || has("unknown column") || has("error 1146") || has("error 1054") {
        ts!("Tabela ou coluna não encontrada.", "Table or column not found.").to_string()
    } else if l.trim().is_empty() {
        ts!("O cliente do banco falhou sem mensagem.", "The database client failed without a message.").to_string()
    } else {
        ts!("O banco devolveu um erro.", "The database returned an error.").to_string()
    };
    let detail: Vec<&str> = clean
        .lines()
        .map(str::trim)
        .filter(|x| !x.is_empty() && !x.to_lowercase().contains("deprecated program name") && !x.contains("Using a password on the command line"))
        .collect();
    if detail.is_empty() {
        return msg;
    }
    let _ = port;
    let tail = detail[detail.len().saturating_sub(4)..].join(" · ");
    format!("{msg}{}{}", ssh::DETAIL, ssh::cut(&crate::remote::redact(&tail), 500))
}

/// Roda um script SQL no servidor. A senha e o SQL vão pela entrada (nunca em argv).
pub fn run_script(ssh: &Ssh, t: &Target, cfg: &DbConfig, password: &str, sql: &str, limits: Limits) -> Result<Captured, String> {
    valid_password(password)?;
    let args = argv(cfg)?;
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut input = Vec::with_capacity(password.len() + sql.len() + 2);
    input.extend_from_slice(password.as_bytes());
    input.push(b'\n');
    input.extend_from_slice(sql.as_bytes());
    let out = ssh.exec_input(t, &refs, Some(input), limits)?;
    if out.code == Some(97) {
        return Err(ts!("O servidor não recebeu a senha do banco (entrada fechada).", "The server did not receive the database password (input closed).").into());
    }
    if out.code.is_some() && out.code != Some(0) {
        let raw = if out.stderr.trim().is_empty() { &out.stdout } else { &out.stderr };
        return Err(friendly(raw, cfg, t.port));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------
// Leitura da resposta (dado não confiável).

/// CSV (RFC 4180) do `psql --csv`.
pub fn parse_csv(input: &str, max: usize) -> (Vec<Vec<String>>, bool) {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => {
                quoted = true;
                started = true;
            }
            ',' => {
                row.push(std::mem::take(&mut field));
                started = true;
            }
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut row));
                started = false;
                if records.len() > max {
                    records.truncate(max);
                    return (records, true);
                }
            }
            c => {
                field.push(c);
                started = true;
            }
        }
    }
    if started || !field.is_empty() || !row.is_empty() {
        row.push(field);
        records.push(row);
    }
    let over = records.len() > max;
    records.truncate(max);
    (records, over)
}

/// TSV do `mysql --batch` (com `\t`, `\n`, `\\` e `\0` escapados).
pub fn parse_tsv(input: &str, max: usize) -> (Vec<Vec<String>>, bool) {
    let unescape = |cell: &str| {
        let mut out = String::with_capacity(cell.len());
        let mut it = cell.chars();
        while let Some(c) = it.next() {
            if c == '\\' {
                match it.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('0') => out.push_str("\\0"),
                    Some('\\') => out.push('\\'),
                    Some(o) => {
                        out.push('\\');
                        out.push(o);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        out
    };
    let mut records = Vec::new();
    for line in input.lines() {
        records.push(line.split('\t').map(unescape).collect::<Vec<_>>());
        if records.len() > max {
            records.truncate(max);
            return (records, true);
        }
    }
    (records, false)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Mais linhas que o teto (ou resposta cortada pelo teto de bytes).
    pub truncated: bool,
    pub bytes: usize,
}

/// Cabeçalho + linhas, limpos (escapes de terminal fora, células longas cortadas).
pub fn parse_table(engine: Engine, out: &Captured, max_rows: usize) -> Table {
    let (records, over) = if engine == Engine::Postgres { parse_csv(&out.stdout, max_rows + 1) } else { parse_tsv(&out.stdout, max_rows + 1) };
    let mut it = records.into_iter();
    let clean = |c: String| ssh::cut(&ssh::sanitize(&c), CELL_CHARS);
    let columns: Vec<String> = it.next().unwrap_or_default().into_iter().map(clean).collect();
    let mut rows: Vec<Vec<String>> = it.map(|r| r.into_iter().map(clean).collect()).collect();
    let truncated = over || rows.len() > max_rows || out.truncated;
    rows.truncate(max_rows);
    Table { columns, rows, truncated, bytes: out.bytes() }
}

// ---------------------------------------------------------------------------------------
// Operações.

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub truncated: bool,
    pub masked_columns: Vec<String>,
    pub masked_cells: usize,
    pub row_count: usize,
    pub elapsed_ms: u64,
    pub bytes: usize,
    pub max_rows: usize,
    /// O texto que foi ao banco (sem comentários).
    pub sql: String,
}

/// Uma consulta do usuário (ou da IA): filtro, sessão só leitura, tetos e mascaramento.
pub fn query(ssh: &Ssh, t: &Target, cfg: &DbConfig, password: &str, sql: &str, max_rows: Option<usize>) -> Result<QueryResult, String> {
    let engine = cfg.engine()?;
    let checked = sqlguard::check(sql, engine)?;
    let max_rows = max_rows.unwrap_or(DEFAULT_ROWS).clamp(1, MAX_ROWS);
    let started = Instant::now();
    let out = run_script(ssh, t, cfg, password, &script(engine, &checked, max_rows), QUERY)?;
    let table = parse_table(engine, &out, max_rows);
    let masked = sqlguard::mask(table.columns, table.rows, &cfg.mask_columns, cfg.mask_emails);
    Ok(QueryResult {
        row_count: masked.rows.len(),
        columns: masked.columns,
        rows: masked.rows,
        truncated: table.truncated,
        masked_columns: masked.masked_columns,
        masked_cells: masked.masked_cells,
        elapsed_ms: started.elapsed().as_millis() as u64,
        bytes: table.bytes,
        max_rows,
        sql: checked.sql,
    })
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Privileges {
    pub user: String,
    /// Só leitura, pelo que o banco informou.
    pub read_only: bool,
    pub warnings: Vec<String>,
}

pub const PG_PRIVILEGES: &str = "SELECT current_user AS usuario, r.rolsuper::text AS superusuario, r.rolcreatedb::text AS cria_banco, r.rolcreaterole::text AS cria_papel, \
(SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.relkind IN ('r','p') AND n.nspname NOT IN ('pg_catalog','information_schema') AND n.nspname NOT LIKE 'pg_toast%' \
AND (has_table_privilege(c.oid, 'INSERT') OR has_table_privilege(c.oid, 'UPDATE') OR has_table_privilege(c.oid, 'DELETE') OR has_table_privilege(c.oid, 'TRUNCATE')))::text AS tabelas_com_escrita, \
has_database_privilege(current_database(), 'CREATE')::text AS cria_no_banco, \
(SELECT count(*) FROM pg_namespace n WHERE left(n.nspname, 3) <> 'pg_' AND n.nspname <> 'information_schema' AND has_schema_privilege(n.oid, 'CREATE'))::text AS esquemas_com_criacao \
FROM pg_roles r WHERE r.rolname = current_user";

/// Interpreta a consulta de privilégios do Postgres.
pub fn pg_privileges(table: &Table) -> Result<Privileges, String> {
    let row = table.rows.first().ok_or(ts!("O banco não informou os privilégios.", "The database did not report the privileges."))?;
    let get = |name: &str| table.columns.iter().position(|c| c == name).and_then(|i| row.get(i)).map(String::as_str).unwrap_or("");
    let mut w = Vec::new();
    if get("superusuario") == "true" {
        w.push(ts!("O usuário do banco é SUPERUSUÁRIO: pode tudo, inclusive ler arquivos do servidor. Use um usuário só de leitura.", "The database user is a SUPERUSER: it can do anything, including reading files on the server. Use a read-only user.").to_string());
    }
    let tables: u64 = get("tabelas_com_escrita").parse().unwrap_or(0);
    if tables > 0 {
        w.push(tr!("O usuário pode escrever (INSERT/UPDATE/DELETE/TRUNCATE) em {tables} tabela(s). A sessão é somente leitura, mas o recomendado é um usuário só com SELECT.", "The user can write (INSERT/UPDATE/DELETE/TRUNCATE) to {tables} table(s). The session is read-only, but a user with only SELECT is recommended."));
    }
    if get("cria_banco") == "true" || get("cria_papel") == "true" {
        w.push(ts!("O usuário pode criar bancos ou papéis.", "The user can create databases or roles.").to_string());
    }
    let schemas: u64 = get("esquemas_com_criacao").parse().unwrap_or(0);
    if get("cria_no_banco") == "true" || schemas > 0 {
        w.push(ts!("O usuário pode criar objetos (esquemas ou tabelas) neste banco.", "The user can create objects (schemas or tables) in this database.").to_string());
    }
    Ok(Privileges { user: ssh::cut(get("usuario"), 64), read_only: w.is_empty(), warnings: w })
}

/// Interpreta o `SHOW GRANTS` do MySQL/MariaDB.
pub fn my_privileges(table: &Table) -> Privileges {
    const WRITE: &[&str] = &[
        "ALL PRIVILEGES", "INSERT", "UPDATE", "DELETE", "CREATE", "DROP", "ALTER", "INDEX", "TRIGGER", "EVENT", "EXECUTE", "LOCK TABLES",
        "CREATE VIEW", "CREATE ROUTINE", "ALTER ROUTINE", "REFERENCES", "CREATE TEMPORARY TABLES",
    ];
    const DANGER: &[&str] = &["FILE", "SUPER", "PROCESS", "RELOAD", "SHUTDOWN", "CREATE USER", "GRANT OPTION", "REPLICATION"];
    let mut w = Vec::new();
    let mut user = String::new();
    for line in table.rows.iter().filter_map(|r| r.first()) {
        let up = line.to_uppercase();
        let Some(rest) = up.strip_prefix("GRANT ") else { continue };
        let privs = rest.split(" ON ").next().unwrap_or("");
        if user.is_empty() {
            user = line.rsplit(" TO ").next().unwrap_or("").chars().take(80).collect();
        }
        let list: Vec<&str> = privs.split(',').map(str::trim).collect();
        let writes: Vec<&str> = list.iter().copied().filter(|p| WRITE.iter().any(|x| p.starts_with(x))).collect();
        let dangers: Vec<&str> = list.iter().copied().filter(|p| DANGER.iter().any(|x| p.starts_with(x)) || p.ends_with("_ADMIN")).collect();
        let on = rest.split(" ON ").nth(1).and_then(|r| r.split(" TO ").next()).unwrap_or("").trim();
        if !writes.is_empty() {
            w.push(tr!("O usuário tem permissão de escrita ({}) em {on}. A sessão é somente leitura, mas o recomendado é um usuário só com SELECT.", "The user has write permission ({}) on {on}. The session is read-only, but a user with only SELECT is recommended.", writes.join(", ")));
        }
        if !dangers.is_empty() {
            w.push(tr!("O usuário tem privilégios administrativos ({}) em {on}. FILE permite ler arquivos do servidor.", "The user has administrative privileges ({}) on {on}. FILE allows reading files on the server.", dangers.join(", ")));
        }
        if up.contains("WITH GRANT OPTION") && !dangers.iter().any(|d| d.starts_with("GRANT OPTION")) {
            w.push(tr!("O usuário pode repassar permissões (WITH GRANT OPTION) em {on}.", "The user can pass permissions on (WITH GRANT OPTION) on {on}."));
        }
    }
    Privileges { user: ssh::sanitize(&user), read_only: w.is_empty(), warnings: w }
}

pub fn privileges(ssh: &Ssh, t: &Target, cfg: &DbConfig, password: &str) -> Result<Privileges, String> {
    let engine = cfg.engine()?;
    let sql = match engine {
        Engine::Postgres => format!("{}{PG_PRIVILEGES};\nROLLBACK;\n", pg_preamble()),
        _ => format!("{}SHOW GRANTS;\nROLLBACK;\n", my_preamble(engine, None)),
    };
    let out = run_script(ssh, t, cfg, password, &sql, QUERY)?;
    let table = parse_table(engine, &out, 200);
    match engine {
        Engine::Postgres => pg_privileges(&table),
        _ => Ok(my_privileges(&table)),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SchemaColumn {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    /// Viria mascarada numa consulta.
    pub masked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SchemaTable {
    pub schema: String,
    pub name: String,
    /// "table", "view"...
    pub kind: String,
    /// Contagem aproximada (estatística do banco; nenhuma linha é lida).
    pub rows_estimate: Option<i64>,
    pub columns: Vec<SchemaColumn>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Schema {
    pub tables: Vec<SchemaTable>,
    pub truncated: bool,
}

const SCHEMA_ROWS: usize = 20_000;
const SCHEMA_TABLES: usize = 500;

pub const PG_SCHEMA: &str = "SELECT 't' AS k, n.nspname AS s, c.relname AS t, CASE c.relkind WHEN 'v' THEN 'view' WHEN 'm' THEN 'view' ELSE 'table' END AS c, \
GREATEST(c.reltuples, 0)::bigint::text AS d, '' AS e FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
WHERE c.relkind IN ('r','p','v','m') AND n.nspname NOT IN ('pg_catalog','information_schema') AND n.nspname NOT LIKE 'pg_toast%' \
UNION ALL SELECT 'c', table_schema, table_name, column_name, data_type, is_nullable FROM information_schema.columns \
WHERE table_schema NOT IN ('pg_catalog','information_schema') ORDER BY 1 DESC, 2, 3";

pub const MY_SCHEMA: &str = "SELECT 't' AS k, TABLE_SCHEMA AS s, TABLE_NAME AS t, IF(TABLE_TYPE = 'VIEW', 'view', 'table') AS c, \
IFNULL(TABLE_ROWS, '') AS d, '' AS e FROM information_schema.TABLES WHERE TABLE_SCHEMA = DATABASE() \
UNION ALL SELECT 'c', TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE FROM information_schema.COLUMNS \
WHERE TABLE_SCHEMA = DATABASE() ORDER BY 1 DESC, 2, 3";

/// Monta o esquema a partir da consulta fixa (tabelas primeiro, depois colunas).
pub fn build_schema(table: &Table, cfg: &DbConfig) -> Schema {
    let mut out = Schema { truncated: table.truncated, ..Default::default() };
    for r in &table.rows {
        let get = |i: usize| r.get(i).cloned().unwrap_or_default();
        match get(0).as_str() {
            "t" if out.tables.len() < SCHEMA_TABLES => out.tables.push(SchemaTable {
                schema: get(1),
                name: get(2),
                kind: if get(3) == "view" { "view".into() } else { "table".into() },
                rows_estimate: get(4).trim().parse().ok(),
                columns: Vec::new(),
            }),
            "t" => out.truncated = true,
            "c" => {
                let (schema, name) = (get(1), get(2));
                if let Some(t) = out.tables.iter_mut().find(|t| t.schema == schema && t.name == name) {
                    let col = get(3);
                    t.columns.push(SchemaColumn {
                        masked: sqlguard::sensitive_column(&col, &cfg.mask_columns, cfg.mask_emails),
                        name: col,
                        data_type: ssh::cut(&get(4), 60),
                        nullable: get(5).eq_ignore_ascii_case("YES"),
                    });
                }
            }
            _ => {}
        }
    }
    out
}

pub fn schema(ssh: &Ssh, t: &Target, cfg: &DbConfig, password: &str) -> Result<Schema, String> {
    let engine = cfg.engine()?;
    let sql = match engine {
        Engine::Postgres => format!("{}{PG_SCHEMA};\nROLLBACK;\n", pg_preamble()),
        _ => format!("{}{MY_SCHEMA};\nROLLBACK;\n", my_preamble(engine, None)),
    };
    let out = run_script(ssh, t, cfg, password, &sql, SCHEMA_LIMITS)?;
    Ok(build_schema(&parse_table(engine, &out, SCHEMA_ROWS), cfg))
}

// ---------------------------------------------------------------------------------------
// Confirmação de produção: uma vez por banco em cada sessão do app (zera com "Desconectar tudo").

static CONFIRMED: LazyLock<Mutex<HashSet<(i64, String)>>> = LazyLock::new(Default::default);

pub fn confirm(server_id: i64, db_id: &str) {
    CONFIRMED.lock().unwrap().insert((server_id, db_id.to_string()));
}

pub fn confirmed(server_id: i64, db_id: &str) -> bool {
    CONFIRMED.lock().unwrap().contains(&(server_id, db_id.to_string()))
}

pub fn forget_confirmations() {
    CONFIRMED.lock().unwrap().clear();
}

/// Hash curto (SHA-256) de um resultado, para a auditoria (nunca o resultado).
pub fn digest(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}


// ---------------------------------------------------------------------------------------
// Comandos do Tauri.

use crate::servers::{self, Server};
use crate::{blocking, App};
use tauri::State;

fn context(a: &App, id: i64, db: &str) -> Result<(Server, DbConfig), String> {
    let s = servers::load(a, id)?;
    let cfg = s.databases.iter().find(|d| d.id == db).cloned().ok_or(ts!("Banco não encontrado no cadastro do servidor.", "Database not found in the server settings."))?;
    Ok((s, cfg))
}

fn password_of(a: &App, s: &Server, cfg: &DbConfig) -> Result<String, String> {
    a.secrets
        .get_vault(&vault_name(s.id, &cfg.id))
        .ok_or_else(|| ts!("Sem senha guardada para este banco (ou o cofre do sistema está bloqueado). Edite o servidor e informe a senha no passo \"O que liberar\".", "No password stored for this database (or the system keychain is locked). Edit the server and enter the password in the \"What to allow\" step.").to_string())
}

/// Produção: a primeira consulta a cada banco, em cada sessão do app, precisa de confirmação.
pub fn require_confirmation(s: &Server, cfg: &DbConfig) -> Result<(), String> {
    if s.environment == "producao" && !confirmed(s.id, &cfg.id) {
        return Err(tr!("{CONFIRM_NEEDED}: confirme antes a consulta ao banco de PRODUÇÃO.", "{CONFIRM_NEEDED}: confirm the query to the PRODUCTION database first."));
    }
    Ok(())
}

fn label(s: &Server, cfg: &DbConfig) -> String {
    let _ = s;
    tr!("Banco {} ({} {}@{}:{}/{})", "Database {} ({} {}@{}:{}/{})", ssh::cut(&cfg.label, 40), cfg.engine, cfg.user, cfg.host, cfg.port, cfg.database)
}

/// Guarda a senha do banco no cofre do sistema (nunca em arquivo nem no banco do app).
#[tauri::command]
pub async fn server_db_set_password(app: State<'_, App>, id: i64, db: String, password: String) -> Result<(), String> {
    blocking(app, move |a| {
        let (s, cfg) = context(&a, id, &db)?;
        valid_password(&password)?;
        let result = a.secrets.set_vault(&vault_name(id, &cfg.id), &password);
        servers::audit(&a, &s, &tr!("{}: senha guardada no cofre", "{}: password stored in the keychain", label(&s, &cfg)), &result.as_ref().map(|_| "ok".to_string()).map_err(Clone::clone));
        result
    })
    .await
}

#[tauri::command]
pub async fn server_db_clear_password(app: State<'_, App>, id: i64, db: String) -> Result<(), String> {
    blocking(app, move |a| {
        let (s, cfg) = context(&a, id, &db)?;
        a.secrets.delete(&vault_name(id, &cfg.id))?;
        servers::audit(&a, &s, &tr!("{}: senha apagada do cofre", "{}: password deleted from the keychain", label(&s, &cfg)), &Ok("ok".into()));
        Ok(())
    })
    .await
}

/// O usuário viu servidor, banco, usuário e a regra de só leitura, e confirmou (produção).
#[tauri::command]
pub async fn server_db_confirm(app: State<'_, App>, id: i64, db: String) -> Result<(), String> {
    blocking(app, move |a| {
        let (s, cfg) = context(&a, id, &db)?;
        confirm(id, &cfg.id);
        servers::audit(&a, &s, &tr!("{}: consulta ao banco de produção confirmada", "{}: query to the production database confirmed", label(&s, &cfg)), &Ok(ts!("confirmado pelo usuário nesta sessão do app", "confirmed by the user in this app session").into()));
        Ok(())
    })
    .await
}

#[derive(Serialize)]
pub struct DbState {
    confirmed: bool,
    has_password: bool,
}

#[tauri::command]
pub async fn server_db_state(app: State<'_, App>, id: i64, db: String) -> Result<DbState, String> {
    blocking(app, move |a| {
        let (s, cfg) = context(&a, id, &db)?;
        Ok(DbState { confirmed: s.environment != "producao" || confirmed(id, &cfg.id), has_password: a.secrets.get_vault(&vault_name(id, &cfg.id)).is_some() })
    })
    .await
}

/// Executa uma operação no banco com as regras comuns: confirmação, senha do cofre, limite por
/// minuto, auditoria (sem resultado) e "última conexão".
pub fn with_db<T>(a: &App, id: i64, db: &str, what: &str, run: impl FnOnce(&Ssh, &Server, &DbConfig, &str) -> Result<T, String>, done: impl Fn(&T) -> String) -> Result<T, String> {
    let (s, cfg) = context(a, id, db)?;
    require_confirmation(&s, &cfg)?;
    let password = password_of(a, &s, &cfg)?;
    let ssh = servers::ssh_of(a);
    ssh.take_rate(id)?;
    let result = run(&ssh, &s, &cfg, &password);
    servers::audit(a, &s, &format!("{}: {what}", label(&s, &cfg)), &result.as_ref().map(&done).map_err(Clone::clone));
    servers::set_result(&a.db.lock().unwrap(), id, &result.as_ref().map(|_| ()).map_err(Clone::clone));
    result
}

#[tauri::command]
pub async fn server_db_privileges(app: State<'_, App>, id: i64, db: String) -> Result<Privileges, String> {
    blocking(app, move |a| {
        with_db(&a, id, &db, ts!("conferir privilégios do usuário", "check user privileges"), |ssh, s, cfg, pw| privileges(ssh, &s.target(), cfg, pw), |p| {
            if p.read_only { ts!("ok, só leitura", "ok, read-only").into() } else { tr!("ok, {} aviso(s) de escrita", "ok, {} write warning(s)", p.warnings.len()) }
        })
    })
    .await
}

#[tauri::command]
pub async fn server_db_schema(app: State<'_, App>, id: i64, db: String) -> Result<Schema, String> {
    blocking(app, move |a| {
        with_db(&a, id, &db, ts!("esquema (tabelas e colunas)", "schema (tables and columns)"), |ssh, s, cfg, pw| schema(ssh, &s.target(), cfg, pw), |sc| tr!("ok, {} tabela(s)", "ok, {} table(s)", sc.tables.len()))
    })
    .await
}

/// Texto da consulta para a auditoria: segredos escondidos, sem quebras, curto.
pub fn audit_sql(sql: &str) -> String {
    ssh::cut(&crate::remote::redact(&ssh::sanitize(sql)).split_whitespace().collect::<Vec<_>>().join(" "), 300)
}

/// O que a auditoria guarda do resultado: linhas, tamanho e um hash. Nunca o resultado.
pub fn audit_result(r: &QueryResult) -> String {
    let text = r.rows.iter().map(|row| row.join("\u{1f}")).collect::<Vec<_>>().join("\n");
    tr!("ok, {} linha(s){}, {}, sha256 {}", "ok, {} row(s){}, {}, sha256 {}", r.row_count, if r.truncated { " (cortado)" } else { "" }, servers::size(r.bytes), digest(&text))
}

#[tauri::command]
pub async fn server_db_query(app: State<'_, App>, id: i64, db: String, sql: String, max_rows: Option<usize>) -> Result<QueryResult, String> {
    blocking(app, move |a| {
        let what = tr!("consulta \"{}\"", "query \"{}\"", audit_sql(&sql));
        // A consulta recusada pelo filtro também fica na auditoria (sem ir ao servidor).
        if let Ok((s, cfg)) = context(&a, id, &db) {
            if let Err(e) = cfg.engine().and_then(|e| sqlguard::check(&sql, e)) {
                servers::audit(&a, &s, &format!("{}: {what}", label(&s, &cfg)), &Err(e.clone()));
                return Err(e);
            }
        }
        with_db(&a, id, &db, &what, |ssh, s, cfg, pw| query(ssh, &s.target(), cfg, pw, &sql, max_rows), audit_result)
    })
    .await
}

// Usa `ssh`, scripts e permissões do Unix.
#[cfg(all(test, unix))]
pub mod tests {
    use super::*;
    use crate::ssh::tests::{fake, ssh_in, target, temp};

    pub fn pg() -> DbConfig {
        DbConfig {
            id: "db1".into(),
            label: "Loja".into(),
            engine: "postgres".into(),
            host: "127.0.0.1".into(),
            port: 5432,
            database: "loja".into(),
            user: "leitura".into(),
            mask_columns: sqlguard::DEFAULT_MASK.iter().map(|s| s.to_string()).collect(),
            mask_emails: true,
        }
    }

    #[test]
    fn cadastro_dos_bancos() {
        let mut a = pg();
        a.id = String::new();
        a.port = 0;
        a.host = " ".into();
        let mut b = pg();
        b.engine = "mysql".into();
        b.port = 0;
        b.id = "db1".into();
        let v = validate_all(&[a.clone(), b]).unwrap();
        assert_eq!((v[0].id.as_str(), v[0].port, v[0].host.as_str()), ("db2", 5432, "127.0.0.1"));
        assert_eq!((v[1].id.as_str(), v[1].port), ("db1", 3306));
        for bad in [
            DbConfig { database: "x host=evil".into(), ..pg() },
            DbConfig { database: "-c".into(), ..pg() },
            DbConfig { user: "a b".into(), ..pg() },
            DbConfig { user: "".into(), ..pg() },
            DbConfig { host: "-oProxyCommand=x".into(), ..pg() },
            DbConfig { host: "a;b".into(), ..pg() },
            DbConfig { engine: "oracle".into(), ..pg() },
            DbConfig { mask_columns: vec!["a b".into()], ..pg() },
            DbConfig { id: "../x".into(), ..pg() },
        ] {
            assert!(validate_all(&[bad.clone()]).is_err(), "{bad:?}");
        }
        assert!(validate_all(&vec![pg(); 6]).is_err());
        assert!(valid_password("a\nb").is_err() && valid_password("").is_err() && valid_password("s3nh@ 'x' $(id)").is_ok());
    }

    #[test]
    fn argv_e_script_fixos_sem_senha_nem_sql() {
        let a = argv(&pg()).unwrap();
        assert_eq!(&a[..4], ["sh", "-c", PG_SCRIPT, "sheepdesk-db"]);
        assert_eq!(a[4..].join(" "), "psql -X -q -w --csv -P null=NULL -v ON_ERROR_STOP=1 -h 127.0.0.1 -p 5432 -U leitura -d loja");
        let my = DbConfig { engine: "mariadb".into(), port: 3307, ..pg() };
        assert_eq!(
            argv(&my).unwrap()[4..].join(" "),
            "mysql --no-defaults --protocol=TCP --host=127.0.0.1 --port=3307 --user=leitura --database=loja --batch --connect-timeout=10 --local-infile=0 --default-character-set=utf8mb4"
        );
        let c = sqlguard::check("SELECT * FROM pedidos -- x", Engine::Postgres).unwrap();
        assert_eq!(
            script(Engine::Postgres, &c, 200),
            "SET statement_timeout = '15s';\nSET lock_timeout = '3s';\nSET idle_in_transaction_session_timeout = '60s';\nSET default_transaction_read_only = on;\nBEGIN READ ONLY;\nDECLARE sheepdesk_c NO SCROLL CURSOR FOR SELECT * FROM pedidos;\nFETCH FORWARD 201 FROM sheepdesk_c;\nROLLBACK;\n"
        );
        let e = sqlguard::check("EXPLAIN SELECT 1", Engine::Postgres).unwrap();
        assert!(script(Engine::Postgres, &e, 10).contains("BEGIN READ ONLY;\nEXPLAIN SELECT 1;\nROLLBACK;\n"));
        let m = sqlguard::check("SELECT *\nFROM pedidos", Engine::Mysql).unwrap();
        assert_eq!(
            script(Engine::Mysql, &m, 50),
            "SET SESSION TRANSACTION READ ONLY;\nSET SESSION max_execution_time = 15000;\nSET SESSION lock_wait_timeout = 5;\nSET SESSION sql_select_limit = 51;\nSTART TRANSACTION READ ONLY;\nSELECT * FROM pedidos;\nROLLBACK;\n"
        );
        assert!(script(Engine::Mariadb, &m, 50).contains("SET SESSION max_statement_time = 15;\n"));
        // O script do servidor, conferido num sh de verdade: a senha (com caracteres de shell) vira
        // variável de ambiente do cliente, o resto da entrada fica para ele, e nada aparece em argv.
        let out = std::process::Command::new("sh")
            .args(["-c", PG_SCRIPT, "sheepdesk-db", "sh", "-c", "printf '[%s]' \"$PGPASSWORD\" \"$#\"; cat"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write;
                child.stdin.take().unwrap().write_all(b" s3nh@ '$(id)' \\x\nSELECT 1;\n")?;
                child.wait_with_output()
            });
        if let Ok(out) = out {
            assert_eq!(String::from_utf8_lossy(&out.stdout), "[ s3nh@ '$(id)' \\x][0]SELECT 1;\n");
        }
    }

    #[test]
    fn le_respostas_do_banco() {
        let (r, over) = parse_csv("id,nome,obs\n1,\"Ana, Maria\",\"linha\nnova\"\n2,\"aspas \"\"x\"\"\",NULL\n", 10);
        assert_eq!(r, vec![vec!["id", "nome", "obs"], vec!["1", "Ana, Maria", "linha\nnova"], vec!["2", "aspas \"x\"", "NULL"]]);
        assert!(!over);
        let (_, over) = parse_csv("a\n1\n2\n3\n", 3);
        assert!(over);
        let (t, _) = parse_tsv("id\tobs\n1\tcom\\ttab\\ne quebra\\\\\n2\tNULL\n", 10);
        assert_eq!(t[1], vec!["1", "com\ttab\ne quebra\\"]);
        let out = Captured { stdout: "id,senha,obs\n1,segredo,\u{1b}[31mok\n2,x,y\n3,z,w\n".into(), ..Default::default() };
        let table = parse_table(Engine::Postgres, &out, 2);
        assert!(table.truncated);
        assert_eq!(table.rows, vec![vec!["1", "segredo", "ok"], vec!["2", "x", "y"]]);

        let p = Table {
            columns: ["usuario", "superusuario", "cria_banco", "cria_papel", "tabelas_com_escrita", "cria_no_banco", "esquemas_com_criacao"].map(String::from).to_vec(),
            rows: vec![["leitura", "false", "false", "false", "0", "false", "0"].map(String::from).to_vec()],
            ..Default::default()
        };
        assert!(pg_privileges(&p).unwrap().read_only);
        let mut w = p.clone();
        w.rows[0][4] = "12".into();
        w.rows[0][1] = "true".into();
        let pw = pg_privileges(&w).unwrap();
        assert!(!pw.read_only && pw.warnings.len() == 2 && pw.warnings[1].contains("12 tabela"));

        let g = Table {
            columns: vec!["Grants for leitura@%".into()],
            rows: vec![vec!["GRANT USAGE ON *.* TO `leitura`@`%`".into()], vec!["GRANT SELECT ON `loja`.* TO `leitura`@`%`".into()]],
            ..Default::default()
        };
        assert!(my_privileges(&g).read_only);
        let g2 = Table {
            columns: vec!["Grants".into()],
            rows: vec![vec!["GRANT FILE ON *.* TO `app`@`%`".into()], vec!["GRANT SELECT, INSERT, UPDATE ON `loja`.* TO `app`@`%` WITH GRANT OPTION".into()]],
            ..Default::default()
        };
        let pv = my_privileges(&g2);
        assert!(!pv.read_only);
        assert!(pv.warnings.iter().any(|w| w.contains("FILE")) && pv.warnings.iter().any(|w| w.contains("INSERT, UPDATE")) && pv.warnings.iter().any(|w| w.contains("GRANT OPTION")));

        let s = Table {
            rows: vec![
                ["t", "public", "clientes", "table", "1200", ""].map(String::from).to_vec(),
                ["t", "public", "v_ativos", "view", "0", ""].map(String::from).to_vec(),
                ["c", "public", "clientes", "id", "integer", "NO"].map(String::from).to_vec(),
                ["c", "public", "clientes", "senha_hash", "text", "YES"].map(String::from).to_vec(),
                ["c", "public", "outra", "x", "text", "YES"].map(String::from).to_vec(),
            ]
            .to_vec(),
            ..Default::default()
        };
        let sc = build_schema(&s, &pg());
        assert_eq!(sc.tables.len(), 2);
        assert_eq!(sc.tables[0].rows_estimate, Some(1200));
        assert_eq!(sc.tables[0].columns.iter().map(|c| (c.name.as_str(), c.masked)).collect::<Vec<_>>(), vec![("id", false), ("senha_hash", true)]);
        assert_eq!(sc.tables[1].kind, "view");
    }

    #[test]
    fn erros_do_banco_em_portugues() {
        let c = pg();
        for (raw, word) in [
            ("psql: error: connection to server at \"127.0.0.1\", port 5432 failed: FATAL:  password authentication failed for user \"leitura\"", "senha"),
            ("ERROR 1045 (28000): Access denied for user 'x'@'localhost' (using password: YES)", "senha"),
            ("sh: exec: line 1: psql: not found", "não está instalado"),
            ("ERROR 1045 (28000): Plugin caching_sha2_password could not be loaded: Error loading shared library", "plugin de autenticação"),
            ("psql: error: connection to server at \"127.0.0.1\", port 5432 failed: Connection refused", "não respondeu"),
            ("ERROR:  cannot execute INSERT in a read-only transaction", "somente leitura"),
            ("ERROR 1792 (25006) at line 6: Cannot execute statement in a READ ONLY transaction.", "somente leitura"),
            ("ERROR:  canceling statement due to statement timeout", "passou de 15 s"),
            ("ERROR 3024 (HY000): Query execution was interrupted, maximum statement execution time exceeded", "passou de 15 s"),
            ("ERROR:  permission denied for table clientes", "Sem permissão"),
            ("ERROR:  syntax error at or near \"FORM\"", "sintaxe"),
            ("ERROR:  relation \"x\" does not exist", "não encontrada"),
        ] {
            let m = friendly(raw, &c, 22);
            assert!(m.contains(word), "{raw} -> {m}");
        }
        assert!(friendly("FATAL: password=hunter2 failed", &c, 22).contains("[oculto]"));
    }

    /// Um ssh falso que guarda a entrada recebida e responde como o cliente do banco.
    #[cfg(unix)]
    fn fake_db(dir: &std::path::Path, reply: &str, code: i32) -> Ssh {
        let input = dir.join("stdin.txt");
        let body = format!("cat > '{}'\nprintf '%s' '{}'\nexit {code}", input.display(), reply.replace('\'', "'\\''"));
        let bin = fake(dir, "ssh", &body);
        ssh_in(dir, &bin, "ssh-keyscan", false)
    }

    #[cfg(unix)]
    #[test]
    fn consulta_pela_entrada_com_mascaramento_e_tetos() {
        let dir = temp("serverdb");
        let ssh = fake_db(&dir, "id,email,password,obs\n1,ana@exemplo.com,$2y$10$x,cpf 123.456.789-09\n2,b@c.com,y,ok\n3,c@d.com,z,ok\n", 0);
        let t = target(3);
        let r = query(&ssh, &t, &pg(), "s3nh@ secreta", "SELECT * FROM clientes", Some(2)).unwrap();
        assert_eq!(r.rows, vec![vec!["1", "[mascarado]", "[mascarado]", "cpf [mascarado]"], vec!["2", "[mascarado]", "[mascarado]", "ok"]]);
        assert!(r.truncated);
        assert_eq!(r.masked_columns, vec!["email", "password"]);
        assert_eq!(r.masked_cells, 1);
        let stdin = std::fs::read_to_string(dir.join("stdin.txt")).unwrap();
        assert!(stdin.starts_with("s3nh@ secreta\nSET statement_timeout"));
        assert!(stdin.contains("FETCH FORWARD 3 FROM sheepdesk_c;"));
        // A senha e o SQL nunca estão nos argumentos.
        let args = std::fs::read_to_string(dir.join("ssh.args")).unwrap();
        assert!(!args.contains("s3nh@") && !args.contains("clientes"));
        assert!(args.contains("'sh' '-c' 'IFS= read -r PGPASSWORD"));
        // Consulta recusada nem chega ao servidor.
        let _ = std::fs::remove_file(dir.join("ssh.args"));
        assert!(query(&ssh, &t, &pg(), "x", "DELETE FROM clientes", None).unwrap_err().starts_with("Consulta recusada"));
        assert!(!dir.join("ssh.args").exists());
        assert!(query(&ssh, &t, &pg(), "a\nb", "SELECT 1", None).is_err());
        // Erro do banco traduzido.
        let failing = fake_db(&dir, "ERROR:  cannot execute INSERT in a read-only transaction", 3);
        assert!(query(&failing, &t, &pg(), "x", "SELECT 1", None).unwrap_err().contains("somente leitura"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Contra bancos de verdade, atrás de um sshd de verdade (containers efêmeros no loopback):
    /// `SHEEPDESK_SSHD_PORT=22922 SHEEPDESK_SSHD_KEY=... SHEEPDESK_DB_PASSWORD=... cargo test -- --ignored bancos_de_verdade`.
    /// O Postgres (5432), o MySQL (3306) e o MariaDB (3307) dividem a rede do container do sshd,
    /// então o banco está em 127.0.0.1 DENTRO do "servidor", como em produção.
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn bancos_de_verdade() {
        let port: u16 = std::env::var("SHEEPDESK_SSHD_PORT").expect("SHEEPDESK_SSHD_PORT").parse().unwrap();
        let key = std::env::var("SHEEPDESK_SSHD_KEY").expect("SHEEPDESK_SSHD_KEY");
        let password = std::env::var("SHEEPDESK_DB_PASSWORD").expect("SHEEPDESK_DB_PASSWORD");
        let dir = temp("real-db");
        let ssh = ssh_in(&dir, "ssh", "ssh-keyscan", true);
        let t = Target { id: 77, host: "127.0.0.1".into(), port, user: "sheepdesk-ro".into(), key_path: key };
        crate::ssh::tests::trust_and_connect(&ssh, &t);
        let configs = [
            DbConfig { engine: "postgres".into(), port: 5432, user: "leitura".into(), ..pg() },
            DbConfig { engine: "mysql".into(), port: 3306, user: "leitura".into(), ..pg() },
            DbConfig { engine: "mariadb".into(), port: 3307, user: "leitura".into(), ..pg() },
        ];
        for cfg in &configs {
            let name = cfg.engine.clone();
            let r = query(&ssh, &t, cfg, &password, "SELECT id, email, senha, obs FROM clientes ORDER BY id", Some(2)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(r.rows.len(), 2, "{name}");
            assert!(r.truncated, "{name}");
            assert_eq!(r.rows[0], vec!["1", "[mascarado]", "[mascarado]", "cartão [mascarado] Bearer [oculto]"], "{name}");
            assert_eq!(r.masked_columns, vec!["email", "senha"], "{name}");
            // Escrita recusada pela SESSÃO somente leitura (camada 2), com um usuário que PODE
            // escrever e passando por fora do filtro (camada 3): prova a camada sozinha.
            let rw = DbConfig { user: "escrita".into(), ..cfg.clone() };
            for write in ["INSERT INTO clientes (id) VALUES (99)", "UPDATE clientes SET obs = 'x'", "DELETE FROM clientes", "CREATE TABLE x (a int)", "DROP TABLE clientes"] {
                let checked = Checked { sql: write.into(), kind: "show" };
                let err = run_script(&ssh, &t, &rw, &password, &script(cfg.engine().unwrap(), &checked, 10), QUERY).unwrap_err();
                assert!(err.contains("somente leitura"), "{name} {write}: {err}");
            }
            // O usuário só de leitura também não escreve (camada 1).
            let checked = Checked { sql: "INSERT INTO clientes (id) VALUES (98)".into(), kind: "show" };
            let err = run_script(&ssh, &t, cfg, &password, &script(cfg.engine().unwrap(), &checked, 10), QUERY).unwrap_err();
            assert!(err.contains("somente leitura") || err.contains("Sem permissão"), "{name}: {err}");
            if cfg.engine == "postgres" {
                // CTE com DELETE e função perigosa, sem o filtro: o banco recusa.
                let cte = Checked { sql: "WITH x AS (DELETE FROM clientes RETURNING id) SELECT count(*) FROM x".into(), kind: "show" };
                let err = run_script(&ssh, &t, &rw, &password, &script(Engine::Postgres, &cte, 10), QUERY).unwrap_err();
                assert!(err.contains("somente leitura"), "{err}");
                let read_file = Checked { sql: "SELECT pg_read_file('/etc/passwd')".into(), kind: "show" };
                let err = run_script(&ssh, &t, cfg, &password, &script(Engine::Postgres, &read_file, 10), QUERY).unwrap_err();
                assert!(err.contains("Sem permissão") || err.contains("erro"), "{err}");
                // Tempo limite da instrução.
                let slow = Checked { sql: "SELECT pg_sleep(20)".into(), kind: "show" };
                let started = Instant::now();
                let err = run_script(&ssh, &t, cfg, &password, &script(Engine::Postgres, &slow, 10), QUERY).unwrap_err();
                assert!(err.contains("passou de 15 s"), "{err}");
                assert!(started.elapsed() < Duration::from_secs(25));
            } else {
                let slow = Checked { sql: "SELECT SLEEP(20) FROM clientes LIMIT 1".into(), kind: "select" };
                let r = run_script(&ssh, &t, cfg, &password, &script(cfg.engine().unwrap(), &slow, 10), QUERY);
                // MySQL interrompe a consulta (erro 3024 ou SLEEP devolve 1); MariaDB dá erro de tempo.
                match r {
                    Err(e) => assert!(e.contains("passou de 15 s"), "{name}: {e}"),
                    Ok(out) => assert!(out.stdout.contains('1'), "{name}: {}", out.stdout),
                }
                let load = Checked { sql: "SELECT LOAD_FILE('/etc/passwd') AS x".into(), kind: "select" };
                let out = run_script(&ssh, &t, cfg, &password, &script(cfg.engine().unwrap(), &load, 10), QUERY).unwrap();
                assert!(!out.stdout.contains("root:"), "{name}: {}", out.stdout);
            }
            // Nada mudou no banco.
            let n = query(&ssh, &t, cfg, &password, "SELECT count(*) AS n FROM clientes", None).unwrap();
            assert_eq!(n.rows[0][0], "3", "{name}");
            let p = privileges(&ssh, &t, cfg, &password).unwrap();
            assert!(p.read_only, "{name}: {:?}", p.warnings);
            let s = schema(&ssh, &t, cfg, &password).unwrap();
            let c = s.tables.iter().find(|x| x.name == "clientes").unwrap_or_else(|| panic!("{name}: {:?}", s.tables));
            assert!(c.columns.iter().any(|col| col.name == "senha" && col.masked), "{name}");
            // Senha errada: frase clara, e a senha não aparece em lugar nenhum.
            let err = query(&ssh, &t, cfg, "senha-errada-123", "SELECT 1", None).unwrap_err();
            assert!(err.contains("senha") && !err.contains("senha-errada-123"), "{name}: {err}");
            // Usuário com escrita: o aviso aparece.
            let rw = DbConfig { user: "escrita".into(), ..cfg.clone() };
            let p = privileges(&ssh, &t, &rw, &password).unwrap();
            assert!(!p.read_only, "{name}");
        }
        // "Desconectar tudo" interrompe uma consulta em andamento.
        let slow = {
            let (ssh, t, cfg, password) = (std::sync::Arc::new(ssh), t.clone(), configs[0].clone(), password.clone());
            let s2 = ssh.clone();
            let handle = std::thread::spawn(move || run_script(&s2, &t, &cfg, &password, &script(Engine::Postgres, &Checked { sql: "SELECT pg_sleep(12)".into(), kind: "show" }, 1), QUERY));
            std::thread::sleep(Duration::from_millis(1500));
            ssh.disconnect_all().unwrap();
            let r = handle.join().unwrap();
            ssh.unblock().unwrap();
            r
        };
        assert!(slow.unwrap_err().contains("Desconectar tudo"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
