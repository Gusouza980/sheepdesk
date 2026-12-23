import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { IconAlert, IconCheck, IconCopy, IconFolder, IconGitBranch, IconPlus, IconRefresh, IconTrash, IconX } from "./Icons";
import { notify } from "./notifications";
import { tr } from "./i18n";

export type Worktree = {
  path: string;
  head: string;
  branch: string | null;
  bare: boolean;
  main: boolean;
};

type Props = {
  projectId: number;
  projectPath: string;
  currentBranch: string;
  branches: { name: string; remote: boolean }[];
  close: () => void;
  changed: () => void;
};

function slugifyBranch(raw: string): string {
  return raw
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .trim()
    .toLowerCase()
    .replace(/[\s_]+/g, "-")
    .replace(/[^a-z0-9./-]+/g, "-")
    .replace(/\/+/g, "/")
    .replace(/-+/g, "-")
    .replace(/\.{2,}/g, ".")
    .replace(/\/-|-\//g, "/")
    .replace(/^[./-]+|[./-]+$/g, "");
}

function suggestSiblingPath(projectPath: string, branchName: string): string {
  const cleanBase = projectPath.replace(/[\\/]+$/, "");
  const slug = slugifyBranch(branchName);
  const suffix = slug.replace(/\//g, "-").replace(/-+/g, "-").replace(/^-+|-+$/g, "");
  if (!cleanBase || !suffix) return "";
  return `${cleanBase}-${suffix}`;
}

export default function WorktreesModal({ projectId, projectPath, currentBranch, branches, close, changed }: Props) {
  const [worktrees, setWorktrees] = useState<Worktree[]>([]);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [copiedPath, setCopiedPath] = useState<string | null>(null);
  const [confirmRemovePath, setConfirmRemovePath] = useState<string | null>(null);
  const [forceRemove, setForceRemove] = useState(false);

  const localBranches = useMemo(() => branches.filter((b) => !b.remote), [branches]);
  const remoteBranches = useMemo(() => branches.filter((b) => b.remote), [branches]);

  const [createBranch, setCreateBranch] = useState(true);
  const [newBranch, setNewBranch] = useState("");
  const [baseBranch, setBaseBranch] = useState(() => currentBranch || localBranches[0]?.name || "");
  const [existingBranch, setExistingBranch] = useState("");
  const [folderPath, setFolderPath] = useState("");
  const [pathEdited, setPathEdited] = useState(false);

  const copyTimer = useRef<number | null>(null);

  const loadWorktrees = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const list = await invoke<Worktree[]>("git_worktrees", { id: projectId });
      setWorktrees(list);
    } catch (e) {
      setError(String(e));
    }
    setLoading(false);
  }, [projectId]);

  useEffect(() => {
    loadWorktrees();
  }, [loadWorktrees]);

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape" && !busy) {
        e.preventDefault();
        close();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [busy, close]);

  useEffect(() => {
    return () => {
      if (copyTimer.current != null) window.clearTimeout(copyTimer.current);
    };
  }, []);

  const usedBranches = useMemo(() => {
    const set = new Set<string>();
    for (const wt of worktrees) {
      if (wt.branch) set.add(wt.branch);
    }
    return set;
  }, [worktrees]);

  const availableExistingBranches = useMemo(
    () => localBranches.filter((b) => !usedBranches.has(b.name)),
    [localBranches, usedBranches],
  );

  useEffect(() => {
    if (!existingBranch || !localBranches.some((b) => b.name === existingBranch)) {
      setExistingBranch(availableExistingBranches[0]?.name ?? localBranches[0]?.name ?? "");
    }
  }, [existingBranch, availableExistingBranches, localBranches]);

  const branchSlug = useMemo(() => slugifyBranch(newBranch), [newBranch]);
  const showSlugSuggestion = createBranch && Boolean(newBranch.trim()) && Boolean(branchSlug) && newBranch.trim() !== branchSlug;

  const activeBranchForPath = createBranch ? newBranch : existingBranch;
  const suggestedPath = useMemo(
    () => suggestSiblingPath(projectPath, activeBranchForPath),
    [projectPath, activeBranchForPath],
  );

  useEffect(() => {
    if (!pathEdited) {
      setFolderPath(suggestedPath);
    }
  }, [suggestedPath, pathEdited]);

  async function copyPath(path: string) {
    try {
      await navigator.clipboard.writeText(path);
      setCopiedPath(path);
      notify(tr.common.pathCopied, path, "info");
      if (copyTimer.current != null) window.clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => setCopiedPath(null), 1600);
    } catch (e) {
      setError(tr.worktrees.couldNotCopyPath(String(e)));
    }
  }

  async function handleAdd(e: React.FormEvent) {
    e.preventDefault();
    const targetBranch = createBranch ? newBranch.trim() : existingBranch.trim();
    const targetPath = folderPath.trim();
    if (!targetBranch || !targetPath) return;

    setBusy(true);
    setError("");
    try {
      await invoke<void>("git_worktree_add", {
        id: projectId,
        path: targetPath,
        branch: targetBranch,
        createBranch,
        base: createBranch ? baseBranch || null : null,
      });
      notify(tr.worktrees.worktreeCreated, `${targetBranch} → ${targetPath}`, "success");
      setNewBranch("");
      setFolderPath("");
      setPathEdited(false);
      await loadWorktrees();
      changed();
    } catch (err) {
      setError(String(err));
    }
    setBusy(false);
  }

  async function handleRemove(wt: Worktree, force = forceRemove) {
    if (wt.main) return;
    setBusy(true);
    setError("");
    try {
      await invoke<void>("git_worktree_remove", {
        id: projectId,
        path: wt.path,
        force,
      });
      setConfirmRemovePath(null);
      notify(tr.worktrees.worktreeRemoved, wt.path, "success");
      await loadWorktrees();
      changed();
    } catch (err) {
      setError(String(err));
    }
    setBusy(false);
  }

  const canSubmit =
    !busy &&
    Boolean(folderPath.trim()) &&
    (createBranch ? Boolean(newBranch.trim()) : Boolean(existingBranch) && !usedBranches.has(existingBranch));

  const baseOptions = useMemo(() => {
    if (!currentBranch || localBranches.some((b) => b.name === currentBranch)) return localBranches;
    return [{ name: currentBranch, remote: false }, ...localBranches];
  }, [currentBranch, localBranches]);

  return (
    <div className="overlay" onClick={(e) => e.target === e.currentTarget && !busy && close()}>
      <div className="modal wide worktrees-modal" role="dialog" aria-modal="true" aria-label={tr.worktrees.gitWorktrees}>
        <div className="row">
          <IconFolder size={18} className="ok" />
          <h2 className="grow">{tr.worktrees.gitWorktrees}</h2>
          <span className="pill">{worktrees.length}</span>
          <button type="button" className="ghost" disabled={loading || busy} onClick={loadWorktrees} title={tr.worktrees.refreshWorktrees}>
            {loading ? <span className="spinner" aria-hidden="true" /> : <IconRefresh size={14} />}
          </button>
          <button type="button" className="ghost" disabled={busy} onClick={close} aria-label={tr.common.close}>
            <IconX size={15} />
          </button>
        </div>

        {error && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <pre className="grow small">{error}</pre>
          </div>
        )}

        <section className="panel" aria-label={tr.worktrees.existingWorktrees}>
          <div className="panel-head">
            <strong className="small">{tr.worktrees.activeWorktrees}</strong>
            <label className="check small">
              <input type="checkbox" checked={forceRemove} disabled={busy} onChange={(e) => setForceRemove(e.target.checked)} />
              {tr.worktrees.forceF}
            </label>
          </div>

          {loading && !worktrees.length ? (
            <div className="row small muted">
              <span className="spinner" aria-hidden="true" />
              <span>{tr.worktrees.loadingWorktrees}</span>
            </div>
          ) : !worktrees.length ? (
            <div className="muted small">{tr.worktrees.noWorktreesFound}</div>
          ) : (
            <div className="stack worktrees-list">
              {worktrees.map((wt) => {
                const isMain = wt.main;
                const isConfirming = confirmRemovePath === wt.path;
                const isCopied = copiedPath === wt.path;
                const shortHash = wt.head ? wt.head.slice(0, 7) : "";

                return (
                  <div
                    key={wt.path}
                    className={"stash-row worktree-row" + (isMain ? " worktree-main" : "")}
                    style={
                      isMain
                        ? {
                            borderColor: "var(--accent-border)",
                            background: "linear-gradient(90deg, var(--accent-soft) 0%, var(--deep) 100%)",
                          }
                        : undefined
                    }
                  >
                    <div className="grow" style={{ minWidth: 220, display: "flex", flexDirection: "column", gap: 4 }}>
                      <div className="row" style={{ gap: 6 }}>
                        <IconGitBranch size={13} className={isMain ? "ok" : "muted"} />
                        <span className="mono small" style={{ fontWeight: 600 }}>
                          {wt.branch ?? (wt.bare ? "(bare)" : tr.worktrees.detachedHead)}
                        </span>
                        {shortHash && <span className="chip mono small">{shortHash}</span>}
                        {isMain && <span className="pill ok-pill">{tr.worktrees.main}</span>}
                        {wt.bare && <span className="tag">bare</span>}
                      </div>
                      <div className="mono small muted wrap">{wt.path}</div>
                    </div>

                    <div className="row" style={{ gap: 6 }}>
                      <button
                        type="button"
                        className="ghost small"
                        disabled={busy}
                        title={tr.common.copyWorktreePath}
                        onClick={() => copyPath(wt.path)}
                      >
                        {isCopied ? <IconCheck size={13} className="ok" /> : <IconCopy size={13} />}
                        {isCopied ? tr.common.copied : tr.common.copyPath}
                      </button>

                      {!isMain &&
                        (isConfirming ? (
                          <div className="row" style={{ gap: 6 }}>
                            <button type="button" className="stop small" disabled={busy} onClick={() => handleRemove(wt)}>
                              <IconTrash size={13} />
                              {forceRemove ? tr.worktrees.confirmF : tr.common.confirm}
                            </button>
                            <button type="button" className="ghost small" disabled={busy} onClick={() => setConfirmRemovePath(null)}>
                              {tr.common.cancel}
                            </button>
                          </div>
                        ) : (
                          <button
                            type="button"
                            className="stop small"
                            disabled={busy}
                            title={tr.worktrees.removeWorktree}
                            onClick={() => setConfirmRemovePath(wt.path)}
                          >
                            <IconTrash size={13} />
                            {tr.common.remove}
                          </button>
                        ))}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </section>

        <form className="panel worktree-form" onSubmit={handleAdd}>
          <div className="panel-head">
            <strong className="small">{tr.worktrees.addWorktree}</strong>
            <div className="segmented" role="group" aria-label={tr.worktrees.worktreeBranchType}>
              <button
                type="button"
                className={createBranch ? "active" : ""}
                disabled={busy}
                onClick={() => setCreateBranch(true)}
              >
                {tr.common.newBranch}
              </button>
              <button
                type="button"
                className={!createBranch ? "active" : ""}
                disabled={busy}
                onClick={() => setCreateBranch(false)}
              >
                {tr.worktrees.existingBranch}
              </button>
            </div>
          </div>

          {createBranch ? (
            <div className="row" style={{ alignItems: "flex-start", gap: 12 }}>
              <label className="grow" style={{ minWidth: 220 }}>
                {tr.common.newBranchName}
                <input
                  value={newBranch}
                  disabled={busy}
                  onChange={(e) => setNewBranch(e.target.value)}
                  placeholder={tr.worktrees.eGFeatNewFeature}
                />
                {showSlugSuggestion && (
                  <div className="row small" style={{ gap: 6 }}>
                    <span className="muted">{tr.worktrees.suggestedSlug}</span>
                    <button
                      type="button"
                      className="pick active mono"
                      onClick={() => setNewBranch(branchSlug)}
                      title={tr.worktrees.applySuggestedSlug}
                    >
                      {branchSlug}
                    </button>
                  </div>
                )}
              </label>

              <label style={{ minWidth: 200 }}>
                {tr.common.baseBranch}
                <select value={baseBranch} disabled={busy} onChange={(e) => setBaseBranch(e.target.value)}>
                  {baseOptions.map((b) => (
                    <option key={`local-${b.name}`} value={b.name}>
                      {b.name}
                    </option>
                  ))}
                  {remoteBranches.length > 0 && (
                    <optgroup label={tr.worktrees.remote}>
                      {remoteBranches.map((b) => (
                        <option key={`remote-${b.name}`} value={b.name}>
                          {b.name}
                        </option>
                      ))}
                    </optgroup>
                  )}
                  {baseOptions.length === 0 && <option value="">{tr.worktrees.currentHead}</option>}
                </select>
              </label>
            </div>
          ) : (
            <label>
              {tr.worktrees.existingLocalBranch}
              <select value={existingBranch} disabled={busy} onChange={(e) => setExistingBranch(e.target.value)}>
                {localBranches.length === 0 ? (
                  <option value="">{tr.worktrees.noLocalBranchesAvailable}</option>
                ) : (
                  localBranches.map((b) => {
                    const inUse = usedBranches.has(b.name);
                    return (
                      <option key={b.name} value={b.name} disabled={inUse}>
                        {b.name}
                        {inUse ? tr.worktrees.alreadyInUseInAnotherWorktree : ""}
                      </option>
                    );
                  })
                )}
              </select>
            </label>
          )}

          <label>
            {tr.worktrees.folderPath}
            <div className="row">
              <input
                className="grow mono"
                value={folderPath}
                disabled={busy}
                onChange={(e) => {
                  setPathEdited(true);
                  setFolderPath(e.target.value);
                }}
                placeholder={suggestedPath || `${projectPath.replace(/[\\/]+$/, "")}-worktree`}
              />
              {pathEdited && suggestedPath && folderPath !== suggestedPath && (
                <button
                  type="button"
                  className="pick"
                  disabled={busy}
                  onClick={() => {
                    setPathEdited(false);
                    setFolderPath(suggestedPath);
                  }}
                >
                  {tr.worktrees.restoreSuggestion}
                </button>
              )}
            </div>
          </label>

          <div className="row end">
            <button type="button" disabled={busy} onClick={close}>
              {tr.common.close}
            </button>
            <button type="submit" className="primary" disabled={!canSubmit}>
              {busy ? <span className="spinner" aria-hidden="true" /> : <IconPlus size={14} />}
              {busy ? tr.common.creating : tr.worktrees.createWorktree}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
