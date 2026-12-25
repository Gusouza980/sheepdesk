//! Leitura local: containers do compose e arquivos de log dentro da pasta do projeto.

use super::follow::{self, Entry, Output, Piece, Reader};
use crate::docker::{self, Container};
use crate::logdirs;
use crate::runner::{Location, Runner};
use crate::ssh;
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Por fluxo de cada container.
const MAX_BYTES: usize = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_FILES: usize = 8;
const MAX_LISTED: usize = 500;

/// Por que não deu para ler: o estado que a tela mostra e o detalhe.
#[derive(Clone, Debug, PartialEq)]
pub struct Fail(pub &'static str, pub String);

struct Captured {
    out: Output,
    ok: bool,
}

/// Roda com teto de bytes e de tempo: um Docker travado não pode prender a vigilância.
fn capture(mut cmd: Command, max: usize, timeout: Duration) -> Result<Captured, String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    fn drain(pipe: impl Read + Send + 'static, max: usize) -> std::sync::mpsc::Receiver<(Vec<u8>, bool)> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let mut pipe = pipe.take(max as u64 + 1);
            let _ = pipe.read_to_end(&mut buf);
            let over = buf.len() > max;
            buf.truncate(max);
            let _ = tx.send((buf, over));
        });
        rx
    }
    let pipes = (child.stdout.take(), child.stderr.take());
    let (Some(o), Some(e)) = pipes else { return Err("pipe".into()) };
    let (o, e) = (drain(o, max), drain(e, max));
    let end = Instant::now() + timeout;
    let mut got: [Option<(Vec<u8>, bool)>; 2] = [None, None];
    loop {
        for (slot, rx) in got.iter_mut().zip([&o, &e]) {
            if slot.is_none() {
                *slot = rx.try_recv().ok();
            }
        }
        // Um fluxo encheu: o processo ficaria preso escrevendo nele.
        let over = got.iter().flatten().any(|g| g.1);
        let done = got.iter().all(Option::is_some);
        if over || done || Instant::now() >= end {
            let status = if done && !over { child.wait().ok() } else { None };
            if status.is_none() {
                let _ = child.kill();
                let _ = child.wait();
                if !over {
                    return Err(ts!("O Docker demorou demais para responder.", "Docker took too long to respond.").into());
                }
            }
            for (slot, rx) in got.iter_mut().zip([&o, &e]) {
                if slot.is_none() {
                    *slot = rx.recv_timeout(Duration::from_secs(2)).ok();
                }
            }
            let [o, e] = got.map(|g| g.map(|g| crate::runner::decode(&g.0)).unwrap_or_default());
            return Ok(Captured { out: Output { stdout: o, stderr: e, cut: over }, ok: over || status.is_some_and(|s| s.success()) });
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Os containers, quando a tela não os leu há pouco.
pub fn list(runner: &Runner) -> Result<Vec<Container>, String> {
    if !awake(runner) {
        return Err(ts!("O WSL está parado.", "WSL is stopped.").into());
    }
    let args = docker::list_args();
    let c = capture(runner.build(None, "docker", &args.each_ref().map(String::as_str)), MAX_BYTES, TIMEOUT)?;
    if c.ok { Ok(docker::parse_list(&c.out.stdout)) } else { Err(ssh::cut(c.out.stderr.trim(), 300)) }
}

/// Uma distro parada ligaria só para ser vigiada: pergunta ao Windows, que não a acorda.
pub fn awake(runner: &Runner) -> bool {
    let Runner::Wsl(distro) = runner else { return true };
    let mut cmd = crate::runner::command("wsl.exe");
    cmd.args(["--list", "--running", "--quiet"]);
    capture(cmd, 64 * 1024, Duration::from_secs(10)).is_ok_and(|c| c.out.stdout.lines().any(|l| l.trim().eq_ignore_ascii_case(distro)))
}

/// Os containers do projeto, por serviço.
pub fn services<'a>(all: &'a [Container], location: &Location) -> BTreeMap<String, Vec<&'a Container>> {
    let mut out: BTreeMap<String, Vec<&Container>> = BTreeMap::new();
    for c in all.iter().filter(|c| docker::belongs_to(c, location) && !c.service.is_empty()) {
        out.entry(ssh::cut(&ssh::sanitize(&c.service), 80)).or_default().push(c);
    }
    out
}

