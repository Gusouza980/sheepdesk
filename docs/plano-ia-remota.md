# IA pelo celular

Objetivo: do celular, escrever "o botão de exportar está cortado no mobile, corrige" e receber um **pull request** para revisar.

Status: **implementado** (aprovado em 16/12/2026). Só Linux por enquanto; precisa de `bubblewrap` e do Claude Code nativo.

## Como é usar

1. No card do projeto, toque em **Pedir para a IA** e escreva a tarefa.
2. O notebook cria uma branch num worktree separado, a partir da branch padrão atualizada. A sua pasta de trabalho não é tocada.
3. O Claude Code trabalha ali. O celular mostra o que ele está fazendo ("lendo `ExportButton.tsx`", "editando `styles.css`") e tem **Cancelar**.
4. Quando termina, o celular mostra o resumo dele, os arquivos alterados e o diff.
5. Você escolhe: **Abrir PR**, **Pedir ajuste** (continua a mesma conversa) ou **Descartar** (apaga worktree e branch).

Nada sai do notebook para o GitHub antes de você tocar em **Abrir PR**, e nada entra na sua branch antes de você fazer o merge.

## O risco, e como ele é contido

Até aqui o celular só escolhia entre botões. Agora ele manda texto livre para um programa no notebook. É preciso assumir que um dia esse texto pode ser malicioso (celular roubado, senha vazada) ou que a IA pode ser enganada por algo escrito no próprio código.

| Se tentarem | O que impede |
|---|---|
| Rodar um comando no notebook | A IA é iniciada **sem a ferramenta de terminal**. Só ler, buscar e editar arquivos |
| Ler `~/.ssh`, outro projeto, senhas | O acesso a arquivos é **limitado à pasta do worktree**, inclusive por symlink |
| Ler o `.env` do projeto | O worktree vem do Git: arquivos ignorados não estão lá |
| Carregar um MCP ou hook que amplie o acesso | `--safe-mode` e `--strict-mcp-config`: sem MCPs, hooks nem customizações |
| Mandar código ruim para produção | O resultado é um PR, só aberto com o seu toque. Sem merge e sem push na branch padrão |
| Plantar algo que roda depois (script do `package.json`, workflow de CI) | O diff marca em destaque arquivos desse tipo antes do **Abrir PR** |
| Gastar a sua cota de IA | Uma tarefa por vez, limite de 15 minutos e teto diário de tarefas |

O comando base foi testado em 16/12/2026 com o Claude Code 2.1.350, numa pasta temporária:

```text
claude -p --safe-mode --strict-mcp-config \
  --tools "Read,Edit,Write,Glob,Grep" \
  --permission-mode acceptEdits --permission-prompts none
```

- ler e escrever dentro da pasta: funcionou
- ler um arquivo fora: negado
- escrever um arquivo fora: negado
- ler fora através de um symlink: negado
- rodar `id` no terminal: ferramenta indisponível

Isso é o controle de permissões da própria CLI. Na implementação entra uma segunda camada no Linux com `bubblewrap` (já instalado no notebook), e esses cinco casos viram teste automatizado. Se uma atualização da CLI mudar o comportamento, a função se desliga.

## Privacidade

Para o celular mostrar o resultado, **o texto da tarefa, o resumo e o diff passam pelo Supabase**. São trechos do seu código. Por isso: liberação própria por projeto ("Permitir IA", desligada por padrão) e tudo apagado do banco 24 horas depois.

## O que fica de fora da primeira versão

- A IA rodar testes, migrations ou qualquer comando (depois: possível com o Acesso total, ver abaixo)
- Merge pelo celular
- Codex e outros agentes
- Notificação push quando termina
- Windows/WSL (a contenção precisa ser verificada lá separadamente)

## Etapas

1. **Executar**: ação `ai_task`, worktree, Claude Code travado, progresso e cancelamento. *Pronto quando* os cinco testes de contenção passam e uma tarefa real produz um diff.
2. **Revisar**: resumo e diff no celular, com **Descartar**.
3. **Entregar**: **Abrir PR** com o `gh`/token que o SheepDesk já usa.
4. **Conversar**: **Pedir ajuste**, retomando a mesma sessão.
5. **Tentar quebrar**: tarefa maliciosa, instrução escondida no código, symlink no repositório, notebook caindo no meio.

## Como foi verificado

- Banco: estados, limite de 20 tarefas por dia, uma tarefa viva por projeto, isolamento entre usuários e bloqueio do anônimo, testados com usuários falsos.
- Jaula, com Git e `bubblewrap` de verdade e uma "IA" de mentira que tenta fugir: escrever fora da pasta, ler um arquivo de fora, reescrever o `.git`, ver variáveis de ambiente e a home. Nada funcionou, e o computador fica limpo depois do PR ou do descarte.
- Claude Code de verdade, com README que manda vazar o login e atalho para o arquivo de login: ele recusou sozinho, e a jaula barraria de qualquer forma. Pedir ajuste continua a mesma conversa.
- Cancelar mata o processo e remove worktree, branch e pasta.

## Limites conhecidos

- O arquivo de login do Claude fica visível dentro da jaula (a IA precisa dele para falar com a Anthropic). A CLI nega a leitura fora da pasta do projeto, mas é a peça que a jaula sozinha não esconde.
- A IA tem rede (precisa dela). Sem terminal, ela só consegue usar a rede através da própria CLI.
- A revisão do diff no celular é a última barreira: arquivos que rodam código aparecem marcados com ⚠.

