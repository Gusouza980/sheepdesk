//! Gravar o microfone e transcrever. O áudio só existe na memória: entra nos programas pela entrada
//! padrão e some quando a transcrição termina.

use super::kit;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const RATE: usize = 16_000;
/// Um comando dura poucos segundos; isto segura um atalho preso.
pub const LONGEST: Duration = Duration::from_secs(30);
const PATIENCE: Duration = Duration::from_secs(25);
/// Abaixo disto, o microfone está mudo ou longe demais.
const SILENCE: f32 = 0.02;

/// O sistema escolhe o microfone: o que está como padrão nas configurações de som.
const RECORDERS: &[(&str, &[&str])] = &[
    ("arecord", &["-q", "-t", "raw", "-f", "S16_LE", "-r", "16000", "-c", "1"]),
    ("parecord", &["--raw", "--format=s16le", "--rate=16000", "--channels=1"]),
];

pub struct Recording {
    child: Child,
    sound: Arc<Mutex<Vec<u8>>>,
    reader: Option<std::thread::JoinHandle<()>>,
    pub since: Instant,
}

/// `level` recebe o volume (0 a 1) enquanto a pessoa fala; `full`, quando o tempo acaba ou o microfone cai.
pub fn record(level: impl Fn(f32) + Send + 'static, full: impl FnOnce() + Send + 'static) -> Result<Recording, String> {
    let mut started = None;
    for (program, args) in RECORDERS {
        if let Ok(child) = crate::runner::command(program).args(*args).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
            started = Some(child);
            break;
        }
    }
    let mut child = started.ok_or_else(|| ts!("Não achei o programa que grava o microfone. Instale o pacote alsa-utils.", "Could not find the program that records the microphone. Install the alsa-utils package.").to_string())?;
    let mut out = child.stdout.take().ok_or("stdout")?;
    let sound = Arc::new(Mutex::new(Vec::new()));
    let kept = sound.clone();
    let since = Instant::now();
    let reader = std::thread::spawn(move || {
        // Um décimo de segundo por vez.
        let mut block = vec![0u8; RATE / 10 * 2];
        while since.elapsed() < LONGEST {
            match out.read(&mut block) {
                Ok(n) if n > 0 => {
                    level(peak(&block[..n]));
                    kept.lock().unwrap().extend_from_slice(&block[..n]);
                }
                _ => break,
            }
        }
        full();
    });
    Ok(Recording { child, sound, reader: Some(reader), since })
}

impl Recording {
    pub fn finish(mut self) -> Vec<u8> {
        // O fim da última palavra ainda está a caminho.
        std::thread::sleep(Duration::from_millis(150));
        self.stop();
        std::mem::take(&mut *self.sound.lock().unwrap())
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.stop();
    }
}

fn peak(raw: &[u8]) -> f32 {
    raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0
}

pub fn silent(raw: &[u8]) -> bool {
    peak(raw) < SILENCE
}

pub fn wav(raw: &[u8]) -> Vec<u8> {
    let (size, rate) = (raw.len() as u32, RATE as u32);
    let mut out = Vec::with_capacity(raw.len() + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(size + 36).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 1] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    for v in [2u16, 16] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(raw);
    out
}

fn one(engine: &Path, program: &str, args: &[String], sound: &[u8]) -> Result<String, String> {
    let failed = |e: String| tr!("A transcrição falhou: {e}", "The transcription failed: {e}");
    let mut child = crate::runner::command(&engine.join(program).to_string_lossy())
        .args(args)
        .env("LD_LIBRARY_PATH", engine)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| failed(e.to_string()))?;
    let (mut to, mut from) = (child.stdin.take().ok_or("stdin")?, child.stdout.take().ok_or("stdout")?);
    std::thread::scope(|s| {
        s.spawn(move || {
            let _ = to.write_all(sound);
        });
        let text = s.spawn(move || {
            let mut raw = Vec::new();
            let _ = from.read_to_end(&mut raw);
            String::from_utf8_lossy(&raw).split_whitespace().collect::<Vec<_>>().join(" ")
        });
        let since = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if since.elapsed() < PATIENCE => std::thread::sleep(Duration::from_millis(15)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let text = text.join().unwrap_or_default();
        match status {
            Some(s) if s.success() => Ok(text),
            Some(s) => Err(failed(s.to_string())),
            None => Err(failed(ts!("demorou demais", "it took too long").into())),
        }
    })
}

