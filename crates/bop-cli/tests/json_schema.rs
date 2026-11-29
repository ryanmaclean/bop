//! Every subcommand that prints JSON labels it with a versioned `schema`
//! (`bop.<command>.v<N>`), and the set of such subcommands cannot grow
//! without being listed here.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::Value;

fn bop_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_bop"))
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// One JSON document on stdout.
    Doc,
    /// One JSON document per line.
    Lines,
    /// A JSON array of objects; each element carries the schema.
    Array,
}

struct Case {
    args: &'static [&'static str],
    schema: &'static str,
    shape: Shape,
}

const CASES: &[Case] = &[
    Case {
        args: &["list", "--json"],
        schema: "bop.list.v1",
        shape: Shape::Lines,
    },
    Case {
        args: &["replay", "card1", "--json"],
        schema: "bop.replay.v1",
        shape: Shape::Array,
    },
    Case {
        args: &["events", "--json"],
        schema: "bop.events.v1",
        shape: Shape::Lines,
    },
    Case {
        args: &["providers", "--json"],
        schema: "bop.providers.v1",
        shape: Shape::Doc,
    },
    Case {
        args: &["stats", "--json"],
        schema: "bop.stats.v1",
        shape: Shape::Doc,
    },
    Case {
        args: &["costs", "--json"],
        schema: "bop.costs.v1",
        shape: Shape::Doc,
    },
    Case {
        args: &["decision-benchmark", "--json"],
        schema: "bop.decision_benchmark.v1",
        shape: Shape::Doc,
    },
    Case {
        args: &["policy", "check", "--json"],
        schema: "bop.policy.check.v1",
        shape: Shape::Doc,
    },
    Case {
        args: &[
            "benchmark",
            "spec.md",
            "--providers",
            "mock,mock2",
            "--json",
        ],
        schema: "bop.benchmark.v1",
        shape: Shape::Doc,
    },
    // These print JSON without a --json flag.
    Case {
        args: &["translog", "show", "card1"],
        schema: "bop.translog.view.v1",
        shape: Shape::Doc,
    },
    Case {
        args: &["translog", "verify", "card1"],
        schema: "bop.translog.verify.v1",
        shape: Shape::Doc,
    },
    Case {
        args: &["translog", "verify", "--all"],
        schema: "bop.translog.verify_all.v1",
        shape: Shape::Doc,
    },
    Case {
        args: &["translog", "bench", "--dir", "bench-scratch"],
        schema: "ryanlab.bench.v1",
        shape: Shape::Doc,
    },
];

/// `<namespace>.<name>[.<name>...].v<N>`
fn is_versioned_schema(s: &str) -> bool {
    let Some((name, version)) = s.rsplit_once(".v") else {
        return false;
    };
    !version.is_empty()
        && version.chars().all(|c| c.is_ascii_digit())
        && name.contains('.')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_')
}

struct Project {
    dir: tempfile::TempDir,
}

impl Project {
    fn run(&self, args: &[&str]) -> Output {
        let td = self.dir.path();
        Command::new(bop_bin())
            .current_dir(td)
            // Keep provider probes away from the developer's real credentials.
            .env("HOME", td.join("home"))
            .env_remove("BOP_TRANSLOG")
            .args(["--cards-dir", td.join(".cards").to_str().unwrap()])
            .args(args)
            .output()
            .unwrap()
    }

    fn card_dir(&self) -> PathBuf {
        let pending = self.dir.path().join(".cards/pending");
        fs::read_dir(pending)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.to_string_lossy().ends_with("card1.bop"))
            .expect("card1 in pending/")
    }
}

fn project() -> Project {
    let p = Project {
        dir: tempfile::tempdir().unwrap(),
    };
    fs::create_dir_all(p.dir.path().join("home")).unwrap();
    assert!(p.run(&["init"]).status.success(), "bop init failed");
    let new = p.run(&["new", "implement", "card1"]);
    assert!(new.status.success(), "bop new failed");

    // Something for replay and events to print.
    let logs = p.card_dir().join("logs");
    fs::create_dir_all(&logs).unwrap();
    fs::write(
        logs.join("events.jsonl"),
        "{\"ts\":\"2026-03-02T00:00:00Z\",\"event\":\"start\",\"state\":\"running\"}\n",
    )
    .unwrap();
    fs::write(
        p.dir.path().join(".cards/events.jsonl"),
        serde_json::json!({
            "eventType": "START",
            "eventTime": "2026-03-02T00:00:00Z",
            "run": { "runId": "r1" },
            "job": { "namespace": "bop", "name": "card1" },
            "inputs": [],
            "outputs": [],
            "producer": "https://example.invalid/bop",
            "schemaUrl": "https://openlineage.io/spec/2-0-2/OpenLineage.json#/$defs/RunEvent"
        })
        .to_string()
            + "\n",
    )
    .unwrap();
    // replay only searches done/, merged/, failed/ and running/.
    let card = p.card_dir();
    fs::rename(
        &card,
        p.dir
            .path()
            .join(".cards/done")
            .join(card.file_name().unwrap()),
    )
    .unwrap();
    fs::write(p.dir.path().join("spec.md"), "# Spec\nSay hello.\n").unwrap();
    p
}

