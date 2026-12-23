//! Edição dos arquivos de configuração das IAs. O texto é alterado só no ponto necessário: ordem,
//! espaços, comentários e tudo que o app não conhece continuam como estavam. Se o resultado não
//! for exatamente o esperado, nada é gravado.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use toml_edit::{ArrayOfTables, DocumentMut, InlineTable, Item, Table};

/// Revisão de um arquivo que ainda não existe.
pub const MISSING: &str = "ausente";
const MAX_CONFIG: u64 = 8 * 1024 * 1024;
const KEEP_BACKUPS: usize = 20;
static SEQ: AtomicU64 = AtomicU64::new(1);

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn revision(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes)[..16])
}

/// Sufixo único para arquivos e pastas temporários e para itens guardados.
pub fn unique() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{nanos}-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed))
}

/// Texto e revisão atuais. `None` quando o arquivo não existe.
pub fn read_text(path: &Path) -> Result<Option<(String, String)>, String> {
    let shown = path.display();
    match fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Um link quebrado não é "arquivo ausente": gravar criaria o destino dele.
            return match fs::symlink_metadata(path) {
                Ok(_) => Err(tr!("{shown} é um link quebrado.", "{shown} is a broken link.")),
                Err(_) => Ok(None),
            };
        }
        Err(e) => return Err(tr!("Não foi possível ler {shown}: {e}", "Could not read {shown}: {e}")),
        Ok(m) if !m.is_file() => return Err(tr!("{shown} não é um arquivo comum.", "{shown} is not a regular file.")),
        Ok(m) if m.len() > MAX_CONFIG => return Err(tr!("{shown} é grande demais.", "{shown} is too large.")),
        Ok(_) => {}
    }
    let bytes = fs::read(path).map_err(|e| tr!("Não foi possível ler {shown}: {e}", "Could not read {shown}: {e}"))?;
    let rev = revision(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| tr!("{shown} não está em UTF-8.", "{shown} is not UTF-8."))?;
    Ok(Some((text, rev)))
}

fn current_revision(path: &Path) -> Result<String, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(revision(&bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(MISSING.into()),
        Err(e) => Err(tr!("Não foi possível ler {}: {e}", "Could not read {}: {e}", path.display())),
    }
}

fn changed(path: &Path) -> String {
    tr!("{} mudou desde a última leitura. Atualize a lista e tente de novo; nada foi gravado.", "{} changed since the last read. Refresh the list and try again; nothing was saved.", path.display())
}

#[cfg(unix)]
pub fn private(path: &Path, dir: bool) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(if dir { 0o700 } else { 0o600 }));
}

#[cfg(not(unix))]
pub fn private(_: &Path, _: bool) {}

/// Guarda uma cópia do arquivo antes de alterar, só para o usuário ler, mantendo as mais novas.
fn backup(path: &Path, dir: &Path) -> Result<PathBuf, String> {
    let fail = |e: std::io::Error| tr!("Não foi possível guardar a cópia de segurança; nada foi gravado: {e}", "Could not keep the backup copy; nothing was saved: {e}");
    fs::create_dir_all(dir).map_err(fail)?;
    private(dir, true);
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // O caminho entra no nome para arquivos iguais de pastas diferentes não dividirem o limite.
    let prefix = format!("{}-{name}.", &revision(path.to_string_lossy().as_bytes())[..10]);
    let dest = dir.join(format!("{prefix}{}.bak", unique()));
    fs::copy(path, &dest).map_err(fail)?;
    private(&dest, false);
    let mut old: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(fail)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&prefix)))
        .collect();
    old.sort();
    let extra = old.len().saturating_sub(KEEP_BACKUPS);
    for path in &old[..extra] {
        let _ = fs::remove_file(path);
    }
    Ok(dest)
}

