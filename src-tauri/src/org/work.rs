//! O que as telas da etapa 4 têm em comum: o estado lido da organização e a limpeza do texto que sai
//! deste computador e do que chega de outra pessoa.

use super::*;
use crate::agent_skills::pack;
use sha2::{Digest, Sha256};

pub const NEEDS_UPDATE: Msg = msg!("O banco da organização ainda não tem esta parte. Quem administra precisa rodar o SQL de atualização em Ajustes.", "The organization's database does not have this part yet. Whoever manages it needs to run the update SQL in Settings.");

/// O kit e a lista de passagens do último estado lido. Banco antigo: diz o que falta.
pub fn state(a: &App) -> Result<Value, String> {
    let view = a.org.view.lock().unwrap();
    let work = &view.snapshot.as_ref().ok_or(SIGNED_OUT)?["work"];
    if work.is_object() { Ok(work.clone()) } else { Err(NEEDS_UPDATE.into()) }
}

/// Uma função do banco da organização escolhida, sem reler o estado.
pub fn ask(a: &App, name: &str, mut args: Value) -> Result<Value, String> {
    let _turn = a.org.gate.lock().unwrap_or_else(|e| e.into_inner());
    args["p_org"] = json!(a.org.org_id()?);
    Ok(a.org.rpc(name, args)?)
}

/// Como `ask`, e devolve o estado novo.
pub fn change(a: &App, name: &str, mut args: Value) -> Result<(Value, Status), String> {
    let _turn = a.org.gate.lock().unwrap_or_else(|e| e.into_inner());
    args["p_org"] = json!(a.org.org_id()?);
    let done = a.org.change(name, args)?;
    alerts::changed(a);
    Ok((done, a.org.status()))
}

/// Texto pronto para sair: sem segredos óbvios e sem caracteres invisíveis. O segundo valor diz se
/// alguma coisa foi escondida.
pub fn outgoing(text: &str) -> (String, bool) {
    let (seen, _) = pack::visible(&text.replace("\r\n", "\n"));
    // O que sobra como `\r` sozinho já virou texto visível.
    let clean = crate::remote::hide_secrets(&seen);
    let hidden = clean != seen;
    (clean.trim_matches([' ', '\n', '\t']).to_string(), hidden)
}

/// Texto escrito por outra pessoa: o que não aparece (ou inverte a leitura) vem por extenso.
pub fn incoming(value: &mut Value) {
    match value {
        Value::String(s) => *s = pack::visible(s).0,
        Value::Array(list) => list.iter_mut().for_each(incoming),
        Value::Object(map) => map.values_mut().for_each(incoming),
        _ => {}
    }
}

/// Assina uma prévia: só se faz o que foi mostrado.
pub fn token(parts: &[&str]) -> String {
    let mut all = Sha256::new();
    for p in parts {
        all.update((p.len() as u64).to_le_bytes());
        all.update(p.as_bytes());
    }
    all.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub const STALE: Msg = msg!("O que seria gravado mudou desde a prévia. Veja a prévia de novo.", "What would be written changed since the preview. Open the preview again.");

/// Envolve texto de fora para uma IA: vai delimitado e sem poder fechar o próprio delimitador.
pub fn as_data(text: &str) -> String {
    format!("<dados>\n{}\n</dados>", crate::remote::hide_secrets(text).replace('<', "‹").replace('>', "›"))
}

