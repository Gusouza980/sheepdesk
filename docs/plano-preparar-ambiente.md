# Plano: preparar ambiente

Depois de clonar e receber as configurações, quem chega clica em **Preparar ambiente**, confere os comandos e acompanha cada passo
até o projeto responder. Quem conhece o projeto monta a receita uma vez.

Estado: **as três etapas estão implementadas** (executar na própria máquina, compartilhar com a equipe e ajudar quando dá errado), testadas
no Linux. Falta o uso real: app aberto, duas contas, Supabase hospedado e Windows.

## O problema

**Entrar no time** já cobre clonar, configurações, `.env`, containers e skills. O resto (instalar dependências, criar o banco, popular
dados) fica em **Primeiros passos**: linhas de texto que a pessoa lê, executa por conta própria e marca à mão. O app não sabe se deu certo.

## O que já existe

| Peça | Onde | O que falta |
|---|---|---|
| Roteiro por projeto e progresso local | `org/onboard.rs`, `OrgJoin.tsx` | Um passo que executa, com resultado |
| Subir containers com saída ao vivo e cancelamento | `compose_run.rs` | Feito: serve para qualquer comando, e parar encerra também o que ficou em segundo plano |
| Sugerir como deixar o projeto no ar num terminal do app | `work_try.rs` | Usar também aqui |
| Rodar no Linux, no Windows ou no WSL | `runner.rs` | Nada |
| Rodar dentro de um serviço (`docker compose exec -T`) | `migrations.rs`, `tests_runner.rs` | Uma função comum |
| Scripts de npm, composer, Makefile e artisan | `scripts.rs` | Instalação de dependências e ordem dos passos |
| Migrations e seed por framework | `migrations.rs` | Virar sugestão de passo |
| Checar um endereço HTTP | `health.rs` | Repetir até responder; aceitar só endereço local, também nos redirecionamentos |
| Programas instalados na máquina | `doctor.rs` | Checar o que a receita pede |
| Recusar texto com cara de senha | `org/work.rs` (`outgoing`) | Nada |
| Kit do projeto, permissões e registro | `supabase-org/migrations/` | Feito: tabela da receita (versão 8 do banco) |

O playbook das sessões de IA (`ai_sessions.rs`) também roda um comando, mas só mostra a saída no fim e não cancela. Não serve de base.

## Como fica

**Quem monta** (kit do projeto, ao lado de Primeiros passos):
1. Clica em **Sugerir pelo projeto**. O app lê os arquivos da pasta e propõe os passos, sem executar nada.
2. Ajusta, reordena e apaga.
3. Testa a receita na própria máquina e publica. Publicar sem testar é permitido, com aviso.

**Quem chega** (Entrar no time, depois de configurações e `.env`):
1. Vê a lista inteira: o comando exato, onde roda e o que cada passo faz.
2. Aprova e acompanha. Cada passo mostra a saída ao vivo, e dá para parar.
3. Se um passo falha, a execução para nele. A pessoa pode tentar de novo, pular ou pedir ajuda à IA.
4. No fim, o app confere o endereço e mostra **Abrir o projeto**.

## A receita

De 1 a 20 passos, em ordem, cada um com um nome e um destes tipos:

| Tipo | O que guarda | Como roda |
|---|---|---|
| Comando | Uma linha que termina sozinha e onde roda: na máquina ou em um serviço | `bash -lc` com o PATH do terminal (nvm), ou `cmd /C` no Windows, na pasta do projeto. Em um serviço, `sh -c` |
| Deixar no ar | Uma linha, como `npm run dev` | Abre num terminal do app e segue para o próximo passo |
| Containers | Nada | O mesmo caminho do botão de subir |
| Esperar responder | Endereço local, status e prazo | Repete a checagem até responder ou o prazo acabar |
| Manual | Um texto | A pessoa faz e marca |

Cada comando pode ter também:
- **Já está feito se:** existe um arquivo ou pasta, como `vendor/`. O passo é pulado na próxima vez. Pasta vazia não conta.
- **Se falhar, tentar por:** repete por até 10 minutos, para o banco que ainda está subindo. Não vale para comando que apaga dados.
- **Apaga dados:** marcado por quem monta, ou pelo app ao reconhecer comandos como `migrate:fresh` e `down -v`.
- **Sistema:** qualquer um, só Linux ou só Windows. No WSL vale Linux.

Os Primeiros passos continuam existindo para o que é só leitura. A receita não os substitui nem os converte sozinha.

## Decisões

1. **Nada roda sem aprovação.** A pessoa vê todos os comandos antes. Abrir a tela, clonar ou receber configurações não executa nada.
2. **A aprovação vale para aquele conteúdo.** Fica guardada na máquina com o hash da receita. Mudou qualquer coisa, precisa aprovar de
   novo, e a tela destaca o que mudou.
3. **O Rust executa o que foi aprovado.** A tela manda só o hash. O app compara com a receita que tem e recusa se for diferente.
4. **Passo que apaga dados pede confirmação própria,** toda vez, fora da aprovação geral. O reconhecimento não pega tudo, e a tela diz isso.
5. **Sem administrador.** Comandos com `sudo` são recusados ao publicar e ao executar. Instalar programas da máquina vira passo manual.
6. **Comando que não termina não trava a receita.** Servidores usam o tipo Deixar no ar. Nos outros, há um prazo por passo, e ao vencer o
   app pergunta se continua esperando ou para.
7. **Sem perguntas no meio.** Os comandos rodam sem entrada. O que precisar de resposta, como um login, é passo manual com botão para
   abrir o terminal.
