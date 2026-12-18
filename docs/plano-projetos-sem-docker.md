# Plano: projetos sem Docker (sem compose)

Hoje o SheepDesk parte do princípio de que todo projeto tem um `docker compose`. Um projeto sem
compose (uma CLI, uma lib, um front que roda com `npm run dev`) gera avisos de erro do tipo
"no configuration file provided: not found" no cartão, no topo do projeto e no celular.

Objetivo: o projeto sem compose não mostra erro nenhum por isso; as abas e ações de container
somem; todo o resto (Git, PRs, tarefas, terminais, testes, cliente HTTP, `.env`, IA, chat do
projeto, IA remota) funciona como sempre. Projetos com Docker ficam exatamente como estão.

## O que presumia Docker (levantamento antes de mexer)

### Backend (`src-tauri/src`)

- `lib.rs`
  - `App::load`: para **todo** projeto roda `docker compose config --format json`. Sem arquivo,
    o erro do compose vira `Loaded.config = Err(...)`, que é cacheado.
  - `App::snapshot` (chamado a cada 4 s pelo front e pelo acesso remoto): coloca esse erro em
    `ProjectView.error` (é a mensagem vermelha) e ainda roda `docker ps` + `docker inspect`
    para o runner do projeto.
  - `compose`, `compose_live`, `up_observed`, `down`, `stop_service`, `restart_service`,
    `rebuild_service`, `stop_container`: dependem do compose (falhariam com a mensagem crua do Docker).
  - `docker_stats` (polling do front): listava containers de todos os projetos.
  - `wait_project_ready` (perfis com "esperar ficar pronto"): exigia containers no ar; sem compose,
    esperava até o tempo acabar e avisava "Timeout".
  - `term_open` com `shell = "container"`: `docker compose exec` no serviço.
  - Menu da bandeja: "Subir" / "Parar" para todo projeto.
  - `add_project`: já só exigia que a pasta existisse (o texto do diálogo é que pedia o compose).
- `docker.rs`: leitura do compose, containers, conflitos de porta, stats, disco.
- `sail.rs`: lista própria dos nomes de arquivo do compose (para o Laravel Sail).
- `compose_run.rs`: `docker compose up` com progresso (`compose-progress`).
- `docker_ext.rs`: arquivos dentro do container (`ensure_service_in_project`, usa `config?`) e
  redes/volumes do projeto (`resolve_project_resources`: rodava `docker ps` antes de olhar o compose).
- `logs.rs`: `logs_tail` / `logs_follow` rodavam `docker compose logs` sem olhar se havia compose.
- `database.rs`: bancos de serviços do compose (usa `config?`); SQLite na pasta não depende de Docker.
- `redis.rs`, `infra.rs`: Redis, e-mail local e filas vêm de serviços do compose (`config?`).
- `migrations.rs`: `compose_php_service` rodava `docker compose ps` em todo projeto Laravel sem Sail.
- `tests_runner.rs`: `running_services_for` rodava `docker ps` ao detectar frameworks de teste.
- `audit.rs`, `updates.rs`, `scripts.rs`: usam os serviços do compose só se houver (lista vazia sem compose).
- `assistant.rs` (chat do projeto): inclui serviços e logs do compose quando existem (já tolerante).
- `health.rs`: healthchecks HTTP, não dependem de Docker.
- `remote.rs`: o celular pode pedir subir, parar, reiniciar, logs e "atualizar e subir";
  `publish_services` publica `services` (vazio sem compose) a partir do `snapshot`.
- `remote_ai.rs`, `remote_full.rs`, `remote_pr.rs`: só Git/pasta, não dependem de Docker.

### Front (`src`)

- `App.tsx`
  - Aba inicial fixa em `"containers"`; abas Containers, Logs, Banco, Infra sempre ou quase sempre visíveis.
  - Banner vermelho com `p.error` no topo do projeto e no cartão da visão geral.
  - Botões "Subir/Derrubar" e "Iniciar ambiente" no topo; "Subir/Derrubar" no cartão.
  - Paleta de comandos: "Subir X / Derrubar X" e "Ir para aba Containers/Logs/Infra" para todos.
  - Perfis (`activate`) chamam `api.up` para todo projeto do perfil.
  - `explain` pede `logs_tail` mesmo sem compose.
  - Contadores "N de M projetos no ar" contam projetos sem Docker como "parados".
  - Diálogo "Adicionar projeto": "Pasta (com o arquivo compose)".
  - Snippets com destino "container" abrem `docker compose exec` em qualquer projeto.
- Painel de containers (dentro de `App.tsx`), `HealthChecks` (só aparecia na aba Containers),
  `DockerResources` (redes/volumes por projeto), `ContainerFilesModal`, `Logs.tsx`.
