// Publicar as configurações do projeto: escolher os arquivos, dizer o que é pessoal e conferir o que sai.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { bytes } from "./agentSkills";
import { CodeCheck, Runs } from "./ConfigParts";
import { configsApi, type Confirm, type Personal, type PublishPlan, type Selected, type Source, type Start } from "./configs";
import { IconAlert, IconPlus } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { notify } from "./notifications";
import type { OrgStatus, View } from "./org";
import { memberName } from "./work";
import { tr } from "./i18n";

type Draft = { source: Source; vars: Record<string, Personal>; text: string | null; notes: Record<string, string> };
type Props = { view: View; project: string; close: () => void; done: (s: OrgStatus) => void };

const MARK = /\{\{sheepdesk:([A-Za-z_][A-Za-z0-9_]*)\}\}/g;
const marksOf = (text: string) => [...new Set([...text.matchAll(MARK)].map((m) => m[1]))];

function draftOf(source: Source): Draft {
  return {
    source,
    vars: Object.fromEntries(source.vars.filter((v) => v.personal).map((v) => [v.name, { name: v.name, note: v.note }])),
    text: source.text,
    notes: Object.fromEntries(source.personal.map((p) => [p.name, p.note])),
  };
}

function selected(d: Draft): Selected {
  if (d.source.kind === "env") return { path: d.source.path, personal: Object.values(d.vars) };
  if (d.source.kind === "binary" || d.text === null) return { path: d.source.path, personal: [] };
  return { path: d.source.path, text: d.text, personal: marksOf(d.text).map((name) => ({ name, note: d.notes[name] ?? "" })) };
}

