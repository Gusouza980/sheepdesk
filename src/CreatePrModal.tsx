import { openUrl } from "@tauri-apps/plugin-opener";
import { useState } from "react";
import { ai } from "./ai";
import { GitBranch } from "./api";
import { IconAlert, IconPullRequest, IconSparkles, IconX } from "./Icons";
import { notify } from "./notifications";
import PreReview from "./PreReview";
import { tr } from "./i18n";

type Props = {
  projectId: number;
  headBranch: string;
  branches: GitBranch[];
  provider?: string;
  close: () => void;
  created: (prNumber: number) => void;
};

export default function CreatePrModal({ projectId, headBranch, branches, provider = "github", close, created }: Props) {
  const isGitLab = provider === "gitlab";
  const candidates = branches.filter((b) => !b.remote && b.name !== headBranch);
  const defaultBase =
    candidates.find((b) => b.name === "main" || b.name === "master" || b.name === "develop" || b.name === "homolog")?.name ??
    candidates[0]?.name ??
    "main";
  const [base, setBase] = useState(defaultBase);
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [draft, setDraft] = useState(false);
  const [generating, setGenerating] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [blocked, setBlocked] = useState(false);

  async function generate() {
    setGenerating(true);
    setError("");
    try {
      const res = await ai.draftPr(projectId, base);
      if (res.title) setTitle(res.title);
      if (res.body) setBody(res.body);
    } catch (e) {
      setError(String(e));
    }
    setGenerating(false);
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setSaving(true);
    setError("");
    try {
      const pr = await ai.createPr(projectId, title, body, base, draft);
      notify(isGitLab ? tr.pulls.mrCreated(pr.number) : tr.pulls.prCreated(pr.number), pr.title, "success");
      if (pr.url) openUrl(pr.url);
      created(pr.number);
    } catch (e) {
      setError(String(e));
      setSaving(false);
    }
  }

  return (
    <div className="overlay">
      <form
        className="modal wide"
        role="dialog"
        aria-modal="true"
        aria-label={isGitLab ? tr.pulls.createMergeRequest : tr.pulls.openPullRequest}
        onSubmit={submit}
        onKeyDown={(e) => e.key === "Escape" && !saving && close()}
      >
        <div className="row">
          <IconPullRequest size={18} className="ok" />
          <h2 className="grow">{isGitLab ? tr.pulls.createMergeRequest : tr.pulls.openPullRequest}</h2>
          <button type="button" className="ghost" aria-label={tr.common.closeDialog} onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        <div className="row">
          <span className="chip mono">{headBranch}</span>
          <span className="muted">→</span>
          <select aria-label={isGitLab ? tr.pulls.mrBaseBranch : tr.pulls.prBaseBranch} value={base} onChange={(e) => setBase(e.target.value)}>
            {candidates.map((b) => (
              <option key={b.name} value={b.name}>
                {b.name}
              </option>
            ))}
            {!candidates.some((b) => b.name === "main") && <option value="main">main</option>}
          </select>
          <span className="grow" />
          <button type="button" disabled={generating || saving || !base} onClick={generate}>
            <IconSparkles size={14} />
            {generating ? tr.common.generatingWithAi : tr.pulls.generateTitleAndDescription}
          </button>
        </div>

        <label>
          {tr.common.title}
          <input value={title} onChange={(e) => setTitle(e.target.value)} required autoFocus placeholder={tr.pulls.shortSummaryOfChange} />
        </label>

        <label>
          {tr.common.descriptionMarkdown}
          <textarea rows={9} value={body} onChange={(e) => setBody(e.target.value)} placeholder={tr.pulls.whatChangedAndHowToTest} />
        </label>

        <label className="check small">
          <input type="checkbox" checked={draft} onChange={(e) => setDraft(e.target.checked)} />
          {isGitLab ? tr.pulls.createAsDraftDraftMr : tr.pulls.createAsDraftDraftPr}
        </label>

        <PreReview projectId={projectId} branch={headBranch} base={base} onBlock={setBlocked} />

        {error && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <pre className="grow">{error}</pre>
          </div>
        )}

        <div className="row end">
          <button type="button" disabled={saving} onClick={close}>
            {tr.common.cancel}
          </button>
          {blocked && !draft && <span className="small warn grow">{tr.team.onlyDraft}</span>}
          <button className="primary" disabled={saving || (blocked && !draft) || !title.trim() || headBranch === base}>
            <IconPullRequest size={14} />
            {saving ? tr.common.publishing : isGitLab ? tr.pulls.createMr : tr.pulls.createPullRequest}
          </button>
        </div>
      </form>
    </div>
  );
}
