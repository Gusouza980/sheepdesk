//! Terminais (ConPTY no Windows, PTY no Linux) na pasta do projeto, no WSL ou num container.

use crate::runner::{Location, Runner};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tauri::ipc::{Channel, InvokeResponseBody};

#[derive(Debug, PartialEq)]
pub struct Spec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
}

fn is_windows_path(path: &str) -> bool {
    path.chars().nth(1) == Some(':')
}

/// Decide qual programa abrir. `shell`: "default" (o natural da pasta), "wsl" ou "container".
pub fn spec(
    location: &Location,
    shell: &str,
    service: Option<&str>,
    env: &[String],
    default_distro: impl FnOnce() -> Result<String, String>,
) -> Result<Spec, String> {
    let owned = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let wsl = |distro: &str, dir: &str, rest: &[&str]| {
        let mut args = owned(&["-d", distro, "--cd", dir]);
        args.extend(owned(rest));
        Spec { program: "wsl.exe".into(), args, cwd: None }
    };
    match shell {
        "container" => {
            let service = service.ok_or(ts!("Informe o serviço do container", "Enter the container service"))?;
            // Prefere bash e cai para sh nas imagens mínimas.
            let inside = "command -v bash >/dev/null && exec bash || exec sh";
            let exec = ["compose", "exec", service, "sh", "-c", inside];
            let (program, args) = crate::sail::docker(env, &exec);
            Ok(match &location.runner {
                Runner::Native => Spec { program: program.into(), args, cwd: Some(location.exec_dir.clone()) },
                Runner::Wsl(distro) => {
                    let mut rest = vec!["--exec", program];
                    rest.extend(args.iter().map(String::as_str));
                    wsl(distro, &location.exec_dir, &rest)
                }
            })
        }
        "default" if is_windows_path(&location.host_dir) => Ok(Spec {
            program: "powershell.exe".into(),
            args: owned(&["-NoLogo"]),
            cwd: Some(location.host_dir.clone()),
        }),
        "default" | "wsl" => match &location.runner {
            Runner::Wsl(distro) => Ok(wsl(distro, &location.exec_dir, &[])),
            Runner::Native if is_windows_path(&location.host_dir) => {
                let distro = default_distro()?;
                let dir = Runner::Wsl(distro.clone()).translate(&location.host_dir);
                Ok(wsl(&distro, &dir, &[]))
            }
            // Linux: o shell do usuário.
            Runner::Native => Ok(Spec {
                program: std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".into()),
                args: Vec::new(),
                cwd: Some(location.host_dir.clone()),
            }),
        },
        other => Err(tr!("Tipo de terminal desconhecido: {other}", "Unknown terminal type: {other}")),
    }
}

struct Session {
    /// O trabalho de IA que este terminal atende.
    work: Option<String>,
    master: Box<dyn MasterPty + Send>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

#[derive(Clone, Default)]
pub struct Terminals {
    sessions: Arc<Mutex<HashMap<u32, Session>>>,
    next: Arc<AtomicU32>,
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize { cols: cols.max(2), rows: rows.max(2), pixel_width: 0, pixel_height: 0 }
}

impl Terminals {
    /// A saída chega ao `output` como bytes; um `null` avisa que o processo terminou.
    pub fn open(&self, spec: Spec, work: Option<String>, cols: u16, rows: u16, output: Channel<InvokeResponseBody>) -> Result<u32, String> {
        let text = |e: &dyn std::fmt::Display| tr!("Não foi possível abrir o terminal: {e}", "Could not open the terminal: {e}");
        let pair = native_pty_system().openpty(size(cols, rows)).map_err(|e| text(&e))?;
        let mut cmd = CommandBuilder::new(&spec.program);
        cmd.args(&spec.args);
        for (name, value) in crate::appimage::env_overrides() {
            match value {
                Some(value) => cmd.env(name, value),
                None => cmd.env_remove(name),
            }
        }
        // Apps abertos pelo menu do Linux não herdam um TERM.
        if cfg!(unix) {
            cmd.env("TERM", "xterm-256color");
        }
        if let Some(dir) = &spec.cwd {
            cmd.cwd(dir);
        }
        let mut child = pair.slave.spawn_command(cmd).map_err(|e| text(&e))?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|e| text(&e))?;
        let writer = pair.master.take_writer().map_err(|e| text(&e))?;
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        self.sessions.lock().unwrap().insert(
            id,
            Session { work, writer: Arc::new(Mutex::new(writer)), killer: child.clone_killer(), master: pair.master },
        );

        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buffer) {
                if n == 0 || output.send(InvokeResponseBody::Raw(buffer[..n].to_vec())).is_err() {
                    break;
                }
            }
            let _ = output.send(InvokeResponseBody::Json("null".into()));
        });
        // No Windows a leitura só termina quando o ConPTY é fechado.
        let sessions = self.sessions.clone();
        std::thread::spawn(move || {
            let _ = child.wait();
            let finished = sessions.lock().unwrap().remove(&id);
            drop(finished);
        });
        Ok(id)
    }

    pub fn write(&self, id: u32, data: &str) -> Result<(), String> {
        let writer = self.sessions.lock().unwrap().get(&id).map(|s| s.writer.clone());
        let Some(writer) = writer else { return Ok(()) };
        let mut writer = writer.lock().unwrap();
        writer.write_all(data.as_bytes()).and_then(|_| writer.flush()).map_err(|e| e.to_string())
    }

    pub fn resize(&self, id: u32, cols: u16, rows: u16) {
        if let Some(s) = self.sessions.lock().unwrap().get(&id) {
            let _ = s.master.resize(size(cols, rows));
        }
    }

    pub fn close(&self, id: u32) {
        let session = self.sessions.lock().unwrap().remove(&id);
        if let Some(mut s) = session {
            let _ = s.killer.kill();
        }
    }

    pub fn close_all(&self) {
        let ids: Vec<u32> = self.sessions.lock().unwrap().keys().copied().collect();
        ids.into_iter().for_each(|id| self.close(id));
    }

    /// Os trabalhos com terminal aberto.
    pub fn works(&self) -> Vec<String> {
        self.sessions.lock().unwrap().values().filter_map(|s| s.work.clone()).collect()
    }

    pub fn any(&self) -> bool {
        !self.sessions.lock().unwrap().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location(runner: Runner, exec: &str, host: &str) -> Location {
        Location { runner, exec_dir: exec.into(), host_dir: host.into() }
    }

    #[test]
    fn escolhe_o_shell_de_cada_pasta() {
        let win = location(Runner::Wsl("U".into()), "/mnt/c/p", r"C:\p");
        let none = || Err("não usado".to_string());
        assert_eq!(spec(&win, "default", None, &[], none).unwrap().program, "powershell.exe");
        assert_eq!(spec(&win, "wsl", None, &[], none).unwrap().args, ["-d", "U", "--cd", "/mnt/c/p"]);
        let container = spec(&win, "container", Some("web"), &[], none).unwrap();
        assert_eq!(&container.args[4..9], ["--exec", "docker", "compose", "exec", "web"]);
        assert!(spec(&win, "container", None, &[], none).is_err());

        let native = location(Runner::Native, r"C:\p", r"C:\p");
        let distro = || Ok("D".to_string());
        assert_eq!(spec(&native, "wsl", None, &[], distro).unwrap().args, ["-d", "D", "--cd", "/mnt/c/p"]);

        let linux = location(Runner::Native, "/home/a/p", "/home/a/p");
        let shell = spec(&linux, "default", None, &[], none).unwrap();
        assert_eq!((shell.cwd.as_deref(), shell.args.len()), (Some("/home/a/p"), 0));
    }
}
