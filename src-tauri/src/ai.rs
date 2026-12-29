//! Os modelos de IA: por API, com a chave do usuário, ou pela ferramenta de linha de
//! comando oficial, já conectada com o login dele. Em nenhum caso o modelo recebe
//! ferramentas: ele só lê o texto enviado e responde.

use crate::http;
use crate::runner::Runner;
use crate::secrets::Secrets;
use serde::Serialize;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

pub const CANCELLED: crate::i18n::Msg = msg!("Cancelado.", "Canceled.");

/// Contagem de tokens retornada por uma chamada de API.
#[derive(Debug, Default, Clone, Copy, Serialize, PartialEq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Cli,
    Anthropic,
    OpenAi,
}

pub struct Provider {
    pub id: &'static str,
    pub name: crate::i18n::Msg,
    pub kind: Kind,
    /// Comando (nas ferramentas) ou endereço (nas APIs).
    pub target: &'static str,
}

/// Nome próprio: igual nos dois idiomas.
const fn same(name: &'static str) -> crate::i18n::Msg {
    msg!(name, name)
}

pub const PROVIDERS: [Provider; 7] = [
    Provider { id: "claude-cli", name: same("Claude Code (login)"), kind: Kind::Cli, target: "claude" },
    Provider { id: "cursor-cli", name: same("Cursor (login, experimental)"), kind: Kind::Cli, target: "cursor-agent" },
    Provider { id: "codex-cli", name: same("OpenAI Codex (login)"), kind: Kind::Cli, target: "codex" },
    Provider { id: "anthropic", name: msg!("Claude (chave de API)", "Claude (API key)"), kind: Kind::Anthropic, target: "https://api.anthropic.com" },
    Provider { id: "openai", name: msg!("OpenAI (chave de API)", "OpenAI (API key)"), kind: Kind::OpenAi, target: "https://api.openai.com/v1" },
    Provider {
        id: "gemini",
        name: msg!("Google Gemini (chave de API)", "Google Gemini (API key)"),
        kind: Kind::OpenAi,
        target: "https://generativelanguage.googleapis.com/v1beta/openai",
    },
    Provider { id: "compatible", name: msg!("Compatível com OpenAI", "OpenAI-compatible"), kind: Kind::OpenAi, target: "" },
];

pub fn provider(id: &str) -> Result<&'static Provider, String> {
    PROVIDERS.iter().find(|p| p.id == id).ok_or_else(|| ts!("Provedor de IA desconhecido", "Unknown AI provider").to_string())
}

/// O que é preciso para falar com os provedores.
#[derive(Clone)]
pub struct Context {
    pub secrets: Secrets,
    /// Endereço do provedor "compatível".
    pub compatible_url: String,
    /// Pasta vazia onde as ferramentas do Windows rodam.
    pub sandbox: PathBuf,
}

impl Context {
    fn base(&self, p: &Provider) -> Result<String, String> {
        let url = match p.id {
            "anthropic" => http::base("SHEEPDESK_ANTHROPIC_API", p.target),
            "openai" => http::base("SHEEPDESK_OPENAI_API", p.target),
            "compatible" => self.compatible_url.clone(),
            _ => p.target.to_string(),
        };
        let url = url.trim().trim_end_matches('/').to_string();
        if url.starts_with("http://") || url.starts_with("https://") {
            Ok(url)
        } else {
            Err(ts!("Informe o endereço da API (https://...) em Configurações", "Enter the API address (https://...) in Settings").into())
        }
    }

    fn key(&self, p: &Provider) -> Result<Option<String>, String> {
        match self.secrets.get(p.id) {
            Some(key) => Ok(Some(key)),
            // Servidores locais (Ollama, LM Studio) não pedem chave.
            None if p.id == "compatible" => Ok(None),
            None => Err(tr!("Falta a chave de API de {}. Cadastre em Configurações.", "The {} API key is missing. Add it in Settings.", p.name)),
        }
    }
}

// ---------------------------------------------------------------- ferramentas (CLI)

/// Um shell de login não carrega tudo o que o terminal carrega: completa o PATH.
pub(crate) const PRELUDE: &str = r#"export PATH="$HOME/.local/bin:$HOME/.npm-global/bin:$PATH"; [ -s "$HOME/.nvm/nvm.sh" ] && . "$HOME/.nvm/nvm.sh" >/dev/null 2>&1; "#;

