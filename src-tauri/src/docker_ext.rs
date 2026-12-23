//! Recursos avançados de Docker: explorador de arquivos dentro do container,
//! redes e volumes do projeto.

use crate::docker::{self, Container};
use crate::runner::{Location, Runner};
use crate::{blocking, sail, App};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use tauri::State;

const MAX_FILE_BYTES: usize = 262_144;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ContainerEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ContainerFileContent {
    pub path: String,
    pub content: String,
    pub size: usize,
    pub truncated: bool,
    pub binary: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NetworkEndpoint {
    pub name: String,
    pub ipv4: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProjectNetwork {
    pub name: String,
    pub driver: String,
    pub subnet: String,
    pub containers: Vec<NetworkEndpoint>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProjectVolume {
    pub name: String,
    pub driver: String,
    pub mountpoint: String,
    pub size: String,
    pub in_use: bool,
    pub containers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProjectResources {
    pub networks: Vec<ProjectNetwork>,
    pub volumes: Vec<ProjectVolume>,
}

/// Valida e normaliza um caminho absoluto dentro do container.
pub fn sanitize_container_path(path: &str) -> Result<String, String> {
    if path.is_empty() {
        return Err(ts!("Informe um caminho dentro do container", "Enter a path inside the container").into());
    }
    if path.contains(['\0', '\r', '\n']) {
        return Err(ts!("Caminho contém caracteres inválidos", "The path contains invalid characters").into());
    }
    if !path.starts_with('/') {
        return Err(ts!("O caminho do container deve começar com `/`", "The container path must start with `/`").into());
    }

    let mut parts = Vec::new();
    for seg in path.split('/') {
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." {
            return Err(ts!("Caminho inválido: segmentos `.` e `..` não são permitidos", "Invalid path: `.` and `..` segments are not allowed").into());
        }
        parts.push(seg);
    }

    if parts.is_empty() {
        Ok("/".to_string())
    } else {
        Ok(format!("/{}", parts.join("/")))
    }
}

fn valid_service(service: &str) -> Result<(), String> {
    if service.is_empty()
        || service.starts_with('-')
        || service.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(ts!("Serviço inválido", "Invalid service").into());
    }
    Ok(())
}

fn valid_volume_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.starts_with('-')
        || name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '/' || c == '\\')
    {
        return Err(ts!("Nome de volume inválido", "Invalid volume name").into());
    }
    Ok(())
}

fn join_container_path(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn clean_modified(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 19
        && trimmed.as_bytes()[4] == b'-'
        && trimmed.as_bytes()[7] == b'-'
        && (trimmed.as_bytes()[10] == b' ' || trimmed.as_bytes()[10] == b'T')
    {
        return trimmed[..19].replace('T', " ");
    }
    trimmed.to_string()
}

fn looks_like_iso_date(tok: &str) -> bool {
    let b = tok.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[8..10].iter().all(u8::is_ascii_digit)
}

fn is_tz_offset(tok: &str) -> bool {
    let b = tok.as_bytes();
    (b.len() == 5 && (b[0] == b'+' || b[0] == b'-') && b[1..].iter().all(u8::is_ascii_digit))
        || (b.len() == 6
            && (b[0] == b'+' || b[0] == b'-')
            && b[3] == b':'
            && b[1..3].iter().all(u8::is_ascii_digit)
            && b[4..6].iter().all(u8::is_ascii_digit))
}

fn token_spans(line: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in line.char_indices() {
        if ch.is_whitespace() {
            if let Some(s) = start.take() {
                spans.push((s, idx));
            }
        } else if start.is_none() {
            start = Some(idx);
        }
    }
    if let Some(s) = start {
        spans.push((s, line.len()));
    }
    spans
}

fn parse_ls_line(dir: &str, line: &str) -> Option<ContainerEntry> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.is_empty() || line.starts_with("total ") {
        return None;
    }

    // Formato estruturado emitido pelo script quando `stat` está disponível.
    if line.starts_with("d\t") || line.starts_with("f\t") {
        let mut parts = line.splitn(4, '\t');
        let kind = parts.next()?;
        let size = parts.next()?.trim().parse::<u64>().unwrap_or(0);
        let modified = clean_modified(parts.next()?);
        let name = parts.next()?;
        if name.is_empty() || name == "." || name == ".." {
            return None;
        }
        return Some(ContainerEntry {
            name: name.to_string(),
            path: join_container_path(dir, name),
            is_dir: kind == "d",
            size,
            modified,
        });
    }

    // Fallback para saída de `ls -lAn` / `ls -lAn --full-time`.
    let spans = token_spans(line);
    if spans.len() < 8 {
        return None;
    }
    let perms = &line[spans[0].0..spans[0].1];
    let first = perms.chars().next()?;
    if perms.len() < 2 || !matches!(first, 'd' | '-' | 'l' | 'c' | 'b' | 'p' | 's') {
        return None;
    }
    let is_dir = first == 'd';
    let size = line[spans[4].0..spans[4].1].parse::<u64>().unwrap_or(0);
    let col5 = &line[spans[5].0..spans[5].1];
    let col6 = &line[spans[6].0..spans[6].1];

    let (modified, name_start) = if looks_like_iso_date(col5) {
        if spans.len() >= 9 && is_tz_offset(&line[spans[7].0..spans[7].1]) {
            (clean_modified(&format!("{col5} {col6}")), spans[8].0)
        } else {
            (clean_modified(&format!("{col5} {col6}")), spans[7].0)
        }
    } else if spans.len() >= 9 {
        let col7 = &line[spans[7].0..spans[7].1];
        (format!("{col5} {col6} {col7}"), spans[8].0)
    } else {
        return None;
    };

    let raw_name = &line[name_start..];
    let name = if first == 'l' {
        raw_name.split(" -> ").next().unwrap_or(raw_name)
    } else {
        raw_name
    };
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }

    Some(ContainerEntry {
        name: name.to_string(),
        path: join_container_path(dir, name),
        is_dir,
        size,
        modified,
    })
}

