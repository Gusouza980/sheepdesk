// Aba de Execução de Testes: detecção de frameworks, execução completa ou só alterados no Git, casos e explicação com IA.
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useState } from "react";
import { Project } from "./api";
import {
  IconAlert,
  IconBox,
  IconCheck,
  IconChevronRight,
  IconClock,
  IconCopy,
  IconPlay,
  IconRefresh,
  IconSearch,
  IconSparkles,
  IconTerminal,
  IconX,
  IconZap,
} from "./Icons";
import Markdown from "./Markdown";

export type TestFramework = {
  id: string;
  label: string;
  runner: string;
  command: string;
  via_container: boolean;
};

export type TestCaseResult = {
  name: string;
  status: "passed" | "failed" | "skipped" | string;
  duration_ms: number | null;
  message: string | null;
};

export type TestRunOutput = {
  framework: string;
  command: string;
  passed: number;
  failed: number;
  skipped: number;
  duration_ms: number;
  exit_code: number;
  ok: boolean;
  output: string;
  cases: TestCaseResult[];
  changed_only: boolean;
};

type Props = {
  project: Project;
  openSettings: () => void;
};

type CaseStatusFilter = "all" | "passed" | "failed" | "skipped";

function formatDurationMs(ms: number | null): string {
  if (ms === null || Number.isNaN(ms)) return "—";
  if (ms < 1000) return `${Math.round(ms)} ms`;
  const seconds = ms / 1000;
  if (seconds < 60) return `${seconds.toFixed(2).replace(".", ",")} s`;
  const mins = Math.floor(seconds / 60);
  const rem = (seconds % 60).toFixed(1).replace(".", ",");
  return `${mins}min ${rem}s`;
}

function normalizeStatus(status: string): "passed" | "failed" | "skipped" {
  const s = status.toLowerCase();
  if (s === "passed" || s === "ok" || s === "success") return "passed";
  if (s === "failed" || s === "fail" || s === "error") return "failed";
  return "skipped";
}

function statusLabel(status: string): string {
  const norm = normalizeStatus(status);
  if (norm === "passed") return "Passou";
  if (norm === "failed") return "Falhou";
  return "Ignorado";
}

function isAiConfigError(message: string): boolean {
  return /chave|key|api[_ -]?key|provedor|provider|configur|token|auth|login|modelo|model|ia\b/i.test(message);
}

