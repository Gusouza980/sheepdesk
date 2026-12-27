//! PRs, code review e tarefas pelo celular. O celular grava um pedido em `pr_requests`;
//! este computador pega, confere tudo aqui (projeto liberado, número do PR, índices,
//! textos e limites), executa com as mesmas funções do app e grava a resposta.
//!
//! O token do GitHub/GitLab e a IA ficam neste computador. O celular só lê o resultado.
//! Ele não aprova, não pede mudanças, não mescla nem fecha PR: essas ações nem existem aqui.
//!
//! Submódulo de `remote`: usa o login, a fila e as permissões de lá.

use super::ai::valid_id;
use super::works::WorkAction;
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// Pedidos tratados ao mesmo tempo (um review demora; listar e abrir não podem esperar por ele).
const PARALLEL: usize = 4;
/// Maior número de PR aceito (o banco guarda como inteiro de 32 bits).
const NUMBER_MAX: u64 = 2_147_483_647;
const PATH_MAX: usize = 1000;
/// Maior resposta gravada no servidor (o banco recusa acima de 1,5 MB).
const RESULT_MAX: usize = 1_200_000;
/// A contagem de PRs do cartão do projeto é renovada depois disso.
const COUNTS_EVERY: u64 = 300;

/// O que este computador está fazendo pelos pedidos de PR.
#[derive(Clone, Default)]
pub(super) struct State {
    /// Pedidos em execução: id -> (projeto local, sinal de cancelar).
    running: Arc<Mutex<BTreeMap<String, (i64, Arc<AtomicBool>)>>>,
    /// PRs abertos, quantos pedem a sua revisão e quando foi contado, por projeto local.
    counts: Arc<Mutex<BTreeMap<i64, (usize, usize, u64)>>>,
    /// Tarefas criadas pelo celular na última hora, por projeto (limite local, além do banco).
    created: Arc<Mutex<BTreeMap<i64, Vec<u64>>>>,
}

/// Tarefas criadas pelo celular por hora, por projeto.
const CREATE_PER_HOUR: usize = 30;
const TITLE_MAX: usize = 200;
const NOTES_MAX: usize = 4000;

/// Uma tarefa nova pedida pelo celular, já conferida.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct NewTask {
    pub title: String,
    pub notes: String,
    pub priority: Option<String>,
    pub column: i64,
    pub due: Option<String>,
}

/// Data no formato AAAA-MM-DD e que existe no calendário.
fn valid_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let [y, m, d] = parts.as_slice() else { return false };
    if y.len() != 4 || m.len() != 2 || d.len() != 2 || !text.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return false;
    }
    let (y, m, d): (u32, u32, u32) = (y.parse().unwrap_or(0), m.parse().unwrap_or(0), d.parse().unwrap_or(0));
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    (2000..=2100).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= days[(m - 1) as usize]
}

/// Texto livre do celular: sem caracteres de controle (menos quebra de linha e tab no que permite).
pub(super) fn clean_text(text: &str, max: usize, lines: bool) -> Result<String, String> {
    let text = text.trim();
    if text.chars().count() > max {
        return Err(tr!("Texto grande demais (máximo de {max} caracteres).", "Text too long (at most {max} characters)."));
    }
    if text.chars().any(|c| c.is_control() && !(lines && (c == '\n' || c == '\t'))) {
        return Err(ts!("Texto com caracteres inválidos.", "Text with invalid characters.").into());
    }
    Ok(text.to_string())
}

#[derive(Deserialize)]
struct Request {
    id: String,
    project_id: String,
    kind: String,
    #[serde(default)]
    params: Value,
}

/// As únicas coisas que um pedido de PR pode provocar neste computador.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum PrAction {
    List,
    Detail(u64),
    Diff(u64, String),
    Review(u64),
    Tasks(u64, Vec<usize>),
    Comment { number: u64, indexes: Vec<usize>, body: String, repeat: bool },
    ProjectTasks,
    TaskCreate(NewTask),
    TaskMove { id: i64, column: i64 },
    Work(WorkAction),
}