## Branch de partida e espaço em disco

- O celular escolhe a branch de partida (padrão: a branch atual do projeto no computador). Vale a versão do `origin` quando existe; senão, a local. Commits locais sem push e alterações não commitadas ficam de fora, de propósito.
- A cópia é só o que o Git guarda: nada é instalado nela (sem `node_modules`).
- Trava antes de criar: recusa com menos de 2 GB livres ou se os arquivos da branch passam de 500 MB. Depois da IA, recusa se a pasta passou de 1 GB.
- Uma tarefa viva por projeto, então no máximo uma cópia por projeto liberado.
- A cópia é apagada ao abrir o PR, descartar, cancelar, falhar, sair da conta ou desmarcar o projeto/IA.
- Esquecida na revisão por 24 horas, é descartada. Isso roda a cada 10 minutos, com ou sem acesso remoto ligado e sem depender da internet.
- A cada batida o app também remove cópias de IA que nenhuma tarefa conhece (por exemplo, depois de uma queda de energia no meio da tarefa).

## Acesso total (degraus 2, 3 e 4)

Status: **implementado** em 17/12/2026 (Linux). Tudo descrito acima continua igual e continua sendo o padrão: a IA numa cópia, na jaula, sem terminal, com resultado em PR.

### Como é usar

1. No computador, em **Acesso remoto**, ligue **Acesso total** e escolha o prazo (1 h, 8 h, 24 h ou nunca; padrão 8 h). A janela mostra uma faixa amarela no topo com a contagem e um botão **Parar tudo**; a bandeja também avisa.
2. Em cada projeto com **Permitir IA**, marque o que o celular pode fazer:
   - **Pedir tarefas na pasta do projeto** (degrau 2): a IA trabalha na pasta real, vendo as alterações não commitadas e a branch atual. Não há PR: no fim, o celular mostra o diff do que a IA mudou e oferece **Manter alterações** ou **Desfazer**.
   - **Deixar a IA rodar comandos** (degrau 3): nas tarefas (na cópia ou na pasta), a IA ganha o terminal. Comandos da lista liberada rodam sem perguntar; o resto pede aprovação no celular.
   - **Conversar com o Claude Code** (degrau 4): uma conversa na pasta do projeto. O celular vê o texto da IA, cada ferramenta e as últimas linhas da saída dos comandos, manda novas mensagens, interrompe e encerra. Cada ação fora da lista chega ao celular com **Aprovar**, **Negar** e **Aprovar e lembrar** (só nesta conversa).
   - **Conversa sem jaula**: escolha explícita para quando a IA precisa do computador todo (por exemplo o Docker).
   - **Comandos que rodam sem perguntar**: editável por projeto. O padrão só tem testes, lint, build e leitura do Git (`npm test`, `npm run lint|build`, `pnpm`/`yarn` equivalentes, `cargo test|check|clippy|build`, `pytest`, `go test|vet|build`, `composer test`, `php artisan test`, `phpunit`, `git status|diff|log`).
3. No celular, as opções novas só aparecem quando o computador as oferece agora (o app publica `ai_modes` na batida; nulo com o Acesso total desligado ou vencido).

### Onde cada coisa roda

| Modo | Pasta | Jaula | Terminal | Resultado |
|---|---|---|---|---|
| Cópia (padrão) | worktree novo | sim | não | PR |
| Cópia + comandos | worktree novo (sem dependências instaladas) | sim | sim | PR |
| Pasta | pasta real | sim | não | diff, Manter/Desfazer |
| Pasta + comandos | pasta real | sim | sim | diff, Manter/Desfazer |
| Conversa | pasta real | sim | sim | a conversa |
| Conversa sem jaula | pasta real, computador todo | não (só a segunda jaula) | sim | a conversa |

Na jaula da pasta real: a pasta do projeto é a única coisa com escrita; `.git` (e as pastas do Git de um worktree) ficam só leitura, para a IA não plantar hooks nem mudar a configuração que o Git de fora vai usar; a home começa vazia; as linguagens instaladas na home (`~/.nvm/versions`, `~/.cargo/bin|registry|git`, `~/.rustup`, `~/.bun`, `~/.deno`, `~/go`, pnpm, volta, pyenv) entram só leitura, nunca `~/.cargo/credentials`, `~/.npmrc` e afins; rede liberada (a CLI precisa); sem variáveis de ambiente do usuário.

### Como a aprovação chega ao celular

Desenho previsto: um servidor MCP de aprovação falando com o app por um canal local. **Descoberta durante a implementação**: o Claude Code 2.1.350 aceita `--permission-prompt-tool stdio` junto com `--input-format stream-json`. Assim, cada pedido de permissão sai na própria saída da CLI como `control_request` (`can_use_tool`, com o nome da ferramenta e os argumentos completos) e a resposta volta pela entrada padrão. O app é o processo pai: **não existe porta, socket, arquivo nem token local** que outro programa possa usar para aprovar algo. Foi a escolha, por ser mais simples e mais fechada que o MCP.