pub fn prelude() -> String {
    // Em depuração, uma pasta com ferramentas de mentira pode ser posta na frente.
    match std::env::var("SHEEPDESK_CLI_DIR") {
        Ok(dir) if cfg!(debug_assertions) => format!("{PRELUDE}export PATH=\"{dir}:$PATH\"; "),
        _ => PRELUDE.to_string(),
    }
}

#[derive(Clone, Debug)]
pub struct Tool {
    pub runner: Runner,
    pub path: String,
}

impl Tool {
    pub fn place(&self) -> String {
        match &self.runner {
            Runner::Native => if cfg!(windows) { "Windows" } else { "Linux" }.to_string(),
            Runner::Wsl(d) => format!("WSL ({d})"),
        }
    }
}

fn find_on_windows(name: &str) -> Option<String> {
    let var = |n: &str| std::env::var_os(n).map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = Vec::new();
    if cfg!(debug_assertions) {
        dirs.extend(var("SHEEPDESK_CLI_WINDIR"));
    }
    dirs.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
    dirs.extend(var("USERPROFILE").map(|p| p.join(".local").join("bin")));
    dirs.extend(var("APPDATA").map(|p| p.join("npm")));
    dirs.extend(var("LOCALAPPDATA").map(|p| p.join("cursor-agent")));
    dirs.iter()
        .flat_map(|d| ["exe", "cmd"].map(|ext| d.join(format!("{name}.{ext}"))))
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
}

fn find_in_shell(runner: &Runner, name: &str) -> Option<String> {
    let script = format!("{}command -v {name}", prelude());
    let out = runner.run(None, "bash", &["-lc", &script]).ok()?;
    let path = out.lines().last()?.trim().to_string();
    // No WSL, programas do Windows aparecem em /mnt: esses já foram procurados.
    (path.starts_with('/') && !(matches!(runner, Runner::Wsl(_)) && path.starts_with("/mnt/"))).then_some(path)
}

/// Procura a ferramenta no Windows e depois no WSL (no Linux, direto no sistema).
pub fn find_tool(name: &str) -> Option<Tool> {
    if cfg!(windows) {
        if let Some(path) = find_on_windows(name) {
            return Some(Tool { runner: Runner::Native, path });
        }
        let runner = Runner::Wsl(crate::runner::default_distro().ok()?);
        find_in_shell(&runner, name).map(|path| Tool { runner, path })
    } else {
        find_in_shell(&Runner::Native, name).map(|path| Tool { runner: Runner::Native, path })
    }
}

/// O texto do PR é de terceiros: o Claude Code não pode anexar os arquivos citados com `@`.
pub(crate) const NO_MENTIONS: [&str; 2] = ["CLAUDE_CODE_DISABLE_ATTACHMENTS", "CLAUDE_CODE_DISABLE_FILE_MENTIONS"];

/// Segunda barreira (versões antigas e outras ferramentas): um espaço invisível depois
/// de cada `@` faz o que vem a seguir não existir como caminho.
fn defuse(prompt: &str) -> String {
    prompt.replace('@', "@\u{200b}")
}

fn tool_command(tool: &Tool, args: &[&str], sandbox: &Path) -> std::process::Command {
    if cfg!(windows) && tool.runner == Runner::Native {
        let dir = sandbox.to_string_lossy().into_owned();
        let mut command = tool.runner.build(Some(&dir), &tool.path, args);
        command.envs(NO_MENTIONS.map(|name| (name, "1")));
        return command;
    }
    // Pasta temporária vazia: nada de arquivos ou instruções de projeto por perto.
    let script = format!(
        "{}export {}; d=$(mktemp -d) && cd \"$d\" || exit 1; trap 'cd /; rm -rf \"$d\"' EXIT; \"$0\" \"$@\"",
        prelude(),
        NO_MENTIONS.map(|name| format!("{name}=1")).join(" ")
    );
    let mut all = vec!["-lc", script.as_str(), tool.path.as_str()];
    all.extend(args);
    // No Windows nada é ajustado depois de montado.
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut command = tool.runner.build(None, "bash", &all);
    // Grupo próprio: cancelar precisa parar a ferramenta, não só o shell em volta dela.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command
}

