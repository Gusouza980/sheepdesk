// "Explicar com IA": mostra o que será enviado, envia e exibe a resposta.
import { Channel, invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { ai } from "./ai";
import { IconCopy, IconSparkles } from "./Icons";
import Markdown from "./Markdown";
import { isBackendMessage, tr } from "./i18n";

export type ExplainRequest = {
  projectId: number;
  title: string;
  /** Junta o erro e os logs; o resultado ainda passa pela ocultação e pelo usuário. */
  collect: () => Promise<string>;
};

const SECRET = "[\\w.-]*(?:pass(?:word|wd)?|pwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|app_key|credential)[\\w.-]*";

/** Esconde o que parece senha ou chave. Não pega tudo: por isso o texto é mostrado antes. */
export function redact(text: string) {
  return (
    text
      // Primeiro as chaves privadas inteiras (mesmo cortadas), antes de qualquer outra regra.
      .replace(/-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(-----END [A-Z ]*PRIVATE KEY-----|$)/g, "***")
      // Cores de terminal só atrapalham a leitura.
      .replace(/\x1b\[[0-9;?]*[A-Za-z]/g, "")
      // usuario:senha@ dentro de endereços
      .replace(/([a-z][a-z0-9+.-]*:\/\/[^\s/:@'"]*):[^\s@'"]+@/gi, "$1:***@")
      .replace(/\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=-]{8,}/gi, "$1 ***")
      .replace(/\b(IDENTIFIED\s+(?:WITH\s+\w+\s+)?(?:BY|AS)\s+)('[^']*'|"[^"]*")/gi, "$1***")
      // NOME=valor, "nome": "valor" e nome: valor
      .replace(new RegExp(`(${SECRET}["']?\\s*(?:=>|=|:)\\s*)("[^"]*"|'[^']*'|[^\\s,;&}]+)`, "gi"), "$1***")
      .replace(/\b(sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_\w{20,}|glpat-[A-Za-z0-9_-]{20,}|AKIA[A-Z0-9]{16}|(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{10,}|whsec_[A-Za-z0-9]{10,}|eyJ[\w-]{10,}\.[\w-]{10,}\.[\w-]{10,})/g, "***")
  );
}

type Props = { request: ExplainRequest; openSettings: () => void; close: () => void };

export default function Explain({ request, openSettings, close }: Props) {
  const [text, setText] = useState<string | null>(null);
  const [using, setUsing] = useState("");
  const [answer, setAnswer] = useState("");
  const [error, setError] = useState("");
  const [chars, setChars] = useState<number | null>(null);
  const running = chars !== null;
  const alive = useRef(true);
  const box = useRef<HTMLDivElement>(null);
  // Esc e Tab valem para esta janela, e não para a que estiver por baixo.
  useEffect(() => box.current?.focus(), []);

  useEffect(() => {
    alive.current = true;
    request.collect().then(
      (found) => alive.current && setText(redact(found)),
      (e) => alive.current && (setText(""), setError(String(e))),
    );
    ai.settings().then(({ settings, providers }) => {
      const name = providers.find((p) => p.id === settings.explain.provider)?.name ?? settings.explain.provider;
      if (alive.current) setUsing(settings.explain.model ? `${name} (${settings.explain.model})` : name);
    });
    return () => {
      alive.current = false;
    };
  }, [request]);

  async function send() {
    setError("");
    setChars(0);
    const onProgress = new Channel<number>();
    onProgress.onmessage = (n) => alive.current && setChars((c) => (c === null ? null : n));
    try {
      const result = await invoke<string>("ai_explain", { id: request.projectId, text, onProgress });
      if (alive.current) setAnswer(result);
    } catch (e) {
      if (alive.current && !isBackendMessage(e, "aiCanceled")) setError(String(e));
    }
    if (alive.current) setChars(null);
  }

  const cancel = () => invoke("ai_explain_cancel");
  const leave = () => {
    if (running) cancel();
    close();
  };

  return (
    <div className="overlay">
      <div className="modal wide" role="dialog" aria-modal="true" tabIndex={-1} ref={box} aria-label={tr.common.explainWithAi} onKeyDown={(e) => e.key === "Escape" && !running && leave()}>
        <div className="row">
          <IconSparkles size={18} className="ok" />
          <h2 className="grow">{request.title}</h2>
        </div>
        {answer ? (
          <div className="answer">
            <Markdown text={answer} />
          </div>
        ) : (
          <>
            <div className="muted small">
              {tr.logs.thisWillBeSentToRecognized(using || tr.logs.theConfiguredAi)}
            </div>
            <textarea
              className="mono explain-text"
              aria-label={tr.logs.textToSend}
              spellCheck={false}
              value={text ?? tr.logs.collecting}
              disabled={text === null || running}
              onChange={(e) => setText(e.target.value)}
            />
          </>
        )}
        {running && (
          <div className="banner info" role="status">
            <div className="grow">
              {tr.logs.analyzing}{chars ? tr.logs.charactersReceived(chars) : ""}...
              <progress />
            </div>
            <button onClick={cancel}>{tr.common.cancel}</button>
          </div>
        )}
        {error && (
          <div className="banner danger" role="alert">
            <pre className="grow">{error}</pre>
            <button
              onClick={() => {
                leave();
                openSettings();
              }}
            >
              {tr.logs.adjustTheAi}
            </button>
          </div>
        )}
        <div className="row end">
          {answer && (
            <button onClick={() => navigator.clipboard.writeText(answer)}>
              <IconCopy size={14} />
              {tr.common.copyResponse}
            </button>
          )}
          {answer && <button onClick={() => setAnswer("")}>{tr.logs.backToTheText}</button>}
          <button onClick={leave}>{tr.common.close}</button>
          {!answer && (
            <button className="primary" disabled={running || !text?.trim()} onClick={send}>
              <IconSparkles size={14} />
              {tr.common.send}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
