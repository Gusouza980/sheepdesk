//! O que a voz precisa e não vai no instalador: o programa que transcreve (whisper.cpp) e dois modelos.
//! Tudo com endereço fixo e conferido pelo sha256 antes de ser usado.

use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Item {
    /// Nome no disco. O programa é uma pasta; os modelos, arquivos.
    pub name: &'static str,
    url: &'static str,
    size: u64,
    sha: &'static str,
}

pub const ENGINE: Item = Item {
    name: "whisper-1.9.2",
    url: "https://github.com/ggml-org/whisper.cpp/releases/download/v1.9.2/whisper-bin-ubuntu-x64.tar.gz",
    size: 9_497_583,
    sha: "46811a3ecf584307480a220b9ef5ff81b7b22dc41577cbc274ce3afc61f753b1",
};
pub const PARAKEET: Item = Item {
    name: "parakeet-v3-q4_k.bin",
    url: "https://huggingface.co/ggml-org/parakeet-GGUF/resolve/main/ggml-parakeet-tdt-0.6b-v3-q4_k.bin",
    size: 415_611_879,
    sha: "8b205b8b39c6535e153de6fb11c51db46125d45c4f16ba496fe41a0fe71b885e",
};
pub const WHISPER: Item = Item {
    name: "whisper-small-q5_1.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
    size: 190_085_487,
    sha: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
};
const ALL: [&Item; 3] = [&ENGINE, &WHISPER, &PARAKEET];

/// O programa pronto e a gravação só foram provados aqui.
pub fn supported() -> bool {
    cfg!(all(target_os = "linux", target_arch = "x86_64"))
}

pub fn folder(data: &Path) -> PathBuf {
    data.join("voice")
}

pub fn total() -> u64 {
    ALL.iter().map(|i| i.size).sum()
}

fn there(dir: &Path, item: &Item) -> bool {
    let path = dir.join(item.name);
    if item.name == ENGINE.name {
        return path.join("whisper-cli").is_file() && path.join("parakeet-cli").is_file();
    }
    fs::metadata(path).is_ok_and(|m| m.len() == item.size)
}

pub fn ready(data: &Path) -> bool {
    let dir = folder(data);
    ALL.iter().all(|i| there(&dir, i))
}

fn sha_of(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Baixa um arquivo, continuando de onde parou.
fn fetch(url: &str, size: u64, part: &Path, stop: &AtomicBool, seen: &dyn Fn(u64)) -> Result<(), String> {
    let failed = |e: String| tr!("O download parou: {e}. O que já veio fica guardado; tente de novo para continuar.", "The download stopped: {e}. What already arrived is kept; try again to continue.");
    let mut have = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    if have > size {
        let _ = fs::remove_file(part);
        have = 0;
    }
    if have == size {
        return Ok(());
    }
    let mut ask = crate::http::agent().get(url);
    if have > 0 {
        ask = ask.header("Range", format!("bytes={have}-"));
    }
    let mut answer = ask.call().map_err(|e| failed(e.to_string()))?;
    let more = match answer.status().as_u16() {
        206 => true,
        // O servidor ignorou o pedaço pedido: começa do zero.
        200 => {
            have = 0;
            false
        }
        code => return Err(failed(format!("HTTP {code}"))),
    };
    let mut file = fs::OpenOptions::new().create(true).write(true).append(more).truncate(!more).open(part).map_err(|e| e.to_string())?;
    let mut body = answer.body_mut().with_config().limit(size + 1).reader();
    let mut block = vec![0u8; 256 * 1024];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(String::new());
        }
        let n = body.read(&mut block).map_err(|e| failed(e.to_string()))?;
        if n == 0 {
            break;
        }
        file.write_all(&block[..n]).map_err(|e| e.to_string())?;
        have += n as u64;
        seen(have);
    }
    if have != size {
        return Err(failed(ts!("a conexão caiu", "the connection dropped").into()));
    }
    Ok(())
}

