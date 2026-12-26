// O commit de um trabalho feito direto na branch de destino, onde não há PR para prepará-lo.
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import type { AiSessionView } from "./AiSessionsTab";
import { workApi } from "./job";
import { Dialog } from "./LibraryDialogs";
import { notify } from "./notifications";
import { Failed } from "./OrgFlow";
import { tr } from "./i18n";

export default function CommitDialog({ session, close, done }: { session: AiSessionView; close: () => void; done: () => void }) {
  const [files, setFiles] = useState<string[] | null>(null);
  const [message, setMessage] = useState(session.work.title);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const load = useCallback(() => invoke<{ files: { path: string }[] }>("ai_session_diff", { id: session.id }).then((d) => setFiles(d.files.map((f) => f.path)), (e) => setError(String(e))), [session.id]);
  useEffect(() => void load(), [load]);

  async function commit() {
    setBusy(true);
    setError("");
    try {
      await workApi.commit(session.id, message.trim());
      notify(tr.taskFlow.committed, message.trim(), "success");
      done();
    } catch (e) {
      setError(String(e));
      setBusy(false);
      void load();
    }
  }

  return (
    <Dialog title={tr.taskFlow.commitTitle} busy={busy} close={close}>
      <p className="muted small">{tr.taskFlow.commitText(session.branch)}</p>
      <Failed text={error} />
      {!files ? !error && <p className="muted small row"><span className="spinner" />{tr.common.loading}</p> : files.length ? <ul className="job-list mono small">{files.map((f) => <li key={f}>{f}</li>)}</ul> : <p className="small">{tr.taskFlow.commitNone}</p>}
      <label>{tr.job.commitMessage}<input value={message} disabled={busy} onChange={(e) => setMessage(e.target.value)} /></label>
      <div className="row end">
        <button type="button" className="ghost" disabled={busy} onClick={close}>{tr.common.cancel}</button>
        <button type="button" className="primary" disabled={busy || !files?.length || !message.trim()} onClick={() => void commit()}>{busy ? tr.job.committing : tr.job.commitAll}</button>
      </div>
    </Dialog>
  );
}
