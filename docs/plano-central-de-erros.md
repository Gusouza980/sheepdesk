# Central de erros: do erro ao conserto

Hoje um erro só é visto por quem está olhando o log. A central vigia os logs escolhidos, junta as repetições
num item só, avisa quando surge algo novo e leva o erro até um trabalho da IA e o PR.

## O que já existe e será reaproveitado

| Peça | Onde |
|---|---|
| Logs dos containers locais | `logs.rs` (`docker compose logs`, com `sail::docker` e o runner do WSL) |
| Logs dos servidores (container, compose, unit, arquivo, pasta diária) | `servers.rs` (`fetch_logs`), `logdirs.rs` |
| Conexão única, disjuntor e limites por servidor | `ssh.rs` |
| Ocultar senhas e tokens | `remote::hide_secrets`; e-mails em `sqlguard::mask_emails` |
| Investigação de servidor por IA, só leitura | `investigate.rs`, `OnlineInvestigate.tsx` |
| Aviso do sistema com o app na bandeja | `notice.rs`, `notifyAway` |
| Começar um trabalho com um pedido editável | `LaunchSession.tsx` (`about`), `work.rs` |
| Resumo do dia | `digest.rs` |

Não existia: agrupamento, histórico de erros, vigilância em segundo plano e leitura de arquivos de log de
projeto local (necessária para projetos sem Docker). A detecção de linha de erro está no front, repetida em
`Logs.tsx` e `UnifiedLogs.tsx`.

## Decisões

1. **Nada é vigiado sem a pessoa ligar**, por projeto e por servidor. Desligar para na hora.
2. **Projetos locais:** containers do Compose e arquivos ou pastas de log dentro da pasta do projeto (sugerir
   `storage/logs` quando existir). O caminho real tem de continuar dentro do projeto.
3. **Servidores: a central nunca abre conexão.** Só lê pela conexão que a pessoa já abriu em Conectar, pelas
   fontes já cadastradas e com os limites que já valem. Intervalo mínimo de 2 minutos, uma fonte por vez, sem
   repetir na hora depois de falha.
   - Vigiar conta como uso, então a conexão não fecha por inatividade. A tela diz isso ao ligar.
   - Caiu ou foi desconectada: a vigilância fica "parada: desconectado", com o botão Conectar e um único
     aviso. Nunca reconecta.
   - Onde cada operação abre uma conexão nova (Windows), a vigilância de servidor fica indisponível, com o
     motivo na tela.
4. **Agrupar no Rust, sem IA.** A assinatura usa tipo do erro, mensagem com as partes variáveis trocadas
   (números, ids, UUID, datas, hashes, endereços, textos entre aspas) e o primeiro quadro do próprio projeto
   no stack trace, quando houver. O stack trace pertence ao erro e não vira vários erros. Na dúvida, separar:
   juntar erros diferentes esconde um deles.
5. **Contar uma vez só.** Reler as mesmas linhas não aumenta a contagem. Rotação de arquivo, log diário e
   recriação de container não duplicam nem perdem o ponto de leitura. Quando não der para saber se houve
   lacuna, dizer "pelo menos N".
6. **Segredos saem antes de gravar.** O banco local guarda só o exemplo já ocultado, curto e com teto. O
   aviso do sistema mostra projeto e tipo do erro, sem a mensagem.
7. **Estados:** aberto, resolvido e ignorado. Resolvido que volta a acontecer reabre como "voltou" e avisa.
   Ignorado continua contando e não avisa.
8. **Avisos sem enxurrada:** só erro novo ou que voltou. Vários na mesma leitura viram um aviso só. Na
   primeira leitura de uma fonte, o que já estava no log entra sem avisar.
9. **Consertar** abre o `LaunchSession` com o pedido pronto e editável. O texto do log é dado de fora: vai
   marcado como tal, nunca como instrução. O grupo guarda a sessão criada e mostra a etapa. PR mesclado
   sugere marcar como resolvido, sem marcar sozinho, porque mesclado não quer dizer publicado.
