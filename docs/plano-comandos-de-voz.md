# Comandos de voz

Segurar um atalho, falar e o SheepDesk fazer: "suba os containers do datacenter", "troque o portal para a main", "crie uma tarefa no projeto datacenter com o título…".

Situação: **as três etapas implementadas**, só no Linux (x86_64). O inglês ainda não foi medido com voz de verdade.

## O problema

A transcrição erra nomes. Num sistema anterior, "branch main" virou "brancheman" e o comando se perdeu. Trocar de reconhecedor reduz os erros, mas não os elimina.

A saída é não tratar a transcrição como resposta. O app sabe quais ações, projetos e branches existem, e procura **qual comando possível soa mais parecido** com o que ouviu.

O pior resultado não é "não entendi". É fazer a coisa errada. Toda decisão abaixo prefere perguntar a arriscar.

## Decisões

1. **Segurar para falar.** O microfone só liga com o atalho apertado. Não há palavra de ativação nem escuta contínua.
2. **O áudio fica no computador.** O reconhecedor é o Whisper, rodando local. O áudio vive na memória e some depois da transcrição. Serviço na nuvem fica fora do plano, como opção futura.
3. **Lista fechada.** Um comando só existe se estiver na tabela de ações. Nada do que foi dito vira comando de terminal.
4. **Uma nota por parte.** Ação, projeto e branch são comparados separadamente. Uma parte muito parecida não compensa outra duvidosa.
5. **Empate vira pergunta.** Se dois candidatos ficam próximos, o app mostra os dois.
6. **O efeito decide se há confirmação**, e não só a certeza (tabela abaixo).
7. **A IA é a última tentativa e só escolhe.** Ela recebe o texto e a lista de opções, e devolve um item da lista ou "nenhum". O que ela escolher sempre pede confirmação.
8. **Texto livre é sempre conferido.** Título e descrição não têm lista para comparar. A pessoa vê e edita antes de guardar.

## O caminho de um comando

1. **Apertar:** abre uma janelinha com o nível do microfone. **Soltar:** encerra a gravação. `Esc` cancela. Há um limite de 30 segundos.
2. **Transcrever**, com um texto de dica: verbos dos comandos, nomes dos projetos e apelidos. A dica é curta de propósito, porque listas longas perdem efeito. As branches ficam fora dela.
3. **Achar a ação** pelos verbos e sinônimos ("suba", "sobe", "inicie", "ligue").
4. **Achar o projeto** entre os cadastrados. Sem projeto na frase, vale o que está aberto na tela, e o nome dele aparece na confirmação.
5. **Achar a branch**, só entre as do projeto escolhido.
6. **Decidir:** fazer, confirmar, perguntar entre opções ou dizer que não entendeu.
7. **Mostrar o resultado** na janelinha, com o que foi ouvido e o que foi entendido.

### Comparar pelo som

Cada nome vira um código de som em português: sem acentos, espaços e hífens, com letras de som parecido juntas. Termos comuns em inglês têm regras próprias ("branch", "main", "feat", "fix"). A nota vem da distância entre os códigos.

Cada nome tem várias formas faladas: `feat/fases` é "feat fases", "feat barra fases" ou só "fases"; `erp-dona-rosa` é "erp dona rosa" ou "Dona Rosa".

**Um nome curto que serve para dois é empate, mesmo com nota alta.** "Dona Rosa" serve para `erp-dona-rosa` e para `associacao-dona-rosa`.

### Prova da ideia (27/12/2026)

Doze frases escritas à mão, com erros plausíveis, contra 8 projetos e 38 branches reais. Comparando a **frase inteira**:

- "brancheman" levou à `main` nas duas frases em que apareceu; numa delas, a margem foi pequena e o app pediria confirmação.
- "Pokemon idol para fit fases" levou ao projeto e à branch certos.
- "Me vê uma pizza de calabresa" foi recusada.
- **"Derrube o Dona Rosa" escolheu o `erp` com nota 0,93.** Daí as decisões 4 e 5: a frase inteira esconde a dúvida.

Não é uma medida de acerto. As frases não vieram de áudio, e as regras de "branch" e "main" foram escritas conhecendo o caso.

## O que cada comando pede