pub fn read_service(runner: &Runner, source: &str, containers: &[&Container], known: bool, cursors: &HashMap<String, String>, now: i64) -> Result<Piece, Fail> {
    let mut piece = Piece::default();
    for c in containers {
        ssh::valid_container(&c.id).map_err(|e| Fail("failed", e))?;
        let running = matches!(c.state.as_str(), "running" | "restarting" | "paused");
        let run = |args: &[&str]| {
            let c = capture(runner.build(None, "docker", args), MAX_BYTES, TIMEOUT)?;
            if c.ok { Ok(c.out) } else { Err(ssh::cut(c.out.stderr.trim(), 300)) }
        };
        match follow::container(&c.id, source, known, running, cursors, now, &run) {
            Ok(p) => piece.add(p),
            // Recriado entre a lista e a leitura: o novo entra na próxima.
            Err(e) if e.contains("No such container") => {}
            Err(e) => return Err(Fail("failed", e)),
        }
    }
    Ok(piece)
}

// Arquivos -----------------------------------------------------------------------------------------

/// Um caminho de log dentro do projeto, como a pessoa escolheu: relativo, sem `..` e sem segredo.
pub fn clean_path(path: &str) -> Result<String, String> {
    let p = path.trim().replace('\\', "/");
    let p = p.trim_start_matches("./").trim_end_matches('/');
    let bad = p.is_empty() || p.len() > 300 || p.starts_with(['/', '-', '~']) || p.contains(':') || p.chars().any(char::is_control) || p.split('/').any(|x| x.is_empty() || x == ".." || x == "." || x.starts_with('-'));
    if bad {
        return Err(ts!("Escolha uma pasta ou um arquivo de log dentro da pasta do projeto.", "Choose a log folder or file inside the project folder.").into());
    }
    if ssh::secret_path(p) {
        return Err(ts!("Esse caminho parece guardar segredos e não é lido.", "This path seems to hold secrets and is not read.").into());
    }
    Ok(p.into())
}

/// O caminho real, que tem de continuar dentro do projeto mesmo passando por links.
fn real(root: &Path, path: &Path) -> Result<PathBuf, Fail> {
    let gone = |_| Fail("gone", ts!("A pasta ou o arquivo não existe mais.", "The folder or file no longer exists.").into());
    let base = root.canonicalize().map_err(|_| Fail("gone", ts!("A pasta do projeto não foi encontrada.", "The project folder was not found.").into()))?;
    let real = path.canonicalize().map_err(gone)?;
    let inside = real.strip_prefix(&base).ok().map(|r| r.to_string_lossy().replace('\\', "/"));
    match inside {
        Some(rel) if !rel.is_empty() && !ssh::secret_path(&rel) => Ok(real),
        _ => Err(Fail("failed", ts!("O caminho aponta para fora da pasta do projeto ou para um arquivo de segredo. Leitura recusada.", "The path points outside the project folder or to a secret file. Read refused.").into())),
    }
}

fn entry(name: &str, m: &std::fs::Metadata) -> Entry {
    let modified = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
    #[cfg(unix)]
    let key = {
        use std::os::unix::fs::MetadataExt;
        format!("{}:{}", m.dev(), m.ino())
    };
    #[cfg(not(unix))]
    let key = name.to_string();
    Entry { key, name: name.into(), size: m.len(), modified }
}

