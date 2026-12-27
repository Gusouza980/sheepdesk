# Plano: modo organização

Estado: etapas 0 (idiomas), 1 (base), 2 (revisão de código), 3 (biblioteca de skills e kit), 4 (entrada de gente nova, bastão
e daily) e 5 (tarefas, colisões, entrega, servidores, incidentes e métricas) implementadas. A etapa 1 está em uso em um Supabase no próprio servidor (Coolify), e ainda não foi testada em um
projeto hospedado. A etapa 2 foi testada com Postgres, Auth e PostgREST locais e com GitHub e GitLab simulados, ainda não com
repositórios reais. As etapas 3 e 4 foram testadas com Postgres, Auth e PostgREST locais. A etapa 5 também,
com GitHub e GitLab simulados e sem conectar em servidor nenhum.
Montagem: [organizacao.md](organizacao.md).

## Decisões já tomadas
- Público: **times em geral**, em um app distribuído publicamente. Nada pode presumir o jeito de trabalhar de um time
  específico. Cada organização usa a própria infra, sem serviço hospedado nem cobrança.
- Dados compartilhados num projeto Supabase da organização, mantido por um administrador.
- O tech lead vê PRs, tarefas e o que o dev compartilha. Nunca tempo cronometrado nem uso de IA por pessoa.
- GitHub e GitLab, com o mesmo comportamento.
- Interface em **português e inglês** desde o início (computador, celular, avisos e documentação de instalação).

## Princípios
1. **O Git continua sendo a verdade.** PR, aprovação e proteção de branch ficam no GitHub/GitLab. O SheepDesk
   organiza e acelera, e quem não usa o app continua vendo comentários e reviews normais.
2. **Pessoal e equipe são separados.** A organização é uma segunda conexão. O acesso remoto pessoal (celular,
   acesso total, diffs, servidores) continua no Supabase de cada um, porque o administrador da organização
   enxerga tudo o que estiver no banco dela.
3. **O dev vê o que sai da máquina dele.** Nada é compartilhado por padrão fora dos projetos da equipe, e há uma
   tela "O que a equipe vê sobre mim".
4. **Credenciais não se compartilham.** Token do Git, chave SSH, chave de API e senha de banco são de cada pessoa.
   As credenciais de desenvolvimento que o time já divide podem ir, encriptadas, nas
   [Configurações da equipe](plano-configuracoes-da-equipe.md).
5. **Sem a organização, o app é o mesmo de hoje.** Sem internet, mostra o último estado lido.

## Para times em geral
O que era suposição sobre um time vira configuração, sempre com um padrão que funciona sem mexer em nada:

| Varia entre times | Configuração | Padrão |
|---|---|---|
| Quem revisa | só leads, qualquer dev ou donos por pasta (lê o `CODEOWNERS`) | qualquer dev |
| Pré-review da IA | desligado, recomendado ou obrigatório para pedir revisão | recomendado |
| Rigor | severidades que impedem pedir revisão; limite de tamanho de PR | nada impede |
| Papéis | administrador, lead e dev; permissões por time | quem cria é administrador |
| Tarefas | quadro do app, issues do GitHub/GitLab ou só o link externo (Jira etc.) | issues |
| Skills | publicação livre ou com aprovação | com aprovação se tiver script |
| IA | cada pessoa usa a que tiver; o time pode limitar os provedores | livre |

Exigências que vêm de ser público:
- **Montar a organização sem ajuda:** assistente que confere cada passo do Supabase (tabelas, contas, convite) e
  diz o que falta. Se isso for difícil, o time desiste antes de ver valor.
- **Funciona pela metade:** um time de 3 ou de 80, com uma ou várias organizações por pessoa. Lead sem IA e dev
  sem Docker precisam conseguir usar.
- **Versões diferentes no mesmo time:** o banco da organização aceita apps um pouco mais antigos e avisa quem
  precisa atualizar; atualizar o banco não pode derrubar quem não atualizou.
- **Plataformas:** Linux e Windows com o mesmo nível de teste. Sem build de macOS, muitos times ficam de fora.
- **GitHub Enterprise e GitLab próprio**, não só os serviços públicos. Bitbucket e Azure DevOps ficam para depois.
- **Idioma:** português e inglês, feito na etapa 0.
- **Limites do Supabase:** medir quanto um time consome e dizer a partir de qual tamanho o plano gratuito não basta.
- **Privacidade e responsabilidade:** documento claro do que é guardado, exportar e apagar os dados de uma pessoa,
  e licença do app definida.

