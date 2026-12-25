//! Leitura dos servidores.
//!
//! A regra que manda aqui: vigiar NUNCA abre conexão. Todo comando passa por `Guard::run`, que só
//! anda com a conexão que a pessoa abriu no botão Conectar, e nada neste módulo sabe conectar (um
//! teste confere o texto dos arquivos). Caiu, desconectou ou pausou: para, e quem reabre é a pessoa.

use super::follow::{self, Entry, Output, Piece, Reader};
use super::local::Fail;
use crate::servers::{self, LogSource, Server};
use crate::ssh::{self, Captured, Limits, Spare, Ssh};
use crate::logdirs;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

/// Containers lidos por vez numa fonte compose; os outros ficam para as próximas.
const CONTAINERS: usize = 5;
const MAX_FILES: usize = 3;
const FILE_BYTES: u64 = 512 * 1024;
const READ: Limits = Limits { timeout: Duration::from_secs(20), max_bytes: 1024 * 1024 };

#[derive(Debug, PartialEq)]
pub enum Stop {
    /// Sem conexão (ou pausado): só a pessoa muda isso.
    Off(String),
    /// A pessoa está usando o servidor: tenta na próxima volta, sem contar como falha.
    Busy,
    Failed(String),
}

impl From<Fail> for Stop {
    fn from(f: Fail) -> Stop {
        Stop::Failed(f.1)
    }
}

pub fn key(s: &LogSource) -> String {
    format!("{}:{}", s.kind, s.value)
}

struct Guard<'a> {
    ssh: &'a Ssh,
    s: &'a Server,
    /// Por que parou no meio: os leitores só repassam texto.
    stop: RefCell<Option<Stop>>,
}

impl Guard<'_> {
    /// Confere a conexão, a pausa, os canais e o limite por minuto antes de cada comando.
    fn ready(&self) -> Result<(), String> {
        let stop = match self.ssh.spare(&self.s.target()) {
            Ok(()) => return Ok(()),
            Err(Spare::Never) => Stop::Off(ts!("No Windows, cada leitura abriria uma conexão nova. Por isso os servidores não são vigiados.", "On Windows, each read would open a new connection. That is why servers are not watched.").into()),
            Err(Spare::Off(why)) => Stop::Off(why),
            Err(Spare::Busy) => Stop::Busy,
        };
        *self.stop.borrow_mut() = Some(stop);
        Err(String::new())
    }

    fn run(&self, args: &[&str], limits: Limits) -> Result<Captured, String> {
        self.ready()?;
        self.ssh.exec(&self.s.target(), args, limits).map_err(|e| self.failed(e))
    }

    fn failed(&self, e: String) -> String {
        if ssh::local_refusal(&e) {
            *self.stop.borrow_mut() = Some(Stop::Off(e.clone()));
        }
        e
    }

    fn checked(&self, args: &[&str], limits: Limits) -> Result<Captured, String> {
        let out = self.run(args, limits)?;
        // Cortado no teto, o comando é encerrado aqui: o código de saída não diz nada.
        match servers::remote_failed(&out, self.s.port).filter(|_| !out.truncated) {
            Some(e) => Err(e),
            None => Ok(out),
        }
    }
}

/// Uma leitura de uma fonte. `turn` muda a cada vez, para revezar os containers de um compose.
pub fn read(ssh: &Ssh, s: &Server, source: &LogSource, cursors: &HashMap<String, String>, last_read: Option<i64>, turn: usize, now: i64) -> Result<Piece, Stop> {
    let g = Guard { ssh, s, stop: RefCell::new(None) };
    let label = key(source);
    let known = last_read.is_some();
    let result = match source.kind.as_str() {
        "container" => container(&g, &source.value, &label, known, true, cursors, now),
        "compose" => compose(&g, source, &label, known, cursors, turn, now),
        "unit" => unit(&g, source, &label, cursors, now),
        "file" => file(&g, source, &label, cursors, last_read, now),
        "dir" => dir(&g, source, &label, cursors, last_read, now),
        _ => Err(ts!("Tipo de fonte de log inválido.", "Invalid log source type.").into()),
    };
    result.map_err(|e| g.stop.into_inner().unwrap_or_else(|| Stop::Failed(ssh::headline(&e).to_string())))
}

