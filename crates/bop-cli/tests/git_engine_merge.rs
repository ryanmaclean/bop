//! End to end with the default plain-git engine: init, new, dispatch, merge.
//! The agent's change must land on the base branch and the card in merged/.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn bop_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_bop"))
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn card_in(cards: &Path, state: &str, id: &str) -> bool {
    fs::read_dir(cards.join(state))
        .map(|rd| {
            rd.flatten().any(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n == format!("{id}.bop") || n.ends_with(&format!("-{id}.bop"))
            })
        })
        .unwrap_or(false)
}

#[test]
fn merge_gate_merges_card_branch_into_base_branch() {
    let td = tempfile::tempdir().unwrap();
    let repo = td.path();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["config", "user.email", "t@example.com"]);
    git(repo, &["config", "user.name", "t"]);
    fs::write(repo.join("README.md"), "base\n").unwrap();
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "-m", "init"]);

    let cards = repo.join(".cards");
    let run = |args: &[&str]| {
        Command::new(bop_bin())
            .current_dir(repo)
            .args(["--cards-dir", cards.to_str().unwrap()])
            .args(args)
            .status()
            .unwrap()
    };

    assert!(run(&["init"]).success());
    // An adapter that makes a real change in the card worktree.
    fs::write(
        repo.join("adapters/mock.nu"),
        "#!/usr/bin/env nu\ndef main [workdir: string, ...rest] {\n  \"from the agent\\n\" | save --force ($workdir | path join agent.txt)\n}\n",
    )
    .unwrap();

    assert!(run(&["new", "implement", "job1"]).success());
    assert!(run(&["dispatcher", "--once"]).success());
    assert!(card_in(&cards, "done", "job1"), "card should be in done/");

    assert!(run(&["merge-gate", "--once"]).success());
    assert!(
        card_in(&cards, "merged", "job1"),
        "card should be in merged/"
    );
    assert_eq!(
        fs::read_to_string(repo.join("agent.txt")).unwrap(),
        "from the agent\n"
    );
    assert!(git(repo, &["branch", "--list", "job/job1"]).is_empty());
    assert!(git(repo, &["log", "--format=%s"]).contains("bop: job1"));
}
