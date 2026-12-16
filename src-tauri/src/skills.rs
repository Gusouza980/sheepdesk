//! Editor e gerenciador visual de skills/prompts (globais ou por projeto).

use crate::assistant::Settings;
use crate::{blocking, now, App};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tauri::State;

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS ai_skills (
        id TEXT PRIMARY KEY,
        project_id INTEGER,
        name TEXT NOT NULL,
        slug TEXT NOT NULL,
        kind TEXT NOT NULL DEFAULT 'custom',
        description TEXT NOT NULL DEFAULT '',
        content TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_ai_skills_scope ON ai_skills(project_id, kind);";

pub const WORKTREE_REVIEW_SKILL: &str = "\
Você está realizando uma revisão técnica rigorosa (Cross-AI Review) sobre alterações geradas por outro agente de IA em um git worktree isolado.
Responda em português, de forma objetiva e acionável:
- Priorize bugs reais, regressões, condições de corrida, vazamentos/empréstimos incorretos, falhas de validação/segurança, tratamento ausente de erro e casos de borda.
- Aponte quando faltar teste unitário/integração para comportamento crítico alterado.
- Evite implicâncias estéticas triviais se o código já seguir os padrões do projeto.
- Cite arquivo e linha exatos quando aplicável.";

static SKILL_SEQ: AtomicU64 = AtomicU64::new(1);

const BUILTINS: [(&str, &str, &str); 4] = [
    ("review", "Code Review de PR", "Skill usada pelo botão Analisar PR e revisões automáticas de Pull/Merge Request."),
    ("summary", "Resumo de PR", "Skill usada para gerar resumos em Markdown de Pull/Merge Requests."),
    ("commit", "Mensagem de Commit", "Skill usada para sugerir mensagens de commit a partir do diff staged."),
    ("worktree_review", "Cross-Review de Worktree", "Skill usada para revisar alterações de um worktree de agente com outra IA."),
];

pub fn builtin_default(kind: &str) -> Option<&'static str> {
    match kind {
        "review" => Some(crate::review::REVIEW_SKILL),
        "summary" => Some(crate::review::SUMMARY_SKILL),
        "commit" => Some(crate::review::COMMIT_SKILL),
        "worktree_review" => Some(WORKTREE_REVIEW_SKILL),
        _ => None,
    }
}

fn builtin_id(project_id: Option<i64>, kind: &str) -> String {
    match project_id {
        Some(pid) => format!("builtin:proj:{pid}:{kind}"),
        None => format!("builtin:global:{kind}"),
    }
}

fn legacy_setting_skill<'a>(settings: &'a Settings, kind: &str) -> Option<&'a str> {
    match kind {
        "review" => settings.review_skill.as_deref(),
        "summary" => settings.summary_skill.as_deref(),
        "commit" => settings.commit_skill.as_deref(),
        _ => None,
    }
    .map(str::trim)
    .filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SkillView {
    pub id: String,
    pub project_id: Option<i64>,
    pub name: String,
    pub slug: String,
    pub kind: String,
    pub description: String,
    pub content: String,
    pub default_content: Option<String>,
    pub is_builtin: bool,
    pub customized: bool,
    pub has_project_override: bool,
    pub updated_at: i64,
}

