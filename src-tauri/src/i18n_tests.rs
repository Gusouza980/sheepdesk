use super::*;
use std::path::{Path, PathBuf};

fn en<T>(f: impl FnOnce() -> T) -> T {
    with(Lang::En, Lang::En, f)
}

fn env(pairs: &'static [(&'static str, &'static str)]) -> Option<Lang> {
    from_env(|k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()))
}

#[test]
fn portugues_do_sistema_e_pt_o_resto_e_ingles() {
    for code in ["pt_BR.UTF-8", "pt-BR", "pt_PT", "PT", "pt", "pt:en"] {
        assert_eq!(Lang::of_locale(code), Lang::Pt, "{code}");
    }
    for code in ["en_US.UTF-8", "es_ES", "de", "", "ptx_XX"] {
        assert_eq!(Lang::of_locale(code), Lang::En, "{code}");
    }
    assert_eq!(env(&[("LANG", "pt_BR.UTF-8")]), Some(Lang::Pt));
    assert_eq!(env(&[("LANG", "pt_BR.UTF-8"), ("LC_ALL", "en_US.UTF-8")]), Some(Lang::En));
    assert_eq!(env(&[("LANG", "en_US.UTF-8"), ("LC_MESSAGES", "pt_BR.UTF-8")]), Some(Lang::Pt));
    assert_eq!(env(&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "pt_BR:en")]), Some(Lang::Pt));
    assert_eq!(env(&[("LANG", "C.UTF-8"), ("LANGUAGE", "pt_BR")]), Some(Lang::En));
    assert_eq!(env(&[("LANG", "")]), None);
}

fn settings_db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);").unwrap();
    db
}

