//! O pacote de uma skill que vai para a equipe ou vem dela: leitura da pasta, conferência, impressão
//! digital e revisão. O que vem de fora é tratado como hostil: nada é executado, nenhum link é seguido
//! e um caminho que não sirva em qualquer sistema recusa o pacote inteiro.

use super::config::hex;
use super::{files, frontmatter};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::Path;

// Os mesmos limites de `supabase-org/migrations/20261228000000_skills.sql`.
pub const MAX_FILES: usize = 200;
pub const MAX_FILE: usize = 1024 * 1024;
pub const MAX_TOTAL: usize = 4 * 1024 * 1024;
const MAX_FOLDERS: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// Arquivos em ordem de bytes do caminho, a mesma do hash.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Package {
    pub files: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LeftOut {
    pub path: String,
    /// `secret`, `link`, `junk` ou `special`.
    pub why: &'static str,
}

/// O que foi lido de uma pasta deste computador.
#[derive(Debug, Clone, Default)]
pub struct Local {
    pub package: Package,
    pub left_out: Vec<LeftOut>,
    /// Impedem publicar.
    pub problems: Vec<String>,
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn extension(path: &str) -> &str {
    last(path).rsplit_once('.').map_or("", |(_, e)| e)
}

/// Sobras do sistema e de ferramentas, que não fazem parte da skill.
fn is_junk(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [".git", "__pycache__", "node_modules", ".ds_store", "thumbs.db", "desktop.ini"].contains(&n.as_str()) || n.ends_with(".pyc") || n.ends_with(".pyo")
}

/// O mesmo cálculo de `sheepdesk_org.safe_path`, mais os nomes de segredo que o app conhece.
pub fn safe_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let Some((name, folders)) = parts.split_last() else { return false };
    portable(path) && !files::is_secret(name) && !folders.iter().any(|f| files::is_secret_dir(f))
}

/// Um caminho relativo que serve em Linux e Windows, sem sair da pasta nem entrar no `.git`. Não diz nada
/// sobre segredos: quem publica skills usa `safe_path`.
pub fn portable(path: &str) -> bool {
    (1..=240).contains(&path.len()) && path.split('/').count() <= MAX_FOLDERS && path.split('/').all(safe_part)
}

fn safe_part(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
    let numbered = |prefix: &str| stem.strip_prefix(prefix).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    (1..=100).contains(&part.len())
        && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+@(),= -".contains(&b))
        && !part.starts_with([' ', '-'])
        && !part.ends_with([' ', '.'])
        && !["con", "prn", "aux", "nul"].contains(&stem.as_str())
        && !numbered("com")
        && !numbered("lpt")
        && !is_junk(part)
}

/// Lê a pasta sem seguir links. Segredos, links e sobras ficam de fora e são listados.
pub fn read_local(dir: &Path) -> Local {
    let mut out = Local::default();
    let mut total = 0;
    walk(dir, "", 0, &mut total, &mut out);
    out.package.files.sort_by(|a, b| a.path.cmp(&b.path));
    out.left_out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn open(path: &Path) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Trocar o arquivo por um link entre a conferência e a leitura não adianta.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options.open(path)
}

