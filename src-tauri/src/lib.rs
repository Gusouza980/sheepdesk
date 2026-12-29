// Primeiro: as macros de texto (ts!, tr!, msg!...) valem para os módulos abaixo.
#[macro_use]
mod i18n;
mod agent_skills;
mod ai;
mod ai_history;
mod ai_sessions;
mod ai_usage;
mod appimage;
mod assistant;
mod audit;
mod awake;
mod claude_talk;
mod clone;
mod compose_run;
mod config_io;
mod database;
mod db;
mod digest;
mod docker;
mod doctor;
mod docker_ext;
mod editor;
mod envfile;
mod errors;
mod files;
mod forge_flow;
mod forge_review;
mod git;
mod github;
mod gitlab;
mod harness;
mod health;
mod http;
mod httpclient;
mod infra;
mod investigate;
mod logdirs;
mod logs;
mod migrations;
mod notice;
mod org;
mod profiles;
mod redis;
mod remote;
mod review;
mod routines;
mod runner;
mod sail;
mod scripts;
mod search;
mod secrets;
mod serverdb;
mod servers;
mod setup;
mod skills;
mod snippets;
mod sqlguard;
mod ssh;
mod quick_note;
mod voice;
mod screen;
mod task_images;
mod task_prep;
mod task_queue;
mod quota;
mod task_result;
mod tasks;
mod team_review;
mod terminal;
mod tests_runner;
mod timesheet;
mod tunnels;
mod updates;
mod webhooks;
mod webpush;
mod work;
mod work_clean;
mod work_ship;
mod work_start;
mod work_talk;
mod work_try;

use awake::Awake;
use docker::{Config, Conflict, Container};
use runner::{Location, Runner};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::menu::{MenuBuilder, MenuItem};
use tauri_plugin_dialog::DialogExt;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WindowEvent};
use terminal::Terminals;

/// Resultado em cache da leitura do compose de um projeto.
#[derive(Clone)]
struct Loaded {
    location: Location,
    /// Há arquivo compose na pasta? Sem ele o projeto não usa Docker e nada de container roda.
    has_compose: bool,
    config: Result<Config, String>,
}

impl Loaded {
    /// Para o que só existe com compose: recusa com a mensagem neutra, sem chamar o Docker.
    fn require_compose(&self) -> Result<(), String> {
        docker::require_compose(self.has_compose)
    }
}

#[derive(Clone)]
struct App {
    db: Arc<Mutex<rusqlite::Connection>>,
    cache: Arc<Mutex<HashMap<i64, Loaded>>>,
    terminals: Terminals,
    awake: Awake,
    secrets: secrets::Secrets,
    data_dir: PathBuf,
    /// Reviews e resumos em andamento, com o sinal de cancelamento de cada um.
    jobs: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    /// `compose up` em andamento, por projeto.
    composing: compose_run::Running,
    setup: setup::Setup,
    handle: AppHandle,
    remote: remote::Remote,
    org: org::Org,
    digest: digest::State,
    errors: errors::Watch,
    routines: routines::Watch,
    harness: harness::Talks,
    harness_runs: harness::Runs,
    work_talks: work_talk::WorkTalks,
    task_queue: task_queue::Gate,
    task_prep: task_prep::Prep,
    /// Por que o atalho de anotar não foi ligado. Vazio: está tudo certo.
    note_error: Arc<Mutex<[String; 2]>>,
    note_shot: Arc<Mutex<Option<Result<String, String>>>>,
    note_draft: Arc<Mutex<Option<quick_note::Dictated>>>,
    pub(crate) voice: Arc<voice::Voice>,
}

#[derive(Serialize)]
struct ServiceView {
    name: String,
    image: String,
    state: String,
    ports: Vec<u16>,
    restarts: u32,
    oom_killed: bool,
}

#[derive(Serialize)]
struct ProjectView {
    id: i64,
    name: String,
    path: String,
    env: String,
    services: Vec<ServiceView>,
    error: Option<String>,
    /// Falso quando a pasta não tem compose: o front esconde o que é de container.
    has_compose: bool,
    has_overrides: bool,
    branch: Option<String>,
    port_labels: Vec<db::PortLabel>,
    workspace: String,
}

#[derive(Serialize)]
struct ServiceStat {
    cpu: String,
    mem: String,
    mem_percent: String,
}

#[derive(Serialize)]
struct PortRow {
    port: u16,
    project: String,
    service: String,
    container_id: String,
    container_name: String,
    engine: String,
}

#[derive(Serialize)]
struct Snapshot {
    projects: Vec<ProjectView>,
    ports: Vec<PortRow>,
}

impl App {
    fn project(&self, id: i64) -> Result<db::Project, String> {
        db::get(&self.db.lock().unwrap(), id)
    }

    fn load(&self, project: &db::Project, refresh: bool) -> Result<Loaded, String> {
        if !refresh {
            let hit = self.cache.lock().unwrap().get(&project.id).cloned();
            // Um compose criado (ou apagado) depois vale já: olhar os arquivos é barato.
            if let Some(hit) = hit.filter(|h| h.has_compose == docker::has_compose(&h.location.host_dir)) {
                return Ok(hit);
            }
        }
        let location = runner::resolve(&project.path)?;
        let (has_compose, config) = docker::load_config(&location.host_dir, || {
            let (program, args) = sail::docker(&sail::env(&location), &["compose", "config", "--format", "json"]);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            location.runner.run(Some(&location.exec_dir), program, &args)
        });
        let loaded = Loaded { location, has_compose, config };
        self.cache.lock().unwrap().insert(project.id, loaded.clone());
        Ok(loaded)
    }

    fn snapshot(&self, refresh: bool) -> Result<Snapshot, String> {
        let projects = db::list(&self.db.lock().unwrap())?;
        let mut engines: HashMap<Runner, Result<Vec<Container>, String>> = HashMap::new();
        let mut health_by_engine: HashMap<Runner, HashMap<String, docker::ContainerHealth>> = HashMap::new();
        let mut views = Vec::new();
        let mut owners: HashMap<String, (String, String)> = HashMap::new();

        for p in &projects {
            let port_labels = db::port_labels(&self.db.lock().unwrap(), p.id).unwrap_or_default();
            let mut view = ProjectView {
                id: p.id,
                name: p.name.clone(),
                path: p.path.clone(),
                env: "?".into(),
                services: Vec::new(),
                error: None,
                has_compose: true,
                has_overrides: !p.overrides.is_empty(),
                branch: None,
                port_labels,
                workspace: p.workspace.clone(),
            };
            match self.load(p, refresh) {
                Err(e) => view.error = Some(e),
                Ok(Loaded { location, has_compose, config }) => {
                    view.branch = git::current_branch(&location.host_dir);
                    view.env = match (p.path.trim().chars().nth(1), cfg!(windows)) {
                        (Some(':'), true) => "Windows",
                        (_, true) => "WSL",
                        _ => "Linux",
                    }
                    .into();
                    // Sem compose não há o que listar no Docker, nem erro a mostrar.
                    view.has_compose = has_compose;
                    if !has_compose {
                        // Pasta sumida (movida, apagada, disco desmontado) é erro de verdade.
                        if !std::path::Path::new(&location.host_dir).is_dir() {
                            view.error = Some(tr!("Pasta do projeto não encontrada: {}", "Project folder not found: {}", p.path));
                        }
                        views.push(view);
                        continue;
                    }
                    let containers = engines
                        .entry(location.runner.clone())
                        .or_insert_with(|| {
                            let list = docker::list_containers(&location.runner);
                            self.errors.keep(&location.runner, &list);
                            list
                        });
                    let healths = health_by_engine.entry(location.runner.clone()).or_insert_with(|| match containers {
                        Ok(list) => {
                            let ids: Vec<String> = list.iter().filter(|c| !c.id.is_empty()).map(|c| c.id.clone()).collect();
                            docker::inspect_health(&location.runner, &ids)
                        }
                        Err(_) => HashMap::new(),
                    });
                    let mine: Vec<&Container> = match containers {
                        Ok(list) => list.iter().filter(|c| docker::belongs_to(c, &location)).collect(),
                        Err(e) => {
                            view.error = Some(e.clone());
                            Vec::new()
                        }
                    };
                    // Serviços do compose, mais containers antigos que ainda existam na pasta.
                    let mut services: BTreeMap<String, ServiceView> = BTreeMap::new();
                    match config {
                        Ok(cfg) => {
                            for (name, s) in cfg.services {
                                let ports = s
                                    .ports
                                    .iter()
                                    .filter_map(|x| x.published)
                                    .map(|x| docker::effective_port(&p.overrides, &name, x))
                                    .collect();
                                services.insert(
                                    name.clone(),
                                    ServiceView {
                                        name,
                                        image: if s.image == docker::LOCAL_BUILD { ts!("build local", "local build").into() } else { s.image },
                                        state: "stopped".into(),
                                        ports,
                                        restarts: 0,
                                        oom_killed: false,
                                    },
                                );
                            }
                        }
                        Err(e) => view.error = Some(e),
                    }
                    for c in mine {
                        owners.insert(c.name.clone(), (p.name.clone(), c.service.clone()));
                        let entry = services.entry(c.service.clone()).or_insert_with(|| ServiceView {
                            name: c.service.clone(),
                            image: c.image.clone(),
                            state: "stopped".into(),
                            ports: Vec::new(),
                            restarts: 0,
                            oom_killed: false,
                        });
                        if let Some(h) = healths.get(&c.name) {
                            entry.restarts = entry.restarts.max(h.restarts);
                            entry.oom_killed |= h.oom_killed;
                        }
                        // Com réplicas, basta uma no ar para o serviço contar como rodando.
                        if entry.state != "running" {
                            entry.state = c.state.clone();
                        }
                        if c.state == "running" && !c.ports.is_empty() {
                            entry.ports = c.ports.clone();
                        }
                    }
                    view.services = services.into_values().collect();
                }
            }
            views.push(view);
        }

        let mut distros = Vec::new();
        for (engine, list) in &engines {
            if let Runner::Wsl(distro) = engine {
                distros.push(distro.as_str());
                // Em caso de erro, mantém como está.
                if let Ok(list) = list {
                    self.awake.set(distro, list.iter().any(|c| c.state == "running"));
                }
            }
        }
        self.awake.retain(&distros);

        let mut ports = Vec::new();
        for (runner, list) in &engines {
            let Ok(list) = list else { continue };
            let engine = match runner {
                Runner::Native => String::new(),
                Runner::Wsl(distro) => distro.clone(),
            };
            for c in list.iter().filter(|c| c.state == "running") {
                let (project, service) = owners
                    .get(&c.name)
                    .cloned()
                    .unwrap_or_else(|| (if c.project.is_empty() { "—".into() } else { c.project.clone() }, c.name.clone()));
                for port in &c.ports {
                    ports.push(PortRow {
                        port: *port,
                        project: project.clone(),
                        service: service.clone(),
                        container_id: c.id.clone(),
                        container_name: c.name.clone(),
                        engine: engine.clone(),
                    });
                }
            }
        }
        ports.sort_by_key(|p| p.port);
        Ok(Snapshot { projects: views, ports })
    }

