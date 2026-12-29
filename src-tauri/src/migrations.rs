//! Detecção de frameworks de migrations e leitura de status do projeto.

use crate::runner::Location;
use crate::{blocking, sail, App};
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;
use tauri::State;

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct MigrationItem {
    pub name: String,
    pub applied: bool,
}

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct MigrationFramework {
    pub framework: String,
    pub status_supported: bool,
    pub pending_count: usize,
    pub applied_count: usize,
    pub items: Vec<MigrationItem>,
    pub migrate_cmd: String,
    pub rollback_cmd: Option<String>,
    pub seed_cmd: Option<String>,
    pub service: Option<String>,
    pub error: Option<String>,
}

fn short_error(msg: &str) -> String {
    let lines: Vec<&str> = msg.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return ts!("Falha ao verificar status das migrations", "Failed to check the migrations status").into();
    }
    // O começo é o que importa: o Laravel imprime a exceção no topo e o stack trace depois.
    const MAX_LINES: usize = 200;
    let mut text = lines[..lines.len().min(MAX_LINES)].join("\n");
    if lines.len() > MAX_LINES {
        text.push_str(&tr!("\n... (+{} linhas)", "\n... (+{} lines)", lines.len() - MAX_LINES));
    }
    text
}

fn preferred_service(services: &[String], preferred: &[&str], exclude: Option<&str>) -> Option<String> {
    preferred
        .iter()
        .find_map(|p| services.iter().find(|s| *s == p && exclude != Some(s.as_str())).cloned())
}

/// Serviços que podem ser o do PHP, do mais provável para o menos.
pub(crate) fn php_candidates<'a>(running: &[&'a str]) -> Vec<&'a str> {
    const NAMES: [&str; 7] = ["php", "app", "laravel", "php-fpm", "api", "backend", "web"];
    let rank = |s: &str| NAMES.iter().position(|n| *n == s).or_else(|| s.contains("php").then_some(NAMES.len()));
    let mut found: Vec<&str> = running.iter().copied().filter(|s| rank(s).is_some()).collect();
    found.sort_by_key(|s| rank(s));
    found
}

/// Laravel com compose próprio (sem Sail): o container de pé que tem o PHP e o `artisan`.
/// Sem nenhum, o artisan roda direto na máquina.
fn compose_php_service(location: &Location, env: &[String]) -> Option<String> {
    // Sem compose, o artisan roda na máquina; nem chama o Docker.
    if !crate::docker::has_compose(&location.host_dir) {
        return None;
    }
    let (bin, args) = sail::docker(env, &["compose", "ps", "--services", "--status", "running"]);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = location.runner.run(Some(&location.exec_dir), bin, &refs).ok()?;
    let running: Vec<&str> = out.lines().map(str::trim).collect();
    php_candidates(&running)
        .into_iter()
        .find(|svc| {
            let probe = ["-r", "exit(is_file('artisan') ? 0 : 1);"];
            run_cmd(location, env, Some(svc), "php", &probe, false).is_ok()
        })
        .map(String::from)
}

fn run_cmd(
    location: &Location,
    env: &[String],
    service: Option<&str>,
    program: &str,
    args: &[&str],
    combined: bool,
) -> Result<String, String> {
    match service {
        Some(svc) => {
            let mut dc_args = vec!["compose", "exec", "-T", svc, program];
            dc_args.extend_from_slice(args);
            let (bin, full_args) = sail::docker(env, &dc_args);
            let refs: Vec<&str> = full_args.iter().map(String::as_str).collect();
            if combined {
                location.runner.run_combined(Some(&location.exec_dir), bin, &refs)
            } else {
                location.runner.run(Some(&location.exec_dir), bin, &refs)
            }
        }
        None => {
            if combined {
                location.runner.run_combined(Some(&location.exec_dir), program, args)
            } else {
                location.runner.run(Some(&location.exec_dir), program, args)
            }
        }
    }
}

fn strip_laravel_padding(raw: &str) -> String {
    raw.trim_end_matches(|c: char| c.is_whitespace() || c == '.').trim().to_string()
}

