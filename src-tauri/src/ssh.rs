//! Conexão SSH segura e somente leitura com os servidores cadastrados.
//!
//! Regras desta camada (valem para toda operação remota):
//! - Sempre o binário `ssh` do sistema, com argumentos em argv (nunca um shell local), configuração
//!   própria vazia (`-F`: nada do `~/.ssh/config` entra, nem `ProxyCommand`/`LocalCommand`), sem TTY,
//!   `BatchMode`, sem encaminhar o agente, sem X11, sem encaminhamentos de porta.
//! - `known_hosts` próprio do app com `StrictHostKeyChecking=yes`: a chave do servidor só entra depois
//!   que o usuário confirma a impressão digital; se mudar, o `ssh` recusa e o app avisa.
//! - O comando remoto é montado aqui, de uma lista fixa de argumentos, cada um entre aspas simples
//!   (o `sshd` sempre passa o comando ao shell do servidor, então tudo vai escapado).
//! - Tempo limite, teto de bytes, limite de operações por minuto e "Desconectar tudo".
//! - A saída é dado não confiável: sai sem sequências de escape de terminal.

use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Operações por minuto em um mesmo servidor.
pub const RATE_PER_MINUTE: usize = 30;
/// Separador entre a mensagem amigável e o detalhe técnico (o front mostra recolhido).
pub const DETAIL: &str = "\n\nDetalhe técnico: ";

/// Para onde e como conectar. Os campos já passaram por `validate_target`.
#[derive(Clone, Debug)]
pub struct Target {
    pub id: i64,
    pub host: String,
    pub port: u16,
    pub user: String,
    /// Vazio: usa o ssh-agent (e as chaves padrão do usuário).
    pub key_path: String,
}

// ---------------------------------------------------------------------------------------
// Validação: nada que vire opção do ssh, nada de espaço ou quebra de linha.

fn plain(text: &str, what: &str) -> Result<(), String> {
    if text.is_empty() {
        return Err(format!("Informe o {what}."));
    }
    if text.starts_with('-') {
        return Err(format!("O {what} não pode começar com \"-\"."));
    }
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!("O {what} não pode ter espaços nem quebras de linha."));
    }
    Ok(())
}

/// Nome do servidor (DNS), IPv4 ou IPv6. Sem `usuario@`, sem porta, sem caracteres de shell.
pub fn valid_host(host: &str) -> Result<(), String> {
    plain(host, "endereço do servidor")?;
    if host.len() > 253 {
        return Err("O endereço do servidor é longo demais.".into());
    }
    let ipv6 = host.contains(':');
    let ok = if ipv6 {
        host.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
    } else {
        host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
            && host.split('.').all(|label| !label.is_empty() && !label.starts_with('-') && label.len() <= 63)
    };
    if !ok {
        return Err("Endereço do servidor inválido: use só o nome (ex.: app.exemplo.com) ou o IP, sem usuário nem porta.".into());
    }
    Ok(())
}

pub fn valid_user(user: &str) -> Result<(), String> {
    plain(user, "usuário")?;
    if user.len() > 64 || !user.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-') {
        return Err("Usuário inválido: use letras, números, \".\", \"_\" ou \"-\".".into());
    }
    Ok(())
}

pub fn valid_port(port: i64) -> Result<u16, String> {
    u16::try_from(port).ok().filter(|p| *p > 0).ok_or_else(|| "Porta inválida (de 1 a 65535).".to_string())
}

/// Só o caminho do arquivo da chave: o app nunca lê nem guarda a chave em si.
pub fn valid_key_path(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Ok(());
    }
    plain(path, "caminho da chave")?;
    // O ssh expande `%x` e `~` nesse caminho; aqui ele vai como está.
    if path.contains('%') || path.starts_with('~') || path.contains('"') {
        return Err("O caminho da chave não pode ter \"%\", \"~\" nem aspas: use o caminho completo.".into());
    }
    let absolute = Path::new(path).is_absolute() || path.starts_with('/');
    if !absolute {
        return Err("Use o caminho completo do arquivo da chave.".into());
    }
    if path.ends_with(".pub") {
        return Err("Informe a chave privada (sem .pub). Ela não é lida pelo app: só o ssh usa.".into());
    }
    Ok(())
}

pub fn validate_target(t: &Target) -> Result<(), String> {
    valid_host(&t.host)?;
    valid_user(&t.user)?;
    valid_port(i64::from(t.port))?;
    valid_key_path(&t.key_path)
}

/// Nome de container do Docker.
pub fn valid_container(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    if !first_ok || name.len() > 128 || !chars.all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) {
        return Err(format!("Nome de container inválido: \"{}\".", cut(name, 60)));
    }
    Ok(())
}

/// Nome de projeto do compose (como o `docker compose -p` aceita).
pub fn valid_compose_project(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if !first_ok || name.len() > 64 || !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
        return Err(format!("Nome de projeto do compose inválido: \"{}\" (letras minúsculas, números, \"_\" e \"-\").", cut(name, 60)));
    }
    Ok(())
}

/// Unidade do systemd (`app.service`, `worker@1.service`).
pub fn valid_unit(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    if !first_ok || name.len() > 200 || !chars.all(|c| c.is_ascii_alphanumeric() || "@_.:-".contains(c)) {
        return Err(format!("Unidade do systemd inválida: \"{}\".", cut(name, 60)));
    }
    Ok(())
}

/// Caminho absoluto no servidor, normalizado: sem `.` nem `..`, sem caracteres de controle.
pub fn clean_remote_path(path: &str) -> Result<String, String> {
    let path = path.trim();
    if !path.starts_with('/') {
        return Err("Use um caminho completo no servidor, começando com \"/\".".into());
    }
    if path.len() > 1024 || path.chars().any(char::is_control) {
        return Err("Caminho inválido.".into());
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" => {}
            "." | ".." => return Err("O caminho não pode ter \".\" nem \"..\".".into()),
            p => parts.push(p),
        }
    }
    Ok(format!("/{}", parts.join("/")))
}

/// `realpath` portátil (GNU e busybox): sem opções, porque o do busybox não aceita `-e` nem `--`.
/// Sem `--`, cada caminho tem de ser absoluto (começar com `/`) para nunca virar opção.
pub fn realpath_args<'a>(paths: &[&'a str]) -> Result<Vec<&'a str>, String> {
    if paths.is_empty() || paths.iter().any(|p| !p.starts_with('/') || p.chars().any(char::is_control)) {
        return Err("Caminho inválido.".into());
    }
    let mut args = vec!["realpath"];
    args.extend_from_slice(paths);
    Ok(args)
}

/// `path` é `dir` ou está dentro dele (comparando pastas inteiras, não pedaços do nome).
pub fn inside(path: &str, dir: &str) -> bool {
    path == dir || path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
}

