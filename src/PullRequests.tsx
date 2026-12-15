import { useCallback, useEffect, useState } from "react";
import { ai, Pulls, SEVERITIES, SEVERITY_NAMES, useJobs } from "./ai";
import { Project } from "./api";
import { IconAlert, IconPullRequest, IconRefresh, IconSparkles } from "./Icons";
import PrView from "./PrView";

export function ago(iso: string) {
  const minutes = Math.floor((Date.now() - new Date(iso).getTime()) / 60000);
  if (minutes < 1) return "agora";
  if (minutes < 60) return `há ${minutes} min`;
  if (minutes < 60 * 24) return `há ${Math.floor(minutes / 60)} h`;
  const days = Math.floor(minutes / 1440);
  return days < 30 ? `há ${days} dia${days > 1 ? "s" : ""}` : new Date(iso).toLocaleDateString("pt-BR");
}

type Props = { project: Project; openSettings: () => void; tasksChanged: () => Promise<unknown> };

export default function PullRequests({ project, openSettings, tasksChanged }: Props) {
  const [data, setData] = useState<Pulls | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [open, setOpen] = useState<number | null>(null);
  const [search, setSearch] = useState("");
  const jobOf = useJobs();

  const reload = useCallback(async () => {
    setLoading(true);
    try {
      setData(await ai.pulls(project.id));
      setError("");
    } catch (e) {
      setError(String(e));
    }
    setLoading(false);
  }, [project.id]);

  useEffect(() => {
    reload();
  }, [reload]);

  const shown = data?.pulls.filter((p) => `#${p.number} ${p.title} ${p.author} ${p.head}`.toLowerCase().includes(search.toLowerCase()));

  return (
    <>
      <div className="toolbar-card">
        <IconPullRequest size={15} className="ok" />
        <span className="muted small grow">
          {data ? `${data.repository} · ${data.pulls.length} PR(s) aberto(s)${data.source === "anonimo" ? " · sem login no GitHub" : ""}` : ""}
        </span>
        {data && data.pulls.length > 4 && (
          <input aria-label="Filtrar PRs" placeholder="Filtrar..." value={search} onChange={(e) => setSearch(e.target.value)} />
        )}
        <button onClick={openSettings}>
          <IconSparkles size={14} />
          IA e integrações
        </button>
        <button disabled={loading} onClick={reload}>
          <IconRefresh size={14} />
          {loading ? "Consultando o GitHub..." : "Atualizar"}
        </button>
      </div>

      {error && (
        <div role="alert" className="banner danger">
          <IconAlert size={17} />
          <span className="grow wrap">{error}</span>
          <button onClick={openSettings}>Conectar o GitHub</button>
        </div>
      )}

      {!data && loading && <div className="empty muted">Buscando os pull requests...</div>}
      {data && !data.pulls.length && !error && <div className="empty muted">Nenhum pull request aberto neste repositório.</div>}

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

      {open !== null && (
        <PrView
          key={open}
          project={project}
          number={open}
          close={() => {
            setOpen(null);
            reload();
          }}
          openSettings={openSettings}
          tasksChanged={tasksChanged}
        />
      )}
    </>
  );
}
