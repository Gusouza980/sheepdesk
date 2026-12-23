//! O convite que o administrador manda por fora (chat, e-mail...): um texto só, com o endereço do
//! projeto, a chave pública, o e-mail e o código. Colado no app, preenche tudo.

use super::*;

const PREFIX: &str = "SHEEPDESK-ORG-1.";

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Invite {
    pub server: Server,
    pub email: String,
    pub code: String,
}

impl Invite {
    pub fn text(&self) -> String {
        let body = json!({ "u": self.server.url, "k": self.server.key, "e": self.email, "c": self.code });
        format!("{PREFIX}{}", crate::webpush::b64url(body.to_string().as_bytes()))
    }

    /// O texto veio de fora: endereço e chave passam pelas mesmas conferências de quem digita. Aceita
    /// o convite no meio de uma mensagem e quebrado em linhas.
    pub fn parse(text: &str) -> Result<Self, String> {
        let bad = || String::from(ts!("Não reconheci o convite. Copie o texto inteiro, a partir de SHEEPDESK-ORG-1.", "Could not recognize the invitation. Copy the whole text, starting at SHEEPDESK-ORG-1."));
        if text.len() > 20_000 {
            return Err(bad());
        }
        let after = text.split_once(PREFIX).ok_or_else(bad)?.1;
        let is_part = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        // Junta as quebras de linha que o chat pôs no meio, mas para na primeira palavra depois de um espaço.
        let body: String = after.split(|c: char| !(is_part(c) || c == '\n' || c == '\r')).next().unwrap_or("").chars().filter(|c| is_part(*c)).collect();
        let first: String = after.chars().take_while(|c| is_part(*c)).collect();
        let decode = |b: &str| crate::webpush::b64url_decode(b).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        let value = decode(&first).or_else(|| decode(&body)).ok_or_else(bad)?;
        let field = |k: &str| value[k].as_str().unwrap_or("").to_string();
        let server = Server::parse(&field("u"), &field("k"))?;
        let (email, code) = (field("e").trim().to_lowercase(), clean_code(&field("c")));
        if !email.contains('@') || code.is_empty() {
            return Err(bad());
        }
        Ok(Invite { server, email, code })
    }
}

pub(super) fn clean_code(code: &str) -> String {
    code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Invite {
        Invite { server: Server::parse("https://equipe.supabase.co", "sb_publishable_abc").unwrap(), email: "bia@x.com".into(), code: "A1".repeat(16) }
    }

    #[test]
    fn o_convite_vai_e_volta_mesmo_no_meio_de_uma_mensagem() {
        let invite = sample();
        let text = invite.text();
        assert_eq!(Invite::parse(&text).unwrap(), invite);
        assert_eq!(Invite::parse(&format!("Oi Bia! Cole isto no app:\n\n{text}\n\nAbraço, Ana")).unwrap(), invite);
        assert_eq!(Invite::parse(&format!("{text} (vale 7 dias)")).unwrap(), invite);
        let broken: String = text.as_bytes().chunks(40).map(|c| format!("{}\n", String::from_utf8_lossy(c))).collect();
        assert_eq!(Invite::parse(&broken).unwrap(), invite);
    }

    #[test]
    fn convite_estranho_e_recusado() {
        let make = |u: &str, k: &str, e: &str, c: &str| format!("{PREFIX}{}", crate::webpush::b64url(json!({ "u": u, "k": k, "e": e, "c": c }).to_string().as_bytes()));
        for bad in ["", "abc", PREFIX, &format!("{PREFIX}###"), &format!("{PREFIX}abc")] {
            assert!(Invite::parse(bad).is_err(), "{bad}");
        }
        let secret = Invite::parse(&make("https://x.supabase.co", "sb_secret_abcdef", "a@b.c", "AA")).unwrap_err();
        assert!(secret.contains("SECRETA") && !secret.contains("sb_secret_abcdef"));
        assert!(Invite::parse(&make("http://x.supabase.co", "sb_publishable_a", "a@b.c", "AA")).is_err());
        assert!(Invite::parse(&make("https://x.supabase.co", "sb_publishable_a", "", "AA")).is_err());
        assert!(Invite::parse(&make("https://x.supabase.co", "sb_publishable_a", "a@b.c", "")).is_err());
    }
}
