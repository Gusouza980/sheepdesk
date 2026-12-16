import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import type { Project } from "./api";
import {
  IconAlert,
  IconColumns,
  IconDatabase,
  IconEnv,
  IconEye,
  IconEyeOff,
  IconRefresh,
  IconX,
} from "./Icons";

type DbService = { service: string; engine: string };
type Databases = { names: string[]; default: string; console: string };
type EnvFile = { path: string; exists: boolean; example: string | null };
type EnvDiffEntry = { key: string; current: string | null; example: string | null; status: string };

type ColumnDiff = {
  name: string;
  status: string;
  left_type: string | null;
  right_type: string | null;
  left_nullable: boolean | null;
  right_nullable: boolean | null;
  left_pk: boolean | null;
  right_pk: boolean | null;
};

type TableSchemaDiff = {
  table: string;
  status: string;
  columns: ColumnDiff[];
};

type SchemaDiffResult = {
  tables: TableSchemaDiff[];
  summary_same: number;
  summary_changed: number;
  summary_only_left: number;
  summary_only_right: number;
};

type Props = {
  projects: Project[];
  currentProjectId: number | null;
  onClose: () => void;
};

function maskSecret(val: string | null): string {
  if (val == null) return "—";
  if (val.length === 0) return "(vazio)";
  return "••••••••";
}

function useDbTarget(projectId: number | null) {
  const [services, setServices] = useState<DbService[]>([]);
  const [service, setService] = useState("");
  const [databases, setDatabases] = useState<string[]>([]);
  const [database, setDatabase] = useState("");

  useEffect(() => {
    if (projectId == null) {
      setServices([]);
      setService("");
      setDatabases([]);
      setDatabase("");
      return;
    }
    let cancel = false;
    invoke<DbService[]>("db_services", { id: projectId })
      .then((list) => {
        if (cancel) return;
        setServices(list);
        setService(list[0]?.service ?? "");
      })
      .catch(() => {
        if (!cancel) {
          setServices([]);
          setService("");
        }
      });
    return () => {
      cancel = true;
    };
  }, [projectId]);

  useEffect(() => {
    if (projectId == null || !service) {
      setDatabases([]);
      setDatabase("");
      return;
    }
    let cancel = false;
    invoke<Databases>("db_databases", { id: projectId, service })
      .then((res) => {
        if (cancel) return;
        setDatabases(res.names);
        setDatabase(res.default || res.names[0] || "");
      })
      .catch(() => {
        if (!cancel) {
          setDatabases([]);
          setDatabase("");
        }
      });
    return () => {
      cancel = true;
    };
  }, [projectId, service]);

  return { services, service, setService, databases, database, setDatabase };
}

function useEnvTarget(projectId: number | null) {
  const [files, setFiles] = useState<EnvFile[]>([]);
  const [file, setFile] = useState("");

  useEffect(() => {
    if (projectId == null) {
      setFiles([]);
      setFile("");
      return;
    }
    let cancel = false;
    invoke<EnvFile[]>("env_files", { id: projectId })
      .then((list) => {
        if (cancel) return;
        const existing = list.filter((f) => f.exists);
        setFiles(existing);
        setFile(existing[0]?.path ?? ".env");
      })
      .catch(() => {
        if (!cancel) {
          setFiles([]);
          setFile("");
        }
      });
    return () => {
      cancel = true;
    };
  }, [projectId]);

  return { files, file, setFile };
}

