// Servidor online: logs e status, só leitura. Usado na aba "Online" do projeto e na tela Servidores.
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { IconAlert, IconCheck, IconCopy, IconPause, IconPlay, IconRefresh, IconServer, IconShield, IconUnplug } from "./Icons";
import { Marked, parseLine, type Line } from "./Logs";
import { CommitDetails } from "./OnlineCommit";
import { ConnectBar, ViaBadge } from "./OnlineConnection";
import {
  linkLabel,
  ENV_LABEL,
  KIND_LABEL,
  ago,
  bytes,
  fileSize,
  serversApi,
  splitError,
  type LogsView,
  type Server,
  type StatusView,
} from "./servers";
import { locale, tr } from "./i18n";

/** Faixa fixa em toda tela ligada a um servidor de produção. */
export function ProdBand({ server }: { server: Pick<Server, "name" | "environment"> }) {
  if (server.environment !== "producao") return null;
  return (
    <div className="prod-band" role="note">
      <IconShield size={15} />
      <b>{tr.common.production}</b>
      <span className="grow">{tr.online.readOnlyNothingIsChangedOn(server.name)}</span>
    </div>
  );
}

export function EnvBadge({ environment }: { environment: Server["environment"] }) {
  return <span className={"env-badge " + environment}>{ENV_LABEL[environment]}</span>;
}

export function ErrorBox({ error, onRetry }: { error: unknown; onRetry?: () => void }) {
  const { message, detail } = splitError(error);
  return (
    <div role="alert" className="banner danger server-error">
      <IconAlert size={17} />
      <div className="grow">
        <div>{message}</div>
        {detail && (
          <details className="small muted">
            <summary>{tr.online.technicalDetails}</summary>
            <code className="mono">{detail}</code>
          </details>
        )}
      </div>
      {onRetry && (
        <button type="button" onClick={onRetry}>
          <IconRefresh size={13} />
          {tr.common.tryAgain2}
        </button>
      )}
    </div>
  );
}

export function dotClass(server: Server, blocked: boolean): string {
  if (blocked) return "none";
  if (server.connected) return "on";
  if (server.link.state === "pausado") return "partial";
  if (server.link.state === "conectando") return "wait";
  return server.last_error || server.link.ended === "queda" ? "err" : "none";
}

