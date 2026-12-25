# Da tarefa ao PR

Um trabalho começa numa tarefa ou issue e termina num PR mesclado. As peças já existiam; faltava o fio que as liga. Está implementado como descrito abaixo.

## O que existia antes

| Etapa | Onde | O que falta |
|---|---|---|
| Começar | Quadro › "Iniciar com IA" abre a janela de sessão com título, notas e `task_id` | Issues da equipe só criam uma branch, sem IA. Depois de iniciar, a tarefa não mostra que há uma sessão |
| Trabalhar | Sessão de IA em worktree (`ai_agent_sessions`) | Nada |
| Testar | Testes e playbook dentro da sessão | O resultado some ao fechar a tela, e não se sabe em qual código rodou |
| Revisar | Revisão por outra IA (qualquer projeto) e pré-review (projetos da equipe) | A revisão por outra IA não guarda o commit: vale mesmo depois de o código mudar |
| Entregar | `ai_session_create_pr` | O número do PR não é guardado |
| Fechar | "Mesclada" só vale para merge local | PR mesclado no GitHub/GitLab não conclui a tarefa nem oferece limpeza |

Risco encontrado, já corrigido: a limpeza removia o worktree e a branch à força, mesmo com trabalho sem commit ou sem envio.

## Como fica

Um **trabalho** é a sessão de IA com os seus vínculos. Não há uma segunda entidade.

1. **Trabalhando:** a IA está na worktree.
2. **Verificar:** testes e revisão, cada um "ok", "falhou", "desatualizado" ou "não feito".
3. **Sua vez:** você lê o diff e decide.
4. **PR aberto:** CI e revisão, lidos do GitHub/GitLab.
5. **Concluído:** mesclado; concluir a tarefa e limpar.

A etapa é calculada dos fatos, nunca marcada à mão. Cada trabalho mostra **uma** próxima ação em destaque; as outras continuam disponíveis.

## Regras

- **Nada sai do computador sem confirmação:** push e PR mostram antes a branch, o destino, os commits e o texto.
- **Resultado vale para um código:** testes e revisão guardam o commit e o estado da pasta. Mudou, fica "desatualizado".
- **Verificação avisa, não trava:** dá para abrir o PR com teste falhando, com aviso. A exceção é a política da equipe que já exige pré-review.
- **Devolver à IA é um clique,** com o erro ou os achados, na mesma sessão. O texto aparece antes. O app nunca fica em laço automático com a IA.
- **Limpar não perde trabalho:** com mudança sem commit ou commit que não está no remoto nem na base, avisa o que se perde e pede uma segunda confirmação.
- **Concluir a tarefa** quando o PR é mesclado é uma sugestão de um clique. Issue do GitHub/GitLab fecha pelo próprio PR ("Closes #12"), quando a pessoa quiser.

## Como foi feito

- **Onde está:** `work.rs` (dados, código em que vale, etapa, pedidos), `work_clean.rs` (limpeza), `work_ship.rs` (envio e leitura do PR). Na tela, a aba de sessões da Central de IAs: `WorkDetail.tsx`, `ShipDialog.tsx`, `SendBackDialog.tsx`, `CleanupSession.tsx`; `job.ts` tem os tipos e as chamadas.
- **Dados:** a tabela `ai_session_work` guarda um JSON por sessão (issue, PR e último teste). A revisão ganhou a coluna `code`. Sem ela, conta como desatualizada.
- **Código em que vale:** o commit, mais um hash do conteúdo de cada arquivo sem commit. Arquivos acima de 32 MB contam por tamanho e data. O commit feito pela tela mantém os resultados, porque o conteúdo é o mesmo.
- **Só a execução completa vale como "passou".** Uma parte dos testes que falha conta como falha; uma parte que passa não conta.
- **Revisão:** pede correção com achado urgente, alto ou médio. O pré-review da equipe também vale como revisão, se a pasta estiver sem mudança solta.
- **Limpeza:** a recusa está no Rust. O aceite é uma assinatura do que a tela mostrou; se algo mudar, ele deixa de valer. PR mesclado com squash não conta como perda se o commit daqui é o que foi enviado. Na Arena, a conferência vem antes do merge.
- **Pedido à IA:** com o terminal aberto, o texto é colado sem Enter, porque a IA pode ter saído e ali haver um shell. Com ele fechado, a IA abre de novo na mesma pasta.
- **CI:** no GitHub, só o Actions é lido. Outros serviços de CI não aparecem.
- **PR feito por fora:** é reconhecido pela branch, se ela já foi enviada. Um PR encerrado só é ligado se levou exatamente o commit daqui.
- **Resumo do dia:** a pendência aparece só na tela do computador; nada novo vai para o celular nem para o Supabase.

## Depois

- Acompanhar pelo celular.
- Etapas personalizadas por equipe.
- Verificar sozinho quando a IA terminar (hoje, só com o playbook ligado).
