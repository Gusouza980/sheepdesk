// Tela "Servidores": lista, assistente de cadastro em 4 passos e consulta (logs e status).
import { useEffect, useState } from "react";
import type { Project } from "./api";
import { IconAlert, IconArrowLeft, IconCheck, IconCopy, IconPlus, IconServer, IconShield, IconTrash, IconX } from "./Icons";
import { FirewallNotice, ReachField, ViaBadge } from "./OnlineConnection";
import OnlinePanel, { DisconnectButton, EnvBadge, ErrorBox, ProdBand, dotClass } from "./OnlinePanel";
import {
  linkLabel,
  DEFAULT_MASK,
  ENGINE_LABEL,
  KIND_LABEL,
  ago,
  fileSize,
  hardeningScript,
  serversApi,
  splitError,
  type Environment,
  type DbConfig,
  type DbEngine,
  type DirListing,
  type Identity,
  type LogSource,
  type Scan,
  type Server,
  type ServerInput,
  type SourceKind,
} from "./servers";
import { tr } from "./i18n";

const EMPTY: ServerInput = {
  id: null,
  name: "",
  host: "",
  port: 22,
  user: "sheepdesk-ro",
  key_path: "",
  environment: "producao",
  sources: [],
  log_dirs: [],
  project_dir: "",
  docker_sudo: false,
  code_dirs: [],
  databases: [],
  ai_allowed: false,
  project_ids: [],
  via: "direto",
};

/** Pastas liberadas de cadastros antigos viram pastas de log (uma lista só, sem repetir a pasta). */
function withDirSources(s: Server): LogSource[] {
  const have = new Set(s.sources.filter((x) => x.kind === "dir").map((x) => x.value));
  const legacy = s.log_dirs.filter((d) => !have.has(d)).map((d): LogSource => ({ kind: "dir", value: d, pattern: "" }));
  return [...legacy, ...s.sources];
}

const toInput = (s: Server): ServerInput => ({
  id: s.id,
  name: s.name,
  host: s.host,
  port: s.port,
  user: s.user,
  key_path: s.key_path,
  environment: s.environment,
  sources: withDirSources(s),
  log_dirs: [],
  project_dir: s.project_dir,
  docker_sudo: s.docker_sudo,
  code_dirs: s.code_dirs ?? [],
  databases: s.databases ?? [],
  ai_allowed: s.ai_allowed,
  project_ids: s.project_ids,
  via: s.via ?? "direto",
});

