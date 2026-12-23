use super::*;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};

const PUBLIC: &str = "sb_publishable_abcDEF123_-x";
const MACHINE: &str = "11111111-2222-3333-4444-555555555555";

fn jwt(claims: &str) -> String {
    format!("eyJhbGciOiJIUzI1NiJ9.{}.c2ln", crate::webpush::b64url(claims.as_bytes()))
}

#[test]
fn endereco_so_aceita_https_e_a_origem() {
    let ok = |t: &str| check_url(t, "URL").unwrap();
    assert_eq!(ok(" https://ABC.supabase.co/ "), "https://abc.supabase.co");
    assert_eq!(ok("https://api.exemplo.com:8443"), "https://api.exemplo.com:8443");
    assert_eq!(ok("https://api.exemplo.com:443"), "https://api.exemplo.com");
    assert_eq!(ok("http://127.0.0.1:54321/"), "http://127.0.0.1:54321");
    assert_eq!(ok("http://localhost:54321"), "http://localhost:54321");
    for bad in [
        "", "abc.supabase.co", "http://abc.supabase.co", "http://127.0.0.1.evil.com", "http://localhost.evil.com",
        "ftp://abc.supabase.co", "javascript:alert(1)", "file:///etc/passwd", "https://u:SENHA@abc.supabase.co", "https://u@abc.supabase.co",
        "https://abc.supabase.co/rest/v1", "https://abc.supabase.co?x=SENHA", "https://abc.supabase.co/#x", "https://*.supabase.co",
        "https://abc", "https://abc..co", "https://abc.co;x", "https://abc.co x",
    ] {
        let e = check_url(bad, "URL").expect_err(bad);
        assert!(!e.contains("SENHA"), "o erro não repete o que foi digitado: {e}");
    }
}

#[test]
fn chave_secreta_e_recusada_e_nao_aparece_no_erro() {
    assert_eq!(check_key(&format!(" {PUBLIC} ")).unwrap(), PUBLIC);
    let anon = jwt(r#"{"iss":"supabase","role":"anon"}"#);
    assert_eq!(check_key(&anon).unwrap(), anon);
    let service = jwt(r#"{"iss":"supabase","role":"service_role"}"#);
    // O escape do JSON não esconde a role.
    let escaped = jwt(r#"{"role":"\u0073ervice_role"}"#);
    for secret in ["sb_secret_abcdef123456", &service, &escaped] {
        let e = check_key(secret).unwrap_err();
        assert!(e.contains("SECRETA") && !e.contains(secret), "{e}");
    }
    for bad in ["", "abc", "sb_publishable_", "sb_publishable_a b", "sb_publishable_a\nx", "a.b.c", &jwt(r#"{"role":"authenticated"}"#), &jwt("{}")] {
        assert!(check_key(bad).is_err(), "{bad}");
    }
}

#[test]
fn nenhuma_migracao_ficou_de_fora_e_a_versao_acompanha() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files: Vec<String> = std::fs::read_dir(root.join("supabase/migrations"))
        .unwrap()
        .map(|f| f.unwrap().file_name().to_string_lossy().trim_end_matches(".sql").to_string())
        .collect();
    files.sort();
    let known: Vec<&str> = MIGRATIONS.iter().map(|m| m.0).collect();
    assert_eq!(files, known, "inclua a migração nova em MIGRATIONS");
    let last = MIGRATIONS.last().unwrap().1;
    assert!(last.contains("function public.sheepdesk_schema_version()") && last.contains(&format!("select {SCHEMA};")), "a última migração precisa registrar a versão {SCHEMA}");
    let web = std::fs::read_to_string(root.join("web/app.js")).unwrap();
    assert!(web.contains(&format!("const SCHEMA = {SCHEMA};")), "a PWA espera outra versão do banco");
}

#[test]
fn o_sql_leva_todas_as_migracoes_ou_so_o_que_falta() {
    let full = schema_sql(0);
    for (i, (name, text)) in MIGRATIONS.iter().enumerate() {
        assert!(full.contains(text.trim_end()) && full.contains(name), "{name}");
        assert!(!text.contains("$migracao_") && !text.contains("$sheepdesk$"), "{name}: a marca das aspas não pode aparecer no texto");
        assert_eq!(full.matches(&format!("$migracao_{}$", i + 1)).count(), 2);
    }
    let update = schema_sql(UNVERSIONED);
    assert!(update.contains("sheepdesk_schema_version") && update.contains("create table public.daily_digests"), "{update}");
    assert_eq!(update.matches("create table").count(), 1, "só o que veio depois: {update}");
    assert!(update.contains("if v < 10 then\n    raise exception"));
}

#[test]
fn nao_ha_projeto_padrao_no_codigo() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for dir in ["src", "src-tauri/src", "web"] {
        for file in std::fs::read_dir(root.join(dir)).unwrap().map(|f| f.unwrap().path()) {
            let Ok(text) = std::fs::read_to_string(&file) else { continue };
            for (at, _) in text.match_indices(".supabase.co") {
                let start = text[..at].rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).map_or(0, |i| i + 1);
                // O identificador de um projeto de verdade tem 20 letras.
                assert!(text[start..at].len() < 20, "{}: projeto fixo {}", file.display(), &text[start..at]);
            }
        }
    }
}

#[test]
fn token_guardado_so_vale_para_o_endereco_dele() {
    assert_eq!(token_of("https://a.supabase.co abc", "https://a.supabase.co"), Some("abc"));
    assert_eq!(token_of("https://a.supabase.co abc", "https://b.supabase.co"), None);
    assert_eq!(token_of("https://a.supabase.co ", "https://a.supabase.co"), None);
    assert_eq!(token_of("token-antigo-sem-endereco", "https://a.supabase.co"), None);
}

/// Supabase falso: `reply` recebe a linha do pedido e devolve (código, corpo). Anota tudo o que chega.
pub(in crate::remote) fn fake(reply: impl Fn(&str) -> (u16, String) + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<String>>> = Default::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut all, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                all += &line;
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let (code, text) = reply(all.lines().next().unwrap_or(""));
            log.lock().unwrap().push(format!("{all}{}", String::from_utf8_lossy(&body)));
            let _ = write!(stream, "HTTP/1.1 {code} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len());
        }
    });
    (base, seen)
}

