// Puxar as configurações da equipe: confirmar quem liberou, escolher, ver a prévia e gravar.
import { useEffect, useState, type ReactNode } from "react";
import { bytes } from "./agentSkills";
import { CodeCheck, Runs } from "./ConfigParts";
import { configsApi, runsText, type Change, type Choice, type Confirm, type Incoming, type Opened, type Written } from "./configs";
import DiffView from "./DiffView";
import { parseDiff } from "./diff";
import { IconAlert, IconCheck } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { notify } from "./notifications";
import type { View } from "./org";
import { memberName } from "./work";
import { tr } from "./i18n";

type Props = { view: View; project: string; close: (changed: boolean) => void; /** Tudo já está igual: marca esta versão como feita. */ same: (number: number) => void };

const writes = (f: Incoming) => f.take && !f.problem && !f.blocked.length && f.state !== "same";

export default function ConfigPull({ view, project, close, same }: Props) {
  const [data, setData] = useState<Opened | null>(null);
  const [asking, setAsking] = useState<Confirm | null>(null);
  const [take, setTake] = useState<Record<string, boolean>>({});
  const [replace, setReplace] = useState<Record<string, string[]>>({});
  const [keep, setKeep] = useState<string[]>([]);
  const [values, setValues] = useState<Record<string, string>>({});
  const [shown, setShown] = useState(false);
  const [plan, setPlan] = useState<Opened | null>(null);
  const [result, setResult] = useState<Written[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function run(work: () => Promise<void>) {
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  /** O app sugere trocar o que a pessoa nunca mudou. A decisão continua dela. */
  function start(got: Opened) {
    setData(got);
    setTake(Object.fromEntries(got.files.map((f) => [f.path, f.take])));
    setReplace(Object.fromEntries(got.files.map((f) => [f.path, f.lines.filter((l) => l.state === "replaced").map((l) => l.name)])));
  }
  const load = () => run(async () => {
    const got = await configsApi.pull(project, null, {});
    if (got.state === "confirm") return setAsking(got);
    setAsking(null);
    start(got);
  });
  useEffect(() => { void load(); }, [project]);

  const choices: Choice[] = data?.files.map((f) => ({ path: f.path, take: !!take[f.path], replace: replace[f.path] ?? [] })) ?? [];
  const wanted = data?.personal.filter((p) => data.files.some((f) => take[f.path] && f.needs.includes(p.name))) ?? [];
  const typed = Object.fromEntries(wanted.filter((p) => values[p.name]).map((p) => [p.name, values[p.name]]));
  const personal = data?.personal.map((p) => p.name) ?? [];
  const problem = error && <div className="banner danger small" role="alert"><span className="grow wrap">{error}</span></div>;
  const name = (id: string) => memberName(view, id);
  const title = data ? tr.configs.pullTitle(data.number) : tr.configs.title;

  const preview = () => run(async () => {
    const got = await configsApi.pull(project, choices, typed);
    if (got.state === "confirm") {
      // Saiu uma versão de outra pessoa no meio do caminho.
      setData(null);
      return setAsking(got);
    }
    if (got.number !== data!.number) {
      return start(got);
    }
    setPlan(got);
  });
  const write = () => run(async () => {
    const hide = plan!.files.filter((f) => writes(f) && f.git === "exposed" && !keep.includes(f.path)).map((f) => f.path);
    const done = await configsApi.write(project, choices, typed, plan!.token, hide);
    if (done.some((w) => w.error)) return setResult(done);
    notify(tr.configs.wroteAll(done.length), undefined, "success");
    close(true);
  });

  if (asking) {
    return (
      <Dialog title={tr.configs.confirmTitle} busy={busy} close={() => close(false)}>
        <CodeCheck code={asking.code} text={tr.configs.confirmText(name(asking.user))} />
        <p className="muted small org-p">{tr.configs.confirmOnce}</p>
        {problem}
        <div className="row end">
          <button type="button" disabled={busy} onClick={() => close(false)}>{tr.common.cancel}</button>
          <button type="button" className="primary" disabled={busy} onClick={() => void run(async () => { await configsApi.confirm(project, asking.code); await load(); })}>{tr.configs.matches}</button>
        </div>
      </Dialog>
    );
  }

  if (result) {
    return (
      <Dialog title={tr.configs.wroteSome} busy={false} close={() => close(true)}>
        <ul className="lib-list">
          {result.map((w) => <li key={w.path} className="small"><code>{w.path}</code> <span className={w.error ? "danger-text" : "lib-new"}>{w.error || tr.configs.wrote}</span></li>)}
        </ul>
        <div className="row end"><button type="button" className="primary" onClick={() => close(true)}>{tr.common.close}</button></div>
      </Dialog>
    );
  }

  const reveal = <button type="button" className="ghost" onClick={() => setShown(!shown)}>{shown ? tr.configs.hideValues : tr.configs.showValues}</button>;

  if (plan) {
    const going = plan.files.filter(writes);
    const left = plan.files.filter((f) => f.take && !writes(f) && f.state !== "same");
    return (
      <Dialog title={tr.configs.previewTitle} busy={busy} close={() => close(false)}>
        {going.length === 0 && <p className="org-p">{tr.configs.previewNothing}</p>}
        {going.length > 0 && <div className="row end">{reveal}</div>}
        <div className="lib-files">
          {going.map((f) => <FileCard key={f.path} file={f} open>{f.kind === "env" && f.lines.length ? <Lines file={f} personal={personal} shown={shown} changes /> : <Content file={f} shown={shown} />}</FileCard>)}
        </div>
        {left.length > 0 && (
          <>
            <strong className="small">{tr.configs.previewLeft}</strong>
            <ul className="lib-list">{left.map((f) => <li key={f.path} className="small"><code>{f.path}</code> <span className="lib-warn">{f.problem || tr.configs.blocked(f.blocked.join(", "))}</span></li>)}</ul>
          </>
        )}
        {problem}
        <div className="row end">
          <button type="button" disabled={busy} onClick={() => { setPlan(null); setError(""); }}>{tr.common.back}</button>
          <button type="button" className="primary" disabled={busy || going.length === 0} onClick={() => void write()}>{busy ? tr.configs.writing : tr.configs.write}</button>
        </div>
      </Dialog>
    );
  }

  const nothing = !!data && data.files.every((f) => f.state === "same" || !!f.problem);
  const risky = data?.files.some((f) => f.runs.length > 0);
  return (
    <Dialog title={title} busy={busy} close={() => close(false)}>
      {!data && !error && <p className="muted small org-p">{tr.common.loading}</p>}
      {data && <p className="muted small org-p">{tr.configs.pullFrom(name(data.author), name(data.by))}</p>}
      {data && data.since > 0 && <Changes since={data.since} changes={data.changes} />}
      {nothing && <p className="org-p"><IconCheck size={13} /> {tr.configs.allSame}</p>}
      {wanted.length > 0 && (
        <form className="stack work-env" onSubmit={(e) => { e.preventDefault(); void preview(); }}>
          <div className="row between"><strong className="small">{tr.configs.yours}</strong>{reveal}</div>
          <p className="muted small org-p">{tr.configs.yoursText}</p>
          {wanted.map((p) => (
            <label key={p.name}>
              <code>{p.name}</code>
              {p.note && <span className="muted small">{p.note}</span>}
              <input className="mono" type={shown ? "text" : "password"} autoComplete="off" spellCheck={false} value={values[p.name] ?? ""} onChange={(e) => setValues({ ...values, [p.name]: e.target.value })} />
            </label>
          ))}
          <button type="submit" style={{ display: "none" }} />
        </form>
      )}
      {data && (
        <>
          <div className="row between"><strong className="small">{tr.configs.filesTitle}</strong>{wanted.length === 0 && reveal}</div>
          {risky && <p className="small org-p lib-warn"><IconAlert size={12} /> {tr.configs.runsHelp}</p>}
          <div className="lib-files">
            {data.files.map((f) => {
              const merges = f.kind === "env" && f.lines.length > 0;
              const swaps = f.state === "differs" && !merges;
              const mine = replace[f.path] ?? [];
              return (
                <FileCard key={f.path} file={f} open={f.runs.length > 0 || (merges && f.state !== "same")}>
                  <div className="cfg-file">
                    {f.runs.length > 0 && <p className="small org-p lib-warn">{runsText(f.runs)}</p>}
                    {f.problem ? <p className="small org-p lib-warn">{f.problem}</p> : f.state !== "same" && (
                      <>
                        <label className="lib-check">
                          <input type="checkbox" checked={!!take[f.path]} onChange={(e) => setTake({ ...take, [f.path]: e.target.checked })} />
                          <span>{swaps ? tr.configs.useTeam : merges ? tr.configs.completeThis : tr.configs.writeThis}{swaps && <span className="muted small"> {f.behind && `${tr.configs.behind}. `}{tr.configs.useTeamText}</span>}</span>
                        </label>
                        {take[f.path] && f.git === "exposed" && (
                          <label className="lib-check">
                            <input type="checkbox" checked={!keep.includes(f.path)} onChange={(e) => setKeep(e.target.checked ? keep.filter((k) => k !== f.path) : [...keep, f.path])} />
                            <span>{tr.configs.ignoreHere} <span className="muted small">{tr.configs.ignoreText}</span></span>
                          </label>
                        )}
                      </>
                    )}
                  </div>
                  {merges ? <Lines file={f} personal={personal} shown={shown} chosen={mine} choose={(v, on) => setReplace({ ...replace, [f.path]: on ? [...mine, v] : mine.filter((x) => x !== v) })} /> : <Content file={f} shown={shown} />}
                </FileCard>
              );
            })}
          </div>
        </>
      )}
      {problem}
      <div className="row end">
        <button type="button" disabled={busy} onClick={() => close(false)}>{tr.common.cancel}</button>
        {nothing ? <button type="button" className="primary" onClick={() => same(data!.number)}>{tr.configs.markSame}</button>
          : <button type="button" className="primary" disabled={busy || !data || !choices.some((c) => c.take)} onClick={() => void preview()}>{tr.configs.preview}</button>}
      </div>
    </Dialog>
  );
}

function Changes({ since, changes }: { since: number; changes: Change[] }) {
  if (!changes.length) return <p className="small org-p">{tr.configs.changedNothing(since)}</p>;
  return (
    <div>
      <strong className="small">{tr.configs.changedSince(since)}</strong>
      <ul className="lib-list">
        {changes.map((c) => {
          const parts = [c.added.length > 0 && tr.configs.changeAdded(c.added.join(", ")), c.changed.length > 0 && tr.configs.changeChanged(c.changed.join(", ")), c.removed.length > 0 && tr.configs.changeRemoved(c.removed.join(", "))].filter(Boolean);
          return <li key={c.path} className="small wrap"><code>{c.path}</code> <span className="muted">{parts.join("; ") || tr.configs[`change_${c.state}`]}</span></li>;
        })}
      </ul>
    </div>
  );
}

function FileCard({ file, open, children }: { file: Incoming; open: boolean; children: ReactNode }) {
  const merges = file.kind === "env" && file.lines.length > 0 && file.state !== "same";
  return (
    <details className={"lib-file" + (file.runs.length ? " is-risky" : "")} open={open}>
      <summary>
        <code>{file.path}</code>
        <Runs runs={file.runs} />
        <span className="grow" />
        <span className={"small " + (file.problem || (file.state === "differs" && !merges) ? "lib-warn" : file.state === "same" ? "muted" : "lib-new")}>{file.problem ? tr.configs.state_out : merges ? tr.configs.state_merge : tr.configs[`state_${file.state}`]}</span>
        <span className="muted small">{bytes(file.size)}</span>
      </summary>
      {children}
    </details>
  );
}

/** Em um `.env`, esconde o valor até a pessoa pedir. */
const masked = (text: string) => text.replace(/^(\s*(?:export\s+)?[A-Za-z0-9_.]+=)(?=\S)[^\n]*/gm, "$1••••••");

function Content({ file, shown }: { file: Incoming; shown: boolean }) {
  if (file.text === null) return <p className="muted small org-p lib-text">{tr.configs.binaryFile(file.sha256)}</p>;
  const parsed = file.diff ? parseDiff(file.diff, file.path) : null;
  if (parsed?.hunks.length) return <div className="wrap-lines lib-diff"><DiffView parsed={parsed} split={false} /></div>;
  return <pre className="lib-text" tabIndex={0}>{file.kind === "env" && !shown ? masked(file.text) : file.text}</pre>;
}

/** Um `.env` que já existe, variável por variável. `changes`: só o que muda. */
function Lines({ file, personal, shown, changes, chosen, choose }: { file: Incoming; personal: string[]; shown: boolean; changes?: boolean; chosen?: string[]; choose?: (name: string, on: boolean) => void }) {
  const rows = file.lines.filter((l) => !changes || ["new", "filled", "replaced", "empty"].includes(l.state));
  const value = (v: string) => (shown ? v : v ? "••••••" : "");
  return (
    <ul className="lib-list cfg-lines">
      {rows.map((l) => (
        <li key={l.name} className="row small">
          <div className="grow">
            <code>{l.name}</code> <span className={l.state === "differs" ? "lib-warn" : "muted"}>{tr.configs[`line_${!choose ? l.state : chosen?.includes(l.name) ? "replaced" : l.state === "replaced" ? "differs" : l.state}`]}{l.behind && ` (${tr.configs.behind})`}</span>
            {shown && l.mine && <div className="muted mono cfg-value">{tr.configs.mine}: {value(l.mine)}</div>}
            {shown && l.team && <div className="muted mono cfg-value">{!personal.includes(l.name) && `${tr.configs.fromTeam}: `}{value(l.team)}</div>}
          </div>
          {choose && (l.state === "differs" || l.state === "replaced") && <label className="lib-check"><input type="checkbox" checked={!!chosen?.includes(l.name)} onChange={(e) => choose(l.name, e.target.checked)} /><span>{tr.configs.useTeamValue}</span></label>}
        </li>
      ))}
    </ul>
  );
}
