use super::config::{unique, MISSING};
use super::inventory::{self, AiState, Inventory, SkillView};
use super::places::{Env, Home, Proj};
use super::{ops, usage};
use std::fs;
use std::path::{Path, PathBuf};

/// Home, projeto e pasta do app temporários; nada aponta para as pastas de verdade.
struct Lab {
    base: PathBuf,
    env: Env,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn skill(dir: PathBuf, name: &str, description: &str) {
    write(&dir.join("SKILL.md"), &format!("---\nname: {name}\ndescription: {description}\n---\n\nPassos de {name}.\n"));
}

impl Lab {
    fn new() -> Lab {
        let base = std::env::temp_dir().join(format!("sheepdesk-skills-{}", unique()));
        let (home, proj) = (base.join("home"), base.join("proj"));
        for dir in [home.join(".claude"), home.join(".codex"), home.join(".cursor"), proj.clone()] {
            fs::create_dir_all(dir).unwrap();
        }
        let env = Env {
            homes: vec![Home { dir: home, label: String::new() }],
            projects: vec![Proj { id: 7, name: "Loja".into(), dir: proj, home: 0 }],
            store: base.join("app"),
            links: cfg!(unix),
            machine: Vec::new(),
        };
        Lab { base, env }
    }

    fn home(&self, rel: &str) -> PathBuf {
        rel.split('/').fold(self.env.homes[0].dir.clone(), |p, s| p.join(s))
    }

    fn proj(&self, rel: &str) -> PathBuf {
        rel.split('/').fold(self.env.projects[0].dir.clone(), |p, s| p.join(s))
    }

    fn list(&self) -> Inventory {
        inventory::build(&self.env)
    }

    fn view(&self, id: &str) -> SkillView {
        self.list().skills.into_iter().find(|s| s.id == id).unwrap_or_else(|| panic!("sem {id}"))
    }

    fn state(&self, id: &str, ai: &str) -> AiState {
        self.view(id).ais.into_iter().find(|a| a.ai == ai).unwrap_or_else(|| panic!("{ai} não vê {id}"))
    }

