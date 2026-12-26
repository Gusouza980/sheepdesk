# Fila de tarefas para a IA

Marcar várias tarefas, conferir o pedido de cada uma e deixar a IA fazer uma após a outra, cada uma na sua pasta separada. No fim, um resumo diz o
que ficou pronto, o que falhou e o que espera a pessoa. **Etapas 0 a 3 feitas;** falta usar a fila na janela real do app.

**Depende das etapas 2 e 3 de [plano-tarefas-com-ia.md](plano-tarefas-com-ia.md) usadas na janela real do app.** A fila repete em cada tarefa o que
elas fazem, inclusive um defeito que tenham.

## O que já existe

| Peça | Onde | O que falta |
|---|---|---|
| Trabalho numa pasta separada, com conversa, testes e commit | `ai_sessions.rs`, `work_start.rs`, `work_talk.rs` | Começar sem um clique para cada um |
| Terminou, perguntou, travou ou falhou | `work_talk.rs` | Nada. É o que diz à fila para seguir |
| Pedido editável e escolhas do fluxo | `TaskStart.tsx`, `TaskFlow.tsx` | As escolhas moram na tela (`localStorage`). A fila roda no Rust e precisa da cópia delas |
| Orçamento da Central de IAs | `over_budget` em `ai_usage.rs`, já usado nas rotinas | Conferir antes de cada tarefa |
| Cota da assinatura e a hora em que renova | Evento `rate_limit_event` em quase toda resposta do Claude Code | O app ignora o evento. `ai_usage/limits.rs` lê o mesmo por um endereço não documentado e fica de reserva |
| Erro de cota reconhecido pelo texto | `is_quota_or_rate_limit_error` em `assistant.rs` | Mistura limite de uso com sobrecarga passageira do serviço |
| Teto de gasto por chamada | `--max-budget-usd` do Claude Code | O app ainda não usa. Vale para cada chamada, não para a conversa (etapa 0) |

## Decisões

1. **Uma fila só no app,** com tarefas de qualquer projeto. Uma por vez, na ordem que a pessoa deixou.
2. **Sempre em pasta separada, com o Claude, na conversa do app e com a proteção ligada.** Sem a proteção no computador, a fila não aparece. Trabalhar
   na pasta do projeto, na `main` ou com acesso total continua sendo só de uma em uma, com o aceite de cada vez.
3. **A pessoa confere cada pedido antes.** O que vai para a IA é o que ela viu, guardado ao entrar na fila.
4. **Uma tarefa que para não segura as outras.** Pergunta, falha ou testes que não passam ficam para a pessoa, e a fila segue.
5. **Um problema que é de todas para a fila:** cota esgotada ou quase, uso extra pago, orçamento atingido, Claude sem login ou sem rede.
6. **Tetos antes de começar:** quantas tarefas, quanto cada uma pode gastar e quanto a fila inteira pode.
7. **Push e PR nunca saem da fila.** Nem merge.
8. **Nada recomeça sozinho** ao abrir o app. A fila volta pausada.
9. **A fila não tem um estado próprio para o trabalho.** Depois que a tarefa começa, vale o que a conversa dela diz. Duas verdades acabariam discordando.

## 1. Montar a fila

No quadro, **Fila da IA** liga a seleção: cada cartão que pode entrar ganha uma caixa. Ficam de fora, com o motivo à vista, as tarefas concluídas, as que já
têm um trabalho aberto e as de projeto sem Git.

A tela de conferência mostra as escolhidas, na ordem, e cada uma abre para editar:
- **o pedido,** montado como hoje, com título, descrição e regras da equipe;
- **a branch** que será criada e a base;
- **ao terminar:** testes, commit e instalar dependências, com as escolhas que o projeto já lembra.

**Avisos que ajudam a não gastar à toa:**
- **Descrição vazia:** "A IA provavelmente vai perguntar". No teste com IA de verdade, as três tarefas vagas viraram pergunta.
- **Veio de issue:** o texto é de outras pessoas e vai rodar sem ninguém olhando. A tarefa entra desmarcada, e a pessoa a marca depois de ler.
- **Sem testes:** nada além da própria IA diz que ficou certo.

