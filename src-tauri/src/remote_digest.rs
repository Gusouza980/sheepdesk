//! O resumo do dia no celular: o que vai para o servidor, os pedidos de atualização e o aviso
//! no horário escolhido.
//!
//! Só sai daqui o que as permissões de cada projeto já liberam (PRs, tarefas, Git, IA), conferidas
//! na hora de enviar e de novo depois. O aviso leva só contagens: nem título, nem projeto, nem
//! branch. Submódulo de `remote`: usa o login, os avisos e o registro de auditoria de lá.

use super::*;
use crate::digest::{self, AiEnd, Clock, Digest, Item, Kind, Prefs, Section, Source, Target};

/// A versão do banco em que a tabela `daily_digests` apareceu.
const NEEDS: u32 = 13;
/// Itens de cada bloco que vão ao celular.
const PHONE_MAX: usize = 40;
/// Teto do banco para o conteúdo (com folga).
const CONTENT_MAX: usize = 240_000;
/// Falhou por falta de internet: tenta de novo a cada 5 minutos, por até 2 horas.
const RETRY_SECS: u64 = 300;
const RETRIES: u32 = 24;
/// Os fins da IA ficam anotados por 3 dias (o resumo olha até ontem).
const ENDED_KEEP: i64 = 3 * 86_400;
const ENDED_MAX: usize = 200;

/// O que falta (ou não) para o aviso chegar, para a tela do computador.
#[derive(Serialize)]
pub struct DigestPhone {
    /// Conta conectada e pedidos aceitos.
    connected: bool,
    /// "Avisos no celular" ligado neste computador.
    push: bool,
    devices: Option<usize>,
    /// O banco do usuário já tem a tabela do resumo. Vazio: ainda não sabemos.
    ready: Option<bool>,
}

#[derive(Clone, Default)]
pub(super) struct State {
    /// Um resumo por vez.
    running: Arc<Mutex<bool>>,
    /// Aprovações esperando: id -> projeto e desde quando.
    waiting: Arc<Mutex<BTreeMap<String, (i64, i64)>>>,
    /// Do que trata cada trabalho da IA em andamento.
    titles: Arc<Mutex<BTreeMap<String, String>>>,
    /// Tentativas do aviso de hoje, e quando tentar de novo.
    retry: Arc<Mutex<(u32, u64)>>,
    /// O último parágrafo da IA que foi ao celular, e do que ele depende.
    intro: Arc<Mutex<Option<(String, String)>>>,
    /// Trava do arquivo dos fins da IA.
    file: Arc<Mutex<()>>,
}

/// O que o celular pode ver de um projeto.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Scope {
    uuid: String,
    /// PRs e tarefas andam juntos (a mesma chave libera os dois).
    pr: bool,
    git: bool,
    ai: bool,
}

/// As permissões de agora. Um projeto que não está liberado nem aparece.
fn scopes(config: &Config) -> BTreeMap<i64, Scope> {
    config
        .projects
        .iter()
        .map(|(id, uuid)| (*id, Scope { uuid: uuid.clone(), pr: config.pr.contains(id), git: config.git.contains(id), ai: config.ai.contains(id) }))
        .collect()
}

/// Do que o parágrafo da IA depende: o dia e as permissões. Um escrito com mais acesso não é
/// reaproveitado com menos.
fn intro_key(d: &Digest, scopes: &BTreeMap<i64, Scope>) -> String {
    let list: Vec<String> = scopes.values().map(|s| format!("{}{}{}{}", s.uuid.chars().take(8).collect::<String>(), s.pr as u8, s.git as u8, s.ai as u8)).collect();
    format!("{} {}", d.day, list.join(","))
}

/// Este item pode ir ao celular?
fn allowed(kind: Kind, s: &Scope) -> bool {
    match kind {
        Kind::Review | Kind::PullBlocked | Kind::Merged | Kind::TaskOverdue | Kind::TaskToday => s.pr,
        Kind::Approval | Kind::AiDone | Kind::AiFailed => s.ai,
        Kind::Commits | Kind::Dirty | Kind::Unpushed | Kind::Behind => s.git,
    }
}

