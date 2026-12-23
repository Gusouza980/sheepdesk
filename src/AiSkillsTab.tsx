import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { Project } from "./api";
import type { SettingsView } from "./ai";
import { IconCheck, IconCopy, IconPlay, IconPlus, IconRefresh, IconRotateCcw, IconSparkles, IconTrash } from "./Icons";
import Markdown from "./Markdown";
import { notify } from "./notifications";

export type SkillView = {
  id: string;
  project_id: number | null;
  name: string;
  slug: string;
  kind: string;
  description: string;
  content: string;
  default_content: string | null;
  is_builtin: boolean;
  customized: boolean;
  has_project_override: boolean;
  updated_at: number;
};

const TEMPLATE_VARS = [
  { token: "{{project}}", hint: "Nome do projeto" },
  { token: "{{branch}}", hint: "Branch atual" },
  { token: "{{base_branch}}", hint: "Branch base" },
  { token: "{{files}}", hint: "Arquivos modificados" },
  { token: "{{diff}}", hint: "Diff atual" },
  { token: "{{agent}}", hint: "Agente de origem" },
];

type Props = {
  projects: Project[];
};

export default function AiSkillsTab({ projects }: Props) {
  const [scopeProjectId, setScopeProjectId] = useState<string>("global");
  const projectId = scopeProjectId === "global" ? null : Number(scopeProjectId);

  const [skills, setSkills] = useState<SkillView[]>([]);
  const [selectedId, setSelectedId] = useState<string>("");
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");

  // Campos de edição
  const [creating, setCreating] = useState(false);
  const [editName, setEditName] = useState("");
  const [editDesc, setEditDesc] = useState("");
  const [editContent, setEditContent] = useState("");
  const [saving, setSaving] = useState(false);
  const [deleting, setDeleting] = useState(false);

  // Testar prompt no projeto
  const [settingsView, setSettingsView] = useState<SettingsView | null>(null);
  const [testProjectId, setTestProjectId] = useState<number>(() => projects[0]?.id ?? 0);
  const [testProvider, setTestProvider] = useState("");
  const [testModel, setTestModel] = useState("");
  const [extraInput, setExtraInput] = useState("");
  const [running, setRunning] = useState(false);
  const [runOutput, setRunOutput] = useState("");
  const [runError, setRunError] = useState("");

  const loadSkills = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const list = await invoke<SkillView[]>("ai_skills_list", { projectId });
      setSkills(list);
      setSelectedId((prev) => (list.some((s) => s.id === prev) ? prev : (list[0]?.id ?? "")));
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, [projectId]);

  useEffect(() => {
    void loadSkills();
  }, [loadSkills]);

  useEffect(() => {
    invoke<SettingsView>("ai_settings")
      .then((view) => {
        setSettingsView(view);
        setTestProvider((prev) => prev || view.settings.review.provider);
        setTestModel((prev) => prev || view.settings.review.model);
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (projectId != null) {
      setTestProjectId(projectId);
    } else if (!testProjectId && projects[0]) {
      setTestProjectId(projects[0].id);
    }
  }, [projectId, projects, testProjectId]);

  const selected = useMemo(
    () => (creating ? null : skills.find((s) => s.id === selectedId) ?? skills[0] ?? null),
    [creating, skills, selectedId],
  );

  useEffect(() => {
    if (creating) return;
    if (selected) {
      setEditName(selected.name);
      setEditDesc(selected.description);
      setEditContent(selected.content);
    }
  }, [creating, selected]);

  function startNewSkill() {
    setCreating(true);
    setEditName("");
    setEditDesc("");
    setEditContent("Analise o projeto {{project}} na branch {{branch}} considerando os arquivos:\n{{files}}\n\nFoque em:");
    setRunOutput("");
    setRunError("");
  }

  function insertVar(token: string) {
    setEditContent((prev) => (prev.endsWith("\n") || prev.length === 0 ? `${prev}${token}` : `${prev} ${token}`));
  }

  async function handleSave(e: React.FormEvent) {
    e.preventDefault();
    if (saving) return;
    setSaving(true);
    setError("");
    try {
      const saved = await invoke<SkillView>("ai_skill_save", {
        id: creating ? null : selected?.id ?? null,
        projectId: creating ? projectId : (selected?.is_builtin ? projectId : (selected?.project_id ?? projectId)),
        name: editName,
        kind: creating ? "custom" : (selected?.kind ?? "custom"),
        description: editDesc,
        content: editContent,
      });
      setCreating(false);
      await loadSkills();
      setSelectedId(saved.id);
      notify("Prompt salvo", saved.name, "success");
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  async function handleRestoreDefault() {
    if (!selected?.is_builtin || !selected.default_content || saving) return;
    setSaving(true);
    setError("");
    try {
      const saved = await invoke<SkillView>("ai_skill_save", {
        id: selected.id,
        projectId,
        name: selected.name,
        kind: selected.kind,
        description: selected.description,
        content: projectId != null ? "" : selected.default_content,
      });
      await loadSkills();
      setSelectedId(saved.id);
      notify("Padrão restaurado", `${selected.name} voltou para a definição herdada.`, "success");
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  async function handleDelete() {
    if (!selected || selected.is_builtin || deleting) return;
    setDeleting(true);
    try {
      await invoke("ai_skill_delete", { id: selected.id });
      await loadSkills();
      notify("Prompt removido", selected.name, "info");
    } catch (err) {
      setError(String(err));
    } finally {
      setDeleting(false);
    }
  }

  async function handleRunSkill() {
    if (!selected || !testProjectId || running) return;
    setRunning(true);
    setRunOutput("");
    setRunError("");
    try {
      const answer = await invoke<string>("ai_skill_run_custom", {
        projectId: testProjectId,
        skillId: selected.id,
        extraInput,
        provider: testProvider || null,
        model: testModel || null,
      });
      setRunOutput(answer);
    } catch (err) {
      setRunError(String(err));
    } finally {
      setRunning(false);
    }
  }

  const activeProviderModels = useMemo(() => {
    return settingsView?.providers.find((p) => p.id === testProvider)?.models ?? [];
  }, [settingsView, testProvider]);

  return (
    <section className="ai-skills-tab">
      <div className="toolbar-card">
        <div className="row grow">
          <IconSparkles size={16} className="ok" />
          <strong>Prompts do app</strong>
          <select
            aria-label="Escopo dos prompts"
            value={scopeProjectId}
            onChange={(e) => {
              setCreating(false);
              setScopeProjectId(e.target.value);
            }}
          >
            <option value="global">Global (todos os projetos)</option>
            {projects.map((p) => (
              <option key={p.id} value={String(p.id)}>
                Projeto: {p.name}
              </option>
            ))}
          </select>
        </div>

        <button type="button" className="ghost" disabled={loading} onClick={() => void loadSkills()}>
          <IconRefresh size={14} />
          Atualizar
        </button>

        <button type="button" className="primary" onClick={startNewSkill}>
          <IconPlus size={14} />
          Novo prompt
        </button>
      </div>

      {error && (
        <div className="banner danger small" role="alert">
          <span>{error}</span>
        </div>
      )}

      <div className="ai-skills-grid">
        <aside className="panel ai-skills-sidebar">
          <div className="ai-skills-section-label muted small">Padrões do SheepDesk</div>
          {skills
            .filter((s) => s.is_builtin)
            .map((s) => (
              <button
                key={s.id}
                type="button"
                className={"ai-skill-item" + (!creating && selected?.id === s.id ? " active" : "")}
                onClick={() => {
                  setCreating(false);
                  setSelectedId(s.id);
                }}
              >
                <div className="row">
                  <strong className="ellipsis grow">{s.name}</strong>
                  {s.has_project_override ? (
                    <span className="pill ok-pill">Projeto</span>
                  ) : s.customized ? (
                    <span className="pill">Custom</span>
                  ) : (
                    <span className="tag">Padrão</span>
                  )}
                </div>
                <span className="muted small mono">{s.slug}</span>
              </button>
            ))}

          <div className="ai-skills-section-label muted small" style={{ marginTop: 10 }}>
            Prompts personalizados ({skills.filter((s) => !s.is_builtin).length})
          </div>
          {skills.filter((s) => !s.is_builtin).length === 0 ? (
            <div className="muted small" style={{ padding: "8px 10px" }}>
              Nenhum prompt personalizado ainda. Clique em "Novo prompt" para criar fluxos como Review Laravel, Escrever Testes ou Auditoria.
            </div>
          ) : (
            skills
              .filter((s) => !s.is_builtin)
              .map((s) => (
                <button
                  key={s.id}
                  type="button"
                  className={"ai-skill-item" + (!creating && selected?.id === s.id ? " active" : "")}
                  onClick={() => {
                    setCreating(false);
                    setSelectedId(s.id);
                  }}
                >
                  <div className="row">
                    <strong className="ellipsis grow">{s.name}</strong>
                    <span className="tag">{s.project_id ? "Projeto" : "Global"}</span>
                  </div>
                  <span className="muted small mono">{`/${s.slug}`}</span>
                </button>
              ))
          )}
        </aside>

        <div className="ai-skills-editor-col">
          <form className="panel stack" onSubmit={handleSave}>
            <div className="row">
              <strong className="grow">
                {creating
                  ? scopeProjectId === "global"
                    ? "Novo prompt global"
                    : "Novo prompt para o projeto"
                  : selected?.name || "Editar prompt"}
              </strong>
              {!creating && selected?.is_builtin && (selected.has_project_override || (projectId == null && selected.customized)) && (
                <button type="button" className="ghost" disabled={saving} onClick={handleRestoreDefault}>
                  <IconRotateCcw size={14} />
                  {projectId != null ? "Remover override do projeto" : "Restaurar padrão"}
                </button>
              )}
              {!creating && selected && !selected.is_builtin && (
                <button type="button" className="stop" disabled={deleting} onClick={handleDelete}>
                  <IconTrash size={14} />
                  Excluir
                </button>
              )}
            </div>

            <div className="row" style={{ gap: 10 }}>
              <label className="grow">
                Nome
                <input
                  value={editName}
                  onChange={(e) => setEditName(e.target.value)}
                  placeholder="Ex.: Review Laravel + N+1"
                  required={!selected?.is_builtin}
                />
              </label>
              <label className="grow">
                Descrição
                <input
                  value={editDesc}
                  onChange={(e) => setEditDesc(e.target.value)}
                  placeholder="Quando e como este prompt deve ser usado"
                />
              </label>
            </div>

            <div>
              <div className="row wrap" style={{ gap: 6, marginBottom: 6 }}>
                <span className="muted small">Variáveis dinâmicas:</span>
                {TEMPLATE_VARS.map((v) => (
                  <button
                    key={v.token}
                    type="button"
                    className="pick mono small"
                    title={v.hint}
                    onClick={() => insertVar(v.token)}
                  >
                    {v.token}
                  </button>
                ))}
              </div>
              <textarea
                rows={11}
                className="mono"
                value={editContent}
                onChange={(e) => setEditContent(e.target.value)}
                placeholder="Instruções enviadas ao modelo..."
              />
            </div>

            <div className="row end">
              <button
                type="button"
                className="ghost"
                onClick={() => {
                  navigator.clipboard.writeText(editContent).catch(() => {});
                  notify("Prompt copiado", "Conteúdo copiado para a área de transferência.", "info");
                }}
              >
                <IconCopy size={14} />
                Copiar texto
              </button>
              <button type="submit" className="primary" disabled={saving}>
                {saving ? <span className="spinner" /> : <IconCheck size={14} />}
                Salvar prompt
              </button>
            </div>
          </form>

          {!creating && selected && projects.length > 0 && (
            <div className="panel stack">
              <div className="row wrap">
                <strong className="grow">Testar prompt no projeto</strong>
                <select
                  aria-label="Projeto para executar o prompt"
                  value={testProjectId}
                  onChange={(e) => setTestProjectId(Number(e.target.value))}
                >
                  {projects.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name}
                    </option>
                  ))}
                </select>
                {settingsView && (
                  <>
                    <select
                      aria-label="Provedor para testar o prompt"
                      value={testProvider}
                      onChange={(e) => {
                        const next = e.target.value;
                        setTestProvider(next);
                        setTestModel("");
                      }}
                    >
                      {settingsView.providers.map((p) => (
                        <option key={p.id} value={p.id}>
                          {p.name}
                        </option>
                      ))}
                    </select>
                    <input
                      list="skill-test-models"
                      className="mono small"
                      style={{ width: 170 }}
                      value={testModel}
                      onChange={(e) => setTestModel(e.target.value)}
                      placeholder="Modelo padrão"
                    />
                    <datalist id="skill-test-models">
                      {activeProviderModels.map((m) => (
                        <option key={m} value={m} />
                      ))}
                    </datalist>
                  </>
                )}
              </div>

              <div className="row" style={{ gap: 8 }}>
                <input
                  className="grow"
                  value={extraInput}
                  onChange={(e) => setExtraInput(e.target.value)}
                  placeholder="Contexto ou pergunta adicional opcional (se vazio, envia branch, arquivos e diff HEAD)..."
                />
                <button type="button" className="start" disabled={running || !testProjectId} onClick={() => void handleRunSkill()}>
                  {running ? <span className="spinner" /> : <IconPlay size={14} />}
                  {running ? "Executando..." : "Executar agora"}
                </button>
              </div>

              {runError && (
                <div className="banner danger small" role="alert">
                  <span>{runError}</span>
                </div>
              )}

              {runOutput && (
                <div className="ci-ai-diagnosis">
                  <Markdown text={runOutput} />
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
