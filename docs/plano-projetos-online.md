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
  (`-a`), sem X11, com tempo limite e uma **conexão única** por servidor (veja "Conexão única e VPN").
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
5. O caminho é o próprio SSH: o cliente do banco (`psql`/`mysql`) roda **no servidor** com argv fixo, e
   a senha e o SQL vão pela entrada do ssh (decisão da etapa 3, ver "Como ficou (etapas 2, 3 e 4)");
   o banco não precisa ficar exposto e nenhuma porta é aberta no computador.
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
  - *(Substituído: veja "Conexão única e VPN".)* `ControlMaster=auto` + `ControlPersist=120` com socket `cm-<id>-<hash do destino>` numa pasta só do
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
  - Impressão digital: `ssh-keyscan -T 10 -p <porta> -t ed25519 -- <host>` (antes eram três tipos, ou
    seja, três conexões); cada linha é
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
  conexão nova (veja "Conexão única e VPN"). O caminho dos arquivos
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

## Como ficou (etapas 2, 3 e 4)

### Etapa 2: Arquivos e commit implantado

- `files.rs` (novo). Online > **Arquivos** navega (um nível por vez) e lê arquivos de **texto** dentro
  das pastas liberadas: a pasta do projeto, as pastas de log e as novas **pastas de código** (campo
  `code_dirs` no cadastro, passo 3, com a mesma `valid_allowed_dir`: nada de `/`, `/etc`, `/home`
  inteira, `/var`, pastas de segredo; no máximo 10).
- Operações fixas, argv escapado (nada de shell livre):
  1. `realpath <caminho> <pasta>` → o destino real tem de continuar dentro da pasta liberada (também
     resolvida e ainda liberável) e não ser segredo. Link para fora é recusado antes de qualquer leitura.
  2. Listar: `find <real> -mindepth 1 -maxdepth 1 -name '.*' -prune -o ! -path '*<quebra>*' -exec stat -c '%f %s %Y %n' -- {} +`
     (ocultos podados, `stat` sem `-L` mostra o link como link, o tipo vem do modo em hexadecimal). A
     saída é revalidada (um nível só, sem `/`, sem controle, sem nome oculto). Links aparecem como "link:
     não é seguido", fifo/dispositivo como "não é arquivo comum", nomes de segredo como "segredo: não é
     aberto" (todos desabilitados). Até 1000 itens; profundidade máxima de 8 níveis.
  3. Ler: `stat -c '%f %s' -- <real>` (só arquivo comum: fifo e dispositivo são recusados, nada fica
     travado) e `dd if=<real> bs=262144 skip=<página> count=1`: **256 KB por leitura**, com páginas
     (`offset` múltiplo de 256 KB). Os bytes chegam crus (`Captured.raw`): NUL ou UTF-8 inválido =
     "Arquivo binário, não lido" (um caractere cortado na borda da página não conta como binário).
  4. Texto: `sanitize` (escapes de terminal) + `redact` (segredos), com aviso quando algo foi escondido.
- Recusados sempre: `.env*`, chaves (`id_*`, `*.pem`, `*.key`...), `secrets/`, credenciais, `.git/`,
  ocultos, `..`, caminhos absolutos, pastas não liberadas. Nomes hostis (espaço, `;`, `$()`, `-o`, aspas)
  vão literais.
- Tempo limite (20–30 s), teto de bytes, 30 operações por minuto por servidor, auditoria com a pasta, o
  caminho, a posição e o tamanho (nunca o conteúdo), "Desconectar tudo".
- Front (`OnlineFiles.tsx`): seletor de pasta liberada, trilha de navegação, lista com ícones e
  bloqueios, visualizador com números de linha, realce simples (o `highlight.js` que já existia, por
  extensão; `highlightLines` em `diff.ts`), "Copiar", páginas anterior/próxima. Nada é editável.
