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
//! - CONEXÃO ÚNICA: só `connect` (o botão Conectar) abre uma conexão, num processo mestre do app
//!   (`ControlMaster=yes -N`). As operações são clientes desse mestre (`ControlMaster=no`) e levam
//!   `ProxyCommand=false`: sem o mestre, o ssh não tem como abrir um TCP novo, falha e pronto. Nada
//!   reconecta sozinho, e falhas pausam o servidor (disjuntor) para não alimentar um bloqueio.
//! - A saída é dado não confiável: sai sem sequências de escape de terminal.

use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Operações por minuto em um mesmo servidor.
pub const RATE_PER_MINUTE: usize = 30;
/// Operações ao mesmo tempo em uma conexão (o sshd aceita 10 sessões por conexão: `MaxSessions`).
pub const MAX_CHANNELS: usize = 3;
/// Conexões novas (Conectar e ler impressão digital) por minuto para um mesmo endereço. O
/// `ufw limit`, por exemplo, bloqueia a partir de 6 em 30 s.
pub const MAX_DIALS: usize = 4;
/// Sem nenhuma operação por este tempo, a conexão é fechada.
pub const IDLE: Duration = Duration::from_secs(30 * 60);
/// Primeira pausa depois de uma falha; dobra a cada falha seguida, até 15 vezes isto.
const PAUSE: Duration = Duration::from_secs(60);
/// Tempo total para abrir a conexão (o `ConnectTimeout` de 10 s vale para cada endereço do nome).
const CONNECT_LIMIT: Duration = Duration::from_secs(25);
/// Sem conexão única (Windows): no máximo tantas conexões por janela de tempo; as demais esperam.
const PER_OP_DIALS: usize = 5;

/// Recusas feitas aqui no computador, sem tocar na rede.
pub const NOT_CONNECTED: crate::i18n::Msg = msg!("Desconectado do servidor. Clique em Conectar para abrir a conexão (o SheepDesk não conecta sozinho).", "Disconnected from the server. Click Connect to open the connection (SheepDesk does not connect on its own).");
const UNRESPONSIVE: crate::i18n::Msg = msg!("Servidor não responde, pausado.", "Server not responding, paused.");
const FAILED: crate::i18n::Msg = msg!("A conexão falhou, servidor pausado.", "The connection failed, server paused.");
const TOO_MANY_DIALS: crate::i18n::Msg = msg!("Muitas conexões novas a este servidor em pouco tempo.", "Too many new connections to this server in a short time.");
const BLOCKED: crate::i18n::Msg = msg!("As conexões com servidores estão bloqueadas", "Connections to servers are blocked");
/// Acrescentado às falhas que um bloqueio do IP também causa.
const FIREWALL_HINT: crate::i18n::Msg = msg!(" Se antes funcionava, o fail2ban ou o firewall (do servidor ou do provedor) pode ter bloqueado o seu IP: confira pelo console web do provedor antes de insistir.", " If it used to work, fail2ban or the firewall (on the server or at the provider) may have blocked your IP: check through the provider's web console before trying again.");

/// O erro é uma recusa local (desconectado, pausado, bloqueado): não diz nada sobre o servidor.
pub fn local_refusal(e: &str) -> bool {
    [NOT_CONNECTED, UNRESPONSIVE, FAILED, TOO_MANY_DIALS, BLOCKED].iter().any(|p| p.starts(e))
}

/// Separador entre a mensagem amigável e o detalhe técnico (o front mostra recolhido).
pub const DETAIL: crate::i18n::Msg = msg!("\n\nDetalhe técnico: ", "\n\nTechnical detail: ");

/// Só a mensagem amigável, sem o detalhe técnico.
pub fn headline(text: &str) -> &str {
    DETAIL.split(text).map_or(text, |(message, _)| message)
}

/// Só o detalhe técnico, com o separador (ou vazio).
pub fn detail_of(text: &str) -> String {
    DETAIL.split(text).map(|(_, d)| format!("{DETAIL}{d}")).unwrap_or_default()
}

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
        return Err(tr!("Informe o {what}.", "Enter the {what}."));
    }
    if text.starts_with('-') {
        return Err(tr!("O {what} não pode começar com \"-\".", "The {what} cannot start with \"-\"."));
    }
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(tr!("O {what} não pode ter espaços nem quebras de linha.", "The {what} cannot have spaces or line breaks."));
    }
    Ok(())
}

/// Nome do servidor (DNS), IPv4 ou IPv6. Sem `usuario@`, sem porta, sem caracteres de shell.
pub fn valid_host(host: &str) -> Result<(), String> {
    plain(host, ts!("endereço do servidor", "server address"))?;
    if host.len() > 253 {
        return Err(ts!("O endereço do servidor é longo demais.", "The server address is too long.").into());
    }
    let ipv6 = host.contains(':');
    let ok = if ipv6 {
        host.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
    } else {
        host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
            && host.split('.').all(|label| !label.is_empty() && !label.starts_with('-') && label.len() <= 63)
    };
    if !ok {
        return Err(ts!("Endereço do servidor inválido: use só o nome (ex.: app.exemplo.com) ou o IP, sem usuário nem porta.", "Invalid server address: use only the name (e.g. app.example.com) or the IP, without user or port.").into());
    }
    Ok(())
}

pub fn valid_user(user: &str) -> Result<(), String> {
    plain(user, ts!("usuário", "user"))?;
    if user.len() > 64 || !user.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-') {
        return Err(ts!("Usuário inválido: use letras, números, \".\", \"_\" ou \"-\".", "Invalid user: use letters, numbers, \".\", \"_\" or \"-\".").into());
    }
    Ok(())
}

pub fn valid_port(port: i64) -> Result<u16, String> {
    u16::try_from(port).ok().filter(|p| *p > 0).ok_or_else(|| ts!("Porta inválida (de 1 a 65535).", "Invalid port (from 1 to 65535).").to_string())
}

/// Só o caminho do arquivo da chave: o app nunca lê nem guarda a chave em si.
pub fn valid_key_path(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Ok(());
    }
    plain(path, ts!("caminho da chave", "key path"))?;
    // O ssh expande `%x` e `~` nesse caminho; aqui ele vai como está.
    if path.contains('%') || path.starts_with('~') || path.contains('"') {
        return Err(ts!("O caminho da chave não pode ter \"%\", \"~\" nem aspas: use o caminho completo.", "The key path cannot have \"%\", \"~\" or quotes: use the full path.").into());
    }
    let absolute = Path::new(path).is_absolute() || path.starts_with('/');
    if !absolute {
        return Err(ts!("Use o caminho completo do arquivo da chave.", "Use the full path of the key file.").into());
    }
    if path.ends_with(".pub") {
        return Err(ts!("Informe a chave privada (sem .pub). Ela não é lida pelo app: só o ssh usa.", "Enter the private key (without .pub). The app does not read it: only ssh uses it.").into());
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
        return Err(tr!("Nome de container inválido: \"{}\".", "Invalid container name: \"{}\".", cut(name, 60)));
    }
    Ok(())
}

/// Nome de projeto do compose (como o `docker compose -p` aceita).
pub fn valid_compose_project(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if !first_ok || name.len() > 64 || !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
        return Err(tr!("Nome de projeto do compose inválido: \"{}\" (letras minúsculas, números, \"_\" e \"-\").", "Invalid compose project name: \"{}\" (lowercase letters, numbers, \"_\" and \"-\").", cut(name, 60)));
    }
    Ok(())
}

/// Unidade do systemd (`app.service`, `worker@1.service`).
pub fn valid_unit(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    if !first_ok || name.len() > 200 || !chars.all(|c| c.is_ascii_alphanumeric() || "@_.:-".contains(c)) {
        return Err(tr!("Unidade do systemd inválida: \"{}\".", "Invalid systemd unit: \"{}\".", cut(name, 60)));
    }
    Ok(())
}

/// Caminho absoluto no servidor, normalizado: sem `.` nem `..`, sem caracteres de controle.
pub fn clean_remote_path(path: &str) -> Result<String, String> {
    let path = path.trim();
    if !path.starts_with('/') {
        return Err(ts!("Use um caminho completo no servidor, começando com \"/\".", "Use a full path on the server, starting with \"/\".").into());
    }
    if path.len() > 1024 || path.chars().any(char::is_control) {
        return Err(ts!("Caminho inválido.", "Invalid path.").into());
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" => {}
            "." | ".." => return Err(ts!("O caminho não pode ter \".\" nem \"..\".", "The path cannot have \".\" or \"..\".").into()),
            p => parts.push(p),
        }
    }
    Ok(format!("/{}", parts.join("/")))
}

