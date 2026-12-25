// Devolver à IA: uma falha ou um comentário vira um pedido, que a pessoa lê e pode mudar antes de levar.
import { useEffect, useState } from "react";
import type { AiSessionView } from "./AiSessionsTab";
import { IconTerminal } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { Failed } from "./OrgFlow";
import { FixSource, live, sendToAi, workApi } from "./job";
import { tr } from "./i18n";

export default function SendBackDialog({ session, source, close, sent }: { session: AiSessionView; source: FixSource; close: () => void; sent: () => void }) {
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const closed = live(session) === "off";

  useEffect(() => {
    let on = true;
    workApi.fixText(session.id, source).then((t) => on && setText(t), (e) => on && setError(String(e)));
    return () => void (on = false);
  }, [session.id, source]);

  async function send() {
    setBusy(true);
    setError("");
    try {
      await sendToAi(session, text!);
      sent();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  return (
    <Dialog title={tr.job.backTitle} busy={busy} close={close}>
      <Failed text={error} />
      {text === null && !error && <p className="muted small row"><span className="spinner" />{tr.common.loading}</p>}
      {text !== null && (
        <>
          <p className="muted small" style={{ margin: 0 }}>{closed ? tr.job.backClosed : tr.job.backLive}</p>
          <label>
            {tr.job.backText}
            <textarea className="mono small" rows={16} value={text} disabled={busy} onChange={(e) => setText(e.target.value)} />
          </label>
        </>
      )}
      <div className="row end">
        <button type="button" className="ghost" disabled={busy} onClick={close}>{tr.common.cancel}</button>
        <button type="button" className="primary" disabled={busy || !text?.trim() || !session.worktree_exists} onClick={() => void send()}>
          {busy ? <span className="spinner" /> : <IconTerminal size={14} />}
          {closed ? tr.job.backResume : tr.job.backSend}
        </button>
      </div>
    </Dialog>
  );
}
