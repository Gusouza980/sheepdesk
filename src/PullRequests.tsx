import { Suspense, lazy, useCallback, useEffect, useState } from "react";
import { ai, Pulls, SEVERITIES, SEVERITY_NAMES, useJobs } from "./ai";
import { api, GitBranch, Project } from "./api";
import type { InitialLaunch } from "./AiSessionsTab";
import CiStatus from "./CiStatus";
import { IconAlert, IconGitHub, IconGitLab, IconPullRequest, IconRefresh, IconSparkles } from "./Icons";

const CreatePrModal = lazy(() => import("./CreatePrModal"));
const IssuesModal = lazy(() => import("./IssuesModal"));
const PrView = lazy(() => import("./PrView"));

export function ago(iso: string) {
  const minutes = Math.floor((Date.now() - new Date(iso).getTime()) / 60000);
  if (minutes < 1) return "agora";
  if (minutes < 60) return `há ${minutes} min`;
  if (minutes < 60 * 24) return `há ${Math.floor(minutes / 60)} h`;
  const days = Math.floor(minutes / 1440);
  return days < 30 ? `há ${days} dia${days > 1 ? "s" : ""}` : new Date(iso).toLocaleDateString("pt-BR");
}

const TTL = 90_000;
const prCache = new Map<number, { data: Pulls; at: number }>();

type Props = {
  project: Project;
  /** PR a abrir ao entrar. */
  initialPull?: number;
  onInitialOpened?: () => void;
  openSettings: () => void;
  tasksChanged: () => Promise<unknown>;
  onFixCiWithAi?: (launch: InitialLaunch) => void;
};

