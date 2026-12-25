use super::*;
use crate::digest::tests as base;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};

const LOJA: &str = "11111111-aaaa-3333-4444-555555555555";
const BLOG: &str = "22222222-aaaa-3333-4444-555555555555";
const SUB: &str = "33333333-aaaa-3333-4444-555555555555";
const UA_PUBLIC: &str = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
const UA_PRIVATE: &str = "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94";
const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";

type Log = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// Supabase e serviço de push num servidor só. `push` é o que o push responde.
struct Fake {
    log: Log,
    push: Arc<Mutex<u16>>,
    prefs: Arc<Mutex<Value>>,
    row: Arc<Mutex<Value>>,
    key: Arc<Mutex<String>>,
    base: String,
}

fn fake() -> Fake {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let f = Fake { log: Default::default(), push: Arc::new(Mutex::new(201)), prefs: Arc::new(Mutex::new(json!({}))), row: Arc::new(Mutex::new(json!([]))), key: Default::default(), base: format!("http://{}", listener.local_addr().unwrap()) };
    let (log, push, prefs, row, key, base) = (f.log.clone(), f.push.clone(), f.prefs.clone(), f.row.clone(), f.key.clone(), f.base.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut length = 0;
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let (code, reply) = if first.contains("/push/") {
                (*push.lock().unwrap(), String::new())
            } else if first.starts_with("GET /rest/v1/push_subscriptions") {
                (200, json!([{ "id": SUB, "endpoint": format!("{base}/push/1"), "p256dh": UA_PUBLIC, "auth": AUTH, "server_key": *key.lock().unwrap(), "prefs": *prefs.lock().unwrap() }]).to_string())
            } else if first.starts_with("GET /rest/v1/daily_digests") {
                (200, row.lock().unwrap().to_string())
            } else {
                (200, "[]".into())
            };
            log.lock().unwrap().push((first.trim().to_string(), body));
            let _ = write!(stream, "HTTP/1.1 {code} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
        }
    });
    f
}

impl Fake {
    fn count(&self, start: &str) -> usize {
        self.log.lock().unwrap().iter().filter(|(l, _)| l.starts_with(start)).count()
    }
    fn uploads(&self) -> Vec<Value> {
        self.log.lock().unwrap().iter().filter(|(l, _)| l.starts_with("POST /rest/v1/daily_digests")).map(|(_, b)| serde_json::from_slice(b).unwrap()).collect()
    }
    fn pushes(&self) -> Vec<Value> {
        let key = |t: &str| crate::webpush::b64url_decode(t).unwrap();
        self.log.lock().unwrap().iter().filter(|(l, _)| l.contains("/push/")).map(|(_, b)| serde_json::from_slice(&crate::webpush::tests::decrypt(b, &key(UA_PRIVATE), &key(AUTH)).unwrap()).unwrap()).collect()
    }
}

/// O app de mentira: o relógio anda quando o teste manda.
#[derive(Clone)]
struct Desk {
    clock: Arc<Mutex<Clock>>,
    last: Arc<Mutex<Option<i64>>>,
    prefs: Arc<Mutex<Prefs>>,
    /// Roda no meio da coleta (para mudar permissões no caminho).
    during: Arc<Mutex<Option<Box<dyn Fn() + Send>>>>,
    fails: Arc<Mutex<bool>>,
    intro: Arc<Mutex<Option<String>>>,
}

fn desk(minutes: u32) -> Desk {
    Desk { clock: Arc::new(Mutex::new(base::clock(minutes))), last: Default::default(), prefs: Default::default(), during: Default::default(), fails: Default::default(), intro: Default::default() }
}

impl Desk {
    fn at(&self, day: i64, minutes: u32) {
        let mut c = base::clock(minutes);
        c.day_no += day;
        *self.clock.lock().unwrap() = c;
    }
}

