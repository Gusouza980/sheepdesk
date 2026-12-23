//! Busca textual rápida em todos os projetos cadastrados (ou em um projeto específico).

use crate::{blocking, db, App};
use serde::Serialize;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::Instant;
use tauri::State;

const MAX_FILE_BYTES: u64 = 1024 * 1024; // 1 MB
const BINARY_PROBE_BYTES: usize = 4096;
const DEFAULT_MAX_RESULTS: usize = 200;
const HARD_MAX_RESULTS: usize = 500;
const MAX_LINE_CHARS: usize = 260;

const IGNORED_DIRS: [&str; 17] = [
    ".git",
    "node_modules",
    "vendor",
    "target",
    "dist",
    "build",
    ".next",
    ".nuxt",
    ".venv",
    "venv",
    "__pycache__",
    ".cache",
    "coverage",
    "tmp",
    ".idea",
    ".vscode",
    "out",
];

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct SearchMatch {
    pub project_id: i64,
    pub project_name: String,
    pub rel_path: String,
    pub abs_path: String,
    pub line: u32,
    pub column: u32,
    pub line_text: String,
    /// Índice inicial em unidades UTF-16 de `line_text` para `<mark>` no frontend.
    pub match_start: usize,
    /// Comprimento em unidades UTF-16 de `line_text`.
    pub match_len: usize,
    pub is_env: bool,
}

#[derive(Debug, Serialize, Clone)]
pub struct GlobalSearchResult {
    pub matches: Vec<SearchMatch>,
    pub total_files_scanned: usize,
    pub projects_searched: usize,
    pub truncated: bool,
    pub elapsed_ms: u64,
}

#[derive(Clone, Copy)]
struct SearchOptions<'a> {
    case_sensitive: bool,
    whole_word: bool,
    filters: &'a [String],
    max_results: usize,
}

