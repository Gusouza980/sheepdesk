//! Configurações da equipe: as chaves deste computador, o conteúdo encriptado e as assinaturas.
//!
//! O banco guarda só o que sai daqui encriptado, e nunca a chave que abre. Quem controla o banco é
//! tratado como adversário: pode apagar ou esconder, mas não ler nem trocar sem que o app recuse.
//!
//! - Cada computador tem dois pares P-256: um recebe (ECDH), o outro assina (ECDSA).
//! - Cada versão tem uma chave nova, que encripta o pacote com AES-256-GCM.
//! - Cada liberação leva essa chave para um computador, por ECDH efêmero, HKDF-SHA256 e AES-256-GCM.
//! - A liberação assina o hash do conteúdo. Por isso basta ter confirmado o computador de quem liberou:
//!   ele abriu aquele conteúdo e responde por ele.
//!
//! Só combina primitivas prontas (`p256`, `aes-gcm`, `hkdf`, `sha2`), mas o formato é nosso: precisa de
//! revisão de quem não o escreveu antes de ser distribuído.

use crate::i18n::Msg;
use crate::secrets::Secrets;
use crate::webpush::{b64url, b64url_decode};
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit};
use hkdf::Hkdf;
use p256::ecdsa::signature::{Signer, Verifier};
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::elliptic_curve::zeroize::Zeroizing;
use p256::{PublicKey, SecretKey};
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

/// Ponto P-256 sem compressão.
const POINT: usize = 65;
const NONCE: usize = 12;
const TAG: usize = 16;
/// A chave efêmera e a chave do conteúdo encriptada.
pub const WRAPPED: usize = POINT + 32 + TAG;

pub const NO_VAULT: Msg = msg!("As Configurações da equipe precisam do cofre de senhas do sistema (chaveiro no Linux, Gerenciador de Credenciais no Windows). Desbloqueie o cofre e tente de novo.", "Team settings need the system password keychain (keyring on Linux, Credential Manager on Windows). Unlock it and try again.");
const BAD_KEY: Msg = msg!("A chave guardada para as Configurações da equipe está danificada.", "The key stored for the team settings is damaged.");

/// Por que algo recebido não foi aceito. Nenhum caso devolve parte do conteúdo.
#[derive(Debug, PartialEq)]
pub enum Refusal {
    /// Assinado por um computador que ninguém confirmou aqui: a tela mostra o código dele.
    Unknown(Box<Device>),
    /// Alterado, trocado de lugar ou com assinatura falsa.
    Tampered,
    /// Mais antigo que o último visto aqui, ou diferente com o mesmo número.
    WentBack,
    Failed(String),
}

impl Refusal {
    pub fn text(&self) -> String {
        match self {
            Refusal::Unknown(d) => tr!("Estas configurações foram liberadas por um computador que você ainda não confirmou. Compare o código com a pessoa: {}", "These settings were released by a computer you have not confirmed yet. Compare the code with the person: {}", d.code()),
            Refusal::Tampered => ts!("Estas configurações foram alteradas depois de publicadas. Nada foi aberto. Avise quem as publicou.", "These settings were changed after being published. Nothing was opened. Tell whoever published them.").into(),
            Refusal::WentBack => ts!("O banco devolveu uma versão mais antiga que a última que este computador viu, ou outra com o mesmo número. Se alguém excluiu a mais nova, peça uma nova publicação. Se não, avise quem administra a organização.", "The database returned an older version than the last one this computer saw, or another one with the same number. If someone deleted the newest one, ask for a new version to be published. If not, tell whoever manages the organization.").into(),
            Refusal::Failed(e) => e.clone(),
        }
    }
}

/// Junta os campos com o tamanho de cada um: textos diferentes nunca viram os mesmos bytes.
fn fields(purpose: &str, parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for p in std::iter::once(&purpose.as_bytes()).chain(parts) {
        out.extend_from_slice(&(p.len() as u64).to_be_bytes());
        out.extend_from_slice(p);
    }
    out
}

pub fn hash(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

// Computadores --------------------------------------------------------------------------------

/// A parte pública de um computador, como o banco a informa. Só vale depois de conferido o código.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub org: String,
    pub user: String,
    receive: [u8; POINT],
    sign: [u8; POINT],
}

