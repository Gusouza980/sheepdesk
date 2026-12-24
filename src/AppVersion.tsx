import { useCallback, useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, Update } from "@tauri-apps/plugin-updater";
import { api } from "./api";
import { IconDownload, IconGlobe, IconRefresh } from "./Icons";
import { LANGUAGE_NAME } from "./LanguageSettings";
import { language, tr } from "./i18n";

const EVERY = 4 * 60 * 60 * 1000;

/** Versão no rodapé da barra lateral e aviso de versão nova. */
export default function AppVersion({ openLanguage, rail, expand }: { openLanguage: () => void; rail: boolean; expand: () => void }) {
  const [version, setVersion] = useState("");
  const [update, setUpdate] = useState<Update | null>(null);
  const [status, setStatus] = useState("");
  const [progress, setProgress] = useState<string | null>(null);
  const installing = useRef(false);

  const look = useCallback(async (asked: boolean) => {
    if (installing.current) return;
    if (asked) setStatus(tr.system.checking);
    try {
      const found = await check();
      setUpdate(found);
      if (asked) setStatus(found ? "" : tr.system.youAreOnLatestVersion);
    } catch (e) {
      // Sem internet ou sem versão publicada: só incomoda quem pediu.
      if (asked) setStatus(tr.system.couldNotCheck(e));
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
    setProgress(tr.system.downloading);
    try {
      let total = 0;
      let done = 0;
      await update.download((event) => {
        if (event.event === "Started") total = event.data.contentLength ?? 0;
        if (event.event === "Progress") {
          done += event.data.chunkLength;
          if (total) setProgress(tr.system.downloading2(Math.round((done / total) * 100)));
        }
      });
      setProgress(tr.system.installing);
      // No Windows o app é encerrado pelo instalador, então tudo é finalizado antes.
      await api.stopTimer();
      await invoke("term_close_all");
      await update.install();
      await relaunch();
    } catch (e) {
      installing.current = false;
      setProgress(null);
      setStatus(tr.system.theUpdateFailed(e));
    }
  }

  // No menu reduzido só cabe o que importa: a versão nova.
  if (rail) {
    if (!update) return null;
    const label = progress ?? tr.system.version(update.version);
    return (
      <button className="nav update-ready" title={label} aria-label={label} onClick={expand}>
        <IconDownload size={16} />
      </button>
    );
  }

  return (
    <div className="version">
      {update && (
        <div className="new-version">
          <div className="row">
            <IconDownload size={14} className="ok" />
            <strong>{tr.system.version(update.version)}</strong>
          </div>
          <span className="muted small">{tr.system.appRestartsAndOpenTerminalsAre}</span>
          <button className="primary" disabled={!!progress} onClick={install}>
            {progress ?? tr.system.updateAndRestart}
          </button>
        </div>
      )}
      {status && <div className="muted small wrap">{status}</div>}
      <div className="version-row">
        <button className="link small row" title={tr.system.checkForUpdates} onClick={() => look(true)}>
          <IconRefresh size={12} />
          <span className="mono">{version ? `v${version}` : "SheepDesk"}</span>
          <span className="muted">{tr.system.check}</span>
        </button>
        <button className="link small row" title={tr.system.changeLanguage} onClick={openLanguage}>
          <IconGlobe size={12} />
          <span className="muted">{LANGUAGE_NAME[language()]}</span>
        </button>
      </div>
    </div>
  );
}
