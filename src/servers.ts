// Servidores (projetos online): tipos e chamadas ao backend. Tudo só leitura.
import { invoke } from "@tauri-apps/api/core";
import { BACKEND_TEXT, decimal, tr } from "./i18n";

export type Environment = "producao" | "homologacao" | "teste";
export type SourceKind = "container" | "compose" | "unit" | "file" | "dir";
/** `pattern`: só em pastas ("dir"), padrão de nome opcional como laravel-*.log. */
export type LogSource = { kind: SourceKind; value: string; pattern?: string };
/** Arquivo de uma pasta de log. `name` é relativo à pasta; `modified` em segundos. */
export type LogFile = { name: string; size: number; modified: number; compressed: boolean };
export type DirListing = { dir: string; files: LogFile[]; total: number; ignored: number; truncated: boolean; note: string | null };

export type Server = {
  id: number;
  name: string;
  host: string;
  port: number;
  user: string;
  key_path: string;
  environment: Environment;
  sources: LogSource[];
  log_dirs: string[];
  project_dir: string;
  docker_sudo: boolean;
  /** Pastas de código liberadas para "Arquivos" (além da do projeto e das de log). */
  code_dirs: string[];
  /** Bancos liberados (somente leitura). A senha fica no cofre do sistema. */
  databases: DbConfig[];
  /** Ids dos bancos com senha guardada no cofre. */
  db_passwords: string[];
  ai_allowed: boolean;
  fingerprints: string[];
  last_connected: number | null;
  last_error: string;
  project_ids: number[];
  connected: boolean;
  via: Via;
  link: LinkState;
};
/** O estado da conexão, para a tela. */
export const linkLabel = (state: LinkState["state"]) =>
  ({
    desconectado: tr.servers.linkDisconnected,
    conectando: tr.servers.linkConnecting,
    conectado: tr.servers.linkConnected,
    pausado: tr.servers.linkPaused,
  })[state];

/** Como o usuário chega ao servidor. O app não configura a VPN: só orienta. */
export type Via = "direto" | "tailscale" | "wireguard";
export const VIA_LABEL: Record<Via, string> = { get direto() { return tr.servers.direct; }, tailscale: "Tailscale", wireguard: "WireGuard" };
/** A conexão única do servidor (só abre com Conectar; nada reconecta sozinho). */
export type LinkState = {
  state: "desconectado" | "conectando" | "conectado" | "pausado";
  /** Segundos até poder conectar de novo (em "pausado"). */
  retry_in: number;
  ended: "" | "queda" | "inatividade" | "sem_resposta";
  message: string;
  /** false no Windows: cada operação abre a própria conexão. */
  single: boolean;
};

