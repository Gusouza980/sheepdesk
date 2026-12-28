# Plano: configurações da equipe

Quem já trabalha no projeto prepara os arquivos de configuração e os publica encriptados no banco da organização. Quem chega
clona, recebe a liberação de uma pessoa e puxa os arquivos para a própria máquina, prontos para usar.

Estado: as três etapas estão implementadas. As etapas 1 e 2 saíram na versão 1.2.0, marcadas como experimentais. Ainda falta a revisão da
criptografia por outra pessoa.

## Decisões

1. **A liberação é manual.** Depois que o dev entra, alguém autorizado libera o computador dele. Uma vez por computador e projeto.
2. **Vale para qualquer arquivo de configuração dentro da pasta do projeto,** não só o `.env`: `config/local.php`,
   `appsettings.Development.json`, `docker-compose.override.yml`, `.npmrc`, um certificado de teste.
3. **O banco nunca recebe a chave que abre o conteúdo.** Encriptar e desencriptar acontece só no app.
4. **O nome dos arquivos também vai encriptado.** O banco vê tamanho, data, quem publicou e quem foi liberado.
5. **Nada é gravado sem prévia e clique,** e nada recebido é executado pelo app.
6. **É opcional por projeto.** Sem publicação, Entrar no time funciona como hoje.
7. **Só para desenvolvimento.** A tela avisa para não publicar credencial de produção. O app não tem como garantir isso.

## O que já existe

| Peça | Onde | O que falta |
|---|---|---|
| Roteiro de quem chega | `org/onboard.rs`, `OrgJoin.tsx` | O passo **Configurações** |
| Completar o `.env` sem trocar valores, com prévia | `org/envmodel.rs` | Receber os valores da equipe |
| Leitura e gravação que recusam links simbólicos | `envfile.rs` | Só aceita nomes de `.env` |
| Caminho seguro em Linux e Windows, e o que pode executar | `agent_skills/pack.rs` | `safe_path` recusa arquivos de segredo, que aqui são o objetivo. Precisa de uma variante |
| P-256, AES-GCM, HKDF e SHA-256 | dependências do app, em uso no `webpush.rs` | Formato próprio, com AES-256 |
| Chave privada só no cofre do sistema | `set_vault` em `secrets.rs` | Nada |
| Quem edita e quem vê o projeto | `can_edit_project` e `require_project` no banco | Permissão para publicar dada a um dev |
| Reconhecer a pasta pelo repositório | `org/links.rs` | Avisar que há configurações |

## O fluxo

### Quem prepara
1. No kit do projeto, abre **Configurações da equipe** e escolhe arquivos da própria pasta. O app sugere os ignorados pelo Git com cara
   de configuração, mas nenhum vem marcado.
2. Para cada valor, diz se é **da equipe** ou **pessoal**. O pessoal não é enviado: só o nome e onde consegui-lo.
   - Em `.env`, a escolha é por variável.
   - Nos outros arquivos de texto, a pessoa troca o trecho por um marcador, `{{sheepdesk:NOME}}`. Quem recebe preenche.
   - Arquivo binário vai inteiro ou não vai.
3. Revê exatamente o que sai e publica. Cada publicação é uma versão nova e completa.

Publicam: administradores, tech leads, quem lidera o time do projeto e **devs autorizados por um deles naquele projeto**.

### Quem chega
1. Clona ou liga a pasta. Se o projeto tem configurações, aparece o passo **Configurações**, antes de `.env` e Containers. Um projeto
   adicionado fora de Entrar no time também é reconhecido, pelo endereço do repositório, e gera um item em **Para você**.
2. Clica em **Pedir liberação**. A tela mostra o código do computador dele.
3. Quem pode publicar e já tem acesso ao conteúdo recebe o pedido em **Para você**, compara o código com a pessoa por outro canal
   (chamada, mensagem) e libera.
4. O dev abre a prévia, preenche os valores pessoais, escolhe os arquivos e grava.

A espera não trava o resto: ele pode preencher o `.env` à mão, como hoje.

### Quando sai uma versão nova
Quem já foi liberado vê **Há configurações novas**, com a diferença para o que tem na máquina. Nada é atualizado sozinho.

A base da comparação é a versão que ele gravou por último, se ainda está entre as 5 guardadas. Com ela, o app distingue o que só a equipe
mudou, que já vem marcado, do que o dev alterou, que fica. Arquivo que pode executar código nunca vem marcado. Abrir a versão antiga
confere as mesmas assinaturas, mas não conta como a última vista.

## Quais arquivos

