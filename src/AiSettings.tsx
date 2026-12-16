import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { Action, ai, AiKind, CliStatus, GitHubStatus, Provider, Settings, SettingsView } from "./ai";
import ConfigBackup from "./ConfigBackup";
import { IconCheck, IconCode, IconExternalLink, IconGitHub, IconGitLab, IconRefresh, IconSparkles, IconTerminal, IconX } from "./Icons";
import { closeSession, getVersion, openTerminal, sessionsOf, subscribe } from "./terminals";
import { Screen } from "./TerminalsTab";

/** Os terminais de login não pertencem a nenhum projeto. */
const LOGIN = 0;

const INSTALL: Record<string, { windows: string; linux: string }> = {
  "claude-cli": { windows: "irm https://claude.ai/install.ps1 | iex", linux: "curl -fsSL https://claude.ai/install.sh | bash" },
  "cursor-cli": { windows: "irm 'https://cursor.com/install?win32=true' | iex", linux: "curl https://cursor.com/install -fsS | bash" },
  "codex-cli": { windows: "npm install -g @openai/codex", linux: "curl -fsSL https://chatgpt.com/codex/install.sh | sh" },
};

const ACTIONS: { kind: AiKind | "explain" | "commit"; title: string; hint: string }[] = [
  { kind: "review", title: "Code review", hint: "Encontra problemas no PR e os classifica por urgência." },
  { kind: "summary", title: "Resumo do PR", hint: "Descreve o que foi feito e escreve o guia de testes." },
  { kind: "explain", title: "Explicar erros", hint: "Analisa o erro e os logs de um container e sugere a correção." },
  { kind: "commit", title: "Mensagem de commit", hint: "Gera mensagens Conventional Commits a partir dos arquivos marcados." },
];

/** A explicação de erros não tem skill editável. */
type SkillKind = AiKind | "commit";
const SKILLS = ACTIONS.filter((a): a is { kind: SkillKind; title: string; hint: string } => a.kind === "review" || a.kind === "summary" || a.kind === "commit");

