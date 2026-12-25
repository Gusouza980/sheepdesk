import { openUrl } from "@tauri-apps/plugin-opener";
import LanguageSettings from "./LanguageSettings";
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { Action, AI_INSTALL, ai, AiKind, CliStatus, GitHubStatus, Provider, Settings, SettingsView } from "./ai";
import ConfigBackup from "./ConfigBackup";
import Doctor from "./Doctor";
import { IconCheck, IconCode, IconExternalLink, IconGitHub, IconGitLab, IconRefresh, IconSparkles, IconTerminal, IconX } from "./Icons";
import { closeSession, getVersion, openTerminal, sessionsOf, subscribe } from "./terminals";
import { Screen } from "./TerminalsTab";
import { language, tr } from "./i18n";

/** Os terminais de login não pertencem a nenhum projeto. */
const LOGIN = 0;

const ACTIONS: { kind: AiKind | "explain" | "commit"; title: string; hint: string }[] = [
  { kind: "review", get title() { return tr.common.codeReview; }, get hint() { return tr.aiSettings.findsProblemsInPrAndRanks; } },
  { kind: "summary", get title() { return tr.aiSettings.prSummary; }, get hint() { return tr.aiSettings.describesWhatWasDoneAndWrites; } },
  { kind: "explain", get title() { return tr.aiSettings.explainErrors; }, get hint() { return tr.aiSettings.analyzesContainersErrorAndLogsAnd; } },
  { kind: "commit", get title() { return tr.aiSettings.commitMessage; }, get hint() { return tr.aiSettings.writesConventionalCommitsMessagesFromSelected; } },
];

/** A explicação de erros não tem skill editável. */
type SkillKind = AiKind | "commit";
const SKILLS = ACTIONS.filter((a): a is { kind: SkillKind; title: string; hint: string } => a.kind === "review" || a.kind === "summary" || a.kind === "commit");

type Props = {
  onImported?: () => void;
  /** A parte a mostrar ao abrir: o `id` de uma seção daqui. */
  section?: string | null;
  sectionShown?: () => void;
  openWelcome: () => void;
};

