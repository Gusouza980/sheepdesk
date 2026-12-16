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

const CHANGED = "O arquivo mudou fora do SheepDesk.";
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
            Este projeto não tem o arquivo <b className="mono">{f.path}</b>, mas tem um exemplo.
          </span>
          <button className="primary" disabled={!!busy} onClick={() => create(f)}>
            {busy === f.path ? "Criando..." : `Criar a partir do ${name(f.example!)}`}
          </button>
          <button className="ghost" disabled={!!busy} onClick={() => dismiss(f)}>
            <IconX size={14} />
            Dispensar
          </button>
        </div>
      ))}
      {created && (
        <div className="banner success" role="status">
          <IconCheck size={17} />
          <span className="grow">
            <b className="mono">{created}</b> criado. Confira senhas e endereços antes de subir o projeto.
          </span>
          <button onClick={() => props.edit(created)}>Editar agora</button>
          <button className="ghost" onClick={() => setCreated("")}>
            <IconX size={14} />
            Fechar
          </button>
        </div>
      )}
      {error && (
        <div role="alert" className="banner danger">
          <IconAlert size={17} />
          <span className="grow wrap">{error}</span>
          <button className="ghost" onClick={() => setError("")}>
            <IconX size={14} />
            Fechar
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
              {!f.exists && " (não existe)"}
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
        O arquivo <b className="mono">{props.path}</b> ainda não existe.
      </p>
      <div className="row center">
        {props.file?.example && (
          <button className="primary" onClick={() => create(true)}>
            Criar a partir do {name(props.file.example)}
          </button>
        )}
        <button onClick={() => create(false)}>Criar em branco</button>
        {props.file?.dismissed && (
          <button
            className="ghost"
            onClick={() => env.dismiss(props.projectId, props.path, false).then(() => props.store.reload(), (e) => setError(String(e)))}
          >
            Reativar aviso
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
      setMessage({ text: "Salvo.", error: false });
      await props.store.reload();
      props.changed();
    } catch (e) {
      if (String(e) === CHANGED) setConflict(true);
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
    setMessage({ text: `${items.length} variável(is) sincronizada(s) no editor.`, error: false });
  }

  const missing = props.file.missing.filter((k) => !new RegExp(`^\\s*(export\\s+)?${k.replace(/\./g, "\\.")}\\s*=`, "m").test(text));

  return (
    <>
      <div className="toolbar-card">
        <IconEnv size={15} className="ok" />
        <span className="mono grow wrap">
          {path}
          {dirty && <span className="warn small"> · não salvo</span>}
        </span>
        <span className={"small " + (message?.error ? "error" : "ok")}>{message?.text}</span>
        <button
          type="button"
          className={masked ? "toggled" : ""}
          title="Ocultar valores sensíveis ao compartilhar tela"
          onClick={() => {
            setMasked((m) => !m);
            setRevealed(new Set());
          }}
        >
          {masked ? <IconEye size={14} /> : <IconEyeOff size={14} />}
          {masked ? "Editar texto" : "Privacidade"}
        </button>
        <button
          type="button"
          disabled={!props.file.example}
          title={props.file.example ? `Comparar ${path} com ${name(props.file.example)}` : "Nenhum arquivo de exemplo encontrado"}
          onClick={() => setShowDiff(true)}
        >
          <IconColumns size={14} />
          Diff com exemplo
        </button>
        <button
          type="button"
          title="Salvar e aplicar perfis de configuração para este .env"
          onClick={() => setShowPresets(true)}
        >
          <IconLayers size={14} />
          Perfis (.env)
        </button>
        <button title="Ler o arquivo de novo, descartando o que não foi salvo" onClick={reread}>
          <IconRefresh size={14} />
          {dirty ? "Descartar alterações" : "Recarregar"}
        </button>
        <button className="primary" disabled={!dirty || busy} title="Ctrl+S" onClick={() => save()}>
          <IconCheck size={14} />
          Salvar
        </button>
      </div>

      {conflict && (
        <div role="alertdialog" className="banner warning">
          <IconAlert size={17} />
          <span className="grow">{CHANGED} O que fazer com o que você digitou?</span>
          <button onClick={() => save(true)}>Gravar por cima</button>
          <button onClick={reread}>Ler o arquivo novo</button>
        </div>
      )}
      {saved && props.running && (
        <div className="banner success">
          <IconCheck size={17} />
          <span className="grow">Os containers em execução ainda usam os valores antigos.</span>
          <button className="primary" onClick={() => (setSaved(false), props.apply())}>
            Aplicar nos containers
          </button>
        </div>
      )}
      {missing.length > 0 && (
        <div className="banner warning">
          <IconAlert size={17} />
          <span className="grow wrap">
            O {name(props.file.example!)} tem {missing.length} variável(is) que não estão aqui:{" "}
            <span className="mono small">{missing.join(", ")}</span>
          </span>
          <button onClick={addMissing}>Adicionar ao final</button>
        </div>
      )}

      {masked ? (
        <div className="env-masked mono" aria-label={`Visualização protegida de ${path}`}>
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
                        aria-label={shown ? "Ocultar valor" : "Revelar valor"}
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
          aria-label={`Conteúdo de ${path}`}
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
            setMessage({ text: "Perfil aplicado.", error: false });
          }}
          close={() => setShowPresets(false)}
        />
      )}
    </>
  );
}

type DiffFilter = "all" | EnvDiffEntry["status"];