impl DigestHost for Desk {
    fn clock(&self) -> Result<Clock, String> {
        Ok(self.clock.lock().unwrap().clone())
    }
    fn prefs(&self) -> Prefs {
        self.prefs.lock().unwrap().clone()
    }
    fn collect(&self) -> Result<Digest, String> {
        if let Some(f) = &*self.during.lock().unwrap() {
            f();
        }
        if *self.fails.lock().unwrap() {
            return Err("quebrou em https://eu:senha123@github.com/x".into());
        }
        Ok(base::sample())
    }
    fn intro(&self, _: &Digest, _: &str) -> Result<Option<String>, String> {
        Ok(self.intro.lock().unwrap().clone())
    }
    fn last_sent(&self) -> Option<i64> {
        *self.last.lock().unwrap()
    }
    fn mark_sent(&self, day_no: i64) -> Result<(), String> {
        *self.last.lock().unwrap() = Some(day_no);
        Ok(())
    }
}

fn remote(f: &Fake, name: &str) -> Remote {
    let r = server::tests::app(name, json!({
        "server": { "url": f.base, "key": "sb_publishable_teste" }, "enabled": true, "push": true, "machine_id": "m1",
        "projects": { "1": LOJA, "2": BLOG }, "pr": [1, 2], "git": [1, 2], "ai": [1, 2],
    }));
    *r.session.lock().unwrap() = Session { access: "t".into(), valid_until: Some(Instant::now() + Duration::from_secs(600)) };
    *r.schema.lock().unwrap() = (server::Schema::Current, Some(Instant::now()));
    *r.push.devices.lock().unwrap() = Some(1);
    *f.key.lock().unwrap() = r.vapid().unwrap().public_b64();
    r
}

fn run(r: &Remote, d: &Desk) -> bool {
    match r.digest_cycle(d) {
        Some(t) => {
            t.join().unwrap();
            true
        }
        None => false,
    }
}

fn today() -> i64 {
    base::clock(0).day_no
}

#[test]
fn so_sai_o_que_cada_permissao_libera() {
    let d = base::sample();
    let scope = |pr, git, ai| BTreeMap::from([(1, Scope { uuid: LOJA.into(), pr, git, ai })]);
    let kinds = |s: &Digest| -> BTreeSet<String> { [&s.need, &s.happened, &s.remember].iter().flat_map(|s| s.items.iter().map(|i| format!("{:?}", i.kind))).collect() };
    let set = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
    assert_eq!(kinds(&trim(&d, &scope(true, false, false))), set(&["Review", "PullBlocked", "Merged", "TaskOverdue"]));
    assert_eq!(kinds(&trim(&d, &scope(false, true, false))), set(&["Commits", "Dirty", "Unpushed", "Behind"]));
    assert_eq!(kinds(&trim(&d, &scope(false, false, true))), set(&["Approval", "AiDone"]));

    // Nada liberado, ou projeto não liberado: nem o nome sai, em lugar nenhum.
    let none = serde_json::to_string(&trim(&d, &scope(false, false, false))).unwrap();
    assert!(!none.contains("Loja") && !none.contains("Blog"), "{none}");
    let one = serde_json::to_string(&trim(&d, &scope(true, true, true))).unwrap();
    assert!(one.contains("Loja") && !one.contains("Blog") && !one.contains("De hoje") && !one.contains("Mexi"), "{one}");
    assert_eq!(trim(&d, &scope(true, true, true)).yesterday.seconds, 3600, "o tempo do projeto fechado não entra na soma");

    // Só o Git: contagens e branch, sem autor nem assunto de commit.
    let git = serde_json::to_string(&trim(&d, &scope(false, true, false))).unwrap();
    for hidden in ["Ana", "da Bia", "meu de ontem", "Fechei"] {
        assert!(!git.contains(hidden), "{hidden}: {git}");
    }
    // Só a IA: a correção de PR não leva ao PR nem diz o número.
    let ai = trim(&d, &BTreeMap::from([(2, Scope { uuid: BLOG.into(), pr: false, git: false, ai: true })]));
    assert_eq!((ai.happened.items[0].target.clone(), ai.happened.items[0].detail.as_str()), (Target::Project, "A IA falhou"));
}