fn documents(shape: Shape, stdout: &str) -> Vec<Value> {
    match shape {
        Shape::Doc => vec![serde_json::from_str(stdout)
            .unwrap_or_else(|e| panic!("stdout is not one JSON document: {e}\n{stdout}"))],
        Shape::Lines => stdout
            .lines()
            .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("bad JSON line: {e}\n{l}")))
            .collect(),
        Shape::Array => {
            let v: Value = serde_json::from_str(stdout)
                .unwrap_or_else(|e| panic!("stdout is not a JSON array: {e}\n{stdout}"));
            v.as_array().expect("JSON array").clone()
        }
    }
}

#[test]
fn every_json_output_carries_a_versioned_schema() {
    let p = project();
    for case in CASES {
        let out = p.run(case.args);
        let cmd = case.args.join(" ");
        let stdout = String::from_utf8_lossy(&out.stdout);
        // `translog verify` exits 1 on divergence but still prints its JSON.
        assert!(
            out.status.success() || cmd.starts_with("translog verify"),
            "bop {cmd} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let docs = documents(case.shape, &stdout);
        assert!(!docs.is_empty(), "bop {cmd} printed no JSON");
        for doc in docs {
            let schema = doc["schema"]
                .as_str()
                .unwrap_or_else(|| panic!("bop {cmd}: no string `schema` field in {doc}"));
            assert_eq!(schema, case.schema, "bop {cmd}");
            assert!(
                is_versioned_schema(schema),
                "bop {cmd}: `{schema}` is not <name>.v<N>"
            );
        }
    }
}

/// Every command path whose --help advertises `--json`.
fn json_commands(p: &Project) -> BTreeSet<Vec<String>> {
    fn walk(p: &Project, path: &mut Vec<String>, found: &mut BTreeSet<Vec<String>>) {
        let mut args: Vec<&str> = path.iter().map(String::as_str).collect();
        args.push("--help");
        let help = String::from_utf8_lossy(&p.run(&args).stdout).into_owned();
        if help.contains("--json") {
            found.insert(path.clone());
        }
        let mut in_commands = false;
        for line in help.lines() {
            if line.starts_with("Commands:") {
                in_commands = true;
                continue;
            }
            if in_commands && !line.starts_with("  ") {
                break;
            }
            if in_commands {
                if let Some(name) = line.split_whitespace().next() {
                    if name != "help" {
                        path.push(name.to_string());
                        walk(p, path, found);
                        path.pop();
                    }
                }
            }
        }
    }
    let mut found = BTreeSet::new();
    walk(p, &mut Vec::new(), &mut found);
    found.remove(&Vec::new());
    found
}

#[test]
fn every_subcommand_with_a_json_flag_is_covered() {
    let p = project();
    let advertised = json_commands(&p);
    assert!(
        !advertised.is_empty(),
        "found no subcommand with a --json flag; help parsing broke"
    );
    let json_cases: Vec<&Case> = CASES
        .iter()
        .filter(|c| c.args.contains(&"--json"))
        .collect();
    for path in &advertised {
        let covered = json_cases
            .iter()
            .any(|c| c.args.len() >= path.len() && c.args.iter().zip(path).all(|(a, b)| a == b));
        assert!(
            covered,
            "`bop {}` has a --json flag but no entry in CASES",
            path.join(" ")
        );
    }
    for c in &json_cases {
        assert!(
            advertised
                .iter()
                .any(|path| c.args.len() >= path.len()
                    && c.args.iter().zip(path).all(|(a, b)| a == b)),
            "CASES entry `bop {}` does not match any --json subcommand",
            c.args.join(" ")
        );
    }
}