export default function ServersScreen({
  projects,
  servers,
  blocked,
  changed,
  initial = null,
  onInitialOpened,
}: {
  projects: Project[];
  servers: Server[];
  /** O servidor a abrir ao entrar. */
  initial?: number | null;
  onInitialOpened?: () => void;
  blocked: boolean;
  changed: () => void;
}) {
  const [editing, setEditing] = useState<{ server: Server | null; step: number } | null>(null);
  const [open, setOpen] = useState<number | null>(initial);
  useEffect(() => onInitialOpened?.(), [onInitialOpened]);
  const [error, setError] = useState<unknown>(null);
  const opened = servers.find((s) => s.id === open);

  async function remove(s: Server) {
    if (!window.confirm(tr.servers.removeServerConfirmedFingerprintIsAlso(s.name))) return;
    try {
      await serversApi.remove(s.id);
      if (open === s.id) setOpen(null);
      changed();
    } catch (e) {
      setError(e);
    }
  }

  const wizard = editing && (
    <Wizard
      projects={projects}
      initial={editing.server}
      startStep={editing.step}
      close={() => {
        setEditing(null);
        changed();
      }}
      changed={changed}
    />
  );

  if (opened) {
    return (
      <div className="servers">
        <div className="row">
          <button type="button" className="ghost" onClick={() => setOpen(null)}>
            <IconArrowLeft size={14} />
            {tr.common.servers}
          </button>
        </div>
        <OnlinePanel
          servers={[opened]}
          projectId={opened.project_ids.length === 1 ? opened.project_ids[0] : null}
          blocked={blocked}
          changed={changed}
          onEdit={(s) => setEditing({ server: s, step: 2 })}
        />
        {wizard}
      </div>
    );
  }

  return (
    <div className="servers">
      <div className="toolbar-card">
        <span className="grow muted small">
          {tr.servers.serversWhereYourProjectsRunIncluding}
        </span>
        <DisconnectButton blocked={blocked} changed={changed} />
        <button type="button" className="primary" onClick={() => setEditing({ server: null, step: 1 })}>
          <IconPlus size={14} />
          {tr.servers.addServer}
        </button>
      </div>

      {blocked && (
        <div className="banner warning" role="status">
          <span className="grow">
            {tr.servers.connectionsBlockedByDisconnectAllNo}
          </span>
        </div>
      )}
      {error !== null && <ErrorBox error={error} />}

      {!servers.length ? (
        <div className="empty">
          <IconServer size={28} />
          <p>
            <b>{tr.servers.noServersAdded}</b>
          </p>
          <p className="muted small" style={{ maxWidth: 560 }}>
            {tr.servers.addServerWhereProjectRunsTo}
          </p>
          <button type="button" className="primary" onClick={() => setEditing({ server: null, step: 1 })}>
            <IconPlus size={14} />
            {tr.servers.addServer}
          </button>
        </div>
      ) : (
        <div className="cards">
          {servers.map((s) => {
            const names = projects.filter((p) => s.project_ids.includes(p.id)).map((p) => p.name);
            const state = blocked ? tr.common.blocked : s.link.state !== "desconectado" ? linkLabel(s.link.state) : s.link.ended === "queda" ? tr.servers.theConnectionDropped : s.last_error ? tr.servers.failed : tr.servers.disconnected;
            return (
              <div key={s.id} className={"card server-card " + s.environment}>
                <div className="row">
                  <span className={"dot " + dotClass(s, blocked)} title={state} />
                  <span className="card-title grow ellipsis">{s.name}</span>
                  <EnvBadge environment={s.environment} />
                </div>
                <ViaBadge via={s.via} />
                <code className="mono small muted">
                  {s.user}@{s.host}
                  {s.port !== 22 ? `:${s.port}` : ""}
                </code>
                <div className="small muted">
                  {tr.servers.lastConnection(state, ago(s.last_connected))}
                  {!s.fingerprints.length && <span className="warn-text"> {tr.servers.fingerprintNotConfirmed}</span>}
                </div>
                {s.last_error && !s.connected && <div className="danger-text small ellipsis" title={splitError(s.last_error).message}>{splitError(s.last_error).message}</div>}
                <div className="chips row small">
                  {names.length ? names.map((n) => <span key={n} className="chip">{n}</span>) : <span className="muted">{tr.servers.noLinkedProject}</span>}
                </div>
                <div className="card-foot">
                  <button type="button" className="primary" onClick={() => setOpen(s.id)}>
                    {tr.servers.logsAndStatus}
                  </button>
                  <button type="button" onClick={() => setEditing({ server: s, step: 1 })}>
                    {tr.common.edit}
                  </button>
                  <span className="grow" />
                  <button type="button" className="ghost" aria-label={tr.servers.remove(s.name)} title={tr.common.remove} onClick={() => void remove(s)}>
                    <IconTrash size={14} />
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}
      {wizard}
    </div>
  );
}

const steps = () => [tr.servers.connection, tr.servers.testAndConfirm, tr.servers.whatToAllow, tr.servers.securityAndAi];

function Wizard({
  projects,
  initial,
  startStep,
  close,
  changed,
}: {
  projects: Project[];
  initial: Server | null;
  startStep: number;
  close: () => void;
  changed: () => void;
}) {
  const [form, setForm] = useState<ServerInput>(initial ? toInput(initial) : EMPTY);
  const [saved, setSaved] = useState<Server | null>(initial);
  const [step, setStep] = useState(initial ? startStep : 1);
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  /** Senhas digitadas (por posição do banco na lista): vão direto ao cofre depois de salvar. */
  const [passwords, setPasswords] = useState<Record<number, string>>({});
  const createdHere = !initial;
  const set = <K extends keyof ServerInput>(key: K, value: ServerInput[K]) => setForm((f) => ({ ...f, [key]: value }));

  async function persist(): Promise<Server | null> {
    setBusy(true);
    setError(null);
    try {
      let s = await serversApi.save({ ...form, id: saved?.id ?? null });
      const pending = Object.entries(passwords).filter(([, pw]) => pw);
      for (const [index, pw] of pending) {
        const dbId = s.databases[Number(index)]?.id;
        if (dbId) await serversApi.dbSetPassword(s.id, dbId, pw);
      }
      if (pending.length) {
        setPasswords({});
        s = (await serversApi.list()).servers.find((x) => x.id === s.id) ?? s;
      }
      setSaved(s);
      setForm(toInput(s));
      changed();
      return s;
    } catch (e) {
      setError(e);
      return null;
    } finally {
      setBusy(false);
    }
  }

  async function next() {
    if (await persist()) setStep((s) => Math.min(4, s + 1));
  }

  async function cancel() {
    // Cadastro novo abandonado no meio: não fica um servidor pela metade na lista.
    if (createdHere && saved && step < 4) {
      await serversApi.remove(saved.id).catch(() => {});
    }
    close();
  }

  return (
    <div className="overlay" role="dialog" aria-modal="true" aria-label={tr.common.server}>
      <div className="modal wide wizard">
        <ProdBand server={{ name: form.name || tr.servers.newServer, environment: form.environment }} />
        <div className="row">
          <h2 className="grow">{initial ? tr.servers.edit(initial.name) : tr.servers.addServer}</h2>
          <button type="button" className="ghost" aria-label={tr.common.close} onClick={() => void cancel()}>
            <IconX size={15} />
          </button>
        </div>
        <ol className="wizard-steps">
          {steps().map((label, i) => (
            <li key={label} className={step === i + 1 ? "active" : step > i + 1 ? "done" : ""}>
              <button type="button" disabled={!saved || busy} onClick={() => setStep(i + 1)}>
                <span className="step-n">{step > i + 1 ? <IconCheck size={12} /> : i + 1}</span>
                {label}
              </button>
            </li>
          ))}
        </ol>

        {error !== null && <ErrorBox error={error} />}

        {step === 1 && <StepConnection form={form} set={set} />}
        {step === 2 && saved && <StepTest server={saved} onServer={(s) => (setSaved(s), changed())} />}
        {step === 3 && <StepAllow form={form} set={set} projects={projects} server={saved} passwords={passwords} setPasswords={setPasswords} onServer={(x) => (setSaved(x), changed())} />}
        {step === 4 && <StepSecurity form={form} set={set} />}

        <div className="row wizard-foot">
          <button type="button" className="ghost" onClick={() => void cancel()}>
            {initial || step === 4 ? tr.common.close : tr.common.cancel}
          </button>
          <span className="grow" />
          {step > 1 && (
            <button type="button" disabled={busy} onClick={() => setStep((s) => s - 1)}>
              {tr.common.back}
            </button>
          )}
          {step < 4 ? (
            <button type="button" className="primary" disabled={busy} onClick={() => void next()}>
              {busy ? tr.common.saving : tr.servers.next}
            </button>
          ) : (
            <button
              type="button"
              className="primary"
              disabled={busy}
              onClick={async () => {
                if (await persist()) close();
              }}
            >
              {busy ? tr.common.saving : tr.servers.saveServer}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

type SetField = <K extends keyof ServerInput>(key: K, value: ServerInput[K]) => void;

function StepConnection({ form, set }: { form: ServerInput; set: SetField }) {
  const envs: { id: Environment; label: string }[] = [
    { id: "producao", label: tr.servers.production },
    { id: "homologacao", label: tr.servers.staging },
    { id: "teste", label: tr.servers.test },
  ];
  return (
    <div className="form-grid">
      <label className="span-2">
        {tr.common.name}
        <input value={form.name} placeholder={tr.servers.eGStoreProduction} onChange={(e) => set("name", e.target.value)} />
      </label>
      <div className="span-2 field">
        <span className="field-label">{tr.common.environment2}</span>
        <div className="segmented env-pick" role="radiogroup" aria-label={tr.common.environment2}>
          {envs.map((e) => (
            <button
              key={e.id}
              type="button"
              role="radio"
              aria-checked={form.environment === e.id}
              className={(form.environment === e.id ? "active " : "") + e.id}
              onClick={() => set("environment", e.id)}
            >
              {e.label}
            </button>
          ))}
        </div>
      </div>
      <label>
        {tr.servers.addressHostOrIp}
        <input value={form.host} placeholder={tr.servers.appExampleCom} autoCapitalize="off" spellCheck={false} onChange={(e) => set("host", e.target.value)} />
      </label>
      <label>
        {tr.common.port2}
        <input type="number" min={1} max={65535} value={form.port} onChange={(e) => set("port", Number(e.target.value) || 0)} />
      </label>
      <ReachField form={form} set={set} />
      <label>
        {tr.common.user}
        <input value={form.user} placeholder="sheepdesk-ro" autoCapitalize="off" spellCheck={false} onChange={(e) => set("user", e.target.value)} />
      </label>
      <label>
        {tr.servers.keyPathOptional}
        <input
          value={form.key_path}
          placeholder={tr.servers.emptyUsesSshAgent}
          spellCheck={false}
          onChange={(e) => set("key_path", e.target.value)}
        />
      </label>
      <p className="span-2 muted small">
        {tr.servers.sheepdeskUsesSystemsSshWithYour}
      </p>
    </div>
  );
}

function StepTest({ server, onServer }: { server: Server; onServer: (s: Server) => void }) {
  const [scan, setScan] = useState<Scan | null>(null);
  const [identity, setIdentity] = useState<Identity | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState("");

  async function step<T>(label: string, work: () => Promise<T>): Promise<T | null> {
    setBusy(label);
    setError(null);
    try {
      return await work();
    } catch (e) {
      setError(e);
      return null;
    } finally {
      setBusy("");
    }
  }

  const confirmed = server.fingerprints.length > 0;

  /** Uma conexão sem login. Outro tipo de chave só quando o usuário pede. */
  async function readKey(kind: string | null = null) {
    setIdentity(null);
    setScan(await step(tr.servers.readingTheFingerprint, () => serversApi.scan(server.id, kind)));
  }

  /** Abre a conexão única (se ainda não estiver aberta) e confere o usuário por ela. */
  async function login() {
    setIdentity(null);
    const result = await step(tr.common.connecting, async () => {
      onServer(await serversApi.connect(server.id));
      return serversApi.test(server.id);
    });
    if (result) {
      setIdentity(result.identity);
      onServer(result.server);
    }
  }

  async function trust() {
    if (!scan) return;
    const s = await step(tr.servers.saving, () => serversApi.trust(server.id, scan.keys.map((k) => k.fingerprint)));
    if (s) {
      onServer(s);
      setScan({ ...scan, status: "igual" });
      await login();
    }
  }

  async function forget() {
    if (
      !window.confirm(
        tr.servers.forgetThisServersConfirmedKeyOnly,
      )
    )
      return;
    const s = await step(tr.servers.forgetting, () => serversApi.forgetKey(server.id));
    if (s) {
      onServer(s);
      setScan(null);
    }
  }

  return (
    <div className="stack">
      <p className="muted small">
        {tr.servers.testAsksForServersPublicKey}
      </p>
      <FirewallNotice via={server.via} />
      {server.fingerprints.length > 0 && !scan && (
        <div className="banner success">
          <IconShield size={16} />
          <div className="grow small">
            {tr.servers.fingerprintAlreadyConfirmed}
            {server.fingerprints.map((f) => (
              <div key={f} className="mono">
                {f}
              </div>
            ))}
          </div>
        </div>
      )}
      <div className="row">
        <button type="button" className="primary" disabled={!!busy} onClick={() => void (confirmed ? login() : readKey())}>
          {busy || (confirmed ? (server.connected ? tr.servers.testOverOpenConnection : tr.servers.connectAndTest) : tr.servers.testConnectionReadFingerprint)}
        </button>
        {confirmed && (
          <button type="button" className="ghost" disabled={!!busy} title={tr.servers.connectionWithoutLoginJustToCompare} onClick={() => void readKey()}>
            {tr.servers.compareFingerprint}
          </button>
        )}
        {confirmed && (
          <button type="button" className="ghost" disabled={!!busy} onClick={() => void forget()}>
            {tr.servers.forgetTheSavedKey}
          </button>
        )}
      </div>

      {error !== null && <ErrorBox error={error} />}

      {scan?.status === "novo" && (
        <div className="fingerprint-box">
          <b>{tr.servers.firstConnectionToThisIsServers(server.host)}</b>
          {scan.keys.map((k) => (
            <div key={k.fingerprint} className="row small">
              <span className="tag">{k.kind}</span>
              <code className="mono fingerprint">{k.fingerprint}</code>
            </div>
          ))}
          <p className="small muted">{tr.servers.ifItDoesNotMatchServers}</p>
          <div className="row">
            <button type="button" className="primary" disabled={!!busy} onClick={() => void trust()}>
              <IconCheck size={14} />
              {tr.servers.itMatchesTrustAndConnect}
            </button>
            <button type="button" className="ghost" onClick={() => setScan(null)}>
              {tr.servers.itDoesNotMatch}
            </button>
          </div>
        </div>
      )}

      {scan?.status === "igual" && !identity && !busy && error === null && (
        <div className="banner success" role="status">
          <IconCheck size={16} /> {tr.servers.serversFingerprintIsSameOneYou}
        </div>
      )}

      {scan?.status === "sem_tipo" && (
        <div className="banner warning" role="status">
          <IconAlert size={16} />
          <span className="grow">
            {tr.servers.serverRespondedButItHasNo(scan.kind)}
          </span>
          {["ecdsa", "rsa"].filter((k) => k !== scan.kind).map((k) => (
            <button key={k} type="button" disabled={!!busy} onClick={() => void readKey(k)}>
              {tr.servers.read(k.toUpperCase())}
            </button>
          ))}
        </div>
      )}

      {scan?.status === "mudou" && (
        <div className="banner danger" role="alert">
          <IconShield size={17} />
          <div className="grow">
            {tr.servers.serverKeyHasChangedServerShowed}
            {scan.keys.map((k) => (
              <div key={k.fingerprint} className="mono small">
                {tr.servers.now(k.kind, k.fingerprint)}
              </div>
            ))}
          </div>
        </div>
      )}

      {identity && (
        <div className={"banner " + (identity.warnings.length ? "warning" : "success")} role="status">
          {identity.warnings.length ? <IconAlert size={16} /> : <IconCheck size={16} />}
          <div className="grow">
            {tr.servers.connectedAs(identity.user)}
            {identity.groups.length > 0 && <span className="muted small"> {tr.servers.groups(identity.groups.join(", "))}</span>}
            {identity.warnings.map((w) => (
              <div key={w} className="small row">
                <IconAlert size={13} /> {w}
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

const SOURCE_HINT: Record<SourceKind, string> = {
  get container() { return tr.servers.containerNameEGStoreWeb; },
  get compose() { return tr.servers.composeProjectNameEGStore; },
  get unit() { return tr.servers.systemdUnitEGNginxService; },
  file: "/caminho/completo/do/arquivo.log",
  dir: "/srv/loja/storage/logs",
};

const OTHER_KINDS: SourceKind[] = ["container", "compose", "unit", "file"];

/** Uma pasta de log no cadastro: caminho, padrão opcional e "Testar pasta". */
function DirRow({
  source,
  server,
  onChange,
  onRemove,
}: {
  source: LogSource;
  server: Server | null;
  onChange: (s: LogSource) => void;
  onRemove: () => void;
}) {
  const [result, setResult] = useState<DirListing | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const trusted = !!server && server.fingerprints.length > 0 && server.connected;

  async function test() {
    if (!server) return;
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      setResult(await serversApi.listDir(server.id, source.value, source.pattern ?? ""));
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  }

  const edit = (patch: Partial<LogSource>) => {
    setResult(null);
    setError(null);
    onChange({ ...source, ...patch });
  };

  return (
    <div className="dir-row">
      <div className="row">
        <input
          className="grow mono"
          aria-label={tr.servers.logFolder}
          value={source.value}
          placeholder={SOURCE_HINT.dir}
          spellCheck={false}
          onChange={(e) => edit({ value: e.target.value })}
        />
        <input
          className="mono dir-pattern"
          aria-label={tr.servers.namePatternOptional}
          value={source.pattern ?? ""}
          placeholder={tr.servers.eGLaravelLogOptional}
          title={tr.servers.optionalOnlyFilesWithThisName}
          spellCheck={false}
          onChange={(e) => edit({ pattern: e.target.value })}
        />
        <button
          type="button"
          disabled={busy || !trusted || !source.value.trim()}
          title={trusted ? tr.servers.listsFoldersLogFilesOnServer : tr.servers.confirmFingerprintAndConnectInStep}
          onClick={() => void test()}
        >
          {busy ? tr.common.testing : tr.servers.testFolder}
        </button>
        <button type="button" className="ghost" aria-label={tr.servers.removeFolder} onClick={onRemove}>
          <IconTrash size={14} />
        </button>
      </div>
      {error !== null && <ErrorBox error={error} />}
      {result && (
        <div className={"banner " + (result.files.length ? "success" : "warning") + " dir-result"} role="status">
          {result.files.length ? <IconCheck size={15} /> : <IconAlert size={15} />}
          <div className="grow small">
            {result.files.length ? (
              <>
                {tr.servers.logFilesFoundMostRecent(result.total)}
                <ul className="dir-files">
                  {result.files.slice(0, 3).map((f) => (
                    <li key={f.name}>
                      <code className="mono">{f.name}</code> · {fileSize(f.size)} · {ago(f.modified)}
                      {f.compressed && tr.common.compressedNotRead}
                    </li>
                  ))}
                </ul>
              </>
            ) : (
              <b>{tr.servers.folderExistsButItHasNo}</b>
            )}
            {result.note && <div className="muted">{result.note}</div>}
            {result.ignored > 0 && <div className="muted">{tr.servers.filesIgnoredHiddenSecretOrNot(result.ignored)}</div>}
          </div>
        </div>
      )}
    </div>
  );
}

function StepAllow({
  form,
  set,
  projects,
  server,
  passwords,
  setPasswords,
  onServer,
}: {
  form: ServerInput;
  set: SetField;
  projects: Project[];
  server: Server | null;
  passwords: Record<number, string>;
  setPasswords: (p: Record<number, string>) => void;
  onServer: (s: Server) => void;
}) {
  const [copied, setCopied] = useState(false);
  const script = hardeningScript(form);
  const usesDocker = form.sources.some((s) => s.kind === "container" || s.kind === "compose");
  const indexed = form.sources.map((s, i) => ({ s, i }));
  const dirs = indexed.filter((x) => x.s.kind === "dir");
  const others = indexed.filter((x) => x.s.kind !== "dir");
  return (
    <div className="stack">
      <section className="wizard-section">
        <h3>{tr.servers.logFolders}</h3>
        <p className="muted small">
          {tr.servers.addFolderWhereProjectWritesIts}
        </p>
        {dirs.map(({ s, i }) => (
          <DirRow
            key={i}
            source={s}
            server={server}
            onChange={(next) => set("sources", form.sources.map((x, j) => (j === i ? next : x)))}
            onRemove={() => set("sources", form.sources.filter((_, j) => j !== i))}
          />
        ))}
        <button type="button" className="dashed" onClick={() => set("sources", [...form.sources, { kind: "dir", value: "", pattern: "" }])}>
          <IconPlus size={13} />
          {tr.servers.addLogFolder}
        </button>
      </section>

      <section className="wizard-section">
        <h3>{tr.servers.otherLogSources}</h3>
        <p className="muted small">{tr.servers.containersComposeProjectsSystemdServicesOr}</p>
        {others.map(({ s, i }) => (
          <div key={i} className="row">
            <select
              aria-label={tr.servers.sourceType}
              value={s.kind}
              onChange={(e) => set("sources", form.sources.map((x, j) => (j === i ? { ...x, kind: e.target.value as SourceKind } : x)))}
            >
              {OTHER_KINDS.map((k) => (
                <option key={k} value={k}>
                  {KIND_LABEL[k]}
                </option>
              ))}
            </select>
            <input
              className="grow mono"
              aria-label={tr.servers.source}
              value={s.value}
              placeholder={SOURCE_HINT[s.kind]}
              spellCheck={false}
              onChange={(e) => set("sources", form.sources.map((x, j) => (j === i ? { ...x, value: e.target.value } : x)))}
            />
            <button type="button" className="ghost" aria-label={tr.servers.removeSource} onClick={() => set("sources", form.sources.filter((_, j) => j !== i))}>
              <IconTrash size={14} />
            </button>
          </div>
        ))}
        <button type="button" className="dashed" onClick={() => set("sources", [...form.sources, { kind: "container", value: "" }])}>
          <IconPlus size={13} />
          {tr.servers.addAnotherSource}
        </button>
        {usesDocker && (
          <label className="check small">
            <input type="checkbox" checked={form.docker_sudo} onChange={(e) => set("docker_sudo", e.target.checked)} />
            {tr.servers.dockerViaSudoSudoersRuleOnly}
          </label>
        )}
      </section>

      <section className="wizard-section">
        <h3>{tr.servers.projectFolderOnServer}</h3>
        <label>
          {tr.servers.usedToReadDeployedCommitGit}
          <input className="mono" value={form.project_dir} placeholder={tr.servers.srvStoreOptional} spellCheck={false} onChange={(e) => set("project_dir", e.target.value)} />
        </label>
        <p className="muted small">{tr.servers.projectFolderAlsoBecomesReadableIn}</p>
      </section>

      <section className="wizard-section">
        <h3>{tr.servers.codeFoldersOptional}</h3>
        <p className="muted small">
          {tr.servers.otherFoldersFilesTabCanRead}
        </p>
        {form.code_dirs.map((d, i) => (
          <div key={i} className="row">
            <input
              className="grow mono"
              aria-label={tr.servers.codeFolder}
              value={d}
              placeholder={tr.servers.srvStoreApp}
              spellCheck={false}
              onChange={(e) => set("code_dirs", form.code_dirs.map((x, j) => (j === i ? e.target.value : x)))}
            />
            <button type="button" className="ghost" aria-label={tr.servers.removeCodeFolder} onClick={() => set("code_dirs", form.code_dirs.filter((_, j) => j !== i))}>
              <IconTrash size={14} />
            </button>
          </div>
        ))}
        <button type="button" className="dashed" onClick={() => set("code_dirs", [...form.code_dirs, ""])}>
          <IconPlus size={13} />
          {tr.servers.addCodeFolder}
        </button>
      </section>

      <DbSection form={form} set={set} server={server} passwords={passwords} setPasswords={setPasswords} onServer={onServer} />

      <section className="wizard-section">
        <h3>{tr.servers.linkedProjects}</h3>
        <p className="muted small">{tr.servers.linkedProjectGetsOnlineTabIt}</p>
        <div className="chips row">
          {projects.map((p) => (
            <label key={p.id} className="check small project-check">
              <input
                type="checkbox"
                checked={form.project_ids.includes(p.id)}
                onChange={(e) => set("project_ids", e.target.checked ? [...form.project_ids, p.id] : form.project_ids.filter((x) => x !== p.id))}
              />
              {p.name}
            </label>
          ))}
          {!projects.length && <span className="muted small">{tr.common.noProjectsAdded2}</span>}
        </div>
      </section>

      <section className="wizard-section">
        <div className="row">
          <h3 className="grow">{tr.servers.readOnlyUserScript}</h3>
          <button
            type="button"
            onClick={() => {
              void navigator.clipboard.writeText(script);
              setCopied(true);
              window.setTimeout(() => setCopied(false), 1500);
            }}
          >
            {copied ? <IconCheck size={13} /> : <IconCopy size={13} />}
            {copied ? tr.common.copied : tr.servers.copyScript}
          </button>
        </div>
        <p className="muted small">
          {tr.servers.forYouToRunOnServer}
        </p>
        <pre className="script mono">{script}</pre>
      </section>
    </div>
  );
}

const NEW_DB: DbConfig = {
  id: "",
  label: "",
  engine: "postgres",
  host: "127.0.0.1",
  port: 5432,
  database: "",
  user: "sheepdesk_ro",
  mask_columns: DEFAULT_MASK,
  mask_emails: true,
};

/** Texto livre enquanto digita; vira lista ao sair do campo. */
function MaskField({ value, onChange }: { value: string[]; onChange: (v: string[]) => void }) {
  const [text, setText] = useState(value.join(", "));
  return (
    <textarea
      className="mono"
      aria-label={tr.servers.maskedColumns}
      rows={2}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={() => onChange(text.split(",").map((x) => x.trim()).filter(Boolean))}
    />
  );
}

function DbSection({
  form,
  set,
  server,
  passwords,
  setPasswords,
  onServer,
}: {
  form: ServerInput;
  set: SetField;
  server: Server | null;
  passwords: Record<number, string>;
  setPasswords: (p: Record<number, string>) => void;
  onServer: (s: Server) => void;
}) {
  const [error, setError] = useState<unknown>(null);
  const change = (i: number, patch: Partial<DbConfig>) => set("databases", form.databases.map((d, j) => (j === i ? { ...d, ...patch } : d)));
  async function clear(dbId: string) {
    if (!server) return;
    try {
      await serversApi.dbClearPassword(server.id, dbId);
      const fresh = (await serversApi.list()).servers.find((x) => x.id === server.id);
      if (fresh) onServer(fresh);
      setError(null);
    } catch (e) {
      setError(e);
    }
  }
  return (
    <section className="wizard-section">
      <h3>{tr.servers.databaseReadOnly}</h3>
      <p className="muted small">
        {tr.servers.sheepdeskRunsDatabaseClientPsqlOr}
      </p>
      <p className="small warn-text">
        {tr.servers.recommendedReadOnlyDatabaseUserPostgres}
      </p>
      {error !== null && <ErrorBox error={error} />}
      {form.databases.map((d, i) => {
        const stored = !!d.id && !!server?.db_passwords?.includes(d.id);
        return (
          <div key={i} className="db-card">
            <div className="db-row">
              <label className="field">
                <span className="field-label">{tr.common.type}</span>
                <select
                  aria-label={tr.servers.databaseType}
                  value={d.engine}
                  onChange={(e) => {
                    const engine = e.target.value as DbEngine;
                    change(i, { engine, port: engine === "postgres" ? 5432 : 3306 });
                  }}
                >
                  {(Object.keys(ENGINE_LABEL) as DbEngine[]).map((k) => (
                    <option key={k} value={k}>
                      {ENGINE_LABEL[k]}
                    </option>
                  ))}
                </select>
              </label>
              <label className="field">
                <span className="field-label">{tr.servers.addressOnTheServer}</span>
                <input className="mono" aria-label={tr.servers.databaseAddress} value={d.host} spellCheck={false} onChange={(e) => change(i, { host: e.target.value })} />
              </label>
              <label className="field">
                <span className="field-label">{tr.common.port2}</span>
                <input className="mono" aria-label={tr.servers.databasePort} type="number" value={d.port} onChange={(e) => change(i, { port: Number(e.target.value) || 0 })} />
              </label>
              <label className="field">
                <span className="field-label">{tr.servers.databaseName}</span>
                <input className="mono" aria-label={tr.servers.databaseName} value={d.database} placeholder={tr.servers.store} spellCheck={false} onChange={(e) => change(i, { database: e.target.value })} />
              </label>
              <label className="field">
                <span className="field-label">{tr.servers.databaseUser}</span>
                <input className="mono" aria-label={tr.servers.databaseUser} value={d.user} spellCheck={false} onChange={(e) => change(i, { user: e.target.value })} />
              </label>
              <button type="button" className="ghost" aria-label={tr.servers.removeDatabase} onClick={() => set("databases", form.databases.filter((_, j) => j !== i))}>
                <IconTrash size={14} />
              </button>
            </div>
            <div className="row">
              <label className="field grow">
                <span className="field-label">{tr.servers.passwordGoesToSystemKeychainWhen}</span>
                <input
                  type="password"
                  aria-label={tr.servers.databasePassword}
                  autoComplete="new-password"
                  value={passwords[i] ?? ""}
                  placeholder={stored ? tr.servers.storedInKeychainTypeToReplace : tr.servers.databaseUsersPassword}
                  onChange={(e) => setPasswords({ ...passwords, [i]: e.target.value })}
                />
              </label>
              {stored && (
                <span className="status-badge on">
                  <IconShield size={11} /> {tr.servers.passwordInTheKeychain}
                </span>
              )}
              {stored && (
                <button type="button" className="ghost" onClick={() => void clear(d.id)}>
                  {tr.servers.deletePassword}
                </button>
              )}
            </div>
            <label className="field">
              <span className="field-label">{tr.servers.maskedColumnsNamesOrPartsOf}</span>
              <MaskField value={d.mask_columns} onChange={(mask_columns) => change(i, { mask_columns })} />
            </label>
            <label className="check small">
              <input type="checkbox" checked={d.mask_emails} onChange={(e) => change(i, { mask_emails: e.target.checked })} />
              {tr.servers.maskEmailsEmailColumnsAndAddresses}
            </label>
          </div>
        );
      })}
      {form.databases.length < 5 && (
        <button type="button" className="dashed" onClick={() => set("databases", [...form.databases, { ...NEW_DB }])}>
          <IconPlus size={13} />
          {tr.servers.addDatabase}
        </button>
      )}
    </section>
  );
}

function StepSecurity({ form, set }: { form: ServerInput; set: SetField }) {
  return (
    <div className="stack">
      <section className="wizard-section">
        <h3>{tr.servers.whatSheepdeskDoesOnThisServer}</h3>
        <ul className="small security-list">
          <li>{tr.servers.onlyFixedReadOperationsLogsDocker}</li>
          <li>{tr.servers.noFreeFormCommandsNothingWritten}</li>
          <li>{tr.servers.sshWithoutTtyWithoutForwardingYour}</li>
          <li>{tr.servers.passwordsTokensAndKeysThatAppear}</li>
          <li>{tr.servers.everyQueryIsRecordedInAudit}</li>
          <li>{tr.servers.disconnectAllClosesConnectionsAndBlocks}</li>
        </ul>
      </section>
      <section className={"wizard-section ai-box" + (form.ai_allowed ? " on" : "")}>
        <label className="check">
          <input type="checkbox" checked={form.ai_allowed} onChange={(e) => set("ai_allowed", e.target.checked)} />
          <b>{tr.servers.allowAiToSeeThisServers}</b>
        </label>
        <p className="small">
          {tr.servers.offByDefaultWhenOnInvestigate}
          {form.environment === "producao" && tr.servers.inProductionThisMeansSendingProduction}
        </p>
        <p className="small muted">
          {tr.servers.aiDoesNotReceiveYourSsh}
        </p>
      </section>
    </div>
  );
}
