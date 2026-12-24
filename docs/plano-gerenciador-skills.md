# Plano: gerenciador de skills das IAs

Estado: etapas 1 e 2 implementadas (código em `src-tauri/src/agent_skills/` e `src/AgentSkill*.tsx`). Etapa 3 não iniciada.
Publicar e instalar skills da equipe ficou no modo organização: [plano-organizacao.md](plano-organizacao.md).

## O que já existe
A aba **Prompts do app** (antes **Skills**) da Central de IAs edita só as instruções que o próprio SheepDesk usa (review, resumo de PR,
commit e cross-review), guardadas no banco do app. Ela não enxerga as skills do Claude Code, Codex ou Cursor.

## Onde cada IA procura skills
Todas usam o mesmo formato: uma pasta com `SKILL.md` (frontmatter `name` e `description`).

| IA | Pastas (no usuário e no projeto) | Desativar sem apagar |
|---|---|---|
| Claude Code 2.1.355 | `.claude/skills`, só o primeiro nível | `skillOverrides` nas configurações; skill de plugin só desligando o plugin |
| Codex 0.178.0 | `.agents/skills` e `.codex/skills`, com subpastas | `[[skills.config]]` com `enabled = false` no `~/.codex/config.toml` |
| Cursor (cursor-agent 2026.12.15) | `.cursor/skills`, `.agents/skills`, `.claude/skills`, `.codex/skills`, com subpastas | não existe para uma skill só |
| Gemini CLI (não instalado) | `.gemini/skills`, `.agents/skills` | `skills.disabled` / `gemini skills disable`; não testado, ação fora do app |

Fontes: <https://code.claude.com/docs/en/skills>, <https://code.claude.com/docs/en/settings-reference>,
<https://developers.openai.com/codex/skills.md>, <https://cursor.com/docs/skills>,
<https://geminicli.com/docs/cli/using-agent-skills/>, <https://agentskills.io/specification>.

## O que foi confirmado
"Testado" é na CLI instalada, com HOME temporário e sem chamada paga.

**Claude Code**
- Não lê `.agents/skills`, `.codex/skills` nem `.cursor/skills` (testado).
- `skillOverrides` é um objeto de nome para `"on"`, `"name-only"`, `"user-invocable-only"` ou `"off"`. A chave é o
  nome da **pasta**, não o `name` do frontmatter (testado). Local vence projeto, que vence usuário (testado).
- O app grava no `~/.claude/settings.json` para skill global e no `.claude/settings.local.json` para skill de projeto,
  o mesmo arquivo que o `/skills` usa.
- O uso fica em `skillUsage`, no `~/.claude.json`, por nome (testado): não separa projetos.

**Codex**
- Ainda lê `~/.codex/skills` e `.codex/skills`, embora a documentação só cite `.agents/skills` (testado).
- A regra usa `path` até o `SKILL.md`; o caminho da pasta não funciona (testado). A última regra que casa vale.
- No `.codex/config.toml` do projeto a regra não tem efeito (testado): o app grava sempre no do usuário.
- Só o nome e o caminho entram na lista inicial, a menos que `omit_skill_descriptions = false` (testado).
- Só a chamada explícita (`$skill`) fica no histórico (testado).

**Cursor**
- Não há como desligar uma skill só. Existe o ajuste geral "Include Third-Party Plugins, Skills, and Other Configs"
  e o `disable-model-invocation: true` no arquivo, que afeta também as outras IAs que leem a mesma pasta.
- Vem da documentação e do código instalado; não foi executado, porque exige login.
- Não confirmado: registro de uso e onde fica se um plugin está ligado. A tela diz isso em vez de supor.

## Limites conhecidos
- Em cada projeto, só as pastas na raiz são lidas; skills de subpastas de monorepo não aparecem.
- Plugins do Claude importados pelo Cursor e extensões do Gemini não aparecem.
- O peso é estimado em 4 caracteres por token.

## Etapa 1: inventário (só leitura)
- Todas as skills, globais e por projeto, com origem: sua, do projeto, de plugin, sincronizada ou do sistema.
- Quais IAs enxergam cada uma; repetidas e versões diferentes com o mesmo nome.
- Peso no contexto (estimativa pelo nome e descrição) e último uso, quando o histórico local permitir
  (verificar o que cada IA registra).
- Problemas: frontmatter inválido, descrição longa demais, scripts incluídos, links quebrados.

## Etapa 2: gerenciar
- Ligar e desligar pelo mecanismo de cada IA, preservando o resto do arquivo de configuração.
- Criar e editar, com validação.
- Usar em outra IA: cópia ou link simbólico (no Windows, cópia), mostrando antes o que será escrito.
- Remover vai para uma lixeira do app, com desfazer.
- Skills de plugin, sincronizadas e do sistema ficam só leitura.

## Etapa 3: instalar do GitHub
- Repositório e pasta; fixa o commit; mostra todos os arquivos antes; nada é executado.
- Alertas para scripts, rede, leitura de credenciais e texto oculto. O alerta não garante segurança.
- Atualizar mostra o diff antes.

## Fora do escopo
Loja própria, instalação pelo celular e atualização automática de skills.

## Ajuste de nome
A aba antiga passou a se chamar **Prompts do app**, para **Skills** ser a das IAs.
