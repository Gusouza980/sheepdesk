import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { Project } from "./api";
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
    title: "Limpar caches Laravel (optimize:clear)",
    category: "artisan",
    description: "Limpa configurações, rotas, views e cache no container",
    command: "php artisan optimize:clear",
    target: "container",
    service: "app",
    favorite: true,
  },
  {
    project_id: null,
    title: "Reiniciar serviço Docker Compose",
    category: "docker",
    description: "Reinicia um serviço específico informando o nome",
    command: "docker compose restart {{service}}",
    target: "terminal",
    service: null,
    favorite: false,
  },
  {
    project_id: null,
    title: "Caçar processos na porta local",
    category: "rede",
    description: "Lista processos escutando na porta especificada",
    command: "lsof -i :{{porta}} || ss -tulnp | grep :{{porta}}",
    target: "terminal",
    service: null,
    favorite: false,
  },
  {
    project_id: null,
    title: "Inspecionar últimas linhas de log de serviço",
    category: "docker",
    description: "Exibe as últimas N linhas do container escolhido",
    command: "docker compose logs --tail={{linhas}} {{service}}",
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
      if (v === "linhas") initial[v] = "100";
      else if (v === "porta") initial[v] = "8000";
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
        aria-label={`Executar ${snippet.title}`}
        onSubmit={submit}
        onKeyDown={(e) => e.key === "Escape" && close()}
      >
        <div className="row">
          <IconTerminal size={17} className="ok" />
          <h2 className="grow" style={{ margin: 0 }}>
            {snippet.title}
          </h2>
          <button type="button" className="ghost icon-btn" aria-label="Fechar" onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        {snippet.description && <div className="muted small">{snippet.description}</div>}

        {snippet.target !== "clipboard" && projects.length > 0 && (
          <label>
            Projeto de execução
            <select value={projectId ?? ""} onChange={(e) => setProjectId(e.target.value ? Number(e.target.value) : null)}>
              <option value="">Terminal geral do sistema</option>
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
            Variável <span className="mono ok">{`{{${v}}}`}</span>
            <input
              autoFocus={idx === 0}
              required
              className="mono"
              value={values[v] ?? ""}
              onChange={(e) => setValues((prev) => ({ ...prev, [v]: e.target.value }))}
              placeholder={`Valor para ${v}`}
            />
          </label>
        ))}

        <div>
          <div className="muted small" style={{ marginBottom: 4 }}>
            Pré-visualização do comando:
          </div>
          <code className="command">{finalCommand}</code>
        </div>

        <div className="row end">
          <button type="button" onClick={close}>
            Cancelar
          </button>
          <button type="submit" className="primary">
            <IconPlay size={14} />
            {snippet.target === "clipboard" ? "Copiar comando" : "Executar agora"}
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
  const [category, setCategory] = useState("geral");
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
    setCategory("geral");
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
      notify("Snippet salvo", title, "success");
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
      notify("Snippet removido", item.title, "info");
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
      notify("Exemplos adicionados", `${STARTER_SNIPPETS.length} runbooks iniciais criados.`, "success");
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
          <strong>Biblioteca de Snippets &amp; Runbooks</strong>
          <span className="muted small">Acessível em qualquer lugar pelo Ctrl+K</span>
        </div>

        <div className="side-search" style={{ minWidth: 220 }}>
          <IconSearch size={13} />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Buscar snippet ou comando..."
            aria-label="Buscar snippets"
          />
        </div>

        <select aria-label="Filtrar por categoria" value={categoryFilter} onChange={(e) => setCategoryFilter(e.target.value)}>
          {categories.map((c) => (
            <option key={c} value={c}>
              {c === "all" ? "Todas as categorias" : c}
            </option>
          ))}
        </select>

        {snippets.length === 0 && (
          <button type="button" className="start" disabled={seeding} onClick={() => void seedStarters()}>
            <IconSparkles size={14} />
            {seeding ? "Inserindo..." : "Inserir exemplos"}
          </button>
        )}

        <button type="button" className="ghost" disabled={loading} onClick={() => void load()}>
          <IconRefresh size={14} />
          Atualizar
        </button>
      </div>

      {error && (
        <div className="banner danger small" role="alert">
          <span>{error}</span>
        </div>
      )}

      <div className="snippets-grid">
        <div className="stack">
          {filtered.length === 0 && !loading ? (
            <div className="empty">
              <IconTerminal size={24} className="muted" />
              <strong>Nenhum snippet salvo ainda</strong>
              <p className="muted small">
                Crie comandos reutilizáveis com variáveis como <code className="mono">{`{{service}}`}</code> ou <code className="mono">{`{{id}}`}</code> e dispare direto no terminal pelo <kbd>Ctrl+K</kbd>.
              </p>
            </div>
          ) : (
            <div className="card-stack">
              {filtered.map((s) => {
                const projName = s.project_id ? projects.find((p) => p.id === s.project_id)?.name : null;
                return (
                  <div key={s.id} className="panel stack" style={{ padding: 12 }}>
                    <div className="row wrap">
                      {s.favorite && <span className="pill ok-pill">Favorito</span>}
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
                        <span className="muted small">Variáveis:</span>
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
                        Executar
                      </button>
                      <button type="button" className="ghost" onClick={() => editItem(s)}>
                        Editar
                      </button>
                      <button
                        type="button"
                        className="ghost"
                        onClick={() => {
                          navigator.clipboard.writeText(s.command).catch(() => {});
                          notify("Copiado", s.title, "info");
                        }}
                      >
                        <IconCopy size={13} />
                        Copiar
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
            <strong className="grow">{editingId ? "Editar Runbook / Snippet" : "Novo Runbook / Snippet"}</strong>
            {editingId && (
              <button type="button" className="ghost small" onClick={resetForm}>
                Novo
              </button>
            )}
          </div>

          <label>
            Título
            <input
              required
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              placeholder="Ex.: Rodar queue worker em debug"
            />
          </label>

          <div className="row" style={{ gap: 8 }}>
            <label className="grow">
              Categoria
              <input
                value={category}
                onChange={(e) => setCategory(e.target.value)}
                placeholder="docker, artisan, sql, git..."
              />
            </label>
            <label className="grow">
              Escopo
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
              Onde executar
              <select value={target} onChange={(e) => setTarget(e.target.value as "terminal" | "container" | "clipboard")}>
                <option value="terminal">Terminal do projeto / sistema</option>
                <option value="container">Dentro de um container</option>
                <option value="clipboard">Apenas copiar comando</option>
              </select>
            </label>
            {target === "container" && (
              <label className="grow">
                Serviço do compose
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
            Comando (use <code className="mono">{`{{variavel}}`}</code> para campos dinâmicos)
            <textarea
              required
              rows={4}
              className="mono"
              value={command}
              onChange={(e) => setCommand(e.target.value)}
              placeholder="php artisan queue:work --queue={{fila}} --tries={{tentativas}}"
            />
          </label>

          {detectedVars.length > 0 && (
            <div className="row wrap" style={{ gap: 6 }}>
              <span className="muted small">Parâmetros detectados:</span>
              {detectedVars.map((v) => (
                <span key={v} className="chip mono small ok">{`{{${v}}}`}</span>
              ))}
            </div>
          )}

          <label>
            Descrição (opcional)
            <input
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder="Breve resumo de quando usar"
            />
          </label>

          <label className="check">
            <input type="checkbox" checked={favorite} onChange={(e) => setFavorite(e.target.checked)} />
            Fixar como favorito no topo
          </label>

          <div className="row end">
            <button type="submit" className="primary" disabled={saving}>
              <IconCheck size={14} />
              {saving ? "Salvando..." : editingId ? "Atualizar snippet" : "Salvar snippet"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
