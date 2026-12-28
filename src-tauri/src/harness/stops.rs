//! As paradas que o plano pede: "depois desta fase, o desenvolvedor aprova". O bc-harness não tem um formato
//! para isso e o ralph não para nelas, então a leitura é pelo texto. Um engano aqui só mostra um aviso a mais.

use super::docs;
use super::run::Phase;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

/// O que precisa acontecer antes de a fase começar.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Stop {
    /// O texto do plano.
    pub text: String,
    /// O arquivo que registra a aprovação, se o plano diz qual é.
    pub file: String,
    pub missing: bool,
}

const MAX: usize = 500;
const STOP: [&str; 13] = [pt!("pare"), pt!("parar"), pt!("parada"), pt!("pausa"), pt!("pausar"), pt!("aguarde"), pt!("aguardar"), pt!("espere"), "stop", "stops", "pause", "pauses", "wait"];
const THIS: [&str; 6] = [pt!("depois desta fase"), pt!("após esta fase"), pt!("ao fim desta fase"), pt!("no fim desta fase"), "after this phase", "at the end of this phase"];
const AFTER: [&str; 5] = [pt!("depois da "), pt!("após a "), pt!("ao fim da "), pt!("no fim da "), "after "];
const BEFORE: [&str; 2] = [pt!("antes da "), "before "];

fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
}

fn person(line: &str) -> bool {
    [pt!("aprov"), "approv", pt!("desenvolvedor"), "developer", pt!("humano"), "human "].iter().any(|w| line.contains(w))
}

/// O número em "depois da Phase 5".
fn named(line: &str, places: &[&str]) -> Option<u32> {
    places.iter().find_map(|p| {
        line.match_indices(p).find_map(|(i, _)| {
            let rest = &line[i + p.len()..];
            let rest = rest.strip_prefix("phase ").or_else(|| rest.strip_prefix("fase "))?;
            rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
        })
    })
}

/// O arquivo da aprovação: o que o plano manda ler no `HEAD`, ou um que tenha "aprova" no nome.
fn approval(line: &str, dir: &str) -> Option<String> {
    let safe = |p: &str| !p.starts_with(['/', '~', '-']) && !p.contains("..") && !p.contains(['*', '<', '{', '$', '\\']);
    line.split('`').skip(1).step_by(2).find_map(|code| {
        let head = code.split_whitespace().find_map(|w| w.strip_prefix("HEAD:"));
        let name = code.rsplit('/').next().unwrap_or(code).to_lowercase();
        let own = (!code.contains(char::is_whitespace) && name.contains('.') && (name.contains("aprova") || name.contains("approv"))).then_some(code);
        let path = head.or(own).filter(|p| !p.is_empty() && safe(p))?;
        Some(if path.contains('/') { path.to_string() } else { format!("{dir}/{path}") })
    })
}