/// `realpath` portátil (GNU e busybox): sem opções, porque o do busybox não aceita `-e` nem `--`.
/// Sem `--`, cada caminho tem de ser absoluto (começar com `/`) para nunca virar opção.
pub fn realpath_args<'a>(paths: &[&'a str]) -> Result<Vec<&'a str>, String> {
    if paths.is_empty() || paths.iter().any(|p| !p.starts_with('/') || p.chars().any(char::is_control)) {
        return Err(ts!("Caminho inválido.", "Invalid path.").into());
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
        return Err(tr!("\"{dir}\" é ampla demais: libere só a pasta do projeto ou dos logs.", "\"{dir}\" is too broad: allow only the project or log folder."));
    }
    if NEVER.iter().any(|n| inside(&dir, n)) || secret_path(&dir) {
        return Err(tr!("\"{dir}\" guarda configuração do sistema ou segredos e não pode ser liberada.", "\"{dir}\" holds system configuration or secrets and cannot be allowed."));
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

pub const KEY_CHANGED: crate::i18n::Msg = msg!("A CHAVE DO SERVIDOR MUDOU desde que você a confirmou. Isso pode ser uma reinstalação do servidor ou alguém se passando por ele. O SheepDesk recusou a conexão e não aceita a chave nova sozinho: confirme com quem administra o servidor antes de esquecer a chave antiga e testar de novo.", "THE SERVER KEY CHANGED since you confirmed it. This may be a server reinstall or someone impersonating it. SheepDesk refused the connection and does not accept the new key on its own: check with whoever manages the server before forgetting the old key and testing again.");

const UNCONFIRMED: crate::i18n::Msg = msg!("Este servidor ainda não foi confirmado. Abra o cadastro, leia a impressão digital (Testar conexão) e confira antes de continuar.", "This server has not been confirmed yet. Open its settings, read the fingerprint (Test connection) and check it before continuing.");

/// Traduz o que o ssh (ou o comando remoto) escreveu em uma frase clara.
pub fn friendly(raw: &str, port: u16) -> String {
    let clean = sanitize(raw);
    let l = clean.to_lowercase();
    let has = |s: &str| l.contains(s);
    let msg: String = if has("remote host identification has changed") || (has("host key for") && has("has changed")) {
        KEY_CHANGED.into()
    } else if has("host key is known") || has("host key verification failed") {
        UNCONFIRMED.into()
    } else if has("connection refused") {
        tr!("O servidor recusou a conexão na porta {port}. Confira o endereço, a porta e se o SSH está rodando nele.{FIREWALL_HINT}", "The server refused the connection on port {port}. Check the address, the port and whether SSH is running on it.{FIREWALL_HINT}")
    } else if has("could not resolve hostname") || has("name or service not known") || has("nodename nor servname") || has("temporary failure in name resolution") {
        ts!("Não foi possível encontrar esse endereço (nome não encontrado). Confira o endereço do servidor.", "Could not find this address (name not found). Check the server address.").into()
    } else if has("no route to host") || has("network is unreachable") || has("host is unreachable") {
        ts!("Sem rota até o servidor: a rede não chega nele (VPN desligada, firewall ou endereço errado).", "No route to the server: the network does not reach it (VPN off, firewall or wrong address).").into()
    } else if has("timed out") || has("timeout") {
        tr!("Tempo esgotado: o servidor não respondeu a tempo.{FIREWALL_HINT}", "Timed out: the server did not respond in time.{FIREWALL_HINT}")
    } else if has("too many authentication failures") {
        ts!("O servidor recusou depois de várias chaves tentadas. Informe o caminho da chave certa no cadastro.", "The server refused after several keys were tried. Enter the path of the right key in the settings.").into()
    } else if has("permission denied (publickey") || has("permission denied (") {
        ts!("Permissão negada: o servidor não aceitou a sua chave para esse usuário. Confira o usuário, se a chave está carregada no ssh-agent (ssh-add -l) ou o caminho da chave, e se a chave pública foi autorizada no servidor.", "Permission denied: the server did not accept your key for this user. Check the user, whether the key is loaded in ssh-agent (ssh-add -l) or the key path, and whether the public key was authorized on the server.").into()
    } else if has("load key") || has("no such identity") || has("bad permissions") || has("unprotected private key") {
        ts!("Não foi possível usar o arquivo da chave informado (não existe ou está com permissões abertas demais).", "Could not use the key file provided (it does not exist or its permissions are too open).").into()
    } else if has("connection closed by") || has("connection reset") || has("kex_exchange_identification") || has("broken pipe") {
        ts!("O servidor encerrou a conexão antes de completar (limite de conexões, firewall ou SSH bloqueado).", "The server closed the connection before it completed (connection limit, firewall or SSH blocked).").into()
    } else if has("a password is required") || has("a terminal is required") || (has("sudo:") && has("password")) {
        ts!("O sudo pediu senha: a regra do sudoers do roteiro (só docker ps e docker logs) não está ativa para este usuário.", "sudo asked for a password: the sudoers rule from the guide (only docker ps and docker logs) is not active for this user.").into()
    } else if has("permission denied") && has("docker") {
        ts!("Sem permissão para o Docker. Siga o roteiro: regra do sudoers só para docker ps e docker logs (e ligue \"Docker via sudo\"); nunca o grupo docker.", "No permission for Docker. Follow the guide: sudoers rule only for docker ps and docker logs (and turn on \"Docker via sudo\"); never the docker group.").into()
    } else if has("no such container") {
        ts!("Esse container não existe no servidor (ou está com outro nome).", "This container does not exist on the server (or has another name).").into()
    } else if has("permission denied") {
        ts!("Permissão negada no servidor: o usuário não pode ler isso. Libere a leitura como no roteiro.", "Permission denied on the server: the user cannot read this. Grant read access as described in the guide.").into()
    } else if has("no such file or directory") {
        ts!("Não encontrado no servidor (arquivo, pasta ou programa).", "Not found on the server (file, folder or program).").into()
    } else if has("command not found") || has(": not found") {
        ts!("Um programa necessário não está instalado no servidor.", "A required program is not installed on the server.").into()
    } else if has("unknown option") || has("bad configuration option") || has("unsupported option") {
        ts!("A versão do ssh deste computador é antiga demais para as opções de segurança do SheepDesk.", "This computer's ssh version is too old for SheepDesk's security options.").into()
    } else {
        ts!("A operação no servidor falhou.", "The operation on the server failed.").into()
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
    /// "novo" (nunca confirmado), "igual" (bate com o confirmado), "mudou" ou "sem_tipo" (o servidor
    /// respondeu, mas não tem chave do tipo pedido: o usuário escolhe outro).
    pub status: String,
    /// O tipo pedido ao servidor (um só por leitura: cada tipo seria mais uma conexão).
    pub kind: String,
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

const SCAN_KINDS: &[&str] = &["ed25519", "ecdsa", "rsa"];

/// O nome do tipo para o `ssh-keyscan -t`.
fn scan_name(kind: &str) -> &'static str {
    if kind.contains("ed25519") {
        "ed25519"
    } else if kind.contains("ecdsa") {
        "ecdsa"
    } else {
        "rsa"
    }
}

/// Qual tipo de chave ler (um só). Servidor já confirmado: um dos tipos confirmados, para comparar.
fn scan_kind(known: &[HostKey], asked: Option<&str>) -> Result<&'static str, String> {
    if !known.is_empty() {
        return Ok(SCAN_KINDS.iter().find(|k| known.iter().any(|h| scan_name(&h.kind) == **k)).copied().unwrap_or("ed25519"));
    }
    match asked {
        None => Ok("ed25519"),
        Some(a) => SCAN_KINDS.iter().find(|k| **k == a).copied().ok_or_else(|| ts!("Tipo de chave inválido.", "Invalid key type.").to_string()),
    }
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

/// Por que a leitura de fundo não pode usar o servidor agora.
#[derive(Clone, Debug, PartialEq)]
pub enum Spare {
    /// Sem conexão reaproveitável neste sistema.
    Never,
    /// Desconectado, pausado ou bloqueado, com o motivo.
    Off(String),
    /// A pessoa está usando: fica para depois.
    Busy,
}

/// Por que uma conexão terminou.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// O usuário desconectou (ou "Desconectar tudo").
    User,
    /// Cadastro alterado ou removido, ou o app está saindo.
    Internal,
    Idle,
    /// Caiu sozinha.
    Dropped,
    /// Parou de responder: fechada pelo disjuntor, servidor pausado.
    Unresponsive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Opening,
    Up,
    Closing,
}

struct Link {
    /// O socket do mestre (muda com o destino). Vazio sem conexão única.
    path: PathBuf,
    phase: Phase,
    stop: Arc<Mutex<Option<End>>>,
    used: Instant,
}

/// Disjuntor de um endereço: bloqueio de firewall é por IP, então vale para todos os cadastros dele.
#[derive(Default)]
struct Breaker {
    failures: u32,
    timeouts: u32,
    until: Option<Instant>,
    why: crate::i18n::Msg,
}

/// O que a tela mostra da conexão.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct LinkView {
    /// "desconectado", "conectando", "conectado" ou "pausado".
    pub state: String,
    /// Segundos até poder conectar de novo (só em "pausado").
    pub retry_in: u64,
    /// Por que a última conexão terminou: "queda", "inatividade", "sem_resposta" ou vazio.
    pub ended: String,
    pub message: String,
    /// `false` (Windows): cada operação abre a própria conexão.
    pub single: bool,
}

type Notify = Arc<dyn Fn(i64, End, &str) + Send + Sync>;

/// Estado compartilhado: geração (muda em "Desconectar tudo"), limites, chaves vistas no teste, as
/// conexões abertas e o disjuntor.
#[derive(Default)]
pub struct Shared {
    generation: AtomicU64,
    rate: Mutex<HashMap<i64, VecDeque<Instant>>>,
    pending: Mutex<HashMap<i64, Vec<HostKey>>>,
    links: Mutex<HashMap<i64, Link>>,
    ended: Mutex<HashMap<i64, (End, String)>>,
    breakers: Mutex<HashMap<String, Breaker>>,
    dials: Mutex<HashMap<String, VecDeque<Instant>>>,
    channels: Mutex<HashMap<i64, usize>>,
    channel_free: Condvar,
    notify: Mutex<Option<Notify>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Vaga de operação simultânea; volta ao sair do escopo.
struct Channel<'a>(&'a Shared, i64);

impl Drop for Channel<'_> {
    fn drop(&mut self) {
        if let Some(n) = lock(&self.0.channels).get_mut(&self.1) {
            *n = n.saturating_sub(1);
        }
        self.0.channel_free.notify_all();
    }
}

enum RunError {
    Timeout,
    Failed(String),
}

/// O mestre morre junto com o app, mesmo se o app cair (só Linux; nos outros, `clean_orphans`).
/// O sinal é da THREAD que criou o processo, por isso ela vive enquanto o mestre viver.
#[cfg(target_os = "linux")]
pub(crate) fn die_with_app(cmd: &mut Command) {
    let parent = std::process::id();
    // SAFETY: só chamadas seguras entre fork e exec (prctl, getppid), sem alocar.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(cmd, move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::getppid() as u32 != parent {
                return Err(std::io::Error::other(ts!("o app já saiu", "the app has already exited")));
            }
            Ok(())
        });
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn die_with_app(_cmd: &mut Command) {}

static SHARED: LazyLock<Arc<Shared>> = LazyLock::new(Default::default);