/// Pastas que nunca podem ser liberadas (ou largas demais para liberar inteiras).
pub fn valid_allowed_dir(dir: &str) -> Result<String, String> {
    let dir = clean_remote_path(dir)?;
    const TOO_WIDE: &[&str] = &["/", "/home", "/var", "/usr", "/opt", "/srv", "/bin", "/sbin", "/lib", "/lib64", "/tmp", "/mnt", "/media"];
    const NEVER: &[&str] = &["/etc", "/root", "/proc", "/sys", "/dev", "/boot", "/run", "/var/lib/docker"];
    if TOO_WIDE.contains(&dir.as_str()) {
        return Err(format!("\"{dir}\" é ampla demais: libere só a pasta do projeto ou dos logs."));
    }
    if NEVER.iter().any(|n| inside(&dir, n)) || secret_path(&dir) {
        return Err(format!("\"{dir}\" guarda configuração do sistema ou segredos e não pode ser liberada."));
    }
    Ok(dir)
}

/// Arquivos e pastas de segredo: nunca lidos, mesmo dentro de uma pasta liberada.
pub fn secret_path(path: &str) -> bool {
    const DIRS: &[&str] = &[".ssh", ".gnupg", ".aws", ".docker", ".kube", ".git", ".config", ".azure", ".password-store", "secrets"];
    const NAMES: &[&str] = &[
        "authorized_keys", "known_hosts", ".netrc", ".git-credentials", ".pgpass", ".my.cnf", "shadow", "gshadow",
        "master.key", ".htpasswd", "auth.json", ".npmrc", ".pypirc", "wp-config.php", "database.yml", "docker-compose.override.yml",
    ];
    const EXT: &[&str] = &[".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".kdbx", ".gpg", ".ppk", ".asc", ".enc", ".age"];
    const WORDS: &[&str] = &["secret", "credential", "password", "passwd", "token", "private", "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];
    let lower = path.to_lowercase();
    let mut parts = lower.split('/').filter(|p| !p.is_empty()).peekable();
    while let Some(part) = parts.next() {
        let last = parts.peek().is_none();
        if DIRS.contains(&part) {
            return true;
        }
        if last {
            return part.starts_with(".env")
                || NAMES.contains(&part)
                || EXT.iter().any(|e| part.ends_with(e))
                || WORDS.iter().any(|w| part.contains(w));
        }
    }
    false
}

// ---------------------------------------------------------------------------------------
// Comando remoto: uma lista fixa de argumentos, cada um entre aspas simples.

pub fn quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', r"'\''"))
}

pub fn remote_command(args: &[&str]) -> String {
    args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------------------------------
// Saída: dado não confiável.

/// Tira sequências de escape de terminal (CSI, OSC...), caracteres de controle e de direção de texto.
pub fn sanitize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for n in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    chars.next();
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' {
                            break;
                        }
                        if n == '\u{1b}' {
                            if chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            },
            '\n' | '\t' => out.push(c),
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

pub fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut s: String = text.chars().take(max).collect();
    s.push('…');
    s
}

// ---------------------------------------------------------------------------------------
// Erros em português, sem jargão.

pub const KEY_CHANGED: &str = "A CHAVE DO SERVIDOR MUDOU desde que você a confirmou. Isso pode ser uma reinstalação do servidor ou alguém se passando por ele. O SheepDesk recusou a conexão e não aceita a chave nova sozinho: confirme com quem administra o servidor antes de esquecer a chave antiga e testar de novo.";

/// Traduz o que o ssh (ou o comando remoto) escreveu em uma frase clara.
pub fn friendly(raw: &str, port: u16) -> String {
    let clean = sanitize(raw);
    let l = clean.to_lowercase();
    let has = |s: &str| l.contains(s);
    let msg: String = if has("remote host identification has changed") || (has("host key for") && has("has changed")) {
        KEY_CHANGED.into()
    } else if has("host key is known") || has("host key verification failed") {
        "Este servidor ainda não foi confirmado. Use \"Testar conexão\" e confira a impressão digital antes de continuar.".into()
    } else if has("connection refused") {
        format!("O servidor recusou a conexão na porta {port}. Confira o endereço, a porta e se o SSH está rodando nele.")
    } else if has("could not resolve hostname") || has("name or service not known") || has("nodename nor servname") || has("temporary failure in name resolution") {
        "Não foi possível encontrar esse endereço (nome não encontrado). Confira o endereço do servidor.".into()
    } else if has("no route to host") || has("network is unreachable") || has("host is unreachable") {
        "Sem rota até o servidor: a rede não chega nele (VPN desligada, firewall ou endereço errado).".into()
    } else if has("timed out") || has("timeout") {
        "Tempo esgotado: o servidor não respondeu a tempo.".into()
    } else if has("too many authentication failures") {
        "O servidor recusou depois de várias chaves tentadas. Informe o caminho da chave certa no cadastro.".into()
    } else if has("permission denied (publickey") || has("permission denied (") {
        "Permissão negada: o servidor não aceitou a sua chave para esse usuário. Confira o usuário, se a chave está carregada no ssh-agent (ssh-add -l) ou o caminho da chave, e se a chave pública foi autorizada no servidor.".into()
    } else if has("load key") || has("no such identity") || has("bad permissions") || has("unprotected private key") {
        "Não foi possível usar o arquivo da chave informado (não existe ou está com permissões abertas demais).".into()
    } else if has("connection closed by") || has("connection reset") || has("kex_exchange_identification") || has("broken pipe") {
        "O servidor encerrou a conexão antes de completar (limite de conexões, firewall ou SSH bloqueado).".into()
    } else if has("a password is required") || has("a terminal is required") || (has("sudo:") && has("password")) {
        "O sudo pediu senha: a regra do sudoers do roteiro (só docker ps e docker logs) não está ativa para este usuário.".into()
    } else if has("permission denied") && has("docker") {
        "Sem permissão para o Docker. Siga o roteiro: regra do sudoers só para docker ps e docker logs (e ligue \"Docker via sudo\"); nunca o grupo docker.".into()
    } else if has("no such container") {
        "Esse container não existe no servidor (ou está com outro nome).".into()
    } else if has("permission denied") {
        "Permissão negada no servidor: o usuário não pode ler isso. Libere a leitura como no roteiro.".into()
    } else if has("no such file or directory") {
        "Não encontrado no servidor (arquivo, pasta ou programa).".into()
    } else if has("command not found") || has(": not found") {
        "Um programa necessário não está instalado no servidor.".into()
    } else if has("unknown option") || has("bad configuration option") || has("unsupported option") {
        "A versão do ssh deste computador é antiga demais para as opções de segurança do SheepDesk.".into()
    } else {
        "A operação no servidor falhou.".into()
    };
    let detail: Vec<&str> = clean.lines().map(str::trim).filter(|x| !x.is_empty() && !x.starts_with("@@@")).collect();
    if detail.is_empty() {
        return msg;
    }
    let tail = detail[detail.len().saturating_sub(3)..].join(" · ");
    format!("{msg}{DETAIL}{}", cut(&crate::remote::redact(&tail), 400))
}

