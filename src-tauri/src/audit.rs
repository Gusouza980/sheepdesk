//! Auditoria de vulnerabilidades em dependências (`npm`, `pnpm` e `composer`).

use crate::runner::Runner;
use crate::{blocking, sail, App};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use std::process::Command;
use tauri::State;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AuditVuln {
    pub package: String,
    pub severity: String,
    pub title: String,
    pub url: Option<String>,
    pub fix_available: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AuditReport {
    pub ecosystem: String,
    pub total: usize,
    pub critical: usize,
    pub high: usize,
    pub moderate: usize,
    pub low: usize,
    pub fix_command: Option<String>,
    pub items: Vec<AuditVuln>,
    pub error: Option<String>,
}

fn decode_output(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes.iter().skip(1).step_by(2).filter(|b| **b == 0).count() > bytes.len() / 4 {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// O que um comando de auditoria devolveu.
pub(crate) struct Ran {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: Option<i32>,
}

pub(crate) type Exec<'a> = &'a dyn Fn(Command) -> Result<Ran, String>;

fn direct(mut command: Command) -> Result<Ran, String> {
    command.output().map(|o| Ran { stdout: o.stdout, stderr: o.stderr, code: o.status.code() }).map_err(|e| e.to_string())
}

/// Executa um comando de auditoria aceitando saída JSON mesmo quando o exit code é != 0.
fn run_capture(exec: Exec, runner: &Runner, exec_dir: &str, program: &str, args: &[&str]) -> Result<String, String> {
    let resolved = if cfg!(windows) && matches!(runner, Runner::Native) {
        match program {
            "npm" => "npm.cmd",
            "pnpm" => "pnpm.cmd",
            "composer" => "composer.bat",
            other => other,
        }
    } else {
        program
    };
    let out = exec(runner.build(Some(exec_dir), resolved, args))
        .map_err(|e| tr!("Não foi possível executar {resolved}: {e}", "Could not run {resolved}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let trimmed = stdout.trim();
    if !trimmed.is_empty() && serde_json::from_str::<Value>(trimmed).is_ok() {
        return Ok(stdout);
    }
    let stderr = decode_output(&out.stderr).trim().to_string();
    if !stderr.is_empty() {
        return Err(stderr);
    }
    let plain_out = decode_output(&out.stdout).trim().to_string();
    if !plain_out.is_empty() {
        return Err(plain_out);
    }
    Err(match out.code {
        Some(code) => tr!("{program} falhou (código {code})", "{program} failed (code {code})"),
        None => tr!("{program} terminou inesperadamente", "{program} ended unexpectedly"),
    })
}

fn normalize_severity(raw: Option<&str>) -> String {
    match raw.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "critical" => "critical".into(),
        "high" => "high".into(),
        "moderate" | "medium" => "moderate".into(),
        _ => "low".into(),
    }
}

fn severity_rank(severity: &str) -> u8 {
    match severity {
        "critical" => 0,
        "high" => 1,
        "moderate" => 2,
        _ => 3,
    }
}

fn sort_items(items: &mut [AuditVuln]) {
    items.sort_by(|a, b| {
        severity_rank(&a.severity)
            .cmp(&severity_rank(&b.severity))
            .then_with(|| a.package.cmp(&b.package))
            .then_with(|| a.title.cmp(&b.title))
    });
}

fn count_items(items: &[AuditVuln]) -> (usize, usize, usize, usize, usize) {
    let mut critical = 0;
    let mut high = 0;
    let mut moderate = 0;
    let mut low = 0;
    for item in items {
        match item.severity.as_str() {
            "critical" => critical += 1,
            "high" => high += 1,
            "moderate" => moderate += 1,
            _ => low += 1,
        }
    }
    (items.len(), critical, high, moderate, low)
}

fn metadata_counts(root: &Value, items: &[AuditVuln]) -> (usize, usize, usize, usize, usize) {
    let Some(vulns) = root.get("metadata").and_then(|m| m.get("vulnerabilities")).and_then(Value::as_object) else {
        return count_items(items);
    };
    let get = |k: &str| vulns.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
    let critical = get("critical");
    let high = get("high");
    let moderate = get("moderate") + get("medium");
    let low = get("low");
    let total = vulns
        .get("total")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(critical + high + moderate + low);
    (total, critical, high, moderate, low)
}

fn extract_json_error(root: &Value) -> Option<String> {
    let err = root.get("error")?;
    if let Some(s) = err.as_str() {
        let s = s.trim();
        if !s.is_empty() {
            return Some(s.to_string());
        }
    }
    if let Some(obj) = err.as_object() {
        let summary = obj.get("summary").and_then(Value::as_str).map(str::trim).unwrap_or("");
        let detail = obj.get("detail").and_then(Value::as_str).map(str::trim).unwrap_or("");
        let message = obj.get("message").and_then(Value::as_str).map(str::trim).unwrap_or("");
        let text = if !summary.is_empty() {
            summary
        } else if !message.is_empty() {
            message
        } else {
            detail
        };
        if !text.is_empty() {
            return Some(text.to_string());
        }
    }
    Some(ts!("Erro retornado pela ferramenta de auditoria", "Error returned by the audit tool").into())
}

fn empty_report(ecosystem: &str, fix_command: Option<String>, error: Option<String>) -> AuditReport {
    AuditReport {
        ecosystem: ecosystem.into(),
        total: 0,
        critical: 0,
        high: 0,
        moderate: 0,
        low: 0,
        fix_command,
        items: Vec::new(),
        error,
    }
}

fn parse_advisories_map(advisories: &serde_json::Map<String, Value>) -> Vec<AuditVuln> {
    let mut items = Vec::new();
    for (id_key, adv) in advisories {
        let Some(obj) = adv.as_object() else { continue };
        let package = obj
            .get("module_name")
            .or_else(|| obj.get("name"))
            .and_then(Value::as_str)
            .unwrap_or(id_key)
            .to_string();
        let severity = normalize_severity(obj.get("severity").and_then(Value::as_str));
        let title = obj
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or(ts!("Vulnerabilidade detectada", "Vulnerability detected"))
            .to_string();
        let url = obj.get("url").and_then(Value::as_str).map(str::to_string);
        let fix_available = obj
            .get("patched_versions")
            .and_then(Value::as_str)
            .is_some_and(|p| {
                let t = p.trim();
                !t.is_empty() && t != "<0.0.0" && !t.eq_ignore_ascii_case("none")
            })
            || obj.get("fixAvailable").and_then(Value::as_bool).unwrap_or(false);
        items.push(AuditVuln {
            package,
            severity,
            title,
            url,
            fix_available,
        });
    }
    sort_items(&mut items);
    items
}

/// Interpreta a saída JSON de `npm audit --json` (formato v2 e fallback v1).
pub fn parse_npm_audit(json: &str) -> Result<AuditReport, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| tr!("JSON inválido do npm audit: {e}", "Invalid JSON from npm audit: {e}"))?;
    let fix_command = Some("npm audit fix".to_string());

    if let Some(err_msg) = extract_json_error(&root) {
        return Ok(empty_report("npm", fix_command, Some(err_msg)));
    }

    let mut items = Vec::new();
    if let Some(vulns) = root.get("vulnerabilities").and_then(Value::as_object) {
        for (pkg_key, entry) in vulns {
            let Some(obj) = entry.as_object() else { continue };
            let package = obj.get("name").and_then(Value::as_str).unwrap_or(pkg_key).to_string();
            let pkg_severity = normalize_severity(obj.get("severity").and_then(Value::as_str));
            let fix_available = match obj.get("fixAvailable") {
                Some(Value::Bool(b)) => *b,
                Some(Value::Object(_)) => true,
                _ => false,
            };

            let mut added_advisory = false;
            let mut via_refs = Vec::new();
            if let Some(via) = obj.get("via").and_then(Value::as_array) {
                for v in via {
                    if let Some(v_obj) = v.as_object() {
                        added_advisory = true;
                        let title = v_obj
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or(ts!("Vulnerabilidade detectada", "Vulnerability detected"))
                            .to_string();
                        let url = v_obj.get("url").and_then(Value::as_str).map(str::to_string);
                        let severity = v_obj
                            .get("severity")
                            .and_then(Value::as_str)
                            .map(|s| normalize_severity(Some(s)))
                            .unwrap_or_else(|| pkg_severity.clone());
                        items.push(AuditVuln {
                            package: package.clone(),
                            severity,
                            title,
                            url,
                            fix_available,
                        });
                    } else if let Some(dep_name) = v.as_str() {
                        via_refs.push(dep_name);
                    }
                }
            }

            if !added_advisory {
                let title = if via_refs.is_empty() {
                    ts!("Vulnerabilidade detectada", "Vulnerability detected").to_string()
                } else {
                    tr!("Vulnerabilidade transitiva via {}", "Transitive vulnerability via {}", via_refs.join(", "))
                };
                items.push(AuditVuln {
                    package,
                    severity: pkg_severity,
                    title,
                    url: None,
                    fix_available,
                });
            }
        }
        sort_items(&mut items);
    } else if let Some(advisories) = root.get("advisories").and_then(Value::as_object) {
        items = parse_advisories_map(advisories);
    }

    let (total, critical, high, moderate, low) = metadata_counts(&root, &items);
    Ok(AuditReport {
        ecosystem: "npm".into(),
        total,
        critical,
        high,
        moderate,
        low,
        fix_command,
        items,
        error: None,
    })
}

/// Interpreta a saída JSON de `pnpm audit --json`.
pub fn parse_pnpm_audit(json: &str) -> Result<AuditReport, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| tr!("JSON inválido do pnpm audit: {e}", "Invalid JSON from pnpm audit: {e}"))?;
    let fix_command = Some("pnpm audit --fix".to_string());

    if let Some(err_msg) = extract_json_error(&root) {
        return Ok(empty_report("pnpm", fix_command, Some(err_msg)));
    }

    let items = root
        .get("advisories")
        .and_then(Value::as_object)
        .map(parse_advisories_map)
        .unwrap_or_default();

    let (total, critical, high, moderate, low) = metadata_counts(&root, &items);
    Ok(AuditReport {
        ecosystem: "pnpm".into(),
        total,
        critical,
        high,
        moderate,
        low,
        fix_command,
        items,
        error: None,
    })
}