#[derive(Clone)]
struct SkillRow {
    id: String,
    project_id: Option<i64>,
    name: String,
    slug: String,
    kind: String,
    description: String,
    content: String,
    updated_at: i64,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

pub fn forget_project(db: &Connection, project_id: i64) -> Result<(), String> {
    db.execute("DELETE FROM ai_skills WHERE project_id = ?1", [project_id])
        .map(|_| ())
        .map_err(err)
}

fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.chars() {
        let c = ch.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let clean = out.trim_matches('-').to_string();
    if clean.is_empty() {
        "skill".into()
    } else {
        clean
    }
}

fn get_row_by_id(db: &Connection, id: &str) -> Result<Option<SkillRow>, String> {
    db.query_row(
        "SELECT id, project_id, name, slug, kind, description, content, updated_at FROM ai_skills WHERE id = ?1",
        [id],
        |r| {
            Ok(SkillRow {
                id: r.get(0)?,
                project_id: r.get(1)?,
                name: r.get(2)?,
                slug: r.get(3)?,
                kind: r.get(4)?,
                description: r.get(5)?,
                content: r.get(6)?,
                updated_at: r.get(7)?,
            })
        },
    )
    .optional()
    .map_err(err)
}

/// Resolve a skill efetiva na ordem: override do projeto -> override global -> legado em Settings -> padrão embutido.
pub fn resolve_skill(db: &Connection, settings: &Settings, project_id: Option<i64>, kind: &str) -> String {
    if let Some(pid) = project_id {
        if let Ok(Some(row)) = get_row_by_id(db, &builtin_id(Some(pid), kind)) {
            if !row.content.trim().is_empty() {
                return row.content;
            }
        }
    }
    if let Ok(Some(row)) = get_row_by_id(db, &builtin_id(None, kind)) {
        if !row.content.trim().is_empty() {
            return row.content;
        }
    }
    if let Some(legacy) = legacy_setting_skill(settings, kind) {
        return legacy.to_string();
    }
    builtin_default(kind).unwrap_or("").to_string()
}

/// Resolve uma skill específica por ID (quando escolhida pelo usuário) ou cai para `resolve_skill(..., fallback_kind)`.
pub fn resolve_by_id_or_kind(
    db: &Connection,
    settings: &Settings,
    project_id: Option<i64>,
    skill_id: Option<&str>,
    fallback_kind: &str,
) -> Result<String, String> {
    if let Some(sid) = skill_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(row) = get_row_by_id(db, sid)? {
            return Ok(row.content);
        }
        if let Some(kind) = sid.rsplit(':').next().filter(|k| builtin_default(k).is_some()) {
            return Ok(resolve_skill(db, settings, project_id, kind));
        }
        return Err("Skill não encontrada.".into());
    }
    Ok(resolve_skill(db, settings, project_id, fallback_kind))
}

/// Substitui variáveis `{{chave}}` em uma única passagem sem re-expandir texto já inserido.
pub fn render_template(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut cursor = 0usize;
    while let Some(rel_open) = template[cursor..].find("{{") {
        let open = cursor + rel_open;
        out.push_str(&template[cursor..open]);
        let after_open = open + 2;
        if let Some(rel_close) = template[after_open..].find("}}") {
            let close = after_open + rel_close;
            let key = template[after_open..close].trim();
            if let Some((_, value)) = vars.iter().find(|(k, _)| *k == key) {
                out.push_str(value);
            } else {
                out.push_str(&template[open..close + 2]);
            }
            cursor = close + 2;
        } else {
            out.push_str(&template[open..]);
            return out;
        }
    }
    out.push_str(&template[cursor..]);
    out
}

