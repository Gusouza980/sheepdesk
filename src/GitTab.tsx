import { useCallback, useEffect, useRef, useState } from "react";
import { api, FileChange, GitBranch, GitStatus, Project } from "./api";

type Diff = { path: string; text: string };

export default function GitTab({ project, openTerminal }: { project: Project; openTerminal: () => void }) {
  const id = project.id;
  const [status, setStatus] = useState<GitStatus | null | undefined>(undefined);
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [output, setOutput] = useState("");
  const [message, setMessage] = useState("");
  const [diff, setDiff] = useState<Diff | null>(null);
  const [name, setName] = useState("");
  const [base, setBase] = useState("");
  const working = useRef(false);
  // Marcações são aplicadas na tela na hora e enviadas ao Git em fila.
  const [staging, setStaging] = useState(0);
  const queue = useRef(Promise.resolve());
  const pending = useRef(0);
  const version = useRef(0);

  const reload = useCallback(async () => {
    const started = version.current;
    try {
      const next = await api.gitStatus(id);
      // Uma leitura anterior a uma marcação desfaria o que já está na tela.
      if (started === version.current) setStatus(next);
    } catch (e) {
      setStatus(null);
      setError(String(e));
    }
  }, [id]);

  useEffect(() => {
    reload();
    // Acompanha o que muda no editor ou no terminal.
    const timer = setInterval(() => {
      if (!document.hidden && !working.current && !pending.current) reload();
    }, 5000);
    return () => clearInterval(timer);
  }, [reload]);

  function setStage(list: FileChange[], staged: boolean) {
    const paths = list.flatMap((f) => (f.orig ? [f.path, f.orig] : [f.path]));
    const chosen = new Set(list.map((f) => f.path));
    version.current++;
    setStatus((s) => s && { ...s, files: s.files.map((f) => (chosen.has(f.path) ? { ...f, staged, unstaged: !staged } : f)) });
    setError("");
    pending.current++;
    setStaging(pending.current);
    queue.current = queue.current.then(async () => {
      try {
        await api.gitStage(id, paths, staged);
      } catch (e) {
        setError(String(e));
      }
      // Só relê depois da última marcação da fila.
      if (pending.current === 1) {
        version.current++;
        await reload();
      }
      pending.current--;
      setStaging(pending.current);
    });
  }

  async function act(label: string, work: () => Promise<string | void>) {
    // Commit, troca de branch etc. esperam as marcações terminarem.
    await queue.current;
    working.current = true;
    setBusy(label);
    setError("");
    setOutput("");
    try {
      setOutput((await work()) || "");
      setDiff(null);
    } catch (e) {
      setError(String(e));
    }
    await reload();
    working.current = false;
    setBusy("");
  }

  if (status === undefined) return <div className="muted">Lendo o repositório...</div>;
  if (status === null)
    return error ? (
      <div role="alert" className="banner danger">
        <pre className="grow">{error}</pre>
        <button onClick={() => act("Atualizando", async () => {})}>Tentar de novo</button>
      </div>
    ) : (
      <div className="empty muted">A pasta deste projeto não é um repositório Git.</div>
    );

  const { files, branches } = status;
  const staged = files.filter((f) => f.staged);
  const locals = branches.filter((b) => !b.remote);
  const remotes = branches.filter((b) => b.remote);
  const from = base && branches.some((b) => b.name === base) ? base : status.branch;

  async function showDiff(f: FileChange) {
    try {
      const staged = f.staged && !f.unstaged;
      setDiff({ path: f.path, text: (await api.gitDiff(id, f.path, staged, f.untracked)) || "Sem diferenças em texto." });
    } catch (e) {
      setError(String(e));
    }
  }

  const branchButton = (b: GitBranch) => (
    <button
      key={b.name}
      className={"branch mono" + (b.current ? " active" : "")}
      disabled={!!busy || b.current}
      title={b.current ? "Branch atual" : `Mudar para ${b.name}`}
      onClick={() => act("Trocando de branch", () => api.gitSwitch(id, b.name, b.remote))}
    >
      {b.remote ? "" : b.current ? "● " : "○ "}
      {b.name}
    </button>
  );

  return (
    <>
      <div className="row">
        <button disabled={!!busy} onClick={() => act("Fetch", () => api.gitSync(id, "fetch"))}>
          Fetch
        </button>
        <button disabled={!!busy || !status.upstream} onClick={() => act("Pull", () => api.gitSync(id, "pull"))}>
          Pull ↓ {status.behind}
        </button>
        <button disabled={!!busy} onClick={() => act("Push", () => api.gitSync(id, "push"))}>
          {status.upstream ? `Push ↑ ${status.ahead}` : "Publicar branch"}
        </button>
        <span className="muted small grow">
          {busy ? `${busy}...` : `${status.upstream ?? "sem branch remota"} · git do ${["Windows", "Linux"].includes(status.engine) ? status.engine : `WSL (${status.engine})`}`}
        </span>
      </div>

      {error && (
        <div role="alert" className="banner danger">
          <pre className="grow">{error}</pre>
          <button onClick={openTerminal}>Abrir terminal</button>
          <button onClick={() => setError("")}>Fechar</button>
        </div>
      )}
      {output && (
        <div className="log">
          <pre>{output}</pre>
        </div>
      )}

      <div className="git">
        <section className="panel">
          <div className="muted small">Branches locais</div>
          {locals.map(branchButton)}
          {remotes.length > 0 && <div className="muted small">Branches remotas</div>}
          {remotes.map(branchButton)}
          <form
            className="stack"
            onSubmit={(e) => {
              e.preventDefault();
              act("Criando branch", async () => {
                await api.gitCreateBranch(id, name, from);
                setName("");
              });
            }}
          >
            <div className="muted small">Nova branch a partir de</div>
            <select aria-label="Branch de origem" value={from} onChange={(e) => setBase(e.target.value)}>
              {branches.map((b) => (
                <option key={b.name}>{b.name}</option>
              ))}
            </select>
            <input aria-label="Nome da nova branch" className="mono" placeholder="feature/nome" value={name} onChange={(e) => setName(e.target.value)} />
            <button disabled={!!busy || !name.trim() || !branches.length}>Criar branch</button>
          </form>
        </section>

        <section className="panel changes">
          <div className="row">
            <strong className="grow">Alterações ({files.length})</strong>
            <button
              disabled={!!busy || !files.length}
              onClick={() => setStage(files.filter((f) => f.unstaged), true)}
            >
              Marcar todas
            </button>
            <button disabled={!!busy || !staged.length} onClick={() => setStage(staged, false)}>
              Desmarcar
            </button>
          </div>
          <div className="files">
            {files.map((f) => (
              <div key={f.path} className={"file" + (diff?.path === f.path ? " active" : "")}>
                <input
                  type="checkbox"
                  aria-label={`Incluir ${f.path} no commit`}
                  disabled={!!busy}
                  checked={f.staged && !f.unstaged}
                  ref={(el) => {
                    if (el) el.indeterminate = f.staged && f.unstaged;
                  }}
                  onChange={() => setStage([f], f.unstaged)}
                />
                <span className={"code mono" + (f.conflict ? " error" : "")} title={f.conflict ? "Conflito" : ""}>
                  {f.code}
                </span>
                <button className="mono small wrap grow" onClick={() => showDiff(f)}>
                  {f.orig ? `${f.orig} → ` : ""}
                  {f.path}
                </button>
              </div>
            ))}
            {!files.length && <div className="muted">Nada para commitar.</div>}
          </div>
          <form
            className="stack"
            onSubmit={(e) => {
              e.preventDefault();
              act("Commit", async () => {
                await api.gitCommit(id, message);
                setMessage("");
              });
            }}
          >
            <textarea aria-label="Mensagem do commit" rows={3} placeholder="Mensagem do commit" value={message} onChange={(e) => setMessage(e.target.value)} />
            <button className="primary" disabled={!!busy || staging > 0 || !staged.length || !message.trim()}>
              Commit ({staged.length} {staged.length === 1 ? "arquivo" : "arquivos"})
            </button>
          </form>
        </section>

        <section className="panel">
          <strong>Histórico</strong>
          {status.log.map((c) => (
            <div key={c.hash}>
              <div className="wrap">{c.subject}</div>
              <div className="mono muted small">
                {c.hash} · {c.author} · {c.date}
              </div>
            </div>
          ))}
          {!status.log.length && <div className="muted">Sem commits.</div>}
        </section>
      </div>

      {diff && (
        <section className="log">
          <div className="row">
            <strong className="grow wrap">{diff.path}</strong>
            <button onClick={() => setDiff(null)}>Fechar</button>
          </div>
          <pre className="diff">
            {diff.text.split("\n").map((line, i) => (
              <div key={i} className={line.startsWith("+") ? "add" : line.startsWith("-") ? "del" : line.startsWith("@@") ? "hunk" : ""}>
                {line || " "}
              </div>
            ))}
          </pre>
        </section>
      )}
    </>
  );
}
