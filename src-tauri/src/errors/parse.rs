//! De linhas de log a erros: junta o stack trace, decide se é erro e diz de qual grupo é.
//!
//! Sem IA e sem rede. Recebe as linhas de UMA fonte (um container, um arquivo): quem junta várias
//! antes de chamar isto mistura os stack traces. Na dúvida, dois erros ficam separados.

use super::time;
use crate::i18n::Msg;
use crate::ssh;
use serde_json::Value;
use sha2::{Digest, Sha256};

const BLOCK_LINES: usize = 200;
const BLOCK_BYTES: usize = 64 * 1024;
const SAMPLE_MAX: usize = 6000;
const MESSAGE_MAX: usize = 400;

#[derive(Clone, Debug, Default)]
pub struct Line {
    /// Quando a fonte diz (o Docker, o journal). Nos arquivos, sai do próprio texto.
    pub at: Option<i64>,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    /// Já estava lá antes de vigiar: conta sem avisar.
    pub old: bool,
    /// De onde veio: `docker:web`, `compose:loja/web`.
    pub source: String,
    pub at: Option<i64>,
    /// Tipo do erro (`QueryException`). Vazio quando a linha só tem o nível.
    pub kind: String,
    pub message: String,
    /// Onde no código (`app/Foo.php:12`), se deu para saber.
    pub place: String,
    pub sample: String,
    pub signature: String,
    /// Assinatura mais frouxa, usada quando a mesma origem gera grupos demais.
    pub family: String,
}

// Blocos -------------------------------------------------------------------------------------------

/// A linha sem cores, controles nem o embrulho do PHP-FPM e do nginx.
fn clean(line: &str) -> String {
    let text = ssh::sanitize(line);
    let text = text.trim_end();
    for wrap in ["said into stderr: \"", "FastCGI sent in stderr: \""] {
        if let Some((_, inner)) = text.split_once(wrap) {
            let inner = inner.split("\" while reading").next().unwrap_or(inner);
            let inner = inner.trim_end_matches(", pipe is closed").trim_end_matches('"');
            return unwrap_php(inner).to_string();
        }
    }
    unwrap_php(text).to_string()
}

fn unwrap_php(text: &str) -> &str {
    match text.find("PHP message: ") {
        Some(p) if p < 60 => &text[p + 13..],
        _ => text,
    }
}

fn is_frame(t: &str) -> bool {
    let numbered = t.strip_prefix('#').is_some_and(|r| {
        let n = r.bytes().take_while(u8::is_ascii_digit).count();
        n > 0 && r[n..].starts_with(' ')
    });
    numbered || (t.starts_with("at ") && (t.contains(':') || t.contains('(')))
}

fn continues(raw: &str, t: &str) -> bool {
    if raw.starts_with([' ', '\t']) {
        // "   ERROR  ..." (artisan, Nest): recuado, mas é uma linha nova.
        let first = t.split([' ', ':']).next().unwrap_or("");
        return !(first == first.to_uppercase() && word_level(first).is_some()) && !t.starts_with("{\"");
    }
    const STARTS: &[&str] = &[
        "Caused by:", "[stacktrace]", "[previous exception]", "Stack trace:", "thrown in", "... ", "\"}", "}", "During handling of the above",
        "The above exception was", "[SQL:", "[parameters:", "(Background on this error", "Suppressed:", "Next ", "goroutine ", "exit status ", "stack backtrace:",
        "Require stack:", "note: run with",
    ];
    is_frame(t) || STARTS.iter().any(|s| t.starts_with(s)) || pg_extra(t)
}

/// As linhas que o Postgres escreve depois do erro, com o mesmo prefixo de horário.
fn pg_extra(t: &str) -> bool {
    let after = time::leading(t, 0).map_or(t, |x| x.1);
    let after = after.strip_prefix('[').and_then(|r| r.split_once(']')).map_or(after, |x| x.1.trim_start());
    // Com `user@db` no prefixo.
    let tail = after.split_once("  ").map_or(after, |(head, _)| head);
    ["DETAIL:", "HINT:", "STATEMENT:", "CONTEXT:", "QUERY:", "LOCATION:"].iter().any(|w| after.starts_with(w) || tail.ends_with(w))
}

/// `TypeError: x`, `java.lang.X`, `App\Y(`: o tipo no começo do texto e o que vem depois dele.
fn leading_type(t: &str) -> Option<(&str, &str)> {
    let end = t.find(|c: char| !(c.is_ascii_alphanumeric() || "_.\\$".contains(c))).unwrap_or(t.len());
    let (name, rest) = t.split_at(end);
    let last = name.rsplit(['.', '\\', '$']).next().unwrap_or("");
    const ENDS: &[&str] = &["Error", "Exception", "Fault", "Failure", "Interrupt", "Throwable", "Rejection", "Timeout", "NotFound", "DoesNotExist"];
    let shaped = last.starts_with(|c: char| c.is_ascii_uppercase()) && ENDS.iter().any(|e| last.ends_with(e));
    let next = rest.is_empty() || rest.starts_with(':') || rest.starts_with('(') || rest.starts_with(" [") || rest.starts_with(" (");
    (shaped && next && name.len() <= 160).then_some((name, rest))
}

