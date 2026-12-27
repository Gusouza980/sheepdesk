use super::*;

pub const ORG: &str = "aaaaaaaa-2222-3333-4444-555555555555";

fn place(number: u32) -> Place {
    Place { org: ORG.into(), project: "projeto".into(), number }
}

fn local() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db
}

fn trust<'a>(db: &'a Connection, account: &'a str) -> Trust<'a> {
    Trust { db, server: "https://a", account }
}

fn mine(grants: &[(Device, Grant)], who: &Keys) -> Grant {
    grants.iter().find(|(d, _)| d == who.device()).unwrap().1.clone()
}

/// O texto de propósito não aparece em lugar nenhum do que sai.
const TEXT: &[u8] = b"DB_PASSWORD=senha-que-nao-pode-vazar .env config/local.php";

#[test]
fn publica_libera_e_abre_so_para_quem_foi_liberado() {
    let (ana, bia, davi) = (Keys::generate(ORG, "ana"), Keys::generate(ORG, "bia"), Keys::generate(ORG, "davi"));
    let (a, b, d) = (local(), local(), local());
    let (ta, tb, td) = (trust(&a, "ana"), trust(&b, "bia"), trust(&d, "davi"));
    let (version, grants) = publish(&ana, &place(1), TEXT, &[bia.device().clone()]).unwrap();
    assert_eq!(grants.len(), 2, "a de quem publica entra sozinha");
    assert!(grants.iter().all(|(_, g)| g.wrapped.len() == WRAPPED && g.signature.len() == 64));
    for part in ["DB_PASSWORD", "senha", ".env", "local.php"] {
        assert!(!version.content.windows(part.len()).any(|w| w == part.as_bytes()), "{part}");
    }
    assert_eq!(&*open(&ana, &ta, &version, &mine(&grants, &ana)).unwrap(), TEXT);

    // Bia só abre depois de comparar o código de quem liberou.
    let hers = mine(&grants, &bia);
    let Err(Refusal::Unknown(who)) = open(&bia, &tb, &version, &hers) else { panic!() };
    assert_eq!(who.code(), ana.device().code());
    tb.confirm(ana.device()).unwrap();
    assert_eq!(&*open(&bia, &tb, &version, &hers).unwrap(), TEXT);

    // Davi não foi liberado: nem a liberação da Bia, nem confiar em todos ajuda.
    td.confirm(ana.device()).unwrap();
    td.confirm(bia.device()).unwrap();
    assert_eq!(open(&davi, &td, &version, &hers), Err(Refusal::Tampered));
    // Bia libera Davi, que abre por ter confirmado a Bia, sem precisar confirmar a Ana.
    td.db.execute("DELETE FROM org_config_trust WHERE device = ?1", [&ana.device().digest()[..]]).unwrap();
    let his = release(&bia, &tb, &version, &hers, davi.device()).unwrap();
    assert_eq!(&*open(&davi, &td, &version, &his).unwrap(), TEXT);
    // Quem não abre não libera.
    assert!(release(&davi, &trust(&local(), "davi"), &version, &his, bia.device()).is_err());
}

#[test]
fn qualquer_byte_trocado_e_recusado() {
    let (ana, bia) = (Keys::generate(ORG, "ana"), Keys::generate(ORG, "bia"));
    let db = local();
    let t = trust(&db, "bia");
    t.confirm(ana.device()).unwrap();
    let (version, grants) = publish(&ana, &place(1), TEXT, &[bia.device().clone()]).unwrap();
    let grant = mine(&grants, &bia);
    let flips = |bytes: &[u8]| -> Vec<Vec<u8>> {
        let mut all: Vec<Vec<u8>> = (0..bytes.len()).map(|i| { let mut b = bytes.to_vec(); b[i] ^= 1; b }).collect();
        all.extend([bytes[1..].to_vec(), bytes[..bytes.len() - 1].to_vec(), [bytes, b"\0"].concat(), vec![]]);
        all
    };
    for content in flips(&version.content) {
        assert_eq!(open(&bia, &t, &Version { content, ..version.clone() }, &grant), Err(Refusal::Tampered));
    }
    for signature in flips(&version.signature) {
        assert_eq!(open(&bia, &t, &Version { signature, ..version.clone() }, &grant), Err(Refusal::Tampered));
    }
    for wrapped in flips(&grant.wrapped) {
        assert_eq!(open(&bia, &t, &version, &Grant { wrapped, ..grant.clone() }), Err(Refusal::Tampered));
    }
    for signature in flips(&grant.signature) {
        assert_eq!(open(&bia, &t, &version, &Grant { signature, ..grant.clone() }), Err(Refusal::Tampered));
    }
    assert!(open(&bia, &t, &version, &grant).is_ok(), "as recusas não estragam a verdadeira");
}

