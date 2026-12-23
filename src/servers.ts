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
/** Como o usuário chega ao servidor. O app não configura a VPN: só orienta. */
export type Via = "direto" | "tailscale" | "wireguard";
export const VIA_LABEL: Record<Via, string> = { direto: "Direto", tailscale: "Tailscale", wireguard: "WireGuard" };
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
      return "Mesmo commit do seu local.";
    case "atras":
      return `O servidor está ${n(c.server_behind)} atrás do seu local.`;
    case "frente":
      return `O servidor está ${n(c.server_ahead)} à frente do seu local.`;
    case "divergiu":
      return `Os dois divergiram: o servidor não tem ${n(c.server_behind)} do local e tem ${n(c.server_ahead)} que o local não tem.`;
    case "desconhecido":
      return "Commit desconhecido localmente: o do servidor não existe no seu repositório.";
    default:
      return "Sem comparação: associe o servidor a um projeto com Git.";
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

/** Aviso gentil quando o endereço não parece ser o da VPN escolhida. */
export function vpnAddressHint(via: Via, host: string): string | null {
  if (via === "direto" || !host) return null;
  const ip = /^(\d+)\.(\d+)\.\d+\.\d+$/.exec(host);
  const [a, b] = ip ? [Number(ip[1]), Number(ip[2])] : [0, 0];
  if (via === "tailscale") {
    const ok = ip ? a === 100 && b >= 64 && b <= 127 : host.endsWith(".ts.net") || !host.includes(".") || host.toLowerCase().startsWith("fd7a:");
    return ok ? null : "Este endereço não parece ser da Tailscale: use o IP 100.x do servidor ou o nome dele na rede (ex.: meu-servidor).";
  }
  const isPrivate = a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168);
  return ip && !isPrivate ? "Este endereço parece público: use o IP do servidor dentro da VPN (ex.: 10.8.0.1)." : null;
}

export type GuideStep = { title: string; text?: string; commands?: string };

/** Guia curto de VPN, para copiar. O app nunca executa isto. */
export function vpnGuide(via: Via, port: number): GuideStep[] {
  const tailscale = via === "tailscale";
  const range = tailscale ? "100.64.0.0/10" : "10.8.0.0/24";
  const iface = tailscale ? "tailscale0" : "wg0";
  const release: GuideStep[] = [
    {
      title: "Libere a faixa da VPN no fail2ban (no servidor)",
      text: `O primeiro comando libera na hora e não apaga o que já existe, mas some quando o fail2ban reinicia. Para ficar, edite o arquivo onde a linha ignoreip aparece e acrescente ${range} no FIM dela, mantendo tudo o que já está lá. Se só aparecer a linha comentada do jail.conf, crie no /etc/fail2ban/jail.local, dentro de [DEFAULT], a linha: ignoreip = 127.0.0.1/8 ::1 ${range}`,
      commands: `sudo fail2ban-client set sshd addignoreip ${range}
sudo fail2ban-client get sshd ignoreip          # confira a lista

# Para ficar depois de reiniciar: veja onde está hoje e edite
sudo grep -rn 'ignoreip' /etc/fail2ban/jail.local /etc/fail2ban/jail.d/ /etc/fail2ban/jail.conf 2>/dev/null
sudo nano /etc/fail2ban/jail.local               # ou o arquivo que o grep mostrou
sudo fail2ban-client -t && sudo fail2ban-client reload   # só recarrega se a configuração estiver certa`,
    },
    {
      title: "Se precisar, libere no firewall do servidor",
      text: "Só se a conexão pela VPN não passar. Use o bloco do firewall que o servidor tem.",
      commands: `# UFW (a regra vai para o topo, sem mexer nas outras):
sudo ufw prepend allow in on ${iface} to any port ${port} proto tcp
sudo ufw status numbered

# CSF (csf.allow libera a porta; csf.ignore evita o bloqueio automático do lfd):
sudo csf -a ${range} "VPN"
echo '${range} # VPN' | sudo tee -a /etc/csf/csf.ignore
sudo csf -ra`,
    },
  ];
  if (tailscale) {
    return [
      {
        title: "Instale nos dois lados: neste computador e no servidor",
        text: "O segundo comando mostra um link para entrar na sua conta. Use a mesma conta nos dois. Não use a opção --ssh da Tailscale no servidor: ela troca o SSH dele pelo da Tailscale nesse endereço.",
        commands: `curl -fsSL https://tailscale.com/install.sh | sh
sudo tailscale up`,
      },
      {
        title: "Pegue o endereço do servidor na VPN e use no campo Endereço",
        text: "É um IP 100.x (o nome do servidor na Tailscale também serve). Mudar o endereço pede para confirmar a impressão digital de novo: ela tem de ser a mesma de antes.",
        commands: `tailscale ip -4        # no servidor
tailscale status       # neste computador: o servidor tem de aparecer`,
      },
      ...release,
      { title: "Evite que o servidor saia da VPN", text: "A chave de cada aparelho expira de tempos em tempos. No painel da Tailscale (Machines), você pode usar Disable key expiry no servidor, se ele for só seu." },
    ];
  }
  return [
    {
      title: "Instale e gere as chaves nos dois lados",
      text: "Já tem uma VPN WireGuard funcionando? Pule para o endereço. A chave privada não sai de cada máquina; só a pública é trocada.",
      commands: `sudo apt install wireguard
sudo sh -c 'umask 077; wg genkey | tee /etc/wireguard/privada.key | wg pubkey'   # mostra a chave pública`,
    },
    {
      title: "Configure /etc/wireguard/wg0.conf em cada lado",
      text: "Troque os textos em maiúsculas. Confira antes se 10.8.0.0/24 não é usada na sua rede.",
      commands: `# No SERVIDOR
[Interface]
Address = 10.8.0.1/24
ListenPort = 51820
PrivateKey = PRIVADA_DO_SERVIDOR
[Peer]
PublicKey = PUBLICA_DO_COMPUTADOR
AllowedIPs = 10.8.0.2/32

# NESTE COMPUTADOR
[Interface]
Address = 10.8.0.2/24
PrivateKey = PRIVADA_DO_COMPUTADOR
[Peer]
PublicKey = PUBLICA_DO_SERVIDOR
Endpoint = IP_PUBLICO_DO_SERVIDOR:51820
AllowedIPs = 10.8.0.1/32
PersistentKeepalive = 25`,
    },
    {
      title: "Ligue nos dois lados e use 10.8.0.1 no campo Endereço",
      text: "A porta 51820/UDP tem de estar aberta no servidor e no firewall do painel do provedor. Mudar o endereço pede para confirmar a impressão digital de novo: ela tem de ser a mesma de antes.",
      commands: `sudo chmod 600 /etc/wireguard/wg0.conf
sudo systemctl enable --now wg-quick@wg0
sudo ufw allow 51820/udp        # só no servidor, se ele usa UFW
sudo wg show                    # tem de aparecer "latest handshake"`,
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
${
  code.length
    ? `# Pastas de código (aba Arquivos): só leitura. Confira antes que não há .env nem chaves
#    fora de pastas ocultas; o SheepDesk recusa .env*, chaves e credenciais mesmo assim.
${code.map((d) => `sudo setfacl -R -m u:${user}:rX ${d}`).join("\n")}`
    : ""
}
`;
}
