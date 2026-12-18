# Plano: projetos online (servidores) com investigação por IA

Objetivo: conectar o SheepDesk a um projeto que roda num servidor (inclusive produção), para ver
logs, consultar o banco e deixar a IA investigar bugs e erros que acontecem lá.

## Decisões confirmadas com o usuário

- **A IA só lê.** Ler logs, ler arquivos e consultar o banco em modo somente leitura. Nada muda no
  servidor. Se a IA achar a causa, a correção vira trabalho no **código local** (cópia isolada e PR,
  como já existe), nunca um comando no servidor.
- **Conexão por SSH com a chave do próprio usuário.** O SheepDesk usa o `ssh` do sistema e o
  `ssh-agent`; ele não guarda chave nem senha de SSH.
- **Produção entra desde o início**, então a segurança é a parte central do desenho.

## O que já existe e vamos reaproveitar

- `runner.rs`: abstração de "onde o comando roda" (`Runner::Native` / `Wsl`). Ganha uma terceira
  forma, remota, ou um módulo irmão com a mesma ideia.
- `logs.rs`, `UnifiedLogs.tsx`, `Logs.tsx`: visualização de logs. `database.rs`, `DbExplorer.tsx`,
  `Database.tsx`: console e explorador de banco. `secrets.rs`: cofre para segredos.
- Sessões de IA (`ai_sessions.rs`, `assistant.rs`), cópia isolada com jaula, PR, auditoria
  (`audit.log`) e `redact` de segredos.
- A melhoria "projetos sem Docker" (em andamento) já separa o que depende de container do resto.

## Desenho

### 1. Servidores
Uma entidade nova **Servidor**: nome, host, porta, usuário, caminho da chave (opcional; por padrão o
`ssh-agent`), **ambiente** (produção, homologação, teste) e o que está liberado nele:
fontes de log, banco e pasta do código. Um projeto do SheepDesk pode ter **servidores associados**
(o código local é o mesmo; o servidor é onde ele roda). Guardado no banco local do app; a senha do
banco (se houver) no cofre, nunca em texto.

### 2. Conexão SSH (segurança)
- Sempre o binário `ssh` do sistema, sem TTY, `BatchMode=yes`, **sem encaminhar o agente**
  (`-a`), sem X11, com tempo limite e `ControlMaster` para reaproveitar a conexão.
- **Confere a chave do servidor**: na primeira conexão mostra a impressão digital para o usuário
  confirmar e passa a exigir a mesma (`StrictHostKeyChecking=yes` com `known_hosts` do app).
  Mudou? Recusa e avisa em vez de seguir.
- Nenhum comando livre. O app só executa **operações fixas** (abaixo), montadas com argumentos
  escapados. A IA nunca recebe um shell.
- **Recomendação de endurecimento no servidor** (guia na própria tela): um usuário dedicado só
  leitura (`sheepdesk-ro`), sem sudo geral, **fora do grupo `docker`** (esse grupo equivale a root).
  Para `docker logs`, regra de `sudoers` limitada a `docker logs` e `docker ps`. O app oferece o
  roteiro pronto para copiar e **nunca** o aplica sozinho.

### 3. Operações fixas (somente leitura)
- **Logs:** últimas N linhas, desde um horário, com filtro. Fontes: `docker compose logs` /
  `docker logs`, `journalctl -u`, ou arquivo (`tail`) dentro de pastas liberadas.
- **Status:** serviços e containers em execução, uso de disco e memória, commit implantado
  (`git rev-parse HEAD` na pasta do projeto, ou um arquivo de versão).
- **Arquivos:** listar e ler arquivo de texto dentro das pastas liberadas, com limite de tamanho,
  sem seguir link para fora, sem `.env`, chaves e arquivos de segredo.
- **Banco:** esquema e consultas **somente leitura** (abaixo).
- Tudo com tempo limite, teto de bytes e de linhas, e limite de operações por minuto.

### 4. Banco somente leitura (várias camadas)
1. **Usuário do banco só de leitura** (recomendado e explicado na tela); o app avisa se detectar
   permissão de escrita.