fn strip_laravel_batch(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(prefix) = trimmed.strip_suffix(']') {
        if let Some(open) = prefix.rfind('[') {
            let inside = prefix[open + 1..].trim();
            if !inside.is_empty() && inside.chars().all(|c| c.is_ascii_digit()) {
                return prefix[..open].trim();
            }
        }
    }
    trimmed
}

/// Interpreta a saída de `php artisan migrate:status --no-ansi` (formatos antigos e novos).
pub fn parse_laravel_status(output: &str) -> Vec<MigrationItem> {
    let mut items = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('+') || trimmed.starts_with("---") {
            continue;
        }

        // Formato tabela ASCII (Laravel <= 8): | Ran? | Migration | Batch |
        if trimmed.starts_with('|') {
            let cells: Vec<&str> = trimmed.split('|').collect();
            if cells.len() >= 4 {
                let status = cells[1].trim();
                let name = cells[2].trim();
                if name.is_empty() || name.eq_ignore_ascii_case("Migration") || status.eq_ignore_ascii_case("Ran?") {
                    continue;
                }
                let applied = matches!(
                    status.to_ascii_lowercase().as_str(),
                    "yes" | "y" | "ran" | "done" | "[y]"
                );
                let pending = matches!(
                    status.to_ascii_lowercase().as_str(),
                    "no" | "n" | "pending" | "[n]"
                );
                if applied || pending {
                    items.push(MigrationItem { name: name.to_string(), applied });
                }
            }
            continue;
        }

        // Prefixos [Y] / [N]
        if let Some(rest) = trimmed.strip_prefix("[Y]").or_else(|| trimmed.strip_prefix("[y]")) {
            let name = strip_laravel_padding(rest);
            if !name.is_empty() {
                items.push(MigrationItem { name, applied: true });
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("[N]").or_else(|| trimmed.strip_prefix("[n]")) {
            let name = strip_laravel_padding(rest);
            if !name.is_empty() {
                items.push(MigrationItem { name, applied: false });
            }
            continue;
        }

        // Formato moderno (Laravel 9+): `2024_01_01_create_users ...... [1] Ran` / `Pending` / `DONE` / `PENDING`
        let parsed = [
            ("Ran", true),
            ("DONE", true),
            ("[Y]", true),
            ("Pending", false),
            ("PENDING", false),
            ("[N]", false),
        ]
        .into_iter()
        .find_map(|(suffix, applied)| {
            let before = trimmed.strip_suffix(suffix)?;
            let prev = before.chars().last()?;
            if !prev.is_whitespace() && prev != '.' && prev != ']' {
                return None;
            }
            let without_batch = strip_laravel_batch(before);
            let name = strip_laravel_padding(without_batch);
            (!name.is_empty()).then_some(MigrationItem { name, applied })
        });

        if let Some(item) = parsed {
            items.push(item);
        }
    }
    items
}

/// Interpreta a saída de `npx prisma migrate status` (lista de pendentes).
pub fn parse_prisma_status(output: &str) -> Vec<MigrationItem> {
    let mut items = Vec::new();
    let mut in_pending = false;

    for line in output.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();

        if lower.contains("have not yet been applied") || lower.contains("not yet applied") {
            in_pending = true;
            continue;
        }

        if in_pending {
            if trimmed.is_empty() || lower.starts_with("to apply") || lower.starts_with("status") {
                in_pending = false;
                continue;
            }
            let name = trimmed.trim_start_matches(['-', '*', ' ']).trim();
            if !name.is_empty() {
                items.push(MigrationItem { name: name.to_string(), applied: false });
            }
        }
    }
    items
}

/// Interpreta a saída de `npx knex migrate:status`.
pub fn parse_knex_status(output: &str) -> Vec<MigrationItem> {
    let mut items = Vec::new();
    let mut current_applied: Option<bool> = None;

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("no completed migration") || lower.contains("no pending migration") {
            current_applied = None;
            continue;
        }
        if lower.contains("completed migration") {
            current_applied = Some(true);
            continue;
        }
        if lower.contains("pending migration") {
            current_applied = Some(false);
            continue;
        }
        if lower.starts_with("using environment:")
            || lower.starts_with("requiring external module")
            || lower.starts_with("working directory changed")
        {
            continue;
        }

        if let Some(applied) = current_applied {
            let name = trimmed.trim_start_matches(['-', '*', ' ']).trim();
            if !name.is_empty() {
                items.push(MigrationItem { name: name.to_string(), applied });
            }
        }
    }
    items
}

