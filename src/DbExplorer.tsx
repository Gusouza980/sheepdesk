// Explorador de schema, editor SQL, resultados, queries salvas e histórico.
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  IconAlert,
  IconCheck,
  IconClock,
  IconCopy,
  IconDatabase,
  IconPlay,
  IconPlus,
  IconRefresh,
  IconSearch,
  IconTrash,
  IconX,
} from "./Icons";
import { locale, tr } from "./i18n";

export type DbTable = { name: string; rows_estimate: number; size: string };
export type DbColumn = {
  name: string;
  data_type: string;
  nullable: boolean;
  default_val: string | null;
  primary_key: boolean;
};
export type QueryResult = {
  columns: string[];
  rows: string[][];
  elapsed_ms: number;
  truncated: boolean;
};
export type SavedQuery = {
  id: number;
  name: string;
  sql: string;
  favorite: boolean;
  created_at: number;
};

type HistoryEntry = {
  id: number;
  sql: string;
  elapsed_ms: number;
  rowCount: number;
  error: string | null;
  ranAt: number;
};

type Props = {
  projectId: number;
  service: string;
  engine: string;
  database: string;
  ready: boolean;
};

const SIDE_KEY = "sheepdesk.db.sidebarWidth";
const SIDE = { min: 200, max: 720, initial: 260 };
const clampSide = (width: number) => Math.round(Math.min(SIDE.max, Math.max(SIDE.min, width)));

function quoteTable(table: string, engine: string): string {
  if (engine.includes("MySQL") || engine.toLowerCase().includes("mysql")) {
    return `\`${table.replace(/`/g, "``")}\``;
  }
  return `"${table.replace(/"/g, '""')}"`;
}

