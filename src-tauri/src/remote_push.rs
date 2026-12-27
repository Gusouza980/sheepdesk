//! Avisos no celular com o app fechado (Web Push). Quem envia é este computador, direto ao
//! serviço de push do aparelho (Google, Mozilla, Apple, Microsoft): só ele sabe quando algo
//! aconteceu, e a chave privada VAPID fica só aqui, no cofre do sistema.
//!
//! O conteúdo é sempre genérico: um título curto, o nome do projeto e um link para a tela
//! certa do app. Nunca código, diff, comando, nome de arquivo, prompt ou segredo.
//!
//! Submódulo de `remote`: usa o login, o registro de auditoria e as permissões de lá.

use super::*;
use crate::webpush;
use std::collections::VecDeque;

/// Onde a chave privada VAPID fica no cofre (o mesmo dos outros segredos do app).
const VAPID: &str = "remote-vapid-private";
/// Teto de avisos por hora, somando todos os tipos.
const HOUR_MAX: usize = 20;
/// Por quanto tempo um aviso já enviado não se repete.
const FOREVER: u64 = 7 * 24 * 3600;
/// Aprovações pedidas em sequência no mesmo projeto: no máximo um aviso a cada 2 minutos.
const APPROVAL_EVERY: u64 = 120;
/// O serviço guarda o aviso por até 12 horas se o aparelho estiver desligado.
const TTL: u32 = 12 * 3600;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Ia,
    Aprovacao,
    PrRevisao,
    AcessoTotal,
    /// Execução das fases: terminou, parou ou espera o limite de uso.
    Execucao,
    /// Resumo do dia: só contagens.
    Resumo,
    Teste,
}

impl Kind {
    /// A chave da preferência no aparelho (`prefs`).
    fn pref(self) -> &'static str {
        match self {
            Kind::Ia => "ia",
            Kind::Aprovacao => "aprovacao",
            Kind::PrRevisao => "pr_revisao",
            Kind::AcessoTotal => "acesso_total",
            Kind::Execucao => "execucao",
            Kind::Resumo => "resumo",
            Kind::Teste => "teste",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Kind::Ia => ts!("IA", "AI"),
            Kind::Aprovacao => ts!("aprovação", "approval"),
            Kind::PrRevisao => ts!("PR pede revisão", "PR asks for review"),
            Kind::AcessoTotal => ts!("Acesso total", "Full access"),
            Kind::Execucao => ts!("execução das fases", "phases run"),
            Kind::Resumo => ts!("resumo do dia", "daily summary"),
            Kind::Teste => ts!("teste", "test"),
        }
    }
}

/// Um aviso. `title` é fixo (escrito aqui), `project` é o nome do projeto e `link` uma rota do app.
#[derive(Clone, Debug)]
pub(super) struct Notice {
    pub kind: Kind,
    pub title: String,
    pub project: Option<String>,
    /// Avisos com a mesma etiqueta se substituem no aparelho.
    pub tag: String,
    pub link: String,
    /// Só para uma assinatura (o "Enviar teste" do celular).
    pub only: Option<String>,
}

/// Rotas do app que um aviso pode abrir. Nada fora disto vai no aviso.
pub(super) fn valid_link(link: &str) -> bool {
    link == "#/"
        || link == "#/resumo"
        || link.strip_prefix("#/p/").is_some_and(|rest| {
            let mut parts = rest.split('/');
            let id = parts.next().unwrap_or("");
            let tail: Vec<&str> = parts.collect();
            ai::valid_id(id)
                && match tail.as_slice() {
                    [] => true,
                    ["prs"] | ["trabalhos"] => true,
                    ["trabalho", id, "resumo"] => (1..=100).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
                    ["pr", n, tab] => n.parse::<u32>().is_ok_and(|n| n >= 1) && matches!(*tab, "resumo" | "arquivos" | "review"),
                    ["tarefas", col] => matches!(*col, "a-fazer" | "andamento" | "revisao" | "concluido"),
                    _ => false,
                }
        })
}

/// Uma IA acompanhada: projeto local, PR (na correção), rodada e nome do projeto.
#[derive(Clone, Debug)]
pub(super) struct Watch {
    local: i64,
    fix: Option<u64>,
    round: u64,
    name: String,
}

