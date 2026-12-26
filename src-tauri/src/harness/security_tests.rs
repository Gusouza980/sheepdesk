//! A auditoria com arquivos no formato do plugin e um ralph de mentira. A chave dos itens foi conferida
//! com o plugin de verdade: `SHEEPDESK_KIT=<pasta do kit> cargo test chave_igual -- --ignored`.

use super::run::{self, Launch, Notify, Options, Runs};
use super::security;
use super::tests::{until, Temp};
use crate::git::Repo;
use crate::runner::Runner;
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const MAP: &str = "# Attack Surface: loja\n\n## Phase 1: [G] Autenticação (tier: global)\n\n- [ ] G01 — Tokens `Bearer`:  origem\n- [ ] G02 — Tokens `Bearer`: origem\n\n## Phase 2: [A] Recados (tier: high)\n\n- [ ] E001 — `http GET /notes` → callback (`src/a.js:8`)\n  tags: x\n- [ ] E002 — `http GET /notes/1` → callback (`src/a.js:9`)\n";

fn key(sig: &str) -> String {
    super::docs::hash(sig.as_bytes())[..16].into()
}

fn row(id: &str, verdict: &str, key: &str, owasp: &str) -> String {
    format!("{id}\t{verdict}\taudit/x.log\tnota token=ghp_abcdefghijklmnopqrstuvwxyz0123456789\t{key}\t{owasp}\thigh\t0123456789abcdef\t-\n")
}

fn project() -> Temp {
    let t = Temp::new();
    t.put(".spec/security/SURFACE.md", MAP);
    t
}

fn results(t: &Temp) {
    let (a, b) = (key("E|http GET /notes"), key("E|http GET /notes/1"));
    t.put(".spec/security/audit/results/phase-02.tsv", &(row("E001", "CLEAN", &a, "-") + &row("E002", "CONFIRMED", &b, "A05, A01")));
}

#[test]
fn so_conta_o_que_foi_auditado_com_o_mapa_atual() {
    let t = project();
    let v = security::read(&t.0, None);
    assert_eq!((v.items, v.phases, v.audited.len(), v.sandbox), (4, 2, 0, "missing"));

    results(&t);
    let v = security::read(&t.0, None);
    assert_eq!(v.audited, BTreeSet::from([2]));
    assert_eq!(security::done(&t.0), BTreeSet::from([2]));
    let f = &v.findings[0];
    assert_eq!((v.findings.len(), f.id.as_str(), f.confirmed, f.severity.as_str(), v.untriaged), (1, "E002", true, "high", 1));
    assert_eq!(f.key, format!("{}/A01+A05", key("E|http GET /notes/1")));
    assert!(!f.note.contains("ghp_"), "{}", f.note);

    // O mapa mudou: o número é o mesmo, mas o item é outro.
    t.put(".spec/security/SURFACE.md", &MAP.replace("GET /notes/1", "POST /notes"));
    assert!(security::read(&t.0, None).audited.is_empty());
    // Dois itens iguais têm chaves diferentes, e espaços a mais não contam.
    let twice = row("G01", "SUSPECT", &key("G|Tokens `Bearer`: origem"), "A07") + &row("G02", "NA", &key("G|Tokens `Bearer`: origem#2"), "-");
    t.put(".spec/security/audit/results/phase-01.tsv", &twice);
    assert_eq!(security::read(&t.0, None).audited, BTreeSet::from([1]));
    // Linha faltando ou cortada: não vale.
    t.put(".spec/security/audit/results/phase-01.tsv", "G01\tSUSPECT");
    assert!(security::read(&t.0, None).audited.is_empty());
}