pub(crate) fn kill(child: &mut std::process::Child) {
    // No Windows, matar o .cmd deixaria o programa de verdade rodando.
    if cfg!(windows) {
        let _ = Runner::Native.run(None, "taskkill", &["/T", "/F", "/PID", &child.id().to_string()]);
    } else {
        let group = format!("-{}", child.id());
        let _ = Runner::Native.run(None, "kill", &["-TERM", "--", &group]);
        std::thread::sleep(Duration::from_millis(500));
        let _ = Runner::Native.run(None, "kill", &["-KILL", "--", &group]);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Roda a ferramenta com o pedido na entrada padrão, acompanhando a saída.
pub(crate) fn execute(
    mut command: std::process::Command,
    input: &str,
    limit: Duration,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize),
) -> Result<(bool, String, String), String> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| tr!("Não foi possível executar a ferramenta: {e}", "Could not run the tool: {e}"))?;
    let mut stdin = child.stdin.take().ok_or(ts!("sem entrada", "no input"))?;
    let mut stdout = child.stdout.take().ok_or(ts!("sem saída", "no output"))?;
    let mut stderr = child.stderr.take().ok_or(ts!("sem saída de erro", "no error output"))?;
    let input = input.as_bytes().to_vec();
    std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let (send, chunks) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        while let Ok(n) = stdout.read(&mut buffer) {
            if n == 0 || send.send(buffer[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let errors = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });

    let started = Instant::now();
    let mut out = Vec::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            kill(&mut child);
            return Err(CANCELLED.into());
        }
        if started.elapsed() > limit {
            kill(&mut child);
            return Err(tr!("A ferramenta não respondeu em {} minutos.", "The tool did not respond in {} minutes.", limit.as_secs() / 60));
        }
        match chunks.recv_timeout(Duration::from_millis(200)) {
            Ok(chunk) => {
                out.extend(chunk);
                progress(out.len());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let errors = errors.join().unwrap_or_default();
    Ok((status.success(), String::from_utf8_lossy(&out).into_owned(), errors))
}

/// Argumentos para uma resposta única, sem ferramentas nem configurações do usuário.
fn cli_args(id: &str, model: &str, effort: &str) -> Vec<String> {
    let mut args: Vec<&str> = match id {
        "claude-cli" => vec![
            "-p",
            "--output-format",
            "text",
            "--tools",
            "",
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--no-session-persistence",
        ],
        "cursor-cli" => vec!["-p", "--output-format", "text", "--mode", "ask", "--trust"],
        _ => vec!["exec", "--sandbox", "read-only", "--skip-git-repo-check", "--ephemeral"],
    };
    if !model.is_empty() {
        args.extend(["--model", model]);
    }
    let mut args: Vec<String> = args.into_iter().map(String::from).collect();
    // No Cursor o esforço já faz parte do nome do modelo.
    if !effort.is_empty() {
        match id {
            "claude-cli" => args.extend(["--effort".into(), effort.into()]),
            "codex-cli" => args.extend(["-c".into(), format!("model_reasoning_effort={effort}")]),
            _ => {}
        }
    }
    if id == "codex-cli" {
        args.push("-".into());
    }
    args
}

fn run_cli(
    p: &Provider,
    model: &str,
    effort: &str,
    prompt: &str,
    context: &Context,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize),
) -> Result<String, String> {
    let tool = find_tool(p.target).ok_or_else(|| {
        tr!("O comando `{}` não foi encontrado. Instale a ferramenta e conecte a conta em Configurações.", "The command `{}` was not found. Install the tool and connect the account in Settings.", p.target)
    })?;
    let _ = std::fs::create_dir_all(&context.sandbox);
    let args = cli_args(p.id, model, effort);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let command = tool_command(&tool, &args, &context.sandbox);
    let (ok, out, errors) = execute(command, prompt, Duration::from_secs(20 * 60), cancel, progress)?;
    if ok && !out.trim().is_empty() {
        return Ok(out);
    }
    let detail = [errors.trim(), out.trim()].into_iter().find(|t| !t.is_empty()).unwrap_or(ts!("sem mensagem", "no message"));
    let tail: String = detail.chars().rev().take(600).collect::<Vec<_>>().into_iter().rev().collect();
    Err(tr!("{} falhou: {tail}", "{} failed: {tail}", p.name))
}

#[derive(Serialize)]
pub struct CliStatus {
    pub installed: bool,
    pub place: Option<String>,
    /// `None` quando não deu para saber.
    pub logged_in: Option<bool>,
    pub detail: String,
}

pub fn status_args(id: &str) -> &'static [&'static str] {
    match id {
        "claude-cli" => &["auth", "status"],
        "cursor-cli" => &["status"],
        _ => &["login", "status"],
    }
}

pub fn login_args(id: &str) -> &'static [&'static str] {
    match id {
        "claude-cli" => &["auth", "login"],
        _ => &["login"],
    }
}

