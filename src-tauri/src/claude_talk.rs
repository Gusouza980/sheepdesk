//! O motor das conversas dentro do app: uma chamada do Claude Code por mensagem, sempre na mesma sessão.
//! Quem usa decide as opções, o que guardar e o que a resposta significa.

use crate::ai::Tool;
use crate::quota::Quota;
use crate::runner::Runner;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::hash::Hash;
use std::io::{BufRead, Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Sem nenhum sinal por este tempo, a chamada é considerada travada. O texto chega aos poucos, então
/// uma resposta longa não cai aqui.
pub const IDLE: Duration = Duration::from_secs(10 * 60);
/// Depois da resposta, quanto esperar o processo sair sozinho.
const LEAVE: Duration = Duration::from_secs(10);

/// Só estas ficam de fora: publicam ou agendam coisas, e planejar não precisa disso.
pub const NO_TOOLS: &str = "Artifact,ArtifactComments,ArtifactData,CronCreate,CronDelete";
/// O app pode ter sido aberto de dentro de uma sessão do Claude Code.
pub const INHERITED: &str = "unset CLAUDECODE CLAUDE_CODE_ENTRYPOINT CLAUDE_CODE_SSE_PORT CLAUDE_CODE_SESSION_ID CLAUDE_CODE_CHILD_SESSION CLAUDE_CODE_MESSAGING_TOKEN CLAUDE_CODE_MESSAGING_SOCKET; ";
pub const SANDBOX: &str = r#"{"sandbox":{"enabled":true,"autoAllowBashIfSandboxed":true,"allowUnsandboxedCommands":false,"failIfUnavailable":true}}"#;

pub fn uuid() -> String {
    let mut h = crate::investigate::random_hex(16);
    h.replace_range(12..13, "4");
    h.replace_range(16..17, "a");
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// O Claude Code trata uma mensagem que começa com "/" como comando dele.
pub fn as_answer(text: &str) -> String {
    let text = text.trim();
    if text.starts_with('/') { tr!("Resposta: {text}", "Answer: {text}") } else { text.into() }
}

/// O que uma chamada precisa: quem, onde e com que opções.
pub struct Call<'a> {
    pub claude: &'a Tool,
    pub dir: &'a str,
    pub args: Vec<String>,
    pub idle: Duration,
    /// Quanto a resposta inteira pode demorar.
    pub limit: Option<Duration>,
    /// O pedido traz texto de outras pessoas: o que vier depois de um `@` não vira anexo.
    pub no_mentions: bool,
}

/// Um comando em grupo próprio, que morre com o app: parar precisa levar junto o que ele abriu.
pub fn grouped(tool: &Runner, dir: &str, script: &str, args: &[String]) -> Command {
    let mut all = vec!["-lc", script];
    all.extend(args.iter().map(String::as_str));
    let mut command = tool.build(Some(dir), "bash", &all);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    crate::ssh::die_with_app(&mut command);
    command
}

fn command(call: &Call) -> Command {
    let quiet = if call.no_mentions { format!("export {}; ", crate::ai::NO_MENTIONS.map(|n| format!("{n}=1")).join(" ")) } else { String::new() };
    let script = format!("{}{INHERITED}{quiet}exec \"$0\" \"$@\"", crate::ai::prelude());
    let mut args = vec![call.claude.path.clone()];
    args.extend(call.args.iter().cloned());
    grouped(&call.claude.runner, call.dir, &script, &args)
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Activity {
    /// O texto que está chegando.
    pub text: String,
    /// A ferramenta em uso e o arquivo, quando há.
    pub tool: String,
    pub target: String,
    pub started_at: i64,
}

#[derive(Default)]
pub struct Live {
    pub project: i64,
    cancel: AtomicBool,
    closing: AtomicBool,
    pub activity: Mutex<Activity>,
    /// A última cota informada nesta resposta.
    pub quota: Mutex<Option<Quota>>,
}

impl Live {
    pub fn new(project: i64) -> Arc<Live> {
        Arc::new(Live { project, activity: Mutex::new(Activity { started_at: crate::now(), ..Default::default() }), ..Default::default() })
    }

    /// Como a resposta termina se alguém pediu para parar: a pessoa, ou o app fechando.
    pub fn stopped(&self) -> Option<&'static str> {
        if self.closing.load(Ordering::SeqCst) {
            Some("interrupted")
        } else {
            self.cancel.load(Ordering::SeqCst).then_some("canceled")
        }
    }
}

pub struct End {
    /// waiting (respondeu), failed, canceled ou interrupted.
    pub status: &'static str,
    pub error: String,
    pub cost: Option<f64>,
    /// A última mensagem da IA.
    pub text: String,
    /// Por que falhou, quando o Claude Code diz: `budget` (o teto da chamada), `time` (o tempo dela), `quota`, `login` ou `service`.
    pub fault: &'static str,
}

/// O fim da resposta.
#[derive(Debug, PartialEq)]
struct Reply {
    ok: bool,
    text: String,
    cost: Option<f64>,
    fault: &'static str,
}

/// O motivo da falha, pelo que o Claude Code declara; o texto só desempata. Nunca olha o que a IA escreveu:
/// aqui só chega uma chamada que deu errado.
fn fault(e: &Value, text: &str) -> &'static str {
    if e["terminal_reason"] == "budget_exhausted" || e["subtype"] == "error_max_budget_usd" {
        return "budget";
    }
    let text = text.to_lowercase();
    let says = |all: &[&str]| all.iter().any(|t| text.contains(t));
    match e["api_error_status"].as_i64() {
        Some(401 | 403) => return "login",
        Some(429) => return "quota",
        Some(_) => return "service",
        None => {}
    }
    if e["terminal_reason"] != "api_error" && !text.starts_with("api error") {
        return "";
    }
    if says(&["not logged in", "/login", "invalid api key"]) {
        "login"
    } else if says(&["usage limit", "hit your limit", "limit reached", "credit balance"]) {
        "quota"
    } else {
        "service"
    }
}

