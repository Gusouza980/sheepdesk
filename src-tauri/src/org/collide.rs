//! Aviso de colisão: PRs abertos e branches enviadas que mexem nos mesmos arquivos, e o trabalho daqui
//! contra os PRs dos outros.
//!
//! Os arquivos dos PRs já vêm na leitura da fila. O trabalho local é comparado só neste computador:
//! nem os arquivos, nem a branch, nem o resultado saem dele.

use super::flow::{self, plain, Site};
use super::inbox::{Item, Kind};
use super::*;
use crate::forge_review::Entry;
use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

/// Uma branch enviada sem PR interessa enquanto é recente.
const RECENT_DAYS: i64 = 14;
/// Branches comparadas por projeto. Cada uma custa uma consulta, uma vez por commit.
const BRANCHES: usize = 10;
/// Pares mostrados por projeto, os maiores primeiro.
const PAIRS: usize = 40;
const FILES_SHOWN: usize = 30;

/// Mudam em quase todo PR, ou são gerados: dois PRs que só têm isto em comum não colidem.
pub fn noise(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or("");
    let inside = |dirs: &[&str]| lower.split('/').rev().skip(1).any(|p| dirs.contains(&p));
    let ends = |list: &[&str]| list.iter().any(|e| name.ends_with(e));
    const LOCKS: &[&str] = &[
        "package-lock.json", "npm-shrinkwrap.json", "pnpm-lock.yaml", "bun.lock", "bun.lockb", "composer.lock", "cargo.lock", "gemfile.lock", "poetry.lock", "pdm.lock", "uv.lock", "pipfile.lock",
        "go.sum", "podfile.lock", "pubspec.lock", "mix.lock", "flake.lock", "packages.lock.json", "gradle.lockfile", "yarn.lock", "deno.lock",
    ];
    LOCKS.contains(&name)
        || matches!(name, "changelog.md" | "changelog" | ".ds_store")
        || ends(&[".min.js", ".min.css", ".map", ".snap", ".po", ".pot", ".mo", ".xlf", ".xliff", ".g.dart", ".pb.go", "_pb2.py", ".generated.ts", ".gen.go"])
        // Catálogos de tradução: JSON e afins nas pastas de costume. Código dentro delas conta.
        || (ends(&[".json", ".yml", ".yaml", ".arb", ".strings", ".resx", ".properties"]) && inside(&["locale", "locales", "translations", "lang", "langs", "i18n", "l10n"]))
        || inside(&["dist", "build", "vendor", "node_modules", "__snapshots__", "generated", "__generated__", ".next"])
}

/// O trabalho desta pasta: a branch e os arquivos que diferem da base. Fica só na memória.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mine {
    pub branch: String,
    pub files: BTreeSet<String>,
}

fn mine(a: &App, local: i64) -> Option<Mine> {
    let repo = a.repo(local).ok()?;
    let branch = repo.head().ok()?.branch;
    let files = repo.touched(&repo.main_ref()?).ok()?;
    Some(Mine { branch, files: files.into_iter().filter(|f| !noise(f)).collect() })
}

/// O trabalho local em cada projeto da equipe que tem pasta aqui.
pub fn all_mine(a: &App, projects: &[TeamProject]) -> HashMap<String, Mine> {
    let keys: Vec<(String, String)> = projects.iter().map(|p| (p.id.clone(), p.key.clone())).collect();
    let Ok(local) = links::local(a, &keys) else { return HashMap::new() };
    // Uma pasta ligada de outro repositório tem arquivos com os mesmos nomes que não são os mesmos.
    local.iter().filter(|l| !l.differs()).filter_map(|l| Some((l.project().to_string(), mine(a, l.folder()?)?))).collect()
}

fn common(mine: &Mine, entry: &Entry) -> Vec<String> {
    entry.paths.iter().filter(|p| mine.files.contains(*p)).cloned().collect::<BTreeSet<_>>().into_iter().collect()
}