2. A sessão abre em modo somente leitura (`START TRANSACTION READ ONLY`, `default_transaction_read_only`
   no Postgres; equivalente no MySQL).
3. O app só aceita **uma instrução** `SELECT`, `EXPLAIN` ou `SHOW`; recusa o resto antes de enviar.
4. Teto de linhas, tempo limite e tamanho da resposta.
5. O caminho é um **túnel SSH** até a porta do banco no servidor; o banco não precisa ficar exposto.
6. **Mascaramento**: colunas com nomes sensíveis (senha, token, segredo, cpf, cartão…) e padrões
   conhecidos vêm mascarados por padrão; o usuário ajusta a lista.

### 5. Dados de produção e a IA
Enviar logs e linhas de banco à IA é **enviar dados do servidor ao provedor de IA**. Por isso:
- Cada servidor tem a chave **"Permitir que a IA veja dados deste servidor"**, desligada por padrão,
  com um aviso claro do que isso envia e para onde.
- Segredos e padrões sensíveis passam por `redact` e mascaramento **antes** de chegar à IA, e a
  auditoria registra o que foi consultado (a operação e o tamanho, não o conteúdo).
- Faixa fixa **PRODUÇÃO** em vermelho em toda tela ligada a um servidor de produção, e confirmação
  extra na primeira consulta ao banco de uma sessão.
- **Desconectar tudo**: botão que fecha todas as conexões e bloqueia novas, ao lado do "Parar tudo".

### 6. Investigação por IA
- Uma sessão de **Investigar** abre uma conversa com a IA ligada a um servidor e ao projeto local.
- A IA recebe as operações da seção 3 como **ferramentas** (um servidor MCP local do próprio app,
  exposto só àquela sessão), com `Bash` e escrita desligados. Cada chamada aparece numa linha do
  tempo ("leu 200 linhas de logs do app", "consulta em `orders`: 12 linhas") que o usuário pode abrir.
- O código local é a referência: o app mostra se o servidor está no **mesmo commit** do local e
  alerta quando não está.
- Saída: um **relatório** (causa provável, evidências, trecho de código local envolvido) e o botão
  **Criar tarefa** / **Corrigir no código local** (cópia isolada + PR, fluxo que já existe).
- Limites de tempo, número de chamadas por sessão e volume de dados.

### 7. Celular (depois)
Uma chave por projeto, desligada: "Investigar servidor pelo celular". O celular dispara e acompanha
a investigação e lê o relatório; o computador executa tudo, como no resto do acesso remoto.
Só leitura, sem SSH saindo do celular.

## Visual

- **Servidores** (nova área na barra lateral): cartões com nome, host, **selo de ambiente**
  (PRODUÇÃO em vermelho, homologação em âmbar, teste em cinza), bolinha de conexão e "última
  conexão". Botão **Adicionar servidor**.
- **Assistente de 4 passos**: (1) conexão (host, usuário, chave) → (2) **testar** e confirmar a
  impressão digital → (3) o que liberar (fontes de log, banco, pastas) com o roteiro do usuário
  só leitura → (4) segurança e IA (a chave de dados da IA, com o aviso).
- **Aba "Online" no projeto** (só aparece se houver servidor associado): sub-abas **Logs**, **Banco**,
  **Status**, **Arquivos**, **Investigar**. Logs e Banco reaproveitam as telas atuais com outra fonte.
- **Investigar**: conversa à esquerda e, à direita, a linha do tempo das evidências (cada chamada
  recolhida, abre para ver); relatório no fim com os botões de ação.
- Projetos sem Docker (já tratado) não mostram abas de container, e a aba Online convive com isso.

## Etapas

1. **Base e Logs:** servidor, conexão SSH segura, impressão digital, associação ao projeto, logs e
   status, auditoria e "Desconectar tudo". Já útil sozinho.
2. **Arquivos e commit implantado.**
3. **Banco somente leitura** (túnel, camadas, mascaramento).
4. **Investigar por IA** (ferramentas, linha do tempo, relatório, ligação com tarefa e correção local).
5. **Celular.**
Cada etapa termina com testes (inclusive hostis), revisão visual, instalador e verificação honesta.

