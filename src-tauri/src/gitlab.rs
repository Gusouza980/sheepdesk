//! Integração com GitLab (gitlab.com e instâncias self-hosted) pela API v4.

use crate::github::{Issue, MergedPull, Pull, PullFile, RateLimit, ReleaseInfo, Repository, WorkflowJob, WorkflowRun};
use crate::http;
use crate::runner::Runner;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

static ETAG_CACHE: LazyLock<Mutex<HashMap<(String, String), (String, Value)>>> = LazyLock::new(Default::default);
static RATE_LIMITS: LazyLock<Mutex<HashMap<String, RateLimit>>> = LazyLock::new(Default::default);

fn hash_token(token: Option<&str>) -> String {
    let Some(t) = token else { return "anon".into() };
    let mut h: u64 = 0xcbf29ce484222325;
    for b in t.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn project_prefix(path: &str) -> Option<String> {
    let rest = path.strip_prefix("/projects/")?;
    let encoded = rest.split('/').next().filter(|s| !s.is_empty())?;
    Some(format!("/projects/{encoded}"))
}

fn valid_segment(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s != "."
        && s != ".."
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

fn check_slug(value: &str, label: &str) -> Result<(), String> {
    if valid_segment(value) {
        Ok(())
    } else {
        Err(tr!("{label} inválido: {value}", "Invalid {label}: {value}"))
    }
}

fn check_namespace(value: &str, label: &str) -> Result<(), String> {
    let valid = !value.is_empty() && value.split('/').all(valid_segment);
    if valid {
        Ok(())
    } else {
        Err(tr!("{label} inválido: {value}", "Invalid {label}: {value}"))
    }
}

pub(crate) fn project_id(owner: &str, repo: &str) -> Result<String, String> {
    check_namespace(owner, ts!("Grupo ou dono", "Group or owner"))?;
    check_slug(repo, ts!("Repositório", "Repository"))?;
    Ok(percent_encode(&format!("{owner}/{repo}")))
}

/// Normaliza a URL base do GitLab e devolve `(base_url, host_lowercase)`.
pub fn normalize_base_url(input: &str) -> Result<(String, String), String> {
    let raw = input.trim();
    if raw.is_empty() {
        return Ok(("https://gitlab.com".into(), "gitlab.com".into()));
    }
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(ts!("A URL do GitLab não pode conter espaços nem caracteres de controle.", "The GitLab URL cannot contain spaces or control characters.").into());
    }
    if raw.contains('?') || raw.contains('#') {
        return Err(ts!("A URL do GitLab não deve conter parâmetros de consulta ou fragmentos.", "The GitLab URL must not contain query parameters or fragments.").into());
    }

    let (scheme, rest) = if let Some((s, r)) = raw.split_once("://") {
        let lower = s.to_ascii_lowercase();
        if lower != "http" && lower != "https" {
            return Err(ts!("A URL do GitLab deve começar com http:// ou https://.", "The GitLab URL must start with http:// or https://.").into());
        }
        (lower, r)
    } else {
        let authority = raw.split('/').next().unwrap_or("");
        let host_part = if authority.starts_with('[') {
            authority.split(']').next().map(|h| format!("{h}]")).unwrap_or_default()
        } else {
            authority.split(':').next().unwrap_or("").to_string()
        };
        let looks_like_domain = !host_part.is_empty()
            && (host_part.contains('.') || host_part.eq_ignore_ascii_case("localhost"));
        if !looks_like_domain {
            return Err(ts!("Informe uma URL ou domínio válido para o GitLab (ex.: gitlab.empresa.com).", "Enter a valid URL or domain for GitLab (e.g. gitlab.company.com).").into());
        }
        ("https".to_string(), raw)
    };

    let mut clean = format!("{scheme}://{rest}");
    loop {
        let trimmed = clean.trim_end_matches('/');
        let bytes = trimmed.as_bytes();
        if bytes.len() >= 7 && bytes[bytes.len() - 7..].eq_ignore_ascii_case(b"/api/v4") {
            clean = trimmed[..bytes.len() - 7].to_string();
        } else {
            clean = trimmed.to_string();
            break;
        }
    }

    let after_scheme = clean.split_once("://").map_or("", |(_, r)| r);
    let (authority, subpath) = match after_scheme.split_once('/') {
        Some((a, s)) => (a, Some(s)),
        None => (after_scheme, None),
    };
    if authority.is_empty() {
        return Err(ts!("Informe o host na URL do GitLab.", "Enter the host in the GitLab URL.").into());
    }
    if authority.contains('@') {
        return Err(ts!("A URL do GitLab não deve conter usuário ou senha.", "The GitLab URL must not contain a user or password.").into());
    }

    let (host, port) = if authority.starts_with('[') {
        let end = authority.find(']').ok_or(ts!("Host IPv6 inválido na URL do GitLab.", "Invalid IPv6 host in the GitLab URL."))?;
        let h = &authority[..=end];
        let rest_port = &authority[end + 1..];
        if rest_port.is_empty() {
            (h, None)
        } else if let Some(p) = rest_port.strip_prefix(':') {
            (h, Some(p))
        } else {
            return Err(ts!("Host inválido na URL do GitLab.", "Invalid host in the GitLab URL.").into());
        }
    } else if let Some((h, p)) = authority.split_once(':') {
        (h, Some(p))
    } else {
        (authority, None)
    };

    if let Some(p) = port {
        if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
            return Err(ts!("Porta inválida na URL do GitLab.", "Invalid port in the GitLab URL.").into());
        }
    }

    let host_valid = if host.starts_with('[') {
        host.len() > 2 && host[1..host.len() - 1].chars().all(|c| c.is_ascii_hexdigit() || c == ':')
    } else {
        !host.is_empty()
            && !host.starts_with('.')
            && !host.ends_with('.')
            && !host.contains("..")
            && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))
    };
    if !host_valid {
        return Err(ts!("Host inválido na URL do GitLab.", "Invalid host in the GitLab URL.").into());
    }

    let host_lower = host.to_ascii_lowercase();
    let auth_lower = authority.to_ascii_lowercase();
    let base_url = match subpath {
        Some(s) if !s.is_empty() => format!("{scheme}://{auth_lower}/{s}"),
        _ => format!("{scheme}://{auth_lower}"),
    };
    Ok((base_url, host_lower))
}

