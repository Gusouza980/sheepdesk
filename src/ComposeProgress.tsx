import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { setupLive, useSetupVersion } from "./setup";
import { tr } from "./i18n";

type Job = { lines: string[]; since: number; cancelling: boolean };
type Event = { id: number; lines: string[]; running: boolean };

const MAX_LINES = 400;

/** Traduz uma linha do compose/buildkit para o que está acontecendo; null se não disser nada. */
export function describe(line: string): string | null {
  const step = line.match(/^#\d+ \[(?:([^\]\s]+) )?\s*(?:\S+ +)?(\d+)\/(\d+)\] (.+)$/);
  if (step) {
    const [, service, n, total, what] = step;
    return tr.terminals.buildingStep({ value: service ? ` ${service}` : "", n, total, what });
  }
  if (/^#\d+ exporting to image/.test(line)) return tr.terminals.savingTheBuiltImage;
  const building = line.match(/Image (\S+)\s+Building/);
  if (building) return tr.terminals.building(building[1]);
  const container = line.match(/Container (\S+)\s+(Creating|Recreate|Starting|Waiting)\b/);
  if (container) {
    const verb = { Creating: tr.terminals.creating, Recreate: tr.terminals.recreating, Starting: tr.terminals.starting, Waiting: tr.terminals.waitingFor }[container[2]];
    return `${verb} ${container[1]}`;
  }
  const pull = line.match(/^\s*(?:Image )?(\S+)\s+Pulling\b/);
  if (pull) return tr.terminals.pulling(pull[1]);
  return null;
}

function summary(lines: string[]) {
  for (let i = lines.length - 1; i >= 0; i--) {
    const text = describe(lines[i]);
    if (text) return text;
  }
  return lines[lines.length - 1] ?? tr.terminals.startingDocker;
}

const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;

/** Painel flutuante com o andamento de cada `docker compose up` em execução. */
export default function ComposeProgress({ projects }: { projects: { id: number; name: string }[] }) {
  const [jobs, setJobs] = useState<Map<number, Job>>(new Map());
  const [open, setOpen] = useState<number | null>(null);
  const [now, setNow] = useState(Date.now());
  const log = useRef<HTMLPreElement>(null);

  useEffect(() => {
    const unlisten = listen<Event>("compose-progress", ({ payload }) => {
      setJobs((prev) => {
        const next = new Map(prev);
        if (!payload.running) {
          next.delete(payload.id);
          return next;
        }
        const job = prev.get(payload.id) ?? { lines: [], since: Date.now(), cancelling: false };
        next.set(payload.id, { ...job, lines: [...job.lines, ...payload.lines].slice(-MAX_LINES) });
        return next;
      });
    });
    return () => {
      unlisten.then((fn) => fn(), () => {});
    };
  }, []);

  // No preparo do ambiente, a saída já aparece no passo.
  useSetupVersion();
  const shown = [...jobs].filter(([id]) => !setupLive(id));
  const active = shown.length > 0;
  useEffect(() => {
    if (!active) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [active]);

  useEffect(() => {
    log.current?.scrollTo(0, log.current.scrollHeight);
  }, [jobs, open]);

  if (!active) return null;

  function cancel(id: number) {
    setJobs((prev) => {
      const job = prev.get(id);
      return job ? new Map(prev).set(id, { ...job, cancelling: true }) : prev;
    });
    void invoke("compose_cancel", { id });
  }

  return (
    <div className="compose-progress">
      {shown.map(([id, job]) => (
        <div key={id} className="compose-job">
          <div className="compose-job-head">
            <span className="spinner" aria-hidden="true" />
            <strong>{tr.terminals.starting2(projects.find((p) => p.id === id)?.name ?? tr.common.project2)}</strong>
            <span className="mono muted small">{clock(Math.max(0, Math.floor((now - job.since) / 1000)))}</span>
          </div>
          <div className="compose-job-step small" aria-live="polite">
            {job.cancelling ? tr.terminals.canceling : summary(job.lines)}
          </div>
          {open === id && (
            <pre className="compose-job-log" ref={log}>
              {job.lines.join("\n") || tr.terminals.noOutputYet}
            </pre>
          )}
          <div className="compose-job-actions">
            <button type="button" className="ghost small" onClick={() => setOpen(open === id ? null : id)}>
              {open === id ? tr.terminals.hideLog : tr.common.viewLog}
            </button>
            <button type="button" className="stop small" disabled={job.cancelling} onClick={() => cancel(id)}>
              {tr.common.cancel}
            </button>
          </div>
        </div>
      ))}
    </div>
  );
}
