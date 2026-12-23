//! Logs dos containers acompanhados ao vivo.

use crate::{blocking, sail, App};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tauri::State;

/// Linhas acumuladas entre um envio e outro; numa enxurrada, as mais antigas caem.
const BATCH: usize = 2000;

static STREAMS: LazyLock<Mutex<HashMap<u32, Arc<AtomicBool>>>> = LazyLock::new(Default::default);
static NEXT: AtomicU32 = AtomicU32::new(1);

pub fn stop_all() {
    for stop in STREAMS.lock().unwrap().values() {
        stop.store(true, Ordering::Relaxed);
    }
}

/// Ao sair: espera os processos serem encerrados, senão ficariam rodando sozinhos.
pub fn shutdown() {
    stop_all();
    let started = Instant::now();
    while !STREAMS.lock().unwrap().is_empty() && started.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn read_lines(pipe: impl Read + Send + 'static, send: mpsc::Sender<String>) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(pipe);
        let mut line = Vec::new();
        loop {
            line.clear();
            // Um log sem quebra de linha não pode crescer sem limite na memória.
            match (&mut reader).take(64 * 1024).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']).to_string();
                    if send.send(text).is_err() {
                        break;
                    }
                }
            }
        }
    });
}

/// Roda o comando até ele acabar ou pedirem para parar. `None` avisa o fim.
fn pump(mut command: Command, stop: &AtomicBool, deliver: &dyn Fn(Option<Vec<String>>) -> bool) -> Result<(), String> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|e| tr!("Não foi possível ler os logs: {e}", "Could not read the logs: {e}"))?;
    let (send, lines) = mpsc::channel();
    read_lines(child.stdout.take().ok_or(ts!("sem saída", "no output"))?, send.clone());
    read_lines(child.stderr.take().ok_or(ts!("sem saída de erro", "no error output"))?, send);

    let mut batch = Vec::new();
    let mut sent = Instant::now();
    let finished = loop {
        if stop.load(Ordering::Relaxed) {
            break false;
        }
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => batch.push(line),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break true,
        }
        if !batch.is_empty() && sent.elapsed() >= Duration::from_millis(150) {
            batch.drain(..batch.len().saturating_sub(BATCH));
            sent = Instant::now();
            if !deliver(Some(std::mem::take(&mut batch))) {
                break false;
            }
        }
    };
    if finished {
        let _ = child.wait();
        batch.drain(..batch.len().saturating_sub(BATCH));
        if !batch.is_empty() {
            deliver(Some(batch));
        }
        deliver(None);
    } else {
        crate::ai::kill(&mut child);
    }
    Ok(())
}

/// As últimas linhas, de uma vez: serve para pedir a explicação de um erro.
#[tauri::command]
pub async fn logs_tail(app: State<'_, App>, id: i64, service: Option<String>) -> Result<String, String> {
    blocking(app, move |a| {
        let location = a.compose_location(id)?;
        let mut args = vec!["compose", "logs", "--no-color", "--tail", "200"];
        if let Some(service) = &service {
            if service.starts_with('-') {
                return Err(ts!("Serviço inválido", "Invalid service").into());
            }
            args.push(service);
        }
        let (program, args) = sail::docker(&sail::env(&location), &args);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        location.runner.run_combined(Some(&location.exec_dir), program, &args)
    })
    .await
}

/// Começa a acompanhar um serviço (ou todos, sem `service`) e devolve o número para parar.
#[tauri::command]
pub async fn logs_follow(
    app: State<'_, App>,
    id: i64,
    service: Option<String>,
    on_lines: Channel<Option<Vec<String>>>,
) -> Result<u32, String> {
    blocking(app, move |a| {
        let location = a.compose_location(id)?;
        let mut args = vec!["compose", "logs", "--no-color", "--timestamps", "--follow", "--tail", "500"];
        if let Some(service) = &service {
            if service.starts_with('-') {
                return Err(ts!("Serviço inválido", "Invalid service").into());
            }
            args.push(service);
        }
        let (program, args) = sail::docker(&sail::env(&location), &args);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let command = location.runner.build(Some(&location.exec_dir), program, &args);
        let stream = NEXT.fetch_add(1, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        STREAMS.lock().unwrap().insert(stream, stop.clone());
        std::thread::spawn(move || {
            if let Err(e) = pump(command, &stop, &|lines| on_lines.send(lines).is_ok()) {
                let _ = on_lines.send(Some(vec![e]));
                let _ = on_lines.send(None);
            }
            STREAMS.lock().unwrap().remove(&stream);
        });
        Ok(stream)
    })
    .await
}

#[tauri::command]
pub fn logs_stop(stream: u32) {
    if let Some(stop) = STREAMS.lock().unwrap().get(&stream) {
        stop.store(true, Ordering::Relaxed);
    }
}

/// Chamado quando a interface carrega: leituras de uma página anterior não têm mais dono.
#[tauri::command]
pub fn logs_stop_all() {
    stop_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repassa_as_linhas_e_para_quando_pedido() {
        let shell = |script: &str| {
            let (program, flag) = if cfg!(windows) { ("cmd", "/C") } else { ("sh", "-c") };
            crate::runner::Runner::Native.build(None, program, &[flag, script])
        };
        let got = Mutex::new(Vec::new());
        let ended = AtomicBool::new(false);
        let deliver = |lines: Option<Vec<String>>| {
            match lines {
                Some(lines) => got.lock().unwrap().extend(lines),
                None => ended.store(true, Ordering::Relaxed),
            }
            true
        };
        pump(shell("echo um&& echo dois"), &AtomicBool::new(false), &deliver).unwrap();
        assert_eq!(*got.lock().unwrap(), ["um", "dois"]);
        assert!(ended.load(Ordering::Relaxed));

        let started = Instant::now();
        let slow = if cfg!(windows) { "ping -n 20 127.0.0.1" } else { "sleep 20" };
        pump(shell(slow), &AtomicBool::new(true), &deliver).unwrap();
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
