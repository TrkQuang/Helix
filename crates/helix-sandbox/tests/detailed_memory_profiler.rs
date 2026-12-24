//! Milestone 13.3.1: Verifies Windows `PROCESS_MEMORY_COUNTERS_EX2` detailed memory profiling.

#[cfg(windows)]
#[test]
fn detailed_memory_reports_exact_private_ws_handles_and_threads() {
    let pid = helix_sandbox::current_pid();
    let mem = helix_sandbox::query_process_memory_detailed(pid)
        .expect("query_process_memory_detailed(self)");
    assert_eq!(mem.pid, pid);
    assert!(mem.private_bytes > 0, "private_bytes must be > 0");
    assert!(mem.working_set_bytes > 0, "working_set_bytes must be > 0");
    assert!(
        mem.exact_private_ws,
        "Windows 11 should support PROCESS_MEMORY_COUNTERS_EX2"
    );
    assert!(
        mem.working_set_private_bytes > 0,
        "working_set_private_bytes must be > 0"
    );
    assert!(
        mem.working_set_private_bytes <= mem.working_set_bytes,
        "private WS ({}) must not exceed total WS ({})",
        mem.working_set_private_bytes,
        mem.working_set_bytes
    );
    assert!(mem.handle_count > 0, "handle_count must be > 0");
    assert!(mem.thread_count >= 1, "thread_count must be >= 1");
    let _children = helix_sandbox::enumerate_child_pids(pid);
}
