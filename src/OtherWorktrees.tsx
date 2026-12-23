import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { IconFolder, IconGitBranch, IconTerminal } from "./Icons";
import { GENERAL, openTerminal } from "./terminals";
import { decimal, tr } from "./i18n";

type ExternalWorktree = {
  path: string;
  branch: string | null;
  head: string;
  repo_name: string;
  repo_path: string;
  project_id: number | null;
  origin: string;
  changed_files: number | null;
};

function formatSize(bytes: number): string {
  if (bytes >= 1024 ** 3) return `${decimal(bytes / 1024 ** 3, 1)} GB`;
  if (bytes >= 1024 ** 2) return `${Math.round(bytes / 1024 ** 2)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

type Props = {
  projectFilter: string;
  /** Muda a cada "Atualizar" da aba. */
  refreshKey: number;
  onFocusTerminal: (projectId: number, key: number) => void;
};

export default function OtherWorktrees({ projectFilter, refreshKey, onFocusTerminal }: Props) {
  const [list, setList] = useState<ExternalWorktree[] | null>(null);
  const [error, setError] = useState("");
  const [sizes, setSizes] = useState<Record<string, number>>({});
  const [copied, setCopied] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    setError("");
    (async () => {
      try {
        const found = (await invoke<ExternalWorktree[]>("ai_external_worktrees")) ?? [];
        if (!active) return;
        setList(found);
        // Um por vez: medir vários GB em paralelo disputa o disco.
        for (const wt of found) {
          const size = await invoke<number | null>("ai_external_worktree_size", { path: wt.path }).catch(() => null);
          if (!active) return;
          if (size != null) setSizes((prev) => ({ ...prev, [wt.path]: size }));
        }
      } catch (e) {
        if (active) setError(String(e));
      }
    })();
    return () => {
      active = false;
    };
  }, [refreshKey]);

  function openIn(wt: ExternalWorktree) {
    const projectId = wt.project_id ?? GENERAL;
    const pty = openTerminal({
      projectId,
      title: `${wt.repo_name} · ${wt.branch ?? wt.head.slice(0, 7)}`,
      shell: "default",
      cwd: wt.path,
    });
    onFocusTerminal(projectId, pty.key);
  }

  function copy(path: string) {
    navigator.clipboard.writeText(path).then(() => {
      setCopied(path);
      window.setTimeout(() => setCopied((cur) => (cur === path ? null : cur)), 1800);
    });
  }

  const visible = (list ?? []).filter((wt) => projectFilter === "all" || wt.project_id === Number(projectFilter));

  return (
    <section className="other-worktrees" aria-label={tr.worktrees.otherWorktrees}>
      <div className="other-worktrees-head">
        <h3>
          {tr.worktrees.otherWorktrees}
          {list && <span className="tab-count">{visible.length}</span>}
        </h3>
        <p className="muted small">
          {tr.worktrees.createdOutsideSheepdeskByClaudeApp}
        </p>
      </div>
      {error ? (
        <div className="banner danger">
          <span className="grow">{error}</span>
        </div>
      ) : list === null ? (
        <div className="muted small row">
          <span className="spinner" />
          {tr.worktrees.lookingForWorktrees}
        </div>
      ) : visible.length === 0 ? (
        <div className="muted small">{tr.worktrees.noWorktreesFound}</div>
      ) : (
        <div className="other-worktrees-list">
          {visible.map((wt) => (
            <article key={wt.path} className="card other-worktree">
              <div className="other-worktree-info">
                <div className="row other-worktree-title">
                  <strong>{wt.repo_name}</strong>
                  <span className="chip">{wt.origin}</span>
                  {wt.changed_files == null ? (
                    <span className="pill badge-warn">{tr.worktrees.couldNotRead}</span>
                  ) : wt.changed_files > 0 ? (
                    <span className="pill badge-warn">
                      {wt.changed_files} {wt.changed_files === 1 ? tr.worktrees.pendingChange : tr.worktrees.pendingChanges}
                    </span>
                  ) : (
                    <span className="pill ok-pill">{tr.worktrees.clean}</span>
                  )}
                  {sizes[wt.path] != null && <span className="chip mono">{formatSize(sizes[wt.path])}</span>}
                </div>
                <div className="other-worktree-line mono small">
                  <IconGitBranch size={12} />
                  <span>{wt.branch ?? tr.worktrees.detachedHeadAt(wt.head.slice(0, 7))}</span>
                </div>
                <div className="other-worktree-line mono small muted">
                  <IconFolder size={12} />
                  <span>{wt.path}</span>
                </div>
              </div>
              <div className="row">
                <button type="button" className="ghost" onClick={() => openIn(wt)}>
                  <IconTerminal size={14} />
                  Terminal
                </button>
                <button type="button" className="ghost" onClick={() => copy(wt.path)}>
                  {copied === wt.path ? tr.common.copied : tr.common.copyPath}
                </button>
              </div>
            </article>
          ))}
        </div>
      )}
    </section>
  );
}
