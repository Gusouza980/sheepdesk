// Banco de dados do projeto: backups com tags, explorador SQL e migrations.
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { Suspense, lazy, useCallback, useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { Service } from "./api";

const DbExplorer = lazy(() => import("./DbExplorer"));
import {
  IconAlert,
  IconCheck,
  IconCopy,
  IconDatabase,
  IconDownload,
  IconEdit,
  IconFolder,
  IconGitBranch,
  IconLayers,
  IconPlay,
  IconRefresh,
  IconRotateCcw,
  IconSearch,
  IconTag,
  IconTerminal,
  IconTrash,
  IconX,
  IconZap,
} from "./Icons";
import { decimal, locale, tr } from "./i18n";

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
  branch?: string | null;
  engine?: string | null;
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
  bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${decimal(bytes / 1024 / 1024, 1)} MB`;
const when = (seconds: number) => new Date(seconds * 1000).toLocaleString(locale(), { dateStyle: "short", timeStyle: "short" });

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
  branch?: string | null;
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
  const isSqlite = service?.engine === "SQLite";
  const running = isSqlite || props.services.find((s) => s.name === service?.service)?.state === "running";

  const [info, setInfo] = useState<Databases | null>(null);
  const [backups, setBackups] = useState<Backup[]>([]);
  const [restoring, setRestoring] = useState<Restore | null>(null);
  const [deleting, setDeleting] = useState("");
  const [cloning, setCloning] = useState<Backup | null>(null);
  const [cloneName, setCloneName] = useState("");
  const [pruning, setPruning] = useState(false);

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
  const [snapshotBeforeMigrate, setSnapshotBeforeMigrate] = useState(true);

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
    work(tr.database.saving(database), async () => {
      const label = snapshotLabel.trim() || null;
      const done = await invoke<Backup>("db_backup", {
        id: props.projectId,
        service: name,
        database,
        label,
      });
      setSnapshotLabel("");
      return tr.database.backupOfSaved(database, size(done.size));
    });

  const quickSnapshot = () => {
    const timeTag = new Date().toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
    const label = `${props.branch?.trim() || "snapshot"} · ${timeTag}`;
    return work(tr.database.savingASnapshotOf(database), async () => {
      const done = await invoke<Backup>("db_backup", {
        id: props.projectId,
        service: name,
        database,
        label,
      });
      return tr.database.snapshotSaved(label, size(done.size));
    });
  };

  async function runWithOptionalSnapshot(
    actionKind: "migrate" | "rollback",
    fw: MigrationFramework,
    command: string,
    title: string,
  ) {
    const shell: "default" | "container" = fw.service ? "container" : "default";
    if (snapshotBeforeMigrate && ready && name && database) {
      update(id, { busy: tr.database.savingASnapshotBefore(actionKind), message: null });
      try {
        const done = await invoke<Backup>("db_backup", {
          id: props.projectId,
          service: name,
          database,
          label: `${tr.database.before}-${actionKind}-${fw.framework.toLowerCase()}`,
        });
        update(id, {
          busy: "",
          message: { text: tr.database.preSnapshotSaved(actionKind, size(done.size)), error: false },
        });
      } catch (e) {
        update(id, {
          busy: "",
          message: { text: tr.database.couldNotSavePreSnapshot(actionKind, e), error: true },
        });
        return;
      }
    }
    props.runCommand(title, shell, fw.service, command);
  }

  const restore = (source: string) =>
    work(tr.database.restoring(database), async () => {
      await invoke("db_restore", { id: props.projectId, service: name, database, source });
      return tr.database.restoredPreviousStateWasKeptIn(database);
    });

  async function handleCloneSnapshot(e: React.FormEvent) {
    e.preventDefault();
    if (!cloning || !cloneName.trim() || !name) return;
    const sourceFile = cloning.file;
    const sourceService = cloning.service;
    const targetDatabase = cloneName.trim();
    setCloning(null);
    setCloneName("");
    await work(tr.database.cloningTo(sourceFile, targetDatabase), async () => {
      const msg = await invoke<string>("db_clone_snapshot", {
        id: props.projectId,
        service: sourceService === "sqlite" ? name : sourceService,
        source: sourceFile,
        targetDatabase,
      });
      setAttempt((a) => a + 1);
      return msg;
    });
  }

  async function pruneAutoBackups() {
    if (pruning) return;
    setPruning(true);
    try {
      const removed = await invoke<number>("db_prune_auto_backups", { id: props.projectId, keep: 5 });
      await reload();
      setMessage({
        text:
          removed > 0
            ? tr.database.oldAutomaticBackupsRemoved5Most(removed)
            : tr.database.noExtraAutomaticBackupsToClean,
        error: false,
      });
    } catch (e) {
      setMessage({ text: String(e), error: true });
    } finally {
      setPruning(false);
    }
  }

  async function pickFile() {
    const file = await open({
      filters: isSqlite
        ? [{ name: "SQLite", extensions: ["sqlite", "sqlite3", "db"] }]
        : [{ name: "SQL", extensions: ["sql"] }],
    });
    if (file) setRestoring({ source: file, label: tr.database.ofTheFile(file) });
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

  const autoWithoutLabelCount = useMemo(
    () => backups.filter((b) => b.automatic && !b.label).length,
    [backups],
  );

  const filteredBackups = useMemo(() => {
    const q = backupFilter.trim().toLowerCase();
    if (!q) return backups;
    return backups.filter(
      (b) =>
        b.file.toLowerCase().includes(q) ||
        b.database.toLowerCase().includes(q) ||
        b.service.toLowerCase().includes(q) ||
        (b.label ?? "").toLowerCase().includes(q) ||
        (b.branch ?? "").toLowerCase().includes(q),
    );
  }, [backups, backupFilter]);

  const ready = running && !!info && !!database && !busy;

  return (
    <>
      <div className="toolbar-card">
        {props.databases.length > 1 ? (
          <select aria-label={tr.database.databaseService} value={name} onChange={(e) => update(id, { service: e.target.value, database: "", message: null })}>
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
            {tr.common.database}
            <select value={database} onChange={(e) => setDatabase(e.target.value)}>
              {info.names.map((n) => (
                <option key={n}>{n}</option>
              ))}
            </select>
          </label>
        )}
        <span className="grow" />
        <button
          type="button"
          className="start"
          disabled={!ready}
          title={tr.database.saveInstantSnapshotOfThisDatabase}
          onClick={quickSnapshot}
        >
          <IconZap size={14} />
          {tr.database.quickSnapshot}
        </button>
        {!isSqlite && info?.console && (
          <button disabled={!running || !info} onClick={() => props.console(name!, info!.console)}>
            <IconTerminal size={14} />
            {tr.database.openConsole}
          </button>
        )}
      </div>

      {/* Sub-abas do Banco de Dados */}
      <div className="row subtabs" role="tablist" aria-label={tr.database.databaseSections}>
        <button
          type="button"
          role="tab"
          aria-selected={subtab === "backups"}
          className={"pick" + (subtab === "backups" ? " active" : "")}
          onClick={() => setSubtab("backups")}
        >
          <IconDownload size={13} />
          {tr.database.backupsSnapshots}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={subtab === "explorer"}
          className={"pick" + (subtab === "explorer" ? " active" : "")}
          onClick={() => setSubtab("explorer")}
        >
          <IconDatabase size={13} />
          {tr.database.explorerSql}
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
            {tr.database.serviceIsStoppedStartItTo(name)}
          </span>
          <button className="start" onClick={() => props.start(name!)}>
            <IconPlay size={14} />
            {tr.database.start(name)}
          </button>
        </div>
      )}
      {running && !info && !message && subtab !== "migrations" && <div className="muted">{tr.database.queryingTheDatabase}</div>}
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
            {tr.common.close}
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
              placeholder={tr.database.snapshotNameOrTagEG}
              aria-label={tr.database.snapshotNameOrTag}
              disabled={!ready}
            />
            <button disabled={!ready} onClick={pickFile}>
              <IconRotateCcw size={14} />
              {tr.database.restoreFromFile}
            </button>
            <button className="primary" disabled={!ready} onClick={backup}>
              <IconDownload size={14} />
              {tr.database.backUpNow}
            </button>
          </div>

          <div className="section-head">
            <div className="section-title">
              <IconDatabase size={16} />
              <h2>{tr.database.backupsSnapshots}</h2>
              <span className="section-count">{backups.length}</span>
            </div>
            {autoWithoutLabelCount > 5 && (
              <button
                type="button"
                className="ghost"
                disabled={pruning}
                title={tr.database.removesUntaggedAutomaticBackupsBeyond5}
                onClick={pruneAutoBackups}
              >
                <IconTrash size={13} />
                {pruning ? tr.common.cleaningUp : tr.database.cleanUpAutomatic(autoWithoutLabelCount - 5)}
              </button>
            )}
            {backups.length > 0 && (
              <div className="side-search">
                <IconSearch size={13} />
                <input
                  value={backupFilter}
                  onChange={(e) => setBackupFilter(e.target.value)}
                  placeholder={tr.database.filterByNameTagOrDatabase}
                  aria-label={tr.database.filterBackups}
                />
              </div>
            )}
          </div>

          {!backups.length && (
            <div className="empty muted">{tr.database.noBackupsYetMakeOneBefore}</div>
          )}

          {backups.length > 0 && filteredBackups.length === 0 && (
            <div className="empty muted">{tr.database.noBackupsMatchFilter(backupFilter)}</div>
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
                      {b.branch && (
                        <span className="tag mono" title={tr.database.branchThisSnapshotWasTakenOn}>
                          <IconGitBranch size={11} />
                          {b.branch}
                        </span>
                      )}
                      {b.automatic && (
                        <span className="tag" title={tr.database.madeBeforeARestore}>
                          {tr.database.automatic}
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
                          placeholder={tr.database.typeTagForThisBackup}
                          aria-label={tr.database.editBackupTag}
                        />
                        <button
                          type="button"
                          className="start"
                          disabled={savingLabel}
                          onClick={() => void saveBackupLabel(b.file)}
                        >
                          <IconCheck size={14} />
                          {tr.common.save}
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            setEditingBackup("");
                            setEditingLabel("");
                          }}
                        >
                          {tr.common.cancel}
                        </button>
                      </div>
                    )}
                  </div>

                  <button
                    type="button"
                    className="ghost icon-btn"
                    title={b.label ? tr.database.editTag : tr.database.addTag}
                    aria-label={b.label ? tr.database.editBackupTag : tr.database.addTagToBackup}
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
                    {tr.database.showInFolder}
                  </button>
                  {!isSqlite && b.engine !== "SQLite" && running && (
                    <button
                      type="button"
                      className="ghost"
                      title={tr.database.cloneThisSnapshotToNewIsolated}
                      onClick={() => {
                        setCloning(b);
                        setCloneName(`${b.database}_snap`);
                      }}
                    >
                      <IconCopy size={14} />
                      {tr.database.cloneToNewDatabase}
                    </button>
                  )}
                  {deleting === b.file ? (
                    <>
                      <button className="stop" onClick={() => remove(b.file)}>
                        {tr.common.confirmDeletion}
                      </button>
                      <button onClick={() => setDeleting("")}>{tr.common.cancel}</button>
                    </>
                  ) : (
                    <button className="ghost" aria-label={tr.database.deleteBackup} onClick={() => setDeleting(b.file)}>
                      <IconTrash size={14} />
                    </button>
                  )}
                  <button
                    className="start"
                    disabled={!ready}
                    onClick={() =>
                      setRestoring({
                        source: b.file,
                        label: tr.database.ofTheBackupFrom(when(b.created)),
                        from: b.database !== database || b.service !== name ? tr.database.service(b.database, b.service) : "",
                      })
                    }
                  >
                    <IconRotateCcw size={14} />
                    {tr.common.restore}
                  </button>
                </div>
              ))}
            </div>
          )}
        </>
      )}

      {subtab === "explorer" && (
        <Suspense fallback={<div className="row muted small" style={{ padding: 16 }}><span className="spinner" /><span>{tr.database.loadingSqlExplorer}</span></div>}>
          <DbExplorer
            projectId={props.projectId}
            service={name ?? ""}
            engine={service?.engine ?? ""}
            database={database}
            ready={ready}
          />
        </Suspense>
      )}

      {subtab === "migrations" && (
        <div className="section-block">
          <div className="section-head">
            <div className="section-title">
              <IconLayers size={16} />
              <h2>{tr.database.migrationsSeeders}</h2>
              {migrations.length > 0 && <span className="section-count">{migrations.length}</span>}
            </div>
            <label className="check" title={tr.database.createsAutomaticDatabaseSnapshotBeforeRunning}>
              <input
                type="checkbox"
                checked={snapshotBeforeMigrate}
                disabled={!ready}
                onChange={(e) => setSnapshotBeforeMigrate(e.target.checked)}
              />
              {tr.database.snapshotBeforeMigrateRollback}
            </label>
            <button type="button" onClick={loadMigrations} disabled={migrationsLoading}>
              <IconRefresh size={14} />
              {migrationsLoading ? tr.common.checking2 : tr.database.detectRefreshStatus}
            </button>
          </div>

          {migrationsError && (
            <div className="banner danger" role="alert">
              <IconAlert size={16} />
              <pre className="grow">{migrationsError}</pre>
            </div>
          )}

          {migrationsLoading && <div className="muted">{tr.database.detectingMigrationFrameworks}</div>}

          {!migrationsLoading && migrationsLoaded && migrations.length === 0 && !migrationsError && (
            <div className="empty muted">
              <IconLayers size={26} />
              <p>{tr.database.noMigrationFrameworkDetectedInThis}</p>
              <p className="small">
                {tr.database.detectedAutomaticallyLaravelArtisanPrismaDjango}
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
                            {tr.database.pending(fw.pending_count)}
                          </span>
                          <span className="pill ok-pill">{tr.database.applied(fw.applied_count)}</span>
                        </>
                      ) : (
                        <span className="tag">{tr.database.statusNotSupportedAutomatically}</span>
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
                          {expanded ? tr.database.hideList(fw.items.length) : tr.database.viewMigrations(fw.items.length)}
                        </button>
                        {expanded && (
                          <div className="db-migration-items">
                            {fw.items.map((item, itemIdx) => (
                              <div key={`${item.name}-${itemIdx}`} className="db-migration-item">
                                <span className={item.applied ? "ok" : "warn"}>{item.applied ? "✓" : "○"}</span>
                                <span className="mono small grow wrap">{item.name}</span>
                                <span className="tag">{item.applied ? tr.database.applied2 : tr.common.pending}</span>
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
                          void runWithOptionalSnapshot("migrate", fw, fw.migrate_cmd, `Migrate (${fw.framework})`)
                        }
                      >
                        <IconPlay size={14} />
                        {tr.database.runMigrate}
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
          <div className="modal" role="alertdialog" aria-label={tr.database.restoreDatabase} onKeyDown={(e) => e.key === "Escape" && setRestoring(null)}>
            <h2>{tr.database.restoreTheDatabase(database)}</h2>
            <div className="wrap">
              {tr.database.everythingCurrentlyInServiceWillBe(database, name)}{" "}
              <b>{restoring.label}</b>.
            </div>
            {restoring.from && (
              <div className="banner warning">
                {tr.database.warningThisBackupIsFromNot(restoring.from)}
              </div>
            )}
            <div className="muted small">{tr.database.beforeThatSheepdeskSavesCurrentState}</div>
            <div className="row end">
              <button autoFocus onClick={() => setRestoring(null)}>
                {tr.common.cancel}
              </button>
              <button
                className="stop"
                onClick={() => {
                  setRestoring(null);
                  restore(restoring.source);
                }}
              >
                {tr.database.eraseAndRestore}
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
            aria-label={tr.database.confirmRollback}
            onKeyDown={(e) => e.key === "Escape" && setConfirmRollback(null)}
          >
            <h2>{tr.database.confirmRollbackIn(confirmRollback.framework)}</h2>
            <div className="wrap">
              {tr.database.thisWillRunRollbackCommand} {confirmRollback.service ? <>{tr.database.inTheContainer(confirmRollback.service)}</> : tr.database.locally}:
            </div>
            <code className="command">{confirmRollback.rollback_cmd}</code>
            <div className="muted small">{tr.database.considerMakingBackupFirstIfImportant}</div>
            <div className="row end">
              <button autoFocus onClick={() => setConfirmRollback(null)}>
                {tr.common.cancel}
              </button>
              <button
                className="stop"
                onClick={() => {
                  const fw = confirmRollback;
                  setConfirmRollback(null);
                  if (fw.rollback_cmd) {
                    void runWithOptionalSnapshot("rollback", fw, fw.rollback_cmd, `Rollback (${fw.framework})`);
                  }
                }}
              >
                {tr.database.runRollback}
              </button>
            </div>
          </div>
        </div>
      )}

      {cloning && (
        <div className="overlay" onClick={(e) => e.target === e.currentTarget && setCloning(null)}>
          <form
            className="modal"
            role="dialog"
            aria-label={tr.database.cloneSnapshotToNewDatabase}
            onSubmit={handleCloneSnapshot}
            onKeyDown={(e) => e.key === "Escape" && setCloning(null)}
          >
            <h2>{tr.database.cloneSnapshotToNewDatabase}</h2>
            <div className="muted small">
              {tr.database.createsNewEmptyDatabaseInService(cloning.service, cloning.file)}
            </div>
            <label>
              {tr.database.newDatabaseName}
              <input
                autoFocus
                required
                className="mono"
                value={cloneName}
                onChange={(e) => setCloneName(e.target.value)}
                placeholder={tr.database.eGAppExperiment}
              />
            </label>
            <div className="row end">
              <button type="button" onClick={() => setCloning(null)}>
                {tr.common.cancel}
              </button>
              <button type="submit" className="primary" disabled={!cloneName.trim()}>
                <IconCopy size={14} />
                {tr.database.cloneNow}
              </button>
            </div>
          </form>
        </div>
      )}
    </>
  );
}
