import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ai } from "./ai";
import { api, BranchTarget, Commit, FileChange, GitBranch, GitStatus, Project, StashEntry } from "./api";
import CommitViewer from "./CommitViewer";
import ConflictResolverModal from "./ConflictResolverModal";
import CreatePrModal from "./CreatePrModal";
import ReleaseModal from "./ReleaseModal";
import WorktreesModal from "./WorktreesModal";
import { parseDiff } from "./diff";
import DiffView from "./DiffView";
import DiffViewer from "./DiffViewer";
import {
  IconAlert,
  IconArchive,
  IconCheck,
  IconGitBranch,
  IconLayers,
  IconLock,
  IconPlay,
  IconPlus,
  IconPullRequest,
  IconRefresh,
  IconSparkles,
  IconTag,
  IconTerminal,
  IconTrash,
  IconUnlock,
  IconX,
} from "./Icons";
import { tr } from "./i18n";

const branchKey = (b: BranchTarget) => `${b.remote ? "R" : "L"}:${b.name}`;
const shortName = (b: BranchTarget) => (b.remote && b.name.includes("/") ? b.name.slice(b.name.indexOf("/") + 1) : b.name);

export default function GitTab({
  project,
  openTerminal,
  openSettings,
}: {
  project: Project;
  openTerminal: () => void;
  openSettings: () => void;
}) {
  const id = project.id;
  const [status, setStatus] = useState<GitStatus | null | undefined>(undefined);
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [output, setOutput] = useState("");
  const [message, setMessage] = useState("");
  const [generatingCommit, setGeneratingCommit] = useState(false);
  const [viewing, setViewing] = useState<string | null>(null);
  const [viewingCommit, setViewingCommit] = useState<string | null>(null);
  const [stashOpen, setStashOpen] = useState(false);
  const [stashCount, setStashCount] = useState<number | null>(null);
  const [creatingPr, setCreatingPr] = useState(false);
  const [releaseOpen, setReleaseOpen] = useState(false);
  const [resolvingConflict, setResolvingConflict] = useState<string | null>(null);
  const [worktreesOpen, setWorktreesOpen] = useState(false);
  const [name, setName] = useState("");
  const [base, setBase] = useState("");
  const [selectedBranches, setSelectedBranches] = useState<Map<string, BranchTarget>>(new Map());
  const [deleting, setDeleting] = useState<BranchTarget[] | null>(null);
  const [cleaningMerged, setCleaningMerged] = useState(false);
  const [extraCommits, setExtraCommits] = useState<Commit[]>([]);
  const [hasMoreLog, setHasMoreLog] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const lastHead = useRef("");
  const working = useRef(false);
  // Marcações são aplicadas na tela na hora e enviadas ao Git em fila.
  const [staging, setStaging] = useState(0);
  const queue = useRef(Promise.resolve());
  const pending = useRef(0);
  const version = useRef(0);

  const reload = useCallback(async () => {
    const started = version.current;
    try {
      const next = await api.gitStatus(id);
      // Uma leitura anterior a uma marcação desfaria o que já está na tela.
      if (started === version.current) {
        setStatus(next);
        if (next) {
          const headKey = `${next.branch}|${next.log[0]?.hash ?? ""}`;
          if (headKey !== lastHead.current) {
            lastHead.current = headKey;
            setExtraCommits([]);
            setHasMoreLog(next.has_more_log);
          }
          const valid = new Set(next.branches.map(branchKey));
          const locked = new Set(next.locked_branches);
          setSelectedBranches((prev) => {
            const cleaned = new Map<string, BranchTarget>();
            for (const [k, v] of prev) {
              if (valid.has(k) && !locked.has(shortName(v))) cleaned.set(k, v);
            }
            return cleaned.size === prev.size ? prev : cleaned;
          });
        }
      }
      api.gitStashes(id).then(
        (list) => setStashCount(list.length),
        () => {},
      );
    } catch (e) {
      setStatus(null);
      setError(String(e));
    }
  }, [id]);

  useEffect(() => {
    lastHead.current = "";
    setSelectedBranches(new Map());
    setExtraCommits([]);
    setHasMoreLog(false);
    reload();
    // Acompanha o que muda no editor ou no terminal.
    const timer = setInterval(() => {
      if (!document.hidden && !working.current && !pending.current) reload();
    }, 5000);
    return () => clearInterval(timer);
  }, [reload]);

  function setStage(list: FileChange[], staged: boolean) {
    const paths = list.flatMap((f) => (f.orig ? [f.path, f.orig] : [f.path]));
    const chosen = new Set(list.map((f) => f.path));
    version.current++;
    setStatus((s) => s && { ...s, files: s.files.map((f) => (chosen.has(f.path) ? { ...f, staged, unstaged: !staged } : f)) });
    setError("");
    pending.current++;
    setStaging(pending.current);
    queue.current = queue.current.then(async () => {
      try {
        await api.gitStage(id, paths, staged);
      } catch (e) {
        setError(String(e));
      }
      // Só relê depois da última marcação da fila.
      if (pending.current === 1) {
        version.current++;
        await reload();
      }
      pending.current--;
      setStaging(pending.current);
    });
  }

  async function act(label: string, work: () => Promise<string | void>) {
    // Commit, troca de branch etc. esperam as marcações terminarem.
    await queue.current;
    working.current = true;
    setBusy(label);
    setError("");
    setOutput("");
    try {
      setOutput((await work()) || "");
    } catch (e) {
      setError(String(e));
    }
    await reload();
    working.current = false;
    setBusy("");
  }

  async function toggleLock(b: GitBranch) {
    const short = shortName(b);
    const nextLocked = !lockedSet.has(short);
    setError("");
    try {
      const updated = await api.gitToggleBranchLock(id, short, nextLocked);
      setStatus((s) => (s ? { ...s, locked_branches: updated } : s));
      if (nextLocked) {
        setSelectedBranches((prev) => {
          const next = new Map(prev);
          for (const [k, v] of next) {
            if (shortName(v) === short) next.delete(k);
          }
          return next;
        });
      }
    } catch (e) {
      setError(String(e));
    }
  }

  async function loadMoreCommits() {
    if (!status || loadingMore) return;
    setLoadingMore(true);
    setError("");
    try {
      const page = await api.gitLog(id, status.log.length + extraCommits.length, 20);
      setExtraCommits((prev) => [...prev, ...page.commits]);
      setHasMoreLog(page.has_more);
    } catch (e) {
      setError(String(e));
    }
    setLoadingMore(false);
  }

  async function generateCommit() {
    await queue.current;
    setGeneratingCommit(true);
    setError("");
    try {
      const generated = await ai.commitMessage(id);
      if (generated) setMessage(generated);
    } catch (e) {
      setError(String(e));
    }
    setGeneratingCommit(false);
  }

  if (status === undefined) return <div className="muted">{tr.git.readingTheRepository}</div>;
  if (status === null)
    return error ? (
      <div role="alert" className="banner danger">
        <IconAlert size={17} />
        <pre className="grow">{error}</pre>
        <button onClick={() => act(tr.git.refreshing, async () => {})}>{tr.common.tryAgain2}</button>
      </div>
    ) : (
      <div className="empty muted">{tr.git.thisProjectsFolderIsNotGit}</div>
    );

  const { files, branches } = status;
  const staged = files.filter((f) => f.staged);
  const locals = branches.filter((b) => !b.remote);
  const remotes = branches.filter((b) => b.remote);
  const lockedSet = new Set(status.locked_branches);
  const from = base && branches.some((b) => b.name === base) ? base : status.branch;
  const commits = [...status.log, ...extraCommits];

  const toggleSelect = (b: GitBranch) => {
    const k = branchKey(b);
    setSelectedBranches((prev) => {
      const next = new Map(prev);
      if (next.has(k)) next.delete(k);
      else next.set(k, { name: b.name, remote: b.remote });
      return next;
    });
  };

  const renderBranch = (b: GitBranch) => {
    const short = shortName(b);
    const locked = lockedSet.has(short);
    const protectedCurrent = !b.remote && b.current;
    const cantDelete = locked || protectedCurrent;
    const k = branchKey(b);
    return (
      <div key={k} className={"branch-row" + (locked ? " locked" : "")}>
        <input
          type="checkbox"
          aria-label={tr.git.selectBranch(b.name)}
          disabled={!!busy || cantDelete}
          checked={selectedBranches.has(k)}
          title={cantDelete ? (locked ? tr.git.branchProtectedByLock : tr.common.currentBranch) : tr.git.selectForDeletion}
          onChange={() => toggleSelect(b)}
        />
        <button
          className={"branch mono" + (b.current ? " active" : "")}
          disabled={!!busy || b.current}
          title={b.current ? tr.common.currentBranch : tr.git.switchTo(b.name)}
          onClick={() => act(tr.git.switchingBranch, () => api.gitSwitch(id, b.name, b.remote))}
        >
          {b.remote ? "" : b.current ? "● " : "○ "}
          {b.name}
        </button>
        <div className="branch-actions">
          <button
            type="button"
            className={"ghost" + (locked ? " lock-on" : "")}
            disabled={!!busy}
            aria-label={locked ? tr.git.removeLockFrom(short) : tr.git.protectWithALock(short)}
            title={locked ? tr.git.unlockProtectedFromDeletion(short) : tr.git.lockToPreventDeletion(short)}
            onClick={() => toggleLock(b)}
          >
            {locked ? <IconLock size={12} /> : <IconUnlock size={12} />}
          </button>
          <button
            type="button"
            className="ghost del-btn"
            disabled={!!busy || cantDelete}
            aria-label={tr.git.deleteBranch(b.name)}
            title={
              locked
                ? tr.git.branchIsLocked(short)
                : protectedCurrent
                  ? tr.git.currentBranchCannotBeDeleted
                  : tr.git.delete(b.remote ? tr.git.remoteBranch : tr.git.localBranch, b.name)
            }
            onClick={() => setDeleting([{ name: b.name, remote: b.remote }])}
          >
            <IconTrash size={12} />
          </button>
        </div>
      </div>
    );
  };

  return (
    <>
      <div className="toolbar-card">
        <button disabled={!!busy} onClick={() => act("Fetch", () => api.gitSync(id, "fetch"))}>
          <IconRefresh size={14} />
          Fetch
        </button>
        <button disabled={!!busy || !status.upstream} onClick={() => act("Pull", () => api.gitSync(id, "pull"))}>
          Pull ↓ {status.behind}
        </button>
        <button className={status.ahead > 0 ? "start" : ""} disabled={!!busy} onClick={() => act("Push", () => api.gitSync(id, "push"))}>
          {status.upstream ? `Push ↑ ${status.ahead}` : tr.git.publishBranch}
        </button>
        <button type="button" disabled={!!busy} onClick={() => setStashOpen(true)}>
          <IconArchive size={14} />
          Stashes{stashCount ? ` (${stashCount})` : ""}
        </button>
        <button type="button" disabled={!!busy} onClick={() => setWorktreesOpen(true)}>
          <IconLayers size={14} />
          Worktrees
        </button>
        <button type="button" disabled={!!busy || !status.branch} onClick={() => setCreatingPr(true)}>
          <IconPullRequest size={14} />
          {tr.git.createPr}
        </button>
        <button type="button" disabled={!!busy} onClick={() => setReleaseOpen(true)}>
          <IconTag size={14} />
          Release / Changelog
        </button>
        <span className="grow" />
        <span className="pill">
          {busy
            ? `${busy}...`
            : `${status.upstream ?? tr.git.noRemoteBranch} · git ${["Windows", "Linux"].includes(status.engine) ? status.engine : `WSL (${status.engine})`}`}
        </span>
      </div>

      {error && (
        <div role="alert" className="banner danger">
          <IconAlert size={17} />
          <pre className="grow">{error}</pre>
          <button onClick={openTerminal}>
            <IconTerminal size={14} />
            {tr.git.openTerminal}
          </button>
          <button className="ghost" onClick={() => setError("")}>
            <IconX size={14} />
            {tr.common.close}
          </button>
        </div>
      )}
      {output && (
        <div className="log">
          <pre>{output}</pre>
        </div>
      )}

      <div className="git">
        <section className="panel">
          <div className="panel-head">
            <strong className="row">
              <IconGitBranch size={15} className="ok" />
              Branches
            </strong>
            <span className="section-count">{branches.length}</span>
            <button
              type="button"
              className="pick"
              disabled={!!busy || !branches.length}
              title={tr.git.findAndDeleteBranchesThatAre}
              onClick={() => setCleaningMerged(true)}
            >
              <IconTrash size={12} />
              {tr.git.cleanUpMerged}
            </button>
          </div>

          {selectedBranches.size > 0 && (
            <div className="branch-bulk small">
              <span className="grow">
                {tr.git.selected2(selectedBranches.size)}
              </span>
              <button
                type="button"
                className="stop"
                disabled={!!busy}
                onClick={() => setDeleting([...selectedBranches.values()])}
              >
                <IconTrash size={12} />
                {tr.common.delete}
              </button>
              <button type="button" className="ghost" onClick={() => setSelectedBranches(new Map())}>
                {tr.common.clear}
              </button>
            </div>
          )}

          <div className="muted small">{tr.git.local(locals.length)}</div>
          <div className="branch-list">{locals.map(renderBranch)}</div>

          {remotes.length > 0 && (
            <>
              <div className="muted small">{tr.git.remote(remotes.length)}</div>
              <div className="branch-list">{remotes.map(renderBranch)}</div>
            </>
          )}

          <form
            className="stack"
            onSubmit={(e) => {
              e.preventDefault();
              act(tr.git.creatingBranch, async () => {
                await api.gitCreateBranch(id, name, from);
                setName("");
              });
            }}
          >
            <div className="muted small">{tr.git.newBranchFrom}</div>
            <select aria-label={tr.git.sourceBranch} value={from} onChange={(e) => setBase(e.target.value)}>
              {branches.map((b) => (
                <option key={branchKey(b)} value={b.name}>
                  {b.name}
                </option>
              ))}
            </select>
            <input aria-label={tr.common.newBranchName} className="mono" placeholder={tr.git.featureName} value={name} onChange={(e) => setName(e.target.value)} />
            <button disabled={!!busy || !name.trim() || !branches.length}>
              <IconPlus size={14} />
              {tr.git.createBranch}
            </button>
          </form>
        </section>

        <section className="panel changes">
          <div className="panel-head">
            <strong className="grow keep-text">{tr.common.changes(files.length)}</strong>
            <button disabled={!files.length} onClick={() => setViewing(files[0].path)}>
              {tr.git.viewChanges}
            </button>
            <button disabled={!!busy || !files.length} onClick={() => setStage(files.filter((f) => f.unstaged), true)}>
              {tr.git.selectAll}
            </button>
            <button disabled={!!busy || !staged.length} onClick={() => setStage(staged, false)}>
              {tr.git.deselect}
            </button>
          </div>
          <div className="files">
            {files.some((f) => f.conflict) && (
              <div className="banner warning small">
                <IconAlert size={15} />
                <span className="grow">{tr.git.thereAreFilesWithMergeConflicts}</span>
              </div>
            )}
            {files.map((f) => (
              <div key={f.path} className="file">
                <input
                  type="checkbox"
                  aria-label={tr.git.includeInTheCommit(f.path)}
                  disabled={!!busy}
                  checked={f.staged && !f.unstaged}
                  ref={(el) => {
                    if (el) el.indeterminate = f.staged && f.unstaged;
                  }}
                  onChange={() => setStage([f], f.unstaged)}
                />
                <span className={"badge " + f.code} title={f.conflict ? tr.git.conflict : ""}>
                  {f.code}
                </span>
                <button className="mono small wrap grow" title={tr.git.seeWhatChanged} onClick={() => setViewing(f.path)}>
                  {f.orig ? `${f.orig} → ` : ""}
                  {f.path}
                </button>
                {f.conflict && (
                  <button
                    type="button"
                    className="pick"
                    title={tr.git.openVisualConflictResolver}
                    onClick={() => setResolvingConflict(f.path)}
                  >
                    <IconSparkles size={12} />
                    {tr.git.resolveConflict}
                  </button>
                )}
              </div>
            ))}
            {!files.length && <div className="muted small">{tr.git.nothingToCommit}</div>}
          </div>
          <form
            className="stack"
            onSubmit={(e) => {
              e.preventDefault();
              act("Commit", async () => {
                await api.gitCommit(id, message);
                setMessage("");
              });
            }}
          >
            <div className="row">
              <span className="muted small grow">{tr.git.commitMessage}</span>
              <button
                type="button"
                className="pick"
                disabled={!!busy || generatingCommit || !staged.length}
                title={tr.git.generateMessageFromSelectedFiles}
                onClick={generateCommit}
              >
                <IconSparkles size={12} />
                {generatingCommit ? tr.git.generating : tr.git.generateWithAi}
              </button>
            </div>
            <textarea aria-label={tr.git.commitMessage} rows={3} placeholder={tr.git.commitMessage2} value={message} onChange={(e) => setMessage(e.target.value)} />
            <button className="primary" disabled={!!busy || staging > 0 || !staged.length || !message.trim()}>
              <IconCheck size={14} />
              {tr.git.commitFiles(staged.length)}
            </button>
          </form>
        </section>

        <section className="panel">
          <div className="panel-head">
            <strong>{tr.git.history}</strong>
            <span className="section-count">
              {commits.length}
              {hasMoreLog ? "+" : ""}
            </span>
          </div>
          <div className="commits-list">
            {commits.map((c, idx) => (
              <button
                key={`${c.hash}-${idx}`}
                type="button"
                className="commit-btn"
                title={tr.git.inspectThisCommitsFilesAndDiff}
                onClick={() => setViewingCommit(c.hash)}
              >
                <div className="wrap">{c.subject}</div>
                <div className="mono muted small">
                  <span className="ok">{c.hash}</span> · {c.author} · {c.date}
                </div>
              </button>
            ))}
            {!commits.length && <div className="muted small">{tr.git.noCommits}</div>}
          </div>
          {hasMoreLog && (
            <button type="button" className="dashed" disabled={loadingMore} onClick={loadMoreCommits}>
              {loadingMore ? tr.common.loading : tr.git.viewMoreCommits}
            </button>
          )}
        </section>
      </div>

      {viewing !== null && files.length > 0 && (
        <DiffViewer
          projectId={id}
          files={files}
          path={viewing}
          select={setViewing}
          stage={setStage}
          revision={status}
          close={() => setViewing(null)}
        />
      )}

      {viewingCommit && (
        <CommitViewer
          projectId={id}
          hash={viewingCommit}
          close={() => setViewingCommit(null)}
          changed={reload}
        />
      )}

      {stashOpen && (
        <StashModal
          projectId={id}
          hasChanges={files.length > 0}
          close={() => setStashOpen(false)}
          changed={reload}
        />
      )}

      {creatingPr && (
        <CreatePrModal
          projectId={id}
          headBranch={status.branch}
          branches={branches}
          close={() => setCreatingPr(false)}
          created={() => {
            setCreatingPr(false);
            reload();
          }}
        />
      )}

      {releaseOpen && (
        <ReleaseModal
          projectId={id}
          projectName={project.name}
          currentBranch={status.branch}
          close={() => setReleaseOpen(false)}
          openSettings={openSettings}
        />
      )}

      {resolvingConflict && (
        <ConflictResolverModal
          projectId={id}
          filePath={resolvingConflict}
          branch={status.branch}
          close={() => setResolvingConflict(null)}
          resolved={() => {
            void reload();
          }}
          openSettings={openSettings}
        />
      )}

      {deleting && (
        <DeleteBranchesModal
          targets={deleting}
          close={() => setDeleting(null)}
          confirm={(force) => {
            const list = deleting;
            setDeleting(null);
            act(tr.git.deletingBranches, async () => {
              const res = await api.gitDeleteBranches(id, list, force);
              setSelectedBranches(new Map());
              return res;
            });
          }}
        />
      )}

      {cleaningMerged && (
        <CleanMergedModal
          projectId={id}
          currentBranch={status.branch}
          close={() => setCleaningMerged(false)}
          confirm={(targets) => {
            setCleaningMerged(false);
            act(tr.git.cleaningUpMergedBranches, async () => {
              const res = await api.gitDeleteBranches(id, targets, false);
              setSelectedBranches(new Map());
              return res;
            });
          }}
        />
      )}

      {worktreesOpen && (
        <WorktreesModal
          projectId={id}
          projectPath={project.path}
          currentBranch={status.branch}
          branches={branches}
          close={() => setWorktreesOpen(false)}
          changed={() => {
            reload();
          }}
        />
      )}
    </>
  );
}