    fn compose(&self, project: &db::Project, loaded: &Loaded, rest: &[&str]) -> Result<String, String> {
        loaded.require_compose()?;
        let config = loaded.config.clone()?;
        let (mut args, input) = docker::compose_args(&loaded.location, &config, &project.overrides)?;
        args.extend(rest.iter().map(|s| s.to_string()));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let (program, args) = sail::docker(&sail::env(&loaded.location), &args);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        loaded.location.runner.run_with_input(Some(&loaded.location.exec_dir), program, &args, input.as_deref())
    }

    /// Como `compose`, mas emite a saída em `compose-progress` e pode ser cancelado.
    fn compose_live(&self, project: &db::Project, loaded: &Loaded, rest: &[&str], observer: &dyn Fn(&[String])) -> Result<(), String> {
        loaded.require_compose()?;
        let config = loaded.config.clone()?;
        let (mut args, input) = docker::compose_args(&loaded.location, &config, &project.overrides)?;
        args.extend(rest.iter().map(|s| s.to_string()));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let (program, args) = sail::docker(&sail::env(&loaded.location), &args);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let cmd = loaded.location.runner.build(Some(&loaded.location.exec_dir), program, &args);
        compose_run::run(&self.composing, project.id, cmd, input.as_deref(), |progress| {
            observer(&progress.lines);
            let _ = self.handle.emit("compose-progress", progress);
        })
    }

    /// Pasta de um projeto que usa Docker; sem compose, recusa sem chamar o Docker.
    fn compose_location(&self, id: i64) -> Result<Location, String> {
        let loaded = self.load(&self.project(id)?, false)?;
        loaded.require_compose()?;
        Ok(loaded.location)
    }

    fn repo(&self, id: i64) -> Result<git::Repo, String> {
        let location = self.load(&self.project(id)?, false)?.location;
        git::locate(&location)?.at_root()?.ok_or_else(|| ts!("A pasta não é um repositório Git", "The folder is not a Git repository").into())
    }

    /// O que instalar ou migrar em um projeto depois de um pull ou troca de branch.
    fn updates(&self, project: &db::Project) -> Result<Vec<updates::Update>, String> {
        let loaded = self.load(project, false)?;
        let host = &loaded.location.host_dir;
        let Some(head) = git::head_commit(host) else { return Ok(Vec::new()) };
        let current = updates::scan(host);
        let pending = {
            let db = self.db.lock().unwrap();
            let (state, pending) = updates::compare(updates::load(&db, project.id)?.as_ref(), &head, &current);
            if let Some(state) = state {
                updates::store(&db, project.id, &state)?;
            }
            pending
        };
        if pending.is_empty() {
            return Ok(Vec::new());
        }
        let services: Vec<String> = loaded.config.map(|c| c.services.keys().cloned().collect()).unwrap_or_default();
        let sail = sail::app_service(host, &services);
        Ok(pending.iter().filter_map(|key| updates::describe(key, &services, sail.as_deref())).collect())
    }

    /// Dá uma sugestão por resolvida.
    fn accept_update(&self, id: i64, key: &str) -> Result<(), String> {
        let host = self.load(&self.project(id)?, false)?.location.host_dir;
        let mut current = updates::scan(&host);
        let db = self.db.lock().unwrap();
        if let (Some(mut state), Some(items)) = (updates::load(&db, id)?, current.remove(key)) {
            state.files.insert(key.to_string(), items);
            updates::store(&db, id, &state)?;
        }
        Ok(())
    }

    /// Atualiza a lista de commits da tarefa; sem a branch, mantém o que já estava guardado.
    /// O trabalho avançou: o cartão da tarefa vai junto, se a pessoa deixou e não o moveu.
    fn card_goes(&self, id: &str, to: i64) {
        let task = {
            let db = self.db.lock().unwrap();
            if !work_talk::card_goes(&db, id, to, now()).unwrap_or(false) {
                return;
            }
            ai_sessions::get_session(&db, id).ok().and_then(|s| s.task_id)
        };
        if let Some(task) = task.filter(|_| to == tasks::DONE) {
            let _ = self.refresh_commits(task);
        }
        let _ = self.handle.emit("tasks-changed", ());
    }

    fn refresh_commits(&self, task: i64) -> Result<(), String> {
        let (project, branch) = tasks::branch_of(&self.db.lock().unwrap(), task)?;
        let Some((branch, base)) = branch else { return Ok(()) };
        let commits = self.repo(project)?.between(&base, &branch)?;
        tasks::set_commits(&self.db.lock().unwrap(), task, &commits)
    }

    /// Sobe o projeto (ou um serviço). Se houver porta ocupada, não sobe e devolve os conflitos.
    fn up(&self, id: i64, service: Option<String>) -> Result<Vec<Conflict>, String> {
        self.up_observed(id, service, &|_| {})
    }

    fn up_observed(&self, id: i64, service: Option<String>, observer: &dyn Fn(&[String])) -> Result<Vec<Conflict>, String> {
        let project = self.project(id)?;
        let loaded = self.load(&project, true)?;
        loaded.require_compose()?;
        let config = loaded.config.clone()?;
        let wanted: Vec<String> = match &service {
            Some(s) => vec![s.clone()],
            None => config.services.keys().cloned().collect(),
        };
        let containers = docker::list_containers(&loaded.location.runner)?;
        let conflicts = docker::find_conflicts(&loaded.location, &config, &project.overrides, &wanted, &containers);
        if conflicts.is_empty() {
            let mut args = vec!["up", "-d"];
            args.extend(service.as_deref());
            self.compose_live(&project, &loaded, &args, observer)?;
        }
        Ok(conflicts)
    }
}

