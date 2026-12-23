// Como o time revisa: quem dá o veredito, o pré-review e as regras que a IA de todos usa.
import { openUrl } from "@tauri-apps/plugin-opener";
import { FormEvent, useState } from "react";
import { SEVERITIES, SEVERITY_NAMES } from "./ai";
import { IconCopy, IconEdit, IconExternalLink, IconPlus, IconTrash } from "./Icons";
import { notify } from "./notifications";
import type { OrgProps } from "./OrgPeople";
import { BlockLevel, canSetStandards, LARGE, Policy, policyOf, PreMode, Reviewers, Rule, rulesText } from "./team";
import { tr } from "./i18n";

export type RuleDraft = { id: string | null; project: string | null; body: string; source: string | null; active: boolean };

export default function TeamRules(props: OrgProps) {
  const { view, status, busy, act } = props;
  const [scope, setScope] = useState<string>("");
  const [editing, setEditing] = useState<RuleDraft | null>(null);
  const review = view.review;
  if (!review) return <div className="banner warning small"><span className="grow">{tr.team.needsUpdate}</span></div>;

  const project = scope || null;
  const allowed = canSetStandards(status, view, project);
  const nameOf = (id: string | null) => (id ? view.projects.find((p) => p.id === id)?.name ?? "?" : tr.team.wholeOrg);
  const rules = review.rules.filter((r) => !project || r.project_id === null || r.project_id === project);

  async function copy() {
    try {
      await navigator.clipboard.writeText(rulesText(rules));
      notify(tr.team.rulesCopied, tr.team.rulesCopiedText, "success");
    } catch (e) {
      notify(tr.team.rulesCopy, String(e), "danger");
    }
  }

  return (
    <div className="stack">
      <div className="row team-scope">
        <label>
          {tr.team.appliesTo}
          <select value={scope} onChange={(e) => setScope(e.target.value)}>
            <option value="">{tr.team.wholeOrg}</option>
            {view.projects.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
        <span className="muted small grow">{project ? tr.team.scopeProject : tr.team.scopeOrg} {!allowed && tr.team.cannotEdit}</span>
      </div>

      <Settings key={scope + JSON.stringify(policyOf(view, project))} project={project} policy={policyOf(view, project)} allowed={allowed} busy={busy} act={act} />

      <section className="card">
        <div className="row between">
          <strong className="card-title">{tr.team.rules}</strong>
          <div className="row">
            <button type="button" disabled={!rules.some((r) => r.active)} title={tr.team.rulesCopyTitle} onClick={() => void copy()}>
              <IconCopy size={14} />
              {tr.team.rulesCopy}
            </button>
            {allowed && (
              <button type="button" className="primary" onClick={() => setEditing({ id: null, project, body: "", source: null, active: true })}>
                <IconPlus size={14} />
                {tr.team.newRule}
              </button>
            )}
          </div>
        </div>
        <p className="muted small org-p">{tr.team.rulesHelp}</p>
        {rules.length === 0 && <p className="muted small org-p">{tr.team.rulesEmpty}</p>}
        {rules.length > 0 && (
          <ul className="team-rules">
            {rules.map((r) => {
              const mine = canSetStandards(status, view, r.project_id);
              return (
                <li key={r.id} className={r.active ? "" : "is-off"}>
                  <input
                    type="checkbox"
                    checked={r.active}
                    disabled={!mine || busy}
                    aria-label={tr.team.ruleActive}
                    title={tr.team.ruleActive}
                    onChange={(e) => void act({ kind: "save_rule", rule: r.id, project: r.project_id, body: r.body, source_url: r.source_url, active: e.target.checked })}
                  />
                  <div className="grow">
                    <p className="team-text">{r.body}</p>
                    <span className="muted small">
                      {nameOf(r.project_id)}
                      {r.source_url && (
                        <>
                          {" · "}
                          <button type="button" className="link" onClick={() => void openUrl(r.source_url!)}>{tr.team.ruleSource} <IconExternalLink size={11} /></button>
                        </>
                      )}
                    </span>
                  </div>
                  {mine && (
                    <div className="row">
                      <button type="button" className="ghost" aria-label={tr.team.editRule} title={tr.team.editRule} onClick={() => setEditing(edit(r))}><IconEdit size={14} /></button>
                      <button type="button" className="ghost" aria-label={tr.team.deleteRule} title={tr.team.deleteRule} disabled={busy} onClick={() => window.confirm(tr.team.deleteRuleConfirm) && void act({ kind: "delete_rule", rule: r.id })}><IconTrash size={14} /></button>
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </section>
      {editing && <RuleDialog {...props} draft={editing} close={() => setEditing(null)} />}
    </div>
  );
}

const edit = (r: Rule): RuleDraft => ({ id: r.id, project: r.project_id, body: r.body, source: r.source_url, active: r.active });

function Settings({ project, policy, allowed, busy, act }: { project: string | null; policy: Policy & { own: boolean }; allowed: boolean } & Pick<OrgProps, "busy" | "act">) {
  const [form, setForm] = useState<Policy>({ reviewers: policy.reviewers, pre_review: policy.pre_review, block_severity: policy.block_severity, max_lines: policy.max_lines });
  const changed = (Object.keys(form) as (keyof Policy)[]).some((k) => form[k] !== policy[k]);
  const off = !allowed || busy;

  function submit(e: FormEvent) {
    e.preventDefault();
    void act({ kind: "save_review_settings", project, ...form });
  }
  const whoText: Record<Reviewers, string> = { anyone: tr.team.whoAnyoneText, leads: tr.team.whoLeadsText, codeowners: tr.team.whoOwnersText };
  const preText: Record<PreMode, string> = { off: tr.team.preOffText, recommended: tr.team.preRecommendedText, required: tr.team.preRequiredText };

  return (
    <form className="card remote-form" onSubmit={submit}>
      <div className="row between">
        <strong className="card-title">{tr.team.howTeamReviews}</strong>
        {project && <span className="tag">{policy.own ? tr.team.ownSettings : tr.team.inherited}</span>}
      </div>
      <div className="team-form">
        <label>
          {tr.team.whoReviews}
          <select value={form.reviewers} disabled={off} onChange={(e) => setForm({ ...form, reviewers: e.target.value as Reviewers })}>
            <option value="anyone">{tr.team.whoAnyone}</option>
            <option value="leads">{tr.team.whoLeads}</option>
            <option value="codeowners">{tr.team.whoOwners}</option>
          </select>
          <span className="muted small">{whoText[form.reviewers]}</span>
        </label>
        <label>
          {tr.team.preReview}
          <select value={form.pre_review} disabled={off} onChange={(e) => setForm({ ...form, pre_review: e.target.value as PreMode })}>
            <option value="off">{tr.team.preOff}</option>
            <option value="recommended">{tr.team.preRecommended}</option>
            <option value="required">{tr.team.preRequired}</option>
          </select>
          <span className="muted small">{preText[form.pre_review]}</span>
        </label>
        <label>
          {tr.team.blockFrom}
          <select value={form.block_severity} disabled={off || form.pre_review === "off"} onChange={(e) => setForm({ ...form, block_severity: e.target.value as BlockLevel })}>
            <option value="none">{tr.team.blockNone}</option>
            {SEVERITIES.map((s, i) => <option key={s} value={s}>{i ? tr.team.blockAt(SEVERITY_NAMES[s]) : tr.team.blockOnly(SEVERITY_NAMES[s])}</option>)}
          </select>
          <span className="muted small">{tr.team.blockText}</span>
        </label>
        <label>
          {tr.team.largeFrom}
          <input type="number" min={10} max={100000} disabled={off} placeholder={String(LARGE)} value={form.max_lines ?? ""} onChange={(e) => setForm({ ...form, max_lines: e.target.value ? Number(e.target.value) : null })} />
          <span className="muted small">{tr.team.largeText}</span>
        </label>
      </div>
      {allowed && (
        <div className="row end">
          {project && policy.own && (
            <button type="button" className="ghost" disabled={busy} onClick={() => void act({ kind: "save_review_settings", project, reviewers: null, pre_review: null, block_severity: null, max_lines: null })}>
              {tr.team.backToDefault}
            </button>
          )}
          <button type="submit" className="primary" disabled={busy || !changed}>{project && !policy.own ? tr.team.saveForProject : tr.common.save}</button>
        </div>
      )}
    </form>
  );
}

/** Criar ou editar uma regra; também a que nasce de um comentário de review. */
export function RuleDialog({ status, view, busy, attempt, draft, close }: OrgProps & { draft: RuleDraft; close: (saved?: boolean) => void }) {
  const [form, setForm] = useState(draft);
  const [failed, setFailed] = useState("");
  const size = [...form.body.trim()].length;
  const scopes = view.projects.filter((p) => canSetStandards(status, view, p.id));

  async function submit(e: FormEvent) {
    e.preventDefault();
    const error = await attempt({ kind: "save_rule", rule: form.id, project: form.project, body: form.body, source_url: form.source, active: form.active });
    setFailed(error);
    if (!error) close(true);
  }
  return (
    <div className="overlay">
      <form className="modal wide" role="dialog" aria-modal="true" aria-label={form.id ? tr.team.editRule : tr.team.newRule} onSubmit={submit} onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); close(); } }}>
        <h2>{form.id ? tr.team.editRule : tr.team.newRule}</h2>
        <p className="muted small org-p">{draft.source && !form.id ? tr.team.ruleFromComment : tr.team.ruleText}</p>
        <label>
          {tr.team.rule}
          <textarea autoFocus required rows={5} value={form.body} placeholder={tr.team.rulePlaceholder} onChange={(e) => setForm({ ...form, body: e.target.value })} />
          <span className={"small " + (size > 600 ? "error" : "muted")}>{size}/600</span>
        </label>
        <label>
          {tr.team.appliesTo}
          <select value={form.project ?? ""} onChange={(e) => setForm({ ...form, project: e.target.value || null })}>
            {canSetStandards(status, view, null) && <option value="">{tr.team.wholeOrg}</option>}
            {scopes.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
        {failed && <div className="banner danger small" role="alert">{failed}</div>}
        <div className="row end">
          <button type="button" className="ghost" disabled={busy} onClick={() => close()}>{tr.common.cancel}</button>
          <button type="submit" className="primary" disabled={busy || !size || size > 600}>{busy ? tr.common.saving : tr.team.saveRule}</button>
        </div>
      </form>
    </div>
  );
}
