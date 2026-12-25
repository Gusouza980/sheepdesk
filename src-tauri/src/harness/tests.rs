//! Com um Claude Code de mentira: ele grava o histórico como o de verdade e obedece ao texto recebido.

use super::docs::{self, State, Step};
use super::talk::{self, Launch, Notify, Talks};
use super::{history, kit};
use crate::ai::Tool;
use crate::runner::Runner;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) struct Temp(pub(super) PathBuf);

impl Temp {
    pub(super) fn new() -> Temp {
        let dir = std::env::temp_dir().join(format!("sheepdesk-harness-{}", crate::investigate::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir.canonicalize().unwrap())
    }
    pub(super) fn put(&self, rel: &str, text: &str) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    pub(super) fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.0.join(rel)).unwrap_or_default()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const CLAUDE: &str = r##"#!/bin/bash
base="$(cd "$(dirname "$0")" && pwd)"
printf '%s\n' "$@" > "$base/args"; echo "$*" | tr '\n' ' ' >> "$base/calls"; echo >> "$base/calls"
while [ $# -gt 0 ]; do case "$1" in --session-id) sid="$2"; new=1;; --resume) sid="$2";; esac; shift; done
msg="$(cat)"; file="$base/home/projects/-x/$sid.jsonl"
[ -z "$new" ] && [ ! -f "$file" ] && { echo "No conversation found" >&2; exit 1; }
case "$msg" in *surda*) sleep 60 & echo $! > "$base/filho"; wait;; esac
mkdir -p "$(dirname "$file")"
case "$msg" in
  /bc-harness*) echo '{"type":"user","message":{"content":"<command-message>x</command-message>\n<command-name>'"${msg%% *}"'</command-name>"}}' >> "$file";;
  *) echo '{"type":"user","message":{"content":"'"$msg"'"}}' >> "$file";;
esac
echo '{"type":"system","subtype":"init"}'
echo '{"type":"stream_event","parent_tool_use_id":null,"event":{"delta":{"type":"text_delta","text":"Pensando"}}}'
case "$msg" in
  *trava*) sleep 60 & echo $! > "$base/filho"; wait;;
  *cai*) echo "sem rede" >&2; exit 1;;
  *limite*) echo '{"type":"result","subtype":"success","is_error":true,"result":"Limite de uso atingido","total_cost_usd":0.1}'; exit 1;;
  *esquece*) sleep 60 & echo $! > "$base/filho";;
  *plan*) mkdir -p .spec/features/filtro; echo '# SPEC: Filtro' > .spec/features/filtro/SPEC.md
    echo '{"type":"assistant","parent_tool_use_id":"t1","message":{"content":[{"type":"tool_use","name":"Write","input":{"file_path":"'"$PWD"'/.spec/features/filtro/SPEC.md"}}]}}';;
esac
echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Pergunta 1?"}]}}' | tee -a "$file"
n=$(wc -l < "$base/calls")
echo '{"type":"result","subtype":"success","is_error":false,"result":"Pergunta 1?","total_cost_usd":0.'"$n"'}'
"##;

struct Lab {
    temp: Temp,
    db: Arc<Mutex<Connection>>,
    talks: Talks,
    launch: Launch,
    told: Arc<Mutex<Vec<String>>>,
}