export type ServerInput = Omit<Server, "id" | "fingerprints" | "last_connected" | "last_error" | "connected" | "link" | "db_passwords"> & { id: number | null };
export type DbEngine = "postgres" | "mysql" | "mariadb";
export type DbConfig = {
  id: string;
  label: string;
  engine: DbEngine;
  host: string;
  port: number;
  database: string;
  user: string;
  mask_columns: string[];
  mask_emails: boolean;
};
export const DEFAULT_MASK = [
  "senha", "password", "passwd", "pwd", "token", "secret", "segredo", "api_key", "apikey", "access_key", "private_key", "credential",
  "cpf", "cnpj", "rg", "cartao", "card", "card_number", "cvv", "cvc", "hash", "salt", "otp", "pin", "iban", "ssn",
];
export const ENGINE_LABEL: Record<DbEngine, string> = { postgres: "PostgreSQL", mysql: "MySQL", mariadb: "MariaDB" };
export type DbQueryResult = {
  columns: string[];
  rows: string[][];
  truncated: boolean;
  masked_columns: string[];
  masked_cells: number;
  row_count: number;
  elapsed_ms: number;
  bytes: number;
  max_rows: number;
  sql: string;
};
export type DbPrivileges = { user: string; read_only: boolean; warnings: string[] };
export type SchemaColumn = { name: string; data_type: string; nullable: boolean; masked: boolean };
export type SchemaTable = { schema: string; name: string; kind: "table" | "view"; rows_estimate: number | null; columns: SchemaColumn[] };
export type DbSchema = { tables: SchemaTable[]; truncated: boolean };
/** Marca do backend: falta a confirmação de produção nesta sessão do app. */
export const CONFIRM_NEEDED = "CONFIRMAR_PRODUCAO";
export type HostKey = { kind: string; fingerprint: string };
/** "sem_tipo": o servidor respondeu, mas não tem chave do tipo pedido (`kind`). */
export type Scan = { status: "novo" | "igual" | "mudou" | "sem_tipo"; kind: string; keys: HostKey[] };
export type Identity = { user: string; uid: number | null; groups: string[]; warnings: string[] };
export type LogsView = {
  source: string;
  lines: string[];
  total: number;
  bytes: number;
  truncated: boolean;
  note: string | null;
  /** Pasta de log: arquivos encontrados agora (mais recente primeiro). */
  files: LogFile[] | null;
  /** Pasta de log: o arquivo lido. */
  file: string | null;
};
export type Piece<T> = { value: T | null; error: string | null };
export type ContainerRow = { name: string; image: string; state: string; status: string };
export type UnitRow = { name: string; state: string };
export type DiskRow = { mount: string; size_kb: number; used_kb: number; avail_kb: number; percent: number };
export type Memory = { total_kb: number; available_kb: number; swap_total_kb: number; swap_free_kb: number };
export type CommitView = {
  remote: string;
  local: string | null;
  same: boolean | null;
  server_behind: number | null;
  server_ahead: number | null;
  relation: CommitRelation;
  note: string | null;
};
export type CommitRelation = "mesmo" | "atras" | "frente" | "divergiu" | "desconhecido" | "sem_local";
export type CommitLine = { sha: string; author: string; date: number; subject: string };
export type CommitRange = { missing_on_server: CommitLine[]; only_on_server: CommitLine[]; truncated: boolean };
export type FileEntry = { name: string; kind: "dir" | "file" | "link" | "other"; size: number; modified: number; blocked: string | null };
export type FileListing = { root: string; path: string; entries: FileEntry[]; truncated: boolean; hidden: number; note: string | null };
export type FileView = {
  root: string;
  path: string;
  size: number;
  offset: number;
  next_offset: number | null;
  content: string;
  binary: boolean;
  redacted: boolean;
  bytes: number;
};

/** A frase da relação entre o commit do servidor e o local. */
export function commitPhrase(c: Pick<CommitView, "relation" | "server_behind" | "server_ahead">): string {
  const n = (x: number | null) => `${x ?? 0} commit${(x ?? 0) === 1 ? "" : "s"}`;
  switch (c.relation) {
    case "mesmo":
      return tr.servers.sameCommitAsYourLocalOne;
    case "atras":
      return tr.servers.serverIsBehindYourLocalOne(n(c.server_behind));
    case "frente":
      return tr.servers.serverIsAheadOfYourLocal(n(c.server_ahead));
    case "divergiu":
      return tr.servers.theyHaveDivergedServerIsMissing(n(c.server_behind), n(c.server_ahead));
    case "desconhecido":
      return tr.servers.commitUnknownLocallyServersCommitDoes;
    default:
      return tr.servers.noComparisonLinkServerToProject;
  }
}
export type StatusView = {
  containers: Piece<ContainerRow[]> | null;
  units: Piece<UnitRow[]> | null;
  disks: Piece<DiskRow[]>;
  memory: Piece<Memory>;
  commit: Piece<CommitView> | null;
  bytes: number;
};

