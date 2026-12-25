//! Banco somente leitura (etapa 3): o filtro de consultas e o mascaramento.
//!
//! O filtro é UMA das camadas (as outras: usuário do banco só de leitura, sessão em modo somente
//! leitura, tetos de linhas/tempo/bytes). Ele aceita uma única instrução `SELECT` (ou `WITH ...
//! SELECT`), `EXPLAIN` (sem `ANALYZE`, que executa a consulta), `SHOW` ou `DESCRIBE`, e recusa
//! antes de enviar o que pode escrever, travar, dormir, ler arquivos do servidor ou sair do banco.
//!
//! Regras que não dependem de entender o SQL inteiro (e por isso não falham por diferença de
//! interpretação entre este filtro e o banco):
//! - nenhuma barra invertida (o `psql` e o `mysql` executam comandos `\!`, `\o`, `\copy`... e o
//!   Postgres aceita escapes em `E'...'` e `U&"..."`);
//! - nenhum `;` a não ser um único no fim, nem dentro de textos ou comentários;
//! - comentários executáveis do MySQL (`/*! ... */`, `/*M! */`, `/*+ */`) e comentários aninhados
//!   são recusados; os comentários comuns são retirados do texto enviado (vai só o que foi conferido);
//! - no MySQL, as quebras de linha viram espaço (o cliente `mysql` tem comandos no começo da linha).

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Engine {
    Postgres,
    Mysql,
    Mariadb,
}