#[test]
fn o_conteudo_troca_os_ids_cobre_segredos_e_nao_leva_o_erro_original() {
    let mut d = base::sample();
    d.need.items[2].title = "senha em https://u:segredo99@x.com".into();
    d.missing[0].detail = "texto original".into();
    let scopes = BTreeMap::from([(1, Scope { uuid: LOJA.into(), pr: true, git: true, ai: true }), (2, Scope { uuid: BLOG.into(), pr: true, git: false, ai: false })]);
    let v = content(&trim(&d, &scopes), &scopes, &Prefs::default(), true);
    let text = v.to_string();
    assert!(!text.contains("segredo99") && !text.contains("texto original"), "{text}");
    assert_eq!(v["need"]["items"][0]["project"], LOJA);
    assert_eq!(v["need"]["items"][1]["target"], json!({ "type": "task", "id": 1, "column": 1 }));
    assert_eq!(v["locked"], json!({ "pr": 0, "git": 1 }));
    assert_eq!(v["notice"], 480);
    assert_eq!(content(&trim(&d, &scopes), &scopes, &Prefs::default(), false)["notice"], Value::Null);
}

/// A central de erros e as rotinas aparecem no resumo do computador, por fora do `Digest`. Aqui não
/// entra nada, e nenhum outro módulo do celular ou da equipe lê os resultados das rotinas.
#[test]
fn a_central_de_erros_e_as_rotinas_nao_vao_ao_celular() {
    let scopes = BTreeMap::from([(1, Scope { uuid: LOJA.into(), pr: true, git: true, ai: true }), (2, Scope { uuid: BLOG.into(), pr: true, git: true, ai: true })]);
    let v = content(&trim(&base::sample(), &scopes), &scopes, &Prefs::default(), true);
    let mut keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["day", "fetched", "generated_at", "happened", "locked", "missing", "need", "notice", "projects", "remember", "yesterday"]);
    let here = include_str!("remote_digest.rs");
    assert!(!here.contains("errors::") && !here.contains("OnScreen") && !here.contains("routine"));
    let digest = serde_json::to_value(base::sample()).unwrap();
    assert!(digest.get("routines").is_none() && digest.get("errors").is_none(), "o que vai ao celular é o `Digest`");
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut folders = vec![src.clone()];
    while let Some(dir) = folders.pop() {
        for f in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
            let name = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            if f.is_dir() {
                folders.push(f);
            } else if (name.starts_with("remote") || name.starts_with("org") || name.starts_with("webpush")) && !name.contains("tests") {
                let text = std::fs::read_to_string(&f).unwrap();
                assert!(!text.contains("routine_runs") && !text.contains("routines::"), "{name}");
            }
        }
    }
}

#[test]
fn aviso_sai_uma_vez_na_hora_e_so_com_contagens() {
    let (f, d) = (fake(), desk(479));
    let r = remote(&f, "digest-hora");
    assert!(!run(&r, &d), "antes das 8h");
    assert_eq!(*d.last.lock().unwrap(), Some(today() - 1), "primeira vez: arma para hoje");
    d.at(0, 480);
    assert!(run(&r, &d));
    for _ in 0..3 {
        assert!(!run(&r, &d), "não repete");
    }
    let sent = f.pushes();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0], json!({ "title": "Resumo do dia", "body": "6 esperam você · 5 novidades · 3 lembretes", "tag": "resumo-do-dia", "url": "#/resumo" }));
    assert_eq!(f.uploads().len(), 1, "o resumo vai antes do aviso");
    // Reiniciar o app (memória nova, disco igual) não repete; no dia seguinte, sai de novo.
    let again = remote(&f, "digest-hora-2");
    assert!(!run(&again, &d));
    d.at(1, 485);
    assert!(run(&again, &d));
    assert_eq!(f.pushes().len(), 2);
    let audit = std::fs::read_to_string(r.audit_file()).unwrap();
    assert!(audit.contains("aviso\tresumo do dia\tenviado a 1 aparelho(s)") && !audit.contains("Loja"), "{audit}");
}

#[test]
fn computador_desligado_na_hora_envia_ao_voltar_no_mesmo_dia() {
    let (f, d) = (fake(), desk(0));
    let r = remote(&f, "digest-volta");
    *d.last.lock().unwrap() = Some(today() - 3);
    d.at(0, 10);
    assert!(!run(&r, &d), "ligou de madrugada: o de ontem não sai mais");
    d.at(0, 900);
    assert!(run(&r, &d), "ligou às 15h: sai agora");
    assert!(!run(&r, &d));
    assert_eq!(f.pushes().len(), 1);
}

#[test]
fn primeira_vez_depois_da_hora_espera_amanha() {
    let (f, d) = (fake(), desk(900));
    let r = remote(&f, "digest-primeira");
    assert!(!run(&r, &d) && !run(&r, &d));
    d.at(1, 480);
    assert!(run(&r, &d));
    assert_eq!(f.pushes().len(), 1);
}

