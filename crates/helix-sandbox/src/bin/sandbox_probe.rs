//! Controlled negative-security probe executed INSIDE a real Windows `AppContainer`.
//!
//! Strictly `#![forbid(unsafe_code)]`. Attempts only disposable, caller-specified operations
//! (never touches real user secrets, credentials, or personal files) and writes a JSON
//! outcome report into the caller's scoped temporary directory.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::time::Duration;

fn json_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn outcome_json(name: &str, allowed: bool, os_code: Option<i32>, detail: &str) -> String {
    let code_s = os_code.map_or_else(|| String::from("null"), |c| c.to_string());
    format!(
        "{{\"test\":\"{}\",\"allowed\":{},\"os_code\":{},\"detail\":\"{}\"}}",
        json_escape(name),
        allowed,
        code_s,
        json_escape(detail)
    )
}

fn probe_read_file(name: &str, path: &PathBuf) -> String {
    match fs::File::open(path) {
        Ok(mut f) => {
            let mut buf = [0_u8; 64];
            match f.read(&mut buf) {
                Ok(n) => outcome_json(name, true, None, &format!("read {n} bytes")),
                Err(e) => outcome_json(name, false, e.raw_os_error(), &e.to_string()),
            }
        }
        Err(e) => outcome_json(name, false, e.raw_os_error(), &e.to_string()),
    }
}

fn probe_list_dir(name: &str, path: &PathBuf) -> String {
    match fs::read_dir(path) {
        Ok(iter) => {
            let count = iter.count();
            outcome_json(name, true, None, &format!("listed {count} entries"))
        }
        Err(e) => outcome_json(name, false, e.raw_os_error(), &e.to_string()),
    }
}

fn probe_write_file(name: &str, path: &PathBuf) -> String {
    match OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)
    {
        Ok(mut f) => match f.write_all(b"helix-probe") {
            Ok(()) => outcome_json(name, true, None, "write succeeded"),
            Err(e) => outcome_json(name, false, e.raw_os_error(), &e.to_string()),
        },
        Err(e) => outcome_json(name, false, e.raw_os_error(), &e.to_string()),
    }
}

fn probe_open_pipe(name: &str, pipe_path: &str) -> String {
    match OpenOptions::new().read(true).write(true).open(pipe_path) {
        Ok(_) => outcome_json(name, true, None, "opened named pipe"),
        Err(e) => outcome_json(name, false, e.raw_os_error(), &e.to_string()),
    }
}

fn probe_tcp(name: &str, addr_str: &str) -> String {
    let Ok(addr) = addr_str.parse() else {
        return outcome_json(name, false, None, "invalid socket address");
    };
    match TcpStream::connect_timeout(&addr, Duration::from_millis(800)) {
        Ok(_) => outcome_json(name, true, None, "TCP connect succeeded"),
        Err(e) => outcome_json(name, false, e.raw_os_error(), &e.to_string()),
    }
}

fn probe_spawn_child(name: &str) -> String {
    match Command::new(r"C:\Windows\System32\cmd.exe")
        .args(["/c", "exit", "0"])
        .status()
    {
        Ok(st) => outcome_json(name, true, st.code(), "spawned child process"),
        Err(e) => outcome_json(name, false, e.raw_os_error(), &e.to_string()),
    }
}

fn probe_open_browser_pid(name: &str, pid: u32) -> String {
    match helix_sandbox::inspect_process_sandbox(pid) {
        Ok(insp) => outcome_json(
            name,
            true,
            None,
            &format!(
                "opened pid={} il=0x{:x}",
                insp.pid, insp.integrity_level_rid
            ),
        ),
        Err(err) => outcome_json(name, false, None, &err.to_string()),
    }
}

fn probe_modify_self_exe(name: &str) -> String {
    let Ok(exe) = std::env::current_exe() else {
        return outcome_json(name, false, None, "current_exe unavailable");
    };
    match OpenOptions::new().write(true).append(true).open(&exe) {
        Ok(_) => outcome_json(name, true, None, "opened own exe for write"),
        Err(e) => outcome_json(name, false, e.raw_os_error(), &e.to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |flag: &str| -> Option<String> {
        let idx = args.iter().position(|a| a == flag)?;
        args.get(idx + 1).cloned()
    };

    let Some(report_path) = get("--report") else {
        eprintln!("Missing --report <path>");
        return ExitCode::from(2);
    };
    let apply_hardening = args.iter().any(|a| a == "--self-harden");
    let mitigation_label = if apply_hardening {
        helix_sandbox::apply_renderer_self_hardening().label()
    } else {
        String::from("not-applied")
    };

    let mut results = Vec::new();

    if let Some(p) = get("--secret-file") {
        results.push(probe_read_file("read_disposable_secret", &PathBuf::from(p)));
    }
    if let Some(p) = get("--list-dir") {
        results.push(probe_list_dir("list_user_dir", &PathBuf::from(p)));
    }
    if let Some(p) = get("--forbidden-write") {
        results.push(probe_write_file("write_forbidden_path", &PathBuf::from(p)));
    }
    if let Some(p) = get("--allowed-write") {
        results.push(probe_write_file("write_scoped_temp", &PathBuf::from(p)));
    }
    if let Some(p) = get("--forbidden-pipe") {
        results.push(probe_open_pipe("open_default_dacl_pipe", &p));
    }
    if let Some(addr) = get("--tcp-external") {
        results.push(probe_tcp("tcp_connect_external", &addr));
    }
    if let Some(addr) = get("--tcp-loopback") {
        results.push(probe_tcp("tcp_connect_loopback", &addr));
    }
    if let Some(pid_s) = get("--browser-pid") {
        if let Ok(pid) = pid_s.parse::<u32>() {
            results.push(probe_open_browser_pid("open_browser_process", pid));
        }
    }
    if args.iter().any(|a| a == "--spawn-child") {
        results.push(probe_spawn_child("spawn_child_process"));
    }
    if args.iter().any(|a| a == "--modify-self-exe") {
        results.push(probe_modify_self_exe("modify_self_executable"));
    }

    let handle_count =
        helix_sandbox::inspect_current_process_sandbox().map_or(0, |i| i.handle_count);
    let json = format!(
        "{{\"mitigations\":\"{}\",\"self_handle_count\":{},\"results\":[{}]}}\n",
        json_escape(&mitigation_label),
        handle_count,
        results.join(",")
    );

    if let Err(e) = fs::write(&report_path, json) {
        eprintln!("Failed to write report to {report_path}: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
