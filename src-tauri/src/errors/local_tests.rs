use super::*;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sheepdesk-erros-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

#[test]
fn caminhos_escolhidos() {
    assert_eq!(clean_path("./storage/logs/").unwrap(), "storage/logs");
    for bad in ["", ".", "/var/log", "../logs", "a/../../b", "-rf", "logs/-x", "~/logs", "C:\\logs", ".env", "secrets", ".git/logs", "a\nb"] {
        assert!(clean_path(bad).is_err(), "{bad:?}");
    }
}

#[cfg(unix)]
#[test]
fn nada_fora_do_projeto_nem_segredo_e_lido() {
    let dir = temp("links");
    let (root, out) = (dir.join("app"), dir.join("fora"));
    std::fs::create_dir_all(root.join("logs/sub")).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("alheio.log"), "ERROR fora\n").unwrap();
    std::fs::write(root.join("logs/app.log"), "ERROR dentro\n").unwrap();
    std::fs::write(root.join("logs/sub/w.log"), "ERROR sub\n").unwrap();
    std::fs::write(root.join("logs/tokens.log"), "ERROR segredo\n").unwrap();
    std::fs::write(root.join("logs/.oculto.log"), "ERROR oculto\n").unwrap();
    std::fs::write(root.join("logs/dump.sql"), "ERROR sql\n").unwrap();
    std::fs::write(root.join(".env"), "ERROR env\n").unwrap();
    let link = |to: &Path, at: &str| std::os::unix::fs::symlink(to, root.join(at)).unwrap();
    link(&out.join("alheio.log"), "logs/link.log");
    link(&root.join(".env"), "logs/env.log");
    link(&root.join("logs/app.log"), "logs/latest.log");
    link(&out, "logs/pasta");
    link(&out, "logs-fora");
    let c = std::ffi::CString::new(root.join("logs/cano.log").to_string_lossy().as_bytes()).unwrap();
    #[cfg(target_os = "linux")]
    unsafe {
        libc::mkfifo(c.as_ptr(), 0o600);
    }
    let _ = c;

    let names = |p: &str| listing(&root, p).map(|l| l.into_iter().map(|x| x.0.name).collect::<std::collections::BTreeSet<_>>());
    assert_eq!(names("logs").unwrap(), ["app.log".to_string(), "sub/w.log".into()].into());
    let p = read_files(&root, "logs", "file:logs", &HashMap::new(), None, crate::now() + 10).unwrap();
    assert_eq!(p.events.iter().map(|e| e.message.as_str()).collect::<std::collections::BTreeSet<_>>(), ["dentro", "sub"].into());
    for bad in ["logs-fora", "logs/link.log", "logs/env.log", "logs/nao-existe", "logs/dump.sql"] {
        assert!(read_files(&root, bad, "x", &HashMap::new(), None, 0).is_err(), "{bad}");
    }
    assert_eq!(names("logs/nao-existe").unwrap_err().0, "gone");
    std::fs::create_dir_all(root.join("storage/logs")).unwrap();
    assert_eq!(suggestions(&root), ["storage/logs", "logs"]);
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn rotacao_de_verdade_no_disco() {
    use std::io::Write;
    let root = temp("rotacao");
    std::fs::create_dir_all(root.join("logs")).unwrap();
    let file = root.join("logs/app.log");
    let say = |t: &str| std::fs::OpenOptions::new().append(true).create(true).open(&file).unwrap().write_all(format!("ERROR {t}\n").as_bytes()).unwrap();
    let mut cur = HashMap::new();
    let mut pass = |path: &str, last| {
        let p = read_files(&root, path, "f", &cur, last, crate::now() + 10).unwrap();
        cur.extend(p.cursors.iter().cloned());
        let mut m: Vec<String> = p.events.into_iter().map(|e| e.message).collect();
        m.sort();
        (m, p.gap)
    };
    say("a");
    assert_eq!(pass("logs/app.log", None).0, ["a"]);
    say("b");
    std::fs::rename(&file, root.join("logs/app.log.1")).unwrap();
    say("c");
    assert_eq!(pass("logs/app.log", Some(crate::now())), (vec!["b".to_string(), "c".into()], false));
    assert_eq!(pass("logs/app.log", Some(crate::now())).0.len(), 0);
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn captura_tem_teto_e_prazo() {
    let sh = |s: &str| {
        let mut c = Command::new("sh");
        c.args(["-c", s]);
        c
    };
    let c = capture(sh("echo a; echo b >&2"), 100, TIMEOUT).unwrap();
    assert!(c.ok && c.out.stdout == "a\n" && c.out.stderr == "b\n" && !c.out.cut);
    let start = Instant::now();
    let c = capture(sh("echo b >&2; yes"), 1000, TIMEOUT).unwrap();
    assert!(c.out.cut && c.out.stdout.len() == 1000 && c.ok);
    assert!(capture(sh("exec sleep 20"), 1000, Duration::from_millis(200)).is_err());
    assert!(start.elapsed() < Duration::from_secs(8));
}
