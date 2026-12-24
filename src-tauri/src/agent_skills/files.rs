//! Arquivos dentro de uma skill: listagem, leitura para exibir, cópia e impressão digital.
//! Links não são seguidos e nomes de segredo nunca aparecem.

use super::config::hex;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_FILES: usize = 2000;
const MAX_DEPTH: usize = 12;
pub const MAX_VIEW: u64 = 256 * 1024;
const MAX_COPY: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    /// Pode ser executado pela IA (script, binário ou com permissão de execução).
    pub script: bool,
    /// Link simbólico: listado, mas nunca aberto nem copiado.
    pub link: bool,
    pub broken: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Listing {
    pub files: Vec<FileEntry>,
    /// Quantos ficaram de fora por parecerem segredo.
    pub hidden: usize,
    pub truncated: bool,
}

/// Nomes que costumam guardar credenciais.
pub fn is_secret(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let ext = n.rsplit_once('.').map_or("", |(_, e)| e);
    let stem = n.split('.').find(|s| !s.is_empty()).unwrap_or("");
    n == ".env"
        || n.starts_with(".env.") && !["example", "sample", "template", "dist"].contains(&ext)
        || ext == "env"
        || ["pem", "key", "p12", "pfx", "jks", "keystore", "kdbx", "ppk", "p8", "asc", "gpg", "ovpn"].contains(&ext)
        || n.starts_with("id_rsa") || n.starts_with("id_ed25519") || n.starts_with("id_ecdsa") || n.starts_with("id_dsa")
        || [".netrc", "_netrc", ".npmrc", ".pypirc", ".pgpass", ".git-credentials", ".htpasswd", ".credentials"].contains(&n.as_str())
        || [".ssh", ".aws", ".gnupg", ".kube"].contains(&n.as_str())
        || ["credentials", "credential", "secrets", "secret", "token", "tokens", "auth", "password", "passwords", "service-account"].contains(&stem)
            && ["", "json", "yml", "yaml", "toml", "ini", "txt", "cfg", "conf", "xml", "csv", "properties"].contains(&if stem == n || format!(".{stem}") == n { "" } else { ext })
}

/// Pastas de segredo. Mais estrito que os arquivos: `references/auth/` é documentação comum.
pub fn is_secret_dir(name: &str) -> bool {
    [".ssh", ".aws", ".gnupg", ".kube", "secrets", ".secrets", "credentials"].contains(&name.to_ascii_lowercase().as_str())
}

fn executable(path: &Path, rel: &str, meta: &fs::Metadata) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let known = [
        "sh", "bash", "zsh", "fish", "py", "js", "mjs", "cjs", "ts", "rb", "pl", "php", "lua", "ps1", "psm1", "bat", "cmd", "vbs", "exe", "dll",
        "so", "dylib", "jar", "applescript", "scpt",
    ];
    if known.contains(&ext.as_str()) || rel.starts_with("scripts/") && !["md", "txt", "json", "yaml", "yml"].contains(&ext.as_str()) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Pastas do Windows montadas no Linux marcam tudo como executável; documentos não contam.
        return meta.permissions().mode() & 0o111 != 0 && ext.is_empty();
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

pub fn list(dir: &Path) -> Listing {
    let mut out = Listing::default();
    collect(dir, "", 0, &mut out);
    out.files.sort_by(|a, b| (a.path != "SKILL.md", &a.path).cmp(&(b.path != "SKILL.md", &b.path)));
    out
}

