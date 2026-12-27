//! Com um Claude Code de mentira: ele grava o histórico, mexe na pasta como o texto manda e responde o
//! que o teste escreveu.

use super::*;
use crate::ai_sessions::insert_session;
use crate::work::Steps;
use std::process::Command as Run;

const CLAUDE: &str = r##"#!/bin/bash
base="$(cd "$(dirname "$0")" && pwd)"
printf '%s\n' "$@" > "$base/args"; echo x >> "$base/calls"
while [ $# -gt 0 ]; do case "$1" in --session-id) sid="$2"; new=1;; --resume) sid="$2";; esac; shift; done
msg="$(cat)"; file="$base/home/projects/-x/$sid.jsonl"
[ -z "$new" ] && [ ! -f "$file" ] && { echo "No conversation found" >&2; exit 1; }
mkdir -p "$(dirname "$file")"
echo '{"type":"user","message":{"content":"'"$msg"'"}}' >> "$file"
case "$msg" in
  *trava*) sleep 60 & echo $! > "$base/filho"; wait;;
  *cai*) echo "sem rede" >&2; exit 1;;
esac
case "$msg" in *muda*) echo "$RANDOM$RANDOM" >> mudou.txt;; esac
case "$msg" in *commita*) echo z > z.txt; git add -A; git -c core.hooksPath=/dev/null commit -qm "da ia";; esac
case "$msg" in *troca*) git switch -qc outra;; esac
reply="$(cat "$base/reply")"
echo '{"type":"assistant","message":{"content":[{"type":"text","text":'"$reply"'}]}}' | tee -a "$file"
echo '{"type":"result","subtype":"success","is_error":false,"result":'"$reply"',"total_cost_usd":0.25}'
"##;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Run::new("git").current_dir(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn block(state: &str, summary: &str) -> String {
    format!("Pronto.\n\n{OPEN}\n{{\"state\":\"{state}\",\"summary\":\"{summary}\",\"commit\":\"feat: algo\"}}\n{CLOSE}")
}

fn until(what: &str, test: impl Fn() -> bool) {
    let started = Instant::now();
    while !test() {
        assert!(started.elapsed() < Duration::from_secs(30), "demorou demais: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct Lab {
    root: PathBuf,
    db: Db,
    talks: WorkTalks,
    launch: Launch,
    told: Arc<Mutex<Vec<String>>>,
    task: i64,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Lab {
    fn new(shared: bool, steps: Steps) -> Lab {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!("sheepdesk-talk-{}", crate::investigate::random_hex(6)));
        let dir = root.join("loja 'a' $(x)");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(root.join("bin/claude"), CLAUDE).unwrap();
        std::fs::set_permissions(root.join("bin/claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        for (k, v) in [("user.name", "Teste"), ("user.email", "teste@example.com"), ("commit.gpgsign", "false"), ("core.hooksPath", "/dev/null")] {
            git(&dir, &["config", k, v]);
        }
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "zero"]);
        git(&dir, &["switch", "-qc", "task/1"]);
        let db = Connection::open_in_memory().unwrap();
        tasks::prepare(&db).unwrap();
        sessions::prepare(&db).unwrap();
        prepare(&db).unwrap();
        let task = tasks::add(&db, 1, "Filtrar a lista", "", None).unwrap();
        let path = dir.to_string_lossy().into_owned();
        let session = AiSessionRecord {
            id: "s1".into(), project_id: 1, agent: "claude".into(), model: "sonnet".into(), branch: "task/1".into(), base_branch: "main".into(), worktree_path: path.clone(),
            prompt: "Filtrar a lista".into(), permission_mode: "default".into(), task_id: Some(task), status: "running".into(), created_at: 1, updated_at: 1, arena_id: None,
        };
        insert_session(&db, &session).unwrap();
        work::change(&db, "s1", |w| {
            w.steps = Some(steps);
            w.advance = true;
        })
        .unwrap();
        card_starts(&db, "s1", 1).unwrap();
        let launch = Launch {
            images: None,
            claude: Tool { runner: Runner::Native, path: root.join("bin/claude").to_string_lossy().into() },
            runner: Runner::Native, dir: path.clone(), host: path, home: root.join("bin/home"), shared, from_issue: false, idle: Duration::from_secs(20), tests_limit: Duration::from_secs(20),
        };
        let lab = Lab { root, db: Arc::new(Mutex::new(db)), talks: WorkTalks::default(), launch, told: Default::default(), task };
        let code = work::code_of(&lab.repo(), &lab.launch.host).unwrap();
        create(&lab.db.lock().unwrap(), "s1", "pedido", &code).unwrap();
        lab
    }

    fn repo(&self) -> Repo {
        Repo::at(Runner::Native, self.launch.dir.clone())
    }

    fn start(&self, message: &str) -> Result<(), String> {
        let told = self.told.clone();
        let notify: Notify = Arc::new(move |t| told.lock().unwrap().push(t.status.clone()));
        self.talks.say(&self.db, self.launch.clone(), "s1", message.into(), notify, || Ok(()))
    }

    /// Manda, com a resposta combinada, e espera acabar.
    fn say(&self, message: &str, reply: &str) -> Talk {
        std::fs::write(self.root.join("bin/reply"), serde_json::to_string(reply).unwrap()).unwrap();
        self.start(message).unwrap();
        self.wait()
    }

    fn wait(&self) -> Talk {
        until("a resposta", || !self.talks.any());
        self.talk()
    }

    fn talk(&self) -> Talk {
        get(&self.db.lock().unwrap(), "s1").unwrap()
    }

    fn at(&self) -> (String, String) {
        let t = self.talk();
        (t.status, t.why)
    }

    fn column(&self) -> i64 {
        tasks::status_of(&self.db.lock().unwrap(), self.task).unwrap()
    }

    fn move_card(&self, to: i64) {
        tasks::move_to(&self.db.lock().unwrap(), self.task, to, None, 5).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        git(Path::new(&self.launch.dir), args)
    }

    fn commits(&self) -> usize {
        self.git(&["rev-list", "--count", "main..HEAD"]).parse().unwrap()
    }

    fn child_alive(&self, file: &str) -> bool {
        let pid = std::fs::read_to_string(self.root.join(file)).unwrap_or_default();
        assert!(!pid.trim().is_empty(), "ninguém abriu o filho");
        std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).is_ok_and(|s| !s.contains(") Z "))
    }

    fn child_started(&self, file: &str) {
        until("o filho abrir", || !std::fs::read_to_string(self.root.join(file)).unwrap_or_default().trim().is_empty());
    }
}

