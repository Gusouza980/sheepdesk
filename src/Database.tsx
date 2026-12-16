// Banco de dados do projeto: backups com tags, explorador SQL e migrations.
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { Service } from "./api";
import DbExplorer from "./DbExplorer";
import {
  IconAlert,
  IconCheck,
  IconDatabase,
  IconDownload,
  IconEdit,
  IconFolder,
  IconLayers,
  IconPlay,
  IconRefresh,
  IconRotateCcw,
  IconSearch,
  IconTag,
  IconTerminal,
  IconTrash,
  IconX,
} from "./Icons";

export type DbService = { service: string; engine: string };
type Databases = { names: string[]; default: string; console: string };
type Backup = {
  file: string;
  service: string;
  database: string;
  created: number;
  size: number;
  automatic: boolean;
  label: string | null;
};

type MigrationItem = { name: string; applied: boolean };
type MigrationFramework = {
  framework: string;
  status_supported: boolean;
  pending_count: number;
  applied_count: number;
  items: MigrationItem[];
  migrate_cmd: string;
  rollback_cmd: string | null;
  seed_cmd: string | null;
  service: string | null;
  error: string | null;
};

type SubTab = "backups" | "explorer" | "migrations";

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

// O que está rodando, o resultado, a sub-aba e o banco escolhido sobrevivem a trocar de aba.
type State = {
  busy: string;
  message: { text: string; error: boolean } | null;
  database: string;
  service: string;
  subtab: SubTab;
};
const EMPTY: State = { busy: "", message: null, database: "", service: "", subtab: "backups" };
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
  runCommand: (title: string, shell: "default" | "container", service: string | null, command: string) => void;
};

/** `from`: o backup é de outro banco que não o que vai ser apagado. */
type Restore = { source: string; label: string; from?: string };

