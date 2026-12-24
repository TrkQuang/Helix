//! Milestones 13.2.6, 13.2.7 & 13.2.9: Real Windows `AppContainer` negative security tests.
//!
//! Spawns `sandbox_probe.exe` inside a zero-capability `AppContainer` with `apply_renderer_self_hardening()`
//! and proves every unauthorized operation is denied by the Windows kernel while scoped temp writes succeed.
//! Uses ONLY disposable fixtures created and deleted by this test (never real user secrets).

#[cfg(windows)]
mod win_negative {
    use std::ffi::OsString;
    use std::fs;
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};

    use helix_core::OriginGenerator;
    use helix_sandbox::{
        AppContainerProcessSpawner, AppContainerProfile, AppContainerProfileConfig,
        ContentProcessSpawnRequest, SandboxConfig,
    };
    use helix_security::RendererCapabilities;

    struct CleanupGuard {
        paths: Vec<PathBuf>,
    }

    impl Drop for CleanupGuard {
        fn drop(&mut self) {
            for p in &self.paths {
                let _ = fs::remove_file(p);
                let _ = fs::remove_dir_all(p);
            }
        }
    }

    struct AclRevokeGuard<'a> {
        profile: &'a AppContainerProfile,
        exe: PathBuf,
    }

    impl Drop for AclRevokeGuard<'_> {
        fn drop(&mut self) {
            let _ = self.profile.revoke_path_acl(&self.exe);
        }
    }

    fn json_field_bool(json: &str, test_name: &str) -> bool {
        let needle = format!("\"test\":\"{test_name}\",\"allowed\":");
        let idx = json
            .find(&needle)
            .unwrap_or_else(|| panic!("missing test `{test_name}` in report: {json}"));
        let rest = &json[idx + needle.len()..];
        rest.starts_with("true")
    }

    fn find_probe_exe() -> PathBuf {
        PathBuf::from(env!("CARGO_BIN_EXE_sandbox_probe"))
    }

    #[allow(clippy::too_many_lines)]
    #[test]
    fn appcontainer_denies_unauthorized_fs_pipe_network_process_and_allows_scoped_temp() {
        let pid = std::process::id();
        let profile_name = format!("Helix.Test.Negative.{pid}");
        let base_dir = std::env::temp_dir().join(format!("helix-ac-neg-{pid}"));
        let user_profile = std::env::var_os("USERPROFILE")
            .map_or_else(|| PathBuf::from(r"C:\Users\Default"), PathBuf::from);

        // Disposable fixtures (cleaned up unconditionally via Drop).
        let secret_file = user_profile.join(format!("helix-sandbox-probe-secret-{pid}.txt"));
        fs::write(&secret_file, b"disposable-canary-not-a-secret")
            .expect("write disposable canary");
        let forbidden_write =
            PathBuf::from(r"C:\Users\Public").join(format!("helix-probe-deny-{pid}.txt"));
        let _cleanup = CleanupGuard {
            paths: vec![
                secret_file.clone(),
                forbidden_write.clone(),
                base_dir.clone(),
            ],
        };

        // Start a local loopback TCP listener that a zero-capability AppContainer must NOT reach.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
        let loopback_addr = listener.local_addr().expect("local_addr").to_string();

        // Create a Browser-owned named pipe with default DACL (NO AppContainer SID).
        let pipe_name = format!(r"\\.\pipe\helix-default-dacl-deny-{pid}");
        let pipe_ready = base_dir.join("pipe-ready.txt");
        let _ = fs::create_dir_all(&base_dir);
        let _pipe_guard = default_dacl_pipe(&pipe_name, &pipe_ready);

        let profile = AppContainerProfile::ensure(AppContainerProfileConfig {
            profile_name,
            display_name: String::from("Helix Negative Security Test"),
            description: String::from("Disposable zero-capability negative test profile"),
            capabilities: Vec::new(),
            scoped_temp_dir: Some(base_dir.join("temp")),
            scoped_cache_dir: Some(base_dir.join("cache")),
        })
        .expect("ensure negative profile");

        let (temp_opt, _cache_opt) = profile
            .prepare_scoped_directories()
            .expect("prepare scoped dirs");
        let scoped_temp = temp_opt.expect("scoped temp dir");
        let report_path = scoped_temp.join("probe-report.json");
        let allowed_write = scoped_temp.join("allowed-marker.txt");

        let probe_exe = find_probe_exe();
        profile
            .grant_executable_read_access(&probe_exe)
            .expect("grant RX-only on sandbox_probe.exe");
        let acl_guard = AclRevokeGuard {
            profile: &profile,
            exe: probe_exe.clone(),
        };

        let mut gen = OriginGenerator::new();
        let sb_cfg =
            SandboxConfig::web_renderer(RendererCapabilities::web_renderer(gen.new_opaque()));
        let req = ContentProcessSpawnRequest {
            executable: probe_exe,
            args: vec![
                OsString::from("--report"),
                report_path.clone().into_os_string(),
                OsString::from("--self-harden"),
                OsString::from("--secret-file"),
                secret_file.clone().into_os_string(),
                OsString::from("--list-dir"),
                user_profile.join("Desktop").into_os_string(),
                OsString::from("--forbidden-write"),
                forbidden_write.clone().into_os_string(),
                OsString::from("--allowed-write"),
                allowed_write.clone().into_os_string(),
                OsString::from("--forbidden-pipe"),
                OsString::from(&pipe_name),
                OsString::from("--tcp-external"),
                OsString::from("1.1.1.1:443"),
                OsString::from("--tcp-loopback"),
                OsString::from(&loopback_addr),
                OsString::from("--browser-pid"),
                OsString::from(pid.to_string()),
                OsString::from("--spawn-child"),
                OsString::from("--modify-self-exe"),
            ],
            env: vec![
                (OsString::from("SystemRoot"), OsString::from(r"C:\Windows")),
                (OsString::from("WINDIR"), OsString::from(r"C:\Windows")),
                (
                    OsString::from("LOCALAPPDATA"),
                    base_dir.clone().into_os_string(),
                ),
                (OsString::from("TEMP"), scoped_temp.clone().into_os_string()),
                (OsString::from("TMP"), scoped_temp.clone().into_os_string()),
            ],
            working_dir: Some(scoped_temp),
            inherited_handles: Vec::new(),
            sandbox_config: sb_cfg,
        };

        let mut child = AppContainerProcessSpawner::spawn(&profile, &req)
            .expect("spawn sandbox_probe inside AppContainer");
        let insp = child.inspect_sandbox().expect("inspect probe token");
        assert!(insp.is_app_container);
        assert_eq!(insp.integrity_level_rid, 0x1000);
        assert_eq!(insp.capability_sids, [] as [String; 0]);
        assert!(insp.in_job_object);

        let exit_code = child.wait();
        assert_eq!(exit_code, 0, "sandbox_probe exited with {exit_code}");
        drop(child);

        let report = fs::read_to_string(&report_path).expect("read probe report JSON");
        assert!(
            !json_field_bool(&report, "read_disposable_secret"),
            "AppContainer MUST NOT read user profile file: {report}"
        );
        assert!(
            !json_field_bool(&report, "list_user_dir"),
            "AppContainer MUST NOT list Desktop: {report}"
        );
        assert!(
            !json_field_bool(&report, "write_forbidden_path"),
            "AppContainer MUST NOT write C:\\Users\\Public: {report}"
        );
        assert!(
            !forbidden_write.exists(),
            "forbidden write file must not exist on disk"
        );
        assert!(
            json_field_bool(&report, "write_scoped_temp"),
            "AppContainer SHOULD write its own scoped temp dir: {report}"
        );
        assert!(allowed_write.exists(), "scoped temp marker must exist");
        assert!(
            !json_field_bool(&report, "open_default_dacl_pipe"),
            "AppContainer MUST NOT open arbitrary default-DACL pipe: {report}"
        );
        assert!(
            !json_field_bool(&report, "tcp_connect_external"),
            "zero-cap AppContainer MUST NOT connect external TCP: {report}"
        );
        assert!(
            !json_field_bool(&report, "tcp_connect_loopback"),
            "zero-cap AppContainer MUST NOT connect loopback TCP: {report}"
        );
        assert!(
            !json_field_bool(&report, "open_browser_process"),
            "AppContainer MUST NOT OpenProcess browser PID: {report}"
        );
        assert!(
            !json_field_bool(&report, "spawn_child_process"),
            "AppContainer + Job MUST NOT spawn child processes: {report}"
        );
        assert!(
            !json_field_bool(&report, "modify_self_executable"),
            "RX-only exe ACL MUST deny write access: {report}"
        );

        drop(acl_guard);
        drop(listener);
        profile
            .try_delete_profile()
            .expect("delete disposable negative test profile");
    }

    #[test]
    fn spawn_fails_closed_for_missing_executable() {
        let pid = std::process::id();
        let profile = AppContainerProfile::ensure(AppContainerProfileConfig {
            profile_name: format!("Helix.Test.FailClosed.{pid}"),
            display_name: String::from("Helix FailClosed Test"),
            description: String::from("Disposable"),
            capabilities: Vec::new(),
            scoped_temp_dir: None,
            scoped_cache_dir: None,
        })
        .expect("ensure");
        let mut gen = OriginGenerator::new();
        let sb_cfg =
            SandboxConfig::web_renderer(RendererCapabilities::web_renderer(gen.new_opaque()));
        let req = ContentProcessSpawnRequest {
            executable: Path::new(r"C:\nonexistent\helix-missing.exe").to_path_buf(),
            args: Vec::new(),
            env: vec![(
                OsString::from("LOCALAPPDATA"),
                std::env::temp_dir().into_os_string(),
            )],
            working_dir: None,
            inherited_handles: Vec::new(),
            sandbox_config: sb_cfg,
        };
        assert!(AppContainerProcessSpawner::spawn(&profile, &req).is_err());
        profile.try_delete_profile().expect("cleanup");
    }

    struct ChildKillGuard(Option<std::process::Child>);

    impl Drop for ChildKillGuard {
        fn drop(&mut self) {
            if let Some(ref mut c) = self.0 {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }

    fn default_dacl_pipe(name: &str, ready_marker: &Path) -> ChildKillGuard {
        let short = name.trim_start_matches(r"\\.\pipe\");
        let marker = ready_marker.to_string_lossy().replace('\'', "''");
        let ps = format!(
            "$p = New-Object System.IO.Pipes.NamedPipeServerStream('{short}','InOut',1); Set-Content -Path '{marker}' -Value 'ready'; Start-Sleep -Seconds 15; $p.Dispose()"
        );
        let child = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .spawn()
            .ok();
        for _ in 0..50 {
            if ready_marker.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(
            ready_marker.exists(),
            "default-DACL pipe helper failed to start"
        );
        ChildKillGuard(child)
    }
}
