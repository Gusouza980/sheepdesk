//! A execução das fases com o ralph: um processo por projeto, acompanhado pelos arquivos que ele publica
//! em `.phases/state/`. O ralph é o original; aqui ficam as conferências, a parada e o histórico.

use super::{docs, security};
use crate::git::Repo;
use rusqlite::{params, Connection, Row};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS harness_runs (id INTEGER PRIMARY KEY AUTOINCREMENT, project_id INTEGER NOT NULL, path TEXT NOT NULL, plan TEXT NOT NULL, engine TEXT NOT NULL, model TEXT NOT NULL DEFAULT '',
  first INTEGER NOT NULL, last INTEGER NOT NULL, test_cmd TEXT NOT NULL DEFAULT '', branch TEXT NOT NULL, start_commit TEXT NOT NULL, end_commit TEXT NOT NULL DEFAULT '', done TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL, reason TEXT NOT NULL DEFAULT '', started_at INTEGER NOT NULL, ended_at INTEGER);
CREATE INDEX IF NOT EXISTS harness_runs_of ON harness_runs (project_id, path, id);";
/// Entraram depois. `tokens` e `cost` ficam nulos até o consumo ser lido.
const ADDED: [&str; 4] = ["work TEXT NOT NULL DEFAULT ''", "tested INTEGER NOT NULL DEFAULT 0", "tokens INTEGER", "cost REAL"];

/// Quanto esperar a IA sair sozinha depois do pedido para parar.
const LEAVE: Duration = Duration::from_secs(6);
const LEAVE_CLOSING: Duration = Duration::from_millis(2500);
const LOG_TAIL: u64 = 48 * 1024;
const LOG_COPY: u64 = 1024 * 1024;
pub const MODELS: [&str; 4] = ["", "opus", "sonnet", "haiku"];

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

// ---------------------------------------------------------------- histórico

#[derive(Clone, Debug, Serialize)]
pub struct Run {
    pub id: i64,
    pub project_id: i64,
    pub path: String,
    #[serde(skip)]
    pub plan: String,
    pub engine: String,
    pub model: String,
    pub first: u32,
    /// 0: até o fim.
    pub last: u32,
    pub test_cmd: String,
    pub branch: String,
    #[serde(skip)]
    pub start_commit: String,
    #[serde(skip)]
    pub end_commit: String,
    /// As fases prontas ao fim dela, contando as de antes.
    pub done: BTreeSet<u32>,
    /// running, done, failed, stopped ou interrupted.
    pub status: String,
    pub reason: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    /// O trabalho (`ai_agent_sessions`) desta execução; vazio se não deu para criar.
    pub work: String,
    /// Os testes passaram na última fase, no código que foi para o commit.
    #[serde(skip)]
    pub tested: bool,
    /// O que as sessões da IA gastaram. Nulo: ainda não foi lido.
    pub tokens: Option<i64>,
    pub cost: Option<f64>,
    /// De onde a branch parte e para onde o PR vai. Só vale ao começar.
    #[serde(skip)]
    pub base: String,
    /// Só na auditoria, e só ao começar: refaz o que não mudou.
    #[serde(skip)]
    pub full: bool,
}

impl Run {
    pub fn audit(&self) -> bool {
        self.path == security::SURFACE
    }
}

const COLUMNS: &str = "id, project_id, path, plan, engine, model, first, last, test_cmd, branch, start_commit, end_commit, done, status, reason, started_at, ended_at, work, tested, tokens, cost";

fn numbers(text: &str) -> BTreeSet<u32> {
    text.split(',').filter_map(|n| n.parse().ok()).collect()
}

fn joined(all: &BTreeSet<u32>) -> String {
    all.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
}

fn row(r: &Row) -> rusqlite::Result<Run> {
    Ok(Run {
        id: r.get(0)?,
        project_id: r.get(1)?,
        path: r.get(2)?,
        plan: r.get(3)?,
        engine: r.get(4)?,
        model: r.get(5)?,
        first: r.get(6)?,
        last: r.get(7)?,
        test_cmd: r.get(8)?,
        branch: r.get(9)?,
        start_commit: r.get(10)?,
        end_commit: r.get(11)?,
        done: numbers(&r.get::<_, String>(12)?),
        status: r.get(13)?,
        reason: r.get(14)?,
        started_at: r.get(15)?,
        ended_at: r.get(16)?,
        work: r.get(17)?,
        tested: r.get(18)?,
        tokens: r.get(19)?,
        cost: r.get(20)?,
        base: String::new(),
        full: false,
    })
}

/// Ao abrir o app nada está rodando. Nenhuma execução recomeça sozinha.
pub fn prepare(db: &Connection) -> Result<(), String> {
    db.execute_batch(SCHEMA).map_err(err)?;
    crate::harness::add_columns(db, "harness_runs", &ADDED)?;
    db.execute("UPDATE harness_runs SET status = 'interrupted', ended_at = ?1 WHERE status = 'running'", [crate::now()]).map(|_| ()).map_err(err)
}

