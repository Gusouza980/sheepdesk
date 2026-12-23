// Modal explorador de arquivos dentro de um container Docker: navegação, busca e visualização de texto.
import { invoke } from "@tauri-apps/api/core";
import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  IconAlert,
  IconBox,
  IconCheck,
  IconChevronRight,
  IconCopy,
  IconFolder,
  IconRefresh,
  IconSearch,
  IconX,
} from "./Icons";
import { decimal, language, locale, tr } from "./i18n";

export type ContainerEntry = {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
  modified: string;
};

export type ContainerFileContent = {
  path: string;
  content: string;
  size: number;
  truncated: boolean;
  binary: boolean;
};

type Props = {
  projectId: number;
  service: string;
  close: () => void;
};

const QUICK_PATHS = ["/", "/app", "/var/www/html", "/etc/nginx", "/var/log"];

function IconFile({ size = 15, className }: { size?: number; className?: string }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.75}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      className={className ? `ico ${className}` : "ico"}
    >
      <path d="M14.5 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7.5L14.5 2z" />
      <polyline points="14 2 14 8 20 8" />
    </svg>
  );
}

function IconLevelUp({ size = 14 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.75}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      className="ico"
    >
      <polyline points="9 14 4 9 9 4" />
      <path d="M20 20v-7a4 4 0 0 0-4-4H4" />
    </svg>
  );
}

function normalizePosixPath(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed || trimmed === "/") return "/";
  const parts = trimmed.split("/").filter(Boolean);
  return "/" + parts.join("/");
}

function getParentPath(path: string): string {
  const norm = normalizePosixPath(path);
  if (norm === "/") return "/";
  const parts = norm.split("/").filter(Boolean);
  parts.pop();
  return parts.length === 0 ? "/" : "/" + parts.join("/");
}