10. **Servidor sem projeto local ligado** não tem onde consertar. Investigar também exige um projeto ligado,
    então a tela explica e leva ao cadastro do servidor para ligar um. Consertar e Explicar respeitam a
    permissão "a IA pode ver dados deste servidor", conferida no Rust.
11. **Nada vai ao celular nem ao Supabase nesta versão.** No Resumo do dia do computador entram só contagens;
    a cópia que vai ao celular não muda.
12. **Limpeza:** grupos resolvidos ou ignorados sem ocorrência há 90 dias saem. Há teto de grupos por fonte,
    e atingi-lo aparece na tela.

## Tela

Item **Erros** nas Ferramentas do menu, com contador só do que é novo ou voltou, e no Ctrl+K.

- **Lista:** título do erro, projeto ou servidor (com o ambiente), quantidade, primeira e última vez, selo
  "novo" ou "voltou". Filtros por origem e estado, e busca.
- **Detalhe:** exemplo com o stack trace, ocorrências por dia, onde aparece, e uma ação principal
  (**Consertar com IA**, ou **Ver trabalho** se já existe). Secundárias: Explicar, Ver no log, Criar tarefa,
  Resolver, Ignorar.
- **O que vigiar:** projetos e servidores com o estado real de cada um (lendo, parada e por quê, última
  leitura). Uma leitura que falha nunca aparece como "sem erros".
- **Vazia:** explica para que serve e leva a escolher o que vigiar.

## Como ficou

| Parte | Onde |
|---|---|
| Blocos, nível, tipo, assinatura, ocultar | `src-tauri/src/errors/parse.rs`, `time.rs` |
| Ponto de leitura por container e por arquivo | `errors/follow.rs` |
| Docker e arquivos deste computador | `errors/local.rs` |
| Servidores | `errors/remote.rs` |
| Tabelas, contagem, estados, limpeza | `errors/store.rs` |
| Laço único, avisos e comandos | `errors/mod.rs` |
| Tela | `src/errors.ts`, `ErrorsScreen.tsx`, `ErrorWatches.tsx` |

**A garantia dos servidores** está em `remote.rs` (`Guard`) e em `Ssh::spare` (`ssh.rs`): antes de cada
leitura, a conexão tem de já estar aberta. `spare` só consulta o estado; não disca. Um teste recusa qualquer
menção a conectar ou descobrir servidores nos arquivos da central, e outro usa o `ssh` falso para provar que
sem conexão, e depois de uma queda, nenhum processo é iniciado.

- A vigilância usa no máximo metade do limite por minuto e deixa um canal livre para a pessoa. Falha espera
  de 4 a 30 minutos. Conexão ocupada ou fechada não conta como falha.
- Local: a cada 30 s com o app visível e 2 min na bandeja. A lista de containers que a tela acabou de ler é
  reaproveitada. Uma distro do WSL parada não é acordada.
- No máximo um aviso a cada 5 minutos; o que aparecer no meio sai junto.
- Até 500 grupos por projeto ou servidor. Mais de 20 variações da mesma família viram um grupo só.
- Só são lidos `.log`, `.txt`, `.out` e as cópias rotacionadas, e só o fim de cada arquivo.
- "Ver no log" existe para containers locais. Para servidores, "Abrir o servidor". Para arquivos locais não
  há tela de log a abrir.

**Limites conhecidos**
- As últimas linhas de um container removido entre duas leituras se perdem.
- Em servidor, arquivo único rotacionado ou container recriado com o mesmo nome aparece como "pelo menos N".
- Cada leitura de servidor cobre até 5 containers de um compose ou 3 arquivos de uma pasta; o resto fica para
  a próxima.

## Fora desta versão

Celular, organização, alertas por volume, conserto automático sem clique e envio de erros para outros serviços.
