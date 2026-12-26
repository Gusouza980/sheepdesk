use super::*;
use crate::runner::Runner;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Lab(PathBuf);

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

impl Lab {
    fn new(name: &str) -> Lab {
        let root = std::env::temp_dir().join(format!("sheepdesk-start-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        for (k, v) in [("user.name", "Teste"), ("user.email", "teste@example.com"), ("commit.gpgsign", "false"), ("core.hooksPath", "/dev/null")] {
            git(&root, &["config", k, v]);
        }
        let lab = Lab(root);
        lab.commit("a.txt");
        lab
    }

    fn commit(&self, file: &str) -> String {
        std::fs::write(self.0.join(file), file).unwrap();
        git(&self.0, &["add", "-A"]);
        git(&self.0, &["commit", "-qm", file]);
        git(&self.0, &["rev-parse", "HEAD"])
    }

    fn repo(&self) -> Repo {
        Repo::at(Runner::Native, self.0.to_string_lossy().into_owned())
    }

    fn state(&self) -> String {
        git(&self.0, &["status", "--porcelain", "--branch"]) + &git(&self.0, &["for-each-ref"])
    }

    /// A recusa não pode ter mexido em nada.
    fn refuses(&self, locked: &[String], place: Place, branch: &str, base: &str, accepted: bool) {
        let before = self.state();
        assert!(prepare(&self.repo(), locked, place, branch, base, accepted).is_err(), "{place:?} {branch}");
        assert_eq!(self.state(), before);
    }
}

#[test]
fn branch_nova_na_pasta_do_projeto() {
    let lab = Lab::new("nova");
    for (branch, base) in [("main", "main"), ("x", "x"), ("x", "nao-existe"), ("--force", "main")] {
        lab.refuses(&[], Place::Branch, branch, base, true);
    }
    lab.refuses(&["homolog".into()], Place::Branch, "homolog", "main", true);
    std::fs::write(lab.0.join("solto.txt"), "meu").unwrap();
    lab.refuses(&[], Place::Branch, "feat/a", "main", true);
    std::fs::remove_file(lab.0.join("solto.txt")).unwrap();

    let ready = prepare(&lab.repo(), &[], Place::Branch, "feat/a", "main", false).unwrap();
    assert_eq!(ready, Ready { branch: "feat/a".into(), base: "main".into(), start: String::new() });
    assert_eq!(git(&lab.0, &["branch", "--show-current"]), "feat/a");
    // A branch da tarefa já existia: volta para ela, sem recriar.
    let tip = lab.commit("b.txt");
    git(&lab.0, &["switch", "-q", "main"]);
    prepare(&lab.repo(), &[], Place::Branch, "feat/a", "main", false).unwrap();
    assert_eq!(git(&lab.0, &["rev-parse", "HEAD"]), tip);
}

#[test]
fn na_branch_atual() {
    let lab = Lab::new("atual");
    let first = git(&lab.0, &["rev-parse", "HEAD"]);
    lab.refuses(&[], Place::Current, "main", "main", false);
    lab.refuses(&[], Place::Current, "outra", "main", true);
    let here = prepare(&lab.repo(), &[], Place::Current, "main", "ignorada", true).unwrap();
    assert_eq!(here, Ready { branch: "main".into(), base: "main".into(), start: first });

    git(&lab.0, &["switch", "-qc", "feat/a"]);
    let tip = lab.commit("b.txt");
    let free = prepare(&lab.repo(), &[], Place::Current, "feat/a", "", false).unwrap();
    assert_eq!(free, Ready { branch: "feat/a".into(), base: "main".into(), start: tip });
    lab.refuses(&["feat/a".into()], Place::Current, "feat/a", "", false);
    std::fs::write(lab.0.join("a.txt"), "mexido").unwrap();
    lab.refuses(&[], Place::Current, "feat/a", "", true);
    git(&lab.0, &["checkout", "-q", "--", "a.txt"]);
    git(&lab.0, &["checkout", "-q", "--detach"]);
    lab.refuses(&[], Place::Current, "(detached)", "", true);
}

#[test]
fn projeto_sem_commit_recusa() {
    let lab = Lab::new("vazio");
    std::fs::remove_dir_all(lab.0.join(".git")).unwrap();
    std::fs::remove_file(lab.0.join("a.txt")).unwrap();
    git(&lab.0, &["init", "-q", "-b", "main"]);
    assert!(prepare(&lab.repo(), &[], Place::Current, "main", "main", true).is_err());
}

fn session(branch: &str, base: &str, path: &str) -> AiSessionRecord {
    AiSessionRecord {
        id: "s".into(), project_id: 1, agent: "claude".into(), model: String::new(), branch: branch.into(), base_branch: base.into(), worktree_path: path.into(),
        prompt: String::new(), permission_mode: "default".into(), task_id: None, status: "running".into(), created_at: 1, updated_at: 1, arena_id: None,
    }
}

#[test]
fn mudancas_na_main_aparecem_antes_e_depois_do_commit() {
    let lab = Lab::new("mudancas");
    let repo = lab.repo();
    let ready = prepare(&repo, &[], Place::Current, "main", "main", true).unwrap();
    let path = lab.0.to_string_lossy().into_owned();
    let s = session(&ready.branch, &ready.base, &path);
    let work = crate::work::Work { start: ready.start, ..Default::default() };
    let seen = || crate::work::see(Some(&repo), Some((&repo, path.as_str())), &s, &work, false);
    let diff = || sessions::collect_worktree_diff(&repo, &s, &work.start).unwrap();
    assert_eq!((seen().files, seen().ahead), (0, 0));

    std::fs::write(lab.0.join("novo.txt"), "da IA\n").unwrap();
    assert_eq!((seen().files, seen().ahead), (1, 0));
    assert!(diff().1.contains("novo.txt"));

    lab.commit("novo.txt");
    assert_eq!((seen().files, seen().ahead), (0, 1));
    let (files, text, commits) = diff();
    assert!(files.is_empty() && text.contains("novo.txt"));
    assert_eq!(commits.len(), 1);
    assert!(crate::work::in_place(&s));
}

#[test]
fn a_limpeza_nao_apaga_a_branch_que_ja_existia() {
    let ours = crate::work::Work::default();
    let theirs = crate::work::Work { start: "a".repeat(40), ..Default::default() };
    assert!(crate::work_clean::keeps(&ours, true).is_ok());
    assert!(crate::work_clean::keeps(&theirs, false).is_ok());
    assert!(crate::work_clean::keeps(&theirs, true).is_err());
}

#[test]
fn acesso_total() {
    assert!(full_access("default", true, false).is_ok());
    assert!(full_access("auto", false, true).is_ok());
    assert!(full_access("auto", false, false).is_err());
    assert!(full_access(" auto ", true, true).is_err());
}

#[test]
fn escolhas_da_tela() {
    let flow: Flow = serde_json::from_str(r#"{"place":"current","accept_main":true}"#).unwrap();
    assert_eq!((flow.place, flow.accept_main, flow.accept_full, flow.timer), (Place::Current, true, false, false));
    assert_eq!(serde_json::from_str::<Flow>("{}").unwrap().place, Place::Worktree);
}
