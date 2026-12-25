// "O que vigiar": nada é lido sem estar ligado aqui, e cada fonte diz como foi a última leitura.
import { useCallback, useEffect, useState } from "react";
import { IconAlert, IconPlus, IconX } from "./Icons";
import { errorsApi, onErrorsChange, sourceLabel, type ProjectWatch, type ServerWatch, type SourceState, type Watches } from "./errors";
import { ConnectBar } from "./OnlineConnection";
import { EnvBadge } from "./OnlinePanel";
import { ago, KIND_LABEL, splitError, type Server, type SourceKind } from "./servers";
import { tr } from "./i18n";

type Props = { servers: Server[]; serversChanged: () => void; addProject: () => void; openServers: (id: number) => void };

const bad = (s: SourceState) => s.state !== "ok" && s.state !== "empty";

/** Uma leitura que falhou diz isso, e desde quando: nunca vira "sem erros". */
function State({ s, max }: { s: SourceState | null; max: number }) {
  if (!s) return <span className="muted small">{tr.errors.waiting}</span>;
  const failed = bad(s);
  const text = { ok: tr.errors.readAgo(ago(s.read_at)), docker: tr.errors.stateDocker, empty: tr.errors.stateEmpty, gone: tr.errors.stateGone }[s.state] ?? tr.errors.stateFailed;
  const { message } = splitError(s.detail);
  return (
    <span className="err-state small">
      <span className={failed ? "warn-text" : "muted"}>
        {text}
        {failed && ` · ${s.ok_at ? tr.errors.lastOk(ago(s.ok_at)) : tr.errors.neverRead}`}
      </span>
      {failed && message && <span className="muted">{message}</span>}
      {s.gap && <span className="muted">{tr.errors.gap}</span>}
      {s.full > 0 && <span className="warn-text">{tr.errors.full(s.full, max)}</span>}
    </span>
  );
}

export default function ErrorWatches({ servers, serversChanged, addProject, openServers }: Props) {
  const [data, setData] = useState<Watches | null>(null);
  const [error, setError] = useState("");
  const load = useCallback(() => errorsApi.watches().then(setData, (e) => setError(String(e))), []);
  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 15_000);
    const off = onErrorsChange(() => void load());
    return () => {
      window.clearInterval(timer);
      off();
    };
  }, [load]);

  /** Devolve se deu certo. O que a tela mostra vem sempre do que ficou gravado. */
  async function save(work: Promise<void>) {
    setError("");
    let ok = true;
    await work.catch((e) => {
      ok = false;
      setError(String(e));
    });
    await load();
    return ok;
  }

  const problem = error && <div role="alert" className="banner danger"><IconAlert size={16} /><span className="grow">{error}</span></div>;
  if (!data) return problem || <div className="row muted small"><span className="spinner" /><span>{tr.app.loadingScreen}</span></div>;
  return (
    <div className="stack">
      {problem}
      <p className="muted err-intro">{tr.errors.watchIntro}</p>
      <label className="err-check">
        <input type="checkbox" checked={data.notices} onChange={(e) => void save(errorsApi.notices(e.target.checked))} />
        <span>{tr.errors.notices}<span className="muted small">{tr.errors.noticesHint}</span></span>
      </label>

      <section className="stack">
        <h3>{tr.errors.projects}</h3>
        {data.projects.length === 0 && (
          <div className="row muted">
            <span>{tr.errors.noProjects}</span>
            <button type="button" onClick={addProject}><IconPlus size={14} />{tr.app.addProject}</button>
          </div>
        )}
        {data.projects.map((p) => <ProjectRow key={p.id} p={p} max={data.max_groups} save={save} />)}
      </section>

      <section className="stack">
        <h3>{tr.errors.servers}</h3>
        {data.servers_off ? (
          <div className="banner info"><IconAlert size={16} /><span className="grow">{tr.errors.serversOff}</span></div>
        ) : data.servers.length === 0 ? (
          <p className="muted">{tr.errors.noServers}</p>
        ) : (
          <>
            <p className="muted small err-intro">{tr.errors.serverHow} {tr.errors.serverPace}</p>
            {data.servers.map((s) => (
              <ServerRow
                key={s.id}
                s={s}
                max={data.max_groups}
                server={servers.find((x) => x.id === s.id)}
                changed={() => {
                  serversChanged();
                  void load();
                }}
                save={save}
                open={() => openServers(s.id)}
              />
            ))}
          </>
        )}
      </section>
    </div>
  );
}

