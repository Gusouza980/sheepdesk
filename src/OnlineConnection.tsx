// Conexão única com o servidor: botão Conectar, estado (conectando, pausa, queda), aviso sobre
// bloqueio de firewall e o guia de VPN. O app só mostra os comandos: nunca os executa.
import { useEffect, useState, type ReactNode } from "react";
import { IconAlert, IconCheck, IconCopy, IconShield, IconUnplug } from "./Icons";
import { VIA_LABEL, ago, serversApi, splitError, vpnAddressHint, vpnGuide, type Server, type ServerInput, type Via } from "./servers";

export function ViaBadge({ via }: { via: Via }) {
  if (via === "direto") return null;
  return (
    <span className="via-badge" title="Você cadastrou este servidor como acessado por VPN">
      <IconShield size={11} /> via VPN ({VIA_LABEL[via]})
    </span>
  );
}

/** Um bloco de comandos para copiar. */
function Commands({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="copy-commands">
      <pre className="mono">{text}</pre>
      <button
        type="button"
        className="ghost"
        aria-label="Copiar comandos"
        onClick={() => {
          void navigator.clipboard.writeText(text);
          setCopied(true);
          window.setTimeout(() => setCopied(false), 1500);
        }}
      >
        {copied ? <IconCheck size={13} /> : <IconCopy size={13} />}
        {copied ? "Copiado" : "Copiar"}
      </button>
    </div>
  );
}

const CHECK_COMMANDS = `# No SEU computador: qual é o seu IP público
curl -4 https://ifconfig.me

# No servidor, pelo console web do provedor (troque SEU_IP):
sudo fail2ban-client status sshd                  # lista os IPs bloqueados
sudo fail2ban-client set sshd unbanip SEU_IP      # libera
sudo ufw status numbered                          # procure DENY ou LIMIT na porta do SSH
# Só se o servidor usa CSF:
sudo csf -g SEU_IP                                # procura o IP nas regras
sudo csf -dr SEU_IP                               # tira do bloqueio permanente
sudo csf -tr SEU_IP                               # tira do bloqueio temporário`;

/** Aviso sobre fail2ban/firewall: no cadastro (Direto) e junto do Conectar. */
export function FirewallNotice({ via, open = false }: { via: Via; open?: boolean }) {
  return (
    <div className="firewall-notice small">
      <div>
        <IconAlert size={14} />{" "}
        <b>Muitas conexões SSH podem bloquear o seu IP.</b> O fail2ban ou o firewall (do servidor ou do provedor) pode entender várias conexões ou tentativas
        seguidas como ataque. O SheepDesk usa uma conexão só e não insiste sozinho, o que reduz o risco, mas não o elimina.{" "}
        {via === "direto" ? "Chegar ao servidor por VPN reduz mais." : "Na VPN o risco é menor se a faixa dela estiver liberada no servidor (veja o guia no cadastro)."}
      </div>
      <details open={open}>
        <summary>Como verificar e liberar o meu IP</summary>
        <p className="muted">
          Se você foi bloqueado, o SSH do seu computador também não entra: use o console web (terminal no navegador) do painel do provedor. Confira também se o painel
          tem um firewall próprio.
        </p>
        <Commands text={CHECK_COMMANDS} />
      </details>
    </div>
  );
}

/** Escolha de como chegar ao servidor, com o aviso (Direto) ou o guia (VPN). */
export function ReachField({ form, set }: { form: ServerInput; set: (key: "via", value: Via) => void }) {
  const vpn = form.via !== "direto";
  const hint = vpnAddressHint(form.via, form.host.trim());
  return (
    <div className="span-2 field">
      <span className="field-label">Como você chega ao servidor</span>
      <div className="row">
        <div className="segmented" role="radiogroup" aria-label="Como você chega ao servidor">
          <button type="button" role="radio" aria-checked={!vpn} className={vpn ? "" : "active"} onClick={() => set("via", "direto")}>
            Direto pela internet
          </button>
          <button type="button" role="radio" aria-checked={vpn} className={vpn ? "active" : ""} onClick={() => !vpn && set("via", "tailscale")}>
            Por VPN
          </button>
        </div>
        {vpn && (
          <div className="segmented" role="radiogroup" aria-label="Qual VPN">
            {(["tailscale", "wireguard"] as Via[]).map((v) => (
              <button key={v} type="button" role="radio" aria-checked={form.via === v} className={form.via === v ? "active" : ""} onClick={() => set("via", v)}>
                {VIA_LABEL[v]}
              </button>
            ))}
          </div>
        )}
      </div>
      {hint && (
        <div className="small warn-text">
          <IconAlert size={13} /> {hint}
        </div>
      )}
      {vpn ? <VpnGuide via={form.via} port={form.port || 22} /> : <FirewallNotice via="direto" />}
    </div>
  );
}

function VpnGuide({ via, port }: { via: Via; port: number }) {
  return (
    <details className="vpn-guide small" open>
      <summary>
        <b>Guia: {VIA_LABEL[via]}</b> <span className="muted">(você roda os comandos; o SheepDesk não instala nem configura nada)</span>
      </summary>
      <ol>
        {vpnGuide(via, port).map((s) => (
          <li key={s.title}>
            <b>{s.title}</b>
            {s.text && <p>{s.text}</p>}
            {s.commands && <Commands text={s.commands} />}
          </li>
        ))}
      </ol>
      <p className="warn-text">
        <IconAlert size={13} /> Liberar a faixa da VPN vale para <b>todos os aparelhos da sua rede VPN</b>, não só para este computador. Se a rede tem outras pessoas ou
        aparelhos, libere só o IP deste computador na VPN.
      </p>
    </details>
  );
}

