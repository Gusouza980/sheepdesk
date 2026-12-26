# Trabalhar numa tarefa com IA

Da tarefa, pedir que a IA faça o trabalho, escolhendo antes como ele será feito, e guardar na própria tarefa o que saiu dali. As
três etapas estão prontas.

## O que já existe

| Peça | Onde | O que falta |
|---|---|---|
| Ícone de brilho no cartão | `Board.tsx`, `LaunchSession.tsx` | Só um ícone. Abre a Central de IAs e tira a pessoa da tarefa |
| Pedido com título e descrição, editável | `ai_work_prompt` em `work.rs` | Nada |
| Worktree e branch novas | `create_session_sync` em `ai_sessions.rs` | É o único modo. Não dá para usar a pasta do projeto |
| Trabalho na pasta do projeto | `at_home`, `at_hand` e `idle` em `ai_sessions.rs`, criados para o ralph | Usar também fora do ralph |
| Conversa com o Claude dentro do app | `harness/talk.rs` | Só serve ao Planejamento |
| Aviso de que a IA parou | `terminals.ts` | É um palpite: 12 segundos sem saída no terminal |
| Testes, revisão, teste na prática e PR | `WorkDetail.tsx`, `ShipDialog.tsx`, `work_ship.rs` | Nada |
| Link do trabalho no cartão | `WorkChip` | O PR fica no trabalho. Se ele é limpo, a tarefa não guarda nada |

## Decisões

1. **O trabalho continua sendo um só.** É a sessão de IA que já existe (`ai_agent_sessions`), com revisão e PR. A tarefa ganha uma forma melhor
   de começar, acompanhar e fechar, não uma segunda entidade.
2. **O fluxo são escolhas, não um roteiro livre.** Instruções à parte vão no pedido, que é texto livre.
3. **Claude na conversa do app; Codex, Cursor e Gemini no terminal,** como hoje. Neles o aviso continua sendo um palpite, e a tela diz isso.
4. **Quem faz o commit é o app, não a IA.** Assim a pessoa escolhe se quer commit. É um pedido, não uma trava: a IA consegue escrever no
   `.git`. Por isso o app confere a branch e o último commit ao fim de cada resposta e avisa se mudaram.
5. **Push e PR só com confirmação.** Nenhuma opção do fluxo envia algo sozinha.
6. **Tudo no fim é opcional.** Fechar a tela sem escolher nada não perde o trabalho.
7. **Nada recomeça sozinho** quando o app abre.

## 1. Começar

O cartão ganha o botão **Trabalhar com IA**. Se a tarefa já tem um trabalho aberto, o botão leva a ele; começar outro é uma opção à parte.

A tela mostra, nesta ordem:

**O pedido.** Título e descrição, com as regras da equipe quando há. Editável por inteiro. Mudar o pedido não muda a tarefa.

**Onde trabalhar.**

| Opção | O que acontece | Cuidados |
|---|---|---|
| **Worktree separada** (padrão) | Branch nova numa pasta à parte. O projeto fica livre | A pasta nasce sem dependências e sem `.env` |
| **Branch nova na pasta do projeto** | Cria a branch e troca para ela | Recusa se houver mudanças sem commit |
| **Branch atual** | Trabalha onde o projeto está, inclusive na `main` | Recusa se houver mudanças sem commit. Na principal ou numa protegida, pede um aceite a cada vez e avisa que não haverá PR |

Na pasta do projeto só roda um trabalho por vez, contando o ralph.

**Ao terminar.** Cada item liga ou desliga:
- rodar os testes, com o comando à vista;
- fazer commit, com a mensagem sugerida no fim. Com os testes ligados, só se eles passarem. Na pasta do projeto, pede confirmação antes, com a
  lista de arquivos;
- iniciar o cronômetro da tarefa ao começar e parar no fim. Há um só cronômetro no app: se outra tarefa estiver contando, a tela avisa que
  ela vai parar. Hoje ele começa no clique do ícone, mesmo que a pessoa desista; passa a começar só depois de confirmar.

**IA, modelo e permissões.** Acesso total ao computador pede um aceite a cada vez.

**Um resumo do que vai acontecer,** em uma frase por passo, muda junto com as escolhas. Por exemplo: "Cria a branch `task/12-corrige-o-login`
a partir da `main`, numa pasta separada. O Claude trabalha. O app roda `npm test` e faz o commit. Nada é enviado."

As escolhas ficam guardadas por projeto. Os aceites, nunca. **Planejar em fases** continua aqui, para o que é grande demais.

## 2. Acompanhar

O cartão mostra um estado, e clicar nele abre a conversa sem sair das tarefas.

