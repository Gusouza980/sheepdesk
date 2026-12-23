//! Web Push feito aqui mesmo, sem serviço no meio: criptografia da mensagem (RFC 8291,
//! `aes128gcm` do RFC 8188) e identificação do remetente por VAPID (RFC 8292, JWT ES256).
//!
//! Só primitivas em Rust puro e auditadas (`p256`, `aes-gcm`, `hkdf`, `sha2`): nada nativo a
//! mais no instalador. Os testes conferem byte a byte os vetores do RFC 8291.
//!
//! A chave privada VAPID nunca sai deste computador: o servidor (Supabase) só guarda a pública.

use aes_gcm::aead::Aead;
use aes_gcm::{Aes128Gcm, KeyInit, Nonce};
use hkdf::Hkdf;
use p256::ecdsa::signature::Signer;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use rand_core::{OsRng, RngCore};
use sha2::Sha256;
use std::time::Duration;

/// Tamanho do registro anunciado no cabeçalho (o RFC 8291 usa 4096).
const RECORD: u32 = 4096;
/// Maior texto aceito: um registro só, com a marca do fim e a etiqueta do AES-GCM.
pub const PLAINTEXT_MAX: usize = 3000;
/// O texto é completado até um múltiplo disto, para o tamanho não entregar o conteúdo.
const PAD_TO: usize = 128;
/// Validade do JWT (o máximo do RFC 8292 é 24 h).
const JWT_SECS: u64 = 12 * 3600;
/// Quem envia (pedido pelo RFC 8292 e exigido por alguns serviços, como o da Apple).
/// É o endereço público do próprio app, não um dado do usuário.
pub const SUBJECT: &str = "https://github.com/Gusouza980/sheepdesk";