function buildBreadcrumbs(path: string): { label: string; path: string }[] {
  const norm = normalizePosixPath(path);
  const crumbs: { label: string; path: string }[] = [{ label: "/", path: "/" }];
  if (norm === "/") return crumbs;
  const parts = norm.split("/").filter(Boolean);
  let acc = "";
  for (const part of parts) {
    acc += "/" + part;
    crumbs.push({ label: part, path: acc });
  }
  return crumbs;
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "—";
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${kb < 10 ? decimal(kb, 1) : Math.round(kb)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb < 10 ? decimal(mb, 1) : Math.round(mb)} MB`;
  const gb = mb / 1024;
  return `${decimal(gb, 2)} GB`;
}

export default function ContainerFilesModal({ projectId, service, close }: Props) {
  const [currentPath, setCurrentPath] = useState("/");
  const [entries, setEntries] = useState<ContainerEntry[]>([]);
  const [loadingDir, setLoadingDir] = useState(true);
  const [dirError, setDirError] = useState("");
  const [search, setSearch] = useState("");

  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [fileContent, setFileContent] = useState<ContainerFileContent | null>(null);
  const [loadingFile, setLoadingFile] = useState(false);
  const [fileError, setFileError] = useState("");
  const [copied, setCopied] = useState(false);

  const dirSeq = useRef(0);
  const fileSeq = useRef(0);
  const copyTimer = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimer.current !== null) clearTimeout(copyTimer.current);
    };
  }, []);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        close();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [close]);

  const loadDir = useCallback(
    async (targetPath: string) => {
      const normalized = normalizePosixPath(targetPath);
      const seq = ++dirSeq.current;
      setCurrentPath(normalized);
      setLoadingDir(true);
      setDirError("");
      setSearch("");
      try {
        const list = await invoke<ContainerEntry[]>("container_ls", {
          id: projectId,
          service,
          path: normalized,
        });
        if (seq !== dirSeq.current) return;
        setEntries(list);
      } catch (e) {
        if (seq !== dirSeq.current) return;
        setEntries([]);
        setDirError(e instanceof Error ? e.message : String(e));
      } finally {
        if (seq === dirSeq.current) setLoadingDir(false);
      }
    },
    [projectId, service],
  );

  useEffect(() => {
    void loadDir("/");
  }, [loadDir]);

  const openFile = useCallback(
    async (filePath: string) => {
      const seq = ++fileSeq.current;
      setSelectedPath(filePath);
      setLoadingFile(true);
      setFileError("");
      setCopied(false);
      try {
        const content = await invoke<ContainerFileContent>("container_read_file", {
          id: projectId,
          service,
          path: filePath,
        });
        if (seq !== fileSeq.current) return;
        setFileContent(content);
      } catch (e) {
        if (seq !== fileSeq.current) return;
        setFileContent(null);
        setFileError(e instanceof Error ? e.message : String(e));
      } finally {
        if (seq === fileSeq.current) setLoadingFile(false);
      }
    },
    [projectId, service],
  );

  const breadcrumbs = useMemo(() => buildBreadcrumbs(currentPath), [currentPath]);

  const filteredEntries = useMemo(() => {
    const q = search.trim().toLowerCase();
    const sorted = [...entries].sort((a, b) => {
      if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
      return a.name.localeCompare(b.name, locale());
    });
    if (!q) return sorted;
    return sorted.filter((entry) => entry.name.toLowerCase().includes(q));
  }, [entries, search, language()]);

  const fileLines = useMemo(() => {
    if (!fileContent || fileContent.binary) return [];
    if (fileContent.content === "") return [];
    return fileContent.content.replace(/\r\n/g, "\n").split("\n");
  }, [fileContent]);

  async function handleCopyContent() {
    if (!fileContent || fileContent.binary) return;
    try {
      await navigator.clipboard.writeText(fileContent.content);
      setCopied(true);
      if (copyTimer.current !== null) clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => setCopied(false), 1800);
    } catch (e) {
      setFileError(tr.infra.couldNotCopyContent(e instanceof Error ? e.message : String(e)));
    }
  }

  return (
    <div className="overlay" onClick={(e) => e.target === e.currentTarget && close()}>
      <div
        className="modal wide files-modal"
        role="dialog"
        aria-label={tr.infra.fileExplorerForService(service)}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.stopPropagation();
            close();
          }
        }}
      >
        {/* Cabeçalho */}
        <div className="row">
          <IconBox size={18} className="ok" />
          <div className="grow">
            <h2>{tr.infra.containerFiles}</h2>
            <div className="muted small">
              {tr.common.service} <span className="mono">{service}</span>
            </div>
          </div>
          <button
            type="button"
            disabled={currentPath === "/" || loadingDir}
            onClick={() => void loadDir(getParentPath(currentPath))}
            title={tr.infra.upOneLevel}
          >
            <IconLevelUp size={14} />
            ..
          </button>
          <button
            type="button"
            disabled={loadingDir}
            onClick={() => void loadDir(currentPath)}
            title={tr.infra.reloadCurrentFolder}
          >
            <IconRefresh size={14} />
            {tr.common.reload}
          </button>
          <button
            type="button"
            className="ghost icon-btn"
            aria-label={tr.common.closeDialog}
            title={tr.common.close}
            onClick={close}
          >
            <IconX size={15} />
          </button>
        </div>

        {/* Barra de navegação: breadcrumbs + atalhos rápidos + busca */}
        <div className="toolbar-card files-nav-bar">
          <div className="row files-breadcrumbs" aria-label={tr.infra.currentPath}>
            {breadcrumbs.map((crumb, idx) => {
              const isLast = idx === breadcrumbs.length - 1;
              return (
                <Fragment key={crumb.path}>
                  {idx > 0 && <IconChevronRight size={13} className="muted" />}
                  <button
                    type="button"
                    className={`pick mono ${isLast ? "active" : ""}`}
                    disabled={loadingDir}
                    onClick={() => void loadDir(crumb.path)}
                  >
                    {crumb.label}
                  </button>
                </Fragment>
              );
            })}
          </div>

          <div className="row files-shortcuts">
            <span className="small muted">{tr.infra.shortcuts}</span>
            {QUICK_PATHS.map((shortcut) => (
              <button
                key={shortcut}
                type="button"
                className={`pick mono ${currentPath === shortcut ? "active" : ""}`}
                disabled={loadingDir}
                onClick={() => void loadDir(shortcut)}
              >
                {shortcut}
              </button>
            ))}
          </div>
        </div>

        {/* Grade 2 colunas: lista à esquerda e visualizador à direita */}
        <div className="files-modal-grid">
          <section className="panel files-list-pane" aria-label={tr.infra.folderContents}>
            <div className="files-search-box">
              <IconSearch size={14} className="muted" />
              <input
                type="search"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={tr.infra.filterFilesAndFolders}
                aria-label={tr.infra.searchInCurrentFolder}
              />
              {search && (
                <button
                  type="button"
                  className="ghost icon-btn"
                  aria-label={tr.infra.clearSearch}
                  onClick={() => setSearch("")}
                >
                  <IconX size={13} />
                </button>
              )}
            </div>

            {dirError && (
              <div className="banner danger" role="alert">
                <IconAlert size={15} />
                <div className="grow small wrap">{dirError}</div>
              </div>
            )}

            {loadingDir ? (
              <div className="row small muted" style={{ padding: "12px 4px" }}>
                <span className="spinner" aria-hidden="true" />
                <span>{tr.infra.loadingFolder}</span>
              </div>
            ) : !dirError && filteredEntries.length === 0 ? (
              <div className="muted small" style={{ padding: "12px 4px" }}>
                {entries.length === 0 ? tr.infra.emptyFolder : tr.infra.noItemsMatchSearch}
              </div>
            ) : (
              <div className="files-entry-list">
                {filteredEntries.map((entry) => {
                  const isSelected = !entry.is_dir && selectedPath === entry.path;
                  return (
                    <button
                      key={entry.path}
                      type="button"
                      className={`files-entry ${entry.is_dir ? "is-dir" : ""} ${isSelected ? "active" : ""}`}
                      title={entry.modified ? `${entry.path} (${entry.modified})` : entry.path}
                      onClick={() => {
                        if (entry.is_dir) {
                          void loadDir(entry.path);
                        } else {
                          void openFile(entry.path);
                        }
                      }}
                    >
                      {entry.is_dir ? (
                        <IconFolder size={15} className="ok" />
                      ) : (
                        <IconFile size={15} className="muted" />
                      )}
                      <span className="grow ellipsis files-entry-name">{entry.name}</span>
                      {entry.is_dir ? (
                        <span className="tag">{tr.common.folder}</span>
                      ) : (
                        <span className="muted small mono">{formatBytes(entry.size)}</span>
                      )}
                    </button>
                  );
                })}
              </div>
            )}
          </section>

          <section className="panel files-viewer-pane" aria-label={tr.infra.fileViewer}>
            {!selectedPath ? (
              <div className="empty files-viewer-empty">
                <IconFile size={22} className="muted" />
                <p className="muted small">{tr.infra.selectFileFromListToSee}</p>
              </div>
            ) : loadingFile ? (
              <div className="row small muted" style={{ padding: "16px 4px" }}>
                <span className="spinner" aria-hidden="true" />
                <span>{tr.infra.readingFile}</span>
              </div>
            ) : fileError ? (
              <div className="banner danger" role="alert">
                <IconAlert size={16} />
                <div className="grow small wrap">{fileError}</div>
              </div>
            ) : fileContent ? (
              <>
                <div className="panel-head">
                  <div className="grow" style={{ minWidth: 0 }}>
                    <div className="mono small ellipsis" title={fileContent.path}>
                      {fileContent.path}
                    </div>
                  </div>
                  <span className="tag mono">{formatBytes(fileContent.size)}</span>
                  {!fileContent.binary && (
                    <span className="tag mono">
                      {fileLines.length} {fileLines.length === 1 ? tr.common.row : tr.common.rows}
                    </span>
                  )}
                  <button
                    type="button"
                    disabled={fileContent.binary}
                    onClick={() => void handleCopyContent()}
                  >
                    {copied ? <IconCheck size={14} /> : <IconCopy size={14} />}
                    {copied ? tr.common.copied2 : tr.infra.copyContent}
                  </button>
                </div>

                {fileContent.binary ? (
                  <div className="banner warning">
                    <IconAlert size={16} />
                    <div className="grow small">
                      {tr.infra.binaryFileTextPreviewIsNot}
                    </div>
                  </div>
                ) : (
                  <>
                    {fileContent.truncated && (
                      <div className="banner warning">
                        <IconAlert size={15} />
                        <div className="grow small">
                          {tr.infra.fileTruncatedAt256KbShowing}
                        </div>
                      </div>
                    )}

                    {fileLines.length === 0 ? (
                      <div className="muted small" style={{ padding: "12px 4px" }}>
                        {tr.infra.emptyFile0Bytes}
                      </div>
                    ) : (
                      <div className="files-code-wrap" tabIndex={0}>
                        <div className="files-code-grid mono">
                          {fileLines.map((line, idx) => (
                            <Fragment key={idx}>
                              <span className="files-line-num">{idx + 1}</span>
                              <code className="files-line-code">{line || " "}</code>
                            </Fragment>
                          ))}
                        </div>
                      </div>
                    )}
                  </>
                )}
              </>
            ) : null}
          </section>
        </div>
      </div>
    </div>
  );
}
