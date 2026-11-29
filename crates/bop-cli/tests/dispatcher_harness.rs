// Only the FreeBSD process-tree fixture tests use the owner client.
#[cfg(all(target_os = "freebsd", feature = "timeout-process-tree-fixture"))]
#[path = "../src/owner_client.rs"]
mod owner_client;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Find a card by bare id in a state dir, handling glyph-prefixed names.
fn find_card_in(cards: &Path, state: &str, id: &str) -> PathBuf {
    let dir = cards.join(state);
    let suffix = format!("-{}.bop", id);
    let exact = format!("{}.bop", id);
    if dir.join(&exact).exists() {
        return dir.join(exact);
    }
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_str().map(|n| n.ends_with(&suffix)).unwrap_or(false) {
                return dir.join(name);
            }
        }
    }
    dir.join(exact) // return non-existent path so assert gives useful message
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn build_jc() {
    // No-op: env!("CARGO_BIN_EXE_bop") below makes cargo test build the
    // `bop` binary itself before any test runs, exactly once, in the
    // correct (possibly redirected) CARGO_TARGET_DIR. Calling `cargo build`
    // again per-test raced concurrent test threads against the same
    // output binary (rename/unlink window), causing sporadic
    // "No such file or directory" failures when tests ran in parallel.
}

fn bop_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_bop"))
}

fn mock_adapter() -> PathBuf {
    repo_root().join("adapters").join("mock.nu")
}

fn write_providers(cards: &Path) {
    let cmd = mock_adapter().to_str().unwrap().replace('\\', "\\\\");
    let json = format!(
        "{{\"providers\":{{\"mock\":{{\"command\":\"{}\",\"rate_limit_exit\":75}},\"mock2\":{{\"command\":\"{}\",\"rate_limit_exit\":75}}}}}}",
        cmd, cmd
    );
    fs::write(cards.join("providers.json"), json).unwrap();
}

fn write_template(cards: &Path, template: &str) {
    let tdir = cards.join("templates").join(format!("{}.bop", template));
    fs::create_dir_all(tdir.join("logs")).unwrap();
    fs::create_dir_all(tdir.join("output")).unwrap();
    fs::write(tdir.join("meta.json"), "{\"id\":\"t\",\"created\":\"2026-03-01T00:00:00Z\",\"stage\":\"implement\",\"provider_chain\":[\"mock\",\"mock2\"],\"stages\":{},\"acceptance_criteria\":[]}").unwrap();
    fs::write(tdir.join("spec.md"), "").unwrap();
    fs::write(tdir.join("prompt.md"), "{{spec}}\n").unwrap();
}

fn write_running_card_with_stale_lease(cards: &Path, id: &str) {
    let card = cards.join("running").join(format!("{id}.bop"));
    fs::create_dir_all(card.join("logs")).unwrap();
    fs::create_dir_all(card.join("output")).unwrap();
    fs::write(
        card.join("meta.json"),
        format!(
            r#"{{"id":"{id}","created":"2026-03-01T00:00:00Z","stage":"implement","provider_chain":["mock"],"stages":{{"implement":{{"status":"running","agent":"adapters/mock.nu","provider":"mock"}}}},"acceptance_criteria":[],"retry_count":0}}"#
        ),
    )
    .unwrap();
    fs::write(card.join("spec.md"), "stale lease").unwrap();
    fs::write(
        card.join("logs").join("lease.json"),
        format!(
            r#"{{"run_id":"stale-run","pid":{},"pid_start_time":"2026-03-01T00:00:00Z","started_at":"2026-03-01T00:00:00Z","heartbeat_at":"2026-03-01T00:00:00Z","host":"test-host"}}"#,
            std::process::id()
        ),
    )
    .unwrap();
}

fn write_invalid_pending_card(cards: &Path, id: &str) {
    let card = cards.join("pending").join(format!("{id}.bop"));
    fs::create_dir_all(card.join("logs")).unwrap();
    fs::create_dir_all(card.join("output")).unwrap();
    fs::write(
        card.join("meta.json"),
        format!(
            r#"{{"id":"{id}","created":"2026-03-01T00:00:00Z","stage":"","provider_chain":["mock"],"stages":{{}},"acceptance_criteria":[]}}"#
        ),
    )
    .unwrap();
    fs::write(card.join("spec.md"), "invalid").unwrap();
    fs::write(card.join("prompt.md"), "{{spec}}\n").unwrap();
}

#[test]
fn dispatcher_moves_success_to_done() {
    build_jc();

    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");

    let status = Command::new(bop_bin())
        .args(["--cards-dir", cards.to_str().unwrap(), "init"])
        .status()
        .unwrap();
    assert!(status.success());

    write_providers(&cards);

    write_template(&cards, "implement");

    let status = Command::new(bop_bin())
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "new",
            "implement",
            "job1",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let status = Command::new(bop_bin())
        .env("MOCK_EXIT", "0")
        .env("BOP_RUN_ID", "spoofed-parent-id")
        .env("MOCK_ECHO_BOP_RUN_ID", "1")
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--adapter",
            mock_adapter().to_str().unwrap(),
            "--once",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let card = find_card_in(&cards, "done", "job1");
    assert!(card.exists());
    let logs_webloc = fs::read_to_string(card.join("Logs.webloc")).unwrap();
    assert!(
        logs_webloc.contains("bop://card/job1/logs"),
        "done cards should link to static logs action"
    );

    let meta: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(card.join("meta.json")).unwrap()).unwrap();
    let run_record_id = meta["runs"][0]["run_id"].as_str().unwrap();
    assert!(!run_record_id.is_empty());
    assert_ne!(run_record_id, "spoofed-parent-id");
    let stdout = fs::read_to_string(card.join("logs/stdout.log")).unwrap();
    let exported_line = format!("BOP_RUN_ID={run_record_id}");
    assert!(
        stdout.lines().any(|line| line == exported_line.as_str()),
        "adapter did not receive persisted run identity: {stdout}"
    );
}