fn parse_filters(file_filter: Option<&str>) -> Vec<String> {
    file_filter
        .unwrap_or("")
        .split(',')
        .map(|s| s.trim().trim_start_matches('*').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn matches_file_filter(rel_path: &str, filters: &[String]) -> bool {
    if filters.is_empty() {
        return true;
    }
    let lower = rel_path.to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);
    filters.iter().any(|f| lower.ends_with(f) || file_name.contains(f.as_str()))
}

fn is_env_file(rel_path: &str) -> bool {
    let name = rel_path.rsplit('/').next().unwrap_or(rel_path).to_ascii_lowercase();
    name == ".env" || name.starts_with(".env.") || name.ends_with(".env")
}

fn is_ignored_dir(rel_path: &str, dir_name: &str) -> bool {
    if IGNORED_DIRS.contains(&dir_name) {
        return true;
    }
    let norm = rel_path.replace('\\', "/");
    norm == "storage/framework" || norm.ends_with("/storage/framework")
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn check_word_boundary(haystack: &str, byte_start: usize, byte_end: usize) -> bool {
    let before_ok = haystack[..byte_start]
        .chars()
        .next_back()
        .map_or(true, |c| !is_word_char(c));
    let after_ok = haystack[byte_end..]
        .chars()
        .next()
        .map_or(true, |c| !is_word_char(c));
    before_ok && after_ok
}

/// Localiza a primeira ocorrência de `query` em `line`, retornando janela legível e offset UTF-16.
fn find_in_line(line: &str, query: &str, query_lower: &str, case_sensitive: bool, whole_word: bool) -> Option<(usize, String, usize, usize)> {
    let (byte_start, byte_end) = if case_sensitive {
        let mut from = 0usize;
        let mut found = None;
        while let Some(rel) = line[from..].find(query) {
            let s = from + rel;
            let e = s + query.len();
            if !whole_word || check_word_boundary(line, s, e) {
                found = Some((s, e));
                break;
            }
            from = e.max(from + 1);
        }
        found?
    } else {
        // Quando o tamanho em bytes muda após `to_lowercase` (raro em Unicode), usa o fallback seguro sem desalinhar fatias.
        let lower = line.to_lowercase();
        if lower.len() == line.len() {
            let mut from = 0usize;
            let mut found = None;
            while let Some(rel) = lower[from..].find(query_lower) {
                let s = from + rel;
                let e = s + query_lower.len();
                if line.is_char_boundary(s)
                    && line.is_char_boundary(e)
                    && (!whole_word || check_word_boundary(line, s, e))
                {
                    found = Some((s, e));
                    break;
                }
                from = e.max(from + 1);
            }
            found?
        } else {
            let mut found = None;
            for (idx, _) in line.char_indices() {
                let slice = &line[idx..];
                let mut slice_lower = String::new();
                let mut end_idx = idx;
                for (off, ch) in slice.char_indices() {
                    for lc in ch.to_lowercase() {
                        slice_lower.push(lc);
                    }
                    if slice_lower.len() >= query_lower.len() {
                        end_idx = idx + off + ch.len_utf8();
                        break;
                    }
                }
                if slice_lower == query_lower && (!whole_word || check_word_boundary(line, idx, end_idx)) {
                    found = Some((idx, end_idx));
                    break;
                }
            }
            found?
        }
    };

    let column = (line[..byte_start].chars().count() + 1) as u32;
    let total_chars = line.chars().count();
    let match_char_idx = line[..byte_start].chars().count();
    let match_char_len = line[byte_start..byte_end].chars().count();

    let (snippet, snip_byte_start) = if total_chars <= MAX_LINE_CHARS {
        (line.to_string(), byte_start)
    } else {
        let half = MAX_LINE_CHARS / 2;
        let win_start_char = match_char_idx.saturating_sub(half);
        let win_end_char = (win_start_char + MAX_LINE_CHARS).min(total_chars);
        let byte_a = line
            .char_indices()
            .nth(win_start_char)
            .map_or(0, |(i, _)| i);
        let byte_b = if win_end_char >= total_chars {
            line.len()
        } else {
            line.char_indices()
                .nth(win_end_char)
                .map_or(line.len(), |(i, _)| i)
        };
        let prefix = if win_start_char > 0 { "…" } else { "" };
        let suffix = if win_end_char < total_chars { "…" } else { "" };
        let text = format!("{prefix}{}{suffix}", &line[byte_a..byte_b]);
        let offset = prefix.len() + byte_start.saturating_sub(byte_a);
        let _ = match_char_len;
        (text, offset)
    };

    let snip_end = (snip_byte_start + (byte_end - byte_start)).min(snippet.len());
    let utf16_start = snippet[..snip_byte_start].encode_utf16().count();
    let utf16_len = snippet[snip_byte_start..snip_end].encode_utf16().count();
    Some((column as usize, snippet, utf16_start, utf16_len))
}

fn read_text_file(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let mut probe = [0u8; BINARY_PROBE_BYTES];
    let n = file.read(&mut probe).ok()?;
    if probe[..n].contains(&0) {
        return None;
    }
    let mut buf = Vec::with_capacity(meta.len() as usize);
    buf.extend_from_slice(&probe[..n]);
    file.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn scan_dir(
    root: &Path,
    dir: &Path,
    project_id: i64,
    project_name: &str,
    query: &str,
    query_lower: &str,
    opts: SearchOptions<'_>,
    matches: &mut Vec<SearchMatch>,
    files_scanned: &mut usize,
    truncated: &mut bool,
) {
    if *truncated {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut list: Vec<std::fs::DirEntry> = entries.flatten().collect();
    list.sort_by_key(|e| e.file_name());

    for entry in list {
        if *truncated {
            return;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = path
            .strip_prefix(root)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| name.clone());

        if ft.is_dir() {
            if is_ignored_dir(&rel, &name) {
                continue;
            }
            scan_dir(root, &path, project_id, project_name, query, query_lower, opts, matches, files_scanned, truncated);
            continue;
        }

        if !ft.is_file() || !matches_file_filter(&rel, opts.filters) {
            continue;
        }

        let Some(text) = read_text_file(&path) else {
            continue;
        };
        *files_scanned += 1;

        let is_env = is_env_file(&rel);
        let abs_path = path.to_string_lossy().into_owned();
        for (idx, raw_line) in text.lines().enumerate() {
            let line = raw_line.trim_end_matches('\r');
            if let Some((col, line_text, match_start, match_len)) =
                find_in_line(line, query, query_lower, opts.case_sensitive, opts.whole_word)
            {
                matches.push(SearchMatch {
                    project_id,
                    project_name: project_name.to_string(),
                    rel_path: rel.clone(),
                    abs_path: abs_path.clone(),
                    line: (idx + 1) as u32,
                    column: col as u32,
                    line_text,
                    match_start,
                    match_len,
                    is_env,
                });
                if matches.len() >= opts.max_results {
                    *truncated = true;
                    return;
                }
            }
        }
    }
}

pub fn search_roots(
    roots: &[(i64, String, std::path::PathBuf)],
    query: &str,
    case_sensitive: bool,
    whole_word: bool,
    file_filter: Option<&str>,
    max_results: Option<usize>,
) -> Result<GlobalSearchResult, String> {
    let clean_query = query.trim();
    if clean_query.len() < 2 {
        return Err(ts!("Digite pelo menos 2 caracteres para pesquisar.", "Type at least 2 characters to search.").into());
    }
    let started = Instant::now();
    let limit = max_results.unwrap_or(DEFAULT_MAX_RESULTS).clamp(1, HARD_MAX_RESULTS);
    let filters = parse_filters(file_filter);
    let opts = SearchOptions {
        case_sensitive,
        whole_word,
        filters: &filters,
        max_results: limit,
    };
    let query_lower = clean_query.to_lowercase();
    let mut matches = Vec::new();
    let mut total_files_scanned = 0usize;
    let mut projects_searched = 0usize;
    let mut truncated = false;

    for (project_id, project_name, root) in roots {
        if !root.is_dir() {
            continue;
        }
        projects_searched += 1;
        scan_dir(
            root,
            root,
            *project_id,
            project_name,
            clean_query,
            &query_lower,
            opts,
            &mut matches,
            &mut total_files_scanned,
            &mut truncated,
        );
        if truncated {
            break;
        }
    }

    Ok(GlobalSearchResult {
        matches,
        total_files_scanned,
        projects_searched,
        truncated,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

#[tauri::command]
pub async fn global_search(
    app: State<'_, App>,
    query: String,
    project_id: Option<i64>,
    case_sensitive: bool,
    whole_word: bool,
    file_filter: Option<String>,
    max_results: Option<usize>,
) -> Result<GlobalSearchResult, String> {
    blocking(app, move |a| {
        let projects = {
            let db = a.db.lock().unwrap();
            match project_id {
                Some(pid) => vec![db::get(&db, pid)?],
                None => db::list(&db)?,
            }
        };
        let mut roots = Vec::with_capacity(projects.len());
        for p in projects {
            if let Ok(loaded) = a.load(&p, false) {
                roots.push((p.id, p.name, std::path::PathBuf::from(&loaded.location.host_dir)));
            } else {
                let candidate = Path::new(&p.path);
                if candidate.is_dir() {
                    roots.push((p.id, p.name, candidate.to_path_buf()));
                }
            }
        }
        search_roots(
            &roots,
            &query,
            case_sensitive,
            whole_word,
            file_filter.as_deref(),
            max_results,
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_workspace(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sheepdesk-search-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn busca_com_filtros_palavra_inteira_e_binarios() {
        let root = temp_workspace("basic");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        std::fs::write(root.join(".env"), "API_KEY=segredo\nAPP_URL=http://localhost\n").unwrap();
        std::fs::write(root.join("src/app.ts"), "// ação\nconst apiUrl = 'https://api';\nconst apiUrlExtended = 1;\n").unwrap();
        std::fs::write(root.join("node_modules/pkg/index.js"), "apiUrl should be skipped\n").unwrap();
        std::fs::write(root.join("src/logo.bin"), b"apiUrl\0binarydata").unwrap();

        let roots = vec![(1, "Demo".into(), root.clone())];

        let all = search_roots(&roots, "apiUrl", true, true, None, None).unwrap();
        assert_eq!(all.matches.len(), 1);
        assert_eq!(all.matches[0].rel_path, "src/app.ts");
        assert_eq!(all.matches[0].line, 2);
        assert_eq!(all.matches[0].match_len, "apiUrl".len());
        assert!(!all.truncated);

        let ci = search_roots(&roots, "apiurl", false, false, Some(".ts,.env"), None).unwrap();
        assert_eq!(ci.matches.len(), 2);

        let env_hits = search_roots(&roots, "API_KEY", true, false, Some(".env"), None).unwrap();
        assert_eq!(env_hits.matches.len(), 1);
        assert!(env_hits.matches[0].is_env);

        let limited = search_roots(&roots, "apiUrl", false, false, None, Some(1)).unwrap();
        assert_eq!(limited.matches.len(), 1);
        assert!(limited.truncated);

        let _ = std::fs::remove_dir_all(&root);
    }
}
