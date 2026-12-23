// Servidor online: logs e status, só leitura. Usado na aba "Online" do projeto e na tela Servidores.
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { IconAlert, IconCheck, IconCopy, IconPause, IconPlay, IconRefresh, IconServer, IconShield, IconUnplug } from "./Icons";
import { Marked, parseLine, type Line } from "./Logs";
import { CommitDetails } from "./OnlineCommit";
import { ConnectBar, ViaBadge } from "./OnlineConnection";
import {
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

/** Faixa fixa em toda tela ligada a um servidor de produção. */
export function ProdBand({ server }: { server: Pick<Server, "name" | "environment"> }) {
  if (server.environment !== "producao") return null;
  return (
    <div className="prod-band" role="note">
      <IconShield size={15} />
      <b>PRODUÇÃO</b>
      <span className="grow">{server.name} · somente leitura: nada é alterado no servidor</span>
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
            <summary>Detalhe técnico</summary>
            <code className="mono">{detail}</code>
          </details>
        )}
      </div>
      {onRetry && (
        <button type="button" onClick={onRetry}>
          <IconRefresh size={13} />
          Tentar de novo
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
        title={blocked ? "Volta a permitir consultas aos servidores" : "Fecha todas as conexões SSH e bloqueia novas até você religar"}
        onClick={() => void run()}
      >
        <IconUnplug size={14} />
        {busy ? "Aguarde..." : blocked ? "Religar conexões" : "Desconectar tudo"}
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
          <select aria-label="Servidor" value={server.id} onChange={(e) => setChosen(Number(e.target.value))}>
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
        <span className="row small muted grow">
          <span className={"dot " + dotClass(server, blocked)} />
          {blocked ? "bloqueado" : server.connected ? "conectado" : server.link.state !== "desconectado" ? server.link.state : `última conexão: ${ago(server.last_connected)}`}
        </span>
        {onEdit && (
          <button type="button" className="ghost" onClick={() => onEdit(server)}>
            Editar
          </button>
        )}
        <DisconnectButton blocked={blocked} changed={changed} />
      </div>

      {blocked && (
        <div className="banner warning" role="status">
          <IconUnplug size={16} />
          <span className="grow">
            As conexões com servidores estão <b>bloqueadas</b> ("Desconectar tudo"). Nenhuma consulta é feita até você religar.
          </span>
        </div>
      )}
      {!trusted && !blocked && (
        <div className="banner warning" role="status">
          <IconShield size={16} />
          <span className="grow">
            A impressão digital deste servidor ainda não foi confirmada. Abra o cadastro, use <b>Testar conexão</b> e confira a
            chave antes de consultar.
          </span>
          {onEdit && (
            <button type="button" onClick={() => onEdit(server)}>
              Testar conexão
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
          Arquivos
        </button>
        <button className={sub === "db" ? "active" : ""} onClick={() => setSub("db")}>
          Banco
        </button>
        <button className={sub === "investigate" ? "active" : ""} onClick={() => setSub("investigate")}>
          Investigar com IA
        </button>
      </div>

      {sub === "logs" && <ServerLogs key={server.id} server={server} disabled={disabled} changed={changed} />}
      {sub === "status" && <ServerStatus key={server.id} server={server} projectId={projectId} disabled={disabled} changed={changed} />}
      <Suspense fallback={<div className="row muted small"><span className="spinner" /><span>Carregando...</span></div>}>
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
  { label: "Sem limite de horário", minutes: null },
  { label: "Últimos 15 min", minutes: 15 },
  { label: "Última hora", minutes: 60 },
  { label: "Últimas 6 h", minutes: 360 },
  { label: "Últimas 24 h", minutes: 1440 },
];
const FOLLOW_MS = 10_000;
const when = (iso: string) =>
  new Date(iso).toLocaleString("pt-BR", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit" });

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
          <b>Nenhuma fonte de log liberada neste servidor.</b>
        </p>
        <p className="muted small">Edite o servidor e, no passo "O que liberar", adicione pastas de log, containers ou serviços do systemd.</p>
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
          aria-label="Fonte de log"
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
            aria-label="Arquivo da pasta"
            value={file ?? ""}
            title="Escolha o arquivo (o dia). Em “Mais recente”, Atualizar e Seguir pegam sozinhos o arquivo novo do dia."
            onChange={(e) => setFile(e.target.value || null)}
          >
            <option value="">Mais recente{file === null && view?.file ? `: ${view.file}` : ""}</option>
            {files.map((f) => (
              <option key={f.name} value={f.name} disabled={f.compressed}>
                {f.name} · {fileSize(f.size)} · {ago(f.modified)}
                {f.compressed ? " · compactado, não lido" : ""}
              </option>
            ))}
            {file !== null && !files.some((f) => f.name === file) && <option value={file}>{file}</option>}
          </select>
        )}
        <select aria-label="Quantidade de linhas" value={lines} onChange={(e) => setLines(Number(e.target.value))}>
          {[100, 200, 500, 1000, 2000, 5000].map((n) => (
            <option key={n} value={n}>
              Últimas {n} linhas
            </option>
          ))}
        </select>
        <select aria-label="Desde" value={since ?? ""} onChange={(e) => setSince(e.target.value ? Number(e.target.value) : null)}>
          {SINCE.map((s) => (
            <option key={s.label} value={s.minutes ?? ""}>
              {s.label}
            </option>
          ))}
        </select>
        <input
          className="grow log-filter"
          type="search"
          aria-label="Filtrar as linhas"
          placeholder="Filtrar (no seu computador, nada vai ao servidor)..."
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <button
          type="button"
          className={"pick" + (errorsOnly ? " danger-active" : "")}
          aria-pressed={errorsOnly}
          onClick={() => setErrorsOnly((v) => !v)}
        >
          Erros ({errors})
        </button>
        <button type="button" className="primary" disabled={disabled || loading} onClick={() => void load()}>
          <IconRefresh size={14} />
          {loading ? "Lendo..." : started ? "Atualizar" : "Ler logs"}
        </button>
        <button
          type="button"
          className={follow ? "toggled" : ""}
          disabled={disabled || !server.link.single}
          aria-pressed={follow}
          title={server.link.single ? `Lê de novo a cada ${FOLLOW_MS / 1000} s, pela conexão aberta` : "Indisponível neste sistema: cada leitura abriria conexões novas"}
          onClick={() => {
            setFollow((v) => !v);
            if (!follow && !started) void load();
          }}
        >
          {follow ? <IconPause size={13} /> : <IconPlay size={13} />}
          {follow ? "Seguindo" : "Seguir"}
        </button>
        <button type="button" className="ghost" disabled={!shown.length} onClick={() => void copy()}>
          {copied ? <IconCheck size={14} /> : <IconCopy size={14} />}
          {copied ? "Copiado" : "Copiar"}
        </button>
      </div>

      {error !== null && <ErrorBox error={error} onRetry={disabled ? undefined : () => void load()} />}

      {!started ? (
        <div className="empty">
          <p>
            <b>Os logs são lidos sob demanda, só leitura.</b>
          </p>
          <p className="muted small">
            Escolha a fonte e clique em <b>Ler logs</b>.{isDir && " Em pastas de log, o arquivo mais recente é aberto e você pode trocar de dia na lista."} Segredos conhecidos (senhas, tokens, chaves) aparecem como [oculto] e a
            leitura fica registrada na auditoria (sem o conteúdo).
          </p>
          <button type="button" className="primary" disabled={disabled || loading} onClick={() => void load()}>
            <IconRefresh size={14} />
            {loading ? "Lendo..." : "Ler logs"}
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
              <b>A pasta está vazia.</b>
              <div className="muted">
                Nenhum arquivo de log em <code>{current?.value}</code>
                {current?.pattern ? ` com o padrão ${current.pattern}` : " (.log, .log.1, .txt ou .out)"}. Confira se o projeto grava os logs
                aqui ou ajuste a pasta no cadastro.
              </div>
            </div>
          ) : (
            !shown.length && (
              <div className="muted">
                {parsed.length ? "Nada encontrado com esse filtro." : isDir && view.file ? `O arquivo ${view.file} está vazio.` : "Sem linhas nesse intervalo."}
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
                <b className="mono">{readFile.name}</b> ({file === null ? "mais recente, " : ""}
                {fileSize(readFile.size)}, alterado {ago(readFile.modified)}) ·{" "}
              </>
            )}
            {shown.length} de {view.total} linhas · {bytes(Math.max(1, Math.round(view.bytes / 1024)))} recebidos
            {at && ` · lido às ${at.toLocaleTimeString("pt-BR")}`}
            {follow && " · seguindo"}
          </span>
          {view.truncated && <span className="warn-text">A saída passou do limite e foi cortada: peça menos linhas.</span>}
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
          Disco, memória, containers em execução, serviços liberados e o commit implantado.
          {at && ` Lido às ${at.toLocaleTimeString("pt-BR")}.`}
        </span>
        <button type="button" className="primary" disabled={disabled || loading} onClick={() => void load()}>
          <IconRefresh size={14} />
          {loading ? "Consultando..." : view ? "Atualizar" : "Consultar status"}
        </button>
      </div>

      {error !== null && <ErrorBox error={error} onRetry={disabled ? undefined : () => void load()} />}

      {!view && error === null && (
        <div className="empty">
          <p>
            <b>Status sob demanda.</b>
          </p>
          <p className="muted small">Clique em Consultar status. São só leituras (df, /proc/meminfo, docker ps, systemctl is-active e git rev-parse).</p>
        </div>
      )}

      {view && (
        <div className="status-grid">
          <section className="card">
            <div className="card-title">Commit implantado</div>
            {view.commit === null ? (
              <p className="muted small">Informe a pasta do projeto no servidor para comparar com o commit local.</p>
            ) : commit ? (
              <CommitDetails server={server} projectId={projectId} commit={commit} />
            ) : (
              <PieceError error={view.commit.error} />
            )}
          </section>

          <section className="card">
            <div className="card-title">Memória</div>
            {mem ? (
              <>
                <div className="row small">
                  <Meter percent={memPct} />
                  <span>
                    {bytes(mem.total_kb - mem.available_kb)} de {bytes(mem.total_kb)} em uso ({memPct}%)
                  </span>
                </div>
                {mem.swap_total_kb > 0 && (
                  <div className="muted small">
                    Swap: {bytes(mem.swap_total_kb - mem.swap_free_kb)} de {bytes(mem.swap_total_kb)}
                  </div>
                )}
              </>
            ) : (
              <PieceError error={view.memory.error} />
            )}
          </section>

          <section className="card wide">
            <div className="card-title">Disco</div>
            {view.disks.value ? (
              <div className="disk-rows">
                {view.disks.value.map((d) => (
                  <div key={d.mount} className="row small">
                    <code className="mono grow ellipsis" title={d.mount}>
                      {d.mount}
                    </code>
                    <Meter percent={d.percent} />
                    <span className="mono">
                      {d.percent}% · {bytes(d.avail_kb)} livres de {bytes(d.size_kb)}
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
              <div className="card-title">Containers em execução</div>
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
                  <p className="muted small">Nenhum container em execução.</p>
                )
              ) : (
                <PieceError error={view.containers.error} />
              )}
            </section>
          )}

          {view.units && (
            <section className="card">
              <div className="card-title">Serviços do systemd</div>
              {view.units.value ? (
                view.units.value.map((u) => (
                  <div key={u.name} className="row small">
                    <span className={"dot " + (u.state === "active" ? "on" : u.state === "activating" ? "partial" : u.state === "failed" ? "err" : "off")} />
                    <code className="mono grow">{u.name}</code>
                    <span>{u.state === "active" ? "ativo" : u.state === "inactive" ? "parado" : u.state === "failed" ? "com falha" : u.state}</span>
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
