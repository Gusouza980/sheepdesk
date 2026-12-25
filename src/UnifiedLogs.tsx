import { Channel, invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Project } from "./api";
import { IconAlert, IconCheck, IconCopy, IconLogs, IconPause, IconPlay, IconPlus, IconRefresh, IconSearch, IconSparkles, IconStop, IconTrash } from "./Icons";
import Empty from "./Empty";
import Markdown from "./Markdown";
import { locale, tr } from "./i18n";

const MAX_TIMELINE_LINES = 4000;
const ANSI = /\x1b\[[0-9;?]*[A-Za-z]/g;
const PREFIX_RE = /^(\S+)\s+\|\s+(?:(\d{4}-\d\d-\d\dT[\d:.]+(?:Z|[+-]\d\d:\d\d))\s+)?(.*)$/;
const ERR_RE = /\b(error|erro|fatal|panic|exception|critical|emergency|failed|failure|traceback)\b|\.(ERROR|CRITICAL):|\sE\d{4}\s/i;
const WARN_RE = /\bwarn(ing)?\b|\.WARNING:/i;

const SOURCE_COLORS = [
  "#39ff14",
  "#4fd1c5",
  "#63b3ed",
  "#f6ad55",
  "#b794f4",
  "#f687b3",
  "#faf089",
  "#9ae6b4",
];

type TimelineLine = {
  seq: number;
  sourceKey: string;
  sourceLabel: string;
  color: string;
  tsMs: number;
  timeLabel: string;
  text: string;
  level: "error" | "warn" | "";
};

function colorForKey(key: string): string {
  let hash = 0;
  for (let i = 0; i < key.length; i++) {
    hash = (hash * 31 + key.charCodeAt(i)) >>> 0;
  }
  return SOURCE_COLORS[hash % SOURCE_COLORS.length];
}

function parseTimelineLine(
  raw: string,
  seq: number,
  projectName: string,
  serviceName: string,
  sourceKey: string,
): TimelineLine {
  const clean = raw.replace(ANSI, "");
  const m = PREFIX_RE.exec(clean);
  const composeSvc = m?.[1] || serviceName;
  const iso = m?.[2] ?? "";
  const text = m ? m[3] : clean;
  const parsedMs = iso ? Date.parse(iso) : NaN;
  const tsMs = Number.isFinite(parsedMs) ? parsedMs : Date.now();
  const timeLabel = Number.isFinite(parsedMs)
    ? new Date(parsedMs).toLocaleTimeString(locale())
    : new Date(tsMs).toLocaleTimeString(locale());
  const level = ERR_RE.test(text) ? "error" : WARN_RE.test(text) ? "warn" : "";

  return {
    seq,
    sourceKey,
    sourceLabel: `${projectName}/${composeSvc}`,
    color: colorForKey(sourceKey),
    tsMs,
    timeLabel,
    text,
    level,
  };
}

type Props = {
  addProject: () => void;
  projects: Project[];
};

export default function UnifiedLogs({ projects, addProject }: Props) {
  const [selectedSources, setSelectedSources] = useState<string[]>(() => {
    const running: string[] = [];
    for (const p of projects) {
      for (const s of p.services) {
        if (s.state === "running") running.push(`${p.id}:${s.name}`);
      }
    }
    return running.slice(0, 6);
  });

  const [lines, setLines] = useState<TimelineLine[]>([]);
  const [paused, setPaused] = useState(false);
  const pausedRef = useRef(false);
  pausedRef.current = paused;

  const [query, setQuery] = useState("");
  const [useRegex, setUseRegex] = useState(false);
  const [errorsOnly, setErrorsOnly] = useState(false);
  const [copied, setCopied] = useState(false);

  const [aiQuestion, setAiQuestion] = useState("");
  const [aiLoading, setAiLoading] = useState(false);
  const [aiError, setAiError] = useState("");
  const [aiAnswer, setAiAnswer] = useState("");

  const seqRef = useRef(1);
  const streamsRef = useRef<Map<string, number>>(new Map());
  const listRef = useRef<HTMLDivElement>(null);

  const stopStream = useCallback((key: string) => {
    const id = streamsRef.current.get(key);
    if (id !== undefined) {
      streamsRef.current.delete(key);
      void invoke("logs_stop", { stream: id }).catch(() => {});
    }
  }, []);

  const stopAllActive = useCallback(() => {
    for (const [key, id] of streamsRef.current.entries()) {
      streamsRef.current.delete(key);
      void invoke("logs_stop", { stream: id }).catch(() => {});
    }
  }, []);

  useEffect(() => {
    return () => {
      stopAllActive();
    };
  }, [stopAllActive]);

  useEffect(() => {
    let active = true;
    const wanted = new Set(selectedSources);

    // Encerra canais desmarcados
    for (const key of [...streamsRef.current.keys()]) {
      if (!wanted.has(key)) stopStream(key);
    }

    // Abre canais recém-marcados
    for (const key of wanted) {
      if (streamsRef.current.has(key)) continue;
      const sep = key.indexOf(":");
      const projectId = Number(key.slice(0, sep));
      const serviceName = key.slice(sep + 1);
      const proj = projects.find((p) => p.id === projectId);
      if (!proj) continue;

      const onLines = new Channel<OptionVecLines>();
      onLines.onmessage = (chunk) => {
        if (!active || !chunk || pausedRef.current) return;
        const parsed = chunk.map((raw) =>
          parseTimelineLine(raw, seqRef.current++, proj.name, serviceName, key),
        );
        setLines((prev) => {
          const merged = [...prev, ...parsed];
          merged.sort((a, b) => (a.tsMs !== b.tsMs ? a.tsMs - b.tsMs : a.seq - b.seq));
          if (merged.length > MAX_TIMELINE_LINES) {
            return merged.slice(merged.length - MAX_TIMELINE_LINES);
          }
          return merged;
        });
      };

      invoke<number>("logs_follow", { id: projectId, service: serviceName, onLines })
        .then((streamId) => {
          if (!active || !wanted.has(key)) {
            void invoke("logs_stop", { stream: streamId }).catch(() => {});
            return;
          }
          streamsRef.current.set(key, streamId);
        })
        .catch(() => {});
    }

    return () => {
      active = false;
    };
  }, [selectedSources, projects, stopStream]);

  const toggleSource = (key: string) => {
    setSelectedSources((prev) => (prev.includes(key) ? prev.filter((k) => k !== key) : [...prev, key]));
  };

  const selectAllRunning = () => {
    const running: string[] = [];
    for (const p of projects) {
      for (const s of p.services) {
        if (s.state === "running") running.push(`${p.id}:${s.name}`);
      }
    }
    setSelectedSources(running);
  };

  const regexState = useMemo(() => {
    if (!useRegex || !query.trim()) return { regex: null as RegExp | null, err: "" };
    try {
      return { regex: new RegExp(query, "i"), err: "" };
    } catch (e) {
      return { regex: null as RegExp | null, err: String(e) };
    }
  }, [useRegex, query]);

  const filteredLines = useMemo(() => {
    const q = query.trim().toLowerCase();
    return lines.filter((line) => {
      if (errorsOnly && line.level === "") return false;
      if (!q) return true;
      if (useRegex) {
        if (!regexState.regex) return true;
        return regexState.regex.test(line.text) || regexState.regex.test(line.sourceLabel);
      }
      return line.text.toLowerCase().includes(q) || line.sourceLabel.toLowerCase().includes(q);
    });
  }, [lines, errorsOnly, query, useRegex, regexState.regex]);

  const errorCountBySource = useMemo(() => {
    const map: Record<string, number> = {};
    for (const l of lines) {
      if (l.level === "error") {
        map[l.sourceLabel] = (map[l.sourceLabel] ?? 0) + 1;
      }
    }
    return map;
  }, [lines]);

  useEffect(() => {
    if (!paused && listRef.current) {
      listRef.current.scrollTop = listRef.current.scrollHeight;
    }
  }, [filteredLines.length, paused]);

  async function handleCorrelateAi() {
    if (aiLoading) return;
    const sample = filteredLines.slice(-220);
    if (!sample.length) {
      setAiError(tr.logs.thereAreNoLinesInTimeline);
      return;
    }
    setAiLoading(true);
    setAiError("");
    try {
      const sources = [...new Set(sample.map((l) => l.sourceLabel))];
      const logExcerpt = sample
        .map((l) => `[${l.timeLabel}] [${l.sourceLabel}] ${l.text}`)
        .join("\n");
      const answer = await invoke<string>("ai_correlate_logs", {
        sources,
        logExcerpt,
        question: aiQuestion.trim() ? aiQuestion.trim() : null,
      });
      setAiAnswer(answer);
    } catch (e) {
      setAiError(String(e));
    } finally {
      setAiLoading(false);
    }
  }

  async function copyTimeline() {
    const text = filteredLines
      .slice(-500)
      .map((l) => `[${l.timeLabel}] [${l.sourceLabel}] ${l.text}`)
      .join("\n");
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // ignora erro de clipboard
    }
  }

  const totalServices = projects.reduce((sum, p) => sum + p.services.length, 0);
  // Com compose e sem serviços, algo falhou na leitura: a tela normal continua.
  if (!totalServices && !projects.some((p) => p.has_compose))
    return (
      <Empty icon={<IconLogs size={30} />} title={tr.start.logsTitle} text={projects.length ? tr.start.logsNoDocker : tr.start.logsNoProject}>
        <button type="button" className="primary" onClick={addProject}>
          <IconPlus size={14} />
          {tr.app.addProject}
        </button>
      </Empty>
    );

  return (
    <div className="section-block unified-logs">
      <div className="toolbar-card wrap">
        <div className="row grow">
          <IconLogs size={17} className="ok" />
          <strong>{tr.logs.unifiedMultiServiceTimeline}</strong>
          <span className="tag">{tr.logs.selected(selectedSources.length)}</span>
        </div>

        <button type="button" className="ghost" onClick={selectAllRunning}>
          <IconRefresh size={13} />
          {tr.logs.allRunning}
        </button>

        <button
          type="button"
          className="ghost"
          onClick={() => {
            setSelectedSources([]);
            stopAllActive();
          }}
        >
          <IconStop size={13} />
          {tr.logs.stopAll}
        </button>

        <button type="button" className={paused ? "start" : "ghost"} onClick={() => setPaused((v) => !v)}>
          {paused ? <IconPlay size={13} /> : <IconPause size={13} />}
          {paused ? tr.logs.resume2 : tr.common.pause}
        </button>

        <button type="button" className="ghost" onClick={copyTimeline} disabled={filteredLines.length === 0}>
          {copied ? <IconCheck size={13} className="ok" /> : <IconCopy size={13} />}
          {copied ? tr.common.copied : tr.common.copy}
        </button>

        <button type="button" className="ghost" onClick={() => setLines([])}>
          <IconTrash size={13} />
          {tr.common.clear}
        </button>
      </div>

      <div className="panel unified-sources">
        {totalServices === 0 ? (
          <div className="muted small">{tr.logs.noDockerServicesInProjectsYou}</div>
        ) : (
          <div className="row wrap" style={{ gap: 8 }}>
            {projects.map((p) =>
              p.services.map((s) => {
                const key = `${p.id}:${s.name}`;
                const checked = selectedSources.includes(key);
                const on = s.state === "running";
                const errCount = errorCountBySource[`${p.name}/${s.name}`] ?? 0;
                return (
                  <button
                    key={key}
                    type="button"
                    className={"pick small" + (checked ? " active" : "")}
                    onClick={() => toggleSource(key)}
                    title={`${p.name} · ${s.name} (${s.state})`}
                  >
                    <span className={"dot " + (on ? "on" : "off")} />
                    <span
                      className="unified-source-dot"
                      style={{ backgroundColor: colorForKey(key) }}
                    />
                    <span className="mono">{p.name}/{s.name}</span>
                    {errCount > 0 && <span className="pill err-pill">{errCount}</span>}
                  </button>
                );
              }),
            )}
          </div>
        )}
      </div>

      <div className="row wrap" style={{ gap: 8 }}>
        <div className="side-search grow">
          <IconSearch size={13} />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={tr.logs.filterTimelineLines}
            aria-label={tr.logs.filterLogTimeline}
          />
        </div>

        <button
          type="button"
          className={"pick mono small" + (useRegex ? " active" : "")}
          onClick={() => setUseRegex((v) => !v)}
          title={tr.logs.useRegularExpression}
        >
          .*
        </button>

        <button
          type="button"
          className={"pick small" + (errorsOnly ? " active" : "")}
          onClick={() => setErrorsOnly((v) => !v)}
        >
          {tr.logs.errorsWarningsOnly}
        </button>

        <input
          className="small"
          style={{ width: 220 }}
          value={aiQuestion}
          onChange={(e) => setAiQuestion(e.target.value)}
          placeholder={tr.logs.questionForAiOptional}
        />

        <button
          type="button"
          className="primary"
          disabled={aiLoading || filteredLines.length === 0}
          onClick={() => void handleCorrelateAi()}
        >
          {aiLoading ? <span className="spinner" aria-hidden="true" /> : <IconSparkles size={14} />}
          {aiLoading ? tr.logs.correlating : tr.logs.diagnoseCorrelationWithAi}
        </button>
      </div>

      {regexState.err && (
        <div className="banner warning small">
          <IconAlert size={14} />
          <span>{tr.logs.invalidRegex2(regexState.err)}</span>
        </div>
      )}

      {(aiError || aiAnswer) && (
        <div className={aiError ? "banner danger small" : "ci-ai-diagnosis"}>
          {aiError ? (
            <span>{aiError}</span>
          ) : (
            <>
              <div className="row" style={{ marginBottom: 6 }}>
                <IconSparkles size={14} className="ok" />
                <strong>{tr.logs.multiServiceCorrelationDiagnosis}</strong>
              </div>
              <Markdown text={aiAnswer} />
            </>
          )}
        </div>
      )}

      <div ref={listRef} className="unified-log-stream mono small">
        {selectedSources.length === 0 ? (
          <div className="empty" style={{ padding: 28 }}>
            <p className="muted">{tr.logs.selectTwoOrMoreServicesAbove}</p>
          </div>
        ) : filteredLines.length === 0 ? (
          <div className="empty" style={{ padding: 28 }}>
            <p className="muted">{tr.logs.waitingForNewLogLines}</p>
          </div>
        ) : (
          filteredLines.slice(-1200).map((l) => (
            <div key={l.seq} className={"unified-log-row" + (l.level ? ` is-${l.level}` : "")}>
              <span className="unified-log-time">{l.timeLabel}</span>
              <span className="unified-log-src" style={{ color: l.color }}>
                {l.sourceLabel}
              </span>
              <span className="unified-log-msg">{l.text}</span>
            </div>
          ))
        )}
      </div>
    </div>
  );
}

type OptionVecLines = string[] | null;
