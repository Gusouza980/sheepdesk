import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { FormEvent, useEffect, useState } from "react";
import { language, tr } from "./i18n";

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

const guide = () => `https://github.com/Gusouza980/sheepdesk/blob/main/docs/${language() === "en" ? "remote-access" : "acesso-remoto"}.md`;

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
      setCopied(tr.remote.sqlCopiedInSupabaseDashboardOpen);
    } catch (e) {
      setProblem(tr.remote.couldNotCopySql(String(e)));
    }
  }

  // Com a conta conectada, vale a versão que o app acompanha; sem ela, só dá para saber se há tabelas.
  const schema = status.signed_in && status.schema.state !== "unknown" ? status.schema : check?.schema;
  const switching = configured && status.signed_in && !!origin(url) && origin(url) !== status.server_url;

  const form = (
    <form className="stack remote-form" onSubmit={save}>
      <label>
        {tr.remote.supabaseProjectUrl}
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
        {tr.remote.publishableKey}
        <input
          required
          value={key}
          onChange={(e) => setKey(e.target.value)}
          placeholder="sb_publishable_..."
          spellCheck={false}
          autoComplete="off"
        />
        <span className="muted small">{tr.remote.projectsPublicKeyNeverUseSecret}</span>
      </label>
      <label>
        {tr.remote.yourPwaAddressOptional}
        <input
          value={pwa}
          onChange={(e) => setPwa(e.target.value)}
          placeholder={tr.remote.httpsSheepdeskYourdomainCom}
          spellCheck={false}
          autoComplete="off"
        />
        <span className="muted small">{tr.remote.justSoYouCanFindAddress}</span>
      </label>
      {switching && (
        <div className="banner warning small">
          {tr.remote.thisIsDifferentProjectWhenYou}
        </div>
      )}
      <div className="row end">
        {configured && (
          <>
            <button type="button" className="ghost" disabled={busy} onClick={() => void remove()}>
              {removing ? tr.remote.removeAndSignOut : tr.remote.removeSetup}
            </button>
            <button type="button" className="ghost" disabled={busy} onClick={() => setEditing(false)}>
              {tr.common.cancel}
            </button>
          </>
        )}
        <button type="submit" className="primary" disabled={busy}>
          {busy ? tr.common.saving : switching ? tr.remote.switchProject : tr.common.save}
        </button>
      </div>
    </form>
  );

  if (!configured) {
    return (
      <>
        <p className="muted small remote-note">
          {tr.remote.remoteAccessUsesYourOwnSupabase}
        </p>
        {status.relogin && (
          <div className="banner warning small">
            {tr.remote.thisComputerAlreadyUsedRemoteAccess}
          </div>
        )}
        <ol className="remote-steps small">
          <li>
            {tr.remote.createAProjectAt}{" "}
            <button type="button" className="link" onClick={() => void openUrl("https://supabase.com/dashboard")}>
              supabase.com
            </button>
            {tr.remote.justForSheepdesk}
          </li>
          <li>
            {tr.remote.copySetupSqlAndRunIt}{" "}
            <button type="button" onClick={() => void copySql(null)}>
              {tr.remote.copySetupSql}
            </button>
          </li>
          <li>{tr.remote.inAuthenticationCreateYourUserAnd}</li>
          <li>{tr.remote.copyProjectUrlAndPublishableKey}</li>
          <li>{tr.remote.publishYourPwaToUseIt}</li>
        </ol>
        {copied && <div className="banner success small">{copied}</div>}
        {problem && <div className="banner danger small">{problem}</div>}
        <div className="row">
          <button type="button" className="ghost" onClick={() => void openUrl(guide())}>
            {tr.remote.openTheFullGuide}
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
          <strong>{tr.remote.yourSupabaseProject}</strong>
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
            {tr.remote.change}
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
              {tr.remote.connectionWorking}
              {schema?.state === "current" && tr.remote.databaseUpToDate}
            </span>
          )}
          {check?.signups && (
            <div className="banner warning small">
              {tr.remote.publicSignUpIsOnAnyone}
            </div>
          )}
          {check && !check.email_login && (
            <div className="banner warning small">
              {tr.remote.emailAndPasswordSignInIs}
            </div>
          )}
          {schema?.state === "missing" && (
            <div className="banner warning small">
              {tr.remote.databaseDoesNotHaveSheepdeskTables}
            </div>
          )}
          {schema?.state === "outdated" && (
            <div className="banner warning small">
              {tr.remote.databaseIsOnVersionAndThis(schema.version, status.schema_required)}
            </div>
          )}
          {schema?.state === "newer" && (
            <div className="banner warning small">
              {tr.remote.databaseIsOnVersionNewerThan(schema.version, status.schema_required)}
            </div>
          )}
          {copied && <div className="banner success small">{copied}</div>}
          <div className="row">
            <button type="button" disabled={testing} onClick={() => void test()}>
              {testing ? tr.common.testing : tr.common.testConnection}
            </button>
            {schema?.state === "outdated" ? (
              <button type="button" className="primary" onClick={() => void copySql(schema.version)}>
                {tr.remote.copyUpdateSql}
              </button>
            ) : (
              <button
                type="button"
                className={schema?.state === "missing" ? "primary" : "ghost"}
                onClick={() => void copySql(null)}
              >
                {tr.remote.copySetupSql}
              </button>
            )}
            <button type="button" className="ghost" onClick={() => void openUrl(guide())}>
              {tr.remote.guide}
            </button>
          </div>
        </>
      )}
    </div>
  );
}
