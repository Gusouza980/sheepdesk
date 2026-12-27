use super::*;

fn db() -> Connection {
    let db = crate::db::open(std::path::Path::new(":memory:")).unwrap();
    for (title, notes) in [("Filtrar", "por data"), ("Filtrar por data", ""), ("Tudo", "a e b"), ("Outra", "")] {
        tasks::add(&db, 1, title, notes, None).unwrap();
    }
    db
}

fn group(db: &Connection) -> Group {
    groups(db, std::path::Path::new("/nao-existe"), &[1, 2, 3]).unwrap().remove(0)
}

fn keep(db: &Connection, answer: &str) {
    let g = group(db);
    for (i, (id, f)) in parse(answer, &g).unwrap().iter().enumerate() {
        let t = g.tasks.iter().find(|t| t.id == *id).unwrap();
        save(db, (t.id, &t.title, &t.notes), i as i64 * 10, f, 5).unwrap();
    }
}

fn get(db: &Connection, id: i64) -> Option<tasks::Task> {
    tasks::list(db).unwrap().into_iter().find(|t| t.id == id)
}

const ANSWER: &str = r#"Pronto: {"tasks":[
 {"id":1,"state":"unclear","why":"x","questions":["Qual data?"],"notes":"Filtrar pela data"},
 {"id":2,"state":"duplicate","same_as":1,"notes":"n"},
 {"id":3,"state":"big","parts":[{"title":"Fazer a","notes":"na"},{"title":"Fazer b","notes":"nb"}]},
 {"id":99,"state":"done","evidence":["a.rs:1"]}],"order":[3,1,2]}"#;

#[test]
fn so_vale_o_que_foi_pedido_e_tem_prova() {
    let db = db();
    let g = group(&db);
    assert_eq!(g.others, [(4, "Outra".to_string())]);
    let ids: Vec<i64> = parse(ANSWER, &g).unwrap().iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, [3, 1, 2]);
    let weak = parse(r#"{"tasks":[{"id":1,"state":"done"},{"id":2,"state":"duplicate","same_as":77},{"id":3,"state":"apagar","questions":["?"]}]}"#, &g).unwrap();
    assert_eq!(weak.iter().map(|(_, f)| f.state.as_str()).collect::<Vec<_>>(), ["ready", "ready", "unclear"]);
    let both = parse(r#"{"tasks":[{"id":1,"state":"duplicate","same_as":2},{"id":2,"state":"duplicate","same_as":1}]}"#, &g).unwrap();
    assert_eq!(both.iter().map(|(_, f)| f.state.as_str()).collect::<Vec<_>>(), ["duplicate", "ready"]);
    assert!(parse("não sei", &g).is_none());
}

#[test]
fn nada_muda_sem_aceitar_e_texto_mudado_nao_vale() {
    let mut db = db();
    keep(&db, ANSWER);
    assert_eq!(get(&db, 1).unwrap().notes, "por data");
    apply(&mut db, 1, Choice::Describe { notes: " Filtrar pela data de criação ".into() }, 9).unwrap();
    assert_eq!(get(&db, 1).unwrap().notes, "Filtrar pela data de criação");
    let now = items(&db).unwrap();
    let one = now.iter().find(|i| i.task_id == 1).unwrap();
    assert!(!one.stale && one.found.kept && one.found.state == "ready");
    set_text(&db, 3, "Tudo", "mudou").unwrap();
    assert!(items(&db).unwrap().iter().find(|i| i.task_id == 3).unwrap().stale);
    assert!(apply(&mut db, 3, Choice::Done, 9).is_err());
    assert_eq!(get(&db, 3).unwrap().status, 0);
}

#[test]
fn dividir_e_juntar_nao_perdem_o_que_estava_escrito() {
    let mut db = db();
    keep(&db, ANSWER);
    db.execute("UPDATE tasks SET issue = '{\"number\":7,\"title\":\"t\",\"url\":\"u\"}' WHERE id IN (2, 3)", []).unwrap();
    let parts = vec![Part { title: "Fazer a".into(), notes: "na".into() }, Part { title: "Fazer b".into(), notes: "nb".into() }];
    apply(&mut db, 3, Choice::Split { parts }, 9).unwrap();
    let first = get(&db, 3).unwrap();
    assert!(first.title == "Fazer a" && first.notes.contains("Tudo") && first.notes.contains("a e b"));
    let new = tasks::list(&db).unwrap().into_iter().find(|t| t.title == "Fazer b").unwrap();
    assert!(tasks::from_issue(&db, new.id));
    assert_eq!(items(&db).unwrap().iter().map(|i| i.task_id).collect::<Vec<_>>(), [3, new.id, 1, 2]);

    db.execute("INSERT INTO time_entries (task_id, started_at, ended_at) VALUES (2, 1, 61)", []).unwrap();
    assert_eq!(apply(&mut db, 2, Choice::Merge, 9).unwrap(), Some(1));
    assert!(get(&db, 2).is_none());
    let one = get(&db, 1).unwrap();
    assert!(one.notes.contains("por data") && one.notes.contains("Filtrar por data"));
    assert!(tasks::from_issue(&db, 1));
    assert_eq!(db.query_row("SELECT COUNT(*) FROM time_entries WHERE task_id = 1", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert!(!items(&db).unwrap().iter().find(|i| i.task_id == 1).unwrap().stale);
}

#[test]
fn nao_junta_tarefa_com_trabalho() {
    let mut db = db();
    keep(&db, ANSWER);
    tasks::set_branch(&db, 2, "feat/x", "main").unwrap();
    assert!(apply(&mut db, 2, Choice::Merge, 9).is_err());
    assert!(get(&db, 2).is_some());
}

/// Com o Claude de verdade: SHEEPDESK_PREP_REPO=<pasta git> cargo test preparo_de_verdade -- --ignored --nocapture
#[test]
#[ignore]
fn preparo_de_verdade() {
    let repo = std::env::var("SHEEPDESK_PREP_REPO").unwrap();
    let ask = |id, title: &str, notes: &str| Asked { id, title: title.into(), notes: notes.into(), images: 0 };
    let g = Group {
        project: 1,
        tasks: vec![ask(1, "Somar uma lista de números", ""), ask(2, "Melhorar a listagem", ""), ask(3, "Função de multiplicar", "igual à de somar, com teste"), ask(4, "Criar multiplicação", "")],
        others: vec![(9, "Trocar o README".into())],
    };
    let base = std::env::temp_dir().join(format!("sheepdesk-prep-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    let r = free::Request { project_dir: &repo, model: "sonnet", effort: "", prompt: &request(&g), limit: LIMIT };
    let (answer, bill) = free::ask(&free::support().unwrap(), &base, &r, RULES.get(), 1.0, &AtomicBool::new(false));
    println!("US$ {:.3} over={}", bill.cost, bill.over);
    for (id, f) in parse(&answer.unwrap(), &g).unwrap() {
        println!("{id} {f:#?}");
    }
    let _ = std::fs::remove_dir_all(base);
}