| Comando | Com certeza | Com dúvida |
|---|---|---|
| Abrir tela ou projeto, mostrar logs | faz | pergunta |
| Subir containers | faz | pergunta |
| Derrubar ou reiniciar containers | confirma | pergunta |
| Trocar de branch | confirma, com branch atual e nova | pergunta |
| Criar tarefa | mostra para editar | mostra, com o projeto em destaque |
| Começar ou parar o cronômetro | faz | pergunta |

Confirmar é um `Enter` ou um clique. **Não se confirma por voz** nesta versão: um "sim" mal ouvido derrubaria containers.

**Fora:** apagar qualquer coisa, commit, push, merge, abrir PR, comandos em servidores, terminal, `.env`, consultas ao banco e aprovar pedidos da IA.

## O que o código já tem

- **Atalho do sistema:** `quick_note.rs` já registra atalhos, e a biblioteca avisa quando a tecla é solta (`ShortcutState::Released`), sem repetir enquanto está apertada no X11.
- **Janelinha por cima de tudo:** a da anotação serve de modelo.
- **Ações:** `up`, `down`, `restart_service`, `git_switch` e `add_task` existem. Subir pela voz precisa passar pelo mesmo `start()` de `App.tsx`, que trata porta ocupada e oferece vigiar erros.
- **Criar tarefa:** a janelinha da anotação já tem título, descrição e projeto. A voz a abre preenchida.

### O que falta ou precisa de cuidado

- **`git_switch` não verifica se há uma IA ou o ralph trabalhando na pasta.** A checagem já existe em `work_start::free`, usada ao começar um trabalho. A voz a usa e recusa a troca nesse caso. Vale levar a mesma trava para a tela.
- **Mudanças sem commit:** o Git recusa a troca quando ela perderia algo, mas leva as outras mudanças junto. A confirmação diz quantos arquivos estão alterados.
- **Reiniciar o projeto inteiro não existe:** hoje é por serviço. Entra como ação nova ou fica só por serviço; decidir na etapa 1.
- **Wayland:** um programa não escuta o teclado inteiro. Lá, a voz começa por um botão no app.

## Reconhecedor

**Dois modelos ouvem a mesma fala**, pelo whisper.cpp, e o app só age na hora se os dois concordarem:

| Modelo | Tamanho | Papel |
|---|---|---|
| Parakeet TDT 0.6b v3 (q4_k) | 415 MB | primeiro ouvido |
| Whisper small (q5_1), com a dica | 190 MB | segundo ouvido |
| Whisper large-v3-turbo (q5_0) | 574 MB | descartado: mais de 3 s no processador |

