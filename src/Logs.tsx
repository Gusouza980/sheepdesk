// Logs ao vivo, com busca, regex, filtro por nível, exportação e explicação pontual.
import { Channel, invoke } from "@tauri-apps/api/core";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { IconDownload, IconPause, IconPlay, IconRefresh, IconSparkles, IconTrash } from "./Icons";
import { locale, tr } from "./i18n";

/** Linhas guardadas e linhas desenhadas: desenhar tudo travaria a tela. */
const KEEP = 5000;
const SHOW = 1500;

export type Line = { n: number; source: string; time: string; text: string; level: "error" | "warn" | "" };
type LevelFilter = "all" | "error" | "warn" | "error-warn";

const ANSI = /\x1b\[[0-9;?]*[A-Za-z]/g;
const PREFIX = /^(\S+)\s+\| (?:(\d{4}-\d\d-\d\dT[\d:.]+(?:Z|[+-]\d\d:\d\d)) ?)?(.*)$/;
const ERROR = /\b(error|erro|fatal|panic|exception|critical|emergency|failed|failure|traceback)\b|\.(ERROR|CRITICAL):|\sE\d{4}\s/i;
const WARN = /\bwarn(ing)?\b|\.WARNING:/i;

export function parseLine(raw: string, n: number): Line {
  const clean = raw.replace(ANSI, "");
  const match = PREFIX.exec(clean);
  const [source, time, text] = match ? [match[1], match[2] ?? "", match[3]] : ["", "", clean];
  return { n, source, time, text, level: ERROR.test(text) ? "error" : WARN.test(text) ? "warn" : "" };
}

const clock = (time: string) => (time ? new Date(time).toLocaleTimeString(locale()) : "");
const color = (source: string) => `hsl(${[...source].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7)} 65% 72%)`;

/** O fim do log, mais os erros que já tinham passado. */
function forExplanation(lines: Line[]) {
  const tail = lines.slice(-150);
  const earlier = lines.slice(0, -150).filter((l) => l.level === "error").slice(-50);
  return [...earlier, ...tail].map((l) => `${l.source} ${l.text}`.trim()).join("\n");
}

/** Recorte contextualizado de ±radius linhas ao redor da linha clicada. */
function forLineContext(lines: Line[], target: Line, radius = 15) {
  const idx = lines.findIndex((l) => l.n === target.n);
  if (idx < 0) return `${target.source} ${target.text}`.trim();
  const start = Math.max(0, idx - radius);
  const end = Math.min(lines.length, idx + radius + 1);
  return lines
    .slice(start, end)
    .map((l) => `${l.n === target.n ? ">>> " : ""}${l.source} ${l.text}`.trim())
    .join("\n");
}

// Leituras abertas por uma página anterior (recarregada) não têm mais dono.
const ready = invoke("logs_stop_all").catch(() => {});

type Props = {
  projectId: number;
  services: string[];
  /** Serviço escolhido; vazio é todos. */
  service: string;
  select: (service: string) => void;
  /** Muda quando containers sobem ou caem: a leitura é refeita. */
  running: number;
  explain: (text: string) => void;
};

export default function Logs({ projectId, services, service, select, running, explain }: Props) {
  const [lines, setLines] = useState<Line[]>([]);
  const [frozen, setFrozen] = useState<Line[] | null>(null);
  const [query, setQuery] = useState("");
  const [useRegex, setUseRegex] = useState(false);
  const [level, setLevel] = useState<LevelFilter>("all");
  const [times, setTimes] = useState(false);
  const [ended, setEnded] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const count = useRef(0);

  useEffect(() => {
    let stream: number | null = null;
    let closed = false;
    setLines([]);
    setFrozen(null);
    setEnded(false);
    stick.current = true;
    const onLines = new Channel<string[] | null>();
    onLines.onmessage = (batch) => {
      if (closed) return;
      if (batch === null) return setEnded(true);
      const parsed = batch.map((raw) => parseLine(raw, ++count.current));
      setLines((current) => [...current, ...parsed].slice(-KEEP));
    };
    ready
      .then(() => invoke<number>("logs_follow", { id: projectId, service: service || null, onLines }))
      .then((id) => {
        if (closed) invoke("logs_stop", { stream: id });
        else stream = id;
      })
      .catch((e) => {
        setLines([parseLine(String(e), ++count.current)]);
        setEnded(true);
      });
    return () => {
      closed = true;
      if (stream !== null) invoke("logs_stop", { stream });
    };
  }, [projectId, service, running, attempt]);

  let regex: RegExp | null = null;
  let regexError: string | null = null;
  if (useRegex && query) {
    try {
      regex = new RegExp(query, "i");
    } catch (err) {
      regexError = err instanceof Error ? err.message : tr.logs.invalidRegularExpression;
    }
  }

  const words = useRegex ? "" : query.toLowerCase();
  const source = frozen ?? lines;
  const found = source.filter((l) => {
    if (level === "error" && l.level !== "error") return false;
    if (level === "warn" && l.level !== "warn") return false;
    if (level === "error-warn" && l.level !== "error" && l.level !== "warn") return false;
    if (!query) return true;
    const hay = `${l.source} ${l.text}`;
    if (useRegex) return regex ? regex.test(hay) : true;
    return hay.toLowerCase().includes(words);
  });
  const shown = found.slice(-SHOW);
  const errors = source.filter((l) => l.level === "error").length;
  const warns = source.filter((l) => l.level === "warn").length;
  const fresh = frozen ? lines.filter((l) => l.n > (frozen[frozen.length - 1]?.n ?? 0)).length : 0;

  useEffect(() => {
    if (stick.current && box.current) box.current.scrollTop = box.current.scrollHeight;
  });

  function exportLogs() {
    if (!found.length) return;
    const content = found
      .map((l) => [l.time, l.source ? `${l.source} |` : "", l.text].filter(Boolean).join(" "))
      .join("\n");
    const blob = new Blob([content], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `logs-${projectId}.txt`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    URL.revokeObjectURL(url);
  }

  return (
    <>
      <div className="toolbar-card">
        <select aria-label={tr.common.service} value={service} onChange={(e) => select(e.target.value)}>
          <option value="">{tr.logs.allServices}</option>
          {services.map((s) => (
            <option key={s}>{s}</option>
          ))}
        </select>
        <input
          className="grow"
          type="search"
          aria-label={tr.logs.searchTheLogs}
          placeholder={useRegex ? tr.logs.searchWithRegexEGTimeout : tr.logs.searchTheLogs2}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <button
          type="button"
          className={"pick mono" + (useRegex ? " active" : "")}
          aria-pressed={useRegex}
          aria-label={tr.logs.toggleRegularExpressionSearch}
          title={tr.logs.useRegularExpressionRegex}
          onClick={() => setUseRegex((v) => !v)}
        >
          .*
        </button>
        <div className="level-pills row" role="group" aria-label={tr.logs.filterByLevel}>
          <button
            type="button"
            className={"pick" + (level === "all" ? " active" : "")}
            aria-pressed={level === "all"}
            onClick={() => setLevel("all")}
          >
            {tr.common.all3}
          </button>
          <button
            type="button"
            className={"pick" + (level === "error" ? " danger-active" : "")}
            aria-pressed={level === "error"}
            onClick={() => setLevel("error")}
          >
            {tr.common.errors(errors)}
          </button>
          <button
            type="button"
            className={"pick" + (level === "warn" ? " warn-active" : "")}
            aria-pressed={level === "warn"}
            onClick={() => setLevel("warn")}
          >
            {tr.logs.warnings(warns)}
          </button>
          <button
            type="button"
            className={"pick" + (level === "error-warn" ? " danger-active" : "")}
            aria-pressed={level === "error-warn"}
            onClick={() => setLevel("error-warn")}
          >
            {tr.logs.errorsWarnings}
          </button>
        </div>
        <label className="check small">
          <input type="checkbox" checked={times} onChange={(e) => setTimes(e.target.checked)} />
          {tr.logs.time}
        </label>
        <button type="button" onClick={() => setFrozen(frozen ? null : lines)}>
          {frozen ? <IconPlay size={13} /> : <IconPause size={13} />}
          {frozen ? tr.logs.resume(fresh ? ` (+${fresh})` : "") : tr.common.pause}
        </button>
        <button type="button" className="ghost" disabled={!found.length} onClick={exportLogs} title={tr.logs.exportFilteredLinesToTxt}>
          <IconDownload size={14} />
          {tr.logs.exportTxt}
        </button>
        <button type="button" className="ghost" onClick={() => (setLines([]), setFrozen(null))}>
          <IconTrash size={14} />
          {tr.common.clear}
        </button>
        <button type="button" disabled={!source.length} onClick={() => explain(forExplanation(source))}>
          <IconSparkles size={14} />
          {tr.common.explainWithAi}
        </button>
        {regexError && (
          <div className="regex-error small" role="status">
            {tr.logs.invalidRegex(regexError)}
          </div>
        )}
      </div>

      <div
        className="logs mono"
        ref={box}
        role="log"
        onScroll={(e) => {
          const el = e.currentTarget;
          stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
        }}
      >
        {!shown.length && <div className="muted">{source.length ? tr.common.nothingFoundWithThisFilter : tr.logs.noLogs}</div>}
        {shown.map((l) => (
          <div key={l.n} className={"logline " + l.level}>
            <span className="log-text">
              {times && <span className="muted">{clock(l.time)} </span>}
              {l.source && !service && <span style={{ color: color(l.source) }}>{l.source} </span>}
              {words || regex ? <Marked text={l.text} query={words} regex={regex} /> : l.text}
            </span>
            {l.level === "error" && (
              <button
                type="button"
                className="log-explain ghost small"
                title={tr.logs.explainThisErrorWithAi15}
                aria-label={tr.logs.explainThisErrorWithAi}
                onClick={() => explain(forLineContext(source, l, 15))}
              >
                <IconSparkles size={11} />
                {tr.logs.explain}
              </button>
            )}
          </div>
        ))}
      </div>

      <div className="row muted small">
        <span className={"dot " + (frozen ? "partial" : ended ? "off" : "on")} />
        <span className="grow">
          {found.length > shown.length && tr.logs.showingLastOfLines(shown.length, found.length)}
          {frozen ? tr.logs.paused : ended ? tr.logs.readingEndedNoContainersRunning : tr.logs.updatingLive}
        </span>
        {ended && (
          <button type="button" onClick={() => setAttempt((a) => a + 1)}>
            <IconRefresh size={13} />
            {tr.logs.readAgain}
          </button>
        )}
      </div>
    </>
  );
}

export function Marked({ text, query, regex }: { text: string; query: string; regex: RegExp | null }) {
  if (regex) {
    try {
      const flags = regex.flags.includes("g") ? regex.flags : `${regex.flags}g`;
      const globalRe = new RegExp(regex.source, flags);
      const parts: ReactNode[] = [];
      let from = 0;
      let safety = 0;
      for (let m = globalRe.exec(text); m !== null && safety < 500; m = globalRe.exec(text), safety++) {
        if (m[0].length === 0) {
          if (globalRe.lastIndex >= text.length) break;
          globalRe.lastIndex += 1;
          continue;
        }
        if (m.index > from) parts.push(text.slice(from, m.index));
        parts.push(<mark key={m.index}>{m[0]}</mark>);
        from = m.index + m[0].length;
      }
      if (from < text.length) parts.push(text.slice(from));
      return parts.length ? <>{parts}</> : <>{text}</>;
    } catch {
      return <>{text}</>;
    }
  }
  if (!query) return <>{text}</>;
  const lower = text.toLowerCase();
  const parts: ReactNode[] = [];
  let from = 0;
  for (let at = lower.indexOf(query); at >= 0; at = lower.indexOf(query, from)) {
    parts.push(text.slice(from, at), <mark key={at}>{text.slice(at, at + query.length)}</mark>);
    from = at + query.length;
  }
  parts.push(text.slice(from));
  return <>{parts}</>;
}
