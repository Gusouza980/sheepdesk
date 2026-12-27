import { invoke } from "@tauri-apps/api/core";

export type Service = {
  name: string;
  image: string;
  state: string;
  ports: number[];
  restarts?: number;
  oom_killed?: boolean;
};
export type HealthCheck = { id: number; project_id: number; label: string; url: string; expected_status: number };
export type HealthResult = { id: number; ok: boolean; status: number | null; latency_ms: number; error: string | null };
export type HeaderPair = { key: string; value: string };
export type SavedRequest = {
  id: number;
  name: string;
  method: string;
  url: string;
  headers: HeaderPair[];
  body: string;
  updated_at: number;
};
export type HttpResponse = {
  status: number;
  status_text: string;
  headers: HeaderPair[];
  body: string;
  elapsed_ms: number;
  size_bytes: number;
  truncated: boolean;
};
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
export type PortLabel = { port: number; label: string; path: string };
export type ServiceStat = { cpu: string; mem: string; mem_percent: string };
export type DiskRow = { kind: string; total: string; active: string; size: string; reclaimable: string };
export type ProjectScript = { name: string; command: string; source: string; service: string | null };
export type StashEntry = { index: string; date: string; message: string };
export type Worktree = { path: string; head: string; branch: string | null; bare: boolean; main: boolean };
export type CommitFile = { path: string; code: string; added: number; removed: number };
export type CommitDetail = {
  hash: string;
  author: string;
  date: string;
  subject: string;
  body: string;
  files: CommitFile[];
};
export type Project = {
  id: number;
  name: string;
  path: string;
  env: string;
  services: Service[];
  error: string | null;
  /** Falso quando a pasta não tem arquivo compose: o projeto não usa Docker. */
  has_compose: boolean;
  has_overrides: boolean;
  branch: string | null;
  port_labels: PortLabel[];
  workspace?: string;
};
/** O projeto usa Docker (tem compose)? Sem a informação, segue como antes. */
export const usesDocker = (p: Pick<Project, "has_compose">) => p.has_compose !== false;
export type Workspace = { name: string; color: string };
export type FileChange = {
  path: string;
  orig: string | null;
  code: string;
  staged: boolean;
  unstaged: boolean;
  untracked: boolean;
  conflict: boolean;
};
export type GitBranch = { name: string; upstream: string | null; current: boolean; remote: boolean };
export type BranchTarget = { name: string; remote: boolean };
export type LogPage = { commits: Commit[]; has_more: boolean };
export type GitStatus = {
  branch: string;
  upstream: string | null;
  ahead: number;
  behind: number;
  files: FileChange[];
  branches: GitBranch[];
  log: Commit[];
  has_more_log: boolean;
  locked_branches: string[];
  engine: string;
};
export type PortRow = {
  port: number;
  project: string;
  service: string;
  container_id: string;
  container_name: string;
  engine: string;
};
export type Snapshot = { projects: Project[]; ports: PortRow[] };
export type SavedCommand = { id: number; label: string; command: string; shell: string; service: string | null };
export type Task = {
  id: number;
  project_id: number;
  title: string;
  notes: string;
  status: number;
  seconds: number;
  running_since: number | null;
  completed_at: number | null;
  branch: string | null;
  commits: Commit[];
  /** Nível do achado de code review que originou a tarefa. */
  priority: "urgente" | "alto" | "medio" | "baixo" | null;
  due_date: string | null;
  /** "celular" quando foi criada pelo celular. */
  origin?: string | null;
  /** A issue de onde foi importada. Continua aqui se o texto for editado. */
  issue?: { number: number; title: string; url: string } | null;
  /** O que a pessoa guardou do trabalho feito. */
  result: TaskResult;
};
export type TaskResult = { pulls: { provider: string; number: number; title: string; url: string; state: "open" | "closed" | "merged" }[]; summary: string };
export type Editor = { id: string; name: string };
export type Commit = { hash: string; author: string; date: string; subject: string };
export type ProfileScript = { project_id: number; label: string; command: string; shell: string; service: string | null };
export type Profile = {
  id: number;
  name: string;
  projects: number[];
  scripts?: ProfileScript[];
  wait_health?: boolean;
  boot_timeout_secs?: number;
};
export type Update = { key: string; reason: string; command: string; service: string | null; sail: string | null };
export type Conflict = {
  service: string;
  port: number;
  suggested: number;
  container_id: string | null;
  used_by: string;
};

