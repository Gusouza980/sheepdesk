//! O review de verdade no GitHub e no GitLab: comentários na linha, aprovar e pedir mudanças,
//! conversas, o que mudou desde uma versão e a fila de PRs. Os dois serviços ficam com a mesma cara
//! aqui, para as telas não precisarem saber qual é qual.
//!
//! Tudo o que chega (títulos, comentários, nomes) foi escrito por terceiros: é dado, nunca ordem.

use crate::github::{self, GitHub, Pull, PullFile};
use crate::gitlab::{self, GitLab};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// PRs abertos lidos por repositório, os mexidos por último primeiro.
pub const QUEUE_MAX: usize = 50;
/// No GitLab cada MR custa algumas consultas.
const GITLAB_QUEUE_MAX: usize = 30;
/// Linhas somadas e removidas a partir das quais um PR é "grande", se o time não disser outro número.
pub const LARGE: u64 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Comment,
    Approve,
    Changes,
}

/// O que alguém achou do PR.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Opinion {
    pub author: String,
    pub verdict: Verdict,
    pub at: String,
    /// O commit que a pessoa viu. Vazio: o serviço não diz.
    pub sha: String,
    pub body: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    pub author: String,
    pub body: String,
    pub at: String,
}

/// Uma conversa do PR: na linha, no arquivo ou geral.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Thread {
    pub id: String,
    pub path: Option<String>,
    pub line: Option<u32>,
    /// A linha é da versão antiga (foi removida).
    pub old_side: bool,
    /// `None`: esta conversa não tem como ser resolvida (comentário solto).
    pub resolved: Option<bool>,
    /// O trecho comentado já mudou.
    pub outdated: bool,
    pub url: String,
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Talk {
    /// Todas, em ordem.
    pub opinions: Vec<Opinion>,
    pub threads: Vec<Thread>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineNote {
    pub path: String,
    pub line: u32,
    #[serde(default)]
    pub old_side: bool,
    pub body: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Sent {
    pub url: Option<String>,
    /// Foi, mas não por inteiro: a pessoa precisa saber.
    pub warning: Option<String>,
}

/// O que mudou entre dois commits.
#[derive(Debug, Clone, Serialize)]
pub struct Since {
    pub files: Vec<PullFile>,
    /// A história da branch foi reescrita (rebase): não dá para separar o que é novo.
    pub rewritten: bool,
}

/// De quem é a vez.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    Draft,
    /// Ninguém deu um veredito.
    Waiting,
    /// Pediram mudanças e o autor já enviou commits novos.
    Again,
    /// Pediram mudanças: a vez é do autor.
    Changes,
    Approved,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub author: String,
    pub mine: bool,
    pub created_at: String,
    /// Desde quando espera por quem tem a vez.
    pub since: String,
    pub head: String,
    pub base: String,
    pub head_sha: String,
    pub additions: u64,
    pub deletions: u64,
    pub files: u64,
    /// "ok", "failed", "running" ou "none".
    pub ci: &'static str,
    /// O PR pede a revisão de quem está usando o app.
    pub requested: bool,
    pub turn: Turn,
    /// O último veredito de cada pessoa.
    pub opinions: Vec<Opinion>,
    /// O último veredito de quem usa o app.
    pub yours: Option<Opinion>,
    /// Quantas vezes pediram mudanças.
    pub rounds: u64,
    pub open_threads: u64,
    pub signals: Vec<&'static str>,
    /// Pelo CODEOWNERS, quem usa o app pode revisar. `None`: não se aplica ou não dá para saber.
    pub owner: Option<bool>,
    /// Os arquivos mexidos, para achar colisões. Só na memória.
    #[serde(skip)]
    pub paths: Vec<String>,
}

pub(crate) fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

pub(crate) fn web(v: &Value) -> String {
    v.as_str().filter(|u| u.starts_with("https://") || u.starts_with("http://")).unwrap_or_default().to_string()
}

pub(crate) fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// O último veredito de cada um. Comentar depois de aprovar não desfaz a aprovação.
fn latest(opinions: &[Opinion], author: &str) -> Vec<Opinion> {
    let mut last: BTreeMap<String, Opinion> = BTreeMap::new();
    for o in opinions.iter().filter(|o| !same(&o.author, author)) {
        let key = o.author.to_ascii_lowercase();
        if o.verdict != Verdict::Comment || last.get(&key).is_none_or(|p| p.verdict == Verdict::Comment) {
            last.insert(key, o.clone());
        }
    }
    let mut all: Vec<Opinion> = last.into_values().map(|o| Opinion { body: String::new(), ..o }).collect();
    all.sort_by(|a, b| a.at.cmp(&b.at));
    all
}

fn turn(draft: bool, latest: &[Opinion], head_sha: &str, asked: &[String]) -> Turn {
    if draft {
        return Turn::Draft;
    }
    let changes: Vec<&Opinion> = latest.iter().filter(|o| o.verdict == Verdict::Changes).collect();
    if !changes.is_empty() {
        // Chamado de novo pelo autor, ou com commits novos desde o pedido: a vez voltou.
        let answered = |o: &&Opinion| asked.iter().any(|a| same(a, &o.author)) || (!o.sha.is_empty() && o.sha != head_sha);
        return if changes.iter().all(answered) { Turn::Again } else { Turn::Changes };
    }
    if latest.iter().any(|o| o.verdict == Verdict::Approve) { Turn::Approved } else { Turn::Waiting }
}

/// O que merece olhar com calma, só pelos nomes dos arquivos e pelo tamanho.
pub fn signals<'a>(paths: impl Iterator<Item = &'a str>, lines: u64, large: u64) -> Vec<&'static str> {
    let lower: Vec<String> = paths.map(|p| p.to_ascii_lowercase()).collect();
    let name = |p: &str| p.rsplit('/').next().unwrap_or("").to_string();
    let part = |p: &str, words: &[&str]| p.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| words.contains(&w));
    let manifest = |n: &str| {
        matches!(n, "package.json" | "cargo.toml" | "composer.json" | "go.mod" | "pyproject.toml" | "gemfile" | "pom.xml" | "build.gradle" | "build.gradle.kts" | "pubspec.yaml")
            || (n.starts_with("requirements") && n.ends_with(".txt"))
            || n.ends_with(".csproj")
    };
    let test = |p: &str| part(p, &["test", "tests", "spec", "specs", "__tests__", "e2e", "cypress"]) || name(p).contains("test.") || name(p).contains("tests.") || name(p).starts_with("test_");
    let code = |p: &str| {
        [".rs", ".ts", ".tsx", ".js", ".jsx", ".vue", ".svelte", ".php", ".py", ".go", ".rb", ".java", ".kt", ".cs", ".swift", ".dart", ".ex", ".scala", ".c", ".cc", ".cpp"].iter().any(|e| p.ends_with(e))
    };
    let mut out = Vec::new();
    if lines > large {
        out.push("large");
    }
    if lower.iter().any(|p| part(p, &["migration", "migrations", "migrate"]) || p.ends_with(".sql") || name(p) == "schema.prisma") {
        out.push("migration");
    }
    if lower.iter().any(|p| !test(p) && part(p, &["auth", "authentication", "authorization", "login", "oauth", "password", "passwords", "permission", "permissions", "session", "sessions", "security", "crypto", "jwt", "acl", "policy", "policies"])) {
        out.push("auth");
    }
    if lower.iter().any(|p| manifest(&name(p))) {
        out.push("dependencies");
    }
    if lower.iter().any(|p| p.starts_with(".github/workflows/") || p.starts_with(".gitlab-ci") || p.starts_with("terraform/") || part(&name(p), &["dockerfile", "jenkinsfile"])) {
        out.push("pipeline");
    }
    if lines >= 30 && lower.iter().any(|p| code(p) && !test(p)) && !lower.iter().any(|p| test(p)) {
        out.push("no_tests");
    }
    out
}