/// Extrai `scheme://authority` (sem credenciais) quando o remoto é `http://` ou `https://`.
pub fn origin_base(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme_lower = scheme.to_ascii_lowercase();
    if scheme_lower != "http" && scheme_lower != "https" {
        return None;
    }
    let authority = rest.split('/').next()?;
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if host_port.is_empty() || host_port.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    Some(format!("{scheme_lower}://{}", host_port.to_ascii_lowercase()))
}

/// Extrai `(host, namespace_path, project_name)` de um remoto GitLab, aceitando subgrupos e subcaminho da instância.
pub fn parse_remote(url: &str, configured_base_or_host: &str) -> Option<(String, String, String)> {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url).trim_end_matches('/');

    let (is_http, host, mut path) = if let Some((scheme, rest)) = url.split_once("://") {
        let lower_scheme = scheme.to_ascii_lowercase();
        if !matches!(lower_scheme.as_str(), "http" | "https" | "ssh") {
            return None;
        }
        let (authority, path) = rest.split_once('/')?;
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let host = if host_port.starts_with('[') {
            host_port.split(']').next().map(|h| format!("{h}]"))?
        } else {
            host_port.split(':').next()?.to_string()
        };
        (lower_scheme == "http" || lower_scheme == "https", host, path)
    } else if let Some((user_host, path)) = url.split_once(':') {
        if user_host.contains('/') || user_host.contains('\\') {
            return None;
        }
        let (user, host) = user_host.split_once('@')?;
        if user.is_empty() || user.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return None;
        }
        (false, host.to_string(), path)
    } else {
        return None;
    };

    let host = host.to_ascii_lowercase();
    if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }

    let (configured, configured_subpath) = if configured_base_or_host.contains("://") {
        if let Ok((norm_base, norm_host)) = normalize_base_url(configured_base_or_host) {
            let after = norm_base.split_once("://").map_or("", |(_, r)| r);
            let sub = after.split_once('/').map_or("", |(_, s)| s).to_string();
            (norm_host, sub)
        } else {
            (configured_base_or_host.trim().to_ascii_lowercase(), String::new())
        }
    } else {
        (configured_base_or_host.trim().to_ascii_lowercase(), String::new())
    };
    let is_gitlab = host == "gitlab.com"
        || host == "www.gitlab.com"
        || host.starts_with("gitlab.")
        || (!configured.is_empty() && host == configured);
    if !is_gitlab {
        return None;
    }

    if is_http && !configured_subpath.is_empty() && host == configured {
        let prefix = format!("{configured_subpath}/");
        if let Some(stripped) = path.strip_prefix(&prefix) {
            path = stripped;
        }
    }

    let (namespace, name) = path.rsplit_once('/')?;
    if namespace.is_empty() || name.is_empty() || !path.split('/').all(valid_segment) {
        return None;
    }
    Some((host, namespace.to_string(), name.to_string()))
}

fn valid_cli_host(host: &str) -> Option<&str> {
    let h = host.trim();
    if h.is_empty()
        || h.starts_with('-')
        || h.chars().any(|c| c.is_whitespace() || c.is_control())
        || !h.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c))
    {
        return None;
    }
    Some(h)
}

/// Variáveis com que o `glab` responde o mesmo token para qualquer servidor.
const GLAB_ENV: [&str; 3] = ["GITLAB_TOKEN", "GITLAB_ACCESS_TOKEN", "OAUTH_TOKEN"];

/// Token do `glab` (GitLab CLI) para o host informado, se configurado. Fora dos servidores
/// confiáveis, só vale o login feito para aquele host: o token do ambiente não é usado.
pub fn glab_token(host: &str, trusted: bool) -> Option<String> {
    let host = valid_cli_host(host)?;
    let from_env = !trusted && GLAB_ENV.iter().any(|v| std::env::var_os(v).is_some());
    let trim = |t: String| Some(t.trim().to_string()).filter(|t| !t.is_empty());
    if !from_env {
        if let Ok(token) = Runner::Native.run(None, "glab", &["config", "get", "token", "--host", host]) {
            return trim(token);
        }
    }
    if cfg!(windows) {
        let distro = crate::runner::default_distro().ok()?;
        let script = if trusted {
            "glab config get token --host \"$1\"".to_string()
        } else {
            format!("unset {}; glab config get token --host \"$1\"", GLAB_ENV.join(" "))
        };
        return Runner::Wsl(distro)
            .run(None, "bash", &["-lc", &script, "--", host])
            .ok()
            .and_then(trim);
    }
    None
}

/// Senha que o próprio Git já guarda para o host GitLab informado.
pub fn git_token(runner: &Runner, host: &str) -> Option<String> {
    let host = valid_cli_host(host)?;
    let input = format!("protocol=https\nhost={host}\n\n");
    let args = ["-c", "credential.interactive=false", "credential", "fill"];
    let output = match runner {
        Runner::Native => runner.run_with_input(None, "git", &args, Some(&input)),
        Runner::Wsl(_) => {
            let mut all = vec!["GIT_TERMINAL_PROMPT=0", "GCM_INTERACTIVE=never", "git"];
            all.extend(args);
            runner.run_with_input(None, "env", &all, Some(&input))
        }
    };
    output.ok()?.lines().find_map(|l| l.strip_prefix("password=").map(str::to_string))
}

/// Codifica todos os bytes fora de `[A-Za-z0-9._~-]` em `%XX` maiúsculo.
pub fn percent_encode(s: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Converte data ISO-8601 (`YYYY-MM-DDTHH:MM:SS[.fff](Z|±HH:MM)`) em segundos desde a época Unix.
pub(crate) fn parse_iso_epoch_secs(iso: &str) -> Option<i64> {
    let trimmed = iso.trim();
    let (dt, offset_secs) = if let Some(s) = trimmed.strip_suffix('Z') {
        (s, 0i64)
    } else if let Some((pos, sign)) = trimmed
        .rfind('+')
        .map(|p| (p, 1i64))
        .or_else(|| trimmed.rfind('-').filter(|&p| p > 10).map(|p| (p, -1i64)))
    {
        let tz = &trimmed[pos + 1..];
        let (th, tm) = tz.split_once(':')?;
        let oh: i64 = th.parse().ok()?;
        let om: i64 = tm.parse().ok()?;
        if !(0..=23).contains(&oh) || !(0..=59).contains(&om) {
            return None;
        }
        (&trimmed[..pos], sign * (oh * 3_600 + om * 60))
    } else {
        return None;
    };

    let (date, time) = dt.split_once('T')?;
    let time = time.split_once('.').map_or(time, |(t, _)| t);
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    if d.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut t = time.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let min: i64 = t.next()?.parse().ok()?;
    let sec: i64 = t.next()?.parse().ok()?;
    if t.next().is_some() || !(0..=23).contains(&hour) || !(0..=59).contains(&min) || !(0..=59).contains(&sec) {
        return None;
    }
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86_400 + hour * 3_600 + min * 60 + sec - offset_secs)
}

