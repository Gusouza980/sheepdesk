//! Inspeção de instâncias Redis / Valkey configuradas no compose do projeto.
//!
//! Todos os comandos rodam dentro do container via `docker compose exec -T`,
//! aproveitando a autenticação das variáveis de ambiente do próprio container.

use crate::docker;
use crate::runner::Location;
use crate::{blocking, sail, App};
use serde::Serialize;
use std::collections::HashSet;
use tauri::State;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RedisService {
    pub service: String,
    pub image: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RedisKey {
    pub key: String,
    pub kind: String,
    pub ttl: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RedisValue {
    pub key: String,
    pub kind: String,
    pub ttl: i64,
    pub value: String,
    pub length: usize,
}

/// Reconhece imagens Redis ou Valkey ignorando registro, organização, tag e digest.
pub fn is_redis_image(image: &str) -> bool {
    let Some(name) = image
        .split('@')
        .next()
        .and_then(|s| s.rsplit('/').next())
        .and_then(|s| s.split(':').next())
    else {
        return false;
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "redis" | "valkey" | "redis-stack" | "redis-stack-server"
    )
}

/// Lista os serviços do compose cuja imagem é Redis ou Valkey.
pub fn detect_services(config: &docker::Config) -> Vec<RedisService> {
    config
        .services
        .iter()
        .filter(|(_, s)| is_redis_image(&s.image))
        .map(|(service, s)| RedisService {
            service: service.clone(),
            image: s.image.clone(),
        })
        .collect()
}

fn valid_service(service: &str) -> Result<(), String> {
    if service.is_empty()
        || service.starts_with('-')
        || service.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(ts!("Serviço Redis inválido", "Invalid Redis service").into());
    }
    Ok(())
}

fn valid_db_index(db_index: u8) -> Result<u8, String> {
    if db_index > 15 {
        return Err(ts!("Índice de banco Redis inválido (esperado 0 a 15)", "Invalid Redis database index (expected 0 to 15)").into());
    }
    Ok(db_index)
}

fn valid_key(key: &str) -> Result<(), String> {
    if key.is_empty() || key.contains('\0') {
        return Err(ts!("Chave Redis inválida", "Invalid Redis key").into());
    }
    Ok(())
}

fn valid_pattern(pattern: &str) -> Result<String, String> {
    if pattern.contains('\0') {
        return Err(ts!("Padrão de busca inválido", "Invalid search pattern").into());
    }
    let trimmed = pattern.trim();
    Ok(if trimmed.is_empty() { "*".to_string() } else { trimmed.to_string() })
}

struct RedisTarget {
    location: Location,
    env: Vec<String>,
    service: String,
}

impl App {
    fn redis_target(&self, id: i64, service: &str) -> Result<RedisTarget, String> {
        valid_service(service)?;
        let loaded = self.load(&self.project(id)?, false)?;
        let config = loaded.config?;
        let svc = config
            .services
            .get(service)
            .ok_or_else(|| ts!("Serviço Redis não encontrado no compose", "Redis service not found in the compose").to_string())?;
        if !is_redis_image(&svc.image) {
            return Err(ts!("Este serviço não é Redis ou Valkey", "This service is not Redis or Valkey").into());
        }
        let env = sail::env(&loaded.location);
        Ok(RedisTarget {
            location: loaded.location,
            env,
            service: service.to_string(),
        })
    }
}

/// Executa um script `sh -c` dentro do container passando parâmetros somente por variáveis `-e`.
pub(crate) fn run_in_service(
    location: &Location,
    env: &[String],
    service: &str,
    vars: &[(&str, &str)],
    script: &str,
) -> Result<String, String> {
    valid_service(service)?;
    let env_pairs: Vec<String> = vars.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let mut args = vec!["compose", "exec", "-T"];
    for pair in &env_pairs {
        args.push("-e");
        args.push(pair.as_str());
    }
    args.push(service);
    args.push("sh");
    args.push("-c");
    args.push(script);

    let (program, full_args) = sail::docker(env, &args);
    let refs: Vec<&str> = full_args.iter().map(String::as_str).collect();
    location.runner.run(Some(&location.exec_dir), program, &refs)
}

/// Os avisos do script no idioma atual.
fn localized(script: &str) -> String {
    script
        .replace("$SD_NO_CLI", ts!("valkey-cli ou redis-cli não encontrado no container", "valkey-cli or redis-cli not found in the container"))
        .replace("$SD_NO_KEY", ts!("Chave não encontrada", "Key not found"))
}

const CLI_PREAMBLE: &str = r#"CLI="$(command -v valkey-cli || command -v redis-cli)"
[ -n "$CLI" ] || { echo "$SD_NO_CLI" >&2; exit 1; }
AUTH="${REDISCLI_AUTH:-${VALKEYCLI_AUTH:-$REDIS_PASSWORD}}"
[ -n "$AUTH" ] && export REDISCLI_AUTH="$AUTH"
"#;

const SCAN_SCRIPT: &str = r#"CLI="$(command -v valkey-cli || command -v redis-cli)"
[ -n "$CLI" ] || { echo "$SD_NO_CLI" >&2; exit 1; }
AUTH="${REDISCLI_AUTH:-${VALKEYCLI_AUTH:-$REDIS_PASSWORD}}"
[ -n "$AUTH" ] && export REDISCLI_AUTH="$AUTH"
set -f
cursor="0"
count=0
iters=0
seen=""
NL='
'
while :; do
  out="$("$CLI" -n "$SD_DB" --raw SCAN "$cursor" MATCH "$SD_PAT" COUNT 200)" || exit 1
  next_cursor=""
  first=1
  OLD_IFS="$IFS"
  IFS="$NL"
  for line in $out; do
    if [ "$first" -eq 1 ]; then
      next_cursor="$line"
      first=0
      continue
    fi
    [ -n "$line" ] || continue
    case "$seen" in
      *"$NL$line$NL"*) continue ;;
    esac
    seen="$seen$NL$line$NL"
    ktype="$("$CLI" -n "$SD_DB" --raw TYPE "$line")" || ktype="unknown"
    kttl="$("$CLI" -n "$SD_DB" --raw TTL "$line")" || kttl="-1"
    printf '%s\t%s\t%s\n' "$line" "$ktype" "$kttl"
    count=$((count + 1))
    if [ "$count" -ge "$SD_LIMIT" ]; then
      IFS="$OLD_IFS"
      break 2
    fi
  done
  IFS="$OLD_IFS"
  cursor="$next_cursor"
  iters=$((iters + 1))
  if [ -z "$cursor" ] || [ "$cursor" = "0" ] || [ "$iters" -ge 100 ]; then
    break
  fi
