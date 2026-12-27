use super::*;

fn file(path: &str, text: &str) -> File {
    File { path: path.into(), bytes: text.as_bytes().to_vec() }
}

fn package(files: Vec<File>) -> Package {
    Package { files, personal: vec![] }
}

#[test]
fn vai_e_volta_com_qualquer_arquivo_de_configuracao() {
    let sent = Package {
        files: vec![
            file(".env", "APP_PORT=8080\nTOKEN={{sheepdesk:API_TOKEN}}\n"),
            file("api/.env.local", ""),
            file("config/local.php", "<?php return ['token' => '{{sheepdesk:API_TOKEN}}'];"),
            file("appsettings.Development.json", "{}\r\n"),
            file("docker-compose.override.yml", "services: {}"),
            file(".npmrc", "registry=https://npm.exemplo.com"),
            File { path: "certs/teste.p12".into(), bytes: vec![0, 159, 146, 150, 0] },
        ],
        personal: vec![Personal { name: "API_TOKEN".into(), note: "Crie em Conta › Tokens".into() }],
    };
    let bytes = sent.encode().unwrap();
    assert_eq!(Package::decode(&bytes).unwrap(), sent);
    assert!(!format!("{sent:?}").contains("8080"), "o conteúdo não sai num texto de erro");
    // Cortado, com sobra ou de outro formato: o pacote inteiro é recusado.
    for cut in 0..bytes.len() {
        assert!(Package::decode(&bytes[..cut]).is_err(), "{cut}");
    }
    assert!(Package::decode(&[&bytes[..], b"x"].concat()).is_err());
    assert!(Package::decode(&[b"SDC2", &bytes[4..]].concat()).is_err());
}

