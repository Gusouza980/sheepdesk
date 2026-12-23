import { useEffect, useState } from "react";
import { api, Editor } from "./api";
import { IconCode } from "./Icons";
import { tr } from "./i18n";

const KEY = "editor";

export default function EditorButton({ projectId, onError }: { projectId: number; onError: (message: string) => void }) {
  const [editors, setEditors] = useState<Editor[]>([]);
  const [chosen, setChosen] = useState(localStorage.getItem(KEY));

  useEffect(() => {
    api.listEditors().then(setEditors, () => {});
  }, []);

  const editor = editors.find((e) => e.id === chosen) ?? editors[0];
  if (!editor) return null;

  const openBtn = (
    <button onClick={() => api.openEditor(projectId, editor.id).catch((e) => onError(String(e)))}>
      <IconCode size={15} />
      {tr.system.openIn(editor.name)}
    </button>
  );

  if (editors.length <= 1) return openBtn;

  return (
    <div className="split-control">
      {openBtn}
      <select
        aria-label={tr.system.preferredEditor}
        value={editor.id}
        onChange={(e) => {
          localStorage.setItem(KEY, e.target.value);
          setChosen(e.target.value);
        }}
      >
        {editors.map((e) => (
          <option key={e.id} value={e.id}>
            {e.name}
          </option>
        ))}
      </select>
    </div>
  );
}
