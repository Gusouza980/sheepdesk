import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import { api, Profile, Project, ProjectScript } from "./api";
import { IconCode, IconEdit, IconLayers, IconPlus, IconRefresh, IconTerminal, IconTrash, IconZap } from "./Icons";
import { sessionsOf } from "./terminals";
import { tr } from "./i18n";

export type ProfileScript = {
  project_id: number;
  label: string;
  command: string;
  shell: string;
  service: string | null;
};

export type WorkspaceProfile = Profile & { scripts?: ProfileScript[] };

/** O que ativar um perfil vai fazer: o que é desligado e o que sobe na ordem definida. */
export function plan(profile: WorkspaceProfile, projects: Project[]) {
  const active = (p: Project) => p.services.some((s) => s.state === "running") || sessionsOf(p.id).some((s) => !s.exited);
  const byId = new Map(projects.map((p) => [p.id, p]));
  return {
    stop: projects.filter((p) => !profile.projects.includes(p.id) && active(p)),
    start: profile.projects.map((id) => byId.get(id)).filter((p): p is Project => Boolean(p)),
  };
}

type Props = {
  projects: Project[];
  busy: boolean;
  activate: (profile: WorkspaceProfile) => void;
  onError: (message: string) => void;
};

export default function Profiles({ projects, busy, activate, onError }: Props) {
  const [profiles, setProfiles] = useState<WorkspaceProfile[]>([]);
  const [editing, setEditing] = useState<WorkspaceProfile | "new" | null>(null);
  const [confirming, setConfirming] = useState<WorkspaceProfile | null>(null);

  const reload = useCallback(() => {
    api.listProfiles().then(
      (list) => setProfiles(list as WorkspaceProfile[]),
      (e) => onError(String(e)),
    );
  }, [onError]);
  useEffect(reload, [reload, projects.length]);

  const nameOf = (id: number) => projects.find((p) => p.id === id)?.name;
  const next = confirming && plan(confirming, projects);

  return (
    <div className="section-block">
      <div className="section-head">
        <div className="section-title">
          <IconLayers size={17} />
          <h2>{tr.workspace.workProfiles}</h2>
          {profiles.length > 0 && <span className="section-count">{profiles.length}</span>}
        </div>
        <button className="dashed" onClick={() => setEditing("new")}>
          <IconPlus size={14} />
          {tr.workspace.newProfile}
        </button>
      </div>
      {!profiles.length && (
        <div className="toolbar-card muted small">
          {tr.workspace.groupProjectsYouUseTogetherTo}
        </div>
      )}
      {profiles.length > 0 && (
        <div className="cards">
          {profiles.map((profile) => {
            const linked = profile.projects.map(nameOf).filter((x): x is string => Boolean(x));
            const scriptCount = profile.scripts?.length ?? 0;
            return (
              <section key={profile.id} className="card profile">
                <div className="row">
                  <strong className="card-title grow ellipsis">{profile.name}</strong>
                  {profile.wait_health && <span className="pill ok-pill">{tr.workspace.orderedStack}</span>}
                  <span className="tag">{tr.workspace.projects(linked.length)}</span>
                  {scriptCount > 0 && <span className="tag">{tr.workspace.scripts(scriptCount)}</span>}
                </div>
                <div className="row chips">
                  {linked.length > 0 ? (
                    linked.map((n, idx) => (
                      <span key={`${n}-${idx}`} className="chip">
                        {profile.wait_health ? `${idx + 1}. ${n}` : n}
                      </span>
                    ))
                  ) : (
                    <span className="muted small">{tr.workspace.noLinkedProjects}</span>
                  )}
                </div>
                <div className="card-foot">
                  <button className="primary" disabled={busy || !profile.projects.length} onClick={() => setConfirming(profile)}>
                    <IconZap size={14} />
                    {busy ? tr.common.pleaseWait : tr.common.turnOn}
                  </button>
                  <span className="grow" />
                  <button onClick={() => setEditing(profile)}>
                    <IconEdit size={14} />
                    {tr.common.edit}
                  </button>
                </div>
              </section>
            );
          })}
        </div>
      )}

      {confirming && next && (
        <div className="overlay" onClick={(e) => e.target === e.currentTarget && setConfirming(null)}>
          <div
            className="modal"
            role="dialog"
            aria-modal="true"
            aria-label={tr.workspace.activateProfile}
            onKeyDown={(e) => e.key === "Escape" && setConfirming(null)}
          >
            <h2>{tr.workspace.activate(confirming.name)}</h2>
            <div>
              <b>{tr.workspace.starts}</b> {next.start.map((p) => p.name).join(", ") || tr.workspace.nothing}
            </div>
            <div>
              <b>{tr.workspace.stopsAndClosesTerminalsFor}</b> {next.stop.map((p) => p.name).join(", ") || tr.workspace.nothing}
            </div>
            {confirming.scripts && confirming.scripts.length > 0 && (
              <div className="small">
                <b>{tr.workspace.extraScripts}</b> {confirming.scripts.map((s) => s.label).join(", ")}
              </div>
            )}
            <div className="row end">
              <button onClick={() => setConfirming(null)}>{tr.common.cancel}</button>
              <button
                className="primary"
                autoFocus
                onClick={() => {
                  setConfirming(null);
                  activate(confirming);
                }}
              >
                <IconZap size={14} />
                {tr.workspace.activateProfile}
              </button>
            </div>
          </div>
        </div>
      )}

      {editing && (
        <EditProfile
          profile={editing === "new" ? null : editing}
          projects={projects}
          close={() => {
            setEditing(null);
            reload();
          }}
        />
      )}
    </div>
  );
}