/// Anota em cada fase a parada que vem antes dela.
pub fn mark(root: &Path, path: &str, text: &str, phases: &mut [Phase]) {
    // A chave é a fase que espera. A parada da última fase não segura ninguém.
    let order: Vec<u32> = phases.iter().map(|p| p.num).collect();
    let next = |num: u32| order.iter().position(|n| *n == num).and_then(|i| order.get(i + 1)).copied();
    let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
    let mut own: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
    let mut general: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
    let mut files: Vec<(Option<u32>, String)> = Vec::new();
    let (mut now, mut tasks, mut fenced) = (None, false, false);
    for raw in text.lines() {
        if raw.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if docs::phase(raw) {
            now = raw.strip_prefix("## Phase ").and_then(|r| r.split_once(':')).and_then(|(n, _)| n.trim().parse().ok());
            tasks = false;
            continue;
        }
        let task = raw.trim_start().starts_with("- [");
        tasks |= task;
        // O detalhe de uma tarefa é para a IA, não uma parada.
        if task || raw.starts_with([' ', '\t']) {
            continue;
        }
        let line = raw.trim().trim_start_matches(['#', '>', '-', '*', ' ']).trim_end_matches('*');
        let low = line.to_lowercase();
        let stops = words(&low).any(|w| STOP.contains(&w));
        let waits = match now {
            None if stops => named(&low, &AFTER).and_then(next).or_else(|| named(&low, &BEFORE)),
            Some(n) if person(&low) => {
                let first = words(&low).next().is_some_and(|w| STOP.contains(&w));
                if THIS.iter().any(|t| low.contains(t)) && (stops || words(&low).any(|w| w == pt!("para"))) || first && tasks {
                    next(n)
                } else {
                    first.then_some(n)
                }
            }
            _ => None,
        };
        if let Some(num) = waits.filter(|n| order.contains(n)) {
            if now.is_some() { &mut own } else { &mut general }.entry(num).or_default().push(line);
        }
        if waits.is_some() || now.is_none() {
            files.extend(approval(line, dir).map(|f| (waits, f)));
        }
    }
    let only = own.keys().chain(general.keys()).collect::<std::collections::BTreeSet<_>>().len() == 1;
    for p in phases {
        // O que está escrito na própria fase diz mais que o resumo do começo do arquivo.
        let Some(lines) = own.get(&p.num).or_else(|| general.get(&p.num)) else { continue };
        let file = files.iter().find(|(n, _)| *n == Some(p.num)).or_else(|| files.iter().find(|(n, _)| only && n.is_none())).map(|(_, f)| f.clone()).unwrap_or_default();
        let text = lines.iter().take(2).map(|l| crate::ssh::cut(&l.replace("**", ""), MAX)).collect::<Vec<_>>().join("\n");
        p.stop = Some(Stop { text, missing: !file.is_empty() && !root.join(&file).is_file(), file });
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::super::run;
    use super::super::tests::Temp;
    use super::*;
    use std::collections::BTreeSet;

    const PATH: &str = ".spec/features/visual/PHASES.md";

    fn read(temp: &Temp, text: &str) -> Vec<(u32, Stop)> {
        let mut all = run::phases(text, &BTreeSet::new());
        mark(&temp.0, PATH, text, &mut all);
        all.into_iter().filter_map(|p| Some((p.num, p.stop?))).collect()
    }

    /// As frases são as do plano real em que o ralph ficou repetindo a fase 6.
    const REAL: &str = "# Phases: visual\n\nO run tem uma parada obrigatória depois da Phase 2. Comandos:\n\n1. `./ralph.sh --to 2 PHASES.md`\n2. O desenvolvedor aprova os 3 cenários e commita `cenarios-aprovados.txt`.\n\n## Phase 1: Base\n\nSe o download falhar, pare e relate: não crie imagem provisória.\n\n- [ ] T1\n      Mudança: parar e esperar o desenvolvedor aprovar\n\n## Phase 2: Cenários\n\nO run para depois desta fase, para o desenvolvedor aprovar as 3 imagens.\n\n- [ ] T2\n\n## Phase 3: Cena\n\nPARE AQUI SE NÃO HOUVER APROVAÇÃO. Rode `git show HEAD:.spec/features/visual/cenarios-aprovados.txt | sha256sum -c`.\n\n- [ ] T3\n\n## Phase 4: Fim\n\nA aprovação das capturas é do desenvolvedor: registre-a como pendente.\n\n- [ ] T4\n";

    #[test]
    fn acha_a_parada_do_plano_e_se_a_aprovacao_existe() {
        let temp = Temp::new();
        let all = read(&temp, REAL);
        assert_eq!(all.iter().map(|s| s.0).collect::<Vec<_>>(), [3]);
        let stop = &all[0].1;
        assert!(stop.text.starts_with("O run para depois") && stop.text.contains("PARE AQUI"), "{}", stop.text);
        assert_eq!((stop.file.as_str(), stop.missing), (".spec/features/visual/cenarios-aprovados.txt", true));
        temp.put(".spec/features/visual/cenarios-aprovados.txt", "ok");
        assert!(!read(&temp, REAL)[0].1.missing);
    }

    #[test]
    fn entende_outras_formas_de_escrever() {
        let temp = Temp::new();
        let nums = |text: &str| read(&temp, text).iter().map(|s| s.0).collect::<Vec<_>>();
        let two = |intro: &str, one: &str, end: &str, second: &str| format!("{intro}\n## Phase 1: A\n{one}\n- [ ] a\n{end}\n## Phase 2: B\n{second}\n- [ ] b\n");
        assert_eq!(nums(&two("Pause after Phase 1 for review.", "", "", "")), [2]);
        assert_eq!(nums(&two("Parada antes da fase 2.", "", "", "")), [2]);
        assert_eq!(nums(&two("", "Stop after this phase for developer approval.", "", "")), [2]);
        assert_eq!(nums(&two("", "", "**Parada:** o desenvolvedor aprova as telas.", "")), [2]);
        assert_eq!(nums(&two("", "", "", "> Wait for human approval before editing.")), [2]);
        // Só o resumo do começo diz o arquivo.
        let own = read(&temp, &two("Parada depois da Phase 1.\nCommite `aprovacao.md`.", "", "", ""));
        assert_eq!(own[0].1.file, ".spec/features/visual/aprovacao.md");
        // A última fase não segura outra, e exemplo em bloco de código não conta.
        assert!(nums(&two("Parada depois da Phase 2.", "", "", "")).is_empty());
        assert!(nums(&two("```\nParada depois da Phase 1\n```", "Se falhar, pare e relate.", "", "O botão Aprovar para o fluxo.")).is_empty());
        assert!(nums(&two("Parada depois da Phase 9.", "", "", "")).is_empty());
    }

    #[test]
    fn nao_procura_a_aprovacao_fora_do_projeto() {
        for bad in ["`HEAD:../../aprova.txt`", "`/etc/aprovados.txt`", "`~/aprovados.txt`", "`aprovados-*.txt`"] {
            assert_eq!(approval(bad, "d"), None, "{bad}");
        }
    }
}
