// Online > Arquivos: navegar e ler arquivos de TEXTO nas pastas liberadas do servidor. Só leitura.
import { useEffect, useMemo, useState } from "react";
import { highlightLines } from "./diff";
import { IconAlert, IconArrowLeft, IconCheck, IconCopy, IconFolder, IconLock, IconRefresh } from "./Icons";
import { ErrorBox } from "./OnlinePanel";
import { ago, fileSize, serversApi, type FileListing, type FileView, type Server } from "./servers";
import { locale, tr } from "./i18n";

const PAGE = 256 * 1024;

export default function OnlineFiles({ server, disabled, changed }: { server: Server; disabled: boolean; changed: () => void }) {
  const roots = useMemo(() => {
    const all = [server.project_dir, ...(server.code_dirs ?? []), ...server.log_dirs].filter(Boolean);
    return [...new Set(all)];
  }, [server]);
  const [root, setRoot] = useState(roots[0] ?? "");
  const [path, setPath] = useState("");
  const [listing, setListing] = useState<FileListing | null>(null);
  const [file, setFile] = useState<FileView | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [fileError, setFileError] = useState<unknown>(null);
  const [loading, setLoading] = useState(false);
  const [reading, setReading] = useState("");
  const [copied, setCopied] = useState(false);

  async function open(nextPath: string) {
    if (disabled || !root) return;
    setLoading(true);
    try {
      setListing(await serversApi.listFiles(server.id, root, nextPath));
      setPath(nextPath);
      setError(null);
    } catch (e) {
      setError(e);
    } finally {
      setLoading(false);
      changed();
    }
  }

  async function read(target: string, offset = 0) {
    if (disabled) return;
    setReading(target);
    try {
      const v = await serversApi.readFile(server.id, root, target, offset);
      setFile(v);
      setFileError(null);
    } catch (e) {
      setFileError(e);
      setFile(null);
    } finally {
      setReading("");
      changed();
    }
  }

  useEffect(() => {
    setListing(null);
    setFile(null);
    setPath("");
    setError(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [root]);

  if (!roots.length) {
    return (
      <div className="empty">
        <p>
          <b>{tr.online.noFoldersAllowedForReadingOn}</b>
        </p>
        <p className="muted small">{tr.online.editServerAndInWhatTo}</p>
      </div>
    );
  }

  const crumbs = path ? path.split("/") : [];
  const lines = file && !file.binary ? highlightLines(file.content, file.path) : [];

  return (
    <div className="files-view">
      <div className="toolbar-card">
        <IconFolder size={15} />
        <select aria-label={tr.online.allowedFolder} className="source-pick" value={root} onChange={(e) => setRoot(e.target.value)}>
          {roots.map((r) => (
            <option key={r} value={r}>
              {r}
            </option>
          ))}
        </select>
        <span className="grow muted small">{tr.online.readOnlyHiddenFilesEnvKeys}</span>
        <button type="button" className="primary" disabled={disabled || loading} onClick={() => void open(path)}>
          <IconRefresh size={14} />
          {loading ? tr.online.listing : listing ? tr.common.refresh : tr.online.openFolder}
        </button>
      </div>

      {error !== null && <ErrorBox error={error} onRetry={disabled ? undefined : () => void open(path)} />}

      {!listing && error === null && (
        <div className="empty">
          <p>
            <b>{tr.online.filesAreReadOnDemand}</b>
          </p>
          <p className="muted small">
            {tr.online.chooseFolderAndClickOpenFolder}
          </p>
        </div>
      )}

      {listing && (
        <div className="files-split">
          <div className="files-tree card">
            <div className="row small crumbs">
              <button type="button" className="ghost" disabled={!path || loading} aria-label={tr.online.parentFolder} onClick={() => void open(crumbs.slice(0, -1).join("/"))}>
                <IconArrowLeft size={13} />
              </button>
              <button type="button" className="link" onClick={() => void open("")}>
                {root}
              </button>
              {crumbs.map((c, i) => (
                <span key={i} className="row">
                  /
                  <button type="button" className="link" onClick={() => void open(crumbs.slice(0, i + 1).join("/"))}>
                    {c}
                  </button>
                </span>
              ))}
            </div>
            <div className="file-rows">
              {!listing.entries.length && <div className="muted small">{tr.online.emptyFolderOrOnlyHiddenItems}</div>}
              {listing.entries.map((e) => {
                const target = path ? `${path}/${e.name}` : e.name;
                const active = file?.path === target;
                return (
                  <button
                    key={e.name}
                    type="button"
                    className={"file-row" + (active ? " active" : "") + (e.blocked ? " blocked" : "")}
                    disabled={!!e.blocked || disabled || reading !== ""}
                    title={e.blocked ?? (e.kind === "dir" ? tr.online.openFolder : tr.online.readFile)}
                    onClick={() => (e.kind === "dir" ? void open(target) : void read(target))}
                  >
                    {e.kind === "dir" ? <IconFolder size={13} /> : e.blocked ? <IconLock size={13} /> : <span className="file-dot" />}
                    <span className="grow ellipsis mono">{e.name}</span>
                    {e.blocked ? (
                      <span className="muted small">{e.blocked}</span>
                    ) : (
                      <span className="muted small">{e.kind === "dir" ? tr.common.folder : `${fileSize(e.size)} · ${ago(e.modified)}`}</span>
                    )}
                  </button>
                );
              })}
            </div>
            {(listing.note || listing.hidden > 0) && (
              <div className="muted small">
                {listing.note} {listing.hidden > 0 && tr.online.hiddenOrOddlyNamedItemsAre(listing.hidden)}
              </div>
            )}
          </div>

          <div className="file-pane card">
            {reading && (
              <div className="row muted small">
                <span className="spinner" /> {tr.online.reading(reading)}
              </div>
            )}
            {fileError !== null && <ErrorBox error={fileError} />}
            {!file && !reading && fileError === null && <div className="muted small">{tr.online.chooseFileOnLeft}</div>}
            {file && (
              <>
                <div className="row small">
                  <b className="mono grow ellipsis" title={`${file.root}/${file.path}`}>
                    {file.path}
                  </b>
                  <span className="muted">
                    {fileSize(file.size)}
                    {file.size > PAGE && ` · bytes ${file.offset.toLocaleString(locale())}–${Math.min(file.size, file.offset + PAGE).toLocaleString(locale())}`}
                  </span>
                  {!file.binary && (
                    <button
                      type="button"
                      className="ghost"
                      onClick={() => {
                        void navigator.clipboard.writeText(file.content);
                        setCopied(true);
                        window.setTimeout(() => setCopied(false), 1500);
                      }}
                    >
                      {copied ? <IconCheck size={13} /> : <IconCopy size={13} />}
                      {copied ? tr.common.copied : tr.common.copy}
                    </button>
                  )}
                </div>
                {file.redacted && <div className="small warn-text">{tr.online.knownSecretsInThisSectionAppear}</div>}
                {file.binary ? (
                  <div className="banner warning">
                    <IconAlert size={15} />
                    <span>
                      {tr.online.binaryFileNotReadSheepdeskOnly}
                    </span>
                  </div>
                ) : (
                  <div className="code-view mono" role="document" aria-label={tr.common.contentOf(file.path)}>
                    {lines.map((html, i) => (
                      <div key={i} className="code-line">
                        <span className="code-n">{i + 1}</span>
                        <span className="code-text" dangerouslySetInnerHTML={{ __html: html || " " }} />
                      </div>
                    ))}
                  </div>
                )}
                {(file.offset > 0 || file.next_offset !== null) && (
                  <div className="row small">
                    <button type="button" disabled={file.offset === 0 || !!reading} onClick={() => void read(file.path, Math.max(0, file.offset - PAGE))}>
                      {tr.online.previousPage}
                    </button>
                    <button type="button" disabled={file.next_offset === null || !!reading} onClick={() => void read(file.path, file.next_offset ?? 0)}>
                      {tr.online.nextPage}
                    </button>
                    <span className="muted">{tr.online.pagesOf256Kb}</span>
                  </div>
                )}
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