fn exception_line(t: &str) -> bool {
    t.starts_with("Traceback (most recent call last)") || leading_type(t).is_some() || t.starts_with("Exception in thread")
}

/// Onde cada bloco começa. O último pode estar incompleto: quem lê decide se espera o resto.
fn blocks(lines: &[String], at: &dyn Fn(usize) -> Option<i64>) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    let mut blank = false;
    // Python: o tipo do erro vem na primeira linha sem recuo depois do Traceback.
    let mut traceback = false;
    let mut goroutine = false;
    // Uma exceção que aparece bem depois é outro erro, não a explicação do anterior.
    let near = |a: usize, b: usize| at(a).zip(at(b)).is_none_or(|(a, b)| (b - a).abs() <= 1);
    // A cabeça do bloco tem nível de erro e ainda não apareceu a exceção dela.
    let mut waiting = false;
    for (i, raw) in lines.iter().enumerate() {
        let t = raw.trim();
        if t.is_empty() {
            blank = true;
            continue;
        }
        let opened = t.starts_with("Traceback (most recent call last)") || t.contains(" Traceback (most recent call last)");
        let joined = match start {
            None => continues(raw, t) && !exception_line(t),
            Some(s) => {
                let previous = lines[..i].iter().rev().find(|l| !l.trim().is_empty()).map_or("", |l| l.trim());
                let chained = previous.starts_with("During handling of") || previous.starts_with("The above exception was");
                let go_call = goroutine && (raw.starts_with('\t') || t.ends_with(')') || t.starts_with("created by ") || t.starts_with("[signal "));
                if i - s >= BLOCK_LINES {
                    false
                } else if traceback {
                    true
                } else {
                    continues(raw, t) && !(blank && raw.starts_with([' ', '\t']) && !waiting && level(t).is_some())
                        || go_call
                        || (opened && chained)
                        || (waiting && !raw.starts_with(['[', '{']) && exception_line(t) && time::leading(t, 0).is_none() && near(s, i))
                }
            }
        };
        if start.is_none() || !joined {
            if let Some(s) = start {
                out.push((s, i));
            }
            start = Some(i);
            goroutine = t.starts_with("panic: ") || t.starts_with("fatal error: ");
            waiting = !exception_line(t) && !t.starts_with('{') && matches!(level(t), Some(true));
            traceback = opened;
            // Rust: a mensagem do pânico vem na linha de baixo.
            if t.contains(" panicked at ") && t.ends_with(':') {
                traceback = true;
            }
        } else {
            if opened {
                traceback = true;
            } else if traceback && !raw.starts_with([' ', '\t']) {
                traceback = false;
            }
            if exception_line(t) {
                waiting = false;
            }
        }
        blank = false;
    }
    if let Some(s) = start {
        out.push((s, lines.len()));
    }
    out
}

// Nível --------------------------------------------------------------------------------------------

/// `Some(true)`: nível de erro; `Some(false)`: outro nível; `None`: não é um nível.
fn word_level(w: &str) -> Option<bool> {
    match w.to_ascii_uppercase().as_str() {
        "ERROR" | "ERR" | "FATAL" | "CRITICAL" | "CRIT" | "ALERT" | "EMERGENCY" | "EMERG" | "PANIC" | "SEVERE" => Some(true),
        "INFO" | "INFORMATION" | "DEBUG" | "TRACE" | "WARN" | "WARNING" | "NOTICE" | "LOG" | "VERBOSE" | "FINE" | "SYSTEM" | "NOTE" | "SUCCESS" | "HINT" | "DETAIL" | "STATEMENT" => Some(false),
        _ => None,
    }
}

/// `error: 0`, `errors: none`: é um relatório, não um erro.
fn empty_value(rest: &str) -> bool {
    let v = rest.trim().trim_matches(['"', '\'', ',', '.', '}', ']']).to_ascii_lowercase();
    matches!(v.as_str(), "" | "0" | "none" | "null" | "nil" | "false" | "no" | "[" | "{" | "empty" | "n/a")
}