// ---------------------------------------------------------------------------------------
// Chaves do servidor e impressão digital.

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct HostKey {
    pub kind: String,
    #[serde(skip)]
    pub blob: String,
    pub fingerprint: String,
}

const KEY_TYPES: &[&str] = &[
    "ssh-ed25519", "ecdsa-sha2-nistp256", "ecdsa-sha2-nistp384", "ecdsa-sha2-nistp521", "ssh-rsa",
    "sk-ssh-ed25519@openssh.com", "sk-ecdsa-sha2-nistp256@openssh.com",
];

fn b64_std(bytes: &[u8]) -> String {
    crate::webpush::b64url(bytes).replace('-', "+").replace('_', "/")
}

/// `SHA256:...`, como o `ssh-keygen -lf` mostra.
pub fn fingerprint(blob_b64: &str) -> Result<String, String> {
    let blob = crate::webpush::b64url_decode(blob_b64)?;
    Ok(format!("SHA256:{}", b64_std(&Sha256::digest(&blob))))
}

/// Uma linha de `known_hosts`/`ssh-keyscan` ("host tipo base64"), conferida por inteiro.
pub fn parse_key_line(line: &str) -> Option<HostKey> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut fields = line.split_whitespace();
    let (_host, kind, blob) = (fields.next()?, fields.next()?, fields.next()?);
    if !KEY_TYPES.contains(&kind) || blob.len() > 4096 || !blob.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)) {
        return None;
    }
    // O próprio blob diz o tipo: os 4 primeiros bytes são o tamanho do nome.
    let raw = crate::webpush::b64url_decode(blob).ok()?;
    let len = u32::from_be_bytes(raw.get(..4)?.try_into().ok()?) as usize;
    if raw.get(4..4 + len)? != kind.as_bytes() {
        return None;
    }
    Some(HostKey { kind: kind.to_string(), blob: blob.to_string(), fingerprint: fingerprint(blob).ok()? })
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Scan {
    /// "novo" (nunca confirmado), "igual" (bate com o confirmado) ou "mudou".
    pub status: String,
    pub keys: Vec<HostKey>,
}

/// Compara o que o servidor mostrou agora com o que foi confirmado antes.
pub fn compare(known: &[HostKey], scanned: &[HostKey]) -> &'static str {
    if known.is_empty() {
        return "novo";
    }
    let changed_type = known.iter().any(|k| scanned.iter().any(|s| s.kind == k.kind && s.blob != k.blob));
    let any_match = known.iter().any(|k| scanned.iter().any(|s| s.kind == k.kind && s.blob == k.blob));
    if changed_type || !any_match { "mudou" } else { "igual" }
}

// ---------------------------------------------------------------------------------------
// Execução com limites.

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub timeout: Duration,
    pub max_bytes: usize,
}

#[derive(Debug, Default)]
pub struct Captured {
    pub stdout: String,
    pub stderr: String,
    pub code: Option<i32>,
    /// A saída passou do teto e foi cortada.
    pub truncated: bool,
    /// Os bytes de `stdout` como vieram (para detectar arquivo binário: NUL e UTF-8 inválido).
    pub raw: Vec<u8>,
}

impl Captured {
    /// O código 255 é do próprio ssh (não conectou); os outros são do comando remoto.
    pub fn ssh_failed(&self) -> bool {
        self.code == Some(255)
    }
    pub fn bytes(&self) -> usize {
        self.stdout.len() + self.stderr.len()
    }
}

/// Estado compartilhado: geração (muda em "Desconectar tudo"), limite por minuto e chaves vistas no teste.
#[derive(Default)]
pub struct Shared {
    generation: AtomicU64,
    rate: Mutex<HashMap<i64, VecDeque<Instant>>>,
    pending: Mutex<HashMap<i64, Vec<HostKey>>>,
}

static SHARED: LazyLock<Arc<Shared>> = LazyLock::new(Default::default);

pub struct Ssh {
    pub ssh: String,
    pub keyscan: String,
    /// Pasta do app para o SSH: known_hosts, config vazia, marca de bloqueio.
    pub dir: PathBuf,
    /// Onde ficam os sockets do ControlMaster. `None`: sem reaproveitar conexão (Windows ou pasta insegura).
    pub control_dir: Option<PathBuf>,
    pub shared: Arc<Shared>,
}

fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    use std::io::Write;
    options
        .open(&tmp)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .and_then(|_| std::fs::rename(&tmp, path))
        .map_err(|e| format!("Não foi possível gravar {}: {e}", path.display()))
}

/// Pasta curta e só do usuário para os sockets (o caminho de um socket tem limite de ~100 bytes).
#[cfg(unix)]
fn control_dir_for(data_dir: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    // O ssh acrescenta ~17 caracteres ao criar o socket; o nome é "cm-<id>-<hash>".
    let fits = |d: &Path| d.as_os_str().len() + 48 < 100;
    let owner = std::fs::metadata(data_dir).ok()?.uid();
    let safe = |d: &Path| {
        std::fs::symlink_metadata(d).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink() && m.uid() == owner && m.mode() & 0o077 == 0)
    };
    let mut candidates = Vec::new();
    if let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").filter(|r| !r.is_empty()) {
        candidates.push(PathBuf::from(run).join("sheepdesk-ssh"));
    }
    candidates.push(data_dir.join("ssh").join("cm"));
    candidates.push(PathBuf::from(format!("/tmp/sheepdesk-ssh-{owner}")));
    for dir in candidates.into_iter().filter(|d| fits(d)) {
        if !dir.exists() {
            let _ = std::fs::DirBuilder::new().recursive(false).mode(0o700).create(&dir);
            if !dir.exists() {
                let _ = private_dir(&dir);
            }
        }
        if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink()) {
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        if safe(&dir) {
            return Some(dir);
        }
    }
    None
}

#[cfg(not(unix))]
fn control_dir_for(_data_dir: &Path) -> Option<PathBuf> {
    // O OpenSSH do Windows não tem ControlMaster.
    None
}

/// Valor de `-o Opcao=valor` com um caminho: `%` escapado, aspas se houver espaço.
fn option_path(path: &Path) -> Result<String, String> {
    let text = path.to_string_lossy().replace('\\', "/");
    if text.contains('"') || text.chars().any(char::is_control) {
        return Err("Caminho da pasta do app inválido para o ssh.".into());
    }
    let text = text.replace('%', "%%");
    Ok(if text.contains(char::is_whitespace) { format!("\"{text}\"") } else { text })
}