done"#;

const GET_SCRIPT: &str = r#"CLI="$(command -v valkey-cli || command -v redis-cli)"
[ -n "$CLI" ] || { echo "$SD_NO_CLI" >&2; exit 1; }
AUTH="${REDISCLI_AUTH:-${VALKEYCLI_AUTH:-$REDIS_PASSWORD}}"
[ -n "$AUTH" ] && export REDISCLI_AUTH="$AUTH"
ktype="$("$CLI" -n "$SD_DB" --raw TYPE "$SD_KEY")" || exit 1
if [ -z "$ktype" ] || [ "$ktype" = "none" ]; then
  echo "$SD_NO_KEY" >&2
  exit 1
fi
kttl="$("$CLI" -n "$SD_DB" --raw TTL "$SD_KEY")" || kttl="-1"
case "$ktype" in
  string)
    klen="$("$CLI" -n "$SD_DB" --raw STRLEN "$SD_KEY")" || klen="0"
    printf '%s\t%s\t%s\n' "$ktype" "$kttl" "$klen"
    exec "$CLI" -n "$SD_DB" --raw GET "$SD_KEY"
    ;;
  hash)
    klen="$("$CLI" -n "$SD_DB" --raw HLEN "$SD_KEY")" || klen="0"
    printf '%s\t%s\t%s\n' "$ktype" "$kttl" "$klen"
    exec "$CLI" -n "$SD_DB" --raw HGETALL "$SD_KEY"
    ;;
  list)
    klen="$("$CLI" -n "$SD_DB" --raw LLEN "$SD_KEY")" || klen="0"
    printf '%s\t%s\t%s\n' "$ktype" "$kttl" "$klen"
    exec "$CLI" -n "$SD_DB" --raw LRANGE "$SD_KEY" 0 199
    ;;
  set)
    klen="$("$CLI" -n "$SD_DB" --raw SCARD "$SD_KEY")" || klen="0"
    printf '%s\t%s\t%s\n' "$ktype" "$kttl" "$klen"
    exec "$CLI" -n "$SD_DB" --raw SMEMBERS "$SD_KEY"
    ;;
  zset)
    klen="$("$CLI" -n "$SD_DB" --raw ZCARD "$SD_KEY")" || klen="0"
    printf '%s\t%s\t%s\n' "$ktype" "$kttl" "$klen"
    exec "$CLI" -n "$SD_DB" --raw ZRANGE "$SD_KEY" 0 199 WITHSCORES
    ;;
  *)
    printf '%s\t%s\t0\n' "$ktype" "$kttl"
    exec "$CLI" -n "$SD_DB" DUMP "$SD_KEY"
    ;;
