use super::*;
use crate::forge_review::Opinion;
use crate::i18n::{with, Lang};

fn project(reviewers: &str, can_review: bool) -> TeamProject {
    TeamProject { id: "p1".into(), name: "API".into(), key: "github.com/o/api".into(), clone_url: String::new(), policy: Policy { reviewers: reviewers.into(), can_review, ..Policy::default() }, rules: vec![] }
}

fn opinion(author: &str, verdict: Verdict, at: &str, sha: &str) -> Opinion {
    Opinion { author: author.into(), verdict, at: at.into(), sha: sha.into(), body: String::new(), url: String::new() }
}

fn entry(number: u64, turn: Turn) -> Entry {
    Entry {
        number,
        title: format!("PR {number}"),
        url: String::new(),
        author: "ana".into(),
        mine: false,
        created_at: "2026-12-01T00:00:00Z".into(),
        since: "2026-12-01T00:00:00Z".into(),
        head: "feat/branch-secreta".into(),
        base: "main".into(),
        head_sha: "novo".into(),
        additions: 1,
        deletions: 1,
        files: 1,
        ci: "ok",
        requested: false,
        turn,
        opinions: vec![],
        yours: None,
        rounds: 0,
        open_threads: 0,
        signals: vec![],
        owner: None,
        paths: vec![],
    }
}

fn of(p: &TeamProject, e: Entry, claims: Value, sent: &[(u64, String)]) -> Option<(Kind, String, bool)> {
    let mut got = pulls(p, &[e], &claims, "eu", sent);
    assert!(got.len() <= 1);
    got.pop().map(|i| (i.kind, i.keys[0].clone(), i.direct))
}

#[test]
fn revisao_pedida_a_pessoa_ou_ao_time_conforme_quem_revisa() {
    let none = || json!([]);
    let team = Some((Kind::Review, "review:p1:1:".to_string(), false));
    let me = Some((Kind::Review, "review:p1:1:".to_string(), true));
    let asked = || Entry { requested: true, ..entry(1, Turn::Waiting) };
    assert_eq!(of(&project("anyone", true), entry(1, Turn::Waiting), none(), &[]), team);
    assert_eq!(of(&project("leads", false), entry(1, Turn::Waiting), none(), &[]), None, "dev em projeto só de leads");
    assert_eq!(of(&project("leads", false), asked(), none(), &[]), me, "pedida pelo nome vale sempre");
    let owned = |owner| Entry { owner, ..entry(1, Turn::Waiting) };
    assert_eq!(of(&project("codeowners", true), owned(Some(true)), none(), &[]), team);
    assert_eq!(of(&project("codeowners", true), owned(Some(false)), none(), &[]), None);
    assert_eq!(of(&project("codeowners", true), owned(None), none(), &[]), None);

    // Outra pessoa disse que está revisando: sai da caixa do time, não da de quem foi chamado.
    let claim = |user: &str, p: &str| json!([{ "project_id": p, "number": 1, "user_id": user }]);
    assert_eq!(of(&project("anyone", true), entry(1, Turn::Waiting), claim("bia", "p1"), &[]), None);
    assert_eq!(of(&project("anyone", true), entry(1, Turn::Waiting), claim("eu", "p1"), &[]), team);
    assert_eq!(of(&project("anyone", true), entry(1, Turn::Waiting), claim("bia", "p2"), &[]), team);
    assert_eq!(of(&project("anyone", true), asked(), claim("bia", "p1"), &[]), me);

    // Rascunho, vez do autor e já aprovado não esperam o time.
    for turn in [Turn::Draft, Turn::Changes, Turn::Approved, Turn::Again] {
        assert_eq!(of(&project("anyone", true), entry(1, turn), none(), &[]), None, "{turn:?}");
    }
    assert_eq!(of(&project("anyone", true), Entry { requested: true, ..entry(1, Turn::Draft) }, none(), &[]), None);
    // Enviou o review por aqui: some antes mesmo de ler a fila outra vez. Outro commit ou outro PR, não.
    assert_eq!(of(&project("anyone", true), asked(), none(), &[(1, "novo".into())]), None);
    assert_eq!(of(&project("anyone", true), asked(), none(), &[(1, "velho".into()), (2, "novo".into())]), me);
}

