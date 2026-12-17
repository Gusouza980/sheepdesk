# Prova de conceito: ações remotas

Objetivo: do celular, na rua, **subir o datacenter no computador de casa e acompanhar até ficar no ar**.

Se isso funcionar bem, o resto (IA remota, equipe) é construído em cima da mesma base.

## O que entra e o que fica de fora

| Entra | Fica de fora por enquanto |
|---|---|
| Login com uma conta (a sua) | Equipe, organizações, convites |
| Ver se o computador está online | Sincronizar tarefas, snippets etc. |
| Ver os projetos liberados e se estão no ar | IA remota (etapa seguinte) |
| Subir, derrubar, reiniciar um serviço | Terminal ou comando livre |
| Acompanhar o progresso e cancelar | Notificação push |
| Ver as últimas linhas de log | App nativo nas lojas |

## As peças

1. **Supabase**: login, três tabelas e regras de acesso (RLS).
2. **Agente no SheepDesk**: um módulo Rust que avisa "estou online", pega os pedidos pendentes e executa.
3. **PWA**: uma página para o celular, com três telas. Pode morar em `web/` neste repositório.

## Tabelas

```text
machines                      um computador com o SheepDesk
  id          uuid
  owner_id    uuid            usuário dono
  name        text            "PC de casa"
  last_seen   timestamptz     online = visto nos últimos 30 s

remote_projects               só os projetos que você marcou como "acessível remotamente"
  id          uuid
  machine_id  uuid
  owner_id    uuid
  name        text            "datacenter"
  services    jsonb           [{ "name": "php", "state": "running" }]
                              (nenhum caminho de pasta, nenhuma variável de ambiente)

commands                      a fila
  id          uuid
  machine_id  uuid
  owner_id    uuid
  project_id  uuid
  action      text            up | down | restart_service | logs
  service     text null
  status      text            pending | running | done | failed | cancelled | expired
  progress    text null       "Construindo scheduler · passo 19/27"
  result      text null       erro ou últimas linhas de log
  created_at  timestamptz     preenchido pelo banco
  expires_at  timestamptz     created_at + 2 min, preenchido pelo banco
  cancel_requested boolean
```

## O caminho de um pedido

```text
celular   insere { action: "up", project: datacenter }          status: pending
   │
computador  reivindica o pedido (update ... where status = 'pending'
   │         and expires_at > now(), atômico)                   status: running
   │
   ├─ confere: o projeto está liberado aqui? a ação está na lista?
   ├─ chama a mesma função do botão "Subir"
   ├─ a cada ~2 s grava o passo atual em `progress`
   ├─ lê `cancel_requested` e, se for o caso, cancela
   │
computador  grava o resultado                                   status: done | failed
   │
celular   mostra "datacenter no ar"
```

## Regras de segurança

- **Lista fechada de ações**, conferida no Rust. O que vem do banco nunca vira linha de comando.
- **Projeto é resolvido localmente.** O pedido traz um UUID; o computador traduz para a pasta usando o próprio SQLite. `service` só é aceito se existir no compose daquele projeto.
- **Desligado por padrão**, em dois níveis: a função inteira e cada projeto.
- **RLS em todas as tabelas** por `owner_id`, com testes tentando ler e escrever como outro usuário.
- **Pedido expira em 2 minutos**, pelo relógio do banco.
- **Sessão do computador no cofre do sistema**, usando o `secrets.rs` que já existe. No app só vai a chave pública do Supabase, nunca a `service_role`.
- **Logs podem conter segredos.** A ação `logs` tem um liga/desliga próprio por projeto e o resultado é apagado depois de 1 hora.

## O que muda no SheepDesk

| Onde | Mudança |
|---|---|
| `src-tauri/src/remote/` (novo) | login, heartbeat, leitura da fila, execução |
| `src-tauri/src/lib.rs` | extrair `down` e `restart_service` para métodos de `App`, como o `up` já é, para botão e agente usarem o mesmo código |
| `src-tauri/src/compose_run.rs` | permitir um segundo ouvinte do progresso (hoje só emite para a janela) |
| `src-tauri/src/logs.rs` | separar a leitura das últimas linhas do comando Tauri |
| Janela e bandeja | **com o acesso remoto ligado, fechar a janela precisa minimizar para a bandeja.** Hoje o app pode encerrar ao fechar, e o computador ficaria offline |
| Configurações | tela "Acesso remoto": entrar, nome da máquina, projetos liberados |

Para a prova de conceito o computador **consulta a fila a cada 2 ou 3 segundos**, por HTTPS, com o `ureq` que o projeto já usa. Trocar por Supabase Realtime (WebSocket) vem depois e não muda as tabelas.

## Etapas

1. **Tabelas e RLS**, testadas sem app nenhum.
2. **Computador online**: login no SheepDesk e heartbeat. *Pronto quando* a linha em `machines` atualiza sozinha.
3. **Primeiro pedido**: só `up`. *Pronto quando* um insert feito à mão sobe um projeto de teste.
4. **PWA**: login, lista de projetos, botão Subir com progresso. *Pronto quando* funciona no celular pelo 4G.
5. **Completar**: `down`, `restart_service`, `logs`, cancelar.
6. **Tentar quebrar**: PC desligado, internet caindo no meio do build, pedido duplicado, pedido expirado, outro usuário.

A etapa 4 é o momento de decidir se a ideia se paga, antes de investir no resto.

## Como isso vira IA remota depois

Entra uma ação nova, `ai_task`, com o texto da tarefa. O computador abre uma sessão em worktree (o SheepDesk já faz isso) e devolve o andamento pela mesma fila. O que é realmente novo ali: perguntas do agente voltando para o celular, aprovações e notificação push. E merece um desenho de segurança próprio, porque o texto passa a chegar a um agente que executa comandos.

## Decisões suas

1. **Onde hospedar o Supabase?** Sugiro o Supabase Cloud, num projeto novo, separado dos que você já tem. Antes de criar eu confiro se cabe no plano gratuito. Existe a opção de rodar o Supabase na sua VPS da DigitalOcean, mas são vários containers, pede uns 4 GB de RAM e traz backup e atualização para você cuidar: não compensa numa prova de conceito. Como é Postgres nos dois casos, dá para migrar depois.
2. **Código aberto ou fechado?** Este repositório é público. O agente e a PWA podem ser públicos sem problema de segurança, mas se a ideia é vender a parte online, ela deveria nascer num repositório privado.

**Já resolvido:** a PWA pode ficar na sua VPS da DigitalOcean. São arquivos estáticos atrás de HTTPS (Caddy ou o Nginx que já estiver lá), num subdomínio. A VPS também serve mais adiante para o que precisar de um processo sempre ligado, como o envio das notificações push. Só é preciso ver o que já roda nela antes de instalar qualquer coisa, na etapa 4.
