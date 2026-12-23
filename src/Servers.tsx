// Tela "Servidores": lista, assistente de cadastro em 4 passos e consulta (logs e status).
import { useState } from "react";
import type { Project } from "./api";
import { IconAlert, IconArrowLeft, IconCheck, IconCopy, IconPlus, IconServer, IconShield, IconTrash, IconX } from "./Icons";
import { FirewallNotice, ReachField, ViaBadge } from "./OnlineConnection";
import OnlinePanel, { DisconnectButton, EnvBadge, ErrorBox, ProdBand, dotClass } from "./OnlinePanel";
import {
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
}: {
  projects: Project[];
  servers: Server[];
  blocked: boolean;
  changed: () => void;
}) {
  const [editing, setEditing] = useState<{ server: Server | null; step: number } | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const [error, setError] = useState<unknown>(null);
  const opened = servers.find((s) => s.id === open);

  async function remove(s: Server) {
    if (!window.confirm(`Remover o servidor "${s.name}"? A impressão digital confirmada também é esquecida. Nada é alterado no servidor.`)) return;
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
            Servidores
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
          Servidores onde seus projetos rodam (inclusive produção). Conexão SSH com a sua chave, só leitura: logs e status.
        </span>
        <DisconnectButton blocked={blocked} changed={changed} />
        <button type="button" className="primary" onClick={() => setEditing({ server: null, step: 1 })}>
          <IconPlus size={14} />
          Adicionar servidor
        </button>
      </div>

      {blocked && (
        <div className="banner warning" role="status">
          <span className="grow">
            Conexões <b>bloqueadas</b> por "Desconectar tudo": nenhuma consulta a servidor é feita até você religar.
          </span>
        </div>
      )}
      {error !== null && <ErrorBox error={error} />}

      {!servers.length ? (
        <div className="empty">
          <IconServer size={28} />
          <p>
            <b>Nenhum servidor cadastrado.</b>
          </p>
          <p className="muted small" style={{ maxWidth: 560 }}>
            Cadastre o servidor onde um projeto roda para ler os logs e o status dele sem sair do SheepDesk. A conexão usa o seu ssh-agent
            (ou o caminho de uma chave): nenhuma senha ou chave é guardada, e nada é alterado no servidor.
          </p>
          <button type="button" className="primary" onClick={() => setEditing({ server: null, step: 1 })}>
            <IconPlus size={14} />
            Adicionar servidor
          </button>
        </div>
      ) : (
        <div className="cards">
          {servers.map((s) => {
            const names = projects.filter((p) => s.project_ids.includes(p.id)).map((p) => p.name);
            const state = blocked ? "bloqueado" : s.link.state !== "desconectado" ? s.link.state : s.link.ended === "queda" ? "a conexão caiu" : s.last_error ? "falhou" : "desconectado";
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
                  {state} · última conexão: {ago(s.last_connected)}
                  {!s.fingerprints.length && <span className="warn-text"> · impressão digital não confirmada</span>}
                </div>
                {s.last_error && !s.connected && <div className="danger-text small ellipsis" title={splitError(s.last_error).message}>{splitError(s.last_error).message}</div>}
                <div className="chips row small">
                  {names.length ? names.map((n) => <span key={n} className="chip">{n}</span>) : <span className="muted">sem projeto associado</span>}
                </div>
                <div className="card-foot">
                  <button type="button" className="primary" onClick={() => setOpen(s.id)}>
                    Logs e status
                  </button>
                  <button type="button" onClick={() => setEditing({ server: s, step: 1 })}>
                    Editar
                  </button>
                  <span className="grow" />
                  <button type="button" className="ghost" aria-label={`Remover ${s.name}`} title="Remover" onClick={() => void remove(s)}>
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

const STEPS = ["Conexão", "Testar e confirmar", "O que liberar", "Segurança e IA"];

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
    <div className="overlay" role="dialog" aria-modal="true" aria-label="Servidor">
      <div className="modal wide wizard">
        <ProdBand server={{ name: form.name || "servidor novo", environment: form.environment }} />
        <div className="row">
          <h2 className="grow">{initial ? `Editar ${initial.name}` : "Adicionar servidor"}</h2>
          <button type="button" className="ghost" aria-label="Fechar" onClick={() => void cancel()}>
            <IconX size={15} />
          </button>
        </div>
        <ol className="wizard-steps">
          {STEPS.map((label, i) => (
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
            {initial || step === 4 ? "Fechar" : "Cancelar"}
          </button>
          <span className="grow" />
          {step > 1 && (
            <button type="button" disabled={busy} onClick={() => setStep((s) => s - 1)}>
              Voltar
            </button>
          )}
          {step < 4 ? (
            <button type="button" className="primary" disabled={busy} onClick={() => void next()}>
              {busy ? "Salvando..." : "Próximo"}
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
              {busy ? "Salvando..." : "Salvar servidor"}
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
    { id: "producao", label: "Produção" },
    { id: "homologacao", label: "Homologação" },
    { id: "teste", label: "Teste" },
  ];
  return (
    <div className="form-grid">
      <label className="span-2">
        Nome
        <input value={form.name} placeholder="ex.: Loja (produção)" onChange={(e) => set("name", e.target.value)} />
      </label>
      <div className="span-2 field">
        <span className="field-label">Ambiente</span>
        <div className="segmented env-pick" role="radiogroup" aria-label="Ambiente">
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
        Endereço (host ou IP)
        <input value={form.host} placeholder="app.exemplo.com" autoCapitalize="off" spellCheck={false} onChange={(e) => set("host", e.target.value)} />
      </label>
      <label>
        Porta
        <input type="number" min={1} max={65535} value={form.port} onChange={(e) => set("port", Number(e.target.value) || 0)} />
      </label>
      <ReachField form={form} set={set} />
      <label>
        Usuário
        <input value={form.user} placeholder="sheepdesk-ro" autoCapitalize="off" spellCheck={false} onChange={(e) => set("user", e.target.value)} />
      </label>
      <label>
        Caminho da chave (opcional)
        <input
          value={form.key_path}
          placeholder="vazio = usa o ssh-agent"
          spellCheck={false}
          onChange={(e) => set("key_path", e.target.value)}
        />
      </label>
      <p className="span-2 muted small">
        O SheepDesk usa o <code>ssh</code> do sistema com o seu <b>ssh-agent</b>. Se informar um caminho, ele só é repassado ao ssh: a chave
        nunca é lida nem guardada pelo app, e senha de SSH não é aceita. Use um usuário dedicado só leitura (o roteiro está no passo 3).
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
    setScan(await step("Lendo a impressão digital...", () => serversApi.scan(server.id, kind)));
  }

  /** Abre a conexão única (se ainda não estiver aberta) e confere o usuário por ela. */
  async function login() {
    setIdentity(null);
    const result = await step("Conectando...", async () => {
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
    const s = await step("Gravando...", () => serversApi.trust(server.id, scan.keys.map((k) => k.fingerprint)));
    if (s) {
      onServer(s);
      setScan({ ...scan, status: "igual" });
      await login();
    }
  }

  async function forget() {
    if (
      !window.confirm(
        "Esquecer a chave confirmada deste servidor? Faça isso só se quem administra o servidor confirmou a troca (ex.: reinstalação). Depois, teste de novo e confira a impressão digital nova.",
      )
    )
      return;
    const s = await step("Esquecendo...", () => serversApi.forgetKey(server.id));
    if (s) {
      onServer(s);
      setScan(null);
    }
  }

  return (
    <div className="stack">
      <p className="muted small">
        O teste pede a chave pública do servidor (sem logar) e mostra a <b>impressão digital</b>. Confira com quem administra o servidor,
        ou rode lá: <code>ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub</code>. Só depois de você confirmar o app passa a conectar, e
        exige sempre a mesma chave.
      </p>
      <FirewallNotice via={server.via} />
      {server.fingerprints.length > 0 && !scan && (
        <div className="banner success">
          <IconShield size={16} />
          <div className="grow small">
            Impressão digital já confirmada:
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
          {busy || (confirmed ? (server.connected ? "Testar pela conexão aberta" : "Conectar e testar") : "Testar conexão (ler impressão digital)")}
        </button>
        {confirmed && (
          <button type="button" className="ghost" disabled={!!busy} title="Uma conexão sem login, só para comparar a chave do servidor com a confirmada" onClick={() => void readKey()}>
            Comparar impressão digital
          </button>
        )}
        {confirmed && (
          <button type="button" className="ghost" disabled={!!busy} onClick={() => void forget()}>
            Esquecer a chave salva
          </button>
        )}
      </div>

      {error !== null && <ErrorBox error={error} />}

      {scan?.status === "novo" && (
        <div className="fingerprint-box">
          <b>Primeira conexão com {server.host}. Esta é a impressão digital do servidor:</b>
          {scan.keys.map((k) => (
            <div key={k.fingerprint} className="row small">
              <span className="tag">{k.kind}</span>
              <code className="mono fingerprint">{k.fingerprint}</code>
            </div>
          ))}
          <p className="small muted">Se não bater com a do servidor, não confirme: alguém pode estar se passando por ele.</p>
          <div className="row">
            <button type="button" className="primary" disabled={!!busy} onClick={() => void trust()}>
              <IconCheck size={14} />
              Confere: confiar e conectar
            </button>
            <button type="button" className="ghost" onClick={() => setScan(null)}>
              Não confere
            </button>
          </div>
        </div>
      )}

      {scan?.status === "igual" && !identity && !busy && error === null && (
        <div className="banner success" role="status">
          <IconCheck size={16} /> A impressão digital do servidor é a mesma que você confirmou.
        </div>
      )}

      {scan?.status === "sem_tipo" && (
        <div className="banner warning" role="status">
          <IconAlert size={16} />
          <span className="grow">
            O servidor respondeu, mas não tem chave do tipo <b>{scan.kind}</b>. Escolha outro tipo para ler (cada leitura é uma conexão nova).
          </span>
          {["ecdsa", "rsa"].filter((k) => k !== scan.kind).map((k) => (
            <button key={k} type="button" disabled={!!busy} onClick={() => void readKey(k)}>
              Ler {k.toUpperCase()}
            </button>
          ))}
        </div>
      )}

      {scan?.status === "mudou" && (
        <div className="banner danger" role="alert">
          <IconShield size={17} />
          <div className="grow">
            <b>A CHAVE DO SERVIDOR MUDOU.</b> O servidor mostrou uma chave diferente da que você confirmou. Pode ser uma reinstalação ou
            alguém se passando por ele. O SheepDesk não conecta e não aceita a chave nova sozinho.
            {scan.keys.map((k) => (
              <div key={k.fingerprint} className="mono small">
                agora: {k.kind} {k.fingerprint}
              </div>
            ))}
          </div>
        </div>
      )}

      {identity && (
        <div className={"banner " + (identity.warnings.length ? "warning" : "success")} role="status">
          {identity.warnings.length ? <IconAlert size={16} /> : <IconCheck size={16} />}
          <div className="grow">
            Conectado como <b>{identity.user}</b>
            {identity.groups.length > 0 && <span className="muted small"> (grupos: {identity.groups.join(", ")})</span>}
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
  container: "nome do container (ex.: loja-web-1)",
  compose: "nome do projeto do compose (ex.: loja)",
  unit: "unidade do systemd (ex.: nginx.service)",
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
          aria-label="Pasta de log"
          value={source.value}
          placeholder={SOURCE_HINT.dir}
          spellCheck={false}
          onChange={(e) => edit({ value: e.target.value })}
        />
        <input
          className="mono dir-pattern"
          aria-label="Padrão de nome (opcional)"
          value={source.pattern ?? ""}
          placeholder="ex.: laravel-*.log (opcional)"
          title="Opcional: só arquivos com este nome (curingas * e ?). Filtrado no seu computador."
          spellCheck={false}
          onChange={(e) => edit({ pattern: e.target.value })}
        />
        <button
          type="button"
          disabled={busy || !trusted || !source.value.trim()}
          title={trusted ? "Lista os arquivos de log da pasta no servidor (só leitura)" : "Confirme a impressão digital e conecte no passo 2 para testar"}
          onClick={() => void test()}
        >
          {busy ? "Testando..." : "Testar pasta"}
        </button>
        <button type="button" className="ghost" aria-label="Remover pasta" onClick={onRemove}>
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
                <b>
                  {result.total} arquivo{result.total === 1 ? "" : "s"} de log encontrado{result.total === 1 ? "" : "s"}.
                </b>{" "}
                Mais recentes:
                <ul className="dir-files">
                  {result.files.slice(0, 3).map((f) => (
                    <li key={f.name}>
                      <code className="mono">{f.name}</code> · {fileSize(f.size)} · {ago(f.modified)}
                      {f.compressed && " · compactado, não lido"}
                    </li>
                  ))}
                </ul>
              </>
            ) : (
              <b>A pasta existe, mas não tem arquivos de log.</b>
            )}
            {result.note && <div className="muted">{result.note}</div>}
            {result.ignored > 0 && <div className="muted">{result.ignored} arquivo(s) ignorado(s): ocultos, de segredo ou fora do padrão.</div>}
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
        <h3>Pastas de log</h3>
        <p className="muted small">
          Cadastre a <b>pasta</b> onde o projeto grava os logs: o SheepDesk lista os arquivos dela (os diários também, como{" "}
          <code>laravel-2026-12-18.log</code>) e abre o mais recente. <b>Laravel:</b> <code>/caminho/do/projeto/storage/logs</code>.
          Cadastrar a pasta já a libera para leitura; arquivos de segredo (.env, chaves, credenciais), ocultos e links para fora dela
          são sempre recusados. O padrão de nome é opcional e filtrado no seu computador.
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
          Adicionar pasta de log
        </button>
      </section>

      <section className="wizard-section">
        <h3>Outras fontes de log</h3>
        <p className="muted small">Containers, projetos do compose, serviços do systemd ou um arquivo específico (dentro de uma pasta de log ou da pasta do projeto).</p>
        {others.map(({ s, i }) => (
          <div key={i} className="row">
            <select
              aria-label="Tipo da fonte"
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
              aria-label="Fonte"
              value={s.value}
              placeholder={SOURCE_HINT[s.kind]}
              spellCheck={false}
              onChange={(e) => set("sources", form.sources.map((x, j) => (j === i ? { ...x, value: e.target.value } : x)))}
            />
            <button type="button" className="ghost" aria-label="Remover fonte" onClick={() => set("sources", form.sources.filter((_, j) => j !== i))}>
              <IconTrash size={14} />
            </button>
          </div>
        ))}
        <button type="button" className="dashed" onClick={() => set("sources", [...form.sources, { kind: "container", value: "" }])}>
          <IconPlus size={13} />
          Adicionar outra fonte
        </button>
        {usesDocker && (
          <label className="check small">
            <input type="checkbox" checked={form.docker_sudo} onChange={(e) => set("docker_sudo", e.target.checked)} />
            Docker via sudo (regra do sudoers só para <code>docker ps</code> e <code>docker logs</code>, como no roteiro)
          </label>
        )}
      </section>

      <section className="wizard-section">
        <h3>Pasta do projeto no servidor</h3>
        <label>
          Usada para ler o commit implantado (git rev-parse HEAD) e comparar com o local.
          <input className="mono" value={form.project_dir} placeholder="/srv/loja (opcional)" spellCheck={false} onChange={(e) => set("project_dir", e.target.value)} />
        </label>
        <p className="muted small">A pasta do projeto também fica liberada para leitura na aba Arquivos (sem .env, chaves, credenciais, ocultos e links para fora).</p>
      </section>

      <section className="wizard-section">
        <h3>Pastas de código (opcional)</h3>
        <p className="muted small">
          Outras pastas que a aba <b>Arquivos</b> pode ler (por exemplo, a pasta de um release em <code>/srv/loja/releases/atual</code>). As mesmas regras das pastas
          de log: nada de <code>/</code>, <code>/etc</code>, <code>/home</code> inteira nem pastas de segredo.
        </p>
        {form.code_dirs.map((d, i) => (
          <div key={i} className="row">
            <input
              className="grow mono"
              aria-label="Pasta de código"
              value={d}
              placeholder="/srv/loja/app"
              spellCheck={false}
              onChange={(e) => set("code_dirs", form.code_dirs.map((x, j) => (j === i ? e.target.value : x)))}
            />
            <button type="button" className="ghost" aria-label="Remover pasta de código" onClick={() => set("code_dirs", form.code_dirs.filter((_, j) => j !== i))}>
              <IconTrash size={14} />
            </button>
          </div>
        ))}
        <button type="button" className="dashed" onClick={() => set("code_dirs", [...form.code_dirs, ""])}>
          <IconPlus size={13} />
          Adicionar pasta de código
        </button>
      </section>

      <DbSection form={form} set={set} server={server} passwords={passwords} setPasswords={setPasswords} onServer={onServer} />

      <section className="wizard-section">
        <h3>Projetos associados</h3>
        <p className="muted small">O projeto associado ganha a aba "Online" (funciona também em projetos sem Docker).</p>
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
          {!projects.length && <span className="muted small">Nenhum projeto cadastrado.</span>}
        </div>
      </section>

      <section className="wizard-section">
        <div className="row">
          <h3 className="grow">Roteiro do usuário só leitura</h3>
          <button
            type="button"
            onClick={() => {
              void navigator.clipboard.writeText(script);
              setCopied(true);
              window.setTimeout(() => setCopied(false), 1500);
            }}
          >
            {copied ? <IconCheck size={13} /> : <IconCopy size={13} />}
            {copied ? "Copiado" : "Copiar roteiro"}
          </button>
        </div>
        <p className="muted small">
          Para rodar <b>você mesmo</b> no servidor, como administrador. O SheepDesk nunca executa isto sozinho.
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
      aria-label="Colunas mascaradas"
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
      <h3>Banco de dados (somente leitura)</h3>
      <p className="muted small">
        O SheepDesk roda o cliente do banco (<code>psql</code> ou <code>mysql</code>) <b>no servidor</b>, pela mesma conexão SSH: o banco não precisa ficar exposto
        nem ganha porta no seu computador. Endereço e porta são os de <b>dentro do servidor</b> (normalmente 127.0.0.1). A sessão abre em modo somente leitura, só
        aceita SELECT/EXPLAIN/SHOW/DESCRIBE e mascara colunas sensíveis. A senha vai para o <b>cofre do sistema</b> (nunca para o banco do app, arquivos, argumentos
        ou logs).
      </p>
      <p className="small warn-text">
        Recomendado: um usuário do banco só de leitura. Postgres: <code>CREATE ROLE sheepdesk_ro LOGIN PASSWORD '...'; GRANT CONNECT ON DATABASE loja TO sheepdesk_ro; GRANT USAGE ON SCHEMA public TO sheepdesk_ro; GRANT SELECT ON ALL TABLES IN SCHEMA public TO sheepdesk_ro;</code>{" "}
        MySQL: <code>CREATE USER 'sheepdesk_ro'@'127.0.0.1' IDENTIFIED BY '...'; GRANT SELECT ON loja.* TO 'sheepdesk_ro'@'127.0.0.1';</code>
      </p>
      {error !== null && <ErrorBox error={error} />}
      {form.databases.map((d, i) => {
        const stored = !!d.id && !!server?.db_passwords?.includes(d.id);
        return (
          <div key={i} className="db-card">
            <div className="db-row">
              <label className="field">
                <span className="field-label">Tipo</span>
                <select
                  aria-label="Tipo do banco"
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
                <span className="field-label">Endereço no servidor</span>
                <input className="mono" aria-label="Endereço do banco" value={d.host} spellCheck={false} onChange={(e) => change(i, { host: e.target.value })} />
              </label>
              <label className="field">
                <span className="field-label">Porta</span>
                <input className="mono" aria-label="Porta do banco" type="number" value={d.port} onChange={(e) => change(i, { port: Number(e.target.value) || 0 })} />
              </label>
              <label className="field">
                <span className="field-label">Nome do banco</span>
                <input className="mono" aria-label="Nome do banco" value={d.database} placeholder="loja" spellCheck={false} onChange={(e) => change(i, { database: e.target.value })} />
              </label>
              <label className="field">
                <span className="field-label">Usuário do banco</span>
                <input className="mono" aria-label="Usuário do banco" value={d.user} spellCheck={false} onChange={(e) => change(i, { user: e.target.value })} />
              </label>
              <button type="button" className="ghost" aria-label="Remover banco" onClick={() => set("databases", form.databases.filter((_, j) => j !== i))}>
                <IconTrash size={14} />
              </button>
            </div>
            <div className="row">
              <label className="field grow">
                <span className="field-label">Senha (vai para o cofre do sistema ao salvar)</span>
                <input
                  type="password"
                  aria-label="Senha do banco"
                  autoComplete="new-password"
                  value={passwords[i] ?? ""}
                  placeholder={stored ? "•••••• guardada no cofre (digite para trocar)" : "senha do usuário do banco"}
                  onChange={(e) => setPasswords({ ...passwords, [i]: e.target.value })}
                />
              </label>
              {stored && (
                <span className="status-badge on">
                  <IconShield size={11} /> senha no cofre
                </span>
              )}
              {stored && (
                <button type="button" className="ghost" onClick={() => void clear(d.id)}>
                  Apagar senha
                </button>
              )}
            </div>
            <label className="field">
              <span className="field-label">Colunas mascaradas (nomes ou pedaços de nome, separados por vírgula)</span>
              <MaskField value={d.mask_columns} onChange={(mask_columns) => change(i, { mask_columns })} />
            </label>
            <label className="check small">
              <input type="checkbox" checked={d.mask_emails} onChange={(e) => change(i, { mask_emails: e.target.checked })} />
              Mascarar e-mails (colunas de e-mail e endereços dentro do texto)
            </label>
          </div>
        );
      })}
      {form.databases.length < 5 && (
        <button type="button" className="dashed" onClick={() => set("databases", [...form.databases, { ...NEW_DB }])}>
          <IconPlus size={13} />
          Adicionar banco
        </button>
      )}
    </section>
  );
}

function StepSecurity({ form, set }: { form: ServerInput; set: SetField }) {
  return (
    <div className="stack">
      <section className="wizard-section">
        <h3>O que o SheepDesk faz neste servidor</h3>
        <ul className="small security-list">
          <li>Só operações fixas de leitura: logs (docker, journalctl, lista e tail nas pastas de log), status (disco, memória, containers, serviços, commit), arquivos de texto nas pastas liberadas e consultas SELECT ao banco em sessão somente leitura.</li>
          <li>Nenhum comando livre, nada escrito no servidor, nenhuma senha ou chave de SSH guardada. A senha do banco fica no cofre do sistema.</li>
          <li>SSH sem TTY, sem encaminhar o seu agente, com a impressão digital confirmada e uma conexão única, que só abre quando você clica em Conectar e fecha em Desconectar, ao sair do app ou depois de 30 min sem uso. Nada reconecta sozinho.</li>
          <li>Senhas, tokens e chaves que aparecem na saída são escondidos; colunas sensíveis do banco são mascaradas.</li>
          <li>Cada consulta fica no registro de auditoria (tipo, servidor, resultado e tamanho; nunca o conteúdo).</li>
          <li>"Desconectar tudo" fecha as conexões e bloqueia novas até você religar.</li>
        </ul>
      </section>
      <section className={"wizard-section ai-box" + (form.ai_allowed ? " on" : "")}>
        <label className="check">
          <input type="checkbox" checked={form.ai_allowed} onChange={(e) => set("ai_allowed", e.target.checked)} />
          <b>Permitir que a IA veja dados deste servidor</b>
        </label>
        <p className="small">
          Desligada por padrão. Ligada, o botão <b>Investigar com IA</b> (aba Online) permite que a IA leia, pelas ferramentas fixas do SheepDesk, trechos de logs,
          arquivos de texto das pastas liberadas, o status e linhas de consultas SELECT ao banco deste servidor. Esse conteúdo é <b>enviado ao provedor de IA</b>{" "}
          (Anthropic, pelo Claude Code instalado neste computador), depois de esconder segredos e mascarar dados sensíveis.
          {form.environment === "producao" && " Em produção, isso significa enviar dados de produção a um serviço externo (cada investigação pede uma confirmação a mais)."}
        </p>
        <p className="small muted">
          A IA não recebe a sua chave SSH nem a senha do banco, não tem terminal e não escreve nada; cada leitura aparece na linha do tempo e na auditoria, com
          limite de leituras, de volume e de tempo por investigação.
        </p>
      </section>
    </div>
  );
}
