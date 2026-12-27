# Remote access: use your own Supabase project

**English** · [Português](acesso-remoto.md)

Remote access lets your phone see and control the projects on your computer. It has three parts, and all of them are yours:

- **SheepDesk on your computer**, which carries out the requests.
- **A Supabase project**, which holds the request queue and your login.
- **A page (PWA)** that you host and open on your phone.

There's no default server or project. Without this setup, remote access stays off and nothing is sent.

**Already using remote access?** Go straight to [Upgrading an older installation](#upgrading-an-older-installation).

## 1. Create the Supabase project

1. At [supabase.com/dashboard](https://supabase.com/dashboard), create a project **just for SheepDesk**. The free plan is enough to get started.
2. Leave the **Data API** on: that's how the app and the page talk to the database.

You don't need to turn on anything else. SheepDesk doesn't use Realtime, Storage, Edge Functions, or extensions like `pg_cron`: old data is cleaned up while your computer is connected.

On the free plan, Supabase pauses unused projects. If that happens, restore it from the dashboard.

## 2. Install the database

1. In SheepDesk, open **Remote access** and click **Copy setup SQL**.
2. In the Supabase dashboard, open the **SQL Editor**, paste it, and run it.
3. The result should show `versao_do_sheepdesk` (the SheepDesk version) with the version number.

The SQL is all or nothing. It's safe to run again: it checks the version and applies only what's missing. If the database already has tables from another system with the same names, it stops without changing anything.

## 3. Create your user and close sign-ups

1. Under **Authentication › Users**, use **Add user › Create new user** with an email and password, and mark the user as confirmed. Use a strong password: whoever has it controls everything you share.
2. Under **Authentication › Sign In / Providers**, turn off **Allow new users to sign up**. Otherwise, anyone can create an account in your project. They wouldn't see your data, but they would use up your quota.

## 4. Copy the URL and the key

- **Project URL**: `https://abcdefgh.supabase.co`, with nothing after it.
- **Publishable key**: under **Settings › API Keys**, the one that starts with `sb_publishable_`.

**Never use the secret key** (`sb_secret_...` or `service_role`): it bypasses all of the database's protections. The app and the page refuse it. The older `anon` key also works, but Supabase is phasing that format out.

## 5. Set up the app

1. In **Remote access**, fill in the URL and the key, and save. The PWA address is optional.
2. The app tests the connection and warns you if public sign-ups are on or the SQL is missing.
3. Sign in with the user from step 3 and give the computer a name.
4. Turn on **Accept requests** and select the projects your phone can see.

## 6. Host your PWA

The page reads two environment variables when the container starts:

| Variable | Value |
|---|---|
| `SUPABASE_URL` | the project URL |
| `SUPABASE_PUBLISHABLE_KEY` | the publishable key |

On a phone, it needs **HTTPS** for notifications and for installing to the home screen.

### EasyPanel

1. Create an **App** service from the repository (your fork or `Gusouza980/sheepdesk`).
2. For the build, use **Dockerfile** with the `web` folder as the context (build path `/web`, file `Dockerfile`).
3. Under **Environment**, set the two variables.
4. Under **Domains**, point your domain to port `80`, with HTTPS.
5. Deploy.

### Docker

```bash
docker build -t sheepdesk-pwa web
docker run -d --name sheepdesk-pwa --restart unless-stopped -p 127.0.0.1:8080:80 \
  -e SUPABASE_URL=https://abcdefgh.supabase.co \
  -e SUPABASE_PUBLISHABLE_KEY=sb_publishable_... \
  sheepdesk-pwa
```

Put an HTTPS proxy in front of it (Caddy, Nginx, Traefik).

Changed a variable? Recreate the container (in EasyPanel, deploy again) and reload the page. If something is missing or a value is invalid, the page tells you what to fix, and so does the container log.

### On your phone

Open the address, sign in with the same email and password, and add it to your home screen. On iPhone, that's the only way to get notifications.

The page opens in your browser's language (English or Portuguese), and you can switch with **PT / EN** at the top. Your choice is remembered on the device and also applies to voice dictation. Anything that comes from the computer (results, errors, and notifications) arrives in the computer's language.

## 7. Turn on two-step verification

Optional, but **recommended, especially before you turn on Full access**: with Full access on, anyone who finds out your password can run commands on your computer. With verification, signing in also asks for a code from an authenticator app.

1. In the Supabase dashboard, under **Authentication › Multi-Factor**, check that **TOTP (App Authenticator)** is **Enabled**. It is by default; change it only if someone turned it off.
2. Check that your database is current (**Database up to date** in Remote access). The database is what enforces the second step.
3. In SheepDesk, under **Remote access › Two-step verification**, click **Turn on**, scan the QR code (or type in the key), and confirm with the 6 digits.
4. On your phone, sign in again with the password and the code.

Use an authenticator **with backups** (Google Authenticator with an account, 1Password, Bitwarden, Ente Auth). Supabase doesn't provide recovery codes by default.

You can also turn it on from the phone page. In that case the computer stops, and only comes back when you sign in on it again: don't do this away from home.

When you sign in on the computer again, your shared projects come back, but **Accept requests** and **Full access** come back turned off.

### Lost your authenticator

Anyone with access to the Supabase dashboard can fix this:

1. Under **Authentication › Users**, open your user and use **Remove MFA factors**. Or, in the SQL Editor:

   ```sql
   delete from auth.mfa_factors
    where user_id = (select id from auth.users where email = 'you@example.com');
   ```

2. Sign in with just your password and turn it on again with the new authenticator.

That's why you should also protect your Supabase account with a strong password and two-step verification: whoever gets into the dashboard bypasses everything.

### Someone else turned it on

Someone who has just the password of an account **without** verification can turn on their own and lock you out. Supabase Auth doesn't prevent this. When it happens, SheepDesk on your computer loses its session, stops whatever is running, turns off Full access, and shows a warning. The intruder can still use the database queue, but no computer answers it. To take the account back:

1. Don't sign in on the computer again yet.
2. In the SQL Editor, remove their authenticator, end the sessions, and change the password:

   ```sql
   delete from auth.mfa_factors
    where user_id = (select id from auth.users where email = 'you@example.com');
   delete from auth.sessions
    where user_id = (select id from auth.users where email = 'you@example.com');
   update auth.users
      set encrypted_password = extensions.crypt('A-NEW-STRONG-PASSWORD', extensions.gen_salt('bf'))
    where email = 'you@example.com';
   ```

   Then delete this query from the editor's history: it contains your password.
3. **Wait one hour** before turning on **Accept requests**: a token they already have stays valid until it expires (1 hour by default).
4. Sign in with the new password, turn on verification, and read the audit log in Remote access. If Full access was on, assume they may have run commands before that.

The best defense is to turn on verification first.

### What it protects, and what it doesn't

With only the password, on an account with verification on:

- **You can't** read or write any SheepDesk data, send requests, remove the authenticator, add another one, or change the password or email.
- **You can still** see the user's basic details (email, dates, the fact that there's an authenticator), write metadata that SheepDesk ignores, try codes, and **sign out every device**. The computer stops, as a precaution, and you sign in again. If this happens for no reason, change your password.
- Guessing codes is rate-limited by network address on hosted Supabase (15 per minute), but it doesn't lock the account. On self-hosted Supabase, that limit only exists if `GOTRUE_RATE_LIMIT_HEADER` is set. Keep using a strong password, and change it if it leaks.

It also doesn't protect an unlocked phone with the page open, or against someone with access to your computer or to the Supabase dashboard: a session that already passed both steps remains valid.

On the Pro plan, **Limit duration of AAL1 sessions**, on the same dashboard screen, ends sign-ins that stall before the code. SheepDesk works with or without it.

## Daily digest on your phone

The **Daily digest** puts on a single screen what needs you, what happened since yesterday, and what you shouldn't forget. On your phone, it's at the top of the home screen. Each item opens the PR, the task, or the project.

**The notification.** Every day at 8 AM, your phone gets a notification that opens the digest. On the computer, in the **Daily digest** settings, you can change the time or turn it off. It requires **Phone notifications** to be on in Remote access and turned on for the device.

- The notification carries only counts, never titles, projects, or branches.
- The computer puts it together and sends it. If it was off at that time, the notification goes out when the app opens, on the same day. There's one per day; yesterday's never arrives late.
- The computer's clock is what counts. If you turn it on or switch to a time that has already passed, it starts tomorrow.

**What shows up.** Only what each project already shares with your phone, checked on the computer every time it's sent:

| Project permission | What goes into the digest |
|---|---|
| PRs and code review | PRs to review, your blocked PRs, merged PRs, and tasks |
| Git | Uncommitted or unpushed work, branches behind, and the commit count |
| Git and PRs together | Also commit authors and titles |
| AI | Pending approvals and AI tasks that finished or failed |

The last digest stays in your Supabase for up to 24 hours, so it opens even with the computer off. Turning off one of these permissions immediately deletes what's there.

**What it doesn't do.** It doesn't open SSH connections or query servers, and it doesn't run `git fetch`: "branches behind" and "commits by others" are as of the last fetch, and the screen shows the date. When a project fails or takes too long, the rest still appears and the screen says what's missing. Review requests made to a GitHub **team** don't count, only the ones made to you.

**"Where to start", with AI.** It's optional and off by default. It uses the summary provider from your settings and sends only titles, project names, and counts. The paragraph on your phone is written using only what your phone can see.

## When a new version changes the database

The app and the page check the database version. If something is missing, open **Remote access** on the computer, click **Copy update SQL** (it includes only what's missing), and run it in the SQL Editor. The page on your phone only warns you: the SQL comes from the app.

## Switching projects

In **Remote access › Change**, enter the new URL and key. The app signs out, interrupts any AI in progress, removes the computer from the old project (if you're online), and forgets the shared projects and notifications. A login from one project is never used in another. Remember to change the PWA variables too.

## Upgrading an older installation

Up to version 0.15.0, the Supabase project was hardcoded. If that project is yours, follow this order:

1. **Before** deploying the new PWA, set `SUPABASE_URL` and `SUPABASE_PUBLISHABLE_KEY` on its service, using your project's values. Without them, the new page shows only the instructions.
2. In the SQL Editor, run `supabase/migrations/20261222000000_versao_do_esquema.sql`, or the SQL the app copies. Until then everything works, but with an outdated database warning.
3. Deploy the PWA. If you were already signed in on your phone, you stay signed in, as long as it's the same project.
4. In the app, under **Remote access**, fill in the URL and the key and **sign in again**. The old login doesn't say which project it belongs to, so it isn't reused. If it's the same project and the same account, your shared projects and notifications come back as they were.
5. Turn **Accept requests** back on and, if you use it, **Full access**: both come back turned off.
6. Check that public sign-ups are off. The old URL and key are still in the Git history and in older versions of the app. The key is public by nature, but you can create another one under **Settings › API Keys** and revoke the old one after everything is updated.

### From database version 11 to 12 (two-step verification)

1. Update SheepDesk on the computer.
2. In **Remote access**, copy the update SQL and run it in the SQL Editor. It should show `12`.
3. Deploy the new PWA. Only then turn on verification: the old page doesn't know how to ask for the code.

If your project **already had** an authenticator on this user, deploy the new PWA before running the SQL.

If the project you were using belonged to someone else, follow this guide from the start with a project of your own.

### From database version 12 to 13 (daily digest)

1. In the app, under **Remote access**, click **Copy update SQL** and run it in the SQL Editor (it's the `supabase/migrations/20261224000000_resumo_do_dia.sql` file).
2. Deploy the new PWA.
3. On your phone, the digest shows up on the home screen, and "Daily digest" is added to the **Phone notifications** list. If you already get notifications, you don't need to turn them on again.

Without the SQL, everything you had keeps working: only the digest on your phone and the morning notification are unavailable. The digest on the computer doesn't depend on Supabase.

### From database version 13 to 14 (runs and work)

1. In the app, under **Remote access**, click **Copy update SQL** and run it in the SQL Editor (it's the `supabase/migrations/20261231000000_trabalhos_no_celular.sql` file).
2. Deploy the new PWA.
3. In the app, for each project that already allows PRs, check **Follow runs and work**. It's off by default.

Your phone can then show how the phases are going and their usage, stop a run, review a work with another AI, and open its PR. It also notifies you when a run finishes, fails, or waits for the usage limit. Starting a run stays on the computer only, because in it the AI has full access to the computer.

Without the SQL, everything you had keeps working: only this part is unavailable.

### From database version 14 to 15 (answer the AI)

1. In the app, under **Remote access**, click **Copy update SQL** and run it in the SQL Editor (it's the `supabase/migrations/20270101000000_responder_a_ia.sql` file).
2. Deploy the new PWA.
3. In the app, for each project that already has **Follow runs and work** checked, check **Answer the AI**. It's off by default.

When a task's conversation stops because the AI needs you, your phone gets a notification without the question's text. Open it to read the question and send the answer; the AI goes on working on the computer with protection on. If the conversation moved on in the meantime, the answer isn't used. If the AI changed the Git history, you need to look at the work on the computer first.

Without the SQL, everything you had keeps working: only answering is unavailable.

## For developers

- A new migration in `supabase/migrations/` must recreate `sheepdesk_schema_version()` with the next number, be added to `MIGRATIONS` (`src-tauri/src/remote_server.rs`), and bump `SCHEMA` in `web/app.js`. A test checks all three.
- **Every new table** needs RLS, the owner policy, and the restrictive `<table>_mfa` policy, which calls `sheepdesk_mfa_ok()`. **Every function** must be `security invoker`: a `security definer` one ignores the policies and would get around the requirement. The `tudo_no_banco_exige_a_segunda_etapa` test rejects anything that's missing.
- A session without the second step gets HTTP 403 with `code: "PT403"`. A query that wouldn't match any rows may return an empty list without the error: don't conclude anything from an empty list.
- The full test runs against local Auth, PostgREST, and Postgres, with the SQL installed and sign-ups open: `SHEEPDESK_TEST_URL=http://127.0.0.1:PORT SHEEPDESK_TEST_KEY=sb_publishable_test cargo test --manifest-path src-tauri/Cargo.toml duas_etapas_contra -- --ignored`. It lists tables and functions through the API itself, so anything new has to be added to it too.
- To test the SQL on a throwaway database: `SHEEPDESK_SQL_DIR=/tmp cargo test --manifest-path src-tauri/Cargo.toml grava_o_sql -- --ignored` writes the three files (install, upgrade from version 10, and upgrade from the previous version).
- PWA text: all of it lives in `web/i18n-en.js` and `web/i18n-pt.js`, with the same keys. `node --test web/i18n.test.mjs` fails if a key is missing, if text is left outside the catalogs, or if a new database message (`raise exception`) has no translation under `db.*`.
- The URL and key rules exist in two places: `remote_server.rs` (app) and `web/40-sheepdesk-config.sh` (PWA). Change both.
