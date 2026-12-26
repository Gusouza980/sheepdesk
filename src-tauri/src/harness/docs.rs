//! Os documentos do bc-harness em `.spec/`: quais existem, se estão no formato que o plugin exige e
//! se foram feitos com a versão atual dos anteriores. As conferências são as mesmas dos comandos.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Component, Path, PathBuf};

const MAX: u64 = 2 * 1024 * 1024;
const INIT: &str = ".spec/init";
const FEATURES: &str = ".spec/features";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Description,
    Stories,
    Database,
    Phases,
    Plan,
    /// Segurança: mapear a aplicação.
    Recon,
    /// Segurança: decidir o que fazer com cada problema.
    Triage,
}

pub const PROJECT_STEPS: [Step; 4] = [Step::Description, Step::Stories, Step::Database, Step::Phases];

impl Step {
    pub fn id(self) -> &'static str {
        match self {
            Step::Description => "description",
            Step::Stories => "stories",
            Step::Database => "database",
            Step::Phases => "phases",
            Step::Plan => "plan",
            Step::Recon => "recon",
            Step::Triage => "triage",
        }
    }

    pub fn of(id: &str) -> Step {
        PROJECT_STEPS.into_iter().chain([Step::Recon, Step::Triage]).find(|s| s.id() == id).unwrap_or(Step::Plan)
    }

    pub fn command(self) -> &'static str {
        match self {
            Step::Description => "/bc-harness:init:project-description",
            Step::Stories => "/bc-harness:init:user-stories",
            Step::Database => "/bc-harness:init:database-schema",
            Step::Phases => "/bc-harness:init:project-phases",
            Step::Plan => "/bc-harness:plan",
            Step::Recon => "/bc-harness:security:recon",
            Step::Triage => "/bc-harness:security:triage",
        }
    }

    /// Precisa rodar comandos de verdade: sem a proteção eles ficam bloqueados e nada sai.
    pub fn needs_commands(self) -> bool {
        matches!(self, Step::Recon | Step::Triage)
    }

    fn file(self) -> &'static str {
        match self {
            Step::Description => "project-description.md",
            Step::Stories => "user-stories.md",
            Step::Database => "database-schema.md",
            _ => "project-phases.md",
        }
    }

    /// De quais documentos este é feito, na ordem do carimbo.
    fn inputs(self) -> &'static [&'static str] {
        match self {
            Step::Stories => &["project-description.md"],
            Step::Database => &["project-description.md", "user-stories.md"],
            Step::Phases => &["project-description.md", "user-stories.md", "database-schema.md"],
            _ => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Missing,
    /// Existe, mas o ralph ou a próxima etapa não o entenderia.
    Invalid,
    /// Um documento anterior mudou depois.
    Stale,
    Ready,
}

#[derive(Clone, Debug, Serialize)]
pub struct Doc {
    /// Relativo à pasta do projeto.
    pub path: String,
    pub name: String,
    pub state: State,
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct StepDoc {
    pub step: Step,
    pub doc: Doc,
}

#[derive(Clone, Debug, Serialize)]
pub struct Feature {
    pub slug: String,
    pub title: String,
    pub docs: Vec<Doc>,
}

// ---------------------------------------------------------------- leitura segura

/// Só Markdown dentro de `.spec`, sem sair dela por `..` nem por atalho.
fn inside(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let refused = || tr!("Documento fora da pasta .spec: {rel}", "Document outside the .spec folder: {rel}");
    let path = Path::new(rel);
    let plain = path.components().all(|c| matches!(c, Component::Normal(_)));
    if !plain || !path.starts_with(".spec") || path.extension().is_none_or(|e| e != "md") {
        return Err(refused());
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let full = root.join(path);
    let parent = full.parent().ok_or_else(refused)?.canonicalize().map_err(|_| ts!("O documento não existe.", "The document does not exist.").to_string())?;
    let link = full.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink());
    if link || !parent.starts_with(root.join(".spec")) {
        return Err(refused());
    }
    Ok(full)
}

fn load(root: &Path, rel: &str) -> Option<String> {
    let path = inside(root, rel).ok()?;
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX {
        return None;
    }
    std::fs::read(path).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

pub fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Serialize)]
pub struct Content {
    pub path: String,
    pub text: String,
    /// Volta ao salvar: recusa se o arquivo mudou no meio.
    pub hash: String,
}

pub fn read(root: &Path, rel: &str) -> Result<Content, String> {
    let path = inside(root, rel)?;
    if path.metadata().is_ok_and(|m| m.len() > MAX) {
        return Err(ts!("O documento é grande demais para abrir aqui.", "The document is too large to open here.").into());
    }
    let bytes = std::fs::read(path).map_err(|_| ts!("O documento não existe.", "The document does not exist.").to_string())?;
    let hash = hash(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| ts!("O documento não é um texto UTF-8.", "The document is not UTF-8 text.").to_string())?;
    Ok(Content { path: rel.into(), text, hash })
}

pub fn save(root: &Path, rel: &str, text: &str, expected: &str) -> Result<Content, String> {
    let current = read(root, rel)?;
    if current.hash != expected {
        return Err(ts!("O documento mudou depois que você o abriu. Abra de novo antes de salvar, para não perder a outra mudança.", "The document changed after you opened it. Open it again before saving, so the other change is not lost.").into());
    }
    if text.len() as u64 > MAX {
        return Err(ts!("O texto é grande demais.", "The text is too large.").into());
    }
    put(&inside(root, rel)?, text)?;
    read(root, rel)
}

/// Troca o arquivo inteiro de uma vez: uma queda no meio não deixa metade.
fn put(path: &Path, text: &str) -> Result<(), String> {
    let temp = path.with_extension(format!("{}.tmp", crate::investigate::random_hex(4)));
    let result = std::fs::write(&temp, text).and_then(|_| {
        if let Ok(meta) = path.metadata() {
            std::fs::set_permissions(&temp, meta.permissions())?;
        }
        std::fs::rename(&temp, path)
    });
    result.map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        tr!("Não consegui gravar o documento: {e}", "Could not write the document: {e}")
    })
}

