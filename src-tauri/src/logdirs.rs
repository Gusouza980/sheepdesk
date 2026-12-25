//! Pastas de log (fonte `dir`): lista os arquivos de log de uma pasta liberada e escolhe qual ler.
//!
//! Mesmas regras do resto da camada SSH: operação fixa (`realpath` + `find ... -exec stat`), argv
//! escapado, tempo limite e teto de bytes; a saída é dado não confiável. O padrão de nome opcional
//! (`laravel-*.log`) nunca vai ao servidor: o filtro é feito aqui, no computador.

use crate::ssh::{self, Captured, Limits, Ssh, Target};
use serde::Serialize;
use std::time::Duration;

/// No máximo tantos arquivos na lista (os mais recentes).
pub const MAX_FILES: usize = 500;
/// Profundidade da busca: arquivos da pasta e de uma subpasta.
pub const MAX_DEPTH: usize = 2;
const LIST: Limits = Limits { timeout: Duration::from_secs(20), max_bytes: 1024 * 1024 };
const SMALL: Limits = Limits { timeout: Duration::from_secs(20), max_bytes: 64 * 1024 };

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LogFile {
    /// Caminho relativo à pasta (`laravel-2026-12-18.log` ou `worker/saida.log`).
    pub name: String,
    pub size: u64,
    /// Data de modificação (segundos desde 1970).
    pub modified: i64,
    /// `.gz`: listado, mas não é lido (o app não descompacta nada).
    pub compressed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DirListing {
    /// A pasta como cadastrada.
    pub dir: String,
    /// Do mais recente para o mais antigo, no máximo `MAX_FILES`.
    pub files: Vec<LogFile>,
    /// Arquivos que casaram com o filtro (antes do teto).
    pub total: usize,
    /// Arquivos ignorados (ocultos, segredo, nome estranho ou fora do padrão).
    pub ignored: usize,
    /// A lista passou do teto (de bytes ou de quantidade) e foi cortada.
    pub truncated: bool,
    pub note: Option<String>,
}

// ---------------------------------------------------------------------------------------
// Padrão de nome (glob simples), conferido e aplicado só no computador.

/// `*` e `?`, letras, números, `.`, `_` e `-`; sem `/`. Vazio = padrão de log comum.
pub fn valid_pattern(pattern: &str) -> Result<String, String> {
    let p = pattern.trim();
    if p.is_empty() {
        return Ok(String::new());
    }
    if p.chars().count() > 100 || !p.chars().all(|c| c.is_ascii_alphanumeric() || "._-*?".contains(c)) {
        return Err(tr!(
            "Padrão de nome inválido: \"{}\". Use só letras, números, \".\", \"_\", \"-\" e os curingas * e ? (ex.: laravel-*.log).", "Invalid name pattern: \"{}\". Use only letters, numbers, \".\", \"_\", \"-\" and the wildcards * and ? (e.g. laravel-*.log).",
            ssh::cut(p, 60)
        ));
    }
    if p.contains("..") || p.starts_with('.') {
        return Err(ts!("O padrão de nome não pode começar com \".\" nem ter \"..\" (arquivos ocultos nunca são listados).", "The name pattern cannot start with \".\" or contain \"..\" (hidden files are never listed).").into());
    }
    if p.chars().all(|c| c == '*' || c == '?') {
        return Err(ts!("O padrão precisa de um pedaço do nome (ex.: *.log), não só curingas.", "The pattern needs part of the name (e.g. *.log), not just wildcards.").into());
    }
    Ok(p.to_string())
}

/// Casa `name` com um glob de `*` e `?` (sem recursão exponencial).
pub fn glob_match(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && (p[i] == '?' || p[i] == n[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// Sem padrão: `*.log`, `*.log.N`, `*.txt`, `*.out` e, só para listar, `*.gz` de log.
pub(crate) fn default_kind(name: &str) -> Option<bool> {
    let lower = name.to_lowercase();
    if let Some(inner) = lower.strip_suffix(".gz") {
        return default_kind(inner).map(|_| true);
    }
    if lower.ends_with(".log") || lower.ends_with(".txt") || lower.ends_with(".out") {
        return Some(false);
    }
    // laravel.log.1, laravel.log.12
    let (stem, last) = lower.rsplit_once('.')?;
    (stem.ends_with(".log") && !last.is_empty() && last.len() <= 4 && last.bytes().all(|b| b.is_ascii_digit())).then_some(false)
}

/// Some(compactado) se o nome deve aparecer na lista.
fn accepted(basename: &str, pattern: &str) -> Option<bool> {
    let compressed = basename.to_lowercase().ends_with(".gz");
    if pattern.is_empty() {
        default_kind(basename)
    } else {
        glob_match(pattern, basename).then_some(compressed)
    }
}

/// O nome relativo que veio da listagem (ou do usuário) é aceitável? Sem `..`, sem controle,
/// sem partes ocultas, no máximo `MAX_DEPTH` níveis.
pub fn valid_relative(name: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    !name.is_empty()
        && name.len() <= 512
        && parts.len() <= MAX_DEPTH
        && !name.chars().any(char::is_control)
        && parts.iter().all(|p| !p.is_empty() && !p.starts_with('.'))
}

// ---------------------------------------------------------------------------------------
// Listagem no servidor.

/// A operação fixa de listagem. `base` já é o caminho real (resolvido) e validado.
/// Pula pastas e arquivos ocultos (`.git` incluído) e nomes com quebra de linha
/// (uma linha da saída é sempre um arquivo inteiro). Links não entram (`-type f`).
/// Sem parênteses: o `find` do busybox não roda `-exec ... +` dentro deles (conferido no alpine).
pub fn list_args(base: &str) -> Vec<&str> {
    vec![
        "find", base, "-mindepth", "1", "-maxdepth", "2", "-name", ".*", "-prune", "-o", "-type", "f", "!", "-path", "*\n*", "-exec", "stat", "-c",
        "%s %Y %n", "--", "{}", "+",
    ]
}

/// Lê a saída do `stat -c '%s %Y %n'` (tamanho, data, caminho). Tudo é conferido: o caminho tem de
/// estar dentro de `base`, sem `..`, sem segredo, dentro da profundidade e no padrão.
pub fn parse_listing(text: &str, dir: &str, base: &str, pattern: &str) -> DirListing {
    let mut out = DirListing { dir: dir.to_string(), ..Default::default() };
    let mut seen = std::collections::HashSet::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let mut f = line.splitn(3, ' ');
        let (Some(size), Some(modified), Some(path)) = (f.next(), f.next(), f.next()) else {
            out.ignored += 1;
            continue;
        };
        let (Ok(size), Ok(modified)) = (size.parse::<u64>(), modified.parse::<i64>()) else {
            out.ignored += 1;
            continue;
        };
        let rel = match path.strip_prefix(base).and_then(|r| r.strip_prefix('/')) {
            Some(rel) => rel,
            None => {
                out.ignored += 1;
                continue;
            }
        };
        let clean = ssh::clean_remote_path(path);
        if !valid_relative(rel) || clean.as_deref() != Ok(path) || ssh::secret_path(path) || !seen.insert(rel.to_string()) {
            out.ignored += 1;
            continue;
        }
        let basename = rel.rsplit('/').next().unwrap_or(rel);
        match accepted(basename, pattern) {
            Some(compressed) => out.files.push(LogFile { name: rel.to_string(), size, modified, compressed }),
            None => out.ignored += 1,
        }
    }
    out.files.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    out.total = out.files.len();
    if out.files.len() > MAX_FILES {
        out.files.truncate(MAX_FILES);
        out.truncated = true;
    }
    out
}

/// Falha do comando remoto, com frases próprias para pasta.
fn dir_error(out: &Captured, dir: &str, port: u16) -> String {
    let raw = if out.stderr.trim().is_empty() { &out.stdout } else { &out.stderr };
    let l = raw.to_lowercase();
    let friendly = ssh::friendly(raw, port);
    let detail = ssh::detail_of(&friendly);
    if l.contains("no such file or directory") {
        tr!("Pasta não encontrada no servidor: {dir}. Confira o caminho no cadastro.{detail}", "Folder not found on the server: {dir}. Check the path in the settings.{detail}")
    } else if l.contains("permission denied") {
        tr!("Sem permissão de leitura na pasta {dir}. Rode no servidor a linha de ACL (setfacl) do roteiro.{detail}", "No read permission on the folder {dir}. Run the ACL line (setfacl) from the guide on the server.{detail}")
    } else if l.contains("not a directory") {
        tr!("\"{dir}\" não é uma pasta no servidor.{detail}", "\"{dir}\" is not a folder on the server.{detail}")
    } else {
        friendly
    }
}

fn failed(out: &Captured) -> bool {
    out.code.is_some() && out.code != Some(0)
}

/// Resolve a pasta no servidor (links) e confere que o destino real ainda é uma pasta liberável.
pub fn resolve_dir(ssh: &Ssh, t: &Target, dir: &str) -> Result<String, String> {
    let dir = ssh::valid_allowed_dir(dir)?;
    let real = ssh.exec(t, &ssh::realpath_args(&[&dir])?, SMALL)?;
    if failed(&real) {
        return Err(dir_error(&real, &dir, t.port));
    }
    let resolved = real.stdout.lines().next().map(str::trim).unwrap_or("");
    ssh::valid_allowed_dir(resolved).map_err(|_| {
        tr!("A pasta {dir} aponta (por link) para um lugar que não pode ser liberado. Leitura recusada.", "The folder {dir} points (through a link) to a place that cannot be allowed. Read refused.")
    })
}

/// Lista a pasta: `realpath` e depois o `find` fixo. Devolve a listagem e o caminho real da pasta.
pub fn list_dir(ssh: &Ssh, t: &Target, dir: &str, pattern: &str) -> Result<(DirListing, String), String> {
    let pattern = valid_pattern(pattern)?;
    let dir = ssh::valid_allowed_dir(dir)?;
    let base = resolve_dir(ssh, t, &dir)?;
    let out = ssh.exec(t, &list_args(&base), LIST)?;
    if failed(&out) && out.stdout.trim().is_empty() {
        return Err(dir_error(&out, &dir, t.port));
    }
    let mut listing = parse_listing(&out.stdout, &dir, &base, &pattern);
    listing.truncated |= out.truncated;
    let mut notes = Vec::new();
    if failed(&out) {
        notes.push(ts!("Algumas subpastas não puderam ser lidas (sem permissão).", "Some subfolders could not be read (no permission).").to_string());
    }
    if listing.truncated {
        notes.push(tr!("A pasta tem arquivos demais: mostrando os {} mais recentes encontrados.", "The folder has too many files: showing the {} most recent found.", listing.files.len()));
    }
    if listing.files.is_empty() {
        notes.push(if pattern.is_empty() {
            ts!("Nenhum arquivo de log (.log, .log.1, .txt, .out) nesta pasta.", "No log file (.log, .log.1, .txt, .out) in this folder.").to_string()
        } else {
            tr!("Nenhum arquivo com o padrão \"{pattern}\" nesta pasta.", "No file matching the pattern \"{pattern}\" in this folder.")
        });
    }
    listing.note = (!notes.is_empty()).then(|| notes.join(" "));
    Ok((listing, base))
}

/// Escolhe o arquivo a ler: o pedido (que tem de estar na listagem feita agora) ou o mais recente.
pub fn choose<'a>(listing: &'a DirListing, wanted: Option<&str>) -> Result<Option<&'a LogFile>, String> {
    match wanted.map(str::trim).filter(|w| !w.is_empty()) {
        None => Ok(listing.files.iter().find(|f| !f.compressed)),
        Some(w) => {
            if !valid_relative(w) {
                return Err(ts!("Nome de arquivo inválido.", "Invalid file name.").into());
            }
            let file = listing.files.iter().find(|f| f.name == w).ok_or_else(|| {
                tr!("O arquivo \"{}\" não está mais na pasta (pode ter sido rodado ou apagado). Atualize a lista.", "The file \"{}\" is no longer in the folder (it may have been rotated or deleted). Refresh the list.", ssh::cut(w, 80))
            })?;
            if file.compressed {
                return Err(ts!("Arquivo compactado (.gz): o SheepDesk não descompacta nem lê esse arquivo.", "Compressed file (.gz): SheepDesk does not decompress or read this file.").into());
            }
            Ok(Some(file))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padrao_de_nome_validado_e_aplicado_localmente() {
        assert_eq!(valid_pattern(" laravel-*.log ").unwrap(), "laravel-*.log");
        assert_eq!(valid_pattern("").unwrap(), "");
        for bad in ["*", "**?", "../x.log", "a/b.log", "$(id).log", "x;rm", "a b.log", "-o*\n.log", "[ab].log", "`x`"] {
            assert!(valid_pattern(bad).is_err(), "{bad:?}");
        }
        assert!(glob_match("laravel-*.log", "laravel-2026-12-18.log"));
        assert!(!glob_match("laravel-*.log", "laravel.log"));
        assert!(glob_match("*.log", ".log"));
        assert!(glob_match("worker-?.out", "worker-1.out"));
        assert!(!glob_match("worker-?.out", "worker-12.out"));
        assert!(glob_match("a*b*c", "aXXbYYc") && !glob_match("a*b*c", "aXXbYY"));
        // Sem explosão com muitos curingas.
        assert!(!glob_match(&"a*".repeat(40), &"a".repeat(39)));
    }

    #[test]
    fn nomes_padrao_de_log() {
        for ok in ["laravel.log", "laravel-2026-12-18.log", "laravel.log.1", "laravel.log.12", "saida.out", "notas.TXT"] {
            assert_eq!(default_kind(ok), Some(false), "{ok}");
        }
        for gz in ["laravel.log.gz", "laravel.log.3.gz", "laravel-2026-12-01.log.gz"] {
            assert_eq!(default_kind(gz), Some(true), "{gz}");
        }
        for no in ["index.php", "laravel.log.bak", "dump.sql.gz", "arquivo", "x.log.1a", "foto.png"] {
            assert_eq!(default_kind(no), None, "{no}");
        }
    }

    #[test]
    fn listagem_lida_como_dado_ordenada_e_filtrada() {
        let base = "/srv/loja/storage/logs";
        let text = [
            "100 1700000000 /srv/loja/storage/logs/laravel-2026-12-16.log",
            "300 1700000300 /srv/loja/storage/logs/laravel-2026-12-18.log",
            "200 1700000200 /srv/loja/storage/logs/laravel-2026-12-17.log",
            "50 1700000250 /srv/loja/storage/logs/laravel-2026-12-01.log.gz",
            "10 1700000100 /srv/loja/storage/logs/worker/saida.out",
            "9 1700000400 /srv/loja/storage/logs/.env",
            "9 1700000400 /srv/loja/storage/logs/id_rsa.log",
            "9 1700000400 /srv/loja/storage/logs/.hidden/x.log",
            "9 1700000400 /srv/loja/storage/logs/a/b/c.log",
            "9 1700000400 /srv/loja/storage/logs/../../../etc/passwd.log",
            "9 1700000400 /etc/shadow.log",
            "9 1700000400 /srv/loja/storage/logsX/x.log",
            "9 1700000400 /srv/loja/storage/logs/index.php",
            "9 1700000400 /srv/loja/storage/logs/secrets/x.log",
            "lixo",
            "x y /srv/loja/storage/logs/z.log",
            "7 1700000050 /srv/loja/storage/logs/nome com espaço; $(id) `x`.log",
            "7 1700000040 /srv/loja/storage/logs/-o ProxyCommand=x.log",
            "7 1700000030 /srv/loja/storage/logs/esc\u{1b}[31m.log",
        ]
        .join("\n");
        let l = parse_listing(&text, base, base, "");
        let names: Vec<&str> = l.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "laravel-2026-12-18.log",
                "laravel-2026-12-01.log.gz",
                "laravel-2026-12-17.log",
                "worker/saida.out",
                "nome com espaço; $(id) `x`.log",
                "-o ProxyCommand=x.log",
                "laravel-2026-12-16.log",
            ]
        );
        assert!(l.files[1].compressed && !l.files[0].compressed);
        assert_eq!(l.files[0].size, 300);
        assert_eq!(l.ignored, 12);
        assert!(!l.truncated);
        // O mais recente não compactado é o padrão.
        assert_eq!(choose(&l, None).unwrap().unwrap().name, "laravel-2026-12-18.log");
        assert_eq!(choose(&l, Some("laravel-2026-12-17.log")).unwrap().unwrap().size, 200);
        assert!(choose(&l, Some("laravel-2026-12-01.log.gz")).unwrap_err().contains("compactado"));
        for bad in ["../.env", "/etc/passwd", "a/b/c.log", ".env", "x\n.log", "nao-existe.log"] {
            assert!(choose(&l, Some(bad)).is_err(), "{bad:?}");
        }
        // Com padrão: só o que casa, e o padrão nunca foi ao servidor.
        let p = parse_listing(&text, base, base, "laravel-*.log");
        assert_eq!(p.files.len(), 3);
        // Pasta vazia.
        let empty = parse_listing("", base, base, "");
        assert!(empty.files.is_empty() && choose(&empty, None).unwrap().is_none());
    }

    #[test]
    fn teto_de_quantidade() {
        let text: String = (0..(MAX_FILES + 20)).map(|i| format!("1 {} /d/l/x{i}.log\n", 1000 + i)).collect();
        let l = parse_listing(&text, "/d/l", "/d/l", "");
        assert_eq!(l.files.len(), MAX_FILES);
        assert_eq!(l.total, MAX_FILES + 20);
        assert!(l.truncated);
        assert_eq!(l.files[0].name, format!("x{}.log", MAX_FILES + 19));
    }

    #[test]
    fn comando_de_listagem_fixo() {
        let cmd = ssh::remote_command(&list_args("/srv/loja/storage/logs"));
        assert_eq!(
            cmd,
            "'find' '/srv/loja/storage/logs' '-mindepth' '1' '-maxdepth' '2' '-name' '.*' '-prune' '-o' '-type' 'f' '!' '-path' '*\n*' '-exec' 'stat' '-c' '%s %Y %n' '--' '{}' '+'"
        );
    }
}
