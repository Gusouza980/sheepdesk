# Rotinas agendadas

A pessoa escolhe algo para o app verificar em dia e hora fixos. O resultado entra no Resumo do dia, e o que
pedir ação vira tarefa ou trabalho com a IA. Estado: as 4 etapas estão implementadas; falta uso com IA de verdade
(ver "Limites reais").

## O que já existe e será reaproveitado

| Peça | Onde |
|---|---|
| Relógio local, "já passou da hora?" e horário de verão | `digest.rs` (`Clock`, `due`, `armed`) |
| Auditoria de npm, pnpm e composer | `audit.rs` |
| Pergunta única à IA, com troca em caso de cota e registro de consumo | `ai_usage.rs` (`ask_tracked`) |
| Claude só leitura, numa cópia do código, sem terminal, rede de ferramentas ou acesso à home | `investigate.rs` (`claude_args`, `sandbox_args`) |
| Laço em segundo plano, pausa crescente em falha, app na bandeja | `errors/mod.rs`, `notice.rs` |
| Começar um trabalho com pedido editável | `LaunchSession.tsx`, `work.rs` |

Antes não existiam agenda, histórico de execuções e bloqueio por consumo. O orçamento da Central de IAs continua
só informando nas outras telas; nas rotinas ele impede a chamada.

## Decisões

1. **Nada vem ligado.** Cada rotina é criada pela pessoa, para um ou mais projetos.
2. **Rotina não altera nada:** sem commit, push, PR, comentário, instalação ou escrita no projeto. Quem age é a
   pessoa, a partir do resultado.
3. **A IA só entra quando há o que analisar.** O app coleta os dados primeiro; sem novidade desde a última
   execução, registra "sem novidades" e não chama a IA.
4. **Limites conferidos no Rust antes de cada chamada:** execuções com IA por dia (padrão 5, somando todas as
   rotinas), duração máxima, uma execução por vez. Se o orçamento da Central de IAs estiver definido e
   estourado, a rotina não roda e diz por quê.
5. **Cota esgotada não troca de IA sozinha** numa rotina, a não ser que a pessoa ligue isso nela. A troca pode
   levar a uma API paga por uso.
6. **Só roda com o app aberto ou na bandeja.** Hora perdida roda uma única vez quando o app voltar, se ainda
   for o mesmo dia. Nunca acumula execuções. Com rotina ligada, fechar a janela deixa o app na bandeja.
7. **Falha aparece como falha,** nunca como "tudo certo". Três seguidas pausam a rotina e avisam uma vez.
8. **Conteúdo do projeto é dado, não instrução.** Segredos reconhecidos saem antes de ir à IA e de gravar.
9. **Aviso do sistema** só quando há algo para agir, com nome da rotina e do projeto, sem o conteúdo.
10. **Nada vai ao celular nem ao Supabase** nesta versão.

## Modelos prontos

| Rotina | Coleta sem IA | Papel da IA |
|---|---|---|
| Dependências | `audit.rs` | Opcional: o que corrigir primeiro |
| Erros da semana | Central de erros | Opcional: agrupar causas prováveis |
| Resumo da semana | Commits, PRs e tarefas | Texto curto |
| Revisão do que entrou | Diff da branch principal desde a última vez | Problemas prováveis, com arquivo e linha |
| Pedido livre | — | Lê a cópia do código e responde |

As quatro primeiras mandam dados já coletados, então aceitam qualquer IA configurada. O pedido livre precisa ler
o código sozinho: na primeira versão, só com Claude Code no Linux, que é onde a leitura isolada existe.

## Tela

**Rotinas**, em Ferramentas: lista com próxima execução, último resultado e chave liga/desliga; criar a partir
de um modelo; "Rodar agora"; histórico com resultado, duração e consumo (marcado como estimado quando for). De
um resultado: criar tarefa, consertar com IA ou dispensar. No Resumo do dia do computador, um bloco só com o que
rodou desde o último resumo.

## Etapas

1. Agenda, histórico, limites e os modelos de dependências e erros sem IA.
2. IA nos quatro primeiros modelos, com consumo e bloqueio.
3. Pedido livre com leitura isolada.
4. Resumo do dia, avisos, tarefa e conserto.

## Testes que não podem faltar

