//! Leitura do `SKILL.md`: frontmatter YAML e corpo. O arquivo vem de terceiros, então o YAML é lido
//! por eventos (sem expandir âncoras) e nada dele é executado.

use serde::Serialize;
use yaml_rust2::parser::{Event, Parser};

pub const MAX_NAME: usize = 64;
pub const MAX_DESCRIPTION: usize = 1024;
/// A partir daqui o Claude Code corta a descrição na lista de skills.
pub const CLAUDE_LISTING_CAP: usize = 1536;
const MAX_FRONTMATTER: usize = 64 * 1024;
const MAX_DEPTH: usize = 40;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parsed {
    pub name: Option<String>,
    pub description: Option<String>,
    pub when_to_use: Option<String>,
    /// `disable-model-invocation: true`: só entra quando a pessoa chama.
    pub manual_only: bool,
    pub has_hooks: bool,
    pub body: String,
    /// Motivo de o frontmatter não valer.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Problem {
    /// `error` ou `warn`.
    pub level: &'static str,
    pub text: String,
}

pub fn error(text: impl Into<String>) -> Problem {
    Problem { level: "error", text: text.into() }
}

pub fn warn(text: impl Into<String>) -> Problem {
    Problem { level: "warn", text: text.into() }
}

/// Separa o frontmatter do corpo. `None` quando a primeira linha não é `---` ou o bloco não fecha.
fn split(text: &str) -> Option<(&str, &str)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let first_end = text.find('\n')?;
    if text[..first_end].trim_end() != "---" {
        return None;
    }
    let start = first_end + 1;
    let mut at = start;
    for line in text[start..].split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Some((&text[start..at], &text[at + line.len()..]));
        }
        at += line.len();
    }
    None
}

