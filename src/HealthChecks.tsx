// Health checks HTTP por projeto: cadastro, sugestões por porta e verificação ao vivo.
import { invoke } from "@tauri-apps/api/core";
import { type FormEvent, useEffect, useMemo, useState } from "react";
import { IconAlert, IconCheck, IconClock, IconEdit, IconPlus, IconRefresh, IconTrash, IconX } from "./Icons";
import { language, tr } from "./i18n";

export type HealthCheck = {
  id: number;
  project_id: number;
  label: string;
  url: string;
  expected_status: number;
};

export type HealthResult = {
  id: number;
  ok: boolean;
  status: number | null;
  latency_ms: number;
  error: string | null;
};

type SuggestedPort = { port: number; label?: string };

type Props = {
  projectId: number;
  suggestedPorts: SuggestedPort[];
  results?: Record<number, HealthResult>;
  onRefresh?: (list: HealthResult[]) => void;
};

type FormState = {
  id: number | null;
  label: string;
  url: string;
  expectedStatus: string;
};

type Suggestion = {
  key: string;
  chip: string;
  url: string;
  label: string;
};

function buildSuggestions(ports: SuggestedPort[]): Suggestion[] {
  const seen = new Set<number>();
  const out: Suggestion[] = [];
  for (const item of ports) {
    if (!Number.isFinite(item.port) || item.port <= 0 || seen.has(item.port)) continue;
    seen.add(item.port);
    const baseLabel = item.label?.trim() || tr.common.port(item.port);
    out.push(
      {
        key: `${item.port}-health`,
        chip: `+ :${item.port}/health`,
        url: `http://localhost:${item.port}/health`,
        label: `${baseLabel} (/health)`,
      },
      {
        key: `${item.port}-root`,
        chip: `+ :${item.port}/`,
        url: `http://localhost:${item.port}/`,
        label: baseLabel,
      },
    );
  }
  return out.slice(0, 8);
}

