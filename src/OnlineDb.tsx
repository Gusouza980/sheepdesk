// Online > Banco: esquema e consultas SOMENTE LEITURA no banco do servidor (pelo SSH, com o
// cliente do banco rodando no servidor). Mascaramento aplicado no computador antes de mostrar.
import { useEffect, useMemo, useRef, useState } from "react";
import { IconAlert, IconCheck, IconChevronRight, IconCopy, IconDatabase, IconLock, IconPlay, IconRefresh, IconShield, IconX } from "./Icons";
import { ErrorBox } from "./OnlinePanel";
import {
  CONFIRM_NEEDED,
  ENGINE_LABEL,
  ENV_LABEL,
  fileSize,
  serversApi,
  type DbConfig,
  type DbPrivileges,
  type DbQueryResult,
  type DbSchema,
  type Server,
} from "./servers";
import { BACKEND_TEXT, locale, tr } from "./i18n";

type HistoryItem = { sql: string; at: Date; ok: boolean; rows: number; ms: number; error: string | null };

const needsConfirm = (e: unknown) => String(e).startsWith(CONFIRM_NEEDED);

function ident(name: string, engine: DbConfig["engine"]) {
  if (/^[a-z_][a-z0-9_]*$/.test(name)) return name;
  return engine === "postgres" ? `"${name.replace(/"/g, '""')}"` : `\`${name.replace(/`/g, "``")}\``;
}

export default function OnlineDb({ server, disabled, changed }: { server: Server; disabled: boolean; changed: () => void }) {
  const dbs = server.databases ?? [];
  const [dbId, setDbId] = useState(dbs[0]?.id ?? "");
  const db = dbs.find((d) => d.id === dbId) ?? dbs[0];
  if (!db) {
    return (
      <div className="empty">
        <p>
          <b>{tr.online.noDatabasesAllowedOnThisServer}</b>
        </p>
        <p className="muted small">
          {tr.online.editServerAndInWhatTo2}
        </p>
      </div>
    );
  }
  return <DbView key={`${server.id}-${db.id}`} server={server} db={db} dbs={dbs} setDbId={setDbId} disabled={disabled} changed={changed} />;
}