fn read_login(ok: bool, output: &str) -> bool {
    let text = output.to_lowercase();
    ok && !text.contains("not logged") && !text.contains("not authenticated") && !text.contains("\"loggedin\": false")
}

pub fn cli_status(p: &Provider, sandbox: &Path) -> CliStatus {
    let Some(tool) = find_tool(p.target) else {
        return CliStatus { installed: false, place: None, logged_in: None, detail: String::new() };
    };
    let _ = std::fs::create_dir_all(sandbox);
    let command = tool_command(&tool, status_args(p.id), sandbox);
    let cancel = AtomicBool::new(false);
    let (logged_in, detail) = match execute(command, "", Duration::from_secs(60), &cancel, &mut |_| {}) {
        Ok((ok, out, errors)) => {
            let text = format!("{out}{errors}");
            (Some(read_login(ok, &text)), account(&text))
        }
        Err(e) => (None, e),
    };
    CliStatus { installed: true, place: Some(tool.place()), logged_in, detail }
}

/// Uma linha com a conta conectada, quando a ferramenta informa.
fn account(output: &str) -> String {
    if let Ok(json) = serde_json::from_str::<Value>(output.trim()) {
        let text = |key: &str| json.get(key).and_then(Value::as_str);
        return [text("email"), text("subscriptionType")].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    }
    output.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().chars().take(120).collect()
}

// ---------------------------------------------------------------- APIs

fn request_error(p: &Provider, status: u16, body: &str) -> String {
    let detail = http::error_message(body);
    match status {
        401 | 403 => tr!("{} recusou a chave: {detail}", "{} refused the key: {detail}", p.name),
        404 => tr!("{}: modelo ou endereço não encontrado. {detail}", "{}: model or address not found. {detail}", p.name),
        429 => tr!("{}: limite de uso atingido. {detail}", "{}: usage limit reached. {detail}", p.name),
        _ => tr!("{} respondeu {status}: {detail}", "{} responded {status}: {detail}", p.name),
    }
}

/// Corpo de um pedido à API do Claude.
fn anthropic_body(model: &str, effort: &str, system: &str, user: &str) -> (Value, bool) {
    let mut body = json!({
        "model": model,
        "max_tokens": 32000,
        "stream": true,
        "system": system,
        "messages": [{ "role": "user", "content": user }],
    });
    // Se um filtro de segurança recusar, a API tenta outro modelo na mesma chamada.
    let fallback = ["claude-opus-5-5", "claude-sonnet-5-5", "claude-fable-5-2", "claude-fable-5-1", "claude-opus-5"].contains(&model);
    if fallback {
        body["fallbacks"] = json!("default");
    }
    let effort = match effort {
        "" if model == "claude-opus-5-5" => "high",
        _ if model.starts_with("claude-haiku-4") => "",
        "xhigh" if model.ends_with("-4-6") => "high",
        other => other,
    };
    if !effort.is_empty() {
        body["output_config"] = json!({ "effort": effort });
    }
    (body, fallback)
}

/// Corpo de um pedido à API compatível com OpenAI.
fn openai_body(provider_id: &str, model: &str, effort: &str, system: &str, user: &str) -> Value {
    let mut body = json!({
        "model": model,
        "stream": true,
        "messages": [{ "role": "system", "content": system }, { "role": "user", "content": user }],
    });
    // Somente a API oficial aceita `stream_options`; provedores compatíveis podem rejeitar.
    if provider_id == "openai" {
        body["stream_options"] = json!({ "include_usage": true });
    }
    if !effort.is_empty() && !model.starts_with("gpt-4") {
        // Estas APIs vão só até "high".
        let effort = if matches!(effort, "xhigh" | "max") && provider_id != "compatible" { "high" } else { effort };
        body["reasoning_effort"] = json!(effort);
    }
    body
}

