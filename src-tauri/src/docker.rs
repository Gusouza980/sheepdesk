//! Leitura do compose, dos containers e das portas.

use crate::runner::{Location, Runner};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct PortSpec {
    pub published: Option<u16>,
    pub target: u16,
    pub protocol: String,
    pub host_ip: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Service {
    pub image: String,
    pub ports: Vec<PortSpec>,
    pub depends_on: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Config {
    #[cfg_attr(not(test), allow(dead_code))] // conferido no teste de integração
    pub name: String,
    pub services: BTreeMap<String, Service>,
}

/// Troca de porta escolhida no app: serviço -> (porta original -> porta nova).
pub type Overrides = BTreeMap<String, BTreeMap<u16, u16>>;

#[derive(Clone, Debug)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub state: String,
    pub ports: Vec<u16>,
    pub project: String,
    pub service: String,
    pub working_dir: String,
    pub image: String,
}

#[derive(Debug, Serialize)]
pub struct Conflict {
    pub service: String,
    pub port: u16,
    pub suggested: u16,
    /// None quando quem ocupa a porta não é um container.
    pub container_id: Option<String>,
    pub used_by: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ContainerStat {
    #[cfg_attr(not(test), allow(dead_code))]
    pub id: String,
    pub name: String,
    pub cpu_percent: String,
    pub mem_usage: String,
    pub mem_percent: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct DiskRow {
    pub kind: String,
    pub total: String,
    pub active: String,
    pub size: String,
    pub reclaimable: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Default)]
pub struct ContainerHealth {
    #[cfg_attr(not(test), allow(dead_code))]
    pub name: String,
    pub restarts: u32,
    pub oom_killed: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub status_detail: String,
}

/// Nomes que o `docker compose` procura sozinho na pasta do projeto.
pub const COMPOSE_FILES: [&str; 4] = ["compose.yaml", "compose.yml", "docker-compose.yaml", "docker-compose.yml"];

/// Resposta de tudo que precisa de containers num projeto sem compose. Não é uma falha:
/// o projeto só não usa Docker.
/// O lugar da imagem de um serviço que só tem `build`: identificador, traduzido só na tela.
pub const LOCAL_BUILD: &str = "build local";

pub const NO_COMPOSE: crate::i18n::Msg = msg!("Este projeto não usa Docker (não há arquivo compose na pasta).", "This project does not use Docker (there is no compose file in the folder).");

/// O projeto tem compose? Olha só os arquivos da pasta (barato e sem rodar o Docker):
/// um dos nomes padrão ou `COMPOSE_FILE` no `.env`, que o compose também respeita.
pub fn has_compose(host_dir: &str) -> bool {
    let dir = Path::new(host_dir);
    if COMPOSE_FILES.iter().any(|f| dir.join(f).is_file()) {
        return true;
    }
    // Quem configurou COMPOSE_FILE quer o Docker, mesmo que o arquivo esteja em outro lugar.
    std::fs::read_to_string(dir.join(".env")).is_ok_and(|env| {
        env.lines().any(|line| {
            let line = line.trim();
            let line = line.strip_prefix("export ").unwrap_or(line);
            line.strip_prefix("COMPOSE_FILE")
                .and_then(|rest| rest.trim_start().strip_prefix('='))
                .is_some_and(|v| !v.trim().trim_matches(['"', '\'']).trim().is_empty())
        })
    })
}

/// Para comandos que só existem com compose: recusa com a mensagem neutra, sem rodar nada.
pub fn require_compose(has_compose: bool) -> Result<(), String> {
    if has_compose { Ok(()) } else { Err(NO_COMPOSE.into()) }
}

/// Lê o compose do projeto: sem arquivo, nem chama o Docker. `read` roda o `docker compose config`.
pub fn load_config(host_dir: &str, read: impl FnOnce() -> Result<String, String>) -> (bool, Result<Config, String>) {
    if !has_compose(host_dir) {
        return (false, Err(NO_COMPOSE.into()));
    }
    (true, read().and_then(|json| parse_config(&json)))
}

pub fn parse_config(json: &str) -> Result<Config, String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| tr!("Resposta inesperada do docker compose: {e}", "Unexpected response from docker compose: {e}"))?;
    let mut config = Config { name: v["name"].as_str().unwrap_or_default().to_string(), ..Default::default() };
    for (name, s) in v["services"].as_object().into_iter().flatten() {
        let number = |x: &serde_json::Value| {
            x.as_u64().and_then(|n| u16::try_from(n).ok()).or_else(|| x.as_str().and_then(|t| t.parse().ok()))
        };
        let ports = s["ports"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                Some(PortSpec {
                    published: number(&p["published"]),
                    target: number(&p["target"])?,
                    protocol: p["protocol"].as_str().unwrap_or("tcp").to_string(),
                    host_ip: p["host_ip"].as_str().map(str::to_string),
                })
            })
            .collect();
        config.services.insert(
            name.clone(),
            Service {
                image: s["image"].as_str().unwrap_or(LOCAL_BUILD).to_string(),
                ports,
                depends_on: s["depends_on"].as_object().map(|d| d.keys().cloned().collect()).unwrap_or_default(),
            },
        );
    }
    Ok(config)
}