Testado de verdade (haiku, 17/12/2026):
- pedido de permissão chega com o comando inteiro (`npm test && echo hacked > h.txt`) e a resposta "deny" impede a execução;
- `--allowedTools`/`--disallowedTools` funcionam, mas o app **não** usa `--allowedTools`: quem decide a lista é o app, para auditar e testar a regra. `--disallowedTools` entra só como segunda camada (`sudo`, `su`, leitura de `~/.ssh`, `~/.aws` etc.);
- a CLI libera sozinha comandos só de leitura dentro da pasta (`ls`, `git status`) e edições na pasta com `acceptEdits`. Esses não passam pelo app; aparecem na auditoria como "permitido pela CLI";
- `control_request` `interrupt` encerra a vez atual, cancela os pedidos pendentes (`control_cancel_request`) e a conversa continua no mesmo processo com a próxima mensagem;
- `CLAUDE_CODE_SHELL_PREFIX` é respeitado: cada comando Bash é entregue ao prefixo como um único argumento.

Fluxo de uma aprovação: o app recebe `can_use_tool` → decide localmente → se precisar do celular, cria uma linha em `ai_approvals` (ferramenta + comando ou arquivo, até 4000 caracteres) → consulta a cada 1,5 s → responde à CLI. Sem resposta em 5 minutos, **nega**. Internet caiu: insiste até o prazo e nega. Interrompido ou "Parar tudo": marca o pedido como cancelado e nega.

### A decisão de cada pedido (no app, contra `remote.json`)

1. Ferramenta fora do conjunto daquele modo: nega.
2. **Lista de bloqueio** (nega sem perguntar, nem o celular libera): `sudo`, `su`, `doas`, `pkexec`, `mkfs`, `shutdown`, `passwd`, `crontab`…; qualquer menção a `.ssh`, `.aws`, `.gnupg`, `.claude/`, `credentials`, `.netrc`, `.git-credentials`, `.config/gh`, `.kube`, `.docker/config`, `id_rsa`, `/etc/shadow`, `/dev/tcp`, `remote.json`, `audit.log`, a pasta de dados do SheepDesk; pipe para interpretador (`curl … | sh`); `rm -r` na raiz, na home, com `..`, `$`, `~`, `.` ou fora do projeto; `dd of=`; mudar `core.hooksPath`. Para ferramentas de arquivo, o caminho é resolvido (atalhos contam pelo destino) e negado se cair nas pastas de segredo, na pasta do SheepDesk, em `/proc`, `/sys`, `/dev`.
3. Lembrado nesta conversa/tarefa ("Aprovar e lembrar"): o comando **exato**; para edição, "editar arquivos dentro do projeto". Fica só na memória do processo e some com ela.
4. **Lista permitida**: só comandos simples (sem `; & | < > $ \` ( ) { } [ ] * ? ! ~ #`, aspas ou barra invertida), cujo começo bate palavra a palavra com um padrão. Argumentos extras são aceitos, menos caminhos absolutos, `..` e `X=Y`. O app recusa padrões perigosos ao salvar (`bash`, `python -c`, `npm exec`, `npx`, `git push`, `curl`, `rm`, `env`, `make; …`, curingas).
5. O resto: celular.

### Parar tudo e prazo

- O prazo é conferido a cada ciclo do laço (3 s), com ou sem internet. Vencido, o app grava `full = false` e cada execução em andamento percebe na próxima volta (a cada 1,5 s) e é morta (grupo de processos, como no cancelamento).
- **Parar tudo no app**: incrementa uma "geração" em memória; toda tarefa e conversa compara a geração a cada volta e morre. Com internet, também cancela no servidor as aprovações pendentes, conversas e tarefas abertas.
- **Parar tudo no celular**: grava `machines.stop_requested_at` (o banco força o horário do servidor) e cancela no servidor o que estiver aberto. O app lê esse campo a cada ciclo, **independente de estar ocupado** (as tarefas rodam em outras threads). Decisão: Parar tudo **não desliga** o Acesso total, porque o pedido foi que ele só mude no computador.
- O Acesso total, o prazo e a configuração dos projetos só mudam pelos comandos `remote_set_full`/`remote_set_full_project` do próprio app. Nada vindo do servidor escreve nesses campos.

### Registro de auditoria

`audit.log` na pasta de dados do app (permissão 0600), só acréscimo. Cada linha: data (UTC), projeto, modo, o que foi (comando ou arquivo, até 1000 caracteres), decisão (permitido, negado, aprovado, aprovado e lembrado, iniciada, encerrada…) e quem decidiu (lista permitida, lista de bloqueio, celular, prazo, lembrado, CLI, computador). Passou de 2 MB, vira `audit.log.1` (guarda um anterior). Nunca entram variáveis de ambiente nem conteúdo de arquivos; **entram os comandos inteiros**, que podem conter um token digitado na linha de comando. Em **Acesso remoto → Ver registro de auditoria**.

### Modelo de segurança

