// Montagem do Supabase da organização: cada passo é conferido no próprio projeto.
import { openUrl } from "@tauri-apps/plugin-opener";
import { FormEvent, ReactNode, useCallback, useEffect, useState } from "react";
import { IconAlert, IconCheck, IconCopy, IconExternalLink, IconRefresh } from "./Icons";
import { NameField, PasswordField, ServerFields } from "./OrgFields";
import { Checks, OrgStatus, Run, dashboard, orgApi } from "./org";
import { tr } from "./i18n";

type State = "ok" | "missing" | "wait" | "unknown";

function Step({ n, title, state, children }: { n: number; title: string; state: State; children?: ReactNode }) {
  const label = { ok: tr.org.stepOk, missing: tr.org.stepTodo, wait: tr.org.stepWait, unknown: tr.org.stepUnknown }[state];
  return (
    <li className={`org-step is-${state}`}>
      <span className="step-n">{state === "ok" ? <IconCheck size={12} /> : n}</span>
      <div className="stack grow">
        <div className="row between">
          <strong>{title}</strong>
          <span className="small org-step-state">{label}</span>
        </div>
        {state !== "wait" && children}
      </div>
    </li>
  );
}

function Item({ ok, label, why, warn }: { ok: boolean; label: string; why: string; warn?: boolean }) {
  return (
    <li className={ok ? "is-ok" : warn ? "is-warn" : "is-bad"}>
      {ok ? <IconCheck size={14} /> : <IconAlert size={14} />}
      <span>
        {label}
        <span className="muted">{why}</span>
      </span>
    </li>
  );
}