#[test]
fn dispatcher_rate_limit_requeues_to_pending() {
    build_jc();

    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");

    let status = Command::new(bop_bin())
        .args(["--cards-dir", cards.to_str().unwrap(), "init"])
        .status()
        .unwrap();
    assert!(status.success());

    write_providers(&cards);

    write_template(&cards, "implement");

    let status = Command::new(bop_bin())
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "new",
            "implement",
            "job2",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let status = Command::new(bop_bin())
        .env("MOCK_EXIT", "75")
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--adapter",
            mock_adapter().to_str().unwrap(),
            "--once",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let card = find_card_in(&cards, "pending", "job2");
    assert!(card.exists());
    let logs_webloc = fs::read_to_string(card.join("Logs.webloc")).unwrap();
    assert!(
        logs_webloc.contains("bop://card/job2/tail"),
        "non-done cards should link to live tail action"
    );
}

#[test]
fn dispatcher_rate_limit_sets_cooldown_and_rotates_chain() {
    build_jc();

    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");

    let status = Command::new(bop_bin())
        .args(["--cards-dir", cards.to_str().unwrap(), "init"])
        .status()
        .unwrap();
    assert!(status.success());

    write_providers(&cards);
    write_template(&cards, "implement");

    let status = Command::new(bop_bin())
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "new",
            "implement",
            "job3",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let status = Command::new(bop_bin())
        .env("MOCK_EXIT", "75")
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--adapter",
            mock_adapter().to_str().unwrap(),
            "--once",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let meta_path = find_card_in(&cards, "pending", "job3").join("meta.json");
    let meta = fs::read_to_string(meta_path).unwrap();
    let v: serde_json::Value = serde_json::from_str(&meta).unwrap();
    assert_eq!(v.get("retry_count").and_then(|x| x.as_u64()), Some(1));
    let chain = v
        .get("provider_chain")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    assert!(chain.len() >= 2);
    assert_eq!(chain[0].as_str(), Some("mock2"));
    assert_eq!(chain[1].as_str(), Some("mock"));

    let providers = fs::read_to_string(cards.join("providers.json")).unwrap();
    assert!(providers.contains("cooldown_until_epoch_s"));
}

#[test]
fn dispatcher_relative_adapter_path_works() {
    build_jc();

    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");

    // Use absolute paths in providers.json so the adapter shell script itself
    // is found, but pass a *relative* adapter path to the dispatcher CLI to
    // exercise the relative→absolute conversion in run_card.
    let status = Command::new(bop_bin())
        .args(["--cards-dir", cards.to_str().unwrap(), "init"])
        .status()
        .unwrap();
    assert!(status.success());

    write_providers(&cards);
    write_template(&cards, "implement");

    let status = Command::new(bop_bin())
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "new",
            "implement",
            "rel-job1",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    // Run the dispatcher from repo_root() so that "adapters/mock.nu" resolves.
    let status = Command::new(bop_bin())
        .env("MOCK_EXIT", "0")
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--adapter",
            "adapters/mock.nu", // relative path
            "--once",
        ])
        .current_dir(repo_root())
        .status()
        .unwrap();
    assert!(
        status.success(),
        "dispatcher failed with relative adapter path"
    );

    // Card moved to done
    let card_dir = find_card_in(&cards, "done", "rel-job1");
    assert!(card_dir.exists(), "card should be in done/");

    // Logs were written
    assert!(
        card_dir.join("logs").join("stdout.log").exists(),
        "stdout.log missing"
    );
    assert!(
        card_dir.join("logs").join("stderr.log").exists(),
        "stderr.log missing"
    );
}

#[test]
fn dispatcher_qa_prefers_different_provider_than_implement() {
    build_jc();

    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");

    let status = Command::new(bop_bin())
        .args(["--cards-dir", cards.to_str().unwrap(), "init"])
        .status()
        .unwrap();
    assert!(status.success());

    write_providers(&cards);

    let tdir = cards.join("templates").join("qa.bop");
    fs::create_dir_all(tdir.join("logs")).unwrap();
    fs::create_dir_all(tdir.join("output")).unwrap();
    fs::write(
        tdir.join("meta.json"),
        "{\"id\":\"t\",\"created\":\"2026-03-01T00:00:00Z\",\"stage\":\"qa\",\"provider_chain\":[\"mock\",\"mock2\"],\"stages\":{\"implement\":{\"status\":\"done\",\"provider\":\"mock\"}},\"acceptance_criteria\":[]}",
    )
    .unwrap();
    fs::write(tdir.join("spec.md"), "").unwrap();
    fs::write(tdir.join("prompt.md"), "{{spec}}\n").unwrap();

    let status = Command::new(bop_bin())
        .args(["--cards-dir", cards.to_str().unwrap(), "new", "qa", "job4"])
        .status()
        .unwrap();
    assert!(status.success());

    let status = Command::new(bop_bin())
        .env("MOCK_EXIT", "0")
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--adapter",
            mock_adapter().to_str().unwrap(),
            "--once",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let meta_path = find_card_in(&cards, "done", "job4").join("meta.json");
    let meta = fs::read_to_string(meta_path).unwrap();
    assert!(meta.contains("\"qa\""));
    assert!(meta.contains("\"provider\": \"mock2\"") || meta.contains("\"provider\":\"mock2\""));
}

