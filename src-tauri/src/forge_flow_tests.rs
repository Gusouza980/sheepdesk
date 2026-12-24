use super::*;
use crate::assistant::tests::fake_server;

fn commit(sha: &str, parents: &[&str], message: &str) -> CommitInfo {
    CommitInfo { sha: sha.into(), parents: parents.iter().map(|p| p.to_string()).collect(), message: message.into(), at: 1 }
}

fn shas<'a>(list: &[&'a CommitInfo]) -> Vec<&'a str> {
    list.iter().map(|c| c.sha.as_str()).collect()
}

#[test]
fn a_linha_principal_segue_o_primeiro_pai() {
    // m1 -- m2 (merge de b1, b2) -- s3
    let list = [commit("m1", &["base"], ""), commit("b1", &["m1"], ""), commit("b2", &["b1"], ""), commit("m2", &["m1", "b2"], ""), commit("s3", &["m2"], "")];
    assert_eq!(shas(&mainline(&list)), ["s3", "m2", "m1"]);
    assert!(mainline(&[]).is_empty());
    // Uma lista impossível, com volta, não prende o app.
    assert_eq!(shas(&mainline(&[commit("a", &["b"], ""), commit("b", &["a"], "")])), Vec::<&str>::new());
}

fn opinion(author: &str, verdict: Verdict, at: &str) -> Opinion {
    Opinion { author: author.into(), verdict, at: at.into(), sha: String::new(), body: String::new(), url: String::new() }
}

#[test]
fn o_tempo_conta_de_quando_ficou_pronto_e_so_do_review_de_outra_pessoa() {
    let t = |s: &str| epoch(&format!("2026-12-01T{s}Z"));
    let opinions = [
        opinion("Ana", Verdict::Comment, "2026-12-01T10:05:00Z"),
        opinion("bia", Verdict::Changes, "2026-12-01T12:00:00Z"),
        opinion("bia", Verdict::Approve, "2026-12-01T13:00:00Z"),
    ];
    let s = sample("ana", t("08:00:00"), t("10:00:00"), t("14:00:00"), &opinions, 9);
    assert_eq!((s.first_review, s.to_merge, s.rounds, s.lines), (Some(7200), 14_400, 1, 9));
    // Depois do merge não é o review que o PR esperou.
    assert_eq!(sample("ana", t("08:00:00"), 0, t("09:00:00"), &opinions, 0).first_review, None);
}

