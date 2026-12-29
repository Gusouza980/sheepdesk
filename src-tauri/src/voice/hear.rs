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
    Branch,
    /// Liga o cronômetro numa tarefa.
    Start,
    /// Para o que estiver rodando.
    Stop,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Branch {
    pub name: String,
    pub remote: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Pt,
    En,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cmd {
    pub action: Action,
    pub project: Option<i64>,
    /// Só para `Screen`: o nome que a tela usa.
    pub screen: Option<String>,
    /// Só para `Branch`.
    #[serde(default)]
    pub branch: Option<Branch>,
    /// Só para `Start`.
    #[serde(default)]
    pub task: Option<i64>,
}

impl Cmd {
    pub fn bare(action: Action) -> Cmd {
        Cmd { action, project: None, screen: None, branch: None, task: None }
    }
    pub fn on(action: Action, project: i64) -> Cmd {
        Cmd { project: Some(project), ..Cmd::bare(action) }
    }
    pub fn screen(id: &str) -> Cmd {
        Cmd { screen: Some(id.into()), ..Cmd::bare(Action::Screen) }
    }
    pub fn branch(project: i64, branch: Branch) -> Cmd {
        Cmd { branch: Some(branch), ..Cmd::on(Action::Branch, project) }
    }
    fn start(task: i64) -> Cmd {
        Cmd { task: Some(task), ..Cmd::bare(Action::Start) }
    }
    /// Cada ação com o que ela precisa, e nada além disso.
    pub fn known(&self) -> bool {
        let has = (self.project.is_some(), self.screen.is_some(), self.branch.is_some(), self.task.is_some());
        has == match self.action {
            Action::Screen => (false, true, false, false),
            Action::Branch => (true, false, true, false),
            Action::Start => (false, false, false, true),
            Action::Stop => (false, false, false, false),
            _ => (true, false, false, false),
        } && self.screen.as_deref().is_none_or(|s| SCREENS.iter().any(|(id, ..)| *id == s))
    }
}

/// Uma tarefa ditada: vai para a janelinha da anotação, onde a pessoa confere e guarda.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Draft {
    pub project: Option<i64>,
    /// O projeto foi dito com clareza. Se não, a janelinha chama a atenção para ele.
    pub sure: bool,
    pub title: String,
    pub notes: String,
    pub shot: bool,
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
    /// Entendeu o projeto, mas nenhuma branch dele se parece com o que foi dito.
    NoBranch { project: i64 },
    Task { draft: Draft },
    /// Pediu para parar o cronômetro, e nenhum está rodando.
    Idle,
    /// Pediu para ligar o cronômetro, e não há tarefa que sirva.
    NoTask,
    Nothing,
}

#[derive(Default)]
pub struct Project {
    pub id: i64,
    pub name: String,
    /// Nomes que a pessoa ensinou.
    pub aliases: Vec<String>,
}

pub struct Task {
    pub id: i64,
    pub project: i64,
    pub title: String,
    pub doing: bool,
}