/// Os PRs de outras pessoas que mexem no que está sendo mexido aqui.
fn against<'a>(mine: &Mine, entries: &'a [Entry]) -> Vec<(&'a Entry, Vec<String>)> {
    let mut out: Vec<_> = entries.iter().filter(|e| !e.mine && e.head != mine.branch).map(|e| (e, common(mine, e))).filter(|(_, f)| !f.is_empty()).collect();
    out.sort_by_key(|(e, f)| (std::cmp::Reverse(f.len()), e.number));
    out
}

/// Os itens da caixa: baixa urgência, um por PR, e no máximo cinco por projeto. Não viram notificação.
pub fn items(project: &TeamProject, entries: &[Entry], mine: &Mine) -> Vec<Item> {
    against(mine, entries)
        .into_iter()
        .take(5)
        .map(|(e, _)| Item {
            kind: Kind::Collision,
            // Uma novidade por PR e por branch daqui: mais arquivos em comum não avisam de novo.
            keys: vec![format!("collision:{}:{}:{}", project.id, e.number, mine.branch)],
            source: format!("collision:{}", project.id),
            project: project.id.clone(),
            project_name: project.name.clone(),
            title: plain(&e.title),
            target: e.number.to_string(),
            who: plain(&e.author),
            direct: false,
            level: 2,
            since: String::new(),
        })
        .collect()
}

/// Um PR ou uma branch sem PR.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Side {
    /// Vazio: é uma branch.
    number: Option<u64>,
    title: String,
    url: String,
    author: String,
    branch: String,
    mine: bool,
    #[serde(skip)]
    base: String,
    #[serde(skip)]
    files: BTreeSet<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Pair {
    a: Side,
    b: Side,
    files: Vec<String>,
    total: usize,
}

fn pairs(sides: &[Side]) -> Vec<Pair> {
    let mut out = Vec::new();
    for (i, a) in sides.iter().enumerate() {
        for b in &sides[i + 1..] {
            // Da mesma pessoa, ou um feito em cima do outro: ela já sabe.
            if a.author.eq_ignore_ascii_case(&b.author) || a.base == b.branch || b.base == a.branch {
                continue;
            }
            let files: Vec<String> = a.files.intersection(&b.files).cloned().collect();
            if !files.is_empty() {
                out.push(Pair { a: a.clone(), b: b.clone(), total: files.len(), files: files.into_iter().take(FILES_SHOWN).collect() });
            }
        }
    }
    out.sort_by_key(|p| (!(p.a.mine || p.b.mine), std::cmp::Reverse(p.total)));
    out.truncate(PAIRS);
    out
}

/// Os arquivos de uma branch não mudam enquanto a ponta dela é a mesma.
static BRANCH_FILES: LazyLock<Mutex<HashMap<(String, String), BTreeSet<String>>>> = LazyLock::new(Default::default);

fn branches(site: &Site, project: &TeamProject, entries: &[Entry], delivery: &Value, me: &str) -> Result<Vec<Side>, String> {
    let main = site.ask(|c, o, n| c.default_branch(o, n))?;
    // As de ambiente e as que recebem PR vivem para sempre: não são o trabalho de alguém.
    let mut skip: BTreeSet<&str> = entries.iter().flat_map(|e| [e.head.as_str(), e.base.as_str()]).collect();
    skip.insert(&main);
    skip.extend(delivery["environments"].as_array().into_iter().flatten().filter(|e| e["project_id"] == project.id.as_str()).flat_map(|e| [&e["ref"], &e["source"]]).filter_map(Value::as_str));
    let since = crate::now() - RECENT_DAYS * 86_400;
    let tips = site.ask(|c, o, n| c.branches(o, n))?;
    let mut out = Vec::new();
    for t in tips.iter().filter(|t| t.at >= since && !skip.contains(t.name.as_str())).take(BRANCHES) {
        let key = (project.key.clone(), t.sha.clone());
        let known = BRANCH_FILES.lock().unwrap().get(&key).cloned();
        let files = match known {
            Some(files) => files,
            None => {
                let files: BTreeSet<String> = site.ask(|c, o, n| c.compare(o, n, &main, &t.sha))?.files.into_iter().filter(|f| !noise(f)).collect();
                let mut cache = BRANCH_FILES.lock().unwrap();
                if cache.len() >= 500 {
                    cache.clear();
                }
                cache.insert(key, files.clone());
                files
            }
        };
        out.push(Side { number: None, title: plain(&t.name), url: String::new(), author: plain(&t.author), mine: t.author.eq_ignore_ascii_case(me), branch: t.name.clone(), base: main.clone(), files });
    }
    Ok(out)
}

