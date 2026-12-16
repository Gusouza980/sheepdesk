import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useState } from "react";
import {
  IconAlert,
  IconBox,
  IconCheck,
  IconExternalLink,
  IconRefresh,
  IconSearch,
  IconTerminal,
  IconX,
} from "./Icons";

export type AuditVuln = {
  package: string;
  severity: string;
  title: string;
  url: string | null;
  fix_available: boolean;
};

export type AuditReport = {
  ecosystem: string;
  total: number;
  critical: number;
  high: number;
  moderate: number;
  low: number;
  fix_command: string | null;
  items: AuditVuln[];
  error: string | null;
};

type SeverityKey = "critical" | "high" | "moderate" | "low";

const SEVERITY_META: Record<SeverityKey, { label: string; cls: string }> = {
  critical: { label: "Crítica", cls: "urgente" },
  high: { label: "Alta", cls: "alto" },
  moderate: { label: "Média", cls: "medio" },
  low: { label: "Baixa", cls: "baixo" },
};

function normalizeSeverity(severity: string): SeverityKey | null {
  const s = severity.trim().toLowerCase();
  if (s === "critical" || s === "critica" || s === "urgente") return "critical";
  if (s === "high" || s === "alto" || s === "alta") return "high";
  if (s === "moderate" || s === "medium" || s === "medio" || s === "média") return "moderate";
  if (s === "low" || s === "baixo" || s === "baixa" || s === "info") return "low";
  return null;
}