/** `health`: já montada, dentro de Ajustes. Sem o projeto e sem o primeiro administrador. */
export default function OrgSetup({ status, busy, run, health }: { status: OrgStatus; busy: boolean; run: Run; health?: boolean }) {
  const [url, setUrl] = useState(status.server_url);
  const [key, setKey] = useState(status.server_key);
  const [checks, setChecks] = useState<Checks | null>(null);
  const [checking, setChecking] = useState(false);
  const [problem, setProblem] = useState("");
  const [notice, setNotice] = useState<{ step: number; text: string } | null>(null);
  const [orgName, setOrgName] = useState("");
  const [email, setEmail] = useState(status.founder ?? "");
  const [name, setName] = useState("");
  const [password, setPassword] = useState("");
  const [editing, setEditing] = useState(false);
  const configured = !!status.server_url;

  const check = useCallback(async () => {
    setChecking(true);
    setProblem("");
    try {
      setChecks(await orgApi.check());
    } catch (e) {
      setChecks(null);
      setProblem(String(e));
    } finally {
      setChecking(false);
    }
  }, []);

  useEffect(() => {
    setChecks(null);
    setProblem("");
    if (status.server_url) void check();
  }, [status.server_url, status.server_key, check]);

  async function copy(step: number, text: Promise<string>, done: string) {
    setNotice(null);
    try {
      await navigator.clipboard.writeText(await text);
      setNotice({ step, text: done });
    } catch (e) {
      setProblem(tr.org.couldNotCopy(String(e)));
    }
  }

  const schema = checks?.schema;
  const tables = schema?.state === "current" || schema?.state === "newer";
  const signup = !!checks && checks.signups && checks.email_login && !checks.confirm_email;
  const order = (before: boolean, ok: boolean): State => (!before ? "wait" : ok ? "ok" : "missing");
  const hook: State = !tables || !signup ? "wait" : checks?.hook === "on" ? "ok" : checks?.hook === "unknown" ? "unknown" : "missing";
  const ready = hook === "ok" || hook === "unknown";

  const said = (step: number) => notice?.step === step && <div className="banner success small">{notice.text}</div>;
  const go = (page: string) => (
    <button type="button" className="ghost" onClick={() => void openUrl(dashboard(status.server_url, page))}>
      <IconExternalLink size={14} />
      {tr.org.openSupabase}
    </button>
  );
  const again = (
    <button type="button" disabled={checking} onClick={() => void check()}>
      <IconRefresh size={14} />
      {checking ? tr.org.checking : tr.org.checkNow}
    </button>
  );

  return (
    <div className="stack org-setup">
      {problem && (
        <div className="banner danger small" role="alert">
          <span className="grow">{problem}</span>
          {configured && again}
        </div>
      )}
      <ol className="org-steps">
        {!health && (
          <Step n={1} title={tr.org.step1} state={!configured ? "missing" : checks ? "ok" : checking ? "unknown" : "missing"}>
            {checks && !editing ? (
              <div className="row between small">
                <span className="mono muted">{status.server_url}</span>
                <button type="button" className="ghost" disabled={busy} onClick={() => setEditing(true)}>{tr.common.edit}</button>
              </div>
            ) : (<>
            <p className="muted small">{tr.org.step1Text}</p>
            <form
              className="stack remote-form"
              onSubmit={(e: FormEvent) => {
                e.preventDefault();
                void run("org_set_server", { url, key }).then((done) => done && setEditing(false));
              }}
            >
              <ServerFields url={url} setUrl={setUrl} apiKey={key} setKey={setKey} />
              <div className="row end">
                <button type="button" className="ghost" onClick={() => void openUrl("https://supabase.com/dashboard")}>
                  <IconExternalLink size={14} />
                  {tr.org.openSupabase}
                </button>
                <button
                  type="submit"
                  className="primary"
                  disabled={busy || (configured && url.trim() === status.server_url && key.trim() === status.server_key)}
                >
                  {busy ? tr.common.saving : tr.common.save}
                </button>
              </div>
            </form>
            </>)}
          </Step>
        )}

        <Step n={2} title={tr.org.step2} state={order(!!checks, tables)}>
          {schema?.state === "missing" && <p className="small">{tr.org.schemaMissing}</p>}
          {schema?.state === "outdated" && <p className="small">{tr.org.schemaOutdated(schema.version, status.schema_required)}</p>}
          {schema?.state === "newer" && <p className="small">{tr.org.schemaNewer(schema.version, status.schema_required)}</p>}
          {schema?.state === "app_too_old" && <p className="small">{tr.org.schemaTooOld}</p>}
          {schema?.state === "current" && <p className="muted small">{tr.org.schemaCurrent(status.schema_required)}</p>}
          {!tables && schema?.state !== "app_too_old" && (
            <>
              <p className="muted small">{tr.org.step2Text}</p>
              {said(2)}
              <div className="row">
                <button type="button" className="primary" onClick={() => void copy(2, orgApi.schemaSql(), tr.org.sqlCopied)}>
                  <IconCopy size={14} />
                  {tr.org.copySql}
                </button>
                {go("sql/new")}
                {again}
              </div>
            </>
          )}
        </Step>

        <Step n={3} title={tr.org.step3} state={order(tables, signup)}>
          {signup && !checks.anonymous ? (
            <p className="muted small">{tr.org.signupOk}</p>
          ) : (
            <p className="muted small">{tr.org.step3Text}</p>
          )}
          {checks && (!signup || checks.anonymous) && (
            <ul className="org-checks small">
              <Item ok={checks.signups} label={tr.org.allowSignups} why={tr.org.allowSignupsWhy} />
              <Item ok={checks.email_login} label={tr.org.emailOn} why={tr.org.emailOnWhy} />
              <Item ok={!checks.confirm_email} label={tr.org.confirmOff} why={tr.org.confirmOffWhy} />
              <Item ok={!checks.anonymous} warn label={tr.org.anonymousOff} why={tr.org.anonymousOffWhy} />
            </ul>
          )}
          {(!signup || checks?.anonymous) && (
            <div className="row">
              {go("auth/providers")}
              {again}
            </div>
          )}
        </Step>

        <Step n={4} title={tr.org.step4} state={hook}>
          {hook === "ok" ? (
            <p className="muted small">{tr.org.hookOn}</p>
          ) : (
            <>
              <p className="muted small">{tr.org.step4Text}</p>
              <div className="row small">
                <span className="muted">{tr.org.hookFunction}</span>
                <code>{checks?.hook_name}</code>
                <button type="button" className="ghost" onClick={() => void copy(4, Promise.resolve(checks?.hook_name ?? ""), tr.common.copied2)}>
                  <IconCopy size={14} />
                  {tr.common.copy}
                </button>
              </div>
              {said(4)}
              <div className="banner warning small">
                {checks?.hook === "other" ? tr.org.hookOther : checks?.hook === "unknown" ? tr.org.hookUnknown : tr.org.hookOff}
              </div>
              <div className="row">
                {go("auth/hooks")}
                {again}
              </div>
            </>
          )}
        </Step>

        {!health && (
          <Step n={5} title={tr.org.step5} state={ready ? "missing" : "wait"}>
            <p className="muted small">{tr.org.step5Text}</p>
            <form
              className="stack remote-form"
              onSubmit={(e) => {
                e.preventDefault();
                void copy(5, orgApi.founderSql(orgName, email).then(async (sql) => (await run("org_status"), sql)), tr.org.commandCopied);
              }}
            >
              <div className="form-grid">
                <label>
                  {tr.org.orgName}
                  <input required maxLength={80} value={orgName} onChange={(e) => setOrgName(e.target.value)} />
                </label>
                <label>
                  {tr.org.adminEmail}
                  <input required type="email" value={email} onChange={(e) => setEmail(e.target.value)} />
                </label>
              </div>
              <div className="row">
                <button type="submit" className={status.founder ? "" : "primary"}>
                  <IconCopy size={14} />
                  {tr.org.copyCommand}
                </button>
                {go("sql/new")}
              </div>
            </form>
            {said(5)}
            {status.founder && (
              <form
                className="stack remote-form"
                onSubmit={(e) => {
                  e.preventDefault();
                  void run("org_founder_join", { name, password });
                }}
              >
                <div className="muted small">
                  {tr.org.inviteFor} <strong>{status.founder}</strong>
                </div>
                <NameField value={name} onChange={setName} />
                <PasswordField fresh value={password} onChange={setPassword} />
                <div className="row end">
                  <button type="submit" className="primary" disabled={busy}>
                    {busy ? tr.org.joining : tr.org.createAccount}
                  </button>
                </div>
              </form>
            )}
          </Step>
        )}
      </ol>
      {health && (
        <div className="row">
          {again}
          {!tables || (
            <button type="button" className="ghost" onClick={() => void copy(9, orgApi.schemaSql(), tr.org.sqlCopied)}>
              <IconCopy size={14} />
              {tr.org.copySql}
            </button>
          )}
        </div>
      )}
      {said(9)}
    </div>
  );
}