Embaixo, os **tetos** e um resumo: "5 tarefas, em 2 projetos. Até US$ 2 cada e US$ 10 no total, equivalentes em cota. Nada é enviado."

Os tetos vêm preenchidos e lembram a última escolha. O valor é o equivalente em dólar que o Claude Code informa; na assinatura é cota, não cobrança.
- **Valores iniciais: US$ 2 por tarefa e US$ 10 na fila.** São folgados de propósito: na etapa 0 uma tarefa custou cerca de US$ 0,10, mas num projeto
  minúsculo. O mínimo aceito por tarefa é US$ 0,25, porque só a primeira resposta já custa uns US$ 0,06.
- **Parar perto do fim da cota,** ligado em 90% da janela de 5 horas ou da semanal. Na assinatura diz mais que o valor em dólar, e deixa uma sobra para a
  pessoa trabalhar. A tela mostra quanto já foi usado.

## 2. Enquanto roda

Uma faixa no alto do quadro: "Fazendo 2 de 5: Corrigir o login", o consumo até ali e os botões **Pausar** e **Ver a fila**. No cartão, quem espera
mostra a posição, e a conversa de cada tarefa abre como hoje.

| Ação | O que faz |
|---|---|
| **Pausar** | Deixa a tarefa atual terminar e não começa outra |
| **Parar agora** | Cancela a atual, que fica como **Parado**, e pausa |
| **Pular, tirar, mudar a ordem, incluir** | Só nas que ainda não começaram |
| **Continuar** | Segue da próxima. A que foi interrompida por cota ou queda vai primeiro |

**Responder a uma pergunta não espera a fila acabar.** A resposta segue na hora, na conversa daquela tarefa. A próxima da fila só começa quando nenhuma
conversa da fila estiver respondendo, para não rodar duas suítes de teste no mesmo banco ou porta. O que a resposta gasta conta no teto da fila.

**Se algo mudou desde a conferência,** a tarefa não começa:
- foi concluída, apagada ou ganhou um trabalho: sai da fila;
- o título ou a descrição mudou: fica marcada **Confira o pedido**, e a fila passa para a seguinte.

### Quando a fila pausa sozinha

| Motivo | Como volta |
|---|---|
| Cota esgotada, ou no limite que a pessoa escolheu | Pela pessoa, ou sozinha na hora em que a cota renova, se ela marcou **Continuar quando a cota renovar** (vem desmarcado) |
| O Claude passou a usar créditos pagos além da assinatura | Pela pessoa, sabendo que há cobrança |
| Teto da fila ou orçamento da Central de IAs | Pela pessoa, depois de mudar o valor |
| Sem login, sem rede ou duas falhas seguidas de chamada | Pela pessoa |
| App fechado | Pela pessoa |

- **Sobrecarga ou rede que cai por um instante** o Claude Code já resolve: ele tenta 10 vezes, por quase 3 minutos. Quando desiste, a fila pausa, sem
  outra rodada de tentativas por cima.
- **Tarefa que atingiu o próprio teto** fica como **Falhou**, com o motivo e o que já fez na pasta, sem commit. A fila segue. **Continuar** dá a ela um novo
  teto, na mesma conversa.
- **Sem a hora da renovação,** o app não adivinha: fica pausado e avisa.
- **A tarefa interrompida por cota continua na mesma conversa,** com o "Tentar de novo" que já existe. Não recomeça do zero.
- **Limite de tempo por tarefa:** hoje só há o de 10 minutos sem nenhum sinal. A fila acrescenta um total, para uma tarefa não tomar a noite.

**Avisos:** um quando uma tarefa precisa da pessoa, um quando a fila pausa sozinha e um no fim. Os de "terminou" de cada tarefa ficam calados.

**O app aberto é necessário,** e fechar a janela o deixa na bandeja, também entre uma tarefa e outra ou à espera da cota. Se o computador suspender, a fila
para junto: a tela diz isso ao começar. Impedir a suspensão fica para depois.

**O cartão anda como já anda:** Em andamento quando a tarefa começa, Em revisão quando termina. Na fila, ele continua em A fazer.

