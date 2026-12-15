import { useCallback, useEffect, useRef, useState } from "react";
import { api, FileChange, GitBranch, GitStatus, Project } from "./api";
import DiffViewer from "./DiffViewer";
import { IconAlert, IconCheck, IconGitBranch, IconPlus, IconRefresh, IconTerminal, IconX } from "./Icons";

export default function GitTab({ project, openTerminal }: { project: Project; openTerminal: () => void }) {
  const id = project.id;
  const [status, setStatus] = useState<GitStatus | null | undefined>(undefined);
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [output, setOutput] = useState("");
  const [message, setMessage] = useState("");
  const [viewing, setViewing] = useState<string | null>(null);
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
        <IconAlert size={17} />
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
      <div className="toolbar-card">
        <button disabled={!!busy} onClick={() => act("Fetch", () => api.gitSync(id, "fetch"))}>
          <IconRefresh size={14} />
          Fetch
        </button>
        <button disabled={!!busy || !status.upstream} onClick={() => act("Pull", () => api.gitSync(id, "pull"))}>
          Pull ↓ {status.behind}
        </button>
        <button className={status.ahead > 0 ? "start" : ""} disabled={!!busy} onClick={() => act("Push", () => api.gitSync(id, "push"))}>
          {status.upstream ? `Push ↑ ${status.ahead}` : "Publicar branch"}
        </button>
        <span className="grow" />
        <span className="pill">
          {busy
            ? `${busy}...`
            : `${status.upstream ?? "sem branch remota"} · git ${["Windows", "Linux"].includes(status.engine) ? status.engine : `WSL (${status.engine})`}`}
        </span>
      </div>

      {error && (
        <div role="alert" className="banner danger">
          <IconAlert size={17} />
          <pre className="grow">{error}</pre>
          <button onClick={openTerminal}>
            <IconTerminal size={14} />
            Abrir terminal
          </button>
          <button className="ghost" onClick={() => setError("")}>
            <IconX size={14} />
            Fechar
          </button>
        </div>
      )}
      {output && (
        <div className="log">
          <pre>{output}</pre>
        </div>
      )}

      <div className="git">
        <section className="panel">
          <div className="panel-head">
            <strong className="row">
              <IconGitBranch size={15} className="ok" />
              Branches
            </strong>
            <span className="section-count">{branches.length}</span>
          </div>
          <div className="muted small">Locais</div>
          {locals.map(branchButton)}
          {remotes.length > 0 && <div className="muted small">Remotas</div>}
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
            <button disabled={!!busy || !name.trim() || !branches.length}>
              <IconPlus size={14} />
              Criar branch
            </button>
          </form>
        </section>

        <section className="panel changes">
          <div className="panel-head">
            <strong className="grow">Alterações ({files.length})</strong>
            <button disabled={!files.length} onClick={() => setViewing(files[0].path)}>
              Ver alterações
            </button>
            <button disabled={!!busy || !files.length} onClick={() => setStage(files.filter((f) => f.unstaged), true)}>
              Marcar todas
            </button>
            <button disabled={!!busy || !staged.length} onClick={() => setStage(staged, false)}>
              Desmarcar
            </button>
          </div>
          <div className="files">
            {files.map((f) => (
              <div key={f.path} className="file">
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
                <span className={"badge " + f.code} title={f.conflict ? "Conflito" : ""}>
                  {f.code}
                </span>
                <button className="mono small wrap grow" title="Ver o que mudou" onClick={() => setViewing(f.path)}>
                  {f.orig ? `${f.orig} → ` : ""}
                  {f.path}
                </button>
              </div>
            ))}
            {!files.length && <div className="muted small">Nada para commitar.</div>}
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
            <textarea aria-label="Mensagem do commit" rows={3} placeholder="Mensagem do commit..." value={message} onChange={(e) => setMessage(e.target.value)} />
            <button className="primary" disabled={!!busy || staging > 0 || !staged.length || !message.trim()}>
              <IconCheck size={14} />
              Commit ({staged.length} {staged.length === 1 ? "arquivo" : "arquivos"})
            </button>
          </form>
        </section>

        <section className="panel">
          <div className="panel-head">
            <strong>Histórico</strong>
            <span className="section-count">{status.log.length}</span>
          </div>
          {status.log.map((c) => (
            <div key={c.hash} className="commit-item">
              <div className="wrap">{c.subject}</div>
              <div className="mono muted small">
                <span className="ok">{c.hash}</span> · {c.author} · {c.date}
              </div>
            </div>
          ))}
          {!status.log.length && <div className="muted small">Sem commits.</div>}
        </section>
      </div>

      {viewing !== null && files.length > 0 && (
        <DiffViewer
          projectId={id}
          files={files}
          path={viewing}
          select={setViewing}
          stage={setStage}
          revision={status}
          close={() => setViewing(null)}
        />
      )}
    </>
  );
}