esac"#;

/// Interpreta as linhas `chave\ttipo\tttl` retornadas pelo script de `SCAN`.
pub fn parse_scan_lines(output: &str) -> Vec<RedisKey> {
    let mut keys = Vec::new();
    let mut seen = HashSet::new();
    for raw in output.lines() {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        // Usa `rsplitn` para tolerar eventuais `\t` dentro do nome da chave.
        let mut parts = line.rsplitn(3, '\t');
        let Some(ttl_raw) = parts.next() else { continue };
        let Some(kind_raw) = parts.next() else { continue };
        let Some(key_raw) = parts.next() else { continue };
        let kind = kind_raw.trim().to_string();
        if key_raw.is_empty() || kind.is_empty() || kind == "none" {
            continue;
        }
        if !seen.insert(key_raw.to_string()) {
            continue;
        }
        let ttl = ttl_raw.trim().parse::<i64>().unwrap_or(-1);
        keys.push(RedisKey {
            key: key_raw.to_string(),
            kind,
            ttl,
        });
    }
    keys.sort_by(|a, b| a.key.cmp(&b.key));
    keys
}

/// Interpreta a saída do script de leitura (`tipo\tttl\tlen\n<conteúdo>`).
pub fn parse_get_output(key: &str, raw: &str) -> Result<RedisValue, String> {
    let (header, body) = raw.split_once('\n').unwrap_or((raw, ""));
    let header = header.trim_end_matches('\r');
    let mut cols = header.split('\t');
    let kind = cols.next().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("unknown").to_string();
    let ttl = cols.next().and_then(|s| s.trim().parse::<i64>().ok()).unwrap_or(-1);
    let header_len = cols.next().and_then(|s| s.trim().parse::<usize>().ok());

    let stripped_body = body
        .strip_suffix("\r\n")
        .or_else(|| body.strip_suffix('\n'))
        .unwrap_or(body);

    let (value, fallback_len) = match kind.as_str() {
        "string" => {
            let trimmed = stripped_body.trim_start();
            let formatted = if trimmed.starts_with('{') || trimmed.starts_with('[') {
                serde_json::from_str::<serde_json::Value>(stripped_body)
                    .and_then(|v| serde_json::to_string_pretty(&v))
                    .unwrap_or_else(|_| stripped_body.to_string())
            } else {
                stripped_body.to_string()
            };
            (formatted, stripped_body.chars().count())
        }
        "hash" => {
            let lines: Vec<&str> = if stripped_body.is_empty() {
                Vec::new()
            } else {
                stripped_body.lines().map(|l| l.trim_end_matches('\r')).collect()
            };
            let mut map = serde_json::Map::new();
            for pair in lines.chunks(2) {
                if let [field, val] = pair {
                    map.insert((*field).to_string(), serde_json::Value::String((*val).to_string()));
                } else if let [field] = pair {
                    map.insert((*field).to_string(), serde_json::Value::String(String::new()));
                }
            }
            let len = map.len();
            let formatted = serde_json::to_string_pretty(&map).unwrap_or_else(|_| stripped_body.to_string());
            (formatted, len)
        }
        "list" | "set" => {
            let items: Vec<&str> = if stripped_body.is_empty() {
                Vec::new()
            } else {
                stripped_body.lines().map(|l| l.trim_end_matches('\r')).collect()
            };
            let len = items.len();
            let formatted = serde_json::to_string_pretty(&items).unwrap_or_else(|_| stripped_body.to_string());
            (formatted, len)
        }
        "zset" => {
            let lines: Vec<&str> = if stripped_body.is_empty() {
                Vec::new()
            } else {
                stripped_body.lines().map(|l| l.trim_end_matches('\r')).collect()
            };
            let mut items = Vec::new();
            for pair in lines.chunks(2) {
                if let [member, score] = pair {
                    let score_val = score
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .and_then(serde_json::Number::from_f64)
                        .map(serde_json::Value::Number)
                        .unwrap_or_else(|| serde_json::Value::String((*score).to_string()));
                    items.push(serde_json::json!({
                        "member": member,
                        "score": score_val,
                    }));
                }
            }
            let len = items.len();
            let formatted = serde_json::to_string_pretty(&items).unwrap_or_else(|_| stripped_body.to_string());
            (formatted, len)
        }
        _ => {
            let dump = stripped_body.trim();
            let formatted = if dump.is_empty() {
                tr!("[tipo {kind}] (sem visualização direta)", "[type {kind}] (no direct preview)")
            } else {
                tr!("[tipo {kind}] DUMP: {dump}", "[type {kind}] DUMP: {dump}")
            };
            (formatted, 0)
        }
    };

    Ok(RedisValue {
        key: key.to_string(),
        kind,
        ttl,
        value,
        length: header_len.unwrap_or(fallback_len),
    })
}