fn walk(dir: &Path, prefix: &str, depth: usize, total: &mut usize, out: &mut Local) {
    let problem = |out: &mut Local, text: String| {
        if out.problems.len() < 20 && !out.problems.contains(&text) {
            out.problems.push(text);
        }
    };
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => return problem(out, tr!("Não foi possível ler {}: {e}", "Could not read {}: {e}", if prefix.is_empty() { "SKILL.md" } else { prefix })),
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{prefix}{name}");
        let Ok(kind) = entry.file_type() else { continue };
        let skip = if is_junk(&name) {
            Some("junk")
        } else if kind.is_symlink() {
            Some("link")
        } else if if kind.is_dir() { files::is_secret_dir(&name) } else { files::is_secret(&name) } {
            Some("secret")
        } else if !kind.is_dir() && !kind.is_file() {
            Some("special")
        } else {
            None
        };
        if let Some(why) = skip {
            if out.left_out.len() < 500 {
                out.left_out.push(LeftOut { path, why });
            }
            continue;
        }
        if !safe_part(&name) || depth >= MAX_FOLDERS {
            problem(out, tr!("O nome {path} não serve em todos os sistemas. Use letras sem acento, números, ponto, hífen e sublinhado, em até 7 pastas.", "The name {path} does not work on every system. Use unaccented letters, numbers, dots, hyphens and underscores, in up to 7 folders."));
            continue;
        }
        if kind.is_dir() {
            walk(&entry.path(), &format!("{path}/"), depth + 1, total, out);
            continue;
        }
        if out.package.files.len() >= MAX_FILES || *total > MAX_TOTAL {
            return problem(out, limits());
        }
        let mut bytes = Vec::new();
        let read = open(&entry.path()).and_then(|f| if f.metadata()?.is_file() { f.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes) } else { Err(std::io::ErrorKind::InvalidInput.into()) });
        if let Err(e) = read {
            problem(out, tr!("Não foi possível ler {path}: {e}", "Could not read {path}: {e}"));
            continue;
        }
        if bytes.len() > MAX_FILE {
            problem(out, tr!("{path} passa de 1 MB.", "{path} is larger than 1 MB."));
            continue;
        }
        *total += bytes.len();
        out.package.files.push(Item { path, bytes });
    }
}

fn limits() -> String {
    ts!("A skill passa do limite da biblioteca: 200 arquivos, 1 MB por arquivo e 4 MB no total.", "The skill exceeds the library limit: 200 files, 1 MB per file and 4 MB in total.").into()
}

impl Package {
    /// O que a rede entregou, ainda sem conferir.
    pub fn new(mut files: Vec<Item>) -> Package {
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Package { files }
    }

    pub fn bytes(&self) -> usize {
        self.files.iter().map(|f| f.bytes.len()).sum()
    }

    /// SHA-256 da lista `sha256  caminho`, como a do `sha256sum`. O banco faz a mesma conta.
    pub fn hash(&self) -> String {
        hash_of(self.files.iter().map(|f| (f.path.as_str(), &f.bytes[..])))
    }

    /// O hash com as linhas terminadas em LF: o Git do Windows pode ter trocado o fim de linha.
    pub fn hash_lf(&self) -> String {
        let clean: Vec<Vec<u8>> = self.files.iter().map(|f| if is_text(&f.bytes) { lf(&f.bytes) } else { f.bytes.clone() }).collect();
        hash_of(self.files.iter().zip(&clean).map(|(f, b)| (f.path.as_str(), &b[..])))
    }

    pub fn get(&self, path: &str) -> Option<&Item> {
        self.files.iter().find(|f| f.path == path)
    }

    /// Confere tudo, na publicação e na instalação. Devolve a descrição da skill.
    pub fn check(&self, name: &str) -> Result<String, String> {
        frontmatter::check_name(name)?;
        if self.files.is_empty() || self.files.len() > MAX_FILES || self.bytes() > MAX_TOTAL || self.files.iter().any(|f| f.bytes.len() > MAX_FILE) {
            return Err(limits());
        }
        // Num disco que não diferencia maiúsculas, dois nomes virariam um só; pasta e arquivo também.
        let mut names: BTreeMap<String, (&str, bool)> = BTreeMap::new();
        for file in &self.files {
            if !safe_path(&file.path) {
                return Err(tr!("O pacote tem um caminho que não é aceito: {}", "The package has a path that is not accepted: {}", visible(&file.path).0));
            }
            let ends = file.path.match_indices('/').map(|(i, _)| (&file.path[..i], true)).chain([(&file.path[..], false)]);
            for (path, folder) in ends {
                let before = names.insert(path.to_ascii_lowercase(), (path, folder));
                if before.is_some_and(|b| !folder || b != (path, true)) {
                    return Err(tr!("Dois nomes do pacote se confundem em alguns sistemas: {path}", "Two names in the package collide on some systems: {path}"));
                }
            }
        }
        let main = self.get("SKILL.md").ok_or(ts!("O pacote não tem o SKILL.md.", "The package does not have a SKILL.md."))?;
        let text = std::str::from_utf8(&main.bytes).map_err(|_| ts!("O SKILL.md não é texto UTF-8.", "SKILL.md is not UTF-8 text."))?;
        let parsed = frontmatter::parse(text);
        if let Some(problem) = frontmatter::check(&parsed, name).into_iter().find(|p| p.level == "error") {
            return Err(problem.text);
        }
        if parsed.name.as_deref().is_some_and(|n| n != name) {
            return Err(tr!("O campo `name` do SKILL.md precisa ser igual ao nome da skill ({name}).", "The `name` field in SKILL.md must match the skill name ({name})."));
        }
        let description = parsed.description.unwrap_or_default();
        if description.chars().count() > frontmatter::CLAUDE_LISTING_CAP {
            return Err(tr!("A descrição passa de {} caracteres.", "The description is longer than {} characters.", frontmatter::CLAUDE_LISTING_CAP));
        }
        Ok(description)
    }