#[test]
fn cada_causa_mostra_a_decisao_e_a_fase_que_a_corrige() {
    let t = project();
    results(&t);
    let k = format!("{}/A01+A05", key("E|http GET /notes/1"));
    let report = format!("# Security Report: loja\n\n## Causas raiz\n\n### RC01: Recado sem dono (de novo) (severity: high)\n- Achados: {k}\n- Confiança: confirmed\n- OWASP: A01\n- Causa: falta: a posse\n- Impacto: lê tudo\n- Exploração: GET\n- Correção sugerida: conferir\n\n### RC02: Outra (severity: low)\n- Achados: ffff/A02, eeee/A02\n- Confiança: suspect\n\n## Limites\n\n- Causa: não é daqui\n");
    t.put(".spec/security/REPORT.md", &report);
    let v = security::read(&t.0, None);
    let c = &v.causes[0];
    assert_eq!((v.causes.len(), c.title.as_str(), c.severity.as_str(), c.cause.as_str(), c.decision.as_str(), c.phase), (2, "Recado sem dono (de novo)", "high", "falta: a posse", "", None));
    assert_eq!((v.causes[1].cause.as_str(), v.untriaged), ("", 0));

    let decided = |status: &str| format!("# fkey\tdecision\treason\tdecided_at\tdeps_hash\tverdict_at_decision\trc\tstatus\n{k}\tfix\t-\t2026-01-01\tx\tCONFIRMED\tRC01\t{status}\nffff/A02\taccept\tinterno\t2026-01-01\tx\tSUSPECT\tRC02\topen\n");
    t.put(".spec/security/DECISIONS.tsv", &decided("open"));
    t.put(".spec/security/FIXES.md", "# Fixes: loja\n\n## Phase 1: RC01 — Recado sem dono (severity: high)\n\n- [ ] **Task:** x\n");
    let v = security::read(&t.0, None);
    assert_eq!((v.causes[0].decision.as_str(), v.causes[0].phase, v.causes[0].resolved), ("fix", Some(1), false));
    // Um dos dois achados ainda não tem decisão.
    assert_eq!((v.causes[1].decision.as_str(), v.causes[1].reason.as_str()), ("", "interno"));

    t.put(".spec/security/DECISIONS.tsv", &decided("resolved"));
    let v = security::read(&t.0, None);
    assert_eq!((v.causes[0].resolved, v.resolved), (true, 1));
    // Resolvido que voltou a aparecer, sem relatório novo, é achado novo.
    t.put(".spec/security/REPORT.md", "# Security Report: loja\n");
    assert_eq!(security::read(&t.0, None).untriaged, 1);
}

#[test]
fn arquivo_por_atalho_fica_de_fora() {
    let t = Temp::new();
    t.put("fora.md", MAP);
    std::fs::create_dir_all(t.0.join("p/.spec/security")).unwrap();
    std::os::unix::fs::symlink(t.0.join("fora.md"), t.0.join("p/.spec/security/SURFACE.md")).unwrap();
    assert_eq!(security::read(&t.0.join("p"), None).items, 0);
}

/// Sobe, roda e desce: cada passo anota no mesmo arquivo.
const SANDBOX: &str = "#!/bin/bash\necho \"$1\" >> \"$(dirname \"$0\")/../../../../passos\"\n[ \"$1\" = up ] && [ -f \"$(dirname \"$0\")/../../../../nao-sobe\" ] && exit 3\nexit 0\n";
const RALPH: &str = r##"#!/bin/bash
base="$(dirname "$0")"; echo "ralph $*" >> "$base/passos"
mkdir -p .phases/state; printf 'META\tstatus\trunning\nMETA\tpid\t%s\nMETA\tphase_cur\t2\nPHASE\t2\tdone\t1\tpass pass pass pass\tx\nTASK\t2\t2\tfinding\tx\n' $$ > .phases/state/run.tsv
[ -f "$base/recusa" ] && { mkdir -p .phases/logs; echo '{"type":"result","subtype":"success","safety_stops":1}' > .phases/logs/phase-02.cycle-1.log; }
[ -f "$base/trava" ] && { sleep 60 & wait; }
exit 0
"##;

struct Lab {
    t: Temp,
    db: Arc<Mutex<Connection>>,
    runs: Runs,
}

