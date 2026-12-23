import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { FormEvent, useEffect, useState } from "react";

export type Schema =
  | { state: "unknown" | "missing" | "installed" | "current" }
  | { state: "outdated" | "newer"; version: number };

export type ServerStatus = {
  server_url: string;
  server_key: string;
  pwa_url: string;
  relogin: boolean;
  signed_in: boolean;
  schema: Schema;
  schema_required: number;
};

type Check = { signups: boolean; email_login: boolean; schema: Schema };

type Props = {
  status: ServerStatus;
  busy: boolean;
  /** Executa um comando que devolve o estado novo; `false` se falhou (o erro já aparece na tela). */
  run: (command: string, args?: Record<string, unknown>) => Promise<boolean>;
};

const GUIDE = "https://github.com/Gusouza980/sheepdesk/blob/main/docs/acesso-remoto.md";

function origin(text: string) {
  try {
    return new URL(text.trim()).origin;
  } catch {
    return "";
  }
}

/** O projeto Supabase do usuário: preencher, testar, trocar e instalar ou atualizar o banco. */
export default function RemoteServer({ status, busy, run }: Props) {
  const configured = !!status.server_url;
  const [editing, setEditing] = useState(false);
  const [url, setUrl] = useState("");
  const [key, setKey] = useState("");
  const [pwa, setPwa] = useState("");
  const [check, setCheck] = useState<Check | null>(null);
  const [problem, setProblem] = useState("");
  const [testing, setTesting] = useState(false);
  const [copied, setCopied] = useState("");
  const [removing, setRemoving] = useState(false);

  const target = `${status.server_url} ${status.server_key} ${status.signed_in}`;
  useEffect(() => {
    setCheck(null);
    setProblem("");
    if (configured) void test();
    // Confere de novo só quando o projeto ou a conta mudam.
  }, [target]);

  async function test() {
    setTesting(true);
    setProblem("");
    try {
      setCheck(await invoke<Check>("remote_check_server"));
    } catch (e) {
      setCheck(null);
      setProblem(String(e));
    } finally {
      setTesting(false);
    }
  }

  function edit() {
    setUrl(status.server_url);
    setKey(status.server_key);
    setPwa(status.pwa_url);
    setRemoving(false);
    setEditing(true);
  }

  async function save(e: FormEvent) {
    e.preventDefault();
    if (await run("remote_set_server", { url, key, pwa })) setEditing(false);
  }

  async function remove() {
    // Com a conta conectada, tirar o projeto também sai dela: pede um segundo toque.
    if (status.signed_in && !removing) {
      setRemoving(true);
      return;
    }
    setRemoving(false);
    if (await run("remote_set_server", { url: "", key: "", pwa: "" })) {
      setUrl("");
      setKey("");
      setPwa("");
      setEditing(false);
    }
  }

  async function copySql(from: number | null) {
    setCopied("");
    try {
      await navigator.clipboard.writeText(await invoke<string>("remote_schema_sql", { from }));
      setCopied("SQL copiado. No painel do Supabase, abra SQL Editor, cole, execute e volte aqui.");
    } catch (e) {
      setProblem(`Não consegui copiar o SQL: ${String(e)}`);
    }
  }

  // Com a conta conectada, vale a versão que o app acompanha; sem ela, só dá para saber se há tabelas.
  const schema = status.signed_in && status.schema.state !== "unknown" ? status.schema : check?.schema;
  const switching = configured && status.signed_in && !!origin(url) && origin(url) !== status.server_url;

  const form = (
    <form className="stack remote-form" onSubmit={save}>
      <label>
        URL do projeto Supabase
        <input
          required
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="https://abcdefgh.supabase.co"
          spellCheck={false}
          autoComplete="off"
        />
      </label>
      <label>
        Chave publishable
        <input
          required
          value={key}
          onChange={(e) => setKey(e.target.value)}
          placeholder="sb_publishable_..."
          spellCheck={false}
          autoComplete="off"
        />
        <span className="muted small">A chave pública do projeto. Nunca use a secreta (sb_secret_...).</span>
      </label>
      <label>
        Endereço da sua PWA (opcional)
        <input
          value={pwa}
          onChange={(e) => setPwa(e.target.value)}
          placeholder="https://sheepdesk.seudominio.com"
          spellCheck={false}
          autoComplete="off"
        />
        <span className="muted small">Só para você achar o endereço aqui depois. Nada é enviado a ele.</span>
      </label>
      {switching && (
        <div className="banner warning small">
          Este é outro projeto. Ao salvar, o app sai da conta atual, para o que o celular estiver rodando e esquece os
          projetos liberados e os avisos do projeto anterior.
        </div>
      )}
      <div className="row end">
        {configured && (
          <>
            <button type="button" className="ghost" disabled={busy} onClick={() => void remove()}>
              {removing ? "Remover e sair da conta?" : "Remover configuração"}
            </button>
            <button type="button" className="ghost" disabled={busy} onClick={() => setEditing(false)}>
              Cancelar
            </button>
          </>
        )}
        <button type="submit" className="primary" disabled={busy}>
          {busy ? "Salvando..." : switching ? "Trocar de projeto" : "Salvar"}
        </button>
      </div>
    </form>
  );

  if (!configured) {
    return (
      <>
        <p className="muted small remote-note">
          O acesso remoto usa um projeto Supabase seu, no plano gratuito ou não, e uma página (PWA) que você mesmo
          publica. Enquanto isto não estiver preenchido, ele fica desligado e nada é enviado. O resto do SheepDesk
          funciona igual.
        </p>
        {status.relogin && (
          <div className="banner warning small">
            Este computador já usava o acesso remoto. Preencha o projeto e entre de novo: se for o mesmo projeto e a mesma
            conta, os projetos liberados voltam como estavam.
          </div>
        )}
        <ol className="remote-steps small">
          <li>
            Crie um projeto em{" "}
            <button type="button" className="link" onClick={() => void openUrl("https://supabase.com/dashboard")}>
              supabase.com
            </button>
            , só para o SheepDesk.
          </li>
          <li>
            Copie o SQL de instalação e rode no SQL Editor do projeto.{" "}
            <button type="button" onClick={() => void copySql(null)}>
              Copiar SQL de instalação
            </button>
          </li>
          <li>Em Authentication, crie o seu usuário e desligue o cadastro público.</li>
          <li>Copie a URL e a chave publishable do projeto para os campos abaixo.</li>
          <li>Publique a sua PWA para usar no celular.</li>
        </ol>
        {copied && <div className="banner success small">{copied}</div>}
        {problem && <div className="banner danger small">{problem}</div>}
        <div className="row">
          <button type="button" className="ghost" onClick={() => void openUrl(GUIDE)}>
            Abrir o guia completo
          </button>
        </div>
        {form}
      </>
    );
  }

  return (
    <div className="card stack">
      <div className="row between">
        <div className="remote-server">
          <strong>Seu projeto Supabase</strong>
          <div className="muted small">{status.server_url}</div>
          {status.pwa_url && (
            <div className="muted small">
              PWA:{" "}
              <button type="button" className="link" onClick={() => void openUrl(status.pwa_url)}>
                {status.pwa_url}
              </button>
            </div>
          )}
        </div>
        {!editing && (
          <button type="button" className="ghost" disabled={busy} onClick={edit}>
            Alterar
          </button>
        )}
      </div>
      {editing ? (
        form
      ) : (
        <>
          {problem && <div className="banner danger small">{problem}</div>}
          {check && !problem && (
            <span className="small">
              Conexão funcionando.
              {schema?.state === "current" && " Banco em dia."}
            </span>
          )}
          {check?.signups && (
            <div className="banner warning small">
              O cadastro público está ligado: qualquer pessoa com o endereço do projeto pode criar uma conta nele. Ela não vê
              os seus dados, mas usa a sua cota. Desligue "Allow new users to sign up" em Authentication, Sign In /
              Providers.
            </div>
          )}
          {check && !check.email_login && (
            <div className="banner warning small">
              O login por e-mail e senha está desligado neste projeto. Ligue o provedor Email em Authentication, Sign In /
              Providers.
            </div>
          )}
          {schema?.state === "missing" && (
            <div className="banner warning small">
              O banco ainda não tem as tabelas do SheepDesk. Copie o SQL de instalação e rode no SQL Editor do Supabase.
            </div>
          )}
          {schema?.state === "outdated" && (
            <div className="banner warning small">
              O banco está na versão {schema.version} e este app usa a {status.schema_required}. Copie o SQL de atualização
              (só com o que falta) e rode no SQL Editor do Supabase.
            </div>
          )}
          {schema?.state === "newer" && (
            <div className="banner warning small">
              O banco está na versão {schema.version}, mais nova que a deste app ({status.schema_required}). Atualize o
              SheepDesk.
            </div>
          )}
          {copied && <div className="banner success small">{copied}</div>}
          <div className="row">
            <button type="button" disabled={testing} onClick={() => void test()}>
              {testing ? "Testando..." : "Testar conexão"}
            </button>
            {schema?.state === "outdated" ? (
              <button type="button" className="primary" onClick={() => void copySql(schema.version)}>
                Copiar SQL de atualização
              </button>
            ) : (
              <button
                type="button"
                className={schema?.state === "missing" ? "primary" : "ghost"}
                onClick={() => void copySql(null)}
              >
                Copiar SQL de instalação
              </button>
            )}
            <button type="button" className="ghost" onClick={() => void openUrl(GUIDE)}>
              Guia
            </button>
          </div>
        </>
      )}
    </div>
  );
}
