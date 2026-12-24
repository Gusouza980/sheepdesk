// Métricas de fluxo: do time e do projeto. Não existe, de propósito, número nem filtro por pessoa.
import { useState } from "react";
import { type Flow, flowApi, projectName, useLoad } from "./flow";
import { IconEyeOff } from "./Icons";
import { Failed, NotRead, Reload } from "./OrgFlow";
import type { OrgProps } from "./OrgPeople";
import { decimal, tr } from "./i18n";

const PERIODS = [14, 30, 90];

/** Segundos em uma medida só, sem falsa precisão. */
function span(s: number) {
  if (s < 3600) return tr.flow.minutes(Math.max(1, Math.round(s / 60)));
  if (s < 172_800) return tr.flow.hours(Math.round(s / 3600));
  return tr.flow.days(decimal(s / 86_400, 1));
}

export default function OrgMetrics({ view, status, openSettings }: OrgProps & { openSettings: () => void }) {
  const [scope, setScope] = useState("");
  const [days, setDays] = useState(30);
  const [kind, id] = scope.split(":");
  const ids = view.projects.filter((p) => !scope || (kind === "p" ? p.id === id : p.teams.includes(id))).map((p) => p.id);
  const teams = view.teams.filter((t) => view.projects.some((p) => p.teams.includes(t.id)));
  const { data, error, loading, load } = useLoad(`metrics:${status.org}:${days}:${ids.join()}`, () => flowApi.metrics(ids, days));
  const read = data?.projects.filter((p) => p.flow) ?? [];
  return (
    <div className="stack">
      <div className="row between team-bar">
        <div className="row flow-filters">
          <select aria-label={tr.flow.scope} value={scope} onChange={(e) => setScope(e.target.value)}>
            <option value="">{tr.team.allProjects}</option>
            {teams.length > 0 && <optgroup label={tr.work.teams}>{teams.map((t) => <option key={t.id} value={`t:${t.id}`}>{t.name}</option>)}</optgroup>}
            {view.projects.length > 0 && <optgroup label={tr.org.tabProjects}>{view.projects.map((p) => <option key={p.id} value={`p:${p.id}`}>{p.name}</option>)}</optgroup>}
          </select>
          <div className="segmented" role="group" aria-label={tr.flow.period}>
            {PERIODS.map((d) => <button key={d} type="button" aria-pressed={days === d} className={days === d ? "active" : ""} onClick={() => setDays(d)}>{tr.flow.lastDays(d)}</button>)}
          </div>
        </div>
        <Reload loading={loading} load={load} />
      </div>
      <Failed text={error} />
      {!data && loading && <p className="muted small org-p"><span className="spinner" /> {tr.flow.metricReading}</p>}
      {data?.projects.filter((p) => p.error).map((p) => <NotRead key={p.project} name={projectName(view, p.project)} text={p.error!} openSettings={openSettings} />)}
      {data && read.length > 0 && (data.all.state === "ok" ? <Numbers of={data.all} /> : <div className="empty"><h2>{tr.flow.notEnough}</h2><p className="muted">{data.all.state === "few_pulls" ? tr.flow.fewPulls : tr.flow.fewPeople}</p></div>)}
      {read.length > 1 && (
        <div className="card flow-scroll">
          <table className="flow-table">
            <thead><tr><th>{tr.common.project}</th><th>{tr.flow.mPulls}</th><th>{tr.flow.mFirst}</th><th>{tr.flow.mMerge}</th><th>{tr.flow.mRounds}</th><th>{tr.flow.mSize}</th></tr></thead>
            <tbody>
              {read.map((p) => {
                const f = p.flow!;
                return (
                  <tr key={p.project}>
                    <th scope="row">{projectName(view, p.project)}</th>
                    {f.state === "ok"
                      ? <><td>{f.pulls}</td><td>{f.first_review === null ? "–" : span(f.first_review)}</td><td>{span(f.to_merge)}</td><td>{decimal(f.rounds, 1)}</td><td>{tr.flow.lines(f.lines)}</td></>
                      : <td colSpan={5} className="muted">{tr.flow.notEnough}</td>}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <p className="muted small org-p"><IconEyeOff size={12} /> {tr.flow.metricNever}</p>
    </div>
  );
}

function Numbers({ of: f }: { of: Extract<Flow, { state: "ok" }> }) {
  const items: [string, string, string][] = [
    [tr.flow.mFirst, f.first_review === null ? "–" : span(f.first_review), f.first_review === null ? tr.flow.mFirstNone : tr.flow.mFirstHint],
    [tr.flow.mMerge, span(f.to_merge), tr.flow.mMergeHint],
    [tr.flow.mRounds, decimal(f.rounds, 1), tr.flow.mRoundsHint(f.no_changes)],
    [tr.flow.mSize, tr.flow.lines(f.lines), tr.flow.mSizeHint],
  ];
  return (
    <>
      <dl className="flow-numbers">{items.map(([name, value, hint]) => <div key={name} className="card"><dt>{name}</dt><dd>{value}</dd><p className="muted small org-p">{hint}</p></div>)}</dl>
      <p className="muted small org-p">{tr.flow.basedOn(f.pulls)}{f.partial && ` ${tr.flow.partial}`}</p>
    </>
  );
}
