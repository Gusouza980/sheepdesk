use super::*;
use crate::remote::server::tests::fake;
use std::collections::BTreeSet;

const PUBLIC: &str = "sb_publishable_abcDEF123_-x";
const USER: &str = "11111111-2222-3333-4444-555555555555";
const ORG: &str = "aaaaaaaa-2222-3333-4444-555555555555";
const FACTOR: &str = "ffffffff-2222-3333-4444-555555555555";

fn app_in(name: &str) -> (Org, PathBuf) {
    let dir = std::env::temp_dir().join(format!("sheepdesk-org-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    (reopen(&dir), dir)
}

fn reopen(dir: &Path) -> Org {
    Org::new(dir, crate::secrets::Secrets::new("dev.sheepdesk.test-arquivo".into(), dir.to_path_buf()))
}

fn session(aal: &str, factor: bool) -> String {
    let token = format!("x.{}.x", crate::webpush::b64url(json!({ "aal": aal }).to_string().as_bytes()));
    let factors = if factor { json!([{ "id": FACTOR, "factor_type": "totp", "status": "verified" }]) } else { Value::Null };
    json!({ "access_token": token, "refresh_token": "RENOVA", "expires_in": 3600, "user": { "id": USER, "factors": factors } }).to_string()
}

const SETTINGS: &str = r#"{"external":{"email":true,"anonymous_users":false},"disable_signup":false,"mailer_autoconfirm":true}"#;

/// Um projeto em dia, onde a conta é administradora de uma organização.
fn answer(line: &str) -> (u16, String) {
    (
        200,
        if line.contains("/auth/v1/settings") {
            SETTINGS.into()
        } else if line.contains("/auth/v1/token") || line.contains("/auth/v1/signup") {
            session("aal1", false)
        } else if line.contains("sheepdesk_org_schema") {
            json!({ "version": server::SCHEMA, "min_app": 1 }).to_string()
        } else if line.contains("sheepdesk_org_me ") {
            json!({ "state": "weak", "user_id": USER, "orgs": [{ "id": ORG, "name": "Equipe", "role": "admin", "mfa_required": false }] }).to_string()
        } else if line.contains("sheepdesk_org_snapshot") {
            json!({ "organization": { "id": ORG, "name": "Equipe" }, "members": [] }).to_string()
        } else if line.contains("sheepdesk_org_accept_invite") {
            json!(ORG).to_string()
        } else {
            "{}".into()
        },
    )
}

fn parse(base: &str) -> Server {
    Server::parse(base, PUBLIC).unwrap()
}

#[test]
fn sem_organizacao_nada_vai_a_rede() {
    let (org, dir) = app_in("vazio");
    assert_eq!(org.refresh().unwrap_err(), NOT_CONFIGURED);
    assert_eq!(org.sign_in("a@b.c", "x").unwrap_err(), NOT_CONFIGURED);
    let s = org.status();
    assert!(!s.signed_in && s.server_url.is_empty() && s.view.is_none());
    assert!(!dir.join("org.json").exists());

    // Só o endereço guardado também não chama ninguém.
    let (base, seen) = fake(|line| answer(line));
    org.set_server(Some(parse(&base))).unwrap();
    assert!(!reopen(&dir).status().signed_in);
    assert_eq!(org.rpc("sheepdesk_org_me", json!({})).unwrap_err().text(), SIGNED_OUT);
    assert!(seen.lock().unwrap().is_empty());

    // Arquivo editado à mão com chave secreta: ignorado.
    std::fs::write(dir.join("org.json"), json!({ "server": { "url": "https://abc.supabase.co", "key": "sb_secret_abc" }, "user_id": USER }).to_string()).unwrap();
    assert!(reopen(&dir).config().server.is_none());
}

#[test]
fn o_mesmo_projeto_do_acesso_pessoal_e_reconhecido_por_endereco_ou_chave() {
    let a = Server::parse("https://abc.supabase.co", PUBLIC).unwrap();
    assert!(a.same_project(&Server::parse("https://abc.supabase.co", "sb_publishable_outra").unwrap()));
    assert!(a.same_project(&Server::parse("https://api.minha.com", PUBLIC).unwrap()), "domínio próprio do mesmo projeto");
    assert!(!a.same_project(&Server::parse("https://xyz.supabase.co", "sb_publishable_outra").unwrap()));
    let (org, _) = app_in("mesmo");
    assert!(!org.uses(&a));
    org.set_server(Some(a.clone())).unwrap();
    assert!(org.uses(&a));
}

#[test]
fn convidado_cria_a_conta_entra_e_o_codigo_so_vai_onde_deve() {
    let (base, seen) = fake(|line| answer(line));
    let (org, dir) = app_in("convite");
    let code = "AB".repeat(16);
    let invite = Invite { server: parse(&base), email: "bia@x.com".into(), code: code.clone() };
    assert!(org.join(&invite, "  ", "SENHA").unwrap_err().contains("1 a 80"));
    org.join(&invite, " Bia ", "SENHA").unwrap();
    let s = org.status();
    assert!(s.signed_in && s.view.is_some() && s.org == ORG && s.mfa == Mfa::Off);
    let all = seen.lock().unwrap().clone();
    let with_code: Vec<&String> = all.iter().filter(|r| r.contains(&code)).collect();
    assert_eq!(with_code.len(), 2, "cadastro e entrada");
    assert!(with_code[0].starts_with("POST /auth/v1/signup") && with_code[1].contains("sheepdesk_org_accept_invite") && with_code[1].contains(r#""p_name":"Bia""#));
    for file in ["org.json", "org-cache.json"] {
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        assert!(!text.contains(&code) && !text.contains("SENHA") && !text.contains("RENOVA"), "{file}: {text}");
    }
    assert!(org.join(&invite, "Bia", "x").unwrap_err().contains("já está conectado"));

    // Reaberto, mostra o que tinha; ao sair, não sobra nada.
    assert!(reopen(&dir).status().view.is_some());
    org.sign_out().unwrap();
    let s = org.status();
    assert!(!s.signed_in && s.view.is_none() && s.email.is_empty() && s.server_url == base);
    assert!(!dir.join("org-cache.json").exists() && org.secrets.get(TOKEN).is_none());
}

#[test]
fn com_o_cadastro_fechado_nao_cria_conta_presa_e_explica() {
    let settings = r#"{"external":{"email":true},"disable_signup":false,"mailer_autoconfirm":false}"#;
    let (base, seen) = fake(move |line| {
        if line.contains("/settings") {
            (200, settings.into())
        } else if line.contains("/token") {
            (400, r#"{"error_code":"invalid_credentials","msg":"Invalid login credentials"}"#.into())
        } else {
            answer(line)
        }
    });
    let (org, _) = app_in("fechado");
    let invite = Invite { server: parse(&base), email: "bia@x.com".into(), code: "AB".repeat(16) };
    assert!(org.join(&invite, "Bia", "SENHA").unwrap_err().contains("confirmação por e-mail"));
    assert!(!seen.lock().unwrap().iter().any(|r| r.contains("/signup")));
    assert!(org.status().server_url.is_empty(), "um convite que não funcionou não troca a configuração");
}

#[test]
fn sem_internet_mostra_o_ultimo_estado_e_removido_perde_tudo() {
    let mode = Arc::new(Mutex::new("ok"));
    let now = mode.clone();
    let (base, _) = fake(move |line| match *now.lock().unwrap() {
        "fora" => (503, "<html>".into()),
        "removido" if line.contains("sheepdesk_org_me ") => (200, json!({ "state": "weak", "orgs": [] }).to_string()),
        "encerrada" if line.contains("/token") => (400, r#"{"error_code":"refresh_token_not_found","msg":"x"}"#.into()),
        _ => answer(line),
    });
    let (org, dir) = app_in("offline");
    org.set_server(Some(parse(&base))).unwrap();
    org.sign_in("ana@x.com", "SENHA").unwrap();
    let read_at = org.status().read_at;
    assert!(read_at > 0);

    *mode.lock().unwrap() = "fora";
    let again = reopen(&dir);
    again.refresh().unwrap();
    let s = again.status();
    assert!(s.signed_in && s.view.is_some() && s.offline.is_some() && s.read_at == read_at);
    assert!(again.change("sheepdesk_org_leave", json!({})).is_err(), "mudança sem internet falha, não finge");

    *mode.lock().unwrap() = "removido";
    again.refresh().unwrap();
    let s = again.status();
    assert!(s.signed_in && s.view.is_none() && s.orgs.is_empty() && s.org.is_empty() && s.offline.is_none());
    assert!(!std::fs::read_to_string(dir.join("org-cache.json")).unwrap().contains("Equipe"));

    *mode.lock().unwrap() = "encerrada";
    again.session.lock().unwrap().valid_until = None;
    assert_eq!(again.refresh().unwrap_err(), ENDED);
    let s = again.status();
    assert!(!s.signed_in && s.relogin == Some(Lost::Ended) && s.view.is_none() && s.email == "ana@x.com");
}

#[test]
fn com_segunda_etapa_o_convite_espera_o_codigo() {
    let (base, seen) = fake(|line| {
        if line.contains("/signup") {
            (422, r#"{"error_code":"user_already_exists","msg":"User already registered"}"#.into())
        } else if line.contains("/token") {
            (200, session("aal1", true))
        } else if line.contains("/challenge") {
            (200, json!({ "id": USER }).to_string())
        } else if line.contains("/verify") {
            (200, session("aal2", true))
        } else {
            answer(line)
        }
    });
    let (org, _) = app_in("codigo");
    org.join(&Invite { server: parse(&base), email: "ana@x.com".into(), code: "AB".repeat(16) }, "Ana", "SENHA").unwrap();
    let s = org.status();
    assert!(s.needs_code && !s.signed_in && org.secrets.get(TOKEN).is_none());
    assert!(!seen.lock().unwrap().iter().any(|r| r.contains("accept_invite")));
    assert!(org.sign_in_code("12").unwrap_err().contains("6 números"));
    org.sign_in_code("123456").unwrap();
    assert!(org.status().signed_in && !org.status().needs_code);
    assert!(seen.lock().unwrap().iter().any(|r| r.contains("accept_invite")));
}

#[test]
fn banco_e_app_de_versoes_diferentes() {
    for (body, state, blocks) in [
        (json!({ "version": server::SCHEMA, "min_app": 1 }), server::Schema::Current, false),
        (json!({ "version": server::SCHEMA + 3, "min_app": 1, "novidade": true }), server::Schema::Newer(server::SCHEMA + 3), false),
        (json!({ "version": server::SCHEMA + 3, "min_app": server::SCHEMA + 1 }), server::Schema::AppTooOld(server::SCHEMA + 3), true),
        (json!({ "version": 0, "min_app": 0 }), server::Schema::Outdated(0), false),
    ] {
        let text = body.to_string();
        let (base, _) = fake(move |line| if line.contains("org_schema") { (200, text.clone()) } else { answer(line) });
        let (org, _) = app_in("versao");
        org.set_server(Some(parse(&base))).unwrap();
        assert_eq!(org.sign_in("a@b.c", "x").is_err(), blocks, "{state:?}");
        assert_eq!(org.status().schema, state);
    }
    let (base, _) = fake(|line| if line.contains("org_schema") { (404, r#"{"code":"PGRST202","message":"x"}"#.into()) } else { answer(line) });
    assert_eq!(server::schema(&parse(&base)).unwrap(), server::Schema::Missing);
}

#[test]
fn a_conferencia_reconhece_o_gancho() {
    let saving = r#"{"error_code":"unexpected_failure","msg":"Database error saving new user"}"#;
    let running = r#"{"error_code":"unexpected_failure","msg":"Error running hook: before-user-created"}"#;
    let ours = r#"{"code":403,"msg":"sheepdesk_org:invite_invalid"}"#;
    for (first, second, hook) in [(saving, saving, server::Hook::Off), (running, ours, server::Hook::On), (running, saving, server::Hook::Other), (running, running, server::Hook::Other), (r#"{"error_code":"captcha_failed","msg":"captcha"}"#, saving, server::Hook::Unknown)] {
        let count = Arc::new(Mutex::new(0));
        let (base, seen) = fake(move |line| {
            if !line.contains("/signup") {
                return answer(line);
            }
            let mut n = count.lock().unwrap();
            *n += 1;
            (500, if *n == 1 { first } else { second }.into())
        });
        let found = server::check(&parse(&base)).unwrap();
        assert_eq!(found.hook, Some(hook));
        assert!(found.signups && !found.confirm_email && found.schema == server::Schema::Current);
        // Os dois pedidos têm o que impede a gravação.
        let probes: Vec<String> = seen.lock().unwrap().iter().filter(|r| r.contains("/signup")).cloned().collect();
        assert!(probes[0].contains(r"\u0000"));
        assert!(probes.get(1).is_none_or(|p| p.to_lowercase().contains(&format!("x-jwt-aud: {}", "x".repeat(300)))));
    }
}

// O SQL -----------------------------------------------------------------------------------------

/// Sem os comentários, que citam os mesmos comandos.
fn sql() -> String {
    server::MIGRATIONS.iter().flat_map(|m| m.1.lines()).map(|l| l.split("--").next().unwrap()).collect::<Vec<_>>().join("\n")
}

#[test]
fn nenhuma_migracao_da_organizacao_ficou_de_fora_nem_foi_para_o_sql_pessoal() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files: Vec<String> = std::fs::read_dir(root.join("supabase-org/migrations")).unwrap().map(|f| f.unwrap().file_name().to_string_lossy().trim_end_matches(".sql").to_string()).collect();
    files.sort();
    assert_eq!(files, server::MIGRATIONS.iter().map(|m| m.0).collect::<Vec<_>>(), "inclua a migração nova em MIGRATIONS");
    let last = server::MIGRATIONS.last().unwrap().1;
    assert!(last.contains("function public.sheepdesk_org_schema()") && last.contains(&format!("\"version\": {}", server::SCHEMA)), "a última migração registra a versão");

    let full = server::schema_sql();
    for (i, (name, text)) in server::MIGRATIONS.iter().enumerate() {
        assert!(full.contains(text.trim_end()) && full.contains(name));
        assert_eq!(full.matches(&format!("$migration_{}$", i + 1)).count(), 2);
        assert!(!text.contains("$sheepdesk$") && !text.contains("$q$"));
    }
    let personal = crate::remote::remote_schema_sql(None);
    assert!(!personal.contains("organizations") && !personal.contains("sheepdesk_org"));
    assert!(!full.contains("create table public.machines"));
}

/// Tabela ou função nova que esqueça uma proteção quebra aqui.
#[test]
fn tudo_no_banco_da_organizacao_tem_as_protecoes() {
    let sql = sql();
    let name = |rest: &str| rest.trim_start().split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.')).next().unwrap().to_string();
    let tables: BTreeSet<String> = sql.split("create table ").skip(1).map(name).collect();
    assert_eq!(tables.len(), 36, "tabela nova: suba este número e inclua-a no teste de isolamento: {tables:?}");
    let revoke: String = sql.split("revoke all on public.").skip(1).map(|p| p.split(';').next().unwrap()).collect();
    for t in &tables {
        assert!(t.starts_with("public."), "{t}");
        assert!(sql.contains(&format!("alter table {t} enable row level security;")), "{t} sem RLS");
        assert!(sql.contains(&format!("on {t} for select to authenticated")), "{t} sem política de leitura");
        assert!(revoke.contains(t.trim_start_matches("public.")), "{t}: tire as permissões padrão do Supabase");
    }
    // Gravar é só pelas funções.
    for never in ["for insert", "for update to", "for delete", "for all", "grant insert", "grant update", "grant delete", "grant all", "create view", "disable row level"] {
        assert!(!sql.contains(never), "{never}");
    }
    assert!(!sql.contains("to anon") || sql.matches("to anon").count() == 1, "sem login, só a versão");

    let mut functions = BTreeSet::new();
    for text in sql.replace("create or replace function ", "create function ").split("create function ").skip(1) {
        let f = name(text);
        let header = &text[..text.find(" as $$").unwrap()];
        assert!(header.contains("set search_path = ''"), "{f} sem search_path fixo");
        functions.insert(f);
    }
    let public: Vec<&String> = functions.iter().filter(|f| f.starts_with("public.")).collect();
    assert_eq!(public.len(), 73, "função nova: suba este número e confira as permissões: {public:?}");
    let revoked: String = sql.split("revoke execute on function\n").skip(1).map(|p| p.split(';').next().unwrap()).collect();
    for f in &public {
        assert!(revoked.contains(&format!("{f}(")), "{f} fica executável por todos");
    }
    assert!(sql.contains("revoke execute on all functions in schema sheepdesk_org from public, anon, authenticated, service_role;"));
    // Quem muda alguma coisa confere o papel antes.
    for text in sql.replace("create or replace function ", "create function ").split("create function public.").skip(1) {
        let f = name(text);
        let body = &text[..text.find("end $$;").or_else(|| text.find("\n$$;")).unwrap()];
        let free = ["sheepdesk_org_before_user_created", "sheepdesk_org_accept_invite", "sheepdesk_org_me", "sheepdesk_org_snapshot", "sheepdesk_org_schema", "sheepdesk_org_review_state", "sheepdesk_org_skills_state", "sheepdesk_org_skill_files", "sheepdesk_org_work_state", "sheepdesk_org_handoff", "sheepdesk_org_dailies", "sheepdesk_org_delivery_state", "sheepdesk_org_incident", "sheepdesk_org_solutions", "sheepdesk_org_config_state", "sheepdesk_org_config"];
        // Todas conferem o papel lá dentro; as três últimas também o projeto.
        let checks = ["require_role(p_org", "require_project(p_org", "require_standards(p_org", "require_config(p_org"];
        assert!(checks.iter().any(|c| body.contains(&format!("sheepdesk_org.{c}"))) || free.contains(&f.as_str()), "{f} não confere o papel");
    }
}

#[test]
fn todo_erro_do_banco_tem_traducao() {
    let sql = sql();
    let mut codes = BTreeSet::new();
    for part in sql.split("sheepdesk_org:").skip(1) {
        codes.insert(part.split('\'').next().unwrap().to_string());
    }
    assert!(codes.len() > 12);
    for code in &codes {
        for lang in [crate::i18n::Lang::Pt, crate::i18n::Lang::En] {
            let text = crate::i18n::with(lang, lang, || server::text_of(&format!("sheepdesk_org:{code}")).unwrap());
            assert!(!text.contains(code.as_str()), "{code} sem tradução: {text}");
        }
    }
    assert!(server::text_of("sheepdesk_org:codigo_novo").unwrap().contains("codigo_novo"), "um código de um banco mais novo ainda aparece");
    assert_eq!(server::text_of("duplicate key"), None);
}

#[test]
fn o_comando_do_primeiro_administrador_nao_leva_o_codigo_nem_aceita_sql() {
    let (org, _) = app_in("fundador");
    let first = org.founder_sql("D'Ávila); drop table x; --", " Ana@X.com ").unwrap();
    assert!(first.contains("bootstrap('D''Ávila); drop table x; --', 'ana@x.com', '"), "{first}");
    let code = org.founder.lock().unwrap().clone().unwrap().1;
    assert!(code.len() == 32 && !first.contains(&code));
    assert_eq!(org.founder_sql("D'Ávila); drop table x; --", "ana@x.com").unwrap(), first, "copiar de novo não invalida o que já foi rodado");
    assert_ne!(org.founder_sql("Outra", "bia@x.com").unwrap(), first);
    for bad in ["", "ana", "@x.com", "ana@", "a b@x.com"] {
        assert!(org.founder_sql("Equipe", bad).is_err(), "{bad}");
    }
    assert!(org.founder_sql(" ", "ana@x.com").is_err());
}

#[cfg(unix)]
#[path = "live_tests.rs"]
mod live;

#[test]
fn a_leitura_dos_avisos_pede_pouco_e_descobre_quem_saiu() {
    let mode = Arc::new(Mutex::new("ok"));
    let now = mode.clone();
    let hand = json!({ "id": "h1", "closed_at": null, "replies": 1 });
    let (base, seen) = fake(move |line| match *now.lock().unwrap() {
        "fora" => (503, String::new()),
        "removido" if line.contains("sheepdesk_org_me ") => (200, json!({ "state": "weak", "orgs": [] }).to_string()),
        "papel" if line.contains("sheepdesk_org_me ") => (200, json!({ "state": "weak", "orgs": [{ "id": ORG, "name": "Equipe", "role": "dev", "mfa_required": false }] }).to_string()),
        _ if line.contains("org_work_state") => (200, json!({ "handoffs": [hand] }).to_string()),
        _ if line.contains("org_handoff_replies?") => (200, json!([{ "handoff_id": "h1", "author_id": "ana", "at": "T1" }]).to_string()),
        _ if line.contains("org_review_claims?") => (200, json!([{ "project_id": "p", "number": 1, "user_id": "ana", "since": "T" }]).to_string()),
        _ => answer(line),
    });
    let (org, dir) = app_in("avisos");
    org.set_server(Some(parse(&base))).unwrap();
    org.sign_in("ana@x.com", "SENHA").unwrap();
    let asked = |from: usize| seen.lock().unwrap()[from..].iter().map(|r| r.lines().next().unwrap_or("").split(' ').take(2).collect::<Vec<_>>().join(" ").split('?').next().unwrap_or("").replace("/rest/v1/", "")).collect::<Vec<_>>();
    let mark = || seen.lock().unwrap().len();

    // Com o resto já lido nesta execução: cinco consultas pequenas.
    let from = mark();
    assert!(!org.read_quietly(false).unwrap());
    assert_eq!(asked(from), ["POST rpc/sheepdesk_org_me", "POST rpc/sheepdesk_org_work_state", "GET org_handoff_replies", "GET org_review_claims", "POST rpc/sheepdesk_org_config_state"]);
    let view = org.status().view.unwrap();
    assert_eq!(view["work"]["talk"]["h1"], json!({ "at": "T1", "authors": ["ana"] }));
    assert_eq!(view["review"]["claims"][0]["number"], 1);
    // O texto da resposta nem é pedido.
    assert!(!seen.lock().unwrap().iter().any(|r| r.contains("org_handoff_replies") && r.lines().next().unwrap().contains("body")));

    // Sem internet, a tela não passa a mostrar erro.
    *mode.lock().unwrap() = "fora";
    assert!(matches!(org.read_quietly(false), Err(Fail::Offline(_))));
    assert!(org.status().offline.is_none() && org.status().view.is_some());

    // Mudou o papel: lê tudo. Removida: não sobra nada, e a organização deixa de estar escolhida.
    *mode.lock().unwrap() = "papel";
    assert!(org.read_quietly(false).unwrap());
    *mode.lock().unwrap() = "removido";
    assert!(org.read_quietly(false).unwrap());
    assert!(org.status().view.is_none() && org.config().org.is_empty());
    // Depois de reabrir o app, a primeira leitura é completa.
    *mode.lock().unwrap() = "ok";
    assert!(reopen(&dir).read_quietly(false).unwrap());
}
