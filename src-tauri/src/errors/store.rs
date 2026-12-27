//! O que a central guarda no banco deste computador. Nada disto sai daqui.

use super::parse::Event;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS error_watches (owner TEXT NOT NULL, owner_id INTEGER NOT NULL, enabled INTEGER NOT NULL, on_at INTEGER NOT NULL, config TEXT NOT NULL DEFAULT '{}',
  PRIMARY KEY (owner, owner_id));
CREATE TABLE IF NOT EXISTS error_groups (id INTEGER PRIMARY KEY AUTOINCREMENT, owner TEXT NOT NULL, owner_id INTEGER NOT NULL, source TEXT NOT NULL, signature TEXT NOT NULL, family TEXT NOT NULL,
  kind TEXT NOT NULL, message TEXT NOT NULL, place TEXT NOT NULL, sample TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'open', mark TEXT NOT NULL DEFAULT '', at_least INTEGER NOT NULL DEFAULT 0,
  count INTEGER NOT NULL DEFAULT 0, first_at INTEGER NOT NULL, last_at INTEGER NOT NULL, resolved_at INTEGER, session_id TEXT, UNIQUE (owner, owner_id, signature));
CREATE INDEX IF NOT EXISTS error_groups_family ON error_groups (owner, owner_id, family);
CREATE TABLE IF NOT EXISTS error_days (group_id INTEGER NOT NULL, day TEXT NOT NULL, count INTEGER NOT NULL, PRIMARY KEY (group_id, day));
CREATE TABLE IF NOT EXISTS error_places (group_id INTEGER NOT NULL, source TEXT NOT NULL, count INTEGER NOT NULL, last_at INTEGER NOT NULL, PRIMARY KEY (group_id, source));
CREATE TABLE IF NOT EXISTS error_cursors (owner TEXT NOT NULL, owner_id INTEGER NOT NULL, source TEXT NOT NULL, key TEXT NOT NULL, data TEXT NOT NULL, read_at INTEGER NOT NULL,
  PRIMARY KEY (owner, owner_id, source, key));
CREATE TABLE IF NOT EXISTS error_sources (owner TEXT NOT NULL, owner_id INTEGER NOT NULL, source TEXT NOT NULL, state TEXT NOT NULL, detail TEXT NOT NULL DEFAULT '', read_at INTEGER NOT NULL,
  ok_at INTEGER, gap INTEGER NOT NULL DEFAULT 0, full INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (owner, owner_id, source));";

/// Grupos por fonte. Passou disto, os novos não entram e a tela avisa.
pub const MAX_GROUPS: i64 = 500;
/// Tantos grupos do mesmo tipo e lugar, só com a mensagem diferente: daí em diante são um só.
const MAX_FAMILY: i64 = 20;
const KEEP_DAYS: i64 = 90;
const DAY: i64 = 86_400;

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    Project(i64),
    Server(i64),
}

impl Owner {
    pub fn kind(self) -> &'static str {
        match self {
            Owner::Project(_) => "project",
            Owner::Server(_) => "server",
        }
    }
    pub fn id(self) -> i64 {
        match self {
            Owner::Project(id) | Owner::Server(id) => id,
        }
    }
    fn of(kind: &str, id: i64) -> Owner {
        if kind == "server" { Owner::Server(id) } else { Owner::Project(id) }
    }
}

/// O que ler. `docker` e `paths` valem para projetos; `sources`, para servidores.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub docker: bool,
    pub paths: Vec<String>,
    pub sources: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Watched {
    pub owner: Owner,
    pub enabled: bool,
    pub on_at: i64,
    pub config: Config,
}