#[test]
fn dispatcher_keeps_stale_lease_with_live_pid() {
    build_jc();

    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");

    let status = Command::new(bop_bin())
        .args(["--cards-dir", cards.to_str().unwrap(), "init"])
        .status()
        .unwrap();
    assert!(status.success());

    write_running_card_with_stale_lease(&cards, "lease-stale");

    let status = Command::new(bop_bin())
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--max-workers",
            "0",
            "--adapter",
            mock_adapter().to_str().unwrap(),
            "--once",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let card = cards.join("running").join("lease-stale.bop");
    assert!(
        card.exists(),
        "a stale heartbeat must not release a card owned by a live PID"
    );
    assert!(!cards.join("pending").join("lease-stale.bop").exists());
    let meta = fs::read_to_string(card.join("meta.json")).unwrap();
    assert!(meta.contains("\"retry_count\": 0") || meta.contains("\"retry_count\":0"));
    assert!(
        meta.contains("\"status\": \"running\"") || meta.contains("\"status\":\"running\""),
        "the live owner's running stage must remain unchanged"
    );
}

#[test]
fn dispatcher_quarantines_invalid_pending_meta_to_failed() {
    build_jc();

    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");
    let marker = td.path().join("adapter-ran");
    let marker_adapter = td.path().join("bad-meta-marker.nu");
    fs::write(
        &marker_adapter,
        "def main [workdir: string, prompt_file: string, stdout_log: string, stderr_log: string, ...rest] {\n    'ran' | save --force $env.BOP_TEST_MARKER\n}\n",
    )
    .unwrap();

    let status = Command::new(bop_bin())
        .args(["--cards-dir", cards.to_str().unwrap(), "init"])
        .status()
        .unwrap();
    assert!(status.success());

    fs::create_dir_all(cards.join(".bop")).unwrap();
    fs::write(cards.join(".bop").join("config.json"), r#"{"webhooks":[]}"#).unwrap();
    write_invalid_pending_card(&cards, "bad-meta");

    let status = Command::new(bop_bin())
        .env("BOP_TEST_MARKER", &marker)
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--adapter",
            marker_adapter.to_str().unwrap(),
            "--once",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    assert!(
        !cards.join("pending").join("bad-meta.bop").exists(),
        "invalid card should leave pending"
    );
    let failed = cards.join("failed").join("bad-meta.bop");
    assert!(
        failed.exists(),
        "invalid card should be quarantined in failed/"
    );
    let rejected_log = fs::read_to_string(failed.join("logs").join("rejected.log")).unwrap();
    assert!(
        rejected_log.contains("invalid_meta"),
        "rejected marker should include invalid_meta reason"
    );
    assert!(
        !marker.exists(),
        "invalid metadata must not launch the adapter"
    );
    for state in ["pending", "running", "done"] {
        assert!(
            !find_card_in(&cards, state, "bad-meta").exists(),
            "invalid card must not remain in {state}/"
        );
    }
    let failed_count = fs::read_dir(cards.join("failed"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().extension().and_then(|s| s.to_str()) == Some("bop"))
        .count();
    assert_eq!(failed_count, 1, "invalid card must have one failed outcome");
}

#[test]
fn dispatcher_fails_when_live_lock_exists() {
    build_jc();

    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");

    let status = Command::new(bop_bin())
        .args(["--cards-dir", cards.to_str().unwrap(), "init"])
        .status()
        .unwrap();
    assert!(status.success());

    let lock_dir = cards.join(".locks").join("dispatcher.lock");
    fs::create_dir_all(&lock_dir).unwrap();
    fs::write(
        lock_dir.join("owner.json"),
        format!(
            r#"{{"pid":{},"host":"test-host","started_at":"2026-03-01T00:00:00Z"}}"#,
            std::process::id()
        ),
    )
    .unwrap();

    let status = Command::new(bop_bin())
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--adapter",
            mock_adapter().to_str().unwrap(),
            "--once",
        ])
        .status()
        .unwrap();
    assert!(
        !status.success(),
        "dispatcher should fail when a live lock is already held"
    );
}

#[test]
fn dispatcher_reclaims_stale_lock_and_runs() {
    build_jc();

    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");

    let status = Command::new(bop_bin())
        .args(["--cards-dir", cards.to_str().unwrap(), "init"])
        .status()
        .unwrap();
    assert!(status.success());

    write_providers(&cards);
    write_template(&cards, "implement");
    let status = Command::new(bop_bin())
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "new",
            "implement",
            "stale-lock-job",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let lock_dir = cards.join(".locks").join("dispatcher.lock");
    fs::create_dir_all(&lock_dir).unwrap();
    fs::write(
        lock_dir.join("owner.json"),
        r#"{"pid":999999,"host":"old-host","started_at":"2026-03-01T00:00:00Z"}"#,
    )
    .unwrap();

    let status = Command::new(bop_bin())
        .env("MOCK_EXIT", "0")
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--adapter",
            mock_adapter().to_str().unwrap(),
            "--once",
        ])
        .status()
        .unwrap();
    assert!(status.success());
    assert!(find_card_in(&cards, "done", "stale-lock-job").exists());
}