/// O resumo só com o que está liberado, ainda com os números locais.
pub(super) fn trim(d: &Digest, scopes: &BTreeMap<i64, Scope>) -> Digest {
    let section = |s: &Section| {
        let kept: Vec<Item> = s
            .items
            .iter()
            .filter(|i| scopes.get(&i.project).is_some_and(|s| allowed(i.kind, s)))
            .cloned()
            .map(|mut i| {
                let scope = &scopes[&i.project];
                // Quem escreveu e o assunto dos commits só com os PRs liberados: o Git sozinho
                // libera a branch e as contagens.
                if i.kind == Kind::Commits && !scope.pr {
                    i.detail.clear();
                    i.lines.clear();
                }
                // Sem os PRs, a correção da IA leva ao projeto, não ao PR.
                if matches!(i.target, Target::Pull { .. }) && !scope.pr {
                    i.target = Target::Project;
                    i.detail = if i.kind == Kind::AiDone { ts!("A IA terminou", "The AI finished").into() } else { ts!("A IA falhou", "The AI failed").into() };
                }
                i
            })
            .collect();
        let total = kept.len();
        let mut kept = Section { items: kept, total };
        kept.items.truncate(PHONE_MAX);
        kept
    };
    let pr = |id: &i64| scopes.get(id).is_some_and(|s| s.pr);
    let git = |id: &i64| scopes.get(id).is_some_and(|s| s.git);
    let mut out = d.clone();
    out.need = section(&d.need);
    out.happened = section(&d.happened);
    out.remember = section(&d.remember);
    out.yesterday.commits.retain(|c| git(&c.project));
    for c in &mut out.yesterday.commits {
        if !pr(&c.project) {
            c.subjects.clear();
        }
    }
    out.yesterday.tasks.retain(|t| pr(&t.project));
    out.yesterday.tasks.truncate(PHONE_MAX);
    out.yesterday.seconds = d.yesterday.tasks.iter().filter(|t| pr(&t.project)).map(|t| t.seconds).sum();
    out.fetched.retain(|f| git(&f.project));
    out.missing.retain(|m| if m.source == Source::Pulls { pr(&m.project) } else { git(&m.project) });
    for m in &mut out.missing {
        // A mensagem original pode trazer endereço ou texto de fora.
        m.detail.clear();
    }
    out.projects = scopes.len();
    out
}

/// O JSON que vai para o servidor: ids do Supabase no lugar dos locais e segredos cobertos.
fn content(d: &Digest, scopes: &BTreeMap<i64, Scope>, prefs: &Prefs, push: bool) -> Value {
    let mut v = serde_json::to_value(d).unwrap_or(Value::Null);
    fn walk(v: &mut Value, scopes: &BTreeMap<i64, Scope>) {
        match v {
            Value::String(s) => *s = full::redact(s),
            Value::Array(list) => list.iter_mut().for_each(|x| walk(x, scopes)),
            Value::Object(map) => {
                for (key, x) in map.iter_mut() {
                    if key == "project" {
                        *x = x.as_i64().and_then(|id| scopes.get(&id)).map_or(Value::Null, |s| json!(s.uuid));
                    } else {
                        walk(x, scopes);
                    }
                }
            }
            _ => {}
        }
    }
    walk(&mut v, scopes);
    let lacking = |test: fn(&Scope) -> bool| scopes.values().filter(|s| !test(s)).count();
    v["locked"] = json!({ "pr": lacking(|s| s.pr), "git": lacking(|s| s.git) });
    v["notice"] = if push && prefs.push { json!(prefs.push_at) } else { Value::Null };
    v
}

/// O texto do aviso: só contagens.
pub(super) fn notice_body(d: &Digest) -> String {
    let part = |n: usize, one: &str, many: &str| (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }));
    let parts: Vec<String> = [
        part(d.need.total, ts!("espera você", "waiting for you"), ts!("esperam você", "waiting for you")),
        part(d.happened.total, ts!("novidade", "update"), ts!("novidades", "updates")),
        part(d.remember.total, ts!("lembrete", "reminder"), ts!("lembretes", "reminders")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() { ts!("Nada esperando você.", "Nothing waiting for you.").into() } else { parts.join(" · ") }
}

/// O que o resumo precisa do app. Nos testes, um de mentira.
pub(super) trait DigestHost: Clone + Send + 'static {
    fn clock(&self) -> Result<Clock, String>;
    fn prefs(&self) -> Prefs;
    fn collect(&self) -> Result<Digest, String>;
    /// O parágrafo da IA para o celular, só com o que o celular pode ver. `None`: desligado.
    fn intro(&self, digest: &Digest, key: &str) -> Result<Option<String>, String>;
    fn last_sent(&self) -> Option<i64>;
    fn mark_sent(&self, day_no: i64) -> Result<(), String>;
}