export default function AiSettings({ onImported, section, sectionShown, openWelcome }: Props) {
  const [view, setView] = useState<SettingsView | null>(null);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState("");

  const reload = useCallback(() => ai.settings().then(setView, (e) => setError(String(e))), []);
  useEffect(() => {
    reload();
  }, [reload]);

  const [target, setTarget] = useState<string | null>(null);
  useEffect(() => {
    if (!section) return;
    setTarget(section);
    sectionShown?.();
  }, [section, sectionShown]);
  const ready = !!view;
  useEffect(() => {
    if (!ready || !target) return;
    const el = document.getElementById(target);
    el?.scrollIntoView({ block: "start" });
    // Quem usa teclado ou leitor de tela continua dali.
    el?.focus({ preventScroll: true });
    setTarget(null);
  }, [ready, target]);

  async function save(patch: Partial<Settings>, message = tr.aiSettings.saved) {
    if (!view) return;
    const settings = { ...view.settings, ...patch };
    setView({ ...view, settings });
    setError("");
    try {
      await ai.saveSettings(settings);
      setSaved(message);
      setTimeout(() => setSaved(""), 2500);
    } catch (e) {
      setError(String(e));
      await reload();
      return false;
    }
    await reload();
    return true;
  }

  if (!view) return error ? <div className="banner danger">{error}</div> : <div className="muted">{tr.common.loading}</div>;

  return (
    <>
      {error && (
        <div role="alert" className="banner danger">
          <span className="grow">{error}</span>
          <button className="ghost" onClick={() => setError("")}>
            <IconX size={14} />
            {tr.common.close}
          </button>
        </div>
      )}
      {saved && (
        <div className="toast row">
          <IconCheck size={15} />
          {saved}
        </div>
      )}

      <LanguageSettings
        changed={() => {
          void reload();
          onImported?.();
        }}
      />

      <Doctor asked={target === "doctor"} goTo={setTarget} openWelcome={openWelcome} />

      <section className="settings-section">
        <div className="section-head">
          <div className="section-title">
            <IconSparkles size={17} />
            <h2>{tr.aiSettings.whatToUseForEachAction}</h2>
          </div>
        </div>
        <div className="cards">
          {ACTIONS.map(({ kind, title, hint }) => (
            <ActionCard
              key={kind}
              title={title}
              hint={hint}
              action={view.settings[kind]}
              providers={view.providers}
              change={(action) => save({ [kind]: action })}
            />
          ))}
        </div>
      </section>

      <section className="settings-section" id="ai-accounts" tabIndex={-1}>
        <div className="section-head">
          <div className="section-title">
            <IconTerminal size={17} />
            <h2>{tr.aiSettings.signInWithYourAccount}</h2>
          </div>
        </div>
        <p className="muted small flat">
          {tr.aiSettings.usesEachServicesOfficialToolWith}
        </p>
        <div className="cards">
          {view.providers
            .filter((p) => p.kind === "cli")
            .map((p) => (
              <CliCard key={p.id} provider={p} />
            ))}
        </div>
      </section>

      <section className="settings-section">
        <div className="section-head">
          <div className="section-title">
            <IconCode size={17} />
            <h2>{tr.aiSettings.useAnApiKey}</h2>
          </div>
        </div>
        <p className="muted small flat">{tr.aiSettings.keyIsStoredInSystemKeychain}</p>
        <div className="cards">
          {view.providers
            .filter((p) => p.kind === "api")
            .map((p) => (
              <ApiCard
                key={p.id}
                provider={p}
                url={p.id === "compatible" ? view.settings.compatible_url : null}
                saveUrl={(compatible_url) => save({ compatible_url }, tr.aiSettings.addressSaved)}
                changed={reload}
              />
            ))}
        </div>
      </section>

      <section className="settings-section" id="github" tabIndex={-1}>
        <div className="section-head">
          <div className="section-title">
            <IconGitHub size={17} />
            <h2>GitHub</h2>
          </div>
        </div>
        <GitHubCard
          view={view}
          setAuth={(github_auth) => save({ github_auth }, tr.aiSettings.authenticationModeSaved)}
          useGit={(use_git_login) => save({ use_git_login })}
          changed={reload}
        />
        <EnterpriseCard key={view.settings.github_enterprise} view={view} setHost={(github_enterprise) => save({ github_enterprise }, tr.aiSettings.addressSaved)} changed={reload} />
      </section>

      <section className="settings-section" id="gitlab" tabIndex={-1}>
        <div className="section-head">
          <div className="section-title">
            <IconGitLab size={17} />
            <h2>GitLab</h2>
          </div>
        </div>
        <GitLabCard
          view={view}
          setUrl={(gitlab_url) => save({ gitlab_url }, tr.aiSettings.gitlabInstanceSaved)}
          setAuth={(gitlab_auth) => save({ gitlab_auth }, tr.aiSettings.authenticationModeSaved)}
          useGit={(use_gitlab_git_login) => save({ use_gitlab_git_login })}
          changed={reload}
        />
      </section>

      <section className="settings-section">
        <div className="section-head">
          <div className="section-title">
            <IconSparkles size={17} />
            <h2>Skills</h2>
          </div>
        </div>
        <p className="muted small flat">{tr.aiSettings.instructionsModelFollowsEditThemFreely}</p>
        <Skills view={view} save={save} />
      </section>

      <section className="settings-section">
        <ConfigBackup
          onImported={() => {
            reload();
            onImported?.();
          }}
        />
      </section>
    </>
  );
}

const efforts = (): [string, string][] => [
  ["low", tr.aiSettings.low],
  ["medium", tr.aiSettings.medium],
  ["high", tr.aiSettings.high],
  ["xhigh", tr.aiSettings.extraHigh],
  ["max", tr.aiSettings.maximum],
];

/** Níveis de effort que o provedor e o modelo aceitam; vazio quando não há o que escolher. */
function effortsFor(provider: string, model: string): [string, string][] {
  switch (provider) {
    case "claude-cli":
    case "anthropic":
      if (model.includes("haiku-4")) return [];
      return model.endsWith("-4-6") ? efforts().filter(([id]) => id !== "xhigh") : efforts();
    case "codex-cli":
      return efforts();
    case "openai":
    case "gemini":
      return model.startsWith("gpt-4") ? [] : efforts().slice(0, 3);
    case "compatible":
      return efforts().slice(0, 3);
    default:
      return [];
  }
}

/** "claude-opus-4-8" vira "Opus 4.8". */
function modelLabel(id: string): string {
  const match = id.match(/^claude-([a-z]+)-(\d+)(?:-(\d+))?$/);
  if (!match) return id;
  const [, family, major, minor] = match;
  return `${family[0].toUpperCase()}${family.slice(1)} ${major}${minor ? `.${minor}` : ""}`;
}

const ALIASES: Record<string, string> = { opus: "Opus", sonnet: "Sonnet", haiku: "Haiku", fable: "Fable" };
const CUSTOM_MODEL = "__custom__";

