//! A fila inteira com um Claude Code de mentira, git de verdade e as conversas de verdade. O pedido diz o que ele faz.

use super::*;
use crate::ai::Tool;
use crate::runner::Runner;
use crate::work::Work;
use crate::work_talk::{Launch, Notify, WorkTalks};
use std::path::{Path, PathBuf};
use std::process::Command as Run;
use std::time::{Duration, Instant};

const CLAUDE: &str = r##"#!/bin/bash
base="$(cd "$(dirname "$0")" && pwd)"
all="$*"
while [ $# -gt 0 ]; do case "$1" in --session-id) sid="$2"; new=1;; --resume) sid="$2";; --max-budget-usd) cap="$2";; esac; shift; done
msg="$(cat)"; file="$base/home/projects/-x/$sid.jsonl"
mkdir -p "$(dirname "$file")"
echo "$cap|${new:-0}|$msg" >> "$base/calls"
echo x > "$base/dentro.$sid"; [ "$(ls "$base"/dentro.* | wc -l)" -gt 1 ] && echo x >> "$base/juntas"
trap 'rm -f "$base/dentro.$sid"' EXIT
echo '{"type":"user","message":{"content":"'"$msg"'"}}' >> "$file"
# A cota não renova por o pedido agora ser "continue".
grep -q '"cota"' "$file" && msg="$msg cota"
state=done; text=feito
case "$msg" in *pergunta*) state=question; text="Qual?";; *fala*) text="o limite de uso (usage limit) e o crédito do cartão";; esac
case "$msg" in
  *morre*) exit 1;;
  *trava*) if [ ! -f "$base/solta" ]; then sleep 60 & wait; fi;;
  *estoura*) echo z > metade.txt; echo '{"type":"result","subtype":"error_max_budget_usd","is_error":true,"total_cost_usd":2.0,"errors":["Reached maximum budget"],"terminal_reason":"budget_exhausted"}'; exit 1;;
  *cota*) if [ ! -f "$base/renovou" ]; then
      cat "$base/evento" 2>/dev/null || echo '{"type":"rate_limit_event","rate_limit_info":{"status":"rejected"}}'
      echo '{"type":"result","subtype":"success","is_error":true,"total_cost_usd":0,"result":"You hit your limit","terminal_reason":"api_error"}'; exit 1; fi;;
