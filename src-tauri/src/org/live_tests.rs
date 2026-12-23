//! O isolamento entre organizações, times e papéis, contra Postgres, Auth e PostgREST de verdade.
//! Só num Supabase LOCAL e descartável, com o gancho configurado:
//!
//! SHEEPDESK_ORG_URL=http://127.0.0.1:54499 SHEEPDESK_ORG_KEY=sb_publishable_teste \
//! SHEEPDESK_ORG_PSQL="docker exec -i ... psql -U postgres -d postgres -v ON_ERROR_STOP=1 -qAt" \
//! SHEEPDESK_ORG_PSQL_OTHER="o mesmo, com o outro papel (supabase_admin)" \
//! cargo test org::tests::live -- --ignored --nocapture

use super::*;
use std::io::Write;
use std::process::{Command, Stdio};

fn var(name: &str) -> String {
    std::env::var(format!("SHEEPDESK_ORG_{name}")).unwrap()
}

/// O SQL Editor: roda como o dono do projeto.
fn psql(sql: &str) -> Result<String, String> {
    psql_with("PSQL", sql)
}

fn psql_with(connection: &str, sql: &str) -> Result<String, String> {
    let mut child = Command::new("sh").args(["-c", &var(connection)]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(sql.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).trim().into()) } else { Err(String::from_utf8_lossy(&out.stderr).into()) }
}

const PASSWORD: &str = "Senha-de-teste-local-9!";
const TABLES: [&str; 12] = [
    "organizations", "org_members", "org_teams", "org_team_members", "org_projects", "org_project_teams", "org_invites", "org_audit",
    "org_review_settings", "org_rules", "org_review_claims", "org_pre_reviews",
];