fn side(e: &Entry) -> Side {
    Side {
        number: Some(e.number),
        title: plain(&e.title),
        url: e.url.clone(),
        author: plain(&e.author),
        branch: e.head.clone(),
        mine: e.mine,
        base: e.base.clone(),
        files: e.paths.iter().filter(|f| !noise(f)).cloned().collect(),
    }
}

#[derive(Serialize)]
pub struct Hit {
    pull: Side,
    files: Vec<String>,
    total: usize,
}

#[derive(Serialize)]
pub struct Report {
    project: String,
    /// A branch desta pasta e quantos arquivos ela mexeu. Vazio: não há pasta, ou nada foi mexido.
    here: Option<(String, usize)>,
    hits: Vec<Hit>,
    pairs: Vec<Pair>,
    /// Algum PR tem mais arquivos do que o serviço lista de uma vez.
    partial: bool,
    error: Option<String>,
    /// As branches sem PR não puderam ser lidas; os PRs, sim.
    branches_error: Option<String>,
}

fn report(a: &App, project: &TeamProject, delivery: &Value, mine: Option<&Mine>, queue: Result<Vec<Entry>, String>) -> Report {
    let mut out = Report { project: project.id.clone(), here: mine.filter(|m| !m.files.is_empty()).map(|m| (m.branch.clone(), m.files.len())), hits: Vec::new(), pairs: Vec::new(), partial: false, error: None, branches_error: None };
    let entries = match queue {
        Ok(entries) => entries,
        Err(e) => {
            out.error = Some(e);
            return out;
        }
    };
    out.partial = entries.iter().any(|e| e.files as usize > e.paths.len());
    if let Some(m) = mine {
        out.hits = against(m, &entries).into_iter().map(|(e, files)| Hit { pull: side(e), total: files.len(), files: files.into_iter().take(FILES_SHOWN).collect() }).collect();
    }
    let mut sides: Vec<Side> = entries.iter().map(side).collect();
    match Site::roomy(a, project).and_then(|site| {
        let me = site.ask(|c, _, _| c.user())?;
        branches(&site, project, &entries, delivery, &me)
    }) {
        Ok(list) => sides.extend(list.into_iter().map(|s| Side { mine: s.mine || mine.is_some_and(|m| m.branch == s.branch), ..s })),
        Err(e) => out.branches_error = Some(e),
    }
    out.pairs = pairs(&sides);
    out
}

#[tauri::command]
pub async fn org_collisions(app: State<'_, App>) -> Result<Vec<Report>, String> {
    blocking(app, |a| {
        alerts::read_now(&a)?;
        let projects = team_projects(&a)?;
        // O banco antigo não tem ambientes, e isto funciona sem eles.
        let delivery = flow::state(&a).unwrap_or(Value::Null);
        let here = all_mine(&a, &projects);
        let out = flow::each(&projects, |p| report(&a, p, &delivery, here.get(&p.id), alerts::queue_of(&a, &p.id)));
        alerts::changed(&a);
        Ok(out)
    })
    .await
}

#[cfg(test)]
#[path = "collide_tests.rs"]
mod tests;