pub fn list_skills_db(db: &Connection, settings: &Settings, project_id: Option<i64>) -> Result<Vec<SkillView>, String> {
    let mut views = Vec::new();

    for (kind, default_name, default_desc) in BUILTINS {
        let default_text = builtin_default(kind).unwrap_or("");
        let global_row = get_row_by_id(db, &builtin_id(None, kind))?;
        let proj_row = match project_id {
            Some(pid) => get_row_by_id(db, &builtin_id(Some(pid), kind))?,
            None => None,
        };
        let legacy = legacy_setting_skill(settings, kind);

        let effective = if let Some(ref p) = proj_row {
            p.content.clone()
        } else if let Some(ref g) = global_row {
            g.content.clone()
        } else if let Some(l) = legacy {
            l.to_string()
        } else {
            default_text.to_string()
        };

        let customized = proj_row.is_some()
            || global_row.is_some()
            || legacy.is_some();
        let active_meta = proj_row.as_ref().or(global_row.as_ref());

        views.push(SkillView {
            id: builtin_id(project_id, kind),
            project_id,
            name: active_meta.map_or_else(|| default_name.to_string(), |r| r.name.clone()),
            slug: kind.to_string(),
            kind: kind.to_string(),
            description: active_meta
                .map(|r| r.description.clone())
                .filter(|d| !d.trim().is_empty())
                .unwrap_or_else(|| default_desc.to_string()),
            content: effective,
            default_content: Some(default_text.to_string()),
            is_builtin: true,
            customized,
            has_project_override: proj_row.is_some(),
            updated_at: active_meta.map_or(0, |r| r.updated_at),
        });
    }

    let mut stmt = match project_id {
        Some(pid) => {
            let mut s = db
                .prepare(
                    "SELECT id, project_id, name, slug, kind, description, content, updated_at
                     FROM ai_skills
                     WHERE kind = 'custom' AND (project_id IS NULL OR project_id = ?1)
                     ORDER BY (project_id IS NOT NULL) DESC, name COLLATE NOCASE",
                )
                .map_err(err)?;
            let rows = s
                .query_map([pid], |r| {
                    Ok(SkillRow {
                        id: r.get(0)?,
                        project_id: r.get(1)?,
                        name: r.get(2)?,
                        slug: r.get(3)?,
                        kind: r.get(4)?,
                        description: r.get(5)?,
                        content: r.get(6)?,
                        updated_at: r.get(7)?,
                    })
                })
                .map_err(err)?;
            for row in rows {
                let r = row.map_err(err)?;
                views.push(SkillView {
                    id: r.id,
                    project_id: r.project_id,
                    name: r.name,
                    slug: r.slug,
                    kind: r.kind,
                    description: r.description,
                    content: r.content,
                    default_content: None,
                    is_builtin: false,
                    customized: true,
                    has_project_override: r.project_id.is_some(),
                    updated_at: r.updated_at,
                });
            }
            return Ok(views);
        }
        None => db
            .prepare(
                "SELECT id, project_id, name, slug, kind, description, content, updated_at
                 FROM ai_skills
                 WHERE kind = 'custom' AND project_id IS NULL
                 ORDER BY name COLLATE NOCASE",
            )
            .map_err(err)?,
    };

    let rows = stmt
        .query_map([], |r| {
            Ok(SkillRow {
                id: r.get(0)?,
                project_id: r.get(1)?,
                name: r.get(2)?,
                slug: r.get(3)?,
                kind: r.get(4)?,
                description: r.get(5)?,
                content: r.get(6)?,
                updated_at: r.get(7)?,
            })
        })
        .map_err(err)?;
    for row in rows {
        let r = row.map_err(err)?;
        views.push(SkillView {
            id: r.id,
            project_id: r.project_id,
            name: r.name,
            slug: r.slug,
            kind: r.kind,
            description: r.description,
            content: r.content,
            default_content: None,
            is_builtin: false,
            customized: true,
            has_project_override: false,
            updated_at: r.updated_at,
        });
    }
    Ok(views)
}

pub fn save_skill_db(
    db: &Connection,
    settings: &Settings,
    id: Option<&str>,
    project_id: Option<i64>,
    name: &str,
    kind: &str,
    description: &str,
    content: &str,
    ts: i64,
) -> Result<SkillView, String> {
    let clean_kind = match kind.trim() {
        "review" | "summary" | "commit" | "worktree_review" | "custom" => kind.trim(),
        _ => return Err("Tipo de skill inválido.".into()),
    };

    if let Some(default_text) = builtin_default(clean_kind) {
        let row_id = builtin_id(project_id, clean_kind);
        let (_, default_name, default_desc) = BUILTINS.iter().find(|b| b.0 == clean_kind).unwrap();
        let trimmed = content.trim();
        let clear = trimmed.is_empty()
            || (project_id.is_none() && trimmed == default_text.trim())
            || (project_id.is_some()
                && get_row_by_id(db, &builtin_id(None, clean_kind))?
                    .map_or(trimmed == default_text.trim(), |g| g.content.trim() == trimmed));

        if clear {
            db.execute("DELETE FROM ai_skills WHERE id = ?1", [&row_id])
                .map_err(err)?;
        } else {
            let final_name = if name.trim().is_empty() { *default_name } else { name.trim() };
            let final_desc = if description.trim().is_empty() { *default_desc } else { description.trim() };
            db.execute(
                "INSERT OR REPLACE INTO ai_skills (id, project_id, name, slug, kind, description, content, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![row_id, project_id, final_name, clean_kind, clean_kind, final_desc, trimmed, ts],
            )
            .map_err(err)?;
        }
        return list_skills_db(db, settings, project_id)?
            .into_iter()
            .find(|s| s.kind == clean_kind)
            .ok_or_else(|| "Falha ao recarregar skill salva.".into());
    }

    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err("Informe o nome da skill.".into());
    }
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err("Informe as instruções da skill.".into());
    }
    let final_id = match id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(existing) if !existing.starts_with("builtin:") => existing.to_string(),
        _ => format!("skill-{ts}-{}", SKILL_SEQ.fetch_add(1, Ordering::Relaxed)),
    };
    let slug = slugify(clean_name);
    let clean_desc = description.trim();
    db.execute(
        "INSERT OR REPLACE INTO ai_skills (id, project_id, name, slug, kind, description, content, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'custom', ?5, ?6, ?7)",
        params![final_id, project_id, clean_name, slug, clean_desc, trimmed, ts],
    )
    .map_err(err)?;

    Ok(SkillView {
        id: final_id,
        project_id,
        name: clean_name.to_string(),
        slug,
        kind: "custom".into(),
        description: clean_desc.to_string(),
        content: trimmed.to_string(),
        default_content: None,
        is_builtin: false,
        customized: true,
        has_project_override: project_id.is_some(),
        updated_at: ts,
    })
}

