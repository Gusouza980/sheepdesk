//! Git do projeto, usando o `git` do sistema ou o do WSL.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use crate::runner::{self, Location, Runner};
use serde::Serialize;
use std::path::Path;
use std::sync::OnceLock;

/// Raiz já descoberta de cada pasta: evita uma chamada a mais em toda ação, o que no WSL pesa.
static ROOTS: LazyLock<Mutex<HashMap<(Runner, String), String>>> = LazyLock::new(Default::default);

pub struct Repo {
    runner: Runner,
    dir: String,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct FileChange {
    pub path: String,
    /// Caminho anterior, em renomeações.
    pub orig: Option<String>,
    pub code: char,
    pub staged: bool,
    pub unstaged: bool,
    pub untracked: bool,
    pub conflict: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct Head {
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub files: Vec<FileChange>,
}

#[derive(Debug, Serialize)]
pub struct Branch {
    pub name: String,
    pub upstream: Option<String>,
    pub current: bool,
    pub remote: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct Commit {
    pub hash: String,
    pub author: String,
    pub date: String,
    pub subject: String,
}

#[derive(Debug, Serialize)]
pub struct Status {
    #[serde(flatten)]
    pub head: Head,
    pub branches: Vec<Branch>,
    pub log: Vec<Commit>,
    pub has_more_log: bool,
    pub locked_branches: Vec<String>,
    /// Qual git está sendo usado: "Windows", "Linux" ou o nome da distro.
    pub engine: String,
}

#[derive(Debug, serde::Deserialize)]
pub struct BranchTarget {
    pub name: String,
    pub remote: bool,
}

#[derive(Debug, Serialize)]
pub struct LogPage {
    pub commits: Vec<Commit>,
    pub has_more: bool,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct StashEntry {
    pub index: String,
    pub date: String,
    pub message: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct CommitFile {
    pub path: String,
    pub code: char,
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Serialize)]
pub struct CommitDetail {
    pub hash: String,
    pub author: String,
    pub date: String,
    pub subject: String,
    pub body: String,
    pub files: Vec<CommitFile>,
}

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct Worktree {
    pub path: String,
    pub head: String,
    pub branch: Option<String>,
    pub bare: bool,
    pub main: bool,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct ConflictHunk {
    pub index: usize,
    pub ours_label: String,
    pub ours: String,
    pub theirs_label: String,
    pub theirs: String,
    pub start_line: usize,
    pub end_line: usize,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct ConflictFile {
    pub path: String,
    pub hunks: Vec<ConflictHunk>,
    pub raw: String,
}

/// Nome curto da branch (sem o prefixo do remoto, ex.: `origin/develop` -> `develop`).
/// Dia, mês e hora na ordem de cada idioma.
fn short_date() -> &'static str {
    ts!("--date=format:%d/%m %H:%M", "--date=format:%b %d %H:%M")
}

pub fn short_name(name: &str, remote: bool) -> &str {
    if remote { name.split_once('/').map(|x| x.1).unwrap_or(name) } else { name }
}

fn has_native_git() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| Runner::Native.run(None, "git", &["--version"]).is_ok())
}

pub fn locate(location: &Location) -> Result<Repo, String> {
    let windows = location.host_dir.chars().nth(1) == Some(':');
    if !windows {
        return Ok(Repo { runner: location.runner.clone(), dir: location.exec_dir.clone() });
    }
    if has_native_git() {
        return Ok(Repo { runner: Runner::Native, dir: location.host_dir.clone() });
    }
    let distro = match &location.runner {
        Runner::Wsl(d) => d.clone(),
        Runner::Native => runner::default_distro()?,
    };
    let runner = Runner::Wsl(distro);
    let dir = runner.translate(&location.host_dir);
    Ok(Repo { runner, dir })
}

impl Repo {
    /// Repositório ou worktree cuja pasta já é conhecida.
    pub fn at(runner: Runner, dir: String) -> Repo {
        Repo { runner, dir }
    }

    /// Pasta como o git a enxerga.
    pub fn dir(&self) -> &str {
        &self.dir
    }

    /// Monta o comando. No WSL, proíbe perguntas interativas: sem isso um push sem
    /// credencial ficaria esperando para sempre.
    fn command<'a>(&self, args: &[&'a str]) -> (&'static str, Vec<&'a str>) {
        match self.runner {
            // No Linux o ssh-agent e o askpass gráfico continuam valendo.
            Runner::Native if cfg!(unix) => {
                let mut all = vec!["GIT_TERMINAL_PROMPT=0", "timeout", "120", "git"];
                all.extend(args);
                ("env", all)
            }
            Runner::Native => ("git", args.to_vec()),
            Runner::Wsl(_) => {
                let mut all = vec!["GIT_TERMINAL_PROMPT=0", "SSH_ASKPASS_REQUIRE=never", "timeout", "120", "git"];
                all.extend(args);
                ("env", all)
            }
        }
    }

    fn git(&self, args: &[&str]) -> Result<String, String> {
        self.git_with_input(args, None)
    }

    fn git_with_input(&self, args: &[&str], input: Option<&str>) -> Result<String, String> {
        let (program, args) = self.command(args);
        self.runner.run_with_input(Some(&self.dir), program, &args, input)
    }

    /// Fetch, pull e push escrevem o resultado em stderr.
    fn talk(&self, args: &[&str]) -> Result<String, String> {
        let (program, args) = self.command(args);
        self.runner.run_combined(Some(&self.dir), program, &args).map(|t| t.trim().to_string())
    }

    pub fn runner(&self) -> &Runner {
        &self.runner
    }

    pub fn remote_url(&self) -> Result<String, String> {
        self.git(&["remote", "get-url", "origin"]).map(|u| u.trim().to_string())
    }

    /// Passa a operar na raiz do repositório, pois o status usa caminhos relativos a ela.
    /// `None` quando a pasta não é um repositório.
    pub fn at_root(mut self) -> Result<Option<Repo>, String> {
        let key = (self.runner.clone(), self.dir.clone());
        if let Some(root) = ROOTS.lock().unwrap().get(&key) {
            self.dir = root.clone();
            return Ok(Some(self));
        }
        match self.git(&["rev-parse", "--show-toplevel"]) {
            Ok(top) => {
                self.dir = top.trim_end_matches(['\r', '\n']).to_string();
                ROOTS.lock().unwrap().insert(key, self.dir.clone());
                Ok(Some(self))
            }
            Err(e) if e.contains("not a git repository") => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn status(&self) -> Result<Status, String> {
        // As três leituras são independentes: em paralelo, custam o tempo de uma.
        let (raw, refs, log) = std::thread::scope(|scope| {
            let refs = scope.spawn(|| {
                self.git(&["for-each-ref", "--format=%(HEAD)%09%(refname)%09%(upstream:short)", "refs/heads", "refs/remotes"])
            });
            let log = scope.spawn(|| {
                self.git(&["log", "-n", "21", short_date(), "--format=%h%x09%an%x09%ad%x09%s"])
            });
            let raw = self.git(&["--no-optional-locks", "status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all"]);
            (raw, refs.join().unwrap(), log.join().unwrap())
        });
        let raw = raw.inspect_err(|e| {
            // A pasta deixou de ser um repositório: esquece a raiz guardada.
            if e.contains("not a git repository") {
                ROOTS.lock().unwrap().retain(|_, root| *root != self.dir);
            }
        })?;
        let refs = refs?;
        // Um repositório sem commits ainda não tem histórico.
        let log = log.unwrap_or_default();
        let mut commits = parse_log(&log);
        let has_more_log = commits.len() > 20;
        commits.truncate(20);
        let engine = match &self.runner {
            Runner::Native => if cfg!(windows) { "Windows" } else { "Linux" }.to_string(),
            Runner::Wsl(d) => d.clone(),
        };
        Ok(Status {
            head: parse_status(&raw),
            branches: parse_branches(&refs),
            log: commits,
            has_more_log,
            locked_branches: Vec::new(),
            engine,
        })
    }

    /// Só os nomes: bem mais rápido do que o estado completo.
    pub fn branches(&self) -> Result<Vec<Branch>, String> {
        self.git(&["for-each-ref", "--format=%(HEAD)%09%(refname)%09%(upstream:short)", "refs/heads", "refs/remotes"]).map(|t| only_new_remotes(parse_branches(&t)))
    }

    pub fn log_page(&self, skip: u32, limit: u32) -> Result<LogPage, String> {
        let limit = limit.clamp(1, 100);
        let skip_arg = format!("--skip={skip}");
        let count_arg = (limit + 1).to_string();
        let raw = match self.git(&["log", &skip_arg, "-n", &count_arg, short_date(), "--format=%h%x09%an%x09%ad%x09%s"]) {
            Ok(out) => out,
            Err(e) if e.contains("does not have any commits yet") => return Ok(LogPage { commits: Vec::new(), has_more: false }),
            Err(e) => return Err(e),
        };
        let mut commits = parse_log(&raw);
        let has_more = commits.len() > limit as usize;
        commits.truncate(limit as usize);
        Ok(LogPage { commits, has_more })
    }

    pub fn commits_since(&self, since_epoch: i64, limit: usize) -> Result<Vec<Commit>, String> {
        let since_arg = format!("--since=@{since_epoch}");
        let count_arg = limit.clamp(1, 500).to_string();
        let raw = match self.git(&["log", &since_arg, "-n", &count_arg, "--date=short", "--format=%h%x09%an%x09%ad%x09%s"]) {
            Ok(out) => out,
            Err(e) if e.contains("does not have any commits yet") => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        Ok(parse_log(&raw))
    }

    /// Os caminhos vão pela entrada padrão: aguentam espaços, acentos e listas enormes.
    fn with_paths(&self, args: &[&str], paths: &[String]) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut all = vec!["--literal-pathspecs"];
        all.extend(args);
        all.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        self.git_with_input(&all, Some(&paths.join("\0"))).map(|_| ())
    }

    pub fn stage(&self, paths: &[String]) -> Result<(), String> {
        self.with_paths(&["add", "-A"], paths)
    }

    pub fn unstage(&self, paths: &[String]) -> Result<(), String> {
        self.with_paths(&["reset", "-q"], paths)
    }

    /// `orig` é o nome anterior de um arquivo renomeado; `full` mostra o arquivo inteiro.
    pub fn diff(&self, path: &str, orig: Option<&str>, staged: bool, untracked: bool, full: bool) -> Result<String, String> {
        let context = if full { "-U1000000" } else { "-U3" };
        if untracked {
            // Sai com código 1 quando há diferença, o que aqui é o esperado.
            let null = if cfg!(windows) && self.runner == Runner::Native { "NUL" } else { "/dev/null" };
            // Sem o aviso de CRLF do Git para Windows, que tomaria o lugar do diff.
            return match self.git(&["-c", "core.safecrlf=false", "diff", "--no-index", "--no-color", "--no-ext-diff", "--", null, path]) {
                Ok(text) => Ok(text),
                Err(text) if text.starts_with("diff ") => Ok(text),
                Err(e) => Err(e),
            };
        }
        let mut args = vec!["--literal-pathspecs", "diff", "--no-color", "--no-ext-diff", "-M", context];
        if staged {
            args.push("--cached");
        }
        args.push("--");
        args.extend(orig);
        args.push(path);
        self.git(&args)
    }

    /// Linhas acrescentadas e removidas de cada arquivo em relação ao último commit.
    pub fn line_counts(&self) -> Result<HashMap<String, (u32, u32)>, String> {
        // Um repositório sem commits não tem com o que comparar.
        let raw = self.git(&["--no-optional-locks", "diff", "--numstat", "-z", "-M", "HEAD", "--"]).unwrap_or_default();
        Ok(parse_numstat(&raw))
    }
    pub fn commit(&self, message: &str) -> Result<(), String> {
        if message.trim().is_empty() {
            return Err(ts!("Escreva a mensagem do commit", "Write the commit message").into());
        }
        self.git_with_input(&["commit", "-F", "-"], Some(message)).map(|_| ())
    }

    pub fn fetch(&self) -> Result<String, String> {
        self.talk(&["fetch", "--all", "--prune"])
    }

    /// Só avança a branch; divergências ficam para o usuário decidir no terminal.
    pub fn pull(&self) -> Result<String, String> {
        self.talk(&["pull", "--ff-only"])
    }

    pub fn push(&self) -> Result<String, String> {
        let head = self.status()?.head;
        if head.upstream.is_some() {
            return self.talk(&["push"]);
        }
        let remotes = self.git(&["remote"])?;
        let remote = remotes
            .lines()
            .find(|r| *r == "origin")
            .or_else(|| remotes.lines().next())
            .ok_or(ts!("O repositório não tem remoto configurado", "The repository has no remote configured"))?;
        self.talk(&["push", "-u", remote, &head.branch])
    }

    fn check_name(&self, name: &str) -> Result<(), String> {
        if name.starts_with('-') || self.git(&["check-ref-format", "--branch", name]).is_err() {
            return Err(tr!("Nome de branch inválido: {name}", "Invalid branch name: {name}"));
        }
        Ok(())
    }

    pub fn staged_diff(&self) -> Result<String, String> {
        self.git(&["diff", "--cached", "--no-color", "--no-ext-diff", "-M"])
    }

    pub fn diff_range(&self, base: &str) -> Result<String, String> {
        self.check_name(base)?;
        let range = format!("{base}...HEAD");
        self.git(&["diff", "--no-color", "--no-ext-diff", "-M", &range])
    }

    /// O que a branch muda em relação à base, com os nomes de arquivo sem escape. A base remota, quando
    /// existe, é a que o PR usa: a local pode estar atrasada.
    pub fn diff_branch(&self, base: &str, branch: &str) -> Result<String, String> {
        self.check_name(base)?;
        self.check_name(branch)?;
        let remote = format!("refs/remotes/origin/{base}");
        let base = if self.git(&["show-ref", "--verify", "--quiet", &remote]).is_ok() { remote } else { base.to_string() };
        let range = format!("{base}...refs/heads/{branch}");
        self.git(&["-c", "core.quotepath=off", "diff", "--no-color", "--no-ext-diff", "-M", "--src-prefix=a/", "--dst-prefix=b/", &range, "--"])
    }

    /// Há mudança rastreada sem commit?
    pub fn dirty(&self) -> Result<bool, String> {
        Ok(!self.git(&["status", "--porcelain", "--untracked-files=no"])?.trim().is_empty())
    }

    pub fn stash_list(&self) -> Result<Vec<StashEntry>, String> {
        let raw = self.git(&["stash", "list", short_date(), "--format=%gd%x09%ad%x09%gs"])?;
        Ok(parse_stashes(&raw))
    }

    pub fn stash_save(&self, message: &str, include_untracked: bool) -> Result<String, String> {
        let mut args = vec!["stash", "push"];
        if include_untracked {
            args.push("-u");
        }
        let msg = message.trim();
        if !msg.is_empty() {
            args.extend(["-m", msg]);
        }
        self.talk(&args)
    }

    pub fn stash_diff(&self, stash_ref: &str) -> Result<String, String> {
        check_stash_ref(stash_ref)?;
        self.git(&["stash", "show", "-p", "--no-color", stash_ref])
    }

    pub fn stash_action(&self, stash_ref: &str, action: &str) -> Result<String, String> {
        check_stash_ref(stash_ref)?;
        match action {
            "apply" | "pop" | "drop" => self.talk(&["stash", action, stash_ref]),
            _ => Err(tr!("Ação de stash inválida: {action}", "Invalid stash action: {action}")),
        }
    }

    pub fn commit_detail(&self, hash: &str) -> Result<CommitDetail, String> {
        check_hash(hash)?;
        let meta = self.git(&["show", "-s", ts!("--date=format:%d/%m/%Y %H:%M", "--date=format:%b %d, %Y %H:%M"), "--format=%H%x09%an%x09%ad%x09%s%x1f%b", hash])?;
        let (header, body) = meta.split_once('\x1f').unwrap_or((meta.as_str(), ""));
        let mut cols = header.splitn(4, '\t');
        let full_hash = cols.next().unwrap_or(hash).trim().to_string();
        let author = cols.next().unwrap_or_default().trim().to_string();
        let date = cols.next().unwrap_or_default().trim().to_string();
        let subject = cols.next().unwrap_or_default().trim().to_string();

        let numstat = self.git(&["show", "--no-color", "--numstat", "-z", "-M", "--format=", hash]).unwrap_or_default();
        let counts = parse_numstat(&numstat);
        let namestatus = self.git(&["show", "--no-color", "--name-status", "-z", "-M", "--format=", hash]).unwrap_or_default();
        let files = parse_commit_files(&namestatus, &counts);

        Ok(CommitDetail {
            hash: full_hash,
            author,
            date,
            subject,
            body: body.trim().to_string(),
            files,
        })
    }

    pub fn commit_file_diff(&self, hash: &str, path: &str) -> Result<String, String> {
        check_hash(hash)?;
        self.git(&["show", "--no-color", "--no-ext-diff", "-M", "--format=", hash, "--", path])
    }

    pub fn commit_action(&self, hash: &str, action: &str) -> Result<String, String> {
        check_hash(hash)?;
        match action {
            "cherry-pick" => self.talk(&["cherry-pick", hash]),
            "revert" => self.talk(&["revert", "--no-edit", hash]),
            _ => Err(tr!("Ação inválida: {action}", "Invalid action: {action}")),
        }
    }

    pub fn switch(&self, name: &str, remote: bool) -> Result<(), String> {
        self.check_name(name)?;
        if !remote {
            return self.git(&["switch", name]).map(|_| ());
        }
        // Se já existe a branch local correspondente, basta mudar para ela.
        let local = name.split_once('/').map(|x| x.1).unwrap_or(name);
        if self.git(&["show-ref", "--verify", "--quiet", &format!("refs/heads/{local}")]).is_ok() {
            return self.git(&["switch", local]).map(|_| ());
        }
        self.git(&["switch", "--track", name]).map(|_| ())
    }

    /// Commit para o qual uma branch aponta.
    pub fn rev(&self, name: &str) -> Result<String, String> {
        self.check_name(name)?;
        Ok(self.git(&["rev-parse", "--verify", &format!("{name}^{{commit}}")])?.trim().to_string())
    }

    /// Commits feitos na branch desde o ponto de partida, sem os trazidos por merge.
    pub fn between(&self, base: &str, branch: &str) -> Result<Vec<Commit>, String> {
        self.check_name(branch)?;
        let range = format!("{base}..refs/heads/{branch}");
        let log = self.git(&["log", "--first-parent", "--no-merges", short_date(), "--format=%h%x09%an%x09%ad%x09%s", &range, "--"])?;
        Ok(parse_log(&log))
    }

    pub fn create_branch(&self, name: &str, base: &str) -> Result<(), String> {
        self.check_name(name)?;
        self.check_name(base)?;
        self.git(&["switch", "--no-track", "-c", name, base]).map(|_| ())
    }

    pub fn switch_to(&self, name: &str) -> Result<(), String> {
        self.check_name(name)?;
        self.git(&["switch", "--no-guess", name]).map(|_| ())
    }

    /// A pasta do Git que todas as worktrees dividem.
    pub fn common_dir(&self) -> Result<std::path::PathBuf, String> {
        self.git(&["rev-parse", "--git-common-dir"]).map(|d| Path::new(&self.dir).join(d.trim_end_matches(['\r', '\n'])))
    }

    /// Commita só estes caminhos, mesmo que haja mais coisa na pasta.
    pub fn commit_only(&self, message: &str, paths: &[String]) -> Result<(), String> {
        // `:(literal)`: um nome com `*` não pode levar outros arquivos.
        let paths: Vec<String> = paths.iter().map(|p| format!(":(literal){p}")).collect();
        let with = |start: &[&'static str]| start.iter().copied().map(String::from).chain(paths.clone()).collect::<Vec<_>>();
        for args in [with(&["add", "-A", "--"]), with(&["commit", "-m", "\0", "--"])] {
            let args: Vec<&str> = args.iter().map(|a| if a == "\0" { message } else { a.as_str() }).collect();
            self.git(&args)?;
        }
        Ok(())
    }

    pub fn delete_branch(&self, name: &str, remote: bool, force: bool) -> Result<(), String> {
        if !remote {
            self.check_name(name)?;
            return self.git(&["branch", if force { "-D" } else { "-d" }, name]).map(|_| ());
        }
        let Some((remote_name, branch)) = name.split_once('/') else {
            return Err(tr!("Branch remota inválida: {name}", "Invalid remote branch: {name}"));
        };
        if remote_name.is_empty() || remote_name.starts_with('-') {
            return Err(tr!("Remoto inválido: {remote_name}", "Invalid remote: {remote_name}"));
        }
        self.check_name(branch)?;
        self.talk(&["push", remote_name, "--delete", branch]).map(|_| ())
    }

    pub fn merged_branches(&self, include_remote: bool) -> Result<Vec<Branch>, String> {
        let local_raw = self.git(&["branch", "--merged", "HEAD", "--format=%(HEAD)%09%(refname:short)"])?;
        let mut out = parse_merged_local(&local_raw);
        if include_remote {
            let remote_raw = self.git(&["branch", "-r", "--merged", "HEAD", "--format=%(refname:short)"])?;
            out.extend(parse_merged_remote(&remote_raw));
        }
        Ok(out)
    }

    pub fn worktree_list(&self) -> Result<Vec<Worktree>, String> {
        let raw = self.git(&["worktree", "list", "--porcelain"])?;
        Ok(parse_worktrees(&raw))
    }

    pub fn worktree_add(&self, path: &str, branch: &str, create_branch: bool, base: Option<&str>) -> Result<(), String> {
        check_worktree_path(path)?;
        check_ref(branch)?;
        self.check_name(branch)?;
        let base = base.filter(|b| !b.is_empty());
        if let Some(b) = base {
            check_ref(b)?;
            self.check_name(b)?;
        }
        let mut args = vec!["worktree", "add"];
        if create_branch {
            args.extend(["-b", branch, path]);
            if let Some(b) = base {
                args.push(b);
            }
        } else {
            args.extend([path, branch]);
        }
        self.git(&args).map(|_| ())
    }

    pub fn worktree_remove(&self, path: &str, force: bool) -> Result<(), String> {
        check_worktree_path(path)?;
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push(path);
        self.git(&args).map(|_| ())
    }

    pub fn recent_commits(&self, hours: u32) -> Result<Vec<Commit>, String> {
        let since = format!("--since={hours}.hours.ago");
        let raw = match self.git(&["log", &since, "-n", "50", short_date(), "--format=%h%x09%an%x09%ad%x09%s"]) {
            Ok(out) => out,
            Err(e) if e.contains("does not have any commits yet") => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        Ok(parse_log(&raw))
    }

    /// Só o estado da pasta (sem log nem lista de branches): barato o bastante para vários projetos.
    pub fn head(&self) -> Result<Head, String> {
        self.git(&["--no-optional-locks", "status", "--porcelain=v2", "--branch", "-z", "--untracked-files=normal"]).map(|raw| parse_status(&raw))
    }

    /// As branches locais e a distância até a remota de cada uma, pelo que o último fetch trouxe.
    pub fn tracking(&self) -> Result<Vec<Tracking>, String> {
        self.git(&["for-each-ref", "--format=%(HEAD)%09%(refname:short)%09%(upstream:short)%09%(upstream:track,nobracket)%09%(committerdate:unix)", "refs/heads"])
            .map(|t| parse_tracking(&t))
    }

    /// Quantos commits da branch não estão em nenhuma branch remota conhecida.
    pub fn unpublished(&self, branch: &str) -> Result<u32, String> {
        self.git(&["rev-list", "--count", &format!("refs/heads/{branch}"), "--not", "--remotes"])?.trim().parse().map_err(|_| ts!("Resposta inesperada do git", "Unexpected response from git").to_string())
    }

    /// Tudo o que está sem commit, arquivo por arquivo (também os novos dentro de pastas novas).
    pub fn changes(&self) -> Result<Head, String> {
        self.git(&["--no-optional-locks", "status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all"]).map(|raw| parse_status(&raw))
    }

    /// Commit atual desta pasta.
    pub fn head_sha(&self) -> Result<String, String> {
        self.git(&["rev-parse", "--verify", "HEAD^{commit}"]).map(|t| t.trim().to_string())
    }

    /// Repositório recém-criado, ainda sem nenhum commit em nenhuma branch.
    pub fn is_new(&self) -> Result<bool, String> {
        self.git(&["rev-list", "-n", "1", "--all"]).map(|t| t.trim().is_empty() && self.head_sha().is_err())
    }

    /// Commit de uma branch local. `None`: ela não existe.
    pub fn branch_sha(&self, branch: &str) -> Result<Option<String>, String> {
        self.check_name(branch)?;
        let all = self.git(&["for-each-ref", "--format=%(refname) %(objectname)", &format!("refs/heads/{branch}")])?;
        let wanted = format!("refs/heads/{branch} ");
        Ok(all.lines().find_map(|l| l.strip_prefix(&wanted)).map(str::to_string))
    }

    /// Há este commit aqui, e ele já contém `inner`?
    pub fn contains(&self, outer: &str, inner: &str) -> bool {
        check_hash(outer).is_ok() && check_hash(inner).is_ok() && self.git(&["merge-base", "--is-ancestor", inner, outer]).is_ok()
    }

    /// Os commits de `from` (commit completo) que não estão em nenhuma das referências de `except`.
    /// As que não existem são ignoradas; `--remotes` e `--branches` valem por todas.
    pub fn only_in(&self, from: &str, except: &[&str]) -> Result<Vec<Commit>, String> {
        check_hash(from)?;
        let mut args = vec!["log", short_date(), "--format=%h%x09%an%x09%ad%x09%s", from, "--not"];
        for e in except {
            let known = e.starts_with("--") || self.git(&["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{e}^{{commit}}")]).is_ok();
            if known {
                args.push(e);
            }
        }
        args.push("--");
        self.git(&args).map(|t| parse_log(&t))
    }

    /// O remoto usado para enviar: `origin`, ou o primeiro.
    pub fn remote_name(&self) -> Result<String, String> {
        let all = self.git(&["remote"])?;
        let all: Vec<&str> = all.lines().map(str::trim).filter(|r| !r.is_empty()).collect();
        let found = all.iter().find(|r| **r == "origin").or(all.first());
        found.map(|r| r.to_string()).ok_or_else(|| ts!("O repositório não tem remoto configurado", "The repository has no remote configured").into())
    }

    /// Envia uma branch para a de mesmo nome no remoto, seja qual for o upstream. Nunca força.
    pub fn push_branch(&self, remote: &str, branch: &str) -> Result<String, String> {
        self.check_name(branch)?;
        if remote.is_empty() || remote.starts_with('-') {
            return Err(tr!("Remoto inválido: {remote}", "Invalid remote: {remote}"));
        }
        self.talk(&["push", "-u", remote, &format!("refs/heads/{branch}:refs/heads/{branch}")])
    }

    /// Faz commit de tudo o que está na pasta.
    pub fn commit_all(&self, message: &str) -> Result<(), String> {
        if message.trim().is_empty() {
            return self.commit(message);
        }
        self.git(&["add", "-A", "--", "."])?;
        self.commit(message)
    }

    pub fn has_remote(&self) -> bool {
        self.git(&["remote"]).is_ok_and(|t| !t.trim().is_empty())
    }

    /// E-mail e nome que o git usa nos commits deste repositório (vazios se não configurados).
    pub fn identity(&self) -> (String, String) {
        let read = |key: &str| self.git(&["config", "--get", key]).map(|t| t.trim().to_string()).unwrap_or_default();
        (read("user.email"), read("user.name"))
    }

    /// Commits de todas as branches, locais e remotas já buscadas, desde `since` (epoch).
    pub fn activity(&self, since: i64, limit: usize) -> Result<Vec<Activity>, String> {
        let since = format!("--since=@{since}");
        let count = limit.to_string();
        self.git(&["log", "--branches", "--remotes", "--no-merges", &since, "-n", &count, "--format=%h%x1f%ae%x1f%an%x1f%ct%x1f%s"]).map(|t| parse_activity(&t))
    }

    /// Quando foi o último `git fetch` (ou pull). `None`: nunca, ou não deu para saber.
    pub fn last_fetch(&self) -> Option<i64> {
        let path = self.git(&["rev-parse", "--git-path", "FETCH_HEAD"]).ok()?.trim().to_string();
        match self.runner {
            Runner::Native => {
                let when = std::fs::metadata(Path::new(&self.dir).join(path)).ok()?.modified().ok()?;
                Some(when.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
            }
            // Dentro da distro o caminho não existe para o Windows: pergunta a ela.
            Runner::Wsl(_) => self.runner.run(Some(&self.dir), "stat", &["-c", "%Y", &path]).ok()?.trim().parse().ok(),
        }
    }

    fn check_log_ref(&self, r: &str) -> Result<(), String> {
        check_ref(r)?;
        if r == "HEAD" {
            return Ok(());
        }
        if r.starts_with("refs/") {
            if self.git(&["check-ref-format", r]).is_err() {
                return Err(tr!("Referência inválida: {r}", "Invalid reference: {r}"));
            }
            return Ok(());
        }
        self.check_name(r)
    }

    pub fn read_conflict(&self, path: &str) -> Result<ConflictFile, String> {
        check_rel_path(path)?;
        let content = match &self.runner {
            Runner::Wsl(_) => self
                .runner
                .run(Some(&self.dir), "cat", &["--", path])
                .map_err(|e| tr!("Não foi possível ler {path}: {e}", "Could not read {path}: {e}"))?,
            Runner::Native => {
                let full = Path::new(&self.dir).join(path);
                std::fs::read_to_string(&full).map_err(|e| tr!("Não foi possível ler {path}: {e}", "Could not read {path}: {e}"))?
            }
        };
        Ok(parse_conflicts(path, &content))
    }

    pub fn resolve_conflict(&self, path: &str, content: &str) -> Result<(), String> {
        check_rel_path(path)?;
        match &self.runner {
            Runner::Wsl(_) => {
                self.runner
                    .run_with_input(Some(&self.dir), "sh", &["-c", "cat > \"$1\"", "sh", path], Some(content))
                    .map_err(|e| tr!("Não foi possível gravar {path}: {e}", "Could not save {path}: {e}"))?;
            }
            Runner::Native => {
                let full = Path::new(&self.dir).join(path);
                std::fs::write(&full, content).map_err(|e| tr!("Não foi possível gravar {path}: {e}", "Could not save {path}: {e}"))?;
            }
        }
        self.git(&["add", "--", path]).map(|_| ())
    }

    /// A branch principal do `origin`, como o último fetch a viu.
    pub fn main_ref(&self) -> Option<String> {
        if let Ok(name) = self.git(&["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]) {
            return Some(name.trim().to_string()).filter(|n| !n.is_empty());
        }
        ["main", "master"].into_iter().find(|n| self.git(&["show-ref", "--verify", "--quiet", &format!("refs/remotes/origin/{n}")]).is_ok()).map(|n| format!("origin/{n}"))
    }

    /// Os arquivos em que o trabalho daqui difere de `base`: commits da branch atual, mudanças sem commit
    /// e arquivos novos. Não muda nada.
    pub fn touched(&self, base: &str) -> Result<Vec<String>, String> {
        self.check_name(base)?;
        let from = self.git(&["merge-base", base, "HEAD"])?;
        let from = from.trim();
        let changed = self.git(&["diff", "--name-only", "--no-renames", "-z", from, "--"])?;
        let new = self.git(&["ls-files", "--others", "--exclude-standard", "--full-name", "-z"])?;
        let mut all: Vec<String> = changed.split('\0').chain(new.split('\0')).map(|p| p.trim_matches('\n').to_string()).filter(|p| !p.is_empty()).collect();
        all.sort();
        all.dedup();
        Ok(all)
    }

    /// O commit da branch principal como este computador a conhece: a remota do último fetch ou, sem ela,
    /// a local. Não fala com a rede.
    pub fn main_commit(&self) -> Option<(String, String)> {
        let names = self.main_ref().into_iter().chain(["main", "master"].map(String::from));
        names.into_iter().find_map(|n| {
            let full = if n.starts_with("origin/") { format!("refs/remotes/{n}") } else { format!("refs/heads/{n}") };
            let sha = self.git(&["rev-parse", "--verify", "--quiet", &format!("{full}^{{commit}}")]).ok()?.trim().to_string();
            (!sha.is_empty()).then_some((n, sha))
        })
    }

    /// O último commit de `sha` até a data; sem nenhum, o primeiro da história.
    pub fn commit_before(&self, sha: &str, at: i64) -> Result<String, String> {
        check_hash(sha)?;
        let old = self.git(&["rev-list", "-1", &format!("--before=@{at}"), sha, "--"])?.trim().to_string();
        if !old.is_empty() {
            return Ok(old);
        }
        let roots = self.git(&["rev-list", "--max-parents=0", sha, "--"])?;
        roots.lines().last().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).ok_or_else(|| ts!("O projeto não tem commits", "The project has no commits").into())
    }

    /// O que `to` tem a mais que `from`. Só lê o que já está neste computador, sem programas externos.
    pub fn diff_commits(&self, from: &str, to: &str) -> Result<String, String> {
        check_hash(from)?;
        check_hash(to)?;
        self.git(&["diff", "--no-color", "--no-ext-diff", "--no-textconv", "-M", &format!("{from}...{to}"), "--"])
    }

    pub fn list_tags(&self) -> Result<Vec<String>, String> {
        let raw = self.git(&["tag", "--sort=-creatordate"])?;
        Ok(raw
            .lines()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .take(500)
            .map(String::from)
            .collect())
    }

    pub fn commits_between(&self, from: &str, to: &str) -> Result<Vec<Commit>, String> {
        let from = from.trim();
        let to = to.trim();
        if to.is_empty() {
            return Err(ts!("Informe a referência de destino", "Enter the target reference").into());
        }
        self.check_log_ref(to)?;
        let range = if from.is_empty() {
            to.to_string()
        } else {
            self.check_log_ref(from)?;
            format!("{from}..{to}")
        };
        let raw = match self.git(&["log", "-n", "200", short_date(), "--format=%h%x09%an%x09%ad%x09%s", &range, "--"]) {
            Ok(out) => out,
            Err(e) if e.contains("does not have any commits yet") => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        Ok(parse_log(&raw))
    }
}

fn check_rel_path(path: &str) -> Result<(), String> {
    if path.trim().is_empty() || path.starts_with('-') || path.contains(['\0', '\n', '\r']) {
        return Err(tr!("Caminho relativo inválido: {path}", "Invalid relative path: {path}"));
    }
    let p = Path::new(path);
    if p.is_absolute()
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.as_bytes().get(1) == Some(&b':')
        || p.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_)
            )
        })
        || path.split(['/', '\\']).any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return Err(tr!("Caminho relativo inseguro: {path}", "Unsafe relative path: {path}"));
    }
    Ok(())
}

/// Interpreta marcadores de conflito Git (`<<<<<<<`, `=======`, `>>>>>>>`), inclusive diff3 e CRLF.
pub fn parse_conflicts(path: &str, content: &str) -> ConflictFile {
    enum State {
        Outside,
        Ours { start_line: usize, ours_label: String, ours: Vec<String> },
        Base { start_line: usize, ours_label: String, ours: Vec<String> },
        Theirs { start_line: usize, ours_label: String, ours: Vec<String>, theirs: Vec<String> },
    }

    let mut hunks = Vec::new();
    let mut state = State::Outside;

    for (idx, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        let line_no = idx + 1;
        match &mut state {
            State::Outside => {
                if line == "<<<<<<<" || line.starts_with("<<<<<<< ") || line.starts_with("<<<<<<<\t") {
                    let label = line["<<<<<<<".len()..].trim().to_string();
                    state = State::Ours {
                        start_line: line_no,
                        ours_label: label,
                        ours: Vec::new(),
                    };
                }
            }
            State::Ours { start_line, ours_label, ours } => {
                if line == "|||||||" || line.starts_with("||||||| ") || line.starts_with("|||||||\t") {
                    state = State::Base {
                        start_line: *start_line,
                        ours_label: std::mem::take(ours_label),
                        ours: std::mem::take(ours),
                    };
                } else if line == "=======" {
                    state = State::Theirs {
                        start_line: *start_line,
                        ours_label: std::mem::take(ours_label),
                        ours: std::mem::take(ours),
                        theirs: Vec::new(),
                    };
                } else {
                    ours.push(line.to_string());
                }
            }
            State::Base { start_line, ours_label, ours } => {
                if line == "=======" {
                    state = State::Theirs {
                        start_line: *start_line,
                        ours_label: std::mem::take(ours_label),
                        ours: std::mem::take(ours),
                        theirs: Vec::new(),
                    };
                }
            }
            State::Theirs { start_line, ours_label, ours, theirs } => {
                if line == ">>>>>>>" || line.starts_with(">>>>>>> ") || line.starts_with(">>>>>>>\t") {
                    let theirs_label = line[">>>>>>>".len()..].trim().to_string();
                    hunks.push(ConflictHunk {
                        index: hunks.len(),
                        ours_label: std::mem::take(ours_label),
                        ours: ours.join("\n"),
                        theirs_label,
                        theirs: theirs.join("\n"),
                        start_line: *start_line,
                        end_line: line_no,
                    });
                    state = State::Outside;
                } else {
                    theirs.push(line.to_string());
                }
            }
        }
    }

    ConflictFile {
        path: path.to_string(),
        hunks,
        raw: content.to_string(),
    }
}

pub fn parse_status(raw: &str) -> Head {
    let mut head = Head::default();
    let mut entries = raw.split('\0');
    while let Some(entry) = entries.next() {
        let (kind, rest) = entry.split_once(' ').unwrap_or((entry, ""));
        match kind {
            "#" => match rest.split_once(' ') {
                Some(("branch.head", v)) => head.branch = v.to_string(),
                Some(("branch.upstream", v)) => head.upstream = Some(v.to_string()),
                Some(("branch.ab", v)) => {
                    let mut counts = v.split(' ').map(|n| n.trim_start_matches(['+', '-']).parse().unwrap_or(0));
                    head.ahead = counts.next().unwrap_or(0);
                    head.behind = counts.next().unwrap_or(0);
                }
                _ => {}
            },
            "?" => head.files.push(FileChange { path: rest.into(), code: 'N', unstaged: true, untracked: true, ..Default::default() }),
            "1" | "2" | "u" => {
                // Quantidade de campos antes do caminho em cada tipo de linha.
                let fields = match kind {
                    "1" => 8,
                    "2" => 9,
                    _ => 10,
                };
                let parts: Vec<&str> = rest.splitn(fields, ' ').collect();
                if parts.len() < fields {
                    continue;
                }
                let mut xy = parts[0].chars();
                let (x, y) = (xy.next().unwrap_or('.'), xy.next().unwrap_or('.'));
                let conflict = kind == "u";
                head.files.push(FileChange {
                    path: parts[fields - 1].into(),
                    orig: if kind == "2" { entries.next().map(str::to_string) } else { None },
                    code: if conflict { 'U' } else if x != '.' { x } else { y },
                    staged: !conflict && x != '.',
                    unstaged: conflict || y != '.',
                    untracked: false,
                    conflict,
                });
            }
            _ => {}
        }
    }
    head
}

/// Uma branch local comparada com a remota que ela acompanha (sem consultar a rede).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tracking {
    pub name: String,
    pub current: bool,
    pub upstream: Option<String>,
    /// A branch remota não existe mais (PR mesclado e branch apagada, por exemplo).
    pub gone: bool,
    pub ahead: u32,
    pub behind: u32,
    /// Quando foi o último commit dela (epoch).
    pub at: i64,
}

