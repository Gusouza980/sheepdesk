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