**O cronômetro** conta na tarefa da vez só se nenhum outro estiver ligado. A fila nunca para o cronômetro de algo que a pessoa está fazendo.

## 3. No fim

Um resumo, que também continua disponível depois:

- **Prontas para revisar:** o resumo da IA, os testes e os botões da tela final de cada uma.
- **Precisam de você:** a pergunta, com o campo de resposta ali mesmo.
- **Falharam:** o motivo e **Tentar de novo**.
- **Não começaram:** e por quê.
- Consumo e tempo, por tarefa e no total.

**Tarefas que mexeram nos mesmos arquivos** aparecem juntas, com um aviso. Todas partem da mesma base e não enxergam o trabalho umas das outras, então
a segunda a ser mesclada pode dar conflito. A tela sugere mesclar uma e só então preparar o PR da outra. Quem depende do resultado de outra tarefa não
deveria estar na mesma fila, e a conferência diz isso.

**Guardar os resumos na tarefa** pode ser feito de uma vez, para as marcadas. Continua sendo escolha da pessoa.

## Cuidados que vêm do código de hoje

- **Pasta que já existe é reaproveitada.** `add_worktree` devolve a pasta ou a branch que encontrar com aquele nome, sem dizer que não é nova. De uma em
  uma, a pessoa percebe; na fila, sobras antigas entrariam no commit automático. **A fila recusa nome já usado,** na conferência e de novo ao começar.
- **Começar com cronômetro para o de outra tarefa** (`tasks::begin`). A fila precisa do caminho que só conta se ele estiver livre.
- **A regra de fechar para a bandeja** só vê conversas em andamento. Entre duas tarefas não há nenhuma, e o app fecharia.
- **`is_quota_or_rate_limit_error` procura palavras soltas,** como "credit" e "capacity". Serve para o erro de uma chamada que falhou, nunca para o texto da
  IA: uma tarefa sobre cartão de crédito pausaria a fila.
- **O custo de uma conversa é o acumulado dela,** não o da última resposta. Somar cada resposta contaria em dobro.
- **O motivo do teto não chega à tela.** Nesse caso a resposta vem sem texto, com o motivo em `errors`, que `claude_talk.rs` não lê: apareceria no lugar um
  aviso qualquer da saída de erro. É preciso ler `terminal_reason` e `errors`.
- **Uma chamada cancelada não informa o custo.** Ele só aparece na resposta seguinte da mesma conversa. Até lá, a fila conta o teto inteiro da tarefa.
- **Disco:** cada tarefa é uma cópia do projeto, e as dependências, quando instaladas, também. A conferência avisa se o espaço estiver curto. Limpar
  continua sendo escolha da pessoa.

## Dados

- **`ai_queue`:** uma linha por fila: estado (rodando, pausada, encerrada), motivo da pausa, tetos e quando começou.
- **`ai_queue_items`:** ordem, tarefa, projeto, modelo, pedido, branch, base, escolhas do fluxo e o texto da tarefa na hora da conferência. Depois de
  começar, o trabalho (`session_id`).
- Limpar um trabalho não apaga a linha da fila: o resumo guarda título, resultado e consumo.

O motor fica no Rust (`task_queue.rs`) e anda quando uma conversa muda de estado, sem depender da tela aberta. As recusas são conferidas nele, logo antes de
cada começo, e não só na tela.

## Etapas

**0. Provar com IA de verdade (feita).** O desenho fica de pé, com os ajustes de "Resultado da etapa 0".

**1. A fila (feita).** Seleção, conferência, uma tarefa após a outra, pausar, parar, tirar e mudar a ordem, com os tetos. Pronta quando uma fila com uma pergunta e
uma falha no meio chega ao fim sem ninguém tocar nela. Veja "Resultado da etapa 1".

**2. Pausas e retomada (feita).** Cota e uso extra, orçamento, limite de tempo, avisos e app fechado no meio. Pronta quando a fila nunca repete nem perde uma
tarefa, seja qual for a hora em que parou. Veja "Resultado da etapa 2".

**3. O resumo do fim (feita).** Prontas, perguntas e falhas numa tela só, com o aviso de arquivos em comum. Veja "Resultado da etapa 3".

