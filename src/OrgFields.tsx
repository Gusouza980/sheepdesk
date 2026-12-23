import { useState } from "react";
import { tr } from "./i18n";

type Field = { value: string; onChange: (value: string) => void };

export function NameField({ value, onChange }: Field) {
  return (
    <label>
      {tr.org.yourName}
      <input required maxLength={80} value={value} onChange={(e) => onChange(e.target.value)} autoComplete="name" />
    </label>
  );
}

/** `fresh`: criando a conta (ou usando a que já existe). */
export function PasswordField({ value, onChange, fresh }: Field & { fresh?: boolean }) {
  const [shown, setShown] = useState(false);
  return (
    <div className="field">
      <label>
        {tr.org.password}
        <input
          required
          minLength={fresh ? 6 : undefined}
          type={shown ? "text" : "password"}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          autoComplete={fresh ? "new-password" : "current-password"}
        />
      </label>
      {fresh && <span className="muted small">{tr.org.passwordNew}</span>}
      <label className="check small">
        <input type="checkbox" checked={shown} onChange={(e) => setShown(e.target.checked)} />
        {tr.org.showPassword}
      </label>
    </div>
  );
}

export function ServerFields(props: { url: string; setUrl: (v: string) => void; apiKey: string; setKey: (v: string) => void; own?: boolean }) {
  return (
    <>
      <label>
        {props.own ? tr.selfHosted.urlLabel : tr.org.projectUrl}
        <input required value={props.url} onChange={(e) => props.setUrl(e.target.value)} placeholder={props.own ? "https://supabase.example.com" : "https://abcdefgh.supabase.co"} spellCheck={false} autoComplete="off" />
      </label>
      <label>
        {props.own ? tr.selfHosted.anonLabel : tr.org.publicKey}
        <input required value={props.apiKey} onChange={(e) => props.setKey(e.target.value)} placeholder={props.own ? "eyJhbGciOi..." : "sb_publishable_..."} spellCheck={false} autoComplete="off" />
        <span className="muted small">{props.own ? tr.selfHosted.anonHint : tr.org.publicKeyHint}</span>
      </label>
    </>
  );
}