impl DigestHost for App {
    fn clock(&self) -> Result<Clock, String> {
        Clock::now()
    }
    fn prefs(&self) -> Prefs {
        digest::prefs(&self.db.lock().unwrap())
    }
    fn collect(&self) -> Result<Digest, String> {
        digest::collect(self, true)
    }
    fn intro(&self, d: &Digest, key: &str) -> Result<Option<String>, String> {
        digest::intro(self, d, "celular", key, false)
    }
    fn last_sent(&self) -> Option<i64> {
        digest::last_sent(&self.db.lock().unwrap())
    }
    fn mark_sent(&self, day_no: i64) -> Result<(), String> {
        digest::mark_sent(&self.db.lock().unwrap(), day_no)
    }
}

impl Remote {
    /// O banco do usuário já tem a tabela do resumo?
    fn digest_ready(&self) -> Option<bool> {
        match self.schema.lock().unwrap().0 {
            server::Schema::Unknown | server::Schema::Installed => None,
            server::Schema::Missing => Some(false),
            server::Schema::Outdated(v) => Some(v >= NEEDS),
            server::Schema::Current | server::Schema::Newer(_) => Some(true),
        }
    }

    pub(crate) fn digest_phone(&self) -> DigestPhone {
        let config = self.config();
        DigestPhone {
            connected: config.enabled && !config.machine_id.is_empty(),
            push: config.push,
            devices: *self.push.devices.lock().unwrap(),
            ready: self.digest_ready(),
        }
    }

    // ---------------------------------------------------------------- o que a IA fez

    fn ended_path(&self) -> PathBuf {
        self.path.parent().map(|p| p.join("ai-ended.json")).unwrap_or_else(|| PathBuf::from("ai-ended.json"))
    }

    fn ended_change(&self, change: impl FnOnce(&mut Vec<AiEnd>)) {
        let _one = self.digest.file.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = self.ai_ended();
        change(&mut list);
        let old = full::now() as i64 - ENDED_KEEP;
        list.retain(|e| e.at >= old);
        let skip = list.len().saturating_sub(ENDED_MAX);
        list.drain(..skip);
        let _ = ai::write_atomic(&self.ended_path(), &serde_json::to_string(&list).unwrap_or_default());
    }