#[derive(Clone)]
pub struct Ssh {
    pub ssh: String,
    pub keyscan: String,
    /// Pasta do app para o SSH: known_hosts, config vazia, marca de bloqueio.
    pub dir: PathBuf,
    /// Onde ficam os sockets do ControlMaster. `None`: nenhuma pasta segura (não conecta).
    pub control_dir: Option<PathBuf>,
    /// Sem ControlMaster (Windows): cada operação abre uma conexão, só depois do Conectar.
    pub per_op: bool,
    /// Primeira pausa do disjuntor, tempo de inatividade, prazo para conectar e janela do Windows.
    pub pause: Duration,
    pub idle: Duration,
    pub connect_limit: Duration,
    pub per_op_window: Duration,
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
        .map_err(|e| tr!("Não foi possível gravar {}: {e}", "Could not save {}: {e}", path.display()))
}

const NO_CONTROL_DIR: crate::i18n::Msg = msg!("Não há uma pasta segura (só sua) para o canal da conexão SSH neste computador.", "There is no safe folder (only yours) for the SSH connection channel on this computer.");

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
        return Err(ts!("Caminho da pasta do app inválido para o ssh.", "Invalid app folder path for ssh.").into());
    }
    let text = text.replace('%', "%%");
    Ok(if text.contains(char::is_whitespace) { format!("\"{text}\"") } else { text })
}

/// "45 s", "4 min".
fn wait_text(d: Duration) -> String {
    let s = d.as_secs() + 1;
    if s < 120 { format!("{s} s") } else { format!("{} min", s.div_ceil(60)) }
}

const INTERRUPTED: crate::i18n::Msg = msg!("Interrompido: \"Desconectar tudo\" fechou as conexões.", "Interrupted: \"Disconnect all\" closed the connections.");

fn spawn_error(e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        ts!("O programa ssh não foi encontrado neste computador. Instale o cliente OpenSSH.", "The ssh program was not found on this computer. Install the OpenSSH client.").to_string()
    } else {
        tr!("Não foi possível iniciar o ssh: {e}", "Could not start ssh: {e}")
    }
}

/// A falha aconteceu antes de qualquer pacote sair (nome não encontrado, opção não aceita): não conta
/// no disjuntor.
fn never_dialed(stderr: &str) -> bool {
    let l = stderr.to_lowercase();
    ["could not resolve hostname", "name or service not known", "nodename nor servname", "temporary failure in name resolution", "bad configuration option", "unsupported option", "unknown option"]
        .iter()
        .any(|x| l.contains(x))
}

/// O servidor nem respondeu (diferente de recusar a chave ou o usuário).
fn no_answer(stderr: &str) -> bool {
    let l = stderr.to_lowercase();
    ["timed out", "timeout", "no route to host", "unreachable", "connection refused", "connection reset", "connection closed", "kex_exchange_identification"].iter().any(|x| l.contains(x))
}

impl Ssh {
    pub fn for_app(data_dir: &Path) -> Ssh {
        Ssh {
            ssh: "ssh".into(),
            keyscan: "ssh-keyscan".into(),
            dir: data_dir.join("ssh"),
            control_dir: control_dir_for(data_dir),
            per_op: cfg!(windows),
            pause: PAUSE,
            idle: IDLE,
            connect_limit: CONNECT_LIMIT,
            per_op_window: Duration::from_secs(30),
            shared: SHARED.clone(),
        }
    }

    fn prepare(&self) -> Result<(), String> {
        private_dir(&self.dir).map_err(|e| tr!("Não foi possível preparar a pasta do SSH: {e}", "Could not prepare the SSH folder: {e}"))?;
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

    /// Os argumentos de uma OPERAÇÃO até o destino (inclusive), sem o comando remoto. Com conexão
    /// única, só fala com o mestre: se ele não existir (ou recusar), o ssh cai no `ProxyCommand=false`
    /// e falha sem abrir conexão nenhuma.
    pub fn args(&self, t: &Target) -> Result<Vec<String>, String> {
        if self.per_op {
            return self.build_args(t, &["ProxyCommand=none".into()], &[]);
        }
        let path = option_path(&self.control_path(t).ok_or(NO_CONTROL_DIR)?)?;
        self.build_args(t, &["ProxyCommand=false".into(), "ControlMaster=no".into(), format!("ControlPath={path}")], &[])
    }

    /// Os argumentos do mestre: a única coisa que abre conexão com login.
    pub fn master_args(&self, t: &Target) -> Result<Vec<String>, String> {
        let path = option_path(&self.control_path(t).ok_or(NO_CONTROL_DIR)?)?;
        let options = ["ProxyCommand=none".into(), "ControlMaster=yes".into(), format!("ControlPath={path}"), "ControlPersist=no".into(), "ConnectionAttempts=1".into()];
        self.build_args(t, &options, &["-N"])
    }

    fn build_args(&self, t: &Target, extra: &[String], flags: &[&str]) -> Result<Vec<String>, String> {
        validate_target(t)?;
        let known = option_path(&self.known_hosts())?;
        let mut a: Vec<String> = vec!["-F".into(), self.config_file().to_string_lossy().into_owned()];
        // Sem TTY, sem agente, sem X11, sem delegar credenciais GSSAPI.
        a.extend(["-T", "-a", "-x", "-k"].iter().chain(flags).map(|f| f.to_string()));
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
            "PasswordAuthentication=no".into(),
            "KbdInteractiveAuthentication=no".into(),
            "RequestTTY=no".into(),
            "LogLevel=ERROR".into(),
        ];
        for o in options.iter().chain(extra) {
            a.push("-o".into());
            a.push(o.clone());
        }
        if !t.key_path.is_empty() {
            a.extend(["-o".into(), "IdentitiesOnly=yes".into(), "-i".into(), t.key_path.clone()]);
        }
        a.extend(["-p".into(), t.port.to_string(), "-l".into(), t.user.clone(), "--".into(), t.host.clone()]);
        Ok(a)
    }

    pub fn blocked(&self) -> bool {
        self.blocked_file().exists()
    }

    fn refuse_if_blocked(&self) -> Result<(), String> {
        if self.blocked() {
            return Err(tr!("{BLOCKED} (\"Desconectar tudo\"). Religue para voltar a consultar.", "{BLOCKED} (\"Disconnect all\"). Turn them back on to query again."));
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
            return Err(tr!("Muitas consultas a este servidor no último minuto (limite de {RATE_PER_MINUTE}). Espere um pouco.", "Too many queries to this server in the last minute (limit of {RATE_PER_MINUTE}). Wait a little."));
        }
        window.push_back(now);
        Ok(())
    }

    /// A vez da leitura de fundo (a central de erros): só com a conexão já aberta pela pessoa, com
    /// canal sobrando e longe do limite por minuto, para nunca atrasar quem está usando o servidor.
    /// Conta a operação e nunca abre conexão.
    pub fn spare(&self, t: &Target) -> Result<(), Spare> {
        // No Windows cada operação disca de novo: vigiar seria martelar o servidor.
        if self.per_op {
            return Err(Spare::Never);
        }
        self.require_link(t).map_err(Spare::Off)?;
        let busy = lock(&self.shared.channels).get(&t.id).copied().unwrap_or(0) + 1 >= MAX_CHANNELS;
        let recent = lock(&self.shared.rate).get(&t.id).map_or(0, |w| w.iter().filter(|t| t.elapsed() <= Duration::from_secs(60)).count());
        if busy || recent >= RATE_PER_MINUTE / 2 {
            return Err(Spare::Busy);
        }
        self.take_rate(t.id).map_err(|_| Spare::Busy)
    }

    // -----------------------------------------------------------------------------------
    // Disjuntor e limite de conexões novas.

    /// Bloqueio de firewall é por IP: a chave é o endereço, não o cadastro.
    fn host_key(t: &Target) -> String {
        t.host.to_lowercase()
    }

    /// Registra uma falha de conexão: pausa que dobra a cada falha seguida (60 s, 2, 4, 8, 15 min).
    fn fail(&self, t: &Target, why: crate::i18n::Msg) {
        let mut all = lock(&self.shared.breakers);
        let b = all.entry(Self::host_key(t)).or_default();
        b.failures += 1;
        b.timeouts = 0;
        b.why = why;
        b.until = Some(Instant::now() + self.pause * (1u32 << (b.failures - 1).min(4)).min(15));
    }

    /// Quanto falta da pausa, e o motivo.
    fn paused(&self, t: &Target) -> Option<(Duration, crate::i18n::Msg)> {
        let all = lock(&self.shared.breakers);
        let b = all.get(&Self::host_key(t))?;
        let left = b.until?.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
        Some((left, b.why))
    }

    fn refuse_if_paused(&self, t: &Target) -> Result<(), String> {
        match self.paused(t) {
            Some((left, why)) => Err(tr!("{why} Espere {} para conectar de novo: insistir agora pode criar ou prolongar um bloqueio do fail2ban ou do firewall.", "{why} Wait {} to connect again: trying now may create or extend a fail2ban or firewall block.", wait_text(left))),
            None => Ok(()),
        }
    }

    /// Libera uma conexão nova pedida pelo usuário: fora da pausa e dentro do limite por minuto.
    fn allow_dial(&self, t: &Target) -> Result<(), String> {
        self.refuse_if_paused(t)?;
        let mut all = lock(&self.shared.dials);
        let window = all.entry(Self::host_key(t)).or_default();
        let (now, minute) = (Instant::now(), Duration::from_secs(60));
        window.retain(|d| now.duration_since(*d) < minute);
        if window.len() >= MAX_DIALS {
            let left = minute.saturating_sub(now.duration_since(window[window.len() - MAX_DIALS]));
            return Err(tr!("{TOO_MANY_DIALS} Espere {} para não parecer um ataque ao firewall do servidor.", "{TOO_MANY_DIALS} Wait {} so it does not look like an attack to the server's firewall.", wait_text(left)));
        }
        window.push_back(now);
        Ok(())
    }