/// Interpreta a saída JSON de `composer audit --format=json`.
pub fn parse_composer_audit(json: &str) -> Result<AuditReport, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| tr!("JSON inválido do composer audit: {e}", "Invalid JSON from composer audit: {e}"))?;

    if let Some(err_msg) = extract_json_error(&root) {
        return Ok(empty_report("composer", None, Some(err_msg)));
    }

    let mut items = Vec::new();
    if let Some(advisories) = root.get("advisories").and_then(Value::as_object) {
        for (pkg_key, list_val) in advisories {
            let Some(list) = list_val.as_array() else { continue };
            for adv in list {
                let Some(obj) = adv.as_object() else { continue };
                let package = obj
                    .get("packageName")
                    .and_then(Value::as_str)
                    .unwrap_or(pkg_key)
                    .to_string();
                let severity = normalize_severity(obj.get("severity").and_then(Value::as_str));
                let title = obj
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or(ts!("Vulnerabilidade detectada", "Vulnerability detected"))
                    .to_string();
                let url = obj
                    .get("link")
                    .or_else(|| obj.get("url"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let fix_available = obj.get("fixAvailable").and_then(Value::as_bool).unwrap_or(false);
                items.push(AuditVuln {
                    package,
                    severity,
                    title,
                    url,
                    fix_available,
                });
            }
        }
        sort_items(&mut items);
    }

    let (total, critical, high, moderate, low) = count_items(&items);
    Ok(AuditReport {
        ecosystem: "composer".into(),
        total,
        critical,
        high,
        moderate,
        low,
        fix_command: None,
        items,
        error: None,
    })
}

/// Roda as auditorias que valem para o projeto. Só as consultas: nada é instalado nem corrigido.
/// `exec` é quem executa cada comando (a rotina agendada põe prazo e cancelamento).
pub(crate) fn audit(loaded: &crate::Loaded, exec: Exec) -> Vec<AuditReport> {
    let host_dir = loaded.location.host_dir.clone();
    let host = Path::new(&host_dir);
    let mut reports = Vec::new();

    let js_spec = if host.join("package-lock.json").is_file() {
        Some(("npm", "npm", &["audit", "--json"][..], Some("npm audit fix".to_string())))
    } else if host.join("pnpm-lock.yaml").is_file() {
        Some(("pnpm", "pnpm", &["audit", "--json"][..], Some("pnpm audit --fix".to_string())))
    } else if host.join("package.json").is_file() {
        Some(("npm", "npm", &["audit", "--json"][..], Some("npm audit fix".to_string())))
    } else {
        None
    };

    if let Some((ecosystem, program, args, fix_command)) = js_spec {
        let parsed = run_capture(exec, &loaded.location.runner, &loaded.location.exec_dir, program, args)
            .and_then(|json| match ecosystem {
                "pnpm" => parse_pnpm_audit(&json),
                _ => parse_npm_audit(&json),
            });
        reports.push(match parsed {
            Ok(r) => r,
            Err(e) => empty_report(ecosystem, fix_command, Some(e)),
        });
    }

    if host.join("composer.json").is_file() {
        let services: Vec<String> = loaded
            .config
            .as_ref()
            .map(|c| c.services.keys().cloned().collect())
            .unwrap_or_default();
        let sail_service = sail::app_service(&host_dir, &services);
        let captured = match sail_service {
            Some(svc) => {
                let env = sail::env(&loaded.location);
                let dc_args = ["compose", "exec", "-T", svc.as_str(), "composer", "audit", "--format=json"];
                let (bin, full_args) = sail::docker(&env, &dc_args);
                let refs: Vec<&str> = full_args.iter().map(String::as_str).collect();
                run_capture(exec, &loaded.location.runner, &loaded.location.exec_dir, bin, &refs)
            }
            None => run_capture(
                exec,
                &loaded.location.runner,
                &loaded.location.exec_dir,
                "composer",
                &["audit", "--format=json"],
            ),
        };
        reports.push(match captured.and_then(|json| parse_composer_audit(&json)) {
            Ok(r) => r,
            Err(e) => empty_report("composer", None, Some(e)),
        });
    }
    reports
}

#[tauri::command]
pub async fn audit_dependencies(app: State<'_, App>, id: i64) -> Result<Vec<AuditReport>, String> {
    blocking(app, move |a| {
        let project = a.project(id)?;
        let loaded = a.load(&project, false)?;
        Ok(audit(&loaded, &direct))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpreta_npm_audit_v2() {
        let json = r#"{
            "auditReportVersion": 2,
            "vulnerabilities": {
                "lodash": {
                    "name": "lodash",
                    "severity": "critical",
                    "via": [
                        {
                            "title": "Prototype Pollution",
                            "url": "https://github.com/advisories/GHSA-jf85-cpcp-j695",
                            "severity": "critical"
                        }
                    ],
                    "fixAvailable": { "name": "lodash", "version": "4.17.21", "isSemVerMajor": false }
                },
                "express": {
                    "name": "express",
                    "severity": "moderate",
                    "via": ["qs"],
                    "fixAvailable": false
                }
            },
            "metadata": {
                "vulnerabilities": {
                    "info": 0,
                    "low": 0,
                    "moderate": 1,
                    "high": 0,
                    "critical": 1,
                    "total": 2
                }
            }
        }"#;

        let report = parse_npm_audit(json).unwrap();
        assert_eq!(report.ecosystem, "npm");
        assert_eq!(report.total, 2);
        assert_eq!(report.critical, 1);
        assert_eq!(report.moderate, 1);
        assert_eq!(report.fix_command.as_deref(), Some("npm audit fix"));
        assert_eq!(report.error, None);
        assert_eq!(
            report.items,
            vec![
                AuditVuln {
                    package: "lodash".into(),
                    severity: "critical".into(),
                    title: "Prototype Pollution".into(),
                    url: Some("https://github.com/advisories/GHSA-jf85-cpcp-j695".into()),
                    fix_available: true,
                },
                AuditVuln {
                    package: "express".into(),
                    severity: "moderate".into(),
                    title: "Vulnerabilidade transitiva via qs".into(),
                    url: None,
                    fix_available: false,
                },
            ]
        );

        let err_json = r#"{"error": {"code": "ENOLOCK", "summary": "Sem package-lock.json"}}"#;
        let err_report = parse_npm_audit(err_json).unwrap();
        assert_eq!(err_report.error.as_deref(), Some("Sem package-lock.json"));
    }

    #[test]
    fn interpreta_pnpm_audit() {
        let json = r#"{
            "advisories": {
                "1096469": {
                    "id": 1096469,
                    "module_name": "semver",
                    "severity": "high",
                    "title": "Regular Expression Denial of Service",
                    "url": "https://github.com/advisories/GHSA-c2qf-rxjj-qqgw",
                    "patched_versions": ">=7.5.2"
                },
                "1099999": {
                    "id": 1099999,
                    "module_name": "oldpkg",
                    "severity": "low",
                    "title": "Minor issue",
                    "patched_versions": "<0.0.0"
                }
            },
            "metadata": {
                "vulnerabilities": {
                    "info": 0,
                    "low": 1,
                    "moderate": 0,
                    "high": 1,
                    "critical": 0
                }
            }
        }"#;

        let report = parse_pnpm_audit(json).unwrap();
        assert_eq!(report.ecosystem, "pnpm");
        assert_eq!(report.total, 2);
        assert_eq!(report.high, 1);
        assert_eq!(report.low, 1);
        assert_eq!(report.items[0].package, "semver");
        assert!(report.items[0].fix_available);
        assert_eq!(report.items[1].package, "oldpkg");
        assert!(!report.items[1].fix_available);
    }

    #[test]
    fn interpreta_composer_audit() {
        let json = r#"{
            "advisories": {
                "symfony/http-kernel": [
                    {
                        "advisoryId": "PKSA-1234",
                        "packageName": "symfony/http-kernel",
                        "title": "Header injection",
                        "link": "https://symfony.com/cve-2024-1234",
                        "severity": "high"
                    },
                    {
                        "advisoryId": "PKSA-5678",
                        "packageName": "symfony/http-kernel",
                        "title": "Cache poisoning",
                        "link": "https://symfony.com/cve-2024-5678",
                        "severity": "medium"
                    }
                ]
            }
        }"#;

        let report = parse_composer_audit(json).unwrap();
        assert_eq!(report.ecosystem, "composer");
        assert_eq!(report.total, 2);
        assert_eq!(report.high, 1);
        assert_eq!(report.moderate, 1);
        assert_eq!(report.fix_command, None);
        assert_eq!(
            report.items[0],
            AuditVuln {
                package: "symfony/http-kernel".into(),
                severity: "high".into(),
                title: "Header injection".into(),
                url: Some("https://symfony.com/cve-2024-1234".into()),
                fix_available: false,
            }
        );
        assert_eq!(report.items[1].severity, "moderate");

        let clean = parse_composer_audit(r#"{"advisories": []}"#).unwrap();
        assert_eq!(clean.total, 0);
        assert!(clean.items.is_empty());
        assert_eq!(clean.error, None);
    }
}
