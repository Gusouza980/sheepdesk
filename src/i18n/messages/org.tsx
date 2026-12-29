import { messages, plural } from "../core";

export const org = messages(
  {
    title: "Organização",
    subtitle: "Membros, times e projetos compartilhados, no Supabase da própria organização",
    // Entrada
    welcome: "Trabalhe em equipe no SheepDesk",
    welcomeText: "Os dados da equipe ficam em um projeto Supabase da própria organização, separado do seu acesso remoto pessoal. Sem uma organização, o app continua igual e nada é enviado.",
    haveInvite: "Recebi um convite",
    haveInviteText: "Cole o texto que a organização mandou, escolha uma senha e pronto.",
    haveAccount: "Já tenho conta",
    haveAccountText: "Entre com o e-mail e a senha que você já usa nesta organização.",
    createOrg: "Montar para a minha equipe",
    createOrgText: "Um passo a passo que confere cada item. Precisa de um projeto Supabase novo (o plano gratuito serve) e leva uns 10 minutos.",
    openGuide: "Abrir o guia",
    pasteInvite: "Texto do convite",
    readInvite: "Continuar",
    inviteFor: "O convite é para",
    inviteServer: "Endereço do projeto da organização",
    inviteConfirm: "Confira se você reconhece quem mandou. A sua conta será criada nesse endereço.",
    otherInvite: "Usar outro convite",
    yourName: "Seu nome, como a equipe vai ver",
    password: "Senha",
    passwordNew: "Crie uma senha. Se você já tem conta neste projeto, digite a senha dela.",
    showPassword: "Mostrar senha",
    joinOrg: "Entrar na organização",
    joining: "Entrando...",
    email: "E-mail",
    signIn: "Entrar",
    signInTo: (url: string) => `Entrar em ${url}`,
    projectUrl: "URL do projeto Supabase da organização",
    publicKey: "Chave publishable",
    publicKeyHint: "É a chave pública (sb_publishable_...). Nunca use a secreta (sb_secret_...). Quem administra pode passar as duas, ou mandar um convite novo.",
    changeServer: "Trocar de organização",
    changeServerConfirm: "Esquecer o endereço desta organização neste computador? A sua conta continua existindo nela.",
    forgotPassword: "Esqueceu a senha ou perdeu o autenticador? Quem administra o projeto resolve pelo painel do Supabase. O guia mostra como.",
    reloginTwoSteps: "A sua conta passou a pedir verificação em duas etapas. Entre com a senha e o código. Se não foi você que ativou, avise quem administra a organização.",
    reloginEnded: "A sua sessão da organização terminou neste computador. Entre de novo.",
    // Montagem
    setupTitle: "Montar a organização",
    setupIntro: "Faça na ordem. Depois de cada passo no painel do Supabase, volte aqui e toque em Conferir: o app olha o projeto e diz o que falta.",
    checkNow: "Conferir",
    checking: "Conferindo...",
    stepOk: "Pronto",
    stepTodo: "Falta fazer",
    stepWait: "Depois do anterior",
    stepUnknown: "Não deu para conferir",
    openSupabase: "Abrir no Supabase",
    step1: "Projeto Supabase",
    step1Text: "Crie um projeto só para a organização (não use o do seu acesso remoto pessoal). Quem é dono desse projeto enxerga tudo o que está nele, então ele deve ficar com a organização. Em Project Settings › API Keys, copie a URL e a chave publishable.",
    step2: "Tabelas",
    step2Text: "Copie o SQL, cole no SQL Editor do projeto e execute (Run). Se o Supabase avisar que há comandos destrutivos ou sem RLS, confirme: o próprio SQL liga o RLS de cada tabela.",
    copySql: "Copiar SQL",
    sqlCopied: "SQL copiado. Cole no SQL Editor do Supabase, execute e volte aqui.",
    couldNotCopy: (error: string) => `Não consegui copiar: ${error}`,
    schemaMissing: "O projeto ainda não tem as tabelas.",
    schemaOutdated: (version: number, required: number) => `O banco está na versão ${version} e este app usa a ${required}. Rode o SQL de novo para atualizar: os dados ficam como estão.`,
    schemaNewer: (version: number, required: number) => `O banco está na versão ${version}, mais nova que a deste app (${required}). Tudo o que você vê aqui funciona; atualize o SheepDesk quando puder.`,
    schemaTooOld: "O banco não aceita mais esta versão do SheepDesk. Atualize o app.",
    schemaCurrent: (version: number) => `Banco em dia (versão ${version}).`,
    step3: "Cadastro",
    step3Text: "Em Authentication › Sign In / Providers, deixe assim:",
    allowSignups: "\"Allow new users to sign up\" ligado",
    allowSignupsWhy: "É por ele que o convidado cria a conta. O passo seguinte barra todos os outros.",
    emailOn: "Provedor \"Email\" ligado",
    emailOnWhy: "O login é por e-mail e senha.",
    confirmOff: "\"Confirm email\" desligado",
    confirmOffWhy: "O e-mail padrão do Supabase não chega a quem está fora do projeto. Quem confirma a pessoa é o código do convite.",
    anonymousOff: "\"Allow anonymous sign-ins\" desligado",
    anonymousOffWhy: "A organização não usa login anônimo.",
    signupOk: "Configurado: cadastro aberto, login por e-mail e senha, sem e-mail de confirmação.",
    step4: "Só convidados",
    step4Text: "Em Authentication › Hooks, toque em Add hook, escolha \"Before User Created\", tipo Postgres, esquema public e a função abaixo. Ela recusa o cadastro de quem não tem convite. Existe em todos os planos do Supabase.",
    hookFunction: "Função",
    hookOff: "O gancho está desligado: qualquer pessoa com o endereço do projeto consegue criar uma conta. Ela não vê nem faz nada na organização, mas ocupa a cota e pode reservar o e-mail de alguém.",
    hookOther: "Há um gancho ligado, mas não é o do SheepDesk (ou a função dele falhou). Escolha a função acima.",
    hookUnknown: "Não consegui conferir o gancho. Se o projeto usa CAPTCHA (Authentication › Attack Protection), desligue: o app não tem como responder. Se não usa, espere um minuto e confira de novo.",
    hookOn: "Só quem tem convite consegue criar conta.",
    step5: "Primeiro administrador",
    step5Text: "Só o dono do projeto Supabase consegue fazer este passo, por isso ninguém vira administrador chegando antes. O comando cria a organização e um convite para o seu e-mail; o código fica só neste computador.",
    orgName: "Nome da organização",
    adminEmail: "Seu e-mail",
    copyCommand: "Copiar comando",
    commandCopied: "Comando copiado. Rode no SQL Editor e, sem fechar o SheepDesk, crie a sua conta abaixo.",
    createAccount: "Criar conta e entrar",
    // Sem organização
    notMemberTitle: "Você não está em nenhuma organização",
    notMemberText: (email: string) => `A conta ${email} existe neste projeto, mas não faz parte de uma organização: talvez tenha sido removida, ou o convite ainda não foi aceito. Peça um convite para este e-mail e cole abaixo.`,
    inviteOrCode: "Convite ou código",
    accept: "Aceitar convite",
    signOut: "Sair da conta",
    mfaRequiredTitle: (name: string) => `${name} exige a verificação em duas etapas`,
    mfaRequiredText: "Ative a sua para ver a organização. Só o nome dela e o seu papel aparecem até lá.",
    // Geral
    role: "Papel",
    admin: "Administrador",
    lead: "Tech lead",
    dev: "Desenvolvedor",
    adminDoes: "Tudo: pessoas, convites, times, projetos e ajustes.",
    leadDoes: "Times e projetos de toda a organização. Não convida nem remove pessoas.",
    devDoes: "Vê os próprios times e os projetos deles. Liderando um time, cuida desse time.",
    you: "você",
    readAt: (when: string) => `Lido em ${when}`,
    offline: (when: string) => `Sem conexão com a organização. Mostrando o que foi lido em ${when}; mudanças só com internet.`,
    whichOrg: "Organização",
    tabMembers: "Membros",
    tabTeams: "Times",
    tabProjects: "Projetos",
    tabInvites: "Convites",
    tabActivity: "Atividade",
    tabYou: "Você",
    tabSettings: "Ajustes",
    // Membros
    membersCount: (n: number) => `${n} ${plural(n, "pessoa", "pessoas")}`,
    since: (date: string) => `desde ${date}`,
    noMfa: "sem duas etapas",
    noMfaTitle: "Esta pessoa ainda não ativou a verificação em duas etapas",
    removeMember: "Remover da organização",
    removeMemberConfirm: (name: string) => `Remover ${name} da organização? O acesso acaba na hora, inclusive onde a pessoa já está conectada. Os convites que ela criou são cancelados, e os dailies e passagens de bastão dela são apagados. Os arquivos que já estão no computador dela ficam lá.`,
    changeRoleConfirm: (name: string, role: string) => `Mudar o papel de ${name} para ${role}?`,
    demoteSelfConfirm: "Você vai deixar de ser administrador e não poderá desfazer isso sozinho. Continuar?",
    invitePerson: "Convidar",
    // Convites
    inviteTitle: "Convidar uma pessoa",
    inviteText: "O convite só serve para este e-mail e só uma vez. O SheepDesk não manda e-mail: você recebe um texto para enviar por onde preferir.",
    validFor: "Validade",
    days: (n: number) => `${n} ${plural(n, "dia", "dias")}`,
    teamOptional: "Time (opcional)",
    noTeam: "Nenhum por enquanto",
    leadsTeam: "Lidera este time",
    createInvite: "Criar convite",
    inviteReady: (email: string) => `Convite para ${email}`,
    inviteReadyText: (when: string) => `Envie este texto por um canal privado. Quem o tiver pode criar a conta no lugar da pessoa. Ele só aparece agora e vale até ${when}.`,
    copyInvite: "Copiar convite",
    invitesEmpty: "Nenhum convite em aberto.",
    expires: (when: string) => `vence em ${when}`,
    expired: "vencido",
    revoke: "Cancelar convite",
    revokeConfirm: (email: string) => `Cancelar o convite de ${email}?`,
    // Times
    newTeam: "Novo time",
    teamName: "Nome do time",
    create: "Criar",
    teamsEmpty: "Nenhum time ainda.",
    teamsEmptyMember: "Você ainda não está em nenhum time. Quem coordena a organização pode incluir você.",
    teamsHelp: "Um time define quem vê os projetos ligados a ele. Uma pessoa pode estar em vários.",
    teamEmpty: "Ninguém neste time.",
    leader: "lidera",
    makeLeader: "Tornar líder do time",
    removeLeader: "Deixar de ser líder",
    removeFromTeam: (name: string) => `Tirar ${name} do time`,
    addPerson: "Incluir pessoa...",
    renameTeam: "Renomear time",
    deleteTeam: "Excluir time",
    deleteTeamConfirm: (name: string) => `Excluir o time ${name}? As pessoas continuam na organização. Os projetos que eram só dele ficam visíveis apenas para administradores e tech leads, e as skills publicadas para ele são apagadas da biblioteca, com os dailies e as passagens de bastão do time.`,
    // Projetos
    addProject: "Cadastrar projeto",
    editProject: "Editar projeto",
    projectsEmpty: "Nenhum projeto cadastrado.",
    projectsHelp: "O projeto é reconhecido pelo endereço do repositório. Qual pasta do seu computador é dele fica só aqui: a equipe não vê.",
    everyone: "toda a organização",
    onlyManagers: "só administradores e tech leads",
    hereAs: (name: string) => `Neste computador: ${name}`,
    notHere: "Não está neste computador",
    otherRepo: "A pasta ligada é de outro repositório",
    linkTo: (name: string) => `Ligar a ${name}`,
    linkOther: "Ligar a uma pasta",
    unlink: "Desligar da pasta",
    openProject: "Abrir",
    clone: "Clonar",
    linkTitle: (name: string) => `Ligar ${name} a um projeto daqui`,
    linkText: "Escolha o projeto do SheepDesk que é este repositório. Essa ligação fica só neste computador.",
    notThisRepo: (repo: string) => `O remoto desta pasta não é ${repo}. Confira antes de ligar.`,
    linkAnyway: "Ligar mesmo assim",
    localProject: "Projeto deste computador",
    fillFrom: "Preencher com um projeto daqui",
    typeAddress: "Digitar o endereço",
    repoAddress: "Endereço do repositório",
    repoAddressHint: "HTTPS ou SSH, de qualquer servidor Git. Usuário, senha e token são descartados.",
    aliasHint: "O endereço desta pasta usa um apelido do SSH deste computador. Digite o endereço completo, que serve para todos.",
    projectName: "Nome do projeto",
    whoSees: "Quem vê",
    seesEveryone: "Toda a organização",
    seesTeams: "Só estes times",
    seesTeamsHint: "Administradores e tech leads da organização sempre veem.",
    deleteProject: "Tirar da organização",
    deleteProjectConfirm: (name: string) => `Tirar ${name} da organização? O kit, as skills publicadas só para ele e as passagens de bastão sobre ele são apagados. O repositório e as pastas de cada um não mudam.`,
    // Você
    aboutTitle: "O que a equipe vê sobre você",
    aboutLoading: "Lendo do banco da organização...",
    aboutText: "Isto é tudo o que existe sobre você no banco da organização, lido agora.",
    aboutAll: "Todos os membros veem",
    aboutTeams: "Times",
    aboutTeamsWho: "Quem está nos seus times, administradores e tech leads",
    aboutAudit: "Registro de atividade sobre você",
    aboutAuditWho: "Só administradores",
    aboutAuditEmpty: "Nada registrado.",
    aboutMfa: "Se a verificação em duas etapas está ativa (só administradores).",
    aboutOwner: "Quem é dono do projeto Supabase enxerga o banco inteiro, inclusive o e-mail da conta e quando você entrou pela última vez.",
    aboutNever: "O que nunca é enviado",
    aboutNeverList: "Pastas e projetos do seu computador, código, valores do .env (a menos que você os publique, encriptados, nas Configurações da equipe), tempo, conversas com a IA, terminais, bancos, quando você está trabalhando, os servidores que você usa, o seu usuário, chave e senha deles, e se você importou algum do time. Os avisos de colisão são calculados aqui e ninguém mais vê. As métricas são do time e não têm número por pessoa. Tarefas, commits, trechos de log e resumos de conversa só saem se você mesmo os colocar em um daily, em uma passagem de bastão ou em um incidente, depois de ver o texto.",
    account: "Sua conta",
    changePassword: "Trocar senha",
    currentPassword: "Senha atual",
    newPassword: "Senha nova",
    passwordChanged: "Senha trocada.",
    joinedAt: "Entrada",
    leaveOrg: "Sair da organização",
    leaveText: "Você perde o acesso na hora. O que está no seu computador não muda. Para voltar, só com um convite novo.",
    leaveConfirm: (name: string) => `Sair de ${name}?`,
    leaveLastAdmin: "Você é o único administrador. Escolha outro em Membros antes de sair.",
    signOutText: "Só desconecta este computador. Você continua na organização.",
    // Ajustes
    requireMfa: "Exigir verificação em duas etapas de todos",
    requireMfaText: "Quem não tiver fica sem ver a organização até ativar. Quem confere é o banco, não o app.",
    requireMfaPending: (n: number) => `${n} ${plural(n, "pessoa ainda não ativou", "pessoas ainda não ativaram")}.`,
    requireMfaSelf: "Ative primeiro a sua, na aba Você.",
    setup: "Montagem do Supabase",
    setupHealth: "Os mesmos itens do passo a passo. Vale conferir de vez em quando e depois de mexer no painel.",
    strangers: (n: number) => `${n} ${plural(n, "conta existe", "contas existem")} no projeto sem fazer parte da organização. São pessoas removidas ou cadastros feitos com o gancho desligado. Não veem nem fazem nada; você pode apagá-las em Authentication › Users.`,
    recovery: "Se um dia não sobrar nenhum administrador, o dono do projeto Supabase cria um novo pelo passo \"Primeiro administrador\", usando o mesmo nome de organização. O guia explica.",
    // Verificação em duas etapas
    mfaOn: "Entrar na organização pede, além da senha, o código do autenticador. Quem exige é o banco: só com a senha, ninguém vê nada nem age em seu nome.",
    mfaRemove: "Sem ela, a senha sozinha volta a bastar para entrar na organização com a sua conta. Confirme com o código.",
    mfaOffer: "Recomendada. Com ela, uma senha vazada não basta para entrar com a sua conta: também é preciso o código de um aplicativo autenticador.",
    mfaLost: "Perdeu o autenticador? Quem administra o projeto da organização remove a verificação pelo painel do Supabase. O guia mostra como.",
    // Atividade
    activityEmpty: "Nada registrado ainda.",
    activityHelp: "As 200 ações administrativas mais recentes. O registro é feito pelo banco e ninguém o altera pelo app.",
    bySql: "SQL Editor",
    event: (event: string, who: string, target: string, d: { role?: string; from?: string; team?: string; repo?: string; days?: number; active?: boolean; version?: number; skill?: string; pending?: boolean; approval?: string; name?: string; sha?: string; mode?: string; host?: string; project?: string; number?: number; device?: string; count?: number }) => {
      const role = (r?: string) => (r === "admin" ? "administrador" : r === "lead" ? "tech lead" : r === "dev" ? "desenvolvedor" : (r ?? ""));
      switch (event) {
        case "org.created": return `${who} criou a organização ${target}`;
        case "org.renamed": return `${who} mudou o nome da organização de ${d.from} para ${target}`;
        case "org.mfa_on": return `${who} passou a exigir a verificação em duas etapas`;
        case "org.mfa_off": return `${who} deixou de exigir a verificação em duas etapas`;
        case "invite.bootstrap": return `Convite de administrador para ${target}, criado no SQL Editor do Supabase`;
        case "invite.created": return `${who} convidou ${target} como ${role(d.role)}`;
        case "invite.revoked": return `${who} cancelou o convite de ${target}`;
        case "member.joined": return `${target} entrou como ${role(d.role)}`;
        case "member.renamed": return `${d.from} mudou o próprio nome para ${target}`;
        case "member.role": return `${who} mudou o papel de ${target} de ${role(d.from)} para ${role(d.role)}`;
        case "member.removed": return `${who} removeu ${target}`;
        case "member.left": return `${target} saiu da organização`;
        case "team.created": return `${who} criou o time ${target}`;
        case "team.renamed": return `${who} mudou o nome do time ${d.from} para ${target}`;
        case "team.deleted": return `${who} excluiu o time ${target}`;
        case "team.member_added": return `${who} incluiu ${target} no time ${d.team}${d.role === "lead" ? ", como líder" : ""}`;
        case "team.member_role": return `${who} ${d.role === "lead" ? `pôs ${target} para liderar` : `tirou ${target} da liderança de`} ${d.team}`;
        case "team.member_removed": return `${who} tirou ${target} do time ${d.team}`;
        case "project.created": return `${who} cadastrou o projeto ${target} (${d.repo})`;
        case "project.updated": return `${who} editou o projeto ${target} (${d.repo})`;
        case "project.deleted": return `${who} tirou o projeto ${target} da organização`;
        case "review.settings": return target ? `${who} mudou como o projeto ${target} é revisado` : `${who} mudou como a organização revisa`;
        case "review.settings_reset": return `${who} voltou o projeto ${target} para a revisão padrão da organização`;
        case "rule.created": return `${who} criou a regra "${target}"`;
        case "rule.updated": return `${who} editou a regra "${target}"${d.active === false ? " (desligada)" : ""}`;
        case "rule.deleted": return `${who} excluiu a regra "${target}"`;
        case "skill.settings": return `${who} mudou a aprovação de skills para "${d.approval === "never" ? "publicar já libera" : d.approval === "always" ? "aprovar todas" : "aprovar as que executam código"}"`;
        case "skill.published": return `${who} publicou a skill ${target}, versão ${d.version}${d.pending ? " (esperando aprovação)" : ""}`;
        case "skill.approved": return `${who} aprovou a skill ${target}, versão ${d.version}`;
        case "skill.rejected": return `${who} recusou a skill ${target}, versão ${d.version}`;
        case "skill.withdrawn": return `${who} retirou a skill ${target}, versão ${d.version}`;
        case "skill.archived": return `${who} arquivou a skill ${target}`;
        case "skill.restored": return `${who} reativou a skill ${target}`;
        case "skill.deleted": return `${who} excluiu a skill ${target} com todas as versões`;
        case "kit.skill": return `${who} pôs a skill ${d.skill}, versão ${d.version}, no kit do projeto ${target}`;
        case "kit.removed": return `${who} tirou a skill ${d.skill} do kit do projeto ${target}`;
        case "kit.env": return `${who} mudou o modelo do .env do projeto ${target}`;
        case "kit.recipe": return d.count ? `${who} publicou a receita de preparar o ambiente do projeto ${target} (${d.count === 1 ? "1 passo" : `${d.count} passos`})` : `${who} tirou do kit a receita de preparar o ambiente do projeto ${target}`;
        case "kit.steps": return `${who} mudou os primeiros passos do projeto ${target}`;
        case "tasks.settings": return `${who} mudou onde as tarefas ${target ? `do projeto ${target}` : "da organização"} são acompanhadas`;
        case "environment.saved": return `${who} salvou o ambiente ${d.name} do projeto ${target}`;
        case "environment.deleted": return `${who} excluiu o ambiente ${d.name} do projeto ${target}`;
        case "environment.published": return `${who} marcou o projeto ${target} como publicado em ${d.name} até ${d.sha}`;
        case "server.created": return `${who} cadastrou o servidor ${target} (${d.host})`;
        case "server.updated": return `${who} editou o servidor ${target} (${d.from ? `de ${d.from} para ` : ""}${d.host})`;
        case "server.deleted": return `${who} tirou o servidor ${target} do cadastro`;
        case "incident.deleted": return `${who} excluiu o incidente "${target}"`;
        case "device.added": return `${who} registrou o computador ${target} para as configurações da equipe`;
        case "device.removed": return `${who} tirou o computador ${target}`;
        case "config.published": return `${who} publicou as configurações do projeto ${target}, versão ${d.number}`;
        case "config.deleted": return `${who} excluiu as configurações do projeto ${target}, versão ${d.number}`;
        case "config.requested": return `${who} pediu liberação das configurações do projeto ${target}`;
        case "config.released": return `${who} liberou as configurações do projeto ${d.project} para ${target} (${d.device})`;
        case "config.revoked": return `${who} tirou o acesso de ${target} (${d.device}) às configurações do projeto ${d.project}`;
        case "config.settled": return `${who} marcou como trocado o que ${target} conhecia das configurações do projeto ${d.project}`;
        case "config.publisher_added": return `${who} deixou ${target} publicar configurações do projeto ${d.project}`;
        case "config.publisher_removed": return `${who} deixou de permitir que ${target} publique configurações do projeto ${d.project}`;
        default: return `${who}: ${event} ${target}`;
      }
    },
  },
  {
    title: "Organization",
    subtitle: "Members, teams, and shared projects, in the organization's own Supabase",
    welcome: "Work as a team in SheepDesk",
    welcomeText: "The team's data lives in a Supabase project owned by the organization, separate from your personal remote access. Without an organization, the app stays the same and nothing is sent.",
    haveInvite: "I got an invitation",
    haveInviteText: "Paste the text the organization sent you, choose a password, and you're in.",
    haveAccount: "I already have an account",
    haveAccountText: "Sign in with the email and password you already use in this organization.",
    createOrg: "Set it up for my team",
    createOrgText: "A walkthrough that checks each item. It needs a new Supabase project (the free plan works) and takes about 10 minutes.",
    openGuide: "Open the guide",
    pasteInvite: "Invitation text",
    readInvite: "Continue",
    inviteFor: "The invitation is for",
    inviteServer: "Address of the organization's project",
    inviteConfirm: "Make sure you recognize who sent it. Your account will be created at that address.",
    otherInvite: "Use another invitation",
    yourName: "Your name, as the team will see it",
    password: "Password",
    passwordNew: "Create a password. If you already have an account in this project, enter its password.",
    showPassword: "Show password",
    joinOrg: "Join the organization",
    joining: "Joining...",
    email: "Email",
    signIn: "Sign in",
    signInTo: (url) => `Sign in to ${url}`,
    projectUrl: "URL of the organization's Supabase project",
    publicKey: "Publishable key",
    publicKeyHint: "This is the public key (sb_publishable_...). Never use the secret one (sb_secret_...). Whoever manages the organization can give you both, or send a new invitation.",
    changeServer: "Switch organization",
    changeServerConfirm: "Forget this organization's address on this computer? Your account in it still exists.",
    forgotPassword: "Forgot your password or lost your authenticator? Whoever manages the project can fix it in the Supabase dashboard. The guide shows how.",
    reloginTwoSteps: "Your account now asks for two-step verification. Sign in with your password and the code. If you didn't turn it on, tell whoever manages the organization.",
    reloginEnded: "Your organization session ended on this computer. Sign in again.",
    setupTitle: "Set up the organization",
    setupIntro: "Go in order. After each step in the Supabase dashboard, come back here and press Check: the app looks at the project and tells you what is missing.",
    checkNow: "Check",
    checking: "Checking...",
    stepOk: "Done",
    stepTodo: "To do",
    stepWait: "After the previous one",
    stepUnknown: "Could not check",
    openSupabase: "Open in Supabase",
    step1: "Supabase project",
    step1Text: "Create a project just for the organization (don't use the one from your personal remote access). Whoever owns that project can see everything in it, so it should belong to the organization. In Project Settings › API Keys, copy the URL and the publishable key.",
    step2: "Tables",
    step2Text: "Copy the SQL, paste it into the project's SQL Editor, and run it. If Supabase warns about destructive commands or missing RLS, confirm: the SQL itself turns RLS on for every table.",
    copySql: "Copy SQL",
    sqlCopied: "SQL copied. Paste it into the Supabase SQL Editor, run it, and come back here.",
    couldNotCopy: (error) => `Could not copy: ${error}`,
    schemaMissing: "The project does not have the tables yet.",
    schemaOutdated: (version, required) => `The database is on version ${version} and this app uses ${required}. Run the SQL again to update it: the data stays as it is.`,
    schemaNewer: (version, required) => `The database is on version ${version}, newer than this app's (${required}). Everything you see here works; update SheepDesk when you can.`,
    schemaTooOld: "The database no longer accepts this version of SheepDesk. Update the app.",
    schemaCurrent: (version) => `Database up to date (version ${version}).`,
    step3: "Sign-up",
    step3Text: "In Authentication › Sign In / Providers, set it like this:",
    allowSignups: "\"Allow new users to sign up\" on",
    allowSignupsWhy: "This is how invited people create their accounts. The next step blocks everyone else.",
    emailOn: "\"Email\" provider on",
    emailOnWhy: "Sign-in uses email and password.",
    confirmOff: "\"Confirm email\" off",
    confirmOffWhy: "Supabase's default email does not reach people outside the project. The invitation code is what confirms the person.",
    anonymousOff: "\"Allow anonymous sign-ins\" off",
    anonymousOffWhy: "The organization does not use anonymous sign-in.",
    signupOk: "Configured: sign-up open, email and password sign-in, no confirmation email.",
    step4: "Invited people only",
    step4Text: "In Authentication › Hooks, press Add hook, choose \"Before User Created\", type Postgres, schema public, and the function below. It refuses sign-ups from anyone without an invitation. It is available on every Supabase plan.",
    hookFunction: "Function",
    hookOff: "The hook is off: anyone with the project's address can create an account. They can't see or do anything in the organization, but they use up the quota and can take someone's email.",
    hookOther: "A hook is on, but it is not SheepDesk's (or its function failed). Choose the function above.",
    hookUnknown: "Could not check the hook. If the project uses CAPTCHA (Authentication › Attack Protection), turn it off: the app has no way to answer it. Otherwise, wait a minute and check again.",
    hookOn: "Only invited people can create an account.",
    step5: "First administrator",
    step5Text: "Only the owner of the Supabase project can do this step, so nobody becomes administrator by getting here first. The command creates the organization and an invitation for your email; the code stays on this computer only.",
    orgName: "Organization name",
    adminEmail: "Your email",
    copyCommand: "Copy command",
    commandCopied: "Command copied. Run it in the SQL Editor and, without closing SheepDesk, create your account below.",
    createAccount: "Create account and sign in",
    notMemberTitle: "You are not in any organization",
    notMemberText: (email) => `The account ${email} exists in this project but is not part of an organization: it may have been removed, or the invitation was not accepted yet. Ask for an invitation for this email and paste it below.`,
    inviteOrCode: "Invitation or code",
    accept: "Accept invitation",
    signOut: "Sign out",
    mfaRequiredTitle: (name) => `${name} requires two-step verification`,
    mfaRequiredText: "Turn yours on to see the organization. Until then, only its name and your role show up.",
    role: "Role",
    admin: "Administrator",
    lead: "Tech lead",
    dev: "Developer",
    adminDoes: "Everything: people, invitations, teams, projects, and settings.",
    leadDoes: "Teams and projects across the organization. Can't invite or remove people.",
    devDoes: "Sees their own teams and those teams' projects. When leading a team, manages that team.",
    you: "you",
    readAt: (when) => `Read on ${when}`,
    offline: (when) => `No connection to the organization. Showing what was read on ${when}; changes need internet.`,
    whichOrg: "Organization",
    tabMembers: "Members",
    tabTeams: "Teams",
    tabProjects: "Projects",
    tabInvites: "Invitations",
    tabActivity: "Activity",
    tabYou: "You",
    tabSettings: "Settings",
    membersCount: (n) => `${n} ${plural(n, "person", "people")}`,
    since: (date) => `since ${date}`,
    noMfa: "no two-step",
    noMfaTitle: "This person has not turned on two-step verification yet",
    removeMember: "Remove from the organization",
    removeMemberConfirm: (name) => `Remove ${name} from the organization? Access ends immediately, even where they are already signed in. Invitations they created are canceled, and their dailies and handoffs are deleted. Files already on their computer stay there.`,
    changeRoleConfirm: (name, role) => `Change ${name}'s role to ${role}?`,
    demoteSelfConfirm: "You will no longer be an administrator and won't be able to undo this yourself. Continue?",
    invitePerson: "Invite",
    inviteTitle: "Invite someone",
    inviteText: "The invitation only works for this email, and only once. SheepDesk does not send emails: you get a text to send however you like.",
    validFor: "Valid for",
    days: (n) => `${n} ${plural(n, "day", "days")}`,
    teamOptional: "Team (optional)",
    noTeam: "None for now",
    leadsTeam: "Leads this team",
    createInvite: "Create invitation",
    inviteReady: (email) => `Invitation for ${email}`,
    inviteReadyText: (when) => `Send this text through a private channel. Whoever has it can create the account in that person's place. It is shown only now and is valid until ${when}.`,
    copyInvite: "Copy invitation",
    invitesEmpty: "No open invitations.",
    expires: (when) => `expires on ${when}`,
    expired: "expired",
    revoke: "Cancel invitation",
    revokeConfirm: (email) => `Cancel the invitation for ${email}?`,
    newTeam: "New team",
    teamName: "Team name",
    create: "Create",
    teamsEmpty: "No teams yet.",
    teamsEmptyMember: "You are not in any team yet. Whoever runs the organization can add you.",
    teamsHelp: "A team defines who sees the projects linked to it. A person can be in several.",
    teamEmpty: "Nobody in this team.",
    leader: "leads",
    makeLeader: "Make team lead",
    removeLeader: "Stop leading",
    removeFromTeam: (name) => `Remove ${name} from the team`,
    addPerson: "Add person...",
    renameTeam: "Rename team",
    deleteTeam: "Delete team",
    deleteTeamConfirm: (name) => `Delete the team ${name}? Its people stay in the organization. Projects that belonged only to it become visible only to administrators and tech leads, and the skills published for it are deleted from the library, along with the team's dailies and handoffs.`,
    addProject: "Register project",
    editProject: "Edit project",
    projectsEmpty: "No projects registered.",
    projectsHelp: "A project is recognized by its repository address. Which folder on your computer it maps to stays here only: the team can't see it.",
    everyone: "whole organization",
    onlyManagers: "administrators and tech leads only",
    hereAs: (name) => `On this computer: ${name}`,
    notHere: "Not on this computer",
    otherRepo: "The linked folder is from another repository",
    linkTo: (name) => `Link to ${name}`,
    linkOther: "Link to a folder",
    unlink: "Unlink from the folder",
    openProject: "Open",
    clone: "Clone",
    linkTitle: (name) => `Link ${name} to a project here`,
    linkText: "Choose the SheepDesk project that is this repository. This link stays on this computer only.",
    notThisRepo: (repo) => `This folder's remote is not ${repo}. Check before linking.`,
    linkAnyway: "Link anyway",
    localProject: "Project on this computer",
    fillFrom: "Fill in from a project here",
    typeAddress: "Type the address",
    repoAddress: "Repository address",
    repoAddressHint: "HTTPS or SSH, from any Git server. Username, password, and token are discarded.",
    aliasHint: "This folder's address uses an SSH alias from this computer. Type the full address, which works for everyone.",
    projectName: "Project name",
    whoSees: "Who sees it",
    seesEveryone: "The whole organization",
    seesTeams: "Only these teams",
    seesTeamsHint: "The organization's administrators and tech leads always see it.",
    deleteProject: "Remove from the organization",
    deleteProjectConfirm: (name) => `Remove ${name} from the organization? Its kit, the skills published only for it and the handoffs about it are deleted. The repository and each person's folders don't change.`,
    aboutTitle: "What the team sees about you",
    aboutLoading: "Reading from the organization's database...",
    aboutText: "This is everything the organization's database holds about you, read just now.",
    aboutAll: "Every member sees",
    aboutTeams: "Teams",
    aboutTeamsWho: "People in your teams, administrators, and tech leads",
    aboutAudit: "Activity log about you",
    aboutAuditWho: "Administrators only",
    aboutAuditEmpty: "Nothing recorded.",
    aboutMfa: "Whether two-step verification is on (administrators only).",
    aboutOwner: "Whoever owns the Supabase project can see the whole database, including the account's email and when you last signed in.",
    aboutNever: "What is never sent",
    aboutNeverList: "Folders and projects on your computer, code, .env values (unless you publish them, encrypted, in Team settings), time, AI conversations, terminals, databases, when you are working, the servers you use, your user, key and password for them, and whether you imported one from the team. Collision warnings are computed here and nobody else sees them. Metrics belong to the team and have no number per person. Tasks, commits, log excerpts and conversation summaries leave only if you put them in a daily, a handoff or an incident yourself, after seeing the text.",
    account: "Your account",
    changePassword: "Change password",
    currentPassword: "Current password",
    newPassword: "New password",
    passwordChanged: "Password changed.",
    joinedAt: "Joined",
    leaveOrg: "Leave the organization",
    leaveText: "You lose access immediately. What is on your computer does not change. To come back, you need a new invitation.",
    leaveConfirm: (name) => `Leave ${name}?`,
    leaveLastAdmin: "You are the only administrator. Choose another one in Members before leaving.",
    signOutText: "Only disconnects this computer. You stay in the organization.",
    requireMfa: "Require two-step verification from everyone",
    requireMfaText: "Anyone without it can't see the organization until they turn it on. The database enforces this, not the app.",
    requireMfaPending: (n) => `${n} ${plural(n, "person has", "people have")} not turned it on yet.`,
    requireMfaSelf: "Turn yours on first, in the You tab.",
    setup: "Supabase setup",
    setupHealth: "The same items as the walkthrough. Worth checking now and then, and after changing things in the dashboard.",
    strangers: (n) => `${n} ${plural(n, "account exists", "accounts exist")} in the project without being part of the organization. They are removed people or sign-ups made while the hook was off. They can't see or do anything; you can delete them in Authentication › Users.`,
    recovery: "If there is ever no administrator left, the owner of the Supabase project creates a new one through the \"First administrator\" step, using the same organization name. The guide explains it.",
    mfaOn: "Signing in to the organization asks for the authenticator code in addition to the password. The database enforces it: with the password alone, nobody sees anything or acts in your name.",
    mfaRemove: "Without it, the password alone is once again enough to sign in to the organization with your account. Confirm with the code.",
    mfaOffer: "Recommended. With it, a leaked password is not enough to sign in with your account: the code from an authenticator app is also needed.",
    mfaLost: "Lost your authenticator? Whoever manages the organization's project can remove the verification in the Supabase dashboard. The guide shows how.",
    activityEmpty: "Nothing recorded yet.",
    activityHelp: "The 200 most recent administrative actions. The database records them and nobody can change them from the app.",
    bySql: "SQL Editor",
    event: (event, who, target, d) => {
      const role = (r?: string) => (r === "admin" ? "administrator" : r === "lead" ? "tech lead" : r === "dev" ? "developer" : (r ?? ""));
      switch (event) {
        case "org.created": return `${who} created the organization ${target}`;
        case "org.renamed": return `${who} renamed the organization from ${d.from} to ${target}`;
        case "org.mfa_on": return `${who} started requiring two-step verification`;
        case "org.mfa_off": return `${who} stopped requiring two-step verification`;
        case "invite.bootstrap": return `Administrator invitation for ${target}, created in the Supabase SQL Editor`;
        case "invite.created": return `${who} invited ${target} as ${role(d.role)}`;
        case "invite.revoked": return `${who} canceled the invitation for ${target}`;
        case "member.joined": return `${target} joined as ${role(d.role)}`;
        case "member.renamed": return `${d.from} changed their name to ${target}`;
        case "member.role": return `${who} changed ${target}'s role from ${role(d.from)} to ${role(d.role)}`;
        case "member.removed": return `${who} removed ${target}`;
        case "member.left": return `${target} left the organization`;
        case "team.created": return `${who} created the team ${target}`;
        case "team.renamed": return `${who} renamed the team ${d.from} to ${target}`;
        case "team.deleted": return `${who} deleted the team ${target}`;
        case "team.member_added": return `${who} added ${target} to the team ${d.team}${d.role === "lead" ? " as its lead" : ""}`;
        case "team.member_role": return `${who} ${d.role === "lead" ? `made ${target} the lead of` : `removed ${target} as lead of`} ${d.team}`;
        case "team.member_removed": return `${who} removed ${target} from the team ${d.team}`;
        case "project.created": return `${who} registered the project ${target} (${d.repo})`;
        case "project.updated": return `${who} edited the project ${target} (${d.repo})`;
        case "project.deleted": return `${who} removed the project ${target} from the organization`;
        case "review.settings": return target ? `${who} changed how the project ${target} is reviewed` : `${who} changed how the organization reviews`;
        case "review.settings_reset": return `${who} set the project ${target} back to the organization's default review`;
        case "rule.created": return `${who} created the rule "${target}"`;
        case "rule.updated": return `${who} edited the rule "${target}"${d.active === false ? " (off)" : ""}`;
        case "rule.deleted": return `${who} deleted the rule "${target}"`;
        case "skill.settings": return `${who} changed skill approval to "${d.approval === "never" ? "publishing makes it available" : d.approval === "always" ? "approve all" : "approve the ones that run code"}"`;
        case "skill.published": return `${who} published the skill ${target}, version ${d.version}${d.pending ? " (waiting for approval)" : ""}`;
        case "skill.approved": return `${who} approved the skill ${target}, version ${d.version}`;
        case "skill.rejected": return `${who} rejected the skill ${target}, version ${d.version}`;
        case "skill.withdrawn": return `${who} withdrew the skill ${target}, version ${d.version}`;
        case "skill.archived": return `${who} archived the skill ${target}`;
        case "skill.restored": return `${who} restored the skill ${target}`;
        case "skill.deleted": return `${who} deleted the skill ${target} with all its versions`;
        case "kit.skill": return `${who} put the skill ${d.skill}, version ${d.version}, in the kit of the project ${target}`;
        case "kit.removed": return `${who} removed the skill ${d.skill} from the kit of the project ${target}`;
        case "kit.env": return `${who} changed the .env template of the project ${target}`;
        case "kit.recipe": return d.count ? `${who} published the environment setup recipe of the project ${target} (${d.count === 1 ? "1 step" : `${d.count} steps`})` : `${who} removed the environment setup recipe of the project ${target} from the kit`;
        case "kit.steps": return `${who} changed the first steps of the project ${target}`;
        case "tasks.settings": return `${who} changed where ${target ? `the project ${target}'s` : "the organization's"} tasks are tracked`;
        case "environment.saved": return `${who} saved the environment ${d.name} of the project ${target}`;
        case "environment.deleted": return `${who} deleted the environment ${d.name} of the project ${target}`;
        case "environment.published": return `${who} marked the project ${target} as published to ${d.name} up to ${d.sha}`;
        case "server.created": return `${who} added the server ${target} (${d.host})`;
        case "server.updated": return `${who} edited the server ${target} (${d.from ? `from ${d.from} to ` : ""}${d.host})`;
        case "server.deleted": return `${who} removed the server ${target} from the list`;
        case "incident.deleted": return `${who} deleted the incident "${target}"`;
        case "device.added": return `${who} registered the computer ${target} for the team settings`;
        case "device.removed": return `${who} removed the computer ${target}`;
        case "config.published": return `${who} published the settings of the project ${target}, version ${d.number}`;
        case "config.deleted": return `${who} deleted the settings of the project ${target}, version ${d.number}`;
        case "config.requested": return `${who} asked to be released for the settings of the project ${target}`;
        case "config.released": return `${who} released the settings of the project ${d.project} for ${target} (${d.device})`;
        case "config.revoked": return `${who} removed the access of ${target} (${d.device}) to the settings of the project ${d.project}`;
        case "config.settled": return `${who} marked as replaced what ${target} knew from the settings of the project ${d.project}`;
        case "config.publisher_added": return `${who} let ${target} publish settings for the project ${d.project}`;
        case "config.publisher_removed": return `${who} no longer lets ${target} publish settings for the project ${d.project}`;
        default: return `${who}: ${event} ${target}`;
      }
    },
  },
);
