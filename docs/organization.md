# Organization: setup and use

[Português](organizacao.md)

An organization brings people, teams, and projects together in SheepDesk. The data lives in a Supabase project owned by
the organization, with no SheepDesk server in between. Without an organization set up, the app makes no new calls.

If you got an invitation, just open **Organization › I got an invitation**, paste the text, and choose a password.
The rest of this page is for whoever manages the organization.

## Before you start
- A **new Supabase project, just for the organization**. The free plan works. Supabase pauses unused free projects;
  resume them in the dashboard.
- Don't use the project from your personal remote access: whoever manages the organization would read your data. The app
  and the SQL refuse it.
- Whoever owns the Supabase project can see the whole database. Keep it in an account that belongs to the organization,
  not to one person.

## Setup
Open **Organization › Set it up for my team**. The app checks each step and shows what is missing. At the top, choose
where Supabase runs: on **supabase.com** (the steps below) or on **your server**
([its own steps](#supabase-on-your-own-server)).

1. **Project.** In Project Settings › API Keys, copy the URL and the **publishable** key. The secret one is refused.
2. **Tables.** Copy the SQL, paste it into the SQL Editor, and run it. It is all or nothing and safe to run again.
3. **Sign-up.** In Authentication › Sign In / Providers:
   - *Allow new users to sign up*: **on**. This is how invited people create their accounts.
   - *Email*: **on**.
   - *Confirm email*: **off**. Supabase's default email does not reach people outside the project.
   - *Allow anonymous sign-ins*: **off**.
   - In Authentication › Attack Protection, CAPTCHA **off**: the app has no way to answer it.
4. **Invited people only.** In Authentication › Hooks, add the *Before User Created* hook, type Postgres, schema
   `public`, function `sheepdesk_org_before_user_created`. It is available on every plan.
5. **First administrator.** Enter the organization name and your email, copy the command, run it in the SQL Editor and,
   **without closing SheepDesk**, create the account. The command carries only the code's hash, is valid for 1 day, and
   works only on that computer. If you close the app first, copy and run it again.

Then turn on two-step verification in **You** and, if you like, require it from everyone in **Settings**.

### Supabase on your own server
Self-hosted Studio (Coolify, Docker Compose) has neither the Sign In / Providers page nor Hooks. Those settings are
variables of the sign-in service. Steps 2 and 5 are the same as above, in Studio's SQL Editor.

1. **Address and key.** Use the public address of your Supabase, the same one where Studio opens. It must be **https**.
   The key is the public one (anon): in Coolify, the `SERVICE_SUPABASEANON_KEY` variable. Never use `service_role`.
2. **Sign-up.** In Environment Variables: `ENABLE_EMAIL_AUTOCONFIRM=true`. The others are already right in the Coolify
   template: `DISABLE_SIGNUP=false`, `ENABLE_EMAIL_SIGNUP=true`, and `ENABLE_ANONYMOUS_USERS=false`.
3. **Invited people only.** In **Edit Compose File**, under the `environment` of `supabase-auth`, add:

   ```yaml
   - GOTRUE_HOOK_BEFORE_USER_CREATED_ENABLED=true
   - GOTRUE_HOOK_BEFORE_USER_CREATED_URI=pg-functions://postgres/public/sheepdesk_org_before_user_created
   ```

   If Coolify refuses with *The Database Name field is required*, fill in **Database Name** with `postgres`.
4. **Apply it with Redeploy**, or Stop, then Start. *Restart current version* does not apply the new file.
5. **Check** in the `supabase-auth` terminal. Both lines must show up:

   ```sh
   printenv | grep GOTRUE_HOOK
   ```

Don't turn on CAPTCHA (`GOTRUE_SECURITY_CAPTCHA_ENABLED`): the app has no way to answer it. Updates, backups, and https are
up to whoever maintains the server.

## Inviting
In **Members › Invite**, enter the email, role, team, and validity. The app shows a text **only once**: send it through
a private channel. Whoever has the text can create the account in that person's place. Inviting the same email again
cancels the previous invitation.

People who already have an account in the project use the same invitation and enter their existing password.

## Roles
| Role | Can |
|---|---|
| Administrator | Everything: people, invitations, teams, projects, settings, and activity |
| Tech lead | See and edit every team and project. Can't invite, remove, or change roles |
| Developer | See their own teams and those teams' projects, plus the ones open to the whole organization |
| Lead of a team | On top of their role: adds and removes developers in that team and manages projects that belong only to it |

The last administrator can't leave or step down.

## Projects
A project is the repository address: SSH and HTTPS, with or without `.git`, are the same. The port doesn't count. Each
person links their own folder or clones from the app, and that link stays on their computer. To clone, the app uses the
GitHub or GitLab account set up in it; on other servers, it uses the login the machine's Git already has.

## For you
This is the organization's home screen. It gathers what is waiting for you, most urgent first: reviews asked of you or of the
team (following who reviews in each project), a new round on a PR you already reviewed, changes requested or an approval on your
PR, handoffs, replies on a handoff, skills to approve, skill updates, what is missing from the kit in projects whose folder
you linked, and someone else's PR that touches the files you are working on. One click takes you to the right place, and an item goes away once you take care of it. **Mark as seen** takes it
out of the menu count.

- A PR with no chosen reviewer shows up for everyone who can review it, until someone presses **I'm reviewing** or gives a verdict.
- In projects you set aside in Join the team, only what was asked of you by name shows up.
- New kit steps only show up for people who already checked a step in that project.
- From [Team settings](#team-settings) you get: who is waiting for you to release them, files ready for a project on this
  computer, and who left with values that still work.
- When the **Set up environment** recipe changes, only people who already approved a version of it on their computer are told. The item
  goes away once you approve the new one or mark the step as done.
- File collisions sit at the end of the list and never become a system notification.

### Alerts on the computer
With an account signed in, the app checks every 5 minutes and shows a system notification for what is new, even with the window
closed to the tray. That is why, with alerts on, closing the window keeps the app in the tray; to quit, use **Quit** in its menu.
Clicking the notification opens the list.

- The first reading does not notify, the same item never notifies twice, and several at once become a single notification.
- The notification shows the type, the project, and a short title (of the PR, handoff, or skill). Never the error, the problem,
  the reply, the branch, or the name of a person or variable.
- Under **Alerts on** you can turn everything off, or only some types, and set quiet hours. What arrives during quiet hours
  becomes one alert when they end. With everything off, the app does not check in the background.
- If GitHub or GitLab fails or is close to its request limit, the app waits longer. Without a login for the service, that
  project's PRs do not show up in the list, and it says why.
- When you sign out, switch organizations, or are removed, what this computer stored about alerts is deleted.

## Code review
GitHub or GitLab stays the source of truth: a review sent from the app is an ordinary review, under the person's login,
and people who don't use SheepDesk see it and answer as usual. The app never approves or merges on its own.

Each person uses their own login. A self-hosted server (GitHub Enterprise or GitLab) must be set in **AI and
integrations**: the app doesn't send a token to a server you haven't set up, even if a project's address points to it.

- **PR queue** (under Review): the open PRs and MRs of every project, split by whose turn it is, longest wait first. It shows
  CI, rounds, open comments, the pre-review, and hints such as database, sign-in, and missing tests. It reads the 50 most
  recent per repository (30 on GitLab).
- **Reviewing:** open the PR, press **I'm reviewing** (only the team sees it, in SheepDesk), and comment by clicking a line
  number. **Propose with AI** brings suggestions, and only what you accept is sent. **Preview and send** shows the exact
  text and asks for the verdict. The draft stays on this computer.
- **New round:** if the author pushed commits after your review, **Since your review** shows only the difference. After a
  rebase, on GitHub, this isn't possible: the app says so and shows everything.
- **What was asked:** each open comment becomes an item. The author opens the file at the line, fixes it with AI, replies,
  and marks it as resolved.
- **Pre-review:** when creating a PR from the app, the author's AI reviews the branch first. The author fixes each finding
  or says why it doesn't apply.
- **Rules** (under Review): short texts that everyone's AI uses. A comment becomes one with **Make it a team rule**.

### Settings
In **Review › Rules**, for the whole organization or per project. Administrators and tech leads can change them, and so can
a team's leader for projects that belong only to that team.

| Option | Default | What it does |
|---|---|---|
| Who approves or requests changes | Anyone | Also: only those who lead, or owners by folder (`CODEOWNERS`) |
| Author's pre-review | Recommended | Off, recommended, or required. Required: without it, drafts only |
| Findings that hold the PR | None | From which level the author must fix or explain |
| Large PR from | 600 lines | Just a notice |

These options cover what is done through SheepDesk. To really enforce them, use branch protection on GitHub or GitLab. On
GitLab, the "changes requested" state depends on the version, the plan, and the person being a reviewer of the MR; if it
isn't registered, the comments still go and the app says so.

## Collisions
**Review › Collisions** lists open work that touches the same files: open PRs and pushed branches without a PR. **With your work**
compares those PRs with your current branch and what you haven't committed, in the folders you linked. The comparison happens on
your computer, and the team doesn't see your branch or your files.

- Files that almost all work touches are left out: lockfiles, generated files, minified files, and generated translations.
- Of the branches without a PR, the 10 most recent in each project count, with a commit in the last 14 days.
- The same file doesn't mean a conflict. It is a reminder to talk first.

## Flow metrics
**Review › Metrics** shows time to the first review, time to merge, rounds per PR, and size, by project and over 14, 30, or 90 days.
They belong to the team: there is no number, filter, or detail per person, and nothing is stored.

- Times and size are the median (the middle value), counted from when the PR was ready for review.
- With fewer than 5 merged PRs, or PRs from fewer than 3 people, the app says there isn't enough data.
- At most the 200 most recent PRs per project count on GitHub and 40 on GitLab. The screen says when some were left out.

## Skill library
In **Projects and skills › Skills**. A skill guides the AI and may bring programs that it runs on the computer of whoever installs it.
That is why nothing is installed or updated by itself, and the app never runs the content.

- **Publishing:** in **Skills › Publish a skill**, or in **AI Hub › Skills › Publish to the team**. Choose the scope
  (organization, team, or project) and write what changed. The app shows exactly what goes. Links and files named like
  secrets (`.env`, keys) are left out. Lines that look like a password ask for your confirmation, and a private key blocks
  publishing.
- **Approving:** the default is to **approve the ones that run code**. You can also approve all or none. Administrators, tech
  leads, and leaders (in what they lead) publish directly and decide on everyone else's. A new version of someone else's
  skill always waits. The approval applies to that exact content (hash).
- **Installing and updating:** the app shows every file, the difference from what is in the folder, and what can run. If you
  changed your copy, or another skill already has the name, it is replaced only if you tick it, and what was there goes to
  SheepDesk's trash. **Pin** keeps the version and stops the notices.
- **Versions don't change.** To fix one, publish another. **Withdraw** prevents new installs and tells whoever has the
  version; **Archive** does that for the whole skill. Neither deletes the copy of someone who already installed it.
- **Published a secret?** Replace it in the service first. Then archive the skill and use **Delete for good**, which erases
  the content from the database. Installed copies and Supabase backups still have it.

Limits per skill: 200 files, 1 MB per file, and 4 MB in total, with file names without accents. Per organization: 300 skills
and 200 MB.

### Project kit
In **Skills › Project kits**, whoever takes care of the project chooses the skills, each at one version. Each person sees
what is missing or at another version on their own computer and installs everything at once, after seeing the files.

The team rules can also go into the repository's `AGENTS.md` or `CLAUDE.md`, so the AI follows them when writing code. The
app shows the difference, writes only its own block, and does not commit.

The kit also holds what helps newcomers: the **`.env` template**, with the variable names and where to get each value, and the
**first steps**, one per line. Values don't go in: the database has no field for them and refuses a description that looks
like a password. That search does not recognize everything, so don't write passwords there.

In **Set up environment**, the kit keeps the recipe: the steps that take the project from clone to responding. Build and test it in
your linked folder, then click **Publish to the team** and check the list before sending. There is one recipe per project, the same
for every branch. Whoever already edits the kit can publish. These are commands that run on other people's computers: keep only what
is needed, and leave secret values in `.env`.

## Join the team
In **Projects and skills › Join the team**, each project you can see becomes a list of what is missing on this computer. You can stop and
come back later. The progress stays here: the team doesn't see who did what. Every action needs your click.

- **Code:** clone, after seeing the address, or link the folder you already have. Only HTTPS and SSH addresses are accepted,
  and the token only goes to servers you set up.
- **Settings:** shows up when someone published the project's files. See [Team settings](#team-settings).
- **`.env` file:** fill in what is missing and see the preview. The app only adds: a value that already exists stays as it is.
  It warns you if Git does not ignore the file. What you fill in here doesn't leave the computer.
- **Containers:** shows up only in projects with Docker Compose. The app shows the command, services, and files before
  starting. Starting runs code from the repository; do it only if you trust it.
- **Set up environment:** shows up when the team published a recipe. You see every command, approve, and follow each step. Nothing
  runs before that. They run with your permissions, with no isolation, so read them even though they come from the team. If the
  recipe changes, the step goes back to pending and asks for a new approval, with the changes flagged. If you adjusted the recipe on
  your computer, it is only replaced when you ask. When the recipe already starts the containers, the Containers step is hidden.
  Before running, the app points out programs the commands use that are not on the computer, and whether Docker is stopped. It installs
  nothing, does not check versions, and does not stop you from continuing. If a step fails, **Ask the AI for help** builds a text with
  the recipe and the end of the output. You check it, edit it, and only then send it to the AI you set up. The AI answers, but does not
  change the recipe or run anything.
- **Team skills** and **first steps** come from the kit.

## Team settings
Someone who already works on the project publishes its configuration files (`.env`, `config/local.json`, `.npmrc`, a test
certificate), and whoever joins gets them ready. For development only: don't publish production credentials.

**Publish**, in **Projects and skills › Skills › Project kits**. Administrators, tech leads, and whoever leads the project's team can publish.
Under **Who else can publish**, they let other devs publish and release people in that project.
1. Choose the files. The app suggests the ones Git ignores, and none is selected for you. A file already in the repository can't go in.
2. Say what is **personal**. In a `.env`, it is per variable; in other files, select the text. A personal value doesn't leave the
   computer: whoever joins sees the name and your hint.
3. Read exactly what leaves, see who will open it, and publish. The app warns you if a personal value also appears in another file.

**Receive**, in **Join the team**.
1. Click **Ask to be released** and give the code on the screen to whoever will release you, by call or message.
2. That person opens the project's kit, compares the code, and releases you. It is once per computer and project.
3. The first time, you also compare the code of whoever released you. Both sides check each other: without that, whoever controls the
   database could pose as one of them.
4. Fill in the personal values, choose the files, see the preview, and write. In the `.env`, what you already have stays. Any other
   file that already exists is replaced only if you ask. The last write can be undone for 30 days.

**When a new version comes out**, it shows up in **For you**. The app shows what changed since the version you had and preselects what
only the team changed; what you edited stays as it is. Whatever left the settings stays in your folder. Nothing is written without your
click. The comparison needs the earlier version to still be stored.

- **What the database stores:** the content and file names, encrypted. The key that opens them never goes there.
- **Needs the system keychain** (keyring on Linux, Credential Manager on Windows). Without it, the feature doesn't work on that
  computer.
- **Have at least two released people who can publish.** If all of them lose their keys, nobody recovers the content: publish again
  from someone's folder. A formatted computer has to ask again.
- **Someone left the project?** They lose access to the stored settings, but what they already downloaded stays with them. Whoever
  publishes gets a notice and sees, under **Who left**, which values that person knew, by name only: the ones still in use, the ones no
  longer in the settings, and the ones already changed. Replace them in each service, publish a new version, and mark it as resolved. If
  the computer doing the check can't open one of that person's versions, the app says it can't be sure.
- **"Can run code"** marks files that make programs run something. It is a hint, not a guarantee: read before accepting.

## Team tasks
**Collaboration › Tasks** lists the open GitHub and GitLab issues of the projects you can see, with assignee and linked PR. They are
read with your login and are not copied to the organization's database.

- Whoever edits the project chooses in **Where we track work**: issues (the default) or just a link, such as a Jira board. The
  choice applies to the organization or to one project.
- **New task** shows the exact text and the repository where it will be published. Changing the assignee and closing also ask for
  confirmation, and the app reads the issue again first: if someone changed it, nothing is overwritten.
- **Create branch** fetches the remote and creates the branch from the main one. If it already exists, it only switches to it. With
  uncommitted changes, nothing happens: commit or stash first.

## Handing off work and asking for help
In **Collaboration › Handoffs**, choose the project and who receives it (a person, a team, or the leads), and describe the problem,
the error, and what you already tried. If you like, your AI summarizes a conversation from the project folder, and you edit
the summary.

- **Before sending**, the app shows exactly what goes out and replaces what it recognizes as a password or token with a mark.
  The search does not recognize everything: read it. Whoever manages the organization's Supabase can read the content.
- **Only the branch name is sent.** Push the commits to the remote first.
- **The recipient** opens the project, fetches, and switches branches from the app. With uncommitted changes, the switch does
  not happen. **Continue with my AI** opens a conversation with the text marked as a colleague's report, not as instructions.
- Both sides reply, close, and delete. Deleting applies to both. It is removed 30 days after closing or 90 days after sending.

## Team daily
In **Collaboration › Daily**, each person publishes their own text to a team they belong to, with blockers in a separate field.
**Prepare a draft** uses your commits, tasks, and PRs, only from the projects that team can see. Nothing is published without
your click.

The team, administrators, and tech leads read everything on one screen, with blockers at the top. The daily has no hour, time
spent, AI usage, or counts, and the app does not show who didn't publish. You edit and delete your own, and it is removed after
30 days.

## Incidents and solutions
In **Collaboration › Incidents**, record what broke: title, project, environment, severity, assignee, and the error. The timeline takes
notes, log excerpts, and AI investigations done on your computer. Before sending, you see the text, with anything that looks like a
password or token already replaced with a mark. The search does not recognize everything: read it, and remove customer data.

- Closing requires the **fix**. A closed incident goes into **Solutions**.
- When you record an incident or ask for help in a handoff, the app suggests solutions with words in common. It is a text search,
  without AI. Only the words go to the database, without numbers or anything that looks like a secret, and they are not stored.
- Whoever sees the project reads, writes, edits, and closes. Each person deletes what they wrote; whoever edits the project deletes
  any item.
- Log excerpts are removed 90 days after closing. The rest stays, because it is the solutions base.

## What is left to publish
**Projects and skills › To publish** shows, by environment, what is merged but not live yet. SheepDesk does not deploy. Whoever
edits the project adds the environment and says how to tell what is published:

| Method | What is live |
|---|---|
| By tag | The newest tag that matches the pattern, such as `v*` |
| By the environment's branch | What is on the branch, such as `production` |
| Marked by hand | Up to where someone who edits the project pressed **Published up to here** |

The **Changelog** starts from the PR titles. Your edited draft stays on your computer, until the next deploy. If promotion between
branches uses squash, Git doesn't link the old commits to the new one, and the list shows as pending what already went out: use the
tag or marking by hand. The screen warns when it notices this.

## Team servers
In **Projects and skills › Servers**, a lead records once the address, port, environment, log folders, and database type and name.
User, key, password, and connection string have no field and never go to the organization's database.

- **Import** copies the entry to your Servers screen, with **your** user and the path of **your** key. It doesn't connect. The first
  connection is yours to make, with the fingerprint to check. Check the address: someone else wrote it.
- From then on, everything that applies in Servers applies: read-only, one connection at a time, and the fail2ban and firewall
  warning.
- If the address changes in the entry, what you imported doesn't change by itself: import it again.
- Whoever sees the project sees the address. If it shouldn't circulate, don't add it.

## Who sees what
- **Every member:** each person's name, email, role, and join date.
- **The team, administrators, and tech leads:** who is in the team and its projects.
- **Administrators:** invitations, activity, and who has no two-step verification.
- **Whoever sees the project:** its rules, who is reviewing each PR (gone after 14 days), and the pre-review result: how many
  findings stayed open and the ones the author marked as not applicable, with title, file, line, and reason (gone after 90
  days). The app doesn't send the diff or the text of the findings. Don't write code in rules and reasons.
- **Whoever sees the skill's scope:** its files, versions, who published them, and who approved them. A version that waits for
  approval or was rejected: only its publisher and whoever decides.
- **Whoever sees the project:** also the `.env` template, the first steps, the environments, the servers, and the incidents, with the
  name of who opened them, is responsible, or wrote in them. When someone leaves, their name goes away and the text stays.
- **Whoever sees the project:** the Set up environment recipe, with the name of who published the current one, even after they leave.
  Who ran it, what failed, and the command output never leave each person's computer.
- **Whoever sees the project:** that there are published settings, their date, size, and who published them. The content, only released
  computers.
- **Whoever publishes in the project:** the name and code of the computers that asked for or have a release.
- **The sender and the recipient:** the handoff and its replies. Other administrators and tech leads don't see it, unless it was
  sent to the leads.
- **The team, administrators, and tech leads:** the team's dailies.
- **Supabase project owner:** the whole database. For Team settings, everything except the content and the file names.
- **Whoever publishes settings in the project:** which versions each person could open, also after they leave.
- **Never sent:** how much time or AI each person uses, which skills each person installed, the progress in Join the team, what each
  person saw or turned off in alerts, folders,
  code, `.env` values (unless someone publishes them, encrypted, in Team settings), AI conversations, terminals, databases, which servers each person uses, with
  which user and key, and whether they imported one. Collision warnings with your work. Tasks, commits, log excerpts, and
  conversation summaries leave only if the person puts them in a daily, a handoff, or an incident.

Anyone can check in **You › What the team sees about you**.

## Common problems
**Forgotten password.** The app does not send emails. Whoever manages the project changes the password in the SQL
Editor, with a temporary one agreed with the person:

```sql
update auth.users
   set encrypted_password = extensions.crypt('TEMPORARY-PASSWORD', extensions.gen_salt('bf'))
 where email = 'person@example.com';
```

Once signed in, they set a password only they know in **You › Change password**.

**Lost authenticator.** Confirm through another channel that it is really them, then run:

```sql
delete from auth.mfa_factors
 where user_id = (select id from auth.users where email = 'person@example.com');
```

**No administrator left.** On a computer with no account signed in, open the setup and redo step 5 with **the same
organization name**. The command creates an administrator invitation and changes nothing else.

**"This email already has an account in this project".** Use its password. If nobody on the team created it, the hook
was off at some point: delete the account in Authentication › Users and try again.

**Someone left the team.** Remove them in **Members**: access ends immediately. To delete the account too, use
Authentication › Users. What they had already cloned stays with them, and Git access is revoked in GitHub/GitLab.
Their name and email stay in the activity log; to erase them, use the SQL Editor on the `org_audit` table.

**Deleting the organization.** Delete the Supabase project, or its row in `organizations`.

## Updating
When a SheepDesk version needs new tables, the administrator sees a notice. Copy the SQL in **Settings** and run it
again in the SQL Editor: only what is missing goes in, and the data stays. If anything fails, nothing changes. Slightly
older apps keep working.

**Version 2** adds code review. With the database on version 1, the queue and reviews already work; rules, settings, "I'm
reviewing", and what the author shares from the pre-review wait for the update.

**Version 3** adds the skill library and the kit. With the database on version 1 or 2, everything else works as before.

**Version 4** adds Join the team, handoffs, the daily, the `.env` template, and the first steps. Without it, those screens show
only a notice.

**Version 5** adds Tasks, To publish, Servers, and Incidents. Without it, those screens show only a notice. Collisions and Metrics
don't depend on the database.

**Version 6** adds Team settings. Without it, the kit shows only a notice.

**Version 7** adds the list of what to replace when someone leaves. With the database on version 6, the rest of Team settings works as
before. Anyone who left before the update is not on the list.

**Version 8** adds the Set up environment recipe to the kit. Without it, setup works only with each computer's own recipe.

On your own Supabase server, the SQL Editor may use a different role from the one that created the tables. The SQL switches
to the owner by itself. If it can't, it says which role that is and changes nothing: run the same SQL in the database
terminal (`supabase-db`), with `psql -U ROLE -d postgres`.

## Limits
- A computer connects to one organization at a time. Several organizations in the same Supabase project show up in a
  selector.
- With alerts off, the app only reads the organization when you open the screen and when you press Refresh.
- Alerts need the computer on and the app open or in the tray. Each check reads the PR queue of at most 12 projects; with more
  than that, they take turns.
- The organization does not show up on the phone.
- The marks on a skill's files (runs, uses the network, mentions credentials) and the search for passwords are hints, not
  a guarantee. Read before installing.
- Deleting a project also deletes its environments, servers, and incidents, with their solutions.
- Deleting a team or project deletes the skills published only for it, its handoffs and, for a team, its dailies. When someone
  leaves the organization, what they wrote in handoffs and dailies goes with them.
- Per person, up to 100 stored handoffs; per project, up to 200 variables in the `.env` template.
- Team settings: up to 50 files per version, 1 MB each and 4 MB in total; the last 5 versions are kept. Up to 10 computers per person.
- Up to 10 environments per project, 200 servers and 2,000 incidents per organization, and 200 items per timeline.
- Tasks show up to 300 open issues per project. GitHub reports at most 100 files per PR for the collision comparison.
- A new daily, task, or incident does not trigger an alert.
- On Linux, notifications depend on the desktop environment. On Windows, they only appear in the installed app, not when running
  from source.
- Checking the hook sends two deliberately invalid sign-up requests. They don't create accounts, but they show up as
  errors in the Auth log.
