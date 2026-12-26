use super::server::tests::{app, fake, NoHost};
use super::*;

const PUBLIC: &str = "sb_publishable_abcDEF123_-x";
const MACHINE: &str = "11111111-2222-3333-4444-555555555555";
const FACTOR: &str = "aaaaaaaa-2222-3333-4444-555555555555";
const SECRET: &str = "JBSWY3DPEHPK3PXP";

fn token(aal: &str) -> String {
    format!("x.{}.x", crate::webpush::b64url(json!({ "aal": aal }).to_string().as_bytes()))
}

fn session(aal: &str, factor: bool) -> String {
    let factors = if factor { json!([{ "id": FACTOR, "factor_type": "totp", "status": "verified" }]) } else { Value::Null };
    json!({ "access_token": token(aal), "refresh_token": format!("RENOVA-{aal}"), "expires_in": 3600, "user": { "factors": factors } }).to_string()
}

fn saved(base: &str) -> Value {
    json!({ "server": { "url": base, "key": PUBLIC }, "enabled": true, "email": "eu@exemplo.com", "machine_id": MACHINE, "machine_name": "PC", "projects": { "7": "p1" }, "full": true, "full_until": 0 })
}

#[test]
fn login_com_segunda_etapa_espera_o_codigo_e_nao_guarda_a_sessao_da_senha() {
    let (base, seen) = fake(|line| {
        if line.contains("grant_type=password") {
            (200, session("aal1", true))
        } else if line.contains("/challenge") {
            (200, json!({ "id": MACHINE }).to_string())
        } else if line.contains("/verify") {
            (200, session("aal2", true))
        } else if line.contains("sheepdesk_schema_version") {
            (200, server::SCHEMA.to_string())
        } else {
            (200, json!([{ "id": MACHINE }]).to_string())
        }
    });
    let remote = app("codigo", json!({ "server": { "url": base, "key": PUBLIC } }));
    remote.sign_in(&NoHost, "eu@exemplo.com", "SENHA", "PC").unwrap();
    let status = status_of(&remote);
    assert!(status.needs_code && !status.signed_in);
    assert!(remote.secrets.get(TOKEN).is_none(), "a sessão só com senha não vai para o cofre");
    assert_eq!(seen.lock().unwrap().len(), 1, "nada é pedido ao banco antes do código");
    for bad in ["", "12345", "1234567", "abcdef"] {
        assert!(remote.sign_in_code(&NoHost, bad).unwrap_err().contains("6 números"));
    }
    assert_eq!(seen.lock().unwrap().len(), 1);
    remote.sign_in_code(&NoHost, "123 456").unwrap();
    let status = status_of(&remote);
    assert!(status.signed_in && !status.needs_code && status.mfa == Mfa::On);
    assert!(remote.secrets.get(TOKEN).unwrap().ends_with("RENOVA-aal2"));
    assert_eq!(remote.sign_in_code(&NoHost, "123456").unwrap_err(), START_OVER);
    remote.disconnect(&NoHost).unwrap();
}

#[test]
fn recusa_do_banco_para_tudo_e_nao_insiste() {
    let (base, seen) = fake(|line| match line.contains("/auth/v1/token") {
        true => (200, session("aal1", false)),
        false => (403, json!({ "code": REFUSED, "message": "x" }).to_string()),
    });
    let remote = app("recusa", saved(&base));
    remote.secrets.set(TOKEN, &format!("{base} r")).unwrap();
    let worker = remote.pinned();
    let generation = remote.stop_generation();
    assert!(!remote.stop_if_lost(), "sem recusa, nada muda");
    assert!(remote.poll_ai(&NoHost).is_err());
    // Mesmo antes de o laço parar tudo, nenhum pedido novo sai daqui.
    let before = seen.lock().unwrap().len();
    assert_eq!(remote.rest("POST", "rpc/claim_command", json!({})).unwrap_err(), TWO_STEPS);
    assert!(remote.stop_if_lost() && !remote.stop_if_lost());
    let status = status_of(&remote);
    assert!(!status.enabled && !status.full && !status.signed_in && status.relogin);
    assert_eq!((status.relogin_why, status.projects), (Some(Lost::TwoSteps), vec![7]));
    assert!(!worker.enabled() && remote.stopped_since(generation) && remote.secrets.get(TOKEN).is_none());
    assert!(remote.rest("GET", "machines", Value::Null).is_err());
    assert_eq!(seen.lock().unwrap().len(), before);
    // Reabrir o app não volta a tentar.
    let text = std::fs::read_to_string(&remote.path).unwrap();
    let again = app("recusa-2", serde_json::from_str(&text).unwrap());
    assert!(!again.enabled() && status_of(&again).relogin_why == Some(Lost::TwoSteps));
}