/// As duas transcrições, na ordem Parakeet e Whisper. As opções são as da medição.
pub fn transcribe(data: &Path, raw: &[u8], hint: &str, lang: super::hear::Lang) -> Result<Vec<String>, String> {
    let dir = kit::folder(data);
    let engine = dir.join(kit::ENGINE.name);
    let sound = wav(raw);
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let model = |item: &kit::Item| dir.join(item.name).to_string_lossy().into_owned();
    // O Whisper espera 30 segundos de áudio; olhar só o trecho falado é o que o deixa rápido.
    let window = (raw.len() / 2 * 50 / RATE + 160).clamp(512, 1500);
    let text = |all: &[&str]| all.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut first = text(&["-m", &model(&kit::PARAKEET), "-np", "-f", "-", "-t"]);
    first.push((cores / 4).clamp(2, 4).to_string());
    let mut second = text(&["-m", &model(&kit::WHISPER), "-l", if lang == super::hear::Lang::En { "en" } else { "pt" }, "-nt", "-np", "-f", "-", "-of", "/dev/null", "--prompt", hint, "-ac", &window.to_string(), "-t"]);
    second.push((cores / 2).clamp(2, 6).to_string());
    let (a, b) = std::thread::scope(|s| {
        let a = s.spawn(|| one(&engine, "parakeet-cli", &first, &sound));
        let b = one(&engine, "whisper-cli", &second, &sound);
        (a.join().unwrap_or_else(|_| Err("parakeet".into())), b)
    });
    match (a, b) {
        (Err(e), Err(_)) => Err(e),
        // Com um só, a comparação nunca age na hora: o vazio conta como discordância.
        (a, b) => Ok(vec![a.unwrap_or_default(), b.unwrap_or_default()]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cabecalho_do_wav_e_volume() {
        let raw: Vec<u8> = [0i16, 16384, -16384].iter().flat_map(|s| s.to_le_bytes()).collect();
        let w = wav(&raw);
        assert_eq!((w.len(), &w[..4], &w[8..16], &w[36..40]), (50, b"RIFF".as_slice(), b"WAVEfmt ".as_slice(), b"data".as_slice()));
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 16_000);
        assert_eq!(peak(&raw), 0.5);
        assert!(!silent(&raw) && silent(&[0, 0, 10, 0]) && silent(&[]));
    }

    /// O caminho inteiro com gravações de verdade: `VOICE_DATA` (pasta de dados com a voz instalada),
    /// `VOICE_WAVS` (pasta), `VOICE_HEARD` (o JSON da medição) e `VOICE_OUT` (onde guardar o resultado).
    #[test]
    #[ignore]
    fn transcreve_gravacoes() {
        let var = |n: &str| std::env::var(n).unwrap();
        let mut all: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(var("VOICE_HEARD")).unwrap()).unwrap();
        let names: Vec<String> = serde_json::from_value(all["projects"].clone()).unwrap();
        let world = super::super::hear::World {
            projects: names.into_iter().enumerate().map(|(i, name)| super::super::hear::Project { id: i as i64, name, aliases: vec![] }).collect(),
            here: None,
            lang: Default::default(),
            tasks: vec![],
            timing: false,
            branches: Box::new(|_| vec![]),
            fixed: None,
        };
        let hint = super::super::hear::hint(&world);
        let mut times = Vec::new();
        for case in all["cases"].as_array_mut().unwrap() {
            let file = std::fs::read(Path::new(&var("VOICE_WAVS")).join(format!("{}.wav", case["id"].as_str().unwrap()))).unwrap();
            let since = Instant::now();
            case["heard"] = transcribe(Path::new(&var("VOICE_DATA")), &file[44..], &hint, world.lang).unwrap().into();
            times.push(since.elapsed().as_secs_f32());
        }
        times.sort_by(f32::total_cmp);
        println!("mediana {:.2} s, pior {:.2} s", times[times.len() / 2], times[times.len() - 1]);
        std::fs::write(var("VOICE_OUT"), all.to_string()).unwrap();
    }
}
