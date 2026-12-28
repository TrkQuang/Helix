//! Integration tests for Phase 17 Windows OS Integration (`single_instance` and `os_integration`).

use std::path::Path;
use std::time::{Duration, Instant};

use helix_sandbox::os_integration::{
    create_windows_shortcut, register_default_browser_under, register_uninstall_entry_under,
    set_app_user_model_id, unregister_default_browser_under, unregister_uninstall_entry_under,
    HELIX_APP_USER_MODEL_ID,
};
use helix_sandbox::single_instance::{
    forward_to_existing_instance, profile_instance_key, validate_external_open_target,
    SingleInstanceServer,
};

#[test]
fn external_open_target_validation_enforces_strict_allowlist() {
    assert_eq!(
        validate_external_open_target("https://example.com/path?a=1"),
        Ok(String::from("https://example.com/path?a=1"))
    );
    assert_eq!(
        validate_external_open_target("http://localhost:8080/"),
        Ok(String::from("http://localhost:8080/"))
    );
    assert_eq!(
        validate_external_open_target("helix://about"),
        Ok(String::from("helix://about"))
    );

    // Forbidden schemes & payloads
    for bad in [
        "",
        "   ",
        "javascript:alert(1)",
        "JAVASCRIPT:alert(1)",
        "vbscript:msgbox(1)",
        "ms-msdt:/id PCWDiagnostic",
        "data:text/html,<script>alert(1)</script>",
        "ftp://example.com/file",
        "https://",
        "https:///nohost",
        "https://example.com/\nOPEN_URL https://evil.test",
        "https://example.com/\u{202E}txt.exe",
        "https://example.com/\x00foo",
        "helix://",
        r"\\evil-server\share\page.html",
        "file://evil-server/share/page.html",
    ] {
        assert!(
            validate_external_open_target(bad).is_err(),
            "expected rejection for '{bad}'"
        );
    }

    // Existing local .html/.htm/.svg converts cleanly to file:///...
    let dir = std::env::temp_dir().join(format!("helix_p17_url_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let html_file = dir.join("hello world.html");
    let txt_file = dir.join("notes.txt");
    std::fs::write(&html_file, "<h1>Helix</h1>").expect("write html");
    std::fs::write(&txt_file, "plain").expect("write txt");

    let converted =
        validate_external_open_target(&html_file.to_string_lossy()).expect("html path allowed");
    assert!(
        converted.starts_with("file:///"),
        "expected file:/// URI, got {converted}"
    );
    assert!(
        converted.contains("hello%20world.html"),
        "expected percent-encoded space, got {converted}"
    );
    assert!(validate_external_open_target(&txt_file.to_string_lossy()).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn single_instance_pipe_round_trip_and_exclusion() {
    let profile = std::env::temp_dir().join(format!("helix_p17_profile_{}", std::process::id()));
    let key = profile_instance_key(&profile);
    assert_eq!(key.len(), 16);

    // No server running initially.
    assert_eq!(forward_to_existing_instance(&key, &[]), Ok(false));

    let server = SingleInstanceServer::try_bind(&key)
        .expect("try_bind failed")
        .expect("expected first bind to own pipe");
    assert!(
        server
            .pipe_name()
            .starts_with(r"\\.\pipe\LOCAL\helix-single-instance-"),
        "unexpected pipe name: {}",
        server.pipe_name()
    );

    // Second bind on the same profile key must return Ok(None).
    assert!(
        SingleInstanceServer::try_bind(&key)
            .expect("second try_bind errored")
            .is_none(),
        "second instance must not acquire owned pipe"
    );

    // Malicious scheme rejected by client helper.
    assert!(
        forward_to_existing_instance(&key, &[String::from("javascript:alert(1)")]).is_err(),
        "javascript: URL must be rejected"
    );

    // Valid forward round-trip.
    let targets = vec![
        String::from("https://example.com/phase17"),
        String::from("helix://diagnostics"),
    ];
    assert_eq!(forward_to_existing_instance(&key, &targets), Ok(true));

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut received = Vec::new();
    while Instant::now() < deadline && received.is_empty() {
        received.extend(server.poll_requests());
        if received.is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    assert_eq!(received.len(), 1);
    assert!(received[0].activate);
    assert_eq!(received[0].urls, targets);

    // Clean shutdown releases the pipe so a new server can bind immediately.
    drop(server);
    let rebound = SingleInstanceServer::try_bind(&key)
        .expect("rebind failed")
        .expect("pipe should be released after Drop");
    drop(rebound);
}

#[cfg(windows)]
#[test]
fn isolated_hkcu_default_browser_and_uninstall_round_trip_leaves_zero_keys() {
    use std::process::Command;

    let root = format!(r"Software\HelixTestPhase17_{}", std::process::id());
    let uninstall_root = format!(r"{root}\Uninstall");
    let exe = Path::new(r"C:\Program Files\Helix Browser\helix-servo.exe");
    let icon = Path::new(r"C:\Program Files\Helix Browser\helix.ico");

    register_default_browser_under(&root, exe, icon).expect("register default browser");
    register_uninstall_entry_under(
        &uninstall_root,
        "HelixBrowserTest",
        "Helix Browser (Test)",
        "0.17.0-beta",
        Path::new(r"C:\Program Files\Helix Browser"),
        exe,
        r#""C:\Program Files\Helix Browser\helix-uninstall.exe""#,
        150_000,
    )
    .expect("register uninstall entry");

    let query = Command::new("reg")
        .args(["query", &format!(r"HKCU\{root}"), "/s"])
        .output()
        .expect("reg query");
    assert!(query.status.success(), "expected keys under HKCU\\{root}");
    let out = String::from_utf8_lossy(&query.stdout);
    assert!(out.contains("HelixURL"));
    assert!(out.contains("HelixHTML"));
    assert!(out.contains("ApplicationName"));
    assert!(out.contains("StartMenuInternet"));
    assert!(out.contains("RegisteredApplications"));
    assert!(out.contains("DisplayVersion"));
    assert!(out.contains("0.17.0-beta"));

    unregister_uninstall_entry_under(&uninstall_root, "HelixBrowserTest")
        .expect("unregister uninstall entry");
    unregister_default_browser_under(&root).expect("unregister default browser");

    let after = Command::new("reg")
        .args(["query", &format!(r"HKCU\{root}"), "/s"])
        .output()
        .expect("reg query after unregister");
    assert!(
        !after.status.success(),
        "expected ZERO leftover keys under HKCU\\{root}, got:\n{}",
        String::from_utf8_lossy(&after.stdout)
    );
}

#[cfg(windows)]
#[test]
fn app_user_model_id_and_shortcut_creation_succeed() {
    set_app_user_model_id(HELIX_APP_USER_MODEL_ID).expect("set AppUserModelID");

    let dir = std::env::temp_dir().join(format!("helix_p17_lnk_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let lnk = dir.join("Helix Browser.lnk");
    let exe = std::env::current_exe().expect("current_exe");

    create_windows_shortcut(
        &lnk,
        &exe,
        "--new-window",
        &exe,
        "Helix Browser (Thử nghiệm)",
        &dir,
    )
    .expect("create shortcut");
    let meta = std::fs::metadata(&lnk).expect("shortcut exists");
    assert!(meta.len() > 200, "unexpected .lnk size: {}", meta.len());

    let _ = std::fs::remove_dir_all(&dir);
}