// Linhas do diff -------------------------------------------------------------------------------

/// Cada linha visível do diff: (número antigo, número novo).
pub fn diff_lines(patch: &str) -> Vec<(Option<u32>, Option<u32>)> {
    let (mut old, mut new) = (0u32, 0u32);
    let mut out = Vec::new();
    for raw in patch.lines() {
        if raw.starts_with("@@") {
            let start = |sign: char| raw.split(sign).nth(1).and_then(|s| s.split([',', ' ']).next()).and_then(|s| s.parse().ok()).unwrap_or(0);
            (old, new) = (start('-'), start('+'));
        } else if raw.starts_with('-') {
            out.push((Some(old), None));
            old += 1;
        } else if raw.starts_with('+') {
            out.push((None, Some(new)));
            new += 1;
        } else if !raw.starts_with('\\') {
            out.push((Some(old), Some(new)));
            old += 1;
            new += 1;
        }
    }
    out
}

fn place(files: &[PullFile], note: &LineNote) -> Option<(String, (Option<u32>, Option<u32>))> {
    let file = files.iter().find(|f| f.filename == note.path)?;
    let pair = diff_lines(file.patch.as_deref()?).into_iter().find(|(old, new)| if note.old_side { *old == Some(note.line) && new.is_none() } else { *new == Some(note.line) })?;
    Some((file.previous_filename.clone().unwrap_or_else(|| file.filename.clone()), pair))
}

/// Divide a saída de `git diff` em arquivos, no formato que os serviços usam.
pub fn split_diff(diff: &str) -> Vec<PullFile> {
    let mut out: Vec<PullFile> = Vec::new();
    let mut hunks = false;
    // Os nomes vêm entre aspas quando têm caracteres especiais.
    let path = |raw: &str| {
        let raw = raw.trim_end_matches('\t').trim_matches('"');
        (raw != "/dev/null").then(|| raw.split_once('/').map_or(raw, |(_, p)| p).to_string())
    };
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            hunks = false;
            let name = rest.rsplit_once(" b/").map_or(rest, |(_, n)| n).trim_matches('"').to_string();
            out.push(PullFile { filename: name, previous_filename: None, status: "modified".into(), additions: 0, deletions: 0, patch: None });
            continue;
        }
        let Some(file) = out.last_mut() else { continue };
        if !hunks {
            if line.starts_with("@@") {
                hunks = true;
            } else {
                if line.starts_with("new file") {
                    file.status = "added".into();
                } else if line.starts_with("deleted file") {
                    file.status = "removed".into();
                } else if let Some(from) = line.strip_prefix("rename from ") {
                    file.status = "renamed".into();
                    file.previous_filename = Some(from.trim_matches('"').into());
                } else if let Some(to) = line.strip_prefix("rename to ") {
                    file.filename = to.trim_matches('"').into();
                } else if let Some(name) = line.strip_prefix("+++ ").and_then(path) {
                    file.filename = name;
                } else if line.starts_with("Binary files ") {
                    // Sem trecho, conta como mudança para aparecer entre os não analisados.
                    file.additions = 1;
                }
                continue;
            }
        }
        match line.as_bytes().first() {
            Some(b'+') => file.additions += 1,
            Some(b'-') => file.deletions += 1,
            _ => {}
        }
        let patch = file.patch.get_or_insert_with(String::new);
        patch.push_str(line);
        patch.push('\n');
    }
    out
}

// Donos por pasta (CODEOWNERS) -------------------------------------------------------------------

