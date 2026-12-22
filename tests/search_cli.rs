use std::process::{Command, Output};

use serde_json::Value;

fn search(args: &[&str], config_dir: &std::path::Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_moviebox-tui"))
        .arg("search")
        .args(args)
        .env("MOVIEBOX_CONFIG_DIR", config_dir)
        .env("MOVIEBOX_FOURKHDHUB_URL", "http://example.invalid")
        .output()
        .expect("run headless search")
}

#[test]
fn uses_saved_provider_and_reports_failures_without_a_tty() {
    let config_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        config_dir.path().join("config.json"),
        r#"{"active_provider":"fourkhdhub"}"#,
    )
    .unwrap();

    for args in [
        &["Example Movie", "--json"][..],
        &["--provider", "4khdhub", "Example Movie", "--json"],
        &["--provider", "4khdhub", "--json", "--", "-Example Movie"],
    ] {
        let output = search(args, config_dir.path());
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], "search_failed");
        assert!(
            error["error"]["message"]
                .as_str()
                .unwrap()
                .contains("4KHDHub")
        );
    }
}

#[test]
fn invalid_search_arguments_are_reported_as_json() {
    let config_dir = tempfile::tempdir().unwrap();
    for args in [
        &["--json"][..],
        &[" ", "--json"],
        &["Movie", "--provider", "--json"],
        &["Movie", "--provider", "unknown", "--json"],
        &["Example", "Movie", "--json"],
    ] {
        let output = search(args, config_dir.path());
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], "invalid_arguments");
    }
}
