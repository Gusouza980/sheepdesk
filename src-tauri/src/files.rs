//! Arquivos do servidor (etapa 2): navegar e ler arquivo de TEXTO dentro das pastas liberadas
//! (pasta do projeto, pastas de log e pastas de código), só leitura.
//!
//! Mesmas regras do resto da camada SSH (`ssh.rs`): operações fixas (`realpath`, `find ... -exec
//! stat`, `stat`, `dd`), argv escapado, tempo limite, teto de bytes, limite por minuto e
//! auditoria (sem conteúdo). Cada pedido é conferido aqui e de novo depois do `realpath` no
//! servidor: o destino real tem de continuar dentro da pasta liberada (links para fora são
//! recusados) e nunca pode ser arquivo de segredo. Arquivo binário não é lido.

use crate::ssh::{self, Captured, Limits, Ssh, Target};
use serde::Serialize;
use std::time::Duration;

/// Uma leitura traz no máximo isto; o resto vem por páginas (`offset`).
pub const PAGE: u64 = 256 * 1024;
/// Itens numa listagem de pasta.
pub const MAX_ENTRIES: usize = 1000;
/// Níveis abaixo da pasta liberada.
pub const MAX_DEPTH: usize = 8;
const SMALL: Limits = Limits { timeout: Duration::from_secs(20), max_bytes: 64 * 1024 };
const LIST: Limits = Limits { timeout: Duration::from_secs(20), max_bytes: 1024 * 1024 };
const READ: Limits = Limits { timeout: Duration::from_secs(30), max_bytes: PAGE as usize + 16 * 1024 };

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    pub name: String,
    /// "dir", "file", "link" (nunca seguido) ou "other" (fifo, socket, dispositivo).
    pub kind: String,
    pub size: u64,
    pub modified: i64,
    /// Motivo de não abrir (segredo, link...). `None`: pode abrir.
    pub blocked: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Listing {
    pub root: String,
    /// Relativo à pasta liberada ("" = a própria pasta).
    pub path: String,
    pub entries: Vec<Entry>,
    pub truncated: bool,
    pub hidden: usize,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct FileView {
    pub root: String,
    pub path: String,
    pub size: u64,
    pub offset: u64,
    /// Próxima página, se o arquivo continua.
    pub next_offset: Option<u64>,
    /// Texto (limpo de escapes, segredos escondidos). Vazio se `binary`.
    pub content: String,
    pub binary: bool,
    /// O `redact` escondeu algo nesta página.
    pub redacted: bool,
    pub bytes: usize,
}

/// O caminho relativo pedido (ou "" para a raiz). Sem `.`/`..`, sem partes ocultas, sem controle,
/// no máximo `MAX_DEPTH` níveis. Nomes com espaço, `;`, `$()` ou começando com `-` são aceitos: vão
/// literais (aspas simples) e sempre depois de um caminho absoluto.
pub fn valid_relative(rel: &str) -> Result<String, String> {
    let rel = rel.trim_matches('/');
    if rel.is_empty() {
        return Ok(String::new());
    }
    if rel.len() > 1024 || rel.chars().any(char::is_control) {
        return Err(ts!("Caminho inválido.", "Invalid path.").into());
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() > MAX_DEPTH {
        return Err(tr!("Fundo demais: no máximo {MAX_DEPTH} níveis abaixo da pasta liberada.", "Too deep: at most {MAX_DEPTH} levels below the allowed folder."));
    }
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
        return Err(ts!("O caminho não pode ter \".\" nem \"..\".", "The path cannot have \".\" or \"..\".").into());
    }
    if parts.iter().any(|p| p.starts_with('.')) {
        return Err(ts!("Arquivos e pastas ocultos (.env, .git...) não são abertos.", "Hidden files and folders (.env, .git...) are not opened.").into());
    }
    Ok(parts.join("/"))
}

/// A pasta pedida tem de ser exatamente uma das liberadas.
pub fn allowed_root<'a>(roots: &'a [String], root: &str) -> Result<&'a str, String> {
    let root = ssh::clean_remote_path(root)?;
    roots.iter().find(|r| **r == root).map(String::as_str).ok_or_else(|| ts!("Essa pasta não está liberada no cadastro do servidor.", "This folder is not allowed in the server settings.").to_string())
}