impl Device {
    pub fn parse(org: &str, user: &str, receive: &[u8], sign: &[u8]) -> Option<Device> {
        let point = |b: &[u8]| -> Option<[u8; POINT]> {
            let fixed: [u8; POINT] = b.try_into().ok()?;
            // Confere que o ponto é da curva.
            (fixed[0] == 4 && PublicKey::from_sec1_bytes(b).is_ok()).then_some(fixed)
        };
        let (receive, sign) = (point(receive)?, point(sign)?);
        (receive != sign).then(|| Device { org: org.into(), user: user.into(), receive, sign })
    }

    pub fn receive_key(&self) -> &[u8] {
        &self.receive
    }

    pub fn sign_key(&self) -> &[u8] {
        &self.sign
    }

    /// Identifica o computador em tudo o que é assinado. Inclui a organização e a pessoa: a mesma chave
    /// atribuída a outra pessoa tem outro código.
    pub fn digest(&self) -> [u8; 32] {
        hash(&fields("sheepdesk-config-device-v1", &[self.org.as_bytes(), self.user.as_bytes(), &self.receive, &self.sign]))
    }

    /// O código que duas pessoas comparam por fora: 100 bits, sem letras que se confundem.
    pub fn code(&self) -> String {
        const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
        let bits = self.digest()[..16].iter().fold(0u128, |n, b| n << 8 | u128::from(*b));
        let all: Vec<u8> = (0..20).map(|i| LETTERS[(bits >> (123 - 5 * i) & 31) as usize]).collect();
        all.chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-")
    }

    fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), Refusal> {
        let key = VerifyingKey::from_sec1_bytes(&self.sign).map_err(|_| Refusal::Tampered)?;
        let signature = Signature::from_slice(signature).map_err(|_| Refusal::Tampered)?;
        key.verify(message, &signature).map_err(|_| Refusal::Tampered)
    }
}

/// As chaves privadas deste computador para uma conta. Sem `Debug` nem `Serialize`, de propósito.
pub struct Keys {
    receive: SecretKey,
    sign: SigningKey,
    device: Device,
}

impl Keys {
    fn new(org: &str, user: &str, receive: SecretKey, sign: SigningKey) -> Option<Keys> {
        let device = Device::parse(org, user, receive.public_key().to_encoded_point(false).as_bytes(), sign.verifying_key().to_encoded_point(false).as_bytes())?;
        Some(Keys { receive, sign, device })
    }

    pub fn generate(org: &str, user: &str) -> Keys {
        Keys::new(org, user, SecretKey::random(&mut OsRng), SigningKey::random(&mut OsRng)).expect("valid keys")
    }

    /// Uma por servidor, organização e conta.
    fn name(server: &str, org: &str, user: &str) -> String {
        let id = hash(&fields("sheepdesk-config-key-name-v1", &[server.as_bytes(), org.as_bytes(), user.as_bytes()]));
        format!("org-config-{}", b64url(&id[..16]))
    }

    /// As chaves já criadas. Cofre trancado é erro, não "não existe": senão, uma falha passageira trocaria
    /// a identidade do computador.
    pub fn load(secrets: &Secrets, server: &str, org: &str, user: &str) -> Result<Option<Keys>, String> {
        let Some(text) = secrets.find_vault(&Keys::name(server, org, user)).map_err(|_| NO_VAULT)?.map(Zeroizing::new) else { return Ok(None) };
        Keys::decode(org, user, &text).map(Some).ok_or_else(|| BAD_KEY.into())
    }

    /// Cria e guarda, se ainda não há. Só no cofre do sistema, nunca em arquivo.
    pub fn create(secrets: &Secrets, server: &str, org: &str, user: &str) -> Result<Keys, String> {
        if let Some(keys) = Keys::load(secrets, server, org, user)? {
            return Ok(keys);
        }
        let keys = Keys::generate(org, user);
        secrets.set_vault(&Keys::name(server, org, user), &keys.encode()).map_err(|_| NO_VAULT)?;
        Ok(keys)
    }

    fn encode(&self) -> Zeroizing<String> {
        let mut raw = Zeroizing::new([0u8; 64]);
        raw[..32].copy_from_slice(&self.receive.to_bytes());
        raw[32..].copy_from_slice(&self.sign.to_bytes());
        Zeroizing::new(b64url(&*raw))
    }

