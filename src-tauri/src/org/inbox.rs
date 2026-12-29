//! O que espera uma ação de quem usa este computador: a caixa "Para você".
//!
//! Aqui só se calcula, a partir do que já foi lido da organização, das filas de PR e do disco. Nada
//! é guardado no banco da organização: ninguém sabe o que está na caixa de outra pessoa.

use super::configs::News;
use super::envmodel;
use super::*;
use crate::agent_skills::pack;
use crate::forge_review::{Entry, Turn, Verdict};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Revisão pedida à pessoa ou ao time.
    Review,
    /// Nova rodada em um PR que ela já revisou.
    Again,
    /// Pediram mudanças no PR dela.
    Changes,
    /// O PR dela foi aprovado.
    Approved,
    Handoff,
    Reply,
    /// Uma versão de skill espera a decisão dela.
    SkillApproval,
    SkillUpdate,
    /// Algo do kit de um projeto que ela ligou falta aqui.
    Kit,
    /// O trabalho local dela mexe nos mesmos arquivos de um PR de outra pessoa.
    Collision,
    /// Alguém espera liberação para as configurações da equipe.
    ConfigRequest,
    /// Há configurações da equipe para um projeto que está neste computador.
    Config,
    /// Alguém saiu e conhecia valores das configurações.
    ConfigLeft,
    /// A equipe mudou a receita de Preparar ambiente que a pessoa já usou aqui.
    Recipe,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Item {
    pub kind: Kind,
    /// O que identifica cada novidade. Um item do kit junta várias.
    pub keys: Vec<String>,
    /// De que leitura veio: a primeira de cada uma não avisa.
    #[serde(skip)]
    pub source: String,
    /// O projeto da equipe. Vazio: não é de um projeto.
    pub project: String,
    pub project_name: String,
    pub title: String,
    /// A quem o item leva: número do PR, passagem ou versão.
    pub target: String,
    /// Quem está do outro lado. Vazio: não se aplica.
    pub who: String,
    /// Pedido à pessoa pelo nome, não ao time.
    pub direct: bool,
    /// 0 alguém está parado esperando, 1 vale fazer hoje, 2 quando puder.
    pub level: u8,
    /// Desde quando, como o serviço informa. Vazio: não se sabe.
    pub since: String,
}

/// O que as caixas de cada fonte trazem, e quais foram lidas.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub items: Vec<Item>,
    pub sources: Vec<String>,
}

impl Found {
    pub fn add(&mut self, source: String, items: Vec<Item>) {
        self.sources.push(source);
        self.items.extend(items);
    }