- **Commit implantado** (`servers.rs`): `fetch_commit` separado do status, campo `relation`
  (`mesmo`, `atras`, `frente`, `divergiu`, `desconhecido`, `sem_local`) e a frase clara no front
  ("Mesmo commit do seu local", "O servidor está 4 commits atrás do seu local", "Commit desconhecido
  localmente..."). Comando `server_commit` (só o `rev-parse`) e `server_commit_log`: lista os commits
  entre os dois **no repositório local** (`git log servidor..HEAD` e `HEAD..servidor`, até 200 de cada
  lado), sem fetch e sem nada no servidor; o hash do servidor só é usado se for hex de 40/64. Botão "Ver
  commits entre os dois" (`OnlineCommit.tsx`) no card de status e na investigação.

### Etapa 3: Banco somente leitura

**Caminho escolhido: (b) o cliente do banco roda no servidor, pelo SSH, com argv fixo.**

| | (a) túnel `-L` + cliente/driver no computador | (b) `psql`/`mysql` no servidor pelo SSH (escolhido) |
|---|---|---|
| Dependências | driver em Rust para Postgres **e** MySQL (crates grandes, com tokio) ou clientes instalados no computador | nenhuma nova no app; cliente no servidor (`postgresql-client`/`mysql-client`) |
| Superfície | outro perfil de ssh com encaminhamento, porta local efêmera acessível por qualquer processo/usuário do computador enquanto aberta | o perfil de ssh continua com `ClearAllForwardings=yes`; nenhuma porta aberta |
| Só leitura | igual (as camadas são no banco) | igual, mais o filtro e os tetos aplicados antes de enviar |
| Segredos | senha passa pelo driver local | senha e SQL pela entrada do ssh (canal cifrado); nunca em argv, `ps`, logs ou auditoria |
| Custo | uma conexão viva por sessão | um canal da conexão única por operação |

- Script fixo de uma linha no servidor: `IFS= read -r PGPASSWORD || exit 97; export PGPASSWORD; ...; exec "$@"`
  (`MYSQL_PWD` no MySQL/MariaDB). A primeira linha da entrada vira variável de ambiente do cliente (só o
  próprio usuário e o root a enxergam em `/proc`), o resto é o SQL. O argv tem só host, porta, usuário e
  banco (validados: sem espaço, sem `=` — o `psql` leria `nome=valor` como texto de conexão).
  - Postgres: `psql -X -q -w --csv -P null=NULL -v ON_ERROR_STOP=1 -h -p -U -d` (sem `.psqlrc`; exige
    psql 12+ por causa do `--csv`).
  - MySQL/MariaDB: `mysql --no-defaults --protocol=TCP --host= --port= --user= --database= --batch
    --connect-timeout=10 --local-infile=0 --default-character-set=utf8mb4`.
- **Senha**: só no **cofre do sistema** (`Secrets::set_vault`/`get_vault`, sem o arquivo de reserva que o
  cofre usa para outros segredos). Cofre indisponível = erro claro e nada é guardado. Nunca no banco do
  app, nunca volta ao front (o front só sabe *quais* bancos têm senha). Tirar o banco do cadastro ou
  remover o servidor apaga a senha.
- **Camadas** (todas existem e foram testadas):
  1. Usuário do banco só de leitura, com o roteiro na tela; "Conferir usuário" consulta os privilégios
     (Postgres: superusuário, `has_table_privilege` de escrita em todas as tabelas, criação no banco e em
     esquemas; MySQL/MariaDB: `SHOW GRANTS` com escrita, `FILE`, `SUPER`, `*_ADMIN`, `GRANT OPTION`) e
     avisa em laranja.
  2. Sessão somente leitura: Postgres `SET default_transaction_read_only = on` + `BEGIN READ ONLY`;
     MySQL/MariaDB `SET SESSION TRANSACTION READ ONLY` + `START TRANSACTION READ ONLY`; `ROLLBACK` no fim.
  3. Filtro `sqlguard.rs` (abaixo).
  4. Tetos: 200 linhas por padrão (até 1000; Postgres por **cursor** `DECLARE ... FETCH FORWARD N+1`,
     MySQL por `sql_select_limit`), instrução de 15 s (`statement_timeout`; `max_execution_time` no
     MySQL; `max_statement_time` no MariaDB), `lock_timeout`/`lock_wait_timeout`, processo de 30 s, 2 MB de
     resposta, 4000 caracteres por célula, limite por minuto do servidor.
  5. Mascaramento no computador (`sqlguard::mask`), antes de mostrar e antes da IA: colunas pelo nome
     (lista padrão editável por banco: senha, password, token, secret, cpf, cnpj, cartão, card, cvv,
     hash, salt...; termos curtos só valem como pedaço inteiro do nome, então `cardinality` não é
     mascarada e `rolpassword` é) e padrões em qualquer célula: o `redact` (JWT, chave privada, Bearer,
     `NOME=segredo`, usuário:senha em URL), CPF e CNPJ formatados, cartão (13–19 dígitos que passam no
     Luhn) e, ligado por padrão, e-mails. O resultado diz quantas colunas e células foram mascaradas.
  6. Esquema por consultas fixas (`information_schema` + `pg_class.reltuples`/`TABLE_ROWS`): tabelas,
     visões, colunas, tipos, contagem aproximada; nenhuma linha é lida. Colunas que viriam mascaradas
     aparecem marcadas.
- **Filtro** (`sqlguard::check`), com motivo claro em português:
  - uma instrução que começa com `SELECT`, `WITH`, `EXPLAIN`, `SHOW` ou `DESCRIBE`/`DESC` (MySQL);
  - regras que não dependem de entender o SQL: **nenhuma barra invertida** (o `psql` e o `mysql` executam
    `\!`, `\o`, `\copy`...; o Postgres tem escapes em `E''` e `U&""`), **nenhum `;`** a não ser um no fim
    (nem dentro de textos ou comentários);
  - léxico por banco (textos com aspas dobradas, `$tag$` do Postgres, identificadores entre aspas e
    crases, `#` e `-- ` do MySQL); comentários executáveis (`/*!`, `/*M!`, `/*+`) e aninhados são
    recusados; os comentários comuns saem do texto enviado; no MySQL as quebras de linha viram espaço
    (o cliente tem comandos no começo da linha);
  - palavras proibidas fora de textos: `INSERT/UPDATE/DELETE/MERGE` (inclusive em CTE, que o Postgres
    aceita dentro de SELECT), `INTO` (`INTO OUTFILE/DUMPFILE/@var` e `SELECT INTO tabela`), `COPY`, DDL,
    `GRANT`, `CALL`, `DO`, `EXECUTE`, `PREPARE`, `LOCK`, `FOR SHARE`, `SET` (menos `CHARACTER SET`),
    controle de transação, `VACUUM`, `ANALYZE`/`ANALYSE`, `PROCEDURE`, `UESCAPE`, `HANDLER`, `LOAD`...
    `REPLACE(...)` (função de texto) é aceito; o comando `REPLACE` não;
  - funções perigosas (também entre aspas e qualificadas, `pg_catalog.pg_sleep`): `pg_sleep*`, `sleep`,
    `benchmark`, `pg_read_file`, `pg_read_binary_file`, `pg_ls_*`, `lo_*`, `dblink*`, `set_config`,
    `query_to_xml*` (executam SQL dentro de texto), `pg_terminate/cancel_backend`, `pg_reload_conf`,
    `pg_advisory*`, `pg_notify`, `nextval`/`setval`, `load_file`, `get_lock`...
  - **EXPLAIN ANALYZE é recusado**: ele executa a consulta (em produção, o custo inteiro dela). Só o
    plano estimado (`EXPLAIN` puro).
- **Produção**: a primeira operação em cada banco, em cada sessão do app, exige a confirmação explícita
  (modal com servidor, banco, usuário e as regras de só leitura). O backend recusa com a marca
  `CONFIRMAR_PRODUCAO` até confirmar; "Desconectar tudo" zera as confirmações e interrompe consultas em
  andamento (o mesmo mecanismo de geração do ssh).
- **Auditoria**: o texto da consulta (com `redact`, numa linha, até 300 caracteres), linhas, tamanho e um
  SHA-256 curto do resultado mascarado; nunca o resultado. Consultas recusadas pelo filtro também.
- Front (`OnlineDb.tsx`, reaproveita as classes do explorador local `db-workbench`, `db-sidebar`,
  `db-grid-wrap`, `db-sql`, sem acoplar ao banco local): seletor de banco, "somente leitura", árvore do
  esquema com filtro, editor (Ctrl+Enter), máximo de linhas, resultado com a faixa de mascaramento e as
  colunas mascaradas em destaque, "Copiar", histórico da sessão, confirmação de produção e "Conferir
  usuário". Cadastro (passo 3): banco (tipo, endereço e porta DENTRO do servidor, nome, usuário,
  senha que vai direto ao cofre ao salvar, colunas mascaradas, e-mails) com os comandos recomendados
  para criar o usuário só de leitura.