impl PrAction {
    /// Lê o pedido. Tudo o que vem do servidor é tratado como hostil.
    fn parse(kind: &str, params: &Value) -> Result<Self, String> {
        if !(params.is_object() || params.is_null()) {
            return Err(ts!("Pedido inválido", "Invalid request").into());
        }
        if let Some(work) = WorkAction::parse(kind, params) {
            return work.map(PrAction::Work);
        }
        let number = || -> Result<u64, String> {
            params["number"].as_u64().filter(|n| (1..=NUMBER_MAX).contains(n)).ok_or_else(|| ts!("Número de PR inválido", "Invalid PR number").to_string())
        };
        let indexes = || -> Result<Vec<usize>, String> {
            let list = params["indexes"].as_array().ok_or(ts!("Escolha pelo menos um achado.", "Choose at least one finding."))?;
            if list.is_empty() || list.len() > crate::review::COMMENT_FINDINGS_MAX {
                return Err(ts!("Escolha entre 1 e 200 achados.", "Choose between 1 and 200 findings.").into());
            }
            let mut out: Vec<usize> = Vec::new();
            for v in list {
                let i = v.as_u64().filter(|i| *i < 10_000).ok_or(ts!("Achado inválido", "Invalid finding"))? as usize;
                if out.contains(&i) {
                    return Err(ts!("Achado repetido na escolha.", "Finding repeated in the selection.").into());
                }
                out.push(i);
            }
            Ok(out)
        };
        let column = |required: bool| -> Result<i64, String> {
            match &params["column"] {
                Value::Null if !required => Ok(0),
                v => v.as_u64().filter(|c| *c <= 3 && v.is_u64()).map(|c| c as i64).ok_or_else(|| ts!("Coluna inválida", "Invalid column").to_string()),
            }
        };
        Ok(match kind {
            "task_create" => {
                let title = clean_text(params["title"].as_str().ok_or(ts!("Escreva o título da tarefa.", "Write the task title."))?, TITLE_MAX, false)?;
                if title.is_empty() {
                    return Err(ts!("Escreva o título da tarefa.", "Write the task title.").into());
                }
                let notes = match &params["notes"] {
                    Value::Null => String::new(),
                    Value::String(n) => clean_text(n, NOTES_MAX, true)?,
                    _ => return Err(ts!("Notas inválidas", "Invalid notes").into()),
                };
                let priority = match &params["priority"] {
                    Value::Null => None,
                    Value::String(p) if ["urgente", "alto", "medio", "baixo"].contains(&p.as_str()) => Some(p.clone()),
                    _ => return Err(ts!("Prioridade inválida", "Invalid priority").into()),
                };
                let due = match &params["due"] {
                    Value::Null => None,
                    Value::String(d) if valid_date(d) => Some(d.clone()),
                    _ => return Err(ts!("Prazo inválido", "Invalid duration").into()),
                };
                PrAction::TaskCreate(NewTask { title, notes, priority, column: column(false)?, due })
            }
            "task_move" => {
                let id = params["id"].as_u64().filter(|i| (1..=i64::MAX as u64).contains(i)).ok_or(ts!("Tarefa inválida", "Invalid task"))? as i64;
                PrAction::TaskMove { id, column: column(true)? }
            }
            "list" => PrAction::List,
            "project_tasks" => PrAction::ProjectTasks,
            "detail" => PrAction::Detail(number()?),
            "review" => PrAction::Review(number()?),
            "diff" => {
                let path = params["path"].as_str().unwrap_or("");
                if !valid_path(path) {
                    return Err(ts!("Arquivo inválido", "Invalid file").into());
                }
                PrAction::Diff(number()?, path.to_string())
            }
            "tasks" => PrAction::Tasks(number()?, indexes()?),
            "comment" => {
                let body = crate::review::check_comment(params["body"].as_str().ok_or(ts!("O comentário está vazio.", "The comment is empty."))?)?;
                let repeat = match &params["repeat"] {
                    Value::Null => false,
                    Value::Bool(b) => *b,
                    _ => return Err(ts!("Pedido inválido", "Invalid request").into()),
                };
                PrAction::Comment { number: number()?, indexes: indexes()?, body, repeat }
            }
            _ => return Err(ts!("Pedido inválido", "Invalid request").into()),
        })
    }
}

/// Caminho de arquivo do PR: só serve para achar o arquivo na lista que o GitHub/GitLab
/// devolve; nunca vira caminho no disco. Mesmo assim, nada de controle, absoluto ou `..`.
pub(super) fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.chars().count() <= PATH_MAX
        && !path.starts_with('/')
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|part| part == ".." || part.is_empty())
}

/// Esconde senhas e tokens óbvios em todos os textos da resposta, menos endereços e hashes.
fn redact_value(value: &mut Value) {
    match value {
        Value::String(text) => *text = full::redact(text),
        Value::Array(list) => list.iter_mut().for_each(redact_value),
        Value::Object(map) => {
            for (key, v) in map.iter_mut() {
                if !matches!(key.as_str(), "url" | "id" | "token" | "head_sha" | "path" | "previous" | "file" | "head" | "base" | "repository" | "target") {
                    redact_value(v);
                }
            }
        }
        _ => {}
    }
}

pub(super) trait PrHost: Clone + Send + Sync + 'static {
    fn pr_list(&self, local: i64) -> Result<Value, String>;
    fn pr_detail(&self, local: i64, number: u64) -> Result<Value, String>;
    fn pr_diff(&self, local: i64, number: u64, path: &str) -> Result<Value, String>;
    fn pr_review(&self, local: i64, number: u64, progress: &dyn Fn(&str), cancel: Arc<AtomicBool>) -> Result<Value, String>;
    fn pr_tasks(&self, local: i64, number: u64, indexes: &[usize]) -> Result<Value, String>;
    fn pr_comment(&self, local: i64, number: u64, indexes: &[usize], body: &str, repeat: bool) -> Result<Value, String>;
    fn project_tasks(&self, local: i64) -> Result<Value, String>;
    fn task_create(&self, local: i64, task: &NewTask) -> Result<Value, String>;
    fn task_move(&self, local: i64, id: i64, column: i64) -> Result<Value, String>;
    fn work(&self, local: i64, action: &WorkAction, cancel: &AtomicBool) -> Result<Value, String>;
    /// Nome do projeto, para o registro de auditoria.
    fn name(&self, local: i64) -> String {
        tr!("projeto {local}", "project {local}")
    }
}

impl PrHost for App {
    fn pr_list(&self, local: i64) -> Result<Value, String> {
        self.remote_pr_list(local)
    }
    fn pr_detail(&self, local: i64, number: u64) -> Result<Value, String> {
        self.remote_pr_detail(local, number)
    }
    fn pr_diff(&self, local: i64, number: u64, path: &str) -> Result<Value, String> {
        self.remote_pr_diff(local, number, path)
    }
    fn pr_review(&self, local: i64, number: u64, progress: &dyn Fn(&str), cancel: Arc<AtomicBool>) -> Result<Value, String> {
        self.remote_pr_review(local, number, progress, cancel)
    }
    fn pr_tasks(&self, local: i64, number: u64, indexes: &[usize]) -> Result<Value, String> {
        self.remote_pr_tasks(local, number, indexes)
    }
    fn pr_comment(&self, local: i64, number: u64, indexes: &[usize], body: &str, repeat: bool) -> Result<Value, String> {
        self.remote_pr_comment(local, number, indexes, body, repeat)
    }
    fn project_tasks(&self, local: i64) -> Result<Value, String> {
        self.remote_project_tasks(local)
    }
    fn task_create(&self, local: i64, task: &NewTask) -> Result<Value, String> {
        self.remote_task_create(local, &task.title, &task.notes, task.priority.as_deref(), task.column, task.due.as_deref())
    }
    fn task_move(&self, local: i64, id: i64, column: i64) -> Result<Value, String> {
        self.remote_task_move(local, id, column)
    }
    fn work(&self, local: i64, action: &WorkAction, cancel: &AtomicBool) -> Result<Value, String> {
        self.remote_work(local, action, cancel)
    }
    fn name(&self, local: i64) -> String {
        self.project(local).map(|p| p.name).unwrap_or_else(|_| tr!("projeto {local}", "project {local}"))
    }
}

