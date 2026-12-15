# SheepDesk

Painel local para gerenciar projetos dockerizados, para Windows (com ou sem WSL) e Linux.
Tauri 2 + React + TypeScript.

## Linux

Compilado e testado no Ubuntu 24.04 (WSL). Para compilar no Ubuntu/Debian, instale as bibliotecas, o Node.js LTS e o Rust:

```bash
sudo sh scripts/linux-deps.sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Depois gere os pacotes e instale o .deb:

```bash
sh scripts/linux-build.sh
sudo apt install ./src-tauri/target/release/bundle/deb/*.deb
```

Para desenvolver, use `CARGO_TARGET_DIR=src-tauri/target npm run tauri dev` se a pasta
`.cargo` do Windows veio junto. No Linux:

- o Docker precisa funcionar sem `sudo` (usuário no grupo `docker`);
- o Git é o do sistema, com seu ssh-agent e credential helper;
- o ícone da bandeja no GNOME exige a extensão AppIndicator; sem ela, abra o app de
  novo pelo menu para mostrar a janela escondida;
- prefira o `.deb`/`.rpm` ao AppImage, cujo ambiente pode afetar comandos nos terminais.

## Requisitos no Windows

- Windows 10/11 com WebView2
- Node.js LTS, Rust (rustup) e Visual Studio Build Tools com "Desenvolvimento para desktop com C++"
- Docker com `docker compose`, no Windows ou dentro do WSL

## Comandos

```powershell
npm install
```

```powershell
npm run tauri dev
```

```powershell
npm run tauri build
```

Testes do backend:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
```

## Onde o Docker roda (Windows)

| Caminho do projeto | Execução |
|---|---|
| `C:\...` | Docker do Windows, se existir; senão o da distro padrão do WSL (`/mnt/c/...`) |
| `/home/...` ou `~/...` | distro padrão do WSL |
| `\\wsl.localhost\Distro\...` | a distro indicada |

A troca de porta é salva no app e enviada ao `docker compose` pela entrada padrão
(`-f -`); os arquivos do seu projeto não são modificados.

## Arquivos `.env`

Se o projeto só tem o exemplo (`.env.example`, `.sample`, `.dist` ou `.template`), o SheepDesk
avisa e cria o `.env` com um clique, sem nunca substituir um que já existe. A aba **.env**
edita os arquivos da raiz e das subpastas imediatas, aponta variáveis do exemplo que faltam
e, com o projeto no ar, recria os containers para aplicar os novos valores.

## Repositórios do GitHub

Com o GitHub conectado em **IA e integrações**, a tela **Repositórios do GitHub** lista os seus
repositórios e os das organizações, com busca. **Clonar** cria a pasta onde você escolher (um
caminho como `~/projetos` clona dentro do WSL), já adiciona o projeto ao SheepDesk e, se quiser,
a um perfil de trabalho. O token é entregue ao git só durante o clone e não fica gravado no
repositório; para `pull` e `push` depois, vale o login que o seu Git já tem.

## Logs

A aba **Logs** acompanha os containers ao vivo, com filtro por serviço, busca, erros em destaque
e pausa.

## Banco de dados

Projetos com MySQL, MariaDB ou PostgreSQL ganham a aba **Banco**: console, backup com um clique e
restauração. Restaurar **apaga e recria o banco**; antes disso o estado atual é salvo sozinho e,
se o arquivo falhar, ele volta. Um arquivo .sql que mexa em outro banco é recusado. Tudo roda dentro do container, com as credenciais que ele já tem.
Os backups ficam na pasta de dados do SheepDesk, sem criptografia.

## Explicar erros com IA

Quando um container cai ou uma ação falha, **Explicar com IA** junta o erro e o fim do log. Senhas
e chaves reconhecidas são ocultadas, mas o reconhecimento não é completo: o texto é mostrado para
você revisar e só sai quando você clica em **Enviar**. A IA usada é escolhida em **IA e integrações**.
## Janela e bandeja

Enquanto há containers rodando no WSL, o app mantém a distro ativa (senão o WSL a
desliga por ociosidade e o Docker para). Com containers ou terminais ativos, fechar
a janela só a esconde; use **Sair** no ícone da bandeja para encerrar.

## Git

Pastas do Windows usam o Git do Windows, se houver; senão o do WSL. As credenciais
(SSH ou credential helper) são as do Git em uso, e o app não pergunta senha: se
falhar, use o terminal. No WSL, configure uma vez o autor dos commits:

```powershell
wsl git config --global user.name "Seu Nome"
```

```powershell
wsl git config --global user.email "voce@exemplo.com"
```

## Tarefas

Só um cronômetro roda por vez. Ele continua com a janela escondida na bandeja e é
parado ao sair do app. Se o app for encerrado à força, o tempo segue contando; corrija
abrindo a tarefa. Remover um projeto apaga as tarefas e o tempo dele.

## Fluxo de trabalho

- **Perfis** (visão geral): ativar um perfil derruba os outros projetos que estiverem no ar,
  fecha os terminais deles e sobe o ambiente dos escolhidos.
- **Atualizações**: se o commit muda (pull ou troca de branch) e há mudança nos locks ou
  migrations novas, o app sugere o comando. Ele nunca roda sozinho.
- **Tarefa com branch**: cria a branch, liga o cronômetro e, ao concluir, guarda os commits
  feitos nela.

## IA e pull requests

A aba **Pull Requests** de cada projeto lista os PRs abertos do repositório `origin` (só
GitHub), mostra os diffs e roda duas ações:

- **Code review**: os achados vêm como Urgente, Alto, Médio ou Baixo, aparecem na linha do
  diff e podem virar tarefas do projeto.
- **Resumo do PR**: descrição do que foi feito e guia de testes. Dá para editar, copiar,
  comentar no PR ou colocar na descrição (o texto do autor é mantido). Nada é publicado sem
  confirmação.

Em **IA e integrações** você escolhe a IA e o modelo de cada ação e edita as skills:

| Forma | Provedores |
|---|---|
| Login, pela ferramenta oficial instalada no Windows ou no WSL | Claude Code, OpenAI Codex, Cursor (experimental) |
| Chave de API | Claude, OpenAI, Google Gemini, qualquer servidor compatível com OpenAI (ex.: Ollama) |

Chaves e tokens ficam no Gerenciador de Credenciais do Windows ou no chaveiro do Linux (sem
chaveiro, num arquivo que só o seu usuário lê). No GitHub o app usa, nesta ordem, o token
guardado, o login do `gh` e, se você ligar a opção, a credencial do Git; sem nenhum, só
repositórios públicos.

**Privacidade e segurança.** O diff do PR é enviado à IA escolhida. Os modelos não recebem
ferramentas, mas o Codex (sandbox só de leitura) e o Cursor (modo `ask`) ainda conseguem ler
arquivos da máquina: um PR mal-intencionado pode tentar fazer a resposta incluir esses dados.
Leia o texto antes de publicar. Nos modelos da API do Claude que permitem, o app liga o
`fallbacks` do servidor: se um filtro recusar o pedido, outro modelo responde.

## Laravel Sail

O script `sail` define `WWWUSER` e `WWWGROUP`. O SheepDesk chama o `docker compose`
direto, então preenche as duas com o seu usuário quando o compose é do Sail e o
`.env` não as define. No terminal do container você entra como `root`: use
`gosu sail ...` para comandos que criam arquivos.

## Publicar uma versão

O GitHub Actions gera os instaladores de Windows e Linux quando uma tag `v*` chega, e o app
instalado passa a oferecer a atualização.

Uma vez só, crie a chave que assina as atualizações (ela pede uma senha):

```powershell
npx.cmd tauri signer generate -w "$env:USERPROFILE\.tauri\sheepdesk.key"
```

- A chave pública (`sheepdesk.key.pub`) vai em `plugins.updater.pubkey` no `tauri.conf.json`.
- No GitHub, em Settings → Secrets and variables → Actions, crie
  `TAURI_SIGNING_PRIVATE_KEY` (conteúdo de `sheepdesk.key`) e
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (a senha).
- Nunca coloque a chave privada no repositório. Guarde uma cópia: sem ela, os apps já
  instalados não aceitam novas versões.

A cada versão:

```powershell
npm version 0.6.0 --no-git-tag-version
git commit -am "Versão 0.6.0"
git tag v0.6.0
git push origin main v0.6.0
```

A release é publicada automaticamente quando os builds terminam; os apps já instalados passam
a enxergar a versão nova em seguida. No Linux, atualizar um `.deb` ou `.rpm` pede a senha de administrador.

## Etapas

1. Projetos e Docker
2. Terminais
3. Git
4. Tarefas
5. IA: code review e resumo de pull requests
