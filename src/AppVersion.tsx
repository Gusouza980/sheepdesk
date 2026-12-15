import { useCallback, useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, Update } from "@tauri-apps/plugin-updater";
import { api } from "./api";
import { IconDownload, IconRefresh } from "./Icons";

const EVERY = 4 * 60 * 60 * 1000;

/** Versão no rodapé da barra lateral e aviso de versão nova. */
export default function AppVersion() {
  const [version, setVersion] = useState("");
  const [update, setUpdate] = useState<Update | null>(null);
  const [status, setStatus] = useState("");
  const [progress, setProgress] = useState<string | null>(null);
  const installing = useRef(false);

  const look = useCallback(async (asked: boolean) => {
    if (installing.current) return;
    if (asked) setStatus("Procurando...");
    try {
      const found = await check();
      setUpdate(found);
      if (asked) setStatus(found ? "" : "Você está na versão mais recente.");
    } catch (e) {
      // Sem internet ou sem versão publicada: só incomoda quem pediu.
      if (asked) setStatus(`Não foi possível procurar: ${e}`);
    }
  }, []);

  useEffect(() => {
    getVersion().then(setVersion);
    look(false);
    const timer = setInterval(() => look(false), EVERY);
    return () => clearInterval(timer);
  }, [look]);

  async function install() {
    if (!update || installing.current) return;
    installing.current = true;
    setStatus("");
    setProgress("Baixando...");
    try {
      let total = 0;
      let done = 0;
      await update.download((event) => {
        if (event.event === "Started") total = event.data.contentLength ?? 0;
        if (event.event === "Progress") {
          done += event.data.chunkLength;
          if (total) setProgress(`Baixando ${Math.round((done / total) * 100)}%`);
        }
      });
      setProgress("Instalando...");
      // No Windows o app é encerrado pelo instalador, então tudo é finalizado antes.
      await api.stopTimer();
      await invoke("term_close_all");
      await update.install();
      await relaunch();
    } catch (e) {
      installing.current = false;
      setProgress(null);
      setStatus(`A atualização falhou: ${e}`);
    }
  }

  return (
    <div className="version">
      {update && (
        <div className="new-version">
          <div className="row">
            <IconDownload size={14} className="ok" />
            <strong>Versão {update.version}</strong>
          </div>
          <span className="muted small">O app reinicia e os terminais abertos são encerrados.</span>
          <button className="primary" disabled={!!progress} onClick={install}>
            {progress ?? "Atualizar e reiniciar"}
          </button>
        </div>
      )}
      {status && <div className="muted small wrap">{status}</div>}
      <button className="link small row" title="Procurar atualização" onClick={() => look(true)}>
        <IconRefresh size={12} />
        <span className="mono">{version ? `v${version}` : "SheepDesk"}</span>
        <span className="muted">· verificar</span>
      </button>
    </div>
  );
}