/// Da mais nova para a mais antiga.
pub fn list(db: &Connection, project: i64) -> Result<Vec<Run>, String> {
    let mut stmt = db.prepare(&format!("SELECT {COLUMNS} FROM harness_runs WHERE project_id = ?1 ORDER BY id DESC LIMIT 200")).map_err(err)?;
    let rows = stmt.query_map([project], row).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn get(db: &Connection, id: i64) -> Result<Run, String> {
    db.query_row(&format!("SELECT {COLUMNS} FROM harness_runs WHERE id = ?1"), [id], row).map_err(|_| ts!("Esta execução não existe mais.", "This run no longer exists.").into())
}

pub fn forget_project(db: &Connection, project: i64) -> Result<(), String> {
    db.execute("DELETE FROM harness_runs WHERE project_id = ?1", [project]).map(|_| ()).map_err(err)
}

// ---------------------------------------------------------------- o plano e o que já foi feito

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Task {
    pub title: String,
    /// pending, running, done ou incomplete.
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Phase {
    pub num: u32,
    pub title: String,
    /// pending, running, done, failed ou skipped.
    pub status: String,
    /// A IA terminou, escreveu algo, os testes passam, outra IA confirmou.
    pub gates: Vec<String>,
    pub tasks: Vec<Task>,
    /// O plano pede uma aprovação antes desta fase.
    pub stop: Option<super::stops::Stop>,
}

fn unticked(line: &str) -> Option<&str> {
    let line = line.trim_start();
    line.strip_prefix("- [ ]").or_else(|| line.strip_prefix("- [x]")).map(str::trim)
}

pub fn phases(text: &str, done: &BTreeSet<u32>) -> Vec<Phase> {
    let mut all: Vec<Phase> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            let head = rest.strip_prefix("Phase ").and_then(|r| r.split_once(':')).and_then(|(n, t)| Some((n.trim().parse::<u32>().ok()?, t.trim())));
            inside = head.is_some();
            if let Some((num, title)) = head {
                let status = if done.contains(&num) { "done" } else { "pending" };
                all.push(Phase { num, title: title.into(), status: status.into(), gates: vec!["pending".into(); 4], tasks: vec![], stop: None });
            }
        } else if let (true, Some(task), Some(phase)) = (inside, unticked(line), all.last_mut()) {
            let title = task.trim_start_matches("**Task:**").replace("**", "").replace('`', "");
            phase.tasks.push(Task { title: crate::ssh::cut(title.trim(), 200), status: phase.status.clone() });
        }
    }
    all
}

/// Identifica o plano sem contar as caixas marcadas: a IA às vezes marca as tarefas no próprio arquivo.
pub fn plan_hash(text: &str) -> String {
    docs::hash(text.replace("- [x]", "- [ ]").as_bytes())
}

/// O que o ralph anotou, se for deste arquivo de fases.
fn noted(root: &Path, path: &str, text: &str) -> BTreeSet<u32> {
    let read = |name: &str| std::fs::read_to_string(root.join(".phases").join(name)).unwrap_or_default();
    let name = path.rsplit('/').next().unwrap_or(path);
    let stamp = format!("# stamp: {name}@sha256:{}", &docs::hash(text.as_bytes())[..12]);
    if read("manifest.txt").lines().next() != Some(stamp.as_str()) {
        return BTreeSet::new();
    }
    read(".progress").lines().filter_map(|l| l.trim().strip_prefix("phase-")?.strip_suffix(".md")?.parse().ok()).collect()
}

/// O ralph esquece o progresso ao trocar de plano; o histórico do app não.
pub fn done(root: &Path, path: &str, text: &str, runs: &[Run]) -> BTreeSet<u32> {
    let plan = plan_hash(text);
    let mut all = noted(root, path, text);
    if let Some(last) = runs.iter().find(|r| r.path == path && r.plan == plan) {
        all.extend(&last.done);
    }
    all
}

// ---------------------------------------------------------------- o estado publicado pelo ralph

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Live {
    /// running, waiting, finished ou failed; vazio enquanto o ralph não publicou nada.
    pub status: String,
    pub phase: u32,
    pub cycle: u32,
    pub cycles: u32,
    pub activity: String,
    pub last_error: String,
    #[serde(skip)]
    pub pid: u32,
}

/// Junta `run.tsv` e `live.tsv` às fases do plano. Linha estranha ou cortada é ignorada.
pub fn overlay(run: &str, live: &str, phases: &mut [Phase]) -> Live {
    let mut s = Live::default();
    for line in run.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f[..] {
            ["META", key, value] => match key {
                "status" => s.status = value.into(),
                "phase_cur" => s.phase = value.parse().unwrap_or(0),
                "cycle" => s.cycle = value.parse().unwrap_or(0),
                "cycle_max" => s.cycles = value.parse().unwrap_or(0),
                "pid" => s.pid = value.parse().unwrap_or(0),
                "activity" => s.activity = value.into(),
                "last_error" => s.last_error = value.into(),
                _ => {}
            },
            ["PHASE", num, status, _, gates, _] => {
                let gates: Vec<String> = gates.split(' ').map(String::from).collect();
                if let Some(p) = phases.iter_mut().find(|p| num.parse() == Ok(p.num)).filter(|_| gates.len() == 4) {
                    // Pulada por já estar pronta continua pronta.
                    if p.status != "done" || matches!(status, "running" | "failed" | "pending") {
                        p.status = status.into();
                    }
                    p.gates = gates;
                }
            }
            ["TASK", num, index, status, _] => {
                let phase = phases.iter_mut().find(|p| num.parse() == Ok(p.num) && (status == "finding" || (p.status != "done" && p.status != "skipped")));
                if let Some(t) = phase.and_then(|p| p.tasks.get_mut(index.parse::<usize>().ok()?.checked_sub(1)?)) {
                    t.status = status.into();
                }
            }
            _ => {}
        }
    }
    for p in phases.iter_mut().filter(|p| p.status == "done") {
        // Na auditoria um item pode terminar com um problema achado.
        p.tasks.iter_mut().filter(|t| t.status != "finding").for_each(|t| t.status = "done".into());
    }
    let Some(now) = phases.iter_mut().find(|p| p.num == s.phase && p.status == "running") else { return s };
    // Enquanto a IA escreve, o que ela está fazendo vem do outro arquivo.
    let writing = now.gates.iter().all(|g| g == "pending");
    let mut same = false;
    for line in live.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f[..] {
            ["PHASE", num] => same = num.parse() == Ok(now.num),
            ["ACTIVITY", what] if same && writing && s.status == "running" && !what.is_empty() => s.activity = what.into(),
            ["LIVE", index, status] if same && writing => {
                if let Some(t) = index.parse::<usize>().ok().and_then(|i| now.tasks.get_mut(i.checked_sub(1)?)).filter(|t| t.status != "done") {
                    t.status = status.into();
                }
            }
            _ => {}
        }
    }
    s
}

