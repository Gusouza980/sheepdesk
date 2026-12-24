use super::*;

fn who(org: &str) -> Scope {
    Scope { server: "https://a".into(), org: org.into(), user: "eu".into() }
}

fn item(kind: Kind, source: &str, keys: &[&str]) -> Item {
    Item { kind, source: source.into(), keys: keys.iter().map(|k| k.to_string()).collect(), ..inbox::update("x", "x") }
}

fn found(sources: &[&str], items: Vec<Item>) -> Found {
    Found { items, sources: sources.iter().map(|s| s.to_string()).collect() }
}

fn memory() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)").unwrap();
    db
}

fn keys(list: Vec<Item>) -> Vec<String> {
    list.into_iter().flat_map(|i| i.keys).collect()
}

#[test]
fn a_primeira_leitura_nao_avisa_e_o_mesmo_item_nao_avisa_duas_vezes() {
    let dir = std::env::temp_dir().join(format!("sheepdesk-alerts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let open = || crate::db::open(&dir.join("db.sqlite")).unwrap();
    let (mut db, s, p) = (open(), who("o"), Prefs::default());
    let h = |id: &str| item(Kind::Handoff, "org", &[id]);
    let old = found(&["org"], vec![h("a"), h("b")]);
    assert!(settle(&mut db, &s, &old, &p, Mode::Tell, 100).unwrap().is_empty());
    let more = found(&["org"], vec![h("a"), h("b"), h("c")]);
    assert_eq!(keys(settle(&mut db, &s, &more, &p, Mode::Tell, 101).unwrap()), ["c"]);
    assert!(settle(&mut db, &s, &more, &p, Mode::Tell, 102).unwrap().is_empty());

    // Reiniciou: lembra o que já avisou, e o que chegou com o app fechado avisa.
    drop(db);
    let mut db = open();
    let more = found(&["org"], vec![h("a"), h("b"), h("c"), h("d")]);
    assert_eq!(keys(settle(&mut db, &s, &more, &p, Mode::Tell, 103).unwrap()), ["d"]);
    // Sumiu e voltou: não é novidade.
    settle(&mut db, &s, &found(&["org"], vec![]), &p, Mode::Tell, 104).unwrap();
    assert!(settle(&mut db, &s, &more, &p, Mode::Tell, 105).unwrap().is_empty());

    // Uma fila lida pela primeira vez depois (login do GitHub, projeto novo) também não despeja tudo.
    let pr = |id: &str| item(Kind::Review, "pr:1", &[id]);
    assert!(settle(&mut db, &s, &found(&["org", "pr:1"], vec![pr("1"), pr("2")]), &p, Mode::Tell, 106).unwrap().is_empty());
    assert_eq!(keys(settle(&mut db, &s, &found(&["org", "pr:1"], vec![pr("1"), pr("2"), pr("3")]), &p, Mode::Tell, 107).unwrap()), ["3"]);
    // Outra organização tem a sua própria primeira leitura.
    assert!(settle(&mut db, &who("outra"), &more, &p, Mode::Tell, 108).unwrap().is_empty());
}

#[test]
fn no_kit_so_o_que_entrou_de_novo_avisa() {
    let (mut db, s, p) = (memory(), who("o"), Prefs::default());
    let kit = |k: &[&str]| found(&["kit:1"], vec![item(Kind::Kit, "kit:1", k)]);
    settle(&mut db, &s, &kit(&["a", "b"]), &p, Mode::Tell, 1).unwrap();
    // Instalou uma: o resto não é novidade.
    assert!(settle(&mut db, &s, &kit(&["b"]), &p, Mode::Tell, 2).unwrap().is_empty());
    assert_eq!(settle(&mut db, &s, &kit(&["b", "c"]), &p, Mode::Tell, 3).unwrap().len(), 1);
}

#[test]
fn silencio_segura_e_solta_uma_vez_so() {
    let (mut db, s, p) = (memory(), who("o"), Prefs::default());
    let h = |id: &str| item(Kind::Handoff, "org", &[id]);
    settle(&mut db, &s, &found(&["org"], vec![]), &p, Mode::Tell, 1).unwrap();
    let night = found(&["org"], vec![h("a"), h("b"), h("c")]);
    assert!(settle(&mut db, &s, &night, &p, Mode::Wait, 2).unwrap().is_empty());
    // Uma foi vista e outra se resolveu durante a noite.
    see(&db, &s, &["a".into()], true, 3).unwrap();
    let day = found(&["org"], vec![h("a"), h("c")]);
    assert_eq!(keys(settle(&mut db, &s, &day, &p, Mode::Tell, 4).unwrap()), ["c"]);
    assert!(settle(&mut db, &s, &day, &p, Mode::Tell, 5).unwrap().is_empty());
}

#[test]
fn horario_de_silencio_atravessa_a_meia_noite() {
    let p = |from: u32, to: u32| Prefs { quiet: true, from: from * 60, to: to * 60, ..Prefs::default() };
    let at = |p: &Prefs, h: u32| p.silent(h * 60);
    let night = p(20, 8);
    assert!(at(&night, 20) && at(&night, 23) && at(&night, 0) && at(&night, 7) && !at(&night, 8) && !at(&night, 19));
    let lunch = p(12, 14);
    assert!(at(&lunch, 12) && at(&lunch, 13) && !at(&lunch, 14) && !at(&lunch, 3));
    assert!(!at(&Prefs { quiet: false, ..p(20, 8) }, 23));
    assert!(p(8, 8).check().is_err() && p(24, 8).check().is_err() && p(20, 8).check().is_ok());
}

#[test]
fn tipo_desligado_e_caixa_aberta_nao_avisam_nem_depois() {
    let (mut db, s) = (memory(), who("o"));
    let off = Prefs { off: vec![Kind::Kit], ..Prefs::default() };
    settle(&mut db, &s, &found(&["org"], vec![]), &off, Mode::Tell, 1).unwrap();
    let all = found(&["org"], vec![item(Kind::Kit, "org", &["k"]), item(Kind::Reply, "org", &["r"])]);
    assert_eq!(keys(settle(&mut db, &s, &all, &off, Mode::Tell, 2).unwrap()), ["r"]);
    assert!(settle(&mut db, &s, &all, &Prefs::default(), Mode::Tell, 3).unwrap().is_empty(), "religar o tipo não solta o passado");
    // Apareceu com a pessoa olhando a caixa.
    let seen_now = found(&["org"], vec![item(Kind::Reply, "org", &["z"])]);
    assert!(settle(&mut db, &s, &seen_now, &off, Mode::Shown, 4).unwrap().is_empty());
    assert!(settle(&mut db, &s, &seen_now, &off, Mode::Tell, 5).unwrap().is_empty());
}

#[test]
fn preferencias_e_religar_comeca_do_zero() {
    let (mut db, s) = (memory(), who("o"));
    assert_eq!(prefs(&db), Prefs::default());
    settle(&mut db, &s, &found(&["org"], vec![]), &Prefs::default(), Mode::Tell, 1).unwrap();
    save(&db, &Prefs { on: false, ..Prefs::default() }).unwrap();
    assert!(!prefs(&db).on);
    save(&db, &Prefs { off: vec![Kind::SkillUpdate], quiet: true, ..Prefs::default() }).unwrap();
    let late = found(&["org"], vec![item(Kind::Reply, "org", &["r"])]);
    let now = prefs(&db);
    assert!(settle(&mut db, &s, &late, &now, Mode::Tell, 2).unwrap().is_empty());
    assert!(save(&db, &Prefs { quiet: true, from: 5, to: 5, ..Prefs::default() }).is_err());
    assert_eq!(prefs(&db).off, [Kind::SkillUpdate]);
    // Um valor estragado volta ao padrão.
    store_key(&db, PREFS, r#"{"on":false,"from":99999}"#).unwrap();
    assert_eq!(prefs(&db), Prefs::default());
}

#[test]
fn visto_e_desfeito() {
    let (mut db, s) = (memory(), who("o"));
    see(&db, &s, &["a".into(), "b".into()], true, 1).unwrap();
    see(&db, &s, &["b".into()], false, 2).unwrap();
    assert_eq!(seen(&db, &s).unwrap(), HashSet::from(["a".to_string()]));
    assert!(seen(&db, &who("outra")).unwrap().is_empty());
    // Desfazer o visto não vira notificação.
    settle(&mut db, &s, &found(&["org"], vec![]), &Prefs::default(), Mode::Tell, 3).unwrap();
    assert!(settle(&mut db, &s, &found(&["org"], vec![item(Kind::Reply, "org", &["b"])]), &Prefs::default(), Mode::Tell, 4).unwrap().is_empty());
}

#[test]
fn quem_saiu_nao_deixa_nada() {
    let mut db = memory();
    let all = found(&["org"], vec![item(Kind::Reply, "org", &["a"])]);
    for org in ["o", "outra"] {
        settle(&mut db, &who(org), &all, &Prefs::default(), Mode::Tell, 1).unwrap();
    }
    let rows = |db: &Connection| db.query_row("SELECT (SELECT count(*) FROM org_alerts) + (SELECT count(*) FROM org_alert_sources)", [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(rows(&db), 4);
    assert!(!purge(&db, Some(&who("o"))).unwrap() || rows(&db) == 2);
    assert_eq!(rows(&db), 2);
    assert!(!purge(&db, Some(&who("o"))).unwrap(), "nada mais a apagar");
    // Outra conta no mesmo projeto também não herda.
    assert!(purge(&db, Some(&Scope { user: "bia".into(), ..who("o") })).unwrap());
    settle(&mut db, &who("o"), &all, &Prefs::default(), Mode::Tell, 1).unwrap();
    assert!(purge(&db, None).unwrap());
    assert_eq!(rows(&db), 0);
}

#[test]
fn com_erro_o_intervalo_cresce_e_o_limite_do_servico_vale_ate_na_tela() {
    assert_eq!([0, 1, 2, 3, 4, 40].map(|n| pause(n).as_secs() / 60), [5, 10, 20, 40, 60, 60]);
    let project = |id: &str| TeamProject { id: id.into(), name: String::new(), key: String::new(), clone_url: String::new(), policy: Policy::default(), rules: vec![] };
    let all: Vec<TeamProject> = (0..20).map(|n| project(&n.to_string())).collect();
    let ids = |list: Vec<TeamProject>| list.into_iter().map(|p| p.id).collect::<Vec<_>>();
    let mut m = Memory::default();
    assert_eq!(due(&m, &all, FRESH, false).len(), PER_PASS);
    assert_eq!(due(&m, &all, FRESH_SCREEN, true).len(), 20);
    hold(&mut m, "0", Wait { text: "erro".into(), until: None });
    hold(&mut m, "1", Wait { text: "limite".into(), until: Some(crate::now() + 600) });
    assert_eq!(ids(due(&m, &all[..3], FRESH, false)), ["2"]);
    assert_eq!(ids(due(&m, &all[..3], FRESH_SCREEN, true)), ["0", "2"], "a tela insiste num erro, não no limite");
    hold(&mut m, "0", Wait { text: "erro".into(), until: None });
    assert_eq!(m.held["0"].fails, 2);
    assert!(m.held["0"].until > Instant::now() + Duration::from_secs(500));
}