fn repository(v: &Value) -> Repository {
    let text = |path: &str| v.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string();
    let full_path = text("/path_with_namespace");
    let (owner, name) = full_path.rsplit_once('/').map_or_else(
        || (text("/namespace/full_path"), text("/path")),
        |(o, n)| (o.to_string(), n.to_string()),
    );
    Repository {
        owner,
        name,
        private: v.get("visibility").and_then(Value::as_str) == Some("private"),
        fork: v.get("forked_from_project").is_some_and(|f| !f.is_null()),
        archived: v.get("archived").and_then(Value::as_bool).unwrap_or(false),
        description: text("/description"),
        language: String::new(),
        pushed_at: text("/last_activity_at"),
        url: text("/web_url"),
    }
}

pub(crate) fn pull(v: &Value) -> Pull {
    let text = |path: &str| v.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string();
    let title = text("/title");
    let author = {
        let u = text("/author/username");
        if u.is_empty() { text("/author/name") } else { u }
    };
    let head_sha = {
        let s = text("/sha");
        if s.is_empty() { text("/diff_refs/head_sha") } else { s }
    };
    let draft = v
        .get("draft")
        .and_then(Value::as_bool)
        .or_else(|| v.get("work_in_progress").and_then(Value::as_bool))
        .unwrap_or_else(|| title.starts_with("Draft: ") || title.starts_with("WIP: "));
    let state = match text("/state").as_str() {
        "opened" => "open".to_string(),
        other => other.to_string(),
    };
    let changed_files = v
        .get("changes_count")
        .and_then(|c| c.as_u64().or_else(|| c.as_str().and_then(|s| s.parse::<u64>().ok())));
    let requested_reviewers = v
        .get("reviewers")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|r| r.get("username").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    Pull {
        number: v.get("iid").and_then(Value::as_u64).unwrap_or_default(),
        title,
        author,
        head: text("/source_branch"),
        base: text("/target_branch"),
        head_sha,
        draft,
        state,
        updated_at: text("/updated_at"),
        url: text("/web_url"),
        body: text("/description"),
        additions: None,
        deletions: None,
        changed_files,
        commits: None,
        requested_reviewers,
        same_repo: match (v.get("source_project_id").and_then(Value::as_u64), v.get("target_project_id").and_then(Value::as_u64)) {
            (Some(a), Some(b)) => Some(a == b),
            _ => None,
        },
    }
}

fn count_diff_lines(diff: &str) -> (u64, u64) {
    let mut additions = 0u64;
    let mut deletions = 0u64;
    for line in diff.lines() {
        if line.starts_with('+') && !line.starts_with("+++") {
            additions += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            deletions += 1;
        }
    }
    (additions, deletions)
}

fn pull_file(v: &Value) -> PullFile {
    let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let flag = |key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
    let new_file = flag("new_file");
    let deleted_file = flag("deleted_file");
    let renamed_file = flag("renamed_file");
    let new_path = text("new_path");
    let old_path = text("old_path");
    let filename = if new_path.is_empty() { old_path.clone() } else { new_path };
    let previous_filename = if renamed_file && !old_path.is_empty() {
        Some(old_path)
    } else {
        None
    };
    let status = if new_file {
        "added"
    } else if deleted_file {
        "removed"
    } else if renamed_file {
        "renamed"
    } else {
        "modified"
    }
    .to_string();
    let raw_diff = v.get("diff").and_then(Value::as_str).unwrap_or_default();
    let (additions, deletions) = count_diff_lines(raw_diff);
    let patch = if raw_diff.is_empty() { None } else { Some(raw_diff.to_string()) };
    PullFile { filename, previous_filename, status, additions, deletions, patch }
}

pub(crate) fn parse_pull_files(value: &Value) -> Result<Vec<PullFile>, String> {
    let items = value.as_array().ok_or(ts!("Resposta inesperada do GitLab ao listar diffs", "Unexpected response from GitLab while listing diffs"))?;
    Ok(items.iter().map(pull_file).collect())
}

/// Normaliza o estado do GitLab CI para o formato esperado pela interface (`status`, `conclusion`).
fn normalize_ci_status(raw: &str) -> (String, Option<String>) {
    match raw {
        "success" => ("completed".into(), Some("success".into())),
        "failed" => ("completed".into(), Some("failure".into())),
        "canceled" | "cancelled" => ("completed".into(), Some("cancelled".into())),
        "skipped" => ("completed".into(), Some("skipped".into())),
        "manual" => ("completed".into(), Some("neutral".into())),
        "running" => ("in_progress".into(), None),
        "created" | "waiting_for_resource" | "preparing" | "pending" | "scheduled" => ("queued".into(), None),
        other => (other.to_string(), None),
    }
}

fn pipeline_run(v: &Value) -> WorkflowRun {
    let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let id = v.get("id").and_then(Value::as_u64).unwrap_or_default();
    let raw_status = text("status");
    let (status, conclusion) = normalize_ci_status(&raw_status);
    let created_at = text("created_at");
    let updated_at = text("updated_at");
    let explicit_duration = v
        .get("duration")
        .and_then(|d| d.as_u64().or_else(|| d.as_f64().filter(|f| *f >= 0.0).map(|f| f.round() as u64)));
    let duration_secs = explicit_duration.or_else(|| {
        if status == "completed" {
            match (parse_iso_epoch_secs(&created_at), parse_iso_epoch_secs(&updated_at)) {
                (Some(start), Some(end)) if end >= start => Some((end - start) as u64),
                _ => None,
            }
        } else {
            None
        }
    });
    let name = {
        let n = text("name");
        if n.is_empty() { format!("Pipeline #{id}") } else { n }
    };
    WorkflowRun {
        id,
        name,
        status,
        conclusion,
        branch: text("ref"),
        event: text("source"),
        url: text("web_url"),
        created_at,
        updated_at,
        duration_secs,
    }
}