/// Um commit de qualquer branch, com quem fez.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    pub hash: String,
    pub email: String,
    pub author: String,
    pub at: i64,
    pub subject: String,
}

/// `for-each-ref` com HEAD, nome, upstream, "ahead N, behind M" (ou "gone") e a data.
fn parse_tracking(text: &str) -> Vec<Tracking> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.splitn(5, '\t');
            let (mark, name, upstream, track, at) = (f.next()?, f.next()?, f.next()?, f.next()?, f.next()?);
            let count = |key: &str| track.split(", ").find_map(|p| p.strip_prefix(key)?.trim().parse().ok()).unwrap_or(0);
            Some(Tracking {
                name: name.into(),
                current: mark == "*",
                upstream: (!upstream.is_empty()).then(|| upstream.into()),
                gone: track == "gone",
                ahead: count("ahead"),
                behind: count("behind"),
                at: at.trim().parse().unwrap_or(0),
            })
        })
        .collect()
}

fn parse_activity(text: &str) -> Vec<Activity> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.splitn(5, '\x1f');
            Some(Activity { hash: f.next()?.into(), email: f.next()?.into(), author: f.next()?.into(), at: f.next()?.parse().ok()?, subject: f.next()?.into() })
        })
        .collect()
}

/// Saída de `diff --numstat -z`. Binários vêm como `-`; renomeados, com os dois nomes à parte.
fn parse_numstat(raw: &str) -> HashMap<String, (u32, u32)> {
    let mut counts = HashMap::new();
    let mut entries = raw.split('\0');
    while let Some(entry) = entries.next() {
        let mut fields = entry.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (fields.next(), fields.next(), fields.next()) else { continue };
        let path = if path.is_empty() { entries.next(); entries.next().unwrap_or_default() } else { path };
        counts.insert(path.to_string(), (added.parse().unwrap_or(0), removed.parse().unwrap_or(0)));
    }
    counts
}

