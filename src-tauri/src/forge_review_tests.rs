use super::*;
use crate::assistant::tests::fake_server;

const PATCH: &str = "@@ -1,3 +1,4 @@\n fn login() {\n-    old();\n+    novo();\n+    run();\n }";

fn file(name: &str, patch: Option<&str>) -> PullFile {
    PullFile { filename: name.into(), previous_filename: None, status: "modified".into(), additions: 2, deletions: 1, patch: patch.map(str::to_string) }
}

fn op(author: &str, verdict: Verdict, sha: &str, at: &str) -> Opinion {
    Opinion { author: author.into(), verdict, at: at.into(), sha: sha.into(), body: String::new(), url: String::new() }
}

fn note(line: u32, old_side: bool) -> LineNote {
    LineNote { path: "src/login.rs".into(), line, old_side, body: "aqui".into() }
}

#[test]
fn divide_o_git_diff_em_arquivos() {
    let diff = "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,2 @@\n um\n-dois\n+++ parece cabeçalho\ndiff --git a/novo com espaço.txt b/novo com espaço.txt\nnew file mode 100644\n--- /dev/null\n+++ b/novo com espaço.txt\t\n@@ -0,0 +1 @@\n+oi\ndiff --git a/velho.md b/docs/novo.md\nsimilarity index 100%\nrename from velho.md\nrename to docs/novo.md\ndiff --git a/fora.rs b/fora.rs\ndeleted file mode 100644\n--- a/fora.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\ndiff --git a/i.png b/i.png\nBinary files a/i.png and b/i.png differ\n";
    let got = split_diff(diff);
    let flat: Vec<_> = got.iter().map(|f| (f.filename.as_str(), f.status.as_str(), f.additions, f.deletions, f.patch.is_some())).collect();
    assert_eq!(
        flat,
        [("src/a.rs", "modified", 1, 1, true), ("novo com espaço.txt", "added", 1, 0, true), ("docs/novo.md", "renamed", 0, 0, false), ("fora.rs", "removed", 0, 1, true), ("i.png", "modified", 1, 0, false)]
    );
    assert_eq!(got[2].previous_filename.as_deref(), Some("velho.md"));
}

#[test]
fn linhas_do_diff_nos_dois_lados() {
    assert_eq!(diff_lines(PATCH), [(Some(1), Some(1)), (Some(2), None), (None, Some(2)), (None, Some(3)), (Some(3), Some(4))]);
    let files = [file("src/login.rs", Some(PATCH))];
    assert!(check_notes(&files, &[note(3, false), note(2, true), note(4, false)]).is_ok());
    assert!(check_notes(&files, &[note(9, false)]).unwrap_err().contains("src/login.rs:9"));
    // Linha sem mudança só se comenta pelo lado novo.
    assert!(check_notes(&files, &[note(1, true)]).is_err());
}

#[test]
fn codeowners_vale_a_ultima_regra_e_cada_secao() {
    let text = "# donos\n* @geral\n*.js @front\n/docs/ @doc\napps/ @apps\nsrc/*.rs @rust # nota\n/build/logs/ @ops\n**/sql/** @dba\n/livre/\n";
    let own = |p: &str| owners(text, p).join(",");
    assert_eq!(own("a.txt"), "@geral");
    assert_eq!(own("x/y/a.js"), "@front");
    assert_eq!(own("docs/a/b.md"), "@doc");
    assert_eq!(own("x/docs/a.md"), "@geral");
    assert_eq!(own("x/apps/y.rs"), "@apps");
    assert_eq!((own("src/a.rs"), own("src/x/a.rs")), ("@rust".into(), "@geral".into()));
    assert_eq!(own("a/sql/b/c.sql"), "@dba");
    assert_eq!(own("livre/a"), "", "sem dono de propósito");
    let gitlab = "* @geral\n[Banco][2] @dba\n*.sql\n^[Docs]\n*.sql @doc\n";
    assert_eq!(owners(gitlab, "a.sql"), ["@geral", "@dba", "@doc"]);

    let mine = |c: &str, p: &str| owns(c, [p].into_iter(), "Ana");
    assert_eq!(mine("* @ana", "a"), Some(true));
    assert_eq!(mine("* @bia", "a"), Some(false));
    assert_eq!(mine("* @org/time", "a"), None, "time não dá para abrir daqui");
    assert_eq!(mine("/x @bia", "a"), None);
    // Um padrão feito para travar não trava.
    assert!(!matches(&"*a".repeat(100), &"a".repeat(900)));
}