export const serversApi = {
  list: () => invoke<{ servers: Server[]; blocked: boolean }>("servers_list"),
  save: (input: ServerInput) => invoke<Server>("server_save", { input }),
  remove: (id: number) => invoke<void>("server_delete", { id }),
  /** Uma conexão sem login, um tipo de chave (null = ed25519). */
  scan: (id: number, kind: string | null = null) => invoke<Scan>("server_scan", { id, kind }),
  connect: (id: number) => invoke<Server>("server_connect", { id }),
  disconnect: (id: number) => invoke<Server>("server_disconnect", { id }),
  trust: (id: number, fingerprints: string[]) => invoke<Server>("server_trust", { id, fingerprints }),
  forgetKey: (id: number) => invoke<Server>("server_forget_key", { id }),
  test: (id: number) => invoke<{ identity: Identity; server: Server }>("server_test", { id }),
  /** `file`: arquivo escolhido de uma pasta de log; null = o mais recente. */
  logs: (id: number, source: number, lines: number, sinceMinutes: number | null, file: string | null = null) =>
    invoke<LogsView>("server_logs", { id, source, lines, sinceMinutes, filter: null, file }),
  listDir: (id: number, dir: string, pattern: string) => invoke<DirListing>("server_list_dir", { id, dir, pattern }),
  status: (id: number, projectId: number | null) => invoke<StatusView>("server_status", { id, projectId }),
  commit: (id: number, projectId: number | null) => invoke<CommitView>("server_commit", { id, projectId }),
  commitLog: (id: number, projectId: number | null, remote: string) => invoke<CommitRange>("server_commit_log", { id, projectId, remote }),
  fileRoots: (id: number) => invoke<string[]>("server_files_roots", { id }),
  listFiles: (id: number, root: string, path: string) => invoke<FileListing>("server_files_list", { id, root, path }),
  readFile: (id: number, root: string, path: string, offset = 0) => invoke<FileView>("server_file_read", { id, root, path, offset }),
  dbSetPassword: (id: number, db: string, password: string) => invoke<void>("server_db_set_password", { id, db, password }),
  dbClearPassword: (id: number, db: string) => invoke<void>("server_db_clear_password", { id, db }),
  dbConfirm: (id: number, db: string) => invoke<void>("server_db_confirm", { id, db }),
  dbState: (id: number, db: string) => invoke<{ confirmed: boolean; has_password: boolean }>("server_db_state", { id, db }),
  dbPrivileges: (id: number, db: string) => invoke<DbPrivileges>("server_db_privileges", { id, db }),
  dbSchema: (id: number, db: string) => invoke<DbSchema>("server_db_schema", { id, db }),
  dbQuery: (id: number, db: string, sql: string, maxRows: number) => invoke<DbQueryResult>("server_db_query", { id, db, sql, maxRows }),
  disconnectAll: () => invoke<void>("servers_disconnect_all"),
  reconnect: () => invoke<void>("servers_reconnect"),
};

export const ENV_LABEL: Record<Environment, string> = { get producao() { return tr.common.production; }, get homologacao() { return tr.servers.staging; }, get teste() { return tr.servers.test; } };
export const KIND_LABEL: Record<SourceKind, string> = {
  container: "Container (docker logs)",
  get compose() { return tr.servers.composeProject; },
  get unit() { return tr.servers.systemdServiceJournalctl; },
  get file() { return tr.servers.specificFileTail; },
  get dir() { return tr.servers.logFolder; },
};

/** Tamanho de arquivo em bytes, curto. */
export function fileSize(b: number): string {
  if (b < 1024) return `${b} B`;
  return bytes(b / 1024);
}

/** Pastas liberadas: as pastas de log cadastradas e as antigas (cadastros da etapa 1). */
export function logDirs(s: Pick<ServerInput, "log_dirs" | "sources">): string[] {
  const all = [...s.sources.filter((x) => x.kind === "dir").map((x) => x.value.trim()), ...s.log_dirs.map((d) => d.trim())];
  return [...new Set(all.filter(Boolean).map((d) => (d.length > 1 ? d.replace(/\/+$/, "") : d)))];
}

/** Separa a frase amigável do detalhe técnico que o backend anexa. */
export function splitError(e: unknown): { message: string; detail: string | null } {
  const text = String(e);
  for (const mark of BACKEND_TEXT.technicalDetail) {
    const at = text.indexOf(mark);
    if (at >= 0) return { message: text.slice(0, at), detail: text.slice(at + mark.length) };
  }
  return { message: text, detail: null };
}

export function ago(seconds: number | null, now = Date.now()): string {
  if (!seconds) return tr.servers.neverConnected;
  const minutes = Math.max(0, Math.round((now - seconds * 1000) / 60000));
  if (minutes < 1) return tr.servers.justNow;
  if (minutes < 60) return tr.common.minAgo2(minutes);
  const hours = Math.round(minutes / 60);
  if (hours < 48) return tr.servers.hAgo(hours);
  return tr.servers.daysAgo(Math.round(hours / 24));
}