## Base (sem ela nada funciona)
- **Organização, membros e papéis:** administrador (infra e membros), tech lead (padrões, aprovação de skills,
  regras) e desenvolvedor. Uma pessoa pode liderar um time e ser dev em outro.
- **Times:** agrupam pessoas e repositórios.
- **Convite:** ligado a um e-mail, com validade e uso único; só convidado consegue criar conta. O app não manda
  e-mail: gera um texto para enviar por fora (ver "Como ficou a etapa 1").
- **Projetos da equipe:** identificados pelo endereço do repositório (normalizado, SSH e HTTPS), nunca pela pasta.
  Cada membro liga a própria pasta local ou clona pelo app.
- **Segurança:** RLS por organização e time, verificação em duas etapas exigível, remoção de membro com efeito
  imediato e auditoria de ações administrativas.

## 1. Code review (o maior ganho)

### Para o desenvolvedor
- **Pré-review antes de abrir o PR:** a IA revisa a branch com as regras do time. O dev corrige, ou marca
  "não se aplica" com o motivo, e o lead vê isso junto do PR. É o que mais reduz o trabalho do lead.
- **Descrição pronta:** o que mudou, como testar e a tarefa ligada.
- **Checklist do que foi pedido:** cada comentário vira um item, abre o arquivo na linha, pode ser corrigido com
  IA e marcado como resolvido ao subir o commit.
- **Situação clara:** quem pegou o review e desde quando.

### Para o tech lead
- **Fila de revisão do time:** todos os PRs dos repositórios, ordenados por urgência: idade, tamanho, CI,
  quantas rodadas, se o pré-review foi feito. "Estou revisando" evita trabalho dobrado.
- **Review assistido:** a IA propõe, o lead aceita, edita ou descarta e acrescenta os seus. Envia como review de
  verdade, com comentários **na linha** e aprovar ou pedir mudanças. (Hoje o app só posta um comentário geral.)
- **Só o que mudou:** na segunda rodada, o diff desde o último review e o estado de cada apontamento.
- **Sinais de risco:** migração de banco, autenticação, dependência nova, PR grande, teste ausente.
- **Distribuição:** sugestão de revisor por quem mexeu nos arquivos e pela carga atual, para o lead não ser o
  único revisor.

### Ciclo de aprendizado
- Um comentário do lead vira **regra do time** em um clique. A regra entra no prompt de review e, se quiserem, no
  `CLAUDE.md`/`AGENTS.md` por PR, para a IA do dev já escrever certo.
- **Problemas que se repetem** por repositório (não por pessoa): mostra o que merece regra, teste ou conversa.

## 2. Compartilhamento de conhecimento
- **Biblioteca de skills da equipe:** publicar a partir do gerenciador de skills, com versões, quem publicou e
  aprovação do lead. Instalar e atualizar mostrando o diff; marcar skills obrigatórias por repositório.
  A aprovação vale para um conteúdo exato (hash); skill com script tem destaque, porque roda na máquina de todos.
- **Kit do repositório:** regras de IA, prompts de review e commit, snippets e runbooks, requisições HTTP,
  configuração de MCP sem segredos e o modelo do `.env` (só os nomes das variáveis).
- **Base de soluções:** relatórios de investigação e de bugs resolvidos, pesquisáveis, e sugeridos quando um erro
  parecido aparece.

## 3. Entrada de gente nova
"Entrar no time" clona os repositórios, sobe os containers, pede os valores do `.env` que faltam, instala as
skills e regras e mostra uma lista de primeiros passos. Reaproveita quase tudo que o app já faz e transforma um
ou dois dias de configuração em um roteiro.

## 4. Trabalho do dia a dia
- **Passar o bastão / pedir ajuda:** o dev envia um pacote com branch, resumo do problema, erro, o que já tentou
  e, se quiser, a conversa com a IA resumida. Quem recebe abre o projeto já no ponto. O app mostra o conteúdo
  antes de enviar e remove segredos.
- **Aviso de colisão:** duas pessoas com branches mexendo nos mesmos arquivos, detectado pelos PRs e branches
  enviados, antes do conflito.
- **Tarefas da equipe:** quadro por repositório, responsável e PR ligado. Se o time já usa issues do
  GitHub/GitLab ou Jira, sincronizar em vez de criar um segundo lugar.