/// Uma linha do stream-json. Devolve o fim da resposta, quando é ele.
fn follow(line: &str, root: &str, activity: &Mutex<Activity>, touched: &mut dyn FnMut(&str, &str)) -> Option<Reply> {
    let e: Value = serde_json::from_str(line).ok()?;
    let own = e["parent_tool_use_id"].is_null();
    match e["type"].as_str()? {
        "stream_event" if own => {
            if let Some(text) = e["event"]["delta"]["text"].as_str() {
                let mut a = activity.lock().unwrap();
                a.tool.clear();
                a.text.push_str(text);
            }
        }
        "assistant" => {
            let mut a = activity.lock().unwrap();
            if own {
                // A mensagem completa já está no histórico.
                a.text.clear();
            }
            for b in e["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool_use") {
                let input = &b["input"];
                let raw = input["file_path"].as_str().or_else(|| input["description"].as_str()).unwrap_or("");
                let rel = raw.strip_prefix(root).map(|r| r.trim_start_matches('/')).unwrap_or(raw);
                a.tool = b["name"].as_str().unwrap_or("").into();
                a.target = crate::ssh::cut(rel, 160);
                touched(&a.tool, rel);
            }
        }
        "result" => {
            let ok = e["is_error"] != true && e["subtype"] == "success";
            let mut text = e["result"].as_str().unwrap_or("").to_string();
            if text.trim().is_empty() && !ok {
                text = e["errors"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
            }
            return Some(Reply { ok, fault: if ok { "" } else { fault(&e, &text) }, text, cost: e["total_cost_usd"].as_f64() });
        }
        _ => {}
    }
    None
}

/// Manda uma mensagem e espera a resposta. `touched`: a ferramenta e o arquivo, relativo à pasta.
pub fn exchange(call: &Call, message: &str, live: &Live, touched: &mut dyn FnMut(&str, &str)) -> End {
    let fail = |error: String, cost| End { status: "failed", error, cost, text: String::new(), fault: "" };
    let mut child = match command(call).spawn() {
        Ok(child) => child,
        Err(e) => return fail(tr!("Não consegui abrir o Claude Code: {e}", "Could not open Claude Code: {e}"), None),
    };
    let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        crate::ai::kill(&mut child);
        return fail(ts!("Não consegui falar com o Claude Code.", "Could not talk to Claude Code.").into(), None);
    };
    let text = message.to_string();
    std::thread::spawn(move || {
        let _ = stdin.write_all(text.as_bytes());
    });
    let errors = Arc::new(Mutex::new(String::new()));
    let kept = errors.clone();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stderr.take(64 * 1024)).lines().map_while(Result::ok) {
            let mut all = kept.lock().unwrap();
            all.push_str(&line);
            all.push('\n');
        }
    });
    let (send, lines) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(stdout);
        let mut bytes = Vec::new();
        while reader.read_until(b'\n', &mut bytes).is_ok_and(|n| n > 0) {
            if send.send(String::from_utf8_lossy(&bytes).into_owned()).is_err() {
                break;
            }
            bytes.clear();
        }
    });

    let started = Instant::now();
    let mut heard = started;
    let mut done = None;
    let mut stop = None;
    let mut no_quota = false;
    loop {
        if let Some(status) = live.stopped() {
            stop = Some(End { status, error: String::new(), cost: None, text: String::new(), fault: "" });
            break;
        }
        if done.is_some() && heard.elapsed() > LEAVE {
            break;
        }
        if done.is_none() && heard.elapsed() > call.idle {
            stop = Some(fail(tr!("O Claude Code ficou {} minutos sem dar sinal e foi parado.", "Claude Code gave no sign for {} minutes and was stopped.", (call.idle.as_secs() / 60).max(1)), None));
            break;
        }
        if done.is_none() && call.limit.is_some_and(|l| started.elapsed() > l) {
            stop = Some(End { fault: "time", ..fail(String::new(), None) });
            break;
        }
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                if let Some(quota) = Quota::read(&line, crate::now()) {
                    no_quota |= quota.refused;
                    *live.quota.lock().unwrap() = Some(quota);
                }
                if let Some(end) = follow(&line, call.dir, &live.activity, touched) {
                    done = Some(end);
                }
                heard = Instant::now();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    // Sempre pelo grupo: um comando que a IA deixou aberto não pode sobrar.
    crate::ai::kill(&mut child);
    if let Some(Reply { ok: true, text, cost, .. }) = done {
        return End { status: "waiting", error: String::new(), cost, text, fault: "" };
    }
    if let Some(end) = stop {
        return end;
    }
    let (text, cost, fault) = done.map(|r| (r.text, r.cost, r.fault)).unwrap_or_default();
    let fault = if no_quota && fault != "budget" { "quota" } else { fault };
    let detail = if text.trim().is_empty() { errors.lock().unwrap().clone() } else { text };
    let detail = crate::ssh::cut(&crate::remote::redact(detail.trim()), 600);
    let end = fail(if detail.is_empty() { ts!("O Claude Code parou sem responder.", "Claude Code stopped without answering.").into() } else { detail }, cost);
    End { fault, ..end }
}

