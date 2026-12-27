use super::*;

const NAMES: &[&str] = &["datacenter", "portal", "intra", "erp-dona-rosa", "associacao-dona-rosa", "automacoes-internas", "pokemonidle"];

fn world(here: Option<&str>) -> World {
    let projects: Vec<Project> = NAMES.iter().enumerate().map(|(i, n)| Project { id: i as i64 + 1, name: n.to_string() }).collect();
    World { here: here.map(id), projects }
}

fn id(name: &str) -> i64 {
    NAMES.iter().position(|n| *n == name).unwrap() as i64 + 1
}

fn hear(a: &str, b: &str) -> Answer {
    understand(&[a.into(), b.into()], &world(None))
}

fn does(action: Action, name: &str) -> Answer {
    Answer::Do { cmd: Cmd::on(action, id(name)) }
}

fn asks(action: Action, names: &[&str]) -> Answer {
    Answer::Ask { options: names.iter().map(|n| Cmd::on(action, id(n))).collect() }
}

// As transcrições abaixo são de gravações reais, erros inclusive. Só os nomes de clientes foram trocados.
#[test]
fn chega_ao_certo_apesar_dos_erros() {
    assert_eq!(hear("Suba os containers do data center.", "Subos containers do datacenter."), does(Action::Up, "datacenter"));
    assert_eq!(hear("Abra automações internas.", "Abra automações internas."), does(Action::Open, "automacoes-internas"));
    assert_eq!(hear("Suba o projeto Intra.", "Suba o projeto intra."), does(Action::Up, "intra"));
    assert_eq!(hear("Mostra os logs do data center.", "Mostre os logs de datacenter."), does(Action::Logs, "datacenter"));
    assert_eq!(hear("Abra a tela de tarefas.", "Abre a tela de tarefas."), Answer::Do { cmd: Cmd::screen("tasks") });
    // Um dos dois errou o nome: chega ao certo, mas pergunta.
    assert!(matches!(hear("Mostra os blogs do datacentro.", "Mostra os logs da TACEDA."), Answer::Ask { options } if options.contains(&Cmd::on(Action::Logs, id("datacenter")))));
}

#[test]
fn derrubar_nunca_acontece_sem_perguntar() {
    assert_eq!(hear("Derrube os containers do datacenter.", "Derrube os containers do datacenter."), asks(Action::Down, &["datacenter"]));
}

#[test]
fn nome_que_serve_para_dois_vira_pergunta() {
    for said in ["Suba os containers da dona rosa.", "Suba a dona rosa."] {
        let Answer::Ask { options } = hear(said, said) else { panic!("{said}") };
        assert!(["erp-dona-rosa", "associacao-dona-rosa"].iter().all(|n| options.contains(&Cmd::on(Action::Up, id(n)))), "{said}: {options:?}");
    }
}

#[test]
fn o_que_nao_e_comando_nao_vira_comando() {
    for (a, b) in [
        ("Não derrubo o datasento, ainda não.", "Não derrubura ta sentindo não."),
        // Só um dos dois ouviu o "não".
        ("Derruba o datacenter ainda não.", "Não derrubo datacenter na não."),
        ("Que horas são agora?", "Que horas são agora?"),
        ("Me passa o carregador, por favor.", "Me passo com a radiador, por favor."),
        ("Você viu o e-mail do cliente?", "Você viu e meio do cliente."),
        ("O data center está muito lento hoje.", "O datacenter está muito lento hoje."),
        ("Depois a gente sobe isso para produção.", "Depois a gente sobe isso para produção."),
        // Um projeto que não existe.
        ("Suba os containers do projeto financeiro.", "Subos containers do projeto financeiro."),
        // É o nome de uma tela, mas a pessoa disse que é um projeto.
        ("Abra o projeto de configuração.", "Abra o projeto configurações."),
        ("", "Legendas pela comunidade Amara.org"),
        ("", ""),
    ] {
        assert_eq!(hear(a, b), Answer::Nothing, "{a} | {b}");
    }
}

#[test]
fn sem_nome_vale_o_projeto_aberto_e_sempre_com_pergunta() {
    let said = |here| understand(&["Suba os containers.".into(), "Suba os containers.".into()], &world(here));
    assert_eq!(said(Some("portal")), asks(Action::Up, &["portal"]));
    assert_eq!(said(None), Answer::Project);
    // Um nome que não existe não cai no projeto aberto.
    let wrong = "Suba os containers do projeto financeiro.".to_string();
    assert_eq!(understand(&[wrong.clone(), wrong], &world(Some("portal"))), Answer::Nothing);
}