- **Daily do time:** cada um publica o próprio resumo (gerado e editável) com bloqueios. O lead lê numa tela só.
- **Resumo do dia do lead:** reviews parados, PRs sem revisor, bloqueios e CI quebrado na branch principal.

## 5. Entrega e produção
- **O que falta publicar:** PRs mesclados e ainda não implantados, por ambiente, com o changelog.
- **Servidores do time:** endereço, pastas de log e banco cadastrados uma vez; cada pessoa usa a própria chave.
- **Incidente:** juntar logs, investigação, responsável e correção num registro que vira item da base de soluções.

## Métricas
Só de fluxo do time: tempo até o primeiro review, tempo até o merge, rodadas por PR e tamanho dos PRs. Sem
ranking nem número por pessoa.

## Arquitetura
- Tabelas novas com `org_id`, em migrações próprias; o SQL de instalação da organização é separado do pessoal.
- No app, a conexão "Organização" ao lado do acesso remoto, com login e versão de esquema próprios.
- Um PR aparece para todos a partir do Git; no Supabase ficam só os metadados do time (quem pegou, pré-review,
  apontamentos, regras). Apontamentos podem citar trechos de código, e isso precisa estar dito aos membros.
- IA sempre na máquina e na assinatura de quem pede.
- Avisos: o computador de cada um verifica e avisa ali mesmo (precisa estar ligado). Celular fica para depois. Envio
  pelo servidor exigiria uma Edge Function; fica para depois.
- Comentários na linha são diferentes no GitHub e no GitLab: criar uma camada comum antes das telas.

## Como ficou a etapa 1
O que foi decidido ao implementar, e o que mudou em relação à proposta:

- **Cadastro ligado, com gancho.** O gancho só roda se o cadastro público estiver ligado, então ele fica ligado e
  quem barra é o gancho. Se ele for desligado por engano, uma conta estranha existe, mas não vê nem faz nada: o que
  dá acesso é ser membro, e só se vira membro entregando um código de convite.
- **Código no lugar do e-mail.** O e-mail padrão do Supabase não chega a quem está fora do projeto. O código tem 128
  bits, vale de 1 a 30 dias, serve uma vez, só para aquele e-mail, e o banco guarda apenas o hash.
- **Primeiro administrador pelo SQL Editor.** Só o dono do projeto Supabase consegue; é também a recuperação quando
  não sobra nenhum administrador.
- **Papéis:** administrador, tech lead (times e projetos de toda a organização, sem mexer em pessoas) e
  desenvolvedor. Além disso, qualquer um pode liderar um time: cuida dos desenvolvedores e dos projetos dele.
- **Papel lido do banco a cada pedido,** nunca do token: remover alguém vale na hora.
- **Gravar só por funções do banco.** As tabelas são de leitura, com RLS; cada mudança passa por uma função que
  confere o papel e registra na auditoria.
- **Projeto sem time fica fechado.** Ao excluir um time, os projetos só dele não abrem para todos.
- **Porta fora da identidade do repositório:** o mesmo servidor usa portas diferentes em SSH e HTTPS.
- **Uma conexão por computador.** O banco aceita várias organizações no mesmo projeto Supabase e o app alterna entre
  elas; organizações em projetos diferentes, só uma por vez.
- **Sem laço em segundo plano:** o app lê a organização ao abrir a tela, ao atualizar e depois de cada mudança. (Mudou com os
  avisos, abaixo.)

## Como ficou a etapa 2
- **Uma camada para os dois serviços** (`forge_review.rs`): fila, conversas, veredito e envio com a mesma cara. No GitHub o
  envio é uma chamada só; no GitLab são rascunhos publicados juntos, apagados se algo falhar no meio.
- **A vez é calculada, não guardada:** aguardando, nova rodada, mudanças pedidas ou aprovado saem do que o GitHub ou o
  GitLab dizem. Nada disso vai para o banco da organização.
- **O banco guarda quatro coisas:** configuração, regras, quem está revisando e o resultado do pré-review.
- **Token só para servidor configurado.** O endereço do projeto é escrito por outra pessoa, então não decide para onde vai
  um login.
- **Regras são dado, não ordem:** entram no pedido à IA delimitadas, como critério.
- **O obrigatório vale dentro do app.** Quem abre o PR por fora não é impedido; a fila mostra "sem pré-review".
- **Ficou para depois:** sugestão de revisor pela carga, problemas que se repetem por repositório, regras no
  `CLAUDE.md`/`AGENTS.md` por PR (hoje é copiar e colar), comentar em linha removida e a fila no celular.