/// Interpreta a saída de `python3 manage.py showmigrations --plan`.
pub fn parse_django_status(output: &str) -> Vec<MigrationItem> {
    let mut items = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        let (applied, rest) = if let Some(r) = trimmed.strip_prefix("[X]").or_else(|| trimmed.strip_prefix("[x]")) {
            (true, r)
        } else if let Some(r) = trimmed.strip_prefix("[ ]") {
            (false, r)
        } else {
            continue;
        };
        let name = rest.split(" (").next().unwrap_or(rest).trim();
        if !name.is_empty() {
            items.push(MigrationItem { name: name.to_string(), applied });
        }
    }
    items
}

fn prisma_migration_dirs(root: &Path) -> Vec<String> {
    let mut dirs: Vec<String> = std::fs::read_dir(root.join("prisma/migrations"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .collect();
    dirs.sort();
    dirs
}

fn build_framework(
    framework: &str,
    status_supported: bool,
    items: Vec<MigrationItem>,
    migrate_cmd: &str,
    rollback_cmd: Option<&str>,
    seed_cmd: Option<&str>,
    service: Option<String>,
    error: Option<String>,
) -> MigrationFramework {
    let applied_count = items.iter().filter(|i| i.applied).count();
    let pending_count = items.iter().filter(|i| !i.applied).count();
    MigrationFramework {
        framework: framework.to_string(),
        status_supported,
        pending_count,
        applied_count,
        items,
        migrate_cmd: migrate_cmd.to_string(),
        rollback_cmd: rollback_cmd.map(String::from),
        seed_cmd: seed_cmd.map(String::from),
        service,
        error,
    }
}

fn detect_laravel(
    root: &Path,
    location: &Location,
    env: &[String],
    sail: Option<&str>,
) -> Option<MigrationFramework> {
    if !root.join("artisan").is_file() {
        return None;
    }
    let service = sail.map(String::from).or_else(|| compose_php_service(location, env));
    let (items, error) = match run_cmd(location, env, service.as_deref(), "php", &["artisan", "migrate:status", "--no-ansi"], false) {
        Ok(out) => (parse_laravel_status(&out), None),
        Err(e) => (Vec::new(), Some(short_error(&e))),
    };
    Some(build_framework(
        "Laravel",
        true,
        items,
        "php artisan migrate",
        Some("php artisan migrate:rollback"),
        Some("php artisan db:seed"),
        service,
        error,
    ))
}

fn detect_prisma(
    root: &Path,
    location: &Location,
    env: &[String],
    service: Option<String>,
) -> Option<MigrationFramework> {
    if !root.join("prisma/schema.prisma").is_file() {
        return None;
    }
    let (raw, ok) = match run_cmd(location, env, service.as_deref(), "npx", &["prisma", "migrate", "status"], true) {
        Ok(out) => (out, true),
        Err(out) => (out, false),
    };
    let lower = raw.to_ascii_lowercase();
    let recognized = ok
        || lower.contains("database schema is up to date")
        || lower.contains("have not yet been applied")
        || lower.contains("not yet applied")
        || lower.contains("no migration found");

    let (items, error) = if !recognized {
        (Vec::new(), Some(short_error(&raw)))
    } else {
        let pending = parse_prisma_status(&raw);
        let pending_names: HashSet<String> = pending.iter().map(|i| i.name.clone()).collect();
        let disk_dirs = prisma_migration_dirs(root);
        let mut items = Vec::with_capacity(disk_dirs.len() + pending.len());
        let mut seen = HashSet::new();
        for dir in disk_dirs {
            let applied = !pending_names.contains(&dir);
            seen.insert(dir.clone());
            items.push(MigrationItem { name: dir, applied });
        }
        for item in pending {
            if !seen.contains(&item.name) {
                items.push(item);
            }
        }
        (items, None)
    };

    Some(build_framework(
        "Prisma",
        true,
        items,
        "npx prisma migrate deploy",
        None,
        Some("npx prisma db seed"),
        service,
        error,
    ))
}

fn detect_drizzle(root: &Path, service: Option<String>) -> Option<MigrationFramework> {
    let found = ["drizzle.config.ts", "drizzle.config.js", "drizzle.config.mjs"]
        .iter()
        .any(|f| root.join(f).is_file());
    if !found {
        return None;
    }
    Some(build_framework(
        "Drizzle",
        false,
        Vec::new(),
        "npx drizzle-kit migrate",
        None,
        None,
        service,
        None,
    ))
}

fn detect_knex(
    root: &Path,
    location: &Location,
    env: &[String],
    service: Option<String>,
) -> Option<MigrationFramework> {
    let found = ["knexfile.js", "knexfile.ts", "knexfile.mjs"]
        .iter()
        .any(|f| root.join(f).is_file());
    if !found {
        return None;
    }
    let (items, error) = match run_cmd(location, env, service.as_deref(), "npx", &["knex", "migrate:status"], false) {
        Ok(out) => (parse_knex_status(&out), None),
        Err(e) => (Vec::new(), Some(short_error(&e))),
    };
    Some(build_framework(
        "Knex",
        true,
        items,
        "npx knex migrate:latest",
        Some("npx knex migrate:rollback"),
        Some("npx knex seed:run"),
        service,
        error,
    ))
}

fn detect_typeorm(root: &Path, service: Option<String>) -> Option<MigrationFramework> {
    let has_typeorm = std::fs::read_to_string(root.join("package.json"))
        .is_ok_and(|content| content.contains("\"typeorm\""));
    if !has_typeorm {
        return None;
    }
    Some(build_framework(
        "TypeORM",
        false,
        Vec::new(),
        "npx typeorm migration:run",
        Some("npx typeorm migration:revert"),
        None,
        service,
        None,
    ))
}

fn detect_django(
    root: &Path,
    location: &Location,
    env: &[String],
    service: Option<String>,
) -> Option<MigrationFramework> {
    if !root.join("manage.py").is_file() {
        return None;
    }
    let (items, error) = match run_cmd(
        location,
        env,
        service.as_deref(),
        "python3",
        &["manage.py", "showmigrations", "--plan"],
        false,
    ) {
        Ok(out) => (parse_django_status(&out), None),
        Err(e) => (Vec::new(), Some(short_error(&e))),
    };
    Some(build_framework(
        "Django",
        true,
        items,
        "python3 manage.py migrate",
        None,
        None,
        service,
        error,
    ))
}

#[tauri::command]
pub async fn db_migrations_status(app: State<'_, App>, id: i64) -> Result<Vec<MigrationFramework>, String> {
    blocking(app, move |a| {
        let project = a.project(id)?;
        let loaded = a.load(&project, false)?;
        let services: Vec<String> = loaded
            .config
            .as_ref()
            .map(|c| c.services.keys().cloned().collect())
            .unwrap_or_default();
        let env = sail::env(&loaded.location);
        let sail_service = sail::app_service(&loaded.location.host_dir, &services);
        let node_service = preferred_service(
            &services,
            &["node", "api", "backend", "server", "app"],
            sail_service.as_deref(),
        );
        let python_service = preferred_service(
            &services,
            &["python", "django", "api", "backend", "app", "web"],
            sail_service.as_deref(),
        );
        let root = Path::new(&loaded.location.host_dir);

        let mut detected = Vec::new();
        if let Some(fw) = detect_laravel(root, &loaded.location, &env, sail_service.as_deref()) {
            detected.push(fw);
        }
        if let Some(fw) = detect_prisma(root, &loaded.location, &env, node_service.clone()) {
            detected.push(fw);
        }
        if let Some(fw) = detect_drizzle(root, node_service.clone()) {
            detected.push(fw);
        }
        if let Some(fw) = detect_knex(root, &loaded.location, &env, node_service.clone()) {
            detected.push(fw);
        }
        if let Some(fw) = detect_typeorm(root, node_service) {
            detected.push(fw);
        }
        if let Some(fw) = detect_django(root, &loaded.location, &env, python_service) {
            detected.push(fw);
        }

        Ok(detected)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erro_mantem_a_mensagem_do_topo() {
        let trace: String = (1..=300).map(|i| format!("frame {i}\n")).collect();
        let shown = short_error(&format!("SQLSTATE[HY000] [2002]\n\n{trace}"));
        assert!(shown.starts_with("SQLSTATE[HY000] [2002]\nframe 1\n"));
        assert!(shown.ends_with("... (+101 linhas)"));
    }

    #[test]
    fn escolhe_candidatos_a_servico_php() {
        let running = ["db", "nginx", "php-worker", "app", "redis", "php", "phpmyadmin"];
        assert_eq!(php_candidates(&running), vec!["php", "app", "php-worker", "phpmyadmin"]);
        assert!(php_candidates(&["db", "redis", ""]).is_empty());
    }

    #[test]
    fn interpreta_laravel_status() {
        let modern = "\
  Migration name ...................................................... Batch / Status
  2014_10_12_000000_create_users_table ................................ [1] Ran
  2014_10_12_100000_create_password_reset_tokens_table ................ Pending
  2024_03_01_000000_add_role .......................................... DONE
  2024_03_02_000000_add_index ......................................... PENDING
";
        assert_eq!(
            parse_laravel_status(modern),
            vec![
                MigrationItem { name: "2014_10_12_000000_create_users_table".into(), applied: true },
                MigrationItem { name: "2014_10_12_100000_create_password_reset_tokens_table".into(), applied: false },
                MigrationItem { name: "2024_03_01_000000_add_role".into(), applied: true },
                MigrationItem { name: "2024_03_02_000000_add_index".into(), applied: false },
            ]
        );

        let legacy = "\
+------+--------------------------------------+-------+
| Ran? | Migration                            | Batch |
+------+--------------------------------------+-------+
| Yes  | 2020_01_01_000000_init               | 1     |
| No   | 2020_01_02_000000_extra              |       |
+------+--------------------------------------+-------+
[Y] 2021_01_01_000000_custom
[N] 2021_01_02_000000_pending
";
        assert_eq!(
            parse_laravel_status(legacy),
            vec![
                MigrationItem { name: "2020_01_01_000000_init".into(), applied: true },
                MigrationItem { name: "2020_01_02_000000_extra".into(), applied: false },
                MigrationItem { name: "2021_01_01_000000_custom".into(), applied: true },
                MigrationItem { name: "2021_01_02_000000_pending".into(), applied: false },
            ]
        );
    }

    #[test]
    fn interpreta_prisma_status() {
        let pending = "\
Environment variables loaded from .env
Prisma schema loaded from prisma/schema.prisma

3 migrations found in prisma/migrations

Following migration have not yet been applied:
20240201120000_add_posts
20240202120000_add_comments

To apply them, run:
npx prisma migrate deploy
";
        assert_eq!(
            parse_prisma_status(pending),
            vec![
                MigrationItem { name: "20240201120000_add_posts".into(), applied: false },
                MigrationItem { name: "20240202120000_add_comments".into(), applied: false },
            ]
        );

        let clean = "Database schema is up to date!\n";
        assert!(parse_prisma_status(clean).is_empty());
    }

    #[test]
    fn interpreta_django_status() {
        let out = "\
[X]  contenttypes.0001_initial
[X]  auth.0001_initial
[ ]  orders.0001_initial
[ ]  orders.0002_add_total (dep: orders.0001_initial)
";
        assert_eq!(
            parse_django_status(out),
            vec![
                MigrationItem { name: "contenttypes.0001_initial".into(), applied: true },
                MigrationItem { name: "auth.0001_initial".into(), applied: true },
                MigrationItem { name: "orders.0001_initial".into(), applied: false },
                MigrationItem { name: "orders.0002_add_total".into(), applied: false },
            ]
        );
    }

    #[test]
    fn interpreta_knex_status() {
        let out = "\
Using environment: development
Found 2 Completed Migration file/files.
20240101_create_users.js
20240102_create_posts.js
Found 1 Pending Migration file/files.
20240103_add_index.js
";
        assert_eq!(
            parse_knex_status(out),
            vec![
                MigrationItem { name: "20240101_create_users.js".into(), applied: true },
                MigrationItem { name: "20240102_create_posts.js".into(), applied: true },
                MigrationItem { name: "20240103_add_index.js".into(), applied: false },
            ]
        );

        let none = "\
Using environment: development
No Completed Migration files found.
No Pending Migration files found.
";
        assert!(parse_knex_status(none).is_empty());
    }
}
