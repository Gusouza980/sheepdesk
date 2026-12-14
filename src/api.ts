import { invoke } from "@tauri-apps/api/core";

export type Service = { name: string; image: string; state: string; ports: number[] };
export type Project = {
  id: number;
  name: string;
  path: string;
  env: string;
  services: Service[];
  error: string | null;
  has_overrides: boolean;
  branch: string | null;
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
export type GitStatus = {
  branch: string;
  upstream: string | null;
  ahead: number;
  behind: number;
  files: FileChange[];
  branches: GitBranch[];
  log: { hash: string; author: string; date: string; subject: string }[];
  engine: string;
};
export type PortRow = { port: number; project: string; service: string };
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
  changePort: (id: number, service: string, from: number, to: number) =>
    invoke<void>("change_port", { id, service, from, to }),
  resetPorts: (id: number) => invoke<void>("reset_ports", { id }),
  logs: (id: number, service: string) => invoke<string>("logs", { id, service }),
  gitStatus: (id: number) => invoke<GitStatus | null>("git_status", { id }),
  gitStage: (id: number, paths: string[], staged: boolean) => invoke<void>("git_stage", { id, paths, staged }),
  gitDiff: (id: number, path: string, orig: string | null, staged: boolean, untracked: boolean, full: boolean) =>
    invoke<string>("git_diff", { id, path, orig, staged, untracked, full }),
  gitLineCounts: (id: number) => invoke<Record<string, [number, number]>>("git_line_counts", { id }),
  gitCommit: (id: number, message: string) => invoke<void>("git_commit", { id, message }),
  gitSync: (id: number, action: "fetch" | "pull" | "push") => invoke<string>("git_sync", { id, action }),
  gitSwitch: (id: number, name: string, remote: boolean) => invoke<void>("git_switch", { id, name, remote }),
  gitCreateBranch: (id: number, name: string, base: string) => invoke<void>("git_create_branch", { id, name, base }),
  listTasks: () => invoke<Task[]>("list_tasks"),
  addTask: (projectId: number, title: string) => invoke<number>("add_task", { projectId, title }),
  updateTask: (id: number, projectId: number, title: string, notes: string) =>
    invoke<void>("update_task", { id, projectId, title, notes }),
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
