//! Detecção automática de scripts do projeto (`package.json`, `composer.json`, `Makefile`, `artisan`).

use serde::Serialize;
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Serialize, PartialEq)]
pub struct ProjectScript {
    pub name: String,
    pub command: String,
    pub source: String,
    pub service: Option<String>,
}

fn node_runner(root: &Path) -> &'static str {
    if root.join("pnpm-lock.yaml").is_file() {
        "pnpm run"
    } else if root.join("yarn.lock").is_file() {
        "yarn"
    } else if root.join("bun.lock").is_file() || root.join("bun.lockb").is_file() {
        "bun run"
    } else {
        "npm run"
    }
}

fn read_json_scripts(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(json) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    let Some(obj) = json.get("scripts").and_then(Value::as_object) else { return Vec::new() };
    obj.keys().cloned().collect()
}

fn read_makefile_targets(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut out = Vec::new();
    for line in text.lines() {
        if line.starts_with([' ', '\t', '#', '.']) {
            continue;
        }
        let Some((target, rest)) = line.split_once(':') else { continue };
        if rest.starts_with('=') {
            continue;
        }
        let name = target.trim();
        let valid = !name.is_empty()
            && name.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
        if valid && !out.iter().any(|x| x == name) {
            out.push(name.to_string());
        }
    }
    out
}

pub fn detect(root: &Path, sail_service: Option<&str>) -> Vec<ProjectScript> {
    let mut out = Vec::new();

    let pkg_scripts = read_json_scripts(&root.join("package.json"));
    if !pkg_scripts.is_empty() {
        let runner = node_runner(root);
        for name in pkg_scripts {
            out.push(ProjectScript {
                command: format!("{runner} {name}"),
                name,
                source: "npm".into(),
                service: None,
            });
        }
    }

    let composer_scripts = read_json_scripts(&root.join("composer.json"));
    for name in composer_scripts {
        if name.starts_with("pre-") || name.starts_with("post-") {
            continue;
        }
        let command = if sail_service.is_some() {
            format!("gosu sail composer {name}")
        } else {
            format!("composer {name}")
        };
        out.push(ProjectScript {
            name,
            command,
            source: "composer".into(),
            service: sail_service.map(str::to_string),
        });
    }

    for target in read_makefile_targets(&root.join("Makefile")) {
        out.push(ProjectScript {
            command: format!("make {target}"),
            name: target,
            source: "makefile".into(),
            service: None,
        });
    }

    if root.join("artisan").is_file() {
        for (name, sub) in [
            ("migrate", "php artisan migrate"),
            ("test", "php artisan test"),
            ("tinker", "php artisan tinker"),
            ("optimize:clear", "php artisan optimize:clear"),
        ] {
            let command = if sail_service.is_some() {
                format!("gosu sail {sub}")
            } else {
                sub.to_string()
            };
            out.push(ProjectScript {
                name: name.into(),
                command,
                source: "artisan".into(),
                service: sail_service.map(str::to_string),
            });
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detecta_scripts_do_projeto() {
        let dir = std::env::temp_dir().join(format!("sheepdesk-scripts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pnpm-lock.yaml"), "").unwrap();
        std::fs::write(dir.join("package.json"), r#"{"scripts":{"dev":"vite","lint":"eslint ."}}"#).unwrap();
        std::fs::write(dir.join("composer.json"), r#"{"scripts":{"test":"phpunit","post-install-cmd":"noop"}}"#).unwrap();
        std::fs::write(dir.join("Makefile"), ".PHONY: up\nVAR := 1\nup:\n\tdocker compose up\n").unwrap();
        std::fs::write(dir.join("artisan"), "<?php").unwrap();

        let found = detect(&dir, Some("laravel.test"));
        assert!(found.iter().any(|s| s.source == "npm" && s.command == "pnpm run dev"));
        assert!(found.iter().any(|s| s.source == "composer" && s.command == "gosu sail composer test"));
        assert!(!found.iter().any(|s| s.name == "post-install-cmd"));
        assert!(found.iter().any(|s| s.source == "makefile" && s.command == "make up"));
        assert!(found.iter().any(|s| s.source == "artisan" && s.command == "gosu sail php artisan migrate"));

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
