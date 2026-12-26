// "Trabalhar com IA" sobre o quadro de tarefas: carrega as IAs instaladas e, depois do sim, leva ao terminal.
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import type { AiCliInfo, InitialLaunch } from "./AiSessionsTab";
import type { Project } from "./api";
import { visitPlanning } from "./harness";
import LaunchSession from "./LaunchSession";

export default function TaskStart({ launch, projects, counting, close, openWork, openPlanning, started, talking }: {
  launch: InitialLaunch;
  projects: Project[];
  counting?: string;
  close: () => void;
  openWork: (id: string) => void;
  openPlanning: (project: number) => void;
  started: (project: number) => void;
  /** A conversa abriu por cima: a pessoa continua onde está. */
  talking: () => void;
}) {
  const [tools, setTools] = useState<AiCliInfo[] | null>(null);
  useEffect(() => {
    invoke<AiCliInfo[]>("ai_cli_tools").then(setTools, () => setTools([]));
  }, []);
  // A primeira IA instalada é a sugerida: a tela espera por elas.
  if (!tools) return <div className="overlay"><span className="spinner" /></div>;
  const { projectId, taskId, issue, about } = launch;
  return (
    <LaunchSession
      projects={projects}
      cliTools={tools}
      initial={launch}
      counting={counting}
      close={close}
      openWork={openWork}
      onPlan={navigator.userAgent.includes("Windows") ? undefined : () => {
        visitPlanning(projectId, { seed: { taskId, issue, about: about! } });
        openPlanning(projectId);
      }}
      onTalk={talking}
      onLaunched={(_, project) => started(project)}
    />
  );
}