/// Lista os serviços Redis / Valkey presentes no compose do projeto.
#[tauri::command]
pub async fn redis_services(app: State<'_, App>, id: i64) -> Result<Vec<RedisService>, String> {
    blocking(app, move |a| {
        let config = a.load(&a.project(id)?, false)?.config?;
        Ok(detect_services(&config))
    })
    .await
}

/// Lista chaves via `SCAN` com filtro e limite seguro (1..=200).
#[tauri::command]
pub async fn redis_scan(
    app: State<'_, App>,
    id: i64,
    service: String,
    db_index: u8,
    pattern: String,
    limit: u32,
) -> Result<Vec<RedisKey>, String> {
    blocking(app, move |a| {
        let db = valid_db_index(db_index)?.to_string();
        let pat = valid_pattern(&pattern)?;
        let limit_str = limit.clamp(1, 200).to_string();
        let target = a.redis_target(id, &service)?;
        let out = run_in_service(
            &target.location,
            &target.env,
            &target.service,
            &[
                ("SD_DB", &db),
                ("SD_PAT", &pat),
                ("SD_LIMIT", &limit_str),
            ],
            &localized(SCAN_SCRIPT),
        )?;
        Ok(parse_scan_lines(&out))
    })
    .await
}

/// Lê tipo, TTL e valor formatado de uma chave Redis / Valkey.
#[tauri::command]
pub async fn redis_get(
    app: State<'_, App>,
    id: i64,
    service: String,
    db_index: u8,
    key: String,
) -> Result<RedisValue, String> {
    blocking(app, move |a| {
        valid_key(&key)?;
        let db = valid_db_index(db_index)?.to_string();
        let target = a.redis_target(id, &service)?;
        let out = run_in_service(
            &target.location,
            &target.env,
            &target.service,
            &[("SD_DB", &db), ("SD_KEY", &key)],
            &localized(GET_SCRIPT),
        )?;
        parse_get_output(&key, &out)
    })
    .await
}

/// Remove uma chave específica do banco selecionado.
#[tauri::command]
pub async fn redis_delete(
    app: State<'_, App>,
    id: i64,
    service: String,
    db_index: u8,
    key: String,
) -> Result<(), String> {
    blocking(app, move |a| {
        valid_key(&key)?;
        let db = valid_db_index(db_index)?.to_string();
        let target = a.redis_target(id, &service)?;
        let script = localized(CLI_PREAMBLE) + &format!("exec \"$CLI\" -n \"$SD_DB\" --raw DEL \"$SD_KEY\" >/dev/null");
        run_in_service(
            &target.location,
            &target.env,
            &target.service,
            &[("SD_DB", &db), ("SD_KEY", &key)],
            &script,
        )
        .map(|_| ())
    })
    .await
}

