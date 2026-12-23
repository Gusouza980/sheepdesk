// Painel colapsável de Redes & Volumes Docker do projeto, com inspeção de endpoints e remoção de volumes órfãos.
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import { IconAlert, IconArchive, IconChevronRight, IconLayers, IconRefresh, IconTrash } from "./Icons";
import { tr } from "./i18n";

export type NetworkEndpoint = {
  name: string;
  ipv4: string;
};

export type ProjectNetwork = {
  name: string;
  driver: string;
  subnet: string | null;
  containers: NetworkEndpoint[];
};

export type ProjectVolume = {
  name: string;
  driver: string;
  mountpoint: string | null;
  size: string | null;
  in_use: boolean;
  containers?: string[];
};

export type ProjectResources = {
  networks: ProjectNetwork[];
  volumes: ProjectVolume[];
};

type Props = {
  projectId: number;
  signal?: unknown;
};

const EMPTY_RESOURCES: ProjectResources = { networks: [], volumes: [] };

export default function DockerResources({ projectId, signal }: Props) {
  const [resources, setResources] = useState<ProjectResources>(EMPTY_RESOURCES);
  const [expanded, setExpanded] = useState(true);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [confirmVolume, setConfirmVolume] = useState<string | null>(null);
  const [removingVolume, setRemovingVolume] = useState<string | null>(null);

  const reqSeq = useRef(0);

  const loadResources = useCallback(async () => {
    const seq = ++reqSeq.current;
    setLoading(true);
    setError("");
    try {
      const data = await invoke<ProjectResources>("docker_project_resources", { id: projectId });
      if (seq !== reqSeq.current) return;
      setResources(data);
    } catch (e) {
      if (seq !== reqSeq.current) return;
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      if (seq === reqSeq.current) setLoading(false);
    }
  }, [projectId]);

  useEffect(() => {
    setConfirmVolume(null);
    void loadResources();
  }, [loadResources, signal]);

  async function handleRemoveVolume(volumeName: string) {
    if (removingVolume) return;
    setRemovingVolume(volumeName);
    setError("");
    try {
      await invoke<void>("docker_remove_volume", { id: projectId, volumeName });
      setConfirmVolume(null);
      await loadResources();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setRemovingVolume(null);
    }
  }

  const networks = resources.networks;
  const volumes = resources.volumes;
  const orphanCount = volumes.filter((v) => !v.in_use).length;

  return (
    <section className="resources-section" aria-label={tr.infra.dockerNetworksAndVolumes}>
      <div className="section-head resources-head">
        <button
          type="button"
          className="ghost resources-toggle"
          aria-expanded={expanded}
          onClick={() => setExpanded((prev) => !prev)}
        >
          <IconChevronRight size={15} className={`resources-chevron ${expanded ? "open" : ""}`} />
          <IconLayers size={16} className="ok" />
          <h2>{tr.infra.networksVolumes}</h2>
        </button>

        <span className="section-count">
          {networks.length} {networks.length === 1 ? tr.infra.network : tr.infra.networks}
        </span>
        <span className="section-count">
          {volumes.length} {volumes.length === 1 ? "volume" : "volumes"}
        </span>
        {orphanCount > 0 && (
          <span className="pill stale">
            {orphanCount} {orphanCount === 1 ? tr.infra.orphan : tr.infra.orphans}
          </span>
        )}

        <div className="grow" />

        <button
          type="button"
          disabled={loading || !!removingVolume}
          onClick={() => void loadResources()}
          title={tr.infra.refreshNetworksAndVolumes}
        >
          {loading ? <span className="spinner" aria-hidden="true" /> : <IconRefresh size={14} />}
          {tr.common.refresh}
        </button>
      </div>

      {expanded && (
        <div className="stack">
          {error && (
            <div className="banner danger" role="alert">
              <IconAlert size={16} />
              <div className="grow small wrap">{error}</div>
            </div>
          )}

          {loading && networks.length === 0 && volumes.length === 0 ? (
            <div className="panel">
              <div className="row small muted">
                <span className="spinner" aria-hidden="true" />
                <span>{tr.infra.fetchingProjectsNetworksAndVolumes}</span>
              </div>
            </div>
          ) : (
            <div className="resources-grid">
              {/* Redes do projeto */}
              <div className="panel">
                <div className="panel-head">
                  <div className="row">
                    <IconLayers size={15} className="ok" />
                    <strong>{tr.infra.projectNetworks}</strong>
                  </div>
                  <span className="section-count">{networks.length}</span>
                </div>

                {networks.length === 0 ? (
                  <div className="muted small">{tr.infra.noDockerNetworksFoundForThis}</div>
                ) : (
                  <div className="stack">
                    {networks.map((net) => (
                      <div key={net.name} className="resource-item">
                        <div className="row">
                          <strong className="mono small grow wrap">{net.name}</strong>
                          <span className="tag mono">{net.driver || "bridge"}</span>
                          {net.subnet && <span className="tag mono">{net.subnet}</span>}
                        </div>

                        {net.containers.length === 0 ? (
                          <div className="muted small">{tr.infra.noContainersConnected}</div>
                        ) : (
                          <div className="row chips">
                            {net.containers.map((ep) => (
                              <span key={`${net.name}-${ep.name}-${ep.ipv4}`} className="chip mono">
                                {ep.name}
                                {ep.ipv4 ? <span className="ok"> · {ep.ipv4}</span> : null}
                              </span>
                            ))}
                          </div>
                        )}
                      </div>
                    ))}
                  </div>
                )}
              </div>

              {/* Volumes do projeto */}
              <div className="panel">
                <div className="panel-head">
                  <div className="row">
                    <IconArchive size={15} className="ok" />
                    <strong>{tr.infra.projectVolumes}</strong>
                  </div>
                  <span className="section-count">{volumes.length}</span>
                </div>

                {volumes.length === 0 ? (
                  <div className="muted small">{tr.infra.noDockerVolumesFoundForThis}</div>
                ) : (
                  <div className="stack">
                    {volumes.map((vol) => {
                      const isConfirming = confirmVolume === vol.name;
                      const isRemoving = removingVolume === vol.name;
                      return (
                        <div key={vol.name} className="resource-item">
                          <div className="row">
                            <strong className="mono small grow wrap">{vol.name}</strong>
                            <span className="tag mono">{vol.driver || "local"}</span>
                            {vol.size && <span className="tag mono">{vol.size}</span>}
                            {vol.in_use ? (
                              <span className="pill ok-pill">{tr.common.inUse}</span>
                            ) : (
                              <span className="pill">{tr.infra.orphan2}</span>
                            )}
                          </div>

                          {vol.mountpoint && (
                            <div className="muted small mono ellipsis" title={vol.mountpoint}>
                              {vol.mountpoint}
                            </div>
                          )}

                          {!vol.in_use && (
                            <div className="row end">
                              {isConfirming ? (
                                <>
                                  <span className="small muted grow">{tr.infra.permanentlyDeleteVolume}</span>
                                  <button
                                    type="button"
                                    className="stop"
                                    disabled={!!removingVolume}
                                    onClick={() => void handleRemoveVolume(vol.name)}
                                  >
                                    {isRemoving && <span className="spinner" aria-hidden="true" />}
                                    {isRemoving ? tr.infra.removing : tr.common.confirm}
                                  </button>
                                  <button
                                    type="button"
                                    disabled={!!removingVolume}
                                    onClick={() => setConfirmVolume(null)}
                                  >
                                    {tr.common.cancel}
                                  </button>
                                </>
                              ) : (
                                <button
                                  type="button"
                                  className="stop"
                                  disabled={!!removingVolume}
                                  onClick={() => setConfirmVolume(vol.name)}
                                >
                                  <IconTrash size={13} />
                                  {tr.common.remove}
                                </button>
                              )}
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            </div>
          )}
        </div>
      )}
    </section>
  );
}
