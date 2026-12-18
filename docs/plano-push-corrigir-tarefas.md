# Plano: notificações push, "IA corrige o PR" e tarefas pelo celular

Três funções para o celular (PWA em `web/`), todas atendidas pelo SheepDesk no computador
através do Supabase, como o resto do acesso remoto.

Decisões já tomadas com o usuário: só ele usa o sistema por enquanto; sem 2FA por enquanto;
tudo continua desligado por padrão e liberado por projeto ou pelo próprio usuário no computador.

## O que já existe (reaproveitar, não reescrever)

- Fila de pedidos pelo Supabase com validação local no computador: `remote.rs`, `remote_ai.rs`,
  `remote_full.rs`, `remote_pr.rs` (tabela `pr_requests`, migração `20261218000000`).
- IA no computador em modos: cópia na jaula (com "Partir da branch"), pasta real, conversa e "direto".
  Limites de disco, limpeza automática, auditoria em `audit.log`, `redact` de segredos.
- Review de PR no computador, achados guardados no app, "Criar tarefas" e "Comentar no PR".
- Tarefas do projeto já aparecem no celular, só leitura (`project_tasks` em `pr_requests`).
- Ditado por voz nas caixas de texto do celular. Folhas, seções e barra de ações fixa (`ui.js`).
- Aviso de término hoje: só com a página aberta (`web/app.js`, `Notification` + `vibrate`).
- A PWA ainda **não tem service worker** nem `push`. O `index.html` tem CSP restritiva
  (`connect-src` só o Supabase); não afrouxar.

---

## Parte 1. Notificações push com a página fechada

### Objetivo
O celular avisa, mesmo com a PWA fechada, quando: a IA no computador terminou ou falhou;
uma aprovação está esperando; um PR passou a pedir a revisão do usuário; o Acesso total
expirou ou foi parado.

### Desenho (decisão: o computador envia, sem Edge Function)
- O próprio SheepDesk envia o Web Push (RFC 8030 + criptografia RFC 8291 + VAPID RFC 8292).
  Motivo: só ele sabe quando algo aconteceu, e assim **nenhuma chave privada fica no servidor**.
- O computador gera o par de chaves VAPID na primeira vez, guarda a privada localmente
  (mesmo cofre/arquivo protegido que já guarda os outros segredos do app) e publica **só a pública**.
- Tabelas novas no Supabase, com RLS "só as próprias linhas":
  - `push_config` (user_id, vapid_public_key, updated_at).
  - `push_subscriptions` (id, user_id, endpoint, p256dh, auth, label do aparelho, created_at, last_ok_at, prefs).
  - `prefs` por aparelho: quais tipos de aviso quer (ia, aprovacao, pr_revisao, acesso_total), todos ligados por padrão
    depois que o usuário ativa.
- Celular: botão **Ativar notificações** em uma seção "Avisos" (gesto do usuário, nunca automático).
  Registra `sw.js`, pede permissão, faz `pushManager.subscribe` com a chave pública lida de `push_config`
  e grava a assinatura. Botões **Desativar** e **Enviar teste**. Preferências por tipo.
- Computador: gatilhos ao mudar o estado da tarefa de IA (concluída, falhou, aprovação pendente),
  e uma checagem periódica leve de PRs que pedem a revisão do usuário (somente projetos com PRs liberados,
  sem repetir o mesmo PR; guardar o que já foi avisado). Deduplicar e limitar (no máximo 1 aviso por tipo/tarefa,
  teto por hora). Remover assinaturas que respondem 404/410. Ao sair da conta, apagar as assinaturas do aparelho.
- **Conteúdo do aviso é genérico e curto**: título + nome do projeto + tipo
  ("IA concluída · loja-api"). Nunca código, diff, comando, nome de arquivo, trecho de prompt ou segredo.
  O aviso leva um `deep link` (hash) para a tela certa; ao tocar, o app abre direto nela.