impl Engine {
    pub fn parse(text: &str) -> Result<Engine, String> {
        match text {
            "postgres" => Ok(Engine::Postgres),
            "mysql" => Ok(Engine::Mysql),
            "mariadb" => Ok(Engine::Mariadb),
            _ => Err(ts!("Tipo de banco inválido: escolha Postgres, MySQL ou MariaDB.", "Invalid database type: choose Postgres, MySQL or MariaDB.").into()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Engine::Postgres => "postgres",
            Engine::Mysql => "mysql",
            Engine::Mariadb => "mariadb",
        }
    }

    fn my(self) -> bool {
        self != Engine::Postgres
    }
}

/// O tamanho máximo de uma consulta.
pub const MAX_SQL: usize = 20_000;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Word(String),
    Quoted(String),
    Str,
    Num,
    Punct(char),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Checked {
    /// O texto que vai ao banco: sem comentários, sem o `;` final (e no MySQL, numa linha só).
    pub sql: String,
    /// "select", "explain", "show" ou "describe".
    pub kind: &'static str,
}

/// Palavras que nunca podem aparecer (fora de textos e de identificadores entre aspas).
const FORBIDDEN: &[&str] = &[
    "INSERT", "UPDATE", "DELETE", "MERGE", "UPSERT", "INTO", "OUTFILE", "DUMPFILE", "COPY", "CREATE", "DROP", "ALTER", "TRUNCATE",
    "GRANT", "REVOKE", "CALL", "DO", "EXECUTE", "EXEC", "PREPARE", "DEALLOCATE", "LOCK", "UNLOCK", "VACUUM", "ANALYZE", "ANALYSE",
    "CLUSTER", "REINDEX", "REFRESH", "LISTEN", "NOTIFY", "UNLISTEN", "RESET", "BEGIN", "COMMIT", "ROLLBACK", "SAVEPOINT", "RELEASE",
    "HANDLER", "LOAD", "RENAME", "SHUTDOWN", "KILL", "FLUSH", "PURGE", "INSTALL", "UNINSTALL", "IMPORT", "CHECKPOINT", "DISCARD",
    "PROCEDURE", "UESCAPE", "DELIMITER", "SYSTEM",
];

/// Funções conhecidas que dormem, travam, leem/escrevem arquivos do servidor, saem do banco,
/// mudam configuração ou executam SQL dentro de texto (o que driblaria este filtro).
const DANGEROUS: &[&str] = &[
    "pg_sleep", "pg_sleep_for", "pg_sleep_until", "sleep", "benchmark", "pg_read_file", "pg_read_binary_file", "pg_ls_dir", "pg_stat_file",
    "lo_import", "lo_export", "lo_get", "lo_put", "lo_open", "lo_create", "lo_unlink", "lo_from_bytea", "dblink", "dblink_exec",
    "dblink_connect", "set_config", "query_to_xml", "query_to_xml_and_xmlschema", "query_to_xmlschema", "cursor_to_xml",
    "cursor_to_xmlschema", "database_to_xml", "schema_to_xml", "pg_terminate_backend", "pg_cancel_backend", "pg_reload_conf",
    "pg_rotate_logfile", "pg_promote", "pg_switch_wal", "pg_notify", "pg_execute_server_program", "pg_import_system_collations",
    "pg_log_backend_memory_contexts", "nextval", "setval", "load_file", "get_lock", "release_lock", "release_all_locks",
    "master_pos_wait", "source_pos_wait", "wait_for_executed_gtid_set", "wait_until_sql_thread_after_gtids", "sys_exec", "sys_eval",
    "xp_cmdshell", "pg_file_write", "pg_file_unlink", "pg_file_rename",
];

/// Prefixos perigosos (só quando o nome é chamado como função).
const DANGEROUS_PREFIX: &[&str] = &[
    "pg_ls_", "pg_read_", "pg_file_", "lo_", "dblink", "query_to_xml", "cursor_to_xml", "database_to_xml", "schema_to_xml",
    "pg_create_", "pg_drop_", "pg_replication_", "pg_logical_", "pg_advisory", "pg_try_advisory", "pg_stat_reset", "pg_backup",
    "pg_start_backup", "pg_stop_backup", "pg_wal_replay", "pg_copy_", "pg_sleep",
];

fn dangerous(name: &str, call: bool) -> bool {
    let n = name.to_lowercase();
    DANGEROUS.contains(&n.as_str()) || (call && DANGEROUS_PREFIX.iter().any(|p| n.starts_with(p)))
}

fn err_at(what: &str) -> String {
    tr!("Consulta recusada: {what}. Só uma instrução SELECT, EXPLAIN (sem ANALYZE), SHOW ou DESCRIBE é aceita.", "Query refused: {what}. Only one SELECT, EXPLAIN (without ANALYZE), SHOW or DESCRIBE statement is accepted.")
}

/// Divide em tokens, conferindo textos, comentários e identificadores entre aspas. Devolve também
/// o texto sem comentários (o que vai ao banco).
fn lex(sql: &str, engine: Engine) -> Result<(Vec<Tok>, String), String> {
    let c: Vec<char> = sql.chars().collect();
    let mut toks = Vec::new();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0;
    let n = c.len();
    while i < n {
        let ch = c[i];
        // Comentário de linha.
        let line_comment = (ch == '-' && c.get(i + 1) == Some(&'-') && (!engine.my() || c.get(i + 2).is_none_or(|x| x.is_whitespace() || x.is_control())))
            || (ch == '#' && engine.my());
        if line_comment {
            while i < n && c[i] != '\n' {
                i += 1;
            }
            out.push(' ');
            continue;
        }
        if ch == '/' && c.get(i + 1) == Some(&'*') {
            let next = c.get(i + 2).copied();
            if matches!(next, Some('!') | Some('+')) || (next == Some('M') && c.get(i + 3) == Some(&'!')) {
                return Err(err_at(ts!("comentário executável (/*! */, /*+ */) não é aceito", "executable comments (/*! */, /*+ */) are not accepted")));
            }
            let mut j = i + 2;
            loop {
                if j + 1 >= n {
                    return Err(err_at(ts!("comentário /* sem fechar", "unclosed /* comment")));
                }
                if c[j] == '/' && c[j + 1] == '*' {
                    return Err(err_at(ts!("comentário dentro de comentário não é aceito", "nested comments are not accepted")));
                }
                if c[j] == '*' && c[j + 1] == '/' {
                    break;
                }
                j += 1;
            }
            i = j + 2;
            out.push(' ');
            continue;
        }
        let start = i;
        if ch == '\'' || (ch == '"' && engine.my()) {
            // Texto: aspas dobradas continuam o texto.
            let q = ch;
            i += 1;
            loop {
                if i >= n {
                    return Err(err_at(ts!("texto entre aspas sem fechar", "unclosed quoted text")));
                }
                if c[i] == q {
                    if c.get(i + 1) == Some(&q) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            // No MySQL, "..." pode ser identificador (ANSI_QUOTES): o conteúdo é conferido também.
            if q == '"' {
                toks.push(Tok::Quoted(c[start + 1..i - 1].iter().collect()));
            } else {
                toks.push(Tok::Str);
            }
        } else if ch == '"' || ch == '`' {
            let q = ch;
            i += 1;
            loop {
                if i >= n {
                    return Err(err_at(ts!("identificador entre aspas sem fechar", "unclosed quoted identifier")));
                }
                if c[i] == q {
                    if c.get(i + 1) == Some(&q) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            toks.push(Tok::Quoted(c[start + 1..i - 1].iter().collect::<String>().replace(&format!("{q}{q}"), &q.to_string())));
        } else if ch == '$' && engine == Engine::Postgres {
            // $tag$ ... $tag$ (texto do Postgres), ou $1 (parâmetro).
            let mut j = i + 1;
            while j < n && (c[j].is_alphanumeric() || c[j] == '_') && !(j == i + 1 && c[j].is_ascii_digit()) {
                j += 1;
            }
            if j < n && c[j] == '$' {
                let tag: String = c[i..=j].iter().collect();
                let rest: String = c[j + 1..].iter().collect();
                let Some(end) = rest.find(&tag) else {
                    return Err(err_at(ts!("texto $$ sem fechar", "unclosed $$ text")));
                };
                i = j + 1 + rest[..end].chars().count() + tag.chars().count();
                toks.push(Tok::Str);
            } else {
                i += 1;
                while i < n && c[i].is_ascii_digit() {
                    i += 1;
                }
                toks.push(Tok::Num);
            }
        } else if ch.is_alphabetic() || ch == '_' {
            while i < n && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '$') {
                i += 1;
            }
            toks.push(Tok::Word(c[start..i].iter().collect::<String>().to_uppercase()));
        } else if ch.is_ascii_digit() {
            while i < n && (c[i].is_ascii_alphanumeric() || c[i] == '.') {
                i += 1;
            }
            toks.push(Tok::Num);
        } else if ch.is_whitespace() {
            i += 1;
        } else {
            toks.push(Tok::Punct(ch));
            i += 1;
        }
        out.extend(&c[start..i]);
    }
    Ok((toks, out))
}

/// Confere a consulta. `Ok` devolve o texto que pode ir ao banco.
pub fn check(sql: &str, engine: Engine) -> Result<Checked, String> {
    let sql = sql.trim();
    if sql.is_empty() {
        return Err(ts!("Escreva uma consulta.", "Write a query.").into());
    }
    if sql.len() > MAX_SQL {
        return Err(tr!("Consulta longa demais (máximo de {MAX_SQL} caracteres).", "Query too long (at most {MAX_SQL} characters)."));
    }
    if sql.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
        return Err(err_at(ts!("caracteres de controle não são aceitos", "control characters are not accepted")));
    }
    if sql.contains('\\') {
        return Err(err_at(ts!("barra invertida (\\) não é aceita, nem dentro de textos (o cliente do banco a usa para comandos)", "backslash (\\) is not accepted, not even inside text (the database client uses it for commands)")));
    }
    let body = sql.strip_suffix(';').unwrap_or(sql).trim_end();
    if body.contains(';') {
        return Err(err_at(ts!("só uma instrução por vez; o \";\" só é aceito no fim (nem dentro de textos ou comentários)", "only one statement at a time; \";\" is only accepted at the end (not even inside text or comments)")));
    }
    let (toks, text) = lex(body, engine)?;
    let words: Vec<&str> = toks.iter().filter_map(|t| if let Tok::Word(w) = t { Some(w.as_str()) } else { None }).collect();
    let kind = match words.first().copied() {
        Some("SELECT") | Some("WITH") => "select",
        Some("EXPLAIN") => "explain",
        Some("SHOW") => "show",
        Some("DESCRIBE") | Some("DESC") if engine.my() => "describe",
        _ => return Err(err_at(ts!("a consulta tem de começar com SELECT, WITH, EXPLAIN, SHOW ou DESCRIBE", "the query must start with SELECT, WITH, EXPLAIN, SHOW or DESCRIBE"))),
    };
    if !matches!(toks.first(), Some(Tok::Word(_))) {
        return Err(err_at(ts!("a consulta tem de começar com a palavra da instrução", "the query must start with the statement keyword")));
    }
    for (i, t) in toks.iter().enumerate() {
        let next = toks.get(i + 1);
        let call = next == Some(&Tok::Punct('('));
        match t {
            Tok::Word(w) => {
                let prev = if i > 0 { toks.get(i - 1) } else { None };
                // "CHARACTER SET utf8mb4" (MySQL) não é o comando SET.
                if w == "SET" && !matches!(prev, Some(Tok::Word(p)) if p == "CHARACTER") {
                    return Err(err_at(ts!("SET não é aceito", "SET is not accepted")));
                }
                // REPLACE(...) é a função de texto; o comando REPLACE não.
                if w == "REPLACE" && !call {
                    return Err(err_at(ts!("REPLACE não é aceito", "REPLACE is not accepted")));
                }
                if w == "SHARE" && matches!(prev, Some(Tok::Word(p)) if p == "FOR") {
                    return Err(err_at(ts!("FOR SHARE trava linhas e não é aceito", "FOR SHARE locks rows and is not accepted")));
                }
                if FORBIDDEN.contains(&w.as_str()) {
                    return Err(err_at(&tr!("{w} não é aceito", "{w} is not accepted")));
                }
                if dangerous(w, call) {
                    return Err(err_at(&tr!("a função {} não é aceita", "the function {} is not accepted", w.to_lowercase())));
                }
            }
            Tok::Quoted(q) => {
                if dangerous(q, true) {
                    return Err(err_at(&tr!("a função {} não é aceita", "the function {} is not accepted", q.to_lowercase())));
                }
            }
            _ => {}
        }
    }
    let mut sent = text.trim().to_string();
    if engine.my() {
        sent = sent.replace(['\r', '\n'], " ");
    }
    Ok(Checked { sql: sent, kind })
}

// ---------------------------------------------------------------------------------------
// Mascaramento: aplicado no computador, antes de mostrar e antes de qualquer coisa ir à IA.

/// Lista padrão de nomes de coluna mascarados (editável por banco; a mesma de `servers.ts`).
pub const DEFAULT_MASK: &[&str] = &[
    "senha", "password", "passwd", "pwd", "token", "secret", "segredo", "api_key", "apikey", "access_key", "private_key", "credential",
    "cpf", "cnpj", "rg", "cartao", "card", "card_number", "cvv", "cvc", "hash", "salt", "otp", "pin", "iban", "ssn",
];

/// As colunas mascaradas em todo banco novo.
pub fn default_mask() -> Vec<String> {
    DEFAULT_MASK.iter().map(|s| s.to_string()).collect()
}

pub const MASK: crate::i18n::Msg = msg!("[mascarado]", "[masked]");

fn plain_ascii(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' => 'a',
            'é' | 'ê' | 'É' | 'Ê' => 'e',
            'í' | 'Í' => 'i',
            'ó' | 'ô' | 'õ' | 'Ó' | 'Ô' | 'Õ' => 'o',
            'ú' | 'ü' | 'Ú' => 'u',
            'ç' | 'Ç' => 'c',
            c => c,
        })
        .collect::<String>()
}

/// Pedaços do nome: `apiKey` -> ["api", "key"], `password_hash` -> ["password", "hash"].
fn name_tokens(name: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for ch in plain_ascii(name).chars() {
        if !ch.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if ch.is_ascii_uppercase() && prev_lower && !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
        prev_lower = ch.is_ascii_lowercase() || ch.is_ascii_digit();
        cur.push(ch.to_ascii_lowercase());
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

/// A coluna é sensível pelo nome? Termos curtos (até 4 letras, como `cpf`, `card`, `hash`) só
/// valem como pedaço inteiro do nome; os longos também dentro dele (`rolpassword`).
pub fn sensitive_column(name: &str, terms: &[String], emails: bool) -> bool {
    let tokens = name_tokens(name);
    let joined: String = tokens.concat();
    let hit = |term: &str| {
        let t: Vec<String> = name_tokens(term);
        if t.is_empty() {
            return false;
        }
        let compact: String = t.concat();
        let seq = tokens.windows(t.len()).any(|w| w == t.as_slice());
        seq || (compact.len() >= 5 && joined.contains(&compact))
    };
    terms.iter().any(|t| hit(t)) || (emails && (hit("email") || hit("e_mail")))
}

/// Termos da lista de mascaramento: letras, números e `_`, até 40 caracteres, no máximo 100.
pub fn valid_terms(terms: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for t in terms.iter().map(|t| plain_ascii(t.trim()).to_lowercase()).filter(|t| !t.is_empty()) {
        if t.len() > 40 || !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(tr!("Termo de mascaramento inválido: \"{}\" (use letras, números e _).", "Invalid masking term: \"{}\" (use letters, numbers and _).", crate::ssh::cut(&t, 40)));
        }
        if !out.contains(&t) {
            out.push(t);
        }
    }
    if out.len() > 100 {
        return Err(ts!("No máximo 100 termos de mascaramento.", "At most 100 masking terms.").into());
    }
    Ok(out)
}

fn luhn(digits: &[u8]) -> bool {
    let mut sum = 0u32;
    for (i, d) in digits.iter().rev().enumerate() {
        let mut v = u32::from(*d);
        if i % 2 == 1 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
    }
    sum % 10 == 0
}

/// Mascara padrões conhecidos dentro de um valor: o `redact` (JWT, chave privada, Bearer,
/// NOME=valor de segredo, usuário:senha em URL), CPF e CNPJ formatados, número de cartão
/// (13 a 19 dígitos que passam no Luhn) e, se pedido, e-mails.
pub fn mask_value(value: &str, emails: bool) -> String {
    let mut text = crate::remote::redact(value);
    // CPF 000.000.000-00, CNPJ 00.000.000/0000-00, cartão (com espaço ou hífen) — byte a byte.
    let b: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let digit_at = |k: usize| b.get(k).is_some_and(|c| c.is_ascii_digit());
    let fits = |at: usize, shape: &str| shape.chars().enumerate().all(|(k, s)| match s {
        'd' => digit_at(at + k),
        x => b.get(at + k) == Some(&x),
    });
    while i < b.len() {
        let boundary = i == 0 || !b[i - 1].is_ascii_alphanumeric();
        if boundary && digit_at(i) {
            let mut matched = None;
            for shape in ["ddd.ddd.ddd-dd", "dd.ddd.ddd/dddd-dd"] {
                let len = shape.chars().count();
                if fits(i, shape) && !digit_at(i + len) {
                    matched = Some(len);
                }
            }
            if matched.is_none() {
                // Cartão: 13–19 dígitos, separados ou não por espaço/hífen.
                let mut j = i;
                let mut digits = Vec::new();
                while j < b.len() && (b[j].is_ascii_digit() || ((b[j] == ' ' || b[j] == '-') && digit_at(j + 1) && digit_at(j.wrapping_sub(1)))) {
                    if let Some(d) = b[j].to_digit(10) {
                        digits.push(d as u8);
                    }
                    j += 1;
                }
                if (13..=19).contains(&digits.len()) && luhn(&digits) && !b.get(j).is_some_and(|c| c.is_ascii_alphanumeric()) {
                    matched = Some(j - i);
                }
            }
            if let Some(len) = matched {
                out.push_str(&MASK);
                i += len;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    text = out;
    if emails && text.contains('@') {
        text = mask_emails(&text);
    }
    text
}

pub(crate) fn mask_emails(text: &str) -> String {
    let b: Vec<char> = text.chars().collect();
    let local = |c: char| c.is_ascii_alphanumeric() || "._%+-".contains(c);
    let domain = |c: char| c.is_ascii_alphanumeric() || ".-".contains(c);
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '@' {
            let mut s = out.chars().count();
            let chars: Vec<char> = out.chars().collect();
            while s > 0 && local(chars[s - 1]) {
                s -= 1;
            }
            let mut j = i + 1;
            while j < b.len() && domain(b[j]) {
                j += 1;
            }
            let dom: String = b[i + 1..j].iter().collect();
            if s < chars.len() && dom.contains('.') && !dom.ends_with('.') {
                out = chars[..s].iter().collect();
                out.push_str(ts!("[e-mail mascarado]", "[masked email]"));
                i = j;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Masked {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Colunas mascaradas inteiras (pelo nome).
    pub masked_columns: Vec<String>,
    /// Células em que um padrão (JWT, CPF, cartão...) foi mascarado.
    pub masked_cells: usize,
}

/// Mascara um resultado: colunas sensíveis pelo nome e padrões em todas as células.
pub fn mask(columns: Vec<String>, rows: Vec<Vec<String>>, terms: &[String], emails: bool) -> Masked {
    let sensitive: Vec<bool> = columns.iter().map(|c| sensitive_column(c, terms, emails)).collect();
    let mut masked_cells = 0;
    let rows = rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .enumerate()
                .map(|(i, cell)| {
                    if sensitive.get(i).copied().unwrap_or(false) {
                        if cell == "NULL" || cell.is_empty() { cell } else { MASK.to_string() }
                    } else {
                        let m = mask_value(&cell, emails);
                        if m != cell {
                            masked_cells += 1;
                        }
                        m
                    }
                })
                .collect()
        })
        .collect();
    let masked_columns = columns.iter().zip(&sensitive).filter(|(_, s)| **s).map(|(c, _)| c.clone()).collect();
    Masked { columns, rows, masked_columns, masked_cells }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(sql: &str, e: Engine) -> Checked {
        check(sql, e).unwrap_or_else(|err| panic!("{sql:?} deveria passar: {err}"))
    }

    #[test]
    fn aceita_consultas_de_leitura() {
        for e in [Engine::Postgres, Engine::Mysql] {
            assert_eq!(ok("SELECT * FROM orders WHERE id = 1;", e).sql, "SELECT * FROM orders WHERE id = 1");
            assert_eq!(ok("select id, replace(nome, 'a', 'b') from clientes", e).kind, "select");
            assert_eq!(ok("WITH x AS (SELECT 1 AS a) SELECT a FROM x", e).kind, "select");
            assert_eq!(ok("EXPLAIN SELECT * FROM orders", e).kind, "explain");
            assert_eq!(ok("SHOW server_version", e).kind, "show");
            let _ = ok("SELECT comment, \"update\", status FROM posts WHERE note LIKE '%x%' || 'x' ", e);
            ok("SELECT substring(nome FROM 1 FOR 3) FROM t", e);
            ok("SELECT CASE WHEN a THEN 1 ELSE 2 END FROM t", e);
            ok("SELECT 'it''s', \"col\"\"x\" FROM t", e);
        }
        assert_eq!(ok("DESCRIBE orders", Engine::Mysql).kind, "describe");
        ok("SELECT CAST(x AS CHAR CHARACTER SET utf8mb4) FROM t", Engine::Mysql);
        let _ = ok("SELECT $$texto com DELETE e nao$$, $t$ x $t$", Engine::Postgres);
        ok("SELECT a$b FROM t", Engine::Postgres);
        // Comentários saem do texto enviado; no MySQL, uma linha só.
        assert_eq!(ok("SELECT 1 -- pega tudo\n, 2 /* x */ FROM t", Engine::Postgres).sql, "SELECT 1  \n, 2   FROM t");
        assert_eq!(ok("SELECT 1 # comentario\n, 2\nFROM t", Engine::Mysql).sql, "SELECT 1   , 2 FROM t");
        // "source" no começo de uma linha vira meio de linha: o cliente mysql não o executa.
        assert_eq!(ok("SELECT 1\nsource FROM t", Engine::Mysql).sql, "SELECT 1 source FROM t");
        // No MySQL, "--x" não é comentário (é menos menos x): fica no texto e é conferido.
        assert!(check("SELECT 1 --1\n", Engine::Mysql).unwrap().sql.contains("--1"));
        assert!(check("SELECT 1 --x, sleep(5)", Engine::Mysql).is_err());
    }

    #[test]
    fn recusa_consultas_hostis() {
        let pg = [
            "INSERT INTO t VALUES (1)",
            "UPDATE t SET a = 1",
            "DELETE FROM t",
            "DROP TABLE t",
            "SELECT 1; DELETE FROM t",
            "SELECT 1;;",
            "SELECT ';' ; SELECT 2",
            "SELECT 1 -- ; DROP TABLE t",
            "WITH x AS (DELETE FROM t RETURNING *) SELECT * FROM x",
            "WITH x AS (INSERT INTO t VALUES (1) RETURNING id) SELECT * FROM x",
            "WITH x AS (UPDATE t SET a=1 RETURNING id) SELECT 1",
            "WITH x AS (MERGE INTO t USING s ON true WHEN MATCHED THEN DELETE) SELECT 1",
            "SELECT pg_sleep(10)",
            "SELECT pg_catalog.pg_sleep(10)",
            "SELECT \"pg_sleep\"(10)",
            "SELECT pg_sleep_for('1 min')",
            "SELECT pg_read_file('/etc/passwd')",
            "SELECT pg_read_binary_file('/etc/shadow')",
            "SELECT * FROM pg_ls_dir('/')",
            "SELECT lo_import('/etc/passwd')",
            "SELECT lo_export(1, '/tmp/x')",
            "SELECT * FROM dblink('host=evil', 'select 1') AS t(a int)",
            "SELECT set_config('default_transaction_read_only', 'off', false)",
            "SELECT query_to_xml('delete from t', true, true, '')",
            "SELECT pg_terminate_backend(123)",
            "SELECT nextval('seq')",
            "SELECT setval('seq', 1)",
            "SELECT pg_advisory_lock(1)",
            "SELECT * FROM t FOR UPDATE",
            "SELECT * FROM t FOR SHARE",
            "SELECT * FROM t FOR NO KEY UPDATE",
            "SELECT * INTO nova FROM t",
            "COPY t TO '/tmp/x'",
            "COPY (SELECT 1) TO PROGRAM 'id'",
            "EXPLAIN ANALYZE SELECT 1",
            "EXPLAIN (ANALYZE true) DELETE FROM t",
            "EXPLAIN (ANALYSE) SELECT 1",
            "SET default_transaction_read_only = off",
            "SELECT 1 \\g |id",
            "SELECT 1\n\\! id",
            "SELECT E'\\x41'",
            "SELECT U&\"!0070g_sleep\" UESCAPE '!' (1)",
            "BEGIN; SELECT 1",
            "COMMIT",
            "VACUUM",
            "CALL p()",
            "DO $$BEGIN END$$",
            "PREPARE p AS DELETE FROM t",
            "EXECUTE p",
            "LISTEN x",
            "SELECT pg_notify('x','y')",
            "/* x */ DELETE FROM t",
            "SELECT 1 /* nao fecha",
            "SELECT 'nao fecha",
            "SELECT \"nao fecha",
            "SELECT $a$ nao fecha",
            "SELECT /* /* aninhado */ pg_sleep(1) */ 1",
            "TABLE t",
            "VALUES (1)",
            "(SELECT 1)",
            "",
            "   ",
            "SELECT 1\u{0}",
            "SELECT pg_stat_reset()",
            "SELECT pg_create_restore_point('x')",
            "SELECT txid_current() ; SELECT 1",
        ];
        for sql in pg {
            assert!(check(sql, Engine::Postgres).is_err(), "Postgres deveria recusar: {sql:?}");
        }
        let my = [
            "SELECT * FROM t INTO OUTFILE '/tmp/x'",
            "SELECT * FROM t INTO DUMPFILE '/tmp/x'",
            "SELECT 1 INTO @a",
            "SELECT sleep(10)",
            "SELECT SLEEP (10)",
            "SELECT benchmark(100000000, md5('x'))",
            "SELECT load_file('/etc/passwd')",
            "SELECT get_lock('x', 10)",
            "SELECT * FROM t LOCK IN SHARE MODE",
            "SELECT * FROM t FOR UPDATE",
            "SELECT 1 /*! , sleep(10) */",
            "SELECT 1 /*!50000 INTO OUTFILE '/tmp/x' */",
            "SELECT 1 /*M! , sleep(1) */",
            "SELECT /*+ MAX_EXECUTION_TIME(1) */ 1",
            "REPLACE INTO t VALUES (1)",
            "HANDLER t OPEN",
            "LOAD DATA INFILE '/etc/passwd' INTO TABLE t",
            "SELECT 1\nsystem id",
            "SELECT 1\ndelimiter //",
            "SELECT 1 \\! id",
            "SELECT * FROM t PROCEDURE ANALYSE()",
            "SET SESSION TRANSACTION READ WRITE",
            "SELECT `sleep`(5)",
            "SELECT \"sleep\"(5)",
            "SHOW TABLES; DROP TABLE t",
            "DESCRIBE t; DELETE FROM t",
            "SELECT 1 -- x\n; DELETE FROM t",
            "KILL 1",
            "FLUSH TABLES",
        ];
        for sql in my {
            assert!(check(sql, Engine::Mysql).is_err(), "MySQL deveria recusar: {sql:?}");
            assert!(check(sql, Engine::Mariadb).is_err(), "MariaDB deveria recusar: {sql:?}");
        }
        // Mensagem clara.
        assert!(check("DELETE FROM t", Engine::Postgres).unwrap_err().starts_with("Consulta recusada"));
        assert!(check("SELECT \\", Engine::Postgres).unwrap_err().contains("barra invertida"));
        assert!(check(&"SELECT 1 ".repeat(5000), Engine::Postgres).unwrap_err().contains("longa demais"));
    }

    #[test]
    fn mascara_colunas_e_padroes() {
        let terms: Vec<String> = DEFAULT_MASK.iter().map(|s| s.to_string()).collect();
        for c in ["password", "password_hash", "senha", "remember_token", "apiKey", "api_key", "cpf", "cliente_cpf", "cartao_numero", "cartão", "card_number", "cvv", "rolpassword", "stripeSecret", "two_factor_secret", "hash", "otp"] {
            assert!(sensitive_column(c, &terms, false), "{c}");
        }
        for c in ["id", "nome", "cardinality", "discard_reason", "shipping", "status", "created_at", "description", "email"] {
            assert!(!sensitive_column(c, &terms, false), "{c}");
        }
        assert!(sensitive_column("email", &terms, true) && sensitive_column("userEmail", &terms, true));

        let v = mask_value("cpf 123.456.789-09 cnpj 12.345.678/0001-95 cartão 4111 1111 1111 1111 e 4111111111111111 pedido 12345678901234", false);
        assert_eq!(v, "cpf [mascarado] cnpj [mascarado] cartão [mascarado] e [mascarado] pedido 12345678901234");
        assert!(mask_value("Authorization: Bearer abcdefghijklmnop123", false).contains("[oculto]"));
        assert!(mask_value("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcdefghijklmnopqrstuv", false).contains("[jwt oculto]"));
        assert!(mask_value("-----BEGIN RSA PRIVATE KEY-----\nMIIx\n-----END RSA PRIVATE KEY-----", false).contains("[chave privada oculta]"));
        assert_eq!(mask_value("fale com ana.silva+x@exemplo.com.br hoje", true), "fale com [e-mail mascarado] hoje");
        assert_eq!(mask_value("fale com ana@exemplo.com.br", false), "fale com ana@exemplo.com.br");
        assert_eq!(mask_value("@usuario sem dominio", true), "@usuario sem dominio");

        let m = mask(
            vec!["id".into(), "email".into(), "password".into(), "obs".into()],
            vec![vec!["1".into(), "a@b.com".into(), "$2y$10$abc".into(), "token=xyz123456".into()], vec!["2".into(), "NULL".into(), "NULL".into(), "ok".into()]],
            &terms,
            true,
        );
        assert_eq!(m.masked_columns, vec!["email", "password"]);
        assert_eq!(m.rows[0], vec!["1", "[mascarado]", "[mascarado]", "token=[oculto]"]);
        assert_eq!(m.rows[1], vec!["2", "NULL", "NULL", "ok"]);
        assert_eq!(m.masked_cells, 1);

        assert_eq!(valid_terms(&[" Senha ".into(), "senha".into(), "cartão".into()]).unwrap(), vec!["senha", "cartao"]);
        assert!(valid_terms(&["a b".into()]).is_err() && valid_terms(&["x;y".into()]).is_err());
    }
}