| Situação | O que acontece |
|---|---|
| Fora da pasta do projeto, por link simbólico, ou dentro de `.git` | Recusado |
| Arquivo que o Git já acompanha | Recusado: ele vem no clone, e gravar por cima sujaria o repositório |
| Chave SSH pessoal e login de Git (`id_*`, `.git-credentials`, `.netrc`) | Recusado: cada pessoa usa o seu |
| Arquivo que o Git não ignora | Aviso ao publicar. Ao gravar, o app oferece incluí-lo em `.git/info/exclude`, que vale só naquela máquina |
| Pode executar código | Permitido, desmarcado na prévia, com o motivo e o conteúdo à vista |
| Binário | Permitido, com nome, tamanho e SHA-256. Não há o que mostrar |

"Pode executar" aqui é mais amplo que o `runs_code` das skills, que trata YAML e JSON como documentos. Entram também arquivos do Compose,
`.vscode/tasks.json`, `.npmrc`, `.envrc` e variáveis como `NODE_OPTIONS`, `LD_PRELOAD` e `COMPOSE_FILE`. A lista é uma pista, não uma
garantia, e a tela diz isso.

Limites: 50 arquivos, 1 MB cada, 4 MB por versão. O app confere tudo de novo ao receber, porque o banco não consegue ler o que guarda.

## Como grava
- **`.env`:** completa o que falta. Valor existente fica, e a prévia mostra onde ele difere do da equipe. Trocar é uma escolha por variável.
- **Outro arquivo que não existe:** cria, com as pastas que faltarem.
- **Outro arquivo que já existe:** mostra a diferença e pede **manter o meu** ou **usar o da equipe**. O padrão é manter. Ao trocar, a
  versão anterior fica guardada no computador e pode ser desfeita.
- Marcador pessoal sem valor impede gravar aquele arquivo, não os outros. No `.env`, se o marcador é o valor inteiro, a variável fica
  vazia: é como um `.env` diz "falta preencher", e quem ainda não tem um token não perde o resto do arquivo.
- O valor pessoal que já está em um arquivo daqui é reconhecido pelo texto em volta do marcador, e não é pedido de novo.
- A gravação é presa à prévia, como no `.env`: se o arquivo mudou, o app pede para ver de novo.
- Se um arquivo falhar, a tela diz quais foram gravados e quais não.

## Segurança

**Chaves.** Cada computador gera dois pares P-256: um para receber e outro para assinar. As privadas ficam só no cofre do sistema. Sem
cofre, o recurso não funciona naquele computador, porque o arquivo de reserva do Linux não é encriptado.

**Conteúdo.** Cada versão tem uma chave nova, aleatória. Ela encripta os arquivos e a lista deles com AES-256-GCM, com organização, projeto e
versão como dados autenticados. Uma cópia dessa chave vai para cada computador liberado, encriptada por ECDH e HKDF.

**Assinatura.** Publicações e liberações são assinadas pelo computador de quem as fez. Sem isso, quem controla o banco poderia criar uma
chave própria e entregar arquivos falsos a todos. O app só aceita:
- uma liberação assinada por um computador que ele já confirmou. Se for outro, mostra o código e pede para confirmar;
- uma versão com a assinatura de quem publicou intacta.

A liberação assina também o hash do conteúdo, e só libera quem abriu. Por isso basta confirmar quem liberou, mesmo que outra pessoa tenha
publicado: ela pode até já ter saído da equipe. Liberar alguém não faz dessa pessoa uma confirmada.

**Código do computador.** São 20 letras e números (`X8WS-VXNS-7YQB-N0DY-Q5XJ`), tirados da organização, da pessoa e das duas chaves públicas. Na liberação os dois lados comparam:
quem libera confere o do dev, e o dev confere o de quem liberou. Pular a comparação é confiar em quem controla o banco.

**O que isso não protege:**
- quem foi liberado pode copiar o conteúdo para onde quiser;
- um computador invadido, ou um programa com o mesmo usuário, lê os arquivos já gravados;
- quem controla o banco pode apagar, esconder ou voltar a uma versão antiga. O app avisa se a versão recuou em relação à última que viu.

### Quando alguém sai
O acesso às liberações acaba junto com o acesso ao projeto, e a próxima versão não é encriptada para essa pessoa. O que ela já baixou continua
com ela. Por isso o app mostra a quem publica **o que precisa ser trocado**: os valores da equipe nas versões que ela podia abrir. Trocar é
feito no serviço de cada um, e o app não faz isso sozinho.

