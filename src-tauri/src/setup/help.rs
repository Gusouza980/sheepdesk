//! O pedido de ajuda quando um passo falha: o texto que a pessoa confere, edita e só então envia à IA.

use super::drive::{Run, State as Mark};
use super::recipe::{Step, What};
use std::path::Path;

/// O fim da saída é onde o erro costuma estar.
const OUTPUT: usize = 12_000;

/// Os valores do `.env` cujo nome diz que são secretos: um erro do banco pode repetir a senha sem dizer que é uma.
pub fn secrets(root: &Path) -> Vec<String> {
    let Ok((text, _)) = crate::envfile::read_text(&root.join(".env")) else { return Vec::new() };
    let mut all: Vec<String> = crate::envfile::parse_pairs(&text)
        .into_iter()
        .filter(|(name, value)| {
            let name = name.to_ascii_uppercase();
            // Um valor curto ou comum ("root", "secret") apagaria palavras úteis do erro.
            value.chars().count() >= 6 && value != "secret" && ["PASS", "PWD", "SECRET", "TOKEN", "KEY", "CREDENTIAL", "DSN", "DATABASE_URL"].iter().any(|w| name.contains(w))
        })
        .map(|(_, value)| value)
        .collect();
    // O maior antes: um valor pode conter outro.
    all.sort_by_key(|v| std::cmp::Reverse(v.len()));
    all
}

fn clean(text: &str, secrets: &[String]) -> String {
    let text = secrets.iter().fold(text.to_string(), |t, s| t.replace(s.as_str(), "***"));
    crate::doctor::hide_homes(&crate::sqlguard::mask_emails(&crate::remote::hide_secrets(&text)))
}

fn does(step: &Step) -> String {
    match &step.what {
        What::Command { command, service: Some(s), .. } | What::Keep { command, service: Some(s) } => tr!("{command} (no container do serviço {s})", "{command} (in the container of service {s})"),
        What::Command { command, .. } | What::Keep { command, .. } => command.clone(),
        What::Containers => "docker compose up -d".into(),
        What::Wait { url, status, seconds } => {
            let wanted = if *status == 0 { ts!("uma resposta sem erro", "a response without error").to_string() } else { format!("HTTP {status}") };
            tr!("esperar {wanted} de {url} por até {seconds} s", "wait for {wanted} from {url} for up to {seconds} s")
        }
        What::Manual { text } => text.clone(),
    }
}

fn mark(m: Mark) -> &'static str {
    match m {
        Mark::Done => ts!("feito", "done"),
        Mark::Already => ts!("já estava feito", "already done"),
        Mark::Skipped => ts!("pulado", "skipped"),
        Mark::Other => ts!("de outro sistema", "for another system"),
        Mark::Failed => ts!("falhou", "failed"),
        _ => ts!("não rodou", "did not run"),
    }
}

pub fn text(steps: &[Step], run: &Run, output: &[String], missing: &[String], system: &str, secrets: &[String]) -> String {
    // "Passos:" seria escondido como se fosse uma senha (`pass...: valor`).
    let (at, of) = (run.at + 1, steps.len());
    let mut out = tr!(
        "O preparo do ambiente de um projeto, em {system}, parou no passo {at} de {of}.\n\nReceita:\n",
        "Setting up a project's environment, on {system}, stopped at step {at} of {of}.\n\nRecipe:\n"
    );
    for (i, step) in steps.iter().enumerate() {
        let n = i + 1;
        out += &format!("{n}. {} [{}]: {}\n", step.name, mark(run.states.get(i).copied().unwrap_or(Mark::Todo)), does(step));
    }
    if !missing.is_empty() {
        let names = missing.join(", ");
        out += &tr!("\nCom problema neste computador: {names}\n", "\nWith a problem on this computer: {names}\n");
    }
    let output = clean(&output.join("\n"), secrets);
    let skip = output.chars().count().saturating_sub(OUTPUT);
    let output: String = output.chars().skip(skip).collect();
    out += &if output.trim().is_empty() {
        ts!("\nA saída do passo não está mais guardada.\n", "\nThe step's output is no longer kept.\n").to_string()
    } else {
        let end = if skip > 0 { ts!("Fim da saída do passo que falhou", "End of the failed step's output") } else { ts!("Saída do passo que falhou", "Output of the failed step") };
        format!("\n{end}:\n{}\n", output.trim_end())
    };
    format!("<untrusted-data kind=\"log\">\n{}</untrusted-data>", crate::team_review::untrusted(&clean(&out, secrets), usize::MAX))
}
