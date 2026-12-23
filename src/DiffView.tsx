import { Fragment, ReactNode, useState } from "react";
import { Line, pairLines, Parsed, Row } from "./diff";
import { tr } from "./i18n";

const LIMIT = 2000;

const cell = (line: Line | null, which: "old" | "new", start?: boolean, comment?: (line: number) => void) => (
  <>
    <span className={"num " + (line?.kind ?? "blank")} data-change={start || undefined}>
      {comment && line?.new != null ? (
        <button type="button" className="line-comment" title={tr.team.commentLine(line.new)} aria-label={tr.team.commentLine(line.new)} onClick={() => comment(line.new!)}>
          {line.new}
        </button>
      ) : (
        (line?.[which] ?? "")
      )}
    </span>
    <code className={line?.kind ?? "blank"} dangerouslySetInnerHTML={{ __html: line?.html || " " }} />
  </>
);

type Props = {
  parsed: Parsed;
  split: boolean;
  /** Conteúdo abaixo de uma linha da versão nova. */
  notes?: Map<number, ReactNode>;
  /** O número da linha nova vira botão para comentar. */
  onComment?: (line: number) => void;
};

/** Os trechos de um diff. */
export default function DiffView({ parsed, split, notes, onComment }: Props) {
  const [showAll, setShowAll] = useState(false);
  let budget = showAll ? Infinity : LIMIT;

  const note = (line: number | null | undefined) =>
    line != null && notes?.has(line) ? (
      <div className="line-note" data-line={line}>
        {notes.get(line)}
      </div>
    ) : null;

  return (
    <>
      {parsed.note && <div className="note">{parsed.note}</div>}
      {!parsed.hunks.length && !parsed.note && <div className="empty muted">{tr.git.noTextDifferences}</div>}
      {parsed.hunks.map((hunk, i) => {
        const rows: (Line | Row)[] = split ? pairLines(hunk.lines) : hunk.lines;
        const shown = rows.slice(0, Math.max(0, budget));
        budget -= rows.length;
        if (!shown.length) return null;
        return (
          <div key={i} className="hunk-block" data-hunk>
            <div className="hunk-title mono">
              {tr.git.line(hunk.lines.find((l) => l.new)?.new ?? hunk.lines[0]?.old)}
              {hunk.header && <span className="muted"> · {hunk.header}</span>}
            </div>
            <div className="grid mono">
              {split
                ? (shown as Row[]).map((row, j, list) => {
                    const start = row.left !== row.right && (j === 0 || list[j - 1].left === list[j - 1].right);
                    return (
                      <Fragment key={j}>
                        {cell(row.left, "old", start)}
                        {cell(row.right, "new", false, onComment)}
                        {note(row.right?.new)}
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
                      {cell(line, "new", false, onComment)}
                      {note(line.new)}
                    </Fragment>
                  ))}
            </div>
          </div>
        );
      })}
      {budget < 0 && (
        <button className="dashed" onClick={() => setShowAll(true)}>
          {tr.git.showTheRemainingLines(-budget)}
        </button>
      )}
    </>
  );
}