/// O caminho casa com o padrão? As regras são as do `.gitignore`, no que o CODEOWNERS aceita.
fn matches(pattern: &str, path: &str) -> bool {
    fn glob(p: &[u8], s: &[u8]) -> bool {
        match p {
            [] => s.is_empty(),
            [b'*', b'*', b'/', rest @ ..] => glob(rest, s) || s.iter().enumerate().any(|(i, c)| *c == b'/' && glob(rest, &s[i + 1..])),
            [b'*', b'*'] => true,
            [b'*', rest @ ..] => (0..=s.len()).take_while(|i| *i == 0 || s[*i - 1] != b'/').any(|i| glob(rest, &s[i..])),
            [b'?', rest @ ..] => !s.is_empty() && s[0] != b'/' && glob(rest, &s[1..]),
            [c, rest @ ..] => s.first() == Some(c) && glob(rest, &s[1..]),
        }
    }
    // Um padrão absurdo não pode travar a fila.
    if pattern.len() > 300 || path.len() > 1000 || pattern.matches('*').count() > 12 {
        return false;
    }
    let folder = pattern.ends_with('/');
    let clean = pattern.trim_end_matches('/');
    let anchored = clean.trim_start_matches('/').contains('/') || clean.starts_with('/');
    let clean = clean.trim_start_matches('/');
    if clean.is_empty() {
        return true;
    }
    let base = if anchored { clean.to_string() } else { format!("**/{clean}") };
    let inside = format!("{base}/**");
    (!folder && glob(base.as_bytes(), path.as_bytes())) || (!clean.ends_with("/*") && glob(inside.as_bytes(), path.as_bytes()))
}

/// Os donos de cada arquivo. No GitLab há seções, cada uma com a sua última regra que casa.
fn owners<'a>(codeowners: &'a str, path: &str) -> Vec<&'a str> {
    let mut sections: Vec<(Vec<&str>, Option<Vec<&str>>)> = vec![(Vec::new(), None)];
    for line in codeowners.lines().take(5000) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let is_owner = |w: &&str| w.contains('@');
        if (line.starts_with('[') || line.starts_with("^[")) && line.contains(']') {
            let rest = line.rsplit_once(']').map_or("", |(_, r)| r);
            sections.push((rest.split_whitespace().filter(is_owner).collect(), None));
            continue;
        }
        let mut words = line.split_whitespace().take_while(|w| !w.starts_with('#'));
        let Some(pattern) = words.next() else { continue };
        if matches(pattern, path) {
            let named: Vec<&str> = words.filter(is_owner).collect();
            let section = sections.last_mut().unwrap();
            section.1 = Some(if named.is_empty() { section.0.clone() } else { named });
        }
    }
    sections.into_iter().filter_map(|(_, found)| found).flatten().collect()
}

/// `me` é dono de algum arquivo do PR? `None`: ninguém é dono, ou só há times, que daqui não dá
/// para abrir; nesses casos o app não impede.
pub fn owns<'a>(codeowners: &str, paths: impl Iterator<Item = &'a str>, me: &str) -> Option<bool> {
    let mut named = false;
    let mut unknown = false;
    for path in paths {
        for owner in owners(codeowners, path) {
            let login = owner.trim_start_matches('@');
            if same(login, me) {
                return Some(true);
            }
            named = true;
            unknown |= login.contains('/') || !owner.starts_with('@');
        }
    }
    (named && !unknown).then_some(false)
}

// GitHub -------------------------------------------------------------------------------------------

const QUEUE_QUERY: &str = "query($o:String!,$r:String!,$n:Int!){viewer{login} repository(owner:$o,name:$r){pullRequests(states:OPEN,first:$n,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{
number title url isDraft createdAt additions deletions changedFiles headRefName baseRefName headRefOid author{login}
reviewRequests(first:20){nodes{requestedReviewer{... on User{login}}}}
latestOpinionatedReviews(first:20){nodes{author{login} state submittedAt url commit{oid}}}
changes:reviews(states:[CHANGES_REQUESTED]){totalCount}
reviewThreads(first:100){nodes{isResolved}}
files(first:100){nodes{path}}
commits(last:1){nodes{commit{committedDate statusCheckRollup{state}}}}}}}}";

const TALK_QUERY: &str = "query($o:String!,$r:String!,$n:Int!,$after:String){repository(owner:$o,name:$r){pullRequest(number:$n){
reviews(last:100){nodes{author{login} state body submittedAt url commit{oid}}}
comments(last:50){nodes{id author{login} body createdAt url isMinimized}}
reviewThreads(first:100,after:$after){pageInfo{hasNextPage endCursor} nodes{id isResolved isOutdated path line originalLine diffSide comments(first:50){nodes{author{login} body createdAt url}}}}}}}";

pub(crate) fn login(v: &Value) -> String {
    // Conta apagada: o GitHub mostra "ghost".
    v["author"]["login"].as_str().unwrap_or("ghost").to_string()
}

pub(crate) fn github_opinion(v: &Value) -> Option<Opinion> {
    let verdict = match v["state"].as_str()? {
        "APPROVED" => Verdict::Approve,
        "CHANGES_REQUESTED" => Verdict::Changes,
        "COMMENTED" => Verdict::Comment,
        // Dispensado não vale mais; pendente ainda não foi enviado.
        _ => return None,
    };
    Some(Opinion { author: login(v), verdict, at: text(&v["submittedAt"]), sha: text(&v["commit"]["oid"]), body: text(&v["body"]), url: web(&v["url"]) })
}

pub(crate) fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