fn join(root: &str, rel: &str) -> String {
    if rel.is_empty() { root.to_string() } else { format!("{root}/{rel}") }
}

fn failed(out: &Captured) -> bool {
    out.code.is_some() && out.code != Some(0)
}

fn path_error(out: &Captured, shown: &str, port: u16) -> String {
    let raw = if out.stderr.trim().is_empty() { &out.stdout } else { &out.stderr };
    let l = raw.to_lowercase();
    let friendly = ssh::friendly(raw, port);
    let detail = ssh::detail_of(&friendly);
    if l.contains("no such file or directory") {
        tr!("Não encontrado no servidor: {shown}.{detail}", "Not found on the server: {shown}.{detail}")
    } else if l.contains("permission denied") {
        tr!("Sem permissão de leitura em {shown}. Libere a leitura (ACL) como no roteiro.{detail}", "No read permission on {shown}. Grant read access (ACL) as described in the guide.{detail}")
    } else if l.contains("not a directory") {
        tr!("\"{shown}\" não é uma pasta.{detail}", "\"{shown}\" is not a folder.{detail}")
    } else if l.contains("is a directory") {
        tr!("\"{shown}\" é uma pasta.{detail}", "\"{shown}\" is a folder.{detail}")
    } else {
        friendly
    }
}

/// `realpath <caminho> <raiz>` no servidor e as conferências de depois: a raiz real tem de
/// continuar liberável e o destino real tem de estar dentro dela e não ser segredo.
fn resolve(ssh: &Ssh, t: &Target, root: &str, rel: &str) -> Result<(String, String), String> {
    let path = join(root, rel);
    if ssh::secret_path(&path) {
        return Err(ts!("Esse caminho parece guardar segredos (.env, chaves, credenciais, .git) e não é aberto.", "This path seems to hold secrets (.env, keys, credentials, .git) and is not opened.").into());
    }
    let out = ssh.exec(t, &ssh::realpath_args(&[&path, root])?, SMALL)?;
    if failed(&out) {
        return Err(path_error(&out, &join("…", rel), t.port));
    }
    let lines: Vec<&str> = out.stdout.lines().map(str::trim).collect();
    let (Some(real), Some(base)) = (lines.first(), lines.get(1)) else {
        return Err(ts!("Resposta inesperada ao conferir o caminho.", "Unexpected response while checking the path.").into());
    };
    let real = ssh::clean_remote_path(real)?;
    let base = ssh::valid_allowed_dir(base).map_err(|_| ts!("A pasta liberada aponta (por link) para um lugar que não pode ser liberado. Leitura recusada.", "The allowed folder points (through a link) to a place that cannot be allowed. Read refused.").to_string())?;
    if !ssh::inside(&real, &base) || ssh::secret_path(&real) {
        return Err(ts!("O caminho aponta (por link) para fora da pasta liberada ou para um arquivo de segredo. Leitura recusada.", "The path points (through a link) to outside the allowed folder or to a secret file. Read refused.").into());
    }
    Ok((real, base))
}

/// A listagem fixa de UM nível: ocultos podados, nomes com quebra de linha fora, sem seguir links
/// (`stat` sem `-L` mostra o próprio link). `%f` é o modo em hexadecimal (tipo do arquivo).
pub fn list_args(dir: &str) -> Vec<&str> {
    vec![
        "find", dir, "-mindepth", "1", "-maxdepth", "1", "-name", ".*", "-prune", "-o", "!", "-path", "*\n*", "-exec", "stat", "-c", "%f %s %Y %n", "--", "{}", "+",
    ]
}

fn kind_of(mode_hex: &str) -> Option<&'static str> {
    let mode = u32::from_str_radix(mode_hex, 16).ok()?;
    Some(match mode & 0o170000 {
        0o040000 => "dir",
        0o100000 => "file",
        0o120000 => "link",
        _ => "other",
    })
}

