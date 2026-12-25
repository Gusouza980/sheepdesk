//! De onde a leitura parou: containers e journal (por horário) e arquivos (por posição).
//!
//! Reler o mesmo trecho não conta duas vezes, e o que não deu para ler vira "pelo menos". Nada aqui
//! abre processo ou arquivo: quem chama passa as funções de leitura, locais ou do servidor.

use super::parse::{self, Event, Line};
use super::time;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// Um stack trace sendo escrito agora: espera a próxima leitura para vir inteiro.
const SETTLE: i64 = 2;
const NANOS: i64 = 1_000_000_000;

#[derive(Debug, Default)]
pub struct Piece {
    pub events: Vec<Event>,
    pub cursors: Vec<(String, String)>,
    pub gone: Vec<String>,
    pub gap: bool,
}

impl Piece {
    pub fn add(&mut self, other: Piece) {
        self.events.extend(other.events);
        self.cursors.extend(other.cursors);
        self.gone.extend(other.gone);
        self.gap |= other.gap;
    }
}

// Por horário --------------------------------------------------------------------------------------

/// `same`: quantas linhas com exatamente este horário já foram contadas.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TimeCursor {
    pub at: i64,
    pub same: usize,
    /// Container parado e lido até o fim: não há mais o que ler nele.
    #[serde(default)]
    pub done: bool,
}

struct Timed {
    lines: Vec<Line>,
    cursor: TimeCursor,
    gap: bool,
    held: bool,
}

/// As linhas novas de um fluxo em ordem. `cut`: a leitura bateu no limite de linhas.
fn timed(raw: &[(i64, String)], cursor: Option<&TimeCursor>, cut: bool, now: i64) -> Timed {
    let old = cursor.cloned().unwrap_or_default();
    let mut seen = 0;
    let mut fresh = Vec::new();
    for (i, (at, _)) in raw.iter().enumerate() {
        if *at < old.at {
            continue;
        }
        if *at == old.at && seen < old.same {
            seen += 1;
            continue;
        }
        fresh.push(i);
    }
    // A última linha contada sumiu (o log girou, ou veio mais do que cabe): houve um buraco.
    let gap = cursor.is_some() && (seen < old.same || (cut && old.same == 0 && raw.first().is_some_and(|l| l.0 > old.at)));
    let mut lines: Vec<Line> = fresh.iter().map(|i| Line { at: Some(raw[*i].0 / NANOS), text: raw[*i].1.clone() }).collect();
    let mut held = false;
    if let Some(last) = fresh.last() {
        let age = now - raw[*last].0 / NANOS;
        if (0..SETTLE).contains(&age) {
            held = true;
            let keep = parse::last_block(&lines);
            lines.truncate(keep);
        }
    }
    let cursor = match lines.len().checked_sub(1) {
        // Nada contado ainda e um bloco à espera: a próxima leitura começa nele.
        None if cursor.is_none() && held => TimeCursor { at: raw[fresh[0]].0, same: 0, done: false },
        None => TimeCursor { done: false, ..old },
        Some(n) => {
            let last = fresh[n];
            let at = raw[last].0;
            TimeCursor { at, same: raw[..=last].iter().filter(|l| l.0 == at).count(), done: false }
        }
    };
    Timed { lines, cursor, gap, held }
}

/// "2026-01-10T10:00:00.123456789Z texto" -> nanossegundos e texto. Sem horário, vale o da linha de cima.
fn stamped(text: &str, partial: bool) -> Vec<(i64, String)> {
    let mut out: Vec<(i64, String)> = Vec::new();
    for line in text.lines() {
        let (head, rest) = line.split_once(' ').unwrap_or((line, ""));
        match time::leading(head, 0).filter(|s| s.0.zoned) {
            Some((s, _)) => out.push((s.secs * NANOS + i64::from(s.nanos), rest.to_string())),
            None => {
                let at = out.last().map_or(0, |l| l.0);
                out.push((at, line.to_string()));
            }
        }
    }
    if partial && !text.ends_with('\n') {
        out.pop();
    }
    out
}

pub struct Output {
    pub stdout: String,
    pub stderr: String,
    /// Bateu no teto de bytes: o fim ficou de fora.
    pub cut: bool,
}

/// Linhas pedidas de uma vez a um container.
pub const LINES: usize = 5000;
/// Na primeira leitura da fonte, só o mais recente.
const FIRST: usize = 500;

