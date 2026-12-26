// Guardar na tarefa o que saiu do trabalho. Nada vai sozinho: cada item é um clique da pessoa.
import { useState } from "react";
import type { AiSessionView } from "./AiSessionsTab";
import { api } from "./api";
import { IconCheck, IconPullRequest, IconTasks } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { notify } from "./notifications";
import { Failed } from "./OrgFlow";
import { tr } from "./i18n";

/** O trabalho ainda tem a tarefa de onde veio. */
export const hasTask = (s: AiSessionView) => s.task_id != null && s.work.task_title !== null;
export const pullKept = (s: AiSessionView) => !!s.work.pull && s.work.kept.pulls.some((p) => p.url === s.work.pull!.url);
export function keptText(s: AiSessionView) {
  const { pulls, summary } = s.work.kept;
  return pulls.length && summary ? tr.taskResult.both : pulls.length ? tr.taskResult.onlyPull : summary ? tr.taskResult.onlySummary : tr.taskResult.nothing;
}

function SummaryDialog({ session: s, close, saved }: { session: AiSessionView; close: () => void; saved: () => void }) {
  const kept = s.work.kept.summary;
  const fromAi = s.work.talk?.summary.trim() ?? "";
  const [text, setText] = useState(kept || fromAi);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function save() {
    setBusy(true);
    setError("");
    try {
      await api.taskResultSummary(s.task_id!, text);
      notify(text.trim() ? tr.taskResult.summarySaved : tr.taskResult.summaryCleared, s.work.task_title ?? "", "success");
      saved();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  return (
    <Dialog title={tr.taskResult.dialog} busy={busy} close={close}>
      <p className="muted small">{tr.taskResult.dialogText}</p>
      <Failed text={error} />
      <label>{tr.taskResult.summary}<textarea rows={12} autoFocus value={text} disabled={busy} placeholder={tr.taskResult.placeholder} onChange={(e) => setText(e.target.value)} /></label>
      <div className="row end">
        {kept && fromAi && fromAi !== text.trim() && <button type="button" className="ghost" disabled={busy} onClick={() => setText(fromAi)}>{tr.taskResult.useAi}</button>}
        <span className="grow" />
        <button type="button" className="ghost" disabled={busy} onClick={close}>{tr.common.cancel}</button>
        <button type="button" className="primary" disabled={busy || (!text.trim() && !kept)} onClick={() => void save()}>{tr.common.save}</button>
      </div>
    </Dialog>
  );
}

/** Os botões de guardar. `opened`: avisa quem está em volta que há uma janela por cima. */
export default function TaskKeep({ session: s, changed, opened }: { session: AiSessionView; changed: () => void; opened?: (open: boolean) => void }) {
  const [editing, setEditing] = useState(false);
  const [busy, setBusy] = useState(false);
  const { pull } = s.work;
  const edit = (open: boolean) => {
    setEditing(open);
    opened?.(open);
  };

  async function keepPull() {
    setBusy(true);
    try {
      await api.taskResultPull(s.id);
      notify(tr.taskResult.pullSaved(pull!.number), pull!.title, "success");
      changed();
    } catch (e) {
      notify(tr.taskResult.savePull(pull!.number), String(e), "danger");
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      {pull && (pullKept(s)
        ? <span className="row small muted"><IconCheck size={13} className="ok" />{tr.taskResult.pullSaved(pull.number)}</span>
        : <button type="button" disabled={busy} onClick={() => void keepPull()}><IconPullRequest size={14} />{tr.taskResult.savePull(pull.number)}</button>)}
      <button type="button" onClick={() => edit(true)}><IconTasks size={14} />{s.work.kept.summary ? tr.taskResult.editSummary : tr.taskResult.saveSummary}</button>
      {editing && (
        <div onClick={(e) => e.stopPropagation()}>
          <SummaryDialog session={s} close={() => edit(false)} saved={() => { edit(false); changed(); }} />
        </div>
      )}
    </>
  );
}