#[test]
fn um_modelo_so_nunca_age_na_hora() {
    let one = "Suba os containers do datacenter.".to_string();
    assert_eq!(understand(&[one.clone()], &world(None)), asks(Action::Up, &["datacenter"]));
    assert_eq!(understand(&[one, String::new()], &world(None)), asks(Action::Up, &["datacenter"]));
}

#[test]
fn comandos_que_ainda_nao_existem_por_voz() {
    assert_eq!(hear("Troque o projeto datacenter para a branch main.", "Troque o projeto datacenter para Branchman."), Answer::Later);
    assert_eq!(hear("Crie uma tarefa para o datacenter.", "Crie uma tarefa para o datacenter."), Answer::Later);
}

#[test]
fn so_aceita_comando_completo() {
    assert!(Cmd::on(Action::Up, 1).known() && Cmd::screen("tasks").known());
    for bad in [Cmd::screen("terminal; rm"), Cmd { action: Action::Up, project: None, screen: None }, Cmd { action: Action::Up, project: Some(1), screen: Some("tasks".into()) }] {
        assert!(!bad.known(), "{bad:?}");
    }
}

#[test]
fn a_dica_leva_os_nomes_e_tem_tamanho_limitado() {
    let text = hint(&world(None));
    assert!(text.contains("erp dona rosa") && text.contains("Comandos:"));
    let many = World { here: None, projects: (0..200).map(|i| Project { id: i, name: format!("projeto-numero-{i}") }).collect() };
    assert!(hint(&many).len() < 700);
}

/// Mede com transcrições guardadas fora do repositório: `VOICE_HEARD` aponta para um JSON com
/// `{"projects": [...], "cases": [{"id", "said", "want": ["up nome", ...], "heard": [...]}]}`.
#[test]
#[ignore]
fn mede_com_gravacoes() {
    let text = std::fs::read_to_string(std::env::var("VOICE_HEARD").unwrap()).unwrap();
    let all: serde_json::Value = serde_json::from_str(&text).unwrap();
    let names: Vec<String> = serde_json::from_value(all["projects"].clone()).unwrap();
    let world = World { here: None, projects: names.iter().enumerate().map(|(i, n)| Project { id: i as i64, name: n.clone() }).collect() };
    let show = |c: &Cmd| match (&c.screen, c.project) {
        (Some(s), _) => format!("screen {s}"),
        (_, Some(p)) => format!("{} {}", serde_json::to_value(c.action).unwrap().as_str().unwrap(), names[p as usize]),
        _ => unreachable!(),
    };
    let mut count = std::collections::BTreeMap::new();
    for case in all["cases"].as_array().unwrap() {
        let heard: Vec<String> = serde_json::from_value(case["heard"].clone()).unwrap();
        let want: Vec<String> = serde_json::from_value(case["want"].clone()).unwrap();
        let answer = understand(&heard, &world);
        let (got, direct) = match &answer {
            Answer::Do { cmd } => (vec![show(cmd)], true),
            Answer::Ask { options } => (options.iter().map(show).collect(), false),
            other => (vec![format!("{other:?}").to_lowercase()], false),
        };
        let kind = match (direct, want.is_empty()) {
            (true, false) if want.len() == 1 && got == want => "certo, na hora",
            (true, _) => "AGIU ERRADO",
            (false, true) if !matches!(answer, Answer::Ask { .. }) => "certo, não fez nada",
            (false, true) => "perguntou à toa",
            (false, false) if want.iter().all(|w| got.contains(w)) => "certo, perguntando",
            (false, false) if matches!(answer, Answer::Ask { .. }) => "PERGUNTOU SEM O CERTO",
            _ => "não entendeu",
        };
        *count.entry((case["group"].as_str().unwrap_or("").to_string(), kind)).or_insert(0) += 1;
        if !kind.starts_with("certo") {
            println!("{kind}: {} {} -> {got:?} {heard:?}", case["id"], case["said"]);
        }
    }
    println!("{count:#?}");
    assert!(!count.keys().any(|(_, k)| *k == "AGIU ERRADO"));
}