    fn toggle(&self, id: &str, ai: &str, on: bool) -> Result<ops::Written, String> {
        ops::toggle(&self.env, id, ai, on, &self.state(id, ai).revision)
    }
}

#[test]
fn inventario_diz_quem_enxerga_cada_pasta() {
    let lab = Lab::new();
    skill(lab.home(".claude/skills/c"), "c", "d");
    skill(lab.home(".claude/skills/grupo/n"), "n", "d");
    skill(lab.home(".claude/skills/synced/conta/pdf"), "pdf", "d");
    skill(lab.home(".claude/skills/.trash/x/velha"), "velha", "d");
    skill(lab.home(".agents/skills/a"), "a", "d");
    skill(lab.home(".codex/skills/x"), "x", "d");
    skill(lab.home(".codex/skills/.system/imagegen"), "imagegen", "d");
    skill(lab.home(".cursor/skills/k"), "k", "d");
    skill(lab.home(".cursor/skills-cursor/canvas"), "canvas", "d");
    skill(lab.proj(".claude/skills/p"), "p", "d");
    let inv = lab.list();
    let seen = |id: &str| -> String {
        let s = inv.skills.iter().find(|s| s.id == id).unwrap_or_else(|| panic!("sem {id}"));
        s.ais.iter().map(|a| a.ai).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(seen("h0:claude|c"), "claude cursor");
    assert_eq!(seen("h0:claude|grupo/n"), "cursor");
    assert_eq!(seen("h0:synced0|pdf"), "claude cursor");
    assert_eq!(seen("h0:agents|a"), "codex cursor");
    assert_eq!(seen("h0:codex|x"), "codex cursor");
    assert_eq!(seen("h0:codex-system|imagegen"), "codex");
    assert_eq!(seen("h0:cursor|k"), "cursor");
    assert_eq!(seen("h0:cursor-system|canvas"), "cursor");
    assert_eq!(seen("p7:claude|p"), "claude cursor");
    assert_eq!(inv.skills.len(), 9);
    assert!(inv.ais.iter().all(|a| a.id != "gemini"), "Gemini só aparece quando instalado");
    // Só leitura fora do que é do usuário ou do projeto.
    for id in ["h0:synced0|pdf", "h0:codex-system|imagegen", "h0:cursor-system|canvas"] {
        let s = lab.view(id);
        assert!(!s.read_only.is_empty() && !s.removable && s.ais.iter().all(|a| !a.can_toggle), "{id}");
        assert!(ops::remove(&lab.env, id).is_err());
        assert!(ops::save(&lab.env, id, "---\nname: a\ndescription: b\n---\nc", "x").is_err());
    }
}

#[test]
fn plugin_e_so_leitura_e_segue_o_estado_do_plugin() {
    let lab = Lab::new();
    skill(lab.home(".claude/plugins/cache/loja/util/abc/skills/u"), "u", "d");
    write(
        &lab.home(".claude/plugins/installed_plugins.json"),
        r#"{"version":2,"plugins":{"util@loja":[{"scope":"user","installPath":"/outro/home/.claude/plugins/cache/loja/util/abc"}]}}"#,
    );
    let id = "h0:claude-plugin0.0|u";
    assert_eq!(lab.state(id, "claude").status, "off");
    write(&lab.home(".claude/settings.json"), r#"{"enabledPlugins":{"util@loja":true}}"#);
    let st = lab.state(id, "claude");
    assert_eq!((st.status, st.can_toggle), ("on", false));
    assert!(st.how.contains("util@loja"));
    // Codex: fica a versão mais nova e o estado vem do config.toml.
    skill(lab.home(".codex/plugins/cache/oai/docs/1.0/skills/w"), "w", "d");
    assert_eq!(lab.state("h0:codex-plugin0|w", "codex").status, "unknown");
    write(&lab.home(".codex/config.toml"), "[plugins.\"docs@oai\"]\nenabled = false\n");
    assert_eq!(lab.state("h0:codex-plugin0|w", "codex").status, "off");
}

#[test]
fn liga_e_desliga_no_claude_preservando_o_arquivo() {
    let lab = Lab::new();
    // O nome no arquivo é outro: a chave que o Claude Code usa é a pasta.
    skill(lab.home(".claude/skills/pasta"), "nome", "d");
    let original = "{\n  \"env\": { \"A\": \"1\" },\n  \"model\": \"opus\"\n}\n";
    let settings = lab.home(".claude/settings.json");
    write(&settings, original);
    let id = "h0:claude|pasta";
    let done = lab.toggle(id, "claude", false).unwrap();
    assert_eq!(fs::read_to_string(done.backup.unwrap()).unwrap(), original);
    assert!(fs::read_to_string(&settings).unwrap().contains("\"pasta\": \"off\""));
    assert_eq!(lab.state(id, "claude").status, "off");
    assert_eq!(lab.state(id, "claude").tokens, 0);
    lab.toggle(id, "claude", true).unwrap();
    assert_eq!(fs::read_to_string(&settings).unwrap(), original);

    // Mudou entre a leitura e a gravação: recusa.
    let old = lab.state(id, "claude").revision;
    write(&settings, "{\"model\":\"sonnet\"}");
    assert!(ops::toggle(&lab.env, id, "claude", false, &old).unwrap_err().contains("mudou"));
    assert_eq!(fs::read_to_string(&settings).unwrap(), "{\"model\":\"sonnet\"}");

    // Arquivo inválido: estado desconhecido, botão bloqueado e nada gravado.
    write(&settings, "{ // comentário\n}");
    let st = lab.state(id, "claude");
    assert_eq!((st.status, st.can_toggle), ("unknown", false));
    assert!(!lab.list().notices.is_empty());
    let rev = super::config::revision(b"{ // coment\xc3\xa1rio\n}");
    assert!(ops::toggle(&lab.env, id, "claude", false, &rev).is_err());
    assert_eq!(fs::read_to_string(&settings).unwrap(), "{ // comentário\n}");
}

#[test]
fn projeto_usa_settings_local_e_vence_o_global() {
    let lab = Lab::new();
    skill(lab.proj(".claude/skills/p"), "p", "d");
    write(&lab.home(".claude/settings.json"), r#"{"skillOverrides":{"p":"off"}}"#);
    write(&lab.proj(".claude/settings.json"), r#"{"skillOverrides":{"q":"off"}}"#);
    let id = "p7:claude|p";
    assert_eq!(lab.state(id, "claude").status, "off");
    // O global desliga: para ligar aqui é preciso dizer "on" no arquivo local.
    lab.toggle(id, "claude", true).unwrap();
    let local = lab.proj(".claude/settings.local.json");
    assert!(fs::read_to_string(&local).unwrap().contains("\"p\": \"on\""));
    assert_eq!(lab.state(id, "claude").status, "on");
    lab.toggle(id, "claude", false).unwrap();
    assert!(fs::read_to_string(&local).unwrap().contains("\"p\": \"off\""));
    // Os outros dois arquivos não foram tocados.
    assert_eq!(fs::read_to_string(lab.home(".claude/settings.json")).unwrap(), r#"{"skillOverrides":{"p":"off"}}"#);
    assert_eq!(fs::read_to_string(lab.proj(".claude/settings.json")).unwrap(), r#"{"skillOverrides":{"q":"off"}}"#);
}

#[test]
fn liga_e_desliga_no_codex_e_avisa_quem_mais_le() {
    let lab = Lab::new();
    skill(lab.home(".agents/skills/a"), "a", "d");
    let config = lab.home(".codex/config.toml");
    let original = "# meu\nmodel = \"x\" # y\n";
    write(&config, original);
    let id = "h0:agents|a";
    let st = lab.state(id, "codex");
    assert!(st.can_toggle && st.effects.iter().any(|e| e.contains("Cursor")), "{:?}", st.effects);
    assert!(!lab.state(id, "cursor").can_toggle);
    assert!(lab.toggle(id, "cursor", false).is_err());
    lab.toggle(id, "codex", false).unwrap();
    assert_eq!(lab.state(id, "codex").status, "off");
    assert_eq!(lab.state(id, "cursor").status, "on");
    lab.toggle(id, "codex", true).unwrap();
    assert_eq!(fs::read_to_string(&config).unwrap(), original);
    // Sem config.toml ainda.
    fs::remove_file(&config).unwrap();
    assert_eq!(lab.state(id, "codex").revision, MISSING);
    lab.toggle(id, "codex", false).unwrap();
    assert_eq!(lab.state(id, "codex").status, "off");
}

#[test]
fn repetidas_divergentes_e_problemas() {
    let lab = Lab::new();
    skill(lab.home(".claude/skills/a"), "a", "d");
    skill(lab.home(".agents/skills/a"), "a", "d");
    let s = lab.view("h0:claude|a");
    assert_eq!((s.same_name.len(), s.divergent), (1, false));
    write(&lab.home(".agents/skills/a/extra.md"), "x");
    assert!(lab.view("h0:claude|a").divergent);

    write(&lab.home(".claude/skills/ruim/SKILL.md"), "sem frontmatter");
    write(&lab.home(".claude/skills/ruim/scripts/roda"), "x");
    write(&lab.home(".claude/skills/ruim/.env"), "SEGREDO=1");
    write(&lab.home(".claude/skills/ruim/longa.txt"), "x");
    let s = lab.view("h0:claude|ruim");
    assert_eq!((s.files, s.scripts, s.hidden), (3, 1, 1));
    assert!(s.problems.iter().any(|p| p.level == "error"));
    skill(lab.home(".claude/skills/longa"), "longa", &"x".repeat(2000));
    let s = lab.view("h0:claude|longa");
    assert!(s.problems.iter().any(|p| p.text.contains("longa")));
    // O Claude corta em 1536 caracteres; o Codex nem manda a descrição.
    assert_eq!(s.ais[0].tokens, (5usize + 1536).div_ceil(4));
}

#[test]
fn caminhos_da_tela_sao_revalidados() {
    let lab = Lab::new();
    skill(lab.home(".claude/skills/a"), "a", "d");
    write(&lab.home(".claude/skills/a/.env"), "SEGREDO=1");
    write(&lab.home(".claude/skills/a/ref/b.md"), "texto");
    write(&lab.home(".claude/segredo.md"), "x");
    let env = &lab.env;
    for id in ["", "a", "h0:claude|", "h0:claude|..", "h0:claude|../skills/a", "h0:claude|a/..", "h0:claude|/etc", "h0:claude|a\\b", "h0:claude|./a", "h9:claude|a", "h0:claude|.trash/a", "h0:claude|nada"] {
        assert!(ops::detail(env, id).is_err(), "{id}");
        assert!(ops::remove(env, id).is_err(), "{id}");
        assert!(ops::toggle(env, id, "claude", false, MISSING).is_err(), "{id}");
    }
    let id = "h0:claude|a";
    assert_eq!(ops::file(env, id, "ref/b.md").unwrap().text.as_deref(), Some("texto"));
    for rel in ["", "..", "../../segredo.md", "/etc/passwd", "ref/../SKILL.md", "C:/x", ".env", "ref", "nada.md"] {
        assert!(ops::file(env, id, rel).is_err(), "{rel}");
    }
    assert!(ops::detail(env, id).unwrap().files.iter().all(|f| f.path != ".env"));
    for target in ["h0:synced0", "h0:codex-system", "x", ""] {
        assert!(ops::create(env, target, "nova", "d", "c").is_err(), "{target}");
    }
}

#[test]
fn cria_edita_e_recusa_conteudo_invalido() {
    let lab = Lab::new();
    let id = ops::create(&lab.env, "h0:agents", "revisar-pr", "quando: revisar \"PR\"", "Faça assim.").unwrap();
    assert_eq!(id, "h0:agents|revisar-pr");
    let s = lab.view(&id);
    assert_eq!(s.description, "quando: revisar \"PR\"");
    assert!(s.problems.is_empty(), "{:?}", s.problems);
    assert!(ops::create(&lab.env, "h0:agents", "revisar-pr", "d", "c").unwrap_err().contains("Já existe"));
    assert!(ops::create(&lab.env, "h0:agents", "../fora", "d", "c").is_err());
    assert!(ops::create(&lab.env, "h0:agents", "vazia", " ", "c").is_err());
    assert_eq!(fs::read_dir(lab.home(".agents/skills")).unwrap().count(), 1, "sobrou pasta temporária");

    let d = ops::detail(&lab.env, &id).unwrap();
    assert!(ops::save(&lab.env, &id, "sem frontmatter", &d.revision).is_err());
    assert!(ops::save(&lab.env, &id, &d.text, "outra").unwrap_err().contains("mudou"));
    let done = ops::save(&lab.env, &id, &d.text.replace("Faça", "Faz"), &d.revision).unwrap();
    assert_eq!(fs::read_to_string(done.backup.unwrap()).unwrap(), d.text);
    assert!(ops::detail(&lab.env, &id).unwrap().body.contains("Faz assim"));

    // CRLF continua CRLF depois de passar pelo editor da tela.
    let path = lab.home(".agents/skills/revisar-pr/SKILL.md");
    write(&path, "---\r\nname: revisar-pr\r\ndescription: d\r\n---\r\ncorpo\r\n");
    let d = ops::detail(&lab.env, &id).unwrap();
    ops::save(&lab.env, &id, "---\nname: revisar-pr\ndescription: d\n---\nnovo\n", &d.revision).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "---\r\nname: revisar-pr\r\ndescription: d\r\n---\r\nnovo\r\n");
}

#[test]
fn copia_mostra_antes_e_so_grava_o_que_mostrou() {
    let lab = Lab::new();
    skill(lab.home(".claude/skills/a"), "a", "d");
    write(&lab.home(".claude/skills/a/ref/b.md"), "texto");
    write(&lab.home(".claude/skills/a/.env"), "SEGREDO=1");
    let (id, env) = ("h0:claude|a", &lab.env);
    let plan = ops::share_plan(env, id, "h0:agents", "copy").unwrap();
    assert_eq!(plan.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["SKILL.md", "ref/b.md"]);
    assert_eq!((plan.hidden, plan.conflict, plan.seen_by.as_slice()), (1, None, ["codex", "cursor"].as_slice()));
    assert!(plan.warnings.iter().any(|w| w.starts_with("Cursor já lê")), "{:?}", plan.warnings);
    assert!(!lab.home(".agents").exists(), "a prévia não pode gravar");

    // A origem mudou depois da prévia.
    write(&lab.home(".claude/skills/a/ref/b.md"), "outro");
    assert!(ops::share_apply(env, id, "h0:agents", "copy", &plan.token, false).unwrap_err().contains("prévia"));
    let plan = ops::share_plan(env, id, "h0:agents", "copy").unwrap();
    let done = ops::share_apply(env, id, "h0:agents", "copy", &plan.token, false).unwrap();
    assert_eq!(done.id, "h0:agents|a");
    assert_eq!(fs::read_to_string(lab.home(".agents/skills/a/ref/b.md")).unwrap(), "outro");
    assert!(!lab.home(".agents/skills/a/.env").exists());

    // Já existe: igual, depois diferente; sem confirmação não sobrescreve.
    assert_eq!(ops::share_plan(env, id, "h0:agents", "copy").unwrap().conflict, Some("same"));
    write(&lab.home(".agents/skills/a/meu.md"), "do usuário");
    let plan = ops::share_plan(env, id, "h0:agents", "copy").unwrap();
    assert_eq!(plan.conflict, Some("different"));
    assert!(ops::share_apply(env, id, "h0:agents", "copy", &plan.token, false).is_err());
    assert!(lab.home(".agents/skills/a/meu.md").exists());
    let done = ops::share_apply(env, id, "h0:agents", "copy", &plan.token, true).unwrap();
    assert!(!lab.home(".agents/skills/a/meu.md").exists());
    // O que estava lá foi para a lixeira e volta.
    ops::remove(env, "h0:agents|a").unwrap();
    ops::restore(env, &done.replaced.unwrap()).unwrap();
    assert_eq!(fs::read_to_string(lab.home(".agents/skills/a/meu.md")).unwrap(), "do usuário");
    // Mesmo lugar não faz sentido.
    assert!(ops::share_plan(env, id, "h0:claude", "copy").is_err());
}

#[test]
fn remover_vai_para_a_lixeira_e_volta_inteiro() {
    let lab = Lab::new();
    skill(lab.home(".claude/skills/grupo/a"), "a", "d");
    write(&lab.home(".claude/skills/grupo/a/.env"), "SEGREDO=1");
    let id = "h0:claude|grupo/a";
    let item = ops::remove(&lab.env, id).unwrap();
    assert!(!lab.home(".claude/skills/grupo/a").exists());
    assert_eq!(ops::trash(&lab.env), [item.clone()]);
    // O lugar foi ocupado: não sobrescreve.
    skill(lab.home(".claude/skills/grupo/a"), "a", "nova");
    assert!(ops::restore(&lab.env, &item.id).unwrap_err().contains("Já existe"));
    fs::remove_dir_all(lab.home(".claude/skills/grupo/a")).unwrap();
    ops::restore(&lab.env, &item.id).unwrap();
    assert!(lab.home(".claude/skills/grupo/a/.env").exists(), "a lixeira guarda tudo");
    assert!(ops::trash(&lab.env).is_empty());
    for bad in ["", "..", "../x", "a"] {
        assert!(ops::purge(&lab.env, bad).is_err() && ops::restore(&lab.env, bad).is_err());
    }
    let item = ops::remove(&lab.env, id).unwrap();
    ops::purge(&lab.env, &item.id).unwrap();
    assert!(ops::trash(&lab.env).is_empty());
    // Projeto que saiu do app: avisa onde estão os arquivos em vez de perder.
    skill(lab.proj(".claude/skills/p"), "p", "d");
    let item = ops::remove(&lab.env, "p7:claude|p").unwrap();
    let mut sem = lab.env.clone();
    sem.projects.clear();
    assert!(ops::restore(&sem, &item.id).unwrap_err().contains("Os arquivos estão em"));
}

#[test]
fn uso_so_quando_registrado() {
    let lab = Lab::new();
    skill(lab.home(".claude/skills/a"), "a", "d");
    skill(lab.home(".claude/skills/b"), "b", "d");
    skill(lab.home(".agents/skills/x"), "x", "d");
    write(&lab.home(".claude.json"), r#"{"oauthAccount":{"x":1},"skillUsage":{"a":{"usageCount":3,"lastUsedAt":1798026413827}}}"#);
    let path = super::places::agent_path(&fs::canonicalize(lab.home(".agents/skills/x")).unwrap().join("SKILL.md"));
    let text = format!("<skill>\n<name>x</name>\n<path>{path}</path>\ncorpo</skill>");
    let line = serde_json::json!({"timestamp":"2026-12-23T11:46:55.404Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":text}]}});
    write(&lab.home(".codex/sessions/2026/12/23/r.jsonl"), &format!("{line}\n{line}\n"));
    let mut uses: Vec<_> = usage::collect(&lab.env).into_iter().map(|u| (u.skill, u.ai, u.last, u.count)).collect();
    uses.sort();
    assert_eq!(uses, [("h0:agents|x".to_string(), "codex", 1_798_026_415, 2), ("h0:claude|a".to_string(), "claude", 1_798_026_413, 3)]);
}

#[test]
fn muitas_skills_em_pouco_tempo() {
    let lab = Lab::new();
    for i in 0..400 {
        skill(lab.home(&format!(".claude/skills/s{i}")), &format!("s{i}"), "descrição comum de uma skill");
    }
    let start = std::time::Instant::now();
    assert_eq!(lab.list().skills.len(), 400);
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

#[cfg(unix)]
mod links {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn link_entre_ias_edita_a_mesma_e_remover_so_tira_o_link() {
        let lab = Lab::new();
        skill(lab.home(".claude/skills/a"), "a", "d");
        let env = &lab.env;
        let plan = ops::share_plan(env, "h0:claude|a", "h0:agents", "link").unwrap();
        assert!(plan.files.is_empty());
        ops::share_apply(env, "h0:claude|a", "h0:agents", "link", &plan.token, false).unwrap();
        let s = lab.view("h0:agents|a");
        assert_eq!(s.link.as_ref().unwrap().target, "~/.claude/skills/a");
        assert!(s.same_name.is_empty() && s.linked_from == ["~/.claude/skills/a"]);
        let d = ops::detail(env, "h0:agents|a").unwrap();
        ops::save(env, "h0:agents|a", &d.text.replace("Passos", "Etapas"), &d.revision).unwrap();
        assert!(ops::detail(env, "h0:claude|a").unwrap().body.contains("Etapas"));
        let item = ops::remove(env, "h0:agents|a").unwrap();
        assert!(lab.home(".claude/skills/a/SKILL.md").exists() && item.link.is_some());
        ops::restore(env, &item.id).unwrap();
        assert!(lab.view("h0:agents|a").link.is_some());
        // Sem a original, o link aparece quebrado e pode ser removido.
        ops::remove(env, "h0:claude|a").unwrap();
        let s = lab.view("h0:agents|a");
        assert!(s.link.as_ref().unwrap().broken && s.ais.iter().all(|a| a.status == "ignored"));
        ops::remove(env, "h0:agents|a").unwrap();
    }

    #[test]
    fn links_que_saem_da_pasta_nao_sao_seguidos() {
        let lab = Lab::new();
        let env = &lab.env;
        let outside = lab.base.join("fora");
        skill(outside.join("a"), "a", "d");
        write(&outside.join("a/dado.md"), "particular");
        fs::create_dir_all(lab.home(".claude/skills")).unwrap();
        symlink(outside.join("a"), lab.home(".claude/skills/a")).unwrap();
        let s = lab.view("h0:claude|a");
        assert!(s.link.unwrap().outside && !s.read_only.is_empty() && s.files == 0);
        assert!(ops::detail(env, "h0:claude|a").is_err());
        assert!(ops::file(env, "h0:claude|a", "dado.md").is_err());
        assert!(ops::share_plan(env, "h0:claude|a", "h0:agents", "copy").is_err());
        // Desligar continua valendo: a IA lê o link normalmente.
        lab.toggle("h0:claude|a", "claude", false).unwrap();

        // Arquivo da skill que é link, e SKILL.md que é link.
        skill(lab.home(".claude/skills/b"), "b", "d");
        symlink(outside.join("a/dado.md"), lab.home(".claude/skills/b/dado.md")).unwrap();
        symlink(&outside, lab.home(".claude/skills/b/pasta")).unwrap();
        assert!(ops::file(env, "h0:claude|b", "dado.md").is_err());
        assert!(ops::file(env, "h0:claude|b", "pasta/a/dado.md").is_err());
        let plan = ops::share_plan(env, "h0:claude|b", "h0:agents", "copy").unwrap();
        assert_eq!((plan.files.len(), plan.skipped_links.len()), (1, 2));
        fs::create_dir_all(lab.home(".claude/skills/c")).unwrap();
        symlink(outside.join("a/SKILL.md"), lab.home(".claude/skills/c/SKILL.md")).unwrap();
        assert!(ops::detail(env, "h0:claude|c").is_err());
        assert_eq!(lab.state("h0:claude|c", "claude").status, "ignored");
    }

    #[test]
    fn repositorio_nao_desvia_gravacao_para_fora() {
        let lab = Lab::new();
        let env = &lab.env;
        let outside = lab.base.join("fora");
        fs::create_dir_all(&outside).unwrap();
        write(&outside.join("alvo.json"), "{}");
        skill(lab.proj(".claude/skills/p"), "p", "d");
        symlink(outside.join("alvo.json"), lab.proj(".claude/settings.local.json")).unwrap();
        assert!(!lab.state("p7:claude|p", "claude").can_toggle);
        let rev = super::super::config::revision(b"{}");
        assert!(ops::toggle(env, "p7:claude|p", "claude", false, &rev).is_err());
        assert_eq!(fs::read_to_string(outside.join("alvo.json")).unwrap(), "{}");
        // Pasta de skills do projeto apontando para fora: nem lista nem grava.
        fs::create_dir_all(lab.proj(".agents")).unwrap();
        symlink(&outside, lab.proj(".agents/skills")).unwrap();
        skill(outside.join("z"), "z", "d");
        assert!(lab.list().skills.iter().all(|s| s.name != "z"));
        assert!(ops::create(env, "p7:agents", "nova", "d", "c").is_err());
        assert!(ops::share_plan(env, "p7:claude|p", "p7:agents", "copy").is_err());
    }
}
