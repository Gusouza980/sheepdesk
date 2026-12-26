# Acesso remoto: use o seu próprio projeto Supabase

[English](remote-access.md) · **Português**

O acesso remoto deixa o celular ver e controlar os projetos do seu computador. Ele tem três partes, e todas são suas:

- **O SheepDesk no computador**, que executa os pedidos.
- **Um projeto Supabase**, que guarda a fila de pedidos e o seu login.
- **Uma página (PWA)**, que você publica e abre no celular.

Não há servidor nem projeto padrão. Sem esta configuração, o acesso remoto fica desligado e nada é enviado.

**Já usava o acesso remoto?** Vá direto para [Atualizar uma instalação antiga](#atualizar-uma-instalação-antiga).

## 1. Crie o projeto Supabase

1. Em [supabase.com/dashboard](https://supabase.com/dashboard), crie um projeto **só para o SheepDesk**. O plano gratuito serve para começar.
2. Deixe a **Data API** ligada: é por ela que o app e a página conversam com o banco.

Não é preciso ligar mais nada. O SheepDesk não usa Realtime, Storage, Edge Functions nem extensões como o `pg_cron`: a limpeza dos dados antigos acontece enquanto o computador está conectado.

No plano gratuito, o Supabase pausa projetos sem uso. Se isso acontecer, reative no painel.

## 2. Instale o banco

1. No SheepDesk, abra **Acesso remoto** e clique em **Copiar SQL de instalação**.
2. No painel do Supabase, abra **SQL Editor**, cole e execute.
3. O resultado deve mostrar `versao_do_sheepdesk` com o número da versão.

O SQL roda tudo ou nada. Pode ser executado de novo sem problema: ele confere a versão e aplica só o que falta. Se o banco já tiver tabelas de outro sistema com os mesmos nomes, ele para sem alterar nada.

## 3. Crie o seu usuário e feche o cadastro

1. Em **Authentication › Users**, use **Add user › Create new user**, com e-mail e senha, e deixe o usuário já confirmado. Use uma senha forte: quem a tiver controla o que você liberar.
2. Em **Authentication › Sign In / Providers**, desligue **Allow new users to sign up**. Sem isso, qualquer pessoa pode criar conta no seu projeto. Ela não veria os seus dados, mas gastaria a sua cota.

## 4. Copie a URL e a chave

- **URL do projeto**: `https://abcdefgh.supabase.co`, sem nada depois.
- **Chave publishable**: em **Settings › API Keys**, a que começa com `sb_publishable_`.

**Nunca use a chave secreta** (`sb_secret_...` ou `service_role`): ela passa por cima de todas as proteções do banco. O app e a página recusam. A chave `anon` antiga também é aceita, mas o Supabase está desativando esse formato.

## 5. Configure o app

1. Em **Acesso remoto**, preencha a URL e a chave e salve. O endereço da PWA é opcional.
2. O app testa a conexão e avisa se o cadastro público estiver ligado ou se faltar o SQL.
3. Entre com o usuário do passo 3 e dê um nome ao computador.
4. Ligue **Aceitar pedidos** e marque os projetos que o celular pode ver.

## 6. Publique a sua PWA

A página lê duas variáveis de ambiente quando o container sobe:

| Variável | Valor |
|---|---|
| `SUPABASE_URL` | a URL do projeto |
| `SUPABASE_PUBLISHABLE_KEY` | a chave publishable |

No celular, ela precisa de **HTTPS** para os avisos e a instalação na tela de início.

### EasyPanel

1. Crie um serviço do tipo **App** a partir do repositório (o seu fork ou `Gusouza980/sheepdesk`).
2. No build, use **Dockerfile**, com a pasta `web` como contexto (caminho de build `/web`, arquivo `Dockerfile`).
3. Em **Environment**, defina as duas variáveis.
4. Em **Domains**, aponte o seu domínio para a porta `80`, com HTTPS.
5. Publique.

### Docker

```bash
docker build -t sheepdesk-pwa web
docker run -d --name sheepdesk-pwa --restart unless-stopped -p 127.0.0.1:8080:80 \
  -e SUPABASE_URL=https://abcdefgh.supabase.co \
  -e SUPABASE_PUBLISHABLE_KEY=sb_publishable_... \
  sheepdesk-pwa
```

Coloque na frente um proxy com HTTPS (Caddy, Nginx, Traefik).

Mudou uma variável? Recrie o container (no EasyPanel, publique de novo) e recarregue a página. Se faltar algo ou o valor for inválido, a página diz o que corrigir, e o log do container também.

### No celular

Abra o endereço, entre com o mesmo e-mail e senha e adicione à tela de início. No iPhone, os avisos só funcionam assim.

A página abre no idioma do navegador (português ou inglês) e dá para trocar em **PT / EN**, no topo; a escolha fica guardada no aparelho e vale também para o ditado por voz. O que vem do computador (resultados, erros e avisos) chega no idioma dele.

## 7. Ative a verificação em duas etapas

Opcional, mas **recomendada, sobretudo antes de ligar o Acesso total**: com ele, quem descobrir a sua senha roda comandos no seu computador. Com a verificação, entrar pede também o código de um aplicativo autenticador.

1. No painel do Supabase, em **Authentication › Multi-Factor**, confira se **TOTP (App Authenticator)** está **Enabled**. É o padrão; só mude se alguém o desligou.
2. Confira se o banco está em dia (**Banco em dia** em Acesso remoto). É o banco que exige a segunda etapa.
3. No SheepDesk, em **Acesso remoto › Verificação em duas etapas**, clique em **Ativar**, leia o QR code (ou digite o código) e confirme com os 6 números.
4. No celular, entre de novo com a senha e o código.

Use um autenticador **com backup** (Google Authenticator com conta, 1Password, Bitwarden, Ente Auth). O Supabase não dá códigos de recuperação por padrão.

Também dá para ativar pela página do celular. Nesse caso o computador para e só volta quando você entrar de novo nele: não faça isso longe de casa.

Ao entrar de novo no computador, os projetos liberados voltam, mas **Aceitar pedidos** e **Acesso total** voltam desligados.

### Perdeu o autenticador

Quem tem acesso ao painel do Supabase resolve:

1. Em **Authentication › Users**, abra o seu usuário e use **Remove MFA factors**. Ou, no SQL Editor:

   ```sql
   delete from auth.mfa_factors
    where user_id = (select id from auth.users where email = 'voce@exemplo.com');
   ```

2. Entre só com a senha e ative de novo, no autenticador novo.

Por isso, proteja também a conta do Supabase com senha forte e duas etapas: quem entra no painel passa por cima de tudo.

### Alguém ativou no meu lugar

Quem tiver só a senha de uma conta **sem** verificação pode ativar a dele e trancar você fora. O Auth do Supabase não impede isso. Quando acontece, o SheepDesk do computador perde a sessão, para o que estiver rodando, desliga o Acesso total e mostra o aviso. O invasor continua podendo usar a fila do banco, mas nenhum computador a atende. Para retomar a conta:

1. Não entre de novo no computador ainda.
2. No SQL Editor, tire o autenticador dele, encerre as sessões e troque a senha:

   ```sql
   delete from auth.mfa_factors
    where user_id = (select id from auth.users where email = 'voce@exemplo.com');
   delete from auth.sessions
    where user_id = (select id from auth.users where email = 'voce@exemplo.com');
   update auth.users
      set encrypted_password = extensions.crypt('UMA-SENHA-NOVA-E-FORTE', extensions.gen_salt('bf'))
    where email = 'voce@exemplo.com';
   ```

   Depois, apague essa consulta do histórico do editor: ela tem a sua senha.
3. **Espere uma hora** antes de ligar **Aceitar pedidos**: um token que ele já tenha vale até vencer (1 hora, por padrão).
4. Entre com a senha nova, ative a verificação e leia o registro de auditoria em Acesso remoto. Se o Acesso total estava ligado, considere que ele pode ter rodado comandos antes.

A melhor defesa é ativar a verificação antes.

### O que ela protege e o que não protege

Só com a senha, numa conta com verificação ativa:

- **Não dá** para ler nem gravar nada do SheepDesk, mandar pedidos, remover o autenticador, cadastrar outro, nem trocar a senha ou o e-mail.
- **Ainda dá** para ver os dados básicos do usuário (e-mail, datas, que há um autenticador), gravar metadados que o SheepDesk ignora, tentar códigos e **desconectar todos os aparelhos**. O computador para, por segurança, e você entra de novo. Se acontecer sem motivo, troque a senha.
- Tentar códigos no chute tem limite por endereço de rede no Supabase hospedado (15 por minuto), mas não bloqueia a conta. Em instalação própria do Supabase, esse limite só existe se `GOTRUE_RATE_LIMIT_HEADER` estiver definido. Continue usando senha forte e troque-a se vazar.

Ela também não protege um celular desbloqueado com a página aberta, nem alguém com acesso ao seu computador ou ao painel do Supabase: uma sessão que já passou pelas duas etapas continua valendo.

No plano Pro, **Limit duration of AAL1 sessions**, na mesma tela do painel, encerra logins parados antes do código. O SheepDesk funciona com ou sem isso.

## Resumo do dia no celular

O **Resumo do dia** junta, numa tela só, o que precisa de você, o que aconteceu desde ontem e o que não dá para esquecer. No celular ele fica no topo da tela inicial. Cada item abre o PR, a tarefa ou o projeto.

**O aviso.** Todo dia, às 8h, o celular recebe um aviso que abre o resumo. No computador, em **Resumo do dia › Ajustes**, dá para mudar o horário ou desligar. Ele precisa de **Avisos no celular** ligado em Acesso remoto e ativado no aparelho.

- O aviso leva só contagens ("3 esperam você · 5 novidades"), nunca títulos, projetos ou branches.
- Quem monta e envia é o computador. Se ele estava desligado no horário, o aviso sai quando o app abrir, no mesmo dia. É um por dia; o de ontem não chega atrasado.
- Vale o relógio do computador. Ligar ou mudar para um horário que já passou só vale a partir de amanhã.

**O que aparece.** Só o que cada projeto já libera para o celular, conferido no computador a cada envio:

| Permissão do projeto | O que entra no resumo |
|---|---|
| PRs e code review | PRs para revisar, os seus PRs travados, PRs mesclados e tarefas |
| Git | Trabalho sem commit ou sem push, branches atrasadas e a contagem de commits |
| Git e PRs juntos | Também os autores e os títulos dos commits |
| IA | Aprovações pendentes e tarefas da IA que terminaram ou falharam |

O último resumo fica no seu Supabase por até 24 horas, para abrir mesmo com o computador desligado. Desligar uma dessas permissões apaga na hora o que está lá.

**O que ele não faz.** Não abre SSH nem consulta servidores, e não faz `git fetch`: "branches atrasadas" e "commits de outras pessoas" valem até o último fetch, e a tela mostra a data. Quando um projeto falha ou demora, o resto aparece e a tela diz o que faltou. Os pedidos de revisão feitos a uma **equipe** do GitHub não contam, só os feitos a você.

**"Por onde começar", com IA.** É opcional e vem desligado. Usa o provedor de resumos das suas configurações e envia só títulos, nomes de projeto e contagens. O parágrafo do celular é escrito só com o que o celular pode ver.

## Quando uma versão nova mudar o banco

O app e a página conferem a versão do banco. Se faltar algo, abra **Acesso remoto** no computador, clique em **Copiar SQL de atualização** (traz só o que falta) e rode no SQL Editor. A página no celular apenas avisa: o SQL sai do app.

## Trocar de projeto

Em **Acesso remoto › Alterar**, informe a nova URL e chave. O app sai da conta, interrompe a IA em andamento, retira o computador do projeto antigo (se houver internet) e esquece os projetos liberados e os avisos. O login de um projeto nunca é usado em outro. Lembre de trocar também as variáveis da PWA.

## Atualizar uma instalação antiga

Até a versão 0.15.0, o projeto Supabase vinha fixo no código. Se ele é seu, faça nesta ordem:

1. **Antes** de publicar a PWA nova, defina `SUPABASE_URL` e `SUPABASE_PUBLISHABLE_KEY` no serviço dela, com os valores do seu projeto. Sem elas, a página nova mostra só as instruções.
2. No SQL Editor, rode `supabase/migrations/20261222000000_versao_do_esquema.sql`, ou o SQL que o app copia. Até lá tudo funciona, mas com aviso de banco desatualizado.
3. Publique a PWA. Quem já estava conectado no celular continua, se for o mesmo projeto.
4. No app, em **Acesso remoto**, preencha a URL e a chave e **entre de novo**. O login antigo não diz de qual projeto é, então não é reaproveitado. Sendo o mesmo projeto e a mesma conta, os projetos liberados e os avisos voltam como estavam.
5. Ligue de novo **Aceitar pedidos** e, se usar, o **Acesso total**: os dois voltam desligados.
6. Confira se o cadastro público está desligado. A URL e a chave antigas continuam no histórico do Git e nas versões antigas do app. A chave é pública por natureza, mas você pode criar outra em **Settings › API Keys** e revogar a antiga depois de atualizar tudo.

### Da versão 11 do banco para a 12 (verificação em duas etapas)

1. Atualize o SheepDesk no computador.
2. Em **Acesso remoto**, copie o SQL de atualização e rode no SQL Editor. Deve mostrar `12`.
3. Publique a PWA nova. Só depois ative a verificação: a página antiga não sabe pedir o código.

Se o seu projeto **já tinha** um autenticador cadastrado neste usuário, publique a PWA nova antes de rodar o SQL.

Se o projeto que você usava era de outra pessoa, siga o guia desde o início com um projeto seu.

### Da versão 12 do banco para a 13 (resumo do dia)

1. No app, em **Acesso remoto**, clique em **Copiar SQL de atualização** e rode no SQL Editor (é o arquivo `supabase/migrations/20261224000000_resumo_do_dia.sql`).
2. Publique a PWA nova.
3. No celular, o resumo aparece na tela inicial, e "Resumo do dia" entra na lista de **Avisos no celular**. Quem já recebe avisos não precisa ativar de novo.

Sem o SQL, tudo o que existia continua funcionando: só o resumo no celular e o aviso das manhãs ficam indisponíveis. O resumo no computador não depende do Supabase.

### Da versão 13 do banco para a 14 (execuções e trabalhos)

1. No app, em **Acesso remoto**, clique em **Copiar SQL de atualização** e rode no SQL Editor (é o arquivo `supabase/migrations/20261231000000_trabalhos_no_celular.sql`).
2. Publique a PWA nova.
3. No app, em cada projeto que já tem os PRs liberados, marque **Acompanhar execuções e trabalhos**. Vem desligado.

O celular passa a mostrar o andamento das fases e o consumo, parar uma execução, revisar um trabalho com outra IA e abrir o PR dele. Também avisa quando a execução termina, falha ou espera o limite de uso. Começar uma execução continua só no computador, porque nela a IA tem acesso total a ele.

Sem o SQL, tudo o que você já tinha continua funcionando: só essa parte fica indisponível.

## Para quem desenvolve

- Uma migração nova em `supabase/migrations/` precisa recriar `sheepdesk_schema_version()` com o próximo número, entrar em `MIGRATIONS` (`src-tauri/src/remote_server.rs`) e subir `SCHEMA` em `web/app.js`. Um teste confere os três.
- **Toda tabela nova** precisa de RLS, da política do dono e da política restritiva `<tabela>_mfa`, que chama `sheepdesk_mfa_ok()`. **Toda função** deve ser `security invoker`: uma `security definer` ignora as políticas e furaria a exigência. O teste `tudo_no_banco_exige_a_segunda_etapa` recusa o que faltar.
- Uma sessão sem a segunda etapa recebe HTTP 403 com `code: "PT403"`. Consulta que não acharia nenhuma linha pode devolver lista vazia, sem o erro: não conclua nada a partir de uma lista vazia.
- O teste completo roda contra Auth, PostgREST e Postgres locais, com o SQL instalado e o cadastro aberto: `SHEEPDESK_TEST_URL=http://127.0.0.1:PORTA SHEEPDESK_TEST_KEY=sb_publishable_teste cargo test --manifest-path src-tauri/Cargo.toml duas_etapas_contra -- --ignored`. Ele lista tabelas e funções pela própria API, então o que for novo também precisa entrar nele.
- Para testar o SQL num banco descartável: `SHEEPDESK_SQL_DIR=/tmp cargo test --manifest-path src-tauri/Cargo.toml grava_o_sql -- --ignored` grava os três arquivos (instalação, atualização da versão 10 e da anterior).
- Texto da PWA: todo ele fica em `web/i18n-pt.js` e `web/i18n-en.js`, com as mesmas chaves. `node --test web/i18n.test.mjs` falha se faltar uma chave, se sobrar texto fora dos catálogos ou se uma mensagem nova do banco (`raise exception`) não tiver tradução em `db.*`.
- As regras da URL e da chave existem em dois lugares: `remote_server.rs` (app) e `web/40-sheepdesk-config.sh` (PWA). Mude os dois.
