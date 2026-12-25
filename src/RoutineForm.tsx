// Criar ou editar uma rotina: o que verificar, onde, quando e, se couber, com qual IA.
import { useEffect, useRef, useState, type FormEvent } from "react";
import { ai, type Provider, type SettingsView } from "./ai";
import { ActionCard } from "./AiSettings";
import type { Project } from "./api";
import { IconAlert, IconArrowLeft, IconPlus } from "./Icons";
import { dayName, KINDS, needsAi, newDraft, routinesApi, toTime, type RoutineDraft, type RoutineItem, type RoutineKind } from "./routines";
import { tr } from "./i18n";

type Props = { projects: Project[]; addProject: () => void; edit?: RoutineItem; fallback: string; close: (saved: boolean) => void };

const DAYS = [0, 1, 2, 3, 4, 5, 6];

function draftOf(r: RoutineItem): RoutineDraft {
  const { name, kind, projects, days, at, ai, provider, model, effort, switch_ai, prompt } = r;
  return { name, kind, projects, days, at, ai, provider, model, effort, switch_ai, prompt };
}

export default function RoutineForm({ projects, addProject, edit, fallback, close }: Props) {
  const [settings, setSettings] = useState<SettingsView | null>(null);
  const [draft, setDraft] = useState<RoutineDraft | null>(() => (edit ? draftOf(edit) : null));
  /** `undefined`: ainda conferindo. */
  const [free, setFree] = useState<string | null | undefined>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const back = useRef<HTMLButtonElement>(null);
  const name = useRef<HTMLInputElement>(null);

  useEffect(() => {
    back.current?.focus();
    ai.settings().then(setSettings, (e) => setError(String(e)));
    routinesApi.freeSupport().then(setFree, (e) => setFree(String(e)));
  }, []);
  const kind = draft?.kind;
  useEffect(() => {
    if (kind && !edit) name.current?.focus();
  }, [kind, edit]);

  const set = (change: Partial<RoutineDraft>) => setDraft((d) => d && { ...d, ...change });
  const pick = (k: RoutineKind) => settings && setDraft(newDraft(k, k === "review" ? settings.settings.review : settings.settings.summary));

  async function save(e: FormEvent) {
    e.preventDefault();
    if (!draft) return;
    setBusy(true);
    setError("");
    try {
      await routinesApi.save(edit?.id ?? null, draft);
      close(true);
    } catch (x) {
      setError(String(x));
      setBusy(false);
    }
  }

  const top = (
    <div className="row">
      <button type="button" className="ghost" ref={back} onClick={() => close(false)}><IconArrowLeft size={14} />{tr.routines.back}</button>
    </div>
  );
  const problem = error && <div role="alert" className="banner danger"><IconAlert size={16} /><span className="grow">{error}</span></div>;

  if (!draft)
    return (
      <div className="stack err">
        {top}
        {problem}
        <h2>{tr.routines.choose}</h2>
        <ul className="rt-kinds">
          {KINDS.map((k) => {
            const off = k === "free" && !!free;
            return (
              <li key={k}>
                <button type="button" disabled={off || !settings || (k === "free" && free === undefined)} onClick={() => pick(k)}>
                  <span className="row">
                    <b>{tr.routines.kindName(k)}</b>
                    <span className="tag">{k === "free" ? tr.routines.onlyClaude : needsAi(k) ? tr.routines.aiAlways : tr.routines.aiOptional}</span>
                  </span>
                  <span className="muted">{tr.routines.kindText(k)}</span>
                  {off && <span className="warn-text small">{tr.routines.unavailable}: {free}</span>}
                </button>
              </li>
            );
          })}
        </ul>
      </div>
    );

  const isFree = draft.kind === "free";
  const providers: Provider[] = (settings?.providers ?? []).filter((p) => !isFree || p.id === "claude-cli");
  const ready = draft.name.trim() && draft.projects.length > 0 && draft.days > 0 && (!isFree || draft.prompt.trim());
  const toggle = (id: number) => set({ projects: draft.projects.includes(id) ? draft.projects.filter((p) => p !== id) : [...draft.projects, id] });

  return (
    <form className="stack err rt-form" onSubmit={save}>
      {top}
      {problem}
      <div className="row">
        <h2>{edit ? tr.routines.editTitle : tr.routines.newTitle(tr.routines.kindName(draft.kind))}</h2>
        {!edit && <button type="button" className="ghost" onClick={() => setDraft(null)}>{tr.routines.changeKind}</button>}
      </div>
      <p className="muted err-intro">
        {tr.routines.kindText(draft.kind)} {draft.kind === "review" && tr.routines.reviewHint}
      </p>
      {isFree && free && <div className="banner warning"><IconAlert size={16} /><span className="grow">{tr.routines.unavailable}: {free}</span></div>}

      <label>
        {tr.routines.name}
        <input ref={name} value={draft.name} maxLength={80} required onChange={(e) => set({ name: e.target.value })} />
      </label>

      {isFree && (
        <label>
          {tr.routines.prompt}
          <textarea rows={5} value={draft.prompt} maxLength={4000} required placeholder={tr.routines.promptPlaceholder} onChange={(e) => set({ prompt: e.target.value })} />
          <span className="muted small">{tr.routines.promptHint}</span>
        </label>
      )}

      <div className="field" role="group" aria-label={tr.routines.projects}>
        <div className="row between">
          <span className="field-label">{tr.routines.projects}</span>
          {projects.length > 1 && (
            <button type="button" className="ghost small" onClick={() => set({ projects: draft.projects.length === projects.length ? [] : projects.map((p) => p.id) })}>
              {draft.projects.length === projects.length ? tr.routines.noneProjects : tr.routines.allProjects}
            </button>
          )}
        </div>
        {projects.length === 0 ? (
          <div className="row muted">
            <span>{tr.routines.noProjects}</span>
            <button type="button" onClick={addProject}><IconPlus size={14} />{tr.app.addProject}</button>
          </div>
        ) : (
          <div className="rt-projects">
            {projects.map((p) => (
              <label key={p.id} className="check">
                <input type="checkbox" checked={draft.projects.includes(p.id)} onChange={() => toggle(p.id)} />
                <span className="ellipsis" title={p.name}>{p.name}</span>
              </label>
            ))}
          </div>
        )}
      </div>

      <div className="rt-when">
        <div className="field" role="group" aria-label={tr.routines.days}>
          <span className="field-label">{tr.routines.days}</span>
          <div className="rt-days">
            {DAYS.map((d) => {
              const on = !!((draft.days >> d) & 1);
              return (
                <button key={d} type="button" aria-pressed={on} className={on ? "active" : ""} aria-label={dayName(d, "long")} title={dayName(d, "long")} onClick={() => set({ days: draft.days ^ (1 << d) })}>
                  {dayName(d, "short").replace(".", "")}
                </button>
              );
            })}
          </div>
        </div>
        <label>
          {tr.routines.time}
          <input
            type="time"
            required
            value={toTime(draft.at)}
            onChange={(e) => {
              const [h, m] = e.target.value.split(":").map(Number);
              if (Number.isFinite(h) && Number.isFinite(m)) set({ at: h * 60 + m });
            }}
          />
        </label>
      </div>
      <p className="muted small rt-note">{tr.routines.howItRuns}</p>

      {!needsAi(draft.kind) && (
        <label className="err-check">
          <input type="checkbox" checked={draft.ai} onChange={(e) => set({ ai: e.target.checked })} />
          <span>{tr.routines.useAi(draft.kind)}<span className="muted small rt-under">{tr.routines.useAiHint}</span></span>
        </label>
      )}
      {draft.ai && settings && (
        <>
          <ActionCard
            title={tr.routines.ai}
            hint={tr.routines.aiHint}
            action={{ provider: draft.provider, model: draft.model, effort: draft.effort }}
            providers={providers}
            change={(a) => set({ provider: a.provider, model: a.model, effort: a.effort ?? "" })}
          />
          {!isFree && (
            <label className="err-check">
              <input type="checkbox" checked={draft.switch_ai} onChange={(e) => set({ switch_ai: e.target.checked })} />
              <span>{tr.routines.switchAi(fallback)}<span className="muted small rt-under">{tr.routines.switchHint}</span></span>
            </label>
          )}
        </>
      )}

      <div className="row">
        <button type="submit" className="primary" disabled={busy || !ready}>{busy ? tr.routines.saving : edit ? tr.routines.save : tr.routines.createIt}</button>
        <button type="button" disabled={busy} onClick={() => close(false)}>{tr.routines.cancel}</button>
        {edit?.active && <span className="muted small">{tr.routines.editHint}</span>}
      </div>
    </form>
  );
}
