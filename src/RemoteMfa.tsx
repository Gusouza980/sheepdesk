import { invoke } from "@tauri-apps/api/core";
import { FormEvent, useState } from "react";

export type Mfa = "unknown" | "on" | "off";

type Run = (command: string, args?: Record<string, unknown>) => Promise<boolean>;
type Enroll = { factor: string; secret: string; qr: string[] };

/** O código de 6 números do autenticador. */
export function CodeField({ value, onChange }: { value: string; onChange: (code: string) => void }) {
  return (
    <label>
      Código do autenticador
      <input
        className="mfa-code"
        required
        autoFocus
        value={value}
        onChange={(e) => onChange(e.target.value.replace(/\D/g, "").slice(0, 6))}
        inputMode="numeric"
        autoComplete="one-time-code"
        pattern="[0-9]{6}"
        placeholder="000000"
        title="6 números"
      />
    </label>
  );
}

/** Desenha o QR a partir de uma grade de 0 e 1: nada vindo do servidor vira SVG ou HTML. */
function Qr({ rows }: { rows: string[] }) {
  const path = rows
    .flatMap((row, y) => [...row].map((cell, x) => (cell === "1" ? `M${x} ${y}h1v1h-1z` : "")))
    .join("");
  const side = rows.length + 8;
  return (
    <svg className="mfa-qr" viewBox={`-4 -4 ${side} ${side}`} role="img" aria-label="QR code para o autenticador" shapeRendering="crispEdges">
      <rect x="-4" y="-4" width={side} height={side} fill="#fff" />
      <path d={path} fill="#000" />
    </svg>
  );
}

/** Segundo passo do login: a senha já foi aceita. */
export function RemoteCode({ busy, run }: { busy: boolean; run: Run }) {
  const [code, setCode] = useState("");
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!(await run("remote_sign_in_code", { code }))) setCode("");
  }
  return (
    <form className="stack remote-form" onSubmit={submit}>
      <strong>Verificação em duas etapas</strong>
      <p className="muted small">Abra o aplicativo autenticador e digite o código de 6 números do SheepDesk.</p>
      <CodeField value={code} onChange={setCode} />
      <p className="muted small">Perdeu o autenticador? O dono do projeto remove a verificação pelo painel do Supabase. O guia mostra como.</p>
      <div className="row end">
        <button type="button" className="ghost" disabled={busy} onClick={() => void run("remote_sign_in_cancel")}>
          Voltar
        </button>
        <button type="submit" className="primary" disabled={busy || code.length !== 6}>
          {busy ? "Conferindo..." : "Entrar"}
        </button>
      </div>
    </form>
  );
}

/** Ativar e desativar a verificação em duas etapas da conta. */
export default function RemoteMfa({ mfa, busy, run, onError }: { mfa: Mfa; busy: boolean; run: Run; onError: (text: string) => void }) {
  const [enroll, setEnroll] = useState<Enroll | null>(null);
  const [starting, setStarting] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [code, setCode] = useState("");
  const [copied, setCopied] = useState(false);

  async function start() {
    setStarting(true);
    setCode("");
    setCopied(false);
    onError("");
    try {
      setEnroll(await invoke<Enroll>("remote_mfa_enroll"));
    } catch (e) {
      onError(String(e));
    } finally {
      setStarting(false);
    }
  }

  async function activate(e: FormEvent) {
    e.preventDefault();
    if (enroll && (await run("remote_mfa_activate", { factor: enroll.factor, code }))) setEnroll(null);
    setCode("");
  }

  async function cancel() {
    const factor = enroll?.factor;
    setEnroll(null);
    if (factor) await run("remote_mfa_discard", { factor });
  }

  async function disable(e: FormEvent) {
    e.preventDefault();
    if (await run("remote_mfa_disable", { code })) setRemoving(false);
    setCode("");
  }

  async function copy(secret: string) {
    try {
      await navigator.clipboard.writeText(secret);
      setCopied(true);
    } catch {
      onError("Não consegui copiar. Selecione o código e copie.");
    }
  }

  return (
    <div className="card stack" id="remote-mfa">
      <div className="row between">
        <strong>Verificação em duas etapas</strong>
        <span className="small">{mfa === "on" ? "Ativa" : mfa === "off" ? "Desativada" : "Conferindo..."}</span>
      </div>
      {mfa === "on" && !removing && (
        <>
          <p className="muted small">
            Entrar pelo celular ou por outro computador pede, além da senha, o código do autenticador. Quem exige é o banco do
            seu projeto: só com a senha, ninguém lê os dados nem manda pedidos.
          </p>
          <div className="row end">
            <button type="button" className="ghost" disabled={busy} onClick={() => { setCode(""); setRemoving(true); }}>
              Desativar
            </button>
          </div>
        </>
      )}
      {mfa === "on" && removing && (
        <form className="stack remote-form" onSubmit={disable}>
          <p className="small">Sem ela, a senha sozinha volta a bastar para controlar o que você liberou. Confirme com o código.</p>
          <CodeField value={code} onChange={setCode} />
          <div className="row end">
            <button type="button" className="ghost" disabled={busy} onClick={() => setRemoving(false)}>
              Cancelar
            </button>
            <button type="submit" className="stop" disabled={busy || code.length !== 6}>
              Desativar
            </button>
          </div>
        </form>
      )}
      {mfa !== "on" && !enroll && (
        <>
          <p className="muted small">
            Recomendada. Com ela, uma senha vazada não basta para entrar: também é preciso o código de um aplicativo
            autenticador. O celular vai pedir para entrar de novo.
          </p>
          <div className="row end">
            <button type="button" className="primary" disabled={busy || starting || mfa === "unknown"} onClick={() => void start()}>
              {starting ? "Preparando..." : "Ativar"}
            </button>
          </div>
        </>
      )}
      {mfa !== "on" && enroll && (
        <form className="stack remote-form" onSubmit={activate}>
          <p className="small">
            1. Leia o QR code com o aplicativo autenticador. Prefira um que faça backup (Google Authenticator com conta, 1Password,
            Bitwarden, Ente Auth): se perder o celular sem backup, só o painel do Supabase resolve.
          </p>
          <div className="mfa-enroll">
            <Qr rows={enroll.qr} />
            <div className="stack">
              <span className="muted small">Não dá para ler? Digite este código no autenticador:</span>
              <code className="mfa-secret">{enroll.secret.match(/.{1,4}/g)?.join(" ")}</code>
              <div className="row">
                <button type="button" onClick={() => void copy(enroll.secret)}>
                  {copied ? "Copiado" : "Copiar código"}
                </button>
              </div>
              <span className="muted small">Ele só aparece agora. Não mostre a ninguém nem salve em texto aberto.</span>
            </div>
          </div>
          <p className="small">2. Digite o código de 6 números que o aplicativo mostra.</p>
          <CodeField value={code} onChange={setCode} />
          <div className="row end">
            <button type="button" className="ghost" disabled={busy} onClick={() => void cancel()}>
              Cancelar
            </button>
            <button type="submit" className="primary" disabled={busy || code.length !== 6}>
              {busy ? "Conferindo..." : "Confirmar e ativar"}
            </button>
          </div>
        </form>
      )}
    </div>
  );
}
