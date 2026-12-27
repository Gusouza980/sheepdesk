//! O projeto Supabase de cada usuário: endereço e chave pública (conferidos aqui), o teste da
//! conexão e o SQL que instala ou atualiza o banco. Não existe projeto padrão: sem isto
//! preenchido, o acesso remoto fica desligado e nada vai à rede.
//!
//! Submódulo de `remote`.

use super::*;

/// As migrações de `supabase/migrations/`, em ordem. A versão do esquema é a posição na lista
/// (a primeira é a 1). Um teste confere que nenhuma ficou de fora.
const MIGRATIONS: &[(&str, &str)] = &[
    ("20261216000000_acoes_remotas", include_str!("../../supabase/migrations/20261216000000_acoes_remotas.sql")),
    ("20261216010000_logs_remotos", include_str!("../../supabase/migrations/20261216010000_logs_remotos.sql")),
    ("20261216020000_um_pedido_por_projeto", include_str!("../../supabase/migrations/20261216020000_um_pedido_por_projeto.sql")),
    ("20261216030000_git_remoto", include_str!("../../supabase/migrations/20261216030000_git_remoto.sql")),
    ("20261216040000_ia_remota", include_str!("../../supabase/migrations/20261216040000_ia_remota.sql")),
    ("20261217000000_ia_branch_base", include_str!("../../supabase/migrations/20261217000000_ia_branch_base.sql")),
    ("20261217100000_acesso_total", include_str!("../../supabase/migrations/20261217100000_acesso_total.sql")),
    ("20261217200000_ia_no_computador", include_str!("../../supabase/migrations/20261217200000_ia_no_computador.sql")),
    ("20261218000000_prs_pelo_celular", include_str!("../../supabase/migrations/20261218000000_prs_pelo_celular.sql")),
    ("20261219000000_push_correcao_tarefas", include_str!("../../supabase/migrations/20261219000000_push_correcao_tarefas.sql")),
    ("20261222000000_versao_do_esquema", include_str!("../../supabase/migrations/20261222000000_versao_do_esquema.sql")),
    ("20261223000000_duas_etapas", include_str!("../../supabase/migrations/20261223000000_duas_etapas.sql")),
    ("20261224000000_resumo_do_dia", include_str!("../../supabase/migrations/20261224000000_resumo_do_dia.sql")),
    ("20261231000000_trabalhos_no_celular", include_str!("../../supabase/migrations/20261231000000_trabalhos_no_celular.sql")),
    ("20270101000000_responder_a_ia", include_str!("../../supabase/migrations/20270101000000_responder_a_ia.sql")),
];

/// A versão do esquema que este app espera.
pub(super) const SCHEMA: u32 = MIGRATIONS.len() as u32;
/// O banco de antes da função de versão: tem as tabelas, mas não diz o número.
const UNVERSIONED: u32 = 10;

pub(super) const NOT_CONFIGURED: crate::i18n::Msg = msg!("Configure o seu projeto Supabase em Acesso remoto", "Set up your Supabase project in Remote access");
pub(super) const NOT_INSTALLED: crate::i18n::Msg = msg!("O banco do seu projeto Supabase ainda não tem as tabelas do SheepDesk. Em Acesso remoto, copie o SQL de instalação e rode no editor SQL do Supabase.", "Your Supabase project's database does not have the SheepDesk tables yet. In Remote access, copy the installation SQL and run it in the Supabase SQL editor.");

/// O projeto do usuário. A chave é a pública (publishable ou anon): quem protege os dados são o
/// login e as regras de RLS. Chave secreta nunca chega aqui.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Server {
    pub url: String,
    pub key: String,
}

impl Server {
    pub fn parse(url: &str, key: &str) -> Result<Self, String> {
        Ok(Server { url: check_url(url, ts!("URL do projeto", "Project URL"))?, key: check_key(key)? })
    }

    /// Mesmo endereço, ou endereços diferentes (domínio próprio) com a mesma chave.
    pub fn same_project(&self, other: &Server) -> bool {
        self.url == other.url || self.key == other.key
    }

    /// Servidor falso dos testes, sem conferência.
    #[cfg(test)]
    pub fn test(url: String) -> Self {
        Server { url, key: "k".into() }
    }