**O que protege**
- A opção mora em `remote.json`, com prazo, e só o app a altera. O servidor apenas mostra o que o computador oferece; o banco recusa, como defesa extra, tarefas e conversas de modos não oferecidos.
- Ids do servidor só viram caminho depois de `valid_id`. Texto do celular nunca vira argumento de shell: vai para a CLI como mensagem JSON, e comandos só rodam se a CLI os pedir e o app aprovar.
- Jaula `bubblewrap` em todos os modos, menos na conversa sem jaula.
- **Segunda jaula para cada comando** (inclusive na conversa sem jaula): pelo `CLAUDE_CODE_SHELL_PREFIX`, cada comando roda num `bwrap` aninhado em que o arquivo de login do Claude vira `/dev/null`, os processos de fora não aparecem (`--unshare-pid` com `/proc` novo) e `SSH_AUTH_SOCK`, `DBUS_SESSION_BUS_ADDRESS` e o canal interno da CLI são removidos. Sem jaula, a segunda jaula também esconde `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.config/gh`, `~/.kube`, `~/.docker`, chaveiros, perfis de navegador, `~/.netrc`, `~/.npmrc` e afins, a pasta de dados do SheepDesk e `/run/user/<uid>` (agentes de SSH/GPG, chaveiro). O prefixo fica num arquivo só leitura dentro da jaula; a IA não consegue trocá-lo.
- Sem jaula, a CLI continua com uma pasta de configuração própria por conversa (não mexe em `~/.claude`) e a pasta de dados do SheepDesk fica invisível também para ela.
- Uma IA viva por projeto (app e banco, somando tarefas e conversas). Limites: tarefa 30 min, vez da conversa 30 min, conversa 4 h, 30 min parada encerra, 200 pedidos ao celular por execução, 20 conversas por dia.
- "Desfazer" só devolve arquivos que continuam como a IA deixou e nunca escreve através de atalhos. O índice e os arquivos do usuário não são usados para a foto: ela é feita num índice temporário.

**O que NÃO protege (riscos que ficam)**
- Quem tiver o celular desbloqueado ou a senha da conta aprova comandos. Não há 2FA (decisão do usuário).
- Um comando da lista permitida roda código do projeto: `npm test` roda o que estiver no `package.json`, que a própria IA pode ter editado. Na jaula, o estrago se limita à pasta do projeto e à rede; sem jaula, ao que o usuário pode fazer (menos os segredos escondidos).
- A rede fica aberta: um comando aprovado pode enviar o código do projeto para fora.
- Na pasta real a IA lê o que estiver lá, inclusive `.env` e outros arquivos fora do Git, e o conteúdo lido vai para a Anthropic como em qualquer uso do Claude Code.
- Arquivos que rodam depois, fora da jaula (`package.json`, `Makefile`, `.envrc`, `.vscode/tasks.json`, scripts), podem ser alterados na pasta real: a revisão do diff (com ⚠) é a barreira, e o "Desfazer" existe para isso.
- A lista de bloqueio é heurística (texto); dá para escrever um comando perigoso que ela não reconheça. Ela só tira o óbvio da frente; as barreiras reais são a jaula, a segunda jaula e a aprovação.
- Sem jaula, a própria CLI (não os comandos) lê qualquer arquivo que o celular aprovar, e o Docker dá poder de administrador. A CLI pede aprovação para ler fora da pasta, e a lista de bloqueio nega as pastas de segredo, mas um arquivo sensível fora dessa lista passa se for aprovado.
- O arquivo de login do Claude continua visível para o processo da CLI (ela precisa dele). Os comandos não o veem.
- Saída de comandos pode conter segredos: vai cortada (1500 caracteres por comando) e é apagada do servidor depois de 1 hora.

### Banco (migração `20261217100000_acesso_total.sql`)

- `remote_projects.ai_modes`, `machines.stop_requested_at` (gatilho força o horário do servidor).
- `ai_tasks.mode` (`copy`/`folder`) e `ai_tasks.commands`, imutáveis; pedido novo `keep`; `open_pr` só na cópia e `keep` só na pasta.
- `ai_sessions` (estados `pending → running ⇄ idle → ended|failed|cancelled`, `pending → expired`), `ai_events` (mensagens e eventos, só dá para marcar como lido) e `ai_approvals` (a primeira resposta vale; depois do prazo, só "expirado" ou "cancelado"; `remember` só junto com aprovação). Todos com RLS por `owner_id`, gatilhos de estado e campos imutáveis, índice único de uma conversa viva por projeto e trava (`pg_advisory_xact_lock`) para não haver tarefa e conversa ao mesmo tempo.
- A batida apaga a saída de comandos em 1 h e o resto em 24 h.

### Como foi verificado

- Banco: um bloco com usuários falsos testou modos não oferecidos, prazo vencido, uma IA viva por projeto (tarefa × conversa), transições proibidas, campos imutáveis, eventos só "lidos", aprovação dupla, aprovação depois do prazo, `remember` sem aprovar, outro usuário sem ver nem mexer, anônimo sem acesso e o horário do "Parar tudo".
- Rust, com Git e `bubblewrap` de verdade e uma CLI de mentira que fala o protocolo: tarefa na pasta real com trabalho não commitado (lista permitida, bloqueio, aprovação e negação pelo celular, segunda jaula sem o login, `.git` só leitura, diff só do que a IA fez, "Desfazer" preservando o que o usuário mexeu depois e o índice dele); aprovação que expira e "Parar tudo" matando a IA; Acesso total vencendo no meio; conversa com duas mensagens, "aprovar e lembrar" e fim pelo celular; conversa sem jaula sem ver `~/.ssh`, login, agente de SSH e a pasta do SheepDesk; resposta no limite do prazo; "Parar tudo" do celular; aprovações órfãs; auditoria e rotação; validação das listas.
- Claude Code de verdade (haiku, teste ignorado `conversa_real_com_aprovacao`): conversa na jaula, `git status` liberado pela CLI, segunda mensagem pedindo `make hello`, aprovação pelo "celular" e saída de volta.
- Celular: navegador sem tela, em 390 px, com servidor falso: modos só quando oferecidos, aprovar, negar, aprovar e lembrar, resposta duplicada, pedido vencido, Manter/Desfazer, conversa, mensagem nova, texto digitado que não some, interromper, Parar tudo, texto que não vira HTML.