#[test]
fn sem_internet_tenta_de_novo_com_intervalo() {
    let (f, d) = (fake(), desk(480));
    let r = remote(&f, "digest-retry");
    *d.last.lock().unwrap() = Some(today() - 1);
    *f.push.lock().unwrap() = 503;
    assert!(run(&r, &d));
    assert_eq!(*d.last.lock().unwrap(), Some(today() - 1), "não chegou a ninguém: o dia volta a ficar pendente");
    assert!(!run(&r, &d), "espera o intervalo");
    *f.push.lock().unwrap() = 201;
    r.digest.retry.lock().unwrap().1 = 0;
    assert!(run(&r, &d));
    assert!(!run(&r, &d));
    assert_eq!(*d.last.lock().unwrap(), Some(today()));
}

#[test]
fn desligado_sem_aparelho_ou_com_banco_antigo_nao_envia() {
    let (f, d) = (fake(), desk(600));
    let r = remote(&f, "digest-nao");
    let reset = || *d.last.lock().unwrap() = Some(today() - 1);
    reset();
    d.prefs.lock().unwrap().push = false;
    assert!(!run(&r, &d));
    d.prefs.lock().unwrap().push = true;
    r.config.lock().unwrap().push = false;
    assert!(!run(&r, &d));
    r.config.lock().unwrap().push = true;
    // Banco de antes da tabela: nem consulta, e o dia continua pendente.
    let before = f.log.lock().unwrap().len();
    *r.schema.lock().unwrap() = (server::Schema::Outdated(12), Some(Instant::now()));
    assert!(!run(&r, &d));
    r.digest_clear();
    assert_eq!(f.log.lock().unwrap().len(), before, "nenhum pedido sobre a tabela que não existe");
    assert_eq!(r.digest_phone().ready, Some(false));
    *r.schema.lock().unwrap() = (server::Schema::Current, Some(Instant::now()));
    // Ainda não contou os aparelhos: espera. Nenhum aparelho: o dia fica atendido.
    *r.push.devices.lock().unwrap() = None;
    assert!(!run(&r, &d));
    assert_eq!(*d.last.lock().unwrap(), Some(today() - 1));
    *r.push.devices.lock().unwrap() = Some(0);
    assert!(!run(&r, &d));
    assert_eq!(*d.last.lock().unwrap(), Some(today()));
    // O aparelho desligou só este tipo: nada chega a ele.
    reset();
    *r.push.devices.lock().unwrap() = Some(1);
    *f.prefs.lock().unwrap() = json!({ "resumo": false });
    assert!(run(&r, &d));
    assert!(f.pushes().is_empty());
}

#[test]
fn pedido_do_celular_e_atendido_uma_vez_e_o_erro_nao_vaza() {
    let (f, d) = (fake(), desk(100));
    let r = remote(&f, "digest-pedido");
    assert!(!run(&r, &d), "ninguém pediu");
    *f.row.lock().unwrap() = json!([{ "requested_at": "2026-12-23T10:00:00.5+00:00", "generated_at": "2026-12-23T10:00:00+00:00" }]);
    assert!(run(&r, &d));
    let up = f.uploads();
    assert_eq!((up.len(), up[0]["machine_id"].clone(), up[0]["error"].clone()), (1, json!("m1"), Value::Null));
    assert_eq!(up[0]["content"]["need"]["total"], 6);
    *f.row.lock().unwrap() = json!([{ "requested_at": "2026-12-23T10:00:00.5+00:00", "generated_at": "2026-12-23T10:00:03+00:00" }]);
    assert!(!run(&r, &d), "já respondido");
    assert!(f.pushes().is_empty(), "atualizar não manda aviso");
    *f.row.lock().unwrap() = json!([{ "requested_at": "2026-12-23T11:00:00+00:00", "generated_at": null }]);
    *d.fails.lock().unwrap() = true;
    assert!(run(&r, &d));
    let last = f.uploads().pop().unwrap();
    assert!(last["content"].is_null() && last["error"].as_str().unwrap().contains("quebrou") && !last.to_string().contains("senha123"), "{last}");
}