esac
[ $state = done ] && echo "$RANDOM$RANDOM" >> mudou.txt
reply='"'"$text"'\n\n<task-status>\n{\"state\":\"'$state'\",\"summary\":\"'"$text"'\",\"commit\":\"feat: algo\"}\n</task-status>"'
echo '{"type":"assistant","message":{"content":[{"type":"text","text":'"$reply"'}]}}' >> "$file"
echo '{"type":"result","subtype":"success","is_error":false,"result":'"$reply"',"total_cost_usd":0.5}'
"##;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Run::new("git").current_dir(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn until(what: &str, test: impl Fn() -> bool) {
    let started = Instant::now();
    while !test() {
        assert!(started.elapsed() < Duration::from_secs(40), "demorou demais: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn limits(max_task: f64, max_total: f64) -> Limits {
    Limits { max_task, max_total, max_quota: 90, max_minutes: 60, auto: false }
}

struct Inner {
    root: PathBuf,
    db: Db,
    talks: WorkTalks,
    gate: Gate,
    over: Mutex<Option<String>>,
    /// No lugar da consulta de limites do app.
    quota: Mutex<Option<Quota>>,
    /// Com o Claude Code desta máquina, no lugar do de mentira.
    real: bool,
}

impl Drop for Inner {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[derive(Clone)]
struct Lab(Arc<Inner>);

impl Host for Lab {
    fn db(&self) -> &Db {
        &self.0.db
    }
    fn repo(&self, _: i64) -> Result<Repo, String> {
        Ok(Repo::at(Runner::Native, self.dir().to_string_lossy().into_owned()))
    }
    fn ready(&self) -> Result<(), String> {
        Ok(())
    }
    fn over(&self) -> Result<Option<String>, String> {
        Ok(self.0.over.lock().unwrap().clone())
    }
    fn quota(&self) -> Option<Quota> {
        self.0.quota.lock().unwrap().clone().or(self.0.talks.quota())
    }
    fn active(&self, id: &str) -> bool {
        self.0.talks.active(id)
    }
    fn say(&self, id: &str, text: String) -> Result<(), String> {
        let dir = sessions::get_session(&self.0.db.lock().unwrap(), id)?.worktree_path;
        let launch = Launch {
            images: None,
            claude: if self.0.real { crate::ai::find_tool("claude").unwrap() } else { Tool { runner: Runner::Native, path: self.0.root.join("bin/claude").to_string_lossy().into() } },
            runner: Runner::Native, dir: dir.clone(), host: dir, home: self.home(), shared: false, from_issue: false, idle: Duration::from_secs(120), tests_limit: Duration::from_secs(20),
        };
        let lab = self.clone();
        let notify: Notify = Arc::new(move |t: &Talk| {
            let stopped = remember(&lab.0.db.lock().unwrap(), t, crate::now()).unwrap();
            if stopped {
                lab.go();
            }
        });
        self.0.talks.say(&self.0.db, launch, id, text, notify, || Ok(()))
    }
    fn again(&self, talk: &Talk) -> Result<String, String> {
        work_talk::again(talk, &self.home())
    }
    fn told(&self) {}
}

impl Lab {
    fn new() -> Lab {
        Lab::with(false)
    }

    fn with(real: bool) -> Lab {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!("sheepdesk-fila-{}", crate::investigate::random_hex(6)));
        let dir = root.join("loja 'a'");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(root.join("bin/claude"), CLAUDE).unwrap();
        std::fs::set_permissions(root.join("bin/claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        for (k, v) in [("user.name", "Teste"), ("user.email", "teste@example.com"), ("commit.gpgsign", "false"), ("core.hooksPath", "/dev/null")] {
            git(&dir, &["config", k, v]);
        }
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "zero"]);
        let db = Connection::open_in_memory().unwrap();
        tasks::prepare(&db).unwrap();
        sessions::prepare(&db).unwrap();
        work_talk::prepare(&db).unwrap();
        prepare(&db).unwrap();
        Lab(Arc::new(Inner { root, db: Arc::new(Mutex::new(db)), talks: Default::default(), gate: Default::default(), over: Default::default(), quota: Default::default(), real }))
    }

    fn dir(&self) -> PathBuf {
        self.0.root.join("loja 'a'")
    }

    fn home(&self) -> PathBuf {
        if self.0.real { crate::harness::history::claude_home() } else { self.0.root.join("bin/home") }
    }

    fn db<T>(&self, f: impl FnOnce(&Connection) -> T) -> T {
        f(&self.0.db.lock().unwrap())
    }

    fn go(&self) {
        let lab = self.clone();
        std::thread::spawn(move || step(&lab, &lab.0.gate).unwrap());
    }

    fn task(&self, title: &str) -> New {
        let task_id = self.db(|db| tasks::add(db, 1, title, "", None).unwrap());
        let flow = Flow { talk: true, commit: true, advance: true, timer: true, ..Default::default() };
        New { project_id: 1, task_id, title: title.into(), notes: String::new(), model: String::new(), prompt: title.into(), branch: format!("ai/t-{task_id}"), base: "main".into(), flow }
    }

    fn put(&self, new: &[New], max_task: f64, max_total: f64) {
        self.put_with(new, &limits(max_task, max_total));
    }

    fn put_with(&self, new: &[New], limits: &Limits) {
        assert_eq!(add(self, &self.0.gate, new, limits).unwrap(), []);
    }

    /// Põe na fila e deixa andar até parar.
    fn run(&self, titles: &[&str]) -> Vec<New> {
        let new: Vec<New> = titles.iter().map(|t| self.task(t)).collect();
        self.put(&new, 2.0, 20.0);
        self.go();
        self.rest();
        new
    }

    fn queue(&self) -> Queue {
        self.db(|db| current(db).unwrap().unwrap())
    }

    fn items(&self) -> Vec<Item> {
        let id = self.queue().id;
        self.db(|db| items(db, id).unwrap())
    }

    fn rest(&self) {
        until("a fila parar", || self.queue().status != "running" && !self.0.talks.any());
        // O último aviso ainda pode estar decidindo.
        drop(self.0.gate.turn.lock().unwrap());
    }

    fn is(&self, status: &str, why: &str) {
        let q = self.queue();
        assert_eq!((q.status.as_str(), q.why.as_str()), (status, why), "{}", q.error);
    }

    /// Como cada uma acabou.
    fn ends(&self) -> Vec<String> {
        self.items().iter().map(|i| if i.state == "started" { format!("{}:{}", i.status, i.why) } else { format!("{}:{}", i.state, i.note) }).collect()
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.0.root.join("bin/calls")).unwrap_or_default().lines().map(String::from).collect()
    }

    fn commits(&self, branch: &str) -> usize {
        git(&self.dir(), &["rev-list", "--count", &format!("main..{branch}")]).parse().unwrap()
    }

    fn touch(&self, name: &str) {
        std::fs::write(self.0.root.join("bin").join(name), "x").unwrap();
    }

    fn column(&self, new: &New) -> i64 {
        self.db(|db| tasks::status_of(db, new.task_id).unwrap())
    }

    /// Fecha o app e abre de novo, sobre os mesmos dados.
    fn reopen(self) -> Lab {
        self.0.gate.close();
        self.0.talks.shutdown();
        until("as conversas pararem", || !self.0.talks.any());
        std::thread::sleep(Duration::from_millis(200));
        self.db(|db| {
            work_talk::prepare(db).unwrap();
            prepare(db).unwrap();
        });
        let old = &self.0;
        let root = old.root.with_extension("2");
        std::fs::rename(&old.root, &root).unwrap();
        std::fs::rename(&root, &old.root).unwrap();
        let next = Lab(Arc::new(Inner { root: old.root.clone(), db: old.db.clone(), talks: Default::default(), gate: Default::default(), over: Default::default(), quota: Default::default(), real: false }));
        // A pasta agora é da nova: a antiga não pode apagá-la ao sair.
        std::mem::forget(self);
        next
    }
}