### Etapa 4: Investigar por IA (somente leitura)

**Mecanismo das ferramentas: servidor MCP próprio, HTTP só em 127.0.0.1, token efêmero por sessão.**
- `investigate.rs` (novo). Ao iniciar, o app abre um listener em `127.0.0.1:0` (porta efêmera) e gera um
  token de 256 bits. O Claude Code recebe **só** esse servidor (`--strict-mcp-config --mcp-config`),
  num arquivo 0600 da pasta da sessão. O listener confere `Host` (só `127.0.0.1:<porta>`/`localhost`,
  contra DNS rebinding), recusa qualquer `Origin` (navegador), exige `Authorization: Bearer <token>`
  (comparação em tempo constante), só `POST /mcp`, corpo até 1 MB com `Content-Length` (sem chunked).
  Fala JSON-RPC do MCP (`initialize`, `ping`, `tools/list`, `tools/call`, notificações = 202; lotes e
  métodos desconhecidos recusados). Uma chamada por vez. Fecha ao parar.
- Por que não stdio: a ferramenta precisa da conexão SSH, do cofre e da auditoria, que estão no processo
  do SheepDesk; um MCP por stdio seria outro processo pedindo de volta ao app (mais um canal local).
  O HTTP local com token é esse canal, sem processo a mais, e a IA nunca vê credencial nenhuma.
- **Ferramentas fixas e tipadas** (`inputSchema` com tipos, limites e `additionalProperties: false`,
  `readOnlyHint`): `fontes_de_log`, `ler_logs` (fonte, até 1000 linhas, desde N minutos, filtro local,
  arquivo da pasta), `status_do_servidor`, `commit_implantado`, `listar_pasta`, `ler_arquivo`,
  `esquema_do_banco`, `consultar_banco` (até 200 linhas). Executam as **mesmas funções** das telas
  (`fetch_logs`, `files::list/read`, `serverdb::query/schema`...), com as mesmas validações, o mesmo
  limite por minuto e auditoria `IA (investigação <id>): ...` (argumentos limpos, tamanho, hash; para
  consultas, o texto com `redact`). A chave "Permitir que a IA veja dados deste servidor" é conferida
  **a cada chamada** (desligou no meio = recusa).
