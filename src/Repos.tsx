// Repositórios do GitHub e GitLab: buscar, clonar e já adicionar ao SheepDesk.
import { Channel, invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { api, Profile, Project } from "./api";
import { IconAlert, IconCheck, IconDownload, IconExternalLink, IconFolder, IconGitHub, IconGitLab, IconRefresh, IconX } from "./Icons";

type Repo = {
  owner: string;
  name: string;
  private: boolean;
  fork: boolean;
  archived: boolean;
  description: string;
  language: string;
  pushed_at: string;
  url: string;
};
type Listing = { repos: Repo[]; local: Record<string, number> };
type ForgeProvider = "github" | "gitlab";
type Request = {
  owner: string;
  name: string;
  parent: string;
  folder: string;
  add: boolean;
  profile: number | null;
  new_profile: string | null;
  provider?: ForgeProvider;
};
type Cloned = { path: string; project: number | null; warning: string | null };
type Job = { full: string; line: string; error: string; result: Cloned | null; running: boolean };

const full = (r: { owner: string; name: string }) => `${r.owner}/${r.name}`;

// A clonagem continua se o usuário trocar de tela: o estado vive fora do React.
let job: Job | null = null;
const listeners = new Set<() => void>();
const set = (next: Job | null) => {
  job = next;
  listeners.forEach((l) => l());
};
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
export const useCloneJob = () => useSyncExternalStore(subscribe, () => job);

async function start(request: Request, finished: (result: Cloned) => void) {
  const onProgress = new Channel<string>();
  onProgress.onmessage = (line) => job?.running && set({ ...job, line });
  set({ full: full(request), line: "Preparando...", error: "", result: null, running: true });
  try {
    const result = await invoke<Cloned>("github_clone", { request, onProgress });
    set({ ...job!, running: false, result });
    finished(result);
  } catch (e) {
    set({ ...job!, running: false, error: String(e) });
  }
}

const percent = (line: string) => Number(/(\d+)%/.exec(line)?.[1] ?? NaN);
const PARENT = "sheepdesk.clone-parent";

function suggestedParent(projects: Project[]) {
  const saved = localStorage.getItem(PARENT);
  if (saved) return saved;
  const sibling = projects.find((p) => /[\\/]/.test(p.path))?.path.replace(/[\\/]+[^\\/]*[\\/]*$/, "");
  return sibling || "~/projetos";
}

type Props = {
  projects: Project[];
  openSettings: () => void;
  openProject: (id: number) => void;
  /** Atualiza a lista de projetos depois de um clone. */
  changed: () => void;
};

export default function Repos(props: Props) {
  const [provider, setProvider] = useState<ForgeProvider>("github");
  const [listing, setListing] = useState<Listing | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [query, setQuery] = useState("");
  const [owner, setOwner] = useState("");
  const [archived, setArchived] = useState(false);
  const [limit, setLimit] = useState(30);
  const [cloning, setCloning] = useState<Repo | null>(null);
  const current = useCloneJob();

  const label = provider === "gitlab" ? "GitLab" : "GitHub";

  const load = useCallback(async () => {
    setLoading(true);
    setError("");
    setListing(null);
    setOwner("");
    setLimit(30);
    try {
      setListing(await invoke<Listing>(provider === "gitlab" ? "gitlab_repos" : "github_repos"));
    } catch (e) {
      setError(String(e));
    }
    setLoading(false);
  }, [provider]);
  useEffect(() => {
    load();
  }, [load, props.projects.length]);

  const switcher = (
    <div className="segmented" style={{ alignSelf: "flex-start" }}>
      <button type="button" className={provider === "github" ? "active" : ""} onClick={() => setProvider("github")}>
        <IconGitHub size={14} />
        GitHub
      </button>
      <button type="button" className={provider === "gitlab" ? "active" : ""} onClick={() => setProvider("gitlab")}>
        <IconGitLab size={14} />
        GitLab
      </button>
    </div>
  );

  if (error === "sem-login") {
    return (
      <>
        {switcher}
        <div className="empty">
          {provider === "gitlab" ? <IconGitLab size={34} className="ok" /> : <IconGitHub size={34} className="ok" />}
          <h2>Conecte sua conta do {label}</h2>
          <p className="muted">Conecte sua conta para ver e clonar os seus repositórios diretamente no SheepDesk.</p>
          <div className="row center">
            <button className="primary" onClick={props.openSettings}>
              Conectar em IA e integrações
            </button>
            <button onClick={load}>
              <IconRefresh size={14} />
              Tentar de novo
            </button>
          </div>
        </div>
      </>
    );
  }

  const repos = listing?.repos ?? [];
  const owners = [...new Set(repos.map((r) => r.owner))].sort((a, b) => a.localeCompare(b));
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const found = repos.filter((r) => {
    if ((owner && r.owner !== owner) || (!archived && r.archived)) return false;
    const text = `${full(r)} ${r.description} ${r.language}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });

  return (
    <>
      <div className="row">
        {switcher}
        <span className="grow" />
      </div>
      <div className="toolbar-card">
        <input
          className="grow"
          type="search"
          aria-label="Pesquisar repositórios"
          placeholder="Pesquisar por nome, descrição ou linguagem..."
          value={query}
          autoFocus
          onChange={(e) => (setQuery(e.target.value), setLimit(30))}
        />
        <select aria-label="Dono" value={owner} onChange={(e) => (setOwner(e.target.value), setLimit(30))}>
          <option value="">Todos os donos</option>
          {owners.map((o) => (
            <option key={o}>{o}</option>
          ))}
        </select>
        <label className="check small">
          <input type="checkbox" checked={archived} onChange={(e) => setArchived(e.target.checked)} />
          Arquivados
        </label>
        <button onClick={load} disabled={loading}>
          <IconRefresh size={14} />
          Atualizar lista
        </button>
      </div>

      {current && <Progress job={current} openProject={props.openProject} />}
      {error && (
        <div role="alert" className="banner danger">
          <IconAlert size={17} />
          <span className="grow wrap">{error}</span>
          <button onClick={props.openSettings}>Ver o login</button>
        </div>
      )}
      {loading && !listing && <div className="muted">Buscando seus repositórios no {label}...</div>}
      {listing && (
        <>
          <div className="muted small">
            {found.length} de {repos.length} repositórios. Falta algum? Um token restrito só mostra os que foram liberados para ele.
          </div>
          {found.length > 0 && (
            <div className="list">
              {found.slice(0, limit).map((r) => {
                const project = listing.local[full(r).toLowerCase()];
                return (
                  <div key={full(r)} className="service">
                    <div className="grow">
                      <div className="row">
                        <button className="link" title={`Abrir no ${label}`} onClick={() => openUrl(r.url)}>
                          <span className="muted">{r.owner}/</span>
                          <strong>{r.name}</strong> <IconExternalLink size={12} />
                        </button>
                        {r.private && <span className="tag">Privado</span>}
                        {r.fork && <span className="tag">Fork</span>}
                        {r.archived && <span className="tag">Arquivado</span>}
                      </div>
                      {r.description && <div className="muted small wrap">{r.description}</div>}
                    </div>
                    {r.language && <span className="chip">{r.language}</span>}
                    <span className="muted small mono">{r.pushed_at && new Date(r.pushed_at).toLocaleDateString("pt-BR")}</span>
                    {project != null ? (
                      <button className="start" onClick={() => props.openProject(project)}>
                        <IconCheck size={14} />
                        Abrir projeto
                      </button>
                    ) : (
                      <button className="primary" disabled={current?.running} onClick={() => setCloning(r)}>
                        <IconDownload size={14} />
                        Clonar
                      </button>
                    )}
                  </div>
                );
              })}
            </div>
          )}
          {found.length > limit && <button onClick={() => setLimit(limit + 50)}>Mostrar mais ({found.length - limit})</button>}
        </>
      )}

      {cloning && (
        <CloneDialog
          repo={cloning}
          provider={provider}
          projects={props.projects}
          close={() => setCloning(null)}
          confirm={(request) => {
            setCloning(null);
            localStorage.setItem(PARENT, request.parent);
            start(request, () => {
              props.changed();
              load();
            });
          }}
        />
      )}
    </>
  );
}

function Progress({ job, openProject }: { job: Job; openProject: (id: number) => void }) {
  const value = percent(job.line);
  if (job.running) {
    return (
      <div className="banner info" role="status">
        <div className="grow">
          Clonando <b>{job.full}</b>...
          <div className="mono small wrap">{job.line}</div>
          <progress max={100} value={Number.isNaN(value) ? undefined : value} />
        </div>
        <button onClick={() => invoke("github_clone_cancel")}>Cancelar</button>
      </div>
    );
  }
  if (job.error) {
    return (
      <div className="banner danger" role="alert">
        <div className="grow">
          Não foi possível clonar <b>{job.full}</b>.<pre>{job.error}</pre>
        </div>
        <button className="ghost" onClick={() => set(null)}>
          <IconX size={14} />
          Fechar
        </button>
      </div>
    );
  }
  const result = job.result!;
  return (
    <div className="banner success" role="status">
      <IconCheck size={17} />
      <span className="grow wrap">
        <b>{job.full}</b> clonado em <span className="mono">{result.path}</span>.{result.warning && ` ${result.warning}`}
      </span>
      {result.project != null && (
        <button className="primary" onClick={() => (set(null), openProject(result.project!))}>
          Abrir projeto
        </button>
      )}
      <button className="ghost" onClick={() => set(null)}>
        <IconX size={14} />
        Fechar
      </button>
    </div>
  );
}

function CloneDialog(props: {
  repo: Repo;
  provider: ForgeProvider;
  projects: Project[];
  close: () => void;
  confirm: (request: Request) => void;
}) {
  const [parent, setParent] = useState(() => suggestedParent(props.projects));
  const [folder, setFolder] = useState(props.repo.name);
  const [add, setAdd] = useState(true);
  const [profile, setProfile] = useState("");
  const [newProfile, setNewProfile] = useState("");
  const [profiles, setProfiles] = useState<Profile[]>([]);
  useEffect(() => {
    api.listProfiles().then(setProfiles, () => {});
  }, []);

  async function pick() {
    const dir = await open({ directory: true });
    if (dir) setParent(dir);
  }

  return (
    <div className="overlay">
      <form
        className="modal"
        onKeyDown={(e) => e.key === "Escape" && props.close()}
        onSubmit={(e) => {
          e.preventDefault();
          props.confirm({
            owner: props.repo.owner,
            name: props.repo.name,
            parent: parent.trim(),
            folder: folder.trim(),
            add,
            profile: add && profile && profile !== "new" ? Number(profile) : null,
            new_profile: add && profile === "new" ? newProfile.trim() : null,
            provider: props.provider,
          });
        }}
      >
        <h2>Clonar {full(props.repo)}</h2>
        <label>
          Clonar dentro de
          <div className="row">
            <input className="grow mono" value={parent} required onChange={(e) => setParent(e.target.value)} />
            <button type="button" onClick={pick}>
              <IconFolder size={14} />
              Escolher
            </button>
          </div>
          {navigator.userAgent.includes("Windows") && (
            <span className="small muted">Um caminho como ~/projetos clona dentro do WSL, onde o Docker é bem mais rápido.</span>
          )}
        </label>
        <label>
          Nome da pasta
          <input className="mono" value={folder} required onChange={(e) => setFolder(e.target.value)} />
        </label>
        <label className="check">
          <input type="checkbox" checked={add} onChange={(e) => setAdd(e.target.checked)} />
          Adicionar ao SheepDesk
        </label>
        <label>
          Perfil de trabalho
          <select value={profile} disabled={!add} onChange={(e) => setProfile(e.target.value)}>
            <option value="">Nenhum</option>
            {profiles.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
            <option value="new">+ Criar um perfil novo</option>
          </select>
        </label>
        {add && profile === "new" && (
          <label>
            Nome do perfil
            <input value={newProfile} required autoFocus onChange={(e) => setNewProfile(e.target.value)} />
          </label>
        )}
        <div className="row end">
          <button type="button" onClick={props.close}>
            Cancelar
          </button>
          <button className="primary" autoFocus>
            <IconDownload size={14} />
            Clonar
          </button>
        </div>
      </form>
    </div>
  );
}