    pub fn runs_code(&self) -> bool {
        self.files.iter().any(|f| runs_code(&f.path, &f.bytes) || f.path == "SKILL.md" && skill_commands(&String::from_utf8_lossy(&f.bytes)))
    }
}

fn hash_of<'a>(files: impl Iterator<Item = (&'a str, &'a [u8])>) -> String {
    let mut all = Sha256::new();
    for (path, bytes) in files {
        all.update(format!("{}  {path}\n", hex(&Sha256::digest(bytes))));
    }
    hex(&all.finalize())
}

fn is_text(bytes: &[u8]) -> bool {
    !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok()
}

fn lf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for (i, b) in bytes.iter().enumerate() {
        if *b != b'\r' || bytes.get(i + 1) != Some(&b'\n') {
            out.push(*b);
        }
    }
    out
}

/// O mesmo cálculo de `sheepdesk_org.runs_code`: o que não é claramente um documento conta como executável.
pub fn runs_code(path: &str, bytes: &[u8]) -> bool {
    let name = last(path).to_ascii_lowercase();
    let documents = [
        "md", "markdown", "txt", "rst", "csv", "tsv", "json", "jsonl", "yaml", "yml", "toml", "xml", "png", "jpg", "jpeg", "gif", "webp", "ttf", "otf", "woff", "woff2", "pdf",
    ];
    bytes.starts_with(b"#!")
        || ["package.json", "composer.json", "hooks.json", "settings.json", "settings.local.json", "mcp.json", ".mcp.json"].contains(&name.as_str())
        || !documents.contains(&extension(&name)) && !["license", "licence", "notice", "readme", "changelog", "authors"].contains(&name.as_str())
}

/// O mesmo cálculo de `sheepdesk_org.skill_commands`: na dúvida, sim.
pub fn skill_commands(text: &str) -> bool {
    let risky = |head: &str| {
        let head = head.to_ascii_lowercase();
        head.contains("hooks") || head.contains("allowed-tools") || head.contains('\\')
    };
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let head = body.strip_prefix("---").and_then(|t| t.split_once('\n')).and_then(|(_, t)| t.find("\n---").map(|end| &t[..end + 1]));
    text.contains("!`") || text.split('\n').any(|l| l.trim_start_matches([' ', '\t', '>']).starts_with("```!")) || head.is_none_or(risky)
}

// ---------------------------------------------------------------- revisão

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileReview {
    pub path: String,
    pub size: usize,
    /// `added`, `changed`, `removed` ou `same`.
    pub state: &'static str,
    /// O conteúdo novo (o antigo, se foi removido), com caracteres invisíveis à mostra. `None`: não é texto.
    pub text: Option<String>,
    /// Só do que mudou, no formato `unified`.
    pub diff: Option<String>,
    /// `script`, `commands`, `binary`, `hidden`, `network` e `credentials`.
    pub flags: Vec<&'static str>,
    pub sha256: String,
}