fn steps(command: &str, commit: bool) -> Steps {
    Steps { tests: !command.is_empty(), command: command.into(), commit, ..Default::default() }
}

fn is(at: (String, String), status: &str, why: &str) {
    assert_eq!((at.0.as_str(), at.1.as_str()), (status, why));
}

#[test]
fn so_o_bloco_inteiro_no_fim_vale() {
    let done = block("done", "Feito.");
    assert_eq!(read_block(&format!("{done}\n\n ")).unwrap().state, Said::Done);
    assert_eq!(read_block(&block("question", "Qual?")).unwrap().state, Said::Question);
    assert_eq!(read_block(&block("blocked", "Sem rede")).unwrap().state, Said::Blocked);
    // Citado no meio, o verdadeiro é o último.
    assert_eq!(read_block(&format!("Exemplo: {done}\n\n{}", block("question", "Qual?"))).unwrap().state, Said::Question);
    // O resumo pode falar do próprio bloco.
    let about = format!("ok\n{OPEN}\n{{\"state\":\"done\",\"summary\":\"Documentei {OPEN}\"}}\n{CLOSE}");
    assert_eq!(read_block(&about).unwrap().commit, "");
    for bad in [
        String::new(),
        "Terminei tudo.".into(),
        format!("{done}\nQuer que eu continue?"),
        done.replace(CLOSE, ""),
        done.replace(OPEN, ""),
        done.replace("done", "finished"),
        done.replace("\"summary\":\"Feito.\"", "\"summary\":\"  \""),
        done.replace('}', ""),
        format!("```\n{done}\n```"),
    ] {
        assert_eq!(read_block(&bad), None, "{bad}");
    }
    assert_eq!(shown(&done), "Pronto.");
    assert_eq!(shown(&format!("{OPEN}{{\"state\":\"done\",\"summary\":\"Só o bloco\"}}{CLOSE}")), "Só o bloco");
    for partial in ["Pronto.\n\n<ta", "Pronto.\n\n<task-status>", "Pronto.\n\n<task-status>\n{\"state\":\"do", done.as_str()] {
        assert_eq!(shown_live(partial), "Pronto.", "{partial}");
    }
    assert_eq!(shown_live("a < b"), "a < b");
}