8. **Sem segredos na receita.** O texto passa pela mesma checagem dos Primeiros passos. Valores vêm do `.env`, que já está na pasta.
9. **A saída fica na máquina.** Nem a equipe nem o banco sabem quem rodou o quê ou o que falhou. Segredos reconhecidos somem do texto
   antes de ir para a IA, e a pessoa vê o que será enviado.
10. **Uma execução por projeto de cada vez.** Fechar o app encerra o passo, que volta como interrompido, nunca como concluído.
11. **Quem edita é quem já edita o kit.** Quem só tem autorização para publicar configurações não edita a receita: são comandos na
    máquina dos outros.
12. **A receita compartilhada fica no banco da organização,** junto do resto do kit (decidido em 28/12/2026). Ajustar não exige commit, e os
    comandos não aparecem em repositório público. Em troca, ela não passa por revisão no PR nem acompanha a branch: é uma por projeto.
13. **Dá para pular um passo que falhou,** com o aviso de que os próximos podem falhar. O passo fica como pulado, nunca como concluído.

## Riscos que continuam

- **Um comando aprovado faz o que quiser** com as permissões da pessoa. Não há isolamento. A defesa é ler antes, e o app não deve
  sugerir que a receita é segura por vir da equipe.
- **`npm install` e `composer install` executam código do repositório** e das dependências, mesmo com uma receita de aparência simples.
- **Quem controla o banco da organização pode alterar a receita.** A pessoa veria o conteúdo alterado e teria de aprová-lo. Assinar com as
  chaves das configurações da equipe fecharia essa brecha, mas obrigaria a liberar cada computador antes. Fica para depois.
- **"Já está feito se" olha só se o arquivo existe,** não se está atualizado. A opção **Rodar tudo de novo** ignora essa checagem.

## Etapas

### Etapa 1: executar na própria máquina
Tipos de passo, execução com saída ao vivo, cancelar, retomar do passo que falhou, aprovação por hash e sugestões a partir do projeto. A
receita fica no banco local. Já serve para refazer um ambiente quebrado, mesmo sem organização.

**Pronto quando:** um projeto Laravel com Docker e um Node sem Docker vão do clone ao endereço respondendo, no Linux.

**Como ficou:** botão **Preparar ambiente** no alto do projeto e na busca de comandos. Código em `src-tauri/src/setup/` (`recipe.rs`: regras
e sugestões; `drive.rs`: andamento; `mod.rs`: execução) e `src/Setup*.tsx`. Testado com projetos reais, com a receita sugerida: um Node com
Vite e um Laravel novo em container, os dois do clone à resposta. Falta usar na janela real do app e no Windows. No WSL, parar um passo pode
deixar vivo o processo de dentro da distro.

### Etapa 2: compartilhar com a equipe
Banco na versão 8, publicar pelo kit, passo novo em Entrar no time, comparação quando a receita muda e registro de quem publicou.

**Pronto quando:** outra pessoa, com outra conta, prepara o projeto sem digitar comando, e uma receita alterada pede nova aprovação.

**Como ficou:** migração `20270117000000_recipes.sql` (tabela `org_kit_recipes`), `org/recipes.rs`, `TeamRecipe.tsx` (kit) e o passo em
`OrgJoin.tsx`.
- A receita da equipe é copiada para a do computador quando a pessoa não tem uma própria, ou não mexeu na que veio da equipe. Copiar não
  aprova nem executa. Quem ajustou a sua decide quando trocar.
- O conteúdo passa pelas mesmas regras ao publicar e ao receber. Receita fora das regras, ou de uma versão mais nova do app, não aparece
  para aprovar.
- Duas pessoas publicando ao mesmo tempo: a segunda é avisada e precisa ver a primeira. O banco guarda só a receita atual, sem histórico
  do conteúdo; a atividade da organização registra quem publicou e quando.
- Quem já tem o ambiente funcionando pode marcar o passo como feito. A marca vale só para aquela receita.

### Etapa 3: quando dá errado
Pedir ajuda à IA com o passo e a saída, checar antes os programas que faltam e avisar em Para você que a receita mudou para quem já a usou.

**Como ficou:** `setup/needs.rs` (programas), `setup/help.rs` (pedido à IA) e o tipo `Recipe` em `org/inbox.rs`.
- **Programas:** são procurados pelo mesmo shell que roda os passos. O que já está feito ou é de outro sistema não conta. É um aviso, não um
  bloqueio: um passo anterior pode instalar o que falta. Versões e programas de dentro dos containers não são conferidos.
- **Ajuda da IA:** usa a janela de Explicar com IA, com o texto à vista e editável antes do envio. Saem dele os valores secretos do `.env`
  da raiz, e-mails, pastas do usuário e o que parece senha. Não pega tudo. A resposta não altera a receita.
- **Aviso:** uma vez por versão, só para quem já aprovou uma receita da equipe naquela pasta. Quem publicou não recebe.

## Testes

- **Aprovação:** hash diferente, receita trocada entre ver e executar, e `sudo` escondido no meio da linha.
- **Execução:** falha no segundo passo, cancelamento que encerra também os processos filhos, app fechado no meio, saída muito grande,
  comando que pede resposta e processo deixado em segundo plano.
- **Endereço:** só `localhost` e `127.0.0.1`, inclusive depois de redirecionamento.
- **Banco:** quem não edita o kit não publica, projeto de outra organização não aparece, e a versão 7 passa para a 8 sem perder dados.
- **Windows:** `cmd /C` e WSL, no app aberto e não só nos testes automáticos.

## Fora desta versão

Rodar sozinho depois do clone, passos em paralelo, instalar programas da máquina, receitas por perfil (backend, frontend), preparar
servidores e começar pelo celular.
