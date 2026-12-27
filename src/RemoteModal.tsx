import { invoke } from "@tauri-apps/api/core";
import { FormEvent, useEffect, useRef, useState } from "react";
import { remaining } from "./FullAccessBar";
import { IconX } from "./Icons";
import RemoteMfa, { Mfa, RemoteCode } from "./RemoteMfa";
import RemoteServer, { ServerStatus } from "./RemoteServer";
import { tr } from "./i18n";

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
  work: number[];
  reply: number[];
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
  return h === 0 ? tr.remote.never : tr.remote.hours(h);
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
      <div className="dialog" role="dialog" aria-label={tr.common.remoteAccess} onClick={(e) => e.stopPropagation()}>
        <header>
          <h3>{tr.common.remoteAccess}</h3>
          <span className="pill">Beta</span>
          <button type="button" className="ghost icon-btn" aria-label={tr.common.close} onClick={onClose}>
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
                  {tr.remote.signInWithUserYouCreated}
                </p>
                {status.relogin_why === "two_steps" && (
                  <div className="banner warning small" role="alert">
                    {tr.remote.remoteAccessHasStoppedAccountNow(status.email)}
                  </div>
                )}
                {status.relogin_why === "ended" && (
                  <div className="banner warning small" role="alert">
                    {tr.remote.remoteAccessHasStoppedThisComputers}
                  </div>
                )}
                {status.relogin_why && (
                  <p className="muted small">
                    {tr.remote.whenYouSignInWithSame}
                  </p>
                )}
                {status.relogin && !status.relogin_why && (
                  <div className="banner info small">
                    {tr.remote.ifThisIsSameProjectAnd}
                  </div>
                )}
                <label>
                  {tr.remote.email}
                  <input type="email" required value={email} onChange={(e) => setEmail(e.target.value)} autoFocus />
                </label>
                <label>
                  {tr.remote.password}
                  <input type="password" required value={password} onChange={(e) => setPassword(e.target.value)} />
                </label>
                <label>
                  {tr.remote.thisComputersName}
                  <input required value={name} onChange={(e) => setName(e.target.value)} placeholder={tr.remote.homePc} />
                </label>
                <div className="row end">
                  <button type="submit" className="primary" disabled={busy}>
                    {busy ? tr.remote.signingIn : tr.remote.signIn}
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
                  {tr.remote.acceptRequests}
                </label>
              </div>

              {status.enabled && status.error && <div className="banner warning small">{status.error}</div>}

              <div className="card stack">
                <div className="row between">
                  <strong>{tr.remote.phoneNotifications}</strong>
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={status.push}
                      disabled={busy}
                      onChange={(e) => void run("remote_set_push", { enabled: e.target.checked })}
                    />
                    {tr.remote.on3}
                  </label>
                </div>
                <p className="muted small">
                  {tr.remote.yourPhoneNotifiesYouEvenWith}
                </p>
                {status.push && (
                  <div className="row between">
                    <span className="small">
                      {status.push_devices == null
                        ? tr.remote.countingDevices
                        : status.push_devices === 0
                          ? tr.remote.noActiveDevicesYet
                          : status.push_devices === 1
                            ? tr.remote.n1ActiveDevice
                            : tr.remote.activeDevices(status.push_devices)}
                    </span>
                    <div className="row">
                      <button type="button" disabled={busy || !status.push_devices} onClick={() => void run("remote_push_test")}>
                        {tr.remote.sendTest}
                      </button>
                      <button
                        type="button"
                        className="ghost"
                        disabled={busy || !status.push_devices}
                        onClick={() => void run("remote_push_clear")}
                      >
                        {tr.remote.removeDevices}
                      </button>
                    </div>
                  </div>
                )}
              </div>

              <RemoteMfa mfa={status.mfa} busy={busy} run={run} onError={setError} />

              <div className="full-access">
                <div className="row between">
                  <strong>{tr.remote.fullAccess}</strong>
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
                    {tr.remote.on3}
                  </label>
                </div>
                {askFull && !status.full && (
                  <div className="banner danger small" role="alert">
                    <span>
                      {tr.remote.withoutTwoStepVerificationAnyoneWho}
                    </span>
                    <div className="row">
                      <button type="button" className="primary" disabled={busy} onClick={goToMfa}>
                        {tr.remote.turnOnVerification}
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
                        {tr.remote.turnOnAnyway}
                      </button>
                    </div>
                  </div>
                )}
                {status.full && status.mfa === "off" && (
                  <div className="banner danger small" role="alert">
                    <span>{tr.remote.fullAccessIsProtectedByPassword}</span>
                    <button type="button" className="primary" onClick={goToMfa}>
                      {tr.remote.seeHow}
                    </button>
                  </div>
                )}
                <p className="small">
                  {tr.remote.letsYourPhoneSendRequestsFor}
                </p>
                {!status.linux && <p className="muted small">{tr.remote.currentlyOnlyWorksOnLinux}</p>}
                <div className="row between">
                  <label className="full-hours small">
                    <span>{tr.remote.turnOffAutomaticallyAfter}</span>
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
                    {tr.remote.inProgress}{" "}
                    {status.live
                      .map((l) => tr.remote.kindInProject(l.kind, projects.find((p) => p.id === l.project)?.name ?? tr.common.project2))
                      .join(", ")}
                  </div>
                )}
                <div className="row">
                  <button type="button" className="stop" disabled={busy} onClick={() => void run("remote_stop_all")}>
                    {tr.remote.stopEverything}
                  </button>
                  <button type="button" className="ghost" onClick={() => (audit ? setAudit(null) : void openAudit())}>
                    {audit ? tr.remote.hideLog : tr.remote.viewAuditLog}
                  </button>
                </div>
                {audit && (
                  <div className="stack">
                    <span className="muted small">{audit.path}</span>
                    <pre className="audit-log">
                      {audit.lines.length ? [...audit.lines].reverse().join("\n") : tr.remote.nothingRecordedYet}
                    </pre>
                  </div>
                )}
              </div>

              <div className="stack">
                <strong className="small">{tr.remote.projectsYourPhoneCanSeeAnd}</strong>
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
                            {tr.remote.allowViewingLogs}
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
                            {tr.remote.allowGit}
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
                            {tr.remote.allowAi}
                          </label>
                        )}
                        {shared && (
                          <label className="check muted small" title={tr.remote.viewPrsRunCodeReviewsCreate}>
                            <input
                              type="checkbox"
                              checked={status.pr.includes(p.id)}
                              disabled={busy}
                              onChange={(e) => void run("remote_set_pr", { id: p.id, allowed: e.target.checked })}
                            />
                            {tr.remote.prsAndCodeReviewFromYour}
                          </label>
                        )}
                        {shared && status.pr.includes(p.id) && (
                          <label className="check muted small" title={tr.remote.createTasksWithDictationAndMove}>
                            <input
                              type="checkbox"
                              checked={status.tasks.includes(p.id)}
                              disabled={busy}
                              onChange={(e) => void run("remote_set_tasks", { id: p.id, allowed: e.target.checked })}
                            />
                            {tr.remote.createAndMoveTasksFromYour}
                          </label>
                        )}
                        {shared && status.pr.includes(p.id) && (
                          <label className="check muted small" title={tr.remote.followRunsHint}>
                            <input
                              type="checkbox"
                              checked={status.work.includes(p.id)}
                              disabled={busy}
                              onChange={(e) => void run("remote_set_work", { id: p.id, allowed: e.target.checked })}
                            />
                            {tr.remote.followRuns}
                          </label>
                        )}
                        {shared && status.pr.includes(p.id) && status.work.includes(p.id) && (
                          <label className="check muted small" title={tr.remote.replyHint}>
                            <input
                              type="checkbox"
                              checked={status.reply.includes(p.id)}
                              disabled={busy}
                              onChange={(e) => void run("remote_set_reply", { id: p.id, allowed: e.target.checked })}
                            />
                            {tr.remote.reply}
                          </label>
                        )}
                      </div>
                      {shared && ai && status.linux && (
                        <div className="full-project small">
                          <span className="muted">
                            {tr.remote.withFullAccess} {status.full ? tr.remote.on : tr.remote.currentlyOff}{tr.remote.inThisProjectYourPhoneCan}
                          </span>
                          <label className="check">
                            <input type="checkbox" checked={f.direct} disabled={busy} onChange={(e) => void setFull(p.id, { direct: e.target.checked })} />
                            <span>
                              {tr.remote.askAiOnThisComputerAi}
                            </span>
                          </label>
                          <span className="muted">{tr.remote.moreRestrictedModesForSafeMode}</span>
                          <label className="check">
                            <input type="checkbox" checked={f.folder} disabled={busy} onChange={(e) => void setFull(p.id, { folder: e.target.checked })} />
                            {tr.remote.requestTasksInProjectFolderSees}
                          </label>
                          <label className="check">
                            <input type="checkbox" checked={f.commands} disabled={busy} onChange={(e) => void setFull(p.id, { commands: e.target.checked })} />
                            {tr.remote.letAiRunCommandsTestsLint}
                          </label>
                          <label className="check">
                            <input type="checkbox" checked={f.session} disabled={busy} onChange={(e) => void setFull(p.id, { session: e.target.checked })} />
                            {tr.remote.chatWithClaudeCodeInProject}
                          </label>
                          {f.session && (
                            <label className="check">
                              <input type="checkbox" checked={f.unjailed} disabled={busy} onChange={(e) => void setFull(p.id, { unjailed: e.target.checked })} />
                              {tr.remote.chatWithoutSandboxItCanSee}
                            </label>
                          )}
                          {(f.commands || f.session || f.direct) && (
                            <>
                              <span className="muted">
                                {tr.remote.commandsThatRunWithoutAskingWhen}
                              </span>
                              <textarea
                                value={listText}
                                spellCheck={false}
                                onChange={(e) => setLists((l) => ({ ...l, [p.id]: e.target.value }))}
                              />
                              <div className="row">
                                <button type="button" disabled={busy || lists[p.id] === undefined} onClick={() => void saveList(p.id)}>
                                  {tr.remote.saveList}
                                </button>
                                <button
                                  type="button"
                                  className="ghost"
                                  disabled={busy}
                                  onClick={() => {
                                    setLists((l) => ({ ...l, [p.id]: status.default_allowed.join("\n") }));
                                  }}
                                >
                                  {tr.remote.restoreDefault}
                                </button>
                              </div>
                            </>
                          )}
                        </div>
                      )}
                    </div>
                  );
                })}
                {!projects.length && <span className="muted small">{tr.common.noProjectsAdded2}</span>}
              </div>

              <p className="muted small">
                {tr.remote.inTheseTextsServerMeansYour}
              </p>
              <p className="muted small">
                {tr.remote.withPrsAndCodeReviewFrom}
              </p>
              <p className="muted small">
                {tr.remote.withAllowAiAndPrsAllowed}
              </p>
              <p className="muted small">
                {tr.remote.withPhoneNotificationsThisComputerStores}
              </p>
              <p className="muted small">
                {tr.remote.withFullAccessTheseAlsoGo}
              </p>
              <p className="muted small">
                {tr.remote.withAskAiOnThisComputer}
              </p>

              <div className="row end">
                <button type="button" className="ghost" disabled={busy} onClick={() => void run("remote_sign_out")}>
                  {tr.remote.signOutOfThisAccount}
                </button>
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
