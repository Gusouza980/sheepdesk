// No kit do projeto: a receita que prepara o ambiente de quem chega.
import { useCallback, useEffect, useState } from "react";
import { IconAlert, IconEye, IconHammer } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { when, type OrgStatus, type View } from "./org";
import { StepAbout } from "./SetupDialog";
import { setupApi, setupView, type StepView, useSetupVersion } from "./setup";
import { workApi, type TeamRecipe as Recipe } from "./work";
import { tr } from "./i18n";

type Props = { view: View; project: string; edits: boolean; /** A pasta ligada, deste computador. */ folder: number | null; setStatus: (s: OrgStatus) => void; setUp: (local: number) => void };

export default function TeamRecipe({ view, project, edits, folder, setStatus, setUp }: Props) {
  useSetupVersion();
  const [team, setTeam] = useState<Recipe | null>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState<"see" | "publish" | null>(null);
  const rows = JSON.stringify(view.work?.recipes ?? null);
  const local = folder === null ? undefined : setupView(folder);

  const reload = useCallback(() => {
    workApi.recipe(project).then(setTeam, (e) => { setTeam(undefined); setError(String(e)); });
    if (folder !== null) setupApi.read(folder).catch((e) => setError(String(e)));
  }, [project, folder]);
  // `rows`: alguém publicou outra.
  useEffect(reload, [reload, rows]);

  async function run(work: () => Promise<OrgStatus>) {
    setBusy(true);
    setError("");
    try {
      setStatus(await work());
      setOpen(null);
      reload();
    } catch (e) {
      setError(String(e));
      reload();
    } finally {
      setBusy(false);
    }
  }

  const mine = local?.steps ?? [];
  const same = !!local?.team?.same;
  const tested = local?.run?.status === "done" && !local.run.states.includes("skipped");
  if (!view.work) return null;
  const old = !view.work.recipes;

  return (
    <section className="card">
      <strong className="card-title">{tr.setup.title}</strong>
      <p className="muted small org-p">{tr.setup.kitText}</p>
      {error && !open && <div className={`banner small ${old ? "warning" : "danger"}`} role="alert"><IconAlert size={14} /><span className="grow">{error}</span></div>}
      {!old && team === null && <p className="muted small org-p">{tr.setup.kitEmpty}</p>}
      {team && (
        <div className="row between">
          <span className={"small " + (team.problem ? "lib-warn" : "")}>{team.problem || tr.setup.kitNow(team.steps.length, team.author, when(team.at))}</span>
          {!team.problem && <button type="button" className="ghost" onClick={() => setOpen("see")}><IconEye size={14} />{tr.setup.kitSee}</button>}
        </div>
      )}
      {!old && edits && (
        <>
          <p className="muted small org-p">
            {folder === null ? tr.setup.kitNeedsFolder : !local ? tr.common.loading : mine.length === 0 ? tr.setup.kitNoneHere : same ? tr.setup.kitSame : team ? tr.setup.kitDiffers : tr.setup.kitNotYet}
          </p>
          <div className="row end">
            {team && <button type="button" className="ghost" disabled={busy} onClick={() => window.confirm(tr.setup.kitRemoveConfirm) && void run(() => workApi.removeRecipe(project, team.number))}>{tr.setup.kitRemove}</button>}
            {folder !== null && <button type="button" disabled={busy} onClick={() => setUp(folder)}><IconHammer size={14} />{mine.length ? tr.setup.kitTest : tr.setup.kitBuild}</button>}
            {folder !== null && mine.length > 0 && !same && <button type="button" className="primary" disabled={busy || !!local?.live} onClick={() => { setError(""); setOpen("publish"); }}>{tr.setup.kitPublish}</button>}
          </div>
        </>
      )}
      {open === "see" && team && <Dialog title={tr.setup.kitTeamTitle} busy={false} close={() => setOpen(null)}><Steps steps={team.steps} /><div className="row end"><button type="button" autoFocus onClick={() => setOpen(null)}>{tr.common.close}</button></div></Dialog>}
      {open === "publish" && local && (
        <Dialog title={tr.setup.kitPublishTitle} busy={busy} close={() => setOpen(null)}>
          <p className="muted small org-p">{tr.setup.kitPublishText}</p>
          {error && <div className="banner danger small" role="alert"><IconAlert size={14} /><span className="grow">{error}</span></div>}
          {team && !local.team?.mine && <div className="banner warning small"><IconAlert size={14} /><span className="grow">{tr.setup.kitReplaces(team.author, when(team.at))}</span></div>}
          {!tested && <div className="banner warning small"><IconAlert size={14} /><span className="grow">{tr.setup.kitUntested}</span></div>}
          <Steps steps={mine} />
          <div className="row end">
            <button type="button" disabled={busy} onClick={() => setOpen(null)}>{tr.common.cancel}</button>
            <button type="button" className="primary" disabled={busy || team === undefined} onClick={() => void run(() => workApi.publishRecipe(project, local.hash, team?.number ?? 0))}>{busy ? tr.setup.kitPublishing : tr.setup.kitPublish}</button>
          </div>
        </Dialog>
      )}
    </section>
  );
}

function Steps({ steps }: { steps: StepView[] }) {
  return (
    <ol className="setup-steps setup-read">
      {steps.map((s, i) => (
        <li key={i} className="setup-step">
          <span className="setup-mark" aria-hidden="true">{i + 1}</span>
          <div className="setup-body">
            <div className="row setup-line">
              <strong>{s.name}</strong>
              {s.destroys && <span className="tag setup-wipes" title={tr.setup.wipesHint}>{tr.setup.wipes}</span>}
              {s.os !== "any" && <span className="tag">{tr.setup.onlyOn[s.os]}</span>}
            </div>
            <StepAbout step={s} />
          </div>
        </li>
      ))}
    </ol>
  );
}