/// Os argumentos do `docker logs`. O nome já foi conferido por quem chama e vai depois do `--`.
fn docker_args(id: &str, tail: usize, since: Option<i64>) -> Vec<String> {
    let mut args: Vec<String> = ["logs", "--timestamps", "--tail"].iter().map(|s| s.to_string()).collect();
    args.push(tail.to_string());
    if let Some(at) = since {
        args.push("--since".into());
        args.push(format!("{}.{:09}", at / NANOS, at % NANOS));
    }
    args.extend(["--".into(), id.into()]);
    args
}

/// O que há de novo num container. `known`: a fonte já foi lida antes, então um container novo é
/// lido inteiro. stdout e stderr andam separados: assim um log comum não parte um stack trace.
pub fn container(id: &str, source: &str, known: bool, running: bool, cursors: &HashMap<String, String>, now: i64, run: &dyn Fn(&[&str]) -> Result<Output, String>) -> Result<Piece, String> {
    let keys = [format!("{id}:out"), format!("{id}:err")];
    let old: Vec<Option<TimeCursor>> = keys.iter().map(|k| cursors.get(k).and_then(|t| serde_json::from_str(t).ok())).collect();
    if !running && old.iter().flatten().any(|c| c.done) {
        return Ok(Piece::default());
    }
    let since = old.iter().flatten().map(|c| c.at).min().filter(|_| old.iter().all(Option::is_some));
    let tail = if since.is_some() || known { LINES } else { FIRST };
    let args = docker_args(id, tail, since);
    let out = run(&args.iter().map(String::as_str).collect::<Vec<_>>())?;
    let raw = [stamped(&out.stdout, out.cut), stamped(&out.stderr, out.cut)];
    let full = raw[0].len() + raw[1].len() >= tail;
    let mut read: Vec<Timed> = raw.iter().zip(&old).map(|(r, c)| timed(r, c.as_ref(), full, now)).collect();
    // O fluxo calado anda junto com o outro: senão cada leitura recomeçaria lá atrás.
    let last = read.iter().map(|t| t.cursor.at).max().unwrap_or(0);
    let mut piece = Piece { gap: read.iter().any(|t| t.gap) || (since.is_none() && known && full), ..Default::default() };
    let whole = !out.cut && read.iter().all(|t| !t.held);
    for (((key, t), r), c) in keys.into_iter().zip(&mut read).zip(&raw).zip(&old) {
        if (!out.cut || c.is_none()) && !t.held && t.cursor.at < last {
            t.cursor = TimeCursor { at: last, same: r.iter().filter(|l| l.0 == last).count(), done: false };
        }
        t.cursor.done = !running && whole;
        piece.events.extend(parse::events(&t.lines, source));
        piece.cursors.push((key, serde_json::to_string(&t.cursor).unwrap_or_default()));
    }
    Ok(piece)
}

/// O journal (`--output=short-iso`): horário em segundos, máquina, processo e a mensagem.
pub fn journal(source: &str, cursors: &HashMap<String, String>, now: i64, run: &dyn Fn(usize, Option<i64>) -> Result<Output, String>) -> Result<Piece, String> {
    let old: Option<TimeCursor> = cursors.get("unit").and_then(|t| serde_json::from_str(t).ok());
    let tail = if old.is_some() { LINES } else { FIRST };
    let out = run(tail, old.as_ref().map(|c| c.at / NANOS))?;
    let raw: Vec<(i64, String)> = stamped(&out.stdout, out.cut)
        .into_iter()
        .map(|(at, l)| {
            // "maquina processo[12]: mensagem"
            let body = l.split_once(": ").filter(|(h, _)| h.split(' ').count() == 2 && !l.starts_with([' ', '\t'])).map(|x| x.1.to_string());
            (at, body.unwrap_or(l))
        })
        .collect();
    let t = timed(&raw, old.as_ref(), raw.len() >= tail, now);
    Ok(Piece {
        events: parse::events(&t.lines, source),
        cursors: vec![("unit".into(), serde_json::to_string(&t.cursor).unwrap_or_default())],
        gap: t.gap,
        ..Default::default()
    })
}

// Por posição --------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Identidade do arquivo: aqui, o número dele no disco; no servidor, o nome.
    pub key: String,
    pub name: String,
    pub size: u64,
    pub modified: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileCursor {
    pub name: String,
    pub offset: u64,
    /// Resumo dos bytes logo antes de `offset`: diz se o arquivo ainda é o mesmo.
    pub mark: String,
    pub size: u64,
    pub modified: i64,
}

const MARK: u64 = 256;
/// Quantos arquivos a primeira leitura abre. Os outros já contam como lidos.
const BASELINE: usize = 3;

