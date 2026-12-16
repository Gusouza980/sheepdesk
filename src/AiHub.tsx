import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import type { Project } from "./api";
import AiHealthTab from "./AiHealthTab";
import AiHistoryTab, { type InitialHandoff } from "./AiHistoryTab";
import AiRulesTab from "./AiRulesTab";
import AiSessionsTab, { type AiSessionView, type InitialLaunch } from "./AiSessionsTab";
import AiSkillsTab from "./AiSkillsTab";
import AiUsageTab from "./AiUsageTab";
import { IconClock, IconCode, IconCpu, IconEnv, IconShield, IconSparkles, IconZap } from "./Icons";
import { aiSessions, getVersion, subscribe } from "./terminals";

export type AiHubTab = "sessions" | "usage" | "history" | "rules" | "skills" | "health";

type Props = {
  projects: Project[];
  initialTab?: AiHubTab;
  initialLaunch?: InitialLaunch | null;
  onConsumeInitialLaunch?: () => void;
  onFocusTerminal: (projectId: number, sessionKey: number) => void;
  onOpenSettings: () => void;
};

export default function AiHub({
  projects,
  initialTab,
  initialLaunch,
  onConsumeInitialLaunch,
  onFocusTerminal,
  onOpenSettings,
}: Props) {
  useSyncExternalStore(subscribe, getVersion);

  const [tab, setTab] = useState<AiHubTab>(() => (initialLaunch ? "sessions" : initialTab ?? "sessions"));
  const [initialHandoff, setInitialHandoff] = useState<InitialHandoff | null>(null);

  useEffect(() => {
    if (initialTab) setTab(initialTab);
  }, [initialTab]);

  useEffect(() => {
    if (initialLaunch) setTab("sessions");
  }, [initialLaunch]);

  const handleOpenHandoff = useCallback((session: AiSessionView) => {
    setInitialHandoff({
      projectId: session.project_id,
      cwd: session.worktree_path,
      title: session.prompt || `${session.agent} · ${session.branch}`,
      cli: session.agent,
      sessionId: session.id,
    });
    setTab("history");
  }, []);

  const handleConsumeHandoff = useCallback(() => {
    setInitialHandoff(null);
  }, []);

  const liveAiPtys = aiSessions().filter((s) => !s.exited);
  const activePtyCount = liveAiPtys.length;
  const waitingPtyCount = liveAiPtys.filter((s) => s.waitingInput).length;

  return (
    <div className="section-block ai-hub">
      <header className="section-head ai-hub-head">
        <div className="section-title">
          <IconSparkles size={19} />
          <h1>Central de IAs</h1>
          {activePtyCount > 0 && (
            <span
              className={"pill " + (waitingPtyCount > 0 ? "badge-warn" : "ok-pill")}
              title={
                waitingPtyCount > 0
                  ? `${waitingPtyCount} ${waitingPtyCount === 1 ? "sessão aguardando" : "sessões aguardando"} input no terminal`
                  : `${activePtyCount} ${activePtyCount === 1 ? "terminal de IA ativo" : "terminais de IA ativos"}`
              }
            >
              <span className={"dot " + (waitingPtyCount > 0 ? "partial" : "on")} />
              {activePtyCount} {activePtyCount === 1 ? "ativa" : "ativas"}
              {waitingPtyCount > 0 ? ` · ${waitingPtyCount} aguardando` : ""}
            </span>
          )}
        </div>

        <nav className="tabs ai-hub-tabs" aria-label="Seções da Central de IAs">
          <button
            type="button"
            className={tab === "sessions" ? "active" : ""}
            aria-current={tab === "sessions" ? "page" : undefined}
            onClick={() => setTab("sessions")}
          >
            <IconCpu size={14} />
            <span>Sessões &amp; Worktrees</span>
            {activePtyCount > 0 && (
              <span
                className={"tab-count" + (waitingPtyCount > 0 ? " badge-warn" : "")}
                title={
                  waitingPtyCount > 0
                    ? `${waitingPtyCount} aguardando input`
                    : `${activePtyCount} em execução`
                }
              >
                {waitingPtyCount > 0 && <span className="dot partial" style={{ marginRight: 4 }} />}
                {activePtyCount}
              </span>
            )}
          </button>

          <button
            type="button"
            className={tab === "usage" ? "active" : ""}
            aria-current={tab === "usage" ? "page" : undefined}
            onClick={() => setTab("usage")}
          >
            <IconZap size={14} />
            <span>Consumo &amp; Custos</span>
          </button>

          <button
            type="button"
            className={tab === "history" ? "active" : ""}
            aria-current={tab === "history" ? "page" : undefined}
            onClick={() => setTab("history")}
          >
            <IconClock size={14} />
            <span>Histórico &amp; Handoff</span>
          </button>

          <button
            type="button"
            className={tab === "rules" ? "active" : ""}
            aria-current={tab === "rules" ? "page" : undefined}
            onClick={() => setTab("rules")}
          >
            <IconCode size={14} />
            <span>Instruções &amp; MCP</span>
          </button>

          <button
            type="button"
            className={tab === "skills" ? "active" : ""}
            aria-current={tab === "skills" ? "page" : undefined}
            onClick={() => setTab("skills")}
          >
            <IconSparkles size={14} />
            <span>Skills &amp; Prompts</span>
          </button>

          <button
            type="button"
            className={tab === "health" ? "active" : ""}
            aria-current={tab === "health" ? "page" : undefined}
            onClick={() => setTab("health")}
          >
            <IconShield size={14} />
            <span>Saúde &amp; Perfis</span>
          </button>
        </nav>

        <button type="button" className="ghost" onClick={onOpenSettings} title="Configurar provedores e chaves de IA">
          <IconEnv size={14} />
          Configurar IAs
        </button>
      </header>

      {tab === "sessions" && (
        <AiSessionsTab
          projects={projects}
          initialLaunch={initialLaunch}
          onConsumeInitialLaunch={onConsumeInitialLaunch}
          onFocusTerminal={onFocusTerminal}
          onOpenHandoff={handleOpenHandoff}
        />
      )}

      {tab === "usage" && <AiUsageTab projects={projects} />}

      {tab === "history" && (
        <AiHistoryTab
          projects={projects}
          initialHandoff={initialHandoff}
          onConsumeInitialHandoff={handleConsumeHandoff}
          onFocusTerminal={onFocusTerminal}
          onOpenSettings={onOpenSettings}
        />
      )}

      {tab === "rules" && <AiRulesTab projects={projects} />}

      {tab === "skills" && <AiSkillsTab projects={projects} />}

      {tab === "health" && <AiHealthTab onOpenSettings={onOpenSettings} />}
    </div>
  );
}