/** Botão "Desconectar tudo" / "Religar", sempre com o mesmo efeito em todas as telas. */
export function DisconnectButton({ blocked, changed }: { blocked: boolean; changed: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  async function run() {
    setBusy(true);
    setError(null);
    try {
      await (blocked ? serversApi.reconnect() : serversApi.disconnectAll());
      changed();
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      <button
        type="button"
        className={blocked ? "start" : "stop"}
        disabled={busy}
        title={blocked ? tr.online.allowsServerQueriesAgain : tr.online.closesAllSshConnectionsAndBlocks}
        onClick={() => void run()}
      >
        <IconUnplug size={14} />
        {busy ? tr.common.pleaseWait : blocked ? tr.online.allowConnectionsAgain : tr.online.disconnectAll}
      </button>
      {error !== null && <span className="danger-text small">{splitError(error).message}</span>}
    </>
  );
}

const OnlineFiles = lazy(() => import("./OnlineFiles"));
const OnlineDb = lazy(() => import("./OnlineDb"));
const OnlineInvestigate = lazy(() => import("./OnlineInvestigate"));

type Sub = "logs" | "status" | "files" | "db" | "investigate";

export default function OnlinePanel({
  servers,
  projectId,
  blocked,
  changed,
  onEdit,
  onCreateTask,
  onFixLocally,
}: {
  servers: Server[];
  projectId: number | null;
  blocked: boolean;
  changed: () => void;
  onEdit?: (server: Server) => void;
  /** Investigar: "Criar tarefa" com o relatório nas notas. */
  onCreateTask?: (projectId: number, title: string, notes: string) => Promise<void>;
  /** Investigar: "Corrigir no código local" (IA em cópia isolada + PR, fluxo que já existe). */
  onFixLocally?: (projectId: number, prompt: string) => void;
}) {
  const [chosen, setChosen] = useState<number | null>(null);
  const [sub, setSub] = useState<Sub>("logs");
  const server = servers.find((s) => s.id === chosen) ?? servers[0];
  if (!server) return null;
  const trusted = server.fingerprints.length > 0;
  // Sem conexão aberta, nada consulta (e nada conecta sozinho).
  const disabled = blocked || !trusted || !server.connected;

  return (
    <div className="online">
      <ProdBand server={server} />
      <div className="toolbar-card online-head">
        <IconServer size={16} />
        {servers.length > 1 ? (
          <select aria-label={tr.common.server} value={server.id} onChange={(e) => setChosen(Number(e.target.value))}>
            {servers.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name} ({ENV_LABEL[s.environment]})
              </option>
            ))}
          </select>
        ) : (
          <b>{server.name}</b>
        )}
        <EnvBadge environment={server.environment} />
        <ViaBadge via={server.via} />
        <span className="mono small muted">
          {server.user}@{server.host}
          {server.port !== 22 ? `:${server.port}` : ""}
        </span>
        <span className="row small muted grow keep-text">
          <span className={"dot " + dotClass(server, blocked)} />
          {blocked ? tr.common.blocked : server.connected ? tr.online.connected2 : server.link.state !== "desconectado" ? linkLabel(server.link.state) : tr.online.lastConnection(ago(server.last_connected))}
        </span>
        {onEdit && (
          <button type="button" className="ghost" onClick={() => onEdit(server)}>
            {tr.common.edit}
          </button>
        )}
        <DisconnectButton blocked={blocked} changed={changed} />
      </div>

      {blocked && (
        <div className="banner warning" role="status">
          <IconUnplug size={16} />
          <span className="grow">
            {tr.online.serverConnectionsAreBlockedDisconnectAll}
          </span>
        </div>
      )}
      {!trusted && !blocked && (
        <div className="banner warning" role="status">
          <IconShield size={16} />
          <span className="grow">
            {tr.online.thisServersFingerprintHasNotBeen}
          </span>
          {onEdit && (
            <button type="button" onClick={() => onEdit(server)}>
              {tr.common.testConnection}
            </button>
          )}
        </div>
      )}

      {trusted && !blocked && <ConnectBar key={`conn-${server.id}`} server={server} changed={changed} />}

      <div className="tabs subtabs">
        <button className={sub === "logs" ? "active" : ""} onClick={() => setSub("logs")}>
          Logs
        </button>
        <button className={sub === "status" ? "active" : ""} onClick={() => setSub("status")}>
          Status
        </button>
        <button className={sub === "files" ? "active" : ""} onClick={() => setSub("files")}>
          {tr.common.files2}
        </button>
        <button className={sub === "db" ? "active" : ""} onClick={() => setSub("db")}>
          {tr.common.database}
        </button>
        <button className={sub === "investigate" ? "active" : ""} onClick={() => setSub("investigate")}>
          {tr.online.investigateWithAi}
        </button>
      </div>

      {sub === "logs" && <ServerLogs key={server.id} server={server} disabled={disabled} changed={changed} />}
      {sub === "status" && <ServerStatus key={server.id} server={server} projectId={projectId} disabled={disabled} changed={changed} />}
      <Suspense fallback={<div className="row muted small"><span className="spinner" /><span>{tr.common.loading}</span></div>}>
        {sub === "files" && <OnlineFiles key={server.id} server={server} disabled={disabled} changed={changed} />}
        {sub === "db" && <OnlineDb key={server.id} server={server} disabled={disabled} changed={changed} />}
        {sub === "investigate" && (
          <OnlineInvestigate
            key={server.id}
            server={server}
            projectId={projectId}
            blocked={blocked}
            trusted={trusted}
            changed={changed}
            onEdit={onEdit}
            onCreateTask={onCreateTask}
            onFixLocally={onFixLocally}
          />
        )}
      </Suspense>
    </div>
  );
}

