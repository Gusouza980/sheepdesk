import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import {
  AI_NAME,
  agentSkills,
  bytes,
  joinNames,
  nameProblem,
  when,
  type AgentSkill,
  type AiId,
  type ShareMode,
  type SharePlan,
  type SkillTarget,
  type TrashItem,
} from "./agentSkills";
import { IconAlert, IconCheck, IconPlus, IconRotateCcw, IconTrash } from "./Icons";
import { notify } from "./notifications";
import { tr } from "./i18n";

function Dialog({ title, busy, close, children }: { title: string; busy?: boolean; close: () => void; children: ReactNode }) {
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) close();
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [busy, close]);
  return (
    <div className="overlay">
      <div className="modal sk-modal" role="dialog" aria-modal="true" aria-label={title}>
        <h2>{title}</h2>
        {children}
      </div>
    </div>
  );
}

/** Escolha de IA e lugar, comum a criar e a usar em outra IA. */
function useTarget(targets: SkillTarget[], first: AiId | undefined) {
  const ais = useMemo(() => [...new Set(targets.map((t) => t.ai))], [targets]);
  const [ai, setAi] = useState<AiId>(first ?? ais[0]);
  const [picked, setPicked] = useState("");
  const options = targets.filter((t) => t.ai === ai);
  const target = options.find((t) => t.root_id === picked) ?? options[0];
  // Trocar de IA mantém o lugar (global ou o mesmo projeto).
  function changeAi(next: AiId) {
    const place = target?.place;
    setAi(next);
    setPicked(targets.find((t) => t.ai === next && t.place === place)?.root_id ?? "");
  }
  const fields = (
    <>
      <div className="sk-field">
        <span>{tr.common.ai}</span>
        <div className="segmented" role="group" aria-label={tr.common.ai}>
          {ais.map((id) => (
            <button key={id} type="button" className={ai === id ? "active" : ""} aria-pressed={ai === id} onClick={() => changeAi(id)}>
              {AI_NAME[id]}
            </button>
          ))}
        </div>
      </div>
      <label className="sk-field">
        {tr.agentSkills.where}
        <select value={target?.root_id ?? ""} onChange={(e) => setPicked(e.target.value)}>
          {options.map((t) => (
            <option key={t.root_id} value={t.root_id}>
              {t.project_id == null ? tr.agentSkills.allProjects(t.place) : tr.agentSkills.project(t.place)}
            </option>
          ))}
        </select>
      </label>
    </>
  );
  return { target, fields };
}

