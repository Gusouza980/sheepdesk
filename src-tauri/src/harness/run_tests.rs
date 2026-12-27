//! Com um ralph de mentira, que publica o estado como o verdadeiro. O último teste usa o ralph de verdade
//! com uma IA falsa: `SHEEPDESK_RALPH=<scripts/ralph.sh> cargo test ralph_de_verdade -- --ignored`.

use super::docs::Step;
use super::{job, talk};
use crate::work::IssueRef;
use super::run::{self, Launch, Notify, Options, Run, Runs};
use super::tests::{until, Temp};
use crate::git::Repo;
use crate::runner::Runner;
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PLAN: &str = ".spec/features/filtro/PHASES.md";
const PHASES: &str = "## Phase 1: Base\n\n- [ ] **Task:** criar `a.txt`\n- [ ] **Task:** revisar\n\n## Phase 2: Tela\n\n- [ ] **Task:** criar b\n\n## Phase 3: Fim\n\n- [ ] **Task:** criar c\n";

/// Uma fase por vez: escreve, commita e anota. O modo vem de um arquivo ao lado da IA.
const RALPH: &str = r##"#!/bin/bash
base="$(dirname "$(command -v claude)")"; mode="$(cat "$base/mode" 2>/dev/null)"
gates="pending pending pending pending"; [ "$mode" = testa ] && gates="pass pass pass pass"
printf '%s\n' "$@" > "$base/args"; echo "${ANTHROPIC_MODEL}|${RALPH_TEST_CMD}" > "$base/env"
from=1; to=99
while [ $# -gt 0 ]; do case "$1" in --from) from=$2; shift 2;; --to) to=$2; shift 2;; --engine|--test-cmd) shift 2;; *) input="$1"; shift;; esac; done
[ "$mode" = recusa ] && { echo -e "\033[0;31m[10:00:00] Containers parados\033[0m"; exit 1; }
rm -rf .phases; mkdir -p .phases/state .phases/logs
echo "# stamp: $(basename "$input")@sha256:$(sha256sum "$input" | cut -c1-12)" > .phases/manifest.txt
state() { { printf 'META\tstatus\t%s\nMETA\tpid\t%s\nMETA\tphase_cur\t%s\nMETA\tcycle\t1\nMETA\tcycle_max\t3\nMETA\tlast_error\t%s\n' "$1" $$ "$n" "$3"
  for i in 1 2 3; do s=pending; [ $i -lt $n ] && s=done; [ $i = $n ] && s=$2; [ $i -lt $from ] && s=skipped; printf 'PHASE\t%s\t%s\t1\t%s\tx\n' $i $s "$gates"; done; } > .phases/state/t; mv .phases/state/t .phases/state/run.tsv; }
echo "token=ghp_abcdefghijklmnopqrstuvwxyz0123456789" | tee .phases/logs/phase-01.cycle-1.log
for ((n=from; n<=3 && n<=to; n++)); do
  state running running; echo parcial > "f$n.txt"; [ "$mode" = testa ] && echo "ok $n" > ".phases/logs/phase-0$n.test-1.log"
  case "$mode" in
    trava) sleep 60 & echo $! > "$base/filho"; wait;;
    teimosa) trap '' TERM; bash -c 'trap "" TERM; while :; do sleep 0.2; done' & echo $! > "$base/filho"; while :; do sleep 0.2; done;;
    limite) state waiting running; sleep 1.5; state running running; sleep 0.8;;
    falha) state failed failed "O comando de teste falhou"; exit 1;;
  esac
  git add -A; git commit -qm "feat(phase-$n)"; echo "$(printf 'phase-%02d.md' $n)" >> .phases/.progress; state running done; sleep 0.1
done
n=$((n-1)); state finished done
"##;

