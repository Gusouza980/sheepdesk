//! Configurações da equipe: publicar, pedir, liberar e puxar.
//!
//! Aqui se juntam o banco (só bytes encriptados), as chaves deste computador (`config_seal`), o formato do
//! pacote (`config_files`) e a pasta do projeto (`config_disk`). O que o banco responde sobre quem publicou,
//! liberou ou foi liberado só vale depois de conferido contra as assinaturas.

use super::config_disk::{self as disk, Built, Candidate, Choice, Incoming, Notice, Outgoing, Selected, Source, Written};
use super::config_files::{Package, Personal};
use super::config_seal::{self as seal, Device, Grant, Keys, Place, Refusal, Trust, Version};
use super::*;
use crate::agent_skills::pack;
use crate::httpclient::base64_encode;
use crate::webpush::b64url_decode;
use rusqlite::Connection;
use std::collections::BTreeMap;

pub const NEEDS_UPDATE: Msg = msg!("As Configurações da equipe precisam da versão 6 do banco da organização. Quem administra atualiza em Ajustes, copiando o SQL.", "Team settings need version 6 of the organization's database. Whoever manages it updates it in Settings by copying the SQL.");
const NOT_RELEASED: Msg = msg!("Este computador ainda não foi liberado para estas configurações.", "This computer has not been released for these settings yet.");
const MOVED: Msg = msg!("As configurações mudaram enquanto você olhava. Veja de novo.", "The settings changed while you were looking. Open them again.");

/// A conta conectada e as chaves deste computador para ela.
pub(super) struct Me {
    pub server: String,
    pub org: String,
    pub user: String,
    pub keys: Keys,
}

impl Me {
    fn trust<'a>(&'a self, db: &'a Connection) -> Trust<'a> {
        Trust { db, server: &self.server, account: &self.user }
    }
}

fn account(org: &Org) -> Result<(String, String, String), String> {
    Ok((org.server()?.url, org.org_id()?, org.config().user_id))
}

fn me(org: &Org) -> Result<Me, String> {
    let (server, id, user) = account(org)?;
    let keys = Keys::load(&org.secrets, &server, &id, &user)?.ok_or(NOT_RELEASED)?;
    Ok(Me { server, org: id, user, keys })
}

fn create_me(org: &Org) -> Result<Me, String> {
    let (server, id, user) = account(org)?;
    let keys = Keys::create(&org.secrets, &server, &id, &user)?;
    Ok(Me { server, org: id, user, keys })
}

// O que o banco respondeu ------------------------------------------------------------------------------

/// Bytes de uma função (base64) ou de uma tabela (`\x...`).
fn bytes(v: &Value) -> Vec<u8> {
    let text = v.as_str().unwrap_or("");
    match text.strip_prefix("\\x") {
        Some(hex) => (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()).collect(),
        None => b64url_decode(text).unwrap_or_default(),
    }
}

