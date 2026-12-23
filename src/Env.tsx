// Os arquivos .env do projeto: aviso quando falta e editor.
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import {
  IconAlert,
  IconCheck,
  IconColumns,
  IconEnv,
  IconEye,
  IconEyeOff,
  IconLayers,
  IconRefresh,
  IconTrash,
  IconX,
} from "./Icons";
import { isBackendMessage, locale, tr } from "./i18n";

export type EnvFile = { path: string; exists: boolean; example: string | null; missing: string[]; dismissed: boolean };
export type EnvDiffEntry = {
  key: string;
  current: string | null;
  example: string | null;
  status: "missing" | "extra" | "same" | "different";
};
export type EnvPreset = {
  id: number;
  name: string;
  file: string;
  content: string;
  updated_at: number;
};

const env = {
  files: (id: number) => invoke<EnvFile[]>("env_files", { id }),
  read: (id: number, file: string) => invoke<string>("env_read", { id, file }),
  create: (id: number, file: string, fromExample: boolean) => invoke<void>("env_create", { id, file, fromExample }),
  save: (id: number, file: string, content: string, base: string | null) => invoke<void>("env_save", { id, file, content, base }),
  dismiss: (id: number, file: string, dismissed: boolean) => invoke<void>("env_dismiss", { id, file, dismissed }),
  diffExample: (id: number, file: string) => invoke<EnvDiffEntry[]>("env_diff_example", { id, file }),
  presets: (id: number, file: string) => invoke<EnvPreset[]>("env_presets", { id, file }),
  savePreset: (id: number, file: string, name: string, content: string) =>
    invoke<EnvPreset[]>("env_save_preset", { id, file, name, content }),
  deletePreset: (presetId: number) => invoke<void>("env_delete_preset", { presetId }),
  applyPreset: (id: number, file: string, presetId: number) => invoke<void>("env_apply_preset", { id, file, presetId }),
};

const name = (path: string) => path.split("/").pop()!;

/** A lista é relida quando `signal` muda (o erro do compose, por exemplo). */
export function useEnv(projectId: number, signal: unknown) {
  const [files, setFiles] = useState<EnvFile[]>([]);
  const reload = useCallback(
    () => env.files(projectId).then(setFiles, () => setFiles([])),
    [projectId],
  );
  useEffect(() => {
    reload();
  }, [reload, signal]);
  return { files, reload };
}

type Store = ReturnType<typeof useEnv>;

/** Aviso no topo do projeto para cada .env que só tem o exemplo. */
export function EnvNotice(props: { projectId: number; store: Store; changed: () => void; edit: (file: string) => void }) {
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [created, setCreated] = useState("");
  const pending = props.store.files.filter((f) => !f.exists && f.example && !f.dismissed);

  async function create(file: EnvFile) {
    setBusy(file.path);
    setError("");
    try {
      await env.create(props.projectId, file.path, true);
      setCreated(file.path);
    } catch (e) {
      setError(String(e));
    }
    await props.store.reload();
    props.changed();
    setBusy("");
  }

  async function dismiss(file: EnvFile) {
    setBusy(file.path);
    setError("");
    try {
      await env.dismiss(props.projectId, file.path, true);
      await props.store.reload();
    } catch (e) {
      setError(String(e));
    }
    setBusy("");
  }

  return (
    <>
      {pending.map((f) => (
        <div key={f.path} className="banner warning">
          <IconAlert size={17} />
          <span className="grow">
            {tr.env.thisProjectDoesNotHaveFile(f.path)}
          </span>
          <button className="primary" disabled={!!busy} onClick={() => create(f)}>
            {busy === f.path ? tr.common.creating : tr.env.createFrom(name(f.example!))}
          </button>
          <button className="ghost" disabled={!!busy} onClick={() => dismiss(f)}>
            <IconX size={14} />
            {tr.common.dismiss}
          </button>
        </div>
      ))}
      {created && (
        <div className="banner success" role="status">
          <IconCheck size={17} />
          <span className="grow">
            {tr.env.createdCheckPasswordsAndAddressesBefore(created)}
          </span>
          <button onClick={() => props.edit(created)}>{tr.env.editNow}</button>
          <button className="ghost" onClick={() => setCreated("")}>
            <IconX size={14} />
            {tr.common.close}
          </button>
        </div>
      )}
      {error && (
        <div role="alert" className="banner danger">
          <IconAlert size={17} />
          <span className="grow wrap">{error}</span>
          <button className="ghost" onClick={() => setError("")}>
            <IconX size={14} />
            {tr.common.close}
          </button>
        </div>
      )}
    </>
  );
}

