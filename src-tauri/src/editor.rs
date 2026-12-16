//! Abre a pasta do projeto no VS Code ou no Cursor.

use crate::runner::{Location, Runner};
use serde::Serialize;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// (id, nome, comando, pasta de instalação no Windows)
const EDITORS: [(&str, &str, &str, &str); 2] = [
    ("cursor", "Cursor", "cursor", r"cursor\resources\app\bin"),
    ("code", "VS Code", "code", r"Microsoft VS Code\bin"),
];

#[derive(Serialize)]
pub struct Editor {
    pub id: &'static str,
    pub name: &'static str,
}

fn locate(command: &str, install: &str) -> Option<PathBuf> {
    let file = if cfg!(windows) { format!("{command}.cmd") } else { command.to_string() };
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let installed = cfg!(windows)
        .then(|| {
            [var("LOCALAPPDATA").map(|p| p.join("Programs")), var("ProgramFiles")]
                .into_iter()
                .flatten()
                .map(|base| base.join(install).join(&file))
                .find(|p| p.is_file())
        })
        .flatten();
    installed.or_else(|| {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|dir| dir.join(&file))
            // O Cursor também instala um `code`, que não é o VS Code.
            .find(|p| p.is_file() && !(command == "code" && p.to_string_lossy().to_lowercase().contains("cursor")))
    })
}

pub fn available() -> Vec<Editor> {
    EDITORS
        .iter()
        .filter(|(_, _, command, install)| locate(command, install).is_some())
        .map(|&(id, name, _, _)| Editor { id, name })
        .collect()
}

/// Pastas que só existem no Linux abrem pela conexão do editor com o WSL.
fn args(location: &Location) -> Vec<String> {
    let windows_folder = location.host_dir.chars().nth(1) == Some(':');
    match &location.runner {
        Runner::Wsl(distro) if !windows_folder => {
            vec!["--remote".into(), format!("wsl+{distro}"), location.exec_dir.clone()]
        }
        _ => vec![location.host_dir.clone()],
    }
}

pub fn open(location: &Location, id: &str) -> Result<(), String> {
    let (_, name, command, install) = EDITORS.iter().find(|e| e.0 == id).ok_or("Editor desconhecido")?;
    let program = locate(command, install).ok_or_else(|| format!("{name} não foi encontrado"))?;
    let mut cmd = Command::new(program);
    crate::appimage::clean(&mut cmd);
    cmd.args(args(location)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // sem janela de console
    }
    let mut child = cmd.spawn().map_err(|e| format!("Não foi possível abrir o {name}: {e}"))?;
    // Recolhe o processo do lançador quando ele terminar.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escolhe_como_abrir_cada_pasta() {
        let at = |runner, exec: &str, host: &str| args(&Location { runner, exec_dir: exec.into(), host_dir: host.into() });
        let wsl = || Runner::Wsl("U".into());
        assert_eq!(at(wsl(), "/home/a/p", r"\\wsl.localhost\U\home\a\p"), ["--remote", "wsl+U", "/home/a/p"]);
        assert_eq!(at(wsl(), "/mnt/c/p", r"C:\p"), [r"C:\p"]);
        assert_eq!(at(Runner::Native, "/srv/p", "/srv/p"), ["/srv/p"]);
    }
}