export const api = {
  snapshot: (refresh: boolean) => invoke<Snapshot>("snapshot", { refresh }),
  addProject: (name: string, path: string) => invoke<number>("add_project", { name, path }),
  removeProject: (id: number) => invoke<void>("remove_project", { id }),
  up: (id: number, service: string | null) => invoke<Conflict[]>("up", { id, service }),
  down: (id: number) => invoke<void>("down", { id }),
  stopService: (id: number, service: string) => invoke<void>("stop_service", { id, service }),
  stopContainer: (id: number, containerId: string) => invoke<void>("stop_container", { id, containerId }),
  stopPortContainer: (containerId: string, engine: string) => invoke<void>("stop_port_container", { containerId, engine }),
  restartService: (id: number, service: string) => invoke<void>("restart_service", { id, service }),
  rebuildService: (id: number, service: string) => invoke<void>("rebuild_service", { id, service }),
  dockerStats: () => invoke<Record<string, ServiceStat>>("docker_stats"),
  dockerDiskUsage: (engine: string | null = null) => invoke<DiskRow[]>("docker_disk_usage", { engine }),
  dockerPrune: (target: string, engine: string | null = null) => invoke<string>("docker_prune", { target, engine }),
  setPortLabel: (id: number, port: number, label: string, path: string) =>
    invoke<PortLabel[]>("set_port_label", { id, port, label, path }),
  listProjectScripts: (id: number) => invoke<ProjectScript[]>("list_project_scripts", { id }),
  healthList: (projectId: number | null = null) => invoke<HealthCheck[]>("health_list", { projectId }),
  healthSave: (id: number | null, projectId: number, label: string, url: string, expectedStatus: number) =>
    invoke<HealthCheck[]>("health_save", { id, projectId, label, url, expectedStatus }),
  healthDelete: (id: number) => invoke<void>("health_delete", { id }),
  healthCheckAll: (projectId: number | null = null) => invoke<HealthResult[]>("health_check_all", { projectId }),
  changePort: (id: number, service: string, from: number, to: number) =>
    invoke<void>("change_port", { id, service, from, to }),
  resetPorts: (id: number) => invoke<void>("reset_ports", { id }),
  gitStatus: (id: number) => invoke<GitStatus | null>("git_status", { id }),
  gitLog: (id: number, skip: number, limit: number) => invoke<LogPage>("git_log", { id, skip, limit }),
  gitStage: (id: number, paths: string[], staged: boolean) => invoke<void>("git_stage", { id, paths, staged }),
  gitDiff: (id: number, path: string, orig: string | null, staged: boolean, untracked: boolean, full: boolean) =>
    invoke<string>("git_diff", { id, path, orig, staged, untracked, full }),
  gitLineCounts: (id: number) => invoke<Record<string, [number, number]>>("git_line_counts", { id }),
  gitCommit: (id: number, message: string) => invoke<void>("git_commit", { id, message }),
  gitSync: (id: number, action: "fetch" | "pull" | "push") => invoke<string>("git_sync", { id, action }),
  gitSwitch: (id: number, name: string, remote: boolean) => invoke<void>("git_switch", { id, name, remote }),
  gitCreateBranch: (id: number, name: string, base: string) => invoke<void>("git_create_branch", { id, name, base }),
  gitDeleteBranches: (id: number, branches: BranchTarget[], force: boolean) =>
    invoke<string>("git_delete_branches", { id, branches, force }),
  gitMergedBranches: (id: number, includeRemote: boolean) =>
    invoke<GitBranch[]>("git_merged_branches", { id, includeRemote }),
  gitToggleBranchLock: (id: number, name: string, locked: boolean) =>
    invoke<string[]>("git_toggle_branch_lock", { id, name, locked }),
  gitStashes: (id: number) => invoke<StashEntry[]>("git_stashes", { id }),
  gitStashSave: (id: number, message: string, includeUntracked: boolean) =>
    invoke<string>("git_stash_save", { id, message, includeUntracked }),
  gitStashDiff: (id: number, stashRef: string) => invoke<string>("git_stash_diff", { id, stashRef }),
  gitStashAction: (id: number, stashRef: string, action: "apply" | "pop" | "drop") =>
    invoke<string>("git_stash_action", { id, stashRef, action }),
  gitCommitDetail: (id: number, hash: string) => invoke<CommitDetail>("git_commit_detail", { id, hash }),
  gitCommitDiff: (id: number, hash: string, path: string) => invoke<string>("git_commit_diff", { id, hash, path }),
  gitCommitAction: (id: number, hash: string, action: "cherry-pick" | "revert") =>
    invoke<string>("git_commit_action", { id, hash, action }),
  gitWorktrees: (id: number) => invoke<Worktree[]>("git_worktrees", { id }),
  gitWorktreeAdd: (id: number, path: string, branch: string, createBranch: boolean, base: string | null) =>
    invoke<void>("git_worktree_add", { id, path, branch, createBranch, base }),
  gitWorktreeRemove: (id: number, path: string, force: boolean) => invoke<void>("git_worktree_remove", { id, path, force }),
  listTasks: () => invoke<Task[]>("list_tasks"),
  addTask: (projectId: number, title: string, notes = "", dueDate: string | null = null) =>
    invoke<number>("add_task", { projectId, title, notes, dueDate: dueDate || null }),
  updateTask: (id: number, projectId: number, title: string, notes: string, dueDate: string | null = null) =>
    invoke<void>("update_task", { id, projectId, title, notes, dueDate: dueDate || null }),
  moveTask: (id: number, status: number, before: number | null) => invoke<void>("move_task", { id, status, before }),
  taskImages: (id: number) => invoke<{ name: string; data: string }[]>("task_images", { id }),
  addTaskImages: (id: number, images: string[]) => invoke<void>("task_images_add", { id, images }),
  removeTaskImage: (id: number, name: string) => invoke<void>("task_images_remove", { id, name }),
  deleteTask: (id: number) => invoke<void>("delete_task", { id }),
  startTimer: (id: number) => invoke<void>("start_timer", { id }),
  stopTimer: () => invoke<void>("stop_timer"),
  /** Segundos registrados por dia e projeto. `bounds`: o início de cada dia e o fim do último, em segundos. */
  timeByDay: (bounds: number[]) => invoke<{ day: number; project_id: number; seconds: number }[]>("time_by_day", { bounds }),
  taskResultSummary: (id: number, text: string) => invoke<void>("task_result_summary", { id, text }),
  /** O PR deste trabalho vai para a tarefa dele. */
  taskResultPull: (session: string) => invoke<void>("task_result_pull", { session }),
  taskResultRemovePull: (id: number, url: string) => invoke<void>("task_result_remove_pull", { id, url }),
  setTaskTime: (id: number, seconds: number) => invoke<void>("set_task_time", { id, seconds }),
  startTaskBranch: (id: number, name: string, base: string) => invoke<void>("start_task_branch", { id, name, base }),
  refreshTaskCommits: (id: number) => invoke<void>("refresh_task_commits", { id }),
  allUpdates: () => invoke<Record<number, Update[]>>("all_updates"),
  acceptUpdate: (id: number, key: string) => invoke<void>("accept_update", { id, key }),
  listProfiles: () => invoke<Profile[]>("list_profiles"),
  saveProfile: (
    id: number | null,
    name: string,
    projects: number[],
    scripts: ProfileScript[] = [],
    waitHealth = false,
    bootTimeoutSecs = 45,
  ) => invoke<void>("save_profile", { id, name, projects, scripts, waitHealth, bootTimeoutSecs }),
  deleteProfile: (id: number) => invoke<void>("delete_profile", { id }),
  waitProjectReady: (id: number, timeoutSecs = 45) => invoke<boolean>("wait_project_ready", { id, timeoutSecs }),
  listWorkspaces: () => invoke<Workspace[]>("list_workspaces"),
  saveWorkspace: (name: string, color: string) => invoke<Workspace[]>("save_workspace", { name, color }),
  deleteWorkspace: (name: string) => invoke<Workspace[]>("delete_workspace", { name }),
  setProjectWorkspace: (id: number, workspace: string) => invoke<void>("set_project_workspace", { id, workspace }),
  listEditors: () => invoke<Editor[]>("list_editors"),
  openEditor: (id: number, editor: string) => invoke<void>("open_editor", { id, editor }),
  listCommands: (id: number) => invoke<SavedCommand[]>("list_commands", { id }),
  addCommand: (id: number, label: string, command: string, shell: string, service: string | null) =>
    invoke<void>("add_command", { id, label, command, shell, service }),
  removeCommand: (commandId: number) => invoke<void>("remove_command", { commandId }),
  httpSend: (method: string, url: string, headers: HeaderPair[], body: string) =>
    invoke<HttpResponse>("http_send", { method, url, headers, body }),
  httpList: (projectId: number) => invoke<SavedRequest[]>("http_list", { projectId }),
  httpSave: (id: number | null, projectId: number, name: string, method: string, url: string, headers: HeaderPair[], body: string) =>
    invoke<SavedRequest[]>("http_save", { id, projectId, name, method, url, headers, body }),
  httpDelete: (id: number) => invoke<void>("http_delete", { id }),
  exportConfig: () => invoke<string>("export_config"),
  importConfig: (json: string) => invoke<ImportSummary>("import_config", { json }),
};