/** Texto ainda não salvo: sobrevive a trocar de aba ou de projeto. */
const drafts = new Map<string, { base: string; text: string }>();

export const hasEnvDraft = (projectId: number) => [...drafts.keys()].some((k) => k.startsWith(`${projectId}:`));

type Props = {
  projectId: number;
  store: Store;
  /** Arquivo a abrir primeiro. */
  initial: string | null;
  running: boolean;
  changed: () => void;
  apply: () => void;
};

export default function EnvTab(props: Props) {
  const { files } = props.store;
  const [selected, setSelected] = useState(props.initial);
  const current = files.find((f) => f.path === selected) ?? files.find((f) => f.exists) ?? files[0];
  const path = current?.path ?? ".env";
  // Ao abrir a aba, o que foi criado ou mudado por fora aparece.
  const { reload } = props.store;
  useEffect(() => {
    reload();
  }, [reload]);

  return (
    <>
      {files.length > 1 && (
        <div className="row">
          {files.map((f) => (
            <button key={f.path} className={"pick mono" + (f.path === path ? " active" : "")} onClick={() => setSelected(f.path)}>
              {f.path}
              {!f.exists && tr.env.doesNotExist}
              {drafts.has(`${props.projectId}:${f.path}`) && " •"}
            </button>
          ))}
        </div>
      )}
      {current?.exists ? (
        <Editor key={path} {...props} file={current} />
      ) : (
        <Missing key={path} {...props} file={current} path={path} />
      )}
    </>
  );
}

function Missing(props: Props & { file: EnvFile | undefined; path: string }) {
  const [error, setError] = useState("");

  async function create(fromExample: boolean) {
    try {
      await env.create(props.projectId, props.path, fromExample);
    } catch (e) {
      setError(String(e));
    }
    await props.store.reload();
    props.changed();
  }

  return (
    <div className="empty">
      <IconEnv size={26} className="muted" />
      <p>
        {tr.env.fileDoesNotExistYet(props.path)}
      </p>
      <div className="row center">
        {props.file?.example && (
          <button className="primary" onClick={() => create(true)}>
            {tr.env.createFrom(name(props.file.example))}
          </button>
        )}
        <button onClick={() => create(false)}>{tr.env.createBlank}</button>
        {props.file?.dismissed && (
          <button
            className="ghost"
            onClick={() => env.dismiss(props.projectId, props.path, false).then(() => props.store.reload(), (e) => setError(String(e)))}
          >
            {tr.env.turnNoticeBackOn}
          </button>
        )}
      </div>
      {error && <p className="error small">{error}</p>}
    </div>
  );
}

