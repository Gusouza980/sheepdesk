<div align="center">

[English](README.md) · **Português**

<img src="src-tauri/icons/128x128@2x.png" width="112" alt="Logo do SheepDesk">

# SheepDesk

**Todos os seus projetos com Docker, Git, tarefas e agentes de IA em um único app desktop.**

[![Última versão](https://img.shields.io/github/v/release/Gusouza980/sheepdesk?label=vers%C3%A3o&color=22c55e)](https://github.com/Gusouza980/sheepdesk/releases/latest)
![Plataformas](https://img.shields.io/badge/Windows%20%7C%20WSL%20%7C%20Linux-22c55e?label=plataformas)
![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white)

[**Baixar**](https://github.com/Gusouza980/sheepdesk/releases/latest) · [Funcionalidades](#funcionalidades) · [Instalação](#instalação) · [Desenvolvimento](#desenvolvimento)

<img src="docs/screenshots/visao-geral.png" alt="Visão geral do SheepDesk, com projetos, containers, portas e tarefas do dia">

</div>

> Os prints deste README usam dados fictícios.

## O que é

O SheepDesk é um painel local para quem desenvolve em vários projetos, com ou sem Docker Compose. Você aponta para as pastas dos seus projetos e passa a subir o ambiente, ler logs, mexer no banco, fazer commit, revisar PR, cronometrar tarefas e acompanhar o uso das suas IAs sem sair da mesma janela.

Ele roda na sua máquina, usa o Docker e o Git que você já tem e não exige mudar nada nos seus projetos.

## Que dores ele resolve

| O problema | Com o SheepDesk |
|---|---|
| "Em que pasta estava esse projeto e qual era o comando para subir?" | Todos os projetos na barra lateral. Um clique sobe o ambiente, com os terminais e comandos salvos. |
| "A porta 3306 já está em uso." | Ele mostra quem está usando, sugere outra porta ou para o container culpado, sem editar o seu `docker-compose.yml`. |
| "Preciso trocar de cliente e derrubar tudo do outro." | **Perfis de trabalho** derrubam o que não é do perfil e sobem o que é. |
| "O container caiu e o log é um paredão de texto." | Notificação na hora, logs com busca e **Explicar com IA** para analisar o erro. |
| "Dei `git pull` e o projeto quebrou." | Ele percebe lockfiles alterados e migrations novas e sugere o comando que falta. |
| "Tenho medo de restaurar esse dump." | Antes de restaurar, o banco atual é salvo automaticamente. |
| "O que eu fiz ontem mesmo?" | Quadro de tarefas com cronômetro, commits por tarefa e **Daily / Standup com IA**. |
| "Quanto ainda me resta de Claude, Codex e Cursor esta semana?" | A **Central de IAs** mostra os limites das assinaturas e o consumo por projeto e modelo. |
| "Onde estava aquela conversa com a IA sobre esse bug?" | Histórico unificado das sessões de Claude Code, Codex, Cursor e Gemini CLI, com retomada e handoff. |

## Funcionalidades

### 🐳 Projetos e containers

<img src="docs/screenshots/projeto.png" alt="Tela de um projeto com seus containers, portas e uso de CPU e memória">

- Subir, parar, reiniciar e reconstruir o projeto inteiro ou um serviço específico
- CPU e memória por container, alertas de queda, reinício em loop e falta de memória
- Portas clicáveis, com etiquetas, e resolução de conflitos de porta
- Health checks de URLs do projeto
- Navegação pelos arquivos do container, redes, volumes e limpeza de disco do Docker
- Túnel para expor uma porta local
- Funciona com Docker no Linux, no Windows e dentro do WSL
- Suporte a Laravel Sail

### 🧰 O dia a dia do projeto, em abas

- **Logs** ao vivo, com filtro por serviço, busca e erros em destaque
- **Central de erros**: vigia os logs que você escolher (containers, pastas de log e servidores já conectados), junta as repetições, avisa quando surge um erro novo ou um resolvido volta, transforma o erro em tarefa com um clique e leva o erro até o conserto com IA. Nunca abre conexão com servidor sozinha
- **Planejamento com o bc-harness** (Linux): na aba Planejamento do projeto, converse com o Claude Code para sair de uma ideia até um plano dividido em fases, com os documentos ao lado, sem decorar comandos nem abrir o terminal. O app baixa e confere uma versão testada do [bc-harness](https://github.com/beerandcodeteam/beer-and-code-harness), diz o que está pronto, fora do formato ou desatualizado, e guarda a conversa se você cancelar ou fechar o app. Depois, execute as fases com o ralph: a IA implementa, os testes rodam, outra IA confere e cada fase vira um commit numa branch de trabalho, com andamento ao vivo, parar e retomar. Se o plano pede a sua aprovação no meio, o app avisa antes de executar e oferece ir só até ali. O ralph dá à IA acesso total ao computador, então cada execução pede o seu aceite. Uma tarefa ou issue pode virar o plano, e cada branch executada vira um trabalho, com o consumo de cada execução, pronto para revisão e PR
- **Auditoria de segurança com o bc-harness** (Linux, com Docker): na aba Planejamento, a IA mapeia a aplicação, testa uma cópia isolada dela em contêineres sem internet e mostra os problemas por gravidade. Você decide o que corrigir, e o ralph corrige numa branch de trabalho. O Claude pode se recusar a escrever ataques de teste; nesse caso o app para, avisa e marca a parte como não auditada. Use só em projetos seus ou que você tem autorização para testar
- **Rotinas agendadas**: nos dias e horas que você escolher, procure vulnerabilidades nas dependências, junte os erros da semana, resuma a semana, revise o que entrou na branch principal ou responda a um pedido seu. Uma rotina só lê, a IA só é chamada quando há novidade, e um teto diário e o seu orçamento são conferidos antes de cada chamada. Rodam com o app aberto ou na bandeja
- **Banco** (MySQL, MariaDB, PostgreSQL): console, explorador, migrations, backup e restauração
- **Infra**: Redis, caixa de e-mail de desenvolvimento e filas
- **Preparar ambiente**: guarde os passos que levam o projeto do clone até responder (dependências, containers, banco, servidor). O app sugere a receita pelos arquivos da pasta; você confere e aprova os comandos, acompanha cada um e continua de onde parou se algo falhar. Comando que o app reconhece como destrutivo pede confirmação toda vez. Numa organização, quem cuida do projeto publica a receita para a equipe. O app avisa os programas que faltam e, se um passo falhar, prepara o pedido de ajuda à IA para você conferir
- **.env**: cria a partir do `.env.example`, aponta variáveis faltando e guarda presets
- **HTTP**: cliente para testar a API, com requisições salvas por projeto
- **Testes**: detecta e roda a suíte do projeto
- **Terminais** do sistema e de dentro dos containers, com comandos salvos

### 🌿 Git e pull requests

<img src="docs/screenshots/git.png" alt="Aba Git com branches, arquivos alterados, commit e histórico">

- Stage, commit, fetch, pull, push, branches, stashes e worktrees
- **Mensagem de commit gerada por IA**, seguindo Conventional Commits ou a sua própria skill
- Resolução de conflitos na própria interface
- Criação de PR, release e changelog
- **Code review com IA**: achados por urgência, na linha do diff, que podem virar tarefas
- **Resumo do PR com IA**, com guia de testes, para revisar antes de publicar
- Clone de repositórios do **GitHub e do GitLab**, direto para a lista de projetos

### ✅ Tarefas e tempo

<img src="docs/screenshots/tarefas.png" alt="Quadro kanban de tarefas com prioridades, prazos e cronômetro">

- Kanban por projeto e um quadro geral com todos eles
- Cronômetro por tarefa, que continua rodando com o app na bandeja
- Prioridade, prazo e importação de issues
- Iniciar a tarefa já criando a branch, e guardar os commits feitos nela
- **Resumo do dia**: o que precisa de você agora em todos os projetos (revisões, PRs travados, tarefas vencendo, aprovações da IA), o que mudou desde ontem e o que ficou sem commit ou push, com a contagem de erros novos nos logs vigiados e o que as rotinas rodaram desde o último resumo
- **Daily / Standup com IA** a partir do que você trabalhou

### 🤖 Central de IAs

<img src="docs/screenshots/ia-consumo.png" alt="Central de IAs mostrando os limites das assinaturas do Claude Code, Codex e Cursor">

- **Limites das assinaturas** de Claude Code, Codex e Cursor: quanto já usou e quando reinicia
- **Consumo e custos** por projeto, modelo, provedor e origem, com orçamentos
- **Sessões em worktrees**: rode um agente numa branch isolada, veja o diff, rode os testes e então faça o merge ou abra o PR
- **Trabalhar com IA** direto no cartão da tarefa: edite o pedido, escolha entre pasta separada, branch nova ou a branch atual, e veja o que vai acontecer antes de começar. Com o Claude, a conversa é no próprio app: ele avisa quando a IA termina ou precisa de você, roda os testes, prepara o commit e move o cartão. No fim, abra o PR dali mesmo e guarde na tarefa, se quiser, o link do PR e o resumo do que foi feito
- **Preparar tarefas:** a IA lê o projeto, sem alterar nada, e diz de cada tarefa se está pronta para começar, se falta decidir algo, se já parece feita, se é grande demais ou se repete outra. Você edita e aceita cada sugestão, e as prontas podem ir direto para a fila. Só com o Claude, no Linux.
- **Anotar de qualquer lugar:** um atalho do teclado (Ctrl+Alt+N; dá para trocar ou desligar em Configurações) abre uma janelinha para escrever uma tarefa e colar uma captura de tela, mesmo com o app minimizado. **Ctrl+Alt+P** abre a mesma janelinha já com um print do monitor onde está o mouse (no Linux com X11 e no Windows). A IA vê as imagens quando trabalha na tarefa.
- **Comandos de voz (Linux):** segure **Ctrl+Alt+V**, diga "suba os containers do datacenter", "troque o portal para a branch main", "crie uma tarefa no portal com o título..." ou "comece o cronômetro" e solte. O áudio é entendido no seu computador, sem ser gravado nem enviado. Na dúvida, o app pergunta; derrubar containers e trocar de branch sempre pedem confirmação, e uma tarefa ditada abre para você conferir. Dá para ensinar apelidos de projetos e, se quiser, pedir ajuda à IA quando nada for entendido (só o texto e os nomes são enviados, ao clicar). A fala pode ser em português ou, em teste, em inglês. Vem desligado: em Configurações, um botão baixa os modelos (615 MB). No Wayland, comece pelo botão do app.
- **Fila da IA:** marque até 10 tarefas, confira o pedido de cada uma e a IA faz uma depois da outra, cada uma na sua pasta separada e com proteção. Uma pergunta ou falha não segura as outras, há limite de gasto e de tempo por tarefa, a fila pausa perto do fim da cota do Claude e pode continuar sozinha quando ela renovar, o resumo do fim avisa quando duas tarefas mexeram nos mesmos arquivos, e nada é enviado sem o seu clique (com o Claude, no Linux)
- **Da tarefa ao PR**: comece por uma tarefa ou issue e acompanhe cada trabalho pelas verificações, a sua revisão, o PR e o merge. Você confirma o que é enviado, e limpar nunca joga fora trabalho não enviado sem perguntar
- **Testar na prática**: abra o projeto na branch do trabalho, use no navegador e aprove, ou peça as mudanças à IA com as suas palavras
- **Instruções e MCP** dos seus agentes em um lugar
- **Skills** do Claude Code, Codex e Cursor: veja quais cada IA enxerga, quanto ocupam e quais estão repetidas; ligue, desligue, crie, edite, copie de uma IA para outra e desfaça uma remoção
- **Prompts do app**: as instruções que o próprio SheepDesk usa em review, resumo de PR e commit
- **Saúde e perfis**: o que está instalado e conectado, e perfis de custo e qualidade

<img src="docs/screenshots/ia-historico.png" alt="Histórico de sessões de Claude Code e Codex com opções de retomar e fazer handoff">

- **Histórico unificado** de Claude Code, Codex, Cursor e Gemini CLI
- **Retomar** uma conversa de onde parou ou fazer **handoff** dela para outra IA

### ✨ A IA certa para cada ação

<img src="docs/screenshots/ia-configuracao.png" alt="Configuração de provedor, modelo e effort para cada ação de IA">

Para code review, resumo de PR, explicação de erros e mensagem de commit você escolhe, separadamente, o provedor, a versão do modelo e o effort. As instruções de cada ação são editáveis em **Prompts do app**.

| Como conectar | Provedores |
|---|---|
| Com a sua assinatura, pelo login da ferramenta oficial | Claude Code, OpenAI Codex, Cursor (experimental) |
| Com chave de API | Claude, OpenAI, Google Gemini |
| Com o seu servidor | Qualquer API compatível com OpenAI, como o Ollama |

### ⚡ E mais

- Paleta de comandos com `Ctrl+K`
- Chat com IA no contexto do projeto
- Auditoria de dependências
- Diagnóstico do ambiente: mostra o que falta em Git, Docker, contas e IAs, e como resolver
- Exportar e importar as suas configurações
- Ícone na bandeja e atualização automática do app

### 🛰️ Servidores online e celular

- **Servidores por SSH, somente leitura**: logs (inclusive pastas de log diários), status, arquivos, banco e investigação por IA
- **Pelo celular**: serviços, Git, pedidos à IA, PRs e code review, execuções das fases e trabalhos da IA, resposta às perguntas dela, tarefas, resumo do dia e avisos, com verificação em duas etapas opcional

## É para você?

**Provavelmente sim**, se você mantém mais de um projeto, alterna entre clientes ou produtos, usa Windows com WSL ou Linux, ou trabalha com Claude Code, Codex ou Cursor e quer enxergar tudo isso junto.

**Provavelmente não**, se você procura administrar servidores (o acesso a eles é só de leitura) ou Kubernetes, ou se usa macOS (ainda não há build).

## Instalação

Baixe na [página de releases](https://github.com/Gusouza980/sheepdesk/releases/latest):

| Sistema | Arquivo |
|---|---|
| Windows 10/11 | `.exe` |
| Ubuntu / Debian | `.deb` |
| Fedora | `.rpm` |
| Outras distros | `.AppImage` |

No Ubuntu/Debian, depois de baixar:

```bash
sudo apt install ./SheepDesk_*_amd64.deb
```

**Você vai precisar de:**

- Opcional, para projetos com containers: Docker com `docker compose` (no Linux, funcionando sem `sudo`; no Windows, nativo ou dentro do WSL)
- Git
- Opcional, para os recursos de IA: Claude Code, Codex ou Cursor instalados e logados, ou uma chave de API

As próximas versões o próprio app oferece para instalar.

## Primeiros passos

1. Abra o SheepDesk. As boas-vindas ajudam a adicionar um projeto, de uma pasta ou clonando, e a conectar as suas contas. Dá para pular qualquer passo.
2. Se o projeto tiver um arquivo compose, clique em **Iniciar ambiente**. O Docker é opcional.
3. Se for usar IA, abra **Configurações** e conecte o provedor que você já usa.

Algo não funciona? Abra **Configurações > Diagnóstico do ambiente**. **Copiar diagnóstico** gera um texto para colar em uma issue, sem tokens, e-mails nem nomes de projetos.

## Acesso remoto pelo celular (opcional)

Veja e controle os seus projetos pelo celular usando **o seu próprio** projeto Supabase e uma página que **você** publica. Não há servidor compartilhado: sem configurar, fica desligado e nada é enviado. A página do celular funciona em português e inglês. O passo a passo está em [docs/acesso-remoto.md](docs/acesso-remoto.md).

## Organização (opcional)

Reúna a sua equipe: membros, papéis, times e projetos compartilhados, em um projeto Supabase da **própria organização**. Um passo a passo confere cada item da montagem, e só entra quem tem convite. O time ganha uma fila única de revisão, comentários na linha enviados como reviews comuns do GitHub ou GitLab, a lista do que foi pedido e regras que a IA de todos segue. Skills podem ser publicadas em uma biblioteca da equipe, com versões e aprovação, e cada projeto pode pedir o seu conjunto; você vê todos os arquivos antes de instalar. Quem chega tem um roteiro por projeto, do clone aos primeiros passos; um trabalho pode passar para um colega com o contexto junto; e cada time pode ter um daily, que cada pessoa escreve com as próprias palavras. A caixa "Para você" junta as revisões, passagens e novidades que esperam por você, e o computador avisa do que é novo, com horário de silêncio e liga/desliga por tipo. As issues de todos os projetos ficam em uma lista só; o app avisa quando dois trabalhos mexem nos mesmos arquivos, mostra o que foi mesclado e ainda não está no ar, guarda os endereços dos servidores (cada um entra com a própria chave) e transforma incidentes encerrados em soluções pesquisáveis. As métricas são só do time, nunca por pessoa. Cada pessoa vê exatamente o que a equipe vê sobre ela. O guia está em [docs/organizacao.md](docs/organizacao.md).

## Privacidade e segurança

- O SheepDesk roda localmente. Projetos, tarefas e configurações ficam na sua máquina. Com o acesso remoto ligado, o que o celular usa passa pelo seu projeto Supabase.
- Chaves e tokens ficam no Gerenciador de Credenciais do Windows ou no chaveiro do Linux (sem chaveiro, num arquivo que só o seu usuário lê).
- Ao usar uma ação de IA, o conteúdo dela (diff, log, etc.) é enviado ao provedor que você escolheu. Em **Explicar com IA**, o texto é mostrado para revisão antes; senhas e chaves reconhecidas são ocultadas, mas o reconhecimento não é completo.
- Codex (sandbox só de leitura) e Cursor (modo `ask`) conseguem ler arquivos da máquina: um PR mal-intencionado pode tentar fazer a resposta incluir esses dados. Leia o texto antes de publicar.
- Nos modelos da API do Claude que permitem, o app liga o `fallbacks` do servidor: se um filtro recusar o pedido, outro modelo responde.

## Detalhes de funcionamento

<details>
<summary><b>Onde o Docker e o Git rodam no Windows</b></summary>

| Caminho do projeto | Execução |
|---|---|
| `C:\...` | Docker do Windows, se existir; senão o da distro padrão do WSL (`/mnt/c/...`) |
| `/home/...` ou `~/...` | distro padrão do WSL |
| `\\wsl.localhost\Distro\...` | a distro indicada |

Pastas do Windows usam o Git do Windows, se houver; senão o do WSL. As credenciais (SSH ou credential helper) são as do Git em uso, e o app não pergunta senha: se falhar, use o terminal. No WSL, configure uma vez o autor dos commits:

```powershell
wsl git config --global user.name "Seu Nome"
```

```powershell
wsl git config --global user.email "voce@exemplo.com"
```

</details>

<details>
<summary><b>Portas e arquivos do projeto</b></summary>

A troca de porta é salva no app e enviada ao `docker compose` pela entrada padrão (`-f -`); os arquivos do seu projeto não são modificados.

</details>

<details>
<summary><b>Arquivos <code>.env</code></b></summary>

Se o projeto só tem o exemplo (`.env.example`, `.sample`, `.dist` ou `.template`), o SheepDesk avisa e cria o `.env` com um clique, sem nunca substituir um que já existe. A aba **.env** edita os arquivos da raiz e das subpastas imediatas e, com o projeto no ar, recria os containers para aplicar os novos valores.

</details>

<details>
<summary><b>Banco de dados</b></summary>

Restaurar **apaga e recria o banco**; antes disso o estado atual é salvo sozinho e, se o arquivo falhar, ele volta. Um arquivo `.sql` que mexa em outro banco é recusado. Tudo roda dentro do container, com as credenciais que ele já tem. Os backups ficam na pasta de dados do SheepDesk, sem criptografia.

</details>

<details>
<summary><b>Janela, bandeja e cronômetro</b></summary>

Enquanto há containers rodando no WSL, o app mantém a distro ativa (senão o WSL a desliga por ociosidade e o Docker para). Com containers ou terminais ativos, fechar a janela só a esconde; use **Sair** no ícone da bandeja para encerrar.

Só um cronômetro roda por vez. Ele continua com a janela escondida e é parado ao sair do app. Se o app for encerrado à força, o tempo segue contando; corrija abrindo a tarefa. Remover um projeto apaga as tarefas e o tempo dele.

No GNOME, o ícone da bandeja exige a extensão AppIndicator; sem ela, abra o app de novo pelo menu para mostrar a janela escondida.

</details>

<details>
<summary><b>Token do GitHub</b></summary>

O app usa, nesta ordem, o token guardado, o login do `gh` e, se você ligar a opção, a credencial do Git; sem nenhum, só repositórios públicos. No clone, o token é entregue ao git só durante a operação e não fica gravado no repositório; para `pull` e `push` depois, vale o login que o seu Git já tem.

</details>

<details>
<summary><b>Skills das IAs</b></summary>

| IA | Onde ela procura | Ligar e desligar |
|---|---|---|
| Claude Code | `.claude/skills` | `skillOverrides`, no `settings.json` do usuário ou no `.claude/settings.local.json` do projeto |
| Codex | `.agents/skills` e `.codex/skills` | `[[skills.config]]`, sempre no `~/.codex/config.toml` |
| Cursor | `.cursor/skills`, `.agents/skills`, `.claude/skills` e `.codex/skills` | não existe para uma skill só |

As pastas valem tanto no seu usuário quanto em cada projeto cadastrado. A mudança vale para as próximas sessões; reinicie o Codex.

O app muda só a entrada da skill e mantém o resto do arquivo, inclusive comentários. Antes de gravar, guarda uma cópia; se o arquivo for inválido ou tiver mudado desde a leitura, recusa. Skills removidas ou substituídas vão para uma lixeira do SheepDesk. Skills de plugin, sincronizadas e embutidas são só leitura. Nada que vem de uma skill é executado pelo app, e arquivos que parecem guardar senha ou chave não aparecem nem são copiados.

O peso é uma estimativa. O último uso só aparece quando a IA registra: o Codex anota apenas as skills chamadas pelo nome, e o Cursor não tem registro que o app saiba ler.

</details>

<details>
<summary><b>Laravel Sail</b></summary>

O script `sail` define `WWWUSER` e `WWWGROUP`. O SheepDesk chama o `docker compose` direto, então preenche as duas com o seu usuário quando o compose é do Sail e o `.env` não as define. No terminal do container você entra como `root`: use `gosu sail ...` para comandos que criam arquivos.

</details>

## Desenvolvimento

Feito com **Tauri 2** (Rust), **React 19** e **TypeScript**.

### Linux (Ubuntu/Debian)

Instale as bibliotecas, o Node.js LTS e o Rust:

```bash
sudo sh scripts/linux-deps.sh
```

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Para gerar os pacotes:

```bash
sh scripts/linux-build.sh
```

Se a pasta `.cargo` do Windows veio junto, use `CARGO_TARGET_DIR=src-tauri/target npm run tauri dev`. Prefira o `.deb`/`.rpm` ao AppImage, cujo ambiente pode afetar comandos nos terminais.

### Windows

Requer WebView2, Node.js LTS, Rust (rustup) e Visual Studio Build Tools com "Desenvolvimento para desktop com C++".

### Comandos

```bash
npm install
```

```bash
npm run tauri dev
```

```bash
npm run tauri build
```

```bash
cargo test --manifest-path src-tauri/Cargo.toml
```

```bash
node --test web/i18n.test.mjs
```

### Publicar uma versão

O GitHub Actions gera os instaladores de Windows e Linux quando uma tag `v*` chega, publica a release quando os dois builds terminam, e os apps instalados passam a oferecer a atualização. No Linux, atualizar um `.deb` ou `.rpm` pede a senha de administrador.

<details>
<summary>Passo a passo</summary>

Uma vez só, crie a chave que assina as atualizações (ela pede uma senha):

```powershell
npx.cmd tauri signer generate -w "$env:USERPROFILE\.tauri\sheepdesk.key"
```

- A chave pública (`sheepdesk.key.pub`) vai em `plugins.updater.pubkey` no `tauri.conf.json`.
- No GitHub, em Settings → Secrets and variables → Actions, crie `TAURI_SIGNING_PRIVATE_KEY` (conteúdo de `sheepdesk.key`) e `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (a senha).
- Nunca coloque a chave privada no repositório. Guarde uma cópia: sem ela, os apps já instalados não aceitam novas versões.

A cada versão:

```bash
npm version X.Y.Z --no-git-tag-version
# atualize também a versão em src-tauri/Cargo.toml
git commit -am "chore(release): vX.Y.Z"
git tag vX.Y.Z
git push origin main vX.Y.Z
```

</details>