fn parse_pipelines(value: &Value) -> Vec<WorkflowRun> {
    value
        .as_array()
        .map(|items| items.iter().map(pipeline_run).collect())
        .unwrap_or_default()
}

fn pipeline_job(v: &Value) -> WorkflowJob {
    let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let raw_status = text("status");
    let (status, conclusion) = normalize_ci_status(&raw_status);
    let failed_steps = if raw_status == "failed" {
        v.get("failure_reason")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|r| vec![r.to_string()])
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    WorkflowJob {
        id: v.get("id").and_then(Value::as_u64).unwrap_or_default(),
        name: text("name"),
        status,
        conclusion,
        url: text("web_url"),
        failed_steps,
    }
}

fn parse_jobs(value: &Value) -> Vec<WorkflowJob> {
    value
        .as_array()
        .map(|items| items.iter().map(pipeline_job).collect())
        .unwrap_or_default()
}

pub(crate) fn issue(v: &Value) -> Issue {
    let text = |path: &str| v.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string();
    let author = {
        let u = text("/author/username");
        if u.is_empty() { text("/author/name") } else { u }
    };
    let mut assignees: Vec<String> = v
        .get("assignees")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|u| u.get("username").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if assignees.is_empty() {
        if let Some(single) = v.pointer("/assignee/username").and_then(Value::as_str) {
            if !single.is_empty() {
                assignees.push(single.to_string());
            }
        }
    }
    let labels = v
        .get("labels")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|l| l.as_str().or_else(|| l.get("name").and_then(Value::as_str)).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let state = match text("/state").as_str() {
        "opened" => "open".to_string(),
        other => other.to_string(),
    };
    Issue {
        number: v.get("iid").and_then(Value::as_u64).unwrap_or_default(),
        title: text("/title"),
        state,
        author,
        assignees,
        labels,
        url: text("/web_url"),
        body: text("/description"),
        updated_at: text("/updated_at"),
    }
}

fn parse_issues(value: &Value) -> Vec<Issue> {
    value
        .as_array()
        .map(|items| items.iter().map(issue).collect())
        .unwrap_or_default()
}

fn release_info(base_url: &str, owner: &str, repo: &str, fallback_tag: &str, v: &Value) -> ReleaseInfo {
    let text = |path: &str| v.pointer(path).and_then(Value::as_str).unwrap_or_default().to_string();
    let tag_name = {
        let t = text("/tag_name");
        if t.is_empty() { fallback_tag.to_string() } else { t }
    };
    let url = {
        let self_link = text("/_links/self");
        if self_link.is_empty() {
            format!(
                "{}/{owner}/{repo}/-/releases/{}",
                base_url.trim_end_matches('/'),
                percent_encode(&tag_name)
            )
        } else {
            self_link
        }
    };
    ReleaseInfo {
        tag_name,
        name: text("/name"),
        url,
        draft: false,
        prerelease: false,
    }
}

pub struct GitLab {
    agent: ureq::Agent,
    base_url: String,
    token: Option<String>,
    use_bearer: bool,
}

impl GitLab {
    pub fn new(base_url: String, token: Option<String>, use_bearer: bool) -> Self {
        let base_url = http::base("SHEEPDESK_GITLAB_API", base_url.trim_end_matches('/'))
            .trim_end_matches('/')
            .to_string();
        GitLab {
            agent: http::agent(),
            base_url,
            token,
            use_bearer,
        }
    }