function Editor(props: Props & { file: EnvFile }) {
  const { path } = props.file;
  const key = `${props.projectId}:${path}`;
  const [base, setBase] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);
  const [conflict, setConflict] = useState(false);
  const [saved, setSaved] = useState(false);
  const [busy, setBusy] = useState(false);
  const [masked, setMasked] = useState(false);
  const [revealed, setRevealed] = useState<Set<number>>(new Set());
  const [showDiff, setShowDiff] = useState(false);
  const [showPresets, setShowPresets] = useState(false);
  const dirty = base !== null && text !== base;

  const load = useCallback(
    async (discard: boolean) => {
      try {
        const content = await env.read(props.projectId, path);
        const draft = drafts.get(key);
        if (discard) drafts.delete(key);
        // O rascunho guarda a versão em que começou, para não apagar mudanças feitas por fora.
        setBase(!discard && draft ? draft.base : content);
        setText(!discard && draft ? draft.text : content);
        setConflict(false);
        setMessage(null);
      } catch (e) {
        setMessage({ text: String(e), error: true });
      }
    },
    [props.projectId, path, key],
  );
  useEffect(() => {
    load(false);
  }, [load]);

  /** Relê o arquivo e a lista de variáveis que faltam. */
  const reread = () => (load(true), props.store.reload());

  function edit(value: string) {
    setText(value);
    setSaved(false);
    setMessage(null);
    if (base === null || value === base) drafts.delete(key);
    else drafts.set(key, { base, text: value });
  }

  async function save(force = false) {
    if (busy || base === null || (!dirty && !force)) return;
    setBusy(true);
    try {
      await env.save(props.projectId, path, text, force ? null : base);
      drafts.delete(key);
      setBase(text);
      setConflict(false);
      setSaved(true);
      setMessage({ text: tr.env.saved, error: false });
      await props.store.reload();
      props.changed();
    } catch (e) {
      if (isBackendMessage(e, "fileChanged")) setConflict(true);
      else setMessage({ text: String(e), error: true });
    }
    setBusy(false);
  }

  function addMissing() {
    edit(`${text}${text && !text.endsWith("\n") ? "\n" : ""}${props.file.missing.map((k) => `${k}=`).join("\n")}\n`);
  }

  function syncMissing(items: EnvDiffEntry[]) {
    if (items.length === 0) return;
    const lines = items.map((item) => `${item.key}=${item.example ?? ""}`);
    const prefix = text && !text.endsWith("\n") ? "\n" : "";
    edit(`${text}${prefix}${lines.join("\n")}\n`);
    setMessage({ text: tr.env.variablesSyncedToEditor(items.length), error: false });
  }

  const missing = props.file.missing.filter((k) => !new RegExp(`^\\s*(export\\s+)?${k.replace(/\./g, "\\.")}\\s*=`, "m").test(text));

  return (
    <>
      <div className="toolbar-card">
        <IconEnv size={15} className="ok" />
        <span className="mono grow wrap">
          {path}
          {dirty && <span className="warn small"> {tr.env.unsaved}</span>}
        </span>
        <span className={"small " + (message?.error ? "error" : "ok")}>{message?.text}</span>
        <button
          type="button"
          className={masked ? "toggled" : ""}
          title={tr.env.hideSensitiveValuesWhileSharingYour}
          onClick={() => {
            setMasked((m) => !m);
            setRevealed(new Set());
          }}
        >
          {masked ? <IconEye size={14} /> : <IconEyeOff size={14} />}
          {masked ? tr.env.editText : tr.env.privacy}
        </button>
        <button
          type="button"
          disabled={!props.file.example}
          title={props.file.example ? tr.env.compareWith(path, name(props.file.example)) : tr.env.noExampleFileFound}
          onClick={() => setShowDiff(true)}
        >
          <IconColumns size={14} />
          {tr.env.diffWithExample}
        </button>
        <button
          type="button"
          title={tr.env.saveAndApplyConfigurationProfilesFor}
          onClick={() => setShowPresets(true)}
        >
          <IconLayers size={14} />
          {tr.env.profilesEnv}
        </button>
        <button title={tr.env.readFileAgainDiscardingUnsavedChanges} onClick={reread}>
          <IconRefresh size={14} />
          {dirty ? tr.env.discardChanges : tr.common.reload}
        </button>
        <button className="primary" disabled={!dirty || busy} title="Ctrl+S" onClick={() => save()}>
          <IconCheck size={14} />
          {tr.common.save}
        </button>
      </div>

      {conflict && (
        <div role="alertdialog" className="banner warning">
          <IconAlert size={17} />
          <span className="grow">{tr.env.fileChangedOutsideSheepdeskWhatShould}</span>
          <button onClick={() => save(true)}>{tr.env.overwrite}</button>
          <button onClick={reread}>{tr.env.readTheNewFile}</button>
        </div>
      )}
      {saved && props.running && (
        <div className="banner success">
          <IconCheck size={17} />
          <span className="grow">{tr.env.runningContainersStillUseOldValues}</span>
          <button className="primary" onClick={() => (setSaved(false), props.apply())}>
            {tr.env.applyToTheContainers}
          </button>
        </div>
      )}
      {missing.length > 0 && (
        <div className="banner warning">
          <IconAlert size={17} />
          <span className="grow wrap">
            {tr.env.hasVariablesMissingHere(name(props.file.example!), missing.length)}{" "}
            <span className="mono small">{missing.join(", ")}</span>
          </span>
          <button onClick={addMissing}>{tr.env.addAtTheEnd}</button>
        </div>
      )}

      {masked ? (
        <div className="env-masked mono" aria-label={tr.env.protectedViewOf(path)}>
          {text.split("\n").map((line, i) => {
            const trimmed = line.trim();
            const eq = line.indexOf("=");
            const isPair = !trimmed.startsWith("#") && eq > 0;
            const shown = revealed.has(i);
            const k = isPair ? line.slice(0, eq + 1) : "";
            const v = isPair ? line.slice(eq + 1) : "";
            return (
              <div key={i} className="env-line">
                {isPair ? (
                  <>
                    <span className="ok">{k}</span>
                    <span className="grow wrap">{shown || !v.trim() ? v : "••••••••••••"}</span>
                    {v.trim() && (
                      <button
                        type="button"
                        className="ghost icon-btn"
                        aria-label={shown ? tr.common.hideValue : tr.common.revealValue}
                        onClick={() =>
                          setRevealed((prev) => {
                            const next = new Set(prev);
                            if (!next.delete(i)) next.add(i);
                            return next;
                          })
                        }
                      >
                        {shown ? <IconEyeOff size={13} /> : <IconEye size={13} />}
                      </button>
                    )}
                  </>
                ) : (
                  <span className="muted grow wrap">{line || " "}</span>
                )}
              </div>
            );
          })}
        </div>
      ) : (
        <textarea
          className="mono env-editor"
          aria-label={tr.common.contentOf(path)}
          spellCheck={false}
          autoComplete="off"
          wrap="off"
          value={text}
          disabled={base === null}
          onChange={(e) => edit(e.target.value)}
          onKeyDown={(e) => {
            if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
              e.preventDefault();
              save();
            }
          }}
        />
      )}

      {showDiff && props.file.example && (
        <EnvDiffModal
          projectId={props.projectId}
          file={path}
          example={props.file.example}
          dirty={dirty}
          onSync={(items) => {
            syncMissing(items);
            setShowDiff(false);
          }}
          close={() => setShowDiff(false)}
        />
      )}

      {showPresets && (
        <EnvPresetsModal
          projectId={props.projectId}
          file={path}
          currentContent={text}
          dirty={dirty}
          onApplied={async () => {
            await load(true);
            await props.store.reload();
            props.changed();
            setMessage({ text: tr.env.profileApplied, error: false });
          }}
          close={() => setShowPresets(false)}
        />
      )}
    </>
  );
}