/// Interpreta a listagem de entradas dentro do container, ordenando pastas primeiro e depois por nome.
pub fn parse_ls_entries(dir: &str, out: &str) -> Vec<ContainerEntry> {
    let mut entries: Vec<ContainerEntry> = out
        .lines()
        .filter_map(|line| parse_ls_line(dir, line))
        .collect();
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    entries
}

/// Constrói o conteúdo de arquivo respeitando o limite de 256 KiB e detectando binários por byte `\0`.
pub fn build_file_content(path: String, bytes: &[u8]) -> ContainerFileContent {
    let truncated = bytes.len() > MAX_FILE_BYTES;
    let slice = &bytes[..bytes.len().min(MAX_FILE_BYTES)];
    let binary = slice.contains(&0);
    let content = if binary {
        String::new()
    } else {
        String::from_utf8_lossy(slice).into_owned()
    };
    ContainerFileContent {
        path,
        content,
        size: slice.len(),
        truncated,
        binary,
    }
}

const LS_SCRIPT: &str = r#"[ -d "$SD_PATH" ] || { echo "$SD_MSG: $SD_PATH" >&2; exit 1; }
cd "$SD_PATH" || exit 1
if command -v stat >/dev/null 2>&1; then
  for p in .[!.]* ..?* *; do
    [ -e "./$p" ] || [ -L "./$p" ] || continue
    if [ -d "./$p" ]; then t="d"; else t="f"; fi
    s="$(stat -L -c '%s' "./$p" 2>/dev/null || stat -c '%s' "./$p" 2>/dev/null || echo 0)"
    m="$(stat -L -c '%y' "./$p" 2>/dev/null || stat -c '%y' "./$p" 2>/dev/null || echo '')"
    printf '%s\t%s\t%s\t%s\n' "$t" "$s" "$m" "$p"
  done
else
  ls -lAn --full-time 2>/dev/null || ls -lAn
fi"#;

const READ_SCRIPT: &str = r#"[ -f "$SD_PATH" ] || { echo "$SD_MSG: $SD_PATH" >&2; exit 1; }
head -c 262145 "$SD_PATH""#;

fn build_compose_exec_args(
    env: &[String],
    service: &str,
    sd_path: &str,
    script: &str,
) -> (&'static str, Vec<String>) {
    let env_pair = format!("SD_PATH={sd_path}");
    let args = ["compose", "exec", "-T", "-e", env_pair.as_str(), service, "sh", "-c", script];
    sail::docker(env, &args)
}

fn ensure_service_in_project(a: &App, id: i64, service: &str) -> Result<(Location, Vec<String>), String> {
    valid_service(service)?;
    let loaded = a.load(&a.project(id)?, false)?;
    let config = loaded.config?;
    if !config.services.contains_key(service) {
        return Err(ts!("Serviço não encontrado no compose deste projeto", "Service not found in this project's compose").into());
    }
    let env = sail::env(&loaded.location);
    Ok((loaded.location, env))
}