/** A escolha de IA, modelo e esforço. Também é usada nas rotinas. */
export function ActionCard(props: {
  title: string;
  hint: string;
  action: Action;
  providers: Provider[];
  change: (action: Action) => void;
}) {
  const provider = props.providers.find((p) => p.id === props.action.provider);
  const [model, setModel] = useState(props.action.model);
  const [models, setModels] = useState<string[]>([]);
  const [typing, setTyping] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => setModel(props.action.model), [props.action.model]);
  useEffect(() => {
    setModels([]);
    setError("");
    setTyping(false);
    // Codex e Cursor mantêm a própria lista: não precisa de chave nem de clique.
    if (props.action.provider !== "codex-cli" && props.action.provider !== "cursor-cli") return;
    let stale = false;
    ai.models(props.action.provider)
      .then((found) => !stale && setModels(found))
      .catch(() => {});
    return () => {
      stale = true;
    };
  }, [props.action.provider]);

  const options = models.length ? models : (provider?.models ?? []);
  const current = props.action.model;
  const aliases = options.filter((m) => m in ALIASES);
  const versions = options.filter((m) => !(m in ALIASES));
  const efforts = effortsFor(props.action.provider, current);

  function pick(next: string) {
    const effort = props.action.effort ?? "";
    const allowed = effortsFor(props.action.provider, next).some(([id]) => id === effort);
    props.change({ ...props.action, model: next, effort: allowed ? effort : "" });
  }

  async function fetchModels() {
    setBusy(true);
    setError("");
    try {
      const found = await ai.models(props.action.provider);
      setModels(found);
      setTyping(false);
      if (!found.length) setError(tr.aiSettings.serviceDidNotReportAnyModels);
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  }

  return (
    <section className="card">
      <div>
        <strong className="card-title">{props.title}</strong>
        <div className="muted small">{props.hint}</div>
      </div>
      <label>
        {tr.common.ai}
        <select
          value={props.action.provider}
          onChange={(e) => {
            const next = props.providers.find((p) => p.id === e.target.value)!;
            // Modelo de uma API é obrigatório: já entra com o primeiro conhecido.
            props.change({ provider: next.id, model: next.kind === "api" ? (next.models[0] ?? "") : "", effort: "" });
          }}
        >
          {props.providers.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
      </label>
      <label>
        {tr.aiSettings.modelAndVersion}
        <div className="row">
          {typing ? (
            <input
              className="grow mono"
              autoFocus
              value={model}
              placeholder={tr.aiSettings.modelName}
              onChange={(e) => setModel(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
              onBlur={() => {
                setTyping(false);
                if (model !== current) pick(model.trim());
              }}
            />
          ) : (
            <select
              className="grow"
              value={current}
              onChange={(e) => (e.target.value === CUSTOM_MODEL ? setTyping(true) : pick(e.target.value))}
            >
              <option value="">{provider?.kind === "cli" ? tr.aiSettings.toolDefault : tr.aiSettings.chooseAModel}</option>
              {current && !options.includes(current) && <option value={current}>{modelLabel(current)}</option>}
              {aliases.length > 0 && (
                <optgroup label={tr.aiSettings.alwaysTheLatestVersion}>
                  {aliases.map((m) => (
                    <option key={m} value={m}>
                      {tr.aiSettings.latest(ALIASES[m])}
                    </option>
                  ))}
                </optgroup>
              )}
              {versions.length > 0 && (
                <optgroup label={aliases.length ? tr.aiSettings.pinnedVersion : tr.aiSettings.models}>
                  {versions.map((m) => (
                    <option key={m} value={m}>
                      {modelLabel(m)}
                    </option>
                  ))}
                </optgroup>
              )}
              <option value={CUSTOM_MODEL}>{tr.aiSettings.otherTypeTheName}</option>
            </select>
          )}
          {props.action.provider !== "claude-cli" && (
            <button type="button" disabled={busy} onClick={fetchModels}>
              {busy ? tr.common.searching : tr.common.search}
            </button>
          )}
        </div>
      </label>
      {efforts.length > 0 && (
        <label>
          {tr.aiSettings.effortHowMuchModelReasons}
          <select value={props.action.effort ?? ""} onChange={(e) => props.change({ ...props.action, effort: e.target.value })}>
            <option value="">{tr.aiSettings.modelDefault}</option>
            {efforts.map(([id, label]) => (
              <option key={id} value={id}>
                {label}
              </option>
            ))}
          </select>
        </label>
      )}
      {props.action.provider === "cursor-cli" && (
        <div className="muted small">{tr.aiSettings.inCursorEffortIsPartOf}</div>
      )}
      {error && <div className="error small wrap">{error}</div>}
      {provider?.kind === "api" && !provider.has_key && provider.id !== "compatible" && (
        <div className="small warn">{tr.aiSettings.thisProvidersKeyIsStillMissing}</div>
      )}
      {provider?.kind === "api" && !props.action.model && <div className="small warn">{tr.aiSettings.chooseAModel2}</div>}
    </section>
  );
}

function CliCard({ provider }: { provider: Provider }) {
  const [status, setStatus] = useState<CliStatus | null>(null);
  const [error, setError] = useState("");
  useSyncExternalStore(subscribe, getVersion);
  const session = sessionsOf(LOGIN).find((s) => s.title === provider.id);

  const check = useCallback(() => {
    setStatus(null);
    setError("");
    ai.cliStatus(provider.id).then(setStatus, (e) => setError(String(e)));
  }, [provider.id, language()]);
  useEffect(check, [check]);

  const install = AI_INSTALL[provider.id];
  const windows = navigator.userAgent.includes("Windows");
  const state = !status ? "wait" : !status.installed ? "off" : status.logged_in ? "on" : "partial";

  function close() {
    if (session) closeSession(session);
    check();
  }

  return (
    <section className="card">
      <div className="row">
        <span className={"dot " + state} />
        <strong className="card-title grow">{provider.name}</strong>
        {status?.place && <span className="tag">{status.place}</span>}
      </div>
      <div className="muted small wrap">
        {!status && !error && tr.common.checking2}
        {status && !status.installed && tr.aiSettings.notInstalled}
        {status?.installed && (status.logged_in ? tr.aiSettings.connected(status.detail ? ` · ${status.detail}` : "") : tr.aiSettings.installedNotLoggedIn)}
        {error && <span className="error">{error}</span>}
      </div>
      {status && !status.installed && (
        <div className="small">
          <div className="muted">{tr.aiSettings.toInstallItRunThisIn} {windows ? "PowerShell" : tr.aiSettings.terminal}:</div>
          <code className="command">{windows ? install.windows : install.linux}</code>
        </div>
      )}
      <div className="card-foot">
        {status?.installed && (
          <button
            className={status.logged_in ? "" : "primary"}
            onClick={() => openTerminal({ projectId: LOGIN, title: provider.id, shell: "default", login: provider.id })}
          >
            {status.logged_in ? tr.aiSettings.switchAccount : tr.aiSettings.logIn}
          </button>
        )}
        <button onClick={check}>
          <IconRefresh size={13} />
          {tr.aiSettings.check}
        </button>
      </div>
      {session && (
        <div className="overlay">
          <div className="modal wide">
            <div className="row">
              <strong className="grow">Login · {provider.name}</strong>
              <button className="primary" onClick={close}>
                {tr.common.done}
              </button>
            </div>
            <div className="muted small">{tr.aiSettings.followInstructionsBelowIfAddressAppears}</div>
            <div className="term-panel">
              <Screen session={session} />
            </div>
          </div>
        </div>
      )}
    </section>
  );
}

function ApiCard(props: { provider: Provider; url: string | null; saveUrl: (url: string) => void; changed: () => void }) {
  const { provider } = props;
  const [key, setKey] = useState("");
  const [url, setUrl] = useState(props.url ?? "");
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => setUrl(props.url ?? ""), [props.url]);

  async function store(value: string) {
    setMessage(null);
    try {
      await ai.setKey(provider.id, value);
      setKey("");
      props.changed();
    } catch (e) {
      setMessage({ text: String(e), error: true });
    }
  }

  async function test() {
    setBusy(true);
    setMessage(null);
    try {
      const models = await ai.models(provider.id);
      setMessage({ text: tr.aiSettings.workingModelsAvailable(models.length), error: false });
    } catch (e) {
      setMessage({ text: String(e), error: true });
    }
    setBusy(false);
  }

  return (
    <section className="card">
      <div className="row">
        <span className={"dot " + (provider.has_key ? "on" : "off")} />
        <strong className="card-title grow">{provider.name}</strong>
        {provider.has_key && <span className="pill ok-pill">{tr.aiSettings.keyStored}</span>}
      </div>
      {props.url !== null && (
        <label>
          {tr.aiSettings.apiAddress}
          <input
            className="mono"
            value={url}
            placeholder="http://localhost:11434/v1"
            onChange={(e) => setUrl(e.target.value)}
            onBlur={() => url !== props.url && props.saveUrl(url)}
          />
        </label>
      )}
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault();
          if (key.trim()) store(key);
        }}
      >
        <input
          className="grow mono"
          type="password"
          autoComplete="off"
          aria-label={tr.aiSettings.apiKey(provider.name)}
          placeholder={provider.has_key ? tr.aiSettings.newKeyReplacesCurrentOne : props.url !== null ? tr.aiSettings.keyOptional : tr.aiSettings.pasteTheKeyHere}
          value={key}
          onChange={(e) => setKey(e.target.value)}
        />
        <button disabled={!key.trim()}>{tr.aiSettings.store}</button>
      </form>
      <div className="card-foot">
        <button disabled={busy} onClick={test}>
          {busy ? tr.common.testing : tr.aiSettings.test}
        </button>
        {provider.has_key && (
          <button className="ghost" onClick={() => store("")}>
            {tr.aiSettings.removeKey}
          </button>
        )}
      </div>
      {message && <div className={"small wrap " + (message.error ? "error" : "ok")}>{message.text}</div>}
    </section>
  );
}