Relógio: horário de verão, troca de fuso, app fechado na hora, dois disparos no mesmo minuto. Limites: teto do dia,
orçamento estourado, cota esgotada sem troca. Rotina apagada ou desligada durante a execução não grava resultado.
Nenhuma rotina escreve no projeto. A auditoria não pode instalar nada.

## Fora desta versão

Rotina que abre PR sozinha, agenda com o app fechado, servidores online, rotinas da equipe e resultado no celular.

## Como ficou

O código está em `src-tauri/src/routines/` (`store.rs`: agenda, limites e histórico; `collect.rs`: coleta sem IA;
`run.rs`: uma execução; `free.rs`: pedido livre; `mod.rs`: laços, avisos e comandos) e em `src/RoutinesScreen.tsx`,
`src/RoutineForm.tsx` e `src/routines.ts`.

- **Uma execução é um projeto.** Uma rotina com três projetos entra três vezes na fila e pode usar três das
  execuções com IA do dia. A reserva é feita na mesma transação que confere o teto, e não volta se a chamada
  falhar, porque ela pode ter gastado. Barrada pelo teto ou pelo orçamento não gasta nada.
- **O teto vai de 0 a 50** (0 desliga a IA nas rotinas) e a duração, de 1 a 20 minutos (padrão 10), por execução.
- **Orçamento:** vale o primeiro limite atingido (diário, mensal, 5 horas ou 7 dias), pela mesma conta da Central.
  Meta vazia ou zero é "sem orçamento", como lá.
- **"Sem novidades"** compara o que foi achado com a última execução que deu certo: a lista de vulnerabilidades, as
  ocorrências de cada erro, commits, PRs e tarefas, o commit da branch principal ou, no pedido livre, o commit atual e
  o texto do pedido. Ligar a IA depois analisa o que já estava lá.
- **Resumo da semana é sempre dos últimos 7 dias**, mesmo que a rotina rode todo dia.
- **Revisão do que entrou não faz `git fetch`.** Um fetch mexeria no repositório da pessoa (referências, `FETCH_HEAD`,
  hooks) e poderia pedir senha. Ela compara commits que já estão no computador: a branch principal remota como o
  último fetch a deixou ou, sem remota, a local. O resultado diz há quantos dias foi esse fetch. Na primeira vez, olha a
  última semana. É uma chamada só, de até 150 mil caracteres; os arquivos que não couberam são listados.
- **Dependências:** se uma das ferramentas falhar, a execução é uma falha, com o que as outras acharam.
- **Erros da semana** inclui os servidores ligados ao projeto que a central vigia. Os que não permitem IA aparecem no
  resultado, mas não vão à IA. Projeto sem vigia, ou sem nenhum log sendo lido, é falha.
- **Pedido livre:** só Read, Glob e Grep sobre uma cópia do último commit, sem MCP. A cópia é apagada no fim. A
  primeira linha da resposta diz se há algo para agir; sem ela, o resultado conta como algo para ver.
- **Barrada, mas com achado:** nos modelos com IA opcional, os dados coletados são mostrados e avisados do mesmo jeito.
- **Falhas seguidas** contam por disparo da agenda: um projeto que falha já conta. Falha em "Rodar agora" não conta,
  porque a pessoa está vendo. Barrada por limite não é falha nem acerto.
- **Editar ou desligar** interrompe a execução em andamento e descarta o resultado dela.
- **Fechar o app no meio** marca a execução como interrompida. Ela não recomeça sozinha.
- O histórico guarda as últimas 100 execuções de cada rotina.

## Limites reais

- As respostas da IA não foram avaliadas com modelos de verdade: os testes usam IA e CLI falsas.
- A maioria das CLIs não informa o consumo, então ele é estimado pelo tamanho do texto. O pedido livre usa o número que o
  Claude Code devolve.
- Chamada que falha ou é interrompida conta no teto, mas em geral não entra no consumo, porque a ferramenta não diz
  quanto gastou.
- O orçamento é conferido antes da chamada: ela pode passar do limite no meio.
- Ler os PRs do resumo da semana fala com o GitHub ou GitLab, e a auditoria, com o registro de pacotes. O prazo da
  execução interrompe a auditoria e a IA; uma leitura do Git ou de PRs em andamento termina antes de parar.
- Auditoria do Composer em projeto Sail precisa do container no ar.
- Pedido livre: só Linux com bubblewrap e Claude Code conectado, e projetos de até 500 MB no Git.
