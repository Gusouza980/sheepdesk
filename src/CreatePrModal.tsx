import { openUrl } from "@tauri-apps/plugin-opener";
import { useState } from "react";
import { ai } from "./ai";
import { GitBranch } from "./api";
import { IconAlert, IconPullRequest, IconSparkles, IconX } from "./Icons";
import { notify } from "./notifications";

type Props = {
  projectId: number;
  headBranch: string;
  branches: GitBranch[];
  close: () => void;
  created: (prNumber: number) => void;
};

export default function CreatePrModal({ projectId, headBranch, branches, close, created }: Props) {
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
      notify(`PR #${pr.number} criado`, pr.title, "success");
      if (pr.url) openUrl(pr.url);
      created(pr.number);
    } catch (e) {
      setError(String(e));
      setSaving(false);
    }
  }

  return (
    <div className="overlay">
      <form className="modal wide" onSubmit={submit} onKeyDown={(e) => e.key === "Escape" && !saving && close()}>
        <div className="row">
          <IconPullRequest size={18} className="ok" />
          <h2 className="grow">Abrir Pull Request</h2>
          <button type="button" className="ghost" onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        <div className="row">
          <span className="chip mono">{headBranch}</span>
          <span className="muted">→</span>
          <select aria-label="Branch base do PR" value={base} onChange={(e) => setBase(e.target.value)}>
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
            {generating ? "Gerando com IA..." : "Gerar título e descrição"}
          </button>
        </div>

        <label>
          Título
          <input value={title} onChange={(e) => setTitle(e.target.value)} required autoFocus placeholder="Resumo curto da alteração" />
        </label>

        <label>
          Descrição (Markdown)
          <textarea rows={9} value={body} onChange={(e) => setBody(e.target.value)} placeholder="O que foi alterado e como testar..." />
        </label>

        <label className="check small">
          <input type="checkbox" checked={draft} onChange={(e) => setDraft(e.target.checked)} />
          Criar como rascunho (Draft PR)
        </label>

        {error && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <pre className="grow">{error}</pre>
          </div>
        )}

        <div className="row end">
          <button type="button" disabled={saving} onClick={close}>
            Cancelar
          </button>
          <button className="primary" disabled={saving || !title.trim() || headBranch === base}>
            <IconPullRequest size={14} />
            {saving ? "Publicando..." : "Criar Pull Request"}
          </button>
        </div>
      </form>
    </div>
  );
}