- Service worker (`web/sw.js`): trata `push` e `notificationclick` (foca/abre a PWA no link),
  `tag` por tarefa para substituir avisos repetidos. Sem cache offline agora, sem interceptar `fetch`.
  Copiar `sw.js` no `Dockerfile` e servir com o cabeçalho certo no `nginx.conf` (sem cache agressivo).
- iPhone: só funciona com a PWA **instalada na tela inicial** (iOS 16.4+). Se `navigator.standalone` for falso no iOS,
  a seção Avisos explica isso em duas linhas em vez de mostrar um botão que não funciona.
- App do computador (tela Acesso remoto): linha "Avisos no celular" com o número de aparelhos ativos,
  **Enviar teste** e **Remover aparelhos**; registrar envios em `audit.log` (tipo, projeto, resultado; sem conteúdo).

### Segurança
- A assinatura (endpoint) é um endereço que permite enviar aviso: RLS própria, nunca exibida por inteiro.
- Payload sem dados sensíveis; mesmo criptografado, o serviço de push vê metadados.
- Envio só para assinaturas do próprio usuário autenticado. Limite de envio no computador.
- Preferir crate/biblioteca de Web Push já consolidada ou implementar com primitivas auditadas
  (`aes-gcm`, `hkdf`, `p256`) **validando com os vetores de teste do RFC 8291**. Sem dependência nativa nova
  que quebre o `.deb`.

---

## Parte 2. "Pedir à IA para corrigir" um PR

### Objetivo
Na tela do PR no celular, quando o CI falhou ou há achados do review, um botão manda a IA do computador
corrigir **na branch do PR**. O usuário confere o resultado no celular e decide se envia a correção.

### Desenho
- Entradas possíveis (o usuário escolhe, podendo combinar): **CI que falhou** (o computador busca o log do job com falha,
  resumido), **achados do review selecionados** (os mesmos do code review) e uma **instrução extra** opcional digitada/ditada.
- **O prompt é montado no computador**, a partir de dados estruturados. O celular manda só: id do PR, quais fontes
  usar, ids dos achados e o texto extra (limitado e validado).
- **Sempre em cópia na jaula** (modo cópia que já existe), partindo da branch de origem do PR (reaproveita
  "Partir da branch"). **Nunca no modo direto/pasta real**: o log de CI, os títulos e os achados são texto de terceiros
  (risco de prompt injection), então a IA roda sem segredos, no limite de disco e de tempo que já existem.
  Dizer isso na própria tela, em uma frase.
- Resultado no celular reaproveita a tela de IA concluída: arquivos alterados (folha), diff por arquivo, resumo.
  Ações: **Enviar correção ao PR** e **Descartar**.