    /// Só no Windows (uma conexão por operação): espera para não passar de poucas por janela.
    fn pace(&self, t: &Target) -> Result<(), String> {
        let generation = self.shared.generation.load(Ordering::SeqCst);
        loop {
            {
                let mut all = lock(&self.shared.dials);
                let window = all.entry(Self::host_key(t)).or_default();
                let now = Instant::now();
                window.retain(|d| now.duration_since(*d) < Duration::from_secs(60));
                if window.iter().filter(|d| now.duration_since(**d) < self.per_op_window).count() < PER_OP_DIALS {
                    window.push_back(now);
                    return Ok(());
                }
            }
            if self.shared.generation.load(Ordering::SeqCst) != generation {
                return Err(INTERRUPTED.into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    // -----------------------------------------------------------------------------------
    // A conexão (mestre).

    /// Avisa o app quando uma conexão termina sem ele ter pedido (queda, inatividade, sem resposta).
    pub fn on_end(&self, f: impl Fn(i64, End, &str) + Send + Sync + 'static) {
        *lock(&self.shared.notify) = Some(Arc::new(f));
    }

    /// Há uma conexão aberta para este destino?
    pub fn connected(&self, t: &Target) -> bool {
        let path = self.link_path(t);
        lock(&self.shared.links).get(&t.id).is_some_and(|l| l.phase == Phase::Up && l.path == path)
    }

    fn link_path(&self, t: &Target) -> PathBuf {
        if self.per_op { PathBuf::new() } else { self.control_path(t).unwrap_or_default() }
    }

    pub fn link(&self, t: &Target) -> LinkView {
        let mut v = LinkView { state: "desconectado".into(), single: !self.per_op, ..Default::default() };
        if self.connected(t) {
            v.state = "conectado".into();
            return v;
        }
        if lock(&self.shared.links).get(&t.id).is_some_and(|l| l.phase == Phase::Opening) {
            v.state = "conectando".into();
            return v;
        }
        if let Some((end, message)) = lock(&self.shared.ended).get(&t.id) {
            v.ended = match end {
                End::Dropped => "queda",
                End::Idle => "inatividade",
                End::Unresponsive => "sem_resposta",
                End::User | End::Internal => "",
            }
            .into();
            v.message = message.clone();
        }
        if let Some((left, why)) = self.paused(t) {
            v.state = "pausado".into();
            v.retry_in = left.as_secs() + 1;
            v.message = why.into();
        }
        v
    }

    /// O botão Conectar: a ÚNICA porta para uma conexão com login. Devolve `false` se já estava aberta.
    pub fn connect(&self, t: &Target) -> Result<bool, String> {
        self.refuse_if_blocked()?;
        validate_target(t)?;
        self.prepare()?;
        if self.connected(t) {
            return Ok(false);
        }
        self.key_file_exists(t)?;
        // Sem impressão digital confirmada, nem abre a conexão.
        if self.known_keys(t.id).is_empty() {
            return Err(UNCONFIRMED.into());
        }
        // Uma conexão antiga (outro destino) ou terminando: espera fechar.
        if lock(&self.shared.links).get(&t.id).is_some_and(|l| l.phase != Phase::Opening) {
            self.close(t, End::Internal);
        }
        let stop = Arc::new(Mutex::new(None));
        let path = self.link_path(t);
        {
            let mut links = lock(&self.shared.links);
            if links.contains_key(&t.id) {
                return Err(ts!("A conexão com este servidor já está sendo aberta.", "The connection to this server is already being opened.").into());
            }
            self.allow_dial(t)?;
            links.insert(t.id, Link { path: path.clone(), phase: Phase::Opening, stop: stop.clone(), used: Instant::now() });
        }
        lock(&self.shared.ended).remove(&t.id);
        let result = if self.per_op { self.try_login(t) } else { self.start_master(t, path, stop) };
        match result {
            Ok(()) => {
                lock(&self.shared.breakers).remove(&Self::host_key(t));
                Ok(true)
            }
            Err(RunError::Timeout) => {
                self.fail(t, UNRESPONSIVE);
                Err(friendly("timed out", t.port))
            }
            Err(RunError::Failed(e)) => Err(e),
        }
    }

    /// Windows: confere o login uma vez; as operações ficam liberadas até desconectar ou falhar.
    fn try_login(&self, t: &Target) -> Result<(), RunError> {
        let result = self.args(t).map_err(RunError::Failed).and_then(|mut argv| {
            argv.push(remote_command(&["true"]));
            let mut cmd = crate::runner::command(&self.ssh);
            cmd.args(&argv);
            self.run_with(cmd, Limits { timeout: self.connect_limit, max_bytes: 16 * 1024 }, None)
        });
        let result = result.and_then(|out| if out.ssh_failed() { Err(RunError::Failed(self.dial_failed(t, &out.stderr))) } else { Ok(()) });
        let mut links = lock(&self.shared.links);
        match (&result, links.get_mut(&t.id)) {
            (Ok(()), Some(l)) if lock(&l.stop).is_none() => {
                l.phase = Phase::Up;
                Ok(())
            }
            (Ok(()), _) => {
                links.remove(&t.id);
                Err(RunError::Failed(ts!("Conexão cancelada.", "Connection canceled.").into()))
            }
            _ => {
                links.remove(&t.id);
                result
            }
        }
    }

    /// Conta a falha no disjuntor (se chegou à rede) e traduz.
    fn dial_failed(&self, t: &Target, stderr: &str) -> String {
        if !never_dialed(stderr) {
            self.fail(t, if no_answer(stderr) { UNRESPONSIVE } else { FAILED });
        }
        friendly(stderr, t.port)
    }

    fn start_master(&self, t: &Target, path: PathBuf, stop: Arc<Mutex<Option<End>>>) -> Result<(), RunError> {
        let forget = |e: String| {
            lock(&self.shared.links).remove(&t.id);
            RunError::Failed(e)
        };
        let argv = self.master_args(t).map_err(forget)?;
        // Socket velho faria o ssh seguir "sem multiplexar": tira antes.
        let _ = std::fs::remove_file(&path);
        let mut cmd = crate::runner::command(&self.ssh);
        cmd.args(&argv).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        die_with_app(&mut cmd);
        let (tx, rx) = std::sync::mpsc::channel();
        let (me, target) = (self.clone(), t.clone());
        let generation = self.shared.generation.load(Ordering::SeqCst);
        std::thread::Builder::new()
            .name(format!("ssh-{}", t.id))
            .spawn(move || me.watch_master(cmd, &target, &path, &stop, generation, &tx))
            .map_err(|e| forget(e.to_string()))?;
        rx.recv().unwrap_or_else(|_| Err(RunError::Failed(ts!("A conexão foi interrompida.", "The connection was interrupted.").into())))
    }

    /// Vive enquanto o mestre viver: avisa que abriu, percebe a queda, fecha por pedido ou inatividade.
    fn watch_master(&self, mut cmd: Command, t: &Target, path: &Path, stop: &Mutex<Option<End>>, generation: u64, ready: &std::sync::mpsc::Sender<Result<(), RunError>>) {
        let set_phase = |phase: Phase| {
            if let Some(l) = lock(&self.shared.links).get_mut(&t.id) {
                l.phase = phase;
                l.used = Instant::now();
            }
        };
        let forget = || lock(&self.shared.links).remove(&t.id);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                forget();
                let _ = ready.send(Err(RunError::Failed(spawn_error(&e))));
                return;
            }
        };
        let stderr = Arc::new(Mutex::new(String::new()));
        let reader = child.stderr.take().map(|mut pipe| {
            let stderr = stderr.clone();
            std::thread::spawn(move || {
                let mut chunk = [0u8; 1024];
                while let Ok(n) = pipe.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    let mut s = lock(&stderr);
                    // Só o fim interessa (o motivo da queda), com teto.
                    if s.len() < 16 * 1024 {
                        s.push_str(&String::from_utf8_lossy(&chunk[..n]));
                    }
                }
            })
        });
        let started = Instant::now();
        let mut up = false;
        let mut timed_out = false;
        let end = loop {
            if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
                break End::Dropped;
            }
            let asked = *lock(stop);
            let end = if asked.is_some() {
                asked
            } else if self.shared.generation.load(Ordering::SeqCst) != generation {
                Some(End::User)
            } else if up && lock(&self.shared.links).get(&t.id).is_some_and(|l| l.used.elapsed() > self.idle) {
                Some(End::Idle)
            } else if up && !path.exists() {
                // Sem o socket ninguém fala com o mestre: não adianta mantê-lo.
                Some(End::Dropped)
            } else if !up && started.elapsed() > self.connect_limit {
                timed_out = true;
                Some(End::Dropped)
            } else {
                None
            };
            if let Some(end) = end {
                set_phase(Phase::Closing);
                crate::ai::kill(&mut child);
                break end;
            }
            // O ssh só cria o socket depois do login.
            if !up && path.exists() {
                up = true;
                set_phase(Phase::Up);
                let _ = ready.send(Ok(()));
            }
            std::thread::sleep(Duration::from_millis(if up { 100 } else { 30 }));
        };
        let _ = std::fs::remove_file(path);
        if let Some(r) = reader {
            let _ = r.join();
        }
        let stderr = lock(&stderr).clone();
        if !up {
            forget();
            let _ = ready.send(Err(match end {
                _ if timed_out => RunError::Timeout,
                End::Dropped => RunError::Failed(self.dial_failed(t, &stderr)),
                _ => RunError::Failed(ts!("Conexão cancelada.", "Connection canceled.").into()),
            }));
            return;
        }
        // Caiu logo depois de um comando sem resposta: o servidor sumiu, não foi só a rede piscando.
        let silent = lock(&self.shared.breakers).get(&Self::host_key(t)).is_some_and(|b| b.timeouts > 0);
        let end = if end == End::Dropped && silent { End::Unresponsive } else { end };
        if end == End::Unresponsive && self.paused(t).is_none() {
            self.fail(t, UNRESPONSIVE);
        }
        let detail = detail_of(&friendly(&stderr, t.port));
        let message = match end {
            End::Dropped => tr!("A conexão com o servidor caiu. Nada é reconectado sozinho: clique em Conectar quando quiser.{detail}", "The connection to the server dropped. Nothing reconnects on its own: click Connect when you want.{detail}"),
            End::Idle => tr!("Conexão fechada depois de {} min sem uso.", "Connection closed after {} min without use.", self.idle.as_secs() / 60),
            End::Unresponsive => format!("{UNRESPONSIVE}{FIREWALL_HINT}"),
            End::User | End::Internal => String::new(),
        };
        lock(&self.shared.ended).insert(t.id, (end, message.clone()));
        forget();
        self.shared.channel_free.notify_all();
        if !matches!(end, End::User | End::Internal) {
            let notify = lock(&self.shared.notify).clone();
            if let Some(f) = notify {
                f(t.id, end, &message);
            }
        }
    }