### Limites conhecidos

- Só Linux. No Windows/WSL nada disso é oferecido.
- Depois de reiniciar o app, uma conversa não é retomada: ela é encerrada (o processo da CLI morre junto com o app). Uma tarefa na pasta que estava rodando vai para a revisão com o que a IA já tinha mudado.
- Na cópia com comandos, as dependências não estão instaladas: testes geralmente pedem `npm ci` (que pede aprovação).
- Na jaula não há Docker nem as ferramentas instaladas fora de `/usr` e das pastas de linguagem listadas acima. Cargo não consegue baixar dependências novas (o cache entra só leitura).
- "Pedir ajuste" numa tarefa na pasta mede o diff desde a foto do início: se você mexer na pasta entre uma rodada e outra, essa mudança aparece junto.
- Uma mensagem enviada enquanto a IA trabalha espera a vez atual terminar.

## Pedir à IA no computador (a função do Acesso total)

Status: **implementado** em 17/12/2026 (Linux). Pedido do usuário: "o celular manda o prompt e a IA executa no meu computador", na pasta real, na branch atual, com terminal, sem jaula e sem cópia, "como se eu tivesse digitado lá", e o computador mandando feedback o tempo todo. O problema que motivou: na cópia, a IA não achou a branch certa e não conseguia rodar migrations (sem banco local, sem dependências instaladas).

### Como é usar

1. No computador, em **Acesso remoto**: Acesso total ligado (com prazo) e, no projeto (com "Permitir IA"), marque **Pedir à IA no computador**.
2. No celular, a caixa do projeto passa a mostrar como padrão **Pedir à IA no computador**: um texto, a branch atual do computador (só informação; o celular não escolhe nem troca branch) e a chave **Pedir minha aprovação antes de comandos** (desligada).
3. Os modos de antes (cópia na jaula, pasta, comandos, conversa) continuam em **Modo seguro: cópia isolada**, recolhido logo abaixo. Nada foi removido, e o padrão sem o Acesso total continua sendo a cópia na jaula.
4. Durante o trabalho o celular mostra: estado (**Na fila → Executando → Concluída / Falhou / Parada**), o tempo decorrido da vez, "Agora: Rodando `php artisan migrate`" (ou lendo/editando um arquivo), os arquivos alterados até agora (com +linhas/−linhas, atualizados a cada 5 s) e uma linha do tempo rolável: ferramentas, comandos com código de saída e as últimas linhas da saída, o que foi bloqueado e o texto da IA. O que ela "pensa" não vai.
5. No fim da vez: o resumo da IA, a lista de arquivos alterados e o diff (baixado só quando você abre). Dá para mandar outra mensagem na mesma conversa, **Parar** a vez atual e **Encerrar**. 30 minutos sem mensagem encerra sozinho.
6. Aviso de fim: título da aba, vibração e notificação do navegador (se você permitir), **só com a página aberta** (com a aba em segundo plano o celular continua consultando a cada 10 s enquanto a IA trabalha). Push com a página fechada não existe.

### Decisões (o que foi escolhido, sem poder perguntar)

- **Liberação por projeto, no app.** Ligar o Acesso total não liga sozinho a IA no computador: cada projeto precisa da marca **Pedir à IA no computador** (desligada por padrão, também nas configurações antigas). É o padrão mais seguro dentro do pedido; o celular não muda isso.
- **Autonomia sem abrir mão do bloqueio duro.** Testado na CLI real (Claude Code 2.1.350, haiku, 17/12/2026):
  - `--permission-mode bypassPermissions` **nunca** chama o app (`can_use_tool` não chega): o bloqueio do app não valeria; só `--disallowedTools` (que pegou `sudo`, mas deixou `echo hi | sh` rodar). **Descartado.**
  - `dontAsk` nega todo comando. Descartado.
  - **Escolhido:** `--permission-mode acceptEdits` + `--permission-prompt-tool stdio`. A CLI libera sozinha leituras e comandos só de leitura dentro da pasta (`ls`, `git status`, `cat Makefile`) e edições na pasta; todo o resto (`make`, `npm`, migrations, qualquer coisa fora da pasta) chega ao app como pedido de permissão. O app aplica a lista de bloqueio e, se o comando não estiver nela, **aprova na hora, sem ir ao celular** e anota na auditoria ("automático (IA no computador)"). Testado: `make hello` rodou sem aprovação; `echo hi | sh` foi negado pelo app e a IA não insistiu.