impl Lab {
    fn new() -> Lab {
        use std::os::unix::fs::PermissionsExt;
        let temp = Temp::new();
        temp.put("bin/claude", CLAUDE);
        std::fs::set_permissions(temp.0.join("bin/claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(temp.0.join("loja $(touch x) 'a'")).unwrap();
        let db = Connection::open_in_memory().unwrap();
        talk::prepare(&db).unwrap();
        let launch = Launch {
            claude: Tool { runner: Runner::Native, path: temp.0.join("bin/claude").to_string_lossy().into() },
            plugin: temp.0.join("plugin"),
            dir: temp.0.join("loja $(touch x) 'a'").to_string_lossy().into(),
            home: temp.0.join("bin/home"),
            sandbox: false,
            idle: Duration::from_secs(20),
        };
        Lab { temp, db: Arc::new(Mutex::new(db)), talks: Talks::default(), launch, told: Default::default() }
    }
    fn create(&self, step: Step, message: &str) -> i64 {
        talk::create(&self.db.lock().unwrap(), 1, step, "", message).unwrap()
    }
    fn say(&self, id: i64, message: &str) -> Result<(), String> {
        let told = self.told.clone();
        let notify: Notify = Arc::new(move |t| told.lock().unwrap().push(t.status.clone()));
        self.talks.say(&self.db, self.launch.clone(), id, message.into(), notify)
    }
    fn get(&self, id: i64) -> talk::Talk {
        talk::get(&self.db.lock().unwrap(), id).unwrap()
    }
    fn wait(&self) {
        until("a conversa terminar", || !self.talks.any());
    }
    fn calls(&self) -> usize {
        self.temp.read("bin/calls").lines().count()
    }
    /// O processo que a IA abriu ainda existe?
    fn child_alive(&self) -> bool {
        let pid = self.temp.read("bin/filho");
        assert!(!pid.trim().is_empty(), "a IA falsa não abriu o filho");
        std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).is_ok_and(|s| !s.contains(") Z "))
    }
    fn child_started(&self) {
        until("a IA abrir o filho", || !self.temp.read("bin/filho").trim().is_empty());
    }
}

pub(super) fn until(what: &str, test: impl Fn() -> bool) {
    let started = Instant::now();
    while !test() {
        assert!(started.elapsed() < Duration::from_secs(30), "demorou demais: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_conversa_continua_na_mesma_sessao_e_acha_a_melhoria() {
    let lab = Lab::new();
    let id = lab.create(Step::Plan, "/bc-harness:plan .spec/requests/x.md");
    lab.say(id, "/bc-harness:plan .spec/requests/x.md").unwrap();
    lab.wait();
    let first = lab.get(id);
    assert_eq!((first.status.as_str(), first.pending.as_str(), first.feature.as_str(), first.cost), ("waiting", "", "filtro", 0.1));
    assert!(lab.temp.read("bin/args").contains(&format!("--session-id\n{}", first.session)));

    lab.say(id, "ok; $(touch invadiu) `touch invadiu`").unwrap();
    lab.wait();
    let second = lab.get(id);
    // O custo é o total da conversa: troca, não soma.
    assert_eq!((second.cost, second.session == first.session), (0.2, true));
    assert!(lab.temp.read("bin/args").contains(&format!("--resume\n{}", first.session)));
    assert!(!Path::new(&lab.launch.dir).join("invadiu").exists());
    let messages = history::read(&lab.launch.home, &first.session).unwrap();
    assert_eq!(messages.iter().map(|m| m.role).collect::<Vec<_>>(), ["start", "ai", "person", "ai"]);
    assert_eq!(*lab.told.lock().unwrap(), ["waiting", "waiting"]);
}

#[test]
fn chamada_travada_para_sozinha_e_continua_na_mesma_sessao() {
    let mut lab = Lab::new();
    lab.launch.idle = Duration::from_secs(2);
    let id = lab.create(Step::Stories, "trava");
    lab.say(id, "trava").unwrap();
    lab.wait();
    let t = lab.get(id);
    assert_eq!((t.status.as_str(), t.pending.as_str()), ("failed", "trava"));
    assert!(!t.error.is_empty() && !lab.child_alive());
    // A mensagem já tinha chegado: pede para continuar, sem repetir.
    let again = talk::again(&t, &lab.launch.home).unwrap();
    assert_eq!(again, "Continue de onde parou.");
    lab.say(id, &again).unwrap();
    lab.wait();
    assert_eq!((lab.get(id).status.as_str(), lab.get(id).session == t.session), ("waiting", true));
}

#[test]
fn se_travou_antes_de_ouvir_manda_a_mesma_mensagem() {
    let mut lab = Lab::new();
    lab.launch.idle = Duration::from_secs(2);
    let id = lab.create(Step::Stories, "surda");
    lab.say(id, "surda").unwrap();
    lab.wait();
    let t = lab.get(id);
    assert_eq!(t.status, "failed");
    assert_eq!(talk::again(&t, &lab.launch.home).unwrap(), "surda");
    assert!(!lab.child_alive());
}

#[test]
fn cancelar_para_a_ia_e_guarda_a_mensagem() {
    let lab = Lab::new();
    let id = lab.create(Step::Stories, "trava");
    lab.say(id, "trava").unwrap();
    lab.child_started();
    until("o texto ao vivo", || lab.talks.activity(id).is_some_and(|a| a.text == "Pensando"));
    lab.talks.cancel(id);
    lab.wait();
    let t = lab.get(id);
    assert_eq!((t.status.as_str(), t.pending.as_str(), lab.child_alive()), ("canceled", "trava", false));
}

#[test]
fn falha_no_meio_mostra_o_motivo() {
    let lab = Lab::new();
    let id = lab.create(Step::Stories, "cai");
    lab.say(id, "cai").unwrap();
    lab.wait();
    assert!(lab.get(id).error.contains("sem rede"));
    lab.say(id, "limite").unwrap();
    lab.wait();
    let t = lab.get(id);
    assert_eq!((t.status.as_str(), t.error.as_str(), t.pending.as_str()), ("failed", "Limite de uso atingido", "limite"));
}

#[test]
fn comando_esquecido_nao_sobra_depois_da_resposta() {
    let lab = Lab::new();
    let id = lab.create(Step::Stories, "esquece");
    lab.say(id, "esquece").unwrap();
    lab.wait();
    assert_eq!((lab.get(id).status.as_str(), lab.child_alive()), ("waiting", false));
}

#[test]
fn fechar_o_app_interrompe_sem_perder_a_conversa() {
    let lab = Lab::new();
    let id = lab.create(Step::Stories, "trava");
    lab.say(id, "trava").unwrap();
    lab.child_started();
    lab.talks.shutdown();
    let t = lab.get(id);
    assert_eq!((t.status.as_str(), t.pending.as_str(), lab.child_alive()), ("interrupted", "trava", false));

    // Numa queda não dá tempo de gravar: a próxima abertura acerta, sem reenviar nada.
    let db = lab.db.lock().unwrap();
    db.execute("UPDATE harness_talks SET status = 'running'", []).unwrap();
    talk::prepare(&db).unwrap();
    assert_eq!(talk::get(&db, id).unwrap().status, "interrupted");
    assert_eq!(lab.calls(), 1);
}

#[test]
fn dois_envios_seguidos_viram_um() {
    let lab = Lab::new();
    let (id, other) = (lab.create(Step::Stories, "trava"), lab.create(Step::Database, "x"));
    lab.say(id, "trava").unwrap();
    assert!(lab.say(id, "outra").is_err() && lab.say(other, "x").is_err());
    lab.child_started();
    assert!(talk::remove(&lab.db.lock().unwrap(), id).is_err());
    assert!(talk::set_terminal(&lab.db.lock().unwrap(), id, true).is_err());
    lab.talks.cancel(id);
    lab.wait();
    assert_eq!((lab.calls(), lab.get(id).pending.as_str()), (1, "trava"));
}

#[test]
fn aberta_no_terminal_o_app_nao_responde() {
    let lab = Lab::new();
    let id = lab.create(Step::Stories, "oi");
    talk::set_terminal(&lab.db.lock().unwrap(), id, true).unwrap();
    assert!(lab.say(id, "oi").is_err());
    talk::set_terminal(&lab.db.lock().unwrap(), id, false).unwrap();
    lab.say(id, "oi").unwrap();
    lab.wait();
    assert_eq!(lab.get(id).status, "waiting");
}

#[test]
fn a_conversa_nunca_tem_acesso_total() {
    let mut lab = Lab::new();
    for sandbox in [true, false] {
        lab.launch.sandbox = sandbox;
        for resume in [true, false] {
            let all = talk::args(&lab.launch, "s", resume);
            assert!(!all.iter().any(|a| a.contains("dangerously") || a.contains("bypass")));
            let after = |flag: &str| all.iter().position(|a| a == flag).map(|i| all[i + 1].clone());
            assert_eq!(after("--permission-mode").as_deref(), Some("acceptEdits"));
            assert_eq!(after("--permission-prompts").as_deref(), Some("none"));
            assert_eq!(after("--settings").is_some(), sandbox);
            if let Some(s) = after("--settings") {
                let v: serde_json::Value = serde_json::from_str(&s).unwrap();
                assert_eq!((&v["sandbox"]["enabled"], &v["sandbox"]["allowUnsandboxedCommands"]), (&true.into(), &false.into()));
            }
        }
    }
}

#[test]
fn id_da_sessao_e_texto_da_resposta() {
    let id = talk::uuid();
    assert_eq!(id.split('-').map(str::len).collect::<Vec<_>>(), [8, 4, 4, 4, 12]);
    assert!(id.split('-').nth(2).unwrap().starts_with('4'));
    assert_eq!(talk::as_answer(" /clear "), "Resposta: /clear");
    assert_eq!(super::quoted("a'b $x"), r"'a'\''b $x'");
}

// ---------------------------------------------------------------- documentos

const DESCRIPTION: &str = "# Loja — Project Description\n\n## Overview\n### Key Concepts\n- **Livro:** x\n## Tech Stack\n## Core Workflows\n### 1. Emprestar\n";

fn stories(description: &str) -> String {
    format!(
        "# Loja — User Stories\n\n<!-- inputs: project-description.md@sha256:{} -->\n**User Types:**\n### US-1.1: Emprestar\n**As a** x\n**Acceptance Criteria:**\n**Expected Result:** y\n## Appendix: User Story Status\n",
        &docs::hash(description.as_bytes())[..12]
    )
}

fn state(root: &Path, step: Step) -> State {
    docs::project_docs(root).into_iter().find(|d| d.step == step).unwrap().doc.state
}

#[test]
fn documento_so_aparece_pronto_no_formato_e_em_dia() {
    let t = Temp::new();
    assert_eq!(state(&t.0, Step::Description), State::Missing);
    t.put(".spec/init/project-description.md", "# Rascunho\n");
    assert_eq!(state(&t.0, Step::Description), State::Invalid);
    t.put(".spec/init/project-description.md", DESCRIPTION);
    t.put(".spec/init/user-stories.md", &stories(DESCRIPTION));
    assert_eq!((state(&t.0, Step::Description), state(&t.0, Step::Stories)), (State::Ready, State::Ready));
    // Mudou a descrição: as histórias ficaram para trás.
    t.put(".spec/init/project-description.md", &format!("{DESCRIPTION}\nmais\n"));
    assert_eq!(state(&t.0, Step::Stories), State::Stale);
    // Sem carimbo não dá para saber.
    t.put(".spec/init/user-stories.md", &stories(DESCRIPTION).replace("inputs", "outra"));
    assert_eq!(state(&t.0, Step::Stories), State::Invalid);
    // Uma história sem critério.
    t.put(".spec/init/user-stories.md", &stories(DESCRIPTION).replace("**Acceptance Criteria:**", ""));
    assert_eq!(state(&t.0, Step::Stories), State::Invalid);
}

#[test]
fn melhoria_confere_as_tarefas_com_o_plano() {
    let t = Temp::new();
    t.put(".spec/features/filtro/SPEC.md", "# SPEC: Filtro por data\n## RIGID\n## TO BE\n");
    t.put(".spec/features/filtro/PLAN.md", "# Implementation Plan: x\n## TO BE\n## Tasks\n### T1 — a\n### T2 — b\n");
    t.put(".spec/features/filtro/PHASES.md", "# x\n## Phase 1: Base\n- [x] a\n- [ ] b\n");
    let states = |t: &Temp| docs::features(&t.0)[0].docs.iter().map(|d| d.state).collect::<Vec<_>>();
    assert_eq!(states(&t), [State::Ready; 3]);
    assert_eq!(docs::features(&t.0)[0].title, "Filtro por data");
    t.put(".spec/features/filtro/PHASES.md", "# x\n## Phase 1: Base\n- [ ] a\n");
    assert_eq!(states(&t)[2], State::Invalid);
    t.put(".spec/features/filtro/PHASES.md", "# x\n## Phase 1: Base\n- [ ] a\n- [ ] b\n## Notas\n");
    assert_eq!(states(&t)[2], State::Invalid);
    std::fs::remove_file(t.0.join(".spec/features/filtro/PHASES.md")).unwrap();
    assert_eq!(states(&t)[2], State::Missing);
}

#[test]
fn ler_e_salvar_nao_saem_da_pasta_dos_planos() {
    let (t, out) = (Temp::new(), Temp::new());
    t.put("README.md", "x");
    t.put(".spec/init/a.md", "um");
    t.put(".spec/init/a.sh", "x");
    out.put("segredo.md", "x");
    std::os::unix::fs::symlink(out.0.join("segredo.md"), t.0.join(".spec/init/link.md")).unwrap();
    std::os::unix::fs::symlink(&out.0, t.0.join(".spec/fora")).unwrap();
    let absolute = out.0.join("segredo.md").to_string_lossy().into_owned();
    for rel in ["README.md", ".spec/../README.md", ".spec/init/a.sh", ".spec/init/link.md", ".spec/fora/segredo.md", absolute.as_str(), ""] {
        assert!(docs::read(&t.0, rel).is_err(), "{rel}");
        assert!(docs::save(&t.0, rel, "y", &docs::hash(b"x")).is_err(), "{rel}");
    }
    let opened = docs::read(&t.0, ".spec/init/a.md").unwrap();
    let saved = docs::save(&t.0, ".spec/init/a.md", "dois", &opened.hash).unwrap();
    assert_eq!(saved.text, "dois");
    // Quem abriu antes não apaga a mudança de outra pessoa (ou da IA).
    assert!(docs::save(&t.0, ".spec/init/a.md", "três", &opened.hash).is_err());
    assert_eq!(t.read(".spec/init/a.md"), "dois");
    assert_eq!(std::fs::read_dir(t.0.join(".spec/init")).unwrap().count(), 3);
}

#[test]
fn o_pedido_vira_arquivo_com_nome_seguro() {
    let t = Temp::new();
    assert_eq!(docs::write_request(&t.0, "Edição; $(rm -rf ~) ../../x\nlinha 2").unwrap(), ".spec/requests/edicao-rm-rf-x.md");
    assert_eq!(docs::write_request(&t.0, "Edição; $(rm -rf ~) ../../x").unwrap(), ".spec/requests/edicao-rm-rf-x-2.md");
    assert_eq!(docs::write_request(&t.0, "日本").unwrap(), ".spec/requests/request.md");
    assert_eq!(t.read(".spec/requests/edicao-rm-rf-x.md"), "Edição; $(rm -rf ~) ../../x\nlinha 2\n");
    let (b, out) = (Temp::new(), Temp::new());
    std::os::unix::fs::symlink(&out.0, b.0.join(".spec")).unwrap();
    assert!(docs::write_request(&b.0, "x").is_err());
}

#[test]
fn historico_mostra_so_a_conversa() {
    let raw = [
        r#"{"type":"user","message":{"content":"<command-name>/bc-harness:init:user-stories</command-name>\n<command-args>foco no app</command-args>"}}"#,
        r#"{"type":"user","isMeta":true,"message":{"content":[{"type":"text","text":"instruções enormes"}]}}"#,
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Vou ler."},{"type":"tool_use","id":"b","name":"Bash","input":{}}]}}"#,
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"b","content":"saída"}]}}"#,
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Qual o prazo?"}]}}"#,
        r#"{"type":"user","message":{"content":"14 dias"}}"#,
        r#"{"type":"user","message":{"content":"<command-name>/exit</command-name>"}}"#,
        r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"No response requested."}]}}"#,
        r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"q","name":"AskUserQuestion","input":{"questions":[{"question":"Tem multa?"}]}}]}}"#,
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"q","content":"Não"}]}}"#,
        r#"{"type":"user","message":{"con"#,
    ]
    .join("\n");
    let got: Vec<(&str, String)> = history::parse(&raw).into_iter().map(|m| (m.role, m.text)).collect();
    let want = [("start", "foco no app"), ("ai", "Vou ler.\n\nQual o prazo?"), ("person", "14 dias"), ("ai", "Tem multa?"), ("person", "Não")];
    assert_eq!(got, want.map(|(r, t)| (r, t.to_string())));
}

