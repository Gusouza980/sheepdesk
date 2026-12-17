//! Cliente HTTP comum ao GitHub e às APIs de IA.

use std::sync::Arc;
use std::time::Duration;

pub fn agent() -> ureq::Agent {
    agent_with(None)
}

/// Como `agent`, com um limite para a chamada inteira.
pub fn agent_with(total: Option<Duration>) -> ureq::Agent {
    // O provedor `ring` compila sem ferramentas extras no Windows. O aviso de
    // obsolescência é sobre algoritmos pós-quânticos, que o GitHub e as APIs não exigem.
    #[allow(deprecated)]
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        // As mensagens de erro vêm no corpo; quem trata o status é quem chamou.
        .http_status_as_error(false)
        // Repositório renomeado ou transferido responde 301; sem o token, o privado vira 404.
        .redirect_auth_headers(ureq::config::RedirectAuthHeaders::SameHost)
        .timeout_global(total)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(600)))
        .timeout_recv_body(Some(Duration::from_secs(1200)))
        .user_agent("SheepDesk")
        .build()
        .into()
}

/// Endereço de um serviço. Em compilações de depuração pode ser trocado por
/// variável de ambiente, para testar contra um servidor local.
pub fn base(variable: &str, default: &str) -> String {
    if cfg!(debug_assertions) {
        if let Ok(url) = std::env::var(variable) {
            return url;
        }
    }
    default.to_string()
}

/// Mensagem legível a partir do corpo de uma resposta de erro.
pub fn error_message(body: &str) -> String {
    let json: Option<serde_json::Value> = serde_json::from_str(body).ok();
    let found = json.as_ref().and_then(|j| {
        let j = j.get(0).unwrap_or(j);
        j.pointer("/error/message").or_else(|| j.get("message")).or_else(|| j.get("error")).and_then(|v| v.as_str())
    });
    let text = found.unwrap_or(body).trim();
    text.chars().take(400).collect()
}
