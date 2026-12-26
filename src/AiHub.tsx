import { Suspense, lazy, useCallback, useEffect, useState, useSyncExternalStore } from "react";
import type { Project } from "./api";
import type { InitialHandoff } from "./AiHistoryTab";
import type { AiSessionView, InitialLaunch } from "./AiSessionsTab";
import { IconClock, IconCode, IconCpu, IconEdit, IconEnv, IconShield, IconSparkles, IconZap } from "./Icons";
import { aiSessions, getVersion, subscribe } from "./terminals";
import { tr } from "./i18n";

const AgentSkillsTab = lazy(() => import("./AgentSkillsTab"));
const AiHealthTab = lazy(() => import("./AiHealthTab"));
const AiHistoryTab = lazy(() => import("./AiHistoryTab"));
const AiRulesTab = lazy(() => import("./AiRulesTab"));
const AiSessionsTab = lazy(() => import("./AiSessionsTab"));
const AiSkillsTab = lazy(() => import("./AiSkillsTab"));
const AiUsageTab = lazy(() => import("./AiUsageTab"));

export type AiHubTab = "sessions" | "usage" | "history" | "rules" | "skills" | "prompts" | "health";

type Props = {
  projects: Project[];
  addProject: () => void;
  initialTab?: AiHubTab;
  initialLaunch?: InitialLaunch | null;
  onConsumeInitialLaunch?: () => void;
  onFocusTerminal: (projectId: number, sessionKey: number) => void;
  onOpenSettings: () => void;
  onOpenTask: (projectId: number, taskId: number) => void;
  /** Abre o Planejamento do projeto. */
  onOpenPlanning: (projectId: number) => void;
};

export default function AiHub({
  projects,
  addProject,
  initialTab,
  initialLaunch,
  onConsumeInitialLaunch,
  onFocusTerminal,
  onOpenSettings,
  onOpenTask,
  onOpenPlanning,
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
          <h1>{tr.common.aiHub}</h1>
          {activePtyCount > 0 && (
            <span
              className={"pill " + (waitingPtyCount > 0 ? "badge-warn" : "ok-pill")}
              title={
                waitingPtyCount > 0
                  ? tr.aiHub.sessionsWaitingForInputInTerminal(waitingPtyCount)
                  : tr.aiHub.activeAiTerminals(activePtyCount)
              }
            >
              <span className={"dot " + (waitingPtyCount > 0 ? "partial" : "on")} />
              {activePtyCount} {activePtyCount === 1 ? tr.aiHub.active2 : tr.aiHub.active3}
              {waitingPtyCount > 0 ? tr.aiHub.waiting(waitingPtyCount) : ""}
            </span>
          )}
        </div>

        <nav className="tabs ai-hub-tabs" aria-label={tr.aiHub.aiHubSections}>
          <button
            type="button"
            className={tab === "sessions" ? "active" : ""}
            aria-current={tab === "sessions" ? "page" : undefined}
            onClick={() => setTab("sessions")}
          >
            <IconCpu size={14} />
            <span>{tr.aiHub.sessionsWorktrees}</span>
            {activePtyCount > 0 && (
              <span
                className={"tab-count" + (waitingPtyCount > 0 ? " badge-warn" : "")}
                title={
                  waitingPtyCount > 0
                    ? tr.aiHub.waitingForInput(waitingPtyCount)
                    : tr.aiHub.running(activePtyCount)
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
            <span>{tr.aiHub.usageCosts}</span>
          </button>

          <button
            type="button"
            className={tab === "history" ? "active" : ""}
            aria-current={tab === "history" ? "page" : undefined}
            onClick={() => setTab("history")}
          >
            <IconClock size={14} />
            <span>{tr.aiHub.historyHandoff}</span>
          </button>

          <button
            type="button"
            className={tab === "rules" ? "active" : ""}
            aria-current={tab === "rules" ? "page" : undefined}
            onClick={() => setTab("rules")}
          >
            <IconCode size={14} />
            <span>{tr.aiHub.instructionsMcp}</span>
          </button>

          <button
            type="button"
            className={tab === "skills" ? "active" : ""}
            aria-current={tab === "skills" ? "page" : undefined}
            onClick={() => setTab("skills")}
          >
            <IconSparkles size={14} />
            <span>Skills</span>
          </button>

          <button
            type="button"
            className={tab === "prompts" ? "active" : ""}
            aria-current={tab === "prompts" ? "page" : undefined}
            onClick={() => setTab("prompts")}
          >
            <IconEdit size={14} />
            <span>{tr.aiHub.appPrompts}</span>
          </button>

          <button
            type="button"
            className={tab === "health" ? "active" : ""}
            aria-current={tab === "health" ? "page" : undefined}
            onClick={() => setTab("health")}
          >
            <IconShield size={14} />
            <span>{tr.aiHub.healthProfiles}</span>
          </button>
        </nav>

        <button type="button" className="ghost" onClick={onOpenSettings} title={tr.aiHub.setUpAiProvidersAndKeys}>
          <IconEnv size={14} />
          {tr.aiHub.setUpAis}
        </button>
      </header>

      <Suspense fallback={<div className="row muted small" style={{ padding: 16 }}><span className="spinner" /><span>{tr.aiHub.loadingModule}</span></div>}>
        {tab === "sessions" && (
          <AiSessionsTab
            projects={projects}
            addProject={addProject}
            initialLaunch={initialLaunch}
            onOpenTask={onOpenTask}
            onOpenPlanning={onOpenPlanning}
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

        {tab === "skills" && <AgentSkillsTab />}

        {tab === "prompts" && <AiSkillsTab projects={projects} />}

        {tab === "health" && <AiHealthTab onOpenSettings={onOpenSettings} />}
      </Suspense>
    </div>
  );
}
