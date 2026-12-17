# PRs, code review e tarefas pelo celular

Plano para três coisas, escrito antes de qualquer código:

1. **Comentar os achados do code review no PR** (além de criar tarefas), no app do computador e pelo celular.
2. **Ver os PRs do projeto e fazer code review pelo celular.**
3. **Ver as tarefas do projeto pelo celular.**

## O que já existe (e vamos reaproveitar)

- `assistant.rs`: `pulls` (lista), `pull_detail` (PR + arquivos com patch), `ai_run` (roda o review com o provedor de IA configurado no computador), `pr_results` (review/resumo guardados no SQLite), `review_create_tasks` (achados viram tarefas), `publish_summary` (já posta um comentário no PR).
- `github.rs` e `gitlab.rs`: os dois já têm `comment(owner, repo, número, texto)`. Então comentar no PR funciona nos dois sem API nova.
- `review.rs`: o achado já tem severidade, arquivo, linha, título, descrição e sugestão.
- `tasks.rs`: tarefas em 4 colunas (a fazer, em andamento, em revisão, concluído), com prioridade, prazo e cronômetro.
- Celular: fila de pedidos pelo Supabase, validação local no computador, folha de baixo, seções, confirmação em folha e ditado por voz.

## Decisões de desenho

| Tema | Decisão | Por quê |
|---|---|---|
| Quem roda o review | O computador, com o provedor de IA que você já configurou. O celular só pede e acompanha. | Sem chave nem custo novo; o token do GitHub/GitLab nunca sai do computador. |
| Comentário no PR | **Um comentário geral** com os achados escolhidos, agrupados por severidade. Comentários em linha ficam para uma segunda etapa. | Funciona igual no GitHub e no GitLab. Em linha exige a posição exata no diff e muda por plataforma. |
| Segurança do comentário | Sempre mostra uma **prévia editável** e só posta depois do toque em "Comentar no PR". O destino aparece escrito ("PR #123 de owner/repo, visível para quem vê o PR"). | O comentário sai com o seu nome e o texto veio de uma IA lendo código de terceiros (pode ter sido influenciada). |
| Liberação | Chave nova por projeto no app: **"PRs e code review pelo celular"**. Desligada por padrão e **separada** da IA e do Acesso total. | Quem não quer isso não expõe nada. |
| Dados no servidor | Lista de PRs e review: 24 h. Diff dos arquivos: só quando você abre, apagado em 1 h. | Mesmo padrão dos diffs da IA. Em repositório privado o código passa pelo Supabase; está dito na nota de privacidade. |
| O que o celular NÃO faz | Aprovar, pedir mudanças, mesclar ou fechar PR. | Fora do pedido; é a ação mais difícil de desfazer. |
| Limites | Um review por vez por projeto, 10 por dia, comentário até 60 mil caracteres, no máximo 1 comentário a cada 10 segundos. | Custo de IA e abuso. |
| Tarefas | **Somente leitura** na primeira etapa. | Pedido atual é "visualizar". Mover de coluna e criar tarefa (com ditado) vêm depois. |

## Como os dados chegam ao celular

O desenho segue o que já funciona nas tarefas de IA:

- Tabela nova `pr_requests` (dono, máquina, projeto, tipo, parâmetros, estado, resultado, expiração). O celular cria o pedido, o computador pega, valida, executa e grava o resultado.
- Tipos: `list` (PRs abertos), `detail` (PR, descrição e arquivos), `diff` (patch de um arquivo), `review` (rodar o review), `tasks` (criar tarefas a partir dos achados), `comment` (postar o comentário), `project_tasks` (ler as tarefas).
- O computador valida tudo localmente: projeto liberado, número do PR do repositório do projeto, índices dos achados, tamanho do texto. Nada do servidor vira caminho, comando ou URL.
- Banco com RLS por dono, gatilhos que travam estados e campos, uma tarefa viva por tipo e projeto, limites diários, e testes com rollback como nas migrações anteriores.
- Progresso do review: estado (lendo o PR, analisando parte 2 de 4, organizando os achados), tempo decorrido e cancelar.

## Parte visual