/// Troca o conteúdo de uma vez: cópia de segurança, arquivo temporário ao lado e `rename`.
/// Recusa se o arquivo já não estiver na revisão `expected`.
pub fn replace(path: &Path, text: &str, expected: &str, backups: &Path) -> Result<Option<PathBuf>, String> {
    let fail = |e: std::io::Error| tr!("Não foi possível gravar {}: {e}", "Could not save {}: {e}", path.display());
    if current_revision(path)? != expected {
        return Err(changed(path));
    }
    // Um arquivo de configuração pode ser um link (dotfiles): grava no destino, sem trocar o link.
    let target = if expected == MISSING { path.to_path_buf() } else { fs::canonicalize(path).map_err(fail)? };
    let saved = if expected == MISSING { None } else { Some(backup(&target, backups)?) };
    let parent = target.parent().ok_or(ts!("Caminho inválido.", "Invalid path."))?;
    fs::create_dir_all(parent).map_err(fail)?;
    let temp = parent.join(format!(".sheepdesk-{}.tmp", unique()));
    let result = (|| {
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temp).map_err(fail)?;
        private(&temp, false);
        file.write_all(text.as_bytes()).map_err(fail)?;
        file.sync_all().map_err(fail)?;
        drop(file);
        if expected != MISSING {
            let mode = fs::metadata(&target).map_err(fail)?.permissions();
            fs::set_permissions(&temp, mode).map_err(fail)?;
        }
        // Segunda conferência, colada na troca: a IA pode estar aberta e gravar o mesmo arquivo.
        if current_revision(path)? != expected {
            return Err(changed(path));
        }
        fs::rename(&temp, &target).map_err(fail)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map(|_| saved)
}

// ---------------------------------------------------------------- JSON (Claude Code e Gemini)

struct Member {
    key: String,
    start: usize,
    value: (usize, usize),
}

fn skip_space(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn skip_string(b: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

fn skip_value(b: &[u8], start: usize) -> usize {
    match b.get(start) {
        Some(b'"') => skip_string(b, start),
        Some(b'{' | b'[') => {
            let mut depth = 0usize;
            let mut i = start;
            while i < b.len() {
                match b[i] {
                    b'"' => {
                        i = skip_string(b, i);
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return i + 1;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            b.len()
        }
        _ => {
            let mut i = start;
            while i < b.len() && !matches!(b[i], b',' | b'}' | b']') && !b[i].is_ascii_whitespace() {
                i += 1;
            }
            i
        }
    }
}

/// Campos do objeto que abre em `open`, com as posições no texto. O texto já passou pelo `serde_json`.
fn members(text: &str, open: usize) -> Result<(Vec<Member>, usize), String> {
    const BAD: crate::i18n::Msg = msg!("Formato de JSON inesperado; nada foi gravado.", "Unexpected JSON format; nothing was saved.");
    let b = text.as_bytes();
    let mut out: Vec<Member> = Vec::new();
    let mut i = skip_space(b, open + 1);
    loop {
        match b.get(i) {
            Some(b'}') => return Ok((out, i)),
            Some(b',') => i = skip_space(b, i + 1),
            Some(b'"') => {
                let end = skip_string(b, i);
                let key: String = serde_json::from_str(text.get(i..end).ok_or(BAD)?).map_err(|_| BAD)?;
                let colon = skip_space(b, end);
                if b.get(colon) != Some(&b':') {
                    return Err(BAD.into());
                }
                let from = skip_space(b, colon + 1);
                let to = skip_value(b, from);
                if out.iter().any(|m| m.key == key) {
                    return Err(tr!("O campo `{key}` aparece duas vezes no arquivo; corrija antes. Nada foi gravado.", "The field `{key}` appears twice in the file; fix it first. Nothing was saved."));
                }
                out.push(Member { key, start: i, value: (from, to) });
                i = skip_space(b, to);
            }
            _ => return Err(BAD.into()),
        }
    }
}

fn space_before(text: &str, at: usize) -> &str {
    let head = &text[..at];
    &head[head.trim_end_matches([' ', '\t', '\r', '\n']).len()..]
}

/// Insere `"key": value` no fim do objeto que abre em `open`, imitando o recuo que já existe.
fn insert_member(text: &str, open: usize, key: &str, value: &str) -> Result<String, String> {
    let (list, close) = members(text, open)?;
    let quoted = serde_json::to_string(key).map_err(|e| e.to_string())?;
    let mut out = text.to_string();
    if let Some(last) = list.last() {
        let gap = space_before(text, last.start);
        out.insert_str(last.value.1, &format!(",{gap}{quoted}: {value}"));
    } else {
        let line_start = text[..open].rfind('\n').map_or(0, |i| i + 1);
        let indent: String = text[line_start..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
        out.replace_range(open + 1..close, &format!("{nl}{indent}  {quoted}: {value}{nl}{indent}"));
    }
    Ok(out)
}

fn remove_member(text: &str, open: usize, key: &str) -> Result<String, String> {
    let (list, close) = members(text, open)?;
    let Some(at) = list.iter().position(|m| m.key == key) else { return Ok(text.to_string()) };
    let mut out = text.to_string();
    if list.len() == 1 {
        out.replace_range(open + 1..close, "");
    } else if at + 1 == list.len() {
        out.replace_range(list[at - 1].value.1..list[at].value.1, "");
    } else {
        out.replace_range(list[at].start..list[at + 1].start, "");
    }
    Ok(out)
}

pub fn parse_json(text: &str) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    let value: Value = serde_json::from_str(text).map_err(|e| tr!("não é um JSON válido ({e})", "is not valid JSON ({e})"))?;
    if value.is_object() { Ok(value) } else { Err(ts!("não é um objeto JSON", "is not a JSON object").into()) }
}

/// Define ou remove `skillOverrides[skill]` no texto de um `settings.json` do Claude Code.
pub fn set_override(text: &str, skill: &str, state: Option<&str>) -> Result<String, String> {
    const FIELD: &str = "skillOverrides";
    let before = parse_json(text).map_err(|e| tr!("O arquivo {e}. Corrija antes; nada foi gravado.", "The file {e}. Fix it first; nothing was saved."))?;
    let mut expected = before.clone();
    let root = expected.as_object_mut().ok_or(ts!("O arquivo não é um objeto JSON.", "The file is not a JSON object."))?;
    match (root.get_mut(FIELD), state) {
        (Some(Value::Object(map)), Some(s)) => {
            map.insert(skill.into(), s.into());
        }
        (Some(Value::Object(map)), None) => {
            if map.remove(skill).is_none() {
                return Ok(text.to_string());
            }
            if map.is_empty() {
                root.remove(FIELD);
            }
        }
        (Some(_), _) => return Err(ts!("`skillOverrides` não é um objeto neste arquivo; nada foi gravado.", "`skillOverrides` is not an object in this file; nothing was saved.").into()),
        (None, Some(s)) => {
            root.insert(FIELD.into(), serde_json::json!({ skill: s }));
        }
        (None, None) => return Ok(text.to_string()),
    }

    let base = if text.trim().is_empty() { "{}\n" } else { text };
    let open = base.find('{').ok_or(ts!("Formato de JSON inesperado.", "Unexpected JSON format."))?;
    let (top, _) = members(base, open)?;
    let field = top.iter().find(|m| m.key == FIELD);
    let out = match (field, state) {
        (Some(m), Some(s)) => {
            let value = serde_json::to_string(s).map_err(|e| e.to_string())?;
            let (inner, _) = members(base, m.value.0)?;
            match inner.iter().find(|i| i.key == skill) {
                Some(found) => {
                    let mut out = base.to_string();
                    out.replace_range(found.value.0..found.value.1, &value);
                    out
                }
                None => insert_member(base, m.value.0, skill, &value)?,
            }
        }
        (Some(m), None) => {
            if members(base, m.value.0)?.0.len() == 1 {
                remove_member(base, open, FIELD)?
            } else {
                remove_member(base, m.value.0, skill)?
            }
        }
        (None, Some(s)) => {
            // Entra vazio e é preenchido em seguida, para o recuo de dentro acompanhar o de fora.
            let with_field = insert_member(base, open, FIELD, "{}")?;
            let (top, _) = members(&with_field, open)?;
            let at = top.iter().find(|m| m.key == FIELD).ok_or(ts!("Falha ao editar o JSON.", "Failed to edit the JSON."))?.value.0;
            insert_member(&with_field, at, skill, &serde_json::to_string(s).map_err(|e| e.to_string())?)?
        }
        (None, None) => base.to_string(),
    };
    match serde_json::from_str::<Value>(&out) {
        Ok(after) if after == expected => Ok(out),
        _ => Err(ts!("A alteração não saiu como esperado; nada foi gravado.", "The change did not come out as expected; nothing was saved.").into()),
    }
}

// ---------------------------------------------------------------- TOML (Codex)

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub path: Option<String>,
    pub name: Option<String>,
    pub enabled: bool,
}

pub fn parse_toml(text: &str) -> Result<DocumentMut, String> {
    text.parse::<DocumentMut>()
        .map_err(|e| tr!("não é um TOML válido ({})", "is not valid TOML ({})", e.message().trim()))
}

/// Regras `[[skills.config]]`, na ordem do arquivo. A última que casar com a skill vale.
pub fn rules(doc: &DocumentMut) -> Vec<Rule> {
    let read = |t: &dyn toml_edit::TableLike| Rule {
        path: t.get("path").and_then(Item::as_str).map(str::to_string),
        name: t.get("name").and_then(Item::as_str).map(str::to_string),
        enabled: t.get("enabled").and_then(Item::as_bool).unwrap_or(true),
    };
    match doc.get("skills").and_then(|s| s.get("config")) {
        Some(Item::ArrayOfTables(list)) => list.iter().map(|t| read(t)).collect(),
        Some(Item::Value(v)) => v
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_inline_table()).map(|t| read(t)).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn matches(rule: &Rule, paths: &[String], name: &str) -> bool {
    rule.path.as_ref().is_some_and(|p| paths.contains(p)) || (rule.path.is_none() && rule.name.as_deref() == Some(name))
}

/// `Some(false)` quando alguma regra desliga a skill.
pub fn rule_state(rules: &[Rule], paths: &[String], name: &str) -> Option<bool> {
    rules.iter().rev().find(|r| matches(r, paths, name)).map(|r| r.enabled)
}

fn comments(text: &str) -> Vec<&str> {
    text.lines().map(str::trim).filter(|l| l.starts_with('#')).collect()
}

/// A entrada só tem o que o app grava e não carrega comentário: pode sair sem perder nada.
fn plain_entry(table: &Table) -> bool {
    let blank = |raw: Option<&toml_edit::RawString>| raw.and_then(|r| r.as_str()).is_none_or(|s| s.trim().is_empty());
    blank(table.decor().prefix())
        && blank(table.decor().suffix())
        && table.iter().all(|(k, _)| k == "path" || k == "enabled")
        && !table.to_string().contains('#')
}

/// Liga ou desliga uma skill em `[[skills.config]]`. `paths` são os caminhos que apontam para ela;
/// o primeiro é o gravado quando é preciso criar a regra.
pub fn set_rule(text: &str, paths: &[String], name: &str, enabled: bool) -> Result<String, String> {
    const ODD: crate::i18n::Msg = msg!("`skills` está num formato que o app não sabe editar com segurança; nada foi gravado.", "`skills` is in a format the app cannot edit safely; nothing was saved.");
    let mut doc = parse_toml(text).map_err(|e| tr!("O arquivo {e}. Corrija antes; nada foi gravado.", "The file {e}. Fix it first; nothing was saved."))?;
    let before = rules(&doc);
    if rule_state(&before, paths, name).unwrap_or(true) == enabled {
        return Ok(text.to_string());
    }
    let last = before.iter().rposition(|r| matches(r, paths, name));
    let by_path = last.filter(|i| before[*i].path.is_some());
    let mut expected = before.clone();
    let write_to = paths.first().ok_or(ts!("Caminho da skill ausente.", "Missing skill path."))?;

    // Sem a última regra a skill já ficaria no estado pedido?
    let removable = |i: usize| {
        let mut rest = before.clone();
        rest.remove(i);
        rule_state(&rest, paths, name).unwrap_or(true) == enabled
    };

    if doc.get("skills").is_none() {
        let mut skills = Table::new();
        skills.set_implicit(true);
        doc.insert("skills", Item::Table(skills));
    }
    let skills = doc.get_mut("skills").and_then(Item::as_table_mut).ok_or(ODD)?;
    if skills.get("config").is_none() {
        skills.insert("config", Item::ArrayOfTables(ArrayOfTables::new()));
    }
    match skills.get_mut("config") {
        Some(Item::ArrayOfTables(list)) => match by_path {
            Some(i) if removable(i) && list.get(i).is_some_and(plain_entry) => {
                list.remove(i);
                expected.remove(i);
                if list.is_empty() {
                    skills.remove("config");
                }
            }
            Some(i) => {
                let table = list.get_mut(i).ok_or(ODD)?;
                let decor = table.get("enabled").and_then(Item::as_value).map(|v| v.decor().clone());
                let mut value = toml_edit::Value::from(enabled);
                if let Some(d) = decor {
                    *value.decor_mut() = d;
                }
                table["enabled"] = Item::Value(value);
                expected[i].enabled = enabled;
            }
            None => {
                let mut table = Table::new();
                table["path"] = toml_edit::value(write_to.as_str());
                table["enabled"] = toml_edit::value(enabled);
                if !text.trim().is_empty() {
                    table.decor_mut().set_prefix("\n");
                }
                list.push(table);
                expected.push(Rule { path: Some(write_to.clone()), name: None, enabled });
            }
        },
        Some(Item::Value(v)) => {
            let list = v.as_array_mut().ok_or(ODD)?;
            match by_path {
                Some(i) => {
                    let table = list.get_mut(i).and_then(|v| v.as_inline_table_mut()).ok_or(ODD)?;
                    table.insert("enabled", enabled.into());
                    expected[i].enabled = enabled;
                }
                None => {
                    let mut table = InlineTable::new();
                    table.insert("path", write_to.as_str().into());
                    table.insert("enabled", enabled.into());
                    list.push(table);
                    expected.push(Rule { path: Some(write_to.clone()), name: None, enabled });
                }
            }
        }
        _ => return Err(ODD.into()),
    }

    let mut out = doc.to_string();
    if text.contains("\r\n") && !text.replace("\r\n", "").contains('\n') {
        out = out.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    let after = parse_toml(&out).map_err(|_| ts!("A alteração não saiu como esperado; nada foi gravado.", "The change did not come out as expected; nothing was saved."))?;
    if rules(&after) != expected || !same_except_rules(text, &out)? || comments(text) != comments(&out) {
        return Err(ts!("A alteração não saiu como esperado; nada foi gravado.", "The change did not come out as expected; nothing was saved.").into());
    }
    Ok(out)
}

/// Fora de `skills.config`, os dois textos descrevem a mesma configuração?
fn same_except_rules(a: &str, b: &str) -> Result<bool, String> {
    let strip = |text: &str| -> Result<String, String> {
        let mut doc = parse_toml(text)?;
        if let Some(skills) = doc.get_mut("skills").and_then(Item::as_table_like_mut) {
            skills.remove("config");
            if skills.is_empty() {
                doc.remove("skills");
            }
        }
        let mut lines: Vec<(String, String)> = Vec::new();
        flatten(doc.as_item(), String::new(), &mut lines);
        Ok(format!("{lines:?}"))
    };
    Ok(strip(a)? == strip(b)?)
}

fn flatten(item: &Item, at: String, out: &mut Vec<(String, String)>) {
    match item {
        Item::Table(t) => {
            for (k, v) in t.iter() {
                flatten(v, format!("{at}\u{1}{k}"), out);
            }
        }
        Item::ArrayOfTables(list) => {
            for (i, t) in list.iter().enumerate() {
                for (k, v) in t.iter() {
                    flatten(v, format!("{at}\u{1}{i}\u{1}{k}"), out);
                }
            }
        }
        Item::Value(v) => out.push((at, v.to_string().trim().replace("\r\n", "\n"))),
        Item::None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: &str = "{\n    \"env\": {\"TOKEN\": \"a}\\\"b\", \"N\": 1.50},\n    \"model\":\"opus\",\n    \"desconhecido\": [1, {\"skillOverrides\": 2}]\n}\n";

    #[test]
    fn json_liga_e_desliga_sem_tocar_no_resto() {
        let off = set_override(SETTINGS, "revisar", Some("off")).unwrap();
        assert!(off.starts_with(SETTINGS.trim_end_matches("\n}\n")), "{off}");
        assert!(off.ends_with(",\n    \"skillOverrides\": {\n      \"revisar\": \"off\"\n    }\n}\n"), "{off}");
        let two = set_override(&off, "outra", Some("off")).unwrap();
        assert!(two.contains("\"revisar\": \"off\",\n      \"outra\": \"off\"\n"), "{two}");
        // Religar devolve o arquivo exatamente como era.
        assert_eq!(set_override(&two, "outra", None).unwrap(), off);
        assert_eq!(set_override(&off, "revisar", None).unwrap(), SETTINGS);
        assert_eq!(set_override(SETTINGS, "revisar", None).unwrap(), SETTINGS);
    }

    #[test]
    fn json_compacto_vazio_e_troca_de_valor() {
        assert_eq!(set_override("", "a", Some("off")).unwrap(), "{\n  \"skillOverrides\": {\n    \"a\": \"off\"\n  }\n}\n");
        let compact = r#"{"skillOverrides":{"a":"name-only","b":"off"},"x":1}"#;
        assert_eq!(set_override(compact, "a", Some("off")).unwrap(), r#"{"skillOverrides":{"a":"off","b":"off"},"x":1}"#);
        assert_eq!(set_override(compact, "a", None).unwrap(), r#"{"skillOverrides":{"b":"off"},"x":1}"#);
        assert_eq!(set_override(compact, "b", None).unwrap(), r#"{"skillOverrides":{"a":"name-only"},"x":1}"#);
    }

    #[test]
    fn json_invalido_ou_estranho_e_recusado() {
        for bad in ["{", "[]", "{\"a\":1,}", "// c\n{}", "{\"skillOverrides\": []}", "{\"a\":1,\"a\":2}", "{\"skillOverrides\":{\"a\":\"on\",\"a\":\"off\"}}"] {
            assert!(set_override(bad, "a", Some("off")).is_err(), "{bad}");
        }
    }

    const CODEX: &str = "# meu codex\nmodel = \"gpt\"   # favorito\n\n[mcp_servers.x]\ncommand = 'npx'\nenv = { A = \"1\" } # fim\n\n[projects.\"/srv/x\"]\ntrust_level = \"trusted\"\n# última linha\n";

    fn at(p: &str) -> Vec<String> {
        vec![p.to_string()]
    }

    #[test]
    fn toml_liga_e_desliga_preservando_comentarios() {
        let off = set_rule(CODEX, &at("/h/a/SKILL.md"), "a", false).unwrap();
        for line in CODEX.lines() {
            assert!(off.lines().any(|l| l == line), "{line}\n---\n{off}");
        }
        assert_eq!(rule_state(&rules(&parse_toml(&off).unwrap()), &at("/h/a/SKILL.md"), "a"), Some(false));
        let two = set_rule(&off, &at("/h/b/SKILL.md"), "b", false).unwrap();
        assert_eq!(set_rule(&two, &at("/h/b/SKILL.md"), "b", true).unwrap(), off);
        assert_eq!(set_rule(&off, &at("/h/a/SKILL.md"), "a", true).unwrap(), CODEX);
    }

    #[test]
    fn toml_respeita_regras_do_usuario() {
        // Regra comentada: só o valor muda.
        let own = "[[skills.config]]\n# não quero esta\npath = \"/h/a/SKILL.md\"\nenabled = false # por enquanto\n\n[skills.bundled]\nenabled = true\n";
        let on = set_rule(own, &at("/h/a/SKILL.md"), "a", true).unwrap();
        assert_eq!(on, own.replace("false # por", "true # por"));
        // Desligada por nome: a regra dele fica, e uma por caminho vem depois (a última vale).
        let by_name = "[[skills.config]]\nname = \"a\"\nenabled = false\n";
        let on = set_rule(by_name, &at("/h/a/SKILL.md"), "a", true).unwrap();
        assert!(on.starts_with(by_name), "{on}");
        assert_eq!(rule_state(&rules(&parse_toml(&on).unwrap()), &at("/h/a/SKILL.md"), "a"), Some(true));
        // Forma em linha.
        let inline = "skills.config = [{ path = \"/h/a/SKILL.md\", enabled = false }]\nmodel = \"x\"\n";
        let on = set_rule(inline, &at("/h/a/SKILL.md"), "a", true).unwrap();
        assert_eq!(rule_state(&rules(&parse_toml(&on).unwrap()), &at("/h/a/SKILL.md"), "a"), Some(true));
        assert!(on.contains("model = \"x\""));
    }

    #[test]
    fn toml_invalido_e_recusado_e_crlf_continua_crlf() {
        assert!(set_rule("model = ", &at("/a"), "a", false).is_err());
        assert!(set_rule("skills = 3\n", &at("/a"), "a", false).is_err());
        let crlf = "model = \"x\"\r\n# c\r\n[a]\r\nb = 1\r\n";
        let off = set_rule(crlf, &at("C:\\u\\a\\SKILL.md"), "a", false).unwrap();
        assert!(!off.replace("\r\n", "").contains('\n'), "{off:?}");
        assert_eq!(rules(&parse_toml(&off).unwrap())[0].path.as_deref(), Some("C:\\u\\a\\SKILL.md"));
    }

    #[test]
    fn grava_com_copia_e_recusa_se_mudou() {
        let dir = std::env::temp_dir().join(format!("sheepdesk-cfg-{}", unique()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        let backups = dir.join("copias");
        replace(&file, "um", MISSING, &backups).unwrap();
        assert!(replace(&file, "x", MISSING, &backups).is_err());
        let (_, rev) = read_text(&file).unwrap().unwrap();
        let saved = replace(&file, "dois", &rev, &backups).unwrap().unwrap();
        assert_eq!(fs::read_to_string(saved).unwrap(), "um");
        assert!(replace(&file, "três", &rev, &backups).unwrap_err().contains("mudou"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "dois");
        for i in 0..30 {
            let (_, rev) = read_text(&file).unwrap().unwrap();
            replace(&file, &format!("v{i}"), &rev, &backups).unwrap();
        }
        assert_eq!(fs::read_dir(&backups).unwrap().count(), KEEP_BACKUPS);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "sobrou arquivo temporário");
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn mantem_permissao_e_link_da_configuracao() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("sheepdesk-cfg-{}", unique()));
        fs::create_dir_all(&dir).unwrap();
        let real = dir.join("real.toml");
        fs::write(&real, "a").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.join("config.toml");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let (_, rev) = read_text(&link).unwrap().unwrap();
        replace(&link, "b", &rev, &dir.join("copias")).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "b");
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
        fs::remove_dir_all(dir).unwrap();
    }
}