    /// Fecha a conexão deste servidor (ou cancela a abertura) e espera terminar.
    pub fn close(&self, t: &Target, why: End) {
        self.stop_links(Some(t.id), why);
    }

    /// Fecha todas (ao sair do app ou em "Desconectar tudo").
    pub fn close_all(&self, why: End) {
        self.stop_links(None, why);
    }

    fn stop_links(&self, id: Option<i64>, why: End) {
        let mine = |k: &i64| id.is_none_or(|id| id == *k);
        {
            let mut links = lock(&self.shared.links);
            for (_, l) in links.iter_mut().filter(|(k, _)| mine(k)) {
                lock(&l.stop).get_or_insert(why);
                if l.phase == Phase::Up {
                    l.phase = Phase::Closing;
                }
            }
            if self.per_op {
                links.retain(|k, l| !mine(k) || l.phase == Phase::Opening);
            }
        }
        let started = Instant::now();
        while lock(&self.shared.links).keys().any(mine) && started.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Na abertura do app: encerra mestres que sobraram (queda do app fora do Linux, versão anterior)
    /// e apaga os sockets. Fala só com o socket local, nunca com a rede.
    pub fn clean_orphans(&self) {
        let Some(dir) = &self.control_dir else { return };
        if self.prepare().is_err() {
            return;
        }
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if !entry.file_name().to_string_lossy().starts_with("cm-") {
                continue;
            }
            if let Ok(cp) = option_path(&entry.path()) {
                let mut cmd = crate::runner::command(&self.ssh);
                cmd.args(["-F", &self.config_file().to_string_lossy(), "-o", "ProxyCommand=false", "-o", &format!("ControlPath={cp}"), "-O", "exit", "--", "sheepdesk"]);
                let _ = self.run_with(cmd, Limits { timeout: Duration::from_secs(2), max_bytes: 16 * 1024 }, None);
            }
            let _ = std::fs::remove_file(entry.path());
        }
    }

    // -----------------------------------------------------------------------------------
    // Operações: só por dentro da conexão aberta.

    fn key_file_exists(&self, t: &Target) -> Result<(), String> {
        if !t.key_path.is_empty() && !Path::new(&t.key_path).is_file() {
            return Err(ts!("O arquivo da chave informado no cadastro não existe neste computador.", "The key file in the settings does not exist on this computer.").into());
        }
        Ok(())
    }

    /// Recusa sem tocar na rede se não houver conexão.
    pub fn require_link(&self, t: &Target) -> Result<(), String> {
        self.refuse_if_blocked()?;
        if self.connected(t) {
            return Ok(());
        }
        self.refuse_if_paused(t)?;
        Err(NOT_CONNECTED.into())
    }

