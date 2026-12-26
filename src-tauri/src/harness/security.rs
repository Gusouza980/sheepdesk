//! A auditoria de segurança do bc-harness: o que já existe em `.spec/security/`, em que ponto ela está e
//! os problemas que achou. Só leitura: quem escreve são os comandos do plugin e o ralph.

use super::docs::{self, Doc};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

pub const SURFACE: &str = ".spec/security/SURFACE.md";
pub const FIXES: &str = ".spec/security/FIXES.md";
const DIR: &str = ".spec/security";
/// Aprovado pela pessoa e conferido pelo plugin: só depois disso o app o executa.
pub const SANDBOX: &str = ".spec/security/sandbox/sandbox.sh";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finding {
    /// Continua a mesma quando o mapa é refeito.
    pub key: String,
    /// O número dele no mapa (E12, G3...).
    pub id: String,
    pub phase: u32,
    pub title: String,
    /// Reproduzido no sandbox. Falso: só suspeita.
    pub confirmed: bool,
    pub severity: String,
    pub note: String,
}

/// Uma causa do relatório: um controle que falta, com todos os achados que vêm dele.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Cause {
    pub id: String,
    pub title: String,
    /// critical, high, medium, low ou info.
    pub severity: String,
    /// confirmed, suspect ou rejected.
    pub confidence: String,
    pub findings: Vec<String>,
    pub cause: String,
    pub impact: String,
    pub exploit: String,
    pub fix: String,
    /// fix, accept, false-positive, investigate, split, ou vazia enquanto ninguém decidiu.
    pub decision: String,
    pub reason: String,
    /// A decisão era corrigir e a auditoria não acha mais o problema.
    pub resolved: bool,
    /// A fase do FIXES.md que a corrige.
    pub phase: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct Security {
    pub docs: Vec<Doc>,
    pub items: usize,
    pub phases: usize,
    /// As fases com resultado para o mapa atual.
    pub audited: BTreeSet<u32>,
    /// missing, invalid, unapproved, stale ou ready.
    pub sandbox: &'static str,
    pub sandbox_problems: Vec<String>,
    pub findings: Vec<Finding>,
    pub causes: Vec<Cause>,
    /// Achados que ainda não estão no relatório nem têm decisão.
    pub untriaged: usize,
    pub resolved: usize,
}

/// Um arquivo comum da auditoria. Atalhos ficam de fora: ele pode ter sido escrito por uma IA.
fn plain(root: &Path, rel: &str) -> Option<String> {
    let path = root.join(DIR).join(rel);
    let meta = path.symlink_metadata().ok()?;
    let real = path.canonicalize().ok()?;
    let inside = real.starts_with(root.canonicalize().ok()?.join(DIR));
    (meta.is_file() && meta.len() < 4 * 1024 * 1024 && inside).then(|| std::fs::read(real).ok()).flatten().map(|b| String::from_utf8_lossy(&b).into_owned())
}

struct Item {
    id: String,
    phase: u32,
    title: String,
    ckey: String,
}

/// Os itens do mapa, com a chave estável que o ralph e a triagem calculam.
fn items(surface: &str) -> Vec<Item> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let (mut phase, mut all) = (0, Vec::new());
    for line in surface.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            phase = rest.strip_prefix("Phase ").filter(|_| docs::phase(line)).and_then(|r| r.split(':').next()?.parse().ok()).unwrap_or(0);
        }
        let Some((id, rest)) = line.strip_prefix("- [ ] ").filter(|_| phase > 0).and_then(|l| l.split_once(" — ")) else { continue };
        let number = id.strip_prefix(['G', 'E', 'F']).unwrap_or("");
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let quoted = rest.split('`').nth(1).filter(|_| id.starts_with('E') && rest.matches('`').count() > 1);
        let sig = quoted.map(String::from).unwrap_or_else(|| rest.split_whitespace().collect::<Vec<_>>().join(" "));
        let mut key = format!("{}|{sig}", &id[..1]);
        let times = seen.entry(key.clone()).and_modify(|n| *n += 1).or_insert(1);
        if *times > 1 {
            key = format!("{key}#{times}");
        }
        all.push(Item { id: id.into(), phase, title: rest.replace('`', ""), ckey: docs::hash(key.as_bytes())[..16].into() });
    }
    all
}