#[test]
fn nova_rodada_uma_vez_por_veredito() {
    let p = project("anyone", true);
    let e = |turn, verdict, sha: &str, requested| Entry { yours: Some(opinion("eu", verdict, "T1", sha)), requested, ..entry(1, turn) };
    let again = Some((Kind::Again, "again:p1:1:T1".to_string(), true));
    assert_eq!(of(&p, e(Turn::Again, Verdict::Changes, "velho", false), json!([]), &[]), again);
    assert_eq!(of(&p, Entry { head_sha: "outro".into(), ..e(Turn::Again, Verdict::Changes, "velho", false) }, json!([]), &[]), again, "mais commits, a mesma rodada");
    assert_eq!(of(&p, e(Turn::Waiting, Verdict::Comment, "velho", false), json!([]), &[]), again);
    assert_eq!(of(&p, e(Turn::Changes, Verdict::Changes, "novo", false), json!([]), &[]), None, "a vez é do autor");
    assert_eq!(of(&p, e(Turn::Waiting, Verdict::Comment, "novo", false), json!([]), &[]), None, "já comentou este commit");
    assert_eq!(of(&p, e(Turn::Waiting, Verdict::Comment, "", false), json!([]), &[]), None, "sem saber o commit, não insiste");
    assert_eq!(of(&p, e(Turn::Approved, Verdict::Approve, "velho", false), json!([]), &[]), None);
    // Chamada de novo no mesmo commit.
    assert_eq!(of(&p, e(Turn::Again, Verdict::Changes, "novo", true), json!([]), &[(1, "novo".into())]), again);
}

#[test]
fn o_meu_pr_com_mudancas_pedidas_ou_aprovado() {
    let p = project("leads", false);
    let mine = |turn, opinions| Entry { mine: true, opinions, ..entry(1, turn) };
    let two = vec![opinion("bia", Verdict::Changes, "T1", "a"), opinion("caio", Verdict::Changes, "T2", "a")];
    assert_eq!(of(&p, mine(Turn::Changes, two), json!([]), &[]), Some((Kind::Changes, "changes:p1:1:T2".into(), true)));
    let ok = vec![opinion("bia", Verdict::Approve, "T1", "a"), opinion("caio", Verdict::Approve, "T2", "a")];
    assert_eq!(of(&p, mine(Turn::Approved, ok), json!([]), &[]), Some((Kind::Approved, "approved:p1:1:T1".into(), true)));
    assert_eq!(of(&p, mine(Turn::Waiting, vec![]), json!([]), &[]), None);
    assert_eq!(of(&p, mine(Turn::Again, vec![opinion("bia", Verdict::Changes, "T1", "a")]), json!([]), &[]), None, "espera quem revisa");
}

fn handoff(id: &str, sender: &str, to: Value) -> Value {
    json!({ "id": id, "project_id": "p1", "sender_id": sender, "to_user": to, "to_team": null, "title": format!("Título {id}"), "branch": "feat/branch-secreta", "created_at": "2026-12-01T00:00:00Z", "closed_at": null, "replies": 0 })
}

