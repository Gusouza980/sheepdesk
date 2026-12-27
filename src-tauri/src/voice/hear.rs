//! Do que foi ouvido para um comando. A transcrição erra nomes, então ela nunca é a resposta: o app
//! compara o som dela com o que existe (ações, projetos, telas) e, na dúvida, pergunta.
//!
//! Fazer a coisa errada é pior do que não entender. As regras e os limites vieram de gravações reais
//! (docs/plano-comandos-de-voz.md): mudar um número aqui pede medir de novo.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Up,
    Down,
    Open,
    Logs,
    Screen,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cmd {
    pub action: Action,
    pub project: Option<i64>,
    /// Só para `Screen`: o nome que a tela usa.
    pub screen: Option<String>,
}

impl Cmd {
    fn on(action: Action, project: i64) -> Cmd {
        Cmd { action, project: Some(project), screen: None }
    }
    fn screen(id: &str) -> Cmd {
        Cmd { action: Action::Screen, project: None, screen: Some(id.into()) }
    }
    pub fn known(&self) -> bool {
        match self.action {
            Action::Screen => self.project.is_none() && self.screen.as_deref().is_some_and(|s| SCREENS.iter().any(|(id, _)| *id == s)),
            _ => self.project.is_some() && self.screen.is_none(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Answer {
    /// Certeza, e o efeito é fácil de desfazer.
    Do { cmd: Cmd },
    /// Uma ou mais possibilidades: a pessoa escolhe.
    Ask { options: Vec<Cmd> },
    /// Entendeu a ação, mas não há projeto na frase nem aberto na tela.
    Project,
    /// Comando que ainda não existe por voz.
    Later,
    Nothing,
}

pub struct Project {
    pub id: i64,
    pub name: String,
}

pub struct World {
    pub projects: Vec<Project>,
    /// O projeto aberto na tela.
    pub here: Option<i64>,
}

/// Ações por voz, inclusive as que ainda não fazem nada: reconhecê-las evita confundi-las com as outras.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Verb {
    Does(Action),
    Branch,
    Task,
}

const VERBS: &[(Verb, &[&str])] = &[
    (Verb::Does(Action::Up), &["suba os containers", "sobe os containers", "suba o projeto", "suba o", "sobe o", "suba", "sobe", "inicie", "ligue os containers"]),
    (Verb::Does(Action::Down), &["derrube os containers", "derruba os containers", "desliga os containers", "derrube o", "derruba o", "desligue o", "derrube", "desliga"]),
    (Verb::Branch, &["troque o", "troca o", "muda o", "mude a", "coloca o", "coloque o", "volta o", "troque o projeto"]),
    (Verb::Does(Action::Open), &["abra o projeto", "abre o", "abra", "abre"]),
    (Verb::Does(Action::Logs), &["mostra os logs", "quero ver os logs", "ver os logs", "abre os logs"]),
    (Verb::Does(Action::Screen), &["abre a tela de", "mostra os", "mostra as", "abre as"]),
    (Verb::Task, &["crie uma tarefa", "cria uma tarefa", "nova tarefa"]),
];

pub const SCREENS: &[(&str, &[&str])] = &[
    ("overview", &["visao geral", "tela inicial"]),
    ("digest", &["resumo do dia"]),
    ("tasks", &["tarefas"]),
    ("pr-inbox", &["pull requests", "prs"]),
    ("unified-logs", &["logs unificados"]),
    ("errors", &["erros", "central de erros"]),
    ("routines", &["rotinas"]),
    ("ai-hub", &["central de ias", "inteligencia artificial"]),
    ("repos", &["repositorios"]),
    ("terminals", &["terminais"]),
    ("org", &["organizacao"]),
    ("servers", &["servidores"]),
    ("settings", &["configuracoes"]),
];

/// Palavras que não mudam o comando.
const EMPTY: &[&str] = &[
    "o", "a", "os", "as", "do", "da", "de", "dos", "das", "no", "na", "para", "pra", "pro", "mim", "em", "e", "um", "uma", "projeto", "projetos", "container",
    "containers", "branch", "brand", "brench", "com", "por", "favor",
];

const VERB: f64 = 0.62;
/// Dizer "ainda não faço isso" a uma conversa qualquer seria pior do que ficar quieto.
const LATER: f64 = 0.75;
const VERB_GAP: f64 = 0.04;
const PROJECT: f64 = 0.66;
const SCREEN: f64 = 0.62;
const SURE: f64 = 0.8;
const GAP: f64 = 0.08;

fn words(text: &str) -> Vec<String> {
    let plain: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c if c.is_ascii_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    plain.split_whitespace().map(String::from).collect()
}

/// O código de som: letras que soam parecido em português viram a mesma, e os espaços somem.
fn sound(words: &[String]) -> Vec<u8> {
    const SAME: &[(&str, &str)] = &[
        ("sh", "x"), ("ch", "x"), ("ph", "f"), ("th", "t"), ("ck", "k"), ("qu", "k"), ("ce", "se"), ("ci", "si"), ("ge", "je"), ("gi", "ji"), ("ss", "s"),
        ("sc", "s"), ("rr", "r"), ("ll", "l"), ("nh", "n"), ("lh", "l"), ("ee", "i"), ("oo", "u"), ("c", "k"), ("q", "k"), ("z", "s"), ("y", "i"), ("w", "u"),
        ("h", ""), ("m", "n"),
    ];
    let mut s = words.join(" ");
    for (a, b) in SAME {
        s = s.replace(a, b);
    }
    let mut out: Vec<u8> = s.bytes().filter(|b| *b != b' ').collect();
    out.dedup();
    out
}

fn vowel(b: u8) -> bool {
    matches!(b, b'a' | b'e' | b'i' | b'o' | b'u')
}

fn swap(a: u8, b: u8) -> f64 {
    if a == b {
        0.0
    } else if vowel(a) && vowel(b) {
        0.4
    } else if [b"bp", b"dt", b"kg", b"fv", b"sx", b"lr", b"jx", b"lu"].iter().any(|p| (p[0] == a && p[1] == b) || (p[0] == b && p[1] == a)) {
        0.5
    } else {
        1.0
    }
}

/// De 0 (nada a ver) a 1 (mesmo som).
fn alike(a: &[u8], b: &[u8]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let lost = |x: u8| if vowel(x) { 0.5 } else { 0.8 };
    let mut row: Vec<f64> = (0..=b.len()).map(|j| j as f64 * 0.8).collect();
    for (i, x) in a.iter().enumerate() {
        let mut next = vec![(i + 1) as f64 * 0.8];
        for (j, y) in b.iter().enumerate() {
            next.push((row[j + 1] + lost(*x)).min(next[j] + lost(*y)).min(row[j] + swap(*x, *y)));
        }
        row = next;
    }
    (1.0 - row[b.len()] / a.len().max(b.len()) as f64).max(0.0)
}

/// Um trecho do que foi ouvido: nota, começo e fim (em palavras).
#[derive(Clone, Copy, Debug, Default)]
struct Span {
    score: f64,
    from: usize,
    to: usize,
}

/// O trecho que soa mais parecido com o nome. No empate, o que vem antes e é mais curto.
fn best(heard: &[String], name: &str) -> Span {
    let name = words(name);
    let (n, target) = (name.len(), sound(&name));
    let mut found = Span::default();
    for from in 0..heard.len() {
        for len in n.saturating_sub(1).max(1)..=n + 2 {
            if from + len > heard.len() {
                break;
            }
            let score = alike(&sound(&heard[from..from + len]), &target);
            if score > found.score {
                found = Span { score, from, to: from + len };
            }
        }
    }
    found
}

/// As formas de falar o nome de um projeto: inteiro, ou só o começo ou o fim dele.
fn spoken(name: &str) -> Vec<String> {
    let parts = words(name);
    let mut all = vec![parts.join(" ")];
    for cut in 1..parts.len() {
        for side in [&parts[..cut], &parts[cut..]] {
            let text = side.join(" ");
            if text.len() >= 3 && !EMPTY.contains(&text.as_str()) && !all.contains(&text) {
                all.push(text);
            }
        }
    }
    all
}

/// Uma das transcrições da mesma fala.
struct Ear {
    words: Vec<String>,
    /// Nota de cada verbo e quantas palavras ele ocupou.
    verbs: Vec<(f64, usize)>,
    no: bool,
}

impl Ear {
    fn new(text: &str) -> Ear {
        let mut all = words(text);
        let polite = all.iter().take_while(|w| matches!(w.as_str(), "por" | "favor" | "ei" | "oi" | "entao" | "agora")).count();
        all.drain(..polite);
        let verbs = VERBS
            .iter()
            .map(|(_, forms)| {
                let mut top = (0.0, 0);
                for form in *forms {
                    let form = words(form);
                    let n = form.len();
                    for len in n.saturating_sub(1).max(1)..=n + 1 {
                        if len > all.len() {
                            break;
                        }
                        // Um verbo sozinho é mais fácil de confundir do que um verbo com o resto.
                        let score = alike(&sound(&all[..len]), &sound(&form)) - if n > 1 { 0.0 } else { 0.03 };
                        if score > top.0 || (score == top.0 && len > top.1) {
                            top = (score, len);
                        }
                    }
                }
                top
            })
            .collect();
        let no = all.iter().take(3).any(|w| w == "nao" || w == "nunca");
        Ear { words: all, verbs, no }
    }

    /// O que vem depois do verbo.
    fn rest(&self) -> &[String] {
        self.words.get(1..).unwrap_or_default()
    }

    /// Palavras com conteúdo que nem o verbo nem o nome explicam.
    fn unexplained(&self, verb: usize, names: &[String]) -> usize {
        let from = self.verbs[verb].1.max(1).min(self.words.len());
        let rest = &self.words[from..];
        let used = names.iter().map(|n| best(rest, n)).max_by(|a, b| a.score.total_cmp(&b.score).then((a.to - a.from).cmp(&(b.to - b.from))));
        let used = used.filter(|s| s.score >= 0.55).map(|s| s.from..s.to).unwrap_or(0..0);
        rest.iter().enumerate().filter(|(i, w)| !used.contains(i) && !filler(w)).count()
    }
}

/// Palavra que não muda o comando, mesmo ouvida torta.
fn filler(w: &String) -> bool {
    EMPTY.contains(&w.as_str()) || w.len() <= 2 || ["containers", "projeto", "branch", "para"].iter().any(|f| alike(&sound(std::slice::from_ref(w)), &sound(&words(f))) >= 0.6)
}

struct Guess {
    cmd: Cmd,
    verb: usize,
    names: Vec<String>,
    score: f64,
}

/// A nota de um nome no que foi ouvido. "os containers" parece com nomes curtos, mas não é nome.
fn named(heard: &[String], name: &str) -> f64 {
    let s = best(heard, name);
    if heard[s.from..s.to].iter().all(filler) { 0.0 } else { s.score }
}

/// As possibilidades, da mais parecida para a menos.
fn options(ears: &[&Ear], world: &World, verbs: &[usize]) -> Vec<Guess> {
    let mut all: Vec<Guess> = Vec::new();
    // "Abra o projeto ..." nunca é uma tela, por mais que o nome se pareça com uma.
    let project = ears.iter().any(|e| e.words.iter().any(|w| w == "projeto"));
    for &verb in verbs {
        let Verb::Does(action) = VERBS[verb].0 else { continue };
        if action == Action::Screen && project {
            continue;
        }
        let targets: Vec<(Cmd, Vec<String>, f64)> = if action == Action::Screen {
            SCREENS.iter().map(|(id, names)| (Cmd::screen(id), names.iter().map(|n| n.to_string()).collect(), SCREEN)).collect()
        } else {
            world.projects.iter().map(|p| (Cmd::on(action, p.id), spoken(&p.name), PROJECT)).collect()
        };
        for (cmd, names, least) in targets {
            let score = ears.iter().flat_map(|e| names.iter().map(|n| named(e.rest(), n))).fold(0.0, f64::max);
            if score >= least {
                all.push(Guess { cmd, verb, names, score });
            }
        }
    }
    all.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(Ordering::Equal));
    all
}

/// O verbo mais parecido e os que quase empatam com ele.
fn verbs_of(ears: &[&Ear], least: f64) -> Vec<usize> {
    let score = |i: usize| ears.iter().map(|e| e.verbs[i].0).fold(0.0, f64::max);
    let mut order: Vec<usize> = (0..VERBS.len()).collect();
    order.sort_by(|a, b| score(*b).total_cmp(&score(*a)));
    let top = score(order[0]);
    if top < least {
        return vec![];
    }
    let mut near: Vec<usize> = order.into_iter().filter(|i| top - score(*i) < VERB_GAP && score(*i) >= least).collect();
    // "Abre" serve para projeto e para tela: quem decide é o nome.
    let of = |a: Action| VERBS.iter().position(|(v, _)| *v == Verb::Does(a)).unwrap_or(0);
    for (a, b) in [(of(Action::Open), of(Action::Screen)), (of(Action::Screen), of(Action::Open))] {
        if near.contains(&a) && !near.contains(&b) && score(b) >= least {
            near.push(b);
        }
    }
    near
}

/// `heard`: a mesma fala, transcrita por cada modelo.
pub fn understand(heard: &[String], world: &World) -> Answer {
    let ears: Vec<Ear> = heard.iter().map(|t| Ear::new(t)).filter(|e| !e.words.is_empty()).collect();
    // Basta um dos dois ouvir "não".
    if ears.is_empty() || ears.iter().any(|e| e.no) {
        return Answer::Nothing;
    }
    let both: Vec<&Ear> = ears.iter().collect();
    let verbs = verbs_of(&both, VERB);
    let Some(&first) = verbs.first() else { return Answer::Nothing };
    if !matches!(VERBS[first].0, Verb::Does(_)) {
        let score = both.iter().map(|e| e.verbs[first].0).fold(0.0, f64::max);
        return if score >= LATER { Answer::Later } else { Answer::Nothing };
    }
    let all = options(&both, world, &verbs);
    let Some(top) = all.first().map(|o| o.score) else { return without_name(&both, world, first) };
    let near = all.iter().filter(|o| top - o.score < GAP).count();
    let sure = near == 1 && top >= SURE;
    let left = |o: &Guess| ears.iter().map(|e| e.unexplained(o.verb, &o.names)).min().unwrap_or(0);
    let shown: Vec<&Guess> = all.iter().take(if near > 1 { near.min(4) } else { 3 }).filter(|o| left(o) <= 1).collect();
    let Some(best) = shown.first() else { return Answer::Nothing };
    // Para agir na hora, cada modelo sozinho precisa chegar à mesma coisa, sem sobrar palavra.
    let agree = heard.len() > 1
        && ears.len() == heard.len()
        && ears.iter().all(|e| {
            let alone = [e];
            let mine = options(&alone, world, &verbs_of(&alone, VERB));
            mine.first().is_some_and(|m| mine.iter().any(|o| o.cmd == best.cmd && m.score - o.score < GAP))
        });
    if sure && agree && left(best) == 0 && best.score == top && best.cmd.action != Action::Down {
        return Answer::Do { cmd: best.cmd.clone() };
    }
    let only = if sure { &shown[..1] } else { &shown[..] };
    Answer::Ask { options: only.iter().map(|o| o.cmd.clone()).collect() }
}

/// "Suba os containers", sem dizer de qual projeto: vale o que está aberto, e sempre com pergunta.
fn without_name(ears: &[&Ear], world: &World, verb: usize) -> Answer {
    let Verb::Does(action) = VERBS[verb].0 else { return Answer::Nothing };
    // Se sobrou palavra, a pessoa disse um nome que não existe. Usar outro projeto seria inventar.
    if matches!(action, Action::Open | Action::Screen) || ears.iter().any(|e| e.unexplained(verb, &[]) > 0) {
        return Answer::Nothing;
    }
    let mut options: Vec<Cmd> = world.here.map(|id| Cmd::on(action, id)).into_iter().collect();
    if action == Action::Logs {
        options.push(Cmd::screen("unified-logs"));
    }
    if options.is_empty() {
        Answer::Project
    } else {
        Answer::Ask { options }
    }
}

/// O texto que prepara o reconhecedor: os verbos e os nomes que podem aparecer. Curto, porque uma lista
/// longa perde o efeito.
pub fn hint(world: &World) -> String {
    let mut text = String::from("Comandos: suba, derrube, troque para a branch main, abra, logs, crie uma tarefa com o título e a descrição. Projetos: ");
    let mut names = Vec::new();
    let mut size = 0;
    for p in &world.projects {
        let name: String = p.name.replace(['-', '_', '/', '.'], " ").chars().filter(|c| !c.is_control()).take(40).collect();
        size += name.len();
        if size > 400 {
            break;
        }
        names.push(name);
    }
    text += &names.join(", ");
    text.push('.');
    text
}

#[cfg(test)]
#[path = "hear_tests.rs"]
mod tests;