fn owasp(text: &str) -> String {
    let mut all: Vec<&str> = text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| t.len() == 3 && t.starts_with('A') && t[1..].bytes().all(|b| b.is_ascii_digit())).collect();
    all.sort_unstable();
    all.dedup();
    if all.is_empty() { "-".into() } else { all.join("+") }
}

/// O que a auditoria achou em uma fase. `None`: não foi auditada, ou foi com outro mapa.
fn results(text: &str, items: &[&Item]) -> Option<Vec<Finding>> {
    let rows: Vec<Vec<&str>> = text.lines().filter(|l| !l.is_empty()).map(|l| l.split('\t').collect()).collect();
    let same = !items.is_empty() && rows.len() == items.len() && rows.iter().zip(items).all(|(r, i)| r.len() == 9 && r[0] == i.id && r[4] == i.ckey);
    same.then(|| {
        rows.iter()
            .zip(items)
            .filter(|(r, _)| matches!(r[1], "CONFIRMED" | "SUSPECT"))
            .map(|(r, i)| Finding {
                key: format!("{}/{}", r[4], owasp(r[5])),
                id: i.id.clone(),
                phase: i.phase,
                title: crate::ssh::cut(&i.title, 300),
                confirmed: r[1] == "CONFIRMED",
                severity: r[6].into(),
                note: crate::remote::redact(&crate::ssh::cut(r[3], 600)),
            })
            .collect()
    })
}

struct Decided {
    decision: String,
    reason: String,
    resolved: bool,
}

fn decisions(text: &str) -> HashMap<String, Decided> {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let c: Vec<&str> = l.split('\t').collect();
            (c.len() == 8).then(|| (c[0].to_string(), Decided { decision: c[1].into(), reason: if c[2] == "-" { String::new() } else { c[2].into() }, resolved: c[7] == "resolved" }))
        })
        .collect()
}

/// "### RC01: título (severity: high)" e os campos dela.
fn causes(report: &str) -> Vec<Cause> {
    let mut all: Vec<Cause> = Vec::new();
    let mut inside = false;
    for line in report.lines() {
        if line.starts_with("## ") {
            inside = false;
        }
        if let Some((id, rest)) = line.strip_prefix("### ").filter(|l| l.starts_with("RC")).and_then(|l| l.split_once(": ")) {
            let (title, severity) = rest.rsplit_once(" (severity: ").map_or((rest, ""), |(t, s)| (t, s.trim_end_matches(')')));
            all.push(Cause { id: id.into(), title: title.into(), severity: severity.into(), ..Default::default() });
            inside = true;
        } else if let (true, Some((name, value)), Some(c)) = (inside, line.strip_prefix("- ").and_then(|l| l.split_once(": ")), all.last_mut()) {
            let value = value.trim();
            // Os nomes são do modelo do relatório, sempre em português.
            match name {
                n if n == pt!("Achados") => c.findings = value.split(',').map(|k| k.trim().to_string()).collect(),
                n if n == pt!("Confiança") => c.confidence = value.into(),
                n if n == pt!("Causa") => c.cause = value.into(),
                n if n == pt!("Impacto") => c.impact = value.into(),
                n if n == pt!("Exploração") => c.exploit = value.into(),
                n if n == pt!("Correção sugerida") => c.fix = value.into(),
                _ => {}
            }
        }
    }
    all
}

