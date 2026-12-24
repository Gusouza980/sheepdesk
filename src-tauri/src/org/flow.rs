//! O que as telas da etapa 5 têm em comum: falar com o serviço de um projeto da equipe sem gastar o
//! limite de quem usa o app, e ler o que o time combinou.

use super::*;
use crate::agent_skills::pack;
use crate::assistant::{with_context, Forge};
use crate::team_review::{forge_at, tight};

pub const NEEDS_UPDATE: Msg = msg!("Esta parte precisa da versão 5 do banco da organização. Quem administra precisa rodar o SQL de atualização em Ajustes.", "This part needs version 5 of the organization's database. Whoever manages it needs to run the update SQL in Settings.");
/// Uma leitura destas pode ser grande, mas não pode prender a tela para sempre.
const PATIENCE: Duration = Duration::from_secs(40);

/// Tarefas, ambientes, servidores e incidentes do último estado lido. Banco antigo: diz o que falta.
pub fn state(a: &App) -> Result<Value, String> {
    let view = a.org.view.lock().unwrap();
    let state = &view.snapshot.as_ref().ok_or(SIGNED_OUT)?["delivery"];
    if state.is_object() { Ok(state.clone()) } else { Err(NEEDS_UPDATE.into()) }
}

/// O repositório de um projeto da equipe, no serviço dele. O login só vai para um servidor configurado
/// neste computador: quem confere é `forge_at`.
pub struct Site {
    pub client: Forge,
    pub owner: String,
    pub name: String,
    source: String,
}

impl Site {
    pub fn open(a: &App, project: &TeamProject) -> Result<Site, String> {
        let (client, source, owner, name) = forge_at(a, project)?;
        let client = match client {
            Forge::GitHub(c) => Forge::GitHub(c.with_timeout(PATIENCE)),
            Forge::GitLab(c) => Forge::GitLab(c.with_timeout(PATIENCE)),
        };
        Ok(Site { client, owner, name, source })
    }

    /// Para leituras de várias consultas: exige login e deixa um quinto do limite para o resto do app.
    pub fn roomy(a: &App, project: &TeamProject) -> Result<Site, String> {
        let site = Site::open(a, project)?;
        if site.client.token().is_none() {
            return Err(tr!("Conecte o {} em IA e integrações para ler este projeto.", "Connect {} in AI and integrations to read this project.", site.client.label()));
        }
        if let Some(until) = tight(site.client.rate_limit(), crate::now()) {
            let minutes = (until - crate::now()).max(60) / 60;
            return Err(tr!("Perto do limite de consultas do {}. Tente de novo em {minutes} min.", "Close to the {} request limit. Try again in {minutes} min.", site.client.label()));
        }
        Ok(site)
    }

    /// Faz uma consulta, dizendo no erro qual repositório e qual login foram usados.
    pub fn ask<T>(&self, call: impl FnOnce(&Forge, &str, &str) -> Result<T, String>) -> Result<T, String> {
        call(&self.client, &self.owner, &self.name).map_err(|e| with_context(e, &self.owner, &self.name, &self.source))
    }
}

/// O mesmo trabalho em vários projetos, quatro de cada vez.
pub fn each<T: Send>(projects: &[TeamProject], work: impl Fn(&TeamProject) -> T + Sync) -> Vec<T> {
    let mut out = Vec::new();
    for group in projects.chunks(4) {
        out.extend(std::thread::scope(|s| {
            let jobs: Vec<_> = group.iter().map(|p| s.spawn(|| work(p))).collect();
            jobs.into_iter().filter_map(|j| j.join().ok()).collect::<Vec<_>>()
        }));
    }
    out
}

/// Escrito por outra pessoa: em uma linha e sem caracteres escondidos.
pub fn plain(text: &str) -> String {
    pack::visible(&text.split_whitespace().collect::<Vec<_>>().join(" ")).0
}

#[cfg(test)]
impl Site {
    pub fn fake(client: Forge) -> Site {
        Site { client, owner: "o".into(), name: "r".into(), source: "?".into() }
    }
}