    fn decode(org: &str, user: &str, text: &str) -> Option<Keys> {
        let raw = Zeroizing::new(b64url_decode(text).ok()?);
        if raw.len() != 64 {
            return None;
        }
        Keys::new(org, user, SecretKey::from_slice(&raw[..32]).ok()?, SigningKey::from_slice(&raw[32..]).ok()?)
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    fn signature(&self, message: &[u8]) -> Vec<u8> {
        let signature: Signature = self.sign.sign(message);
        signature.to_bytes().to_vec()
    }
}

// Versões e liberações ------------------------------------------------------------------------

/// O lugar de uma versão. Faz parte de tudo o que é encriptado e assinado: nada serve em outro lugar.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub org: String,
    pub project: String,
    pub number: u32,
}

impl Place {
    fn bind(&self, purpose: &str, more: &[&[u8]]) -> Vec<u8> {
        let number = self.number.to_be_bytes();
        let mut parts: Vec<&[u8]> = vec![self.org.as_bytes(), self.project.as_bytes(), &number];
        parts.extend(more);
        fields(purpose, &parts)
    }
}

/// O que vai para o banco quando alguém publica.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub place: Place,
    pub author: Device,
    pub content: Vec<u8>,
    pub signature: Vec<u8>,
}

/// A chave de uma versão, para um computador.
#[derive(Clone, Debug, PartialEq)]
pub struct Grant {
    pub by: Device,
    pub wrapped: Vec<u8>,
    pub signature: Vec<u8>,
}

type ContentKey = Zeroizing<[u8; 32]>;

fn random<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    OsRng.fill_bytes(&mut out);
    out
}

fn sealed(key: &[u8; 32], nonce: &[u8; NONCE], text: &[u8], bound: &[u8]) -> Result<Vec<u8>, String> {
    Aes256Gcm::new(key.into()).encrypt(nonce.into(), Payload { msg: text, aad: bound }).map_err(|_| ts!("Não foi possível encriptar as configurações.", "Could not encrypt the settings.").into())
}

fn unsealed(key: &[u8; 32], nonce: &[u8; NONCE], text: &[u8], bound: &[u8]) -> Result<Vec<u8>, Refusal> {
    Aes256Gcm::new(key.into()).decrypt(nonce.into(), Payload { msg: text, aad: bound }).map_err(|_| Refusal::Tampered)
}

fn version_message(place: &Place, author: &Device, content: &[u8; 32]) -> Vec<u8> {
    place.bind("sheepdesk-config-version-v1", &[&author.digest(), content])
}

fn grant_message(place: &Place, by: &Device, to: &Device, content: &[u8; 32], wrapped: &[u8]) -> Vec<u8> {
    place.bind("sheepdesk-config-grant-v1", &[&by.digest(), &to.digest(), content, wrapped])
}

/// A chave que protege a do conteúdo. O segredo é novo a cada liberação, então o nonce também pode sair daqui.
fn wrapping(shared: &[u8], ephemeral: &[u8], place: &Place, to: &Device, content: &[u8; 32]) -> (ContentKey, [u8; NONCE]) {
    let info = place.bind("sheepdesk-config-wrap-v1", &[ephemeral, &to.digest(), content]);
    let mut out = Zeroizing::new([0u8; 32 + NONCE]);
    Hkdf::<Sha256>::new(None, shared).expand(&info, &mut *out).expect("fits in HKDF");
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&out[..32]);
    (key, out[32..].try_into().expect("12 bytes"))
}

fn wrap(me: &Keys, place: &Place, content: &[u8; 32], key: &ContentKey, to: &Device) -> Result<Grant, String> {
    if to.org != place.org || me.device.org != place.org {
        return Err(ts!("Este computador é de outra organização.", "This computer belongs to another organization.").into());
    }
    let receiver = PublicKey::from_sec1_bytes(&to.receive).map_err(|_| ts!("Chave de computador inválida.", "Invalid computer key."))?;
    let ephemeral = SecretKey::random(&mut OsRng);
    let public = ephemeral.public_key().to_encoded_point(false);
    let shared = p256::ecdh::diffie_hellman(ephemeral.to_nonzero_scalar(), receiver.as_affine());
    let (outer, nonce) = wrapping(shared.raw_secret_bytes(), public.as_bytes(), place, to, content);
    let mut wrapped = public.as_bytes().to_vec();
    wrapped.extend(sealed(&outer, &nonce, &key[..], &[])?);
    let signature = me.signature(&grant_message(place, &me.device, to, content, &wrapped));
    Ok(Grant { by: me.device.clone(), wrapped, signature })
}