    /// O mesmo cliente, com um prazo para cada chamada inteira.
    pub fn with_timeout(mut self, total: std::time::Duration) -> Self {
        self.agent = http::agent_with(Some(total));
        self
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    fn auth_key(&self) -> String {
        format!("{}:{}", self.base_url, hash_token(self.token.as_deref()))
    }

    pub fn rate_limit(&self) -> Option<RateLimit> {
        RATE_LIMITS.lock().unwrap().get(&self.auth_key()).cloned()
    }

    pub(crate) fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let url = format!("{}/api/v4{path}", self.base_url);
        let auth = self.auth_key();
        let cached = if method == "GET" {
            ETAG_CACHE.lock().unwrap().get(&(auth.clone(), url.clone())).cloned()
        } else {
            None
        };
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(&url)
            .header("Accept", "application/json");
        if let Some(token) = &self.token {
            if self.use_bearer && !token.starts_with("glpat-") {
                request = request.header("Authorization", format!("Bearer {token}"));
            } else {
                request = request.header("PRIVATE-TOKEN", token.as_str());
            }
        }
        if let Some((etag, _)) = &cached {
            request = request.header("If-None-Match", etag.as_str());
        }
        let failed = |e: &dyn std::fmt::Display| tr!("Não foi possível falar com o GitLab: {e}", "Could not reach GitLab: {e}");
        let mut response = match body {
            Some(body) => {
                let request = request
                    .header("Content-Type", "application/json")
                    .body(body.to_string())
                    .map_err(|e| failed(&e))?;
                self.agent.run(request)
            }
            None => self.agent.run(request.body(()).map_err(|e| failed(&e))?),
        }
        .map_err(|e| failed(&e))?;

        let status = response.status().as_u16();
        let header_u32 = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u32>().ok())
        };
        let header_i64 = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<i64>().ok())
        };
        let remaining = header_u32("ratelimit-remaining").or_else(|| header_u32("x-ratelimit-remaining"));
        let limit = header_u32("ratelimit-limit").or_else(|| header_u32("x-ratelimit-limit"));
        let reset = header_i64("ratelimit-reset").or_else(|| header_i64("x-ratelimit-reset"));
        if remaining.is_some() || limit.is_some() {
            RATE_LIMITS
                .lock()
                .unwrap()
                .insert(auth.clone(), RateLimit { remaining, limit, reset });
        }
        let etag = response.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string);
        let exhausted = remaining == Some(0);

        if status == 304 {
            if let Some((_, val)) = cached {
                return Ok(val);
            }
        }

        let text = response
            .body_mut()
            .with_config()
            .limit(40 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| failed(&e))?;

        if (200..300).contains(&status) {
            let val: Value = if text.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&text).map_err(|e| failed(&e))?
            };
            if method == "GET" {
                if let Some(etag) = etag {
                    let mut cache = ETAG_CACHE.lock().unwrap();
                    if cache.len() >= 200 {
                        cache.clear();
                    }
                    cache.insert((auth, url), (etag, val.clone()));
                }
            } else if let Some(prefix) = project_prefix(path) {
                let needle = format!("{}/api/v4{prefix}", self.base_url);
                ETAG_CACHE
                    .lock()
                    .unwrap()
                    .retain(|(k_auth, k_url), _| k_auth != &auth || !k_url.starts_with(&needle));
            }
            return Ok(val);
        }

        let detail = http::error_message(&text);
        Err(match status {
            401 => ts!("O GitLab recusou o token. Confira as credenciais ou o GitLab CLI (glab) em IA e integrações.", "GitLab refused the token. Check the credentials or the GitLab CLI (glab) in AI and integrations.").into(),
            403 | 429 if exhausted || status == 429 => {
                let wait = reset
                    .map(|r| {
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs() as i64);
                        let mins = ((r - now).max(60) + 59) / 60;
                        tr!(" (renova em ~{mins} min)", " (resets in ~{mins} min)")
                    })
                    .unwrap_or_default();
                match self.token {
                    Some(_) => tr!("Limite de consultas do GitLab atingido{wait}. Tente mais tarde.", "GitLab request limit reached{wait}. Try again later."),
                    None => tr!("Limite de consultas do GitLab sem login atingido{wait}. Conecte o GitLab em IA e integrações.", "GitLab request limit without a login reached{wait}. Connect GitLab in AI and integrations."),
                }
            }
            403 => tr!("Permissão negada no GitLab ({detail}). Confira se o token ou o GitLab CLI (glab) possui os escopos api e read_api.", "Permission denied on GitLab ({detail}). Check that the token or the GitLab CLI (glab) has the api and read_api scopes."),
            404 => ts!("Não encontrado no GitLab. Se o projeto é privado ou de grupo, confira as permissões (escopos api e read_api) do token ou do GitLab CLI (glab) em IA e integrações.", "Not found on GitLab. If the project is private or belongs to a group, check the permissions (api and read_api scopes) of the token or of the GitLab CLI (glab) in AI and integrations.").into(),
            _ => tr!("O GitLab respondeu {status}: {detail}", "GitLab responded {status}: {detail}"),
        })
    }

    fn call_text(&self, path: &str) -> Result<String, String> {
        let url = format!("{}/api/v4{path}", self.base_url);
        let mut request = ureq::http::Request::builder()
            .method("GET")
            .uri(&url)
            .header("Accept", "text/plain, */*");
        if let Some(token) = &self.token {
            if self.use_bearer && !token.starts_with("glpat-") {
                request = request.header("Authorization", format!("Bearer {token}"));
            } else {
                request = request.header("PRIVATE-TOKEN", token.as_str());
            }
        }
        let failed = |e: &dyn std::fmt::Display| tr!("Não foi possível falar com o GitLab: {e}", "Could not reach GitLab: {e}");
        let mut response = self.agent.run(request.body(()).map_err(|e| failed(&e))?).map_err(|e| failed(&e))?;
        let status = response.status().as_u16();
        let text = response
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| failed(&e))?;
        if (200..300).contains(&status) {
            return Ok(text);
        }
        let detail = http::error_message(&text);
        Err(match status {
            401 => ts!("O GitLab recusou o token. Confira as credenciais ou o GitLab CLI (glab) em IA e integrações.", "GitLab refused the token. Check the credentials or the GitLab CLI (glab) in AI and integrations.").into(),
            403 => tr!("Permissão negada no GitLab ({detail}). Confira se o token possui os escopos api e read_api.", "Permission denied on GitLab ({detail}). Check that the token has the api and read_api scopes."),
            404 | 410 => ts!("Log do job não encontrado ou expirado no GitLab.", "Job log not found or expired on GitLab.").into(),
            _ => tr!("O GitLab respondeu {status}: {detail}", "GitLab responded {status}: {detail}"),
        })
    }

    /// Usuário da conta conectada no GitLab.
    pub fn user(&self) -> Result<String, String> {
        let v = self.call("GET", "/user", None)?;
        let username = v
            .get("username")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| v.get("name").and_then(Value::as_str))
            .unwrap_or_default();
        Ok(username.to_string())
    }

    /// Cliente apontado para um servidor falso (testes).
    #[cfg(test)]
    pub fn with_base(base: &str, token: Option<String>) -> Self {
        GitLab { agent: http::agent(), base_url: base.trim_end_matches('/').to_string(), token, use_bearer: false }
    }

    /// Projetos dos quais o usuário é membro, mais ativos primeiro (até 500).
    pub fn repositories(&self) -> Result<Vec<Repository>, String> {
        let mut all = Vec::new();
        for page in 1..=5 {
            let list = self.call(
                "GET",
                &format!("/projects?membership=true&order_by=last_activity_at&sort=desc&per_page=100&page={page}"),
                None,
            )?;
            let items = list.as_array().ok_or(ts!("Resposta inesperada do GitLab", "Unexpected response from GitLab"))?;
            all.extend(items.iter().map(repository));
            if items.len() < 100 {
                break;
            }
        }
        Ok(all)
    }

    pub fn open_pulls(&self, owner: &str, repo: &str) -> Result<Vec<Pull>, String> {
        let proj = project_id(owner, repo)?;
        let list = self.call(
            "GET",
            &format!("/projects/{proj}/merge_requests?state=opened&order_by=updated_at&sort=desc&per_page=50"),
            None,
        )?;
        Ok(list.as_array().map(|a| a.iter().map(pull).collect()).unwrap_or_default())
    }

    /// MRs mesclados desde `since` (epoch), entre os 50 mais recentes.
    pub fn merged_pulls(&self, owner: &str, repo: &str, since: i64) -> Result<Vec<MergedPull>, String> {
        let proj = project_id(owner, repo)?;
        let list = self.call("GET", &format!("/projects/{proj}/merge_requests?state=merged&order_by=updated_at&sort=desc&per_page=50"), None)?;
        Ok(list
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| {
                let p = pull(v);
                Some(MergedPull { number: p.number, title: p.title, author: p.author, at: v["merged_at"].as_str().and_then(parse_iso_epoch_secs)? })
            })
            .filter(|m| m.at >= since)
            .collect())
    }

    /// Os pipelines do MR, o mais novo primeiro (os "de merge request" não aparecem pela branch).
    pub fn pull_pipelines(&self, owner: &str, repo: &str, number: u64) -> Result<Vec<WorkflowRun>, String> {
        let proj = project_id(owner, repo)?;
        self.call("GET", &format!("/projects/{proj}/merge_requests/{number}/pipelines?per_page=5"), None).map(|v| parse_pipelines(&v))
    }

    /// O estado de cada revisor do MR: (usuário, estado). O GitLab não tira da lista quem já revisou.
    pub fn reviewers(&self, owner: &str, repo: &str, number: u64) -> Result<Vec<(String, String)>, String> {
        let proj = project_id(owner, repo)?;
        let list = self.call("GET", &format!("/projects/{proj}/merge_requests/{number}/reviewers"), None)?;
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        Ok(list.as_array().into_iter().flatten().map(|r| (text(&r["user"]["username"]), text(&r["state"]))).collect())
    }

    pub fn pull(&self, owner: &str, repo: &str, number: u64) -> Result<Pull, String> {
        let proj = project_id(owner, repo)?;
        self.call("GET", &format!("/projects/{proj}/merge_requests/{number}"), None)
            .map(|v| pull(&v))
    }

    /// A branch padrão do projeto.
    pub fn default_branch(&self, owner: &str, repo: &str) -> Result<String, String> {
        let proj = project_id(owner, repo)?;
        let value = self.call("GET", &format!("/projects/{proj}"), None)?;
        value["default_branch"].as_str().filter(|b| !b.is_empty()).map(str::to_string).ok_or_else(|| ts!("O GitLab não informou a branch padrão", "GitLab did not report the default branch").into())
    }

    /// Arquivos alterados no Merge Request, paginando até 2000 entradas.
    pub fn files(&self, owner: &str, repo: &str, number: u64) -> Result<Vec<PullFile>, String> {
        let proj = project_id(owner, repo)?;
        let mut all = Vec::new();
        for page in 1..=20 {
            let value = self.call(
                "GET",
                &format!("/projects/{proj}/merge_requests/{number}/diffs?per_page=100&page={page}"),
                None,
            )?;
            let items = parse_pull_files(&value)?;
            let done = items.len() < 100;
            all.extend(items);
            if done {
                break;
            }
        }
        Ok(all)
    }

    pub fn comment(&self, owner: &str, repo: &str, number: u64, body: &str) -> Result<(), String> {
        self.post_comment(owner, repo, number, body).map(|_| ())
    }

    /// Posta uma nota geral no MR e devolve o endereço dela (só se for https).
    pub fn post_comment(&self, owner: &str, repo: &str, number: u64, body: &str) -> Result<Option<String>, String> {
        self.require_token()?;
        let proj = project_id(owner, repo)?;
        let value = self.call(
            "POST",
            &format!("/projects/{proj}/merge_requests/{number}/notes"),
            Some(&json!({ "body": body })),
        )?;
        let url = value["id"]
            .as_u64()
            .map(|note| format!("{}/{owner}/{repo}/-/merge_requests/{number}#note_{note}", self.base_url))
            .filter(|u| u.starts_with("https://"));
        Ok(url)
    }

    pub fn set_body(&self, owner: &str, repo: &str, number: u64, body: &str) -> Result<(), String> {
        self.require_token()?;
        let proj = project_id(owner, repo)?;
        self.call(
            "PUT",
            &format!("/projects/{proj}/merge_requests/{number}"),
            Some(&json!({ "description": body })),
        )
        .map(|_| ())
    }

    pub fn create_pull(
        &self,
        owner: &str,
        repo: &str,
        title: &str,
        body: &str,
        head: &str,
        base: &str,
        draft: bool,
    ) -> Result<Pull, String> {
        self.require_token()?;
        let proj = project_id(owner, repo)?;
        let mr_title = if draft && !title.trim_start().starts_with("Draft:") {
            format!("Draft: {title}")
        } else {
            title.to_string()
        };
        let v = self.call(
            "POST",
            &format!("/projects/{proj}/merge_requests"),
            Some(&json!({
                "source_branch": head,
                "target_branch": base,
                "title": mr_title,
                "description": body,
            })),
        )?;
        Ok(pull(&v))
    }

    /// Pipelines recentes do GitLab CI, opcionalmente filtrados por branch (`ref`).
    pub fn workflow_runs(&self, owner: &str, repo: &str, branch: Option<&str>) -> Result<Vec<WorkflowRun>, String> {
        let proj = project_id(owner, repo)?;
        let mut path = format!("/projects/{proj}/pipelines?per_page=15");
        if let Some(branch) = branch.map(str::trim).filter(|b| !b.is_empty()) {
            path.push_str("&ref=");
            path.push_str(&percent_encode(branch));
        }
        let value = self.call("GET", &path, None)?;
        Ok(parse_pipelines(&value))
    }

    /// Jobs de um pipeline do GitLab CI.
    pub fn run_jobs(&self, owner: &str, repo: &str, run_id: u64) -> Result<Vec<WorkflowJob>, String> {
        let proj = project_id(owner, repo)?;
        let value = self.call("GET", &format!("/projects/{proj}/pipelines/{run_id}/jobs?per_page=50"), None)?;
        Ok(parse_jobs(&value))
    }

    /// Log bruto (trace) de um job do GitLab CI.
    pub fn job_log(&self, owner: &str, repo: &str, job_id: u64) -> Result<String, String> {
        let proj = project_id(owner, repo)?;
        self.call_text(&format!("/projects/{proj}/jobs/{job_id}/trace"))
    }

    /// Re-executa jobs falhos/cancelados de um pipeline no GitLab CI.
    pub fn rerun_failed_jobs(&self, owner: &str, repo: &str, run_id: u64) -> Result<(), String> {
        self.require_token()?;
        let proj = project_id(owner, repo)?;
        self.call("POST", &format!("/projects/{proj}/pipelines/{run_id}/retry"), None)?;
        Ok(())
    }

    /// Issues abertas do projeto, opcionalmente filtradas por responsável.
    pub fn open_issues(&self, owner: &str, repo: &str, assignee: Option<&str>) -> Result<Vec<Issue>, String> {
        let proj = project_id(owner, repo)?;
        let mut path = format!("/projects/{proj}/issues?state=opened&order_by=updated_at&sort=desc&per_page=50");
        if let Some(assignee) = assignee.map(str::trim).filter(|a| !a.is_empty()) {
            path.push_str("&assignee_username=");
            path.push_str(&percent_encode(assignee));
        }
        let value = self.call("GET", &path, None)?;
        Ok(parse_issues(&value))
    }

    /// Cria uma release no projeto do GitLab pela API v4.
    pub fn create_release(
        &self,
        owner: &str,
        repo: &str,
        tag: &str,
        name: &str,
        body: &str,
        target: Option<&str>,
        _draft: bool,
        _prerelease: bool,
    ) -> Result<ReleaseInfo, String> {
        self.require_token()?;
        let tag = tag.trim();
        if tag.is_empty() {
            return Err(ts!("A tag da release não pode estar vazia.", "The release tag cannot be empty.").into());
        }
        let proj = project_id(owner, repo)?;
        let mut payload = json!({
            "tag_name": tag,
            "name": name,
            "description": body,
        });
        if let Some(r) = target.map(str::trim).filter(|r| !r.is_empty()) {
            payload["ref"] = Value::String(r.to_string());
        }
        let v = self.call("POST", &format!("/projects/{proj}/releases"), Some(&payload))?;
        Ok(release_info(&self.base_url, owner, repo, tag, &v))
    }

    pub(crate) fn require_token(&self) -> Result<(), String> {
        match self.token {
            Some(_) => Ok(()),
            None => Err(ts!("Para publicar no Merge Request, conecte o GitLab em IA e integrações.", "To publish to the Merge Request, connect GitLab in AI and integrations.").into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normaliza_url_gitlab_e_valida() {
        assert_eq!(
            normalize_base_url("").unwrap(),
            ("https://gitlab.com".to_string(), "gitlab.com".to_string())
        );
        assert_eq!(
            normalize_base_url("   ").unwrap(),
            ("https://gitlab.com".to_string(), "gitlab.com".to_string())
        );
        assert_eq!(
            normalize_base_url("gitlab.empresa.com").unwrap(),
            ("https://gitlab.empresa.com".to_string(), "gitlab.empresa.com".to_string())
        );
        assert_eq!(
            normalize_base_url("https://GitLab.Empresa.COM:8443/API/V4/").unwrap(),
            ("https://gitlab.empresa.com:8443".to_string(), "gitlab.empresa.com".to_string())
        );
        assert_eq!(
            normalize_base_url("http://gitlab.local/subpasta/api/v4/").unwrap(),
            ("http://gitlab.local/subpasta".to_string(), "gitlab.local".to_string())
        );
        assert_eq!(
            normalize_base_url("https://gitlab.com/áapi/v4").unwrap(),
            ("https://gitlab.com/áapi/v4".to_string(), "gitlab.com".to_string())
        );

        assert!(normalize_base_url("https://gitlab com").is_err());
        assert!(normalize_base_url("https://gitlab.com\x07").is_err());
        assert!(normalize_base_url("ftp://gitlab.com").is_err());
        assert!(normalize_base_url("https://").is_err());
        assert!(normalize_base_url("semponto").is_err());
        assert!(normalize_base_url("https://user:pass@gitlab.com").is_err());
    }

    #[test]
    fn reconhece_remoto_gitlab_com_e_self_hosted_com_subgrupos() {
        assert_eq!(
            parse_remote("https://gitlab.com/ana/meu.app.git", ""),
            Some(("gitlab.com".into(), "ana".into(), "meu.app".into()))
        );
        assert_eq!(
            parse_remote("git@gitlab.com:empresa/time/subgrupo/app.git", ""),
            Some(("gitlab.com".into(), "empresa/time/subgrupo".into(), "app".into()))
        );
        assert_eq!(
            parse_remote("ssh://git@gitlab.empresa.com:2222/empresa/time/app.git", ""),
            Some(("gitlab.empresa.com".into(), "empresa/time".into(), "app".into()))
        );
        assert_eq!(
            parse_remote("https://oauth2:segredo@code.empresa.com/platform/core/svc/", "CODE.EMPRESA.COM"),
            Some(("code.empresa.com".into(), "platform/core".into(), "svc".into()))
        );
        assert_eq!(
            parse_remote("http://gitlab.local/subpasta/empresa/app.git", "http://gitlab.local/subpasta"),
            Some(("gitlab.local".into(), "empresa".into(), "app".into()))
        );
        assert_eq!(
            origin_base("http://user:pass@gitlab.local:8080/empresa/app.git"),
            Some("http://gitlab.local:8080".into())
        );

        assert_eq!(parse_remote("https://github.com/ana/app.git", "gitlab.com"), None);
        assert_eq!(parse_remote("https://code.empresa.com/a/b.git", ""), None);
        assert_eq!(parse_remote("https://gitlab.com/somente-um", ""), None);
        assert_eq!(parse_remote("https://gitlab.com/org/../app.git", ""), None);
        assert_eq!(parse_remote("https://gitlab.com/-evil/app.git", ""), None);
        assert_eq!(parse_remote(r"C:\repos\x.git", ""), None);

        assert_eq!(percent_encode("empresa/time/app"), "empresa%2Ftime%2Fapp");
        assert_eq!(project_prefix("/projects/empresa%2Fapp/merge_requests/1"), Some("/projects/empresa%2Fapp".into()));
    }

    #[test]
    fn interpreta_merge_requests_diffs_pipelines_e_issues() {
        let mr_json = json!({
            "iid": 17,
            "title": "Draft: Ajusta fila de jobs",
            "author": { "username": "ana" },
            "source_branch": "feat/fila",
            "target_branch": "main",
            "diff_refs": { "head_sha": "abc123def" },
            "draft": true,
            "state": "opened",
            "updated_at": "2026-04-12T10:00:00Z",
            "web_url": "https://gitlab.com/empresa/app/-/merge_requests/17",
            "description": "Descrição do MR",
            "changes_count": "3"
        });
        let mr = pull(&mr_json);
        assert_eq!(mr.number, 17);
        assert_eq!(mr.author, "ana");
        assert_eq!(mr.head, "feat/fila");
        assert_eq!(mr.base, "main");
        assert_eq!(mr.head_sha, "abc123def");
        assert!(mr.draft);
        assert_eq!(mr.state, "open");
        assert_eq!(mr.changed_files, Some(3));

        let diffs_json = json!([
            {
                "old_path": "src/novo.rs",
                "new_path": "src/novo.rs",
                "new_file": true,
                "renamed_file": false,
                "deleted_file": false,
                "diff": "--- /dev/null\n+++ b/src/novo.rs\n@@ -0,0 +1,2 @@\n+fn a() {}\n+fn b() {}\n"
            },
            {
                "old_path": "src/antigo.rs",
                "new_path": "src/atual.rs",
                "new_file": false,
                "renamed_file": true,
                "deleted_file": false,
                "diff": "--- a/src/antigo.rs\n+++ b/src/atual.rs\n@@ -1,2 +1,2 @@\n-old();\n+new();\n"
            },
            {
                "old_path": "assets/logo.png",
                "new_path": "assets/logo.png",
                "new_file": false,
                "renamed_file": false,
                "deleted_file": true,
                "diff": ""
            }
        ]);
        let files = parse_pull_files(&diffs_json).unwrap();
        assert_eq!(files.len(), 3);
        assert_eq!(files[0].status, "added");
        assert_eq!(files[0].additions, 2);
        assert_eq!(files[0].deletions, 0);
        assert_eq!(files[1].status, "renamed");
        assert_eq!(files[1].previous_filename.as_deref(), Some("src/antigo.rs"));
        assert_eq!(files[1].additions, 1);
        assert_eq!(files[1].deletions, 1);
        assert_eq!(files[2].status, "removed");
        assert!(files[2].patch.is_none());

        let pipelines_json = json!([
            {
                "id": 901,
                "name": "CI principal",
                "status": "success",
                "ref": "main",
                "source": "push",
                "web_url": "https://gitlab.com/empresa/app/-/pipelines/901",
                "created_at": "2026-04-12T10:00:00Z",
                "updated_at": "2026-04-12T10:01:30Z"
            },
            {
                "id": 902,
                "status": "running",
                "ref": "feat/fila",
                "source": "merge_request_event",
                "web_url": "https://gitlab.com/empresa/app/-/pipelines/902",
                "created_at": "2026-04-12T10:02:00+00:00",
                "updated_at": "2026-04-12T10:02:10+00:00"
            }
        ]);
        let runs = parse_pipelines(&pipelines_json);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].status, "completed");
        assert_eq!(runs[0].conclusion.as_deref(), Some("success"));
        assert_eq!(runs[0].duration_secs, Some(90));
        assert_eq!(runs[1].name, "Pipeline #902");
        assert_eq!(runs[1].status, "in_progress");
        assert_eq!(runs[1].conclusion, None);

        let jobs_json = json!([
            {
                "id": 3001,
                "name": "cargo test",
                "status": "failed",
                "failure_reason": "script_failure",
                "web_url": "https://gitlab.com/empresa/app/-/jobs/3001"
            },
            {
                "id": 3002,
                "name": "clippy",
                "status": "pending",
                "web_url": "https://gitlab.com/empresa/app/-/jobs/3002"
            }
        ]);
        let jobs = parse_jobs(&jobs_json);
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].conclusion.as_deref(), Some("failure"));
        assert_eq!(jobs[0].failed_steps, vec!["script_failure"]);
        assert_eq!(jobs[1].status, "queued");
        assert_eq!(jobs[1].conclusion, None);

        let issues_json = json!([
            {
                "iid": 42,
                "title": "Erro no runner",
                "state": "opened",
                "author": { "username": "bruno" },
                "assignees": [{ "username": "carla" }],
                "labels": ["bug", { "name": "ci" }],
                "web_url": "https://gitlab.com/empresa/app/-/issues/42",
                "description": null,
                "updated_at": "2026-04-12T11:00:00Z"
            }
        ]);
        let issues = parse_issues(&issues_json);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].number, 42);
        assert_eq!(issues[0].state, "open");
        assert_eq!(issues[0].assignees, vec!["carla"]);
        assert_eq!(issues[0].labels, vec!["bug", "ci"]);
        assert_eq!(issues[0].body, "");

        let gl = GitLab::new("https://gitlab.com".into(), None, false);
        assert!(gl.open_issues("-evil", "app", None).is_err());
        assert!(gl.open_pulls("org/../x", "app").is_err());
        assert!(gl.pull("org", "-repo", 1).is_err());
    }

    #[test]
    fn interpreta_release_do_gitlab_e_valida_entradas() {
        let payload = json!({
            "tag_name": "v2.0.0",
            "name": "Release v2.0.0",
            "description": "Changelog completo",
            "_links": {
                "self": "https://gitlab.com/empresa/time/app/-/releases/v2.0.0"
            }
        });
        let rel = release_info("https://gitlab.com", "empresa/time", "app", "v2.0.0", &payload);
        assert_eq!(
            rel,
            ReleaseInfo {
                tag_name: "v2.0.0".into(),
                name: "Release v2.0.0".into(),
                url: "https://gitlab.com/empresa/time/app/-/releases/v2.0.0".into(),
                draft: false,
                prerelease: false,
            }
        );

        let sem_links = json!({
            "tag_name": "v2.1.0",
            "name": "v2.1.0"
        });
        let rel_fallback = release_info("https://gitlab.empresa.com/", "empresa", "app", "v2.1.0", &sem_links);
        assert_eq!(
            rel_fallback.url,
            "https://gitlab.empresa.com/empresa/app/-/releases/v2.1.0"
        );
        assert!(!rel_fallback.draft);
        assert!(!rel_fallback.prerelease);

        let sem_token = GitLab::new("https://gitlab.com".into(), None, false);
        assert!(sem_token.create_release("empresa", "app", "v1.0.0", "v1.0.0", "", None, false, false).is_err());

        let com_token = GitLab::new("https://gitlab.com".into(), Some("tok".into()), false);
        assert!(com_token.create_release("empresa", "app", "   ", "v1.0.0", "", None, false, false).is_err());
        assert!(com_token.create_release("org/../x", "app", "v1.0.0", "v1.0.0", "", None, false, false).is_err());
        assert!(com_token.create_release("org", "-app", "v1.0.0", "v1.0.0", "", None, false, false).is_err());
    }
}