function ProjectRow({ p, max, save }: { p: ProjectWatch; max: number; save: (w: Promise<void>) => Promise<boolean> }) {
  const [path, setPath] = useState("");
  const { docker, paths } = p.config;
  const set = (d: boolean, list: string[]) => save(errorsApi.watchProject(p.id, d, list));
  const known = [...new Set([...p.suggestions, ...paths])].sort();
  const containers = p.sources.filter((s) => s.source.startsWith("docker:"));
  const engine = p.sources.find((s) => s.source === "docker");
  const trouble = p.enabled && p.sources.some(bad);
  const status = !p.enabled ? tr.errors.off : trouble ? tr.errors.partly : tr.errors.on;
  return (
    <details className="err-watch" open={p.enabled || undefined}>
      <summary>
        <b className="grow ellipsis">{p.name}</b>
        <span className={"small " + (trouble ? "warn-text" : p.enabled ? "ok" : "muted")}>{status}</span>
      </summary>
      {p.missing && <p className="warn-text small">{tr.errors.missing}</p>}
      {(p.has_compose || docker) && (
        <div className="err-line">
          <label className="err-check"><input type="checkbox" checked={docker} onChange={(e) => void set(e.target.checked, paths)} /><span>{tr.errors.containers}</span></label>
          {docker && (engine && engine.state !== "ok" ? <State s={engine} max={max} /> : containers.length === 0 && <State s={null} max={max} />)}
        </div>
      )}
      {docker && engine?.state === "ok" && containers.map((s) => (
        <div key={s.source} className="err-line err-sub"><span className="ellipsis">{sourceLabel(s.source)}</span><State s={s} max={max} /></div>
      ))}
      {known.map((x) => {
        const on = paths.includes(x);
        return (
          <div key={x} className="err-line">
            <label className="err-check">
              <input type="checkbox" checked={on} onChange={(e) => void set(docker, e.target.checked ? [...paths, x] : paths.filter((y) => y !== x))} />
              <span>{tr.errors.folder}: <span className="mono">{x}</span></span>
            </label>
            {on && <State s={p.sources.find((s) => s.source === `file:${x}`) ?? null} max={max} />}
            {on && !p.suggestions.includes(x) && (
              <button type="button" className="ghost icon-btn" aria-label={tr.errors.removePath(x)} title={tr.errors.removePath(x)} onClick={() => void set(docker, paths.filter((y) => y !== x))}><IconX size={13} /></button>
            )}
          </div>
        );
      })}
      {!p.missing && !p.has_compose && known.length === 0 && <p className="muted small">{tr.errors.nothingToWatch}</p>}
      {!p.missing && (
        <form
          className="row err-add"
          onSubmit={(e) => {
            e.preventDefault();
            if (path.trim()) void set(docker, [...paths, path.trim()]).then((ok) => ok && setPath(""));
          }}
        >
          <input className="mono grow" aria-label={tr.errors.otherPath} placeholder={tr.errors.otherPath} value={path} onChange={(e) => setPath(e.target.value)} />
          <button type="submit" disabled={!path.trim()}>{tr.errors.add}</button>
        </form>
      )}
    </details>
  );
}

function ServerRow({ s, max, server, changed, save, open }: { s: ServerWatch; max: number; server?: Server; changed: () => void; save: (w: Promise<void>) => Promise<boolean>; open: () => void }) {
  const connected = s.link.state === "conectado";
  const on = s.sources.filter((x) => x.on).map((x) => x.key);
  const trouble = s.sources.some((x) => x.on && x.state && bad(x.state));
  const status = !s.enabled ? tr.errors.off : !connected ? tr.errors.stoppedOff : trouble ? tr.errors.partly : tr.errors.on;
  return (
    <details className="err-watch" open={s.enabled || undefined}>
      <summary>
        <b className="ellipsis">{s.name}</b>
        <EnvBadge environment={s.environment} />
        <span className="grow" />
        <span className={"small " + (!s.enabled ? "muted" : connected && !trouble ? "ok" : "warn-text")}>{status}</span>
      </summary>
      {s.enabled && !connected && server && <ConnectBar server={server} changed={changed} />}
      {s.sources.length === 0 && (
        <div className="row muted small"><span>{tr.errors.noSources}</span><button type="button" onClick={open}>{tr.errors.openServers}</button></div>
      )}
      {s.sources.map((x) => (
        <div key={x.key} className="err-line">
          <label className="err-check">
            <input type="checkbox" checked={x.on} onChange={(e) => void save(errorsApi.watchServer(s.id, e.target.checked ? [...on, x.key] : on.filter((k) => k !== x.key)))} />
            <span><span className="mono">{x.value}</span> <span className="muted small">{KIND_LABEL[x.kind as SourceKind] ?? x.kind}</span></span>
          </label>
          {x.on && (connected ? <State s={x.state} max={max} /> : x.state?.ok_at ? <span className="muted small">{tr.errors.lastOk(ago(x.state.ok_at))}</span> : <span className="muted small">{tr.errors.neverRead}</span>)}
        </div>
      ))}
    </details>
  );
}
