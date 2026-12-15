// Logs ao vivo, com busca, filtro por serviço e erros em destaque.
import { Channel, invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { IconPause, IconPlay, IconRefresh, IconSparkles, IconTrash } from "./Icons";

/** Linhas guardadas e linhas desenhadas: desenhar tudo travaria a tela. */
const KEEP = 5000;
const SHOW = 1500;

export type Line = { n: number; source: string; time: string; text: string; level: "error" | "warn" | "" };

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

const clock = (time: string) => (time ? new Date(time).toLocaleTimeString("pt-BR") : "");
const color = (source: string) => `hsl(${[...source].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7)} 65% 72%)`;

/** O fim do log, mais os erros que já tinham passado. */
function forExplanation(lines: Line[]) {
  const tail = lines.slice(-150);
  const earlier = lines.slice(0, -150).filter((l) => l.level === "error").slice(-50);
  return [...earlier, ...tail].map((l) => `${l.source} ${l.text}`.trim()).join("\n");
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
  const [onlyErrors, setOnlyErrors] = useState(false);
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

  const words = query.toLowerCase();
  const source = frozen ?? lines;
  const found = source.filter(
    (l) => (!onlyErrors || l.level === "error") && (!words || `${l.source} ${l.text}`.toLowerCase().includes(words)),
  );
  const shown = found.slice(-SHOW);
  const errors = source.filter((l) => l.level === "error").length;
  const fresh = frozen ? lines.filter((l) => l.n > (frozen[frozen.length - 1]?.n ?? 0)).length : 0;

  useEffect(() => {
    if (stick.current && box.current) box.current.scrollTop = box.current.scrollHeight;
  });

  return (
    <>
      <div className="toolbar-card">
        <select aria-label="Serviço" value={service} onChange={(e) => select(e.target.value)}>
          <option value="">Todos os serviços</option>
          {services.map((s) => (
            <option key={s}>{s}</option>
          ))}
        </select>
        <input
          className="grow"
          type="search"
          aria-label="Buscar nos logs"
          placeholder="Buscar nos logs..."
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <button className={"pick" + (onlyErrors ? " danger-active" : "")} aria-pressed={onlyErrors} onClick={() => setOnlyErrors(!onlyErrors)}>
          Só erros ({errors})
        </button>
        <label className="check small">
          <input type="checkbox" checked={times} onChange={(e) => setTimes(e.target.checked)} />
          Horário
        </label>
        <button onClick={() => setFrozen(frozen ? null : lines)}>
          {frozen ? <IconPlay size={13} /> : <IconPause size={13} />}
          {frozen ? `Continuar${fresh ? ` (+${fresh})` : ""}` : "Pausar"}
        </button>
        <button className="ghost" onClick={() => (setLines([]), setFrozen(null))}>
          <IconTrash size={14} />
          Limpar
        </button>
        <button disabled={!source.length} onClick={() => explain(forExplanation(source))}>
          <IconSparkles size={14} />
          Explicar com IA
        </button>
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
        {!shown.length && <div className="muted">{source.length ? "Nada encontrado com esse filtro." : "Sem logs."}</div>}
        {shown.map((l) => (
          <div key={l.n} className={"logline " + l.level}>
            {times && <span className="muted">{clock(l.time)} </span>}
            {l.source && !service && <span style={{ color: color(l.source) }}>{l.source} </span>}
            {words ? <Marked text={l.text} query={words} /> : l.text}
          </div>
        ))}
      </div>

      <div className="row muted small">
        <span className={"dot " + (frozen ? "partial" : ended ? "off" : "on")} />
        <span className="grow">
          {found.length > shown.length && `Mostrando as últimas ${shown.length} de ${found.length} linhas. `}
          {frozen ? "Pausado." : ended ? "A leitura terminou (nenhum container no ar)." : "Atualizando ao vivo."}
        </span>
        {ended && (
          <button onClick={() => setAttempt((a) => a + 1)}>
            <IconRefresh size={13} />
            Ler de novo
          </button>
        )}
      </div>
    </>
  );
}

function Marked({ text, query }: { text: string; query: string }) {
  const lower = text.toLowerCase();
  const parts = [];
  let from = 0;
  for (let at = lower.indexOf(query); at >= 0; at = lower.indexOf(query, from)) {
    parts.push(text.slice(from, at), <mark key={at}>{text.slice(at, at + query.length)}</mark>);
    from = at + query.length;
  }
  parts.push(text.slice(from));
  return <>{parts}</>;
}