/// Chaves do primeiro nível com valor simples; listas e mapas só contam como presentes.
fn top_level(yaml: &str) -> Result<Vec<(String, Option<String>)>, String> {
    let mut parser = Parser::new_from_str(yaml);
    let mut depth = 0usize;
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    let mut key: Option<String> = None;
    loop {
        let (event, mark) = parser.next_token().map_err(|e| tr!("YAML inválido: {e}", "Invalid YAML: {e}"))?;
        match event {
            Event::StreamEnd | Event::DocumentEnd => break,
            Event::MappingStart(..) | Event::SequenceStart(..) => {
                if depth == 0 && matches!(event, Event::SequenceStart(..)) {
                    return Err(ts!("o frontmatter precisa ser uma lista de campos (`nome: valor`)", "the frontmatter must be a list of fields (`name: value`)").into());
                }
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(ts!("YAML aninhado demais", "YAML nested too deeply").into());
                }
            }
            Event::MappingEnd | Event::SequenceEnd => {
                depth = depth.saturating_sub(1);
                if depth == 1 {
                    if let Some(k) = key.take() {
                        out.push((k, None));
                    }
                }
            }
            Event::Scalar(value, ..) => match depth {
                0 if value.is_empty() || value == "~" => {}
                0 => return Err(ts!("o frontmatter precisa ser uma lista de campos (`nome: valor`)", "the frontmatter must be a list of fields (`name: value`)").into()),
                1 => match key.take() {
                    None => {
                        if out.iter().any(|(k, _)| *k == value) {
                            return Err(tr!("campo `{value}` repetido (linha {})", "field `{value}` repeated (line {})", mark.line() + 1));
                        }
                        key = Some(value);
                    }
                    Some(k) => out.push((k, Some(value))),
                },
                _ => {}
            },
            Event::Alias(_) if depth == 1 => {
                if let Some(k) = key.take() {
                    out.push((k, None));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

fn truthy(value: &str) -> bool {
    matches!(value.to_ascii_lowercase().as_str(), "true" | "yes" | "on" | "1")
}

/// `policy.allow_implicit_invocation: false` do `agents/openai.yaml`: o Codex tira a skill da lista
/// inicial e ela só entra quando a pessoa chama.
pub fn codex_manual(yaml: &str) -> bool {
    let mut parser = Parser::new_from_str(yaml);
    let mut depth = 0usize;
    let mut section = String::new();
    let mut key: Option<String> = None;
    if yaml.len() > MAX_FRONTMATTER {
        return false;
    }
    while let Ok((event, _)) = parser.next_token() {
        match event {
            Event::StreamEnd | Event::DocumentEnd => break,
            Event::MappingStart(..) | Event::SequenceStart(..) => {
                if depth == 1 {
                    section = key.take().unwrap_or_default();
                }
                depth += 1;
                key = None;
                if depth > MAX_DEPTH {
                    break;
                }
            }
            Event::MappingEnd | Event::SequenceEnd => {
                depth = depth.saturating_sub(1);
                key = None;
            }
            Event::Scalar(value, ..) if depth == 1 || depth == 2 => match key.take() {
                None => key = Some(value),
                Some(k) => {
                    if depth == 2 && section == "policy" && k == "allow_implicit_invocation" {
                        return value.eq_ignore_ascii_case("false");
                    }
                }
            },
            _ => {}
        }
    }
    false
}

pub fn parse(text: &str) -> Parsed {
    let Some((yaml, body)) = split(text) else {
        return Parsed {
            body: text.to_string(),
            error: Some(ts!("Sem frontmatter: o arquivo precisa começar com um bloco entre `---`.", "No frontmatter: the file must start with a block between `---` lines.").into()),
            ..Default::default()
        };
    };
    let mut parsed = Parsed { body: body.to_string(), ..Default::default() };
    if yaml.len() > MAX_FRONTMATTER {
        parsed.error = Some(ts!("Frontmatter grande demais.", "Frontmatter too large.").into());
        return parsed;
    }
    match top_level(yaml) {
        Ok(fields) => {
            let filled = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            for (key, value) in fields {
                match key.as_str() {
                    "name" => parsed.name = filled(value),
                    "description" => parsed.description = filled(value),
                    "when_to_use" => parsed.when_to_use = filled(value),
                    "disable-model-invocation" => parsed.manual_only = value.is_some_and(|v| truthy(&v)),
                    "hooks" => parsed.has_hooks = true,
                    _ => {}
                }
            }
        }
        Err(e) => parsed.error = Some(tr!("Frontmatter inválido: {e}.", "Invalid frontmatter: {e}.")),
    }
    parsed
}

/// O corpo pede ao Claude Code para rodar comandos ao carregar a skill (`` !`comando` `` ou bloco ` ```! `).
pub fn runs_commands(body: &str) -> bool {
    body.contains("!`") || body.lines().any(|l| l.trim_start().starts_with("```!"))
}

/// Nome aceito pelo padrão aberto e que também serve de nome de pasta no Windows.
pub fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err(ts!("Informe o nome da skill.", "Enter the skill name.").into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(tr!("O nome passa de {MAX_NAME} caracteres.", "The name is longer than {MAX_NAME} characters."));
    }
    let valid = name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--");
    if !valid {
        return Err(ts!("Use só letras minúsculas sem acento, números e hífens simples (ex.: revisar-pr).", "Use only unaccented lowercase letters, numbers and single hyphens (e.g. review-pr).").into());
    }
    let device = matches!(name, "con" | "prn" | "aux" | "nul")
        || (name.len() == 4 && (name.starts_with("com") || name.starts_with("lpt")) && name.as_bytes()[3].is_ascii_digit());
    if device || name == "synced" || name.starts_with("anthropic-skills") {
        return Err(tr!("O nome `{name}` é reservado.", "The name `{name}` is reserved."));
    }
    Ok(())
}

/// Problemas do conteúdo, para a lista e para o editor. Os de nível `error` impedem salvar.
pub fn check(parsed: &Parsed, folder: &str) -> Vec<Problem> {
    let mut out = Vec::new();
    if let Some(e) = &parsed.error {
        out.push(error(e.clone()));
        return out;
    }
    match &parsed.name {
        None => out.push(warn(ts!("Falta o campo `name`: o Claude Code usa o nome da pasta, mas o padrão exige o campo.", "The `name` field is missing: Claude Code uses the folder name, but the standard requires the field."))),
        Some(name) => {
            if let Err(e) = check_name(name) {
                out.push(warn(tr!("Nome fora do padrão: {e}", "Nonstandard name: {e}")));
            } else if name != folder {
                out.push(warn(tr!("O nome `{name}` é diferente da pasta `{folder}`; o padrão pede que sejam iguais.", "The name `{name}` differs from the folder `{folder}`; the standard asks for them to match.")));
            }
        }
    }
    match &parsed.description {
        None => out.push(error(ts!("Falta o campo `description`: sem ela o Codex ignora a skill e as outras IAs não sabem quando usar.", "The `description` field is missing: without it Codex ignores the skill and the other AIs do not know when to use it."))),
        Some(d) => {
            let size = d.chars().count();
            if size > MAX_DESCRIPTION {
                out.push(warn(tr!("Descrição longa: {size} caracteres (o padrão é até {MAX_DESCRIPTION}).", "Long description: {size} characters (the standard allows up to {MAX_DESCRIPTION}).")));
            }
        }
    }
    if parsed.body.trim().is_empty() {
        out.push(warn(ts!("A skill não tem instruções depois do frontmatter.", "The skill has no instructions after the frontmatter.")));
    }
    if runs_commands(&parsed.body) {
        out.push(warn(ts!("Tem comandos `!` que o Claude Code executa ao carregar a skill.", "It has `!` commands that Claude Code runs when loading the skill.")));
    }
    if parsed.has_hooks {
        out.push(warn(ts!("Declara hooks: o Claude Code pode rodar comandos enquanto a skill está ativa.", "It declares hooks: Claude Code may run commands while the skill is active.")));
    }
    out
}

/// Monta o `SKILL.md` de uma skill nova. A descrição vai entre aspas para qualquer texto valer como YAML.
pub fn compose(name: &str, description: &str, body: &str) -> String {
    let line = description.split_whitespace().collect::<Vec<_>>().join(" ");
    let quoted = serde_json::to_string(&line).unwrap_or_default();
    format!("---\nname: {name}\ndescription: {quoted}\n---\n\n{}\n", body.replace("\r\n", "\n").trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_campos_simples_dobrados_e_com_crlf() {
        let p = parse("---\r\nname: revisar\r\ndescription: >-\r\n  linha um\r\n  linha dois\r\nmetadata:\r\n  name: outro\r\n  tags: [a, b]\r\ndisable-model-invocation: yes\r\n---\r\ncorpo\r\n");
        assert_eq!(p.error, None);
        assert_eq!(p.name.as_deref(), Some("revisar"));
        assert_eq!(p.description.as_deref(), Some("linha um linha dois"));
        assert!(p.manual_only);
        assert_eq!(p.body, "corpo\r\n");
    }

    #[test]
    fn aponta_frontmatter_ausente_quebrado_e_repetido() {
        assert!(parse("# só markdown\n").error.is_some());
        assert!(parse("---\nname: x\n").error.is_some());
        assert!(parse("---\nname: x\ndescription: a: b: c\n---\n").error.is_some());
        assert!(parse("---\nname: x\nname: y\n---\n").error.unwrap().contains("repetido"));
        assert!(parse("---\n- a\n- b\n---\n").error.is_some());
        assert!(parse(&format!("---\nname: {}\n---\n", "[".repeat(5000))).error.is_some());
        // Bomba de âncoras: lida por eventos, não expande.
        assert_eq!(parse("---\na: &a [x, x]\nb: &b [*a, *a]\nc: [*b, *b]\nname: ok\ndescription: d\n---\n").name.as_deref(), Some("ok"));
    }

    #[test]
    fn le_politica_do_codex() {
        assert!(codex_manual("interface:\n  display_name: X\n  tags: [a, b]\npolicy:\n  allow_implicit_invocation: false\n"));
        assert!(!codex_manual("policy:\n  allow_implicit_invocation: true\n"));
        assert!(!codex_manual("outra:\n  allow_implicit_invocation: false\n"));
        assert!(!codex_manual("[[["));
    }

    #[test]
    fn valida_nome_e_descricao() {
        for bad in ["", "Maiuscula", "-x", "x-", "a--b", "a/b", "..", "nul", "com1", "synced", "anthropic-skills", "ação"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        assert!(check_name("revisar-pr-2").is_ok());
        let levels = |text: &str, folder: &str| check(&parse(text), folder).into_iter().map(|p| p.level).collect::<Vec<_>>();
        assert_eq!(levels("---\nname: a\ndescription: d\n---\ncorpo", "a"), Vec::<&str>::new());
        assert_eq!(levels("---\nname: a\n---\ncorpo", "a"), ["error"]);
        assert_eq!(levels("---\nname: a\ndescription: d\n---\n!`rm x`", "b"), ["warn", "warn"]);
    }

    #[test]
    fn texto_novo_sempre_volta_igual() {
        let text = compose("a", "usa \"aspas\": # e\n quebra", "faça\r\nisso");
        let p = parse(&text);
        assert_eq!(p.error, None);
        assert_eq!(p.description.as_deref(), Some("usa \"aspas\": # e quebra"));
        assert_eq!(p.body.trim(), "faça\nisso");
    }
}
