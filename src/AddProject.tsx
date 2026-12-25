import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { api } from "./api";
import { IconFolder, IconPlus } from "./Icons";
import { tr } from "./i18n";

export default function AddProject({ close, added }: { close: () => void; added: (id: number) => void }) {
  const [name, setName] = useState("");
  const [path, setPath] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);

  async function pick() {
    const dir = await open({ directory: true });
    if (!dir) return;
    setPath(dir);
    setName((n) => n || dir.split(/[\\/]/).filter(Boolean).pop() || "");
  }

  async function save(e: React.FormEvent) {
    e.preventDefault();
    setSaving(true);
    try {
      added(await api.addProject(name, path));
    } catch (err) {
      setError(String(err));
      setSaving(false);
    }
  }

  return (
    <div className="overlay">
      <form className="modal" onSubmit={save} onKeyDown={(e) => e.key === "Escape" && close()}>
        <div className="row">
          <IconFolder size={18} className="ok" />
          <h2 className="grow">{tr.app.addProject}</h2>
        </div>
        <div className="muted small">
          {tr.app.selectProjectsRootFolderItCan}
        </div>
        <label>
          {tr.app.projectFolder}
          <div className="row">
            <input
              className="grow mono"
              value={path}
              onChange={(e) => setPath(e.target.value)}
              placeholder={navigator.userAgent.includes("Windows") ? tr.app.cProjectsAppOrProjectsApp : tr.app.projectsApp}
              autoFocus
            />
            <button type="button" onClick={pick}>
              <IconFolder size={14} />
              {tr.common.choose}
            </button>
          </div>
        </label>
        <label>
          {tr.common.name}
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder={tr.app.myProject} />
        </label>
        {error && <div className="error small">{error}</div>}
        <div className="row end">
          <button type="button" onClick={close}>
            {tr.common.cancel}
          </button>
          <button className="primary" disabled={saving}>
            <IconPlus size={14} />
            {tr.common.add}
          </button>
        </div>
      </form>
    </div>
  );
}