/// Argumentos do `docker compose` e, havendo troca de porta, o override enviado pela
/// entrada padrão (`-f -`): nenhum arquivo é criado, no projeto ou fora dele.
pub fn compose_args(location: &Location, config: &Config, overrides: &Overrides) -> Result<(Vec<String>, Option<String>), String> {
    let mut args = vec!["compose".to_string()];
    if overrides.is_empty() {
        return Ok((args, None));
    }
    let exists = |f: &str| Path::new(&location.host_dir).join(f).is_file();
    let base = ["compose.yaml", "compose.yml", "docker-compose.yaml", "docker-compose.yml"]
        .into_iter()
        .find(|f| exists(f))
        .ok_or(ts!("Não encontrei o arquivo compose para aplicar a troca de porta", "Could not find the compose file to apply the port change"))?;
    let stem = base.rsplit_once('.').map(|x| x.0).unwrap_or(base);
    args.extend(["-f".into(), base.to_string()]);
    for ext in ["yaml", "yml"] {
        let user_override = format!("{stem}.override.{ext}");
        if exists(&user_override) {
            args.extend(["-f".into(), user_override]);
            break;
        }
    }
    args.extend(["-f".into(), "-".into()]);
    Ok((args, Some(override_yaml(config, overrides))))
}

fn override_yaml(config: &Config, overrides: &Overrides) -> String {
    let mut yaml = String::from("services:\n");
    for (name, map) in overrides {
        let Some(service) = config.services.get(name) else { continue };
        yaml += &format!("  {}:\n    ports: !override\n", serde_json::json!(name));
        for p in &service.ports {
            yaml += &format!("      - target: {}\n        protocol: {}\n", p.target, p.protocol);
            if let Some(published) = p.published {
                yaml += &format!("        published: \"{}\"\n", map.get(&published).unwrap_or(&published));
            }
            if let Some(ip) = &p.host_ip {
                yaml += &format!("        host_ip: \"{ip}\"\n");
            }
        }
    }
    yaml
}

/// Portas publicadas no formato do `docker ps`: "0.0.0.0:8080->80/tcp, [::]:8080->80/tcp".
pub fn parse_ports(text: &str) -> Vec<u16> {
    let mut ports = BTreeSet::new();
    for entry in text.split(", ") {
        let Some((host, _)) = entry.split_once("->") else { continue };
        let Some((_, range)) = host.rsplit_once(':') else { continue };
        let (start, end) = range.split_once('-').unwrap_or((range, range));
        if let (Ok(a), Ok(b)) = (start.parse::<u16>(), end.parse::<u16>()) {
            ports.extend(a..=b);
        }
    }
    ports.into_iter().collect()
}

pub fn list_args() -> [String; 4] {
    let format = [
        "{{.ID}}",
        "{{.Names}}",
        "{{.State}}",
        "{{.Ports}}",
        "{{.Label `com.docker.compose.project`}}",
        "{{.Label `com.docker.compose.service`}}",
        "{{.Label `com.docker.compose.project.working_dir`}}",
        "{{.Image}}",
    ]
    .join("\t");
    ["ps".into(), "-a".into(), "--format".into(), format]
}

