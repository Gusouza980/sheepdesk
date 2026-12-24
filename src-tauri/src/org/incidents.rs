//! Incidentes e a base de soluções do time.
//!
//! Tudo o que é escrito aqui a equipe do projeto lê. Trechos de log e de investigação passam sempre pela
//! prévia, com o que parece segredo trocado. Ao encerrar, a causa e a correção viram uma solução que se
//! acha por palavras: a busca é textual e não usa IA.

use super::flow;
use super::work::{self, incoming, outgoing, token, STALE};
use super::*;
use std::collections::HashSet;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Texts {
    title: String,
    environment: String,
    severity: String,
    owner: Option<String>,
    error: String,
    cause: String,
    fix: String,
}

const LIMITS: [(&str, usize); 5] = [("title", 120), ("environment", 40), ("error", 8000), ("cause", 4000), ("fix", 4000)];

/// Os textos como vão sair, e em quais algo com cara de segredo foi trocado.
fn clean(t: &Texts) -> Result<(Texts, Vec<&'static str>), String> {
    let mut hidden = Vec::new();
    let mut out = Vec::new();
    for ((field, max), text) in LIMITS.into_iter().zip([&t.title, &t.environment, &t.error, &t.cause, &t.fix]) {
        let (text, found) = outgoing(&if max <= 120 { text.split_whitespace().collect::<Vec<_>>().join(" ") } else { text.clone() });
        if found {
            hidden.push(field);
        }
        let size = text.chars().count();
        if size > max {
            return Err(too_long(size, max));
        }
        out.push(text);
    }
    let [title, environment, error, cause, fix]: [String; 5] = out.try_into().unwrap();
    if title.is_empty() {
        return Err(ts!("Dê um título.", "Add a title.").into());
    }
    if !["critical", "high", "medium", "low"].contains(&t.severity.as_str()) {
        return Err(ts!("Escolha a severidade.", "Choose the severity.").into());
    }
    Ok((Texts { title, environment, error, cause, fix, severity: t.severity.clone(), owner: t.owner.clone().filter(|o| !o.is_empty()) }, hidden))
}

fn too_long(size: usize, max: usize) -> String {
    tr!("Um dos textos tem {size} caracteres e o limite dele é {max}. Deixe só a parte que importa.", "One of the texts has {size} characters and its limit is {max}. Keep only the part that matters.")
}

fn sign(project: &str, t: &Texts) -> String {
    token(&["incident", project, &t.title, &t.environment, &t.severity, t.owner.as_deref().unwrap_or(""), &t.error])
}

#[derive(Debug, Serialize)]
pub struct Preview {
    texts: Texts,
    hidden: Vec<&'static str>,
    token: String,
}

#[tauri::command]
pub async fn org_incident_preview(app: State<'_, App>, project: String, texts: Texts) -> Result<Preview, String> {
    blocking(app, move |a| {
        flow::state(&a)?;
        let (texts, hidden) = clean(&texts)?;
        Ok(Preview { token: sign(&project, &texts), texts, hidden })
    })
    .await
}

#[derive(Serialize)]
pub struct Opened {
    id: String,
    status: Status,
}

/// Abre só se o texto ainda é o da prévia.
#[tauri::command]
pub async fn org_incident_open(app: State<'_, App>, project: String, texts: Texts, token: String) -> Result<Opened, String> {
    blocking(app, move |a| {
        flow::state(&a)?;
        let (t, _) = clean(&texts)?;
        if sign(&project, &t) != token {
            return Err(STALE.into());
        }
        let args = json!({ "p_project": project, "p_title": t.title, "p_environment": t.environment, "p_severity": t.severity, "p_owner": t.owner, "p_error": t.error });
        let (id, status) = work::change(&a, "sheepdesk_org_open_incident", args)?;
        Ok(Opened { id: id.as_str().unwrap_or("").into(), status })
    })
    .await
}

/// O conteúdo de um incidente, lido agora. Não fica em disco.
#[tauri::command]
pub async fn org_incident_read(app: State<'_, App>, id: String) -> Result<Value, String> {
    blocking(app, move |a| {
        let mut value = work::ask(&a, "sheepdesk_org_incident", json!({ "p_incident": id }))?;
        if !value.is_object() {
            return Err(server::text_of("sheepdesk_org:not_found").unwrap_or_default());
        }
        incoming(&mut value);
        Ok(value)
    })
    .await
}

#[derive(Serialize)]
pub struct Saved {
    /// Falso: algo com cara de segredo foi trocado e nada saiu. A pessoa confere e salva de novo.
    sent: bool,
    texts: Texts,
    status: Option<Status>,
}

/// `seen`: a versão que estava na tela. O banco recusa se outra pessoa mudou antes.
#[tauri::command]
pub async fn org_incident_save(app: State<'_, App>, id: String, seen: String, texts: Texts) -> Result<Saved, String> {
    blocking(app, move |a| {
        let (t, hidden) = clean(&texts)?;
        if !hidden.is_empty() {
            return Ok(Saved { sent: false, texts: t, status: None });
        }
        let args = json!({ "p_incident": id, "p_seen": seen, "p_title": t.title, "p_environment": t.environment, "p_severity": t.severity, "p_owner": t.owner, "p_error": t.error, "p_cause": t.cause, "p_fix": t.fix });
        let (_, status) = work::change(&a, "sheepdesk_org_update_incident", args)?;
        Ok(Saved { sent: true, texts: t, status: Some(status) })
    })
    .await
}

