//! Último uso de cada skill, só do que as IAs registram de fato:
//! - Claude Code: o contador `skillUsage` de `~/.claude.json`, por nome de skill;
//! - Codex: chamadas explícitas (`$skill`) nos arquivos de sessão, com o caminho do `SKILL.md`.
//! O Cursor e o Gemini não têm registro confirmado, e o Codex não registra quando usa por conta própria.

use super::inventory::{self, Scanned};
use super::places::{self, Env, Origin};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

const MAX_SESSIONS: usize = 1500;
const MAX_LINE: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Usage {
    pub skill: String,
    pub ai: &'static str,
    /// Segundos desde 1970.
    pub last: i64,
    pub count: u64,
}

#[derive(Deserialize)]
struct Counter {
    #[serde(rename = "usageCount", default)]
    count: u64,
    #[serde(rename = "lastUsedAt", default)]
    last: f64,
}

/// Só este campo é lido; o resto do arquivo (conta, projetos) é descartado sem guardar.
#[derive(Deserialize)]
struct ClaudeState {
    #[serde(rename = "skillUsage", default)]
    usage: HashMap<String, Counter>,
}

fn claude(home: &Path) -> HashMap<String, Counter> {
    fs::File::open(home.join(".claude.json"))
        .ok()
        .and_then(|f| serde_json::from_reader::<_, ClaudeState>(BufReader::new(f)).ok())
        .map(|s| s.usage)
        .unwrap_or_default()
}

/// Nome com que o Claude Code conta a skill.
fn claude_key(s: &Scanned) -> Option<String> {
    match (&s.root.origin, &s.root.plugin) {
        (Origin::Plugin, Some(p)) => Some(format!("{}:{}", p.name, s.folder)),
        (Origin::Synced, _) => Some(format!("anthropic-skills:{}", s.folder)),
        _ => Some(s.folder.clone()),
    }
}

type Uses = Vec<(String, i64)>;
type Cache = HashMap<PathBuf, (u64, i64, Uses)>;
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn sessions(dir: &Path, depth: usize, out: &mut Vec<(i64, u64, PathBuf)>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() && depth < 5 {
            sessions(&path, depth + 1, out);
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
            let Ok(meta) = entry.metadata() else { continue };
            let time = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
            out.push((time, meta.len(), path));
        }
    }
}

/// `2026-12-23T11:46:55.404Z` em segundos.
fn seconds(stamp: &str) -> Option<i64> {
    let n = |a: usize, b: usize| stamp.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = y2 * 365 + y2 / 4 - y2 / 100 + y2 / 400 + (m2 * 153 + 2) / 5 + d - 1 - 719_468;
    Some(days * 86_400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?)
}

/// O Codex injeta a skill chamada como `<skill>\n<name>…</name>\n<path>…</path>` numa mensagem do usuário.
fn uses_in(line: &str) -> Uses {
    if !line.contains("<skill>\\n<name>") {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_str::<Value>(line) else { return Vec::new() };
    let is = |path: &str, expected: &str| value.pointer(path).and_then(Value::as_str) == Some(expected);
    if !is("/type", "response_item") || !is("/payload/type", "message") || !is("/payload/role", "user") {
        return Vec::new();
    }
    let Some(at) = value.get("timestamp").and_then(Value::as_str).and_then(seconds) else { return Vec::new() };
    value
        .pointer("/payload/content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|part| part.get("text")?.as_str()?.strip_prefix("<skill>\n<name>"))
        .filter_map(|text| Some(text.split_once("<path>")?.1.split_once("</path>")?.0.to_string()))
        .map(|path| (path, at))
        .collect()
}

fn read_session(path: &Path) -> Uses {
    let Ok(file) = fs::File::open(path) else { return Vec::new() };
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut out = Vec::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        match std::io::Read::take(&mut reader, MAX_LINE).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return out,
            Ok(_) => out.extend(uses_in(&String::from_utf8_lossy(&line))),
        }
    }
}

fn codex(home: &Path) -> HashMap<String, (i64, u64)> {
    let mut found = Vec::new();
    sessions(&home.join(".codex").join("sessions"), 0, &mut found);
    found.sort_by(|a, b| b.cmp(a));
    found.truncate(MAX_SESSIONS);
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    let mut out: HashMap<String, (i64, u64)> = HashMap::new();
    for (time, size, path) in found {
        if cache.get(&path).is_none_or(|(s, t, _)| (*s, *t) != (size, time)) {
            let uses = read_session(&path);
            cache.insert(path.clone(), (size, time, uses));
        }
        for (skill, at) in &cache[&path].2 {
            let slot = out.entry(skill.clone()).or_default();
            slot.0 = slot.0.max(*at);
            slot.1 += 1;
        }
    }
    out
}

pub fn collect(env: &Env) -> Vec<Usage> {
    let all = inventory::scan(&places::roots(env));
    let mut out = Vec::new();
    for (h, home) in env.homes.iter().enumerate() {
        let by_name = claude(&home.dir);
        let by_path = codex(&home.dir);
        for s in all.iter().filter(|s| s.root.home == h) {
            let sees = |ai: &str| places::sees(ai, &s.root, &s.found.rel, s.found.depth);
            if sees("claude") {
                if let Some(c) = claude_key(s).and_then(|k| by_name.get(&k)).filter(|c| c.last > 0.0) {
                    out.push(Usage { skill: s.id(), ai: "claude", last: (c.last / 1000.0) as i64, count: c.count });
                }
            }
            if sees("codex") {
                let hits: Vec<&(i64, u64)> = s.codex_paths().iter().filter_map(|p| by_path.get(p)).collect();
                if let Some(last) = hits.iter().map(|h| h.0).max() {
                    out.push(Usage { skill: s.id(), ai: "codex", last, count: hits.iter().map(|h| h.1).sum() });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_chamada_explicita_do_codex() {
        let line = r#"{"timestamp":"2026-12-23T11:46:55.404Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<skill>\n<name>a-user</name>\n<path>/h/.agents/skills/a-user/SKILL.md</path>\ncorpo</skill>"}]}}"#;
        assert_eq!(uses_in(line), [("/h/.agents/skills/a-user/SKILL.md".to_string(), 1_798_026_415)]);
        // Citada numa conversa ou na resposta da IA: não é uso.
        assert!(uses_in(&line.replace("\"role\":\"user\"", "\"role\":\"assistant\"")).is_empty());
        assert!(uses_in(&line.replace("\"text\":\"<skill>", "\"text\":\"veja <skill>")).is_empty());
        assert!(uses_in("lixo <skill>\\n<name>").is_empty());
    }
}
