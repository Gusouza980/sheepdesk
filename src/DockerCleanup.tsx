import { useCallback, useEffect, useState } from "react";
import { api, DiskRow } from "./api";
import { IconAlert, IconArchive, IconRefresh, IconTrash, IconX } from "./Icons";

const ACTIONS: { target: string; label: string; hint: string; danger?: boolean }[] = [
  { target: "containers", label: "Containers parados", hint: "Remove apenas containers que não estão rodando." },
  { target: "build_cache", label: "Cache de build", hint: "Libera cache antigo do Docker Buildx." },
  { target: "images", label: "Imagens não usadas", hint: "Remove imagens sem container usando." },
  { target: "volumes", label: "Volumes órfãos", hint: "Cuidado: apaga dados de volumes não vinculados a containers.", danger: true },
  { target: "all", label: "Limpeza geral (prune -af)", hint: "Remove containers parados, redes, cache e imagens não usadas.", danger: true },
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
      setOutput(res || "Limpeza concluída.");
      changed();
      await load();
    } catch (e) {
      setError(String(e));
    }
    setBusy("");
  }

  return (
    <div className="overlay">
      <div className="modal wide" role="dialog" aria-label="Limpeza e disco do Docker" onKeyDown={(e) => e.key === "Escape" && !busy && close()}>
        <div className="row">
          <IconArchive size={18} className="ok" />
          <h2 className="grow">Disco e Limpeza Docker</h2>
          <button disabled={loading || !!busy} onClick={load}>
            <IconRefresh size={14} />
            Atualizar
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

        {loading && !rows && <div className="muted">Consultando `docker system df`...</div>}

        {rows && (
          <table>
            <thead>
              <tr>
                <th scope="col">Tipo</th>
                <th scope="col">Total</th>
                <th scope="col">Ativos</th>
                <th scope="col">Tamanho</th>
                <th scope="col">Recuperável</th>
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
          <strong className="small muted">Ações de limpeza</strong>
          {ACTIONS.map((a) => (
            <div key={a.target} className="command-row">
              <div className="grow">
                <strong>{a.label}</strong>
                <div className="muted small">{a.hint}</div>
              </div>
              {confirming === a.target ? (
                <>
                  <button className="stop" disabled={!!busy} onClick={() => runPrune(a.target)}>
                    Confirmar
                  </button>
                  <button disabled={!!busy} onClick={() => setConfirming(null)}>
                    Cancelar
                  </button>
                </>
              ) : (
                <button
                  className={a.danger ? "stop" : ""}
                  disabled={!!busy}
                  onClick={() => (a.danger ? setConfirming(a.target) : runPrune(a.target))}
                >
                  <IconTrash size={14} />
                  {busy === a.target ? "Limpando..." : "Limpar"}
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
            Fechar
          </button>
        </div>
      </div>
    </div>
  );
}