export default function PullRequests({ project, initialPull, onInitialOpened, openSettings, tasksChanged, onFixCiWithAi }: Props) {
  const cached = prCache.get(project.id);
  const [data, setData] = useState<Pulls | null>(cached?.data ?? null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(!cached);
  const [open, setOpen] = useState<number | null>(initialPull ?? null);
  useEffect(() => {
    if (initialPull) onInitialOpened?.();
  }, []);
  const [creating, setCreating] = useState<{ head: string; branches: GitBranch[] } | null>(null);
  const [issuesOpen, setIssuesOpen] = useState(false);
  const [search, setSearch] = useState("");
  const jobOf = useJobs();

  const reload = useCallback(async (force = false) => {
    const hit = prCache.get(project.id);
    if (!force && hit && Date.now() - hit.at < TTL) {
      setData(hit.data);
      setLoading(false);
      return;
    }
    setLoading(true);
    try {
      const next = await ai.pulls(project.id);
      prCache.set(project.id, { data: next, at: Date.now() });
      setData(next);
      setError("");
    } catch (e) {
      setError(String(e));
    }
    setLoading(false);
  }, [project.id]);

  useEffect(() => {
    reload(false);
  }, [reload]);

  async function openCreate() {
    try {
      const git = await api.gitStatus(project.id);
      if (!git || !git.branch) {
        setError("Abra ou inicialize um repositório Git antes de criar um PR.");
        return;
      }
      setCreating({ head: git.branch, branches: git.branches });
    } catch (e) {
      setError(String(e));
    }
  }

  const shown = data?.pulls.filter((p) => `#${p.number} ${p.title} ${p.author} ${p.head}`.toLowerCase().includes(search.toLowerCase()));
  const rl = data?.rate_limit;
  const provider = data?.provider ?? "github";
  const isGitLab = provider === "gitlab";
  const noun = isGitLab ? "MR" : "PR";

  return (
    <>
      <div className="toolbar-card">
        <IconPullRequest size={15} className="ok" />
        <span className="muted small grow">
          {data ? `${data.repository} · ${data.pulls.length} ${noun}(s) aberto(s)` : ""}
        </span>
        {data && (
          <span className="tag" title="Plataforma detectada pelo remoto origin">
            {isGitLab ? <IconGitLab size={12} /> : <IconGitHub size={12} />}
            {isGitLab ? "GitLab" : "GitHub"}
          </span>
        )}
        {data && (
          <span className={"tag" + (data.source === "anonimo" ? " warn" : "")} title="Origem da autenticação">
            auth: {data.source}
          </span>
        )}
        {rl?.remaining != null && rl.limit != null && (
          <span className="pill mono" title="Requisições restantes na janela atual">
            {rl.remaining}/{rl.limit} req
          </span>
        )}
        {data && data.pulls.length > 4 && (
          <input aria-label={`Filtrar ${noun}s`} placeholder="Filtrar..." value={search} onChange={(e) => setSearch(e.target.value)} />
        )}
        {project.branch && (
          <>
            <button type="button" onClick={() => setIssuesOpen(true)}>
              {isGitLab ? <IconGitLab size={14} /> : <IconGitHub size={14} />}
              Issues
            </button>
            <button className="primary" onClick={openCreate}>
              <IconPullRequest size={14} />
              Criar {noun}
            </button>
          </>
        )}
        <button onClick={openSettings}>
          <IconSparkles size={14} />
          IA e integrações
        </button>
        <button disabled={loading} onClick={() => reload(true)}>
          <IconRefresh size={14} />
          {loading ? "Consultando..." : "Atualizar"}
        </button>
      </div>

      {error && (
        <div role="alert" className="banner danger">
          <IconAlert size={17} />
          <pre className="grow wrap">{error}</pre>
          <button onClick={openSettings}>Configurar integrações</button>
        </div>
      )}

      {!data && loading && <div className="empty muted">Buscando os {isGitLab ? "merge requests" : "pull requests"}...</div>}
      {data && !data.pulls.length && !error && (
        <div className="empty muted">Nenhum {isGitLab ? "merge request" : "pull request"} aberto neste repositório.</div>
      )}

      <div className="pr-list">
        {shown?.map((pr) => {
          const badge = data!.badges[pr.number];
          const working = (["review", "summary"] as const).filter((k) => jobOf(project.id, pr.number, k)?.running);
          return (
            <button key={pr.number} className="pr-row" onClick={() => setOpen(pr.number)}>
              <span className={"pr-icon" + (pr.draft ? " draft" : "")}>
                <IconPullRequest size={15} />
              </span>
              <span className="grow">
                <span className="pr-title">
                  <strong>{pr.title}</strong> <span className="muted mono">#{pr.number}</span>
                  {pr.draft && <span className="tag">rascunho</span>}
                </span>
                <span className="muted small wrap">
                  {pr.author} · <span className="chip mono">{pr.head}</span> → <span className="chip mono">{pr.base}</span> · atualizado{" "}
                  {ago(pr.updated_at)}
                </span>
              </span>
              <span className="row badges">
                {working.map((k) => (
                  <span key={k} className="pill">
                    <span className="spinner" /> {k === "review" ? "revisando" : "resumindo"}
                  </span>
                ))}
                {badge?.review &&
                  (Object.keys(badge.review).length ? (
                    SEVERITIES.filter((s) => badge.review![s]).map((s) => (
                      <span key={s} className={"pill sev " + s} title={`${badge.review![s]} achado(s) de nível ${SEVERITY_NAMES[s]}`}>
                        {badge.review![s]} {SEVERITY_NAMES[s]}
                      </span>
                    ))
                  ) : (
                    <span className="pill ok-pill">✓ sem achados</span>
                  ))}
                {badge?.summary_sha && <span className="pill">resumo ✓</span>}
                {((badge?.review_sha && badge.review_sha !== pr.head_sha) || (badge?.summary_sha && badge.summary_sha !== pr.head_sha)) && (
                  <span className="pill stale" title="O PR recebeu commits depois da última análise">
                    PR mudou
                  </span>
                )}
              </span>
            </button>
          );
        })}
      </div>

      <CiStatus
        projectId={project.id}
        provider={provider}
        branch={project.branch}
        openSettings={openSettings}
        onFixCiWithAi={onFixCiWithAi}
      />

      {creating && (
        <Suspense fallback={null}>
          <CreatePrModal
            projectId={project.id}
            provider={provider}
            headBranch={creating.head}
            branches={creating.branches}
            close={() => setCreating(null)}
            created={(prNumber) => {
              setCreating(null);
              reload(true);
              setOpen(prNumber);
            }}
          />
        </Suspense>
      )}

      {issuesOpen && (
        <Suspense fallback={null}>
          <IssuesModal
            projectId={project.id}
            projectName={project.name}
            provider={provider}
            close={() => setIssuesOpen(false)}
            openSettings={openSettings}
            onImported={(createdBranch) => {
              tasksChanged();
              if (createdBranch) reload(true);
            }}
          />
        </Suspense>
      )}

      {open !== null && (
        <Suspense fallback={null}>
          <PrView
            key={open}
            project={project}
            number={open}
            provider={provider}
            close={() => {
              setOpen(null);
              reload(true);
            }}
            openSettings={openSettings}
            tasksChanged={tasksChanged}
          />
        </Suspense>
      )}
    </>
  );
}