fn str_of(v: &Value) -> String {
    v.as_str().unwrap_or("").into()
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn device(org: &str, v: &Value, prefix: &str) -> Option<Device> {
    let id = v[format!("{prefix}id")].as_str().filter(|_| !prefix.is_empty()).or(v["user_id"].as_str())?;
    Device::parse(org, id, &bytes(&v[format!("{prefix}receive_key")]), &bytes(&v[format!("{prefix}sign_key")]))
}

/// A versão que vale agora, com as liberações que esta conta pode ver. Ainda não conferidas.
struct Current {
    number: u32,
    hash: [u8; 32],
    /// (id do computador, liberação).
    grants: Vec<(String, Grant)>,
}

struct Found {
    /// O último número usado, mesmo que o conteúdo tenha sido excluído.
    top: u32,
    current: Option<Current>,
}

fn find(org: &Org, me: &Me, project: &str) -> Result<Found, String> {
    let versions = org.rows(&format!("org_config_versions?select=number,hash,removed_at&project_id=eq.{project}&order=number.desc&limit=50"))?;
    let number = |v: &Value| v["number"].as_u64().unwrap_or(0) as u32;
    let top = versions.first().map(number).unwrap_or(0);
    let Some(v) = versions.iter().find(|v| v["removed_at"].is_null()) else { return Ok(Found { top, current: None }) };
    let n = number(v);
    let rows = org.rows(&format!("org_config_grants?select=*&project_id=eq.{project}&number=eq.{n}&order=created_at&limit=1000"))?;
    let grants = rows.iter().filter_map(|g| Some((str_of(&g["device_id"]), Grant { by: device(&me.org, g, "granter_")?, wrapped: bytes(&g["wrapped"]), signature: bytes(&g["signature"]) }))).collect();
    let hash = bytes(&v["hash"]).try_into().map_err(|_| Refusal::Tampered.text())?;
    Ok(Found { top, current: Some(Current { number: n, hash, grants }) })
}

/// Os computadores e os projetos em que esta conta publica, agora.
fn fresh(org: &Org) -> Result<Value, String> {
    let state = org.rpc("sheepdesk_org_config_state", json!({ "p_org": org.org_id()? }))?;
    Ok(state)
}

/// O id que o banco deu às chaves deste computador.
fn my_id(state: &Value, me: &Me) -> Option<String> {
    list(&state["devices"]).find(|d| device(&me.org, d, "").as_ref() == Some(me.keys.device())).map(|d| str_of(&d["id"]))
}

fn place(me: &Me, project: &str, number: u32) -> Place {
    Place { org: me.org.clone(), project: project.into(), number }
}

/// O conteúdo encriptado. Fica na memória enquanto a tela está aberta, sempre encriptado.
fn download(org: &Org, me: &Me, project: &str, current: &Current) -> Result<Version, String> {
    let key = format!("{} {project} {} {}", me.org, current.number, base64_encode(&current.hash));
    let known = org.configs.lock().unwrap().clone().filter(|(k, _)| *k == key).map(|(_, v)| v);
    let value = match known {
        Some(v) => v,
        None => {
            let v = org.rpc_within("sheepdesk_org_config", json!({ "p_org": me.org, "p_project": project, "p_number": current.number }), Duration::from_secs(90))?;
            if v.is_null() {
                return Err(NOT_RELEASED.into());
            }
            let v = Arc::new(v);
            *org.configs.lock().unwrap() = Some((key, v.clone()));
            v
        }
    };
    let author = device(&me.org, &value["author"], "").ok_or_else(|| Refusal::Tampered.text())?;
    Ok(Version { place: place(me, project, current.number), author, content: bytes(&value["content"]), signature: bytes(&value["signature"]) })
}

/// Um computador que a pessoa ainda precisa confirmar.
#[derive(Debug, PartialEq, Serialize)]
pub struct Confirm {
    pub user: String,
    pub code: String,
}

impl Confirm {
    fn of(d: &Device) -> Confirm {
        Confirm { user: d.user.clone(), code: d.code() }
    }
}

/// O que deu para abrir da versão atual.
pub(super) enum Seen {
    /// Projeto sem configurações.
    Nothing,
    Closed,
    Ask(Confirm),
    Open(Box<Opened>),
}

pub(super) struct Opened {
    pub number: u32,
    pub hash: String,
    pub author: String,
    pub by: String,
    pub package: Package,
    version: Version,
    grant: Grant,
}

fn open(org: &Org, db: &Mutex<Connection>, me: &Me, project: &str, state: &Value, found: &Found) -> Result<Seen, String> {
    let Some(current) = &found.current else { return Ok(Seen::Nothing) };
    let Some(grant) = my_id(state, me).and_then(|id| current.grants.iter().find(|(d, _)| *d == id)).map(|(_, g)| g.clone()) else { return Ok(Seen::Closed) };
    let version = download(org, me, project, current)?;
    let db = db.lock().unwrap();
    match seal::open(&me.keys, &me.trust(&db), &version, &grant) {
        Ok(raw) => Ok(Seen::Open(Box::new(Opened { number: current.number, hash: disk::hex(&version.content), author: version.author.user.clone(), by: grant.by.user.clone(), package: Package::decode(&raw)?, version, grant }))),
        Err(Refusal::Unknown(d)) => Ok(Seen::Ask(Confirm::of(&d))),
        Err(e) => Err(e.text()),
    }
}

pub(super) fn look(org: &Org, db: &Mutex<Connection>, me: &Me, project: &str) -> Result<Seen, String> {
    let (state, found) = (fresh(org)?, find(org, me, project)?);
    open(org, db, me, project, &state, &found)
}

// Pedir e confirmar --------------------------------------------------------------------------------------

/// O nome que a equipe vê ao liberar.
fn computer_name() -> String {
    let name = std::env::var("COMPUTERNAME").ok().or_else(|| std::fs::read_to_string("/etc/hostname").ok()).unwrap_or_default();
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    if name.trim().is_empty() { "SheepDesk".into() } else { name.trim().into() }
}

fn register(org: &Org, me: &Me) -> Result<String, String> {
    let d = me.keys.device();
    let id = org.rpc("sheepdesk_org_add_device", json!({ "p_org": me.org, "p_name": computer_name(), "p_receive_key": base64_encode(d.receive_key()), "p_sign_key": base64_encode(d.sign_key()) }))?;
    Ok(str_of(&id))
}

pub(super) fn request(org: &Org, me: &Me, project: &str) -> Result<(), String> {
    let id = register(org, me)?;
    org.rpc("sheepdesk_org_request_config", json!({ "p_org": me.org, "p_project": project, "p_device": id }))?;
    Ok(())
}

/// A pessoa comparou este código com quem liberou. Só vale para um computador que assinou uma liberação
/// da versão atual deste projeto.
pub(super) fn confirm(org: &Org, db: &Mutex<Connection>, me: &Me, project: &str, code: &str) -> Result<(), String> {
    let found = find(org, me, project)?;
    let by = found.current.iter().flat_map(|c| &c.grants).map(|(_, g)| &g.by).find(|d| d.code() == code).ok_or(MOVED)?;
    me.trust(&db.lock().unwrap()).confirm(by)
}

/// Libera para o computador que pediu. `code`: o que a pessoa comparou; outro computador no lugar é recusado.
/// Devolve quem precisa ser confirmado antes, se quem liberou este computador ainda não foi.
pub(super) fn release(org: &Org, db: &Mutex<Connection>, me: &Me, project: &str, to: &str, code: &str) -> Result<Option<Confirm>, String> {
    let (state, found) = (fresh(org)?, find(org, me, project)?);
    let target = list(&state["devices"]).find(|d| d["id"] == to).and_then(|d| device(&me.org, d, "")).filter(|d| d.code() == code).ok_or(MOVED)?;
    let opened = match open(org, db, me, project, &state, &found)? {
        Seen::Open(o) => o,
        Seen::Ask(c) => return Ok(Some(c)),
        Seen::Closed | Seen::Nothing => return Err(NOT_RELEASED.into()),
    };
    let grant = seal::release(&me.keys, &me.trust(&db.lock().unwrap()), &opened.version, &opened.grant, &target).map_err(|e| e.text())?;
    let by = my_id(&state, me).ok_or(NOT_RELEASED)?;
    org.rpc(
        "sheepdesk_org_release_config",
        json!({ "p_org": me.org, "p_project": project, "p_number": opened.number, "p_device": to, "p_by": by, "p_wrapped": base64_encode(&grant.wrapped), "p_signature": base64_encode(&grant.signature) }),
    )?;
    Ok(None)
}

// Publicar -------------------------------------------------------------------------------------------------

/// Quem já abre a versão atual e pode abrir a próxima.
#[derive(Debug, PartialEq, Serialize)]
pub struct Receiver {
    pub device: String,
    pub user: String,
    pub computer: String,
    pub code: String,
    /// Vazio: entra. `left`: não vê mais o projeto. `unknown`: quem liberou não foi confirmado aqui.
    /// `tampered`: a liberação não confere.
    pub problem: &'static str,
    pub by: Option<Confirm>,
}

fn receivers(db: &Connection, me: &Me, project: &str, state: &Value, found: &Found) -> Vec<(Receiver, Option<Device>)> {
    let Some(current) = &found.current else { return vec![] };
    let place = place(me, project, current.number);
    let mut out = Vec::new();
    for (id, grant) in &current.grants {
        let row = list(&state["devices"]).find(|d| d["id"] == id.as_str());
        let Some((row, d)) = row.and_then(|r| Some((r, device(&me.org, r, "")?))) else { continue };
        if d == *me.keys.device() {
            continue;
        }
        let eligible = list(&state["grants"]).any(|g| g["device_id"] == id.as_str() && g["project_id"] == project && g["eligible"] == true);
        let (problem, by) = match seal::released_to(&me.keys, &me.trust(db), &place, &current.hash, &d, grant) {
            _ if !eligible => ("left", None),
            Ok(()) => ("", None),
            Err(Refusal::Unknown(by)) => ("unknown", Some(Confirm::of(&by))),
            Err(_) => ("tampered", None),
        };
        out.push((Receiver { device: id.clone(), user: d.user.clone(), computer: pack::visible(&str_of(&row["name"])).0, code: d.code(), problem, by }, Some(d).filter(|_| problem.is_empty())));
    }
    out
}

#[derive(Serialize)]
pub struct PublishPlan {
    pub number: u32,
    pub files: Vec<Outgoing>,
    pub personal: Vec<Personal>,
    pub notices: Vec<Notice>,
    /// Estavam na última versão e não estão nesta.
    pub dropped: Vec<String>,
    pub receivers: Vec<Receiver>,
    /// Deu para abrir a última versão e comparar.
    pub compared: bool,
    pub token: String,
}

pub(super) struct Sending {
    pub plan: PublishPlan,
    package: Vec<u8>,
    to: Vec<(String, Device)>,
}

/// O que sairia, para quem. Não envia.
pub(super) fn sending(org: &Org, db: &Mutex<Connection>, me: &Me, project: &str, build: impl FnOnce(Option<&Package>) -> Result<Built, String>, skip: &[String]) -> Result<Sending, String> {
    let (state, found) = (fresh(org)?, find(org, me, project)?);
    if me.trust(&db.lock().unwrap()).last(&me.org, project)?.is_some_and(|n| n > found.top) {
        return Err(Refusal::WentBack.text());
    }
    let last = match open(org, db, me, project, &state, &found)? {
        Seen::Open(o) => Some(o.package),
        _ => None,
    };
    let built = build(last.as_ref())?;
    let package = built.package.encode()?;
    let (all, devices): (Vec<Receiver>, Vec<Option<Device>>) = receivers(&db.lock().unwrap(), me, project, &state, &found).into_iter().unzip();
    let to: Vec<(String, Device)> = all.iter().zip(devices).filter(|(r, _)| !skip.contains(&r.device)).filter_map(|(r, d)| Some((r.device.clone(), d?))).collect();
    let number = found.top + 1;
    let mut parts = vec![number.to_string(), disk::hex(&package)];
    parts.extend(to.iter().map(|(id, d)| format!("{id} {}", d.code())));
    let token = work::token(&parts.iter().map(String::as_str).collect::<Vec<_>>());
    let has = |path: &str| built.package.files.iter().any(|f| f.path == path);
    let plan = PublishPlan {
        number,
        files: disk::outgoing(&built, last.as_ref()),
        dropped: last.iter().flat_map(|l| &l.files).map(|f| f.path.clone()).filter(|p| !has(p)).collect(),
        personal: built.package.personal,
        notices: built.notices,
        receivers: all,
        compared: last.is_some() || found.current.is_none(),
        token,
    };
    Ok(Sending { plan, package, to })
}

pub(super) fn publish(org: &Org, db: &Mutex<Connection>, me: &Me, project: &str, sending: &Sending, seen: &str) -> Result<(), String> {
    if sending.plan.token != seen {
        return Err(MOVED.into());
    }
    let mine = register(org, me)?;
    let devices: Vec<Device> = sending.to.iter().map(|(_, d)| d.clone()).collect();
    let (version, grants) = seal::publish(&me.keys, &place(me, project, sending.plan.number), &sending.package, &devices)?;
    let ids: Vec<Value> = grants
        .iter()
        .map(|(d, g)| {
            let id = sending.to.iter().find(|(_, x)| x == d).map_or(&mine, |(id, _)| id);
            json!({ "device": id, "wrapped": base64_encode(&g.wrapped), "signature": base64_encode(&g.signature) })
        })
        .collect();
    org.rpc_within(
        "sheepdesk_org_publish_config",
        json!({ "p_org": me.org, "p_project": project, "p_device": mine, "p_number": sending.plan.number, "p_content": base64_encode(&version.content), "p_signature": base64_encode(&version.signature), "p_grants": ids }),
        Duration::from_secs(90),
    )?;
    me.trust(&db.lock().unwrap()).saw(&version.place, &seal::hash(&version.content)).map_err(|e| e.text())
}

// O resumo, sem rede -----------------------------------------------------------------------------------------

#[derive(Debug, PartialEq, Serialize)]
pub struct Computer {
    device: String,
    user: String,
    computer: String,
    code: String,
    at: String,
    /// Este computador.
    here: bool,
    /// Ainda vê o projeto.
    eligible: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Summary {
    project: String,
    /// Zero: sem configurações.
    number: u32,
    author: String,
    at: String,
    publishes: bool,
    /// Deste computador: `none`, `requested` ou `released`.
    mine: &'static str,
    requests: Vec<Computer>,
    released: Vec<Computer>,
    /// Arquivos da última gravação que dá para desfazer.
    undo: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Overview {
    /// O código deste computador. Vazio: ele ainda não tem chaves.
    code: String,
    /// Por que o cofre não respondeu.
    vault: String,
    projects: Vec<Summary>,
}

fn overview(state: &Value, org: &str, projects: &[String], keys: Option<&Keys>) -> Vec<Summary> {
    let mine = keys.and_then(|k| list(&state["devices"]).find(|d| device(org, d, "").as_ref() == Some(k.device())).map(|d| str_of(&d["id"])));
    let computer = |id: &str, at: &Value, eligible: bool| {
        let d = list(&state["devices"]).find(|d| d["id"] == id)?;
        let code = device(org, d, "")?.code();
        Some(Computer { device: id.into(), user: str_of(&d["user_id"]), computer: pack::visible(&str_of(&d["name"])).0, code, at: str_of(at), here: mine.as_deref() == Some(id), eligible })
    };
    projects.iter().map(|p| {
        let of = |v: &&Value| v["project_id"] == p.as_str();
        // A mais nova vem primeiro.
        let version = list(&state["versions"]).filter(of).max_by_key(|v| v["number"].as_u64());
        let number = version.and_then(|v| v["number"].as_u64()).unwrap_or(0) as u32;
        let grants: Vec<&Value> = list(&state["grants"]).filter(of).filter(|g| g["number"].as_u64() == Some(number.into())).collect();
        let requests: Vec<&Value> = list(&state["requests"]).filter(of).collect();
        let has = |all: &[&Value]| mine.as_deref().is_some_and(|m| all.iter().any(|x| x["device_id"] == m));
        Summary {
            project: p.clone(),
            number,
            author: version.map(|v| str_of(&v["author_id"])).unwrap_or_default(),
            at: version.map(|v| str_of(&v["created_at"])).unwrap_or_default(),
            publishes: list(&state["publishes"]).any(|x| x == p.as_str()),
            mine: if has(&grants) { "released" } else if has(&requests) { "requested" } else { "none" },
            requests: requests.iter().filter_map(|r| computer(r["device_id"].as_str()?, &r["created_at"], true)).collect(),
            released: grants.iter().filter_map(|g| computer(g["device_id"].as_str()?, &Value::Null, g["eligible"] == true)).collect(),
            undo: vec![],
        }
    }).collect()
}

// Comandos ------------------------------------------------------------------------------------------------------

/// Uma leitura ou uma conta com a rede, com a vez só dela.
async fn turn<T: Send + 'static>(app: State<'_, App>, project: String, f: impl FnOnce(&App, &str) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    blocking(app, move |a| {
        let _turn = a.org.gate.lock().unwrap_or_else(|e| e.into_inner());
        known(&a, &project)?;
        f(&a, &project)
    })
    .await
}

/// O projeto existe no estado lido e o banco tem esta parte.
fn known(a: &App, project: &str) -> Result<(), String> {
    let has = a.org.view.lock().unwrap().snapshot.as_ref().ok_or(SIGNED_OUT)?["configs"].is_object();
    if !has {
        return Err(NEEDS_UPDATE.into());
    }
    if team_projects(a)?.iter().any(|p| p.id == project) { Ok(()) } else { Err(server::text_of("sheepdesk_org:not_found").unwrap_or_default()) }
}

#[tauri::command]
pub async fn org_config_overview(app: State<'_, App>) -> Result<Overview, String> {
    blocking(app, |a| {
        let state = a.org.view.lock().unwrap().snapshot.as_ref().ok_or(SIGNED_OUT)?["configs"].clone();
        let projects: Vec<TeamProject> = team_projects(&a)?;
        // Banco antigo, ou ninguém publica nem publicou: não há por que tocar no cofre.
        if ["publishes", "versions"].iter().all(|k| list(&state[*k]).next().is_none()) {
            return Ok(Overview { code: String::new(), vault: String::new(), projects: vec![] });
        }
        let (server, org, user) = account(&a.org)?;
        let (keys, vault) = match Keys::load(&a.org.secrets, &server, &org, &user) {
            Ok(k) => (k, String::new()),
            Err(e) => (None, e),
        };
        let ids: Vec<String> = projects.iter().map(|p| p.id.clone()).collect();
        let mut all = overview(&state, &org, &ids, keys.as_ref());
        let links: Vec<(String, String)> = projects.into_iter().map(|p| (p.id, p.key)).collect();
        for (s, l) in all.iter_mut().zip(links::local(&a, &links)?) {
            if let Some(id) = l.linked() {
                s.undo = disk::undoable(&a.db.lock().unwrap(), id)?;
            }
        }
        Ok(Overview { code: keys.map(|k| k.device().code()).unwrap_or_default(), vault, projects: all })
    })
    .await
}

#[tauri::command]
pub async fn org_config_request(app: State<'_, App>, project: String) -> Result<Status, String> {
    turn(app, project, |a, p| {
        request(&a.org, &create_me(&a.org)?, p)?;
        a.org.refresh()?;
        Ok(a.org.status())
    })
    .await
}

#[tauri::command]
pub async fn org_config_confirm(app: State<'_, App>, project: String, code: String) -> Result<(), String> {
    turn(app, project, move |a, p| confirm(&a.org, &a.db, &me(&a.org)?, p, &code)).await
}

#[derive(Serialize)]
pub struct Released {
    confirm: Option<Confirm>,
    status: Status,
}

#[tauri::command]
pub async fn org_config_release(app: State<'_, App>, project: String, device: String, code: String) -> Result<Released, String> {
    turn(app, project, move |a, p| {
        let confirm = release(&a.org, &a.db, &me(&a.org)?, p, &device, &code)?;
        a.org.refresh()?;
        Ok(Released { confirm, status: a.org.status() })
    })
    .await
}

/// Tira o pedido ou a liberação de um computador.
#[tauri::command]
pub async fn org_config_revoke(app: State<'_, App>, project: String, device: String) -> Result<Status, String> {
    turn(app, project, move |a, p| {
        a.org.change("sheepdesk_org_revoke_config", json!({ "p_org": a.org.org_id()?, "p_project": p, "p_device": device }))?;
        Ok(a.org.status())
    })
    .await
}

#[tauri::command]
pub async fn org_config_delete(app: State<'_, App>, project: String, number: u32) -> Result<Status, String> {
    turn(app, project, move |a, p| {
        a.org.change("sheepdesk_org_delete_config", json!({ "p_org": a.org.org_id()?, "p_project": p, "p_number": number }))?;
        *a.org.configs.lock().unwrap() = None;
        Ok(a.org.status())
    })
    .await
}

/// Tira um computador desta conta, com os pedidos e as liberações dele.
#[tauri::command]
pub async fn org_config_remove_device(app: State<'_, App>, device: String) -> Result<Status, String> {
    with(app, move |a| a.org.change("sheepdesk_org_remove_device", json!({ "p_org": a.org.org_id()?, "p_device": device })).map(|_| ())).await
}

#[derive(Serialize)]
pub struct Start {
    candidates: Vec<Candidate>,
    /// Os arquivos da versão atual, se este computador a abre.
    last: Vec<String>,
    /// Há uma versão, e este computador não a abre.
    closed: bool,
    confirm: Option<Confirm>,
}

/// O começo de uma publicação: os arquivos que parecem configuração e os da última versão. Nenhum conteúdo.
#[tauri::command]
pub async fn org_config_start(app: State<'_, App>, project: String) -> Result<Start, String> {
    turn(app, project, |a, p| {
        let candidates = disk::candidates(&onboard::place(a, p)?.1)?;
        let me = create_me(&a.org)?;
        let mut start = Start { candidates, last: vec![], closed: false, confirm: None };
        match look(&a.org, &a.db, &me, p)? {
            Seen::Nothing => {}
            Seen::Closed => start.closed = true,
            Seen::Ask(c) => start.confirm = Some(c),
            Seen::Open(o) => start.last = o.package.files.into_iter().map(|f| f.path).collect(),
        }
        Ok(start)
    })
    .await
}

#[derive(Serialize)]
pub struct Loaded {
    path: String,
    source: Option<Source>,
    error: String,
}

/// Os arquivos escolhidos, para a pessoa dizer o que neles é pessoal.
#[tauri::command]
pub async fn org_config_sources(app: State<'_, App>, project: String, paths: Vec<String>) -> Result<Vec<Loaded>, String> {
    turn(app, project, move |a, p| {
        let last = match look(&a.org, &a.db, &me(&a.org)?, p)? {
            Seen::Open(o) => Some(o.package),
            _ => None,
        };
        let location = onboard::place(a, p)?.1;
        Ok(paths.into_iter().take(crate::org::config_files::MAX_FILES).map(|path| match disk::source(&location, &path, last.as_ref()) {
            Ok(s) => Loaded { path, source: Some(s), error: String::new() },
            Err(error) => Loaded { path, source: None, error },
        }).collect())
    })
    .await
}

fn ready(a: &App, me: &Me, p: &str, files: &[Selected], skip: &[String]) -> Result<Sending, String> {
    let location = onboard::place(a, p)?.1;
    sending(&a.org, &a.db, me, p, |last| disk::build(&location, files, last), skip)
}

#[tauri::command]
pub async fn org_config_publish_plan(app: State<'_, App>, project: String, files: Vec<Selected>, skip: Vec<String>) -> Result<PublishPlan, String> {
    turn(app, project, move |a, p| Ok(ready(a, &me(&a.org)?, p, &files, &skip)?.plan)).await
}

#[tauri::command]
pub async fn org_config_publish(app: State<'_, App>, project: String, files: Vec<Selected>, skip: Vec<String>, token: String) -> Result<Status, String> {
    turn(app, project, move |a, p| {
        let me = me(&a.org)?;
        let sending = ready(a, &me, p, &files, &skip)?;
        publish(&a.org, &a.db, &me, p, &sending, &token)?;
        // Quem publicou já tem estes arquivos.
        onboard::applied(a, p, sending.plan.number)?;
        a.org.refresh()?;
        Ok(a.org.status())
    })
    .await
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Pull {
    Confirm(Confirm),
    Open { number: u32, author: String, by: String, personal: Vec<Personal>, files: Vec<Incoming>, token: String },
}

/// Abre a versão atual e compara com a pasta. Sem `choices`, com a sugestão inicial. Não grava.
#[tauri::command]
pub async fn org_config_pull(app: State<'_, App>, project: String, choices: Option<Vec<Choice>>, values: BTreeMap<String, String>) -> Result<Pull, String> {
    turn(app, project, move |a, p| {
        let location = onboard::place(a, p)?.1;
        match look(&a.org, &a.db, &me(&a.org)?, p)? {
            Seen::Nothing | Seen::Closed => Err(NOT_RELEASED.into()),
            Seen::Ask(c) => Ok(Pull::Confirm(c)),
            Seen::Open(o) => {
                let plan = disk::plan(&location, &o.package, &o.hash, choices.as_deref(), &values)?;
                Ok(Pull::Open { number: o.number, author: o.author, by: o.by, personal: o.package.personal, files: plan.files.into_iter().map(|f| f.view).collect(), token: plan.token })
            }
        }
    })
    .await
}

/// Grava o que a prévia mostrou. `hide`: arquivos que o Git deve passar a ignorar nesta máquina.
#[tauri::command]
pub async fn org_config_write(app: State<'_, App>, project: String, choices: Vec<Choice>, values: BTreeMap<String, String>, token: String, hide: Vec<String>) -> Result<Vec<Written>, String> {
    turn(app, project, move |a, p| {
        let (id, location) = onboard::place(a, p)?;
        let Seen::Open(o) = look(&a.org, &a.db, &me(&a.org)?, p)? else { return Err(MOVED.into()) };
        let plan = disk::plan(&location, &o.package, &o.hash, Some(&choices), &values)?;
        let done = disk::write(&a.db.lock().unwrap(), id, &location, &plan, &token, &hide)?;
        // O que ficou de fora de propósito não segura o passo; o que falta preencher, sim.
        if plan.complete() && done.iter().all(|w| w.error.is_empty()) {
            onboard::applied(a, p, o.number)?;
        }
        // O compose lê o .env: o que estava em cache ficou velho.
        a.cache.lock().unwrap().remove(&id);
        alerts::changed(a);
        Ok(done)
    })
    .await
}

/// Desfaz a última gravação. Sem rede.
#[tauri::command]
pub async fn org_config_undo(app: State<'_, App>, project: String) -> Result<Vec<Written>, String> {
    blocking(app, move |a| {
        let (id, location) = onboard::place(&a, &project)?;
        let done = disk::undo(&a.db.lock().unwrap(), id, Path::new(&location.host_dir))?;
        onboard::not_applied(&a, &project)?;
        a.cache.lock().unwrap().remove(&id);
        alerts::changed(&a);
        Ok(done)
    })
    .await
}

#[cfg(test)]
#[path = "configs_tests.rs"]
mod tests;
