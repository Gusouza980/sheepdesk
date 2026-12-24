use super::*;

fn good() -> Shared {
    Shared { name: "Produção".into(), host: "app.exemplo.com".into(), port: 22, environment: "producao".into(), log_dirs: vec!["/var/log/nginx/".into(), "/var/log/nginx".into()], db_engine: "postgres".into(), db_name: "loja".into() }
}

#[test]
fn o_que_veio_de_outra_pessoa_nao_vira_opcao_nem_comando() {
    let ok = check(&good()).unwrap();
    assert_eq!(ok.log_dirs, ["/var/log/nginx"]);
    assert_eq!(check(&Shared { port: 0, ..good() }).unwrap().port, 22);
    for host in ["-oProxyCommand=sh", "a b", "x;id", "x\nProxyCommand sh", "$(id)", "`id`", "ana@x.com", "x.com:22", "", "x.com/../y", "ssh://x.com", "x|y", "a\"b"] {
        assert!(check(&Shared { host: host.into(), ..good() }).is_err(), "{host}");
    }
    for port in [-1, 65_536] {
        assert!(check(&Shared { port, ..good() }).is_err());
    }
    for dir in ["-x", "var/log", "/", "/etc", "/var/log/../../root/.ssh", "/root/.ssh", "/home/ana/.ssh", "/var/log/$(id)", "/var/log/a b", "/var/log/a;id", "/var/log/-x", "/var/log/'x'", "/var/log/\nx", "~/logs", "/var/log/*"] {
        assert!(check(&Shared { log_dirs: vec![dir.into()], ..good() }).is_err(), "{dir}");
    }
    for (engine, name) in [("postgres", ""), ("", "loja"), ("oracle", "x"), ("mysql", "-h x"), ("mysql", "x;drop"), ("postgres", concat!("postgres://ana:", "senha@x/loja")), ("postgres", "--host")] {
        assert!(check(&Shared { db_engine: engine.into(), db_name: name.into(), ..good() }).is_err(), "{engine} {name}");
    }
    assert!(check(&Shared { environment: "outro".into(), ..good() }).is_err() && check(&Shared { name: " ".into(), ..good() }).is_err());
    assert!(check(&Shared { name: concat!("ssh://ana:", "x@y").into(), ..good() }).is_err());
    assert!(check(&Shared { log_dirs: (0..11).map(|i| format!("/var/log/{i}")).collect(), ..good() }).is_err());
}

#[test]
fn importar_confere_de_novo() {
    // O banco poderia ter sido mudado por fora do app: vale o que este computador confere.
    let row = |host: &str| json!({ "servers": [{ "id": "s", "project_id": null, "name": "x", "host": host, "port": 22, "environment": "teste", "log_dirs": [], "db_engine": "", "db_name": "", "user": "root", "key_path": "/x", "via": "tailscale" }] });
    assert!(found(&row("app.exemplo.com"), "s").is_ok());
    assert!(found(&row("-oProxyCommand=x"), "s").is_err());
    assert!(found(&row("x.com"), "outro").is_err());
}

#[test]
fn usuario_e_chave_sao_os_da_pessoa() {
    let s = check(&good()).unwrap();
    let i = input(&s, "ana", "", "", vec![3]);
    assert!(i.databases.is_empty(), "sem o usuário do banco, o banco fica de fora");
    assert_eq!((i.user.as_str(), i.via.as_str(), i.ai_allowed, i.docker_sudo, i.project_ids.as_slice()), ("ana", "direto", false, false, &[3][..]));
    let i = input(&s, "ana", "", "leitura", vec![]);
    assert_eq!((i.databases[0].user.as_str(), i.databases[0].database.as_str(), i.databases[0].mask_emails, i.databases[0].mask_columns.is_empty()), ("leitura", "loja", true, false));

    let db = crate::assistant::tests::temp_db("teamservers");
    let db = db.lock().unwrap();
    let _ = db.execute_batch(crate::servers::SCHEMA);
    let (saved, _) = crate::servers::save(&db, &i).unwrap();
    assert!(same(&saved, &s) && saved.sources.len() == 1 && saved.log_dirs == ["/var/log/nginx"]);
    for user in ["", "-l root", "ana;id", "a b"] {
        assert!(crate::servers::save(&db, &input(&s, user, "", "", vec![])).is_err(), "{user}");
    }
    assert!(crate::servers::save(&db, &input(&s, "ana", "-oProxyCommand=x", "", vec![])).is_err());
}
