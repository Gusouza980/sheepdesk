import { invoke } from "@tauri-apps/api/core";

export type Service = { name: string; image: string; state: string; ports: number[] };
export type PortLabel = { port: number; label: string; path: string };
export type ServiceStat = { cpu: string; mem: string; mem_percent: string };
export type DiskRow = { kind: string; total: string; active: string; size: string; reclaimable: string };
export type ProjectScript = { name: string; command: string; source: string; service: string | null };
export type StashEntry = { index: string; date: string; message: string };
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
  has_overrides: boolean;
  branch: string | null;
  port_labels: PortLabel[];
};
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
};
export type Editor = { id: string; name: string };
export type Commit = { hash: string; author: string; date: string; subject: string };
export type Profile = { id: number; name: string; projects: number[] };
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
  listTasks: () => invoke<Task[]>("list_tasks"),
  addTask: (projectId: number, title: string, notes = "", dueDate: string | null = null) =>
    invoke<number>("add_task", { projectId, title, notes, dueDate: dueDate || null }),
  updateTask: (id: number, projectId: number, title: string, notes: string, dueDate: string | null = null) =>
    invoke<void>("update_task", { id, projectId, title, notes, dueDate: dueDate || null }),
  moveTask: (id: number, status: number, before: number | null) => invoke<void>("move_task", { id, status, before }),
  deleteTask: (id: number) => invoke<void>("delete_task", { id }),
  startTimer: (id: number) => invoke<void>("start_timer", { id }),
  stopTimer: () => invoke<void>("stop_timer"),
  setTaskTime: (id: number, seconds: number) => invoke<void>("set_task_time", { id, seconds }),
  startTaskBranch: (id: number, name: string, base: string) => invoke<void>("start_task_branch", { id, name, base }),
  refreshTaskCommits: (id: number) => invoke<void>("refresh_task_commits", { id }),
  allUpdates: () => invoke<Record<number, Update[]>>("all_updates"),
  acceptUpdate: (id: number, key: string) => invoke<void>("accept_update", { id, key }),
  listProfiles: () => invoke<Profile[]>("list_profiles"),
  saveProfile: (id: number | null, name: string, projects: number[]) => invoke<void>("save_profile", { id, name, projects }),
  deleteProfile: (id: number) => invoke<void>("delete_profile", { id }),
  listEditors: () => invoke<Editor[]>("list_editors"),
  openEditor: (id: number, editor: string) => invoke<void>("open_editor", { id, editor }),
  listCommands: (id: number) => invoke<SavedCommand[]>("list_commands", { id }),
  addCommand: (id: number, label: string, command: string, shell: string, service: string | null) =>
    invoke<void>("add_command", { id, label, command, shell, service }),
  removeCommand: (commandId: number) => invoke<void>("remove_command", { commandId }),
};