fn github(routes: Vec<(&'static str, u16, String)>) -> (Forge, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let (base, seen) = fake_server(routes);
    (Forge::GitHub(GitHub::with_base(&base, Some("t".into()))), seen)
}

fn gitlab(routes: Vec<(&'static str, u16, String)>) -> (Forge, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let (base, seen) = fake_server(routes);
    (Forge::GitLab(GitLab::with_base(&base, Some("t".into()))), seen)
}

fn gh_issue(number: u64, state: &str, who: &[&str]) -> Value {
    json!({ "number": number, "title": "Login", "state": state, "body": null, "html_url": "https://github.com/o/r/issues/7", "user": { "login": "ana" }, "assignees": who.iter().map(|w| json!({ "login": w })).collect::<Vec<_>>(), "labels": [], "updated_at": "2026-12-01T00:00:00Z" })
}

#[test]
fn issues_do_github() {
    let mixed = json!([gh_issue(7, "open", &["ana"]), { "number": 8, "title": "um PR", "pull_request": {} }]);
    let (forge, seen) = github(vec![
        ("GET /repos/o/r/issues?", 200, mixed.to_string()),
        ("GET /repos/o/r/issues/8", 200, json!({ "number": 8, "pull_request": {} }).to_string()),
        ("PATCH /repos/o/r/issues/7", 200, gh_issue(7, "open", &[]).to_string()),
        ("POST /repos/o/r/issues", 201, gh_issue(9, "open", &["bia"]).to_string()),
    ]);
    let got = forge.issues("o", "r").unwrap();
    assert_eq!((got.items.iter().map(|i| i.number).collect::<Vec<_>>(), got.more), (vec![7], false));
    assert!(forge.issue("o", "r", 8).is_err(), "PR não é tarefa");
    assert!(forge.assign_issue("o", "r", 7, "bia").unwrap_err().contains("@bia"), "o GitHub ignorou o responsável");
    assert_eq!(forge.create_issue("o", "r", "T", "B", Some("bia")).unwrap().number, 9);
    let sent = seen.lock().unwrap().iter().find(|l| l.starts_with("POST")).unwrap().clone();
    assert!(sent.contains(r#""assignees":["bia"]"#) && sent.contains(r#""title":"T""#), "{sent}");

    // Sem login não há o que tentar, e nada sai.
    let (base, seen) = fake_server(vec![]);
    let nobody = Forge::GitHub(GitHub::with_base(&base, None));
    assert!(nobody.create_issue("o", "r", "T", "", None).is_err() && nobody.close_issue("o", "r", 7).is_err() && nobody.assign_issue("o", "r", 7, "x").is_err());
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn issues_do_gitlab() {
    let issue = |who: &[&str]| json!({ "iid": 7, "title": "Login", "state": "opened", "description": "", "web_url": "https://gitlab.com/g/r/-/issues/7", "author": { "username": "ana" }, "assignees": who.iter().map(|w| json!({ "username": w })).collect::<Vec<_>>(), "labels": [], "updated_at": "2026-12-01T00:00:00Z" });
    let people = json!([{ "id": 5, "username": "bia", "state": "active" }, { "id": 6, "username": "saiu", "state": "blocked" }, { "id": 7, "username": "project_9_bot_x", "state": "active" }]);
    let (forge, seen) = gitlab(vec![("/members/all", 200, people.to_string()), ("PUT /", 200, issue(&["bia"]).to_string()), ("/issues/7", 200, issue(&[]).to_string())]);
    assert_eq!(forge.people("g", "r").unwrap(), ["bia"]);
    assert_eq!(forge.issue("g", "r", 7).unwrap().state, "open");
    assert_eq!(forge.assign_issue("g", "r", 7, "Bia").unwrap().assignees, ["bia"]);
    assert!(forge.assign_issue("g", "r", 7, "saiu").is_err());
    let writes: Vec<String> = seen.lock().unwrap().iter().filter(|l| l.starts_with("PUT")).cloned().collect();
    assert!(writes.len() == 1 && writes[0].contains(r#""assignee_ids":[5]"#), "{writes:?}");
}

#[test]
fn tags_branches_e_comparacao() {
    let refs = json!({ "data": { "repository": { "refs": { "nodes": [
        { "name": "v2", "target": { "__typename": "Tag", "oid": "objeto", "target": { "oid": "c2", "committedDate": "2026-12-02T00:00:00Z" } } },
        { "name": "v1", "target": { "__typename": "Commit", "oid": "c1", "committedDate": "2026-12-01T00:00:00Z", "author": { "name": "Ana", "user": { "login": "ana" } } } }
    ] } } } });
    let compare = json!({ "total_commits": 1, "commits": [{ "sha": "c3", "parents": [{ "sha": "c2" }], "commit": { "message": "x (#3)", "committer": { "date": "2026-12-03T00:00:00Z" } } }], "files": [{ "filename": "b", "previous_filename": "a" }] });
    let (forge, seen) = github(vec![("graphql", 200, refs.to_string()), ("/compare/", 200, compare.to_string()), ("/branches/prod", 200, json!({ "commit": { "sha": "p1" } }).to_string())]);
    let tags = forge.tags("o", "r").unwrap();
    assert_eq!(tags.iter().map(|t| (t.name.as_str(), t.sha.as_str(), t.author.as_str())).collect::<Vec<_>>(), [("v2", "c2", ""), ("v1", "c1", "ana")], "a tag anotada vale o commit, não o objeto");
    let range = forge.compare("o", "r", "feat/a b", "c3").unwrap();
    assert_eq!((range.files, range.more, range.commits[0].parents[0].as_str()), (vec!["b".to_string(), "a".to_string()], false, "c2"));
    assert!(seen.lock().unwrap().iter().any(|l| l.contains("/compare/feat%2Fa%20b...c3")));
    assert_eq!((forge.branch_tip("o", "r", "prod").unwrap(), forge.branch_tip("o", "r", "sumiu").unwrap()), (Some("p1".into()), None));
}

#[test]
fn amostras_do_github_sem_robos() {
    let pull = |author: &str, kind: &str, merged: &str| json!({ "createdAt": "2026-12-01T00:00:00Z", "mergedAt": merged, "updatedAt": merged, "additions": 3, "deletions": 2, "author": { "login": author, "__typename": kind }, "timelineItems": { "nodes": [] },
        "reviews": { "nodes": [{ "author": { "login": "ci", "__typename": "Bot" }, "state": "CHANGES_REQUESTED", "submittedAt": "2026-12-01T00:01:00Z" }, { "author": { "login": "bia", "__typename": "User" }, "state": "APPROVED", "submittedAt": "2026-12-01T01:00:00Z" }] } });
    let page = json!({ "data": { "repository": { "pullRequests": { "pageInfo": { "hasNextPage": false }, "nodes": [pull("ana", "User", "2026-12-01T02:00:00Z"), pull("renovate", "Bot", "2026-12-01T02:00:00Z"), pull("ana", "User", "2026-11-01T02:00:00Z")] } } } });
    let (forge, _) = github(vec![("graphql", 200, page.to_string())]);
    let got = forge.samples("o", "r", epoch("2026-11-20T00:00:00Z")).unwrap();
    assert_eq!(got.items, [Sample { author: "ana".into(), merged: epoch("2026-12-01T02:00:00Z"), first_review: Some(3600), to_merge: 7200, rounds: 0, lines: 5 }]);
}

#[test]
fn amostras_do_gitlab() {
    let mr = json!([{ "iid": 3, "created_at": "2026-12-01T00:00:00Z", "merged_at": "2026-12-01T05:00:00Z", "updated_at": "2026-12-01T05:00:00Z", "author": { "username": "ana" } }]);
    let note = |system: bool, who: &str, body: &str, at: &str| json!({ "id": format!("{who}{at}"), "individual_note": true, "notes": [{ "id": 1, "system": system, "body": body, "author": { "username": who }, "created_at": at }] });
    let talk = json!([note(true, "ana", "marked this merge request as **ready**", "2026-12-01T01:00:00Z"), note(true, "bia", "approved this merge request", "2026-12-01T03:00:00Z")]);
    let (forge, _) = gitlab(vec![("/discussions", 200, talk.to_string()), ("/diffs", 200, json!([{ "new_path": "a", "old_path": "a", "diff": "@@ -1 +1 @@\n-x\n+y\n" }]).to_string()), ("merge_requests?", 200, mr.to_string())]);
    let got = forge.samples("g", "r", epoch("2026-11-20T00:00:00Z")).unwrap();
    assert_eq!(got.items.len(), 1);
    let s = &got.items[0];
    assert_eq!((s.first_review, s.to_merge, s.lines), (Some(7200), 14_400, 2));
}