Hoje o celular é uma página só com cartões. Lista de PRs e de tarefas ficam longas demais para viver dentro de um cartão, então a proposta é **telas próprias**, sem perder a tela inicial.

### Navegação
- No cartão do projeto, duas linhas de resumo tocáveis: **"PRs abertos · 4 · 1 pede sua revisão"** e **"Tarefas · 3 em andamento"**. Elas só aparecem se o projeto estiver liberado.
- Cada uma abre uma **tela cheia** com barra no topo fixa (Voltar, título, Atualizar). O Voltar do celular funciona, no mesmo estilo de histórico das folhas.
- A tela inicial continua igual.

### Lista de PRs
- Filtros em chips, numa linha rolável: **Todos · Pedem minha revisão · Meus · CI falhando**.
- Cada PR é um cartão curto: `#123` e título (até 2 linhas), autor, `branch → base`, `+X −Y`, chip de CI (verde, vermelho, rodando), etiqueta "Rascunho" e um chip de review:
  - **Sem review**, **Revisado: 2 urgentes · 3 altos**, ou **Desatualizado** (o PR recebeu commits depois do review).
- "Atualizado há 2 min" no topo, botão Atualizar, estado vazio com orientação ("Nenhum PR aberto neste projeto").

### Tela do PR
Cabeçalho com título, autor, estado e CI. Embaixo, abas curtas: **Resumo · Arquivos · Review**.
- **Resumo:** a descrição com formatação básica segura (parágrafos, listas, código e links https; nunca HTML) e o estado do CI.
- **Arquivos:** lista com M/A/D, nome, pasta e +/−. Tocar abre o diff só daquele arquivo, na mesma folha que já existe para a IA (rolagem horizontal só no código).
- **Review:** a parte principal, descrita abaixo.

### Aba Review
1. **Sem review:** explicação em uma frase, qual provedor e modelo serão usados e o botão **Fazer code review**.
2. **Em andamento:** barra de progresso com a etapa, tempo decorrido e **Cancelar**.
3. **Pronto:**
   - Quatro contadores por severidade (Urgente, Alto, Médio, Baixo), que também filtram, igual ao app do computador.
   - O parecer geral, cortado em poucas linhas, com "Ler tudo".
   - Lista de achados compacta: faixa colorida da severidade, título, `arquivo:linha` e marcas "tarefa criada" ou "comentado". Tocar abre uma folha com a descrição, a sugestão (código com rolagem lateral) e **Ver no diff**.
   - Cada achado tem uma caixa de seleção grande, e há **Selecionar visíveis**.
   - **Barra de ações fixa no pé** assim que houver seleção: "3 selecionados", **Criar tarefas** e **Comentar no PR**. Os botões não ficam perdidos no fim da lista.
   - Aviso amarelo quando o PR recebeu commits depois do review, com **Revisar de novo**.
4. **Comentar no PR (folha):** título, destino em texto claro, **prévia editável** do comentário (com ditado por voz), contador de caracteres, botão **Comentar no PR**. Depois de postar, um aviso curto e o link para abrir o comentário (só https). Os achados ficam marcados como comentados e não entram duas vezes sem você confirmar.

### Tela de tarefas do projeto
- Controle segmentado no topo, com contagem: **A fazer · Em andamento · Em revisão · Concluído**. Mostra uma coluna por vez, para não rolar sem fim.
- Cartão da tarefa: título, chip de prioridade quando veio de um achado (cores iguais às do review), prazo (vermelho se vencido), indicador de cronômetro rodando e, se veio de um review, "PR #123".
- Tocar abre uma folha com as notas completas, o tempo registrado e o link do PR.
- Estados vazios por coluna ("Nada em andamento").

### No app do computador
- No painel do review (`ReviewPanel.tsx`), ao lado de "Criar tarefas": **Comentar no PR**, que usa a mesma seleção de achados e abre um modal com prévia editável.
- O achado comentado ganha a marca "comentado", como já acontece com "tarefa criada".
- A tarefa criada pelo celular aparece no quadro de tarefas como as demais.
- A nota de privacidade e a tela "Acesso remoto" ganham a chave nova por projeto.

## Etapas