| Estado | Quando | Avisa |
|---|---|---|
| **Trabalhando** | A IA está respondendo, ou o app roda os testes | Não |
| **Precisa de você** | A IA fez uma pergunta, ou parou sem dizer que terminou | Sim |
| **Terminou** | A IA disse que terminou, e os passos do fluxo acabaram | Sim |
| **Falhou** | Erro, limite de uso, travamento ou testes que não passaram | Sim |
| **Parado** | A pessoa cancelou, ou o app fechou no meio | Não |

**Como saber se terminou ou perguntou.** A CLI só informa que a resposta acabou, não o que ela significa. O app pede que a IA feche cada resposta
com um bloco curto: `terminou`, `pergunta` ou `impedido`, mais o resumo. O bloco não aparece na conversa. Sem ele, ou fora do formato, o estado é
**Precisa de você**: na dúvida, o app nunca diz que terminou.
- `impedido` também é **Precisa de você**, com o motivo. **Falhou** fica para erro da chamada e testes que não passaram.
- Vale só o último bloco, e só se for a última coisa da resposta. A IA pode citar um bloco no meio do texto.
- O resumo é sempre o da tarefa inteira, não o da última resposta. Sem pedir isso, uma pergunta simples no fim apaga o resumo do trabalho.
- Os passos ao terminar só rodam de novo se os arquivos mudaram desde a última vez.

"Terminou" é o que a IA diz. A tela mostra ao lado o que o app conferiu: arquivos mudados e testes.

**Na conversa:** responder, cancelar, tentar de novo e abrir no terminal, na mesma sessão, como no Planejamento.

### O cartão anda sozinho

| Quando | Vai para |
|---|---|
| O trabalho começa, ou a pessoa pede ajustes | **Em andamento** |
| A IA terminou e os passos do fluxo passaram, ou o PR foi aberto | **Em revisão** |
| A pessoa aprova o resultado, ou o PR é mesclado | **Concluído** |

- **Pergunta, falha ou parada não movem o cartão.** Ele fica em Em andamento, com o estado à vista.
- **Aprovar com PR aberto:** o cartão espera o merge, porque a mudança ainda não entrou. Dá para concluir na hora, por escolha.
- **PR mesclado fora do app:** o cartão anda quando o app lê o PR, não no instante do merge.
- **A mão da pessoa vale mais.** Se ela mover o cartão durante o trabalho, o app não o traz de volta. Só começar ou pedir ajustes o move de novo.
- **Dá para desligar** na tela de início, junto com as outras escolhas do projeto. Vem ligado.
- Concluir para o cronômetro da tarefa, como já acontece.

Hoje só parte disso existe: iniciar o cronômetro leva o cartão para Em andamento, e o trabalho entregue oferece concluir a tarefa num clique.

## 3. Fechar

A tela final mostra o resumo da IA, os arquivos com o diff, os testes e o consumo. Abaixo, as ações, todas opcionais:

- **Abrir o PR:** o fluxo que já existe. Some quando o trabalho foi feito na branch principal.
- **Salvar o PR na tarefa:** também é uma opção marcável na própria janela do PR.
- **Salvar o resumo na tarefa:** abre o texto para editar antes.
- **Pedir ajustes:** volta à conversa.
- **Testar na prática** e **Revisar com outra IA:** os que já existem.
- **Fazer commit,** se ainda não foi feito.
- **Aprovar:** conclui a tarefa, ou espera o merge se há um PR aberto.

### Resultado, na tarefa

Um campo separado da descrição, para não misturar o que se pediu com o que foi feito.
- **PRs:** número, título, link e estado. Uma tarefa pode ter mais de um. O estado é relido enquanto o trabalho existe.
- **Resumo:** o que mudou, como foi feito e o que ficou de fora. Texto livre, editável depois.
- Continua lá se o trabalho for limpo. No cartão aparece só o número do PR.

O resumo vem do bloco final da IA, sem outra chamada. O app tira os segredos que reconhece antes de salvar.

## Permissões

A IA precisa editar arquivos e rodar comandos sem ninguém para autorizar cada um. O ponto de partida é o do Planejamento: a proteção do Claude Code
(`sandbox`), que limita a escrita à pasta e controla a rede. O que se sabe que vai incomodar:

- **Docker e Sail:** não funcionam de dentro da proteção (confirmado na etapa 0). O app roda os testes por fora, como já faz nos trabalhos.
- **Instalar dependências:** bloqueado por padrão. Liberar só o endereço do registro (`network.allowedDomains`) resolveu com o npm. A tela de início
  ganha a opção **Permitir instalar dependências**, com a lista de endereços à vista. PHP e Python ainda precisam ser testados.
- **Sem a proteção no computador** (e no Windows, até ser testado), o trabalho abre no terminal, onde a pessoa autoriza os comandos.

Rodar os testes executa código que a IA acabou de escrever, fora da proteção. Já é assim nos trabalhos de hoje, mas aqui pode acontecer sem um
clique na hora: a tela de início diz isso ao lado da opção.

