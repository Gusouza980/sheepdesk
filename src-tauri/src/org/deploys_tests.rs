use super::*;
use crate::assistant::Forge;

fn commit(sha: &str, parents: &[&str], message: &str) -> CommitInfo {
    CommitInfo { sha: sha.into(), parents: parents.iter().map(|p| p.to_string()).collect(), message: message.into(), at: 1 }
}

#[test]
fn padrao_da_tag() {
    for (p, yes, no) in [("v*", "v1.2", "beta-v1"), ("*-prod", "2026-prod", "2026-prod-2"), ("app/*/ok", "app/1/ok", "app/ok"), ("v1", "v1", "v10"), ("a*b*c", "a-b-b-c", "a-c-b"), ("*", "qualquer", "")] {
        assert!(glob(p, yes), "{p} {yes}");
        assert!(!glob(p, no) || no.is_empty(), "{p} {no}");
    }
    assert!(!glob("ab*b", "ab"), "o começo e o fim não dividem a mesma letra");
}

#[test]
fn o_numero_vem_da_mensagem() {
    let is = |m: &str, n: u64, t: &str| assert_eq!(from_message(m), Some((n, t.to_string())), "{m}");
    is("feat: login (#12)", 12, "feat: login");
    is("Merge pull request #7 from o/feat\n\nCorrige o login", 7, "Corrige o login");
    is("Merge branch 'x' into 'main'\n\nCorrige\n\nSee merge request g/s/r!31", 31, "Corrige");
    for none in ["feat: login", "volta o (#12) de ontem", "", "Merge branch 'main' into x", "x (#)", "x (#1a)"] {
        assert_eq!(from_message(none), None, "{none}");
    }
}

#[test]
fn uma_linha_por_pr() {
    let commits = [
        commit("c1", &["base"], "direto na main"),
        commit("w1", &["c1"], "trabalho"),
        commit("m1", &["c1", "w1"], "Merge pull request #1 from o/x\n\ntítulo do commit"),
        commit("s2", &["m1"], "feat: squash (#2)"),
        commit("r3a", &["s2"], "um (#3)"),
        commit("r3b", &["r3a"], "dois (#3)"),
        commit("k4", &["r3b"], "sem número"),
    ];
    let merged = [
        Merged { number: 1, title: "O título do\nPR".into(), url: "https://x/1".into(), shas: vec!["m1".into()] },
        Merged { number: 4, title: "Achado pelo commit".into(), url: "https://x/4".into(), shas: vec!["k4".into(), String::new()] },
    ];
    let got: Vec<_> = rows(&commits, &merged).into_iter().map(|r| (r.sha, r.number, r.title)).collect();
    let row = |s: &str, n: Option<u64>, t: &str| (s.to_string(), n, t.to_string());
    assert_eq!(got, [row("k4", Some(4), "Achado pelo commit"), row("r3b", Some(3), "dois"), row("s2", Some(2), "feat: squash"), row("m1", Some(1), "O título do PR"), row("c1", None, "direto na main")]);
}

#[test]
fn o_que_quem_lidera_escreve_e_conferido() {
    assert!(check_ref("tag", "v*").is_ok() && check_ref("tag", "app-*-prod").is_ok() && check_ref("branch", "release/prod").is_ok() && check_ref("manual", "").is_ok());
    for (m, r) in [("tag", ""), ("tag", "**"), ("tag", "-v*"), ("tag", "v *"), ("branch", "a*"), ("branch", ""), ("branch", "--x"), ("branch", "a..b"), ("deploy", "x")] {
        assert!(check_ref(m, r).is_err(), "{m} {r}");
    }
    assert!(check_sha(&"a1".repeat(20)).is_ok());
    for bad in ["HEAD", "a1a1a1a1", "", &"A1".repeat(20), &"g1".repeat(20)] {
        assert!(check_sha(bad).is_err(), "{bad}");
    }
}

#[test]
fn le_o_ambiente_do_servico() {
    let (head, old) = ("b".repeat(40), "a".repeat(40));
    let compare = json!({ "total_commits": 1, "commits": [{ "sha": head, "parents": [{ "sha": old }], "commit": { "message": "feat: novo (#5)", "committer": { "date": "2026-12-03T00:00:00Z" } } }] });
    let same = json!({ "total_commits": 0, "commits": [] });
    let (base, _) = crate::assistant::tests::fake_server(vec![
        ("/branches/main", 200, json!({ "commit": { "sha": head } }).to_string()),
        ("compare/aaaa", 200, compare.to_string()),
        ("compare/bbbb", 200, same.to_string()),
        ("/pulls?", 200, "[]".into()),
    ]);
    let site = Site::fake(Forge::GitHub(crate::github::GitHub::with_base(&base, Some("t".into()))));
    let env = |method: &str, r: &str, sha: Value| json!({ "id": "e", "method": method, "ref": r, "source": "", "published_sha": sha });
    let got = read(&site, &env("manual", "", json!(old)), "main").unwrap();
    assert_eq!((got.published.as_str(), got.source.as_str(), got.rows.len(), got.rows[0].number, got.ahead), ("aaaaaaaa", "main", 1, Some(5), 0));
    assert!(read(&site, &env("manual", "", json!(head)), "main").unwrap().rows.is_empty(), "tudo no ar");
    assert!(read(&site, &env("branch", "prod", Value::Null), "main").unwrap_err().contains("prod"), "a branch do ambiente sumiu");
}