const SOURCES = {
  get token() { return tr.aiSettings.tokenStoredInSheepdesk; },
  get gh() { return tr.aiSettings.githubCliGhLogin; },
  get git() { return tr.aiSettings.gitCredential; },
  get anonimo() { return tr.aiSettings.notLoggedIn; },
};

function GitHubCard({
  view,
  setAuth,
  useGit,
  changed,
}: {
  view: SettingsView;
  setAuth: (mode: string) => void;
  useGit: (use: boolean) => void;
  changed: () => void;
}) {
  const [status, setStatus] = useState<GitHubStatus | null>(null);
  const [token, setToken] = useState("");
  const [orgName, setOrgName] = useState("");
  const [orgToken, setOrgToken] = useState("");
  const [error, setError] = useState("");

  const check = useCallback(() => {
    setStatus(null);
    ai.githubStatus().then(setStatus, (e) => setError(String(e)));
  }, []);
  useEffect(check, [check, language(), view.has_github_token, view.settings.use_git_login, view.settings.github_auth]);

  async function store(value: string) {
    setError("");
    try {
      await ai.setKey("github", value);
      setToken("");
      changed();
      check();
    } catch (e) {
      setError(String(e));
    }
  }

  async function saveOrg(e: React.FormEvent) {
    e.preventDefault();
    setError("");
    try {
      await ai.setOrgToken(orgName, orgToken);
      setOrgName("");
      setOrgToken("");
      changed();
    } catch (err) {
      setError(String(err));
    }
  }

  const sourceLabel = status ? (SOURCES[status.source as keyof typeof SOURCES] ?? status.source) : "";

  return (
    <section className="card">
      <div className="row">
        <span className={"dot " + (!status ? "wait" : status.login ? "on" : "partial")} />
        <strong className="grow">
          {!status ? tr.common.checking2 : status.login ? tr.aiSettings.connectedAs(status.login) : tr.aiSettings.notLoggedInPublicRepositoriesOnly}
        </strong>
        {status?.rate_limit?.remaining != null && status.rate_limit.limit != null && (
          <span className="pill mono">
            {status.rate_limit.remaining}/{status.rate_limit.limit} req
          </span>
        )}
        {status && <span className={status.login ? "pill ok-pill" : "tag"}>{sourceLabel}</span>}
      </div>
      {status?.error && <div className="error small wrap">{status.error}</div>}
      <label>
        {tr.aiSettings.defaultAuthenticationSource}
        <select value={view.settings.github_auth} onChange={(e) => setAuth(e.target.value)}>
          <option value="auto">{tr.aiSettings.automaticSavedTokenGhGit}</option>
          <option value="gh">{tr.aiSettings.alwaysUseGithubCliGh}</option>
          <option value="token">{tr.aiSettings.alwaysUseSavedToken}</option>
          <option value="git">{tr.aiSettings.alwaysUseGitCredential}</option>
        </select>
      </label>
      <label className="check small">
        <input type="checkbox" checked={view.settings.use_git_login} onChange={(e) => useGit(e.target.checked)} />
        {tr.aiSettings.inAutomaticModeUseCredentialGit}
      </label>
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault();
          if (token.trim()) store(token);
        }}
      >
        <input
          className="grow mono"
          type="password"
          autoComplete="off"
          aria-label={tr.aiSettings.githubToken}
          placeholder={tr.aiSettings.orPastePersonalAccessToken}
          value={token}
          onChange={(e) => setToken(e.target.value)}
        />
        <button disabled={!token.trim()}>{tr.aiSettings.store}</button>
        {view.has_github_token && (
          <button type="button" onClick={() => store("")}>
            {tr.aiSettings.removeToken}
          </button>
        )}
      </form>
      <div className="muted small">
        {tr.aiSettings.forDifferentOrMultipleOrganizationsPrefer}{" "}
        <button className="link" onClick={() => openUrl("https://github.com/settings/tokens/new?scopes=repo")}>
          Classic Token <IconExternalLink size={12} />
        </button>{" "}
        ·{" "}
        <button className="link" onClick={() => openUrl("https://github.com/settings/personal-access-tokens/new")}>
          Fine-grained <IconExternalLink size={12} />
        </button>
      </div>

      <div className="stack" style={{ borderTop: "1px solid var(--line)", paddingTop: "10px" }}>
        <strong className="small">{tr.aiSettings.perOrganizationTokens}</strong>
        <div className="muted small">{tr.aiSettings.whenSetForOrgItAutomatically}</div>
        {view.settings.github_orgs.length > 0 && (
          <div className="row chips">
            {view.settings.github_orgs.map((org) => (
              <span key={org} className="pill ok-pill">
                <span className="mono">{org}</span>
                <button
                  type="button"
                  className="ghost icon-btn"
                  aria-label={tr.aiSettings.removeTokenFor(org)}
                  onClick={() => ai.setOrgToken(org, "").then(changed, (err) => setError(String(err)))}
                >
                  <IconX size={12} />
                </button>
              </span>
            ))}
          </div>
        )}
        <form className="row" onSubmit={saveOrg}>
          <input
            aria-label={tr.aiSettings.organizationName}
            className="mono"
            placeholder={tr.aiSettings.orgName}
            value={orgName}
            onChange={(e) => setOrgName(e.target.value)}
          />
          <input
            aria-label={tr.aiSettings.organizationToken}
            className="grow mono"
            type="password"
            autoComplete="off"
            placeholder={tr.aiSettings.tokenForThisOrg}
            value={orgToken}
            onChange={(e) => setOrgToken(e.target.value)}
          />
          <button disabled={!orgName.trim() || !orgToken.trim()}>{tr.aiSettings.saveOrg}</button>
        </form>
      </div>

      {error && <div className="error small">{error}</div>}
    </section>
  );
}