/// Confere e põe no lugar. O que não confere é apagado: nunca chega a rodar.
fn place(dir: &Path, item: &Item, part: &Path) -> Result<(), String> {
    if sha_of(part)? != item.sha {
        let _ = fs::remove_file(part);
        return Err(tr!("{} chegou diferente do esperado e foi descartado. Tente de novo.", "{} arrived different from what was expected and was discarded. Try again.", item.name));
    }
    let last = dir.join(item.name);
    if item.name != ENGINE.name {
        return fs::rename(part, last).map_err(|e| e.to_string());
    }
    let open = dir.join("abrindo");
    let _ = fs::remove_dir_all(&open);
    fs::create_dir_all(&open).map_err(|e| e.to_string())?;
    let done = crate::runner::command("tar").arg("-xzf").arg(part).arg("-C").arg(&open).args(["--strip-components=1", "--no-same-owner"]).output().map_err(|e| e.to_string())?;
    if !done.status.success() {
        let _ = fs::remove_dir_all(&open);
        return Err(tr!("Não consegui abrir o pacote da voz: {}", "Could not open the voice package: {}", String::from_utf8_lossy(&done.stderr).trim()));
    }
    let _ = fs::remove_dir_all(&last);
    fs::rename(&open, last).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(part);
    Ok(())
}

/// `seen` recebe quantos bytes do total já estão no disco. Erro vazio: a pessoa cancelou.
pub fn install(data: &Path, stop: &AtomicBool, seen: &dyn Fn(u64)) -> Result<(), String> {
    let dir = folder(data);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut before = 0;
    for item in ALL {
        if !there(&dir, item) {
            let part = dir.join(format!("{}.part", item.name));
            fetch(item.url, item.size, &part, stop, &|n| seen(before + n))?;
            place(&dir, item, &part)?;
        }
        before += item.size;
        seen(before);
    }
    Ok(())
}

pub fn remove(data: &Path) -> Result<(), String> {
    match fs::remove_dir_all(folder(data)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sheepdesk-voice-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Um servidor que entende `Range` e devolve sempre o mesmo conteúdo.
    fn server(body: &'static [u8], times: usize) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for _ in 0..times {
                let (mut s, _) = listener.accept().unwrap();
                let mut head = Vec::new();
                let mut b = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && s.read(&mut b).unwrap_or(0) > 0 {
                    head.push(b[0]);
                }
                let head = String::from_utf8_lossy(&head).to_lowercase();
                let from: usize = head.split("range: bytes=").nth(1).and_then(|t| t.split('-').next()?.parse().ok()).unwrap_or(0);
                let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
                let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len() - from);
                let _ = s.write_all(&body[from..]);
            }
        });
        url
    }

    #[test]
    fn download_continua_de_onde_parou() {
        let dir = temp("continua");
        let part = dir.join("x.part");
        fs::write(&part, b"0123").unwrap();
        let url = server(b"0123456789", 1);
        fetch(&url, 10, &part, &AtomicBool::new(false), &|_| {}).unwrap();
        assert_eq!(fs::read(&part).unwrap(), b"0123456789");
        // Já completo: nem pergunta ao servidor.
        fetch("http://127.0.0.1:1/x", 10, &part, &AtomicBool::new(false), &|_| {}).unwrap();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cancelar_guarda_o_pedaco_e_nao_e_erro() {
        let dir = temp("cancela");
        let part = dir.join("x.part");
        let url = server(b"0123456789", 1);
        assert_eq!(fetch(&url, 10, &part, &AtomicBool::new(true), &|_| {}), Err(String::new()));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn arquivo_diferente_do_esperado_e_descartado() {
        let dir = temp("confere");
        let part = dir.join("x.part");
        fs::write(&part, b"outro programa").unwrap();
        for item in ALL {
            fs::write(&part, b"outro programa").unwrap();
            assert!(place(&dir, item, &part).is_err());
            assert!(!part.exists() && !dir.join(item.name).exists());
        }
        let _ = fs::remove_dir_all(dir);
    }
}