    /// Tarefas da IA pedidas pelo celular que terminaram há pouco.
    pub(crate) fn ai_ended(&self) -> Vec<AiEnd> {
        std::fs::read_to_string(self.ended_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Do que trata o trabalho que começou: a primeira linha do pedido.
    pub(super) fn digest_title(&self, id: &str, prompt: &str) {
        let first = prompt.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        self.digest.titles.lock().unwrap().insert(id.to_string(), digest::cut(&full::redact(first), 160));
    }

    pub(super) fn digest_untitle(&self, id: &str) {
        self.digest.titles.lock().unwrap().remove(id);
    }

    /// A IA terminou ou falhou: fica anotado aqui, com ou sem aviso no celular.
    pub(super) fn digest_ai_end(&self, id: &str, round: u64, project: i64, ok: bool, pull: Option<u64>) {
        let key = format!("{id}:{round}:{ok}");
        let title = self.digest.titles.lock().unwrap().get(id).cloned().filter(|t| !t.is_empty()).unwrap_or_else(|| ts!("Pedido feito pelo celular", "Request made from the phone").into());
        self.ended_change(|list| {
            if !list.iter().any(|e| e.key == key) {
                list.push(AiEnd { key, project, ok, title, pull, desktop: false, at: full::now() as i64 });
            }
        });
    }

    /// Um projeto saiu do app: o número dele pode ser reaproveitado por outro.
    pub(crate) fn digest_forget_project(&self, project: i64) {
        if self.ai_ended().iter().any(|e| e.project == project) {
            self.ended_change(|list| list.retain(|e| e.project != project));
        }
    }

    pub(super) fn digest_wait(&self, id: &str, project: i64) {
        self.digest.waiting.lock().unwrap().insert(id.to_string(), (project, full::now() as i64));
    }

    pub(super) fn digest_answered(&self, id: &str) {
        self.digest.waiting.lock().unwrap().remove(id);
    }

    pub(crate) fn approvals_waiting(&self) -> Vec<(i64, i64)> {
        self.digest.waiting.lock().unwrap().values().copied().collect()
    }

    // ---------------------------------------------------------------- servidor

    /// Tira o resumo do servidor (uma permissão foi desligada, por exemplo).
    pub(super) fn digest_clear(&self) {
        if self.digest_ready() == Some(true) {
            let machine = self.config().machine_id;
            let _ = self.rest("DELETE", &format!("daily_digests?machine_id=eq.{machine}"), Value::Null);
        }
    }

    pub(super) fn digest_forget(&self) {
        let _ = std::fs::remove_file(self.ended_path());
        self.digest.titles.lock().unwrap().clear();
        *self.digest.intro.lock().unwrap() = None;
        *self.digest.retry.lock().unwrap() = (0, 0);
    }

    fn digest_put(&self, mut body: Value) -> Result<(), String> {
        body["machine_id"] = json!(self.config().machine_id);
        body["generated_at"] = json!(ai::iso_at(full::now()));
        self.rest_with("POST", "daily_digests?on_conflict=machine_id", body, "resolution=merge-duplicates,return=minimal").map(|_| ())
    }

    /// Monta o resumo com o que está liberado agora e grava no servidor. Devolve o que foi, com as
    /// permissões que valeram.
    fn digest_publish<H: DigestHost>(&self, host: &H) -> Result<(Digest, BTreeMap<i64, Scope>), String> {
        let digest = host.collect()?;
        let before = scopes(&self.config());
        let view = trim(&digest, &before);
        // Já há um parágrafo da IA de hoje com estas permissões: continua valendo.
        let key = intro_key(&view, &before);
        let known = self.digest.intro.lock().unwrap().clone().filter(|(k, _)| *k == key && host.prefs().ai).map(|(_, text)| text);
        self.digest_send(host, &view, &before, known.as_deref())?;
        Ok((view, before))
    }

    /// Envia `view`, que foi cortada para `before`. Se as permissões mudaram no caminho, apaga.
    fn digest_send<H: DigestHost>(&self, host: &H, view: &Digest, before: &BTreeMap<i64, Scope>, intro: Option<&str>) -> Result<(), String> {
        const CHANGED_NOW: crate::i18n::Msg = msg!("As permissões mudaram agora mesmo. Tente de novo.", "The permissions have just changed. Try again.");
        let config = self.config();
        if scopes(&config) != *before || !config.enabled {
            return Err(CHANGED_NOW.into());
        }
        let mut value = content(view, before, &host.prefs(), config.push);
        for max in [20, 8] {
            if value.to_string().len() <= CONTENT_MAX {
                break;
            }
            for key in ["need", "happened", "remember"] {
                if let Some(items) = value[key]["items"].as_array_mut() {
                    items.truncate(max);
                }
            }
        }
        value["intro"] = json!(intro);
        self.digest_put(json!({ "content": value, "error": null }))?;
        if scopes(&self.config()) != *before {
            self.digest_clear();
            return Err(CHANGED_NOW.into());
        }
        Ok(())
    }

    /// Com a IA ligada, escreve o parágrafo e grava o resumo de novo com ele. Se não der, fica sem.
    /// Se as permissões mudaram enquanto a IA escrevia, `digest_send` recusa.
    fn digest_add_intro<H: DigestHost>(&self, host: &H, view: &Digest, before: &BTreeMap<i64, Scope>) {
        let key = intro_key(view, before);
        if let Ok(Some(text)) = host.intro(view, &key) {
            let new = (key, text);
            if self.digest.intro.lock().unwrap().as_ref() != Some(&new) && self.digest_send(host, view, before, Some(&new.1)).is_ok() {
                *self.digest.intro.lock().unwrap() = Some(new);
            }
        }
    }

    /// O aviso do dia: só contagens. Vale até a meia-noite. Devolve (enviados, removidos).
    fn push_digest(&self, view: &Digest, clock: &Clock) -> Result<(usize, usize), String> {
        let notice = push::Notice { kind: push::Kind::Resumo, title: ts!("Resumo do dia", "Daily summary").into(), project: Some(notice_body(view)), tag: "resumo-do-dia".into(), link: "#/resumo".into(), only: None };
        let ttl = (clock.tomorrow - full::now() as i64).clamp(60, 12 * 3600) as u32;
        let outcome = self.deliver(&notice, ttl);
        let what = match &outcome {
            Ok((0, _)) => ts!("nenhum aparelho", "no device").to_string(),
            Ok((sent, _)) => tr!("enviado a {sent} aparelho(s)", "sent to {sent} device(s)"),
            Err(e) => tr!("falhou: {}", "failed: {}", tail(e, 200)),
        };
        self.audit("-", ts!("aviso", "notification"), ts!("resumo do dia", "daily summary"), &what, here());
        outcome
    }

    /// A cada ciclo do laço: o aviso do horário e os pedidos do celular. Erros daqui não param o resto.
    pub(super) fn digest_cycle<H: DigestHost>(&self, host: &H) -> Option<std::thread::JoinHandle<()>> {
        if self.digest_ready() != Some(true) || *self.digest.running.lock().unwrap() {
            return None;
        }
        let clock = host.clock().ok()?;
        if self.digest_due(host, &clock) {
            // Anotado antes de enviar: se o app cair no meio, não envia duas vezes.
            host.mark_sent(clock.day_no).ok()?;
            return self.digest_thread(host, move |remote, host| remote.digest_daily(host, &clock));
        }
        let machine = self.config().machine_id;
        let rows = self.rest("GET", &format!("daily_digests?machine_id=eq.{machine}&select=requested_at,generated_at"), Value::Null).ok()?;
        let asked = rows[0]["requested_at"].as_str()?;
        if rows[0]["generated_at"].as_str().is_some_and(|done| done >= asked) {
            return None;
        }
        self.digest_thread(host, |remote, host| match remote.digest_publish(host) {
            Ok((view, scopes)) => remote.digest_add_intro(host, &view, &scopes),
            Err(e) => {
                let _ = remote.digest_put(json!({ "error": digest::cut(&full::redact(&without_credentials(&e)), 300) }));
            }
        })
    }

    fn digest_thread<H: DigestHost>(&self, host: &H, work: impl FnOnce(&Remote, &H) + Send + 'static) -> Option<std::thread::JoinHandle<()>> {
        *self.digest.running.lock().unwrap() = true;
        let (remote, host) = (self.pinned(), host.clone());
        Some(std::thread::spawn(move || {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&remote, &host)));
            *remote.digest.running.lock().unwrap() = false;
        }))
    }

    /// Está na hora, e há para quem enviar?
    fn digest_due<H: DigestHost>(&self, host: &H, clock: &Clock) -> bool {
        let prefs = host.prefs();
        // Sem saber quantos aparelhos há (logo depois de abrir), espera a próxima batida.
        let Some(devices) = *self.push.devices.lock().unwrap() else { return false };
        if !prefs.push || !self.config().push {
            return false;
        }
        let Some(last) = host.last_sent() else {
            // Primeira vez: o horário de hoje só vale se ainda não passou.
            let _ = host.mark_sent(digest::armed(clock, prefs.push_at, None));
            return false;
        };
        if !digest::due(clock, prefs.push_at, last) || full::now() < self.digest.retry.lock().unwrap().1 {
            return false;
        }
        if devices == 0 {
            // Ninguém para receber: o dia fica atendido (ativar o celular à tarde não traz o da manhã).
            let _ = host.mark_sent(clock.day_no);
            return false;
        }
        true
    }

    fn digest_daily<H: DigestHost>(&self, host: &H, clock: &Clock) {
        let sent = self.digest_publish(host).and_then(|out| self.push_digest(&out.0, clock).map(|_| out));
        let mut retry = self.digest.retry.lock().unwrap();
        match sent {
            Ok((view, scopes)) => {
                *retry = (0, 0);
                drop(retry);
                self.digest_add_intro(host, &view, &scopes);
            }
            // Nenhum aparelho recebeu: o dia volta a ficar pendente, com um intervalo.
            Err(_) if retry.0 < RETRIES => {
                *retry = (retry.0 + 1, full::now() + RETRY_SECS);
                let _ = host.mark_sent(clock.day_no - 1);
            }
            Err(_) => *retry = (0, 0),
        }
    }
}

#[cfg(test)]
#[path = "remote_digest_tests.rs"]
mod tests;
