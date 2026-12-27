# Planejamento e execução com o bc-harness

Uma interface para o plugin [bc-harness](https://github.com/beerandcodeteam/beer-and-code-harness) e o ralph: instalar,
planejar, executar fase por fase e entregar como PR, sem decorar comandos. Estado: etapas 0 a 3 feitas
(preparar, planejar, executar e entregar). As próximas são as etapas 4 e 5.

Base do estudo: versão 0.3.2, commit `2d4db21`. "Testado" quer dizer rodado no Linux com uma IA falsa no lugar do Claude,
sem gastar tokens. O que rodou com IA de verdade está em "Resultado da etapa 0". Nada foi testado no WSL.

## Como o plugin funciona

| Para | Comando | Gera |
|---|---|---|
| Projeto novo | `/bc-harness:init:project-description`, `user-stories`, `database-schema`, `project-phases` | `.spec/init/*.md`, nesta ordem |
| Melhoria | `/bc-harness:plan <descrição ou arquivo>` | `SPEC.md`, `PLAN.md` e `PHASES.md` em `.spec/features/<nome>/` |
| Contexto para as IAs | `/bc-harness:ai-context` | `AGENTS.md`, `CLAUDE.md` e `docs/agents/` |
| Execução | `ralph.sh <arquivo de fases>` | um commit por fase |

O que chamamos de sprint é uma fase (`## Phase N: título`). Para cada uma, o ralph abre uma sessão nova de IA e confere:
a sessão terminou (G0), escreveu algo (G1, só um sinal), os testes passam (G2) e outra IA confirma cada task (G3). Se algo
reprova, tenta de novo, até 3 vezes. No limite de uso, espera e retoma.

## O que já existe e será reaproveitado

| Peça | Onde |
|---|---|
| Conversa com a IA por `claude -p` e `--resume`, com cancelamento | `remote_ai.rs`, `investigate.rs` |
| Texto formatado na tela | `Markdown.tsx` |
| Terminal embutido, como alternativa | `terminal.rs` |
| Trabalho, etapas, PR e limpeza | `ai_sessions.rs`, `work.rs`, `work_ship.rs`, `work_clean.rs` |
| Processo longo com saída ao vivo e cancelamento do grupo | `compose_run.rs` |
| Plugins do Claude instalados | `agent_skills/places.rs` |
| Diagnóstico do ambiente | `doctor.rs` |
| Consumo e limites das assinaturas | `ai_usage.rs`, `ai_usage/limits.rs` |
| Avisos do sistema e app na bandeja | `notice.rs`, `lib.rs` |

## Decisões

1. **O plugin original, sem fork.** O app não reescreve comandos, prompts nem o ralph. Correções vão para o repositório deles.
2. **Versão testada.** O app baixa o plugin no commit que testamos, para a própria pasta de dados, e usa essa cópia nas sessões
   que abre (`--plugin-dir`) e no ralph. Não mexe no plugin que a pessoa já tem. Instalar no Claude Code, para usar fora do app,
   é um botão à parte.
3. **O estado vem dos arquivos.** `.spec/` e `.phases/state/` são a verdade; o banco guarda só vínculos e histórico.
4. **Planejar é uma conversa no app,** ao lado dos documentos que vão surgindo. O terminal embutido fica como alternativa, na mesma
   sessão (`claude --resume`).
5. **Executar exige aceite.** O ralph roda a IA sem pedir confirmação e com acesso total ao computador. A tela diz isso
   antes de cada execução, sem opção de "não perguntar mais".
6. **Nunca na branch principal.** O ralph commita na branch atual, então o app sempre cria ou escolhe uma branch de trabalho.
7. **Nada sai do computador.** O app não faz push nem abre PR sozinho; isso continua no fluxo de entrega que já existe.
8. **Uma execução por projeto** e nenhuma retomada automática quando o app abre.

## Telas

Um item **Planejamento** no projeto, com três partes.

**Preparar.** Aparece enquanto faltar algo: Claude Code, plugin, `bash`, Git, comando de teste. Cada item tem a correção ao
lado. Codex é opcional e serve só para executar; planejar exige o Claude Code.

**Planos.** O plano do projeto (`.spec/init`) e um cartão por melhoria (`.spec/features/*`).
- Cada documento: pronto, faltando ou desatualizado. "Desatualizado" recalcula o sha256 gravado na linha 3, como o `/init` faz.
- Um botão em destaque com o próximo passo. O app chama direto o comando daquela etapa, e não o `/init` geral, que depende
  da ferramenta `SlashCommand`, que não existe na versão atual do Claude Code.
- Ler e editar os documentos. Ao editar um arquivo de fases com progresso, avisa antes: qualquer mudança zera o progresso.
- **Nova melhoria:** o texto vai para um arquivo, e o caminho dele é passado ao `/plan`.

**Conversa.** Abre ao começar uma etapa, com os documentos ao lado.
- Mostra a mensagem da IA formatada, um campo de resposta e o atalho **Aceitar as recomendações**, que só preenche o campo: a pessoa
  lê e envia. Nas aprovações do `/plan`, o atalho é **Aprovar**.
- Enquanto a IA trabalha, mostra a atividade atual e o tempo, com **Cancelar**.
- Sem resposta no prazo, para a chamada e oferece **Tentar de novo**, na mesma sessão. O que foi digitado não se perde.
- A etapa só aparece como pronta quando o documento existe no disco e passa na conferência do app. A pessoa pode continuar a conversa
  depois disso, para ajustar.
- Fechar o app não perde a conversa: a sessão fica guardada e continua quando a pessoa responder. Nada é reenviado sozinho.
- **Abrir no terminal** continua a mesma sessão lá. Enquanto isso, o campo do app fica bloqueado.

**Execução.** Antes: IA, fases, comando de teste, onde rodar e o aceite. Durante: fases, tasks, verificações, ciclo,
tempo, atividade atual e log. Depois: resultado, motivo da falha e a próxima ação.
- **Só a próxima fase** é o padrão (`--to N`). "Todas as que faltam" é a outra opção.
- **Parar** avisa que o trabalho da fase atual fica sem commit. Em seguida oferece ver o diff, guardar em commit ou descartar.
  Descartar lista os arquivos, pede confirmação e os guarda no stash do Git, em vez de apagar.

## Onde rodar

| | Branch na pasta do projeto | Worktree |
|---|---|---|
| Dependências, `.env` e containers | os que já estão lá | é preciso preparar |
| Dá para usar o projeto enquanto roda | não | sim |
| Quando sugerir | Sail, ou testes que dependem do Docker | projeto que testa sem containers |

A primeira versão tem só a branch na pasta do projeto: funciona nos dois casos e evita preparar dependências. Worktree fica
para a etapa 4.

## Antes de cada execução

O Rust confere tudo de novo, mesmo que a tela já tenha conferido:

1. Cópia do plugin no commit testado, sem alteração, e a IA escolhida instalada.
2. Nenhuma outra execução no projeto. O ralph não tem trava própria e apaga `.phases/` ao iniciar.
3. Branch de trabalho, diferente da principal.
4. Pasta limpa. Se só os documentos do plano estiverem sem commit, oferece um commit apenas deles. Se houver mais, lista e para.
5. `/.phases/` no `info/exclude` do diretório **comum** do Git (`git rev-parse --git-common-dir`).
6. Logs da execução anterior copiados para a pasta de dados do app, sem os segredos reconhecidos.
7. `--engine` sempre informado (o padrão do ralph é Codex) e variáveis `RALPH_*` herdadas removidas.

## O que os testes mostraram

- **Worktree:** o ralph grava o exclude na pasta privada da worktree, que o Git não lê. Se nunca rodou no repositório, os
  arquivos de `.phases/` entram no commit da fase, e a execução seguinte é recusada por pasta suja. Com a linha gravada antes
  no diretório comum, nada de `.phases/` foi commitado e a segunda execução continuou da fase certa.
- **Parar:** sinal só no processo principal esperou a sessão da IA acabar (11 s, numa sessão falsa de 15 s). No grupo, parou
  na hora. Nos dois casos sobrou trabalho sem commit.
- **Morte à força:** `run.tsv` continua dizendo `running`. O app confere se o processo existe antes de acreditar. O mesmo
  vale para `waiting`, que o ralph não corrige ao sair.
- **Uma fase por vez:** `--to 1` e depois uma execução sem `--to` fizeram as duas fases, sem repetir a primeira.
- **Suíte do ralph:** 482 verificações passaram. As 8 que falharam são da auditoria de segurança e dependem do `jq`, que não
  está instalado nesta máquina.

## Resultado da etapa 0

Projeto descartável em Node, com Claude Code 2.1.355 e Sonnet 5.6, numa caixa que só escrevia no projeto e nos dados do Claude.

- **Planejar:** o `/plan` gerou os três documentos, com as duas fases pedidas, em cerca de 1min40 de IA e US$ 0,45
  equivalentes (numa assinatura isso é cota, não cobrança).
- **Planejar sem terminal funciona.** Com `claude -p`, `AskUserQuestion` não existe, e o `/plan` pergunta em texto e encerra a
  chamada. `--resume <sessão> -p "<resposta>"` continua dali. Foram três pontos de aprovação.
- **Executar:** as duas fases passaram na primeira tentativa, com um commit cada, em 19 s e 16 s. A suíte terminou verde. A
  implementação da fase 2 custou US$ 0,13; a sessão que confere não informa custo.
- **Parar na fase 2:** o sinal no grupo encerrou tudo em 2,7 s, sem processo órfão. O commit da fase 1 ficou; a edição da
  fase 2 sobrou sem commit. O ralph recusou retomar com a pasta suja, sem perder o progresso. Depois de descartar, pulou a
  fase 1 e terminou a 2.
- **Plano sem commit:** o ralph recusou iniciar, como previsto.
- **Logs:** os da fase 1 sumiram quando a segunda execução começou. É preciso copiá-los antes.
- **Fixar a versão:** um clone local no commit testado, passado em `--plugin-dir`, venceu a 0.3.0 já instalada, sem alterar a
  configuração. Adicionar esse clone como marketplace também instala, mas troca a origem de quem já usa o oficial e pode
  rebaixar a versão. O marketplace não aceitou um commit como referência.
- **Modelo:** `ANTHROPIC_MODEL` no ambiente escolheu o modelo das sessões de implementação.
- **`SlashCommand` não existe** nesta versão do Claude Code: o app deve chamar cada etapa direto, e não o `/init` geral.
- **Consumo:** todas as sessões do ralph e os subagentes do `/plan` ficam em `~/.claude/projects`, então dá para somar por
  execução a partir dali.

### Entrevistas sem terminal

Outro projeto vazio, um app fictício de empréstimo de livros, com uma segunda IA respondendo no lugar da pessoa. Todas as chamadas
foram `claude -p` com `--resume`, sem `--dangerously-skip-permissions`.

| Comando | Idas e vindas | Tempo de IA | US$ equivalentes |
|---|---|---|---|
| `init:project-description` | 4 | 75 s | 0,38 |
| `init:user-stories` | 3 | 97 s | 0,40 |
| `init:database-schema` | 2 | 64 s | 0,31 |
| `init:project-phases` | 2 | 163 s | 0,57 |
| `plan` (repetido sem acesso total) | 4 | 111 s | 0,49 |

- **As entrevistas funcionam bem em texto.** As perguntas vêm numeradas e em lote, quase sempre com recomendação. Respostas como "ok nas
  sugestões" ou "1a 2a" foram entendidas.
- **Os documentos saíram completos:** 17 histórias, 5 tabelas e 42 tarefas em 6 fases. Conferi à parte os carimbos, o formato dos
  títulos, os critérios de aceite e o vínculo de cada história com uma tarefa.
- **O formato das perguntas varia** entre chamadas. A tela deve ser uma conversa com campo de resposta e um atalho "Aceitar as
  recomendações". Botões por pergunta dependeriam de adivinhar o texto.
- **O fim não é marcado.** A última mensagem só deixa de perguntar. Quem diz que a etapa acabou é o documento no disco, conferido pelo app.
- **Permissões:** `--permission-mode acceptEdits --permission-prompts none` basta para gerar os documentos, mas bloqueia as
  conferências por shell, e a IA passa a conferir lendo. Com a caixa do próprio Claude Code (`sandbox.enabled` e
  `autoAllowBashIfSandboxed`), elas rodaram; só um comando com `eval` foi negado. No Linux ela usa `bubblewrap` e `socat`, que estão
  instalados nesta máquina.
- **Uma chamada travou** por mais de 2 minutos sem responder, a da IA que fazia o papel da pessoa. A causa não foi apurada. O app precisa
  de prazo, cancelamento e "tentar de novo" na mesma sessão.
- **Custo é acumulado:** com `--resume`, `total_cost_usd` traz o total da conversa, e não o da última resposta. Somar conta em dobro.

É um projeto minúsculo: tempo e custo não servem de previsão para um real. Não foram exercitados: o menu
de perguntas no terminal, reprovação e ciclo de correção, espera por limite de uso, Codex e Sail.

## Dados

- `harness_talks`: projeto, etapa, melhoria, sessão do Claude, situação e último custo acumulado. As mensagens são lidas do histórico do
  próprio Claude Code, sem cópia no banco.
- `harness_runs`: projeto, trabalho, arquivo de fases e seu hash, IA, fases pedidas, comando de teste, branch, commit inicial e
  final, início, fim, resultado e motivo.
- A execução cria um trabalho em `ai_agent_sessions`. `worktree_path` é a própria pasta do projeto, então a limpeza **nunca**
  pode remover essa pasta. Isso é conferido no Rust.
- O painel lê `run.tsv` e `live.tsv` a cada segundo. Na fase atual, `live.tsv` vale mais. Com Codex não há progresso por task
  antes do G3, e a tela diz isso.

## Etapas

**0. Provar com IA de verdade (feita).** Num projeto pequeno de teste: planejar uma melhoria, executar duas fases, parar no meio e
retomar. Medir tempo e consumo. Confirmar também os itens de "A confirmar". Sem isso, a etapa 1 não começa.

**1. Preparar e planejar (feita).** Instalação, checagens, lista de planos, estado dos documentos, leitura, edição e a conversa.
Pronta quando dá para sair de uma ideia até o `PHASES.md` sem digitar comando nem abrir o terminal, inclusive fechando o app no meio.

**2. Executar (feita).** Checagens, aceite, painel, parar, retomar, histórico e aviso ao terminar, falhar ou esperar o limite. Pronta
quando uma execução interrompida de qualquer jeito é retomada sem perder commit nem arquivo.

**3. Ligar ao resto (feita).** Trabalho, revisão e PR; começar por tarefa ou issue; consumo por execução. Texto de issue é conteúdo de
fora: aparece inteiro e editável antes de ir à IA.

**4. Ampliar.** Worktree com preparo de dependências, WSL e o consumo de worktrees, que hoje cai em "Sem projeto".

**5. Segurança e celular (feitas).** Auditoria de segurança e acompanhamento das execuções pelo celular.

**6. Depois, com seu plano.** Planos da equipe.

## Testes que não podem faltar

Todos com uma IA falsa, como na suíte do ralph.

- Conversa: chamada que trava, cancelamento, falha no meio, app fechado durante a resposta e dois envios seguidos. Nenhum deles perde a
  sessão nem deixa processo órfão.
- As chamadas da conversa nunca levam `--dangerously-skip-permissions`.
- Etapa sem documento, ou com documento fora do formato, não aparece como pronta.
- Leitura do estado: arquivo pela metade, ausente, status desconhecido, processo morto, PID reaproveitado por outro programa.
- Pasta suja, branch principal, cópia do plugin alterada e segunda execução são recusadas no Rust.
- O commit do plano leva só os documentos do plano.
- Parar encerra o ralph e a IA, sem processo órfão. Fechar o app também.
- O exclude é gravado uma vez, também a partir de uma worktree.
- Limpar um trabalho feito na pasta do projeto não apaga a pasta.
- Nome de arquivo, comando de teste e texto da melhoria não viram comando de shell por acidente.
- Segredos não vão para o histórico.

## A confirmar

- **Login.** A Anthropic restringe oferecer o login do claude.ai em produtos de terceiros sem aprovação prévia. Não achei regra sobre um app
  que chama a CLI com o login da própria pessoa, que é o que já fazemos hoje.
- **Projeto Laravel sem Docker.** Basta existir `vendor/bin/sail` para o ralph e o hook do plugin exigirem o Sail. Há um
  [PR aberto](https://github.com/beerandcodeteam/beer-and-code-harness/pull/9). Até lá, o app avisa. Informar o comando de teste
  libera a verificação dos testes, mas o hook continua bloqueando `php` e `composer` no computador. A tela avisa que o projeto usa Sail.

## Como a etapa 1 ficou

O código está em `src-tauri/src/harness/` (`kit` a cópia do plugin, `docs` os documentos, `talk` a conversa, `history` as mensagens) e em
`src/PlanningTab.tsx`, `HarnessTalk.tsx` e `HarnessDocs.tsx`. Só no Linux; nos outros sistemas a aba explica isso.

- **Cópia do plugin:** baixada do GitHub pelo commit e conferida por um hash de todos os arquivos antes de cada chamada. Para trocar de
  versão, mude `COMMIT`, `DIGEST` e `VERSION` em `kit.rs` depois de testar.
- **Sessão:** o app escolhe o id (`--session-id`) antes da primeira chamada, então nem uma chamada que trava no começo se perde.
- **Prazo:** 10 minutos sem nenhum sinal. O texto chega aos poucos (`--include-partial-messages`), então uma resposta longa não cai nele.
- **Tentar de novo:** se a mensagem já tinha chegado ao Claude, o app pede para continuar; se não, manda a mesma.
- **Sem `bubblewrap` ou `socat`:** a conversa segue, com os comandos da IA bloqueados e a conferência por leitura. Preparar mostra o comando
  de instalação, como opcional.
- **Fora da conversa:** MCPs da pessoa, publicação de artefatos e agendamentos. Planejar não precisa deles.
- **Prova com IA de verdade:** num projeto descartável, uma melhoria foi do pedido ao `PHASES.md` conferido em 4 chamadas e cerca de 1min50,
  com um cancelamento no meio e a retomada na mesma sessão (equivale a US$ 0,45).
- **App e terminal:** a sessão criada no app abriu no terminal, recebeu uma mensagem lá e voltou com as duas lembradas. Uma conversa aberta
  no terminal só volta quando ele fecha.
- **No banco:** além do vínculo, fica a última mensagem ainda sem resposta, para o "Tentar de novo".
- **Pedido da melhoria:** vira um arquivo em `.spec/requests/`.

## Como a etapa 2 ficou

O código está em `src-tauri/src/harness/run.rs` e `src/HarnessRun.tsx`, com os textos em `harnessRun.tsx`.

- **Se o app cair:** ele segura uma ponta da entrada do processo. Quando ela fecha, uma vigia encerra o ralph, a IA e o que ela abriu.
- **Parar:** pede ao grupo inteiro para sair e só força depois de 6 segundos.
- **Progresso:** o ralph esquece o que fez ao rodar outro plano. O app guarda as fases prontas de cada execução e retoma com `--from`. Tarefa
  marcada no próprio arquivo não conta como plano novo.
- **Refazer a fase 1:** `--from 1` não limpa o progresso do ralph, e ele a pularia. O app remove `.phases/.progress` nesse caso.
- **Branch:** recusa a principal e as protegidas no app. Sugere a da última execução do plano, ou `feat/<melhoria>`.
- **Primeiro commit:** sem nenhum commit não há de onde criar a branch. A tela avisa e oferece fazer o primeiro, só com os documentos do
  plano. Se houver outros arquivos, a pessoa faz pela aba Git.
- **Pasta do projeto:** precisa ser a raiz do repositório, porque o ralph commita tudo a partir dela.
- **Enquanto roda:** conversas e edição de documentos daquele projeto ficam bloqueadas, porque entrariam no commit da fase.
- **Registros:** ficam em `harness-runs/<id>` na pasta de dados do app, sem os segredos reconhecidos.
- **Teste com o ralph verdadeiro e uma IA falsa,** sem gastar cota:
  `SHEEPDESK_RALPH=<cópia>/scripts/ralph.sh cargo test ralph_de_verdade -- --ignored`

**Ainda não provado:** Codex, projeto com Sail e espera real pelo limite de uso (só com o ralph falso).

## Como a etapa 3 ficou

A ligação está em `src-tauri/src/harness/job.rs`; o que muda para trabalhos na pasta do projeto, em `ai_sessions.rs` (`at_home`,
`at_hand`, `idle`) e `work_clean.rs`.

- **Um trabalho por branch:** a primeira execução cria o trabalho e as seguintes, na mesma branch, continuam nele. Depois de mesclado,
  a próxima execução cria outro. Dali em diante valem a revisão, o PR e o CI que os outros trabalhos já têm.
- **Pasta do projeto:** o app recusa removê-la, com qualquer aceite, também por atalho de pasta ou quando o projeto é ele mesmo uma worktree.
- **Outra branch:** se a pasta não está na branch do trabalho, a tela diz isso, e testes, commit e terminal ficam bloqueados. O PR ainda pode
  ser enviado, porque sai da branch.
- **Enquanto o ralph roda:** commit, testes, merge, limpeza, envio e reabrir a IA são recusados naquele trabalho. O merge é recusado para
  qualquer trabalho do projeto, porque troca a branch da pasta.
- **Testes:** se passaram na última fase, valem para o commit que o ralph deixou. A conferência dele não conta como a revisão do trabalho.
- **Permissão:** o acesso total é só do ralph. Reabrir a IA no trabalho volta a pedir confirmação.
- **Destino do PR:** a branch de onde a de trabalho partiu; se ela já existia, a principal.
- **Tarefa ou issue:** "Começar com IA" ganhou "Planejar em fases". O pedido abre inteiro e editável, e o texto da issue vai marcado como dado
  de terceiros. Antes de executar, a tela lembra de onde o plano veio: ele será seguido com acesso total ao computador.
- **Consumo:** soma as sessões abertas na pasta durante a execução cuja primeira mensagem é do ralph, com os subagentes. Ao trocar a versão do
  plugin, confira `asked_by_ralph`. Em duas sessões reais do Claude, a conta bateu com uma soma feita à parte.

**Primeiro uso num projeto real:** um projeto novo saiu da ideia às 14 fases prontas, com 98 tarefas, em 2h13. Duas fases precisaram de um
ciclo de correção. O comando de teste ficou vazio, porque o projeto ainda não tinha código quando a execução começou, e o ralph só o procura
no começo: nenhuma fase rodou os testes. Continua assim por escolha; num projeto novo, preencha o comando antes de executar.

**Ainda não provado:** consumo com Codex e o caminho até um PR de verdade a partir de uma execução.

## Como a auditoria de segurança ficou

O código está em `src-tauri/src/harness/security.rs` e `src/HarnessSecurity.tsx`. Só no Linux, com Docker. Tudo fica em `.spec/security/`,
fora do Git.

- **Cinco passos:** mapear a aplicação, preparar o ambiente isolado, auditar, decidir e corrigir. Mapa e decisões são conversas no app; o
  ambiente é preparado no terminal, porque a IA precisa do Docker e a pessoa autoriza os comandos e aprova no fim.
- **Auditar:** `ralph --profile security`. O app sobe o ambiente, roda e derruba tudo no fim, também ao parar ou se o app cair. Exige pasta
  limpa, ambiente aprovado e sem mudança depois da aprovação, e o aceite de que o projeto é da pessoa ou ela tem autorização.
- **Decidir:** a tela agrupa os problemas pela causa. A escolha só preenche a resposta da conversa; quem grava a decisão é o plugin.
- **Corrigir:** é uma execução comum do ralph sobre `FIXES.md`, numa branch de trabalho.
- **Bloqueio da IA:** o Claude pode se recusar a escrever ataques de teste. O ralph repetiria o pedido; o app para e explica, e a parte
  continua como não auditada. Ele reconhece isso pelo campo `safety_stops` do registro da sessão.
- **Revisar sem atacar:** a partir do mapa, abre um plano comum que compara o código com as regras de acesso confirmadas.
- **Permissões da conversa:** só os conferidores `check-surface.sh` e `check-triage.sh` da cópia do plugin são liberados de antemão.
- **Docker 29:** ele escreve `invalid IP` em redes isoladas, e `check-sandbox.sh --live` reprova um ambiente correto. O app põe na frente do
  `PATH`, só naquele terminal, um `docker` que tira esse texto de `docker network inspect`. Remova quando o plugin tratar o caso.
- **Ao trocar a versão do plugin:** rode `chave_igual_a_do_plugin`, que confere as chaves dos achados com as do plugin.

**Prova com IA de verdade,** num projeto descartável com duas falhas plantadas:
- **Mapa:** 26 itens em 15 partes, e já apontou as duas falhas (equivale a US$ 0,63).
- **Ambiente:** criado, conferido e aprovado (US$ 0,72).
- **Auditoria:** **não chegou ao fim.** A proteção do Claude interrompeu a primeira parte tentada, e o teste parou ali.
- **Decisão:** testada sobre um resultado escrito à mão, a partir da leitura do código, sem ataque (US$ 0,53).
- **Correção:** o ralph fechou a falha escolhida em 25 s, com teste e um commit, e não mexeu na que teve o risco aceito.

**Ainda não provado:** uma auditoria completa com IA de verdade, com o Claude ou com o Codex.

## Paradas para aprovação

O plano pode pedir que a pessoa aprove algo entre duas fases. O ralph não para nisso: segue, a IA se recusa a mexer, a
conferência reprova e ele gasta os três ciclos. Aconteceu no pokemonidle, na fase 6 da identidade visual.

- **Como o app reconhece:** pelo texto do `PHASES.md` (`harness/stops.rs`), porque o plugin não define um formato. Um engano só
  mostra um aviso a mais: a pessoa sempre pode executar. Uma parada escrita só no `PLAN.md` ou de um jeito muito diferente passa.
- **O que sabe da aprovação:** se o plano diz em que arquivo ela fica, se ele existe. O conteúdo quem confere é a própria fase.
- **Na tela:** "Até a parada" em **Quantas**, aviso antes de passar por ela, aviso durante, e "espera a sua aprovação" no lugar
  de "falhou". O app nunca aprova pela pessoa.

## Fora desta versão

Executar sem o aceite, várias execuções no mesmo projeto, abrir PR sozinho, Cursor e Gemini, Windows sem WSL e editar os
prompts do plugin.

## Contribuir de volta

Enviar ao repositório deles a correção do exclude em worktree (usar `--git-common-dir`). É pública, então só com o seu "sim".

O mesmo vale para o `invalid IP` do Docker 29 em `check-sandbox.sh`.
