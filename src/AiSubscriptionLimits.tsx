import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import { IconClock, IconRefresh } from "./Icons";
import { locale, tr } from "./i18n";

type LimitWindow = { label: string; used_percent: number; resets_at: number | null };

export type ProviderLimits = {
  id: string;
  name: string;
  plan: string | null;
  windows: LimitWindow[];
  read_at: number | null;
  error: string | null;
};

export function formatMoment(epochSecs: number): string {
  const date = new Date(epochSecs * 1000);
  const time = date.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
  if (date.toDateString() === new Date().toDateString()) return tr.aiUsage.todayAt(time);
  return tr.aiUsage.at(date.toLocaleDateString(locale(), { day: "2-digit", month: "2-digit" }), time);
}

function WindowBar({ win }: { win: LimitWindow }) {
  // Uma leitura antiga pode ser de uma janela que já reiniciou.
  const expired = win.resets_at != null && win.resets_at * 1000 <= Date.now();
  const pct = expired ? 0 : Math.min(100, Math.max(0, win.used_percent));
  const state = pct >= 100 ? "is-danger" : pct >= 80 ? "is-warn" : "";
  return (
    <div className="usage-budget-item">
      <div className="row small">
        <span className="grow">{win.label}</span>
        <span className="mono">{tr.aiUsage.used(Math.round(pct))}</span>
      </div>
      <div
        className="usage-progress-track"
        role="progressbar"
        aria-label={win.label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(pct)}
      >
        <div className={`usage-progress-fill ${state}`.trim()} style={{ width: `${pct}%` }} />
      </div>
      <span className="small muted">
        {expired
          ? tr.aiUsage.resetSinceLastReading
          : win.resets_at != null
            ? tr.aiUsage.resets(formatMoment(win.resets_at))
            : tr.aiUsage.windowNotStartedYet}
      </span>
    </div>
  );
}

export default function AiSubscriptionLimits() {
  const [providers, setProviders] = useState<ProviderLimits[] | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async (force: boolean) => {
    setLoading(true);
    setError(null);
    try {
      setProviders(await invoke<ProviderLimits[]>("ai_subscription_limits", { force }));
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load(false);
  }, [load]);

  return (
    <section className="card usage-budget-card" aria-label={tr.aiUsage.subscriptionLimits}>
      <div className="row">
        <IconClock size={15} className="ok" />
        <h2 className="grow">{tr.aiUsage.subscriptionLimits}</h2>
        <button type="button" className="ghost" disabled={loading} onClick={() => void load(true)}>
          <IconRefresh size={14} />
          {loading ? tr.common.checking : tr.common.refresh}
        </button>
      </div>
      {error && <p className="small error">{error}</p>}
      {providers && (
        <div className="usage-limits-grid">
          {providers.map((p) => (
            <div key={p.id} className="usage-limits-provider">
              <div className="row">
                <strong>{p.name}</strong>
                {p.plan && <span className="chip small">{p.plan}</span>}
              </div>
              {p.error ? (
                <p className="small muted">{p.error}</p>
              ) : (
                <>
                  {p.windows.map((w) => (
                    <WindowBar key={w.label} win={w} />
                  ))}
                  {p.read_at != null && (
                    <span className="small muted">{tr.aiUsage.read(formatMoment(p.read_at))}</span>
                  )}
                </>
              )}
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