#[test]
fn dispatcher_emits_lineage_events() {
    build_jc();

    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");

    let status = Command::new(bop_bin())
        .args(["--cards-dir", cards.to_str().unwrap(), "init"])
        .status()
        .unwrap();
    assert!(status.success());

    write_providers(&cards);
    write_template(&cards, "implement");

    // Enable lineage via hooks.toml
    fs::write(cards.join("hooks.toml"), "").unwrap();

    let status = Command::new(bop_bin())
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "new",
            "implement",
            "lineage-test",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let status = Command::new(bop_bin())
        .env("MOCK_EXIT", "0")
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--adapter",
            mock_adapter().to_str().unwrap(),
            "--once",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    // Card should be in done/
    assert!(find_card_in(&cards, "done", "lineage-test").exists());

    // events.jsonl should exist with START + COMPLETE
    let events_path = cards.join("events.jsonl");
    assert!(events_path.exists(), "events.jsonl should be created");

    let content = fs::read_to_string(&events_path).unwrap();
    let lines: Vec<&str> = content.lines().filter(|l| !l.is_empty()).collect();
    assert!(
        lines.len() >= 2,
        "expected at least 2 events (START + COMPLETE), got {}",
        lines.len()
    );

    // Verify we have a START and a COMPLETE
    let has_start = lines.iter().any(|l| l.contains("\"START\""));
    let has_complete = lines.iter().any(|l| l.contains("\"COMPLETE\""));
    assert!(has_start, "expected a START event");
    assert!(has_complete, "expected a COMPLETE event");

    // Verify events reference the right card
    assert!(
        lines.iter().all(|l| l.contains("lineage-test")),
        "all events should reference lineage-test card"
    );

    // Verify run_ids are present and non-empty
    let events: Vec<serde_json::Value> = lines
        .iter()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    for ev in &events {
        let run_id = ev["run"]["runId"].as_str().unwrap_or_default();
        assert!(!run_id.is_empty(), "every event should have a run_id");
    }
    // COMPLETE event should have the dispatcher-generated run_id (not the card id fallback)
    let complete_run_id = events
        .iter()
        .find(|e| e["eventType"] == "COMPLETE")
        .and_then(|e| e["run"]["runId"].as_str())
        .unwrap();
    assert!(
        !complete_run_id.is_empty(),
        "COMPLETE event should have a run_id"
    );
}

// ── spec 036 / 052: the adapter follows the *selected* provider ─────────────

/// Adapter that records which provider entry actually ran, then succeeds.
fn write_marker_adapter(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(format!("marker-{name}.nu"));
    fs::write(
        &path,
        format!(
            "def main [workdir: string, prompt_file: string, stdout_log: string, stderr_log: string, ...rest] {{\n    \"ran:{name}\\n\" | save --append $stdout_log\n    exit 0\n}}\n"
        ),
    )
    .unwrap();
    path
}

fn write_template_with_chain(cards: &Path, template: &str, chain_json: &str) {
    let tdir = cards.join("templates").join(format!("{}.bop", template));
    fs::create_dir_all(tdir.join("logs")).unwrap();
    fs::create_dir_all(tdir.join("output")).unwrap();
    fs::write(
        tdir.join("meta.json"),
        format!("{{\"id\":\"t\",\"created\":\"2026-03-01T00:00:00Z\",\"stage\":\"implement\",\"provider_chain\":{chain_json},\"stages\":{{}},\"acceptance_criteria\":[]}}"),
    )
    .unwrap();
    fs::write(tdir.join("spec.md"), "").unwrap();
    fs::write(tdir.join("prompt.md"), "{{spec}}\n").unwrap();
}

/// init + template + one pending card; auto-select off so the test never
/// probes real provider quotas.
fn setup_routing_case(cards: &Path, chain_json: &str, providers_json: &str, id: &str) {
    let status = Command::new(bop_bin())
        .args(["--cards-dir", cards.to_str().unwrap(), "init"])
        .status()
        .unwrap();
    assert!(status.success());
    fs::write(cards.join("providers.json"), providers_json).unwrap();
    fs::create_dir_all(cards.join(".bop")).unwrap();
    fs::write(
        cards.join(".bop").join("config.json"),
        r#"{"dispatch":{"auto_select_provider":false}}"#,
    )
    .unwrap();
    write_template_with_chain(cards, "implement", chain_json);
    let status = Command::new(bop_bin())
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "new",
            "implement",
            id,
        ])
        .status()
        .unwrap();
    assert!(status.success());
}

fn run_dispatch_once(cards: &Path, global_adapter: &Path) {
    let status = Command::new(bop_bin())
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--adapter",
            global_adapter.to_str().unwrap(),
            "--once",
        ])
        .status()
        .unwrap();
    assert!(status.success());
}

fn done_stdout(cards: &Path, id: &str) -> String {
    let card = find_card_in(cards, "done", id);
    assert!(card.exists(), "card {id} should be in done/");
    fs::read_to_string(card.join("logs").join("stdout.log")).unwrap_or_default()
}