## Fora do escopo agora
Escrever no servidor (comandos, deploy, migração, reinício); agente instalado no servidor; Kubernetes
e provedores de nuvem; senha de SSH (só chave); vários saltos (bastion) na primeira versão.

## Riscos a combinar
- **Dados de produção vão ao provedor de IA** quando a chave do servidor estiver ligada.
- Quem tiver o seu computador desbloqueado consulta o servidor com a sua chave (igual a abrir o `ssh`).
- A garantia de "só leitura" é forte no banco (usuário + sessão + filtro), e nos logs e arquivos
  depende de o usuário do servidor ser de fato limitado; por isso o roteiro de endurecimento.

## Como ficou (etapa 1)

### Backend (`src-tauri/src`)
- `ssh.rs` (novo): a camada de conexão segura.
  - Sempre o `ssh` do sistema (via `runner::command`, que limpa o ambiente do AppImage e esconde a janela
    no Windows), argumentos em argv, nunca um shell local.
  - Opções fixas: `-F <config vazia do app>` (nada do `~/.ssh/config` nem do `/etc/ssh/ssh_config` entra,
    então nenhum `ProxyCommand`/`LocalCommand`/`ForwardAgent` vem de fora), `-T -a -x -k`, `BatchMode=yes`,
    `StrictHostKeyChecking=yes`, `UserKnownHostsFile`/`GlobalKnownHostsFile` = `known_hosts` do app,
    `HostKeyAlias=sheepdesk-<id>`, `UpdateHostKeys=no`, `CheckHostIP=no`, `ConnectTimeout=10`,
    `ServerAliveInterval=15`, `ForwardAgent=no`, `ForwardX11=no`, `ClearAllForwardings=yes`,
    `PermitLocalCommand=no`, `ProxyCommand=none`, sem senha/teclado interativo, `RequestTTY=no`;
    `IdentitiesOnly=yes -i <chave>` só quando o usuário informa o caminho; `-p`, `-l`, `--` e o host.
  - `ControlMaster=auto` + `ControlPersist=120` com socket `cm-<id>-<hash do destino>` numa pasta só do
    usuário (0700, dono conferido, sem symlink): `$XDG_RUNTIME_DIR/sheepdesk-ssh`, senão a pasta do app,
    senão `/tmp/sheepdesk-ssh-<uid>`; se nenhuma for segura (ou no Windows), não reaproveita a conexão.
    Editar host/porta/usuário/chave muda o socket (a conexão antiga é fechada).
  - Validação contra injeção: host (DNS/IPv4/IPv6, nada começando com `-`, sem espaço, `@`, `:porta`,
    quebra de linha ou caractere de shell), usuário, porta 1–65535, caminho da chave (absoluto, sem `%`,
    `~`, aspas, espaço, `.pub`), nomes de container, projeto do compose e unidade do systemd, caminhos
    remotos (absolutos, normalizados, sem `.`/`..`), pastas liberadas (recusa `/`, `/etc`, `/root`,
    `/proc`, `/var` inteira etc.) e arquivos de segredo (`.env*`, chaves, `.pem`, `credentials`, `.git/`,
    `.ssh/`, nomes com `secret`/`token`/`password`...).
  - Comando remoto: lista fixa de argumentos, cada um entre aspas simples (o `sshd` sempre entrega o
    comando ao shell do servidor, então tudo vai escapado; testado contra um `sh` de verdade).
  - Impressão digital: `ssh-keyscan -T 10 -p <porta> -t ed25519,ecdsa,rsa -- <host>`; cada linha é
    conferida (tipo conhecido, base64 válido, o tipo dentro do blob bate) e a impressão `SHA256:` é
    calculada no app (igual à do `ssh-keygen -lf`). As chaves vistas ficam pendentes na memória; só
    quando o usuário confirma exatamente aquelas impressões elas vão para o `known_hosts` do app
    (0600, pasta 0700, gravação atômica). Se já havia chave e a do servidor mudou, o teste mostra
    "mudou", confirmar é recusado e o `ssh` recusa a conexão; só um "Esquecer a chave salva" explícito
    (com confirmação) libera um novo teste. Mudar host/porta no cadastro também esquece a chave.
  - Execução com tempo limite (20 s; 30 s para logs), teto de bytes (512 KB; 4 MB para logs; passou,
    mata e marca "cortado"), 30 operações por minuto por servidor, e cancelamento: "Desconectar tudo"
    muda uma geração que mata o que estiver rodando, fecha os ControlMaster (`ssh -O exit`), apaga
    sockets que sobraram e grava a marca `ssh/bloqueado` (vale até o usuário religar, inclusive depois
    de reabrir o app). O código 255 é do `ssh`; os outros, do comando remoto.
  - Saída sempre como dado: sem sequências de escape (CSI, OSC, C1), caracteres de controle e de
    direção de texto; erros traduzidos ("recusou a conexão", "chave mudou", "sem rota", "tempo
    esgotado", "permissão negada", "sudo pediu senha", "sem permissão para o Docker"...) com o detalhe
    técnico separado (o front mostra recolhido), já passado pelo `redact`.
- `servers.rs` (novo): cadastro, operações fixas e comandos do Tauri.
  - Tabelas `servers` e `server_projects` criadas em `db::open` (mesmo padrão `SCHEMA` dos outros
    módulos); remover um projeto tira a associação. Nada de senha ou chave: só o caminho da chave.
    O que está liberado (fontes de log, pastas de log, pasta do projeto, "Docker via sudo") fica na
    coluna `config` (JSON); `ai_allowed` existe e é guardado, mas não é usado nesta etapa.
  - Logs: `docker logs --timestamps --tail N [--since <epoch>] -- <container>` (com `sudo -n` se
    "Docker via sudo"); projeto do compose = `docker ps -a --filter label=com.docker.compose.project=<p>`
    e depois `docker logs` de cada container (no máximo 20; nomes vindos do servidor revalidados),
    juntando por horário; `journalctl --unit=<u> --lines=N --no-pager --quiet --output=short-iso
    [--since=@<epoch>]`; arquivo: `realpath <arquivo> <pasta>` no servidor (sem opções desde as
    "Pastas de log", veja abaixo), confere que o
    destino real continua dentro da pasta liberada e não é segredo, e só então `tail -n N -- <real>`.
    Até 5000 linhas, 4000 caracteres por linha. Filtro de texto aplicado no computador (nunca vai
    ao servidor). `redact` em tudo antes de devolver.
  - Status: `env LC_ALL=C df -P -k`, `cat /proc/meminfo` (equivale ao `free`), `docker ps --format
    '{{json .}}'` (se houver fonte Docker), `systemctl is-active -- <unidades>` (se houver), e
    `git -c safe.directory=<pasta> -C <pasta> rev-parse --verify HEAD`. O hash do servidor só é usado
    se for hex de 40/64; é comparado com o commit local do projeto associado (mesmo, quantos commits
    atrás/à frente, ou "não existe no seu repositório local").
  - Teste de conexão: `id`, com aviso se o usuário for root, estiver no grupo `docker` ou tiver sudo
    geral (`sudo`/`wheel`/`admin`).
  - Auditoria: cada operação vai para o `audit.log` existente (o mesmo do Acesso total, visto em
    "Acesso remoto"): servidor, ambiente, tipo da operação, resultado e tamanho; nunca o conteúdo nem
    o filtro digitado. Também "Desconectar tudo", "Religar", cadastro, edição e remoção.
  - Ao sair do app, os ControlMaster abertos são fechados.
- `remote.rs`: `Remote::audit_server` e `remote::redact` (reaproveitam a auditoria e o `redact` do
  Acesso total). `runner.rs`: `command` passou a `pub(crate)`. `db.rs` e `lib.rs`: registro.

### Front (`src`)
- `servers.ts`: tipos, chamadas, textos e o roteiro de endurecimento (gerado com o usuário e as pastas
  do cadastro): usuário dedicado sem senha e sem sudo geral, fora do grupo `docker`, chave pública com
  `restrict`, grupo `systemd-journal`, regra de sudoers só para `/usr/bin/docker ps *` e
  `/usr/bin/docker logs *` (com o risco explicado: lê os logs de qualquer container; nunca `docker *`,
  `exec`, `inspect` ou `compose *`), ACL de leitura só nas pastas liberadas e no `.git`.
- `Servers.tsx`: área "Servidores" na barra lateral (cartões com nome, `usuario@host:porta`, selo
  PRODUÇÃO vermelho / Homologação âmbar / Teste cinza, bolinha de conexão, "última conexão", último
  erro, projetos associados; Desconectar tudo / Religar) e o assistente de 4 passos: (1) conexão e
  ambiente, (2) testar, ver e confirmar a impressão digital (ou o aviso de chave que mudou) e o login
  com os avisos de grupo, (3) o que liberar + projetos associados + roteiro para copiar, (4) segurança
  e a chave da IA (desligada, com o texto de que só será usada na etapa de investigação). Cada
  "Próximo" salva e mostra o erro de validação ali mesmo; cancelar um cadastro novo apaga o rascunho.
- `OnlinePanel.tsx`: faixa fixa vermelha PRODUÇÃO, cabeçalho do servidor, sub-abas Logs e Status e a
  linha "Banco, Arquivos e Investigar com IA: em breve" (sem botões). Logs com o mesmo visual das
  telas de logs (`.logs`, `parseLine`, `Marked` reaproveitados de `Logs.tsx`): fonte, quantidade,
  horário, filtro local com destaque, "Erros", Ler/Atualizar, Seguir (relê a cada 10 s), Copiar.
  Status em cartões (commit, memória, disco, containers, serviços), cada um com o próprio erro.
  Leitura sob demanda (o app não conecta sozinho ao abrir a aba).
- `App.tsx`: item "Servidores" (com "bloq." quando bloqueado) e a aba "Online" no projeto, que só
  aparece com servidor associado (selo PROD se algum for produção) e independe do compose.
- `Icons.tsx` (`IconServer`, `IconUnplug`), `Logs.tsx` (`Marked` exportado), `styles.css`.

## Como foi verificado (etapa 1)

- `cargo test`: 277 passando (21 novos), 8 ignorados (1 novo).
  - `ssh.rs` (14): host/usuário/porta/chave hostis (`-oProxyCommand=…`, `-o`, espaço, `\n`, `;`, `$(id)`,
    `` `x` ``, `user@host`, `host:22`, `%`, `~`, relativo, `.pub`); container/unidade/compose com `;`,
    `$()`, crase, `|`, espaço, `../`; caminhos com `..`, `.`, relativos, controle; pastas proibidas;
    arquivos de segredo; escape do comando remoto conferido num `sh` real (argumentos chegam
    literais); argumentos do ssh (todas as opções exigidas, `-F` primeiro, `--` antes do host,
    ControlMaster só com pasta segura); `%`/espaço nos caminhos das opções; limpeza de escapes;
    tradução dos erros; impressão digital igual à do `ssh-keygen -lf` (chaves de teste geradas no
    scratchpad) e recusa de linhas forjadas; fluxo novo → confirmar → igual → mudou (recusado) →
    esquecer, com outro servidor no mesmo arquivo intacto e permissões 0600/0700; `exec` com `ssh`
    falso (argv exato, código 255 traduzido, tempo limite, teto de bytes, chave inexistente);
    "Desconectar tudo" interrompendo uma operação em andamento, fechando o socket, bloqueando `exec`
    e `scan` e continuando bloqueado em outra instância até religar; limite por minuto; socket muda
    com o destino.
  - `servers.rs` (7): cadastro e persistência (projeto inexistente ignorado, mudar host esquece a
    impressão digital, remover projeto tira a associação, nenhuma coluna de senha/chave); cadastro
    hostil recusado; parsing de `docker ps`, `df` (com espaço no ponto de montagem), `/proc/meminfo`,
    `systemctl is-active`, `id`, fuso do `journalctl`, hash; logs de cada fonte com um `ssh` falso
    (ordem por horário, escapes removidos, `DB_PASSWORD`/`token` escondidos, filtro que não vai ao
    servidor, `--since`); arquivo com link para fora recusado antes do `tail`; status completo e o
    comando exato do git; status sem rota falhando inteiro com a frase traduzida.
- **Contra um sshd de verdade** (`sshd_de_verdade`, ignorado por padrão): container `nginx:alpine` com
  `openssh-server` instalado, publicado só em `127.0.0.1:22922`, usuário `sheepdesk-ro` sem senha com a
  chave de teste (gerada no scratchpad) e `restrict` no `authorized_keys`. Passou: recusa antes de
  confirmar a chave; keyscan → confirmar → "igual"; `id` sem avisos; ControlMaster aberto e
  reaproveitado (3 autenticações no log do sshd em duas execuções completas do teste); argumento hostil
  (`$(touch …)`, crase, aspas, quebra de linha) chega literal e nada é criado no servidor; `tail` com
  senha escondida e escapes removidos; link para `/etc/shadow` recusado; `docker`/`journalctl`
  ausentes com erro claro; disco, memória e commit (repositório de outro dono, via `safe.directory`);
  "Desconectar tudo" fecha e bloqueia; chave trocada no `known_hosts` → recusado com "A CHAVE DO
  SERVIDOR MUDOU", keyscan diz "mudou" e confirmar é recusado. Container e chaves removidos no fim.
- `npm run build` (tsc + vite) sem erros. Instalador `.deb` gerado.
- Front no Chrome headless com a API do Tauri simulada (capturas lidas): lista de servidores com os três
  selos e estados (conectado, falhou, nunca conectou), assistente nos 4 passos com a faixa PRODUÇÃO,
  erro de validação (`-oProxyCommand=id`), impressão digital nova, login com avisos de grupo docker/
  sudo, roteiro, segurança e IA; aba Online num projeto **sem Docker** (vazio, logs, filtro com
  destaque, status completo); "Desconectar tudo" (faixa de bloqueio, "Religar conexões", "bloq." na
  barra lateral); erros "chave mudou" e "sem rota"; status parcial (sudo pediu senha, permissão
  negada); chave que mudou no assistente; servidor sem fontes e sem impressão digital. Nenhum erro
  no console.

## Limites conhecidos (etapa 1)

- **Windows não foi testado.** O OpenSSH do Windows não tem ControlMaster: lá cada operação abre uma
  conexão nova e a bolinha "conectado" nunca acende (vale "última conexão"). O caminho dos arquivos
  vai entre aspas nas opções; não foi conferido com pasta de usuário com espaço no Windows real.
- Não foi testado contra um servidor real do usuário, com Docker de verdade via `sudo`, nem com
  `journalctl` (o container de teste não tinha nenhum dos dois; o caminho foi testado com `ssh`
  falso). `docker compose` não é chamado: o projeto do compose é lido pelos rótulos dos containers
  (funciona com a regra de sudoers só de `docker ps`/`docker logs`).
- A garantia de "só leitura" depende de o usuário do servidor ser limitado (o app só manda comandos
  fixos, mas é o servidor quem decide o que esse usuário pode). Por isso o aviso de grupo `docker`/sudo
  no teste e o roteiro.
- O caminho da chave não pode ter espaço (decisão de segurança da validação); chaves nesses caminhos
  devem ser carregadas no `ssh-agent`, que é o padrão.
- Ignorar o `~/.ssh/config` é proposital: `ProxyJump`/bastion, `IdentityFile` e apelidos de host de lá
  não valem. Bastion está fora do escopo desta versão.
- Arquivos: `realpath` e `tail` são dois comandos; quem tiver escrita na pasta do servidor poderia
  trocar o arquivo por um link entre os dois (o `tail` lê o caminho já resolvido, então a janela é
  só a de pastas intermediárias). Arquivos não têm filtro por horário. Exigem `realpath` (coreutils
  ou busybox) no servidor; pastas de log exigem também `find` e `stat` (veja "Pastas de log").
- O filtro de segredos (`redact`) é uma rede de segurança, não garantia: formatos desconhecidos passam.
- O bloqueio de "Desconectar tudo" vale para este usuário do sistema no computador (marca na pasta do
  app); quem tem o computador desbloqueado pode religar.
- O limite de 30 operações por minuto é por servidor e por processo do app.

## Pastas de log

Projetos Laravel (e outros) gravam um arquivo por dia (`laravel-2026-12-18.log`) ou `laravel.log`
com rotação. Cadastrar arquivo por arquivo não serve; agora o cadastro pede a **pasta**.

### Como ficou
- Fonte nova `dir` (`LogSource { kind: "dir", value: <pasta>, pattern }`). Cadastrar a pasta **já a
  libera**: o `validate` junta as pastas das fontes `dir` às `log_dirs` (mesma `valid_allowed_dir`:
  caminho normalizado, sem `..`, recusa `/`, `/etc`, `/root`, `/var` inteira, `/srv`, `/home`,
  pastas de segredo...). Padrão de nome opcional por pasta (`laravel-*.log`): só letras, números,
  `.`, `_`, `-`, `*` e `?`, sem começar com `.` nem ter `..`; **nunca vai ao servidor**, o filtro é
  feito no computador.
- Compatibilidade: configurações antigas (fontes `file` + `log_dirs`, sem `pattern`) carregam e
  continuam valendo. Ao editar um servidor antigo, o assistente mostra cada pasta liberada antiga
  como pasta de log (uma lista só); arquivos específicos seguem em "Outras fontes".
- Listagem (`logdirs.rs`), só leitura e sem shell livre: `realpath <pasta>` (o destino real tem de
  continuar liberável: pasta que é link para `/etc` é recusada; link de deploy `current/storage/logs`
  → `shared/...` funciona) e depois, na pasta real:
  `find <real> -mindepth 1 -maxdepth 2 -name '.*' -prune -o -type f ! -path '*<quebra>*' -exec stat -c '%s %Y %n' -- {} +`.
  Ocultos (`.git`, `.env`...) são podados; links não entram (`-type f`); nomes com quebra de linha
  ficam de fora (uma linha da saída é sempre um arquivo). A saída é revalidada aqui: caminho dentro
  da pasta, sem `..`, sem controle, profundidade ≤ 2, `secret_path` (chaves, `.env`, `secrets/`...),
  nome no padrão. Sem padrão: `*.log`, `*.log.N`, `*.txt`, `*.out`; `*.log.gz` aparece como
  "compactado, não lido" (nada é descompactado). Ordenado do mais recente para o mais antigo, no
  máximo 500 arquivos; 20 s e 1 MB de teto.
- Leitura: `server_logs` ganhou `file` (opcional). A cada leitura a pasta é listada de novo; sem
  `file` vale o mais recente não compactado (o log diário que vira à meia-noite é pego sozinho por
  Atualizar/Seguir). Com `file`, o nome tem de estar na listagem feita agora (e passar por
  `valid_relative`: sem `..`, sem controle, sem partes ocultas, ≤ 2 níveis). Depois, o mesmo caminho
  do `file`: `realpath <arquivo> <pasta>` → destino real dentro da pasta (também resolvida e ainda
  liberável) e não segredo → `tail -n N -- <real>`, `redact`, limpeza de escapes, limites, auditoria
  (tipo, pasta, nome do arquivo, linhas e tamanho; nunca o conteúdo), "Desconectar tudo".
- `server_list_dir(id, dir, pattern)`: o "Testar pasta" do cadastro (mesmas regras, auditado).
- `realpath` agora vai **sem opções** (`ssh::realpath_args`): o do busybox (Alpine) não aceita `-e`
  nem `--`, e isso fazia a fonte `file` falhar em servidores Alpine. Sem `--`, só caminhos
  absolutos (começam com `/`) são aceitos, então nunca viram opção.
- Front: passo 3 "O que liberar" com "Pastas de log" (caminho, padrão opcional, dica do Laravel,
  "Testar pasta" que mostra quantos arquivos achou e os 3 mais recentes, ou o erro) e "Outras
  fontes". Roteiro: ACL `setfacl -R -m` **e** `setfacl -R -d -m` (padrão para os arquivos novos do
  dia) em cada pasta. Online > Logs: ao escolher uma pasta aparece o seletor de arquivo ("Mais
  recente: laravel-2026-12-18.log" e cada arquivo com tamanho e "há 3 h"; `.gz` desabilitado); o
  rodapé mostra o arquivo lido. Pasta vazia, pasta não encontrada e sem permissão têm mensagens
  próprias.
- Não fiz "últimas N linhas de vários arquivos juntos": a linha do Laravel não tem horário ISO
  (`[2026-12-18 08:00:00]`), então a mescla por horário do compose não serve sem um parser novo.
  Ficou só o seletor de arquivo.

### Como foi verificado
- `cargo test`: 287 passando (10 novos), 9 ignorados (1 novo). `logdirs.rs` (5): padrão validado e
  glob local (sem explosão), nomes padrão de log, listagem como dado (ordem, `.gz`, `.env`, chave,
  oculto, profundidade 3, `..`, fora da pasta, prefixo parecido `logsX`, controle, linhas lixo,
  nomes com espaço/`;`/`$()`/crase/`-o`), teto de 500, comando exato. `servers.rs` (4): com `ssh`
  falso que desfaz as aspas como o shell do servidor: argv exato do `realpath`, `find` e `tail`,
  mais recente por padrão, troca de dia, subpasta, nome hostil chegando literal, pedidos recusados
  antes do `tail` (`../../.env`, `.env`, chave, `/etc/passwd`, fundo demais, fora da lista, `\n`,
  `.gz`), link para fora recusado, padrão que não vai ao servidor; pasta vazia, sem permissão,
  sumida, link para `/etc` e pastas amplas que nem chegam ao servidor; cadastro (a pasta libera o
  arquivo, padrão validado, teto de 20 pastas); configuração antiga com `file` carregada e salva de
  novo. `ssh.rs` (1): `realpath_args`.
- **sshd de verdade** (`sshd_pastas_de_verdade`, ignorado por padrão): `nginx:alpine` + `openssh-server`
  só em `127.0.0.1:22922`, chave de teste no scratchpad, `find`/`stat`/`realpath` do **busybox
  1.37**. Passou: lista na ordem certa (sem `.env`, chave, `.git`, nome com quebra de linha, link
  para `/etc/shadow`, nível 3), aviso de subpasta sem permissão, mais recente lido com senha
  escondida e escapes removidos, troca de dia, nome hostil `nome com espaço; $(touch pwned) -o.log`
  lido literal e nada criado no servidor, link para fora recusado pelo `realpath`, padrão, pasta que
  é link, vazia, sem permissão, inexistente, link para `/etc`, 600 arquivos → 500 mais recentes,
  "Desconectar tudo". O `sshd_de_verdade` da etapa 1 também passou com o `realpath` sem opções.
  Container e chave removidos no fim. Foi assim que apareceram as duas incompatibilidades do
  busybox (`realpath -e --` e `-exec ... +` dentro de parênteses no `find`), já corrigidas.
- `npm run build` sem erros; instalador `.deb` gerado. Capturas no Chrome headless com a API
  simulada (lidas): cadastro com pastas e padrão, pasta testada (6 arquivos, 3 mais recentes),
  teste com erro de permissão e com pasta vazia, Online > Logs com o mais recente e com outro dia
  (lista com tamanhos, "há 10 h", `.gz` desabilitado), pasta vazia e pasta não encontrada. Nenhum
  erro no console.

### Limites
- Precisa de `find` com `-mindepth`/`-maxdepth`/`-prune`/`-exec {} +` e `stat -c` (GNU ou busybox).
  Servidores BSD/macOS (`stat -f`) não funcionam.
- Profundidade fixa de 2 (a pasta e uma subpasta); até 500 arquivos; nomes com quebra de linha não
  aparecem. Links simbólicos dentro da pasta não são listados (nem os que apontam para dentro).
- Entre listar e ler há uma janela: um arquivo trocado por link nesse meio é pego pelo `realpath`
  (recusado se apontar para fora), mas a janela das pastas intermediárias da etapa 1 continua.
- Arquivos `.gz` não são lidos. Sem filtro por horário em arquivos. Sem mescla de vários arquivos.
- A ACL padrão (`-d`) só vale para arquivos criados depois; se o Laravel criar o log com outro
  dono e máscara restritiva, confira com `sudo -u sheepdesk-ro ls` como o roteiro indica.
