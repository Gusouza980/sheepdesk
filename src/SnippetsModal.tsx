import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { Project } from "./api";
import Empty from "./Empty";
import {
  IconCheck,
  IconCommand,
  IconCopy,
  IconPlay,
  IconPlus,
  IconRefresh,
  IconSearch,
  IconSparkles,
  IconTerminal,
  IconTrash,
  IconX,
} from "./Icons";
import { notify } from "./notifications";
import { tr } from "./i18n";

export type SnippetItem = {
  id: string;
  project_id: number | null;
  title: string;
  category: string;
  description: string;
  command: string;
  target: "terminal" | "container" | "clipboard" | string;
  service: string | null;
  favorite: boolean;
  variables: string[];
  updated_at: number;
};

export function renderSnippetCommand(template: string, values: Record<string, string>): string {
  return template.replace(/\{\{\s*([^}\n]+?)\s*\}\}/g, (raw, key) => {
    const clean = String(key).trim();
    return Object.prototype.hasOwnProperty.call(values, clean) ? values[clean] : raw;
  });
}

export function extractSnippetVariables(template: string): string[] {
  const vars: string[] = [];
  const re = /\{\{\s*([^}\n]+?)\s*\}\}/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(template)) !== null) {
    const key = m[1].trim();
    if (key && !vars.includes(key)) vars.push(key);
  }
  return vars;
}

const STARTER_SNIPPETS: Omit<SnippetItem, "id" | "variables" | "updated_at">[] = [
  {
    project_id: null,
    get title() { return tr.workspace.clearLaravelCachesOptimizeClear; },
    category: "artisan",
    get description() { return tr.workspace.clearsConfigRoutesViewsAndCache; },
    command: "php artisan optimize:clear",
    target: "container",
    service: "app",
    favorite: true,
  },
  {
    project_id: null,
    get title() { return tr.workspace.restartDockerComposeService; },
    category: "docker",
    get description() { return tr.workspace.restartsSpecificServiceByName; },
    command: "docker compose restart {{service}}",
    target: "terminal",
    service: null,
    favorite: false,
  },
  {
    project_id: null,
    get title() { return tr.workspace.findProcessesOnLocalPort; },
    get category() { return tr.workspace.network; },
    get description() { return tr.workspace.listsProcessesListeningOnGivenPort; },
    get command() { return tr.workspace.portProcesses; },
    target: "terminal",
    service: null,
    favorite: false,
  },
  {
    project_id: null,
    get title() { return tr.workspace.inspectServicesLatestLogLines; },
    category: "docker",
    get description() { return tr.workspace.showsLastNLinesOfChosen; },
    get command() { return tr.workspace.dockerComposeLogsTail; },
    target: "terminal",
    service: null,
    favorite: false,
  },
];