- **Enviar correção ao PR** = commit na branch de origem do PR com `git push` normal (**nunca force**):
  - só se o PR for do **mesmo repositório** (fork → recusar e explicar);
  - só se a branch de origem **não** for a branch base nem a padrão do repositório;
  - só se a ponta remota da branch ainda for a mesma de quando a cópia foi criada (senão: "o PR mudou,
    refaça", sem tentar merge);
  - folha de confirmação em texto claro: "Enviar 1 commit com 3 arquivos para `feature/x` do PR #128 em gustavo/loja-api",
    botão só no segundo toque; autoria e mensagem de commit geradas pelo computador, sem segredos.
  - registrar em `audit.log` (PR, branch, resultado).
- Depois do envio, o celular mostra o resultado e o estado do CI voltando a "rodando" na próxima atualização.
- Limites: um pedido por projeto por vez (já é a regra), teto diário, tempo máximo, cancelável.
- Reaproveitar `pr_requests` (novo kind, p. ex. `fix`/`fix_push`) ou a fila de IA existente, o que ficar mais simples
  e seguro; manter a validação local de tudo.

### Visual
- Tela do PR: quando houver CI falho ou achados, o cartão de resumo ganha o botão **Corrigir com IA**.
  Abre uma folha "Corrigir com IA": caixas "CI que falhou (resumo do erro)", "Achados selecionados (N)",
  campo de instrução (com microfone) e botão **Começar**.
- Enquanto roda: o mesmo cartão de acompanhamento da IA (estado, o que está fazendo, arquivos alterados),
  com **Parar**.
- Ao concluir: barra fixa no pé com **Enviar correção ao PR** e **Descartar**.

---

## Parte 3. Criar e mover tarefas pelo celular, com ditado

### Objetivo
Na tela de tarefas do projeto (hoje só leitura), criar tarefa nova (ditando) e mover entre colunas.

### Desenho
- Novos tipos de pedido atendidos pelo computador: criar tarefa (título, notas, prioridade, coluna, prazo opcional),
  mover tarefa (id, coluna de destino), e concluir. **Não** apagar nem editar tudo pelo celular nesta etapa.
- Validação local: projeto liberado, tamanhos máximos, coluna válida, prioridade válida, tarefa existente
  e do projeto certo. Limite de criação por hora. Auditar (tipo, projeto, id; sem o texto completo).
- Tarefas criadas pelo celular marcadas com a origem ("criada pelo celular").
- A tela de tarefas atualiza depois do pedido; durante a espera mostra o estado ("enviando…") e erro com opção de tentar de novo.

### Visual
- Botão flutuante **+ Nova tarefa** abre uma folha: título (com microfone), notas (com microfone),
  prioridade em chips, coluna inicial, **Criar**. O ditado vale para os dois campos.
- Cada cartão ganha um menu "Mover para…" (folha com as 4 colunas, a atual marcada), em vez de arrastar.
- Sem confirmação para criar e mover (são reversíveis); feedback curto "Tarefa criada" / "Movida para Em andamento".

---

## Regras gerais para o desenvolvimento

1. Tudo desligado por padrão; novos recursos de escrita só para projetos liberados em Acesso remoto
   (reaproveitar as chaves existentes: PRs e code review pelo celular; IA; e a de tarefas, se precisar de uma nova,
   separada e desligada por padrão).
2. O celular nunca é a fonte de confiança: tudo é revalidado no computador, como já é.
3. Nada de `innerHTML` com dados do servidor; links só `https`; CSP intacta.
4. Segredos nunca em log, aviso, auditoria ou Supabase (`redact` onde passar texto livre).
5. Migração nova em `supabase/migrations/` com timestamp posterior a `20261218000000`; testar no banco com
   rollback e aplicar no projeto **Sheepdesk** (`vvdfoyalznemkhiqftjs`). Nunca tocar no projeto Apokelypse.
   Se a confirmação de aplicar a migração expirar, **não contornar**: avisar para o orquestrador aplicar.
6. Não commitar, não fazer push, não mexer em branch.
7. Atualizar este documento ao final: "Como ficou", "Como foi verificado", "Limites conhecidos".

## Etapas

1. Migração (push_config, push_subscriptions, novos tipos de pedido de tarefas e de correção de PR), com testes de banco.
2. Computador: envio de Web Push (VAPID + RFC 8291, com os vetores de teste), gatilhos, dedupe, limpeza, tela Acesso remoto.
3. Computador: atender criar/mover tarefa e a correção de PR (prompt montado localmente, jaula, envio com `push` seguro).
4. Celular: `sw.js`, seção Avisos, folha Corrigir com IA, tela de tarefas com criar/mover, deep links.
5. Verificação: testes Rust (inclui hostis), teste de navegador com Supabase falso e capturas em 390, 360 e 768 px,
   instalador `.deb` novo, documentação.

## Fora do escopo agora
Editar ou apagar tarefas pelo celular; comentários em linha; aprovar/mesclar PR; notificações com conteúdo detalhado;
cache offline da PWA; 2FA.

---

## Como ficou (implementado em 19/12/2026)

### Parte 1. Avisos no celular (Web Push)
- **Envio pelo próprio SheepDesk**, sem Edge Function: `src-tauri/src/webpush.rs` implementa a criptografia
  `aes128gcm` do RFC 8291 e o JWT VAPID ES256 do RFC 8292 só com primitivas em Rust puro (`p256`, `aes-gcm`,
  `hkdf`, `sha2`, `rand_core`). Nada nativo novo no `.deb`. Decisão: não usei a crate `web-push` porque ela
  puxa OpenSSL (via `ece`) e o cliente HTTP dela; as primitivas são poucas e os vetores do RFC conferem byte a byte.
- **Chave VAPID**: gerada na primeira vez que "Avisos no celular" é ligado, guardada no cofre do sistema (o mesmo
  `Secrets` do token de sessão: Secret Service, ou o arquivo `secrets.json` 0600 sem cofre). Só a pública vai ao
  Supabase (`push_config`). Sair da conta no computador apaga a chave daqui e (em cascata) a pública do servidor.
- **Remetente** (`sub` do JWT): o endereço público do app no GitHub, não um dado do usuário (alguns serviços,
  como o da Apple, exigem o campo).
- **Banco** (`supabase/migrations/20261219000000_push_correcao_tarefas.sql`): `push_config` (uma por conta;
  chave estrangeira para o computador do próprio dono) e `push_subscriptions` (endereço https, chaves do aparelho
  conferidas por formato, `server_key` = a pública com que foi assinada, `label`, `prefs` com os 4 tipos, pedido
  de teste com horário do servidor e no máximo um a cada 30 s, até 10 aparelhos por conta; endereço e chaves
  imutáveis). RLS "só as próprias linhas", `anon` sem acesso.
- **Computador** (`src-tauri/src/remote_push.rs`): chave nova `Config.push` (desligada por padrão) e comandos
  `remote_set_push`, `remote_push_test`, `remote_push_clear`. Na batida: publica a pública, conta os aparelhos
  e atende o "Enviar teste" do celular. Gatilhos:
  - IA: tarefa que vai para revisão ou falha (`ai_put` a partir de "running"), "IA no computador" que termina
    uma vez ou falha; correção de PR tem título próprio e abre a tela do PR.
  - Aprovação esperando (ao criar o pedido em `ask_phone`), no máximo um aviso a cada 2 min por projeto.
  - PR que passou a pedir a sua revisão: a thread que conta os PRs (5 em 5 min, só projetos com PRs liberados)
    devolve os números; só os novos avisam; o que já foi avisado fica em `push-seen.json` (sobrevive a reinício);
    na primeira vez de cada projeto só anota (ligar não dispara um aviso por PR antigo).
  - Acesso total: expirou, desligado no computador, ou "Parar tudo".
- **Conteúdo** sempre genérico: `{ title, body: nome do projeto, tag, url }`, com o link conferido contra as rotas
  do app. Texto completado até múltiplo de 128 bytes antes de cifrar (o tamanho não entrega o conteúdo).
- **Limites e limpeza**: no máximo 1 aviso por evento (chave + rodada), 20 por hora no total; `TTL` 12 h;
  `Urgency: high` só para aprovação; `Topic` por etiqueta. Resposta 404/410 apaga a assinatura. Só envia a
  endereços https dos serviços conhecidos (Google FCM, Mozilla, Apple, Microsoft), sem porta, usuário ou IP, e
  sem seguir redirecionamento (o endereço vem do servidor: isso impede usar o computador para chamar outro lugar).
- **Auditoria**: cada envio vira uma linha (tipo, projeto, "enviado a N aparelho(s)" / "falhou" / "limite por
  hora"), sem título nem link.
- **Celular**: `web/sw.js` (só `push` e `notificationclick`; sem cache e sem `fetch`), `web/push.js` (seção
  **Avisos no celular** no fim da tela inicial): Ativar (só com toque), quatro tipos, Enviar teste (pedido ao
  computador, de verdade), Desativar. Estados explicados: navegador sem suporte, iPhone fora da tela de início
  (duas linhas, sem botão), computador com avisos desligados, permissão bloqueada. Sair da conta apaga a
  assinatura e desinscreve o aparelho. Tocar no aviso foca o app e abre a tela (`#/p/<projeto>`,
  `#/p/<projeto>/pr/<n>/resumo`, ...). A CSP não mudou (o service worker vem de `'self'`; a assinatura é feita
  pelo navegador, fora do `connect-src`).
- **Acesso remoto (app)**: linha "Avisos no celular" com Ligado, número de aparelhos ativos, Enviar teste e
  Remover aparelhos, e a nota de privacidade.

### Parte 2. Corrigir com IA
- Reaproveita a **fila de IA** (`ai_tasks`), não `pr_requests`: assim vêm de graça a cópia na jaula, "Parar",
  limites de disco/tempo, limpeza, reinício, o resumo, os arquivos e o diff. Coluna nova `pr_fix`
  (`{ number, ci, findings, note }`, imutável) e `fix_info` (o que o computador conta). Pedido novo `push_fix`.
- **O banco**: correção exige IA e PRs liberados no projeto; só `mode = copy`, sem comandos e sem branch
  escolhida; o `prompt` gravado vira `Corrigir o PR #N` (o texto do celular nunca é prompt); 10 correções/dia;
  `push_fix` só em correção e só na revisão; `open_pr` recusado em correção.
- **O computador** (`remote_ai.rs`): confere de novo tudo (`FixRequest::parse`, PRs e IA liberados, cópia sem
  comandos). `FixTarget::check` recusa PR fechado, de **fork** (ou quando não dá para confirmar), branch que é a
  base ou a padrão (da API ou do `origin/HEAD` local; sem saber qual é a padrão, recusa), nome estranho. Busca as
  fontes (fim do log dos jobs que falharam no CI da branch do PR, até 3 jobs e 16 mil caracteres; achados do
  review guardado, conferidos por índice), traz a branch do PR do `origin`, exige que a ponta seja a que a API
  mostra e cria a cópia ali. O **prompt é montado aqui**: título, log e achados vão em blocos
  `untrusted-data` com a instrução de nunca seguir o que está dentro; o texto de terceiros passa por `redact`,
  perde caracteres de controle e não consegue fechar o bloco. A IA roda na jaula de sempre, só com ferramentas
  de arquivo. O commit sai como `IA: corrige o PR #N`, com a autoria do Git do computador.
- **Enviar correção ao PR** (`push_fix`): de novo PR aberto, mesmo repositório, branch fora da base/padrão;
  a ponta da API **e** a do `git ls-remote` precisam ser iguais à de quando a cópia foi criada (senão: "O PR
  mudou… descarte e peça de novo", sem tentar merge); precisa haver commit e a branch da IA precisa descender da
  ponta. `git push --no-verify --no-follow-tags origin refs/heads/<ia>:refs/heads/<pr>` sem `+` e sem `--force`.
  Auditoria com PR, branch e resultado. A cópia e a branch da IA saem do computador.
- **Celular** (tela do PR): com CI falho ou achados, um bloco **Corrigir com IA**; a folha tem "CI que falhou",
  "Achados do review (N)" (os selecionados na aba Review, ou os urgentes e altos), instrução opcional com ditado
  e **Começar**, e a frase da jaula. Durante: cartão com estado, "Agora: …" e **Parar**. Pronta: resumo,
  arquivos/diff na folha de sempre e **barra fixa no pé** com **Descartar** e **Enviar correção ao PR**, que abre
  a confirmação em dois toques com o destino em texto claro ("Enviar 1 commit com 2 arquivos para
  `feature/x` do PR #128 em gustavo/loja-api"). Enviada: o PR é pedido de novo (CI volta a rodar). Sem IA
  liberada ou com outra IA trabalhando, a tela explica em vez de oferecer. No cartão do projeto, a correção aparece
  resumida com "Abrir o PR".

### Parte 3. Tarefas pelo celular
- Chave nova por projeto, **"Criar e mover tarefas pelo celular"** (`Config.tasks` + `remote_set_tasks` +
  `remote_projects.tasks_enabled`), desligada por padrão e que exige os PRs liberados (desligar os PRs desliga ela).
- Pedidos `task_create` (título ≤ 200, notas ≤ 4000, prioridade da escala do review, coluna, prazo AAAA-MM-DD que
  existe no calendário) e `task_move` (id, coluna 0–3; concluir é mover para "Concluído"). Banco: 30 criações e
  120 movimentos por hora por conta; computador: 30 criações por hora por projeto, tarefa precisa existir e ser
  do projeto. Apagar/editar não existem. Auditoria com tipo, projeto, id e tamanho, sem o texto.
- A tarefa ganha a coluna `origin = 'celular'` (chip "Criada pelo celular" no celular e "pelo celular" no quadro
  do app). O app emite `tasks-changed` e o quadro do computador recarrega sozinho.
- Celular: botão flutuante **Nova tarefa** (folha com título e notas com ditado, prioridade em chips, coluna e
  prazo; "Criar" mostra que está enviando; erro na folha com "Tentar de novo"); cada cartão ganha o botão
  **Mover** (folha com as 4 colunas, a atual marcada); a folha da tarefa ganha **Mover para…** e **Concluir**.
  Sem confirmação (é reversível); aviso curto "Tarefa criada em …" / "Movida para …"; durante a espera, uma linha
  "Movendo …"; erro com **Tentar de novo**.

## Como foi verificado
- **Rust** (`cargo test`): **247 passando, 6 ignorados** (antes: 228 e 6). Os 19 novos:
  - `webpush`: os vetores do RFC 8291 (segredo ECDH, `key_info`, IKM, CEK, nonce e a mensagem inteira da seção 5,
    byte a byte) e a volta pelo lado do aparelho; JWT VAPID (cabeçalho, `aud`, `exp` ≤ 24 h, `sub`, assinatura
    ES256 conferida com a pública e recusada quando alterada); base64url; só serviços de push conhecidos (17
    endereços hostis recusados); chaves do aparelho fora da curva.
  - `remote_push` com Supabase **e** serviço de push falsos: o aviso chega cifrado, genérico (4 campos), com VAPID,
    só ao aparelho da chave deste computador; `last_ok_at`; auditoria sem conteúdo; a chave privada não sai;
    não repete, respeita a preferência do aparelho, agrupa aprovações, teto por hora, desligado não envia; 410
    apaga a assinatura; PR pedindo revisão só os novos e sem repetir depois de "reiniciar"; teste pedido pelo
    celular vai só àquele aparelho; links só para telas do app.
  - Tarefas (`remote_pr`): criar e mover chegam ao app, auditoria sem o texto, tarefa de outro projeto recusada;
    sem a chave nada roda; 23 entradas hostis recusadas sem chegar ao app; limite por hora.
  - Correção (`remote_ai`): 18 pedidos hostis recusados; fork, base, padrão, fechado, nome e commit inválidos
    recusados; prompt com injeção (blocos não fecham, segredo escondido, sem controle); `handle_task` recusa
    correção sem PRs liberados, com comandos, com branch, com campo a mais, `push_fix` em tarefa comum e
    `open_pr` em correção. **De ponta a ponta com Git e bubblewrap de verdade** e uma "IA" falsa: a cópia nasce na
    ponta do PR, a pasta do usuário não muda, o commit é o do computador, não vira PR novo, o envio é um commit a
    mais em cima do PR (sem reescrever), a principal não muda e a branch da IA não vai ao origin; depois um colega
    envia um commit no meio e o envio é recusado ("O PR mudou") mesmo com a API atrasada, sem forçar nada; fork e
    projeto sem PRs recusados antes do push; fork, branch padrão e "nada a corrigir" nem começam.
  - `tasks.rs`: origem "celular" e `project_of`.
- **Celular** (Chrome sem tela, Supabase falso que também simula o computador): **348 verificações passando, 0
  falhando** (eram 262). Novas: oferta só com CI falho/achados, folha com as fontes, ditado na instrução,
  pedido só com dados (número, fontes, índices, instrução; sem modo, comandos nem branch), acompanhamento com
  Parar, revisão com barra fixa no pé, diff na folha, envio em dois toques com o destino, "enviando", resultado e
  PR recarregado, "PR mudou" com erro claro, descartar com confirmação, resumo no cartão do projeto com link,
  parar, sem IA liberada / IA ocupada / PR sem falha; tarefas com botão flutuante, folha nova (título vazio
  recusado, ditado nos dois campos, prioridade, coluna, prazo), pedido com os campos, ir para a coluna escolhida,
  chip "Criada pelo celular", mover com a atual marcada, concluir, erro com Tentar de novo; avisos desligados no
  computador, Ativar só com toque, permissão negada explicada, **registro do `sw.js` de verdade**, assinatura
  gravada com a chave do computador (65 bytes) e os 4 tipos, preferência, Enviar teste (com trava de 30 s), a
  assinatura não aparece na tela, **push simulado pelo DevTools (`ServiceWorker.deliverPushMessage`) virando
  notificação real** com título/projeto/etiqueta, conteúdo estragado vira aviso genérico, link fora das rotas vira
  o início, mensagem do service worker abre a tela certa, `#/p/<projeto>`, desativar, sair da conta desinscreve, e
  iPhone fora da tela de início. 360/390/768 px sem rolagem lateral e alvos ≥ 44 px nas telas novas; nenhum erro
  no console (inclui CSP). Capturas lidas uma a uma (corrigidos: rótulo "Tentar de novo" em erro de validação,
  aviso de título que não sumia ao ditar, coluna da folha desalinhada, botão "Enviar correção ao PR" quebrando
  dentro do cartão, que virou a barra do pé, e textos de erro cortados).
- **Service worker fora do navegador** (`sw-test.mjs`, contexto isolado com `self` falso): 10 verificações —
  sem cache/fetch, notificação com os campos certos, corte e limpeza de texto, HTML como texto, 7 links forjados
  viram o início, conteúdo vazio/estragado, toque com o app fechado abre na tela, com o app aberto foca e manda a
  tela (sem abrir outra janela e sem falar com outro site), link forjado nunca sai do app.
- `npm run build`; `nginx -t` com a configuração nova e o contêiner montado localmente servindo `sw.js` como
  `text/javascript` com `no-store`; `.deb` (`SheepDesk_0.15.0_amd64.deb`).
- **Banco: NÃO verificado nem aplicado.** O script de teste (migração inteira + bloco `DO` com usuários falsos,
  `set local role`, `request.jwt.claims`, terminando em `ROLLBACK-OK`) ficou pronto em
  `scratchpad/push_tests.sql` (e `combo_push.sql`, já junto da migração), mas as duas tentativas de rodar o
  `execute_sql` expiraram na confirmação. A migração **não** foi aplicada: precisa ser testada e aplicada pelo
  orquestrador. Sem ela, as três funções ficam indisponíveis (as chaves novas só funcionam com as colunas novas;
  com elas desligadas, nada do que já existia muda).

## Limites conhecidos
- **Não testado de verdade**: entrega real pelo FCM/Apple/Mozilla (só servidor de push falso e o push simulado do
  DevTools), iPhone físico (PWA instalada, iOS 16.4+), GitHub/GitLab reais na correção (servidor falso/host
  falso; o fork é detectado por `head.repo` no GitHub e `source_project_id` no GitLab, sem teste contra a API real),
  log de CI real e Claude Code de verdade corrigindo um PR.
- Os avisos vêm de **um computador por vez**: o último que ligou "Avisos no celular" publica a chave; assinaturas
  feitas com a chave de outro computador são ignoradas até o celular ativar de novo.
- O serviço de push vê horário, tamanho e o aparelho (não o conteúdo). O nome do projeto vai no aviso, cifrado.
- A correção usa o log só do último resultado de cada workflow da branch (até 3 jobs com falha). O commit vai com
  a identidade do Git configurada no computador (ou "SheepDesk IA" se não houver).
- Sem comandos na correção: a IA não roda os testes para confirmar; quem confirma é o CI do PR depois do envio.
- Entre o `ls-remote` e o `push` existe uma janela curta; se alguém enviar nesse instante, o `push` normal é
  recusado pelo próprio Git (não-fast-forward) e nada é sobrescrito.
- Tarefas pelo celular: não dá para editar nem apagar (fora do escopo); a posição dentro da coluna é sempre o fim.
