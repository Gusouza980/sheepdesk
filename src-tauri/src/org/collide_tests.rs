use super::*;
use crate::runner::{Location, Runner};
use std::fs;

fn side(number: Option<u64>, author: &str, branch: &str, base: &str, files: &[&str]) -> Side {
    Side { number, title: branch.into(), url: String::new(), author: author.into(), branch: branch.into(), mine: author == "eu", base: base.into(), files: files.iter().map(|f| f.to_string()).collect() }
}

#[test]
fn ruido_nao_e_colisao() {
    for yes in ["package-lock.json", "web/yarn.lock", "src-tauri/Cargo.lock", "locales/pt.json", "app/i18n/en.yml", "lang/pt/x.po", "dist/app.js", "a/__snapshots__/b.snap", "vendor/x/y.php", "x.min.js", "CHANGELOG.md"] {
        assert!(noise(yes), "{yes}");
    }
    // Código e configuração contam, mesmo dentro de uma pasta de traduções.
    for no in ["src/i18n/index.ts", "lang/parser.rs", "package.json", "tsconfig.json", "src/build.rs", "docs/lock.md", "locales", "src/distance/a.ts"] {
        assert!(!noise(no), "{no}");
    }
}

#[test]
fn pares_so_entre_pessoas_diferentes() {
    let sides = [
        side(Some(1), "ana", "a", "main", &["x", "y"]),
        side(Some(2), "Ana", "a2", "main", &["x"]),
        side(Some(3), "bia", "b", "main", &["x", "y", "z"]),
        side(Some(4), "caio", "c", "b", &["z"]),
        side(None, "eu", "d", "main", &["z"]),
        side(Some(6), "dora", "e", "main", &["w"]),
    ];
    let got: Vec<_> = pairs(&sides).into_iter().map(|p| (p.a.branch, p.b.branch, p.files)).collect();
    let f = |l: &[&str]| l.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        got,
        [
            // As da pessoa primeiro; depois, as com mais arquivos.
            ("b".to_string(), "d".to_string(), f(&["z"])),
            ("c".into(), "d".into(), f(&["z"])),
            ("a".into(), "b".into(), f(&["x", "y"])),
            ("a2".into(), "b".into(), f(&["x"])),
        ],
        "os PRs da mesma pessoa e o empilhado em outro ficam de fora"
    );
}

#[test]
fn o_trabalho_local_so_e_lido() {
    let dir = std::env::temp_dir().join(format!("sheepdesk-collide-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("origem/src")).unwrap();
    let run = |at: &str, args: &[&str]| Runner::Native.run(Some(dir.join(at).to_str().unwrap()), "git", &[&["-c", "user.name=T", "-c", "user.email=t@x", "-c", "commit.gpgsign=false"], args].concat()).unwrap();
    run("origem", &["init", "-q", "-b", "main"]);
    for f in ["src/a.rs", "src/b.rs", "src/ç d.rs", "outro.rs"] {
        fs::write(dir.join("origem").join(f), "1").unwrap();
    }
    fs::write(dir.join("origem/.gitignore"), "fora.log\n").unwrap();
    run("origem", &["add", "."]);
    run("origem", &["commit", "-qm", "um"]);
    run(".", &["clone", "-q", "origem", "aqui"]);
    // Um commit no servidor, já buscado, não é trabalho daqui.
    fs::write(dir.join("origem/outro.rs"), "2").unwrap();
    run("origem", &["commit", "-qam", "dois"]);
    run("aqui", &["fetch", "-q"]);

    run("aqui", &["switch", "-qc", "feat/x"]);
    fs::write(dir.join("aqui/src/a.rs"), "2").unwrap();
    run("aqui", &["commit", "-qam", "meu"]);
    fs::write(dir.join("aqui/src/ç d.rs"), "2").unwrap();
    fs::write(dir.join("aqui/novo.rs"), "2").unwrap();
    fs::write(dir.join("aqui/fora.log"), "2").unwrap();
    let before = run("aqui", &["status", "--porcelain"]);
    let text = dir.join("aqui").to_string_lossy().into_owned();
    let repo = crate::git::locate(&Location { runner: Runner::Native, exec_dir: text.clone(), host_dir: text }).unwrap().at_root().unwrap().unwrap();
    assert_eq!(repo.main_ref().as_deref(), Some("origin/main"));
    assert_eq!(repo.touched("origin/main").unwrap(), ["novo.rs", "src/a.rs", "src/ç d.rs"]);
    assert_eq!(run("aqui", &["status", "--porcelain"]), before);
    assert!(repo.touched("--output=x").is_err());
    let _ = fs::remove_dir_all(&dir);
}