export function NewSkillDialog({ targets, close, done }: { targets: SkillTarget[]; close: () => void; done: (id: string) => void }) {
  const { target, fields } = useTarget(targets, undefined);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [body, setBody] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const wrong = nameProblem(name);
  const ready = !!name && !wrong && !!description.trim() && description.length <= 1024 && !!body.trim() && !!target;

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (!ready || busy || !target) return;
    setBusy(true);
    setError("");
    try {
      const id = await agentSkills.create(target.root_id, name, description, body);
      notify(tr.agentSkills.skillCreated, `${target.path}/${name}`, "success");
      done(id);
    } catch (err) {
      setError(String(err));
      setBusy(false);
    }
  }

  return (
    <Dialog title={tr.agentSkills.newSkill} busy={busy} close={close}>
      <form className="sk-form" onSubmit={submit}>
        <div className="sk-two">{fields}</div>
        <label className="sk-field">
          {tr.common.name}
          <input className="mono" autoFocus value={name} placeholder={tr.agentSkills.reviewPr} onChange={(e) => setName(e.target.value)} aria-invalid={!!wrong} />
          {wrong && <span className="sk-wrong">{wrong}</span>}
        </label>
        <label className="sk-field">
          {tr.common.description}
          <textarea
            rows={3}
            value={description}
            placeholder={tr.agentSkills.whatItDoesAndWhenTo}
            onChange={(e) => setDescription(e.target.value)}
          />
          <span className={description.length > 1024 ? "sk-wrong" : "muted small"}>
            {tr.agentSkills.of1024CharactersAiUsesThis(description.length)}
          </span>
        </label>
        <label className="sk-field">
          {tr.agentSkills.instructions}
          <textarea className="mono" rows={9} value={body} placeholder={tr.agentSkills.stepByStepInMarkdown} onChange={(e) => setBody(e.target.value)} />
        </label>
        {target && (
          <p className="sk-note">
            {tr.agentSkills.createsVisibleTo(`${target.path}/${name || tr.agentSkills.name}/SKILL.md`, joinNames(target.seen_by.map((a) => AI_NAME[a])))}
          </p>
        )}
        {error && (
          <div className="banner danger small" role="alert">
            <span>{error}</span>
          </div>
        )}
        <div className="row end">
          <button type="button" className="ghost" disabled={busy} onClick={close}>
            {tr.common.cancel}
          </button>
          <button type="submit" className="primary" disabled={!ready || busy}>
            {busy ? <span className="spinner" /> : <IconPlus size={14} />}
            {tr.agentSkills.createSkill}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

type ShareProps = { skill: AgentSkill; targets: SkillTarget[]; links: boolean; close: () => void; done: (id: string) => void };

export function ShareDialog({ skill, targets, links, close, done }: ShareProps) {
  const usable = useMemo(() => targets.filter((t) => t.root_id !== skill.root_id), [targets, skill.root_id]);
  // Começa por uma IA que ainda não enxerga a skill.
  const first = usable.find((t) => !skill.ais.some((a) => a.ai === t.ai))?.ai;
  const { target, fields } = useTarget(usable, first);
  const [mode, setMode] = useState<ShareMode>("copy");
  const [plan, setPlan] = useState<SharePlan | null>(null);
  const [replace, setReplace] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [round, setRound] = useState(0);
  const root = target?.root_id;
  const canLink = links && (skill.origin === "user" || skill.origin === "project");

  useEffect(() => {
    if (!root) return;
    let live = true;
    setPlan(null);
    setReplace(false);
    agentSkills.sharePlan(skill.id, root, mode).then(
      (p) => {
        if (!live) return;
        setPlan(p);
        if (!round) setError("");
      },
      (e) => live && setError(String(e)),
    );
    return () => {
      live = false;
    };
  }, [skill.id, root, mode, round]);

  // Outra escolha apaga o erro da anterior.
  useEffect(() => {
    setError("");
    setRound(0);
  }, [root, mode]);

  async function apply() {
    if (!plan || !root || busy) return;
    setBusy(true);
    setError("");
    try {
      const out = await agentSkills.shareApply(skill.id, root, mode, plan.token, replace);
      notify(mode === "link" ? tr.agentSkills.linkCreated : tr.agentSkills.skillCopied, plan.to, "success");
      done(out.id);
    } catch (e) {
      setError(String(e));
      setRound((n) => n + 1);
      setBusy(false);
    }
  }

  return (
    <Dialog title={tr.agentSkills.useInAnotherAi2(skill.name)} busy={busy} close={close}>
      <div className="sk-form">
        <div className="sk-two">{fields}</div>
        {canLink && (
          <div className="sk-field">
            <span>{tr.agentSkills.how}</span>
            <div className="segmented" role="group" aria-label={tr.agentSkills.how}>
              <button type="button" className={mode === "copy" ? "active" : ""} aria-pressed={mode === "copy"} onClick={() => setMode("copy")}>
                {tr.agentSkills.independentCopy}
              </button>
              <button type="button" className={mode === "link" ? "active" : ""} aria-pressed={mode === "link"} onClick={() => setMode("link")}>
                {tr.agentSkills.linkToTheOriginal}
              </button>
            </div>
          </div>
        )}

        {error && (
          <div className="banner danger small" role="alert">
            <span>{error}</span>
          </div>
        )}
        {!plan && !error && (
          <p className="muted small">
            <span className="spinner" /> {tr.agentSkills.checkingTheDestination}
          </p>
        )}
        {plan && (
          <div className="sk-plan">
            <strong>{tr.agentSkills.whatWillBeWritten}</strong>
            <dl>
              <dt>{tr.agentSkills.from}</dt>
              <dd>
                <code>{plan.from}</code>
              </dd>
              <dt>{tr.agentSkills.to}</dt>
              <dd>
                <code>{plan.to}</code>
              </dd>
              <dt>{tr.agentSkills.readBy}</dt>
              <dd>{joinNames(plan.seen_by.map((a) => AI_NAME[a]))}</dd>
            </dl>
            {plan.mode === "link" ? (
              <p className="small">{tr.agentSkills.symbolicLinkNoFilesAreCopied}</p>
            ) : (
              <ul className="sk-plan-files">
                {plan.files.map((f) => (
                  <li key={f.path}>
                    <code>{f.path}</code>
                    {f.script && <span className="sk-flag warn">{tr.agentSkills.executable}</span>}
                    <span className="muted small">{bytes(f.size)}</span>
                  </li>
                ))}
              </ul>
            )}
            {plan.hidden > 0 && (
              <p className="small muted">{plan.hidden === 1 ? tr.agentSkills.n1ItemIs : tr.agentSkills.itemsAre(plan.hidden)} {tr.agentSkills.leftOutBecauseItLooksLike}</p>
            )}
            {plan.skipped_links.length > 0 && <p className="small muted">{tr.agentSkills.linksLeftOut(plan.skipped_links.join(", "))}</p>}
            {plan.warnings.map((w) => (
              <p key={w} className="small sk-warn">
                <IconAlert size={13} />
                <span>{w}</span>
              </p>
            ))}
            {plan.conflict && (
              <label className="sk-replace">
                <input type="checkbox" checked={replace} onChange={(e) => setReplace(e.target.checked)} />
                <span>
                  {plan.conflict === "same" ? tr.agentSkills.thereIsAlreadyIdenticalCopyAt : tr.agentSkills.thereIsAlreadyAnotherSkillWith}{" "}{tr.agentSkills.replaceItAndMoveCurrentOne}
                </span>
              </label>
            )}
          </div>
        )}
        <div className="row end">
          <button type="button" className="ghost" disabled={busy} onClick={close}>
            {tr.common.cancel}
          </button>
          <button type="button" className="primary" disabled={!plan || busy || (!!plan.conflict && !replace)} onClick={() => void apply()}>
            {busy ? <span className="spinner" /> : <IconCheck size={14} />}
            {mode === "link" ? tr.agentSkills.createLink : plan ? tr.agentSkills.copyFiles(plan.files.length) : tr.common.copy}
          </button>
        </div>
      </div>
    </Dialog>
  );
}

export function TrashDialog({ close, changed }: { close: () => void; changed: () => Promise<void> }) {
  const [items, setItems] = useState<TrashItem[] | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState("");
  const [asking, setAsking] = useState("");

  const load = useCallback(() => {
    agentSkills.trash().then(setItems, (e) => {
      setItems([]);
      setError(String(e));
    });
  }, []);
  useEffect(load, [load]);

  async function act(id: string, work: () => Promise<unknown>, after?: () => Promise<void>) {
    if (busy) return;
    setBusy(id);
    setError("");
    try {
      await work();
      load();
      await after?.();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy("");
      setAsking("");
    }
  }

  return (
    <Dialog title={tr.agentSkills.skillsTrash} busy={!!busy} close={close}>
      <p className="muted small">{tr.agentSkills.everythingYouRemovedOrReplacedThrough}</p>
      {error && (
        <div className="banner danger small" role="alert">
          <span>{error}</span>
        </div>
      )}
      {!items ? (
        <span className="spinner" />
      ) : !items.length ? (
        <p className="sk-note">{tr.agentSkills.theTrashIsEmpty}</p>
      ) : (
        <ul className="sk-trash">
          {items.map((t) => (
            <li key={t.id}>
              <div className="grow">
                <strong>{t.name}</strong>
                <code>{t.path}</code>
                <span className="muted small">
                  {t.reason === "substituida" ? tr.agentSkills.replaced : t.link ? tr.agentSkills.linkRemoved : tr.agentSkills.removed} {when(t.removed_at)}
                </span>
              </div>
              {asking === t.id ? (
                <>
                  <button type="button" className="stop" disabled={!!busy} onClick={() => void act(t.id, () => agentSkills.purge(t.id))}>
                    {tr.agentSkills.deletePermanentlyCannotBeUndone}
                  </button>
                  <button type="button" className="ghost" onClick={() => setAsking("")}>
                    {tr.common.cancel}
                  </button>
                </>
              ) : (
                <>
                  <button type="button" disabled={!!busy} onClick={() => void act(t.id, () => agentSkills.restore(t.id), changed)}>
                    {busy === t.id ? <span className="spinner" /> : <IconRotateCcw size={14} />}
                    {tr.common.restore}
                  </button>
                  <button type="button" className="ghost icon-btn" title={tr.agentSkills.deletePermanently} aria-label={tr.agentSkills.permanentlyDelete(t.name)} disabled={!!busy} onClick={() => setAsking(t.id)}>
                    <IconTrash size={14} />
                  </button>
                </>
              )}
            </li>
          ))}
        </ul>
      )}
      <div className="row end">
        <button type="button" onClick={close}>
          {tr.common.close}
        </button>
      </div>
    </Dialog>
  );
}
