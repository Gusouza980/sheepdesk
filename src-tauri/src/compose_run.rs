//! Comandos com a saída transmitida enquanto rodam, e canceláveis: o `docker compose up` e os passos do
//! preparo do ambiente.

use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const CANCELLED: crate::i18n::Msg = msg!("Operação cancelada", "Operation canceled");

const MAX_LINE: usize = 16 * 1024;

/// Operações em andamento por projeto, com o sinal de cancelamento de cada uma.
#[derive(Clone, Default)]
pub struct Running(Arc<Mutex<HashMap<i64, Arc<AtomicBool>>>>);

impl Running {
    pub fn cancel(&self, id: i64) {
        if let Some(flag) = self.0.lock().unwrap().get(&id) {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

#[derive(Clone, Serialize)]
pub struct Progress {
    pub id: i64,
    pub lines: Vec<String>,
    pub running: bool,
}

/// Quebra em `\n` e `\r` (barras de progresso reescrevem a linha com `\r`).
fn read_lines(mut from: impl Read + Send + 'static, into: Arc<Mutex<Vec<String>>>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut line = Vec::new();
        let push = |line: &mut Vec<u8>| {
            let text = String::from_utf8_lossy(line).trim_end().to_string();
            if !text.is_empty() {
                into.lock().unwrap().push(text);
            }
            line.clear();
        };
        while let Ok(n @ 1..) = from.read(&mut buf) {
            for &b in &buf[..n] {
                if b == b'\n' || b == b'\r' {
                    push(&mut line);
                } else {
                    line.push(b);
                    // Uma linha sem fim não ocupa a memória toda.
                    if line.len() >= MAX_LINE {
                        push(&mut line);
                    }
                }
            }
        }
        push(&mut line);
    })
}

#[cfg(unix)]
fn signal(child: &Child, name: &str) {
    let _ = Command::new("kill").args([name, "--", &format!("-{}", child.id())]).stderr(Stdio::null()).status();
}

#[cfg(unix)]
fn stop(child: &mut Child) {
    // Primeiro como um Ctrl+C, para o compose cancelar o build; depois à força.
    signal(child, "-INT");
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(5) {
        if matches!(child.try_wait(), Ok(Some(_))) {
            // O que o shell pôs em segundo plano ignora o Ctrl+C.
            signal(child, "-TERM");
            std::thread::sleep(Duration::from_millis(300));
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    signal(child, "-KILL");
    let _ = child.wait();
}

#[cfg(windows)]
fn stop(child: &mut Child) {
    use std::os::windows::process::CommandExt;
    let _ = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &child.id().to_string()])
        .creation_flags(0x0800_0000)
        .status();
    let _ = child.wait();
}

pub fn run(
    running: &Running,
    id: i64,
    cmd: Command,
    input: Option<&str>,
    emit: impl Fn(Progress),
) -> Result<(), String> {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut map = running.0.lock().unwrap();
        if map.contains_key(&id) {
            return Err(ts!("Este projeto já está subindo. Espere terminar ou cancele.", "This project is already starting. Wait for it to finish or cancel it.").into());
        }
        map.insert(id, cancel.clone());
    }
    let result = stream(cmd, input, "Docker", &cancel, &|lines| emit(Progress { id, lines, running: true }));
    running.0.lock().unwrap().remove(&id);
    emit(Progress { id, lines: Vec::new(), running: false });
    result
}

/// Roda até o fim, ou até `cancel`. `emit` recebe a saída aos poucos; a primeira chamada, vazia, diz que
/// começou. Se falhar, o erro é o fim da saída.
pub fn stream(mut cmd: Command, input: Option<&str>, program: &str, cancel: &AtomicBool, emit: &dyn Fn(Vec<String>)) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().map_err(|e| tr!("Não foi possível executar o {program}: {e}", "Could not run {program}: {e}"))?;
    emit(Vec::new());
    if let (Some(mut pipe), Some(text)) = (child.stdin.take(), input.map(str::to_string)) {
        std::thread::spawn(move || {
            let _ = pipe.write_all(text.as_bytes());
        });
    }
    let fresh = Arc::new(Mutex::new(Vec::new()));
    let readers = [
        read_lines(child.stdout.take().unwrap(), fresh.clone()),
        read_lines(child.stderr.take().unwrap(), fresh.clone()),
    ];
    // O fim da saída vira a mensagem de erro, se o comando falhar.
    let mut tail: VecDeque<String> = VecDeque::new();
    let flush = |tail: &mut VecDeque<String>| {
        let lines = std::mem::take(&mut *fresh.lock().unwrap());
        if lines.is_empty() {
            return;
        }
        tail.extend(lines.iter().cloned());
        while tail.len() > 120 {
            tail.pop_front();
        }
        emit(lines);
    };
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if cancel.load(Ordering::Relaxed) {
            stop(&mut child);
            return Err(CANCELLED.into());
        }
        flush(&mut tail);
        std::thread::sleep(Duration::from_millis(250));
    };
    // Um processo deixado em segundo plano segura a saída aberta: o comando já terminou, e não se espera por ele.
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(2) && !readers.iter().all(|r| r.is_finished()) {
        std::thread::sleep(Duration::from_millis(20));
    }
    flush(&mut tail);
    if status.success() {
        return Ok(());
    }
    Err(Vec::from(tail).join("\n"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script]);
        cmd
    }

    #[test]
    fn transmite_a_saida_e_devolve_o_erro() {
        let seen = Mutex::new(Vec::new());
        let running = Running::default();
        let result = run(&running, 1, sh("echo um; echo dois >&2; exit 3"), None, |p| {
            seen.lock().unwrap().extend(p.lines)
        });
        let err = result.unwrap_err();
        assert!(err.contains("um") && err.contains("dois"));
        assert_eq!(seen.lock().unwrap().len(), 2);
        assert!(running.0.lock().unwrap().is_empty());
    }

    #[test]
    fn processo_em_segundo_plano_nao_segura_o_comando() {
        let since = Instant::now();
        let seen = Mutex::new(Vec::new());
        stream(sh("sleep 30 & echo pronto"), None, "sh", &AtomicBool::new(false), &|l| seen.lock().unwrap().extend(l)).unwrap();
        assert!(since.elapsed() < Duration::from_secs(10));
        assert_eq!(*seen.lock().unwrap(), ["pronto"]);
    }

    #[test]
    fn linha_sem_fim_e_partida() {
        let seen = Mutex::new(Vec::new());
        stream(sh("head -c 40000 /dev/zero | tr '\\0' x"), None, "sh", &AtomicBool::new(false), &|l| seen.lock().unwrap().extend(l)).unwrap();
        assert_eq!(seen.lock().unwrap().iter().map(String::len).collect::<Vec<_>>(), [MAX_LINE, MAX_LINE, 40000 - 2 * MAX_LINE]);
    }

    #[test]
    fn cancela_um_comando_demorado() {
        let running = Running::default();
        let other = running.clone();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            other.cancel(2);
        });
        let since = Instant::now();
        let result = run(&running, 2, sh("sleep 60"), None, |_| {});
        canceller.join().unwrap();
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert!(since.elapsed() < Duration::from_secs(15));
    }
}
