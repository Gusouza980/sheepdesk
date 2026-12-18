// Servidores (projetos online): tipos e chamadas ao backend. Tudo só leitura.
import { invoke } from "@tauri-apps/api/core";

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
  ai_allowed: boolean;
  fingerprints: string[];
  last_connected: number | null;
  last_error: string;
  project_ids: number[];
  connected: boolean;
};

export type ServerInput = Omit<Server, "id" | "fingerprints" | "last_connected" | "last_error" | "connected"> & { id: number | null };
export type HostKey = { kind: string; fingerprint: string };
export type Scan = { status: "novo" | "igual" | "mudou"; keys: HostKey[] };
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
  note: string | null;
};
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
  scan: (id: number) => invoke<Scan>("server_scan", { id }),
  trust: (id: number, fingerprints: string[]) => invoke<Server>("server_trust", { id, fingerprints }),
  forgetKey: (id: number) => invoke<Server>("server_forget_key", { id }),
  test: (id: number) => invoke<{ identity: Identity; server: Server }>("server_test", { id }),
  /** `file`: arquivo escolhido de uma pasta de log; null = o mais recente. */
  logs: (id: number, source: number, lines: number, sinceMinutes: number | null, file: string | null = null) =>
    invoke<LogsView>("server_logs", { id, source, lines, sinceMinutes, filter: null, file }),
  listDir: (id: number, dir: string, pattern: string) => invoke<DirListing>("server_list_dir", { id, dir, pattern }),
  status: (id: number, projectId: number | null) => invoke<StatusView>("server_status", { id, projectId }),
  disconnectAll: () => invoke<void>("servers_disconnect_all"),
  reconnect: () => invoke<void>("servers_reconnect"),
};

export const ENV_LABEL: Record<Environment, string> = { producao: "PRODUÇÃO", homologacao: "Homologação", teste: "Teste" };
export const KIND_LABEL: Record<SourceKind, string> = {
  container: "Container (docker logs)",
  compose: "Projeto do compose",
  unit: "Serviço do systemd (journalctl)",
  file: "Arquivo específico (tail)",
  dir: "Pasta de log",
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
  const at = text.indexOf("\n\nDetalhe técnico: ");
  if (at < 0) return { message: text, detail: null };
  return { message: text.slice(0, at), detail: text.slice(at + "\n\nDetalhe técnico: ".length) };
}

export function ago(seconds: number | null, now = Date.now()): string {
  if (!seconds) return "nunca conectou";
  const minutes = Math.max(0, Math.round((now - seconds * 1000) / 60000));
  if (minutes < 1) return "agora há pouco";
  if (minutes < 60) return `há ${minutes} min`;
  const hours = Math.round(minutes / 60);
  if (hours < 48) return `há ${hours} h`;
  return `há ${Math.round(hours / 24)} dias`;
}

export function bytes(kb: number): string {
  const units = ["KB", "MB", "GB", "TB"];
  let value = kb;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value.toFixed(value < 10 && unit > 0 ? 1 : 0)} ${units[unit]}`;
}

/** Roteiro de endurecimento do servidor, para copiar. O app nunca executa isto. */
export function hardeningScript(s: Pick<ServerInput, "user" | "log_dirs" | "project_dir" | "sources">): string {
  const user = s.user.trim() || "sheepdesk-ro";
  const dirs = logDirs(s);
  const project = s.project_dir.trim();
  return `# Roteiro para o servidor (rode você mesmo, como administrador). O SheepDesk NUNCA executa isto.

# 1) Usuário dedicado, só leitura, sem senha e SEM sudo geral
sudo adduser --disabled-password --gecos "" ${user}
id ${user}        # confira: NÃO pode aparecer docker, sudo, wheel nem admin
# se aparecer "docker": sudo gpasswd -d ${user} docker
#   (o grupo docker equivale a root: quem está nele controla o servidor inteiro)

# 2) Autorizar a SUA chave pública (no seu computador: cat ~/.ssh/id_ed25519.pub)
#    "restrict" desliga TTY, encaminhamento de porta, de agente e X11 para esta chave.
sudo install -d -m 700 -o ${user} -g ${user} /home/${user}/.ssh
echo 'restrict COLE_AQUI_A_SUA_CHAVE_PUBLICA' | sudo tee /home/${user}/.ssh/authorized_keys
sudo chown ${user}: /home/${user}/.ssh/authorized_keys
sudo chmod 600 /home/${user}/.ssh/authorized_keys

# 3) Logs do systemd (journalctl) sem sudo: grupo só de leitura do journal
sudo usermod -aG systemd-journal ${user}

# 4) Docker sem o grupo docker: sudo limitado a "docker ps" e "docker logs"
#    (ligue "Docker via sudo" no cadastro). Confira o caminho com: command -v docker
echo '${user} ALL=(root) NOPASSWD: /usr/bin/docker ps *, /usr/bin/docker logs *' | sudo tee /etc/sudoers.d/${user}
sudo chmod 440 /etc/sudoers.d/${user}
sudo visudo -c
#    RISCO: com isso o usuário lê os logs de QUALQUER container do servidor (segredos que a
#    aplicação imprimir no log aparecem) e lista os containers. Nunca libere "docker *",
#    "docker exec", "docker inspect" (mostra variáveis de ambiente) nem "docker compose *".

# 5) Leitura só das pastas de log (ACL). A linha com -d vale para os arquivos NOVOS
#    (o log diário criado à meia-noite já nasce legível para ${user}).
${(dirs.length ? dirs : ["/caminho/do/projeto/storage/logs"]).map((d) => `sudo setfacl -R -m u:${user}:rX ${d}\nsudo setfacl -R -d -m u:${user}:rX ${d}`).join("\n")}
#    Para chegar na pasta, cada pasta acima dela precisa de "x" (atravessar) para ${user}:
#    confira com: sudo -u ${user} ls ${dirs[0] ?? "/caminho/do/projeto/storage/logs"}
${
  project
    ? `# Pasta do projeto (commit implantado): leitura do .git
sudo setfacl -m u:${user}:rX ${project}
sudo setfacl -R -m u:${user}:rX ${project}/.git
#    Confira antes que ${project}/.git/config não tem token na URL do remoto.`
    : "# (sem pasta do projeto: o commit implantado não é comparado)"
}
`;
}