pub struct World {
    pub projects: Vec<Project>,
    /// O projeto aberto na tela.
    pub here: Option<i64>,
    pub lang: Lang,
    /// As abertas, da mais recente para a mais antiga.
    pub tasks: Vec<Task>,
    /// Há um cronômetro rodando.
    pub timing: bool,
    /// Lidas só quando o comando é de branch.
    pub branches: Box<dyn Fn(i64) -> Vec<Branch>>,
    /// A pessoa corrigiu o projeto: vale este, qualquer que seja o nome ouvido.
    pub fixed: Option<i64>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Verb {
    Does(Action),
    Task,
}

type Verbs = &'static [(Verb, &'static [&'static str])];

/// A mesma ordem de ações do português: a posição identifica o verbo.
const VERBS_EN: Verbs = &[
    (Verb::Does(Action::Up), &["start the containers", "start up", "bring up", "start the", "start"]),
    (Verb::Does(Action::Down), &["stop the containers", "shut down", "take down", "bring down", "stop the", "stop"]),
    (Verb::Does(Action::Branch), &["switch the project", "switch", "switch to", "change", "check out", "checkout", "move"]),
    (Verb::Does(Action::Open), &["open the project", "open project", "open"]),
    (Verb::Does(Action::Logs), &["show the logs", "show me the logs", "see the logs", "open the logs", "show logs"]),
    (Verb::Does(Action::Screen), &["open the", "show the", "show me the", "go to the", "go to"]),
    (Verb::Task, &["create a task", "create task", "add a task", "new task"]),
];

const VERBS: Verbs = &[
    (Verb::Does(Action::Up), &["suba os containers", "sobe os containers", "suba o projeto", "suba o", "sobe o", "suba", "sobe", "inicie", "ligue os containers"]),
    (Verb::Does(Action::Down), &["derrube os containers", "derruba os containers", "desliga os containers", "derrube o", "derruba o", "desligue o", "derrube", "desliga"]),
    (Verb::Does(Action::Branch), &["troque o", "troca o", "muda o", "mude a", "coloca o", "coloque o", "volta o", "troque o projeto"]),
    (Verb::Does(Action::Open), &["abra o projeto", "abre o", "abra", "abre"]),
    (Verb::Does(Action::Logs), &["mostra os logs", "quero ver os logs", "ver os logs", "abre os logs"]),
    (Verb::Does(Action::Screen), &["abre a tela de", "mostra os", "mostra as", "abre as"]),
    (Verb::Task, &["crie uma tarefa", "cria uma tarefa", "nova tarefa"]),
];

/// O nome que a tela usa, como se fala em português e em inglês.
pub const SCREENS: &[(&str, &[&str], &[&str])] = &[
    ("overview", &["visao geral", "tela inicial"], &["overview", "home screen"]),
    ("digest", &["resumo do dia"], &["daily digest"]),
    ("tasks", &["tarefas"], &["tasks", "task board"]),
    ("pr-inbox", &["pull requests", "prs"], &["pull requests", "prs"]),
    ("unified-logs", &["logs unificados"], &["unified logs"]),
    ("errors", &["erros", "central de erros"], &["errors", "error center"]),
    ("routines", &["rotinas"], &["routines"]),
    ("ai-hub", &["central de ias", "inteligencia artificial"], &["ai hub", "artificial intelligence"]),
    ("repos", &["repositorios"], &["repositories"]),
    ("terminals", &["terminais"], &["terminals"]),
    ("org", &["organizacao"], &["organization"]),
    ("servers", &["servidores"], &["servers"]),
    ("settings", &["configuracoes"], &["settings"]),
];

/// Palavras que não mudam o comando.
const EMPTY: &[&str] = &[
    "o", "a", "os", "as", "do", "da", "de", "dos", "das", "no", "na", "para", "pra", "pro", "mim", "em", "e", "um", "uma", "projeto", "projetos", "container",
    "containers", "branch", "brand", "brench", "com", "por", "favor",
];
const EMPTY_EN: &[&str] = &[
    "the", "a", "an", "of", "to", "for", "in", "on", "at", "from", "my", "me", "up", "down", "please", "project", "projects", "container", "containers", "branch", "with", "and",
];

impl Lang {
    fn verbs(self) -> Verbs {
        if self == Lang::En { VERBS_EN } else { VERBS }
    }
    fn empty(self) -> &'static [&'static str] {
        if self == Lang::En { EMPTY_EN } else { EMPTY }
    }
    /// Palavras que só ligam as partes, mesmo ouvidas tortas.
    fn joins(self) -> &'static [&'static str] {
        if self == Lang::En { &["containers", "project", "branch"] } else { &["containers", "projeto", "branch", "para"] }
    }
    fn screens(self) -> impl Iterator<Item = (&'static str, &'static [&'static str])> {
        SCREENS.iter().map(move |(id, pt, en)| (*id, if self == Lang::En { *en } else { *pt }))
    }
}

const VERB: f64 = 0.62;
/// Abrir uma janela no meio de uma conversa qualquer seria pior do que ficar quieto.
const CLEAR: f64 = 0.75;
const BRANCH: f64 = 0.7;
/// Um pedaço do nome da branch vale menos do que o nome inteiro.
const PART: f64 = 0.06;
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
fn spoken(name: &str, lang: Lang) -> Vec<String> {
    let parts = words(name);
    let mut all = vec![parts.join(" ")];
    for cut in 1..parts.len() {
        for side in [&parts[..cut], &parts[cut..]] {
            let text = side.join(" ");
            if text.len() >= 3 && !lang.empty().contains(&text.as_str()) && !all.contains(&text) {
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
    lang: Lang,
}

impl Ear {
    fn new(text: &str, lang: Lang) -> Ear {
        let mut all = words(text);
        let polite = all.iter().take_while(|w| matches!(w.as_str(), "por" | "favor" | "ei" | "oi" | "entao" | "agora" | "please" | "hey" | "now")).count();
        all.drain(..polite);
        let verbs = lang
            .verbs()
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
        let no = all.iter().take(3).any(|w| matches!(w.as_str(), "nao" | "nunca") || (lang == Lang::En && matches!(w.as_str(), "don" | "dont" | "not" | "never" | "do")));
        Ear { words: all, verbs, no, lang }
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
        rest.iter().enumerate().filter(|(i, w)| !used.contains(i) && !filler(w, self.lang)).count()
    }
}

/// Palavra que não muda o comando, mesmo ouvida torta.
fn filler(w: &String, lang: Lang) -> bool {
    lang.empty().contains(&w.as_str()) || w.len() <= 2 || lang.joins().iter().any(|f| alike(&sound(std::slice::from_ref(w)), &sound(&words(f))) >= 0.6)
}

struct Guess {
    cmd: Cmd,
    verb: usize,
    names: Vec<String>,
    score: f64,
}

/// A nota de um nome no que foi ouvido. "os containers" parece com nomes curtos, mas não é nome.
fn named(heard: &[String], name: &str, lang: Lang) -> f64 {
    let s = best(heard, name);
    if idle(&heard[s.from..s.to], lang, s.score) { 0.0 } else { s.score }
}

/// O trecho é só palavra de ligação. "Portal" soa como "para", mas dito com clareza é o nome.
fn idle(part: &[String], lang: Lang, score: f64) -> bool {
    part.iter().all(|w| filler(w, lang)) && (score < 0.95 || part.iter().all(|w| w.len() <= 2 || lang.empty().contains(&w.as_str())))
}

/// Os nomes pelos quais cada projeto atende nesta fala. Um apelido dito com clareza é escolha da pessoa:
/// os pedaços de nome dos outros projetos deixam de concorrer com ele.
fn names_of(ears: &[&Ear], world: &World) -> Vec<(i64, Vec<String>)> {
    let called = |p: &Project| p.aliases.iter().any(|a| ears.iter().any(|e| named(e.rest(), a, world.lang) >= 0.9));
    let taken = world.projects.iter().any(called);
    world
        .projects
        .iter()
        .map(|p| {
            let mut names = spoken(&p.name, world.lang);
            if taken && !called(p) {
                names.truncate(1);
            }
            names.extend(p.aliases.iter().cloned());
            (p.id, names)
        })
        .collect()
}

/// As possibilidades, da mais parecida para a menos.
fn options(ears: &[&Ear], world: &World, verbs: &[usize]) -> Vec<Guess> {
    let mut all: Vec<Guess> = Vec::new();
    // "Abra o projeto ..." nunca é uma tela, por mais que o nome se pareça com uma.
    let project = ears.iter().any(|e| e.words.iter().any(|w| w == "projeto" || w == "project"));
    let projects = names_of(ears, world);
    for &verb in verbs {
        let Verb::Does(action) = world.lang.verbs()[verb].0 else { continue };
        if action == Action::Branch {
            continue;
        }
        if action == Action::Screen && project {
            continue;
        }
        let targets: Vec<(Cmd, Vec<String>, f64)> = if action == Action::Screen {
            world.lang.screens().map(|(id, names)| (Cmd::screen(id), names.iter().map(|n| n.to_string()).collect(), SCREEN)).collect()
        } else {
            projects.iter().map(|(id, names)| (Cmd::on(action, *id), names.clone(), PROJECT)).collect()
        };
        for (cmd, names, least) in targets {
            let score = ears.iter().flat_map(|e| names.iter().map(|n| named(e.rest(), n, world.lang))).fold(0.0, f64::max);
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
    let all = ears[0].lang.verbs();
    let score = |i: usize| ears.iter().map(|e| e.verbs[i].0).fold(0.0, f64::max);
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|a, b| score(*b).total_cmp(&score(*a)));
    let top = score(order[0]);
    if top < least {
        return vec![];
    }
    let mut near: Vec<usize> = order.into_iter().filter(|i| top - score(*i) < VERB_GAP && score(*i) >= least).collect();
    // "Abre" serve para projeto e para tela: quem decide é o nome.
    let of = |a: Action| all.iter().position(|(v, _)| *v == Verb::Does(a)).unwrap_or(0);
    for (a, b) in [(of(Action::Open), of(Action::Screen)), (of(Action::Screen), of(Action::Open))] {
        if near.contains(&a) && !near.contains(&b) && score(b) >= least {
            near.push(b);
        }
    }
    near
}

/// `heard`: a mesma fala, transcrita por cada modelo.
pub fn understand(heard: &[String], world: &World) -> Answer {
    match decide(heard, world) {
        // Os limites foram medidos com fala em português. Em inglês, o app sempre pergunta.
        Answer::Do { cmd } if world.lang == Lang::En => Answer::Ask { options: vec![cmd] },
        other => other,
    }
}

fn decide(heard: &[String], world: &World) -> Answer {
    let ears: Vec<Ear> = heard.iter().map(|t| Ear::new(t, world.lang)).filter(|e| !e.words.is_empty()).collect();
    // Basta um dos dois ouvir "não".
    if ears.is_empty() || ears.iter().any(|e| e.no) {
        return Answer::Nothing;
    }
    let both: Vec<&Ear> = ears.iter().collect();
    if let Some(answer) = timer(&both, world, heard.len()) {
        return answer;
    }
    let mut verbs = verbs_of(&both, VERB);
    let Some(&first) = verbs.first() else { return Answer::Nothing };
    let table = world.lang.verbs();
    let score = |i: usize| both.iter().map(|e| e.verbs[i].0).fold(0.0, f64::max);
    if table[first].0 == Verb::Task {
        return if score(first) >= CLEAR { Answer::Task { draft: dictated(heard, &both, world, first) } } else { Answer::Nothing };
    }
    if let Some(at) = verbs.iter().position(|i| table[*i].0 == Verb::Does(Action::Branch)) {
        let verb = verbs.remove(at);
        match branches(&both, world, verb) {
            Answer::Nothing => {}
            Answer::NoBranch { .. } | Answer::Project if !verbs.is_empty() || score(verb) < CLEAR => {}
            answer => return answer,
        }
    }
    let Some(&first) = verbs.first() else { return Answer::Nothing };
    if let (Some(id), Verb::Does(action)) = (world.fixed, table[first].0) {
        return if matches!(action, Action::Screen) { Answer::Nothing } else { Answer::Ask { options: vec![Cmd::on(action, id)] } };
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
    let Verb::Does(action) = world.lang.verbs()[verb].0 else { return Answer::Nothing };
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

/// Todos os trechos do que foi ouvido, já em código de som: um repositório pode ter centenas de branches.
struct Spans(Vec<(usize, usize, Vec<u8>, f64)>);

impl Spans {
    fn new(heard: &[String], lang: Lang) -> Spans {
        let mut all = Vec::new();
        for from in 0..heard.len() {
            for to in from + 1..=heard.len().min(from + 10) {
                let part = &heard[from..to];
                if !idle(part, lang, 1.0) {
                    all.push((from, to, sound(part), if idle(part, lang, 0.0) { 0.95 } else { 0.0 }));
                }
            }
        }
        Spans(all)
    }

    fn best(&self, name: &[String]) -> Span {
        let target = sound(name);
        let mut found = Span::default();
        for (from, to, heard, least) in &self.0 {
            let len = to - from;
            // Tamanhos muito diferentes nunca chegam à nota mínima.
            let gap = heard.len().abs_diff(target.len()) as f64 * 0.5 / heard.len().max(target.len()).max(1) as f64;
            if len + 1 < name.len() || len > name.len() + 2 || 1.0 - gap <= found.score.max(BRANCH - 0.01) {
                continue;
            }
            let score = alike(heard, &target);
            if score > found.score && score >= *least {
                found = Span { score, from: *from, to: *to };
            }
        }
        found
    }
}

/// As formas de falar uma branch e quanto cada uma perde: inteira, sem o prefixo, ou um pedaço de duas
/// palavras ou mais.
fn spoken_branch(name: &str) -> Vec<(Vec<String>, f64)> {
    let whole = words(name);
    let short = name.rsplit_once('/').map(|(_, n)| words(n)).unwrap_or_else(|| whole.clone());
    let mut all = vec![(whole, 0.0)];
    for cut in 2..short.len() {
        all.push((short[..cut].to_vec(), PART));
        all.push((short[short.len() - cut..].to_vec(), PART));
    }
    if all[0].0 != short {
        all.push((short, 0.0));
    }
    all
}

/// "Brancheman" é "branch" grudada no nome.
fn unglued(heard: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for w in heard {
        match ["branche", "branch", "brench"].iter().find_map(|p| w.strip_prefix(p)).filter(|r| r.len() >= 2) {
            Some(rest) => out.extend(["branch".to_string(), rest.to_string()]),
            None => out.push(w.clone()),
        }
    }
    out
}

/// Projeto e branch, cada um com a sua nota. Nunca age na hora: trocar de branch sempre pede confirmação.
fn branches(ears: &[&Ear], world: &World, verb: usize) -> Answer {
    let lang = world.lang;
    let texts: Vec<Vec<String>> = ears.iter().map(|e| unglued(e.rest())).collect();
    let mut found: Vec<(i64, f64, Vec<Span>)> = names_of(ears, world)
        .into_iter()
        .map(|(id, names)| {
            let spans: Vec<Span> = texts
                .iter()
                .map(|t| {
                    let tops = names.iter().map(|n| best(t, n)).filter(|s| !idle(&t[s.from..s.to], lang, s.score));
                    tops.max_by(|a, b| a.score.total_cmp(&b.score).then((a.to - a.from).cmp(&(b.to - b.from)))).unwrap_or_default()
                })
                .collect();
            (id, spans.iter().map(|s| s.score).fold(0.0, f64::max), spans)
        })
        .filter(|(_, score, _)| *score >= PROJECT)
        .collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top = found.first().map(|f| f.1).unwrap_or(0.0);
    found.retain(|f| top - f.1 < GAP);
    found.truncate(4);
    // Sem projeto na frase (ou corrigido pela pessoa), a branch é procurada na fala inteira.
    let said = world.fixed.is_none() && !found.is_empty();
    if !said {
        let Some(id) = world.fixed.or(world.here) else { return Answer::Project };
        found = vec![(id, 1.0, vec![Span::default(); texts.len()])];
    }
    let mut all: Vec<(Cmd, f64, usize)> = Vec::new();
    for (id, score, spans) in &found {
        let sides: Vec<[(usize, Spans); 2]> = texts
            .iter()
            .zip(ears)
            .zip(spans)
            .map(|((t, e), s)| {
                let skip = e.verbs[verb].1.saturating_sub(1).min(t.len());
                let (from, to) = if s.score >= 0.55 { (s.from.max(skip), s.to.max(skip)) } else { (skip, skip) };
                [(skip, Spans::new(&t[skip..from], lang)), (to, Spans::new(&t[to..], lang))]
            })
            .collect();
        let known = (world.branches)(*id);
        // As que já estão no computador primeiro; as que só existem no servidor, se nenhuma delas servir.
        for remote in [false, true] {
            let before = all.len();
            for b in known.iter().filter(|b| b.remote == remote) {
                let name = if remote { b.name.split_once('/').map(|x| x.1).unwrap_or(&b.name) } else { &b.name };
                let (mut high, mut left) = (0.0f64, usize::MAX);
                for (form, loss) in spoken_branch(name) {
                    for ((side, text), project) in sides.iter().zip(&texts).zip(spans) {
                        for (start, part) in side {
                            let s = part.best(&form);
                            if s.score - loss < BRANCH {
                                continue;
                            }
                            let skip = side[0].0;
                            let used = |i: usize| i < skip || (start + s.from..start + s.to).contains(&i) || (project.score >= 0.55 && (project.from..project.to).contains(&i));
                            let over = text.iter().enumerate().filter(|(i, w)| !used(*i) && !filler(w, lang)).count();
                            if s.score - loss > high {
                                high = s.score - loss;
                                left = over;
                            } else if s.score - loss == high {
                                left = left.min(over);
                            }
                        }
                    }
                }
                // Corrigido pela pessoa, o nome errado do projeto sobra na frase, e tudo bem.
                if high > 0.0 && (left <= 1 || world.fixed.is_some()) {
                    all.push((Cmd::branch(*id, b.clone()), high + score, left));
                }
            }
            if all.len() > before {
                break;
            }
        }
    }
    all.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.2.cmp(&b.2)));
    let Some(top) = all.first().map(|o| o.1) else {
        return if said || world.fixed.is_some() || ears.iter().any(|e| e.words.iter().any(|w| w == "branch")) { Answer::NoBranch { project: found[0].0 } } else { Answer::Nothing };
    };
    // Um nome que não ficou claro mostra também os seguintes.
    let near = if top >= found[0].1 + SURE { GAP } else { GAP * 2.0 };
    Answer::Ask { options: all.into_iter().take_while(|o| top - o.1 < near).take(4).map(|o| o.0).collect() }
}

fn like(word: &str, any: &[&str]) -> f64 {
    any.iter().map(|w| alike(&sound(&words(word)), &sound(&words(w)))).fold(0.0, f64::max)
}

/// "Comece o cronômetro...", "pare o cronômetro". `None`: a fala não é sobre ele.
fn timer(ears: &[&Ear], world: &World, models: usize) -> Option<Answer> {
    let (starts, stops): (&[&str], &[&str]) = match world.lang {
        Lang::Pt => (&["comece", "comeca", "inicie", "inicia", "ligue", "liga", "rode", "retome", "continue"], &["pare", "para", "pause", "pausa", "desligue", "desliga", "encerre", "termine"]),
        Lang::En => (&["start", "begin", "resume", "run"], &["stop", "pause", "end", "finish"]),
    };
    // Para cada modelo: começar ou parar, e o que veio depois da palavra.
    let mut heard: Vec<(bool, Vec<String>)> = Vec::new();
    for e in ears {
        let Some(at) = e.words.iter().take(5).position(|w| like(w, &["cronometro", "timer"]) >= 0.75) else { continue };
        let (a, b) = (like(&e.words[0], starts), like(&e.words[0], stops));
        if at == 0 || a.max(b) < CLEAR || a == b {
            continue;
        }
        let name = e.words[at + 1..].iter().filter(|w| !world.lang.empty().contains(&w.as_str()) && !matches!(w.as_str(), "tarefa" | "task")).cloned().collect();
        heard.push((a > b, name));
    }
    let start = heard.first()?.0;
    // Um ouviu "comece" e o outro "pare".
    if heard.iter().any(|h| h.0 != start) {
        return Some(Answer::Nothing);
    }
    let agree = models > 1 && heard.len() == models;
    if !start {
        let left = heard.iter().map(|h| h.1.len()).min().unwrap_or(0);
        return Some(match (world.timing, left, agree) {
            (_, 2.., _) => Answer::Nothing,
            (false, ..) => Answer::Idle,
            (true, 0, true) => Answer::Do { cmd: Cmd::bare(Action::Stop) },
            _ => Answer::Ask { options: vec![Cmd::bare(Action::Stop)] },
        });
    }
    let ask = |tasks: Vec<i64>| if tasks.is_empty() { Answer::NoTask } else { Answer::Ask { options: tasks.into_iter().take(4).map(Cmd::start).collect() } };
    if heard.iter().any(|h| h.1.is_empty()) {
        // Sem dizer qual: as que estão em andamento, começando pelas do projeto aberto.
        let mut doing: Vec<&Task> = world.tasks.iter().filter(|t| t.doing).collect();
        doing.sort_by_key(|t| Some(t.project) != world.here);
        return Some(ask(doing.iter().map(|t| t.id).collect()));
    }
    // "Comece o cronômetro do datacenter": as em andamento nele.
    let of = |p: i64| world.tasks.iter().filter(|t| t.doing && t.project == p).map(|t| t.id).collect::<Vec<_>>();
    let project = world.projects.iter().map(|p| (p.id, heard.iter().flat_map(|h| spoken(&p.name, world.lang).into_iter().chain(p.aliases.clone()).map(|n| best(&h.1, &n).score)).fold(0.0, f64::max)));
    let project = project.filter(|p| p.1 >= SURE).max_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((id, _)) = project.filter(|p| p.1 >= 0.95 && heard.iter().all(|h| h.1.len() <= 2) && !of(p.0).is_empty()) {
        return Some(ask(of(id)));
    }
    let titled = |name: &[String], title: &str| {
        let (title, said) = (words(title), sound(name));
        let whole = title.len() <= name.len();
        let mut top = 0.0f64;
        for from in 0..title.len() {
            for len in name.len().saturating_sub(1).max(1)..=name.len() + 2 {
                if from + len <= title.len() {
                    top = top.max(alike(&said, &sound(&title[from..from + len])));
                }
            }
        }
        // Uma palavra curta solta aparece em qualquer título.
        if !whole && said.len() < 4 { 0.0 } else { top }
    };
    let mut found: Vec<(i64, f64, bool)> = world
        .tasks
        .iter()
        .map(|t| {
            let each: Vec<f64> = heard.iter().map(|h| titled(&h.1, &t.title)).collect();
            (t.id, each.iter().copied().fold(0.0, f64::max), each.iter().all(|s| *s >= SURE))
        })
        .filter(|t| t.1 >= BRANCH)
        .collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    if let Some(top) = found.first().copied() {
        found.retain(|t| top.1 - t.1 < GAP);
        if found.len() == 1 && agree && top.2 {
            return Some(Answer::Do { cmd: Cmd::start(top.0) });
        }
        return Some(ask(found.iter().map(|t| t.0).collect()));
    }
    Some(ask(project.map(|p| of(p.0)).unwrap_or_default()))
}

/// As palavras com o lugar de cada uma no texto: o título guardado mantém acentos e maiúsculas.
fn placed(text: &str) -> Vec<(String, usize, usize)> {
    let mut all = Vec::new();
    let mut from = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_alphanumeric(), from) {
            (true, None) => from = Some(i),
            (false, Some(f)) => {
                all.extend(words(&text[f..i]).into_iter().map(|w| (w, f, i)));
                from = None;
            }
            _ => {}
        }
    }
    all
}

fn tidy(text: &str) -> String {
    let text = text.trim_matches(|c: char| c.is_whitespace() || ".,:;-\"“”'".contains(c));
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

const SHOTS: &[&str] = &["print", "prints", "captura", "retrato", "screenshot"];

/// Separa projeto, título e descrição do que foi ditado.
fn dictated(heard: &[String], ears: &[&Ear], world: &World, verb: usize) -> Draft {
    let (titles, details): (&[&str], &[&str]) = if world.lang == Lang::En { (&["title", "titled"], &["description"]) } else { (&["titulo"], &["descricao"]) };
    struct Parts {
        /// Entre o verbo e o título.
        head: Vec<String>,
        title: Option<usize>,
        from: usize,
    }
    let parts = |e: &Ear| {
        let from = e.verbs[verb].1.max(1).min(e.words.len());
        let title = (from..e.words.len()).find(|i| like(&e.words[*i], titles) >= 0.8);
        let end = title.unwrap_or_else(|| e.words.len().min(from + 6));
        Parts { head: e.words[from..end].to_vec(), title, from }
    };
    let split: Vec<Parts> = ears.iter().map(|e| parts(e)).collect();
    // O projeto vem da parte que antecede o título: um nome dentro do título não conta.
    let mut found: Vec<(i64, f64, bool)> = names_of(ears, world)
        .into_iter()
        .map(|(id, names)| {
            let each: Vec<f64> = split.iter().map(|p| names.iter().map(|n| named(&p.head, n, world.lang)).fold(0.0, f64::max)).collect();
            (id, each.iter().copied().fold(0.0, f64::max), each.iter().all(|s| *s >= PROJECT))
        })
        .filter(|p| p.1 >= PROJECT)
        .collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    let near = found.iter().filter(|p| found[0].1 - p.1 < GAP).count();
    let sure = near == 1 && found[0].1 >= SURE && found[0].2;
    let project = found.first().map(|p| p.0).or(world.here);
    let shot = split.iter().any(|p| p.head.iter().any(|w| SHOTS.contains(&w.as_str())));

    // O texto é o do primeiro modelo, que escreve melhor as frases livres.
    let pick = ears.iter().position(|e| e.verbs[verb].0 >= VERB).unwrap_or(0);
    let (ear, part) = (ears[pick], &split[pick]);
    let raw = heard.iter().filter(|t| !words(t).is_empty()).nth(pick).cloned().unwrap_or_default();
    let mut at = placed(&raw);
    // As palavras de cortesia do começo saíram do `Ear`.
    at.drain(..at.len().saturating_sub(ear.words.len()));
    let empty = |w: &str| world.lang.empty().contains(&w);
    let start = match part.title {
        Some(i) => i + 1,
        None => {
            // Sem a palavra "título": ele começa depois do nome do projeto, ou da primeira pausa.
            let name = found.first().and_then(|(id, ..)| names_of(ears, world).into_iter().find(|n| n.0 == *id));
            let span = name.and_then(|(_, names)| names.iter().map(|n| best(&part.head, n)).max_by(|a, b| a.score.total_cmp(&b.score))).filter(|s| s.score >= 0.55);
            let pause = |i: usize| i < at.len() && raw[at[i - 1].2..at[i].1].contains([',', '.', ':', ';']);
            let mut i = match span {
                Some(s) => part.from + s.to,
                None if !found.is_empty() || shot => (part.from + 1..(part.from + 6).min(at.len())).find(|i| pause(*i)).unwrap_or(part.from),
                None => part.from,
            };
            while i < at.len() && (empty(&at[i].0) || SHOTS.contains(&at[i].0.as_str())) && (span.is_none() || SHOTS.iter().any(|s| at[i..at.len().min(i + 3)].iter().any(|w| w.0 == *s))) {
                i += 1;
            }
            i
        }
    };
    let detail = (start + 1..at.len()).find(|i| like(&at[*i].0, details) >= 0.8);
    let slice = |from: usize, to: usize| if from < to && to <= at.len() { tidy(&raw[at[from].1..at[to - 1].2]) } else { String::new() };
    let mut end = detail.unwrap_or(at.len());
    // "... e a descrição": o que liga as duas partes não é do título.
    while detail.is_some() && end > start + 1 && matches!(at[end - 1].0.as_str(), "e" | "a" | "com" | "and" | "the" | "with") {
        end -= 1;
    }
    Draft { project, sure, shot, title: slice(start, end).chars().take(300).collect(), notes: detail.map(|d| slice(d + 1, at.len())).unwrap_or_default() }
}

/// O nome que não foi reconhecido, como cada modelo o ouviu. É o que pode virar um apelido.
pub fn leftover(heard: &[String], world: &World, answer: &Answer) -> Vec<String> {
    let ears: Vec<Ear> = heard.iter().map(|t| Ear::new(t, world.lang)).filter(|e| !e.words.is_empty() && !e.no).collect();
    let both: Vec<&Ear> = ears.iter().collect();
    if both.is_empty() {
        return vec![];
    }
    let Some(&verb) = verbs_of(&both, VERB).first() else { return vec![] };
    let branch = match answer {
        Answer::Ask { options } => options.first().and_then(|o| o.branch.as_ref()),
        _ => None,
    };
    let mut all: Vec<String> = Vec::new();
    for e in &both {
        let mut rest = unglued(&e.words[e.verbs[verb].1.max(1).min(e.words.len())..]);
        if let Some(b) = branch {
            let spans = Spans::new(&rest, world.lang);
            let name = if b.remote { b.name.split_once('/').map(|x| x.1).unwrap_or(&b.name) } else { &b.name };
            if let Some(s) = spoken_branch(name).iter().map(|(f, _)| spans.best(f)).max_by(|a, b| a.score.total_cmp(&b.score)).filter(|s| s.score > 0.0) {
                rest.drain(s.from..);
            }
        }
        let keep = |w: &String| !filler(w, world.lang);
        let (Some(a), Some(z)) = (rest.iter().position(keep), rest.iter().rposition(keep)) else { continue };
        let name = rest[a..=z].join(" ");
        if z - a < 4 && alias(&name, world.lang).is_ok() && !all.iter().any(|n| same(n, &name)) {
            all.push(name);
        }
    }
    all
}

/// Dois nomes que o app ouviria como o mesmo.
pub fn same(a: &str, b: &str) -> bool {
    sound(&words(a)) == sound(&words(b))
}

/// Um apelido como ele é guardado, ou por que não serve.
pub fn alias(text: &str, lang: Lang) -> Result<String, String> {
    let parts = words(text);
    let clean = parts.join(" ");
    if clean.len() < 3 || clean.len() > 40 || parts.len() > 5 || parts.iter().all(|w| filler(w, lang)) {
        return Err(ts!("Use um nome de 3 a 40 letras que não seja uma palavra comum dos comandos.", "Use a name of 3 to 40 letters that is not a common command word.").into());
    }
    Ok(clean)
}

/// O texto que prepara o reconhecedor: os verbos e os nomes que podem aparecer. Curto, porque uma lista
/// longa perde o efeito.
pub fn hint(world: &World) -> String {
    let mut text = String::from(match world.lang {
        Lang::Pt => "Comandos: suba, derrube, troque para a branch main, abra, logs, crie uma tarefa com o título e a descrição. Projetos: ",
        Lang::En => "Commands: start, stop, switch to the main branch, open, logs, create a task with the title and the description. Projects: ",
    });
    let mut names = Vec::new();
    let mut size = 0;
    for name in world.projects.iter().map(|p| &p.name).chain(world.projects.iter().flat_map(|p| &p.aliases)) {
        let name: String = name.replace(['-', '_', '/', '.'], " ").chars().filter(|c| !c.is_control()).take(40).collect();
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