- **O que continua sempre negado** (nem a autonomia nem o celular liberam): a lista de bloqueio (sudo/su/doas, `curl … | sh`, `rm -r` fora do projeto, na home ou na raiz, `dd of=`, `core.hooksPath`, qualquer menção a `.ssh`, `.aws`, `.gnupg`, `.claude/`, credenciais, `remote.json`, `audit.log`…), ferramentas de arquivo nas pastas de segredo, ferramentas fora do conjunto (sem WebFetch, MCP etc.) e, sem aprovação, **editar arquivo fora do projeto** (com a aprovação ligada, isso vai ao celular). `--disallowedTools` da CLI continua como segunda camada.
- **Lista liberada e "aprovar e lembrar" na autonomia:** com a aprovação desligada, a lista liberada não muda nada (tudo que não é bloqueado roda); ela só vale com a chave **Pedir minha aprovação antes de comandos** ligada, que volta ao comportamento de antes (lista liberada roda sozinha, o resto pergunta, "aprovar e lembrar" vale só naquela conversa). A chave só pode deixar a IA **mais** restrita: o celular não consegue liberar nada que o computador não ofereça.
- **Branch:** a IA recebe no prompt de sistema a branch atual e a regra de não trocar, criar, apagar ou rebasear branch, nem commitar ou dar push, sem que o usuário peça na conversa. Não há trava técnica (é a pasta real); se a branch mudar no meio, o celular recebe um aviso e a auditoria registra.
- **Instruções do projeto:** a CLI roda com `--safe-mode` (sem hooks, MCPs, plugins e CLAUDE.md automáticos, que poderiam rodar código fora do controle do app). Para não perder o "jeito do projeto" (como rodar migrations, testes), o prompt pede para a IA **ler** o CLAUDE.md/AGENTS.md se existir, ignorando o que não tiver a ver com o pedido.
- **Uma IA viva por projeto** (tarefa + conversa + IA no computador, no app e no banco). Limites: vez de 30 min, conversa de 4 h, 30 min parada encerra, 200 mensagens, 5000 eventos e **40 conversas por dia** (era 20; a IA no computador abre uma conversa por pedido).

### Pasta real sem jaula: o que muda de segurança (sem rodeios)

- A IA e os comandos rodam **com o seu usuário, no seu computador**: leem e alteram qualquer arquivo que você pode, inclusive fora do projeto (o app só impede a *ferramenta de edição* fora do projeto; um comando pode escrever onde quiser), usam a rede, o banco local e o **Docker, que equivale a administrador**. Um pedido malicioso feito com o seu celular desbloqueado (ou com a sua senha) pode apagar o projeto, mexer em outros projetos, ler o `.env` e mandar dados para fora. Não há 2FA.
- O que continua escondido dos comandos (segunda jaula, `CLAUDE_CODE_SHELL_PREFIX`): `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.config/gh`, `~/.kube`, `~/.docker`, chaveiros, perfis de navegador, `~/.netrc`, `~/.npmrc` e afins, o arquivo de login do Claude, a pasta de dados do SheepDesk (`remote.json`, auditoria) e `/run/user/<uid>` (agentes de SSH/GPG). Efeito colateral: `npm install` de registro privado, `docker pull` de imagem privada e Docker sem root (socket em `/run/user`) não funcionam por aí.
- Variáveis de ambiente: a CLI começa limpa (HOME, PATH com as linguagens e o seu PATH, LANG, USER, LOGNAME, DOCKER_HOST, SHELL). Variáveis exportadas no seu terminal (ex.: `JAVA_HOME`, tokens) não chegam.
- Processos: a IA roda num espaço de processos próprio (`bwrap --unshare-pid`, também sem jaula). Ela não vê os seus outros processos, e **tudo o que ela iniciou morre junto** quando a conversa acaba, é parada ou o prazo vence (inclusive servidores deixados em segundo plano). Descoberto nos testes: sem isso, um processo filho direto da CLI sobrevivia ao "Parar tudo".
- A lista de bloqueio é heurística (texto). Dá para escrever um comando perigoso que ela não reconheça; sem a aprovação ligada, ele roda. As barreiras reais passam a ser: o Acesso total desligado por padrão e com prazo, a marca por projeto, o registro de auditoria, o "Parar tudo" e a revisão do que mudou.
- O que a IA lê vai para a Anthropic, como em qualquer uso do Claude Code.

### Redação de segredos

Tudo o que sai do computador por este caminho (eventos, progresso, resumo, erros, diffs, pedidos de aprovação) e tudo o que entra no registro de auditoria passa por `redact`: esconde `Authorization: …`, `Bearer …`/`Basic …`, senha em URL (`https://user:senha@`), `NOME_COM_PASSWORD/SECRET/TOKEN/API_KEY…=valor` (também `"password": "…"` e `--password valor`), tokens conhecidos (`sk-ant-`, `sk-`, `ghp_`/`gho_`/`github_pat_`, `glpat-`, `xox?-`, `AKIA…`, `AIza…`, `sb_secret_`, `sbp_`, `npm_`, `hf_`, `sk_live_`…), JWT e blocos de chave privada. Código não é escondido (`token = get_token()`, `password: String`). Também vale para os diffs das tarefas na cópia e na pasta. É rede de segurança: formato desconhecido passa.

### Robustez