1. **Computador, comentário no PR** (vale já para o app desktop): comando que monta o comentário agrupado por severidade, valida e posta; marca os achados; testes com um servidor falso de GitHub e de GitLab; botão e modal no `ReviewPanel`.
2. **Banco e fila:** migração `pr_requests`, chave por projeto, limites, testes com rollback e advisors.
3. **Computador, atendimento dos pedidos:** módulo novo para listar, detalhar, rodar o review, criar tarefas, comentar e ler tarefas, com a validação local e a nota de privacidade.
4. **Celular:** roteador de telas, lista de PRs, tela do PR, aba Review, folha de comentário e tela de tarefas.
5. **Verificação:** testes em Rust, teste de navegador em 390 px com capturas de todas as telas, um teste real do comentário em um repositório de teste, instalador novo e este documento atualizado com "Como foi verificado" e "Limites conhecidos".

## Fora do escopo agora
Comentários em linha no diff, aprovar ou mesclar PR, mover ou criar tarefas pelo celular, notificação com a página fechada, tema claro.

## Decisões confirmadas
1. As tarefas do projeto são vistas **pelo celular**.
2. Primeira etapa das tarefas: **somente leitura**.
3. Comentário no PR: **um comentário geral** com os achados escolhidos (em linha fica para depois).

## Como ficou (implementado em 18/12/2026)

### Etapa 1: comentar os achados no PR (app do computador)
- `review.rs`: o achado ganhou `commented_at` (com `serde(default)`, então reviews antigos continuam carregando). `comment_markdown` monta **um comentário geral**: título "Code review: N apontamentos", grupos Urgente → Alto → Médio → Baixo, cada achado com título, `arquivo:linha`, descrição e sugestão, e um rodapé dizendo que veio do code review feito com IA no SheepDesk. `check_indexes` (escolha não vazia, sem repetição, até 200, só índices que existem) e `check_comment` (não vazio, até 60 mil caracteres, contados como caracteres) valem para o app e para o celular.
- **Menções:** `@fulano` escrito pela IA ganha um caractere invisível depois do `@` e não notifica ninguém. Dentro de código (cercas e crases) e em e-mails nada muda. Texto digitado pelo usuário na prévia não é mexido.
- `github.rs`/`gitlab.rs`: `post_comment` devolve o endereço do comentário (GitHub: `html_url`; GitLab: `.../-/merge_requests/N#note_ID`), só se for https. `comment` continua igual para quem já usava.
- `assistant.rs`: `review_comment_preview` (só gera o texto, o destino em texto claro e quais achados já foram comentados) e `review_post_comment` (posta o texto final, revalidado). Achado já comentado só vai de novo com confirmação explícita (`repeat`). A marca "comentado" só é gravada se o review guardado ainda for o mesmo de antes do envio; erro do GitHub/GitLab não marca nada.
- `ReviewPanel.tsx`: botão **Comentar no PR** ao lado de **Criar tarefas**, com a mesma seleção (agora dá para selecionar também achados que já viraram tarefa; "Criar tarefas" conta só os que ainda não têm). Modal com destino, aviso de que o texto veio de uma IA, prévia editável, contador, caixa "comentar de novo" quando preciso, erro e sucesso com link para o comentário. O achado ganha a marca "✓ comentado".

### Etapa 2: banco (`supabase/migrations/20261218000000_prs_pelo_celular.sql`, **aplicada** no projeto Sheepdesk)
- `remote_projects.pr_enabled` (padrão falso) e `pr_info` (só contagens para o cartão, até 4 KB).
- `pr_requests` com RLS por dono, `kind` fechado (`list`, `detail`, `diff`, `review`, `tasks`, `comment`, `project_tasks`), `params` até 256 KB e conferidos por tipo (`pr_params_ok`), `result` até 1,5 MB, `progress`, `error`, `cancel_requested`, horários do servidor.
- Gatilho `pr_requests_guard`: só cria se o computador oferece `pr_enabled` naquele projeto; força o estado inicial; trava máquina, dono, projeto, tipo, parâmetros e datas; transições `pending → running|cancelled|expired` e `running → done|failed|cancelled`; a resposta só entra junto com o "pronto" (depois só pode ser apagada); cancelamento não se desfaz. Limites (com trava por dono para dois aparelhos): **1 review vivo por projeto** (índice único + erro 23505), **10 reviews/dia**, **1 comentário a cada 10 s e 50/dia**, 20 pedidos na fila por projeto e 600 pedidos/hora.
- `claim_pr_request` (expira os vencidos e entrega um por vez com `skip locked`). Funções `security invoker` com `search_path` vazio; `anon` não executa nada; o gatilho não é executável por ninguém.
- Batida: o diff (resposta dos pedidos `diff`) some em **1 h**; todos os pedidos (lista, detalhe, review, texto do comentário, tarefas) em **24 h**.