#[test]
fn de_quem_e_a_vez() {
    use Verdict::*;
    let turn_of = |list: &[Opinion], asked: &[&str]| turn(false, &latest(list, "autor"), "novo", &asked.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(turn(true, &[], "novo", &[]), Turn::Draft);
    assert_eq!(turn_of(&[], &[]), Turn::Waiting);
    assert_eq!(turn_of(&[op("bia", Comment, "novo", "1")], &[]), Turn::Waiting);
    assert_eq!(turn_of(&[op("bia", Changes, "novo", "1")], &[]), Turn::Changes);
    assert_eq!(turn_of(&[op("bia", Changes, "velho", "1")], &[]), Turn::Again);
    assert_eq!(turn_of(&[op("bia", Changes, "novo", "1")], &["BIA"]), Turn::Again);
    // Comentar depois não desfaz o veredito, aprovar desfaz o pedido, e o próprio autor não conta.
    assert_eq!(turn_of(&[op("bia", Changes, "novo", "1"), op("bia", Comment, "novo", "2")], &[]), Turn::Changes);
    assert_eq!(turn_of(&[op("bia", Changes, "velho", "1"), op("bia", Approve, "novo", "2")], &[]), Turn::Approved);
    assert_eq!(turn_of(&[op("autor", Approve, "novo", "1")], &[]), Turn::Waiting);
    // Um aprovou, o outro ainda espera: não está aprovado.
    assert_eq!(turn_of(&[op("bia", Approve, "novo", "1"), op("caio", Changes, "novo", "2")], &[]), Turn::Changes);
}

#[test]
fn sinais_de_risco() {
    let got = |paths: &[&str], lines| signals(paths.iter().copied(), lines, LARGE);
    assert_eq!(got(&["db/migrations/1.sql"], 5), ["migration"]);
    assert_eq!(got(&["src/auth/token.rs", "tests/auth.rs"], 700), ["large", "auth"]);
    assert_eq!(got(&["package.json", ".github/workflows/ci.yml"], 4), ["dependencies", "pipeline"]);
    assert_eq!(got(&["src/a.rs"], 80), ["no_tests"]);
    assert!(got(&["src/author.rs", "src/a.test.ts"], 80).is_empty(), "author não é auth");
}

fn pull(value: Value) -> Pull {
    let (base, _) = fake_server(vec![("/repos/o/r/pulls/5 ", 200, value.to_string())]);
    GitHub::with_base(&base, Some("t".into())).pull("o", "r", 5).unwrap()
}

fn github_pull() -> Pull {
    pull(json!({ "number": 5, "title": "x", "user": { "login": "ana" }, "head": { "ref": "f", "sha": "abc" }, "base": { "ref": "main" }, "state": "open", "html_url": "https://g/5" }))
}

#[test]
fn github_manda_um_review_so_na_linha_certa() {
    let (base, seen) = fake_server(vec![("POST /repos/o/r/pulls/5/reviews", 200, json!({ "html_url": "https://github.com/o/r/pull/5#r1" }).to_string())]);
    let client = GitHub::with_base(&base, Some("t".into()));
    let sent = client.send_review("o", "r", &github_pull(), Verdict::Changes, "resumo", &[note(3, false), note(2, true)]).unwrap();
    assert_eq!((sent.url.as_deref(), sent.warning), (Some("https://github.com/o/r/pull/5#r1"), None));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "um pedido só: ou entra tudo, ou nada");
    let body: Value = serde_json::from_str(&seen[0][seen[0].find('{').unwrap()..]).unwrap();
    assert_eq!(body, json!({ "commit_id": "abc", "body": "resumo", "event": "REQUEST_CHANGES", "comments": [
        { "path": "src/login.rs", "line": 3, "side": "RIGHT", "body": "aqui" }, { "path": "src/login.rs", "line": 2, "side": "LEFT", "body": "aqui" }] }));
    assert!(GitHub::with_base(&base, None).send_review("o", "r", &github_pull(), Verdict::Approve, "", &[]).is_err(), "sem login não envia");
}

