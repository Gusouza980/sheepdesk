//! A biblioteca de skills da organização e o kit de cada projeto, vistos deste computador: publicar
//! uma skill local, revisar o que veio da equipe e instalar só o que a pessoa confirmou.
//!
//! O que está instalado aqui fica só no banco local: a organização não sabe quem instalou o quê.

use super::*;
use crate::agent_skills::install::{self, Known, Place, RulesPlan};
use crate::agent_skills::inventory::{self, Target};
use crate::agent_skills::pack::{self, FileReview, Item, LeftOut, Package, Suspect};
use crate::agent_skills::places::{self, Env};
use crate::agent_skills::{env, ops};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS org_skill_installs (
  dir TEXT PRIMARY KEY, server TEXT NOT NULL, org TEXT NOT NULL, skill TEXT NOT NULL, version TEXT NOT NULL,
  number INTEGER NOT NULL, hash TEXT NOT NULL, name TEXT NOT NULL, pinned INTEGER NOT NULL DEFAULT 0, installed_at INTEGER NOT NULL);";

/// Um pacote tem até 4 MB: numa rede lenta, 15 segundos não bastam.
const TRANSFER: Duration = Duration::from_secs(120);
const NEEDS_UPDATE: Msg = msg!("O banco da organização ainda não tem a biblioteca de skills. Quem administra precisa rodar o SQL de atualização em Ajustes.", "The organization's database does not have the skill library yet. Whoever manages it needs to run the update SQL in Settings.");

#[derive(Clone, Debug, Deserialize)]
struct Version {
    id: String,
    number: i64,
    hash: String,
    status: String,
    #[serde(default)]
    changelog: String,
}

#[derive(Clone, Debug, Deserialize)]
struct Skill {
    id: String,
    name: String,
    archived: bool,
    /// Da mais nova para a mais antiga.
    versions: Vec<Version>,
}

/// Uma skill que o kit de um projeto pede.
#[derive(Clone, Debug, Deserialize)]
struct Asked {
    project_id: String,
    skill_id: String,
    version_id: String,
}

impl Skill {
    fn hashes(&self) -> Vec<String> {
        self.versions.iter().map(|v| v.hash.clone()).collect()
    }

    /// A última disponível antes de `number`, para comparar.
    fn before(&self, number: i64) -> Option<&Version> {
        self.versions.iter().find(|v| v.number < number && v.status == "approved")
    }
}

fn not_found() -> String {
    server::text_of("sheepdesk_org:not_found").unwrap_or_default()
}

fn library(a: &App) -> Result<Vec<Skill>, String> {
    let view = a.org.view.lock().unwrap();
    let snapshot = view.snapshot.as_ref().ok_or(SIGNED_OUT)?;
    if !snapshot["skills"].is_object() {
        return Err(NEEDS_UPDATE.into());
    }
    serde_json::from_value(snapshot["skills"]["skills"].clone()).map_err(|e| e.to_string())
}

fn version_of<'a>(skills: &'a [Skill], id: &str) -> Result<(&'a Skill, &'a Version), String> {
    skills.iter().find_map(|s| s.versions.iter().find(|v| v.id == id).map(|v| (s, v))).ok_or_else(not_found)
}

fn installable<'a>(skills: &'a [Skill], id: &str) -> Result<(&'a Skill, &'a Version), String> {
    let found = version_of(skills, id)?;
    if found.0.archived || found.1.status != "approved" {
        return Err(server::text_of("sheepdesk_org:not_available").unwrap_or_default());
    }
    Ok(found)
}

// Pacotes ----------------------------------------------------------------------------------------

/// Os pacotes já conferidos nesta execução: o que se instala é exatamente o que foi mostrado. A chave
/// leva o hash, então um conteúdo diferente nunca responde no lugar.
static SEEN: Mutex<Option<HashMap<String, Arc<Package>>>> = Mutex::new(None);