/** Segundos que faltam, contando na tela a partir do que o backend informou. */
function useCountdown(seconds: number, done: () => void): number {
  const [left, setLeft] = useState(seconds);
  useEffect(() => {
    setLeft(seconds);
    if (seconds <= 0) return;
    const end = Date.now() + seconds * 1000;
    const timer = window.setInterval(() => {
      const now = Math.max(0, Math.ceil((end - Date.now()) / 1000));
      setLeft(now);
      if (now === 0) {
        window.clearInterval(timer);
        done();
      }
    }, 500);
    return () => window.clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [seconds]);
  return left;
}

const clock = (s: number) => (s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, "0")} s`);

/** Estado da conexão e o botão Conectar: o único lugar (com o assistente) que abre uma conexão. */
export function ConnectBar({ server, changed }: { server: Server; changed: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const link = server.link;
  const left = useCountdown(link.state === "pausado" ? link.retry_in : 0, changed);

  async function run(work: () => Promise<unknown>) {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
      changed();
    }
  }

  if (server.connected) {
    return (
      <div className="connect-bar on">
        <span className="dot on" />
        <span className="grow small">
          <b>Conectado.</b>{" "}
          <span className="muted">
            {link.single
              ? "Tudo passa por esta conexão única. Ela fecha em Desconectar, ao sair do app ou depois de 30 min sem uso."
              : "Neste sistema cada leitura abre a própria conexão SSH (veja o aviso abaixo)."}
          </span>
        </span>
        <button type="button" disabled={busy} onClick={() => void run(() => serversApi.disconnect(server.id))}>
          <IconUnplug size={13} />
          Desconectar
        </button>
        {!link.single && <PerOperationNotice />}
      </div>
    );
  }

  const connecting = busy || link.state === "conectando";
  const paused = !connecting && link.state === "pausado" && left > 0;
  const { message, detail } = splitError(error ?? link.message);
  let title: ReactNode = <b>Desconectado.</b>;
  let text = `O SheepDesk só conecta quando você clica em Conectar. Última conexão: ${ago(server.last_connected)}.`;
  if (connecting) {
    title = <b>Conectando...</b>;
    text = "Abrindo uma única conexão SSH. Pode levar até 25 s.";
  } else if (paused) {
    title = <b>{link.message || "Servidor não responde, pausado."}</b>;
    text = `Novo Conectar em ${clock(left)}. Insistir agora pode criar ou prolongar um bloqueio; a espera cresce a cada falha seguida.`;
  } else if (link.ended === "queda") {
    title = <b>A conexão caiu.</b>;
    text = "Seguir e a investigação por IA pararam. Nada é reconectado sozinho: clique em Conectar quando quiser.";
  } else if (link.ended === "inatividade") {
    title = <b>Desconectado por falta de uso.</b>;
  } else if (link.ended === "sem_resposta") {
    title = <b>O servidor parou de responder.</b>;
    text = "Antes de conectar de novo, vale conferir se o seu IP foi bloqueado.";
  }
  const alert = paused || link.ended === "queda" || link.ended === "sem_resposta";

  return (
    <div className={"connect-bar" + (paused ? " paused" : alert ? " dropped" : "")} role="status">
      {connecting ? <span className="spinner" /> : alert ? <IconAlert size={16} /> : <span className="dot none" />}
      <span className="grow small">
        {title} <span className={alert ? "" : "muted"}>{text}</span>
      </span>
      <button type="button" className="primary" disabled={connecting || paused} onClick={() => void run(() => serversApi.connect(server.id))}>
        {connecting ? "Conectando..." : paused ? `Conectar em ${clock(left)}` : "Conectar"}
      </button>
      {connecting && (
        <button type="button" className="ghost" onClick={() => void serversApi.disconnect(server.id).then(changed, changed)}>
          Cancelar
        </button>
      )}
      {!connecting && (error !== null || (link.ended === "queda" && detail)) && (
        <div className="connect-error small" role="alert">
          {error !== null && <div className="danger-text">{message}</div>}
          {detail && (
            <details className="muted">
              <summary>Detalhe técnico</summary>
              <code className="mono">{detail}</code>
            </details>
          )}
        </div>
      )}
      {!link.single && <PerOperationNotice />}
      {!connecting && <FirewallNotice via={server.via} open={paused} />}
    </div>
  );
}

/** Windows: o OpenSSH de lá não reaproveita a conexão. */
function PerOperationNotice() {
  return (
    <div className="firewall-notice small">
      <IconAlert size={14} /> <b>Neste sistema não há conexão única.</b> O OpenSSH do Windows não reaproveita a conexão: cada leitura abre uma ou mais conexões novas, o que
      aumenta o risco de bloqueio. O app espaça as leituras, desliga o Seguir e pausa depois de falhas, mas o recomendado aqui é usar VPN.
    </div>
  );
}