type DiffFilter = "all" | EnvDiffEntry["status"];

const DIFF_STATUS_META: Record<EnvDiffEntry["status"], { label: string; pillClass: string }> = {
  missing: { get label() { return tr.env.missing; }, pillClass: "pill err-pill" },
  different: { get label() { return tr.env.different; }, pillClass: "pill stale" },
  extra: { label: "Extra", pillClass: "pill" },
  same: { get label() { return tr.env.same; }, pillClass: "pill ok-pill" },
};

function renderEnvValue(value: string | null) {
  if (value === null) return <span className="muted">—</span>;
  if (value === "") return <span className="muted">{tr.common.empty2}</span>;
  return <span className="mono small wrap">{value}</span>;
}

function EnvDiffModal({
  projectId,
  file,
  example,
  dirty,
  onSync,
  close,
}: {
  projectId: number;
  file: string;
  example: string;
  dirty: boolean;
  onSync: (entries: EnvDiffEntry[]) => void;
  close: () => void;
}) {
  const [entries, setEntries] = useState<EnvDiffEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [filter, setFilter] = useState<DiffFilter>("all");
  const [selected, setSelected] = useState<Set<string>>(new Set());

  const loadDiff = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const list = await env.diffExample(projectId, file);
      setEntries(list);
      setSelected(new Set());
    } catch (e) {
      setError(String(e));
    }
    setLoading(false);
  }, [projectId, file]);

  useEffect(() => {
    loadDiff();
  }, [loadDiff]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [close]);

  const counts: Record<DiffFilter, number> = {
    all: entries.length,
    missing: entries.filter((e) => e.status === "missing").length,
    different: entries.filter((e) => e.status === "different").length,
    extra: entries.filter((e) => e.status === "extra").length,
    same: entries.filter((e) => e.status === "same").length,
  };

  const missingEntries = entries.filter((e) => e.status === "missing");
  const filtered = filter === "all" ? entries : entries.filter((e) => e.status === filter);
  const allMissingSelected = missingEntries.length > 0 && missingEntries.every((e) => selected.has(e.key));
  const selectedEntries = missingEntries.filter((e) => selected.has(e.key));

  function toggleKey(k: string) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (!next.delete(k)) next.add(k);
      return next;
    });
  }

  function toggleAllMissing() {
    if (allMissingSelected) setSelected(new Set());
    else setSelected(new Set(missingEntries.map((e) => e.key)));
  }

  return (
    <div className="overlay" onClick={(e) => e.target === e.currentTarget && close()}>
      <div
        className="modal wide"
        role="dialog"
        aria-label={tr.env.diffBetweenAnd(file, name(example))}
        onKeyDown={(e) => e.key === "Escape" && close()}
      >
        <div className="row">
          <IconColumns size={18} className="ok" />
          <div className="grow">
            <h2>{tr.env.diffWithExample}</h2>
            <div className="muted small mono">
              {file} ↔ {example}
            </div>
          </div>
          <button type="button" disabled={loading} onClick={loadDiff}>
            <IconRefresh size={14} />
            {tr.common.refresh}
          </button>
          <button type="button" className="ghost" aria-label={tr.common.close} onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        {dirty && (
          <div className="banner info">
            <IconAlert size={16} />
            <span className="grow small">
              {tr.env.thereAreUnsavedChangesInEditor}
            </span>
          </div>
        )}

        {error && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <span className="grow wrap">{error}</span>
          </div>
        )}

        <div className="row">
          {(
            [
              ["all", tr.common.all],
              ["missing", tr.env.missing],
              ["different", tr.env.different2],
              ["extra", tr.env.extra],
              ["same", tr.env.same2],
            ] as const
          ).map(([keyStatus, label]) => (
            <button
              key={keyStatus}
              type="button"
              className={"pick" + (filter === keyStatus ? " active" : "")}
              onClick={() => setFilter(keyStatus)}
            >
              {label} ({counts[keyStatus]})
            </button>
          ))}
          {missingEntries.length > 0 && (
            <>
              <span className="grow" />
              <button type="button" className="pick" onClick={toggleAllMissing}>
                {allMissingSelected ? tr.env.uncheckMissing : tr.env.checkAllMissing(missingEntries.length)}
              </button>
            </>
          )}
        </div>

        {loading ? (
          <div className="row muted small">
            <span className="spinner" />
            {tr.env.comparingVariables}
          </div>
        ) : filtered.length === 0 ? (
          <div className="empty">
            <p className="muted small">{tr.env.noVariablesFoundForSelectedFilter}</p>
          </div>
        ) : (
          <div className="env-diff-wrap" style={{ maxHeight: "48vh", overflow: "auto" }}>
            <table className="env-diff-table">
              <thead>
                <tr>
                  <th scope="col" style={{ width: 38 }}>
                    <span className="muted small">{tr.env.sync}</span>
                  </th>
                  <th scope="col">{tr.common.key}</th>
                  <th scope="col">Status</th>
                  <th scope="col">{tr.env.currentValue}</th>
                  <th scope="col">{tr.env.exampleValue}</th>
                </tr>
              </thead>
              <tbody>
                {filtered.map((entry) => {
                  const meta = DIFF_STATUS_META[entry.status];
                  const isMissing = entry.status === "missing";
                  return (
                    <tr key={entry.key}>
                      <td>
                        {isMissing ? (
                          <input
                            type="checkbox"
                            aria-label={tr.env.select(entry.key)}
                            checked={selected.has(entry.key)}
                            onChange={() => toggleKey(entry.key)}
                          />
                        ) : null}
                      </td>
                      <td className="mono small">{entry.key}</td>
                      <td>
                        <span className={meta.pillClass}>{meta.label}</span>
                      </td>
                      <td>{renderEnvValue(entry.current)}</td>
                      <td>{renderEnvValue(entry.example)}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}

        <div className="row">
          <span className="muted small grow">
            {selectedEntries.length > 0
              ? tr.env.missingKeysSelected(selectedEntries.length)
              : missingEntries.length > 0
                ? tr.env.checkMissingKeysToAddThem
                : tr.env.noMissingKeysToSync}
          </span>
          <button type="button" onClick={close}>
            {tr.common.close}
          </button>
          <button
            type="button"
            className="primary"
            disabled={selectedEntries.length === 0}
            onClick={() => onSync(selectedEntries)}
          >
            <IconCheck size={14} />
            {tr.env.syncSelectedToEditor}
          </button>
        </div>
      </div>
    </div>
  );
}

function formatPresetDate(ts: number): string {
  const ms = ts > 0 && ts < 1e12 ? ts * 1000 : ts;
  return new Date(ms).toLocaleString(locale(), { dateStyle: "short", timeStyle: "short" });
}

function EnvPresetsModal({
  projectId,
  file,
  currentContent,
  dirty,
  onApplied,
  close,
}: {
  projectId: number;
  file: string;
  currentContent: string;
  dirty: boolean;
  onApplied: () => Promise<void>;
  close: () => void;
}) {
  const [presets, setPresets] = useState<EnvPreset[]>([]);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [presetName, setPresetName] = useState("");
  const [error, setError] = useState("");
  const [feedback, setFeedback] = useState("");

  const loadPresets = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      setPresets(await env.presets(projectId, file));
    } catch (e) {
      setError(String(e));
    }
    setLoading(false);
  }, [projectId, file]);

  useEffect(() => {
    loadPresets();
  }, [loadPresets]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [busy, close]);

  const trimmedName = presetName.trim();
  const willOverwrite = trimmedName !== "" && presets.some((p) => p.name === trimmedName);

  async function savePreset(e: React.FormEvent) {
    e.preventDefault();
    if (!trimmedName || busy) return;
    setBusy(true);
    setError("");
    setFeedback("");
    try {
      const updated = await env.savePreset(projectId, file, trimmedName, currentContent);
      setPresets(updated);
      setPresetName("");
      setFeedback(tr.env.profileSaved(trimmedName));
    } catch (err) {
      setError(String(err));
    }
    setBusy(false);
  }

  async function applyPreset(preset: EnvPreset) {
    if (busy) return;
    setBusy(true);
    setError("");
    setFeedback("");
    try {
      await env.applyPreset(projectId, file, preset.id);
      await onApplied();
      close();
    } catch (err) {
      setError(String(err));
      setBusy(false);
    }
  }

  async function deletePreset(preset: EnvPreset) {
    if (busy) return;
    setBusy(true);
    setError("");
    setFeedback("");
    try {
      await env.deletePreset(preset.id);
      setPresets((prev) => prev.filter((p) => p.id !== preset.id));
      setFeedback(tr.env.profileDeleted(preset.name));
    } catch (err) {
      setError(String(err));
    }
    setBusy(false);
  }

  return (
    <div className="overlay" onClick={(e) => e.target === e.currentTarget && !busy && close()}>
      <div
        className="modal wide"
        role="dialog"
        aria-label={tr.env.profiles(file)}
        onKeyDown={(e) => e.key === "Escape" && !busy && close()}
      >
        <div className="row">
          <IconLayers size={18} className="ok" />
          <div className="grow">
            <h2>{tr.env.profilesEnv}</h2>
            <div className="muted small mono">{file}</div>
          </div>
          <button type="button" className="ghost" aria-label={tr.common.close} disabled={busy} onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        <form className="panel" onSubmit={savePreset}>
          <strong className="small">{tr.env.saveEditorsCurrentContentAsProfile}</strong>
          <div className="row">
            <input
              className="grow"
              aria-label={tr.common.profileName}
              placeholder={tr.env.eGLocalStagingQa}
              value={presetName}
              disabled={busy}
              onChange={(e) => setPresetName(e.target.value)}
            />
            <button type="submit" className="primary" disabled={busy || !trimmedName}>
              <IconCheck size={14} />
              {willOverwrite ? tr.env.overwriteProfile : tr.env.saveProfile}
            </button>
          </div>
          <div className="row">
            <span className="muted small">{tr.env.quickSuggestions}</span>
            {["local", "staging", tr.env.testProfile].map((suggestion) => (
              <button
                key={suggestion}
                type="button"
                className="pick"
                disabled={busy}
                onClick={() => setPresetName(suggestion)}
              >
                {suggestion}
              </button>
            ))}
          </div>
        </form>

        {dirty && (
          <div className="banner warning">
            <IconAlert size={16} />
            <span className="grow small">
              {tr.env.editorHasUnsavedChangesApplyingSaved}
            </span>
          </div>
        )}

        {error && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <span className="grow wrap">{error}</span>
          </div>
        )}

        {feedback && (
          <div className="banner success" role="status">
            <IconCheck size={16} />
            <span className="grow">{feedback}</span>
          </div>
        )}

        {loading ? (
          <div className="row muted small">
            <span className="spinner" />
            {tr.env.loadingSavedProfiles}
          </div>
        ) : presets.length === 0 ? (
          <div className="empty">
            <p className="muted small">{tr.env.noProfilesSavedForThisFile}</p>
          </div>
        ) : (
          <div className="stack env-preset-list" style={{ maxHeight: "42vh", overflow: "auto" }}>
            {presets.map((preset) => {
              const lines = preset.content ? preset.content.split("\n").filter((l) => l.trim() && !l.trim().startsWith("#")).length : 0;
              return (
                <div key={preset.id} className="command-row">
                  <div className="grow">
                    <div className="row">
                      <strong>{preset.name}</strong>
                      <span className="tag mono">{tr.env.variables(lines)}</span>
                    </div>
                    <div className="muted small">{tr.env.updated(formatPresetDate(preset.updated_at))}</div>
                  </div>
                  <button type="button" className="start" disabled={busy} onClick={() => applyPreset(preset)}>
                    <IconCheck size={14} />
                    {tr.common.apply}
                  </button>
                  <button
                    type="button"
                    className="stop"
                    disabled={busy}
                    aria-label={tr.env.deleteProfile(preset.name)}
                    onClick={() => deletePreset(preset)}
                  >
                    <IconTrash size={14} />
                    {tr.common.delete}
                  </button>
                </div>
              );
            })}
          </div>
        )}

        <div className="row end">
          <button type="button" disabled={busy} onClick={close}>
            {tr.common.close}
          </button>
        </div>
      </div>
    </div>
  );
}