export default function AiSettings({ onImported }: { onImported?: () => void }) {
  const [view, setView] = useState<SettingsView | null>(null);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState("");

  const reload = useCallback(() => ai.settings().then(setView, (e) => setError(String(e))), []);
  useEffect(() => {
    reload();
  }, [reload]);

  async function save(patch: Partial<Settings>, message = "Salvo") {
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

  if (!view) return error ? <div className="banner danger">{error}</div> : <div className="muted">Carregando...</div>;

  return (
    <>
      {error && (
        <div role="alert" className="banner danger">
          <span className="grow">{error}</span>
          <button className="ghost" onClick={() => setError("")}>
            <IconX size={14} />
            Fechar
          </button>
        </div>
      )}
      {saved && (
        <div className="toast row">
          <IconCheck size={15} />
          {saved}
        </div>
      )}

      <section className="settings-section">
        <div className="section-head">
          <div className="section-title">
            <IconSparkles size={17} />
            <h2>O que usar em cada ação</h2>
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

      <section className="settings-section">
        <div className="section-head">
          <div className="section-title">
            <IconTerminal size={17} />
            <h2>Entrar com a sua conta</h2>
          </div>
        </div>
        <p className="muted small flat">
          Usa a ferramenta oficial de cada serviço, com a sua assinatura. A senha é digitada no navegador ou na própria ferramenta;
          o SheepDesk nunca a vê.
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
            <h2>Usar uma chave de API</h2>
          </div>
        </div>
        <p className="muted small flat">A chave fica no cofre de senhas do sistema e só é enviada ao próprio serviço.</p>
        <div className="cards">
          {view.providers
            .filter((p) => p.kind === "api")
            .map((p) => (
              <ApiCard
                key={p.id}
                provider={p}
                url={p.id === "compatible" ? view.settings.compatible_url : null}
                saveUrl={(compatible_url) => save({ compatible_url }, "Endereço salvo")}
                changed={reload}
              />
            ))}
        </div>
      </section>

      <section className="settings-section">
        <div className="section-head">
          <div className="section-title">
            <IconGitHub size={17} />
            <h2>GitHub</h2>
          </div>
        </div>
        <GitHubCard
          view={view}
          setAuth={(github_auth) => save({ github_auth }, "Modo de autenticação salvo")}
          useGit={(use_git_login) => save({ use_git_login })}
          changed={reload}
        />
      </section>

      <section className="settings-section">
        <div className="section-head">
          <div className="section-title">
            <IconGitLab size={17} />
            <h2>GitLab</h2>
          </div>
        </div>
        <GitLabCard
          view={view}
          setUrl={(gitlab_url) => save({ gitlab_url }, "Instância GitLab salva")}
          setAuth={(gitlab_auth) => save({ gitlab_auth }, "Modo de autenticação salvo")}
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
        <p className="muted small flat">As instruções que o modelo segue. Edite à vontade; dá para voltar ao original quando quiser.</p>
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

const EFFORTS: [string, string][] = [
  ["low", "Baixo"],
  ["medium", "Médio"],
  ["high", "Alto"],
  ["xhigh", "Extra alto"],
  ["max", "Máximo"],
];

/** Níveis de effort que o provedor e o modelo aceitam; vazio quando não há o que escolher. */
function effortsFor(provider: string, model: string): [string, string][] {
  switch (provider) {
    case "claude-cli":
    case "anthropic":
      if (model.includes("haiku-4")) return [];
      return model.endsWith("-4-6") ? EFFORTS.filter(([id]) => id !== "xhigh") : EFFORTS;
    case "codex-cli":
      return EFFORTS;
    case "openai":
    case "gemini":
      return model.startsWith("gpt-4") ? [] : EFFORTS.slice(0, 3);
    case "compatible":
      return EFFORTS.slice(0, 3);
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

function ActionCard(props: {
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
      if (!found.length) setError("O serviço não informou nenhum modelo.");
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
        IA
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
        Modelo e versão
        <div className="row">
          {typing ? (
            <input
              className="grow mono"
              autoFocus
              value={model}
              placeholder="nome do modelo"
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
              <option value="">{provider?.kind === "cli" ? "Padrão da ferramenta" : "Escolha um modelo"}</option>
              {current && !options.includes(current) && <option value={current}>{modelLabel(current)}</option>}
              {aliases.length > 0 && (
                <optgroup label="Sempre a versão mais nova">
                  {aliases.map((m) => (
                    <option key={m} value={m}>
                      {ALIASES[m]} (mais recente)
                    </option>
                  ))}
                </optgroup>
              )}
              {versions.length > 0 && (
                <optgroup label={aliases.length ? "Versão fixa" : "Modelos"}>
                  {versions.map((m) => (
                    <option key={m} value={m}>
                      {modelLabel(m)}
                    </option>
                  ))}
                </optgroup>
              )}
              <option value={CUSTOM_MODEL}>Outro (digitar o nome)...</option>
            </select>
          )}
          {props.action.provider !== "claude-cli" && (
            <button type="button" disabled={busy} onClick={fetchModels}>
              {busy ? "Buscando..." : "Buscar"}
            </button>
          )}
        </div>
      </label>
      {efforts.length > 0 && (
        <label>
          Effort (quanto o modelo raciocina)
          <select value={props.action.effort ?? ""} onChange={(e) => props.change({ ...props.action, effort: e.target.value })}>
            <option value="">Padrão do modelo</option>
            {efforts.map(([id, label]) => (
              <option key={id} value={id}>
                {label}
              </option>
            ))}
          </select>
        </label>
      )}
      {props.action.provider === "cursor-cli" && (
        <div className="muted small">No Cursor o effort faz parte do modelo: escolha a variante low, medium, high...</div>
      )}
      {error && <div className="error small wrap">{error}</div>}
      {provider?.kind === "api" && !provider.has_key && provider.id !== "compatible" && (
        <div className="small warn">Falta cadastrar a chave deste provedor, abaixo.</div>
      )}
      {provider?.kind === "api" && !props.action.model && <div className="small warn">Escolha um modelo.</div>}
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
  }, [provider.id]);
  useEffect(check, [check]);

  const install = INSTALL[provider.id];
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
        {!status && !error && "Verificando..."}
        {status && !status.installed && "Não instalado."}
        {status?.installed && (status.logged_in ? `Conectado${status.detail ? ` · ${status.detail}` : ""}` : "Instalado, sem login.")}
        {error && <span className="error">{error}</span>}
      </div>
      {status && !status.installed && (
        <div className="small">
          <div className="muted">Para instalar, rode no {windows ? "PowerShell" : "terminal"}:</div>
          <code className="command">{windows ? install.windows : install.linux}</code>
        </div>
      )}
      <div className="card-foot">
        {status?.installed && (
          <button
            className={status.logged_in ? "" : "primary"}
            onClick={() => openTerminal({ projectId: LOGIN, title: provider.id, shell: "default", login: provider.id })}
          >
            {status.logged_in ? "Trocar de conta" : "Fazer login"}
          </button>
        )}
        <button onClick={check}>
          <IconRefresh size={13} />
          Verificar
        </button>
      </div>
      {session && (
        <div className="overlay">
          <div className="modal wide">
            <div className="row">
              <strong className="grow">Login · {provider.name}</strong>
              <button className="primary" onClick={close}>
                Concluir
              </button>
            </div>
            <div className="muted small">Siga as instruções abaixo. Se aparecer um endereço, clique nele para abrir no navegador.</div>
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
      setMessage({ text: `Funcionando: ${models.length} modelos disponíveis.`, error: false });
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
        {provider.has_key && <span className="pill ok-pill">chave guardada</span>}
      </div>
      {props.url !== null && (
        <label>
          Endereço da API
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
          aria-label={`Chave de API de ${provider.name}`}
          placeholder={provider.has_key ? "nova chave (substitui a atual)" : props.url !== null ? "chave (opcional)" : "cole a chave aqui"}
          value={key}
          onChange={(e) => setKey(e.target.value)}
        />
        <button disabled={!key.trim()}>Guardar</button>
      </form>
      <div className="card-foot">
        <button disabled={busy} onClick={test}>
          {busy ? "Testando..." : "Testar"}
        </button>
        {provider.has_key && (
          <button className="ghost" onClick={() => store("")}>
            Remover chave
          </button>
        )}
      </div>
      {message && <div className={"small wrap " + (message.error ? "error" : "ok")}>{message.text}</div>}
    </section>
  );
}

const SOURCES = {
  token: "token guardado no SheepDesk",
  gh: "login do GitHub CLI (gh)",
  git: "credencial do Git",
  anonimo: "sem login",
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
  useEffect(check, [check, view.has_github_token, view.settings.use_git_login, view.settings.github_auth]);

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
          {!status ? "Verificando..." : status.login ? `Conectado como ${status.login}` : "Sem login: só repositórios públicos"}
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
        Origem da autenticação padrão
        <select value={view.settings.github_auth} onChange={(e) => setAuth(e.target.value)}>
          <option value="auto">Automático (token salvo → gh → Git)</option>
          <option value="gh">Sempre usar GitHub CLI (gh)</option>
          <option value="token">Sempre usar token salvo</option>
          <option value="git">Sempre usar credencial do Git</option>
        </select>
      </label>
      <label className="check small">
        <input type="checkbox" checked={view.settings.use_git_login} onChange={(e) => useGit(e.target.checked)} />
        No modo automático, usar a credencial que o Git já usa no github.com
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
          aria-label="Token do GitHub"
          placeholder="ou cole um token de acesso pessoal"
          value={token}
          onChange={(e) => setToken(e.target.value)}
        />
        <button disabled={!token.trim()}>Guardar</button>
        {view.has_github_token && (
          <button type="button" onClick={() => store("")}>
            Remover token
          </button>
        )}
      </form>
      <div className="muted small">
        Para organizações diferentes ou múltiplas orgs, prefira um Classic Token com escopo <span className="mono">repo</span> ou tokens por organização abaixo.{" "}
        <button className="link" onClick={() => openUrl("https://github.com/settings/tokens/new?scopes=repo")}>
          Classic Token <IconExternalLink size={12} />
        </button>{" "}
        ·{" "}
        <button className="link" onClick={() => openUrl("https://github.com/settings/personal-access-tokens/new")}>
          Fine-grained <IconExternalLink size={12} />
        </button>
      </div>

      <div className="stack" style={{ borderTop: "1px solid var(--line)", paddingTop: "10px" }}>
        <strong className="small">Tokens específicos por organização</strong>
        <div className="muted small">Se preenchido para uma org, tem prioridade automática nos repositórios dela.</div>
        {view.settings.github_orgs.length > 0 && (
          <div className="row chips">
            {view.settings.github_orgs.map((org) => (
              <span key={org} className="pill ok-pill">
                <span className="mono">{org}</span>
                <button
                  type="button"
                  className="ghost icon-btn"
                  aria-label={`Remover token de ${org}`}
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
            aria-label="Nome da organização"
            className="mono"
            placeholder="nome-da-org"
            value={orgName}
            onChange={(e) => setOrgName(e.target.value)}
          />
          <input
            aria-label="Token da organização"
            className="grow mono"
            type="password"
            autoComplete="off"
            placeholder="token específico desta org"
            value={orgToken}
            onChange={(e) => setOrgToken(e.target.value)}
          />
          <button disabled={!orgName.trim() || !orgToken.trim()}>Salvar org</button>
        </form>
      </div>

      {error && <div className="error small">{error}</div>}
    </section>
  );
}

const GITLAB_SOURCES = {
  token: "token guardado no SheepDesk",
  glab: "login do GitLab CLI (glab)",
  git: "credencial do Git",
  anonimo: "sem login",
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
    [check, view.has_gitlab_token, view.settings.use_gitlab_git_login, view.settings.gitlab_auth, view.settings.gitlab_url],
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
          {!status ? "Verificando..." : status.login ? `Conectado como ${status.login}` : "Sem login: só projetos públicos"}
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
          aria-label="Endereço da instância GitLab"
          placeholder="https://gitlab.com ou https://gitlab.suaempresa.com"
          value={instanceUrl}
          onChange={(e) => setInstanceUrl(e.target.value)}
        />
        <button disabled={instanceUrl.trim() === (view.settings.gitlab_url || "https://gitlab.com")}>Salvar endereço</button>
      </form>
      <label>
        Origem da autenticação padrão
        <select value={view.settings.gitlab_auth} onChange={(e) => setAuth(e.target.value)}>
          <option value="auto">Automático (token salvo → glab → Git)</option>
          <option value="glab">Sempre usar GitLab CLI (glab)</option>
          <option value="token">Sempre usar token salvo</option>
          <option value="git">Sempre usar credencial do Git</option>
        </select>
      </label>
      <label className="check small">
        <input type="checkbox" checked={view.settings.use_gitlab_git_login} onChange={(e) => useGit(e.target.checked)} />
        No modo automático, usar a credencial que o Git já usa para este host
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
          aria-label="Token do GitLab"
          placeholder="cole um Personal Access Token (glpat-...)"
          value={token}
          onChange={(e) => setToken(e.target.value)}
        />
        <button disabled={!token.trim()}>Guardar</button>
        {view.has_gitlab_token && (
          <button type="button" onClick={() => store("")}>
            Remover token
          </button>
        )}
      </form>
      <div className="muted small">
        Crie um Personal Access Token com escopo <span className="mono">api</span> (ou <span className="mono">read_api</span> apenas para leitura).{" "}
        <button className="link" onClick={() => openUrl(`${baseUrl}/-/user_settings/personal_access_tokens?scopes=api`)}>
          Criar token no GitLab <IconExternalLink size={12} />
        </button>
      </div>

      <div className="stack" style={{ borderTop: "1px solid var(--line)", paddingTop: "10px" }}>
        <strong className="small">Tokens específicos por grupo ou subgrupo</strong>
        <div className="muted small">
          Útil para Group Access Tokens ou empresas com múltiplos grupos (ex.: <span className="mono">empresa/backend</span>).
        </div>
        {view.settings.gitlab_groups.length > 0 && (
          <div className="row chips">
            {view.settings.gitlab_groups.map((grp) => (
              <span key={grp} className="pill ok-pill">
                <span className="mono">{grp}</span>
                <button
                  type="button"
                  className="ghost icon-btn"
                  aria-label={`Remover token de ${grp}`}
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
            aria-label="Nome do grupo ou subgrupo GitLab"
            className="mono"
            placeholder="grupo ou grupo/subgrupo"
            value={groupName}
            onChange={(e) => setGroupName(e.target.value)}
          />
          <input
            aria-label="Token do grupo GitLab"
            className="grow mono"
            type="password"
            autoComplete="off"
            placeholder="token específico deste grupo"
            value={groupToken}
            onChange={(e) => setGroupToken(e.target.value)}
          />
          <button disabled={!groupName.trim() || !groupToken.trim()}>Salvar grupo</button>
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
    const ok = await save({ [`${kind}_skill`]: value }, value ? "Skill salva" : "Skill original restaurada");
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
        <span className={custom ? "pill ok-pill" : "tag"}>{custom ? "personalizada" : "original"}</span>
      </div>
      <textarea
        className="mono skill"
        aria-label="Texto da skill"
        value={text}
        onChange={(e) => setDrafts((d) => ({ ...d, [kind]: e.target.value }))}
      />
      {kind === "review" && (
        <details className="small">
          <summary className="muted">Trecho que o SheepDesk acrescenta para entender os achados (fixo)</summary>
          <pre>{view.review_format}</pre>
        </details>
      )}
      <div className="row end">
        <button disabled={!custom && !dirty} onClick={() => apply(null)}>
          Restaurar original
        </button>
        <button className="primary" disabled={!dirty} onClick={() => apply(text)}>
          <IconCheck size={14} />
          Salvar skill
        </button>
      </div>
    </section>
  );
}