- `InfraTab.tsx` (`useInfraOverview`), `Database.tsx` (`useDbServices`): já toleravam erro (lista vazia).
- `UnifiedLogs.tsx`, `OverviewCockpit.tsx`, `ComposeProgress.tsx`, `DockerCleanup.tsx`:
  globais; sem serviços simplesmente não mostram nada (já tolerantes).
- `RemoteModal.tsx`: opção "Permitir ver logs" (logs de container) para todo projeto.
- `TerminalsTab.tsx`, `Profiles.tsx`: listas de serviços para shell "container" (vazias sem compose).

### Celular (`web/app.js`)

- Seção "Serviços" sempre presente, com "Subir" e "Parar", e "Nenhum serviço encontrado" sem serviços.
- Botão "Atualizar e subir" na seção Git.

## Decisões

1. **Uma noção central, calculada no backend: `has_compose`.**
   `docker::has_compose(host_dir)` olha só arquivos da pasta (sem rodar o Docker):
   `compose.yaml`, `compose.yml`, `docker-compose.yaml`, `docker-compose.yml` (os nomes que o
   `docker compose` procura sozinho), ou `COMPOSE_FILE` não vazio no `.env` da pasta (quem configurou
   isso quer Docker, mesmo com o arquivo em outro lugar). Segue symlinks (`is_file`); pasta com nome de
   arquivo e symlink quebrado não contam. Não é guardado no banco: é recalculado, então não há
   migração e não fica desatualizado.
2. **`Loaded.has_compose` e `ProjectView.has_compose`.** Sem compose, `load` nem chama o Docker e
   `config` fica `Err(NO_COMPOSE)`, com a mensagem neutra "Este projeto não usa Docker (não há arquivo
   compose na pasta)". Assim, todo lugar que já fazia `loaded.config?` recusa com uma frase clara, sem
   código novo. O `snapshot` não preenche `error` (sem vermelho) e pula `docker ps`/`inspect`.
3. **Guardas explícitas onde se usava só a pasta para chamar o Docker**: `compose`, `compose_live`,
   `up_observed`, `stop_container`, `logs_tail`, `logs_follow` (via `App::compose_location`),
   redes/volumes, terminal `container`, `docker_stats`, `compose_php_service`, `running_services_for`,
   `wait_project_ready` (sem compose, valem só os healthchecks) e o menu da bandeja.
4. **Detecção que se atualiza sozinha.** O cache de `load` é revalidado a cada uso comparando
   `has_compose` com os arquivos atuais (custa alguns `stat`). Criar ou apagar o compose muda o projeto
   no próximo ciclo do polling (4 s), sem reiniciar e sem precisar de "Atualizar".
5. **Esconder em vez de desabilitar.** Abas Containers, Logs e Infra somem; Banco continua se houver
   SQLite na pasta (não depende de Docker). A aba aberta passa a ser Git (ou Terminais, se não for
   repositório) quando a escolhida não existe no projeto — é derivada, então voltar a um projeto com
   Docker mantém a aba Containers. No lugar das abas, uma linha discreta: "Este projeto não usa Docker"
   (com dica de que criar um compose faz as abas aparecerem).
6. **Healthchecks HTTP continuam disponíveis**: sem a aba Containers, aparecem na aba HTTP.
7. **"Iniciar ambiente" continua** em projeto sem Docker: não sobe nada, só abre os comandos salvos
   nos terminais (na paleta: "Abrir comandos salvos de X"). Perfis fazem o mesmo para esses projetos.
8. **Celular sem migração.** A coluna `services` é `not null`, e acrescentar uma coluna exigiria
   migração (fora do escopo). Regra no `web/app.js`: sem serviços, a seção "Serviços" e o botão
   "Atualizar e subir" não aparecem; se o cartão ficar vazio, mostra "Sem serviços Docker neste projeto."
   No computador, `remote.rs` recusa subir/parar/reiniciar/logs sem compose (sem chamar o Docker) e
   "atualizar e subir" vira só "atualizar", com a nota "não há o que subir".
9. **Pasta sumida continua sendo erro**: sem compose e sem a pasta, o `snapshot` mostra
   "Pasta do projeto não encontrada", em vez de esconder o problema.
10. **Projetos com Docker inalterados**: com compose, o caminho do código é o mesmo de antes
    (mesmo comando, mesmo cache, mesmos erros do compose, inclusive compose inválido). Os textos
    "N de M projetos no ar" só mudam quando há projeto sem Docker na lista.

## Como ficou

### Backend
- `docker.rs`: `COMPOSE_FILES` (agora compartilhado com `sail.rs`), `NO_COMPOSE`, `has_compose`,
  `require_compose`, `load_config` (decide se roda o `docker compose config`).