function EditProfile({ profile, projects, close }: { profile: WorkspaceProfile | null; projects: Project[]; close: () => void }) {
  const [name, setName] = useState(profile?.name ?? "");
  const [orderedIds, setOrderedIds] = useState<number[]>(() => profile?.projects ?? []);
  const chosen = new Set(orderedIds);
  const [waitHealth, setWaitHealth] = useState(Boolean(profile?.wait_health));
  const [bootTimeoutSecs, setBootTimeoutSecs] = useState<number>(profile?.boot_timeout_secs ?? 45);
  const [scripts, setScripts] = useState<ProfileScript[]>(profile?.scripts ?? []);

  const selectedProjects = orderedIds
    .map((pid) => projects.find((p) => p.id === pid))
    .filter((p): p is Project => Boolean(p));
  const [scriptProjectId, setScriptProjectId] = useState<number>(
    () => selectedProjects[0]?.id ?? projects[0]?.id ?? 0,
  );
  const [suggestions, setSuggestions] = useState<ProjectScript[]>([]);
  const [loadingSuggestions, setLoadingSuggestions] = useState(false);

  const [customLabel, setCustomLabel] = useState("");
  const [customCommand, setCustomCommand] = useState("");
  const [customShell, setCustomShell] = useState<"default" | "container">("default");
  const [customService, setCustomService] = useState("");

  const [error, setError] = useState("");
  const [confirming, setConfirming] = useState(false);

  const activeScriptProjectId = chosen.has(scriptProjectId) ? scriptProjectId : selectedProjects[0]?.id ?? 0;
  const activeScriptProject = projects.find((p) => p.id === activeScriptProjectId) ?? null;

  const loadSuggestions = useCallback(async (pid: number) => {
    if (!pid) {
      setSuggestions([]);
      return;
    }
    setLoadingSuggestions(true);
    try {
      const found = await api.listProjectScripts(pid);
      setSuggestions(found);
    } catch {
      setSuggestions([]);
    } finally {
      setLoadingSuggestions(false);
    }
  }, []);

  useEffect(() => {
    if (activeScriptProjectId) {
      void loadSuggestions(activeScriptProjectId);
    } else {
      setSuggestions([]);
    }
  }, [activeScriptProjectId, loadSuggestions]);

  useEffect(() => {
    if (customShell === "container" && activeScriptProject) {
      const svcNames = activeScriptProject.services.map((s) => s.name);
      if (svcNames.length > 0 && !svcNames.includes(customService)) {
        setCustomService(svcNames[0]);
      }
    } else if (customShell === "default") {
      setCustomService("");
    }
  }, [customShell, activeScriptProject, customService]);

  const toggle = (id: number) =>
    setOrderedIds((current) =>
      current.includes(id) ? current.filter((x) => x !== id) : [...current, id],
    );

  const moveOrder = (index: number, delta: -1 | 1) =>
    setOrderedIds((current) => {
      const nextIndex = index + delta;
      if (nextIndex < 0 || nextIndex >= current.length) return current;
      const copy = [...current];
      [copy[index], copy[nextIndex]] = [copy[nextIndex], copy[index]];
      return copy;
    });

  const projectNameOf = (id: number) => projects.find((p) => p.id === id)?.name ?? `#${id}`;

  function addSuggestedScript(s: ProjectScript) {
    if (!activeScriptProjectId) return;
    const shell = s.service ? "container" : "default";
    const entry: ProfileScript = {
      project_id: activeScriptProjectId,
      label: s.name,
      command: s.command,
      shell,
      service: s.service,
    };
    setScripts((prev) => [...prev, entry]);
  }

  function addCustomScript() {
    if (!activeScriptProjectId) return;
    const label = customLabel.trim();
    const command = customCommand.trim();
    if (!label || !command) {
      setError(tr.workspace.fillInExtraScriptsLabelAnd);
      return;
    }
    if (customShell === "container" && !customService.trim()) {
      setError(tr.workspace.enterContainerServiceThatWillRun);
      return;
    }
    setError("");
    setScripts((prev) => [
      ...prev,
      {
        project_id: activeScriptProjectId,
        label,
        command,
        shell: customShell,
        service: customShell === "container" ? customService.trim() : null,
      },
    ]);
    setCustomLabel("");
    setCustomCommand("");
  }

  function removeScript(index: number) {
    setScripts((prev) => prev.filter((_, i) => i !== index));
  }

  async function run(work: () => Promise<unknown>) {
    try {
      await work();
      close();
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <div className="overlay" onClick={(e) => e.target === e.currentTarget && close()}>
      <form
        className="modal wide"
        role="dialog"
        aria-modal="true"
        aria-label={profile ? tr.workspace.editProfile : tr.workspace.newProfile}
        onKeyDown={(e) => e.key === "Escape" && close()}
        onSubmit={(e) => {
          e.preventDefault();
          if (!name.trim()) {
            setError(tr.workspace.enterNameForProfile);
            return;
          }
          const validScripts = scripts.filter((s) => chosen.has(s.project_id));
          void run(() =>
            invoke<void>("save_profile", {
              id: profile?.id ?? null,
              name: name.trim(),
              projects: orderedIds,
              scripts: validScripts,
              waitHealth,
              bootTimeoutSecs,
            }),
          );
        }}
      >
        <h2>{profile ? tr.workspace.editProfileStack : tr.workspace.newProfileStack}</h2>
        <label>
          {tr.common.name}
          <input value={name} onChange={(e) => setName(e.target.value)} autoFocus placeholder={tr.workspace.clientX} />
        </label>
        <fieldset>
          <legend>{tr.workspace.projectsBootOrder}</legend>
          {selectedProjects.length > 0 && (
            <div className="stack-order-list" style={{ marginBottom: 8 }}>
              {selectedProjects.map((p, idx) => (
                <div key={p.id} className="row stack-order-row">
                  <span className="chip mono small">{idx + 1}</span>
                  <strong className="grow small">{p.name}</strong>
                  <button type="button" className="ghost small" disabled={idx === 0} onClick={() => moveOrder(idx, -1)}>
                    ↑
                  </button>
                  <button
                    type="button"
                    className="ghost small"
                    disabled={idx === selectedProjects.length - 1}
                    onClick={() => moveOrder(idx, 1)}
                  >
                    ↓
                  </button>
                  <button type="button" className="ghost small" onClick={() => toggle(p.id)}>
                    {tr.common.remove}
                  </button>
                </div>
              ))}
            </div>
          )}
          <div className="row wrap" style={{ gap: 10 }}>
            {projects
              .filter((p) => !chosen.has(p.id))
              .map((p) => (
                <label key={p.id} className="check">
                  <input type="checkbox" checked={false} onChange={() => toggle(p.id)} />
                  {p.name}
                </label>
              ))}
          </div>
          <div className="row wrap" style={{ gap: 12, marginTop: 10 }}>
            <label className="check">
              <input type="checkbox" checked={waitHealth} onChange={(e) => setWaitHealth(e.target.checked)} />
              {tr.workspace.waitForContainersAndHealthChecks}
            </label>
            {waitHealth && (
              <label className="row small" style={{ gap: 6 }}>
                Timeout (s):
                <input
                  type="number"
                  min={5}
                  max={300}
                  style={{ width: 70 }}
                  value={bootTimeoutSecs}
                  onChange={(e) => setBootTimeoutSecs(Number(e.target.value) || 45)}
                />
              </label>
            )}
          </div>
        </fieldset>

        <fieldset className="profile-scripts-box">
          <legend>{tr.workspace.extraScriptsOnActivationWorkspaces}</legend>

          {scripts.length === 0 ? (
            <div className="muted small">
              {tr.workspace.noExtraScriptsAttachedSelectProject}
            </div>
          ) : (
            <div className="profile-scripts-list">
              {scripts.map((s, idx) => (
                <div key={`${s.project_id}-${s.label}-${idx}`} className="profile-script-row row">
                  <span className="tag">{projectNameOf(s.project_id)}</span>
                  <strong>{s.label}</strong>
                  <span className="mono muted small grow ellipsis" title={s.command}>
                    {s.command}
                  </span>
                  <span className="chip">
                    <IconTerminal size={11} />
                    {s.shell === "container" ? `container${s.service ? `: ${s.service}` : ""}` : tr.common.default}
                  </span>
                  {!chosen.has(s.project_id) && <span className="pill badge-warn">{tr.workspace.projectNotSelected}</span>}
                  <button
                    type="button"
                    className="ghost"
                    aria-label={tr.workspace.removeScript(s.label)}
                    title={tr.workspace.removeScript2}
                    onClick={() => removeScript(idx)}
                  >
                    <IconTrash size={13} />
                  </button>
                </div>
              ))}
            </div>
          )}

          {selectedProjects.length === 0 ? (
            <div className="muted small">{tr.workspace.selectAtLeastOneProjectAbove}</div>
          ) : (
            <div className="profile-script-builder">
              <div className="row wrap">
                <label className="grow">
                  {tr.workspace.scriptProject}
                  <select value={activeScriptProjectId} onChange={(e) => setScriptProjectId(Number(e.target.value))}>
                    {selectedProjects.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}
                      </option>
                    ))}
                  </select>
                </label>
                <button
                  type="button"
                  className="ghost"
                  disabled={loadingSuggestions || !activeScriptProjectId}
                  onClick={() => void loadSuggestions(activeScriptProjectId)}
                  title={tr.workspace.lookForScriptSuggestionsInProject}
                >
                  <IconRefresh size={13} />
                  {loadingSuggestions ? tr.common.searching : tr.workspace.findSuggestions}
                </button>
              </div>

              {suggestions.length > 0 && (
                <div className="profile-suggestions">
                  <div className="small muted row">
                    <IconCode size={13} />
                    <span>{tr.workspace.suggestionsFoundClickToAttach}</span>
                  </div>
                  <div className="row wrap">
                    {suggestions.map((s) => (
                      <button
                        key={`${s.source}:${s.name}`}
                        type="button"
                        className="pick"
                        title={`${s.command}${s.service ? tr.workspace.service(s.service) : ""}`}
                        onClick={() => addSuggestedScript(s)}
                      >
                        <IconPlus size={12} />
                        <span>{s.name}</span>
                        <span className="muted">({s.source})</span>
                      </button>
                    ))}
                  </div>
                </div>
              )}

              <div className="profile-script-form row wrap">
                <label className="grow">
                  {tr.workspace.label}
                  <input
                    value={customLabel}
                    onChange={(e) => setCustomLabel(e.target.value)}
                    placeholder={tr.workspace.eGViteDevWorker}
                  />
                </label>
                <label className="grow">
                  {tr.common.command}
                  <input
                    className="mono"
                    value={customCommand}
                    onChange={(e) => setCustomCommand(e.target.value)}
                    placeholder="npm run dev"
                  />
                </label>
                <label>
                  Shell
                  <select
                    value={customShell}
                    onChange={(e) => setCustomShell(e.target.value as "default" | "container")}
                  >
                    <option value="default">default (host)</option>
                    <option value="container">container</option>
                  </select>
                </label>
                {customShell === "container" && (
                  <label>
                    {tr.common.service}
                    {activeScriptProject && activeScriptProject.services.length > 0 ? (
                      <select value={customService} onChange={(e) => setCustomService(e.target.value)}>
                        {activeScriptProject.services.map((svc) => (
                          <option key={svc.name} value={svc.name}>
                            {svc.name}
                          </option>
                        ))}
                      </select>
                    ) : (
                      <input
                        value={customService}
                        onChange={(e) => setCustomService(e.target.value)}
                        placeholder="app"
                      />
                    )}
                  </label>
                )}
                <button type="button" onClick={addCustomScript}>
                  <IconPlus size={13} />
                  {tr.workspace.addScript}
                </button>
              </div>
            </div>
          )}
        </fieldset>

        {error && <div className="error small">{error}</div>}
        <div className="row">
          {profile &&
            (confirming ? (
              <button type="button" className="stop" onClick={() => run(() => api.deleteProfile(profile.id))}>
                {tr.common.confirmDeletion}
              </button>
            ) : (
              <button type="button" onClick={() => setConfirming(true)}>
                <IconTrash size={14} />
                {tr.common.delete}
              </button>
            ))}
          <span className="grow" />
          <button type="button" onClick={close}>
            {tr.common.cancel}
          </button>
          <button className="primary">{tr.common.save}</button>
        </div>
      </form>
    </div>
  );
}
