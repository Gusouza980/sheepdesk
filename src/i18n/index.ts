import { agentSkills } from "./messages/agentSkills";
import { aiHub } from "./messages/aiHub";
import { aiSessions } from "./messages/aiSessions";
import { aiSettings } from "./messages/aiSettings";
import { aiUsage } from "./messages/aiUsage";
import { app } from "./messages/app";
import { common } from "./messages/common";
import { configs } from "./messages/configs";
import { database } from "./messages/database";
import { digest } from "./messages/digest";
import { errors } from "./messages/errors";
import { env } from "./messages/env";
import { flow } from "./messages/flow";
import { git } from "./messages/git";
import { harness } from "./messages/harness";
import { harnessRun } from "./messages/harnessRun";
import { harnessSecurity } from "./messages/harnessSecurity";
import { http } from "./messages/http";
import { inbox } from "./messages/inbox";
import { infra } from "./messages/infra";
import { job } from "./messages/job";
import { taskFlow } from "./messages/taskFlow";
import { taskQueue } from "./messages/taskQueue";
import { taskResult } from "./messages/taskResult";
import { workTalk } from "./messages/workTalk";
import { library } from "./messages/library";
import { logs } from "./messages/logs";
import { online } from "./messages/online";
import { org } from "./messages/org";
import { pulls } from "./messages/pulls";
import { taskPrep } from "./messages/taskPrep";
import { quickNote } from "./messages/quickNote";
import { voice } from "./messages/voice";
import { quality } from "./messages/quality";
import { remote } from "./messages/remote";
import { routines } from "./messages/routines";
import { selfHosted } from "./messages/selfHosted";
import { servers } from "./messages/servers";
import { setup } from "./messages/setup";
import { start } from "./messages/start";
import { system } from "./messages/system";
import { tasks } from "./messages/tasks";
import { team } from "./messages/team";
import { terminals } from "./messages/terminals";
import { workspace } from "./messages/workspace";
import { work } from "./messages/work";
import { worktrees } from "./messages/worktrees";

export { decimal, isoDate, language, list, loadLanguage, locale, plural, saveLanguage, useLanguage } from "./core";
export type { CommitLanguage, Language, LanguageInfo, LanguagePreference } from "./core";
export { BACKEND_TEXT, isBackendMessage } from "./backend";

/** Os textos da tela, por área. */
export const tr = {
  agentSkills,
  aiHub,
  aiSessions,
  aiSettings,
  aiUsage,
  app,
  common,
  configs,
  database,
  digest,
  env,
  errors,
  flow,
  git,
  harness,
  harnessRun,
  harnessSecurity,
  http,
  inbox,
  infra,
  job,
  taskFlow,
  taskQueue,
  taskResult,
  workTalk,
  library,
  logs,
  online,
  org,
  pulls,
  quality,
  quickNote,
  voice,
  remote,
  routines,
  selfHosted,
  servers,
  setup,
  start,
  system,
  taskPrep,
  tasks,
  team,
  terminals,
  work,
  workspace,
  worktrees,
};