export function RunSnippetModal({
  snippet,
  projects,
  defaultProjectId,
  onRun,
  close,
}: {
  snippet: SnippetItem;
  projects: Project[];
  defaultProjectId: number | null;
  onRun: (snippet: SnippetItem, finalCommand: string, projectId: number | null) => void;
  close: () => void;
}) {
  const [projectId, setProjectId] = useState<number | null>(snippet.project_id ?? defaultProjectId ?? projects[0]?.id ?? null);
  const [values, setValues] = useState<Record<string, string>>(() => {
    const initial: Record<string, string> = {};
    for (const v of snippet.variables) {
      if (v === "linhas" || v === "lines") initial[v] = "100";
      else if (v === "porta" || v === "port") initial[v] = "8000";
      else initial[v] = "";
    }
    return initial;
  });

  const finalCommand = useMemo(() => renderSnippetCommand(snippet.command, values), [snippet.command, values]);

  function submit(e: React.FormEvent) {
    e.preventDefault();
    onRun(snippet, finalCommand, projectId);
  }

  return (
    <div className="overlay" onClick={(e) => e.target === e.currentTarget && close()}>
      <form
        className="modal"
        role="dialog"
        aria-label={tr.workspace.run(snippet.title)}
        onSubmit={submit}
        onKeyDown={(e) => e.key === "Escape" && close()}
      >
        <div className="row">
          <IconTerminal size={17} className="ok" />
          <h2 className="grow" style={{ margin: 0 }}>
            {snippet.title}
          </h2>
          <button type="button" className="ghost icon-btn" aria-label={tr.common.close} onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        {snippet.description && <div className="muted small">{snippet.description}</div>}

        {snippet.target !== "clipboard" && projects.length > 0 && (
          <label>
            {tr.workspace.projectToRunIn}
            <select value={projectId ?? ""} onChange={(e) => setProjectId(e.target.value ? Number(e.target.value) : null)}>
              <option value="">{tr.workspace.generalSystemTerminal}</option>
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>
        )}

        {snippet.variables.map((v, idx) => (
          <label key={v}>
            {tr.workspace.variable} <span className="mono ok">{`{{${v}}}`}</span>
            <input
              autoFocus={idx === 0}
              required
              className="mono"
              value={values[v] ?? ""}
              onChange={(e) => setValues((prev) => ({ ...prev, [v]: e.target.value }))}
              placeholder={tr.workspace.valueFor(v)}
            />
          </label>
        ))}

        <div>
          <div className="muted small" style={{ marginBottom: 4 }}>
            {tr.workspace.commandPreview}
          </div>
          <code className="command">{finalCommand}</code>
        </div>

        <div className="row end">
          <button type="button" onClick={close}>
            {tr.common.cancel}
          </button>
          <button type="submit" className="primary">
            <IconPlay size={14} />
            {snippet.target === "clipboard" ? tr.common.copyCommand : tr.common.runNow}
          </button>
        </div>
      </form>
    </div>
  );
}