#[test]
fn nada_serve_em_outro_lugar() {
    let (ana, bia) = (Keys::generate(ORG, "ana"), Keys::generate(ORG, "bia"));
    let db = local();
    let t = trust(&db, "bia");
    t.confirm(ana.device()).unwrap();
    let to = [bia.device().clone()];
    let (one, g1) = publish(&ana, &place(1), TEXT, &to).unwrap();
    let (two, g2) = publish(&ana, &place(2), b"outra", &to).unwrap();
    let (g1, g2) = (mine(&g1, &bia), mine(&g2, &bia));
    for wrong in [Place { number: 2, ..place(1) }, Place { project: "outro".into(), ..place(1) }, Place { org: "outra".into(), ..place(1) }] {
        assert_eq!(open(&bia, &t, &Version { place: wrong, ..one.clone() }, &g1), Err(Refusal::Tampered));
    }
    assert_eq!(open(&bia, &t, &one, &g2), Err(Refusal::Tampered), "liberação de outra versão");
    assert_eq!(open(&bia, &t, &Version { content: two.content.clone(), ..one.clone() }, &g1), Err(Refusal::Tampered), "conteúdo de outra versão");
    // Outra pessoa como autora, mesmo com chaves de verdade.
    assert_eq!(open(&bia, &t, &Version { author: bia.device().clone(), ..one.clone() }, &g1), Err(Refusal::Tampered));
    // As mesmas chaves em nome de outra pessoa são outro computador, com outro código.
    let stolen = Device::parse(ORG, "zeca", ana.device().receive_key(), ana.device().sign_key()).unwrap();
    assert_ne!(stolen.code(), ana.device().code());
    assert_eq!(open(&bia, &t, &one, &Grant { by: stolen, ..g1.clone() }), Err(Refusal::Tampered));
}

/// Quem controla o banco troca tudo o que quiser, com chaves próprias e assinaturas válidas.
#[test]
fn o_dono_do_banco_nao_consegue_entregar_nem_ler() {
    let (ana, bia, mallory) = (Keys::generate(ORG, "ana"), Keys::generate(ORG, "bia"), Keys::generate(ORG, "ana"));
    let (a, b) = (local(), local());
    let (ta, tb) = (trust(&a, "ana"), trust(&b, "bia"));
    tb.confirm(ana.device()).unwrap();
    // Uma versão inteira falsa, em nome da Ana: o código é outro, e a tela pede para comparar.
    let (fake, grants) = publish(&mallory, &place(9), b"NODE_OPTIONS=--require ./x", &[bia.device().clone()]).unwrap();
    let Err(Refusal::Unknown(who)) = open(&bia, &tb, &fake, &mine(&grants, &bia)) else { panic!() };
    assert_ne!(who.code(), ana.device().code());
    // A falsa não conta como vista: a verdadeira, de número menor, ainda abre.
    let (one, grants) = publish(&ana, &place(1), TEXT, &[bia.device().clone()]).unwrap();
    assert!(open(&bia, &tb, &one, &mine(&grants, &bia)).is_ok());

    // Um computador incluído na lista de liberados não entra na próxima versão.
    let print = hash(&one.content);
    let hers = mine(&grants, &bia);
    released_to(&ana, &ta, &place(1), &print, bia.device(), &hers).unwrap();
    assert_eq!(released_to(&ana, &ta, &place(1), &print, mallory.device(), &hers), Err(Refusal::Tampered), "liberação da Bia em nome de outro");
    let invented = wrap(&mallory, &place(1), &print, &Zeroizing::new([7; 32]), mallory.device()).unwrap();
    assert!(matches!(released_to(&ana, &ta, &place(1), &print, mallory.device(), &invented), Err(Refusal::Unknown(_))));
    // Liberar a Bia não faz dela alguém que responde pelo conteúdo.
    let by_bia = release(&bia, &tb, &one, &hers, mallory.device()).unwrap();
    assert!(matches!(released_to(&ana, &ta, &place(1), &print, mallory.device(), &by_bia), Err(Refusal::Unknown(_))));
    ta.confirm(bia.device()).unwrap();
    released_to(&ana, &ta, &place(1), &print, mallory.device(), &by_bia).unwrap();
}