const DIFF_STATUS_META: Record<EnvDiffEntry["status"], { label: string; pillClass: string }> = {
  missing: { label: "Faltando", pillClass: "pill err-pill" },
  different: { label: "Diferente", pillClass: "pill stale" },
  extra: { label: "Extra", pillClass: "pill" },
  same: { label: "Igual", pillClass: "pill ok-pill" },
};

function renderEnvValue(value: string | null) {
  if (value === null) return <span className="muted">—</span>;
  if (value === "") return <span className="muted">(vazio)</span>;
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
        aria-label={`Diff entre ${file} e ${name(example)}`}
        onKeyDown={(e) => e.key === "Escape" && close()}
      >
        <div className="row">
          <IconColumns size={18} className="ok" />
          <div className="grow">
            <h2>Diff com exemplo</h2>
            <div className="muted small mono">
              {file} ↔ {example}
            </div>
          </div>
          <button type="button" disabled={loading} onClick={loadDiff}>
            <IconRefresh size={14} />
            Atualizar
          </button>
          <button type="button" className="ghost" aria-label="Fechar" onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        {dirty && (
          <div className="banner info">
            <IconAlert size={16} />
            <span className="grow small">
              Há alterações não salvas no editor. A comparação lê o arquivo salvo em disco; sincronizar abaixo preserva suas edições atuais.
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
              ["all", "Todas"],
              ["missing", "Faltando"],
              ["different", "Diferentes"],
              ["extra", "Extras"],
              ["same", "Iguais"],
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
                {allMissingSelected ? "Desmarcar faltantes" : `Marcar todas faltantes (${missingEntries.length})`}
              </button>
            </>
          )}
        </div>

        {loading ? (
          <div className="row muted small">
            <span className="spinner" />
            Comparando variáveis...
          </div>
        ) : filtered.length === 0 ? (
          <div className="empty">
            <p className="muted small">Nenhuma variável encontrada para o filtro selecionado.</p>
          </div>
        ) : (
          <div className="env-diff-wrap" style={{ maxHeight: "48vh", overflow: "auto" }}>
            <table className="env-diff-table">
              <thead>
                <tr>
                  <th scope="col" style={{ width: 38 }}>
                    <span className="muted small">Sinc.</span>
                  </th>
                  <th scope="col">Chave</th>
                  <th scope="col">Status</th>
                  <th scope="col">Valor atual</th>
                  <th scope="col">Valor do exemplo</th>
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
                            aria-label={`Selecionar ${entry.key}`}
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
              ? `${selectedEntries.length} chave(s) faltante(s) selecionada(s)`
              : missingEntries.length > 0
                ? "Marque chaves faltantes para adicioná-las ao editor."
                : "Nenhuma chave faltante para sincronizar."}
          </span>
          <button type="button" onClick={close}>
            Fechar
          </button>
          <button
            type="button"
            className="primary"
            disabled={selectedEntries.length === 0}
            onClick={() => onSync(selectedEntries)}
          >
            <IconCheck size={14} />
            Sincronizar selecionadas no editor
          </button>
        </div>
      </div>
    </div>
  );
}

function formatPresetDate(ts: number): string {
  const ms = ts > 0 && ts < 1e12 ? ts * 1000 : ts;
  return new Date(ms).toLocaleString("pt-BR", { dateStyle: "short", timeStyle: "short" });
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
      setFeedback(`Perfil "${trimmedName}" salvo.`);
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
      setFeedback(`Perfil "${preset.name}" excluído.`);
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
        aria-label={`Perfis de ${file}`}
        onKeyDown={(e) => e.key === "Escape" && !busy && close()}
      >
        <div className="row">
          <IconLayers size={18} className="ok" />
          <div className="grow">
            <h2>Perfis (.env)</h2>
            <div className="muted small mono">{file}</div>
          </div>
          <button type="button" className="ghost" aria-label="Fechar" disabled={busy} onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        <form className="panel" onSubmit={savePreset}>
          <strong className="small">Salvar conteúdo atual do editor como perfil</strong>
          <div className="row">
            <input
              className="grow"
              aria-label="Nome do perfil"
              placeholder="Ex.: local, staging, homolog"
              value={presetName}
              disabled={busy}
              onChange={(e) => setPresetName(e.target.value)}
            />
            <button type="submit" className="primary" disabled={busy || !trimmedName}>
              <IconCheck size={14} />
              {willOverwrite ? "Sobrescrever perfil" : "Salvar perfil"}
            </button>
          </div>
          <div className="row">
            <span className="muted small">Sugestões rápidas:</span>
            {["local", "staging", "homolog"].map((suggestion) => (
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
              O editor tem alterações não salvas. Ao aplicar um perfil salvo, o arquivo será sobrescrito e recarregado.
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
            Carregando perfis salvos...
          </div>
        ) : presets.length === 0 ? (
          <div className="empty">
            <p className="muted small">Nenhum perfil salvo para este arquivo ainda.</p>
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
                      <span className="tag mono">{lines} variável(is)</span>
                    </div>
                    <div className="muted small">Atualizado em {formatPresetDate(preset.updated_at)}</div>
                  </div>
                  <button type="button" className="start" disabled={busy} onClick={() => applyPreset(preset)}>
                    <IconCheck size={14} />
                    Aplicar
                  </button>
                  <button
                    type="button"
                    className="stop"
                    disabled={busy}
                    aria-label={`Excluir perfil ${preset.name}`}
                    onClick={() => deletePreset(preset)}
                  >
                    <IconTrash size={14} />
                    Excluir
                  </button>
                </div>
              );
            })}
          </div>
        )}

        <div className="row end">
          <button type="button" disabled={busy} onClick={close}>
            Fechar
          </button>
        </div>
      </div>
    </div>
  );
}