/// Os arquivos de log do caminho escolhido, e onde cada um está de verdade.
fn listing(root: &Path, path: &str) -> Result<Vec<(Entry, PathBuf)>, Fail> {
    let path = clean_path(path).map_err(|e| Fail("failed", e))?;
    let start = real(root, &root.join(&path))?;
    let mut out: Vec<(Entry, PathBuf)> = Vec::new();
    let add = |out: &mut Vec<(Entry, PathBuf)>, name: String, at: &Path| {
        if logdirs::default_kind(name.rsplit('/').next().unwrap_or(&name)) != Some(false) || ssh::secret_path(&name) {
            return;
        }
        let Ok(file) = real(root, at) else { return };
        if let Ok(m) = std::fs::metadata(&file) {
            let e = entry(&name, &m);
            // Um link `latest.log` para outro arquivo da mesma pasta não conta duas vezes.
            if m.is_file() && !out.iter().any(|(o, p)| o.key == e.key || *p == file) {
                out.push((e, file));
            }
        }
    };
    if start.is_file() {
        add(&mut out, path.rsplit('/').next().unwrap_or(&path).into(), &start);
        if out.is_empty() {
            return Err(Fail("failed", ts!("Só arquivos de log são lidos (.log, .txt, .out).", "Only log files are read (.log, .txt, .out).").into()));
        }
        // As cópias da rotação, ao lado: é nelas que fica o fim do que já foi lido.
        let (folder, base) = (start.parent().unwrap_or(root).to_path_buf(), start.file_name().unwrap_or_default().to_string_lossy().into_owned());
        for n in ["1", "2"] {
            add(&mut out, format!("{base}.{n}"), &folder.join(format!("{base}.{n}")));
        }
        return Ok(out);
    }
    let read = |dir: &Path| -> Result<Vec<(String, std::fs::DirEntry)>, Fail> {
        let all = std::fs::read_dir(dir).map_err(|e| Fail("failed", tr!("Não foi possível abrir a pasta: {e}", "Could not open the folder: {e}")))?;
        let mut all: Vec<_> = all.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e)).filter(|(n, _)| !n.starts_with(['.', '-'])).take(5000).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(all)
    };
    for (name, e) in read(&start)? {
        // Pastas por link não são seguidas.
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            for (sub, e) in read(&e.path()).unwrap_or_default() {
                add(&mut out, format!("{name}/{sub}"), &e.path());
            }
        } else {
            add(&mut out, name, &e.path());
        }
    }
    out.sort_by_key(|(e, _)| std::cmp::Reverse(e.modified));
    out.truncate(MAX_LISTED);
    Ok(out)
}

/// Abre sem seguir link e confere que é o mesmo arquivo da lista.
fn open(path: &Path, e: &Entry) -> Result<std::fs::File, String> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let changed = || ts!("O arquivo mudou durante a leitura.", "The file changed while it was being read.").to_string();
    let f = o.open(path).map_err(|e| e.to_string())?;
    let m = f.metadata().map_err(|e| e.to_string())?;
    if m.is_file() && entry(&e.name, &m).key == e.key { Ok(f) } else { Err(changed()) }
}

pub fn read_files(root: &Path, path: &str, source: &str, cursors: &HashMap<String, String>, last_read: Option<i64>, now: i64) -> Result<Piece, Fail> {
    use std::io::{Seek, SeekFrom};
    let all = listing(root, path)?;
    let entries: Vec<Entry> = all.iter().map(|(e, _)| e.clone()).collect();
    let read = |e: &Entry, from: u64, n: u64| {
        let path = all.iter().find(|(x, _)| x.key == e.key).map(|x| &x.1).ok_or("?")?;
        let mut f = open(path, e)?;
        f.seek(SeekFrom::Start(from)).map_err(|e| e.to_string())?;
        // O arquivo cresce enquanto é lido: só até o tamanho visto na lista.
        let mut buf = Vec::new();
        f.take(n.min(e.size.saturating_sub(from))).read_to_end(&mut buf).map_err(|e| e.to_string())?;
        Ok(buf)
    };
    follow::files(&entries, cursors, source, last_read, now, &Reader { read: &read, max_bytes: MAX_FILE_BYTES, max_files: MAX_FILES }).map_err(|e| Fail("failed", e))
}

/// Dá para vigiar este caminho? Conferido na hora de escolher.
pub fn check(root: &Path, path: &str) -> Result<(), Fail> {
    listing(root, path).map(|_| ())
}

/// Pastas de log comuns que existem no projeto.
pub fn suggestions(root: &Path) -> Vec<String> {
    ["storage/logs", "logs", "log", "var/log", "tmp/logs"].iter().filter(|p| root.join(p).is_dir() && real(root, &root.join(p)).is_ok()).map(|p| p.to_string()).collect()
}

#[cfg(test)]
#[path = "local_tests.rs"]
mod tests;
