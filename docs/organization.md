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
Open **Organization › Set it up for my team**. The app checks each step and shows what is missing.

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

## Who sees what
- **Every member:** each person's name, email, role, and join date.
- **The team, administrators, and tech leads:** who is in the team and its projects.
- **Administrators:** invitations, activity, and who has no two-step verification.
- **Supabase project owner:** the whole database.
- **Never sent:** folders, code, `.env`, tasks, time, AI conversations, terminals, databases, and servers.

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
again: only what is missing goes in. Slightly older apps keep working.

## Limits
- A computer connects to one organization at a time. Several organizations in the same Supabase project show up in a
  selector.
- The app does not refresh in the background: it reads when you open the screen and when you press Refresh.
- The organization does not show up on the phone.
- Checking the hook sends two deliberately invalid sign-up requests. They don't create accounts, but they show up as
  errors in the Auth log.