pub fn list_containers(runner: &Runner) -> Result<Vec<Container>, String> {
    let args = list_args();
    Ok(parse_list(&runner.run(None, "docker", &args.each_ref().map(String::as_str))?))
}

pub fn parse_list(out: &str) -> Vec<Container> {
    out.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            (f.len() == 8).then(|| Container {
                id: f[0].into(),
                name: f[1].into(),
                state: f[2].into(),
                ports: parse_ports(f[3]),
                project: f[4].into(),
                service: f[5].into(),
                working_dir: f[6].into(),
                image: f[7].into(),
            })
        })
        .collect()
}

pub fn belongs_to(c: &Container, location: &Location) -> bool {
    let norm = |p: &str| p.trim_end_matches(['/', '\\']).to_ascii_lowercase();
    !c.working_dir.is_empty() && norm(&c.working_dir) == norm(&location.exec_dir)
}

/// Serviços pedidos mais tudo de que dependem.
pub fn with_dependencies(config: &Config, wanted: &[String]) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    let mut queue: Vec<String> = wanted.to_vec();
    while let Some(name) = queue.pop() {
        if let Some(s) = config.services.get(&name) {
            if all.insert(name) {
                queue.extend(s.depends_on.clone());
            }
        }
    }
    all
}

fn port_answers(port: u16) -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(150)).is_ok()
}

pub fn effective_port(overrides: &Overrides, service: &str, port: u16) -> u16 {
    overrides.get(service).and_then(|m| m.get(&port)).copied().unwrap_or(port)
}

pub fn find_conflicts(
    location: &Location,
    config: &Config,
    overrides: &Overrides,
    wanted: &[String],
    containers: &[Container],
) -> Vec<Conflict> {
    let mut used: HashMap<u16, &Container> = HashMap::new();
    for c in containers.iter().filter(|c| c.state == "running") {
        for p in &c.ports {
            used.insert(*p, c);
        }
    }
    let mut taken: BTreeSet<u16> = used.keys().copied().collect();
    let mut conflicts = Vec::new();
    for name in with_dependencies(config, wanted) {
        let mine = |c: &&Container| belongs_to(c, location) && c.service == name;
        // Um serviço que já está no ar não conflita consigo mesmo.
        if containers.iter().any(|c| mine(&c) && c.state == "running") {
            continue;
        }
        for spec in &config.services[&name].ports {
            let Some(original) = spec.published else { continue };
            let port = effective_port(overrides, &name, original);
            let holder = used.get(&port);
            if holder.is_none() && !port_answers(port) {
                taken.insert(port);
                continue;
            }
            let mut suggested = port;
            while suggested < u16::MAX && (taken.contains(&suggested) || port_answers(suggested)) {
                suggested += 1;
            }
            taken.insert(suggested);
            conflicts.push(Conflict {
                service: name.clone(),
                port,
                suggested,
                container_id: holder.map(|c| c.id.clone()),
                used_by: holder.map(|c| c.name.clone()).unwrap_or_else(|| ts!("outro programa da máquina", "another program on the machine").into()),
            });
        }
    }
    conflicts
}

pub fn parse_stats(out: &str) -> Vec<ContainerStat> {
    out.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            (f.len() == 5).then(|| ContainerStat {
                id: f[0].trim().into(),
                name: f[1].trim().into(),
                cpu_percent: f[2].trim().into(),
                mem_usage: f[3].trim().into(),
                mem_percent: f[4].trim().into(),
            })
        })
        .collect()
}

pub fn stats(runner: &Runner) -> Result<Vec<ContainerStat>, String> {
    let format = "{{.ID}}\t{{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}\t{{.MemPerc}}";
    let out = runner.run(None, "docker", &["stats", "--no-stream", "--format", format])?;
    Ok(parse_stats(&out))
}

pub fn parse_disk_usage(out: &str) -> Vec<DiskRow> {
    out.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            (f.len() == 5).then(|| DiskRow {
                kind: f[0].trim().into(),
                total: f[1].trim().into(),
                active: f[2].trim().into(),
                size: f[3].trim().into(),
                reclaimable: f[4].trim().into(),
            })
        })
        .collect()
}