export default function CompareModal({ projects, currentProjectId, onClose }: Props) {
  const [mode, setMode] = useState<"schema" | "env">("schema");
  const defaultLeft = currentProjectId ?? projects[0]?.id ?? null;
  const defaultRight = projects.find((p) => p.id !== defaultLeft)?.id ?? defaultLeft;

  const [leftProj, setLeftProj] = useState<number | null>(defaultLeft);
  const [rightProj, setRightProj] = useState<number | null>(defaultRight);

  const leftDb = useDbTarget(leftProj);
  const rightDb = useDbTarget(rightProj);
  const leftEnv = useEnvTarget(leftProj);
  const rightEnv = useEnvTarget(rightProj);

  const [onlyDiffs, setOnlyDiffs] = useState(true);
  const [revealValues, setRevealValues] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [schemaResult, setSchemaResult] = useState<SchemaDiffResult | null>(null);
  const [envResult, setEnvResult] = useState<EnvDiffEntry[] | null>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  async function runCompare() {
    setError("");
    setBusy(true);
    try {
      if (mode === "schema") {
        if (leftProj == null || rightProj == null || !leftDb.service || !rightDb.service || !leftDb.database || !rightDb.database) {
          throw new Error("Selecione projeto, serviço e banco nos dois lados.");
        }
        const res = await invoke<SchemaDiffResult>("db_schema_diff", {
          leftProjectId: leftProj,
          leftService: leftDb.service,
          leftDatabase: leftDb.database,
          rightProjectId: rightProj,
          rightService: rightDb.service,
          rightDatabase: rightDb.database,
        });
        setSchemaResult(res);
      } else {
        if (leftProj == null || rightProj == null || !leftEnv.file || !rightEnv.file) {
          throw new Error("Selecione projeto e arquivo .env nos dois lados.");
        }
        const res = await invoke<EnvDiffEntry[]>("env_diff_projects", {
          leftProjectId: leftProj,
          leftFile: leftEnv.file,
          rightProjectId: rightProj,
          rightFile: rightEnv.file,
        });
        setEnvResult(res);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  const visibleTables = (schemaResult?.tables ?? []).filter((t) => !onlyDiffs || t.status !== "same");
  const visibleEnv = (envResult ?? []).filter((e) => !onlyDiffs || e.status !== "same");

  return (
    <div className="backdrop" onClick={onClose}>
      <div className="dialog compare-dialog" onClick={(e) => e.stopPropagation()}>
        <header>
          <IconColumns size={16} className="accent" />
          <h3>Comparador Visual entre Projetos</h3>
          <div className="seg" style={{ marginLeft: 8 }}>
            <button type="button" className={mode === "schema" ? "on" : ""} onClick={() => setMode("schema")}>
              <IconDatabase size={13} /> Schema (DB)
            </button>
            <button type="button" className={mode === "env" ? "on" : ""} onClick={() => setMode("env")}>
              <IconEnv size={13} /> Arquivos .env
            </button>
          </div>
          <button type="button" className="ghost icon-btn" aria-label="Fechar" onClick={onClose}>
            <IconX size={15} />
          </button>
        </header>

        <div className="dialog-body stack">
          <div className="arena-compare-grid">
            <div className="card">
              <strong className="small">Base (Esquerda)</strong>
              <label className="small muted">Projeto</label>
              <select value={leftProj ?? ""} onChange={(e) => setLeftProj(Number(e.target.value))}>
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>{p.name} ({p.workspace})</option>
                ))}
              </select>
              {mode === "schema" ? (
                <>
                  <label className="small muted">Serviço</label>
                  <select value={leftDb.service} onChange={(e) => leftDb.setService(e.target.value)}>
                    {leftDb.services.length === 0 && <option value="">Nenhum banco detectado</option>}
                    {leftDb.services.map((s) => (
                      <option key={s.service} value={s.service}>{s.service} ({s.engine})</option>
                    ))}
                  </select>
                  <label className="small muted">Banco</label>
                  <select value={leftDb.database} onChange={(e) => leftDb.setDatabase(e.target.value)}>
                    {leftDb.databases.length === 0 && <option value="">—</option>}
                    {leftDb.databases.map((d) => (
                      <option key={d} value={d}>{d}</option>
                    ))}
                  </select>
                </>
              ) : (
                <>
                  <label className="small muted">Arquivo .env</label>
                  <select value={leftEnv.file} onChange={(e) => leftEnv.setFile(e.target.value)}>
                    {leftEnv.files.length === 0 && <option value=".env">.env</option>}
                    {leftEnv.files.map((f) => (
                      <option key={f.path} value={f.path}>{f.path}</option>
                    ))}
                  </select>
                </>
              )}
            </div>

            <div className="card">
              <strong className="small">Alvo (Direita)</strong>
              <label className="small muted">Projeto</label>
              <select value={rightProj ?? ""} onChange={(e) => setRightProj(Number(e.target.value))}>
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>{p.name} ({p.workspace})</option>
                ))}
              </select>
              {mode === "schema" ? (
                <>
                  <label className="small muted">Serviço</label>
                  <select value={rightDb.service} onChange={(e) => rightDb.setService(e.target.value)}>
                    {rightDb.services.length === 0 && <option value="">Nenhum banco detectado</option>}
                    {rightDb.services.map((s) => (
                      <option key={s.service} value={s.service}>{s.service} ({s.engine})</option>
                    ))}
                  </select>
                  <label className="small muted">Banco</label>
                  <select value={rightDb.database} onChange={(e) => rightDb.setDatabase(e.target.value)}>
                    {rightDb.databases.length === 0 && <option value="">—</option>}
                    {rightDb.databases.map((d) => (
                      <option key={d} value={d}>{d}</option>
                    ))}
                  </select>
                </>
              ) : (
                <>
                  <label className="small muted">Arquivo .env</label>
                  <select value={rightEnv.file} onChange={(e) => rightEnv.setFile(e.target.value)}>
                    {rightEnv.files.length === 0 && <option value=".env">.env</option>}
                    {rightEnv.files.map((f) => (
                      <option key={f.path} value={f.path}>{f.path}</option>
                    ))}
                  </select>
                </>
              )}
            </div>
          </div>

          <div className="row between wrap">
            <div className="row">
              <label className="check small">
                <input type="checkbox" checked={onlyDiffs} onChange={(e) => setOnlyDiffs(e.target.checked)} />
                Somente diferenças
              </label>
              {mode === "env" && (
                <button type="button" className="ghost small" onClick={() => setRevealValues((v) => !v)}>
                  {revealValues ? <IconEyeOff size={13} /> : <IconEye size={13} />}
                  {revealValues ? "Ocultar valores" : "Revelar valores"}
                </button>
              )}
            </div>
            <button type="button" className="primary" disabled={busy || projects.length === 0} onClick={runCompare}>
              <IconRefresh size={14} className={busy ? "spin" : ""} />
              {busy ? "Comparando..." : "Comparar agora"}
            </button>
          </div>

          {error && (
            <div className="banner danger small">
              <IconAlert size={14} />
              <span className="grow wrap">{error}</span>
            </div>
          )}

          {mode === "schema" && schemaResult && (
            <div className="stack">
              <div className="row chips">
                <span className="chip">Iguais: <strong className="mono ok">{schemaResult.summary_same}</strong></span>
                <span className="chip">Alteradas: <strong className="mono warn">{schemaResult.summary_changed}</strong></span>
                <span className="chip">Só Esquerda: <strong className="mono">{schemaResult.summary_only_left}</strong></span>
                <span className="chip">Só Direita: <strong className="mono">{schemaResult.summary_only_right}</strong></span>
              </div>
              {visibleTables.length === 0 ? (
                <p className="muted small">Nenhuma diferença de schema encontrada.</p>
              ) : (
                <div className="compare-list">
                  {visibleTables.map((t) => (
                    <div key={t.table} className="card">
                      <div className="row between">
                        <strong className="mono">{t.table}</strong>
                        <span className={`diff-badge diff-${t.status}`}>{t.status}</span>
                      </div>
                      <table className="compare-table">
                        <thead>
                          <tr>
                            <th>Coluna</th>
                            <th>Esquerda</th>
                            <th>Direita</th>
                            <th>Status</th>
                          </tr>
                        </thead>
                        <tbody>
                          {t.columns
                            .filter((c) => !onlyDiffs || c.status !== "same")
                            .map((c) => (
                              <tr key={c.name}>
                                <td className="mono">{c.name}</td>
                                <td className="mono small">
                                  {c.left_type ? `${c.left_type}${c.left_nullable ? " NULL" : " NOT NULL"}${c.left_pk ? " PK" : ""}` : "—"}
                                </td>
                                <td className="mono small">
                                  {c.right_type ? `${c.right_type}${c.right_nullable ? " NULL" : " NOT NULL"}${c.right_pk ? " PK" : ""}` : "—"}
                                </td>
                                <td><span className={`diff-badge diff-${c.status}`}>{c.status}</span></td>
                              </tr>
                            ))}
                        </tbody>
                      </table>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}

          {mode === "env" && envResult && (
            <div className="stack">
              {visibleEnv.length === 0 ? (
                <p className="muted small">Os arquivos .env selecionados têm as mesmas chaves e valores.</p>
              ) : (
                <table className="compare-table">
                  <thead>
                    <tr>
                      <th>Chave</th>
                      <th>Esquerda</th>
                      <th>Direita</th>
                      <th>Status</th>
                    </tr>
                  </thead>
                  <tbody>
                    {visibleEnv.map((entry) => (
                      <tr key={entry.key}>
                        <td className="mono">{entry.key}</td>
                        <td className="mono small">{revealValues ? (entry.current ?? "—") : maskSecret(entry.current)}</td>
                        <td className="mono small">{revealValues ? (entry.example ?? "—") : maskSecret(entry.example)}</td>
                        <td><span className={`diff-badge diff-${entry.status}`}>{entry.status}</span></td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
