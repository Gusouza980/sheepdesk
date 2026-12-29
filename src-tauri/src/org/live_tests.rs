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
const TABLES: [&str; 36] = [
    "organizations", "org_members", "org_teams", "org_team_members", "org_projects", "org_project_teams", "org_invites", "org_audit",
    "org_review_settings", "org_rules", "org_review_claims", "org_pre_reviews",
    "org_skill_settings", "org_skills", "org_skill_versions", "org_skill_files", "org_kit_skills",
    "org_kit_env", "org_kit_steps", "org_handoffs", "org_handoff_replies", "org_dailies",
    "org_task_settings", "org_environments", "org_servers", "org_incidents", "org_incident_notes",
    "org_devices", "org_config_publishers", "org_config_versions", "org_config_contents", "org_config_requests", "org_config_grants",
    "org_config_readers", "org_config_settled",
    "org_kit_recipes",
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
    assert_eq!(seen, 72);
    for name in ["bootstrap", "drop_member", "require_role", "require_project", "require_standards", "log", "orgs", "code_hash", "managed_skills", "require_skill_scope", "safe_path", "keep_version", "my_handoffs", "require_handoff", "purge_work", "env_note_ok", "host_ok", "log_dirs_ok", "purge_incidents", "require_incident", "check_owner", "fold", "key_ok", "from_base64", "to_base64", "sees_project", "config_projects", "my_devices", "config_devices", "require_config", "require_device", "keep_grant", "empty_config", "keep_reader", "config_left", "recipe_text_ok", "recipe_number_ok", "recipe_ok"] {
        assert_eq!(ana.raw("POST", &format!("rpc/{name}"), json!({})).0, 404, "{name}");
        let schema = psql(&format!("select bool_or(has_function_privilege('authenticated', p.oid, 'execute')) from pg_proc p where p.pronamespace = 'sheepdesk_org'::regnamespace and p.proname = '{name}'")).unwrap();
        assert_eq!(schema == "t", ["orgs", "managed_skills", "my_handoffs", "fold", "to_base64", "sees_project", "config_projects", "my_devices", "config_devices", "config_left"].contains(&name), "{name}");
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
        assert!(psql_with("PSQL_OTHER", &sql).unwrap().contains(&format!("\"version\": {}", server::SCHEMA)));
    } else {
        // O papel sem poder para isso não muda nada, e o erro diz qual usar.
        let error = psql(&sql).unwrap_err();
        assert!(error.contains("supabase_admin") && error.contains("Nada foi alterado"), "{error}");
        assert_eq!(server::schema(&Person::server()).unwrap(), server::Schema::Outdated(1));
        assert!(psql_with("PSQL_OTHER", &sql).unwrap().contains(&format!("\"version\": {}", server::SCHEMA)));
    }
    let owners = psql("select string_agg(distinct tableowner, ',') from pg_tables where schemaname = 'public' and (tablename like 'org\\_%' or tablename = 'organizations')").unwrap();
    assert_eq!(owners, if owned_by_postgres { "postgres" } else { "supabase_admin" }, "um dono só");
    let owners = psql("select string_agg(distinct pg_get_userbyid(proowner), ',') from pg_proc where proname like 'sheepdesk_org%' or pronamespace = 'sheepdesk_org'::regnamespace").unwrap();
    assert_eq!(owners, if owned_by_postgres { "postgres" } else { "supabase_admin" });
    assert_eq!(dump(), before, "nenhum dado mudou");
    // De novo, com qualquer papel: nada a fazer.
    for who in ["PSQL", "PSQL_OTHER"] {
        assert!(psql_with(who, &sql).unwrap().contains(&format!("\"version\": {}", server::SCHEMA)));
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

// Biblioteca de skills ---------------------------------------------------------------------------------

fn upload(files: &[(&str, &str)]) -> (Value, String) {
    let files: Vec<_> = files.iter().map(|(p, t)| crate::agent_skills::pack::Item { path: p.to_string(), bytes: t.as_bytes().to_vec() }).collect();
    let sent = files.iter().map(|f| json!({ "path": f.path, "content": crate::httpclient::base64_encode(&f.bytes) })).collect();
    (Value::Array(sent), crate::agent_skills::pack::Package::new(files).hash())
}

fn main_md(name: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: Uma skill\n---\n{body}\n")
}

/// Publica direto na API, como faria quem não usa o app.
fn publish(p: &Person, name: &str, body: &str, extra: &[(&str, &str)], change: Value) -> Result<Value, String> {
    let main = main_md(name, body);
    let mut all = vec![("SKILL.md", main.as_str())];
    all.extend(extra);
    let (files, hash) = upload(&all);
    let mut args = json!({ "p_org": p.org_id(), "p_skill": null, "p_team": null, "p_project": null, "p_name": name, "p_description": "Uma skill", "p_changelog": "mudou", "p_files": files, "p_hash": hash });
    args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    p.org.rpc("sheepdesk_org_publish_skill", args).map_err(Fail::text)
}

/// Banco na versão 2, com dados: a atualização não perde nada, e a biblioteca respeita organização,
/// time, papel e aprovação.
#[test]
#[ignore]
fn biblioteca_de_skills_e_atualizacao_da_versao_2() {
    for first in ["PSQL", "PSQL_OTHER"] {
        wipe();
        psql_with(first, &format!("begin;\n{}\n{}\ncommit;\nnotify pgrst, 'reload schema';", server::MIGRATIONS[0].1, server::MIGRATIONS[1].1)).unwrap();
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(server::schema(&Person::server()).unwrap(), server::Schema::Outdated(2));
        upgrade_and_share();
    }
}

fn upgrade_and_share() {
    let created = |r: Result<Value, String>| r.unwrap().as_str().unwrap().to_string();
    let team = |p: &Person, name: &str| created(p.act(Action::SaveTeam { team: None, name: name.into() }));
    let (ana, zeca) = (Person::found("ana", "Equipe"), Person::found("zeca", "Outra"));
    let (red, blue) = (team(&ana, "Vermelho"), team(&ana, "Azul"));
    let (bia, davi) = (ana.bring("bia", "dev", Some(&red), "lead"), ana.bring("davi", "dev", Some(&blue), "dev"));
    let (edu, fabi) = (ana.bring("edu", "lead", None, "dev"), ana.bring("fabi", "dev", Some(&red), "dev"));
    let open = created(ana.act(project("Geral", "https://github.com/time/geral", true, &[])));
    let api = created(ana.act(project("Api", "https://github.com/time/api", false, &[&red])));
    let web = created(ana.act(project("Web", "https://github.com/time/web", false, &[&blue])));
    ana.act(Action::SaveRule { rule: None, project: None, body: "Regra antiga.".into(), source_url: None, active: true }).unwrap();

    // App novo, banco na versão 2: a revisão segue, e a biblioteca explica o que falta.
    let view = ana.org.status().view.unwrap();
    assert!(view["skills"].is_null() && view["review"]["rules"].as_array().unwrap().len() == 1);
    assert!(publish(&ana, "x", "x", &[], json!({})).unwrap_err().contains("desatualizado"));
    let old = ["organizations", "org_members", "org_teams", "org_team_members", "org_projects", "org_project_teams", "org_rules", "org_audit"];
    let dump = || old.map(|t| psql_with("PSQL_OTHER", &format!("select jsonb_agg(to_jsonb(t) order by t::text) from public.{t} t")).unwrap());
    let before = dump();
    assert!(psql_with("PSQL_OTHER", &server::schema_sql()).unwrap().contains(&format!("\"version\": {}", server::SCHEMA)));
    assert_eq!(dump(), before, "nenhum dado mudou");
    let owners = psql("select count(distinct o) from (select tableowner o from pg_tables where schemaname = 'public' and (tablename like 'org\\_%' or tablename = 'organizations') union select pg_get_userbyid(proowner) from pg_proc where proname like 'sheepdesk_org%' or pronamespace = 'sheepdesk_org'::regnamespace) x").unwrap();
    assert_eq!(owners, "1", "um dono só");
    std::thread::sleep(Duration::from_secs(2));
    for p in [&ana, &bia, &davi, &edu, &fabi, &zeca] {
        p.org.refresh().unwrap();
        assert_eq!(p.org.status().view.unwrap()["skills"], json!({ "approval": "scripts", "skills": [], "kit": [] }), "{}", p.name);
    }

    // Banco e app conferem igual ------------------------------------------------------------------------
    let ask = |function: &str, text: &str| psql_with("PSQL_OTHER", &format!("select sheepdesk_org.{function}(convert_from(decode('{}', 'hex'), 'UTF8'))", text.bytes().map(|b| format!("{b:02x}")).collect::<String>())).unwrap() == "t";
    for path in ["SKILL.md", "a/b.sh", "", "../x", "a/../b", "/x", "a//b", "a/", "con.txt", "a/COM1", "aux .txt", "lpt9.md", "com10.md", "x.", "x ", " x", "-rf", "a\\b", "a:b", "ação.md", ".git/x", ".github/x.yml", ".env", ".env.local", ".env.example", ".ENV.Example", "id_rsa", "id_rsa.pub", "a.PEM", ".ssh/x", "secrets/x", "x.pyc", "a/b/c/d/e/f/g/h", "a/b/c/d/e/f/g/h/i", "a\nb", "a b (1).txt", "node_modules/x", ".DS_Store", &"a".repeat(100), &"a".repeat(101)] {
        assert_eq!(ask("safe_path", path), crate::agent_skills::pack::safe_path(path), "{path:?}");
    }
    for path in ["a.md", "a.sh", "Makefile", "LICENSE", "x/package.json", "x/dados.json", ".mcp.json", "mcp.json", "settings.local.json", "a.PNG", "a.svg", "a.html", "sem", ".bashrc", "a.tar.gz", "hooks.JSON"] {
        for text in ["x", "#!x"] {
            assert_eq!(psql_with("PSQL_OTHER", &format!("select sheepdesk_org.runs_code('{path}', '{text}')")).unwrap() == "t", crate::agent_skills::pack::runs_code(path, text.as_bytes()), "{path} {text}");
        }
    }
    for text in ["---\nname: a\n---\nhooks", "---\nname: a\nhooks: 1\n---\n", "---\r\nname: a\r\n---\r\nx", "---\nname: a\nAllowed-Tools: x\n---\n", "---\n\"\\x68ooks\": 1\n---\n", "nada", "\u{feff}---\nname: a\n---\n", "---\na: b\n---\n!`id`", "---\na: b\n---\n > ```!\nid", "---\na: b\n---\n```sh\nid", "---\na: b\n---\nx\n---\nhooks\n---\n", "---\n---\nx"] {
        assert_eq!(ask("skill_commands", text), crate::agent_skills::pack::skill_commands(text), "{text:?}");
    }

    // Publicar: o alcance e a aprovação -------------------------------------------------------------------
    let ids = |v: Value| (v["skill"].as_str().unwrap().to_string(), v["version"].as_str().unwrap().to_string(), v["pending"] == true);
    let script = [("scripts/x.sh", "#!/bin/sh\necho oi\n")];
    let (general, general_1, pending) = ids(publish(&fabi, "revisar", "um", &[], json!({})).unwrap());
    assert!(!pending, "só texto: sai na hora no padrão");
    let (risky, risky_1, pending) = ids(publish(&fabi, "limpar", "um", &script, json!({})).unwrap());
    assert!(pending, "com script, espera");
    assert!(ids(publish(&fabi, "carregar", "!`id`", &[], json!({})).unwrap()).2, "comando ao carregar também espera");
    let (of_red, red_1, pending) = ids(publish(&bia, "do-time", "um", &script, json!({ "p_team": red })).unwrap());
    assert!(!pending, "quem lidera o time publica direto");
    let (of_api, api_1, _) = ids(publish(&fabi, "da-api", "um", &[], json!({ "p_project": api })).unwrap());
    let (of_web, web_1, _) = ids(publish(&davi, "da-api", "um", &[], json!({ "p_project": web })).unwrap());
    let (theirs, theirs_1, _) = ids(publish(&zeca, "revisar", "deles", &[], json!({})).unwrap());
    said(publish(&fabi, "x", "x", &[], json!({ "p_team": blue })), "not_found");
    said(publish(&fabi, "x", "x", &[], json!({ "p_project": web })), "not_found");
    said(publish(&zeca, "x", "x", &[], json!({ "p_project": api })), "not_found");
    said(publish(&zeca, "x", "x", &[], json!({ "p_team": red })), "not_found");
    said(publish(&zeca, "x", "x", &[], json!({ "p_org": ana.org_id() })), "not_member");
    said(publish(&zeca, "revisar", "x", &[], json!({ "p_skill": general })), "not_found");
    said(publish(&ana, "x", "x", &[], json!({ "p_project": api, "p_team": red })), "bad_package");
    said(publish(&davi, "revisar", "outra", &[], json!({})), "skill_exists");
    said(publish(&fabi, "outro-nome", "x", &[], json!({ "p_skill": general })), "bad_package");
    said(publish(&fabi, "revisar", "um", &[], json!({ "p_skill": general })), "same_version");
    // Nome repetido em outro alcance não é erro: dizer contaria o que o outro time tem.
    ids(publish(&bia, "revisar", "do time", &[], json!({ "p_team": red })).unwrap());

    // O banco recusa pacote ruim mesmo sem o app no meio.
    for bad in ["../fora", "/etc/x", "a\\b", "CON", "a/.env", "chave.pem", "skill.md", "x/../../y", ".git/hooks/pre-commit", "ação"] {
        said(publish(&fabi, "ruim", "x", &[(bad, "x")], json!({})), "bad_path");
    }
    for clash in [[("A.md", "x"), ("a.md", "y")], [("docs", "x"), ("docs/a.md", "y")], [("Docs/a.md", "x"), ("docs/b.md", "y")], [("a.md", "x"), ("a.md", "y")]] {
        said(publish(&fabi, "ruim", "x", &clash, json!({})), "bad_path");
    }
    said(publish(&fabi, "ruim", "x", &[], json!({ "p_hash": "0".repeat(64) })), "bad_package");
    said(publish(&fabi, "ruim", "x", &[], json!({ "p_files": [{ "path": "SKILL.md", "content": "%%%" }] })), "bad_package");
    said(publish(&fabi, "ruim", "x", &[], json!({ "p_files": [{ "path": "SKILL.md" }] })), "bad_package");
    said(publish(&fabi, "ruim", "x", &[], json!({ "p_files": [7] })), "bad_path");
    said(publish(&fabi, "ruim", "x", &[], json!({ "p_files": {} })), "package_limits");
    for name in ["Ruim", "../x", "", "a--b"] {
        said(publish(&fabi, name, "x", &[], json!({})), "bad_package");
    }
    let (alone, hash) = upload(&[("LEIA.md", "x")]);
    said(publish(&fabi, "ruim", "x", &[], json!({ "p_files": alone, "p_hash": hash })), "bad_package");
    let big = "x".repeat(1024 * 1024 + 1);
    said(publish(&fabi, "ruim", "x", &[("a.txt", &big)], json!({})), "package_limits");
    assert_eq!(psql("select count(*) from public.org_skills where name = 'ruim'").unwrap(), "0", "nada fica pela metade");
    // No limite, cabe, com folga de tempo.
    let full: Vec<String> = (0..4).map(|i| char::from(b'a' + i).to_string().repeat(1024 * 1024 - 100)).collect();
    let started = std::time::Instant::now();
    let args = [("1.txt", full[0].as_str()), ("2.txt", &full[1]), ("3.txt", &full[2]), ("4.txt", &full[3])];
    let (_, whole, _) = ids(publish(&ana, "grande", "x", &args, json!({})).unwrap());
    println!("publicar 4 MB: {:?}", started.elapsed());
    let got = ana.org.rpc("sheepdesk_org_skill_files", json!({ "p_org": ana.org_id(), "p_version": whole })).unwrap();
    assert_eq!(got.as_array().unwrap().len(), 5);

    // Quem vê o quê ------------------------------------------------------------------------------------------
    let content = |p: &Person, version: &str| p.org.rpc("sheepdesk_org_skill_files", json!({ "p_org": p.org_id(), "p_version": version })).unwrap().as_array().unwrap().len();
    for (version, who) in [
        (&general_1, vec!["ana", "edu", "bia", "davi", "fabi"]),
        (&risky_1, vec!["ana", "edu", "fabi"]),
        (&red_1, vec!["ana", "edu", "bia", "fabi"]),
        (&api_1, vec!["ana", "edu", "bia", "fabi"]),
        (&web_1, vec!["ana", "edu", "davi"]),
        (&theirs_1, vec!["zeca"]),
    ] {
        for p in [&ana, &edu, &bia, &davi, &fabi, &zeca] {
            let sees = who.contains(&p.name.as_str());
            assert_eq!(content(p, version) > 0, sees, "{} {version}", p.name);
            assert_eq!(p.values("org_skill_versions", "id").contains(version), sees, "{} {version}", p.name);
            assert_eq!(p.values("org_skill_files", "version_id").contains(version), sees, "{} {version}", p.name);
        }
    }
    assert!(!davi.values("org_skills", "id").contains(&of_red) && !davi.values("org_skills", "id").contains(&of_api) && !fabi.values("org_skills", "id").contains(&of_web));
    assert_eq!(zeca.values("org_skills", "id"), set(&[&theirs]));
    assert_eq!(zeca.org.rpc("sheepdesk_org_skills_state", json!({ "p_org": ana.org_id() })).unwrap()["skills"], json!([]));
    assert_eq!(zeca.org.rpc("sheepdesk_org_skill_files", json!({ "p_org": ana.org_id(), "p_version": general_1 })).unwrap(), json!([]));

    // Aprovar --------------------------------------------------------------------------------------------------
    let hash_of = |version: &str| psql(&format!("select hash from public.org_skill_versions where id = '{version}'")).unwrap();
    let decide = |version: &str, hash: &str, approve: bool| Action::DecideSkill { version: version.into(), hash: hash.into(), approve, reason: "li".into() };
    for p in [&fabi, &bia, &davi] {
        said(p.act(decide(&risky_1, &hash_of(&risky_1), true)), "forbidden");
    }
    said(zeca.act(decide(&risky_1, &hash_of(&risky_1), true)), "not_found");
    said(edu.act(decide(&risky_1, &"0".repeat(64), true)), "bad_package");
    said(edu.act(decide(&general_1, &hash_of(&general_1), true)), "not_pending");
    edu.act(decide(&risky_1, &hash_of(&risky_1), true)).unwrap();
    said(edu.act(decide(&risky_1, &hash_of(&risky_1), false)), "not_pending");
    assert!(content(&davi, &risky_1) > 0, "aprovada, aparece para todos");
    // Versão nova da skill de outra pessoa sempre espera, mesmo só com texto.
    let (_, davi_2, pending) = ids(publish(&davi, "revisar", "dois", &[], json!({ "p_skill": general })).unwrap());
    assert!(pending && content(&fabi, &davi_2) == 0, "nem quem criou a skill vê antes de quem decide");
    ana.act(decide(&davi_2, &hash_of(&davi_2), false)).unwrap();
    assert!(content(&davi, &davi_2) > 0 && content(&bia, &davi_2) == 0, "recusada, só quem publicou e quem decide");
    // Quem lidera o time decide no time e no projeto só dele, e em mais nada.
    let (_, api_2, pending) = ids(publish(&fabi, "da-api", "dois", &script, json!({ "p_skill": of_api })).unwrap());
    assert!(pending);
    bia.act(decide(&api_2, &hash_of(&api_2), true)).unwrap();
    // As outras formas de aprovação.
    for p in [&bia, &fabi] {
        said(p.act(Action::SaveSkillSettings { approval: "never".into() }), "forbidden");
    }
    said(ana.act(Action::SaveSkillSettings { approval: "talvez".into() }), "bad_approval");
    edu.act(Action::SaveSkillSettings { approval: "always".into() }).unwrap();
    assert!(ids(publish(&fabi, "so-texto", "x", &[], json!({})).unwrap()).2);
    ana.act(Action::SaveSkillSettings { approval: "never".into() }).unwrap();
    assert!(!ids(publish(&fabi, "com-script", "x", &script, json!({})).unwrap()).2);

    // Imutável, até para o dono do banco ------------------------------------------------------------------------
    for sql in [
        format!("update public.org_skill_versions set hash = '{}' where id = '{general_1}'", "0".repeat(64)),
        format!("update public.org_skill_versions set runs_code = false, description = 'x' where id = '{risky_1}'"),
        format!("update public.org_skill_versions set status = 'approved' where id = '{davi_2}'"),
        format!("update public.org_skill_files set content = 'x' where version_id = '{general_1}'"),
    ] {
        assert!(psql_with("PSQL_OTHER", &sql).unwrap_err().contains("sheepdesk_org:immutable"), "{sql}");
    }

    // Kit --------------------------------------------------------------------------------------------------------
    let kit = |project: &str, skill: &str, version: Option<&str>| Action::SetKitSkill { project: project.into(), skill: skill.into(), version: version.map(str::to_string) };
    bia.act(kit(&api, &general, Some(&general_1))).unwrap();
    bia.act(kit(&api, &of_red, Some(&red_1))).unwrap();
    bia.act(kit(&api, &of_api, Some(&api_1))).unwrap();
    bia.act(kit(&api, &of_api, Some(&api_2))).unwrap();
    edu.act(kit(&open, &risky, Some(&risky_1))).unwrap();
    said(fabi.act(kit(&api, &general, Some(&general_1))), "forbidden");
    said(bia.act(kit(&open, &general, Some(&general_1))), "forbidden");
    said(bia.act(kit(&web, &general, Some(&general_1))), "not_found");
    said(zeca.act(kit(&api, &theirs, Some(&theirs_1))), "not_found");
    said(bia.act(kit(&api, &of_web, Some(&web_1))), "not_found");
    said(bia.act(kit(&api, &theirs, Some(&theirs_1))), "not_found");
    said(ana.act(kit(&open, &of_red, Some(&red_1))), "kit_scope");
    said(ana.act(kit(&api, &of_web, Some(&web_1))), "kit_scope");
    said(ana.act(kit(&api, &general, Some(&davi_2))), "not_available");
    said(ana.act(kit(&api, &general, Some(&risky_1))), "not_available");
    assert_eq!((fabi.rows("org_kit_skills").len(), davi.rows("org_kit_skills").len(), zeca.rows("org_kit_skills").len()), (4, 1, 0));
    bia.act(kit(&api, &of_red, None)).unwrap();

    // Retirar, arquivar e excluir -----------------------------------------------------------------------------------
    let withdraw = |version: &str| Action::WithdrawSkill { version: version.into(), reason: "vazou".into() };
    let archive = |skill: &str, archived: bool| Action::ArchiveSkill { skill: skill.into(), archived };
    said(davi.act(withdraw(&general_1)), "forbidden");
    said(zeca.act(withdraw(&general_1)), "not_found");
    fabi.act(withdraw(&general_1)).unwrap();
    said(ana.act(withdraw(&general_1)), "not_available");
    assert!(content(&davi, &general_1) == 0 && davi.values("org_skill_versions", "id").contains(&general_1), "retirada: o aviso fica, o conteúdo não");
    said(ana.act(kit(&open, &general, Some(&general_1))), "not_available");
    said(davi.act(archive(&general, true)), "forbidden");
    said(ana.act(Action::DeleteSkill { skill: general.clone() }), "archive_first");
    fabi.act(archive(&general, true)).unwrap();
    said(publish(&fabi, "revisar", "tres", &[], json!({ "p_skill": general })), "skill_archived");
    said(fabi.act(Action::DeleteSkill { skill: general.clone() }), "forbidden");
    said(zeca.act(Action::DeleteSkill { skill: general.clone() }), "not_found");
    ana.act(archive(&general, false)).unwrap();
    ana.act(archive(&general, true)).unwrap();
    ana.act(Action::DeleteSkill { skill: general.clone() }).unwrap();
    assert_eq!(psql(&format!("select count(*) from public.org_skill_files where version_id in ('{general_1}', '{davi_2}')")).unwrap(), "0", "o conteúdo sai do banco");

    // Quem sai deixa de ver na hora, a skill fica, e o time apagado leva as dele.
    let about = fabi.org.rpc("sheepdesk_org_about_me", json!({ "p_org": fabi.org_id() })).unwrap();
    assert!(about["skills"].as_array().unwrap().iter().any(|s| s["name"] == "limpar"));
    ana.act(Action::RemoveMember { user: fabi.id() }).unwrap();
    for table in &TABLES[12..17] {
        assert!(fabi.rows(table).is_empty(), "removida lê {table}");
    }
    assert!(content(&fabi, &risky_1) == 0 && content(&ana, &risky_1) > 0);
    ana.act(Action::DeleteTeam { team: red.clone() }).unwrap();
    assert!(!ana.values("org_skills", "id").contains(&of_red));
    let events = ana.values("org_audit", "event");
    for e in ["skill.published", "skill.approved", "skill.rejected", "skill.withdrawn", "skill.archived", "skill.restored", "skill.deleted", "skill.settings", "kit.skill", "kit.removed"] {
        assert!(events.contains(e), "{e}: {events:?}");
    }

    // Um limite por organização, sem atingir a outra.
    psql_with("PSQL_OTHER", &format!("insert into public.org_skills (org_id, name, created_by) select '{}', 'n' || n, '{}' from generate_series(1, 300) n", zeca.org_id(), zeca.id())).unwrap();
    said(publish(&zeca, "a-mais", "x", &[], json!({})), "library_full");
    publish(&ana, "a-mais", "x", &[], json!({})).unwrap();

    // Do servidor ao disco, com a conferência do app no caminho --------------------------------------------------------
    super::library::tests::round_trip(&|args| { let mut a = args; a["p_org"] = json!(ana.org_id()); ana.org.rpc("sheepdesk_org_publish_skill", a).map_err(Fail::text) }, &|version| ana.org.rpc("sheepdesk_org_skill_files", json!({ "p_org": ana.org_id(), "p_version": version })).unwrap());
}

/// Banco na versão 3, com dados: a atualização não perde nada, e o kit, as passagens e os dailies
/// respeitam organização, time e papel.
#[test]
#[ignore]
fn trabalho_em_equipe_e_atualizacao_da_versao_3() {
    for first in ["PSQL", "PSQL_OTHER"] {
        wipe();
        psql_with(first, &format!("begin;\n{}\n{}\n{}\ncommit;\nnotify pgrst, 'reload schema';", server::MIGRATIONS[0].1, server::MIGRATIONS[1].1, server::MIGRATIONS[2].1)).unwrap();
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(server::schema(&Person::server()).unwrap(), server::Schema::Outdated(3));
        upgrade_and_work();
    }
}

fn upgrade_and_work() {
    let created = |r: Result<Value, String>| r.unwrap().as_str().unwrap().to_string();
    let team = |p: &Person, name: &str| created(p.act(Action::SaveTeam { team: None, name: name.into() }));
    let (ana, zeca) = (Person::found("ana", "Equipe"), Person::found("zeca", "Outra"));
    let (red, blue) = (team(&ana, "Vermelho"), team(&ana, "Azul"));
    let (bia, davi) = (ana.bring("bia", "dev", Some(&red), "lead"), ana.bring("davi", "dev", Some(&blue), "dev"));
    let (edu, fabi) = (ana.bring("edu", "lead", None, "dev"), ana.bring("fabi", "dev", Some(&red), "dev"));
    let open = created(ana.act(project("Geral", "https://github.com/time/geral", true, &[])));
    let api = created(ana.act(project("Api", "https://github.com/time/api", false, &[&red])));
    let web = created(ana.act(project("Web", "https://github.com/time/web", false, &[&blue])));
    let theirs = created(zeca.act(project("Deles", "https://github.com/outra/x", true, &[])));
    ana.act(Action::SaveRule { rule: None, project: None, body: "Regra antiga.".into(), source_url: None, active: true }).unwrap();
    publish(&fabi, "revisar", "um", &[], json!({})).unwrap();

    ana.org.refresh().unwrap();

    // App novo, banco na versão 3: o resto segue, e as telas novas explicam o que falta.
    let view = ana.org.status().view.unwrap();
    assert!(view["work"].is_null() && view["skills"]["skills"].as_array().unwrap().len() == 1 && view["review"].is_object());
    let old = &TABLES[..17];
    let dump = || old.iter().map(|t| psql_with("PSQL_OTHER", &format!("select jsonb_agg(to_jsonb(t) order by t::text) from public.{t} t")).unwrap()).collect::<Vec<_>>();
    let before = dump();
    // Rodar duas vezes também não muda nada.
    for _ in 0..2 {
        assert!(psql_with("PSQL_OTHER", &server::schema_sql()).unwrap().contains(&format!("\"version\": {}", server::SCHEMA)));
    }
    assert_eq!(dump(), before, "nenhum dado mudou");
    let owners = psql("select count(distinct o) from (select tableowner o from pg_tables where schemaname = 'public' and (tablename like 'org\\_%' or tablename = 'organizations') union select pg_get_userbyid(proowner) from pg_proc where proname like 'sheepdesk_org%' or pronamespace = 'sheepdesk_org'::regnamespace) x").unwrap();
    assert_eq!(owners, "1", "um dono só");
    std::thread::sleep(Duration::from_secs(2));
    let everybody = [&ana, &bia, &davi, &edu, &fabi, &zeca];
    for p in everybody {
        p.org.refresh().unwrap();
        assert_eq!(p.org.status().view.unwrap()["work"], json!({ "env": [], "recipes": [], "steps": [], "handoffs": [] }), "{}", p.name);
    }
    let rpc = |p: &Person, name: &str, args: Value| {
        let mut args = args;
        if args["p_org"].is_null() {
            args["p_org"] = json!(p.org_id());
        }
        p.org.rpc(&format!("sheepdesk_org_{name}"), args).map_err(Fail::text)
    };
    let state = |p: &Person| rpc(p, "work_state", json!({})).unwrap();

    // Banco e app conferem igual ------------------------------------------------------------------------
    let ask = |function: &str, text: &str| psql_with("PSQL_OTHER", &format!("select sheepdesk_org.{function}(convert_from(decode('{}', 'hex'), 'UTF8'))", text.bytes().map(|b| format!("{b:02x}")).collect::<String>())).unwrap() == "t";
    for (function, list) in [("env_file_ok", &envmodel::tests::FILES[..]), ("env_name_ok", &envmodel::tests::NAMES[..]), ("env_note_ok", &envmodel::tests::NOTES[..])] {
        for (text, ok) in list {
            assert_eq!(ask(function, text), *ok, "{function} {text:?}");
        }
    }

    // Kit: quem edita é quem edita o projeto, e valor não entra --------------------------------------------
    let env = |project: &str, vars: Value| json!({ "p_project": project, "p_vars": vars });
    let good = json!([{ "file": ".env", "name": "DB_PASSWORD", "note": "Peça ao líder" }, { "file": "api/.env", "name": "DB_PASSWORD" }]);
    rpc(&bia, "save_kit_env", env(&api, good.clone())).unwrap();
    rpc(&edu, "save_kit_env", env(&open, good.clone())).unwrap();
    said(rpc(&fabi, "save_kit_env", env(&api, good.clone())), "forbidden");
    said(rpc(&bia, "save_kit_env", env(&open, good.clone())), "forbidden");
    said(rpc(&bia, "save_kit_env", env(&web, good.clone())), "not_found");
    said(rpc(&zeca, "save_kit_env", env(&api, good.clone())), "not_found");
    said(rpc(&ana, "save_kit_env", json!({ "p_project": null, "p_vars": [] })), "not_found");
    for bad in [
        json!([{ "file": ".env", "name": "A", "value": "segredo" }]), json!([{ "file": ".env", "name": "A", "note": 7 }]), json!([{ "file": ".env", "name": "A=b" }]), json!([{ "file": ".env", "name": "A", "note": "x=1" }]),
        json!([{ "file": "../.env", "name": "A" }]), json!([{ "name": "A" }]), json!([{ "file": ".env" }]), json!(["A"]), json!({}), json!([{ "file": ".env", "name": "ghp_16C7e42F292c6912E7710c838347Ae178B4a" }]), Value::Array(vec![json!({}); 201]),
    ] {
        said(rpc(&bia, "save_kit_env", env(&api, bad.clone())), "bad_env");
    }
    said(rpc(&bia, "save_kit_env", env(&api, json!([{ "file": ".env", "name": "A" }, { "file": ".env", "name": "A" }]))), "env_repeated");
    assert_eq!(state(&fabi)["env"].as_array().unwrap().len(), 4, "um erro não apaga o modelo que havia");
    let steps = |project: &str, body: &str| json!({ "p_project": project, "p_body": body });
    rpc(&bia, "save_kit_steps", steps(&api, "  Pedir a VPN\r\nLer o README\n\n")).unwrap();
    said(rpc(&fabi, "save_kit_steps", steps(&api, "x")), "forbidden");
    said(rpc(&bia, "save_kit_steps", steps(&api, &"x".repeat(4001))), "bad_steps");
    said(rpc(&bia, "save_kit_steps", steps(&api, "a\u{1b}[31m")), "bad_steps");
    assert_eq!(state(&fabi)["steps"], json!([{ "project_id": api, "body": "Pedir a VPN\nLer o README" }]));
    for (p, envs, step) in [(&ana, 4, 1), (&edu, 4, 1), (&bia, 4, 1), (&davi, 2, 0), (&zeca, 0, 0)] {
        assert_eq!((state(p)["env"].as_array().unwrap().len(), p.rows("org_kit_env").len(), p.rows("org_kit_steps").len()), (envs, envs, step), "{}", p.name);
    }
    rpc(&bia, "save_kit_steps", steps(&api, " ")).unwrap();
    assert!(state(&bia)["steps"].as_array().unwrap().is_empty());

    // Passar o bastão ------------------------------------------------------------------------------------------
    let send = |from: &Person, project: &str, user: Option<String>, team: Option<&str>, change: Value| {
        let mut args = json!({ "p_project": project, "p_user": user, "p_team": team, "p_kind": "handoff", "p_title": "Login", "p_branch": "feat/x", "p_problem": "não entra", "p_error": "", "p_tried": "", "p_summary": "" });
        args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        rpc(from, "send_handoff", args).map(|v| v.as_str().unwrap().to_string())
    };
    let to_bia = send(&fabi, &api, Some(bia.id()), None, json!({})).unwrap();
    let to_red = send(&fabi, &open, None, Some(&red), json!({ "p_kind": "help" })).unwrap();
    let to_leads = send(&fabi, &api, None, None, json!({})).unwrap();
    let general_leads = send(&davi, &open, None, None, json!({})).unwrap();
    let of_zeca = send(&zeca, &theirs, None, None, json!({})).unwrap();
    // Quem não vê o projeto não manda nem recebe; ninguém manda para outra organização nem para si.
    said(send(&fabi, &web, Some(bia.id()), None, json!({})), "not_found");
    said(send(&fabi, &theirs, None, None, json!({})), "not_found");
    said(send(&zeca, &api, None, None, json!({ "p_org": ana.org_id() })), "not_member");
    for (user, to) in [(Some(davi.id()), None), (Some(zeca.id()), None), (Some(fabi.id()), None), (None, Some(blue.as_str()))] {
        said(send(&fabi, &api, user, to, json!({})), "cannot_receive");
    }
    said(send(&fabi, &open, None, Some(&blue), json!({})), "cannot_receive");
    said(send(&fabi, &api, Some(bia.id()), Some(&red), json!({})), "bad_handoff");
    for bad in [json!({ "p_title": "" }), json!({ "p_title": null }), json!({ "p_kind": "ordem" }), json!({ "p_kind": null }), json!({ "p_title": "a\nb" }), json!({ "p_problem": "x".repeat(4001) }), json!({ "p_error": "\u{1b}]0;x" })] {
        said(send(&fabi, &api, None, None, bad), "bad_handoff");
    }
    for branch in ["-x", "--upload-pack=x", "a b", "a..b", "a:b", "a~1", "a[b", "a\\b", "a\nb"] {
        assert!(!handoff::branch_ok(branch), "{branch:?}");
        said(send(&fabi, &api, None, None, json!({ "p_branch": branch })), "bad_handoff");
    }
    for branch in ["", "main", "feat/ação-1", "dependabot/npm/@x/y-1.2", "a#b"] {
        assert!(branch.is_empty() || handoff::branch_ok(branch), "{branch:?}");
        let id = send(&ana, &open, None, None, json!({ "p_branch": branch })).unwrap();
        rpc(&ana, "delete_handoff", json!({ "p_handoff": id })).unwrap();
    }

    let read = |p: &Person, id: &str| rpc(p, "handoff", json!({ "p_handoff": id })).unwrap();
    for (id, who) in [
        (&to_bia, vec!["fabi", "bia"]),
        (&to_red, vec!["fabi", "bia"]),
        (&to_leads, vec!["fabi", "bia", "ana", "edu"]),
        (&general_leads, vec!["davi", "ana", "edu"]),
        (&of_zeca, vec!["zeca"]),
    ] {
        for p in everybody {
            let sees = who.contains(&p.name.as_str());
            assert_eq!(!read(p, id).is_null(), sees, "{} {id}", p.name);
            assert_eq!(p.values("org_handoffs", "id").contains(id), sees, "{} {id}", p.name);
            assert_eq!(state(p)["handoffs"].as_array().unwrap().iter().any(|h| h["id"] == id.as_str()), sees, "{} {id}", p.name);
        }
    }
    assert!(state(&bia)["handoffs"][0].get("problem").is_none(), "a lista, que fica em disco, não leva o conteúdo");
    let reply = |p: &Person, id: &str, body: &str| rpc(p, "reply_handoff", json!({ "p_handoff": id, "p_body": body }));
    let close = |p: &Person, id: &str, closed: bool| rpc(p, "close_handoff", json!({ "p_handoff": id, "p_closed": closed }));
    reply(&bia, &to_bia, "Estou vendo").unwrap();
    reply(&fabi, &to_bia, "Valeu").unwrap();
    assert_eq!(read(&fabi, &to_bia)["replies"].as_array().unwrap().iter().map(|r| r["body"].as_str().unwrap()).collect::<Vec<_>>(), ["Estou vendo", "Valeu"]);
    for p in [&ana, &davi, &zeca] {
        said(reply(p, &to_bia, "x"), "not_found");
        said(close(p, &to_bia, true), "not_found");
        said(rpc(p, "delete_handoff", json!({ "p_handoff": to_bia })), "not_found");
        assert!(!p.values("org_handoff_replies", "handoff_id").contains(&to_bia));
    }
    said(reply(&bia, &to_bia, " \n"), "bad_handoff");
    // A leitura dos avisos: quem respondeu por último, só para quem vê a passagem.
    for (p, authors) in [(&bia, Some([fabi.id(), bia.id()])), (&fabi, Some([fabi.id(), bia.id()])), (&ana, None), (&davi, None), (&zeca, None)] {
        p.org.refresh().unwrap();
        ana.act(Action::ClaimReview { project: open.clone(), number: 77, take: true }).unwrap();
        assert!(!p.org.read_quietly(false).unwrap(), "{}: só o que muda a toda hora", p.name);
        let view = p.org.status().view.unwrap();
        assert_eq!(view["work"]["talk"][&to_bia]["authors"], authors.map_or(Value::Null, |a| json!(a)), "{}", p.name);
        assert!(!view.to_string().contains("Estou vendo"));
        let claimed = view["review"]["claims"].as_array().unwrap().iter().any(|c| c["number"] == 77 && c["user_id"] == ana.id().as_str());
        assert_eq!(claimed, p.name != "zeca", "{}", p.name);
    }
    ana.act(Action::ReleaseReview { project: open.clone(), number: 77 }).unwrap();
    close(&bia, &to_bia, true).unwrap();
    said(reply(&fabi, &to_bia, "x"), "handoff_closed");
    close(&fabi, &to_bia, false).unwrap();
    reply(&fabi, &to_bia, "de novo").unwrap();

    // Quem perde o acesso ao projeto deixa de ver o que recebeu; quem enviou continua com o próprio.
    ana.act(Action::SetTeamMember { team: red.clone(), user: bia.id(), role: None }).unwrap();
    assert!(read(&bia, &to_bia).is_null() && read(&bia, &to_leads).is_null() && !read(&fabi, &to_bia).is_null());
    ana.act(Action::SetTeamMember { team: red.clone(), user: bia.id(), role: Some("lead".into()) }).unwrap();
    // Retenção: o que venceu some da leitura na hora e do banco na escrita seguinte.
    psql(&format!("update public.org_handoffs set closed_at = now() - interval '31 days' where id = '{to_bia}'; update public.org_handoffs set created_at = now() - interval '91 days' where id = '{to_red}'")).unwrap();
    assert!(read(&fabi, &to_bia).is_null() && read(&fabi, &to_red).is_null());
    said(close(&fabi, &to_bia, false), "not_found");
    let again = send(&fabi, &api, Some(bia.id()), None, json!({})).unwrap();
    assert_eq!(psql(&format!("select count(*) from public.org_handoffs where id in ('{to_bia}', '{to_red}')")).unwrap(), "0");
    rpc(&bia, "delete_handoff", json!({ "p_handoff": again })).unwrap();
    assert!(read(&fabi, &again).is_null(), "quem recebe também apaga, para os dois");
    reply(&edu, &to_leads, "vejo hoje").unwrap();

    // Daily --------------------------------------------------------------------------------------------------------
    let today = psql("select current_date").unwrap();
    let daily = |p: &Person, team: &str, day: &str, body: &str, blockers: &str| rpc(p, "publish_daily", json!({ "p_team": team, "p_day": day, "p_body": body, "p_blockers": blockers }));
    let of_fabi = created(daily(&fabi, &red, &today, "Ontem: login", ""));
    assert_eq!(created(daily(&fabi, &red, &today, "Ontem: login\nHoje: api", "Falta a VPN")), of_fabi, "publicar de novo troca o próprio");
    created(daily(&bia, &red, &today, "Revisões", ""));
    created(daily(&davi, &blue, &today, "Web", ""));
    said(daily(&fabi, &blue, &today, "x", ""), "not_found");
    said(daily(&ana, &red, &today, "x", ""), "not_found");
    said(daily(&zeca, &red, &today, "x", ""), "not_found");
    said(daily(&fabi, &red, &today, " \n", ""), "bad_daily");
    said(daily(&fabi, &red, &today, &"x".repeat(4001), ""), "bad_daily");
    for days in ["- 8", "+ 2"] {
        said(daily(&fabi, &red, &psql(&format!("select current_date {days}")).unwrap(), "x", ""), "bad_day");
    }
    let seen = |p: &Person| set(&rpc(p, "dailies", json!({ "p_day": today })).unwrap().as_array().unwrap().iter().map(|d| d["body"].as_str().unwrap().split(':').next().unwrap()).collect::<Vec<_>>());
    for (p, want) in [(&fabi, vec!["Ontem", "Revisões"]), (&bia, vec!["Ontem", "Revisões"]), (&davi, vec!["Web"]), (&edu, vec!["Ontem", "Revisões", "Web"]), (&ana, vec!["Ontem", "Revisões", "Web"]), (&zeca, vec![])] {
        assert_eq!(seen(p), set(&want), "{}", p.name);
        assert_eq!(p.rows("org_dailies").len(), want.len(), "{}", p.name);
    }
    // Nada nas tabelas novas mede alguém.
    let columns = psql("select string_agg(column_name, ' ' order by column_name) from information_schema.columns where table_schema = 'public' and table_name = 'org_dailies'").unwrap();
    assert_eq!(columns, "blockers body day id org_id team_id user_id");
    for p in [&bia, &ana, &davi, &zeca] {
        said(rpc(p, "delete_daily", json!({ "p_daily": of_fabi })), "not_found");
    }
    // Saiu do time: o que escreveu ali ainda é dela, para ver e apagar.
    ana.act(Action::SetTeamMember { team: red.clone(), user: fabi.id(), role: None }).unwrap();
    assert_eq!(seen(&fabi), set(&["Ontem"]));
    rpc(&fabi, "delete_daily", json!({ "p_daily": of_fabi })).unwrap();
    assert_eq!(seen(&bia), set(&["Revisões"]));
    ana.act(Action::SetTeamMember { team: red.clone(), user: fabi.id(), role: Some("dev".into()) }).unwrap();
    daily(&fabi, &red, &today, "Outro", "").unwrap();
    psql(&format!("insert into public.org_dailies (org_id, team_id, user_id, day, body) values ('{}', '{red}', '{}', current_date - 31, 'velho')", ana.org_id(), fabi.id())).unwrap();
    assert!(!fabi.values("org_dailies", "body").contains("velho"));
    daily(&bia, &red, &today, "Revisões", "").unwrap();
    assert_eq!(psql("select count(*) from public.org_dailies where body = 'velho'").unwrap(), "0");

    // O que a equipe vê sobre mim, auditoria e saída ------------------------------------------------------------------
    let about = rpc(&fabi, "about_me", json!({})).unwrap();
    assert_eq!((about["handoffs"].as_array().unwrap().len(), about["dailies"][0]["body"].as_str(), about["dailies"][0]["team"].as_str()), (1, Some("Outro"), Some("Vermelho")));
    assert_eq!(rpc(&edu, "about_me", json!({})).unwrap()["replies"][0]["body"], "vejo hoje");
    assert!(about["profile"]["name"] == "fabi" && about["skills"].as_array().unwrap().len() == 1 && about["claims"].is_array() && about["pre_reviews"].is_array() && about["teams"].is_array());
    let events = ana.values("org_audit", "event");
    assert!(events.contains("kit.env") && events.contains("kit.steps") && !events.iter().any(|e| e.contains("handoff") || e.contains("daily")), "{events:?}");
    assert!(!ana.rows("org_audit").iter().any(|r| r.to_string().contains("DB_PASSWORD")));
    ana.act(Action::RemoveMember { user: fabi.id() }).unwrap();
    for table in &TABLES[17..] {
        assert!(fabi.rows(table).is_empty(), "removida lê {table}");
    }
    assert_eq!(psql(&format!("select (select count(*) from public.org_handoffs where sender_id = '{0}') + (select count(*) from public.org_dailies where user_id = '{0}') + (select count(*) from public.org_handoff_replies where author_id = '{0}')", fabi.id())).unwrap(), "0", "o que a pessoa escreveu sai com ela");
    ana.act(Action::DeleteProject { project: api.clone() }).unwrap();
    assert_eq!(psql(&format!("select count(*) from public.org_kit_env where project_id = '{api}'")).unwrap(), "0");

    // Limite por pessoa, sem travar as outras.
    psql(&format!("insert into public.org_handoffs (org_id, project_id, sender_id, kind, title) select '{}', '{open}', '{}', 'help', 'n' || n from generate_series(1, 100) n", ana.org_id(), davi.id())).unwrap();
    said(send(&davi, &open, None, None, json!({})), "too_many_handoffs");
    send(&edu, &open, None, None, json!({})).unwrap();
    let full = send(&ana, &open, Some(edu.id()), None, json!({})).unwrap();
    psql(&format!("insert into public.org_handoff_replies (org_id, handoff_id, author_id, body) select '{}', '{full}', '{}', 'r' from generate_series(1, 100)", ana.org_id(), edu.id())).unwrap();
    said(reply(&edu, &full, "x"), "too_many_replies");
}

#[test]
#[ignore]
fn entregas_e_atualizacao_da_versao_4() {
    for first in ["PSQL", "PSQL_OTHER"] {
        wipe();
        let old = server::MIGRATIONS[..4].iter().map(|m| m.1).collect::<Vec<_>>().join("\n");
        psql_with(first, &format!("begin;\n{old}\ncommit;\nnotify pgrst, 'reload schema';")).unwrap();
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(server::schema(&Person::server()).unwrap(), server::Schema::Outdated(4));
        upgrade_and_deliver();
    }
}

fn upgrade_and_deliver() {
    let created = |r: Result<Value, String>| r.unwrap().as_str().unwrap().to_string();
    let team = |p: &Person, name: &str| created(p.act(Action::SaveTeam { team: None, name: name.into() }));
    let (ana, zeca) = (Person::found("ana", "Equipe"), Person::found("zeca", "Outra"));
    let (red, blue) = (team(&ana, "Vermelho"), team(&ana, "Azul"));
    let (bia, davi) = (ana.bring("bia", "dev", Some(&red), "lead"), ana.bring("davi", "dev", Some(&blue), "dev"));
    let (edu, fabi) = (ana.bring("edu", "lead", None, "dev"), ana.bring("fabi", "dev", Some(&red), "dev"));
    let open = created(ana.act(project("Geral", "https://github.com/time/geral", true, &[])));
    let api = created(ana.act(project("Api", "https://github.com/time/api", false, &[&red])));
    let web = created(ana.act(project("Web", "https://github.com/time/web", false, &[&blue])));
    let theirs = created(zeca.act(project("Deles", "https://github.com/outra/x", true, &[])));
    ana.act(Action::SaveRule { rule: None, project: None, body: "Regra antiga.".into(), source_url: None, active: true }).unwrap();
    publish(&fabi, "revisar", "um", &[], json!({})).unwrap();
    ana.org.rpc("sheepdesk_org_save_kit_steps", json!({ "p_org": ana.org_id(), "p_project": api, "p_body": "Pedir a VPN" })).unwrap();
    ana.org.refresh().unwrap();

    // App novo, banco na versão 4: o resto segue; as telas novas dizem o que falta.
    let view = ana.org.status().view.unwrap();
    assert!(view["delivery"].is_null() && view["work"].is_object() && view["skills"].is_object() && view["review"].is_object());
    let old = &TABLES[..22];
    let dump = || old.iter().map(|t| psql_with("PSQL_OTHER", &format!("select jsonb_agg(to_jsonb(t) order by t::text) from public.{t} t")).unwrap()).collect::<Vec<_>>();
    let before = dump();
    for _ in 0..2 {
        assert!(psql_with("PSQL_OTHER", &server::schema_sql()).unwrap().contains(&format!("\"version\": {}", server::SCHEMA)));
    }
    assert_eq!(dump(), before, "nenhum dado mudou");
    let owners = psql("select count(distinct o) from (select tableowner o from pg_tables where schemaname = 'public' and (tablename like 'org\\_%' or tablename = 'organizations') union select pg_get_userbyid(proowner) from pg_proc where proname like 'sheepdesk_org%' or pronamespace = 'sheepdesk_org'::regnamespace) x").unwrap();
    assert_eq!(owners, "1", "um dono só");
    let bare = psql("select count(*) from pg_class c where c.relnamespace = 'public'::regnamespace and c.relname like 'org\\_%' and c.relkind = 'r' and not c.relrowsecurity").unwrap();
    assert_eq!(bare, "0", "tabela sem RLS");
    let loose = psql("select count(*) from pg_proc p where (p.proname like 'sheepdesk_org%' or p.pronamespace = 'sheepdesk_org'::regnamespace) and not coalesce('search_path=\"\"' = any(p.proconfig), false)").unwrap();
    assert_eq!(loose, "0", "função sem search_path vazio");
    std::thread::sleep(Duration::from_secs(2));
    let everybody = [&ana, &bia, &davi, &edu, &fabi, &zeca];
    for p in everybody {
        p.org.refresh().unwrap();
        assert_eq!(p.org.status().view.unwrap()["delivery"], json!({ "tasks": [], "environments": [], "servers": [], "incidents": [] }), "{}", p.name);
    }
    let rpc = |p: &Person, name: &str, args: Value| {
        let mut args = args;
        if args["p_org"].is_null() {
            args["p_org"] = json!(p.org_id());
        }
        p.org.rpc(&format!("sheepdesk_org_{name}"), args).map_err(Fail::text)
    };
    let state = |p: &Person, part: &str| rpc(p, "delivery_state", json!({})).unwrap()[part].as_array().unwrap().clone();
    // Quem não usa o app também não escreve direto nas tabelas.
    for table in &TABLES[22..] {
        for method in ["POST", "PATCH", "DELETE"] {
            let (status, body) = ana.raw(method, &format!("{table}?org_id=eq.{}", ana.org_id()), json!({ "org_id": ana.org_id() }));
            assert!(status == 403 || status == 401, "{method} {table}: {status} {body}");
        }
    }

    // Tarefas: só o lugar ------------------------------------------------------------------------------------
    let tasks = |p: &Person, project: Option<&str>, mode: Option<&str>, url: &str| rpc(p, "save_task_settings", json!({ "p_project": project, "p_mode": mode, "p_url": url }));
    tasks(&ana, None, Some("link"), "https://time.atlassian.net/jira").unwrap();
    tasks(&bia, Some(&api), Some("issues"), "ignorado").unwrap();
    for p in [&bia, &fabi, &davi] {
        said(tasks(p, None, Some("issues"), ""), "forbidden");
    }
    said(tasks(&fabi, Some(&api), Some("issues"), ""), "forbidden");
    said(tasks(&bia, Some(&web), Some("issues"), ""), "not_found");
    said(tasks(&zeca, Some(&api), Some("issues"), ""), "not_found");
    for bad in ["", "http://x.com", "javascript:alert(1)", "https://ana:x@x.com", "https://x.com/a b", "https://x.com/<a>", "https://-x", "https://x.com/\n"] {
        assert!(!tickets::link_ok(bad), "{bad:?}");
        said(tasks(&bia, Some(&api), Some("link"), bad), "bad_tasks");
    }
    said(tasks(&bia, Some(&api), Some("quadro"), ""), "bad_tasks");
    for (p, n) in [(&ana, 2), (&edu, 2), (&bia, 2), (&fabi, 2), (&davi, 1), (&zeca, 0)] {
        assert_eq!((state(p, "tasks").len(), p.rows("org_task_settings").len()), (n, n), "{}", p.name);
    }
    tasks(&bia, Some(&api), None, "").unwrap();
    assert_eq!(state(&fabi, "tasks").len(), 1, "voltou ao padrão da organização");

    // Ambientes ------------------------------------------------------------------------------------------------
    let env = |p: &Person, id: Option<&str>, project: &str, name: &str, method: &str, r: &str, source: &str| rpc(p, "save_environment", json!({ "p_environment": id, "p_project": project, "p_name": name, "p_method": method, "p_ref": r, "p_source": source }));
    let prod = created(env(&bia, None, &api, "Produção", "manual", "", ""));
    let homolog = created(env(&bia, None, &api, "Homologação", "tag", "v*-rc", "develop"));
    created(env(&edu, None, &open, "Produção", "branch", "release/prod", ""));
    said(env(&bia, None, &api, "produção", "manual", "", ""), "environment_exists");
    said(env(&fabi, None, &api, "x", "manual", "", ""), "forbidden");
    said(env(&bia, None, &web, "x", "manual", "", ""), "not_found");
    said(env(&zeca, Some(&prod), &theirs, "x", "manual", "", ""), "not_found");
    said(env(&bia, Some(&prod), &open, "x", "manual", "", ""), "forbidden");
    for (m, r, s) in [("tag", "", ""), ("branch", "a*", ""), ("branch", "--x", ""), ("tag", "**", ""), ("tag", "a..b", ""), ("deploy", "x", ""), ("manual", "", "-x"), ("manual", "", "a*")] {
        said(env(&bia, None, &api, "outro", m, r, s), "bad_environment");
    }
    for name in ["", " ", &"x".repeat(41), "a\nb"] {
        said(env(&bia, None, &api, name, "manual", "", ""), "bad_environment");
    }
    let sha = "a1".repeat(20);
    let mark = |p: &Person, id: &str, sha: &str| rpc(p, "mark_published", json!({ "p_environment": id, "p_sha": sha }));
    said(mark(&fabi, &prod, &sha), "forbidden");
    said(mark(&davi, &prod, &sha), "not_found");
    said(mark(&zeca, &prod, &sha), "not_found");
    said(mark(&bia, &homolog, &sha), "bad_environment");
    for bad in ["HEAD", "a1a1", "", &"A1".repeat(20)] {
        said(mark(&bia, &prod, bad), "bad_environment");
    }
    mark(&bia, &prod, &sha).unwrap();
    assert_eq!(state(&fabi, "environments").iter().find(|e| e["id"] == prod.as_str()).unwrap()["published_sha"], sha.as_str());
    env(&bia, Some(&prod), &api, "Produção", "manual", "", "main").unwrap();
    assert_eq!(state(&fabi, "environments").iter().find(|e| e["id"] == prod.as_str()).unwrap()["published_sha"], sha.as_str(), "mudar o nome ou a origem não perde a marca");
    env(&bia, Some(&prod), &api, "Produção", "branch", "prod", "").unwrap();
    assert!(state(&fabi, "environments").iter().find(|e| e["id"] == prod.as_str()).unwrap()["published_sha"].is_null());
    for (p, n) in [(&ana, 3), (&edu, 3), (&bia, 3), (&fabi, 3), (&davi, 1), (&zeca, 0)] {
        assert_eq!((state(p, "environments").len(), p.rows("org_environments").len()), (n, n), "{}", p.name);
    }
    said(rpc(&fabi, "delete_environment", json!({ "p_environment": homolog })), "forbidden");
    rpc(&bia, "delete_environment", json!({ "p_environment": homolog })).unwrap();
    for i in 0..9 {
        created(env(&bia, None, &api, &format!("e{i}"), "manual", "", ""));
    }
    said(env(&bia, None, &api, "e10", "manual", "", ""), "too_many_environments");

    // Servidores -------------------------------------------------------------------------------------------------
    let columns = psql("select string_agg(column_name, ' ' order by column_name) from information_schema.columns where table_schema = 'public' and table_name = 'org_servers'").unwrap();
    assert_eq!(columns, "db_engine db_name environment host id log_dirs name org_id port project_id updated_at", "sem lugar para usuário, chave ou senha");
    let server_args = |project: Option<&str>, change: Value| {
        let mut args = json!({ "p_server": null, "p_project": project, "p_name": "App", "p_host": "app.exemplo.com", "p_port": 22, "p_environment": "producao", "p_log_dirs": ["/var/log/nginx"], "p_db_engine": "postgres", "p_db_name": "loja" });
        args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        args
    };
    let save = |p: &Person, project: Option<&str>, change: Value| rpc(p, "save_server", server_args(project, change));
    let general = created(save(&ana, None, json!({})));
    let of_api = created(save(&bia, Some(&api), json!({ "p_host": "2001:db8::1", "p_db_engine": "", "p_db_name": "" })));
    said(save(&bia, None, json!({})), "forbidden");
    said(save(&fabi, Some(&api), json!({})), "forbidden");
    said(save(&bia, Some(&web), json!({})), "not_found");
    said(save(&bia, Some(&api), json!({ "p_server": general })), "forbidden");
    said(save(&zeca, None, json!({ "p_server": general })), "not_found");
    // O banco recusa o mesmo que o app, mesmo de quem fala direto com ele.
    let shared = |v: &Value| teamservers::Shared {
        name: v["p_name"].as_str().unwrap().into(),
        host: v["p_host"].as_str().unwrap().into(),
        port: v["p_port"].as_i64().unwrap(),
        environment: v["p_environment"].as_str().unwrap().into(),
        log_dirs: v["p_log_dirs"].as_array().unwrap().iter().map(|d| d.as_str().unwrap().into()).collect(),
        db_engine: v["p_db_engine"].as_str().unwrap().into(),
        db_name: v["p_db_name"].as_str().unwrap().into(),
    };
    for bad in [
        json!({ "p_host": "-oProxyCommand=sh" }), json!({ "p_host": "a b" }), json!({ "p_host": "x;id" }), json!({ "p_host": "ana@x.com" }), json!({ "p_host": "x\ny" }), json!({ "p_host": "" }), json!({ "p_host": "$(id)" }), json!({ "p_host": "x\n" }),
        json!({ "p_port": -1 }), json!({ "p_port": 70000 }), json!({ "p_environment": "outro" }), json!({ "p_name": " " }), json!({ "p_name": concat!("ssh://ana:", "x@y") }),
        json!({ "p_log_dirs": ["-x"] }), json!({ "p_log_dirs": ["/etc/ssh"] }), json!({ "p_log_dirs": ["/var/log/../../etc"] }), json!({ "p_log_dirs": ["/home/ana/.ssh"] }), json!({ "p_log_dirs": ["/var/log/a b"] }), json!({ "p_log_dirs": ["/var/log/$(id)"] }), json!({ "p_log_dirs": ["/var/log/x\n"] }), json!({ "p_log_dirs": ["/"] }),
        json!({ "p_db_name": "" }), json!({ "p_db_name": concat!("postgres://ana:", "senha@x/loja") }), json!({ "p_db_name": "-h x" }), json!({ "p_db_engine": "oracle" }),
    ] {
        // O app apara as pontas antes de mandar; o banco não perdoa.
        if !bad.to_string().contains("\\n\"") {
            assert!(teamservers::check(&shared(&server_args(None, bad.clone()))).is_err(), "o app aceitou {bad}");
        }
        said(save(&ana, None, bad.clone()), "bad_server");
    }
    for good in [json!({ "p_host": "10.0.0.5" }), json!({ "p_host": "srv-1" }), json!({ "p_log_dirs": [] }), json!({ "p_log_dirs": ["/srv/app/storage/logs", "/var/log/app@1.2"] }), json!({ "p_db_engine": "", "p_db_name": "" })] {
        teamservers::check(&shared(&server_args(None, good.clone()))).unwrap();
        let id = created(save(&ana, None, good));
        rpc(&ana, "delete_server", json!({ "p_server": id })).unwrap();
    }
    for (p, n) in [(&ana, 2), (&edu, 2), (&bia, 2), (&fabi, 2), (&davi, 1), (&zeca, 0)] {
        assert_eq!((state(p, "servers").len(), p.rows("org_servers").len()), (n, n), "{}", p.name);
    }
    said(rpc(&fabi, "delete_server", json!({ "p_server": of_api })), "forbidden");
    said(rpc(&davi, "delete_server", json!({ "p_server": of_api })), "not_found");
    created(save(&ana, None, json!({ "p_server": general, "p_host": "novo.exemplo.com" })));
    let moved = ana.rows("org_audit").into_iter().find(|a| a["event"] == "server.updated").unwrap();
    assert_eq!((moved["details"]["from"].as_str(), moved["details"]["host"].as_str()), (Some("app.exemplo.com"), Some("novo.exemplo.com")), "trocar o endereço fica registrado");

    // Incidentes ----------------------------------------------------------------------------------------------------
    let incident = |p: &Person, project: &str, change: Value| {
        let mut args = json!({ "p_project": project, "p_title": "Loja fora do ar", "p_environment": "Produção", "p_severity": "high", "p_owner": null, "p_error": "Conexão recusada pelo Redis" });
        args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        rpc(p, "open_incident", args)
    };
    let one = created(incident(&fabi, &api, json!({ "p_owner": bia.id() })));
    let general_one = created(incident(&davi, &open, json!({ "p_title": "Fila parada", "p_error": "" })));
    let of_zeca = created(incident(&zeca, &theirs, json!({})));
    said(incident(&fabi, &web, json!({})), "not_found");
    said(incident(&zeca, &api, json!({})), "not_found");
    for who in [&davi, &zeca] {
        said(incident(&fabi, &api, json!({ "p_owner": who.id() })), "cannot_own");
    }
    for bad in [json!({ "p_title": "" }), json!({ "p_title": null }), json!({ "p_severity": "grave" }), json!({ "p_severity": null }), json!({ "p_error": "x".repeat(8001) }), json!({ "p_error": "\u{1b}[31m" }), json!({ "p_environment": "x".repeat(41) })] {
        said(incident(&fabi, &api, bad), "bad_incident");
    }
    let read = |p: &Person, id: &str| rpc(p, "incident", json!({ "p_incident": id })).unwrap();
    for (id, who) in [(&one, vec!["ana", "bia", "edu", "fabi"]), (&general_one, vec!["ana", "bia", "davi", "edu", "fabi"]), (&of_zeca, vec!["zeca"])] {
        for p in everybody {
            let sees = who.contains(&p.name.as_str());
            assert_eq!(!read(p, id).is_null(), sees, "{} {id}", p.name);
            assert_eq!(state(p, "incidents").iter().any(|i| i["id"] == id.as_str()), sees, "{} {id}", p.name);
            assert_eq!(p.values("org_incidents", "id").contains(id), sees, "{} {id}", p.name);
            assert_eq!(p.values("org_incident_notes", "incident_id").contains(id), sees, "{} {id}", p.name);
        }
    }
    assert!(state(&bia, "incidents")[0].get("error").is_none(), "a lista, que fica em disco, não leva o conteúdo");
    let add = |p: &Person, id: &str, kind: &str, body: &str| rpc(p, "add_incident_note", json!({ "p_incident": id, "p_kind": kind, "p_body": body }));
    let log = created(add(&bia, &one, "log", "redis: OOM"));
    let note = created(add(&fabi, &one, "note", "Reiniciei o Redis"));
    said(add(&davi, &one, "note", "x"), "not_found");
    said(add(&zeca, &one, "note", "x"), "not_found");
    for (kind, body) in [("closed", ""), ("opened", "x"), ("note", " "), ("log", &"x".repeat(8001)[..])] {
        said(add(&fabi, &one, kind, body), "bad_incident");
    }
    said(rpc(&fabi, "delete_incident_note", json!({ "p_note": log })), "forbidden");
    said(rpc(&davi, "delete_incident_note", json!({ "p_note": note })), "not_found");
    let extra = created(add(&fabi, &one, "note", "apagar"));
    rpc(&bia, "delete_incident_note", json!({ "p_note": extra })).unwrap();
    let opened = read(&fabi, &one)["notes"][0]["id"].as_str().unwrap().to_string();
    said(rpc(&bia, "delete_incident_note", json!({ "p_note": opened })), "not_found");
    // Encerrar pede a correção, e ninguém grava por cima do que não viu.
    let close = |p: &Person, id: &str, closed: bool| rpc(p, "close_incident", json!({ "p_incident": id, "p_closed": closed }));
    said(close(&fabi, &one, true), "needs_fix");
    let update = |p: &Person, id: &str, seen: &Value, fix: &str| rpc(p, "update_incident", json!({ "p_incident": id, "p_seen": seen, "p_title": "Loja fora do ar", "p_environment": "Produção", "p_severity": "high", "p_owner": bia.id(), "p_error": "Conexão recusada pelo Redis", "p_cause": "Memória cheia", "p_fix": fix }));
    let seen = read(&fabi, &one)["updated_at"].clone();
    update(&fabi, &one, &seen, "Limitar a memória do Redis").unwrap();
    said(update(&bia, &one, &seen, "outra"), "incident_changed");
    said(update(&bia, &one, &Value::Null, "outra"), "incident_changed");
    said(update(&davi, &one, &seen, "x"), "not_found");
    let solutions = |p: &Person, words: &[&str]| rpc(p, "solutions", json!({ "p_words": words })).unwrap().as_array().unwrap().iter().map(|s| (s["id"].as_str().unwrap().to_string(), s["hits"].as_i64().unwrap())).collect::<Vec<_>>();
    assert!(solutions(&fabi, &[]).is_empty(), "aberto não é solução");
    close(&fabi, &one, true).unwrap();
    close(&fabi, &one, true).unwrap();
    assert_eq!(read(&fabi, &one)["notes"].as_array().unwrap().iter().map(|n| n["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["opened", "log", "note", "closed"]);
    said(add(&fabi, &one, "note", "x"), "incident_closed");
    said(update(&bia, &one, &read(&bia, &one)["updated_at"], " \n"), "needs_fix");
    // A busca respeita quem vê o projeto e não liga para acento nem maiúscula, como o app.
    let asked = incidents::words("CONEXAO recusada: redis");
    let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
    for p in everybody {
        let want = if ["davi", "zeca"].contains(&p.name.as_str()) { vec![] } else { vec![(one.clone(), 3)] };
        assert_eq!(solutions(p, &asked), want, "{}", p.name);
    }
    assert!(solutions(&fabi, &["%%%", "r_dis"]).is_empty() && solutions(&fabi, &["nada disso"]).is_empty());
    let odd = "ÀÉÎÕÜÇÑ Ação ÿ ß %_";
    assert_eq!(psql_with("PSQL_OTHER", &format!("select sheepdesk_org.fold('{odd}')")).unwrap(), incidents::fold(odd));
    // Depois de encerrado é do time.
    said(rpc(&fabi, "delete_incident", json!({ "p_incident": one })), "forbidden");
    // Retenção: o log some 90 dias depois; a solução fica.
    psql(&format!("update public.org_incidents set closed_at = now() - interval '91 days' where id = '{one}'")).unwrap();
    assert!(!read(&fabi, &one)["notes"].as_array().unwrap().iter().any(|n| n["kind"] == "log") && !fabi.values("org_incident_notes", "kind").contains("log"));
    assert_eq!(solutions(&fabi, &["redis"]).len(), 1);
    assert!(!state(&fabi, "incidents").iter().any(|i| i["id"] == one.as_str()), "a lista só leva os recentes");
    let mine = created(incident(&fabi, &api, json!({ "p_title": "Sem querer" })));
    assert_eq!(psql(&format!("select count(*) from public.org_incident_notes where id = '{log}'")).unwrap(), "0");
    rpc(&fabi, "delete_incident", json!({ "p_incident": mine })).unwrap();
    close(&bia, &one, false).unwrap();
    assert!(solutions(&fabi, &["redis"]).is_empty());
    close(&bia, &one, true).unwrap();

    // O que a equipe vê sobre mim, auditoria e saída --------------------------------------------------------------
    let about = rpc(&fabi, "about_me", json!({})).unwrap();
    assert_eq!((about["incidents"][0]["title"].as_str(), about["incidents"][0]["opened"].as_bool(), about["incidents"][0]["owner"].as_bool()), (Some("Loja fora do ar"), Some(true), Some(false)));
    assert!(about["incident_notes"].to_string().contains("Reiniciei o Redis"));
    for key in ["profile", "teams", "claims", "pre_reviews", "skills", "handoffs", "replies", "dailies", "audit"] {
        assert!(!about[key].is_null(), "{key}");
    }
    let events = ana.values("org_audit", "event");
    for e in ["tasks.settings", "environment.saved", "environment.published", "environment.deleted", "server.created", "server.updated", "server.deleted", "incident.deleted"] {
        assert!(events.contains(e), "{e}");
    }
    ana.act(Action::RemoveMember { user: fabi.id() }).unwrap();
    for table in &TABLES[22..] {
        assert!(fabi.rows(table).is_empty(), "removida lê {table}");
    }
    let after = read(&bia, &one);
    assert!(after["created_by"].is_null() && after["notes"].as_array().unwrap().iter().any(|n| n["body"] == "Reiniciei o Redis" && n["author_id"].is_null()), "a solução é do time e fica, sem o nome de quem saiu");
    ana.act(Action::DeleteProject { project: api.clone() }).unwrap();
    for table in &TABLES[22..] {
        assert_eq!(psql(&format!("select count(*) from public.{table} where to_jsonb({table}) ->> 'project_id' = '{api}'")).unwrap(), "0");
    }

    // Limites.
    psql_with("PSQL_OTHER", &format!("insert into public.org_incident_notes (org_id, incident_id, kind, body) select '{}', '{general_one}', 'note', 'n' from generate_series(1, 200)", ana.org_id())).unwrap();
    said(add(&davi, &general_one, "note", "x"), "too_many_notes");
    psql_with("PSQL_OTHER", &format!("insert into public.org_servers (org_id, name, host, environment) select '{}', 's' || n, 'x.com', 'teste' from generate_series(1, 199) n", ana.org_id())).unwrap();
    said(save(&ana, None, json!({})), "too_many_servers");
    psql_with("PSQL_OTHER", &format!("insert into public.org_incidents (org_id, project_id, title, severity) select '{}', '{open}', 'n', 'low' from generate_series(1, 2000)", ana.org_id())).unwrap();
    said(incident(&edu, &open, json!({})), "too_many_incidents");
    created(incident(&zeca, &theirs, json!({})));
}

/// Um computador registrado: as chaves e o id no banco.
struct Computer {
    keys: seal::Keys,
    id: String,
}

use super::config_seal as seal;
use crate::httpclient::base64_encode as b64;

fn bytes(v: &Value) -> Vec<u8> {
    crate::webpush::b64url_decode(v.as_str().unwrap()).unwrap()
}

fn person_device(org: &str, v: &Value) -> seal::Device {
    seal::Device::parse(org, v["user_id"].as_str().unwrap(), &bytes(&v["receive_key"]), &bytes(&v["sign_key"])).unwrap()
}

#[test]
#[ignore]
fn configuracoes_da_equipe_e_atualizacao_da_versao_5() {
    for first in ["PSQL", "PSQL_OTHER"] {
        wipe();
        let old = server::MIGRATIONS[..5].iter().map(|m| m.1).collect::<Vec<_>>().join("\n");
        psql_with(first, &format!("begin;\n{old}\ncommit;\nnotify pgrst, 'reload schema';")).unwrap();
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(server::schema(&Person::server()).unwrap(), server::Schema::Outdated(5));
        upgrade_and_configure();
    }
}

fn upgrade_and_configure() {
    let created = |r: Result<Value, String>| r.unwrap().as_str().unwrap().to_string();
    let team = |p: &Person, name: &str| created(p.act(Action::SaveTeam { team: None, name: name.into() }));
    let (ana, zeca) = (Person::found("ana", "Equipe"), Person::found("zeca", "Outra"));
    let (red, blue) = (team(&ana, "Vermelho"), team(&ana, "Azul"));
    let (bia, davi) = (ana.bring("bia", "dev", Some(&red), "lead"), ana.bring("davi", "dev", Some(&blue), "dev"));
    let (edu, fabi) = (ana.bring("edu", "lead", None, "dev"), ana.bring("fabi", "dev", Some(&red), "dev"));
    let api = created(ana.act(project("Api", "https://github.com/time/api", false, &[&red])));
    let theirs = created(zeca.act(project("Deles", "https://github.com/outra/x", true, &[])));

    // App novo, banco na versão 5: tudo o que havia segue, e atualizar não muda nenhum dado.
    ana.org.refresh().unwrap();
    assert!(ana.org.status().view.unwrap()["delivery"].is_object());
    let dump = || TABLES[..27].iter().map(|t| psql_with("PSQL_OTHER", &format!("select jsonb_agg(to_jsonb(t) order by t::text) from public.{t} t")).unwrap()).collect::<Vec<_>>();
    let before = dump();
    for _ in 0..2 {
        assert!(psql_with("PSQL_OTHER", &server::schema_sql()).unwrap().contains(&format!("\"version\": {}", server::SCHEMA)));
    }
    assert_eq!(dump(), before, "nenhum dado mudou");
    let owners = psql("select count(distinct o) from (select tableowner o from pg_tables where schemaname = 'public' and (tablename like 'org\\_%' or tablename = 'organizations') union select pg_get_userbyid(proowner) from pg_proc where proname like 'sheepdesk_org%' or pronamespace = 'sheepdesk_org'::regnamespace) x").unwrap();
    assert_eq!(owners, "1", "um dono só");
    std::thread::sleep(Duration::from_secs(2));

    let rpc = |p: &Person, name: &str, mut args: Value| {
        if args["p_org"].is_null() {
            args["p_org"] = json!(p.org_id());
        }
        p.org.rpc(&format!("sheepdesk_org_{name}"), args).map_err(Fail::text)
    };
    let state = |p: &Person, part: &str| rpc(p, "config_state", json!({})).unwrap()[part].as_array().unwrap().clone();
    for p in [&ana, &bia, &davi, &edu, &fabi, &zeca] {
        p.org.refresh().unwrap();
        assert!(["devices", "versions", "requests", "grants", "publishers"].iter().all(|k| state(p, k).is_empty()), "{}", p.name);
    }
    for (p, publishes) in [(&ana, true), (&edu, true), (&bia, true), (&fabi, false), (&davi, false), (&zeca, false)] {
        assert_eq!(state(p, "publishes").contains(&json!(api)), publishes, "{}", p.name);
    }

    // Computadores -------------------------------------------------------------------------------------
    let add = |p: &Person, name: &str, receive: &[u8], sign: &[u8]| rpc(p, "add_device", json!({ "p_name": name, "p_receive_key": b64(receive), "p_sign_key": b64(sign) }));
    let register = |p: &Person| {
        let keys = seal::Keys::generate(&p.org_id(), &p.id());
        let id = created(add(p, &format!("pc-{}", p.name), keys.device().receive_key(), keys.device().sign_key()));
        assert_eq!(created(add(p, "de novo", keys.device().receive_key(), keys.device().sign_key())), id, "registrar de novo não duplica");
        Computer { keys, id }
    };
    let (a, b, e, f) = (register(&ana), register(&bia), register(&edu), register(&fabi));
    let (d, z) = (register(&davi), register(&zeca));
    said(add(&davi, "roubado", a.keys.device().receive_key(), a.keys.device().sign_key()), "bad_device");
    for (receive, sign) in [(&[4u8; 64][..], d.keys.device().sign_key()), (&[5u8; 65][..], &[4u8; 65][..]), (&[][..], &[][..])] {
        said(add(&davi, "x", receive, sign), "bad_device");
    }
    said(rpc(&davi, "add_device", json!({ "p_name": "x", "p_receive_key": "não é base64", "p_sign_key": null })), "bad_device");
    assert_eq!(state(&fabi, "devices").len(), 1, "cada um vê só os próprios");
    assert_eq!(state(&ana, "devices").len(), 1, "nem quem administra vê o computador de quem não pediu nada");

    // Publicar ----------------------------------------------------------------------------------------------
    let send = |p: &Person, c: &Computer, project: &str, number: u32, text: &[u8], to: &[&Computer]| {
        let place = seal::Place { org: p.org_id(), project: project.into(), number };
        let devices: Vec<_> = to.iter().map(|t| t.keys.device().clone()).collect();
        let (version, grants) = seal::publish(&c.keys, &place, text, &devices).unwrap();
        let ids = to.iter().map(|t| &t.id).chain([&c.id]);
        let grants: Vec<Value> = grants.iter().zip(ids).map(|((_, g), id)| json!({ "device": id, "wrapped": b64(&g.wrapped), "signature": b64(&g.signature) })).collect();
        json!({ "p_project": project, "p_device": c.id, "p_number": number, "p_content": b64(&version.content), "p_signature": b64(&version.signature), "p_grants": grants })
    };
    const SECRET: &str = "DB_PASSWORD=senha-de-teste em config/local.php";
    let publish = |p: &Person, args: Value| rpc(p, "publish_config", args);
    said(publish(&fabi, send(&fabi, &f, &api, 1, SECRET.as_bytes(), &[])), "forbidden");
    said(publish(&davi, send(&davi, &d, &api, 1, SECRET.as_bytes(), &[])), "not_found");
    said(publish(&zeca, send(&zeca, &z, &api, 1, SECRET.as_bytes(), &[])), "not_found");
    said(publish(&bia, send(&bia, &a, &api, 1, SECRET.as_bytes(), &[])), "device_unknown");
    said(publish(&bia, send(&bia, &b, &api, 2, SECRET.as_bytes(), &[])), "config_moved");
    said(publish(&bia, send(&bia, &b, &api, 1, SECRET.as_bytes(), &[&d])), "cannot_release");
    // O app recusa um computador de outra organização antes de encriptar; aqui, quem não usa o app tenta.
    let forged = Computer { keys: seal::Keys::generate(&bia.org_id(), &zeca.id()), id: z.id.clone() };
    said(publish(&bia, send(&bia, &b, &api, 1, SECRET.as_bytes(), &[&forged])), "cannot_release");
    said(publish(&bia, send(&bia, &b, &api, 1, SECRET.as_bytes(), &[&a, &a])), "already_released");
    for change in [json!({ "p_grants": [] }), json!({ "p_grants": null }), json!({ "p_grants": [{ "device": "x" }] }), json!({ "p_grants": [{ "device": b.id, "wrapped": "AA==", "signature": "AA==" }] }), json!({ "p_content": "!" }), json!({ "p_content": null }), json!({ "p_signature": "AA==" })] {
        let mut args = send(&bia, &b, &api, 1, SECRET.as_bytes(), &[]);
        args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        said(publish(&bia, args), "bad_config");
    }
    said(rpc(&fabi, "request_config", json!({ "p_project": api, "p_device": f.id })), "no_config");
    publish(&bia, send(&bia, &b, &api, 1, SECRET.as_bytes(), &[])).unwrap();
    // O dono do banco não acha nem o conteúdo nem o nome dos arquivos.
    for table in TABLES {
        let all = psql_with("PSQL_OTHER", &format!("select coalesce(jsonb_agg(to_jsonb(t)), '[]') from public.{table} t")).unwrap();
        for part in ["senha-de-teste", "DB_PASSWORD", "local.php"] {
            let hex: String = part.bytes().map(|b| format!("{b:02x}")).collect();
            assert!(!all.contains(part) && !all.contains(&hex), "{table} tem {part}");
        }
    }

    // Antes de liberar, ninguém lê os bytes, nem quem administra ------------------------------------------------
    let read = |p: &Person, number: u32| rpc(p, "config", json!({ "p_project": api, "p_number": number })).unwrap();
    for p in [&ana, &edu, &fabi, &davi, &zeca] {
        assert!(read(p, 1).is_null() && p.rows("org_config_contents").is_empty(), "{}", p.name);
    }
    assert_eq!(state(&fabi, "versions").len(), 1, "quem vê o projeto sabe que há configurações");
    assert!(state(&davi, "versions").is_empty() && state(&zeca, "versions").is_empty());

    // Pedir e liberar ----------------------------------------------------------------------------------------
    let ask = |p: &Person, c: &Computer| rpc(p, "request_config", json!({ "p_project": api, "p_device": c.id }));
    let fetch = |p: &Person, c: &Computer, number: u32| {
        let v = read(p, number);
        let version = seal::Version { place: seal::Place { org: p.org_id(), project: api.clone(), number }, author: person_device(&p.org_id(), &v["author"]), content: bytes(&v["content"]), signature: bytes(&v["signature"]) };
        let g = v["grants"].as_array().unwrap().iter().find(|g| g["device_id"] == c.id.as_str()).unwrap().clone();
        (version, seal::Grant { by: person_device(&p.org_id(), &g["by"]), wrapped: bytes(&g["wrapped"]), signature: bytes(&g["signature"]) })
    };
    let local = |_: ()| { let db = rusqlite::Connection::open_in_memory().unwrap(); db.execute_batch(seal::SCHEMA).unwrap(); db };
    let (db_b, db_f) = (local(()), local(()));
    let (trust_b, trust_f) = (seal::Trust { db: &db_b, server: "x", account: "bia" }, seal::Trust { db: &db_f, server: "x", account: "fabi" });
    said(ask(&davi, &d), "not_found");
    said(ask(&fabi, &a), "device_unknown");
    let (version, mine) = fetch(&bia, &b, 1);
    let release = |p: &Person, by: &Computer, to: &Computer, number: u32| {
        let g = seal::release(&b.keys, &trust_b, &version, &mine, to.keys.device()).unwrap();
        rpc(p, "release_config", json!({ "p_project": api, "p_number": number, "p_device": to.id, "p_by": by.id, "p_wrapped": b64(&g.wrapped), "p_signature": b64(&g.signature) }))
    };
    said(release(&bia, &b, &f, 1), "not_requested");
    ask(&fabi, &f).unwrap();
    ask(&fabi, &f).unwrap();
    // Quem publica vê o pedido, e o computador de quem pediu com as chaves certas.
    let seen = state(&bia, "devices").into_iter().find(|x| x["id"] == f.id.as_str()).unwrap();
    assert_eq!(person_device(&bia.org_id(), &seen).code(), f.keys.device().code());
    assert!(state(&bia, "requests").len() == 1 && state(&edu, "requests").len() == 1 && state(&davi, "requests").is_empty());
    said(release(&fabi, &f, &f, 1), "forbidden");
    said(release(&ana, &a, &f, 1), "not_released");
    said(release(&bia, &a, &f, 1), "device_unknown");
    said(release(&bia, &b, &f, 2), "config_moved");
    release(&bia, &b, &f, 1).unwrap();
    said(release(&bia, &b, &f, 1), "not_requested");
    said(ask(&fabi, &f), "already_released");
    assert!(state(&bia, "requests").is_empty());
    // De ponta a ponta: o que a Bia publicou é o que a Fabi abre, depois de confirmar o código.
    let (v, g) = fetch(&fabi, &f, 1);
    assert!(matches!(seal::open(&f.keys, &trust_f, &v, &g), Err(seal::Refusal::Unknown(_))));
    trust_f.confirm(b.keys.device()).unwrap();
    assert_eq!(&*seal::open(&f.keys, &trust_f, &v, &g).unwrap(), SECRET.as_bytes());
    assert_eq!(read(&fabi, 1)["grants"].as_array().unwrap().len(), 1, "só a liberação do próprio computador");

    // Desenvolvedor autorizado a publicar -------------------------------------------------------------------------
    let allow = |p: &Person, user: &Person, on: bool| rpc(p, "set_config_publisher", json!({ "p_project": api, "p_user": user.id(), "p_allowed": on }));
    said(allow(&fabi, &fabi, true), "forbidden");
    said(allow(&bia, &davi, true), "cannot_release");
    said(allow(&bia, &zeca, true), "not_found");
    said(allow(&zeca, &zeca, true), "not_found");
    allow(&bia, &fabi, true).unwrap();
    said(allow(&fabi, &fabi, false), "forbidden");
    publish(&fabi, send(&fabi, &f, &api, 2, b"dois", &[&b, &e])).unwrap();
    said(publish(&bia, send(&bia, &b, &api, 2, b"dois", &[])), "config_moved");
    allow(&bia, &fabi, false).unwrap();
    said(publish(&fabi, send(&fabi, &f, &api, 3, b"tres", &[])), "forbidden");

    // Quem publica sai do time e depois da organização: perde a leitura, e a assinatura segue conferível -------------
    bia.act(Action::SetTeamMember { team: red.clone(), user: fabi.id(), role: None }).unwrap();
    assert!(read(&fabi, 2).is_null() && fabi.rows("org_config_contents").is_empty() && fabi.rows("org_config_grants").is_empty(), "a liberação antiga não vale fora do time");
    assert!(state(&bia, "grants").iter().any(|g| g["device_id"] == f.id.as_str() && g["eligible"] == false));
    said(publish(&bia, send(&bia, &b, &api, 3, b"tres", &[&f])), "cannot_release");
    ana.act(Action::RemoveMember { user: fabi.id() }).unwrap();
    assert_eq!(psql(&format!("select count(*) from public.org_config_grants where device_id = '{}'", f.id)).unwrap(), "0");
    let (v, g) = fetch(&bia, &b, 2);
    trust_b.confirm(f.keys.device()).unwrap();
    assert_eq!(&*seal::open(&b.keys, &trust_b, &v, &g).unwrap(), b"dois");

    // Revogar, excluir e o limite de versões ------------------------------------------------------------------------
    let revoke = |p: &Person, c: &Computer| rpc(p, "revoke_config", json!({ "p_project": api, "p_device": c.id }));
    said(revoke(&davi, &e), "not_found");
    said(revoke(&bia, &z), "not_found");
    revoke(&bia, &e).unwrap();
    said(revoke(&bia, &e), "not_found");
    assert!(read(&edu, 2).is_null());
    for n in 3..=7 {
        publish(&bia, send(&bia, &b, &api, n, b"mais uma", &[])).unwrap();
    }
    assert_eq!(psql("select string_agg(number::text, ',' order by number) from public.org_config_contents").unwrap(), "3,4,5,6,7");
    assert_eq!(psql("select count(*) || ' ' || count(removed_at) from public.org_config_versions").unwrap(), "7 2", "a linha da versão fica");
    let delete = |p: &Person, n: u32| rpc(p, "delete_config", json!({ "p_project": api, "p_number": n }));
    said(delete(&davi, 7), "not_found");
    said(delete(&zeca, 7), "not_found");
    delete(&bia, 7).unwrap();
    said(delete(&bia, 7), "not_found");
    assert!(read(&bia, 7).is_null());
    said(publish(&bia, send(&bia, &b, &api, 7, b"de novo", &[])), "config_moved");
    publish(&bia, send(&bia, &b, &api, 8, b"oito", &[])).unwrap();
    // O maior pacote aceito passa inteiro.
    let large = vec![7u8; 4 * 1024 * 1024 + 128 * 1024];
    publish(&bia, send(&bia, &b, &api, 9, &large, &[])).unwrap();
    let (v, g) = fetch(&bia, &b, 9);
    assert_eq!(&*seal::open(&b.keys, &trust_b, &v, &g).unwrap(), &large);
    said(publish(&bia, send(&bia, &b, &api, 10, &vec![7u8; 4_400_000], &[])), "bad_config");

    // Fora do app: nada se grava direto, e outra organização não vê nada.
    for table in &TABLES[27..] {
        assert!(zeca.rows(table).iter().all(|r| r["org_id"] == zeca.org_id().as_str()), "{table}");
        for method in ["POST", "PATCH", "DELETE"] {
            let (status, body) = ana.raw(method, &format!("{table}?org_id=eq.{}", ana.org_id()), json!({ "org_id": ana.org_id() }));
            assert!(status == 403 || status == 401, "{method} {table}: {status} {body}");
        }
    }
    said(rpc(&zeca, "publish_config", { let mut x = send(&zeca, &z, &api, 10, b"x", &[]); x["p_org"] = json!(ana.org_id()); x }), "not_member");
    assert_eq!(rpc(&zeca, "config_state", json!({ "p_org": ana.org_id() })).unwrap()["versions"], json!([]));
    publish(&zeca, send(&zeca, &z, &theirs, 1, b"deles", &[])).unwrap();

    // Computadores: tirar leva as liberações junto.
    said(rpc(&davi, "remove_device", json!({ "p_device": b.id })), "not_found");
    said(rpc(&zeca, "remove_device", json!({ "p_device": b.id })), "not_found");
    rpc(&ana, "remove_device", json!({ "p_device": b.id })).unwrap();
    assert!(read(&bia, 9).is_null());
    for _ in 0..9 {
        register(&davi);
    }
    let extra = seal::Keys::generate(&davi.org_id(), &davi.id());
    said(add(&davi, "onze", extra.device().receive_key(), extra.device().sign_key()), "too_many_devices");

    // O que aparece na atividade e em "O que a equipe vê sobre você".
    let events = ana.values("org_audit", "event");
    for e in ["device.added", "device.removed", "config.published", "config.requested", "config.released", "config.revoked", "config.deleted", "config.publisher_added", "config.publisher_removed"] {
        assert!(events.contains(e), "{e}");
    }
    let about = rpc(&bia, "about_me", json!({})).unwrap();
    assert!(about["computers"] == json!([]) && about["configs"].as_array().unwrap().len() == 8 && about["incidents"].is_array(), "{about}");
}

/// Uma máquina: a conta, as chaves, o banco local e a pasta do projeto.
struct Machine<'a> {
    p: &'a Person,
    me: configs::Me,
    db: Mutex<rusqlite::Connection>,
    at: crate::runner::Location,
}

impl<'a> Machine<'a> {
    fn new(p: &'a Person, name: &str) -> Self {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(seal::SCHEMA).unwrap();
        db.execute_batch(config_disk::UNDO_SCHEMA).unwrap();
        let dir = p.dir.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(Command::new("git").arg("init").arg("-q").current_dir(&dir).status().unwrap().success());
        std::fs::write(dir.join(".gitignore"), ".env\nconfig/local.json\n").unwrap();
        let dir = dir.to_string_lossy().into_owned();
        let me = configs::Me { server: Person::server().url, org: p.org_id(), user: p.id(), keys: seal::Keys::generate(&p.org_id(), &p.id()) };
        Machine { p, me, db: Mutex::new(db), at: crate::runner::Location { runner: crate::runner::Runner::Native, exec_dir: dir.clone(), host_dir: dir } }
    }

    fn file(&self, path: &str) -> PathBuf {
        Path::new(&self.at.host_dir).join(path)
    }

    fn sending(&self, project: &str, files: &[config_disk::Selected], skip: &[String]) -> Result<configs::Sending, String> {
        configs::sending(&self.p.org, &self.db, &self.me, project, |last| config_disk::build(&self.at, files, last), skip)
    }

    fn publish(&self, project: &str, files: &[config_disk::Selected]) -> Result<(), String> {
        let s = self.sending(project, files, &[])?;
        configs::publish(&self.p.org, &self.db, &self.me, project, &s, &s.plan.token)
    }

    fn look(&self, project: &str) -> configs::Seen {
        configs::look(&self.p.org, &self.db, &self.me, project).unwrap()
    }

    /// O pedido desta máquina: (id do computador, código).
    fn request(&self, project: &str) -> (String, String) {
        configs::request(&self.p.org, &self.me, project).unwrap();
        let state = self.p.org.rpc("sheepdesk_org_config_state", json!({ "p_org": self.p.org_id() })).map_err(Fail::text).unwrap();
        let id = state["requests"].as_array().unwrap().iter().find(|r| r["project_id"] == project).unwrap()["device_id"].as_str().unwrap().to_string();
        (id, self.me.keys.device().code())
    }

    fn release(&self, project: &str, (id, code): &(String, String)) -> Result<Option<configs::Confirm>, String> {
        configs::release(&self.p.org, &self.db, &self.me, project, id, code)
    }

    fn confirm(&self, project: &str, code: &str) -> Result<(), String> {
        configs::confirm(&self.p.org, &self.db, &self.me, project, code)
    }
}

/// O que as telas fazem, com duas pastas: quem publica, quem chega e quem libera depois.
#[test]
#[ignore]
fn configuracoes_da_equipe_de_ponta_a_ponta() {
    wipe();
    psql_with("PSQL_OTHER", &server::schema_sql()).unwrap();
    std::thread::sleep(Duration::from_secs(2));
    let created = |r: Result<Value, String>| r.unwrap().as_str().unwrap().to_string();
    let ana = Person::found("ana", "Equipe");
    let red = created(ana.act(Action::SaveTeam { team: None, name: "Vermelho".into() }));
    let (edu, fabi) = (ana.bring("edu", "lead", None, "dev"), ana.bring("fabi", "dev", Some(&red), "dev"));
    let api = created(ana.act(project("Api", "https://github.com/time/api", false, &[&red])));
    let (a, e, f) = (Machine::new(&ana, "a"), Machine::new(&edu, "e"), Machine::new(&fabi, "f"));
    let env = |notes: &[&str]| -> config_disk::Selected { serde_json::from_value(json!({ "path": ".env", "personal": notes.iter().map(|n| json!({ "name": n, "note": "peça no portal" })).collect::<Vec<_>>() })).unwrap() };
    let conf = || -> config_disk::Selected { serde_json::from_value(json!({ "path": "config/local.json" })).unwrap() };

    assert!(matches!(f.look(&api), configs::Seen::Nothing));
    std::fs::write(a.file(".env"), "DB=time\nTOKEN=so-da-ana\n").unwrap();
    std::fs::create_dir_all(a.file("config")).unwrap();
    std::fs::write(a.file("config/local.json"), "{ \"chave\": \"da-equipe\" }\n").unwrap();
    let old = a.sending(&api, &[env(&["TOKEN"])], &[]).unwrap();
    a.publish(&api, &[env(&["TOKEN"]), conf()]).unwrap();
    assert!(configs::publish(&ana.org, &a.db, &a.me, &api, &old, "outra prévia").is_err());
    said(configs::publish(&ana.org, &a.db, &a.me, &api, &old, &old.plan.token), "config_moved");

    // Quem chega pede, e só o código comparado libera.
    assert!(matches!(f.look(&api), configs::Seen::Closed));
    let asked = f.request(&api);
    assert!(a.release(&api, &(asked.0.clone(), e.me.keys.device().code())).is_err());
    assert!(e.release(&api, &asked).is_err(), "quem não abre não libera");
    assert!(a.release(&api, &asked).unwrap().is_none());
    let configs::Seen::Ask(who) = f.look(&api) else { panic!("precisa confirmar quem liberou") };
    assert_eq!((who.user.as_str(), who.code.as_str()), (ana.id().as_str(), a.me.keys.device().code().as_str()));
    assert!(f.confirm(&api, &e.me.keys.device().code()).is_err());
    f.confirm(&api, &who.code).unwrap();

    let configs::Seen::Open(o) = f.look(&api) else { panic!("liberado e confirmado") };
    let values = [("TOKEN".to_string(), "da-fabi".to_string())].into();
    let plan = config_disk::plan(&f.at, &o.package, None, &o.hash, None, &values).unwrap();
    let done = config_disk::write(&f.db.lock().unwrap(), 1, &f.at, &plan, &plan.token, &[]).unwrap();
    assert!(done.len() == 2 && done.iter().all(|w| w.error.is_empty()), "{done:?}");
    assert_eq!(std::fs::read_to_string(f.file(".env")).unwrap(), "DB=time\nTOKEN=da-fabi\n");
    assert_eq!(std::fs::read(f.file("config/local.json")).unwrap(), std::fs::read(a.file("config/local.json")).unwrap());

    // Outra pessoa libera e publica. Quem já tinha acesso continua, depois de confirmado o novo autor.
    let asked = e.request(&api);
    a.release(&api, &asked).unwrap();
    let s = e.sending(&api, &[conf()], &[]);
    assert!(s.is_err(), "o arquivo não existe na pasta do Edu");
    std::fs::write(e.file(".env"), "DB=novo\nTOKEN=do-edu\n").unwrap();
    let s = e.sending(&api, &[env(&[])], &[]).unwrap();
    assert!(!s.plan.compared && s.plan.receivers.iter().any(|r| r.problem == "unknown"), "sem confirmar a Ana, não aceita a lista do banco");
    e.confirm(&api, &a.me.keys.device().code()).unwrap();
    let s = e.sending(&api, &[env(&[])], &[]).unwrap();
    assert!(s.plan.compared && s.plan.dropped == ["config/local.json"] && s.plan.receivers.len() == 2 && s.plan.receivers.iter().all(|r| r.problem.is_empty()));
    assert!(s.plan.notices.iter().any(|n| n.kind == "lost" && n.name == "TOKEN"), "avisa que o pessoal iria para a equipe");
    e.publish(&api, &[env(&["TOKEN"])]).unwrap();
    let configs::Seen::Ask(who) = f.look(&api) else { panic!("novo autor") };
    f.confirm(&api, &who.code).unwrap();
    let configs::Seen::Open(o) = f.look(&api) else { panic!() };
    // A versão que ela já tinha ainda abre, só para comparar, e não conta como andar para trás.
    let (had, old) = configs::base(&fabi.org, &f.db, &f.me, &api, Some(1), o.number).unwrap().expect("a versão 1 ainda abre");
    assert!(had == 1 && configs::base(&fabi.org, &f.db, &f.me, &api, None, o.number).unwrap().is_none() && configs::base(&fabi.org, &f.db, &f.me, &api, Some(2), 2).unwrap().is_none());
    assert_eq!(config_disk::changes(&old, &o.package).iter().map(|c| (c.path.as_str(), c.state)).collect::<Vec<_>>(), [(".env", "changed"), ("config/local.json", "removed")]);
    let next = config_disk::plan(&f.at, &o.package, Some(&old), &o.hash, None, &Default::default()).unwrap();
    assert_eq!(next.files[0].view.lines.iter().map(|l| l.state).collect::<Vec<_>>(), ["replaced", "kept"], "só a equipe mudou");
    assert!(matches!(f.look(&api), configs::Seen::Open(_)));
    let plan = config_disk::plan(&f.at, &o.package, None, &o.hash, None, &Default::default()).unwrap();
    assert_eq!(plan.files[0].view.lines.iter().map(|l| l.state).collect::<Vec<_>>(), ["differs", "kept"]);
    assert_eq!(plan.files[0].view.lines[0].team, "novo");

    // Um computador que o banco inclui por conta própria não entra na próxima versão.
    let spy = seal::Keys::generate(&edu.org_id(), &fabi.id());
    psql_with("PSQL_OTHER", &format!("update public.org_devices set receive_key = decode('{}', 'base64'), sign_key = decode('{}', 'base64') where user_id = '{}'", b64(spy.device().receive_key()), b64(spy.device().sign_key()), fabi.id())).unwrap();
    let s = e.sending(&api, &[env(&["TOKEN"])], &[]).unwrap();
    assert_eq!(s.plan.receivers.iter().find(|r| r.user == fabi.id()).unwrap().problem, "tampered");
    // E um banco que esconde a última versão não consegue uma publicação por cima.
    psql_with("PSQL_OTHER", "delete from public.org_config_versions where number = 2").unwrap();
    assert!(e.sending(&api, &[env(&["TOKEN"])], &[]).is_err());
}

/// O banco já tinha liberações quando ganhou o registro de quem podia abrir o quê.
#[test]
#[ignore]
fn o_que_trocar_quando_alguem_sai_e_atualizacao_da_versao_6() {
    wipe();
    let old = server::MIGRATIONS[..6].iter().map(|m| m.1).collect::<Vec<_>>().join("\n");
    psql_with("PSQL_OTHER", &format!("begin;\n{old}\ncommit;\nnotify pgrst, 'reload schema';")).unwrap();
    std::thread::sleep(Duration::from_secs(2));
    let created = |r: Result<Value, String>| r.unwrap().as_str().unwrap().to_string();
    let (ana, zeca) = (Person::found("ana", "Equipe"), Person::found("zeca", "Outra"));
    let red = created(ana.act(Action::SaveTeam { team: None, name: "Vermelho".into() }));
    let (edu, fabi, gil) = (ana.bring("edu", "lead", None, "dev"), ana.bring("fabi", "dev", Some(&red), "dev"), ana.bring("gil", "dev", Some(&red), "dev"));
    let api = created(ana.act(project("Api", "https://github.com/time/api", false, &[&red])));
    let (a, e, f) = (Machine::new(&ana, "a"), Machine::new(&edu, "e"), Machine::new(&fabi, "f"));
    let env: config_disk::Selected = serde_json::from_value(json!({ "path": ".env", "personal": [] })).unwrap();
    let publish = |text: &str| {
        std::fs::write(a.file(".env"), text).unwrap();
        a.publish(&api, std::slice::from_ref(&env)).unwrap();
    };
    publish("DB_SENHA=um\nCHAVE=c\n");
    let asked = f.request(&api);
    a.release(&api, &asked).unwrap();

    // Na versão 6, o app novo diz o que falta e o resto segue.
    let needs = configs::left(&ana.org, &a.db, &a.me, &api, &fabi.id()).unwrap_err();
    assert!(needs.contains('7'), "{needs}");
    let kept = || TABLES[27..33].iter().map(|t| psql_with("PSQL_OTHER", &format!("select jsonb_agg(to_jsonb(t) order by t::text) from public.{t} t")).unwrap()).collect::<Vec<_>>();
    let before = kept();
    for _ in 0..2 {
        psql_with("PSQL_OTHER", &server::schema_sql()).unwrap();
    }
    assert_eq!(kept(), before);
    std::thread::sleep(Duration::from_secs(2));
    ana.org.refresh().unwrap();

    let state = |p: &Person| p.org.rpc("sheepdesk_org_config_state", json!({ "p_org": p.org_id() })).map_err(Fail::text).unwrap()["left"].clone();
    let settle = |p: &Person, org: &Person, user: &str, n: u32| p.org.rpc("sheepdesk_org_settle_config", json!({ "p_org": org.org_id(), "p_project": api, "p_user": user, "p_number": n })).map_err(Fail::text);
    assert_eq!(ana.rows("org_config_readers").len(), 2, "as liberações de antes entram no registro");
    assert!(fabi.rows("org_config_readers").is_empty() && zeca.rows("org_config_readers").is_empty(), "só quem publica lê");
    assert_eq!(state(&ana), json!([]), "ninguém saiu");
    said(settle(&ana, &ana, &fabi.id(), 1), "not_found");

    publish("DB_SENHA=dois\nCHAVE=c\nNOVA_CHAVE=n\n");
    let asked = e.request(&api);
    a.release(&api, &asked).unwrap();
    e.confirm(&api, &a.me.keys.device().code()).unwrap();
    // Tirar o acesso não apaga o registro: ela pode ter baixado antes.
    let own = ana.rows("org_devices").into_iter().find(|d| d["user_id"] == fabi.id().as_str()).unwrap();
    ana.org.rpc("sheepdesk_org_revoke_config", json!({ "p_org": ana.org_id(), "p_project": api, "p_device": own["id"] })).map_err(Fail::text).unwrap();
    let id = fabi.id();
    ana.act(Action::RemoveMember { user: id.clone() }).unwrap();
    publish("DB_SENHA=tres\nCHAVE=c\nNOVA_CHAVE=n\n");

    assert_eq!(state(&ana), json!([{ "project_id": api, "user_id": id, "name": "fabi", "numbers": [1, 2] }]));
    assert_eq!(state(&edu).as_array().unwrap().len(), 1);
    assert!(state(&gil) == json!([]) && state(&zeca) == json!([]));
    let show = |l: &configs::Left| l.items.iter().map(|i| format!("{} {}", i.name, i.state)).collect::<Vec<_>>().join(", ");
    let left = configs::left(&ana.org, &a.db, &a.me, &api, &id).unwrap();
    assert_eq!((left.number, left.now, left.closed.len(), show(&left).as_str()), (2, 3, 0, "CHAVE same, NOVA_CHAVE same, DB_SENHA changed"));
    // Edu nunca abriu a versão 1: o que sobra fica em dúvida, em vez de parecer resolvido.
    let left = configs::left(&edu.org, &e.db, &e.me, &api, &id).unwrap();
    assert_eq!((left.closed.clone(), show(&left).as_str()), (vec![1], "CHAVE same, NOVA_CHAVE same, DB_SENHA unsure"));
    assert!(configs::left(&ana.org, &a.db, &a.me, &api, &gil.id()).is_err());

    // Dar por trocado: só quem publica, e vale para todos.
    said(settle(&gil, &ana, &id, 2), "forbidden");
    said(settle(&zeca, &ana, &id, 2), "not_member");
    said(settle(&edu, &ana, &id, 9), "not_found");
    settle(&edu, &ana, &id, 2).unwrap();
    assert_eq!(state(&ana), json!([]));
    assert!(ana.values("org_audit", "event").contains("config.settled"));

    // Sair só do time também conta, e quem volta a ver o projeto deixa a lista.
    let g = Machine::new(&gil, "g");
    let asked = g.request(&api);
    a.release(&api, &asked).unwrap();
    let about = gil.org.rpc("sheepdesk_org_about_me", json!({ "p_org": gil.org_id() })).map_err(Fail::text).unwrap();
    assert_eq!(about["config_reads"], json!([{ "project": "Api", "numbers": [3] }]));
    ana.act(Action::SetTeamMember { team: red.clone(), user: gil.id(), role: None }).unwrap();
    assert_eq!(state(&ana)[0]["numbers"], json!([3]));
    ana.act(Action::SetTeamMember { team: red.clone(), user: gil.id(), role: Some("dev".into()) }).unwrap();
    assert_eq!(state(&ana), json!([]));

    // Nada se grava direto.
    for table in &TABLES[33..] {
        for method in ["POST", "PATCH", "DELETE"] {
            let (status, _) = ana.raw(method, &format!("{table}?org_id=eq.{}", ana.org_id()), json!({ "org_id": ana.org_id() }));
            assert!(status == 403 || status == 401, "{method} {table}: {status}");
        }
    }
}

/// A receita de preparar o ambiente: quem publica, quem lê e o que o banco recusa.
#[test]
#[ignore]
fn receita_da_equipe_e_atualizacao_da_versao_7() {
    wipe();
    let old = server::MIGRATIONS[..7].iter().map(|m| m.1).collect::<Vec<_>>().join("\n");
    psql_with("PSQL_OTHER", &format!("begin;\n{old}\ncommit;\nnotify pgrst, 'reload schema';")).unwrap();
    std::thread::sleep(Duration::from_secs(2));
    let created = |r: Result<Value, String>| r.unwrap().as_str().unwrap().to_string();
    let (ana, zeca) = (Person::found("ana", "Equipe"), Person::found("zeca", "Outra"));
    let red = created(ana.act(Action::SaveTeam { team: None, name: "Vermelho".into() }));
    let blue = created(ana.act(Action::SaveTeam { team: None, name: "Azul".into() }));
    let (bia, fabi, davi) = (ana.bring("bia", "dev", Some(&red), "lead"), ana.bring("fabi", "dev", Some(&red), "dev"), ana.bring("davi", "dev", Some(&blue), "dev"));
    let api = created(ana.act(project("Api", "https://github.com/time/api", false, &[&red])));
    ana.org.rpc("sheepdesk_org_save_kit_steps", json!({ "p_org": ana.org_id(), "p_project": api, "p_body": "Pedir a VPN" })).unwrap();

    // Na versão 7, o app novo funciona e só não tem a receita.
    ana.org.refresh().unwrap();
    assert_eq!(ana.org.status().schema, server::Schema::Outdated(7));
    let work = |p: &Person| p.org.rpc("sheepdesk_org_work_state", json!({ "p_org": p.org_id() })).map_err(Fail::text).unwrap();
    assert!(work(&ana)["recipes"].is_null());
    let kept = || TABLES[..35].iter().map(|t| psql_with("PSQL_OTHER", &format!("select jsonb_agg(to_jsonb(t) order by t::text) from public.{t} t")).unwrap()).collect::<Vec<_>>();
    let before = kept();
    for _ in 0..2 {
        psql_with("PSQL_OTHER", &server::schema_sql()).unwrap();
    }
    assert_eq!(kept(), before);
    std::thread::sleep(Duration::from_secs(2));
    ana.org.refresh().unwrap();
    assert_eq!(ana.org.status().schema, server::Schema::Current);

    let save = |p: &Person, steps: &Value, number: i32| p.org.rpc("sheepdesk_org_save_kit_recipe", json!({ "p_org": ana.org_id(), "p_project": api, "p_steps": steps, "p_number": number })).map_err(Fail::text);
    let step = |c: &str| json!({ "kind": "command", "name": "Instalar", "os": "any", "command": c, "service": null, "done_if": "vendor", "wipes": false, "retry": 60 });
    let good = json!([
        step("composer install"),
        { "kind": "keep", "name": "Vite", "os": "linux", "command": "npm run dev", "service": "node" },
        { "kind": "containers", "name": "Subir", "os": "any" },
        { "kind": "wait", "name": "Esperar", "os": "any", "url": "http://localhost:8000", "status": 0, "seconds": 120 },
        { "kind": "manual", "name": "VPN", "os": "any", "text": "Peça à infra" },
    ]);
    // Quem lidera o time publica; dev, outro time e outra organização, não.
    said(save(&fabi, &good, 0), "forbidden");
    assert!(save(&davi, &good, 0).is_err());
    said(save(&zeca, &good, 0), "not_member");
    save(&bia, &good, 0).unwrap();
    // O que o app escreve é o que o banco guarda e o que chega a quem lê.
    let got = recipes::of(&work(&fabi), &api).unwrap();
    assert_eq!((got.number, got.author.as_str(), json!(got.steps.unwrap())), (1, "bia", good.clone()));
    // Quem publicou não é avisado da própria mudança.
    assert!(!got.mine && recipes::of(&work(&bia), &api).unwrap().mine);
    for p in [&davi, &zeca] {
        assert_eq!(work(p)["recipes"], json!([]), "{}", p.name);
        assert!(p.rows("org_kit_recipes").is_empty());
    }
    assert_eq!(work(&ana)["steps"][0]["body"], "Pedir a VPN");

    // Duas pessoas ao mesmo tempo: a segunda precisa ver a primeira.
    said(save(&ana, &json!([step("npm ci")]), 0), "recipe_moved");
    save(&ana, &json!([step("npm ci")]), 1).unwrap();
    said(save(&bia, &good, 1), "recipe_moved");
    said(save(&bia, &json!([]), 1), "recipe_moved");

    let with = |key: &str, value: Value| {
        let mut s = step("npm ci");
        s[key] = value;
        json!([s])
    };
    let without = |key: &str| {
        let mut s = step("npm ci");
        s.as_object_mut().unwrap().remove(key);
        json!([s])
    };
    for bad in [
        json!({}), json!("x"), json!(["x"]), json!([{}]), json!(vec![step("x"); 21]),
        with("token", json!("x")), with("kind", json!("outro")), with("kind", Value::Null), with("os", json!("mac")), with("name", json!("")), with("name", json!("a\nb")),
        with("command", json!("")), with("command", json!("x".repeat(1001))), with("command", json!("a\u{1b}b")), with("command", json!("curl https://eu:senha@x.com")), with("command", json!(1)),
        with("service", json!("-x")), with("service", json!("a b")), with("wipes", json!("sim")), with("retry", json!(601)), with("retry", json!(-1)), with("retry", json!(1.5)), with("retry", json!("9")),
        without("command"), without("service"), without("retry"), without("os"), without("kind"),
        json!([{ "kind": "wait", "name": "x", "os": "any", "url": "http://localhost", "status": 0, "seconds": 0 }]),
        json!([{ "kind": "manual", "name": "x", "os": "any", "text": "" }]),
        json!([{ "kind": "containers", "name": "x", "os": "any", "command": "rm" }]),
    ] {
        let refused = save(&ana, &bad, 2).unwrap_err();
        assert_eq!(refused, server::text_of("sheepdesk_org:bad_recipe").unwrap(), "{bad}");
    }
    assert!(ana.org.rpc("sheepdesk_org_save_kit_recipe", json!({ "p_org": ana.org_id(), "p_project": api, "p_steps": null, "p_number": 2 })).is_err());

    for method in ["POST", "PATCH", "DELETE"] {
        let (status, _) = ana.raw(method, &format!("org_kit_recipes?org_id=eq.{}", ana.org_id()), json!({ "org_id": ana.org_id() }));
        assert!(status == 403 || status == 401, "{method}: {status}");
    }
    let about = |p: &Person| p.org.rpc("sheepdesk_org_about_me", json!({ "p_org": p.org_id() })).map_err(Fail::text).unwrap()["recipes"].clone();
    assert_eq!((about(&ana)[0]["project"].as_str(), about(&bia)), (Some("Api"), json!([])));
    assert!(ana.values("org_audit", "event").contains("kit.recipe"));

    // Quem publicou sai e a receita fica. Lista vazia tira do kit; o projeto apagado leva a dele.
    save(&bia, &good, 2).unwrap();
    ana.act(Action::RemoveMember { user: bia.id() }).unwrap();
    assert_eq!(recipes::of(&work(&fabi), &api).unwrap().author, "bia");
    save(&ana, &json!([]), 3).unwrap();
    assert_eq!(work(&fabi)["recipes"], json!([]));
    save(&ana, &good, 0).unwrap();
    ana.act(Action::DeleteProject { project: api.clone() }).unwrap();
    assert_eq!(psql_with("PSQL_OTHER", "select count(*) from public.org_kit_recipes").unwrap(), "0");
}