/// Encripta um pacote e libera para os computadores de `to` e para este. As liberações voltam na ordem de
/// `to`, com a deste computador no fim.
///
/// `to` precisa ter sido conferido com `released_to`: a lista vem do banco.
pub fn publish(me: &Keys, place: &Place, package: &[u8], to: &[Device]) -> Result<(Version, Vec<(Device, Grant)>), String> {
    let key: ContentKey = Zeroizing::new(random());
    let nonce: [u8; NONCE] = random();
    let mut content = nonce.to_vec();
    content.extend(sealed(&key, &nonce, package, &place.bind("sheepdesk-config-content-v1", &[&me.device.digest()]))?);
    let print = hash(&content);
    let mut grants = Vec::new();
    for device in to.iter().filter(|d| **d != me.device).chain(std::iter::once(&me.device)) {
        grants.push((device.clone(), wrap(me, place, &print, &key, device)?));
    }
    let signature = me.signature(&version_message(place, &me.device, &print));
    Ok((Version { place: place.clone(), author: me.device.clone(), content, signature }, grants))
}

/// Confere a liberação e devolve a chave. A ordem importa: nada é desencriptado antes das assinaturas.
fn unwrap(me: &Keys, trust: &Trust, version: &Version, grant: &Grant) -> Result<ContentKey, Refusal> {
    let (place, print) = (&version.place, hash(&version.content));
    if place.org != me.device.org || grant.by.org != place.org || version.author.org != place.org {
        return Err(Refusal::Tampered);
    }
    version.author.verify(&version_message(place, &version.author, &print), &version.signature)?;
    grant.by.verify(&grant_message(place, &grant.by, &me.device, &print, &grant.wrapped), &grant.signature)?;
    if grant.by != me.device && !trust.signs(&grant.by).map_err(Refusal::Failed)? {
        return Err(Refusal::Unknown(Box::new(grant.by.clone())));
    }
    if grant.wrapped.len() != WRAPPED {
        return Err(Refusal::Tampered);
    }
    let (ephemeral, sealed_key) = grant.wrapped.split_at(POINT);
    let point = PublicKey::from_sec1_bytes(ephemeral).map_err(|_| Refusal::Tampered)?;
    let shared = p256::ecdh::diffie_hellman(me.receive.to_nonzero_scalar(), point.as_affine());
    let (outer, nonce) = wrapping(shared.raw_secret_bytes(), ephemeral, place, &me.device, &print);
    let raw = Zeroizing::new(unsealed(&outer, &nonce, sealed_key, &[])?);
    let mut key = Zeroizing::new([0u8; 32]);
    if raw.len() != key.len() {
        return Err(Refusal::Tampered);
    }
    key.copy_from_slice(&raw);
    Ok(key)
}

/// Abre uma versão anterior, só para comparar com a atual. As assinaturas valem do mesmo jeito; só não conta
/// como a última vista, porque aqui voltar no número é o que se quer. Nada do que sai daqui é para gravar.
pub fn look_back(me: &Keys, trust: &Trust, version: &Version, grant: &Grant) -> Result<Zeroizing<Vec<u8>>, Refusal> {
    let key = unwrap(me, trust, version, grant)?;
    let (nonce, text) = version.content.split_first_chunk::<NONCE>().ok_or(Refusal::Tampered)?;
    let bound = version.place.bind("sheepdesk-config-content-v1", &[&version.author.digest()]);
    Ok(Zeroizing::new(unsealed(&key, nonce, text, &bound)?))
}

/// Abre uma versão liberada para este computador. O resultado ainda passa por `config_files::Package::decode`.
pub fn open(me: &Keys, trust: &Trust, version: &Version, grant: &Grant) -> Result<Zeroizing<Vec<u8>>, Refusal> {
    let package = look_back(me, trust, version, grant)?;
    // Só o que abriu conta como visto: um número falso não trava os próximos.
    trust.saw(&version.place, &hash(&version.content))?;
    Ok(package)
}