// ---------------------------------------------------------------- base64url sem preenchimento

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn b64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        let take = chunk.len() + 1;
        for i in 0..take {
            out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// Aceita base64url (e também o base64 comum, com ou sem `=` no fim). Recusa qualquer outra coisa.
pub fn b64url_decode(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return Err(ts!("Texto base64 inválido", "Invalid base64 text").into()),
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    if bits >= 6 {
        return Err(ts!("Texto base64 inválido", "Invalid base64 text").into());
    }
    Ok(out)
}

// ---------------------------------------------------------------- chaves VAPID

/// O par de chaves que identifica este computador perante os serviços de push.
pub struct Vapid {
    secret: SecretKey,
}

impl Vapid {
    pub fn generate() -> Self {
        Vapid { secret: SecretKey::random(&mut OsRng) }
    }

    /// A chave privada guardada (32 bytes em base64url).
    pub fn from_private(text: &str) -> Result<Self, String> {
        let bytes = b64url_decode(text.trim())?;
        let secret = SecretKey::from_slice(&bytes).map_err(|_| ts!("Chave VAPID guardada inválida", "Invalid stored VAPID key").to_string())?;
        Ok(Vapid { secret })
    }

    pub fn private_b64(&self) -> String {
        b64url(&self.secret.to_bytes())
    }

    /// A pública no formato que o navegador espera em `applicationServerKey` (65 bytes, sem compressão).
    pub fn public_b64(&self) -> String {
        b64url(self.secret.public_key().to_encoded_point(false).as_bytes())
    }

    /// O cabeçalho `Authorization` para um serviço de push (`aud` é a origem do endereço).
    pub fn authorization(&self, audience: &str, now: u64) -> String {
        let header = b64url(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = serde_json::json!({ "aud": audience, "exp": now + JWT_SECS, "sub": SUBJECT });
        let unsigned = format!("{header}.{}", b64url(claims.to_string().as_bytes()));
        let key = p256::ecdsa::SigningKey::from(&self.secret);
        let signature: p256::ecdsa::Signature = key.sign(unsigned.as_bytes());
        format!("vapid t={unsigned}.{}, k={}", b64url(&signature.to_bytes()), self.public_b64())
    }
}

// ---------------------------------------------------------------- criptografia (RFC 8291)

fn hkdf(salt: &[u8], ikm: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    Hkdf::<Sha256>::new(Some(salt), ikm).expand(info, &mut out).expect(ts!("tamanho válido para o HKDF", "valid size for HKDF"));
    out
}

/// Chaves do aparelho que vieram da assinatura (`p256dh` e `auth`), já conferidas.
pub struct Receiver {
    public: PublicKey,
    public_raw: Vec<u8>,
    auth: [u8; 16],
}

impl Receiver {
    pub fn parse(p256dh: &str, auth: &str) -> Result<Self, String> {
        let raw = b64url_decode(p256dh)?;
        if raw.len() != 65 || raw[0] != 4 {
            return Err(ts!("Chave do aparelho inválida", "Invalid device key").into());
        }
        let public = PublicKey::from_sec1_bytes(&raw).map_err(|_| ts!("Chave do aparelho inválida", "Invalid device key").to_string())?;
        let auth: [u8; 16] = b64url_decode(auth)?.try_into().map_err(|_| ts!("Segredo do aparelho inválido", "Invalid device secret").to_string())?;
        Ok(Receiver { public, public_raw: raw, auth })
    }
}

/// Monta o corpo cifrado com uma chave efêmera e um sal dados (os testes usam os do RFC).
fn encrypt_with(receiver: &Receiver, plaintext: &[u8], sender: &SecretKey, salt: &[u8; 16], pad: bool) -> Result<Vec<u8>, String> {
    if plaintext.len() > PLAINTEXT_MAX {
        return Err(ts!("Aviso grande demais", "Notification too large").into());
    }
    let sender_public = sender.public_key().to_encoded_point(false);
    let shared = p256::ecdh::diffie_hellman(sender.to_nonzero_scalar(), receiver.public.as_affine());
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(&receiver.public_raw);
    key_info.extend_from_slice(sender_public.as_bytes());
    let ikm = hkdf(&receiver.auth, shared.raw_secret_bytes(), &key_info, 32);
    let cek = hkdf(salt, &ikm, b"Content-Encoding: aes128gcm\0", 16);
    let nonce = hkdf(salt, &ikm, b"Content-Encoding: nonce\0", 12);
    let mut record = plaintext.to_vec();
    // Fim do último (e único) registro; depois, zeros até um tamanho redondo.
    record.push(2);
    if pad {
        let target = record.len().div_ceil(PAD_TO) * PAD_TO;
        record.resize(target, 0);
    }
    let cipher = Aes128Gcm::new_from_slice(&cek).map_err(|e| e.to_string())?;
    let nonce: [u8; 12] = nonce.try_into().map_err(|_| ts!("Falha ao cifrar o aviso", "Failed to encrypt the notification").to_string())?;
    let sealed = cipher.encrypt(&Nonce::from(nonce), record.as_slice()).map_err(|_| ts!("Falha ao cifrar o aviso", "Failed to encrypt the notification").to_string())?;
    let mut body = Vec::with_capacity(86 + sealed.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&RECORD.to_be_bytes());
    body.push(sender_public.as_bytes().len() as u8);
    body.extend_from_slice(sender_public.as_bytes());
    body.extend_from_slice(&sealed);
    Ok(body)
}

/// Cifra um aviso para um aparelho: chave efêmera e sal novos a cada envio.
pub fn encrypt(receiver: &Receiver, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    encrypt_with(receiver, plaintext, &SecretKey::random(&mut OsRng), &salt, true)
}

// ---------------------------------------------------------------- endereço do serviço de push

/// Serviços de push conhecidos (Chrome/Android, Firefox, Safari/iOS, Edge). O endereço vem do
/// servidor (gravado pelo celular): só vira requisição se for https para um destes, sem porta,
/// usuário ou IP. Assim ninguém usa este computador para chamar outro endereço.
const PUSH_HOSTS: &[&str] = &["fcm.googleapis.com", "android.googleapis.com", "push.services.mozilla.com", "push.apple.com", "notify.windows.com"];

/// Devolve a origem (`https://host`) para o `aud` do JWT, se o endereço for aceito.
pub fn endpoint_origin(endpoint: &str) -> Option<String> {
    if endpoint.len() > 1000 || endpoint.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let rest = endpoint.strip_prefix("https://")?;
    let (authority, path) = rest.split_at(rest.find('/')?);
    if path.len() < 2 {
        return None;
    }
    let host = authority.to_ascii_lowercase();
    if host.is_empty() || host.contains(['@', ':', '[', ']', '%', '\\']) || host.parse::<std::net::Ipv4Addr>().is_ok() || host.ends_with('.') {
        return None;
    }
    let known = PUSH_HOSTS.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")));
    known.then(|| format!("https://{host}"))
}

/// Testes: aceita também um servidor local (http://127.0.0.1:porta).
#[cfg(test)]
pub fn endpoint_origin_test(endpoint: &str) -> Option<String> {
    if let Some(rest) = endpoint.strip_prefix("http://127.0.0.1:") {
        let port: String = rest.chars().take_while(char::is_ascii_digit).collect();
        return Some(format!("http://127.0.0.1:{port}"));
    }
    endpoint_origin(endpoint)
}

/// Urgência do aviso (RFC 8030): aprovação esperando é "high"; o resto, "normal".
pub struct Delivery<'a> {
    pub endpoint: &'a str,
    pub audience: &'a str,
    pub body: Vec<u8>,
    pub ttl: u32,
    pub urgency: &'a str,
    /// Substitui no serviço um aviso ainda não entregue com o mesmo tópico (até 32 caracteres base64url).
    pub topic: Option<String>,
}

/// Envia. Devolve o código HTTP do serviço de push (201 = aceito; 404/410 = assinatura morta).
/// Sem seguir redirecionamentos: o destino é só o endereço conferido.
pub fn send(vapid: &Vapid, delivery: &Delivery, now: u64) -> Result<u16, String> {
    #[allow(deprecated)]
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent("SheepDesk")
        .build()
        .into();
    let mut request = agent
        .post(delivery.endpoint)
        .header("authorization", vapid.authorization(delivery.audience, now))
        .header("ttl", delivery.ttl.to_string())
        .header("urgency", delivery.urgency)
        .header("content-encoding", "aes128gcm")
        .header("content-type", "application/octet-stream");
    if let Some(topic) = &delivery.topic {
        request = request.header("topic", topic.as_str());
    }
    let res = request.send(&delivery.body[..]).map_err(|e| tr!("Sem conexão com o serviço de push: {e}", "No connection to the push service: {e}"))?;
    Ok(res.status().as_u16())
}

/// Tópico curto e estável a partir de uma etiqueta (só caracteres base64url, até 32).
pub fn topic_of(tag: &str) -> String {
    use sha2::Digest;
    b64url(&Sha256::digest(tag.as_bytes())[..18])
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use p256::ecdsa::signature::Verifier;

    /// Decifra como o navegador faria (para os testes conferirem o que foi enviado).
    pub fn decrypt(body: &[u8], ua_private: &[u8], auth: &[u8]) -> Result<Vec<u8>, String> {
        let salt = &body[..16];
        let rs = u32::from_be_bytes(body[16..20].try_into().unwrap());
        assert_eq!(rs, RECORD);
        let idlen = body[20] as usize;
        let sender = PublicKey::from_sec1_bytes(&body[21..21 + idlen]).map_err(|e| e.to_string())?;
        let ua = SecretKey::from_slice(ua_private).map_err(|e| e.to_string())?;
        let ua_public = ua.public_key().to_encoded_point(false);
        let shared = p256::ecdh::diffie_hellman(ua.to_nonzero_scalar(), sender.as_affine());
        let mut key_info = b"WebPush: info\0".to_vec();
        key_info.extend_from_slice(ua_public.as_bytes());
        key_info.extend_from_slice(&body[21..21 + idlen]);
        let ikm = hkdf(auth, shared.raw_secret_bytes(), &key_info, 32);
        let cek = hkdf(salt, &ikm, b"Content-Encoding: aes128gcm\0", 16);
        let nonce = hkdf(salt, &ikm, b"Content-Encoding: nonce\0", 12);
        let cipher = Aes128Gcm::new_from_slice(&cek).unwrap();
        let nonce: [u8; 12] = nonce.try_into().unwrap();
        let mut plain = cipher.decrypt(&Nonce::from(nonce), &body[21 + idlen..]).map_err(|_| "não decifrou".to_string())?;
        while plain.last() == Some(&0) {
            plain.pop();
        }
        assert_eq!(plain.pop(), Some(2), "marca de último registro");
        Ok(plain)
    }

    fn d(text: &str) -> Vec<u8> {
        b64url_decode(&text.replace(' ', "")).unwrap()
    }

    /// RFC 8291, seção 5 e apêndice A: o mesmo resultado, byte a byte.
    #[test]
    fn vetores_do_rfc_8291() {
        let receiver = Receiver::parse("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "BTBZMqHH6r4Tts7J_aSIgg").unwrap();
        let sender = SecretKey::from_slice(&d("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")).unwrap();
        assert_eq!(b64url(sender.public_key().to_encoded_point(false).as_bytes()), "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8");
        // Valores intermediários do apêndice A.
        let shared = p256::ecdh::diffie_hellman(sender.to_nonzero_scalar(), receiver.public.as_affine());
        assert_eq!(b64url(shared.raw_secret_bytes()), "kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs");
        let mut key_info = b"WebPush: info\0".to_vec();
        key_info.extend_from_slice(&receiver.public_raw);
        key_info.extend_from_slice(sender.public_key().to_encoded_point(false).as_bytes());
        assert_eq!(key_info, d("V2ViUHVzaDogaW5mbwAEJXGyvs3942BVGq8e0PTNNmwRzr5VX4m8t7GGpTM5FzFo7OLr4BhZe9MEebhuPI-OztV3ylkYfpJGmQ22ggCLDgT-M_SrDepxkU21WCP3O1SUj0EwbZIHMtu5pZpTKGSCIA5Zent7wmC6HCJ5mFgJkuk5cwAvMBKiiujwa7t45ewP"));
        let ikm = hkdf(&receiver.auth, shared.raw_secret_bytes(), &key_info, 32);
        assert_eq!(b64url(&ikm), "S4lYMb_L0FxCeq0WhDx813KgSYqU26kOyzWUdsXYyrg");
        let salt: [u8; 16] = d("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        assert_eq!(b64url(&hkdf(&salt, &ikm, b"Content-Encoding: aes128gcm\0", 16)), "oIhVW04MRdy2XN9CiKLxTg");
        assert_eq!(b64url(&hkdf(&salt, &ikm, b"Content-Encoding: nonce\0", 12)), "4h_95klXJ5E_qnoN");
        // A mensagem inteira (seção 5), sem o preenchimento extra que o app usa.
        let body = encrypt_with(&receiver, b"When I grow up, I want to be a watermelon", &sender, &salt, false).unwrap();
        assert_eq!(
            b64url(&body),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
        // E o lado do aparelho (com a chave privada do RFC) decifra o que o app envia de verdade.
        let sent = encrypt(&receiver, "olá".as_bytes()).unwrap();
        assert_eq!(sent.len() % 16, (86 + 16) % 16, "preenchido até um tamanho redondo");
        assert_eq!(decrypt(&sent, &d("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94"), &receiver.auth).unwrap(), "olá".as_bytes());
        assert_ne!(encrypt(&receiver, b"x").unwrap()[..16], encrypt(&receiver, b"x").unwrap()[..16], "sal novo a cada envio");
        assert!(encrypt(&receiver, &vec![b'a'; PLAINTEXT_MAX + 1]).is_err());
    }

    /// RFC 8292: JWT ES256 com `aud`, `exp` e `sub`; assinatura confere com a chave pública `k`.
    #[test]
    fn jwt_vapid_es256() {
        let vapid = Vapid::generate();
        let again = Vapid::from_private(&vapid.private_b64()).unwrap();
        assert_eq!(vapid.public_b64(), again.public_b64(), "a chave guardada volta igual");
        assert_eq!(b64url_decode(&vapid.public_b64()).unwrap().len(), 65);
        let header = vapid.authorization("https://fcm.googleapis.com", 1_000);
        let rest = header.strip_prefix("vapid t=").unwrap();
        let (jwt, k) = rest.split_once(", k=").unwrap();
        assert_eq!(k, vapid.public_b64());
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let head: serde_json::Value = serde_json::from_slice(&b64url_decode(parts[0]).unwrap()).unwrap();
        assert_eq!(head, serde_json::json!({ "typ": "JWT", "alg": "ES256" }));
        let claims: serde_json::Value = serde_json::from_slice(&b64url_decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        assert_eq!(claims["exp"], 1_000 + JWT_SECS);
        assert!(claims["exp"].as_u64().unwrap() - 1_000 <= 24 * 3600, "no máximo 24 h");
        assert!(claims["sub"].as_str().unwrap().starts_with("https://"));
        let signature = b64url_decode(parts[2]).unwrap();
        assert_eq!(signature.len(), 64, "r||s, sem DER");
        let public = PublicKey::from_sec1_bytes(&b64url_decode(k).unwrap()).unwrap();
        let verify = p256::ecdsa::VerifyingKey::from(&public);
        let sig = p256::ecdsa::Signature::from_slice(&signature).unwrap();
        verify.verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &sig).expect("assinatura válida");
        assert!(verify.verify(format!("{}.{}x", parts[0], parts[1]).as_bytes(), &sig).is_err());
        assert!(Vapid::from_private("lixo!").is_err() && Vapid::from_private(&b64url(&[0u8; 32])).is_err());
    }

    #[test]
    fn base64url_ida_e_volta() {
        for n in 0..40u8 {
            let bytes: Vec<u8> = (0..n).map(|i| i.wrapping_mul(37).wrapping_add(n)).collect();
            assert_eq!(b64url_decode(&b64url(&bytes)).unwrap(), bytes);
        }
        assert_eq!(b64url(b"\xfb\xff"), "-_8");
        assert_eq!(b64url_decode("-_8").unwrap(), b"\xfb\xff");
        assert_eq!(b64url_decode("+/8=").unwrap(), b"\xfb\xff");
        assert!(b64url_decode("a b").is_err() && b64url_decode("A").is_err());
    }

    #[test]
    fn so_servicos_de_push_conhecidos() {
        for ok in [
            "https://fcm.googleapis.com/fcm/send/abc:def",
            "https://updates.push.services.mozilla.com/wpush/v2/gAAA",
            "https://web.push.apple.com/QOn-abc",
            "https://wns2-par02p.notify.windows.com/w/?token=x",
        ] {
            assert!(endpoint_origin(ok).is_some(), "{ok}");
        }
        assert_eq!(endpoint_origin("https://FCM.googleapis.com/fcm/send/x").unwrap(), "https://fcm.googleapis.com");
        for bad in [
            "http://fcm.googleapis.com/fcm/send/x",
            "https://fcm.googleapis.com.evil.com/x",
            "https://evilfcm.googleapis.com.attacker.net/x",
            "https://notfcm.googleapis.co/x",
            "https://user@fcm.googleapis.com/x",
            "https://fcm.googleapis.com:8443/x",
            "https://127.0.0.1/x",
            "https://[::1]/x",
            "https://localhost/x",
            "https://fcm.googleapis.com/",
            "https://fcm.googleapis.com",
            "https://fcm.googleapis.com/a b",
            "https://xfcm.googleapis.com/x",
            "javascript:alert(1)",
            "",
        ] {
            assert!(endpoint_origin(bad).is_none(), "{bad}");
        }
        assert!(endpoint_origin(&format!("https://fcm.googleapis.com/{}", "a".repeat(1000))).is_none());
    }

    #[test]
    fn chaves_do_aparelho_conferidas() {
        assert!(Receiver::parse("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "BTBZMqHH6r4Tts7J_aSIgg").is_ok());
        // Ponto fora da curva, tamanho errado, segredo curto.
        assert!(Receiver::parse(&b64url(&[4u8; 65]), "BTBZMqHH6r4Tts7J_aSIgg").is_err());
        assert!(Receiver::parse("BCVx", "BTBZMqHH6r4Tts7J_aSIgg").is_err());
        assert!(Receiver::parse("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "BTBZ").is_err());
        assert_eq!(topic_of("ia:123").len(), 24);
        assert!(topic_of("x").chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }
}
