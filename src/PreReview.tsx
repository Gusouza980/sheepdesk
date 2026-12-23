// O pré-review: a IA do autor revisa a branch, com as regras do time, antes de pedir revisão.
import { useCallback, useEffect, useState } from "react";
import { SEVERITY_NAMES } from "./ai";
import { IconAlert, IconCheck, IconCode, IconSparkles } from "./Icons";
import Markdown from "./Markdown";
import { notify } from "./notifications";
import { ago } from "./PullRequests";
import { cancelJob, dismissJob, preKey, PreState, startPre, teamApi, useJob } from "./team";
import { tr } from "./i18n";

type Props = {
  projectId: number;
  branch: string;
  base: string;
  /** O time ainda não deixa pedir revisão: só rascunho. */
  onBlock: (blocked: boolean) => void;
};

/** Só aparece quando a pasta é de um projeto da organização que usa o pré-review. */
export default function PreReview({ projectId, branch, base, onBlock }: Props) {
  const [state, setState] = useState<PreState | null>(null);
  const [error, setError] = useState("");
  const [reason, setReason] = useState<{ index: number; text: string } | null>(null);
  const job = useJob(preKey(projectId));

  const load = useCallback(() => teamApi.preState(projectId, branch).then(setState, (e) => setError(String(e))), [projectId, branch]);
  useEffect(() => void load(), [load, job?.running]);
  useEffect(() => onBlock(!!state?.block), [state?.block, onBlock]);

  if (error && !state) return <div className="banner warning small"><span className="grow wrap">{error}</span></div>;
  if (!state?.project || state.policy.pre_review === "off") return null;

  const { result, block, policy } = state;
  const fresh = result?.head_sha === state.head_sha;
  const open = result?.findings.filter((_, i) => !(i in result.dismissed)).length ?? 0;

  async function dismiss(index: number, text: string | null) {
    setError("");
    try {
      setState(await teamApi.preDismiss(projectId, branch, index, text));
      setReason(null);
    } catch (e) {
      setError(String(e));
    }
  }

  const summary = block
    ? { missing: tr.team.blockMissing, stale: tr.team.blockStale, open: tr.team.blockOpen }[block]
    : !result ? tr.team.preSuggest : !fresh ? tr.team.preStale : open ? tr.team.preOpen(open) : tr.team.preClean;

  return (
    <section className={"team-pre" + (block ? " is-blocked" : fresh ? " is-done" : "")}>
      <div className="row">
        {block ? <IconAlert size={16} className="warn" /> : fresh ? <IconCheck size={16} className="ok" /> : <IconSparkles size={16} />}
        <div className="grow">
          <strong>{tr.team.preTitle}</strong> <span className="tag">{policy.pre_review === "required" ? tr.team.preRequired : tr.team.preRecommended}</span>
          <div className="small muted">{summary} {tr.team.preRules(state.rules)}</div>
        </div>
        {job?.running ? (
          <button type="button" onClick={() => cancelJob(preKey(projectId))}>{tr.common.cancel}</button>
        ) : (
          <button type="button" className={block === "missing" || block === "stale" ? "primary" : ""} disabled={!base || base === branch} onClick={() => { setError(""); void startPre(projectId, base, branch); }}>
            <IconSparkles size={14} />
            {result ? tr.team.preAgain : tr.team.preRun}
          </button>
        )}
      </div>
      {job?.running && <div className="small muted"><span className="spinner" /> {job.stage}{job.chars > 0 && ` · ${job.chars}`}</div>}
      {job?.error && <div className="banner danger small"><span className="grow wrap">{job.error}</span><button type="button" onClick={() => dismissJob(preKey(projectId))}>{tr.common.close}</button></div>}
      {error && <div className="banner danger small"><span className="grow wrap">{error}</span></div>}
      {state.dirty && <div className="small warn">{tr.team.preDirty}</div>}

      {result && (result.findings.length > 0 || result.unparsed.length > 0 || result.skipped.length > 0) && (
        <div className="team-pre-list">
          {result.unparsed.map((text, i) => <div key={i} className="note"><Markdown text={text} /></div>)}
          {result.findings.map((f, i) => {
            const why = result.dismissed[i];
            return (
              <article key={i} className={"finding " + f.severity + (why ? " is-dismissed" : "")}>
                <div className="row">
                  <span className={"pill sev " + f.severity}>{SEVERITY_NAMES[f.severity]}</span>
                  <strong className="grow wrap">{f.title}</strong>
                  {f.file && (
                    <button type="button" className="link mono small" title={tr.team.openEditor} onClick={() => teamApi.openAt(projectId, f.file, f.line ?? 1).catch((e) => notify(tr.team.openEditor, String(e), "danger"))}>
                      <IconCode size={12} /> {f.file}{f.line ? `:${f.line}` : ""}
                    </button>
                  )}
                </div>
                {why ? (
                  <div className="row small">
                    <span className="grow wrap"><b>{tr.team.notApplicable}</b>: {why}</span>
                    <button type="button" className="ghost" onClick={() => void dismiss(i, null)}>{tr.team.undo}</button>
                  </div>
                ) : (
                  <>
                    <Markdown text={f.description} />
                    {f.suggestion && <div className="suggestion"><div className="muted small">{tr.pulls.suggestion}</div><Markdown text={f.suggestion} /></div>}
                    {reason?.index === i ? (
                      // Não é um <form>: isto fica dentro do formulário do PR.
                      <div className="row">
                        <input
                          autoFocus
                          className="grow"
                          maxLength={300}
                          value={reason.text}
                          placeholder={tr.team.whyNot}
                          aria-label={tr.team.whyNot}
                          onChange={(e) => setReason({ index: i, text: e.target.value })}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") { e.preventDefault(); if (reason.text.trim()) void dismiss(i, reason.text); }
                            if (e.key === "Escape") { e.stopPropagation(); setReason(null); }
                          }}
                        />
                        <button type="button" disabled={!reason.text.trim()} onClick={() => void dismiss(i, reason.text)}>{tr.common.save}</button>
                      </div>
                    ) : (
                      <div className="row end"><button type="button" className="ghost" onClick={() => setReason({ index: i, text: "" })}>{tr.team.notApplicable}</button></div>
                    )}
                  </>
                )}
              </article>
            );
          })}
          {result.skipped.length > 0 && <details className="small muted"><summary>{tr.pulls.filesLeftOutOfAnalysis(result.skipped.length)}</summary>{result.skipped.map((s) => <div key={s} className="mono wrap">{s}</div>)}</details>}
          <span className="muted small">{result.provider}{result.model && ` · ${result.model}`} · {ago(new Date(result.at * 1000).toISOString())}. {tr.team.preShared}</span>
        </div>
      )}
    </section>
  );
}