#[derive(Clone, Default)]
pub(super) struct State {
    /// Avisos já enviados (chave -> quando), para não repetir.
    sent: Arc<Mutex<BTreeMap<String, u64>>>,
    /// Horários dos envios da última hora (teto).
    recent: Arc<Mutex<VecDeque<u64>>>,
    /// Aparelhos ativos com a chave deste computador (contados na batida).
    pub(super) devices: Arc<Mutex<Option<usize>>>,
    /// Tarefas e conversas de IA em andamento: id -> o que avisar no fim.
    pub(super) watch: Arc<Mutex<BTreeMap<String, Watch>>>,
    /// A chave pública já foi publicada neste processo.
    published: Arc<Mutex<bool>>,
    /// Nos testes a chave fica só na memória (sem tocar no cofre do sistema).
    #[cfg(test)]
    test_key: Arc<Mutex<Option<String>>>,
}

impl Remote {
    pub(super) fn vapid(&self) -> Result<webpush::Vapid, String> {
        #[cfg(test)]
        {
            let mut key = self.push.test_key.lock().unwrap();
            let text = key.get_or_insert_with(|| webpush::Vapid::generate().private_b64()).clone();
            return webpush::Vapid::from_private(&text);
        }
        #[allow(unreachable_code)]
        match self.secrets.get(VAPID) {
            Some(text) => webpush::Vapid::from_private(&text),
            None => {
                let key = webpush::Vapid::generate();
                self.secrets.set(VAPID, &key.private_b64())?;
                Ok(key)
            }
        }
    }

    pub(super) fn push_seen_path(&self) -> PathBuf {
        self.path.parent().map(|p| p.join("push-seen.json")).unwrap_or_else(|| PathBuf::from("push-seen.json"))
    }

    /// Publica a chave pública (só ela) para o celular assinar.
    pub(super) fn push_publish(&self) -> Result<(), String> {
        let config = self.config();
        let key = self.vapid()?;
        let body = json!({ "machine_id": config.machine_id, "vapid_public_key": key.public_b64() });
        self.rest_with("POST", "push_config?on_conflict=user_id", body, "resolution=merge-duplicates,return=minimal")?;
        *self.push.published.lock().unwrap() = true;
        Ok(())
    }

    /// Na batida: publica a chave (uma vez), conta os aparelhos e atende o "Enviar teste" do celular.
    pub(super) fn push_beat(&self) -> Result<(), String> {
        if !self.config().push {
            *self.push.devices.lock().unwrap() = None;
            return Ok(());
        }
        if !*self.push.published.lock().unwrap() {
            self.push_publish()?;
        }
        let public = self.vapid()?.public_b64();
        let rows = self.rest("GET", "push_subscriptions?select=id,server_key,test_requested_at,tested_at", Value::Null)?;
        let mine: Vec<&Value> = rows.as_array().into_iter().flatten().filter(|r| r["server_key"].as_str() == Some(public.as_str())).collect();
        *self.push.devices.lock().unwrap() = Some(mine.len());
        for row in mine {
            let (Some(id), Some(asked)) = (row["id"].as_str().filter(|i| ai::valid_id(i)), row["test_requested_at"].as_str()) else { continue };
            if row["tested_at"].as_str().is_some_and(|done| done >= asked) {
                continue;
            }
            // Marca antes de enviar: um teste não vira vários se a batida repetir.
            self.rest("PATCH", &format!("push_subscriptions?id=eq.{id}"), json!({ "tested_at": ai::iso_at(full::now()) }))?;
            let notice = Notice { kind: Kind::Teste, title: ts!("Teste do SheepDesk", "SheepDesk test").into(), project: Some(ts!("Os avisos estão funcionando neste aparelho.", "Notifications are working on this device.").into()), tag: "teste".into(), link: "#/".into(), only: Some(id.to_string()) };
            self.notify(notice, None);
        }
        Ok(())
    }