impl Ssh {
    pub fn for_app(data_dir: &Path) -> Ssh {
        Ssh {
            ssh: "ssh".into(),
            keyscan: "ssh-keyscan".into(),
            dir: data_dir.join("ssh"),
            control_dir: control_dir_for(data_dir),
            shared: SHARED.clone(),
        }
    }

    fn prepare(&self) -> Result<(), String> {
        private_dir(&self.dir).map_err(|e| format!("Não foi possível preparar a pasta do SSH: {e}"))?;
        // Configuração vazia: nada do ~/.ssh/config nem do /etc/ssh/ssh_config entra.
        let config = self.config_file();
        if !config.exists() {
            write_private(&config, "")?;
        }
        if !self.known_hosts().exists() {
            write_private(&self.known_hosts(), "")?;
        }
        Ok(())
    }

    pub fn known_hosts(&self) -> PathBuf {
        self.dir.join("known_hosts")
    }

    fn config_file(&self) -> PathBuf {
        self.dir.join("config")
    }

    fn blocked_file(&self) -> PathBuf {
        self.dir.join("bloqueado")
    }

    pub fn alias(id: i64) -> String {
        format!("sheepdesk-{id}")
    }

    /// O socket muda junto com host, porta, usuário e chave: editar o servidor nunca reaproveita a conexão antiga.
    pub fn control_path(&self, t: &Target) -> Option<PathBuf> {
        let dir = self.control_dir.as_ref()?;
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in format!("{}\0{}\0{}\0{}", t.host, t.port, t.user, t.key_path).bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
        Some(dir.join(format!("cm-{}-{:08x}", t.id, h as u32)))
    }

    /// Os argumentos do ssh até o destino (inclusive), sem o comando remoto.
    pub fn args(&self, t: &Target) -> Result<Vec<String>, String> {
        validate_target(t)?;
        let known = option_path(&self.known_hosts())?;
        let mut a: Vec<String> = vec!["-F".into(), self.config_file().to_string_lossy().into_owned()];
        // Sem TTY, sem agente, sem X11, sem delegar credenciais GSSAPI.
        a.extend(["-T", "-a", "-x", "-k"].map(String::from));
        let options = [
            "BatchMode=yes".to_string(),
            "StrictHostKeyChecking=yes".to_string(),
            format!("UserKnownHostsFile={known}"),
            format!("GlobalKnownHostsFile={known}"),
            format!("HostKeyAlias={}", Self::alias(t.id)),
            "UpdateHostKeys=no".into(),
            "CheckHostIP=no".into(),
            "ConnectTimeout=10".into(),
            "ServerAliveInterval=15".into(),
            "ServerAliveCountMax=3".into(),
            "ForwardAgent=no".into(),
            "ForwardX11=no".into(),
            "ClearAllForwardings=yes".into(),
            "PermitLocalCommand=no".into(),
            "ProxyCommand=none".into(),
            "PasswordAuthentication=no".into(),
            "KbdInteractiveAuthentication=no".into(),
            "RequestTTY=no".into(),
            "LogLevel=ERROR".into(),
        ];
        for o in options {
            a.push("-o".into());
            a.push(o);
        }
        if !t.key_path.is_empty() {
            a.extend(["-o".into(), "IdentitiesOnly=yes".into(), "-i".into(), t.key_path.clone()]);
        }
        if let Some(path) = self.control_path(t) {
            a.extend([
                "-o".into(),
                "ControlMaster=auto".into(),
                "-o".into(),
                format!("ControlPath={}", option_path(&path)?),
                "-o".into(),
                "ControlPersist=120".into(),
            ]);
        }
        a.extend(["-p".into(), t.port.to_string(), "-l".into(), t.user.clone(), "--".into(), t.host.clone()]);
        Ok(a)
    }

    pub fn blocked(&self) -> bool {
        self.blocked_file().exists()
    }

    fn refuse_if_blocked(&self) -> Result<(), String> {
        if self.blocked() {
            return Err("As conexões com servidores estão bloqueadas (\"Desconectar tudo\"). Religue para voltar a consultar.".into());
        }
        Ok(())
    }

