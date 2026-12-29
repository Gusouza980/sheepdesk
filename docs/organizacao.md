# Organização: montar e usar

[English](organization.md)

A organização junta pessoas, times e projetos no SheepDesk. Os dados ficam em um projeto Supabase da própria
organização, e o SheepDesk não tem servidor no meio. Sem organização configurada, o app não faz nenhuma chamada nova.

Para quem recebeu um convite, basta abrir **Organização › Recebi um convite**, colar o texto e escolher uma senha.
O resto desta página é para quem administra.

## Antes de começar
- Um projeto Supabase **novo, só para a organização**. O plano gratuito serve. Projeto gratuito sem uso é pausado
  pelo Supabase; reative no painel.
- Não use o projeto do seu acesso remoto pessoal: quem administra a organização leria os seus dados. O app e o SQL
  recusam.
- Quem é dono do projeto Supabase enxerga todo o banco. Deixe-o em uma conta da organização, não de uma pessoa.

## Montar
Abra **Organização › Montar para a minha equipe**. O app confere cada passo e mostra o que falta. No alto, escolha onde o
Supabase está: em **supabase.com** (os passos abaixo) ou no **seu servidor**
([passos próprios](#supabase-no-próprio-servidor)).

1. **Projeto.** Em Project Settings › API Keys, copie a URL e a chave **publishable**. A secreta é recusada.
2. **Tabelas.** Copie o SQL, cole no SQL Editor e execute. Ele roda tudo ou nada e pode ser repetido.
3. **Cadastro.** Em Authentication › Sign In / Providers:
   - *Allow new users to sign up*: **ligado**. É por ele que o convidado cria a conta.
   - *Email*: **ligado**.
   - *Confirm email*: **desligado**. O e-mail padrão do Supabase não chega a quem é de fora do projeto.
   - *Allow anonymous sign-ins*: **desligado**.
   - Em Authentication › Attack Protection, CAPTCHA **desligado**: o app não tem como responder.
4. **Só convidados.** Em Authentication › Hooks, adicione o gancho *Before User Created*, tipo Postgres, esquema
   `public`, função `sheepdesk_org_before_user_created`. Está em todos os planos.
5. **Primeiro administrador.** Digite o nome da organização e o seu e-mail, copie o comando, rode no SQL Editor e,
   **sem fechar o SheepDesk**, crie a conta. O comando leva só o hash do código, vale por 1 dia e serve só nesse
   computador. Se fechar o app antes, copie e rode de novo.

Depois, ative a verificação em duas etapas em **Você** e, se quiser, exija de todos em **Ajustes** (os dois ficam em **Você e
ajustes**).

### Supabase no próprio servidor
O Studio instalado (Coolify, Docker Compose) não tem as telas de Sign In / Providers nem de Hooks. Esses ajustes são
variáveis do serviço de login. Os passos 2 e 5 são iguais aos de cima, no SQL Editor do Studio.

1. **Endereço e chave.** Use o endereço público do Supabase, o mesmo em que o Studio abre. Precisa ser **https**. A
   chave é a pública (anon): no Coolify, a variável `SERVICE_SUPABASEANON_KEY`. Nunca use a `service_role`.
2. **Cadastro.** Em Environment Variables: `ENABLE_EMAIL_AUTOCONFIRM=true`. As outras já vêm certas no modelo do
   Coolify: `DISABLE_SIGNUP=false`, `ENABLE_EMAIL_SIGNUP=true` e `ENABLE_ANONYMOUS_USERS=false`.
3. **Só convidados.** Em **Edit Compose File**, no `environment` do `supabase-auth`, acrescente:

   ```yaml
   - GOTRUE_HOOK_BEFORE_USER_CREATED_ENABLED=true
   - GOTRUE_HOOK_BEFORE_USER_CREATED_URI=pg-functions://postgres/public/sheepdesk_org_before_user_created
   ```

   Se o Coolify recusar com *The Database Name field is required*, preencha **Database Name** com `postgres`.
4. **Aplique com Redeploy**, ou Stop e depois Start. *Restart current version* não aplica o arquivo novo.
5. **Confira** no terminal do `supabase-auth`. As duas linhas precisam aparecer:

   ```sh
   printenv | grep GOTRUE_HOOK
   ```

Não ligue CAPTCHA (`GOTRUE_SECURITY_CAPTCHA_ENABLED`): o app não tem como responder. Atualizações, backup e https são por
conta de quem mantém o servidor.

## Convidar
Em **Membros › Convidar**, informe e-mail, papel, time e validade. O app mostra um texto **uma única vez**: envie por
um canal privado. Quem tiver o texto pode criar a conta no lugar da pessoa. Convidar o mesmo e-mail de novo cancela o
convite anterior.

Quem já tem conta no projeto usa o mesmo convite e digita a senha que já tem.

## Papéis
| Papel | Pode |
|---|---|
| Administrador | Tudo: pessoas, convites, times, projetos, ajustes e atividade |
| Tech lead | Ver e editar todos os times e projetos. Não convida, remove nem muda papéis |
| Desenvolvedor | Ver os próprios times e os projetos deles, mais os abertos a toda a organização |
| Líder de um time | Além do seu papel: põe e tira desenvolvedores desse time e cuida dos projetos que são só dele |

O último administrador não pode sair nem se rebaixar.

## Projetos
O projeto é o endereço do repositório: SSH e HTTPS, com ou sem `.git`, são o mesmo. A porta não conta. Cada pessoa
liga a própria pasta ou clona pelo app, e essa ligação fica só no computador dela. Para clonar, o app usa a conta do
GitHub ou GitLab configurada nele; em outro servidor, vale o login que o Git da máquina já usa.

## Para você
É a tela inicial da organização. Junta o que espera uma ação sua, do mais urgente ao menos: revisão pedida a você ou ao time
(conforme quem revisa em cada projeto), nova rodada em um PR que você já revisou, mudanças pedidas ou aprovação no seu PR,
passagem de bastão, resposta em uma passagem, skill para aprovar, atualização de skill, o que falta do kit nos projetos cuja
pasta você ligou e PR de outra pessoa que mexe nos arquivos em que você está trabalhando. Um clique leva ao lugar certo, e o item some quando você o resolve. **Marcar como visto** o tira da
contagem do menu.

- PR sem revisor escolhido aparece para todos os que podem revisar, até alguém tocar em **Estou revisando** ou dar um veredito.
- Nos projetos marcados com **Não trabalho neste**, só aparece o que pediram a você pelo nome.
- Os passos novos do kit aparecem só para quem já marcou algum passo daquele projeto.
- Das [Configurações da equipe](#configurações-da-equipe) aparecem: quem espera a sua liberação, arquivos prontos para um projeto que
  está neste computador e quem saiu levando valores que ainda valem.
- Quando a receita de **Preparar ambiente** muda, só é avisado quem já aprovou uma versão dela no computador. O aviso some quando você
  aprova a nova ou marca o passo como feito.
- A colisão de arquivos fica em **Quando puder** e nunca vira notificação do sistema.

### Avisos no computador
Com uma conta conectada, o app verifica a cada 5 minutos e mostra uma notificação do sistema para o que é novo, mesmo com a
janela fechada na bandeja. Por isso, com os avisos ligados, fechar a janela deixa o app na bandeja; para encerrar, use **Sair**
no menu dela. Clicar na notificação abre a caixa.

- A primeira leitura não avisa, o mesmo item não avisa duas vezes, e vários de uma vez viram uma notificação só.
- A notificação mostra o tipo, o projeto e um título curto (do PR, da passagem ou da skill). Nunca o erro, o problema, a
  resposta, a branch, o nome de uma pessoa ou de uma variável.
- Em **Avisos ligados** você desliga tudo ou só alguns tipos e define um horário de silêncio. O que chega no silêncio vira um
  aviso quando ele termina. Com tudo desligado, o app não verifica em segundo plano.
- Se o GitHub ou o GitLab falha ou está perto do limite de consultas, o app espera mais. Sem login no serviço, os PRs daquele
  projeto não aparecem na caixa, e ela diz por quê.
- Ao sair da conta, trocar de organização ou ser removido, o que estava guardado neste computador sobre os avisos é apagado.

## Revisão de código
O GitHub ou o GitLab continua sendo a verdade: o review enviado pelo app é um review comum, com o login da pessoa, e
quem não usa o SheepDesk vê e responde normalmente. O app não aprova nem mescla sozinho.

Cada pessoa usa o próprio login. Servidor próprio (GitHub Enterprise ou GitLab) precisa estar em **Configurações**: o
app não manda token a um servidor que você não configurou, mesmo que ele esteja no cadastro de um projeto.

- **Fila de PRs** (em Revisão): os PRs e MRs abertos de todos os projetos, separados por quem tem a vez, com o que espera há
  mais tempo primeiro. Mostra CI, rodadas, comentários abertos, pré-review e sinais como banco, login e falta de teste.
  Lê os 50 mais recentes por repositório (30 no GitLab).
- **Revisar:** abra o PR, toque em **Estou revisando** (só a equipe vê, no SheepDesk) e comente tocando no número da
  linha. **Propor com IA** traz sugestões, e só vai o que você aceitar. **Ver prévia e enviar** mostra o texto exato e
  pede o veredito. O rascunho fica neste computador.
- **Nova rodada:** se o autor enviou commits depois do seu review, **Desde o seu review** mostra só a diferença. Depois de
  um rebase, no GitHub, isso não é possível, e o app avisa e mostra tudo.
- **O que foi pedido:** cada comentário em aberto vira um item. O autor abre o arquivo na linha, corrige com IA, responde
  e marca como resolvido.
- **Pré-review:** ao criar um PR pelo app, a IA do autor revisa a branch antes. Ele corrige ou diz por que não se aplica.
- **Regras** (em Revisão): textos curtos que a IA de todos usa. Um comentário vira regra em **Virar regra do time**.

### Configurar
Em **Revisão › Regras**, para toda a organização ou por projeto. Mudam: administradores, tech leads e, nos projetos só do seu
time, quem o lidera.

| Opção | Padrão | O que faz |
|---|---|---|
| Quem aprova ou pede mudanças | Qualquer pessoa | Também: só quem lidera, ou donos por pasta (`CODEOWNERS`) |
| Pré-review do autor | Recomendado | Desligado, recomendado ou obrigatório. Obrigatório: sem ele, só rascunho |
| Apontamentos que seguram o PR | Nenhum | A partir de que nível o autor precisa corrigir ou explicar |
| PR grande a partir de | 600 linhas | Só um aviso |

Estas opções valem para o que é feito pelo SheepDesk. Para impedir de verdade, use a proteção de branch do GitHub ou do
GitLab. No GitLab, o estado "mudanças pedidas" depende da versão, do plano e de a pessoa ser revisora do MR; se ele não
for registrado, os comentários vão do mesmo jeito e o app avisa.

## Colisões
Em **Revisão › Colisões** ficam os trabalhos abertos que mexem nos mesmos arquivos: PRs abertos e branches enviadas sem PR.
**Com o seu trabalho** compara esses PRs com a sua branch atual e o que você ainda não commitou, nas pastas que você ligou. A
comparação é feita no seu computador, e a equipe não vê a sua branch nem os seus arquivos.

- Ficam de fora arquivos que quase todo trabalho toca: lockfiles, gerados, minificados e traduções geradas.
- Das branches sem PR, entram as 10 mais recentes de cada projeto, com commit nos últimos 14 dias.
- Mesmo arquivo não quer dizer conflito. É um lembrete para combinar antes.

## Métricas de fluxo
Em **Revisão › Métricas**: tempo até o primeiro review, tempo até o merge, rodadas por PR e tamanho, por projeto e em 14, 30 ou
90 dias. São do time: não existe número, filtro nem detalhe por pessoa, e nada é gravado.

- Os tempos e o tamanho são a mediana (o valor do meio), contados de quando o PR ficou pronto para revisar.
- Com menos de 5 PRs mesclados, ou PRs de menos de 3 pessoas, o app diz que não há dados suficientes.
- Entram no máximo os 200 PRs mais recentes de cada projeto no GitHub e 40 no GitLab. A tela avisa quando houve corte.

## Biblioteca de skills
Em **Projetos e skills › Skills**. Uma skill orienta a IA e pode trazer programas que ela executa no computador de quem instala. Por isso
nada é instalado nem atualizado sozinho, e o app nunca executa o conteúdo.

- **Publicar:** em **Skills › Publicar uma skill**, ou em **Central de IAs › Skills › Publicar na equipe**. Escolha o
  alcance (organização, time ou projeto) e escreva o que mudou. O app mostra exatamente o que vai. Links e arquivos com
  nome de segredo (`.env`, chaves) ficam de fora. Linhas com cara de senha pedem a sua confirmação, e uma chave privada
  impede a publicação.
- **Aprovar:** o padrão é **aprovar as que executam código**. Também dá para aprovar todas ou nenhuma. Quem administra, os
  tech leads e os líderes, no que lideram, publicam direto e decidem as dos outros. Uma versão nova da skill de outra
  pessoa sempre espera. A aprovação vale para aquele conteúdo exato (hash).
- **Instalar e atualizar:** o app mostra todos os arquivos, a diferença para o que está na pasta e o que pode executar.
  Se você mudou a sua cópia, ou se já existe outra skill com o nome, ele só troca se você marcar, e o que estava lá vai
  para a lixeira do SheepDesk. **Fixar** mantém a versão e para os avisos.
- **Versões não mudam.** Para corrigir, publique outra. **Retirar** impede novas instalações e avisa quem tem a versão;
  **Arquivar** faz isso com a skill inteira. Nenhum dos dois apaga a cópia de quem já instalou.
- **Publicou um segredo?** Troque-o no serviço primeiro. Depois arquive a skill e use **Excluir de vez**, que apaga o
  conteúdo do banco. As cópias já instaladas e os backups do Supabase continuam com ele.

Limites por skill: 200 arquivos, 1 MB por arquivo e 4 MB no total, com nomes de arquivo sem acento. Por organização: 300
skills e 200 MB.

### Kit do projeto
Em **Skills › Kit dos projetos**, quem cuida do projeto escolhe as skills, cada uma em uma versão. Cada pessoa vê o que
falta ou está em outra versão no próprio computador e instala tudo de uma vez, depois de ver os arquivos.

As regras da equipe também podem ir para o `AGENTS.md` ou o `CLAUDE.md` do repositório, para a IA segui-las ao escrever
código. O app mostra a diferença, grava só o próprio bloco e não faz commit.

O kit também guarda o que ajuda quem chega: o **modelo do `.env`**, com o nome das variáveis e onde conseguir cada valor, e
os **primeiros passos**, um por linha. Valores não entram: o banco não tem campo para eles e recusa descrição com cara de
senha. Essa busca não reconhece tudo, então não escreva senhas ali.

Em **Preparar ambiente**, o kit guarda a receita: os passos que levam o projeto do clone até responder. Monte e teste na sua
pasta ligada, depois clique em **Publicar para a equipe** e confira a lista antes de enviar. É uma receita por projeto, igual
para todas as branches. Publica quem já edita o kit. São comandos que rodam no computador dos outros: mantenha só o necessário e
deixe valores secretos no `.env`.

## Entrar no time
Em **Projetos e skills › Entrar no time**, cada projeto que você vê vira uma lista do que falta neste computador. Dá para parar e voltar
depois. O progresso fica só aqui: a equipe não vê quem fez o quê. Cada ação depende de um clique seu.

- **Código:** clone, depois de ver o endereço, ou ligue a pasta que já tem. São aceitos só endereços HTTPS e SSH, e o token
  só vai para servidores que você configurou.
- **Configurações:** aparece quando alguém publicou os arquivos do projeto. Veja [Configurações da equipe](#configurações-da-equipe).
- **Arquivo `.env`:** preencha o que falta e veja a prévia. O app só acrescenta: valor que já existe fica como está. Ele avisa
  se o Git não ignora o arquivo. O que você preenche aqui não sai do computador.
- **Containers:** aparece só em projeto com Docker Compose. O app mostra o comando, os serviços e os arquivos antes de subir.
  Subir executa código do repositório; faça isso só se confia nele.
- **Preparar ambiente:** aparece quando a equipe publicou uma receita. Você vê todos os comandos, aprova e acompanha cada passo. Nada
  roda antes disso. Eles rodam com as suas permissões, sem isolamento, então leia mesmo vindo da equipe. Se a receita mudar, o
  passo volta a ficar por fazer e pede nova aprovação, com o que mudou marcado. Se você ajustou a receita no seu computador, ela
  só é trocada quando você pedir. Quando a receita já sobe os containers, o passo Containers não aparece.
  Antes de rodar, o app avisa os programas que os comandos usam e não estão no computador, e se o Docker está parado. Ele não instala
  nada, não confere versões e não impede de continuar. Se um passo falhar, **Pedir ajuda à IA** monta um texto com a receita e o fim da
  saída. Você confere, edita e só então envia à IA que configurou. A IA responde, mas não muda a receita nem roda nada.
- **Skills da equipe** e **primeiros passos** vêm do kit.

## Configurações da equipe
Quem já trabalha no projeto publica os arquivos de configuração (`.env`, `config/local.json`, `.npmrc`, um certificado de teste), e
quem chega os recebe prontos. Use só para desenvolvimento: não publique credencial de produção.

**Publicar**, em **Projetos e skills › Skills › Kit dos projetos**. Podem publicar administradores, tech leads e quem lidera o time do projeto.
Em **Quem mais pode publicar**, eles autorizam outros devs a publicar e a liberar pessoas naquele projeto.
1. Escolha os arquivos. O app sugere os que o Git ignora, e nenhum vem marcado. Arquivo que já está no repositório não entra.
2. Diga o que é **pessoal**. Em `.env`, é por variável; nos outros, selecione o trecho. O valor pessoal não sai do computador: quem
   chega vê o nome e a sua dica.
3. Leia exatamente o que sai, veja quem vai abrir e publique. O app avisa se um valor pessoal aparece também em outro arquivo.

**Receber**, em **Entrar no time**.
1. Clique em **Pedir liberação** e passe o código que aparece a quem vai liberar, por chamada ou mensagem.
2. Essa pessoa abre o kit do projeto, compara o código e libera. É uma vez por computador e projeto.
3. Na primeira vez, você também compara o código de quem liberou. Os dois lados se conferem: sem isso, quem controla o banco poderia se
   passar por um deles.
4. Preencha os valores pessoais, escolha os arquivos, veja a prévia e grave. No `.env`, o que você já tem fica. Outro arquivo que já
   existe só é trocado se você pedir. A última gravação pode ser desfeita por 30 dias.

**Quando sai uma versão nova**, ela aparece em **Para você**. O app mostra o que mudou desde a versão que você tinha e já vem marcado o que
só a equipe mudou; o que você alterou fica como está. O que saiu das configurações continua na sua pasta. Nada é gravado sem o seu clique.
A comparação depende de a versão anterior ainda estar guardada.

- **O que o banco guarda:** o conteúdo e os nomes dos arquivos encriptados. A chave que abre nunca vai para ele.
- **Precisa do cofre do sistema** (chaveiro no Linux, Gerenciador de Credenciais no Windows). Sem ele, o recurso não funciona
  naquele computador.
- **Tenha pelo menos duas pessoas liberadas que possam publicar.** Se todas perderem as chaves, ninguém recupera o conteúdo: publique de
  novo a partir da pasta de alguém. Computador formatado pede liberação outra vez.
- **Alguém saiu do projeto?** A pessoa perde o acesso às configurações guardadas, mas o que ela já baixou continua com ela. Quem publica
  recebe um aviso e vê, em **Quem saiu**, quais valores ela conhecia, só pelo nome: os que ainda estão em uso, os que saíram das
  configurações e os que já mudaram. Troque nos serviços, publique uma versão nova e marque como resolvido. Se o computador de quem confere
  não abre uma das versões dela, o app diz que não dá para ter certeza.
- **"Pode executar"** marca arquivos que fazem programas rodarem algo. É uma pista, não garantia: leia antes de aceitar.

## Tarefas da equipe
Em **Colaboração › Tarefas** ficam as issues abertas do GitHub e do GitLab dos projetos que você vê, com responsável e PR ligado.
Elas são lidas com o seu login e não são copiadas para o banco da organização.

- Quem edita o projeto escolhe em **Onde acompanhamos**: issues (o padrão) ou só um link, como um quadro do Jira. A escolha vale
  para a organização ou para um projeto.
- **Nova tarefa** mostra o texto exato e em qual repositório ele será publicado. Trocar responsável e fechar também pedem
  confirmação, e o app relê a issue antes: se alguém mudou, ele não grava por cima.
- **Criar branch** busca o remoto e cria a branch a partir da principal. Se ela já existe, só troca para ela. Com mudanças sem
  commit, nada acontece: faça commit ou stash antes.

## Passar o bastão e pedir ajuda
Em **Colaboração › Bastão**, escolha projeto, quem recebe (uma pessoa, um time ou os líderes) e conte o problema, o erro e o que já
tentou. Se quiser, a sua IA resume uma conversa da pasta do projeto, e você edita o resumo.

- **Antes de enviar**, o app mostra exatamente o que sai e troca o que reconhece como senha ou token por uma marca. A busca
  não reconhece tudo: leia. Quem administra o Supabase da organização consegue ler o conteúdo.
- **Vai só o nome da branch.** Envie os commits ao remoto antes.
- **Quem recebe** abre o projeto, busca e troca de branch pelo app. Com mudanças sem commit, a troca não acontece.
  **Continuar com a minha IA** abre uma conversa com o texto marcado como relato de um colega, não como instrução.
- Os dois lados respondem, encerram e apagam. Apagar vale para os dois. Some 30 dias depois de encerrado ou 90 dias depois
  de enviado.

## Daily do time
Em **Colaboração › Daily**, cada pessoa publica o próprio texto para um time de que faz parte, com os bloqueios em um campo separado.
**Montar rascunho** usa os seus commits, tarefas e PRs, só dos projetos que esse time vê. Nada é publicado sem o seu clique.

O time, os administradores e os tech leads leem tudo em uma tela, com os bloqueios no alto. O daily não tem hora, tempo, uso
de IA nem contagem, e o app não mostra quem não publicou. Você edita e apaga o seu, e ele some depois de 30 dias.

## Incidentes e base de soluções
Em **Colaboração › Incidentes**, registre o que quebrou: título, projeto, ambiente, severidade, responsável e o erro. Na linha do
tempo entram anotações, trechos de log e investigações da IA feitas no seu computador. Antes de enviar, você vê o texto, com o
que parece senha ou token já trocado por uma marca. A busca não reconhece tudo: leia, e tire dados de clientes.

- Encerrar exige a **correção**. O incidente encerrado entra na **Base de soluções**.
- Ao registrar um incidente ou pedir ajuda no bastão, o app sugere soluções com palavras em comum. É uma busca de texto, sem IA.
  Só as palavras vão ao banco, sem números nem o que parece segredo, e não ficam guardadas.
- Quem vê o projeto lê, escreve, edita e encerra. Cada um apaga o que escreveu; quem edita o projeto apaga qualquer item.
- Trechos de log somem 90 dias depois de encerrado. O resto fica, porque é a base de soluções.

## O que falta publicar
Em **Projetos e skills › Falta publicar**, por ambiente, o que já foi mesclado e ainda não está no ar. O SheepDesk não faz deploy.
Quem edita o projeto cadastra o ambiente e diz como saber o que está publicado:

| Jeito | O que está no ar |
|---|---|
| Pela tag | A tag mais recente que casa com o padrão, como `v*` |
| Pela branch do ambiente | O que está na branch, como `production` |
| Marcando à mão | Até onde quem edita o projeto tocou em **Publicado até aqui** |

O **Changelog** nasce dos títulos dos PRs. O rascunho editado fica só no seu computador, até o próximo deploy. Se a promoção
entre branches é feita com squash, o Git não liga os commits antigos ao novo, e a lista mostra como pendente o que já foi: use a
tag ou a marcação à mão. A tela avisa quando percebe isso.

## Servidores do time
Em **Projetos e skills › Servidores**, quem lidera cadastra uma vez endereço, porta, ambiente, pastas de log e tipo e nome do banco.
Usuário, chave, senha e texto de conexão não têm campo e nunca vão para o banco da organização.

- **Importar** copia o cadastro para a sua tela Servidores, com o **seu** usuário e o caminho da **sua** chave. Não conecta. A primeira
  conexão é sua, com a impressão digital para conferir. Confira o endereço: outra pessoa o escreveu.
- Depois vale tudo o que já vale em Servidores: só leitura, uma conexão por vez e o aviso sobre fail2ban e firewall.
- Se o endereço mudar no cadastro, o que você importou não muda sozinho: importe de novo.
- Quem vê o projeto vê o endereço. Se ele não deve circular, não o cadastre.

## Quem vê o quê
- **Todos os membros:** nome, e-mail, papel e data de entrada de cada um.
- **Do time, administradores e tech leads:** quem está no time e os projetos dele.
- **Administradores:** convites, atividade e quem está sem duas etapas.
- **Quem vê o projeto:** as regras dele, quem está revisando cada PR (some em 14 dias) e o resultado do pré-review: quantos
  apontamentos ficaram abertos e os que o autor marcou como não se aplica, com título, arquivo, linha e motivo (some em
  90 dias). O app não envia o diff nem o texto dos apontamentos. Não escreva código nas regras e nos motivos.
- **Quem vê o alcance da skill:** os arquivos, as versões, quem publicou e quem aprovou. Versão que espera aprovação ou foi
  recusada: só quem a publicou e quem decide.
- **Quem vê o projeto:** também o modelo do `.env`, os primeiros passos, os ambientes, os servidores e os incidentes, com o nome de quem
  os abriu, é responsável ou escreveu neles. Quem sai da organização some deles, e o texto fica.
- **Quem vê o projeto:** a receita de Preparar ambiente, com o nome de quem publicou a atual, também depois que a pessoa sai. Quem a
  rodou, o que falhou e a saída dos comandos não saem do computador de cada um.
- **Quem vê o projeto:** que há configurações publicadas, a data, o tamanho e quem publicou. O conteúdo, só os computadores liberados.
- **Quem publica no projeto:** o nome e o código dos computadores que pediram ou têm liberação.
- **Quem enviou e quem recebeu:** a passagem de bastão e as respostas. Os outros administradores e tech leads não veem, a
  menos que ela tenha ido para os líderes.
- **O time, administradores e tech leads:** os dailies do time.
- **Dono do projeto Supabase:** o banco inteiro. Das Configurações da equipe, ele vê tudo menos o conteúdo e os nomes dos arquivos.
- **Quem publica configurações no projeto:** quais versões cada pessoa pôde abrir, também depois que ela sai.
- **Nunca enviado:** quanto tempo ou IA cada um usa, quais skills cada um instalou, o progresso em Entrar no time, o que cada um viu ou
  desligou nos avisos, pastas, código, valores do
  `.env` (a menos que alguém os publique, encriptados, nas Configurações da equipe), conversas com a IA, terminais, bancos, os servidores que cada um usa, com que usuário e chave, e se importou algum. Os avisos de
  colisão com o seu trabalho. Tarefas, commits, trechos de log e resumos de conversa só saem se a própria pessoa os puser em um
  daily, em uma passagem de bastão ou em um incidente.

Cada um confere em **Você › O que a equipe vê sobre você**.

## Problemas comuns
**Esqueceu a senha.** O app não manda e-mail. Quem administra o projeto troca a senha no SQL Editor, com uma senha
temporária combinada com a pessoa:

```sql
update auth.users
   set encrypted_password = extensions.crypt('SENHA-TEMPORARIA', extensions.gen_salt('bf'))
 where email = 'pessoa@exemplo.com';
```

Depois de entrar, a pessoa põe uma senha só dela em **Você › Trocar senha**.

**Perdeu o autenticador.** Confirme por outro canal que é a pessoa e rode:

```sql
delete from auth.mfa_factors
 where user_id = (select id from auth.users where email = 'pessoa@exemplo.com');
```

**Não sobrou administrador.** Em um computador sem conta conectada, abra a montagem e refaça o passo 5 com **o mesmo
nome da organização**. O comando cria um convite de administrador, sem mexer no resto.

**"Este e-mail já tem conta neste projeto".** Use a senha dela. Se ninguém da equipe a criou, o gancho esteve
desligado: apague a conta em Authentication › Users e tente de novo.

**Alguém saiu da equipe.** Remova em **Membros**: o acesso acaba na hora. Para apagar também a conta, use
Authentication › Users. O que a pessoa já tinha clonado continua com ela, e o acesso ao Git é tirado no GitHub/GitLab.
O nome e o e-mail continuam na atividade; para apagá-los, use o SQL Editor na tabela `org_audit`.

**Excluir a organização.** Apague o projeto Supabase, ou a linha dela em `organizations`.

## Atualizar
Quando uma versão do SheepDesk precisar de tabelas novas, o administrador vê um aviso. Copie o SQL em **Ajustes** e
rode de novo no SQL Editor: só entra o que falta, e os dados ficam. Se algo falhar, nada muda. Apps um pouco mais antigos
continuam funcionando.

A **versão 2** acrescenta a revisão de código. Com o banco na versão 1, a fila e os reviews já funcionam; regras,
configuração, "Estou revisando" e o que o autor compartilha do pré-review esperam a atualização.

A **versão 3** acrescenta a biblioteca de skills e o kit. Com o banco na versão 1 ou 2, o resto funciona como antes.

A **versão 4** acrescenta Entrar no time, a passagem de bastão, o daily, o modelo do `.env` e os primeiros passos. Sem ela,
essas telas mostram só um aviso.

A **versão 5** acrescenta Tarefas, Falta publicar, Servidores e Incidentes. Sem ela, essas telas mostram só um aviso. Colisões e
Métricas não dependem do banco.

A **versão 6** acrescenta as Configurações da equipe. Sem ela, o kit mostra só um aviso.

A **versão 7** acrescenta a lista do que trocar quando alguém sai. Com o banco na versão 6, o resto das Configurações da equipe funciona como
antes. Quem saiu antes da atualização não aparece na lista.

A **versão 8** acrescenta a receita de Preparar ambiente no kit. Sem ela, o preparo funciona só com a receita de cada computador.

No Supabase do próprio servidor, o SQL Editor pode usar um papel diferente do que criou as tabelas. O SQL troca para o
dono sozinho. Se não puder, ele diz qual é o papel e não altera nada: rode o mesmo SQL no terminal do banco
(`supabase-db`), com `psql -U PAPEL -d postgres`.

## Limites
- Um computador se conecta a uma organização por vez. Várias organizações no mesmo projeto Supabase aparecem em um
  seletor.
- Com os avisos desligados, o app só lê a organização ao abrir a tela e ao tocar em Atualizar.
- Os avisos dependem do computador ligado e do app aberto ou na bandeja. A cada verificação, no máximo 12 projetos têm a fila
  de PRs consultada; com mais que isso, eles se revezam.
- A organização não aparece no celular.
- As marcas nos arquivos de uma skill (executa, acessa a rede, cita credenciais) e a busca por senhas são pistas, não
  garantia. Leia antes de instalar.
- Excluir um time ou projeto apaga as skills publicadas só para ele, as passagens de bastão e, no caso do time, os dailies. Excluir
  o projeto apaga também os ambientes, os servidores e os incidentes dele, com as soluções.
  Quem sai da organização leva junto o que escreveu em passagens e dailies.
- Por pessoa, até 100 passagens de bastão guardadas; por projeto, até 200 variáveis no modelo do `.env`.
- Configurações da equipe: até 50 arquivos por versão, 1 MB cada e 4 MB ao todo; ficam as 5 últimas versões. Até 10 computadores por
  pessoa.
- Até 10 ambientes por projeto, 200 servidores e 2.000 incidentes por organização, e 200 itens por linha do tempo.
- As tarefas mostram até 300 issues abertas por projeto. O GitHub informa no máximo 100 arquivos por PR na comparação de colisões.
- Daily, tarefa e incidente novos não geram aviso.
- No Linux, a notificação depende do ambiente gráfico. No Windows, só aparece no app instalado, não ao rodar do código-fonte.
- Conferir o gancho faz dois pedidos de cadastro inválidos de propósito. Eles não criam conta, mas aparecem como erro
  no registro do Auth.