#[test]
fn pergunta_teste_reprovado_e_teto_nao_seguram_a_fila() {
    let lab = Lab::new();
    let mut new: Vec<New> = ["um", "pergunta", "reprova", "estoura", "fala do cartão", "seis"].iter().map(|t| lab.task(t)).collect();
    new[2].flow = Flow { tests: true, test_cmd: "exit 1".into(), ..new[2].flow.clone() };
    lab.put(&new, 2.0, 20.0);
    lab.go();
    lab.rest();
    lab.is("done", "");
    assert_eq!(lab.ends(), ["done:", "waiting:question", "failed:tests", "failed:budget", "done:", "done:"]);
    assert_eq!(new.iter().map(|n| lab.commits(&n.branch)).collect::<Vec<_>>(), [1, 0, 0, 0, 1, 1]);
    assert_eq!(new.iter().map(|n| lab.column(n)).collect::<Vec<_>>(), [2, 1, 1, 1, 2, 2]);
    // Uma de cada vez, com o teto em cada chamada, e a pasta do projeto intacta.
    assert!(!lab.0.root.join("bin/juntas").exists());
    assert!(lab.calls().iter().all(|c| c.starts_with("2.0000|1|")), "{:?}", lab.calls());
    assert_eq!(git(&lab.dir(), &["status", "--porcelain"]), "");
    assert_eq!(git(&lab.dir(), &["branch", "--show-current"]), "main");
    assert!(!lab.db(tasks::timer_running));
    assert_eq!(lab.db(|db| view(db).unwrap().unwrap().cost), 0.5 * 5.0 + 2.0);
}

#[test]
fn cota_esgotada_para_a_fila_e_continua_na_mesma_conversa() {
    let lab = Lab::new();
    lab.run(&["um", "cota", "tres"]);
    lab.is("paused", "quota");
    assert_eq!(lab.ends(), ["done:", "failed:quota", "waiting:"]);
    // Continuar sem ter renovado para de novo, e não passa para a seguinte.
    resume(&lab, &lab.0.gate).unwrap();
    lab.go();
    lab.rest();
    lab.is("paused", "quota");
    assert_eq!(lab.calls().len(), 3);

    lab.touch("renovou");
    resume(&lab, &lab.0.gate).unwrap();
    lab.go();
    lab.rest();
    lab.is("done", "");
    assert_eq!(lab.ends(), ["done:", "done:", "done:"]);
    let calls = lab.calls();
    assert_eq!(calls.iter().filter(|c| c.contains("|1|")).count(), 3, "uma conversa por tarefa: {calls:?}");
    // O pedido já tinha chegado: não vai de novo.
    assert!(calls[2].contains("|0|Continue"), "{calls:?}");
}