pub fn watches(db: &Connection) -> Result<Vec<Watched>, String> {
    let mut st = db.prepare("SELECT owner, owner_id, enabled, on_at, config FROM error_watches").map_err(err)?;
    let rows = st
        .query_map([], |r| {
            Ok(Watched {
                owner: Owner::of(&r.get::<_, String>(0)?, r.get(1)?),
                enabled: r.get(2)?,
                on_at: r.get(3)?,
                config: serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default(),
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Religar recomeça em silêncio (`on_at` novo); mudar só o que se lê, não.
pub fn set_watch(db: &Connection, owner: Owner, enabled: bool, config: &Config, now: i64) -> Result<(), String> {
    let text = serde_json::to_string(config).map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO error_watches (owner, owner_id, enabled, on_at, config) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (owner, owner_id) DO UPDATE SET on_at = CASE WHEN enabled = 0 AND ?3 = 1 THEN MAX(?4, on_at + 1) ELSE on_at END, enabled = ?3, config = ?5",
        params![owner.kind(), owner.id(), enabled, now, text],
    )
    .map(|_| ())
    .map_err(err)
}

/// Os pontos de leitura de uma fonte.
pub fn cursors(db: &Connection, owner: Owner, source: &str) -> Result<HashMap<String, String>, String> {
    let mut st = db.prepare("SELECT key, data FROM error_cursors WHERE owner = ?1 AND owner_id = ?2 AND source = ?3").map_err(err)?;
    let rows = st.query_map(params![owner.kind(), owner.id(), source], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Source {
    pub source: String,
    /// `ok`, `docker`, `gone`, `failed`, `empty`.
    pub state: String,
    pub detail: String,
    pub read_at: i64,
    pub ok_at: Option<i64>,
    /// Houve um trecho que não deu para ler: as contagens são "pelo menos".
    pub gap: bool,
    /// Erros diferentes que não entraram por causa do teto.
    pub full: i64,
}

pub fn sources(db: &Connection, owner: Owner) -> Result<Vec<Source>, String> {
    let mut st = db.prepare("SELECT source, state, detail, read_at, ok_at, gap, full FROM error_sources WHERE owner = ?1 AND owner_id = ?2 ORDER BY source").map_err(err)?;
    let rows = st
        .query_map(params![owner.kind(), owner.id()], |r| {
            Ok(Source { source: r.get(0)?, state: r.get(1)?, detail: r.get(2)?, read_at: r.get(3)?, ok_at: r.get(4)?, gap: r.get(5)?, full: r.get(6)? })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// O estado de uma fonte que não deu para ler. A última leitura boa continua registrada.
pub fn set_state(db: &Connection, owner: Owner, source: &str, state: &str, detail: &str, now: i64) -> Result<(), String> {
    let ok = (state == "ok").then_some(now);
    db.execute(
        "INSERT INTO error_sources (owner, owner_id, source, state, detail, read_at, ok_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (owner, owner_id, source) DO UPDATE SET state = ?4, detail = ?5, read_at = ?6, ok_at = COALESCE(?7, ok_at)",
        params![owner.kind(), owner.id(), source, state, detail, now, ok],
    )
    .map(|_| ())
    .map_err(err)
}

/// O resultado de uma leitura: os erros e até onde se leu, gravados juntos ou nada.
#[derive(Debug, Default)]
pub struct Batch {
    pub source: String,
    pub events: Vec<Event>,
    pub cursors: Vec<(String, String)>,
    /// Pontos de leitura de arquivos e containers que não existem mais.
    pub gone: Vec<String>,
    pub gap: bool,
}

/// Um erro que merece aviso.
#[derive(Clone, Debug, PartialEq)]
pub struct News {
    pub id: i64,
    pub owner: Owner,
    pub kind: String,
    pub back: bool,
}

/// Ainda ligado, e desde a mesma vez?
pub fn live(db: &Connection, owner: Owner, on_at: i64) -> bool {
    db.query_row("SELECT 1 FROM error_watches WHERE owner = ?1 AND owner_id = ?2 AND enabled = 1 AND on_at = ?3", params![owner.kind(), owner.id(), on_at], |_| Ok(())).is_ok()
}

/// Soma uma leitura. `on_at` é o da hora em que ela começou: se a pessoa desligou no meio, nada entra.
pub fn ingest(db: &mut Connection, owner: Owner, on_at: i64, batch: &Batch, now: i64) -> Result<Vec<News>, String> {
    let tx = db.transaction().map_err(err)?;
    if !live(&tx, owner, on_at) {
        return Ok(Vec::new());
    }
    let read: Option<i64> = tx
        .query_row("SELECT ok_at FROM error_sources WHERE owner = ?1 AND owner_id = ?2 AND source = ?3", params![owner.kind(), owner.id(), batch.source], |r| r.get(0))
        .optional()
        .map_err(err)?
        .flatten();
    // A primeira leitura de uma fonte mostra o que já estava lá, sem avisar.
    let silent = read.is_none_or(|t| t < on_at);
    let mut news: Vec<News> = Vec::new();
    let mut full = 0;
    let mut here: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM error_places p JOIN error_groups g ON g.id = p.group_id WHERE g.owner = ?1 AND g.owner_id = ?2 AND (p.source = ?3 OR substr(p.source, 1, length(?3) + 1) = ?3 || '/')",
            params![owner.kind(), owner.id(), batch.source],
            |r| r.get(0),
        )
        .map_err(err)?;
    for e in &batch.events {
        let at = e.at.unwrap_or(now).clamp(0, now);
        let find = |signature: &str| {
            tx.query_row(
                "SELECT id, status, resolved_at FROM error_groups WHERE owner = ?1 AND owner_id = ?2 AND signature = ?3",
                params![owner.kind(), owner.id(), signature],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i64>>(2)?)),
            )
            .optional()
            .map_err(err)
        };
        let silent = silent || e.old;
        let mut signature = &e.signature;
        let mut group = find(signature)?;
        if group.is_none() {
            let same: i64 = tx
                .query_row("SELECT COUNT(*) FROM error_groups WHERE owner = ?1 AND owner_id = ?2 AND family = ?3", params![owner.kind(), owner.id(), e.family], |r| r.get(0))
                .map_err(err)?;
            if same >= MAX_FAMILY {
                signature = &e.family;
                group = find(signature)?;
            }
        }
        let id = match group {
            None => {
                if here >= MAX_GROUPS {
                    full += 1;
                    continue;
                }
                tx.execute(
                    "INSERT INTO error_groups (owner, owner_id, source, signature, family, kind, message, place, sample, mark, first_at, last_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
                    params![owner.kind(), owner.id(), e.source, signature, e.family, e.kind, e.message, e.place, e.sample, if silent { "" } else { "new" }, at],
                )
                .map_err(err)?;
                let id = tx.last_insert_rowid();
                if !silent {
                    news.push(News { id, owner, kind: e.kind.clone(), back: false });
                }
                id
            }
            Some((id, status, resolved)) => {
                // O log de antes de resolver, lido depois, não traz o erro de volta.
                if status == "resolved" && at > resolved.unwrap_or(0) {
                    tx.execute("UPDATE error_groups SET status = 'open', resolved_at = NULL, mark = 'back' WHERE id = ?1", [id]).map_err(err)?;
                    if !silent {
                        news.push(News { id, owner, kind: e.kind.clone(), back: true });
                    }
                }
                // O exemplo é sempre o mais recente.
                tx.execute(
                    "UPDATE error_groups SET sample = ?2, message = ?3, place = ?4, source = ?5 WHERE id = ?1 AND last_at <= ?6",
                    params![id, e.sample, e.message, e.place, batch.source, at],
                )
                .map_err(err)?;
                id
            }
        };
        tx.execute("UPDATE error_groups SET count = count + 1, first_at = MIN(first_at, ?2), last_at = MAX(last_at, ?2) WHERE id = ?1", params![id, at]).map_err(err)?;
        tx.execute(
            "INSERT INTO error_days (group_id, day, count) VALUES (?1, date(?2, 'unixepoch', 'localtime'), 1) ON CONFLICT (group_id, day) DO UPDATE SET count = count + 1",
            params![id, at],
        )
        .map_err(err)?;
        here += tx.execute("INSERT OR IGNORE INTO error_places (group_id, source, count, last_at) VALUES (?1, ?2, 0, ?3)", params![id, e.source, at]).map_err(err)? as i64;
        tx.execute("UPDATE error_places SET count = count + 1, last_at = MAX(last_at, ?3) WHERE group_id = ?1 AND source = ?2", params![id, e.source, at]).map_err(err)?;
    }
    if batch.gap {
        tx.execute(
            "UPDATE error_groups SET at_least = 1 WHERE owner = ?1 AND owner_id = ?2 AND id IN (SELECT group_id FROM error_places WHERE source = ?3 OR substr(source, 1, length(?3) + 1) = ?3 || '/')",
            params![owner.kind(), owner.id(), batch.source],
        )
        .map_err(err)?;
    }
    for (key, data) in &batch.cursors {
        tx.execute(
            "INSERT OR REPLACE INTO error_cursors (owner, owner_id, source, key, data, read_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![owner.kind(), owner.id(), batch.source, key, data, now],
        )
        .map_err(err)?;
    }
    for key in &batch.gone {
        tx.execute("DELETE FROM error_cursors WHERE owner = ?1 AND owner_id = ?2 AND source = ?3 AND key = ?4", params![owner.kind(), owner.id(), batch.source, key]).map_err(err)?;
    }
    set_state(&tx, owner, &batch.source, "ok", "", now)?;
    tx.execute(
        "UPDATE error_sources SET gap = MAX(gap, ?4), full = full + ?5 WHERE owner = ?1 AND owner_id = ?2 AND source = ?3",
        params![owner.kind(), owner.id(), batch.source, batch.gap, full],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    
    Ok(news)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Group {
    pub id: i64,
    pub owner: String,
    pub owner_id: i64,
    pub source: String,
    pub kind: String,
    pub message: String,
    pub place: String,
    pub sample: String,
    /// `open`, `resolved`, `ignored`.
    pub status: String,
    /// `new`, `back` ou vazio.
    pub mark: String,
    pub at_least: bool,
    pub count: i64,
    pub first_at: i64,
    pub last_at: i64,
    pub session_id: Option<String>,
    /// A tarefa criada a partir deste erro.
    pub task_id: Option<i64>,
}

impl Group {
    pub fn who(&self) -> Owner {
        Owner::of(&self.owner, self.owner_id)
    }
}

const FIELDS: &str = "id, owner, owner_id, source, kind, message, place, sample, status, mark, at_least, count, first_at, last_at, session_id, task_id";

fn group_row(r: &rusqlite::Row) -> rusqlite::Result<Group> {
    Ok(Group {
        id: r.get(0)?,
        owner: r.get(1)?,
        owner_id: r.get(2)?,
        source: r.get(3)?,
        kind: r.get(4)?,
        message: r.get(5)?,
        place: r.get(6)?,
        sample: r.get(7)?,
        status: r.get(8)?,
        mark: r.get(9)?,
        at_least: r.get(10)?,
        count: r.get(11)?,
        first_at: r.get(12)?,
        last_at: r.get(13)?,
        session_id: r.get(14)?,
        task_id: r.get(15)?,
    })
}

/// Os mais recentes primeiro, sem o exemplo (só o detalhe precisa dele).
pub fn groups(db: &Connection) -> Result<Vec<Group>, String> {
    let mut st = db.prepare(&format!("SELECT {} FROM error_groups ORDER BY last_at DESC, id DESC LIMIT 2000", FIELDS.replace("sample", "''"))).map_err(err)?;
    let rows = st.query_map([], group_row).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn group(db: &Connection, id: i64) -> Result<Group, String> {
    db.query_row(&format!("SELECT {FIELDS} FROM error_groups WHERE id = ?1"), [id], group_row)
        .optional()
        .map_err(err)?
        .ok_or_else(|| ts!("Este erro não está mais na lista.", "This error is no longer in the list.").into())
}

/// As ocorrências por dia, do mais antigo para o mais novo.
pub fn days(db: &Connection, id: i64) -> Result<Vec<(String, i64)>, String> {
    let mut st = db.prepare("SELECT day, count FROM error_days WHERE group_id = ?1 ORDER BY day").map_err(err)?;
    let rows = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn places(db: &Connection, id: i64) -> Result<Vec<(String, i64)>, String> {
    let mut st = db.prepare("SELECT source, count FROM error_places WHERE group_id = ?1 ORDER BY count DESC, source").map_err(err)?;
    let rows = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn set_status(db: &Connection, id: i64, status: &str, now: i64) -> Result<(), String> {
    if !["open", "resolved", "ignored"].contains(&status) {
        return Err(ts!("Estado inválido", "Invalid state").into());
    }
    let resolved = (status == "resolved").then_some(now);
    match db.execute("UPDATE error_groups SET status = ?2, resolved_at = ?3, mark = '' WHERE id = ?1", params![id, status, resolved]).map_err(err)? {
        0 => group(db, id).map(|_| ()),
        _ => Ok(()),
    }
}

/// Liga o erro à tarefa que vai resolvê-lo. A pessoa já o viu.
pub fn set_task(db: &Connection, id: i64, task: i64) -> Result<(), String> {
    db.execute("UPDATE error_groups SET task_id = ?2, mark = '' WHERE id = ?1", params![id, task]).map(|_| ()).map_err(err)
}

/// Desliga dos erros as tarefas que não existem mais: o SQLite reaproveita os números.
pub fn drop_tasks(db: &Connection) -> Result<(), String> {
    db.execute("UPDATE error_groups SET task_id = NULL WHERE task_id IS NOT NULL AND task_id NOT IN (SELECT id FROM tasks)", []).map(|_| ()).map_err(err)
}

/// Bancos de versões anteriores não têm a tarefa do erro.
pub fn prepare(db: &Connection) -> Result<(), String> {
    db.execute_batch(SCHEMA).map_err(err)?;
    if db.prepare("SELECT task_id FROM error_groups").is_err() {
        db.execute("ALTER TABLE error_groups ADD COLUMN task_id INTEGER", []).map_err(err)?;
    }
    Ok(())
}

/// A pessoa abriu o erro: ele deixa de contar como novo.
pub fn see(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("UPDATE error_groups SET mark = '' WHERE id = ?1", [id]).map(|_| ()).map_err(err)
}

pub fn see_all(db: &Connection) -> Result<(), String> {
    db.execute("UPDATE error_groups SET mark = '' WHERE mark != ''", []).map(|_| ()).map_err(err)
}

pub fn link_session(db: &Connection, id: i64, session: &str) -> Result<(), String> {
    db.execute("UPDATE error_groups SET session_id = ?2, mark = '' WHERE id = ?1", params![id, session]).map(|_| ()).map_err(err)
}

pub fn unlink_session(db: &Connection, session: &str) -> Result<(), String> {
    db.execute("UPDATE error_groups SET session_id = NULL WHERE session_id = ?1", [session]).map(|_| ()).map_err(err)
}

/// (novos, que voltaram), só entre os abertos.
pub fn counts(db: &Connection) -> Result<(i64, i64), String> {
    db.query_row("SELECT COALESCE(SUM(mark = 'new'), 0), COALESCE(SUM(mark = 'back'), 0) FROM error_groups WHERE status = 'open'", [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)
}

fn drop_groups(db: &Connection, filter: &str, args: &[&dyn rusqlite::ToSql]) -> Result<(), String> {
    for table in ["error_days", "error_places"] {
        db.execute(&format!("DELETE FROM {table} WHERE group_id IN (SELECT id FROM error_groups WHERE {filter})"), args).map_err(err)?;
    }
    db.execute(&format!("DELETE FROM error_groups WHERE {filter}"), args).map(|_| ()).map_err(err)
}

/// Projeto ou servidor apagado: some tudo o que era dele. O SQLite reaproveita ids.
pub fn forget(db: &Connection, owner: Owner) -> Result<(), String> {
    drop_groups(db, "owner = ?1 AND owner_id = ?2", &[&owner.kind(), &owner.id()])?;
    for table in ["error_watches", "error_cursors", "error_sources"] {
        db.execute(&format!("DELETE FROM {table} WHERE owner = ?1 AND owner_id = ?2"), params![owner.kind(), owner.id()]).map_err(err)?;
    }
    Ok(())
}

/// O servidor mudou de endereço: o que foi lido no antigo não vale no novo.
pub fn restart(db: &Connection, owner: Owner) -> Result<(), String> {
    for table in ["error_cursors", "error_sources"] {
        db.execute(&format!("DELETE FROM {table} WHERE owner = ?1 AND owner_id = ?2"), params![owner.kind(), owner.id()]).map_err(err)?;
    }
    Ok(())
}

/// Tira da tela o estado das fontes que a pessoa deixou de vigiar. Os pontos de leitura ficam.
pub fn keep_sources(db: &Connection, owner: Owner, keep: &dyn Fn(&str) -> bool) -> Result<(), String> {
    for s in sources(db, owner)?.iter().filter(|s| !keep(&s.source)) {
        db.execute("DELETE FROM error_sources WHERE owner = ?1 AND owner_id = ?2 AND source = ?3", params![owner.kind(), owner.id(), s.source]).map_err(err)?;
    }
    Ok(())
}

pub fn purge(db: &Connection, now: i64) -> Result<(), String> {
    let old = now - KEEP_DAYS * DAY;
    drop_groups(db, "status != 'open' AND last_at < ?1", &[&old])?;
    db.execute("DELETE FROM error_days WHERE day < date(?1, 'unixepoch', 'localtime')", [old]).map_err(err)?;
    // Só os de container: o de um arquivo parado há meses ainda diz até onde ele foi lido.
    db.execute("DELETE FROM error_cursors WHERE read_at < ?1 AND (key LIKE '%:out' OR key LIKE '%:err')", [now - 30 * DAY]).map(|_| ()).map_err(err)
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