export default function DatabaseTab(props: Props) {
  const id = props.projectId;
  const { busy, message, database, service: chosen, subtab } = useSyncExternalStore(subscribe, () => states.get(id) ?? EMPTY);
  const setMessage = useCallback((message: State["message"]) => update(id, { message }), [id]);
  const setDatabase = (database: string) => update(id, { database });
  const setSubtab = (subtab: SubTab) => update(id, { subtab });
  const service = props.databases.find((d) => d.service === chosen) ?? props.databases[0];
  const running = props.services.find((s) => s.name === service?.service)?.state === "running";

  const [info, setInfo] = useState<Databases | null>(null);
  const [backups, setBackups] = useState<Backup[]>([]);
  const [restoring, setRestoring] = useState<Restore | null>(null);
  const [deleting, setDeleting] = useState("");

  // Backups: tag ao criar, filtro e edição inline de rótulo
  const [snapshotLabel, setSnapshotLabel] = useState("");
  const [backupFilter, setBackupFilter] = useState("");
  const [editingBackup, setEditingBackup] = useState("");
  const [editingLabel, setEditingLabel] = useState("");
  const [savingLabel, setSavingLabel] = useState(false);

  // Migrations
  const [migrations, setMigrations] = useState<MigrationFramework[]>([]);
  const [migrationsLoading, setMigrationsLoading] = useState(false);
  const [migrationsLoaded, setMigrationsLoaded] = useState(false);
  const [migrationsError, setMigrationsError] = useState<string | null>(null);
  const [expandedMigrations, setExpandedMigrations] = useState<Record<string, boolean>>({});
  const [confirmRollback, setConfirmRollback] = useState<MigrationFramework | null>(null);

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
  }, [props.projectId, name, running, attempt, id, setMessage]);

  const loadMigrations = useCallback(() => {
    setMigrationsLoading(true);
    setMigrationsError(null);
    invoke<MigrationFramework[]>("db_migrations_status", { id: props.projectId })
      .then((list) => {
        setMigrations(list);
        setMigrationsLoaded(true);
      })
      .catch((e) => {
        setMigrationsError(String(e));
        setMigrationsLoaded(true);
      })
      .finally(() => setMigrationsLoading(false));
  }, [props.projectId]);

  useEffect(() => {
    setMigrations([]);
    setMigrationsLoaded(false);
    setMigrationsError(null);
    setExpandedMigrations({});
    setConfirmRollback(null);
  }, [props.projectId]);

  useEffect(() => {
    if (subtab === "migrations" && !migrationsLoaded && !migrationsLoading) {
      loadMigrations();
    }
  }, [subtab, migrationsLoaded, migrationsLoading, loadMigrations]);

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
      const label = snapshotLabel.trim() || null;
      const done = await invoke<Backup>("db_backup", {
        id: props.projectId,
        service: name,
        database,
        label,
      });
      setSnapshotLabel("");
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

  async function saveBackupLabel(file: string) {
    setSavingLabel(true);
    try {
      await invoke("db_label_backup", {
        id: props.projectId,
        file,
        label: editingLabel.trim(),
      });
      setEditingBackup("");
      setEditingLabel("");
      await reload();
    } catch (e) {
      setMessage({ text: String(e), error: true });
    } finally {
      setSavingLabel(false);
    }
  }

  const filteredBackups = useMemo(() => {
    const q = backupFilter.trim().toLowerCase();
    if (!q) return backups;
    return backups.filter(
      (b) =>
        b.file.toLowerCase().includes(q) ||
        b.database.toLowerCase().includes(q) ||
        b.service.toLowerCase().includes(q) ||
        (b.label ?? "").toLowerCase().includes(q),
    );
  }, [backups, backupFilter]);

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
      </div>

      {/* Sub-abas do Banco de Dados */}
      <div className="row subtabs" role="tablist" aria-label="Seções do banco de dados">
        <button
          type="button"
          role="tab"
          aria-selected={subtab === "backups"}
          className={"pick" + (subtab === "backups" ? " active" : "")}
          onClick={() => setSubtab("backups")}
        >
          <IconDownload size={13} />
          Backups &amp; Snapshots
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={subtab === "explorer"}
          className={"pick" + (subtab === "explorer" ? " active" : "")}
          onClick={() => setSubtab("explorer")}
        >
          <IconDatabase size={13} />
          Explorador &amp; SQL
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={subtab === "migrations"}
          className={"pick" + (subtab === "migrations" ? " active" : "")}
          onClick={() => setSubtab("migrations")}
        >
          <IconLayers size={13} />
          Migrations
        </button>
      </div>

      {!running && subtab === "backups" && (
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
      {running && !info && !message && subtab !== "migrations" && <div className="muted">Consultando o banco...</div>}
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

      {subtab === "backups" && (
        <>
          <div className="toolbar-card">
            <IconTag size={14} className="muted" />
            <input
              className="grow"
              value={snapshotLabel}
              onChange={(e) => setSnapshotLabel(e.target.value)}
              placeholder="Nome ou tag do snapshot (ex.: antes da migration X)"
              aria-label="Nome ou tag do snapshot"
              disabled={!ready}
            />
            <button disabled={!ready} onClick={pickFile}>
              <IconRotateCcw size={14} />
              Restaurar de arquivo...
            </button>
            <button className="primary" disabled={!ready} onClick={backup}>
              <IconDownload size={14} />
              Fazer backup agora
            </button>
          </div>

          <div className="section-head">
            <div className="section-title">
              <IconDatabase size={16} />
              <h2>Backups</h2>
              <span className="section-count">{backups.length}</span>
            </div>
            {backups.length > 0 && (
              <div className="side-search">
                <IconSearch size={13} />
                <input
                  value={backupFilter}
                  onChange={(e) => setBackupFilter(e.target.value)}
                  placeholder="Filtrar por nome, tag ou banco..."
                  aria-label="Filtrar backups"
                />
              </div>
            )}
          </div>

          {!backups.length && (
            <div className="empty muted">Nenhum backup ainda. Faça um antes de rodar uma migration arriscada.</div>
          )}

          {backups.length > 0 && filteredBackups.length === 0 && (
            <div className="empty muted">Nenhum backup corresponde ao filtro &quot;{backupFilter}&quot;.</div>
          )}

          {filteredBackups.length > 0 && (
            <div className="list">
              {filteredBackups.map((b) => (
                <div key={b.file} className="service">
                  <div className="grow">
                    <div className="row">
                      <strong>{when(b.created)}</strong>
                      <span className="chip mono">{b.database}</span>
                      {b.label && (
                        <span className="pill ok-pill">
                          <IconTag size={11} />
                          {b.label}
                        </span>
                      )}
                      {b.automatic && (
                        <span className="tag" title="Feito antes de uma restauração">
                          Automático
                        </span>
                      )}
                    </div>
                    <div className="muted small">
                      {b.service} · <span className="mono">{size(b.size)}</span> · <span className="mono">{b.file}</span>
                    </div>

                    {editingBackup === b.file && (
                      <div className="row" style={{ marginTop: 8 }}>
                        <input
                          className="grow"
                          autoFocus
                          value={editingLabel}
                          onChange={(e) => setEditingLabel(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") {
                              e.preventDefault();
                              void saveBackupLabel(b.file);
                            } else if (e.key === "Escape") {
                              setEditingBackup("");
                              setEditingLabel("");
                            }
                          }}
                          placeholder="Digite uma tag para este backup..."
                          aria-label="Editar tag do backup"
                        />
                        <button
                          type="button"
                          className="start"
                          disabled={savingLabel}
                          onClick={() => void saveBackupLabel(b.file)}
                        >
                          <IconCheck size={14} />
                          Salvar
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            setEditingBackup("");
                            setEditingLabel("");
                          }}
                        >
                          Cancelar
                        </button>
                      </div>
                    )}
                  </div>

                  <button
                    type="button"
                    className="ghost icon-btn"
                    title={b.label ? "Editar tag" : "Adicionar tag"}
                    aria-label={b.label ? "Editar tag do backup" : "Adicionar tag ao backup"}
                    onClick={() => {
                      if (editingBackup === b.file) {
                        setEditingBackup("");
                        setEditingLabel("");
                      } else {
                        setEditingBackup(b.file);
                        setEditingLabel(b.label ?? "");
                      }
                    }}
                  >
                    <IconEdit size={14} />
                  </button>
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
        </>
      )}

      {subtab === "explorer" && (
        <DbExplorer
          projectId={props.projectId}
          service={name ?? ""}
          engine={service?.engine ?? ""}
          database={database}
          ready={ready}
        />
      )}

      {subtab === "migrations" && (
        <div className="section-block">
          <div className="section-head">
            <div className="section-title">
              <IconLayers size={16} />
              <h2>Migrations &amp; Seeders</h2>
              {migrations.length > 0 && <span className="section-count">{migrations.length}</span>}
            </div>
            <button type="button" onClick={loadMigrations} disabled={migrationsLoading}>
              <IconRefresh size={14} />
              {migrationsLoading ? "Verificando..." : "Detectar / Atualizar status"}
            </button>
          </div>

          {migrationsError && (
            <div className="banner danger" role="alert">
              <IconAlert size={16} />
              <pre className="grow">{migrationsError}</pre>
            </div>
          )}

          {migrationsLoading && <div className="muted">Detectando frameworks de migrations...</div>}

          {!migrationsLoading && migrationsLoaded && migrations.length === 0 && !migrationsError && (
            <div className="empty muted">
              <IconLayers size={26} />
              <p>Nenhum framework de migrations detectado neste projeto.</p>
              <p className="small">
                São detectados automaticamente: Laravel / Artisan, Prisma, Django, Knex, Drizzle e TypeORM.
              </p>
            </div>
          )}

          {migrations.length > 0 && (
            <div className="cards db-migration-cards">
              {migrations.map((fw, idx) => {
                const key = `${fw.framework}-${idx}`;
                const expanded = expandedMigrations[key] ?? fw.pending_count > 0;
                const shell: "default" | "container" = fw.service ? "container" : "default";
                return (
                  <div key={key} className="card">
                    <div className="row">
                      <strong className="card-title grow">{fw.framework}</strong>
                      <span className="chip mono">{fw.service ? `container: ${fw.service}` : "local"}</span>
                    </div>

                    <div className="row">
                      {fw.status_supported ? (
                        <>
                          <span className={fw.pending_count > 0 ? "pill stale" : "pill"}>
                            Pendentes: {fw.pending_count}
                          </span>
                          <span className="pill ok-pill">Aplicadas: {fw.applied_count}</span>
                        </>
                      ) : (
                        <span className="tag">Status não suportado automaticamente</span>
                      )}
                    </div>

                    {fw.error && (
                      <div className="banner danger small">
                        <IconAlert size={14} />
                        <pre className="grow">{fw.error}</pre>
                      </div>
                    )}

                    {fw.items.length > 0 && (
                      <div>
                        <button
                          type="button"
                          className="pick"
                          onClick={() =>
                            setExpandedMigrations((prev) => ({ ...prev, [key]: !expanded }))
                          }
                        >
                          {expanded ? `Ocultar lista (${fw.items.length})` : `Ver migrations (${fw.items.length})`}
                        </button>
                        {expanded && (
                          <div className="db-migration-items">
                            {fw.items.map((item, itemIdx) => (
                              <div key={`${item.name}-${itemIdx}`} className="db-migration-item">
                                <span className={item.applied ? "ok" : "warn"}>{item.applied ? "✓" : "○"}</span>
                                <span className="mono small grow wrap">{item.name}</span>
                                <span className="tag">{item.applied ? "Aplicada" : "Pendente"}</span>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    )}

                    <div className="card-foot">
                      <button
                        type="button"
                        className="start"
                        title={fw.migrate_cmd}
                        onClick={() =>
                          props.runCommand(`Migrate (${fw.framework})`, shell, fw.service, fw.migrate_cmd)
                        }
                      >
                        <IconPlay size={14} />
                        Rodar Migrate
                      </button>
                      {fw.rollback_cmd && (
                        <button
                          type="button"
                          className="stop"
                          title={fw.rollback_cmd}
                          onClick={() => setConfirmRollback(fw)}
                        >
                          <IconRotateCcw size={14} />
                          Rollback
                        </button>
                      )}
                      {fw.seed_cmd && (
                        <button
                          type="button"
                          title={fw.seed_cmd}
                          onClick={() =>
                            props.runCommand(`Seed (${fw.framework})`, shell, fw.service, fw.seed_cmd!)
                          }
                        >
                          <IconDatabase size={14} />
                          Seed
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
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

      {confirmRollback && (
        <div className="overlay">
          <div
            className="modal"
            role="alertdialog"
            aria-label="Confirmar rollback"
            onKeyDown={(e) => e.key === "Escape" && setConfirmRollback(null)}
          >
            <h2>Confirmar rollback em {confirmRollback.framework}?</h2>
            <div className="wrap">
              Isso irá executar o comando de rollback {confirmRollback.service ? <>no container <b className="mono">{confirmRollback.service}</b></> : "localmente"}:
            </div>
            <code className="command">{confirmRollback.rollback_cmd}</code>
            <div className="muted small">Considere fazer um backup antes se houver dados importantes envolvidos.</div>
            <div className="row end">
              <button autoFocus onClick={() => setConfirmRollback(null)}>
                Cancelar
              </button>
              <button
                className="stop"
                onClick={() => {
                  const fw = confirmRollback;
                  setConfirmRollback(null);
                  if (fw.rollback_cmd) {
                    props.runCommand(
                      `Rollback (${fw.framework})`,
                      fw.service ? "container" : "default",
                      fw.service,
                      fw.rollback_cmd,
                    );
                  }
                }}
              >
                Executar Rollback
              </button>
            </div>
          </div>
        </div>
      )}
    </>
  );
}