/// Um token do começo da linha: o nível que ele traz, ou `Err(true)` se for só enfeite.
fn token_level(tok: &str, first: bool, rest: &str) -> Result<bool, bool> {
    let inner = tok.trim_matches(|c: char| "[](){}<>,|\"*-".contains(c));
    let boxed = tok.starts_with(['[', '<', '(', '|']) || tok.ends_with([']', '>', ')', '|']);
    if inner.is_empty() {
        return Err(true);
    }
    // local.ERROR:  ERROR:root:msg  ERROR/ForkPoolWorker-1  core:error
    let head = inner.split([':', '/']).next().unwrap_or("");
    let head = head.rsplit('.').next().unwrap_or(head);
    let upper = |w: &str| w.len() > 2 && w.bytes().all(|b| b.is_ascii_uppercase());
    if upper(head) {
        if let Some(l) = word_level(head) {
            return Ok(l && !(inner.ends_with(':') && empty_value(rest)));
        }
    }
    if boxed {
        if let Some(l) = word_level(inner).or_else(|| inner.rsplit_once(':').and_then(|(_, w)| word_level(w))) {
            return Ok(l);
        }
    }
    if (first || boxed) && inner.ends_with(':') {
        if let Some(l) = word_level(inner.trim_end_matches(':')) {
            return if l && empty_value(rest) { Ok(false) } else { Ok(l) };
        }
    }
    // klog: E0131 10:00:00
    if first && inner.len() == 5 && inner[1..].bytes().all(|b| b.is_ascii_digit()) {
        match inner.as_bytes()[0] {
            b'E' | b'F' => return Ok(true),
            b'I' | b'W' => return Ok(false),
            _ => {}
        }
    }
    Err(boxed || inner.bytes().any(|b| b.is_ascii_digit()))
}

/// O nível escrito na linha. `None`: a linha não diz.
fn level(line: &str) -> Option<bool> {
    let t = line.trim();
    // Fatal do PHP é erro mesmo quando o FPM o anota como WARNING.
    let head: String = t.chars().take(160).collect();
    if head.contains("PHP Fatal error:") || head.contains("PHP Parse error:") {
        return Some(true);
    }
    if head.contains("PHP Warning:") || head.contains("PHP Notice:") || head.contains("PHP Deprecated:") {
        return Some(false);
    }
    let (rest, dated) = match time::leading(t, 0) {
        Some((_, r)) => (r, true),
        None => (t, false),
    };
    // logfmt
    for key in ["level=", "lvl=", "severity="] {
        if let Some(p) = head.find(key).filter(|p| *p == 0 || head.as_bytes()[p - 1] == b' ') {
            let v = head[p + key.len()..].trim_start_matches('"');
            return word_level(v.split([' ', '"']).next().unwrap_or(""));
        }
    }
    let mut plain = 0;
    let mut at = 0;
    for (n, tok) in rest.split(' ').enumerate() {
        let here = at + tok.len();
        at = here + 1;
        if tok.is_empty() || (n > 0 && time::leading(tok, 0).is_some()) {
            continue;
        }
        if n > 14 {
            break;
        }
        match token_level(tok, n == 0, rest.get(here..).unwrap_or("")) {
            Ok(l) => return Some(l),
            Err(true) => {}
            Err(false) => {
                // Texto comum: o nível só pode vir depois dele se a linha começou com a data.
                plain += 1;
                if plain > if dated { 2 } else { usize::from(tok == "E," || tok == "F,") } {
                    break;
                }
            }
        }
    }
    None
}

/// Sem nível escrito: só o que tem forma de erro, nunca a palavra solta.
fn looks_error(t: &str, has_frames: bool) -> bool {
    const STARTS: &[&str] = &[
        "Uncaught ", "Unhandled ", "panic: ", "Fatal error:", "Parse error:", "Traceback (most recent call last)", "Exception in thread", "npm ERR!", "npm error ",
        "UnhandledPromiseRejection", "fatal error: ", "Segmentation fault",
    ];
    if STARTS.iter().any(|s| t.starts_with(s)) || (t.starts_with("thread '") && t.contains(" panicked at ")) {
        return true;
    }
    match leading_type(t) {
        Some((_, rest)) if has_frames => !empty_value(rest.trim_start_matches(':')) || rest.is_empty(),
        Some((name, rest)) => name != "Error" && rest.starts_with(':') && !empty_value(&rest[1..]) || name == "Error" && rest.starts_with(": ") && !empty_value(&rest[1..]),
        None => false,
    }
}

// Tipo, mensagem e lugar ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
struct Frame {
    path: String,
    line: String,
    func: String,
}

impl Frame {
    fn own(&self) -> bool {
        let p = self.path.replace('\\', "/");
        const FOREIGN: &[&str] = &[
            "/vendor/", "/node_modules/", "/site-packages/", "/dist-packages/", "/usr/lib/", "/usr/local/lib/", "/usr/local/go/", "/go/pkg/mod/", "/.cargo/", "/rustc/", "<frozen",
            "node:", "internal/", "(internal", "/lib/python", "<anonymous>", "/artisan", "/server.php",
        ];
        const LIBS: &[&str] = &[
            "java.", "javax.", "jakarta.", "jdk.", "sun.", "com.sun.", "kotlin.", "kotlinx.", "scala.", "org.springframework.", "org.apache.", "org.hibernate.", "io.netty.", "com.zaxxer.", "org.postgresql.",
            "com.mysql.", "com.fasterxml.", "reactor.", "org.junit.",
        ];
        !p.is_empty() && !p.starts_with("vendor/") && !p.starts_with("node_modules/") && !FOREIGN.iter().any(|f| p.contains(f)) && !LIBS.iter().any(|l| self.func.starts_with(l))
    }