/// Lista diretórios e arquivos de um caminho dentro do container de um serviço.
#[tauri::command]
pub async fn container_ls(
    app: State<'_, App>,
    id: i64,
    service: String,
    path: String,
) -> Result<Vec<ContainerEntry>, String> {
    blocking(app, move |a| {
        let clean = sanitize_container_path(&path)?;
        let (location, env) = ensure_service_in_project(&a, id, &service)?;
        let (program, full_args) = build_compose_exec_args(&env, &service, &clean, &LS_SCRIPT.replace("$SD_MSG", ts!("Diretório não encontrado", "Directory not found")));
        let refs: Vec<&str> = full_args.iter().map(String::as_str).collect();
        let out = location
            .runner
            .run(Some(&location.exec_dir), program, &refs)?;
        Ok(parse_ls_entries(&clean, &out))
    })
    .await
}

/// Lê até 256 KiB de um arquivo dentro do container, sinalizando binários e truncamento.
#[tauri::command]
pub async fn container_read_file(
    app: State<'_, App>,
    id: i64,
    service: String,
    path: String,
) -> Result<ContainerFileContent, String> {
    blocking(app, move |a| {
        let clean = sanitize_container_path(&path)?;
        let (location, env) = ensure_service_in_project(&a, id, &service)?;
        let (program, full_args) = build_compose_exec_args(&env, &service, &clean, &READ_SCRIPT.replace("$SD_MSG", ts!("Arquivo não encontrado ou é um diretório", "File not found or it is a directory")));
        let refs: Vec<&str> = full_args.iter().map(String::as_str).collect();

        let mut cmd = location
            .runner
            .build(Some(&location.exec_dir), program, &refs);
        let out = cmd
            .output()
            .map_err(|e| tr!("Não foi possível executar {program}: {e}", "Could not run {program}: {e}"))?;
        if !out.status.success() {
            let mut msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if msg.is_empty() {
                msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
            }
            return Err(if msg.is_empty() {
                ts!("Falha ao ler arquivo no container", "Failed to read the file in the container").into()
            } else {
                msg
            });
        }
        Ok(build_file_content(clean, &out.stdout))
    })
    .await
}

/// Interpreta o JSON de `docker network inspect`.
pub fn parse_network_inspect(json: &str) -> Result<Vec<ProjectNetwork>, String> {
    let v: Value = serde_json::from_str(json)
        .map_err(|e| tr!("Resposta inesperada do docker network inspect: {e}", "Unexpected response from docker network inspect: {e}"))?;
    let arr = v
        .as_array()
        .ok_or_else(|| ts!("Resposta do docker network inspect não é uma lista", "The response from docker network inspect is not a list").to_string())?;

    let mut networks = Vec::new();
    for item in arr {
        let name = item["Name"].as_str().unwrap_or_default().trim().to_string();
        if name.is_empty() {
            continue;
        }
        let driver = item["Driver"].as_str().unwrap_or_default().trim().to_string();
        let subnet = item["IPAM"]["Config"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["Subnet"].as_str().map(str::trim))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", ");

        let mut containers = Vec::new();
        if let Some(obj) = item["Containers"].as_object() {
            for (_, c) in obj {
                let cname = c["Name"].as_str().unwrap_or_default().trim().to_string();
                if cname.is_empty() {
                    continue;
                }
                let ipv4 = c["IPv4Address"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                containers.push(NetworkEndpoint { name: cname, ipv4 });
            }
        }
        containers.sort_by(|a, b| a.name.cmp(&b.name));

        networks.push(ProjectNetwork {
            name,
            driver,
            subnet,
            containers,
        });
    }
    networks.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(networks)
}

