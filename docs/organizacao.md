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
Abra **Organização › Montar para a minha equipe**. O app confere cada passo e mostra o que falta.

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

Depois, ative a verificação em duas etapas em **Você** e, se quiser, exija de todos em **Ajustes**.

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

## Quem vê o quê
- **Todos os membros:** nome, e-mail, papel e data de entrada de cada um.
- **Do time, administradores e tech leads:** quem está no time e os projetos dele.
- **Administradores:** convites, atividade e quem está sem duas etapas.
- **Dono do projeto Supabase:** o banco inteiro.
- **Nunca enviado:** pastas, código, `.env`, tarefas, tempo, conversas com a IA, terminais, bancos e servidores.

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
rode de novo: só entra o que falta. Apps um pouco mais antigos continuam funcionando.

## Limites
- Um computador se conecta a uma organização por vez. Várias organizações no mesmo projeto Supabase aparecem em um
  seletor.
- O app não atualiza sozinho em segundo plano: lê ao abrir a tela e ao tocar em Atualizar.
- A organização não aparece no celular.
- Conferir o gancho faz dois pedidos de cadastro inválidos de propósito. Eles não criam conta, mas aparecem como erro
  no registro do Auth.
