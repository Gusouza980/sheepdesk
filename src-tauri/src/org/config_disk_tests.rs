use super::*;
use std::fs;
use std::process::Command;

fn lab(name: &str) -> (PathBuf, Location) {
    let dir = std::env::temp_dir().join(format!("sheepdesk-config-disk-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("proj")).unwrap();
    let text = dir.join("proj").to_string_lossy().into_owned();
    let l = Location { runner: Runner::Native, exec_dir: text.clone(), host_dir: text };
    git(&l, &["init", "-q"]);
    (dir, l)
}

fn git(l: &Location, args: &[&str]) {
    let ok = Command::new("git").current_dir(&l.host_dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
    assert!(ok.status.success(), "{args:?}: {}", String::from_utf8_lossy(&ok.stderr));
}

fn put_in(l: &Location, path: &str, text: &str) {
    let full = Path::new(&l.host_dir).join(path);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(full, text).unwrap();
}

fn see(l: &Location, path: &str) -> String {
    fs::read_to_string(Path::new(&l.host_dir).join(path)).unwrap()
}

fn sel(path: &str, text: Option<&str>, personal: &[(&str, &str)]) -> Selected {
    Selected { path: path.into(), text: text.map(Into::into), personal: personal.iter().map(|(n, o)| Personal { name: n.to_string(), note: o.to_string() }).collect() }
}

fn vals(list: &[(&str, &str)]) -> Values {
    list.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect()
}

fn db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(UNDO_SCHEMA).unwrap();
    db
}

fn pack_of(files: &[(&str, &str)], personal: &[&str]) -> Package {
    let p = Package { files: files.iter().map(|(p, t)| File { path: p.to_string(), bytes: t.as_bytes().to_vec() }).collect(), personal: personal.iter().map(|n| Personal { name: n.to_string(), note: String::new() }).collect() };
    p.check().unwrap();
    p
}

fn take(path: &str, replace: &[&str]) -> Choice {
    Choice { path: path.into(), take: true, replace: replace.iter().map(|r| r.to_string()).collect() }
}

#[test]
fn um_valor_de_varias_linhas_anda_junto() {
    let text = "# c\nexport A=1\nKEY=\"-----BEGIN\nMIIabc=\n-----END\"\nB='x' # y\nC=\"a \\\" b\"\nD='aberta\nE=2\n";
    let got: Vec<(Option<&str>, &str)> = spans(text).into_iter().map(|s| (s.name, s.raw)).collect();
    assert_eq!(got, [(None, "# c\n"), (Some("A"), "export A=1\n"), (Some("KEY"), "KEY=\"-----BEGIN\nMIIabc=\n-----END\"\n"), (Some("B"), "B='x' # y\n"), (Some("C"), "C=\"a \\\" b\"\n"), (Some("D"), "D='aberta\n"), (Some("E"), "E=2\n")]);
    assert_eq!(got.iter().map(|g| g.1).collect::<String>(), text, "nada se perde");
}

#[test]
fn o_valor_pessoal_nao_sai_do_computador() {
    let (dir, l) = lab("publicar");
    put_in(&l, ".gitignore", ".env\n.npmrc\nconfig/local.json\napi/.env\n");
    put_in(&l, ".env", "APP=1\r\nTOKEN=segredo-meu\r\nPRIVATE=\"-----BEGIN\r\nmiolo-da-chave\r\n-----END\"\r\nTOKEN=segredo-novo\r\n");
    put_in(&l, "api/.env", "TOKEN=outro-valor\n");
    put_in(&l, "config/local.json", "{\n  \"user\": \"eu-mesmo\",\n  \"host\": \"db\"\n}\n");
    put_in(&l, ".npmrc", "//r/:_authToken=segredo-novo\n");
    git(&l, &["add", ".gitignore"]);

    let list: Vec<String> = candidates(&l).unwrap().into_iter().map(|c| format!("{} {}", c.path, c.git)).collect();
    assert_eq!(list, [".env ignored", ".npmrc ignored", "api/.env ignored", "config/local.json ignored"]);

    let first = [
        sel(".env", None, &[("TOKEN", "Peça no portal"), ("PRIVATE", "")]),
        sel("api/.env", None, &[("TOKEN", "")]),
        sel("config/local.json", Some("{\n  \"user\": \"{{sheepdesk:USUARIO}}\",\n  \"host\": \"db\"\n}\n"), &[("USUARIO", "Seu login")]),
        sel(".npmrc", None, &[]),
    ];
    let built = build(&l, &first, None).unwrap();
    let text_of = |b: &Built, p: &str| String::from_utf8(b.package.files.iter().find(|f| f.path == p).unwrap().bytes.clone()).unwrap();
    assert_eq!(text_of(&built, ".env"), "APP=1\r\nTOKEN={{sheepdesk:TOKEN}}\r\nPRIVATE={{sheepdesk:PRIVATE}}\r\nTOKEN={{sheepdesk:TOKEN}}\r\n");
    assert_eq!(text_of(&built, "api/.env"), "TOKEN={{sheepdesk:TOKEN_2}}\n", "outro valor é outra pergunta");
    let bytes = built.package.encode().unwrap();
    for gone in ["segredo-meu", "miolo-da-chave", "outro-valor", "eu-mesmo"] {
        assert!(!bytes.windows(gone.len()).any(|w| w == gone.as_bytes()), "{gone}");
    }
    assert_eq!(built.notices, [Notice { kind: "repeats", name: "TOKEN".into(), path: ".npmrc".into() }], "o mesmo segredo em outro arquivo");

    // A próxima versão parte da última: o que era pessoal volta marcado.
    let env = source(&l, ".env", Some(&built.package)).unwrap();
    assert_eq!(env.vars.iter().map(|v| (v.name.as_str(), v.personal, v.note.as_str())).collect::<Vec<_>>(), [("APP", false, ""), ("TOKEN", true, "Peça no portal"), ("PRIVATE", true, "")]);
    put_in(&l, "config/local.json", "{\n  \"novo\": 1,\n  \"user\": \"eu-mesmo\",\n  \"host\": \"db\"\n}\n");
    let conf = source(&l, "config/local.json", Some(&built.package)).unwrap();
    assert!(conf.text.unwrap().contains("\"novo\": 1,\n  \"user\": \"{{sheepdesk:USUARIO}}\"") && conf.lost.is_empty());
    // Sem reconhecer o lugar, avisa em vez de mandar calado.
    put_in(&l, "config/local.json", "{ \"login\": \"eu-mesmo\" }\n");
    assert_eq!(source(&l, "config/local.json", Some(&built.package)).unwrap().lost, ["USUARIO"]);
    let again = build(&l, &[sel("config/local.json", None, &[]), sel(".env", None, &[("PRIVATE", "")])], Some(&built.package)).unwrap();
    assert_eq!(again.notices, [Notice { kind: "lost", name: "USUARIO".into(), path: "config/local.json".into() }, Notice { kind: "lost", name: "TOKEN".into(), path: ".env".into() }]);

    assert!(build(&l, &[sel(".env", None, &[("SUMIU", "")])], None).is_err());
    assert!(build(&l, &[sel(".gitignore", None, &[])], None).is_err(), "já está no Git");
    assert!(build(&l, &[sel("../fora", None, &[])], None).is_err() && build(&l, &[sel(".git/config", None, &[])], None).is_err());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn completa_o_env_sem_trocar_o_que_a_pessoa_tem() {
    let (dir, l) = lab("env");
    put_in(&l, ".gitignore", ".env\n");
    put_in(&l, ".env", "# meu\r\nMINE=1\r\nHOST=meu-host\r\nVAZIA=\r\nTOKEN=ja-tenho\r\nMESMA='x'");
    let p = pack_of(&[(".env", "HOST=equipe\nVAZIA=cheia\nTOKEN={{sheepdesk:TOKEN}}\nMESMA=x\nKEY=\"a\nb\"\nOUTRO={{sheepdesk:OUTRO}}\nURL=pg://u:{{sheepdesk:SENHA}}@h\n")], &["TOKEN", "OUTRO", "SENHA"]);
    let first = plan(&l, &p, None, "1", None, &vals(&[])).unwrap();
    let v = &first.files[0].view;
    assert_eq!(v.lines.iter().map(|x| (x.name.as_str(), x.state)).collect::<Vec<_>>(), [("HOST", "differs"), ("VAZIA", "filled"), ("TOKEN", "kept"), ("MESMA", "same"), ("KEY", "new"), ("OUTRO", "empty"), ("URL", "new")]);
    assert_eq!((v.needs.join(","), v.blocked.join(","), v.take), ("OUTRO,SENHA".into(), "SENHA".into(), true));
    assert!(!first.files[0].writes(), "um pedaço de valor faltando impede gravar");
    assert!(!first.complete(), "falta preencher: o passo continua aberto");
    assert!(plan(&l, &p, None, "1", Some(&[Choice { path: ".env".into(), take: false, replace: vec![] }]), &vals(&[])).unwrap().complete(), "deixar de fora é uma escolha");

    let base = db();
    let full = plan(&l, &p, None, "1", Some(&[take(".env", &[])]), &vals(&[("SENHA", "s"), ("OUTRO", "")])).unwrap();
    assert!(full.complete());
    assert_eq!(write(&base, 1, &l, &full, &first.token, &[]).unwrap_err(), STALE, "a prévia era outra");
    assert_eq!(write(&base, 1, &l, &full, &full.token, &[]).unwrap(), [Written { path: ".env".into(), error: String::new() }]);
    assert_eq!(see(&l, ".env"), "# meu\r\nMINE=1\r\nHOST=meu-host\r\nVAZIA=cheia\r\nTOKEN=ja-tenho\r\nMESMA='x'\r\nKEY=\"a\r\nb\"\r\nOUTRO=\r\nURL=pg://u:s@h\r\n");
    assert_eq!(undo(&base, 1, Path::new(&l.host_dir)).unwrap()[0].error, "");
    assert_eq!(see(&l, ".env"), "# meu\r\nMINE=1\r\nHOST=meu-host\r\nVAZIA=\r\nTOKEN=ja-tenho\r\nMESMA='x'");

    // Trocar é por variável, e o valor pessoal nunca é trocado.
    let swap = plan(&l, &p, None, "1", Some(&[take(".env", &["HOST", "TOKEN"])]), &vals(&[("SENHA", "s"), ("OUTRO", "com espaço"), ("TOKEN", "novo")])).unwrap();
    write(&base, 1, &l, &swap, &swap.token, &[]).unwrap();
    let now = see(&l, ".env");
    assert!(now.contains("HOST=equipe\r\n") && now.contains("TOKEN=ja-tenho") && now.contains("OUTRO='com espaço'"), "{now}");
    for bad in [vals(&[("NADA", "x")]), vals(&[("OUTRO", "a\nHOST=x")])] {
        assert!(plan(&l, &p, None, "1", None, &bad).is_err());
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn outros_arquivos_so_trocam_a_pedido_e_dao_para_desfazer() {
    let (dir, l) = lab("outros");
    put_in(&l, "a.json", "{\"meu\": 1}\n");
    put_in(&l, "no-git.txt", "do repositório\n");
    git(&l, &["add", "no-git.txt"]);
    let p = pack_of(
        &[("a.json", "{\"k\": \"{{sheepdesk:K}}\"}\n"), ("novo/dir/b.toml", "x = 1\n"), ("docker-compose.override.yml", "services: {}\n"), ("NO-GIT.txt", "troca\n"), ("c.json", "{\"k\": \"{{sheepdesk:K}}\"}\n")],
        &["K"],
    );
    let first = plan(&l, &p, None, "1", None, &vals(&[])).unwrap();
    let show: Vec<(&str, &str, bool, bool)> = first.files.iter().map(|f| (f.view.path.as_str(), f.view.state, f.view.take, f.view.problem.is_empty())).collect();
    // No Windows, maiúsculas não separam arquivos: é o mesmo que já está no Git. Nos dois casos, é recusado.
    let twin = if cfg!(windows) { "differs" } else { "new" };
    assert_eq!(show, [("a.json", "differs", false, true), ("novo/dir/b.toml", "new", true, true), ("docker-compose.override.yml", "new", false, true), ("NO-GIT.txt", twin, false, false), ("c.json", "new", true, true)]);
    assert_eq!(first.files[1].view.git, "exposed");

    let base = db();
    let all: Vec<Choice> = p.files.iter().map(|f| take(&f.path, &[])).collect();
    let full = plan(&l, &p, None, "1", Some(&all), &vals(&[("K", "a\"b\\c")])).unwrap();
    let done = write(&base, 7, &l, &full, &full.token, &["novo/dir/b.toml".into()]).unwrap();
    assert_eq!(done.iter().map(|d| (d.path.as_str(), d.error.as_str())).collect::<Vec<_>>(), [("a.json", ""), ("novo/dir/b.toml", ""), ("docker-compose.override.yml", ""), ("c.json", "")]);
    assert_eq!(see(&l, "a.json"), "{\"k\": \"a\\\"b\\\\c\"}\n", "o valor entra como texto de JSON");
    assert_eq!(see(&l, "no-git.txt"), "do repositório\n");
    let git = git_states(&l, &["novo/dir/b.toml", "a.json"]).unwrap();
    assert_eq!((git["novo/dir/b.toml"], git["a.json"]), ("ignored", "exposed"));

    // De novo: já está igual, e o valor pessoal foi reconhecido no próprio arquivo.
    let again = plan(&l, &p, None, "1", None, &vals(&[])).unwrap();
    assert!(again.files.iter().filter(|f| f.view.problem.is_empty()).all(|f| f.view.state == "same" && f.view.needs.is_empty() && !f.view.take));

    assert_eq!(undoable(&base, 7).unwrap().len(), 4);
    put_in(&l, "c.json", "mexi\n");
    let back = undo(&base, 7, Path::new(&l.host_dir)).unwrap();
    assert_eq!(back.iter().filter(|b| !b.error.is_empty()).map(|b| b.path.as_str()).collect::<Vec<_>>(), ["c.json"]);
    assert_eq!(see(&l, "a.json"), "{\"meu\": 1}\n");
    assert!(!Path::new(&l.host_dir).join("novo/dir/b.toml").exists() && see(&l, "c.json") == "mexi\n");
    let _ = fs::remove_dir_all(dir);
}

#[test]
#[cfg(unix)]
fn link_simbolico_e_arquivo_mudado_nao_sao_gravados() {
    let (dir, l) = lab("links");
    fs::create_dir_all(dir.join("fora")).unwrap();
    fs::write(dir.join("fora/x.json"), "fora\n").unwrap();
    std::os::unix::fs::symlink(dir.join("fora"), Path::new(&l.host_dir).join("pasta")).unwrap();
    std::os::unix::fs::symlink(dir.join("fora/x.json"), Path::new(&l.host_dir).join("x.json")).unwrap();
    let p = pack_of(&[("pasta/y.json", "1"), ("x.json", "2"), ("ok.json", "3")], &[]);
    let all: Vec<Choice> = p.files.iter().map(|f| take(&f.path, &[])).collect();
    let ready = plan(&l, &p, None, "1", Some(&all), &vals(&[])).unwrap();
    assert!(!ready.files[0].view.problem.is_empty() && !ready.files[1].view.problem.is_empty());
    // A pasta foi trocada por um link depois da prévia.
    let p2 = pack_of(&[("d/z.json", "1")], &[]);
    let late = plan(&l, &p2, None, "1", None, &vals(&[])).unwrap();
    std::os::unix::fs::symlink(dir.join("fora"), Path::new(&l.host_dir).join("d")).unwrap();
    assert!(!write(&db(), 1, &l, &late, &late.token, &[]).unwrap()[0].error.is_empty());
    let changed = plan(&l, &pack_of(&[("ok.json", "3")], &[]), None, "1", None, &vals(&[])).unwrap();
    put_in(&l, "ok.json", "meu");
    assert_eq!(write(&db(), 1, &l, &changed, &changed.token, &[]).unwrap()[0].error, envfile::CHANGED);
    assert_eq!((see(&l, "ok.json"), fs::read_to_string(dir.join("fora/x.json")).unwrap(), fs::read_dir(dir.join("fora")).unwrap().count()), ("meu".into(), "fora\n".into(), 1));
    assert!(source(&l, "x.json", None).is_err());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn numa_versao_nova_so_sugere_trocar_o_que_a_pessoa_nunca_mudou() {
    let (dir, l) = lab("versoes");
    let old = pack_of(&[(".env", "HOST=um\nPORTA=1\nSAI=x\nTOKEN={{sheepdesk:TOKEN}}\n"), ("a.json", "{ \"url\": \"um\",\n  \"k\": \"{{sheepdesk:K}}\" }\n"), ("b.json", "1\n"), ("run.sh", "echo 1\n"), ("sai.txt", "x\n"), ("igual.txt", "=\n")], &["TOKEN", "K"]);
    let new = pack_of(&[(".env", "# outro\nHOST=dois\nPORTA=2\nNOVA=n\nTOKEN={{sheepdesk:TOKEN}}\n"), ("a.json", "{ \"url\": \"dois\",\n  \"chave\": \"{{sheepdesk:K}}\" }\n"), ("b.json", "2\n"), ("run.sh", "echo 2\n"), ("igual.txt", "=\n"), ("c.txt", "c\n")], &["TOKEN", "K"]);
    put_in(&l, ".env", "HOST='um'\r\nPORTA=9\r\nTOKEN=meu\r\n");
    put_in(&l, "a.json", "{ \"url\": \"um\",\r\n  \"k\": \"minha\" }\r\n");
    put_in(&l, "b.json", "mexi\n");
    put_in(&l, "run.sh", "echo 1\n");
    put_in(&l, "igual.txt", "=\n");

    let got = plan(&l, &new, Some(&old), "2", None, &vals(&[])).unwrap();
    let of = |p: &Plan, path: &str| p.files.iter().position(|f| f.view.path == path).unwrap();
    let env = &got.files[of(&got, ".env")];
    let lines: Vec<_> = env.view.lines.iter().map(|l| (l.name.as_str(), l.state, l.behind)).collect();
    assert_eq!(lines, [("HOST", "replaced", true), ("PORTA", "differs", false), ("NOVA", "new", false), ("TOKEN", "kept", false)]);
    assert_eq!(String::from_utf8_lossy(&env.after), "HOST=dois\r\nPORTA=9\r\nTOKEN=meu\r\nNOVA=n\r\n");
    let show = |path: &str| { let v = &got.files[of(&got, path)].view; (v.state, v.behind, v.take) };
    assert_eq!(show("a.json"), ("differs", true, true));
    assert!(got.files[of(&got, "a.json")].view.needs.is_empty(), "o valor pessoal é achado pelo texto da versão anterior");
    assert_eq!(String::from_utf8_lossy(&got.files[of(&got, "a.json")].after), "{ \"url\": \"dois\",\n  \"chave\": \"minha\" }\n");
    assert_eq!(show("b.json"), ("differs", false, false), "o que a pessoa mudou não é trocado");
    assert_eq!(show("run.sh"), ("differs", true, false), "o que pode executar nunca vem marcado");
    assert_eq!(show("igual.txt"), ("same", false, false));
    // A escolha da pessoa vale mais que a sugestão.
    let kept = plan(&l, &new, Some(&old), "2", Some(&[take(".env", &[])]), &vals(&[])).unwrap();
    assert_eq!((kept.files[0].view.lines[0].state, kept.files[0].view.lines[0].behind), ("differs", true));
    // Sem a versão anterior, tudo o que existe fica.
    let blind = plan(&l, &new, None, "2", None, &vals(&[])).unwrap();
    assert!(blind.files.iter().all(|f| !f.view.behind) && blind.files[0].view.lines[0].state == "differs");

    let all = changes(&old, &new);
    let names: Vec<_> = all.iter().map(|c| (c.path.as_str(), c.state)).collect();
    assert_eq!(names, [(".env", "changed"), ("a.json", "changed"), ("b.json", "changed"), ("run.sh", "changed"), ("c.txt", "new"), ("sai.txt", "removed")]);
    assert_eq!((all[0].added.join(","), all[0].changed.join(","), all[0].removed.join(",")), ("NOVA".into(), "HOST,PORTA".into(), "SAI".into()));
    assert!(changes(&new, &new).is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn diz_o_que_trocar_quando_alguem_sai() {
    let one = pack_of(&[(".env", "APP=x\nDB_PASSWORD=um\nAPI_KEY=k\nVELHA_SENHA=v\nVAZIA=\nTOKEN={{sheepdesk:TOKEN}}\n"), ("a.json", "{\"senha\": 1}\n"), ("b.txt", "b\n")], &["TOKEN"]);
    let two = pack_of(&[(".env", "APP=x\nDB_PASSWORD=dois\nAPI_KEY=k\nURL=postgres://u:s@h/db\n"), ("a.json", "{\"senha\": 2}\n"), ("b.txt", "b\n")], &[]);
    let say = |all: Vec<Exposed>| all.into_iter().map(|e| (if e.name.is_empty() { e.path } else { e.name }, e.state, e.secret)).collect::<Vec<_>>();
    let is = |n: &str, s: &'static str, k: bool| (n.to_string(), s, k);
    assert_eq!(
        say(exposed(std::slice::from_ref(&one), Some(&two), true)),
        [is("API_KEY", "same", true), is("APP", "same", false), is("b.txt", "same", false), is("VELHA_SENHA", "removed", true), is("DB_PASSWORD", "changed", true), is("a.json", "changed", true)],
        "o que é pessoal ou vazio não entra, nem o que ela nunca viu"
    );
    // Trocar e voltar ao valor antigo não conta como trocado.
    assert_eq!(say(exposed(&[one.clone(), two.clone()], Some(&one), true)).iter().find(|e| e.0 == "DB_PASSWORD").unwrap().1, "same");
    // Faltou abrir uma versão dela: o resto fica em dúvida.
    let some = say(exposed(std::slice::from_ref(&one), Some(&two), false));
    assert!(some.contains(&is("URL", "unsure", true)) && some.contains(&is("DB_PASSWORD", "unsure", true)) && some.contains(&is("API_KEY", "same", true)));
    assert!(say(exposed(&[one], None, true)).iter().all(|e| e.1 == "removed"));
}