pub struct Reader<'a> {
    /// (arquivo, posição, quantos bytes).
    pub read: &'a dyn Fn(&Entry, u64, u64) -> Result<Vec<u8>, String>,
    pub max_bytes: u64,
    /// Arquivos abertos por leitura.
    pub max_files: usize,
}

fn mark(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// `laravel.log.1`, `app.log.12`: cópias antigas que a rotação renomeia.
fn rotated(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, n)| stem.contains(".log") && !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()))
}

enum Start {
    At(u64),
    /// Outro conteúdo no lugar do que tinha sido lido.
    Broken,
}

impl Reader<'_> {
    fn matches(&self, e: &Entry, c: &FileCursor) -> Result<bool, String> {
        if e.size < c.offset {
            return Ok(false);
        }
        let n = c.offset.min(MARK);
        Ok(n == 0 || mark(&(self.read)(e, c.offset - n, n)?) == c.mark)
    }

    /// Lê de `from` até o fim (ou só o fim, se for demais) e devolve as linhas inteiras.
    fn take(&self, e: &Entry, from: u64, before: Option<&FileCursor>, source: &str, now: i64) -> Result<(Vec<Event>, FileCursor, bool), String> {
        let mut gap = false;
        let mut from = from;
        if e.size.saturating_sub(from) > self.max_bytes {
            from = e.size - self.max_bytes;
            gap = true;
        }
        let skip_first = gap;
        let lead = from.min(MARK);
        let bytes = (self.read)(e, from - lead, lead + self.max_bytes)?;
        let end_at = |offset: u64, bytes: &[u8]| {
            let n = (offset - (from - lead)) as usize;
            let n = n.min(bytes.len());
            FileCursor { name: e.name.clone(), offset, mark: mark(&bytes[n.saturating_sub(MARK as usize)..n]), size: e.size, modified: e.modified }
        };
        let body = bytes.get(lead as usize..).unwrap_or(&[]);
        if body.contains(&0) {
            // Não é texto: deixa para trás sem tentar entender.
            return Ok((Vec::new(), end_at(from + body.len() as u64, &bytes), false));
        }
        let mut start = 0;
        if skip_first {
            start = body.iter().position(|b| *b == b'\n').map_or(body.len(), |p| p + 1);
        }
        // A última linha pode estar pela metade; parada há um minuto, vale como está.
        let quiet = now - e.modified >= 60 || body.len() as u64 >= self.max_bytes;
        let stop = match body.iter().rposition(|b| *b == b'\n') {
            _ if quiet && !body.ends_with(b"\n") => body.len(),
            Some(p) => p + 1,
            None => start,
        };
        let mut lines: Vec<Line> = Vec::new();
        let mut ends: Vec<usize> = Vec::new();
        let mut at = start;
        for l in body.get(start..stop).unwrap_or(&[]).split_inclusive(|b| *b == b'\n') {
            at += l.len();
            ends.push(at);
            lines.push(Line { at: None, text: String::from_utf8_lossy(l).trim_end_matches(['\n', '\r']).to_string() });
        }
        let mut done = stop.max(start);
        if (0..SETTLE).contains(&(now - e.modified)) && !lines.is_empty() {
            let keep = parse::last_block(&lines);
            lines.truncate(keep);
            done = keep.checked_sub(1).map_or(start, |k| ends[k]);
        }
        date(&mut lines, e.modified, before.map(|c| c.modified), now);
        Ok((parse::events(&lines, source), end_at(from + done as u64, &bytes), gap))
    }
}

/// Dá horário às linhas. Sem fuso escrito, usa a data do arquivo: a última linha foi escrita nela.
fn date(lines: &mut [Line], modified: i64, floor: Option<i64>, now: i64) {
    let stamps: Vec<Option<time::Stamp>> = lines.iter().map(|l| time::leading(l.text.trim_start(), now).map(|x| x.0).filter(|s| s.secs > 0)).collect();
    let shift = stamps.iter().rev().flatten().find(|s| !s.zoned).map_or(0, |s| {
        let diff = modified - s.secs;
        if diff.abs() <= 15 * 3600 { (diff as f64 / 1800.0).round() as i64 * 1800 } else { 0 }
    });
    let mut last = None;
    for (l, s) in lines.iter_mut().zip(stamps) {
        if let Some(s) = s {
            last = Some(if s.zoned { s.secs } else { s.secs + shift });
        }
        // O que foi escrito depois da última leitura não pode ser de antes dela.
        l.at = Some(last.unwrap_or(modified).max(floor.map_or(0, |f| f - 5)).min(now));
    }
}