Os tetos entram já na etapa 1: sem eles, a fila não deveria rodar.

## Testes que não podem faltar

Com uma IA falsa, como na conversa da tarefa.

- Pergunta, falha e teste reprovado no meio: a fila segue, e nenhum dos três ganha commit.
- Cota esgotada: pausa, a seguinte não começa e, ao continuar, a interrompida volta na mesma conversa, sem repetir o pedido.
- App fechado durante uma tarefa e entre duas: volta pausada, sem repetir nem pular.
- Pausar no instante em que uma tarefa termina: a seguinte não começa.
- Dois disparos ao mesmo tempo: só uma tarefa começa.
- Tarefa que atinge o próprio teto: falha com o motivo certo, sem commit, e a fila segue.
- Uso extra pago começa no meio: a tarefa atual termina e a seguinte não começa.
- Teto da fila atingido: a seguinte não começa, contando o que as respostas gastaram.
- Branch ou pasta com o mesmo nome: recusa, e o que estava lá não muda.
- Tarefa concluída, apagada ou editada depois da conferência: não roda com o pedido antigo.
- Acesso total, pasta do projeto ou `main` pedidos à fila: recusa no Rust.
- Cronômetro ligado em outra tarefa: continua ligado.
- Nenhum push, PR ou merge em nenhum caminho.
- Texto da IA com "limite de uso" ou "crédito": não pausa.

## Resultado da etapa 0

Com o Claude (Sonnet), num projeto minúsculo em Node, com as opções que o app usa e a proteção ligada. Equivalente a cerca de US$ 0,60 da cota.

**Quatro tarefas em seguida,** 63 segundos no total, sem ninguém tocar:

| Tarefa | Resultado | Tempo | Equivale a |
|---|---|---|---|
| Clara | Terminou, testes passaram, commit | 14 s | US$ 0,11 |
| Vaga | Perguntou, com uma recomendação, sem mudar nada | 13 s | US$ 0,09 |
| Testes reprovados de propósito | Terminou, sem commit, com as mudanças na pasta | 17 s | US$ 0,10 |
| Clara | Terminou, testes passaram, commit | 18 s | US$ 0,11 |

**O teto por tarefa** (`--max-budget-usd`):
- **Vale para a chamada.** Com teto de US$ 0,06, a primeira parou em US$ 0,067 na conversa, e a retomada parou em US$ 0,127: gastou mais US$ 0,06.
- **Passa um pouco,** porque só é conferido depois de cada resposta do modelo.
- **A conversa sobrevive.** A terceira chamada, com teto folgado, terminou a tarefa sem refazer nada: 6 de 6 testes.
- **O que já estava na pasta fica lá,** pela metade.

**Os erros se reconhecem sem adivinhar pelo texto:**

| Caso | `terminal_reason` | O que mais vem | Demora |
|---|---|---|---|
| Teto atingido | `budget_exhausted` | Motivo em `errors`, resposta vazia | Na hora |
| Sem login | `api_error` | "Not logged in" | Na hora |
| Chave inválida | `api_error` | `api_error_status` 401 | 3 s |
| Sem rede | `api_error` | "Connection refused", depois de 10 tentativas | 3 min |

**A cota vem na própria resposta:** porcentagem usada e hora da renovação das janelas de 5 horas e semanal, e se o uso extra pago está valendo. Não veio
em todas: faltou nas que pararam logo no começo. Quem usa chave de API pode não receber.

**O conflito aconteceu de verdade.** Duas tarefas sem relação criaram o mesmo arquivo de teste, e o Git acusou conflito nele ao juntar as branches. O outro
arquivo em comum ele juntou sozinho. O aviso de arquivos em comum não é enfeite.

**Não provado:** cota esgotada de verdade, sobrecarga do serviço (só a rede foi testada), uso extra ligado, projeto grande, tarefa longa e outros modelos.

## Resultado da etapa 1

O motor está em `task_queue.rs`; a tela, em `QueueSetup.tsx` e `TaskQueue.tsx`. O máximo ficou em 10 tarefas por fila.