fn parse_branches(text: &str) -> Vec<Branch> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.split('\t');
            let (mark, full, upstream) = (f.next()?, f.next()?, f.next()?);
            let remote = full.starts_with("refs/remotes/");
            let name = full.strip_prefix("refs/heads/").or_else(|| full.strip_prefix("refs/remotes/"))?;
            // "origin/HEAD" é só um apelido para a branch padrão.
            if remote && name.ends_with("/HEAD") {
                return None;
            }
            Some(Branch {
                name: name.into(),
                upstream: (!upstream.is_empty()).then(|| upstream.into()),
                current: mark == "*",
                remote,
            })
        })
        .collect()
}

/// Uma branch do servidor que já existe aqui aparece uma vez só.
fn only_new_remotes(all: Vec<Branch>) -> Vec<Branch> {
    let here: std::collections::HashSet<String> = all.iter().filter(|b| !b.remote).map(|b| b.name.clone()).collect();
    all.into_iter().filter(|b| !b.remote || !b.name.split_once('/').is_some_and(|(_, n)| here.contains(n))).collect()
}

fn parse_log(text: &str) -> Vec<Commit> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.splitn(4, '\t');
            Some(Commit { hash: f.next()?.into(), author: f.next()?.into(), date: f.next()?.into(), subject: f.next()?.into() })
        })
        .collect()
}

