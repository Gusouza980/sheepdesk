use super::*;
use crate::errors::parse::{events, Line};

const P: Owner = Owner::Project(1);

pub fn db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db
}

fn on(db: &Connection, now: i64) {
    set_watch(db, P, true, &Config { docker: true, ..Default::default() }, now).unwrap();
}

fn batch(texts: &[&str], at: i64) -> Batch {
    let lines: Vec<Line> = texts.iter().map(|t| Line { at: Some(at), text: format!("ERROR {t}") }).collect();
    Batch { source: "docker:web".into(), events: events(&lines, "docker:web"), ..Default::default() }
}

#[test]
fn primeira_leitura_em_silencio_e_depois_avisa_so_o_novo() {
    let mut db = db();
    on(&db, 100);
    assert!(ingest(&mut db, P, 100, &batch(&["antigo", "antigo"], 90), 110).unwrap().is_empty());
    assert_eq!(counts(&db).unwrap(), (0, 0));
    let news = ingest(&mut db, P, 100, &batch(&["antigo", "novo falhou", "novo falhou"], 120), 130).unwrap();
    assert_eq!(news.len(), 1);
    assert_eq!(counts(&db).unwrap(), (1, 0));
    let all = groups(&db).unwrap();
    assert_eq!(all.iter().map(|g| (g.message.as_str(), g.count)).collect::<std::collections::BTreeSet<_>>(), [("antigo", 3), ("novo falhou", 2)].into());
    see(&db, news[0].id).unwrap();
    assert_eq!(counts(&db).unwrap(), (0, 0));
    assert_eq!(days(&db, news[0].id).unwrap().iter().map(|d| d.1).sum::<i64>(), 2);
}

#[test]
fn resolvido_volta_e_ignorado_nao() {
    let mut db = db();
    on(&db, 100);
    ingest(&mut db, P, 100, &batch(&["a", "b"], 100), 110).unwrap();
    let id = |db: &Connection, m: &str| groups(db).unwrap().into_iter().find(|g| g.message == m).unwrap().id;
    let (a, b) = (id(&db, "a"), id(&db, "b"));
    set_status(&db, a, "resolved", 200).unwrap();
    set_status(&db, b, "ignored", 200).unwrap();
    // Uma linha de antes de resolver, lida depois: conta, mas não volta.
    assert!(ingest(&mut db, P, 100, &batch(&["a", "b"], 150), 210).unwrap().is_empty());
    assert_eq!(group(&db, a).unwrap().status, "resolved");
    let news = ingest(&mut db, P, 100, &batch(&["a", "a", "b"], 250), 260).unwrap();
    assert_eq!(news, vec![News { id: a, owner: P, kind: String::new(), back: true }]);
    let g = group(&db, a).unwrap();
    assert_eq!((g.status.as_str(), g.mark.as_str(), g.count), ("open", "back", 4));
    assert_eq!((group(&db, b).unwrap().status, group(&db, b).unwrap().count), ("ignored".into(), 3));
}

#[test]
fn desligou_no_meio_da_leitura_nada_entra() {
    let mut db = db();
    on(&db, 100);
    set_watch(&db, P, false, &Config::default(), 101).unwrap();
    ingest(&mut db, P, 100, &batch(&["a"], 100), 110).unwrap();
    assert!(groups(&db).unwrap().is_empty());
    // Religou no mesmo segundo: a leitura velha continua não valendo, e a primeira é silenciosa.
    on(&db, 100);
    let at = watches(&db).unwrap()[0].on_at;
    assert_eq!(at, 101);
    ingest(&mut db, P, 100, &batch(&["a"], 100), 110).unwrap();
    assert!(groups(&db).unwrap().is_empty());
    assert!(ingest(&mut db, P, at, &batch(&["a"], 100), 110).unwrap().is_empty());
    assert_eq!(groups(&db).unwrap().len(), 1);
}

