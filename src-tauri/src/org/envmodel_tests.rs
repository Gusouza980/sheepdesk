use super::*;
use crate::runner::Runner;
use std::fs;
use std::path::PathBuf;

fn lab(name: &str) -> (PathBuf, Location) {
    let dir = std::env::temp_dir().join(format!("sheepdesk-envmodel-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("proj")).unwrap();
    let text = dir.join("proj").to_string_lossy().into_owned();
    (dir, Location { runner: Runner::Native, exec_dir: text.clone(), host_dir: text })
}

fn val(list: &[(&str, &str)]) -> Vec<Value> {
    list.iter().map(|(n, v)| Value { name: n.to_string(), value: v.to_string() }).collect()
}

fn var(file: &str, name: &str, note: &str) -> Var {
    Var { file: file.into(), name: name.into(), note: note.into() }
}

/// (texto, aceito). O teste com banco confere que o banco responde igual.
pub const FILES: [(&str, bool); 22] = [
    (".env", true), ("api/.env", true), (".env.local", true), ("a/b/c/.env", true), ("prod.env", true), (".env.a.b", true),
    ("a/b/c/d/.env", false), ("../.env", false), ("a/../.env", false), ("/.env", false), ("a//.env", false), ("a\\.env", false), (".env/x", false), (".envrc", false), ("env", false),
    (".env.example", false), (".env.local.SAMPLE", false), (".git/.env", false), ("a./.env", false), ("", false), (".env.", false), (".env\n", false),
];
pub const NAMES: [(&str, bool); 14] = [
    ("DB_PASSWORD", true), ("_x", true), ("AWS_S3_BUCKET_NAME_2", true), ("next_public_url_do_site_v2", true),
    ("", false), ("2X", false), ("A=B", false), ("A B", false), ("A-B", false), ("DB\n", false), ("ÇA", false),
    ("AKIAIOSFODNN7EXAMPLE", false), ("ghp_16C7e42F292c6912E7710c838347Ae178B4a", false), (concat!("sk_", "live_4eC39HqLyjWDarjtT1zdp7dc"), false),
];
pub const NOTES: [(&str, bool); 15] = [
    ("", true), ("Peça ao líder do time.", true), ("Está em https://wiki.exemplo.com/segredos/api, no cofre", true), ("Porta do banco: 5432", true), ("e-mail: ana@exemplo.com", true),
    ("DB_PASSWORD=abc", false), ("postgres://app:senha@db/x", false), ("https://token@git.exemplo.com/x", false), ("ghp_16C7e42F292c6912E7710c838347Ae178B4a", false),
    ("550e8400-e29b-41d4-a716-446655440000", false), ("-----BEGIN RSA PRIVATE KEY", false), ("duas\nlinhas", false), ("tab\taqui", false), ("aGVsbG8gd29ybGQgaGVsbG8gMTIz", false), ("\u{7f}", false),
];

#[test]
fn o_modelo_so_aceita_nomes() {
    for (file, ok) in FILES { assert_eq!(safe_file(file), ok, "{file:?}"); }
    for (name, ok) in NAMES { assert_eq!(safe_name(name), ok, "{name:?}"); }
    for (note, ok) in NOTES { assert_eq!(safe_note(note), ok, "{note:?}"); }
    assert!(!safe_note(&"é".repeat(201)) && safe_note(&"é".repeat(200)));
    assert!(serde_json::from_str::<Var>(r#"{"file":".env","name":"A","note":"","value":"segredo"}"#).is_err(), "um campo de valor é erro");
    check(&[var(".env", "DB_PASSWORD", "Peça ao líder")]).unwrap();
    for bad in [var(".env", "DB_PASSWORD=abc", ""), var(".env", "DB_PASSWORD", "password: hunter2abc"), var("../.env", "A", ""), var(".env", "A", "x=1")] {
        assert!(check(std::slice::from_ref(&bad)).is_err(), "{bad:?}");
    }
    let err = check(&[var(".env", "ghp_16C7e42F292c6912E7710c838347Ae178B4a", "")]).unwrap_err();
    assert!(!err.contains("16C7e42F"), "o erro não repete a chave: {err}");
    // Colar um .env inteiro aproveita só os nomes.
    assert_eq!(names_in("# x\nDB_PASSWORD=super-secreta\nexport API_KEY='abc'\nDB_PASSWORD=2\nlixo\n"), ["DB_PASSWORD", "API_KEY"]);
}

#[test]
fn preenche_sem_sobrescrever_e_so_com_a_previa() {
    let (dir, at) = lab("preencher");
    let env = dir.join("proj/.env");
    fs::write(&env, "# meu\r\nDB_HOST=meu-host\r\nDB_PASSWORD=\r\nTOKEN= # peça\r\n").unwrap();
    let model = [var(".env", "DB_HOST", ""), var(".env", "DB_PASSWORD", "Peça ao líder"), var(".env", "NOVA", ""), var("api/.env", "X", "")];
    let seen = files(&at, &model);
    assert_eq!(seen.iter().map(|f| (f.file.as_str(), f.exists, f.missing.iter().map(|m| m.name.as_str()).collect::<Vec<_>>())).collect::<Vec<_>>(), [(".env", true, vec!["DB_PASSWORD", "NOVA"]), ("api/.env", false, vec!["X"])]);
    assert_eq!((seen[0].missing[0].note.as_str(), seen[0].git), ("Peça ao líder", "no_git"));

    let values = val(&[("DB_HOST", "outro"), ("DB_PASSWORD", "a b$c'd"), ("TOKEN", "t#1"), ("NOVA", "x"), ("VAZIA", "")]);
    let p = plan(&at, ".env", &values).unwrap();
    assert_eq!(p.kept, ["DB_HOST"]);
    assert_eq!(p.lines.iter().map(|l| (l.text.as_str(), l.how)).collect::<Vec<_>>(), [("DB_PASSWORD=\"a b\\$c'd\"", "filled"), ("TOKEN='t#1'", "filled"), ("NOVA=x", "new")]);
    assert!(fs::read_to_string(&env).unwrap().contains("DB_PASSWORD=\r\n"), "a prévia não grava");
    // Outra prévia, outro valor ou arquivo mudado no meio: nada é gravado.
    assert!(write(&at, ".env", &val(&[("NOVA", "y")]), &p.token).is_err());
    let before = fs::read_to_string(&env).unwrap();
    fs::write(&env, before.clone() + "A=1\r\n").unwrap();
    assert!(write(&at, ".env", &values, &p.token).is_err());
    fs::write(&env, &before).unwrap();
    write(&at, ".env", &values, &p.token).unwrap();
    assert_eq!(fs::read_to_string(&env).unwrap(), "# meu\r\nDB_HOST=meu-host\r\nDB_PASSWORD=\"a b\\$c'd\"\r\nTOKEN='t#1'\r\nNOVA=x\r\n");
    // Quebra de linha criaria outra variável; nome estranho também.
    assert!(plan(&at, ".env", &val(&[("NOVA2", "x\nLD_PRELOAD=/tmp/x")])).is_err());
    assert!(plan(&at, ".env", &val(&[("A B", "x")])).is_err());
    for bad in ["../fora.env", "/etc/x.env", "x/../../.env", "compose.yaml", ".env.example"] {
        assert!(plan(&at, bad, &val(&[("A", "x")])).is_err(), "{bad}");
    }
}

#[test]
fn arquivo_novo_parte_do_exemplo() {
    let (dir, at) = lab("exemplo");
    fs::write(dir.join("proj/.env.example"), "APP_ENV=local\nDB_PASSWORD=secret\nAPI_KEY=\n").unwrap();
    let model = [var(".env", "DB_PASSWORD", "")];
    let f = &files(&at, &model)[0];
    assert_eq!(f.missing.iter().map(|m| (m.name.as_str(), m.default.as_str())).collect::<Vec<_>>(), [("DB_PASSWORD", "secret"), ("API_KEY", "")]);
    let values = val(&[("DB_PASSWORD", "minha"), ("API_KEY", "k")]);
    let p = plan(&at, ".env", &values).unwrap();
    assert_eq!((p.creates, p.from.as_deref()), (true, Some(".env.example")));
    // Alguém criou o arquivo depois da prévia: ele fica.
    fs::write(dir.join("proj/.env"), "MEU=1\n").unwrap();
    assert!(write(&at, ".env", &values, &p.token).is_err());
    assert_eq!(fs::read_to_string(dir.join("proj/.env")).unwrap(), "MEU=1\n");
    fs::remove_file(dir.join("proj/.env")).unwrap();
    write(&at, ".env", &values, &p.token).unwrap();
    assert_eq!(fs::read_to_string(dir.join("proj/.env")).unwrap(), "APP_ENV=local\nDB_PASSWORD=minha\nAPI_KEY=k\n");
    assert!(files(&at, &model)[0].missing.is_empty());
}

#[cfg(unix)]
#[test]
fn nao_segue_link_simbolico() {
    let (dir, at) = lab("link");
    fs::create_dir_all(dir.join("fora")).unwrap();
    fs::write(dir.join("fora/alvo"), "A=\n").unwrap();
    std::os::unix::fs::symlink(dir.join("fora/alvo"), dir.join("proj/.env")).unwrap();
    std::os::unix::fs::symlink(dir.join("fora"), dir.join("proj/api")).unwrap();
    std::os::unix::fs::symlink(dir.join("fora/nao-existe"), dir.join("proj/.env.local")).unwrap();
    for file in [".env", "api/.env", ".env.local"] {
        assert!(plan(&at, file, &val(&[("A", "x")])).is_err(), "{file}");
        let state = files(&at, &[var(file, "A", "")]).into_iter().find(|f| f.file == file).unwrap();
        assert!(!state.problem.is_empty(), "{file}");
    }
    assert_eq!(fs::read_to_string(dir.join("fora/alvo")).unwrap(), "A=\n");
    assert_eq!(fs::read_dir(dir.join("fora")).unwrap().count(), 1);
}

#[test]
fn avisa_quando_o_git_guardaria_o_arquivo() {
    let (dir, at) = lab("git");
    let git = |args: &[&str]| at.runner.run(Some(&at.exec_dir), "git", args).unwrap();
    assert_eq!(git_state(&at, ".env"), "no_git");
    git(&["init", "-q"]);
    assert_eq!(git_state(&at, ".env"), "exposed");
    fs::write(dir.join("proj/.gitignore"), ".env\n").unwrap();
    assert_eq!((git_state(&at, ".env"), git_state(&at, ".env.local")), ("ignored", "exposed"));
    fs::write(dir.join("proj/.env"), "A=1\n").unwrap();
    git(&["add", "-f", ".env"]);
    assert_eq!(git_state(&at, ".env"), "tracked", "no .gitignore, mas já guardado");
}

#[test]
fn o_que_falta_do_modelo_sai_so_com_nomes() {
    let dir = std::env::temp_dir().join(format!("sheepdesk-lacking-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(".env"), "A=1\nB=\n").unwrap();
    let var = |file: &str, name: &str| Var { file: file.into(), name: name.into(), note: String::new() };
    let model = [var(".env", "A"), var(".env", "B"), var(".env", "C"), var("api/.env", "D"), var("../.env", "E")];
    let got = lacking(&dir, &model);
    assert_eq!(got, [(".env".to_string(), "B".to_string()), (".env".into(), "C".into()), ("api/.env".into(), "D".into())]);
    std::fs::remove_dir_all(&dir).unwrap();
}