fn parse_merged_local(text: &str) -> Vec<Branch> {
    text.lines()
        .filter_map(|line| {
            let (mark, name) = line.split_once('\t')?;
            let name = name.trim();
            if mark == "*" || name.is_empty() || name.starts_with('(') {
                return None;
            }
            Some(Branch { name: name.into(), upstream: None, current: false, remote: false })
        })
        .collect()
}

fn parse_merged_remote(text: &str) -> Vec<Branch> {
    text.lines()
        .filter_map(|line| {
            let name = line.trim();
            if !name.contains('/') || name.ends_with("/HEAD") {
                return None;
            }
            Some(Branch { name: name.into(), upstream: None, current: false, remote: true })
        })
        .collect()
}

fn check_stash_ref(r: &str) -> Result<(), String> {
    let valid = r
        .strip_prefix("stash@{")
        .and_then(|s| s.strip_suffix('}'))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if valid { Ok(()) } else { Err(tr!("Stash inválido: {r}", "Invalid stash: {r}")) }
}

fn check_hash(h: &str) -> Result<(), String> {
    let valid = (4..=40).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit());
    if valid { Ok(()) } else { Err(tr!("Hash de commit inválido: {h}", "Invalid commit hash: {h}")) }
}

fn check_worktree_path(path: &str) -> Result<(), String> {
    if path.trim().is_empty() || path.trim_start().starts_with('-') || path.contains(['\n', '\r', '\0']) {
        return Err(tr!("Caminho de worktree inválido: {path}", "Invalid worktree path: {path}"));
    }
    Ok(())
}

