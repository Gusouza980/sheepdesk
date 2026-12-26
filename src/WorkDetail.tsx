// Um trabalho inteiro numa tela: em que etapa está, o que já foi verificado e o que fazer agora.
import { openUrl } from "@tauri-apps/plugin-opener";
import { type ReactNode, useEffect, useState } from "react";
import type { AiSessionView } from "./AiSessionsTab";
import { api, type Editor } from "./api";
import { IconAlert, IconArrowLeft, IconCheck, IconClock, IconCode, IconExternalLink, IconPlay, IconRefresh, IconSparkles, IconTasks, IconTerminal, IconTrash } from "./Icons";
import { notify } from "./notifications";
import { agentLabel, formatTimestamp, permissionInfo } from "./sessionInfo";
import { type FixSource, live, type Next, stageOf, workApi } from "./job";
import TaskKeep, { hasTask, keptText } from "./TaskKeep";
import WorkSteps, { tone } from "./WorkSteps";
import { tr } from "./i18n";

export type WorkActions = {
  terminal: () => void;
  /** A execução das fases, quando o trabalho é do ralph. */
  run?: () => void;
  look: (tab: "diff" | "tests" | "cross-review") => void;
  playbook: () => void;
  ship: () => void;
  /** Só o commit, no trabalho feito direto na branch de destino. */
  commit: () => void;
  /** Abre o projeto na branch do trabalho. */
  tryOut: () => void;
  fix: (source: FixSource) => void;
  clean: () => void;
  handoff?: () => void;
  openTask?: () => void;
  /** Lê de novo a pasta e o PR. */
  refresh: () => void;
  reload: () => void;
};

type Tone = "ok" | "bad" | "warn" | "busy" | "off";
const TONE = { ok: "ok", failed: "bad", stale: "warn", missing: "off", none: "off", running: "busy", unknown: "warn", waiting: "off", changes: "bad", approved: "ok", open: "ok", closed: "bad", merged: "ok" } as const satisfies Record<string, Tone>;

function Line({ tone, name, children, action }: { tone: Tone; name: string; children: ReactNode; action?: ReactNode }) {
  return (
    <li>
      <span className={"job-mark " + tone}>{tone === "ok" ? <IconCheck size={13} /> : tone === "busy" ? <span className="spinner" /> : tone === "off" ? <IconClock size={13} /> : <IconAlert size={13} />}</span>
      <strong>{name}</strong>
      <span className="grow muted">{children}</span>
      {action && <span className="row">{action}</span>}
    </li>
  );
}

function OpenEditor({ id }: { id: string }) {
  const [editor, setEditor] = useState<Editor | null>(null);
  useEffect(() => {
    api.listEditors().then((all) => setEditor(all.find((e) => e.id === localStorage.getItem("editor")) ?? all[0] ?? null), () => {});
  }, []);
  if (!editor) return null;
  return <button type="button" onClick={() => workApi.openEditor(id, editor.id).catch((e) => notify(editor.name, String(e), "danger"))}><IconCode size={14} />{tr.system.openIn(editor.name)}</button>;
}