/// "Filtro por data!" -> "filtro-por-data".
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'ê' | 'è' => 'e',
            'í' | 'ì' => 'i',
            'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 40 {
            break;
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() { "request".into() } else { out.into() }
}

/// O pedido da melhoria vira um arquivo; o `/plan` recebe só o caminho.
pub fn write_request(root: &Path, text: &str) -> Result<String, String> {
    let root_real = root.canonicalize().map_err(|e| e.to_string())?;
    let dir = root_real.join(".spec/requests");
    std::fs::create_dir_all(&dir).map_err(|e| tr!("Não consegui criar a pasta .spec: {e}", "Could not create the .spec folder: {e}"))?;
    let base = slug(text);
    for n in 1..1000 {
        let name = if n == 1 { format!("{base}.md") } else { format!("{base}-{n}.md") };
        let rel = format!(".spec/requests/{name}");
        let path = inside(root, &rel)?;
        if path.symlink_metadata().is_err() {
            put(&path, &format!("{}\n", text.trim()))?;
            return Ok(rel);
        }
    }
    Err(ts!("Há pedidos demais com este nome em .spec/requests.", "There are too many requests with this name in .spec/requests.").into())
}

// ---------------------------------------------------------------- conferências

/// O que vem depois de `prefix` + número (ex.: "## Phase 12: x" -> ": x").
fn numbered<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(prefix)?;
    let after = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    (after.len() < rest.len()).then_some(after)
}

fn count(text: &str, test: impl Fn(&str) -> bool) -> usize {
    text.lines().filter(|l| test(l)).count()
}

pub fn phase(line: &str) -> bool {
    numbered(line, "## Phase ").is_some_and(|r| r.starts_with(": "))
}

fn title(text: &str, suffix: &str) -> bool {
    text.lines().next().is_some_and(|l| l.starts_with("# ") && l.ends_with(suffix) && l.len() > suffix.len() + 2)
}

