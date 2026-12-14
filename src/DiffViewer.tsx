import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import { api, FileChange } from "./api";
import { Line, pairLines, parseDiff, Row } from "./diff";

const LIMIT = 2000;
const CODES: Record<string, string> = { M: "Modificado", A: "Adicionado", N: "Novo", D: "Removido", R: "Renomeado", U: "Conflito" };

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
  const [showAll, setShowAll] = useState(false);
  const body = useRef<HTMLDivElement>(null);
  const root = useRef<HTMLDivElement>(null);

  // Um arquivo marcado em parte tem duas diferenças; os demais, uma.
  const partial = !!file && file.staged && file.unstaged;
  const staged = !!file && (partial ? side === "staged" : file.staged);
  const key = file ? `${file.path}|${staged}|${full}` : "";

  useEffect(() => root.current?.focus(), []);
  useEffect(() => {
    setShowAll(false);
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

  let budget = showAll ? Infinity : LIMIT;
  const cell = (line: Line | null, which: "old" | "new", start?: boolean) => (
    <>
      <span className={"num " + (line?.kind ?? "blank")} data-change={start || undefined}>{line?.[which] ?? ""}</span>
      <code className={line?.kind ?? "blank"} dangerouslySetInnerHTML={{ __html: line?.html || " " }} />
    </>
  );

  return (
    <div className="viewer" role="dialog" aria-label="Alterações" tabIndex={-1} ref={root} onKeyDown={onKeyDown}>
      <aside>
        <div className="row">
          <strong className="grow">Alterações ({files.length})</strong>
          <span className="muted small">{files.filter((f) => f.staged).length} marcados</span>
        </div>
        <div className="tree">
          {[...folders].map(([folder, list]) => (
            <Fragment key={folder}>
              {folder && <div className="folder mono muted">{folder}</div>}
              {list.map((f) => (
                <div key={f.path} className={"entry" + (f === file ? " active" : "")}>
                  <input
                    type="checkbox"
                    aria-label={`Incluir ${f.path} no commit`}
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
          <kbd>j</kbd> <kbd>k</kbd> arquivo · <kbd>n</kbd> <kbd>p</kbd> trecho · <kbd>espaço</kbd> marcar · <kbd>Esc</kbd> fechar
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
            <div className="segmented" role="group" aria-label="Qual diferença">
              <button className={side === "worktree" ? "active" : ""} onClick={() => setSide("worktree")}>
                Não marcado
              </button>
              <button className={side === "staged" ? "active" : ""} onClick={() => setSide("staged")}>
                Marcado
              </button>
            </div>
          )}
          <div className="segmented" role="group" aria-label="Disposição">
            <button className={split ? "active" : ""} onClick={() => toggle("diff.split", true, setSplit)}>
              Lado a lado
            </button>
            <button className={split ? "" : "active"} onClick={() => toggle("diff.split", false, setSplit)}>
              Unificado
            </button>
          </div>
          <label className="check small">
            <input type="checkbox" checked={full} disabled={file.untracked} onChange={(e) => setFull(e.target.checked)} />
            Arquivo inteiro
          </label>
          <label className="check small">
            <input type="checkbox" checked={wrap} onChange={(e) => toggle("diff.wrap", e.target.checked, setWrap)} />
            Quebrar linhas
          </label>
          <button aria-label="Arquivo anterior" title="Arquivo anterior (k)" onClick={() => go(-1)}>
            ↑
          </button>
          <button aria-label="Próximo arquivo" title="Próximo arquivo (j)" onClick={() => go(1)}>
            ↓
          </button>
          <button onClick={close}>Fechar</button>
        </header>

        <div className={"code-view" + (split ? " split" : "") + (wrap ? " wrap-lines" : "")} ref={body}>
          {!ready && <div className="empty muted">Carregando...</div>}
          {ready?.error && <pre className="error">{ready.value}</pre>}
          {parsed?.note && <div className="note">{parsed.note}</div>}
          {parsed && !parsed.hunks.length && !parsed.note && <div className="empty muted">Sem diferenças em texto.</div>}
          {parsed?.hunks.map((hunk, i) => {
            const rows = split ? pairLines(hunk.lines) : hunk.lines;
            const shown = rows.slice(0, Math.max(0, budget));
            budget -= rows.length;
            if (!shown.length) return null;
            return (
              <div key={i} className="hunk-block" data-hunk>
                <div className="hunk-title mono">
                  Linha {hunk.lines.find((l) => l.new)?.new ?? hunk.lines[0]?.old}
                  {hunk.header && <span className="muted"> · {hunk.header}</span>}
                </div>
                <div className="grid mono">
                  {split
                    ? (shown as Row[]).map((row, j, list) => {
                        const start = row.left !== row.right && (j === 0 || list[j - 1].left === list[j - 1].right);
                        return (
                          <Fragment key={j}>
                            {cell(row.left, "old", start)}
                            {cell(row.right, "new")}
                          </Fragment>
                        );
                      })
                    : (shown as Line[]).map((line, j, list) => (
                        <Fragment key={j}>
                          <span
                            className={"num " + line.kind}
                            data-change={(line.kind !== "context" && (j === 0 || list[j - 1].kind === "context")) || undefined}
                          >
                            {line.old ?? ""}
                          </span>
                          {cell(line, "new")}
                        </Fragment>
                      ))}
                </div>
              </div>
            );
          })}
          {budget < 0 && (
            <button className="dashed" onClick={() => setShowAll(true)}>
              Mostrar as {-budget} linhas restantes
            </button>
          )}
        </div>
      </section>
    </div>
  );
}
