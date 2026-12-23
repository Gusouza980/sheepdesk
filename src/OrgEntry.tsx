// Antes de estar numa organização: aceitar um convite, entrar com a conta ou montar uma nova.
import { openUrl } from "@tauri-apps/plugin-opener";
import { FormEvent, ReactNode, useState } from "react";
import { IconArrowLeft, IconPlus, IconUnlock, IconUsers } from "./Icons";
import { NameField, PasswordField, ServerFields } from "./OrgFields";
import OrgSetup from "./OrgSetup";
import { OrgStatus, Run, guideUrl, orgApi } from "./org";
import { tr } from "./i18n";

type Mode = "welcome" | "invite" | "signin" | "setup";
type Props = { status: OrgStatus; busy: boolean; run: Run; onError: (text: string) => void };

export default function OrgEntry(props: Props) {
  const { status } = props;
  // Quem já tinha uma conta volta direto ao login; montagem pela metade continua de onde parou.
  const [mode, setMode] = useState<Mode>(status.founder ? "setup" : status.email ? "signin" : "welcome");
  const choices: { mode: Mode; icon: ReactNode; title: string; text: string }[] = [
    { mode: "invite", icon: <IconUsers size={20} />, title: tr.org.haveInvite, text: tr.org.haveInviteText },
    { mode: "signin", icon: <IconUnlock size={20} />, title: tr.org.haveAccount, text: tr.org.haveAccountText },
    { mode: "setup", icon: <IconPlus size={20} />, title: tr.org.createOrg, text: tr.org.createOrgText },
  ];

  if (mode === "welcome") {
    return (
      <div className="stack org-narrow">
        <div className="stack">
          <h2 className="org-h2">{tr.org.welcome}</h2>
          <p className="muted">{tr.org.welcomeText}</p>
        </div>
        <div className="org-choices">
          {choices.map((c) => (
            <button key={c.mode} type="button" className="org-choice" onClick={() => setMode(c.mode)}>
              {c.icon}
              <span className="stack">
                <strong>{c.title}</strong>
                <span className="muted small">{c.text}</span>
              </span>
            </button>
          ))}
        </div>
        <div className="row">
          <button type="button" className="ghost" onClick={() => void openUrl(guideUrl())}>
            {tr.org.openGuide}
          </button>
        </div>
      </div>
    );
  }
  return (
    <div className="stack org-narrow">
      <div className="row between">
        <button type="button" className="ghost" onClick={() => setMode("welcome")}>
          <IconArrowLeft size={14} />
          {tr.common.back}
        </button>
        <button type="button" className="ghost" onClick={() => void openUrl(guideUrl())}>
          {tr.org.openGuide}
        </button>
      </div>
      {mode === "invite" && <Join {...props} />}
      {mode === "signin" && <SignIn {...props} forget={() => setMode("welcome")} />}
      {mode === "setup" && (
        <>
          <div className="stack">
            <h2 className="org-h2">{tr.org.setupTitle}</h2>
            <p className="muted small">{tr.org.setupIntro}</p>
          </div>
          <OrgSetup status={status} busy={props.busy} run={props.run} />
        </>
      )}
    </div>
  );
}

function Join({ busy, run, onError }: Props) {
  const [text, setText] = useState("");
  const [invite, setInvite] = useState<{ url: string; email: string } | null>(null);
  const [name, setName] = useState("");
  const [password, setPassword] = useState("");

  async function read(e: FormEvent) {
    e.preventDefault();
    onError("");
    try {
      setInvite(await orgApi.readInvite(text));
    } catch (e) {
      onError(String(e));
    }
  }

  if (!invite) {
    return (
      <form className="card stack remote-form" onSubmit={read}>
        <strong className="card-title">{tr.org.haveInvite}</strong>
        <label>
          {tr.org.pasteInvite}
          <textarea required autoFocus rows={5} className="mono org-invite-text" value={text} onChange={(e) => setText(e.target.value)} placeholder="SHEEPDESK-ORG-1...." spellCheck={false} />
        </label>
        <div className="row end">
          <button type="submit" className="primary">{tr.org.readInvite}</button>
        </div>
      </form>
    );
  }
  return (
    <form
      className="card stack remote-form"
      onSubmit={(e) => {
        e.preventDefault();
        void run("org_join", { invite: text, name, password });
      }}
    >
      <strong className="card-title">{tr.org.haveInvite}</strong>
      <dl className="org-facts">
        <dt>{tr.org.inviteFor}</dt>
        <dd>{invite.email}</dd>
        <dt>{tr.org.inviteServer}</dt>
        <dd className="mono small">{invite.url}</dd>
      </dl>
      <p className="muted small">{tr.org.inviteConfirm}</p>
      <NameField value={name} onChange={setName} />
      <PasswordField fresh value={password} onChange={setPassword} />
      <div className="row end">
        <button type="button" className="ghost" disabled={busy} onClick={() => setInvite(null)}>
          {tr.org.otherInvite}
        </button>
        <button type="submit" className="primary" disabled={busy}>
          {busy ? tr.org.joining : tr.org.joinOrg}
        </button>
      </div>
    </form>
  );
}

function SignIn({ status, busy, run, forget }: Props & { forget: () => void }) {
  const [url, setUrl] = useState("");
  const [key, setKey] = useState("");
  const [email, setEmail] = useState(status.email);
  const [password, setPassword] = useState("");
  const known = !!status.server_url;

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!known && !(await run("org_set_server", { url, key }))) return;
    if (!(await run("org_sign_in", { email, password }))) setPassword("");
  }

  return (
    <form className="card stack remote-form" onSubmit={submit}>
      <strong className="card-title">{known ? tr.org.signInTo(new URL(status.server_url).host) : tr.org.haveAccount}</strong>
      {status.relogin && (
        <div className="banner warning small">{status.relogin === "two_steps" ? tr.org.reloginTwoSteps : tr.org.reloginEnded}</div>
      )}
      {!known && <ServerFields url={url} setUrl={setUrl} apiKey={key} setKey={setKey} />}
      <label>
        {tr.org.email}
        <input required type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="username" />
      </label>
      <PasswordField value={password} onChange={setPassword} />
      <p className="muted small">{tr.org.forgotPassword}</p>
      <div className="row end">
        {known && (
          <button
            type="button"
            className="ghost"
            disabled={busy}
            onClick={async () => {
              if (window.confirm(tr.org.changeServerConfirm) && (await run("org_set_server", { url: "", key: "" }))) forget();
            }}
          >
            {tr.org.changeServer}
          </button>
        )}
        <button type="submit" className="primary" disabled={busy}>
          {busy ? tr.org.joining : tr.org.signIn}
        </button>
      </div>
    </form>
  );
}
