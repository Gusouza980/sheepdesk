//! O projeto Supabase da organização: o SQL que instala ou atualiza o banco, a conferência de cada
//! passo da montagem e a tradução dos erros do banco.

use super::*;

/// As migrações de `supabase-org/migrations/`, em ordem. Nada daqui entra no SQL do acesso remoto
/// pessoal, nem o contrário: são dois projetos Supabase.
pub(super) const MIGRATIONS: &[(&str, &str)] = &[
    ("20261226000000_base", include_str!("../../../supabase-org/migrations/20261226000000_base.sql")),
    ("20261227000000_review", include_str!("../../../supabase-org/migrations/20261227000000_review.sql")),
    ("20261228000000_skills", include_str!("../../../supabase-org/migrations/20261228000000_skills.sql")),
    ("20261229000000_teamwork", include_str!("../../../supabase-org/migrations/20261229000000_teamwork.sql")),
    ("20261230000000_delivery", include_str!("../../../supabase-org/migrations/20261230000000_delivery.sql")),
    ("20270103000000_configs", include_str!("../../../supabase-org/migrations/20270103000000_configs.sql")),
    ("20270110000000_config_left", include_str!("../../../supabase-org/migrations/20270110000000_config_left.sql")),
    ("20270117000000_recipes", include_str!("../../../supabase-org/migrations/20270117000000_recipes.sql")),
];

/// A versão do banco da organização que este app conhece.
pub(super) const SCHEMA: u32 = MIGRATIONS.len() as u32;

/// Nome da função do gancho, como aparece no painel do Supabase.
const HOOK: &str = "sheepdesk_org_before_user_created";

pub(super) const NOT_INSTALLED: Msg = msg!("O banco desta organização ainda não tem as tabelas do SheepDesk. Quem administra precisa rodar o SQL de instalação no Supabase.", "This organization's database does not have the SheepDesk tables yet. Whoever manages it needs to run the installation SQL in Supabase.");
pub(super) const APP_TOO_OLD: Msg = msg!("O banco da organização foi atualizado e não aceita mais esta versão do SheepDesk. Atualize o app para continuar.", "The organization's database was updated and no longer accepts this version of SheepDesk. Update the app to continue.");