fn check_ref(name: &str) -> Result<(), String> {
    let invalid = name.is_empty()
        || name == "@"
        || name.starts_with('-')
        || name.starts_with('/')
        || name.ends_with('/')
        || name.ends_with('.')
        || name.contains("//")
        || name.contains("..")
        || name.contains("@{")
        || name.chars().any(|c| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c))
        || name.split('/').any(|seg| seg.is_empty() || seg.starts_with('.') || seg.ends_with(".lock"));
    if invalid { Err(tr!("Referência inválida: {name}", "Invalid reference: {name}")) } else { Ok(()) }
}

/// Interpreta a saída de `git worktree list --porcelain`.
pub fn parse_worktrees(porcelain: &str) -> Vec<Worktree> {
    let mut out = Vec::new();
    let mut current: Option<Worktree> = None;

    let flush = |out: &mut Vec<Worktree>, item: &mut Option<Worktree>| {
        if let Some(mut wt) = item.take() {
            wt.main = out.is_empty();
            out.push(wt);
        }
    };

    for line in porcelain.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            flush(&mut out, &mut current);
            continue;
        }
        if let Some(path) = line.strip_prefix("worktree ") {
            flush(&mut out, &mut current);
            current = Some(Worktree {
                path: path.to_string(),
                head: String::new(),
                branch: None,
                bare: false,
                main: false,
            });
            continue;
        }
        let Some(wt) = current.as_mut() else { continue };
        if let Some(sha) = line.strip_prefix("HEAD ") {
            wt.head = sha.trim().to_string();
        } else if let Some(refname) = line.strip_prefix("branch ") {
            let trimmed = refname.trim();
            let short = trimmed.strip_prefix("refs/heads/").unwrap_or(trimmed);
            wt.branch = Some(short.to_string());
        } else if line == "bare" {
            wt.bare = true;
        }
    }
    flush(&mut out, &mut current);
    out
}