function StashModal({
  projectId,
  hasChanges,
  close,
  changed,
}: {
  projectId: number;
  hasChanges: boolean;
  close: () => void;
  changed: () => Promise<void>;
}) {
  const [stashes, setStashes] = useState<StashEntry[]>([]);
  const [message, setMessage] = useState("");
  const [untracked, setUntracked] = useState(true);
  const [selectedRef, setSelectedRef] = useState("");
  const [diffText, setDiffText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const load = useCallback(async () => {
    try {
      const list = await api.gitStashes(projectId);
      setStashes(list);
      setSelectedRef((cur) => (list.some((s) => s.index === cur) ? cur : (list[0]?.index ?? "")));
    } catch (e) {
      setError(String(e));
    }
  }, [projectId]);

  useEffect(() => {
    load();
  }, [load]);

  useEffect(() => {
    if (!selectedRef) {
      setDiffText("");
      return;
    }
    api.gitStashDiff(projectId, selectedRef).then(setDiffText, (e) => setError(String(e)));
  }, [projectId, selectedRef, stashes.length]);

  const parsed = useMemo(() => (diffText ? parseDiff(diffText, selectedRef || "stash") : null), [diffText, selectedRef]);

  async function saveStash(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError("");
    try {
      await api.gitStashSave(projectId, message, untracked);
      setMessage("");
      await load();
      await changed();
    } catch (err) {
      setError(String(err));
    }
    setBusy(false);
  }

  async function run(ref: string, action: "apply" | "pop" | "drop") {
    setBusy(true);
    setError("");
    try {
      await api.gitStashAction(projectId, ref, action);
      await load();
      await changed();
    } catch (err) {
      setError(String(err));
    }
    setBusy(false);
  }

  return (
    <div className="overlay">
      <div className="modal wide" role="dialog" aria-label={tr.git.gitStashes} onKeyDown={(e) => e.key === "Escape" && !busy && close()}>
        <div className="row">
          <IconArchive size={18} className="ok" />
          <h2 className="grow">{tr.git.stashManager}</h2>
          <button type="button" className="ghost" onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        <form className="toolbar-card" onSubmit={saveStash}>
          <input
            className="grow"
            placeholder={tr.git.stashDescriptionOptional}
            value={message}
            onChange={(e) => setMessage(e.target.value)}
          />
          <label className="check small">
            <input type="checkbox" checked={untracked} onChange={(e) => setUntracked(e.target.checked)} />
            {tr.git.includeUntracked}
          </label>
          <button className="primary" disabled={busy || !hasChanges}>
            <IconPlus size={14} />
            {tr.git.stashChanges}
          </button>
        </form>

        {error && (
          <div className="banner danger" role="alert">
            <pre className="grow">{error}</pre>
          </div>
        )}

        {!stashes.length ? (
          <div className="muted small">{tr.git.noStashesSavedInThisRepository}</div>
        ) : (
          <div className="stack">
            {stashes.map((s) => (
              <div key={s.index} className="stash-row">
                <button
                  type="button"
                  className={"branch mono grow" + (s.index === selectedRef ? " active" : "")}
                  onClick={() => setSelectedRef(s.index)}
                >
                  <span className="ok">{s.index}</span> · {s.message} <span className="muted">({s.date})</span>
                </button>
                <button type="button" disabled={busy} title={tr.git.applyAndKeepStash} onClick={() => run(s.index, "apply")}>
                  <IconPlay size={13} />
                  Apply
                </button>
                <button type="button" className="start" disabled={busy} title={tr.git.applyAndRemoveFromList} onClick={() => run(s.index, "pop")}>
                  Pop
                </button>
                <button type="button" className="stop" disabled={busy} title={tr.git.dropStash} onClick={() => run(s.index, "drop")}>
                  <IconTrash size={13} />
                </button>
              </div>
            ))}
          </div>
        )}

        {parsed && (
          <div style={{ maxHeight: "300px", overflow: "auto" }}>
            <DiffView key={selectedRef} parsed={parsed} split={false} />
          </div>
        )}

        <div className="row end">
          <button type="button" disabled={busy} onClick={close}>
            {tr.common.close}
          </button>
        </div>
      </div>
    </div>
  );
}

function DeleteBranchesModal({
  targets,
  close,
  confirm,
}: {
  targets: BranchTarget[];
  close: () => void;
  confirm: (force: boolean) => void;
}) {
  const [force, setForce] = useState(false);
  const hasLocal = targets.some((t) => !t.remote);
  const hasRemote = targets.some((t) => t.remote);

  return (
    <div className="overlay">
      <div className="modal" role="alertdialog" aria-label={tr.git.deleteBranches} onKeyDown={(e) => e.key === "Escape" && close()}>
        <h2>{tr.common.delete} {targets.length === 1 ? "branch" : `${targets.length} branches`}?</h2>
        {hasRemote && (
          <div className="banner warning small">
            <IconAlert size={16} />
            <span>{tr.git.selectedRemoteBranchesWillBeDeleted}</span>
          </div>
        )}
        <div className="branch-pick-list">
          {targets.map((t) => (
            <div key={branchKey(t)} className="row small">
              <span className="tag">{t.remote ? tr.git.remote2 : "local"}</span>
              <span className="mono wrap grow">{t.name}</span>
            </div>
          ))}
        </div>
        {hasLocal && (
          <label className="check small">
            <input type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} />
            {tr.git.forceLocalDeletionDEvenIf}
          </label>
        )}
        <div className="row end">
          <button type="button" onClick={close}>
            {tr.common.cancel}
          </button>
          <button type="button" className="stop" autoFocus onClick={() => confirm(force)}>
            <IconTrash size={14} />
            {tr.common.delete}
          </button>
        </div>
      </div>
    </div>
  );
}

