import { invoke } from "@tauri-apps/api/core";
import { FormEvent, useEffect, useState } from "react";
import { IconX } from "./Icons";

type Status = {
  signed_in: boolean;
  email: string;
  enabled: boolean;
  machine_name: string;
  projects: number[];
  logs: number[];
  git: number[];
  ai: number[];
  error: string | null;
};

type Props = {
  projects: { id: number; name: string }[];
  onClose: () => void;
};

export default function RemoteModal({ projects, onClose }: Props) {
  const [status, setStatus] = useState<Status | null>(null);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [name, setName] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const load = () => void invoke<Status>("remote_status").then(setStatus, (e) => setError(String(e)));
    load();
    const timer = window.setInterval(load, 4000);
    return () => window.clearInterval(timer);
  }, []);

  async function run(command: string, args: Record<string, unknown> = {}) {
    setBusy(true);
    setError("");
    try {
      setStatus(await invoke<Status>(command, args));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function signIn(e: FormEvent) {
    e.preventDefault();
    await run("remote_sign_in", { email, password, machineName: name });
    setPassword("");
  }

  return (
    <div className="backdrop" onClick={onClose}>
      <div className="dialog" role="dialog" aria-label="Acesso remoto" onClick={(e) => e.stopPropagation()}>
        <header>
          <h3>Acesso remoto</h3>
          <span className="pill">Beta</span>
          <button type="button" className="ghost icon-btn" aria-label="Fechar" onClick={onClose}>
            <IconX size={15} />
          </button>
        </header>
        <div className="dialog-body stack">
          {error && <div className="banner danger small">{error}</div>}

          {!status ? (
            <span className="spinner" />
          ) : !status.signed_in ? (
            <form className="stack remote-form" onSubmit={signIn}>
              <p className="muted small">
                Entre com a sua conta do SheepDesk para pedir ações a este computador de outro aparelho.
              </p>
              <label>
                E-mail
                <input type="email" required value={email} onChange={(e) => setEmail(e.target.value)} autoFocus />
              </label>
              <label>
                Senha
                <input type="password" required value={password} onChange={(e) => setPassword(e.target.value)} />
              </label>
              <label>
                Nome deste computador
                <input required value={name} onChange={(e) => setName(e.target.value)} placeholder="PC de casa" />
              </label>
              <div className="row end">
                <button type="submit" className="primary" disabled={busy}>
                  {busy ? "Entrando..." : "Entrar"}
                </button>
              </div>
            </form>
          ) : (
            <>
              <div className="row between card">
                <div>
                  <strong>{status.machine_name}</strong>
                  <div className="muted small">{status.email}</div>
                </div>
                <label className="check">
                  <input
                    type="checkbox"
                    checked={status.enabled}
                    disabled={busy}
                    onChange={(e) => void run("remote_set_enabled", { enabled: e.target.checked })}
                  />
                  Aceitar pedidos
                </label>
              </div>

              {status.enabled && status.error && <div className="banner warning small">{status.error}</div>}

              <div className="stack">
                <strong className="small">Projetos que o celular pode ver e controlar</strong>
                {projects.map((p) => (
                  <div key={p.id} className="row between">
                    <label className="check">
                      <input
                        type="checkbox"
                        checked={status.projects.includes(p.id)}
                        disabled={busy}
                        onChange={(e) => void run("remote_set_project", { id: p.id, shared: e.target.checked })}
                      />
                      {p.name}
                    </label>
                    {status.projects.includes(p.id) && (
                      <label className="check muted small">
                        <input
                          type="checkbox"
                          checked={status.logs.includes(p.id)}
                          disabled={busy}
                          onChange={(e) => void run("remote_set_logs", { id: p.id, allowed: e.target.checked })}
                        />
                        Permitir ver logs
                      </label>
                    )}
                    {status.projects.includes(p.id) && (
                      <label className="check muted small">
                        <input
                          type="checkbox"
                          checked={status.git.includes(p.id)}
                          disabled={busy}
                          onChange={(e) => void run("remote_set_git", { id: p.id, allowed: e.target.checked })}
                        />
                        Permitir Git
                      </label>
                    )}
                    {status.projects.includes(p.id) && (
                      <label className="check muted small">
                        <input
                          type="checkbox"
                          checked={status.ai.includes(p.id)}
                          disabled={busy}
                          onChange={(e) => void run("remote_set_ai", { id: p.id, allowed: e.target.checked })}
                        />
                        Permitir IA
                      </label>
                    )}
                  </div>
                ))}
                {!projects.length && <span className="muted small">Nenhum projeto cadastrado.</span>}
              </div>

              <p className="muted small">
                Com "Aceitar pedidos" ligado, fechar a janela mantém o SheepDesk na bandeja. São enviados ao servidor o nome do
                projeto, o estado dos serviços e, durante um pedido, a última linha de saída do Docker e a mensagem de erro,
                se houver. Com "Permitir ver logs", as últimas 100 linhas do serviço pedido também são enviadas e apagadas
                depois de uma hora. Com "Permitir Git", são enviados o nome da branch e quantos commits faltam. Com "Permitir IA", o texto da tarefa, o resumo e as alterações feitas (trechos do código) passam pelo servidor e são apagados depois de um dia; a IA roda sem terminal e só enxerga uma cópia do projeto. Com "Permitir IA", a lista de nomes de branches também vai ao servidor. A cópia ocupa o tamanho dos arquivos do projeto no Git, é apagada ao abrir o PR, descartar ou cancelar, e some sozinha depois de 24 horas.
              </p>

              <div className="row end">
                <button type="button" className="ghost" disabled={busy} onClick={() => void run("remote_sign_out")}>
                  Sair desta conta
                </button>
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