    /// Conta uma operação; recusa se o servidor já teve muitas no último minuto.
    pub fn take_rate(&self, id: i64) -> Result<(), String> {
        let mut all = self.shared.rate.lock().unwrap_or_else(|e| e.into_inner());
        let window = all.entry(id).or_default();
        let now = Instant::now();
        while window.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60)) {
            window.pop_front();
        }
        if window.len() >= RATE_PER_MINUTE {
            return Err(format!("Muitas consultas a este servidor no último minuto (limite de {RATE_PER_MINUTE}). Espere um pouco."));
        }
        window.push_back(now);
        Ok(())
    }

    /// Roda um comando remoto fixo. Nunca recebe texto livre: `args` vira argumentos escapados.
    pub fn exec(&self, t: &Target, args: &[&str], limits: Limits) -> Result<Captured, String> {
        self.exec_input(t, args, None, limits)
    }

    /// Como `exec`, mas escreve `input` na entrada padrão do comando remoto (pelo canal cifrado do
    /// ssh). Usado para o que não pode aparecer em argv nem no `ps`: a senha do banco e o texto da
    /// consulta.
    pub fn exec_input(&self, t: &Target, args: &[&str], input: Option<Vec<u8>>, limits: Limits) -> Result<Captured, String> {
        self.refuse_if_blocked()?;
        self.prepare()?;
        if !t.key_path.is_empty() && !Path::new(&t.key_path).is_file() {
            return Err("O arquivo da chave informado no cadastro não existe neste computador.".into());
        }
        let mut argv = self.args(t)?;
        argv.push(remote_command(args));
        let mut cmd = crate::runner::command(&self.ssh);
        cmd.args(&argv);
        let out = self.run_with(cmd, limits, input)?;
        if out.ssh_failed() {
            return Err(friendly(&out.stderr, t.port));
        }
        Ok(out)
    }

    /// Roda com tempo limite, teto de bytes e cancelamento por "Desconectar tudo".
    pub fn run(&self, cmd: Command, limits: Limits) -> Result<Captured, String> {
        self.run_with(cmd, limits, None)
    }

    fn run_with(&self, mut cmd: Command, limits: Limits, input: Option<Vec<u8>>) -> Result<Captured, String> {
        let generation = self.shared.generation.load(Ordering::SeqCst);
        let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
        cmd.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "O programa ssh não foi encontrado neste computador. Instale o cliente OpenSSH.".to_string()
            } else {
                format!("Não foi possível iniciar o ssh: {e}")
            }
        })?;
        if let (Some(data), Some(mut pipe)) = (input, child.stdin.take()) {
            // Numa thread: se o outro lado não ler, o tempo limite ainda vale.
            std::thread::spawn(move || {
                use std::io::Write;
                let _ = pipe.write_all(&data);
                // Fecha a entrada (fim do arquivo) ao sair do escopo.
            });
        }
        let total = Arc::new(AtomicUsize::new(0));
        let over = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicUsize::new(0));
        let read = |pipe: Option<Box<dyn Read + Send>>| {
            let buf = Arc::new(Mutex::new(Vec::new()));
            let (b, total, over, done, max) = (buf.clone(), total.clone(), over.clone(), done.clone(), limits.max_bytes);
            std::thread::spawn(move || {
                if let Some(mut pipe) = pipe {
                    let mut chunk = [0u8; 16 * 1024];
                    while let Ok(n) = pipe.read(&mut chunk) {
                        if n == 0 {
                            break;
                        }
                        let room = max.saturating_sub(total.fetch_add(n, Ordering::SeqCst));
                        b.lock().unwrap().extend_from_slice(&chunk[..n.min(room)]);
                        if n > room {
                            over.store(true, Ordering::SeqCst);
                            break;
                        }
                    }
                }
                done.fetch_add(1, Ordering::SeqCst);
            });
            buf
        };
        let out = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
        let err = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
        let started = Instant::now();
        let mut truncated = false;
        let code = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) => {}
                Err(e) => return Err(format!("Falha ao acompanhar o ssh: {e}")),
            }
            if self.shared.generation.load(Ordering::SeqCst) != generation {
                crate::ai::kill(&mut child);
                return Err("Interrompido: \"Desconectar tudo\" fechou as conexões.".into());
            }
            if started.elapsed() > limits.timeout {
                crate::ai::kill(&mut child);
                return Err(format!("Tempo esgotado: o servidor não respondeu em {} s.", limits.timeout.as_secs()));
            }
            if over.load(Ordering::SeqCst) {
                crate::ai::kill(&mut child);
                truncated = true;
                break None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        // Um processo em segundo plano (o ControlMaster) pode segurar os pipes: não espera por ele.
        let waited = Instant::now();
        while done.load(Ordering::SeqCst) < 2 && waited.elapsed() < Duration::from_millis(1500) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let take = |b: &Arc<Mutex<Vec<u8>>>| String::from_utf8_lossy(&b.lock().unwrap()).into_owned();
        let raw = out.lock().unwrap().clone();
        Ok(Captured { stdout: take(&out), stderr: take(&err), code, truncated: truncated || over.load(Ordering::SeqCst), raw })
    }

    /// As chaves que o app já confirmou para este servidor.
    pub fn known_keys(&self, id: i64) -> Vec<HostKey> {
        let alias = Self::alias(id);
        std::fs::read_to_string(self.known_hosts())
            .unwrap_or_default()
            .lines()
            .filter(|l| l.split_whitespace().next() == Some(alias.as_str()))
            .filter_map(parse_key_line)
            .collect()
    }

    /// Pede as chaves ao servidor (sem logar) e guarda o que viu, para o usuário confirmar.
    pub fn scan(&self, t: &Target) -> Result<Scan, String> {
        self.refuse_if_blocked()?;
        validate_target(t)?;
        let port = t.port.to_string();
        let mut cmd = crate::runner::command(&self.keyscan);
        cmd.args(["-T", "10", "-p", &port, "-t", "ed25519,ecdsa,rsa", "--", &t.host]);
        let out = self.run(cmd, Limits { timeout: Duration::from_secs(25), max_bytes: 64 * 1024 })?;
        let mut keys: Vec<HostKey> = out.stdout.lines().filter_map(parse_key_line).collect();
        keys.dedup_by(|a, b| a.kind == b.kind && a.blob == b.blob);
        if keys.is_empty() {
            let why = if out.stderr.trim().is_empty() { "timed out".to_string() } else { out.stderr };
            return Err(format!("Não foi possível obter a chave do servidor. {}", friendly(&why, t.port)));
        }
        let status = compare(&self.known_keys(t.id), &keys).to_string();
        self.shared.pending.lock().unwrap().insert(t.id, keys.clone());
        Ok(Scan { status, keys })
    }

    /// Grava no known_hosts do app as chaves que o usuário confirmou (as mesmas do último teste).
    pub fn trust(&self, id: i64, fingerprints: &[String]) -> Result<Vec<HostKey>, String> {
        self.prepare()?;
        let pending = self.shared.pending.lock().unwrap().get(&id).cloned();
        let Some(keys) = pending else {
            return Err("Teste a conexão primeiro para ver a impressão digital.".into());
        };
        let mut seen: Vec<&str> = keys.iter().map(|k| k.fingerprint.as_str()).collect();
        let mut confirmed: Vec<&str> = fingerprints.iter().map(String::as_str).collect();
        seen.sort_unstable();
        confirmed.sort_unstable();
        if seen != confirmed {
            return Err("A impressão digital confirmada não é a do último teste. Teste a conexão de novo.".into());
        }
        let known = self.known_keys(id);
        if compare(&known, &keys) == "mudou" {
            return Err(KEY_CHANGED.into());
        }
        let alias = Self::alias(id);
        let mut text: String = self.other_lines(id);
        for k in &keys {
            text.push_str(&format!("{alias} {} {}\n", k.kind, k.blob));
        }
        write_private(&self.known_hosts(), &text)?;
        self.shared.pending.lock().unwrap().remove(&id);
        Ok(keys)
    }

    fn other_lines(&self, id: i64) -> String {
        let alias = Self::alias(id);
        std::fs::read_to_string(self.known_hosts())
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.trim().is_empty() && l.split_whitespace().next() != Some(alias.as_str()))
            .map(|l| format!("{l}\n"))
            .collect()
    }

    /// Esquece a chave confirmada (decisão explícita do usuário, nunca automática).
    pub fn forget(&self, id: i64) -> Result<(), String> {
        self.shared.pending.lock().unwrap().remove(&id);
        if !self.known_hosts().exists() {
            return Ok(());
        }
        write_private(&self.known_hosts(), &self.other_lines(id))
    }

    /// Há uma conexão aberta (ControlMaster) para este servidor?
    pub fn connected(&self, t: &Target) -> bool {
        self.control_path(t).is_some_and(|p| p.exists())
    }

    /// Fecha a conexão reaproveitada deste servidor, se houver.
    pub fn close(&self, t: &Target) {
        let Some(path) = self.control_path(t).filter(|p| p.exists()) else { return };
        if let (Ok(cp), Ok(())) = (option_path(&path), validate_target(t)) {
            let mut cmd = crate::runner::command(&self.ssh);
            cmd.args(["-F", &self.config_file().to_string_lossy(), "-o", &format!("ControlPath={cp}"), "-O", "exit", "--", &t.host]);
            let _ = self.run(cmd, Limits { timeout: Duration::from_secs(5), max_bytes: 16 * 1024 });
        }
        let _ = std::fs::remove_file(&path);
    }

    /// "Desconectar tudo": interrompe o que estiver rodando, fecha as conexões e bloqueia novas.
    pub fn disconnect_all(&self, targets: &[Target]) -> Result<(), String> {
        let _ = private_dir(&self.dir);
        write_private(&self.blocked_file(), "bloqueado pelo usuário\n")?;
        self.shared.generation.fetch_add(1, Ordering::SeqCst);
        for t in targets {
            self.close(t);
        }
        // Sockets que sobraram (de servidores apagados ou editados).
        if let Some(dir) = &self.control_dir {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if entry.file_name().to_string_lossy().starts_with("cm-") {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        Ok(())
    }

    pub fn unblock(&self) -> Result<(), String> {
        match std::fs::remove_file(self.blocked_file()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Ao sair do app: fecha as conexões reaproveitadas, sem bloquear.
    pub fn close_all(&self, targets: &[Target]) {
        for t in targets {
            self.close(t);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Chave ed25519 de teste (gerada só para isto) e a impressão digital que o `ssh-keygen -lf` mostra.
    pub const KEY_A: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIDRaMdb40cNGjdegMxwKO95mdipA4dZNeFmAwXe6TMcs";
    pub const KEY_B: &str = "AAAAC3NzaC1lZDI1NTE5AAAAICbgeiwGhMNCGTktvFPAsPbg8ZkzCwm0dX5HbiE3XhTa";

    pub fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sheepdesk-ssh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Um `ssh` falso: anota os argumentos (um por linha) e roda o `corpo` (sh).
    #[cfg(unix)]
    pub fn fake(dir: &Path, name: &str, body: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        let log = dir.join(format!("{name}.args"));
        std::fs::write(&path, format!("#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done >> '{}'\necho '---' >> '{}'\n{body}\n", log.display(), log.display())).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.to_string_lossy().into_owned()
    }

    pub fn ssh_in(dir: &Path, ssh: &str, keyscan: &str, control: bool) -> Ssh {
        Ssh {
            ssh: ssh.into(),
            keyscan: keyscan.into(),
            dir: dir.join("app-ssh"),
            control_dir: control.then(|| {
                let d = dir.join("cm");
                private_dir(&d).unwrap();
                d
            }),
            shared: Arc::new(Shared::default()),
        }
    }

    pub fn target(id: i64) -> Target {
        Target { id, host: "app.exemplo.com".into(), port: 2222, user: "sheepdesk-ro".into(), key_path: String::new() }
    }

    #[test]
    fn recusa_host_usuario_porta_e_chave_hostis() {
        for bad in ["-oProxyCommand=sh", "-o", "a b", "a\nb", "host;rm", "$(id)", "user@host", "host:22", "a..b", "", "`x`", "-", ".a"] {
            assert!(valid_host(bad).is_err(), "host {bad:?}");
        }
        for ok in ["app.exemplo.com", "10.0.0.5", "::1", "fe80::1", "srv-01"] {
            assert!(valid_host(ok).is_ok(), "host {ok:?}");
        }
        for bad in ["-l", "root x", "a\nb", "a;b", "$(id)", "", "ü"] {
            assert!(valid_user(bad).is_err(), "user {bad:?}");
        }
        assert!(valid_user("sheepdesk-ro").is_ok());
        assert!(valid_port(0).is_err() && valid_port(70000).is_err() && valid_port(-1).is_err());
        assert_eq!(valid_port(22), Ok(22));
        for bad in ["-i/x", "relativo/id", "/a b/id", "/a/%d/id", "~/.ssh/id", "/x/id\n", "/x/id.pub", "/a\"b"] {
            assert!(valid_key_path(bad).is_err(), "key {bad:?}");
        }
        assert!(valid_key_path("").is_ok() && valid_key_path("/home/a/.ssh/id_ed25519").is_ok());
    }

    #[test]
    fn recusa_nomes_hostis_de_container_unidade_e_projeto() {
        for bad in ["a;rm -rf /", "$(id)", "`id`", "-f", "a b", "a\nb", "a|b", "../x", ""] {
            assert!(valid_container(bad).is_err(), "container {bad:?}");
            assert!(valid_unit(bad).is_err(), "unit {bad:?}");
            assert!(valid_compose_project(bad).is_err(), "compose {bad:?}");
        }
        assert!(valid_unit("app server.service").is_err());
        assert!(valid_container("loja-web-1").is_ok() && valid_container("loja_web.1").is_ok());
        assert!(valid_unit("worker@1.service").is_ok() && valid_unit("nginx").is_ok());
        assert!(valid_compose_project("loja").is_ok() && valid_compose_project("Loja").is_err());
    }

    #[test]
    fn caminhos_remotos_sem_ponto_ponto_e_dentro_das_pastas() {
        assert_eq!(clean_remote_path("/srv//app/logs/").unwrap(), "/srv/app/logs");
        for bad in ["srv/app", "/srv/../etc/passwd", "/srv/./x", "../x", "/a\nb", "~/x", ""] {
            assert!(clean_remote_path(bad).is_err(), "{bad:?}");
        }
        assert!(inside("/srv/app/logs/x.log", "/srv/app"));
        assert!(inside("/srv/app", "/srv/app"));
        assert!(!inside("/srv/application/x", "/srv/app"));
        for bad in ["/", "/etc", "/etc/nginx", "/root/x", "/proc/1", "/home", "/var", "/srv/app/.ssh", "/var/lib/docker/x"] {
            assert!(valid_allowed_dir(bad).is_err(), "{bad:?}");
        }
        assert_eq!(valid_allowed_dir("/var/log/app/").unwrap(), "/var/log/app");
        for secret in [
            "/srv/app/.env", "/srv/app/.env.production", "/srv/app/storage/oauth-private.key", "/srv/app/id_ed25519",
            "/srv/app/.ssh/config", "/srv/app/config/credentials.json", "/srv/app/.git/config", "/srv/app/cert.pem",
            "/srv/app/secrets/x.log", "/srv/app/storage/token-cache.log",
        ] {
            assert!(secret_path(secret), "{secret}");
        }
        assert!(!secret_path("/srv/app/storage/logs/laravel.log"));
        assert!(!secret_path("/var/log/nginx/access.log"));
    }

    #[test]
    fn realpath_sem_opcoes_e_so_caminho_absoluto() {
        assert_eq!(realpath_args(&["/a b/x.log", "/a b"]).unwrap(), vec!["realpath", "/a b/x.log", "/a b"]);
        for bad in [&["-e"][..], &["--"], &["relativo"], &["/x\n-e"], &[]] {
            assert!(realpath_args(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn comando_remoto_sempre_escapado() {
        assert_eq!(quote("a'b"), r"'a'\''b'");
        let cmd = remote_command(&["docker", "logs", "--", "$(rm -rf /); `id` | x"]);
        assert_eq!(cmd, "'docker' 'logs' '--' '$(rm -rf /); `id` | x'");
        // O shell do servidor vê exatamente os argumentos (conferido com o sh local).
        let out = std::process::Command::new("sh")
            .args(["-c", &format!("for a in {}; do printf '[%s]' \"$a\"; done", remote_command(&["a b", "it's", "$(id)", "x\ny"]))])
            .output();
        if let Ok(out) = out {
            assert_eq!(String::from_utf8_lossy(&out.stdout), "[a b][it's][$(id)][x\ny]");
        }
    }

    #[test]
    fn argumentos_do_ssh_seguros() {
        let dir = temp("args");
        let ssh = ssh_in(&dir, "ssh", "ssh-keyscan", true);
        let mut t = target(7);
        t.key_path = "/home/a/.ssh/id_ed25519".into();
        let a = ssh.args(&t).unwrap();
        let joined = a.join(" ");
        for needed in [
            "-T", "-a", "-x", "BatchMode=yes", "StrictHostKeyChecking=yes", "HostKeyAlias=sheepdesk-7", "ForwardAgent=no",
            "ClearAllForwardings=yes", "PermitLocalCommand=no", "ProxyCommand=none", "ControlMaster=auto", "ControlPersist=120",
            "ConnectTimeout=10", "ServerAliveInterval=15", "IdentitiesOnly=yes", "UpdateHostKeys=no",
        ] {
            assert!(a.iter().any(|x| x == needed || x.ends_with(needed)), "falta {needed}: {joined}");
        }
        assert_eq!(a[0], "-F");
        assert!(a[1].ends_with("config"));
        // Destino por último, depois de "--"; usuário e porta separados.
        assert_eq!(&a[a.len() - 2..], ["--", "app.exemplo.com"]);
        assert!(joined.contains("-p 2222 -l sheepdesk-ro"));
        assert!(joined.contains(&format!("UserKnownHostsFile={}", dir.join("app-ssh/known_hosts").display())));
        // Hostil nunca chega a virar argumento.
        let mut bad = target(7);
        bad.host = "-oProxyCommand=touch /tmp/x".into();
        assert!(ssh.args(&bad).is_err());
        bad = target(7);
        bad.user = "a\nProxyCommand x".into();
        assert!(ssh.args(&bad).is_err());
        // Sem pasta de sockets segura, sem ControlMaster.
        let plain = ssh_in(&dir, "ssh", "ssh-keyscan", false);
        assert!(!plain.args(&target(7)).unwrap().iter().any(|x| x.contains("Control")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn caminho_com_espaco_e_percent_nas_opcoes() {
        assert_eq!(option_path(Path::new("/a/b c/kh")).unwrap(), "\"/a/b c/kh\"");
        assert_eq!(option_path(Path::new("/a/100%/kh")).unwrap(), "/a/100%%/kh");
        assert!(option_path(Path::new("/a/\"x")).is_err());
    }

    #[test]
    fn limpa_escapes_de_terminal() {
        let hostile = "ok \u{1b}[31mvermelho\u{1b}[0m \u{1b}]0;titulo\u{7}fim \u{1b}]8;;http://x\u{1b}\\link\r\n\u{202e}inv\u{9b}x\u{0}";
        assert_eq!(sanitize(hostile), "ok vermelho fim link\ninvx");
        assert_eq!(sanitize("a\tb\nc"), "a\tb\nc");
    }

    #[test]
    fn traduz_os_erros_comuns() {
        let cases = [
            ("ssh: connect to host x port 22: Connection refused", "recusou"),
            ("@@@@@@@@\n@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\nHost key verification failed.", "MUDOU"),
            ("No ED25519 host key is known for sheepdesk-3 and you have requested strict checking.\nHost key verification failed.", "ainda não foi confirmado"),
            ("ssh: connect to host x port 22: No route to host", "Sem rota"),
            ("ssh: connect to host x port 22: Connection timed out", "Tempo esgotado"),
            ("sheepdesk-ro@x: Permission denied (publickey).", "Permissão negada"),
            ("ssh: Could not resolve hostname x: Name or service not known", "nome não encontrado"),
            ("permission denied while trying to connect to the Docker daemon socket", "Docker"),
            ("sudo: a password is required", "sudo pediu senha"),
        ];
        for (raw, word) in cases {
            let msg = friendly(raw, 22);
            assert!(msg.contains(word), "{raw} -> {msg}");
            assert!(!msg.starts_with("ssh:"));
        }
        // O detalhe técnico vem separado e sem segredo.
        assert!(friendly("x: Permission denied (publickey) password=hunter2", 22).contains("[oculto]"));
    }

    #[test]
    fn impressao_digital_e_linhas_de_chave() {
        let k = parse_key_line(&format!("[app]:2222 ssh-ed25519 {KEY_A}")).unwrap();
        assert_eq!(k.kind, "ssh-ed25519");
        assert_eq!(k.fingerprint, "SHA256:IOeIA/WwC/pGE1Z+Ohb+195+PWgctKd6g7fYrx4Eo2s");
        assert_eq!(parse_key_line(&format!("x ssh-ed25519 {KEY_B}")).unwrap().fingerprint, "SHA256:vPU8My/C0xPcDP6lw7fPCJkoWFshdjYoOCNKwyaf3p0");
        // Tipo que não bate com o blob, base64 com lixo, comentários.
        assert!(parse_key_line(&format!("x ssh-rsa {KEY_A}")).is_none());
        assert!(parse_key_line("x ssh-ed25519 AAAA$(id)").is_none());
        assert!(parse_key_line("# app:22 SSH-2.0-OpenSSH").is_none());
        let a = parse_key_line(&format!("x ssh-ed25519 {KEY_A}")).unwrap();
        let b = parse_key_line(&format!("x ssh-ed25519 {KEY_B}")).unwrap();
        assert_eq!(compare(&[], std::slice::from_ref(&a)), "novo");
        assert_eq!(compare(std::slice::from_ref(&a), std::slice::from_ref(&a)), "igual");
        assert_eq!(compare(std::slice::from_ref(&a), std::slice::from_ref(&b)), "mudou");
    }

    #[cfg(unix)]
    #[test]
    fn confirma_impressao_digital_e_recusa_chave_que_mudou() {
        let dir = temp("trust");
        let key = dir.join("chave");
        std::fs::write(&key, KEY_A).unwrap();
        let keyscan = fake(&dir, "keyscan", &format!("echo \"[app.exemplo.com]:2222 ssh-ed25519 $(cat '{}')\"", key.display()));
        let ssh = ssh_in(&dir, "ssh", &keyscan, false);
        let t = target(3);
        // Sem teste, não confirma nada.
        assert!(ssh.trust(3, &["SHA256:x".into()]).is_err());
        let scan = ssh.scan(&t).unwrap();
        assert_eq!(scan.status, "novo");
        let fp = scan.keys[0].fingerprint.clone();
        // Confirmar outra impressão digital não grava.
        assert!(ssh.trust(3, &["SHA256:outra".into()]).is_err());
        assert!(ssh.known_keys(3).is_empty());
        ssh.trust(3, std::slice::from_ref(&fp)).unwrap();
        let text = std::fs::read_to_string(ssh.known_hosts()).unwrap();
        assert_eq!(text, format!("sheepdesk-3 ssh-ed25519 {KEY_A}\n"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(ssh.known_hosts()).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(&ssh.dir).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert_eq!(ssh.scan(&t).unwrap().status, "igual");
        // O servidor passa a mostrar outra chave: "mudou", e confirmar é recusado.
        std::fs::write(&key, KEY_B).unwrap();
        let scan = ssh.scan(&t).unwrap();
        assert_eq!(scan.status, "mudou");
        assert_eq!(ssh.trust(3, &[scan.keys[0].fingerprint.clone()]).unwrap_err(), KEY_CHANGED);
        assert_eq!(ssh.known_keys(3)[0].blob, KEY_A);
        // Outro servidor no mesmo arquivo não é afetado por esquecer este.
        let t9 = target(9);
        let s9 = ssh.scan(&t9).unwrap();
        ssh.trust(9, &[s9.keys[0].fingerprint.clone()]).unwrap();
        ssh.forget(3).unwrap();
        assert!(ssh.known_keys(3).is_empty());
        assert_eq!(ssh.known_keys(9).len(), 1);
        assert_eq!(ssh.scan(&t).unwrap().status, "novo");
        // Saída hostil do keyscan não vira chave.
        let bad = fake(&dir, "keyscan-ruim", "echo 'x ssh-ed25519 $(touch /tmp/pwn)'; echo 'lixo'");
        let ssh2 = ssh_in(&dir, "ssh", &bad, false);
        assert!(ssh2.scan(&t).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn exec_passa_argv_sem_shell_local_e_respeita_limites() {
        let dir = temp("exec");
        let ssh_fake = fake(&dir, "ssh", "printf 'linha\\n'; printf 'erro\\n' >&2");
        let ssh = ssh_in(&dir, &ssh_fake, "ssh-keyscan", false);
        let t = target(4);
        let out = ssh.exec(&t, &["docker", "logs", "--", "web;id"], Limits { timeout: Duration::from_secs(5), max_bytes: 1024 }).unwrap();
        assert_eq!(out.stdout, "linha\n");
        assert_eq!(out.stderr, "erro\n");
        let args = std::fs::read_to_string(dir.join("ssh.args")).unwrap();
        let args: Vec<&str> = args.lines().collect();
        // O último argumento é o comando remoto inteiro, escapado; antes dele, "--" e o host.
        assert_eq!(args[args.len() - 2], "'docker' 'logs' '--' 'web;id'");
        assert_eq!(args[args.len() - 3], "app.exemplo.com");
        assert_eq!(args[args.len() - 4], "--");

        // Código 255 = falha do ssh, traduzida.
        let failing = fake(&dir, "ssh-255", "echo 'ssh: connect to host x port 2222: Connection refused' >&2; exit 255");
        let err = ssh_in(&dir, &failing, "", false).exec(&t, &["true"], Limits { timeout: Duration::from_secs(5), max_bytes: 1024 }).unwrap_err();
        assert!(err.contains("recusou a conexão na porta 2222"), "{err}");

        // Tempo limite mata o processo.
        let slow = fake(&dir, "ssh-lento", "sleep 30");
        let started = Instant::now();
        let err = ssh_in(&dir, &slow, "", false).exec(&t, &["true"], Limits { timeout: Duration::from_secs(1), max_bytes: 1024 }).unwrap_err();
        assert!(err.contains("Tempo esgotado"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(8));

        // Teto de bytes: corta e avisa.
        let big = fake(&dir, "ssh-grande", "yes 0123456789 | head -c 2000000");
        let out = ssh_in(&dir, &big, "", false).exec(&t, &["x"], Limits { timeout: Duration::from_secs(10), max_bytes: 10_000 }).unwrap();
        assert!(out.truncated);
        assert!(out.stdout.len() <= 10_000);

        // Chave informada que não existe: nem chama o ssh.
        let mut with_key = target(4);
        with_key.key_path = dir.join("nao-existe").to_string_lossy().into_owned();
        assert!(ssh.exec(&with_key, &["true"], Limits { timeout: Duration::from_secs(5), max_bytes: 1024 }).unwrap_err().contains("não existe"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn desconectar_tudo_interrompe_e_bloqueia_ate_religar() {
        let dir = temp("block");
        let slow = fake(&dir, "ssh", "sleep 30");
        let ssh = Arc::new(ssh_in(&dir, &slow, &slow, true));
        let t = target(5);
        // Um socket "aberto" deste servidor.
        let sock = ssh.control_path(&t).unwrap();
        std::fs::write(&sock, "").unwrap();
        assert!(ssh.connected(&t));
        let running = {
            let (ssh, t) = (ssh.clone(), t.clone());
            std::thread::spawn(move || ssh.exec(&t, &["true"], Limits { timeout: Duration::from_secs(20), max_bytes: 1024 }))
        };
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        // O "ssh -O exit" falso também é lento; o tempo dele é limitado.
        ssh.disconnect_all(std::slice::from_ref(&t)).unwrap();
        let err = running.join().unwrap().unwrap_err();
        assert!(err.contains("Desconectar tudo"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(12));
        assert!(!ssh.connected(&t));
        assert!(ssh.blocked());
        assert!(ssh.exec(&t, &["true"], Limits { timeout: Duration::from_secs(1), max_bytes: 10 }).unwrap_err().contains("bloqueadas"));
        assert!(ssh.scan(&t).unwrap_err().contains("bloqueadas"));
        // Continua bloqueado para outra instância (o app reaberto).
        assert!(ssh_in(&dir, &slow, &slow, false).blocked());
        ssh.unblock().unwrap();
        assert!(!ssh.blocked());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn limite_de_operacoes_por_minuto() {
        let dir = temp("rate");
        let ssh = ssh_in(&dir, "ssh", "ssh-keyscan", false);
        for _ in 0..RATE_PER_MINUTE {
            ssh.take_rate(1).unwrap();
        }
        assert!(ssh.take_rate(1).unwrap_err().contains("Muitas consultas"));
        assert!(ssh.take_rate(2).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn socket_muda_quando_o_destino_muda() {
        let dir = temp("sock");
        let ssh = ssh_in(&dir, "ssh", "ssh-keyscan", true);
        let a = ssh.control_path(&target(1)).unwrap();
        let mut other = target(1);
        other.host = "outro.exemplo.com".into();
        assert_ne!(a, ssh.control_path(&other).unwrap());
        assert!(a.file_name().unwrap().to_string_lossy().starts_with("cm-1-"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
