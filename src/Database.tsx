// Banco de dados do projeto: console, backup e restauração.
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { Service } from "./api";
import { IconAlert, IconDatabase, IconDownload, IconFolder, IconPlay, IconRotateCcw, IconTerminal, IconTrash, IconX } from "./Icons";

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

// O que está rodando, o resultado e o banco escolhido sobrevivem a trocar de aba.
type State = { busy: string; message: { text: string; error: boolean } | null; database: string; service: string };
const EMPTY: State = { busy: "", message: null, database: "", service: "" };
const states = new Map<number, State>();
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
function update(id: number, patch: Partial<State>) {
  states.set(id, { ...(states.get(id) ?? EMPTY), ...patch });
  listeners.forEach((l) => l());
}
type Props = {
  projectId: number;
  databases: DbService[];
  services: Service[];
  start: (service: string) => void;
  console: (service: string, command: string) => void;
};

/** `from`: o backup é de outro banco que não o que vai ser apagado. */
type Restore = { source: string; label: string; from?: string };

export default function DatabaseTab(props: Props) {
  const id = props.projectId;
  const { busy, message, database, service: chosen } = useSyncExternalStore(subscribe, () => states.get(id) ?? EMPTY);
  const setMessage = useCallback((message: State["message"]) => update(id, { message }), [id]);
  const setDatabase = (database: string) => update(id, { database });
  const service = props.databases.find((d) => d.service === chosen) ?? props.databases[0];
  const running = props.services.find((s) => s.name === service?.service)?.state === "running";
  const [info, setInfo] = useState<Databases | null>(null);
  const [backups, setBackups] = useState<Backup[]>([]);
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
        const previous = states.get(id)?.database ?? "";
        const fallback = found.names.includes(found.default) ? found.default : (found.names[0] ?? "");
        update(id, { database: found.names.includes(previous) ? previous : fallback });
      },
      (e) => {
        if (!current) return;
        // O banco ainda subindo não pode apagar o resultado de uma operação.
        if (!states.get(id)?.message) setMessage({ text: String(e), error: true });
        timer = window.setTimeout(() => setAttempt((a) => a + 1), 4000);
      },
    );
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [props.projectId, name, running, attempt]);

  async function work(label: string, job: () => Promise<string>) {
    update(id, { busy: label, message: null });
    try {
      update(id, { busy: "", message: { text: await job(), error: false } });
    } catch (e) {
      update(id, { busy: "", message: { text: String(e), error: true } });
    }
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
      <div className="toolbar-card">
        {props.databases.length > 1 ? (
          <select aria-label="Serviço de banco" value={name} onChange={(e) => update(id, { service: e.target.value, database: "", message: null })}>
            {props.databases.map((d) => (
              <option key={d.service} value={d.service}>
                {d.service} ({d.engine})
              </option>
            ))}
          </select>
        ) : (
          <span className="row">
            <IconDatabase size={15} className="ok" />
            <b className="mono">{name}</b>
            <span className="tag">{service?.engine}</span>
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
          <IconTerminal size={14} />
          Abrir console
        </button>
        <button disabled={!ready} onClick={pickFile}>
          <IconRotateCcw size={14} />
          Restaurar de arquivo...
        </button>
        <button className="primary" disabled={!ready} onClick={backup}>
          <IconDownload size={14} />
          Fazer backup agora
        </button>
      </div>

      {!running && (
        <div className="banner warning">
          <IconAlert size={17} />
          <span className="grow">
            O serviço <b>{name}</b> está parado. Suba-o para fazer backup, restaurar ou abrir o console.
          </span>
          <button className="start" onClick={() => props.start(name!)}>
            <IconPlay size={14} />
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
          <button className="ghost" onClick={() => setMessage(null)}>
            <IconX size={14} />
            Fechar
          </button>
        </div>
      )}

      <div className="section-head">
        <div className="section-title">
          <IconDatabase size={16} />
          <h2>Backups</h2>
          <span className="section-count">{backups.length}</span>
        </div>
      </div>
      {!backups.length && (
        <div className="empty muted">Nenhum backup ainda. Faça um antes de rodar uma migration arriscada.</div>
      )}
      {backups.length > 0 && (
        <div className="list">
          {backups.map((b) => (
            <div key={b.file} className="service">
              <div className="grow">
                <div className="row">
                  <strong>{when(b.created)}</strong>
                  <span className="chip mono">{b.database}</span>
                  {b.automatic && (
                    <span className="tag" title="Feito antes de uma restauração">
                      Automático
                    </span>
                  )}
                </div>
                <div className="muted small">
                  {b.service} · <span className="mono">{size(b.size)}</span>
                </div>
              </div>
              <button onClick={() => invoke<string>("db_backup_path", { id: props.projectId, file: b.file }).then(revealItemInDir)}>
                <IconFolder size={14} />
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
                <button className="ghost" aria-label="Excluir backup" onClick={() => setDeleting(b.file)}>
                  <IconTrash size={14} />
                </button>
              )}
              <button
                className="start"
                disabled={!ready}
                onClick={() =>
                  setRestoring({
                    source: b.file,
                    label: `do backup de ${when(b.created)}`,
                    from: b.database !== database || b.service !== name ? `${b.database} (serviço ${b.service})` : "",
                  })
                }
              >
                <IconRotateCcw size={14} />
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
            {restoring.from && (
              <div className="banner warning">
                Atenção: este backup é de <b>{restoring.from}</b>, e não do banco que será apagado.
              </div>
            )}
            <div className="muted small">Antes disso, o SheepDesk salva o estado atual como um backup automático.</div>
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