#[test]
fn primeiro_commit_leva_so_o_plano_que_a_pessoa_viu() {
    let lab = Lab::new();
    let novo = lab.temp.0.join("novo");
    std::fs::create_dir_all(novo.join(".spec/init")).unwrap();
    let git = |args: &[&str]| Runner::Native.run(Some(&novo.to_string_lossy()), "git", args).unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.email", "t@t"]);
    git(&["config", "user.name", "t"]);
    let repo = Repo::at(Runner::Native, novo.to_string_lossy().into());
    std::fs::write(novo.join(".spec/init/a*.md"), "a").unwrap();
    let seen = run::pending(&repo).unwrap().0;
    assert!(repo.is_new().unwrap());
    assert!(run::first_commit(&repo, &[]).is_err());

    // Algo novo na pasta, dentro ou fora do plano, pede para conferir de novo.
    for extra in ["codigo.txt", ".spec/init/ab.md"] {
        std::fs::write(novo.join(extra), "x").unwrap();
        assert!(run::first_commit(&repo, &seen).is_err(), "{extra}");
        assert!(repo.is_new().unwrap());
        std::fs::remove_file(novo.join(extra)).unwrap();
    }

    run::first_commit(&repo, &seen).unwrap();
    assert!(!repo.is_new().unwrap());
    assert!(repo.changes().unwrap().files.is_empty());
    assert_eq!(repo.head().unwrap().branch, "main");
    // Só vale uma vez.
    std::fs::write(novo.join(".spec/init/b.md"), "b").unwrap();
    assert!(run::first_commit(&repo, &[".spec/init/b.md".into()]).is_err());
}

struct Lab {
    temp: Temp,
    db: Arc<Mutex<Connection>>,
    runs: Runs,
    told: Arc<Mutex<Vec<String>>>,
    ralph: PathBuf,
}