/// Libera para mais um computador uma versão que este consegue abrir. Quem chama já comparou o código de `to`.
pub fn release(me: &Keys, trust: &Trust, version: &Version, mine: &Grant, to: &Device) -> Result<Grant, Refusal> {
    // Abre de verdade antes de responder pelo conteúdo com a própria assinatura.
    open(me, trust, version, mine)?;
    let key = unwrap(me, trust, version, mine)?;
    wrap(me, &version.place, &hash(&version.content), &key, to).map_err(Refusal::Failed)
}

/// Um computador que o banco diz estar liberado continua valendo para a próxima versão? Só com a liberação
/// assinada por alguém confirmado aqui. Sem isso, o banco incluiria um computador próprio na lista.
pub fn released_to(me: &Keys, trust: &Trust, place: &Place, content: &[u8; 32], to: &Device, grant: &Grant) -> Result<(), Refusal> {
    if to.org != place.org || grant.by.org != place.org {
        return Err(Refusal::Tampered);
    }
    grant.by.verify(&grant_message(place, &grant.by, to, content, &grant.wrapped), &grant.signature)?;
    if grant.by == me.device || trust.signs(&grant.by).map_err(Refusal::Failed)? { Ok(()) } else { Err(Refusal::Unknown(Box::new(grant.by.clone()))) }
}

// O que este computador confirmou ---------------------------------------------------------------

pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS org_config_trust (
        server TEXT NOT NULL, account TEXT NOT NULL, device BLOB NOT NULL, at INTEGER NOT NULL,
        PRIMARY KEY (server, account, device));
    CREATE TABLE IF NOT EXISTS org_config_seen (
        server TEXT NOT NULL, account TEXT NOT NULL, org TEXT NOT NULL, project TEXT NOT NULL, number INTEGER NOT NULL, content BLOB NOT NULL,
        PRIMARY KEY (server, account, org, project));";

/// Fica só no banco local: a organização não decide em quem este computador confia.
pub struct Trust<'a> {
    pub db: &'a Connection,
    pub server: &'a str,
    /// A conta conectada: outra pessoa no mesmo computador confirma de novo.
    pub account: &'a str,
}

impl Trust<'_> {
    /// Depois de comparar o código de quem libera ou publica. Liberar alguém não o confirma: receber
    /// configurações não dá o direito de responder por elas.
    pub fn confirm(&self, device: &Device) -> Result<(), String> {
        self.db
            .execute("INSERT OR IGNORE INTO org_config_trust (server, account, device, at) VALUES (?1, ?2, ?3, ?4)", params![self.server, self.account, &device.digest()[..], crate::now()])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn signs(&self, device: &Device) -> Result<bool, String> {
        self.db
            .query_row("SELECT 1 FROM org_config_trust WHERE server = ?1 AND account = ?2 AND device = ?3", params![self.server, self.account, &device.digest()[..]], |_| Ok(()))
            .optional()
            .map(|r| r.is_some())
            .map_err(|e| e.to_string())
    }

    /// O número da última versão aberta ou publicada aqui.
    pub fn last(&self, org: &str, project: &str) -> Result<Option<u32>, String> {
        self.db
            .query_row("SELECT number FROM org_config_seen WHERE server = ?1 AND account = ?2 AND org = ?3 AND project = ?4", params![self.server, self.account, org, project], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())
    }

    /// Recusa uma versão mais antiga que a última aberta aqui, ou outra com o mesmo número.
    pub fn saw(&self, place: &Place, content: &[u8; 32]) -> Result<(), Refusal> {
        let failed = |e: rusqlite::Error| Refusal::Failed(e.to_string());
        let known: Option<(u32, Vec<u8>)> = self
            .db
            .query_row("SELECT number, content FROM org_config_seen WHERE server = ?1 AND account = ?2 AND org = ?3 AND project = ?4", params![self.server, self.account, place.org, place.project], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .map_err(failed)?;
        if known.is_some_and(|(number, seen)| place.number < number || place.number == number && seen != content) {
            return Err(Refusal::WentBack);
        }
        self.db
            .execute(
                "INSERT OR REPLACE INTO org_config_seen (server, account, org, project, number, content) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![self.server, self.account, place.org, place.project, place.number, &content[..]],
            )
            .map(|_| ())
            .map_err(failed)
    }
}

#[cfg(test)]
#[path = "config_seal_tests.rs"]
pub(super) mod tests;