const SINCE: { label: string; minutes: number | null }[] = [
  { get label() { return tr.online.noTimeLimit; }, minutes: null },
  { get label() { return tr.online.last15Min; }, minutes: 15 },
  { get label() { return tr.online.lastHour; }, minutes: 60 },
  { get label() { return tr.online.last6H; }, minutes: 360 },
  { get label() { return tr.online.last24H; }, minutes: 1440 },
];
const FOLLOW_MS = 10_000;
const when = (iso: string) =>
  new Date(iso).toLocaleString(locale(), { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit" });

function ServerLogs({ server, disabled, changed }: { server: Server; disabled: boolean; changed: () => void }) {
  const [source, setSource] = useState(0);
  /** Pasta de log: arquivo escolhido; null = sempre o mais recente (acompanha o log do dia). */
  const [file, setFile] = useState<string | null>(null);
  const [lines, setLines] = useState(200);
  const [since, setSince] = useState<number | null>(null);
  const [query, setQuery] = useState("");
  const [errorsOnly, setErrorsOnly] = useState(false);
  const [follow, setFollow] = useState(false);
  const [view, setView] = useState<LogsView | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [loading, setLoading] = useState(false);
  const [at, setAt] = useState<Date | null>(null);
  const [copied, setCopied] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const started = view !== null || error !== null;
  const current = server.sources[source];
  const isDir = current?.kind === "dir";

  async function load() {
    if (disabled || !server.sources.length) return;
    setLoading(true);
    try {
      const v = await serversApi.logs(server.id, source, lines, since, isDir ? file : null);
      setView(v);
      setError(null);
      setAt(new Date());
    } catch (e) {
      setError(e);
      setFollow(false);
    } finally {
      setLoading(false);
      changed();
    }
  }

  // Mudou a fonte, o arquivo, a quantidade ou o horário depois da primeira leitura: lê de novo.
  // (Atualizar e Seguir relistam a pasta no servidor; em "mais recente", pegam o arquivo novo do dia.)
  useEffect(() => {
    if (started) void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source, file, lines, since]);

  // Caiu, desconectou ou pausou: o Seguir desliga (e não volta sozinho quando conectar de novo).
  useEffect(() => {
    if (disabled) setFollow(false);
  }, [disabled]);

  useEffect(() => {
    if (!follow || disabled) return;
    const timer = window.setInterval(() => void load(), FOLLOW_MS);
    return () => window.clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [follow, disabled, source, file, lines, since]);

  useEffect(() => {
    if (stick.current && box.current) box.current.scrollTop = box.current.scrollHeight;
  });

  if (!server.sources.length) {
    return (
      <div className="empty">
        <p>
          <b>{tr.online.noLogSourcesAllowedOnThis}</b>
        </p>
        <p className="muted small">{tr.online.editServerAndInWhatTo3}</p>
      </div>
    );
  }

  const parsed: Line[] = (view?.lines ?? []).map((raw, i) => parseLine(raw, i + 1));
  const words = query.toLowerCase();
  const shown = parsed.filter((l) => (!errorsOnly || l.level === "error") && (!words || `${l.source} ${l.text}`.toLowerCase().includes(words)));
  const errors = parsed.filter((l) => l.level === "error").length;
  const many = new Set(parsed.map((l) => l.source)).size > 1;
  const files = isDir ? (view?.files ?? []) : [];
  const readFile = isDir ? files.find((f) => f.name === view?.file) : undefined;
  const emptyDir = isDir && view !== null && view.files !== null && view.files.length === 0;

  async function copy() {
    const text = shown.map((l) => [l.time, l.source ? `${l.source} |` : "", l.text].filter(Boolean).join(" ")).join("\n");
    await navigator.clipboard.writeText(text);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1500);
  }

  return (
    <>
      <div className="toolbar-card">
        <select
          className="source-pick"
          aria-label={tr.online.logSource}
          value={source}
          onChange={(e) => {
            setSource(Number(e.target.value));
            setFile(null);
          }}
        >
          {server.sources.map((s, i) => (
            <option key={i} value={i}>
              {s.value}
              {s.kind === "dir" && s.pattern ? ` (${s.pattern})` : ""} · {KIND_LABEL[s.kind].split(" (")[0]}
            </option>
          ))}
        </select>
        {isDir && (
          <select
            className="file-pick"
            aria-label={tr.online.fileInTheFolder}
            value={file ?? ""}
            title={tr.online.chooseFileDayOnLatestRefresh}
            onChange={(e) => setFile(e.target.value || null)}
          >
            <option value="">{tr.online.latest}{file === null && view?.file ? `: ${view.file}` : ""}</option>
            {files.map((f) => (
              <option key={f.name} value={f.name} disabled={f.compressed}>
                {f.name} · {fileSize(f.size)} · {ago(f.modified)}
                {f.compressed ? tr.common.compressedNotRead : ""}
              </option>
            ))}
            {file !== null && !files.some((f) => f.name === file) && <option value={file}>{file}</option>}
          </select>
        )}
        <select aria-label={tr.online.numberOfLines} value={lines} onChange={(e) => setLines(Number(e.target.value))}>
          {[100, 200, 500, 1000, 2000, 5000].map((n) => (
            <option key={n} value={n}>
              {tr.online.lastLines(n)}
            </option>
          ))}
        </select>
        <select aria-label={tr.online.since} value={since ?? ""} onChange={(e) => setSince(e.target.value ? Number(e.target.value) : null)}>
          {SINCE.map((s) => (
            <option key={s.label} value={s.minutes ?? ""}>
              {s.label}
            </option>
          ))}
        </select>
        <input
          className="grow log-filter"
          type="search"
          aria-label={tr.online.filterLines}
          placeholder={tr.online.filterOnYourComputerNothingGoes}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <button
          type="button"
          className={"pick" + (errorsOnly ? " danger-active" : "")}
          aria-pressed={errorsOnly}
          onClick={() => setErrorsOnly((v) => !v)}
        >
          {tr.common.errors(errors)}
        </button>
        <button type="button" className="primary" disabled={disabled || loading} onClick={() => void load()}>
          <IconRefresh size={14} />
          {loading ? tr.online.reading2 : started ? tr.common.refresh : tr.online.readLogs}
        </button>
        <button
          type="button"
          className={follow ? "toggled" : ""}
          disabled={disabled || !server.link.single}
          aria-pressed={follow}
          title={server.link.single ? tr.online.readsAgainEverySOverOpen(FOLLOW_MS / 1000) : tr.online.unavailableOnThisSystemEachRead}
          onClick={() => {
            setFollow((v) => !v);
            if (!follow && !started) void load();
          }}
        >
          {follow ? <IconPause size={13} /> : <IconPlay size={13} />}
          {follow ? tr.online.following : tr.online.follow}
        </button>
        <button type="button" className="ghost" disabled={!shown.length} onClick={() => void copy()}>
          {copied ? <IconCheck size={14} /> : <IconCopy size={14} />}
          {copied ? tr.common.copied : tr.common.copy}
        </button>
      </div>

      {error !== null && <ErrorBox error={error} onRetry={disabled ? undefined : () => void load()} />}

      {!started ? (
        <div className="empty">
          <p>
            <b>{tr.online.logsAreReadOnDemandRead}</b>
          </p>
          <p className="muted small">
            {tr.online.chooseSourceAndClickReadLogs}.{isDir && tr.online.forLogFoldersMostRecentFile} {tr.online.knownSecretsPasswordsTokensKeysAppear}
          </p>
          <button type="button" className="primary" disabled={disabled || loading} onClick={() => void load()}>
            <IconRefresh size={14} />
            {loading ? tr.online.reading2 : tr.online.readLogs}
          </button>
        </div>
      ) : view === null ? null : (
        <div
          className="logs mono"
          ref={box}
          role="log"
          onScroll={(e) => {
            const el = e.currentTarget;
            stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
          }}
        >
          {emptyDir ? (
            <div className="log-empty">
              <b>{tr.online.theFolderIsEmpty}</b>
              <div className="muted">
                {tr.online.noLogFilesIn(current?.value)}
                {current?.pattern ? tr.online.matchingThePattern(current.pattern) : tr.online.logLog1TxtOrOut}{tr.online.checkThatProjectWritesItsLogs}
              </div>
            </div>
          ) : (
            !shown.length && (
              <div className="muted">
                {parsed.length ? tr.common.nothingFoundWithThisFilter : isDir && view.file ? tr.online.theFileIsEmpty(view.file) : tr.online.noLinesInThisRange}
              </div>
            )
          )}
          {shown.map((l) => (
            <div key={l.n} className={"logline " + l.level}>
              <span className="log-text">
                {l.time && <span className="muted">{when(l.time)} </span>}
                {many && l.source && <span className="log-source">{l.source} </span>}
                {words ? <Marked text={l.text} query={words} regex={null} /> : l.text}
              </span>
            </div>
          ))}
        </div>
      )}

      {view && (
        <div className="row muted small">
          <span className={"dot " + (follow ? "on" : "none")} />
          <span className="grow">
            {readFile && (
              <>
                <b className="mono">{readFile.name}</b> ({file === null ? tr.online.latest2 : ""}
                {tr.online.changed(fileSize(readFile.size), ago(readFile.modified))}) ·{" "}
              </>
            )}
            {tr.online.ofLinesReceived({ n: shown.length, total: view.total, bytes: bytes(Math.max(1, Math.round(view.bytes / 1024))) })}
            {at && tr.online.readAt(at.toLocaleTimeString(locale()))}
            {follow && tr.online.following2}
          </span>
          {view.truncated && <span className="warn-text">{tr.online.outputExceededLimitAndWasCut}</span>}
          {view.note && <span>{view.note}</span>}
        </div>
      )}
    </>
  );
}

function Meter({ percent }: { percent: number }) {
  const level = percent >= 90 ? "danger" : percent >= 75 ? "warn" : "";
  return (
    <span className={"usage " + level} title={`${percent}%`}>
      <span style={{ width: `${Math.min(100, Math.max(0, percent))}%` }} />
    </span>
  );
}

function PieceError({ error }: { error: string | null }) {
  if (!error) return null;
  const { message, detail } = splitError(error);
  return (
    <div className="danger-text small" title={detail ?? undefined}>
      <IconAlert size={13} /> {message}
    </div>
  );
}

function ServerStatus({
  server,
  projectId,
  disabled,
  changed,
}: {
  server: Server;
  projectId: number | null;
  disabled: boolean;
  changed: () => void;
}) {
  const [view, setView] = useState<StatusView | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [loading, setLoading] = useState(false);
  const [at, setAt] = useState<Date | null>(null);

  async function load() {
    if (disabled) return;
    setLoading(true);
    try {
      setView(await serversApi.status(server.id, projectId));
      setError(null);
      setAt(new Date());
    } catch (e) {
      setError(e);
    } finally {
      setLoading(false);
      changed();
    }
  }

  const mem = view?.memory.value;
  const memPct = mem && mem.total_kb ? Math.round(((mem.total_kb - mem.available_kb) / mem.total_kb) * 100) : 0;
  const commit = view?.commit?.value;

  return (
    <>
      <div className="toolbar-card">
        <span className="grow muted small">
          {tr.online.diskMemoryRunningContainersAllowedServices}
          {at && tr.online.readAt2(at.toLocaleTimeString(locale()))}
        </span>
        <button type="button" className="primary" disabled={disabled || loading} onClick={() => void load()}>
          <IconRefresh size={14} />
          {loading ? tr.common.checking : view ? tr.common.refresh : tr.online.checkStatus}
        </button>
      </div>

      {error !== null && <ErrorBox error={error} onRetry={disabled ? undefined : () => void load()} />}

      {!view && error === null && (
        <div className="empty">
          <p>
            <b>{tr.online.statusOnDemand}</b>
          </p>
          <p className="muted small">{tr.online.clickCheckStatusTheseAreOnly}</p>
        </div>
      )}

      {view && (
        <div className="status-grid">
          <section className="card">
            <div className="card-title">{tr.online.deployedCommit}</div>
            {view.commit === null ? (
              <p className="muted small">{tr.online.enterProjectFolderOnServerTo}</p>
            ) : commit ? (
              <CommitDetails server={server} projectId={projectId} commit={commit} />
            ) : (
              <PieceError error={view.commit.error} />
            )}
          </section>

          <section className="card">
            <div className="card-title">{tr.online.memory}</div>
            {mem ? (
              <>
                <div className="row small">
                  <Meter percent={memPct} />
                  <span>
                    {tr.online.ofInUse({ bytes: bytes(mem.total_kb - mem.available_kb), bytes2: bytes(mem.total_kb), memPct })}
                  </span>
                </div>
                {mem.swap_total_kb > 0 && (
                  <div className="muted small">
                    {tr.online.swapOf(bytes(mem.swap_total_kb - mem.swap_free_kb), bytes(mem.swap_total_kb))}
                  </div>
                )}
              </>
            ) : (
              <PieceError error={view.memory.error} />
            )}
          </section>

          <section className="card wide">
            <div className="card-title">{tr.online.disk}</div>
            {view.disks.value ? (
              <div className="disk-rows">
                {view.disks.value.map((d) => (
                  <div key={d.mount} className="row small">
                    <code className="mono grow ellipsis" title={d.mount}>
                      {d.mount}
                    </code>
                    <Meter percent={d.percent} />
                    <span className="mono">
                      {d.percent}% · {tr.online.freeOf(bytes(d.avail_kb), bytes(d.size_kb))}
                    </span>
                  </div>
                ))}
              </div>
            ) : (
              <PieceError error={view.disks.error} />
            )}
          </section>

          {view.containers && (
            <section className="card wide">
              <div className="card-title">{tr.online.runningContainers}</div>
              {view.containers.value ? (
                view.containers.value.length ? (
                  <div className="disk-rows">
                    {view.containers.value.map((c) => (
                      <div key={c.name} className="row small">
                        <span className={"dot " + (c.state === "running" ? "on" : "off")} />
                        <code className="mono">{c.name}</code>
                        <span className="muted grow ellipsis">{c.image}</span>
                        <span>{c.status}</span>
                      </div>
                    ))}
                  </div>
                ) : (
                  <p className="muted small">{tr.online.noRunningContainers}</p>
                )
              ) : (
                <PieceError error={view.containers.error} />
              )}
            </section>
          )}

          {view.units && (
            <section className="card">
              <div className="card-title">{tr.online.systemdServices}</div>
              {view.units.value ? (
                view.units.value.map((u) => (
                  <div key={u.name} className="row small">
                    <span className={"dot " + (u.state === "active" ? "on" : u.state === "activating" ? "partial" : u.state === "failed" ? "err" : "off")} />
                    <code className="mono grow">{u.name}</code>
                    <span>{u.state === "active" ? tr.online.active : u.state === "inactive" ? tr.online.stopped : u.state === "failed" ? tr.online.failed : u.state}</span>
                  </div>
                ))
              ) : (
                <PieceError error={view.units.error} />
              )}
            </section>
          )}
        </div>
      )}
    </>
  );
}
