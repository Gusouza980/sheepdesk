use super::*;
use crate::ssh::tests::{confirmed, dials, fake_link, ssh_in, target, temp, wait};
use std::path::Path;

fn server(id: i64) -> Server {
    let t = target(id);
    Server { id, name: "vps".into(), host: t.host, port: t.port, user: t.user, key_path: t.key_path, log_dirs: vec!["/srv/app/logs".into()], ..Default::default() }
}

fn source(kind: &str, value: &str) -> LogSource {
    LogSource { kind: kind.into(), value: value.into(), pattern: String::new() }
}

/// O servidor de mentira: anota cada comando em `comandos` e responde com os arquivos da pasta.
fn op(dir: &Path) -> String {
    let d = dir.display();
    format!(
        r#"for last; do :; done
echo "$last" >> '{d}/comandos'
case "$last" in
  *"'ps'"*) cat '{d}/ps' ;;
  *"'logs'"*) cat '{d}/saida'; cat '{d}/erros' >&2 ;;
  *"'realpath'"*) cat '{d}/real' ;;
  *"'find'"*|*"'stat'"*) cat '{d}/lista' ;;
  *"'tail'"*) n=${{last#*\'+}}; n=${{n%%\'*}}; tail -c "+$n" '{d}/arquivo' ;;
  *"'journalctl'"*) cat '{d}/journal' ;;
esac"#
    )
}

fn commands(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("comandos")).unwrap_or_default().lines().map(str::to_string).collect()
}

/// Quantas vezes o programa `ssh` foi iniciado (o falso anota os argumentos de cada uma).
fn started(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("ssh.args")).unwrap_or_default().len()
}