export default function TestRunnerTab({ project, openSettings }: Props) {
  const [frameworks, setFrameworks] = useState<TestFramework[]>([]);
  const [loadingFrameworks, setLoadingFrameworks] = useState(true);
  const [frameworkError, setFrameworkError] = useState("");
  const [selectedFrameworkId, setSelectedFrameworkId] = useState("");

  const [filterText, setFilterText] = useState("");
  const [running, setRunning] = useState(false);
  const [runningMode, setRunningMode] = useState<"full" | "changed" | null>(null);
  const [runError, setRunError] = useState("");
  const [result, setResult] = useState<TestRunOutput | null>(null);

  const [caseQuery, setCaseQuery] = useState("");
  const [caseStatusFilter, setCaseStatusFilter] = useState<CaseStatusFilter>("all");
  const [expandedCases, setExpandedCases] = useState<Record<number, boolean>>({});
  const [consoleOpen, setConsoleOpen] = useState(false);
  const [copiedOutput, setCopiedOutput] = useState(false);

  const [aiLoading, setAiLoading] = useState(false);
  const [aiExplanation, setAiExplanation] = useState("");
  const [aiError, setAiError] = useState("");
  const [copiedAi, setCopiedAi] = useState(false);

  const loadFrameworks = useCallback(async () => {
    setLoadingFrameworks(true);
    setFrameworkError("");
    try {
      const detected = await invoke<TestFramework[]>("test_frameworks", { id: project.id });
      setFrameworks(detected);
      setSelectedFrameworkId((prev) =>
        detected.some((fw) => fw.id === prev) ? prev : (detected[0]?.id ?? ""),
      );
    } catch (e) {
      setFrameworks([]);
      setSelectedFrameworkId("");
      setFrameworkError(String(e));
    }
    setLoadingFrameworks(false);
  }, [project.id]);

  useEffect(() => {
    setResult(null);
    setRunError("");
    setAiExplanation("");
    setAiError("");
    setCaseQuery("");
    setCaseStatusFilter("all");
    setExpandedCases({});
    setConsoleOpen(false);
    void loadFrameworks();
  }, [project.id, loadFrameworks]);

  const selectedFramework = useMemo(
    () => frameworks.find((fw) => fw.id === selectedFrameworkId) ?? frameworks[0] ?? null,
    [frameworks, selectedFrameworkId],
  );

  async function runTests(changedOnly: boolean) {
    if (!selectedFramework || running) return;
    setRunning(true);
    setRunningMode(changedOnly ? "changed" : "full");
    setRunError("");
    setAiExplanation("");
    setAiError("");
    setExpandedCases({});
    try {
      const output = await invoke<TestRunOutput>("run_project_tests", {
        id: project.id,
        framework: selectedFramework.id,
        filter: filterText.trim() ? filterText.trim() : null,
        changedOnly,
      });
      setResult(output);
      // Abre automaticamente o console quando não há casos estruturados parseados ou quando falhou sem casos.
      setConsoleOpen(output.cases.length === 0);
    } catch (e) {
      setRunError(String(e));
    }
    setRunning(false);
    setRunningMode(null);
  }

  async function explainFailure() {
    if (!result || aiLoading) return;
    setAiLoading(true);
    setAiError("");
    try {
      const explanation = await invoke<string>("ai_explain_test_failure", {
        id: project.id,
        framework: result.framework,
        command: result.command,
        output: result.output,
      });
      setAiExplanation(explanation);
    } catch (e) {
      setAiError(String(e));
    }
    setAiLoading(false);
  }

  async function copyText(text: string, which: "output" | "ai") {
    try {
      await navigator.clipboard.writeText(text);
      if (which === "output") {
        setCopiedOutput(true);
        window.setTimeout(() => setCopiedOutput(false), 1800);
      } else {
        setCopiedAi(true);
        window.setTimeout(() => setCopiedAi(false), 1800);
      }
    } catch {
      // Clipboard indisponível no ambiente
    }
  }

  const filteredCases = useMemo(() => {
    if (!result) return [];
    const q = caseQuery.trim().toLowerCase();
    return result.cases
      .map((item, idx) => ({ item, idx }))
      .filter(({ item }) => {
        const norm = normalizeStatus(item.status);
        if (caseStatusFilter !== "all" && norm !== caseStatusFilter) return false;
        if (!q) return true;
        return (
          item.name.toLowerCase().includes(q) ||
          (item.message ? item.message.toLowerCase().includes(q) : false)
        );
      });
  }, [result, caseQuery, caseStatusFilter]);

  const caseCounts = useMemo(() => {
    if (!result) return { total: 0, passed: 0, failed: 0, skipped: 0 };
    let passed = 0;
    let failed = 0;
    let skipped = 0;
    for (const c of result.cases) {
      const norm = normalizeStatus(c.status);
      if (norm === "passed") passed++;
      else if (norm === "failed") failed++;
      else skipped++;
    }
    return { total: result.cases.length, passed, failed, skipped };
  }, [result]);

  const hasFailures = Boolean(result && (!result.ok || result.failed > 0));

  function toggleCaseMessage(index: number, isFailed: boolean) {
    setExpandedCases((prev) => {
      const current = prev[index] ?? isFailed;
      return { ...prev, [index]: !current };
    });
  }

  return (
    <section className="test-runner-tab">
      {/* Seletor de framework */}
      <div className="toolbar-card test-fw-bar">
        <div className="row wrap grow">
          <span className="small muted">Framework:</span>
          {loadingFrameworks ? (
            <span className="small muted">Detectando suítes de teste...</span>
          ) : frameworks.length > 0 ? (
            <div className="row wrap chips">
              {frameworks.map((fw) => {
                const active = selectedFramework?.id === fw.id;
                return (
                  <button
                    key={fw.id}
                    type="button"
                    className={`chip test-fw-chip${active ? " active" : ""}`}
                    onClick={() => setSelectedFrameworkId(fw.id)}
                    title={fw.command}
                    disabled={running}
                  >
                    <span>{fw.label}</span>
                    {fw.via_container && (
                      <span className="pill ok-pill" title="Executa dentro do container Docker / Sail">
                        <IconBox size={11} />
                        Container
                      </span>
                    )}
                  </button>
                );
              })}
            </div>
          ) : (
            <span className="small muted">Nenhum framework detectado</span>
          )}
        </div>
        <button
          type="button"
          className="ghost"
          onClick={() => void loadFrameworks()}
          disabled={loadingFrameworks || running}
          title="Detectar frameworks novamente"
        >
          <IconRefresh size={14} />
          Redetectar
        </button>
      </div>

      {frameworkError && (
        <div className="banner danger" role="alert">
          <IconAlert size={16} />
          <pre className="grow">{frameworkError}</pre>
        </div>
      )}

      {!loadingFrameworks && frameworks.length === 0 && !frameworkError && (
        <div className="empty">
          <IconTerminal size={24} className="muted" />
          <p>Nenhum framework de testes foi detectado em {project.name}.</p>
          <p className="small muted">
            Verifique se o projeto possui PHPUnit, Pest, Vitest, Jest, Playwright, Pytest, Cargo ou Go test configurado.
          </p>
          <button type="button" onClick={() => void loadFrameworks()}>
            <IconRefresh size={14} />
            Detectar novamente
          </button>
        </div>
      )}

      {selectedFramework && (
        <>
          {/* Barra de filtro e execução */}
          <div className="toolbar-card test-controls-bar">
            <div className="row wrap grow">
              <div className="row grow test-filter-input">
                <IconSearch size={14} className="muted" />
                <input
                  type="text"
                  className="grow"
                  value={filterText}
                  onChange={(e) => setFilterText(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !running) {
                      void runTests(false);
                    }
                  }}
                  disabled={running}
                  aria-label="Filtrar por arquivo ou nome do teste"
                  placeholder="Filtrar por arquivo ou nome do teste (opcional)..."
                />
                {filterText && (
                  <button
                    type="button"
                    className="ghost icon-btn"
                    onClick={() => setFilterText("")}
                    disabled={running}
                    aria-label="Limpar filtro"
                  >
                    <IconX size={13} />
                  </button>
                )}
              </div>

              <button
                type="button"
                className="primary"
                disabled={running}
                onClick={() => void runTests(false)}
              >
                <IconPlay size={14} />
                {running && runningMode === "full" ? "Executando suíte..." : "Rodar suíte completa"}
              </button>

              <button
                type="button"
                className="start"
                disabled={running}
                onClick={() => void runTests(true)}
                title="Executa apenas os arquivos de teste modificados no Git"
              >
                <IconZap size={14} />
                {running && runningMode === "changed"
                  ? "Executando modificados..."
                  : "Rodar só modificados (Git)"}
              </button>
            </div>

            <div className="row wrap small muted test-command-preview">
              <span>Comando base:</span>
              <code className="mono">{selectedFramework.command}</code>
              {selectedFramework.via_container && (
                <span className="tag">
                  <IconBox size={11} />
                  via Sail / Docker
                </span>
              )}
            </div>
          </div>

          {running && (
            <div className="banner info" role="status">
              <div className="grow">
                Executando testes ({selectedFramework.label})
                {runningMode === "changed" ? " — apenas arquivos modificados no Git" : ""}...
                <progress />
              </div>
            </div>
          )}

          {runError && (
            <div className="banner danger" role="alert">
              <IconAlert size={16} />
              <pre className="grow">{runError}</pre>
            </div>
          )}

          {result && (
            <div className="test-results-stack">
              {/* Resumo da execução */}
              <div className="test-summary-grid">
                <div className={`stat-card test-summary-card ${result.ok ? "is-ok" : "is-fail"}`}>
                  <div className="stat-top">
                    <span>Status geral</span>
                    {result.ok ? (
                      <IconCheck size={15} className="ok" />
                    ) : (
                      <IconX size={15} className="danger" />
                    )}
                  </div>
                  <div className={`stat-val ${result.ok ? "ok" : "danger"}`}>
                    {result.ok ? "Passou" : "Falhou"}
                  </div>
                  <div className="stat-sub">
                    {result.changed_only ? "Somente modificados (Git)" : "Suíte completa"}
                  </div>
                </div>

                <div className="stat-card test-summary-card">
                  <div className="stat-top">
                    <span>Passaram</span>
                    <IconCheck size={14} className="ok" />
                  </div>
                  <div className="stat-val ok">{result.passed}</div>
                  <div className="stat-sub">testes aprovados</div>
                </div>

                <div className="stat-card test-summary-card">
                  <div className="stat-top">
                    <span>Falharam</span>
                    <IconAlert size={14} className={result.failed > 0 ? "danger" : "muted"} />
                  </div>
                  <div className={`stat-val ${result.failed > 0 ? "danger" : ""}`}>
                    {result.failed}
                  </div>
                  <div className="stat-sub">com erro ou asserção</div>
                </div>

                <div className="stat-card test-summary-card">
                  <div className="stat-top">
                    <span>Ignorados</span>
                  </div>
                  <div className="stat-val muted">{result.skipped}</div>
                  <div className="stat-sub">pulados / pendentes</div>
                </div>

                <div className="stat-card test-summary-card">
                  <div className="stat-top">
                    <span>Duração</span>
                    <IconClock size={14} className="muted" />
                  </div>
                  <div className="stat-val">{formatDurationMs(result.duration_ms)}</div>
                  <div className="stat-sub">{result.framework}</div>
                </div>

                <div className="stat-card test-summary-card">
                  <div className="stat-top">
                    <span>Exit code</span>
                    <IconTerminal size={14} className="muted" />
                  </div>
                  <div className={`stat-val mono ${result.exit_code === 0 ? "ok" : "danger"}`}>
                    {result.exit_code}
                  </div>
                  <div className="stat-sub mono" title={result.command}>
                    {result.command}
                  </div>
                </div>
              </div>

              {/* Ação de IA para falhas */}
              {hasFailures && (
                <div className="toolbar-card test-ai-toolbar">
                  <div className="row wrap grow">
                    <IconAlert size={16} className="danger" />
                    <span className="small">
                      Foram encontradas falhas na execução. A IA pode analisar a saída e apontar a causa provável.
                    </span>
                  </div>
                  <button
                    type="button"
                    className="primary"
                    disabled={aiLoading}
                    onClick={() => void explainFailure()}
                  >
                    <IconSparkles size={14} />
                    {aiLoading ? "Analisando falhas..." : "✦ Explicar falha com IA"}
                  </button>
                </div>
              )}

              {aiLoading && (
                <div className="banner info" role="status">
                  <div className="grow">
                    Consultando IA para explicar a falha dos testes...
                    <progress />
                  </div>
                </div>
              )}

              {aiError && (
                <div className="banner danger" role="alert">
                  <IconAlert size={16} />
                  <pre className="grow">{aiError}</pre>
                  {isAiConfigError(aiError) && (
                    <button type="button" onClick={openSettings}>
                      Configurar IA
                    </button>
                  )}
                </div>
              )}

              {aiExplanation && (
                <div className="card test-ai-panel">
                  <div className="row wrap">
                    <IconSparkles size={16} className="ok" />
                    <h2 className="grow">Explicação da falha com IA</h2>
                    <button
                      type="button"
                      className="ghost"
                      onClick={() => void copyText(aiExplanation, "ai")}
                    >
                      {copiedAi ? <IconCheck size={14} className="ok" /> : <IconCopy size={14} />}
                      {copiedAi ? "Copiado!" : "Copiar análise"}
                    </button>
                  </div>
                  <div className="test-ai-content">
                    <Markdown text={aiExplanation} />
                  </div>
                </div>
              )}

              {/* Lista filtrável dos casos de teste */}
              <div className="card test-cases-card">
                <div className="row wrap">
                  <h2 className="grow">
                    Casos de teste ({result.cases.length})
                  </h2>
                  <div className="row wrap chips">
                    <button
                      type="button"
                      className={`chip${caseStatusFilter === "all" ? " active" : ""}`}
                      onClick={() => setCaseStatusFilter("all")}
                    >
                      Todos ({caseCounts.total})
                    </button>
                    <button
                      type="button"
                      className={`chip${caseStatusFilter === "passed" ? " active" : ""}`}
                      onClick={() => setCaseStatusFilter("passed")}
                    >
                      Passaram ({caseCounts.passed})
                    </button>
                    <button
                      type="button"
                      className={`chip${caseStatusFilter === "failed" ? " active" : ""}`}
                      onClick={() => setCaseStatusFilter("failed")}
                    >
                      Falharam ({caseCounts.failed})
                    </button>
                    <button
                      type="button"
                      className={`chip${caseStatusFilter === "skipped" ? " active" : ""}`}
                      onClick={() => setCaseStatusFilter("skipped")}
                    >
                      Ignorados ({caseCounts.skipped})
                    </button>
                  </div>
                </div>

                {result.cases.length > 0 && (
                  <div className="row test-cases-search">
                    <IconSearch size={14} className="muted" />
                    <input
                      type="text"
                      className="grow"
                      value={caseQuery}
                      onChange={(e) => setCaseQuery(e.target.value)}
                      placeholder="Filtrar lista de casos pelo nome ou erro..."
                      aria-label="Filtrar casos de teste"
                    />
                    {caseQuery && (
                      <button
                        type="button"
                        className="ghost icon-btn"
                        onClick={() => setCaseQuery("")}
                        aria-label="Limpar busca de casos"
                      >
                        <IconX size={13} />
                      </button>
                    )}
                  </div>
                )}

                {result.cases.length === 0 ? (
                  <div className="small muted">
                    Nenhum caso individual foi extraído da saída deste executor. Confira o console de saída abaixo.
                  </div>
                ) : filteredCases.length === 0 ? (
                  <div className="small muted">
                    Nenhum caso corresponde aos filtros aplicados.
                  </div>
                ) : (
                  <div className="test-cases-list">
                    {filteredCases.map(({ item, idx }) => {
                      const norm = normalizeStatus(item.status);
                      const isFailed = norm === "failed";
                      const hasMessage = Boolean(item.message && item.message.trim());
                      const isExpanded = expandedCases[idx] ?? isFailed;

                      return (
                        <div
                          key={`${idx}-${item.name}`}
                          className={`test-case-row test-case-${norm}`}
                        >
                          <div className="row wrap test-case-header">
                            <span
                              className={`pill ${
                                norm === "passed"
                                  ? "ok-pill"
                                  : norm === "failed"
                                    ? "err-pill"
                                    : "stale"
                              }`}
                            >
                              {norm === "passed" && <IconCheck size={12} />}
                              {norm === "failed" && <IconX size={12} />}
                              {statusLabel(item.status)}
                            </span>

                            <span className="mono grow test-case-name">{item.name}</span>

                            <span className="small muted mono">
                              {formatDurationMs(item.duration_ms)}
                            </span>

                            {hasMessage && (
                              <button
                                type="button"
                                className="ghost small"
                                onClick={() => toggleCaseMessage(idx, isFailed)}
                              >
                                <IconChevronRight
                                  size={13}
                                  className={isExpanded ? "rotated-90" : ""}
                                />
                                {isExpanded ? "Ocultar detalhe" : "Ver detalhe"}
                              </button>
                            )}
                          </div>

                          {hasMessage && isExpanded && (
                            <pre className="mono test-case-message">{item.message}</pre>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>

              {/* Console colapsável com saída bruta */}
              <div className="card test-console-card">
                <div className="row wrap">
                  <button
                    type="button"
                    className="ghost grow test-console-toggle"
                    onClick={() => setConsoleOpen((v) => !v)}
                    aria-expanded={consoleOpen}
                  >
                    <IconChevronRight size={14} className={consoleOpen ? "rotated-90" : ""} />
                    <IconTerminal size={14} />
                    <span>Console de saída bruta</span>
                    <span className="small muted mono">
                      ({result.output ? `${result.output.split("\n").length} linhas` : "vazio"})
                    </span>
                  </button>

                  {result.output && (
                    <button
                      type="button"
                      className="ghost"
                      onClick={() => void copyText(result.output, "output")}
                    >
                      {copiedOutput ? <IconCheck size={14} className="ok" /> : <IconCopy size={14} />}
                      {copiedOutput ? "Copiado!" : "Copiar saída"}
                    </button>
                  )}
                </div>

                {consoleOpen && (
                  <pre className="mono test-console-output">
                    {result.output || "(Nenhuma saída produzida pelo comando.)"}
                  </pre>
                )}
              </div>
            </div>
          )}
        </>
      )}
    </section>
  );
}