/// As conversas em andamento.
pub struct Lives<K>(Arc<Mutex<HashMap<K, Arc<Live>>>>);

impl<K> Default for Lives<K> {
    fn default() -> Self {
        Lives(Default::default())
    }
}

impl<K> Clone for Lives<K> {
    fn clone(&self) -> Self {
        Lives(self.0.clone())
    }
}

impl<K: Hash + Eq + Clone> Lives<K> {
    pub fn lock(&self) -> MutexGuard<'_, HashMap<K, Arc<Live>>> {
        self.0.lock().unwrap()
    }

    pub fn any(&self) -> bool {
        !self.lock().is_empty()
    }

    pub fn busy(&self, project: i64) -> bool {
        self.lock().values().any(|l| l.project == project)
    }

    pub fn activity<Q: Hash + Eq + ?Sized>(&self, id: &Q) -> Option<Activity>
    where
        K: std::borrow::Borrow<Q>,
    {
        self.lock().get(id).map(|l| l.activity.lock().unwrap().clone())
    }

    pub fn cancel<Q: Hash + Eq + ?Sized>(&self, id: &Q)
    where
        K: std::borrow::Borrow<Q>,
    {
        if let Some(live) = self.lock().get(id) {
            live.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn cancel_project(&self, project: i64) {
        for live in self.lock().values().filter(|l| l.project == project) {
            live.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// O app está saindo: espera as conversas pararem, para não deixar a IA rodando sozinha.
    pub fn shutdown(&self) {
        for live in self.lock().values() {
            live.closing.store(true, Ordering::SeqCst);
        }
        let started = Instant::now();
        while self.any() && started.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(line: &str) -> Reply {
        follow(line, "/x", &Default::default(), &mut |_, _| {}).unwrap()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn passar_do_tempo_para_a_chamada_mesmo_dando_sinal() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("sheepdesk-tempo-{}", crate::investigate::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("claude");
        std::fs::write(&path, "#!/bin/bash\necho $$ > \"$(dirname \"$0\")/pid\"\nwhile true; do echo '{}'; sleep 0.05; done\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let claude = Tool { runner: Runner::Native, path: path.to_string_lossy().into() };
        let call = Call { claude: &claude, dir: dir.to_str().unwrap(), args: Vec::new(), idle: Duration::from_secs(30), limit: Some(Duration::from_secs(2)), no_mentions: false };
        let started = Instant::now();
        let end = exchange(&call, "oi", &Live::new(1), &mut |_, _| {});
        assert_eq!((end.status, end.fault, end.error.as_str(), end.cost), ("failed", "time", "", None));
        assert!(started.elapsed() < Duration::from_secs(15));
        let pid = std::fs::read_to_string(dir.join("pid")).unwrap();
        assert!(!std::path::Path::new("/proc").join(pid.trim()).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// As linhas são as que o Claude Code devolveu na prova (docs/plano-fila-de-tarefas.md).
    #[test]
    fn o_motivo_da_falha_vem_do_claude_code() {
        let budget = end(r#"{"type":"result","subtype":"error_max_budget_usd","is_error":true,"total_cost_usd":0.0668,"errors":["Reached maximum budget ($0.06)"],"terminal_reason":"budget_exhausted"}"#);
        assert_eq!((budget.fault, budget.text.as_str(), budget.cost), ("budget", "Reached maximum budget ($0.06)", Some(0.0668)));
        for (rest, fault) in [
            (r#""result":"Not logged in · Please run /login","api_error_status":null,"terminal_reason":"api_error""#, "login"),
            (r#""result":"Invalid API key · Fix external API key","api_error_status":401,"terminal_reason":"api_error""#, "login"),
            (r#""result":"API Error: Connection refused (ECONNREFUSED)","api_error_status":null,"terminal_reason":"api_error""#, "service"),
            (r#""result":"API Error: Overloaded","api_error_status":529,"terminal_reason":"api_error""#, "service"),
            (r#""result":"You've hit your limit","api_error_status":429,"terminal_reason":"api_error""#, "quota"),
            (r#""result":"Falhou ao falar do usage limit","terminal_reason":"other""#, ""),
        ] {
            assert_eq!(end(&format!(r#"{{"type":"result","subtype":"success","is_error":true,{rest}}}"#)).fault, fault, "{rest}");
        }
        // Quando deu certo, o que a IA escreveu nunca vira falha.
        assert_eq!(end(r#"{"type":"result","subtype":"success","is_error":false,"result":"API Error: usage limit, /login"}"#).fault, "");
    }
}