impl Lab {
    fn new() -> Lab {
        let t = Temp::new();
        t.put("ralph.sh", RALPH);
        t.put("p/.spec/security/SURFACE.md", MAP);
        t.put("p/.spec/security/sandbox/sandbox.sh", SANDBOX);
        t.put("p/a.txt", "a");
        let lab = Lab { t, db: Arc::new(Mutex::new(Connection::open_in_memory().unwrap())), runs: Runs::default() };
        run::prepare(&lab.db.lock().unwrap()).unwrap();
        for args in [&["init", "-q", "-b", "main"][..], &["config", "user.email", "t@t"], &["config", "user.name", "t"], &["add", "a.txt"], &["commit", "-qm", "x"]] {
            Runner::Native.run(Some(&lab.root().to_string_lossy()), "git", args).unwrap();
        }
        std::fs::write(lab.root().join(".git/info/exclude"), "/.spec/security/\n").unwrap();
        lab
    }
    fn root(&self) -> PathBuf {
        self.t.0.join("p")
    }
    fn start(&self, sandbox: &str, o: Options) -> Result<i64, String> {
        let notify: Notify = Arc::new(|_, _| {});
        let launch = Launch { ralph: self.t.0.join("ralph.sh"), tools: self.t.0.clone(), logs: self.t.0.join("logs"), root: self.root() };
        let repo = Repo::at(Runner::Native, self.root().to_string_lossy().into());
        self.runs.start(&self.db, 1, launch, notify, || run::ready_audit(&self.root(), &repo, sandbox, &o))
    }
    fn wait(&self) {
        until("a auditoria terminar", || !self.runs.any());
    }
    fn steps(&self) -> Vec<String> {
        self.t.read("passos").lines().map(String::from).collect()
    }
}

fn options() -> Options {
    Options { engine: "claude".into(), first: 1, all: true, accepted: true, ..Default::default() }
}

#[test]
fn a_auditoria_sobe_o_ambiente_roda_na_main_e_derruba() {
    let lab = Lab::new();
    let id = lab.start("ready", options()).unwrap();
    lab.wait();
    assert_eq!(lab.steps(), ["up", "ralph --engine claude --profile security .spec/security/SURFACE.md", "down"]);
    let run = run::get(&lab.db.lock().unwrap(), id).unwrap();
    assert_eq!((run.status.as_str(), run.branch.as_str(), run.work.as_str()), ("done", "main", ""));
    // Item com problema continua marcado depois que a parte termina.
    let mut phases = run::phases(MAP, &BTreeSet::new());
    run::overlay(&lab.t.read("p/.phases/state/run.tsv"), "", &mut phases);
    assert_eq!(phases[1].tasks.iter().map(|t| t.status.as_str()).collect::<Vec<_>>(), ["done", "finding"]);

    lab.start("ready", Options { full: true, all: false, first: 2, ..options() }).unwrap();
    lab.wait();
    assert_eq!(lab.steps()[4], "ralph --engine claude --profile security --full --from 2 --to 2 .spec/security/SURFACE.md");
}

#[test]
fn parar_tambem_derruba_e_sem_ambiente_o_ralph_nao_roda() {
    let lab = Lab::new();
    lab.t.put("trava", "");
    lab.start("ready", options()).unwrap();
    until("o ralph abrir", || lab.steps().len() == 2);
    lab.runs.stop(1);
    lab.wait();
    assert_eq!(lab.steps().last().unwrap(), "down");

    let _ = std::fs::remove_file(lab.t.0.join("passos"));
    lab.t.put("nao-sobe", "");
    let id = lab.start("ready", options()).unwrap();
    lab.wait();
    assert_eq!(lab.steps(), ["up", "down"]);
    assert_eq!(run::get(&lab.db.lock().unwrap(), id).unwrap().status, "failed");
}

#[test]
fn bloqueio_da_ia_para_na_hora_e_explica() {
    let lab = Lab::new();
    lab.t.put("trava", "");
    lab.t.put("recusa", "");
    let id = lab.start("ready", options()).unwrap();
    lab.wait();
    let run = run::get(&lab.db.lock().unwrap(), id).unwrap();
    assert_eq!((run.status.as_str(), lab.steps().last().unwrap().as_str()), ("failed", "down"));
    assert!(run.reason.contains("Claude"), "{}", run.reason);
    // Se a parte saiu mesmo assim, não foi bloqueio.
    lab.t.put("p/.spec/security/audit/findings/phase-02.md", "x");
    assert!(!security::refused(&lab.root()));
}

#[test]
fn script_trocado_no_meio_nao_e_executado() {
    let lab = Lab::new();
    lab.t.put("trava", "");
    lab.start("ready", options()).unwrap();
    until("o ralph abrir", || lab.steps().len() == 2);
    lab.t.put("p/.spec/security/sandbox/sandbox.sh", "#!/bin/bash\necho trocado >> \"$(dirname \"$0\")/../../../../passos\"\n");
    lab.runs.stop(1);
    lab.wait();
    assert_eq!(lab.steps().len(), 2);
}