fn github_talk(pull: &Value) -> Talk {
    let mut talk = Talk { opinions: nodes(&pull["reviews"]).filter_map(github_opinion).collect(), threads: Vec::new() };
    let note = |c: &Value| Note { author: login(c), body: text(&c["body"]), at: text(&c["createdAt"]) };
    for t in nodes(&pull["reviewThreads"]) {
        let notes: Vec<Note> = nodes(&t["comments"]).map(note).collect();
        if notes.is_empty() {
            continue;
        }
        talk.threads.push(Thread {
            id: text(&t["id"]),
            path: Some(text(&t["path"])),
            line: t["line"].as_u64().or_else(|| t["originalLine"].as_u64()).map(|l| l as u32),
            old_side: t["diffSide"] == "LEFT",
            resolved: Some(t["isResolved"] == true),
            outdated: t["isOutdated"] == true,
            url: web(&t["comments"]["nodes"][0]["url"]),
            notes,
        });
    }
    talk.threads.extend(nodes(&pull["comments"]).filter(|c| c["isMinimized"] != true).map(|c| Thread {
        id: text(&c["id"]), path: None, line: None, old_side: false, resolved: None, outdated: false, url: web(&c["url"]), notes: vec![note(c)],
    }));
    talk
}

fn github_entry(v: &Value, me: &str, codeowners: Option<&str>, large: u64) -> Entry {
    let author = login(v);
    let asked: Vec<String> = nodes(&v["reviewRequests"]).map(|r| text(&r["requestedReviewer"]["login"])).filter(|l| !l.is_empty()).collect();
    let all: Vec<Opinion> = nodes(&v["latestOpinionatedReviews"]).filter_map(github_opinion).collect();
    let opinions = latest(&all, &author);
    let head_sha = text(&v["headRefOid"]);
    let turn = turn(v["isDraft"] == true, &opinions, &head_sha, &asked);
    let commit = &v["commits"]["nodes"][0]["commit"];
    let paths = || nodes(&v["files"]).filter_map(|f| f["path"].as_str());
    let number = |k: &str| v[k].as_u64().unwrap_or(0);
    let created_at = text(&v["createdAt"]);
    Entry {
        number: number("number"),
        title: text(&v["title"]),
        url: web(&v["url"]),
        mine: same(&author, me),
        since: since(turn, &created_at, &text(&commit["committedDate"]), &opinions),
        created_at,
        head: text(&v["headRefName"]),
        base: text(&v["baseRefName"]),
        additions: number("additions"),
        deletions: number("deletions"),
        files: number("changedFiles"),
        ci: match commit["statusCheckRollup"]["state"].as_str() {
            Some("SUCCESS") => "ok",
            Some("FAILURE" | "ERROR") => "failed",
            Some("PENDING" | "EXPECTED") => "running",
            _ => "none",
        },
        requested: asked.iter().any(|a| same(a, me)),
        turn,
        rounds: v["changes"]["totalCount"].as_u64().unwrap_or(0),
        open_threads: nodes(&v["reviewThreads"]).filter(|t| t["isResolved"] == false).count() as u64,
        signals: signals(paths(), number("additions") + number("deletions"), large),
        owner: codeowners.and_then(|c| owns(c, paths(), me)),
        yours: opinions.iter().find(|o| same(&o.author, me)).cloned(),
        paths: paths().map(String::from).collect(),
        opinions,
        author,
        head_sha,
    }
}

/// Desde quando espera por quem tem a vez.
fn since(turn: Turn, created: &str, pushed: &str, opinions: &[Opinion]) -> String {
    let last = |v: Verdict| opinions.iter().filter(|o| o.verdict == v).map(|o| o.at.as_str()).filter(|at| !at.is_empty()).max().unwrap_or(created);
    match turn {
        Turn::Draft | Turn::Waiting => created,
        // O commit pode ser mais antigo que o pedido (enviado depois): vale o mais novo dos dois.
        Turn::Again => {
            let asked = last(Verdict::Changes);
            if epoch(pushed) > epoch(asked) { pushed } else { asked }
        }
        Turn::Changes => last(Verdict::Changes),
        Turn::Approved => last(Verdict::Approve),
    }
    .to_string()
}

pub(crate) fn epoch(at: &str) -> i64 {
    gitlab::parse_iso_epoch_secs(at).unwrap_or(0)
}

fn decode(content: &Value) -> Option<String> {
    let raw: String = content["content"].as_str()?.chars().filter(|c| !c.is_whitespace()).collect();
    String::from_utf8(crate::webpush::b64url_decode(&raw).ok()?).ok()
}

/// O serviço respondeu "não encontrado"?
pub(crate) fn absent(error: &str) -> bool {
    ["Não encontrado no Git", "Not found on Git"].iter().any(|p| error.starts_with(p))
}

fn merge_files(a: &mut Vec<PullFile>, all: &[PullFile]) {
    // Um merge da branch principal traz mudanças que não são deste PR.
    a.retain(|f| all.iter().any(|x| x.filename == f.filename || x.previous_filename.as_ref() == Some(&f.filename)));
}

impl GitHub {
    pub(crate) fn graphql(&self, query: &str, variables: Value) -> Result<Value, String> {
        self.require_token()?;
        let answer = self.call("POST", github::GRAPHQL, Some(&json!({ "query": query, "variables": variables })))?;
        if let Some(e) = answer["errors"].get(0) {
            // Falta de permissão em um campo (o CI, por exemplo) vem junto dos dados: segue com o resto.
            let partial = answer["data"].as_object().is_some_and(|d| d.values().any(|v| !v.is_null()) && d.get("repository").is_none_or(|r| !r.is_null()));
            if !partial {
                let detail: String = e["message"].as_str().unwrap_or("?").chars().take(300).collect();
                return Err(match e["type"].as_str() {
                    Some("NOT_FOUND") => ts!("Não encontrado no GitHub. Se o repositório é privado ou de organização, confira as permissões do token ou do GitHub CLI (gh) em IA e integrações.", "Not found on GitHub. If the repository is private or belongs to an organization, check the permissions of the token or of the GitHub CLI (gh) in AI and integrations.").into(),
                    _ => tr!("O GitHub recusou: {detail}", "GitHub refused: {detail}"),
                });
            }
        }
        Ok(answer["data"].clone())
    }