- As liberações somem com a pessoa, então o banco guarda à parte quem pôde abrir cada versão. Revogar não apaga esse registro.
- A comparação é feita no computador de quem publica, com as versões que ele abre, e mostra só nomes. Versão que ele não abre deixa os valores
  em dúvida, nunca como resolvidos.
- **Marcar como resolvido** vale para todos que publicam, até a versão que a pessoa conhecia.

### Quando a chave se perde
Computador novo ou formatado pede liberação de novo. Se ninguém mais consegue abrir, o conteúdo não tem recuperação: alguém publica outra
versão a partir da própria pasta. A tela recomenda ter pelo menos duas pessoas liberadas que possam publicar.

## Banco (versões 6 e 7)

| Tabela | Guarda |
|---|---|
| `org_devices` | pessoa, nome do computador, chaves públicas, data |
| `org_config_publishers` | devs autorizados a publicar, por projeto |
| `org_config_versions` | projeto, número, tamanho, hash, assinatura e chaves públicas de quem publicou |
| `org_config_contents` | conteúdo encriptado, à parte para só os liberados lerem |
| `org_config_requests` | pedido de liberação por computador e projeto |
| `org_config_grants` | versão, computador, chave encriptada, assinatura e chaves públicas de quem liberou |
| `org_config_readers` (7) | quem pôde abrir cada versão, com o nome da época |
| `org_config_settled` (7) | até qual versão os valores conhecidos por quem saiu já foram trocados |

- Tudo com RLS. Conteúdo e liberação só para quem vê o projeto, conferido a cada leitura. Cada pessoa lê as liberações dos
  próprios computadores. Quem publica lê todas as do projeto, porque precisa conferi-las para a próxima versão; elas não abrem nada para ele.
- Escrita só por funções, como no resto. Publicar exige partir da última versão, para duas pessoas não se sobreporem.
- Fica o conteúdo das 5 últimas versões. A linha das antigas continua, para o número nunca se repetir. Dá para excluir de vez, para o caso de algo publicado por engano.
- A atividade registra publicação, pedido, liberação e revogação, sem nome de arquivo.
- Apps antigos continuam funcionando e não veem o passo novo.

## Textos e princípios que mudam
Hoje o app promete que valores do `.env` nunca saem do computador. Com o recurso, a frase passa a ser: não saem, **a menos que você os publique
nas Configurações da equipe, encriptados**. Muda em:
- `aboutNeverList` em `i18n/messages/org.tsx`; `stepEnvText`, `fillText` e `aboutJoin` em `i18n/messages/work.tsx`, conferindo o contexto de cada um;
- `docs/organizacao.md` e `docs/organization.md`;
- o princípio 4 do [plano da organização](plano-organizacao.md), "Credenciais não se compartilham": continua valendo para as pessoais.

## Etapas

1. **Base segura.** Formato encriptado, chaves por computador, assinaturas, tabelas e permissões. Sem tela. Pronta quando os testes
   mostrarem que conteúdo alterado, chave trocada, liberação forjada e pessoa de fora são recusados.
2. **Publicar, liberar e puxar.** O fluxo inteiro com `.env` e outros arquivos, prévia, desfazer e o passo em Entrar no time. Sai com os textos
   novos. Pronta quando uma segunda conta, em outra máquina, sair do clone ao projeto rodando.
3. **Manter.** Avisos em **Para você**, versões novas com diferença, devs autorizados a publicar e o que trocar quando alguém sai.

A parte de criptografia da etapa 1 deve ser revisada por alguém que não a escreveu antes de a etapa 2 ser distribuída.

### Onde está cada parte
- `org/config_seal.rs`: chaves, encriptação, liberação, assinaturas e o que este computador confirmou.
- `org/config_files.rs`: o que pode entrar no pacote, os marcadores pessoais e o aviso do que pode executar.
- `org/config_disk.rs`: ler da pasta de quem publica, comparar, gravar e desfazer na de quem recebe.
- `org/configs.rs`: os comandos, que juntam o banco com as três partes acima.
- `ConfigPublish.tsx`, `TeamConfigs.tsx` (no kit) e `ConfigPull.tsx` (em Entrar no time).
- `supabase-org/migrations/20270103000000_configs.sql` e `20270110000000_config_left.sql`: as tabelas e as permissões.
- `org/inbox.rs` e `org/alerts.rs`: o que vai para **Para você**. O pedido de liberação entra na leitura de 5 em 5 minutos.

## Fica para depois
- Atualização automática e liberação automática.
- Conjuntos diferentes por perfil (backend, frontend) ou por ambiente.
- Buscar valores em 1Password, Vault e parecidos.
- Arquivos fora da pasta do projeto.
