<div align="center">

**English** · [Português](README.pt-BR.md)

<img src="src-tauri/icons/128x128@2x.png" width="112" alt="SheepDesk logo">

# SheepDesk

**All your projects with Docker, Git, tasks, and AI agents in a single desktop app.**

[![Latest release](https://img.shields.io/github/v/release/Gusouza980/sheepdesk?label=release&color=22c55e)](https://github.com/Gusouza980/sheepdesk/releases/latest)
![Platforms](https://img.shields.io/badge/Windows%20%7C%20WSL%20%7C%20Linux-22c55e?label=platforms)
![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white)

[**Download**](https://github.com/Gusouza980/sheepdesk/releases/latest) · [Features](#features) · [Installation](#installation) · [Development](#development)

<img src="docs/screenshots/visao-geral.png" alt="SheepDesk overview with projects, containers, ports, and today's tasks">

</div>

> The screenshots in this README use made-up data and show the app in Portuguese.

## What it is

SheepDesk is a local dashboard for developers who work on several projects, with or without Docker Compose. Point it at your project folders and you can start the environment, read logs, work with the database, commit, review PRs, time your tasks, and keep an eye on your AI usage without leaving the window.

It runs on your machine, uses the Docker and Git you already have, and doesn't require any changes to your projects.

## What it solves

| The problem | With SheepDesk |
|---|---|
| "Which folder was that project in, and what was the command to start it?" | Every project is in the sidebar. One click starts the environment, along with its terminals and saved commands. |
| "Port 3306 is already in use." | It shows what's using the port, and can suggest another one or stop the culprit container, without editing your `docker-compose.yml`. |
| "I need to switch clients and shut down everything from the other one." | **Work profiles** stop what isn't in the profile and start what is. |
| "The container crashed and the log is a wall of text." | An instant notification, searchable logs, and **Explain with AI** to analyze the error. |
| "I ran `git pull` and the project broke." | It notices changed lockfiles and new migrations and suggests the missing command. |
| "I'm afraid to restore this dump." | The current database is saved automatically before restoring. |
| "What did I do yesterday, again?" | A task board with a timer, commits per task, and **Daily / Standup with AI**. |
| "How much Claude, Codex, and Cursor do I have left this week?" | The **AI Hub** shows your subscription limits and usage by project and model. |
| "Where was that AI conversation about this bug?" | A unified history of Claude Code, Codex, Cursor, and Gemini CLI sessions, with resume and handoff. |

## Features

### 🐳 Projects and containers

<img src="docs/screenshots/projeto.png" alt="A project screen with its containers, ports, and CPU and memory usage">

- Start, stop, restart, and rebuild the whole project or a single service
- CPU and memory per container, with alerts for crashes, restart loops, and out-of-memory kills
- Clickable, labeled ports, and port conflict resolution
- Health checks for your project's URLs
- Browse container files, networks, and volumes, and clean up Docker disk space
- A tunnel to expose a local port
- Works with Docker on Linux, on Windows, and inside WSL
- Laravel Sail support

### 🧰 Everyday project work, in tabs

- **Logs**: live, with per-service filters, search, and highlighted errors
- **Error center**: watches the logs you choose (containers, log folders, and servers you are already connected to), groups repeats, tells you when a new error shows up or a resolved one comes back, turns an error into a task with one click, and takes it to an AI fix. It never opens a server connection on its own
- **Planning with bc-harness** (Linux): in the project's Planning tab, talk to Claude Code to go from an idea to a plan split into phases, with the documents alongside, without memorizing commands or opening the terminal. The app downloads and verifies a tested version of [bc-harness](https://github.com/beerandcodeteam/beer-and-code-harness), shows what is ready, in the wrong format or outdated, and keeps the conversation if you cancel or close the app. Then run the phases with ralph: the AI implements, the tests run, another AI checks, and each phase becomes a commit on a working branch, with live progress, stop and resume. If the plan asks for your approval midway, the app warns you before running and offers to go only that far. ralph gives the AI full access to the computer, so each run asks for your consent. A task or an issue can become the plan, and each branch you run becomes a work item, with the usage of each run, ready for review and PR
- **Security audit with bc-harness** (Linux, with Docker): in the Planning tab, the AI maps the application, tests an isolated copy of it in containers without internet and shows the problems by severity. You decide what to fix, and ralph fixes it on a working branch. Claude may refuse to write test attacks; in that case the app stops, tells you and leaves the part marked as not audited. Use it only on projects that are yours or that you are authorized to test
- **Scheduled routines**: on the days and times you choose, check dependencies for vulnerabilities, gather the week's errors, summarize the week, review what came into the main branch, or answer a request of your own. A routine only reads, the AI is only called when there is something new, and a daily cap and your budget are checked before each call. They run while the app is open or in the tray
- **Database** (MySQL, MariaDB, PostgreSQL): console, explorer, migrations, backup, and restore
- **Infra**: Redis, development mailbox, and queues
- **Set up environment**: keep the steps that take the project from clone to responding (dependencies, containers, database, server). The app suggests the recipe from the files in the folder; you check and approve the commands, follow each one, and continue from where it stopped if something fails. Commands the app recognizes as destructive ask for confirmation every time. In an organization, whoever runs the project publishes the recipe for the team. The app points out missing programs and, if a step fails, prepares the request for AI help for you to check
- **.env**: creates it from `.env.example`, points out missing variables, and keeps presets
- **HTTP**: a client to test your API, with requests saved per project
- **Tests**: detects and runs the project's test suite
- **Terminals** on your system and inside containers, with saved commands

### 🌿 Git and pull requests

<img src="docs/screenshots/git.png" alt="Git tab with branches, changed files, commit, and history">

- Stage, commit, fetch, pull, push, branches, stashes, and worktrees
- **AI-generated commit messages** that follow Conventional Commits or your own skill
- Conflict resolution right in the interface
- PR, release, and changelog creation
- **AI code review**: findings by severity, on the diff line, that can become tasks
- **AI PR summary**, with a testing guide, to review before publishing
- Clone repositories from **GitHub and GitLab** straight into your project list

### ✅ Tasks and time

<img src="docs/screenshots/tarefas.png" alt="Kanban task board with priorities, due dates, and a timer">

- A kanban board per project and an overall board with all of them
- A timer per task that keeps running while the app is in the tray
- Priorities, due dates, and issue import
- Start a task by creating its branch, and keep track of the commits made on it
- **Daily digest**: what needs you right now across all your projects (reviews, blocked PRs, tasks due, AI approvals), what changed since yesterday, and what was left uncommitted or unpushed, plus a count of new errors in the watched logs and what your routines ran since the last digest
- **Daily / Standup with AI**, based on what you worked on

### 🤖 AI Hub

<img src="docs/screenshots/ia-consumo.png" alt="AI Hub showing the subscription limits for Claude Code, Codex, and Cursor">

- **Subscription limits** for Claude Code, Codex, and Cursor: how much you've used and when it resets
- **Usage and costs** by project, model, provider, and source, with budgets
- **Worktree sessions**: run an agent on an isolated branch, see the diff, run the tests, then merge or open the PR
- **Work with AI** right from the task card: edit the request, choose a separate folder, a new branch or the current one, and see what will happen before it starts. With Claude, the conversation is in the app itself: it tells you when the AI finishes or needs you, runs the tests, prepares the commit and moves the card. At the end, open the PR right there and, if you want, keep the PR link and a summary of what was done in the task
- **Prepare tasks:** the AI reads the project, without changing anything, and says whether each task is ready to start, needs a decision, looks done, is too big, or repeats another. You edit and accept each suggestion, and the ready ones can go straight to the queue. Claude only, on Linux.
- **Note a task from anywhere:** a keyboard shortcut (Ctrl+Alt+N; you can change it or turn it off in Settings) opens a small window to write a task and paste a screenshot, even with the app minimized. **Ctrl+Alt+P** opens the same window with a screenshot of the monitor where the mouse is (on Linux with X11 and on Windows). The AI sees the images when it works on the task.
- **Voice commands (Linux):** hold **Ctrl+Alt+V**, say "start the containers of datacenter", "switch portal to the main branch", "create a task for portal with the title..." or "stop the timer" and release. The audio is understood on your computer, without being recorded or sent. When in doubt the app asks, stopping containers and switching branches always need confirmation, and a dictated task opens for you to check. You can teach project nicknames and, if you want, ask the AI for help when nothing is understood (only the text and the names are sent, when you click). Portuguese is the default spoken language; English is chosen in Settings, is experimental and always asks before acting. It comes turned off: a button in Settings downloads the models (615 MB). On Wayland, start from the button in the app.
- **AI queue:** select up to 10 tasks, check each request, and the AI does them one after another, each in its own separate folder and with protection. A question or failure does not hold the others, there are spending and time limits per task, the queue pauses near the end of the Claude quota and can continue on its own when it renews, the final summary warns when two tasks changed the same files, and nothing is sent without your click (with Claude, on Linux)
- **From task to PR**: start from a task or issue and follow each piece of work through checks, your review, the PR and the merge. You confirm what is sent, and cleaning up never throws away unsent work without asking
- **Try it out**: open the project on the work's branch, use it in the browser, and approve it, or ask the AI for changes in your own words
- Your agents' **instructions and MCP** in one place
- **Skills** for Claude Code, Codex, and Cursor: see which ones each AI can find, how much room they take, and which are duplicated; turn them on or off, create, edit, copy them from one AI to another, and undo a removal
- **App prompts**: the instructions SheepDesk itself uses for reviews, PR summaries, and commits
- **Health and profiles**: what's installed and connected, plus cost and quality profiles

<img src="docs/screenshots/ia-historico.png" alt="History of Claude Code and Codex sessions with resume and handoff options">

- **Unified history** for Claude Code, Codex, Cursor, and Gemini CLI
- **Resume** a conversation where it left off, or **hand it off** to another AI

### ✨ The right AI for each action

<img src="docs/screenshots/ia-configuracao.png" alt="Provider, model, and effort settings for each AI action">

For code reviews, PR summaries, error explanations, and commit messages, you choose the provider, model version, and effort separately. Each action's instructions can be edited in **App prompts**.

| How to connect | Providers |
|---|---|
| With your subscription, through the official tool's login | Claude Code, OpenAI Codex, Cursor (experimental) |
| With an API key | Claude, OpenAI, Google Gemini |
| With your own server | Any OpenAI-compatible API, such as Ollama |

### ⚡ And more

- Command palette with `Ctrl+K`
- AI chat with your project as context
- Dependency audits
- Environment check: shows what is missing in Git, Docker, accounts and AIs, and how to fix it
- Export and import your settings
- Tray icon and automatic app updates

### 🛰️ Remote servers and your phone

- **Servers over SSH, read-only**: logs (including daily log folders), status, files, database, and AI investigation
- **From your phone**: services, Git, AI requests, PRs and code review, phase runs and AI work, answers to its questions, tasks, the daily digest, and notifications, with optional two-step verification

## Is it for you?

**Probably yes** if you maintain more than one project, switch between clients or products, use Windows with WSL or Linux, or work with Claude Code, Codex, or Cursor and want to see all of it together.

**Probably not** if you're looking for a way to manage servers (access to them is read-only) or Kubernetes, or if you use macOS (there's no build yet).

## Installation

Download it from the [releases page](https://github.com/Gusouza980/sheepdesk/releases/latest):

| System | File |
|---|---|
| Windows 10/11 | `.exe` |
| Ubuntu / Debian | `.deb` |
| Fedora | `.rpm` |
| Other distros | `.AppImage` |

On Ubuntu/Debian, after downloading:

```bash
sudo apt install ./SheepDesk_*_amd64.deb
```

**You'll need:**

- Optional, for projects with containers: Docker with `docker compose` (on Linux, working without `sudo`; on Windows, native or inside WSL)
- Git
- Optional, for the AI features: Claude Code, Codex, or Cursor installed and signed in, or an API key

After that, the app itself offers new versions as they come out.

## Getting started

1. Open SheepDesk. The welcome steps help you add a project, from a folder or by cloning it, and connect your accounts. You can skip any of them.
2. If the project has a compose file, click **Start environment**. Docker is optional.
3. To use AI, open **Settings** and connect the provider you already use.

Something not working? Open **Settings > Environment check**. **Copy report** gives you a text to paste in an issue, without tokens, emails or project names.

## Remote access from your phone (optional)

See and control your projects from your phone using **your own** Supabase project and a page that **you** host. There's no shared server: until you set it up, it stays off and nothing is sent. The phone page works in English and Portuguese. The step-by-step guide is in [docs/remote-access.md](docs/remote-access.md).

## Organization (optional)

Bring your team together: members, roles, teams, and shared projects, in a Supabase project that belongs to **your organization**. A walkthrough checks each setup step, and only invited people can join. The team gets one review queue across all its repositories, line comments sent as ordinary GitHub or GitLab reviews, a checklist of what was asked, and team rules that everyone's AI follows. Skills can be published to a team library, with versions and approval, and each project can ask for its own set; you see every file before anything is installed. New people get a guided start on each project, from cloning to the first steps; work can be handed to a colleague with its context; and each team can share a daily that everyone writes in their own words. A "For you" list gathers the reviews, handoffs, and updates waiting for you, and the computer notifies you about new ones, with quiet hours and a switch per type. Issues from every project share one list; the app warns when two pieces of work touch the same files, shows what is merged but not live yet, keeps the server addresses (each person signs in with their own key), and turns closed incidents into searchable solutions. Metrics are about the team only, never per person. Everyone can see exactly what the team sees about them. The guide is in [docs/organization.md](docs/organization.md).

## Privacy and security

- SheepDesk runs locally. Projects, tasks, and settings stay on your machine. With remote access on, what your phone uses goes through your Supabase project.
- Keys and tokens are kept in Windows Credential Manager or the Linux keyring (without a keyring, in a file only your user can read).
- When you use an AI action, its content (diff, log, etc.) is sent to the provider you chose. In **Explain with AI**, you can review the text first; recognized passwords and keys are hidden, but the detection isn't complete.
- Codex (read-only sandbox) and Cursor (`ask` mode) can read files on your machine: a malicious PR could try to get that data into the response. Read the text before publishing it.
- For Claude API models that support it, the app turns on server-side `fallbacks`: if a filter refuses the request, another model answers.

## How it works in detail

<details>
<summary><b>Where Docker and Git run on Windows</b></summary>

| Project path | Runs on |
|---|---|
| `C:\...` | Windows Docker, if available; otherwise the one in the default WSL distro (`/mnt/c/...`) |
| `/home/...` or `~/...` | the default WSL distro |
| `\\wsl.localhost\Distro\...` | the distro in the path |

Windows folders use Git for Windows if it's installed, otherwise the one in WSL. Credentials (SSH or a credential helper) are the ones from the Git in use, and the app never asks for a password: if something fails, use the terminal. In WSL, set the commit author once:

```powershell
wsl git config --global user.name "Your Name"
```

```powershell
wsl git config --global user.email "you@example.com"
```

</details>

<details>
<summary><b>Ports and project files</b></summary>

Port changes are saved in the app and passed to `docker compose` through standard input (`-f -`); your project's files aren't modified.

</details>

<details>
<summary><b><code>.env</code> files</b></summary>

If a project only has the example file (`.env.example`, `.sample`, `.dist`, or `.template`), SheepDesk lets you know and creates the `.env` in one click, never replacing an existing one. The **.env** tab edits the files in the root and its immediate subfolders and, with the project running, recreates the containers to apply the new values.

</details>

<details>
<summary><b>Database</b></summary>

Restoring **drops and recreates the database**; the current state is saved automatically first, and if the file fails, it's put back. A `.sql` file that touches another database is refused. Everything runs inside the container, with the credentials it already has. Backups are stored in SheepDesk's data folder, unencrypted.

</details>

<details>
<summary><b>Window, tray, and timer</b></summary>

While containers are running in WSL, the app keeps the distro active (otherwise WSL shuts it down when idle and Docker stops). With active containers or terminals, closing the window only hides it; use **Quit** in the tray icon to exit.

Only one timer runs at a time. It keeps going while the window is hidden and stops when you quit the app. If the app is killed, the time keeps counting; fix it by opening the task. Removing a project deletes its tasks and time.

On GNOME, the tray icon needs the AppIndicator extension; without it, open the app again from the menu to show the hidden window.

</details>

<details>
<summary><b>GitHub token</b></summary>

The app uses, in this order, the saved token, the `gh` login and, if you turn the option on, the Git credential; with none of them, only public repositories. When cloning, the token is passed to Git only during the operation and isn't stored in the repository; for later `pull` and `push`, your existing Git login applies.

</details>

<details>
<summary><b>AI skills</b></summary>

| AI | Where it looks | Turning them on and off |
|---|---|---|
| Claude Code | `.claude/skills` | `skillOverrides`, in the user's `settings.json` or the project's `.claude/settings.local.json` |
| Codex | `.agents/skills` and `.codex/skills` | `[[skills.config]]`, always in `~/.codex/config.toml` |
| Cursor | `.cursor/skills`, `.agents/skills`, `.claude/skills`, and `.codex/skills` | not available for a single skill |

These folders apply both to your user and to each project you've added. Changes take effect in the next sessions; restart Codex.

The app changes only the skill's entry and keeps the rest of the file, comments included. It saves a copy before writing, and refuses if the file is invalid or has changed since it was read. Removed or replaced skills go to a SheepDesk trash. Plugin, synced, and built-in skills are read-only. Nothing in a skill is ever executed by the app, and files that look like they hold passwords or keys aren't shown or copied.

The size is an estimate. Last use only appears when the AI records it: Codex only logs skills called by name, and Cursor has no record the app can read.

</details>

<details>
<summary><b>Laravel Sail</b></summary>

The `sail` script sets `WWWUSER` and `WWWGROUP`. SheepDesk calls `docker compose` directly, so it fills in both with your user when the compose file is Sail's and `.env` doesn't set them. In the container terminal you're `root`: use `gosu sail ...` for commands that create files.

</details>

## Development

Built with **Tauri 2** (Rust), **React 19**, and **TypeScript**.

### Linux (Ubuntu/Debian)

Install the libraries, Node.js LTS, and Rust:

```bash
sudo sh scripts/linux-deps.sh
```

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

To build the packages:

```bash
sh scripts/linux-build.sh
```

If the `.cargo` folder came over from Windows, use `CARGO_TARGET_DIR=src-tauri/target npm run tauri dev`. Prefer the `.deb`/`.rpm` over the AppImage, whose environment can affect commands in the terminals.

### Windows

Requires WebView2, Node.js LTS, Rust (rustup), and Visual Studio Build Tools with "Desktop development with C++".

### Commands

```bash
npm install
```

```bash
npm run tauri dev
```

```bash
npm run tauri build
```

```bash
cargo test --manifest-path src-tauri/Cargo.toml
```

```bash
node --test web/i18n.test.mjs
```

### Publishing a version

GitHub Actions builds the Windows and Linux installers when a `v*` tag arrives, publishes the release once both builds finish, and installed apps start offering the update. On Linux, updating a `.deb` or `.rpm` asks for the administrator password.

<details>
<summary>Step by step</summary>

Once only, create the key that signs updates (it asks for a password):

```powershell
npx.cmd tauri signer generate -w "$env:USERPROFILE\.tauri\sheepdesk.key"
```

- The public key (`sheepdesk.key.pub`) goes in `plugins.updater.pubkey` in `tauri.conf.json`.
- On GitHub, under Settings → Secrets and variables → Actions, create `TAURI_SIGNING_PRIVATE_KEY` (the contents of `sheepdesk.key`) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (the password).
- Never put the private key in the repository. Keep a copy: without it, apps already installed won't accept new versions.

For each version:

```bash
npm version X.Y.Z --no-git-tag-version
# also update the version in src-tauri/Cargo.toml
git commit -am "chore(release): vX.Y.Z"
git tag vX.Y.Z
git push origin main vX.Y.Z
```

</details>
