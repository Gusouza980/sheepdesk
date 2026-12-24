use super::*;
use crate::digest::{DoneCommits, DoneTask, Item, Section, Target, Yesterday};

fn item(kind: Kind, project: i64, title: &str) -> Item {
    Item { kind, project, name: "local".into(), title: title.into(), detail: "2h13".into(), lines: vec!["x".into()], at: Some(1), target: Target::Project }
}

fn digest() -> Digest {
    let task = |project, title: &str, done| DoneTask { project, name: "nome-local".into(), title: title.into(), done, seconds: 7380 };
    Digest {
        day: "2026-12-29".into(), generated_at: 0,
        need: Section::of(vec![item(Kind::Approval, 1, "aprovação-ia"), item(Kind::Review, 1, "PR do colega"), item(Kind::PullBlocked, 1, "meu PR"), item(Kind::TaskToday, 1, "tarefa de hoje"), item(Kind::TaskToday, 2, "pessoal-hoje")]),
        happened: Section::of(vec![item(Kind::AiDone, 1, "ia-terminou"), item(Kind::AiFailed, 1, "ia-falhou"), item(Kind::Commits, 1, "commits-dos-outros"), item(Kind::Merged, 1, "mesclado")]),
        remember: Section::of(vec![item(Kind::Dirty, 1, "mudanças-locais"), item(Kind::Unpushed, 2, "pessoal-branch")]),
        yesterday: Yesterday {
            commits: vec![DoneCommits { project: 1, name: "nome-local".into(), count: 47, subjects: vec!["corrige login".into(), "corrige login".into()] }, DoneCommits { project: 2, name: "segredo-pessoal".into(), count: 3, subjects: vec!["commit-pessoal".into()] }],
            tasks: vec![task(1, "entregue", true), task(1, "em andamento", false), task(2, "tarefa-pessoal", true)],
            seconds: 99999,
        },
        fetched: vec![], missing: vec![], projects: 2,
    }
}

#[test]
fn o_rascunho_so_tem_o_que_e_da_organizacao_e_nenhuma_metrica() {
    let names = HashMap::from([(1, "Api".to_string())]);
    for (lang, head) in [(crate::i18n::Lang::Pt, "Ontem:"), (crate::i18n::Lang::En, "Yesterday:")] {
        let text = crate::i18n::with(lang, lang, || draft(&digest(), &names));
        assert!(text.starts_with(head), "{text}");
        for has in ["- Api: corrige login", "- Api: entregue", "- Api: em andamento", "- Api: tarefa de hoje", "PR do colega", "meu PR"] {
            assert!(text.contains(has), "{has}: {text}");
        }
        assert_eq!(text.matches("corrige login").count(), 1);
        for never in ["pessoal", "nome-local", "local", "47", "99999", "7380", "2h", "ia-", "commits-dos-outros", "mudanças-locais", "mesclado"] {
            assert!(!text.contains(never), "{never}: {text}");
        }
        assert!(!text.chars().any(|c| c.is_ascii_digit()), "nenhum número: {text}");
    }
    assert_eq!(draft(&digest(), &HashMap::new()), "");
}

#[test]
fn so_entram_os_projetos_que_o_time_ve() {
    let snapshot = json!({ "projects": [
        { "id": "a", "repo_key": "github.com/t/a", "name": "A", "everyone": true, "teams": [] },
        { "id": "b", "repo_key": "github.com/t/b", "name": "B", "everyone": false, "teams": ["red"] },
        { "id": "c", "repo_key": "github.com/t/c", "name": "C", "everyone": false, "teams": ["blue"] },
        { "id": "d", "repo_key": "github.com/t/d", "name": "D", "everyone": false, "teams": [] },
    ] });
    assert_eq!(visible_to(&snapshot, "red").into_iter().map(|(id, ..)| id).collect::<Vec<_>>(), ["a", "b"]);
}

#[test]
fn com_segredo_nada_e_publicado() {
    let (out, hidden) = ready("ajustei DB_PASSWORD=hunter2hunter2", "nada");
    assert!(hidden && !out.sent && !out.body.contains("hunter2"));
    let (out, hidden) = ready(&out.body, &out.blockers);
    assert!(!hidden && out.sent);
}