fn story(line: &str) -> Option<&str> {
    let id = line.strip_prefix("### ")?.split(':').next()?;
    let after = numbered(id, "US-")?;
    (line.contains(':') && numbered(after, ".")?.is_empty()).then_some(id)
}

fn check(step: Step, text: &str) -> Vec<String> {
    let mut bad = Vec::new();
    let mut need = |ok: bool, what: String| {
        if !ok {
            bad.push(what);
        }
    };
    let part = |s: &str| tr!("Falta a parte \"{s}\".", "The \"{s}\" part is missing.");
    let head = || ts!("O título não está no formato esperado.", "The title is not in the expected format.").to_string();
    match step {
        Step::Description => {
            need(title(text, " — Project Description"), head());
            for s in ["## Overview", "### Key Concepts", "## Tech Stack", "## Core Workflows"] {
                need(text.contains(s), part(s));
            }
            need(text.lines().any(|l| numbered(l, "### ").is_some_and(|r| r.starts_with(". "))), ts!("Falta ao menos um fluxo numerado.", "At least one numbered workflow is missing.").into());
        }
        Step::Stories => {
            need(title(text, " — User Stories"), head());
            for s in ["**User Types:**", "## Appendix: User Story Status"] {
                need(text.contains(s), part(s));
            }
            let stories = count(text, |l| story(l).is_some());
            need(stories > 0, ts!("Nenhuma história encontrada.", "No story found.").into());
            for s in ["**As a**", "**Acceptance Criteria:**", "**Expected Result:**"] {
                need(count(text, |l| l.starts_with(s)) == stories, tr!("Nem toda história tem \"{s}\".", "Not every story has \"{s}\"."));
            }
        }
        Step::Database => {
            need(title(text, " — Database Schema"), head());
            for s in ["## Schema (DBML)", "```dbml", "## Relationships", "## Lookup Table Seeds", "## Notes & Conventions"] {
                need(text.contains(s), part(s));
            }
            need(text.lines().any(|l| l.starts_with("Table ") && l.ends_with('{')), ts!("Nenhuma tabela declarada.", "No table declared.").into());
        }
        Step::Phases => {
            need(title(text, " — Project Phases"), head());
            need(text.contains("**Conventions:**"), part("**Conventions:**"));
            need(text.lines().any(phase), ts!("Nenhuma fase encontrada.", "No phase found.").into());
            need(!text.lines().any(|l| l.starts_with("## Phase") && !phase(l)), ts!("Há um título de fase fora do formato \"## Phase N: nome\".", "There is a phase title outside the \"## Phase N: name\" format.").into());
            let tasks = count(text, |l| l.starts_with("- [ ] **Task:**") || l.starts_with("- [x] **Task:**"));
            need(tasks > 0, ts!("Nenhuma tarefa encontrada.", "No task found.").into());
            for s in ["**Acceptance criteria:**", "**Traces:**"] {
                need(count(text, |l| l.contains(s)) == tasks, tr!("Nem toda tarefa tem \"{s}\".", "Not every task has \"{s}\"."));
            }
        }
        Step::Plan | Step::Recon | Step::Triage => {}
    }
    bad
}

pub(super) fn doc(path: String, text: Option<&str>, problems: Vec<String>, stale: bool) -> Doc {
    let name = path.rsplit('/').next().unwrap_or(&path).to_string();
    let state = match text {
        None => State::Missing,
        Some(_) if !problems.is_empty() => State::Invalid,
        Some(_) if stale => State::Stale,
        Some(_) => State::Ready,
    };
    Doc { path, name, state, problems }
}

fn short(root: &Path, name: &str) -> Option<String> {
    let path = inside(root, &format!("{INIT}/{name}")).ok()?;
    std::fs::read(path).ok().map(|b| hash(&b)[..12].to_string())
}