#[test]
fn renovacao_recusada_de_vez_para_e_falha_passageira_nao() {
    for (code, body, stops) in [
        (400, r#"{"code":400,"error_code":"refresh_token_not_found","msg":"x"}"#, true),
        (400, r#"{"error":"invalid_grant","error_description":"Invalid Refresh Token"}"#, true),
        (429, r#"{"code":429,"error_code":"over_request_rate_limit","msg":"x"}"#, false),
        (503, "<html>", false),
        (403, "<html>proxy</html>", false),
    ] {
        let (base, _) = fake(move |_| (code, body.into()));
        let remote = app("renova", saved(&base));
        remote.secrets.set(TOKEN, &format!("{base} r")).unwrap();
        assert!(remote.rest("GET", "machines", Value::Null).is_err());
        assert_eq!(remote.stop_if_lost(), stops, "{code} {body}");
        assert_eq!(remote.enabled(), !stops);
        let _ = remote.secrets.delete(TOKEN);
    }
    // Banco antigo, que ainda não exige nada: o app se recusa sozinho.
    let (base, _) = fake(|_| (200, session("aal1", true)));
    let remote = app("renova-aal1", saved(&base));
    remote.secrets.set(TOKEN, &format!("{base} r")).unwrap();
    assert_eq!(remote.rest("GET", "machines", Value::Null).unwrap_err(), TWO_STEPS);
    assert!(remote.stop_if_lost());
}

#[test]
fn cadastro_nao_guarda_o_segredo_e_exige_o_banco_atualizado() {
    let version = Arc::new(Mutex::new(server::SCHEMA - 1));
    let now = version.clone();
    let (base, seen) = fake(move |line| {
        if line.contains("grant_type") {
            (200, session("aal1", false))
        } else if line.contains("sheepdesk_schema_version") {
            (200, now.lock().unwrap().to_string())
        } else if line.contains("GET /auth/v1/user") {
            (200, json!({ "factors": [{ "id": FACTOR, "factor_type": "totp", "status": "unverified", "friendly_name": NAME }] }).to_string())
        } else if line.contains("DELETE") {
            (200, "{}".into())
        } else {
            (200, json!({ "id": MACHINE, "totp": { "qr_code": "<svg onload=alert(1)>", "secret": SECRET, "uri": format!("otpauth://totp/SheepDesk:eu?secret={SECRET}") } }).to_string())
        }
    });
    let remote = app("cadastro", saved(&base));
    remote.secrets.set(TOKEN, &format!("{base} r")).unwrap();
    assert!(remote.mfa_enroll().err().unwrap().contains("Atualize o banco"));
    *version.lock().unwrap() = server::SCHEMA;
    let made = remote.mfa_enroll().unwrap();
    assert_eq!((made.factor.as_str(), made.secret.as_str()), (MACHINE, SECRET));
    assert!(made.qr.len() >= 21 && made.qr.iter().all(|r| r.len() == made.qr.len() && r.bytes().all(|b| b == b'0' || b == b'1')));
    assert!(seen.lock().unwrap().iter().any(|r| r.starts_with(&format!("DELETE /auth/v1/factors/{FACTOR}"))), "o cadastro abandonado sai antes");
    let dir = remote.path.parent().unwrap();
    for file in std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).filter(|p| p.is_file()) {
        assert!(!String::from_utf8_lossy(&std::fs::read(&file).unwrap()).contains(SECRET), "{}", file.display());
    }
    assert!(!serde_json::to_string(&status_of(&remote)).unwrap().contains(SECRET));
    let _ = remote.secrets.delete(TOKEN);
}

// --------------------------------------------------------------------- contra um Supabase local

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut m = data.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend(((data.len() as u64) * 8).to_be_bytes());
    for block in m.chunks(64) {
        let mut w: Vec<u32> = block.chunks(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect();
        for i in 16..80 {
            w.push((w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1));
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, w) in w.iter().enumerate() {
            let (f, k) = match i / 20 {
                0 => ((b & c) | (!b & d), 0x5A827999),
                1 => (b ^ c ^ d, 0x6ED9EBA1),
                2 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*w);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0; 20];
    for (o, x) in out.chunks_mut(4).zip(h) {
        o.copy_from_slice(&x.to_be_bytes());
    }
    out
}

/// O código do autenticador (RFC 6238), `steps` janelas de 30 s para a frente ou para trás.
fn totp(secret: &str, steps: i64) -> String {
    let (mut acc, mut bits, mut key) = (0u32, 0, Vec::new());
    for c in secret.bytes() {
        acc = acc << 5 | u32::from(if c >= b'A' { c - b'A' } else { c - b'2' + 26 });
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            key.push((acc >> bits) as u8);
        }
    }
    let counter = (full::now() as i64 / 30 + steps) as u64;
    key.resize(64, 0);
    let pad = |x: u8, tail: &[u8]| sha1(&[key.iter().map(|b| b ^ x).collect::<Vec<_>>().as_slice(), tail].concat());
    let mac = pad(0x5c, &pad(0x36, &counter.to_be_bytes()));
    let at = (mac[19] & 15) as usize;
    format!("{:06}", (u32::from_be_bytes(mac[at..at + 4].try_into().unwrap()) & 0x7fff_ffff) % 1_000_000)
}

#[test]
fn sha1_dos_testes_confere() {
    assert_eq!(sha1(b"abc")[..4], [0xa9, 0x99, 0x3e, 0x36]);
}

/// Pedido direto à API, como faria quem tem só a senha: (código, corpo).
fn raw(server: &Server, method: &str, path: &str, token: &str, body: &Value) -> (u16, Value) {
    let agent = crate::http::agent_with(Some(TIMEOUT));
    let request = ureq::http::Request::builder()
        .method(method)
        .uri(format!("{}/{path}", server.url))
        .header("apikey", &server.key)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("prefer", "return=representation");
    let mut res = if body.is_null() { agent.run(request.body(()).unwrap()) } else { agent.run(request.body(body.to_string()).unwrap()) }.unwrap();
    let text = res.body_mut().read_to_string().unwrap();
    (res.status().as_u16(), serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn password(server: &Server, email: &str) -> String {
    let value = auth(server, "POST", "token?grant_type=password", None, json!({ "email": email, "password": "senha-de-teste" })).unwrap();
    value["access_token"].as_str().unwrap().to_string()
}

/// As funções que não tocam em dado nenhum (só contas com o que receberam, ou o número da versão).
const PURE: &[&str] = &["sheepdesk_schema_version", "pr_params_ok", "push_prefs_ok", "ai_fix_ok", "work_id_ok"];

/// O caminho inteiro contra Auth + PostgREST + Postgres locais, com o SQL instalado e cadastro
/// aberto: SHEEPDESK_TEST_URL e _KEY. Cria o próprio usuário.
#[test]
#[ignore]
fn duas_etapas_contra_um_supabase_local() {
    let var = |n: &str| std::env::var(format!("SHEEPDESK_TEST_{n}")).unwrap();
    let server = Server::parse(&var("URL"), &var("KEY")).unwrap();
    assert!(server.url.starts_with("http://127.0.0.1:"), "só contra um projeto local");
    let email = format!("dono-{}-{}@exemplo.com", full::now(), std::process::id());
    auth(&server, "POST", "signup", None, json!({ "email": email, "password": "senha-de-teste" })).unwrap();

    let remote = app("mfa-real", json!({}));
    remote.set_server(&NoHost, Some(server.clone()), String::new()).unwrap();
    remote.sign_in(&NoHost, &email, "senha-de-teste", "PC de teste").unwrap();
    assert!(!status_of(&remote).needs_code && remote.read_mfa().unwrap() == Mfa::Off);
    let machine = remote.config().machine_id;

    // ---- Um dado em cada tabela.
    let post = |table: &str, body: Value| remote.rest("POST", table, body).unwrap_or_else(|e| panic!("{table}: {e}"))[0]["id"].clone();
    let modes = json!({ "folder": true, "commands": true, "session": true, "direct": true });
    let project = |name: &str| post("remote_projects", json!({ "machine_id": machine, "name": name, "ai_enabled": true, "pr_enabled": true, "tasks_enabled": true, "ai_modes": modes }));
    let (p1, p2, p3) = (project("Loja"), project("Blog"), project("API"));
    let base = |p: &Value| json!({ "machine_id": machine, "project_id": p });
    let with = |p: &Value, more: Value| {
        let mut b = base(p);
        b.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        b
    };
    let key = format!("B{}", "a".repeat(86));
    let mut seeds: BTreeMap<&str, Value> = BTreeMap::new();
    seeds.insert("commands", with(&p1, json!({ "action": "up" })));
    seeds.insert("ai_tasks", with(&p1, json!({ "prompt": "oi" })));
    seeds.insert("ai_sessions", with(&p2, json!({ "prompt": "oi" })));
    seeds.insert("pr_requests", with(&p1, json!({ "kind": "list" })));
    seeds.insert("push_config", json!({ "machine_id": machine, "vapid_public_key": key }));
    seeds.insert("push_subscriptions", json!({ "endpoint": "https://push.exemplo.com/abcdef", "p256dh": key, "auth": "a".repeat(22), "server_key": key }));
    seeds.insert("daily_digests", json!({ "machine_id": machine, "content": { "day": "2026-12-23" } }));
    for (table, body) in &seeds {
        let id = post(table, body.clone());
        if *table == "ai_sessions" {
            post("ai_events", json!({ "session_id": id, "machine_id": machine, "kind": "user", "text": "oi" }));
            post("ai_approvals", with(&p2, json!({ "session_id": id, "tool": "Bash", "summary": "ls" })));
        }
    }
    let session_id = remote.rest("GET", "ai_sessions?select=id", Value::Null).unwrap()[0]["id"].clone();
    seeds.insert("ai_events", json!({ "session_id": session_id, "machine_id": machine, "kind": "user", "text": "invasor" }));
    seeds.insert("ai_approvals", with(&p2, json!({ "session_id": session_id, "tool": "Bash", "summary": "invasor" })));
    seeds.insert("machines", json!({ "name": "invasor" }));
    seeds.insert("remote_projects", json!({ "machine_id": machine, "name": "invasor" }));
    // Outro projeto livre para as inserções do invasor não esbarrarem em "já existe uma aberta".
    for t in ["commands", "ai_tasks", "ai_sessions"] {
        seeds.get_mut(t).unwrap()["project_id"] = p3.clone();
    }

    // ---- O inventário vem do próprio PostgREST: tudo o que quem está logado alcança.
    let phone = password(&server, &email);
    let (_, api) = raw(&server, "GET", "rest/v1/", &phone, &Value::Null);
    let paths: Vec<String> = api["paths"].as_object().unwrap().keys().map(|k| k.trim_start_matches('/').to_string()).filter(|k| !k.is_empty()).collect();
    let tables: Vec<&String> = paths.iter().filter(|p| !p.starts_with("rpc/")).collect();
    let functions: Vec<&str> = paths.iter().filter_map(|p| p.strip_prefix("rpc/")).collect();
    println!("tabelas: {tables:?}\nfunções: {functions:?}");
    assert!(tables.len() >= 11 && functions.len() >= 12);
    let key_of = |t: &str| match t {
        "push_config" => "user_id",
        "daily_digests" => "machine_id",
        _ => "id",
    };
    let args = |f: &str| match f {
        "heartbeat" | "claim_command" | "claim_ai_task" | "claim_ai_session" | "claim_pr_request" | "request_digest" => json!({ "p_machine": machine }),
        "ai_mode_offered" => json!({ "p_project": p1, "p_machine": machine, "p_mode": "folder" }),
        "ai_live_elsewhere" => json!({ "p_project": p1, "p_table": "ai_sessions" }),
        "sheepdesk_mfa_ok" | "sheepdesk_schema_version" => json!({}),
        "pr_params_ok" => json!({ "p_kind": "list", "p": {} }),
        "push_prefs_ok" | "ai_fix_ok" | "work_id_ok" => json!({ "p": {} }),
        other => panic!("função nova {other}: diga aqui como chamá-la e confira se exige a segunda etapa"),
    };
    let dump = || -> BTreeMap<String, Value> {
        tables.iter().map(|t| (t.to_string(), remote.rest("GET", &format!("{t}?order={}", key_of(t)), Value::Null).unwrap())).collect()
    };
    let before = dump();
    for (t, rows) in &before {
        assert!(!rows.as_array().unwrap().is_empty(), "tabela nova {t}: grave uma linha nela neste teste");
        assert_eq!(raw(&server, "GET", &format!("rest/v1/{t}"), &phone, &Value::Null).0, 200, "sem segunda etapa, {t} segue acessível só com a senha");
    }
    let shared = remote.config();
    remote.update(|c| {
        c.enabled = true;
        c.full = true;
        c.projects.insert(7, p1.as_str().unwrap().into());
    }).unwrap();
    assert!(shared.projects.is_empty());

    // ---- Ativar no app: código errado não ativa; o certo sobe a sessão deste computador.
    let made = remote.mfa_enroll().unwrap();
    assert!(remote.mfa_activate(&made.factor, "000000").unwrap_err().contains("Código incorreto"));
    assert_eq!(raw(&server, "GET", "rest/v1/machines", &phone, &Value::Null).0, 200, "fator não confirmado não muda nada");
    remote.mfa_activate(&made.factor, &totp(&made.secret, 0)).unwrap();
    assert!(remote.mfa_known() == Mfa::On && two_steps_done(&remote.access().unwrap().1));
    assert!(!remote.stop_if_lost() && remote.enabled(), "quem ativou continua conectado");

    // ---- Só com a senha: a sessão de antes e uma nova são recusadas em tudo.
    let fresh = password(&server, &email);
    for (who, token) in [("sessão antiga", &phone), ("senha vazada", &fresh)] {
        let refused = |what: String, (status, body): (u16, Value)| assert!(status == 403 && body["code"] == REFUSED, "{who}: {what} respondeu {status} {body}");
        for t in &tables {
            let all = format!("rest/v1/{t}?{}=not.is.null", key_of(t));
            let column = if t.as_str() == "ai_events" { json!({ "handled": true }) } else if t.as_str() == "push_config" { json!({ "machine_id": machine }) } else { before[*t][0].as_object().unwrap().iter().find(|(k, _)| k.contains("machine_id") || *k == "name" || *k == "label").map(|(k, v)| json!({ k: v })).unwrap() };
            refused(format!("ler {t}"), raw(&server, "GET", &all, token, &Value::Null));
            refused(format!("alterar {t}"), raw(&server, "PATCH", &all, token, &column));
            refused(format!("gravar em {t}"), raw(&server, "POST", &format!("rest/v1/{t}"), token, seeds.get(t.as_str()).unwrap_or_else(|| panic!("sem exemplo para {t}"))));
            refused(format!("apagar de {t}"), raw(&server, "DELETE", &all, token, &Value::Null));
        }
        refused("ler encadeado".into(), raw(&server, "GET", "rest/v1/machines?select=id,remote_projects(id,commands(id))", token, &Value::Null));
        for f in &functions {
            let answer = raw(&server, "POST", &format!("rest/v1/rpc/{f}"), token, &args(f));
            if PURE.contains(f) {
                assert_eq!(answer.0, 200, "{f}: {}", answer.1);
            } else {
                refused(format!("chamar {f}"), answer);
            }
        }
    }
    assert_eq!(dump(), before, "nada mudou");

    // ---- O que a senha sozinha consegue no Auth.
    let auth_as = |method: &str, path: &str, body: Value| raw(&server, method, &format!("auth/v1/{path}"), &fresh, &body);
    let enroll = json!({ "factor_type": "totp", "friendly_name": "invasor" });
    for (what, (status, body)) in [
        ("cadastrar outro fator", auth_as("POST", "factors", enroll.clone())),
        ("remover o fator", auth_as("DELETE", &format!("factors/{}", made.factor), Value::Null)),
        ("trocar a senha", auth_as("PUT", "user", json!({ "password": "outra-senha-longa" }))),
        ("trocar o e-mail", auth_as("PUT", "user", json!({ "email": "invasor@exemplo.com" }))),
    ] {
        println!("só com a senha, {what}: {status} {}", body["error_code"]);
        assert_eq!(body["error_code"], "insufficient_aal", "{what}: {status} {body}");
    }
    for (what, method, path, body) in [
        ("ler o próprio usuário", "GET", "user", Value::Null),
        ("gravar user_metadata", "PUT", "user", json!({ "data": { "x": 1 } })),
        ("pedir um desafio", "POST", &*format!("factors/{}/challenge", made.factor), json!({})),
    ] {
        println!("só com a senha, {what}: {}", auth_as(method, path, body).0);
    }

    // ---- Com as duas etapas: tudo funciona, e a renovação mantém o nível.
    remote.session.lock().unwrap().valid_until = None;
    assert!(two_steps_done(&remote.access().unwrap().1), "a renovação mantém o aal2");
    for f in &functions {
        remote.rest("POST", &format!("rpc/{f}"), args(f)).unwrap_or_else(|e| panic!("{f}: {e}"));
    }
    assert_eq!(remote.rest("GET", "ai_tasks?select=status", Value::Null).unwrap()[0]["status"], "running", "a fila foi entregue");

    // ---- Quem tem só a senha consegue desconectar o dono (Auth): o computador para e pede para entrar.
    assert_eq!(raw(&server, "POST", "auth/v1/logout?scope=global", &fresh, &json!({})).0, 204);
    remote.session.lock().unwrap().valid_until = None;
    assert_eq!(remote.rest("GET", "machines", Value::Null).unwrap_err(), ENDED);
    assert!(remote.stop_if_lost() && !remote.enabled() && !status_of(&remote).full);

    // ---- Entrar de novo: senha, código errado, código certo; o computador e as liberações voltam.
    remote.sign_in(&NoHost, &email, "senha-de-teste", "PC de teste").unwrap();
    assert!(status_of(&remote).needs_code && remote.secrets.get(TOKEN).is_none());
    assert!(remote.sign_in_code(&NoHost, "000000").unwrap_err().contains("Código incorreto"));
    assert!(remote.sign_in_code(&NoHost, &totp(&made.secret, 10)).unwrap_err().contains("data e a hora"), "relógio adiantado");
    remote.sign_in_code(&NoHost, &totp(&made.secret, 0)).unwrap();
    let config = remote.config();
    assert!(config.machine_id == machine && config.projects.contains_key(&7) && !config.enabled && !config.relogin);

    // ---- Desativar pede o código; depois, a senha basta de novo.
    assert!(remote.mfa_disable("000000").is_err());
    assert!(remote.mfa_known() == Mfa::On);
    remote.mfa_disable(&totp(&made.secret, 0)).unwrap();
    assert!(remote.mfa_known() == Mfa::Off);
    assert!(remote.rest("GET", "machines", Value::Null).is_ok());
    let other = password(&server, &email);
    assert_eq!(raw(&server, "GET", "rest/v1/machines", &other, &Value::Null).0, 200);

    // ---- Invasor (ou o celular) ativa numa conta sem segunda etapa: este computador para na hora.
    let (_, f) = raw(&server, "POST", "auth/v1/factors", &other, &enroll);
    let (_, c) = raw(&server, "POST", &format!("auth/v1/factors/{}/challenge", f["id"].as_str().unwrap()), &other, &json!({}));
    let code = totp(f["totp"]["secret"].as_str().unwrap(), 0);
    assert_eq!(raw(&server, "POST", &format!("auth/v1/factors/{}/verify", f["id"].as_str().unwrap()), &other, &json!({ "challenge_id": c["id"], "code": code })).0, 200);
    remote.update(|c| c.enabled = true).unwrap();
    assert!(remote.rest("POST", "rpc/heartbeat", json!({ "p_machine": machine })).is_err());
    assert!(remote.stop_if_lost() && !remote.enabled());
    assert_eq!(status_of(&remote).relogin_why, Some(Lost::TwoSteps));
    println!("usuário: {email}");
}
