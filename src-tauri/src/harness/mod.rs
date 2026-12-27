//! O bc-harness e o planejamento dentro do app: preparar, acompanhar os documentos e conversar com a
//! IA que os escreve. O plugin é o original, numa versão fixa (`kit`); a tela só cuida do caminho.

mod docs;
pub(crate) mod history;
mod job;
mod kit;
pub(crate) mod phone;
pub(crate) mod run;
mod security;
mod stops;
mod talk;
#[cfg(all(test, target_os = "linux"))]
mod tests;
#[cfg(all(test, target_os = "linux"))]
mod run_tests;
#[cfg(all(test, target_os = "linux"))]
mod security_tests;

pub use history::claude_home;
pub(crate) use kit::sandbox;
pub(crate) use run::Run;
pub use run::Runs;
pub use talk::Talks;

use crate::ai;
use crate::ai_sessions as sessions;
use crate::work::IssueRef;
use crate::doctor::{self, Check, State};
use crate::runner::Location;
use crate::{blocking, App};
use crate::git::{self, Repo};
use docs::{Content, Feature, Step, StepDoc};
use rusqlite::Connection;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use run::Options;
use talk::{Activity, Launch, Talk};
use tauri::{Emitter, State as Managed};

/// Acrescenta as colunas que faltam em uma tabela de uma versão anterior.
fn add_columns(db: &Connection, table: &str, columns: &[&str]) -> Result<(), String> {
    for column in columns {
        match db.execute(&format!("ALTER TABLE {table} ADD COLUMN {column}"), []) {
            Err(e) if !e.to_string().contains("duplicate column") => return Err(e.to_string()),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn sample_run() -> Run {
    run::sample()
}

pub fn prepare(db: &Connection) -> Result<(), String> {
    talk::prepare(db)?;
    run::prepare(db)
}

pub fn forget_project(db: &Connection, project: i64) -> Result<(), String> {
    talk::forget_project(db, project)?;
    run::forget_project(db, project)
}

pub(crate) fn running() -> String {
    ts!("O ralph está rodando neste projeto. Espere ou pare a execução.", "ralph is running in this project. Wait or stop the run.").into()
}

fn supported() -> Result<(), String> {
    if cfg!(target_os = "linux") {
        Ok(())
    } else {
        Err(ts!("O planejamento com o bc-harness só funciona no Linux por enquanto.", "Planning with bc-harness only works on Linux for now.").into())
    }
}

fn place(a: &App, project: i64) -> Result<Location, String> {
    supported()?;
    let location = a.load(&a.project(project)?, false)?.location;
    if Path::new(&location.host_dir).is_dir() {
        Ok(location)
    } else {
        Err(tr!("Pasta do projeto não encontrada: {}", "Project folder not found: {}", location.host_dir))
    }
}

fn root(a: &App, project: i64) -> Result<PathBuf, String> {
    Ok(PathBuf::from(place(a, project)?.host_dir))
}

fn launch(a: &App, project: i64) -> Result<Launch, String> {
    let location = place(a, project)?;
    let plugin = kit::verified(&a.data_dir)?;
    let claude = ai::find_tool("claude").ok_or(ts!("O Claude Code não foi encontrado. Abra Preparar.", "Claude Code was not found. Open Set up."))?;
    Ok(Launch { claude, plugin, dir: location.exec_dir, home: history::claude_home(), sandbox: kit::sandbox(), idle: talk::IDLE })
}

#[derive(Serialize)]
pub struct Overview {
    /// Por que não funciona neste computador.
    unsupported: Option<String>,
    /// O plugin está baixado e intacto.
    ready: bool,
    version: &'static str,
    project: Vec<StepDoc>,
    features: Vec<Feature>,
    /// Os documentos da auditoria de segurança.
    security: Vec<docs::Doc>,
    talks: Vec<Talk>,
    /// O ralph já concluiu fases: mudar o arquivo de fases zera isso.
    progress: bool,
    /// A última execução de cada arquivo de fases.
    runs: Vec<Run>,
}

#[tauri::command]
pub async fn harness_overview(app: Managed<'_, App>, project: i64) -> Result<Overview, String> {
    blocking(app, move |a| {
        if let Err(why) = supported() {
            return Ok(Overview { unsupported: Some(why), ready: false, version: kit::VERSION, project: vec![], features: vec![], security: vec![], talks: vec![], progress: false, runs: vec![] });
        }
        let root = root(&a, project)?;
        let (talks, mut runs) = {
            let db = a.db.lock().unwrap();
            (talk::list(&db, project)?, run::list(&db, project)?)
        };
        let mut seen = std::collections::HashSet::new();
        runs.retain(|r| seen.insert(r.path.clone()));
        Ok(Overview {
            unsupported: None,
            ready: kit::verified(&a.data_dir).is_ok(),
            version: kit::VERSION,
            project: docs::project_docs(&root),
            features: docs::features(&root),
            security: security::documents(&root, None),
            talks,
            progress: docs::has_progress(&root),
            runs,
        })
    })
    .await
}

#[derive(Serialize)]
pub struct SetupItem {
    id: &'static str,
    name: &'static str,
    check: Check,
}

fn plugin_check(data: &Path) -> Check {
    match kit::state(&kit::dir(data), kit::DIGEST) {
        kit::Copy::Ready => Check::new(State::Ok, tr!("Versão {}, conferida", "Version {}, verified", kit::VERSION)),
        kit::Copy::Missing => Check::new(State::Attention, ts!("Ainda não foi baixado", "Not downloaded yet")).fix(
            ts!("O app baixa do GitHub a versão que testamos e a guarda só para ele. O plugin do seu Claude Code não muda.", "The app downloads the version we tested from GitHub and keeps it for itself. Your Claude Code plugin does not change."),
            "",
        ),
        kit::Copy::Changed => Check::new(State::Attention, ts!("A cópia foi alterada", "The copy was changed")).fix(ts!("Baixe de novo: o app não usa uma cópia diferente da testada.", "Download it again: the app does not use a copy other than the tested one."), ""),
    }
}

#[tauri::command]
pub async fn harness_setup(app: Managed<'_, App>, project: i64) -> Result<Vec<SetupItem>, String> {
    blocking(app, move |a| {
        let location = place(&a, project)?;
        let item = |id, name, check| SetupItem { id, name, check };
        // O login do Claude é a parte lenta: as outras andam junto.
        Ok(std::thread::scope(|s| {
            let claude = s.spawn(|| match ai::find_tool("claude") {
                Some(_) => doctor::examine(&a, "claude-cli"),
                None => Check::new(State::Attention, ts!("Não instalado", "Not installed")).fix(ts!("É ele que conversa e escreve os documentos.", "It is what talks and writes the documents."), "curl -fsSL https://claude.ai/install.sh | bash"),
            });
            let codex = s.spawn(|| doctor::examine(&a, "codex-cli"));
            let git = doctor::examine(&a, "git");
            let repo = match location.runner.run(Some(&location.exec_dir), "git", &["rev-parse", "--git-dir"]) {
                Ok(_) => Check::new(State::Ok, ts!("O projeto usa Git", "The project uses Git")),
                Err(_) => Check::new(State::Attention, ts!("O projeto não usa Git", "The project does not use Git")).fix(ts!("Dá para planejar. Para executar as fases ele será necessário.", "You can plan. Running the phases will need it."), "git init"),
            };
            let sandbox = if kit::sandbox() {
                Check::new(State::Ok, ts!("Ativa: os comandos da IA só escrevem no projeto", "On: the AI's commands can only write to the project"))
            } else {
                Check::new(State::Optional, ts!("Indisponível", "Unavailable")).fix(
                    ts!("Dá para planejar sem ela: os comandos da IA ficam bloqueados, e ela confere os documentos só lendo.", "You can plan without it: the AI's commands stay blocked, and it checks the documents by reading only."),
                    "sudo apt install bubblewrap socat",
                )
            };
            let tests = crate::tests_runner::detect_frameworks_in_location(&location);
            let tests = match tests.first() {
                Some(t) => Check::new(State::Ok, format!("{}: {}", t.label, t.command)),
                None => Check::new(State::Optional, ts!("Nenhum encontrado", "None found")).fix(ts!("Dá para planejar. Na execução, são os testes que dizem se uma fase ficou boa.", "You can plan. When running, the tests are what tells whether a phase is good."), ""),
            };
            let gone = |_| Check::new(State::Attention, ts!("Não consegui conferir", "Could not check"));
            vec![
                item("claude", "Claude Code", claude.join().unwrap_or_else(gone)),
                item("plugin", "bc-harness", plugin_check(&a.data_dir)),
                item("git", "Git", git),
                item("repo", ts!("Repositório", "Repository"), repo),
                item("sandbox", ts!("Proteção dos comandos", "Command protection"), sandbox),
                item("tests", ts!("Testes do projeto", "Project tests"), tests),
                item("codex", "OpenAI Codex", codex.join().unwrap_or_else(gone)),
            ]
        }))
    })
    .await
}

#[tauri::command]
pub async fn harness_install(app: Managed<'_, App>) -> Result<(), String> {
    blocking(app, |a| {
        supported()?;
        if a.harness_runs.any() {
            return Err(ts!("Espere a execução em andamento terminar.", "Wait for the run in progress to finish.").into());
        }
        if a.harness.any() {
            return Err(ts!("Espere a conversa em andamento terminar.", "Wait for the ongoing conversation to finish.").into());
        }
        kit::fetch(kit::SOURCE, kit::COMMIT, kit::DIGEST, &kit::dir(&a.data_dir))
    })
    .await
}

#[tauri::command]
pub async fn harness_doc_read(app: Managed<'_, App>, project: i64, path: String) -> Result<Content, String> {
    blocking(app, move |a| docs::read(&root(&a, project)?, &path)).await
}

#[tauri::command]
pub async fn harness_doc_save(app: Managed<'_, App>, project: i64, path: String, text: String, hash: String) -> Result<Content, String> {
    blocking(app, move |a| {
        if a.harness.busy(project) {
            return Err(ts!("O Claude está mexendo nos documentos agora. Salve quando ele terminar: o que você escreveu continua aqui.", "Claude is working on the documents now. Save when it finishes: what you wrote stays here.").into());
        }
        if a.harness_runs.busy(project) {
            return Err(running());
        }
        docs::save(&root(&a, project)?, &path, &text, &hash)
    })
    .await
}

#[derive(Clone, Serialize)]
struct Changed {
    project: i64,
    talk: i64,
    step: Step,
    status: String,
}

fn say(a: &App, project: i64, id: i64, message: String) -> Result<(), String> {
    if a.harness_runs.busy(project) {
        return Err(running());
    }
    crate::work_start::no_talk(a, project, "")?;
    let launch = launch(a, project)?;
    let handle = a.handle.clone();
    a.harness.say(
        &a.db,
        launch,
        id,
        message,
        Arc::new(move |t: &Talk| {
            let _ = handle.emit("harness-changed", Changed { project: t.project_id, talk: t.id, step: t.step, status: t.status.clone() });
        }),
    )
}

/// Começa uma etapa. No plano, `text` é o pedido da melhoria; nas outras, um complemento opcional.
#[tauri::command]
pub async fn harness_talk_start(app: Managed<'_, App>, project: i64, step: Step, text: String, task: Option<i64>, issue: Option<IssueRef>) -> Result<i64, String> {
    blocking(app, move |a| {
        // Tudo que pode recusar vem antes de criar arquivo ou conversa.
        if !launch(&a, project)?.sandbox && step.needs_commands() {
            return Err(ts!("Esta etapa precisa da proteção dos comandos. Veja como instalar em Preparar.", "This step needs the command protection. See how to install it in Set up.").into());
        }
        if a.harness_runs.busy(project) {
            return Err(running());
        }
        if a.harness.busy(project) {
            return Err(ts!("O Claude ainda está respondendo neste projeto. Espere ou cancele.", "Claude is still answering in this project. Wait or cancel.").into());
        }
        let text = text.trim();
        let (request, extra) = if step == Step::Plan {
            if text.is_empty() {
                return Err(ts!("Escreva o que você quer melhorar.", "Write what you want to improve.").into());
            }
            let path = docs::write_request(&root(&a, project)?, text)?;
            (path.clone(), path)
        } else {
            (String::new(), text.to_string())
        };
        let message = format!("{} {extra}", step.command()).trim_end().to_string();
        let id = {
            let db = a.db.lock().unwrap();
            let id = talk::create(&db, project, step, &request, &message)?;
            if step == Step::Plan {
                talk::set_origin(&db, id, task, issue.as_ref())?;
            }
            id
        };
        say(&a, project, id, message)?;
        Ok(id)
    })
    .await
}

/// O pedido de melhoria a partir de uma tarefa ou issue, para a pessoa ler e mudar antes de ir à IA.
#[tauri::command]
pub fn harness_request_text(title: String, body: String, issue: Option<IssueRef>) -> String {
    crate::work::plan_text(&title, &body, issue.as_ref())
}

#[derive(Serialize)]
pub struct View {
    talk: Talk,
    messages: Vec<history::Message>,
    /// Falso: o Claude Code não tem (ou não tem mais) esta conversa.
    history: bool,
    activity: Option<Activity>,
}

#[tauri::command]
pub async fn harness_talk(app: Managed<'_, App>, id: i64) -> Result<View, String> {
    blocking(app, move |a| {
        let activity = a.harness.activity(id);
        let talk = talk::get(&a.db.lock().unwrap(), id)?;
        let messages = history::read(&history::claude_home(), &talk.session);
        Ok(View { history: messages.is_some(), messages: messages.unwrap_or_default(), activity, talk })
    })
    .await
}

#[tauri::command]
pub async fn harness_talk_send(app: Managed<'_, App>, id: i64, text: String) -> Result<(), String> {
    blocking(app, move |a| {
        let text = talk::as_answer(&text);
        if text.is_empty() {
            return Err(ts!("Escreva uma resposta.", "Write an answer.").into());
        }
        let talk = talk::get(&a.db.lock().unwrap(), id)?;
        if history::file(&history::claude_home(), &talk.session).is_none() {
            return Err(ts!("O Claude Code não tem mais esta conversa. Comece a etapa de novo: os documentos prontos continuam no projeto.", "Claude Code no longer has this conversation. Start the step again: the finished documents are still in the project.").into());
        }
        say(&a, talk.project_id, id, text)
    })
    .await
}

#[tauri::command]
pub async fn harness_talk_retry(app: Managed<'_, App>, id: i64) -> Result<(), String> {
    blocking(app, move |a| {
        let talk = talk::get(&a.db.lock().unwrap(), id)?;
        say(&a, talk.project_id, id, talk::again(&talk, &history::claude_home())?)
    })
    .await
}

#[tauri::command]
pub async fn harness_talk_cancel(app: Managed<'_, App>, id: i64) -> Result<(), String> {
    blocking(app, move |a| {
        a.harness.cancel(id);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn harness_talk_remove(app: Managed<'_, App>, id: i64) -> Result<(), String> {
    blocking(app, move |a| talk::remove(&a.db.lock().unwrap(), id)).await
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Passa a conversa para o terminal (devolve o comando) ou de volta para o app.
#[tauri::command]
pub async fn harness_talk_terminal(app: Managed<'_, App>, id: i64, on: bool) -> Result<String, String> {
    blocking(app, move |a| {
        if !on {
            talk::set_terminal(&a.db.lock().unwrap(), id, false)?;
            return Ok(String::new());
        }
        let talk = talk::get(&a.db.lock().unwrap(), id)?;
        let launch = launch(&a, talk.project_id)?;
        if history::file(&launch.home, &talk.session).is_none() {
            return Err(ts!("Esta conversa ainda não começou no Claude Code.", "This conversation has not started in Claude Code yet.").into());
        }
        talk::set_terminal(&a.db.lock().unwrap(), id, true)?;
        Ok(format!("{} --plugin-dir {} --resume {}", quoted(&launch.claude.path), quoted(&launch.plugin.to_string_lossy()), talk.session))
    })
    .await
}

// ---------------------------------------------------------------- a execução das fases

fn repo(location: &Location) -> Result<Repo, String> {
    git::locate(location)?.at_root()?.ok_or_else(|| ts!("O projeto não usa Git. O ralph guarda cada fase em um commit.", "The project does not use Git. ralph saves each phase in a commit.").into())
}

fn locked(a: &App, project: i64) -> Result<Vec<String>, String> {
    crate::db::locked_branches(&a.db.lock().unwrap(), project)
}

fn logs(a: &App) -> PathBuf {
    a.data_dir.join("harness-runs")
}

#[derive(Serialize)]
pub struct Before {
    branch: String,
    /// A branch atual não serve: precisa de outra.
    needs_branch: bool,
    /// A sugestão, e se ela já existe.
    suggested: String,
    exists: bool,
    /// Sem um primeiro commit não há de onde criar a branch.
    no_commits: bool,
    plan_files: Vec<String>,
    other_files: Vec<String>,
    test_cmd: String,
    sail: bool,
    engines: Vec<&'static str>,
    phases: Vec<run::Phase>,
    outside: bool,
    /// O plano nasceu de uma issue: o texto dela é de outras pessoas.
    issue: Option<IssueRef>,
}

#[tauri::command]
pub async fn harness_run_before(app: Managed<'_, App>, project: i64, path: String) -> Result<Before, String> {
    blocking(app, move |a| {
        let location = place(&a, project)?;
        let root = PathBuf::from(&location.host_dir);
        let repo = repo(&location)?;
        let text = docs::read(&root, &path)?.text;
        let (runs, issue) = {
            let db = a.db.lock().unwrap();
            (run::list(&db, project)?, job::origin(&db, project, &path)?.1)
        };
        let branch = repo.head()?.branch;
        let slug = path.strip_prefix(".spec/features/").and_then(|p| p.split('/').next()).unwrap_or(if path == security::FIXES { ts!("correcoes-de-seguranca", "security-fixes") } else { ts!("fases", "phases") });
        // Continua onde as fases anteriores deste plano estão.
        let last = runs.iter().find(|r| r.path == path).map(|r| r.branch.clone()).filter(|b| matches!(repo.branch_sha(b), Ok(Some(_))));
        let suggested = last.unwrap_or_else(|| format!("feat/{slug}"));
        let audit = path == security::SURFACE;
        let (mut plan_files, mut other_files) = run::pending(&repo)?;
        if audit {
            other_files.append(&mut plan_files);
        }
        let mut phases = run::phases(&text, &if audit { security::done(&root) } else { run::done(&root, &path, &text, &runs) });
        if !audit {
            stops::mark(&root, &path, &text, &mut phases);
        }
        Ok(Before {
            needs_branch: run::protected(&repo, &locked(&a, project)?, &branch),
            exists: matches!(repo.branch_sha(&suggested), Ok(Some(_))),
            suggested,
            branch,
            no_commits: repo.is_new()?,
            plan_files,
            other_files,
            test_cmd: run::test_command(&root),
            sail: run::sail(&root),
            engines: ["claude", "codex"].into_iter().filter(|e| ai::find_tool(e).is_some()).collect(),
            phases,
            outside: run::outside(&root),
            issue,
        })
    })
    .await
}

#[derive(Serialize)]
pub struct SecurityView {
    #[serde(flatten)]
    state: security::Security,
    /// O ambiente isolado é feito de contêineres.
    docker: bool,
    /// Sem ela a IA não consegue mapear nem triar.
    protection: bool,
}

#[tauri::command]
pub async fn harness_security(app: Managed<'_, App>, project: i64) -> Result<SecurityView, String> {
    blocking(app, move |a| {
        let root = root(&a, project)?;
        let docker = std::process::Command::new("docker").args(["compose", "version"]).stdin(std::process::Stdio::null()).output().is_ok_and(|o| o.status.success());
        Ok(SecurityView { state: security::read(&root, kit::verified(&a.data_dir).ok().as_deref()), docker, protection: kit::sandbox() })
    })
    .await
}

/// O comando que prepara o ambiente isolado no terminal: ele usa o Docker, e é a pessoa que autoriza cada passo.
#[tauri::command]
pub async fn harness_sandbox_command(app: Managed<'_, App>, project: i64) -> Result<String, String> {
    blocking(app, move |a| {
        let launch = launch(&a, project)?;
        if a.harness_runs.busy(project) {
            return Err(running());
        }
        let docker = kit::docker_dir(&a.data_dir)?;
        Ok(format!("env PATH={}:\"$PATH\" {} --plugin-dir {} /bc-harness:security:sandbox", quoted(&docker.to_string_lossy()), quoted(&launch.claude.path), quoted(&launch.plugin.to_string_lossy())))
    })
    .await
}

#[tauri::command]
pub async fn harness_first_commit(app: Managed<'_, App>, project: i64, files: Vec<String>) -> Result<(), String> {
    blocking(app, move |a| {
        if a.harness_runs.busy(project) {
            return Err(running());
        }
        // A conversa pode estar no meio de um documento.
        if a.harness.busy(project) {
            return Err(ts!("O Claude ainda está respondendo neste projeto. Espere ou cancele.", "Claude is still answering in this project. Wait or cancel.").into());
        }
        run::first_commit(&repo(&place(&a, project)?)?, &files)
    })
    .await
}

#[derive(Clone, Serialize)]
struct RunChanged {
    project: i64,
    path: String,
    /// running, waiting, phase, done, failed, stopped ou interrupted.
    status: String,
}

#[tauri::command]
pub async fn harness_run_start(app: Managed<'_, App>, project: i64, path: String, options: Options) -> Result<i64, String> {
    blocking(app, move |a| {
        let location = place(&a, project)?;
        let plugin = kit::verified(&a.data_dir)?;
        let ralph = plugin.join("scripts/ralph.sh");
        let tool = ai::find_tool(&options.engine).ok_or(ts!("A IA escolhida não foi encontrada. Abra Preparar.", "The chosen AI was not found. Open Set up."))?;
        let root = PathBuf::from(&location.host_dir);
        let launch = run::Launch { ralph, tools: Path::new(&tool.path).parent().map(Path::to_path_buf).unwrap_or_default(), logs: logs(&a), root: root.clone() };
        let handle = a.handle.clone();
        let back = a.clone();
        let name = a.project(project).map(|p| p.name).unwrap_or_default();
        let notify: run::Notify = Arc::new(move |r: &Run, status: &str| {
            if r.ended_at.is_some() {
                job::finish(&back, r);
            }
            back.remote.run_news(r, status, &name);
            let _ = handle.emit("harness-run", RunChanged { project: r.project_id, path: r.path.clone(), status: status.into() });
        });
        a.harness_runs.start(&a.db, project, launch, notify, || {
            // Depois da reserva: uma conversa que começar agora já é recusada.
            if a.harness.busy(project) {
                return Err(ts!("O Claude ainda está respondendo neste projeto. Espere ou cancele.", "Claude is still answering in this project. Wait or cancel.").into());
            }
            crate::work_start::no_terminal(&a, project, "")?;
            let repo = repo(&location)?;
            if path == security::SURFACE {
                return run::ready_audit(&root, &repo, security::sandbox_state(&root, &plugin).0, &options);
            }
            let mut run = run::ready(&root, &repo, &locked(&a, project)?, &path, &options)?;
            // Sem o trabalho a execução vale do mesmo jeito: ela só não aparece na lista deles.
            run.work = job::adopt(&a.db.lock().unwrap(), project, repo.dir(), &job::title(&root, &path), &run).unwrap_or_default();
            Ok(run)
        })
    })
    .await
}

#[derive(Serialize)]
pub struct RunView {
    run: Run,
    phases: Vec<run::Phase>,
    live: Option<run::Live>,
    log: String,
    commits: Vec<git::Commit>,
    /// O que ficou sem commit, só da última execução do projeto.
    left: Vec<String>,
    history: Vec<Run>,
    /// O trabalho desta execução ainda existe.
    work: bool,
}

/// A execução `id`, ou a última deste arquivo de fases.
#[tauri::command]
pub async fn harness_run(app: Managed<'_, App>, project: i64, path: String, id: Option<i64>) -> Result<Option<RunView>, String> {
    blocking(app, move |a| {
        let location = place(&a, project)?;
        let root = PathBuf::from(&location.host_dir);
        let all = run::list(&a.db.lock().unwrap(), project)?;
        let Some(run) = all.iter().find(|r| r.path == path && id.is_none_or(|id| r.id == id)).cloned() else { return Ok(None) };
        let run = if run.ended_at.is_some() && run.tokens.is_none() { job::measure(&a, run) } else { run };
        let work = sessions::get_session(&a.db.lock().unwrap(), &run.work).is_ok();
        let text = docs::read(&root, &path).map(|c| c.text).unwrap_or_default();
        let mut phases = run::phases(&text, &run.done);
        if !run.audit() {
            stops::mark(&root, &path, &text, &mut phases);
        }
        let live = a.harness_runs.pid(project, run.id).map(|pid| run::state_of(&root, pid, &mut phases));
        let (mut commits, mut left) = (vec![], vec![]);
        if let Ok(repo) = repo(&location) {
            let end = if run.end_commit.is_empty() { repo.head_sha().unwrap_or_default() } else { run.end_commit.clone() };
            commits = repo.only_in(&end, &[&run.start_commit]).unwrap_or_default();
            if live.is_none() && all.first().is_some_and(|r| r.id == run.id) && run.status != "done" && repo.head().is_ok_and(|h| h.branch == run.branch) {
                let (a, b) = run::pending(&repo)?;
                left = a.into_iter().chain(b).collect();
                left.sort();
            }
        }
        Ok(Some(RunView { log: run::log(&logs(&a), run.id), history: all.into_iter().filter(|r| r.path == path).collect(), run, phases, live, commits, left, work }))
    })
    .await
}

#[tauri::command]
pub async fn harness_run_stop(app: Managed<'_, App>, project: i64) -> Result<(), String> {
    blocking(app, move |a| {
        a.harness_runs.stop(project);
        Ok(())
    })
    .await
}

/// O que sobrou na pasta: vai para um commit (`keep`) ou para o stash.
#[tauri::command]
pub async fn harness_run_left(app: Managed<'_, App>, id: i64, keep: bool, files: Vec<String>) -> Result<(), String> {
    blocking(app, move |a| {
        let run = run::get(&a.db.lock().unwrap(), id)?;
        if a.harness_runs.busy(run.project_id) {
            return Err(running());
        }
        let repo = repo(&place(&a, run.project_id)?)?;
        if keep { run::keep(&repo, &run, &files) } else { run::shelve(&repo, &run, &files) }
    })
    .await
}