pub fn disk_usage(runner: &Runner) -> Result<Vec<DiskRow>, String> {
    let format = "{{.Type}}\t{{.TotalCount}}\t{{.Active}}\t{{.Size}}\t{{.Reclaimable}}";
    let out = runner.run(None, "docker", &["system", "df", "--format", format])?;
    Ok(parse_disk_usage(&out))
}

pub fn prune(runner: &Runner, target: &str) -> Result<String, String> {
    let args: &[&str] = match target {
        "containers" => &["container", "prune", "-f"],
        "images" => &["image", "prune", "-af"],
        "volumes" => &["volume", "prune", "-f"],
        "build_cache" => &["builder", "prune", "-af"],
        "all" => &["system", "prune", "-af"],
        _ => return Err(ts!("Tipo de limpeza inválido", "Invalid cleanup type").into()),
    };
    runner.run_combined(None, "docker", args).map(|t| t.trim().to_string())
}

/// Interpreta a saída do `docker inspect` com `Nome\tRestartCount\tOOMKilled\tStatus`.
pub fn parse_inspect_health(out: &str) -> HashMap<String, ContainerHealth> {
    let mut map = HashMap::new();
    for line in out.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 4 {
            continue;
        }
        // `{{.Name}}` no docker inspect vem prefixado com `/`.
        let name = f[0].trim().trim_start_matches('/').to_string();
        if name.is_empty() {
            continue;
        }
        let restarts = f[1].trim().parse::<u32>().unwrap_or(0);
        let oom_killed = f[2].trim().eq_ignore_ascii_case("true");
        let status_detail = f[3].trim().to_string();
        map.insert(
            name.clone(),
            ContainerHealth { name, restarts, oom_killed, status_detail },
        );
    }
    map
}