fn project_doc(root: &Path, step: Step) -> Doc {
    let path = format!("{INIT}/{}", step.file());
    let Some(text) = load(root, &path) else { return doc(path, None, vec![], false) };
    let mut problems = check(step, &text);
    let stamp = text.lines().nth(2).unwrap_or("");
    if !step.inputs().is_empty() && !(stamp.starts_with("<!-- inputs: ") && stamp.contains("@sha256:")) {
        problems.push(ts!("Falta o carimbo que diz de quais versões ele foi feito.", "The stamp saying which versions it was made from is missing.").into());
    }
    let stale = step.inputs().iter().any(|name| !short(root, name).is_some_and(|h| stamp.contains(&format!("{name}@sha256:{h}"))));
    doc(path, Some(&text), problems, stale)
}

pub fn project_docs(root: &Path) -> Vec<StepDoc> {
    PROJECT_STEPS.into_iter().map(|step| StepDoc { step, doc: project_doc(root, step) }).collect()
}

/// As pastas de melhoria (atalhos ficam de fora).
pub fn slugs(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root.join(FEATURES)) else { return vec![] };
    let mut all: Vec<String> = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().into_string().ok()).filter(|n| !n.starts_with('.')).collect();
    all.sort();
    all
}

pub fn features(root: &Path) -> Vec<Feature> {
    slugs(root)
        .into_iter()
        .map(|slug| {
            let at = |name: &str| format!("{FEATURES}/{slug}/{name}");
            let [spec, plan, phases] = ["SPEC.md", "PLAN.md", "PHASES.md"].map(|n| load(root, &at(n)));
            let part = |s: &str| tr!("Falta a parte \"{s}\".", "The \"{s}\" part is missing.");
            let head = |text: &str, start: &str| text.lines().next().is_some_and(|l| l.starts_with(start));
            let format = |text: &str, start: &str, parts: &[&str]| {
                let mut bad = Vec::new();
                if !head(text, start) {
                    bad.push(ts!("O título não está no formato esperado.", "The title is not in the expected format.").to_string());
                }
                bad.extend(parts.iter().filter(|p| !text.lines().any(|l| l.starts_with(**p))).map(|p| part(p)));
                bad
            };
            let spec_bad = spec.as_deref().map(|t| format(t, "# SPEC:", &["## RIGID", "## TO BE"])).unwrap_or_default();
            let plan_bad = plan.as_deref().map(|t| format(t, "# Implementation Plan", &["## Tasks", "## TO BE"])).unwrap_or_default();
            let mut phases_bad = Vec::new();
            if let Some(text) = &phases {
                if !text.lines().any(phase) {
                    phases_bad.push(ts!("Nenhuma fase encontrada.", "No phase found.").to_string());
                }
                if text.lines().any(|l| l.starts_with("## ") && !phase(l)) {
                    phases_bad.push(ts!("Há um título que não é de fase (\"## Phase N: nome\").", "There is a title that is not a phase (\"## Phase N: name\").").to_string());
                }
                // Tarefas já feitas contam: o plano as traz do mesmo jeito.
                let tasks = count(text, |l| l.starts_with("- [ ]") || l.starts_with("- [x]"));
                let planned = plan.as_deref().map(|p| count(p, |l| numbered(l, "### T").is_some()));
                if tasks == 0 || planned.is_some_and(|n| n != tasks) {
                    phases_bad.push(ts!("As tarefas não batem com as do PLAN.md.", "The tasks do not match the ones in PLAN.md.").to_string());
                }
            }
            let title = spec.as_deref().and_then(|t| t.lines().next()?.strip_prefix("# SPEC:")).map(str::trim).filter(|t| !t.is_empty()).unwrap_or(&slug).to_string();
            let docs = vec![
                doc(at("SPEC.md"), spec.as_deref(), spec_bad, false),
                doc(at("PLAN.md"), plan.as_deref(), plan_bad, false),
                doc(at("PHASES.md"), phases.as_deref(), phases_bad, false),
            ];
            Feature { title, docs, slug }
        })
        .collect()
}

/// O ralph já concluiu alguma fase aqui? Mudar o arquivo de fases zera isso.
pub fn has_progress(root: &Path) -> bool {
    std::fs::read_to_string(root.join(".phases/.progress")).is_ok_and(|t| !t.trim().is_empty())
}