fn decide(c: &mut Cause, known: &HashMap<String, Decided>, fixes: &str) {
    let mine: Vec<Option<&Decided>> = c.findings.iter().map(|k| known.get(k)).collect();
    let kinds: HashSet<&str> = mine.iter().map(|d| d.map_or("", |d| d.decision.as_str())).collect();
    c.decision = if kinds.contains("") { String::new() } else if kinds.len() == 1 { mine[0].map(|d| d.decision.clone()).unwrap_or_default() } else { "split".into() };
    let reasons: BTreeMap<&str, ()> = mine.iter().flatten().filter(|d| !d.reason.is_empty()).map(|d| (d.reason.as_str(), ())).collect();
    c.reason = reasons.into_keys().collect::<Vec<_>>().join(" · ");
    c.resolved = !mine.is_empty() && mine.iter().all(|d| d.is_some_and(|d| d.resolved));
    c.phase = fixes.lines().filter(|l| docs::phase(l)).find_map(|l| {
        let (num, title) = l.strip_prefix("## Phase ")?.split_once(": ")?;
        title.starts_with(&format!("{} ", c.id)).then(|| num.parse().ok())?
    });
}

/// `static_check` é a saída do conferidor do plugin, que não sobe nada.
fn sandbox(there: bool, static_check: &str) -> (&'static str, Vec<String>) {
    if !there {
        return ("missing", vec![]);
    }
    let last = static_check.lines().rev().find(|l| l.starts_with("SUMMARY ")).unwrap_or("");
    let value = |name: &str| last.split(' ').find_map(|p| p.strip_prefix(name)?.strip_prefix('='));
    if value("static_errors") != Some("0") {
        return ("invalid", mistakes(static_check));
    }
    match value("approval") {
        Some("current") => ("ready", vec![]),
        Some("stale") => ("stale", vec![]),
        _ => ("unapproved", vec![]),
    }
}