    /// Envia um aviso (numa thread própria). `once`: chave e por quanto tempo não repetir.
    /// Devolve a thread (os testes esperam por ela).
    pub(super) fn notify(&self, notice: Notice, once: Option<(String, u64)>) -> Option<std::thread::JoinHandle<()>> {
        if !self.config().push || !valid_link(&notice.link) {
            return None;
        }
        let now = full::now();
        if let Some((key, ttl)) = &once {
            let mut sent = self.push.sent.lock().unwrap();
            sent.retain(|_, t| now.saturating_sub(*t) < FOREVER);
            if sent.get(key).is_some_and(|t| now.saturating_sub(*t) < *ttl) {
                return None;
            }
            sent.insert(key.clone(), now);
        }
        {
            let mut recent = self.push.recent.lock().unwrap();
            while recent.front().is_some_and(|t| now.saturating_sub(*t) >= 3600) {
                recent.pop_front();
            }
            if recent.len() >= HOUR_MAX {
                self.audit(notice.project.as_deref().unwrap_or("-"), ts!("aviso", "notification"), notice.kind.label(), ts!("não enviado: limite por hora", "not sent: hourly limit"), here());
                return None;
            }
            recent.push_back(now);
        }
        let remote = self.pinned();
        Some(std::thread::spawn(move || {
            let outcome = remote.deliver(&notice, TTL);
            let what = match &outcome {
                Ok((0, 0)) => ts!("nenhum aparelho", "no device").to_string(),
                Ok((sent, gone)) => tr!("enviado a {sent} aparelho(s){}", "sent to {sent} device(s){}", if *gone > 0 { tr!(", {gone} removido(s)", ", {gone} removed") } else { String::new() }),
                Err(e) => tr!("falhou: {}", "failed: {}", tail(e, 200)),
            };
            let project = if notice.kind == Kind::Teste { "-" } else { notice.project.as_deref().unwrap_or("-") };
            remote.audit(project, ts!("aviso", "notification"), notice.kind.label(), &what, here());
        }))
    }

    /// Cifra e entrega a cada aparelho que quer este tipo de aviso. Devolve (enviados, removidos).
    pub(super) fn deliver(&self, notice: &Notice, ttl: u32) -> Result<(usize, usize), String> {
        let vapid = self.vapid()?;
        let public = vapid.public_b64();
        let rows = self.rest("GET", "push_subscriptions?select=id,endpoint,p256dh,auth,server_key,prefs", Value::Null)?;
        let payload = json!({
            "title": notice.title.chars().take(80).collect::<String>(),
            "body": notice.project.as_deref().map(|p| p.chars().take(120).collect::<String>()).unwrap_or_default(),
            "tag": notice.tag.chars().take(64).collect::<String>(),
            "url": notice.link,
        })
        .to_string();
        let (mut ok, mut gone, mut errors) = (Vec::new(), 0usize, Vec::new());
        for row in rows.as_array().into_iter().flatten() {
            let Some(id) = row["id"].as_str().filter(|i| ai::valid_id(i)) else { continue };
            if row["server_key"].as_str() != Some(public.as_str()) {
                continue; // assinada com a chave de outro computador
            }
            match &notice.only {
                Some(only) if only != id => continue,
                None if row["prefs"][notice.kind.pref()] == false => continue,
                _ => {}
            }
            let endpoint = row["endpoint"].as_str().unwrap_or("");
            #[cfg(test)]
            let origin = webpush::endpoint_origin_test(endpoint);
            #[cfg(not(test))]
            let origin = webpush::endpoint_origin(endpoint);
            let Some(origin) = origin else {
                errors.push(ts!("endereço de push não reconhecido", "unrecognized push address").to_string());
                continue;
            };
            let receiver = match webpush::Receiver::parse(row["p256dh"].as_str().unwrap_or(""), row["auth"].as_str().unwrap_or("")) {
                Ok(r) => r,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            };
            let body = webpush::encrypt(&receiver, payload.as_bytes())?;
            let delivery = webpush::Delivery {
                endpoint,
                audience: &origin,
                body,
                ttl,
                urgency: if notice.kind == Kind::Aprovacao { "high" } else { "normal" },
                topic: Some(webpush::topic_of(&notice.tag)),
            };
            match webpush::send(&vapid, &delivery, full::now()) {
                Ok(200..=202) => ok.push(id.to_string()),
                // A assinatura morreu (desinstalou, limpou os dados, revogou): sai da lista.
                Ok(404 | 410) => {
                    if self.rest("DELETE", &format!("push_subscriptions?id=eq.{id}"), Value::Null).is_ok() {
                        gone += 1;
                    }
                }
                Ok(code) => errors.push(tr!("o serviço de push respondeu {code}", "the push service responded {code}")),
                Err(e) => errors.push(e),
            }
        }
        if !ok.is_empty() {
            let _ = self.rest("PATCH", &format!("push_subscriptions?id=in.({})", ok.join(",")), json!({ "last_ok_at": ai::iso_at(full::now()) }));
        }
        if ok.is_empty() && !errors.is_empty() {
            return Err(errors.join("; "));
        }
        Ok((ok.len(), gone))
    }