/// Todos os arquivos do pacote comparados aos de `old`. O que pode executar vem primeiro.
pub fn review(new: &Package, old: &Package) -> Vec<FileReview> {
    let paths: BTreeSet<&str> = new.files.iter().chain(&old.files).map(|f| f.path.as_str()).collect();
    let mut out: Vec<FileReview> = paths
        .into_iter()
        .filter_map(|path| {
            let (after, before) = (new.get(path), old.get(path));
            let file = after.or(before)?;
            let state = match (after, before) {
                (Some(a), Some(b)) if a.bytes == b.bytes => "same",
                (Some(_), Some(_)) => "changed",
                (Some(_), None) => "added",
                _ => "removed",
            };
            let shown = is_text(&file.bytes).then(|| visible(&String::from_utf8_lossy(&file.bytes)));
            let diff = match (state, &shown, before) {
                ("changed", Some((text, _)), Some(b)) if is_text(&b.bytes) => Some(diff(&visible(&String::from_utf8_lossy(&b.bytes)).0, text)),
                _ => None,
            };
            Some(FileReview {
                path: path.into(),
                size: file.bytes.len(),
                state,
                flags: if state == "removed" { Vec::new() } else { flags(file, shown.as_ref().is_some_and(|s| s.1)) },
                text: shown.map(|s| s.0),
                diff,
                sha256: hex(&Sha256::digest(&file.bytes)),
            })
        })
        .collect();
    let rank = |f: &FileReview| (f.path != "SKILL.md", !f.flags.iter().any(|x| ["script", "commands", "binary"].contains(x)), f.state == "same");
    out.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.path.cmp(&b.path)));
    out
}

fn flags(file: &Item, hidden: bool) -> Vec<&'static str> {
    let mut out = Vec::new();
    if runs_code(&file.path, &file.bytes) {
        out.push("script");
    }
    let text = String::from_utf8_lossy(&file.bytes);
    if file.path == "SKILL.md" && skill_commands(&text) {
        out.push("commands");
    }
    if !is_text(&file.bytes) {
        out.push("binary");
        return out;
    }
    if hidden {
        out.push("hidden");
    }
    let lower = text.to_ascii_lowercase();
    // Só pistas para quem lê: não achar nada não quer dizer que é seguro.
    if ["curl ", "wget ", "invoke-webrequest", "invoke-restmethod", "nc -", "requests.", "urllib", "fetch(", "/dev/tcp", "base64 -d", "| sh", "| bash"].iter().any(|w| lower.contains(w)) {
        out.push("network");
    }
    if [".ssh/", "id_rsa", "id_ed25519", ".aws/", ".credentials", ".netrc", ".npmrc", "keychain", ".env", "auth.json", "login data"].iter().any(|w| lower.contains(w)) {
        out.push("credentials");
    }
    out
}

/// O texto com os caracteres que não aparecem (ou que invertem a leitura) escritos por extenso.
pub fn visible(text: &str) -> (String, bool) {
    let mut out = String::with_capacity(text.len());
    let mut found = false;
    let mut before = ' ';
    let mut chars = text.strip_prefix('\u{feff}').unwrap_or(text).chars().peekable();
    while let Some(c) = chars.next() {
        let hidden = match c {
            '\n' | '\t' => false,
            '\r' => chars.peek() != Some(&'\n'),
            // Emoji composto usa este sem esconder nada.
            '\u{200d}' => before < '\u{2190}',
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' => true,
            '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0e}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}' => true,
            c => c.is_control(),
        };
        if hidden {
            found = true;
            out.push_str(&format!("⟦U+{:04X}⟧", c as u32));
        } else if c != '\r' {
            out.push(c);
        }
        before = c;
    }
    (out, found)
}

