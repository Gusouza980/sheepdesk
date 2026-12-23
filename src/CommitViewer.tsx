import { useEffect, useMemo, useRef, useState } from "react";
import { api, CommitDetail } from "./api";
import { parseDiff } from "./diff";
import DiffView from "./DiffView";
import { IconCopy, IconGitBranch, IconRotateCcw, IconX } from "./Icons";
import { notify } from "./notifications";
import { tr } from "./i18n";

type Props = {
  projectId: number;
  hash: string;
  close: () => void;
  changed: () => void;
};

export default function CommitViewer({ projectId, hash, close, changed }: Props) {
  const [detail, setDetail] = useState<CommitDetail | null>(null);
  const [selected, setSelected] = useState("");
  const [diffText, setDiffText] = useState("");
  const [split, setSplit] = useState(() => (localStorage.getItem("diff.split") ?? String(window.innerWidth >= 1100)) === "true");
  const [wrap, setWrap] = useState(() => localStorage.getItem("diff.wrap") !== "false");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState("");
  const [confirming, setConfirming] = useState<"cherry-pick" | "revert" | null>(null);
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    root.current?.focus();
    setDetail(null);
    setError("");
    api.gitCommitDetail(projectId, hash).then(
      (d) => {
        setDetail(d);
        setSelected(d.files[0]?.path ?? "");
      },
      (e) => setError(String(e)),
    );
  }, [projectId, hash]);

  useEffect(() => {
    if (!selected) {
      setDiffText("");
      return;
    }
    let active = true;
    api.gitCommitDiff(projectId, hash, selected).then(
      (t) => active && setDiffText(t),
      (e) => active && setError(String(e)),
    );
    return () => {
      active = false;
    };
  }, [projectId, hash, selected]);

  const parsed = useMemo(() => (diffText && selected ? parseDiff(diffText, selected) : null), [diffText, selected]);

  const toggle = (key: string, value: boolean, set: (v: boolean) => void) => {
    localStorage.setItem(key, String(value));
    set(value);
  };

  async function runAction(action: "cherry-pick" | "revert") {
    setConfirming(null);
    setBusy(action);
    setError("");
    try {
      const out = await api.gitCommitAction(projectId, hash, action);
      notify(tr.git.commit(action === "revert" ? tr.git.reverted : tr.git.applied), out || hash, "success");
      changed();
      close();
    } catch (e) {
      setError(String(e));
    }
    setBusy("");
  }

  return (
    <div
      className="viewer"
      role="dialog"
      aria-label={`Commit ${hash}`}
      tabIndex={-1}
      ref={root}
      onKeyDown={(e) => e.key === "Escape" && close()}
    >
      <aside>
        <div className="row">
          <strong className="grow">{tr.common.files(detail?.files.length ?? 0)}</strong>
          <span className="mono ok small">{hash.slice(0, 7)}</span>
        </div>
        <div className="tree">
          {detail?.files.map((f) => (
            <div key={f.path} className={"entry" + (f.path === selected ? " active" : "")}>
              <button title={f.path} onClick={() => setSelected(f.path)}>
                <span className={"badge " + f.code}>{f.code}</span>
                <span className="name grow">{f.path}</span>
                {(f.added > 0 || f.removed > 0) && (
                  <span className="stat mono">
                    <b className="plus">+{f.added}</b> <b className="minus">−{f.removed}</b>
                  </span>
                )}
              </button>
            </div>
          ))}
          {detail && !detail.files.length && <div className="muted small">{tr.git.commitWithNoChangedFiles}</div>}
        </div>
      </aside>

      <section>
        <header>
          <div className="grow" style={{ minWidth: 0 }}>
            <div className="wrap">
              <strong>{detail?.subject ?? tr.git.loadingCommit}</strong>
            </div>
            {detail && (
              <div className="muted small mono wrap">
                {detail.hash.slice(0, 10)} · {detail.author} · {detail.date}
              </div>
            )}
          </div>
          <div className="segmented" role="group" aria-label={tr.common.layout}>
            <button className={split ? "active" : ""} onClick={() => toggle("diff.split", true, setSplit)}>
              {tr.common.sideBySide}
            </button>
            <button className={split ? "" : "active"} onClick={() => toggle("diff.split", false, setSplit)}>
              {tr.common.unified}
            </button>
          </div>
          <label className="check small">
            <input type="checkbox" checked={wrap} onChange={(e) => toggle("diff.wrap", e.target.checked, setWrap)} />
            {tr.common.wrapLines}
          </label>
          <button
            type="button"
            onClick={() => navigator.clipboard.writeText(detail?.hash ?? hash).then(() => notify(tr.git.hashCopied, detail?.hash ?? hash, "info"))}
          >
            <IconCopy size={14} />
            Hash
          </button>
          <button type="button" disabled={!!busy} onClick={() => setConfirming("cherry-pick")}>
            <IconGitBranch size={14} />
            Cherry-pick
          </button>
          <button type="button" disabled={!!busy} onClick={() => setConfirming("revert")}>
            <IconRotateCcw size={14} />
            Revert
          </button>
          <button type="button" onClick={close}>
            <IconX size={14} />
            {tr.common.close}
          </button>
        </header>

        {error && (
          <div className="banner danger" style={{ margin: "10px 16px 0" }} role="alert">
            <pre className="grow">{error}</pre>
          </div>
        )}

        {confirming && (
          <div className="banner warning" style={{ margin: "10px 16px 0" }} role="alertdialog">
            <span className="grow">
              {tr.git.runGitOnCommitInCurrent(confirming, hash.slice(0, 8))}
            </span>
            <button className="primary" disabled={!!busy} onClick={() => runAction(confirming)}>
              {tr.common.confirm}
            </button>
            <button disabled={!!busy} onClick={() => setConfirming(null)}>
              {tr.common.cancel}
            </button>
          </div>
        )}

        <div className={"code-view" + (split ? " split" : "") + (wrap ? " wrap-lines" : "")}>
          {detail?.body && (
            <div className="note">
              <pre>{detail.body}</pre>
            </div>
          )}
          {parsed ? (
            <DiffView key={`${hash}:${selected}`} parsed={parsed} split={split} />
          ) : (
            <div className="empty muted">{detail ? tr.git.selectFileToSeeItsDiff : tr.common.loading}</div>
          )}
        </div>
      </section>
    </div>
  );
}
