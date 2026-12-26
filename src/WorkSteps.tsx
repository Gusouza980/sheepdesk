// A linha de etapas de um trabalho e a etiqueta curta que o quadro e os cartões usam.
import { stageOf, type Stage, type Step } from "./job";
import type { AiSessionView } from "./AiSessionsTab";
import { IconCheck, IconSparkles } from "./Icons";
import { talkState } from "./talk";
import { tr } from "./i18n";

const STEPS: Step[] = ["working", "check", "you", "pull", "done"];
const BAD = ["trial_failed", "tests_failed", "review_findings", "ci_failed", "changes_asked", "pull_closed", "folder_gone", "talk_tests", "talk_commit", "talk_failed", "talk_budget", "talk_time"];

/** Etapas em que só resta esperar. */
const QUIET = ["ai_working", "talk_checking", "no_changes", "ci_running", "in_review", "draft"];

export const tone = (s: Stage) => (BAD.includes(s.why) ? "bad" : s.step === "done" ? "ok" : QUIET.includes(s.why) ? "" : "now");

/** `noPull`: feito direto na branch de destino, onde não há PR. */
export default function WorkSteps({ stage, noPull = false }: { stage: Stage; noPull?: boolean }) {
  const steps = STEPS.filter((s) => s !== "pull" || !noPull);
  const at = steps.indexOf(stage.step);
  return (
    <ol className="job-steps" aria-label={tr.job.steps}>
      {steps.map((step, i) => (
        <li key={step} className={i < at || stage.step === "done" ? "past" : i === at ? "at " + tone(stage) : ""} aria-current={i === at ? "step" : undefined}>
          <span className="job-dot">{(i < at || stage.step === "done") && <IconCheck size={10} />}</span>
          <span className="job-step-name">{tr.job.step[step]}</span>
        </li>
      ))}
    </ol>
  );
}

/** A tarefa no quadro: em que etapa está o trabalho dela. Leva até ele. */
export function WorkChip({ work, open }: { work: AiSessionView; open: () => void }) {
  const stage = stageOf(work);
  const talk = stage.step === "pull" || stage.step === "done" ? null : work.work.talk;
  return (
    <button type="button" className={"job-chip " + tone(stage)} title={talk ? tr.job.next.talk : tr.job.open} onClick={open}>
      <IconSparkles size={12} />
      <span><strong>{talk ? talkState(talk) : tr.job.step[stage.step]}:</strong> {talk?.status === "done" && !talk.why ? tr.job.why.talk_done : tr.job.why[stage.why]}</span>
    </button>
  );
}