#[test]
fn a_escolha_e_gravada_e_quem_nunca_escolheu_segue_o_sistema() {
    let db = settings_db();
    assert_eq!(read(&db), Choice { preference: "system".into(), commit: "app".into() });
    assert_eq!(read(&db).resolve(Lang::En), (Lang::En, Lang::En));
    assert_eq!(read(&db).resolve(Lang::Pt), (Lang::Pt, Lang::Pt));

    let choice = Choice { preference: "en".into(), commit: "pt-BR".into() };
    write(&db, &choice).unwrap();
    assert_eq!(read(&db), choice);
    assert_eq!(choice.resolve(Lang::Pt), (Lang::En, Lang::Pt));
    assert_eq!(
        serde_json::to_value(view(choice.clone(), Lang::Pt)).unwrap(),
        serde_json::json!({ "preference": "en", "effective": "en", "commit": "pt-BR" })
    );

    for (preference, commit) in [("fr", "app"), ("system", "system"), ("", "")] {
        assert!(write(&db, &Choice { preference: preference.into(), commit: commit.into() }).is_err());
    }
    assert_eq!(read(&db), choice, "uma escolha inválida não apaga a anterior");
    // Um valor que esta versão não entende volta ao sistema.
    crate::digest::store_key(&db, KEY, r#"{"preference":"es"}"#).unwrap();
    assert_eq!(read(&db), Choice::default());
}

#[test]
fn a_troca_no_teste_vale_so_na_thread_dele() {
    assert_eq!(ts!("oi", "hi"), "oi");
    en(|| {
        assert_eq!(ts!("oi", "hi"), "hi");
        let n = 2;
        assert_eq!(tr!("{n} de {}", "{n} of {}", 3), "2 of 3");
        assert_eq!(std::thread::spawn(|| ts!("oi", "hi")).join().unwrap(), "oi");
        with(Lang::En, Lang::Pt, || assert_eq!(trc!("corrige {}", "fix {}", 1), "corrige 1"));
        assert_eq!(trc!("corrige {}", "fix {}", 1), "fix 1");
    });
    assert_eq!(lang(), Lang::Pt);
}

#[test]
fn mensagem_comparada_vale_nos_dois_idiomas() {
    let canceled = crate::ai::CANCELLED;
    for text in ["Cancelado.", "Canceled."] {
        assert!(text.to_string() == canceled);
        en(|| assert!(text.to_string() == canceled));
    }
    assert!("Cancelado".to_string() != canceled);
    for text in ["Falhou.\n\nDetalhe técnico: exit 1", "Falhou.\n\nTechnical detail: exit 1"] {
        assert_eq!(crate::ssh::headline(text), "Falhou.");
        assert!(crate::ssh::detail_of(text).ends_with(": exit 1"));
    }
    assert_eq!(crate::ssh::headline("Falhou."), "Falhou.");
    assert_eq!(crate::ssh::detail_of("Falhou."), "");
    for text in ["x: limite de uso atingido", "x: usage limit reached"] {
        assert!(crate::assistant::is_quota_or_rate_limit_error(text), "{text}");
    }
}

#[test]
fn as_instrucoes_pedem_a_resposta_no_idioma_atual() {
    assert!(reply_note().contains("português") && crate::review::REVIEW_FORMAT.contains("português do Brasil"));
    en(|| {
        assert!(reply_note().contains("English") && reply_language() == "English");
        assert!(crate::review::REVIEW_FORMAT.contains("English"));
        // As chaves e os níveis que o app lê não mudam com o idioma.
        for id in ["urgente", "alto", "medio", "baixo", "\"summary\"", "\"severity\""] {
            assert!(crate::review::REVIEW_FORMAT.contains(id), "{id}");
        }
    });
    with(Lang::Pt, Lang::En, || {
        assert!(commit_note(false).contains("English") && reply_note().contains("português"));
        assert!(commit_note(true).contains("unless"));
    });
}

#[test]
fn a_resposta_do_review_em_ingles_grava_os_mesmos_niveis() {
    let answer = r#"Here it is: ```json
{"summary":"Looks good.","findings":[
{"severity":"Urgent","file":"a.rs","line":3,"title":"Leak","description":"It leaks","suggestion":"Close it"},
{"severity":"high","file":"","line":null,"title":"Bug","description":"b"},
{"severity":"Medium","file":"","line":null,"title":"c","description":"c"},
{"severity":"baixo","file":"","line":null,"title":"d","description":"d"}]}
```"#;
    en(|| {
        let review = crate::review::parse(answer).unwrap();
        assert_eq!(review.findings.iter().map(|f| f.severity.as_str()).collect::<Vec<_>>(), crate::review::SEVERITIES);
        assert_eq!(crate::review::severity_tag("alto"), "HIGH");
    });
    assert_eq!(crate::review::severity_tag("medio"), "MEDIO");
}

// ---------------------------------------------------------------------------------------
// Texto em português fora do mecanismo de tradução.

/// O que fica em português de propósito: (arquivo, por quê, literais). Uma palavra só vale inteira;
/// uma frase vale como trecho.
const ALLOWED: &[(&str, &str, &[&str])] = &[
    ("agent_skills/ops.rs", "motivo gravado na lixeira, comparado pela tela", &["removida"]),
    ("ai_usage.rs", "ação gravada no uso de IA", &["resumo do dia"]),
    ("assistant.rs", "comparação que aceita os dois idiomas", &["limite de uso", "limite de consultas", "Não encontrado no Git"]),
    ("clone.rs", "código de erro que a tela reconhece", &["sem-login"]),
    ("config_io.rs", "categoria gravada", &["geral"]),
    ("org/config_disk.rs", "parte do nome de uma variável, nos dois idiomas", &["CHAVE"]),
    ("quick_note.rs", "argumento da linha de comando", &["--nova-tarefa"]),
    ("voice/hear.rs", "o que a pessoa fala: os comandos de voz são em português", &[
        "suba o projeto", "troque o projeto", "abra o projeto", "crie uma tarefa", "cria uma tarefa", "nova tarefa", "visao geral", "resumo do dia", "tarefas", "erros",
        "central de erros", "servidores", "para", "uma", "projeto", "projetos", "tarefa",
    ]),
    ("remote_push.rs", "endereço de uma tela do celular", &["trabalho"]),
    ("remote_work.rs", "endereço de uma tela do celular", &["/trabalho/{id}/resumo"]),
    ("db.rs", "espaço inicial, gravado no banco", &["INSERT OR IGNORE INTO workspaces"]),
    ("digest.rs", "comparação que aceita os dois idiomas", &["não existe", "limite de consultas", "não encontrado", "permissão negada", "não foi possível falar"]),
    ("digest.rs", "ação gravada no uso de IA; público do resumo", &["resumo do dia", "computador"]),
    ("forge_review.rs", "comparação que aceita os dois idiomas", &["Não encontrado no Git"]),
    ("github.rs", "marcador na descrição do PR", &["<!-- sheepdesk:resumo -->", "<!-- /sheepdesk:resumo -->"]),
    ("investigate.rs", "instruções à IA (a resposta segue o idioma)", &[
        "Chamada #{n} ({name}).", "Você está investigando um bug", "Lista as fontes de log liberadas", "Últimas N linhas de uma fonte", "Índice da fonte (veja",
        "Só as linhas dos últimos N minutos", "Texto a procurar (filtrado", "Disco, memória, containers", "Commit implantado no servidor comparado", "Lista um nível de uma pasta",
        "Lê até 256 KB de um arquivo", "Tabelas, colunas, tipos", "Uma instrução SELECT (ou EXPLAIN", "Ferramentas SOMENTE LEITURA do SheepDesk",
    ]),
    ("investigate.rs", "nomes de ferramentas, chaves de JSON e estados", &[
        "status_do_servidor", "listar_pasta", "ler_arquivo", "linhas", "arquivo", "arquivos", "pasta", "servidor", "média", "erro",
    ]),
    ("remote.rs", "etiqueta do aviso", &["teste"]),
    ("remote_ai.rs", "tipo da tarefa", &["tarefa"]),
    ("remote_digest.rs", "público, etiqueta e endereço do resumo", &["celular", "resumo-do-dia", "#/resumo"]),
    ("remote_full.rs", "tipo da conversa", &["conversa"]),
    ("remote_full.rs", "comentário do script que a IA usa; mensagem de teste", &["Gerado pelo SheepDesk. Cada comando", "guardados para reenviar"]),
    ("remote_push.rs", "tipos, etiquetas e endereços da PWA", &["resumo", "teste", "arquivos", "tarefas", "#/resumo", "/pr/{n}/resumo"]),
    ("remote_server.rs", "nomes das migrações", &[
        "20261216020000_um_pedido_por_projeto", "20261217200000_ia_no_computador", "20261218000000_prs_pelo_celular", "20261219000000_push_correcao_tarefas",
        "20261224000000_resumo_do_dia", "../../supabase/migrations/20261216020000_um_pedido_por_projeto.sql", "../../supabase/migrations/20261217200000_ia_no_computador.sql",
        "../../supabase/migrations/20261218000000_prs_pelo_celular.sql", "../../supabase/migrations/20261219000000_push_correcao_tarefas.sql",
        "../../supabase/migrations/20261224000000_resumo_do_dia.sql", "20261231000000_trabalhos_no_celular",
        "../../supabase/migrations/20261231000000_trabalhos_no_celular.sql",
    ]),
    ("review.rs", "nível aceito na resposta da IA", &["crítico"]),
    ("secrets.rs", "cofre de mentira dos testes", &["dev.sheepdesk.test-arquivo", "sem cofre no teste"]),
    ("serverdb.rs", "nome de coluna da consulta", &["AS usuario, r.rolsuper", "usuario"]),
    ("servers.rs", "ambiente e situação gravados", &["teste", "sem_local"]),
    ("snippets.rs", "categoria gravada", &["geral", "CREATE TABLE IF NOT EXISTS runbook_snippets"]),
    ("ssh.rs", "estados internos", &["mudou", "sem_resposta", "sem_tipo"]),
    ("tasks.rs", "origem gravada", &["UPDATE tasks SET priority"]),
    ("org/incidents.rs", "palavras comuns que a busca de soluções ignora, dos dois idiomas", &["que com para por uma"]),
];

/// Palavras que só aparecem em texto em português. Sem as que também são inglês, SQL ou código.
const WORDS: &[&str] = &[
    "ainda", "antes", "aparelho", "apague", "arquivo", "arquivos", "aviso", "avisos", "celular", "chave", "computador", "conta", "conversa", "criada",
    "criado", "depois", "desligado", "desligada", "dias", "encontrada", "encontrado", "encerrada", "enviada", "enviado", "erro", "erros", "escolha", "espere",
    "este", "falha", "falhou", "feche", "foi", "geral", "horas", "informe", "iniciada", "iniciado", "interrompida", "interrompido", "lembrete", "ligado",
    "ligada", "limite", "linha", "linhas", "mas", "mensagem", "mudou", "nada", "negado", "nenhum", "nenhuma", "nome", "ontem", "para", "pasta", "pastas",
    "pedido", "pelo", "permitido", "prazo", "projeto", "projetos", "quando", "removida", "removido", "resumo", "salvo", "sem", "servidor", "servidores",
    "seu", "sua", "tabela", "tarefa", "tarefas", "tente", "teste", "todos", "trabalho", "tudo", "uma", "usuario", "vazio", "veja",
];

fn exceptions() -> impl Iterator<Item = (&'static str, &'static str)> {
    ALLOWED.iter().flat_map(|(file, _, parts)| parts.iter().map(move |p| (*file, *p)))
}

fn portuguese(text: &str) -> bool {
    if text.chars().any(|c| "áàâãéêíóôõúçÁÀÂÃÉÊÍÓÔÕÚÇ".contains(c)) {
        return true;
    }
    text.split(|c: char| !c.is_alphabetic()).any(|w| WORDS.contains(&w.to_lowercase().as_str()))
}

/// Um literal de texto do código: linha, conteúdo e o que é.
struct Literal {
    line: usize,
    text: String,
    place: Place,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Loose,
    Pt,
    En,
}

/// Onde começa o módulo de testes do arquivo: `#[cfg(...test...)]`, outros atributos ou comentários, `mod x {`.
fn tests_start(source: &str) -> usize {
    let (mut at, mut mark) = (0, None);
    for line in source.split_inclusive('\n') {
        if line.starts_with("#[cfg(") && line.contains("test") {
            mark = mark.or(Some(at));
        } else if ["mod ", "pub mod ", "pub(crate) mod "].iter().any(|m| line.starts_with(m)) && line.trim_end().ends_with('{') {
            if let Some(start) = mark {
                return start;
            }
        } else if !line.starts_with("#[") && !line.starts_with("//") {
            mark = None;
        }
        at += line.len();
    }
    source.len()
}

/// Os literais do arquivo, sem comentários nem os módulos de teste. Lê só o bastante de Rust para isso.
fn literals(source: &str) -> Vec<Literal> {
    let source = source.replace("\r\n", "\n");
    let end = tests_start(&source);
    let c: Vec<char> = source[..end].chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let (mut i, mut line, mut out) = (0, 1, Vec::new());
    // Quantos literais da macro atual faltam, e em que ordem.
    let mut expected: Vec<Place> = Vec::new();
    while i < c.len() {
        let start = i;
        match c[i] {
            '/' if at(i + 1) == '/' => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            '/' if at(i + 1) == '*' => {
                i += 2;
                while i < c.len() && !(c[i] == '*' && at(i + 1) == '/') {
                    i += 1;
                }
                i += 2;
            }
            // 'a' é caractere; 'a sozinho é lifetime.
            '\'' => {
                if at(i + 1) == '\\' {
                    i += 3;
                    while i < c.len() && c[i] != '\'' {
                        i += 1;
                    }
                    i += 1;
                } else {
                    i += if at(i + 2) == '\'' { 3 } else { 1 };
                }
            }
            '"' => {
                i += 1;
                let from = i;
                while i < c.len() && c[i] != '"' {
                    i += if c[i] == '\\' { 2 } else { 1 };
                }
                let place = if expected.is_empty() { Place::Loose } else { expected.remove(0) };
                out.push(Literal { line, text: c[from..i.min(c.len())].iter().collect::<String>().replace("\\n", " ").replace("\\t", " "), place });
                i += 1;
            }
            ch if ch.is_alphanumeric() || ch == '_' => {
                while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                    i += 1;
                }
                let word: String = c[start..i].iter().collect();
                let hashes = c[i..].iter().take_while(|x| **x == '#').count();
                if matches!(word.as_str(), "r" | "br") && at(i + hashes) == '"' {
                    i += hashes + 1;
                    let from = i;
                    let close = |i: usize| c[i] == '"' && c[i + 1..].iter().take(hashes).filter(|x| **x == '#').count() == hashes;
                    while i < c.len() && !close(i) {
                        i += 1;
                    }
                    let place = if expected.is_empty() { Place::Loose } else { expected.remove(0) };
                    out.push(Literal { line, text: c[from..i.min(c.len())].iter().collect(), place });
                    i += hashes + 1;
                } else if at(i) == '!' && at(i + 1) == '(' {
                    let own: &[Place] = match word.as_str() {
                        "ts" | "tr" | "trc" | "msg" => &[Place::Pt, Place::En],
                        "pt" => &[Place::Pt],
                        _ => &[],
                    };
                    expected.splice(0..0, own.iter().copied());
                }
            }
            _ => i += 1,
        }
        line += c[start..i.min(c.len())].iter().filter(|x| **x == '\n').count();
    }
    out
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            sources(&path, out);
        } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
            out.push(path);
        }
    }
}