    fn show(&self) -> String {
        if self.line.is_empty() { self.path.clone() } else { format!("{}:{}", self.path, self.line) }
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `caminho:12` ou `caminho:12:5`.
fn path_line(s: &str) -> Option<(String, String)> {
    let (head, last) = s.rsplit_once(':')?;
    if !digits(last) {
        return None;
    }
    match head.rsplit_once(':') {
        Some((path, line)) if digits(line) && !path.is_empty() => Some((path.into(), line.into())),
        _ => Some((head.into(), last.into())),
    }
}

fn frame(t: &str, next: Option<&str>) -> Option<Frame> {
    // PHP: "#0 /app/Foo.php(12): App\Foo->bar()". Quem contém essa linha é a função do próximo.
    if let Some(r) = t.strip_prefix('#') {
        let r = r.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start();
        let (place, _) = r.split_once("): ").or_else(|| r.strip_suffix(')').map(|p| (p, "")))?;
        let (path, line) = place.rsplit_once('(')?;
        let func = next.and_then(|n| n.strip_prefix('#')).and_then(|n| n.split_once(": ")).map_or("", |x| x.1);
        return digits(line).then(|| Frame { path: path.into(), line: line.into(), func: func.split('(').next().unwrap_or("").into() });
    }
    if let Some(r) = t.strip_prefix("at ") {
        // " {": o Node abre ali os campos extras do erro.
        let r = r.trim_start_matches("async ").trim_end_matches(" {");
        if let Some((func, inner)) = r.strip_suffix(')').and_then(|r| r.rsplit_once('(')) {
            // Java: at com.acme.Foo.bar(Foo.java:12)
            if let Some((file, line)) = inner.split_once(':').filter(|(f, l)| !f.contains('/') && !f.starts_with("node") && digits(l) && (f.ends_with(".java") || f.ends_with(".kt") || f.ends_with(".scala"))) {
                return Some(Frame { path: file.into(), line: line.into(), func: func.trim().into() });
            }
            let (path, line) = path_line(inner)?;
            return Some(Frame { path: path.trim_start_matches("file://").into(), line, func: func.trim().into() });
        }
        let (path, line) = path_line(r)?;
        return Some(Frame { path: path.trim_start_matches("file://").into(), line, func: String::new() });
    }
    // Python: File "/app/x.py", line 12, in f
    if let Some(r) = t.strip_prefix("File \"") {
        let (path, r) = r.split_once("\", line ")?;
        let line: String = r.chars().take_while(char::is_ascii_digit).collect();
        let func = r.split_once(", in ").map_or("", |x| x.1);
        return Some(Frame { path: path.into(), line, func: func.into() });
    }
    // Go: "/app/main.go:12 +0x1d", depois da linha da função.
    if let Some((place, _)) = t.split_once(" +0x").or_else(|| t.ends_with(|c: char| c.is_ascii_digit()).then_some((t, ""))) {
        if let Some((path, line)) = path_line(place).filter(|(p, _)| p.ends_with(".go") && p.starts_with('/')) {
            return Some(Frame { path, line, func: String::new() });
        }
    }
    None
}

fn frames(lines: &[&str]) -> Vec<Frame> {
    lines.iter().enumerate().filter_map(|(i, l)| frame(l.trim(), lines.get(i + 1).map(|n| n.trim()))).collect()
}

#[derive(Default)]
struct Found {
    kind: String,
    root: String,
    message: String,
    place: Option<Frame>,
    /// Conta como erro mesmo sem nível.
    error: Option<bool>,
}

fn clean_kind(k: &str) -> String {
    let k = k.replace("\\\\", "\\");
    k.chars().filter(|c| c.is_ascii_alphanumeric() || "_.\\$".contains(*c)).take(120).collect::<String>().trim_matches(['.', '\\']).to_string()
}

/// Um texto de exceção (com ou sem stack): `Tipo: mensagem` e as linhas de baixo.
fn from_stack(text: &str) -> Found {
    let lines: Vec<&str> = text.lines().collect();
    let mut f = Found::default();
    let all = frames(&lines);
    let python = lines.iter().any(|l| l.trim_start().starts_with("Traceback (most recent call last)"));
    f.place = if python { all.iter().rev().find(|x| x.own()).or(all.last()).cloned() } else { all.iter().find(|x| x.own()).or(all.first()).cloned() };
    if python {
        // A última linha sem recuo depois do último Traceback.
        let from = lines.iter().rposition(|l| l.trim_start().starts_with("Traceback (most recent call last)")).unwrap_or(0);
        if let Some(l) = lines[from + 1..].iter().find(|l| !l.trim().is_empty() && !l.starts_with([' ', '\t'])) {
            let l = l.trim();
            let (kind, message) = l.split_once(": ").unwrap_or((l.trim_end_matches(':'), ""));
            if !kind.contains(' ') {
                f.kind = clean_kind(kind);
                f.message = message.into();
            } else {
                f.message = l.into();
            }
        }
        return f;
    }
    for l in &lines {
        let t = l.trim();
        if f.kind.is_empty() {
            let t = t.strip_prefix("Exception in thread ").and_then(|r| r.rsplit_once("\" ").map(|x| x.1)).unwrap_or(t);
            if let Some((k, rest)) = leading_type(t) {
                f.kind = clean_kind(k);
                f.message = after_type(rest);
            }
        } else if let Some((k, _)) = t.strip_prefix("Caused by: ").and_then(leading_type) {
            f.root = clean_kind(k);
        }
    }
    f
}

/// Depois do tipo: `: mensagem`, ` [ERR_X]: mensagem`, `(code: 1): mensagem`.
fn after_type(rest: &str) -> String {
    let rest = rest.trim_start();
    if let Some(r) = rest.strip_prefix(':') {
        return r.trim().into();
    }
    match rest.split_once("]: ").or_else(|| rest.split_once("): ")) {
        Some((code, m)) => format!("{} {m}", code.trim_start_matches(['[', '('])),
        None => rest.into(),
    }
}

/// O texto depois de data, nível, processo e nome do logger.
fn head_message(line: &str) -> String {
    let t = line.trim();
    if let Some(p) = t.find(" msg=\"").or_else(|| t.find(" message=\"")) {
        let v = &t[p..];
        let v = &v[v.find('"').unwrap_or(0) + 1..];
        return v.split("\" ").next().unwrap_or(v).trim_end_matches('"').into();
    }
    let rest = time::leading(t, 0).map_or(t, |x| x.1);
    let mut at = 0;
    let mut end = 0;
    for (n, tok) in rest.split(' ').enumerate() {
        let here = at + tok.len();
        if n > 14 {
            break;
        }
        if !tok.is_empty() && !(n > 0 && time::leading(tok, 0).is_some()) && token_level(tok, n == 0, "x").is_ok() {
            // ERROR:root:msg
            let glued = tok.split(':').filter(|p| !p.is_empty()).count();
            end = if glued > 2 { at + tok.match_indices(':').nth(1).map_or(tok.len(), |x| x.0 + 1) } else { here };
            break;
        }
        at = here + 1;
    }
    let mut m = rest.get(end..).unwrap_or(rest).trim_start_matches([' ', ':', '|', ']']);
    // "1 --- [main] c.e.App : msg", "[main] c.e.App - msg"
    if let Some((_, r)) = m.split_once(" --- [").and_then(|(_, r)| r.split_once(" : ")) {
        m = r;
    } else if let Some((h, r)) = m.split_once(" - ").filter(|(h, _)| h.len() < 90 && h.split(' ').all(|w| w.is_empty() || w.starts_with('[') || w.contains('.') || w.ends_with(']'))) {
        let _ = h;
        m = r;
    }
    // "29#29: *12 texto" (nginx), "[MY-010119] [Server] texto", "-- : texto" (Ruby)
    loop {
        let t = m.trim_start();
        let word = t.split(' ').next().unwrap_or("");
        let skip = (word.starts_with('[') && word.ends_with(']') && !word.starts_with("[object]"))
            || word == "--"
            || word == ":"
            || word == "-"
            || (word.starts_with('*') && digits(&word[1..]))
            || (word.contains('#') && word.trim_end_matches(':').split('#').all(digits));
        if !skip || word.len() == t.len() {
            return t.into();
        }
        m = &t[word.len()..];
    }
}

fn str_at<'a>(v: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter().find_map(|k| v.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty())).unwrap_or("")
}

fn json_level(v: &Value) -> Option<bool> {
    let of = |x: &Value| match x {
        Value::String(s) => word_level(s),
        // pino, bunyan: 50 é erro; monolog usa `level` de 100 a 600.
        Value::Number(n) => n.as_i64().map(|n| if n >= 100 { n >= 400 } else { n >= 50 }),
        _ => None,
    };
    for k in ["level_name", "levelname", "level", "severity", "lvl", "log.level", "loglevel", "logLevel", "@l"] {
        if let Some(l) = v.get(k).and_then(of) {
            return Some(l);
        }
    }
    if let Some(l) = v.get("log").and_then(|l| l.get("level")).and_then(of) {
        return Some(l);
    }
    // MongoDB: {"t":..., "s":"E", "c":"NETWORK"}
    match (v.get("s").and_then(Value::as_str), v.get("c")) {
        (Some(s), Some(_)) => Some(s == "E" || s == "F"),
        _ => None,
    }
}

fn from_json(v: &Value) -> (Found, String) {
    const STACK: &[&str] = &["stack", "stacktrace", "stack_trace", "trace", "exc_info", "exception", "error.stack", "error.stack_trace"];
    let err = ["err", "error", "exception", "exc"].iter().find_map(|k| v.get(*k).filter(|e| e.is_object())).or_else(|| v.get("context").and_then(|c| c.get("exception")).filter(|e| e.is_object()));
    let stack = [err, Some(v)].into_iter().flatten().map(|o| str_at(o, STACK)).find(|s| !s.is_empty()).unwrap_or("");
    let mut f = if stack.is_empty() { Found::default() } else { from_stack(stack) };
    if let Some(e) = err {
        let kind = clean_kind(str_at(e, &["type", "class", "name"]));
        if !kind.is_empty() {
            f.kind = kind;
        }
        let m = str_at(e, &["message", "msg"]);
        if !m.is_empty() {
            f.message = m.into();
        }
        if f.place.is_none() {
            f.place = e.get("file").and_then(Value::as_str).and_then(path_line).map(|(path, line)| Frame { path, line, func: String::new() });
        }
    }
    let head = str_at(v, &["msg", "message", "@m", "event", "error", "err"]);
    if f.kind.is_empty() {
        if let Some((k, rest)) = leading_type(head) {
            f.kind = clean_kind(k);
            f.message = after_type(rest);
        }
    }
    if f.message.is_empty() {
        f.message = head.into();
    }
    f.error = json_level(v).or((err.is_some() && !stack.is_empty()).then_some(true));
    let title = [f.kind.as_str(), f.message.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(": ");
    let sample = if stack.is_empty() { String::new() } else if stack.contains(&f.message) { stack.to_string() } else { format!("{title}\n{stack}") };
    (f, sample)
}

/// `{"exception":"[object] (Tipo(code: 0): msg at /app/Foo.php:12)`, como o Laravel escreve.
fn from_monolog(text: &str) -> Option<Found> {
    let mut parts = text.match_indices("[object] (").map(|(p, s)| &text[p + s.len()..]);
    let first = parts.next()?;
    let kind = clean_kind(first.split('(').next()?);
    let root = parts.last().and_then(|r| r.split('(').next()).map(clean_kind).unwrap_or_default();
    let head = text.lines().next().unwrap_or("");
    let message = head_message(head.split(" {\"").next().unwrap_or(head));
    let lines: Vec<&str> = text.lines().collect();
    let all = frames(&lines);
    // O lugar do `throw` vem antes dos quadros; a função dele é a do quadro 0.
    let thrown = first.lines().next().and_then(|l| l.rsplit_once(" at /")).and_then(|(_, p)| {
        let end = p.find([')', ' ', '"']).unwrap_or(p.len());
        path_line(&format!("/{}", &p[..end]))
    });
    let zero = lines.iter().find(|l| l.trim_start().starts_with("#0 ")).and_then(|l| l.split_once(": ")).map_or("", |x| x.1).split('(').next().unwrap_or("");
    let thrown = thrown.map(|(path, line)| Frame { path, line, func: zero.into() });
    let place = thrown.iter().chain(&all).find(|f| f.own()).or(thrown.as_ref()).cloned();
    Some(Found { kind, root, message, place, error: None })
}

fn analyse(text: &str) -> (Found, String) {
    let first = text.lines().next().unwrap_or("");
    let t = first.trim();
    if t.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<Value>(t) {
            if v.is_object() {
                return from_json(&v);
            }
        }
    }
    let lv = level(t);
    if let Some(mut f) = from_monolog(text) {
        f.error = Some(lv != Some(false));
        return (f, String::new());
    }
    let dated = time::leading(t, 0).map_or(t, |x| x.1);
    // PHP: "Fatal error:  Uncaught Tipo: msg in /app/a.php:3"
    if let Some((_, r)) = text.split_once("Uncaught ").filter(|_| lv != Some(false)) {
        let r = r.trim_start_matches("(in promise) ");
        if let Some((k, rest)) = leading_type(r).or_else(|| r.strip_prefix("Exception").map(|x| ("Exception", x))) {
            let line = rest.lines().next().unwrap_or("");
            let lines: Vec<&str> = text.lines().collect();
            let (message, thrown) = match line.rsplit_once(" in /") {
                Some((m, p)) => (m, path_line(&format!("/{p}"))),
                None => (line, None),
            };
            let all = frames(&lines);
            let thrown = thrown.map(|(path, line)| Frame { path, line, func: String::new() });
            let place = thrown.iter().chain(&all).find(|f| f.own()).or(thrown.as_ref()).or(all.first()).cloned();
            return (Found { kind: clean_kind(k), message: after_type(message), place, error: Some(true), ..Default::default() }, String::new());
        }
    }
    let mut f = from_stack(text);
    let head = head_message(first);
    if f.kind.is_empty() {
        if let Some((k, rest)) = leading_type(&head) {
            f.kind = clean_kind(k);
            f.message = after_type(rest);
        }
    }
    if f.kind.is_empty() && f.message.is_empty() {
        if let Some(m) = dated.strip_prefix("panic: ").or_else(|| dated.strip_prefix("fatal error: ")) {
            f.kind = "panic".into();
            f.message = m.into();
        } else if dated.starts_with("thread '") && dated.contains(" panicked at ") {
            f.kind = "panic".into();
            f.message = text.lines().nth(1).unwrap_or("").trim().into();
            f.place = dated.split_once(" panicked at ").and_then(|(_, p)| path_line(p.trim_end_matches(':'))).map(|(path, line)| Frame { path, line, func: String::new() });
        } else if let Some((_, m)) = t.split_once("Fatal error:").or_else(|| t.split_once("Parse error:")) {
            // "msg in /app/a.php on line 3"
            let (m, p) = m.rsplit_once(" in /").map_or((m, None), |(m, p)| (m, Some(p)));
            f.message = m.trim().into();
            f.place = p.and_then(|p| p.split_once(" on line ")).map(|(path, line)| Frame { path: format!("/{path}"), line: line.trim().into(), func: String::new() });
        }
    }
    if f.message.is_empty() {
        f.message = head;
    }
    let has_frames = text.lines().skip(1).any(|l| is_frame(l.trim()));
    f.error = Some(match lv {
        Some(l) => l,
        None => looks_error(t, has_frames) || (dated.len() < t.len() && looks_error(dated, has_frames)),
    });
    (f, String::new())
}

// Assinatura ---------------------------------------------------------------------------------------

/// O pedido, a consulta e o cliente mudam a cada vez: ficam só no exemplo.
fn trim_noise(m: &str) -> &str {
    let mut end = m.len();
    for mark in [" (Connection:", " (SQL:", ", client: ", " at character ", " {\"", "\n"] {
        if let Some(p) = m.find(mark).filter(|p| *p > 0) {
            end = end.min(p);
        }
    }
    m[..end].trim()
}

/// O que `hide` põe no lugar dos segredos. O grupo não pode depender do idioma do app.
const HIDDEN: [Msg; 4] =
    [msg!("[oculto]", "[hidden]"), msg!("[jwt oculto]", "[hidden jwt]"), msg!("[chave privada oculta]", "[hidden private key]"), msg!("[e-mail mascarado]", "[masked email]")];

fn placeholders(text: &str) -> String {
    let mut t = text.to_string();
    for p in HIDDEN.iter().flat_map(|m| [m.pt, m.en]) {
        if t.contains(p) {
            t = t.replace(p, "#");
        }
    }
    t
}

/// A mensagem sem o que muda de uma vez para a outra: números, datas, ids, IPs e valores.
fn normalize(message: &str) -> String {
    let text = placeholders(trim_noise(message));
    let chars: Vec<char> = text.chars().take(2000).collect();
    let mut out = String::new();
    let mut previous = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let before = i.checked_sub(1).map(|p| chars[p]);
        if matches!(c, '"' | '\'' | '`') && !before.is_some_and(char::is_alphanumeric) {
            if let Some(len) = chars[i + 1..].iter().take(300).position(|x| *x == c) {
                let inner: String = chars[i + 1..i + 1 + len].iter().collect();
                let varies = inner.chars().any(|x| x.is_ascii_digit() || " @/=?".contains(x)) || inner.chars().count() > 60 || inner == "#";
                out.push(c);
                out.push_str(if varies { "#" } else { &inner });
                out.push(c);
                i += len + 2;
                previous.clear();
                continue;
            }
        }
        if c.is_alphanumeric() || c == '_' {
            let mut j = i;
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_' || (chars[j] == '-' && chars.get(j + 1).is_some_and(|n| n.is_alphanumeric()))) {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            out.push_str(&variable(&word, &previous));
            previous = word.to_ascii_lowercase();
            i = j;
            continue;
        }
        if c.is_whitespace() {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
        i += 1;
    }
    // "#.#.#.#", "#, #, #" e "#:#" são um valor só.
    for sep in [".", ":", ", ", ",", "/", "-", " "] {
        let pair = format!("#{sep}#");
        while out.contains(&pair) {
            out = out.replace(&pair, "#");
        }
    }
    ssh::cut(out.trim(), MESSAGE_MAX)
}

fn variable(word: &str, previous: &str) -> String {
    let n = word.chars().filter(char::is_ascii_digit).count();
    if n == 0 {
        // "deadbeef..." só com letras é raro; um hash quase sempre tem dígito.
        return word.into();
    }
    if n == word.len() {
        let code = ["status", "code", "errno", "http", "sqlstate", "error", "exit", "signal"].contains(&previous);
        return if code && n <= 5 { word.into() } else { "#".into() };
    }
    let compact: String = word.chars().filter(|c| *c != '-').collect();
    let hex = compact.len() >= 8 && compact.trim_start_matches("0x").bytes().all(|b| b.is_ascii_hexdigit());
    if hex || word.starts_with("0x") || word.len() >= 20 {
        return "#".into();
    }
    if word.starts_with(|c: char| c.is_ascii_digit()) && previous != "sqlstate" {
        // 30s, 512MB, 2026-01-01
        let unit = word.trim_start_matches(|c: char| c.is_ascii_digit());
        return if unit.chars().all(char::is_alphabetic) && unit.len() <= 3 { format!("#{unit}") } else { "#".into() };
    }
    // req_8841, worker-12; "utf8", "s3" e "E11000" ficam como estão.
    match word.rfind(['-', '_']) {
        Some(p) if digits(&word[p + 1..]) => format!("{}#", &word[..=p]),
        _ if n >= 6 => word.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect::<String>().replace("##", "#"),
        _ => word.into(),
    }
}

fn hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// Esconde segredos e e-mails. É o que vem antes de gravar, avisar ou pedir à IA.
pub fn hide(text: &str) -> String {
    crate::sqlguard::mask_emails(&crate::remote::hide_secrets(text))
}

/// Como `hide`, já cortado: os segredos saem do texto inteiro, porque um corte no meio de um deles
/// deixaria a sobra passar.
fn hide_cut(text: &str, max: usize) -> String {
    let safe = crate::remote::hide_secrets(text);
    // O corte vem antes dos e-mails, que custam caro em texto grande; a palavra partida sai inteira.
    let short = if safe.chars().count() > max {
        let s: String = safe.chars().take(max).collect();
        format!("{}…", s.rsplit_once(char::is_whitespace).map_or("", |x| x.0))
    } else {
        safe
    };
    crate::sqlguard::mask_emails(&short)
}

fn event(lines: &[String], at: Option<i64>, source: &str) -> Option<Event> {
    let mut text = String::new();
    for l in lines {
        if text.len() > BLOCK_BYTES {
            break;
        }
        text.push_str(l);
        text.push('\n');
    }
    // Barato primeiro: a maior parte do log não é erro.
    let (raw, stack) = analyse(&text);
    if raw.error != Some(true) {
        return None;
    }
    let message = hide_cut(raw.message.trim(), 1500);
    let kind = hide_cut(&raw.kind, 120);
    let place = raw.place.as_ref().map(|p| hide_cut(&p.show(), 300)).unwrap_or_default();
    let sample = hide_cut(if stack.is_empty() { text.trim_end() } else { &stack }, SAMPLE_MAX);
    let own = raw.place.as_ref().filter(|p| p.own() || !raw.kind.is_empty()).map(|p| {
        let func = normalize(&p.func);
        if p.func.is_empty() { format!("{}:{}", p.path, p.line) } else { format!("{} {func}", p.path) }
    });
    let own = own.map(|o| placeholders(&hide(&o))).unwrap_or_default();
    let shape = normalize(&message);
    // Sem tipo nem lugar, o mesmo texto em outra fonte pode ser outra coisa.
    let origin = if kind.is_empty() && own.is_empty() { source } else { "" };
    let signature = hash(&[&kind, &raw.root, &shape, &own, origin]);
    let loose: String = if origin.is_empty() { String::new() } else { shape.split(' ').take(3).collect::<Vec<_>>().join(" ") };
    let family = hash(&["~", &kind, &raw.root, &own, &loose, origin]);
    let shown = ssh::cut(trim_noise(&message), MESSAGE_MAX);
    Some(Event { old: false, source: source.into(), at, kind, message: shown, place, sample, signature, family })
}

fn cleaned(lines: &[Line]) -> Vec<String> {
    lines.iter().map(|l| clean(&l.text)).collect()
}

/// Os erros de uma fonte. O começo sem cabeça (o resto de um erro já contado) é deixado de lado.
pub fn events(lines: &[Line], source: &str) -> Vec<Event> {
    let text = cleaned(lines);
    blocks(&text, &|i| lines[i].at)
        .into_iter()
        .filter(|(s, _)| {
            let t = text[*s].trim();
            !continues(&text[*s], t) || exception_line(t)
        })
        .filter_map(|(s, e)| event(&text[s..e], lines[s].at, source))
        .collect()
}

/// Onde começa o último bloco: ele pode estar pela metade.
pub fn last_block(lines: &[Line]) -> usize {
    blocks(&cleaned(lines), &|i| lines[i].at).last().map_or(0, |b| b.0)
}

#[cfg(test)]
#[path = "parse_tests.rs"]
mod tests;