fn unpack(value: &Value) -> Result<Package, String> {
    let bad = || ts!("O pacote da skill veio em um formato que o app não reconhece.", "The skill package came in a format the app does not recognize.").to_string();
    let list = value.as_array().ok_or_else(bad)?;
    if list.is_empty() {
        return Err(not_found());
    }
    if list.len() > pack::MAX_FILES {
        return Err(bad());
    }
    let files = list.iter().map(|f| Some(Item { path: f["path"].as_str()?.into(), bytes: crate::webpush::b64url_decode(f["content"].as_str()?).ok()? }));
    Ok(Package::new(files.collect::<Option<Vec<_>>>().ok_or_else(bad)?))
}

/// Baixa e confere um pacote. O servidor não é de confiança: caminho, tamanho, nome e hash passam por aqui.
fn verified(value: &Value, name: &str, hash: &str) -> Result<Package, String> {
    let package = unpack(value)?;
    package.check(name)?;
    if package.hash() != hash {
        return Err(ts!("O conteúdo baixado não confere com o hash da versão. Não instale e avise quem administra a organização.", "The downloaded content does not match the version hash. Do not install it, and tell whoever manages the organization.").into());
    }
    Ok(package)
}

fn fetch(a: &App, skill: &Skill, version: &Version) -> Result<Arc<Package>, String> {
    let key = format!("{} {}", version.hash, skill.name);
    if let Some(found) = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|s| s.get(&key).cloned()) {
        return Ok(found);
    }
    let value = a.org.rpc_within("sheepdesk_org_skill_files", json!({ "p_org": a.org.org_id()?, "p_version": version.id }), TRANSFER)?;
    let package = Arc::new(verified(&value, &skill.name, &version.hash)?);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_with(HashMap::new);
    if seen.values().map(|p| p.bytes()).sum::<usize>() > 64 * 1024 * 1024 {
        seen.clear();
    }
    seen.insert(key, package.clone());
    Ok(package)
}

// O que está instalado aqui ------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
struct Record {
    skill: String,
    version: String,
    number: i64,
    hash: String,
    pinned: bool,
}

fn record(db: &Connection, server: &str, org: &str, dir: &Path) -> Result<Option<Record>, String> {
    db.query_row(
        "SELECT skill, version, number, hash, pinned FROM org_skill_installs WHERE dir = ?1 AND server = ?2 AND org = ?3",
        params![places::plain(dir), server, org],
        |r| Ok(Record { skill: r.get(0)?, version: r.get(1)?, number: r.get(2)?, hash: r.get(3)?, pinned: r.get(4)? }),
    )
    .optional()
    .map_err(|e| e.to_string())
}