export default function AuditModal({
  projectId,
  projectName,
  close,
  onFixCommand,
}: {
  projectId: number;
  projectName: string;
  close: () => void;
  onFixCommand: (command: string) => void;
}) {
  const [reports, setReports] = useState<AuditReport[] | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [query, setQuery] = useState("");
  const [hiddenLevels, setHiddenLevels] = useState<Set<SeverityKey>>(new Set());

  const runAudit = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const data = await invoke<AuditReport[]>("audit_dependencies", { id: projectId });
      setReports(data);
    } catch (e) {
      setError(String(e));
    }
    setLoading(false);
  }, [projectId]);

  useEffect(() => {
    runAudit();
  }, [runAudit]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [close]);

  function toggleLevel(level: SeverityKey) {
    setHiddenLevels((prev) => {
      const next = new Set(prev);
      if (!next.delete(level)) next.add(level);
      return next;
    });
  }

  const normalizedQuery = query.trim().toLowerCase();

  return (
    <div className="overlay" onClick={(e) => e.target === e.currentTarget && close()}>
      <div
        className="modal wide"
        role="dialog"
        aria-label={`Auditoria de dependências de ${projectName}`}
        onKeyDown={(e) => e.key === "Escape" && close()}
      >
        <div className="row">
          <IconBox size={18} className="ok" />
          <div className="grow">
            <h2>Auditoria de dependências</h2>
            <div className="muted small">{projectName}</div>
          </div>
          <button type="button" disabled={loading} onClick={runAudit}>
            <IconRefresh size={14} />
            {loading ? "Auditando..." : "Auditar novamente"}
          </button>
          <button type="button" className="ghost" aria-label="Fechar" onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        {error && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <span className="grow wrap">{error}</span>
          </div>
        )}

        {loading && !reports && (
          <div className="row muted small">
            <span className="spinner" />
            Analisando dependências do projeto...
          </div>
        )}

        {reports && reports.length === 0 && (
          <div className="empty">
            <p className="muted small">Nenhum ecossistema de dependências compatível foi detectado neste projeto.</p>
          </div>
        )}

        {reports && reports.length > 0 && (
          <>
            <div className="row">
              <div className="side-search grow" style={{ marginBottom: 0 }}>
                <IconSearch size={14} />
                <input
                  aria-label="Filtrar vulnerabilidades por pacote ou título"
                  placeholder="Filtrar por pacote ou descrição..."
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                />
              </div>
              {(query || hiddenLevels.size > 0) && (
                <button
                  type="button"
                  className="ghost small"
                  onClick={() => {
                    setQuery("");
                    setHiddenLevels(new Set());
                  }}
                >
                  Limpar filtros
                </button>
              )}
            </div>

            <div className="stack audit-reports" style={{ maxHeight: "62vh", overflow: "auto", marginTop: 0 }}>
              {reports.map((report) => {
                const summaryCards: { key: SeverityKey; label: string; count: number }[] = [
                  { key: "critical", label: "Críticas", count: report.critical },
                  { key: "high", label: "Altas", count: report.high },
                  { key: "moderate", label: "Médias", count: report.moderate },
                  { key: "low", label: "Baixas", count: report.low },
                ];

                const filteredItems = report.items.filter((item) => {
                  const sevKey = normalizeSeverity(item.severity);
                  if (sevKey && hiddenLevels.has(sevKey)) return false;
                  if (!normalizedQuery) return true;
                  return (
                    item.package.toLowerCase().includes(normalizedQuery) ||
                    item.title.toLowerCase().includes(normalizedQuery)
                  );
                });

                return (
                  <section key={report.ecosystem} className="panel audit-report">
                    <div className="panel-head">
                      <div className="row">
                        <span className="tag mono">{report.ecosystem}</span>
                        <span className={"pill " + (report.total > 0 ? "err-pill" : "ok-pill")}>
                          Total: {report.total}
                        </span>
                      </div>
                      {report.fix_command && report.total > 0 && (
                        <button
                          type="button"
                          className="primary"
                          onClick={() => {
                            onFixCommand(report.fix_command!);
                            close();
                          }}
                        >
                          <IconTerminal size={14} />
                          {`Executar ${report.fix_command} no terminal`}
                        </button>
                      )}
                    </div>

                    {report.error && (
                      <div className="banner danger" role="alert">
                        <IconAlert size={16} />
                        <span className="grow wrap">{report.error}</span>
                      </div>
                    )}

                    <div className="severity-cards">
                      {summaryCards.map((c) => {
                        const meta = SEVERITY_META[c.key];
                        const hidden = hiddenLevels.has(c.key);
                        return (
                          <button
                            key={c.key}
                            type="button"
                            className={
                              "severity-card " +
                              meta.cls +
                              (hidden ? " hidden-level" : "") +
                              (c.count === 0 ? " zero" : "")
                            }
                            aria-pressed={!hidden}
                            title={hidden ? `Mostrar ${c.label.toLowerCase()}` : `Ocultar ${c.label.toLowerCase()}`}
                            onClick={() => toggleLevel(c.key)}
                          >
                            <b>{c.count}</b>
                            <span>{c.label}</span>
                          </button>
                        );
                      })}
                    </div>

                    {!report.error && report.total === 0 && (
                      <div className="banner success">
                        <IconCheck size={16} />
                        <span className="grow">Nenhuma vulnerabilidade encontrada em {report.ecosystem}.</span>
                      </div>
                    )}

                    {report.items.length > 0 && (
                      <div className="stack audit-list" style={{ marginTop: 2 }}>
                        {filteredItems.length === 0 ? (
                          <div className="muted small">Nenhuma vulnerabilidade corresponde aos filtros atuais.</div>
                        ) : (
                          filteredItems.map((item, idx) => {
                            const sevKey = normalizeSeverity(item.severity);
                            const meta = sevKey ? SEVERITY_META[sevKey] : null;
                            const safeUrl = item.url && /^https?:\/\//i.test(item.url) ? item.url : null;
                            return (
                              <div key={`${item.package}-${idx}`} className="command-row">
                                <div className="grow">
                                  <div className="row">
                                    <span className={"pill " + (meta ? `sev ${meta.cls}` : "")}>
                                      {meta ? meta.label : item.severity}
                                    </span>
                                    <strong className="mono">{item.package}</strong>
                                    {item.fix_available && <span className="pill ok-pill">Correção disponível</span>}
                                  </div>
                                  <div className="small muted wrap" style={{ marginTop: 4 }}>
                                    {item.title}
                                  </div>
                                </div>
                                {safeUrl && (
                                  <button
                                    type="button"
                                    className="ghost small"
                                    title="Abrir aviso no navegador"
                                    onClick={() => openUrl(safeUrl)}
                                  >
                                    <IconExternalLink size={13} />
                                    Advisory
                                  </button>
                                )}
                              </div>
                            );
                          })
                        )}
                      </div>
                    )}
                  </section>
                );
              })}
            </div>
          </>
        )}

        <div className="row end">
          <button type="button" onClick={close}>
            Fechar
          </button>
        </div>
      </div>
    </div>
  );
}