fn quota(percent: f64, resets_at: i64) -> Quota {
    let line = format!(r#"{{"type":"rate_limit_event","rate_limit_info":{{"status":"allowed","resetsAt":{resets_at},"unifiedWindows":{{"five_hour":{{"utilization":{},"resetsAt":{resets_at}}}}}}}}}"#, percent / 100.0);
    Quota::read(&line, crate::now()).unwrap()
}

impl Lab {
    fn reads(&self, quota: Option<Quota>) {
        *self.0.quota.lock().unwrap() = quota;
    }

    fn go_on(&self) {
        resume(self, &self.0.gate).unwrap();
        self.go();
        self.rest();
    }
}

#[test]
fn a_cota_renovada_continua_so_quando_a_pessoa_pediu() {
    let lab = Lab::new();
    let at = crate::now() + 3600;
    std::fs::write(lab.0.root.join("bin/evento"), format!("{{\"type\":\"rate_limit_event\",\"rate_limit_info\":{{\"status\":\"rejected\",\"resetsAt\":{at}}}}}\n")).unwrap();
    lab.run(&["cota", "dois"]);
    lab.is("paused", "quota");
    assert_eq!(lab.queue().until, at);
    let back = |now| renewed(&lab, &lab.0.gate, now).unwrap();
    assert!(!back(at + 9999), "ninguém pediu");
    set_limits(&lab, &lab.0.gate, &Limits { auto: true, ..limits(2.0, 20.0) }).unwrap();
    assert!(!back(at) && !back(at + SLACK - 1));
    lab.touch("renovou");
    assert!(back(at + SLACK));
    assert!(!back(at + SLACK), "uma vez só");
    lab.go();
    lab.rest();
    lab.is("done", "");
    assert_eq!((lab.ends(), lab.calls().len()), (vec!["done:".to_string(), "done:".into()], 3));
}

#[test]
fn abrir_o_app_nao_retoma_a_que_esperava_a_cota() {
    let lab = Lab::new();
    let at = crate::now() + 3600;
    lab.reads(Some(quota(95.0, at)));
    let new = [lab.task("um")];
    lab.put_with(&new, &Limits { auto: true, ..limits(2.0, 20.0) });
    lab.go();
    lab.rest();
    lab.is("paused", "near");
    assert!(lab.queue().comes_back());
    let lab = lab.reopen();
    lab.is("paused", "near");
    assert!(!renewed(&lab, &lab.0.gate, at + SLACK).unwrap());
    assert!(lab.calls().is_empty());
}

#[test]
fn perto_do_fim_da_cota_nao_comeca_outra() {
    let lab = Lab::new();
    let at = crate::now() + 3600;
    lab.reads(Some(quota(89.0, at)));
    lab.run(&["um"]);
    lab.is("done", "");
    lab.reads(Some(quota(90.0, at)));
    lab.run(&["dois", "tres"]);
    lab.is("paused", "near");
    assert_eq!((lab.queue().until, lab.calls().len()), (at, 1));
    // Continuar agora é usar a sobra: não para de novo no mesmo lugar.
    lab.go_on();
    lab.is("done", "");
    assert_eq!(lab.queue().limits.max_quota, 100);
    // Já renovada, o limite escolhido continua valendo.
    lab.reads(Some(quota(95.0, at)));
    lab.run(&["quatro"]);
    lab.is("paused", "near");
    lab.reads(Some(quota(1.0, at)));
    lab.go_on();
    assert_eq!((lab.queue().status.as_str(), lab.queue().limits.max_quota), ("done", 90));
}

#[test]
fn credito_pago_espera_a_pessoa_aceitar() {
    let lab = Lab::new();
    let mut paid = quota(10.0, crate::now() + 3600);
    paid.extra = true;
    lab.reads(Some(paid));
    let new = ["um", "dois"].map(|t| lab.task(t));
    lab.put_with(&new, &Limits { auto: true, ..limits(2.0, 20.0) });
    lab.go();
    lab.rest();
    lab.is("paused", "extra");
    assert!(!renewed(&lab, &lab.0.gate, i64::MAX).unwrap() && lab.calls().is_empty());
    lab.go_on();
    lab.is("done", "");
    assert_eq!(lab.calls().len(), 2);
}

#[test]
fn duas_falhas_seguidas_param_a_fila_e_uma_nao() {
    let lab = Lab::new();
    lab.run(&["morre", "um", "morre", "morre", "dois", "morre"]);
    lab.is("paused", "failures");
    assert!(!lab.queue().error.is_empty());
    assert_eq!(lab.ends(), ["failed:", "done:", "failed:", "failed:", "waiting:", "waiting:"]);
    // O que já foi visto não conta de novo.
    lab.go_on();
    lab.is("done", "");
    assert_eq!(&lab.ends()[4..], ["done:", "failed:"]);
}

#[test]
fn a_interrompida_tambem_respeita_o_teto_da_fila() {
    let lab = Lab::new();
    let new = ["um", "trava"].map(|t| lab.task(t));
    lab.put(&new, 1.0, 1.2);
    lab.go();
    until("a segunda começar", || lab.calls().len() == 2);
    let lab = lab.reopen();
    lab.touch("solta");
    lab.go_on();
    lab.is("done", "");
    assert!(lab.calls()[2].starts_with("0.7000|0|"), "{:?}", lab.calls());
    let id = lab.items()[1].session_id.clone().unwrap();
    let steps = lab.db(|db| work::load(db, &id).unwrap()).steps.unwrap();
    assert_eq!((steps.budget, steps.minutes), (1.0, 60));
}

#[test]
fn enquanto_a_fila_anda_quem_avisa_e_ela() {
    let lab = Lab::new();
    lab.put(&["trava"].map(|t| lab.task(t)), 2.0, 20.0);
    lab.go();
    until("começar", || lab.calls().len() == 1);
    let id = lab.items()[0].session_id.clone().unwrap();
    assert!(lab.db(|db| speaks_for(db, &id) && !speaks_for(db, "outra")));
    hold(&lab, &lab.0.gate, false).unwrap();
    assert!(!lab.db(|db| speaks_for(db, &id)));
    lab.0.talks.shutdown();
}

#[test]
fn desistir_da_que_parou_deixa_a_fila_seguir() {
    let lab = Lab::new();
    lab.run(&["cota", "dois"]);
    remove(&lab, &lab.0.gate, lab.items()[0].id).unwrap();
    resume(&lab, &lab.0.gate).unwrap();
    lab.go();
    lab.rest();
    lab.is("done", "");
    assert_eq!(lab.ends(), ["left:", "done:"]);
}

#[test]
fn fechar_o_app_nao_repete_nem_pula() {
    let lab = Lab::new();
    let new = ["um", "trava", "tres"].map(|t| lab.task(t));
    lab.put(&new, 2.0, 20.0);
    lab.go();
    until("a segunda começar", || lab.calls().len() == 2);
    let lab = lab.reopen();
    lab.is("paused", "closed");
    lab.go();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((lab.calls().len(), lab.ends()), (2, vec!["done:".to_string(), "interrupted:".into(), "waiting:".into()]));
    // Sem saber quanto a interrompida gastou, conta o teto inteiro dela.
    assert_eq!(spent(&lab.queue(), &lab.items()), 2.5);

    lab.touch("solta");
    resume(&lab, &lab.0.gate).unwrap();
    lab.go();
    lab.rest();
    lab.is("done", "");
    assert_eq!(lab.ends(), ["done:", "done:", "done:"]);
    assert_eq!(lab.calls().iter().filter(|c| c.contains("|1|")).count(), 3);
    assert_eq!(spent(&lab.queue(), &lab.items()), 1.5);
}

#[test]
fn fechar_entre_duas_nao_comeca_a_seguinte() {
    let lab = Lab::new();
    let new = ["um", "dois"].map(|t| lab.task(t));
    lab.put(&new, 2.0, 20.0);
    lab.0.gate.close();
    step(&lab, &lab.0.gate).unwrap();
    assert!(lab.calls().is_empty());
    let lab = lab.reopen();
    lab.is("paused", "closed");
    resume(&lab, &lab.0.gate).unwrap();
    lab.go();
    lab.rest();
    assert_eq!(lab.ends(), ["done:", "done:"]);
}

#[test]
fn pausar_deixa_terminar_e_parar_cancela() {
    let lab = Lab::new();
    let new = ["trava", "dois"].map(|t| lab.task(t));
    lab.put(&new, 2.0, 20.0);
    lab.go();
    until("a primeira começar", || lab.calls().len() == 1);
    assert!(hold(&lab, &lab.0.gate, false).unwrap().is_empty());
    assert!(close(&lab, &lab.0.gate).is_err());
    assert!(lab.0.talks.any());
    for id in hold(&lab, &lab.0.gate, true).unwrap() {
        lab.0.talks.cancel(&id);
    }
    lab.rest();
    std::thread::sleep(Duration::from_millis(200));
    lab.is("paused", "person");
    assert_eq!(lab.ends(), ["canceled:", "waiting:"]);
    // Quem parou não quer que ela volte sozinha.
    resume(&lab, &lab.0.gate).unwrap();
    lab.go();
    lab.rest();
    assert_eq!(lab.ends(), ["canceled:", "done:"]);
    close(&lab, &lab.0.gate).unwrap();
    assert!(lab.db(|db| view(db).unwrap()).is_none());
}

#[test]
fn varios_avisos_juntos_comecam_uma_so() {
    let lab = Lab::new();
    let new = ["trava", "trava dois"].map(|t| lab.task(t));
    lab.put(&new, 2.0, 20.0);
    let all: Vec<_> = (0..8).map(|_| { let lab = lab.clone(); std::thread::spawn(move || step(&lab, &lab.0.gate).unwrap()) }).collect();
    all.into_iter().for_each(|t| t.join().unwrap());
    until("a primeira começar", || lab.calls().len() == 1);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((lab.calls().len(), lab.items()[1].state.as_str()), (1, "waiting"));
    lab.0.talks.shutdown();
}

#[test]
fn o_teto_da_fila_conta_tambem_as_respostas() {
    let lab = Lab::new();
    let new = ["um", "dois", "tres"].map(|t| lab.task(t));
    lab.put(&new, 1.0, 1.4);
    lab.go();
    lab.rest();
    // Cada uma gasta 0,50 e recebe, no máximo, o que ainda falta para o teto da fila.
    lab.is("done", "");
    let caps: Vec<_> = lab.calls().iter().map(|c| c.split('|').next().unwrap().to_string()).collect();
    assert_eq!(caps, ["1.0000", "0.9000", "0.4000"]);
    let first = lab.items()[0].session_id.clone().unwrap();
    assert_eq!(lab.db(|db| work::load(db, &first).unwrap()).steps.unwrap().budget, 1.0);

    let more = [lab.task("quatro"), lab.task("cinco")];
    lab.put(&more, 0.5, 0.6);
    lab.go();
    lab.rest();
    lab.is("paused", "total");
    assert_eq!(lab.ends(), ["done:", "waiting:"]);
    set_limits(&lab, &lab.0.gate, &limits(0.5, 5.0)).unwrap();
    resume(&lab, &lab.0.gate).unwrap();
    lab.go();
    lab.rest();
    lab.is("done", "");
}

#[test]
fn o_orcamento_atingido_nao_deixa_comecar() {
    let lab = Lab::new();
    *lab.0.over.lock().unwrap() = Some("O orçamento diário foi atingido.".into());
    lab.run(&["um"]);
    lab.is("paused", "budget");
    assert!(lab.calls().is_empty() && lab.queue().error.contains("diário"));
}

#[test]
fn o_que_mudou_desde_a_conferencia_nao_roda() {
    let lab = Lab::new();
    let new = ["apagada", "pronta", "editada", "comecada", "ocupada", "boa"].map(|t| lab.task(t));
    lab.put(&new, 2.0, 20.0);
    lab.db(|db| {
        tasks::delete(db, new[0].task_id).unwrap();
        tasks::move_to(db, new[1].task_id, tasks::DONE, None, 5).unwrap();
        tasks::update(db, new[2].task_id, 1, "editada", "agora com detalhes", None).unwrap();
        let s = sessions::AiSessionRecord {
            id: "outra".into(), project_id: 1, agent: "claude".into(), model: String::new(), branch: "x".into(), base_branch: "main".into(), worktree_path: "/x".into(), prompt: String::new(),
            permission_mode: "default".into(), task_id: Some(new[3].task_id), status: "waiting".into(), created_at: crate::now(), updated_at: 1, arena_id: None,
        };
        sessions::insert_session(db, &s).unwrap();
    });
    // Uma branch de mesmo nome apareceu: o que está lá não é tocado.
    git(&lab.dir(), &["branch", &new[4].branch]);
    let before = git(&lab.dir(), &["rev-parse", &new[4].branch]);
    lab.go();
    lab.rest();
    assert_eq!(lab.ends(), ["out:gone", "out:finished", "out:changed", "out:work", "out:name", "done:"]);
    assert_eq!((lab.calls().len(), git(&lab.dir(), &["rev-parse", &new[4].branch])), (1, before));
    assert_eq!(git(&lab.dir(), &["worktree", "list"]).lines().count(), 2);
}

#[test]
fn a_fila_so_aceita_o_que_e_seguro() {
    let lab = Lab::new();
    let good = lab.task("boa");
    let refused = |new: &[New]| add(&lab, &lab.0.gate, new, &limits(2.0, 20.0)).unwrap().len();
    let with = |edit: &dyn Fn(&mut New)| {
        let mut n = good.clone();
        edit(&mut n);
        n
    };
    for bad in [
        with(&|n| n.flow.place = Place::Current),
        with(&|n| n.flow.place = Place::Branch),
        with(&|n| n.flow.accept_full = true),
        with(&|n| n.flow.accept_main = true),
        with(&|n| n.flow.talk = false),
        with(&|n| n.prompt = "  ".into()),
        with(&|n| { n.flow.tests = true; n.flow.test_cmd = "a\nb".into() }),
        with(&|n| n.branch = "main".into()),
        with(&|n| n.branch = "--upload-pack=x".into()),
        with(&|n| n.base = "nao-existe".into()),
        with(&|n| n.notes = "outra coisa".into()),
    ] {
        assert_eq!(refused(&[bad.clone()]), 1, "{bad:?}");
    }
    // Uma pasta solta com o nome também conta como em uso.
    let path = sessions::safe_worktree_path(&lab.dir().to_string_lossy(), &good.branch).unwrap();
    std::fs::create_dir_all(&path).unwrap();
    assert_eq!(refused(&[good.clone()]), 1);
    std::fs::remove_dir(&path).unwrap();
    // Repetida, ou com o nome de outra da mesma leva.
    assert_eq!(refused(&[good.clone(), good.clone()]), 1);
    let other = New { branch: good.branch.clone(), ..lab.task("outra") };
    assert_eq!(refused(&[good.clone(), other]), 1);
    assert!(lab.db(|db| view(db).unwrap()).is_none());
    for bad in [Limits { max_minutes: 0, ..limits(2.0, 20.0) }, Limits { max_quota: 0, ..limits(2.0, 20.0) }, Limits { max_quota: 101, ..limits(2.0, 20.0) }] {
        assert!(add(&lab, &lab.0.gate, &[good.clone()], &bad).is_err());
    }
    for (task, total) in [(0.1, 5.0), (3.0, 2.0), (f64::NAN, 5.0), (2.0, f64::INFINITY)] {
        assert!(add(&lab, &lab.0.gate, &[good.clone()], &limits(task, total)).is_err());
    }
    let many: Vec<New> = (0..11).map(|n| lab.task(&format!("t{n}"))).collect();
    assert!(add(&lab, &lab.0.gate, &many, &limits(2.0, 20.0)).is_err());
    assert!(add(&lab, &lab.0.gate, &[], &limits(2.0, 20.0)).is_err());
}

#[test]
fn a_ordem_e_a_da_pessoa_e_o_cronometro_dela_continua() {
    let lab = Lab::new();
    let mine = lab.task("minha");
    lab.db(|db| tasks::start_timer(db, mine.task_id, 1).unwrap());
    let new = ["a", "b", "c"].map(|t| lab.task(t));
    lab.put(&new, 2.0, 20.0);
    let ids: Vec<i64> = lab.items().iter().map(|i| i.id).collect();
    shift(&lab, &lab.0.gate, ids[2], true).unwrap();
    shift(&lab, &lab.0.gate, ids[0], true).unwrap();
    shift(&lab, &lab.0.gate, ids[1], false).unwrap();
    remove(&lab, &lab.0.gate, ids[0]).unwrap();
    let extra = [lab.task("d")];
    lab.put(&extra, 2.0, 20.0);
    lab.go();
    lab.rest();
    assert_eq!(lab.calls().iter().map(|c| c.rsplit('|').next().unwrap().to_string()).collect::<Vec<_>>(), ["c", "b", "d"]);
    assert!(lab.db(|db| tasks::list(db).unwrap()).iter().find(|t| t.id == mine.task_id).unwrap().running_since.is_some());
    assert!(remove(&lab, &lab.0.gate, ids[2]).is_err());
}

#[test]
fn o_resumo_mostra_os_arquivos_em_comum() {
    let lab = Lab::new();
    // Cada "feito" muda `mudou.txt`; a pergunta não muda nada.
    lab.run(&["um", "pergunta", "dois", "estoura"]);
    let ids: Vec<i64> = lab.items().iter().map(|i| i.id).collect();
    assert_eq!(shared_files(&lab).unwrap(), [Overlap { items: vec![ids[0], ids[2]], files: vec!["mudou.txt".into()] }]);
    // Depois do merge de uma, não há mais duas esperando.
    git(&lab.dir(), &["merge", "-q", "--ff-only", &lab.items()[0].branch]);
    assert_eq!(shared_files(&lab).unwrap(), []);
    // Encerrada, ainda dá para vê-la.
    close(&lab, &lab.0.gate).unwrap();
    assert!(lab.db(|db| view(db).unwrap()).is_none());
    assert_eq!(lab.db(|db| latest(db).unwrap()).unwrap().status, "closed");
    assert_eq!(overlaps(&[(1, 1, vec!["a".into()]), (2, 2, vec!["a".into()])]), [], "projetos diferentes");
}

#[test]
fn guardar_os_resumos_nao_troca_o_que_a_pessoa_escreveu() {
    let lab = Lab::new();
    let new = lab.run(&["um", "dois", "pergunta", "tres", "apagada"]);
    lab.db(|db| {
        task_result::save_summary(db, new[1].task_id, "meu texto").unwrap();
        tasks::delete(db, new[4].task_id).unwrap();
    });
    let ids: Vec<i64> = lab.items().iter().map(|i| i.id).collect();
    assert_eq!(lab.items().iter().map(|i| i.kept).collect::<Vec<_>>(), [Some(false), Some(true), Some(false), Some(false), None]);
    // A quarta não foi marcada; a pergunta não terminou.
    assert_eq!(lab.db(|db| keep(db, &[ids[0], ids[1], ids[2], ids[4]]).unwrap()), 1);
    let kept = |n: usize| lab.db(|db| task_result::get(db, new[n].task_id).unwrap()).summary;
    assert_eq!((kept(0).as_str(), kept(1).as_str(), kept(2).as_str(), kept(3).as_str()), ("feito", "meu texto", "", ""));
}

#[test]
fn o_tempo_soma_as_respostas_e_ignora_a_queda() {
    let lab = Lab::new();
    lab.run(&["um"]);
    let i = lab.items().remove(0);
    let base = i.seconds;
    let talk = |status: &str| Talk { status: status.into(), ..lab.db(|db| work_talk::get(db, i.session_id.as_deref().unwrap()).unwrap()) };
    let see = |status: &str, now| {
        let t = talk(status);
        lab.db(|db| remember(db, &t, now).unwrap())
    };
    assert!(!see("running", 1000) && !see("checking", 1040) && see("done", 1050));
    assert_eq!(lab.items()[0].seconds, base + 50);
    see("running", 2000);
    lab.db(|db| prepare(db).unwrap());
    see("interrupted", 9000);
    assert_eq!(lab.items()[0].seconds, base + 50);
}

#[test]
fn limpar_o_trabalho_nao_apaga_o_que_a_fila_sabe() {
    let lab = Lab::new();
    lab.run(&["um", "cota"]);
    let ids: Vec<String> = lab.items().iter().filter_map(|i| i.session_id.clone()).collect();
    lab.db(|db| ids.iter().for_each(|id| work_talk::forget(db, id).unwrap()));
    let all = lab.items();
    assert_eq!((all[0].status.as_str(), all[0].summary.as_str(), all[0].cost), ("done", "feito", 0.5));
    // A que parou não tem mais conversa a retomar: não prende a fila.
    resume(&lab, &lab.0.gate).unwrap();
    lab.go();
    lab.rest();
    lab.is("done", "");
}

#[test]
fn a_tarefa_de_uma_issue_continua_marcada() {
    let lab = Lab::new();
    let new = lab.task("um");
    lab.db(|db| tasks::set_issue(db, new.task_id, &IssueRef { number: 7, title: "um".into(), url: "https://github.com/a/b/issues/7".into() }).unwrap());
    lab.put(&[new], 2.0, 20.0);
    lab.go();
    lab.rest();
    let id = lab.items()[0].session_id.clone().unwrap();
    let w: Work = lab.db(|db| work::load(db, &id).unwrap());
    assert_eq!(w.issue.unwrap().number, 7);
}

/// Com o Claude Code de verdade, a conta desta máquina e a proteção ligada. À mão:
/// `cargo test --lib task_queue::tests::com_a_ia -- --ignored --nocapture`
#[test]
#[ignore]
fn com_a_ia_de_verdade() {
    let project = || {
        let lab = Lab::with(true);
        let dir = lab.dir();
        std::fs::create_dir_all(dir.join("test")).unwrap();
        std::fs::write(dir.join("package.json"), r#"{"name":"tarefas","version":"1.0.0","type":"module","scripts":{"test":"node --test"}}"#).unwrap();
        std::fs::write(dir.join("tarefas.js"), "const tarefas = [];\nexport function criar(titulo) {\n  tarefas.push({ id: tarefas.length + 1, titulo, feita: false });\n  return tarefas.at(-1);\n}\nexport function concluir(id) {\n  const t = tarefas.find((t) => t.id === id);\n  t.feita = true;\n  return t;\n}\n").unwrap();
        std::fs::write(dir.join("test/tarefas.test.js"), "import test from 'node:test';\nimport assert from 'node:assert';\nimport { criar, concluir } from '../tarefas.js';\ntest('conclui', () => { const t = criar('a'); assert.equal(concluir(t.id).feita, true); });\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-qm", "feat: lista de tarefas"]);
        lab
    };
    let task = |lab: &Lab, prompt: &str| {
        let mut n = lab.task(prompt);
        n.model = "sonnet".into();
        n.flow = Flow { tests: true, test_cmd: "npm test".into(), ..n.flow };
        n
    };
    let tell = |lab: &Lab| {
        eprintln!("cota: {:?}", lab.0.talks.quota());
        for i in lab.items() {
            eprintln!("{} | {} {} | US$ {:.2} | commits {} | {}", i.title.lines().next().unwrap(), i.status, i.why, i.cost, lab.commits(&i.branch), i.summary);
        }
    };
    std::thread::scope(|s| {
        s.spawn(|| {
            let lab = project();
            let new = [
                task(&lab, "Concluir uma tarefa que não existe derruba o programa\n\nconcluir(99) lança TypeError. Deve devolver null. Inclua um teste."),
                task(&lab, "Melhorar a listagem"),
                task(&lab, "Recusar título vazio\n\ncriar() deve lançar um Error se o título for vazio ou só espaços. Inclua um teste."),
            ];
            let started = Instant::now();
            lab.put(&new, 1.0, 3.0);
            lab.go();
            while lab.queue().status == "running" || lab.0.talks.any() {
                assert!(started.elapsed() < Duration::from_secs(400), "a IA demorou demais");
                std::thread::sleep(Duration::from_millis(200));
            }
            tell(&lab);
            eprintln!("{}s", started.elapsed().as_secs());
            assert_eq!(lab.ends(), ["done:", "waiting:question", "done:"]);
            assert_eq!(new.iter().map(|n| lab.commits(&n.branch)).collect::<Vec<_>>(), [1, 0, 1]);
        });
        s.spawn(|| {
            let lab = project();
            lab.put(&[task(&lab, "Crie editar(id, titulo) e apagar(id), que devolvem null se a tarefa não existe, com testes e um README.")], 1.0, 3.0);
            // Abaixo do mínimo da tela, para o teto chegar logo.
            lab.db(|db| db.execute("UPDATE ai_queue SET max_task = 0.06", []).unwrap());
            lab.go();
            let started = Instant::now();
            while lab.queue().status == "running" || lab.0.talks.any() {
                assert!(started.elapsed() < Duration::from_secs(300), "a IA demorou demais");
                std::thread::sleep(Duration::from_millis(200));
            }
            tell(&lab);
            assert_eq!(lab.ends(), ["failed:budget"]);
            // "Continuar" na conversa dá a ela um novo teto, e a tarefa termina.
            let id = lab.items()[0].session_id.clone().unwrap();
            lab.db(|db| work::change(db, &id, |w| w.steps.as_mut().unwrap().budget = 1.0).unwrap());
            let talk = lab.db(|db| work_talk::get(db, &id).unwrap());
            lab.say(&id, lab.again(&talk).unwrap()).unwrap();
            while lab.0.talks.any() {
                assert!(started.elapsed() < Duration::from_secs(300), "a IA demorou demais");
                std::thread::sleep(Duration::from_millis(200));
            }
            tell(&lab);
            assert_eq!(lab.ends(), ["done:"]);
        });
    });
}