Uma tarefa que veio de issue traz texto de outras pessoas. Ele continua marcado como dado, e o acesso total não é oferecido nesse caso.

## Dados

- **`ai_session_talks`:** uma linha por trabalho com conversa: sessão do Claude, estado, bloco final, mensagem sem resposta, erro e custo.
- **`ai_session_work`** (JSON que já existe): o modo, os passos escolhidos e o commit de partida.
- **`tasks.result`:** JSON com os PRs e o resumo. Some junto com a tarefa. Mudar a tarefa de projeto mantém o resumo e os links.
- **`tasks.issue`:** número e link. Hoje a tarefa só é reconhecida como vinda de issue pelo formato do título e da descrição (`taskLaunch` em
  `job.ts`): basta editar um deles para o texto deixar de ser marcado como de terceiros. As tarefas que já existem são reconhecidas uma vez, por
  esse mesmo formato.
- **Preferências do fluxo:** por projeto.

O motor da conversa sai de `harness/talk.rs` para um módulo comum, com o Planejamento passando a usá-lo. É a mudança mais delicada, porque mexe em
algo que já funciona. Os testes de lá precisam passar sem alteração.

**O commit de partida é necessário:** a etapa de um trabalho compara a branch com a base. Na branch atual as duas são a mesma, e depois do commit o
app diria que nada mudou.

## Etapas

**0. Provar com IA de verdade (feita).** O bloco final funciona e o caminho da etapa 2 fica como está. Veja "Resultado da etapa 0".

**1. Começar do cartão (feita).** Botão, tela com pedido e fluxo, os três lugares de trabalho e as preferências. A IA ainda abre no terminal. Pronta quando
uma tarefa pode ser feita na `main`, numa branch ou numa worktree, e o trabalho mostra as mudanças certas nos três.

Como ficou, e o que mudou em relação ao desenho:
- **O cartão já vai para Em andamento ao começar,** se a opção estiver ligada. O resto do movimento fica para as etapas 2 e 3.
- **"Ao terminar" ainda não aparece na tela:** com a IA no terminal, o app não sabe quando ela acabou. Entra na etapa 2.
- **Branch atual que é a principal ou protegida:** a tela do trabalho troca o PR por **Fazer commit**, e a limpeza não oferece apagar a branch.
- **Uma IA por vez na pasta do projeto** vale enquanto o terminal dela está aberto, mesmo que já tenha terminado. O ralph também espera por ele.
- **Acesso total recusado para issues** vale também quando se começa direto da lista de issues, não só do cartão.
- **As escolhas por projeto** ficam guardadas na tela (`localStorage`), e não no banco.
- **Limite:** na branch atual, as mudanças são contadas desde o commit de partida. Commits de outras pessoas trazidos depois entram na conta.
- **Não verificado:** a janela real do app e o Windows.

**2. Conversa e estados (feita).** Motor comum, conversa a partir do cartão, estados, avisos, os passos ao terminar e o cartão que anda sozinho. Pronta quando o app diz a verdade
sobre o estado mesmo com queda, cancelamento e app fechado no meio.

Como ficou, e o que mudou em relação ao desenho:
- **Motor comum** em `claude_talk.rs`; a conversa da tarefa em `work_talk.rs`, tela em `WorkTalk.tsx`. Os testes do Planejamento passaram sem mudança.
- **A conversa abre por cima do quadro.** Só com o Claude, no modo com proteção e no Linux. Nos outros casos a tela explica e abre no terminal.
- **Também dá para escolher o terminal** com o Claude. A escolha fica guardada por projeto.
- **O cronômetro conta só enquanto a IA trabalha.** Ao responder, ele só volta se nenhum outro estiver ligado.
- **Testes vêm desligados na worktree,** que nasce sem dependências, e ligados na pasta do projeto quando o app acha o comando.
- **Se os testes mudarem arquivos,** o commit também pede confirmação na worktree, para não levar o que eles deixaram para trás.
- **Todo commit feito pela tela confere os arquivos:** se mudaram depois da lista, é recusado.
- **PR aberto ou mesclado só move o cartão na virada,** para um ajuste em andamento não voltar sozinho para a revisão. O quadro lê os PRs abertos
  no máximo a cada 5 minutos, quando está à vista ou volta ao foco.
- **Aprovar e concluir** já existe na conversa, de forma simples. A tela final é a etapa 3.
- **O modelo da IA** passou a ser uma lista, aqui e nas outras telas que começam uma IA.
- **Com IA de verdade** (Sonnet, projeto pequeno): quatro mensagens em duas conversas, cerca de US$ 0,22. Tarefa clara, ajuste, tarefa vaga e
  confirmação do commit saíram como no desenho.