/// Comandos do Docker demoram; rodam fora da thread da interface.
async fn blocking<T: Send + 'static>(
    app: State<'_, App>,
    work: impl FnOnce(App) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let app = app.inner().clone();
    tauri::async_runtime::spawn_blocking(move || work(app)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn snapshot(handle: AppHandle, app: State<'_, App>, refresh: bool) -> Result<Snapshot, String> {
    let snap = blocking(app, move |a| a.snapshot(refresh)).await?;
    refresh_tray_menu(&handle, &snap);
    Ok(snap)
}

#[tauri::command]
async fn add_project(app: State<'_, App>, name: String, path: String) -> Result<i64, String> {
    blocking(app, move |a| {
        let (name, path) = (name.trim(), path.trim());
        if name.is_empty() {
            return Err(ts!("Informe o nome do projeto", "Enter the project name").into());
        }
        let location = runner::resolve(path)?;
        if !std::path::Path::new(&location.host_dir).is_dir() {
            return Err(ts!("Pasta não encontrada", "Folder not found").into());
        }
        db::add(&a.db.lock().unwrap(), name, path)
    })
    .await
}

#[tauri::command]
async fn remove_project(app: State<'_, App>, id: i64) -> Result<(), String> {
    blocking(app, move |a| {
        a.cache.lock().unwrap().remove(&id);
        a.remote.digest_forget_project(id);
        a.harness.cancel_project(id);
        a.work_talks.cancel_project(id);
        a.harness_runs.stop(id);
        a.setup.stop(id);
        let db = a.db.lock().unwrap();
        db::remove(&db, id)?;
        task_images::sweep(&a.data_dir, &db);
        errors::drop_tasks(&db)?;
        a.routines.drop_stale(&db);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn up(app: State<'_, App>, id: i64, service: Option<String>) -> Result<Vec<Conflict>, String> {
    blocking(app, move |a| a.up(id, service)).await
}

#[tauri::command]
fn compose_cancel(app: State<'_, App>, id: i64) {
    app.composing.cancel(id);
}

#[tauri::command]
async fn down(app: State<'_, App>, id: i64) -> Result<(), String> {
    blocking(app, move |a| {
        let project = a.project(id)?;
        let loaded = a.load(&project, true)?;
        a.compose(&project, &loaded, &["down"]).map(|_| ())
    })
    .await
}

#[tauri::command]
async fn stop_service(app: State<'_, App>, id: i64, service: String) -> Result<(), String> {
    blocking(app, move |a| {
        let project = a.project(id)?;
        let loaded = a.load(&project, false)?;
        a.compose(&project, &loaded, &["stop", &service]).map(|_| ())
    })
    .await
}

#[tauri::command]
async fn stop_container(app: State<'_, App>, id: i64, container_id: String) -> Result<(), String> {
    blocking(app, move |a| {
        let location = a.compose_location(id)?;
        location.runner.run(None, "docker", &["stop", &container_id]).map(|_| ())
    })
    .await
}

#[tauri::command]
async fn stop_port_container(app: State<'_, App>, container_id: String, engine: String) -> Result<(), String> {
    blocking(app, move |_| {
        let id = container_id.trim();
        if id.is_empty() || id.starts_with('-') {
            return Err(ts!("Container inválido", "Invalid container").into());
        }
        let runner = if engine.is_empty() { Runner::Native } else { Runner::Wsl(engine) };
        runner.run(None, "docker", &["stop", id]).map(|_| ())
    })
    .await
}

#[tauri::command]
async fn restart_service(app: State<'_, App>, id: i64, service: String) -> Result<(), String> {
    blocking(app, move |a| {
        let project = a.project(id)?;
        let loaded = a.load(&project, false)?;
        a.compose(&project, &loaded, &["restart", &service]).map(|_| ())
    })
    .await
}

#[tauri::command]
async fn rebuild_service(app: State<'_, App>, id: i64, service: String) -> Result<(), String> {
    blocking(app, move |a| {
        let project = a.project(id)?;
        let loaded = a.load(&project, true)?;
        a.compose_live(&project, &loaded, &["up", "-d", "--build", "--no-deps", &service], &|_| {})
    })
    .await
}

#[tauri::command]
async fn docker_stats(app: State<'_, App>) -> Result<HashMap<String, ServiceStat>, String> {
    blocking(app, move |a| {
        let projects = db::list(&a.db.lock().unwrap())?;
        let mut by_runner: HashMap<Runner, Vec<(i64, Location)>> = HashMap::new();
        for p in &projects {
            // Projeto sem compose não tem containers: nem entra na consulta.
            if let Some(loaded) = a.load(p, false).ok().filter(|l| l.has_compose) {
                by_runner.entry(loaded.location.runner.clone()).or_default().push((p.id, loaded.location));
            }
        }
        let mut out = HashMap::new();
        for (runner, locs) in by_runner {
            let Ok(containers) = docker::list_containers(&runner) else { continue };
            let Ok(stats) = docker::stats(&runner) else { continue };
            let mut by_name: HashMap<String, (i64, String)> = HashMap::new();
            for c in containers.into_iter().filter(|c| c.state == "running") {
                for (pid, loc) in &locs {
                    if docker::belongs_to(&c, loc) {
                        by_name.insert(c.name.clone(), (*pid, c.service.clone()));
                        break;
                    }
                }
            }
            for s in stats {
                if let Some((pid, service)) = by_name.get(&s.name) {
                    out.insert(
                        format!("{pid}:{service}"),
                        ServiceStat { cpu: s.cpu_percent, mem: s.mem_usage, mem_percent: s.mem_percent },
                    );
                }
            }
        }
        Ok(out)
    })
    .await
}

fn pick_runner(a: &App, engine: Option<String>) -> Result<Runner, String> {
    if let Some(e) = engine {
        return Ok(if e.trim().is_empty() { Runner::Native } else { Runner::Wsl(e) });
    }
    let projects = db::list(&a.db.lock().unwrap())?;
    for p in &projects {
        if let Ok(loaded) = a.load(p, false) {
            return Ok(loaded.location.runner);
        }
    }
    if cfg!(windows) && !runner::has_native_docker() {
        return Ok(Runner::Wsl(runner::default_distro()?));
    }
    Ok(Runner::Native)
}

#[tauri::command]
async fn docker_disk_usage(app: State<'_, App>, engine: Option<String>) -> Result<Vec<docker::DiskRow>, String> {
    blocking(app, move |a| docker::disk_usage(&pick_runner(&a, engine)?)).await
}

#[tauri::command]
async fn docker_prune(app: State<'_, App>, target: String, engine: Option<String>) -> Result<String, String> {
    blocking(app, move |a| docker::prune(&pick_runner(&a, engine)?, &target)).await
}

#[tauri::command]
async fn set_port_label(
    app: State<'_, App>,
    id: i64,
    port: u16,
    label: String,
    path: String,
) -> Result<Vec<db::PortLabel>, String> {
    with_db(app, move |db| db::set_port_label(db, id, port, &label, &path)).await
}

#[tauri::command]
async fn list_project_scripts(app: State<'_, App>, id: i64) -> Result<Vec<scripts::ProjectScript>, String> {
    blocking(app, move |a| {
        let loaded = a.load(&a.project(id)?, false)?;
        let services: Vec<String> = loaded.config.map(|c| c.services.keys().cloned().collect()).unwrap_or_default();
        let sail = sail::app_service(&loaded.location.host_dir, &services);
        Ok(scripts::detect(std::path::Path::new(&loaded.location.host_dir), sail.as_deref()))
    })
    .await
}

#[tauri::command]
async fn change_port(app: State<'_, App>, id: i64, service: String, from: u16, to: u16) -> Result<(), String> {
    blocking(app, move |a| {
        let project = a.project(id)?;
        let mut overrides = project.overrides.clone();
        let map = overrides.entry(service).or_default();
        // `from` pode já ser uma porta trocada antes; a chave é sempre a original do compose.
        let original = map.iter().find(|(_, v)| **v == from).map(|(k, _)| *k).unwrap_or(from);
        map.insert(original, to);
        db::set_overrides(&a.db.lock().unwrap(), id, &overrides)
    })
    .await
}

#[tauri::command]
async fn reset_ports(app: State<'_, App>, id: i64) -> Result<(), String> {
    blocking(app, move |a| db::set_overrides(&a.db.lock().unwrap(), id, &Default::default())).await
}

/// `None` quando a pasta do projeto não é um repositório.
#[tauri::command]
async fn git_status(app: State<'_, App>, id: i64) -> Result<Option<git::Status>, String> {
    blocking(app, move |a| {
        let location = a.load(&a.project(id)?, false)?.location;
        let Some(repo) = git::locate(&location)?.at_root()? else { return Ok(None) };
        let mut status = repo.status()?;
        status.locked_branches = db::locked_branches(&a.db.lock().unwrap(), id)?;
        Ok(Some(status))
    })
    .await
}

#[tauri::command]
async fn git_log(app: State<'_, App>, id: i64, skip: u32, limit: u32) -> Result<git::LogPage, String> {
    blocking(app, move |a| a.repo(id)?.log_page(skip, limit)).await
}

#[tauri::command]
async fn git_toggle_branch_lock(app: State<'_, App>, id: i64, name: String, locked: bool) -> Result<Vec<String>, String> {
    with_db(app, move |db| db::set_branch_lock(db, id, &name, locked)).await
}

#[tauri::command]
async fn git_delete_branches(
    app: State<'_, App>,
    id: i64,
    branches: Vec<git::BranchTarget>,
    force: bool,
) -> Result<String, String> {
    blocking(app, move |a| {
        if branches.is_empty() {
            return Ok(String::new());
        }
        let locked: HashSet<String> = db::locked_branches(&a.db.lock().unwrap(), id)?.into_iter().collect();
        let repo = a.repo(id)?;
        let current = repo.status()?.head.branch;
        for b in &branches {
            let short = git::short_name(&b.name, b.remote);
            if locked.contains(short) {
                return Err(tr!("A branch `{}` está protegida por lock e não pode ser removida.", "The branch `{}` is locked and cannot be removed.", b.name));
            }
            if !b.remote && b.name == current {
                return Err(tr!("Não é possível remover a branch atual (`{}`).", "Cannot remove the current branch (`{}`).", b.name));
            }
        }
        let mut removed = 0usize;
        let mut failures = Vec::new();
        for b in branches {
            match repo.delete_branch(&b.name, b.remote, force) {
                Ok(()) => removed += 1,
                Err(e) => failures.push(format!("{}: {e}", b.name)),
            }
        }
        if failures.is_empty() {
            Ok(tr!("{removed} branch(es) removida(s).", "{removed} branch(es) removed."))
        } else {
            Err(tr!("Removidas: {removed}. Falhas:\n{}", "Removed: {removed}. Failures:\n{}", failures.join("\n")))
        }
    })
    .await
}

#[tauri::command]
async fn git_merged_branches(app: State<'_, App>, id: i64, include_remote: bool) -> Result<Vec<git::Branch>, String> {
    blocking(app, move |a| {
        let locked: HashSet<String> = db::locked_branches(&a.db.lock().unwrap(), id)?.into_iter().collect();
        let repo = a.repo(id)?;
        let current = repo.status()?.head.branch;
        let merged = repo.merged_branches(include_remote)?;
        Ok(merged
            .into_iter()
            .filter(|b| {
                let short = git::short_name(&b.name, b.remote);
                !locked.contains(short) && short != current
            })
            .collect())
    })
    .await
}

#[tauri::command]
async fn git_stashes(app: State<'_, App>, id: i64) -> Result<Vec<git::StashEntry>, String> {
    blocking(app, move |a| a.repo(id)?.stash_list()).await
}

#[tauri::command]
async fn git_stash_save(app: State<'_, App>, id: i64, message: String, include_untracked: bool) -> Result<String, String> {
    blocking(app, move |a| a.repo(id)?.stash_save(&message, include_untracked)).await
}

#[tauri::command]
async fn git_stash_diff(app: State<'_, App>, id: i64, stash_ref: String) -> Result<String, String> {
    blocking(app, move |a| a.repo(id)?.stash_diff(&stash_ref)).await
}

#[tauri::command]
async fn git_stash_action(app: State<'_, App>, id: i64, stash_ref: String, action: String) -> Result<String, String> {
    blocking(app, move |a| a.repo(id)?.stash_action(&stash_ref, &action)).await
}

#[tauri::command]
async fn git_commit_detail(app: State<'_, App>, id: i64, hash: String) -> Result<git::CommitDetail, String> {
    blocking(app, move |a| a.repo(id)?.commit_detail(&hash)).await
}

#[tauri::command]
async fn git_commit_diff(app: State<'_, App>, id: i64, hash: String, path: String) -> Result<String, String> {
    blocking(app, move |a| a.repo(id)?.commit_file_diff(&hash, &path)).await
}

#[tauri::command]
async fn git_commit_action(app: State<'_, App>, id: i64, hash: String, action: String) -> Result<String, String> {
    blocking(app, move |a| a.repo(id)?.commit_action(&hash, &action)).await
}

#[tauri::command]
async fn git_worktrees(app: State<'_, App>, id: i64) -> Result<Vec<git::Worktree>, String> {
    blocking(app, move |a| a.repo(id)?.worktree_list()).await
}

#[tauri::command]
async fn git_worktree_add(
    app: State<'_, App>,
    id: i64,
    path: String,
    branch: String,
    create_branch: bool,
    base: Option<String>,
) -> Result<(), String> {
    blocking(app, move |a| a.repo(id)?.worktree_add(&path, &branch, create_branch, base.as_deref())).await
}

#[tauri::command]
async fn git_worktree_remove(app: State<'_, App>, id: i64, path: String, force: bool) -> Result<(), String> {
    blocking(app, move |a| a.repo(id)?.worktree_remove(&path, force)).await
}

#[tauri::command]
async fn git_stage(app: State<'_, App>, id: i64, paths: Vec<String>, staged: bool) -> Result<(), String> {
    blocking(app, move |a| {
        let repo = a.repo(id)?;
        if staged { repo.stage(&paths) } else { repo.unstage(&paths) }
    })
    .await
}

#[tauri::command]
async fn git_diff(
    app: State<'_, App>,
    id: i64,
    path: String,
    orig: Option<String>,
    staged: bool,
    untracked: bool,
    full: bool,
) -> Result<String, String> {
    blocking(app, move |a| a.repo(id)?.diff(&path, orig.as_deref(), staged, untracked, full)).await
}

#[tauri::command]
async fn git_line_counts(app: State<'_, App>, id: i64) -> Result<HashMap<String, (u32, u32)>, String> {
    blocking(app, move |a| a.repo(id)?.line_counts()).await
}

#[tauri::command]
async fn git_commit(app: State<'_, App>, id: i64, message: String) -> Result<(), String> {
    blocking(app, move |a| a.repo(id)?.commit(&message)).await
}

#[tauri::command]
async fn git_sync(app: State<'_, App>, id: i64, action: String) -> Result<String, String> {
    blocking(app, move |a| {
        let repo = a.repo(id)?;
        match action.as_str() {
            "fetch" => repo.fetch(),
            "pull" => repo.pull(),
            "push" => repo.push(),
            other => Err(tr!("Ação desconhecida: {other}", "Unknown action: {other}")),
        }
    })
    .await
}

#[tauri::command]
async fn git_switch(app: State<'_, App>, id: i64, name: String, remote: bool) -> Result<(), String> {
    blocking(app, move |a| a.repo(id)?.switch(&name, remote)).await
}

#[tauri::command]
async fn git_create_branch(app: State<'_, App>, id: i64, name: String, base: String) -> Result<(), String> {
    blocking(app, move |a| a.repo(id)?.create_branch(name.trim(), &base)).await
}

#[tauri::command]
async fn list_editors(app: State<'_, App>) -> Result<Vec<editor::Editor>, String> {
    blocking(app, |_| Ok(editor::available())).await
}

#[tauri::command]
async fn open_editor(app: State<'_, App>, id: i64, editor: String) -> Result<(), String> {
    blocking(app, move |a| editor::open(&a.load(&a.project(id)?, false)?.location, &editor)).await
}

#[tauri::command]
async fn open_editor_at(
    app: State<'_, App>,
    id: i64,
    rel_path: String,
    line: u32,
    editor_id: Option<String>,
) -> Result<(), String> {
    blocking(app, move |a| {
        let loc = a.load(&a.project(id)?, false)?.location;
        editor::open_file_at(&loc, editor_id.as_deref(), &rel_path, line)
    })
    .await
}

#[tauri::command]
async fn list_commands(app: State<'_, App>, id: i64) -> Result<Vec<db::SavedCommand>, String> {
    blocking(app, move |a| db::commands(&a.db.lock().unwrap(), id)).await
}

#[tauri::command]
async fn add_command(
    app: State<'_, App>,
    id: i64,
    label: String,
    command: String,
    shell: String,
    service: Option<String>,
) -> Result<(), String> {
    blocking(app, move |a| {
        let (label, command) = (label.trim(), command.trim());
        if command.is_empty() {
            return Err(ts!("Informe o comando", "Enter the command").into());
        }
        let label = if label.is_empty() { command } else { label };
        db::add_command(&a.db.lock().unwrap(), id, label, command, &shell, service.as_deref())
    })
    .await
}

#[tauri::command]
async fn remove_command(app: State<'_, App>, command_id: i64) -> Result<(), String> {
    blocking(app, move |a| db::remove_command(&a.db.lock().unwrap(), command_id)).await
}

#[tauri::command]
async fn term_open(
    app: State<'_, App>,
    id: i64,
    shell: String,
    service: Option<String>,
    cwd: Option<String>,
    work: Option<String>,
    cols: u16,
    rows: u16,
    on_output: Channel<InvokeResponseBody>,
) -> Result<u32, String> {
    blocking(app, move |a| {
        if let Some(work) = &work {
            if a.work_talks.active(work) {
                return Err(ai_sessions::working());
            }
            let s = ai_sessions::get_session(&a.db.lock().unwrap(), work)?;
            if a.repo(s.project_id).is_ok_and(|r| ai_sessions::at_home(&r, &s.worktree_path)) {
                work_start::free(&a, s.project_id, work)?;
            }
        }
        let location = match cwd.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            Some(dir) => {
                if cfg!(windows) && dir.starts_with('/') {
                    let fallback_runner = if id > 0 {
                        a.load(&a.project(id)?, false)?.location.runner
                    } else {
                        Runner::Wsl(runner::default_distro()?)
                    };
                    Location {
                        runner: fallback_runner,
                        host_dir: dir.to_string(),
                        exec_dir: dir.to_string(),
                    }
                } else {
                    runner::resolve(dir)?
                }
            }
            // Terminais gerais (id negativo) não pertencem a um projeto: começam na pasta do usuário.
            None if id < 0 => {
                let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                    .map_err(|_| ts!("Não foi possível descobrir a pasta do usuário", "Could not find the user folder").to_string())?;
                runner::resolve(&home)?
            }
            None => a.load(&a.project(id)?, false)?.location,
        };
        if shell == "container" {
            docker::require_compose(docker::has_compose(&location.host_dir))?;
        }
        let env = if shell == "container" { sail::env(&location) } else { Vec::new() };
        let spec = terminal::spec(&location, &shell, service.as_deref(), &env, runner::default_distro)?;
        a.terminals.open(spec, work, cols, rows, on_output)
    })
    .await
}

#[tauri::command]
async fn term_write(app: State<'_, App>, term: u32, data: String) -> Result<(), String> {
    blocking(app, move |a| a.terminals.write(term, &data)).await
}

#[tauri::command]
fn term_resize(app: State<'_, App>, term: u32, cols: u16, rows: u16) {
    app.terminals.resize(term, cols, rows);
}

#[tauri::command]
fn term_close(app: State<'_, App>, term: u32) {
    app.terminals.close(term);
}

/// Chamado quando a interface carrega: sessões de uma página anterior ficariam órfãs.
#[tauri::command]
fn term_close_all(app: State<'_, App>) {
    app.terminals.close_all();
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Executa uma operação de tarefas com o banco travado.
async fn with_db<T: Send + 'static>(
    app: State<'_, App>,
    work: impl FnOnce(&rusqlite::Connection) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    blocking(app, move |a| work(&a.db.lock().unwrap())).await
}

#[tauri::command]
async fn list_tasks(app: State<'_, App>) -> Result<Vec<tasks::Task>, String> {
    with_db(app, tasks::list).await
}

#[tauri::command]
async fn add_task(
    app: State<'_, App>,
    project_id: i64,
    title: String,
    notes: Option<String>,
    due_date: Option<String>,
) -> Result<i64, String> {
    with_db(app, move |db| tasks::add(db, project_id, &title, notes.as_deref().unwrap_or(""), due_date.as_deref())).await
}

#[tauri::command]
async fn update_task(
    app: State<'_, App>,
    id: i64,
    project_id: i64,
    title: String,
    notes: String,
    due_date: Option<String>,
) -> Result<(), String> {
    with_db(app, move |db| tasks::update(db, id, project_id, &title, &notes, due_date.as_deref())).await
}

#[tauri::command]
async fn move_task(app: State<'_, App>, id: i64, status: i64, before: Option<i64>) -> Result<(), String> {
    blocking(app, move |a| {
        tasks::move_to(&a.db.lock().unwrap(), id, status, before, now())?;
        if status == tasks::DONE {
            // A conclusão vale mesmo que o git falhe.
            let _ = a.refresh_commits(id);
        }
        Ok(())
    })
    .await
}

#[tauri::command]
async fn start_task_branch(app: State<'_, App>, id: i64, name: String, base: String) -> Result<(), String> {
    blocking(app, move |a| {
        let (project, _) = tasks::branch_of(&a.db.lock().unwrap(), id)?;
        let (repo, name) = (a.repo(project)?, name.trim());
        let start = repo.rev(&base)?;
        repo.create_branch(name, &base)?;
        let db = a.db.lock().unwrap();
        tasks::set_branch(&db, id, name, &start)?;
        tasks::start_timer(&db, id, now())
    })
    .await
}

/// Atualiza os commits guardados; a lista volta junto com as tarefas.
#[tauri::command]
async fn refresh_task_commits(app: State<'_, App>, id: i64) -> Result<(), String> {
    blocking(app, move |a| a.refresh_commits(id)).await
}

#[tauri::command]
async fn all_updates(app: State<'_, App>) -> Result<HashMap<i64, Vec<updates::Update>>, String> {
    blocking(app, |a| {
        let projects = db::list(&a.db.lock().unwrap())?;
        // Um projeto com problema não esconde os avisos dos outros.
        Ok(projects
            .iter()
            .filter_map(|p| a.updates(p).ok().filter(|u| !u.is_empty()).map(|u| (p.id, u)))
            .collect())
    })
    .await
}

#[tauri::command]
async fn accept_update(app: State<'_, App>, id: i64, key: String) -> Result<(), String> {
    blocking(app, move |a| a.accept_update(id, &key)).await
}

#[tauri::command]
async fn list_profiles(app: State<'_, App>) -> Result<Vec<profiles::Profile>, String> {
    with_db(app, profiles::list).await
}

#[tauri::command]
async fn save_profile(
    app: State<'_, App>,
    id: Option<i64>,
    name: String,
    projects: Vec<i64>,
    scripts: Option<Vec<profiles::ProfileScript>>,
    wait_health: Option<bool>,
    boot_timeout_secs: Option<u32>,
) -> Result<(), String> {
    let scripts = scripts.unwrap_or_default();
    let wait = wait_health.unwrap_or(false);
    let timeout = boot_timeout_secs.unwrap_or(45);
    with_db(app, move |db| profiles::save_stack(db, id, &name, &projects, &scripts, wait, timeout)).await
}

#[tauri::command]
async fn wait_project_ready(app: State<'_, App>, id: i64, timeout_secs: Option<u32>) -> Result<bool, String> {
    blocking(app, move |a| {
        let timeout = std::time::Duration::from_secs(u64::from(timeout_secs.unwrap_or(45).clamp(5, 300)));
        let started = std::time::Instant::now();
        let project = a.project(id)?;
        let loaded = a.load(&project, false)?;
        let checks = {
            let db = a.db.lock().unwrap();
            health::list(&db, Some(id)).unwrap_or_default()
        };

        loop {
            // Sem compose não há container a esperar: valem só os healthchecks.
            let containers_ok = !loaded.has_compose || match docker::list_containers(&loaded.location.runner) {
                Ok(list) => {
                    let mine: Vec<_> = list.iter().filter(|c| docker::belongs_to(c, &loaded.location)).collect();
                    !mine.is_empty() && mine.iter().all(|c| c.state == "running")
                }
                Err(_) => false,
            };
            let health_ok = if checks.is_empty() {
                true
            } else {
                checks.iter().all(|c| health::probe(c).ok)
            };
            if containers_ok && health_ok {
                return Ok(true);
            }
            if started.elapsed() >= timeout {
                return Ok(false);
            }
            std::thread::sleep(std::time::Duration::from_millis(1200));
        }
    })
    .await
}

#[tauri::command]
async fn list_workspaces(app: State<'_, App>) -> Result<Vec<db::Workspace>, String> {
    with_db(app, db::list_workspaces).await
}

#[tauri::command]
async fn save_workspace(app: State<'_, App>, name: String, color: String) -> Result<Vec<db::Workspace>, String> {
    with_db(app, move |db| db::save_workspace(db, &name, &color)).await
}

#[tauri::command]
async fn delete_workspace(app: State<'_, App>, name: String) -> Result<Vec<db::Workspace>, String> {
    with_db(app, move |db| db::delete_workspace(db, &name)).await
}

#[tauri::command]
async fn set_project_workspace(app: State<'_, App>, id: i64, workspace: String) -> Result<(), String> {
    with_db(app, move |db| db::set_project_workspace(db, id, &workspace)).await
}

#[tauri::command]
async fn delete_profile(app: State<'_, App>, id: i64) -> Result<(), String> {
    with_db(app, move |db| profiles::delete(db, id)).await
}

#[tauri::command]
async fn delete_task(app: State<'_, App>, id: i64) -> Result<(), String> {
    blocking(app, move |a| {
        let db = a.db.lock().unwrap();
        tasks::delete(&db, id)?;
        errors::drop_tasks(&db)?;
        task_images::forget(&a.data_dir, id);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn start_timer(app: State<'_, App>, id: i64) -> Result<(), String> {
    with_db(app, move |db| tasks::start_timer(db, id, now())).await
}

#[tauri::command]
async fn stop_timer(app: State<'_, App>) -> Result<(), String> {
    with_db(app, |db| tasks::stop_timer(db, now())).await
}

#[tauri::command]
async fn time_by_day(app: State<'_, App>, bounds: Vec<i64>) -> Result<Vec<tasks::DayTime>, String> {
    with_db(app, move |db| tasks::time_by_day(db, &bounds, now())).await
}

#[tauri::command]
async fn set_task_time(app: State<'_, App>, id: i64, seconds: i64) -> Result<(), String> {
    with_db(app, move |db| tasks::set_time(db, id, seconds, now())).await
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// O que o menu da bandeja mostra, guardado para refazê-lo quando o idioma muda.
#[derive(Clone, Default, PartialEq)]
struct TrayState {
    projects: Vec<TrayProject>,
    ports: usize,
}

#[derive(Clone, PartialEq)]
struct TrayProject {
    id: i64,
    name: String,
    up: usize,
    total: usize,
}

static LAST_TRAY: std::sync::LazyLock<Mutex<(TrayState, i18n::Lang)>> = std::sync::LazyLock::new(|| Mutex::new((TrayState::default(), i18n::lang())));

fn refresh_tray_menu(handle: &AppHandle, snap: &Snapshot) {
    let state = TrayState {
        // Subir e parar só fazem sentido em projetos com compose.
        projects: snap
            .projects
            .iter()
            .filter(|p| p.has_compose)
            .take(8)
            .map(|p| TrayProject { id: p.id, name: p.name.clone(), up: p.services.iter().filter(|s| s.state == "running").count(), total: p.services.len() })
            .collect(),
        ports: snap.ports.len(),
    };
    {
        let mut last = LAST_TRAY.lock().unwrap();
        let now = (state, i18n::lang());
        if *last == now {
            return;
        }
        *last = now;
    }
    redraw_tray(handle);
}

/// Refaz o menu com o último estado conhecido, no idioma atual.
pub(crate) fn redraw_tray(handle: &AppHandle) {
    let state = {
        let mut last = LAST_TRAY.lock().unwrap();
        last.1 = i18n::lang();
        last.0.clone()
    };
    let Some(tray) = handle.tray_by_id("main") else { return };
    if let Ok(menu) = tray_menu(handle, &state) {
        let _ = tray.set_menu(Some(menu));
    }
}

fn tray_menu<M: Manager<tauri::Wry>>(app: &M, state: &TrayState) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    let mut builder = MenuBuilder::new(app)
        .text("open", ts!("Abrir SheepDesk", "Open SheepDesk"))
        .text("palette", ts!("Comando rápido (Ctrl+K)", "Quick command (Ctrl+K)"))
        .text("note", ts!("Anotar tarefa", "Note a task"))
        .separator();
    for p in &state.projects {
        let (up, total) = (p.up, p.total);
        builder = if up > 0 {
            builder.text(format!("proj-down:{}", p.id), tr!("● {} ({up}/{total}) — Parar", "● {} ({up}/{total}) — Stop", p.name))
        } else {
            builder.text(format!("proj-up:{}", p.id), tr!("○ {} (parado) — Subir", "○ {} (stopped) — Start", p.name))
        };
    }
    if state.ports > 0 {
        let label = tr!("{} porta(s) ativa(s)", "{} active port(s)", state.ports);
        builder = builder.separator().item(&MenuItem::with_id(app, "ports-info", label, false, None::<&str>)?);
    }
    if !state.projects.is_empty() || state.ports > 0 {
        builder = builder.separator();
    }
    let quit = if cfg!(windows) {
        ts!("Sair (para o cronômetro; containers do WSL podem parar)", "Quit (stops the timer; WSL containers may stop)")
    } else {
        ts!("Sair (para o cronômetro)", "Quit (stops the timer)")
    };
    builder.text("quit", quit).build()
}

fn create_tray(app: &tauri::App) -> tauri::Result<()> {
    let menu = tray_menu(app, &TrayState::default())?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("SheepDesk")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_window(app),
            "note" => quick_note::open(app),
            "palette" => {
                show_window(app);
                let _ = app.emit("open-command-palette", ());
            }
            id if id.starts_with("proj-up:") => {
                if let Ok(pid) = id["proj-up:".len()..].parse::<i64>() {
                    let state = app.state::<App>().inner().clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        let _ = state.up(pid, None);
                    });
                }
            }
            id if id.starts_with("proj-down:") => {
                if let Ok(pid) = id["proj-down:".len()..].parse::<i64>() {
                    let state = app.state::<App>().inner().clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        if let Ok(p) = state.project(pid) {
                            if let Ok(loaded) = state.load(&p, true) {
                                let _ = state.compose(&p, &loaded, &["down"]);
                            }
                        }
                    });
                }
            }
            "quit" => {
                // Sair no meio de uma restauração deixaria o banco pela metade.
                let restoring = app.state::<App>().jobs.lock().unwrap().keys().any(|k| k.starts_with("db:"));
                if restoring {
                    show_window(app);
                    let message = ts!("Há um backup ou uma restauração em andamento. Espere terminar para sair.", "A backup or a restore is in progress. Wait for it to finish before quitting.");
                    app.dialog().message(message).title("SheepDesk").show(|_| {});
                } else {
                    app.exit(0);
                }
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Precisa ser o primeiro: abrir de novo só mostra a janela que está na bandeja.
        .plugin(tauri_plugin_single_instance::init(|app, args, _| if args.iter().any(|a| a == quick_note::FLAG) { quick_note::open(app) } else { show_window(app) }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let db = db::open(&data_dir.join("sheepdesk.db"))?;
            // Antes de tudo: a bandeja e o que roda em segundo plano já saem no idioma certo.
            i18n::load(&db);
            let state = App {
                db: Arc::new(Mutex::new(db)),
                cache: Default::default(),
                terminals: Default::default(),
                awake: Default::default(),
                secrets: secrets::Secrets::new(app.config().identifier.clone(), data_dir.clone()),
                remote: remote::Remote::new(&data_dir, secrets::Secrets::new(app.config().identifier.clone(), data_dir.clone())),
                org: org::Org::new(&data_dir, secrets::Secrets::new(app.config().identifier.clone(), data_dir.clone())),
                data_dir,
                jobs: Default::default(),
                composing: Default::default(),
                setup: Default::default(),
                handle: app.handle().clone(),
                digest: Default::default(),
                errors: Default::default(),
                routines: Default::default(),
                harness: Default::default(),
                harness_runs: Default::default(),
                work_talks: Default::default(),
                task_queue: Default::default(),
                task_prep: Default::default(),
                note_error: Default::default(),
                note_shot: Default::default(),
                note_draft: Default::default(),
                voice: Default::default(),
            };
            remote::start(state.clone());
            servers::start(&state);
            org::alerts::start(state.clone());
            errors::start(state.clone());
            routines::start(state.clone());
            task_queue::start(state.clone());
            task_images::sweep(&state.data_dir, &state.db.lock().unwrap());
            app.manage(state.clone());
            create_tray(app)?;
            quick_note::start(&state);
            voice::start(&state);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Com containers, terminais, cronômetro, avisos da equipe, vigia de erros, rotinas, conversas ou execuções ativos, fechar a janela só esconde o app.
            if let WindowEvent::CloseRequested { api, .. } = event {
                // A janelinha de anotar fecha de verdade.
                if window.label() != "main" {
                    if window.label() == voice::WINDOW {
                        voice::cancel(&window.state::<App>());
                    }
                    return;
                }
                let app = window.state::<App>();
                let timing = tasks::timer_running(&app.db.lock().unwrap());
                let working = !app.jobs.lock().unwrap().is_empty();
                if timing || working || app.awake.active() || app.terminals.any() || app.remote.enabled() || org::alerts::watching(&app) || errors::watching(&app) || routines::watching(&app) || app.harness.any() || app.harness_runs.any() || app.work_talks.any() || app.task_prep.any() || app.setup.any() || task_queue::going(&app) {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    voice::cancel(&app);
                    // Sozinhas, elas manteriam o app rodando sem a janela principal.
                    for label in [quick_note::WINDOW, voice::WINDOW] {
                        if let Some(small) = window.get_webview_window(label) {
                            let _ = small.destroy();
                        }
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            add_project,
            remove_project,
            up,
            compose_cancel,
            errors::errors_list,
            errors::errors_count,
            errors::errors_detail,
            errors::errors_set_status,
            errors::errors_see,
            errors::errors_fix_prompt,
            errors::errors_explain_text,
            errors::errors_watches,
            errors::errors_watch_project,
            errors::errors_watch_server,
            errors::errors_notices,
            errors::errors_check,
            errors::errors_offers,
            errors::errors_task,
            quick_note::note_status,
            quick_note::note_set,
            quick_note::note_open,
            quick_note::note_shot,
            quick_note::note_draft,
            quick_note::note_close,
            quick_note::note_projects,
            quick_note::note_save,
            voice::voice_status,
            voice::voice_set,
            voice::voice_install,
            voice::voice_install_cancel,
            voice::voice_remove,
            voice::voice_view,
            voice::voice_listen,
            voice::voice_finish,
            voice::voice_close,
            voice::voice_run,
            voice::voice_here,
            voice::voice_prefer,
            voice::voice_fix,
            voice::voice_help,
            voice::voice_switch,
            voice::voice_alias_add,
            voice::voice_alias_remove,
            voice::voice_show_main,
            task_images::task_images,
            task_images::task_images_add,
            task_images::task_images_remove,
            routines::routines_list,
            routines::routines_count,
            routines::routines_save,
            routines::routines_toggle,
            routines::routines_delete,
            routines::routines_run,
            routines::routines_cancel,
            routines::routines_limits,
            routines::routines_history,
            routines::routines_result,
            routines::routines_dismiss,
            routines::routines_task,
            routines::routines_fix_prompt,
            routines::routines_free_support,
            i18n::language_get,
            i18n::language_set,
            remote::remote_status,
            remote::remote_set_server,
            remote::remote_check_server,
            remote::remote_schema_sql,
            remote::remote_sign_in,
            remote::remote_sign_out,
            remote::mfa::remote_sign_in_code,
            remote::mfa::remote_sign_in_cancel,
            remote::mfa::remote_mfa_enroll,
            remote::mfa::remote_mfa_activate,
            remote::mfa::remote_mfa_discard,
            remote::mfa::remote_mfa_disable,
            remote::remote_set_enabled,
            remote::remote_set_project,
            remote::remote_set_logs,
            remote::remote_set_git,
            remote::remote_set_ai,
            remote::remote_set_pr,
            remote::remote_set_tasks,
            remote::works::remote_set_work,
            remote::works::remote_set_reply,
            remote::remote_set_push,
            remote::remote_push_test,
            remote::remote_push_clear,
            remote::remote_set_full,
            remote::remote_set_full_project,
            remote::remote_stop_all,
            remote::remote_audit,
            org::org_status,
            org::org_refresh,
            org::org_set_server,
            org::org_check,
            org::org_schema_sql,
            org::org_read_invite,
            org::org_join,
            org::org_founder_sql,
            org::org_founder_join,
            org::org_sign_in,
            org::org_sign_in_code,
            org::org_sign_in_cancel,
            org::org_sign_out,
            org::org_accept,
            org::org_select,
            org::org_do,
            org::org_invite,
            org::org_about_me,
            org::org_change_password,
            org::org_mfa_enroll,
            org::org_mfa_activate,
            org::org_mfa_discard,
            org::org_mfa_disable,
            org::org_local,
            org::org_link,
            org::org_unlink,
            org::org_repo_of,
            org::alerts::org_inbox,
            org::alerts::org_inbox_check,
            org::alerts::org_inbox_see,
            org::alerts::org_inbox_prefs,
            org::library::library_local,
            org::library::library_publish_plan,
            org::library::library_publish,
            org::library::library_review,
            org::library::library_install_plan,
            org::library::library_install,
            org::library::library_pin,
            org::library::library_rules_plan,
            org::library::library_rules_write,
            org::onboard::org_join_state,
            org::onboard::org_join_mark,
            org::onboard::org_env_plan,
            org::onboard::org_env_write,
            org::onboard::org_containers_plan,
            org::onboard::org_kit_env_names,
            org::onboard::org_save_kit_env,
            org::onboard::org_save_kit_steps,
            org::recipes::org_recipe,
            org::recipes::org_publish_recipe,
            org::recipes::org_remove_recipe,
            org::configs::org_config_overview,
            org::configs::org_config_request,
            org::configs::org_config_confirm,
            org::configs::org_config_release,
            org::configs::org_config_revoke,
            org::configs::org_config_delete,
            org::configs::org_config_remove_device,
            org::configs::org_config_publisher,
            org::configs::org_config_left,
            org::configs::org_config_settle,
            org::configs::org_config_start,
            org::configs::org_config_sources,
            org::configs::org_config_publish_plan,
            org::configs::org_config_publish,
            org::configs::org_config_pull,
            org::configs::org_config_write,
            org::configs::org_config_undo,
            org::handoff::org_handoff_preview,
            org::handoff::org_handoff_send,
            org::handoff::org_handoff_read,
            org::handoff::org_handoff_reply,
            org::handoff::org_handoff_close,
            org::handoff::org_handoff_delete,
            org::handoff::org_handoff_place,
            org::handoff::org_handoff_switch,
            org::handoff::org_handoff_prompt,
            org::handoff::org_handoff_conversations,
            org::handoff::org_handoff_summary,
            org::daily::org_daily_draft,
            org::daily::org_daily_publish,
            org::daily::org_daily_delete,
            org::daily::org_dailies,
            org::collide::org_collisions,
            org::deploys::org_deploys,
            org::teamservers::org_servers_here,
            org::teamservers::org_server_import,
            org::tickets::org_tasks,
            org::tickets::org_task_people,
            org::tickets::org_task_preview,
            org::tickets::org_task_create,
            org::tickets::org_task_assign,
            org::tickets::org_task_close,
            org::tickets::org_task_place,
            org::tickets::org_task_start,
            org::incidents::org_incident_preview,
            org::incidents::org_incident_open,
            org::incidents::org_incident_read,
            org::incidents::org_incident_save,
            org::incidents::org_incident_close,
            org::incidents::org_incident_delete,
            org::incidents::org_incident_note_preview,
            org::incidents::org_incident_note,
            org::incidents::org_incident_note_delete,
            org::incidents::org_incident_investigations,
            org::incidents::org_solutions,
            org::metrics::org_flow,
            team_review::team_queue,
            team_review::team_pull,
            team_review::team_since,
            team_review::team_draft_save,
            team_review::team_cancel,
            team_review::team_ai_review,
            team_review::team_send_review,
            team_review::team_reply,
            team_review::team_fix_prompt,
            team_review::pre_review_state,
            team_review::pre_review_run,
            team_review::pre_review_dismiss,
            servers::servers_list,
            servers::server_save,
            servers::server_delete,
            servers::server_scan,
            servers::server_trust,
            servers::server_forget_key,
            servers::server_connect,
            servers::server_disconnect,
            servers::server_test,
            servers::server_logs,
            servers::server_list_dir,
            servers::server_status,
            servers::server_commit,
            servers::server_commit_log,
            servers::server_files_roots,
            servers::server_files_list,
            servers::server_file_read,
            serverdb::server_db_set_password,
            serverdb::server_db_clear_password,
            serverdb::server_db_confirm,
            serverdb::server_db_state,
            serverdb::server_db_privileges,
            serverdb::server_db_schema,
            serverdb::server_db_query,
            investigate::investigate_support,
            investigate::investigate_start,
            investigate::investigate_send,
            investigate::investigate_state,
            investigate::investigate_current,
            investigate::investigate_stop,
            investigate::investigate_history,
            investigate::investigate_delete,
            investigate::investigate_texts,
            servers::servers_disconnect_all,
            servers::servers_reconnect,
            down,
            stop_service,
            stop_container,
            stop_port_container,
            restart_service,
            rebuild_service,
            docker_stats,
            docker_disk_usage,
            docker_prune,
            set_port_label,
            list_project_scripts,
            change_port,
            reset_ports,
            database::db_services,
            database::db_databases,
            database::db_backups,
            database::db_backup,
            database::db_label_backup,
            database::db_restore,
            database::db_delete_backup,
            database::db_backup_path,
            database::db_tables,
            database::db_table_columns,
            database::db_schema_diff,
            database::db_query,
            database::db_saved_queries,
            database::db_save_query,
            database::db_delete_query,
            database::db_clone_snapshot,
            database::db_prune_auto_backups,
            migrations::db_migrations_status,
            logs::logs_tail,
            logs::logs_follow,
            logs::logs_stop,
            logs::logs_stop_all,
            health::health_list,
            health::health_save,
            health::health_delete,
            health::health_check_all,
            setup::setup_state,
            setup::setup_suggest,
            setup::setup_save,
            setup::setup_use_team,
            setup::setup_needs,
            setup::setup_help_text,
            setup::setup_approve,
            setup::setup_run,
            setup::setup_stop,
            setup::setup_log,
            setup::setup_opened,
            redis::redis_services,
            redis::redis_scan,
            redis::redis_get,
            redis::redis_delete,
            redis::redis_flushdb,
            infra::infra_overview,
            infra::mail_messages,
            infra::mail_read,
            infra::mail_clear,
            infra::queue_stats,
            tunnels::tunnel_providers,
            tunnels::tunnel_list,
            tunnels::tunnel_start,
            tunnels::tunnel_stop,
            docker_ext::container_ls,
            docker_ext::container_read_file,
            docker_ext::docker_project_resources,
            docker_ext::docker_remove_volume,
            tests_runner::test_frameworks,
            tests_runner::run_project_tests,
            tests_runner::ai_explain_test_failure,
            list_commands,
            add_command,
            remove_command,
            term_open,
            term_write,
            term_resize,
            term_close,
            term_close_all,
            git_status,
            git_log,
            git_stage,
            git_diff,
            git_line_counts,
            git_commit,
            git_sync,
            git_switch,
            git_create_branch,
            git_delete_branches,
            git_merged_branches,
            git_toggle_branch_lock,
            git_stashes,
            git_stash_save,
            git_stash_diff,
            git_stash_action,
            git_commit_detail,
            git_commit_diff,
            git_commit_action,
            git_worktrees,
            git_worktree_add,
            git_worktree_remove,
            audit::audit_dependencies,
            list_tasks,
            add_task,
            update_task,
            move_task,
            delete_task,
            start_timer,
            stop_timer,
            set_task_time,
            time_by_day,
            task_prep::task_prep_view,
            task_prep::task_prep_start,
            task_prep::task_prep_cancel,
            task_prep::task_prep_apply,
            task_queue::task_queue_add,
            task_queue::task_queue_pause,
            task_queue::task_queue_stop,
            task_queue::task_queue_resume,
            task_queue::task_queue_remove,
            task_queue::task_queue_move,
            task_queue::task_queue_limits,
            task_queue::task_queue_close,
            task_queue::task_queue_quota,
            task_queue::task_queue_last,
            task_queue::task_queue_overlaps,
            task_queue::task_queue_keep,
            task_result::task_result_summary,
            task_result::task_result_pull,
            task_result::task_result_remove_pull,
            start_task_branch,
            refresh_task_commits,
            all_updates,
            accept_update,
            list_profiles,
            save_profile,
            delete_profile,
            wait_project_ready,
            list_workspaces,
            save_workspace,
            delete_workspace,
            set_project_workspace,
            list_editors,
            open_editor,
            open_editor_at,
            search::global_search,
            clone::github_repos,
            clone::gitlab_repos,
            clone::github_clone,
            clone::github_clone_cancel,
            envfile::env_files,
            envfile::env_read,
            envfile::env_create,
            envfile::env_save,
            envfile::env_dismiss,
            envfile::env_diff_example,
            envfile::env_presets,
            envfile::env_save_preset,
            envfile::env_delete_preset,
            envfile::env_apply_preset,
            envfile::env_diff_projects,
            doctor::doctor_items,
            doctor::doctor_check,
            doctor::doctor_report,
            notice::notify_away,
            assistant::ai_settings,
            assistant::ai_save_settings,
            assistant::ai_set_key,
            assistant::ai_set_org_token,
            assistant::ai_set_gitlab_group_token,
            assistant::ai_cli_status,
            assistant::ai_models,
            assistant::ai_login,
            assistant::github_status,
            assistant::github_enterprise_status,
            assistant::gitlab_status,
            assistant::pulls,
            assistant::global_pulls_inbox,
            assistant::pull_detail,
            assistant::pr_results,
            assistant::ai_run,
            assistant::ai_cancel,
            assistant::ai_explain,
            assistant::ai_explain_cancel,
            assistant::review_create_tasks,
            assistant::review_comment_preview,
            assistant::review_post_comment,
            assistant::save_summary,
            assistant::publish_summary,
            assistant::ai_commit_message,
            assistant::ai_draft_pr,
            assistant::github_create_pr,
            assistant::ci_runs,
            assistant::ci_run_jobs,
            assistant::ci_job_log,
            assistant::ci_rerun_failed,
            assistant::ai_explain_ci_failure,
            assistant::ai_correlate_logs,
            snippets::snippets_list,
            snippets::snippet_save,
            snippets::snippet_delete,
            digest::digest_get,
            digest::digest_intro,
            digest::digest_setup,
            digest::digest_save,
            digest::digest_should_open,
            digest::digest_opened,
            assistant::daily_context,
            assistant::ai_daily_standup,
            assistant::github_issues,
            assistant::import_github_issue,
            assistant::git_read_conflict,
            assistant::git_resolve_conflict,
            assistant::ai_resolve_conflict,
            assistant::git_tags,
            assistant::git_range_commits,
            assistant::ai_generate_changelog,
            assistant::forge_create_release,
            assistant::ai_project_chat,
            assistant::ai_providers_health,
            assistant::ai_apply_profile,
            assistant::ai_save_fallback,
            ai_usage::ai_usage_summary,
            ai_usage::ai_save_budget,
            ai_usage::limits::ai_subscription_limits,
            ai_sessions::ai_cli_tools,
            ai_sessions::ai_worktree_create_session,
            ai_sessions::ai_sessions_list,
            ai_sessions::ai_session_update_status,
            ai_sessions::ai_session_diff,
            ai_sessions::ai_session_merge,
            work::ai_session_commit,
            work::ai_work_prompt,
            work::ai_work_find,
            work::ai_work_tasks,
            work::ai_session_fix_text,
            work::ai_session_resume,
            work::ai_session_open_editor,
            work_start::ai_flow_info,
            work_talk::ai_talk,
            work_talk::ai_talk_send,
            work_talk::ai_talk_retry,
            work_talk::ai_talk_cancel,
            work_talk::ai_talk_terminal,
            work::ai_session_commit_plan,
            work::ai_work_one,
            work_clean::ai_session_loss,
            work_clean::ai_session_cleanup,
            work_ship::ai_work_refresh,
            work_ship::ai_session_ship_plan,
            work_ship::ai_session_ship,
            work_try::ai_session_try_options,
            work_try::ai_session_trial,
            ai_sessions::ai_session_test_frameworks,
            ai_sessions::ai_session_run_tests,
            ai_sessions::ai_session_cross_review,
            ai_sessions::ai_session_cross_review_get,
            ai_sessions::ai_arena_launch,
            ai_sessions::ai_arena_pick_winner,
            ai_sessions::ai_playbook_get,
            ai_sessions::ai_playbook_save,
            ai_sessions::ai_session_run_playbook,
            agent_skills::agent_skills_inventory,
            agent_skills::agent_skills_usage,
            agent_skills::agent_skill_detail,
            agent_skills::agent_skill_file,
            agent_skills::agent_skill_validate,
            agent_skills::agent_skill_toggle,
            agent_skills::agent_skill_create,
            agent_skills::agent_skill_save,
            agent_skills::agent_skill_share_plan,
            agent_skills::agent_skill_share_apply,
            agent_skills::agent_skill_remove,
            agent_skills::agent_skills_trash,
            agent_skills::agent_skill_restore,
            agent_skills::agent_skill_purge,
            skills::ai_skills_list,
            skills::ai_skill_save,
            skills::ai_skill_delete,
            skills::ai_skill_run_custom,
            ai_history::ai_cli_sessions,
            ai_history::worktrees::ai_external_worktrees,
            ai_history::worktrees::ai_external_worktree_size,
            ai_history::ai_build_handoff,
            ai_history::ai_project_rules_list,
            ai_history::ai_project_rule_save,
            ai_history::ai_project_mcp_servers,
            httpclient::http_send,
            httpclient::http_list,
            httpclient::http_save,
            httpclient::http_delete,
            httpclient::http_list_vars,
            httpclient::http_save_var,
            httpclient::http_delete_var,
            httpclient::http_parse_curl,
            httpclient::http_import_openapi,
            webhooks::webhook_start,
            webhooks::webhook_stop,
            webhooks::webhook_status,
            webhooks::webhook_list,
            webhooks::webhook_clear,
            config_io::export_config,
            config_io::import_config,
            config_io::config_sync_status,
            config_io::config_sync_push,
            config_io::config_sync_pull,
            timesheet::timesheet_report,
            harness::harness_overview,
            harness::harness_setup,
            harness::harness_install,
            harness::harness_doc_read,
            harness::harness_doc_save,
            harness::harness_talk_start,
            harness::harness_request_text,
            harness::harness_talk,
            harness::harness_talk_send,
            harness::harness_talk_retry,
            harness::harness_talk_cancel,
            harness::harness_talk_remove,
            harness::harness_talk_terminal,
            harness::harness_run_before,
            harness::harness_run_start,
            harness::harness_run,
            harness::harness_run_stop,
            harness::harness_run_left,
            harness::harness_first_commit,
            harness::harness_security,
            harness::harness_sandbox_command
        ])
        .build(tauri::generate_context!())
        .expect(ts!("erro ao iniciar o SheepDesk", "error while starting SheepDesk"))
        .run(|app, event| {
            if let RunEvent::Exit = event {
                let state = app.state::<App>();
                // Tempo com o app fechado não é contado.
                let _ = tasks::stop_timer(&state.db.lock().unwrap(), now());
                routines::shutdown(&state);
                state.harness.shutdown();
                state.task_prep.shutdown();
                state.setup.shutdown();
                state.task_queue.close();
                state.work_talks.shutdown();
                state.harness_runs.shutdown();
                state.terminals.close_all();
                logs::shutdown();
                investigate::shutdown();
                servers::shutdown(&state);
                tunnels::shutdown_all();
                webhooks::shutdown_all();
                state.awake.release_all();
            }
        });
}