/// Os conferidores do plugin, nos modos que só leem. Saem com erro quando reprovam: o texto é que conta.
fn gate(root: &Path, plugin: &Path, args: &[&str]) -> String {
    let script = plugin.join("scripts").join(args[0]);
    let out = std::process::Command::new("bash").arg(script).args(&args[1..]).arg(DIR).current_dir(root).stdin(std::process::Stdio::null()).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

fn mistakes(out: &str) -> Vec<String> {
    out.lines().filter_map(|l| l.trim().strip_prefix(pt!("ERRO"))).map(|l| crate::ssh::cut(l.trim_start_matches(':').trim(), 300)).take(8).collect()
}

pub fn sandbox_state(root: &Path, plugin: &Path) -> (&'static str, Vec<String>) {
    let there = plain(root, "sandbox/sandbox.sh").is_some();
    let out = if there { gate(root, plugin, &["check-sandbox.sh"]) } else { String::new() };
    sandbox(there, &out)
}

/// A proteção do Claude interrompeu a análise de alguma parte e ela ficou sem resultado. O ralph
/// repetiria o pedido; o app para, porque insistir num bloqueio de segurança não é papel dele.
pub fn refused(root: &Path) -> bool {
    let logs = std::fs::read_dir(root.join(".phases/logs")).into_iter().flatten().flatten();
    logs.filter_map(|e| Some((e.file_name().into_string().ok()?, e.path()))).any(|(name, path)| {
        let Some(part) = name.strip_suffix(".log").and_then(|n| n.split_once(".cycle-")).map(|(part, _)| part) else { return false };
        if root.join(DIR).join(format!("audit/findings/{part}.md")).exists() {
            return false;
        }
        let end = super::run::tail(&path, 256 * 1024);
        end.lines().filter(|l| l.contains("\"safety_stops\"")).any(|l| serde_json::from_str::<serde_json::Value>(l).is_ok_and(|v| v["type"] == "result" && v["safety_stops"].as_u64().is_some_and(|n| n > 0)))
    })
}

/// Para só rodar depois o mesmo script que foi aprovado.
pub fn fingerprint(root: &Path) -> Option<String> {
    plain(root, "sandbox/sandbox.sh").map(|t| docs::hash(t.as_bytes()))
}

/// Derruba o ambiente isolado. Ao fechar o app não há tempo de esperar: ele desce sozinho.
pub fn down(root: &Path, before: &str, wait: bool) {
    if fingerprint(root).as_deref() != Some(before) {
        return;
    }
    let mut command = std::process::Command::new("setsid");
    command.args(if wait { ["-w"] } else { ["-f"] }).args(["timeout", "120", "bash", SANDBOX, "down"]).current_dir(root);
    let none = std::process::Stdio::null;
    let _ = command.stdin(none()).stdout(none()).stderr(none()).status();
}

/// Os documentos da auditoria. Com o plugin, o mapa e as correções passam também pelo conferidor dele.
pub fn documents(root: &Path, plugin: Option<&Path>) -> Vec<Doc> {
    let mut all = vec![
        document(root, "SURFACE.md", "# ", true),
        document(root, "ACCESS.md", "# ", false),
        document(root, "LIFECYCLE.md", "# ", false),
        document(root, "SANDBOX.md", "# ", false),
        document(root, "REPORT.md", "# Security Report: ", false),
        document(root, "FIXES.md", "# Fixes: ", true),
    ];
    let Some(plugin) = plugin else { return all };
    for (i, args) in [(0, &["check-surface.sh"][..]), (5, &["check-triage.sh", "fixes"][..])] {
        if all[i].state == docs::State::Ready {
            let bad = mistakes(&gate(root, plugin, args));
            if !bad.is_empty() {
                all[i].state = docs::State::Invalid;
                all[i].problems = bad;
            }
        }
    }
    all
}

fn document(root: &Path, name: &str, start: &str, phases: bool) -> Doc {
    let text = plain(root, name);
    let mut bad = Vec::new();
    if let Some(t) = &text {
        if !t.lines().next().is_some_and(|l| l.starts_with(start)) {
            bad.push(ts!("O título não está no formato esperado.", "The title is not in the expected format.").to_string());
        }
        if phases && !t.lines().any(docs::phase) {
            bad.push(ts!("Nenhuma fase encontrada.", "No phase found.").to_string());
        }
    }
    docs::doc(format!("{DIR}/{name}"), text.as_deref(), bad, false)
}

fn audited(root: &Path, items: &[Item]) -> (BTreeSet<u32>, Vec<Finding>) {
    let (mut done, mut findings) = (BTreeSet::new(), Vec::new());
    for n in items.iter().map(|i| i.phase).collect::<BTreeSet<_>>() {
        let mine: Vec<&Item> = items.iter().filter(|i| i.phase == n).collect();
        if let Some(found) = plain(root, &format!("audit/results/phase-{n:02}.tsv")).and_then(|t| results(&t, &mine)) {
            done.insert(n);
            findings.extend(found);
        }
    }
    (done, findings)
}

/// O histórico do app não serve aqui: o mapa pode ter sido refeito.
pub fn done(root: &Path) -> BTreeSet<u32> {
    audited(root, &items(&plain(root, "SURFACE.md").unwrap_or_default())).0
}

pub fn read(root: &Path, plugin: Option<&Path>) -> Security {
    let items = items(&plain(root, "SURFACE.md").unwrap_or_default());
    let phases: BTreeSet<u32> = items.iter().map(|i| i.phase).collect();
    let (audited, findings) = audited(root, &items);
    let known = decisions(&plain(root, "DECISIONS.tsv").unwrap_or_default());
    let fixes = plain(root, "FIXES.md").unwrap_or_default();
    let mut causes = causes(&plain(root, "REPORT.md").unwrap_or_default());
    causes.iter_mut().for_each(|c| decide(c, &known, &fixes));
    let reported: HashSet<&String> = causes.iter().flat_map(|c| &c.findings).collect();
    let untriaged = findings.iter().filter(|f| !reported.contains(&f.key) && !known.get(&f.key).is_some_and(|d| !d.resolved)).count();
    let (state, sandbox_problems) = plugin.map_or(("missing", vec![]), |p| sandbox_state(root, p));
    Security {
        docs: documents(root, plugin),
        items: items.len(),
        phases: phases.len(),
        audited,
        sandbox: state,
        sandbox_problems,
        untriaged,
        resolved: known.values().filter(|d| d.resolved).count(),
        findings,
        causes,
    }
}