/// O que há de novo nos arquivos de uma fonte. `last_read`: quando a fonte foi lida; `None`: nunca.
pub fn files(entries: &[Entry], cursors: &HashMap<String, String>, source: &str, last_read: Option<i64>, now: i64, r: &Reader) -> Result<Piece, String> {
    let old: HashMap<&str, FileCursor> = cursors.iter().filter_map(|(k, t)| Some((k.as_str(), serde_json::from_str(t).ok()?))).collect();
    let first = last_read.is_none() && old.is_empty();
    let mut piece = Piece::default();
    let put = |piece: &mut Piece, key: &str, c: &FileCursor| piece.cursors.push((key.to_string(), serde_json::to_string(c).unwrap_or_default()));

    // Lido há mais tempo primeiro: com arquivos demais, todos têm a sua vez.
    let mut changed: Vec<(&Entry, Option<&FileCursor>)> = entries.iter().map(|e| (e, old.get(e.key.as_str()))).filter(|(e, c)| c.is_none_or(|c| c.size != e.size || c.modified != e.modified || c.offset < e.size)).collect();
    changed.sort_by_key(|(e, c)| (c.is_none(), c.map_or(0, |c| c.modified), std::cmp::Reverse(e.modified)));
    if first {
        // `changed` está do mais novo para o mais velho.
        for (i, (e, _)) in changed.iter().enumerate() {
            let c = if i < BASELINE {
                // O começo cortado não é buraco: antes de vigiar não se contava nada.
                let (events, c, _) = r.take(e, 0, None, source, now)?;
                piece.events.extend(events);
                c
            } else {
                FileCursor { name: e.name.clone(), offset: e.size, mark: String::new(), size: e.size, modified: e.modified }
            };
            put(&mut piece, &e.key, &c);
        }
        return Ok(piece);
    }

    let mut starts: Vec<(&Entry, Option<&FileCursor>, Start)> = Vec::new();
    for (e, c) in changed.into_iter().take(r.max_files) {
        let start = match c {
            // Registrado sem ter sido aberto: não há marca a conferir.
            Some(c) if c.mark.is_empty() && e.size >= c.offset => Start::At(c.offset),
            Some(c) if r.matches(e, c)? => Start::At(c.offset),
            _ => Start::Broken,
        };
        starts.push((e, c, start));
    }
    // Rotação: o conteúdo já lido agora está em outro arquivo, que continua de onde parou.
    let missing = |k: &str| !entries.iter().any(|e| e.key == k);
    let moved: Vec<(&str, &FileCursor)> = old
        .iter()
        .filter(|(k, c)| c.offset > 0 && !c.mark.is_empty() && (missing(k) || starts.iter().any(|(e, _, s)| e.key == **k && matches!(s, Start::Broken))))
        .map(|(k, c)| (*k, c))
        .collect();
    let mut adopted: HashSet<&str> = HashSet::new();
    let mut checks = 0;
    let mut plans: Vec<(&Entry, Option<&FileCursor>, Option<u64>)> = Vec::new();
    for (e, c, start) in starts {
        let from = match start {
            Start::At(n) => Some(n),
            Start::Broken => {
                let mut from = None;
                for (k, m) in &moved {
                    if *k != e.key && e.size >= m.offset && !adopted.contains(k) && checks < 6 {
                        checks += 1;
                        if r.matches(e, m)? {
                            adopted.insert(k);
                            from = Some(m.offset);
                            break;
                        }
                    }
                }
                from
            }
        };
        plans.push((e, c, from));
    }
    for (e, c, from) in plans {
        let stale = rotated(&e.name) || (c.is_none() && last_read.is_some_and(|t| e.modified < t - 5));
        let (from, lost) = match from {
            Some(n) => (n, false),
            // Uma cópia antiga que apareceu agora: o que ela tem já passou.
            None if stale => {
                put(&mut piece, &e.key, &FileCursor { name: e.name.clone(), offset: e.size, mark: String::new(), size: e.size, modified: e.modified });
                continue;
            }
            // Conteúdo novo no lugar do antigo: o fim do antigo só foi lido se outro arquivo o herdou.
            None => (0, c.is_some_and(|c| c.offset > 0) && !adopted.contains(e.key.as_str())),
        };
        let (events, c, gap) = r.take(e, from, c, source, now)?;
        piece.events.extend(events);
        piece.gap |= gap || lost;
        put(&mut piece, &e.key, &c);
    }
    piece.gone = old.keys().filter(|k| missing(k)).map(|k| k.to_string()).collect();
    Ok(piece)
}

#[cfg(test)]
#[path = "follow_tests.rs"]
mod tests;
