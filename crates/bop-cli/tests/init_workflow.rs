//! A freshly initialised project must be able to dispatch a card without
//! copying anything out of the bop source tree.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn bop_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_bop"))
}

#[test]
fn fresh_init_installs_adapters_and_locks_and_dispatches() {
    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");
    let run = |args: &[&str]| {
        Command::new(bop_bin())
            .current_dir(td.path())
            .args(["--cards-dir", cards.to_str().unwrap()])
            .args(args)
            .status()
            .unwrap()
    };

    assert!(run(&["init"]).success());
    assert!(cards.join(".locks").is_dir(), ".locks missing after init");
    assert!(
        td.path().join("adapters/mock.nu").is_file(),
        "init did not install the mock adapter"
    );

    // init keeps runtime state out of version control, and only once.
    let ignore = fs::read_to_string(td.path().join(".gitignore")).unwrap();
    for entry in [".cards/", ".worktrees/", "adapters/mock.nu"] {
        assert_eq!(
            ignore.lines().filter(|l| *l == entry).count(),
            1,
            "{entry} not listed exactly once in .gitignore:\n{ignore}"
        );
    }

    // Re-running init must not clobber local adapter edits.
    fs::write(td.path().join("adapters/mock.nu"), "# local edit\n").unwrap();
    assert!(run(&["init"]).success());
    assert_eq!(
        fs::read_to_string(td.path().join("adapters/mock.nu")).unwrap(),
        "# local edit\n"
    );
    assert_eq!(
        fs::read_to_string(td.path().join(".gitignore")).unwrap(),
        ignore,
        "second init changed .gitignore"
    );
    // Restore a working mock adapter for the dispatch below.
    let real = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../adapters/mock.nu");
    fs::copy(real, td.path().join("adapters/mock.nu")).unwrap();

    assert!(run(&["new", "implement", "job1"]).success());
    assert!(run(&["dispatcher", "--once"]).success());

    let done: Vec<_> = fs::read_dir(cards.join("done"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        done.iter()
            .any(|n| n.ends_with("-job1.bop") || n == "job1.bop"),
        "card not in done/: {done:?}"
    );
}
