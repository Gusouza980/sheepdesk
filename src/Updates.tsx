import { useCallback, useEffect, useState } from "react";
import { api, Project, Update } from "./api";
import { IconAlert, IconPlay, IconX } from "./Icons";
import { tr } from "./i18n";

/** Sugestões de todos os projetos, consultadas de tempos em tempos. */
export function useUpdates() {
  const [updates, setUpdates] = useState<Record<number, Update[]>>({});
  const reload = useCallback(async () => {
    // Uma falha aqui não merece banner: a próxima consulta tenta de novo.
    await api.allUpdates().then(setUpdates, () => {});
  }, []);
  useEffect(() => {
    reload();
    const timer = setInterval(() => {
      if (!document.hidden) reload();
    }, 6000);
    return () => clearInterval(timer);
  }, [reload]);
  return { updates, reload };
}

/** O comando final e onde ele roda: dentro do Sail, o app precisa ser o usuário `sail`. */
const commandFor = (u: Update) => (u.service && u.service === u.sail ? `gosu sail ${u.command}` : u.command);

type Props = {
  project: Project;
  items: Update[];
  run: (update: Update, command: string) => void;
  dismiss: (update: Update) => void;
};

export default function Updates({ project, items, run, dismiss }: Props) {
  if (!items.length) return null;
  return (
    <section className="updates" aria-label={tr.infra.pendingUpdates}>
      <div className="row">
        <IconAlert size={16} className="warn" />
        <strong>{tr.infra.codeMovedToAnotherCommitStill}</strong>
      </div>
      {items.map((u) => {
        const stopped = !!u.service && project.services.find((s) => s.name === u.service)?.state !== "running";
        return (
          <div key={u.key} className="row">
            <div className="grow">
              {u.reason}
              <div className="mono muted small wrap">
                {commandFor(u)} · {u.service ? `container ${u.service}` : tr.infra.folderTerminal}
                {stopped ? tr.infra.startTheContainerFirst : ""}
              </div>
            </div>
            <button className="start" disabled={stopped} onClick={() => run(u, commandFor(u))}>
              <IconPlay size={13} />
              {tr.common.run}
            </button>
            <button className="ghost" onClick={() => dismiss(u)}>
              <IconX size={13} />
              {tr.common.dismiss}
            </button>
          </div>
        );
      })}
    </section>
  );
}