export function bytes(kb: number): string {
  const units = ["KB", "MB", "GB", "TB"];
  let value = kb;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${decimal(value, value < 10 && unit > 0 ? 1 : 0)} ${units[unit]}`;
}

/** Aviso gentil quando o endereço não parece ser o da VPN escolhida. */
export function vpnAddressHint(via: Via, host: string): string | null {
  if (via === "direto" || !host) return null;
  const ip = /^(\d+)\.(\d+)\.\d+\.\d+$/.exec(host);
  const [a, b] = ip ? [Number(ip[1]), Number(ip[2])] : [0, 0];
  if (via === "tailscale") {
    const ok = ip ? a === 100 && b >= 64 && b <= 127 : host.endsWith(".ts.net") || !host.includes(".") || host.toLowerCase().startsWith("fd7a:");
    return ok ? null : tr.servers.thisAddressDoesNotLookLike;
  }
  const isPrivate = a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168);
  return ip && !isPrivate ? tr.servers.thisAddressLooksPublicUseServers : null;
}

export type GuideStep = { title: string; text?: string; commands?: string };

/** Guia curto de VPN, para copiar. O app nunca executa isto. */
export function vpnGuide(via: Via, port: number): GuideStep[] {
  const tailscale = via === "tailscale";
  const range = tailscale ? "100.64.0.0/10" : "10.8.0.0/24";
  const iface = tailscale ? "tailscale0" : "wg0";
  const release: GuideStep[] = [
    {
      title: tr.servers.allowVpnRangeInFail2banOn,
      text: tr.servers.firstCommandAllowsItRightAway(range),
      commands: tr.servers.sudoFail2banClientSetSshdAddignoreip(range),
    },
    {
      title: tr.servers.ifNeededAllowItInServers,
      text: tr.servers.onlyIfVpnConnectionDoesNot,
      commands: tr.servers.ufwRuleGoesToTopWithout({ iface, port, range }),
    },
  ];
  if (tailscale) {
    return [
      {
        title: tr.servers.installItOnBothSidesThis,
        text: tr.servers.secondCommandShowsLinkToSign,
        commands: `curl -fsSL https://tailscale.com/install.sh | sh
sudo tailscale up`,
      },
      {
        title: tr.servers.getServersVpnAddressAndUse,
        text: tr.servers.itIs100XIpServers,
        commands: tr.servers.tailscaleIp4OnServerTailscale,
      },
      ...release,
      { title: tr.servers.keepServerFromDroppingOffVpn, text: tr.servers.eachDevicesKeyExpiresFromTime },
    ];
  }
  return [
    {
      title: tr.servers.installItAndGenerateKeysOn,
      text: tr.servers.alreadyHaveWorkingWireguardVpnSkip,
      commands: tr.servers.sudoAptInstallWireguardSudoSh,
    },
    {
      title: tr.servers.setUpEtcWireguardWg0Conf,
      text: tr.servers.replaceUppercaseTextFirstCheckThat,
      commands: tr.servers.onServerInterfaceAddress108,
    },
    {
      title: tr.servers.turnItOnOnBothSides,
      text: tr.servers.port51820UdpMustBeOpen,
      commands: tr.servers.sudoChmod600EtcWireguardWg0,
    },
    ...release,
  ];
}

/** Roteiro de endurecimento do servidor, para copiar. O app nunca executa isto. */
export function hardeningScript(s: Pick<ServerInput, "user" | "log_dirs" | "project_dir" | "sources"> & { code_dirs?: string[] }): string {
  const user = s.user.trim() || "sheepdesk-ro";
  const dirs = logDirs(s);
  const project = s.project_dir.trim();
  const code = (s.code_dirs ?? []).map((d) => d.trim()).filter(Boolean);
  return tr.servers.scriptForServerRunItYourself({ user, value: (dirs.length ? dirs : ["/caminho/do/projeto/storage/logs"]).map((d) => `sudo setfacl -R -m u:${user}:rX ${d}\nsudo setfacl -R -d -m u:${user}:rX ${d}`).join("\n"), dirs: dirs[0] ?? tr.servers.pathToProjectStorageLogs, value2: project
    ? tr.servers.projectFolderDeployedCommitReadAccess(user, project)
    : tr.servers.noProjectFolderDeployedCommitIs, value3: code.length
    ? tr.servers.codeFoldersFilesTabReadOnly(code.map((d) => `sudo setfacl -R -m u:${user}:rX ${d}`).join("\n"))
    : "" });
}