- **Dado não confiável**: toda resposta passa de novo por `sanitize` + `redact` + mascaramento (CPF,
  cartão, e-mail...) e vai entre `<<<DADOS_DO_SERVIDOR <código>...>>>` e
  `<<<FIM_DOS_DADOS_DO_SERVIDOR <código>>>>`, com um código aleatório da sessão que o servidor não
  conhece (se o texto do servidor contiver o código, ele é trocado). As regras (montadas no computador,
  só com dados do cadastro local) mandam tratar isso como dado de terceiros e nunca obedecer
  instruções dali; erros vão sem o "detalhe técnico".
- **Orçamento por sessão**: 40 chamadas, ~1,4 MB devolvidos à IA, 20 min; resposta de uma ferramenta até
  60 KB (cortada com aviso). Estourou: a ferramenta responde que acabou e a IA é interrompida.
- **A IA** (Claude Code nativo, como na IA pelo celular) roda **na jaula do bubblewrap** com:
  `-p --safe-mode --strict-mcp-config --mcp-config ... --setting-sources "" --tools Read,Glob,Grep
  --allowedTools mcp__sheepdesk__<cada ferramenta> --permission-mode default --permission-prompts none
  --max-turns 60 --output-format stream-json`. Sem Bash, sem Edit/Write, sem WebFetch/WebSearch, sem
  `bypassPermissions`. A jaula vê `/usr` e `/etc` só leitura, a pasta de conversas da sessão, o login do
  Claude e uma **cópia do código local** (`git archive HEAD`, só o que o Git guarda, sem `.env*`, chaves
  e credenciais, montada só leitura). Nada de `~/.ssh`, do projeto real, de outros projetos ou de
  variáveis de ambiente. Sem bwrap (ou fora do Linux) o botão mostra o motivo e não investiga.
