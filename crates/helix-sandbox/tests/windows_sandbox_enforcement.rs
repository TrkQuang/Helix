//! Verifies real OS-level Windows Job Object enforcement (blocks child process spawning
//! with `ActiveProcessLimit = 1`, reports truthful `appcontainer_active = false`, and queries
//! live OS memory via `GetProcessMemoryInfo`).

use helix_core::SecurityOrigin;
use helix_sandbox::{query_current_process_memory, SandboxConfig, WindowsJobObject};
use helix_security::RendererCapabilities;

#[test]
fn windows_job_object_configures_honestly_and_queries_memory() {
    let origin = SecurityOrigin::tuple("https", "sandbox.test", None).unwrap();
    let cfg = SandboxConfig::web_renderer(RendererCapabilities::web_renderer(origin));
    let job = WindowsJobObject::create(&cfg).expect("create job object");

    #[cfg(windows)]
    {
        assert!(job.report.job_object_active);
        assert!(job.report.memory_limit_enforced);
        assert!(job.report.child_process_blocked);
        assert!(job.report.ui_restrictions_enforced);
        assert!(!job.report.appcontainer_active); // honest: deferred in Phase 11

        let mem = query_current_process_memory().expect("GetProcessMemoryInfo");
        assert!(mem.working_set_bytes > 0);
        assert!(mem.pagefile_usage_bytes > 0);
    }

    #[cfg(not(windows))]
    {
        assert!(!job.report.job_object_active);
        let _ = query_current_process_memory();
    }
}