    pub(super) fn project_link(&self, local: i64, rest: &str) -> String {
        match self.config().projects.get(&local) {
            Some(uuid) => format!("#/p/{uuid}{rest}"),
            None => "#/".into(),
        }
    }

    // ---------------------------------------------------------------- gatilhos

    /// Uma tarefa ou conversa de IA começou a ser acompanhada (para avisar no fim).
    pub(super) fn push_watch(&self, id: &str, local: i64, fix: Option<u64>, round: u64, name: String) {
        self.push.watch.lock().unwrap().insert(id.to_string(), Watch { local, fix, round, name });
    }

    pub(super) fn push_unwatch(&self, id: &str) {
        self.push.watch.lock().unwrap().remove(id);
        self.digest_untitle(id);
    }

    /// A IA terminou (`ok`) ou falhou. A rodada separa os fins da mesma tarefa (ajustes,
    /// mensagens); sem `round`, vale a anotada no começo.
    pub(super) fn push_ai(&self, id: &str, ok: bool, round: Option<u64>) -> Option<std::thread::JoinHandle<()>> {
        let Watch { local, fix, round: started, name } = self.push.watch.lock().unwrap().get(id).cloned()?;
        let round = round.unwrap_or(started);
        // Anotado para o resumo do dia mesmo com os avisos desligados.
        self.digest_ai_end(id, round, local, ok, fix);
        let title = match (fix, ok) {
            (Some(_), true) => ts!("Correção do PR pronta para revisar", "PR fix ready for review"),
            (Some(_), false) => ts!("A correção do PR falhou", "The PR fix failed"),
            (None, true) => ts!("IA concluída", "AI finished"),
            (None, false) => ts!("IA falhou", "AI failed"),
        };
        let link = match fix {
            Some(n) => self.project_link(local, &format!("/pr/{n}/resumo")),
            None => self.project_link(local, ""),
        };
        let notice = Notice { kind: Kind::Ia, title: title.into(), project: Some(name), tag: format!("ia-{id}"), link, only: None };
        self.notify(notice, Some((format!("ia:{id}:{round}:{ok}"), FOREVER)))
    }

    /// Uma aprovação está esperando no celular.
    pub(super) fn push_approval(&self, local: i64, name: &str) -> Option<std::thread::JoinHandle<()>> {
        let notice = Notice { kind: Kind::Aprovacao, title: ts!("Aprovação esperando", "Approval waiting").into(), project: Some(name.into()), tag: format!("aprovacao-{local}"), link: self.project_link(local, ""), only: None };
        self.notify(notice, Some((format!("aprovacao:{local}"), APPROVAL_EVERY)))
    }

    /// O Acesso total expirou, foi desligado ou alguém apertou "Parar tudo".
    pub(super) fn push_full(&self, title: &str) -> Option<std::thread::JoinHandle<()>> {
        let notice = Notice { kind: Kind::AcessoTotal, title: title.into(), project: None, tag: "acesso-total".into(), link: "#/".into(), only: None };
        self.notify(notice, Some((format!("acesso:{title}"), 60)))
    }