/// Um pacote montado por quem não usa o app, já encriptado e assinado: passa pelas mesmas conferências.
#[test]
fn o_pacote_recebido_e_conferido_de_novo() {
    let raw = |manifest: &str, body: &[u8]| [MAGIC, &(manifest.len() as u32).to_be_bytes()[..], manifest.as_bytes(), body].concat();
    assert!(Package::decode(&raw(r#"{"files":[{"path":"a.json","size":2}],"personal":[]}"#, b"{}")).is_ok());
    for (manifest, body) in [
        (r#"{"files":[{"path":"../a.json","size":2}],"personal":[]}"#, &b"{}"[..]),
        (r#"{"files":[{"path":"/etc/cron.d/x","size":2}],"personal":[]}"#, b"{}"),
        (r#"{"files":[{"path":".git/hooks/pre-commit","size":2}],"personal":[]}"#, b"{}"),
        (r#"{"files":[{"path":"a.json","size":2,"mode":"755"}],"personal":[]}"#, b"{}"),
        (r#"{"files":[{"path":"a.json","size":2}],"personal":[{"name":"A","note":"","value":"x"}]}"#, b"{}"),
        (r#"{"files":[{"path":"a.json","size":99999999999}],"personal":[]}"#, b"{}"),
        (r#"{"files":[{"path":"a.json","size":-1}],"personal":[]}"#, b"{}"),
        (r#"{"files":[],"personal":[]}"#, b""),
        ("não é json", b""),
    ] {
        assert!(Package::decode(&raw(manifest, body)).is_err(), "{manifest}");
    }
    assert!(Package::decode(&[MAGIC, &u32::MAX.to_be_bytes()[..], b"{}"].concat()).is_err());
}

#[test]
fn recusa_o_que_sai_da_pasta_ou_e_de_cada_pessoa() {
    for good in [".env", "secrets/dev.json", "credentials.json", "a/b/c/x.pem", ".npmrc", ".vscode/tasks.json", "config/auth.php", ".aws/config"] {
        assert_eq!(refused(good), None, "{good}");
    }
    for bad in [
        "", ".", "..", "../x", "a/../../x", "/etc/passwd", "C:\\x", "C:/x", "a\\b", "a//b", "a/", ".git", ".git/config", ".GIT/hooks/x", "sub/.git/config", "a:stream", "nul", "COM1.txt", "x.", "x ", " x", "a\nb", "a\0b",
        "caf\u{e9}.json", "a\u{202e}b", "~/.bashrc", "node_modules/x/index.js", "id_rsa", ".ssh/config", "deploy/.SSH/known_hosts", "id_ed25519.pub", ".git-credentials", ".netrc",
    ] {
        assert!(refused(bad).is_some(), "{bad:?}");
    }
    assert!(package(vec![file("A.json", ""), file("a.json", "")]).check().is_err());
    assert!(package(vec![file("a", ""), file("a/b", "")]).check().is_err());
    assert!(package(vec![file("a.b", ""), file("a/b", "")]).check().is_ok());
}

#[test]
fn respeita_os_limites() {
    let big = |n: usize| File { path: "a.txt".into(), bytes: vec![b'x'; n] };
    assert!(package(vec![big(MAX_FILE)]).encode().is_ok());
    assert!(package(vec![big(MAX_FILE + 1)]).encode().is_err());
    let many = |n: usize, size: usize| package((0..n).map(|i| File { path: format!("f{i}.txt"), bytes: vec![b'x'; size] }).collect());
    assert!(many(MAX_FILES, 1).encode().is_ok() && many(MAX_FILES + 1, 1).encode().is_err());
    // O maior pacote, encriptado, cabe no que o banco aceita (4.400.000 bytes).
    let largest = many(4, MAX_FILE).encode().unwrap();
    assert!(largest.len() + MAX_MANIFEST + 28 < 4_400_000 && many(5, MAX_FILE).encode().is_err());
    assert!(package(vec![]).encode().is_err());
}

#[test]
fn valores_pessoais_e_marcadores_andam_juntos() {
    let with = |text: &str, names: &[&str]| Package { files: vec![file("a.json", text)], personal: names.iter().map(|n| Personal { name: n.to_string(), note: String::new() }).collect() }.check();
    assert!(with("{{sheepdesk:A}} {{sheepdesk:B}} {{sheepdesk:A}} {{outro}}", &["A", "B"]).is_ok());
    for (text, names) in [
        ("{{sheepdesk:A}}", &[][..]),
        ("nada", &["A"]),
        ("{{sheepdesk:A}}", &["A", "A"]),
        ("{{sheepdesk:A", &["A"]),
        ("{{sheepdesk:}}", &[]),
        ("{{sheepdesk:A B}}", &["A B"]),
        ("{{sheepdesk:A=1}}", &["A=1"]),
    ] {
        assert!(with(text, names).is_err(), "{text} {names:?}");
    }
    let noted = |note: String| Package { files: vec![file("a", "{{sheepdesk:A}}")], personal: vec![Personal { name: "A".into(), note }] }.check();
    assert!(noted("x".repeat(200)).is_ok() && noted("x".repeat(201)).is_err() && noted("a\nb".into()).is_err());
}

#[test]
fn avisa_o_que_pode_executar() {
    let why = |path: &str, text: &str| runs(&file(path, text));
    for tool in ["docker-compose.override.yml", "compose.yaml", ".vscode/tasks.json", ".VSCode/settings.json", "app/.npmrc", ".envrc", ".devcontainer/devcontainer.json", ".cargo/config.toml", ".pre-commit-config.yaml", "mise.toml"] {
        assert_eq!(why(tool, "x"), ["tool"], "{tool}");
    }
    for code in ["config/local.php", "vite.config.ts", "Makefile", "run", "package.json", "a.ps1"] {
        assert_eq!(why(code, "x"), ["code"], "{code}");
    }
    assert_eq!(why("dados.json", "#!/bin/sh"), ["code"]);
    assert_eq!(why("teste.pem", "#!/bin/sh"), ["code"]);
    for quiet in ["appsettings.Development.json", "config/app.yml", "certs/teste.pem", "certs/teste.p12", "LEIA.md"] {
        assert!(why(quiet, "x").is_empty(), "{quiet}");
    }
    assert!(why(".env", "APP_PORT=1\n# LD_PRELOAD=x\n").is_empty());
    assert_eq!(why("api/.env.local", "A=1\nexport NODE_OPTIONS=--require\nCOMPOSE_FILE=x\n"), ["variable:COMPOSE_FILE", "variable:NODE_OPTIONS"]);
}
