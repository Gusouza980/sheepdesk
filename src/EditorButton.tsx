import { useEffect, useState } from "react";
import { api, Editor } from "./api";

const KEY = "editor";

export default function EditorButton({ projectId, onError }: { projectId: number; onError: (message: string) => void }) {
  const [editors, setEditors] = useState<Editor[]>([]);
  const [chosen, setChosen] = useState(localStorage.getItem(KEY));

  useEffect(() => {
    api.listEditors().then(setEditors, () => {});
  }, []);

  const editor = editors.find((e) => e.id === chosen) ?? editors[0];
  if (!editor) return null;

  return (
    <>
      <button onClick={() => api.openEditor(projectId, editor.id).catch((e) => onError(String(e)))}>Abrir no {editor.name}</button>
      {editors.length > 1 && (
        <select
          aria-label="Editor preferido"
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
      )}
    </>
  );
}