/// Interpreta o JSON de `docker volume inspect`, cruzando com containers em uso e tamanhos.
pub fn parse_volume_inspect(
    json: &str,
    usage: &HashMap<String, Vec<String>>,
    sizes: &HashMap<String, String>,
) -> Result<Vec<ProjectVolume>, String> {
    let v: Value = serde_json::from_str(json)
        .map_err(|e| tr!("Resposta inesperada do docker volume inspect: {e}", "Unexpected response from docker volume inspect: {e}"))?;
    let arr = v
        .as_array()
        .ok_or_else(|| ts!("Resposta do docker volume inspect não é uma lista", "The response from docker volume inspect is not a list").to_string())?;

    let mut volumes = Vec::new();
    for item in arr {
        let name = item["Name"].as_str().unwrap_or_default().trim().to_string();
        if name.is_empty() {
            continue;
        }
        let driver = item["Driver"].as_str().unwrap_or_default().trim().to_string();
        let mountpoint = item["Mountpoint"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string();
        let containers = usage.get(&name).cloned().unwrap_or_default();
        let ref_count = item["UsageData"]["RefCount"].as_i64().unwrap_or(0);
        let in_use = !containers.is_empty() || ref_count > 0;
        let size = sizes.get(&name).cloned().unwrap_or_default();

        volumes.push(ProjectVolume {
            name,
            driver,
            mountpoint,
            size,
            in_use,
            containers,
        });
    }
    volumes.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(volumes)
}

fn parse_container_volume_mounts(out: &str) -> HashMap<String, Vec<String>> {
    let mut by_vol: HashMap<String, BTreeSet<String>> = HashMap::new();
    for line in out.lines() {
        let Some((raw_name, raw_vols)) = line.split_once('\t') else {
            continue;
        };
        let cname = raw_name.trim().trim_start_matches('/').to_string();
        if cname.is_empty() {
            continue;
        }
        for vol in raw_vols.split(',') {
            let vol = vol.trim();
            if !vol.is_empty() {
                by_vol.entry(vol.to_string()).or_default().insert(cname.clone());
            }
        }
    }
    by_vol
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect()
}

fn volume_usage_map(runner: &Runner, containers: &[Container]) -> HashMap<String, Vec<String>> {
    let ids: Vec<&str> = containers
        .iter()
        .map(|c| c.id.trim())
        .filter(|s| !s.is_empty() && !s.starts_with('-') && !s.chars().any(char::is_whitespace))
        .collect();
    if ids.is_empty() {
        return HashMap::new();
    }
    let mut args = vec![
        "inspect",
        "--format",
        "{{.Name}}\t{{range .Mounts}}{{if eq .Type \"volume\"}}{{.Name}},{{end}}{{end}}",
    ];
    args.extend(ids);
    match runner.run(None, "docker", &args) {
        Ok(out) => parse_container_volume_mounts(&out),
        Err(_) => HashMap::new(),
    }
}

fn parse_system_df_volumes(out: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return map;
    }

    let collect_entry = |v: &Value, map: &mut HashMap<String, String>| {
        if let (Some(name), Some(size)) = (v["Name"].as_str(), v["Size"].as_str()) {
            let name = name.trim();
            let size = size.trim();
            if !name.is_empty() && !size.is_empty() {
                map.insert(name.to_string(), size.to_string());
            }
        }
    };

    for line in trimmed.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(vols) = v["Volumes"].as_array() {
            for vol in vols {
                collect_entry(vol, &mut map);
            }
        } else if v["Type"]
            .as_str()
            .is_some_and(|t| t.eq_ignore_ascii_case("volumes") || t.eq_ignore_ascii_case("volume"))
            || v.get("Mountpoint").is_some()
            || v.get("Links").is_some()
        {
            collect_entry(&v, &mut map);
        }
    }
    map
}

fn volume_sizes_map(runner: &Runner) -> HashMap<String, String> {
    match runner.run(None, "docker", &["system", "df", "-v", "--format", "{{json .}}"]) {
        Ok(out) => parse_system_df_volumes(&out),
        Err(_) => HashMap::new(),
    }
}

fn resolve_project_resources(a: &App, id: i64) -> Result<(Location, ProjectResources), String> {
    let loaded = a.load(&a.project(id)?, false)?;
    loaded.require_compose()?;
    let location = loaded.location;
    let containers = docker::list_containers(&location.runner)?;

    let mut compose_name = loaded
        .config
        .as_ref()
        .ok()
        .map(|c| c.name.trim().to_string())
        .filter(|n| !n.is_empty());

    if compose_name.is_none() {
        compose_name = containers
            .iter()
            .find(|c| docker::belongs_to(c, &location) && !c.project.trim().is_empty())
            .map(|c| c.project.trim().to_string());
    }

    let Some(compose_name) = compose_name else {
        if let Err(e) = loaded.config {
            return Err(e);
        }
        return Ok((
            location,
            ProjectResources {
                networks: Vec::new(),
                volumes: Vec::new(),
            },
        ));
    };

    let filter = format!("label=com.docker.compose.project={compose_name}");

    let net_out = location.runner.run(
        None,
        "docker",
        &["network", "ls", "--filter", &filter, "--format", "{{.Name}}"],
    )?;
    let net_names: Vec<&str> = net_out
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('-'))
        .collect();
    let networks = if net_names.is_empty() {
        Vec::new()
    } else {
        let mut args = vec!["network", "inspect"];
        args.extend(net_names);
        let inspect_json = location.runner.run(None, "docker", &args)?;
        parse_network_inspect(&inspect_json)?
    };

    let vol_out = location.runner.run(
        None,
        "docker",
        &["volume", "ls", "--filter", &filter, "--format", "{{.Name}}"],
    )?;
    let vol_names: Vec<&str> = vol_out
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('-'))
        .collect();
    let volumes = if vol_names.is_empty() {
        Vec::new()
    } else {
        let usage = volume_usage_map(&location.runner, &containers);
        let sizes = volume_sizes_map(&location.runner);
        let mut args = vec!["volume", "inspect"];
        args.extend(vol_names);
        let inspect_json = location.runner.run(None, "docker", &args)?;
        parse_volume_inspect(&inspect_json, &usage, &sizes)?
    };

    Ok((location, ProjectResources { networks, volumes }))
}