// ---------------------------------------------------------------- a cópia do plugin

#[test]
fn copia_diferente_da_testada_nao_e_usada() {
    let t = Temp::new();
    t.put("repo/commands/plan.md", "plano");
    let git = |args: &[&str]| Runner::Native.run(Some(&t.0.join("repo").to_string_lossy()), "git", args).unwrap();
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["-c", "user.name=a", "-c", "user.email=a@a", "-c", "commit.gpgsign=false", "commit", "-qm", "x"]);
    let commit = git(&["rev-parse", "HEAD"]);
    let (source, dest) = (t.0.join("repo").to_string_lossy().into_owned(), t.0.join("dados/harness/abc"));
    // O que veio não é o esperado: nada fica no lugar nem sobra pela metade.
    assert!(kit::fetch(&source, commit.trim(), "outro", &dest).is_err());
    assert_eq!((kit::state(&dest, "outro"), std::fs::read_dir(dest.parent().unwrap()).unwrap().count()), (kit::Copy::Missing, 0));

    t.put("igual/commands/plan.md", "plano");
    let expected = kit::digest(&t.0.join("igual")).unwrap();
    kit::fetch(&source, commit.trim(), &expected, &dest).unwrap();
    assert_eq!(kit::state(&dest, &expected), kit::Copy::Ready);
    t.put("dados/harness/abc/commands/plan.md", "plano trocado");
    assert_eq!(kit::state(&dest, &expected), kit::Copy::Changed);
    kit::fetch(&source, commit.trim(), &expected, &dest).unwrap();
    t.put("dados/harness/abc/commands/extra.md", "a mais");
    assert_eq!(kit::state(&dest, &expected), kit::Copy::Changed);

    assert!(kit::verified(&t.0).is_err());
    let real = kit::dir(&t.0);
    std::fs::create_dir_all(&real).unwrap();
    assert!(kit::verified(&t.0).is_err());
}