Os dois rodam no mesmo pacote do whisper.cpp. Nenhum sozinho bastou; os resultados estão na etapa 0. Arquivos: [Whisper](https://huggingface.co/ggerganov/whisper.cpp) e [Parakeet](https://huggingface.co/ggml-org/parakeet-GGUF).

- **O modelo não vai no instalador.** É baixado quando a pessoa liga a voz, com tamanho à vista e conferência do `sha256`.
- **Processador, não placa de vídeo.** Os instaladores precisam funcionar em qualquer máquina.
- **Memória:** cerca de 460 MB para cada modelo, só enquanto transcreve.
- **Como embutir:** o whisper.cpp 1.9.2 publica programas prontos para Linux e Windows (8 a 9 MB), com versões para cada processador. Isso dispensa compilar. Só o do Linux foi executado; o do Windows teve só o conteúdo conferido. O programa do Parakeet carrega o modelo a cada chamada (cerca de 0,3 s).
- **Gramática: descartada.** Restringir a saída às frases previstas fez "Não derruba o datacenter ainda não" virar "Derruba o datacenter", e "Você viu o e-mail do cliente?" virar "Abre a controle".

## Privacidade

- O áudio não é gravado em disco nem enviado.
- O texto ouvido não vai para o log. A pessoa pode ver os últimos comandos na sessão, e eles somem ao fechar.
- A ajuda da IA (etapa 3) manda **o texto e os nomes de projetos e branches**, nunca o áudio. É opcional e vem desligada.
- Os apelidos aprendidos ficam no banco local e podem ser apagados em Configurações.

## Etapas

### Etapa 0: provar com voz de verdade

Sem mexer no app.

1. Um roteiro de cerca de 40 frases: 30 comandos, com nomes difíceis e pares parecidos, e 10 que **não** são comandos.
2. A pessoa grava cada frase duas vezes: em silêncio e com o barulho normal do ambiente.
3. As frases são separadas antes de olhar os resultados: metade para ajustar as regras, metade só para medir.
4. Medir por modelo, com e sem dica: acerto, pergunta, recusa, **ação errada**, tempo e memória.
5. Provar a compilação no Linux e no Windows.

**Passa se**, na metade reservada:
- nenhuma ação errada aconteceria sem confirmação;
- pelo menos 90% dos comandos chegam ao certo, de primeira ou escolhendo entre opções;
- nenhuma das frases que não são comandos executa algo;
- a resposta sai em até 2 segundos depois de soltar o atalho.

Se o tempo não passar com o turbo, vale o menor modelo que cumpra os outros três. Se nenhum cumprir, o plano para aqui e volta para decisão.

São poucas frases de uma só voz: passar indica que vale construir, e não garante o mesmo acerto para todos. As gravações ficam fora do repositório e são apagadas quando a pessoa pedir.

#### Resultado (27/12/2026)

40 frases, gravadas duas vezes por uma pessoa: 80 gravações. As regras foram escritas olhando só metade das frases e congeladas antes de abrir a outra. Na metade reservada, 30 gravações de comandos e 10 do que não é comando:

| | Parakeet | Whisper small | **Os dois** | Os dois, Whisper carregado |
|---|---|---|---|---|
| Acertou direto | 19 | 18 | **17** | 18 |
| Certo entre as opções | 5 | 8 | **13** | 10 |
| Não entendeu, ou perguntou sem o certo | 6 | 4 | **0** | 2 |
| Fez ou confirmaria a coisa errada | 0 | 0 | **0** | 0 |
| Não era comando e executou | 0 | 0 | **0** | 0 |

A última coluna é a forma que o app usaria: o Whisper fica na memória. Ele transcreve um pouco diferente a cada forma de rodar (só 16 de 40 textos iguais), e o acerto foi de 93%.

| Critério | Resultado |
|---|---|
| Nenhuma ação errada sem confirmação | passou |
| 90% chegam ao certo | passou: 100% e 93% |
| O que não é comando não executa | passou; 2 de 10 viraram pergunta |
| Até 2 s | **no limite:** mediana de 1,9 s com a busca simples e 2,1 s só do Whisper com a busca usada no acerto; pior caso de 5,8 s |

O tempo acima foi medido na bateria. Na tomada, com o código do app e a máquina livre: **mediana de 1,3 s e pior caso de 1,6 s**, carregando os modelos a cada fala. O critério passou na tomada; na bateria, espere cerca de 2 s ou um pouco mais.

O que isso ensina:

- **As travas fazem o trabalho, não a transcrição.** Saiu "Derrubue o datacenter para a branch…" para "Muda o datacenter para a branch…".
- **Duas travas a mais entraram:** palavra que sobra sem explicação vira pergunta ou recusa, e os dois modelos precisam concordar para agir na hora.
- **"Não" no começo cancela** se qualquer um dos dois ouvir.
- **Pergunta-se bastante:** 10 a 13 em cada 30. Parte é ambiguidade real, parte é cautela.
- **Texto livre sai com erros:** "o botão some em tela pequena" virou "botão som em tela pequena". Conferir antes de guardar é obrigatório.

Limites: uma voz, um microfone, 15 comandos diferentes na metade reservada, frases escritas e lidas. Zero erros em 40 gravações ainda é compatível com alguns por cento de erro no uso real.

### Etapa 1: a base (feita)

- Configurações > Comandos de voz: baixar, ligar, trocar o atalho, experimentar e apagar os modelos.
- Janelinha, gravação e transcrição (`src-tauri/src/voice/`, `src/VoiceWindow.tsx`).
- Comandos: abrir telas e projetos, logs, subir e derrubar containers.
- Trocar de branch e criar tarefa são reconhecidos, mas respondem que ainda não estão prontos.

O que ficou diferente do plano:

- **Os modelos são carregados a cada fala**, e não mantidos na memória. A diferença é de décimos de segundo, e o app não segura 800 MB parado nem abre uma porta local.
- **O microfone é o padrão do sistema.** Não há escolha dentro do app.
- **Só Linux.** O programa para Windows existe, mas a gravação e a transcrição não foram provadas lá.
- **As formas de falar um projeto saem do próprio nome** (o começo ou o fim dele), sem lista escrita à mão.
- **Sem projeto na frase**, vale o que está aberto, sempre com pergunta. Se sobrou uma palavra que não é projeto nenhum, o app não usa o aberto no lugar.
- **Reiniciar o projeto inteiro** ficou de fora.

Medido de novo com o código do app, nas 52 gravações que valem para a etapa 1: os 32 comandos chegaram ao certo (15 na hora, 17 perguntando), e as 20 que não são comandos não fizeram nada. As regras já tinham sido vistas contra essas frases, então isto confirma que nada piorou; não é uma medida nova.

Para repetir: os testes `transcreve_gravacoes` e `mede_com_gravacoes`, com as gravações fora do repositório.

### Etapa 2: branches, tarefas e cronômetro (feita)

- **Trocar de branch:** sempre confirma, mostrando a branch atual e quantos arquivos alterados vão junto. É recusada se uma IA ou o ralph trabalha na pasta, conferido ao mostrar e de novo ao trocar. As branches que já estão no computador vêm primeiro; as que só existem no servidor aparecem se nenhuma delas servir.
- **Criar tarefa:** abre a janelinha da anotação preenchida, e nada é guardado sem a pessoa. O texto é o do Parakeet, que escreve melhor frases livres. "Com print" traz o retrato da tela. Um projeto que não ficou claro aparece em destaque. Se já havia algo escrito, o ditado entra no fim da descrição.
- **Cronômetro:** "comece o cronômetro na tarefa…" procura entre as tarefas abertas. Sem dizer qual, mostra as em andamento. "Pare o cronômetro" para na hora.

O que ficou diferente do plano: a trava de IA trabalhando vale só para a voz. Os botões da tela Git e do quadro continuam como eram.

Medido com o código do app nas 80 gravações da etapa 0, agora com as de branch e tarefa. As regras novas foram escritas vendo só a metade de ajuste:

| | Ajuste | Reservada |
|---|---|---|
| Certo, na hora | 6 | 9 |
| Certo, perguntando ou abrindo a tarefa | 24 | 21 |
| Não era comando e não fez nada | 10 | 10 |
| Errou, não entendeu ou perguntou sem o certo | 0 | 0 |

Em tarefa, "certo" quer dizer o projeto certo: título e descrição ainda saem com erros. Em 1 das 8 gravações de tarefa, a palavra "descrição" foi mal ouvida e tudo ficou no título. É a mesma voz de antes, e parte da metade reservada já aparecia nos resultados da etapa 0. O cronômetro não tem gravações: só foi testado com texto.

Um erro da etapa 1 apareceu aqui e foi corrigido: "portal" soa como "para" e era descartado como palavra de ligação.

### Etapa 3: aprender e ajudar (feita)

- **Corrigir o projeto:** "Era outro projeto…" entende a mesma fala com o projeto escolhido, confirma e oferece guardar o nome ouvido como apelido. Apelidos também são criados e apagados em Configurações, e nunca valem para dois projetos.
- **Ajuda da IA:** desligada por padrão. Ligada, mostra um botão quando nada foi entendido. Só o clique envia o texto, os nomes dos projetos e as branches (até 60) do projeto em questão, a quem explica erros nas configurações de IA. A resposta só vale se existir na lista, e ainda é confirmada. Criar tarefa e começar o cronômetro ficam de fora.
- **Inglês:** escolhido em Configurações, separado do idioma do app. Como não foi medido, **nunca age na hora**: sempre confirma.

Falta: gravar frases em inglês e medir, para decidir se ele pode agir na hora; e medir o cronômetro com voz.

## Riscos

| Risco | O que segura |
|---|---|
| Fazer a coisa errada | notas separadas, empate vira pergunta, confirmação pelo efeito |
| Lento no processador | medir antes, modelo menor, carregar ao apertar |
| Instalador que não compila no Windows | provar na etapa 0 |
| Projeto novo com nome difícil | apelido manual em Configurações |
| Muitas branches parecidas | só as do projeto; as mais recentes desempatam a **ordem** das opções, nunca a decisão |
