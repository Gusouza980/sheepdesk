# Acesso remoto: use o seu próprio projeto Supabase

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

Se o projeto que você usava era de outra pessoa, siga o guia desde o início com um projeto seu.

## Para quem desenvolve

- Uma migração nova em `supabase/migrations/` precisa recriar `sheepdesk_schema_version()` com o próximo número, entrar em `MIGRATIONS` (`src-tauri/src/remote_server.rs`) e subir `SCHEMA` em `web/app.js`. Um teste confere os três.
- Para testar o SQL num banco descartável: `SHEEPDESK_SQL_DIR=/tmp cargo test --manifest-path src-tauri/Cargo.toml grava_o_sql -- --ignored` grava os dois arquivos.
- As regras da URL e da chave existem em dois lugares: `remote_server.rs` (app) e `web/40-sheepdesk-config.sh` (PWA). Mude os dois.
