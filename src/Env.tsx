// Os arquivos .env do projeto: aviso quando falta e editor.
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import { IconAlert, IconCheck, IconEnv, IconEye, IconEyeOff, IconRefresh, IconX } from "./Icons";

export type EnvFile = { path: string; exists: boolean; example: string | null; missing: string[]; dismissed: boolean };

const env = {
  files: (id: number) => invoke<EnvFile[]>("env_files", { id }),
  read: (id: number, file: string) => invoke<string>("env_read", { id, file }),
  create: (id: number, file: string, fromExample: boolean) => invoke<void>("env_create", { id, file, fromExample }),
  save: (id: number, file: string, content: string, base: string | null) => invoke<void>("env_save", { id, file, content, base }),
  dismiss: (id: number, file: string, dismissed: boolean) => invoke<void>("env_dismiss", { id, file, dismissed }),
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
    </>
  );
}