### Etapa 3: o computador atende (`src-tauri/src/remote_pr.rs`)
- Chave nova por projeto em **Acesso remoto**: "PRs e code review pelo celular" (`Config.pr` + `remote_set_pr`), separada da IA e do Acesso total. Ligar publica `pr_enabled`; desligar vale na hora aqui, cancela o que estiver rodando e apaga do servidor os pedidos e respostas do projeto. Desmarcar o projeto e sair da conta também cancelam.
- Até 4 pedidos ao mesmo tempo, cada um na sua thread (um review demorado não trava a lista). Tudo é conferido aqui de novo: projeto liberado neste computador, id do pedido em formato UUID, tipo da lista fechada, número de PR inteiro entre 1 e 2³¹−1, caminho de arquivo sem `..`, absoluto ou controle (e precisa estar na lista de arquivos do PR), índices inteiros sem repetição, texto do comentário. O repositório é sempre o `origin` do projeto local, nunca algo vindo do servidor.
- Reaproveita o app: `execute` foi dividido em `execute_on`/`execute_with` (o andamento vai para uma função, que no app é o evento de sempre e pelo celular também atualiza `progress`); `review_create_tasks` virou `create_review_tasks`; o comentário usa `post_review_comment`. O review pelo celular entra na mesma lista de trabalhos do app (`jobs`): app e celular não revisam o mesmo PR ao mesmo tempo, e o "Cancelar" do app também para o do celular.
- Respostas: lista (até 50 PRs, com CI por branch, selo do review guardado, "pede minha revisão", "meus" e +/− dos 20 mais recentes, buscados com cache por ETag), detalhe (cabeçalho, descrição até 20 mil caracteres, até 500 arquivos sem o diff, CI da branch, provedor/modelo que será usado, review guardado com o trecho de comentário de cada achado), diff de um arquivo (até 200 KB), review (com etapa: "Baixando dados", "Revisando o código: parte X de Y", "Organizando os achados"), tarefas criadas, comentário (endereço e achados marcados) e tarefas do projeto (por coluna, com prioridade, prazo, tempo, cronômetro e PR de origem tirado das notas). Antes de sair, todos os textos passam por `redact` (tokens, senhas e chaves óbvios). Resposta acima de 1,2 MB não é enviada (o celular recebe o erro).
- Auditoria (`audit.log`): review iniciado pelo celular, comentário postado ou que falhou (com número do PR, quantos achados e o tamanho, **sem o texto**) e ligar/desligar a chave.
- Recuperação: na batida, pedidos "em execução" que este processo não conhece (o app reiniciou ou a resposta se perdeu) viram "falhou" com explicação. O resultado é regravado até a conexão voltar. Pedido duplicado não acontece (o `claim` entrega cada pedido uma vez; dois aparelhos esbarram no índice único do review e no limite de 10 s do comentário; comentar de novo os mesmos achados exige `repeat`).
- O cartão do projeto mostra contagens: uma thread separada conta os PRs abertos a cada 5 min (e toda lista pedida pelo celular atualiza a conta); as tarefas por coluna vão na batida.