    /// Relê o que está no disco com as mesmas regras: um arquivo editado à mão não passa por cima.
    pub fn checked(self) -> Option<Self> {
        Server::parse(&self.url, &self.key).ok()
    }
}

/// Só a origem: https (http apenas no próprio computador, para testes), sem usuário, senha,
/// caminho, parâmetros ou âncora. Devolve sem barra no fim. O erro nunca repete o que foi digitado.
pub(super) fn check_url(text: &str, what: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(tr!("{what}: preencha o endereço", "{what}: fill in the address"));
    }
    let url = tauri::Url::parse(text).map_err(|_| tr!("{what}: endereço inválido. Exemplo: https://abcdefgh.supabase.co", "{what}: invalid address. Example: https://abcdefgh.supabase.co"))?;
    let host = url.host_str().unwrap_or("");
    let local = matches!(host, "127.0.0.1" | "localhost");
    match url.scheme() {
        "https" => {}
        "http" if local => {}
        "http" => return Err(tr!("{what}: use https:// (http só vale para 127.0.0.1 e localhost)", "{what}: use https:// (http is only valid for 127.0.0.1 and localhost)")),
        _ => return Err(tr!("{what}: o endereço precisa começar com https://", "{what}: the address must start with https://")),
    }
    if !url.username().is_empty() || url.password().is_some() || text.contains('@') {
        return Err(tr!("{what}: não coloque usuário nem senha no endereço", "{what}: do not put a user or password in the address"));
    }
    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return Err(tr!("{what}: use só o endereço, sem nada depois do domínio", "{what}: use only the address, with nothing after the domain"));
    }
    let valid = host.len() <= 253
        && host.split('.').all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        && (local || host.contains('.'));
    if !valid {
        return Err(tr!("{what}: domínio inválido", "{what}: invalid domain"));
    }
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    Ok(format!("{}://{host}{port}", url.scheme()))
}

/// Aceita a chave publishable (`sb_publishable_…`) ou a anon antiga (JWT com role `anon`).
/// Chave secreta passa por cima das regras do banco: recusada, e o erro não a repete.
pub(super) fn check_key(text: &str) -> Result<String, String> {
    const SECRET: crate::i18n::Msg = msg!("Esta é a chave SECRETA do projeto: ela passa por cima de todas as proteções do banco e não pode ser usada aqui. Copie a chave publishable (começa com sb_publishable_). Se colou a secreta em algum lugar público, troque-a no painel do Supabase.", "This is the project's SECRET key: it bypasses all the database protections and cannot be used here. Copy the publishable key (starts with sb_publishable_). If you pasted the secret one anywhere public, rotate it in the Supabase dashboard.");
    let key = text.trim();
    let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if key.is_empty() {
        return Err(ts!("Preencha a chave publishable do projeto", "Fill in the project's publishable key").into());
    }
    if key.starts_with("sb_secret_") {
        return Err(SECRET.into());
    }
    if key.strip_prefix("sb_publishable_").is_some_and(plain) && key.len() <= 200 {
        return Ok(key.into());
    }
    let parts: Vec<&str> = key.split('.').collect();
    if parts.len() == 3 && key.len() <= 2000 && parts.iter().all(|p| plain(p)) {
        let claims: Option<Value> = crate::webpush::b64url_decode(parts[1]).ok().and_then(|b| serde_json::from_slice(&b).ok());
        return match claims.as_ref().and_then(|c| c["role"].as_str()) {
            Some("anon") => Ok(key.into()),
            Some("service_role") => Err(SECRET.into()),
            _ => Err(ts!("Esta chave não é a pública do projeto. Copie a publishable (sb_publishable_…) ou a anon.", "This is not the project's public key. Copy the publishable (sb_publishable_…) or the anon key.").into()),
        };
    }
    Err(ts!("Chave não reconhecida. Copie a publishable (sb_publishable_…) em Project Settings › API Keys.", "Key not recognized. Copy the publishable key (sb_publishable_…) in Project Settings › API Keys.").into())
}

