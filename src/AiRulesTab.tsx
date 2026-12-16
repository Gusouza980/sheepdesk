import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { Project } from "./api";
import {
  IconAlert,
  IconCheck,
  IconCode,
  IconCopy,
  IconFolder,
  IconGlobe,
  IconPlug,
  IconRefresh,
  IconSparkles,
} from "./Icons";
import { notify } from "./notifications";

export type RuleFileInfo = {
  filename: string;
  exists: boolean;
  content: string;
  size_bytes: number;
};

export type McpServerInfo = {
  name: string;
  source: string;
  command: string;
  transport: string;
};

type Props = {
  projects: Project[];
};

const STANDARD_RULE_FILES = [
  "CLAUDE.md",
  "AGENTS.md",
  ".cursorrules",
  ".gemini/GEMINI.md",
  ".mcp.json",
] as const;

const FILE_HINTS: Record<string, string> = {
  "CLAUDE.md": "Instruções do projeto para Claude Code",
  "AGENTS.md": "Instruções do projeto para Codex e agentes compatíveis",
  ".cursorrules": "Regras de contexto para Cursor",
  ".gemini/GEMINI.md": "Instruções do projeto para Gemini CLI",
  ".mcp.json": "Servidores MCP locais do projeto",
};

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  return `${(bytes / 1024).toFixed(1)} KB`;
}

function buildStarterTemplate(filename: string, projectName: string): string {
  if (filename === ".mcp.json") {
    return JSON.stringify(
      {
        mcpServers: {
          filesystem: {
            command: "npx",
            args: ["-y", "@modelcontextprotocol/server-filesystem", "."],
          },
        },
      },
      null,
      2,
    ) + "\n";
  }

  if (filename === ".cursorrules") {
    return [
      `# Regras do projeto ${projectName}`,
      "",
      "- Siga os padrões de código e tipagem estrita já existentes no repositório.",
      "- Rode os testes e o verificador de tipos antes de finalizar alterações.",
      "- Não introduza dependências externas sem necessidade explícita.",
      "",
    ].join("\n");
  }

  return [
    `# ${projectName} — Instruções para Agentes de IA`,
    "",
    "## Visão geral",
    `Diretrizes de desenvolvimento e contexto técnico do projeto **${projectName}**.`,
    "",
    "## Comandos úteis",
    "- Build / typecheck: `npm run build`",
    "- Testes: `npm test`",
    "",
    "## Convenções e restrições",
    "- Mantenha alterações focadas e preserve comentários/documentação existentes.",
    "- Verifique lint/compilação antes de concluir a tarefa.",
    "",
  ].join("\n");
}

function isProjectSource(source: string): boolean {
  const lower = source.toLowerCase();
  return !lower.startsWith("~") && !lower.includes("/.claude") && !lower.includes("/.codex");
}