### Etapa 4: celular (`web/prs.js`, `web/style.css`)
- Telas próprias com histórico por hash (`#/p/<id>/prs`, `#/p/<id>/pr/<n>/<aba>`, `#/p/<id>/tarefas/<coluna>`): barra fixa no topo com Voltar, título e Atualizar; o Voltar do celular funciona (aba e coluna trocam sem empilhar); abrir um link direto (ou recarregar) entra na tela certa e Voltar leva ao início.
- Linhas "PRs abertos · 4 · 1 pede sua revisão" e "Tarefas · 1 em andamento" no cartão, só com a chave ligada.
- Lista: filtros em chips (Todos, Pedem minha revisão, Meus, CI falhando, com contagem), cartões com número, título em até 2 linhas, autor, `branch → base`, +/−, chips de CI, Rascunho e review ("Sem review", "Revisado: 2 urgentes · 3 altos", "Desatualizado"); "Atualizado há…", vazio e erro com Tentar de novo. O que já foi baixado aparece na hora e é renovado se tiver mais de 1 minuto (parado na tela, de 5 em 5).
- PR: cabeçalho (título, autor, branches, Aberto/Rascunho, CI, +/−, Abrir no GitHub) e abas **Resumo** (CI e descrição em Markdown básico feito só com `textContent`: parágrafos, títulos, listas, citação, código com rolagem lateral, negrito, links só https; HTML aparece como texto), **Arquivos** (M/A/D, nome, pasta, +/−; tocar pede o diff só daquele arquivo e mostra na folha de diff de sempre) e **Review**.
- Review: sem review (explicação, "Usando Claude Code · modelo", Fazer code review), em andamento (barra com a parte X de Y, etapa, tempo e Cancelar), pronto (4 contadores que filtram, parecer cortado com Ler tudo, achados com faixa de cor, `arquivo:linha`, marcas "Tarefa criada"/"Comentado", caixa de 44 px, Selecionar visíveis, folha do achado com descrição, sugestão e Ver no diff), aviso amarelo de PR desatualizado com Revisar de novo, e a **barra fixa no pé** ("2 selecionados", Criar tarefas, Comentar no PR).
- Folha "Comentar no PR": destino em texto claro, aviso de que o texto é da IA, prévia editável com ditado, contador, caixa "comentar de novo" quando preciso, **confirmação em dois toques** ("Postar agora, com o seu nome, no PR #…?"), depois o link https do comentário; os achados ficam marcados.
- Tarefas: controle segmentado com as 4 colunas e a contagem, cartões com prioridade (cores do review), prazo (vermelho se vencido), cronômetro rodando e PR de origem; folha com notas, tempo registrado e link do PR. **Só leitura.**

### Nota de privacidade (tela Acesso remoto)
Texto novo: o que passa pelo servidor (título, descrição, lista de arquivos e diff dos arquivos abertos, inclusive de repositório privado; o review; o texto do comentário; as tarefas com notas), por quanto tempo (diff 1 h, resto 24 h), que o token não sai do computador, que o comentário sai com o nome do usuário e fica na auditoria sem o texto, que o celular não aprova, não pede mudanças, não mescla nem fecha PR, e que desligar apaga os pedidos do servidor.