fn container(g: &Guard, id: &str, label: &str, known: bool, running: bool, cursors: &HashMap<String, String>, now: i64) -> Result<Piece, String> {
    ssh::valid_container(id)?;
    follow::container(id, label, known, running, cursors, now, &|args| {
        let out = g.checked(&servers::docker(g.s, args), READ)?;
        Ok(Output { stdout: out.stdout, stderr: out.stderr, cut: out.truncated })
    })
}

/// (id, serviço, rodando), do `docker ps` em JSON por linha.
fn parse_containers(text: &str) -> Vec<(String, String, bool)> {
    let mut all: Vec<(String, String, bool)> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .filter_map(|v| {
            let id = v.get("ID")?.as_str()?.to_string();
            ssh::valid_container(&id).ok()?;
            let labels = v.get("Labels").and_then(Value::as_str).unwrap_or("");
            let name = v.get("Names").and_then(Value::as_str).unwrap_or("");
            let service = labels.split(',').find_map(|kv| kv.strip_prefix("com.docker.compose.service=")).unwrap_or(name);
            let running = v.get("State").and_then(Value::as_str).is_none_or(|s| matches!(s, "running" | "restarting" | "paused"));
            Some((id, ssh::cut(&ssh::sanitize(service), 60), running))
        })
        .take(60)
        .collect();
    all.sort();
    all
}

