use super::*;

fn texts() -> Texts {
    Texts { title: " Loja\nfora ".into(), environment: "produção".into(), severity: "high".into(), ..Default::default() }
}

#[test]
fn so_abre_o_que_a_previa_mostrou() {
    let secret = concat!("DB_PASSWORD=", "hunter2hunter2");
    let (t, hidden) = clean(&Texts { error: secret.into(), owner: Some(String::new()), ..texts() }).unwrap();
    assert_eq!((t.title.as_str(), hidden, t.owner.clone()), ("Loja fora", vec!["error"], None));
    assert!(!t.error.contains("hunter2"));
    assert_eq!(clean(&t).unwrap(), (t.clone(), vec![]), "limpar de novo não muda nada");
    let signed = sign("p", &t);
    assert_ne!(sign("q", &t), signed);
    assert_ne!(sign("p", &Texts { severity: "low".into(), ..t.clone() }), signed);
    assert_ne!(sign("p", &Texts { owner: Some("x".into()), ..t.clone() }), signed);
    assert!(clean(&Texts { title: " ".into(), ..texts() }).is_err() && clean(&Texts { severity: "grave".into(), ..texts() }).is_err());
    assert!(clean(&Texts { error: "x".repeat(8001), ..texts() }).is_err() && clean(&Texts { fix: "x".repeat(4001), ..texts() }).is_err());
}

#[test]
fn nota_com_previa() {
    let n = note("i", "log", concat!("GET /x\nAuthorization: Bearer ", "abcdefghijklmnop", "qrstuvwxyz123456")).unwrap();
    assert!(n.hidden && !n.body.contains("abcdefghijklmnop"));
    assert_ne!(note("i", "note", &n.body).unwrap().token, n.token, "o tipo faz parte da prévia");
    assert!(note("i", "note", " \n ").is_err() && note("i", "log", &"x".repeat(8001)).is_err());
}

#[test]
fn a_busca_leva_so_palavras() {
    let got = words("Error: Conexão recusada em 10.0.0.5:5432 às 12:03, pedido 8f3a9c2e11 (tabela pedidos_itens) conexao");
    assert_eq!(got, ["conexao", "recusada", "pedido", "tabela", "pedidos_itens"]);
    let secret = concat!("password=", "SuperSegredoLongo99", " falhou o login");
    assert!(!words(secret).iter().any(|w| w.contains("supersegredo")), "{:?}", words(secret));
    assert!(words("a 12 ?? -- error").is_empty());
    assert_eq!(words(&(0..50).map(|i| format!("palavra{} ", char::from(b'a' + i % 26).to_string().repeat(1 + i as usize / 26))).collect::<String>()).len(), 20);
    assert!(alike(2, 6) && alike(5, 15) && !alike(1, 1) && !alike(2, 7));
}