/// Lista as redes e os volumes associados ao projeto Compose.
#[tauri::command]
pub async fn docker_project_resources(app: State<'_, App>, id: i64) -> Result<ProjectResources, String> {
    blocking(app, move |a| {
        let (_, resources) = resolve_project_resources(&a, id)?;
        Ok(resources)
    })
    .await
}

/// Remove um volume do projeto após validar que ele pertence ao projeto e não está em uso.
#[tauri::command]
pub async fn docker_remove_volume(
    app: State<'_, App>,
    id: i64,
    volume_name: String,
) -> Result<(), String> {
    blocking(app, move |a| {
        valid_volume_name(&volume_name)?;
        let (location, resources) = resolve_project_resources(&a, id)?;
        let vol = resources
            .volumes
            .iter()
            .find(|v| v.name == volume_name)
            .ok_or_else(|| ts!("Volume não encontrado neste projeto", "Volume not found in this project").to_string())?;
        if vol.in_use {
            return Err(tr!(
                "O volume `{}` está em uso por: {}", "The volume `{}` is in use by: {}",
                vol.name,
                vol.containers.join(", ")
            ));
        }
        location
            .runner
            .run(None, "docker", &["volume", "rm", &volume_name])?;
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valida_e_normaliza_caminhos_do_container() {
        assert_eq!(sanitize_container_path("/").unwrap(), "/");
        assert_eq!(sanitize_container_path("///").unwrap(), "/");
        assert_eq!(sanitize_container_path("/var//www/html/").unwrap(), "/var/www/html");
        assert_eq!(sanitize_container_path("/var/.env").unwrap(), "/var/.env");
        assert_eq!(sanitize_container_path("/var/..hidden").unwrap(), "/var/..hidden");
        assert_eq!(sanitize_container_path("/var/my dir/file.txt").unwrap(), "/var/my dir/file.txt");

        assert!(sanitize_container_path("").is_err());
        assert!(sanitize_container_path("var/www").is_err());
        assert!(sanitize_container_path("/var/\0etc").is_err());
        assert!(sanitize_container_path("/var/\netc").is_err());
        assert!(sanitize_container_path("/var/\retc").is_err());
        assert!(sanitize_container_path("/var/./www").is_err());
        assert!(sanitize_container_path("/var/../etc").is_err());
        assert!(sanitize_container_path("/..").is_err());
    }

    #[test]
    fn interpreta_listagem_estruturada_e_ls_com_espacos_e_ordena_pastas_primeiro() {
        let tsv = "\
f\t128\t2025-05-01 10:20:30.000000000 +0000\t.env
d\t4096\t2025-05-01 09:00:00.000000000 +0000\tapp src
f\t10\t2025-05-01 08:00:00\tzebra.txt
d\t4096\t2025-05-01 07:00:00\t.git
";
        let entries = parse_ls_entries("/var/www", tsv);
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].name, ".git");
        assert!(entries[0].is_dir);
        assert_eq!(entries[0].path, "/var/www/.git");
        assert_eq!(entries[1].name, "app src");
        assert!(entries[1].is_dir);
        assert_eq!(entries[2].name, ".env");
        assert!(!entries[2].is_dir);
        assert_eq!(entries[2].modified, "2025-05-01 10:20:30");
        assert_eq!(entries[3].name, "zebra.txt");

        let ls_out = "\
total 12
drwxr-xr-x 2 0 0 4096 2025-05-01 12:30:05.123456789 +0000 my  folder
-rw-r--r-- 1 1000 1000 42 May  1 12:34 readme now.md
lrwxrwxrwx 1 0 0 11 May  1 12:34 link.txt -> target.txt
-rw-r--r-- 1 0 0 99 2025-05-01 12:34 -leading-dash.txt
";
        let ls_entries = parse_ls_entries("/", ls_out);
        assert_eq!(ls_entries.len(), 4);
        assert_eq!(ls_entries[0].name, "my  folder");
        assert_eq!(ls_entries[0].path, "/my  folder");
        assert!(ls_entries[0].is_dir);
        assert_eq!(ls_entries[1].name, "-leading-dash.txt");
        assert_eq!(ls_entries[1].size, 99);
        assert_eq!(ls_entries[2].name, "link.txt");
        assert_eq!(ls_entries[3].name, "readme now.md");
        assert_eq!(ls_entries[3].size, 42);
    }

    #[test]
    fn detecta_binario_e_truncamento_na_leitura_de_arquivo() {
        let text = build_file_content("/app/.env".into(), b"APP_ENV=local\n");
        assert!(!text.binary);
        assert!(!text.truncated);
        assert_eq!(text.size, 14);
        assert_eq!(text.content, "APP_ENV=local\n");

        let bin = build_file_content("/app/bin".into(), b"ELF\x00\x01\x02");
        assert!(bin.binary);
        assert!(!bin.truncated);
        assert_eq!(bin.content, "");
        assert_eq!(bin.size, 6);

        let large = vec![b'a'; MAX_FILE_BYTES + 1];
        let trunc = build_file_content("/app/big.log".into(), &large);
        assert!(!trunc.binary);
        assert!(trunc.truncated);
        assert_eq!(trunc.size, MAX_FILE_BYTES);
        assert_eq!(trunc.content.len(), MAX_FILE_BYTES);
    }

    #[test]
    fn interpreta_network_inspect_json() {
        let json = r#"[
            {
                "Name": "proj_default",
                "Driver": "bridge",
                "IPAM": {
                    "Config": [{ "Subnet": "172.20.0.0/16" }]
                },
                "Containers": {
                    "c2": { "Name": "proj-db-1", "IPv4Address": "172.20.0.3/16" },
                    "c1": { "Name": "proj-app-1", "IPv4Address": "172.20.0.2/16" }
                }
            }
        ]"#;
        let nets = parse_network_inspect(json).unwrap();
        assert_eq!(nets.len(), 1);
        assert_eq!(nets[0].name, "proj_default");
        assert_eq!(nets[0].driver, "bridge");
        assert_eq!(nets[0].subnet, "172.20.0.0/16");
        assert_eq!(
            nets[0].containers,
            vec![
                NetworkEndpoint { name: "proj-app-1".into(), ipv4: "172.20.0.2/16".into() },
                NetworkEndpoint { name: "proj-db-1".into(), ipv4: "172.20.0.3/16".into() },
            ]
        );
    }

    #[test]
    fn interpreta_volume_inspect_json_e_cruzamento_de_uso() {
        let json = r#"[
            {
                "Name": "proj_pgdata",
                "Driver": "local",
                "Mountpoint": "/var/lib/docker/volumes/proj_pgdata/_data"
            },
            {
                "Name": "proj_cache",
                "Driver": "local",
                "Mountpoint": "/var/lib/docker/volumes/proj_cache/_data"
            }
        ]"#;
        let mounts_out = "/proj-db-1\tproj_pgdata,\n/proj-worker-1\tproj_pgdata,\n";
        let usage = parse_container_volume_mounts(mounts_out);
        let df_out = r#"{"Volumes":[{"Name":"proj_pgdata","Size":"142.5MB"},{"Name":"proj_cache","Size":"0B"}]}"#;
        let sizes = parse_system_df_volumes(df_out);

        let vols = parse_volume_inspect(json, &usage, &sizes).unwrap();
        assert_eq!(vols.len(), 2);
        assert_eq!(vols[0].name, "proj_cache");
        assert!(!vols[0].in_use);
        assert!(vols[0].containers.is_empty());
        assert_eq!(vols[0].size, "0B");

        assert_eq!(vols[1].name, "proj_pgdata");
        assert!(vols[1].in_use);
        assert_eq!(vols[1].containers, vec!["proj-db-1", "proj-worker-1"]);
        assert_eq!(vols[1].size, "142.5MB");
    }
}
