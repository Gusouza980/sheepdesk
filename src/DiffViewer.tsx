import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import { api, FileChange } from "./api";
import { parseDiff } from "./diff";
import DiffView from "./DiffView";
import { IconX } from "./Icons";
import { tr } from "./i18n";

const CODES: Record<string, string> = { get M() { return tr.common.modified; }, get A() { return tr.common.added; }, get N() { return tr.common.new; }, get D() { return tr.common.removed; }, get R() { return tr.common.renamed; }, get U() { return tr.git.conflict; } };

type Props = {
  projectId: number;
  files: FileChange[];
  path: string;
  select: (path: string) => void;
  stage: (files: FileChange[], staged: boolean) => void;
  /** Muda quando o repositório é relido, para o diff acompanhar as edições. */
  revision: unknown;
  close: () => void;
};

export default function DiffViewer({ projectId, files, path, select, stage, revision, close }: Props) {
  const index = Math.max(0, files.findIndex((f) => f.path === path));
  const file = files[index];
  const [split, setSplit] = useState(() => (localStorage.getItem("diff.split") ?? String(window.innerWidth >= 1100)) === "true");
  const [full, setFull] = useState(false);
  const [wrap, setWrap] = useState(() => localStorage.getItem("diff.wrap") !== "false");
  const [side, setSide] = useState<"worktree" | "staged">("worktree");
  const [text, setText] = useState<{ key: string; value: string; error?: boolean } | null>(null);
  const [counts, setCounts] = useState<Record<string, [number, number]>>({});
  const body = useRef<HTMLDivElement>(null);
  const root = useRef<HTMLDivElement>(null);

  // Um arquivo marcado em parte tem duas diferenças; os demais, uma.
  const partial = !!file && file.staged && file.unstaged;
  const staged = !!file && (partial ? side === "staged" : file.staged);
  const key = file ? `${file.path}|${staged}|${full}` : "";

  useEffect(() => root.current?.focus(), []);
  useEffect(() => {
    body.current?.scrollTo(0, 0);
  }, [key]);

  useEffect(() => {
    api.gitLineCounts(projectId).then(setCounts, () => {});
  }, [projectId, revision]);

  useEffect(() => {
    if (!file) return;
    let current = true;
    api.gitDiff(projectId, file.path, file.orig, staged, file.untracked && !file.staged, full).then(
      (value) => current && setText({ key, value }),
      (e) => current && setText({ key, value: String(e), error: true }),
    );
    return () => {
      current = false;
    };
  }, [projectId, key, revision]);

  const ready = text?.key === key ? text : null;
  const parsed = useMemo(() => (ready && !ready.error && file ? parseDiff(ready.value, file.path) : null), [ready?.value, key]);

  if (!file) return null;

  const go = (step: number) => {
    const next = files[(index + step + files.length) % files.length];
    select(next.path);
  };

  /** Pula para a alteração anterior ou seguinte, deixando algumas linhas de contexto acima. */
  function jump(step: number) {
    const box = body.current!;
    const tops = [...box.querySelectorAll<HTMLElement>("[data-change]")].map((el) => Math.max(0, el.offsetTop - 60));
    const target = step > 0 ? tops.find((t) => t > box.scrollTop + 4) : [...tops].reverse().find((t) => t < box.scrollTop - 4);
    if (target !== undefined) box.scrollTo({ top: target });
  }

  function onKeyDown(e: React.KeyboardEvent) {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    if (e.key === "Escape") return close();
    const actions: Record<string, () => void> = {
      j: () => go(1),
      k: () => go(-1),
      n: () => jump(1),
      p: () => jump(-1),
      " ": () => stage([file], file.unstaged),
    };
    // A barra de espaço em um botão ou caixa continua fazendo o papel dela.
    if (e.key === " " && (e.target as HTMLElement).closest("button, input")) return;
    if (actions[e.key]) {
      e.preventDefault();
      actions[e.key]();
    }
  }

  const toggle = (name: string, value: boolean, set: (v: boolean) => void) => {
    localStorage.setItem(name, String(value));
    set(value);
  };

  const folders = new Map<string, FileChange[]>();
  for (const f of files) {
    const folder = f.path.slice(0, f.path.lastIndexOf("/") + 1);
    folders.set(folder, [...(folders.get(folder) ?? []), f]);
  }

  return (
    <div className="viewer" role="dialog" aria-label={tr.git.changes2} tabIndex={-1} ref={root} onKeyDown={onKeyDown}>
      <aside>
        <div className="row">
          <strong className="grow">{tr.common.changes(files.length)}</strong>
          <span className="muted small">{tr.git.selected(files.filter((f) => f.staged).length)}</span>
        </div>
        <div className="tree">
          {[...folders].map(([folder, list]) => (
            <Fragment key={folder}>
              {folder && <div className="folder mono muted">{folder}</div>}
              {list.map((f) => (
                <div key={f.path} className={"entry" + (f === file ? " active" : "")}>
                  <input
                    type="checkbox"
                    aria-label={tr.git.includeInTheCommit(f.path)}
                    checked={f.staged && !f.unstaged}
                    ref={(el) => {
                      if (el) el.indeterminate = f.staged && f.unstaged;
                    }}
                    onChange={() => stage([f], f.unstaged)}
                  />
                  <button title={f.path} onClick={() => select(f.path)}>
                    <span className={"badge " + f.code} title={CODES[f.code]}>
                      {f.code}
                    </span>
                    <span className="name grow">{f.path.slice(folder.length)}</span>
                    {(counts[f.path]?.[0] || counts[f.path]?.[1]) ? (
                      <span className="stat mono">
                        <b className="plus">+{counts[f.path][0]}</b> <b className="minus">−{counts[f.path][1]}</b>
                      </span>
                    ) : null}
                  </button>
                </div>
              ))}
            </Fragment>
          ))}
        </div>
        <div className="muted small">
          <kbd>j</kbd> {tr.git.kFileNPHunkSpace}
        </div>
      </aside>

      <section>
        <header>
          <div className="grow">
            <div className="mono wrap">
              {file.orig && <span className="muted">{file.orig} → </span>}
              <span className="muted">{file.path.slice(0, file.path.lastIndexOf("/") + 1)}</span>
              <strong>{file.path.split("/").pop()}</strong>
            </div>
            <div className="small muted">
              {CODES[file.code] ?? file.code}
              {parsed && parsed.added + parsed.removed > 0 && (
                <>
                  {" · "}
                  <b className="plus">+{parsed.added}</b> <b className="minus">−{parsed.removed}</b>
                </>
              )}
            </div>
          </div>
          {partial && (
            <div className="segmented" role="group" aria-label={tr.git.whichDiff}>
              <button className={side === "worktree" ? "active" : ""} onClick={() => setSide("worktree")}>
                {tr.git.unstaged}
              </button>
              <button className={side === "staged" ? "active" : ""} onClick={() => setSide("staged")}>
                {tr.git.staged}
              </button>
            </div>
          )}
          <div className="segmented" role="group" aria-label={tr.common.layout}>
            <button className={split ? "active" : ""} onClick={() => toggle("diff.split", true, setSplit)}>
              {tr.common.sideBySide}
            </button>
            <button className={split ? "" : "active"} onClick={() => toggle("diff.split", false, setSplit)}>
              {tr.common.unified}
            </button>
          </div>
          <label className="check small">
            <input type="checkbox" checked={full} disabled={file.untracked} onChange={(e) => setFull(e.target.checked)} />
            {tr.git.wholeFile}
          </label>
          <label className="check small">
            <input type="checkbox" checked={wrap} onChange={(e) => toggle("diff.wrap", e.target.checked, setWrap)} />
            {tr.common.wrapLines}
          </label>
          <button aria-label={tr.git.previousFile} title={tr.git.previousFileK} onClick={() => go(-1)}>
            ↑
          </button>
          <button aria-label={tr.git.nextFile} title={tr.git.nextFileJ} onClick={() => go(1)}>
            ↓
          </button>
          <button onClick={close}>
            <IconX size={14} />
            {tr.common.close}
          </button>
        </header>

        <div className={"code-view" + (split ? " split" : "") + (wrap ? " wrap-lines" : "")} ref={body}>
          {!ready && <div className="empty muted">{tr.common.loading}</div>}
          {ready?.error && <pre className="error">{ready.value}</pre>}
          {parsed && <DiffView key={key} parsed={parsed} split={split} />}
        </div>
      </section>
    </div>
  );
}