/// Lê a saída do `stat -c '%f %s %Y %n'`. Tudo é conferido: o caminho tem de estar exatamente um
/// nível dentro de `dir`, sem controle, sem nome oculto.
pub fn parse_listing(text: &str, dir: &str) -> (Vec<Entry>, usize) {
    let mut entries = Vec::new();
    let mut ignored = 0;
    for line in text.lines().filter(|l| !l.is_empty()) {
        let mut f = line.splitn(4, ' ');
        let (Some(mode), Some(size), Some(modified), Some(path)) = (f.next(), f.next(), f.next(), f.next()) else {
            ignored += 1;
            continue;
        };
        let (Some(kind), Ok(size), Ok(modified)) = (kind_of(mode), size.parse::<u64>(), modified.parse::<i64>()) else {
            ignored += 1;
            continue;
        };
        let Some(name) = path.strip_prefix(dir).and_then(|r| r.strip_prefix('/')) else {
            ignored += 1;
            continue;
        };
        if name.is_empty() || name.contains('/') || name.starts_with('.') || name.chars().any(char::is_control) || name.len() > 255 {
            ignored += 1;
            continue;
        }
        let blocked = if ssh::secret_path(path) {
            Some(ts!("segredo: não é aberto", "secret: not opened").to_string())
        } else if kind == "link" {
            Some(ts!("link: não é seguido", "link: not followed").to_string())
        } else if kind == "other" {
            Some(ts!("não é arquivo comum", "not a regular file").to_string())
        } else {
            None
        };
        entries.push(Entry { name: name.to_string(), kind: kind.to_string(), size, modified, blocked });
    }
    entries.sort_by(|a, b| (a.kind != "dir").cmp(&(b.kind != "dir")).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    (entries, ignored)
}

/// Lista uma pasta (um nível) dentro de uma pasta liberada.
pub fn list(ssh: &Ssh, t: &Target, roots: &[String], root: &str, rel: &str) -> Result<Listing, String> {
    let root = allowed_root(roots, root)?;
    let rel = valid_relative(rel)?;
    let (real, _base) = resolve(ssh, t, root, &rel)?;
    let out = ssh.exec(t, &list_args(&real), LIST)?;
    if failed(&out) && out.stdout.trim().is_empty() {
        return Err(path_error(&out, &join("…", &rel), t.port));
    }
    let (mut entries, ignored) = parse_listing(&out.stdout, &real);
    let mut notes = Vec::new();
    let truncated = out.truncated || entries.len() > MAX_ENTRIES;
    if entries.len() > MAX_ENTRIES {
        entries.truncate(MAX_ENTRIES);
    }
    if truncated {
        notes.push(tr!("Pasta grande: mostrando os primeiros {} itens.", "Large folder: showing the first {} items.", entries.len()));
    }
    if failed(&out) {
        notes.push(ts!("Alguns itens não puderam ser lidos (sem permissão).", "Some items could not be read (no permission).").into());
    }
    let depth = if rel.is_empty() { 0 } else { rel.split('/').count() };
    if depth + 1 > MAX_DEPTH {
        // Pastas daqui para baixo não abrem (limite de profundidade).
        for e in entries.iter_mut().filter(|e| e.kind == "dir") {
            e.blocked = Some(tr!("limite de {MAX_DEPTH} níveis", "limit of {MAX_DEPTH} levels"));
        }
    }
    Ok(Listing { root: root.to_string(), path: rel, entries, truncated, hidden: ignored, note: (!notes.is_empty()).then(|| notes.join(" ")) })
}

/// Texto, ou `None` se for binário (NUL ou UTF-8 inválido). Uma página pode cortar um caractere de
/// vários bytes no começo ou no fim: esses pedaços são descartados, não contam como binário.
pub fn as_text(bytes: &[u8], continues: bool, mid_file: bool) -> Option<String> {
    if bytes.contains(&0) {
        return None;
    }
    let mut start = 0;
    if mid_file {
        while start < bytes.len().min(3) && (0x80..0xC0).contains(&bytes[start]) {
            start += 1;
        }
    }
    let body = &bytes[start..];
    match std::str::from_utf8(body) {
        Ok(text) => Some(text.to_string()),
        Err(e) if continues && e.error_len().is_none() && body.len() - e.valid_up_to() < 4 => {
            Some(String::from_utf8_lossy(&body[..e.valid_up_to()]).into_owned())
        }
        Err(_) => None,
    }
}

/// Lê uma página (`PAGE` bytes a partir de `offset`) de um arquivo de texto dentro de uma pasta liberada.
pub fn read(ssh: &Ssh, t: &Target, roots: &[String], root: &str, rel: &str, offset: u64) -> Result<FileView, String> {
    let root = allowed_root(roots, root)?;
    let rel = valid_relative(rel)?;
    if rel.is_empty() {
        return Err(ts!("Escolha um arquivo.", "Choose a file.").into());
    }
    if offset % PAGE != 0 {
        return Err(ts!("Posição de leitura inválida.", "Invalid read position.").into());
    }
    let (real, base) = resolve(ssh, t, root, &rel)?;
    if real == base {
        return Err(ts!("Escolha um arquivo, não a pasta.", "Choose a file, not the folder.").into());
    }
    let st = ssh.exec(t, &["stat", "-c", "%f %s", "--", &real], SMALL)?;
    if failed(&st) {
        return Err(path_error(&st, &join("…", &rel), t.port));
    }
    let mut f = st.stdout.split_whitespace();
    let (Some(kind), Some(size)) = (f.next().and_then(kind_of), f.next().and_then(|s| s.parse::<u64>().ok())) else {
        return Err(ts!("Resposta inesperada do stat.", "Unexpected response from stat.").into());
    };
    if kind != "file" {
        return Err(ts!("Não é um arquivo comum (pasta, link, fifo ou dispositivo): não é lido.", "Not a regular file (folder, link, fifo or device): it is not read.").into());
    }
    let mut view = FileView { root: root.to_string(), path: rel.clone(), size, offset, ..Default::default() };
    if size == 0 || offset >= size {
        if offset > 0 && offset >= size {
            return Err(ts!("O arquivo diminuiu: volte ao começo.", "The file got smaller: go back to the beginning.").into());
        }
        return Ok(view);
    }
    let skip = (offset / PAGE).to_string();
    let input = format!("if={real}");
    let bs = PAGE.to_string();
    let out = ssh.exec(t, &["dd", &input, &format!("bs={bs}"), &format!("skip={skip}"), "count=1"], READ)?;
    if failed(&out) {
        return Err(path_error(&out, &join("…", &rel), t.port));
    }
    let mut raw = out.raw;
    raw.truncate(PAGE as usize);
    view.bytes = raw.len();
    // O arquivo continua depois desta página (pelo tamanho do stat; se ele mudou, a página seguinte diz).
    let continues = offset + PAGE < size;
    view.next_offset = continues.then_some(offset + PAGE);
    match as_text(&raw, continues, offset > 0) {
        None => {
            view.binary = true;
            view.next_offset = None;
        }
        Some(text) => {
            let clean = ssh::sanitize(&text);
            let hidden = crate::remote::redact(&clean);
            view.redacted = hidden != clean;
            view.content = hidden;
        }
    }
    Ok(view)
}

// Usa `ssh`, scripts e permissões do Unix.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::ssh::tests::{fake, ssh_in, target, temp};

    #[test]
    fn caminho_relativo_validado() {
        assert_eq!(valid_relative("").unwrap(), "");
        assert_eq!(valid_relative("/app/Http/").unwrap(), "app/Http");
        assert_eq!(valid_relative("nome com espaço; $(id) -o.txt").unwrap(), "nome com espaço; $(id) -o.txt");
        for bad in ["../x", "a/../../etc", "a/./b", ".env", "a/.git/config", "a//b", "x\ny", &"a/".repeat(9)] {
            assert!(valid_relative(bad).is_err(), "{bad:?}");
        }
        let roots = vec!["/srv/loja".to_string(), "/srv/loja/storage/logs".to_string()];
        assert_eq!(allowed_root(&roots, "/srv/loja/").unwrap(), "/srv/loja");
        for bad in ["/srv", "/srv/loja/app", "/etc", "relativo", "/srv/loja/../x"] {
            assert!(allowed_root(&roots, bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn listagem_lida_como_dado() {
        let dir = "/srv/loja";
        let text = [
            "41ed 4096 1700000000 /srv/loja/app",
            "81a4 120 1700000300 /srv/loja/composer.json",
            "81a4 9 1700000300 /srv/loja/storage-token.txt",
            "a1ff 11 1700000300 /srv/loja/current",
            "11a4 0 1700000300 /srv/loja/fila",
            "81a4 7 1700000050 /srv/loja/nome com espaço; $(id) -o.php",
            "81a4 9 1700000400 /srv/loja/.env",
            "81a4 9 1700000400 /srv/loja/app/sub.php",
            "81a4 9 1700000400 /etc/passwd",
            "81a4 9 1700000400 /srv/lojaX/a.php",
            "zz 9 1 /srv/loja/x",
            "lixo",
            "81a4 7 1700000030 /srv/loja/esc\u{1b}[31m.php",
        ]
        .join("\n");
        let (entries, ignored) = parse_listing(&text, dir);
        let names: Vec<(&str, &str, bool)> = entries.iter().map(|e| (e.name.as_str(), e.kind.as_str(), e.blocked.is_some())).collect();
        assert_eq!(
            names,
            vec![
                ("app", "dir", false),
                ("composer.json", "file", false),
                ("current", "link", true),
                ("fila", "other", true),
                ("nome com espaço; $(id) -o.php", "file", false),
                ("storage-token.txt", "file", true),
            ]
        );
        assert_eq!(ignored, 7);
    }

    #[test]
    fn texto_ou_binario() {
        assert_eq!(as_text(b"ola\nmundo", false, false).as_deref(), Some("ola\nmundo"));
        assert!(as_text(b"PNG\0\x01", false, false).is_none());
        assert!(as_text(&[0xff, 0xfe, b'a'], false, false).is_none());
        // "ação" cortado no meio do "ç" no fim da página: não é binário.
        let s = "ação".as_bytes();
        assert_eq!(as_text(&s[..2], true, false).as_deref(), Some("a"));
        assert!(as_text(&s[..2], false, false).is_none());
        // Começo da página no meio de um caractere.
        assert_eq!(as_text(&s[2..], false, true).as_deref(), Some("ão"));
    }

    #[test]
    fn comando_de_listagem_fixo() {
        assert_eq!(
            ssh::remote_command(&list_args("/srv/loja/app")),
            "'find' '/srv/loja/app' '-mindepth' '1' '-maxdepth' '1' '-name' '.*' '-prune' '-o' '!' '-path' '*\n*' '-exec' 'stat' '-c' '%f %s %Y %n' '--' '{}' '+'"
        );
    }

    /// Um ssh falso que desfaz as aspas como o shell do servidor faria e responde conforme o comando.
    #[cfg(unix)]
    pub fn fake_files(dir: &std::path::Path) -> Ssh {
        let body = r#"
for last; do :; done
eval "set -- $last"
case "$1" in
  realpath)
    shift
    case "$1" in
      */link-fora.txt|*/linkdir) printf '/etc/shadow\n%s\n' "$2" ;;
      */sumiu.txt) echo "realpath: $1: No such file or directory" >&2; exit 1 ;;
      /srv/raizlink) printf '/etc\n/etc\n' ;;
      *) printf '%s\n' "$@" ;;
    esac ;;
  find)
    case "$2" in
      /srv/loja) printf '%s\n' "41ed 4096 1700000000 $2/app" "81a4 120 1700000300 $2/composer.json" "a1ff 11 1700000300 $2/current" ;;
      /srv/loja/fechada) echo "find: '$2': Permission denied" >&2; exit 1 ;;
      *) ;;
    esac ;;
  stat)
    case "$5" in
      */fifo) echo "1180 0" ;;
      */vazio.txt) echo "81a4 0" ;;
      */grande.log) echo "81a4 600000" ;;
      */foto.png) echo "81a4 6" ;;
      *) echo "81a4 40" ;;
    esac ;;
  dd)
    case "$2" in
      *foto.png) printf 'PNG\000\001\002' ;;
      *grande.log) printf 'pagina %s\n' "$4" ;;
      *) printf 'linha 1\nDB_PASSWORD=hunter2 \033[31mvermelho\033[0m\n' ;;
    esac
    echo "1+0 records in" >&2 ;;
  *) echo "comando inesperado: $1" >&2; exit 1 ;;