#[test]
fn passagens_e_respostas() {
    let reply = |h: &str, who: &str, at: &str| json!({ "handoff_id": h, "author_id": who, "at": at });
    let mut closed = handoff("fechada", "ana", json!("eu"));
    closed["closed_at"] = json!("2026-12-02T00:00:00Z");
    let mut work = json!({ "handoffs": [
        handoff("nova", "ana", json!("eu")), handoff("respondi", "ana", json!("eu")), handoff("voltou", "ana", json!("eu")),
        handoff("enviada", "eu", json!("ana")), handoff("respondida", "eu", json!("ana")), handoff("do-time", "ana", Value::Null), closed
    ] });
    // Da mais nova para a mais antiga, como o banco devolve.
    let rows = [
        reply("voltou", "ana", "T9"), reply("respondida", "ana", "T8"), reply("voltou", "eu", "T7"), reply("respondi", "eu", "T6"), reply("do-time", "bia", "T5"), reply("fechada", "ana", "T4"),
    ];
    work["talk"] = talk(&work, &rows);
    assert!(work["talk"]["fechada"].is_null() && work["talk"]["voltou"] == json!({ "at": "T9", "authors": ["ana", "eu"] }));
    let snapshot = json!({ "projects": [{ "id": "p1", "name": "API" }], "members": [{ "user_id": "ana", "name": "Ana" }], "work": work });
    let got: Vec<(Kind, String, bool, String)> = shared(&snapshot, "eu").into_iter().map(|i| (i.kind, i.keys[0].clone(), i.direct, i.who)).collect();
    assert_eq!(got, [
        (Kind::Handoff, "handoff:nova".into(), true, "Ana".into()),
        (Kind::Reply, "reply:voltou:T9".into(), true, "Ana".into()),
        (Kind::Reply, "reply:respondida:T8".into(), true, "Ana".into()),
        (Kind::Handoff, "handoff:do-time".into(), false, "Ana".into()),
    ]);
}

#[test]
fn skill_so_para_quem_pode_aprovar() {
    let skill = |manages: bool, archived: bool| json!({ "id": "s", "project_id": null, "name": "revisar", "manages": manages, "archived": archived, "versions": [{ "id": "v2", "status": "pending", "author_id": "ana", "created_at": "T" }, { "id": "v1", "status": "approved" }] });
    let kinds = |s: Value| shared(&json!({ "skills": { "skills": [s] } }), "eu").iter().map(|i| i.keys[0].clone()).collect::<Vec<_>>();
    assert_eq!(kinds(skill(true, false)), ["approve:v2"]);
    assert!(kinds(skill(false, false)).is_empty() && kinds(skill(true, true)).is_empty());
    // Banco antigo, sem skills nem passagens.
    assert!(shared(&json!({ "organization": {} }), "eu").is_empty());
}

#[test]
fn o_kit_e_um_item_por_projeto_com_uma_chave_por_novidade() {
    let p = project("anyone", true);
    assert_eq!(kit(&p, &[], &[], &[]), None);
    let i = kit(&p, &[("v1".into(), "revisar".into())], &[(".env".into(), "API_URL".into())], &["step:aa".into()]).unwrap();
    assert_eq!(i.keys, ["kit:p1:skill:v1", "kit:p1:env:.env:API_URL", "kit:p1:step:step:aa"]);
    assert_eq!((i.title.as_str(), i.source.as_str(), i.level), ("revisar, API_URL", "kit:p1", 2));
}

#[test]
fn a_ordem_e_por_urgencia_depois_direto_depois_o_mais_antigo() {
    let i = |key: &str, level, direct, since: &str| Item { level, direct, since: since.into(), keys: vec![key.into()], ..update(key, "x") };
    let mut f = Found { items: vec![i("kit", 2, false, ""), i("time", 1, false, "2026-01-01"), i("meu", 1, true, "2026-02-01"), i("novo", 0, true, "2026-03-01"), i("velho", 0, true, "2026-01-01")], sources: vec![] };
    f.sort();
    assert_eq!(f.items.iter().map(|i| i.keys[0].as_str()).collect::<Vec<_>>(), ["velho", "novo", "meu", "time", "kit"]);
}