## Como ficou a etapa 3
- **O pacote é conferido duas vezes** (`agent_skills/pack.rs`): ao publicar e de novo ao instalar, porque o servidor também
  não é confiável. Caminho fora da pasta, nome reservado do Windows, nomes que só diferem por maiúsculas, tamanho e hash
  diferente do anunciado recusam a instalação. O banco repete as conferências de caminho e limites.
- **Quem diz se executa código é o banco**, pelos arquivos e pelo `SKILL.md`, não o app de quem publica.
- **Aprovação padrão: só as que executam código.** Texto também pode orientar mal a IA, por isso a versão nova da skill de
  outra pessoa sempre espera, e quem instala vê tudo.
- **O que está instalado fica no computador** (tabela `org_skill_installs`). A equipe não sabe quem instalou o quê, então o
  app não mostra a ninguém quem está desatualizado.
- **A skill instalada é uma pasta comum:** ligar, desligar, remover e desfazer são os do gerenciador.
- **Kit = skills com versão e regras.** Quem vê o projeto precisa ver a skill, então a de um time só entra em projeto que é
  só dele. O kit fica no banco; no repositório vai só o bloco de regras, com prévia e sem commit.
- **Ficou para depois:** prompts de review e commit, snippets e runbooks, requisições HTTP, MCP e modelo do `.env` no kit;
  arquivo do kit no repositório; assinatura de quem publica.

## Como ficou a etapa 4
- **O roteiro é calculado, não gravado.** O app olha a pasta, o `.env`, o Docker e as skills a cada abertura. Só o que a pessoa
  marca à mão fica guardado, no computador dela.
- **O endereço do projeto é tratado como dado hostil:** o app o remonta a partir de servidor e caminho e só aceita HTTPS e SSH.
- **Valor do `.env` não tem onde entrar:** a tabela só tem arquivo, nome e descrição, a função recusa campo a mais e a descrição
  com cara de segredo não passa. Um segredo que não pareça um ainda passa pela descrição.
- **Prévia presa ao conteúdo:** o que é gravado no `.env` ou enviado na passagem é o que a pessoa viu; se mudou, o app pede para
  ver de novo.
- **Segredos na passagem e no daily são sempre ocultados**, sem opção de enviar assim mesmo.
- **Conteúdo de passagens e dailies não fica no computador de quem lê** nem entra no registro de atividade. Só a lista de
  passagens, com títulos, fica guardada junto com o resto da organização.
- **Prazos:** passagem, 30 dias depois de encerrada ou 90 depois de enviada; daily, 30 dias. Vencido, ninguém mais lê, e a linha
  sai do banco na próxima escrita.
- **O rascunho do daily não é o resumo pessoal:** usa só projetos que o time escolhido vê e deixa de fora horas, contagens, uso de
  IA e commits de outras pessoas.
- **Ficou para depois:** anexos e diff na passagem, exportar os dados da pessoa em um arquivo, resumo do dia do
  lead e o roteiro para a organização inteira de uma vez.

## Como ficaram os avisos
- **Uma caixa em vez de uma lista de eventos.** "Para você" é calculada a cada leitura a partir do estado atual
  (`org/inbox.rs`): o que foi resolvido some sozinho, e não há fila de eventos para sincronizar.
- **Sem migração.** As respostas novas são lidas direto da tabela, com o RLS que já existia: só quem respondeu e quando, nunca o
  texto. O banco continua na versão 4.
- **O que foi avisado ou visto fica só no computador** (`org_alerts`), separado por servidor, organização e conta, e some ao sair
  ou ser removido. A equipe não sabe quem viu o quê.
- **Cada fonte tem a sua primeira leitura.** Um projeto novo, um login de Git recém-feito ou uma pasta recém-ligada não despejam
  notificações.
- **Poucas consultas:** a organização é relida por inteiro a cada 30 minutos e, no meio, só passagens, respostas e quem está
  revisando. Nos PRs, primeiro a lista; o resto só do que mudou, com uma leitura completa por hora. Para em um quinto do limite.
- **O silêncio adia, não descarta.** Um tipo desligado é descartado e não volta ao ser religado.
- **Notificação pelo sistema, não pela janela** (`notice.rs`): a do WebKit no Linux depende de uma permissão que o app não pede.
- **As 13 abas viraram 6 grupos,** com as mesmas telas dentro.
- **Ficou para depois:** aviso no celular, daily novo, menção em comentário de PR, CI quebrado no próprio PR e mais de uma
  organização ao mesmo tempo.

