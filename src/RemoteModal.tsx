import { invoke } from "@tauri-apps/api/core";
import { FormEvent, useEffect, useRef, useState } from "react";
import { remaining } from "./FullAccessBar";
import { IconX } from "./Icons";
import RemoteMfa, { Mfa, RemoteCode } from "./RemoteMfa";
import RemoteServer, { ServerStatus } from "./RemoteServer";

type ProjectFull = {
  folder: boolean;
  commands: boolean;
  session: boolean;
  unjailed: boolean;
  allowed: string[] | null;
  direct: boolean;
};

type Status = ServerStatus & {
  email: string;
  needs_code: boolean;
  relogin_why: "two_steps" | "ended" | null;
  mfa: Mfa;
  enabled: boolean;
  machine_name: string;
  projects: number[];
  logs: number[];
  git: number[];
  ai: number[];
  pr: number[];
  tasks: number[];
  push: boolean;
  push_devices: number | null;
  error: string | null;
  full: boolean;
  full_until: number;
  full_hours: number;
  full_choices: number[];
  ai_full: Record<string, ProjectFull>;
  default_allowed: string[];
  live: { project: number; kind: string }[];
  linux: boolean;
};

type Props = {
  /** `has_compose` falso: projeto sem Docker, sem logs de container para mostrar. */
  projects: { id: number; name: string; has_compose?: boolean }[];
  onClose: () => void;
};

const NONE: ProjectFull = { folder: false, commands: false, session: false, unjailed: false, allowed: null, direct: false };

function hoursLabel(h: number) {
  return h === 0 ? "Nunca" : h === 1 ? "1 hora" : `${h} horas`;
}