#[test]
fn a_notificacao_nao_leva_o_que_e_sensivel() {
    let token = concat!("gh", "p_", "abcdefghijklmnopqrstuvwxyz0123456789");
    let mut e = entry(7, Turn::Waiting);
    e.title = format!("Corrige\n login com {token} {}", "muito ".repeat(40));
    e.author = "nome-da-ana".into();
    let review = pulls(&project("anyone", true), &[e], &json!([]), "eu", &[]).remove(0);
    let (title, body) = notice(std::slice::from_ref(&review)).unwrap();
    assert_eq!(title, "PR para revisar");
    assert!(body.starts_with("API: Corrige login com") && body.chars().count() <= 110 && !body.contains('\n'), "{body}");
    for hidden in [token, "abcdefghijkl", "branch-secreta", "nome-da-ana"] {
        assert!(!body.contains(hidden), "{hidden}: {body}");
    }

    // O estado da organização nem traz os textos da passagem, mas se um dia trouxer, não saem.
    let mut h = handoff("x", "ana", json!("eu"));
    for (field, value) in [("problem", "PROBLEMA"), ("error", "ERRO"), ("body", "RESPOSTA")] {
        h[field] = json!(value);
    }
    let snapshot = json!({ "projects": [{ "id": "p1", "name": "API" }], "members": [{ "user_id": "ana", "name": "Ana" }], "work": { "handoffs": [h] } });
    let received = shared(&snapshot, "eu").remove(0);
    assert_eq!(notice(&[received.clone()]).unwrap(), ("Passaram um trabalho para você".into(), "API: Título x".into()));

    // Nomes de variáveis ficam na tela.
    let env = kit(&project("anyone", true), &[], &[(".env".into(), "STRIPE_KEY".into())], &[]).unwrap();
    assert_eq!(notice(&[env.clone()]).unwrap().1, "API");

    // Várias de uma vez: uma só, com contagens e nenhum título.
    let all = [review.clone(), review, received, env];
    assert_eq!(notice(&all).unwrap(), ("4 novidades para você".into(), "2 revisões, 1 passagem, 1 kit com novidade".into()));
    assert_eq!(with(Lang::En, Lang::En, || notice(&all)).unwrap(), ("4 new items for you".into(), "2 reviews, 1 handoff, 1 kit with news".into()));
    assert_eq!(notice(&[]), None);
}

#[test]
fn receita_que_mudou_avisa_uma_vez_por_versao() {
    let team = |number| recipes::Team { number, author: "Fabi".into(), at: "x".into(), mine: false, steps: Ok(vec![]) };
    let p = project("anyone", true);
    let (a, b) = (recipe(&p, &team(2)), recipe(&p, &team(3)));
    assert_ne!(a.keys, b.keys);
    assert_eq!((a.source.as_str(), a.level, a.who.as_str()), ("recipe:p1", 2, "Fabi"));
    let (title, body) = with(Lang::Pt, Lang::Pt, || notice(&[a])).unwrap();
    assert_eq!((title.as_str(), body.as_str()), ("A receita do ambiente mudou", "API"));
}

#[test]
fn configuracoes_na_caixa_sem_nome_de_pessoa_na_notificacao() {
    let snapshot = json!({ "projects": [{ "id": "p1", "name": "API" }], "members": [{ "user_id": "u", "name": "Fabi\u{202e}" }] });
    let ready = |number, open| News::Ready { project: "p1".into(), number, open, author: "u".into(), at: "x".into() };
    let all = configs(&snapshot, vec![
        ready(2, true),
        ready(2, false),
        News::Asked { project: "p1".into(), device: "d".into(), user: "u".into(), at: "y".into(), can: true },
        News::Left { project: "p1".into(), user: "saiu".into(), name: "Gil".into(), number: 4 },
    ]);
    assert_eq!(all.iter().map(|i| (i.kind, i.level, i.target.as_str())).collect::<Vec<_>>(), [(Kind::Config, 1, "open"), (Kind::Config, 2, "ask"), (Kind::ConfigRequest, 0, "d"), (Kind::ConfigLeft, 1, "saiu")]);
    assert_eq!(configs(&snapshot, vec![ready(3, false)])[0].keys, all[1].keys, "quem não foi liberado não é avisado a cada versão");
    assert_ne!(configs(&snapshot, vec![ready(3, true)])[0].keys, all[0].keys);
    assert!(!all[2].who.contains('\u{202e}') && all[3].who == "Gil" && all.iter().all(|i| i.project_name == "API"));
    for i in &all {
        let (title, body) = with(Lang::Pt, Lang::Pt, || notice(std::slice::from_ref(i))).unwrap();
        assert!(!title.is_empty() && body == "API", "{title}: {body}");
    }
}