#[test]
fn o_banco_nao_volta_no_tempo() {
    let (ana, bia) = (Keys::generate(ORG, "ana"), Keys::generate(ORG, "bia"));
    let db = local();
    let t = trust(&db, "bia");
    t.confirm(ana.device()).unwrap();
    let to = [bia.device().clone()];
    let (one, g1) = publish(&ana, &place(1), TEXT, &to).unwrap();
    let (two, g2) = publish(&ana, &place(2), TEXT, &to).unwrap();
    let (again, g3) = publish(&ana, &place(2), TEXT, &to).unwrap();
    assert!(open(&bia, &t, &one, &mine(&g1, &bia)).is_ok());
    assert!(open(&bia, &t, &two, &mine(&g2, &bia)).is_ok() && open(&bia, &t, &two, &mine(&g2, &bia)).is_ok());
    assert_eq!(open(&bia, &t, &one, &mine(&g1, &bia)), Err(Refusal::WentBack));
    assert_eq!(open(&bia, &t, &again, &mine(&g3, &bia)), Err(Refusal::WentBack), "mesmo número, outro conteúdo");
    // Outra conta no mesmo computador não herda nem a confiança.
    assert!(matches!(open(&bia, &trust(&db, "outra"), &two, &mine(&g2, &bia)), Err(Refusal::Unknown(_))));
}

#[test]
fn cada_publicacao_usa_chaves_novas() {
    let ana = Keys::generate(ORG, "ana");
    let (one, g1) = publish(&ana, &place(1), TEXT, &[]).unwrap();
    let (two, g2) = publish(&ana, &place(1), TEXT, &[]).unwrap();
    assert_ne!(one.content[..NONCE], two.content[..NONCE]);
    assert_ne!(one.content[NONCE..], two.content[NONCE..]);
    assert_ne!(g1[0].1.wrapped[..POINT], g2[0].1.wrapped[..POINT]);
}

#[test]
fn o_codigo_e_estavel_e_nao_confunde_letras() {
    let ana = Keys::generate(ORG, "ana");
    let code = ana.device().code();
    assert_eq!((code.len(), code.split('-').count()), (24, 5));
    assert!(code.chars().all(|c| c == '-' || c.is_ascii_digit() || c.is_ascii_uppercase() && !"ILOU".contains(c)), "{code}");
    // Um valor fixo, conferido com outra implementação: mudar o cálculo mudaria o código de todos os computadores.
    let fixed = Keys::decode(ORG, "ana", &b64url(&[[1u8; 32], [2u8; 32]].concat())).unwrap();
    assert_eq!(fixed.device().code(), "X8WS-VXNS-7YQB-N0DY-Q5XJ");
    // Os campos não se misturam.
    assert_ne!(fields("x", &[b"ab", b"c"]), fields("x", &[b"a", b"bc"]));
}

#[test]
fn chave_invalida_nao_vira_computador() {
    let ana = Keys::generate(ORG, "ana");
    let (r, s) = (ana.device().receive_key(), ana.device().sign_key());
    assert!(Device::parse(ORG, "ana", r, s).is_some());
    let mut off_curve = r.to_vec();
    off_curve[64] ^= 1;
    let compressed = PublicKey::from_sec1_bytes(r).unwrap().to_encoded_point(true);
    for bad in [&off_curve[..], compressed.as_bytes(), &[0u8; 65], &[0u8], &[], s] {
        assert!(Device::parse(ORG, "ana", bad, s).is_none());
    }
}

#[test]
fn sem_cofre_nao_ha_chave_em_arquivo() {
    let dir = std::env::temp_dir().join(format!("sheepdesk-config-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // O serviço de teste não tem cofre, como um Linux sem chaveiro.
    let secrets = Secrets::new("dev.sheepdesk.test-arquivo".into(), dir.clone());
    assert_eq!(Keys::create(&secrets, "https://a", ORG, "ana").err().unwrap(), NO_VAULT.to_string());
    assert!(Keys::load(&secrets, "https://a", ORG, "ana").is_err(), "sem resposta do cofre não é o mesmo que não existir");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    std::fs::remove_dir_all(&dir).unwrap();

    let ana = Keys::generate(ORG, "ana");
    assert_eq!(Keys::decode(ORG, "ana", &ana.encode()).unwrap().device(), ana.device());
    for bad in ["", "AAAA", &b64url(&[0; 64]), "não é base64"] {
        assert!(Keys::decode(ORG, "ana", bad).is_none());
    }
    let names = [("https://a", ORG, "ana"), ("https://b", ORG, "ana"), ("https://a", "x", "ana"), ("https://a", ORG, "bia")].map(|(s, o, u)| Keys::name(s, o, u));
    assert_eq!(names.iter().collect::<std::collections::BTreeSet<_>>().len(), 4);
}