/// Um só comando SQL (tudo ou nada), para projeto vazio e para banco já instalado: aplica o que falta.
pub(super) fn schema_sql() -> String {
    let mut sql = String::from(ts!(
        "-- SheepDesk, banco da ORGANIZAÇÃO: cole no editor SQL do projeto Supabase da equipe e execute.\n-- Não use no projeto do seu acesso remoto pessoal.\n-- Instala ou atualiza. Roda tudo ou nada, e pode ser executado de novo sem problema.\n\n",
        "-- SheepDesk, ORGANIZATION database: paste into the SQL editor of the team's Supabase project and run.\n-- Do not use it in your personal remote access project.\n-- Installs or updates. Runs all or nothing, and can be run again without problems.\n\n"
    ));
    let raise = |text: &str| format!("    raise exception '{}';\n", text.replace('\'', "''"));
    sql += "do $sheepdesk$\ndeclare\n  v integer := 0;\n  v_owner name;\nbegin\n";
    sql += "  perform pg_advisory_xact_lock(hashtextextended('sheepdesk-org-schema', 0));\n";
    sql += "  if to_regclass('public.machines') is not null or to_regclass('public.remote_projects') is not null then\n";
    sql += &raise(ts!(
        "Este é um projeto do acesso remoto PESSOAL do SheepDesk. Nada foi alterado. A organização precisa de um projeto Supabase só dela.",
        "This is a PERSONAL remote access project of SheepDesk. Nothing was changed. The organization needs a Supabase project of its own."
    ));
    sql += "  end if;\n  if to_regprocedure('public.sheepdesk_org_schema()') is not null then\n";
    sql += "    execute $q$select (public.sheepdesk_org_schema() ->> 'version')::integer$q$ into v;\n";
    sql += "  elsif to_regclass('public.organizations') is not null or to_regclass('public.org_members') is not null then\n";
    sql += &raise(ts!(
        "Este banco já tem tabelas com os nomes das do SheepDesk. Nada foi alterado. Use um projeto Supabase só para a organização.",
        "This database already has tables with the same names as SheepDesk's. Nothing was changed. Use a Supabase project just for the organization."
    ));
    sql += "  end if;\n  if current_setting('server_version_num')::integer < 150000 or to_regclass('auth.mfa_factors') is null then\n";
    sql += &raise(ts!(
        "Este projeto Supabase é antigo demais (precisa de Postgres 15 e da verificação em duas etapas no Auth). Nada foi alterado. Atualize-o no painel.",
        "This Supabase project is too old (it needs Postgres 15 and two-step verification in Auth). Nothing was changed. Upgrade it in the dashboard."
    ));
    // Só o dono altera o que já existe, e o papel do editor muda entre versões do Studio instalado
    // no próprio servidor (`postgres` ou `supabase_admin`). Atualiza sempre como o dono original.
    sql += &format!("  end if;\n  if v between 1 and {} then\n", SCHEMA - 1);
    sql += "    select t.tableowner into v_owner from pg_catalog.pg_tables t where t.schemaname = 'public' and t.tablename = 'organizations';\n";
    sql += "    if v_owner <> current_user then\n      begin\n        execute format('set local role %I', v_owner);\n      exception when insufficient_privilege then\n";
    sql += &format!(
        "        raise exception '{}', v_owner, current_user, v_owner;\n",
        ts!(
            "As tabelas do SheepDesk são do papel % e este editor usa o papel %. Nada foi alterado. Rode este SQL no terminal do banco: psql -U % -d postgres",
            "SheepDesk''s tables belong to role % and this editor uses role %. Nothing was changed. Run this SQL in the database terminal: psql -U % -d postgres"
        )
    );
    sql += "      end;\n    end if;\n  end if;\n";
    for (i, (name, text)) in MIGRATIONS.iter().enumerate() {
        let tag = format!("$migration_{}$", i + 1);
        sql += &format!("\n  -- {name}\n  if v < {} then\n    execute {tag}\n{}\n{tag};\n  end if;\n", i + 1, text.trim_end());
    }
    sql += "end $sheepdesk$;\n\nnotify pgrst, 'reload schema';\n\n";
    sql += &tr!("-- Deve mostrar {SCHEMA} em \"version\".\n", "-- Should show {SCHEMA} in \"version\".\n");
    sql += "select public.sheepdesk_org_schema() as sheepdesk_org;\n";
    sql
}

/// Um texto como literal de SQL.
fn quote(text: &str) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    format!("'{}'", clean.replace('\'', "''"))
}

/// O comando que só o dono do projeto Supabase consegue rodar: cria a organização e deixa um
/// convite de administrador para `email`. Leva o hash do código, nunca o código.
pub(super) fn first_admin_sql(org: &str, email: &str, code: &str) -> String {
    let mut sql = String::from(ts!(
        "-- SheepDesk: cria a organização e o convite do primeiro administrador.\n-- Vale por 1 dia, só para este e-mail e só no SheepDesk que gerou este comando.\n",
        "-- SheepDesk: creates the organization and the first administrator's invitation.\n-- Valid for 1 day, only for this email and only in the SheepDesk that generated this command.\n"
    ));
    sql += &format!("select sheepdesk_org.bootstrap({}, {}, '{}') as sheepdesk_org;\n", quote(org.trim()), quote(&email.trim().to_lowercase()), code_hash(code));
    sql
}