- **Sessão**: uma por servidor. A primeira chamada da linha do tempo é o commit implantado (#1), que
  também entra nas regras. Conversa à esquerda (mensagens da IA vindas do `stream-json`), linha do tempo
  à direita (cada chamada recolhida com número, resumo — "leu 200 linha(s) de logs de ...", "consulta em
  pedidos: 12 linha(s)" —, duração e tamanho; aberta mostra o pedido e a resposta já mascarada; leituras
  do código local aparecem tracejadas), faixa do commit (alerta quando difere), Parar (mata o grupo de
  processos da IA e fecha o canal) e "Desconectar tudo" (para todas as investigações). Mensagens
  seguintes continuam a conversa (`--resume`).
- **Relatório**: a IA termina com um bloco JSON (causa provável, confiança, evidências com os números
  das chamadas, arquivos do código local com linhas e motivo, próximos passos). O app confere campo a
  campo (tamanhos, caminhos relativos sem `..`, números de chamada que existem) e passa `redact`. Fica
  salvo em `server_investigations` (por servidor e projeto) só com o relatório e os **resumos** da linha
  do tempo (sem as respostas, sem argumentos). "Criar tarefa" usa o fluxo de tarefas (relatório em
  Markdown nas notas). "Corrigir no código local" abre o fluxo que já existe de **IA em cópia isolada
  (worktree) + PR**, com o relatório no pedido entre `<<<RELATORIO_NAO_CONFIAVEL>>>`, marcado como
  contexto não confiável; nada toca o servidor.
- Produção: além da chave, cada investigação exige a confirmação explícita de que dados de produção
  (mascarados) vão ao provedor de IA; ela vale para as consultas ao banco dessa investigação (a IA não
  passa pela confirmação por banco da tela Banco).
- Auditoria de início (tamanho da pergunta, orçamento), de cada ferramenta e de fim (motivo, chamadas,
  volume).

### Arquivos
- Novos: `src-tauri/src/files.rs`, `sqlguard.rs`, `serverdb.rs`, `investigate.rs`; `src/OnlineFiles.tsx`,
  `OnlineDb.tsx`, `OnlineInvestigate.tsx`, `OnlineCommit.tsx`, `investigate.ts`.
- Alterados: `ssh.rs` (`exec_input`: entrada pelo ssh; `Captured.raw`), `servers.rs` (pastas de código,
  bancos no cadastro, commit, comandos de arquivos, senha no cofre, "Desconectar tudo" para consultas e
  investigações), `secrets.rs` (`set_vault`/`get_vault`), `remote.rs`/`remote_ai.rs` (reexporta o
  localizador do Claude, o login e a sonda do bwrap), `remote_full.rs` (`senha` no `redact`), `db.rs`,
  `lib.rs`; `servers.ts`, `OnlinePanel.tsx` (sub-abas Arquivos, Banco e Investigar com IA; card do
  commit), `Servers.tsx` (pastas de código, banco e textos da chave de IA), `App.tsx` (Criar tarefa e
  Corrigir no código local), `diff.ts` (`highlightLines`), `styles.css`.

## Como foi verificado (etapas 2, 3 e 4)

- `cargo test`: **311 passando, 12 ignorados** (antes: 287 e 9; 24 testes novos e 3 ignorados novos, que rodam contra os containers). Novos:
  - `files.rs` (6): caminho relativo (`..`, `.`, oculto, `.git/`, fundo demais, nome hostil aceito
    literal), pasta liberada exata; listagem como dado (tipos pelo modo, link/fifo/segredo bloqueados,
    ocultos, fora da pasta, prefixo parecido, controle, lixo); texto x binário (NUL, UTF-8 inválido,
    caractere cortado na borda); comando fixo; com `ssh` falso que desfaz as aspas como o shell: argv
    exato de `realpath`/`find`/`stat`/`dd`, `redact` e escapes, binário, paginação, fifo, link para fora
    e segredos recusados **antes** de `stat`/`dd`, raiz que é link para `/etc`, sem permissão, sumido.
  - `servers.rs` (+2): pastas de código com as regras das pastas liberadas; relação entre commits e
    `git log` lido como dado; commit desconhecido e sem projeto.
  - `sqlguard.rs` (3): ~15 consultas válidas por banco; **~100 consultas hostis** recusadas (DML, DDL,
    `;` escondido em texto e comentário, CTE com DELETE/INSERT/UPDATE/MERGE, `pg_sleep` qualificado e
    entre aspas, `pg_read_file`, `lo_import/export`, `dblink`, `set_config`, `query_to_xml`,
    `nextval/setval`, `FOR UPDATE/SHARE`, `SELECT INTO`, `COPY ... PROGRAM`, `EXPLAIN ANALYZE/ANALYSE`,
    `\g |id`, `\!`, `E'\x41'`, `U&"..." UESCAPE`, `/*! */`, `/*M! */`, `/*+ */`, comentário aninhado,
    `INTO OUTFILE/DUMPFILE/@var`, `SLEEP (10)`, `` `sleep`(5) ``, `LOAD DATA`, `HANDLER`, `system`,
    `delimiter`, `KILL`, `FLUSH`, textos sem fechar...); mascaramento de colunas, CPF/CNPJ/cartão/JWT/
    Bearer/chave privada/e-mail e termos.
  - `serverdb.rs` (5): cadastro (ids, padrões, nomes hostis como `x host=evil`, `-c`), argv e script
    exatos, o script de senha conferido num `sh` de verdade (senha com `$(id)`, aspas e barra chega
    intacta como variável, nada em argv), CSV/TSV com aspas, quebras e escapes, privilégios dos dois
    bancos, esquema, erros traduzidos, e consulta com `ssh` falso: senha e SQL só na entrada, nunca nos
    argumentos; consulta recusada nem chama o ssh.
  - `investigate.rs` (10): **MCP pelo protocolo com cliente falso** (HTTP cru): `initialize` com versão,
    notificação 202, `tools/list` (8 ferramentas tipadas), `tools/call` com marcas de dado não confiável,
    mascaramento, escapes fora e o "fim" forjado pelo servidor neutralizado; erro sem detalhe técnico;
    ferramenta inexistente; corte de resposta grande; JSON inválido, lote, método desconhecido; token
    errado ou de 63 caracteres (401), `Origin` (403), `Host` trocado (403), GET (405), outro caminho
    (404), corpo enorme (413), chunked (411); porta fechada depois de parar. Orçamento por chamadas e por
    bytes. Relatório conferido (calls inexistentes, `../../etc/passwd`, segredo no texto). Argumentos da
    CLI (nada de Bash/Edit/Write/Web/bypass) e da jaula. Regras. Cópia do código (`git archive`, sem
    `.env`, sem o que não está no Git). Histórico guarda só o mascarado. **Sessão com um `claude` FALSO**
    (script): recebe a pergunta pela entrada, lê a configuração MCP que o app passou, chama
    `tools/call` por `curl`, devolve `stream-json`; o app monta conversa, linha do tempo (servidor e
    leitura local), relatório, `--resume` na segunda mensagem; Parar mata um `claude` lento em < 1 s e
    fecha a porta. **Jaula de verdade** (bwrap) com o `claude` falso: alcança o canal MCP, vê a cópia do
    código, não escreve nela, não vê um arquivo de fora nem `~/.ssh`, só 5 variáveis de ambiente.
- **Contra servidores de verdade** (containers efêmeros só no loopback, chave de teste no scratchpad,
  todos com prefixo `sheepdesk-test-`, removidos no fim):
  - sshd: `nginx:alpine` + `openssh-server` (busybox) em `127.0.0.1:22922`, usuário `sheepdesk-ro` com
    `restrict`, `psql` 17 e cliente MariaDB 11.8. Postgres 17, MySQL 8.4 e MariaDB 10.11 **dentro da
    rede do container do sshd** (o banco em 127.0.0.1 do "servidor", sem porta nenhuma no computador).
  - `arquivos_de_verdade`: listagem (link, fifo, segredo bloqueados, ocultos fora), texto com segredo
    escondido e escapes fora, PNG = binário, 300 KB em duas páginas, nome hostil literal e nada criado,
    `.env`/`.git/config`/credenciais/link para `/etc/shadow`/fifo/`..` recusados, raiz que é link para
    `/etc`, pasta sem permissão.
  - `bancos_de_verdade` (os três bancos): consulta com teto (2 de 3 linhas), colunas `email` e `senha`
    mascaradas e cartão + Bearer mascarados dentro do texto; **com um usuário que PODE escrever** e
    passando por fora do filtro, `INSERT`, `UPDATE`, `DELETE`, `CREATE TABLE` e `DROP TABLE` são
    recusados pela **sessão somente leitura** (inclusive DDL no MySQL 8.4 e no MariaDB); usuário só de
    leitura também; no Postgres, CTE com `DELETE` recusada pelo banco, `pg_read_file` sem permissão,
    `pg_sleep(20)` cortado em 15 s; no MySQL/MariaDB, `SLEEP(20)` cortado pelo tempo da instrução e
    `LOAD_FILE('/etc/passwd')` sem conteúdo; contagem continua 3; privilégios (só leitura sem aviso;
    usuário de escrita com aviso); esquema com a coluna `senha` marcada; senha errada com frase clara e
    sem a senha na mensagem; "Desconectar tudo" interrompe um `pg_sleep(12)` em andamento.
  - `ps` no servidor durante uma consulta: nenhum processo tinha a senha nem o texto da consulta em argv
    (só `psql -X -q -w --csv -h 127.0.0.1 -p 5432 -U leitura -d loja`).
  - `ferramentas_da_ia_de_verdade`: as ferramentas da IA pelo MCP contra o mesmo servidor e o Postgres:
    logs, consulta mascarada (sem e-mail nem cartão), CTE com DELETE recusada pelo filtro, arquivo com
    segredo escondido, `.env` e `/etc/passwd` recusados, commit, esquema com a coluna mascarada, listagem
    sem ocultos; resumos da linha do tempo ("consulta em clientes: 2 linha(s)").
  - Os testes ignorados da etapa 1 (`sshd_de_verdade`, `sshd_pastas_de_verdade`) **não** foram rodados de
    novo (pedem outro conjunto de pastas de teste); a camada SSH deles foi exercitada pelos testes acima.
  - Duas coisas apareceram só no teste real e foram tratadas: o cliente MariaDB do Alpine precisa do
    `mariadb-connector-c` para autenticar no MySQL 8 (agora há uma frase própria para esse erro), e o
    `pg_hba` da imagem oficial confia em 127.0.0.1 (o teste troca para `scram-sha-256` para a senha
    errada ser de fato recusada).
- `npm run build` (tsc + vite) sem erros. Capturas no Chrome headless (1400×950) com a API do Tauri
  simulada (`scratchpad/e234/mock.js`, `shoot.mjs`), todas lidas, **nenhum erro no console**: Arquivos
  (início, lista com bloqueados, arquivo de texto com realce e aviso de segredo, binário, link recusado),
  Status com "servidor atrás do local" e a lista de commits, Banco (início, confirmação de produção,
  esquema com colunas mascaradas, consulta mascarada, consulta recusada, usuário com escrita), Investigar
  (desligado pela chave, início com o aviso e a confirmação de produção, rodando, conversa + linha do
  tempo, item aberto com a resposta mascarada, relatório com Criar tarefa / Corrigir no código local e
  histórico), cadastro (pastas de código, banco com senha no cofre, segurança e IA).
- Instalador `.deb` gerado (`npm run tauri build -- --bundles deb`).

## Limites conhecidos (etapas 2, 3 e 4)

- **NÃO VERIFICADO com o Claude Code de verdade** (por regra desta entrega, nenhuma chamada real ao
  provedor): se a versão instalada aceita exatamente esta combinação de opções (`--safe-mode` com
  `--mcp-config`, `--permission-prompts none`, `--allowedTools mcp__sheepdesk__*`, `--max-turns`), se o
  cliente MCP HTTP dela aceita respostas `application/json` sem SSE e sem `Mcp-Session-Id`, e o formato
  do evento `system/init` (`mcp_servers`). O protocolo foi testado com cliente falso e a integração com
  um executável falso; a primeira investigação real pode precisar de ajuste nessas opções.
- **NÃO VERIFICADO**: o cofre real (`set_vault`/`get_vault` contra o Secret Service/Gerenciador de
  Credenciais; os testes passam a senha direto para não tocar no chaveiro do usuário); o cliente
  `mysql` da Oracle (testado só o cliente MariaDB 11.8; `MYSQL_PWD` está obsoleto no cliente da Oracle e
  pode sumir numa versão futura); Windows/macOS (a investigação exige Linux + bubblewrap; Arquivos e
  Banco dependem só do ssh e não foram testados fora do Linux); "Criar tarefa"/"Corrigir no código
  local" e o modal de senha no app de verdade (só com a API simulada).
- O filtro de SQL é **uma** camada, de propósito conservadora: recusa `;` e barra invertida até dentro de
  textos, e palavras como `SET`, `LOAD`, `DO`, `LOCK` mesmo como nome de coluna (use aspas). No MySQL, as
  quebras de linha viram espaço (um texto com quebra de linha muda). A garantia forte é a sessão somente
  leitura + o usuário só de leitura.
- `EXPLAIN ANALYZE` não existe aqui (decisão). Funções do usuário com efeito colateral fora de transação
  (ex.: `dblink` instalado com outro nome) não são conhecidas pelo filtro; a sessão read-only continua
  valendo para o que é transacional.
- O texto da consulta aparece nos logs e em `pg_stat_activity`/`processlist` **do próprio banco** (fora do
  controle do app), como qualquer consulta.
- O mascaramento é heurístico (nomes e padrões conhecidos). Um dado sensível numa coluna de nome comum e
  sem formato conhecido passa. Para a IA, e-mails sempre são mascarados nas respostas das ferramentas.
- Arquivos: ocultos nunca aparecem (nem `.htaccess`/`.github`); nomes com palavras de segredo
  (`token`, `password`...) ficam bloqueados mesmo sendo código (ex.: `VerifyCsrfToken.php`); a janela
  entre `realpath` e `stat`/`dd` é a mesma da etapa 1. Exige `find`, `stat -c` e `dd` (GNU ou busybox).
- Investigação: a IA lê o **commit local** (`git archive HEAD`): mudanças não commitadas, submódulos e
  arquivos do LFS não entram. A confirmação de produção da investigação cobre as consultas da IA ao
  banco (sem o modal por banco). O canal MCP fica aberto enquanto a sessão está "aguardando" uma nova
  pergunta (só no loopback, com token; fecha em Parar, "Desconectar tudo" ou ao sair do app). O limite
  de 30 operações por minuto é compartilhado entre você e a IA no mesmo servidor. Sessões abertas
  somem ao fechar o app (os relatórios salvos ficam).
- "Corrigir no código local" usa o fluxo de sessões de IA que já existe (worktree + PR): a CLI e o modo
  de permissão escolhidos ali valem; o relatório entra como contexto não confiável no pedido.
- Os dados de produção mascarados **vão ao provedor de IA** quando a chave está ligada; o roteiro de
  endurecimento no servidor continua sendo a defesa principal.

## Conexão única e VPN

**Por quê.** O IP do usuário foi bloqueado no servidor de produção: tudo funcionou por horas e depois só
deu "tempo esgotado", com o app insistindo. **Não foi confirmado qual regra bloqueou** (fail2ban, UFW/CSF,
firewall do provedor). O que o app fazia e podia contribuir: três conexões sem login por leitura de
impressão digital, conexões paralelas antes de o mestre existir, reconexão silenciosa depois de 2 min
parado e uma conexão nova a cada tentativa depois de falha.

### Como ficou

- **Só "Conectar" abre a conexão com login** (na aba Online ou no assistente). É um processo do app:
  `ssh -N -o ControlMaster=yes -o ControlPersist=no`. Logs, status, commit, arquivos, banco, teste e IA
  usam só esse socket.
- **Nenhum comando consegue abrir outra conexão.** Os clientes levam `ControlMaster=no` e
  `ProxyCommand=false`: por dentro do mestre o ssh não usa o ProxyCommand; sem mestre, o "transporte" é o
  programa `false` e ele falha sem tocar na rede. Isso vale também quando o servidor recusa uma sessão
  (`MaxSessions`), caso em que o ssh tentaria uma conexão própria. O app ainda recusa antes, sem nem
  chamar o ssh. Sem pasta segura para o socket, não conecta.
- **Nada reconecta sozinho.** Caiu: o servidor aparece desconectado na hora (evento `servers-changed`), o
  Seguir desliga (e não volta sozinho), a investigação para, e fica o botão Conectar. A IA só usa conexão
  já aberta.
- **Disjuntor, por host** (o bloqueio é por IP): falha de conexão ou 2 "tempo esgotado" seguidos sem
  resposta pausam o servidor por 60 s, dobrando a cada falha seguida até 15 min. Também há no máximo 4
  conexões por minuto por host, contando a leitura de impressão digital. Quando um comando estoura o
  tempo, o app pergunta (`true`) pela mesma conexão: se responde, era só um comando lento e nada pausa.
- **Impressão digital:** um tipo por leitura (ed25519). Se o servidor não tiver, a tela oferece ECDSA ou RSA
  por botão. Servidor já confirmado conecta direto, sem nova leitura; as chaves salvas antes (até três)
  continuam valendo. Confirmação, `StrictHostKeyChecking=yes` e `known_hosts` próprio não mudaram.
- **Quando fecha:** Desconectar, Desconectar tudo, sair do app, trocar endereço/usuário/chave ou **30 min
  sem uso** (tempo para ler um log e voltar sem precisar de outra conexão, sem deixar produção aberta o dia
  todo). No Linux o mestre morre junto se o app cair (`PR_SET_PDEATHSIG`; por isso `libc` virou dependência
  direta, já vinha pelas outras). Na abertura, o app encerra mestres que sobraram e apaga os sockets.
- **No máximo 3 operações ao mesmo tempo** por servidor (o padrão do sshd é 10 sessões); as outras esperam.
- **Auditoria:** conectar, desconectar, queda, inatividade e pausa.
- **Windows:** o OpenSSH de lá não reaproveita a conexão. "Conectar" confere o login e libera as operações, mas
  **cada operação abre uma ou mais conexões**. A tela diz isso, o Seguir fica indisponível, as conexões são
  espaçadas (5 a cada 30 s) e o disjuntor vale igual. O recomendado lá é VPN.
- **VPN:** o cadastro pergunta "Direto pela internet" ou "Por VPN" (Tailscale ou WireGuard). É só uma
  indicação (fica no `config`; quem já existia é "Direto") que mostra o selo "via VPN" e o guia com comandos
  para copiar. O app **não instala, não configura e não executa nada** disso, nem confere se a VPN está
  ligada; só avisa se o endereço não parece ser o da VPN.
- **Aviso** sobre fail2ban/firewall no cadastro e junto do Conectar, com os comandos para verificar e liberar
  pelo console web do provedor. "Tempo esgotado" e "conexão recusada" citam a possibilidade.

### Como foi verificado

- `cargo test`: 319 passando, 15 ignorados. Com `ssh` falso: argv exato do mestre e dos clientes, disjuntor e
  intervalo crescente, sem reconexão, um tipo de chave por leitura, inatividade, limpeza de sockets.
- Contra um `sshd` real em container local (OpenSSH do Alpine), contando "Connection from" no log:

| Situação | Conexões |
|---|---|
| Antes: keyscan de três tipos | 3 |
| Antes: 6 comandos ao mesmo tempo com `ControlMaster=auto` | 6 |
| Ler a impressão digital + Conectar + todas as operações (logs, status, commit, arquivos, banco, ferramentas da IA; 6 em paralelo) + 3 comandos lentos | **2** (1 sem login, 1 com login) |
| Mestre morto com SIGKILL, 15 tentativas (5 delas chamando o `ssh` direto com o argv do app) | **+0** |
| Servidor derruba a conexão e o app tenta operar | **+0** |
| Servidor mudo (container pausado): 2 tempos esgotados, pausa, 5 Conectar e 5 operações recusados | **+0** |
| `MaxSessions=1` com 3 operações ao mesmo tempo | **+0** (as recusadas falham) |
| Servidor confirmado antes, com 3 chaves ou só ECDSA: Conectar + operação | **1** |

- App morto com SIGKILL: o mestre some em até 1 s.
- Comandos do guia executados em container: `fail2ban-client` 1.1.0 (`status`, `get/set ignoreip`,
  `addignoreip`, `unbanip`, `-t`), UFW 0.36.2 (`--dry-run`), `wg genkey/pubkey` e a sintaxe do `wg0.conf`.
  `%(known/ignoreip)s` foi descartado do guia: impede o fail2ban de iniciar quando a linha `ignoreip` está
  só comentada.
- Telas no Chrome com a API do Tauri simulada (1280 a 1440 px), sem erros no console.

### Limites

- **A conexão única reduz o risco, não elimina.** Se a regra do servidor for outra (lista por país, limite do
  provedor, bloqueio manual), o bloqueio pode voltar. Também contam as conexões de outros programas seus.
- Não verificado: servidor real do usuário, CloudPanel, firewall da Hostinger; Windows e macOS; Tailscale e
  WireGuard conectando de verdade; comandos do CSF (sintaxe só pela documentação).
- O OpenSSH 9.8 ou mais novo, no servidor, tem um bloqueio próprio (`PerSourcePenalties`) que o
  `fail2ban-client` não mostra. No teste ele penalizou a leitura da impressão digital, que não faz login.
  É outra causa possível, não confirmada no caso real.
- A pausa e a contagem por minuto ficam na memória: fechar e abrir o app zera.
- Um nome com IPv4 e IPv6 pode gerar mais de uma tentativa TCP num Conectar, se o primeiro endereço falhar.
- "Queda" só é notada quando o ssh percebe (até uns 45 s sem resposta) ou numa operação.
- Trocar o endereço para o da VPN pede para confirmar a impressão digital de novo, de propósito.
