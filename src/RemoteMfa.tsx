import { invoke } from "@tauri-apps/api/core";
import { FormEvent, useState } from "react";
import { tr } from "./i18n";

export type Mfa = "unknown" | "on" | "off";

type Run = (command: string, args?: Record<string, unknown>) => Promise<boolean>;
type Enroll = { factor: string; secret: string; qr: string[] };

/** O código de 6 números do autenticador. */
export function CodeField({ value, onChange }: { value: string; onChange: (code: string) => void }) {
  return (
    <label>
      {tr.remote.authenticatorCode}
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
        title={tr.remote.n6Digits}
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
    <svg className="mfa-qr" viewBox={`-4 -4 ${side} ${side}`} role="img" aria-label={tr.remote.qrCodeForAuthenticator} shapeRendering="crispEdges">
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
      <strong>{tr.remote.twoStepVerification}</strong>
      <p className="muted small">{tr.remote.openYourAuthenticatorAppAndEnter}</p>
      <CodeField value={code} onChange={setCode} />
      <p className="muted small">{tr.remote.lostYourAuthenticatorProjectOwnerCan}</p>
      <div className="row end">
        <button type="button" className="ghost" disabled={busy} onClick={() => void run("remote_sign_in_cancel")}>
          {tr.common.back}
        </button>
        <button type="submit" className="primary" disabled={busy || code.length !== 6}>
          {busy ? tr.remote.verifying : tr.remote.signIn}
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
      onError(tr.remote.couldNotCopySelectCodeAnd);
    }
  }

  return (
    <div className="card stack" id="remote-mfa">
      <div className="row between">
        <strong>{tr.remote.twoStepVerification}</strong>
        <span className="small">{mfa === "on" ? tr.remote.on2 : mfa === "off" ? tr.remote.off2 : tr.remote.verifying}</span>
      </div>
      {mfa === "on" && !removing && (
        <>
          <p className="muted small">
            {tr.remote.signingInFromYourPhoneOr}
          </p>
          <div className="row end">
            <button type="button" className="ghost" disabled={busy} onClick={() => { setCode(""); setRemoving(true); }}>
              {tr.remote.turnOff}
            </button>
          </div>
        </>
      )}
      {mfa === "on" && removing && (
        <form className="stack remote-form" onSubmit={disable}>
          <p className="small">{tr.remote.withoutItPasswordAloneIsOnce}</p>
          <CodeField value={code} onChange={setCode} />
          <div className="row end">
            <button type="button" className="ghost" disabled={busy} onClick={() => setRemoving(false)}>
              {tr.common.cancel}
            </button>
            <button type="submit" className="stop" disabled={busy || code.length !== 6}>
              {tr.remote.turnOff}
            </button>
          </div>
        </form>
      )}
      {mfa !== "on" && !enroll && (
        <>
          <p className="muted small">
            {tr.remote.recommendedWithItLeakedPasswordIs}
          </p>
          <div className="row end">
            <button type="button" className="primary" disabled={busy || starting || mfa === "unknown"} onClick={() => void start()}>
              {starting ? tr.common.preparing : tr.common.turnOn}
            </button>
          </div>
        </>
      )}
      {mfa !== "on" && enroll && (
        <form className="stack remote-form" onSubmit={activate}>
          <p className="small">
            {tr.remote.n1ScanQrCodeWithYour}
          </p>
          <div className="mfa-enroll">
            <Qr rows={enroll.qr} />
            <div className="stack">
              <span className="muted small">{tr.remote.cantScanItEnterThisCode}</span>
              <code className="mfa-secret">{enroll.secret.match(/.{1,4}/g)?.join(" ")}</code>
              <div className="row">
                <button type="button" onClick={() => void copy(enroll.secret)}>
                  {copied ? tr.common.copied : tr.remote.copyCode}
                </button>
              </div>
              <span className="muted small">{tr.remote.itIsShownOnlyNowDo}</span>
            </div>
          </div>
          <p className="small">{tr.remote.n2Enter6DigitCodeApp}</p>
          <CodeField value={code} onChange={setCode} />
          <div className="row end">
            <button type="button" className="ghost" disabled={busy} onClick={() => void cancel()}>
              {tr.common.cancel}
            </button>
            <button type="submit" className="primary" disabled={busy || code.length !== 6}>
              {busy ? tr.remote.verifying : tr.remote.confirmAndTurnOn}
            </button>
          </div>
        </form>
      )}
    </div>
  );
}