/// O mesmo cálculo de `sheepdesk_org.code_hash`.
fn code_hash(code: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(code.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// 128 bits do gerador do sistema, no formato que o banco usa.
pub(super) fn new_code() -> String {
    use rand_core::RngCore;
    let mut bytes = [0u8; 16];
    rand_core::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// A mensagem de um código do banco (`sheepdesk_org:<código>`). `None`: não é erro nosso.
pub(super) fn text_of(message: &str) -> Option<String> {
    let code = message.split_once("sheepdesk_org:")?.1;
    let code = code.split(|c: char| !(c.is_ascii_lowercase() || c == '_')).next()?;
    Some(
        match code {
            "signed_out" => ts!("Entre na conta da organização de novo.", "Sign in to the organization account again."),
            "needs_code" => ts!("A sua conta tem verificação em duas etapas: entre de novo com o código do autenticador.", "Your account has two-step verification: sign in again with the code from the authenticator."),
            "mfa_required" => ts!("Esta organização exige a verificação em duas etapas. Ative a sua para continuar.", "This organization requires two-step verification. Turn yours on to continue."),
            "mfa_yourself_first" => ts!("Ative primeiro a sua verificação em duas etapas. Sem ela, exigir de todos trancaria você também.", "Turn on your own two-step verification first. Without it, requiring it from everyone would lock you out too."),
            "not_member" => ts!("Você não faz parte desta organização.", "You are not part of this organization."),
            "forbidden" => ts!("O seu papel na organização não permite isso.", "Your role in the organization does not allow this."),
            "not_found" => ts!("Isso não existe mais, ou não está ao seu alcance. Atualize a tela.", "This no longer exists, or is out of your reach. Refresh the screen."),
            "last_admin" => ts!("A organização não pode ficar sem administrador. Escolha outro antes.", "The organization cannot be left without an administrator. Choose another one first."),
            "invite_invalid" => ts!("Convite não aceito. Confira se o código está completo e se o e-mail é o mesmo do convite. Ele também deixa de valer depois de usado, cancelado ou trocado por um novo.", "Invitation not accepted. Check that the code is complete and that the email is the one that was invited. It also stops working once used, canceled, or replaced by a new one."),
            "invite_expired" => ts!("Este convite venceu. Peça um novo a quem administra a organização.", "This invitation has expired. Ask whoever manages the organization for a new one."),
            "already_member" => ts!("Esta pessoa já faz parte da organização.", "This person is already part of the organization."),
            "bad_name" => ts!("O nome precisa ter de 1 a 80 letras.", "The name must have 1 to 80 characters."),
            "bad_email" => ts!("E-mail inválido.", "Invalid email."),
            "bad_role" => ts!("Papel inválido.", "Invalid role."),
            "bad_days" => ts!("A validade do convite é de 1 a 30 dias.", "The invitation can be valid for 1 to 30 days."),
            "bad_repo" => ts!("O banco não aceitou o endereço deste repositório.", "The database did not accept this repository's address."),
            "name_taken" => ts!("Já existe um com esse nome.", "There is already one with that name."),
            "device_unknown" => ts!("Este computador não está registrado na organização. Registre-o de novo.", "This computer is not registered in the organization. Register it again."),
            "bad_device" => ts!("O banco não aceitou as chaves deste computador.", "The database did not accept this computer's keys."),
            "too_many_devices" => ts!("Você já tem 10 computadores registrados. Tire um que não usa mais.", "You already have 10 registered computers. Remove one you no longer use."),
            "cannot_release" => ts!("Esta pessoa não vê o projeto. Inclua-a no time antes.", "This person does not see the project. Add them to the team first."),
            "config_moved" => ts!("Há uma versão mais nova destas configurações. Atualize e tente de novo.", "There is a newer version of these settings. Refresh and try again."),
            "bad_config" => ts!("O banco não aceitou estas configurações.", "The database did not accept these settings."),
            "no_config" => ts!("Este projeto não tem configurações da equipe.", "This project has no team settings."),
            "already_released" => ts!("Este computador já está liberado.", "This computer is already released."),
            "not_released" => ts!("Este computador não abre a versão atual. Outra pessoa precisa liberar.", "This computer cannot open the current version. Someone else needs to release it."),
            "not_requested" => ts!("Este computador não tem um pedido em aberto.", "This computer has no open request."),
            "bad_settings" => ts!("O banco não aceitou essa configuração de revisão.", "The database did not accept this review setting."),
            "bad_rule" => ts!("A regra precisa ter de 1 a 600 letras.", "The rule must have 1 to 600 characters."),
            "too_many_rules" => ts!("A organização já tem 200 regras. Apague ou junte algumas: com regras demais, a IA segue pior todas elas.", "The organization already has 200 rules. Delete or merge some: with too many, the AI follows all of them worse."),
            "not_reviewer" => ts!("Neste projeto, só tech leads, administradores e quem lidera o time revisam.", "In this project, only tech leads, administrators, and whoever leads the team review."),
            "claimed" => ts!("Outra pessoa já está revisando este PR.", "Someone else is already reviewing this PR."),
            "bad_approval" => ts!("O banco não aceitou essa forma de aprovação.", "The database did not accept this approval setting."),
            "bad_package" => ts!("O banco não aceitou o pacote da skill. Atualize a tela e tente de novo.", "The database did not accept the skill package. Refresh the screen and try again."),
            "bad_path" => ts!("O pacote tem um nome de arquivo que não é aceito.", "The package has a file name that is not accepted."),
            "package_limits" => ts!("A skill passa do limite da biblioteca: 200 arquivos, 1 MB por arquivo e 4 MB no total.", "The skill exceeds the library limit: 200 files, 1 MB per file and 4 MB in total."),
            "library_full" => ts!("A biblioteca da organização está cheia (300 skills ou 200 MB). Quem administra pode excluir skills arquivadas.", "The organization's library is full (300 skills or 200 MB). Whoever manages it can delete archived skills."),
            "skill_exists" => ts!("Já existe uma skill com esse nome neste alcance. Atualize a tela e publique uma versão nova dela.", "There is already a skill with this name in this scope. Refresh the screen and publish a new version of it."),
            "skill_archived" => ts!("Esta skill está arquivada. Reative-a antes de publicar.", "This skill is archived. Restore it before publishing."),
            "same_version" => ts!("O conteúdo é igual ao da última versão publicada.", "The content is the same as the latest published version."),
            "not_pending" => ts!("Esta versão não espera mais aprovação. Atualize a tela.", "This version is no longer waiting for approval. Refresh the screen."),
            "not_available" => ts!("Esta versão não está disponível: foi retirada, recusada ou a skill está arquivada.", "This version is not available: it was withdrawn or rejected, or the skill is archived."),
            "archive_first" => ts!("Arquive a skill antes de excluí-la.", "Archive the skill before deleting it."),
            "kit_scope" => ts!("Nem todos que veem este projeto veem essa skill. Publique-a para o projeto ou para toda a organização.", "Not everyone who sees this project sees that skill. Publish it for the project or for the whole organization."),
            "bad_env" => ts!("O modelo do .env aceita só o nome de cada variável e uma descrição curta, sem sinal de igual e sem nada com cara de senha ou chave.", "The .env template takes only the name of each variable and a short description, with no equals sign and nothing that looks like a password or key."),
            "env_repeated" => ts!("O modelo do .env tem a mesma variável duas vezes no mesmo arquivo.", "The .env template has the same variable twice in the same file."),
            "bad_steps" => ts!("Os primeiros passos passam do limite de 4000 caracteres ou têm caracteres inválidos.", "The first steps exceed the 4000-character limit or contain invalid characters."),
            "bad_recipe" => ts!("O banco não aceitou esta receita. Confira os textos dos passos: sem quebra de linha e sem endereço com senha.", "The database did not accept this recipe. Check the text of the steps: no line breaks and no address with a password."),
            "recipe_moved" => ts!("Outra pessoa mudou a receita deste projeto. Confira a atual antes de publicar a sua.", "Someone else changed this project's recipe. Check the current one before publishing yours."),
            "cannot_receive" => ts!("Esse destino não vê o projeto, então não pode receber a passagem.", "That recipient does not see the project, so they cannot receive the handoff."),
            "bad_handoff" => ts!("A passagem está sem título, longa demais ou com caracteres inválidos.", "The handoff has no title, is too long or contains invalid characters."),
            "handoff_closed" => ts!("Esta passagem foi encerrada. Reabra para responder.", "This handoff is closed. Reopen it to reply."),
            "too_many_handoffs" => ts!("Você já tem 100 passagens guardadas. Apague as que não servem mais.", "You already have 100 stored handoffs. Delete the ones you no longer need."),
            "too_many_replies" => ts!("Esta passagem já tem 100 respostas.", "This handoff already has 100 replies."),
            "bad_day" => ts!("Só dá para publicar o daily dos últimos 7 dias. Confira o relógio do computador.", "You can only publish a daily for the last 7 days. Check this computer's clock."),
            "bad_daily" => ts!("O daily está vazio, longo demais ou com caracteres inválidos.", "The daily is empty, too long or contains invalid characters."),
            "bad_tasks" => ts!("O endereço das tarefas precisa começar com https:// e não pode ter usuário nem senha.", "The task address must start with https:// and cannot have a user or password."),
            "bad_environment" => ts!("O banco não aceitou este ambiente. Confira o nome, a tag ou a branch.", "The database did not accept this environment. Check the name, the tag or the branch."),
            "environment_exists" => ts!("Este projeto já tem um ambiente com esse nome.", "This project already has an environment with that name."),
            "too_many_environments" => ts!("Este projeto já tem 10 ambientes.", "This project already has 10 environments."),
            "bad_server" => ts!("O banco não aceitou este servidor. Confira o nome, o endereço, a porta, as pastas de log e o nome do banco.", "The database did not accept this server. Check the name, the address, the port, the log folders and the database name."),
            "too_many_servers" => ts!("A organização já tem 200 servidores cadastrados.", "The organization already has 200 registered servers."),
            "bad_incident" => ts!("O incidente está sem título, com um texto longo demais ou com caracteres inválidos.", "The incident has no title, a text that is too long or invalid characters."),
            "cannot_own" => ts!("Essa pessoa não vê o projeto, então não pode ser responsável pelo incidente.", "That person does not see the project, so they cannot be responsible for the incident."),
            "incident_changed" => ts!("Outra pessoa mudou este incidente enquanto você editava. Nada foi gravado: copie o que escreveu, atualize e tente de novo.", "Someone else changed this incident while you were editing. Nothing was saved: copy what you wrote, refresh and try again."),
            "incident_closed" => ts!("Este incidente foi encerrado. Reabra para incluir algo.", "This incident is closed. Reopen it to add something."),
            "needs_fix" => ts!("Escreva a correção antes de encerrar: é ela que ajuda quem tiver o mesmo problema.", "Write the fix before closing: that is what helps whoever has the same problem."),
            "too_many_incidents" => ts!("A organização já tem 2000 incidentes guardados. Apague os que não servem mais.", "The organization already has 2000 stored incidents. Delete the ones that are no longer useful."),
            "too_many_notes" => ts!("Este incidente já tem 200 registros.", "This incident already has 200 entries."),
            "kit_full" => ts!("O kit já tem 50 skills.", "The kit already has 50 skills."),
            "immutable" => ts!("Uma versão publicada não pode ser alterada. Publique outra.", "A published version cannot be changed. Publish another one."),
            "bad_pre_review" => ts!("O banco não aceitou o resultado do pré-review.", "The database did not accept the pre-review result."),
            "project_exists" => ts!("Este repositório já está cadastrado na organização. Se você não o vê, peça a um administrador para ligá-lo ao seu time.", "This repository is already registered in the organization. If you don't see it, ask an administrator to link it to your team."),
            _ => return Some(tr!("O banco da organização recusou ({code}).", "The organization's database refused ({code}).")),
        }
        .to_string(),
    )
}

/// O banco comparado com este app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "state", content = "version", rename_all = "snake_case")]
pub(super) enum Schema {
    #[default]
    Unknown,
    Missing,
    /// O app é mais novo: o que já existe funciona, e o administrador deve atualizar o banco.
    Outdated(u32),
    Current,
    /// O banco é mais novo, mas ainda aceita este app.
    Newer(u32),
    /// O banco não aceita mais este app.
    AppTooOld(u32),
}

/// Lê a versão do banco, sem precisar de login.
pub(super) fn schema(server: &Server) -> Result<Schema, Fail> {
    let (status, body) = get(server, "/rest/v1/rpc/sheepdesk_org_schema", Some("{}")).map_err(Fail::Offline)?;
    if missing(&body) {
        return Ok(Schema::Missing);
    }
    let number = |key: &str| body[key].as_u64().and_then(|v| u32::try_from(v).ok());
    match (status, number("version"), number("min_app")) {
        (200, Some(version), Some(min_app)) => Ok(compare(version, min_app)),
        (500.., ..) | (429, ..) => Err(Fail::Offline(tr!("O projeto da organização não respondeu (código {status}).", "The organization's project did not respond (code {status})."))),
        (401 | 403, ..) => Err(Fail::Said(ts!("O projeto recusou a chave. Confira se a chave publishable é deste projeto.", "The project refused the key. Check that the publishable key is from this project.").into())),
        _ => Err(Fail::Said(ts!("O banco respondeu uma versão que não entendi", "The database reported a version that could not be understood").into())),
    }
}

fn compare(version: u32, min_app: u32) -> Schema {
    match version {
        v if min_app > SCHEMA => Schema::AppTooOld(v),
        v if v < SCHEMA => Schema::Outdated(v),
        v if v > SCHEMA => Schema::Newer(v),
        _ => Schema::Current,
    }
}

/// O gancho que só deixa convidado criar conta.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Hook {
    On,
    Off,
    /// Há um gancho ligado, mas não é o do SheepDesk.
    Other,
    /// Não deu para saber (proteção contra robôs no cadastro, limite de tentativas...).
    Unknown,
}

/// Cada passo da montagem, conferido no projeto.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Checks {
    pub(super) schema: Schema,
    /// O cadastro precisa estar aberto: é por ele que o convidado cria a conta.
    pub(super) signups: bool,
    pub(super) email_login: bool,
    /// Com "Confirm email", o Supabase mandaria um e-mail que não chega a quem é de fora.
    pub(super) confirm_email: bool,
    /// Logins que a organização não usa.
    pub(super) anonymous: bool,
    pub(super) hook: Option<Hook>,
    pub(super) hook_name: &'static str,
}

/// Lê as configurações do Auth. Também é a prova de que o endereço e a chave são de um projeto Supabase.
pub(super) fn auth_settings(server: &Server) -> Result<Value, String> {
    let (status, body) = get(server, "/auth/v1/settings", None)?;
    if matches!(status, 401 | 403) {
        return Err(ts!("O projeto respondeu, mas recusou a chave. Confira se a chave publishable é deste projeto.", "The project responded, but refused the key. Check that the publishable key is from this project.").into());
    }
    if status != 200 || !body["external"].is_object() {
        return Err(tr!("O endereço respondeu, mas não parece um projeto Supabase (código {status}). Confira a URL. Projeto pausado também responde assim: reative no painel.", "The address responded, but it does not look like a Supabase project (code {status}). Check the URL. A paused project also responds this way: resume it in the dashboard."));
    }
    Ok(body)
}

pub(super) fn check(server: &Server) -> Result<Checks, String> {
    let settings = auth_settings(server)?;
    let schema = schema(server).map_err(Fail::text)?;
    let signups = settings["disable_signup"] != true;
    let email_login = settings["external"]["email"] != false;
    let installed = !matches!(schema, Schema::Missing | Schema::Unknown);
    Ok(Checks {
        schema,
        signups,
        email_login,
        confirm_email: settings["mailer_autoconfirm"] != true,
        anonymous: settings["external"]["anonymous_users"] == true,
        // Sem cadastro aberto, o Auth recusa antes de chamar o gancho.
        hook: (installed && signups && email_login).then(|| probe_hook(server)),
        hook_name: HOOK,
    })
}

/// O painel não conta se o gancho está ligado, então pergunta ao próprio cadastro, com pedidos que
/// NUNCA criam uma conta:
/// 1. um dado que o Postgres não sabe guardar (o caractere nulo). Com gancho, falha ao chamá-lo;
///    sem gancho, falha ao gravar o usuário. As mensagens são diferentes.
/// 2. só se há algum gancho: um código de convite falso. O do SheepDesk recusa com a mensagem dele.
///    O público longo demais para a coluna impede a gravação se o gancho for outro e deixar passar.
fn probe_hook(server: &Server) -> Hook {
    let attempt = |data: Value, audience: Option<String>| -> Option<String> {
        let agent = crate::http::agent_with(Some(TIMEOUT));
        let email = format!("probe-{}@sheepdesk.invalid", new_code().to_lowercase());
        let body = json!({ "email": email, "password": format!("aA1!{}", new_code()), "data": data });
        let request = agent.post(format!("{}/auth/v1/signup", server.url)).header("apikey", &server.key).header("content-type", "application/json");
        let request = if let Some(a) = audience { request.header("x-jwt-aud", a) } else { request };
        let mut res = request.send(body.to_string()).ok()?;
        let text = res.body_mut().read_to_string().ok()?;
        let value: Value = serde_json::from_str(&text).ok()?;
        ["msg", "message"].iter().find_map(|k| value[*k].as_str()).map(str::to_string)
    };
    let nul = || json!({ "sheepdesk_probe": "\u{0}" });
    match attempt(nul(), None) {
        Some(m) if m.contains("saving new user") => return Hook::Off,
        Some(m) if m.contains("hook") => {}
        _ => return Hook::Unknown,
    }
    match attempt(json!({ "sheepdesk_invite": "probe" }), Some("x".repeat(300))) {
        Some(m) if m.contains("sheepdesk_org:invite_invalid") => Hook::On,
        Some(m) if m.contains("saving new user") || m.contains("hook") => Hook::Other,
        _ => Hook::Unknown,
    }
}
