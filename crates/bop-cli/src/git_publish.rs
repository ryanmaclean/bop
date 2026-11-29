//! Plain-git publish step for the merge gate (`--vcs-engine git`).
//!
//! Commits whatever the agent left in the card's worktree, merges the card
//! branch into the branch checked out in the main worktree, then removes the
//! worktree and the branch. No Graphite, no remote and no network involved.

use std::fs;
use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// `-c user.*` overrides, only when git has no identity configured.
fn identity_args(dir: &Path) -> Vec<&'static str> {
    match git(dir, &["config", "user.email"]) {
        Ok(email) if !email.is_empty() => Vec::new(),
        _ => vec!["-c", "user.name=bop", "-c", "user.email=bop@localhost"],
    }
}

fn git_with_identity(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut full = identity_args(dir);
    full.extend_from_slice(args);
    git(dir, &full)
}

/// Commit `ws_path`, merge its branch into the branch checked out in
/// `git_root`, and clean up. Returns the branch that was merged. On a failed
/// merge the merge is aborted and the card branch and worktree are kept.
pub fn publish(ws_path: &Path, git_root: &Path, card_id: &str) -> Result<String, String> {
    git(ws_path, &["add", "-A"])?;
    let has_staged = Command::new("git")
        .args(["diff", "--cached", "--quiet"])
        .current_dir(ws_path)
        .status()
        .map(|s| s.code() == Some(1))
        .unwrap_or(false);
    let message = format!("bop: {card_id}");
    if has_staged {
        git_with_identity(ws_path, &["commit", "-m", &message])?;
    }

    let branch = git(ws_path, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if branch == "HEAD" {
        return Err("card worktree is on a detached HEAD".to_string());
    }
    let base = git(git_root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if base == branch {
        return Err(format!("main worktree is on the card branch {branch}"));
    }

    if let Err(e) = git_with_identity(git_root, &["merge", "--no-ff", "-m", &message, &branch]) {
        let _ = git(git_root, &["merge", "--abort"]);
        return Err(format!("merge of {branch} into {base} failed: {e}"));
    }

    let _ = fs::remove_dir_all(ws_path.join("target"));
    let ws = ws_path.to_string_lossy();
    git(git_root, &["worktree", "remove", "--force", &ws])?;
    git(git_root, &["branch", "-d", &branch])?;
    Ok(branch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn init_repo() -> tempfile::TempDir {
        let td = tempdir().unwrap();
        let p = td.path();
        git(p, &["init", "-q", "-b", "main"]).unwrap();
        git(p, &["config", "user.email", "t@example.com"]).unwrap();
        git(p, &["config", "user.name", "t"]).unwrap();
        fs::write(p.join("a.txt"), "base\n").unwrap();
        git(p, &["add", "-A"]).unwrap();
        git(p, &["commit", "-q", "-m", "init"]).unwrap();
        td
    }

    fn add_worktree(root: &Path, branch: &str) -> std::path::PathBuf {
        let ws = root.join(".worktrees").join(branch.replace('/', "-"));
        git(
            root,
            &["worktree", "add", "-q", "-b", branch, ws.to_str().unwrap()],
        )
        .unwrap();
        ws
    }

    #[test]
    fn merges_card_changes_into_base_and_cleans_up() {
        let repo = init_repo();
        let ws = add_worktree(repo.path(), "job/x");
        fs::write(ws.join("new.txt"), "hello\n").unwrap();

        let branch = publish(&ws, repo.path(), "x").unwrap();

        assert_eq!(branch, "job/x");
        assert_eq!(
            fs::read_to_string(repo.path().join("new.txt")).unwrap(),
            "hello\n"
        );
        assert!(!ws.exists(), "worktree should be removed");
        let branches = git(repo.path(), &["branch", "--list", "job/x"]).unwrap();
        assert!(branches.is_empty(), "card branch should be deleted");
        let log = git(repo.path(), &["log", "--format=%s", "-n", "2"]).unwrap();
        assert!(log.contains("bop: x"), "log was: {log}");
    }

    #[test]
    fn card_with_no_changes_merges_cleanly() {
        let repo = init_repo();
        let ws = add_worktree(repo.path(), "job/empty");
        publish(&ws, repo.path(), "empty").unwrap();
        assert!(!ws.exists());
    }

    #[test]
    fn conflicting_merge_is_aborted_and_card_branch_kept() {
        let repo = init_repo();
        let ws = add_worktree(repo.path(), "job/c");
        fs::write(ws.join("a.txt"), "card\n").unwrap();
        // The base moves on and touches the same line.
        fs::write(repo.path().join("a.txt"), "main\n").unwrap();
        git(repo.path(), &["commit", "-q", "-am", "main edit"]).unwrap();

        let err = publish(&ws, repo.path(), "c").unwrap_err();

        assert!(err.contains("merge of job/c into main failed"), "{err}");
        assert_eq!(
            fs::read_to_string(repo.path().join("a.txt")).unwrap(),
            "main\n"
        );
        assert!(git(
            repo.path(),
            &["status", "--porcelain", "--untracked-files=no"]
        )
        .unwrap()
        .is_empty());
        assert!(ws.exists(), "worktree kept for inspection");
        assert!(!git(repo.path(), &["branch", "--list", "job/c"])
            .unwrap()
            .is_empty());
    }
}