#[test]
fn github_fila_com_a_vez_e_o_tempo_de_espera() {
    let node = json!({ "number": 5, "title": "Login", "url": "https://github.com/o/r/pull/5", "isDraft": false, "createdAt": "2026-12-01T10:00:00Z", "additions": 40, "deletions": 2, "changedFiles": 1,
        "headRefName": "f", "baseRefName": "main", "headRefOid": "novo", "author": { "login": "ana" }, "reviewRequests": { "nodes": [{ "requestedReviewer": { "login": "eu" } }, { "requestedReviewer": {} }] },
        "latestOpinionatedReviews": { "nodes": [{ "author": { "login": "bia" }, "state": "CHANGES_REQUESTED", "submittedAt": "2026-12-02T10:00:00Z", "url": "", "commit": { "oid": "velho" } }] },
        "changes": { "totalCount": 2 }, "reviewThreads": { "nodes": [{ "isResolved": false }, { "isResolved": true }] }, "files": { "nodes": [{ "path": "src/auth/login.rs" }] },
        "commits": { "nodes": [{ "commit": { "committedDate": "2026-12-03T10:00:00Z", "statusCheckRollup": null } }] } });
    // Falta de permissão no CI vem como erro junto dos dados: a fila aparece mesmo assim.
    let answer = json!({ "data": { "viewer": { "login": "eu" }, "repository": { "pullRequests": { "nodes": [node] } } }, "errors": [{ "type": "FORBIDDEN", "message": "checks" }] });
    let (base, _) = fake_server(vec![("POST /graphql", 200, answer.to_string()), ("contents/.github/CODEOWNERS", 200, json!({ "content": "KiBAZXUK\n" }).to_string())]);
    let got = GitHub::with_base(&base, Some("t".into())).queue("o", "r", true, LARGE).unwrap();
    let e = &got[0];
    assert_eq!((e.turn, e.since.as_str(), e.ci, e.requested, e.mine, e.rounds, e.open_threads, e.owner), (Turn::Again, "2026-12-03T10:00:00Z", "none", true, false, 2, 1, Some(true)));
    assert_eq!(e.signals, ["auth", "no_tests"]);

    let (base, _) = fake_server(vec![("POST /graphql", 200, json!({ "data": { "repository": null }, "errors": [{ "type": "NOT_FOUND", "message": "no" }] }).to_string())]);
    assert!(absent(&GitHub::with_base(&base, Some("t".into())).queue("o", "r", false, LARGE).unwrap_err()));
}