#[cfg(all(target_os = "freebsd", feature = "timeout-process-tree-fixture"))]
static NATIVE_OWNER_FIXTURE_GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(all(target_os = "freebsd", feature = "timeout-process-tree-fixture"))]
async fn sentinel_ready(beat: &std::path::Path, child: &mut std::process::Child) {
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        assert!(
            child.try_wait().unwrap().is_none(),
            "sentinel exited before readiness"
        );
        if fs::metadata(beat).is_ok_and(|m| m.len() > 0) {
            return;
        }
        assert!(
            tokio::time::Instant::now() < until,
            "sentinel readiness deadline"
        );
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

/// This must be run explicitly on a permitted native build host with an
/// independently built Moth agent. It is source-only until that run succeeds.
#[cfg(all(target_os = "freebsd", feature = "timeout-process-tree-fixture"))]
#[tokio::test]
#[ignore = "requires an admitted FreeBSD host and paired debug MOTH_AGENT_BIN; unrun"]
async fn dispatcher_moth_receipt_matches_full_rendered_prompt() {
    let _serial = NATIVE_OWNER_FIXTURE_GATE.lock().await;
    let moth_bin = PathBuf::from(
        std::env::var_os("MOTH_AGENT_BIN").expect("MOTH_AGENT_BIN is required for this test"),
    );
    assert!(moth_bin.is_absolute() && moth_bin.is_file());
    let adapter = PathBuf::from(env!("CARGO_BIN_EXE_bop-moth-adapter"));
    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");
    let providers = serde_json::json!({
        "providers": {
            "moth": {
                "command": adapter.to_str().unwrap(),
                "rate_limit_exit": 75
            }
        }
    })
    .to_string();
    setup_routing_case(&cards, r#"["moth"]"#, &providers, "mothbridge");

    // All echoed bytes are synthetic fixture data; no user prompt or secret
    // enters the debug-only full-echo path or the test's failure messages.
    fs::write(
        cards.join("system_context.md"),
        "Synthetic bridge fixture only.\n",
    )
    .unwrap();
    let pending = find_card_in(&cards, "pending", "mothbridge");
    let spec = format!("BOP-MOTH-BEGIN 雪🙂\n{}\nBOP-MOTH-END\n", "x".repeat(240));
    fs::write(pending.join("spec.md"), &spec).unwrap();
    // Set the real dispatcher deadline through checksummed metadata.
    // Outer and per-run owners use the same private native owner role.
    let mut fixture_meta = bop_core::read_meta(&pending).unwrap();
    fixture_meta.timeout_seconds = Some(30);
    bop_core::write_meta(&pending, &fixture_meta).unwrap();
    let template = fs::read_to_string(pending.join("prompt.md")).unwrap();
    let pending_meta = bop_core::read_meta(&pending).unwrap();
    let ctx = bop_core::PromptContext::from_files(&pending, &pending_meta).unwrap();
    let expected = bop_core::render_prompt(&template, &ctx);
    assert!(expected.contains(&spec));
    assert!(expected.chars().count() > 80);

    struct Sentinel(std::process::Child);
    impl Drop for Sentinel {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let sentinel_beat = td.path().join("sentinel-beat");
    let mut sentinel = Sentinel(
        Command::new(env!("CARGO_BIN_EXE_bop-timeout-process-tree-fixture"))
            .arg("sentinel")
            .env("BOP_TIMEOUT_TREE_PID_FILE", td.path().join("sentinel-pid"))
            .env("BOP_TIMEOUT_TREE_BEAT_FILE", &sentinel_beat)
            .spawn()
            .unwrap(),
    );
    sentinel_ready(&sentinel_beat, &mut sentinel.0).await;
    let mut command = tokio::process::Command::new(&moth_bin);
    command
        .args([
            "__moth_owner_v1",
            "--deadline-ms",
            "60000",
            "--capture-bytes",
            "1048576",
            "--input-bytes",
            "0",
            "--",
        ])
        .arg(bop_bin())
        .env("MOTH_AGENT_BIN", &moth_bin)
        .env("BOP_MOTH_TEST_MOCK", "1")
        .env("MOTH_TEST_ECHO_FULL_PROMPT", &expected)
        .env("BOP_RUN_ID", "spoofed-parent-id")
        .env("AGENT_RUN_ID", "inherited-agent-conflict")
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--adapter",
            adapter.to_str().unwrap(),
            "--once",
        ]);
    let owner = owner_client::start("outer-real-bop".into(), command, Vec::new(), 1048576).unwrap();
    let result = owner.release().await;
    // Unknown cannot return a false clean test outcome or discard authority.
    owner_client::retirement_barrier().await;
    let output = result.expect("outer owner retirement must be confirmed");
    assert_eq!(
        output.exit_code(),
        0,
        "dispatcher failed without native receipt"
    );
    assert!(
        sentinel.0.try_wait().unwrap().is_none(),
        "unrelated sentinel was terminated"
    );
    let before = fs::metadata(&sentinel_beat).unwrap().len();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(fs::metadata(&sentinel_beat).unwrap().len() > before);

    let card = find_card_in(&cards, "done", "mothbridge");
    assert!(card.exists(), "Moth card must finish in done/");
    let rendered = fs::read(card.join("prompt.md")).unwrap();
    assert!(
        rendered == expected.as_bytes(),
        "BOP rendered prompt differs from fixture"
    );
    let meta: serde_json::Value =
        serde_json::from_slice(&fs::read(card.join("meta.json")).unwrap()).unwrap();
    let runs = meta["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    let run_id = runs[0]["run_id"].as_str().unwrap();
    assert_eq!(run_id.len(), 32);
    assert!(run_id
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
    assert!(
        run_id != "spoofed-parent-id",
        "BOP must override a spoofed parent ID"
    );
    assert!(
        run_id != "inherited-agent-conflict",
        "BOP must override AGENT_RUN_ID"
    );
    assert_eq!(runs[0]["outcome"].as_str(), Some("success"));

    let runlog_dir = card.join("logs").join("moth");
    let jsonl = fs::read(runlog_dir.join(format!("{run_id}.jsonl"))).unwrap();
    assert_eq!(
        jsonl.last(),
        Some(&b'\n'),
        "runlog must end at a JSONL record boundary"
    );
    let events: Vec<serde_json::Value> = std::str::from_utf8(&jsonl)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(events.len() >= 3);
    for (seq, event) in events.iter().enumerate() {
        assert_eq!(event["seq"].as_u64(), Some(seq as u64));
        assert!(
            event["run_id"].as_str() == Some(run_id),
            "JSONL record has a different run ID"
        );
    }
    assert_eq!(events[0]["kind"].as_str(), Some("start"));
    assert_eq!(events.last().unwrap()["kind"].as_str(), Some("done"));
    assert_eq!(
        events
            .iter()
            .filter(|event| event["kind"].as_str() == Some("done"))
            .count(),
        1
    );
    assert!(!runlog_dir.join("inherited-agent-conflict.jsonl").exists());
    assert!(!runlog_dir.join("spoofed-parent-id.jsonl").exists());

    let echoed = format!("[mock] received: {expected}\n");
    let deltas: Vec<_> = events
        .iter()
        .filter(|event| event["kind"].as_str() == Some("text_delta"))
        .collect();
    assert_eq!(deltas.len(), 1);
    assert!(
        deltas[0]["data"]["text"].as_str() == Some(echoed.as_str()),
        "Moth text_delta did not contain the complete rendered prompt"
    );
    let stdout = fs::read_to_string(card.join("logs").join("stdout.log")).unwrap();
    assert!(
        stdout == echoed,
        "Moth stdout did not contain the complete rendered prompt"
    );
}

/// Uses the actual dispatcher, adapter, Moth actor and selected VShell owner.
/// Scripted model events select work; they are not evidence of model prompt echo.
#[cfg(all(target_os = "freebsd", feature = "timeout-process-tree-fixture"))]
#[tokio::test]
#[ignore = "requires admitted FreeBSD and exact composed debug MOTH_AGENT_BIN; unrun"]
async fn dispatcher_moth_timeout_keeps_card_fenced_until_owned_work_retires() {
    let _serial = NATIVE_OWNER_FIXTURE_GATE.lock().await;
    let agent =
        PathBuf::from(std::env::var_os("MOTH_AGENT_BIN").expect("paired composed agent required"));
    assert!(agent.is_absolute() && agent.is_file());
    let adapter = PathBuf::from(env!("CARGO_BIN_EXE_bop-moth-adapter"));
    let helper = PathBuf::from(env!("CARGO_BIN_EXE_bop-timeout-process-tree-fixture"));
    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");
    let providers=serde_json::json!({"providers":{"moth":{"command":adapter.to_str().unwrap(),"rate_limit_exit":75}}}).to_string();
    setup_routing_case(&cards, r#"["moth"]"#, &providers, "moth-owned-timeout");
    let pending = find_card_in(&cards, "pending", "moth-owned-timeout");
    fs::write(
        pending.join("spec.md"),
        "Synthetic timeout full prompt 雪🙂\n".repeat(40),
    )
    .unwrap();
    let mut meta = bop_core::read_meta(&pending).unwrap();
    meta.timeout_seconds = Some(10);
    bop_core::write_meta(&pending, &meta).unwrap();
    let stage = meta.stage.clone();
    let target = std::env::temp_dir().join(format!("bop-target-{}", meta.id));
    assert!(
        !target.exists(),
        "fixture must not reuse another target directory"
    );
    let expected = bop_core::render_prompt(
        &fs::read_to_string(pending.join("prompt.md")).unwrap(),
        &bop_core::PromptContext::from_files(&pending, &meta).unwrap(),
    );
    let beat = td.path().join("owned-beat");
    let tool_input = td.path().join("tool-stdin");
    let owned_pid = td.path().join("owned-pid");
    // This is parsed only by first-party VShell. The public tool label is bash;
    // no external Bash executable or separate script is introduced.
    let quote = |p: &std::path::Path| format!("'{}'", p.to_str().unwrap().replace('\'', "'\\''"));
    let command=format!("BOP_TIMEOUT_TREE_PROMPT_FILE={} BOP_TIMEOUT_TREE_PID_FILE={} BOP_TIMEOUT_TREE_BEAT_FILE={} BOP_TIMEOUT_TREE_TARGET_DIR={} BOP_TIMEOUT_TREE_SEPARATE_SESSION=1 {} run",quote(&tool_input),quote(&owned_pid),quote(&beat),quote(&target),quote(&helper));
    let script = td.path().join("mock-turns.json");
    fs::write(&script,serde_json::to_vec(&serde_json::json!({"turns":[[
        {"type":"tool_use_start","id":"owned-timeout-tool","name":"bash"},
        {"type":"tool_use_input_delta","delta":serde_json::json!({"command":command}).to_string()},
        {"type":"block_stop"},{"type":"stop","reason":"tool_use"}
    ]]})).unwrap()).unwrap();
    struct Sentinel(std::process::Child);
    impl Drop for Sentinel {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let outside = td.path().join("outside-beat");
    let mut sentinel = Sentinel(
        Command::new(&helper)
            .arg("sentinel")
            .env("BOP_TIMEOUT_TREE_PID_FILE", td.path().join("outside-pid"))
            .env("BOP_TIMEOUT_TREE_BEAT_FILE", &outside)
            .spawn()
            .unwrap(),
    );
    sentinel_ready(&outside, &mut sentinel.0).await;
    let mut command = tokio::process::Command::new(&agent);
    command
        .args([
            "__moth_owner_v1",
            "--deadline-ms",
            "60000",
            "--capture-bytes",
            "1048576",
            "--input-bytes",
            "0",
            "--",
        ])
        .arg(bop_bin())
        .env("MOTH_AGENT_BIN", &agent)
        .env("BOP_MOTH_TEST_MOCK", "1")
        .env("BOP_MOTH_TEST_MOCK_SCRIPT", &script)
        .env("BOP_RUN_ID", "spoofed-timeout-parent")
        .env("AGENT_RUN_ID", "spoofed-timeout-agent")
        .args([
            "--cards-dir",
            cards.to_str().unwrap(),
            "dispatcher",
            "--adapter",
            adapter.to_str().unwrap(),
            "--once",
        ]);
    let owner =
        owner_client::start("outer-real-bop-timeout".into(), command, vec![], 1048576).unwrap();
    // Preserve cleanup authority even when a fixture assertion fails.
    let observed = async {
        let until = tokio::time::Instant::now() + std::time::Duration::from_secs(7);
        while !fs::metadata(&beat).is_ok_and(|m| m.len() > 0) {
            assert!(
                tokio::time::Instant::now() < until,
                "actual VShell descendant did not become ready"
            );
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let running = find_card_in(&cards, "running", "moth-owned-timeout");
        assert_eq!(
            fs::read(running.join("prompt.md")).unwrap(),
            expected.as_bytes()
        );
        let live = bop_core::read_meta(&running).unwrap();
        assert_eq!(live.runs.len(), 1);
        assert!(live.runs[0].ended_at.is_none());
        assert!(live.runs[0]
            .note
            .as_deref()
            .is_some_and(|n| n.starts_with("moth-owner-v1:unretired")));
        assert!(
            target.join("owned-fixture").exists(),
            "target was removed while native work remained"
        );
    };
    // Catch assertion unwind without moving the retained owner out of scope.
    let observed = owner_client::test_catch_poll(observed).await;
    if observed.is_err() {
        owner.cancel();
    }
    let result = owner.release().await;
    owner_client::retirement_barrier().await;
    if let Err(panic) = observed {
        std::panic::resume_unwind(panic);
    }
    let retired = result.expect("actual outer native retirement must be confirmed");
    assert_eq!(
        retired.reason, 0,
        "outer deadline must not masquerade as BOP timeout"
    );
    let failed = find_card_in(&cards, "failed", "moth-owned-timeout");
    let final_meta = bop_core::read_meta(&failed).unwrap();
    assert_eq!(final_meta.runs.len(), 1);
    let run = &final_meta.runs[0];
    assert_eq!(run.outcome, "timeout");
    assert!(run.ended_at.is_some());
    assert!(!run
        .note
        .as_deref()
        .is_some_and(|n| n.starts_with("moth-owner-v1:unretired")));
    assert_eq!(
        final_meta.stages[&stage].status,
        bop_core::StageStatus::Failed
    );
    assert!(!target.exists(), "confirmed retired target was not removed");
    assert!(
        fs::read(&tool_input).unwrap().is_empty(),
        "VShell helper input is intentionally empty, not an alleged Moth prompt echo"
    );
    assert_eq!(run.run_id.len(), 32);
    assert_ne!(run.run_id, "spoofed-timeout-parent");
    assert_ne!(run.run_id, "spoofed-timeout-agent");
    let jsonl = fs::read(
        failed
            .join("logs/moth")
            .join(format!("{}.jsonl", run.run_id)),
    )
    .unwrap();
    assert_eq!(jsonl.last(), Some(&b'\n'));
    let events: Vec<serde_json::Value> = std::str::from_utf8(&jsonl)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(!events.is_empty());
    assert_eq!(events[0]["kind"], "start");
    for (seq, event) in events.iter().enumerate() {
        assert_eq!(event["seq"].as_u64(), Some(seq as u64));
        assert_eq!(event["run_id"].as_str(), Some(run.run_id.as_str()));
        assert_ne!(event["kind"], "done");
    }
    assert!(
        events.iter().any(|e| e["kind"] == "tool_use_start"),
        "runlog must cover actual tool admission"
    );
    let stopped = fs::metadata(&beat).unwrap().len();
    let before = fs::metadata(&outside).unwrap().len();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(fs::metadata(&beat).unwrap().len(), stopped);
    assert!(fs::metadata(&outside).unwrap().len() > before);
    assert!(sentinel.0.try_wait().unwrap().is_none());
}

/// Complementary native owner failure fixture. The preceding test exercises the
/// real BOP→adapter→Moth receipt. This case checks separate-session cancellation
/// with the existing finite first-party payload; it is not provider acceptance.
#[cfg(all(target_os = "freebsd", feature = "timeout-process-tree-fixture"))]
#[tokio::test]
#[ignore = "requires admitted FreeBSD and exact paired MOTH_AGENT_BIN; unrun"]
async fn moth_owner_timeout_retires_separate_session_and_preserves_sentinel() {
    let _serial = NATIVE_OWNER_FIXTURE_GATE.lock().await;
    use std::process::Stdio;
    struct Sentinel(std::process::Child);
    impl Drop for Sentinel {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let agent = PathBuf::from(std::env::var_os("MOTH_AGENT_BIN").expect("paired agent required"));
    let fixture = PathBuf::from(env!("CARGO_BIN_EXE_bop-timeout-process-tree-fixture"));
    let td = tempfile::tempdir().unwrap();
    let sentinel_beat = td.path().join("sentinel-beat");
    let mut sentinel = Sentinel(
        Command::new(&fixture)
            .arg("sentinel")
            .env("BOP_TIMEOUT_TREE_PID_FILE", td.path().join("sentinel-pid"))
            .env("BOP_TIMEOUT_TREE_BEAT_FILE", &sentinel_beat)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    sentinel_ready(&sentinel_beat, &mut sentinel.0).await;
    let beat = td.path().join("owned-beat");
    let prompt = td.path().join("prompt");
    let expected = "separate-session full prompt 雪🙂\n"
        .repeat(30)
        .into_bytes();
    let mut command = tokio::process::Command::new(agent);
    command
        .args([
            "__moth_owner_v1",
            "--deadline-ms",
            "2000",
            "--capture-bytes",
            "1048576",
            "--input-bytes",
        ])
        .arg(expected.len().to_string())
        .arg("--")
        .arg(&fixture)
        .arg("run")
        .env("BOP_TIMEOUT_TREE_PROMPT_FILE", &prompt)
        .env("BOP_TIMEOUT_TREE_PID_FILE", td.path().join("owned-pid"))
        .env("BOP_TIMEOUT_TREE_BEAT_FILE", &beat)
        .env("BOP_TIMEOUT_TREE_SEPARATE_SESSION", "1");
    let owner = owner_client::start(
        "separate-session-native".into(),
        command,
        expected.clone(),
        1048576,
    )
    .unwrap();
    let result = owner.release().await;
    owner_client::retirement_barrier().await;
    let completed = result.expect("native owner must confirm full retirement");
    assert_eq!(completed.reason, 2);
    assert_eq!(completed.exit_code(), 124);
    assert_eq!(fs::read(prompt).unwrap(), expected);
    let stopped = fs::metadata(&beat).unwrap().len();
    let outside = fs::metadata(&sentinel_beat).unwrap().len();
    assert!(stopped > 0 && outside > 0);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(fs::metadata(&beat).unwrap().len(), stopped);
    assert!(fs::metadata(&sentinel_beat).unwrap().len() > outside);
    assert!(sentinel.0.try_wait().unwrap().is_none());
}

#[test]
fn dispatcher_runs_adapter_of_selected_provider_not_chain_head() {
    build_jc();
    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");
    let cold = write_marker_adapter(td.path(), "cold");
    let warm = write_marker_adapter(td.path(), "warm");
    let global = write_marker_adapter(td.path(), "global");
    let providers = format!(
        r#"{{"providers":{{"cold":{{"command":"{}","rate_limit_exit":75,"cooldown_until_epoch_s":4102444800}},"warm":{{"command":"{}","rate_limit_exit":75}}}}}}"#,
        cold.display(),
        warm.display()
    );
    setup_routing_case(&cards, r#"["cold","warm"]"#, &providers, "route1");
    run_dispatch_once(&cards, &global);

    let out = done_stdout(&cards, "route1");
    assert!(
        out.contains("ran:warm"),
        "selected provider's adapter must run: {out}"
    );
    assert!(
        !out.contains("ran:cold"),
        "cooled-down chain head must not run: {out}"
    );
}

#[test]
fn dispatcher_unknown_provider_uses_global_adapter() {
    build_jc();
    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");
    let global = write_marker_adapter(td.path(), "global");
    let providers = format!(
        r#"{{"providers":{{"mock":{{"command":"{}","rate_limit_exit":75}}}}}}"#,
        mock_adapter().display()
    );
    setup_routing_case(&cards, r#"["grok"]"#, &providers, "route2");
    run_dispatch_once(&cards, &global);

    let out = done_stdout(&cards, "route2");
    assert!(
        out.contains("ran:global"),
        "unknown provider → global --adapter: {out}"
    );
}

#[test]
fn dispatcher_empty_chain_uses_global_adapter() {
    build_jc();
    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");
    let global = write_marker_adapter(td.path(), "global");
    let providers = format!(
        r#"{{"providers":{{"mock":{{"command":"{0}","rate_limit_exit":75}},"mock2":{{"command":"{0}","rate_limit_exit":75}}}}}}"#,
        mock_adapter().display()
    );
    setup_routing_case(&cards, "[]", &providers, "route3");
    run_dispatch_once(&cards, &global);

    let out = done_stdout(&cards, "route3");
    assert!(
        out.contains("ran:global"),
        "empty chain → global --adapter: {out}"
    );
}

/// bop#9: with BOP_TRANSLOG=1 the dispatcher and `bop retry` shadow-write
/// immutable transition facts, and the replayed state matches the directory.
#[test]
fn dispatcher_shadow_translog_matches_directory_state() {
    build_jc();

    let td = tempfile::tempdir().unwrap();
    let cards = td.path().join(".cards");
    let cards_s = cards.to_str().unwrap();

    let bop = |args: &[&str]| {
        Command::new(bop_bin())
            .env("BOP_TRANSLOG", "1")
            .env("MOCK_EXIT", "0")
            .args(["--cards-dir", cards_s])
            .args(args)
            .output()
            .unwrap()
    };

    assert!(bop(&["init"]).status.success());
    write_providers(&cards);
    write_template(&cards, "implement");
    assert!(bop(&["new", "implement", "tl1"]).status.success());
    let adapter = mock_adapter();
    assert!(bop(&[
        "dispatcher",
        "--adapter",
        adapter.to_str().unwrap(),
        "--once"
    ])
    .status
    .success());
    assert!(find_card_in(&cards, "done", "tl1").exists());

    let out = bop(&["translog", "verify", "tl1"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let rep: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(rep["schema"], "bop.translog.verify.v1");
    assert_eq!(rep["log_state"], "done");
    assert_eq!(rep["consistent"], true);

    // Operator retry keeps request identity and appends a Retry fact.
    assert!(bop(&["retry", "tl1"]).status.success());
    let out = bop(&["translog", "show", "tl1"]);
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["view"]["state"], "pending");
    let ops: Vec<&str> = v["view"]["lineage"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["op"].as_str().unwrap())
        .collect();
    assert_eq!(ops, ["create", "claim", "complete", "retry"]);
    assert_eq!(v["torn_tail"], serde_json::Value::Null);

    let out = bop(&["translog", "verify", "--all"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}