- `lib.rs`: `Loaded { has_compose }` + `require_compose()`, `App::compose_location`,
  `ProjectView.has_compose`; `load` revalida o cache pelo arquivo; `snapshot` sem erro e sem Docker para
  projeto sem compose; guardas em `compose`, `compose_live`, `up_observed`, `stop_container`,
  `docker_stats`, `wait_project_ready`, `term_open` (container) e bandeja.
- `logs.rs`, `docker_ext.rs`, `migrations.rs`, `tests_runner.rs`: guardas sem chamar o Docker.
- `remote.rs`: `gate_without_compose` e "atualizar e subir" sem compose = só atualizar.

### Front
- `api.ts`: `Project.has_compose` e `usesDocker(p)`.
- `App.tsx`: abas e aba efetiva, linha "Este projeto não usa Docker", healthchecks na aba HTTP,
  sem "Subir/Derrubar" (topo, cartão, paleta, bandeja), "Iniciar ambiente" só abre comandos salvos,
  perfis não chamam `up`, `explain` não pede logs de container, snippets "container" caem no terminal
  normal, cartão "Sem Docker" na visão geral (bolinha vazada), contadores só com projetos Docker,
  diálogo "Adicionar projeto" com compose opcional e estado vazio sem exigir Docker.
- `RemoteModal.tsx`: "Permitir ver logs" some para projeto sem Docker (a não ser que já esteja ligado,
  para poder desligar).
- `styles.css`: `.dot.none` e `.tabs-note`.
- `web/app.js`: seção "Serviços" e "Atualizar e subir" só com serviços; linha explicativa no cartão vazio.
  Sem `innerHTML`, CSP intocada.

## Como foi verificado

- `cargo test`: 256 testes passando (9 novos), 7 ignorados (precisam de Docker/rede; 1 deles é novo).
  Novos em `docker.rs`: nomes padrão; sem compose não chama o Docker e devolve `NO_COMPOSE`;
  compose que aparece depois (e some de novo); compose inválido continua sendo projeto Docker com o
  erro de sempre; `COMPOSE_FILE` no `.env` (vazio não conta); pasta inexistente, caminho vazio, pasta
  com nome de arquivo, espaços/acentos, barra no final; symlink da pasta, symlink do arquivo e symlink
  quebrado. Em `remote.rs`: subir/parar/reiniciar/logs recusados sem compose e liberados com compose,
  Git liberado; a recusa chega ao celular como texto simples.
- Com o Docker real (`cargo test -- --ignored`): o teste de integração antigo
  (`conversa_com_o_docker_de_verdade`, regressão do caminho com compose) e o novo
  `detecao_com_o_docker_de_verdade` passam.
- `npm run build` (tsc + vite) sem erros. Instalador: `npm run tauri build -- --bundles deb`.
- Front no Chrome headless com a API do Tauri simulada (dois projetos, um com e um sem compose),
  capturas lidas: visão geral (cartão "Sem Docker", contadores só com o projeto Docker), projeto sem
  Docker abrindo direto na aba Git com a linha "Este projeto não usa Docker", aba HTTP com os
  healthchecks, projeto com Docker idêntico (Containers, Logs, Derrubar, redes/volumes) e o diálogo
  de adicionar projeto. Nenhuma chamada de `up`/`down`/`logs`/`docker_*` para o projeto sem Docker.
- Cartões do celular (`web/`) renderizados no Chrome headless com rede bloqueada: com Docker igual a
  antes; sem Docker sem "Serviços" e sem "Atualizar e subir"; sem nada, a linha explicativa.

## Limites conhecidos

- A detecção olha só a pasta do projeto. O `docker compose` também sobe pelas pastas-pai procurando um
  compose; um projeto que dependia de um compose numa pasta-pai passa a ser "sem Docker" (antes também
  não funcionava direito: os containers não eram reconhecidos como do projeto). `COMPOSE_FILE` definido
  só na variável de ambiente do sistema (fora do `.env`) não é considerado.
- Um compose com outro nome (ex.: `stack.yml`) só é reconhecido via `COMPOSE_FILE` no `.env`.
- Containers antigos parados que sobraram de quando a pasta tinha compose não aparecem mais depois que
  o compose é apagado.
- No celular, "sem serviços" vale tanto para projeto sem compose quanto para compose que o computador
  não conseguiu ler (antes aparecia "Nenhum serviço encontrado" com "Subir", que falharia de qualquer
  jeito). Distinguir os dois exigiria uma coluna nova no Supabase (fora do escopo).
- A troca de aba por estar escondida é só visual: se o usuário estava em "Containers" num projeto com
  Docker, ao abrir um sem Docker vê Git; ao voltar, Containers.
- O visual foi conferido com a API do Tauri simulada, não no app de verdade com projetos reais.