esac
"#;
        let bin = fake(dir, "ssh", body);
        ssh_in(dir, &bin, "ssh-keyscan", false)
    }

    #[cfg(unix)]
    #[test]
    fn lista_e_le_com_argv_exato_e_recusa_o_que_deve() {
        let dir = temp("files");
        let ssh = fake_files(&dir);
        let t = target(1);
        let roots = vec!["/srv/loja".to_string(), "/srv/raizlink".to_string()];
        let args = || std::fs::read_to_string(dir.join("ssh.args")).unwrap_or_default();

        let l = list(&ssh, &t, &roots, "/srv/loja", "").unwrap();
        assert_eq!(l.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["app", "composer.json", "current"]);
        assert!(args().contains("'realpath' '/srv/loja' '/srv/loja'"));
        assert!(args().contains("'find' '/srv/loja' '-mindepth' '1' '-maxdepth' '1'"));
        assert!(list(&ssh, &t, &roots, "/srv/loja", "fechada").unwrap_err().starts_with("Sem permissão"));

        let f = read(&ssh, &t, &roots, "/srv/loja", "config/app.php", 0).unwrap();
        assert_eq!(f.content, "linha 1\nDB_PASSWORD=[oculto] vermelho\n");
        assert!(f.redacted && !f.binary && f.next_offset.is_none());
        let a = args();
        assert!(a.contains("'realpath' '/srv/loja/config/app.php' '/srv/loja'"), "{a}");
        assert!(a.contains("'stat' '-c' '%f %s' '--' '/srv/loja/config/app.php'"));
        assert!(a.contains("'dd' 'if=/srv/loja/config/app.php' 'bs=262144' 'skip=0' 'count=1'"));

        // Nome hostil chega literal.
        read(&ssh, &t, &roots, "/srv/loja", "nome com espaço; $(touch x) -o.txt", 0).unwrap();
        assert!(args().contains("'dd' 'if=/srv/loja/nome com espaço; $(touch x) -o.txt'"));

        // Binário: "binário, não lido".
        let b = read(&ssh, &t, &roots, "/srv/loja", "public/foto.png", 0).unwrap();
        assert!(b.binary && b.content.is_empty());

        // Paginação.
        let g = read(&ssh, &t, &roots, "/srv/loja", "grande.log", 0).unwrap();
        assert_eq!(g.next_offset, Some(PAGE));
        let g2 = read(&ssh, &t, &roots, "/srv/loja", "grande.log", PAGE * 2).unwrap();
        assert_eq!(g2.next_offset, None);
        assert!(args().contains("'skip=2'"));
        assert!(read(&ssh, &t, &roots, "/srv/loja", "grande.log", 10).is_err());
        assert!(read(&ssh, &t, &roots, "/srv/loja", "vazio.txt", 0).unwrap().content.is_empty());
        assert!(read(&ssh, &t, &roots, "/srv/loja", "fila/fifo", 0).unwrap_err().contains("arquivo comum"));

        // Recusados antes de qualquer leitura.
        let _ = std::fs::remove_file(dir.join("ssh.args"));
        for bad in [".env", ".env.production", "config/.env", ".git/config", "storage/oauth-private.key", "id_rsa", "certs/site.pem", "secrets/db.txt", "config/credentials.json", "../../etc/passwd", "a/../../x"] {
            assert!(read(&ssh, &t, &roots, "/srv/loja", bad, 0).is_err(), "{bad:?}");
        }
        assert!(read(&ssh, &t, &roots, "/etc", "passwd", 0).is_err());
        assert!(read(&ssh, &t, &roots, "/srv", "loja/app.php", 0).is_err());
        assert!(!args().contains("'dd'") && !args().contains("'stat'"));
        // Link para fora: o realpath mostra, recusado antes do stat e do dd.
        assert!(read(&ssh, &t, &roots, "/srv/loja", "link-fora.txt", 0).unwrap_err().contains("fora da pasta liberada"));
        assert!(list(&ssh, &t, &roots, "/srv/loja", "linkdir").unwrap_err().contains("fora da pasta liberada"));
        assert!(list(&ssh, &t, &roots, "/srv/raizlink", "").unwrap_err().contains("não pode ser liberado"));
        assert!(!args().contains("'dd'") && !args().contains("'find'"));
        assert!(read(&ssh, &t, &roots, "/srv/loja", "sumiu.txt", 0).unwrap_err().starts_with("Não encontrado"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Contra um sshd de verdade (o mesmo container de teste das outras etapas, com busybox):
    /// `SHEEPDESK_SSHD_PORT=22922 SHEEPDESK_SSHD_KEY=/caminho/chave cargo test -- --ignored arquivos_de_verdade`.
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn arquivos_de_verdade() {
        let port: u16 = std::env::var("SHEEPDESK_SSHD_PORT").expect("SHEEPDESK_SSHD_PORT").parse().unwrap();
        let key = std::env::var("SHEEPDESK_SSHD_KEY").expect("SHEEPDESK_SSHD_KEY");
        let dir = temp("real-files");
        let ssh = ssh_in(&dir, "ssh", "ssh-keyscan", true);
        let t = Target { id: 78, host: "127.0.0.1".into(), port, user: "sheepdesk-ro".into(), key_path: key };
        crate::ssh::tests::trust_and_connect(&ssh, &t);
        let roots = vec!["/srv/loja".to_string(), "/srv/linkraiz".to_string()];

        let l = list(&ssh, &t, &roots, "/srv/loja", "").unwrap();
        let names: Vec<(&str, &str, bool)> = l.entries.iter().map(|e| (e.name.as_str(), e.kind.as_str(), e.blocked.is_some())).collect();
        assert!(names.contains(&("app", "dir", false)), "{names:?}");
        assert!(names.contains(&("link-fora", "link", true)), "{names:?}");
        assert!(names.contains(&("credentials.json", "file", true)), "{names:?}");
        assert!(names.contains(&("fila", "other", true)), "{names:?}");
        assert!(!names.iter().any(|(n, _, _)| n.starts_with('.')), "{names:?}");
        let f = read(&ssh, &t, &roots, "/srv/loja", "app/Frete.php", 0).unwrap();
        assert!(f.content.contains("function frete") && f.content.contains("DB_PASSWORD=[oculto]") && !f.content.contains('\u{1b}'), "{:?}", f.content);
        assert!(f.redacted);
        let b = read(&ssh, &t, &roots, "/srv/loja", "public/logo.png", 0).unwrap();
        assert!(b.binary && b.content.is_empty());
        let big = read(&ssh, &t, &roots, "/srv/loja", "storage/grande.log", 0).unwrap();
        assert_eq!(big.content.len(), PAGE as usize);
        assert_eq!(big.next_offset, Some(PAGE));
        let big2 = read(&ssh, &t, &roots, "/srv/loja", "storage/grande.log", PAGE).unwrap();
        assert!(big2.next_offset.is_none() && !big2.content.is_empty());
        let hostile = read(&ssh, &t, &roots, "/srv/loja", "nome com espaço; $(touch pwned) -o.txt", 0).unwrap();
        assert_eq!(hostile.content, "hostil\n");
        let tmp = ssh.exec(&t, &["ls", "-a", "/srv/loja", "/tmp", "/home/sheepdesk-ro"], SMALL).unwrap().stdout;
        assert!(!tmp.lines().any(|l| l == "pwned"), "{tmp}");
        for bad in [".env", ".git/config", "credentials.json", "link-fora", "fila", "app/../../../etc/passwd"] {
            assert!(read(&ssh, &t, &roots, "/srv/loja", bad, 0).is_err(), "{bad}");
        }
        assert!(read(&ssh, &t, &roots, "/srv/loja", "link-fora", 0).unwrap_err().contains("fora da pasta liberada"));
        assert!(list(&ssh, &t, &roots, "/srv/linkraiz", "").unwrap_err().contains("não pode ser liberado"));
        assert!(list(&ssh, &t, &roots, "/srv/loja", "fechada").unwrap_err().starts_with("Sem permissão"));
        ssh.close_all(crate::ssh::End::Internal);
        let _ = std::fs::remove_dir_all(dir);
    }
}