#[test]
fn trecho_perdido_vira_pelo_menos() {
    let mut db = db();
    on(&db, 100);
    ingest(&mut db, P, 100, &batch(&["a"], 100), 110).unwrap();
    assert!(!groups(&db).unwrap()[0].at_least);
    ingest(&mut db, P, 100, &Batch { gap: true, ..batch(&[], 0) }, 120).unwrap();
    assert!(groups(&db).unwrap()[0].at_least && sources(&db, P).unwrap()[0].gap);
}

#[test]
fn mensagens_infinitas_nao_viram_grupos_infinitos() {
    let mut db = db();
    on(&db, 100);
    // Mesmo lugar, mensagem sempre diferente: junta depois do limite.
    let text = |w: &str| format!("Error: valor inesperado {w}\n    at ler (/app/src/ler.js:1:2)");
    let words: Vec<String> = (0..60).map(|i| format!("{}{}", char::from(b'a' + i % 26), char::from(b'a' + i / 26))).collect();
    for w in &words {
        let lines: Vec<Line> = text(w).lines().map(|l| Line { at: Some(120), text: l.into() }).collect();
        ingest(&mut db, P, 100, &Batch { source: "docker:web".into(), events: events(&lines, "docker:web"), ..Default::default() }, 130).unwrap();
    }
    let all = groups(&db).unwrap();
    assert_eq!(all.len() as i64, MAX_FAMILY + 1);
    assert_eq!(all.iter().map(|g| g.count).sum::<i64>(), 60);

    // O teto por fonte aparece na tela.
    let many: Vec<String> = (0..MAX_GROUPS + 30).map(|i| i.to_string().bytes().map(|b| char::from(b - b'0' + b'a')).collect::<String>() + " quebrou").collect();
    ingest(&mut db, P, 100, &batch(&many.iter().map(String::as_str).collect::<Vec<_>>(), 140), 150).unwrap();
    assert_eq!(groups(&db).unwrap().len() as i64, MAX_GROUPS);
    assert_eq!(sources(&db, P).unwrap()[0].full, 30 + MAX_FAMILY + 1);
}

#[test]
fn apagar_e_limpar() {
    let mut db = db();
    on(&db, 100);
    let other = Owner::Server(1);
    set_watch(&db, other, true, &Config::default(), 100).unwrap();
    let mut b = batch(&["a", "b"], 100);
    b.cursors.push(("c1".into(), "{}".into()));
    ingest(&mut db, P, 100, &b, 110).unwrap();
    ingest(&mut db, other, 100, &b, 110).unwrap();
    forget(&db, P).unwrap();
    assert!(groups(&db).unwrap().iter().all(|g| g.owner == "server"));
    assert!(cursors(&db, P, "docker:web").unwrap().is_empty() && sources(&db, P).unwrap().is_empty());
    assert_eq!(watches(&db).unwrap().len(), 1);
    let id = groups(&db).unwrap()[0].id;
    set_status(&db, id, "resolved", 120).unwrap();
    purge(&db, 100 + 91 * DAY).unwrap();
    assert_eq!(groups(&db).unwrap().len(), 1, "aberto fica");
    let left: i64 = db.query_row("SELECT COUNT(*) FROM error_places", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 1);
}

#[test]
fn o_banco_nao_guarda_segredo() {
    let dir = std::env::temp_dir().join(format!("sheepdesk-erros-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.db");
    let key = concat!("sk_", "live_", "51HabcdefGHIJKLmnopQRSTuv");
    let mut db = Connection::open(&file).unwrap();
    db.execute_batch(SCHEMA).unwrap();
    on(&db, 100);
    let text = format!("cobrar ana@loja.com password=Trocar123! {key}");
    ingest(&mut db, P, 100, &batch(&[&text, r#"{"exception":"[object] (App\\Erro(code: 0): token=Zz9Zz9Zz9Zz9 at /app/a.php:1)"}"#], 100), 110).unwrap();
    assert_eq!(groups(&db).unwrap().len(), 2);
    drop(db);
    let raw = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
    for s in ["Trocar123", key, "ana@loja", "Zz9Zz9"] {
        assert!(!raw.contains(s), "{s}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