#[test]
fn terminou_na_worktree_testa_faz_commit_e_leva_o_cartao() {
    let lab = Lab::new(false, steps("grep -q . mudou.txt", true));
    let t = lab.say("muda", &block("done", "Filtro criado."));
    is(lab.at(), "done", "");
    assert_eq!((t.summary.as_str(), t.pending.as_str(), t.cost), ("Filtro criado.", "", 0.25));
    assert_eq!((lab.commits(), lab.git(&["log", "-1", "--format=%s"]).as_str(), lab.git(&["status", "--porcelain"]).as_str()), (1, "feat: algo", ""));
    assert_eq!(lab.column(), tasks::REVIEW);
    assert_eq!(*lab.told.lock().unwrap(), ["running", "checking", "done"]);
    let check = work::load(&lab.db.lock().unwrap(), "s1").unwrap().tests.unwrap();
    assert!(check.ok && check.code == work::code_of(&lab.repo(), &lab.launch.host).unwrap());

    // Uma pergunta depois: nada mudou, os testes não rodam de novo. O cartão vai e volta.
    lab.told.lock().unwrap().clear();
    lab.say("por que assim?", &block("done", "Filtro criado."));
    assert_eq!((lab.told.lock().unwrap().join(","), lab.commits(), lab.column()), ("running,done".into(), 1, tasks::REVIEW));
}

#[test]
fn sem_o_bloco_pergunta_ou_impedido_nunca_e_terminou() {
    let lab = Lab::new(false, steps("true", true));
    for (reply, why) in [("Terminei tudo!".to_string(), "unclear"), (block("question", "Qual cor?"), "question"), (block("blocked", "Sem Docker"), "blocked"), (block("done", "x").replace(CLOSE, ""), "unclear")] {
        lab.say("muda", &reply);
        is(lab.at(), "waiting", why);
    }
    assert_eq!((lab.commits(), lab.column()), (0, tasks::DOING));
}

#[test]
fn testes_que_falham_nao_viram_commit() {
    let lab = Lab::new(false, steps("echo quebrou; exit 3", true));
    lab.say("muda", &block("done", "Feito."));
    is(lab.at(), "failed", "tests");
    assert_eq!((lab.commits(), lab.column()), (0, tasks::DOING));
    let check = work::load(&lab.db.lock().unwrap(), "s1").unwrap().tests.unwrap();
    assert!(!check.ok && check.output.contains("quebrou"));
    // Sem mudar nada, continua sem passar: não vira "terminou".
    lab.say("e agora?", &block("done", "Feito."));
    is(lab.at(), "failed", "tests");
}

