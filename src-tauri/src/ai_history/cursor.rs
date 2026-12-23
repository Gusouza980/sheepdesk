//! Conversas do Cursor, lidas de `~/.cursor/projects/<pasta>/agent-transcripts/<id>/<id>.jsonl`.
//! Os transcritos não trazem tokens nem modelo, e o diretório do projeto vem codificado no nome da pasta.

use super::{home_dirs, truncate_inline, MAX_EXCERPT_MESSAGES, MAX_MESSAGE_CHARS};
use crate::ai_usage::LocalCliSession;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

fn encode(name: &str) -> String {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Desfaz `home-u-Work-meu-app` em `/home/u/Work/meu-app`, conferindo com o que existe no disco.
fn resolve_dir(base: &Path, slug: &str) -> Option<PathBuf> {
    if slug.is_empty() {
        return Some(base.to_path_buf());
    }
    for entry in fs::read_dir(base).ok()?.flatten() {
        let name = encode(&entry.file_name().to_string_lossy());
        if name.is_empty() || !entry.path().is_dir() {
            continue;
        }
        let rest = match slug.strip_prefix(name.as_str()) {
            Some("") => "",
            Some(tail) => match tail.strip_prefix('-') {
                Some(rest) => rest,
                None => continue,
            },
            None => continue,
        };
        if let Some(found) = resolve_dir(&entry.path(), rest) {
            return Some(found);
        }
    }
    None
}

fn message_text(val: &Value) -> Option<String> {
    let text = val
        .pointer("/message/content")?
        .as_array()?
        .iter()
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    let text = match text.split_once("<user_query>") {
        Some((_, rest)) => rest.split("</user_query>").next().unwrap_or(rest).to_string(),
        None => text,
    };
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn messages(path: &Path) -> Vec<(bool, String)> {
    let Ok(raw) = fs::read_to_string(path) else { return Vec::new() };
    raw.lines()
        .filter_map(|line| {
            let val: Value = serde_json::from_str(line).ok()?;
            let is_user = match val.get("role")?.as_str()? {
                "user" => true,
                "assistant" => false,
                _ => return None,
            };
            Some((is_user, message_text(&val)?))
        })
        .collect()
}

/// `(pasta do projeto no Cursor, id, arquivo)` de cada conversa principal (sem subagentes).
fn transcripts(homes: &[PathBuf]) -> Vec<(String, String, PathBuf)> {
    let mut out = Vec::new();
    for home in homes {
        let Ok(projects) = fs::read_dir(home.join(".cursor").join("projects")) else { continue };
        for project in projects.flatten() {
            let Ok(chats) = fs::read_dir(project.path().join("agent-transcripts")) else { continue };
            for chat in chats.flatten() {
                let id = chat.file_name().to_string_lossy().into_owned();
                let file = chat.path().join(format!("{id}.jsonl"));
                if file.is_file() {
                    out.push((project.file_name().to_string_lossy().into_owned(), id, file));
                }
            }
        }
    }
    out
}

fn sessions_in(homes: &[PathBuf], root: &Path, max: usize) -> Vec<LocalCliSession> {
    let mut files: Vec<(i64, String, String, PathBuf)> = transcripts(homes)
        .into_iter()
        .map(|(slug, id, path)| {
            let mtime = fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            (mtime, slug, id, path)
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.truncate(max);

    files
        .into_iter()
        .filter_map(|(updated_at, slug, id, path)| {
            let msgs = messages(&path);
            let title = truncate_inline(&msgs.iter().find(|(user, _)| *user)?.1, 160);
            let cwd = resolve_dir(root, &slug)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            Some(LocalCliSession {
                id,
                cli: "cursor".into(),
                cwd,
                title,
                model: String::new(),
                input_tokens: 0,
                output_tokens: 0,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                cost_usd: 0.0,
                messages_count: msgs.len(),
                started_at: 0,
                updated_at,
                duration_secs: 0,
                subagent: false,
                daily: Vec::new(),
            })
        })
        .collect()
}

pub(super) fn sessions(max: usize) -> Vec<LocalCliSession> {
    sessions_in(&home_dirs(), Path::new("/"), max)
}

/// O CLI só retoma conversas que ele mesmo guardou; as do editor ficam só para handoff.
pub(super) fn resumable(id: &str) -> bool {
    home_dirs().iter().any(|home| {
        fs::read_dir(home.join(".cursor").join("chats"))
            .map(|dirs| dirs.flatten().any(|d| d.path().join(id).is_dir()))
            .unwrap_or(false)
    })
}

pub(super) fn excerpts(id: &str) -> Vec<String> {
    let Some((_, _, path)) = transcripts(&home_dirs()).into_iter().find(|t| t.1 == id) else {
        return Vec::new();
    };
    let msgs = messages(&path);
    msgs[msgs.len().saturating_sub(MAX_EXCERPT_MESSAGES)..]
        .iter()
        .map(|(user, text)| {
            let label = if *user { ts!("Usuário", "User") } else { ts!("Assistente", "Assistant") };
            format!("- **{label}**: {}", truncate_inline(text, MAX_MESSAGE_CHARS))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_conversa_e_resolve_a_pasta() {
        let root = std::env::temp_dir().join(format!("sheepdesk-cursor-{}", std::process::id()));
        fs::create_dir_all(root.join("work/meu-app")).unwrap();
        let chat = root.join(".cursor/projects/work-meu-app/agent-transcripts/abc");
        fs::create_dir_all(&chat).unwrap();
        fs::write(
            chat.join("abc.jsonl"),
            concat!(
                r#"{"role":"user","message":{"content":[{"type":"text","text":"<user_query>\nArrumar o login\n</user_query>"}]}}"#,
                "\n",
                r#"{"role":"assistant","message":{"content":[{"type":"tool_use","name":"Shell","input":{}}]}}"#,
                "\n",
                r#"{"role":"assistant","message":{"content":[{"type":"text","text":"Feito"}]}}"#,
            ),
        )
        .unwrap();
        let got = sessions_in(&[root.clone()], &root, 10);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].title, "Arrumar o login");
        assert_eq!(got[0].messages_count, 2);
        assert_eq!(got[0].cwd, root.join("work").join("meu-app").to_string_lossy());
    }
}