## Como ficou a etapa 5
- **Tarefas: issues ou link, sem quadro próprio.** O quadro do app criaria um segundo lugar para manter e uma segunda verdade. Só a
  escolha de onde acompanhar fica no banco; as issues são lidas na hora, com o login de cada um.
- **Escrita no Git relê antes de gravar.** Se os responsáveis mudaram ou a issue foi fechada, o app para e mostra o estado novo.
- **Começar uma tarefa nunca descarta trabalho:** com mudanças sem commit ou fora de uma branch, recusa. Se a branch já existe,
  aqui ou no remoto, troca para ela.
- **Colisão sai da leitura que a caixa já fazia:** os arquivos dos PRs vêm na mesma consulta da fila. O trabalho local é comparado só
  no computador da pessoa. Na caixa, é o nível mais baixo, no máximo 5 por projeto, e nunca vira notificação.
- **O que está no ar** é tag, branch ou marcação à mão. A conta segue a linha principal da branch de origem; promoção com squash
  quebra a ligação, e a tela avisa.
- **Servidor do time é dado hostil:** endereço, porta, pastas e banco são validados no banco, ao cadastrar e de novo ao importar. Nada
  que comece com `-`, tenha espaço ou caractere de shell passa. Importar não conecta nem libera o servidor para a IA.
- **Incidente encerrado é do time.** Se a pessoa sai, o texto fica sem o nome dela. Passagens e dailies continuam saindo junto.
- **Base de soluções por palavras em comum,** sem extensão no Postgres e sem IA. Sinônimos e erros de digitação não casam.
- **Métricas não têm como mostrar pessoas:** o autor serve só para contar se há pelo menos 3 e é descartado no Rust, antes de chegar à
  tela. Mediana, mínimo de 5 PRs, robôs de fora, nada gravado.
- **Ficou para depois:** quadro do app, mover tarefas entre colunas, aviso de incidente ou tarefa nova, atualizar quem já importou
  um servidor, e evolução das métricas no tempo.

## Etapas
| Etapa | Entrega | Por que nesta ordem |
|---|---|---|
| 0 (feita) | Idiomas: separar os textos do app, do celular, dos avisos e das mensagens do Rust; detectar e escolher o idioma | Toda tela criada depois já nasce nos dois |
| 1 (feita) | Base: organização, papéis, convite, times e projetos | Tudo depende disso |
| 2 (feita) | Fila de revisão, pré-review, review na linha e checklist do dev | Maior dor e uso diário |
| 3 (feita) | Biblioteca de skills, regras do time e kit do repositório | Reaproveita o gerenciador de skills |
| 4 (feita) | Entrada de gente nova, passar o bastão e daily | Valor alto, depende do kit |
| Avisos (feita) | Caixa "Para você" e notificações no computador | Sem aviso, o pedido espera até alguém abrir a tela |
| 5 (feita) | Tarefas da equipe, colisões, entrega, servidores, incidentes e métricas | Só depois de o time usar o resto |

Primeira versão para uso real: etapas 1 e 2 mais a biblioteca de skills, com as configurações acima no padrão.
Validar com times diferentes antes da etapa 4.

## Fora do escopo
Chat, substituir GitHub/GitLab/Jira, monitorar a atividade das pessoas, cobrança e serviço hospedado.

## Riscos
- Uma função de equipe só vale se o time inteiro instalar o app; por isso o que sai dele (comentários, reviews,
  regras) precisa servir a quem não usa.
- Vazamento entre organizações ou times por erro de RLS: testes de isolamento obrigatórios em cada tabela.
- O administrador do Supabase da organização lê todo o banco.
- Skill maliciosa ou descuidada se espalhando pela equipe.
- O app hoje identifica projetos pela pasta local; a identidade por repositório toca várias telas.
- Falta testar em uso real boa parte do que já foi entregue, e no Windows.

## Decisões em aberto
1. Código aberto ou fechado? O repositório é público hoje; torná-lo privado quebra a atualização automática, que
   baixa das releases dele, e pede outro lugar para os instaladores e outra forma de assinar o Windows e as builds.
2. macOS entra quando?

Resolvida: o convite usa o gancho "Before User Created" do Supabase Auth, que existe no plano gratuito.

## Antes de publicar para outros
Validar com dois ou três times diferentes (um no GitHub, um no GitLab, um com Windows), porque um time só esconde
o que é hábito dele.
