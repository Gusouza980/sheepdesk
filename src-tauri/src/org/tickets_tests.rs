use super::*;
use crate::runner::{Location, Runner};
use std::fs;

#[test]
fn onde_o_time_acompanha_as_tarefas() {
    let state = json!({ "tasks": [{ "project_id": null, "mode": "link", "url": "https://time.atlassian.net/x" }, { "project_id": "p", "mode": "issues", "url": "" }, { "project_id": "q", "mode": "link", "url": "javascript:alert(1)" }] });
    assert_eq!(place_of(&state, "p").mode, "issues", "o do projeto vence o da organização");
    assert_eq!(place_of(&state, "z").url, "https://time.atlassian.net/x");
    assert_eq!(place_of(&state, "q"), Where { mode: "issues".into(), url: String::new() }, "um endereço estranho não vira link");
    assert_eq!(place_of(&json!({}), "p").mode, "issues");
    for bad in ["http://x.com", "https://", "https://ana:senha@x.com", "https://x.com/a b", "https://x.com/\"><script>", "file:///etc/passwd", "https://-x"] {
        assert!(!link_ok(bad), "{bad}");
    }
}

#[test]
fn o_pr_ligado_e_o_que_diz_resolver() {
    assert!(closes("Fixes #12", 12) && closes("texto\n\ncloses: #12.", 12) && closes("RESOLVES  #12", 12));
    for no in ["ver #12", "fixes #123", "prefixes #12", "fixes#12", "fixes #1 #12", "fixes", "#12"] {
        assert!(!closes(no, 12), "{no}");
    }
    assert!(named("feat/12-login", 12) && named("12", 12) && named("issue-12", 12) && named("fix/issue-12-x", 12));
    for no in ["feat/123-x", "feat/login-12", "release-12", "12/x", "issue-123"] {
        assert!(!named(no, 12), "{no}");
    }
    // Acento antes da marca não quebra a leitura.
    assert!(!closes("não é #12", 12));
}

#[test]
fn so_cria_o_que_a_previa_mostrou() {
    let secret = concat!("Authorization: Bearer ", "abcdefghijklmnop", "qrstuvwxyz123456");
    let d = NewTask { project: "p".into(), title: "  Login\n quebrado ".into(), body: secret.into(), assignee: None };
    let (title, body, hidden, token) = drafted(&d).unwrap();
    assert!(title == "Login quebrado" && hidden && !body.contains("abcdefghijklmnop"), "{body}");
    for change in [|d: &mut NewTask| d.body.push_str("\noutra linha"), |d: &mut NewTask| d.assignee = Some("ana".into()), |d: &mut NewTask| d.project = "q".into()] {
        let mut other = d.clone();
        change(&mut other);
        assert_ne!(drafted(&other).unwrap().3, token);
    }
    assert!(drafted(&NewTask { title: " ".into(), ..d.clone() }).is_err() && drafted(&NewTask { title: "x".repeat(201), ..d }).is_err());
}

#[test]
fn comecar_nunca_perde_trabalho() {
    let dir = std::env::temp_dir().join(format!("sheepdesk-tickets-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("origem")).unwrap();
    let run = |at: &str, args: &[&str]| Runner::Native.run(Some(dir.join(at).to_str().unwrap()), "git", &[&["-c", "user.name=T", "-c", "user.email=t@x", "-c", "commit.gpgsign=false"], args].concat()).unwrap();
    run("origem", &["init", "-q", "-b", "main"]);
    fs::write(dir.join("origem/a.txt"), "1").unwrap();
    run("origem", &["add", "."]);
    run("origem", &["commit", "-qm", "um"]);
    run("origem", &["branch", "feat/9-do-colega"]);
    run(".", &["clone", "-q", "origem", "aqui"]);
    let text = dir.join("aqui").to_string_lossy().into_owned();
    let repo = crate::git::locate(&Location { runner: Runner::Native, exec_dir: text.clone(), host_dir: text }).unwrap().at_root().unwrap().unwrap();

    // Mais um commit no servidor: a branch nova tem de sair dele.
    fs::write(dir.join("origem/a.txt"), "2").unwrap();
    run("origem", &["commit", "-qam", "dois"]);

    fs::write(dir.join("aqui/a.txt"), "meu").unwrap();
    assert!(begin(&repo, "feat/1-x").is_err(), "com mudança sem commit não troca");
    assert_eq!(fs::read_to_string(dir.join("aqui/a.txt")).unwrap(), "meu");
    run("aqui", &["checkout", "-q", "a.txt"]);

    fs::write(dir.join("aqui/novo.txt"), "rascunho").unwrap();
    let done = begin(&repo, "feat/1-x").unwrap();
    assert_eq!((done.current.as_str(), done.base.as_str()), ("feat/1-x", "origin/main"));
    assert_eq!((fs::read_to_string(dir.join("aqui/a.txt")).unwrap(), fs::read_to_string(dir.join("aqui/novo.txt")).unwrap()), ("2".into(), "rascunho".into()));
    assert_eq!(repo.head().unwrap().upstream, None, "não fica ligada à principal");

    // Volta e começa de novo: troca para a que já existe, sem recriar.
    fs::write(dir.join("aqui/a.txt"), "3").unwrap();
    run("aqui", &["commit", "-qam", "trabalho"]);
    run("aqui", &["switch", "-q", "main"]);
    assert!(look(&repo, "feat/1-x").unwrap().exists);
    begin(&repo, "feat/1-x").unwrap();
    assert_eq!(fs::read_to_string(dir.join("aqui/a.txt")).unwrap(), "3");

    // A que um colega já enviou continua de onde ele parou.
    begin(&repo, "feat/9-do-colega").unwrap();
    assert!(run("aqui", &["branch", "-vv"]).contains("[origin/feat/9-do-colega"));

    run("aqui", &["switch", "-q", "--detach"]);
    assert!(begin(&repo, "feat/2-y").is_err(), "fora de uma branch, commits poderiam se perder");
    for bad in ["-f", "--orphan", "a..b", "HEAD~1"] {
        assert!(begin(&repo, bad).is_err(), "{bad}");
    }
    let _ = fs::remove_dir_all(&dir);
}