/** O servidor do GitHub Enterprise da empresa, com o login dele. */
function EnterpriseCard({ view, setHost, changed }: { view: SettingsView; setHost: (host: string) => void; changed: () => void }) {
  const saved = view.settings.github_enterprise ?? "";
  const [host, setInput] = useState(saved);
  const [token, setToken] = useState("");
  const [status, setStatus] = useState<GitHubStatus | null>(null);
  const [error, setError] = useState("");

  const check = useCallback(() => {
    setStatus(null);
    if (saved) ai.enterpriseStatus().then(setStatus, (e) => setError(String(e)));
  }, [saved]);
  useEffect(check, [check, language(), view.has_enterprise_token, view.settings.use_git_login]);

  async function store(value: string) {
    setError("");
    try {
      await ai.setKey("github:enterprise", value);
      setToken("");
      changed();
      check();
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <section className="card">
      <div className="row">
        {saved && <span className={"dot " + (!status ? "wait" : status.login ? "on" : "partial")} />}
        <strong className="grow">
          GitHub Enterprise{saved && `: ${!status ? tr.common.checking2 : status.login ? tr.aiSettings.connectedAs(status.login) : tr.aiSettings.enterpriseNoLogin}`}
        </strong>
        {status?.login && <span className="pill ok-pill">{SOURCES[status.source as keyof typeof SOURCES] ?? status.source}</span>}
      </div>
      <p className="muted small flat">{tr.aiSettings.enterpriseText}</p>
      {status?.error && <div className="error small wrap">{status.error}</div>}
      <form className="row" onSubmit={(e) => { e.preventDefault(); setHost(host); }}>
        <input className="grow mono" aria-label={tr.aiSettings.enterpriseServer} placeholder="github.example.com" value={host} onChange={(e) => setInput(e.target.value)} spellCheck={false} autoComplete="off" />
        <button disabled={host.trim() === saved}>{tr.aiSettings.saveAddress}</button>
      </form>
      {saved && (
        <form className="row" onSubmit={(e) => { e.preventDefault(); if (token.trim()) void store(token); }}>
          <input className="grow mono" type="password" autoComplete="off" aria-label={tr.aiSettings.enterpriseToken} placeholder={tr.aiSettings.enterpriseToken} value={token} onChange={(e) => setToken(e.target.value)} />
          <button disabled={!token.trim()}>{tr.aiSettings.store}</button>
          {view.has_enterprise_token && <button type="button" onClick={() => void store("")}>{tr.aiSettings.removeToken}</button>}
        </form>
      )}
      {error && <div className="error small">{error}</div>}
    </section>
  );
}

const GITLAB_SOURCES = {
  get token() { return tr.aiSettings.tokenStoredInSheepdesk; },
  get glab() { return tr.aiSettings.gitlabCliGlabLogin; },
  get git() { return tr.aiSettings.gitCredential; },
  get anonimo() { return tr.aiSettings.notLoggedIn; },
};

function GitLabCard({
  view,
  setUrl,
  setAuth,
  useGit,
  changed,
}: {
  view: SettingsView;
  setUrl: (url: string) => void;
  setAuth: (mode: string) => void;
  useGit: (use: boolean) => void;
  changed: () => void;
}) {
  const [status, setStatus] = useState<GitHubStatus | null>(null);
  const [instanceUrl, setInstanceUrl] = useState(view.settings.gitlab_url || "https://gitlab.com");
  const [token, setToken] = useState("");
  const [groupName, setGroupName] = useState("");
  const [groupToken, setGroupToken] = useState("");
  const [error, setError] = useState("");

  useEffect(() => {
    setInstanceUrl(view.settings.gitlab_url || "https://gitlab.com");
  }, [view.settings.gitlab_url]);

  const check = useCallback(() => {
    setStatus(null);
    ai.gitlabStatus().then(setStatus, (e) => setError(String(e)));
  }, []);
  useEffect(
    check,
    [check, language(), view.has_gitlab_token, view.settings.use_gitlab_git_login, view.settings.gitlab_auth, view.settings.gitlab_url],
  );

  async function store(value: string) {
    setError("");
    try {
      await ai.setKey("gitlab", value);
      setToken("");
      changed();
      check();
    } catch (e) {
      setError(String(e));
    }
  }

  async function saveGroup(e: React.FormEvent) {
    e.preventDefault();
    setError("");
    try {
      await ai.setGitLabGroupToken(groupName, groupToken);
      setGroupName("");
      setGroupToken("");
      changed();
    } catch (err) {
      setError(String(err));
    }
  }

  const baseUrl = (view.settings.gitlab_url || "https://gitlab.com").replace(/\/+$/, "");
  const sourceLabel = status ? (GITLAB_SOURCES[status.source as keyof typeof GITLAB_SOURCES] ?? status.source) : "";

  return (
    <section className="card">
      <div className="row">
        <span className={"dot " + (!status ? "wait" : status.login ? "on" : "partial")} />
        <strong className="grow">
          {!status ? tr.common.checking2 : status.login ? tr.aiSettings.connectedAs(status.login) : tr.aiSettings.notLoggedInPublicProjectsOnly}
        </strong>
        {status?.rate_limit?.remaining != null && status.rate_limit.limit != null && (
          <span className="pill mono">
            {status.rate_limit.remaining}/{status.rate_limit.limit} req
          </span>
        )}
        {status && <span className={status.login ? "pill ok-pill" : "tag"}>{sourceLabel}</span>}
      </div>
      {status?.error && <div className="error small wrap">{status.error}</div>}
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault();
          setUrl(instanceUrl);
        }}
      >
        <input
          className="grow mono"
          aria-label={tr.aiSettings.gitlabInstanceAddress}
          placeholder={tr.aiSettings.httpsGitlabComOrHttpsGitlab}
          value={instanceUrl}
          onChange={(e) => setInstanceUrl(e.target.value)}
        />
        <button disabled={instanceUrl.trim() === (view.settings.gitlab_url || "https://gitlab.com")}>{tr.aiSettings.saveAddress}</button>
      </form>
      <label>
        {tr.aiSettings.defaultAuthenticationSource}
        <select value={view.settings.gitlab_auth} onChange={(e) => setAuth(e.target.value)}>
          <option value="auto">{tr.aiSettings.automaticSavedTokenGlabGit}</option>
          <option value="glab">{tr.aiSettings.alwaysUseGitlabCliGlab}</option>
          <option value="token">{tr.aiSettings.alwaysUseSavedToken}</option>
          <option value="git">{tr.aiSettings.alwaysUseGitCredential}</option>
        </select>
      </label>
      <label className="check small">
        <input type="checkbox" checked={view.settings.use_gitlab_git_login} onChange={(e) => useGit(e.target.checked)} />
        {tr.aiSettings.inAutomaticModeUseCredentialGit2}
      </label>
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault();
          if (token.trim()) store(token);
        }}
      >
        <input
          className="grow mono"
          type="password"
          autoComplete="off"
          aria-label={tr.aiSettings.gitlabToken}
          placeholder={tr.aiSettings.pastePersonalAccessTokenGlpat}
          value={token}
          onChange={(e) => setToken(e.target.value)}
        />
        <button disabled={!token.trim()}>{tr.aiSettings.store}</button>
        {view.has_gitlab_token && (
          <button type="button" onClick={() => store("")}>
            {tr.aiSettings.removeToken}
          </button>
        )}
      </form>
      <div className="muted small">
        {tr.aiSettings.createPersonalAccessTokenWithApi}{" "}
        <button className="link" onClick={() => openUrl(`${baseUrl}/-/user_settings/personal_access_tokens?scopes=api`)}>
          {tr.aiSettings.createTokenOnGitlab} <IconExternalLink size={12} />
        </button>
      </div>

      <div className="stack" style={{ borderTop: "1px solid var(--line)", paddingTop: "10px" }}>
        <strong className="small">{tr.aiSettings.perGroupOrSubgroupTokens}</strong>
        <div className="muted small">
          {tr.aiSettings.usefulForGroupAccessTokensOr} <span className="mono">{tr.aiSettings.companyBackend}</span>).
        </div>
        {view.settings.gitlab_groups.length > 0 && (
          <div className="row chips">
            {view.settings.gitlab_groups.map((grp) => (
              <span key={grp} className="pill ok-pill">
                <span className="mono">{grp}</span>
                <button
                  type="button"
                  className="ghost icon-btn"
                  aria-label={tr.aiSettings.removeTokenFor2(grp)}
                  onClick={() => ai.setGitLabGroupToken(grp, "").then(changed, (err) => setError(String(err)))}
                >
                  <IconX size={12} />
                </button>
              </span>
            ))}
          </div>
        )}
        <form className="row" onSubmit={saveGroup}>
          <input
            aria-label={tr.aiSettings.gitlabGroupOrSubgroupName}
            className="mono"
            placeholder={tr.aiSettings.groupOrGroupSubgroup}
            value={groupName}
            onChange={(e) => setGroupName(e.target.value)}
          />
          <input
            aria-label={tr.aiSettings.gitlabGroupToken}
            className="grow mono"
            type="password"
            autoComplete="off"
            placeholder={tr.aiSettings.tokenForThisGroup}
            value={groupToken}
            onChange={(e) => setGroupToken(e.target.value)}
          />
          <button disabled={!groupName.trim() || !groupToken.trim()}>{tr.aiSettings.saveGroup}</button>
        </form>
      </div>

      {error && <div className="error small">{error}</div>}
    </section>
  );
}