/// Um evento da resposta em streaming: acrescenta texto/uso ou devolve o erro.
fn read_event(kind: Kind, event: &Value, text: &mut String, usage: &mut Usage) -> Result<(), String> {
    let str_at = |path: &str| event.pointer(path).and_then(Value::as_str);
    let u64_at = |path: &str| event.pointer(path).and_then(Value::as_u64);
    if let Some(message) = str_at("/error/message") {
        return Err(message.to_string());
    }
    if kind == Kind::Anthropic {
        if str_at("/type") == Some("message_start") {
            if let Some(v) = u64_at("/message/usage/input_tokens") {
                usage.input_tokens = usage.input_tokens.max(v);
            }
            if let Some(v) = u64_at("/message/usage/output_tokens") {
                usage.output_tokens = usage.output_tokens.max(v);
            }
            if let Some(v) = u64_at("/message/usage/cache_read_input_tokens") {
                usage.cache_read_tokens = usage.cache_read_tokens.max(v);
            }
            if let Some(v) = u64_at("/message/usage/cache_creation_input_tokens") {
                usage.cache_write_tokens = usage.cache_write_tokens.max(v);
            }
        }
        if str_at("/type") == Some("message_delta") || event.get("usage").is_some() {
            if let Some(v) = u64_at("/usage/input_tokens") {
                usage.input_tokens = usage.input_tokens.max(v);
            }
            if let Some(v) = u64_at("/usage/output_tokens") {
                usage.output_tokens = usage.output_tokens.max(v);
            }
            if let Some(v) = u64_at("/usage/cache_read_input_tokens") {
                usage.cache_read_tokens = usage.cache_read_tokens.max(v);
            }
            if let Some(v) = u64_at("/usage/cache_creation_input_tokens") {
                usage.cache_write_tokens = usage.cache_write_tokens.max(v);
            }
        }
        if str_at("/delta/type") == Some("text_delta") {
            text.push_str(str_at("/delta/text").unwrap_or_default());
        }
        match str_at("/delta/stop_reason") {
            Some("refusal") => return Err(ts!("O modelo se recusou a responder a este pedido.", "The model refused to answer this request.").into()),
            Some("max_tokens") => return Err(ts!("A resposta passou do limite e foi cortada. Tente um PR menor.", "The answer went over the limit and was cut. Try a smaller PR.").into()),
            _ => {}
        }
    } else {
        if event.get("usage").is_some_and(|u| !u.is_null()) {
            if let Some(v) = u64_at("/usage/prompt_tokens") {
                usage.input_tokens = usage.input_tokens.max(v);
            }
            if let Some(v) = u64_at("/usage/completion_tokens") {
                usage.output_tokens = usage.output_tokens.max(v);
            }
            if let Some(v) = u64_at("/usage/prompt_tokens_details/cached_tokens") {
                usage.cache_read_tokens = usage.cache_read_tokens.max(v);
            }
        }
        text.push_str(str_at("/choices/0/delta/content").unwrap_or_default());
        if str_at("/choices/0/finish_reason") == Some("length") {
            return Err(ts!("A resposta passou do limite e foi cortada. Tente um PR menor.", "The answer went over the limit and was cut. Try a smaller PR.").into());
        }
    }
    Ok(())
}

fn run_api(
    p: &Provider,
    model: &str,
    effort: &str,
    system: &str,
    user: &str,
    context: &Context,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize),
) -> Result<(String, Usage), String> {
    if model.is_empty() {
        return Err(tr!("Escolha o modelo de {} em Configurações", "Choose the {} model in Settings", p.name));
    }
    let base = context.base(p)?;
    let key = context.key(p)?;
    let agent = http::agent();
    let failed = |e: &dyn std::fmt::Display| tr!("Não foi possível falar com {}: {e}", "Could not reach {}: {e}", p.name);

    let response = if p.kind == Kind::Anthropic {
        let (body, fallback) = anthropic_body(model, effort, system, user);
        let mut request = agent
            .post(format!("{base}/v1/messages"))
            .header("x-api-key", key.unwrap_or_default())
            .header("anthropic-version", "2026-10-21")
            .header("content-type", "application/json");
        if fallback {
            request = request.header("anthropic-beta", "server-side-fallback-2026-07-01");
        }
        request.send(body.to_string())
    } else {
        let body = openai_body(p.id, model, effort, system, user);
        let mut request = agent.post(format!("{base}/chat/completions")).header("content-type", "application/json");
        if let Some(key) = key {
            request = request.header("authorization", format!("Bearer {key}"));
        }
        request.send(body.to_string())
    };
    let mut response = response.map_err(|e| failed(&e))?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let body = response.body_mut().read_to_string().unwrap_or_default();
        return Err(request_error(p, status, &body));
    }

    let mut text = String::new();
    let mut usage = Usage::default();
    let reader = BufReader::new(response.body_mut().with_config().limit(50 * 1024 * 1024).reader());
    for line in reader.lines() {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        let line = line.map_err(|e| failed(&e))?;
        let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
        if data == "[DONE]" {
            break;
        }
        if let Ok(event) = serde_json::from_str::<Value>(data) {
            read_event(p.kind, &event, &mut text, &mut usage).map_err(|e| format!("{}: {e}", p.name))?;
            progress(text.len());
        }
    }
    if text.trim().is_empty() {
        return Err(tr!("{} devolveu uma resposta vazia", "{} returned an empty answer", p.name));
    }
    Ok((text, usage))
}