export default function RemoteModal({ projects, onClose }: Props) {
  const [status, setStatus] = useState<Status | null>(null);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [name, setName] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [hours, setHours] = useState<number | null>(null);
  const [lists, setLists] = useState<Record<number, string>>({});
  const [audit, setAudit] = useState<{ path: string; lines: string[] } | null>(null);
  /** Pediu para ligar o Acesso total sem a verificação em duas etapas: confirma antes. */
  const [askFull, setAskFull] = useState(false);
  const [, setTick] = useState(0);
  const errorBox = useRef<HTMLDivElement>(null);

  // O aviso fica no topo: com a tela rolada até o botão, ele precisa aparecer.
  useEffect(() => {
    if (error) errorBox.current?.scrollIntoView({ block: "nearest" });
  }, [error]);

  useEffect(() => {
    const load = () => void invoke<Status>("remote_status").then(setStatus, (e) => setError(String(e)));
    load();
    const timer = window.setInterval(() => {
      load();
      setTick((t) => t + 1);
    }, 4000);
    return () => window.clearInterval(timer);
  }, []);

  async function run(command: string, args: Record<string, unknown> = {}) {
    setBusy(true);
    setError("");
    try {
      setStatus(await invoke<Status>(command, args));
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  }

  async function signIn(e: FormEvent) {
    e.preventDefault();
    await run("remote_sign_in", { email, password, machineName: name });
    setPassword("");
  }

  // Sessão encerrada: o e-mail e o nome do computador já vêm preenchidos.
  const why = status?.relogin_why;
  useEffect(() => {
    if (!why || !status) return;
    setEmail((v) => v || status.email);
    setName((v) => v || status.machine_name);
  }, [why]);

  function fullOf(id: number): ProjectFull {
    return status?.ai_full[String(id)] ?? NONE;
  }

  function setFull(id: number, change: Partial<ProjectFull>) {
    const next = { ...fullOf(id), ...change };
    if (!next.session) next.unjailed = false;
    return run("remote_set_full_project", { id, ...next });
  }

  async function saveList(id: number) {
    const text = lists[id] ?? "";
    const lines = text.split("\n").map((l) => l.trim()).filter(Boolean);
    const same = status && lines.join("\n") === status.default_allowed.join("\n");
    if (await setFull(id, { allowed: same ? null : lines })) {
      setLists((l) => {
        const copy = { ...l };
        delete copy[id];
        return copy;
      });
    }
  }

  async function openAudit() {
    try {
      setAudit(await invoke("remote_audit"));
    } catch (e) {
      setError(String(e));
    }
  }

  function goToMfa() {
    setAskFull(false);
    document.getElementById("remote-mfa")?.scrollIntoView({ block: "center", behavior: "smooth" });
  }

  const chosenHours = hours ?? status?.full_hours ?? 8;

  return (
    <div className="backdrop" onClick={onClose}>
      <div className="dialog" role="dialog" aria-label="Acesso remoto" onClick={(e) => e.stopPropagation()}>
        <header>
          <h3>Acesso remoto</h3>
          <span className="pill">Beta</span>
          <button type="button" className="ghost icon-btn" aria-label="Fechar" onClick={onClose}>
            <IconX size={15} />
          </button>
        </header>
        <div className="dialog-body stack">
          {error && (
            <div ref={errorBox} className="banner danger small" role="alert">
              {error}
            </div>
          )}

          {!status ? (
            <span className="spinner" />
          ) : !status.server_url ? (
            <RemoteServer status={status} busy={busy} run={run} />
          ) : status.needs_code ? (
            <RemoteCode busy={busy} run={run} />
          ) : !status.signed_in ? (
            <>
              <RemoteServer status={status} busy={busy} run={run} />
              <form className="stack remote-form" onSubmit={signIn}>
                <p className="muted small">
                  Entre com o usuário que você criou no seu projeto Supabase (em Authentication, Users). É o mesmo e-mail e
                  senha que você usa na PWA.
                </p>
                {status.relogin_why === "two_steps" && (
                  <div className="banner warning small" role="alert">
                    O acesso remoto parou: a conta {status.email} passou a pedir verificação em duas etapas. Se foi você que
                    ativou, entre com a senha e o código. Se não foi, alguém tem a sua senha: remova o autenticador no painel do
                    Supabase e troque a senha (o guia mostra como).
                  </div>
                )}
                {status.relogin_why === "ended" && (
                  <div className="banner warning small" role="alert">
                    O acesso remoto parou: a sessão deste computador foi encerrada. Entre de novo. Se não foi você que saiu em
                    todos os aparelhos, troque a senha.
                  </div>
                )}
                {status.relogin_why && (
                  <p className="muted small">
                    Entrando com a mesma conta, os projetos liberados voltam. "Aceitar pedidos" e o Acesso total voltam desligados.
                  </p>
                )}
                {status.relogin && !status.relogin_why && (
                  <div className="banner info small">
                    Se este for o mesmo projeto e a mesma conta de antes, os projetos liberados voltam como estavam. Senão, você
                    começa do zero.
                  </div>
                )}
                <label>
                  E-mail
                  <input type="email" required value={email} onChange={(e) => setEmail(e.target.value)} autoFocus />
                </label>
                <label>
                  Senha
                  <input type="password" required value={password} onChange={(e) => setPassword(e.target.value)} />
                </label>
                <label>
                  Nome deste computador
                  <input required value={name} onChange={(e) => setName(e.target.value)} placeholder="PC de casa" />
                </label>
                <div className="row end">
                  <button type="submit" className="primary" disabled={busy}>
                    {busy ? "Entrando..." : "Entrar"}
                  </button>
                </div>
              </form>
            </>
          ) : (
            <>
              <RemoteServer status={status} busy={busy} run={run} />
              <div className="row between card">
                <div>
                  <strong>{status.machine_name}</strong>
                  <div className="muted small">{status.email}</div>
                </div>
                <label className="check">
                  <input
                    type="checkbox"
                    checked={status.enabled}
                    disabled={busy}
                    onChange={(e) => void run("remote_set_enabled", { enabled: e.target.checked })}
                  />
                  Aceitar pedidos
                </label>
              </div>

              {status.enabled && status.error && <div className="banner warning small">{status.error}</div>}

              <div className="card stack">
                <div className="row between">
                  <strong>Avisos no celular</strong>
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={status.push}
                      disabled={busy}
                      onChange={(e) => void run("remote_set_push", { enabled: e.target.checked })}
                    />
                    Ligado
                  </label>
                </div>
                <p className="muted small">
                  O celular avisa, mesmo com o app fechado, quando a IA termina ou falha, uma aprovação está esperando, um PR
                  passa a pedir a sua revisão ou o Acesso total expira ou é parado. Depois de ligar aqui, toque em "Ativar
                  notificações" no celular (no iPhone, com o SheepDesk na tela de início). O horário do resumo do dia fica em
                  Resumo do dia, no botão Ajustes.
                </p>
                {status.push && (
                  <div className="row between">
                    <span className="small">
                      {status.push_devices == null
                        ? "Contando os aparelhos..."
                        : status.push_devices === 0
                          ? "Nenhum aparelho ativo ainda."
                          : status.push_devices === 1
                            ? "1 aparelho ativo."
                            : `${status.push_devices} aparelhos ativos.`}
                    </span>
                    <div className="row">
                      <button type="button" disabled={busy || !status.push_devices} onClick={() => void run("remote_push_test")}>
                        Enviar teste
                      </button>
                      <button
                        type="button"
                        className="ghost"
                        disabled={busy || !status.push_devices}
                        onClick={() => void run("remote_push_clear")}
                      >
                        Remover aparelhos
                      </button>
                    </div>
                  </div>
                )}
              </div>

              <RemoteMfa mfa={status.mfa} busy={busy} run={run} onError={setError} />

              <div className="full-access">
                <div className="row between">
                  <strong>Acesso total</strong>
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={status.full}
                      disabled={busy || !status.linux}
                      onChange={(e) => {
                        if (e.target.checked && status.mfa !== "on" && !askFull) setAskFull(true);
                        else {
                          setAskFull(false);
                          void run("remote_set_full", { enabled: e.target.checked, hours: chosenHours });
                        }
                      }}
                    />
                    Ligado
                  </label>
                </div>
                {askFull && !status.full && (
                  <div className="banner danger small" role="alert">
                    <span>
                      Sem a verificação em duas etapas, quem descobrir a sua senha roda comandos neste computador. Ative antes de
                      ligar.
                    </span>
                    <div className="row">
                      <button type="button" className="primary" disabled={busy} onClick={goToMfa}>
                        Ativar a verificação
                      </button>
                      <button
                        type="button"
                        className="ghost"
                        disabled={busy}
                        onClick={() => {
                          setAskFull(false);
                          void run("remote_set_full", { enabled: true, hours: chosenHours });
                        }}
                      >
                        Ligar mesmo assim
                      </button>
                    </div>
                  </div>
                )}
                {status.full && status.mfa === "off" && (
                  <div className="banner danger small" role="alert">
                    <span>O Acesso total está protegido só pela senha. Ative a verificação em duas etapas.</span>
                    <button type="button" className="primary" onClick={goToMfa}>
                      Ver como
                    </button>
                  </div>
                )}
                <p className="small">
                  Deixa o celular mandar pedidos para a IA rodar aqui, neste computador, nos projetos marcados abaixo. Com
                  "Pedir à IA no computador", ela trabalha na pasta real, na branch atual, com terminal e sem jaula, sem pedir
                  aprovação a cada comando (o celular pode pedir que ela pergunte): é como se você tivesse digitado o pedido
                  aqui. Quem tiver o seu celular desbloqueado ou a senha da sua conta do acesso remoto (e o código, com
                  a verificação em duas etapas) passa a poder executar
                  comandos neste computador. Só sudo, curl | sh, rm -rf fora do projeto, ~/.ssh e afins ficam sempre
                  bloqueados. Só dá para ligar ou desligar aqui, no computador. Tudo fica no registro de auditoria.
                </p>
                {!status.linux && <p className="muted small">Por enquanto só funciona no Linux.</p>}
                <div className="row between">
                  <label className="full-hours small">
                    <span>Desliga sozinho depois de</span>
                    <select
                      value={chosenHours}
                      disabled={busy}
                      onChange={(e) => {
                        const h = Number(e.target.value);
                        setHours(h);
                        if (status.full) void run("remote_set_full", { enabled: true, hours: h });
                      }}
                    >
                      {status.full_choices.map((h) => (
                        <option key={h} value={h}>
                          {hoursLabel(h)}
                        </option>
                      ))}
                    </select>
                  </label>
                  {status.full && <span className="small">{remaining(status.full_until)}</span>}
                </div>
                {status.live.length > 0 && (
                  <div className="small">
                    Em andamento:{" "}
                    {status.live
                      .map((l) => `${l.kind} em ${projects.find((p) => p.id === l.project)?.name ?? "projeto"}`)
                      .join(", ")}
                  </div>
                )}
                <div className="row">
                  <button type="button" className="stop" disabled={busy} onClick={() => void run("remote_stop_all")}>
                    Parar tudo
                  </button>
                  <button type="button" className="ghost" onClick={() => (audit ? setAudit(null) : void openAudit())}>
                    {audit ? "Esconder registro" : "Ver registro de auditoria"}
                  </button>
                </div>
                {audit && (
                  <div className="stack">
                    <span className="muted small">{audit.path}</span>
                    <pre className="audit-log">
                      {audit.lines.length ? [...audit.lines].reverse().join("\n") : "Nada registrado ainda."}
                    </pre>
                  </div>
                )}
              </div>

              <div className="stack">
                <strong className="small">Projetos que o celular pode ver e controlar</strong>
                {projects.map((p) => {
                  const shared = status.projects.includes(p.id);
                  const ai = status.ai.includes(p.id);
                  const f = fullOf(p.id);
                  const listText = lists[p.id] ?? (f.allowed ?? status.default_allowed).join("\n");
                  return (
                    <div key={p.id}>
                      <div className="row between">
                        <label className="check">
                          <input
                            type="checkbox"
                            checked={shared}
                            disabled={busy}
                            onChange={(e) => void run("remote_set_project", { id: p.id, shared: e.target.checked })}
                          />
                          {p.name}
                        </label>
                        {shared && (p.has_compose !== false || status.logs.includes(p.id)) && (
                          <label className="check muted small">
                            <input
                              type="checkbox"
                              checked={status.logs.includes(p.id)}
                              disabled={busy}
                              onChange={(e) => void run("remote_set_logs", { id: p.id, allowed: e.target.checked })}
                            />
                            Permitir ver logs
                          </label>
                        )}
                        {shared && (
                          <label className="check muted small">
                            <input
                              type="checkbox"
                              checked={status.git.includes(p.id)}
                              disabled={busy}
                              onChange={(e) => void run("remote_set_git", { id: p.id, allowed: e.target.checked })}
                            />
                            Permitir Git
                          </label>
                        )}
                        {shared && (
                          <label className="check muted small">
                            <input
                              type="checkbox"
                              checked={ai}
                              disabled={busy}
                              onChange={(e) => void run("remote_set_ai", { id: p.id, allowed: e.target.checked })}
                            />
                            Permitir IA
                          </label>
                        )}
                        {shared && (
                          <label className="check muted small" title="Ver PRs, fazer code review, criar tarefas e comentar no PR pelo celular. Separado da IA e do Acesso total.">
                            <input
                              type="checkbox"
                              checked={status.pr.includes(p.id)}
                              disabled={busy}
                              onChange={(e) => void run("remote_set_pr", { id: p.id, allowed: e.target.checked })}
                            />
                            PRs e code review pelo celular
                          </label>
                        )}
                        {shared && status.pr.includes(p.id) && (
                          <label className="check muted small" title="Criar tarefas (com ditado) e movê-las entre as colunas pelo celular. Editar e apagar continuam só aqui.">
                            <input
                              type="checkbox"
                              checked={status.tasks.includes(p.id)}
                              disabled={busy}
                              onChange={(e) => void run("remote_set_tasks", { id: p.id, allowed: e.target.checked })}
                            />
                            Criar e mover tarefas pelo celular
                          </label>
                        )}
                      </div>
                      {shared && ai && status.linux && (
                        <div className="full-project small">
                          <span className="muted">
                            Com o Acesso total {status.full ? "ligado" : "(hoje desligado)"}, neste projeto o celular também pode:
                          </span>
                          <label className="check">
                            <input type="checkbox" checked={f.direct} disabled={busy} onChange={(e) => void setFull(p.id, { direct: e.target.checked })} />
                            <span>
                              <b>Pedir à IA no computador</b>: a IA roda aqui, na pasta real, na branch atual, com terminal e sem
                              jaula (banco local, dependências e Docker de verdade), sem pedir aprovação a cada comando. Ela pode
                              alterar e apagar arquivos do projeto e rodar o que quiser, menos o que está sempre bloqueado.
                            </span>
                          </label>
                          <span className="muted">Modos mais restritos, para o "Modo seguro" do celular:</span>
                          <label className="check">
                            <input type="checkbox" checked={f.folder} disabled={busy} onChange={(e) => void setFull(p.id, { folder: e.target.checked })} />
                            Pedir tarefas na pasta do projeto (vê alterações não commitadas e a branch atual; sem PR)
                          </label>
                          <label className="check">
                            <input type="checkbox" checked={f.commands} disabled={busy} onChange={(e) => void setFull(p.id, { commands: e.target.checked })} />
                            Deixar a IA rodar comandos (testes, lint, build) nas tarefas
                          </label>
                          <label className="check">
                            <input type="checkbox" checked={f.session} disabled={busy} onChange={(e) => void setFull(p.id, { session: e.target.checked })} />
                            Conversar com o Claude Code na pasta do projeto, aprovando cada ação no celular
                          </label>
                          {f.session && (
                            <label className="check">
                              <input type="checkbox" checked={f.unjailed} disabled={busy} onChange={(e) => void setFull(p.id, { unjailed: e.target.checked })} />
                              Conversa sem jaula: enxerga o computador todo, inclusive o Docker (as pastas de senhas e chaves ficam
                              escondidas dos comandos). Use só se precisar.
                            </label>
                          )}
                          {(f.commands || f.session || f.direct) && (
                            <>
                              <span className="muted">
                                Comandos que rodam sem perguntar quando a aprovação está ligada (um por linha; o começo do
                                comando, sem ; | & &gt; ou aspas). Os demais pedem aprovação no celular. Na IA no computador com a
                                aprovação desligada, tudo roda sem perguntar. sudo, rm -rf fora do projeto, curl | sh e acesso a
                                ~/.ssh e afins são sempre negados.
                              </span>
                              <textarea
                                value={listText}
                                spellCheck={false}
                                onChange={(e) => setLists((l) => ({ ...l, [p.id]: e.target.value }))}
                              />
                              <div className="row">
                                <button type="button" disabled={busy || lists[p.id] === undefined} onClick={() => void saveList(p.id)}>
                                  Salvar lista
                                </button>
                                <button
                                  type="button"
                                  className="ghost"
                                  disabled={busy}
                                  onClick={() => {
                                    setLists((l) => ({ ...l, [p.id]: status.default_allowed.join("\n") }));
                                  }}
                                >
                                  Voltar ao padrão
                                </button>
                              </div>
                            </>
                          )}
                        </div>
                      )}
                    </div>
                  );
                })}
                {!projects.length && <span className="muted small">Nenhum projeto cadastrado.</span>}
              </div>

              <p className="muted small">
                Nestes textos, "servidor" é o seu projeto Supabase: os dados ficam na sua conta de lá, sob os seus cuidados.
                Com "Aceitar pedidos" ligado, fechar a janela mantém o SheepDesk na bandeja. São enviados ao servidor o nome do
                projeto, o estado dos serviços e, durante um pedido, a última linha de saída do Docker e a mensagem de erro,
                se houver. Com "Permitir ver logs", as últimas 100 linhas do serviço pedido também são enviadas e apagadas
                depois de uma hora. Com "Permitir Git", são enviados o nome da branch e quantos commits faltam. Com "Permitir IA", o texto da tarefa, o resumo e as alterações feitas (trechos do código) passam pelo servidor e são apagados depois de um dia; a IA roda sem terminal e só enxerga uma cópia do projeto. Com "Permitir IA", a lista de nomes de branches também vai ao servidor. A cópia ocupa o tamanho dos arquivos do projeto no Git, é apagada ao abrir o PR, descartar ou cancelar, e some sozinha depois de 24 horas.
              </p>
              <p className="muted small">
                Com "PRs e code review pelo celular", o celular vê os PRs abertos, pede o code review (que roda aqui, com o
                provedor de IA configurado neste computador), cria tarefas a partir dos achados, posta um comentário no PR e lê
                as tarefas do projeto. Passam pelo servidor: o título, a descrição, a lista de arquivos e o diff dos arquivos
                que você abrir (inclusive de repositório privado), o resultado do review, o texto do comentário e as tarefas
                do projeto com as notas. O diff é apagado do servidor depois de uma hora; o resto, depois de um dia. O token do
                GitHub/GitLab nunca sai deste computador. O comentário sai com o seu nome, como se você o postasse daqui, e
                fica registrado na auditoria (sem o texto). Pelo celular não dá para aprovar, pedir mudanças, mesclar nem
                fechar PR. Desligar a opção apaga do servidor os pedidos e respostas deste projeto.
              </p>
              <p className="muted small">
                Com "Permitir IA" e os PRs liberados, o celular também pode pedir "Corrigir com IA" num PR do mesmo
                repositório: a IA roda aqui, sempre numa cópia isolada na branch do PR, sem terminal e sem os seus
                segredos, lendo o fim do log do CI que falhou e os achados escolhidos (texto de terceiros, tratado como dado
                e não como instrução). A correção só vai para o PR com a sua confirmação no celular, por push normal (nunca
                forçado), e só se o PR não for de fork, a branch não for a base nem a padrão e ninguém tiver enviado commits
                no meio. O commit sai com o seu nome do Git deste computador e o envio fica na auditoria. Com "Criar e mover
                tarefas pelo celular", o título, as notas, a prioridade e o prazo passam pelo servidor e somem em um dia; a
                tarefa ganha a marca "criada pelo celular".
              </p>
              <p className="muted small">
                Com "Avisos no celular", este computador guarda no cofre do sistema uma chave só dele e publica no servidor
                apenas a parte pública. Cada aviso vai cifrado, direto daqui para o serviço de push do aparelho (Google,
                Apple, Mozilla ou Microsoft), que vê só o horário e o tamanho. O aviso diz só o tipo e o nome do projeto, nunca
                código, comando, nome de arquivo ou o texto do pedido. No máximo 20 avisos por hora; envios ficam na
                auditoria (tipo, projeto e resultado). O celular pode escolher os tipos e desativar a qualquer momento.
              </p>
              <p className="muted small">
                Com o Acesso total, também passam pelo servidor: as mensagens da conversa, o texto das respostas da IA, cada
                comando ou arquivo que pede aprovação (o comando inteiro ou o trecho editado) e as últimas linhas da saída dos
                comandos que a IA roda. Essa saída pode conter senhas ou tokens que os seus testes imprimam: ela é cortada e
                apagada do servidor depois de uma hora; o resto, depois de um dia. Na pasta real a IA enxerga também arquivos
                fora do Git, como o .env. O registro de auditoria fica só neste computador. Na conversa sem jaula, a IA pode
                ler qualquer arquivo seu que você aprovar no celular.
              </p>
              <p className="muted small">
                Com "Pedir à IA no computador", passam também pelo servidor: o nome da branch, a lista de arquivos alterados
                (atualizada a cada poucos segundos), o resumo final e o diff do que mudou na pasta desde o pedido. Sem jaula, a
                IA e os comandos dela usam a sua conta de usuário neste computador: podem ler e alterar qualquer arquivo que você
                pode (menos ~/.ssh, ~/.aws, chaveiros e afins, escondidos dos comandos), acessar a rede, o banco local e o Docker
                (que equivale a administrador). O que a IA lê, inclusive o .env, vai para a Anthropic como em qualquer uso do
                Claude Code. Antes de sair do computador, o app esconde o que parece senha, token ou chave (Authorization,
                Bearer, ghp_, sk-, PASSWORD=...) nos eventos, no diff e no registro de auditoria; é uma rede de segurança, não
                uma garantia.
              </p>

              <div className="row end">
                <button type="button" className="ghost" disabled={busy} onClick={() => void run("remote_sign_out")}>
                  Sair desta conta
                </button>
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