export default function SnippetsScreen({
  projects,
  currentProjectId,
  onExecuteSnippet,
  onChanged,
}: {
  projects: Project[];
  currentProjectId: number | null;
  onExecuteSnippet: (snippet: SnippetItem) => void;
  onChanged?: () => void;
}) {
  const [snippets, setSnippets] = useState<SnippetItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [query, setQuery] = useState("");
  const [categoryFilter, setCategoryFilter] = useState("all");

  // Editor state
  const [editingId, setEditingId] = useState<string | null>(null);
  const [projectScope, setProjectScope] = useState<string>("global");
  const [title, setTitle] = useState("");
  const [category, setCategory] = useState<string>(tr.workspace.general);
  const [description, setDescription] = useState("");
  const [command, setCommand] = useState("");
  const [target, setTarget] = useState<"terminal" | "container" | "clipboard">("terminal");
  const [service, setService] = useState("");
  const [favorite, setFavorite] = useState(false);
  const [saving, setSaving] = useState(false);
  const [seeding, setSeeding] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const list = await invoke<SnippetItem[]>("snippets_list", { projectId: null });
      setSnippets(list);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  function resetForm() {
    setEditingId(null);
    setProjectScope(currentProjectId ? String(currentProjectId) : "global");
    setTitle("");
    setCategory(tr.workspace.general);
    setDescription("");
    setCommand("");
    setTarget("terminal");
    setService("");
    setFavorite(false);
  }

  function editItem(item: SnippetItem) {
    setEditingId(item.id);
    setProjectScope(item.project_id != null ? String(item.project_id) : "global");
    setTitle(item.title);
    setCategory(item.category);
    setDescription(item.description);
    setCommand(item.command);
    setTarget((item.target as "terminal" | "container" | "clipboard") || "terminal");
    setService(item.service ?? "");
    setFavorite(item.favorite);
  }

  async function handleSave(e: React.FormEvent) {
    e.preventDefault();
    if (saving) return;
    setSaving(true);
    setError("");
    try {
      await invoke<SnippetItem>("snippet_save", {
        id: editingId,
        projectId: projectScope === "global" ? null : Number(projectScope),
        title,
        category,
        description,
        command,
        target,
        service: target === "container" && service.trim() ? service.trim() : null,
        favorite,
      });
      resetForm();
      await load();
      onChanged?.();
      notify(tr.workspace.snippetSaved, title, "success");
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  async function handleDelete(item: SnippetItem) {
    try {
      await invoke("snippet_delete", { id: item.id });
      if (editingId === item.id) resetForm();
      await load();
      onChanged?.();
      notify(tr.workspace.snippetRemoved, item.title, "info");
    } catch (err) {
      setError(String(err));
    }
  }

  async function seedStarters() {
    if (seeding) return;
    setSeeding(true);
    try {
      for (const s of STARTER_SNIPPETS) {
        await invoke("snippet_save", {
          id: null,
          projectId: null,
          title: s.title,
          category: s.category,
          description: s.description,
          command: s.command,
          target: s.target,
          service: s.service,
          favorite: s.favorite,
        });
      }
      await load();
      onChanged?.();
      notify(tr.workspace.examplesAdded, tr.workspace.starterRunbooksCreated(STARTER_SNIPPETS.length), "success");
    } catch (err) {
      setError(String(err));
    } finally {
      setSeeding(false);
    }
  }

  const detectedVars = useMemo(() => extractSnippetVariables(command), [command]);

  const categories = useMemo(() => {
    const set = new Set<string>(snippets.map((s) => s.category));
    return ["all", ...[...set].sort()];
  }, [snippets]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return snippets.filter((s) => {
      if (categoryFilter !== "all" && s.category !== categoryFilter) return false;
      if (!q) return true;
      return (
        s.title.toLowerCase().includes(q) ||
        s.command.toLowerCase().includes(q) ||
        s.category.toLowerCase().includes(q) ||
        s.description.toLowerCase().includes(q)
      );
    });
  }, [snippets, categoryFilter, query]);

  return (
    <div className="section-block snippets-screen">
      <div className="toolbar-card wrap">
        <div className="row grow">
          <IconCommand size={17} className="ok" />
          <strong>{tr.workspace.snippetsRunbooksLibrary}</strong>
          <span className="muted small">{tr.workspace.availableAnywhereWithCtrlK}</span>
        </div>

        <div className="side-search" style={{ minWidth: 220 }}>
          <IconSearch size={13} />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={tr.workspace.searchForSnippetOrCommand}
            aria-label={tr.workspace.searchSnippets}
          />
        </div>

        <select aria-label={tr.workspace.filterByCategory} value={categoryFilter} onChange={(e) => setCategoryFilter(e.target.value)}>
          {categories.map((c) => (
            <option key={c} value={c}>
              {c === "all" ? tr.workspace.allCategories : c}
            </option>
          ))}
        </select>

        <button type="button" className="ghost" disabled={loading} onClick={() => void load()}>
          <IconRefresh size={14} />
          {tr.common.refresh}
        </button>
      </div>

      {error && (
        <div className="banner danger small" role="alert">
          <span>{error}</span>
        </div>
      )}

      <div className="snippets-grid">
        <div className="stack">
          {snippets.length === 0 && !loading ? (
            !error && (
              <Empty icon={<IconTerminal size={30} />} title={tr.workspace.noSavedSnippetsYet} text={<>{tr.workspace.createReusableCommandsWithVariablesSuch}.</>}>
                <button type="button" className="primary" disabled={seeding} onClick={() => void seedStarters()}>
                  <IconSparkles size={14} />
                  {seeding ? tr.workspace.inserting : tr.workspace.insertExamples}
                </button>
              </Empty>
            )
          ) : filtered.length === 0 && !loading ? (
            <div className="empty">
              <IconSearch size={24} className="muted" />
              <strong>{tr.start.snippetFilter}</strong>
              <p className="muted small">{tr.start.snippetFilterText}</p>
            </div>
          ) : (
            <div className="card-stack">
              {filtered.map((s) => {
                const projName = s.project_id ? projects.find((p) => p.id === s.project_id)?.name : null;
                return (
                  <div key={s.id} className="panel stack" style={{ padding: 12 }}>
                    <div className="row wrap">
                      {s.favorite && <span className="pill ok-pill">{tr.workspace.favorite}</span>}
                      <strong className="grow">{s.title}</strong>
                      <span className="tag">{s.category}</span>
                      <span className="tag">{projName ?? "Global"}</span>
                      <span className="tag mono">
                        {s.target === "container" && s.service ? `container:${s.service}` : s.target}
                      </span>
                    </div>
                    {s.description && <div className="muted small">{s.description}</div>}
                    <code className="command">{s.command}</code>
                    {s.variables.length > 0 && (
                      <div className="row wrap" style={{ gap: 6 }}>
                        <span className="muted small">{tr.workspace.variables}</span>
                        {s.variables.map((v) => (
                          <span key={v} className="chip mono small ok">
                            {`{{${v}}}`}
                          </span>
                        ))}
                      </div>
                    )}
                    <div className="card-foot">
                      <button type="button" className="primary" onClick={() => onExecuteSnippet(s)}>
                        <IconPlay size={14} />
                        {tr.common.run2}
                      </button>
                      <button type="button" className="ghost" onClick={() => editItem(s)}>
                        {tr.common.edit}
                      </button>
                      <button
                        type="button"
                        className="ghost"
                        onClick={() => {
                          navigator.clipboard.writeText(s.command).catch(() => {});
                          notify(tr.common.copied, s.title, "info");
                        }}
                      >
                        <IconCopy size={13} />
                        {tr.common.copy}
                      </button>
                      <button type="button" className="stop" style={{ marginLeft: "auto" }} onClick={() => void handleDelete(s)}>
                        <IconTrash size={13} />
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>

        <form className="panel stack" onSubmit={handleSave}>
          <div className="row">
            <IconPlus size={15} className="ok" />
            <strong className="grow">{editingId ? tr.workspace.editRunbookSnippet : tr.workspace.newRunbookSnippet}</strong>
            {editingId && (
              <button type="button" className="ghost small" onClick={resetForm}>
                {tr.common.new}
              </button>
            )}
          </div>

          <label>
            {tr.common.title}
            <input
              required
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              placeholder={tr.workspace.eGRunQueueWorkerIn}
            />
          </label>

          <div className="row" style={{ gap: 8 }}>
            <label className="grow">
              {tr.workspace.category}
              <input
                value={category}
                onChange={(e) => setCategory(e.target.value)}
                placeholder="docker, artisan, sql, git..."
              />
            </label>
            <label className="grow">
              {tr.workspace.scope}
              <select value={projectScope} onChange={(e) => setProjectScope(e.target.value)}>
                <option value="global">Global</option>
                {projects.map((p) => (
                  <option key={p.id} value={String(p.id)}>
                    {p.name}
                  </option>
                ))}
              </select>
            </label>
          </div>

          <div className="row" style={{ gap: 8 }}>
            <label className="grow">
              {tr.workspace.whereToRun}
              <select value={target} onChange={(e) => setTarget(e.target.value as "terminal" | "container" | "clipboard")}>
                <option value="terminal">{tr.workspace.projectSystemTerminal}</option>
                <option value="container">{tr.workspace.insideAContainer}</option>
                <option value="clipboard">{tr.workspace.copyCommandOnly}</option>
              </select>
            </label>
            {target === "container" && (
              <label className="grow">
                {tr.workspace.composeService}
                <input
                  className="mono"
                  value={service}
                  onChange={(e) => setService(e.target.value)}
                  placeholder="app, php, api..."
                />
              </label>
            )}
          </div>

          <label>
            {tr.workspace.commandUseForDynamicFields}
            <textarea
              required
              rows={4}
              className="mono"
              value={command}
              onChange={(e) => setCommand(e.target.value)}
              placeholder={tr.workspace.phpArtisanQueueWorkQueueTries}
            />
          </label>

          {detectedVars.length > 0 && (
            <div className="row wrap" style={{ gap: 6 }}>
              <span className="muted small">{tr.workspace.detectedParameters}</span>
              {detectedVars.map((v) => (
                <span key={v} className="chip mono small ok">{`{{${v}}}`}</span>
              ))}
            </div>
          )}

          <label>
            {tr.workspace.descriptionOptional}
            <input
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder={tr.workspace.shortNoteOnWhenToUse}
            />
          </label>

          <label className="check">
            <input type="checkbox" checked={favorite} onChange={(e) => setFavorite(e.target.checked)} />
            {tr.workspace.pinAsFavoriteAtTop}
          </label>

          <div className="row end">
            <button type="submit" className="primary" disabled={saving}>
              <IconCheck size={14} />
              {saving ? tr.common.saving : editingId ? tr.workspace.updateSnippet : tr.workspace.saveSnippet}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