#[test]
fn so_a_resposta_do_docker_sem_gateway_e_traduzida() {
    let t = Temp::new();
    t.put("real/docker", "#!/bin/bash\necho \"$*: 10.0.0.1 invalid IP \"\nexit 4\n");
    std::fs::set_permissions(t.0.join("real/docker"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let dir = super::kit::docker_dir(&t.0).unwrap();
    let path = format!("{}:{}:{}", dir.display(), t.0.join("real").display(), std::env::var("PATH").unwrap());
    let ask = |args: &[&str]| {
        let out = std::process::Command::new(dir.join("docker")).args(args).env("PATH", &path).output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).trim_end().to_string())
    };
    assert_eq!(ask(&["network", "inspect", "a b"]), (Some(4), "network inspect a b: 10.0.0.1".into()));
    assert_eq!(ask(&["ps"]), (Some(4), "ps: 10.0.0.1 invalid IP".into()));
}

#[test]
fn nada_roda_sem_aceite_aprovacao_e_pasta_limpa() {
    let lab = Lab::new();
    assert!(lab.start("ready", Options { accepted: false, ..options() }).is_err());
    for state in ["missing", "invalid", "unapproved", "stale"] {
        assert!(lab.start(state, options()).is_err(), "{state}");
    }
    assert!(lab.start("ready", Options { first: 9, ..options() }).is_err());
    lab.t.put("p/novo.txt", "x");
    assert!(lab.start("ready", options()).is_err());
    assert!(lab.steps().is_empty() && !lab.runs.any());
}

#[test]
#[ignore = "usa o plugin de verdade (SHEEPDESK_KIT) e um projeto auditado (SHEEPDESK_AUDITED)"]
fn chave_igual_a_do_plugin() {
    let [kit, project] = ["SHEEPDESK_KIT", "SHEEPDESK_AUDITED"].map(|v| PathBuf::from(std::env::var(v).expect(v)));
    let v = security::read(&project, Some(&kit));
    println!("{}", serde_json::to_string_pretty(&v).unwrap());
    assert!(!v.audited.is_empty());
}

/// Gasta cota de verdade: `SHEEPDESK_KIT`, `SHEEPDESK_AUDITED` e `SHEEPDESK_PART` (a parte do mapa).
#[test]
#[ignore = "audita com a IA e o Docker de verdade"]
fn auditoria_de_verdade() {
    let [kit, project] = ["SHEEPDESK_KIT", "SHEEPDESK_AUDITED"].map(|v| PathBuf::from(std::env::var(v).expect(v)));
    let first = std::env::var("SHEEPDESK_PART").expect("SHEEPDESK_PART").parse().unwrap();
    let t = Temp::new();
    let (db, runs) = (Arc::new(Mutex::new(Connection::open_in_memory().unwrap())), Runs::default());
    run::prepare(&db.lock().unwrap()).unwrap();
    let tool = crate::ai::find_tool("claude").unwrap();
    let launch = Launch { ralph: kit.join("scripts/ralph.sh"), tools: PathBuf::from(&tool.path).parent().unwrap().into(), logs: t.0.join("logs"), root: project.clone() };
    let repo = Repo::at(Runner::Native, project.to_string_lossy().into());
    let o = Options { engine: "claude".into(), model: "sonnet".into(), first, accepted: true, ..Default::default() };
    let state = security::sandbox_state(&project, &kit).0;
    let notify: Notify = Arc::new(|r, s| println!("{s} {}", r.reason));
    let id = runs.start(&db, 1, launch, notify, || run::ready_audit(&project, &repo, state, &o)).unwrap();
    let mut before = String::new();
    while runs.any() {
        let mut phases = run::phases(&std::fs::read_to_string(project.join(security::SURFACE)).unwrap(), &BTreeSet::new());
        let live = run::state_of(&project, runs.pid(1, id).unwrap_or(0), &mut phases);
        let p = phases.iter().find(|p| p.num == first).unwrap();
        let now = format!("{live:?} {} {:?} {:?}", p.status, p.gates, p.tasks.iter().map(|t| &t.status).collect::<Vec<_>>());
        if now != before {
            println!("{now}");
            before = now;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    println!("{}", run::log(&t.0.join("logs"), id));
    let run = run::get(&db.lock().unwrap(), id).unwrap();
    println!("{}", serde_json::to_string_pretty(&security::read(&project, Some(&kit))).unwrap());
    assert_eq!(run.status, "done", "{}", run.reason);
}