function DbView({
  server,
  db,
  dbs,
  setDbId,
  disabled,
  changed,
}: {
  server: Server;
  db: DbConfig;
  dbs: DbConfig[];
  setDbId: (id: string) => void;
  disabled: boolean;
  changed: () => void;
}) {
  const hasPassword = (server.db_passwords ?? []).includes(db.id);
  const [sql, setSql] = useState("");
  const [maxRows, setMaxRows] = useState(200);
  const [result, setResult] = useState<DbQueryResult | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState("");
  const [schema, setSchema] = useState<DbSchema | null>(null);
  const [schemaError, setSchemaError] = useState<unknown>(null);
  const [filter, setFilter] = useState("");
  const [open, setOpen] = useState<Set<string>>(new Set());
  const [privileges, setPrivileges] = useState<DbPrivileges | null>(null);
  const [history, setHistory] = useState<HistoryItem[]>([]);
  const [confirming, setConfirming] = useState<(() => Promise<void>) | null>(null);
  const [copied, setCopied] = useState(false);
  const editor = useRef<HTMLTextAreaElement>(null);
  const blocked = disabled || !hasPassword;

  /** Roda; se faltar a confirmação de produção, pergunta e tenta de novo. */
  async function guarded(label: string, work: () => Promise<void>, onError: (e: unknown) => void) {
    setBusy(label);
    try {
      await work();
    } catch (e) {
      if (needsConfirm(e)) {
        setConfirming(() => async () => {
          await serversApi.dbConfirm(server.id, db.id);
          setConfirming(null);
          await guarded(label, work, onError);
        });
      } else onError(e);
    } finally {
      setBusy("");
      changed();
    }
  }

  async function run() {
    const text = sql.trim();
    if (!text || blocked) return;
    await guarded(
      "query",
      async () => {
        const r = await serversApi.dbQuery(server.id, db.id, text, maxRows);
        setResult(r);
        setError(null);
        setHistory((h) => [{ sql: text, at: new Date(), ok: true, rows: r.row_count, ms: r.elapsed_ms, error: null }, ...h].slice(0, 50));
      },
      (e) => {
        setError(e);
        setResult(null);
        setHistory((h) => [{ sql: text, at: new Date(), ok: false, rows: 0, ms: 0, error: String(e).split("\n")[0] }, ...h].slice(0, 50));
      },
    );
  }

  async function loadSchema() {
    await guarded(
      "schema",
      async () => {
        setSchema(await serversApi.dbSchema(server.id, db.id));
        setSchemaError(null);
      },
      setSchemaError,
    );
  }

  async function checkUser() {
    await guarded(
      "user",
      async () => {
        setPrivileges(await serversApi.dbPrivileges(server.id, db.id));
      },
      setError,
    );
  }

  useEffect(() => {
    setResult(null);
    setError(null);
  }, [db.id]);

  const tables = useMemo(() => {
    const q = filter.trim().toLowerCase();
    return (schema?.tables ?? []).filter((t) => !q || `${t.schema}.${t.name}`.toLowerCase().includes(q) || t.columns.some((c) => c.name.toLowerCase().includes(q)));
  }, [schema, filter]);

  function queryTable(schemaName: string, name: string) {
    const full = db.engine === "postgres" && schemaName !== "public" ? `${ident(schemaName, db.engine)}.${ident(name, db.engine)}` : ident(name, db.engine);
    setSql(`SELECT * FROM ${full} LIMIT 50`);
    editor.current?.focus();
  }

  async function copy() {
    if (!result) return;
    const text = [result.columns.join("\t"), ...result.rows.map((r) => r.join("\t"))].join("\n");
    await navigator.clipboard.writeText(text);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1500);
  }

  return (
    <div className="online-db">
      <div className="toolbar-card">
        <IconDatabase size={15} />
        {dbs.length > 1 ? (
          <select aria-label={tr.common.database} value={db.id} onChange={(e) => setDbId(e.target.value)}>
            {dbs.map((d) => (
              <option key={d.id} value={d.id}>
                {d.label} ({ENGINE_LABEL[d.engine]})
              </option>
            ))}
          </select>
        ) : (
          <b>{db.label}</b>
        )}
        <span className="mono small muted">
          {ENGINE_LABEL[db.engine]} · {db.user}@{db.host}:{db.port}/{db.database}
        </span>
        <span className="status-badge on" title={tr.online.readOnlySessionQueryFilterAnd}>
          <IconLock size={11} /> {tr.online.readOnly}
        </span>
        <span className="grow" />
        <button type="button" disabled={blocked || !!busy} onClick={() => void checkUser()} title={tr.online.checksDatabaseUsersPrivilegesAndWarns}>
          <IconShield size={13} />
          {tr.online.checkUser}
        </button>
      </div>

      {!hasPassword && (
        <div className="banner warning" role="status">
          <IconLock size={16} />
          <span className="grow">
            {tr.online.thereIsNoPasswordForThis}
          </span>
        </div>
      )}

      {privileges && (
        <div className={"banner " + (privileges.read_only ? "success" : "warning")} role="status">
          {privileges.read_only ? <IconCheck size={16} /> : <IconAlert size={16} />}
          <div className="grow small">
            {privileges.read_only ? (
              <>
                {tr.online.userIsReadOnlyNoWrite(privileges.user)}
              </>
            ) : (
              <>
                {tr.online.userCanWriteToThisDatabase(privileges.user)}
                <ul className="tight">
                  {privileges.warnings.map((w) => (
                    <li key={w}>{w}</li>
                  ))}
                </ul>
              </>
            )}
          </div>
          <button type="button" className="ghost" aria-label={tr.common.close} onClick={() => setPrivileges(null)}>
            <IconX size={13} />
          </button>
        </div>
      )}

      <div className="db-workbench" style={{ "--db-side": "290px" } as React.CSSProperties}>
        <aside className="db-sidebar">
          <div className="row">
            <b className="grow small">{tr.online.schema}</b>
            <button type="button" className="ghost small" disabled={blocked || !!busy} onClick={() => void loadSchema()}>
              <IconRefresh size={12} />
              {schema ? tr.common.refresh : tr.common.load}
            </button>
          </div>
          {schemaError !== null && <ErrorBox error={schemaError} />}
          {!schema && schemaError === null && <p className="muted small">{tr.online.tablesColumnsAndApproximateCountsDatabase}</p>}
          {schema && (
            <>
              <input type="search" className="side-search" placeholder={tr.online.filterTablesAndColumns} aria-label={tr.online.filterSchema} value={filter} onChange={(e) => setFilter(e.target.value)} />
              <div className="db-table-list">
                {tables.map((t) => {
                  const key = `${t.schema}.${t.name}`;
                  const isOpen = open.has(key);
                  return (
                    <div key={key} className="schema-table">
                      <button
                        type="button"
                        className="db-table-item"
                        onClick={() => setOpen((o) => (o.has(key) ? new Set([...o].filter((x) => x !== key)) : new Set([...o, key])))}
                        onDoubleClick={() => queryTable(t.schema, t.name)}
                        title={tr.online.clickToSeeColumnsDoubleClick}
                      >
                        <IconChevronRight size={12} className={isOpen ? "rot90" : ""} />
                        <span className="mono grow ellipsis">{t.schema && t.schema !== "public" && db.engine === "postgres" ? key : t.name}</span>
                        {t.kind === "view" && <span className="tag">{tr.online.view}</span>}
                        <span className="muted small">{t.rows_estimate !== null ? `~${t.rows_estimate.toLocaleString(locale())}` : ""}</span>
                      </button>
                      {isOpen && (
                        <div className="schema-cols">
                          {t.columns.map((c) => (
                            <div key={c.name} className="row small">
                              <span className="mono grow ellipsis">{c.name}</span>
                              {c.masked && (
                                <span className="tag warn" title={tr.online.comesMaskedInQueries}>
                                  {tr.online.masked}
                                </span>
                              )}
                              <span className="muted mono">{c.data_type}</span>
                            </div>
                          ))}
                          <button type="button" className="link small" onClick={() => queryTable(t.schema, t.name)}>
                            {tr.online.query50Rows}
                          </button>
                        </div>
                      )}
                    </div>
                  );
                })}
                {!tables.length && <p className="muted small">{tr.online.noTables}</p>}
              </div>
              {schema.truncated && <p className="small warn-text">{tr.online.largeSchemaShowingFirst500Tables}</p>}
            </>
          )}
        </aside>
        <span />
        <div className="db-main">
          <section className="db-editor">
            <textarea
              ref={editor}
              className="mono db-sql"
              aria-label={tr.online.sqlQuery}
              spellCheck={false}
              placeholder={"SELECT id, status, total FROM orders WHERE created_at > now() - interval '1 hour' ORDER BY id DESC"}
              value={sql}
              onChange={(e) => setSql(e.target.value)}
              onKeyDown={(e) => {
                if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
                  e.preventDefault();
                  void run();
                }
              }}
            />
            <div className="row small">
              <span className="muted grow">
                {tr.online.singleStatementSelectExplainWithoutAnalyze}
              </span>
              <select aria-label={tr.online.maximumRows} value={maxRows} onChange={(e) => setMaxRows(Number(e.target.value))}>
                {[50, 200, 500, 1000].map((n) => (
                  <option key={n} value={n}>
                    {tr.online.upToRows(n)}
                  </option>
                ))}
              </select>
              <button type="button" className="primary" disabled={blocked || !!busy || !sql.trim()} onClick={() => void run()} title="Ctrl+Enter">
                <IconPlay size={13} />
                {busy === "query" ? tr.common.checking : tr.common.run2}
              </button>
            </div>
          </section>

          {busy && (
            <div className="row muted small">
              <span className="spinner" /> {busy === "query" ? tr.common.checking : busy === "schema" ? tr.online.readingTheSchema : tr.online.checkingTheUser}
            </div>
          )}
          {error !== null && <ErrorBox error={error} />}

          {result && (
            <section className="db-results">
              <div className="row small">
                <span className="grow">
                  {tr.online.rowsMs({ row_count: result.row_count, elapsed_ms: result.elapsed_ms, fileSize: fileSize(result.bytes) })}
                  {result.truncated && <span className="warn-text"> {tr.online.cutAtLimitOfRows(result.max_rows)}</span>}
                </span>
                <button type="button" className="ghost" disabled={!result.rows.length} onClick={() => void copy()}>
                  {copied ? <IconCheck size={13} /> : <IconCopy size={13} />}
                  {copied ? tr.common.copied : tr.common.copy}
                </button>
              </div>
              {(result.masked_columns.length > 0 || result.masked_cells > 0) && (
                <div className="small mask-note">
                  <IconLock size={12} />
                  {result.masked_columns.length > 0 && (
                    <span>
                      {tr.online.maskedColumns(result.masked_columns.length)} <span className="mono">{result.masked_columns.join(", ")}</span>.
                    </span>
                  )}
                  {result.masked_cells > 0 && <span> {tr.online.cellsWithMaskedSensitiveDataCpf(result.masked_cells)}</span>}
                </div>
              )}
              {result.columns.length ? (
                <div className="db-grid-wrap">
                  <table>
                    <thead>
                      <tr>
                        {result.columns.map((c, i) => (
                          <th key={i} className={result.masked_columns.includes(c) ? "masked-col" : ""}>
                            {c}
                          </th>
                        ))}
                      </tr>
                    </thead>
                    <tbody>
                      {result.rows.map((r, i) => (
                        <tr key={i}>
                          {r.map((cell, j) => (
                            <td key={j} className={"mono" + (cell === "NULL" ? " muted" : "") + (BACKEND_TEXT.masked.some((m) => cell.includes(m)) ? " masked-cell" : "")} title={cell}>
                              {cell}
                            </td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              ) : (
                <p className="muted small">{tr.online.queryReturnedNoColumns}</p>
              )}
            </section>
          )}

          {history.length > 0 && (
            <section className="db-queries">
              <b className="small">{tr.online.thisSessionsHistory}</b>
              {history.map((h, i) => (
                <button key={i} type="button" className="history-row" onClick={() => setSql(h.sql)} title={tr.online.useAgain}>
                  <span className={"dot " + (h.ok ? "on" : "err")} />
                  <span className="mono grow ellipsis">{h.sql}</span>
                  <span className="muted small">{h.ok ? tr.online.rowsMs2(h.rows, h.ms) : h.error}</span>
                  <span className="muted small">{h.at.toLocaleTimeString(locale())}</span>
                </button>
              ))}
            </section>
          )}
        </div>
      </div>

      {confirming && (
        <div className="overlay" role="dialog" aria-modal="true" aria-label={tr.online.confirmQueryOnProductionDatabase}>
          <div className="modal">
            <div className="prod-band">
              <IconShield size={15} />
              <b>{tr.common.production}</b>
              <span className="grow">{server.name}</span>
            </div>
            <h2>{tr.online.queryTheProductionDatabase}</h2>
            <div className="kv small">
              <span className="muted">{tr.common.server}</span>
              <span>
                {server.name} ({ENV_LABEL[server.environment]}) · <span className="mono">{server.host}</span>
              </span>
              <span className="muted">{tr.common.database}</span>
              <span className="mono">
                {tr.online.at({ ENGINE_LABEL: ENGINE_LABEL[db.engine], database: db.database, host: db.host, port: db.port })}
              </span>
              <span className="muted">{tr.common.user}</span>
              <span className="mono">{db.user}</span>
            </div>
            <ul className="small security-list">
              <li>{tr.online.readOnlySessionOpensInRead}</li>
              <li>{tr.online.upToRows15SPer(maxRows)}</li>
              <li>{tr.online.sensitiveColumnsAndPatternsCpfCard}</li>
              <li>{tr.online.queryIsRecordedInAuditLog}</li>
            </ul>
            <p className="small muted">{tr.online.appliesToThisDatabaseUntilYou}</p>
            <div className="row">
              <span className="grow" />
              <button type="button" className="ghost" onClick={() => setConfirming(null)}>
                {tr.common.cancel}
              </button>
              <button type="button" className="primary" onClick={() => void confirming()}>
                {tr.online.confirmAndQuery}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
