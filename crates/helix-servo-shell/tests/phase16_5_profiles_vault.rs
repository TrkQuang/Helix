//! Phase 16.5 integration tests for Multi-Profile isolation, Guest cleanup, and DPAPI Password
//! Vault security invariants.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use helix_servo_shell::profiles::{
    validate_profile_id, GuestProfileSession, ProfileAccent, ProfileRegistry, DEFAULT_PROFILE_ID,
    MAX_PROFILES, PROFILES_FILE_NAME,
};
use helix_servo_shell::vault::{
    normalize_https_origin, PasswordPromptState, PasswordVault, CSV_EXPORT_SECURITY_WARNING,
    MAX_VAULT_ENTRIES, VAULT_FILE_HEADER,
};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_test_dir(label: &str) -> PathBuf {
    let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "helix-p165-test-{label}-{}-{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create test dir");
    dir
}

#[test]
fn profile_registry_crud_and_isolation() {
    let root = temp_test_dir("profile-crud");
    let mut reg = ProfileRegistry::load_or_init(root.clone()).expect("init registry");
    assert_eq!(reg.list().len(), 1);
    assert_eq!(reg.active_id(), DEFAULT_PROFILE_ID);

    let work = reg
        .create_profile("work", "Work", ProfileAccent::Teal, "W")
        .expect("create work profile");
    assert_eq!(work.id, "work");
    assert_eq!(work.accent, ProfileAccent::Teal);
    assert_eq!(work.accent.rgb(), (0x14, 0xB8, 0xA6));

    // Verify isolated per-profile paths differ across profiles.
    let default_paths = reg
        .profile_paths(DEFAULT_PROFILE_ID)
        .expect("default paths");
    let work_paths = reg.profile_paths("work").expect("work paths");
    assert_ne!(default_paths.dir, work_paths.dir);
    assert_ne!(default_paths.bookmarks, work_paths.bookmarks);
    assert_ne!(default_paths.history, work_paths.history);
    assert_ne!(default_paths.downloads, work_paths.downloads);
    assert_ne!(default_paths.settings, work_paths.settings);
    assert_ne!(default_paths.shields, work_paths.shields);
    assert_ne!(default_paths.session, work_paths.session);
    assert_ne!(default_paths.vault, work_paths.vault);

    // Write distinct bookmark data to each profile.
    let mut default_store = reg
        .open_profile_store(DEFAULT_PROFILE_ID)
        .expect("open default");
    default_store
        .bookmarks
        .add("https://default.example", "Default Site");
    default_store.save_bookmarks().expect("save default");

    let mut work_store = reg.open_profile_store("work").expect("open work");
    work_store.bookmarks.add("https://work.example", "Work Site");
    work_store.save_bookmarks().expect("save work");

    assert!(!reg
        .open_profile_store(DEFAULT_PROFILE_ID)
        .unwrap()
        .bookmarks
        .is_bookmarked("https://work.example"));
    assert!(!reg
        .open_profile_store("work")
        .unwrap()
        .bookmarks
        .is_bookmarked("https://default.example"));

    // Rename, accent update, active switch, persistence reload.
    reg.rename_profile("work", "Work Space").expect("rename");
    reg.set_accent("work", ProfileAccent::Rose).expect("accent");
    reg.set_active("work").expect("set active");

    let reloaded = ProfileRegistry::load_or_init(root.clone()).expect("reload");
    assert_eq!(reloaded.active_id(), "work");
    assert_eq!(reloaded.get("work").unwrap().name, "Work Space");
    assert_eq!(reloaded.get("work").unwrap().accent, ProfileAccent::Rose);

    // Cannot delete active profile.
    let mut reg = reloaded;
    assert!(reg.delete_profile("work").is_err());

    // Switch back to default, then delete work and confirm directory is removed.
    reg.set_active(DEFAULT_PROFILE_ID).expect("switch default");
    reg.delete_profile("work").expect("delete work");
    assert!(!work_paths.dir.exists());
    assert!(reg.get("work").is_none());

    // Cannot delete last remaining profile.
    assert!(reg.delete_profile(DEFAULT_PROFILE_ID).is_err());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn profile_id_rejects_traversal_and_reserved_names() {
    for bad in [
        "",
        "..",
        ".",
        "../evil",
        "a/b",
        "a\\b",
        "UPPER",
        "has space",
        "foo.bar",
        "con",
        "PRN",
        "aux",
        "nul",
        "com1",
        "com9",
        "lpt1",
        "lpt9",
        "a:stream",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", // 33 bytes
    ] {
        assert!(
            validate_profile_id(bad).is_err(),
            "expected profile id '{bad}' to be rejected"
        );
    }

    assert!(validate_profile_id("default").is_ok());
    assert!(validate_profile_id("work_2026-main").is_ok());

    // Enforce MAX_PROFILES limit.
    let root = temp_test_dir("profile-limit");
    let mut reg = ProfileRegistry::load_or_init(root.clone()).expect("init");
    for i in 1..MAX_PROFILES {
        reg.create_profile(&format!("p-{i}"), &format!("P{i}"), ProfileAccent::Indigo, "P")
            .expect("create within limit");
    }
    assert!(reg
        .create_profile("overflow", "Overflow", ProfileAccent::Amber, "O")
        .is_err());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn guest_session_never_writes_registry_and_cleans_up_completely() {
    let root = temp_test_dir("guest-root");
    let temp_base = temp_test_dir("guest-temp");
    let _reg = ProfileRegistry::load_or_init(root.clone()).expect("init");
    let before_tsv = fs::read_to_string(root.join(PROFILES_FILE_NAME)).expect("read tsv");

    let guest_dir: PathBuf;
    {
        let guest = GuestProfileSession::start_in(&temp_base).expect("start guest");
        assert!(guest.is_private_mode());
        assert!(guest.profile_entry().is_guest);
        guest_dir = guest.dir().to_path_buf();
        assert!(guest_dir.exists());
        fs::write(guest_dir.join("ephemeral.txt"), b"temp guest artifact").expect("write temp");
    }
    // Drop must recursively delete 100% of Guest directory.
    assert!(!guest_dir.exists(), "guest directory must be deleted on drop");

    // Explicit cleanup is idempotent.
    let mut guest2 = GuestProfileSession::start_in(&temp_base).expect("start guest 2");
    let dir2 = guest2.dir().to_path_buf();
    guest2.cleanup().expect("explicit cleanup");
    assert!(!dir2.exists());
    guest2.cleanup().expect("idempotent cleanup");

    // Zero guest entries written to profiles.tsv.
    let after_tsv = fs::read_to_string(root.join(PROFILES_FILE_NAME)).expect("read tsv after");
    assert_eq!(before_tsv, after_tsv);
    assert!(!after_tsv.contains("guest"));

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&temp_base);
}

#[test]
fn origin_normalization_is_strict_https_only() {
    assert_eq!(
        normalize_https_origin("https://EXAMPLE.COM:443/login?next=/home#top").unwrap(),
        "https://example.com"
    );
    assert_eq!(
        normalize_https_origin("https://example.com:8443/auth").unwrap(),
        "https://example.com:8443"
    );
    assert_eq!(
        normalize_https_origin("https://sub.example.com/login").unwrap(),
        "https://sub.example.com"
    );

    for bad in [
        "",
        "http://example.com/login",
        "file:///C:/secrets.txt",
        "javascript:alert(1)",
        "data:text/html,<h1>hi</h1>",
        "about:blank",
        "https://user:pass@example.com/login",
        "https://user@example.com/login",
        "https://@example.com/login",
        "https://evil.com\\@good.com",
        "https://example.com/\nlogin",
        "ftp://example.com/file",
    ] {
        assert!(
            normalize_https_origin(bad).is_err(),
            "expected origin '{bad}' to be rejected"
        );
    }
}

#[cfg(windows)]
#[test]
fn vault_dpapi_round_trip_redaction_and_exact_origin_matching() {
    let dir = temp_test_dir("vault-dpapi");
    let vault_path = dir.join("vault.enc");
    let secret = "S3cr3t!Pass#2026_UniqueToken";

    let mut vault = PasswordVault::open("profile-a", vault_path.clone(), false).expect("open");
    let id = vault
        .upsert("https://EXAMPLE.COM:443/login", "alice@example.com", secret)
        .expect("upsert");

    // Verify vault.enc format and ZERO plaintext password bytes on disk.
    let raw_disk = fs::read_to_string(&vault_path).expect("read vault.enc");
    assert!(raw_disk.starts_with(VAULT_FILE_HEADER));
    assert!(!raw_disk.contains(secret));
    assert!(!raw_disk.contains("alice@example.com"));

    // Exact-origin matching returns metadata ONLY (no password field).
    let hits = vault.matching_for_origin("https://example.com/settings");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].username, "alice@example.com");
    assert_eq!(hits[0].id, id);

    // Rejects http://, subdomain, port mismatch, and userinfo.
    assert!(vault.matching_for_origin("http://example.com/login").is_empty());
    assert!(vault
        .matching_for_origin("https://sub.example.com/login")
        .is_empty());
    assert!(vault
        .matching_for_origin("https://example.com:8443/login")
        .is_empty());
    assert!(vault
        .matching_for_origin("https://user@example.com/login")
        .is_empty());

    // Reveal requires explicit confirmation.
    assert!(vault.reveal_password(id, false).is_err());
    assert_eq!(vault.reveal_password(id, true).unwrap(), secret);

    // Debug output must redact password completely.
    let dbg_vault = format!("{vault:?}");
    assert!(!dbg_vault.contains(secret));

    // Reopen with same profile_id succeeds.
    let reopened = PasswordVault::open("profile-a", vault_path.clone(), false).expect("reopen");
    assert_eq!(reopened.len(), 1);
    assert_eq!(reopened.reveal_password(id, true).unwrap(), secret);

    // Reopen with different profile_id MUST fail due to domain-separation entropy.
    assert!(PasswordVault::open("profile-b", vault_path.clone(), false).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn vault_prompt_flow_and_encrypted_never_origins() {
    let dir = temp_test_dir("vault-prompt");
    let vault_path = dir.join("vault.enc");
    let pw1 = "FirstPw!987";
    let pw2 = "SecondPw!654";

    let mut vault = PasswordVault::open("prompt-prof", vault_path.clone(), false).expect("open");
    assert!(vault
        .notify_form_submitted("https://bank.example/signin", "bob", pw1)
        .expect("notify save"));
    assert!(matches!(
        vault.prompt_state(),
        PasswordPromptState::PendingSave { .. }
    ));
    let prompt_dbg = format!("{:?}", vault.prompt_state());
    assert!(prompt_dbg.contains("[REDACTED]"));
    assert!(!prompt_dbg.contains(pw1));

    let id = vault.prompt_save().expect("save prompt").expect("some id");
    assert_eq!(vault.prompt_state(), &PasswordPromptState::Idle);
    assert_eq!(vault.reveal_password(id, true).unwrap(), pw1);

    // Same password -> no prompt.
    assert!(!vault
        .notify_form_submitted("https://bank.example/signin", "bob", pw1)
        .expect("same pw"));

    // New password -> PendingUpdate.
    assert!(vault
        .notify_form_submitted("https://bank.example/signin", "bob", pw2)
        .expect("update pw"));
    assert!(matches!(
        vault.prompt_state(),
        PasswordPromptState::PendingUpdate { .. }
    ));
    vault.prompt_dismiss();
    assert_eq!(vault.prompt_state(), &PasswordPromptState::Idle);
    assert_eq!(vault.reveal_password(id, true).unwrap(), pw1);

    // Never save origin persisted encrypted inside vault.enc.
    assert!(vault
        .notify_form_submitted("https://never.example/login", "eve", "pw")
        .expect("notify never"));
    let saved_never = vault
        .prompt_never_for_origin()
        .expect("never")
        .expect("some origin");
    assert_eq!(saved_never, "https://never.example");

    let disk = fs::read_to_string(&vault_path).expect("read vault");
    assert!(!disk.contains("never.example"));

    let mut reopened = PasswordVault::open("prompt-prof", vault_path, false).expect("reopen");
    assert!(reopened.is_never_origin("https://never.example/any"));
    assert!(!reopened
        .notify_form_submitted("https://never.example/login", "eve", "pw")
        .expect("suppressed"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn vault_private_or_guest_performs_zero_writes_and_zero_prompts() {
    let dir = temp_test_dir("vault-private");
    let vault_path = dir.join("vault.enc");
    let mut vault = PasswordVault::open("guest-1", vault_path.clone(), true).expect("open private");

    assert!(vault.is_private_or_guest());
    assert!(vault
        .upsert("https://example.com", "alice", "secret")
        .is_err());
    assert!(vault.save().is_err());
    assert!(!vault
        .notify_form_submitted("https://example.com", "alice", "secret")
        .expect("no prompt"));
    assert_eq!(vault.prompt_state(), &PasswordPromptState::Idle);
    assert!(vault.export_csv(true).is_err());
    assert!(vault.import_csv("https://example.com,a,b\n").is_err());
    assert!(!vault_path.exists());

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn vault_csv_export_warning_and_rfc4180_import_validation() {
    let dir = temp_test_dir("vault-csv");
    let vault_path = dir.join("vault.enc");
    let mut vault = PasswordVault::open("csv-prof", vault_path.clone(), false).expect("open");

    vault
        .upsert("https://app.example/login", "user,one", "p\"a,ss")
        .expect("upsert special");

    // Export requires confirmed_warning == true and surfaces warning string.
    let err = vault.export_csv(false).expect_err("must warn");
    assert!(err.contains(CSV_EXPORT_SECURITY_WARNING));

    let csv = vault.export_csv(true).expect("export ok");
    assert!(csv.starts_with("url,username,password\n"));
    assert!(csv.contains("\"user,one\""));
    assert!(csv.contains("\"p\"\"a,ss\""));

    // Import into a second vault with mixed valid + invalid/non-HTTPS rows.
    let path2 = dir.join("vault2.enc");
    let mut vault2 = PasswordVault::open("csv-prof-2", path2, false).expect("open 2");
    let mixed = format!(
        "{csv}\
http://insecure.example/login,bad,pw\n\
file:///etc/passwd,bad,pw\n\
javascript:alert(1),bad,pw\n\
https://user@spoof.example,bad,pw\n\
https://good.example:9443/in,bob,\"line1\nline2\"\n\
malformed_row_only_two,cols\n\
https://empty-pw.example,carol,\n"
    );
    let report = vault2.import_csv(&mixed).expect("import ok");
    assert_eq!(report.imported, 2);
    assert_eq!(report.updated, 0);
    assert_eq!(report.skipped, 6);
    assert_eq!(report.skipped_limit, 0);

    let hits = vault2.matching_for_origin("https://app.example");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].username, "user,one");
    assert_eq!(vault2.reveal_password(hits[0].id, true).unwrap(), "p\"a,ss");

    let hits2 = vault2.matching_for_origin("https://good.example:9443");
    assert_eq!(hits2.len(), 1);
    assert_eq!(
        vault2.reveal_password(hits2[0].id, true).unwrap(),
        "line1\nline2"
    );

    // Ensure MAX_VAULT_ENTRIES is respected on bulk import.
    use std::fmt::Write as _;
    let mut bulk = String::from("url,username,password\n");
    for i in 0..=MAX_VAULT_ENTRIES {
        let _ = writeln!(bulk, "https://s{i}.example,u{i},pw{i}");
    }
    let path3 = dir.join("vault3.enc");
    let mut vault3 = PasswordVault::open("csv-limit", path3, false).expect("open 3");
    let limit_report = vault3.import_csv(&bulk).expect("bulk import");
    assert_eq!(limit_report.imported, MAX_VAULT_ENTRIES);
    assert_eq!(limit_report.skipped_limit, 1);
    assert_eq!(vault3.len(), MAX_VAULT_ENTRIES);

    let _ = fs::remove_dir_all(&dir);
}