/// Volta ao projeto vazio.
fn wipe() {
    psql_with("PSQL_OTHER", &format!("drop schema if exists sheepdesk_org cascade; drop table if exists {} cascade;
        do $$ declare f record; begin for f in select p.oid::regprocedure as sig from pg_proc p where p.pronamespace = 'public'::regnamespace and p.proname like 'sheepdesk_org%' loop execute 'drop function ' || f.sig || ' cascade'; end loop; end $$;
        delete from auth.users; notify pgrst, 'reload schema';", TABLES.map(|t| format!("public.{t}")).join(", "))).unwrap();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(server::schema(&Person::server()).unwrap(), server::Schema::Missing);
}

struct Person {
    org: Org,
    dir: PathBuf,
    name: String,
}

impl Person {
    fn new(name: &str) -> Self {
        let (org, dir) = app_in(&format!("live-{name}"));
        Person { org, dir, name: name.into() }
    }

    fn email(&self) -> String {
        format!("{}@exemplo.com", self.name)
    }

    fn server() -> Server {
        let server = Server::parse(&var("URL"), &var("KEY")).unwrap();
        assert!(server.url.starts_with("http://127.0.0.1:"), "só contra um projeto local");
        server
    }

    fn found(name: &str, organization: &str) -> Self {
        let p = Person::new(name);
        let sql = p.org.founder_sql(organization, &p.email()).unwrap();
        // Quem roda é o papel que instalou o banco.
        psql(&sql).or_else(|_| psql_with("PSQL_OTHER", &sql)).unwrap();
        let (email, code) = p.org.founder.lock().unwrap().clone().unwrap();
        p.org.join(&Invite { server: Person::server(), email, code }, name, PASSWORD).unwrap();
        assert_eq!(p.role(), "admin");
        p
    }

    fn id(&self) -> String {
        self.org.config().user_id
    }

    fn org_id(&self) -> String {
        self.org.config().org
    }

    fn role(&self) -> String {
        self.org.status().orgs[0].role.clone()
    }

    fn act(&self, action: Action) -> Result<Value, String> {
        let (name, args) = action.call(&self.org.org_id()?, "https://gitlab.com")?;
        self.org.change(name, args)
    }

    fn invite(&self, email: &str, role: &str, team: Option<&str>, team_role: &str) -> Result<String, String> {
        let args = json!({ "p_org": self.org_id(), "p_email": email, "p_role": role, "p_team": team, "p_team_role": team_role, "p_days": 7 });
        self.org.change("sheepdesk_org_invite", args).map(|v| v["code"].as_str().unwrap().into())
    }

    fn bring(&self, name: &str, role: &str, team: Option<&str>, team_role: &str) -> Person {
        let p = Person::new(name);
        let code = self.invite(&p.email().to_uppercase(), role, team, team_role).unwrap();
        // Como a pessoa digitaria: com hífens e minúsculas.
        let code = invite::clean_code(&code.to_lowercase().as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-"));
        p.org.join(&Invite { server: Person::server(), email: p.email(), code }, name, PASSWORD).unwrap();
        p
    }

    /// Fala direto com a API, como quem não usa o app. Devolve (código, corpo).
    fn raw(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let (server, token) = self.org.access().unwrap();
        raw(&server, Some(&token), method, path, body)
    }

    fn rows(&self, table: &str) -> Vec<Value> {
        let columns = if table == "org_invites" { "id,org_id,email,role,team_id,team_role,created_by,created_at,expires_at" } else { "*" };
        let (status, body) = self.raw("GET", &format!("{table}?select={columns}"), Value::Null);
        assert_eq!(status, 200, "{table}: {body}");
        body.as_array().unwrap().clone()
    }

    fn values(&self, table: &str, column: &str) -> BTreeSet<String> {
        self.rows(table).iter().map(|r| r[column].as_str().unwrap().to_string()).collect()
    }
}

impl Drop for Person {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn raw(server: &Server, token: Option<&str>, method: &str, path: &str, body: Value) -> (u16, Value) {
    let agent = crate::http::agent_with(Some(TIMEOUT));
    let url = format!("{}/rest/v1/{path}", server.url);
    let bearer = token.map(|t| format!("Bearer {t}"));
    macro_rules! ready {
        ($r:expr) => {{
            let r = $r.header("apikey", &server.key);
            if let Some(b) = &bearer { r.header("authorization", b) } else { r }
        }};
    }
    let mut res = match method {
        "GET" => ready!(agent.get(url)).call(),
        "DELETE" => ready!(agent.delete(url)).call(),
        "PATCH" => ready!(agent.patch(url)).header("content-type", "application/json").send(body.to_string()),
        _ => ready!(agent.post(url)).header("content-type", "application/json").send(body.to_string()),
    }
    .unwrap();
    let status = res.status().as_u16();
    (status, serde_json::from_str(&res.body_mut().read_to_string().unwrap()).unwrap_or(Value::Null))
}

fn sign_up(email: &str, data: Value) -> Result<Value, String> {
    mfa::auth(&Person::server(), "POST", "signup", None, json!({ "email": email, "password": PASSWORD, "data": data })).map_err(|e| e.text)
}

fn users() -> i64 {
    psql("select count(*) from auth.users").unwrap().parse().unwrap()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn said(result: Result<impl std::fmt::Debug, String>, code: &str) {
    let expected = server::text_of(&format!("sheepdesk_org:{code}")).unwrap();
    assert_eq!(result.unwrap_err(), expected, "{code}");
}

fn project(name: &str, address: &str, everyone: bool, teams: &[&str]) -> Action {
    Action::SaveProject { project: None, name: name.into(), address: address.into(), everyone, teams: teams.iter().map(|t| t.to_string()).collect() }
}

fn totp(secret: &str) -> String {
    let (mut acc, mut bits, mut key) = (0u32, 0, String::new());
    for c in secret.bytes() {
        acc = (acc << 5) | b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".iter().position(|b| *b == c).unwrap() as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            key += &format!("{:02x}", (acc >> bits) & 0xff);
            acc &= (1 << bits) - 1;
        }
    }
    let hex = psql(&format!("select encode(extensions.hmac(decode('{:016x}', 'hex'), decode('{key}', 'hex'), 'sha1'), 'hex')", now() / 30)).unwrap();
    let mac: Vec<u8> = (0..20).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
    let at = (mac[19] & 15) as usize;
    let n = u32::from_be_bytes([mac[at] & 0x7f, mac[at + 1], mac[at + 2], mac[at + 3]]);
    format!("{:06}", n % 1_000_000)
}

fn two_steps(p: &Person) {
    let enroll = serde_json::to_value(p.org.mfa_enroll().unwrap()).unwrap();
    p.org.step_up(&[enroll["factor"].as_str().unwrap().into()], &totp(enroll["secret"].as_str().unwrap())).unwrap();
    p.org.refresh().unwrap();
    assert_eq!(p.org.status().mfa, Mfa::On);
}

#[test]
#[ignore]
fn isolamento_completo() {
    // Do zero, e de novo, nos dois idiomas -----------------------------------------------------
    wipe();
    assert!(psql(&server::schema_sql()).unwrap().contains("\"version\""));
    let again = crate::i18n::with(crate::i18n::Lang::En, crate::i18n::Lang::En, server::schema_sql);
    assert!(psql(&again).unwrap().contains("\"version\""), "rodar de novo não muda nem quebra");
    std::thread::sleep(Duration::from_secs(2));
    // O SQL do acesso pessoal e o da organização não se misturam.
    psql("create table public.machines (id int)").unwrap();
    assert!(psql(&server::schema_sql()).unwrap_err().contains("PESSOAL"));
    psql("drop table public.machines").unwrap();

    let found = server::check(&Person::server()).unwrap();
    println!("{found:?}");
    assert!(found.schema == server::Schema::Current && found.hook == Some(server::Hook::On) && found.signups && !found.confirm_email);
    assert_eq!(users(), 0, "a conferência não cria conta");

    // Cadastro: só com convite ------------------------------------------------------------------
    for data in [json!({}), json!({ "sheepdesk_invite": "" }), json!({ "sheepdesk_invite": "A".repeat(32) }), json!({ "sheepdesk_invite": Value::Null }), json!({ "sheepdesk_invite": ["x"] }), json!({ "sheepdesk_invite": "' or true --" })] {
        assert!(sign_up("intruso@exemplo.com", data).unwrap_err().contains("invite_invalid"));
    }
    // Ninguém vira dono por chegar primeiro: criar a organização é só pelo SQL Editor.
    let server = Person::server();
    for path in ["rpc/bootstrap", "rpc/sheepdesk_org.bootstrap"] {
        assert_eq!(raw(&server, None, "POST", path, json!({ "p_org_name": "x", "p_email": "a@b.c", "p_code_hash": "00" })).0, 404, "{path}");
    }

    let ana = Person::found("ana", "Equipe");
    let zeca = Person::found("zeca", "Outra");
    assert_eq!(psql("select count(*) from auth.users u join auth.identities i on i.user_id = u.id where u.raw_user_meta_data ? 'sheepdesk_invite' or i.identity_data ? 'sheepdesk_invite'").unwrap(), "0", "o código usado não fica no cadastro");
    assert_eq!(psql("select count(*) from public.org_invites").unwrap(), "0", "convite usado some");

    // Convite de um não serve para outro, nem duas vezes, nem vencido.
    let bia_code = ana.invite("bia@exemplo.com", "dev", None, "dev").unwrap();
    let with = |code: &str| json!({ "sheepdesk_invite": code });
    assert!(sign_up("intruso@exemplo.com", with(&bia_code)).unwrap_err().contains("invite_invalid"));
    assert!(sign_up("bia@exemplo.com", with(&"B".repeat(32))).unwrap_err().contains("invite_invalid"));
    psql("update public.org_invites set expires_at = now() - interval '1 second'").unwrap();
    assert!(sign_up("bia@exemplo.com", with(&bia_code)).unwrap_err().contains("invite_expired"));
    let newer = ana.invite("bia@exemplo.com", "dev", None, "dev").unwrap();
    assert!(sign_up("bia@exemplo.com", with(&bia_code)).unwrap_err().contains("invite_invalid"), "convidar de novo cancela o anterior");
    ana.act(Action::RevokeInvite { invite: ana.rows("org_invites")[0]["id"].as_str().unwrap().into() }).unwrap();
    assert!(sign_up("bia@exemplo.com", with(&newer)).unwrap_err().contains("invite_invalid"), "cancelado não vale");
    assert_eq!(users(), 2);

    // As pessoas ----------------------------------------------------------------------------------
    let team = |p: &Person, name: &str| p.act(Action::SaveTeam { team: None, name: name.into() }).unwrap().as_str().unwrap().to_string();
    let (red, blue) = (team(&ana, "Vermelho"), team(&ana, "Azul"));
    let gray = team(&zeca, "Cinza");
    let bia = ana.bring("bia", "dev", Some(&red), "lead");
    let davi = ana.bring("davi", "dev", Some(&blue), "dev");
    let edu = ana.bring("edu", "lead", None, "dev");
    let fabi = ana.bring("fabi", "dev", None, "dev");
    let yuri = zeca.bring("yuri", "dev", Some(&gray), "dev");
    said(ana.act(Action::SaveTeam { team: None, name: " vermelho ".into() }), "name_taken");

    ana.act(project("Geral", "https://github.com/time/geral", true, &[])).unwrap();
    let red_api = bia.act(project("Api", "git@github.com:Time/Api.git", false, &[&red])).unwrap().as_str().unwrap().to_string();
    let blue_web = edu.act(project("Web", "https://gitlab.empresa.com:8443/a/b/web.git", false, &[&blue])).unwrap().as_str().unwrap().to_string();
    let hidden = ana.act(project("Sigilo", "https://github.com/time/sigilo", false, &[])).unwrap().as_str().unwrap().to_string();
    let theirs = zeca.act(project("Deles", "https://github.com/time/geral", true, &[])).unwrap().as_str().unwrap().to_string();
    let theirs_team = zeca.act(project("Deles 2", "https://github.com/time/api", false, &[&gray])).unwrap().as_str().unwrap().to_string();
    ana.invite("gil@exemplo.com", "admin", None, "dev").unwrap();
    zeca.invite("hugo@exemplo.com", "dev", None, "dev").unwrap();

    // Leitura: cada tabela, cada papel -------------------------------------------------------------
    for (p, teams, projects) in [
        (&ana, set(&["Azul", "Vermelho"]), set(&["Api", "Geral", "Sigilo", "Web"])),
        (&edu, set(&["Azul", "Vermelho"]), set(&["Api", "Geral", "Sigilo", "Web"])),
        (&bia, set(&["Vermelho"]), set(&["Api", "Geral"])),
        (&davi, set(&["Azul"]), set(&["Geral", "Web"])),
        (&fabi, set(&[]), set(&["Geral"])),
        (&zeca, set(&["Cinza"]), set(&["Deles", "Deles 2"])),
        (&yuri, set(&["Cinza"]), set(&["Deles", "Deles 2"])),
    ] {
        let who = &p.name;
        let mine = p.org_id();
        for table in TABLES {
            let key = if table == "organizations" { "id" } else { "org_id" };
            assert!(p.rows(table).iter().all(|r| r[key] == mine.as_str()), "{who} vê {table} de outra organização");
        }
        assert_eq!(p.rows("organizations").len(), 1, "{who}");
        assert_eq!(p.rows("org_members").len(), if mine == ana.org_id() { 5 } else { 2 }, "{who}");
        assert_eq!(p.values("org_teams", "name"), teams, "{who}");
        assert_eq!(p.values("org_projects", "name"), projects, "{who}");
        let visible = p.values("org_teams", "id");
        assert!(p.values("org_team_members", "team_id").is_subset(&visible) && p.values("org_project_teams", "team_id").is_subset(&visible), "{who} vê o time dos outros");
        let admin = who == "ana" || who == "zeca";
        assert_eq!(p.rows("org_invites").len(), usize::from(admin), "{who}");
        assert_eq!(p.rows("org_audit").is_empty(), !admin, "{who}");
        // O app lê por aqui, com o mesmo resultado.
        p.org.refresh().unwrap();
        let view = p.org.status().view.unwrap();
        assert_eq!(view["projects"].as_array().unwrap().len(), projects.len());
        assert_eq!(view["audit"].as_array().unwrap().is_empty(), !admin);
        assert_eq!(p.org.rpc("sheepdesk_org_snapshot", json!({ "p_org": if mine == ana.org_id() { zeca.org_id() } else { ana.org_id() } })).unwrap()["organization"], Value::Null, "{who} lê outra organização");
        // O hash do convite não sai nem para o administrador.
        for q in ["select=code_hash", "select=*", "select=id&code_hash=not.is.null", "select=id&order=code_hash"] {
            assert_eq!(p.raw("GET", &format!("org_invites?{q}"), Value::Null).1["code"], "42501", "{who} {q}");
        }
    }

    // Gravação direta nas tabelas: ninguém, nem administrador ----------------------------------------
    let anonymous = |method: &str, path: &str, body: Value| raw(&server, None, method, path, body);
    for table in TABLES {
        let row = if table == "organizations" { json!({ "name": "x" }) } else { json!({ "org_id": ana.org_id() }) };
        for (method, path) in [("POST", table.to_string()), ("PATCH", format!("{table}?org_id=eq.{}", ana.org_id())), ("DELETE", format!("{table}?org_id=eq.{}", ana.org_id()))] {
            let path = if table == "organizations" { path.replace("org_id", "id") } else { path };
            for p in [&ana, &bia, &fabi, &zeca] {
                assert_eq!(p.raw(method, &path, row.clone()).1["code"], "42501", "{} {method} {table}", p.name);
            }
            assert_eq!(anonymous(method, &path, row.clone()).1["code"], "42501", "sem login {method} {table}");
        }
        assert_eq!(anonymous("GET", &format!("{table}?select=org_id"), Value::Null).1["code"], if table == "organizations" { "42703" } else { "42501" }, "sem login lê {table}");
        assert_eq!(anonymous("GET", table, Value::Null).1["code"], "42501");
    }

    // Funções: sem login, nenhuma (menos a versão); as internas, ninguém ------------------------------
    let listed = psql("select p.proname || ' ' || coalesce((select json_object_agg(n, null)::text from unnest(p.proargnames) n), '{}') from pg_proc p where p.pronamespace = 'public'::regnamespace and p.proname like 'sheepdesk_org%'").unwrap();
    let mut seen = 0;
    for line in listed.lines() {
        let (name, args) = line.split_once(' ').unwrap();
        let args: Value = serde_json::from_str(args).unwrap();
        let (status, body) = anonymous("POST", &format!("rpc/{name}"), args.clone());
        if name == "sheepdesk_org_schema" {
            assert_eq!(status, 200);
            continue;
        }
        seen += 1;
        assert_eq!(body["code"], "42501", "sem login chama {name}: {body}");
        if name == "sheepdesk_org_before_user_created" {
            assert_eq!(ana.raw("POST", &format!("rpc/{name}"), args).1["code"], "42501", "o gancho é só do Auth");
        }
    }
    assert_eq!(seen, 25);
    for name in ["bootstrap", "drop_member", "require_role", "require_project", "require_standards", "log", "orgs", "code_hash"] {
        assert_eq!(ana.raw("POST", &format!("rpc/{name}"), json!({})).0, 404, "{name}");
        let schema = psql(&format!("select bool_or(has_function_privilege('authenticated', p.oid, 'execute')) from pg_proc p where p.pronamespace = 'sheepdesk_org'::regnamespace and p.proname = '{name}'")).unwrap();
        assert_eq!(schema == "t", name == "orgs", "{name}");
    }

    // Papéis: ninguém se promove -----------------------------------------------------------------------
    let role = |user: &Person, role: &str| Action::SetRole { user: user.id(), role: role.into() };
    for p in [&bia, &davi, &edu, &fabi] {
        said(p.act(role(p, "admin")), "forbidden");
        said(p.act(role(&ana, "dev")), "forbidden");
        said(p.act(Action::RemoveMember { user: ana.id() }), "forbidden");
        said(p.act(Action::Update { name: "Minha".into(), require_mfa: false }), "forbidden");
        said(p.invite("cumplice@exemplo.com", "admin", None, "dev"), "forbidden");
        said(p.org.rpc("sheepdesk_org_admin_info", json!({ "p_org": p.org_id() })).map_err(Fail::text), "forbidden");
        said(p.act(Action::RevokeInvite { invite: ana.rows("org_invites")[0]["id"].as_str().unwrap().into() }), "forbidden");
    }
    // De outra organização, nem o administrador: "não faz parte", sem dizer se existe.
    for (name, args) in [
        ("sheepdesk_org_set_role", json!({ "p_user": fabi.id(), "p_role": "admin" })),
        ("sheepdesk_org_set_role", json!({ "p_user": zeca.id(), "p_role": "admin" })),
        ("sheepdesk_org_remove_member", json!({ "p_user": fabi.id() })),
        ("sheepdesk_org_update", json!({ "p_name": "x", "p_require_mfa": false })),
        ("sheepdesk_org_update_me", json!({ "p_name": "x" })),
        ("sheepdesk_org_invite", json!({ "p_email": "a@b.c", "p_role": "admin", "p_team": null, "p_team_role": "dev", "p_days": 1 })),
        ("sheepdesk_org_revoke_invite", json!({ "p_invite": red })),
        ("sheepdesk_org_leave", json!({})),
        ("sheepdesk_org_save_team", json!({ "p_team": red, "p_name": "x" })),
        ("sheepdesk_org_delete_team", json!({ "p_team": red })),
        ("sheepdesk_org_set_team_member", json!({ "p_team": red, "p_user": zeca.id(), "p_role": "lead" })),
        ("sheepdesk_org_save_project", json!({ "p_project": red_api, "p_name": "x", "p_repo_key": "a.b/c", "p_clone_url": "https://a.b/c", "p_everyone": true, "p_teams": [] })),
        ("sheepdesk_org_delete_project", json!({ "p_project": red_api })),
        ("sheepdesk_org_about_me", json!({})),
        ("sheepdesk_org_admin_info", json!({})),
    ] {
        let mut args = args;
        args["p_org"] = json!(ana.org_id());
        said(zeca.org.rpc(name, args.clone()).map_err(Fail::text), "not_member");
        args["p_org"] = json!(USER);
        said(zeca.org.rpc(name, args).map_err(Fail::text), "not_member");
    }
    // Com a própria organização e coisas da outra: "não existe".
    said(zeca.act(role(&fabi, "admin")), "not_found");
    said(zeca.act(Action::RemoveMember { user: fabi.id() }), "not_found");
    said(zeca.act(Action::SaveTeam { team: Some(red.clone()), name: "x".into() }), "not_found");
    said(zeca.act(Action::DeleteTeam { team: red.clone() }), "not_found");
    said(zeca.act(Action::SetTeamMember { team: red.clone(), user: zeca.id(), role: Some("lead".into()) }), "not_found");
    said(zeca.act(Action::SetTeamMember { team: gray.clone(), user: fabi.id(), role: Some("dev".into()) }), "not_found");
    said(zeca.act(Action::DeleteProject { project: red_api.clone() }), "not_found");
    said(zeca.act(Action::SaveProject { project: Some(red_api.clone()), name: "x".into(), address: "https://a.com/x/y".into(), everyone: true, teams: vec![] }), "not_found");
    said(zeca.act(project("x", "https://a.com/x/y", false, &[&red])), "not_found");
    said(zeca.invite("a@b.c", "dev", Some(&red), "dev"), "not_found");
    said(zeca.act(Action::RevokeInvite { invite: ana.rows("org_invites")[0]["id"].as_str().unwrap().into() }), "not_found");

    // O lead de um time só mexe no dele -----------------------------------------------------------------
    let member = |team: &str, user: &Person, role: Option<&str>| Action::SetTeamMember { team: team.into(), user: user.id(), role: role.map(str::to_string) };
    bia.act(member(&red, &fabi, Some("dev"))).unwrap();
    fabi.org.refresh().unwrap();
    assert_eq!(fabi.values("org_projects", "name"), set(&["Api", "Geral"]));
    said(bia.act(member(&red, &fabi, Some("lead"))), "forbidden");
    said(bia.act(member(&red, &bia, None)), "forbidden");
    said(bia.act(member(&blue, &bia, Some("dev"))), "forbidden");
    said(bia.act(member(&blue, &davi, None)), "forbidden");
    said(fabi.act(member(&red, &fabi, Some("lead"))), "forbidden");
    said(davi.act(member(&red, &davi, Some("dev"))), "forbidden");
    said(bia.act(Action::SaveTeam { team: Some(red.clone()), name: "Meu".into() }), "forbidden");
    said(bia.act(Action::DeleteTeam { team: blue.clone() }), "forbidden");
    said(bia.act(project("x", "https://a.com/x/y", true, &[&red])), "forbidden");
    said(bia.act(project("x", "https://a.com/x/y", false, &[&red, &blue])), "forbidden");
    said(bia.act(project("x", "https://a.com/x/y", false, &[])), "forbidden");
    said(davi.act(project("x", "https://a.com/x/y", false, &[&blue])), "forbidden");
    for id in [&blue_web, &hidden] {
        said(bia.act(Action::DeleteProject { project: id.clone() }), "not_found");
        said(bia.act(Action::SaveProject { project: Some(id.clone()), name: "x".into(), address: "https://a.com/x/y".into(), everyone: false, teams: vec![red.clone()] }), "not_found");
    }
    said(davi.act(Action::DeleteProject { project: blue_web.clone() }), "not_found");
    said(bia.act(project("x", "https://github.com/TIME/api.git", false, &[&red])), "project_exists");
    // O mesmo repositório em SSH e HTTPS é um só, e o de outra organização não atrapalha.
    said(ana.act(project("x", "ssh://git@ssh.github.com:443/time/geral.git", false, &[])), "project_exists");
    bia.act(member(&red, &fabi, None)).unwrap();
    assert_eq!(fabi.values("org_projects", "name"), set(&["Geral"]));

    // O banco recusa endereço perigoso mesmo sem o app no meio.
    for (key, url) in [("github.com/x/y", "ext::sh -c id"), ("github.com/x/y", "https://u:p@github.com/x/y"), ("github.com/x/y", "-oX@h:x/y"), ("GitHub.com/x/y", "https://github.com/x/y"), ("github.com", "https://github.com/x"), ("github.com/../y", "https://github.com/x/y"), ("github.com/x/y", "file:///etc/passwd"), ("github.com/x/y", "https://github.com/x/y\n")] {
        let args = json!({ "p_org": ana.org_id(), "p_project": null, "p_name": "x", "p_repo_key": key, "p_clone_url": url, "p_everyone": true, "p_teams": [] });
        said(ana.org.rpc("sheepdesk_org_save_project", args).map_err(Fail::text), "bad_repo");
    }

    // Time apagado: os projetos dele fecham, em vez de abrir para todos.
    ana.act(Action::DeleteTeam { team: blue.clone() }).unwrap();
    assert_eq!(davi.values("org_projects", "name"), set(&["Geral"]));
    assert!(edu.values("org_projects", "name").contains("Web"));
    let _ = (theirs, theirs_team);

    // O que veem sobre mim -------------------------------------------------------------------------------
    let about = bia.org.rpc("sheepdesk_org_about_me", json!({ "p_org": bia.org_id() })).unwrap();
    assert_eq!(about["profile"]["email"], "bia@exemplo.com");
    assert_eq!(about["teams"], json!([{ "name": "Vermelho", "role": "lead" }]));
    assert!(about["audit"].as_array().unwrap().iter().all(|a| a["actor_name"] == "bia" || a["target"] == "bia"), "só o que fala dela: {about}");

    // Removido na hora, com o mesmo token ------------------------------------------------------------------
    let (_, token) = davi.org.access().unwrap();
    assert_eq!(raw(&server, Some(&token), "GET", "org_members?select=name", Value::Null).1.as_array().unwrap().len(), 5);
    ana.act(Action::RemoveMember { user: davi.id() }).unwrap();
    for table in TABLES {
        let q = if table == "org_invites" { "?select=id" } else { "" };
        assert_eq!(raw(&server, Some(&token), "GET", &format!("{table}{q}"), Value::Null), (200, json!([])), "removido lê {table}");
    }
    said(davi.org.rpc("sheepdesk_org_about_me", json!({ "p_org": ana.org_id() })).map_err(Fail::text), "not_member");
    davi.org.refresh().unwrap();
    assert!(davi.org.status().view.is_none() && davi.org.status().signed_in);
    said(davi.org.accept(&newer, "davi"), "invite_invalid");
    assert_eq!(ana.org.rpc("sheepdesk_org_admin_info", json!({ "p_org": ana.org_id() })).unwrap()["strangers"], 1);
    // Convidado de novo, volta com a mesma conta e o papel novo.
    let back = ana.invite("davi@exemplo.com", "lead", None, "dev").unwrap();
    said(fabi.org.accept(&back, "fabi"), "invite_invalid");
    davi.org.accept(&back, "Davi").unwrap();
    assert_eq!(davi.role(), "lead");
    said(ana.invite("davi@exemplo.com", "admin", None, "dev"), "already_member");
    said(davi.org.accept(&back, "Davi"), "invite_invalid");

    // Último administrador ---------------------------------------------------------------------------------
    said(ana.act(Action::Leave), "last_admin");
    said(ana.act(role(&ana, "dev")), "last_admin");
    said(ana.act(Action::RemoveMember { user: ana.id() }), "last_admin");
    ana.act(role(&edu, "admin")).unwrap();
    // Os dois se rebaixam ao mesmo tempo: um dos pedidos perde.
    for _ in 0..8 {
        let done: Vec<bool> = std::thread::scope(|s| {
            let jobs = [(&ana, &edu), (&edu, &ana)].map(|(a, b)| s.spawn(move || a.org.rpc("sheepdesk_org_set_role", json!({ "p_org": a.org_id(), "p_user": b.id(), "p_role": "dev" })).is_ok()));
            jobs.map(|j| j.join().unwrap()).to_vec()
        });
        assert_eq!(done.iter().filter(|d| **d).count(), 1, "{done:?}");
        psql(&format!("update public.org_members set role = 'admin' where user_id in ('{}', '{}')", ana.id(), edu.id())).unwrap();
    }
    // Administrador removido não volta por um convite que deixou pronto.
    let back_door = edu.invite("edu2@exemplo.com", "admin", None, "dev").unwrap();
    ana.act(Action::RemoveMember { user: edu.id() }).unwrap();
    assert!(sign_up("edu2@exemplo.com", with(&back_door)).unwrap_err().contains("invite_invalid"));

    // Segunda etapa exigida ----------------------------------------------------------------------------------
    said(ana.act(Action::Update { name: "Equipe".into(), require_mfa: true }), "mfa_yourself_first");
    two_steps(&ana);
    ana.act(Action::Update { name: "Equipe".into(), require_mfa: true }).unwrap();
    for table in TABLES {
        assert!(bia.rows(table).is_empty(), "sem a segunda etapa, lê {table}");
    }
    said(bia.act(Action::UpdateMe { name: "Bia".into() }), "mfa_required");
    bia.org.refresh().unwrap();
    let s = bia.org.status();
    assert!(s.view.is_none() && s.orgs[0].mfa_required && s.orgs[0].name == "Equipe");
    two_steps(&bia);
    assert_eq!(bia.org.status().view.unwrap()["members"].as_array().unwrap().len(), 4);
    // Só com a senha, numa conta com segunda etapa, nada aparece, exigida ou não.
    let password_only = bia.org.password(&server, &bia.email(), PASSWORD).unwrap()["access_token"].as_str().unwrap().to_string();
    for table in TABLES {
        let q = if table == "org_invites" { "?select=id" } else { "" };
        assert_eq!(raw(&server, Some(&password_only), "GET", &format!("{table}{q}"), Value::Null), (200, json!([])), "só com a senha lê {table}");
    }
    assert_eq!(raw(&server, Some(&password_only), "POST", "rpc/sheepdesk_org_me", json!({})).1, json!({ "state": "needs_code", "user_id": bia.id(), "orgs": [] }));
    // Trocar a senha pede a atual, com e sem segunda etapa.
    for p in [&bia, &fabi] {
        assert!(p.org.change_password("errada", "Outra-senha-9!").unwrap_err().contains("não confere"));
        p.org.change_password(PASSWORD, "Outra-senha-9!").unwrap();
        assert!(p.org.password(&server, &p.email(), PASSWORD).is_err());
        p.org.change_password("Outra-senha-9!", PASSWORD).unwrap();
        p.org.refresh().unwrap();
        assert!(p.org.status().signed_in);
    }
    // Quem não ativou ainda pode sair.
    fabi.act(Action::Leave).unwrap();
    assert!(fabi.org.status().orgs.is_empty());

    // Auditoria: tudo registrado, com nomes, e nada de uma organização na outra ----------------------------
    let events: BTreeSet<String> = ana.values("org_audit", "event");
    for e in ["org.created", "invite.bootstrap", "member.joined", "invite.created", "invite.revoked", "team.created", "team.deleted", "team.member_added", "team.member_removed", "project.created", "member.removed", "member.role", "member.left", "org.mfa_on"] {
        assert!(events.contains(e), "{e}: {events:?}");
    }
    // Perdeu todos os administradores: o dono do Supabase recupera, sem criar outra organização.
    psql(&format!("delete from auth.users where id = '{}'", ana.id())).unwrap();
    let nova = Person::new("nova");
    psql(&nova.org.founder_sql("equipe", &nova.email()).unwrap()).unwrap();
    let (email, code) = nova.org.founder.lock().unwrap().clone().unwrap();
    nova.org.join(&Invite { server: Person::server(), email, code }, "nova", PASSWORD).unwrap();
    assert_eq!(nova.org_id(), bia.org_id());
    assert!(nova.org.status().orgs[0].mfa_required, "a exigência vale para quem chega");
    println!("eventos: {events:?}");
}

/// Com o gancho DESLIGADO: qualquer um cria conta, e ela não vê nem faz nada.
#[test]
#[ignore]
fn com_o_gancho_desligado_a_conta_estranha_nao_tem_nada() {
    let found = server::check(&Person::server()).unwrap();
    assert_eq!(found.hook, Some(server::Hook::Off));
    let email = format!("estranho-{}@exemplo.com", now());
    let made = sign_up(&email, json!({ "role": "admin", "org_id": ORG })).unwrap();
    let token = made["access_token"].as_str().unwrap();
    let server = Person::server();
    for table in TABLES {
        let q = if table == "org_invites" { "?select=id" } else { "" };
        assert_eq!(raw(&server, Some(token), "GET", &format!("{table}{q}"), Value::Null), (200, json!([])), "{table}");
    }
    let orgs = psql("select id from public.organizations").unwrap();
    assert!(!orgs.is_empty());
    for org in orgs.lines() {
        for (name, args) in [("sheepdesk_org_update_me", json!({ "p_name": "x" })), ("sheepdesk_org_about_me", json!({})), ("sheepdesk_org_leave", json!({})), ("sheepdesk_org_admin_info", json!({}))] {
            let mut args = args;
            args["p_org"] = json!(org);
            assert_eq!(raw(&server, Some(token), "POST", &format!("rpc/{name}"), args).1["message"], "sheepdesk_org:not_member");
        }
        assert_eq!(raw(&server, Some(token), "POST", "rpc/sheepdesk_org_snapshot", json!({ "p_org": org })).1["organization"], Value::Null);
    }
    assert_eq!(raw(&server, Some(token), "POST", "rpc/sheepdesk_org_accept_invite", json!({ "p_code": "A".repeat(32), "p_name": "x" })).1["message"], "sheepdesk_org:invite_invalid");
    psql(&format!("delete from auth.users where email = '{email}'")).unwrap();
}

/// Banco na versão 1, com dados: o app novo funciona, a atualização não perde nada, e a revisão
/// respeita organização, time e papel.
#[test]
#[ignore]
fn revisao_em_equipe_e_atualizacao_da_versao_1() {
    for first in ["PSQL", "PSQL_OTHER"] {
        wipe();
        psql_with(first, &format!("begin;\n{}\ncommit;\nnotify pgrst, 'reload schema';", server::MIGRATIONS[0].1)).unwrap();
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(server::schema(&Person::server()).unwrap(), server::Schema::Outdated(1));
        upgrade_and_review(first == "PSQL");
    }
}

fn upgrade_and_review(owned_by_postgres: bool) {
    let team = |p: &Person, name: &str| p.act(Action::SaveTeam { team: None, name: name.into() }).unwrap().as_str().unwrap().to_string();
    let created = |r: Result<Value, String>| r.unwrap().as_str().unwrap().to_string();
    let (ana, zeca) = (Person::found("ana", "Equipe"), Person::found("zeca", "Outra"));
    let (red, blue) = (team(&ana, "Vermelho"), team(&ana, "Azul"));
    let (bia, davi) = (ana.bring("bia", "dev", Some(&red), "lead"), ana.bring("davi", "dev", Some(&blue), "dev"));
    let (edu, fabi) = (ana.bring("edu", "lead", None, "dev"), ana.bring("fabi", "dev", Some(&red), "dev"));
    let open = created(ana.act(project("Geral", "https://github.com/time/geral", true, &[])));
    let api = created(ana.act(project("Api", "https://github.com/time/api", false, &[&red])));
    let web = created(ana.act(project("Web", "https://gitlab.com/time/web", false, &[&blue])));
    let theirs = created(zeca.act(project("Deles", "https://github.com/time/geral", true, &[])));

    // App novo, banco antigo: tudo o que existia funciona, e o que é novo explica o que falta.
    assert!(ana.org.status().view.unwrap()["review"].is_null());
    assert_eq!(ana.org.status().schema, server::Schema::Outdated(1));
    let claim = |project: &str, number: u64, take: bool| Action::ClaimReview { project: project.into(), number, take };
    assert!(ana.act(claim(&open, 1, false)).unwrap_err().contains("desatualizado"));

    // Atualizar -------------------------------------------------------------------------------------
    let dump = || psql_with("PSQL_OTHER", "select jsonb_agg(t order by t::text) from (select to_jsonb(o) from public.organizations o union all select to_jsonb(m) from public.org_members m union all select to_jsonb(t) from public.org_teams t union all select to_jsonb(x) from public.org_team_members x union all select to_jsonb(p) from public.org_projects p union all select to_jsonb(y) from public.org_project_teams y union all select to_jsonb(a) from public.org_audit a) q (t)").unwrap();
    let before = dump();
    let sql = server::schema_sql();
    if owned_by_postgres {
        // O papel mais forte atualiza sem virar dono.
        assert!(psql_with("PSQL_OTHER", &sql).unwrap().contains("\"version\": 2"));
    } else {
        // O papel sem poder para isso não muda nada, e o erro diz qual usar.
        let error = psql(&sql).unwrap_err();
        assert!(error.contains("supabase_admin") && error.contains("Nada foi alterado"), "{error}");
        assert_eq!(server::schema(&Person::server()).unwrap(), server::Schema::Outdated(1));
        assert!(psql_with("PSQL_OTHER", &sql).unwrap().contains("\"version\": 2"));
    }
    let owners = psql("select string_agg(distinct tableowner, ',') from pg_tables where schemaname = 'public' and (tablename like 'org\\_%' or tablename = 'organizations')").unwrap();
    assert_eq!(owners, if owned_by_postgres { "postgres" } else { "supabase_admin" }, "um dono só");
    let owners = psql("select string_agg(distinct pg_get_userbyid(proowner), ',') from pg_proc where proname like 'sheepdesk_org%' or pronamespace = 'sheepdesk_org'::regnamespace").unwrap();
    assert_eq!(owners, if owned_by_postgres { "postgres" } else { "supabase_admin" });
    assert_eq!(dump(), before, "nenhum dado mudou");
    // De novo, com qualquer papel: nada a fazer.
    for who in ["PSQL", "PSQL_OTHER"] {
        assert!(psql_with(who, &sql).unwrap().contains("\"version\": 2"));
    }
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(psql("select count(*) from pg_class c join pg_namespace n on n.oid = c.relnamespace where n.nspname = 'public' and c.relkind = 'r' and c.relname like 'org%' and not c.relrowsecurity").unwrap(), "0", "RLS em todas");
    for p in [&ana, &bia, &davi, &edu, &fabi, &zeca] {
        p.org.refresh().unwrap();
        assert_eq!(p.org.status().view.unwrap()["review"], json!({ "settings": [], "rules": [], "claims": [], "pre_reviews": [] }), "{}", p.name);
    }

    // Configuração -------------------------------------------------------------------------------------
    let settings = |project: Option<&str>, reviewers: Option<&str>, block: &str| Action::SaveReviewSettings {
        project: project.map(str::to_string), reviewers: reviewers.map(str::to_string), pre_review: Some("required".into()), block_severity: Some(block.into()), max_lines: Some(400),
    };
    edu.act(settings(None, Some("anyone"), "none")).unwrap();
    edu.act(settings(None, Some("anyone"), "alto")).unwrap();
    bia.act(settings(Some(&api), Some("leads"), "urgente")).unwrap();
    ana.act(settings(Some(&web), Some("codeowners"), "none")).unwrap();
    for p in [&bia, &davi, &fabi] {
        said(p.act(settings(None, Some("anyone"), "none")), "forbidden");
    }
    said(fabi.act(settings(Some(&api), Some("anyone"), "none")), "forbidden");
    said(bia.act(settings(Some(&open), Some("anyone"), "none")), "forbidden");
    said(bia.act(settings(Some(&web), Some("anyone"), "none")), "not_found");
    said(zeca.act(settings(Some(&api), Some("anyone"), "none")), "not_found");
    said(ana.act(settings(None, Some("qualquer"), "none")), "bad_settings");
    said(ana.act(settings(None, Some("anyone"), "crítico")), "bad_settings");
    said(ana.act(settings(None, None, "none")), "bad_settings");
    assert_eq!(psql("select count(*) from public.org_review_settings where project_id is null").unwrap(), "1", "um padrão por organização");

    // Regras --------------------------------------------------------------------------------------------
    let rule = |id: Option<&str>, project: Option<&str>, body: &str| Action::SaveRule { rule: id.map(str::to_string), project: project.map(str::to_string), body: body.into(), source_url: None, active: true };
    let general = created(edu.act(rule(None, None, "Todo endpoint novo tem teste.")));
    let of_api = created(bia.act(Action::SaveRule { rule: None, project: Some(api.clone()), body: "  Sem SQL\r\nmontado\tcom texto. ".into(), source_url: Some("https://github.com/time/api/pull/3#discussion_r1".into()), active: true }));
    let of_web = created(ana.act(rule(None, Some(&web), "Sem any.")));
    assert_eq!(psql(&format!("select body from public.org_rules where id = '{of_api}'")).unwrap(), "Sem SQL\nmontado com texto.");
    said(bia.act(rule(None, None, "x")), "forbidden");
    said(bia.act(rule(Some(&general), Some(&api), "tomada")), "forbidden");
    said(bia.act(rule(None, Some(&web), "x")), "not_found");
    said(fabi.act(rule(None, Some(&api), "x")), "forbidden");
    said(fabi.act(Action::DeleteRule { rule: of_api.clone() }), "forbidden");
    said(bia.act(Action::DeleteRule { rule: general.clone() }), "forbidden");
    said(bia.act(Action::DeleteRule { rule: of_web.clone() }), "not_found");
    for id in [&general, &of_api] {
        said(zeca.act(rule(Some(id), None, "x")), "not_found");
        said(zeca.act(Action::DeleteRule { rule: id.clone() }), "not_found");
    }
    said(ana.act(rule(None, None, " \n ")), "bad_rule");
    said(ana.act(rule(None, None, &"x".repeat(601))), "bad_rule");
    said(ana.act(Action::SaveRule { rule: None, project: None, body: "x".into(), source_url: Some("javascript:alert(1)".into()), active: true }), "bad_rule");
    psql_with("PSQL_OTHER", &format!("insert into public.org_rules (org_id, body) select '{}', 'r' || n from generate_series(1, 200) n", zeca.org_id())).unwrap();
    said(zeca.act(rule(None, None, "uma a mais")), "too_many_rules");

    // Estou revisando --------------------------------------------------------------------------------------
    said(fabi.act(claim(&api, 7, false)), "not_reviewer");
    bia.act(claim(&api, 7, false)).unwrap();
    bia.act(claim(&api, 7, false)).unwrap();
    said(edu.act(claim(&api, 7, false)), "claimed");
    edu.act(claim(&api, 7, true)).unwrap();
    bia.act(Action::ReleaseReview { project: api.clone(), number: 7 }).unwrap();
    assert_eq!(psql("select count(*) from public.org_review_claims").unwrap(), "1", "ninguém solta o que é de outro");
    said(davi.act(claim(&api, 7, true)), "not_found");
    said(zeca.act(claim(&api, 7, true)), "not_found");
    said(ana.act(claim(&open, 0, false)), "not_found");
    davi.act(claim(&open, 1, false)).unwrap();
    davi.act(claim(&web, 2, false)).unwrap();
    zeca.act(claim(&theirs, 1, false)).unwrap();
    // Com o tempo, some sozinho.
    psql_with("PSQL_OTHER", &format!("update public.org_review_claims set since = now() - interval '15 days' where project_id = '{open}'")).unwrap();
    ana.org.refresh().unwrap();
    assert_eq!(ana.org.status().view.unwrap()["review"]["claims"].as_array().unwrap().len(), 2);
    ana.act(claim(&open, 1, false)).unwrap();

    // Pré-review ----------------------------------------------------------------------------------------------
    let sha = "a".repeat(40);
    let pre = |p: &Person, project: &str, args: Value| {
        let mut all = json!({ "p_org": p.org_id(), "p_project": project, "p_branch": "feat/x", "p_head": sha, "p_open": { "urgente": 0, "alto": 1 }, "p_dismissed": [] });
        all.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
        p.org.rpc("sheepdesk_org_save_pre_review", all).map_err(Fail::text)
    };
    // Só entra o que é conhecido, no tamanho certo: código e diff não têm onde ficar.
    pre(&fabi, &api, json!({ "p_open": { "alto": 2, "baixo": -5, "codigo": "x" }, "p_dismissed": [{ "severity": "alto", "title": "t".repeat(900), "file": "src/a.rs", "line": 9, "reason": "não se\naplica", "patch": "segredo" }] })).unwrap();
    let saved: Value = serde_json::from_str(&psql("select to_jsonb(r) from public.org_pre_reviews r").unwrap()).unwrap();
    assert_eq!(saved["open_counts"], json!({ "urgente": 0, "alto": 2, "medio": 0, "baixo": 0 }));
    assert_eq!(saved["dismissed"][0]["title"].as_str().unwrap().len(), 200);
    assert!(!saved.to_string().contains("segredo") && saved["dismissed"][0]["reason"] == "não se aplica");
    pre(&fabi, &api, json!({ "p_head": "b".repeat(40) })).unwrap();
    assert_eq!(psql("select count(*) from public.org_pre_reviews").unwrap(), "1", "um por branch");
    pre(&davi, &web, json!({})).unwrap();
    pre(&zeca, &theirs, json!({})).unwrap();
    for bad in [json!({ "p_head": "zzz" }), json!({ "p_branch": "" }), json!({ "p_open": { "alto": "muitos" } }), json!({ "p_dismissed": { "a": 1 } })] {
        said(pre(&fabi, &api, bad), "bad_pre_review");
    }
    said(pre(&davi, &api, json!({})), "not_found");
    said(pre(&zeca, &api, json!({})), "not_found");

    // De outra organização, nada ---------------------------------------------------------------------------------
    for (name, args) in [
        ("sheepdesk_org_save_review_settings", json!({ "p_project": null, "p_reviewers": "anyone", "p_pre_review": "off", "p_block": "none", "p_max_lines": null })),
        ("sheepdesk_org_save_review_settings", json!({ "p_project": api, "p_reviewers": "anyone", "p_pre_review": "off", "p_block": "none", "p_max_lines": null })),
        ("sheepdesk_org_save_rule", json!({ "p_rule": null, "p_project": null, "p_body": "x", "p_source": null, "p_active": true })),
        ("sheepdesk_org_delete_rule", json!({ "p_rule": general })),
        ("sheepdesk_org_claim_review", json!({ "p_project": api, "p_number": 7, "p_take": true })),
        ("sheepdesk_org_release_review", json!({ "p_project": api, "p_number": 7 })),
        ("sheepdesk_org_save_pre_review", json!({ "p_project": api, "p_branch": "x", "p_head": sha, "p_open": {}, "p_dismissed": [] })),
    ] {
        let mut args = args;
        args["p_org"] = json!(ana.org_id());
        said(zeca.org.rpc(name, args).map_err(Fail::text), "not_member");
    }
    assert_eq!(zeca.org.rpc("sheepdesk_org_review_state", json!({ "p_org": ana.org_id() })).unwrap(), json!({ "settings": [], "rules": [], "claims": [], "pre_reviews": [] }));

    // Leitura: cada tabela, cada papel --------------------------------------------------------------------------------
    for (p, rules, configured, claims, branches) in [(&ana, 3, 3, 3, 2), (&edu, 3, 3, 3, 2), (&bia, 2, 2, 2, 1), (&fabi, 2, 2, 2, 1), (&davi, 2, 2, 2, 1), (&zeca, 200, 0, 1, 1)] {
        let mine = p.org_id();
        for (table, count) in [("org_rules", rules), ("org_review_settings", configured), ("org_review_claims", claims), ("org_pre_reviews", branches)] {
            let rows = p.rows(table);
            assert!(rows.iter().all(|r| r["org_id"] == mine.as_str()), "{} vê {table} de outra organização", p.name);
            assert_eq!(rows.len(), count, "{} em {table}", p.name);
        }
        p.org.refresh().unwrap();
        let review = p.org.status().view.unwrap()["review"].clone();
        assert_eq!(review["rules"].as_array().unwrap().len(), rules);
        assert_eq!(review["pre_reviews"].as_array().unwrap().len(), branches);
    }
    // Quem é do Azul não vê o que é do Vermelho, e o contrário.
    assert!(davi.values("org_rules", "body").contains("Sem any.") && !bia.values("org_rules", "body").contains("Sem any."));

    // Sobre mim, e a saída ----------------------------------------------------------------------------------------------
    let about = fabi.org.rpc("sheepdesk_org_about_me", json!({ "p_org": fabi.org_id() })).unwrap();
    assert_eq!((about["pre_reviews"][0]["project"].as_str(), about["claims"].as_array().unwrap().len()), (Some("Api"), 0));
    assert_eq!(edu.org.rpc("sheepdesk_org_about_me", json!({ "p_org": edu.org_id() })).unwrap()["claims"][0]["number"], 7);
    let (server, token) = fabi.org.access().unwrap();
    ana.act(Action::RemoveMember { user: fabi.id() }).unwrap();
    ana.act(Action::RemoveMember { user: edu.id() }).unwrap();
    for table in TABLES.iter().skip(8) {
        assert_eq!(raw(&server, Some(&token), "GET", table, Value::Null), (200, json!([])), "removida lê {table}");
    }
    assert_eq!(psql(&format!("select (select count(*) from public.org_pre_reviews where project_id = '{api}') + (select count(*) from public.org_review_claims where project_id = '{api}')")).unwrap(), "0", "o que era da pessoa sai com ela");
    let events = ana.values("org_audit", "event");
    for e in ["review.settings", "rule.created"] {
        assert!(events.contains(e), "{e}");
    }
    assert!(!events.iter().any(|e| e.contains("claim") || e.contains("pre_review")), "a auditoria não acompanha o dia de ninguém");
    bia.act(settings(Some(&api), None, "none")).unwrap();
    bia.act(Action::DeleteRule { rule: of_api }).unwrap();
    // Projeto apagado leva o que é dele.
    ana.act(Action::DeleteProject { project: web.clone() }).unwrap();
    assert_eq!(psql(&format!("select (select count(*) from public.org_rules where project_id = '{web}') + (select count(*) from public.org_review_settings where project_id = '{web}') + (select count(*) from public.org_pre_reviews where project_id = '{web}')")).unwrap(), "0");
    // Um app que só conhece a versão 1 continua lendo tudo o que lia.
    let old = ana.org.rpc("sheepdesk_org_snapshot", json!({ "p_org": ana.org_id() })).unwrap();
    assert!(old["projects"].as_array().unwrap().len() == 2 && old["members"].as_array().unwrap().len() == 3);
    assert_eq!(raw(&server, None, "POST", "rpc/sheepdesk_org_schema", json!({})).1["min_app"], 1);
}