impl Lab {
    fn new() -> Lab {
        let temp = Temp::new();
        temp.put("bin/claude", "#!/bin/bash\n");
        temp.put("ralph.sh", RALPH);
        for f in ["bin/claude", "ralph.sh"] {
            std::fs::set_permissions(temp.0.join(f), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        temp.put(&format!("loja $(x) 'a'/{PLAN}"), PHASES);
        temp.put("loja $(x) 'a'/leia.txt", "oi\n");
        let db = Connection::open_in_memory().unwrap();
        run::prepare(&db).unwrap();
        let ralph = temp.0.join("ralph.sh");
        let lab = Lab { temp, db: Arc::new(Mutex::new(db)), runs: Runs::default(), told: Default::default(), ralph };
        lab.git(&["init", "-q", "-b", "main"]);
        lab.git(&["config", "user.email", "t@t"]);
        lab.git(&["config", "user.name", "t"]);
        lab.git(&["add", "leia.txt"]);
        lab.git(&["commit", "-qm", "inicio"]);
        lab
    }
    fn root(&self) -> PathBuf {
        self.temp.0.join("loja $(x) 'a'")
    }
    fn git(&self, args: &[&str]) -> String {
        Runner::Native.run(Some(&self.root().to_string_lossy()), "git", args).unwrap()
    }
    fn repo(&self) -> Repo {
        Repo::at(Runner::Native, self.root().to_string_lossy().into())
    }
    fn mode(&self, mode: &str) {
        self.temp.put("bin/mode", mode);
    }
    fn start(&self, o: Options) -> Result<i64, String> {
        let told = self.told.clone();
        let notify: Notify = Arc::new(move |_, s| told.lock().unwrap().push(s.into()));
        let launch = Launch { ralph: self.ralph.clone(), tools: self.temp.0.join("bin"), logs: self.temp.0.join("logs"), root: self.root() };
        self.runs.start(&self.db, 1, launch, notify, || run::ready(&self.root(), &self.repo(), &["homolog".into()], PLAN, &o))
    }
    fn wait(&self) {
        until("a execução terminar", || !self.runs.any());
    }
    fn get(&self, id: i64) -> Run {
        run::get(&self.db.lock().unwrap(), id).unwrap()
    }
    fn done(&self) -> Vec<u32> {
        let text = std::fs::read_to_string(self.root().join(PLAN)).unwrap();
        run::done(&self.root(), PLAN, &text, &run::list(&self.db.lock().unwrap(), 1).unwrap()).into_iter().collect()
    }
    fn child(&self) -> bool {
        let pid = self.temp.read("bin/filho");
        std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).is_ok_and(|s| !s.contains(") Z "))
    }
    fn child_started(&self) {
        until("a IA abrir o filho", || !self.temp.read("bin/filho").trim().is_empty() && self.root().join("f1.txt").exists());
    }
    fn dirty(&self) -> Vec<String> {
        let (a, b) = run::pending(&self.repo()).unwrap();
        a.into_iter().chain(b).collect()
    }
}

fn options() -> Options {
    Options { engine: "claude".into(), first: 1, branch: "feat/filtro".into(), commit_plan: true, accepted: true, ..Default::default() }
}

#[test]
fn uma_fase_por_vez_e_depois_o_resto() {
    let lab = Lab::new();
    lab.temp.put("bin/mode", "");
    let id = lab.start(Options { model: "sonnet".into(), test_cmd: "echo 'a b'; $(x)".into(), ..options() }).unwrap();
    lab.wait();
    let run = lab.get(id);
    assert_eq!((run.status.as_str(), run.branch.as_str(), lab.done()), ("done", "feat/filtro", vec![1]));
    assert_eq!(lab.temp.read("bin/args"), format!("--engine\nclaude\n--to\n1\n--test-cmd\necho 'a b'; $(x)\n{PLAN}\n"));
    assert_eq!(lab.temp.read("bin/env").trim(), "sonnet|", "variáveis RALPH_* herdadas não valem");
    // O commit do plano leva só o plano, e nada de .phases foi junto.
    let log = lab.git(&["log", "--name-only", "--format=%s"]);
    assert!(log.contains("\n\n.spec/features/filtro/PHASES.md\ninicio"), "{log}");
    assert!(!log.contains(".phases"));
    assert_eq!(lab.git(&["log", "--format=%s", "main"]).trim(), "inicio", "a principal não muda");
    // Os segredos não ficam nos registros guardados.
    for file in ["ralph.log", "phase-01.cycle-1.log"] {
        let text = lab.temp.read(&format!("logs/{id}/{file}"));
        assert!(text.contains("token=") && !text.contains("ghp_abc"), "{file}: {text}");
    }

    let id = lab.start(Options { first: 2, all: true, ..options() }).unwrap();
    lab.wait();
    assert_eq!(lab.get(id).done, BTreeSet::from([1, 2, 3]));
    assert_eq!(lab.temp.read("bin/args"), format!("--engine\nclaude\n--from\n2\n{PLAN}\n"));
    assert_eq!(lab.git(&["rev-list", "--count", "main..HEAD"]).trim(), "4");
    assert_eq!(std::fs::read_to_string(lab.root().join(".git/info/exclude")).unwrap().matches("/.phases/").count(), 1);
}

#[test]
fn vai_so_ate_a_parada_do_plano() {
    let lab = Lab::new();
    let id = lab.start(Options { until: 2, ..options() }).unwrap();
    lab.wait();
    let run = lab.get(id);
    assert_eq!((run.first, run.last, run.status.as_str()), (1, 2, "done"));
    assert_eq!(run.done, BTreeSet::from([1, 2]));
    assert!(lab.temp.read("bin/args").contains("--to\n2\n"));
    assert!(lab.start(Options { until: 9, ..options() }).is_err());
}

#[test]
fn parar_encerra_tudo_e_a_sobra_nao_se_perde() {
    let lab = Lab::new();
    lab.mode("trava");
    let id = lab.start(options()).unwrap();
    lab.child_started();
    assert!(lab.start(options()).is_err(), "uma por projeto");
    lab.runs.stop(1);
    lab.wait();
    assert_eq!(lab.get(id).status, "stopped");
    assert!(!lab.child(), "a IA continuou rodando");
    assert_eq!(lab.dirty(), ["f1.txt"]);

    lab.mode("");
    assert!(lab.start(options()).is_err(), "com sobra não começa");
    let run = lab.get(id);
    assert!(run::shelve(&lab.repo(), &run, &["outro".into()]).is_err(), "a lista mudou");
    run::shelve(&lab.repo(), &run, &["f1.txt".into()]).unwrap();
    assert!(lab.dirty().is_empty());
    assert!(lab.git(&["stash", "show", "--include-untracked", "--name-only", "stash@{0}"]).contains("f1.txt"));
    lab.start(options()).unwrap();
    lab.wait();
    assert_eq!(lab.done(), [1]);
}

#[test]
fn ia_que_ignora_o_pedido_e_parada_a_forca_e_a_sobra_vira_commit() {
    let lab = Lab::new();
    lab.mode("teimosa");
    let id = lab.start(options()).unwrap();
    lab.child_started();
    lab.runs.stop(1);
    lab.wait();
    assert!(!lab.child());
    run::keep(&lab.repo(), &lab.get(id), &["f1.txt".into()]).unwrap();
    assert!(lab.dirty().is_empty());
    assert!(lab.git(&["show", "--name-only", "--format="]).contains("f1.txt"));
}

#[test]
fn fechar_o_app_interrompe_e_nada_recomeca_sozinho() {
    let lab = Lab::new();
    lab.mode("trava");
    let id = lab.start(options()).unwrap();
    lab.child_started();
    lab.runs.shutdown();
    assert!(!lab.runs.any() && !lab.child());
    assert_eq!(lab.get(id).status, "interrupted");
    // Queda: a linha ficou como "running".
    lab.db.lock().unwrap().execute("UPDATE harness_runs SET status = 'running'", []).unwrap();
    run::prepare(&lab.db.lock().unwrap()).unwrap();
    assert_eq!(lab.get(id).status, "interrupted");
    assert!(!lab.runs.any());
}

#[test]
fn se_o_app_cair_a_ia_nao_continua_sozinha() {
    let lab = Lab::new();
    lab.mode("teimosa");
    let run = run::ready(&lab.root(), &lab.repo(), &[], PLAN, &options()).unwrap();
    let launch = Launch { ralph: lab.ralph.clone(), tools: lab.temp.0.join("bin"), logs: lab.temp.0.join("logs"), root: lab.root() };
    let mut child = run::spawn(&launch, &run).unwrap();
    lab.child_started();
    // Numa queda o sistema fecha a ponta que o app segurava; ninguém mais manda sinal.
    drop(child.stdin.take());
    let child = std::cell::RefCell::new(child);
    until("o grupo morrer", || matches!(child.borrow_mut().try_wait(), Ok(Some(_))) && !lab.child());
}

#[test]
fn espera_do_limite_e_falha_sao_avisadas() {
    let lab = Lab::new();
    lab.mode("limite");
    lab.start(options()).unwrap();
    lab.wait();
    let told = lab.told.lock().unwrap().clone();
    assert!(told.iter().position(|s| s == "waiting") < told.iter().rposition(|s| s == "running"), "{told:?}");
    assert_eq!(told.last().unwrap(), "done");

    lab.mode("falha");
    let id = lab.start(Options { first: 2, ..options() }).unwrap();
    lab.wait();
    let run = lab.get(id);
    assert_eq!((run.status.as_str(), run.reason.as_str()), ("failed", "O comando de teste falhou"));
    assert_eq!(run.done, BTreeSet::from([1]));
    run::shelve(&lab.repo(), &run, &lab.dirty()).unwrap();

    lab.mode("recusa");
    let id = lab.start(Options { first: 2, ..options() }).unwrap();
    lab.wait();
    assert_eq!(lab.get(id).reason, "Containers parados");
}

#[test]
fn o_que_nao_pode_comecar_e_recusado_sem_mudar_nada() {
    let lab = Lab::new();
    let before = (lab.git(&["log", "--all", "--format=%H"]), lab.dirty());
    let refused = |o: Options| {
        assert!(lab.start(o.clone()).is_err(), "{o:?}");
        assert!(!lab.runs.any());
        assert_eq!((lab.git(&["log", "--all", "--format=%H"]), lab.dirty()), before);
        assert_eq!(lab.git(&["branch", "--show-current"]).trim(), "main");
    };
    refused(Options { accepted: false, ..options() });
    refused(Options { branch: String::new(), ..options() });
    refused(Options { branch: "main".into(), ..options() });
    refused(Options { branch: "homolog".into(), ..options() });
    refused(Options { branch: "--force".into(), ..options() });
    refused(Options { engine: "outra".into(), ..options() });
    refused(Options { model: "x; rm".into(), ..options() });
    refused(Options { test_cmd: "a\nb".into(), ..options() });
    refused(Options { first: 9, ..options() });
    refused(Options { commit_plan: false, ..options() });
    lab.temp.put("loja $(x) 'a'/leia.txt", "mudou\n");
    assert!(lab.start(options()).is_err(), "mudança da pessoa");
    assert_eq!(lab.git(&["branch", "--show-current"]).trim(), "main");
}

#[test]
fn estado_estranho_ou_de_outro_processo_nao_engana() {
    let lab = Lab::new();
    let root = lab.root();
    let fresh = || run::phases(PHASES, &BTreeSet::from([1]));
    let mut all = fresh();
    assert_eq!(run::state_of(&root, 1, &mut all).status, "", "sem arquivo");
    let state = format!("META\tstatus\trunning\nMETA\tpid\t{}\nMETA\tphase_cur\t2\nPHASE\t1\tskipped\t0\tpending pending pending pending\tBase\nPHASE\t2\trunning\t1\tpending pending pending pending\tTela\nTASK\t2\t9\tdone\tx\nTASK\t2\nPHASE\t3\tpen", std::process::id());
    lab.temp.put("loja $(x) 'a'/.phases/state/run.tsv", &state);
    lab.temp.put("loja $(x) 'a'/.phases/state/live.tsv", "PHASE\t2\nACTIVITY\tEdit: b.txt\nLIVE\t1\trunning\nLIVE\tx\ty\n");
    let live = run::state_of(&root, std::process::id(), &mut all);
    assert_eq!((live.phase, live.activity.as_str()), (2, "Edit: b.txt"));
    let now: Vec<&str> = all.iter().map(|p| p.status.as_str()).collect();
    assert_eq!((now, all[1].tasks[0].status.as_str()), (vec!["done", "running", "pending"], "running"));
    assert_eq!(run::state_of(&root, 1, &mut fresh()).status, "", "de outro processo");
    // O número existe, mas é deste teste, não de um ralph.
    assert!(!run::outside(&root));
    let mut other = std::process::Command::new("bash").args(["-c", "sleep 30; :", "ralph.sh"]).current_dir(&root).spawn().unwrap();
    lab.temp.put("loja $(x) 'a'/.phases/state/run.tsv", &format!("META\tpid\t{}\n", other.id()));
    until("o processo abrir", || run::outside(&root));
    let _ = other.kill();
    let _ = other.wait();
    assert!(!run::outside(&root));
}

#[test]
fn trocar_de_plano_nao_esquece_o_que_foi_feito() {
    let lab = Lab::new();
    lab.start(options()).unwrap();
    lab.wait();
    std::fs::remove_dir_all(lab.root().join(".phases")).unwrap();
    assert_eq!(lab.done(), [1]);
    lab.temp.put(&format!("loja $(x) 'a'/{PLAN}"), &PHASES.replacen("- [ ]", "- [x]", 1));
    assert_eq!(lab.done(), [1], "caixa marcada não é outro plano");
    lab.temp.put(&format!("loja $(x) 'a'/{PLAN}"), &PHASES.replace("Tela", "Outra"));
    assert!(lab.done().is_empty(), "outro plano");
}

#[test]
fn a_exclusao_vale_para_a_worktree_e_entra_uma_vez() {
    let lab = Lab::new();
    let tree = lab.temp.0.join("outra");
    lab.git(&["worktree", "add", "-q", "-b", "wt", &tree.to_string_lossy()]);
    let repo = Repo::at(Runner::Native, tree.to_string_lossy().into());
    run::exclude(&repo).unwrap();
    run::exclude(&repo).unwrap();
    std::fs::create_dir_all(tree.join(".phases")).unwrap();
    std::fs::write(tree.join(".phases/x"), "x").unwrap();
    assert!(repo.changes().unwrap().files.is_empty());
    assert_eq!(std::fs::read_to_string(lab.root().join(".git/info/exclude")).unwrap().matches("/.phases/").count(), 1);
}

#[test]
fn comando_de_teste_e_o_que_o_ralph_escolheria() {
    let temp = Temp::new();
    let root: &Path = &temp.0;
    assert_eq!(run::test_command(root), "");
    temp.put("Cargo.toml", "");
    assert_eq!(run::test_command(root), "cargo test");
    temp.put("package.json", r#"{"scripts":{"test":"node --test"}}"#);
    assert_eq!(run::test_command(root), "npm test");
    temp.put("artisan", "");
    assert_eq!(run::test_command(root), "php artisan test");
    temp.put("composer.json", r#"{"require-dev":{"laravel/sail":"1"},"scripts":{"test":"x"}}"#);
    assert_eq!(run::test_command(root), "vendor/bin/sail test");
}

#[test]
fn a_execucao_vira_um_trabalho_por_branch() {
    let lab = Lab::new();
    let dir = lab.repo().dir().to_string();
    let logs = lab.temp.0.join("logs");
    let db = || lab.db.lock().unwrap();
    crate::ai_sessions::prepare(&db()).unwrap();
    talk::prepare(&db()).unwrap();
    // A melhoria nasceu de uma tarefa e de uma issue; outra conversa, depois, não apaga isso.
    let issue = IssueRef { number: 7, title: "Filtrar".into(), url: String::new() };
    let id = talk::create(&db(), 1, Step::Plan, "", "x").unwrap();
    talk::set_origin(&db(), id, Some(3), Some(&issue)).unwrap();
    talk::create(&db(), 1, Step::Plan, "", "y").unwrap();
    db().execute("UPDATE harness_talks SET feature = 'filtro'", []).unwrap();
    assert_eq!(job::origin(&db(), 1, PLAN).unwrap(), (Some(3), Some(issue.clone())));
    assert_eq!(job::origin(&db(), 1, ".spec/init/phases.md").unwrap(), (None, None));

    lab.mode("testa");
    let mut run = run::ready(&lab.root(), &lab.repo(), &[], PLAN, &options()).unwrap();
    assert_eq!((run.base.as_str(), run.branch.as_str()), ("main", "feat/filtro"));
    let first = job::adopt(&db(), 1, &dir, "Filtro", &run).unwrap();
    let s = crate::ai_sessions::get_session(&db(), &first).unwrap();
    assert_eq!((s.worktree_path.as_str(), s.base_branch.as_str(), s.task_id, s.permission_mode.as_str()), (dir.as_str(), "main", Some(3), "default"));
    let w = crate::work::load(&db(), &first).unwrap();
    assert_eq!((w.issue, w.plan.as_str()), (Some(issue), PLAN));
    // A mesma branch continua no mesmo trabalho.
    assert_eq!(job::adopt(&db(), 1, &dir, "Filtro", &run).unwrap(), first);

    // Os testes do ralph valem só para o commit que ele deixou.
    let id = lab.start(options()).unwrap();
    lab.wait();
    let ended = lab.get(id);
    assert!(ended.tested);
    let check = job::tests(&logs, &ended, &dir).unwrap();
    assert_eq!((check.ok, check.output.trim(), check.code.as_str()), (true, "ok 1", ended.end_commit.as_str()));
    lab.temp.put("loja $(x) 'a'/leia.txt", "mudou\n");
    assert!(job::tests(&logs, &ended, &dir).is_none());
    lab.git(&["checkout", "leia.txt"]);
    lab.mode("");
    let id = lab.start(Options { first: 2, ..options() }).unwrap();
    lab.wait();
    assert!(!lab.get(id).tested, "sem teste, nada é dado como testado");

    // Entregue: a próxima execução na branch é outro trabalho.
    crate::ai_sessions::set_status(&db(), &first, "merged").unwrap();
    let second = job::adopt(&db(), 1, &dir, "Filtro", &run).unwrap();
    assert!(!second.is_empty() && second != first);
    // Sem saber de onde a branch parte, não se inventa um trabalho.
    (run.branch, run.base) = ("feat/outra".into(), String::new());
    assert_eq!(job::adopt(&db(), 1, &dir, "Filtro", &run).unwrap(), "");
}

#[test]
fn a_base_e_a_branch_de_onde_se_partiu() {
    let lab = Lab::new();
    lab.git(&["switch", "-qc", "homolog"]);
    let ready = |branch: &str| run::ready(&lab.root(), &lab.repo(), &["homolog".into()], PLAN, &Options { branch: branch.into(), ..options() }).unwrap().base;
    assert_eq!(ready("feat/a"), "homolog");
    assert_eq!(ready("feat/b"), "feat/a", "nova, a partir de outra de trabalho");
    assert_eq!(ready(""), "main", "na branch em que já estava");
}

#[test]
fn banco_da_versao_anterior_ganha_as_colunas() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE harness_runs (id INTEGER PRIMARY KEY AUTOINCREMENT, project_id INTEGER NOT NULL, path TEXT NOT NULL, plan TEXT NOT NULL, engine TEXT NOT NULL, model TEXT NOT NULL DEFAULT '', first INTEGER NOT NULL, last INTEGER NOT NULL, test_cmd TEXT NOT NULL DEFAULT '', branch TEXT NOT NULL, start_commit TEXT NOT NULL, end_commit TEXT NOT NULL DEFAULT '', done TEXT NOT NULL DEFAULT '', status TEXT NOT NULL, reason TEXT NOT NULL DEFAULT '', started_at INTEGER NOT NULL, ended_at INTEGER);
        INSERT INTO harness_runs (project_id, path, plan, engine, first, last, branch, start_commit, done, status, started_at) VALUES (1, 'p', 'h', 'claude', 1, 0, 'b', 'c', '1,2', 'running', 5);").unwrap();
    run::prepare(&db).unwrap();
    run::prepare(&db).unwrap();
    let old = run::list(&db, 1).unwrap().remove(0);
    assert_eq!((old.status.as_str(), old.work.as_str(), old.tokens, old.done.len()), ("interrupted", "", None, 2));
}

const ENGINE: &str = r##"#!/bin/bash
base="$(dirname "$0")"; mode="$(cat "$base/mode" 2>/dev/null)"
if [[ "$*" == *--allowedTools* ]]; then for i in $(seq 1 $(grep -c -- '- \[[ x]\]' ".phases/phase-0$RALPH_PHASE_NUM.md")); do echo "TASK $i: DONE"; done; exit 0; fi
echo '{"type":"system","subtype":"init"}'
echo '{"type":"assistant","message":{"content":[{"type":"text","text":"RALPH-TASK 1 START"}]}}'
echo x >> "f$RALPH_PHASE_NUM.txt"
[ "$mode" = trava ] && { sleep 60 & echo $! > "$base/filho"; wait; }
echo '{"type":"result","is_error":false}'
"##;

#[test]
#[ignore = "usa o ralph.sh verdadeiro (SHEEPDESK_RALPH)"]
fn ralph_de_verdade() {
    let mut lab = Lab::new();
    lab.ralph = std::env::var("SHEEPDESK_RALPH").expect("SHEEPDESK_RALPH").into();
    lab.temp.put("bin/claude", ENGINE);
    lab.mode("");
    let id = lab.start(Options { test_cmd: "test -f leia.txt".into(), ..options() }).unwrap();
    lab.wait();
    assert_eq!(lab.get(id).status, "done", "{}", run::log(&lab.temp.0.join("logs"), id));
    assert_eq!(lab.done(), [1]);
    assert!(lab.get(id).tested && job::tests(&lab.temp.0.join("logs"), &lab.get(id), lab.repo().dir()).is_some());

    lab.mode("trava");
    let id = lab.start(Options { first: 2, all: true, test_cmd: "true".into(), ..options() }).unwrap();
    until("a IA abrir o filho", || !lab.temp.read("bin/filho").trim().is_empty());
    let mut all = run::phases(PHASES, &BTreeSet::from([1]));
    let live = run::state_of(&lab.root(), lab.runs.pid(1, id).unwrap(), &mut all);
    assert_eq!((live.status.as_str(), live.phase, live.cycles), ("running", 2, 3));
    assert_eq!(all[1].tasks[0].status, "running");
    lab.runs.stop(1);
    lab.wait();
    assert!(!lab.child());
    assert_eq!((lab.get(id).status.as_str(), lab.done()), ("stopped", vec![1]));
    run::shelve(&lab.repo(), &lab.get(id), &["f2.txt".into()]).unwrap();

    lab.mode("");
    let id = lab.start(Options { first: 2, all: true, test_cmd: "true".into(), ..options() }).unwrap();
    lab.wait();
    assert_eq!(lab.get(id).done, BTreeSet::from([1, 2, 3]));
    assert_eq!(lab.git(&["rev-list", "--count", "main..HEAD"]).trim(), "4");
    assert!(!lab.git(&["log", "--name-only", "--format="]).contains(".phases"));

    // O teste do projeto reprova em todos os ciclos.
    let id = lab.start(Options { test_cmd: "echo esperado 3; false".into(), ..options() }).unwrap();
    lab.wait();
    let run = lab.get(id);
    assert_eq!(run.status, "failed");
    assert!(run.reason.contains("comando de teste") && run.reason.ends_with("esperado 3"), "{}", run.reason);
}