#[test]
fn todo_texto_em_portugues_passa_pela_traducao() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    assert!(files.len() > 60, "o teste não achou o código: {}", root.display());
    let (mut found, mut translated, mut used) = (Vec::new(), 0, std::collections::HashSet::new());
    for path in files {
        let name = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        for l in literals(&std::fs::read_to_string(&path).unwrap()) {
            translated += usize::from(l.place == Place::En);
            if l.place == Place::Pt || !portuguese(&l.text) {
                continue;
            }
            let fits = |part: &str| if part.contains(' ') { l.text.contains(part) } else { l.text == part };
            match exceptions().find(|(f, part)| *f == name && fits(part)) {
                Some(e) => drop(used.insert(e)),
                None => found.push(format!("{name}:{} [{:?}]: {}", l.line, l.place, l.text.chars().take(110).collect::<String>())),
            }
        }
    }
    assert!(translated > 1000, "o teste só reconheceu {translated} textos traduzidos");
    assert!(found.is_empty(), "{} texto(s) em português sem versão em inglês. Use ts!/tr!/msg!, ou inclua em ALLOWED dizendo por quê:\n{}", found.len(), found.join("\n"));
    let stale: Vec<_> = exceptions().filter(|e| !used.contains(e)).map(|(f, part)| format!("{f}: {part}")).collect();
    assert!(stale.is_empty(), "exceções que não servem mais:\n{}", stale.join("\n"));
}

#[test]
fn o_verificador_acusa_o_que_deve() {
    let source = r##"
        // "comentário não conta"
        const A: &str = "Não encontrado"; let c = '"'; let s: &'static str = "ok";
        ts!("Olá", "Hello"); tr!("{} não", "{} no", "projeto solto"); pt!("ação");
        msg!("um", "é erro"); let r = r#"echo "arquivo" "#;
        #[cfg(test)]
        "não é módulo";
#[cfg(all(test, unix))]
// comentário
mod tests {
    "não conta";
}
"##;
    let hits: Vec<_> = literals(source).into_iter().filter(|l| l.place != Place::Pt && portuguese(&l.text)).map(|l| (l.line, l.text)).collect();
    let texts: Vec<&str> = hits.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(texts, ["Não encontrado", "projeto solto", "é erro", "echo \"arquivo\" ", "não é módulo"]);
    assert_eq!(hits[0].0, 3);
}