    /// PRs que pedem a sua revisão: avisa só os novos. Na primeira vez de cada projeto, só anota
    /// (ligar os avisos não dispara um aviso por PR antigo). O que já foi avisado fica no disco.
    pub(super) fn push_review_requests(&self, local: i64, name: &str, numbers: &[u64]) -> Vec<std::thread::JoinHandle<()>> {
        if !self.config().push {
            return Vec::new();
        }
        let path = self.push_seen_path();
        let mut seen: BTreeMap<String, BTreeSet<u64>> = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let now: BTreeSet<u64> = numbers.iter().copied().filter(|n| (1..=u64::from(u32::MAX)).contains(n)).take(200).collect();
        let key = local.to_string();
        let first = !seen.contains_key(&key);
        let new: Vec<u64> = if first { Vec::new() } else { now.difference(&seen[&key]).copied().collect() };
        // Saiu da lista (revisado, fechado): se pedirem de novo, avisa de novo.
        seen.insert(key, now);
        let _ = ai::write_atomic(&path, &serde_json::to_string(&seen).unwrap_or_default());
        new.into_iter()
            .take(5)
            .filter_map(|n| {
                let notice = Notice { kind: Kind::PrRevisao, title: ts!("PR pede sua revisão", "PR asks for your review").into(), project: Some(name.into()), tag: format!("pr-{local}-{n}"), link: self.project_link(local, &format!("/pr/{n}/resumo")), only: None };
                self.notify(notice, Some((format!("pr:{local}:{n}"), 3600)))
            })
            .collect()
    }

    /// Esquece o que foi avisado (ao sair da conta).
    pub(super) fn push_forget(&self) {
        let _ = std::fs::remove_file(self.push_seen_path());
        self.push.sent.lock().unwrap().clear();
        *self.push.published.lock().unwrap() = false;
        *self.push.devices.lock().unwrap() = None;
    }

    /// Apaga do servidor as assinaturas feitas com a chave deste computador (ao sair da conta ou
    /// trocar de projeto). As de outros computadores da mesma conta ficam.
    pub(super) fn push_drop_devices(&self) -> Result<(), String> {
        let public = self.vapid()?.public_b64();
        self.rest("DELETE", &format!("push_subscriptions?server_key=eq.{public}"), Value::Null).map(|_| ())
    }

    pub(super) fn push_delete_key(&self) -> Result<(), String> {
        self.secrets.delete(VAPID)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};

    const SUB: &str = "11111111-2222-3333-4444-555555555555";
    const SUB2: &str = "22222222-2222-3333-4444-555555555555";
    const PROJ: &str = "33333333-2222-3333-4444-555555555555";
    /// Chaves do aparelho do RFC 8291 (a privada serve para o teste decifrar o que chegou).
    const UA_PUBLIC: &str = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
    const UA_PRIVATE: &str = "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94";
    const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";

    type Seen = Arc<Mutex<Vec<(String, Vec<(String, String)>, Vec<u8>)>>>;

