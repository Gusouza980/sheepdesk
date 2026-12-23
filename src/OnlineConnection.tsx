// Conexão única com o servidor: botão Conectar, estado (conectando, pausa, queda), aviso sobre
// bloqueio de firewall e o guia de VPN. O app só mostra os comandos: nunca os executa.
import { useEffect, useState, type ReactNode } from "react";
import { IconAlert, IconCheck, IconCopy, IconShield, IconUnplug } from "./Icons";
import { VIA_LABEL, ago, serversApi, splitError, vpnAddressHint, vpnGuide, type Server, type ServerInput, type Via } from "./servers";
import { tr } from "./i18n";

export function ViaBadge({ via }: { via: Via }) {
  if (via === "direto") return null;
  return (
    <span className="via-badge" title={tr.online.youRegisteredThisServerAsAccessed}>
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
        aria-label={tr.online.copyCommands}
        onClick={() => {
          void navigator.clipboard.writeText(text);
          setCopied(true);
          window.setTimeout(() => setCopied(false), 1500);
        }}
      >
        {copied ? <IconCheck size={13} /> : <IconCopy size={13} />}
        {copied ? tr.common.copied : tr.common.copy}
      </button>
    </div>
  );
}

const checkCommands = () => tr.online.onYourComputerWhatYourPublic;

/** Aviso sobre fail2ban/firewall: no cadastro (Direto) e junto do Conectar. */
export function FirewallNotice({ via, open = false }: { via: Via; open?: boolean }) {
  return (
    <div className="firewall-notice small">
      <div>
        <IconAlert size={14} />{" "}
        {tr.online.tooManySshConnectionsCanGet}{" "}
        {via === "direto" ? tr.online.reachingServerOverVpnReducesIt : tr.online.overVpnRiskIsLowerIf}
      </div>
      <details open={open}>
        <summary>{tr.online.howToCheckAndUnblockMy}</summary>
        <p className="muted">
          {tr.online.ifYouWereBlockedSshFrom}
        </p>
        <Commands text={checkCommands()} />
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
      <span className="field-label">{tr.online.howYouReachServer}</span>
      <div className="row">
        <div className="segmented" role="radiogroup" aria-label={tr.online.howYouReachServer}>
          <button type="button" role="radio" aria-checked={!vpn} className={vpn ? "" : "active"} onClick={() => set("via", "direto")}>
            {tr.online.directlyOverTheInternet}
          </button>
          <button type="button" role="radio" aria-checked={vpn} className={vpn ? "active" : ""} onClick={() => !vpn && set("via", "tailscale")}>
            {tr.online.overVpn}
          </button>
        </div>
        {vpn && (
          <div className="segmented" role="radiogroup" aria-label={tr.online.whichVpn}>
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
        <b>{tr.online.guide(VIA_LABEL[via])}</b> <span className="muted">{tr.online.youRunCommandsSheepdeskDoesNot}</span>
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
        <IconAlert size={13} /> {tr.online.allowingVpnRangeAppliesToEvery}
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
          <b>{tr.online.connected}</b>{" "}
          <span className="muted">
            {link.single
              ? tr.online.everythingGoesThroughThisSingleConnection
              : tr.online.onThisSystemEachReadOpens}
          </span>
        </span>
        <button type="button" disabled={busy} onClick={() => void run(() => serversApi.disconnect(server.id))}>
          <IconUnplug size={13} />
          {tr.online.disconnect}
        </button>
        {!link.single && <PerOperationNotice />}
      </div>
    );
  }

  const connecting = busy || link.state === "conectando";
  const paused = !connecting && link.state === "pausado" && left > 0;
  const { message, detail } = splitError(error ?? link.message);
  let title: ReactNode = <b>{tr.online.disconnected}</b>;
  let text = tr.online.sheepdeskOnlyConnectsWhenYouClick(ago(server.last_connected));
  if (connecting) {
    title = <b>{tr.common.connecting}</b>;
    text = tr.online.openingSingleSshConnectionItCan;
  } else if (paused) {
    title = <b>{link.message || tr.online.serverNotRespondingPaused}</b>;
    text = tr.online.connectAvailableAgainInRetryingNow(clock(left));
  } else if (link.ended === "queda") {
    title = <b>{tr.online.theConnectionDropped}</b>;
    text = tr.online.followAndAiInvestigationHaveStopped;
  } else if (link.ended === "inatividade") {
    title = <b>{tr.online.disconnectedDueToInactivity}</b>;
  } else if (link.ended === "sem_resposta") {
    title = <b>{tr.online.theServerStoppedResponding}</b>;
    text = tr.online.beforeConnectingAgainCheckWhetherYour;
  }
  const alert = paused || link.ended === "queda" || link.ended === "sem_resposta";

  return (
    <div className={"connect-bar" + (paused ? " paused" : alert ? " dropped" : "")} role="status">
      {connecting ? <span className="spinner" /> : alert ? <IconAlert size={16} /> : <span className="dot none" />}
      <span className="grow small">
        {title} <span className={alert ? "" : "muted"}>{text}</span>
      </span>
      <button type="button" className="primary" disabled={connecting || paused} onClick={() => void run(() => serversApi.connect(server.id))}>
        {connecting ? tr.common.connecting : paused ? tr.online.connectIn(clock(left)) : tr.online.connect}
      </button>
      {connecting && (
        <button type="button" className="ghost" onClick={() => void serversApi.disconnect(server.id).then(changed, changed)}>
          {tr.common.cancel}
        </button>
      )}
      {!connecting && (error !== null || (link.ended === "queda" && detail)) && (
        <div className="connect-error small" role="alert">
          {error !== null && <div className="danger-text">{message}</div>}
          {detail && (
            <details className="muted">
              <summary>{tr.online.technicalDetails}</summary>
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
      <IconAlert size={14} /> {tr.online.thereIsNoSingleConnectionOn}
    </div>
  );
}