    /// Espera uma vaga (o sshd limita as sessões por conexão).
    fn channel(&self, t: &Target) -> Result<Channel<'_>, String> {
        let started = Instant::now();
        let mut all = lock(&self.shared.channels);
        loop {
            let n = all.entry(t.id).or_default();
            if *n < MAX_CHANNELS {
                *n += 1;
                return Ok(Channel(&self.shared, t.id));
            }
            if started.elapsed() > Duration::from_secs(45) {
                return Err(ts!("Há muitas operações ao mesmo tempo neste servidor. Espere terminarem.", "There are too many operations at once on this server. Wait for them to finish.").into());
            }
            all = self.shared.channel_free.wait_timeout(all, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Roda um comando remoto fixo. Nunca recebe texto livre: `args` vira argumentos escapados.
    pub fn exec(&self, t: &Target, args: &[&str], limits: Limits) -> Result<Captured, String> {
        self.exec_input(t, args, None, limits)
    }

    /// Como `exec`, mas escreve `input` na entrada padrão do comando remoto (pelo canal cifrado do
    /// ssh). Usado para o que não pode aparecer em argv nem no `ps`: a senha do banco e o texto da
    /// consulta.
    pub fn exec_input(&self, t: &Target, args: &[&str], input: Option<Vec<u8>>, limits: Limits) -> Result<Captured, String> {
        self.require_link(t)?;
        self.prepare()?;
        self.key_file_exists(t)?;
        let _channel = self.channel(t)?;
        // Pode ter caído enquanto esperava a vaga.
        self.require_link(t)?;
        if self.per_op {
            self.pace(t)?;
            self.require_link(t)?;
        }
        self.touch(t);
        let result = self.run_with(self.client(t, args)?, limits, input);
        self.touch(t);
        match result {
            Err(RunError::Failed(e)) => Err(e),
            Err(RunError::Timeout) => Err(self.timed_out(t, limits.timeout)),
            Ok(out) if out.ssh_failed() => Err(self.client_failed(t, &out.stderr)),
            Ok(out) => {
                self.answered(t);
                Ok(out)
            }
        }
    }

    fn client(&self, t: &Target, args: &[&str]) -> Result<Command, String> {
        let mut argv = self.args(t)?;
        argv.push(remote_command(args));
        let mut cmd = crate::runner::command(&self.ssh);
        cmd.args(&argv);
        Ok(cmd)
    }

    fn touch(&self, t: &Target) {
        if let Some(l) = lock(&self.shared.links).get_mut(&t.id) {
            l.used = Instant::now();
        }
    }

    /// O servidor respondeu: zera a contagem de "tempo esgotado" seguidos.
    fn answered(&self, t: &Target) {
        if let Some(b) = lock(&self.shared.breakers).get_mut(&Self::host_key(t)) {
            b.timeouts = 0;
        }
    }

    /// Estourou o tempo. Comando lento ou conexão morta? Um `true` pela MESMA conexão responde.
    fn timed_out(&self, t: &Target, limit: Duration) -> String {
        let secs = limit.as_secs();
        if !self.per_op {
            let probe = self.client(t, &["true"]).map_err(RunError::Failed).and_then(|c| self.run_with(c, Limits { timeout: Duration::from_secs(8).min(limit * 2), max_bytes: 4096 }, None));
            match probe {
                Ok(_) if self.connected(t) => {
                    self.answered(t);
                    return tr!("O comando demorou mais de {secs} s e foi interrompido. A conexão com o servidor continua aberta: tente pedir menos dados.", "The command took more than {secs} s and was interrupted. The connection to the server is still open: try asking for less data.");
                }
                Ok(out) => return self.client_failed(t, &out.stderr),
                Err(RunError::Failed(e)) => return e,
                Err(RunError::Timeout) => {}
            }
        }
        let count = {
            let mut all = lock(&self.shared.breakers);
            let b = all.entry(Self::host_key(t)).or_default();
            b.timeouts += 1;
            b.timeouts
        };
        if count < 2 {
            return tr!("Tempo esgotado: o servidor não respondeu em {secs} s.{FIREWALL_HINT}", "Timed out: the server did not respond in {secs} s.{FIREWALL_HINT}");
        }
        self.fail(t, UNRESPONSIVE);
        self.drop_link(t);
        self.refuse_if_paused(t).err().unwrap_or_else(|| UNRESPONSIVE.into())
    }

    /// Encerra a conexão que não responde (a pausa já foi marcada).
    fn drop_link(&self, t: &Target) {
        self.close(t, End::Unresponsive);
        if self.per_op {
            // Sem mestre não há quem avise: avisa daqui.
            let message = format!("{UNRESPONSIVE}{FIREWALL_HINT}");
            lock(&self.shared.ended).insert(t.id, (End::Unresponsive, message.clone()));
            let notify = lock(&self.shared.notify).clone();
            if let Some(f) = notify {
                f(t.id, End::Unresponsive, &message);
            }
        }
    }

    /// Código 255: sem conexão única, a conexão desta operação falhou; com ela, o mestre caiu ou
    /// recusou o canal (o cliente não tem como abrir outra conexão).
    fn client_failed(&self, t: &Target, stderr: &str) -> String {
        if self.per_op {
            let message = self.dial_failed(t, stderr);
            if self.paused(t).is_some() {
                self.drop_link(t);
            }
            return message;
        }
        let l = stderr.to_lowercase();
        if l.contains("session open refused") || l.contains("session request failed") || l.contains("open failed") {
            return tr!("O servidor não aceitou mais uma operação nesta conexão (limite de sessões do sshd). Espere as outras terminarem ou desconecte e conecte de novo.{DETAIL}{}", "The server did not accept another operation on this connection (sshd session limit). Wait for the others to finish or disconnect and connect again.{DETAIL}{}", cut(&crate::remote::redact(&sanitize(stderr.trim())), 300));
        }
        // Dá tempo de a vigia do mestre perceber a queda.
        let started = Instant::now();
        while self.connected(t) && started.elapsed() < Duration::from_millis(600) {
            std::thread::sleep(Duration::from_millis(20));
        }
        if self.connected(t) {
            return friendly(stderr, t.port);
        }
        if self.blocked() {
            return INTERRUPTED.into();
        }
        ts!("A conexão com o servidor foi fechada no meio da operação. Clique em Conectar para abrir outra.", "The connection to the server was closed in the middle of the operation. Click Connect to open another.").into()
    }

    fn run_with(&self, mut cmd: Command, limits: Limits, input: Option<Vec<u8>>) -> Result<Captured, RunError> {
        let generation = self.shared.generation.load(Ordering::SeqCst);
        let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
        cmd.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = cmd.spawn().map_err(|e| RunError::Failed(spawn_error(&e)))?;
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
                Err(e) => return Err(RunError::Failed(tr!("Falha ao acompanhar o ssh: {e}", "Failed to follow ssh: {e}"))),
            }
            if self.shared.generation.load(Ordering::SeqCst) != generation {
                crate::ai::kill(&mut child);
                return Err(RunError::Failed(INTERRUPTED.into()));
            }
            if started.elapsed() > limits.timeout {
                crate::ai::kill(&mut child);
                return Err(RunError::Timeout);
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

    /// Pede UMA chave ao servidor (sem logar: uma conexão) e guarda o que viu, para o usuário confirmar.
    pub fn scan(&self, t: &Target, kind: Option<&str>) -> Result<Scan, String> {
        self.refuse_if_blocked()?;
        validate_target(t)?;
        let known = self.known_keys(t.id);
        let kind = scan_kind(&known, kind)?;
        self.allow_dial(t)?;
        let port = t.port.to_string();
        let mut cmd = crate::runner::command(&self.keyscan);
        cmd.args(["-T", "10", "-p", &port, "-t", kind, "--", &t.host]);
        let out = match self.run_with(cmd, Limits { timeout: self.connect_limit, max_bytes: 64 * 1024 }, None) {
            Ok(out) => out,
            Err(RunError::Failed(e)) => return Err(e),
            Err(RunError::Timeout) => {
                self.fail(t, UNRESPONSIVE);
                return Err(friendly("timed out", t.port));
            }
        };
        let mut keys: Vec<HostKey> = out.stdout.lines().filter_map(parse_key_line).filter(|k| scan_name(&k.kind) == kind).collect();
        keys.dedup_by(|a, b| a.kind == b.kind && a.blob == b.blob);
        if keys.is_empty() {
            // O keyscan escreve "# host:porta SSH-2.0-..." quando o servidor respondeu.
            if out.stdout.contains("SSH-2.0") || out.stderr.contains("SSH-2.0") {
                return Ok(Scan { status: "sem_tipo".into(), kind: kind.into(), keys });
            }
            let why = if out.stderr.trim().is_empty() { "timed out".to_string() } else { out.stderr };
            if !never_dialed(&why) {
                self.fail(t, UNRESPONSIVE);
            }
            return Err(tr!("Não foi possível obter a chave do servidor. {}", "Could not get the server key. {}", friendly(&why, t.port)));
        }
        let status = compare(&known, &keys).to_string();
        lock(&self.shared.pending).insert(t.id, keys.clone());
        Ok(Scan { status, kind: kind.into(), keys })
    }

    /// Grava no known_hosts do app as chaves que o usuário confirmou (as mesmas do último teste).
    pub fn trust(&self, id: i64, fingerprints: &[String]) -> Result<Vec<HostKey>, String> {
        self.prepare()?;
        let pending = self.shared.pending.lock().unwrap().get(&id).cloned();
        let Some(keys) = pending else {
            return Err(ts!("Teste a conexão primeiro para ver a impressão digital.", "Test the connection first to see the fingerprint.").into());
        };
        let mut seen: Vec<&str> = keys.iter().map(|k| k.fingerprint.as_str()).collect();
        let mut confirmed: Vec<&str> = fingerprints.iter().map(String::as_str).collect();
        seen.sort_unstable();
        confirmed.sort_unstable();
        if seen != confirmed {
            return Err(ts!("A impressão digital confirmada não é a do último teste. Teste a conexão de novo.", "The confirmed fingerprint is not the one from the last test. Test the connection again.").into());
        }
        let known = self.known_keys(id);
        if compare(&known, &keys) == "mudou" {
            return Err(KEY_CHANGED.into());
        }
        let alias = Self::alias(id);
        let mut text: String = self.other_lines(id);
        // Servidor confirmado antes com mais tipos de chave: os outros continuam valendo.
        let mut keys = keys;
        keys.extend(known.into_iter().filter(|k| !fingerprints.contains(&k.fingerprint)));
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

    /// "Desconectar tudo": interrompe o que estiver rodando, fecha as conexões e bloqueia novas.
    pub fn disconnect_all(&self) -> Result<(), String> {
        let _ = private_dir(&self.dir);
        write_private(&self.blocked_file(), pt!("bloqueado pelo usuário\n"))?;
        self.shared.generation.fetch_add(1, Ordering::SeqCst);
        self.close_all(End::User);
        Ok(())
    }

    pub fn unblock(&self) -> Result<(), String> {
        match std::fs::remove_file(self.blocked_file()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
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
        let text = format!("#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done >> '{}'\necho '---' >> '{}'\n{body}\n", log.display(), log.display());
        // Quem grava é outro processo: se este tivesse o arquivo aberto para escrita, um fork de outro
        // teste herdaria o descritor e a execução falharia com "Text file busy".
        let mut writer = Command::new("sh").args(["-c", "cat > \"$1\"", "sh"]).arg(&path).stdin(Stdio::piped()).spawn().unwrap();
        std::io::Write::write_all(&mut writer.stdin.take().unwrap(), text.as_bytes()).unwrap();
        assert!(writer.wait().unwrap().success());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.to_string_lossy().into_owned()
    }

    pub fn ssh_in(dir: &Path, ssh: &str, keyscan: &str, control: bool) -> Ssh {
        let ssh = Ssh {
            ssh: ssh.into(),
            keyscan: keyscan.into(),
            dir: dir.join("app-ssh"),
            control_dir: control.then(|| {
                let d = dir.join("cm");
                private_dir(&d).unwrap();
                d
            }),
            per_op: !control,
            pause: Duration::from_secs(60),
            idle: IDLE,
            connect_limit: Duration::from_secs(20),
            per_op_window: Duration::ZERO,
            shared: Arc::new(Shared::default()),
        };
        if !control {
            // Os testes das operações usam um `ssh` falso, uma chamada por operação, já "conectado".
            for id in 0..100 {
                lock(&ssh.shared.links).insert(id, Link { path: PathBuf::new(), phase: Phase::Up, stop: Default::default(), used: Instant::now() });
            }
        }
        ssh
    }

    /// Lê a impressão digital, confirma e conecta (o que o usuário faz no assistente).
    pub fn trust_and_connect(ssh: &Ssh, t: &Target) {
        let scan = ssh.scan(t, None).unwrap();
        ssh.trust(t.id, &scan.keys.iter().map(|k| k.fingerprint.clone()).collect::<Vec<_>>()).unwrap();
        ssh.connect(t).unwrap();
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
        // Operação: só pelo mestre; sem ele, o "proxy" falha e nenhum TCP é aberto.
        let a = ssh.args(&t).unwrap();
        let master = ssh.master_args(&t).unwrap();
        let joined = a.join(" ");
        let common = [
            "-T", "-a", "-x", "-k", "BatchMode=yes", "StrictHostKeyChecking=yes", "HostKeyAlias=sheepdesk-7", "ForwardAgent=no", "ClearAllForwardings=yes",
            "PermitLocalCommand=no", "ConnectTimeout=10", "ServerAliveInterval=15", "IdentitiesOnly=yes", "UpdateHostKeys=no", "PasswordAuthentication=no",
        ];
        let socket = format!("ControlPath={}", ssh.control_path(&t).unwrap().display()).replace('\\', "/");
        for (args, own) in [(&a, ["ProxyCommand=false", "ControlMaster=no", &socket]), (&master, ["ProxyCommand=none", "ControlMaster=yes", &socket])] {
            for needed in common.iter().chain(&own) {
                assert!(args.iter().any(|x| x == needed), "falta {needed}: {args:?}");
            }
            for once in ["ProxyCommand=", "ControlMaster=", "ControlPath="] {
                assert_eq!(args.iter().filter(|x| x.starts_with(once)).count(), 1, "{once}: {args:?}");
            }
        }
        assert!(master.iter().any(|x| x == "-N") && master.iter().any(|x| x == "ControlPersist=no"));
        assert!(!a.iter().any(|x| x == "-N" || x.contains("ControlPersist") || x.contains("=auto")));
        assert_eq!(a[0], "-F");
        assert!(a[1].ends_with("config"));
        // Destino por último, depois de "--"; usuário e porta separados.
        assert_eq!(&a[a.len() - 2..], ["--", "app.exemplo.com"]);
        assert!(joined.contains("-p 2222 -l sheepdesk-ro"));
        assert!(joined.contains(&format!("UserKnownHostsFile={}", dir.join("app-ssh/known_hosts").display()).replace('\\', "/")));
        // Hostil nunca chega a virar argumento.
        let mut bad = target(7);
        bad.host = "-oProxyCommand=touch /tmp/x".into();
        assert!(ssh.args(&bad).is_err());
        bad = target(7);
        bad.user = "a\nProxyCommand x".into();
        assert!(ssh.args(&bad).is_err());
        // Windows: sem ControlMaster, uma conexão por operação.
        let plain = ssh_in(&dir, "ssh", "ssh-keyscan", false).args(&target(7)).unwrap();
        assert!(!plain.iter().any(|x| x.contains("Control")) && plain.iter().any(|x| x == "ProxyCommand=none"));
        // Sem pasta segura para o socket: não conecta (nunca cai para "uma conexão por operação").
        let mut unsafe_dir = ssh_in(&dir, "ssh", "ssh-keyscan", true);
        unsafe_dir.control_dir = None;
        assert!(unsafe_dir.args(&target(7)).is_err() && unsafe_dir.master_args(&target(7)).is_err());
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
        let again = || lock(&ssh.shared.dials).clear();
        // Sem teste, não confirma nada.
        assert!(ssh.trust(3, &["SHA256:x".into()]).is_err());
        let scan = ssh.scan(&t, None).unwrap();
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
        again();
        assert_eq!(ssh.scan(&t, None).unwrap().status, "igual");
        // O servidor passa a mostrar outra chave: "mudou", e confirmar é recusado.
        std::fs::write(&key, KEY_B).unwrap();
        let scan = ssh.scan(&t, None).unwrap();
        assert_eq!(scan.status, "mudou");
        assert_eq!(ssh.trust(3, &[scan.keys[0].fingerprint.clone()]).unwrap_err(), KEY_CHANGED);
        assert_eq!(ssh.known_keys(3)[0].blob, KEY_A);
        again();
        // Outro servidor no mesmo arquivo não é afetado por esquecer este.
        let t9 = target(9);
        let s9 = ssh.scan(&t9, None).unwrap();
        ssh.trust(9, &[s9.keys[0].fingerprint.clone()]).unwrap();
        ssh.forget(3).unwrap();
        assert!(ssh.known_keys(3).is_empty());
        assert_eq!(ssh.known_keys(9).len(), 1);
        again();
        assert_eq!(ssh.scan(&t, None).unwrap().status, "novo");
        // Saída hostil do keyscan não vira chave.
        let bad = fake(&dir, "keyscan-ruim", "echo 'x ssh-ed25519 $(touch /tmp/pwn)'; echo 'lixo'");
        let ssh2 = ssh_in(&dir, "ssh", &bad, false);
        assert!(ssh2.scan(&t, None).is_err());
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

    /// Um `ssh` falso completo: como mestre (`ControlMaster=yes`) anota uma linha em `conexoes`,
    /// roda `dial` (que pode falhar) e, se passar, cria o socket e fica vivo até o SIGTERM; como
    /// cliente, só roda `op` se o socket existir (senão falha como o ssh com `ProxyCommand=false`).
    #[cfg(unix)]
    pub fn fake_link(dir: &Path, dial: &str, op: &str) -> String {
        let body = format!(
            r#"for a in "$@"; do case "$a" in ControlPath=*) cp="${{a#ControlPath=}}" ;; ControlMaster=yes) m=1 ;; esac; done
if [ "$m" = 1 ]; then
  echo x >> '{conexoes}'
  {dial}
  : > "$cp"; echo $$ > '{pid}'
  trap 'rm -f "$cp"; exit 255' TERM
  while [ ! -e '{cair}' ]; do sleep 0.05; done
  rm -f "$cp"; echo 'client_loop: send disconnect: Broken pipe' >&2; exit 255
fi
if [ ! -e "$cp" ]; then echo 'Connection closed by UNKNOWN port 65535' >&2; exit 255; fi
{op}"#,
            conexoes = dir.join("conexoes").display(),
            pid = dir.join("mestre.pid").display(),
            cair = dir.join("cair").display(),
        );
        fake(dir, "ssh", &body)
    }

    #[cfg(unix)]
    pub fn dials(dir: &Path) -> usize {
        std::fs::read_to_string(dir.join("conexoes")).unwrap_or_default().lines().count()
    }

    #[cfg(unix)]
    pub fn confirmed(ssh: &Ssh, ids: &[i64]) {
        ssh.prepare().unwrap();
        let text: String = ids.iter().map(|id| format!("sheepdesk-{id} ssh-ed25519 {KEY_A}\n")).collect();
        write_private(&ssh.known_hosts(), &text).unwrap();
    }

    const OP: Limits = Limits { timeout: Duration::from_secs(5), max_bytes: 4096 };

    #[cfg(unix)]
    pub fn wait(what: &str, ok: impl Fn() -> bool) {
        let started = Instant::now();
        while !ok() {
            assert!(started.elapsed() < Duration::from_secs(10), "esperando: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(unix)]
    #[test]
    fn so_o_conectar_abre_conexao_e_nada_reconecta_sozinho() {
        let dir = temp("unica");
        let bin = fake_link(&dir, "", "echo ok");
        let ssh = ssh_in(&dir, &bin, "", true);
        let t = target(5);
        let ended = Arc::new(Mutex::new(Vec::new()));
        let seen = ended.clone();
        ssh.on_end(move |id, end, _| seen.lock().unwrap().push((id, end)));
        // Sem impressão digital confirmada: nem conecta.
        assert!(ssh.connect(&t).unwrap_err().contains("não foi confirmado"));
        confirmed(&ssh, &[5]);
        // Sem Conectar, as operações são recusadas sem chamar o ssh.
        assert_eq!(ssh.exec(&t, &["id"], OP).unwrap_err(), NOT_CONNECTED);
        assert!(!dir.join("ssh.args").exists());
        assert_eq!(ssh.link(&t).state, "desconectado");

        assert!(ssh.connect(&t).unwrap());
        assert!(!ssh.connect(&t).unwrap(), "já conectado: não abre outra");
        assert_eq!(ssh.link(&t).state, "conectado");
        std::thread::scope(|s| {
            for _ in 0..12 {
                s.spawn(|| assert_eq!(ssh.exec(&t, &["id"], OP).unwrap().stdout, "ok\n"));
            }
        });
        assert_eq!(dials(&dir), 1);
        // Outro destino no mesmo cadastro não usa esta conexão.
        let mut moved = t.clone();
        moved.user = "outro".into();
        assert_eq!(ssh.exec(&moved, &["id"], OP).unwrap_err(), NOT_CONNECTED);

        // Queda: desconectado, avisado uma vez, e nenhuma tentativa de voltar.
        std::fs::write(dir.join("cair"), "").unwrap();
        wait("queda", || !ssh.connected(&t) && !ended.lock().unwrap().is_empty());
        for _ in 0..5 {
            assert_eq!(ssh.exec(&t, &["id"], OP).unwrap_err(), NOT_CONNECTED);
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(dials(&dir), 1);
        assert_eq!(*ended.lock().unwrap(), vec![(5, End::Dropped)]);
        let v = ssh.link(&t);
        assert_eq!((v.state.as_str(), v.ended.as_str()), ("desconectado", "queda"));
        assert!(v.message.contains("caiu"), "{}", v.message);
        // Conectar de novo é uma ação do usuário: aí sim, uma conexão a mais.
        std::fs::remove_file(dir.join("cair")).unwrap();
        assert!(ssh.connect(&t).unwrap());
        assert_eq!(dials(&dir), 2);
        // Desconectar fecha de verdade e não conta como queda.
        ssh.close(&t, End::User);
        assert!(!ssh.connected(&t) && !ssh.control_path(&t).unwrap().exists());
        assert_eq!(ssh.link(&t).ended, "");
        assert_eq!(ended.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn disjuntor_pausa_depois_de_falha_e_o_intervalo_cresce() {
        let dir = temp("disjuntor");
        let bin = fake_link(&dir, "echo 'ssh: connect to host x port 2222: Connection timed out' >&2; exit 255", "echo ok");
        let mut ssh = ssh_in(&dir, &bin, "", true);
        let t = target(6);
        confirmed(&ssh, &[6, 7]);
        let err = ssh.connect(&t).unwrap_err();
        assert!(err.contains("Tempo esgotado") && err.contains("fail2ban"), "{err}");
        // Pausado: Conectar, operações e leitura da chave são recusados sem tocar na rede.
        for _ in 0..5 {
            let err = ssh.connect(&t).unwrap_err();
            assert!(err.starts_with("Servidor não responde, pausado.") && local_refusal(&err), "{err}");
        }
        assert!(ssh.exec(&t, &["id"], OP).unwrap_err().starts_with("Servidor não responde, pausado."));
        assert!(ssh.scan(&t, None).unwrap_err().starts_with("Servidor não responde, pausado."));
        assert_eq!(dials(&dir), 1);
        let v = ssh.link(&t);
        assert!(v.state == "pausado" && (55..=61).contains(&v.retry_in), "{v:?}");
        // O bloqueio é por IP: outro cadastro do mesmo endereço também pausa; outro endereço não.
        let same = Target { id: 7, user: "outro".into(), ..t.clone() };
        assert!(ssh.connect(&same).unwrap_err().starts_with("Servidor não responde, pausado."));
        assert!(ssh.paused(&Target { host: "100.64.0.9".into(), ..t.clone() }).is_none());
        // Cada falha seguida dobra a pausa, até 15 vezes.
        for expected in [120, 240, 480, 900, 900] {
            ssh.fail(&t, UNRESPONSIVE);
            let left = ssh.paused(&t).unwrap().0.as_secs();
            assert!((expected - 3..=expected).contains(&left), "{expected}: {left}");
        }
        // Passada a pausa, conectar bem zera a contagem.
        ssh.pause = Duration::from_millis(200);
        lock(&ssh.shared.breakers).clear();
        ssh.fail(&t, UNRESPONSIVE);
        wait("fim da pausa", || ssh.paused(&t).is_none());
        ssh.ssh = fake_link(&dir, "", "echo ok");
        ssh.connect(&t).unwrap();
        assert!(lock(&ssh.shared.breakers).is_empty());
        ssh.close_all(End::Internal);
        // Chave recusada pausa também (é o que o fail2ban conta), com outra frase.
        ssh.pause = Duration::from_secs(60);
        ssh.ssh = fake_link(&dir, "echo 'x@y: Permission denied (publickey).' >&2; exit 255", "");
        assert!(ssh.connect(&t).unwrap_err().contains("Permissão negada"));
        assert!(ssh.connect(&t).unwrap_err().starts_with("A conexão falhou, servidor pausado."));
        // Nome que não existe nem chega à rede: não pausa.
        let other = Target { host: "nao-existe".into(), ..t.clone() };
        ssh.ssh = fake_link(&dir, "echo 'ssh: Could not resolve hostname nao-existe: Name or service not known' >&2; exit 255", "");
        assert!(ssh.connect(&other).unwrap_err().contains("nome não encontrado"));
        assert!(ssh.paused(&other).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn comando_lento_nao_pausa_mas_servidor_mudo_sim() {
        let dir = temp("lento");
        // "Lento": o comando demora, mas o `true` da sondagem responde. "Mudo": nem ele.
        let mudo = dir.join("mudo");
        let op = format!("for last; do :; done\n[ -e '{}' ] && exec sleep 30\n[ \"$last\" = \"'true'\" ] && exit 0\nexec sleep 30", mudo.display());
        let ssh = ssh_in(&dir, &fake_link(&dir, "", &op), "", true);
        let t = target(8);
        let ended = Arc::new(Mutex::new(Vec::new()));
        let seen = ended.clone();
        ssh.on_end(move |_, end, message: &str| seen.lock().unwrap().push((end, message.to_string())));
        confirmed(&ssh, &[8]);
        ssh.connect(&t).unwrap();
        let slow = Limits { timeout: Duration::from_millis(300), max_bytes: 100 };
        for _ in 0..3 {
            let err = ssh.exec(&t, &["cat", "x"], slow).unwrap_err();
            assert!(err.contains("continua aberta"), "{err}");
        }
        assert!(ssh.connected(&t));
        std::fs::write(&mudo, "").unwrap();
        let err = ssh.exec(&t, &["cat", "x"], slow).unwrap_err();
        assert!(err.starts_with("Tempo esgotado") && err.contains("fail2ban"), "{err}");
        assert!(ssh.connected(&t), "um só ainda não pausa");
        let err = ssh.exec(&t, &["cat", "x"], slow).unwrap_err();
        assert!(err.starts_with("Servidor não responde, pausado."), "{err}");
        assert!(!ssh.connected(&t));
        assert_eq!(ssh.link(&t).state, "pausado");
        assert_eq!(ended.lock().unwrap().iter().map(|e| e.0).collect::<Vec<_>>(), vec![End::Unresponsive]);
        assert!(ssh.connect(&t).is_err());
        assert_eq!(dials(&dir), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn limita_operacoes_simultaneas_e_conexoes_novas() {
        let dir = temp("limites");
        let running = dir.join("rodando");
        std::fs::create_dir_all(&running).unwrap();
        let op = format!("touch '{0}'/$$; ls '{0}' | wc -l >> '{1}'; sleep 0.2; rm -f '{0}'/$$", running.display(), dir.join("maximo").display());
        let ssh = ssh_in(&dir, &fake_link(&dir, "", &op), "", true);
        let t = target(9);
        confirmed(&ssh, &[9]);
        ssh.connect(&t).unwrap();
        std::thread::scope(|s| {
            for _ in 0..10 {
                s.spawn(|| ssh.exec(&t, &["x"], OP).unwrap());
            }
        });
        let max = std::fs::read_to_string(dir.join("maximo")).unwrap().lines().map(|l| l.trim().parse::<usize>().unwrap()).max().unwrap();
        assert!((1..=MAX_CHANNELS).contains(&max), "{max}");
        // Conectar e desconectar sem parar: a quinta conexão no mesmo minuto é recusada aqui.
        for _ in 1..MAX_DIALS {
            ssh.close(&t, End::User);
            ssh.connect(&t).unwrap();
        }
        ssh.close(&t, End::User);
        let err = ssh.connect(&t).unwrap_err();
        assert!(err.starts_with(TOO_MANY_DIALS.get()), "{err}");
        assert_eq!(dials(&dir), MAX_DIALS);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn fecha_por_inatividade_e_limpa_sockets_que_sobraram() {
        let dir = temp("ocioso");
        let mut ssh = ssh_in(&dir, &fake_link(&dir, "", "echo ok"), "", true);
        ssh.idle = Duration::from_millis(400);
        let t = target(10);
        confirmed(&ssh, &[10]);
        ssh.connect(&t).unwrap();
        wait("inatividade", || ssh.link(&t).ended == "inatividade");
        assert_eq!(ssh.exec(&t, &["id"], OP).unwrap_err(), NOT_CONNECTED);
        assert_eq!(dials(&dir), 1);
        // Sobra de uma queda do app: só fala com o socket local (`-O exit`) e apaga.
        let orphan = ssh.control_path(&t).unwrap();
        std::fs::write(&orphan, "").unwrap();
        let _ = std::fs::remove_file(dir.join("ssh.args"));
        ssh.clean_orphans();
        assert!(!orphan.exists());
        let args = std::fs::read_to_string(dir.join("ssh.args")).unwrap();
        assert!(args.contains("ProxyCommand=false\n") && args.contains("-O\nexit\n"), "{args}");
        assert_eq!(dials(&dir), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn le_um_tipo_de_chave_por_vez() {
        let dir = temp("keyscan");
        let rsa = "AAAAB3NzaC1yc2EAAAADAQABAAAAAQ==";
        let body = format!("for a; do [ \"$p\" = -t ] && kind=$a; p=$a; done\ncase $kind in ed25519) echo '# x:2222 SSH-2.0-OpenSSH' >&2; exit 1 ;; rsa) echo 'x ssh-rsa {rsa}' ;; esac");
        let keyscan = fake(&dir, "keyscan", &body);
        let ssh = ssh_in(&dir, "ssh", &keyscan, true);
        let t = target(11);
        let runs = || std::fs::read_to_string(dir.join("keyscan.args")).unwrap();
        // O servidor respondeu, mas não tem ed25519: pergunta ao usuário, sem tentar outro sozinho.
        let scan = ssh.scan(&t, None).unwrap();
        assert_eq!((scan.status.as_str(), scan.kind.as_str(), scan.keys.len()), ("sem_tipo", "ed25519", 0));
        assert_eq!(runs(), "-T\n10\n-p\n2222\n-t\ned25519\n--\napp.exemplo.com\n---\n");
        assert!(ssh.paused(&t).is_none());
        assert!(ssh.scan(&t, Some("ed25519,rsa")).is_err() && ssh.scan(&t, Some("-x")).is_err());
        let scan = ssh.scan(&t, Some("rsa")).unwrap();
        assert_eq!((scan.status.as_str(), scan.keys.len()), ("novo", 1));
        assert_eq!(runs().matches("---").count(), 2);
        ssh.trust(11, &[scan.keys[0].fingerprint.clone()]).unwrap();
        // Confirmado com RSA: a próxima leitura compara RSA (e não acusa "mudou" por causa do tipo).
        let scan = ssh.scan(&t, None).unwrap();
        assert_eq!((scan.status.as_str(), scan.kind.as_str()), ("igual", "rsa"));

        // Servidor confirmado antes com vários tipos: compara um só e não perde os outros.
        let known = vec![parse_key_line(&format!("x ssh-rsa {rsa}")).unwrap(), parse_key_line(&format!("x ssh-ed25519 {KEY_A}")).unwrap()];
        assert_eq!(scan_kind(&known, None).unwrap(), "ed25519");
        assert_eq!(compare(&known, &known[1..]), "igual");
        let ssh2 = ssh_in(&dir, "ssh", &fake(&dir, "keyscan2", &format!("echo 'x ssh-ed25519 {KEY_A}'")), true);
        write_private(&ssh2.known_hosts(), &format!("sheepdesk-12 ssh-rsa {rsa}\nsheepdesk-12 ssh-ed25519 {KEY_A}\n")).unwrap();
        let t12 = target(12);
        let scan = ssh2.scan(&t12, None).unwrap();
        assert_eq!(scan.status, "igual");
        ssh2.trust(12, &[scan.keys[0].fingerprint.clone()]).unwrap();
        assert_eq!(ssh2.known_keys(12).len(), 2);
        // Sem resposta nenhuma: conta como falha e pausa.
        let ssh3 = ssh_in(&dir, "ssh", &fake(&dir, "keyscan3", "exit 1"), true);
        assert!(ssh3.scan(&target(13), None).unwrap_err().contains("Tempo esgotado"));
        assert!(ssh3.scan(&target(13), None).unwrap_err().starts_with("Servidor não responde, pausado."));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn sem_conexao_unica_o_disjuntor_vale_igual() {
        let dir = temp("windows");
        let mut ssh = ssh_in(&dir, &fake(&dir, "ssh", "echo ok"), "", false);
        lock(&ssh.shared.links).clear();
        let t = target(14);
        confirmed(&ssh, &[14]);
        assert_eq!(ssh.exec(&t, &["id"], OP).unwrap_err(), NOT_CONNECTED);
        ssh.connect(&t).unwrap();
        assert!(!ssh.link(&t).single);
        ssh.exec(&t, &["id"], OP).unwrap();
        // Cada operação é uma conexão: a partir da sexta na janela, espera.
        ssh.per_op_window = Duration::from_secs(1);
        let started = Instant::now();
        for _ in 0..6 {
            ssh.exec(&t, &["id"], OP).unwrap();
        }
        assert!(started.elapsed() > Duration::from_millis(500), "{:?}", started.elapsed());
        ssh.ssh = fake(&dir, "ssh-off", "echo 'ssh: connect to host x port 22: Connection timed out' >&2; exit 255");
        assert!(ssh.exec(&t, &["id"], OP).unwrap_err().contains("Tempo esgotado"));
        assert!(!ssh.connected(&t));
        assert_eq!(ssh.link(&t).state, "pausado");
        assert!(ssh.connect(&t).unwrap_err().starts_with("Servidor não responde, pausado."));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn desconectar_tudo_interrompe_e_bloqueia_ate_religar() {
        let dir = temp("block");
        let ssh = Arc::new(ssh_in(&dir, &fake_link(&dir, "", "exec sleep 30"), "", true));
        let t = target(5);
        confirmed(&ssh, &[5]);
        ssh.connect(&t).unwrap();
        let running = {
            let (ssh, t) = (ssh.clone(), t.clone());
            std::thread::spawn(move || ssh.exec(&t, &["true"], Limits { timeout: Duration::from_secs(20), max_bytes: 1024 }))
        };
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        ssh.disconnect_all().unwrap();
        let err = running.join().unwrap().unwrap_err();
        assert!(err.contains("Desconectar tudo"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(12));
        assert!(!ssh.connected(&t) && !ssh.control_path(&t).unwrap().exists());
        assert!(ssh.blocked());
        assert!(ssh.exec(&t, &["true"], OP).unwrap_err().contains("bloqueadas"));
        assert!(ssh.scan(&t, None).unwrap_err().contains("bloqueadas"));
        assert!(ssh.connect(&t).unwrap_err().contains("bloqueadas"));
        // Continua bloqueado para outra instância (o app reaberto).
        assert!(ssh_in(&dir, "ssh", "", false).blocked());
        // Religar libera, mas não conecta.
        ssh.unblock().unwrap();
        assert!(!ssh.blocked());
        assert_eq!(ssh.exec(&t, &["true"], OP).unwrap_err(), NOT_CONNECTED);
        assert_eq!(dials(&dir), 1);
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
