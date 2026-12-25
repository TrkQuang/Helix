//! Milestone 13.2.10: Live multiprocess `AppContainer` crash-survival verification.
//!
//! Spawns the real `helix-servo.exe` binary with `-M` (2 HTTPS tabs across 2 distinct origins),
//! waits until both content processes are live and independently verified inside zero-capability
//! Windows `AppContainer`, kills one content PID externally with `taskkill /F /PID`, verifies
//! the Browser process AND the unaffected sibling content process both survive cleanly, and
//! confirms zero orphan `helix-servo.exe` processes remain after exit.

#[cfg(all(windows, feature = "servo-engine"))]
mod win_crash_recovery {
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use helix_sandbox::inspect_process_sandbox;

    fn list_child_pids(browser_pid: u32) -> Vec<u32> {
        let script = format!(
            "Get-CimInstance Win32_Process -Filter \"Name='helix-servo.exe' AND ParentProcessId={browser_pid}\" | Select-Object -ExpandProperty ProcessId"
        );
        let Ok(out) = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
        else {
            return Vec::new();
        };
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.trim().parse::<u32>().ok())
            .collect()
    }

    #[test]
    fn killing_one_appcontainer_content_process_preserves_browser_and_sibling_tab() {
        let exe = PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"));
        let metrics_path =
            std::env::temp_dir().join(format!("helix-crash-rec-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&metrics_path);

        let mut browser = Command::new(&exe)
            .args([
                "--multiprocess",
                "--headless",
                "--timeout-ms",
                "20000",
                "--auto-close-ms",
                "8000",
                "--tab",
                "https://example.com/",
                "--tab",
                "https://example.org/",
                "--metrics-json",
                &metrics_path.to_string_lossy(),
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn helix-servo.exe -M");
        let browser_pid = browser.id();

        // Wait up to 10s for 2 real AppContainer content processes to spawn.
        let start = Instant::now();
        let mut children = Vec::new();
        while start.elapsed() < Duration::from_secs(10) {
            children = list_child_pids(browser_pid);
            if children.len() >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        assert!(
            children.len() >= 2,
            "expected >=2 AppContainer content processes, got {children:?}"
        );

        // Verify Browser is NOT in AppContainer while BOTH children ARE in zero-cap AppContainer.
        let browser_insp = inspect_process_sandbox(browser_pid).expect("inspect browser");
        assert!(!browser_insp.is_app_container);
        assert!(browser_insp.integrity_level_rid >= 0x2000);

        for &cpid in &children {
            let insp = inspect_process_sandbox(cpid).expect("inspect child");
            assert!(
                insp.is_app_container,
                "child PID {cpid} must be AppContainer"
            );
            assert_eq!(insp.integrity_level_rid, 0x1000);
            assert_eq!(insp.capability_sids, [] as [String; 0]);
            assert!(insp.in_job_object);
        }

        let victim_pid = children[0];
        let survivor_pid = children[1];

        // Kill one content process externally (simulating renderer crash/OOM).
        let kill_st = Command::new("taskkill")
            .args(["/F", "/PID", &victim_pid.to_string()])
            .status()
            .expect("taskkill victim");
        assert!(kill_st.success(), "taskkill failed for PID {victim_pid}");

        // Wait 1.5s and verify Browser + unaffected sibling tab BOTH survived!
        std::thread::sleep(Duration::from_millis(1500));
        assert!(
            browser.try_wait().expect("try_wait browser").is_none(),
            "browser process must survive single content-process crash"
        );
        assert!(
            inspect_process_sandbox(survivor_pid).is_ok(),
            "unaffected sibling AppContainer PID {survivor_pid} must stay alive"
        );

        // Wait for clean auto-close exit.
        let output = browser.wait_with_output().expect("wait browser");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "browser exited abnormally after content crash: {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            output.status
        );

        // Verify zero orphan child processes remain after exit.
        std::thread::sleep(Duration::from_millis(500));
        let orphans = list_child_pids(browser_pid);
        assert!(
            orphans.is_empty(),
            "orphan content PIDs remained after shutdown: {orphans:?}"
        );

        let json = std::fs::read_to_string(&metrics_path).unwrap_or_default();
        let _ = std::fs::remove_file(&metrics_path);
        assert!(
            json.contains("\"sandbox_enabled\":true")
                && json.contains("\"sandbox_verified_count\":2"),
            "unexpected metrics JSON after crash recovery: {json}"
        );
    }
}