#[test]
fn permissao_desligada_no_caminho_nao_deixa_nada_no_servidor() {
    let (f, d) = (fake(), desk(100));
    let r = remote(&f, "digest-revoga");
    *f.row.lock().unwrap() = json!([{ "requested_at": "2026-12-23T10:00:00+00:00", "generated_at": null }]);
    // Desliga os PRs enquanto o resumo é lido: vale a permissão de agora.
    let config = r.config.clone();
    *d.during.lock().unwrap() = Some(Box::new(move || {
        config.lock().unwrap().pr.clear();
    }));
    assert!(run(&r, &d));
    let up = f.uploads();
    assert!(!up[0].to_string().contains("Login novo") && !up[0].to_string().contains("Vencida"), "{}", up[0]);
    // Cortado com as permissões antigas, mas enviado depois de mudarem: recusado.
    let before = scopes(&r.config());
    let view = trim(&base::sample(), &before);
    r.config.lock().unwrap().git.clear();
    let sent = f.uploads().len();
    assert!(r.digest_send(&d, &view, &before, None).is_err());
    assert_eq!(f.uploads().len(), sent);
    r.digest_clear();
    assert_eq!(f.count("DELETE /rest/v1/daily_digests?machine_id=eq.m1"), 1);
}

#[test]
fn paragrafo_da_ia_vai_depois_e_nao_atrasa_o_aviso() {
    let (f, d) = (fake(), desk(480));
    let r = remote(&f, "digest-ia");
    *d.last.lock().unwrap() = Some(today() - 1);
    d.prefs.lock().unwrap().ai = true;
    *d.intro.lock().unwrap() = Some("Comece pelo PR.".into());
    assert!(run(&r, &d));
    let up = f.uploads();
    assert_eq!((up.len(), up[0]["content"]["intro"].clone(), up[1]["content"]["intro"].clone()), (2, Value::Null, json!("Comece pelo PR.")));
    // Ao atualizar no mesmo dia, o parágrafo já vai junto.
    *f.row.lock().unwrap() = json!([{ "requested_at": "2026-12-23T10:00:00+00:00", "generated_at": null }]);
    assert!(run(&r, &d));
    assert_eq!(f.uploads().len(), 3);
    assert_eq!(f.uploads()[2]["content"]["intro"], "Comece pelo PR.");
    // Com menos permissões, o parágrafo antigo não é reaproveitado.
    r.config.lock().unwrap().pr.clear();
    *d.intro.lock().unwrap() = None;
    assert!(run(&r, &d));
    assert_eq!(f.uploads()[3]["content"]["intro"], Value::Null);
}

#[test]
fn fins_da_ia_ficam_anotados_mesmo_sem_avisos() {
    let f = fake();
    let r = remote(&f, "digest-fins");
    r.config.lock().unwrap().push = false;
    let id = "44444444-aaaa-3333-4444-555555555555";
    r.push_watch(id, 1, None, 1, "Loja".into());
    r.digest_title(id, "\n Trocar a cor, senha https://u:segredo99@x.com\nresto");
    assert!(r.push_ai(id, true, None).is_none());
    r.push_ai(id, true, None);
    r.push_ai(id, false, Some(2));
    r.push_unwatch(id);
    let list = r.ai_ended();
    assert_eq!(list.iter().map(|e| (e.project, e.ok)).collect::<Vec<_>>(), vec![(1, true), (1, false)], "o mesmo fim conta uma vez");
    assert!(list[0].title.starts_with("Trocar a cor") && !list[0].title.contains("segredo99"), "{}", list[0].title);
    r.digest_forget_project(1);
    assert!(r.ai_ended().is_empty());
    // Aprovação: entra ao pedir, sai ao responder.
    r.digest_wait("x", 1);
    assert_eq!(r.approvals_waiting().len(), 1);
    r.digest_answered("x");
    assert!(r.approvals_waiting().is_empty());
}

#[test]
fn texto_do_aviso() {
    let mut d = base::sample();
    let set = |s: &mut Section, n: usize| s.total = n;
    set(&mut d.need, 1);
    set(&mut d.happened, 0);
    set(&mut d.remember, 1);
    assert_eq!(notice_body(&d), "1 espera você · 1 lembrete");
    set(&mut d.need, 0);
    set(&mut d.remember, 0);
    assert_eq!(notice_body(&d), "Nada esperando você.");
}