    pub fn queue(&self, owner: &str, repo: &str, by_owner: bool, large: u64) -> Result<Vec<Entry>, String> {
        let data = self.graphql(QUEUE_QUERY, json!({ "o": owner, "r": repo, "n": QUEUE_MAX }))?;
        let me = text(&data["viewer"]["login"]);
        let pulls: Vec<&Value> = nodes(&data["repository"]["pullRequests"]).collect();
        let base = pulls.first().map(|p| text(&p["baseRefName"])).unwrap_or_default();
        let file = if by_owner && !pulls.is_empty() { self.codeowners(owner, repo, &base)? } else { None };
        Ok(pulls.into_iter().map(|p| github_entry(p, &me, file.as_deref(), large)).collect())
    }

    fn codeowners(&self, owner: &str, repo: &str, branch: &str) -> Result<Option<String>, String> {
        for path in [".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS"] {
            match self.call("GET", &format!("/repos/{owner}/{repo}/contents/{path}?ref={}", gitlab::percent_encode(branch)), None) {
                Ok(v) => return Ok(decode(&v)),
                Err(e) if absent(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    pub fn talk(&self, owner: &str, repo: &str, number: u64) -> Result<Talk, String> {
        let mut talk = Talk::default();
        let mut after = Value::Null;
        for page in 0..5 {
            let data = self.graphql(TALK_QUERY, json!({ "o": owner, "r": repo, "n": number, "after": after }))?;
            let pull = &data["repository"]["pullRequest"];
            let part = github_talk(pull);
            if page == 0 {
                talk = part;
            } else {
                talk.threads.extend(part.threads.into_iter().filter(|t| t.path.is_some()));
            }
            let info = &pull["reviewThreads"]["pageInfo"];
            if info["hasNextPage"] != true {
                break;
            }
            after = info["endCursor"].clone();
        }
        Ok(talk)
    }

    pub fn since(&self, owner: &str, repo: &str, from: &str, to: &str, all: &[PullFile]) -> Result<Since, String> {
        let value = self.call("GET", &format!("/repos/{owner}/{repo}/compare/{from}...{to}?per_page=100"), None);
        let value = match value {
            Ok(v) => v,
            // O commit antigo sumiu depois de um rebase.
            Err(e) if absent(&e) => return Ok(Since { files: Vec::new(), rewritten: true }),
            Err(e) => return Err(e),
        };
        if !matches!(value["status"].as_str(), Some("ahead" | "identical")) {
            return Ok(Since { files: Vec::new(), rewritten: true });
        }
        let mut files: Vec<PullFile> = serde_json::from_value(value["files"].clone()).unwrap_or_default();
        merge_files(&mut files, all);
        Ok(Since { files, rewritten: false })
    }

    /// Um review só, com o veredito e todos os comentários: ou entra tudo, ou nada.
    pub fn send_review(&self, owner: &str, repo: &str, pull: &Pull, verdict: Verdict, body: &str, notes: &[LineNote]) -> Result<Sent, String> {
        self.require_token()?;
        let comments: Vec<Value> = notes.iter().map(|n| json!({ "path": n.path, "line": n.line, "side": if n.old_side { "LEFT" } else { "RIGHT" }, "body": n.body })).collect();
        let event = match verdict {
            Verdict::Comment => "COMMENT",
            Verdict::Approve => "APPROVE",
            Verdict::Changes => "REQUEST_CHANGES",
        };
        let args = json!({ "commit_id": pull.head_sha, "body": body, "event": event, "comments": comments });
        let value = self.call("POST", &format!("/repos/{owner}/{repo}/pulls/{}/reviews", pull.number), Some(&args))?;
        Ok(Sent { url: Some(web(&value["html_url"])).filter(|u| !u.is_empty()), warning: None })
    }

    pub fn reply(&self, thread: &str, body: &str) -> Result<(), String> {
        self.graphql("mutation($t:ID!,$b:String!){addPullRequestReviewThreadReply(input:{pullRequestReviewThreadId:$t,body:$b}){comment{id}}}", json!({ "t": thread, "b": body })).map(|_| ())
    }

    pub fn resolve(&self, thread: &str, done: bool) -> Result<(), String> {
        let query = if done { "mutation($t:ID!){resolveReviewThread(input:{threadId:$t}){thread{id}}}" } else { "mutation($t:ID!){unresolveReviewThread(input:{threadId:$t}){thread{id}}}" };
        self.graphql(query, json!({ "t": thread })).map(|_| ())
    }
}

// GitLab -------------------------------------------------------------------------------------------

/// O commit que estava no topo do MR naquele momento. `versions`: (quando, commit), qualquer ordem.
fn version_at(versions: &[(i64, String)], at: &str) -> String {
    let at = epoch(at);
    versions.iter().filter(|(t, _)| *t <= at).max_by_key(|(t, _)| *t).map(|(_, sha)| sha.clone()).unwrap_or_default()
}

fn versions(value: &Value) -> Vec<(i64, String)> {
    value.as_array().into_iter().flatten().map(|v| (epoch(v["created_at"].as_str().unwrap_or("")), text(&v["head_commit_sha"]))).collect()
}

/// As conversas do MR. O veredito de cada um sai das notas que o próprio GitLab escreve; o estado
/// atual dos revisores confirma os que ainda valem (veja `settle`).
pub(crate) fn gitlab_talk(discussions: &[Value], versions: &[(i64, String)], head_sha: &str, web_url: &str) -> Talk {
    let mut talk = Talk::default();
    for d in discussions {
        let notes: Vec<&Value> = d["notes"].as_array().into_iter().flatten().collect();
        let Some(first) = notes.first() else { continue };
        let author = |n: &Value| n["author"]["username"].as_str().unwrap_or("ghost").to_string();
        let url = |n: &Value| n["id"].as_u64().filter(|_| !web_url.is_empty()).map(|id| format!("{web_url}#note_{id}")).unwrap_or_default();
        if first["system"] == true {
            for n in notes {
                let body = n["body"].as_str().unwrap_or("").trim().to_ascii_lowercase();
                let verdict = if body.starts_with("approved this merge request") {
                    Verdict::Approve
                } else if body.starts_with("requested changes") {
                    Verdict::Changes
                } else {
                    continue;
                };
                let at = text(&n["created_at"]);
                talk.opinions.push(Opinion { author: author(n), verdict, sha: version_at(versions, &at), at, body: String::new(), url: url(n) });
            }
            continue;
        }
        let position = &first["position"];
        let path = position["new_path"].as_str().or_else(|| position["old_path"].as_str()).map(str::to_string);
        let resolvable: Vec<&&Value> = notes.iter().filter(|n| n["resolvable"] == true).collect();
        let at = text(&first["created_at"]);
        talk.opinions.push(Opinion { author: author(first), verdict: Verdict::Comment, sha: version_at(versions, &at), at, body: String::new(), url: url(first) });
        talk.threads.push(Thread {
            id: text(&d["id"]),
            line: position["new_line"].as_u64().or_else(|| position["old_line"].as_u64()).map(|l| l as u32),
            old_side: position["new_line"].is_null() && position["old_line"].is_u64(),
            resolved: (!resolvable.is_empty()).then(|| resolvable.iter().all(|n| n["resolved"] == true)),
            // O GitLab leva a posição para a versão nova enquanto o trecho existe.
            outdated: path.is_some() && position["head_sha"].as_str().is_some_and(|s| s != head_sha),
            path,
            url: url(first),
            notes: notes.iter().map(|n| Note { author: author(n), body: text(&n["body"]), at: text(&n["created_at"]) }).collect(),
        });
    }
    talk.opinions.sort_by_key(|o| epoch(&o.at));
    talk
}

/// Só ficam os vereditos que o GitLab ainda considera: aprovação retirada e pedido atendido saem.
fn settle(opinions: Vec<Opinion>, approved: &[String], reviewers: &[(String, String)]) -> Vec<Opinion> {
    let mut out: Vec<Opinion> = opinions
        .into_iter()
        .filter(|o| match o.verdict {
            Verdict::Comment => true,
            Verdict::Approve => approved.iter().any(|a| same(a, &o.author)),
            Verdict::Changes => reviewers.iter().any(|(u, s)| same(u, &o.author) && s == "requested_changes"),
        })
        .collect();
    // Sem a nota (instância em outro idioma, por exemplo), vale o estado, sem data.
    let missing = |out: &[Opinion], who: &str, v: Verdict| !out.iter().any(|o| o.verdict == v && same(&o.author, who));
    let bare = |author: &str, verdict| Opinion { author: author.into(), verdict, at: String::new(), sha: String::new(), body: String::new(), url: String::new() };
    for a in approved {
        if missing(&out, a, Verdict::Approve) {
            out.push(bare(a, Verdict::Approve));
        }
    }
    for (u, s) in reviewers {
        if s == "requested_changes" && missing(&out, u, Verdict::Changes) {
            out.push(bare(u, Verdict::Changes));
        }
    }
    out
}

struct Merge {
    pull: Pull,
    created_at: String,
    ci: &'static str,
    versions: Vec<(i64, String)>,
    pushed_at: String,
    discussions: Vec<Value>,
    approved: Vec<String>,
    reviewers: Vec<(String, String)>,
}

impl GitLab {
    pub(crate) fn pages(&self, path: &str, max: usize) -> Result<Vec<Value>, String> {
        let mut all = Vec::new();
        for page in 1..=max {
            let value = self.call("GET", &format!("{path}?per_page=100&page={page}"), None)?;
            let items = value.as_array().cloned().unwrap_or_default();
            let done = items.len() < 100;
            all.extend(items);
            if done {
                break;
            }
        }
        Ok(all)
    }

    fn merge(&self, proj: &str, number: u64) -> Result<Merge, String> {
        let base = format!("/projects/{proj}/merge_requests/{number}");
        let value = self.call("GET", &base, None)?;
        let approvals = self.call("GET", &format!("{base}/approvals"), None)?;
        let reviewers = self.call("GET", &format!("{base}/reviewers"), None)?;
        let pushes = self.call("GET", &format!("{base}/versions"), None)?;
        Ok(Merge {
            pull: gitlab::pull(&value),
            created_at: text(&value["created_at"]),
            ci: match value["head_pipeline"]["status"].as_str() {
                Some("success") => "ok",
                Some("failed") => "failed",
                Some("running" | "pending" | "created" | "preparing" | "waiting_for_resource" | "scheduled") => "running",
                _ => "none",
            },
            versions: versions(&pushes),
            pushed_at: pushes.as_array().into_iter().flatten().filter_map(|v| v["created_at"].as_str()).max_by_key(|at| epoch(at)).unwrap_or_default().into(),
            discussions: self.pages(&format!("{base}/discussions"), 5)?,
            approved: approvals["approved_by"].as_array().into_iter().flatten().map(|a| text(&a["user"]["username"])).collect(),
            reviewers: reviewers.as_array().into_iter().flatten().map(|r| (text(&r["user"]["username"]), text(&r["state"]))).collect(),
        })
    }

    pub fn talk(&self, owner: &str, repo: &str, number: u64) -> Result<Talk, String> {
        let m = self.merge(&gitlab::project_id(owner, repo)?, number)?;
        let mut talk = gitlab_talk(&m.discussions, &m.versions, &m.pull.head_sha, &m.pull.url);
        talk.opinions = settle(talk.opinions, &m.approved, &m.reviewers);
        Ok(talk)
    }

    pub fn queue(&self, owner: &str, repo: &str, by_owner: bool, large: u64) -> Result<Vec<Entry>, String> {
        self.queue_from(owner, repo, by_owner, large, &self.open_pulls(owner, repo)?, &[])
    }

    /// A fila a partir da lista de MRs. Os que estão em `known` não são lidos de novo.
    pub fn queue_from(&self, owner: &str, repo: &str, by_owner: bool, large: u64, list: &[Pull], known: &[Entry]) -> Result<Vec<Entry>, String> {
        let me = self.user()?;
        let proj = gitlab::project_id(owner, repo)?;
        let branch = list.first().map(|p| p.base.clone()).unwrap_or_default();
        let codeowners = if by_owner && !list.is_empty() { self.codeowners(&proj, &branch)? } else { None };
        let numbers: Vec<u64> = list.iter().take(GITLAB_QUEUE_MAX).map(|p| p.number).collect();
        let mut out: Vec<Entry> = known.iter().filter(|e| numbers.contains(&e.number)).cloned().collect();
        let numbers: Vec<u64> = numbers.into_iter().filter(|n| !known.iter().any(|e| e.number == *n)).collect();
        // Poucas de cada vez: instâncias próprias costumam ser pequenas.
        for group in numbers.chunks(6) {
            let done: Vec<Result<Entry, String>> = std::thread::scope(|s| {
                let jobs: Vec<_> = group
                    .iter()
                    .map(|n| {
                        let (me, proj, codeowners) = (&me, &proj, codeowners.as_deref());
                        s.spawn(move || self.entry(owner, repo, proj, *n, me, codeowners, large))
                    })
                    .collect();
                jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err("?".into()))).collect()
            });
            for entry in done {
                out.push(entry?);
            }
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn entry(&self, owner: &str, repo: &str, proj: &str, number: u64, me: &str, codeowners: Option<&str>, large: u64) -> Result<Entry, String> {
        let m = self.merge(proj, number)?;
        let files = self.files(owner, repo, number)?;
        let talk = gitlab_talk(&m.discussions, &m.versions, &m.pull.head_sha, &m.pull.url);
        let rounds = talk.opinions.iter().filter(|o| o.verdict == Verdict::Changes).count() as u64;
        let opinions = latest(&settle(talk.opinions, &m.approved, &m.reviewers), &m.pull.author);
        // Chamado de novo, o revisor volta a "unreviewed" e o pedido dele deixa de valer.
        let turn = turn(m.pull.draft, &opinions, &m.pull.head_sha, &[]);
        let turn = if turn == Turn::Waiting && rounds > 0 { Turn::Again } else { turn };
        let (additions, deletions) = files.iter().fold((0, 0), |(a, d), f| (a + f.additions, d + f.deletions));
        let paths = || files.iter().map(|f| f.filename.as_str());
        Ok(Entry {
            number,
            since: since(turn, &m.created_at, &m.pushed_at, &opinions),
            created_at: m.created_at,
            mine: same(&m.pull.author, me),
            additions,
            deletions,
            files: files.len() as u64,
            ci: m.ci,
            requested: m.reviewers.iter().any(|(u, s)| same(u, me) && matches!(s.as_str(), "unreviewed" | "review_started" | "")),
            turn,
            rounds,
            open_threads: talk.threads.iter().filter(|t| t.resolved == Some(false)).count() as u64,
            signals: signals(paths(), additions + deletions, large),
            owner: codeowners.and_then(|c| owns(c, paths(), me)),
            // O nome antigo também: mexer nele é mexer no mesmo arquivo.
            paths: files.iter().flat_map(|f| f.previous_filename.iter().chain([&f.filename]).cloned()).collect(),
            yours: opinions.iter().find(|o| same(&o.author, me)).cloned(),
            opinions,
            title: m.pull.title,
            url: m.pull.url,
            author: m.pull.author,
            head: m.pull.head,
            base: m.pull.base,
            head_sha: m.pull.head_sha,
        })
    }

    fn codeowners(&self, proj: &str, branch: &str) -> Result<Option<String>, String> {
        for path in ["CODEOWNERS", "docs/CODEOWNERS", ".gitlab/CODEOWNERS"] {
            match self.call("GET", &format!("/projects/{proj}/repository/files/{}?ref={}", gitlab::percent_encode(path), gitlab::percent_encode(branch)), None) {
                Ok(v) => return Ok(decode(&v)),
                Err(e) if absent(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    pub fn since(&self, owner: &str, repo: &str, from: &str, to: &str, all: &[PullFile]) -> Result<Since, String> {
        let proj = gitlab::project_id(owner, repo)?;
        // Direto entre os dois commits: funciona mesmo depois de um rebase.
        match self.call("GET", &format!("/projects/{proj}/repository/compare?from={from}&to={to}&straight=true"), None) {
            Ok(v) => {
                let mut files = gitlab::parse_pull_files(&v["diffs"])?;
                merge_files(&mut files, all);
                Ok(Since { files, rewritten: false })
            }
            Err(e) if absent(&e) => Ok(Since { files: Vec::new(), rewritten: true }),
            Err(e) => Err(e),
        }
    }

    /// O GitLab não tem um review numa chamada só: os comentários entram como rascunho, que só a
    /// pessoa vê, e são publicados juntos. Se um falhar, os rascunhos criados aqui são apagados.
    pub fn send_review(&self, owner: &str, repo: &str, pull: &Pull, verdict: Verdict, body: &str, notes: &[LineNote], files: &[PullFile]) -> Result<Sent, String> {
        self.require_token()?;
        let proj = gitlab::project_id(owner, repo)?;
        let base = format!("/projects/{proj}/merge_requests/{}", pull.number);
        let refs = self.call("GET", &base, None)?["diff_refs"].clone();
        if refs["head_sha"].as_str() != Some(pull.head_sha.as_str()) {
            return Err(moved());
        }
        // Rascunhos que a pessoa já tinha no site não podem ser publicados por tabela.
        let theirs = self.call("GET", &format!("{base}/draft_notes?per_page=100"), None)?.as_array().is_some_and(|a| !a.is_empty());
        let mut made: Vec<u64> = Vec::new();
        let undo = |made: &[u64]| made.iter().for_each(|id| drop(self.call("DELETE", &format!("{base}/draft_notes/{id}"), None)));
        let mut drafts: Vec<Value> = Vec::new();
        for n in notes {
            let (old_path, (old, new)) = place(files, n).ok_or_else(|| outside(n))?;
            let mut position = json!({ "position_type": "text", "base_sha": refs["base_sha"], "start_sha": refs["start_sha"], "head_sha": refs["head_sha"], "new_path": n.path, "old_path": old_path });
            // Linha sem mudança leva os dois números; somada ou removida, só o dela.
            if let Some(l) = old {
                position["old_line"] = json!(l);
            }
            if let Some(l) = new {
                position["new_line"] = json!(l);
            }
            drafts.push(json!({ "note": n.body, "position": position }));
        }
        if !body.is_empty() {
            drafts.push(json!({ "note": body }));
        }
        for (i, draft) in drafts.iter().enumerate() {
            match self.call("POST", &format!("{base}/draft_notes"), Some(draft)) {
                Ok(v) => made.extend(v["id"].as_u64()),
                Err(e) => {
                    undo(&made);
                    let place = notes.get(i).map(|n| format!("{}:{}", n.path, n.line)).unwrap_or_default();
                    return Err(tr!("O GitLab recusou um comentário e nada foi publicado. {place} {e}", "GitLab refused a comment and nothing was published. {place} {e}"));
                }
            }
        }
        let state = match verdict {
            Verdict::Changes => json!({ "reviewer_state": "requested_changes" }),
            Verdict::Comment => json!({ "reviewer_state": "reviewed" }),
            Verdict::Approve => json!({}),
        };
        let mut warning = None;
        if theirs {
            for (i, id) in made.iter().enumerate() {
                if let Err(e) = self.call("PUT", &format!("{base}/draft_notes/{id}/publish"), None) {
                    undo(&made[i..]);
                    return Err(if i == 0 { e } else { tr!("Só {i} de {} comentários foram publicados. {e}", "Only {i} of {} comments were published. {e}", made.len()) });
                }
            }
            // Publicar tudo junto levaria os rascunhos do site, e o veredito só vai nesse pedido.
            if verdict == Verdict::Changes {
                warning = Some(ts!("Os comentários foram publicados. O estado \"mudanças pedidas\" não, porque você tem outros rascunhos neste MR: publique-os pelo site do GitLab.", "The comments were published. The \"changes requested\" state was not, because you have other drafts in this MR: publish them on the GitLab website.").to_string());
            }
        } else if !made.is_empty() || verdict == Verdict::Changes {
            if let Err(e) = self.call("POST", &format!("{base}/draft_notes/bulk_publish"), Some(&state)) {
                undo(&made);
                return Err(e);
            }
            if verdict == Verdict::Changes {
                let me = self.user()?;
                let done = self.reviewers(owner, repo, pull.number).is_ok_and(|r| r.iter().any(|(u, s)| same(u, &me) && s == "requested_changes"));
                if !done {
                    warning = Some(ts!("Os comentários foram publicados, mas este GitLab não registrou o pedido de mudanças (depende da versão, do plano e de você ser revisor do MR).", "The comments were published, but this GitLab did not register the change request (it depends on the version, the plan, and on you being a reviewer of the MR).").to_string());
                }
            }
        }
        if verdict == Verdict::Approve {
            if let Err(e) = self.call("POST", &format!("{base}/approve"), Some(&json!({ "sha": pull.head_sha }))) {
                if made.is_empty() {
                    return Err(e);
                }
                warning = Some(tr!("Os comentários foram publicados, mas a aprovação não: {e}", "The comments were published, but the approval was not: {e}"));
            }
        }
        Ok(Sent { url: Some(pull.url.clone()).filter(|u| !u.is_empty()), warning })
    }

    pub fn reply(&self, owner: &str, repo: &str, number: u64, thread: &str, body: &str) -> Result<(), String> {
        let proj = gitlab::project_id(owner, repo)?;
        self.call("POST", &format!("/projects/{proj}/merge_requests/{number}/discussions/{thread}/notes"), Some(&json!({ "body": body }))).map(|_| ())
    }

    pub fn resolve(&self, owner: &str, repo: &str, number: u64, thread: &str, done: bool) -> Result<(), String> {
        let proj = gitlab::project_id(owner, repo)?;
        self.call("PUT", &format!("/projects/{proj}/merge_requests/{number}/discussions/{thread}"), Some(&json!({ "resolved": done }))).map(|_| ())
    }
}

pub fn moved() -> String {
    ts!("O autor enviou commits novos enquanto você revisava. Nada foi publicado: atualize, veja o que mudou e envie de novo.", "The author pushed new commits while you were reviewing. Nothing was published: refresh, see what changed, and send again.").into()
}

pub fn outside(n: &LineNote) -> String {
    tr!("O comentário em {}:{} está fora do diff. Nada foi publicado: apague-o ou passe o texto para o comentário geral.", "The comment on {}:{} is outside the diff. Nothing was published: delete it or move the text to the general comment.", n.path, n.line)
}

/// Confere tudo antes de falar com o serviço: linha que existe no diff e texto que cabe.
pub fn check_notes(files: &[PullFile], notes: &[LineNote]) -> Result<(), String> {
    for n in notes {
        crate::review::check_comment(&n.body)?;
        place(files, n).ok_or_else(|| outside(n))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "forge_review_tests.rs"]
mod tests;