#[test]
fn github_conversas_e_o_que_mudou() {
    let talk = json!({ "data": { "repository": { "pullRequest": {
        "reviews": { "nodes": [{ "author": null, "state": "APPROVED", "body": "ok", "submittedAt": "2026-12-01T10:00:00Z", "url": "javascript:alert(1)", "commit": { "oid": "a" } }, { "author": { "login": "x" }, "state": "PENDING" }] },
        "comments": { "nodes": [{ "id": "IC_1", "author": { "login": "bia" }, "body": "geral", "createdAt": "", "url": "https://g", "isMinimized": false }] },
        "reviewThreads": { "pageInfo": { "hasNextPage": false }, "nodes": [{ "id": "PRRT_1", "isResolved": false, "isOutdated": true, "path": "a.rs", "line": null, "originalLine": 7, "diffSide": "RIGHT", "comments": { "nodes": [{ "author": { "login": "bia" }, "body": "troque", "createdAt": "", "url": "" }] } }] } } } } });
    let compare = json!({ "status": "ahead", "files": [{ "filename": "a.rs", "status": "modified", "additions": 1, "deletions": 0, "patch": "@@ -1 +1,2 @@\n a\n+b" }, { "filename": "veio-da-main.rs", "status": "modified", "additions": 1, "deletions": 0 }] });
    let (base, seen) = fake_server(vec![("POST /graphql", 200, talk.to_string()), ("compare/aaa...bbb", 200, compare.to_string()), ("compare/ccc...bbb", 200, json!({ "status": "diverged", "files": [] }).to_string())]);
    let client = GitHub::with_base(&base, Some("t".into()));
    let got = client.talk("o", "r", 5).unwrap();
    assert_eq!((got.opinions.len(), got.opinions[0].author.as_str(), got.opinions[0].url.as_str()), (1, "ghost", ""));
    assert_eq!((got.threads[0].line, got.threads[0].resolved, got.threads[0].outdated), (Some(7), Some(false), true));
    assert_eq!((got.threads[1].path.as_deref(), got.threads[1].resolved), (None, None));

    let all = [file("a.rs", None)];
    let since = client.since("o", "r", "aaa", "bbb", &all).unwrap();
    assert_eq!((since.files.len(), since.rewritten), (1, false), "o merge da main não conta");
    assert!(client.since("o", "r", "ccc", "bbb", &all).unwrap().rewritten);
    assert!(client.since("o", "r", "sumiu", "bbb", &all).unwrap().rewritten);

    client.reply("PRRT_1", "feito").unwrap();
    client.resolve("PRRT_1", false).unwrap();
    let seen = seen.lock().unwrap();
    assert!(seen[seen.len() - 2].contains("addPullRequestReviewThreadReply") && seen[seen.len() - 1].contains("unresolveReviewThread"));
}

#[test]
fn enterprise_usa_o_graphql_do_servidor() {
    let (base, seen) = fake_server(vec![("POST /api/graphql", 200, json!({ "data": { "viewer": { "login": "eu" }, "repository": { "pullRequests": { "nodes": [] } } } }).to_string())]);
    assert!(GitHub::with_base(&format!("{base}/api/v3"), Some("t".into())).queue("o", "r", true, LARGE).unwrap().is_empty());
    assert!(seen.lock().unwrap()[0].starts_with("POST /api/graphql "));
}

// GitLab

const MR: &str = "/api/v4/projects/g%2Fr/merge_requests/5";

fn merge(sha: &str) -> String {
    json!({ "iid": 5, "title": "Login", "author": { "username": "ana" }, "source_branch": "f", "target_branch": "main", "sha": sha, "state": "opened", "draft": false, "web_url": "https://gl/g/r/-/merge_requests/5",
        "created_at": "2026-12-01T10:00:00Z", "diff_refs": { "base_sha": "b", "start_sha": "s", "head_sha": sha }, "head_pipeline": { "status": "success" } })
    .to_string()
}

