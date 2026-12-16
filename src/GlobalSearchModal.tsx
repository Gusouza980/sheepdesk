import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Project } from "./api";
import { IconCheck, IconCopy, IconExternalLink, IconFolder, IconSearch, IconX } from "./Icons";
import { notify } from "./notifications";

export type SearchMatch = {
  project_id: number;
  project_name: string;
  rel_path: string;
  abs_path: string;
  line: number;
  column: number;
  line_text: string;
  match_start: number;
  match_len: number;
  is_env: boolean;
};

export type GlobalSearchResult = {
  matches: SearchMatch[];
  total_files_scanned: number;
  projects_searched: number;
  truncated: boolean;
  elapsed_ms: number;
};

type Props = {
  projects: Project[];
  currentProjectId: number | null;
  onSelectProject: (projectId: number) => void;
  close: () => void;
};

export default function GlobalSearchModal({ projects, currentProjectId, onSelectProject, close }: Props) {
  const [query, setQuery] = useState("");
  const [projectId, setProjectId] = useState<string>(() => (currentProjectId ? String(currentProjectId) : "all"));
  const [fileFilter, setFileFilter] = useState("");
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [wholeWord, setWholeWord] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [result, setResult] = useState<GlobalSearchResult | null>(null);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const seqRef = useRef(0);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  const runSearch = useCallback(
    async (qText: string) => {
      const clean = qText.trim();
      if (clean.length < 2) {
        setResult(null);
        setError("");
        setLoading(false);
        return;
      }
      const seq = ++seqRef.current;
      setLoading(true);
      setError("");
      try {
        const res = await invoke<GlobalSearchResult>("global_search", {
          query: clean,
          projectId: projectId === "all" ? null : Number(projectId),
          caseSensitive,
          wholeWord,
          fileFilter: fileFilter.trim() ? fileFilter.trim() : null,
          maxResults: 200,
        });
        if (seq !== seqRef.current) return;
        setResult(res);
        setSelectedIndex(0);
      } catch (e) {
        if (seq !== seqRef.current) return;
        setError(String(e));
      } finally {
        if (seq === seqRef.current) setLoading(false);
      }
    },
    [projectId, caseSensitive, wholeWord, fileFilter],
  );

  useEffect(() => {
    const timer = window.setTimeout(() => {
      void runSearch(query);
    }, 220);
    return () => clearTimeout(timer);
  }, [query, runSearch]);

  const matches = result?.matches ?? [];

  const grouped = useMemo(() => {
    const groups: { projectId: number; projectName: string; items: { match: SearchMatch; flatIndex: number }[] }[] = [];
    const byId = new Map<number, (typeof groups)[number]>();
    matches.forEach((match, flatIndex) => {
      let group = byId.get(match.project_id);
      if (!group) {
        group = { projectId: match.project_id, projectName: match.project_name, items: [] };
        byId.set(match.project_id, group);
        groups.push(group);
      }
      group.items.push({ match, flatIndex });
    });
    return groups;
  }, [matches]);

  const openMatchInEditor = useCallback(async (match: SearchMatch) => {
    try {
      await invoke("open_editor_at", {
        id: match.project_id,
        relPath: match.rel_path,
        line: match.line,
        editorId: null,
      });
    } catch (e) {
      notify("Não foi possível abrir no editor", String(e), "danger");
    }
  }, []);

  async function copyLocation(match: SearchMatch) {
    const key = `${match.project_id}:${match.rel_path}:${match.line}`;
    try {
      await navigator.clipboard.writeText(`${match.abs_path}:${match.line}`);
      setCopiedKey(key);
      window.setTimeout(() => setCopiedKey(null), 1600);
    } catch {
      notify("Erro ao copiar", "Não foi possível copiar o caminho.", "warn");
    }
  }

  function handleKeyDown(e: React.KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      close();
      return;
    }
    if (!matches.length) {
      if (e.key === "Enter") {
        e.preventDefault();
        void runSearch(query);
      }
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setSelectedIndex((prev) => Math.min(matches.length - 1, prev + 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setSelectedIndex((prev) => Math.max(0, prev - 1));
    } else if (e.key === "Enter" && matches[selectedIndex]) {
      e.preventDefault();
      void openMatchInEditor(matches[selectedIndex]);
    }
  }

  return (
    <div className="overlay" onClick={(e) => e.target === e.currentTarget && close()}>
      <div
        className="modal wide global-search-modal"
        role="dialog"
        aria-label="Busca global nos projetos"
        onKeyDown={handleKeyDown}
      >
        <div className="row" style={{ gap: 8 }}>
          <IconSearch size={17} className="ok" />
          <h2 className="grow" style={{ margin: 0 }}>
            Busca Global Cross-Projeto
          </h2>
          <span className="kbd-hint">Ctrl+Shift+F</span>
          <button type="button" className="ghost icon-btn" aria-label="Fechar" onClick={close}>
            <IconX size={16} />
          </button>
        </div>

        <div className="global-search-bar">
          <div className="side-search grow">
            <IconSearch size={14} />
            <input
              ref={inputRef}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Pesquisar código, chaves .env, rotas ou símbolos..."
              aria-label="Texto da busca global"
            />
          </div>

          <button
            type="button"
            className={"pick mono" + (caseSensitive ? " active" : "")}
            title="Diferenciar maiúsculas e minúsculas"
            aria-pressed={caseSensitive}
            onClick={() => setCaseSensitive((v) => !v)}
          >
            Aa
          </button>

          <button
            type="button"
            className={"pick mono" + (wholeWord ? " active" : "")}
            title="Palavra inteira"
            aria-pressed={wholeWord}
            onClick={() => setWholeWord((v) => !v)}
          >
            ab
          </button>
        </div>

        <div className="row" style={{ gap: 8 }}>
          <select aria-label="Filtrar por projeto" value={projectId} onChange={(e) => setProjectId(e.target.value)}>
            <option value="all">Todos os projetos ({projects.length})</option>
            {projects.map((p) => (
              <option key={p.id} value={String(p.id)}>
                {p.name}
              </option>
            ))}
          </select>

          <input
            className="grow mono small"
            value={fileFilter}
            onChange={(e) => setFileFilter(e.target.value)}
            placeholder="Filtro de arquivos (ex.: .ts, .tsx, .rs, .env)"
            aria-label="Filtro de arquivos"
          />

          <button type="button" className="primary" disabled={loading || query.trim().length < 2} onClick={() => void runSearch(query)}>
            {loading ? <span className="spinner" aria-hidden="true" /> : <IconSearch size={14} />}
            Buscar
          </button>
        </div>

        {error && (
          <div className="banner danger small" role="alert">
            <span>{error}</span>
          </div>
        )}

        {result && (
          <div className="row muted small" style={{ justifyContent: "space-between" }}>
            <span>
              {result.matches.length} {result.matches.length === 1 ? "ocorrência" : "ocorrências"} em{" "}
              {result.total_files_scanned} arquivos ({result.projects_searched}{" "}
              {result.projects_searched === 1 ? "projeto" : "projetos"}) · {result.elapsed_ms} ms
              {result.truncated ? " · limite de 200 resultados atingido" : ""}
            </span>
            <span className="muted small">↑↓ navegar · Enter abrir no editor · Esc fechar</span>
          </div>
        )}

        <div className="global-search-results">
          {query.trim().length < 2 ? (
            <div className="empty" style={{ padding: "28px 16px" }}>
              <p className="muted small">Digite pelo menos 2 caracteres para buscar em todos os seus repositórios locais.</p>
            </div>
          ) : loading && !result ? (
            <div className="row muted small" style={{ padding: 20 }}>
              <span className="spinner" aria-hidden="true" />
              <span>Pesquisando arquivos...</span>
            </div>
          ) : result && matches.length === 0 ? (
            <div className="empty" style={{ padding: "28px 16px" }}>
              <p className="muted small">Nenhuma ocorrência encontrada para "{query.trim()}".</p>
            </div>
          ) : (
            grouped.map((group) => (
              <div key={group.projectId} className="global-search-group">
                <div className="global-search-group-head row">
                  <IconFolder size={13} className="ok" />
                  <strong className="small">{group.projectName}</strong>
                  <span className="tag">{group.items.length}</span>
                  <span className="grow" />
                  <button
                    type="button"
                    className="ghost small"
                    onClick={() => {
                      onSelectProject(group.projectId);
                      close();
                    }}
                  >
                    Abrir projeto
                  </button>
                </div>

                {group.items.map(({ match, flatIndex }) => {
                  const active = flatIndex === selectedIndex;
                  const copyId = `${match.project_id}:${match.rel_path}:${match.line}`;
                  const before = match.line_text.slice(0, match.match_start);
                  const hit = match.line_text.slice(match.match_start, match.match_start + match.match_len);
                  const after = match.line_text.slice(match.match_start + match.match_len);
                  return (
                    <div
                      key={`${copyId}:${match.column}`}
                      className={"global-search-item" + (active ? " active" : "")}
                      onMouseEnter={() => setSelectedIndex(flatIndex)}
                    >
                      <button
                        type="button"
                        className="global-search-hit grow"
                        onClick={() => void openMatchInEditor(match)}
                        title={`Abrir ${match.rel_path}:${match.line} no editor`}
                      >
                        <div className="row" style={{ gap: 6 }}>
                          <span className="mono small ok">{match.rel_path}:{match.line}</span>
                          {match.is_env && <span className="tag badge-warn">.env</span>}
                        </div>
                        <div className="mono small global-search-snippet">
                          {before}
                          <mark>{hit}</mark>
                          {after}
                        </div>
                      </button>

                      <button
                        type="button"
                        className="ghost icon-btn"
                        title="Copiar caminho completo e linha"
                        onClick={() => void copyLocation(match)}
                      >
                        {copiedKey === copyId ? <IconCheck size={13} className="ok" /> : <IconCopy size={13} />}
                      </button>
                      <button
                        type="button"
                        className="ghost icon-btn"
                        title="Abrir arquivo no editor"
                        onClick={() => void openMatchInEditor(match)}
                      >
                        <IconExternalLink size={13} />
                      </button>
                    </div>
                  );
                })}
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