export default function HealthChecks({ projectId, suggestedPorts, results, onRefresh }: Props) {
  const [checks, setChecks] = useState<HealthCheck[]>([]);
  const [localResults, setLocalResults] = useState<Record<number, HealthResult>>({});
  const [loading, setLoading] = useState(true);
  const [checking, setChecking] = useState(false);
  const [saving, setSaving] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState<FormState | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState<HealthCheck | null>(null);

  const suggestions = useMemo(() => buildSuggestions(suggestedPorts), [suggestedPorts, language()]);

  useEffect(() => {
    if (results) setLocalResults(results);
  }, [results]);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError(null);
    invoke<HealthCheck[]>("health_list", { projectId })
      .then((list) => {
        if (!cancelled) setChecks(list);
      })
      .catch((err) => {
        if (!cancelled) setError(err instanceof Error ? err.message : String(err));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [projectId]);

  useEffect(() => {
    if (!form && !confirmDelete) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (confirmDelete && !deleting) setConfirmDelete(null);
      else if (form && !saving) {
        setForm(null);
        setFormError(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [form, confirmDelete, saving, deleting]);

  const effectiveResults = results ? { ...results, ...localResults } : localResults;

  async function runChecks() {
    setChecking(true);
    setError(null);
    try {
      const list = await invoke<HealthResult[]>("health_check_all", { projectId });
      const mapped: Record<number, HealthResult> = {};
      for (const item of list) mapped[item.id] = item;
      setLocalResults((prev) => ({ ...prev, ...mapped }));
      onRefresh?.(list);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setChecking(false);
    }
  }

  function openNew(preset?: Suggestion) {
    setFormError(null);
    setForm({
      id: null,
      label: preset ? preset.label : "",
      url: preset ? preset.url : "http://localhost:",
      expectedStatus: "200",
    });
  }

  function openEdit(item: HealthCheck) {
    setFormError(null);
    setForm({
      id: item.id,
      label: item.label,
      url: item.url,
      expectedStatus: String(item.expected_status),
    });
  }

  async function handleSave(e: FormEvent) {
    e.preventDefault();
    if (!form || saving) return;

    const label = form.label.trim();
    const url = form.url.trim();
    const expectedStatus = Number.parseInt(form.expectedStatus.trim(), 10);

    if (!label) {
      setFormError(tr.infra.enterNameToIdentifyEndpoint);
      return;
    }
    if (!/^https?:\/\/\S+$/i.test(url)) {
      setFormError(tr.infra.enterValidHttpHttpsUrlE);
      return;
    }
    if (!Number.isFinite(expectedStatus) || expectedStatus < 100 || expectedStatus > 599) {
      setFormError(tr.infra.expectedHttpStatusMustBeBetween);
      return;
    }

    setSaving(true);
    setFormError(null);
    try {
      const updated = await invoke<HealthCheck[]>("health_save", {
        id: form.id,
        projectId,
        label,
        url,
        expectedStatus,
      });
      setChecks(updated);
      setForm(null);
    } catch (err) {
      setFormError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  }

  async function handleDelete() {
    if (!confirmDelete || deleting) return;
    const target = confirmDelete;
    setDeleting(true);
    setError(null);
    try {
      await invoke<void>("health_delete", { id: target.id });
      setChecks((prev) => prev.filter((item) => item.id !== target.id));
      setLocalResults((prev) => {
        const next = { ...prev };
        delete next[target.id];
        return next;
      });
      setConfirmDelete(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setDeleting(false);
    }
  }

  const okCount = checks.filter((c) => effectiveResults[c.id]?.ok === true).length;
  const failCount = checks.filter((c) => effectiveResults[c.id]?.ok === false).length;

  return (
    <div className="health-checks">
      <div className="toolbar-card">
        <div className="row grow">
          <h2>{tr.infra.healthChecks}</h2>
          <span className="tag mono">{checks.length}</span>
          {okCount > 0 && <span className="pill ok-pill mono">{okCount} ok</span>}
          {failCount > 0 && <span className="pill err-pill mono">{tr.infra.failures(failCount)}</span>}
        </div>
        <button type="button" disabled={checking || checks.length === 0} onClick={runChecks}>
          {checking ? <span className="spinner" aria-hidden="true" /> : <IconRefresh size={14} />}
          {checking ? tr.common.testing : tr.infra.testNow}
        </button>
        <button type="button" className="primary" onClick={() => openNew()}>
          <IconPlus size={14} />
          {tr.infra.addEndpoint}
        </button>
      </div>

      {suggestions.length > 0 && (
        <div className="chips row health-suggestions" aria-label={tr.infra.quickEndpointSuggestions}>
          <span className="muted small">{tr.common.suggestions}</span>
          {suggestions.map((s) => (
            <button
              key={s.key}
              type="button"
              className="chip port-chip"
              title={tr.infra.add(s.url)}
              onClick={() => openNew(s)}
            >
              {s.chip}
            </button>
          ))}
        </div>
      )}

      {error && (
        <div className="banner danger" role="alert">
          <IconAlert size={16} />
          <span className="grow">{error}</span>
          <button type="button" className="ghost small" aria-label={tr.common.dismissError} onClick={() => setError(null)}>
            <IconX size={14} />
          </button>
        </div>
      )}

      {loading ? (
        <div className="empty">
          <span className="spinner" aria-hidden="true" />
          <p className="muted">{tr.infra.loadingHealthChecks}</p>
        </div>
      ) : checks.length === 0 ? (
        <div className="empty">
          <p className="muted">{tr.infra.noHttpEndpointsAddedToThis}</p>
          <div className="row">
            <button type="button" className="primary" onClick={() => openNew()}>
              <IconPlus size={14} />
              {tr.infra.addTheFirstEndpoint}
            </button>
          </div>
        </div>
      ) : (
        <div className="list health-list">
          {checks.map((item) => {
            const res = effectiveResults[item.id];
            return (
              <div key={item.id} className="service health-row">
                <div className="grow">
                  <div className="row">
                    <strong>{item.label}</strong>
                    <span className="tag mono">HTTP {item.expected_status}</span>
                  </div>
                  <div className="mono muted small">{item.url}</div>
                  {res && !res.ok && res.status !== null && res.error && (
                    <div className="small muted">{res.error}</div>
                  )}
                </div>

                {!res ? (
                  <span className="pill">
                    <IconClock size={12} />
                    {tr.infra.notTested}
                  </span>
                ) : res.ok ? (
                  <span className="pill ok-pill mono">
                    <IconCheck size={12} />
                    {res.status ?? item.expected_status} · {res.latency_ms}ms
                  </span>
                ) : (
                  <span className="pill err-pill mono" title={res.error ?? undefined}>
                    <IconAlert size={12} />
                    {res.status !== null ? `${res.status} · ${res.latency_ms}ms` : res.error || tr.common.error}
                  </span>
                )}

                <div className="row">
                  <button
                    type="button"
                    className="ghost small"
                    aria-label={tr.infra.edit(item.label)}
                    title={tr.common.edit}
                    onClick={() => openEdit(item)}
                  >
                    <IconEdit size={14} />
                  </button>
                  <button
                    type="button"
                    className="ghost small"
                    aria-label={tr.infra.delete(item.label)}
                    title={tr.common.delete}
                    onClick={() => setConfirmDelete(item)}
                  >
                    <IconTrash size={14} />
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}

      {form && (
        <div
          className="overlay"
          onClick={(e) => {
            if (e.target === e.currentTarget && !saving) {
              setForm(null);
              setFormError(null);
            }
          }}
        >
          <form
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-label={form.id === null ? tr.infra.addHealthCheck : tr.infra.editHealthCheck}
            onSubmit={handleSave}
          >
            <div className="row">
              <h2 className="grow">{form.id === null ? tr.infra.newHealthCheck : tr.infra.editHealthCheck2}</h2>
              <button
                type="button"
                className="ghost small"
                aria-label={tr.common.closeDialog}
                disabled={saving}
                onClick={() => {
                  setForm(null);
                  setFormError(null);
                }}
              >
                <IconX size={15} />
              </button>
            </div>

            {formError && (
              <div className="banner danger small" role="alert">
                <IconAlert size={15} />
                <span>{formError}</span>
              </div>
            )}

            <label>
              <span>{tr.common.name}</span>
              <input
                type="text"
                placeholder={tr.infra.eGApiHealth}
                value={form.label}
                autoFocus
                onChange={(e) => setForm({ ...form, label: e.target.value })}
              />
            </label>

            <label>
              <span>URL</span>
              <input
                type="url"
                className="mono"
                placeholder="http://localhost:8080/health"
                value={form.url}
                onChange={(e) => setForm({ ...form, url: e.target.value })}
              />
            </label>

            {suggestions.length > 0 && (
              <div className="chips row">
                <span className="muted small">{tr.infra.fillIn}</span>
                {suggestions.map((s) => (
                  <button
                    key={s.key}
                    type="button"
                    className="chip port-chip"
                    onClick={() =>
                      setForm((prev) =>
                        prev
                          ? {
                              ...prev,
                              url: s.url,
                              label: prev.label.trim() ? prev.label : s.label,
                            }
                          : prev,
                      )
                    }
                  >
                    {s.chip}
                  </button>
                ))}
              </div>
            )}

            <label>
              <span>{tr.infra.expectedHttpStatus}</span>
              <input
                type="number"
                min={100}
                max={599}
                value={form.expectedStatus}
                onChange={(e) => setForm({ ...form, expectedStatus: e.target.value })}
              />
            </label>

            <div className="row card-foot">
              <div className="grow" />
              <button
                type="button"
                className="ghost"
                disabled={saving}
                onClick={() => {
                  setForm(null);
                  setFormError(null);
                }}
              >
                {tr.common.cancel}
              </button>
              <button type="submit" className="primary" disabled={saving}>
                {saving ? <span className="spinner" aria-hidden="true" /> : <IconCheck size={14} />}
                {saving ? tr.common.saving : tr.common.save}
              </button>
            </div>
          </form>
        </div>
      )}

      {confirmDelete && (
        <div
          className="overlay"
          onClick={(e) => {
            if (e.target === e.currentTarget && !deleting) setConfirmDelete(null);
          }}
        >
          <div
            className="modal"
            role="alertdialog"
            aria-modal="true"
            aria-label={tr.infra.deleteHealthCheck}
          >
            <div className="row">
              <h2 className="grow">{tr.infra.deleteEndpoint}</h2>
              <button
                type="button"
                className="ghost small"
                aria-label={tr.infra.closeConfirmation}
                disabled={deleting}
                onClick={() => setConfirmDelete(null)}
              >
                <IconX size={15} />
              </button>
            </div>
            <p className="muted">
              {tr.infra.removeFromThisProject(confirmDelete.label, confirmDelete.url)}
            </p>
            <div className="row card-foot">
              <div className="grow" />
              <button type="button" className="ghost" disabled={deleting} onClick={() => setConfirmDelete(null)}>
                {tr.common.cancel}
              </button>
              <button type="button" className="stop" disabled={deleting} onClick={handleDelete}>
                {deleting ? <span className="spinner" aria-hidden="true" /> : <IconTrash size={14} />}
                {deleting ? tr.common.deleting : tr.common.delete}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
