use super::*;

const NAMES: &[&str] = &["datacenter", "portal", "intra", "erp-dona-rosa", "associacao-dona-rosa", "automacoes-internas", "pokemonidle"];

fn world(here: Option<&str>) -> World {
    let projects: Vec<Project> = NAMES.iter().enumerate().map(|(i, n)| Project { id: i as i64 + 1, name: n.to_string(), aliases: vec![] }).collect();
    World { here: here.map(id), ..of(projects) }
}

fn of(projects: Vec<Project>) -> World {
    World { projects, here: None, lang: Lang::Pt, tasks: vec![], timing: false, branches: Box::new(|_| vec![]), fixed: None }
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
    // "Portal" soa como "para", e mesmo assim é um nome.
    assert_eq!(hear("Suba o portal.", "Suba o portal."), does(Action::Up, "portal"));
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

/// O mundo com branches: `feat/x` é local; `origin/x` só existe no servidor.
fn with_branches(here: Option<&str>) -> World {
    let branches = |id: i64| {
        let names: &[&str] = match NAMES[id as usize - 1] {
            "datacenter" => &["main", "homolog", "feat/pagarme-receivables", "feat/monitor-compras", "origin/feat/task-weekly-report"],
            "pokemonidle" => &["main", "feat/fases"],
            "portal" => &["main", "develop", "fix/login-google", "fix/login-senha"],
            _ => &["main"],
        };
        names.iter().map(|n| Branch { name: n.to_string(), remote: n.starts_with("origin/") }).collect()
    };
    World { branches: Box::new(branches), ..world(here) }
}

fn to(name: &str, branch: &str) -> Cmd {
    Cmd::branch(id(name), Branch { name: branch.into(), remote: branch.starts_with("origin/") })
}

fn switching(a: &str, b: &str, here: Option<&str>) -> Answer {
    understand(&[a.into(), b.into()], &with_branches(here))
}

// As primeiras são transcrições reais.
#[test]
fn troca_de_branch_chega_ao_certo_e_sempre_pergunta() {
    for (a, b, want) in [
        ("Troca Pokémon Areo para brinde fit fases.", "Trato com o pokemonidle para a branch fit phases.", to("pokemonidle", "feat/fases")),
        ("Coloque o datacenter na Brite Homologia.", "Coloco o datacenter na branch homologa.", to("datacenter", "homolog")),
        ("Torque o data center para brand pagarme recebeables.", "Torque o datacenter para a branch pagar-me, recebemos.", to("datacenter", "feat/pagarme-receivables")),
        ("Troque o datacenter para a brancheman.", "Troque o datacenter para a branchman.", to("datacenter", "main")),
        ("Troque o datacenter para a branch task weekly report.", "Troque o datacenter para a branch task weekly report.", to("datacenter", "origin/feat/task-weekly-report")),
    ] {
        let Answer::Ask { options } = switching(a, b, None) else { panic!("{a}: {:?}", switching(a, b, None)) };
        assert_eq!(options[0], want, "{a}");
    }
    // Duas parecidas: as duas aparecem.
    let Answer::Ask { options } = switching("Troque o portal para a branch login.", "Troque o portal para a branch fix login.", None) else { panic!() };
    assert!(options.contains(&to("portal", "fix/login-google")) && options.contains(&to("portal", "fix/login-senha")), "{options:?}");
}

#[test]
fn branch_ou_projeto_que_faltam() {
    let same = |t: &str, here| switching(t, t, here);
    assert_eq!(same("Troque para a branch main.", Some("portal")), Answer::Ask { options: vec![to("portal", "main")] });
    assert_eq!(same("Troque para a branch main.", None), Answer::Project);
    assert_eq!(same("Troque o datacenter para a branch relatórios antigos.", None), Answer::NoBranch { project: id("datacenter") });
    for chat in ["Não troque o datacenter para a main.", "Ontem eu troquei a branch do portal e deu problema.", "Volta logo para casa."] {
        assert_eq!(same(chat, Some("portal")), Answer::Nothing, "{chat}");
    }
}

fn draft(a: &str, b: &str, here: Option<&str>) -> Draft {
    match understand(&[a.into(), b.into()], &world(here)) {
        Answer::Task { draft } => draft,
        other => panic!("{a}: {other:?}"),
    }
}

#[test]
fn tarefa_ditada_vira_projeto_titulo_e_descricao() {
    // Reais: o primeiro modelo escreve melhor, e o segundo acerta o projeto.
    let d = draft("Crie uma tarefa no workflow. Corrigir o login com o Google.", "Cri uma tarefa no portal, corrigiu login com Google.", None);
    assert_eq!((d.project, d.title.as_str(), d.notes.as_str()), (Some(id("portal")), "Corrigir o login com o Google", ""));
    let said = "Crie uma tarefa para o projeto datacenter com o título ajustar o menu e a descrição o botão some em tela pequena.";
    let d = draft(said, said, None);
    assert_eq!(d, Draft { project: Some(id("datacenter")), sure: true, title: "Ajustar o menu".into(), notes: "O botão some em tela pequena".into(), shot: false });
    let d = draft("Crie uma tarefa com print no portal, título menu quebrado.", "Crie uma tarefa com print no portal, título menu quebrado.", None);
    assert_eq!((d.shot, d.project, d.title.as_str()), (true, Some(id("portal")), "Menu quebrado"));
    // O nome de um projeto dentro do título não escolhe o projeto.
    let said = "Crie uma tarefa com o título avisar o pessoal do datacenter.";
    let d = draft(said, said, Some("intra"));
    assert_eq!((d.project, d.sure, d.title.as_str()), (Some(id("intra")), false, "Avisar o pessoal do datacenter"));
    // Só o pedido: a janelinha abre vazia.
    let d = draft("Crie uma tarefa.", "Crie uma tarefa.", None);
    assert_eq!((d.project, d.title.as_str()), (None, ""));
    // Dois projetos servem: nenhum é dado como certo.
    let said = "Crie uma tarefa na dona rosa com o título teste.";
    assert!(!draft(said, said, None).sure);
}

fn clock(said: &str, timing: bool, here: Option<&str>) -> Answer {
    let task = |id: i64, project: &str, title: &str, doing: bool| Task { id, project: self::id(project), title: title.into(), doing };
    let tasks = vec![task(1, "portal", "Corrigir o login com o Google", true), task(2, "datacenter", "Ajustar o menu lateral", true), task(3, "portal", "Exportar relatório mensal", false)];
    understand(&[said.into(), said.into()], &World { tasks, timing, ..world(here) })
}

#[test]
fn cronometro_comeca_e_para() {
    let start = |ids: &[i64]| Answer::Ask { options: ids.iter().map(|i| Cmd::start(*i)).collect() };
    assert_eq!(clock("Comece o cronômetro na tarefa exportar relatório.", false, None), Answer::Do { cmd: Cmd::start(3) });
    assert_eq!(clock("Inicie o cronômetro.", false, Some("datacenter")), start(&[2, 1]));
    assert_eq!(clock("Ligue o cronômetro do portal.", false, None), start(&[1]));
    assert_eq!(clock("Comece o cronômetro na tarefa comprar café.", false, None), Answer::NoTask);
    assert_eq!(clock("Pare o cronômetro.", true, None), Answer::Do { cmd: Cmd::bare(Action::Stop) });
    assert_eq!(clock("Para o cronômetro, por favor.", true, None), Answer::Do { cmd: Cmd::bare(Action::Stop) });
    assert_eq!(clock("Pare o cronômetro.", false, None), Answer::Idle);
    for chat in ["Não pare o cronômetro.", "O cronômetro parou de novo.", "Pare o cronômetro quando terminar a reunião hoje."] {
        assert_eq!(clock(chat, true, None), Answer::Nothing, "{chat}");
    }
    // Um ouviu começar, o outro parar.
    assert_eq!(understand(&["Comece o cronômetro.".into(), "Pare o cronômetro.".into()], &World { timing: true, ..world(None) }), Answer::Nothing);
    // "Inicie" sem o cronômetro continua subindo containers.
    assert_eq!(hear("Inicie o datacenter.", "Inicie o datacenter."), does(Action::Up, "datacenter"));
}

#[test]
fn corrigir_o_projeto_e_ensinar_um_apelido() {
    let said = ["Suba os containers do financeiro.".to_string(), "Suba os containers da finança.".to_string()];
    assert_eq!(understand(&said, &world(None)), Answer::Nothing);
    let fixed = World { fixed: Some(id("intra")), ..world(None) };
    let answer = understand(&said, &fixed);
    assert_eq!(answer, asks(Action::Up, &["intra"]));
    assert_eq!(leftover(&said, &fixed, &answer), ["financeiro", "financa"]);
    // Com o apelido guardado, o mesmo pedido é entendido na hora.
    let mut taught = world(None);
    taught.projects[id("intra") as usize - 1].aliases = vec!["financeiro".into(), "financa".into()];
    assert_eq!(understand(&said, &taught), does(Action::Up, "intra"));
    // Na troca de branch, o nome da branch não entra no apelido.
    let said = ["Troque o depósito para a branch homolog.".to_string(), "Troque o depósito para a branch homolog.".to_string()];
    let fixed = World { fixed: Some(id("datacenter")), ..with_branches(None) };
    let answer = understand(&said, &fixed);
    assert_eq!(answer, Answer::Ask { options: vec![to("datacenter", "homolog")] });
    assert_eq!(leftover(&said, &fixed, &answer), ["deposito"]);
    // Corrigir nunca transforma um "não" em comando.
    assert_eq!(understand(&["Não suba o financeiro.".into(), "Suba o financeiro.".into()], &fixed), Answer::Nothing);
}

#[test]
fn apelido_desempata_o_nome_que_servia_para_dois() {
    let mut w = world(None);
    w.projects[id("erp-dona-rosa") as usize - 1].aliases = vec!["dona rosa".into()];
    let said = |t: &str, w: &World| understand(&[t.into(), t.into()], w);
    assert_eq!(said("Suba os containers da dona rosa.", &w), does(Action::Up, "erp-dona-rosa"));
    // O nome inteiro do outro continua valendo.
    assert!(matches!(said("Suba os containers da associação dona rosa.", &w), Answer::Ask { options } if options.contains(&Cmd::on(Action::Up, id("associacao-dona-rosa")))));
}

#[test]
fn em_ingles_entende_e_sempre_pergunta() {
    let w = |timing| World { lang: Lang::En, timing, ..with_branches(None) };
    let said = |t: &str| understand(&[t.into(), t.into()], &w(true));
    let one = |cmd: Cmd| Answer::Ask { options: vec![cmd] };
    assert_eq!(said("Start the containers of datacenter."), asks(Action::Up, &["datacenter"]));
    assert_eq!(said("Stop the portal."), asks(Action::Down, &["portal"]));
    assert_eq!(said("Show me the logs of datacenter."), asks(Action::Logs, &["datacenter"]));
    assert_eq!(said("Open the project portal."), asks(Action::Open, &["portal"]));
    assert_eq!(said("Open the settings."), one(Cmd::screen("settings")));
    assert_eq!(said("Switch datacenter to the homolog branch."), one(to("datacenter", "homolog")));
    assert_eq!(said("Stop the timer."), one(Cmd::bare(Action::Stop)));
    for chat in ["Don't stop the portal.", "Do not start the datacenter.", "The datacenter is very slow today.", "What time is it?"] {
        assert_eq!(said(chat), Answer::Nothing, "{chat}");
    }
    let Answer::Task { draft } = said("Create a task for portal with the title fix the menu and the description it breaks on small screens.") else { panic!() };
    assert_eq!((draft.project, draft.title.as_str(), draft.notes.as_str()), (Some(id("portal")), "Fix the menu", "It breaks on small screens"));
}

#[test]
fn so_aceita_comando_completo() {
    assert!(Cmd::on(Action::Up, 1).known() && Cmd::screen("tasks").known());
    for bad in [Cmd::screen("terminal; rm"), Cmd::bare(Action::Up), Cmd { screen: Some("tasks".into()), ..Cmd::on(Action::Up, 1) }, Cmd::on(Action::Branch, 1), Cmd { project: Some(1), ..Cmd::bare(Action::Stop) }] {
        assert!(!bad.known(), "{bad:?}");
    }
}

#[test]
fn a_dica_leva_os_nomes_e_tem_tamanho_limitado() {
    let text = hint(&world(None));
    assert!(text.contains("erp dona rosa") && text.contains("Comandos:"));
    let many = of((0..200).map(|i| Project { id: i, name: format!("projeto-numero-{i}"), aliases: vec![] }).collect());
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
    let known: std::collections::HashMap<String, Vec<(String, bool)>> = serde_json::from_value(all["branches"].clone()).unwrap_or_default();
    let list = names.clone();
    let branches = Box::new(move |id: i64| known.get(&list[id as usize]).into_iter().flatten().map(|(name, remote)| Branch { name: name.clone(), remote: *remote }).collect());
    let world = World { branches, ..of(names.iter().enumerate().map(|(i, n)| Project { id: i as i64, name: n.clone(), aliases: vec![] }).collect()) };
    let only = std::env::var("VOICE_GROUP").ok();
    let show = |c: &Cmd| match (&c.screen, c.project) {
        (Some(s), _) => format!("screen {s}"),
        (_, Some(p)) if c.branch.is_some() => format!("branch {} {}", names[p as usize], c.branch.as_ref().unwrap().name),
        (_, Some(p)) => format!("{} {}", serde_json::to_value(c.action).unwrap().as_str().unwrap(), names[p as usize]),
        _ => unreachable!(),
    };
    let mut count = std::collections::BTreeMap::new();
    for case in all["cases"].as_array().unwrap() {
        let heard: Vec<String> = serde_json::from_value(case["heard"].clone()).unwrap();
        let want: Vec<String> = serde_json::from_value(case["want"].clone()).unwrap();
        let want: Vec<String> = want.iter().map(|w| if w.starts_with("task ") { w.split(" |").next().unwrap().into() } else { w.clone() }).collect();
        if only.as_ref().is_some_and(|g| case["group"] != g.as_str()) {
            continue;
        }
        let answer = understand(&heard, &world);
        if let Answer::Task { draft } = &answer {
            println!("tarefa: {} -> {} | {} | {} (claro: {})", case["id"], draft.project.map(|p| names[p as usize].as_str()).unwrap_or("?"), draft.title, draft.notes, draft.sure);
        }
        let (got, direct) = match &answer {
            Answer::Do { cmd } => (vec![show(cmd)], true),
            Answer::Ask { options } => (options.iter().map(show).collect(), false),
            Answer::Task { draft } => (vec![format!("task {}", draft.project.map(|p| names[p as usize].as_str()).unwrap_or("?"))], false),
            other => (vec![format!("{other:?}").to_lowercase()], false),
        };
        let kind = match (direct, want.is_empty()) {
            (true, false) if want.len() == 1 && got == want => "certo, na hora",
            (true, _) => "AGIU ERRADO",
            (false, true) if !matches!(answer, Answer::Ask { .. } | Answer::Task { .. }) => "certo, não fez nada",
            (false, true) => "perguntou à toa",
            (false, false) if want.iter().all(|w| got.contains(w)) => "certo, perguntando",
            (false, false) if matches!(answer, Answer::Ask { .. } | Answer::Task { .. }) => "PERGUNTOU SEM O CERTO",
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