/// Um só comando SQL (tudo ou nada) que serve para projeto vazio e para projeto já instalado:
/// confere a versão do banco e aplica só o que falta. Com `from`, leva só as migrações depois dela.
pub(super) fn schema_sql(from: u32) -> String {
    let mut sql = String::from(ts!("-- SheepDesk: cole no editor SQL do SEU projeto Supabase e execute.\n", "-- SheepDesk: paste into the SQL editor of YOUR Supabase project and run.\n"));
    if from == 0 {
        sql += ts!("-- Instalação completa. Serve para projeto vazio e para atualizar um já instalado.\n", "-- Full installation. Works for an empty project and to update an existing one.\n");
    } else {
        sql += &tr!("-- Atualização da versão {from} para a {SCHEMA}.\n", "-- Update from version {from} to {SCHEMA}.\n");
    }
    sql += ts!("-- Roda tudo ou nada, e pode ser executado de novo sem problema.\n\n", "-- Runs all or nothing, and can be run again without problems.\n\n");
    sql += "do $sheepdesk$\ndeclare\n  v integer;\nbegin\n";
    sql += "  perform pg_advisory_xact_lock(hashtextextended('sheepdesk-schema', 0));\n";
    sql += "  if to_regprocedure('public.sheepdesk_schema_version()') is not null then\n";
    sql += "    execute 'select public.sheepdesk_schema_version()' into v;\n";
    sql += "  elsif to_regclass('public.machines') is not null and to_regclass('public.remote_projects') is not null\n";
    sql += "     and to_regclass('public.pr_requests') is not null and to_regclass('public.push_subscriptions') is not null then\n";
    sql += &format!("    v := {UNVERSIONED};\n");
    sql += "  elsif to_regclass('public.machines') is not null or to_regclass('public.remote_projects') is not null\n";
    sql += "     or to_regclass('public.commands') is not null or to_regclass('public.ai_tasks') is not null then\n";
    sql += ts!("    raise exception 'Este banco tem tabelas com os mesmos nomes das do SheepDesk, mas não é uma instalação completa dele. Nada foi alterado. Use um projeto Supabase só para o SheepDesk.';\n", "    raise exception 'This database has tables with the same names as SheepDesk''s, but it is not a complete SheepDesk installation. Nothing was changed. Use a Supabase project just for SheepDesk.';\n");
    sql += "  else\n    v := 0;\n  end if;\n";
    if from > 0 {
        sql += &tr!("  if v < {from} then\n    raise exception 'O banco está na versão %, e este SQL só atualiza a partir da {from}. Nada foi alterado. Use o SQL de instalação completo.', v;\n  end if;\n", "  if v < {from} then\n    raise exception 'The database is at version %, and this SQL only updates from {from} on. Nothing was changed. Use the full installation SQL.', v;\n  end if;\n");
    }
    for (i, (name, text)) in MIGRATIONS.iter().enumerate().skip(from as usize) {
        let tag = format!("$migracao_{}$", i + 1);
        sql += &format!("\n  -- {name}\n  if v < {} then\n    execute {tag}\n{}\n{tag};\n  end if;\n", i + 1, text.trim_end());
    }
    sql += "end $sheepdesk$;\n\n";
    sql += ts!("-- A API do Supabase relê as tabelas na hora.\nnotify pgrst, 'reload schema';\n\n", "-- The Supabase API reloads the tables right away.\nnotify pgrst, 'reload schema';\n\n");
    sql += &tr!("-- Deve mostrar {SCHEMA}.\nselect public.sheepdesk_schema_version() as versao_do_sheepdesk;\n", "-- Should show {SCHEMA}.\nselect public.sheepdesk_schema_version() as versao_do_sheepdesk;\n");
    sql
}

/// O que se sabe do banco. `Unknown`: ainda não deu para conferir.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "state", content = "version", rename_all = "snake_case")]
pub(super) enum Schema {
    #[default]
    Unknown,
    /// Sem as tabelas do SheepDesk.
    Missing,
    /// Tem as tabelas; a versão só aparece depois de entrar na conta.
    Installed,
    Outdated(u32),
    Current,
    /// O banco é mais novo que este app.
    Newer(u32),
}

impl Schema {
    fn of(version: u32) -> Self {
        match version {
            0 => Schema::Missing,
            v if v < SCHEMA => Schema::Outdated(v),
            v if v > SCHEMA => Schema::Newer(v),
            _ => Schema::Current,
        }
    }
}

/// Resultado do "Testar conexão".
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Check {
    /// Qualquer pessoa pode criar conta neste projeto.
    signups: bool,
    /// Dá para entrar com e-mail e senha.
    email_login: bool,
    pub(super) schema: Schema,
}

