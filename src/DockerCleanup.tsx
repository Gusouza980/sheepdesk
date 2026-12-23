import { useCallback, useEffect, useState } from "react";
import { api, DiskRow } from "./api";
import { IconAlert, IconArchive, IconRefresh, IconTrash, IconX } from "./Icons";
import { tr } from "./i18n";

const ACTIONS: { target: string; label: string; hint: string; danger?: boolean }[] = [
  { target: "containers", get label() { return tr.infra.stoppedContainers; }, get hint() { return tr.infra.removesOnlyContainersThatAreNot; } },
  { target: "build_cache", get label() { return tr.infra.buildCache; }, get hint() { return tr.infra.freesUpOldDockerBuildxCache; } },
  { target: "images", get label() { return tr.infra.unusedImages; }, get hint() { return tr.infra.removesImagesNotUsedByAny; } },
  { target: "volumes", get label() { return tr.infra.orphanVolumes; }, get hint() { return tr.infra.carefulDeletesDataFromVolumesNot; }, danger: true },
  { target: "all", get label() { return tr.infra.fullCleanupPruneAf; }, get hint() { return tr.infra.removesStoppedContainersNetworksCacheAnd; }, danger: true },
];

export default function DockerCleanup({ close, changed }: { close: () => void; changed: () => void }) {
  const [rows, setRows] = useState<DiskRow[] | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState("");
  const [confirming, setConfirming] = useState<string | null>(null);
  const [output, setOutput] = useState("");
  const [error, setError] = useState("");

  const load = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      setRows(await api.dockerDiskUsage());
    } catch (e) {
      setError(String(e));
    }
    setLoading(false);
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  async function runPrune(target: string) {
    setConfirming(null);
    setBusy(target);
    setError("");
    setOutput("");
    try {
      const res = await api.dockerPrune(target);
      setOutput(res || tr.infra.cleanupFinished);
      changed();
      await load();
    } catch (e) {
      setError(String(e));
    }
    setBusy("");
  }

  return (
    <div className="overlay">
      <div className="modal wide" role="dialog" aria-label={tr.infra.dockerCleanupAndDiskUsage} onKeyDown={(e) => e.key === "Escape" && !busy && close()}>
        <div className="row">
          <IconArchive size={18} className="ok" />
          <h2 className="grow">{tr.infra.dockerDiskCleanup}</h2>
          <button disabled={loading || !!busy} onClick={load}>
            <IconRefresh size={14} />
            {tr.common.refresh}
          </button>
          <button className="ghost" disabled={!!busy} onClick={close}>
            <IconX size={15} />
          </button>
        </div>

        {error && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <pre className="grow">{error}</pre>
          </div>
        )}

        {loading && !rows && <div className="muted">{tr.infra.runningDockerSystemDf}</div>}

        {rows && (
          <table>
            <thead>
              <tr>
                <th scope="col">{tr.common.type}</th>
                <th scope="col">Total</th>
                <th scope="col">{tr.infra.active}</th>
                <th scope="col">{tr.infra.size2}</th>
                <th scope="col">{tr.infra.reclaimable}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.kind}>
                  <td>
                    <strong>{r.kind}</strong>
                  </td>
                  <td className="mono">{r.total}</td>
                  <td className="mono muted">{r.active}</td>
                  <td className="mono">{r.size}</td>
                  <td className="mono ok">{r.reclaimable}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}

        <div className="stack">
          <strong className="small muted">{tr.infra.cleanupActions}</strong>
          {ACTIONS.map((a) => (
            <div key={a.target} className="command-row">
              <div className="grow">
                <strong>{a.label}</strong>
                <div className="muted small">{a.hint}</div>
              </div>
              {confirming === a.target ? (
                <>
                  <button className="stop" disabled={!!busy} onClick={() => runPrune(a.target)}>
                    {tr.common.confirm}
                  </button>
                  <button disabled={!!busy} onClick={() => setConfirming(null)}>
                    {tr.common.cancel}
                  </button>
                </>
              ) : (
                <button
                  className={a.danger ? "stop" : ""}
                  disabled={!!busy}
                  onClick={() => (a.danger ? setConfirming(a.target) : runPrune(a.target))}
                >
                  <IconTrash size={14} />
                  {busy === a.target ? tr.common.cleaningUp : tr.common.clear}
                </button>
              )}
            </div>
          ))}
        </div>

        {output && (
          <div className="log">
            <pre>{output}</pre>
          </div>
        )}

        <div className="row end">
          <button disabled={!!busy} onClick={close}>
            {tr.common.close}
          </button>
        </div>
      </div>
    </div>
  );
}
