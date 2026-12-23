import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { Project } from "./api";
import type { SettingsView } from "./ai";
import { IconCheck, IconCopy, IconPlay, IconPlus, IconRefresh, IconRotateCcw, IconSparkles, IconTrash } from "./Icons";
import Markdown from "./Markdown";
import { notify } from "./notifications";
import { tr } from "./i18n";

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
  { token: "{{project}}", get hint() { return tr.aiHub.projectName; } },
  { token: "{{branch}}", get hint() { return tr.common.currentBranch; } },
  { token: "{{base_branch}}", get hint() { return tr.common.baseBranch; } },
  { token: "{{files}}", get hint() { return tr.aiHub.modifiedFiles; } },
  { token: "{{diff}}", get hint() { return tr.aiHub.currentDiff; } },
  { token: "{{agent}}", get hint() { return tr.aiHub.sourceAgent; } },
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
    setEditContent(tr.aiHub.analyzeProjectOnBranchConsideringFiles);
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
      notify(tr.aiHub.promptSaved, saved.name, "success");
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
      notify(tr.aiHub.defaultRestored, tr.aiHub.isBackToItsInheritedDefinition(selected.name), "success");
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
      notify(tr.aiHub.promptRemoved, selected.name, "info");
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
          <strong>{tr.aiHub.appPrompts}</strong>
          <select
            aria-label={tr.aiHub.promptScope}
            value={scopeProjectId}
            onChange={(e) => {
              setCreating(false);
              setScopeProjectId(e.target.value);
            }}
          >
            <option value="global">{tr.aiHub.globalAllProjects}</option>
            {projects.map((p) => (
              <option key={p.id} value={String(p.id)}>
                {tr.aiHub.project(p.name)}
              </option>
            ))}
          </select>
        </div>

        <button type="button" className="ghost" disabled={loading} onClick={() => void loadSkills()}>
          <IconRefresh size={14} />
          {tr.common.refresh}
        </button>

        <button type="button" className="primary" onClick={startNewSkill}>
          <IconPlus size={14} />
          {tr.aiHub.newPrompt}
        </button>
      </div>

      {error && (
        <div className="banner danger small" role="alert">
          <span>{error}</span>
        </div>
      )}

      <div className="ai-skills-grid">
        <aside className="panel ai-skills-sidebar">
          <div className="ai-skills-section-label muted small">{tr.aiHub.sheepdeskDefaults}</div>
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
                    <span className="pill ok-pill">{tr.common.project}</span>
                  ) : s.customized ? (
                    <span className="pill">Custom</span>
                  ) : (
                    <span className="tag">{tr.common.default2}</span>
                  )}
                </div>
                <span className="muted small mono">{s.slug}</span>
              </button>
            ))}

          <div className="ai-skills-section-label muted small" style={{ marginTop: 10 }}>
            {tr.aiHub.customPrompts(skills.filter((s) => !s.is_builtin).length)}
          </div>
          {skills.filter((s) => !s.is_builtin).length === 0 ? (
            <div className="muted small" style={{ padding: "8px 10px" }}>
              {tr.aiHub.noCustomPromptsYetClickNew}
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
                    <span className="tag">{s.project_id ? tr.common.project : "Global"}</span>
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
                    ? tr.aiHub.newGlobalPrompt
                    : tr.aiHub.newProjectPrompt
                  : selected?.name || tr.aiHub.editPrompt}
              </strong>
              {!creating && selected?.is_builtin && (selected.has_project_override || (projectId == null && selected.customized)) && (
                <button type="button" className="ghost" disabled={saving} onClick={handleRestoreDefault}>
                  <IconRotateCcw size={14} />
                  {projectId != null ? tr.aiHub.removeProjectOverride : tr.aiHub.restoreDefault}
                </button>
              )}
              {!creating && selected && !selected.is_builtin && (
                <button type="button" className="stop" disabled={deleting} onClick={handleDelete}>
                  <IconTrash size={14} />
                  {tr.common.delete}
                </button>
              )}
            </div>

            <div className="row" style={{ gap: 10 }}>
              <label className="grow">
                {tr.common.name}
                <input
                  value={editName}
                  onChange={(e) => setEditName(e.target.value)}
                  placeholder={tr.aiHub.eGLaravelReviewN1}
                  required={!selected?.is_builtin}
                />
              </label>
              <label className="grow">
                {tr.common.description}
                <input
                  value={editDesc}
                  onChange={(e) => setEditDesc(e.target.value)}
                  placeholder={tr.aiHub.whenAndHowThisPromptShould}
                />
              </label>
            </div>

            <div>
              <div className="row wrap" style={{ gap: 6, marginBottom: 6 }}>
                <span className="muted small">{tr.aiHub.dynamicVariables}</span>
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
                placeholder={tr.aiHub.instructionsSentToModel}
              />
            </div>

            <div className="row end">
              <button
                type="button"
                className="ghost"
                onClick={() => {
                  navigator.clipboard.writeText(editContent).catch(() => {});
                  notify(tr.aiHub.promptCopied, tr.aiHub.contentCopiedToClipboard, "info");
                }}
              >
                <IconCopy size={14} />
                {tr.aiHub.copyText}
              </button>
              <button type="submit" className="primary" disabled={saving}>
                {saving ? <span className="spinner" /> : <IconCheck size={14} />}
                {tr.aiHub.savePrompt}
              </button>
            </div>
          </form>

          {!creating && selected && projects.length > 0 && (
            <div className="panel stack">
              <div className="row wrap">
                <strong className="grow">{tr.aiHub.testPromptOnProject}</strong>
                <select
                  aria-label={tr.aiHub.projectToRunPromptOn}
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
                      aria-label={tr.aiHub.providerToTestPromptWith}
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
                      placeholder={tr.common.defaultModel}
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
                  placeholder={tr.aiHub.optionalExtraContextOrQuestionIf}
                />
                <button type="button" className="start" disabled={running || !testProjectId} onClick={() => void handleRunSkill()}>
                  {running ? <span className="spinner" /> : <IconPlay size={14} />}
                  {running ? tr.common.running : tr.common.runNow}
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
