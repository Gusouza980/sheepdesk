// Testar na prática: abre o projeto na pasta do trabalho, num terminal do app, e guarda o que a pessoa achou.
import { openUrl } from "@tauri-apps/plugin-opener";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { AiSessionView } from "./AiSessionsTab";
import { IconAlert, IconCheck, IconExternalLink, IconPlay, IconSparkles, IconStop, IconTerminal } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { Failed } from "./OrgFlow";
import { type Launch, workApi } from "./job";
import { closeSession, getVersion, localUrl, openTerminal, subscribe, trySession } from "./terminals";
import { tr } from "./i18n";

/** O que foi usado da última vez neste projeto, neste computador. */
type Last = { command: string; shell: Launch["shell"]; service: string | null; url: string };
const keyOf = (projectId: number) => `try:${projectId}`;
function lastOf(projectId: number): Partial<Last> {
  try {
    return JSON.parse(localStorage.getItem(keyOf(projectId)) || "{}");
  } catch {
    return {};
  }
}
const same = (a: Partial<Last>, b: Launch) => a.command === b.command && a.shell === b.shell && (a.service ?? null) === b.service;
const OTHER = -1;
const SLOW = 30_000;

export default function TryDialog({ session: s, close, showTerminal, saved }: { session: AiSessionView; close: () => void; showTerminal: (key: number) => void; saved: (ask: boolean) => void }) {
  useSyncExternalStore(subscribe, getVersion);
  const pty = trySession(s.id);
  const up = !!pty && !pty.exited;
  const [last] = useState(() => lastOf(s.project_id));
  const [options, setOptions] = useState<Launch[] | null>(null);
  const [pick, setPick] = useState(0);
  const [custom, setCustom] = useState("");
  const [url, setUrl] = useState(last.url ?? "");
  const [found, setFound] = useState("");
  const [slow, setSlow] = useState(false);
  const typed = useRef(false);
  const [notes, setNotes] = useState(s.work.trial === "failed" ? (s.work.trial_note?.notes ?? "") : "");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let on = true;
    workApi.tryOptions(s.id).then((list) => {
      if (!on) return;
      setOptions(list);
      const at = list.findIndex((l) => same(last, l));
      if (at >= 0) setPick(at);
      else if (last.command || !list.length) {
        setPick(OTHER);
        setCustom(last.command ?? "");
      }
    }, (e) => {
      if (!on) return;
      setOptions([]);
      setPick(OTHER);
      setError(String(e));
    });
    return () => void (on = false);
  }, [s.id, last]);

  // O endereço que o próprio projeto anuncia vale mais que o da última vez, mas não mais que o digitado.
  useEffect(() => {
    setSlow(false);
    if (!pty || !up) return;
    const since = Date.now();
    const look = () => {
      const at = localUrl(pty);
      // O shell segue aberto quando o comando falha: sem endereço, quem sabe o motivo é o terminal.
      if (!at) return setSlow(Date.now() - since > SLOW);
      setFound(at);
      if (!typed.current) setUrl(at);
    };
    look();
    const timer = setInterval(look, 700);
    return () => clearInterval(timer);
  }, [pty, up]);

  const chosen: Launch | undefined = pick === OTHER ? { label: custom, command: custom.trim(), shell: "default", service: null } : options?.[pick];
  const remember = (part: Partial<Last>) => localStorage.setItem(keyOf(s.project_id), JSON.stringify({ ...lastOf(s.project_id), ...part }));

  function start() {
    if (!chosen?.command) return;
    if (pty) closeSession(pty);
    setFound("");
    setError("");
    remember({ command: chosen.command, shell: chosen.shell, service: chosen.service });
    openTerminal({ projectId: s.project_id, title: `${tr.job.trial} · ${s.branch}`, shell: chosen.shell, service: chosen.service, cwd: s.worktree_path, command: chosen.command, tryOf: s.id });
  }

  async function browse() {
    const at = url.trim();
    if (!/^https?:\/\/[^\s/]/i.test(at)) return setError(tr.job.tryBadUrl);
    setError("");
    remember({ url: at });
    await openUrl(at).catch((e) => setError(String(e)));
  }

  async function save(ok: boolean) {
    setBusy(true);
    setError("");
    try {
      await workApi.trial(s.id, ok, ok ? "" : notes);
      saved(!ok);
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  return (
    <Dialog title={tr.job.tryOut} busy={busy} close={close}>
      <p className="muted small" style={{ margin: 0 }}>{tr.job.tryText(s.branch)}</p>
      <Failed text={error} />

      {options === null ? <p className="muted small row"><span className="spinner" />{tr.common.loading}</p> : (
        <section className="stack">
          {!options.length && <p className="muted small" style={{ margin: 0 }}>{tr.job.tryNone}</p>}
          {options.length > 0 && (
            <label>
              {tr.job.tryCommand}
              <select value={pick} disabled={up} onChange={(e) => setPick(Number(e.target.value))}>
                {options.map((o, i) => <option key={i} value={i}>{o.label}{o.label !== o.command && ` (${o.command})`}{o.service && ` · ${o.service}`}</option>)}
                <option value={OTHER}>{tr.job.tryOther}</option>
              </select>
            </label>
          )}
          {pick === OTHER && <label>{tr.job.tryCustom}<input className="mono" spellCheck={false} placeholder="npm run dev" value={custom} disabled={up} onChange={(e) => setCustom(e.target.value)} /></label>}
          <div className="row wrap">
            {up ? (
              <button type="button" className="stop" onClick={() => closeSession(pty)}><IconStop size={14} />{tr.job.tryStop}</button>
            ) : (
              <button type="button" className={pty ? "" : "primary"} disabled={!chosen?.command} onClick={start}><IconPlay size={14} />{pty ? tr.job.tryAgain : tr.job.tryStart}</button>
            )}
            {pty && <button type="button" className="ghost" onClick={() => showTerminal(pty.key)}><IconTerminal size={14} />{tr.job.tryTerminal}</button>}
            <span className="small muted row grow" role="status">
              {up ? (found ? <><IconCheck size={14} className="ok" />{tr.job.tryRunning}</> : slow ? <><IconAlert size={14} className="warn" />{tr.job.trySlow}</> : <><span className="spinner" />{tr.job.tryStarting}</>) : pty ? <><IconAlert size={14} className="warn" />{tr.job.tryEnded}</> : tr.job.tryCode}
            </span>
          </div>
          <label>
            {tr.job.tryUrl}
            <span className="row">
              <input className="mono grow" spellCheck={false} placeholder="http://localhost:3000" value={url} onChange={(e) => { typed.current = true; setUrl(e.target.value); }} onKeyDown={(e) => { if (e.key === "Enter") void browse(); }} />
              <button type="button" className={found ? "primary" : ""} disabled={!url.trim()} onClick={() => void browse()}><IconExternalLink size={14} />{tr.job.tryBrowser}</button>
            </span>
          </label>
        </section>
      )}

      <section className="stack">
        <strong className="small">{tr.job.tryVerdict}</strong>
        <label>{tr.job.tryNotes}<textarea rows={4} maxLength={4000} placeholder={tr.job.tryNotesHint} value={notes} disabled={busy} onChange={(e) => setNotes(e.target.value)} /></label>
        {up && <p className="muted small" style={{ margin: 0 }}>{tr.job.tryLeaves}</p>}
      </section>
      <div className="row end">
        <button type="button" className="ghost" disabled={busy} onClick={close}>{tr.common.close}</button>
        <button type="button" disabled={busy || !notes.trim()} onClick={() => void save(false)}><IconSparkles size={14} />{tr.job.tryChange}</button>
        <button type="button" className="primary" disabled={busy || !!notes.trim()} onClick={() => void save(true)}>{busy ? <span className="spinner" /> : <IconCheck size={14} />}{tr.job.tryGood}</button>
      </div>
    </Dialog>
  );
}