pub(crate) fn get(server: &Server, path: &str, body: Option<&str>) -> Result<(u16, Value), String> {
    let agent = crate::http::agent_with(Some(TIMEOUT));
    let url = format!("{}{path}", server.url);
    let sent = match body {
        None => agent.get(url).header("apikey", &server.key).call(),
        Some(b) => agent.post(url).header("apikey", &server.key).header("content-type", "application/json").send(b),
    };
    let mut res = sent.map_err(|e| tr!("Não consegui falar com o projeto: {e}", "Could not reach the project: {e}"))?;
    let status = res.status().as_u16();
    let text = res.body_mut().read_to_string().unwrap_or_default();
    Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

/// Códigos do PostgREST/Postgres para "isso não existe neste banco".
pub(crate) fn missing(body: &Value) -> bool {
    matches!(body["code"].as_str(), Some("PGRST202" | "PGRST205" | "42P01" | "42883"))
}

/// Confere endereço, chave e cadastro público, sem precisar de login.
pub(super) fn check(server: &Server) -> Result<Check, String> {
    let (status, body) = get(server, "/auth/v1/settings", None)?;
    if matches!(status, 401 | 403) {
        return Err(ts!("O projeto respondeu, mas recusou a chave. Confira se a chave publishable é deste projeto.", "The project responded, but refused the key. Check that the publishable key is from this project.").into());
    }
    if status != 200 || !body["external"].is_object() {
        return Err(tr!("O endereço respondeu, mas não parece um projeto Supabase (código {status}). Confira a URL. Projeto pausado também responde assim: reative no painel.", "The address responded, but it does not look like a Supabase project (code {status}). Check the URL. A paused project also responds this way: resume it in the dashboard."));
    }
    // Sem login as tabelas são proibidas; se nem existem, a API diz outra coisa.
    let schema = match get(server, "/rest/v1/machines?select=id&limit=1", None) {
        Ok((_, b)) if missing(&b) => Schema::Missing,
        Ok((_, b)) if b["code"] == "42501" => Schema::Installed,
        _ => Schema::Unknown,
    };
    Ok(Check { signups: body["disable_signup"] != true, email_login: body["external"]["email"] != false, schema })
}

impl Remote {
    /// Lê a versão do banco com a conta conectada e guarda para a tela.
    pub(super) fn read_schema(&self) -> Result<Schema, String> {
        let (status, body) = self.rest_raw("POST", "rpc/sheepdesk_schema_version", json!({}), "return=representation")?;
        let found = if (200..300).contains(&status) {
            Schema::of(body.as_u64().and_then(|v| u32::try_from(v).ok()).ok_or(ts!("O banco respondeu uma versão que não entendi", "The database reported a version that could not be understood"))?)
        } else if missing(&body) {
            // Sem a função: ou o banco é de antes dela, ou está vazio.
            let (status, body) = self.rest_raw("GET", "push_subscriptions?select=id&limit=1", Value::Null, "")?;
            if (200..300).contains(&status) {
                Schema::Outdated(UNVERSIONED)
            } else if missing(&body) {
                Schema::Missing
            } else {
                return Err(crate::http::error_message(&body.to_string()));
            }
        } else {
            return Err(crate::http::error_message(&body.to_string()));
        };
        *self.schema.lock().unwrap() = (found, Some(Instant::now()));
        Ok(found)
    }

    /// Na batida: confere de hora em hora, ou a cada minuto enquanto houver algo a atualizar.
    /// Banco antigo só gera aviso; banco sem as tabelas para o ciclo com uma mensagem clara.
    pub(super) fn schema_beat(&self) -> Result<(), String> {
        let (known, when) = *self.schema.lock().unwrap();
        let wait = match known {
            Schema::Current | Schema::Newer(_) => 3600,
            Schema::Outdated(_) => 60,
            _ => 0,
        };
        let known = if when.is_some_and(|t| t.elapsed() < Duration::from_secs(wait)) { known } else { self.read_schema()? };
        if known == Schema::Missing { Err(NOT_INSTALLED.into()) } else { Ok(()) }
    }
}

#[cfg(test)]
#[path = "remote_server_tests.rs"]
pub(crate) mod tests;