impl Remote {
    /// Atualiza um pedido de PR. Com `insist`, tenta até a conexão voltar (o resultado importa).
    fn pr_put(&self, id: &str, from: &str, body: Value, insist: bool) -> bool {
        let path = format!("pr_requests?id=eq.{id}&status=eq.{from}");
        loop {
            if self.rest("PATCH", &path, body.clone()).is_ok() {
                return true;
            }
            if !insist || !self.enabled() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(if cfg!(test) { 10 } else { 5000 }));
        }
    }

    /// Pega no máximo um pedido de PR e começa a tratá-lo numa thread própria.
    pub(super) fn poll_pr<H: PrHost>(&self, host: &H) -> Result<Option<std::thread::JoinHandle<()>>, String> {
        let config = self.config();
        if config.pr.is_empty() || self.pr.running.lock().unwrap().len() >= PARALLEL {
            return Ok(None);
        }
        let claimed = self.rest("POST", "rpc/claim_pr_request", json!({ "p_machine": config.machine_id }))?;
        let Some(row) = claimed.get(0) else { return Ok(None) };
        let request: Request = serde_json::from_value(row.clone()).map_err(|e| e.to_string())?;
        if !valid_id(&request.id) {
            return Ok(None);
        }
        let (remote, host) = (self.pinned(), host.clone());
        let id = request.id.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.in_flight.lock().unwrap().insert(id.clone());
        // Registra antes de soltar a thread: o limite de pedidos simultâneos vale já no próximo ciclo.
        self.pr.running.lock().unwrap().insert(id.clone(), (-1, cancel.clone()));
        Ok(Some(std::thread::spawn(move || {
            remote.handle_pr(&host, request, cancel);
            remote.pr.running.lock().unwrap().remove(&id);
            remote.in_flight.lock().unwrap().remove(&id);
        })))
    }

    fn handle_pr<H: PrHost>(&self, host: &H, request: Request, cancel: Arc<AtomicBool>) {
        let config = self.config();
        let fail = |why: &str| {
            self.pr_put(&request.id, "running", json!({ "status": "failed", "error": tail(why, 1500), "progress": null }), true);
        };
        let Some(local) = config.projects.iter().find(|(_, id)| **id == request.project_id).map(|(k, _)| *k) else {
            return fail(ts!("Este projeto não está liberado neste computador", "This project is not allowed on this computer"));
        };
        if !config.pr.contains(&local) {
            return fail(ts!("PRs e code review pelo celular não estão liberados para este projeto neste computador", "PRs and code review from your phone are not allowed for this project on this computer"));
        }
        let action = match PrAction::parse(&request.kind, &request.params) {
            Ok(a) => a,
            Err(e) => return fail(&e),
        };
        let writes_tasks = matches!(action, PrAction::TaskCreate(_) | PrAction::TaskMove { .. });
        if writes_tasks && !config.tasks.contains(&local) {
            return fail(ts!("Criar e mover tarefas pelo celular não está liberado para este projeto neste computador", "Creating and moving tasks from the phone is not allowed for this project on this computer"));
        }
        if matches!(action, PrAction::Work(_)) && !config.work.contains(&local) {
            return fail(ts!("Acompanhar execuções e trabalhos pelo celular não está liberado para este projeto neste computador", "Following runs and work from the phone is not allowed for this project on this computer"));
        }
        if matches!(action, PrAction::Work(works::WorkAction::Reply { .. })) && !config.reply.contains(&local) {
            return fail(ts!("Responder à IA pelo celular não está liberado para este projeto neste computador", "Answering the AI from the phone is not allowed for this project on this computer"));
        }
        if let PrAction::TaskCreate(_) = action {
            let now = full::now();
            let mut created = self.pr.created.lock().unwrap();
            let list = created.entry(local).or_default();
            list.retain(|t| now.saturating_sub(*t) < 3600);
            if list.len() >= CREATE_PER_HOUR {
                drop(created);
                return fail(ts!("Limite de 30 tarefas criadas pelo celular por hora neste projeto.", "Limit of 30 tasks created from the phone per hour in this project."));
            }
            list.push(now);
        }
        if let Some(entry) = self.pr.running.lock().unwrap().get_mut(&request.id) {
            entry.0 = local;
        }
        let name = host.name(local);
        let outcome = match &action {
            PrAction::List => host.pr_list(local),
            PrAction::Detail(n) => host.pr_detail(local, *n),
            PrAction::Diff(n, path) => host.pr_diff(local, *n, path),
            PrAction::Review(n) => {
                self.audit(&name, ts!("PR pelo celular", "PR from the phone"), &tr!("Code review do PR #{n}", "Code review of PR #{n}"), ts!("iniciado", "started"), on_phone());
                let (host, n, cancel) = (host.clone(), *n, cancel.clone());
                self.watch(&request.id, cancel.clone(), move |progress| host.pr_review(local, n, progress, cancel))
            }
            PrAction::Work(work) => {
                let result = if matches!(work, WorkAction::Review(_)) {
                    let (host, work, cancel) = (host.clone(), work.clone(), cancel.clone());
                    self.watch(&request.id, cancel.clone(), move |_| host.work(local, &work, &cancel))
                } else {
                    host.work(local, work, &cancel)
                };
                if let Some(what) = work.audit() {
                    self.audit(&name, ts!("trabalhos pelo celular", "work from the phone"), &what, if result.is_ok() { ts!("feito", "done") } else { ts!("falhou", "failed") }, on_phone());
                }
                result
            }
            PrAction::Tasks(n, indexes) => host.pr_tasks(local, *n, indexes),
            PrAction::Comment { number, indexes, body, repeat } => {
                let result = host.pr_comment(local, *number, indexes, body, *repeat);
                let what = tr!("Comentário no PR #{number} ({} achado(s), {} caracteres)", "Comment on PR #{number} ({} finding(s), {} characters)", indexes.len(), body.chars().count());
                self.audit(&name, ts!("PR pelo celular", "PR from the phone"), &what, if result.is_ok() { ts!("postado", "posted") } else { ts!("falhou", "failed") }, on_phone());
                result
            }
            PrAction::ProjectTasks => host.project_tasks(local),
            PrAction::TaskCreate(task) => {
                let result = host.task_create(local, task);
                let id = result.as_ref().ok().and_then(|v| v["created"].as_i64()).map(|i| format!(" #{i}")).unwrap_or_default();
                let what = tr!("Criar tarefa{id} (coluna {}, {} caracteres)", "Create task{id} (column {}, {} characters)", task.column, task.title.chars().count() + task.notes.chars().count());
                self.audit(&name, ts!("tarefas pelo celular", "tasks from the phone"), &what, if result.is_ok() { ts!("criada", "created") } else { ts!("falhou", "failed") }, on_phone());
                result
            }
            PrAction::TaskMove { id, column } => {
                let result = host.task_move(local, *id, *column);
                self.audit(&name, ts!("tarefas pelo celular", "tasks from the phone"), &tr!("Mover tarefa #{id} para a coluna {column}", "Move task #{id} to column {column}"), if result.is_ok() { ts!("movida", "moved") } else { ts!("falhou", "failed") }, on_phone());
                result
            }
        };
        match outcome {
            Ok(mut value) => {
                if let PrAction::List = action {
                    self.remember_counts(local, &value);
                }
                redact_value(&mut value);
                let size = serde_json::to_string(&value).map(|t| t.len()).unwrap_or(usize::MAX);
                if size > RESULT_MAX {
                    return fail(ts!("A resposta ficou grande demais para enviar ao celular. Abra este PR no computador.", "The answer is too large to send to the phone. Open this PR on the computer."));
                }
                self.pr_put(&request.id, "running", json!({ "status": "done", "result": value, "progress": null, "error": null }), true);
            }
            Err(e) if e == crate::ai::CANCELLED || cancel.load(Ordering::Relaxed) => {
                self.pr_put(&request.id, "running", json!({ "status": "cancelled", "progress": null }), true);
            }
            Err(e) => fail(&full::redact(&e)),
        }
    }

    /// Roda o review numa thread e, enquanto isso, conta o andamento ao celular e
    /// atende o "Cancelar" de lá.
    fn watch(&self, id: &str, cancel: Arc<AtomicBool>, run: impl FnOnce(&dyn Fn(&str)) -> Result<Value, String> + Send + 'static) -> Result<Value, String> {
        let latest: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(Some(ts!("Começando o code review", "Starting the code review").into())));
        let worker = {
            let latest = latest.clone();
            std::thread::spawn(move || {
                run(&|stage| *latest.lock().unwrap() = Some(stage.chars().take(300).collect()))
            })
        };
        let mut reported: Option<String> = None;
        while !worker.is_finished() {
            std::thread::sleep(Duration::from_millis(if cfg!(test) { 30 } else { 2000 }));
            let now = latest.lock().unwrap().clone();
            let path = format!("pr_requests?id=eq.{id}&status=eq.running");
            let row = if now != reported {
                reported = now.clone();
                self.rest("PATCH", &path, json!({ "progress": now }))
            } else {
                self.rest("GET", &format!("{path}&select=cancel_requested"), Value::Null)
            };
            if row.is_ok_and(|r| r[0]["cancel_requested"] == true) {
                cancel.store(true, Ordering::Relaxed);
            }
        }
        worker.join().unwrap_or_else(|_| Err(ts!("Falha inesperada no code review", "Unexpected failure in the code review").into()))
    }

    fn remember_counts(&self, local: i64, list: &Value) {
        let total = list["total"].as_u64().unwrap_or(0) as usize;
        let requested = list["pulls"].as_array().map(|p| p.iter().filter(|x| x["review_requested"] == true).count()).unwrap_or(0);
        self.pr.counts.lock().unwrap().insert(local, (total, requested, full::now()));
    }

    /// O resumo do cartão do projeto: PRs abertos e tarefas por coluna. Só contagens.
    pub(super) fn pr_info(&self, local: i64, tasks: Option<[usize; 4]>) -> Value {
        let counts = self.pr.counts.lock().unwrap().get(&local).copied();
        json!({
            "prs": counts.map(|c| c.0),
            "review_requested": counts.map(|c| c.1),
            "prs_at": counts.map(|c| ai::iso_at(c.2)),
            "tasks": tasks,
        })
    }

    /// Projetos cuja contagem de PRs está velha (para a thread de fundo renovar).
    pub(super) fn pr_counts_due(&self) -> Vec<i64> {
        let config = self.config();
        if !config.enabled {
            return Vec::new();
        }
        let counts = self.pr.counts.lock().unwrap();
        let now = full::now();
        config.pr.iter().copied().filter(|id| counts.get(id).is_none_or(|c| now.saturating_sub(c.2) > COUNTS_EVERY)).collect()
    }

    pub(super) fn set_pr_counts(&self, local: i64, total: usize, requested: usize) {
        self.pr.counts.lock().unwrap().insert(local, (total, requested, full::now()));
    }

    /// Pede para parar o que está rodando (de um projeto, ou tudo).
    pub(super) fn cancel_pr(&self, project: Option<i64>) {
        for (local, cancel) in self.pr.running.lock().unwrap().values() {
            if project.is_none_or(|p| p == *local) {
                cancel.store(true, Ordering::Relaxed);
            }
        }
        match project {
            Some(p) => {
                self.pr.counts.lock().unwrap().remove(&p);
            }
            None => self.pr.counts.lock().unwrap().clear(),
        }
    }

    /// Encerra pedidos que constam como em execução mas que este processo não está tratando
    /// (o app reiniciou, ou a resposta se perdeu logo depois de pegar o pedido).
    pub(super) fn reconcile_pr(&self) -> Result<(), String> {
        let config = self.config();
        let rows = self.rest("GET", &format!("pr_requests?machine_id=eq.{}&status=eq.running&select=id", config.machine_id), Value::Null)?;
        for row in rows.as_array().into_iter().flatten() {
            let Some(id) = row["id"].as_str().filter(|i| valid_id(i)) else { continue };
            if self.in_flight.lock().unwrap().contains(id) {
                continue;
            }
            let body = json!({ "status": "failed", "progress": null, "error": ts!("O SheepDesk reiniciou ou perdeu a conexão no meio deste pedido. Tente de novo.", "SheepDesk restarted or lost the connection in the middle of this request. Try again.") });
            self.pr_put(id, "running", body, false);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};

    const ID: &str = "11111111-2222-3333-4444-555555555555";

    #[derive(Clone, Default)]
    struct Fake {
        calls: Arc<Mutex<Vec<String>>>,
        /// O review fica rodando até ser cancelado.
        slow: bool,
    }

    impl PrHost for Fake {
        fn pr_list(&self, local: i64) -> Result<Value, String> {
            self.calls.lock().unwrap().push(format!("list {local}"));
            Ok(json!({ "total": 3, "pulls": [{ "number": 1, "review_requested": true, "title": "token ghp_abcdefghijklmnopqrstuvwxyz0123456789 vazou" }] }))
        }
        fn pr_detail(&self, local: i64, number: u64) -> Result<Value, String> {
            self.calls.lock().unwrap().push(format!("detail {local} {number}"));
            Ok(json!({ "pull": { "body": "DB_PASSWORD=supersecreta123", "url": "https://github.com/o/r/pull/1" } }))
        }
        fn pr_diff(&self, local: i64, number: u64, path: &str) -> Result<Value, String> {
            self.calls.lock().unwrap().push(format!("diff {local} {number} {path}"));
            Err("Este arquivo não faz parte do PR.".into())
        }
        fn pr_review(&self, local: i64, number: u64, progress: &dyn Fn(&str), cancel: Arc<AtomicBool>) -> Result<Value, String> {
            self.calls.lock().unwrap().push(format!("review {local} {number}"));
            progress("Revisando o código: parte 1 de 2");
            let end = Instant::now() + Duration::from_secs(if self.slow { 10 } else { 0 });
            while Instant::now() < end {
                if cancel.load(Ordering::Relaxed) {
                    return Err(crate::ai::CANCELLED.into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(120));
            Ok(json!({ "review": { "findings": [] } }))
        }
        fn pr_tasks(&self, local: i64, number: u64, indexes: &[usize]) -> Result<Value, String> {
            self.calls.lock().unwrap().push(format!("tasks {local} {number} {indexes:?}"));
            Ok(json!({ "created": indexes.len() }))
        }
        fn pr_comment(&self, local: i64, number: u64, indexes: &[usize], body: &str, repeat: bool) -> Result<Value, String> {
            self.calls.lock().unwrap().push(format!("comment {local} {number} {indexes:?} {repeat} {}", body.len()));
            Ok(json!({ "url": "https://github.com/o/r/pull/1#issuecomment-1", "commented": indexes }))
        }
        fn project_tasks(&self, local: i64) -> Result<Value, String> {
            self.calls.lock().unwrap().push(format!("project_tasks {local}"));
            Ok(json!({ "counts": [1, 0, 0, 0] }))
        }
        fn task_create(&self, local: i64, task: &NewTask) -> Result<Value, String> {
            self.calls.lock().unwrap().push(format!("task_create {local} {task:?}"));
            Ok(json!({ "created": 41, "counts": [1, 0, 0, 0] }))
        }
        fn task_move(&self, local: i64, id: i64, column: i64) -> Result<Value, String> {
            self.calls.lock().unwrap().push(format!("task_move {local} {id} {column}"));
            if id == 404 {
                return Err("Esta tarefa é de outro projeto".into());
            }
            Ok(json!({ "moved": id }))
        }
        fn work(&self, local: i64, action: &WorkAction, _: &AtomicBool) -> Result<Value, String> {
            self.calls.lock().unwrap().push(format!("work {local} {action:?}"));
            Ok(json!({ "ship": { "token": "0123456789abcdef0123456789abcdef" }, "patch": "+ghp_abcdefghijklmnopqrstuvwxyz0123456789" }))
        }
    }

    /// Supabase falso: entrega `claim` na fila, responde ao "cancelar?" e anota o que recebe.
    fn server(claim: String, cancel: bool) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0;
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                log.lock().unwrap().push(format!("{} {}", first.trim(), String::from_utf8_lossy(&body)));
                let reply = if first.contains("claim_pr_request") {
                    claim.clone()
                } else if cancel && first.starts_with("GET") && first.contains("cancel_requested") {
                    r#"[{"cancel_requested":true}]"#.to_string()
                } else if first.starts_with("GET /rest/v1/pr_requests?machine_id") {
                    format!(r#"[{{"id":"{ID}"}},{{"id":"99999999-2222-3333-4444-555555555555"}},{{"id":"../../x"}}]"#)
                } else {
                    "[]".to_string()
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
            }
        });
        (base, seen)
    }

    fn remote(base: String, pr: bool) -> Remote {
        let dir = std::env::temp_dir().join(format!("sheepdesk-remote-pr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Remote {
            path: dir.join("remote.json"),
            config: Arc::new(Mutex::new(Config {
                server: Some(Server::test(base)),
                enabled: true,
                machine_id: "m1".into(),
                projects: BTreeMap::from([(7, "p1".to_string())]),
                pr: if pr { BTreeSet::from([7]) } else { BTreeSet::new() },
                ..Default::default()
            })),
            session: Arc::new(Mutex::new(Session { access: "t".into(), valid_until: Some(Instant::now() + Duration::from_secs(600)) })),
            error: Default::default(),
            secrets: crate::secrets::Secrets::new("dev.sheepdesk.test".into(), dir),
            busy: Default::default(),
            in_flight: Default::default(),
            full: Default::default(),
            pr: Default::default(),
            push: Default::default(),
            digest: Default::default(),
            work: Default::default(),
            schema: Default::default(),
            mfa: Default::default(),
            epoch: Default::default(),
            pin: None,
        }
    }

    fn claim(kind: &str, params: Value) -> String {
        json!([{ "id": ID, "project_id": "p1", "kind": kind, "params": params }]).to_string()
    }

    /// Pega um pedido e espera terminar. Devolve o que o servidor recebeu.
    fn run(kind: &str, params: Value, host: &Fake, pr: bool) -> String {
        let (base, seen) = server(claim(kind, params), false);
        let remote = remote(base, pr);
        if let Some(worker) = remote.poll_pr(host).unwrap() {
            worker.join().unwrap();
        }
        assert!(remote.pr.running.lock().unwrap().is_empty() && remote.in_flight.lock().unwrap().is_empty());
        let all = seen.lock().unwrap().join("\n");
        all
    }

    #[test]
    fn lista_e_detalhe_voltam_com_segredos_escondidos() {
        let host = Fake::default();
        let seen = run("list", json!({}), &host, true);
        assert!(seen.contains(r#""status":"done""#) && seen.contains("vazou"), "{seen}");
        assert!(!seen.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"), "token escondido: {seen}");
        let seen = run("detail", json!({ "number": 12 }), &host, true);
        assert!(!seen.contains("supersecreta123") && seen.contains("https://github.com/o/r/pull/1"), "{seen}");
        assert_eq!(*host.calls.lock().unwrap(), ["list 7", "detail 7 12"]);
    }

    #[test]
    fn sem_a_chave_do_projeto_nada_executa() {
        let host = Fake::default();
        let seen = run("list", json!({}), &host, false);
        assert!(seen.is_empty(), "nem pede à fila: {seen}");
        // Mesmo que o servidor entregue, o pedido de um projeto sem a chave falha aqui.
        let (base, seen) = server(claim("list", json!({})), false);
        let remote = remote(base, true);
        remote.config.lock().unwrap().pr.clear();
        remote.config.lock().unwrap().pr.insert(99);
        remote.poll_pr(&host).unwrap().unwrap().join().unwrap();
        assert!(host.calls.lock().unwrap().is_empty());
        assert!(seen.lock().unwrap().join("\n").contains("não estão liberados"));
    }

    #[test]
    fn projeto_de_outro_computador_nao_executa() {
        let host = Fake::default();
        let (base, seen) = server(json!([{ "id": ID, "project_id": "outro", "kind": "list", "params": {} }]).to_string(), false);
        remote(base, true).poll_pr(&host).unwrap().unwrap().join().unwrap();
        assert!(host.calls.lock().unwrap().is_empty());
        assert!(seen.lock().unwrap().join("\n").contains(r#""status":"failed""#));
    }

    #[test]
    fn entradas_hostis_sao_recusadas() {
        let host = Fake::default();
        let bad = [
            ("shell", json!({ "cmd": "rm -rf ~" })),
            ("merge", json!({ "number": 1 })),
            ("detail", json!({ "number": -1 })),
            ("detail", json!({ "number": "1; drop table" })),
            ("detail", json!({ "number": 99_999_999_999u64 })),
            ("review", json!({})),
            ("diff", json!({ "number": 1, "path": "../../etc/passwd" })),
            ("diff", json!({ "number": 1, "path": "/etc/passwd" })),
            ("diff", json!({ "number": 1, "path": "a\nb" })),
            ("tasks", json!({ "number": 1, "indexes": [] })),
            ("tasks", json!({ "number": 1, "indexes": [1, 1] })),
            ("tasks", json!({ "number": 1, "indexes": ["0"] })),
            ("tasks", json!({ "number": 1, "indexes": (0..201).collect::<Vec<_>>() })),
            ("comment", json!({ "number": 1, "indexes": [0], "body": "   " })),
            ("comment", json!({ "number": 1, "indexes": [0], "body": "x".repeat(60_001) })),
            ("comment", json!({ "number": 1, "indexes": [0], "body": "ok", "repeat": "sim" })),
            ("list", json!("texto")),
        ];
        for (kind, params) in bad {
            let seen = run(kind, params.clone(), &host, true);
            assert!(seen.contains(r#""status":"failed""#), "{kind} {params}: {seen}");
        }
        assert!(host.calls.lock().unwrap().is_empty(), "{:?}", host.calls.lock().unwrap());
    }

    #[test]
    fn id_que_nao_e_uuid_nem_e_tratado() {
        let host = Fake::default();
        let (base, seen) = server(json!([{ "id": "../x", "project_id": "p1", "kind": "list", "params": {} }]).to_string(), false);
        assert!(remote(base, true).poll_pr(&host).unwrap().is_none());
        assert!(host.calls.lock().unwrap().is_empty());
        assert!(!seen.lock().unwrap().iter().any(|l| l.starts_with("PATCH")));
    }

    #[test]
    fn comentario_tarefas_e_tarefas_do_projeto_chegam_ao_app() {
        let host = Fake::default();
        let seen = run("comment", json!({ "number": 5, "indexes": [2, 0], "body": "  Texto final do celular  ", "repeat": true }), &host, true);
        assert!(seen.contains("issuecomment-1") && seen.contains(r#""status":"done""#), "{seen}");
        run("tasks", json!({ "number": 5, "indexes": [1] }), &host, true);
        run("project_tasks", json!({}), &host, true);
        assert_eq!(*host.calls.lock().unwrap(), ["comment 7 5 [2, 0] true 22", "tasks 7 5 [1]", "project_tasks 7"]);
        let audit = std::fs::read_to_string(remote(String::new(), true).audit_file()).unwrap_or_default();
        assert!(audit.contains("Comentário no PR #5 (2 achado(s), 22 caracteres)\tpostado\tcelular"), "{audit}");
        assert!(!audit.contains("Texto final"), "o texto do comentário não vai para o registro");
    }

    #[test]
    fn review_conta_o_andamento_e_termina() {
        let host = Fake::default();
        let seen = run("review", json!({ "number": 9 }), &host, true);
        assert!(seen.contains("parte 1 de 2"), "andamento enviado: {seen}");
        assert!(seen.contains(r#""status":"done""#), "{seen}");
        let audit = std::fs::read_to_string(remote(String::new(), true).audit_file()).unwrap_or_default();
        assert!(audit.contains("Code review do PR #9\tiniciado\tcelular"), "{audit}");
    }

    #[test]
    fn cancelar_pelo_celular_para_o_review() {
        let host = Fake { slow: true, ..Default::default() };
        let (base, seen) = server(claim("review", json!({ "number": 9 })), true);
        let started = Instant::now();
        remote(base, true).poll_pr(&host).unwrap().unwrap().join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(5), "não esperou o review inteiro");
        assert!(seen.lock().unwrap().join("\n").contains(r#""status":"cancelled""#));
    }

    #[test]
    fn desligar_o_projeto_cancela_o_que_esta_rodando() {
        let host = Fake { slow: true, ..Default::default() };
        let (base, seen) = server(claim("review", json!({ "number": 9 })), false);
        let remote = remote(base, true);
        let worker = remote.poll_pr(&host).unwrap().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        remote.cancel_pr(Some(7));
        worker.join().unwrap();
        assert!(seen.lock().unwrap().join("\n").contains(r#""status":"cancelled""#));
    }

    #[test]
    fn no_maximo_quatro_pedidos_ao_mesmo_tempo() {
        let host = Fake::default();
        let (base, seen) = server(claim("list", json!({})), false);
        let remote = remote(base, true);
        for i in 0..PARALLEL {
            remote.pr.running.lock().unwrap().insert(format!("x{i}"), (7, Default::default()));
        }
        assert!(remote.poll_pr(&host).unwrap().is_none());
        assert!(seen.lock().unwrap().is_empty(), "nem pediu à fila");
    }

    #[test]
    fn reinicio_encerra_o_que_ficou_pela_metade() {
        let (base, seen) = server("[]".into(), false);
        let remote = remote(base, true);
        remote.in_flight.lock().unwrap().insert(ID.into());
        remote.reconcile_pr().unwrap();
        let patches: Vec<String> = seen.lock().unwrap().iter().filter(|l| l.starts_with("PATCH")).cloned().collect();
        assert_eq!(patches.len(), 1, "{patches:?}");
        assert!(patches[0].contains("99999999-2222") && patches[0].contains("reiniciou"), "{patches:?}");
    }

    #[test]
    fn contagens_do_cartao_vem_da_lista() {
        let host = Fake::default();
        let (base, _) = server(claim("list", json!({})), false);
        let remote = remote(base, true);
        assert_eq!(remote.pr_counts_due(), vec![7]);
        remote.poll_pr(&host).unwrap().unwrap().join().unwrap();
        let info = remote.pr_info(7, Some([1, 2, 0, 3]));
        assert_eq!((info["prs"].as_u64(), info["review_requested"].as_u64()), (Some(3), Some(1)));
        assert_eq!(info["tasks"], json!([1, 2, 0, 3]));
        assert!(remote.pr_counts_due().is_empty());
        remote.cancel_pr(None);
        assert_eq!(remote.pr_info(7, None)["prs"], Value::Null);
    }

    fn remote_tasks(base: String) -> Remote {
        let r = remote(base, true);
        r.config.lock().unwrap().tasks.insert(7);
        r
    }

    #[test]
    fn criar_e_mover_tarefas_pelo_celular() {
        let host = Fake::default();
        let params = json!({ "title": "  Arrumar o botão  ", "notes": "linha 1\nlinha 2", "priority": "alto", "column": 1, "due": "2026-12-31" });
        let (base, seen) = server(claim("task_create", params), false);
        remote_tasks(base).poll_pr(&host).unwrap().unwrap().join().unwrap();
        assert!(seen.lock().unwrap().join("\n").contains(r#""status":"done""#));
        let (base, _) = server(claim("task_move", json!({ "id": 12, "column": 3 })), false);
        remote_tasks(base).poll_pr(&host).unwrap().unwrap().join().unwrap();
        let calls = host.calls.lock().unwrap().clone();
        assert_eq!(calls[0], r#"task_create 7 NewTask { title: "Arrumar o botão", notes: "linha 1\nlinha 2", priority: Some("alto"), column: 1, due: Some("2026-12-31") }"#);
        assert_eq!(calls[1], "task_move 7 12 3");
        let audit = std::fs::read_to_string(remote(String::new(), true).audit_file()).unwrap_or_default();
        assert!(audit.contains("Criar tarefa #41 (coluna 1, 30 caracteres)\tcriada\tcelular"), "{audit}");
        assert!(audit.contains("Mover tarefa #12 para a coluna 3\tmovida\tcelular"), "{audit}");
        assert!(!audit.contains("Arrumar o botão") && !audit.contains("linha 1"), "o texto não vai para o registro");
        // Tarefa de outro projeto: o app recusa e o celular recebe o erro.
        let (base, seen) = server(claim("task_move", json!({ "id": 404, "column": 0 })), false);
        remote_tasks(base).poll_pr(&host).unwrap().unwrap().join().unwrap();
        assert!(seen.lock().unwrap().join("\n").contains("outro projeto"));
    }

    #[test]
    fn trabalhos_so_com_a_chave_propria_e_o_que_muda_algo_fica_na_auditoria() {
        let host = Fake::default();
        let ship = json!({ "id": "ai-1-2", "token": "0123456789abcdef", "title": "Título", "body": "corpo secreto", "draft": true, "leave_out": false });
        // Os PRs liberados não bastam.
        for (kind, params) in [("works", json!({})), ("run_stop", json!({ "run": 3 })), ("work_ship", ship.clone())] {
            assert!(run(kind, params, &host, true).contains("não está liberado"), "{kind}");
        }
        assert!(host.calls.lock().unwrap().is_empty());
        let go = |kind: &str, params: Value| {
            let (base, seen) = server(claim(kind, params), false);
            let r = remote(base, true);
            r.config.lock().unwrap().work.insert(7);
            r.poll_pr(&host).unwrap().unwrap().join().unwrap();
            let all = seen.lock().unwrap().join("\n");
            all
        };
        let seen = go("work", json!({ "id": "ai-1-2" }));
        assert!(seen.contains("0123456789abcdef0123456789abcdef"), "a assinatura do envio chega inteira: {seen}");
        assert!(!seen.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"), "{seen}");
        for (kind, params) in [("work_ship", ship), ("work_review", json!({ "id": "ai-1-2" })), ("run_stop", json!({ "run": 3 }))] {
            assert!(go(kind, params).contains(r#""status":"done""#), "{kind}");
        }
        // Ver os trabalhos não basta para responder à IA.
        let reply = json!({ "id": "ai-1-2", "turn": 5, "text": "resposta secreta" });
        assert!(go("work_reply", reply.clone()).contains("não está liberado"));
        let (base, seen) = server(claim("work_reply", reply), false);
        let r = remote(base, true);
        r.config.lock().unwrap().work.insert(7);
        r.config.lock().unwrap().reply.insert(7);
        r.poll_pr(&host).unwrap().unwrap().join().unwrap();
        assert!(seen.lock().unwrap().join("\n").contains(r#""status":"done""#));
        // Começar uma execução não existe pelo celular.
        assert!(go("run_start", json!({ "run": 3 })).contains("Pedido inválido"));
        assert_eq!(host.calls.lock().unwrap().len(), 5);
        let audit = std::fs::read_to_string(remote(String::new(), true).audit_file()).unwrap_or_default();
        for line in ["Enviar o trabalho ai-1-2 para o PR\tfeito\tcelular", "Revisar o trabalho ai-1-2 com outra IA\tfeito\tcelular", "Parar a execução 3\tfeito\tcelular", "Responder à IA no trabalho ai-1-2\tfeito\tcelular"] {
            assert!(audit.contains(line), "{line}: {audit}");
        }
        assert!(!audit.contains("corpo secreto") && !audit.contains("resposta secreta"));
    }

    #[test]
    fn tarefas_so_com_a_chave_e_com_entradas_validas() {
        let host = Fake::default();
        // PRs liberados, mas não as tarefas: nada chega ao app.
        let seen = run("task_create", json!({ "title": "x" }), &host, true);
        assert!(seen.contains("não está liberado"), "{seen}");
        let seen = run("task_move", json!({ "id": 1, "column": 0 }), &host, true);
        assert!(seen.contains("não está liberado"), "{seen}");
        let bad = [
            ("task_create", json!({})),
            ("task_create", json!({ "title": "   " })),
            ("task_create", json!({ "title": 5 })),
            ("task_create", json!({ "title": "x".repeat(201) })),
            ("task_create", json!({ "title": "a\u{7}b" })),
            ("task_create", json!({ "title": "a\nb" })),
            ("task_create", json!({ "title": "x", "notes": "n".repeat(4001) })),
            ("task_create", json!({ "title": "x", "notes": 3 })),
            ("task_create", json!({ "title": "x", "priority": "critico" })),
            ("task_create", json!({ "title": "x", "column": 4 })),
            ("task_create", json!({ "title": "x", "column": -1 })),
            ("task_create", json!({ "title": "x", "column": 1.0 })),
            ("task_create", json!({ "title": "x", "column": "1" })),
            ("task_create", json!({ "title": "x", "due": "2026-02-30" })),
            ("task_create", json!({ "title": "x", "due": "31/12/2026" })),
            ("task_create", json!({ "title": "x", "due": "2026-1-01" })),
            ("task_move", json!({ "id": 0, "column": 1 })),
            ("task_move", json!({ "id": -5, "column": 1 })),
            ("task_move", json!({ "id": "7", "column": 1 })),
            ("task_move", json!({ "id": 7 })),
            ("task_move", json!({ "id": 7, "column": 9 })),
            ("task_delete", json!({ "id": 7 })),
            ("task_edit", json!({ "id": 7, "title": "x" })),
        ];
        for (kind, params) in bad {
            let (base, seen) = server(claim(kind, params.clone()), false);
            remote_tasks(base).poll_pr(&host).unwrap().unwrap().join().unwrap();
            assert!(seen.lock().unwrap().join("\n").contains(r#""status":"failed""#), "{kind} {params}");
        }
        assert!(host.calls.lock().unwrap().is_empty(), "{:?}", host.calls.lock().unwrap());
        assert!(valid_date("2028-02-29") && !valid_date("2027-02-29") && !valid_date("1999-01-01"));
    }

    #[test]
    fn limite_de_tarefas_criadas_por_hora() {
        let host = Fake::default();
        let (base, seen) = server(claim("task_create", json!({ "title": "x" })), false);
        let remote = remote_tasks(base);
        remote.pr.created.lock().unwrap().insert(7, vec![full::now(); CREATE_PER_HOUR]);
        remote.poll_pr(&host).unwrap().unwrap().join().unwrap();
        assert!(seen.lock().unwrap().join("\n").contains("Limite de 30"));
        assert!(host.calls.lock().unwrap().is_empty());
        // Uma hora depois, volta a aceitar.
        remote.pr.created.lock().unwrap().insert(7, vec![full::now() - 3601; CREATE_PER_HOUR]);
        remote.poll_pr(&host).unwrap().unwrap().join().unwrap();
        assert_eq!(host.calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn caminhos_de_arquivo() {
        assert!(valid_path("src/app/a b.rs") && valid_path("ç/ñ.txt"));
        for p in ["", "/x", "../x", "a/../b", "a//b", "a\0b", "a\tb"] {
            assert!(!valid_path(p), "{p:?}");
        }
        assert!(!valid_path(&"a".repeat(1001)));
    }
}