function Skills({ view, save }: { view: SettingsView; save: (patch: Partial<Settings>, message?: string) => Promise<boolean | undefined> }) {
  const [kind, setKind] = useState<SkillKind>("review");
  const custom = view.settings[`${kind}_skill`];
  const original = view[`default_${kind}_skill`];
  const [drafts, setDrafts] = useState<Partial<Record<SkillKind, string>>>({});
  const text = drafts[kind] ?? custom ?? original;
  const dirty = text !== (custom ?? original);

  async function apply(value: string | null) {
    const ok = await save({ [`${kind}_skill`]: value }, value ? tr.common.skillSaved : tr.aiSettings.originalSkillRestored);
    // Se não salvou, o texto digitado continua na tela.
    if (ok) setDrafts((d) => ({ ...d, [kind]: undefined }));
  }

  return (
    <section className="card">
      <div className="row">
        <div className="segmented grow-0">
          {SKILLS.map((a) => (
            <button key={a.kind} className={kind === a.kind ? "active" : ""} onClick={() => setKind(a.kind)}>
              {a.title}
              {drafts[a.kind] !== undefined ? " •" : ""}
            </button>
          ))}
        </div>
        <span className="grow" />
        <span className={custom ? "pill ok-pill" : "tag"}>{custom ? tr.aiSettings.customized : "original"}</span>
      </div>
      <textarea
        className="mono skill"
        aria-label={tr.aiSettings.skillText}
        value={text}
        onChange={(e) => setDrafts((d) => ({ ...d, [kind]: e.target.value }))}
      />
      {kind === "review" && (
        <details className="small">
          <summary className="muted">{tr.aiSettings.textSheepdeskAppendsSoItCan}</summary>
          <pre>{view.review_format}</pre>
        </details>
      )}
      <div className="row end">
        <button disabled={!custom && !dirty} onClick={() => apply(null)}>
          {tr.aiSettings.restoreOriginal}
        </button>
        <button className="primary" disabled={!dirty} onClick={() => apply(text)}>
          <IconCheck size={14} />
          {tr.aiSettings.saveSkill}
        </button>
      </div>
    </section>
  );
}