#[tauri::command]
pub async fn org_incident_close(app: State<'_, App>, id: String, closed: bool) -> Result<Status, String> {
    blocking(app, move |a| work::change(&a, "sheepdesk_org_close_incident", json!({ "p_incident": id, "p_closed": closed })).map(|(_, s)| s)).await
}

#[tauri::command]
pub async fn org_incident_delete(app: State<'_, App>, id: String) -> Result<Status, String> {
    blocking(app, move |a| work::change(&a, "sheepdesk_org_delete_incident", json!({ "p_incident": id })).map(|(_, s)| s)).await
}

// A linha do tempo -----------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct NotePreview {
    body: String,
    hidden: bool,
    token: String,
}

fn note(id: &str, kind: &str, body: &str) -> Result<NotePreview, String> {
    let (body, hidden) = outgoing(body);
    let size = body.chars().count();
    if size == 0 {
        return Err(ts!("Escreva algo antes de incluir.", "Write something before adding it.").into());
    }
    if size > 8000 {
        return Err(too_long(size, 8000));
    }
    let token = token(&["note", id, kind, &body]);
    Ok(NotePreview { body, hidden, token })
}

/// Como o texto fica depois de limpo. Nada sai deste computador aqui.
#[tauri::command]
pub async fn org_incident_note_preview(id: String, kind: String, body: String) -> Result<NotePreview, String> {
    note(&id, &kind, &body)
}

#[tauri::command]
pub async fn org_incident_note(app: State<'_, App>, id: String, kind: String, body: String, token: String) -> Result<(), String> {
    blocking(app, move |a| {
        let n = note(&id, &kind, &body)?;
        if n.token != token {
            return Err(STALE.into());
        }
        work::ask(&a, "sheepdesk_org_add_incident_note", json!({ "p_incident": id, "p_kind": kind, "p_body": n.body })).map(|_| ())
    })
    .await
}

#[tauri::command]
pub async fn org_incident_note_delete(app: State<'_, App>, note: String) -> Result<(), String> {
    blocking(app, move |a| work::ask(&a, "sheepdesk_org_delete_incident_note", json!({ "p_note": note })).map(|_| ())).await
}

#[derive(Serialize)]
pub struct Investigation {
    id: String,
    server: String,
    question: String,
    created_at: i64,
    /// O relatório, sem a saída crua do servidor.
    text: String,
}

/// As investigações feitas neste computador sobre a pasta do projeto, para juntar uma ao incidente.
#[tauri::command]
pub async fn org_incident_investigations(app: State<'_, App>, project: String) -> Result<Vec<Investigation>, String> {
    blocking(app, move |a| {
        let Some(local) = local_of(&a, &crate::team_review::team_project(&a, &project)?)? else { return Ok(Vec::new()) };
        let db = a.db.lock().unwrap();
        let mut out = Vec::new();
        for s in crate::servers::list(&db)? {
            for i in crate::investigate::history(&db, s.id, Some(local))? {
                out.push(Investigation { text: crate::investigate::report_markdown(&i.report, &s.name, &i.question), id: i.id, server: s.name.clone(), question: i.question, created_at: i.created_at });
            }
        }
        out.sort_by_key(|i| std::cmp::Reverse(i.created_at));
        out.truncate(30);
        Ok(out)
    })
    .await
}

// Soluções --------------------------------------------------------------------------------------------

/// Sem diferença de maiúsculas e de acentos comuns: o mesmo cálculo de `sheepdesk_org.fold`, no banco.
pub fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// As palavras que dizem algo sobre o problema. É só isto que vai ao banco para buscar, depois de tirar
/// o que parece segredo: nem o texto inteiro, nem números, datas e identificadores.
pub fn words(text: &str) -> Vec<String> {
    const COMMON: &str = "que com para por uma nao mais dos das nos nas foi ser sem este esta isso quando depois sobre muito erro falha linha oculto \
        the and for not with this that from was are when after error exception failed info warn warning debug http https www line null true false hidden";
    let mut seen = HashSet::new();
    fold(&crate::remote::hide_secrets(text))
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .map(|w| w.trim_matches('_'))
        .filter(|w| (3..=40).contains(&w.chars().count()) && !COMMON.split(' ').any(|c| c == *w))
        // Números, datas e hashes mudam a cada vez que o erro acontece.
        .filter(|w| w.chars().filter(char::is_ascii_digit).count() * 3 <= w.chars().count())
        .filter(|w| seen.insert(w.to_string()))
        .take(20)
        .map(String::from)
        .collect()
}

/// Parecido o bastante para sugerir sem que a pessoa tenha buscado.
fn alike(hits: usize, words: usize) -> bool {
    hits >= 2 && hits * 3 >= words
}

/// `suggest`: só os parecidos com o que a pessoa está escrevendo. Senão, uma busca: sem texto, os últimos.
#[tauri::command]
pub async fn org_solutions(app: State<'_, App>, text: String, suggest: bool) -> Result<Value, String> {
    blocking(app, move |a| {
        flow::state(&a)?;
        let words = words(&text);
        // Só sinais, números ou palavras comuns: não há o que comparar.
        if words.is_empty() && (suggest || !text.trim().is_empty()) {
            return Ok(json!([]));
        }
        let mut found = work::ask(&a, "sheepdesk_org_solutions", json!({ "p_words": words }))?;
        if let (true, Some(list)) = (suggest, found.as_array_mut()) {
            list.retain(|s| alike(s["hits"].as_u64().unwrap_or(0) as usize, words.len()));
            list.truncate(3);
        }
        incoming(&mut found);
        Ok(found)
    })
    .await
}

#[cfg(test)]
#[path = "incidents_tests.rs"]
mod tests;
