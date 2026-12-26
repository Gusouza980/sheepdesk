//! A cópia do bc-harness que o app usa, sempre no commit testado. Fica na pasta de dados do app e
//! não mexe no plugin que a pessoa talvez já tenha no Claude Code.

use crate::runner::{self, Runner};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::Duration;

pub const VERSION: &str = "0.3.2";
pub const SOURCE: &str = "https://github.com/beerandcodeteam/beer-and-code-harness.git";
pub const COMMIT: &str = "2d4db21ee6140ebfd88e8fbfa73583c691477c64";
/// De todos os arquivos daquele commit (ver `digest`).
pub const DIGEST: &str = "4cc137f4b3fc3368456c3aa68ddf792b6d521b36f95ad80a829597553c557092";

static INSTALLING: Mutex<()> = Mutex::new(());

pub fn dir(data: &Path) -> PathBuf {
    data.join("harness").join(&COMMIT[..12])
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            walk(root, &entry.path(), out)?;
        } else if kind.is_file() {
            let path = entry.path();
            let rel = path.strip_prefix(root).ok().and_then(Path::to_str).ok_or("name")?;
            out.push(rel.replace('\\', "/"));
        } else {
            return Err("link".into());
        }
    }
    Ok(())
}

#[cfg(unix)]
fn runs(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|m| m.permissions().mode() & 0o100 != 0)
}

#[cfg(not(unix))]
fn runs(_: &Path) -> bool {
    false
}

/// Nome, permissão de executar e conteúdo de cada arquivo: um a mais, a menos ou mudado aparece.
pub fn digest(root: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    walk(root, root, &mut files)?;
    files.sort();
    let mut all = Sha256::new();
    for rel in files {
        let path = root.join(&rel);
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        all.update(rel.as_bytes());
        all.update(b"\0");
        all.update(if runs(&path) { b"x" } else { b"-" });
        all.update(bytes.len().to_string().as_bytes());
        all.update(b"\0");
        all.update(bytes);
    }
    Ok(all.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copy {
    Missing,
    Changed,
    Ready,
}

pub fn state(dir: &Path, expected: &str) -> Copy {
    if !dir.is_dir() {
        return Copy::Missing;
    }
    if digest(dir).is_ok_and(|d| d == expected) { Copy::Ready } else { Copy::Changed }
}

/// A pasta do plugin, conferida agora. Uma cópia alterada nunca é usada.
pub fn verified(data: &Path) -> Result<PathBuf, String> {
    let dir = dir(data);
    match state(&dir, DIGEST) {
        Copy::Ready => Ok(dir),
        Copy::Missing => Err(ts!("O bc-harness ainda não foi baixado. Abra Preparar.", "bc-harness has not been downloaded yet. Open Set up.").into()),
        Copy::Changed => Err(ts!("A cópia do bc-harness foi alterada. Baixe de novo em Preparar.", "The bc-harness copy was changed. Download it again in Set up.").into()),
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<(), String> {
    let mut command = Runner::Native.build(Some(&dir.to_string_lossy()), "git", &["-c", "core.autocrlf=false", "-c", "core.hooksPath=/dev/null", "-c", "advice.detachedHead=false"]);
    command.args(args).env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let (ok, out, errors) = crate::ai::execute(command, "", Duration::from_secs(120), &AtomicBool::new(false), &mut |_| {})?;
    if ok { Ok(()) } else { Err(crate::ssh::cut(if errors.trim().is_empty() { out.trim() } else { errors.trim() }, 400)) }
}

/// Baixa só aquele commit, confere tudo e só então põe no lugar.
pub fn fetch(source: &str, commit: &str, expected: &str, dest: &Path) -> Result<(), String> {
    let _one = INSTALLING.lock().unwrap_or_else(|e| e.into_inner());
    if state(dest, expected) == Copy::Ready {
        return Ok(());
    }
    let base = dest.parent().ok_or("dest")?;
    std::fs::create_dir_all(base).map_err(|e| e.to_string())?;
    let temp = base.join(format!(".new-{}", crate::investigate::random_hex(6)));
    std::fs::create_dir(&temp).map_err(|e| e.to_string())?;
    let result = (|| {
        git(&temp, &["init", "-q"])?;
        git(&temp, &["fetch", "-q", "--depth", "1", source, commit]).map_err(|e| tr!("Não consegui baixar o bc-harness: {e}", "Could not download bc-harness: {e}"))?;
        git(&temp, &["checkout", "-q", "FETCH_HEAD"])?;
        std::fs::remove_dir_all(temp.join(".git")).map_err(|e| e.to_string())?;
        if digest(&temp)? != expected {
            return Err(ts!("O que foi baixado não é a versão testada do bc-harness, então não foi instalado.", "What was downloaded is not the tested bc-harness version, so it was not installed.").to_string());
        }
        if dest.exists() {
            std::fs::remove_dir_all(dest).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&temp, dest).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&temp);
    }
    result
}

/// O Docker 29 escreve "invalid IP" onde antes deixava vazio, nas redes sem gateway. O conferidor desta
/// versão do plugin toma isso por erro e reprova todo ambiente isolado. Só essa resposta é traduzida.
const DOCKER: &str = r#"#!/bin/bash
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
while IFS= read -r found; do
  [ "$(cd "$(dirname "$found")" && pwd)" = "$here" ] || { real="$found"; break; }
done < <(type -aP docker)
[ -n "$real" ] || { echo "docker: command not found" >&2; exit 127; }
[ "$1 $2" = "network inspect" ] || exec "$real" "$@"
out="$("$real" "$@")"; code=$?
printf '%s\n' "${out//invalid IP/}"
exit $code
"#;

/// A pasta que vai na frente do PATH ao preparar o ambiente isolado.
pub fn docker_dir(data: &Path) -> Result<PathBuf, String> {
    let dir = data.join("harness/docker");
    let write = || {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("docker"), DOCKER)?;
        #[cfg(unix)]
        std::fs::set_permissions(dir.join("docker"), std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
        Ok(())
    };
    write().map_err(|e: std::io::Error| e.to_string())?;
    Ok(dir)
}

/// A caixa do Claude Code precisa do bubblewrap (funcionando) e do socat.
pub fn sandbox() -> bool {
    let ok = |program: &str, args: &[&str]| {
        runner::command(program).args(args).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
    };
    cfg!(target_os = "linux") && ok("bwrap", &["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--unshare-pid", "true"]) && ok("socat", &["-V"])
}