fn collect(dir: &Path, prefix: &str, depth: usize, out: &mut Listing) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if out.files.len() >= MAX_FILES || depth > MAX_DEPTH {
            out.truncated = true;
            return;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let Ok(kind) = entry.file_type() else { continue };
        if if kind.is_dir() { is_secret_dir(&name) } else { is_secret(&name) } {
            out.hidden += 1;
            continue;
        }
        let path = entry.path();
        let rel = format!("{prefix}{name}");
        if kind.is_symlink() {
            let broken = fs::metadata(&path).is_err();
            out.files.push(FileEntry { path: rel, size: 0, script: false, link: true, broken });
        } else if kind.is_dir() {
            collect(&path, &format!("{rel}/"), depth + 1, out);
        } else if let Ok(meta) = entry.metadata() {
            let script = executable(&path, &rel, &meta);
            out.files.push(FileEntry { path: rel, size: meta.len(), script, link: false, broken: false });
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FileText {
    /// `None` quando o arquivo não é texto.
    pub text: Option<String>,
    pub size: u64,
    pub truncated: bool,
}

/// Lê um arquivo da skill para exibir. `rel` já passou por `safe_rel`.
pub fn read(dir: &Path, parts: &[&str]) -> Result<FileText, String> {
    let (last, folders) = parts.split_last().ok_or(ts!("Caminho inválido.", "Invalid path."))?;
    if is_secret(last) || folders.iter().any(|p| is_secret_dir(p) || *p == ".git") {
        return Err(ts!("Esse arquivo parece guardar segredo e não é exibido.", "This file seems to hold a secret and is not shown.").into());
    }
    let mut path = dir.to_path_buf();
    for part in parts {
        path.push(part);
        let meta = fs::symlink_metadata(&path).map_err(|_| ts!("Arquivo não encontrado.", "File not found."))?;
        if meta.is_symlink() {
            return Err(ts!("O arquivo é um link; o app não segue links dentro de uma skill.", "The file is a link; the app does not follow links inside a skill.").into());
        }
    }
    let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err(ts!("Não é um arquivo comum.", "Not a regular file.").into());
    }
    let mut bytes = Vec::new();
    fs::File::open(&path)
        .and_then(|f| f.take(MAX_VIEW).read_to_end(&mut bytes))
        .map_err(|e| tr!("Não foi possível ler o arquivo: {e}", "Could not read the file: {e}"))?;
    let truncated = meta.len() > bytes.len() as u64;
    let text = match String::from_utf8(bytes) {
        Ok(t) => Some(t),
        // Corte no meio de um caractere ainda é texto.
        Err(e) if truncated && e.utf8_error().valid_up_to() + 4 > e.as_bytes().len() => {
            let end = e.utf8_error().valid_up_to();
            String::from_utf8(e.into_bytes()[..end].to_vec()).ok()
        }
        Err(_) => None,
    };
    Ok(FileText { text: text.filter(|t| !t.contains('\0')), size: meta.len(), truncated })
}

/// Impressão digital do conteúdo copiável, para comparar versões e travar o que foi mostrado.
pub fn fingerprint(dir: &Path, listing: &Listing) -> Option<String> {
    let total: u64 = listing.files.iter().map(|f| f.size).sum();
    if listing.truncated || total > MAX_COPY {
        return None;
    }
    let mut hash = Sha256::new();
    for file in listing.files.iter().filter(|f| !f.link) {
        let bytes = fs::read(dir.join(&file.path)).ok()?;
        hash.update((file.path.len() as u64).to_le_bytes());
        hash.update(file.path.as_bytes());
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
    }
    Some(hex(&hash.finalize()[..16]))
}

/// Copia os arquivos da listagem para uma pasta nova.
pub fn copy_listed(from: &Path, to: &Path, listing: &Listing) -> Result<(), String> {
    let fail = |e: std::io::Error| tr!("Falha ao copiar: {e}", "Copy failed: {e}");
    fs::create_dir_all(to).map_err(fail)?;
    for file in listing.files.iter().filter(|f| !f.link) {
        let source = from.join(&file.path);
        if !fs::symlink_metadata(&source).map_err(fail)?.is_file() {
            return Err(tr!("{} mudou durante a cópia.", "{} changed during the copy.", file.path));
        }
        let dest = to.join(&file.path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(fail)?;
        }
        fs::copy(&source, &dest).map_err(fail)?;
    }
    Ok(())
}

/// Cópia fiel de uma pasta inteira, com links mantidos como links (usada pela lixeira).
fn copy_exact(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (source, dest) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            make_link(&fs::read_link(&source)?, &dest)?;
        } else if kind.is_dir() {
            copy_exact(&source, &dest)?;
        } else {
            fs::copy(&source, &dest)?;
        }
    }
    fs::set_permissions(to, fs::metadata(from)?.permissions())
}

/// Move uma pasta; entre discos diferentes, copia tudo antes de apagar a original.
pub fn move_dir(from: &Path, to: &Path) -> Result<(), String> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if let Err(e) = copy_exact(from, to) {
        let _ = fs::remove_dir_all(to);
        return Err(tr!("Não foi possível mover a pasta; nada foi removido: {e}", "Could not move the folder; nothing was removed: {e}"));
    }
    fs::remove_dir_all(from)
        .map_err(|e| tr!("A cópia em {} está completa, mas a pasta original não saiu por inteiro: {e}", "The copy in {} is complete, but the original folder was not fully removed: {e}", to.display()))
}

#[cfg(unix)]
pub fn make_link(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
pub fn make_link(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_dir(target, link)
}

/// Remove só o link, nunca o que ele aponta.
pub fn remove_link(link: &Path) -> std::io::Result<()> {
    if !fs::symlink_metadata(link)?.is_symlink() {
        return Err(std::io::Error::other(ts!("não é um link", "not a link")));
    }
    // No Windows, link de pasta sai com remove_dir.
    if cfg!(windows) { fs::remove_dir(link).or_else(|_| fs::remove_file(link)) } else { fs::remove_file(link) }
}

pub fn dir_of(base: &Path, parts: &[&str]) -> PathBuf {
    parts.iter().fold(base.to_path_buf(), |dir, part| dir.join(part))
}

#[cfg(test)]
mod tests {
    use super::is_secret;

    #[test]
    fn reconhece_nomes_de_segredo() {
        for name in [".env", ".env.local", "prod.env", "server.pem", "id_rsa", "id_ed25519.pub", "credentials.json", ".credentials.json", "secrets.yaml", "token", ".netrc", "auth.json", "Secret.TXT", ".aws"] {
            assert!(is_secret(name), "{name}");
        }
        for name in ["SKILL.md", ".env.example", "tokens.md", "auth.md", "secrets.py", "keyboard.md", "environment.txt", "design-tokens.json", "monkey.js"] {
            assert!(!is_secret(name), "{name}");
        }
    }
}