/// Um projeto que aceita o login e cadastra o computador `id`.
fn project(id: &'static str, known: bool) -> (String, Arc<Mutex<Vec<String>>>) {
    fake(move |line| {
        if line.contains("/auth/v1/token") {
            (200, r#"{"access_token":"ACESSO-NOVO","refresh_token":"RENOVA-NOVO","expires_in":3600}"#.into())
        } else if line.contains("sheepdesk_schema_version") {
            (200, SCHEMA.to_string())
        } else if line.starts_with("PATCH /rest/v1/machines") {
            (200, if known { json!([{ "id": id }]).to_string() } else { "[]".into() })
        } else if line.starts_with("POST /rest/v1/machines") {
            (201, json!([{ "id": id }]).to_string())
        } else {
            (200, "[]".into())
        }
    })
}

#[derive(Clone)]
pub(in crate::remote) struct NoHost;
impl ai::AiHost for NoHost {
    fn repo(&self, _: i64) -> Result<crate::git::Repo, String> {
        Err("sem projeto".into())
    }
    fn name(&self, _: i64) -> String {
        "Loja".into()
    }
    fn open_pr(&self, _: i64, _: &str, _: &str, _: &str, _: &str) -> Result<String, String> {
        Err("não".into())
    }
}

/// Um app que lê `config` do disco, com cofre próprio do teste.
pub(in crate::remote) fn app(name: &str, config: Value) -> Remote {
    let dir = std::env::temp_dir().join(format!("sheepdesk-server-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("remote.json"), config.to_string()).unwrap();
    let secrets = crate::secrets::Secrets::new("dev.sheepdesk.test-arquivo".into(), dir.clone());
    Remote::new(&dir, secrets)
}

fn legacy() -> Value {
    json!({ "enabled": true, "email": "eu@exemplo.com", "machine_id": MACHINE, "machine_name": "PC", "projects": { "7": "p1" }, "logs": [7], "full": true, "full_until": 0, "push": true })
}

#[test]
fn sem_projeto_nada_vai_a_rede_e_o_acesso_fica_desligado() {
    let remote = app("vazio", json!({}));
    assert!(!remote.enabled());
    assert_eq!(remote.rest("GET", "machines", Value::Null).unwrap_err(), NOT_CONFIGURED);
    assert_eq!(remote.sign_in(&NoHost, "a@b.c", "x", "PC").unwrap_err(), NOT_CONFIGURED);
    let status = status_of(&remote);
    assert!(!status.signed_in && !status.relogin && status.server_url.is_empty());

    // De antes da configuração: ligado no arquivo, mas desligado aqui, com as liberações guardadas.
    let old = app("antigo", legacy());
    assert!(!old.enabled());
    let status = status_of(&old);
    assert!(status.relogin && !status.signed_in && !status.full && status.projects == [7]);
    assert_eq!(old.rest("GET", "machines", Value::Null).unwrap_err(), NOT_CONFIGURED);

    // Arquivo editado à mão com chave secreta ou http: ignorado.
    for server in [json!({ "url": "https://abc.supabase.co", "key": "sb_secret_abcdef" }), json!({ "url": "http://abc.supabase.co", "key": PUBLIC })] {
        let remote = app("ruim", json!({ "enabled": true, "machine_id": MACHINE, "server": server }));
        assert!(!remote.enabled() && remote.config().server.is_none());
    }
}

#[test]
fn quem_ja_usava_entra_de_novo_e_mantem_as_liberacoes_so_no_mesmo_projeto() {
    for known in [true, false] {
        let (base, seen) = project(if known { MACHINE } else { "99999999-2222-3333-4444-555555555555" }, known);
        let remote = app(if known { "mesmo" } else { "outro" }, legacy());
        remote.secrets.set(TOKEN, "TOKEN-ANTIGO").unwrap();
        remote.set_server(&NoHost, Some(Server::parse(&base, PUBLIC).unwrap()), String::new()).unwrap();
        assert!(seen.lock().unwrap().is_empty(), "guardar o projeto não vai à rede");
        assert!(remote.rest("GET", "machines", Value::Null).unwrap_err().contains("Entre na sua conta"));
        assert!(status_of(&remote).relogin);

        remote.sign_in(&NoHost, "eu@exemplo.com", "senha", "PC novo").unwrap();
        let config = remote.config();
        assert!(!config.relogin && !config.enabled && !config.full);
        assert_eq!(config.projects.contains_key(&7), known);
        assert_eq!(config.logs.contains(&7), known);
        assert_eq!(config.machine_id == MACHINE, known);
        assert_eq!(config.server.unwrap().url, base);
        let all = seen.lock().unwrap().join("\n");
        assert!(!all.contains("TOKEN-ANTIGO"), "o token de antes não vai para o endereço digitado: {all}");
        remote.secrets.delete(TOKEN).unwrap();
    }
}

#[test]
fn trocar_de_projeto_desconecta_e_nao_mistura_tokens() {
    let (first, seen_first) = project(MACHINE, true);
    let (second, seen_second) = project("99999999-2222-3333-4444-555555555555", false);
    let remote = app("troca", json!({}));
    remote.set_server(&NoHost, Some(Server::parse(&first, PUBLIC).unwrap()), String::new()).unwrap();
    remote.sign_in(&NoHost, "eu@exemplo.com", "senha", "PC").unwrap();
    remote.update(|c| {
        c.enabled = true;
        c.projects.insert(7, "p1".into());
    }).unwrap();
    std::fs::write(remote.push_seen_path(), "{}").unwrap();
    // Um trabalho que começou no primeiro projeto e ainda está rodando.
    let worker = remote.pinned();
    let generation = remote.stop_generation();
    assert!(worker.enabled());

    // Só a chave mudou: é o mesmo projeto, a conta continua.
    remote.set_server(&NoHost, Some(Server::parse(&first, "sb_publishable_outra").unwrap()), String::new()).unwrap();
    assert!(status_of(&remote).signed_in && remote.enabled() && worker.enabled());

    remote.set_server(&NoHost, Some(Server::parse(&second, PUBLIC).unwrap()), String::new()).unwrap();
    let status = status_of(&remote);
    assert!(!status.signed_in && !status.enabled && !status.relogin && status.projects.is_empty());
    assert!(remote.stopped_since(generation), "a IA em andamento é interrompida");
    assert!(!remote.push_seen_path().exists());
    assert!(remote.secrets.get(TOKEN).is_none());
    assert!(seen_first.lock().unwrap().iter().any(|r| r.starts_with(&format!("DELETE /rest/v1/machines?id=eq.{MACHINE}"))));
    assert!(seen_second.lock().unwrap().is_empty());

    // Mesmo com a conta nova conectada e ligada, o trabalho antigo não fala com o projeto novo.
    remote.sign_in(&NoHost, "eu@exemplo.com", "senha", "PC").unwrap();
    remote.update(|c| c.enabled = true).unwrap();
    assert!(remote.enabled() && !worker.enabled());
    let before = seen_second.lock().unwrap().len();
    assert_eq!(worker.rest("PATCH", "commands?id=eq.c1", json!({ "result": "logs do projeto antigo" })).unwrap_err(), CHANGED);
    assert!(worker.update(|c| c.full = true).is_err());
    worker.finish("c1", "done", None);
    assert_eq!(seen_second.lock().unwrap().len(), before);
    assert!(seen_first.lock().unwrap().iter().all(|r| !r.contains(&second)));

    // Tirar a configuração volta ao estado inicial.
    remote.set_server(&NoHost, None, String::new()).unwrap();
    assert!(remote.config().server.is_none() && remote.config().machine_id.is_empty() && remote.secrets.get(TOKEN).is_none());
}

#[test]
fn banco_sem_as_tabelas_explica_e_banco_antigo_so_avisa() {
    let state = Arc::new(Mutex::new("vazio"));
    let now = state.clone();
    let (base, _) = fake(move |line| {
        let now = *now.lock().unwrap();
        if line.contains("/auth/v1/token") {
            (200, r#"{"access_token":"a","refresh_token":"r","expires_in":3600}"#.into())
        } else if line.contains("sheepdesk_schema_version") {
            match now {
                "novo" => (200, (SCHEMA + 1).to_string()),
                _ => (404, r#"{"code":"PGRST202","message":"Could not find the function"}"#.into()),
            }
        } else if now == "vazio" {
            (404, r#"{"code":"PGRST205","message":"Could not find the table"}"#.into())
        } else {
            (200, json!([{ "id": MACHINE }]).to_string())
        }
    });
    let remote = app("versao", json!({ "server": { "url": base, "key": PUBLIC } }));
    assert_eq!(remote.sign_in(&NoHost, "a@b.c", "x", "PC").unwrap_err(), NOT_INSTALLED);
    assert!(remote.secrets.get(TOKEN).is_none(), "login que não terminou não deixa sessão");
    *state.lock().unwrap() = "antigo";
    remote.sign_in(&NoHost, "a@b.c", "x", "PC").unwrap();
    assert_eq!(remote.schema.lock().unwrap().0, Schema::Outdated(10));
    assert!(remote.schema_beat().is_ok(), "banco antigo continua funcionando");
    *state.lock().unwrap() = "novo";
    assert_eq!(remote.read_schema().unwrap(), Schema::Newer(SCHEMA + 1));
    remote.disconnect(&NoHost).unwrap();
}

#[test]
fn testar_conexao_diz_o_que_encontrou() {
    let answer = |settings: (u16, &'static str), machines: (u16, &'static str)| {
        let (base, seen) = fake(move |line| {
            let (code, text) = if line.contains("/auth/v1/settings") { settings } else { machines };
            (code, text.to_string())
        });
        let found = check(&Server { url: base, key: PUBLIC.into() });
        assert!(seen.lock().unwrap().iter().all(|r| r.contains(PUBLIC)));
        found
    };
    let open = answer((200, r#"{"external":{"email":true},"disable_signup":false}"#), (404, r#"{"code":"PGRST205"}"#)).unwrap();
    assert_eq!(open, Check { signups: true, email_login: true, schema: Schema::Missing });
    let closed = answer((200, r#"{"external":{"email":true},"disable_signup":true}"#), (401, r#"{"code":"42501"}"#)).unwrap();
    assert_eq!(closed, Check { signups: false, email_login: true, schema: Schema::Installed });
    assert!(answer((401, r#"{"message":"Invalid API key"}"#), (401, "")).unwrap_err().contains("recusou a chave"));
    assert!(answer((200, "<html>"), (200, "")).unwrap_err().contains("não parece um projeto Supabase"));
}

/// Grava o SQL que o app copia, para testar num banco de verdade:
/// SHEEPDESK_SQL_DIR=/tmp/x cargo test grava_o_sql -- --ignored
#[test]
#[ignore]
fn grava_o_sql() {
    let dir = std::path::PathBuf::from(std::env::var("SHEEPDESK_SQL_DIR").unwrap());
    std::fs::write(dir.join("instalacao.sql"), schema_sql(0)).unwrap();
    std::fs::write(dir.join("atualizacao.sql"), schema_sql(UNVERSIONED)).unwrap();
    std::fs::write(dir.join("atualizacao-anterior.sql"), schema_sql(SCHEMA - 1)).unwrap();
}

/// Inventário da exigência das duas etapas: tabela, função ou visão nova sem a regra quebra aqui.
#[test]
fn tudo_no_banco_exige_a_segunda_etapa() {
    // Sem os comentários, que citam os mesmos comandos.
    let sql: String = MIGRATIONS.iter().flat_map(|m| m.1.lines()).map(|l| l.split("--").next().unwrap()).collect::<Vec<_>>().join("\n").to_lowercase();
    let name = |rest: &str| rest.trim_start().trim_start_matches("public.").split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap().to_string();
    let tables: BTreeSet<String> = sql.split("create table").skip(1).map(name).collect();
    assert_eq!(tables.len(), 11, "tabela nova: inclua a política <tabela>_mfa e suba este número: {tables:?}");
    for t in &tables {
        assert!(sql.contains(&format!("alter table public.{t} enable row level security;")), "{t} sem RLS");
        let rule = format!("create policy {t}_mfa on public.{t} as restrictive for all to authenticated\n  using ((select public.sheepdesk_mfa_ok())) with check ((select public.sheepdesk_mfa_ok()));");
        assert!(sql.contains(&rule), "{t} não exige a segunda etapa (falta a política {t}_mfa)");
    }
    // Função comum passa pelas políticas; `security definer` as ignora, então só a própria regra pode ser.
    for (at, _) in sql.match_indices("function public.").filter(|(at, _)| sql[..*at].ends_with("create ") || sql[..*at].ends_with("or replace ")) {
        let text = &sql[at + "function ".len()..];
        let header = &text[..text.find(" as $$").unwrap()];
        let f = name(header);
        assert_eq!(header.contains("security definer"), f == "sheepdesk_mfa_ok", "{f} ignora as políticas: use security invoker");
        assert!(header.contains("security invoker") || header.contains("returns trigger") || f == "sheepdesk_mfa_ok", "{f}: diga security invoker");
        assert!(header.contains("set search_path = ''"), "{f} sem search_path fixo");
    }
    // Nada disso existe hoje; se passar a existir, precisa da mesma regra (visão ignora o RLS por padrão).
    for new in ["create view", "create or replace view", "materialized view", "storage.", "supabase_realtime", "disable row level security", "drop policy", "alter policy", "alter function", "to anon"] {
        assert!(!sql.contains(new), "\"{new}\": confira a segunda etapa e atualize este teste");
    }
}

/// O caminho inteiro contra um Supabase local (Auth + PostgREST), já com o SQL instalado:
/// SHEEPDESK_TEST_URL, _KEY, _EMAIL e _PASSWORD.
#[test]
#[ignore]
fn contra_um_supabase_local() {
    let var = |n: &str| std::env::var(format!("SHEEPDESK_TEST_{n}")).unwrap();
    let server = Server::parse(&var("URL"), &var("KEY")).unwrap();
    assert!(server.url.starts_with("http://127.0.0.1:"), "só contra um projeto local");
    println!("sem login: {:?}", check(&server).unwrap());
    let remote = app("real", json!({}));
    remote.set_server(&NoHost, Some(server), String::new()).unwrap();
    remote.sign_in(&NoHost, &var("EMAIL"), &var("PASSWORD"), "PC de teste").unwrap();
    println!("esquema: {:?}", remote.schema.lock().unwrap().0);
    let machine = remote.config().machine_id;
    assert_eq!(remote.rest("POST", "rpc/heartbeat", json!({ "p_machine": machine })).unwrap(), true);
    let rows = remote.rest("POST", "remote_projects", json!({ "machine_id": machine, "name": "Loja" })).unwrap();
    remote.update(|c| {
        c.enabled = true;
        c.push = true;
        c.projects.insert(7, rows[0]["id"].as_str().unwrap().into());
    }).unwrap();
    remote.push_publish().unwrap();
    for claim in ["claim_command", "claim_ai_task", "claim_ai_session", "claim_pr_request"] {
        assert_eq!(remote.rest("POST", &format!("rpc/{claim}"), json!({ "p_machine": machine })).unwrap(), json!([]), "{claim}");
    }
    // Como quem já usava o app antes de o projeto ser configurável: entra de novo e mantém tudo.
    let mut old = serde_json::to_value(remote.config()).unwrap();
    let kept = old.as_object_mut().unwrap().remove("server").unwrap();
    let again = app("real-antigo", old);
    again.set_server(&NoHost, serde_json::from_value(kept).ok(), String::new()).unwrap();
    again.sign_in(&NoHost, &var("EMAIL"), &var("PASSWORD"), "PC renomeado").unwrap();
    assert_eq!(again.config().machine_id, machine);
    assert_eq!(again.config().projects.len(), 1);
    if std::env::var("SHEEPDESK_TEST_KEEP").is_err() {
        again.disconnect(&NoHost).unwrap();
        assert_eq!(remote.rest("GET", "machines?select=id", Value::Null).unwrap(), json!([]));
    }
}
