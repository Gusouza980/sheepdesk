//! Inventário: tudo que as IAs enxergam, com o estado em cada uma. Só lê.

use super::config::{self, Rule, MISSING};
use super::files::{self, Listing};
use super::frontmatter::{self, warn, error, Problem};
use super::places::{self, Env, Found, Origin, Plugin, Root, Tool, AIS};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_SKILL_MD: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AiState {
    pub ai: &'static str,
    /// `on`, `off`, `partial` (só o nome), `manual` (só quando chamada), `ignored` ou `unknown`.
    pub status: &'static str,
    /// Explica o estado em uma frase, quando não é óbvio.
    pub note: String,
    pub can_toggle: bool,
    /// Arquivo que o app altera, ou o motivo de não dar para alterar.
    pub how: String,
    pub revision: String,
    /// O que mais muda junto ao ligar ou desligar.
    pub effects: Vec<String>,
    /// Estimativa do que a skill ocupa em toda conversa.
    pub tokens: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LinkView {
    pub target: String,
    pub broken: bool,
    /// Aponta para fora das pastas conhecidas: o app não abre nem edita.
    pub outside: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkillView {
    pub id: String,
    pub root_id: String,
    pub name: String,
    pub folder: String,
    pub description: String,
    pub tool: Tool,
    pub origin: Origin,
    pub project_id: Option<i64>,
    pub project_name: Option<String>,
    pub home_label: String,
    pub path: String,
    pub link: Option<LinkView>,
    pub plugin: Option<Plugin>,
    pub ais: Vec<AiState>,
    /// Outras skills com o mesmo nome (sem contar links para esta mesma pasta).
    pub same_name: Vec<String>,
    /// Alguma delas tem conteúdo diferente.
    pub divergent: bool,
    /// Outros lugares que chegam a esta mesma pasta por link.
    pub linked_from: Vec<String>,
    pub manual_only: bool,
    /// Estimativa do que entra na conversa quando a skill é usada.
    pub body_tokens: usize,
    pub files: usize,
    pub scripts: usize,
    pub hidden: usize,
    pub problems: Vec<Problem>,
    /// Motivo de ser só leitura. Vazio quando o app pode editar.
    pub read_only: String,
    /// A pasta (ou o link) pode ir para a lixeira do app.
    pub removable: bool,
    pub modified_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Target {
    pub root_id: String,
    pub ai: &'static str,
    pub path: String,
    pub project_id: Option<i64>,
    pub place: String,
    /// IAs que passam a enxergar o que for colocado aqui.
    pub seen_by: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiInfo {
    pub id: &'static str,
    /// A IA tem pasta de configuração nesta máquina.
    pub present: bool,
    pub skills: usize,
    /// De plugins que a IA pode ou não ter ligado: o app não sabe dizer.
    pub unknown: usize,
    /// Peso das skills globais em toda conversa, em tokens estimados.
    pub tokens: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Inventory {
    pub skills: Vec<SkillView>,
    pub targets: Vec<Target>,
    pub ais: Vec<AiInfo>,
    /// Arquivos de configuração que não puderam ser lidos e projetos fora do ar.
    pub notices: Vec<String>,
    pub links: bool,
}

/// Um arquivo de configuração como foi lido agora.
#[derive(Debug, Clone)]
pub struct Config<T> {
    pub path: PathBuf,
    pub revision: String,
    pub data: Result<T, String>,
}

#[derive(Debug, Clone, Default)]
pub struct CodexConfig {
    pub rules: Vec<Rule>,
    pub plugins: HashMap<String, bool>,
    pub plugins_default: Option<bool>,
    pub bundled: bool,
    /// O Codex só manda nome e caminho na lista inicial, a menos que isto seja `false`.
    pub omit_descriptions: bool,
}

fn load<T>(path: PathBuf, empty: T, parse: impl Fn(&str) -> Result<T, String>) -> Config<T> {
    match config::read_text(&path) {
        Ok(None) => Config { path, revision: MISSING.into(), data: Ok(empty) },
        Ok(Some((text, revision))) => {
            let data = parse(&text);
            Config { path, revision, data }
        }
        Err(e) => {
            let reason = e.replace(&format!("{} ", path.display()), "").trim_end_matches('.').to_string();
            Config { path, revision: String::new(), data: Err(reason) }
        }
    }
}

pub fn load_json(path: PathBuf) -> Config<Value> {
    load(path, Value::Object(Default::default()), config::parse_json)
}

pub fn load_codex(path: PathBuf) -> Config<CodexConfig> {
    let empty = CodexConfig { bundled: true, omit_descriptions: true, ..Default::default() };
    load(path, empty, |text| {
        let doc = config::parse_toml(text)?;
        let flag = |a: &str, b: &str, c: Option<&str>| {
            let mut item = doc.get(a)?.get(b)?;
            if let Some(c) = c {
                item = item.get(c)?;
            }
            item.as_bool()
        };
        let mut plugins = HashMap::new();
        if let Some(table) = doc.get("plugins").and_then(|p| p.as_table_like()) {
            for (key, item) in table.iter() {
                if let Some(on) = item.get("enabled").and_then(|e| e.as_bool()) {
                    plugins.insert(key.to_string(), on);
                }
            }
        }
        Ok(CodexConfig {
            rules: config::rules(&doc),
            plugins_default: plugins.remove("_default"),
            plugins,
            bundled: flag("skills", "bundled", Some("enabled")).unwrap_or(true),
            omit_descriptions: flag("features", "omit_skill_descriptions", None).unwrap_or(true),
        })
    })
}

pub struct HomeConfigs {
    pub claude: Config<Value>,
    pub codex: Config<CodexConfig>,
    pub gemini: Config<Value>,
}

pub struct ProjectConfigs {
    pub shared: Config<Value>,
    pub local: Config<Value>,
    /// `.claude` do projeto não leva para fora dele.
    pub safe: bool,
}

pub struct Configs {
    pub homes: Vec<HomeConfigs>,
    pub projects: Vec<ProjectConfigs>,
}

pub fn load_configs(env: &Env) -> Configs {
    Configs {
        homes: env
            .homes
            .iter()
            .map(|h| HomeConfigs {
                claude: load_json(h.dir.join(".claude").join("settings.json")),
                codex: load_codex(h.dir.join(".codex").join("config.toml")),
                gemini: load_json(h.dir.join(".gemini").join("settings.json")),
            })
            .collect(),
        projects: env
            .projects
            .iter()
            .map(|p| {
                let dir = p.dir.join(".claude");
                let local = dir.join("settings.local.json");
                // Em repositório de terceiros, um link aqui levaria a gravação para outro lugar.
                let is_link = fs::symlink_metadata(&local).is_ok_and(|m| m.is_symlink());
                ProjectConfigs { shared: load_json(dir.join("settings.json")), safe: !is_link && places::stays_inside(&p.dir, &local), local: load_json(local) }
            })
            .collect(),
    }
}

fn entry<'a>(config: &'a Config<Value>, field: &str, key: &str) -> Option<&'a Value> {
    config.data.as_ref().ok()?.get(field)?.get(key)
}

/// `skillOverrides` do Claude Code: local do projeto, projeto e usuário, nessa ordem.
pub fn claude_override(configs: &Configs, home: usize, project: Option<usize>, folder: &str) -> Option<String> {
    let mut files: Vec<&Config<Value>> = Vec::new();
    if let Some(p) = project.and_then(|p| configs.projects.get(p)) {
        files.extend([&p.local, &p.shared]);
    }
    files.push(&configs.homes[home].claude);
    files.iter().find_map(|c| entry(c, "skillOverrides", folder)?.as_str().map(str::to_string))
}

/// Tudo que o app sabe de uma skill antes de cruzar com as outras.
pub struct Scanned {
    pub root: Root,
    pub found: Found,
    pub parsed: frontmatter::Parsed,
    pub listing: Listing,
    pub folder: String,
    /// O `SKILL.md` é um arquivo comum dentro da pasta.
    pub regular: bool,
    pub outside: bool,
    /// O `agents/openai.yaml` pede ao Codex uso só manual.
    pub codex_manual: bool,
}

impl Scanned {
    pub fn id(&self) -> String {
        format!("{}|{}", self.root.id, self.found.rel)
    }

    pub fn name(&self) -> String {
        self.parsed.name.clone().unwrap_or_else(|| self.folder.clone())
    }

    /// Caminhos do `SKILL.md` que uma regra do Codex pode usar; o primeiro é o que o app grava.
    pub fn codex_paths(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for dir in [self.found.real.as_deref(), Some(self.found.path.as_path())].into_iter().flatten() {
            let path = places::agent_path(&dir.join("SKILL.md"));
            if !out.contains(&path) {
                out.push(path);
            }
        }
        out
    }
}

pub fn read_skill_md(dir: &Path) -> Result<String, String> {
    let path = dir.join("SKILL.md");
    let meta = fs::symlink_metadata(&path).map_err(|_| "O arquivo SKILL.md não existe.")?;
    if meta.is_symlink() {
        return Err("O SKILL.md é um link: Claude Code e Codex não carregam a skill assim.".into());
    }
    if !meta.is_file() || meta.len() > MAX_SKILL_MD {
        return Err("O SKILL.md não é um arquivo de texto comum ou é grande demais.".into());
    }
    let bytes = fs::read(&path).map_err(|e| format!("Não foi possível ler o SKILL.md: {e}"))?;
    String::from_utf8(bytes).map_err(|_| "O SKILL.md não está em UTF-8.".into())
}

pub fn scan_one(root: &Root, found: Found, known: &[PathBuf]) -> Scanned {
    let folder = found.rel.rsplit('/').next().unwrap_or(&found.rel).to_string();
    let outside = found.real.as_ref().is_some_and(|r| !places::is_known(known, r));
    let (parsed, regular) = match &found.real {
        None => (frontmatter::Parsed { error: Some("Link quebrado: a pasta de destino não existe.".into()), ..Default::default() }, false),
        Some(dir) => match read_skill_md(dir) {
            Ok(text) => (frontmatter::parse(&text), true),
            Err(e) => (frontmatter::Parsed { error: Some(e), ..Default::default() }, false),
        },
    };
    // Fora das pastas conhecidas só o nome e a descrição interessam; o conteúdo não é percorrido.
    let listing = match &found.real {
        Some(dir) if !outside => files::list(dir),
        _ => Listing::default(),
    };
    let codex_manual = listing.files.iter().any(|f| f.path == "agents/openai.yaml" && !f.link)
        && found
            .real
            .as_ref()
            .and_then(|dir| files::read(dir, &["agents", "openai.yaml"]).ok()?.text)
            .is_some_and(|yaml| frontmatter::codex_manual(&yaml));
    Scanned { root: root.clone(), found, parsed, listing, folder, regular, outside, codex_manual }
}

pub fn scan(roots: &[Root]) -> Vec<Scanned> {
    let known = places::known_dirs(roots);
    roots
        .iter()
        .flat_map(|root| places::find(root).into_iter().map(move |f| (root, f)))
        .map(|(root, found)| scan_one(root, found, &known))
        .collect()
}

fn tokens(chars: usize) -> usize {
    chars.div_ceil(4)
}

pub fn ai_name(ai: &str) -> &'static str {
    match ai {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "cursor" => "Cursor",
        _ => "Gemini",
    }
}

fn plugin_how(ai: &str, plugin: &Plugin) -> String {
    match ai {
        "claude" if plugin.key.ends_with("@claude.ai") => {
            format!("O plugin {} vem da sua conta do claude.ai; desligue por lá ou em /plugin no Claude Code.", plugin.name)
        }
        "claude" => format!("Vem de um plugin. Para desligar, use /plugin no Claude Code ou rode: claude plugin disable {}", plugin.key),
        "codex" => format!("Vem do plugin {}. Para desligar, use /plugins no Codex.", plugin.name),
        _ => format!("Vem do plugin {}. Para desligar, abra Customize no Cursor.", plugin.name),
    }
}

fn state_of(ai: &'static str, s: &Scanned, env: &Env, configs: &Configs) -> AiState {
    let home = &configs.homes[s.root.home];
    let mut st = AiState {
        ai,
        status: "on",
        note: String::new(),
        can_toggle: false,
        how: String::new(),
        revision: String::new(),
        effects: Vec::new(),
        tokens: 0,
    };
    let description = s.parsed.description.as_deref().unwrap_or("").chars().count();
    let when = s.parsed.when_to_use.as_deref().unwrap_or("").chars().count();
    let label = s.name().chars().count();

    match ai {
        "claude" => {
            let own = s.root.project.and_then(|p| configs.projects.get(p));
            let file = own.map_or(&home.claude, |p| &p.local);
            if s.root.origin == Origin::Plugin {
                let plugin = s.root.plugin.as_ref();
                let key = plugin.map_or("", |p| p.key.as_str());
                if !key.ends_with("@claude.ai") {
                    let on = entry(&home.claude, "enabledPlugins", key).and_then(Value::as_bool).unwrap_or(false);
                    if !on {
                        st.status = "off";
                        st.note = "O plugin está desligado nas configurações do usuário.".into();
                    }
                }
                st.how = plugin.map(|p| plugin_how(ai, p)).unwrap_or_default();
            } else {
                match claude_override(configs, s.root.home, s.root.project, &s.folder).as_deref() {
                    Some("off") => st.status = "off",
                    Some("name-only") => {
                        st.status = "partial";
                        st.note = "O Claude vê só o nome, sem a descrição.".into();
                    }
                    Some("user-invocable-only") => {
                        st.status = "manual";
                        st.note = format!("Só entra quando você digita /{}.", s.folder);
                    }
                    _ => {}
                }
                st.how = match s.root.origin {
                    Origin::Synced => "Sincronizada da sua conta do claude.ai; ligue ou desligue nas configurações de skills do claude.ai.".into(),
                    Origin::System => "Instalada pelo administrador da máquina.".into(),
                    _ => {
                        let blocked = own.is_some_and(|p| !p.safe);
                        match &file.data {
                            _ if blocked => "O .claude/settings.local.json do projeto passa por um link; o app não grava nele.".into(),
                            Err(e) => format!("{} {e}; corrija o arquivo para ligar ou desligar por aqui.", places::shown(env, &file.path)),
                            Ok(_) => {
                                st.can_toggle = true;
                                st.revision = file.revision.clone();
                                format!("skillOverrides em {}", places::shown(env, &file.path))
                            }
                        }
                    }
                };
                if file.data.is_err() || home.claude.data.is_err() {
                    st.status = "unknown";
                    st.note = "Não dá para saber: a configuração não pôde ser lida.".into();
                }
            }
            if st.status == "on" && s.parsed.manual_only {
                st.status = "manual";
                st.note = "O próprio arquivo pede uso só manual (disable-model-invocation).".into();
            }
            if !s.regular {
                st.status = "ignored";
                st.note = "O Claude Code não carrega a skill deste jeito.".into();
                st.can_toggle = false;
            }
            st.tokens = match st.status {
                "on" => tokens(label + (description + when).min(frontmatter::CLAUDE_LISTING_CAP)),
                "partial" => tokens(label),
                _ => 0,
            };
        }
        "codex" => {
            let file = &home.codex;
            let mut omit = true;
            match &file.data {
                Err(e) => {
                    st.status = "unknown";
                    st.note = "Não dá para saber: a configuração não pôde ser lida.".into();
                    st.how = format!("{} {e}; corrija o arquivo para ligar ou desligar por aqui.", places::shown(env, &file.path));
                }
                Ok(cfg) => {
                    omit = cfg.omit_descriptions;
                    if config::rule_state(&cfg.rules, &s.codex_paths(), &s.name()) == Some(false) {
                        st.status = "off";
                    }
                    match (&s.root.origin, &s.root.plugin) {
                        (Origin::Plugin, Some(plugin)) => {
                            match cfg.plugins.get(&plugin.key).copied().or(cfg.plugins_default) {
                                Some(false) => {
                                    st.status = "off";
                                    st.note = "O plugin está desligado no config.toml.".into();
                                }
                                Some(true) => {}
                                None if st.status == "on" => {
                                    st.status = "unknown";
                                    st.note = "O plugin está baixado, mas o Codex decide pela conta se ele fica ligado.".into();
                                }
                                None => {}
                            }
                            st.how = plugin_how(ai, plugin);
                        }
                        (Origin::System, _) => {
                            if !cfg.bundled {
                                st.status = "off";
                                st.note = "As skills embutidas estão desligadas em [skills.bundled].".into();
                            }
                            st.how = "Embutida no Codex. Para desligar todas: [skills.bundled] enabled = false no config.toml.".into();
                        }
                        _ => {
                            st.can_toggle = true;
                            st.revision = file.revision.clone();
                            st.how = format!("[[skills.config]] em {}", places::shown(env, &file.path));
                        }
                    }
                }
            }
            if !s.regular || s.parsed.error.is_none() && s.parsed.description.is_none() {
                st.status = "ignored";
                st.note = "O Codex não carrega a skill deste jeito.".into();
                st.can_toggle = false;
            }
            if st.status == "on" && s.codex_manual {
                st.status = "manual";
                st.note = format!("Só entra quando você chama ${} (agents/openai.yaml).", s.name());
            }
            if st.status == "on" {
                let place = s.found.rel.chars().count() + 24;
                st.tokens = tokens(label + place + if omit { 0 } else { description });
            }
        }
        "cursor" => {
            if s.root.origin == Origin::Plugin {
                st.status = "unknown";
                st.note = "O Cursor não guarda num arquivo documentado se o plugin está ligado.".into();
                st.how = s.root.plugin.as_ref().map(|p| plugin_how(ai, p)).unwrap_or_default();
            } else {
                st.how = "O Cursor não tem como desligar uma skill só para ele.".into();
                if s.root.tool == Tool::Claude || s.root.tool == Tool::Codex {
                    st.note = "Lida por compatibilidade, se “Include Third-Party Plugins, Skills, and Other Configs” estiver ligado no Cursor (vem ligado).".into();
                }
            }
            if s.parsed.manual_only && st.status == "on" {
                st.status = "manual";
                st.note = "O próprio arquivo pede uso só manual (disable-model-invocation).".into();
            }
            if s.found.real.is_none() {
                st.status = "ignored";
            }
            if st.status == "on" {
                st.tokens = tokens(label + description);
            }
        }
        _ => {
            let disabled = home.gemini.data.as_ref().ok().and_then(|v| v.pointer("/skills/disabled")).and_then(Value::as_array);
            if disabled.is_some_and(|d| d.iter().any(|n| n.as_str() == Some(s.name().as_str()))) {
                st.status = "off";
            }
            st.how = format!("Use no Gemini: gemini skills disable {} (o app não grava aqui porque isso não foi conferido com o Gemini instalado).", s.name());
            if s.found.real.is_none() {
                st.status = "ignored";
            }
            if st.status == "on" {
                st.tokens = tokens(label + description);
            }
        }
    }
    st
}

fn place_name(env: &Env, s: &Scanned) -> String {
    match s.root.project.and_then(|p| env.projects.get(p)) {
        Some(p) => format!("projeto {}", p.name),
        None if env.homes[s.root.home].label.is_empty() => "global".into(),
        None => format!("global em {}", env.homes[s.root.home].label),
    }
}

/// O que muda junto ao ligar ou desligar, para a pessoa saber antes de clicar.
fn effects(ai: &str, s: &Scanned, all: &[Scanned], env: &Env, configs: &Configs) -> Vec<String> {
    let mut out = Vec::new();
    match ai {
        "claude" => {
            // `skillOverrides` vale pelo nome da pasta, não pelo caminho.
            for other in all.iter().filter(|o| o.root.tool == Tool::Claude && o.root.writable() && o.root.home == s.root.home && o.folder == s.folder && o.id() != s.id()) {
                let reached = match (s.root.project, other.root.project) {
                    (None, Some(p)) => {
                        let c = &configs.projects[p];
                        entry(&c.local, "skillOverrides", &s.folder).is_none() && entry(&c.shared, "skillOverrides", &s.folder).is_none()
                    }
                    (Some(_), None) => true,
                    _ => false,
                };
                if reached {
                    out.push(if s.root.project.is_some() {
                        format!("Neste projeto, vale também para a skill global {} (o Claude Code usa o nome da pasta).", s.folder)
                    } else {
                        format!("Vale também para a {} do {} (o Claude Code usa o nome da pasta).", s.folder, place_name(env, other))
                    });
                }
            }
            if s.root.project.is_none() {
                for (p, c) in configs.projects.iter().enumerate().filter(|(p, _)| env.projects[*p].home == s.root.home) {
                    if entry(&c.local, "skillOverrides", &s.folder).or_else(|| entry(&c.shared, "skillOverrides", &s.folder)).is_some() {
                        out.push(format!("O projeto {} tem configuração própria para {}, que continua valendo lá.", env.projects[p].name, s.folder));
                    }
                }
            }
        }
        "codex" => {
            // Uma pasta só, vários caminhos: a regra vale para todos.
            for other in all.iter().filter(|o| o.id() != s.id() && s.found.real.is_some() && o.found.real == s.found.real && places::sees("codex", &o.root, &o.found.rel, o.found.depth)) {
                out.push(format!("Vale também para {}, que leva à mesma pasta.", places::shown(env, &other.found.path)));
            }
        }
        _ => {}
    }
    let others: Vec<&str> = AIS
        .into_iter()
        .filter(|o| *o != ai && places::sees(o, &s.root, &s.found.rel, s.found.depth) && present(env, s.root.home, o))
        .map(ai_name)
        .collect();
    if !others.is_empty() {
        let names = others.join(" e no ");
        let read = if others.len() > 1 { "também leem" } else { "também lê" };
        out.push(if ai == "cursor" {
            format!("Mudar ou remover o arquivo afeta também o {}.", others.join(" e o "))
        } else {
            format!("Não muda nada no {names}, que {read} esta pasta.")
        });
    }
    out
}

pub fn join(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_string(),
        [head @ .., last] => format!("{} e {last}", head.join(", ")),
    }
}

/// A IA deixou a pasta de configuração dela neste home.
pub fn present(env: &Env, home: usize, ai: &str) -> bool {
    env.homes.get(home).is_some_and(|h| h.dir.join(format!(".{ai}")).is_dir())
}

pub fn read_only(s: &Scanned) -> String {
    match s.root.origin {
        Origin::Plugin => "Skill de plugin: só leitura. Uma edição seria perdida na próxima atualização.".into(),
        Origin::Synced => "Sincronizada da sua conta do claude.ai: só leitura. Edite no claude.ai.".into(),
        Origin::System => "Embutida ou instalada pelo sistema: só leitura.".into(),
        _ if s.found.real.is_none() => "Link quebrado.".into(),
        _ if s.outside => "É um link para fora das pastas de skills conhecidas; o app não abre nem edita o conteúdo.".into(),
        _ if !s.regular => "O SKILL.md não é um arquivo de texto comum.".into(),
        _ => String::new(),
    }
}

/// A pasta real desta skill pertence a uma origem que o app não altera (link para plugin, por exemplo).
fn real_is_protected(s: &Scanned, roots: &[Root]) -> bool {
    let Some(real) = &s.found.real else { return true };
    !roots.iter().filter(|r| r.writable()).any(|r| fs::canonicalize(&r.dir).is_ok_and(|dir| {
        real.strip_prefix(&dir).is_ok_and(|rest| {
            let first = rest.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
            !first.is_empty() && !first.starts_with('.') && !(r.tool == Tool::Claude && first.eq_ignore_ascii_case("synced"))
        })
    }))
}

pub fn editable(s: &Scanned, roots: &[Root]) -> Result<(), String> {
    let reason = read_only(s);
    if !reason.is_empty() {
        return Err(reason);
    }
    if real_is_protected(s, roots) {
        return Err("É um link para uma skill só leitura (plugin, sincronizada ou do sistema).".into());
    }
    Ok(())
}

pub fn build(env: &Env) -> Inventory {
    let roots = places::roots(env);
    let configs = load_configs(env);
    let all = scan(&roots);

    // Mesma pasta por caminhos diferentes não é repetição.
    let mut by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut by_real: HashMap<&Path, Vec<usize>> = HashMap::new();
    for (i, s) in all.iter().enumerate() {
        if let Some(real) = &s.found.real {
            by_name.entry(s.name()).or_default().push(i);
            by_real.entry(real.as_path()).or_default().push(i);
        }
    }
    let mut prints: HashMap<usize, Option<String>> = HashMap::new();
    for group in by_name.values().filter(|g| g.len() > 1) {
        for i in group {
            let s = &all[*i];
            let print = s.found.real.as_deref().filter(|_| !s.outside).and_then(|dir| files::fingerprint(dir, &s.listing));
            prints.insert(*i, print);
        }
    }

    let mut skills = Vec::with_capacity(all.len());
    for (i, s) in all.iter().enumerate() {
        let twins: Vec<usize> = by_name
            .get(&s.name())
            .into_iter()
            .flatten()
            .copied()
            // Projetos diferentes não se cruzam: cada um só vê o próprio e o global.
            .filter(|o| *o != i && all[*o].found.real != s.found.real && all[*o].root.home == s.root.home)
            .filter(|o| s.root.project.is_none() || all[*o].root.project.is_none() || s.root.project == all[*o].root.project)
            .collect();
        let divergent = twins.iter().any(|o| match (prints.get(&i), prints.get(o)) {
            (Some(Some(a)), Some(Some(b))) => a != b,
            _ => false,
        });
        let mut problems = match (&s.parsed.error, s.regular) {
            (Some(e), false) => vec![error(e.clone())],
            _ => frontmatter::check(&s.parsed, &s.folder),
        };
        let broken = s.listing.files.iter().filter(|f| f.broken).count();
        if broken > 0 {
            problems.push(warn(format!("{broken} {} dentro da pasta.", if broken == 1 { "link quebrado" } else { "links quebrados" })));
        }
        let scripts = s.listing.files.iter().filter(|f| f.script).count();
        if scripts > 0 {
            problems.push(warn(format!("Inclui {scripts} {} que a IA pode executar.", if scripts == 1 { "script" } else { "scripts" })));
        }
        if s.found.depth > 1 && s.root.tool == Tool::Claude && s.root.writable() {
            problems.push(warn("Está numa subpasta: o Claude Code só lê o primeiro nível."));
        }
        let ais = AIS
            .into_iter()
            .filter(|ai| places::sees(ai, &s.root, &s.found.rel, s.found.depth))
            .filter(|ai| *ai != "gemini" || present(env, s.root.home, ai))
            .map(|ai| {
                let mut st = state_of(ai, s, env, &configs);
                if ai == "claude" && st.status != "off" && s.root.project.is_some() {
                    let hidden = all.iter().any(|o| o.root.tool == Tool::Claude && o.root.origin == Origin::User && o.root.home == s.root.home && o.found.depth == 1 && o.folder == s.folder && o.found.real != s.found.real);
                    if hidden {
                        st.note = "Existe uma global com o mesmo nome, e é ela que o Claude Code usa.".into();
                        st.tokens = 0;
                    }
                }
                if st.can_toggle || ai == "cursor" && s.root.writable() {
                    st.effects = effects(ai, s, &all, env, &configs);
                }
                st
            })
            .collect();
        let project = s.root.project.and_then(|p| env.projects.get(p));
        let read_only = editable(s, &roots).err().unwrap_or_default();
        let meta = s.found.real.as_ref().and_then(|r| fs::metadata(r.join("SKILL.md")).ok());
        skills.push(SkillView {
            id: s.id(),
            root_id: s.root.id.clone(),
            name: s.name(),
            folder: s.folder.clone(),
            description: s.parsed.description.clone().unwrap_or_default(),
            tool: s.root.tool,
            origin: s.root.origin,
            project_id: project.map(|p| p.id),
            project_name: project.map(|p| p.name.clone()),
            home_label: env.homes.get(s.root.home).map(|h| h.label.clone()).unwrap_or_default(),
            path: places::shown(env, &s.found.path),
            link: s.found.link.then(|| LinkView {
                target: s.found.real.as_ref().map_or_else(
                    || fs::read_link(&s.found.path).map(|t| t.to_string_lossy().into_owned()).unwrap_or_default(),
                    |r| places::shown(env, r),
                ),
                broken: s.found.real.is_none(),
                outside: s.outside,
            }),
            plugin: s.root.plugin.clone(),
            ais,
            same_name: twins.iter().map(|o| all[*o].id()).collect(),
            divergent,
            linked_from: s
                .found
                .real
                .as_deref()
                .and_then(|r| by_real.get(r))
                .into_iter()
                .flatten()
                .filter(|o| **o != i)
                .map(|o| places::shown(env, &all[*o].found.path))
                .collect(),
            manual_only: s.parsed.manual_only,
            body_tokens: tokens(s.parsed.body.chars().count()),
            files: s.listing.files.len(),
            scripts,
            hidden: s.listing.hidden,
            problems,
            read_only,
            removable: s.root.writable(),
            modified_at: meta
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64),
        });
    }

    let mut targets = Vec::new();
    for root in roots.iter().filter(|r| r.writable()) {
        let Some(ai) = AIS.into_iter().find(|ai| places::home_of(ai) == Some(root.tool)) else { continue };
        if ai == "gemini" && !present(env, root.home, ai) {
            continue;
        }
        let project = root.project.and_then(|p| env.projects.get(p));
        targets.push(Target {
            root_id: root.id.clone(),
            ai,
            path: places::shown(env, &root.dir),
            project_id: project.map(|p| p.id),
            place: match project {
                Some(p) => p.name.clone(),
                None if env.homes[root.home].label.is_empty() => "Global".into(),
                None => format!("Global · {}", env.homes[root.home].label),
            },
            seen_by: AIS.into_iter().filter(|a| places::sees(a, root, "x", 1) && (*a != "gemini" || present(env, root.home, a))).collect(),
        });
    }

    let ais = AIS
        .into_iter()
        .map(|ai| {
            let seen: Vec<(&SkillView, &AiState)> = skills.iter().filter_map(|s| s.ais.iter().find(|a| a.ai == ai).map(|a| (s, a))).collect();
            AiInfo {
                id: ai,
                present: (0..env.homes.len()).any(|h| present(env, h, ai)),
                skills: seen.iter().filter(|(_, a)| matches!(a.status, "on" | "partial" | "manual")).count(),
                unknown: seen.iter().filter(|(_, a)| a.status == "unknown").count(),
                tokens: seen.iter().filter(|(s, _)| s.project_id.is_none()).map(|(_, a)| a.tokens).sum(),
            }
        })
        .filter(|a| a.id != "gemini" || a.present)
        .collect();

    let mut notices = Vec::new();
    let mut note = |path: &Path, e: &str| notices.push(format!("{}: {e}. As opções de ligar e desligar que dependem dele ficam bloqueadas.", places::shown(env, path)));
    for h in &configs.homes {
        for c in [&h.claude, &h.gemini] {
            if let Err(e) = &c.data {
                note(&c.path, e);
            }
        }
        if let Err(e) = &h.codex.data {
            note(&h.codex.path, e);
        }
    }
    for p in &configs.projects {
        for c in [&p.shared, &p.local] {
            if let Err(e) = &c.data {
                note(&c.path, e);
            }
        }
    }
    Inventory { skills, targets, ais, notices, links: env.links }
}