function escapeCsvCell(value: string): string {
  if (/[",\r\n]/.test(value)) {
    return `"${value.replace(/"/g, '""')}"`;
  }
  return value;
}

function buildCsv(columns: string[], rows: string[][]): string {
  const header = columns.map(escapeCsvCell).join(",");
  const body = rows.map((row) => columns.map((_, idx) => escapeCsvCell(row[idx] ?? "")).join(","));
  return [header, ...body].join("\r\n");
}

function formatTime(ms: number): string {
  return new Date(ms).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export default function DbExplorer({ projectId, service, engine, database, ready }: Props) {
  const [tables, setTables] = useState<DbTable[]>([]);
  const [tablesLoading, setTablesLoading] = useState(false);
  const [tablesError, setTablesError] = useState<string | null>(null);
  const [tableFilter, setTableFilter] = useState("");
  const [sideWidth, setSideWidth] = useState(() => clampSide(Number(localStorage.getItem(SIDE_KEY)) || SIDE.initial));
  const sideRef = useRef<HTMLElement>(null);
  const drag = useRef<{ x: number; width: number } | null>(null);
  useEffect(() => {
    localStorage.setItem(SIDE_KEY, String(sideWidth));
  }, [sideWidth]);

  const [selectedTable, setSelectedTable] = useState("");
  const [columns, setColumns] = useState<DbColumn[]>([]);
  const [columnsLoading, setColumnsLoading] = useState(false);
  const [columnsError, setColumnsError] = useState<string | null>(null);

  const [sql, setSql] = useState("");
  const [querying, setQuerying] = useState(false);
  const [queryError, setQueryError] = useState<string | null>(null);
  const [result, setResult] = useState<QueryResult | null>(null);
  const [copiedCsv, setCopiedCsv] = useState(false);

  const [savedQueries, setSavedQueries] = useState<SavedQuery[]>([]);
  const [savedError, setSavedError] = useState<string | null>(null);
  const [showSaveForm, setShowSaveForm] = useState(false);
  const [saveName, setSaveName] = useState("");
  const [saveFavorite, setSaveFavorite] = useState(false);
  const [editingQueryId, setEditingQueryId] = useState<number | null>(null);
  const [savingQuery, setSavingQuery] = useState(false);
  const [deletingQueryId, setDeletingQueryId] = useState<number | null>(null);

  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [queriesView, setQueriesView] = useState<"saved" | "history">("saved");
  const historySeq = useRef(1);
  const copyTimer = useRef<number | null>(null);

  const loadTables = useCallback(() => {
    if (!ready || !service || !database) return;
    setTablesLoading(true);
    setTablesError(null);
    invoke<DbTable[]>("db_tables", { id: projectId, service, database })
      .then((list) => {
        setTables(list);
      })
      .catch((e) => {
        setTables([]);
        setTablesError(String(e));
      })
      .finally(() => setTablesLoading(false));
  }, [projectId, service, database, ready]);

  const loadSavedQueries = useCallback(() => {
    invoke<SavedQuery[]>("db_saved_queries", { id: projectId })
      .then((list) => {
        setSavedQueries(list);
        setSavedError(null);
      })
      .catch((e) => {
        setSavedError(String(e));
      });
  }, [projectId]);

  useEffect(() => {
    loadSavedQueries();
  }, [loadSavedQueries]);

  useEffect(() => {
    setSelectedTable("");
    setColumns([]);
    setColumnsError(null);
    setResult(null);
    setQueryError(null);
    if (ready && service && database) {
      loadTables();
    } else {
      setTables([]);
      setTablesError(null);
    }
  }, [projectId, service, database, ready, loadTables]);

  useEffect(() => {
    return () => {
      if (copyTimer.current !== null) clearTimeout(copyTimer.current);
    };
  }, []);

  const selectTable = useCallback(
    (tableName: string) => {
      setSelectedTable(tableName);
      if (!ready || !service || !database) return;
      setColumnsLoading(true);
      setColumnsError(null);
      invoke<DbColumn[]>("db_table_columns", { id: projectId, service, database, table: tableName })
        .then(setColumns)
        .catch((e) => {
          setColumns([]);
          setColumnsError(String(e));
        })
        .finally(() => setColumnsLoading(false));
    },
    [projectId, service, database, ready],
  );

  const runQuery = useCallback(
    async (queryText: string) => {
      const trimmed = queryText.trim();
      if (!ready || !service || !database || !trimmed) return;
      setQuerying(true);
      setQueryError(null);
      const started = performance.now();
      try {
        const res = await invoke<QueryResult>("db_query", {
          id: projectId,
          service,
          database,
          sql: trimmed,
        });
        setResult(res);
        setHistory((prev) => [
          {
            id: historySeq.current++,
            sql: trimmed,
            elapsed_ms: res.elapsed_ms,
            rowCount: res.rows.length,
            error: null,
            ranAt: Date.now(),
          },
          ...prev.slice(0, 29),
        ]);
      } catch (e) {
        const msg = String(e);
        setQueryError(msg);
        setHistory((prev) => [
          {
            id: historySeq.current++,
            sql: trimmed,
            elapsed_ms: Math.round(performance.now() - started),
            rowCount: 0,
            error: msg,
            ranAt: Date.now(),
          },
          ...prev.slice(0, 29),
        ]);
      } finally {
        setQuerying(false);
      }
    },
    [projectId, service, database, ready],
  );

  const previewTable = useCallback(() => {
    if (!selectedTable || !ready) return;
    const previewSql = `SELECT * FROM ${quoteTable(selectedTable, engine)} LIMIT 50;`;
    setSql(previewSql);
    void runQuery(previewSql);
  }, [selectedTable, engine, ready, runQuery]);

  async function handleCopyCsv() {
    if (!result) return;
    const csv = buildCsv(result.columns, result.rows);
    await navigator.clipboard.writeText(csv);
    setCopiedCsv(true);
    if (copyTimer.current !== null) clearTimeout(copyTimer.current);
    copyTimer.current = window.setTimeout(() => setCopiedCsv(false), 2000);
  }

  async function handleSaveQuery(e: React.FormEvent) {
    e.preventDefault();
    const name = saveName.trim();
    const trimmedSql = sql.trim();
    if (!name || !trimmedSql) return;
    setSavingQuery(true);
    setSavedError(null);
    try {
      const updated = await invoke<SavedQuery[]>("db_save_query", {
        id: projectId,
        queryId: editingQueryId,
        name,
        sql: trimmedSql,
        favorite: saveFavorite,
      });
      setSavedQueries(updated);
      setShowSaveForm(false);
      setSaveName("");
      setSaveFavorite(false);
      setEditingQueryId(null);
    } catch (err) {
      setSavedError(String(err));
    } finally {
      setSavingQuery(false);
    }
  }

  async function toggleFavorite(q: SavedQuery) {
    try {
      const updated = await invoke<SavedQuery[]>("db_save_query", {
        id: projectId,
        queryId: q.id,
        name: q.name,
        sql: q.sql,
        favorite: !q.favorite,
      });
      setSavedQueries(updated);
    } catch (err) {
      setSavedError(String(err));
    }
  }

  async function deleteSavedQuery(queryId: number) {
    try {
      await invoke("db_delete_query", { queryId });
      setSavedQueries((prev) => prev.filter((q) => q.id !== queryId));
      setDeletingQueryId(null);
      if (editingQueryId === queryId) setEditingQueryId(null);
    } catch (err) {
      setSavedError(String(err));
    }
  }

  const filteredTables = useMemo(() => {
    const q = tableFilter.trim().toLowerCase();
    if (!q) return tables;
    return tables.filter((t) => t.name.toLowerCase().includes(q));
  }, [tables, tableFilter]);

  const sortedSavedQueries = useMemo(() => {
    return [...savedQueries].sort((a, b) => {
      if (a.favorite !== b.favorite) return a.favorite ? -1 : 1;
      return b.created_at - a.created_at;
    });
  }, [savedQueries]);

  if (!ready) {
    return (
      <div className="section-block">
        <div className="banner warning">
          <IconAlert size={17} />
          <span className="grow">
            {service
              ? <>{tr.database.startServiceAndSelectDatabaseTo(service)}</>
              : tr.database.selectAndStartDatabaseServiceTo}
          </span>
        </div>
        <div className="empty muted">
          <IconDatabase size={26} />
          <p>{tr.database.sqlExplorerIsWaitingForDatabase}</p>
        </div>
      </div>
    );
  }

  return (
    <div className="db-workbench" style={{ "--db-side": `${sideWidth}px` } as React.CSSProperties}>
      {/* Coluna esquerda: lista de tabelas */}
      <aside ref={sideRef} className="card db-sidebar">
        <div className="row">
          <div className="section-title">
            <IconDatabase size={15} />
            <h2>{tr.database.tables}</h2>
            <span className="section-count">{tables.length}</span>
          </div>
          <button
            className="ghost icon-btn"
            onClick={loadTables}
            disabled={tablesLoading}
            title={tr.database.reloadTables}
            aria-label={tr.database.reloadTables}
          >
            <IconRefresh size={14} />
          </button>
        </div>

        <div className="side-search">
          <IconSearch size={13} />
          <input
            value={tableFilter}
            onChange={(e) => setTableFilter(e.target.value)}
            placeholder={tr.database.filterTables}
            aria-label={tr.database.filterTables2}
          />
        </div>

        {tablesError && (
          <div className="banner danger small">
            <IconAlert size={14} />
            <span className="grow wrap">{tablesError}</span>
          </div>
        )}

        {tablesLoading && <div className="muted small">{tr.database.loadingTables}</div>}

        {!tablesLoading && !tablesError && filteredTables.length === 0 && (
          <div className="muted small">
            {tables.length === 0 ? tr.database.noTablesFoundInThisDatabase : tr.database.noTablesMatchFilter}
          </div>
        )}

        <div className="db-table-list">
          {filteredTables.map((t) => (
            <button
              key={t.name}
              type="button"
              className={"db-table-item" + (selectedTable === t.name ? " active" : "")}
              onClick={() => selectTable(t.name)}
            >
              <span className="mono ellipsis grow">{t.name}</span>
              <span className="muted small mono">
                ~{t.rows_estimate} · {t.size}
              </span>
            </button>
          ))}
        </div>
      </aside>

      <div
        className="db-resizer"
        role="separator"
        aria-orientation="vertical"
        aria-label={tr.database.resizeTheTableList}
        aria-valuemin={SIDE.min}
        aria-valuemax={SIDE.max}
        aria-valuenow={sideWidth}
        tabIndex={0}
        title={tr.database.dragToResizeDoubleClickTo}
        onPointerDown={(e) => {
          e.preventDefault();
          e.currentTarget.setPointerCapture(e.pointerId);
          drag.current = { x: e.clientX, width: sideRef.current?.offsetWidth ?? sideWidth };
        }}
        onPointerMove={(e) => {
          if (drag.current) setSideWidth(clampSide(drag.current.width + e.clientX - drag.current.x));
        }}
        onLostPointerCapture={() => {
          drag.current = null;
        }}
        onDoubleClick={() => setSideWidth(SIDE.initial)}
        onKeyDown={(e) => {
          const step = e.key === "ArrowLeft" ? -20 : e.key === "ArrowRight" ? 20 : 0;
          if (!step) return;
          e.preventDefault();
          setSideWidth((w) => clampSide(w + step));
        }}
      />

      {/* Coluna direita: schema + editor SQL + resultados + queries salvas */}
      <div className="db-main section-block">
        {/* Schema da tabela selecionada */}
        {selectedTable && (
          <section className="card db-schema">
            <div className="row">
              <div className="section-title">
                <IconDatabase size={15} />
                <h2 className="mono">{selectedTable}</h2>
                <span className="section-count">{tr.database.columns(columns.length)}</span>
              </div>
              <button className="start" onClick={previewTable} disabled={querying}>
                <IconPlay size={14} />
                {tr.database.view50Rows}
              </button>
            </div>

            {columnsLoading && <div className="muted small">{tr.database.loadingColumns}</div>}

            {columnsError && (
              <div className="banner danger small">
                <IconAlert size={14} />
                <span className="grow wrap">{columnsError}</span>
              </div>
            )}

            {!columnsLoading && !columnsError && columns.length > 0 && (
              <div className="db-grid-wrap">
                <table>
                  <thead>
                    <tr>
                      <th>{tr.database.column}</th>
                      <th>{tr.common.type}</th>
                      <th>{tr.database.nullability}</th>
                      <th>{tr.common.default2}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {columns.map((c) => (
                      <tr key={c.name}>
                        <td className="mono">
                          <span className="row">
                            <span>{c.name}</span>
                            {c.primary_key && <span className="pill ok-pill">PK</span>}
                          </span>
                        </td>
                        <td className="mono small">{c.data_type}</td>
                        <td>
                          <span className="tag">{c.nullable ? "NULL" : "NOT NULL"}</span>
                        </td>
                        <td className="mono small muted">{c.default_val ?? "—"}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        )}

        {/* Editor SQL */}
        <section className="card db-editor">
          <div className="row">
            <div className="section-title">
              <h2>{tr.database.sqlEditor}</h2>
              <span className="chip mono">
                {service} · {database}
              </span>
            </div>
            <button
              type="button"
              onClick={() => {
                setShowSaveForm((v) => !v);
                if (!showSaveForm && !saveName && selectedTable) {
                  setSaveName(tr.database.query(selectedTable));
                }
              }}
              disabled={!sql.trim()}
            >
              <IconPlus size={14} />
              {tr.database.saveQuery}
            </button>
            <button
              type="button"
              className="primary"
              disabled={querying || !sql.trim()}
              onClick={() => void runQuery(sql)}
            >
              <IconPlay size={14} />
              {querying ? tr.common.running : tr.database.runCtrlEnter}
            </button>
          </div>

          <textarea
            className="mono db-sql"
            rows={5}
            value={sql}
            onChange={(e) => setSql(e.target.value)}
            onKeyDown={(e) => {
              if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
                e.preventDefault();
                if (!querying && sql.trim()) void runQuery(sql);
              }
            }}
            placeholder={`SELECT * FROM ${quoteTable(selectedTable || tr.database.table, engine)} LIMIT 50;`}
            aria-label={tr.database.sqlEditor}
          />

          {showSaveForm && (
            <form
              className="toolbar-card db-save-form"
              onSubmit={handleSaveQuery}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  setShowSaveForm(false);
                }
              }}
            >
              <input
                className="grow"
                autoFocus
                value={saveName}
                onChange={(e) => setSaveName(e.target.value)}
                placeholder={tr.database.queryNameEGActiveUsers}
                aria-label={tr.database.queryName}
              />
              <label className="check">
                <input
                  type="checkbox"
                  checked={saveFavorite}
                  onChange={(e) => setSaveFavorite(e.target.checked)}
                />
                {tr.database.favorite}
              </label>
              <button type="submit" className="start" disabled={savingQuery || !saveName.trim()}>
                <IconCheck size={14} />
                {savingQuery ? tr.common.saving : editingQueryId ? tr.common.refresh : tr.common.save}
              </button>
              <button
                type="button"
                className="ghost"
                onClick={() => {
                  setShowSaveForm(false);
                  setEditingQueryId(null);
                }}
              >
                <IconX size={14} />
                {tr.common.cancel}
              </button>
            </form>
          )}
        </section>

        {/* Resultados da query */}
        {(queryError || result) && (
          <section className="card db-results">
            {queryError && (
              <div className="banner danger" role="alert">
                <IconAlert size={16} />
                <pre className="grow">{queryError}</pre>
              </div>
            )}

            {result && (
              <>
                <div className="row">
                  <span className="pill ok-pill mono">
                    <IconClock size={12} />
                    {result.elapsed_ms} ms
                  </span>
                  <span className="tag mono">
                    {result.rows.length} {result.rows.length === 1 ? tr.common.row : tr.common.rows}
                  </span>
                  {result.truncated && <span className="pill stale">{tr.database.truncatedAt200Rows}</span>}
                  <span className="grow" />
                  {result.columns.length > 0 && (
                    <button type="button" onClick={() => void handleCopyCsv()}>
                      {copiedCsv ? <IconCheck size={14} /> : <IconCopy size={14} />}
                      {copiedCsv ? tr.database.csvCopied : tr.database.copyCsv}
                    </button>
                  )}
                </div>

                {result.columns.length === 0 ? (
                  <div className="muted small">{tr.database.commandCompletedNoColumnsReturned}</div>
                ) : (
                  <div className="db-grid-wrap">
                    <table>
                      <thead>
                        <tr>
                          {result.columns.map((col, idx) => (
                            <th key={`${col}-${idx}`} className="mono">
                              {col}
                            </th>
                          ))}
                        </tr>
                      </thead>
                      <tbody>
                        {result.rows.length === 0 ? (
                          <tr>
                            <td colSpan={result.columns.length} className="muted small">
                              {tr.database.noRowsReturned}
                            </td>
                          </tr>
                        ) : (
                          result.rows.map((row, rIdx) => (
                            <tr key={rIdx}>
                              {result.columns.map((_, cIdx) => (
                                <td key={cIdx} className="mono small">
                                  {row[cIdx] ?? ""}
                                </td>
                              ))}
                            </tr>
                          ))
                        )}
                      </tbody>
                    </table>
                  </div>
                )}
              </>
            )}
          </section>
        )}

        {/* Queries salvas e Histórico da sessão */}
        <section className="card db-queries">
          <div className="row">
            <div className="row" role="tablist" aria-label={tr.database.queries}>
              <button
                type="button"
                role="tab"
                aria-selected={queriesView === "saved"}
                className={"pick" + (queriesView === "saved" ? " active" : "")}
                onClick={() => setQueriesView("saved")}
              >
                {tr.database.savedQueries(savedQueries.length)}
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={queriesView === "history"}
                className={"pick" + (queriesView === "history" ? " active" : "")}
                onClick={() => setQueriesView("history")}
              >
                {tr.database.sessionHistory(history.length)}
              </button>
            </div>
            <span className="grow" />
            {queriesView === "history" && history.length > 0 && (
              <button type="button" className="ghost small" onClick={() => setHistory([])}>
                {tr.common.clearHistory}
              </button>
            )}
          </div>

          {savedError && (
            <div className="banner danger small">
              <IconAlert size={14} />
              <span className="grow">{savedError}</span>
            </div>
          )}

          {queriesView === "saved" ? (
            sortedSavedQueries.length === 0 ? (
              <div className="muted small">{tr.database.noSavedQueriesYetWriteOne}</div>
            ) : (
              <div className="list">
                {sortedSavedQueries.map((q) => (
                  <div key={q.id} className="service">
                    <button
                      type="button"
                      className="ghost icon-btn"
                      onClick={() => void toggleFavorite(q)}
                      title={q.favorite ? tr.database.removeFromFavorites : tr.database.markAsFavorite}
                      aria-label={q.favorite ? tr.database.removeFromFavorites : tr.database.markAsFavorite}
                    >
                      <span className={q.favorite ? "ok" : "muted"}>{q.favorite ? "★" : "☆"}</span>
                    </button>
                    <div className="grow">
                      <div className="row">
                        <strong>{q.name}</strong>
                      </div>
                      <div className="muted small mono ellipsis">{q.sql}</div>
                    </div>
                    <button
                      type="button"
                      onClick={() => {
                        setSql(q.sql);
                        setEditingQueryId(q.id);
                        setSaveName(q.name);
                        setSaveFavorite(q.favorite);
                      }}
                    >
                      {tr.common.load}
                    </button>
                    {deletingQueryId === q.id ? (
                      <>
                        <button type="button" className="stop" onClick={() => void deleteSavedQuery(q.id)}>
                          {tr.common.confirm}
                        </button>
                        <button type="button" onClick={() => setDeletingQueryId(null)}>
                          {tr.common.cancel}
                        </button>
                      </>
                    ) : (
                      <button
                        type="button"
                        className="ghost icon-btn"
                        aria-label={tr.database.deleteQuery(q.name)}
                        onClick={() => setDeletingQueryId(q.id)}
                      >
                        <IconTrash size={14} />
                      </button>
                    )}
                  </div>
                ))}
              </div>
            )
          ) : history.length === 0 ? (
            <div className="muted small">{tr.database.noQueriesRunInThisSession}</div>
          ) : (
            <div className="list">
              {history.map((h) => (
                <div key={h.id} className="service">
                  <div className="grow">
                    <div className="row">
                      <span className="muted small mono">{formatTime(h.ranAt)}</span>
                      <span className={h.error ? "pill stale mono" : "pill ok-pill mono"}>
                        {h.error ? tr.common.error : tr.database.rowsMs(h.rowCount, h.elapsed_ms)}
                      </span>
                    </div>
                    <div className="mono small ellipsis">{h.sql}</div>
                    {h.error && <div className="error small ellipsis">{h.error}</div>}
                  </div>
                  <button type="button" onClick={() => setSql(h.sql)}>
                    {tr.common.load}
                  </button>
                  <button type="button" className="start" onClick={() => void runQuery(h.sql)} disabled={querying}>
                    <IconPlay size={13} />
                    {tr.common.run2}
                  </button>
                </div>
              ))}
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