function CleanMergedModal({
  projectId,
  currentBranch,
  close,
  confirm,
}: {
  projectId: number;
  currentBranch: string;
  close: () => void;
  confirm: (targets: BranchTarget[]) => void;
}) {
  const [includeRemote, setIncludeRemote] = useState(false);
  const [branches, setBranches] = useState<GitBranch[]>([]);
  const [chosen, setChosen] = useState<Set<string>>(new Set());
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError("");
    api.gitMergedBranches(projectId, includeRemote).then(
      (list) => {
        if (!active) return;
        setBranches(list);
        setChosen(new Set(list.map(branchKey)));
        setLoading(false);
      },
      (e) => {
        if (!active) return;
        setError(String(e));
        setLoading(false);
      },
    );
    return () => {
      active = false;
    };
  }, [projectId, includeRemote]);

  const toggle = (k: string) =>
    setChosen((prev) => {
      const next = new Set(prev);
      if (!next.delete(k)) next.add(k);
      return next;
    });

  const targets = branches.filter((b) => chosen.has(branchKey(b))).map((b) => ({ name: b.name, remote: b.remote }));

  return (
    <div className="overlay">
      <div className="modal" role="dialog" aria-label={tr.git.cleanUpMergedBranches} onKeyDown={(e) => e.key === "Escape" && close()}>
        <h2>{tr.git.cleanUpMergedBranches2}</h2>
        <div className="muted small">
          {tr.git.branchesAlreadyMergedIntoCurrentBranch(currentBranch)}
        </div>
        <label className="check small">
          <input type="checkbox" checked={includeRemote} onChange={(e) => setIncludeRemote(e.target.checked)} />
          {tr.git.includeRemoteBranches}
        </label>
        {loading && <div className="muted small">{tr.git.checkingMergedBranches}</div>}
        {error && <pre className="error small">{error}</pre>}
        {!loading && !error && !branches.length && (
          <div className="muted small">{tr.git.noEligibleBranchesAlreadyMergedInto(currentBranch)}</div>
        )}
        {!loading && branches.length > 0 && (
          <div className="branch-pick-list">
            {branches.map((b) => {
              const k = branchKey(b);
              return (
                <label key={k} className="check small">
                  <input type="checkbox" checked={chosen.has(k)} onChange={() => toggle(k)} />
                  <span className="tag">{b.remote ? tr.git.remote2 : "local"}</span>
                  <span className="mono wrap">{b.name}</span>
                </label>
              );
            })}
          </div>
        )}
        <div className="row end">
          <button type="button" onClick={close}>
            {tr.common.cancel}
          </button>
          <button type="button" className="stop" disabled={!targets.length || loading} onClick={() => confirm(targets)}>
            <IconTrash size={14} />
            {tr.git.deleteMerged(targets.length || "")}
          </button>
        </div>
      </div>
    </div>
  );
}