export default function WorkDetail({ session: s, act, close, refreshing, running, error }: { session: AiSessionView; act: WorkActions; close: () => void; refreshing: boolean; running: boolean; error: string }) {
  const { work: w } = s;
  const stage = stageOf(s);
  const state = live(s);
  const { pull } = w;
  const [output, setOutput] = useState(false);

  async function finish() {
    try {
      await api.moveTask(s.task_id!, 3, null);
      notify(tr.job.taskFinished, w.task_title ?? "", "success");
      act.reload();
    } catch (e) {
      notify(tr.job.task, String(e), "danger");
    }
  }

  const canFinish = s.task_id != null && w.task_title !== null && !w.task_done;
  const test = () => (w.playbook ? act.playbook() : act.look("tests"));
  const run: Record<Next, () => void> = {
    talk: act.terminal,
    terminal: act.run && state !== "waiting" ? act.run : act.terminal,
    test,
    fix_trial: () => act.fix("trial"),
    fix_tests: () => act.fix("tests"),
    review: () => act.look("cross-review"),
    fix_review: () => act.fix("review"),
    ship: act.ship,
    commit: act.commit,
    send: act.ship,
    fix_ci: () => act.fix("ci"),
    fix_comments: () => act.fix("comments"),
    open_pull: () => void openUrl(pull!.url),
    diff: () => act.look("diff"),
    finish: () => void finish(),
    clean: act.clean,
  };
  const next: Next = stage.next === "finish" && !canFinish ? "clean" : stage.next;
  // As verificações avisam, mas não prendem ninguém.
  const inPlace = s.branch === s.base_branch;
  const early = inPlace && stage.step === "check";
  const mayShip = !inPlace && (stage.step === "check" || stage.why === "pull_closed") && s.ahead_commits + s.changed_files > 0;

  return (
    <div className="job-detail">
      <div className="row between">
        <button type="button" className="ghost" onClick={close}><IconArrowLeft size={14} />{tr.job.back}</button>
        <span className="row">
          {pull && pull.read_at > 0 && <span className="muted small">{tr.job.readAt(formatTimestamp(pull.read_at))}</span>}
          <button type="button" className="ghost" disabled={refreshing} onClick={act.refresh}>{refreshing ? <span className="spinner" /> : <IconRefresh size={14} />}{tr.common.refresh}</button>
        </span>
      </div>

      <header>
        <h2>{w.title}</h2>
        <p className="muted small">{s.project_name} · {agentLabel(s.agent)}{s.model && ` (${s.model})`} · {permissionInfo(s.permission_mode).badge} · <span className="mono">{inPlace ? s.branch : `${s.base_branch} → ${s.branch}`}</span></p>
      </header>

      <WorkSteps stage={stage} noPull={inPlace} />

      <div className={"job-next " + tone(stage)}>
        <div className="grow">
          <strong>{tr.job.why[stage.why]}</strong>
          {state === "waiting" && stage.why !== "ai_waiting" && <div className="small muted">{tr.job.waitingToo}</div>}
        </div>
        {mayShip && <button type="button" className="ghost" onClick={act.ship}>{tr.job.shipAnyway}</button>}
        {early && next !== "commit" && s.changed_files > 0 && <button type="button" className="ghost" onClick={act.commit}>{tr.job.next.commit}</button>}
        {early && !s.changed_files && canFinish && <button type="button" className="ghost" onClick={() => void finish()}>{tr.job.next.finish}</button>}
        {stage.step === "done" && next === "finish" && <button type="button" onClick={act.clean}><IconTrash size={14} />{tr.job.clean}</button>}
        <button type="button" className="primary" disabled={running} onClick={run[next]}>{running && <span className="spinner" />}{next === "terminal" && run.terminal === act.run ? tr.harnessRun.open : tr.job.next[next === "terminal" && w.talk ? "talk" : next]}</button>
      </div>
      {error && <div className="banner warning small"><IconAlert size={15} /><span className="grow wrap">{tr.job.refreshFailed}: {error}</span></div>}

      <ul className="job-lines">
        <Line tone={s.changed_files + s.ahead_commits ? "ok" : "off"} name={tr.job.changes} action={<button type="button" className="ghost" onClick={() => act.look("diff")}>{tr.job.see}</button>}>
          {tr.job.changesText(s.changed_files, s.ahead_commits)}
        </Line>
        <Line
          tone={TONE[w.tests]}
          name={tr.job.tests}
          action={<>
            {w.check?.output && <button type="button" className="ghost" aria-expanded={output} onClick={() => setOutput(!output)}>{tr.job.output}</button>}
            {w.tests !== "none" && s.worktree_exists && <button type="button" className="ghost" disabled={running || s.running} onClick={test}>{tr.job.next.test}</button>}
          </>}
        >
          {tr.job.mark[w.tests]}
          {w.check && <> · {w.check.passed + w.check.failed > 0 ? tr.job.counts(w.check.passed, w.check.failed) : w.check.label} · {formatTimestamp(w.check.at)}{w.check.moved && ` · ${tr.job.moved}`}</>}
        </Line>
        {output && w.check && <li><pre className="ci-log-pre mono small grow">{w.check.output}</pre></li>}
        <Line
          tone={TONE[w.trial]}
          name={tr.job.trial}
          action={s.worktree_exists && s.changed_files + s.ahead_commits > 0 && <button type="button" className="ghost" disabled={s.running} onClick={act.tryOut}><IconPlay size={13} />{tr.job.tryOut}</button>}
        >
          {tr.job.trialMark[w.trial]}
          {w.trial_note && <> · {formatTimestamp(w.trial_note.at)}{w.trial_note.notes && <><br /><span className="job-note">{w.trial_note.notes}</span></>}</>}
        </Line>
        <Line
          tone={TONE[w.review]}
          name={tr.job.review}
          action={<button type="button" className="ghost" onClick={() => act.look("cross-review")}>{w.review_at ? tr.job.see : tr.job.next.review}</button>}
        >
          {w.review === "failed" ? tr.job.findings(w.findings) : tr.job.reviewMark[w.review]}
          {w.review_at && <> · {formatTimestamp(w.review_at)}</>}
        </Line>
        {!inPlace && <Line tone={pull ? TONE[pull.state] : "off"} name={tr.job.pull} action={pull?.url && <button type="button" className="ghost" onClick={() => void openUrl(pull.url)}><IconExternalLink size={13} />#{pull.number}</button>}>
          {pull ? <>{tr.job.pullState[pull.state]}{pull.draft && ` · ${tr.common.draft}`} · {pull.title}</> : tr.job.pullNone}
        </Line>}
        {pull?.state === "open" && (
          <>
            <Line tone={TONE[pull.ci]} name={tr.job.ci} action={pull.ci === "failed" && <button type="button" className="ghost" onClick={() => act.fix("ci")}>{tr.job.next.fix_ci}</button>}>{tr.job.ciState[pull.ci]}</Line>
            <Line tone={TONE[pull.review]} name={tr.job.people} action={<button type="button" className="ghost" onClick={() => act.fix("comments")}>{tr.job.comments}</button>}>{tr.job.peopleState[pull.review]}</Line>
          </>
        )}
        {hasTask(s) && <Line tone={w.kept.pulls.length || w.kept.summary ? "ok" : "off"} name={tr.taskResult.keep} action={<TaskKeep session={s} changed={act.reload} />}>{keptText(s)}</Line>}
      </ul>

      <div className="row wrap job-tools">
        {act.run && <button type="button" onClick={act.run}><IconSparkles size={14} />{tr.harnessRun.open}</button>}
        {w.talk ? <button type="button" onClick={act.terminal}><IconSparkles size={14} />{tr.job.next.talk}</button> : !s.running && <button type="button" disabled={state === "off" && !s.worktree_exists} onClick={act.terminal}><IconTerminal size={14} />{state !== "off" ? tr.aiSessions.goToTerminal : s.in_project ? tr.job.terminalHere : tr.aiSessions.reopenTerminalInWorktree}</button>}
        {s.worktree_exists && <OpenEditor id={s.id} />}
        {act.openTask && <button type="button" onClick={act.openTask}><IconTasks size={14} />{w.task_done ? tr.job.taskDone : tr.job.task}</button>}
        {w.issue?.url && <button type="button" onClick={() => void openUrl(w.issue!.url)}><IconExternalLink size={14} />{tr.job.issue(w.issue.number)}</button>}
        {act.handoff && <button type="button" onClick={act.handoff}><IconSparkles size={14} />Handoff</button>}
        <span className="grow" />
        <button type="button" className="stop" disabled={s.running} onClick={act.clean}><IconTrash size={14} />{tr.job.clean}</button>
      </div>

      {s.prompt && <details className="job-request"><summary className="small">{tr.job.request}</summary><div className="work-text small">{s.prompt}</div></details>}
      <p className="mono muted small wrap job-path">{s.worktree_path}</p>
    </div>
  );
}