- **Reinício do app no meio:** a foto do início (um índice próprio do Git em `ai-sessions/<id>/`, com `meta.json`) fica no disco. Na volta, a batida encerra a conversa como **Falhou** com "o SheepDesk reiniciou…" e manda a lista de arquivos alterados e o diff até ali.
- **Queda de internet:** os eventos ficam guardados (até 300) e são reenviados com o mesmo número (`seq`); o banco ignora repetidos (`on_conflict=session_id,seq` + `resolution=ignore-duplicates`). O fim da conversa insiste por um minuto.
- **Celular fechado e reaberto:** baixa as 200 mensagens mais recentes e o estado atual; o resultado do último pedido continua na tela até você tocar em **Fechar** (lembrado no aparelho).
- **Dois toques:** o botão ignora o segundo toque enquanto o primeiro está indo, e o banco recusa uma segunda IA viva no projeto ("Já tem uma ação em andamento").
- **Lista de arquivos barata:** `git update-index --refresh` + `diff-files --numstat` + `ls-files --others` contra o índice próprio, a cada 5 s só durante a vez da IA. Não grava nada no Git nem no índice do usuário. O diff completo (que grava a foto do fim como objetos soltos do Git, como já fazia a tarefa na pasta) só no fim de cada vez.

### Banco (migração `20261217200000_ia_no_computador.sql`)

- `ai_sessions`: `mode` (`chat`/`direct`) e `ask`, imutáveis; `branch`, `summary` (≤ 8000), `files` (lista, ≤ 200 itens, ≤ 128 KB), `diff` (≤ 300 000), `last_result` (`done`/`failed`/`stopped`), `turn`, `turn_started_at`, `turn_ended_at` (o relógio de cada vez é sempre o do servidor; o cliente não consegue mudá-lo). Inserir `direct` exige `ai_modes.direct` dentro do prazo.
- `ai_events`: `seq` (único por conversa) e `code` (código de saída), imutáveis.
- A batida também apaga diff, resumo e lista de arquivos das conversas com mais de 24 h. Saída de comandos continua sumindo em 1 h.

### Como foi verificado

- Rust (`cargo test`), com Git e bubblewrap de verdade e uma CLI de mentira: pedido na pasta real com trabalho não commitado e `node_modules` (comando fora da lista roda sem aprovação, `curl | sh` e `sudo` negados, nenhum pedido ao celular, comando rodou na pasta real e viu as dependências, `~/.ssh` escondida, continua na branch, eventos com código de saída e sem segredos, arquivos e diff só do que a IA fez, auditoria completa, índice do usuário intacto, nenhum processo sobrando); com a aprovação ligada (só o que está fora da lista pergunta); "Parar tudo" e prazo vencendo no meio (para, conta o que mudou, nada sobra); sem a marca no app não começa; reinício no meio; lista de arquivos sem gravar no Git; reenvio sem duplicar; redação; decisão autônoma × bloqueio.
- CLI de verdade (haiku, teste ignorado `ia_no_computador_real`): `make hello` rodou na pasta real sem aprovação e a saída chegou; `echo hi | sh` foi negado e a IA não insistiu; o fim da vez listou o arquivo novo.
- Banco: bloco com usuários falsos e rollback (modo não oferecido, prazo vencido, sem Acesso total, uma IA viva por projeto, `mode`/`ask`/eventos imutáveis, relógio do servidor, limites de `files`/`last_result`, reenvio com `on conflict do nothing`, outro usuário, anônimo).
- Celular: navegador sem tela em 390 px com servidor falso (cenários "IA no computador" listados no relatório da entrega).

### Limites conhecidos

- Sem push com a página fechada; no Android, a notificação do navegador sem service worker pode não aparecer (ficam título e vibração).
- A lista de arquivos mostra o que mudou na pasta desde o pedido, **seja quem for que mudou**: se você mexer na pasta enquanto a IA trabalha, aparece junto. Arquivos ignorados pelo Git (`node_modules`, `.env`, build) não aparecem.
- Não há "Desfazer" neste modo (é como se você tivesse digitado); o diff mostra o que mudou para você desfazer no computador, se quiser.
- Uma mensagem enviada enquanto a IA trabalha espera a vez atual terminar.
- A primeira foto em repositórios muito grandes lê todos os arquivos versionados (alguns segundos); pastas com mais de 500 MB de arquivos novos fora do Git são recusadas.

## Ditado por voz no celular

- Cada caixa de texto da IA ganha o botão **Ditar por voz** (pt-BR, continuo, com texto parcial na tela). O que for dito entra depois do que já estava escrito; você pode editar antes de enviar.
- Usa o reconhecimento de voz do próprio navegador (`SpeechRecognition`). No Chrome do Android o áudio vai ao serviço de voz do Google; o SheepDesk e o Supabase só recebem o texto que você enviar. Nada de áudio é gravado ou guardado por aqui.
- Se o navegador não oferecer o recurso, o botão nem aparece. No iPhone o suporte depende da versão do Safari e do ditado do teclado estar ligado; o microfone do próprio teclado funciona em qualquer caso.
- Precisa de internet e de permissão de microfone para o site (o navegador pede na primeira vez).
- A atualização automática da tela espera o ditado terminar, para não apagar o texto.
- Verificado só com um reconhecimento de voz simulado no navegador sem tela; falta testar com voz de verdade no celular.

## Visual do celular

