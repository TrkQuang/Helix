//! Integration tests for the `helix` CLI binary.

use std::process::Command;

fn helix_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_helix"))
}

#[test]
fn cli_version_exits_zero() {
    let output = helix_bin().arg("--version").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("helix-engine 0.1.0"));
}

#[test]
fn cli_info_exits_zero() {
    let output = helix_bin().arg("info").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("helix-core"));
    assert!(stdout.contains("helix-html"));
}

#[test]
fn cli_self_check_exits_zero() {
    let output = helix_bin().arg("self-check").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("PASS"));
}

#[test]
fn cli_unknown_command_exits_nonzero() {
    let output = helix_bin().arg("unknown-cmd").output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown-cmd"));
}

#[test]
fn cli_parse_html_outputs_tree() {
    let output = helix_bin()
        .args(["parse-html", "<!DOCTYPE html><p>Hi &amp; <b>bye</b>"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("<!DOCTYPE html>"));
    assert!(stdout.contains("\"Hi & \""));
    assert!(stdout.contains("<b>"));
}

#[test]
fn cli_parse_fragment_outputs_tree() {
    let output = helix_bin()
        .args(["parse-fragment", "div", "<p>Hi <b>there</b>"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("<p>"));
    assert!(stdout.contains("context=div"));
}

#[test]
fn cli_navigate_about_blank_and_blocks_unsafe_scheme() {
    let blank = helix_bin()
        .args(["navigate", "about:blank"])
        .output()
        .unwrap();
    assert!(blank.status.success());
    let stdout = String::from_utf8_lossy(&blank.stdout);
    assert!(stdout.contains("error_page=false"));

    let blocked = helix_bin()
        .args(["navigate", "javascript:alert(1)"])
        .output()
        .unwrap();
    assert!(blocked.status.success());
    let b_out = String::from_utf8_lossy(&blocked.stdout);
    assert!(b_out.contains("error_page=true"));
}