    /// Por urgência; dentro dela, o pedido direto e quem espera há mais tempo.
    pub fn sort(&mut self) {
        self.items.sort_by(|a, b| (a.level, !a.direct, a.since.is_empty(), &a.since, &a.keys).cmp(&(b.level, !b.direct, b.since.is_empty(), &b.since, &b.keys)));
    }
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// Escrito por outra pessoa: em uma linha e sem caracteres escondidos.
fn plain(title: &str) -> String {
    pack::visible(&title.split_whitespace().collect::<Vec<_>>().join(" ")).0
}

/// Quem respondeu cada passagem aberta e quando, sem o texto. `rows` vem da mais nova para a mais antiga.
pub fn talk(work: &Value, rows: &[Value]) -> Value {
    let mut out = serde_json::Map::new();
    for h in list(&work["handoffs"]).filter(|h| h["closed_at"].is_null()) {
        let mut mine = rows.iter().filter(|r| r["handoff_id"] == h["id"]);
        let Some(last) = mine.next() else { continue };
        let mut authors = vec![text(&last["author_id"]).to_string()];
        for r in mine {
            let author = text(&r["author_id"]);
            if !authors.iter().any(|a| a == author) {
                authors.push(author.into());
            }
        }
        out.insert(text(&h["id"]).into(), json!({ "at": last["at"], "authors": authors }));
    }
    Value::Object(out)
}

/// Os PRs abertos de um projeto. `sent`: o commit do último review enviado por aqui.
pub fn pulls(project: &TeamProject, entries: &[Entry], claims: &Value, me: &str, sent: &[(u64, String)]) -> Vec<Item> {
    entries.iter().filter_map(|e| pull(project, e, claims, me, sent)).collect()
}

fn pull(project: &TeamProject, e: &Entry, claims: &Value, me: &str, sent: &[(u64, String)]) -> Option<Item> {
    let item = |kind, name: &str, stamp: &str, level, who: &str, direct| Item {
        kind,
        keys: vec![format!("{name}:{}:{}:{stamp}", project.id, e.number)],
        source: format!("pr:{}", project.id),
        project: project.id.clone(),
        project_name: project.name.clone(),
        title: plain(&e.title),
        target: e.number.to_string(),
        who: plain(who),
        direct,
        level,
        since: e.since.clone(),
    };
    if e.mine {
        let of = |v: Verdict| e.opinions.iter().filter(move |o| o.verdict == v);
        return match e.turn {
            Turn::Changes => of(Verdict::Changes).last().map(|o| item(Kind::Changes, "changes", &o.at, 1, &o.author, true)),
            // A primeira aprovação: uma segunda não é novidade.
            Turn::Approved => of(Verdict::Approve).next().map(|o| item(Kind::Approved, "approved", &o.at, 1, &o.author, true)),
            _ => None,
        };
    }
    if e.turn == Turn::Draft {
        return None;
    }
    let yours = e.yours.as_ref();
    // Sem o commit do veredito não dá para dizer que o PR andou.
    let current = yours.is_some_and(|o| o.sha.is_empty() || o.sha == e.head_sha);
    let asked_again = e.requested && current;
    // Já revisou este commit, e ninguém pediu de novo depois.
    let done = current || sent.iter().any(|(n, sha)| *n == e.number && *sha == e.head_sha);
    if done && !asked_again {
        return None;
    }
    if let Some(o) = yours {
        // Uma rodada por veredito: vários commits seguidos são a mesma.
        let back = e.requested || (e.turn == Turn::Again && o.verdict == Verdict::Changes) || (e.turn == Turn::Waiting && o.verdict == Verdict::Comment);
        return back.then(|| item(Kind::Again, "again", &o.at, 0, &e.author, true));
    }
    if e.requested {
        return Some(item(Kind::Review, "review", "", 0, &e.author, true));
    }
    // Do time: quem pode revisar, enquanto ninguém deu um veredito nem disse que está revisando.
    let allowed = project.policy.can_review && (project.policy.reviewers != "codeowners" || e.owner == Some(true));
    let taken = list(claims).any(|c| c["project_id"] == project.id.as_str() && c["number"] == e.number && c["user_id"] != me);
    (e.turn == Turn::Waiting && allowed && !taken).then(|| item(Kind::Review, "review", "", 1, &e.author, false))
}

/// Passagens e versões de skill: o que vem do banco da organização.
pub fn shared(snapshot: &Value, me: &str) -> Vec<Item> {
    let name_of = |id: &Value| list(&snapshot["projects"]).find(|p| p["id"] == *id).map(|p| text(&p["name"]).to_string()).unwrap_or_default();
    let person = |id: &str| list(&snapshot["members"]).find(|m| m["user_id"] == id).map(|m| plain(text(&m["name"]))).unwrap_or_default();
    let mut out = Vec::new();
    for h in list(&snapshot["work"]["handoffs"]).filter(|h| h["closed_at"].is_null()) {
        let id = text(&h["id"]);
        let talk = &snapshot["work"]["talk"][id];
        let last = list(&talk["authors"]).next().map(text).unwrap_or("");
        let took_part = h["sender_id"] == me || list(&talk["authors"]).any(|a| a == me);
        let base = |kind, key: String, who: &str, level, since: &Value| Item {
            kind,
            keys: vec![key],
            source: "org".into(),
            project: text(&h["project_id"]).into(),
            project_name: name_of(&h["project_id"]),
            title: plain(text(&h["title"])),
            target: id.into(),
            who: person(who),
            direct: h["to_user"] == me || h["sender_id"] == me,
            level,
            since: text(since).into(),
        };
        if took_part {
            // A última palavra é de outra pessoa: a vez voltou.
            if !last.is_empty() && last != me {
                out.push(base(Kind::Reply, reply_key(id, text(&talk["at"])), last, 0, &talk["at"]));
            }
        } else {
            out.push(base(Kind::Handoff, format!("handoff:{id}"), text(&h["sender_id"]), 0, &h["created_at"]));
        }
    }
    for s in list(&snapshot["skills"]["skills"]).filter(|s| s["manages"] == true && s["archived"] != true) {
        for v in list(&s["versions"]).filter(|v| v["status"] == "pending") {
            out.push(Item {
                kind: Kind::SkillApproval,
                keys: vec![format!("approve:{}", text(&v["id"]))],
                source: "org".into(),
                project: text(&s["project_id"]).into(),
                project_name: name_of(&s["project_id"]),
                title: plain(text(&s["name"])),
                target: text(&v["id"]).into(),
                who: person(text(&v["author_id"])),
                direct: false,
                level: 1,
                since: text(&v["created_at"]).into(),
            });
        }
    }
    out
}

pub fn reply_key(handoff: &str, at: &str) -> String {
    format!("reply:{handoff}:{at}")
}

/// Uma skill que tem outra versão para instalar aqui.
pub fn update(version: &str, name: &str) -> Item {
    Item {
        kind: Kind::SkillUpdate,
        keys: vec![format!("update:{version}")],
        source: "org".into(),
        project: String::new(),
        project_name: String::new(),
        title: plain(name),
        target: version.into(),
        who: String::new(),
        direct: false,
        level: 2,
        since: String::new(),
    }
}

/// O que falta do kit de um projeto ligado: as versões de skill, os nomes de variável e os passos.
pub fn kit(project: &TeamProject, skills: &[(String, String)], env: &[(String, String)], steps: &[String]) -> Option<Item> {
    let key = |what: &str, id: &str| format!("kit:{}:{what}:{id}", project.id);
    let keys: Vec<String> = skills
        .iter()
        .map(|(version, _)| key("skill", version))
        .chain(env.iter().map(|(file, name)| key("env", &format!("{file}:{name}"))))
        .chain(steps.iter().map(|s| key("step", s)))
        .collect();
    let names: Vec<String> = skills.iter().map(|(_, name)| plain(name)).chain(env.iter().map(|(_, name)| name.clone())).collect();
    (!keys.is_empty()).then(|| Item {
        kind: Kind::Kit,
        keys,
        source: format!("kit:{}", project.id),
        project: project.id.clone(),
        project_name: project.name.clone(),
        title: names.into_iter().take(4).collect::<Vec<_>>().join(", "),
        target: project.id.clone(),
        who: String::new(),
        direct: false,
        level: 2,
        since: String::new(),
    })
}

/// O que o `.env` de uma pasta ligada ainda não tem.
pub fn env_missing(work: &Value, project: &str, folder: &Path) -> Vec<(String, String)> {
    envmodel::lacking(folder, &onboard::model(work, project))
}

/// O que as configurações da equipe pedem. O título fica vazio: a tela escreve a frase, e a notificação leva
/// só o nome do projeto.
pub fn configs(snapshot: &Value, news: Vec<News>) -> Vec<Item> {
    let person = |id: &str| list(&snapshot["members"]).find(|m| m["user_id"] == id).map(|m| plain(text(&m["name"]))).unwrap_or_default();
    let base = |kind, project: String, key: String, target: String, who: String, level, since: String| Item {
        kind,
        keys: vec![key],
        source: "configs".into(),
        project_name: list(&snapshot["projects"]).find(|p| p["id"] == project.as_str()).map(|p| text(&p["name"]).to_string()).unwrap_or_default(),
        project,
        title: String::new(),
        target,
        who,
        direct: false,
        level,
        since,
    };
    news.into_iter().map(|n| match n {
        // Quem ainda não foi liberado é avisado uma vez por projeto, não a cada versão.
        News::Ready { project, open: false, author, at, .. } => base(Kind::Config, project.clone(), format!("config:{project}:ask"), "ask".into(), person(&author), 2, at),
        News::Ready { project, number, author, at, .. } => base(Kind::Config, project.clone(), format!("config:{project}:{number}"), "open".into(), person(&author), 1, at),
        News::Asked { project, device, user, at, can } => base(Kind::ConfigRequest, project.clone(), format!("config-ask:{project}:{device}:{at}"), device, person(&user), if can { 0 } else { 1 }, at),
        News::Left { project, user, name, number } => base(Kind::ConfigLeft, project.clone(), format!("config-left:{project}:{user}:{number}"), user, plain(&name), 1, String::new()),
    }).collect()
}

/// A receita da equipe mudou para quem já a usou. Cada versão avisa uma vez.
pub fn recipe(project: &TeamProject, team: &recipes::Team) -> Item {
    Item {
        kind: Kind::Recipe,
        keys: vec![format!("recipe:{}:{}", project.id, team.number)],
        source: recipe_source(&project.id),
        project: project.id.clone(),
        project_name: project.name.clone(),
        title: String::new(),
        target: project.id.clone(),
        who: team.author.clone(),
        direct: false,
        level: 2,
        since: team.at.clone(),
    }
}

pub fn recipe_source(project: &str) -> String {
    format!("recipe:{project}")
}

// O texto da notificação -------------------------------------------------------------------------

fn one(kind: Kind) -> &'static str {
    match kind {
        Kind::Review => ts!("PR para revisar", "PR to review"),
        Kind::Again => ts!("Nova rodada de revisão", "New review round"),
        Kind::Changes => ts!("Mudanças pedidas no seu PR", "Changes requested on your PR"),
        Kind::Approved => ts!("Seu PR foi aprovado", "Your PR was approved"),
        Kind::Handoff => ts!("Passaram um trabalho para você", "Work was handed over to you"),
        Kind::Reply => ts!("Resposta em uma passagem", "Reply on a handoff"),
        Kind::SkillApproval => ts!("Skill esperando aprovação", "Skill waiting for approval"),
        Kind::SkillUpdate => ts!("Atualização de skill", "Skill update"),
        Kind::Kit => ts!("Novidade no kit do projeto", "New in the project kit"),
        Kind::Collision => ts!("Mesmos arquivos em outro PR", "Same files in another PR"),
        Kind::ConfigRequest => ts!("Pedido de liberação de configurações", "Request to release settings"),
        Kind::Config => ts!("Configurações da equipe para você", "Team settings for you"),
        Kind::ConfigLeft => ts!("Alguém saiu: confira o que trocar", "Someone left: check what to replace"),
        Kind::Recipe => ts!("A receita do ambiente mudou", "The environment recipe changed"),
    }
}