pub fn delete_skill_db(db: &Connection, id: &str) -> Result<(), String> {
    db.execute("DELETE FROM ai_skills WHERE id = ?1", [id.trim()])
        .map(|_| ())
        .map_err(err)
}

#[tauri::command]
pub async fn ai_skills_list(app: State<'_, App>, project_id: Option<i64>) -> Result<Vec<SkillView>, String> {
    blocking(app, move |a| {
        let settings = a.settings()?;
        let db = a.db.lock().unwrap();
        list_skills_db(&db, &settings, project_id)
    })
    .await
}

#[tauri::command]
pub async fn ai_skill_save(
    app: State<'_, App>,
    id: Option<String>,
    project_id: Option<i64>,
    name: String,
    kind: String,
    description: String,
    content: String,
) -> Result<SkillView, String> {
    blocking(app, move |a| {
        let settings = a.settings()?;
        let db = a.db.lock().unwrap();
        save_skill_db(
            &db,
            &settings,
            id.as_deref(),
            project_id,
            &name,
            &kind,
            &description,
            &content,
            now(),
        )
    })
    .await
}

#[tauri::command]
pub async fn ai_skill_delete(app: State<'_, App>, id: String) -> Result<(), String> {
    blocking(app, move |a| delete_skill_db(&a.db.lock().unwrap(), &id)).await
}