    /// Um servidor só para os dois papéis: Supabase (`/rest/v1/...`) e serviço de push (`/push/...`).
    /// `status` é o que o "serviço de push" responde a cada aparelho.
    fn server(subs: impl Fn(&str) -> String + Send + Sync + 'static, status: impl Fn(&str) -> u16 + Send + Sync + 'static) -> (String, Seen) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen: Seen = Default::default();
        let log = seen.clone();
        let (subs, status) = (Arc::new(subs), Arc::new(status));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut headers = Vec::new();
                let mut length = 0;
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    let (k, v) = h.trim().split_once(':').unwrap();
                    let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_string());
                    if k == "content-length" {
                        length = v.parse().unwrap();
                    }
                    headers.push((k, v));
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let line = first.trim().to_string();
                let (code, reply) = if line.contains("/push/") {
                    (status(&line), String::new())
                } else if line.starts_with("GET /rest/v1/push_subscriptions") {
                    (200, subs(&line))
                } else {
                    (200, "[]".to_string())
                };
                log.lock().unwrap().push((line, headers, body));
                let _ = write!(stream, "HTTP/1.1 {code} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
            }
        });
        (base, seen)
    }

    fn remote(base: String, name: &str) -> Remote {
        let dir = std::env::temp_dir().join(format!("sheepdesk-push-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let remote = Remote {
            path: dir.join("remote.json"),
            config: Arc::new(Mutex::new(Config { server: Some(Server::test(base)), enabled: true, push: true, machine_id: "m1".into(), projects: BTreeMap::from([(7, PROJ.to_string())]), ..Default::default() })),
            session: Arc::new(Mutex::new(Session { access: "t".into(), valid_until: Some(Instant::now() + Duration::from_secs(600)) })),
            error: Default::default(),
            secrets: crate::secrets::Secrets::new("dev.sheepdesk.test".into(), dir),
            busy: Default::default(),
            in_flight: Default::default(),
            full: Default::default(),
            pr: Default::default(),
            push: Default::default(),
            digest: Default::default(),
            work: Default::default(),
            schema: Default::default(),
            mfa: Default::default(),
            epoch: Default::default(),
            pin: None,
        };
        remote
    }

    fn subscription(id: &str, base: &str, key: &str, prefs: Value) -> Value {
        json!({ "id": id, "endpoint": format!("{base}/push/{id}"), "p256dh": UA_PUBLIC, "auth": AUTH, "server_key": key, "prefs": prefs })
    }

    fn pushes(seen: &Seen) -> Vec<(String, Vec<(String, String)>, Vec<u8>)> {
        seen.lock().unwrap().iter().filter(|(l, _, _)| l.contains("/push/")).cloned().collect()
    }

    fn header<'a>(h: &'a [(String, String)], k: &str) -> &'a str {
        h.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str()).unwrap_or("")
    }

    fn decrypt(body: &[u8]) -> Value {
        let plain = webpush::tests::decrypt(body, &webpush::b64url_decode(UA_PRIVATE).unwrap(), &webpush::b64url_decode(AUTH).unwrap()).unwrap();
        serde_json::from_slice(&plain).unwrap()
    }

    /// Monta o servidor com assinaturas que dependem da chave pública deste computador.
    fn setup(name: &str, prefs: Value, status: impl Fn(&str) -> u16 + Send + Sync + 'static) -> (Remote, Seen) {
        let key: Arc<Mutex<String>> = Default::default();
        let base_cell: Arc<Mutex<String>> = Default::default();
        let (k, b) = (key.clone(), base_cell.clone());
        let (base, seen) = server(
            move |_| {
                let (k, b) = (k.lock().unwrap().clone(), b.lock().unwrap().clone());
                json!([subscription(SUB, &b, &k, prefs.clone()), subscription(SUB2, &b, &format!("B{}", "x".repeat(86)), json!({}))]).to_string()
            },
            status,
        );
        *base_cell.lock().unwrap() = base.clone();
        let remote = remote(base, name);
        *key.lock().unwrap() = remote.vapid().unwrap().public_b64();
        (remote, seen)
    }

    #[test]
    fn aviso_chega_cifrado_generico_e_com_vapid() {
        let (remote, seen) = setup("chega", json!({}), |_| 201);
        remote.push_watch("44444444-2222-3333-4444-555555555555", 7, Some(128), 1, "loja-api".into());
        remote.push_ai("44444444-2222-3333-4444-555555555555", true, None).unwrap_or_else(|| panic!()).join().unwrap();
        let sent = pushes(&seen);
        assert_eq!(sent.len(), 1, "só a assinatura com a chave deste computador");
        let (line, headers, body) = &sent[0];
        assert!(line.contains(SUB));
        assert_eq!(header(headers, "content-encoding"), "aes128gcm");
        assert_eq!(header(headers, "ttl"), TTL.to_string());
        assert!(header(headers, "authorization").starts_with("vapid t=") && header(headers, "authorization").contains(&format!("k={}", remote.vapid().unwrap().public_b64())));
        assert!(!body.windows(8).any(|w| w == b"loja-api"), "o corpo vai cifrado");
        let payload = decrypt(body);
        assert_eq!(payload["title"], "Correção do PR pronta para revisar");
        assert_eq!(payload["body"], "loja-api");
        assert_eq!(payload["url"], format!("#/p/{PROJ}/pr/128/resumo"));
        assert_eq!(payload.as_object().unwrap().len(), 4, "só título, projeto, etiqueta e link: {payload}");
        let all: Vec<String> = seen.lock().unwrap().iter().map(|(l, _, b)| format!("{l} {}", String::from_utf8_lossy(b))).collect();
        assert!(all.iter().any(|l| l.starts_with("PATCH /rest/v1/push_subscriptions?id=in.(") && l.contains("last_ok_at")), "{all:?}");
        let audit = std::fs::read_to_string(remote.audit_file()).unwrap();
        assert!(audit.contains("\tloja-api\taviso\tIA\tenviado a 1 aparelho(s)\tcomputador"), "{audit}");
        // A chave privada não vai a lugar nenhum: nem ao servidor, nem à auditoria.
        let private = remote.vapid().unwrap().private_b64();
        assert!(!all.iter().any(|l| l.contains(&private)) && !audit.contains(&private));
    }

    #[test]
    fn nao_repete_respeita_preferencias_e_o_teto() {
        let (remote, seen) = setup("dedupe", json!({ "aprovacao": false }), |_| 201);
        remote.push_watch("55555555-2222-3333-4444-555555555555", 7, None, 1, "p".into());
        remote.push_ai("55555555-2222-3333-4444-555555555555", true, None).unwrap().join().unwrap();
        assert!(remote.push_ai("55555555-2222-3333-4444-555555555555", true, None).is_none(), "o mesmo fim não avisa duas vezes");
        remote.push_ai("55555555-2222-3333-4444-555555555555", true, Some(2)).unwrap().join().unwrap();
        assert_eq!(pushes(&seen).len(), 2, "um ajuste novo avisa de novo");
        // Tarefa que este processo não acompanha (outro app, reinício) não avisa.
        assert!(remote.push_ai("66666666-2222-3333-4444-555555555555", true, None).is_none());
        // Aprovação desligada no aparelho: nada sai; e várias seguidas viram uma só.
        remote.push_approval(7, "p").unwrap().join().unwrap();
        assert!(remote.push_approval(7, "p").is_none());
        assert_eq!(pushes(&seen).len(), 2);
        // Teto por hora.
        for i in 0..40 {
            if let Some(t) = remote.push_full(&format!("t{i}")) {
                t.join().unwrap();
            }
        }
        assert!(pushes(&seen).len() <= HOUR_MAX, "{}", pushes(&seen).len());
        assert!(std::fs::read_to_string(remote.audit_file()).unwrap().contains("limite por hora"));
        // Desligado no computador: nada.
        remote.config.lock().unwrap().push = false;
        remote.push.recent.lock().unwrap().clear();
        assert!(remote.push_full("desligado").is_none());
    }

    #[test]
    fn execucao_avisa_o_fim_e_a_espera_so_com_a_chave_ligada() {
        let (remote, seen) = setup("execucao", json!({}), |_| 201);
        let run = crate::harness::Run { project_id: 7, ..crate::harness::sample_run() };
        assert!(remote.run_news(&run, "done", "loja").is_none(), "sem a chave do projeto, nada sai");
        remote.config.lock().unwrap().work.insert(7);
        for quiet in ["running", "phase", "stopped", "interrupted"] {
            assert!(remote.run_news(&run, quiet, "loja").is_none(), "{quiet}");
        }
        remote.run_news(&run, "waiting", "loja").unwrap().join().unwrap();
        assert!(remote.run_news(&run, "waiting", "loja").is_none(), "a espera não repete");
        remote.run_news(&run, "done", "loja").unwrap().join().unwrap();
        let sent = pushes(&seen);
        assert_eq!(sent.len(), 2);
        remote.ask_news(7, "ai-1-2", 5, "loja").unwrap().join().unwrap();
        assert!(remote.ask_news(7, "ai-1-2", 5, "loja").is_none(), "a mesma pergunta avisa uma vez");
        assert_eq!(decrypt(&pushes(&seen)[2].2)["url"], format!("#/p/{PROJ}/trabalho/ai-1-2/resumo"));
        let last = decrypt(&sent[1].2);
        assert_eq!((last["title"].as_str(), last["body"].as_str()), (Some("Execução das fases concluída"), Some("loja")));
        assert_eq!(last["url"], format!("#/p/{PROJ}/trabalhos"));
    }

    #[test]
    fn assinatura_morta_sai_da_lista() {
        let (remote, seen) = setup("morta", json!({}), |_| 410);
        let t = remote.push_full("Acesso total expirou").unwrap();
        t.join().unwrap();
        let all: Vec<String> = seen.lock().unwrap().iter().map(|(l, _, _)| l.clone()).collect();
        assert!(all.iter().any(|l| l.starts_with(&format!("DELETE /rest/v1/push_subscriptions?id=eq.{SUB}"))), "{all:?}");
        assert!(std::fs::read_to_string(remote.audit_file()).unwrap().contains("1 removido(s)"));
    }

    #[test]
    fn revisao_de_pr_so_os_novos_e_sem_repetir() {
        let (remote, seen) = setup("revisao", json!({}), |_| 201);
        assert!(remote.push_review_requests(7, "p", &[3, 4]).is_empty(), "primeira vez: só anota");
        for t in remote.push_review_requests(7, "p", &[3, 4, 9]) {
            t.join().unwrap();
        }
        assert!(remote.push_review_requests(7, "p", &[3, 4, 9]).is_empty(), "nada novo");
        let sent = pushes(&seen);
        assert_eq!(sent.len(), 1);
        assert_eq!(decrypt(&sent[0].2)["url"], format!("#/p/{PROJ}/pr/9/resumo"));
        // Reiniciar o app (memória limpa) não avisa de novo o que está no disco.
        remote.push.sent.lock().unwrap().clear();
        assert!(remote.push_review_requests(7, "p", &[3, 4, 9]).is_empty());
    }

    #[test]
    fn teste_pedido_pelo_celular_vai_so_para_aquele_aparelho() {
        let key: Arc<Mutex<String>> = Default::default();
        let base_cell: Arc<Mutex<String>> = Default::default();
        let (k, b) = (key.clone(), base_cell.clone());
        let (base, seen) = server(
            move |line| {
                let (k, b) = (k.lock().unwrap().clone(), b.lock().unwrap().clone());
                let mut one = subscription(SUB, &b, &k, json!({}));
                let mut two = subscription("77777777-2222-3333-4444-555555555555", &b, &k, json!({}));
                if line.contains("test_requested_at") {
                    one["test_requested_at"] = json!("2026-12-17T10:00:00+00:00");
                    two["test_requested_at"] = json!("2026-12-17T09:00:00+00:00");
                    two["tested_at"] = json!("2026-12-17T09:00:01+00:00");
                }
                json!([one, two]).to_string()
            },
            |_| 201,
        );
        *base_cell.lock().unwrap() = base.clone();
        let remote = remote(base, "teste");
        *key.lock().unwrap() = remote.vapid().unwrap().public_b64();
        remote.push_beat().unwrap();
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(*remote.push.devices.lock().unwrap(), Some(2));
        let all: Vec<String> = seen.lock().unwrap().iter().map(|(l, _, b)| format!("{l} {}", String::from_utf8_lossy(b))).collect();
        assert!(all.iter().any(|l| l.starts_with("POST /rest/v1/push_config") && l.contains("vapid_public_key") && !l.contains(&remote.vapid().unwrap().private_b64())), "só a pública vai ao servidor: {all:?}");
        let sent = pushes(&seen);
        assert_eq!(sent.len(), 1, "só o aparelho que pediu e ainda não recebeu");
        assert!(sent[0].0.contains(SUB));
        assert_eq!(decrypt(&sent[0].2)["title"], "Teste do SheepDesk");
    }

    #[test]
    fn links_so_para_telas_do_app() {
        for ok in ["#/", "#/resumo", &format!("#/p/{PROJ}"), &format!("#/p/{PROJ}/pr/12/resumo"), &format!("#/p/{PROJ}/tarefas/andamento"), &format!("#/p/{PROJ}/prs"), &format!("#/p/{PROJ}/trabalho/ai-1-2/resumo")] {
            assert!(valid_link(ok), "{ok}");
        }
        for bad in ["", "#/resumo/x", "https://evil.com", "javascript:alert(1)", "#/p/x/pr/1/resumo", &format!("#/p/{PROJ}/pr/0/resumo"), &format!("#/p/{PROJ}/pr/1/<b>"), &format!("#/p/{PROJ}/../x"), &format!("#/p/{PROJ}/trabalho/<b>/resumo"), "//evil.com"] {
            assert!(!valid_link(bad), "{bad}");
        }
    }
}
