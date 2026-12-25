//! A conversa, lida do histórico que o próprio Claude Code grava. O app não guarda cópia.

use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Message {
    /// "person", "ai" ou "start" (a etapa começou; o texto é o complemento, se houver).
    pub role: &'static str,
    pub text: String,
}

pub fn claude_home() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".claude"))
}

/// O nome da pasta vem do caminho do projeto por uma regra do Claude Code: procurar pelo id não depende dela.
pub fn file(home: &Path, session: &str) -> Option<PathBuf> {
    let name = format!("{session}.jsonl");
    std::fs::read_dir(home.join("projects")).ok()?.flatten().map(|e| e.path().join(&name)).find(|p| p.is_file())
}

fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let from = text.find(&format!("<{name}>"))? + name.len() + 2;
    let len = text[from..].find(&format!("</{name}>"))?;
    Some(text[from..from + len].trim())
}

fn push(out: &mut Vec<Message>, role: &'static str, text: &str) {
    let text = text.trim();
    if text.is_empty() && role != "start" {
        return;
    }
    match out.last_mut() {
        // A IA fala entre um arquivo e outro: é a mesma resposta.
        Some(last) if role == "ai" && last.role == "ai" => {
            last.text.push_str("\n\n");
            last.text.push_str(text);
        }
        _ => out.push(Message { role, text: text.into() }),
    }
}

fn person(out: &mut Vec<Message>, text: &str) {
    let text = text.trim();
    if let Some(command) = tag(text, "command-name") {
        if command.trim_start_matches('/').starts_with("bc-harness:") {
            push(out, "start", tag(text, "command-args").unwrap_or(""));
        }
    } else if !text.starts_with("<local-command-") && !text.starts_with("<system-reminder>") && !text.starts_with("<task-notification>") && !text.starts_with("[Request interrupted") {
        push(out, "person", text);
    }
}

pub fn parse(raw: &str) -> Vec<Message> {
    let mut out = Vec::new();
    let mut asked = HashSet::new();
    for line in raw.lines() {
        // A última linha pode estar pela metade.
        let Ok(e) = serde_json::from_str::<Value>(line) else { continue };
        if ["isMeta", "isSidechain", "isCompactSummary", "isApiErrorMessage"].iter().any(|k| e[k] == true) || e["message"]["model"] == "<synthetic>" {
            // "<synthetic>": o Claude Code completa assim uma resposta cancelada; não é a IA falando.
            continue;
        }
        let content = &e["message"]["content"];
        let empty = vec![];
        let blocks = content.as_array().unwrap_or(&empty);
        match e["type"].as_str() {
            Some("user") => {
                if let Some(text) = content.as_str() {
                    person(&mut out, text);
                }
                for b in blocks {
                    match b["type"].as_str() {
                        Some("text") => person(&mut out, b["text"].as_str().unwrap_or("")),
                        // As perguntas em menu só existem no terminal.
                        Some("tool_result") if b["tool_use_id"].as_str().is_some_and(|id| asked.contains(id)) => push(&mut out, "person", b["content"].as_str().unwrap_or("")),
                        _ => {}
                    }
                }
            }
            Some("assistant") => {
                for b in blocks {
                    match b["type"].as_str() {
                        Some("text") => push(&mut out, "ai", b["text"].as_str().unwrap_or("")),
                        Some("tool_use") if b["name"] == "AskUserQuestion" => {
                            asked.extend(b["id"].as_str().map(str::to_string));
                            for q in b["input"]["questions"].as_array().unwrap_or(&empty) {
                                push(&mut out, "ai", q["question"].as_str().unwrap_or(""));
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// `None`: o histórico não existe (ainda não começou, ou o Claude Code já o apagou).
pub fn read(home: &Path, session: &str) -> Option<Vec<Message>> {
    std::fs::read(file(home, session)?).ok().map(|b| parse(&String::from_utf8_lossy(&b)))
}

/// A mensagem que ficou sem resposta já tinha chegado ao Claude?
pub fn received(messages: &[Message], pending: &str) -> bool {
    if pending.starts_with("/bc-harness:") {
        return messages.iter().any(|m| m.role == "start");
    }
    messages.iter().rev().find(|m| m.role != "ai").is_some_and(|m| m.text == pending.trim())
}