**Já pausa sozinha,** adiantado da etapa 2: teto da fila, orçamento da Central de IAs, cota recusada, falta de login, serviço fora do ar e app fechado. A
interrompida volta primeiro, na mesma conversa.

**Com o Claude de verdade** (Sonnet, projeto minúsculo, pelo motor da fila e não pela janela do app):
- Três tarefas em 86 segundos: duas prontas, com testes e commit, e a vaga do meio virou pergunta, sem commit.
- Uma tarefa com teto de US$ 0,06 parou com o motivo certo e sem commit. Com um teto maior, terminou na mesma conversa.

**Não provado:** a fila na janela real do app e uma cota esgotada de verdade.

## Resultado da etapa 2

A leitura da cota está em `quota.rs`; as pausas, em `task_queue.rs`.

- **A cota chega uma vez por chamada, logo no começo.** Numa tarefa longa a leitura já está velha no fim. Depois de 5 minutos o app consulta os limites pelo
  mesmo caminho da Central de IAs. Uma leitura velha que já passava do limite continua valendo até a janela renovar, porque o uso só cresce.
- **Só contam as janelas de 5 horas e semanal.** As de um modelo só ficam de fora: se uma delas acabar, a recusa do Claude pausa a fila.
- **Continuar é um aceite.** Perto do fim da cota, libera o que sobra nesta fila; no uso extra pago, não pergunta de novo nesta fila; depois de duas falhas, as já
  vistas não contam outra vez.
- **Continuar sozinha** acontece 1 minuto depois da renovação, só nas pausas pela cota e só com a hora conhecida. Fechar o app desmarca a opção na fila
  que esperava: abrir nunca começa trabalho.
- **Duas falhas seguidas** são as que a própria tarefa não explica: o Claude parou sem dizer por quê, passou do tempo ou a pasta não pôde ser criada. Teste
  reprovado e teto da tarefa não contam.
- **Tempo por tarefa:** 60 minutos de início, de 5 a 600. Vale para cada resposta da IA; os testes têm o limite próprio de 30 minutos.
- **A interrompida também respeita o teto da fila** ao voltar. Na etapa 1 ela recebia o teto inteiro da tarefa.
- **Avisos:** com a fila andando, "terminou" e "falhou" de cada tarefa ficam calados. Continuam o de quem precisa da pessoa, o da pausa e o do fim.
- **Disco:** a conferência avisa com menos de 5 GB livres.

**Com o Claude de verdade** (Sonnet, projeto minúsculo): a fila de três tarefas terminou em 39 segundos e leu a cota da resposta. Na chamada que parou no
teto logo no começo, a cota não veio, como na etapa 0.

**Não provado:** cota esgotada, renovação e uso extra de verdade (só com a IA falsa), uma tarefa passando de uma hora e a fila na janela real do app.

## Resultado da etapa 3

A janela da fila e o resumo são a mesma tela (`QueueWindow` em `TaskQueue.tsx`), com as tarefas separadas por situação. Serve também no meio da fila.

- **Precisam de você:** a resposta vai dali mesmo, sem abrir a conversa.
- **Prontas para revisar:** resumo, testes e PR à vista. **Conferir** abre a conversa por cima, com os botões da tela final; ao fechá-la, a pessoa volta ao resumo.
- **Pararam:** o motivo e **Tentar de novo**. Com teste reprovado, o caminho é a conversa, que pede a correção à IA.
- **Arquivos em comum:** lidos das pastas que ainda existem, contra a base de cada trabalho. Depois do merge de uma na base local, o aviso some.
- **Guardar os resumos:** de uma vez, só nas prontas e marcadas. Uma tarefa que já tem resumo não é trocada.
- **Tempo:** o de trabalho da IA e dos testes, somando as respostas. O trecho em que o app fechou no meio não conta.
- **Última fila:** depois de encerrada, o resumo continua num botão do quadro, até outra fila começar.

**Não provado:** a fila na janela real do app.

## Fora desta versão

Duas ou mais ao mesmo tempo, uma tarefa partir do resultado da outra, começar em hora marcada, montar a fila pelo celular, Codex e outras IAs,
impedir a suspensão do computador e abrir PRs em lote.
