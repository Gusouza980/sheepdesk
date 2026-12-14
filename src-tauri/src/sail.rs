//! Laravel Sail: o script `sail` define `WWWUSER` e `WWWGROUP` antes de chamar o compose.
//! Como o SheepDesk chama o `docker compose` direto, ele precisa fazer o mesmo.

use crate::runner::{Location, Runner};
use std::path::Path;

const VARS: [(&str, &str); 2] = [("WWWUSER", "-u"), ("WWWGROUP", "-g")];
const COMPOSE_FILES: [&str; 4] = ["compose.yaml", "compose.yml", "docker-compose.yaml", "docker-compose.yml"];

/// Variáveis que o compose do projeto usa e o `.env` não define. O `.env` tem prioridade.
fn missing(host_dir: &str) -> Vec<(&'static str, &'static str)> {
    let read = |name: &str| std::fs::read_to_string(Path::new(host_dir).join(name)).unwrap_or_default();
    let Some(compose) = COMPOSE_FILES.iter().map(|f| read(f)).find(|text| !text.is_empty()) else {
        return Vec::new();
    };
    if !compose.contains("vendor/laravel/sail") && !compose.contains("sail-") {
        return Vec::new();
    }
    let env = read(".env");
    let defined = |var: &str| {
        env.lines().any(|line| {
            line.trim().strip_prefix(var).and_then(|rest| rest.trim_start().strip_prefix('=')).is_some_and(|v| !v.trim().is_empty())
        })
    };
    VARS.into_iter().filter(|(var, _)| compose.contains(var) && !defined(var)).collect()
}

/// Atribuições `NOME=valor` a passar para o compose, com o usuário e grupo do runner.
pub fn env(location: &Location) -> Vec<String> {
    // Docker nativo do Windows não tem usuário Unix para informar.
    if cfg!(windows) && location.runner == Runner::Native {
        return Vec::new();
    }
    missing(&location.host_dir)
        .into_iter()
        .filter_map(|(var, flag)| {
            let id = location.runner.run(None, "id", &[flag]).ok()?;
            let id: u32 = id.trim().parse().ok()?;
            // Como root o Sail não troca o usuário do container.
            (id != 0).then(|| format!("{var}={id}"))
        })
        .collect()
}

/// Serviço da aplicação em um projeto Sail, onde os comandos devem rodar como `sail`.
pub fn app_service(host_dir: &str, services: &[String]) -> Option<String> {
    let uses_sail = COMPOSE_FILES
        .iter()
        .any(|f| std::fs::read_to_string(Path::new(host_dir).join(f)).is_ok_and(|t| t.contains("vendor/laravel/sail") || t.contains("sail-")));
    if !uses_sail {
        return None;
    }
    let env = std::fs::read_to_string(Path::new(host_dir).join(".env")).unwrap_or_default();
    let name = env.lines().find_map(|l| l.trim().strip_prefix("APP_SERVICE=")).map_or("laravel.test", str::trim);
    services.iter().find(|s| *s == name).cloned()
}

/// Programa e argumentos para chamar o Docker com essas variáveis.
pub fn docker(env: &[String], args: &[&str]) -> (&'static str, Vec<String>) {
    let args = args.iter().map(|s| s.to_string());
    if env.is_empty() {
        ("docker", args.collect())
    } else {
        ("env", env.iter().cloned().chain(["docker".to_string()]).chain(args).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completa_as_variaveis_do_sail() {
        let dir = std::env::temp_dir().join(format!("sheepdesk-sail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.to_str().unwrap();
        let names = || missing(path).into_iter().map(|v| v.0).collect::<Vec<_>>();

        std::fs::write(dir.join("compose.yaml"), "args:\n  WWWGROUP: '${WWWGROUP}'\n  WWWUSER: '${WWWUSER}'\n").unwrap();
        assert!(names().is_empty(), "compose que não é do Sail fica como está");

        std::fs::write(dir.join("compose.yaml"), "context: './vendor/laravel/sail/runtimes/8.4'\nWWWGROUP: '${WWWGROUP}'\nWWWUSER: '${WWWUSER}'\n").unwrap();
        assert_eq!(names(), ["WWWUSER", "WWWGROUP"]);

        std::fs::write(dir.join(".env"), "WWWUSER=1337\nWWWGROUP=\n").unwrap();
        assert_eq!(names(), ["WWWGROUP"]);
        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!(docker(&[], &["compose", "up"]), ("docker", vec!["compose".into(), "up".into()]));
        assert_eq!(docker(&["A=1".into()], &["ps"]).1, ["A=1", "docker", "ps"]);
    }
}