export default function ConfigPublish({ view, project, close, done }: Props) {
  const [start, setStart] = useState<Start | null>(null);
  const [extra, setExtra] = useState<string[]>([]);
  const [other, setOther] = useState("");
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [drafts, setDrafts] = useState<Draft[] | null>(null);
  const [skip, setSkip] = useState<string[]>([]);
  const [plan, setPlan] = useState<PublishPlan | null>(null);
  const [asking, setAsking] = useState<Confirm | null>(null);
  const [read, setRead] = useState(false);
  const [shown, setShown] = useState(false);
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
  const begin = () => run(async () => {
    const s = await configsApi.start(project);
    setStart(s);
    setPicked(new Set(s.last));
  });
  useEffect(() => { void begin(); }, [project]);

  const load = () => run(async () => {
    const all = await configsApi.sources(project, [...picked]);
    const failed = all.filter((l) => !l.source);
    if (failed.length) throw failed.map((l) => l.error).join("\n");
    // Voltou para escolher outro arquivo: o que já foi marcado continua.
    setDrafts(all.map((l) => drafts?.find((d) => d.source.path === l.path && d.source.raw === l.source!.raw && JSON.stringify(d.source.vars) === JSON.stringify(l.source!.vars)) ?? draftOf(l.source!)));
  });
  const review = (without = skip) => run(async () => {
    setRead(false);
    setPlan(await configsApi.publishPlan(project, drafts!.map(selected), without));
  });
  const send = () => run(async () => {
    const status = await configsApi.publish(project, drafts!.map(selected), skip, plan!.token);
    notify(tr.configs.published(plan!.number), undefined, "success");
    done(status);
  });
  const update = (path: string, part: Partial<Draft>) => setDrafts(drafts!.map((d) => (d.source.path === path ? { ...d, ...part } : d)));
  const problem = error && <div className="banner danger small" role="alert"><span className="grow wrap">{error}</span></div>;

  if (asking) {
    return (
      <Dialog title={tr.configs.confirmTitle} busy={busy} close={() => setAsking(null)}>
        <CodeCheck code={asking.code} text={tr.configs.confirmText(memberName(view, asking.user))} />
        {problem}
        <div className="row end">
          <button type="button" disabled={busy} onClick={() => setAsking(null)}>{tr.common.back}</button>
          <button type="button" className="primary" disabled={busy} onClick={() => void run(async () => {
            await configsApi.confirm(project, asking.code);
            setAsking(null);
            if (plan) await review();
            else await begin();
          })}>{tr.configs.matches}</button>
        </div>
      </Dialog>
    );
  }

  if (plan) {
    const name = (id: string) => memberName(view, id);
    return (
      <Dialog title={tr.configs.reviewTitle(plan.number)} busy={busy} close={close}>
        {plan.notices.map((n) => (
          <div key={`${n.kind}:${n.name}:${n.path}`} className="banner warning small"><IconAlert size={14} /><span className="grow">{n.kind === "lost" ? tr.configs.noticeLost(n.name, n.path) : tr.configs.noticeRepeats(n.name, n.path)}</span></div>
        ))}
        {!plan.compared && <div className="banner warning small"><span className="grow">{tr.configs.notCompared}</span></div>}
        {plan.dropped.length > 0 && <p className="small org-p">{tr.configs.dropped(plan.dropped.join(", "))}</p>}
        <strong className="small">{tr.configs.reviewFiles}</strong>
        <div className="lib-files">
          {plan.files.map((f) => (
            <details key={f.path} className={"lib-file" + (f.runs.length ? " is-risky" : "")}>
              <summary>
                <code>{f.path}</code>
                <Runs runs={f.runs} />
                <span className="grow" />
                <span className={"small " + (f.state === "same" ? "muted" : "lib-new")}>{tr.configs[`file_${f.state}`]}</span>
                <span className="muted small">{bytes(f.size)}</span>
              </summary>
              {f.text === null ? <p className="muted small org-p lib-text">{tr.configs.binaryFile(f.sha256)}</p> : <pre className="lib-text" tabIndex={0}>{f.text}</pre>}
            </details>
          ))}
        </div>
        {plan.personal.length > 0 && (
          <>
            <strong className="small">{tr.configs.reviewPersonal}</strong>
            <ul className="lib-list">{plan.personal.map((p) => <li key={p.name} className="small"><code>{p.name}</code> <span className="muted">{p.note}</span></li>)}</ul>
          </>
        )}
        <strong className="small">{tr.configs.reviewReceivers}</strong>
        {plan.receivers.length === 0 ? <p className="muted small org-p">{tr.configs.reviewOnlyYou}</p> : (
          <ul className="lib-list">
            {plan.receivers.map((r) => (
              <li key={r.device} className="row">
                <label className="lib-check grow">
                  <input type="checkbox" checked={!r.problem && !skip.includes(r.device)} disabled={busy || !!r.problem} onChange={(e) => {
                    const next = e.target.checked ? skip.filter((s) => s !== r.device) : [...skip, r.device];
                    setSkip(next);
                    void review(next);
                  }} />
                  <span>
                    {name(r.user)} <span className="muted small">{r.computer} · <code>{r.code}</code></span>
                    {r.problem && <span className="small lib-warn"> {r.problem === "unknown" ? tr.configs.problem_unknown(name(r.by!.user)) : tr.configs[`problem_${r.problem}`]}</span>}
                  </span>
                </label>
                {r.by && <button type="button" className="ghost" disabled={busy} onClick={() => setAsking(r.by)}>{tr.configs.confirmBy}</button>}
              </li>
            ))}
          </ul>
        )}
        <label className="lib-check"><input type="checkbox" checked={read} onChange={(e) => setRead(e.target.checked)} /><span>{tr.configs.checked}</span></label>
        {problem}
        <div className="row end">
          <button type="button" disabled={busy} onClick={() => { setPlan(null); setError(""); }}>{tr.common.back}</button>
          <button type="button" className="primary" disabled={busy || !read} onClick={() => void send()}>{busy ? tr.configs.publishing : tr.configs.publish}</button>
        </div>
      </Dialog>
    );
  }

  if (drafts) {
    return (
      <Dialog title={tr.configs.markTitle} busy={busy} close={close}>
        <p className="muted small org-p">{tr.configs.markText}</p>
        <div className="row end"><button type="button" className="ghost" onClick={() => setShown(!shown)}>{shown ? tr.configs.hideValues : tr.configs.showValues}</button></div>
        <div className="lib-files">
          {drafts.map((d) => (
            <details key={d.source.path} className={"lib-file" + (d.source.lost.length ? " is-risky" : "")} open={drafts.length === 1 || d.source.lost.length > 0 || d.source.kind === "env"}>
              <summary>
                <code>{d.source.path}</code>
                <Runs runs={d.source.runs} />
                <span className="grow" />
                <span className="muted small">{d.source.kind === "env" ? tr.configs.varsCount(d.source.vars.length, Object.keys(d.vars).length) : bytes(d.source.size)}</span>
              </summary>
              <div className="cfg-file">
                {d.source.kind === "env" && <Vars draft={d} shown={shown} set={(vars) => update(d.source.path, { vars })} />}
                {d.source.kind === "text" && <Marks draft={d} set={(part) => update(d.source.path, part)} />}
                {d.source.kind === "binary" && <p className="muted small org-p">{tr.configs.binary}</p>}
              </div>
            </details>
          ))}
        </div>
        {problem}
        <div className="row end">
          <button type="button" disabled={busy} onClick={() => setDrafts(null)}>{tr.common.back}</button>
          <button type="button" className="primary" disabled={busy} onClick={() => void review()}>{tr.configs.review}</button>
        </div>
      </Dialog>
    );
  }

  const paths = start ? [...new Set([...start.last, ...start.candidates.map((c) => c.path), ...extra])] : [];
  const toggle = (path: string, on: boolean) => setPicked((p) => { const next = new Set(p); if (on) next.add(path); else next.delete(path); return next; });
  function add() {
    const path = other.trim().replace(/\\/g, "/").replace(/^\.\//, "");
    if (!path) return;
    setExtra([...extra, path]);
    toggle(path, true);
    setOther("");
  }
  return (
    <Dialog title={tr.configs.pickTitle} busy={busy} close={close}>
      <p className="muted small org-p">{tr.configs.pickText}</p>
      <div className="banner warning small"><IconAlert size={14} /><span className="grow">{tr.configs.onlyDev}</span></div>
      {start?.closed && <div className="banner warning small"><span className="grow">{tr.configs.pickClosed}</span></div>}
      {start?.confirm && <div className="banner warning small"><span className="grow">{tr.configs.pickConfirm(memberName(view, start.confirm.user))}</span><button type="button" onClick={() => setAsking(start.confirm)}>{tr.configs.confirmBy}</button></div>}
      {!start && !error && <p className="muted small org-p">{tr.common.loading}</p>}
      {start && paths.length === 0 && <p className="muted small org-p">{tr.configs.pickNone}</p>}
      <ul className="lib-list">
        {paths.map((path) => {
          const c = start!.candidates.find((x) => x.path === path);
          return (
            <li key={path}>
              <label className="lib-check">
                <input type="checkbox" checked={picked.has(path)} onChange={(e) => toggle(path, e.target.checked)} />
                <span className="grow"><code>{path}</code>{c && <span className="muted small"> {bytes(c.size)}</span>}{start!.last.includes(path) && <span className="tag">{tr.configs.pickLast}</span>}{c?.git === "exposed" && <span className="tag warn">{tr.configs.pickExposed}</span>}</span>
              </label>
            </li>
          );
        })}
      </ul>
      {start && (
        <form className="row" onSubmit={(e) => { e.preventDefault(); add(); }}>
          <input className="mono grow" aria-label={tr.configs.pickOther} placeholder={tr.configs.pickOther} spellCheck={false} value={other} onChange={(e) => setOther(e.target.value)} />
          <button type="submit" disabled={!other.trim()}><IconPlus size={14} />{tr.configs.pickAdd}</button>
        </form>
      )}
      {problem}
      <div className="row end">
        <button type="button" disabled={busy} onClick={close}>{tr.common.cancel}</button>
        <button type="button" className="primary" disabled={busy || picked.size === 0} onClick={() => void load()}>{tr.configs.next}</button>
      </div>
    </Dialog>
  );
}

function Vars({ draft, shown, set }: { draft: Draft; shown: boolean; set: (vars: Draft["vars"]) => void }) {
  const { source, vars } = draft;
  if (source.vars.length === 0) return <p className="muted small org-p">{tr.configs.noVars}</p>;
  return (
    <ul className="lib-list cfg-vars">
      {source.vars.map((v) => {
        const mine = vars[v.name];
        const choose = (personal: boolean) => {
          const next = { ...vars };
          if (personal) next[v.name] = { name: v.name, note: v.note };
          else delete next[v.name];
          set(next);
        };
        return (
          <li key={v.name} className="cfg-var">
            <div className="grow small"><code>{v.name}</code><div className="muted mono cfg-value">{shown ? v.value : v.value ? "••••••" : ""}</div></div>
            {mine && <input aria-label={`${v.name}: ${tr.configs.note}`} placeholder={tr.configs.note} maxLength={200} value={mine.note} onChange={(e) => set({ ...vars, [v.name]: { name: v.name, note: e.target.value } })} />}
            <div className="segmented" role="group" aria-label={v.name}>
              <button type="button" className={mine ? "" : "active"} aria-pressed={!mine} onClick={() => choose(false)}>{tr.configs.team}</button>
              <button type="button" className={mine ? "active" : ""} aria-pressed={!!mine} onClick={() => choose(true)}>{tr.configs.personal}</button>
            </div>
          </li>
        );
      })}
    </ul>
  );
}

/** Um nome a partir do que vem antes do valor na mesma linha: `"apiKey": "` vira API_KEY. */
function nameFor(before: string) {
  const key = /([A-Za-z_][\w.-]*)["']?\s*(?:=>|[:=])\s*["']?$/.exec(before)?.[1] ?? "";
  return key.replace(/([a-z0-9])([A-Z])/g, "$1_$2").replace(/[^A-Za-z0-9]+/g, "_").toUpperCase();
}

function Marks({ draft, set }: { draft: Draft; set: (part: Partial<Draft>) => void }): ReactNode {
  const { source, notes } = draft;
  const text = draft.text ?? "";
  const area = useRef<HTMLTextAreaElement>(null);
  const [chosen, setChosen] = useState<{ from: number; to: number; name: string } | null>(null);
  const [error, setError] = useState("");
  const names = marksOf(text);

  function pick() {
    const { selectionStart: from, selectionEnd: to } = area.current!;
    const part = text.slice(from, to);
    if (!part.trim() || part.includes("\n") || part.includes("{{") || part.includes("}}")) return setError(tr.configs.selectOneLine);
    setError("");
    setChosen({ from, to, name: nameFor(text.slice(text.lastIndexOf("\n", from - 1) + 1, from)) });
  }
  function mark() {
    if (!/^[A-Za-z_][A-Za-z0-9_]{0,99}$/.test(chosen!.name)) return setError(tr.configs.badName);
    const part = text.slice(chosen!.from, chosen!.to);
    const tag = `{{sheepdesk:${chosen!.name}}}`;
    // Um valor longo repetido é o mesmo segredo em outro lugar.
    set({ text: part.length >= 6 ? text.split(part).join(tag) : text.slice(0, chosen!.from) + tag + text.slice(chosen!.to) });
    setChosen(null);
    setError("");
  }
  return (
    <div className="stack">
      {source.lost.length > 0 && <div className="banner warning small"><IconAlert size={14} /><span className="grow">{tr.configs.lost(source.lost.join(", "))}</span></div>}
      <p className="muted small org-p">{tr.configs.selectText}</p>
      <textarea ref={area} readOnly className="mono cfg-text" rows={Math.min(18, text.split("\n").length + 1)} aria-label={source.path} value={text} />
      {chosen ? (
        <form className="row" onSubmit={(e) => { e.preventDefault(); mark(); }}>
          <input autoFocus className="mono grow" aria-label={tr.configs.markName} placeholder={tr.configs.markName} maxLength={100} spellCheck={false} value={chosen.name} onChange={(e) => setChosen({ ...chosen, name: e.target.value })} />
          <button type="button" onClick={() => setChosen(null)}>{tr.common.cancel}</button>
          <button type="submit" className="primary">{tr.configs.markNow}</button>
        </form>
      ) : (
        <div className="row">
          <button type="button" onClick={pick}>{tr.configs.markSelection}</button>
          {names.length > 0 && text !== source.raw && <button type="button" className="ghost" onClick={() => set({ text: source.raw })}>{tr.configs.markReset}</button>}
        </div>
      )}
      {error && <p className="small danger-text org-p" role="alert">{error}</p>}
      {names.map((n) => (
        <label key={n} className="cfg-note">
          <code>{n}</code>
          <input placeholder={tr.configs.note} maxLength={200} value={notes[n] ?? ""} onChange={(e) => set({ notes: { ...notes, [n]: e.target.value } })} />
        </label>
      ))}
    </div>
  );
}