fn save_record(db: &Connection, server: &str, org: &str, dir: &Path, name: &str, r: &Record) -> Result<(), String> {
    db.execute(
        "INSERT OR REPLACE INTO org_skill_installs (dir, server, org, skill, version, number, hash, name, pinned, installed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![places::plain(dir), server, org, r.skill, r.version, r.number, r.hash, name, r.pinned, crate::now()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Uma versão nunca muda. Se o servidor disser outro hash para uma já instalada aqui, algo está errado lá.
fn check_pin(db: &Connection, version: &Version) -> Result<(), String> {
    let other: Option<String> = db.query_row("SELECT hash FROM org_skill_installs WHERE version = ?1 AND hash <> ?2", params![version.id, version.hash], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    match other {
        None => Ok(()),
        Some(_) => Err(tr!("A versão {} mudou de conteúdo no servidor depois de instalada aqui, e isso não deveria acontecer. Não instale e avise quem administra a organização.", "Version {} changed content on the server after being installed here, which should never happen. Do not install it, and tell whoever manages the organization.", version.number)),
    }
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Here {
    skill: String,
    name: String,
    root_id: String,
    ai: &'static str,
    place: String,
    project_id: Option<i64>,
    path: String,
    /// `installed`, `modified`, `other` (outra skill com o mesmo nome), `link` ou `gone` (saiu da biblioteca).
    state: &'static str,
    /// A versão que está na pasta (ou a que estava antes de ser mudada).
    version: Option<String>,
    number: Option<i64>,
    pinned: bool,
}

#[derive(Serialize)]
pub struct LocalLibrary {
    here: Vec<Here>,
    targets: Vec<Target>,
}

fn look(env: &Env, db: &Connection, server: &str, org: &str, skills: &[Skill]) -> Result<LocalLibrary, String> {
    let roots = places::roots(env);
    let targets = inventory::targets(env, &roots);
    let mut here = Vec::new();
    for target in &targets {
        let Some(root) = roots.iter().find(|r| r.id == target.root_id) else { continue };
        let mut names: Vec<(&str, Option<&Skill>)> = skills.iter().map(|s| (s.name.as_str(), Some(s))).collect();
        let mut statement = db.prepare("SELECT name, skill, dir FROM org_skill_installs WHERE server = ?1 AND org = ?2").map_err(|e| e.to_string())?;
        let recorded: Vec<(String, String, String)> = statement.query_map(params![server, org], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).and_then(|rows| rows.collect()).map_err(|e| e.to_string())?;
        names.extend(recorded.iter().filter(|(name, skill, dir)| !skills.iter().any(|s| s.id == *skill) && *dir == places::plain(&root.dir.join(name))).map(|(name, ..)| (name.as_str(), None)));
        for (name, skill) in names {
            let Some((dir, link)) = install::existing(env, root, name) else { continue };
            let known = record(db, server, org, &dir)?.filter(|r| skill.is_none_or(|s| s.id == r.skill));
            let found = skill.filter(|_| !link).and_then(|s| {
                let hash = install::version_in(&dir, &s.hashes())?.to_string();
                // O mesmo conteúdo em duas versões (voltou atrás): vale a registrada, ou a mais nova.
                s.versions.iter().find(|v| v.hash == hash && known.as_ref().is_some_and(|k| k.version == v.id)).or_else(|| s.versions.iter().find(|v| v.hash == hash))
            });
            let state = match (skill, link, found, &known) {
                (None, ..) => "gone",
                (_, true, ..) => "link",
                (_, _, Some(_), _) => "installed",
                (_, _, None, Some(_)) => "modified",
                _ => "other",
            };
            here.push(Here {
                skill: skill.map(|s| s.id.clone()).or(known.as_ref().map(|k| k.skill.clone())).unwrap_or_default(),
                name: name.into(),
                root_id: target.root_id.clone(),
                ai: target.ai,
                place: target.place.clone(),
                project_id: target.project_id,
                path: places::shown(env, &dir),
                state,
                version: found.map(|v| v.id.clone()).or(known.as_ref().map(|k| k.version.clone())),
                number: found.map(|v| v.number).or(known.as_ref().map(|k| k.number)),
                pinned: known.is_some_and(|k| k.pinned),
            });
        }
    }
    Ok(LocalLibrary { here, targets })
}

fn scope(a: &App) -> Result<(String, String), String> {
    Ok((a.org.server()?.url, a.org.org_id()?))
}

/// O que a caixa "Para você" mostra da biblioteca: (versão, nome da skill).
#[derive(Debug, Default, PartialEq)]
pub struct Needs {
    pub updates: Vec<(String, String)>,
    /// Do kit de cada projeto, o que não está em nenhum lugar que valha para ele.
    pub missing: HashMap<String, Vec<(String, String)>>,
}

/// `folders`: a pasta deste computador de cada projeto da equipe.
pub(super) fn needs(a: &App, folders: &[(String, i64)]) -> Result<Needs, String> {
    let skills = library(a)?;
    if skills.is_empty() {
        return Ok(Needs::default());
    }
    let kit: Vec<Asked> = a.org.view.lock().unwrap().snapshot.as_ref().and_then(|s| serde_json::from_value(s["skills"]["kit"].clone()).ok()).unwrap_or_default();
    let ((server, org), env) = (scope(a)?, env(a)?);
    let here = look(&env, &a.db.lock().unwrap(), &server, &org, &skills)?.here;
    Ok(compare(&skills, &kit, &here, folders))
}

/// O mesmo critério da tela (`updates` e `kitRows` em library.ts).
fn compare(skills: &[Skill], kit: &[Asked], here: &[Here], folders: &[(String, i64)]) -> Needs {
    let mut out = Needs::default();
    let folder = |project: &str| folders.iter().find(|(p, _)| p == project).map(|(_, id)| *id);
    for h in here.iter().filter(|h| h.state == "installed" && !h.pinned) {
        let Some(s) = skills.iter().find(|s| s.id == h.skill && !s.archived) else { continue };
        let asked = h.project_id.and_then(|id| kit.iter().find(|k| k.skill_id == s.id && folder(&k.project_id) == Some(id)));
        let want = match asked {
            Some(k) => s.versions.iter().find(|v| v.id == k.version_id && v.status == "approved"),
            None => s.before(i64::MAX),
        };
        let now = s.versions.iter().find(|v| Some(&v.id) == h.version.as_ref());
        let (Some(want), Some(now)) = (want, now) else { continue };
        if want.hash != now.hash && (asked.is_some() || want.number > now.number) && !out.updates.iter().any(|(v, _)| *v == want.id) {
            out.updates.push((want.id.clone(), s.name.clone()));
        }
    }
    for k in kit {
        let Some(s) = skills.iter().find(|s| s.id == k.skill_id && !s.archived) else { continue };
        let Some(v) = s.versions.iter().find(|v| v.id == k.version_id && v.status == "approved") else { continue };
        let place = |h: &&Here| h.skill == s.id && h.state != "gone" && (h.project_id.is_none() || h.project_id == folder(&k.project_id));
        if !here.iter().any(|h| place(&h)) {
            out.missing.entry(k.project_id.clone()).or_default().push((v.id.clone(), s.name.clone()));
        }
    }
    out
}

/// Onde cada skill da biblioteca está instalada neste computador. Sem rede.
#[tauri::command]
pub async fn library_local(app: State<'_, App>) -> Result<LocalLibrary, String> {
    blocking(app, |a| {
        let (skills, (server, org), env) = (library(&a)?, scope(&a)?, env(&a)?);
        let db = a.db.lock().unwrap();
        look(&env, &db, &server, &org, &skills)
    })
    .await
}

/// Fixa a versão: o app deixa de avisar que há outra.
#[tauri::command]
pub async fn library_pin(app: State<'_, App>, skill: String, root_id: String, pinned: bool) -> Result<LocalLibrary, String> {
    blocking(app, move |a| {
        let (skills, (server, org), env) = (library(&a)?, scope(&a)?, env(&a)?);
        let db = a.db.lock().unwrap();
        let found = look(&env, &db, &server, &org, &skills)?.here.into_iter().find(|h| h.skill == skill && h.root_id == root_id && h.state == "installed").ok_or_else(not_found)?;
        let (s, v) = version_of(&skills, found.version.as_deref().unwrap_or(""))?;
        let roots = places::roots(&env);
        let dir = roots.iter().find(|r| r.id == root_id).ok_or_else(not_found)?.dir.join(&s.name);
        save_record(&db, &server, &org, &dir, &s.name, &Record { skill: s.id.clone(), version: v.id.clone(), number: v.number, hash: v.hash.clone(), pinned })?;
        let now = look(&env, &db, &server, &org, &skills)?;
        drop(db);
        alerts::changed(&a);
        Ok(now)
    })
    .await
}

// Publicar ----------------------------------------------------------------------------------------

#[derive(Serialize)]
pub struct PublishPlan {
    name: String,
    description: String,
    hash: String,
    bytes: usize,
    runs_code: bool,
    /// Comparados à última versão disponível da skill escolhida, se houver.
    files: Vec<FileReview>,
    against: Option<i64>,
    left_out: Vec<LeftOut>,
    suspects: Vec<Suspect>,
    /// Impedem publicar.
    problems: Vec<String>,
}

/// O que sairia deste computador, lido agora da pasta da skill.
fn package_of(env: &Env, id: &str) -> Result<(String, pack::Local), String> {
    let (name, dir) = ops::source(env, id)?;
    Ok((name, pack::read_local(&dir)))
}

fn publish_plan(env: &Env, id: &str, against: Option<(i64, &Package)>) -> Result<(PublishPlan, Package), String> {
    let (name, local) = package_of(env, id)?;
    let mut problems = local.problems;
    let description = match local.package.check(&name) {
        Ok(d) => d,
        Err(e) => {
            if problems.is_empty() {
                problems.push(e);
            }
            String::new()
        }
    };
    if let Some(path) = pack::private_key(&local.package) {
        problems.push(tr!("{path} tem uma chave privada. Tire-a da skill antes de publicar.", "{path} has a private key. Remove it from the skill before publishing."));
    }
    let empty = Package::default();
    let plan = PublishPlan {
        name,
        description,
        hash: local.package.hash(),
        bytes: local.package.bytes(),
        runs_code: local.package.runs_code(),
        files: pack::review(&local.package, against.map_or(&empty, |(_, p)| p)),
        against: against.map(|(n, _)| n),
        left_out: local.left_out,
        suspects: pack::suspects(&local.package),
        problems,
    };
    Ok((plan, local.package))
}

/// A prévia da publicação. `skill`: a da biblioteca que vai ganhar uma versão nova.
#[tauri::command]
pub async fn library_publish_plan(app: State<'_, App>, id: String, skill: Option<String>) -> Result<PublishPlan, String> {
    blocking(app, move |a| {
        let skills = library(&a)?;
        let before = match &skill {
            None => None,
            Some(id) => {
                let s = skills.iter().find(|s| s.id == *id).ok_or_else(not_found)?;
                s.before(i64::MAX).map(|v| fetch(&a, s, v).map(|p| (v.number, p))).transpose()?
            }
        };
        publish_plan(&env(&a)?, &id, before.as_ref().map(|(n, p)| (*n, &**p))).map(|(plan, _)| plan)
    })
    .await
}

#[derive(Deserialize)]
pub struct Publish {
    /// A skill deste computador.
    id: String,
    /// A da biblioteca, para uma versão nova. Sem ela, cria no alcance escolhido.
    skill: Option<String>,
    team: Option<String>,
    project: Option<String>,
    changelog: String,
    /// O que a pessoa viu na prévia.
    hash: String,
    /// A pessoa conferiu as linhas com cara de segredo.
    checked: bool,
}

/// Confere tudo de novo e monta o pedido. O que mudou depois da prévia não sai.
fn publish_args(env: &Env, p: &Publish) -> Result<Value, String> {
    let (plan, package) = publish_plan(env, &p.id, None)?;
    if let Some(problem) = plan.problems.into_iter().next() {
        return Err(problem);
    }
    if plan.hash != p.hash {
        return Err(ts!("A skill mudou depois da prévia. Confira de novo; nada foi publicado.", "The skill changed after the preview. Check again; nothing was published.").into());
    }
    if !plan.suspects.is_empty() && !p.checked {
        return Err(ts!("Há linhas com cara de senha ou token. Confira-as antes de publicar.", "Some lines look like a password or token. Check them before publishing.").into());
    }
    let files: Vec<Value> = package.files.iter().map(|f| json!({ "path": f.path, "content": crate::httpclient::base64_encode(&f.bytes) })).collect();
    Ok(json!({
        "p_skill": p.skill, "p_team": p.team, "p_project": p.project, "p_name": plan.name, "p_description": plan.description,
        "p_changelog": p.changelog, "p_files": files, "p_hash": plan.hash
    }))
}

#[derive(Serialize)]
pub struct Published {
    number: i64,
    pending: bool,
    status: Status,
}

#[tauri::command]
pub async fn library_publish(app: State<'_, App>, publish: Publish) -> Result<Published, String> {
    blocking(app, move |a| {
        let _turn = a.org.gate.lock().unwrap_or_else(|e| e.into_inner());
        library(&a)?;
        let mut args = publish_args(&env(&a)?, &publish)?;
        args["p_org"] = json!(a.org.org_id()?);
        let made = a.org.rpc_within("sheepdesk_org_publish_skill", args, TRANSFER)?;
        a.org.refresh()?;
        Ok(Published { number: made["number"].as_i64().unwrap_or(0), pending: made["pending"] == true, status: a.org.status() })
    })
    .await
}

// Revisar e instalar ---------------------------------------------------------------------------------

#[derive(Serialize)]
pub struct VersionReview {
    version: String,
    hash: String,
    against: Option<i64>,
    files: Vec<FileReview>,
}

/// Todos os arquivos de uma versão, comparados à anterior: para ler e para aprovar.
#[tauri::command]
pub async fn library_review(app: State<'_, App>, version: String) -> Result<VersionReview, String> {
    blocking(app, move |a| {
        let skills = library(&a)?;
        let (skill, v) = version_of(&skills, &version)?;
        let package = fetch(&a, skill, v)?;
        let before = skill.before(v.number).map(|b| fetch(&a, skill, b).map(|p| (b.number, p))).transpose()?;
        let empty = Package::default();
        Ok(VersionReview { version: v.id.clone(), hash: v.hash.clone(), files: pack::review(&package, before.as_ref().map_or(&empty, |(_, p)| p)), against: before.map(|(n, _)| n) })
    })
    .await
}

#[derive(Debug, Serialize)]
pub struct Compared {
    base: String,
    files: Vec<FileReview>,
}

#[derive(Debug, Serialize)]
pub struct ItemPlan {
    version: String,
    skill: String,
    name: String,
    number: i64,
    hash: String,
    runs_code: bool,
    /// O que mudou, da versão mais nova para a mais antiga: (número, texto).
    changes: Vec<(i64, String)>,
    places: Vec<Place>,
    /// Uma revisão por conteúdo encontrado no destino.
    reviews: Vec<Compared>,
}

fn known(db: &Connection, server: &str, org: &str, skill: &Skill, dir: &Path) -> Result<Known, String> {
    Ok(Known { versions: skill.hashes(), recorded: record(db, server, org, dir)?.is_some_and(|r| r.skill == skill.id) })
}

fn item_plan(env: &Env, db: &Connection, (server, org): (&str, &str), skill: &Skill, version: &Version, package: &Package, roots: &[String]) -> Result<ItemPlan, String> {
    check_pin(db, version)?;
    let (mut places, mut reviews): (Vec<Place>, Vec<Compared>) = (Vec::new(), Vec::new());
    let all = places::roots(env);
    let mut oldest = version.number - 1;
    for id in roots {
        let dir = all.iter().find(|r| r.id == *id).ok_or_else(not_found)?.dir.join(&skill.name);
        let prepared = install::plan(env, id, &skill.name, package, &known(db, server, org, skill, &dir)?)?;
        if !reviews.iter().any(|r| r.base == prepared.place.base) {
            reviews.push(Compared { base: prepared.place.base.clone(), files: prepared.review(package) });
        }
        if let Some(r) = record(db, server, org, &dir)?.filter(|r| r.skill == skill.id) {
            oldest = oldest.min(r.number);
        }
        places.push(prepared.place);
    }
    Ok(ItemPlan {
        version: version.id.clone(),
        skill: skill.id.clone(),
        name: skill.name.clone(),
        number: version.number,
        hash: version.hash.clone(),
        runs_code: package.runs_code(),
        changes: skill.versions.iter().filter(|v| v.number <= version.number && v.number > oldest && v.status == "approved" && !v.changelog.is_empty()).map(|v| (v.number, v.changelog.clone())).collect(),
        places,
        reviews,
    })
}

/// A prévia de uma ou várias skills em um ou vários lugares. Baixa e confere, e não grava nada.
#[tauri::command]
pub async fn library_install_plan(app: State<'_, App>, versions: Vec<String>, roots: Vec<String>) -> Result<Vec<ItemPlan>, String> {
    blocking(app, move |a| {
        let (skills, (server, org), env) = (library(&a)?, scope(&a)?, env(&a)?);
        versions
            .iter()
            .map(|id| {
                let (skill, version) = installable(&skills, id)?;
                let package = fetch(&a, skill, version).map_err(|e| format!("{}: {e}", skill.name))?;
                item_plan(&env, &a.db.lock().unwrap(), (&server, &org), skill, version, &package, &roots).map_err(|e| format!("{}: {e}", skill.name))
            })
            .collect()
    })
    .await
}

#[derive(Deserialize)]
pub struct Chosen {
    version: String,
    root_id: String,
    token: String,
    overwrite: bool,
}

#[derive(Debug, Serialize)]
pub struct Done {
    version: String,
    name: String,
    root_id: String,
    error: Option<String>,
    /// O que estava lá, na lixeira do app.
    replaced: Option<String>,
}

fn put(env: &Env, db: &Connection, (server, org): (&str, &str), skill: &Skill, version: &Version, package: &Package, c: &Chosen) -> Result<Option<String>, String> {
    check_pin(db, version)?;
    let dir = places::roots(env).iter().find(|r| r.id == c.root_id).ok_or_else(not_found)?.dir.join(&skill.name);
    let (shared, dest) = install::apply(env, &c.root_id, &skill.name, package, &known(db, server, org, skill, &dir)?, &c.token, c.overwrite)?;
    // Instalar uma versão escolhida à mão desfaz a fixação da anterior.
    save_record(db, server, org, &dest, &skill.name, &Record { skill: skill.id.clone(), version: version.id.clone(), number: version.number, hash: version.hash.clone(), pinned: false })?;
    Ok(shared.replaced)
}

/// Grava o que a pessoa revisou. Cada item é tudo ou nada; um que falha não desfaz os outros.
#[tauri::command]
pub async fn library_install(app: State<'_, App>, items: Vec<Chosen>) -> Result<Vec<Done>, String> {
    blocking(app, move |a| {
        {
            // Uma versão pode ter sido retirada enquanto a pessoa lia. Sem internet, vale o último estado.
            let _turn = a.org.gate.lock().unwrap_or_else(|e| e.into_inner());
            a.org.refresh()?;
        }
        let (skills, (server, org), env) = (library(&a)?, scope(&a)?, env(&a)?);
        let done = items
            .iter()
            .map(|c| {
                let name = version_of(&skills, &c.version).map(|(s, _)| s.name.clone()).unwrap_or_default();
                let result = installable(&skills, &c.version).and_then(|(skill, version)| {
                    let package = fetch(&a, skill, version)?;
                    put(&env, &a.db.lock().unwrap(), (&server, &org), skill, version, &package, c)
                });
                let (replaced, error) = match result {
                    Ok(replaced) => (replaced, None),
                    Err(e) => (None, Some(e)),
                };
                Done { version: c.version.clone(), name, root_id: c.root_id.clone(), error, replaced }
            })
            .collect();
        alerts::changed(&a);
        Ok(done)
    })
    .await
}

// As regras no repositório -----------------------------------------------------------------------------

fn rules_target(a: &App, project: &str) -> Result<(Vec<String>, i64), String> {
    let project = team_projects(a)?.into_iter().find(|p| p.id == project).ok_or_else(not_found)?;
    let local = local_of(a, &project)?.ok_or(ts!("Este projeto ainda não tem uma pasta neste computador.", "This project does not have a folder on this computer yet."))?;
    Ok((project.rules, local))
}

/// Como ficaria o `AGENTS.md` ou o `CLAUDE.md` do repositório com as regras da equipe.
#[tauri::command]
pub async fn library_rules_plan(app: State<'_, App>, project: String, file: String) -> Result<RulesPlan, String> {
    blocking(app, move |a| {
        let (rules, local) = rules_target(&a, &project)?;
        install::rules_plan(&env(&a)?, local, &file, &rules)
    })
    .await
}

/// Grava só o arquivo mostrado na prévia. Não faz commit.
#[tauri::command]
pub async fn library_rules_write(app: State<'_, App>, project: String, file: String, token: String) -> Result<RulesPlan, String> {
    blocking(app, move |a| {
        let (rules, local) = rules_target(&a, &project)?;
        install::rules_write(&env(&a)?, local, &file, &rules, &token)
    })
    .await
}

#[cfg(test)]
#[path = "library_tests.rs"]
pub(super) mod tests;