Redesenho da PWA (17/12/2026) para uso com uma mão em 390 px. Antes, tocar em "Ver alterações" despejava a lista de arquivos e o diff na própria página (com 45 arquivos, ~2800 px de altura e rolagem horizontal), e o botão de enviar ficava lá no fim.

- **Folha que sobe de baixo** (`openSheet` em `web/ui.js`) para tudo o que é longo: arquivos alterados, diff de um arquivo, linha do tempo/conversa, logs e saída de comandos, resumo completo, ações de um serviço e confirmações. Cabeçalho fixo com título, resumo e **Fechar**; só o corpo rola. Fecha pelo botão, tocando fora, com Esc e com o **Voltar do celular** (cada folha empilha uma entrada no histórico; o diff de um arquivo empilha mais uma, então Voltar volta à lista). Enquanto aberta, o fundo fica `inert` e sem rolagem; ao fechar, o foco volta ao botão que abriu. Os dados da folha se atualizam com a consulta de 3 s sem perder a rolagem (a linha do tempo continua no fim).
- **Arquivos alterados:** na tela, um botão compacto ("45 arquivos alterados · +947 −219", com aviso dos que rodam código). Na folha, a lista com status (M/A/D/?) colorido, nome em destaque e pasta embaixo, +/−. Tocar num arquivo mostra só o diff dele, com números de linha presos à esquerda, rolagem horizontal no código e a opção **Quebrar linhas** (lembrada). O diff continua sendo baixado uma vez, ao abrir a folha.
- **Cartão do projeto:** cabeçalho com nome e "3 de 4 no ar · branch"; aprovações pendentes e o comando em andamento ficam **no topo do cartão, fora das seções**. Depois, as seções recolhíveis **IA**, **Serviços** e **Git**, com o estado resumido no cabeçalho (chip colorido da IA com cronômetro; "3/4 no ar"; "develop · 2 commits novos"). O aberto/fechado é lembrado no aparelho. Padrão: IA aberta se for o único projeto do computador ou se houver algo acontecendo; Serviços aberto só sem IA; Git fechado. Escolhi seções recolhíveis em vez de abas porque o estado de cada uma aparece mesmo fechada e cabe mais de uma aberta.
- **Linha do tempo:** na tela só os 3 últimos itens; a completa (até 200) na folha.
- **Decisões sempre alcançáveis:** Aprovar/Negar no topo; **Parar** ao lado do modo enquanto a IA trabalha; **Abrir PR/Descartar** e **Manter/Desfazer** numa barra presa ao pé da tela (`position: sticky`) enquanto a revisão está à vista.
- **Confirmações** (Parar projeto, Parar tudo, Descartar, Desfazer, Manter, Abrir PR, Encerrar) numa folha com o botão perigoso em vermelho, no lugar do `confirm()`.
- **Caixa de pedido:** campo de 4 linhas, ditado (ícone) e enviar lado a lado; a aprovação antes de comandos e o modo seguro ficam recolhidos, mas o recolhido mostra a escolha atual ("sem pedir aprovação"). Sem o Acesso total, as opções da tarefa (onde, branch, comandos) também ficam recolhidas, e a conversa vira "Ou começar uma conversa".
- **Retorno das ações:** o botão mostra que está carregando; no fim, um aviso curto ("Aprovado", "Pedido enviado ao computador"); erros num aviso fixo embaixo, com X para fechar, e o foco volta ao campo vazio.
- **Base:** toques ≥ 44 px, corpo de 16 px (campos de 16 px para o iOS não dar zoom), escala de 4/8 px, `env(safe-area-inset-*)`, `100dvh`, `prefers-reduced-motion`, tema só escuro (os tokens de `style.css` já permitiriam um claro). Ícones em SVG no próprio DOM (a CSP não precisou mudar); sem gradientes nem emoji. O JS foi dividido em `ui.js` (peças de interface) e `app.js` (telas), os dois scripts clássicos com `defer`; o `Dockerfile` copia o `ui.js`.
- **Verificado** só em navegador sem tela (Chrome, 390/360/768 px) com servidor falso: 177 verificações, incluindo abrir e fechar a folha por botão, toque fora, Esc e Voltar, diff de um arquivo, fundo destravado depois de fechar, confirmações, rascunho e ditado durante a atualização, e nenhum erro de CSP. Falta testar em celular de verdade (principalmente iOS: `inert`, `sticky` com a barra do Safari e o histórico com gesto de voltar).

### Mudanças por causa de "PRs, code review e tarefas pelo celular" (18/12/2026)

Detalhes em `plano-pr-codereview.md`. O que mudou no que já existia:

- **Batida (`heartbeat`)**: além do que fazia, apaga a resposta dos pedidos de diff de PR com mais de 1 hora e todos os pedidos de PR (`pr_requests`) com mais de 24 horas.
- **Folhas (`ui.js`)**: uma folha aberta por cima de outra reaproveita a entrada do histórico (antes sobrava uma entrada e o Voltar parava "no nada"); uma entrada de folha que sobrou é pulada. A atualização automática não redesenha uma folha com alguém digitando ou ditando nela.
- **Ditado**: o limite do texto ditado passa a ser o do campo (60 mil caracteres na prévia do comentário; 4 mil nos campos da IA, como antes).
- **Celular**: os arquivos são `ui.js`, `app.js` e `prs.js` (telas de PRs e tarefas); o `Dockerfile` copia o novo.