export default function AiRulesTab({ projects }: Props) {
  const [projectId, setProjectId] = useState<number>(() => projects[0]?.id ?? 0);
  const [rules, setRules] = useState<RuleFileInfo[]>([]);
  const [mcpServers, setMcpServers] = useState<McpServerInfo[]>([]);
  const [selectedFile, setSelectedFile] = useState<string>("CLAUDE.md");
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [syncing, setSyncing] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (projects.length === 0) {
      setProjectId(0);
      return;
    }
    if (!projects.some((p) => p.id === projectId)) {
      setProjectId(projects[0].id);
    }
  }, [projects, projectId]);

  const currentProject = useMemo(
    () => projects.find((p) => p.id === projectId) ?? null,
    [projects, projectId],
  );

  const loadProjectData = useCallback(async (targetId: number) => {
    if (!targetId) {
      setRules([]);
      setMcpServers([]);
      return;
    }
    setLoading(true);
    setError("");
    try {
      const [rulesRes, mcpRes] = await Promise.all([
        invoke<RuleFileInfo[]>("ai_project_rules_list", { projectId: targetId }),
        invoke<McpServerInfo[]>("ai_project_mcp_servers", { projectId: targetId }),
      ]);
      setRules(rulesRes);
      setMcpServers(mcpRes);
      setDrafts({});
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadProjectData(projectId);
  }, [projectId, loadProjectData]);

  const mergedRules = useMemo<RuleFileInfo[]>(() => {
    const byName = new Map<string, RuleFileInfo>();
    for (const r of rules) {
      byName.set(r.filename, r);
    }
    const ordered: RuleFileInfo[] = [];
    for (const name of STANDARD_RULE_FILES) {
      ordered.push(
        byName.get(name) ?? {
          filename: name,
          exists: false,
          content: "",
          size_bytes: 0,
        },
      );
      byName.delete(name);
    }
    for (const extra of byName.values()) {
      ordered.push(extra);
    }
    return ordered;
  }, [rules]);

  const activeRule = useMemo(
    () => mergedRules.find((r) => r.filename === selectedFile) ?? mergedRules[0] ?? null,
    [mergedRules, selectedFile],
  );

  const activeFilename = activeRule?.filename ?? selectedFile;
  const savedContent = activeRule?.content ?? "";
  const draftContent = drafts[activeFilename] ?? savedContent;
  const isDirty = draftContent !== savedContent;

  function setActiveDraft(next: string) {
    setDrafts((prev) => ({ ...prev, [activeFilename]: next }));
  }

  async function handleSave(filename = activeFilename, content = draftContent) {
    if (!projectId) return;
    setSaving(true);
    setError("");
    try {
      await invoke("ai_project_rule_save", { projectId, filename, content });
      const sizeBytes = new Blob([content]).size;
      setRules((prev) => {
        const idx = prev.findIndex((r) => r.filename === filename);
        const updated: RuleFileInfo = {
          filename,
          exists: true,
          content,
          size_bytes: sizeBytes,
        };
        if (idx >= 0) {
          const copy = [...prev];
          copy[idx] = updated;
          return copy;
        }
        return [...prev, updated];
      });
      setDrafts((prev) => {
        const copy = { ...prev };
        delete copy[filename];
        return copy;
      });
      notify("Arquivo salvo", filename, "success");

      if (filename === ".mcp.json") {
        const mcpRes = await invoke<McpServerInfo[]>("ai_project_mcp_servers", { projectId }).catch(
          () => null,
        );
        if (mcpRes) setMcpServers(mcpRes);
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setSaving(false);
    }
  }

  async function handleSyncClaudeAgents() {
    if (!projectId) return;
    const claudeRule = mergedRules.find((r) => r.filename === "CLAUDE.md");
    const agentsRule = mergedRules.find((r) => r.filename === "AGENTS.md");
    const claudeText = drafts["CLAUDE.md"] ?? claudeRule?.content ?? "";
    const agentsText = drafts["AGENTS.md"] ?? agentsRule?.content ?? "";

    let source: "CLAUDE.md" | "AGENTS.md" = "CLAUDE.md";
    let target: "CLAUDE.md" | "AGENTS.md" = "AGENTS.md";
    let content = claudeText;

    if (activeFilename === "AGENTS.md") {
      source = "AGENTS.md";
      target = "CLAUDE.md";
      content = agentsText;
    } else if (!claudeText.trim() && agentsText.trim()) {
      source = "AGENTS.md";
      target = "CLAUDE.md";
      content = agentsText;
    }

    if (!content.trim()) {
      notify(
        "Nada para sincronizar",
        `${source} está vazio. Preencha ou insira um modelo inicial antes de sincronizar.`,
        "warn",
      );
      return;
    }

    setSyncing(true);
    setError("");
    try {
      await Promise.all([
        invoke("ai_project_rule_save", { projectId, filename: source, content }),
        invoke("ai_project_rule_save", { projectId, filename: target, content }),
      ]);
      const sizeBytes = new Blob([content]).size;
      setRules((prev) => {
        const map = new Map(prev.map((r) => [r.filename, r]));
        map.set(source, { filename: source, exists: true, content, size_bytes: sizeBytes });
        map.set(target, { filename: target, exists: true, content, size_bytes: sizeBytes });
        return Array.from(map.values());
      });
      setDrafts((prev) => {
        const copy = { ...prev };
        delete copy[source];
        delete copy[target];
        return copy;
      });
      notify("CLAUDE.md ↔ AGENTS.md sincronizados", `Conteúdo copiado de ${source} para ${target}`, "success");
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setSyncing(false);
    }
  }

  function handleInsertTemplate() {
    const template = buildStarterTemplate(activeFilename, currentProject?.name || "Projeto");
    setActiveDraft(template);
  }

  if (projects.length === 0) {
    return (
      <div className="empty">
        <IconCode size={28} className="muted" />
        <strong>Nenhum projeto cadastrado</strong>
        <p className="muted small">
          Adicione um projeto ao workspace para editar arquivos de instruções de IA e inspecionar servidores MCP.
        </p>
      </div>
    );
  }

  const syncDirectionLabel =
    activeFilename === "AGENTS.md"
      ? "AGENTS.md → CLAUDE.md"
      : activeFilename === "CLAUDE.md"
        ? "CLAUDE.md → AGENTS.md"
        : "CLAUDE.md ↔ AGENTS.md";

  const claudeRule = mergedRules.find((r) => r.filename === "CLAUDE.md");
  const agentsRule = mergedRules.find((r) => r.filename === "AGENTS.md");
  const claudeTrimmed = (drafts["CLAUDE.md"] ?? claudeRule?.content ?? "").trim();
  const agentsTrimmed = (drafts["AGENTS.md"] ?? agentsRule?.content ?? "").trim();
  const claudeExists = Boolean(claudeRule?.exists || claudeTrimmed.length > 0);
  const agentsExists = Boolean(agentsRule?.exists || agentsTrimmed.length > 0);
  const claudeAgentsSyncStatus: "synced" | "divergent" | "none" =
    !claudeExists && !agentsExists
      ? "none"
      : claudeExists && agentsExists && claudeTrimmed === agentsTrimmed
        ? "synced"
        : "divergent";

  return (
    <section className="section-block ai-rules-tab">
      <div className="toolbar-card">
        <label className="row" style={{ flexDirection: "row", alignItems: "center", gap: 8 }}>
          <IconFolder size={15} className="muted" />
          <span>Projeto</span>
          <select
            aria-label="Selecionar projeto para instruções e MCP"
            value={projectId}
            onChange={(e) => setProjectId(Number(e.target.value))}
          >
            {projects.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        </label>

        <div className="row grow chips" aria-label="Status dos arquivos de instruções">
          {mergedRules.map((r) => {
            const dirty = (drafts[r.filename] ?? r.content) !== r.content;
            return (
              <button
                key={r.filename}
                type="button"
                className={"pick row" + (activeFilename === r.filename ? " active" : "")}
                title={FILE_HINTS[r.filename] ?? r.filename}
                onClick={() => setSelectedFile(r.filename)}
              >
                <span className={"dot " + (r.exists ? "on" : "off")} />
                <span className="mono">{r.filename}</span>
                {dirty && <span className="dot partial" title="Alterações não salvas" />}
              </button>
            );
          })}
        </div>

        <button
          type="button"
          className="ghost"
          disabled={loading}
          onClick={() => void loadProjectData(projectId)}
        >
          <IconRefresh size={14} />
          {loading ? "Atualizando..." : "Atualizar"}
        </button>
      </div>

      {error && (
        <div className="banner danger" role="alert">
          <IconAlert size={16} />
          <span className="grow">{error}</span>
          <button type="button" className="ghost" onClick={() => void loadProjectData(projectId)}>
            Tentar novamente
          </button>
        </div>
      )}

      <div className="ai-rules-layout">
        <div className="panel ai-rules-editor-panel">
          <div className="panel-head">
            <div className="row" style={{ minWidth: 0 }}>
              <IconCode size={16} className="ok" />
              <strong className="mono">{activeFilename}</strong>
              {activeRule?.exists ? (
                <span className="pill ok-pill mono">{formatBytes(activeRule.size_bytes)}</span>
              ) : (
                <span className="pill">Ainda não criado</span>
              )}
              {isDirty && <span className="pill badge-warn">não salvo</span>}
            </div>

            <div className="row">
              {!draftContent.trim() && (
                <button
                  type="button"
                  className="dashed"
                  disabled={loading || saving}
                  onClick={handleInsertTemplate}
                >
                  <IconSparkles size={14} />
                  Inserir modelo inicial
                </button>
              )}

              <button
                type="button"
                className="primary"
                disabled={loading || saving || (!isDirty && Boolean(activeRule?.exists))}
                onClick={() => void handleSave()}
              >
                <IconCheck size={14} />
                {saving ? "Salvando..." : "Salvar arquivo"}
              </button>
            </div>
          </div>

          <div className="row" style={{ flexWrap: "wrap", gap: 8 }}>
            <div className="small muted grow">
              {FILE_HINTS[activeFilename] ?? "Arquivo de configuração de agente de IA"}
              {currentProject?.path ? ` · ${currentProject.path}/${activeFilename}` : ""}
            </div>

            {claudeAgentsSyncStatus === "synced" && (
              <span
                className="pill ok-pill"
                title="CLAUDE.md e AGENTS.md existem e possuem o mesmo conteúdo"
              >
                <IconCheck size={12} />
                CLAUDE.md ↔ AGENTS.md sincronizados
              </span>
            )}

            {claudeAgentsSyncStatus === "divergent" && (
              <div className="row" style={{ gap: 6 }}>
                <span
                  className="pill badge-warn"
                  title="CLAUDE.md e AGENTS.md têm conteúdos diferentes ou um deles ainda não existe"
                >
                  <IconAlert size={12} />
                  CLAUDE.md e AGENTS.md divergentes
                </span>
                <button
                  type="button"
                  className="ghost small"
                  disabled={loading || saving || syncing}
                  title={`Sincronizar conteúdo entre CLAUDE.md e AGENTS.md (${syncDirectionLabel})`}
                  onClick={() => void handleSyncClaudeAgents()}
                >
                  <IconCopy size={13} />
                  {syncing ? "Sincronizando..." : `Sincronizar (${syncDirectionLabel})`}
                </button>
              </div>
            )}

            {claudeAgentsSyncStatus === "none" && (
              <span className="pill" title="Nenhum dos dois arquivos foi criado neste projeto ainda">
                CLAUDE.md e AGENTS.md não criados
              </span>
            )}
          </div>

          <textarea
            className="mono rules-editor"
            aria-label={`Editor do arquivo ${activeFilename}`}
            value={draftContent}
            disabled={loading || saving}
            onChange={(e) => setActiveDraft(e.target.value)}
            onKeyDown={(e) => {
              if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
                e.preventDefault();
                void handleSave();
              }
            }}
            placeholder={`Conteúdo de ${activeFilename}... Clique em "Inserir modelo inicial" para começar.`}
          />
        </div>

        <aside className="panel ai-mcp-panel" aria-label="Servidores MCP detectados">
          <div className="panel-head">
            <div className="row">
              <IconPlug size={16} className="ok" />
              <strong>Servidores MCP detectados</strong>
            </div>
            <span className="section-count">{mcpServers.length}</span>
          </div>

          <p className="muted small" style={{ margin: 0 }}>
            Lidos de <code className="mono">.mcp.json</code> do projeto e configurações globais (
            <code className="mono">~/.claude.json</code>, <code className="mono">~/.codex/config.toml</code>).
          </p>

          {loading && mcpServers.length === 0 ? (
            <div className="row muted small">
              <span className="spinner" />
              <span>Detectando servidores MCP...</span>
            </div>
          ) : mcpServers.length === 0 ? (
            <div className="empty" style={{ padding: "24px 16px" }}>
              <IconPlug size={22} className="muted" />
              <strong className="small">Nenhum servidor MCP detectado</strong>
              <p className="muted small">
                Configure servidores em <code className="mono">.mcp.json</code> ou nas configurações globais dos CLIs.
              </p>
            </div>
          ) : (
            <div className="ai-mcp-list">
              {mcpServers.map((srv, idx) => {
                const local = isProjectSource(srv.source);
                return (
                  <div key={`${srv.source}:${srv.name}:${idx}`} className="ai-mcp-item">
                    <div className="row">
                      <strong className="ellipsis grow">{srv.name}</strong>
                      <span className={"pill " + (local ? "ok-pill" : "")}>
                        {local ? <IconFolder size={11} /> : <IconGlobe size={11} />}
                        {local ? "Projeto" : "Global"}
                      </span>
                      {srv.transport && <span className="chip mono small">{srv.transport}</span>}
                    </div>
                    <div className="mono small muted ellipsis" title={srv.source}>
                      Origem: {srv.source}
                    </div>
                    {srv.command && (
                      <code className="command small" title={srv.command}>
                        {srv.command}
                      </code>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </aside>
      </div>
    </section>
  );
}
