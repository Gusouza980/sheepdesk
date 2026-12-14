// Banco de dados do projeto: console, backup e restauração.
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useState } from "react";
import { Service } from "./api";

export type DbService = { service: string; engine: string };
type Databases = { names: string[]; default: string; console: string };
type Backup = { file: string; service: string; database: string; created: number; size: number; automatic: boolean };

/** Serviços de banco do compose; relido quando `signal` muda. */
export function useDbServices(projectId: number, signal: unknown) {
  const [services, setServices] = useState<DbService[]>([]);
  useEffect(() => {
    invoke<DbService[]>("db_services", { id: projectId }).then(setServices, () => setServices([]));
  }, [projectId, signal]);
  return services;
}

const size = (bytes: number) =>
  bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
const when = (seconds: number) => new Date(seconds * 1000).toLocaleString("pt-BR", { dateStyle: "short", timeStyle: "short" });

// O que está rodando sobrevive a trocar de aba.
const working = new Map<number, string>();

type Props = {
  projectId: number;
  databases: DbService[];
  services: Service[];
  start: (service: string) => void;
  console: (service: string, command: string) => void;
};

type Restore = { source: string; label: string };

export default function DatabaseTab(props: Props) {
  const [chosen, setChosen] = useState(props.databases[0]?.service ?? "");
  const service = props.databases.find((d) => d.service === chosen) ?? props.databases[0];
  const running = props.services.find((s) => s.name === service?.service)?.state === "running";
  const [info, setInfo] = useState<Databases | null>(null);
  const [database, setDatabase] = useState("");
  const [backups, setBackups] = useState<Backup[]>([]);
  const [busy, setBusy] = useState(working.get(props.projectId) ?? "");
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);
  const [restoring, setRestoring] = useState<Restore | null>(null);
  const [deleting, setDeleting] = useState("");

  const reload = useCallback(
    () => invoke<Backup[]>("db_backups", { id: props.projectId }).then(setBackups, () => setBackups([])),
    [props.projectId],
  );
  useEffect(() => {
    reload();
  }, [reload, busy]);

  const [attempt, setAttempt] = useState(0);
  const name = service?.service;
  useEffect(() => {
    let current = true;
    let timer = 0;
    setInfo(null);
    if (!name || !running) return;
    // Logo depois de subir, o banco ainda está inicializando: tenta de novo.
    invoke<Databases>("db_databases", { id: props.projectId, service: name }).then(
      (found) => {
        if (!current) return;
        setInfo(found);
        setMessage((m) => (m?.error ? null : m));
        setDatabase(found.names.includes(found.default) ? found.default : (found.names[0] ?? ""));
      },
      (e) => {
        if (!current) return;
        setMessage({ text: String(e), error: true });
        timer = window.setTimeout(() => setAttempt((a) => a + 1), 4000);
      },
    );
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [props.projectId, name, running, attempt]);

  // Acompanha uma operação iniciada antes de sair da aba.
  useEffect(() => {
    if (!busy) return;
    const timer = setInterval(() => !working.has(props.projectId) && setBusy(""), 500);
    return () => clearInterval(timer);
  }, [busy, props.projectId]);

  async function work(label: string, job: () => Promise<string>) {
    working.set(props.projectId, label);
    setBusy(label);
    setMessage(null);
    try {
      setMessage({ text: await job(), error: false });
    } catch (e) {
      setMessage({ text: String(e), error: true });
    }
    working.delete(props.projectId);
    setBusy("");
  }

  const backup = () =>
    work(`Salvando ${database}...`, async () => {
      const done = await invoke<Backup>("db_backup", { id: props.projectId, service: name, database });
      return `Backup de ${database} salvo (${size(done.size)}).`;
    });

  const restore = (source: string) =>
    work(`Restaurando ${database}...`, async () => {
      await invoke("db_restore", { id: props.projectId, service: name, database, source });
      return `${database} restaurado. O estado anterior ficou salvo na lista como backup automático.`;
    });

  async function pickFile() {
    const file = await open({ filters: [{ name: "SQL", extensions: ["sql"] }] });
    if (file) setRestoring({ source: file, label: `do arquivo ${file}` });
  }

  async function remove(file: string) {
    await invoke("db_delete_backup", { id: props.projectId, file }).catch((e) => setMessage({ text: String(e), error: true }));
    setDeleting("");
    reload();
  }

  const ready = running && !!info && !!database && !busy;

  return (
    <>
      <div className="row">
        {props.databases.length > 1 ? (
          <select aria-label="Serviço de banco" value={name} onChange={(e) => setChosen(e.target.value)}>
            {props.databases.map((d) => (
              <option key={d.service} value={d.service}>
                {d.service} ({d.engine})
              </option>
            ))}
          </select>
        ) : (
          <span>
            <b className="mono">{name}</b> <span className="muted">{service?.engine}</span>
          </span>
        )}
        {info && (
          <label className="check">
            Banco
            <select value={database} onChange={(e) => setDatabase(e.target.value)}>
              {info.names.map((n) => (
                <option key={n}>{n}</option>
              ))}
            </select>
          </label>
        )}
        <span className="grow" />
        <button disabled={!running || !info} onClick={() => props.console(name!, info!.console)}>
          Abrir console
        </button>
        <button disabled={!ready} onClick={pickFile}>
          Restaurar de um arquivo...
        </button>
        <button className="primary" disabled={!ready} onClick={backup}>
          Fazer backup agora
        </button>
      </div>

      {!running && (
        <div className="banner warning">
          <span className="grow">
            O serviço <b>{name}</b> está parado. Suba-o para fazer backup, restaurar ou abrir o console.
          </span>
          <button className="start" onClick={() => props.start(name!)}>
            Iniciar {name}
          </button>
        </div>
      )}
      {running && !info && !message && <div className="muted">Consultando o banco...</div>}
      {busy && (
        <div className="banner info" role="status">
          <div className="grow">
            {busy}
            <progress />
          </div>
        </div>
      )}
      {message && (
        <div className={"banner " + (message.error ? "danger" : "success")} role={message.error ? "alert" : "status"}>
          <pre className="grow">{message.text}</pre>
          <button onClick={() => setMessage(null)}>Fechar</button>
        </div>
      )}

      <h2>Backups</h2>
      {!backups.length && <div className="muted">Nenhum backup ainda. Faça um antes de rodar uma migration arriscada.</div>}
      {backups.length > 0 && (
        <div className="list">
          {backups.map((b) => (
            <div key={b.file} className="service">
              <div className="grow">
                <strong>{when(b.created)}</strong> <span className="mono">{b.database}</span>{" "}
                {b.automatic && <span className="tag" title="Feito antes de uma restauração">Automático</span>}
                <div className="muted small">
                  {b.service} · {size(b.size)}
                </div>
              </div>
              <button onClick={() => invoke<string>("db_backup_path", { id: props.projectId, file: b.file }).then(revealItemInDir)}>
                Mostrar na pasta
              </button>
              {deleting === b.file ? (
                <>
                  <button className="stop" onClick={() => remove(b.file)}>
                    Confirmar exclusão
                  </button>
                  <button onClick={() => setDeleting("")}>Cancelar</button>
                </>
              ) : (
                <button onClick={() => setDeleting(b.file)}>Excluir</button>
              )}
              <button disabled={!ready} onClick={() => setRestoring({ source: b.file, label: `do backup de ${when(b.created)}` })}>
                Restaurar
              </button>
            </div>
          ))}
        </div>
      )}

      {restoring && (
        <div className="overlay">
          <div className="modal" role="alertdialog" aria-label="Restaurar banco" onKeyDown={(e) => e.key === "Escape" && setRestoring(null)}>
            <h2>Restaurar o banco {database}?</h2>
            <div className="wrap">
              Tudo o que há hoje em <b className="mono">{database}</b> (serviço {name}) será apagado e substituído pelo conteúdo{" "}
              <b>{restoring.label}</b>.
            </div>
            <div className="muted">Antes disso, o SheepDesk salva o estado atual como um backup automático.</div>
            <div className="row end">
              <button autoFocus onClick={() => setRestoring(null)}>
                Cancelar
              </button>
              <button
                className="stop"
                onClick={() => {
                  setRestoring(null);
                  restore(restoring.source);
                }}
              >
                Apagar e restaurar
              </button>
            </div>
          </div>
        </div>
      )}
    </>
  );
}
