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
