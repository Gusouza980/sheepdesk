import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useMemo, useState } from "react";
import {
  IconAlert,
  IconCheck,
  IconCopy,
  IconExternalLink,
  IconGitBranch,
  IconRefresh,
  IconSparkles,
  IconTag,
  IconX,
} from "./Icons";

export type CommitItem = {
  hash: string;
  author: string;
  date: string;
  subject: string;
};

export type ReleaseInfo = {
  tag_name: string;
  name: string;
  url: string;
  draft: boolean;
  prerelease: boolean;
};

type Props = {
  projectId: number;
  projectName: string;
  currentBranch: string | null;
  close: () => void;
  openSettings: () => void;
};

function buildCommitListMarkdown(commits: CommitItem[], fromRef: string, toRef: string): string {
  const rangeLabel = fromRef ? `${fromRef}..${toRef}` : toRef;
  const lines = [`## Alterações (${rangeLabel})`, ""];
  if (commits.length === 0) {
    lines.push("- Nenhum commit listado neste intervalo.");
  } else {
    for (const commit of commits) {
      lines.push(`- ${commit.subject} (\`${commit.hash.slice(0, 7)}\`) — ${commit.author}`);
    }
  }
  return lines.join("\n");
}

export default function ReleaseModal({ projectId, projectName, currentBranch, close, openSettings }: Props) {
  const [tags, setTags] = useState<string[]>([]);
  const [tagsLoaded, setTagsLoaded] = useState(false);
  const [loadingTags, setLoadingTags] = useState(true);

  const [fromRef, setFromRef] = useState("");
  const [toRef, setToRef] = useState("HEAD");

  const [commits, setCommits] = useState<CommitItem[]>([]);
  const [loadingCommits, setLoadingCommits] = useState(false);

  const [tagName, setTagName] = useState("");
  const [releaseName, setReleaseName] = useState("");
  const [target, setTarget] = useState(currentBranch ?? "");
  const [body, setBody] = useState("");
  const [draft, setDraft] = useState(false);
  const [prerelease, setPrerelease] = useState(false);

  const [generating, setGenerating] = useState(false);
  const [publishing, setPublishing] = useState(false);
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState("");
  const [result, setResult] = useState<ReleaseInfo | null>(null);

  const busy = generating || publishing;

  useEffect(() => {
    let active = true;
    setLoadingTags(true);
    setTagsLoaded(false);
    setError("");
    invoke<string[]>("git_tags", { id: projectId })
      .then((list) => {
        if (!active) return;
        setTags(list);
        setFromRef(list[0] ?? "");
        setTagsLoaded(true);
      })
      .catch((e) => {
        if (!active) return;
        setTags([]);
        setFromRef("");
        setTagsLoaded(true);
        setError(String(e));
      })
      .finally(() => {
        if (active) setLoadingTags(false);
      });
    return () => {
      active = false;
    };
  }, [projectId]);

  const loadCommits = useCallback(
    async (base: string, head: string) => {
      setLoadingCommits(true);
      try {
        const list = await invoke<CommitItem[]>("git_range_commits", {
          id: projectId,
          fromRef: base,
          toRef: head,
        });
        setCommits(list);
      } catch (e) {
        setCommits([]);
        setError(String(e));
      } finally {
        setLoadingCommits(false);
      }
    },
    [projectId],
  );

  useEffect(() => {
    if (!tagsLoaded) return;
    void loadCommits(fromRef, toRef);
  }, [tagsLoaded, fromRef, toRef, loadCommits]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        close();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [close, busy]);

  const toRefOptions = useMemo(() => {
    const opts: Array<{ value: string; label: string }> = [
      { value: "HEAD", label: currentBranch ? `HEAD (${currentBranch})` : "HEAD" },
    ];
    if (currentBranch && currentBranch !== "HEAD") {
      opts.push({ value: currentBranch, label: currentBranch });
    }
    for (const tag of tags) {
      if (tag !== "HEAD" && tag !== currentBranch) {
        opts.push({ value: tag, label: tag });
      }
    }
    return opts;
  }, [currentBranch, tags]);

  async function generateWithAi() {
    setGenerating(true);
    setError("");
    try {
      const changelog = await invoke<string>("ai_generate_changelog", {
        id: projectId,
        fromRef,
        toRef,
      });
      setBody(changelog);
    } catch (e) {
      setError(String(e));
    } finally {
      setGenerating(false);
    }
  }

  function fillFromCommits() {
    setError("");
    setBody(buildCommitListMarkdown(commits, fromRef, toRef));
  }

  async function copyNotes() {
    if (!body.trim()) return;
    try {
      await navigator.clipboard.writeText(body);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2000);
    } catch (e) {
      setError(`Não foi possível copiar as notas: ${String(e)}`);
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    const cleanTag = tagName.trim();
    if (!cleanTag) return;

    setPublishing(true);
    setError("");
    setResult(null);
    try {
      const created = await invoke<ReleaseInfo>("forge_create_release", {
        id: projectId,
        tag: cleanTag,
        name: releaseName.trim() || cleanTag,
        body,
        target: target.trim() || null,
        draft,
        prerelease,
      });
      setResult(created);
    } catch (e) {
      setError(String(e));
    } finally {
      setPublishing(false);
    }
  }

  return (
    <div className="overlay" onClick={(e) => e.target === e.currentTarget && !busy && close()}>
      <form
        className="modal wide release-modal"
        role="dialog"
        aria-modal="true"
        aria-label={`Publicar Release — ${projectName}`}
        onSubmit={(e) => void submit(e)}
      >
        <div className="row">
          <IconTag size={18} className="ok" />
          <div className="grow">
            <h2>Publicar Release</h2>
            <div className="small muted">{projectName}</div>
          </div>
          {currentBranch && (
            <span className="chip mono">
              <IconGitBranch size={12} />
              {currentBranch}
            </span>
          )}
          <button type="button" className="ghost" aria-label="Fechar modal" disabled={busy} onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        <div className="toolbar-card release-range-bar">
          <label className="grow">
            Referência base (de)
            <select
              aria-label="Referência base"
              value={fromRef}
              disabled={loadingTags || busy}
              onChange={(e) => setFromRef(e.target.value)}
            >
              <option value="">Histórico completo (início)</option>
              {tags.map((tag) => (
                <option key={tag} value={tag}>
                  {tag}
                </option>
              ))}
            </select>
          </label>

          <label className="grow">
            Referência alvo (até)
            <select
              aria-label="Referência alvo"
              value={toRef}
              disabled={loadingTags || busy}
              onChange={(e) => setToRef(e.target.value)}
            >
              {toRefOptions.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </select>
          </label>

          <button
            type="button"
            className="ghost"
            title="Atualizar lista de commits do intervalo"
            aria-label="Atualizar commits"
            disabled={loadingCommits || loadingTags || busy}
            onClick={() => void loadCommits(fromRef, toRef)}
          >
            <IconRefresh size={14} />
          </button>
        </div>

        <div className="toolbar-card release-commits-preview">
          <div className="row" style={{ width: "100%" }}>
            <span className="pill">
              <IconGitBranch size={13} className="ok" />
              <span className="mono">{commits.length}</span>
              <span>{commits.length === 1 ? "commit" : "commits"} no intervalo</span>
            </span>
            <span className="small mono muted">
              {fromRef ? `${fromRef}..${toRef}` : toRef}
            </span>
            <span className="grow" />
            {loadingCommits && <span className="small muted">Carregando commits...</span>}
          </div>

          {!loadingCommits && commits.length === 0 ? (
            <div className="small muted">Nenhum commit encontrado entre as referências selecionadas.</div>
          ) : (
            <div className="release-commits-list">
              {commits.slice(0, 30).map((commit) => (
                <div key={commit.hash} className="row small release-commit-row">
                  <span className="mono ok">{commit.hash.slice(0, 7)}</span>
                  <span className="grow ellipsis" title={commit.subject}>
                    {commit.subject}
                  </span>
                  <span className="muted">{commit.author}</span>
                </div>
              ))}
              {commits.length > 30 && (
                <div className="small muted">...e mais {commits.length - 30} commit(s) neste intervalo.</div>
              )}
            </div>
          )}
        </div>

        <div className="row wrap">
          <label className="grow">
            Tag da release
            <input
              value={tagName}
              onChange={(e) => setTagName(e.target.value)}
              placeholder="v0.11.0"
              disabled={busy}
              required
              autoFocus
            />
          </label>

          <label className="grow">
            Título da release
            <input
              value={releaseName}
              onChange={(e) => setReleaseName(e.target.value)}
              placeholder="Release v0.11.0"
              disabled={busy}
            />
          </label>

          <label className="grow">
            Target (branch ou commit)
            <input
              value={target}
              onChange={(e) => setTarget(e.target.value)}
              placeholder="main ou SHA (opcional)"
              disabled={busy}
            />
          </label>
        </div>

        <div className="row wrap">
          <button type="button" className="start" disabled={busy || loadingTags} onClick={() => void generateWithAi()}>
            <IconSparkles size={14} />
            {generating ? "Gerando changelog..." : "✦ Gerar changelog com IA"}
          </button>
          <button
            type="button"
            disabled={busy || loadingCommits || commits.length === 0}
            onClick={fillFromCommits}
          >
            Montar lista dos commits
          </button>
          <span className="grow" />
          <button type="button" className="ghost" disabled={!body.trim()} onClick={() => void copyNotes()}>
            {copied ? <IconCheck size={14} className="ok" /> : <IconCopy size={14} />}
            {copied ? "Copiado!" : "Copiar notas"}
          </button>
        </div>

        <label>
          Notas da release (Markdown)
          <textarea
            rows={8}
            className="mono"
            spellCheck={false}
            value={body}
            disabled={busy}
            onChange={(e) => setBody(e.target.value)}
            placeholder="Descreva novidades, correções e mudanças da versão ou clique em '✦ Gerar changelog com IA'..."
          />
        </label>

        <div className="row wrap">
          <label className="check small">
            <input type="checkbox" checked={draft} disabled={busy} onChange={(e) => setDraft(e.target.checked)} />
            Salvar como rascunho (GitHub)
          </label>
          <label className="check small">
            <input
              type="checkbox"
              checked={prerelease}
              disabled={busy}
              onChange={(e) => setPrerelease(e.target.checked)}
            />
            Marcar como pre-release
          </label>
        </div>

        {error && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <pre className="grow">{error}</pre>
            <button
              type="button"
              onClick={() => {
                close();
                openSettings();
              }}
            >
              Configurar IA e Tokens
            </button>
          </div>
        )}

        {result && (
          <div className="banner success" role="status">
            <IconCheck size={16} />
            <div className="grow">
              <strong>Release {result.tag_name} criada!</strong>
              <div className="small">
                {result.name}
                {result.draft ? " · Rascunho" : ""}
                {result.prerelease ? " · Pre-release" : ""}
              </div>
            </div>
            {result.url && (
              <a
                href={result.url}
                className="pill ok-pill"
                onClick={(e) => {
                  e.preventDefault();
                  void openUrl(result.url);
                }}
              >
                <span>Abrir release</span>
                <IconExternalLink size={13} />
              </a>
            )}
          </div>
        )}

        <div className="row end">
          <button type="button" disabled={busy} onClick={close}>
            {result ? "Fechar" : "Cancelar"}
          </button>
          <button type="submit" className="primary" disabled={busy || !tagName.trim()}>
            <IconTag size={14} />
            {publishing ? "Publicando..." : "Publicar Release"}
          </button>
        </div>
      </form>
    </div>
  );
}