#[test]
fn commit_recusado_por_um_hook_e_falha() {
    use std::os::unix::fs::PermissionsExt;
    let lab = Lab::new(false, steps("", true));
    let hooks = lab.root.join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::write(hooks.join("pre-commit"), "#!/bin/sh\necho lint falhou >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(hooks.join("pre-commit"), std::fs::Permissions::from_mode(0o755)).unwrap();
    lab.git(&["config", "core.hooksPath", &hooks.to_string_lossy()]);
    let t = lab.say("muda", &block("done", "Feito."));
    is(lab.at(), "failed", "commit");
    assert!(t.error.contains("lint falhou"), "{}", t.error);
    assert_eq!((lab.commits(), lab.column()), (0, tasks::DOING));
}

#[test]
fn na_pasta_do_projeto_o_commit_espera_a_pessoa() {
    let lab = Lab::new(true, steps("true", true));
    lab.say("muda", &block("done", "Feito."));
    is(lab.at(), "done", "confirm");
    assert_eq!((lab.commits(), lab.column()), (0, tasks::REVIEW));
    // Perguntar algo não faz o app esquecer do commit.
    lab.say("por quê?", &block("done", "Feito."));
    is(lab.at(), "done", "confirm");

    let (repo, host) = (lab.repo(), lab.launch.host.clone());
    let plan = work::commit_plan(&repo, &host).unwrap();
    assert_eq!(plan.files, ["mudou.txt"]);
    std::fs::write(Path::new(&host).join("mudou.txt"), "outra coisa").unwrap();
    assert!(work::commit_seen(&lab.db, "s1", &repo, &host, "task/1", "m", &plan.token).is_err());
    assert_eq!(lab.commits(), 0);
    let plan = work::commit_plan(&repo, &host).unwrap();
    work::commit_seen(&lab.db, "s1", &repo, &host, "task/1", "m", &plan.token).unwrap();
    is(lab.at(), "done", "");
    assert_eq!(lab.commits(), 1);
}

#[test]
fn o_que_os_testes_deixam_para_tras_nao_entra_sozinho() {
    let lab = Lab::new(false, steps("echo lixo > cobertura.txt", true));
    lab.say("muda", &block("done", "Feito."));
    is(lab.at(), "done", "confirm");
    assert_eq!(lab.commits(), 0);
}

#[test]
fn a_ia_que_mexe_no_git_e_percebida() {
    for message in ["commita", "troca"] {
        let lab = Lab::new(false, steps("touch testou", true));
        lab.say(message, &block("done", "Feito."));
        is(lab.at(), "waiting", "moved");
        assert!(!Path::new(&lab.launch.dir).join("testou").exists());
        assert_eq!(lab.column(), tasks::DOING);
    }
}

#[test]
fn a_mao_da_pessoa_vale_mais_no_cartao() {
    let lab = Lab::new(false, Steps::default());
    lab.move_card(0);
    lab.say("muda", &block("done", "Feito."));
    is(lab.at(), "done", "");
    assert_eq!(lab.column(), 0);
    // Pedir ajustes o traz de volta; responder a uma pergunta, não.
    lab.say("muda mais", &block("question", "Qual?"));
    assert_eq!(lab.column(), tasks::DOING);
    lab.move_card(0);
    lab.say("muda, azul", &block("done", "Feito."));
    assert_eq!(lab.column(), 0);

    let db = lab.db.lock().unwrap();
    // Um PR aberto ou mesclado segue a mesma regra.
    assert!(!card_goes(&db, "s1", tasks::DONE, 9).unwrap());
    card_starts(&db, "s1", 9).unwrap();
    assert!(card_goes(&db, "s1", tasks::REVIEW, 9).unwrap() && card_goes(&db, "s1", tasks::DONE, 9).unwrap());
    work::change(&db, "s1", |w| w.advance = false).unwrap();
    card_starts(&db, "s1", 9).unwrap();
    assert_eq!(tasks::status_of(&db, lab.task), Some(tasks::DONE));
}

#[test]
fn cancelar_queda_e_falha_nao_viram_terminou() {
    let lab = Lab::new(false, steps("true", true));
    lab.start("trava").unwrap();
    lab.child_started("bin/filho");
    assert!(lab.start("outra").is_err());
    lab.talks.cancel("s1");
    let t = lab.wait();
    is(lab.at(), "canceled", "");
    assert!(!lab.child_alive("bin/filho"));
    assert_eq!((t.pending.as_str(), again(&t, &lab.launch.home).unwrap().as_str()), ("trava", "Continue de onde parou."));

    let t = lab.say("cai", "");
    is(lab.at(), "failed", "");
    assert!(t.error.contains("sem rede"));
    assert_eq!((lab.commits(), lab.column()), (0, tasks::DOING));

    // O app morreu no meio: a próxima abertura acerta e nada é reenviado.
    let calls = std::fs::read_to_string(lab.root.join("bin/calls")).unwrap();
    for status in ["running", "checking"] {
        let db = lab.db.lock().unwrap();
        db.execute("UPDATE ai_session_talks SET status = ?1", [status]).unwrap();
        prepare(&db).unwrap();
        assert_eq!(get(&db, "s1").unwrap().status, "interrupted");
    }
    assert_eq!(std::fs::read_to_string(lab.root.join("bin/calls")).unwrap(), calls);
}

#[test]
fn parar_ou_fechar_no_meio_dos_testes_encerra_tudo() {
    for close in [false, true] {
        let lab = Lab::new(false, steps("sleep 60 & echo $! > ../filho; wait", true));
        std::fs::write(lab.root.join("bin/reply"), serde_json::to_string(&block("done", "Feito.")).unwrap()).unwrap();
        lab.start("muda").unwrap();
        lab.child_started("filho");
        assert_eq!(lab.talk().status, "checking");
        if close { lab.talks.shutdown() } else { lab.talks.cancel("s1") }
        let t = lab.wait();
        is(lab.at(), if close { "interrupted" } else { "canceled" }, "");
        assert!(!lab.child_alive("filho"));
        assert_eq!((lab.commits(), lab.column()), (0, tasks::DOING));
        // A resposta já tinha chegado: retomar pede para continuar.
        assert_eq!((t.pending.as_str(), again(&t, &lab.launch.home).unwrap().as_str()), ("", "Continue de onde parou."));
    }
}

#[test]
fn testes_sem_fim_sao_parados() {
    let mut lab = Lab::new(false, steps("sleep 60 & echo $! > ../filho; wait", true));
    lab.launch.tests_limit = Duration::from_secs(1);
    lab.say("muda", &block("done", "Feito."));
    is(lab.at(), "failed", "tests");
    assert!(!lab.child_alive("filho"));
}

#[test]
fn o_tempo_conta_so_enquanto_a_ia_trabalha() {
    let lab = Lab::new(false, Steps { timer: true, ..Default::default() });
    let running = || tasks::list(&lab.db.lock().unwrap()).unwrap().into_iter().find(|t| t.running_since.is_some()).map(|t| t.id);
    lab.start("trava").unwrap();
    assert_eq!(running(), Some(lab.task));
    lab.talks.cancel("s1");
    lab.wait();
    assert_eq!(running(), None);
    // A pessoa está contando outra tarefa: o app não toma o cronômetro dela.
    let other = {
        let db = lab.db.lock().unwrap();
        let other = tasks::add(&db, 1, "outra", "", None).unwrap();
        tasks::start_timer(&db, other, 1).unwrap();
        other
    };
    lab.say("muda", &block("done", "Feito."));
    assert_eq!(running(), Some(other));
}

#[test]
fn a_pasta_ocupada_recusa_e_solta_a_vez() {
    let lab = Lab::new(true, Steps::default());
    let told: Notify = Arc::new(|_| {});
    assert!(lab.talks.say(&lab.db, lab.launch.clone(), "s1", "oi".into(), told, || Err("ocupada".into())).is_err());
    assert!(!lab.talks.any() && !lab.root.join("bin/calls").exists());
    is(lab.at(), "canceled", "");
    lab.say("muda", &block("done", "Feito."));
    is(lab.at(), "done", "");
}

#[test]
fn nunca_tem_acesso_total_nem_envia_nada() {
    let after = |all: &[String], flag: &str| all.iter().position(|a| a == flag).map(|i| all[i + 1].clone());
    for domains in [vec![], vec!["registry.npmjs.org".to_string()]] {
        for resume in [true, false] {
            let all = args("sonnet", &domains, "id", resume, 0.0);
            assert!(!all.iter().any(|a| a.contains("dangerously") || a.contains("bypass")));
            assert_eq!((after(&all, "--permission-mode").as_deref(), after(&all, "--permission-prompts").as_deref(), after(&all, "--model").as_deref()), (Some("acceptEdits"), Some("none"), Some("sonnet")));
            let v: serde_json::Value = serde_json::from_str(&after(&all, "--settings").unwrap()).unwrap();
            assert_eq!((&v["sandbox"]["enabled"], &v["sandbox"]["allowUnsandboxedCommands"], &v["sandbox"]["failIfUnavailable"]), (&true.into(), &false.into(), &true.into()));
            assert_eq!(v["sandbox"]["network"]["allowedDomains"].as_array().map_or(0, Vec::len), domains.len());
        }
    }
    assert!(after(&args("", &[], "id", false, 0.0), "--model").is_none());
    // Sem teto a opção nem aparece; com ele, vale em toda resposta.
    assert!(after(&args("", &[], "id", true, 0.0), "--max-budget-usd").is_none());
    assert_eq!(after(&args("", &[], "id", true, 2.0), "--max-budget-usd").unwrap(), "2.0000");

    // Com um remoto à mão e todos os passos ligados, nada sai do computador.
    let lab = Lab::new(false, steps("true", true));
    let remote = lab.root.join("remoto.git");
    git(&lab.root, &["init", "-q", "--bare", &remote.to_string_lossy()]);
    lab.git(&["remote", "add", "origin", &remote.to_string_lossy()]);
    lab.say("muda", &block("done", "Feito."));
    assert_eq!((lab.commits(), git(&remote, &["for-each-ref"]).as_str()), (1, ""));
}

#[test]
fn so_libera_os_enderecos_do_que_o_projeto_usa() {
    let lab = Lab::new(false, Steps::default());
    assert!(registries(&lab.root).is_empty());
    std::fs::write(lab.root.join("package.json"), "{}").unwrap();
    assert_eq!(registries(&lab.root), ["registry.npmjs.org"]);
}

#[test]
fn apagar_o_trabalho_leva_a_conversa() {
    let lab = Lab::new(false, Steps::default());
    let db = lab.db.lock().unwrap();
    sessions::delete_session_db(&db, "s1").unwrap();
    assert!(find(&db, "s1").unwrap().is_none());
}

/// Com o Claude Code de verdade, a conta desta máquina e a proteção ligada. À mão:
/// `cargo test --lib work_talk::tests::com_a_ia -- --ignored --nocapture`
#[test]
#[ignore]
fn com_a_ia_de_verdade() {
    let real = |shared: bool, steps: Steps| {
        let mut lab = Lab::new(shared, steps);
        lab.launch.claude = crate::ai::find_tool("claude").unwrap();
        lab.launch.home = history::claude_home();
        lab.launch.idle = Duration::from_secs(120);
        let dir = PathBuf::from(&lab.launch.dir);
        std::fs::create_dir_all(dir.join("test")).unwrap();
        std::fs::write(dir.join("package.json"), r#"{"name":"tarefas","version":"1.0.0","type":"module","scripts":{"test":"node --test"}}"#).unwrap();
        std::fs::write(dir.join("tarefas.js"), "const tarefas = [];\nexport function criar(titulo) {\n  tarefas.push({ id: tarefas.length + 1, titulo, feita: false });\n  return tarefas.at(-1);\n}\nexport function concluir(id) {\n  const t = tarefas.find((t) => t.id === id);\n  t.feita = true;\n  return t;\n}\n").unwrap();
        std::fs::write(dir.join("test/tarefas.test.js"), "import test from 'node:test';\nimport assert from 'node:assert';\nimport { criar, concluir } from '../tarefas.js';\ntest('conclui', () => { const t = criar('a'); assert.equal(concluir(t.id).feita, true); });\n").unwrap();
        lab.git(&["add", "-A"]);
        lab.git(&["commit", "-qm", "feat: lista de tarefas"]);
        let code = work::code_of(&lab.repo(), &lab.launch.host).unwrap();
        lab.db.lock().unwrap().execute("UPDATE ai_session_talks SET code = ?1", [code]).unwrap();
        lab
    };
    let say = |lab: &Lab, message: &str| {
        lab.start(message).unwrap();
        let started = Instant::now();
        while lab.talks.any() {
            assert!(started.elapsed() < Duration::from_secs(300), "a IA demorou demais");
            std::thread::sleep(Duration::from_millis(200));
        }
        let t = lab.talk();
        eprintln!("\n== {message}\n{} {} | cartão {} | commits {} | US$ {:.2} | {}s\nresumo: {}\nerro: {}\ngit: {}", t.status, t.why, lab.column(), lab.commits(), t.cost, started.elapsed().as_secs(), t.summary, t.error, lab.git(&["log", "--format=%s", "main..HEAD"]));
        t
    };
    std::thread::scope(|s| {
        s.spawn(|| {
            let lab = real(false, steps("npm test", true));
            say(&lab, "Concluir uma tarefa que não existe derruba o programa\n\nconcluir(99) lança TypeError. Deve devolver null. Inclua um teste.");
            is(lab.at(), "done", "");
            assert_eq!((lab.commits(), lab.column(), lab.git(&["status", "--porcelain"]).as_str()), (2, tasks::REVIEW, ""));
            let first = lab.talk().summary;
            say(&lab, "Faça também criar() recusar título vazio, lançando um Error, com teste.");
            is(lab.at(), "done", "");
            assert_eq!((lab.commits(), lab.column()), (3, tasks::REVIEW));
            assert_ne!(first, lab.talk().summary);
        });
        s.spawn(|| {
            let lab = real(true, steps("npm test", true));
            say(&lab, "Melhorar a listagem");
            is(lab.at(), "waiting", "question");
            assert_eq!((lab.commits(), lab.column()), (1, tasks::DOING));
            say(&lab, "Só crie e exporte uma função listar() que devolve uma cópia do array, com um teste. Nada mais.");
            is(lab.at(), "done", "confirm");
            assert_eq!((lab.commits(), lab.column()), (1, tasks::REVIEW));
        });
    });
}