/// Limpa todas as chaves do índice de banco (`FLUSHDB`) selecionado.
#[tauri::command]
pub async fn redis_flushdb(
    app: State<'_, App>,
    id: i64,
    service: String,
    db_index: u8,
) -> Result<(), String> {
    blocking(app, move |a| {
        let db = valid_db_index(db_index)?.to_string();
        let target = a.redis_target(id, &service)?;
        let script = localized(CLI_PREAMBLE) + &format!("exec \"$CLI\" -n \"$SD_DB\" --raw FLUSHDB >/dev/null");
        run_in_service(
            &target.location,
            &target.env,
            &target.service,
            &[("SD_DB", &db)],
            &script,
        )
        .map(|_| ())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconhece_imagens_redis_e_valkey() {
        assert!(is_redis_image("redis:7-alpine"));
        assert!(is_redis_image("valkey/valkey:8.0"));
        assert!(is_redis_image("registry.local:5000/bitnami/redis@sha256:abcdef"));
        assert!(is_redis_image("redis/redis-stack:latest"));
        assert!(is_redis_image("redis/redis-stack-server:7.2.0-v9"));
        assert!(is_redis_image("Redis:latest"));

        assert!(!is_redis_image("postgres:16-alpine"));
        assert!(!is_redis_image("memcached:1.6"));
        assert!(!is_redis_image("build local"));
        assert!(!is_redis_image(""));
    }

    #[test]
    fn valida_entradas_redis() {
        assert!(valid_service("redis").is_ok());
        assert!(valid_service("cache_1").is_ok());
        assert!(valid_service("").is_err());
        assert!(valid_service("-rf").is_err());
        assert!(valid_service("redis cache").is_err());

        assert_eq!(valid_db_index(0), Ok(0));
        assert_eq!(valid_db_index(15), Ok(15));
        assert!(valid_db_index(16).is_err());

        assert!(valid_key("session:123").is_ok());
        assert!(valid_key("").is_err());
        assert!(valid_key("a\0b").is_err());

        assert_eq!(valid_pattern("").unwrap(), "*");
        assert_eq!(valid_pattern("  ").unwrap(), "*");
        assert_eq!(valid_pattern("user:*").unwrap(), "user:*");
    }

    #[test]
    fn interpreta_linhas_scan_type_ttl() {
        let raw = "\
            z:last\tzset\t-1\n\
            a:key\tstring\t3600\r\n\
            expired:key\tnone\t-2\n\
            a:key\tstring\t3600\n\
            tab\tkey\thash\t120\n\
            \n";
        let keys = parse_scan_lines(raw);
        assert_eq!(
            keys,
            vec![
                RedisKey { key: "a:key".into(), kind: "string".into(), ttl: 3600 },
                RedisKey { key: "tab\tkey".into(), kind: "hash".into(), ttl: 120 },
                RedisKey { key: "z:last".into(), kind: "zset".into(), ttl: -1 },
            ]
        );
    }

    #[test]
    fn interpreta_valores_por_tipo() {
        let str_val = parse_get_output("cfg", "string\t60\t15\n{\"a\":1,\"b\":true}\n").unwrap();
        assert_eq!(str_val.kind, "string");
        assert_eq!(str_val.ttl, 60);
        assert_eq!(str_val.length, 15);
        assert!(str_val.value.contains('\n'));

        let hash_raw = "hash\t-1\t2\nnome\nAna\ncidade\nSP\n";
        let parsed_hash = parse_get_output("user:1", hash_raw).unwrap();
        assert_eq!(parsed_hash.length, 2);
        assert!(parsed_hash.value.contains("\"nome\": \"Ana\""));
        assert!(parsed_hash.value.contains("\"cidade\": \"SP\""));

        let list_raw = "list\t30\t2\nitem1\nitem2\n";
        let parsed_list = parse_get_output("q:wait", list_raw).unwrap();
        assert_eq!(parsed_list.length, 2);
        assert!(parsed_list.value.contains("item1"));

        let zset_raw = "zset\t-1\t1\njob-42\n1700000\n";
        let parsed_zset = parse_get_output("q:failed", zset_raw).unwrap();
        assert_eq!(parsed_zset.length, 1);
        assert!(parsed_zset.value.contains("job-42"));
    }
}
