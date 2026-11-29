//! Built-in adapter scripts, embedded in the binary.
//!
//! `bop init` writes these into `<project>/adapters/` so a fresh project can
//! dispatch cards without copying the adapters out of the bop source tree.
//! Existing files are never overwritten, so local edits survive a re-init.

use std::fs;
use std::path::Path;

const ADAPTERS: &[(&str, &str)] = &[
    ("aider.nu", include_str!("../../../adapters/aider.nu")),
    ("claude.nu", include_str!("../../../adapters/claude.nu")),
    ("codex.nu", include_str!("../../../adapters/codex.nu")),
    ("gemini.nu", include_str!("../../../adapters/gemini.nu")),
    ("goose.nu", include_str!("../../../adapters/goose.nu")),
    ("mock.nu", include_str!("../../../adapters/mock.nu")),
    ("ollama.nu", include_str!("../../../adapters/ollama.nu")),
    ("opencode.nu", include_str!("../../../adapters/opencode.nu")),
    (
        "timeout_wrapper.nu",
        include_str!("../../../adapters/timeout_wrapper.nu"),
    ),
];

/// Ensure `<project_root>/.gitignore` ignores the runtime state bop creates:
/// the cards directory, agent worktrees and the adapters `bop init` installed.
/// Idempotent: entries that are already listed are not added again, and
/// existing content is never rewritten. Returns the entries that were added.
pub fn ensure_gitignore(project_root: &Path, cards_root: &Path) -> anyhow::Result<Vec<String>> {
    let cards_entry = match cards_root.strip_prefix(project_root) {
        Ok(rel) if !rel.as_os_str().is_empty() => format!("{}/", rel.display()),
        _ => ".cards/".to_string(),
    };
    let mut wanted = vec![cards_entry, ".worktrees/".to_string()];
    wanted.extend(ADAPTERS.iter().map(|(name, _)| format!("adapters/{name}")));

    let path = project_root.join(".gitignore");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let listed = |entry: &str| {
        let bare = entry.trim_end_matches('/');
        existing.lines().any(|l| {
            let l = l.trim().trim_start_matches('/');
            l == entry || l == bare
        })
    };
    let added: Vec<String> = wanted.into_iter().filter(|e| !listed(e)).collect();
    if added.is_empty() {
        return Ok(added);
    }
    let mut out = existing;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str("# bop runtime state (added by `bop init`)\n");
    for entry in &added {
        out.push_str(entry);
        out.push('\n');
    }
    fs::write(&path, out)?;
    Ok(added)
}

/// Install any missing built-in adapters under `<project_root>/adapters/`.
/// Returns the names of the files that were written.
pub fn seed_adapters(project_root: &Path) -> anyhow::Result<Vec<String>> {
    let dir = project_root.join("adapters");
    fs::create_dir_all(&dir)?;
    let mut written = Vec::new();
    for (name, body) in ADAPTERS {
        let path = dir.join(name);
        if path.exists() {
            continue;
        }
        fs::write(&path, body)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        }
        written.push((*name).to_string());
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn seeds_all_adapters_including_mock() {
        let td = tempdir().unwrap();
        let written = seed_adapters(td.path()).unwrap();
        assert_eq!(written.len(), ADAPTERS.len());
        for (name, body) in ADAPTERS {
            let path = td.path().join("adapters").join(name);
            assert_eq!(&fs::read_to_string(path).unwrap(), body);
        }
    }

    #[cfg(unix)]
    #[test]
    fn seeded_adapters_are_executable() {
        use std::os::unix::fs::PermissionsExt;
        let td = tempdir().unwrap();
        seed_adapters(td.path()).unwrap();
        let mode = fs::metadata(td.path().join("adapters/mock.nu"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }

    #[test]
    fn gitignore_is_created_and_idempotent() {
        let td = tempdir().unwrap();
        let cards = td.path().join(".cards");
        let added = ensure_gitignore(td.path(), &cards).unwrap();
        assert!(added.contains(&".cards/".to_string()));
        assert!(added.contains(&".worktrees/".to_string()));
        assert!(added.contains(&"adapters/mock.nu".to_string()));
        let first = fs::read_to_string(td.path().join(".gitignore")).unwrap();
        assert!(ensure_gitignore(td.path(), &cards).unwrap().is_empty());
        assert_eq!(
            fs::read_to_string(td.path().join(".gitignore")).unwrap(),
            first
        );
    }

    #[test]
    fn gitignore_keeps_existing_lines_and_skips_listed_entries() {
        let td = tempdir().unwrap();
        fs::write(td.path().join(".gitignore"), "target\n/.cards\n").unwrap();
        let added = ensure_gitignore(td.path(), &td.path().join(".cards")).unwrap();
        assert!(!added.contains(&".cards/".to_string()));
        assert!(added.contains(&".worktrees/".to_string()));
        let body = fs::read_to_string(td.path().join(".gitignore")).unwrap();
        assert!(body.starts_with("target\n/.cards\n"));
    }

    #[test]
    fn never_overwrites_existing_adapters() {
        let td = tempdir().unwrap();
        let dir = td.path().join("adapters");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("mock.nu"), "# local edit\n").unwrap();
        let written = seed_adapters(td.path()).unwrap();
        assert!(!written.contains(&"mock.nu".to_string()));
        assert_eq!(
            fs::read_to_string(dir.join("mock.nu")).unwrap(),
            "# local edit\n"
        );
        assert!(seed_adapters(td.path()).unwrap().is_empty());
    }
}
