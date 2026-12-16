import { invoke } from "@tauri-apps/api/core";
import { ChangeEvent, useRef, useState } from "react";
import { IconAlert, IconCheck, IconDownload, IconPlus, IconShield, IconX } from "./Icons";

export type ImportSummary = {
  projects_added: number;
  projects_matched: number;
  profiles_saved: number;
  commands_added: number;
  healthchecks_added: number;
  http_requests_added: number;
  queries_added: number;
  ai_settings_restored: boolean;
};

type Props = {
  onImported?: () => void;
};

type PendingImport = {
  fileName: string;
  json: string;
};

function todayDateStamp(): string {
  const now = new Date();
  const yyyy = now.getFullYear();
  const mm = String(now.getMonth() + 1).padStart(2, "0");
  const dd = String(now.getDate()).padStart(2, "0");
  return `${yyyy}-${mm}-${dd}`;
}

export default function ConfigBackup({ onImported }: Props) {
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState<"export" | "import" | null>(null);
  const [error, setError] = useState("");
  const [exportedFile, setExportedFile] = useState("");
  const [pending, setPending] = useState<PendingImport | null>(null);
  const [summary, setSummary] = useState<ImportSummary | null>(null);

  async function handleExport() {
    setBusy("export");
    setError("");
    setExportedFile("");
    try {
      const json = await invoke<string>("export_config");
      const fileName = `sheepdesk-config-${todayDateStamp()}.json`;
      const blob = new Blob([json], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = fileName;
      document.body.appendChild(anchor);
      anchor.click();
      anchor.remove();
      URL.revokeObjectURL(url);
      setExportedFile(fileName);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function handleFileSelected(e: ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;

    setError("");
    setExportedFile("");
    setSummary(null);
    try {
      const text = await file.text();
      JSON.parse(text);
      setPending({ fileName: file.name, json: text });
    } catch (err) {
      setPending(null);
      setError(`Arquivo JSON inválido: ${String(err)}`);
    }
  }

  async function confirmImport() {
    if (!pending) return;
    setBusy("import");
    setError("");
    try {
      const res = await invoke<ImportSummary>("import_config", { json: pending.json });
      setSummary(res);
      setPending(null);
      onImported?.();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  return (
    <section className="panel">
      <div className="panel-head">
        <div className="section-title">
          <IconShield size={16} />
          <h2>Exportar e Importar Configurações</h2>
        </div>
      </div>

      <div className="banner info small">
        <IconShield size={15} />
        <span className="grow">
          Por segurança, tokens de autenticação (GitHub e provedores de IA) e senhas ou segredos do cofre{" "}
          <strong>não</strong> são incluídos no arquivo JSON exportado.
        </span>
      </div>

      <div className="row">
        <button type="button" className="primary" disabled={busy !== null} onClick={handleExport}>
          <IconDownload size={14} />
          {busy === "export" ? "Exportando..." : "Exportar configuração (.json)"}
        </button>

        <button
          type="button"
          disabled={busy !== null}
          onClick={() => fileInputRef.current?.click()}
        >
          <IconPlus size={14} />
          {busy === "import" ? "Importando..." : "Importar configuração (.json)"}
        </button>

        <input
          ref={fileInputRef}
          type="file"
          accept=".json,application/json"
          hidden
          onChange={handleFileSelected}
        />
      </div>

      {pending && (
        <div role="status" className="banner warning">
          <span className="grow small">
            Arquivo selecionado: <strong className="mono">{pending.fileName}</strong>. Confirmar a importação das
            configurações?
          </span>
          <button type="button" className="start" disabled={busy !== null} onClick={confirmImport}>
            <IconCheck size={14} />
            {busy === "import" ? "Aplicando..." : "Confirmar importação"}
          </button>
          <button type="button" className="ghost" disabled={busy !== null} onClick={() => setPending(null)}>
            <IconX size={14} />
            Cancelar
          </button>
        </div>
      )}

      {error && (
        <div role="alert" className="banner danger">
          <IconAlert size={16} />
          <span className="grow small wrap">{error}</span>
          <button type="button" className="ghost icon-btn" aria-label="Fechar erro" onClick={() => setError("")}>
            <IconX size={14} />
          </button>
        </div>
      )}

      {exportedFile && (
        <div role="status" className="banner success">
          <IconCheck size={15} />
          <span className="grow small">
            Configuração exportada em <strong className="mono">{exportedFile}</strong>.
          </span>
        </div>
      )}

      {summary && (
        <div role="status" className="card">
          <div className="row">
            <IconCheck size={15} className="ok" />
            <strong className="grow">Configurações importadas com sucesso</strong>
          </div>
          <div className="row chips">
            <span className="chip">
              Projetos adicionados: <strong className="mono ok">{summary.projects_added}</strong>
            </span>
            <span className="chip">
              Projetos correspondidos: <strong className="mono">{summary.projects_matched}</strong>
            </span>
            <span className="chip">
              Perfis salvos: <strong className="mono">{summary.profiles_saved}</strong>
            </span>
            <span className="chip">
              Comandos adicionados: <strong className="mono">{summary.commands_added}</strong>
            </span>
            <span className="chip">
              Health checks adicionados: <strong className="mono">{summary.healthchecks_added}</strong>
            </span>
            <span className="chip">
              Requisições HTTP adicionadas: <strong className="mono">{summary.http_requests_added}</strong>
            </span>
            <span className="chip">
              Consultas adicionadas: <strong className="mono">{summary.queries_added}</strong>
            </span>
            <span className={summary.ai_settings_restored ? "pill ok-pill" : "tag"}>
              Configurações de IA restauradas: {summary.ai_settings_restored ? "Sim" : "Não"}
            </span>
          </div>
        </div>
      )}
    </section>
  );
}