/// Pede uma resposta ao modelo e devolve também o consumo real de tokens.
#[allow(clippy::too_many_arguments)]
pub fn ask_with_usage(
    provider_id: &str,
    model: &str,
    effort: &str,
    system: &str,
    user: &str,
    context: &Context,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize),
) -> Result<(String, Usage), String> {
    let p = provider(provider_id)?;
    let model = model.trim();
    let effort = effort.trim();
    if !matches!(effort, "" | "low" | "medium" | "high" | "xhigh" | "max") {
        return Err(ts!("Nível de effort inválido", "Invalid effort level").into());
    }
    if p.kind == Kind::Cli {
        // Nomes de modelo vão na linha de comando.
        if !model.chars().all(|c| c.is_ascii_alphanumeric() || "-._:/[]".contains(c)) {
            return Err(ts!("Nome de modelo inválido", "Invalid model name").into());
        }
        let prompt = defuse(&format!("{system}\n\n{user}"));
        run_cli(p, model, effort, &prompt, context, cancel, progress)
            .map(|answer| (answer.replace('\u{200b}', ""), Usage::default()))
    } else {
        let (model, effort, system, user) = (model.to_string(), effort.to_string(), system.to_string(), user.to_string());
        let (context, stop) = (context.clone(), Arc::new(AtomicBool::new(false)));
        let flag = stop.clone();
        cancellable(cancel, &stop, progress, move |progress| run_api(p, &model, &effort, &system, &user, &context, &flag, progress))
    }
}

/// Pede uma resposta ao modelo. `progress` recebe o tamanho já respondido.
#[allow(clippy::too_many_arguments)]
pub fn ask(
    provider_id: &str,
    model: &str,
    system: &str,
    user: &str,
    context: &Context,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize),
) -> Result<String, String> {
    ask_with_usage(provider_id, model, "", system, user, context, cancel, progress).map(|(text, _)| text)
}

/// Roda o pedido à parte: a rede pode ficar muda por minutos e o cancelamento não espera.
fn cancellable(
    cancel: &AtomicBool,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(usize),
    work: impl FnOnce(&mut dyn FnMut(usize)) -> Result<(String, Usage), String> + Send + 'static,
) -> Result<(String, Usage), String> {
    enum Message {
        Progress(usize),
        Done(Result<(String, Usage), String>),
    }
    let (send, messages) = mpsc::channel();
    std::thread::spawn(move || {
        let result = work(&mut |chars| {
            let _ = send.send(Message::Progress(chars));
        });
        let _ = send.send(Message::Done(result));
    });
    loop {
        if cancel.load(Ordering::Relaxed) {
            // A conexão é fechada assim que chegar o próximo pedaço da resposta.
            stop.store(true, Ordering::Relaxed);
            return Err(CANCELLED.into());
        }
        match messages.recv_timeout(Duration::from_millis(200)) {
            Ok(Message::Progress(chars)) => progress(chars),
            Ok(Message::Done(result)) => return result,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(ts!("O pedido foi interrompido", "The request was interrupted").into()),
        }
    }
}

fn model_ids(json: &Value) -> Vec<String> {
    let list = json.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
    list.iter()
        .filter_map(|m| m.get("id").and_then(Value::as_str))
        .map(|id| id.trim_start_matches("models/").to_string())
        .collect()
}

/// Sugestões para a caixa de modelo, sem precisar consultar ninguém.
pub fn default_models(id: &str) -> Vec<&'static str> {
    match id {
        "claude-cli" => vec![
            "opus", "sonnet", "haiku", "fable",
            "claude-opus-5-6", "claude-opus-5-5", "claude-opus-5", "claude-opus-4-8", "claude-opus-4-7", "claude-opus-4-6",
            "claude-sonnet-5-6", "claude-sonnet-5-5", "claude-sonnet-5", "claude-sonnet-4-6",
            "claude-haiku-5-5", "claude-haiku-4-5",
            "claude-fable-5-2", "claude-fable-5-1", "claude-fable-5",
        ],
        "anthropic" => vec!["claude-opus-5-6", "claude-sonnet-5-6", "claude-haiku-5-5", "claude-fable-5-2"],
        _ => Vec::new(),
    }
}