fn state_files(root: &Path) -> (String, String) {
    let read = |name: &str| std::fs::read(root.join(".phases/state").join(name)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    (read("run.tsv"), read("live.tsv"))
}

/// O estado, só se for do processo que o app abriu: o arquivo da execução anterior continua lá no começo.
pub fn state_of(root: &Path, pid: u32, phases: &mut [Phase]) -> Live {
    let (run, live) = state_files(root);
    if overlay(&run, "", &mut []).pid != pid || pid == 0 {
        return Live::default();
    }
    overlay(&run, &live, phases)
}

/// Há um ralph aberto fora do app nesta pasta? O arquivo sozinho não prova: ele fica para trás numa
/// queda, e o número do processo pode já ser de outro programa.
pub fn outside(root: &Path) -> bool {
    let s = overlay(&state_files(root).0, "", &mut []);
    let proc = PathBuf::from(format!("/proc/{}", s.pid));
    let ralph = std::fs::read(proc.join("cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains("ralph"));
    let here = match (std::fs::read_link(proc.join("cwd")), root.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    s.pid != 0 && ralph && here
}

// ---------------------------------------------------------------- conferências

/// O comando de teste que o ralph escolheria sozinho, na mesma ordem dele.
pub fn test_command(root: &Path) -> String {
    let has = |name: &str| root.join(name).is_file();
    let says = |name: &str, what: &str| std::fs::read_to_string(root.join(name)).is_ok_and(|t| t.contains(what));
    let script = |name: &str| std::fs::read_to_string(root.join(name)).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).is_some_and(|j| !j["scripts"]["test"].is_null());
    let found = if sail(root) {
        "vendor/bin/sail test"
    } else if script("composer.json") {
        "composer test"
    } else if has("artisan") {
        "php artisan test"
    } else if script("package.json") {
        "npm test"
    } else if has("pytest.ini") || says("pyproject.toml", "[tool.pytest") {
        "pytest"
    } else if has("go.mod") {
        "go test ./..."
    } else if has("Cargo.toml") {
        "cargo test"
    } else {
        ""
    };
    found.into()
}

/// Laravel com Sail: os testes rodam no container, que precisa estar no ar.
pub fn sail(root: &Path) -> bool {
    root.join("artisan").is_file() && (root.join("vendor/bin/sail").is_file() || std::fs::read_to_string(root.join("composer.json")).is_ok_and(|t| t.contains("laravel/sail")))
}

/// A branch em que o resto do projeto se junta. Vazia se não há como saber.
pub(crate) fn main_branch(repo: &Repo) -> String {
    let there = |b: &str| matches!(repo.branch_sha(b), Ok(Some(_)));
    match repo.main_ref() {
        Some(far) => Some(far.trim_start_matches("origin/").to_string()).filter(|b| there(b)).unwrap_or(far),
        None => ["main", "master"].into_iter().find(|b| there(b)).unwrap_or("").into(),
    }
}

/// Onde o ralph não pode commitar.
pub fn protected(repo: &Repo, locked: &[String], branch: &str) -> bool {
    let main = repo.main_ref().map(|m| m.trim_start_matches("origin/").to_string());
    branch.is_empty() || branch.starts_with('(') || ["main", "master"].contains(&branch) || main.as_deref() == Some(branch) || locked.iter().any(|l| l == branch)
}

/// Os documentos do plano e o resto do que está sem commit.
pub fn pending(repo: &Repo) -> Result<(Vec<String>, Vec<String>), String> {
    let mut all = Vec::new();
    for f in repo.changes()?.files {
        all.extend(f.orig);
        all.push(f.path);
    }
    all.sort();
    all.dedup();
    Ok(all.into_iter().partition(|p| p.starts_with(".spec/")))
}

/// O primeiro commit do repositório, só com os documentos do plano que a pessoa viu na tela.
pub fn first_commit(repo: &Repo, seen: &[String]) -> Result<(), String> {
    if !repo.is_new()? {
        return Err(ts!("O projeto já tem commits. Atualize a tela.", "The project already has commits. Refresh the screen.").into());
    }
    let (plan, others) = pending(repo)?;
    if !others.is_empty() || plan.is_empty() || plan != seen {
        return Err(ts!("A pasta mudou. Confira a lista e tente de novo.", "The folder changed. Check the list and try again.").into());
    }
    repo.commit_only(ts!("docs: plano do projeto", "docs: project plan"), &plan)
}

/// Sem isto, numa worktree, o ralph commitaria os próprios registros.
pub fn exclude(repo: &Repo) -> Result<(), String> {
    let file = repo.common_dir()?.join("info/exclude");
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    if text.lines().any(|l| l == "/.phases/") {
        return Ok(());
    }
    let gap = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
    let write = || {
        std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
        std::fs::OpenOptions::new().create(true).append(true).open(&file)?.write_all(format!("{gap}/.phases/\n").as_bytes())
    };
    write().map_err(|e: std::io::Error| tr!("Não consegui preparar o repositório: {e}", "Could not prepare the repository: {e}"))
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Options {
    pub engine: String,
    pub model: String,
    /// A fase em que começa.
    pub first: u32,
    /// Só a primeira, ou até o fim.
    pub all: bool,
    /// Até esta fase, quando o plano pede uma parada no meio. Zero: não vale.
    #[serde(default)]
    pub until: u32,
    pub test_cmd: String,
    /// Vazia: usa a branch atual.
    pub branch: String,
    pub commit_plan: bool,
    /// Na auditoria: refaz também o que não mudou desde a última.
    #[serde(default)]
    pub full: bool,
    pub accepted: bool,
}

/// Confere tudo, prepara a branch e commita só o plano. Devolve o registro pronto para começar.
/// Tudo que pode recusar vem antes da primeira mudança.
pub fn ready(root: &Path, repo: &Repo, locked: &[String], path: &str, o: &Options) -> Result<Run, String> {
    if !o.accepted {
        return Err(ts!("Confirme que a IA pode trabalhar sem pedir permissão.", "Confirm that the AI may work without asking for permission.").into());
    }
    if !["claude", "codex"].contains(&o.engine.as_str()) || !MODELS.contains(&o.model.as_str()) {
        return Err(ts!("IA desconhecida.", "Unknown AI.").into());
    }
    let test_cmd = o.test_cmd.trim();
    if test_cmd.contains(['\n', '\r', '\0']) {
        return Err(ts!("O comando de teste precisa caber em uma linha.", "The test command must fit on one line.").into());
    }
    if root.canonicalize().ok() != Path::new(repo.dir()).canonicalize().ok() {
        return Err(ts!("O ralph precisa que a pasta do projeto seja a raiz do repositório.", "ralph needs the project folder to be the root of the repository.").into());
    }
    if outside(root) {
        return Err(ts!("Já há um ralph rodando nesta pasta, fora do app. Espere ele terminar.", "ralph is already running in this folder, outside the app. Wait for it to finish.").into());
    }
    let plan = |text: &str| -> Result<u32, String> {
        let all = phases(text, &BTreeSet::new());
        if text.lines().any(|l| l.starts_with("## Phase") && !docs::phase(l)) || all.is_empty() {
            return Err(ts!("O arquivo de fases está fora do formato. Ajuste antes de executar.", "The phases file is in the wrong format. Fix it before running.").into());
        }
        if o.until > 0 && !all.iter().any(|p| p.num == o.until) {
            return Err(ts!("Esta fase não existe no plano.", "This phase is not in the plan.").into());
        }
        all.iter().any(|p| p.num == o.first).then_some(o.first).ok_or_else(|| ts!("Esta fase não existe no plano.", "This phase is not in the plan.").into())
    };
    plan(&docs::read(root, path)?.text)?;
    repo.head_sha().map_err(|_| ts!("O projeto ainda não tem commits. Faça o primeiro na aba Git.", "The project has no commits yet. Make the first one in the Git tab.").to_string())?;
    let (docs_left, others) = pending(repo)?;
    if !others.is_empty() {
        return Err(ts!("Há mudanças sem commit no projeto. O ralph as levaria junto: guarde-as antes.", "The project has uncommitted changes. ralph would take them along: put them away first.").into());
    }
    if !docs_left.is_empty() && !o.commit_plan {
        return Err(ts!("Os documentos do plano estão sem commit.", "The plan documents are not committed.").into());
    }
    let current = repo.head()?.branch;
    let branch = o.branch.trim();
    if protected(repo, locked, if branch.is_empty() { &current } else { branch }) {
        return Err(ts!("O ralph não roda na branch principal nem em branch protegida. Escolha outra.", "ralph does not run on the main branch or on a protected one. Choose another.").into());
    }

    let mut base = if protected(repo, locked, &current) && !current.starts_with('(') { current.clone() } else { main_branch(repo) };
    if !branch.is_empty() && branch != current {
        match repo.branch_sha(branch)? {
            Some(_) => repo.switch_to(branch)?,
            None => {
                repo.create_branch(branch, &repo.head_sha()?)?;
                if !current.starts_with('(') {
                    base.clone_from(&current);
                }
            }
        }
    }
    if !docs_left.is_empty() {
        repo.commit_only(ts!("docs: plano das próximas fases", "docs: plan for the next phases"), &docs_left)?;
    }
    // A outra branch pode ter outro plano.
    let text = docs::read(root, path)?.text;
    let first = plan(&text)?;
    if !repo.changes()?.files.is_empty() {
        return Err(ts!("A pasta mudou enquanto eu preparava. Tente de novo.", "The folder changed while I was preparing. Try again.").into());
    }
    exclude(repo)?;
    if first <= 1 {
        // Com `--from 1` o ralph não esquece o que já fez e pularia a fase que a pessoa pediu.
        let _ = std::fs::remove_file(root.join(".phases/.progress"));
    }
    Ok(Run {
        id: 0,
        project_id: 0,
        path: path.into(),
        plan: plan_hash(&text),
        engine: o.engine.clone(),
        model: if o.engine == "claude" { o.model.clone() } else { String::new() },
        first,
        last: if o.all { 0 } else { o.until.max(first) },
        test_cmd: test_cmd.into(),
        branch: repo.head()?.branch,
        start_commit: repo.head_sha()?,
        end_commit: String::new(),
        done: BTreeSet::new(),
        status: "running".into(),
        reason: String::new(),
        started_at: crate::now(),
        ended_at: None,
        work: String::new(),
        tested: false,
        tokens: None,
        cost: None,
        base,
        full: false,
    })
}

/// A auditoria não commita nem muda de branch: só confere e começa. O sandbox precisa ter sido aprovado
/// pela pessoa, porque o app vai executar o script dele.
pub fn ready_audit(root: &Path, repo: &Repo, sandbox: &str, o: &Options) -> Result<Run, String> {
    if !o.accepted {
        return Err(ts!("Confirme que os ataques de teste podem rodar no ambiente isolado.", "Confirm that the test attacks may run in the isolated environment.").into());
    }
    if !["claude", "codex"].contains(&o.engine.as_str()) || !MODELS.contains(&o.model.as_str()) {
        return Err(ts!("IA desconhecida.", "Unknown AI.").into());
    }
    if root.canonicalize().ok() != Path::new(repo.dir()).canonicalize().ok() {
        return Err(ts!("O ralph precisa que a pasta do projeto seja a raiz do repositório.", "ralph needs the project folder to be the root of the repository.").into());
    }
    if outside(root) {
        return Err(ts!("Já há um ralph rodando nesta pasta, fora do app. Espere ele terminar.", "ralph is already running in this folder, outside the app. Wait for it to finish.").into());
    }
    if sandbox != "ready" {
        return Err(ts!("O ambiente isolado ainda não foi aprovado, ou mudou depois da aprovação. Prepare-o de novo.", "The isolated environment was not approved yet, or changed after the approval. Prepare it again.").into());
    }
    let text = docs::read(root, security::SURFACE)?.text;
    if !phases(&text, &BTreeSet::new()).iter().any(|p| p.num == o.first) {
        return Err(ts!("Esta fase não existe no mapa.", "This phase is not in the map.").into());
    }
    let head = repo.head_sha().map_err(|_| ts!("O projeto ainda não tem commits. Faça o primeiro na aba Git.", "The project has no commits yet. Make the first one in the Git tab.").to_string())?;
    if !repo.changes()?.files.is_empty() {
        return Err(ts!("Há mudanças sem commit no projeto. A auditoria precisa da pasta limpa para provar que a IA não mexeu no código.", "The project has uncommitted changes. The audit needs a clean folder to prove the AI did not touch the code.").into());
    }
    exclude(repo)?;
    Ok(Run {
        id: 0,
        project_id: 0,
        path: security::SURFACE.into(),
        plan: plan_hash(&text),
        engine: o.engine.clone(),
        model: if o.engine == "claude" { o.model.clone() } else { String::new() },
        first: o.first,
        last: if o.all { 0 } else { o.first },
        test_cmd: String::new(),
        branch: repo.head()?.branch,
        start_commit: head,
        end_commit: String::new(),
        done: BTreeSet::new(),
        status: "running".into(),
        reason: String::new(),
        started_at: crate::now(),
        ended_at: None,
        work: String::new(),
        tested: false,
        tokens: None,
        cost: None,
        base: String::new(),
        full: o.full,
    })
}

// ---------------------------------------------------------------- o processo

#[derive(Clone)]
pub struct Launch {
    pub ralph: PathBuf,
    /// A pasta da IA, para o ralph achar a mesma que o app conferiu.
    pub tools: PathBuf,
    /// Onde ficam os registros das execuções.
    pub logs: PathBuf,
    pub root: PathBuf,
}

/// Na auditoria `$3` é o script do ambiente isolado, que a pessoa aprovou: sobe antes e, se o app cair, desce.
/// O app segura a outra ponta da entrada: se ele sair, até numa queda, a vigia encerra o grupo todo.
const SCRIPT: &str = r#"exec 2>&1 3<&0 </dev/null
for v in ${!RALPH_@}; do unset "$v"; done
[ -n "$3" ] && sum=$(sha256sum "$3")
( trap '' TERM INT HUP; read -r _ <&3; kill -TERM -- -$$; sleep 3
  [ -n "$3" ] && [ "$(sha256sum "$3")" = "$sum" ] && setsid -f timeout 120 bash "$3" down
  kill -KILL -- -$$ ) >/dev/null 2>&1 &
export PATH="$1:$PATH"; [ -n "$2" ] && export ANTHROPIC_MODEL="$2"
if [ -n "$3" ]; then bash "$3" up 3<&- || { echo "sandbox.sh up: $?"; exit 1; }; fi
shift 3; exec bash "$@" 3<&-"#;

pub fn args(run: &Run) -> Vec<String> {
    let mut all = vec!["--engine".to_string(), run.engine.clone()];
    if run.audit() {
        all.extend(["--profile".into(), "security".into()]);
        if run.full {
            all.push("--full".into());
        }
    }
    if run.first > 1 {
        all.extend(["--from".into(), run.first.to_string()]);
    }
    if run.last > 0 {
        all.extend(["--to".into(), run.last.to_string()]);
    }
    if !run.test_cmd.is_empty() {
        all.extend(["--test-cmd".into(), run.test_cmd.clone()]);
    }
    all.push(run.path.clone());
    all
}

pub(super) fn spawn(launch: &Launch, run: &Run) -> std::io::Result<Child> {
    let script = format!("{}{}{SCRIPT}", crate::ai::prelude(), super::talk::INHERITED);
    let (ralph, tools) = (launch.ralph.to_string_lossy(), launch.tools.to_string_lossy());
    let args = args(run);
    let mut all = vec!["-lc", script.as_str(), "ralph", &tools, run.model.as_str(), if run.audit() { security::SANDBOX } else { "" }, &ralph];
    all.extend(args.iter().map(String::as_str));
    let mut command = crate::runner::Runner::Native.build(Some(&launch.root.to_string_lossy()), "bash", &all);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.spawn()
}

fn signal(child: &Child, name: &str) {
    let _ = crate::runner::Runner::Native.run(None, "kill", &[name, "--", &format!("-{}", child.id())]);
}

/// Pede para o grupo parar e só insiste à força depois da espera.
fn stop(child: &mut Child, patience: Duration) {
    signal(child, "-TERM");
    let since = Instant::now();
    while since.elapsed() < patience && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(super) fn tail(path: &Path, max: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else { return String::new() };
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = file.seek(SeekFrom::Start(size.saturating_sub(max)));
    let mut bytes = Vec::new();
    let _ = file.take(max).read_to_end(&mut bytes);
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if size > max { text.split_once('\n').map(|(_, rest)| rest.to_string()).unwrap_or_default() } else { text }
}

pub fn log_dir(logs: &Path, id: i64) -> PathBuf {
    logs.join(id.to_string())
}

pub fn log(logs: &Path, id: i64) -> String {
    tail(&log_dir(logs, id).join("ralph.log"), LOG_TAIL)
}

/// O ralph apaga `.phases/` ao começar: os registros vão para a pasta do app, sem os segredos conhecidos.
fn keep_logs(root: &Path, dest: &Path) {
    for entry in std::fs::read_dir(root.join(".phases/logs")).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_file()) {
            let text = crate::remote::redact(&tail(&entry.path(), LOG_COPY));
            let _ = std::fs::write(dest.join(entry.file_name()), text);
        }
    }
}

/// O motivo, sem a hora que o ralph põe em cada linha.
fn why(state: &Live, log: &str, tests: &str) -> String {
    if !state.last_error.is_empty() {
        let short = crate::remote::redact(state.last_error.trim_end_matches(" Saida:"));
        let lines: Vec<&str> = tests.trim_end().lines().collect();
        // Só quando foi o teste que reprovou, o fim da saída dele diz mais que a frase do ralph.
        let tested = state.last_error.contains(pt!("comando de teste")) && !lines.is_empty();
        return if tested { format!("{short}\n\n{}", lines[lines.len().saturating_sub(25)..].join("\n")) } else { short };
    }
    let lines: Vec<&str> = log.lines().map(|l| if l.starts_with('[') { l.split_once("] ").map_or(l, |(_, r)| r).trim() } else { l.trim() }).filter(|l| !l.is_empty()).collect();
    crate::ssh::cut(&lines[lines.len().saturating_sub(6)..].join("\n"), 800)
}

#[derive(Default)]
struct Going {
    id: i64,
    pid: std::sync::atomic::AtomicU32,
    stop: AtomicBool,
    closing: AtomicBool,
}

type Db = Arc<Mutex<Connection>>;
/// Chamado quando começa, espera o limite de uso, volta e termina.
pub type Notify = Arc<dyn Fn(&Run, &str) + Send + Sync>;

#[derive(Clone, Default)]
pub struct Runs {
    live: Arc<Mutex<HashMap<i64, Arc<Going>>>>,
}

impl Runs {
    pub fn any(&self) -> bool {
        !self.live.lock().unwrap().is_empty()
    }

    pub fn busy(&self, project: i64) -> bool {
        self.live.lock().unwrap().contains_key(&project)
    }

    /// O processo da execução `id`, se ela está em andamento.
    pub fn pid(&self, project: i64, id: i64) -> Option<u32> {
        self.live.lock().unwrap().get(&project).filter(|g| g.id == id).map(|g| g.pid.load(Ordering::SeqCst))
    }

    pub fn stop(&self, project: i64) {
        if let Some(going) = self.live.lock().unwrap().get(&project) {
            going.stop.store(true, Ordering::SeqCst);
        }
    }

    pub fn shutdown(&self) {
        for going in self.live.lock().unwrap().values() {
            going.closing.store(true, Ordering::SeqCst);
        }
        let started = Instant::now();
        while self.any() && started.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Reserva o projeto, prepara e começa. `prepare` roda com a reserva feita: dois cliques viram um.
    pub fn start(&self, db: &Db, project: i64, launch: Launch, notify: Notify, prepare: impl FnOnce() -> Result<Run, String>) -> Result<i64, String> {
        {
            let mut all = self.live.lock().unwrap();
            if all.contains_key(&project) {
                return Err(ts!("Já há uma execução neste projeto.", "This project already has a run in progress.").into());
            }
            all.insert(project, Arc::default());
        }
        let made = prepare().and_then(|run| {
            let full = run.full;
            let db = db.lock().unwrap();
            let text = docs::read(&launch.root, &run.path)?.text;
            let before: BTreeSet<u32> = done(&launch.root, &run.path, &text, &list(&db, project)?).into_iter().filter(|n| *n < run.first).collect();
            db.execute(
                "INSERT INTO harness_runs (project_id, path, plan, engine, model, first, last, test_cmd, branch, start_commit, done, status, started_at, work) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'running', ?12, ?13)",
                params![project, run.path, run.plan, run.engine, run.model, run.first, run.last, run.test_cmd, run.branch, run.start_commit, joined(&before), run.started_at, run.work],
            )
            .map_err(err)?;
            // Não vai para o banco: só vale para esta vez.
            Ok(Run { full, ..get(&db, db.last_insert_rowid())? })
        });
        let run = match made {
            Ok(run) => run,
            Err(e) => {
                self.live.lock().unwrap().remove(&project);
                return Err(e);
            }
        };
        let (id, db, all) = (run.id, db.clone(), self.live.clone());
        let going = Arc::new(Going { id, ..Default::default() });
        {
            let mut all = all.lock().unwrap();
            // Um pedido de parar feito durante a preparação continua valendo.
            if let Some(old) = all.insert(project, going.clone()) {
                going.stop.store(old.stop.load(Ordering::SeqCst), Ordering::SeqCst);
                going.closing.store(old.closing.load(Ordering::SeqCst), Ordering::SeqCst);
            }
        }
        std::thread::spawn(move || {
            notify(&run, "running");
            let (status, reason, done, tested) = follow(&launch, &run, &going, &db, &notify);
            let end = crate::git::head_commit(&launch.root.to_string_lossy()).unwrap_or_default();
            let ended = {
                let mut all = all.lock().unwrap();
                let db = db.lock().unwrap();
                let _ = db.execute(
                    "UPDATE harness_runs SET status = ?2, reason = ?3, done = ?4, end_commit = ?5, ended_at = ?6, tested = ?7 WHERE id = ?1",
                    params![id, status, reason, joined(&done), end, crate::now(), tested],
                );
                all.remove(&project);
                get(&db, id).unwrap_or(run)
            };
            notify(&ended, status);
        });
        Ok(id)
    }
}

fn follow(launch: &Launch, run: &Run, going: &Going, db: &Db, notify: &Notify) -> (&'static str, String, BTreeSet<u32>, bool) {
    let mut finished = run.done.clone();
    let dir = log_dir(&launch.logs, run.id);
    let opened = std::fs::create_dir_all(&dir).and_then(|_| std::fs::File::create(dir.join("ralph.log")));
    let (mut file, mut child) = match opened.and_then(|f| Ok((f, spawn(launch, run)?))) {
        Ok(both) => both,
        Err(e) => return ("failed", tr!("Não consegui abrir o ralph: {e}", "Could not open ralph: {e}"), finished, false),
    };
    going.pid.store(child.id(), Ordering::SeqCst);
    let held = child.stdin.take();
    let reader = child.stdout.take().map(|out| {
        std::thread::spawn(move || {
            let mut reader = std::io::BufReader::new(out);
            let mut bytes = Vec::new();
            while reader.read_until(b'\n', &mut bytes).is_ok_and(|n| n > 0) {
                let line = crate::tests_runner::strip_ansi(&String::from_utf8_lossy(&bytes));
                let _ = writeln!(file, "{}", crate::remote::redact(line.trim_end()));
                bytes.clear();
            }
        })
    });

    let sandbox = run.audit().then(|| security::fingerprint(&launch.root)).flatten();
    let mut told = String::from("running");
    let look = |finished: &mut BTreeSet<u32>, told: &mut String| {
        let text = docs::read(&launch.root, &run.path).map(|c| c.text).unwrap_or_default();
        let mut all = phases(&text, &BTreeSet::new());
        let state = state_of(&launch.root, child_pid(going), &mut all);
        let before = finished.len();
        finished.extend(all.iter().filter(|p| p.status == "done").map(|p| p.num));
        if finished.len() > before {
            let _ = db.lock().unwrap().execute("UPDATE harness_runs SET done = ?2 WHERE id = ?1", params![run.id, joined(finished)]);
            notify(run, "phase");
        }
        if matches!(state.status.as_str(), "running" | "waiting") && state.status != *told {
            told.clone_from(&state.status);
            notify(run, if told == "waiting" { "waiting" } else { "running" });
        }
        let tested = all.iter().any(|p| p.num == state.phase && p.status == "done" && p.gates.get(2).is_some_and(|g| g == "pass"));
        (state, tested)
    };
    let mut asked = "";
    let exit = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Err(_) => break false,
            Ok(None) => {}
        }
        if going.closing.load(Ordering::SeqCst) || going.stop.load(Ordering::SeqCst) {
            let closing = going.closing.load(Ordering::SeqCst);
            asked = if closing { "interrupted" } else { "stopped" };
            stop(&mut child, if closing { LEAVE_CLOSING } else { LEAVE });
            break matches!(child.try_wait(), Ok(Some(s)) if s.success());
        }
        if run.audit() && security::refused(&launch.root) {
            asked = "refused";
            stop(&mut child, LEAVE);
            break false;
        }
        look(&mut finished, &mut told);
        for _ in 0..5 {
            if going.closing.load(Ordering::SeqCst) || going.stop.load(Ordering::SeqCst) || !matches!(child.try_wait(), Ok(None)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    // A vigia segura o número do grupo, então ele ainda é nosso. Nenhum comando que a IA abriu sobra.
    signal(&child, "-KILL");
    let _ = child.wait();
    drop(held);
    if let Some(before) = sandbox {
        security::down(&launch.root, &before, !going.closing.load(Ordering::SeqCst));
    }
    let since = Instant::now();
    while reader.as_ref().is_some_and(|r| !r.is_finished()) && since.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let (state, tested) = look(&mut finished, &mut told);
    keep_logs(&launch.root, &dir);
    if asked == "refused" || (!exit && asked.is_empty() && run.audit() && security::refused(&launch.root)) {
        let why = ts!(
            "A proteção do Claude interrompeu esta análise: escrever ataques de teste pode ser bloqueado mesmo em um projeto seu. O app parou em vez de insistir. Esta parte continua sem auditoria, o que não quer dizer que ela seja segura: revise-a com alguém, comparando o código com o documento Acessos.",
            "Claude's safeguards stopped this analysis: writing test attacks may be blocked even on a project of yours. The app stopped instead of insisting. This part is still not audited, which does not mean it is safe: review it with someone, comparing the code with the Access document."
        );
        return ("failed", why.into(), finished, false);
    }
    if exit {
        ("done", String::new(), finished, tested)
    } else if !asked.is_empty() {
        (if asked == "stopped" { "stopped" } else { "interrupted" }, String::new(), finished, false)
    } else {
        ("failed", {
            let tests = tail(&dir.join(format!("phase-{:02}.test-{}.log", state.phase, state.cycle)), 8 * 1024);
            why(&state, &log(&launch.logs, run.id), &crate::tests_runner::strip_ansi(&tests))
        }, finished, false)
    }
}

/// O fim do último teste que o ralph rodou nesta execução.
pub fn last_test(logs: &Path, id: i64) -> String {
    let mut all: Vec<_> = std::fs::read_dir(log_dir(logs, id)).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().contains(".test-")).map(|e| e.path()).collect();
    all.sort();
    all.last().map(|p| crate::tests_runner::strip_ansi(&tail(p, LOG_TAIL))).unwrap_or_default()
}

pub fn set_spent(db: &Connection, id: i64, tokens: u64, cost: f64) -> Result<(), String> {
    db.execute("UPDATE harness_runs SET tokens = ?2, cost = ?3 WHERE id = ?1", params![id, tokens as i64, cost]).map(|_| ()).map_err(err)
}

fn child_pid(going: &Going) -> u32 {
    going.pid.load(Ordering::SeqCst)
}

// ---------------------------------------------------------------- o que sobrou na pasta

fn same(repo: &Repo, run: &Run, seen: &[String]) -> Result<(), String> {
    if repo.head()?.branch != run.branch {
        return Err(tr!("A sobra é da branch {}. Volte para ela antes.", "The leftover belongs to branch {}. Go back to it first.", run.branch));
    }
    let (a, b) = pending(repo)?;
    let mut now: Vec<String> = a.into_iter().chain(b).collect();
    now.sort();
    if now.is_empty() || now != seen {
        return Err(ts!("Os arquivos mudaram desde que a lista apareceu. Confira de novo.", "The files changed since the list was shown. Check again.").into());
    }
    Ok(())
}

/// `seen` é a lista que a pessoa viu: se mudou, nada é feito.
pub fn keep(repo: &Repo, run: &Run, seen: &[String]) -> Result<(), String> {
    same(repo, run, seen)?;
    repo.commit_all(ts!("wip: fase incompleta", "wip: incomplete phase"))
}

/// Tira da pasta sem apagar: fica no stash, na aba Git.
pub fn shelve(repo: &Repo, run: &Run, seen: &[String]) -> Result<(), String> {
    same(repo, run, seen)?;
    repo.stash_save(&tr!("SheepDesk: sobra da execução {}", "SheepDesk: leftover from run {}", run.id), true).map(|_| ())
}

#[cfg(test)]
pub(super) fn sample() -> Run {
    Run {
        id: 7, project_id: 1, path: ".spec/init/project-phases.md".into(), plan: String::new(), engine: "claude".into(), model: String::new(), first: 2, last: 0, test_cmd: String::new(),
        branch: "feat/fases".into(), start_commit: String::new(), end_commit: String::new(), done: BTreeSet::new(), status: "running".into(), reason: String::new(), started_at: 100, ended_at: None,
        work: "ai-1-1".into(), tested: false, tokens: None, cost: None, base: String::new(), full: false,
    }
}