fn gitlab_pull(sha: &str) -> Pull {
    gitlab::pull(&serde_json::from_str(&merge(sha)).unwrap())
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// (rota, status, resposta) sobre o MR 5.
fn mr(list: &[(&str, &str, u16, Value)]) -> Vec<(&'static str, u16, String)> {
    let mut out: Vec<(&'static str, u16, String)> = list.iter().map(|(m, p, s, v)| (leak(format!("{m} {MR}{p}")), *s, v.to_string())).collect();
    out.push((leak(format!("GET {MR} ")), 200, merge("abc")));
    out.push(("GET /api/v4/user ", 200, json!({ "username": "eu" }).to_string()));
    out
}

fn sent(seen: &std::sync::Mutex<Vec<String>>) -> Vec<String> {
    seen.lock().unwrap().iter().filter(|r| !r.starts_with("GET")).map(|r| r.replace(MR, "").replace(" HTTP/1.1", "")).collect()
}

#[test]
fn gitlab_publica_os_rascunhos_juntos_e_confere_o_estado() {
    let files = [file("src/login.rs", Some(PATCH))];
    let (base, seen) = fake_server(mr(&[
        ("GET", "/draft_notes?", 200, json!([])),
        ("POST", "/draft_notes/bulk_publish", 204, json!({})),
        ("POST", "/draft_notes", 201, json!({ "id": 1 })),
        ("GET", "/reviewers", 200, json!([{ "user": { "username": "eu" }, "state": "requested_changes" }])),
    ]));
    let client = GitLab::with_base(&base, Some("t".into()));
    let got = client.send_review("g", "r", &gitlab_pull("abc"), Verdict::Changes, "resumo", &[note(4, false), note(2, true)], &files).unwrap();
    assert_eq!(got.warning, None);
    let sent = sent(&seen);
    assert_eq!(sent.len(), 4);
    let body: Value = serde_json::from_str(&sent[0][sent[0].find('{').unwrap()..]).unwrap();
    // Linha sem mudança: os dois números. Removida: só o antigo.
    assert_eq!((&body["position"]["old_line"], &body["position"]["new_line"]), (&json!(3), &json!(4)));
    let body: Value = serde_json::from_str(&sent[1][sent[1].find('{').unwrap()..]).unwrap();
    assert_eq!((&body["position"]["old_line"], &body["position"]["new_line"]), (&json!(2), &Value::Null));
    assert!(sent[3].starts_with("POST /draft_notes/bulk_publish") && sent[3].contains("requested_changes"));
}

#[test]
fn gitlab_falha_no_meio_apaga_o_que_criou() {
    let files = [file("src/login.rs", Some(PATCH))];
    let (base, seen) = fake_server(mr(&[
        ("GET", "/draft_notes?", 200, json!([])),
        ("POST", "/draft_notes/bulk_publish", 500, json!({ "message": "caiu" })),
        ("POST", "/draft_notes", 201, json!({ "id": 7 })),
        ("DELETE", "/draft_notes/7", 204, json!({})),
    ]));
    let client = GitLab::with_base(&base, Some("t".into()));
    assert!(client.send_review("g", "r", &gitlab_pull("abc"), Verdict::Comment, "resumo", &[], &files).is_err());
    assert!(sent(&seen).last().unwrap().starts_with("DELETE /draft_notes/7"));
    // O autor enviou commit novo depois da leitura: nem começa.
    let before = sent(&seen).len();
    assert_eq!(client.send_review("g", "r", &gitlab_pull("outro"), Verdict::Approve, "", &[], &files).unwrap_err(), moved());
    assert_eq!(sent(&seen).len(), before);
}

#[test]
fn gitlab_nao_publica_rascunho_alheio_ao_envio_e_conta_a_aprovacao_que_falhou() {
    let files = [file("src/login.rs", Some(PATCH))];
    let (base, seen) = fake_server(mr(&[
        ("GET", "/draft_notes?", 200, json!([{ "id": 99 }])),
        ("PUT", "/draft_notes/1/publish", 204, json!({})),
        ("POST", "/draft_notes", 201, json!({ "id": 1 })),
        ("POST", "/approve", 403, json!({ "message": "no" })),
    ]));
    let client = GitLab::with_base(&base, Some("t".into()));
    let got = client.send_review("g", "r", &gitlab_pull("abc"), Verdict::Approve, "ok", &[], &files).unwrap();
    assert!(got.warning.unwrap().contains("a aprovação não"));
    let sent = sent(&seen);
    assert!(!sent.iter().any(|r| r.contains("bulk_publish") || r.contains("/99")));
    assert!(sent.last().unwrap().contains(r#""sha":"abc""#), "aprova só o commit lido");
    // Só aprovar, sem texto: a falha é erro, nada foi publicado.
    assert!(client.send_review("g", "r", &gitlab_pull("abc"), Verdict::Approve, "", &[], &files).is_err());
}

#[test]
fn gitlab_le_vereditos_conversas_e_a_fila() {
    let discussions = json!([
        { "id": "d1", "notes": [{ "id": 1, "system": true, "body": "requested changes", "author": { "username": "bia" }, "created_at": "2026-12-02T10:00:00Z" }] },
        { "id": "d2", "notes": [{ "id": 2, "system": true, "body": "approved this merge request", "author": { "username": "caio" }, "created_at": "2026-12-02T11:00:00Z" }] },
        { "id": "d3", "notes": [{ "id": 3, "system": false, "body": "troque", "author": { "username": "bia" }, "created_at": "2026-12-02T10:00:00Z", "resolvable": true, "resolved": false, "position": { "new_path": "a.rs", "new_line": 7, "old_line": null, "head_sha": "velho" } }] },
        { "id": "d4", "notes": [{ "id": 4, "system": false, "body": "geral", "author": { "username": "ana" }, "created_at": "2026-12-02T10:00:00Z", "resolvable": false }] }
    ]);
    let routes = |state: &str| {
        let mut r = mr(&[
            ("GET", "/approvals", 200, json!({ "approved_by": [] })),
            ("GET", "/reviewers", 200, json!([{ "user": { "username": "bia" }, "state": state }, { "user": { "username": "eu" }, "state": "unreviewed" }])),
            ("GET", "/versions", 200, json!([{ "created_at": "2026-12-03T10:00:00.000Z", "head_commit_sha": "abc" }, { "created_at": "2026-12-01T10:00:00.000Z", "head_commit_sha": "velho" }])),
            ("GET", "/discussions", 200, discussions.clone()),
            ("GET", "/diffs", 200, json!([{ "old_path": "a.rs", "new_path": "a.rs", "diff": "@@ -1 +1,2 @@\n a\n+b" }])),
        ]);
        r.insert(0, ("merge_requests?state=opened", 200, format!("[{}]", merge("abc"))));
        r
    };
    let (base, _) = fake_server(routes("requested_changes"));
    let client = GitLab::with_base(&base, Some("t".into()));
    let talk = client.talk("g", "r", 5).unwrap();
    let verdicts: Vec<_> = talk.opinions.iter().filter(|o| o.verdict != Verdict::Comment).map(|o| (o.author.as_str(), o.verdict, o.sha.as_str())).collect();
    // A aprovação do caio foi retirada; o pedido da bia vale e foi feito sobre a versão velha.
    assert_eq!(verdicts, [("bia", Verdict::Changes, "velho")]);
    assert_eq!((talk.threads[0].resolved, talk.threads[0].outdated, talk.threads[0].url.as_str()), (Some(false), true, "https://gl/g/r/-/merge_requests/5#note_3"));
    assert_eq!(talk.threads[1].resolved, None);

    let e = &client.queue("g", "r", false, LARGE).unwrap()[0];
    assert_eq!((e.turn, e.ci, e.rounds, e.open_threads, e.requested, e.additions, e.since.as_str()), (Turn::Again, "ok", 1, 1, true, 1, "2026-12-03T10:00:00.000Z"));
    // O autor pediu revisão de novo: o revisor volta a "unreviewed", e a vez também.
    let (base, _) = fake_server(routes("unreviewed"));
    assert_eq!(GitLab::with_base(&base, Some("t".into())).queue("g", "r", false, LARGE).unwrap()[0].turn, Turn::Again);
}