fn many(kind: Kind, n: usize) -> String {
    if n == 1 {
        return match kind {
            Kind::Review => ts!("1 revisão", "1 review"),
            Kind::Again => ts!("1 nova rodada", "1 new round"),
            Kind::Changes => ts!("1 PR com mudanças pedidas", "1 PR with changes requested"),
            Kind::Approved => ts!("1 PR aprovado", "1 approved PR"),
            Kind::Handoff => ts!("1 passagem", "1 handoff"),
            Kind::Reply => ts!("1 resposta", "1 reply"),
            Kind::SkillApproval => ts!("1 skill para aprovar", "1 skill to approve"),
            Kind::SkillUpdate => ts!("1 atualização de skill", "1 skill update"),
            Kind::Kit => ts!("1 kit com novidade", "1 kit with news"),
            Kind::Collision => ts!("1 PR nos mesmos arquivos", "1 PR on the same files"),
            Kind::ConfigRequest => ts!("1 pedido de liberação", "1 release request"),
            Kind::Config => ts!("configurações de 1 projeto", "settings for 1 project"),
            Kind::ConfigLeft => ts!("1 saída com valores para trocar", "1 departure with values to replace"),
            Kind::Recipe => ts!("1 receita que mudou", "1 changed recipe"),
        }
        .into();
    }
    match kind {
        Kind::Review => tr!("{n} revisões", "{n} reviews"),
        Kind::Again => tr!("{n} novas rodadas", "{n} new rounds"),
        Kind::Changes => tr!("{n} PRs com mudanças pedidas", "{n} PRs with changes requested"),
        Kind::Approved => tr!("{n} PRs aprovados", "{n} approved PRs"),
        Kind::Handoff => tr!("{n} passagens", "{n} handoffs"),
        Kind::Reply => tr!("{n} respostas", "{n} replies"),
        Kind::SkillApproval => tr!("{n} skills para aprovar", "{n} skills to approve"),
        Kind::SkillUpdate => tr!("{n} atualizações de skill", "{n} skill updates"),
        Kind::Kit => tr!("{n} kits com novidade", "{n} kits with news"),
        Kind::Collision => tr!("{n} PRs nos mesmos arquivos", "{n} PRs on the same files"),
        Kind::ConfigRequest => tr!("{n} pedidos de liberação", "{n} release requests"),
        Kind::Config => tr!("configurações de {n} projetos", "settings for {n} projects"),
        Kind::ConfigLeft => tr!("{n} saídas com valores para trocar", "{n} departures with values to replace"),
        Kind::Recipe => tr!("{n} receitas que mudaram", "{n} changed recipes"),
    }
}

/// O que aparece fora do app, talvez com a tela bloqueada: o tipo, o projeto e um título curto.
/// Nada de nome de pessoa, variável, branch, erro ou resposta. Com mais de um item, só contagens.
pub fn notice(items: &[Item]) -> Option<(String, String)> {
    if let [i] = items {
        let title = match i.kind {
            // O "título" do kit são nomes de skills e variáveis: não sai da tela.
            Kind::Kit => String::new(),
            _ => crate::digest::cut(&crate::remote::hide_secrets(&i.title), 60),
        };
        let parts: Vec<&str> = [i.project_name.as_str(), &title].into_iter().filter(|t| !t.is_empty()).collect();
        return Some((one(i.kind).into(), crate::digest::cut(&parts.join(": "), 110)));
    }
    let mut counts: BTreeMap<Kind, usize> = BTreeMap::new();
    for i in items {
        *counts.entry(i.kind).or_default() += 1;
    }
    let body: Vec<String> = counts.into_iter().map(|(k, n)| many(k, n)).collect();
    let n = items.len();
    (n > 0).then(|| (tr!("{n} novidades para você", "{n} new items for you"), body.join(", ")))
}

#[cfg(test)]
#[path = "inbox_tests.rs"]
mod tests;