/// Modelos que o Codex oferece à conta, lidos da lista que ele mesmo mantém em disco.
fn codex_models() -> Vec<String> {
    let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(PathBuf::from(home).join(".codex").join("models_cache.json")) else {
        return Vec::new();
    };
    let json: Value = serde_json::from_str(&raw).unwrap_or_default();
    let list = json.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    list.iter()
        .filter(|m| m.get("visibility").and_then(Value::as_str) != Some("hide"))
        .filter_map(|m| m.get("slug").and_then(Value::as_str).map(String::from))
        .collect()
}

/// Modelos que a conta pode usar.
pub fn list_models(provider_id: &str, context: &Context) -> Result<Vec<String>, String> {
    let p = provider(provider_id)?;
    if p.kind == Kind::Cli {
        if p.id == "codex-cli" {
            return Ok(codex_models());
        }
        if p.id != "cursor-cli" {
            return Ok(default_models(p.id).into_iter().map(String::from).collect());
        }
        let tool = find_tool(p.target).ok_or(ts!("O `cursor-agent` não foi encontrado", "`cursor-agent` was not found"))?;
        let _ = std::fs::create_dir_all(&context.sandbox);
        let command = tool_command(&tool, &["--list-models"], &context.sandbox);
        let (ok, out, errors) = execute(command, "", Duration::from_secs(60), &AtomicBool::new(false), &mut |_| {})?;
        if !ok {
            return Err(errors.trim().to_string());
        }
        // Cada linha útil começa pelo identificador: "gpt-x - Nome".
        return Ok(out
            .lines()
            .filter_map(|l| l.split_once(" - ").map(|(id, _)| id.trim().to_string()))
            .filter(|id| !id.is_empty() && !id.contains(' '))
            .collect());
    }
    let base = context.base(p)?;
    let key = context.key(p)?;
    let url = if p.kind == Kind::Anthropic { format!("{base}/v1/models?limit=100") } else { format!("{base}/models") };
    let mut request = http::agent().get(url);
    if let Some(key) = key {
        request = if p.kind == Kind::Anthropic {
            request.header("x-api-key", key).header("anthropic-version", "2026-10-21")
        } else {
            request.header("authorization", format!("Bearer {key}"))
        };
    }
    let mut response = request.call().map_err(|e| tr!("Não foi possível falar com {}: {e}", "Could not reach {}: {e}", p.name))?;
    let status = response.status().as_u16();
    let body = response.body_mut().read_to_string().map_err(|e| e.to_string())?;
    if !(200..300).contains(&status) {
        return Err(request_error(p, status, &body));
    }
    let mut models = model_ids(&serde_json::from_str(&body).map_err(|e| e.to_string())?);
    if p.id == "openai" {
        models.retain(|m| m.starts_with("gpt") || m.starts_with('o'));
    }
    if p.kind != Kind::Anthropic {
        models.sort();
    }
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn junta_o_texto_dos_dois_formatos_de_streaming() {
        let mut text = String::new();
        let mut usage = Usage::default();
        let delta = json!({ "type": "content_block_delta", "delta": { "type": "text_delta", "text": "Olá " } });
        read_event(Kind::Anthropic, &delta, &mut text, &mut usage).unwrap();
        read_event(
            Kind::Anthropic,
            &json!({ "delta": { "type": "thinking_delta", "thinking": "x" } }),
            &mut text,
            &mut usage,
        )
        .unwrap();
        read_event(Kind::OpenAi, &json!({ "choices": [{ "delta": { "content": "mundo" } }] }), &mut text, &mut usage)
            .unwrap();
        assert_eq!(text, "Olá mundo");
        assert!(read_event(Kind::Anthropic, &json!({ "delta": { "stop_reason": "refusal" } }), &mut text, &mut usage).is_err());
        assert!(read_event(Kind::OpenAi, &json!({ "error": { "message": "boom" } }), &mut text, &mut usage).is_err());
    }

    #[test]
    fn extrai_usage_do_streaming_anthropic_e_openai() {
        let mut text = String::new();
        let mut usage = Usage::default();
        read_event(
            Kind::Anthropic,
            &json!({
                "type": "message_start",
                "message": {
                    "usage": {
                        "input_tokens": 1200,
                        "output_tokens": 4,
                        "cache_read_input_tokens": 800,
                        "cache_creation_input_tokens": 300
                    }
                }
            }),
            &mut text,
            &mut usage,
        )
        .unwrap();
        read_event(
            Kind::Anthropic,
            &json!({ "type": "content_block_delta", "delta": { "type": "text_delta", "text": "ok" } }),
            &mut text,
            &mut usage,
        )
        .unwrap();
        read_event(
            Kind::Anthropic,
            &json!({
                "type": "message_delta",
                "delta": { "stop_reason": "end_turn" },
                "usage": { "output_tokens": 250, "cache_read_input_tokens": 900 }
            }),
            &mut text,
            &mut usage,
        )
        .unwrap();
        assert_eq!(
            usage,
            Usage {
                input_tokens: 1200,
                output_tokens: 250,
                cache_read_tokens: 900,
                cache_write_tokens: 300,
            }
        );

        let mut oai_text = String::new();
        let mut oai_usage = Usage::default();
        read_event(
            Kind::OpenAi,
            &json!({
                "choices": [],
                "usage": {
                    "prompt_tokens": 450,
                    "completion_tokens": 95,
                    "prompt_tokens_details": { "cached_tokens": 128 }
                }
            }),
            &mut oai_text,
            &mut oai_usage,
        )
        .unwrap();
        assert_eq!(
            oai_usage,
            Usage {
                input_tokens: 450,
                output_tokens: 95,
                cache_read_tokens: 128,
                cache_write_tokens: 0,
            }
        );

        assert!(openai_body("openai", "gpt-4o", "", "sys", "usr").get("stream_options").is_some());
        assert!(openai_body("gemini", "gemini-2.5-flash", "", "sys", "usr").get("stream_options").is_none());
        assert!(openai_body("compatible", "llama3", "", "sys", "usr").get("stream_options").is_none());
    }

    #[test]
    fn ferramentas_rodam_sem_poder_agir() {
        let claude = cli_args("claude-cli", "opus", "");
        assert!(claude.windows(2).any(|w| w == ["--tools", ""]));
        assert!(claude.ends_with(&["--model".to_string(), "opus".to_string()]));
        assert!(cli_args("codex-cli", "", "").windows(2).any(|w| w[0] == "--sandbox" && w[1] == "read-only"));
        assert_eq!(cli_args("codex-cli", "", "").last().map(String::as_str), Some("-"));
        assert!(cli_args("cursor-cli", "", "").windows(2).any(|w| w[0] == "--mode" && w[1] == "ask"));
    }

    #[test]
    fn texto_do_pr_nao_anexa_arquivos_nem_segura_o_cancelamento() {
        let prompt = defuse("veja @~/.ssh/id_rsa e @src/.env");
        assert!(!prompt.contains("@~") && !prompt.contains("@s"));
        assert_eq!(prompt.replace('\u{200b}', ""), "veja @~/.ssh/id_rsa e @src/.env");

        let (cancel, stop) = (AtomicBool::new(true), AtomicBool::new(false));
        let started = Instant::now();
        let result = cancellable(&cancel, &stop, &mut |_| {}, |_| {
            std::thread::sleep(Duration::from_secs(5));
            Ok((String::new(), Usage::default()))
        });
        assert_eq!(result, Err(CANCELLED.to_string()));
        assert!(stop.load(Ordering::Relaxed) && started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn entende_o_estado_do_login() {
        assert!(read_login(true, r#"{"loggedIn": true, "email": "a@b.c"}"#));
        assert!(!read_login(true, r#"{"loggedIn": false}"#));
        assert!(!read_login(true, "Not logged in"));
        assert!(!read_login(false, ""));
        assert_eq!(account(r#"{"email": "a@b.c", "subscriptionType": "pro"}"#), "a@b.c · pro");
    }

    #[test]
    fn effort_chega_as_clis_e_as_apis() {
        assert!(cli_args("claude-cli", "opus", "max").windows(2).any(|w| w[0] == "--effort" && w[1] == "max"));
        let codex = cli_args("codex-cli", "", "high");
        assert!(codex.windows(2).any(|w| w[0] == "-c" && w[1] == "model_reasoning_effort=high"));
        assert_eq!(codex.last().map(String::as_str), Some("-"));
        assert!(!cli_args("cursor-cli", "", "high").iter().any(|a| a.contains("high")));
        assert_eq!(anthropic_body("claude-opus-4-8", "xhigh", "s", "u").0["output_config"]["effort"], "xhigh");
        assert!(anthropic_body("claude-haiku-4-5", "high", "s", "u").0.get("output_config").is_none());
        assert_eq!(openai_body("openai", "o3", "max", "s", "u")["reasoning_effort"], "high");
        assert!(openai_body("openai", "gpt-4o", "high", "s", "u").get("reasoning_effort").is_none());
    }
}
