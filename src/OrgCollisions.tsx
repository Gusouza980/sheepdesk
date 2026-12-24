// Colisões: PRs e branches que mexem nos mesmos arquivos, e o trabalho deste computador contra os PRs dos outros.
import { openUrl } from "@tauri-apps/plugin-opener";
import { useState } from "react";
import { flowApi, projectName, type Side, useLoad } from "./flow";
import { IconCheck, IconEyeOff, IconGitBranch } from "./Icons";
import { Failed, NotRead, ProjectPick, Reload } from "./OrgFlow";
import type { OrgProps } from "./OrgPeople";
import { tr } from "./i18n";

export default function OrgCollisions({ view, status, start, openPull, openSettings }: OrgProps & { start?: string; openPull: (project: string, number: number) => void; openSettings: () => void }) {
  const { data, error, loading, load } = useLoad(`collisions:${status.org}`, flowApi.collisions);
  const [only, setOnly] = useState(start && view.projects.some((p) => p.id === start) ? start : "");
  const list = (data ?? []).filter((r) => view.projects.some((p) => p.id === r.project) && (!only || r.project === only));
  const hits = list.flatMap((r) => r.hits.map((h) => ({ ...h, project: r.project })));
  const pairs = list.flatMap((r) => r.pairs.map((p) => ({ ...p, project: r.project })));
  const here = list.filter((r) => r.here);
  return (
    <div className="stack">
      <div className="row between team-bar">
        <p className="muted small org-p lib-help grow">{tr.flow.collideHelp}</p>
        <div className="row"><ProjectPick view={view} value={only} set={setOnly} all={tr.team.allProjects} /><Reload loading={loading} load={load} /></div>
      </div>
      <Failed text={error} />
      {list.filter((r) => r.error).map((r) => <NotRead key={r.project} name={projectName(view, r.project)} text={r.error!} openSettings={openSettings} />)}
      {list.filter((r) => !r.error && r.branches_error).map((r) => <NotRead key={`b${r.project}`} name={projectName(view, r.project)} text={`${tr.flow.branchesNotRead} ${r.branches_error}`} openSettings={openSettings} />)}
      {!data && loading && <p className="muted small org-p"><span className="spinner" /> {tr.flow.collideReading}</p>}
      {data && (
        <>
          <section className="team-group">
            <h3><strong>{tr.flow.collideHere}</strong> <span className="tab-count">{hits.length}</span></h3>
            <p className="muted small org-p"><IconEyeOff size={12} /> {tr.flow.collidePrivate}</p>
            {hits.length === 0 && <p className="small org-p flow-gap">{here.length ? tr.flow.collideHereNone(here.map((r) => `${projectName(view, r.project)} (${r.here![0]})`).join(", ")) : tr.flow.collideHereEmpty}</p>}
            {hits.length > 0 && (
              <ul className="team-list flow-gap">
                {hits.map((h) => <li key={`${h.project}:${h.pull.number}`} className="flow-item"><Where side={h.pull} project={h.project} openPull={openPull} /><span className="muted small">{projectName(view, h.project)}</span><Files files={h.files} total={h.total} /></li>)}
              </ul>
            )}
          </section>
          <section className="team-group">
            <h3><strong>{tr.flow.collideTeam}</strong> <span className="tab-count">{pairs.length}</span></h3>
            {pairs.length === 0 ? (
              <div className="empty"><IconCheck size={28} className="ok" /><p>{tr.flow.collideNone}</p></div>
            ) : (
              <ul className="team-list">
                {pairs.map((p, i) => (
                  <li key={i} className="flow-item">
                    <Where side={p.a} project={p.project} openPull={openPull} />
                    <Where side={p.b} project={p.project} openPull={openPull} />
                    <span className="muted small">{projectName(view, p.project)}</span>
                    <Files files={p.files} total={p.total} />
                  </li>
                ))}
              </ul>
            )}
          </section>
          {list.some((r) => r.partial) && <p className="muted small org-p">{tr.flow.collidePartial}</p>}
        </>
      )}
    </div>
  );
}

function Where({ side: s, project, openPull }: { side: Side; project: string; openPull: (project: string, number: number) => void }) {
  return (
    <span className="flow-side">
      {s.number === null
        ? <span className="grow"><IconGitBranch size={12} /> <b className="mono">{s.title}</b></span>
        : <button type="button" className="link grow" onClick={() => openPull(project, s.number!)}><b>{s.title}</b> <span className="mono">#{s.number}</span></button>}
      <span className="muted small">{s.author}{s.number === null && ` · ${tr.flow.branchOnly}`}</span>
      {s.mine && <span className="tag team-asked">{tr.flow.yours}</span>}
      {s.url && <button type="button" className="ghost" onClick={() => void openUrl(s.url)}>{tr.flow.openOutside}</button>}
    </span>
  );
}

function Files({ files, total }: { files: string[]; total: number }) {
  const shown = files.slice(0, 3);
  const rest = files.slice(3);
  return (
    <div className="small mono flow-files">
      {shown.map((f) => <div key={f}>{f}</div>)}
      {total > shown.length && <details><summary>{tr.flow.moreFiles(total - shown.length)}</summary>{rest.map((f) => <div key={f}>{f}</div>)}</details>}
    </div>
  );
}