#[tauri::command]
pub async fn ai_skill_run_custom(
    app: State<'_, App>,
    project_id: i64,
    skill_id: String,
    extra_input: String,
    provider: Option<String>,
    model: Option<String>,
) -> Result<String, String> {
    blocking(app, move |a| {
        let project = a.project(project_id)?;
        let settings = a.settings()?;

        let skill_text = {
            let db = a.db.lock().unwrap();
            resolve_by_id_or_kind(&db, &settings, Some(project_id), Some(&skill_id), "review")?
        };

        let (branch, files_list, diff_text) = match a.repo(project_id) {
            Ok(repo) => {
                let st = repo.status().ok();
                let branch = st
                    .as_ref()
                    .map(|s| s.head.branch.clone())
                    .filter(|b| !b.is_empty())
                    .unwrap_or_else(|| "HEAD".into());
                let files = st
                    .as_ref()
                    .map(|s| {
                        s.head
                            .files
                            .iter()
                            .map(|f| format!("{} {}", f.code, f.path))
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                let diff = repo
                    .runner()
                    .run(Some(repo.dir()), "git", &["diff", "HEAD"])
                    .unwrap_or_default();
                let trimmed_diff: String = diff.chars().take(36_000).collect();
                (branch, files, trimmed_diff)
            }
            Err(_) => ("HEAD".into(), String::new(), String::new()),
        };

        let rendered_skill = render_template(
            &skill_text,
            &[
                ("project", &project.name),
                ("branch", &branch),
                ("base_branch", "main"),
                ("agent", "sheepdesk"),
                ("files", if files_list.trim().is_empty() { "(nenhum arquivo alterado)" } else { &files_list }),
                ("diff", if diff_text.trim().is_empty() { "(diff vazio)" } else { &diff_text }),
            ],
        );

        let user_prompt = if extra_input.trim().is_empty() {
            format!(
                "Projeto: {}\nBranch: {}\n\n## Arquivos modificados\n{}\n\n## Diff atual\n{}",
                project.name,
                branch,
                if files_list.trim().is_empty() { "(nenhum)" } else { files_list.trim() },
                if diff_text.trim().is_empty() { "(sem alterações locais)" } else { diff_text.trim() }
            )
        } else {
            extra_input.trim().to_string()
        };

        let chosen_provider = provider
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&settings.review.provider)
            .to_string();
        let chosen_model = model
            .as_deref()
            .map(str::trim)
            .map(str::to_string)
            .unwrap_or_else(|| {
                if chosen_provider == settings.review.provider {
                    settings.review.model.clone()
                } else {
                    String::new()
                }
            });
        let chosen_effort = if chosen_provider == settings.review.provider {
            settings.review.effort.clone()
        } else {
            String::new()
        };

        let context = a.ai_context(&settings);
        let cancel = AtomicBool::new(false);
        let fb = settings
            .fallback_enabled
            .then_some((settings.fallback.provider.as_str(), settings.fallback.model.as_str()));
        let answer = crate::ai_usage::ask_tracked(
            &a.db,
            Some(project_id),
            &chosen_provider,
            &chosen_model,
            &chosen_effort,
            "custom_skill",
            &rendered_skill,
            &user_prompt,
            &context,
            &cancel,
            &mut |_| {},
            fb,
        )?;
        Ok(answer.trim().to_string())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db
    }

    #[test]
    fn resolve_precedencia_projeto_global_legado_padrao() {
        let db = test_db();
        let mut settings = Settings::default();

        // 1. Default embutido
        assert_eq!(resolve_skill(&db, &settings, Some(1), "review"), crate::review::REVIEW_SKILL);

        // 2. Legado em settings
        settings.review_skill = Some("Skill legada".into());
        assert_eq!(resolve_skill(&db, &settings, Some(1), "review"), "Skill legada");

        // 3. Global em ai_skills sobrepõe legado
        save_skill_db(&db, &settings, None, None, "", "review", "", "Skill global", 10).unwrap();
        assert_eq!(resolve_skill(&db, &settings, Some(1), "review"), "Skill global");

        // 4. Projeto sobrepõe global apenas no projeto 1
        save_skill_db(&db, &settings, None, Some(1), "", "review", "", "Skill projeto 1", 20).unwrap();
        assert_eq!(resolve_skill(&db, &settings, Some(1), "review"), "Skill projeto 1");
        assert_eq!(resolve_skill(&db, &settings, Some(2), "review"), "Skill global");

        // 5. Restaurar projeto volta para global
        save_skill_db(&db, &settings, None, Some(1), "", "review", "", "Skill global", 30).unwrap();
        assert_eq!(resolve_skill(&db, &settings, Some(1), "review"), "Skill global");
    }

    #[test]
    fn renderiza_template_em_passagem_unica_e_crud_custom() {
        let tpl = "Proj={{project}} Branch={{branch}} Diff={{diff}} Unknown={{nao_existe}}";
        let rendered = render_template(tpl, &[("project", "Sheep"), ("branch", "feat/x"), ("diff", "texto {{branch}} literal")]);
        assert_eq!(rendered, "Proj=Sheep Branch=feat/x Diff=texto {{branch}} literal Unknown={{nao_existe}}");

        let db = test_db();
        let settings = Settings::default();
        let created = save_skill_db(&db, &settings, None, Some(5), "Auditor Laravel", "custom", "Regras PHP", "Verifique N+1 em {{diff}}", 100).unwrap();
        assert!(!created.is_builtin);
        assert_eq!(created.slug, "auditor-laravel");

        let list_p5 = list_skills_db(&db, &settings, Some(5)).unwrap();
        assert_eq!(list_p5.len(), 5);
        assert_eq!(list_p5.last().unwrap().id, created.id);

        forget_project(&db, 5).unwrap();
        let after_forget = list_skills_db(&db, &settings, Some(5)).unwrap();
        assert_eq!(after_forget.len(), 4);
    }
}
