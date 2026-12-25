//! Onde e como os comandos rodam: direto no sistema (Windows ou Linux) ou numa distro do WSL.

use std::io::Write;
use std::process::{Child, Command, Stdio};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Runner {
    Native,
    Wsl(String),
}

/// Pasta de um projeto já resolvida para o runner que vai operá-la.
#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub runner: Runner,
    /// Caminho como o runner enxerga (ex.: /mnt/c/x ou C:\x).
    pub exec_dir: String,
    /// Caminho acessível pelo Windows, usado para verificar arquivos.
    pub host_dir: String,
}

pub(crate) fn command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null());
    crate::appimage::clean(&mut cmd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// As mensagens do próprio wsl.exe vêm em UTF-16; as dos programas Linux, em UTF-8.
pub(crate) fn decode(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes.iter().skip(1).step_by(2).filter(|b| **b == 0).count() > bytes.len() / 4 {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

impl Runner {
    pub fn build(&self, dir: Option<&str>, program: &str, args: &[&str]) -> Command {
        match self {
            Runner::Native => {
                let mut cmd = command(program);
                cmd.args(args);
                if let Some(d) = dir {
                    cmd.current_dir(d);
                }
                cmd
            }
            Runner::Wsl(distro) => {
                let mut cmd = command("wsl.exe");
                cmd.args(["-d", distro]);
                if let Some(d) = dir {
                    cmd.args(["--cd", d]);
                }
                // --exec evita o shell: os argumentos chegam intactos.
                cmd.arg("--exec").arg(program).args(args);
                cmd
            }
        }
    }

    /// Executa e devolve stdout; em caso de falha, devolve stderr como erro.
    pub fn run(&self, dir: Option<&str>, program: &str, args: &[&str]) -> Result<String, String> {
        self.run_with_input(dir, program, args, None)
    }

    /// Como `run`, escrevendo `input` na entrada padrão do programa.
    pub fn run_with_input(&self, dir: Option<&str>, program: &str, args: &[&str], input: Option<&str>) -> Result<String, String> {
        let failed = |e: std::io::Error| tr!("Não foi possível executar {program}: {e}", "Could not run {program}: {e}");
        let mut cmd = self.build(dir, program, args);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        if input.is_some() {
            cmd.stdin(Stdio::piped());
        }
        let mut child = cmd.spawn().map_err(failed)?;
        if let (Some(mut pipe), Some(text)) = (child.stdin.take(), input) {
            // Se o programa sair antes de ler, o erro dele é mais útil que o do pipe.
            let _ = pipe.write_all(text.as_bytes());
        }
        let out = child.wait_with_output().map_err(failed)?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let mut msg = decode(&out.stderr).trim().to_string();
        if msg.is_empty() {
            msg = decode(&out.stdout).trim().to_string();
        }
        Err(msg)
    }

    /// Junta stdout e stderr (o `docker compose logs` usa os dois).
    pub fn run_combined(&self, dir: Option<&str>, program: &str, args: &[&str]) -> Result<String, String> {
        let out = self
            .build(dir, program, args)
            .output()
            .map_err(|e| tr!("Não foi possível executar {program}: {e}", "Could not run {program}: {e}"))?;
        let text = decode(&out.stdout) + &decode(&out.stderr);
        if out.status.success() { Ok(text) } else { Err(text) }
    }

    /// Converte um caminho do Windows para o que o runner entende.
    pub fn translate(&self, host_path: &str) -> String {
        match self {
            Runner::Native => host_path.to_string(),
            Runner::Wsl(_) => windows_to_mnt(host_path).unwrap_or_else(|| host_path.to_string()),
        }
    }
}

fn windows_to_mnt(path: &str) -> Option<String> {
    let mut chars = path.chars();
    let drive = chars.next()?.to_ascii_lowercase();
    if !drive.is_ascii_alphabetic() || chars.next()? != ':' {
        return None;
    }
    let rest = chars.as_str().replace('\\', "/");
    Some(format!("/mnt/{drive}{}", rest.trim_end_matches('/')))
}

/// Separa `\\wsl$\Distro\a\b` ou `\\wsl.localhost\Distro\a\b` em (distro, /a/b).
pub(crate) fn parse_unc(path: &str) -> Option<(String, String)> {
    let p = path.replace('/', "\\");
    let lower = p.to_ascii_lowercase();
    let prefix = [r"\\wsl$\", r"\\wsl.localhost\"].into_iter().find(|x| lower.starts_with(x))?;
    let rest = &p[prefix.len()..];
    let (distro, tail) = rest.split_once('\\').unwrap_or((rest, ""));
    let linux = format!("/{}", tail.trim_end_matches('\\').replace('\\', "/"));
    Some((distro.to_string(), linux))
}

pub fn default_distro() -> Result<String, String> {
    let out = command("wsl.exe")
        .args(["--exec", "printenv", "WSL_DISTRO_NAME"])
        .output()
        .map_err(|e| tr!("WSL indisponível: {e}", "WSL unavailable: {e}"))?;
    let name = decode(&out.stdout).trim().to_string();
    if name.is_empty() { Err(ts!("Nenhuma distro do WSL encontrada", "No WSL distro found").into()) } else { Ok(name) }
}

/// Um processo parado dentro da distro. Termina sozinho se o app morrer, pois o pipe fecha.
pub fn hold_distro(distro: &str) -> std::io::Result<Child> {
    command("wsl.exe")
        .args(["-d", distro, "--exec", "cat"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

pub fn has_native_docker() -> bool {
    command("docker").arg("--version").output().is_ok_and(|o| o.status.success())
}

/// Interpreta o caminho digitado ou escolhido pelo usuário.
pub fn resolve(path: &str) -> Result<Location, String> {
    let path = path.trim();
    // No Linux não há WSL: tudo roda direto no sistema.
    if !cfg!(windows) {
        return resolve_unix(path, std::env::var("HOME").ok().as_deref());
    }
    if let Some((distro, linux)) = parse_unc(path) {
        let host_dir = unc(&distro, &linux);
        return Ok(Location { runner: Runner::Wsl(distro), exec_dir: linux, host_dir });
    }
    if path.starts_with('/') || path.starts_with('~') {
        let distro = default_distro()?;
        let runner = Runner::Wsl(distro.clone());
        let linux = match path.strip_prefix('~') {
            Some(rest) => runner.run(None, "printenv", &["HOME"])?.trim().to_string() + rest,
            None => path.to_string(),
        };
        let host_dir = unc(&distro, &linux);
        return Ok(Location { runner, exec_dir: linux, host_dir });
    }
    if windows_to_mnt(path).is_none() {
        return Err(ts!("Informe um caminho do Windows (C:\\...) ou do WSL (/home/... ou ~/...)", "Enter a Windows path (C:\\...) or a WSL path (/home/... or ~/...)").into());
    }
    let runner = if has_native_docker() { Runner::Native } else { Runner::Wsl(default_distro()?) };
    Ok(Location { exec_dir: runner.translate(path), runner, host_dir: path.to_string() })
}

fn resolve_unix(path: &str, home: Option<&str>) -> Result<Location, String> {
    let dir = match (path.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
        _ => path.to_string(),
    };
    if !dir.starts_with('/') {
        return Err(ts!("Informe um caminho completo (/home/... ou ~/...)", "Enter a full path (/home/... or ~/...)").into());
    }
    Ok(Location { runner: Runner::Native, exec_dir: dir.clone(), host_dir: dir })
}

fn unc(distro: &str, linux: &str) -> String {
    format!(r"\\wsl.localhost\{distro}{}", linux.replace('/', "\\"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converte_caminho_windows() {
        assert_eq!(windows_to_mnt(r"C:\Users\a\proj\").as_deref(), Some("/mnt/c/Users/a/proj"));
        assert_eq!(windows_to_mnt("/home/a"), None);
    }

    #[test]
    fn resolve_caminho_no_linux() {
        let at = |p| resolve_unix(p, Some("/home/a")).map(|l| (l.runner, l.host_dir));
        assert_eq!(at("~/proj").unwrap(), (Runner::Native, "/home/a/proj".to_string()));
        assert_eq!(at("/srv/x").unwrap().1, "/srv/x");
        assert!(at("proj").is_err());
        assert!(at("~outro/x").is_err());
    }

    #[test]
    fn interpreta_unc_do_wsl() {
        assert_eq!(
            parse_unc(r"\\wsl.localhost\Ubuntu\home\a\proj"),
            Some(("Ubuntu".into(), "/home/a/proj".into()))
        );
        assert_eq!(parse_unc(r"\\wsl$\Ubuntu\srv"), Some(("Ubuntu".into(), "/srv".into())));
        assert_eq!(parse_unc(r"C:\x"), None);
    }
}
