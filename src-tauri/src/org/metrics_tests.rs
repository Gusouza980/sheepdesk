use super::*;

fn sample(author: &str, first: Option<i64>, merge: i64, rounds: u64, lines: u64) -> Sample {
    Sample { author: author.into(), merged: 0, first_review: first, to_merge: merge, rounds, lines }
}

fn of(list: &[Sample]) -> Flow {
    flow(&list.iter().collect::<Vec<_>>(), false)
}

#[test]
fn amostra_pequena_nao_vira_numero() {
    let many = |people: &[&str], n: usize| (0..n).map(|i| sample(people[i % people.len()], Some(10), 20, 0, 5)).collect::<Vec<_>>();
    assert_eq!(of(&[]), Flow::FewPulls);
    assert_eq!(of(&many(&["a", "b", "c"], 4)), Flow::FewPulls);
    // Com uma ou duas pessoas, a média do time é a média de alguém.
    assert_eq!(of(&many(&["a"], 50)), Flow::FewPeople);
    assert_eq!(of(&many(&["a", "b"], 50)), Flow::FewPeople);
    assert!(matches!(of(&many(&["a", "b", "c"], 5)), Flow::Ok { pulls: 5, .. }));
}

#[test]
fn o_valor_do_meio() {
    let list = [sample("a", Some(10), 100, 0, 1), sample("b", Some(30), 200, 1, 2), sample("c", Some(20), 300, 3, 3), sample("a", None, 400, 0, 4), sample("b", None, 90_000, 0, 9_000)];
    assert_eq!(of(&list), Flow::Ok { pulls: 5, first_review: None, to_merge: 300, no_changes: 60, rounds: 0.8, lines: 3, partial: false }, "só três tiveram review");
    let mut more = list.to_vec();
    more.extend([sample("a", Some(40), 1, 0, 1), sample("c", Some(50), 1, 0, 1)]);
    assert!(matches!(of(&more), Flow::Ok { first_review: Some(30), .. }));
}

#[test]
fn nada_de_pessoa_chega_a_tela() {
    let list = ["ana-secreta", "bia-secreta", "caio-secreto"].iter().cycle().take(9).map(|a| sample(a, Some(1), 2, 0, 3)).collect::<Vec<_>>();
    let out = Metrics { all: of(&list), projects: vec![ProjectFlow { project: "p".into(), flow: Some(of(&list)), error: None }] };
    let text = serde_json::to_string(&out).unwrap();
    assert!(!text.contains("secret") && !text.contains("author") && !text.contains("people"), "{text}");
}