fn parse_stashes(text: &str) -> Vec<StashEntry> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.splitn(3, '\t');
            Some(StashEntry {
                index: f.next()?.trim().into(),
                date: f.next()?.trim().into(),
                message: f.next()?.trim().into(),
            })
        })
        .collect()
}

fn parse_commit_files(namestatus: &str, counts: &HashMap<String, (u32, u32)>) -> Vec<CommitFile> {
    let mut files = Vec::new();
    let mut parts = namestatus.split('\0').filter(|p| !p.is_empty());
    while let Some(status) = parts.next() {
        let code = status.chars().next().unwrap_or('M');
        let path = if code == 'R' || code == 'C' {
            let _orig = parts.next();
            parts.next().unwrap_or_default()
        } else {
            parts.next().unwrap_or_default()
        };
        if path.is_empty() {
            continue;
        }
        let (added, removed) = counts.get(path).copied().unwrap_or((0, 0));
        files.push(CommitFile { path: path.to_string(), code, added, removed });
    }
    files
}

fn git_dir(host_dir: &str) -> Option<std::path::PathBuf> {
    let dot_git = Path::new(host_dir).ancestors().map(|d| d.join(".git")).find(|p| p.exists())?;
    if !dot_git.is_file() {
        return Some(dot_git);
    }
    // Worktrees e submódulos guardam só um ponteiro.
    let pointer = std::fs::read_to_string(&dot_git).ok()?;
    Some(dot_git.parent()?.join(pointer.strip_prefix("gitdir:")?.trim()))
}