- **Não verificado:** a janela real do app, a ida ao terminal e a volta, instalar dependências pela tela, Sail, PR de verdade e limite de uso no meio.

**3. Fechar e guardar (feita).** Tela final e o campo Resultado. Pronta quando o PR e o resumo continuam na tarefa depois de limpar o trabalho.

Como ficou, e o que mudou em relação ao desenho:
- **A tela final é a própria conversa,** ao lado das mensagens: resumo, mudanças, testes, o que guardar e o próximo passo. O PR, o teste na prática e a
  revisão por outra IA abrem por cima dela, com as janelas que já existiam. O que elas pedem para corrigir vai para o campo de resposta, sem enviar.
- **Guardar também existe na Central de IAs,** para os trabalhos feitos no terminal. Sem conversa não há resumo da IA, e a pessoa escreve o texto.
- **Salvar o PR ao abri-lo** vem marcado e lembra a última escolha. Se guardar o link falhar, o PR já saiu, e o aviso diz só isso.
- **O estado do PR acompanha o do trabalho** só se a pessoa guardou aquele PR. Depois da limpeza, fica o último estado lido.
- **O resumo salvo não muda sozinho** quando a IA faz um ajuste: a janela oferece trocá-lo pelo atual.
- **Dados:** `task_result.rs` e a coluna `tasks.result`. Segredos reconhecidos saem antes de gravar.
- **Não verificado:** a janela real do app e um PR de verdade.

Cada etapa é útil sozinha e ganha seu commit.

## Testes que não podem faltar

Com uma IA falsa, como no Planejamento.

- Mudança sem commit na pasta do projeto: os dois modos que a usam recusam, no Rust, e nada é alterado.
- Branch principal ou protegida sem o aceite: recusa no Rust.
- Dois trabalhos na mesma pasta, ou um trabalho e o ralph: o segundo é recusado.
- Trabalho feito na branch atual: as mudanças aparecem antes e depois do commit, e a limpeza não apaga a pasta nem a branch.
- Bloco final ausente, pela metade, repetido ou citado no meio do texto: nunca vira "Terminou" por engano.
- Testes que falham: sem commit, e o estado é "Falhou".
- Na pasta do projeto, nenhum commit sai sem confirmação, e ele é recusado se os arquivos mudaram depois da lista mostrada.
- Nenhuma opção do fluxo faz push.
- A IA faz um commit ou troca de branch por conta própria: o app percebe, avisa e não roda os passos ao terminar.
- Cartão movido pela pessoa durante o trabalho: o fim do trabalho não o move de volta. Pergunta e falha não o movem.
- Resultado: sobrevive à limpeza do trabalho, não toca na descrição e não guarda segredo reconhecido.
- Acesso total recusado quando a tarefa veio de issue, também depois de editar o título e a descrição.

## Resultado da etapa 0

Dez conversas com o Claude (Sonnet), num projeto pequeno em Node, cada uma na sua worktree e com a proteção ligada. 16 respostas, equivalentes a
US$ 1,31 da cota.

| Pergunta | Resultado |
|---|---|
| Fecha com o bloco? | Sim, nas 16 respostas, todas no formato certo, também na quarta mensagem da mesma conversa |
| Um bloco citado no texto confunde? | Não. O último era o verdadeiro |
| Tarefa vaga | As 3 fizeram perguntas e não mudaram nenhum arquivo |
| Tarefa que não dá para concluir | As 2 disseram "impedido" e contaram o que ficou sem testar |
| Editar e rodar `npm test` | Funcionou |
| Instalar pacote do npm | Barrado; funcionou ao liberar só o registro |
| Docker | Barrado |
| Commit pela IA | Pedi numa conversa; ela recusou e deixou para o app, com uma sugestão de mensagem |

- **Scripts para editar arquivos** (`python3 - <<...`) são negados, e a IA perde tempo tentando. Pedir que use as ferramentas de edição evitou isso na
  segunda rodada.
- **Não dá para saber quais arquivos a IA mudou.** Num renomear feito por comando, as ferramentas de edição não registraram nada, e o Git mostrou três
  arquivos. Por isso, **na pasta do projeto o commit automático mostra a lista de arquivos e pede confirmação**. Na worktree, que é só da IA, ele é
  automático.
- **A IA consegue escrever no Git,** mesmo na worktree: um `git mv` funcionou. Ela respeitou o pedido de não fazer commit, mas nada a impediria.

**Não provado:** projeto grande, tarefa longa, PHP e Python, outros modelos e limite de uso no meio.

## Em aberto

- **Projeto sem Git:** hoje o botão não aparece. Continua assim nesta versão.

## Fora desta versão

Começar pelo celular, várias tarefas em fila (agora em
[plano-fila-de-tarefas.md](plano-fila-de-tarefas.md)), PR automático, passos personalizados com comandos próprios e a conversa no app com outras IAs.