#[test]
fn sem_conexao_aberta_nenhum_ssh_e_iniciado() {
    let dir = temp("erros-ssh");
    for (f, t) in [("ps", ""), ("saida", "2026-01-10T10:00:00.000000001Z ERROR a\n"), ("erros", "")] {
        std::fs::write(dir.join(f), t).unwrap();
    }
    let ssh = ssh_in(&dir, &fake_link(&dir, "", &op(&dir)), "", true);
    let s = server(41);
    confirmed(&ssh, &[41]);
    let all = [source("container", "web"), source("compose", "loja"), source("unit", "app.service"), source("file", "/srv/app/logs/a.log"), source("dir", "/srv/app/logs")];
    let try_all = |ssh: &Ssh| {
        for x in &all {
            let r = read(ssh, &s, x, &HashMap::new(), None, 0, 100);
            assert!(matches!(r, Err(Stop::Off(_))), "{x:?}: {r:?}");
        }
    };
    try_all(&ssh);
    assert_eq!((started(&dir), dials(&dir)), (0, 0), "nunca conectado: zero processos");

    // Conectado pela pessoa: lê pela conexão dela, sem abrir outra.
    ssh.connect(&s.target()).unwrap();
    let p = read(&ssh, &s, &all[0], &HashMap::new(), None, 0, 1_768_039_300).unwrap();
    assert_eq!((p.events.len(), dials(&dir)), (1, 1));

    // Caiu: para, e nada volta sozinho.
    std::fs::write(dir.join("cair"), "").unwrap();
    wait("queda", || !ssh.connected(&s.target()));
    let before = started(&dir);
    for _ in 0..5 {
        try_all(&ssh);
    }
    assert_eq!((started(&dir), dials(&dir)), (before, 1), "depois da queda: zero processos");

    // Desconectado pela pessoa: idem.
    std::fs::remove_file(dir.join("cair")).unwrap();
    ssh.connect(&s.target()).unwrap();
    ssh.close(&s.target(), crate::ssh::End::User);
    let before = started(&dir);
    try_all(&ssh);
    assert_eq!((started(&dir), dials(&dir)), (before, 2));

    // Pausado pelo disjuntor (o servidor não responde): idem, nem com a conexão pedida de novo.
    let mut ssh = ssh;
    ssh.ssh = fake_link(&dir, "echo 'ssh: connect to host x port 22: Connection timed out' >&2; exit 255", "");
    assert!(ssh.connect(&s.target()).is_err());
    assert_eq!(ssh.link(&s.target()).state, "pausado");
    let before = started(&dir);
    try_all(&ssh);
    assert_eq!(started(&dir), before);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn no_windows_nao_vigia_e_deixa_folga_para_a_pessoa() {
    let dir = temp("erros-folga");
    for (f, t) in [("saida", ""), ("erros", "")] {
        std::fs::write(dir.join(f), t).unwrap();
    }
    let bin = fake_link(&dir, "", &op(&dir));
    let s = server(42);
    let web = source("container", "web");
    let win = ssh_in(&dir, &bin, "", false);
    confirmed(&win, &[42]);
    assert!(matches!(read(&win, &s, &web, &HashMap::new(), None, 0, 100), Err(Stop::Off(e)) if e.contains("Windows")));
    assert_eq!(started(&dir), 0);

    let ssh = ssh_in(&dir, &bin, "", true);
    confirmed(&ssh, &[42]);
    ssh.connect(&s.target()).unwrap();
    // Metade do limite por minuto é o teto da vigilância; a outra metade é da pessoa.
    let mut done = 0;
    let end = loop {
        match read(&ssh, &s, &web, &HashMap::new(), None, 0, 100) {
            Ok(_) => done += 1,
            Err(e) => break e,
        }
    };
    assert_eq!((done, end), (crate::ssh::RATE_PER_MINUTE / 2, Stop::Busy));
    assert!(ssh.take_rate(42).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn le_compose_unidade_arquivo_e_pasta() {
    let dir = temp("erros-fontes");
    let put = |f: &str, t: &str| std::fs::write(dir.join(f), t).unwrap();
    put("ps", "{\"ID\":\"aaa111\",\"Names\":\"loja-web-1\",\"State\":\"running\",\"Labels\":\"com.docker.compose.service=web,x=y\"}\n{\"ID\":\"-rf\",\"Names\":\"x\",\"State\":\"running\",\"Labels\":\"\"}\n");
    put("saida", "2026-01-10T10:00:00.000000001Z INFO ok\n");
    put("erros", "2026-01-10T10:00:00.000000002Z TypeError: x\n2026-01-10T10:00:00.000000003Z     at a (/app/a.js:1:2)\n");
    put("journal", "2026-01-10T10:00:00+0000 vps app[1]: ERROR do servico\n");
    put("real", "/srv/app/logs/a.log\n/srv/app/logs\n");
    put("lista", "28 1768039200\n");
    put("arquivo", "ERROR no arquivo\nINFO segue\n");
    let ssh = ssh_in(&dir, &fake_link(&dir, "", &op(&dir)), "", true);
    let s = server(43);
    confirmed(&ssh, &[43, 44]);
    ssh.connect(&s.target()).unwrap();
    let now = 1_768_039_300;
    let go = |x: &LogSource, cur: &HashMap<String, String>, last| read(&ssh, &s, x, cur, last, 0, now).unwrap();

    let p = go(&source("compose", "loja"), &HashMap::new(), None);
    assert_eq!((p.events.len(), p.events[0].source.as_str(), p.events[0].kind.as_str()), (1, "compose:loja/web", "TypeError"));
    let logs: Vec<String> = commands(&dir).into_iter().filter(|c| c.contains("'logs'")).collect();
    assert_eq!(logs.len(), 1, "um id que vira opção é recusado");
    assert!(logs[0].ends_with("'--' 'aaa111'"), "{}", logs[0]);
    // De novo, com os pontos de leitura: nada a somar.
    let cur: HashMap<String, String> = p.cursors.into_iter().collect();
    let p = go(&source("compose", "loja"), &cur, Some(now));
    assert_eq!((p.events.len(), p.gap), (0, false));

    assert_eq!(go(&source("unit", "app.service"), &HashMap::new(), None).events[0].message, "do servico");

    let file = source("file", "/srv/app/logs/a.log");
    let p = go(&file, &HashMap::new(), None);
    assert_eq!(p.events[0].message, "no arquivo");
    let cur: HashMap<String, String> = p.cursors.into_iter().collect();
    // Sem mudança: confere tamanho e data, e nem lê.
    let n = commands(&dir).iter().filter(|c| c.contains("'tail'")).count();
    assert!(go(&file, &cur, Some(now)).events.is_empty());
    assert_eq!(commands(&dir).iter().filter(|c| c.contains("'tail'")).count(), n);
    put("arquivo", "ERROR no arquivo\nINFO segue\nERROR outro\n");
    put("lista", "40 1768039210\n");
    let p = go(&file, &cur, Some(now));
    assert_eq!((p.events.len(), p.gap), (1, false));
    assert_eq!(commands(&dir).iter().filter(|c| c.contains("'tail'")).count(), n + 1, "a marca e o texto novo vêm juntos");

    // O link aponta para fora: recusado antes de ler.
    put("real", "/etc/app.log\n/srv/app/logs\n");
    assert!(matches!(read(&ssh, &s, &file, &HashMap::new(), None, 0, now), Err(Stop::Failed(e)) if e.contains("fora da pasta")));

    // Outro cadastro: o primeiro já usou a sua metade do limite por minuto.
    let other = server(44);
    ssh.connect(&other.target()).unwrap();
    put("real", "/srv/app/logs\n");
    put("lista", "40 1768039210 /srv/app/logs/laravel.log\n9 1768039210 /srv/app/logs/tokens.log\n");
    let p = read(&ssh, &other, &source("dir", "/srv/app/logs"), &HashMap::new(), None, 0, now).unwrap();
    assert_eq!(p.events.len(), 2);
    assert_eq!(dials(&dir), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// A central não tem como abrir conexão: nenhum arquivo dela chama quem abre.
#[test]
fn nenhum_arquivo_da_central_sabe_conectar() {
    let files = [include_str!("mod.rs"), include_str!("remote.rs"), include_str!("follow.rs"), include_str!("local.rs"), include_str!("store.rs"), include_str!("parse.rs"), include_str!("../logdirs.rs")];
    for text in files {
        for bad in [concat!(".conn", "ect("), concat!(".sc", "an("), concat!("server_", "connect"), concat!("server_", "scan"), concat!("un", "block("), concat!("\"ssh", "\"")] {
            assert!(!text.contains(bad), "{bad}");
        }
    }
}