## Como foi verificado
- **Rust:** `cargo test` com 228 passando e 6 ignorados (antes: 206 e 6). Os 22 novos cobrem: formato e agrupamento do comentário, menções desfeitas sem tocar em código, limites de índices e de texto, dado antigo sem `commented_at`; comentário com **GitHub falso** (URL, só os escolhidos marcados, recusa repetir sem confirmação e sem chamar a API, texto editado chega como foi revisado, entradas ruins não chegam à API, erro 403 e falta de token não marcam nada) e com **GitLab falso** (nota no MR certo, URL não-https descartada); **review de ponta a ponta com GitHub falso e "IA" falsa** (provedor compatível com OpenAI num servidor local, resposta em streaming; confere severidade normalizada, etapas de andamento, o aviso contra instruções do PR no prompt, o resultado guardado e o trecho do comentário sem menção viva; cancelado antes, nada é guardado); tarefas do projeto por coluna com PR de origem (e `javascript:` não vira link); estado do CI; e o atendimento dos pedidos com **Supabase falso**: lista e detalhe com segredo escondido, sem a chave nada roda (nem consulta a fila), projeto de outro computador, 17 entradas hostis recusadas sem chegar ao app, id que não é UUID ignorado, comentário/tarefas/tarefas do projeto chegando ao app com auditoria sem o texto, review com andamento e auditoria, **cancelar pelo celular** e **desligar o projeto** param o review, limite de 4 simultâneos, **reinício** encerrando o que ficou pela metade, contagens do cartão e validação de caminhos.
- **Banco:** a migração inteira mais um bloco `DO` (usuários falsos em `auth.users`, `set local role`, `request.jwt.claims`) rodaram juntos terminando em `ROLLBACK-OK`, cobrindo: sem `pr_enabled` não cria, estado inicial forçado, 10 parâmetros inválidos recusados, imutabilidade (tipo, parâmetros, projeto), resposta fora de hora recusada, transições, `claim` entrega uma vez só, 1 review vivo (erro 23505), 10 reviews/dia, 1 comentário a cada 10 s, isolamento entre dois usuários (não vê, não altera, não apaga, não pega da fila, não cria em projeto alheio nem em nome de outro), `anon` sem acesso, permissões das funções, TTL (diff sem resposta depois de 1 h, detalhe de 2 h mantido, pedido de 25 h apagado, pendente vencido expira) e apagar em cascata. O teste achou dois erros antes de aplicar (o gatilho não podia chamar a conferência de parâmetros com o papel do usuário; parâmetro ausente passava como nulo), corrigidos. Depois a migração foi aplicada com `apply_migration` e conferida. `get_advisors` (segurança): só os avisos antigos (`rls_auto_enable` e proteção de senha vazada). O script do teste ficou fora do repositório (`scratchpad/pr_tests.sql` da sessão).
- **Celular:** teste de navegador sem tela (Chrome, Supabase falso que também simula o computador): **262 verificações passando, 0 falhando** (eram 177; as anteriores continuam passando). Novas: linhas no cartão, lista, filtros, Atualizar, título malicioso como texto, PR com Markdown seguro (HTML e `javascript:` não viram nada), abas trocando o hash, arquivos e diff sob demanda, contadores que filtram, seleção e barra fixa, folha do achado e Ver no diff, criar tarefas, comentar com prévia editada, ditado e atualização sem perder o texto, confirmação em dois toques, link do comentário, achados marcados, repetir exige confirmação, erro do servidor na folha, Voltar do celular (PR → lista → início), PR desatualizado, review nos três estados com cancelar, lista vazia e com erro, tarefas nas 4 colunas (prazo vencido, cronômetro, PR, HTML como texto, vazio, só leitura), link direto recarregando a página, computador offline, e 360/390/768 px sem rolagem lateral e com alvos ≥ 44 px (menos links dentro de parágrafos). Capturas lidas uma a uma; corrigidos alinhamento dos achados e da lista, faixa de cor do achado selecionado, contagens das colunas e o histórico das folhas abertas por cima de outra.
- `npm run build` e `npm run tauri build -- --bundles deb` (SheepDesk_0.15.0_amd64.deb).

## Limites conhecidos
- **Não testado de verdade:** o app contra o Supabase real (o banco foi testado direto no SQL, e o app contra um servidor falso), GitHub/GitLab reais (só servidores falsos; o teste real do comentário num repositório de teste não foi feito porque exigiria o token do usuário), IA real no review pelo celular e celular físico (iOS: `inert`, `sticky` e gesto de voltar).
- O comentário é **um só, geral**; comentários em linha ficam para depois. Menções escritas pelo próprio usuário na prévia notificam normalmente.
- O texto do comentário montado no celular usa o trecho de cada achado vindo do computador; o título, os grupos e o rodapé são montados no celular com o mesmo formato do app (duas cópias pequenas do mesmo formato).
- +/− na lista só nos 20 PRs mais recentes (a API de lista não traz esse número); "Pedem minha revisão" e "Meus" dependem do computador saber qual é a sua conta (com login anônimo ficam vazios, e a tela avisa).
- O review pelo celular aparece no app do computador só depois de reabrir o PR (o andamento vai para a janela, mas ela não sabe que o trabalho começou).
- A redação de segredos é uma rede de segurança, não garantia; o diff e a descrição de repositório privado passam pelo Supabase (1 h e 24 h).
- O celular não recebe aviso com a página fechada; o resultado do review fica guardado e aparece ao abrir.
- O limite de 10 reviews/dia e de 50 comentários/dia vale por conta, somando os computadores.
