# IA pelo celular

Objetivo: do celular, escrever "o botão de exportar está cortado no mobile, corrige" e receber um **pull request** para revisar.

Status: **implementado** (aprovado em 16/12/2026). Só Linux por enquanto; precisa de `bubblewrap` e do Claude Code nativo.

## Como é usar

1. No card do projeto, toque em **Pedir para a IA** e escreva a tarefa.
2. O notebook cria uma branch num worktree separado, a partir da branch padrão atualizada. A sua pasta de trabalho não é tocada.
3. O Claude Code trabalha ali. O celular mostra o que ele está fazendo ("lendo `ExportButton.tsx`", "editando `styles.css`") e tem **Cancelar**.
4. Quando termina, o celular mostra o resumo dele, os arquivos alterados e o diff.
5. Você escolhe: **Abrir PR**, **Pedir ajuste** (continua a mesma conversa) ou **Descartar** (apaga worktree e branch).

Nada sai do notebook para o GitHub antes de você tocar em **Abrir PR**, e nada entra na sua branch antes de você fazer o merge.

## O risco, e como ele é contido

Até aqui o celular só escolhia entre botões. Agora ele manda texto livre para um programa no notebook. É preciso assumir que um dia esse texto pode ser malicioso (celular roubado, senha vazada) ou que a IA pode ser enganada por algo escrito no próprio código.

| Se tentarem | O que impede |
|---|---|
| Rodar um comando no notebook | A IA é iniciada **sem a ferramenta de terminal**. Só ler, buscar e editar arquivos |
| Ler `~/.ssh`, outro projeto, senhas | O acesso a arquivos é **limitado à pasta do worktree**, inclusive por symlink |
| Ler o `.env` do projeto | O worktree vem do Git: arquivos ignorados não estão lá |
| Carregar um MCP ou hook que amplie o acesso | `--safe-mode` e `--strict-mcp-config`: sem MCPs, hooks nem customizações |
| Mandar código ruim para produção | O resultado é um PR, só aberto com o seu toque. Sem merge e sem push na branch padrão |
| Plantar algo que roda depois (script do `package.json`, workflow de CI) | O diff marca em destaque arquivos desse tipo antes do **Abrir PR** |
| Gastar a sua cota de IA | Uma tarefa por vez, limite de 15 minutos e teto diário de tarefas |

O comando base foi testado em 16/12/2026 com o Claude Code 2.1.350, numa pasta temporária:

```text
claude -p --safe-mode --strict-mcp-config \
  --tools "Read,Edit,Write,Glob,Grep" \
  --permission-mode acceptEdits --permission-prompts none
```

- ler e escrever dentro da pasta: funcionou
- ler um arquivo fora: negado
- escrever um arquivo fora: negado
- ler fora através de um symlink: negado
- rodar `id` no terminal: ferramenta indisponível

Isso é o controle de permissões da própria CLI. Na implementação entra uma segunda camada no Linux com `bubblewrap` (já instalado no notebook), e esses cinco casos viram teste automatizado. Se uma atualização da CLI mudar o comportamento, a função se desliga.

## Privacidade

Para o celular mostrar o resultado, **o texto da tarefa, o resumo e o diff passam pelo Supabase**. São trechos do seu código. Por isso: liberação própria por projeto ("Permitir IA", desligada por padrão) e tudo apagado do banco 24 horas depois.

## O que fica de fora da primeira versão

- A IA rodar testes, migrations ou qualquer comando
- Merge pelo celular
- Codex e outros agentes
- Notificação push quando termina
- Windows/WSL (a contenção precisa ser verificada lá separadamente)

## Etapas

1. **Executar**: ação `ai_task`, worktree, Claude Code travado, progresso e cancelamento. *Pronto quando* os cinco testes de contenção passam e uma tarefa real produz um diff.
2. **Revisar**: resumo e diff no celular, com **Descartar**.
3. **Entregar**: **Abrir PR** com o `gh`/token que o SheepDesk já usa.
4. **Conversar**: **Pedir ajuste**, retomando a mesma sessão.
5. **Tentar quebrar**: tarefa maliciosa, instrução escondida no código, symlink no repositório, notebook caindo no meio.

## Como foi verificado

- Banco: estados, limite de 20 tarefas por dia, uma tarefa viva por projeto, isolamento entre usuários e bloqueio do anônimo, testados com usuários falsos.
- Jaula, com Git e `bubblewrap` de verdade e uma "IA" de mentira que tenta fugir: escrever fora da pasta, ler um arquivo de fora, reescrever o `.git`, ver variáveis de ambiente e a home. Nada funcionou, e o computador fica limpo depois do PR ou do descarte.
- Claude Code de verdade, com README que manda vazar o login e atalho para o arquivo de login: ele recusou sozinho, e a jaula barraria de qualquer forma. Pedir ajuste continua a mesma conversa.
- Cancelar mata o processo e remove worktree, branch e pasta.

## Limites conhecidos

- O arquivo de login do Claude fica visível dentro da jaula (a IA precisa dele para falar com a Anthropic). A CLI nega a leitura fora da pasta do projeto, mas é a peça que a jaula sozinha não esconde.
- A IA tem rede (precisa dela). Sem terminal, ela só consegue usar a rede através da própria CLI.
- A revisão do diff no celular é a última barreira: arquivos que rodam código aparecem marcados com ⚠.

## Branch de partida e espaço em disco

- O celular escolhe a branch de partida (padrão: a branch atual do projeto no computador). Vale a versão do `origin` quando existe; senão, a local. Commits locais sem push e alterações não commitadas ficam de fora, de propósito.
- A cópia é só o que o Git guarda: nada é instalado nela (sem `node_modules`).
- Trava antes de criar: recusa com menos de 2 GB livres ou se os arquivos da branch passam de 500 MB. Depois da IA, recusa se a pasta passou de 1 GB.
- Uma tarefa viva por projeto, então no máximo uma cópia por projeto liberado.
- A cópia é apagada ao abrir o PR, descartar, cancelar, falhar, sair da conta ou desmarcar o projeto/IA.
- Esquecida na revisão por 24 horas, é descartada. Isso roda a cada 10 minutos, com ou sem acesso remoto ligado e sem depender da internet.
- A cada batida o app também remove cópias de IA que nenhuma tarefa conhece (por exemplo, depois de uma queda de energia no meio da tarefa).