/// Commit atual, lido dos arquivos do repositório sem chamar o git.
pub fn head_commit(host_dir: &str) -> Option<String> {
    let dir = git_dir(host_dir)?;
    let head = std::fs::read_to_string(dir.join("HEAD")).ok()?;
    let Some(name) = head.trim().strip_prefix("ref: ") else {
        return Some(head.trim().to_string());
    };
    // Em worktrees as refs ficam no repositório principal.
    let common = std::fs::read_to_string(dir.join("commondir")).map_or_else(|_| dir.clone(), |c| dir.join(c.trim()));
    if let Ok(sha) = std::fs::read_to_string(common.join(name)) {
        return Some(sha.trim().to_string());
    }
    let packed = std::fs::read_to_string(common.join("packed-refs")).ok()?;
    packed.lines().find_map(|line| line.split_once(' ').filter(|(_, r)| *r == name).map(|(sha, _)| sha.to_string()))
}

/// Branch atual lida direto de `.git/HEAD`, barato o bastante para a visão geral.
pub fn current_branch(host_dir: &str) -> Option<String> {
    let head = std::fs::read_to_string(git_dir(host_dir)?.join("HEAD")).ok()?;
    let head = head.trim();
    Some(match head.strip_prefix("ref: refs/heads/") {
        Some(branch) => branch.to_string(),
        None => head.get(..7)?.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_do_servidor_que_ja_existe_aqui_aparece_uma_vez() {
        let all = parse_branches("*\trefs/heads/main\torigin/main\n \trefs/heads/feat/a\t\n \trefs/remotes/origin/main\t\n \trefs/remotes/origin/HEAD\t\n \trefs/remotes/origin/feat/b\t\n");
        assert_eq!(only_new_remotes(all).iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["main", "feat/a", "origin/feat/b"]);
    }

    #[test]
    fn le_a_contagem_de_linhas() {
        let counts = parse_numstat("3\t1\tsrc/a.rs\0-\t-\tlogo.png\x002\t0\t\x00velho.txt\0novo.txt\0");
        assert_eq!(counts["src/a.rs"], (3, 1));
        assert_eq!(counts["logo.png"], (0, 0));
        assert_eq!(counts["novo.txt"], (2, 0));
    }

    #[test]
    fn le_o_status_porcelain() {
        let raw = "# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0\
                   1 M. N... 100644 100644 100644 a b com espaço.txt\0\
                   2 R. N... 100644 100644 100644 a b R100 novo.txt\0velho.txt\0\
                   ? solto.txt\0";
        let head = parse_status(raw);
        assert_eq!((head.branch.as_str(), head.ahead, head.behind), ("main", 2, 1));
        assert_eq!(head.files[0].path, "com espaço.txt");
        assert!(head.files[0].staged && !head.files[0].unstaged);
        assert_eq!(head.files[1].orig.as_deref(), Some("velho.txt"));
        assert!(head.files[2].untracked);
    }

    #[test]
    fn interpreta_branches_mergeadas_e_nome_curto() {
        assert_eq!(short_name("origin/develop", true), "develop");
        assert_eq!(short_name("feature/x", false), "feature/x");
        let locals = parse_merged_local("*\tmain\n \tfeat/a\n \t(HEAD detached at abc)\n");
        assert_eq!(locals.len(), 1);
        assert_eq!(locals[0].name, "feat/a");
        assert!(!locals[0].remote);
        let remotes = parse_merged_remote("origin/HEAD\norigin/feat/a\norigin\n");
        assert_eq!(remotes.len(), 1);
        assert_eq!(remotes[0].name, "origin/feat/a");
        assert!(remotes[0].remote);
    }

    #[test]
    fn valida_stash_hash_e_arquivos_do_commit() {
        assert!(check_stash_ref("stash@{0}").is_ok());
        assert!(check_stash_ref("stash@{12}").is_ok());
        assert!(check_stash_ref("--all").is_err());
        assert!(check_hash("a1b2c3d").is_ok());
        assert!(check_hash("--flag").is_err());

        let stashes = parse_stashes("stash@{0}\t15/12 10:00\tWIP on main: ajuste\n");
        assert_eq!(stashes, vec![StashEntry { index: "stash@{0}".into(), date: "15/12 10:00".into(), message: "WIP on main: ajuste".into() }]);

        let mut counts = HashMap::new();
        counts.insert("novo.rs".to_string(), (5, 2));
        counts.insert("a.rs".to_string(), (1, 0));
        let files = parse_commit_files("A\0a.rs\0R100\0velho.rs\0novo.rs\0", &counts);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0], CommitFile { path: "a.rs".into(), code: 'A', added: 1, removed: 0 });
        assert_eq!(files[1], CommitFile { path: "novo.rs".into(), code: 'R', added: 5, removed: 2 });
    }

    #[test]
    fn interpreta_worktrees_porcelain_e_valida_entradas() {
        let porcelain = "\
worktree /repos/app
HEAD 1111111111111111111111111111111111111111
branch refs/heads/main

worktree /repos/app-feat
HEAD 2222222222222222222222222222222222222222
branch refs/heads/feat/ci

worktree /repos/app-detached
HEAD 3333333333333333333333333333333333333333
detached

worktree /repos/app-bare
bare
";
        let list = parse_worktrees(porcelain);
        assert_eq!(
            list,
            vec![
                Worktree {
                    path: "/repos/app".into(),
                    head: "1111111111111111111111111111111111111111".into(),
                    branch: Some("main".into()),
                    bare: false,
                    main: true,
                },
                Worktree {
                    path: "/repos/app-feat".into(),
                    head: "2222222222222222222222222222222222222222".into(),
                    branch: Some("feat/ci".into()),
                    bare: false,
                    main: false,
                },
                Worktree {
                    path: "/repos/app-detached".into(),
                    head: "3333333333333333333333333333333333333333".into(),
                    branch: None,
                    bare: false,
                    main: false,
                },
                Worktree {
                    path: "/repos/app-bare".into(),
                    head: String::new(),
                    branch: None,
                    bare: true,
                    main: false,
                },
            ]
        );

        assert!(check_worktree_path("../app-wt").is_ok());
        assert!(check_worktree_path("").is_err());
        assert!(check_worktree_path("   ").is_err());
        assert!(check_worktree_path("-f").is_err());
        assert!(check_worktree_path("pasta\nmaliciosa").is_err());

        assert!(check_ref("feat/worktree").is_ok());
        assert!(check_ref("origin/main").is_ok());
        assert!(check_ref("").is_err());
        assert!(check_ref("--force").is_err());
        assert!(check_ref("feat..main").is_err());
        assert!(check_ref("a b").is_err());
        assert!(check_ref("branch.lock").is_err());
    }

    #[test]
    fn interpreta_conflitos_e_valida_caminho_relativo() {
        let content = "\
fn main() {
<<<<<<< HEAD
    let a = 1;
    let b = 2;
=======
    let a = 10;
>>>>>>> feature/auth-v2
    println!(\"{a}\");
<<<<<<< ours
    old();
=======
    new();
>>>>>>> origin/main
}
";
        let parsed = parse_conflicts("src/main.rs", content);
        assert_eq!(parsed.path, "src/main.rs");
        assert_eq!(parsed.raw, content);
        assert_eq!(
            parsed.hunks,
            vec![
                ConflictHunk {
                    index: 0,
                    ours_label: "HEAD".into(),
                    ours: "    let a = 1;\n    let b = 2;".into(),
                    theirs_label: "feature/auth-v2".into(),
                    theirs: "    let a = 10;".into(),
                    start_line: 2,
                    end_line: 7,
                },
                ConflictHunk {
                    index: 1,
                    ours_label: "ours".into(),
                    ours: "    old();".into(),
                    theirs_label: "origin/main".into(),
                    theirs: "    new();".into(),
                    start_line: 9,
                    end_line: 13,
                },
            ]
        );

        let crlf = "<<<<<<< HEAD\r\nlinha 1\r\n=======\r\nlinha 2\r\n>>>>>>> feat/crlf\r\n";
        let parsed_crlf = parse_conflicts("a.txt", crlf);
        assert_eq!(parsed_crlf.hunks.len(), 1);
        assert_eq!(parsed_crlf.hunks[0].ours, "linha 1");
        assert_eq!(parsed_crlf.hunks[0].theirs, "linha 2");
        assert_eq!(parsed_crlf.hunks[0].ours_label, "HEAD");
        assert_eq!(parsed_crlf.hunks[0].theirs_label, "feat/crlf");
        assert_eq!((parsed_crlf.hunks[0].start_line, parsed_crlf.hunks[0].end_line), (1, 5));

        assert!(check_rel_path("src/main.rs").is_ok());
        assert!(check_rel_path("README.md").is_ok());
        assert!(check_rel_path("").is_err());
        assert!(check_rel_path(".").is_err());
        assert!(check_rel_path("../segredo.txt").is_err());
        assert!(check_rel_path("src/../segredo.txt").is_err());
        assert!(check_rel_path("src\\..\\segredo.txt").is_err());
        assert!(check_rel_path("/etc/passwd").is_err());
        assert!(check_rel_path("C:\\Windows\\win.ini").is_err());
        assert!(check_rel_path("-malicioso.txt").is_err());
        assert!(check_rel_path("a\0b.txt").is_err());
    }

    #[test]
    fn le_a_distancia_das_branches_e_quem_fez_os_commits() {
        let t = parse_tracking("*\tmain\torigin/main\tbehind 5\t1700000000\n \tfeature/x\torigin/feature/x\tahead 2, behind 1\t1700000001\n \tvelha\torigin/velha\tgone\t10\n \tlocal\t\t\t20\n");
        assert_eq!((t[0].current, t[0].ahead, t[0].behind), (true, 0, 5));
        assert_eq!((t[1].name.as_str(), t[1].ahead, t[1].behind, t[1].at), ("feature/x", 2, 1, 1700000001));
        assert!(t[2].gone && t[2].ahead == 0);
        assert_eq!(t[3].upstream, None);
        let a = parse_activity("abc\x1fana@x.com\x1fAna\x1f1700000000\x1ffeat: a\tb\nlinha quebrada\n");
        assert_eq!(a, vec![Activity { hash: "abc".into(), email: "ana@x.com".into(), author: "Ana".into(), at: 1700000000, subject: "feat: a\tb".into() }]);
    }

    /// Fluxo completo com o git real e um remoto local: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn fluxo_de_git_de_verdade() {
        let root = std::env::temp_dir().join("sheepdesk-git");
        let _ = std::fs::remove_dir_all(&root);
        let work = root.join("work com espaço");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(root.join("remote")).unwrap();
        let open = |dir: &Path| locate(&runner::resolve(dir.to_str().unwrap()).unwrap()).unwrap();

        open(&root.join("remote")).git(&["init", "--bare", "-b", "main"]).unwrap();
        assert!(open(&work).at_root().unwrap().is_none());
        let raw = open(&work);
        for args in [
            &["init", "-b", "main"][..],
            &["config", "user.name", "Teste"],
            &["config", "user.email", "teste@example.com"],
            &["remote", "add", "origin", "../remote"],
        ] {
            raw.git(args).unwrap();
        }
        let repo = open(&work).at_root().unwrap().unwrap();

        let name = "ação nova.txt";
        std::fs::write(work.join(name), "um\n").unwrap();
        let status = repo.status().unwrap();
        assert_eq!(status.head.files[0].path, name);
        assert!(repo.diff(name, None, false, true, false).unwrap().contains("+um"));

        repo.stage(&[name.into()]).unwrap();
        assert!(repo.status().unwrap().head.files[0].staged);
        repo.unstage(&[name.into()]).unwrap();
        assert!(!repo.status().unwrap().head.files[0].staged);
        repo.stage(&[name.into()]).unwrap();

        let message = "feat: \"aspas\" $HOME 'e' acentuação";
        repo.commit(message).unwrap();
        assert_eq!(repo.status().unwrap().log[0].subject, message);
        repo.push().unwrap();
        assert_eq!(repo.status().unwrap().head.upstream.as_deref(), Some("origin/main"));
        assert_eq!(current_branch(work.to_str().unwrap()).as_deref(), Some("main"));

        let base = repo.rev("origin/main").unwrap();
        assert_eq!(head_commit(work.to_str().unwrap()).as_deref(), Some(base.as_str()));
        repo.create_branch("feature/x", "origin/main").unwrap();
        assert!(repo.between(&base, "feature/x").unwrap().is_empty());
        let status = repo.status().unwrap();
        assert_eq!((status.head.branch.as_str(), status.head.upstream), ("feature/x", None));
        assert!(status.branches.iter().any(|b| b.remote && b.name == "origin/main"));
        assert!(repo.create_branch("--force", "main").is_err());
        repo.switch("origin/main", true).unwrap();
        assert_eq!(repo.status().unwrap().head.branch, "main");

        repo.switch("feature/x", false).unwrap();
        std::fs::write(work.join("outro.txt"), "x").unwrap();
        repo.stage(&["outro.txt".into()]).unwrap();
        repo.commit("na branch").unwrap();
        assert_eq!(repo.between(&base, "feature/x").unwrap()[0].subject, "na branch");
        repo.switch("main", false).unwrap();
        std::fs::write(work.join(name), "dois\n").unwrap();
        assert!(repo.diff(name, None, false, false, false).unwrap().contains("+dois"));
        repo.fetch().unwrap();
        repo.pull().unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }
}
