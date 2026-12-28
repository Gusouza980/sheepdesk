use super::*;

const A: &str = "aaaaaaaa-0000-0000-0000-000000000001";
const B: &str = "bbbbbbbb-0000-0000-0000-000000000002";

fn row(id: &str, user: &str, k: &Keys) -> Value {
    json!({ "id": id, "user_id": user, "name": "pc\u{202e}x", "receive_key": base64_encode(k.device().receive_key()), "sign_key": base64_encode(k.device().sign_key()) })
}

#[test]
fn le_bytes_da_funcao_e_da_tabela() {
    assert_eq!(bytes(&json!("\\x00ff10")), [0, 255, 16]);
    assert_eq!(bytes(&json!("AP8Q")), [0, 255, 16]);
    assert!(bytes(&json!("\\xzz")).is_empty() && bytes(&json!("não")).is_empty() && bytes(&Value::Null).is_empty());
}

#[test]
fn o_resumo_diz_o_que_falta_neste_computador() {
    let (mine, theirs) = (Keys::generate("o", A), Keys::generate("o", B));
    let state = json!({
        "publishes": ["p"],
        "devices": [row("d1", A, &mine), row("d2", B, &theirs)],
        "versions": [{ "project_id": "p", "number": 3, "author_id": B, "created_at": "x" }, { "project_id": "p", "number": 2, "author_id": A, "created_at": "w" }],
        "grants": [{ "project_id": "p", "number": 2, "device_id": "d1", "eligible": true }, { "project_id": "p", "number": 3, "device_id": "d2", "eligible": false }],
        "requests": [{ "project_id": "p", "device_id": "d1", "created_at": "y" }],
    });
    let all = overview(&state, "o", &["p".into(), "q".into()], Some(&mine));
    let p = &all[0];
    assert_eq!((p.number, p.author.as_str(), p.publishes, p.mine), (3, B, true, "requested"), "a liberação da versão 2 não abre a 3");
    assert!(p.requests[0].here && p.requests[0].code == mine.device().code() && p.requests[0].computer == "pc⟦U+202E⟧x");
    assert!(p.released.len() == 1 && !p.released[0].here && !p.released[0].eligible);
    assert_eq!((all[1].number, all[1].mine, all[1].publishes), (0, "none", false));
    // Outras chaves, por exemplo depois de formatar: é outro computador.
    assert_eq!(overview(&state, "o", &["p".into()], None)[0].mine, "none");
}

#[test]
fn o_que_vai_para_voce() {
    let (mine, theirs) = (Keys::generate("o", A), Keys::generate("o", B));
    let version = |p: &str, n: u32| json!({ "project_id": p, "number": n, "author_id": B, "created_at": "x" });
    let grant = |p: &str, n: u32| json!({ "project_id": p, "number": n, "device_id": "d1", "eligible": true });
    let state = json!({
        "publishes": ["p", "r"],
        "devices": [row("d1", A, &mine), row("d2", B, &theirs)],
        "versions": [version("p", 3), version("q", 1), version("r", 1), version("s", 1)],
        "grants": [grant("p", 3), grant("s", 1)],
        "requests": [{ "project_id": "p", "device_id": "d2", "created_at": "y" }, { "project_id": "r", "device_id": "d1", "created_at": "y" }, { "project_id": "r", "device_id": "d2", "created_at": "z" }],
        "left": [{ "project_id": "p", "user_id": "u", "name": "Fabi", "numbers": [1, 2] }, { "project_id": "q", "user_id": "u", "name": "Fabi", "numbers": [1] }],
    });
    let ids = ["p", "q", "r", "s"].map(String::from);
    let had: BTreeMap<String, Option<u32>> = [("p", Some(2)), ("q", None), ("r", None), ("s", Some(1))].map(|(p, n)| (p.to_string(), n)).into();
    let ready = |p: &str, number, open| News::Ready { project: p.into(), number, open, author: B.into(), at: "x".into() };
    let asked = |p: &str, at: &str, can| News::Asked { project: p.into(), device: "d2".into(), user: B.into(), at: at.into(), can };
    let got = news_in(overview(&state, "o", &ids, Some(&mine)), &had, true);
    // `r`: já pediu, não há o que fazer; `s`: já tem a versão. O próprio pedido não é para ele mesmo liberar.
    assert_eq!(got, [ready("p", 3, true), asked("p", "y", true), News::Left { project: "p".into(), user: "u".into(), name: "Fabi".into(), number: 2 }, ready("q", 1, false), asked("r", "z", false)]);
    // Sem pasta aqui, ou sem o cofre, só o que depende de quem publica.
    let got = news_in(overview(&state, "o", &ids, None), &had, false);
    assert!(got.iter().all(|n| !matches!(n, News::Ready { .. })) && got.len() == 4, "{got:?}");
    assert!(news_in(overview(&state, "o", &ids, Some(&mine)), &BTreeMap::new(), true).iter().all(|n| !matches!(n, News::Ready { .. })));
}