fn compose(g: &Guard, source: &LogSource, label: &str, known: bool, cursors: &HashMap<String, String>, turn: usize, now: i64) -> Result<Piece, String> {
    ssh::valid_compose_project(&source.value)?;
    let filter = format!("label=com.docker.compose.project={}", source.value);
    let out = g.checked(&servers::docker(g.s, &["ps", "-a", "--filter", &filter, "--format", "{{json .}}"]), servers::SMALL)?;
    let mut all = parse_containers(&out.stdout);
    if all.is_empty() {
        return Err(tr!("Nenhum container do projeto \"{}\" no servidor.", "No container of the project \"{}\" on the server.", source.value));
    }
    // Parado e já lido não gasta vez.
    all.retain(|(id, _, running)| *running || !cursors.get(&format!("{id}:out")).is_some_and(|c| c.contains("\"done\":true")));
    let mut piece = Piece::default();
    let n = all.len().max(1);
    for i in 0..n.min(CONTAINERS).min(all.len()) {
        let (id, service, running) = &all[(turn * CONTAINERS + i) % n];
        // Um container que ainda não teve a vez não é novidade: a primeira leitura dele é a curta.
        let fresh = known && (n <= CONTAINERS || turn * CONTAINERS >= n);
        let first = !fresh && !cursors.contains_key(&format!("{id}:out"));
        match container(g, id, &format!("{label}/{service}"), fresh, *running, cursors, now) {
            Ok(mut p) => {
                p.events.iter_mut().for_each(|e| e.old = first);
                piece.add(p);
            }
            Err(e) if e.contains("No such container") => {}
            // O que já foi lido vale; o resto fica para a próxima.
            Err(_) if g.stop.borrow().as_ref() == Some(&Stop::Busy) && !piece.cursors.is_empty() => {
                g.stop.borrow_mut().take();
                break;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(piece)
}

fn unit(g: &Guard, source: &LogSource, label: &str, cursors: &HashMap<String, String>, now: i64) -> Result<Piece, String> {
    ssh::valid_unit(&source.value)?;
    follow::journal(label, cursors, now, &|n, since| {
        let unit = format!("--unit={}", source.value);
        let lines = format!("--lines={n}");
        let since = since.map(|e| format!("--since=@{e}"));
        let mut args = vec!["journalctl", unit.as_str(), lines.as_str(), "--no-pager", "--quiet", "--output=short-iso"];
        args.extend(since.as_deref());
        let out = g.checked(&args, READ)?;
        let whole = if out.truncated { out.stdout.rsplit_once('\n').map_or("", |x| x.0) } else { &out.stdout };
        let text: String = whole.lines().map(|l| l.split_once(' ').map_or_else(|| l.to_string(), |(ts, rest)| format!("{} {rest}", servers::iso_offset(ts))) + "\n").collect();
        Ok(Output { stdout: text, stderr: String::new(), cut: out.truncated })
    })
}

/// Lê um trecho. Ao conferir a marca já traz o que vem depois dela: uma ida ao servidor, não duas.
fn follow_files(g: &Guard, base: &str, entries: &[Entry], label: &str, cursors: &HashMap<String, String>, last_read: Option<i64>, now: i64) -> Result<Piece, String> {
    let kept: RefCell<Option<(String, u64, Vec<u8>)>> = RefCell::new(None);
    let read = |e: &Entry, from: u64, n: u64| {
        let want = n.min(e.size.saturating_sub(from)) as usize;
        if let Some((name, at, bytes)) = kept.borrow().as_ref() {
            let skip = from.checked_sub(*at).map(|s| s as usize);
            if let Some(slice) = skip.filter(|_| *name == e.name).and_then(|s| bytes.get(s..s + want)) {
                return Ok(slice.to_vec());
            }
        }
        let path = if base.is_empty() { e.name.clone() } else { format!("{base}/{}", e.name) };
        let start = format!("+{}", from + 1);
        let max = (FILE_BYTES + 1024).min(e.size.saturating_sub(from)) as usize;
        let out = g.checked(&["tail", "-c", &start, "--", &path], Limits { timeout: Duration::from_secs(20), max_bytes: max.max(1) })?;
        let mut bytes = out.raw;
        bytes.truncate(max);
        let answer = bytes.get(..want.min(bytes.len())).unwrap_or(&[]).to_vec();
        *kept.borrow_mut() = Some((e.name.clone(), from, bytes));
        Ok(answer)
    };
    follow::files(entries, cursors, label, last_read, now, &Reader { read: &read, max_bytes: FILE_BYTES, max_files: MAX_FILES })
}

fn file(g: &Guard, source: &LogSource, label: &str, cursors: &HashMap<String, String>, last_read: Option<i64>, now: i64) -> Result<Piece, String> {
    let refused = || ts!("O arquivo aponta (por link) para fora da pasta liberada ou para um arquivo de segredo. Leitura recusada.", "The file points (through a link) to outside the allowed folder or to a secret file. Read refused.").to_string();
    let path = ssh::clean_remote_path(&source.value)?;
    let dir = servers::allowed_dir_for(&path, &g.s.log_dirs, &g.s.project_dir).ok_or(ts!("O arquivo não está mais dentro de uma pasta liberada.", "The file is no longer inside an allowed folder."))?;
    if ssh::secret_path(&path) {
        return Err(refused());
    }
    let out = g.checked(&ssh::realpath_args(&[&path, &dir])?, servers::SMALL)?;
    let mut lines = out.stdout.lines().map(str::trim);
    let (Some(real), Some(base)) = (lines.next(), lines.next()) else { return Err(refused()) };
    let (real, base) = (ssh::clean_remote_path(real)?, ssh::clean_remote_path(base)?);
    if !ssh::inside(&real, &base) || real == base || ssh::secret_path(&real) || ssh::valid_allowed_dir(&base).is_err() {
        return Err(refused());
    }
    let out = g.checked(&["stat", "-c", "%s %Y", "--", &real], servers::SMALL)?;
    let mut f = out.stdout.split_whitespace().map(str::parse::<i64>);
    let (Some(Ok(size)), Some(Ok(modified))) = (f.next(), f.next()) else {
        return Err(ts!("Resposta inesperada ao conferir o caminho do arquivo.", "Unexpected response while checking the file path.").into());
    };
    let entry = Entry { key: real.clone(), name: real, size: size.max(0) as u64, modified };
    follow_files(g, "", &[entry], label, cursors, last_read, now)
}

fn dir(g: &Guard, source: &LogSource, label: &str, cursors: &HashMap<String, String>, last_read: Option<i64>, now: i64) -> Result<Piece, String> {
    // A listagem são dois comandos: conta os dois. Ela já devolve o caminho real e pula links.
    g.ready()?;
    g.ready()?;
    let (listing, base) = logdirs::list_dir(g.ssh, &g.s.target(), &source.value, &source.pattern).map_err(|e| g.failed(e))?;
    let entries: Vec<Entry> = listing.files.iter().filter(|f| !f.compressed).map(|f| Entry { key: f.name.clone(), name: f.name.clone(), size: f.size, modified: f.modified }).collect();
    follow_files(g, &base, &entries, label, cursors, last_read, now)
}

#[cfg(all(test, unix))]
#[path = "remote_tests.rs"]
mod tests;
