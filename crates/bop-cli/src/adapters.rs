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