/// Consulta restarts, OOMKilled e estado detalhado dos containers informados.
/// Nunca falha para não interromper o snapshot em caso de container recém-removido.
pub fn inspect_health(runner: &Runner, ids: &[String]) -> HashMap<String, ContainerHealth> {
    if ids.is_empty() {
        return HashMap::new();
    }
    let valid: Vec<&str> = ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.starts_with('-') && !s.chars().any(char::is_whitespace))
        .collect();
    if valid.is_empty() {
        return HashMap::new();
    }
    let mut args = vec![
        "inspect",
        "--format",
        "{{.Name}}\t{{.RestartCount}}\t{{.State.OOMKilled}}\t{{.State.Status}}",
    ];
    args.extend(valid);
    match runner.run(None, "docker", &args) {
        Ok(out) => parse_inspect_health(&out),
        Err(_) => HashMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_portas_do_docker_ps() {
        assert_eq!(parse_ports("0.0.0.0:8080->80/tcp, [::]:8080->80/tcp, 9000/tcp"), vec![8080]);
        assert_eq!(parse_ports("0.0.0.0:9000-9002->9000-9002/tcp"), vec![9000, 9001, 9002]);
        assert!(parse_ports("").is_empty());
    }

    /// Usa o Docker real, sem criar containers: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn conversa_com_o_docker_de_verdade() {
        let dir = std::env::temp_dir().join("sheepdesk-it");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("compose.yaml"), "services:\n  web:\n    image: nginx:alpine\n    ports: [\"18080:80\"]\n").unwrap();
        let location = crate::runner::resolve(dir.to_str().unwrap()).unwrap();
        let load = |args: &[String], input: Option<&str>| {
            let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
            args.extend(["config", "--format", "json"]);
            let out = location.runner.run_with_input(Some(&location.exec_dir), "docker", &args, input);
            parse_config(&out.unwrap()).unwrap()
        };
        let config = load(&["compose".to_string()], None);
        assert_eq!(config.services["web"].ports[0].published, Some(18080));

        let containers = list_containers(&location.runner).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:18080").unwrap();
        let conflicts = find_conflicts(&location, &config, &Overrides::new(), &["web".into()], &containers);
        assert_eq!(conflicts[0].port, 18080);
        assert!(conflicts[0].container_id.is_none());
        drop(listener);

        // O override precisa substituir a porta, e não somar uma segunda.
        let mut overrides = Overrides::new();
        overrides.entry("web".into()).or_default().insert(18080, 18090);
        let (args, input) = compose_args(&location, &config, &overrides).unwrap();
        let changed = load(&args, input.as_deref());
        let published: Vec<_> = changed.services["web"].ports.iter().map(|p| p.published).collect();
        assert_eq!(published, vec![Some(18090)]);
        assert_eq!(changed.name, config.name);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn le_config_do_compose() {
        let c = parse_config(
            r#"{"name":"x","services":{"web":{"image":"nginx","depends_on":{"db":{}},"ports":[{"published":"8080","target":80,"protocol":"tcp"}]},"db":{"image":"pg"}}}"#,
        )
        .unwrap();
        assert_eq!(c.services["web"].ports[0].published, Some(8080));
        assert_eq!(with_dependencies(&c, &["web".into()]).len(), 2);
        let mut o = Overrides::new();
        o.entry("web".into()).or_default().insert(8080, 8081);
        assert!(override_yaml(&c, &o).contains("published: \"8081\""));
    }

    #[test]
    fn le_stats_e_uso_de_disco() {
        let s = parse_stats("abc123\tapi\t1.25%\t128MiB / 7.7GiB\t1.62%\n");
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "api");
        assert_eq!(s[0].cpu_percent, "1.25%");

        let df = parse_disk_usage("Images\t12\t3\t4.2GB\t2.1GB (50%)\nContainers\t5\t2\t120MB\t80MB (66%)\n");
        assert_eq!(df.len(), 2);
        assert_eq!(df[0].kind, "Images");
        assert_eq!(df[1].reclaimable, "80MB (66%)");
    }

    #[test]
    fn le_saude_do_docker_inspect() {
        let out = "/meu-api\t3\ttrue\trunning\n/meu-db\t0\tfalse\trunning\ninvalida\n\t1\tfalse\texited\n";
        let health = parse_inspect_health(out);
        assert_eq!(health.len(), 2);
        assert_eq!(
            health.get("meu-api"),
            Some(&ContainerHealth {
                name: "meu-api".into(),
                restarts: 3,
                oom_killed: true,
                status_detail: "running".into(),
            })
        );
        assert_eq!(
            health.get("meu-db"),
            Some(&ContainerHealth {
                name: "meu-db".into(),
                restarts: 0,
                oom_killed: false,
                status_detail: "running".into(),
            })
        );
        assert!(inspect_health(&Runner::Native, &[]).is_empty());
        assert!(inspect_health(&Runner::Native, &["--help".into()]).is_empty());
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("sheepdesk-compose-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detecta_compose_pelos_nomes_padrao() {
        for file in COMPOSE_FILES {
            let dir = scratch(&format!("nome-{file}"));
            assert!(!has_compose(dir.to_str().unwrap()), "pasta vazia não tem compose");
            std::fs::write(dir.join(file), "services: {}\n").unwrap();
            assert!(has_compose(dir.to_str().unwrap()), "{file} conta como compose");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn projeto_sem_compose_nao_chama_o_docker() {
        let dir = scratch("sem");
        std::fs::write(dir.join("package.json"), "{}").unwrap();
        std::fs::write(dir.join("Dockerfile"), "FROM node\n").unwrap();
        std::fs::write(dir.join(".env"), "APP=1\nCOMPOSE_FILE=\n").unwrap();
        let called = std::cell::Cell::new(false);
        let (has, config) = load_config(dir.to_str().unwrap(), || {
            called.set(true);
            Err("no configuration file provided: not found".into())
        });
        assert!(!has);
        assert!(!called.get(), "sem compose, o docker compose config não roda");
        assert_eq!(config.unwrap_err(), NO_COMPOSE);
        assert_eq!(require_compose(false).unwrap_err(), NO_COMPOSE);
        assert!(require_compose(true).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn compose_que_aparece_depois_e_detectado() {
        let dir = scratch("depois");
        let path = dir.to_str().unwrap();
        assert!(!has_compose(path));
        std::fs::write(dir.join("compose.yml"), "services:\n  web:\n    image: nginx\n").unwrap();
        let (has, config) = load_config(path, || Ok(r#"{"name":"x","services":{"web":{"image":"nginx"}}}"#.into()));
        assert!(has);
        assert!(config.unwrap().services.contains_key("web"));
        // E some de novo se o arquivo for apagado.
        std::fs::remove_file(dir.join("compose.yml")).unwrap();
        assert!(!has_compose(path));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn compose_com_erro_continua_sendo_projeto_docker() {
        let dir = scratch("erro");
        std::fs::write(dir.join("docker-compose.yml"), "services: [").unwrap();
        let (has, config) = load_config(dir.to_str().unwrap(), || Err("yaml inválido".into()));
        assert!(has, "o erro do compose continua aparecendo como antes");
        assert_eq!(config.unwrap_err(), "yaml inválido");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn compose_file_no_env_conta_como_docker() {
        let dir = scratch("envfile");
        let path = dir.to_str().unwrap();
        std::fs::write(dir.join(".env"), "# comentário\nCOMPOSE_FILE=\"\"\n").unwrap();
        assert!(!has_compose(path), "COMPOSE_FILE vazio não conta");
        std::fs::write(dir.join(".env"), "APP=1\nexport COMPOSE_FILE = infra/dev.yml:infra/db.yml\n").unwrap();
        assert!(has_compose(path));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn caminhos_estranhos_nao_quebram_a_deteccao() {
        // Pasta que não existe: só responde que não há compose.
        assert!(!has_compose("/caminho/que/nao/existe/sheepdesk"));
        assert!(!has_compose(""));
        let (has, config) = load_config("/caminho/que/nao/existe/sheepdesk", || panic!("não deveria rodar"));
        assert!(!has);
        assert!(config.is_err());

        let dir = scratch("estranho");
        // Uma pasta com o nome do arquivo não é um compose.
        std::fs::create_dir_all(dir.join("compose.yaml")).unwrap();
        assert!(!has_compose(dir.to_str().unwrap()));
        // Espaços e acentos no caminho.
        let odd = dir.join("meu projeto ção");
        std::fs::create_dir_all(&odd).unwrap();
        std::fs::write(odd.join("compose.yml"), "services: {}\n").unwrap();
        assert!(has_compose(odd.to_str().unwrap()));
        // Barra no final do caminho.
        assert!(has_compose(&format!("{}/", odd.to_str().unwrap())));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Com o Docker real: `cargo test -- --ignored`. O projeto com compose lê como antes;
    /// o sem compose nem chega a chamar o `docker compose config`.
    #[test]
    #[ignore]
    fn detecao_com_o_docker_de_verdade() {
        let dir = scratch("real");
        let location = crate::runner::resolve(dir.to_str().unwrap()).unwrap();
        let read = || location.runner.run(Some(&location.exec_dir), "docker", &["compose", "config", "--format", "json"]);
        // Sem o arquivo, o compose de verdade reclamaria; aqui nem roda.
        assert!(read().is_err());
        let (has, config) = load_config(&location.host_dir, read);
        assert!(!has);
        assert_eq!(config.unwrap_err(), NO_COMPOSE);
        std::fs::write(dir.join("compose.yaml"), "services:\n  web:\n    image: nginx:alpine\n").unwrap();
        let (has, config) = load_config(&location.host_dir, read);
        assert!(has);
        assert!(config.unwrap().services.contains_key("web"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn segue_symlinks_para_o_compose_e_para_a_pasta() {
        let dir = scratch("symlink");
        let real = dir.join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("compose.yaml"), "services: {}\n").unwrap();
        // Pasta do projeto como symlink.
        let link = dir.join("atalho");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(has_compose(link.to_str().unwrap()));
        // Compose como symlink para um arquivo em outro lugar.
        let other = dir.join("outro");
        std::fs::create_dir_all(&other).unwrap();
        std::os::unix::fs::symlink(real.join("compose.yaml"), other.join("docker-compose.yml")).unwrap();
        assert!(has_compose(other.to_str().unwrap()));
        // Symlink quebrado não conta.
        let broken = dir.join("quebrado");
        std::fs::create_dir_all(&broken).unwrap();
        std::os::unix::fs::symlink(dir.join("nao-existe.yml"), broken.join("compose.yml")).unwrap();
        assert!(!has_compose(broken.to_str().unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
