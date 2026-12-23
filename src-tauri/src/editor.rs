//! Abre a pasta do projeto no VS Code ou no Cursor.

use crate::runner::{Location, Runner};
use serde::Serialize;
use std::path::{Component, Path, PathBuf};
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
    let (_, name, command, install) = EDITORS.iter().find(|e| e.0 == id).ok_or(ts!("Editor desconhecido", "Unknown editor"))?;
    let program = locate(command, install).ok_or_else(|| tr!("{name} não foi encontrado", "{name} was not found"))?;
    let mut cmd = Command::new(program);
    crate::appimage::clean(&mut cmd);
    cmd.args(args(location)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // sem janela de console
    }
    let mut child = cmd.spawn().map_err(|e| tr!("Não foi possível abrir o {name}: {e}", "Could not open {name}: {e}"))?;
    // Recolhe o processo do lançador quando ele terminar.
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn sanitize_rel_path(rel_path: &str) -> Result<String, String> {
    let normalized = rel_path.trim().replace('\\', "/");
    if normalized.is_empty() {
        return Err(ts!("Caminho do arquivo inválido.", "Invalid file path.").into());
    }
    let p = Path::new(&normalized);
    if p.is_absolute() {
        return Err(ts!("Informe um caminho relativo ao projeto.", "Enter a path relative to the project.").into());
    }
    let mut parts = Vec::new();
    for comp in p.components() {
        match comp {
            Component::Normal(seg) => parts.push(seg.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return Err(ts!("Caminho do arquivo inválido.", "Invalid file path.").into()),
        }
    }
    if parts.is_empty() {
        return Err(ts!("Caminho do arquivo inválido.", "Invalid file path.").into());
    }
    Ok(parts.join("/"))
}

fn file_goto_args(location: &Location, rel_path: &str, line: u32) -> Result<Vec<String>, String> {
    let clean = sanitize_rel_path(rel_path)?;
    let line = line.max(1);
    let windows_folder = location.host_dir.chars().nth(1) == Some(':');
    match &location.runner {
        Runner::Wsl(distro) if !windows_folder => {
            let base = location.exec_dir.trim_end_matches('/');
            Ok(vec![
                "--remote".into(),
                format!("wsl+{distro}"),
                "--goto".into(),
                format!("{base}/{clean}:{line}"),
            ])
        }
        _ => {
            let joined = Path::new(&location.host_dir).join(clean.replace('/', std::path::MAIN_SEPARATOR_STR));
            Ok(vec!["--goto".into(), format!("{}:{line}", joined.to_string_lossy())])
        }
    }
}

/// Abre um arquivo do projeto diretamente em uma linha específica no editor escolhido (ou primeiro disponível).
pub fn open_file_at(location: &Location, id: Option<&str>, rel_path: &str, line: u32) -> Result<(), String> {
    let chosen = match id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(wanted) => EDITORS
            .iter()
            .find(|e| e.0 == wanted)
            .ok_or_else(|| ts!("Editor desconhecido", "Unknown editor").to_string())
            .and_then(|&(eid, name, command, install)| {
                locate(command, install)
                    .map(|p| (eid, name, p))
                    .ok_or_else(|| tr!("{name} não foi encontrado", "{name} was not found"))
            })?,
        None => EDITORS
            .iter()
            .find_map(|&(eid, name, command, install)| locate(command, install).map(|p| (eid, name, p)))
            .ok_or_else(|| ts!("Nenhum editor compatível (Cursor ou VS Code) foi encontrado no PATH.", "No compatible editor (Cursor or VS Code) was found in the PATH.").to_string())?,
    };
    let mut cmd = Command::new(chosen.2);
    crate::appimage::clean(&mut cmd);
    cmd.args(file_goto_args(location, rel_path, line)?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| tr!("Não foi possível abrir o {}: {e}", "Could not open {}: {e}", chosen.1))?;
    std::thread::spawn(move || child.wait());
    let _ = chosen.0;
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

        let goto_linux = file_goto_args(&Location { runner: Runner::Native, exec_dir: "/srv/p".into(), host_dir: "/srv/p".into() }, "src/main.rs", 42).unwrap();
        assert_eq!(goto_linux[0], "--goto");
        assert!(goto_linux[1].ends_with("src/main.rs:42") || goto_linux[1].ends_with("src\\main.rs:42"));

        let goto_wsl = file_goto_args(&Location { runner: wsl(), exec_dir: "/home/a/p".into(), host_dir: r"\\wsl.localhost\U\home\a\p".into() }, "src/app.ts", 10).unwrap();
        assert_eq!(goto_wsl, ["--remote", "wsl+U", "--goto", "/home/a/p/src/app.ts:10"]);

        assert!(sanitize_rel_path("../secret").is_err());
        assert!(sanitize_rel_path("/etc/passwd").is_err());
    }
}