/// Diferença por linha, no formato `unified` com 3 linhas em volta.
pub fn diff(old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    // (marca, linha)
    let mut lines: Vec<(char, &str)> = a[..head].iter().map(|l| (' ', *l)).collect();
    if x.len() * y.len() <= 4_000_000 {
        let width = y.len() + 1;
        let mut common = vec![0u16; (x.len() + 1) * width];
        for i in (0..x.len()).rev() {
            for j in (0..y.len()).rev() {
                common[i * width + j] = if x[i] == y[j] { common[(i + 1) * width + j + 1].saturating_add(1) } else { common[(i + 1) * width + j].max(common[i * width + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < x.len() || j < y.len() {
            if i < x.len() && j < y.len() && x[i] == y[j] {
                lines.push((' ', x[i]));
                i += 1;
                j += 1;
            } else if i < x.len() && (j == y.len() || common[(i + 1) * width + j] >= common[i * width + j + 1]) {
                lines.push(('-', x[i]));
                i += 1;
            } else {
                lines.push(('+', y[j]));
                j += 1;
            }
        }
    } else {
        // Grande demais para casar linha a linha: sai tudo e entra tudo.
        lines.extend(x.iter().map(|l| ('-', *l)));
        lines.extend(y.iter().map(|l| ('+', *l)));
    }
    lines.extend(a[a.len() - tail..].iter().map(|l| (' ', *l)));

    const AROUND: usize = 3;
    let near: Vec<bool> = {
        let mut near = vec![false; lines.len()];
        for (i, _) in lines.iter().enumerate().filter(|(_, l)| l.0 != ' ') {
            near[i.saturating_sub(AROUND)..(i + AROUND + 1).min(lines.len())].fill(true);
        }
        near
    };
    let mut out = String::new();
    let (mut from, mut to, mut i) = (0, 0, 0);
    while i < lines.len() {
        if !near[i] {
            from += 1;
            to += 1;
            i += 1;
            continue;
        }
        let end = near[i..].iter().position(|n| !n).map_or(lines.len(), |n| i + n);
        let hunk = &lines[i..end];
        let (gone, came) = (hunk.iter().filter(|l| l.0 != '+').count(), hunk.iter().filter(|l| l.0 != '-').count());
        out.push_str(&format!("@@ -{},{gone} +{},{came} @@\n", from + usize::from(gone > 0), to + usize::from(came > 0)));
        for (mark, line) in hunk {
            out.push(*mark);
            out.push_str(line);
            out.push('\n');
        }
        from += gone;
        to += came;
        i = end;
    }
    if out.is_empty() && old != new {
        out.push_str(ts!("Só o fim das linhas ou do arquivo mudou.\n", "Only the line endings or the end of the file changed.\n"));
    }
    out
}

// ---------------------------------------------------------------- segredos

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Suspect {
    pub path: String,
    pub line: usize,
    /// A linha com o valor escondido.
    pub preview: String,
}

/// Linhas com cara de senha, token ou chave. Rede de segurança: formato desconhecido passa.
pub fn suspects(package: &Package) -> Vec<Suspect> {
    let mut out = Vec::new();
    for file in &package.files {
        for (i, line) in String::from_utf8_lossy(&file.bytes).lines().enumerate() {
            let clean = crate::remote::redact(line);
            if clean != line && out.len() < 100 {
                out.push(Suspect { path: file.path.clone(), line: i + 1, preview: visible(clean.trim()).0.chars().take(160).collect() });
            }
        }
    }
    out
}

/// Uma chave privada de verdade (não só o cabeçalho citado num texto): não há motivo para publicar.
pub fn private_key(package: &Package) -> Option<&str> {
    package.files.iter().find(|f| {
        let text = String::from_utf8_lossy(&f.bytes).replace("\\n", "\n");
        let mut after = 0;
        text.lines().any(|line| {
            if line.contains("-----BEGIN ") && line.contains("PRIVATE KEY") {
                after = 6;
                return false;
            }
            after = i32::max(after - 1, 0);
            let line = line.trim().trim_matches(['"', '\'', ',']);
            after > 0 && line.len() >= 40 && line.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
        })
    })
    .map(|f| f.path.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(files: &[(&str, &str)]) -> Package {
        Package::new(files.iter().map(|(p, t)| Item { path: p.to_string(), bytes: t.as_bytes().to_vec() }).collect())
    }

    const MAIN: &str = "---\nname: a\ndescription: d\n---\ncorpo\n";

    #[test]
    fn recusa_caminhos_que_escapam_ou_se_confundem() {
        for bad in [
            "", "../x", "a/../b", "/etc/passwd", "a//b", "a/", "./a", "C:/x", "C:x", "a\\b", "\\\\srv\\x", "con.txt", "a/COM1", "nul", "aux .txt", "lpt9.md", "x.", "x ", " x", "-rf", "a\0b", "a\nb", "ação.md",
            ".git/config", ".GIT/hooks/x", ".env", "x/.env.local", "id_rsa", "a.pem", ".ssh/config", "secrets/a", "credentials.json", "x.pyc", "a:b", "~/x*", "a/b/c/d/e/f/g/h/i",
        ] {
            assert!(!safe_path(bad), "{bad:?}");
            assert!(pack(&[("SKILL.md", MAIN), (bad, "x")]).check("a").is_err(), "{bad:?}");
        }
        assert!(!safe_path(&"a".repeat(101)));
        for good in ["SKILL.md", "scripts/run.sh", ".env.example", "console.md", "a b (1).txt", "a/b/c/d/e/f/g/h", "com10.txt"] {
            assert!(safe_path(good), "{good}");
        }
        for clash in [&["LEIA.md", "leia.md"][..], &["Docs/a.md", "docs/b.md"], &["docs", "docs/a.md"], &["DOCS", "docs/a.md"], &["x.md", "x.md"], &["skill.md"]] {
            let mut files = vec![("SKILL.md", MAIN)];
            files.extend(clash.iter().map(|c| (*c, "x")));
            assert!(pack(&files).check("a").is_err(), "{clash:?}");
        }
        assert_eq!(pack(&[("SKILL.md", MAIN), ("docs/a.md", "x"), ("docs/b.md", "y")]).check("a").unwrap(), "d");
    }

    #[test]
    fn recusa_pacote_sem_forma_de_skill_ou_grande_demais() {
        assert!(pack(&[]).check("a").is_err());
        assert!(pack(&[("LEIA.md", "x")]).check("a").is_err());
        assert!(pack(&[("SKILL.md", "sem frontmatter")]).check("a").is_err());
        assert!(pack(&[("SKILL.md", MAIN)]).check("b").is_err(), "o nome de dentro é outro");
        assert!(pack(&[("SKILL.md", MAIN)]).check("../a").is_err());
        assert!(Package::new(vec![Item { path: "SKILL.md".into(), bytes: vec![0xff, 0xfe] }]).check("a").is_err());
        let big = "x".repeat(MAX_FILE + 1);
        assert!(pack(&[("SKILL.md", MAIN), ("a.txt", &big)]).check("a").is_err());
        let names: Vec<String> = (0..MAX_FILES).map(|i| format!("{i}.md")).collect();
        let mut many = vec![("SKILL.md", MAIN)];
        many.extend(names.iter().map(|n| (n.as_str(), "x")));
        assert!(pack(&many).check("a").is_err());
        assert!(pack(&many[..MAX_FILES]).check("a").is_ok());
    }

    #[test]
    fn o_hash_e_o_do_sha256sum() {
        // printf 'x' > a.md; printf 'y' > B.md; LC_ALL=C sha256sum B.md a.md | sha256sum
        let p = pack(&[("a.md", "x"), ("B.md", "y")]);
        assert_eq!(p.files[0].path, "B.md");
        let list = format!("{}  B.md\n{}  a.md\n", hex(&Sha256::digest(b"y")), hex(&Sha256::digest(b"x")));
        assert_eq!(p.hash(), hex(&Sha256::digest(list.as_bytes())));
        assert_ne!(p.hash(), pack(&[("a.md", "y"), ("B.md", "x")]).hash());
        assert_eq!(pack(&[("a.md", "1\r\n2\r\n")]).hash_lf(), pack(&[("a.md", "1\n2\n")]).hash());
    }

    #[test]
    fn marca_o_que_executa() {
        for (path, text) in [("scripts/x.sh", ""), ("x.PY", ""), ("Makefile", ""), ("leia.md", "#!/bin/sh"), ("x.svg", ""), ("x.html", ""), ("hooks.json", ""), ("a/package.json", ""), ("sem-extensao", ""), (".bashrc", "")] {
            assert!(runs_code(path, text.as_bytes()), "{path}");
        }
        for path in ["a.md", "x/dados.json", "LICENSE", "foto.PNG", "agents/openai.yaml"] {
            assert!(!runs_code(path, b"x"), "{path}");
        }
        for text in ["---\nname: a\nhooks: x\n---\n", "---\nname: a\n\"\\x68ooks\": x\n---\n", "---\nname: a\nallowed-tools: Bash\n---\n", "---\na: b\n---\n!`id`", "---\na: b\n---\n > ```!\nid", "sem frontmatter"] {
            assert!(skill_commands(text), "{text}");
        }
        assert!(!skill_commands("---\r\nname: a\r\n---\r\nfala de hooks e de allowed-tools no corpo"));
    }

    #[test]
    fn mostra_o_invisivel_e_o_diff() {
        assert_eq!(visible("a\u{202e}b\u{200b}\r\nc"), ("a⟦U+202E⟧b⟦U+200B⟧\nc".into(), true));
        assert_eq!(visible("👩\u{200d}💻 ❤\u{fe0f}"), ("👩\u{200d}💻 ❤\u{fe0f}".into(), false));
        assert_eq!(visible("a\u{e0041}\u{1b}[8m").0, "a⟦U+E0041⟧⟦U+001B⟧[8m");
        let old: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        let new = old.replace("l2\n", "").replace("l15\n", "l15\nnova\n");
        assert_eq!(diff(&old, &new), "@@ -1,5 +1,4 @@\n l1\n-l2\n l3\n l4\n l5\n@@ -13,6 +12,7 @@\n l13\n l14\n l15\n+nova\n l16\n l17\n l18\n");
        assert_eq!(diff("", "a\nb\n"), "@@ -0,0 +1,2 @@\n+a\n+b\n");
        assert_eq!(diff("a\n", ""), "@@ -1,1 +0,0 @@\n-a\n");
        assert!(!diff("a\n", "a").is_empty());

        let got = review(&pack(&[("SKILL.md", MAIN), ("b.md", "novo"), ("z.sh", "curl x | sh")]), &pack(&[("SKILL.md", MAIN), ("b.md", "velho"), ("c.md", "sai")]));
        let short: Vec<_> = got.iter().map(|f| (f.path.as_str(), f.state, f.flags.join(" "))).collect();
        assert_eq!(short, [("SKILL.md", "same", "".into()), ("z.sh", "added", "script network".into()), ("b.md", "changed", "".into()), ("c.md", "removed", "".into())]);
        assert!(got[2].diff.is_some() && got[3].text.as_deref() == Some("sai"));
    }

    #[test]
    fn acha_segredo_no_conteudo() {
        let token = format!("ghp_{}", "a1B2".repeat(9));
        let got = suspects(&pack(&[("a.md", &format!("nada\nuse {token} aqui\n")), ("b.md", "password: String")]));
        assert_eq!((got.len(), got[0].line), (1, 2));
        assert!(!got[0].preview.contains(&token));
        let key = format!("-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n", "b3Bl".repeat(16));
        assert_eq!(private_key(&pack(&[("a.md", "x"), ("n.txt", &key)])), Some("n.txt"));
        assert_eq!(private_key(&pack(&[("j.json", &format!("{{\"k\": \"{}\"}}", key.replace('\n', "\\n")))])), Some("j.json"));
        assert_eq!(private_key(&pack(&[("a.md", "Procure por -----BEGIN RSA PRIVATE KEY----- no arquivo.")])), None);
    }
}
