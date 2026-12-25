//! Phase 15 (Work Packages E & G): Kiểm thử bảo mật, lọc tên tệp tải xuống, chính sách `file://`,
//! ngữ nghĩa không gây nhầm lẫn của `SelfSecurityReport`, `LogonSid` (`S-1-5-5-`) và xác minh PID
//! hai chiều trên `DualPipeServer`.

use helix_network::{FileAccessPolicy, SchemePolicy};
use helix_servo_shell::security::{
    is_dangerous_download_extension, is_file_url_allowed, sanitize_download_filename,
};
use helix_servo_shell::{HelixNavigationGate, NavigationDecision};

#[test]
fn sanitize_download_filename_strips_traversal_reserved_and_control_chars() {
    assert_eq!(sanitize_download_filename("../../evil.exe"), "evil.exe");
    assert_eq!(
        sanitize_download_filename(r"C:\Windows\System32\cmd.exe"),
        "cmd.exe"
    );
    assert_eq!(sanitize_download_filename(".."), "download");
    assert_eq!(sanitize_download_filename("dir/.."), "download");
    assert_eq!(sanitize_download_filename("   ...  "), "download");
    assert_eq!(sanitize_download_filename(""), "download");

    // Ký tự điều khiển ASCII, ký tự cấm trên Windows và dấu chấm/khoảng trắng cuối tên.
    assert_eq!(
        sanitize_download_filename("report\0\n\r:?.pdf. "),
        "report__.pdf"
    );
    assert_eq!(sanitize_download_filename("notes.txt..."), "notes.txt");

    // Ngăn giả mạo phần mở rộng bằng ký tự bidi override (RLO U+202E).
    assert_eq!(
        sanitize_download_filename("invoice\u{202E}fdp.exe"),
        "invoicefdp.exe"
    );

    // Tên thiết bị dành riêng trên Windows phải được thêm tiền tố `_`.
    assert_eq!(sanitize_download_filename("CON"), "_CON");
    assert_eq!(sanitize_download_filename("prn.txt"), "_prn.txt");
    assert_eq!(sanitize_download_filename("AUX.ps1."), "_AUX.ps1");
    assert_eq!(sanitize_download_filename("nul"), "_nul");
    assert_eq!(sanitize_download_filename("COM1.log"), "_COM1.log");
    assert_eq!(sanitize_download_filename("com9"), "_com9");
    assert_eq!(sanitize_download_filename("LPT1.bin"), "_LPT1.bin");
    assert_eq!(sanitize_download_filename("lpt9.doc"), "_lpt9.doc");

    // Không cho phép chuỗi `..` còn sót lại sau làm sạch.
    let collapsed = sanitize_download_filename("a..b.txt");
    assert!(!collapsed.contains(".."), "unexpected '..' in {collapsed}");

    // Giới hạn độ dài nhưng giữ phần mở rộng hợp lệ.
    let long_name = format!("{}.pdf", "a".repeat(260));
    let sanitized_long = sanitize_download_filename(&long_name);
    assert!(sanitized_long.chars().count() <= 180);
    assert!(std::path::Path::new(&sanitized_long)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")));
}

#[test]
fn dangerous_download_extension_classifier_covers_all_windows_risks() {
    for ext in [
        "exe", "msi", "bat", "cmd", "ps1", "vbs", "js", "hta", "scr", "lnk", "jar", "dll",
    ] {
        let normal = format!("payload.{ext}");
        let upper = format!("PAYLOAD.{}", ext.to_ascii_uppercase());
        let trailing = format!("invoice.pdf.{ext}.  ");
        let bidi = format!("photo\u{202E}gnp.{ext}");
        assert!(
            is_dangerous_download_extension(&normal),
            "expected dangerous: {normal}"
        );
        assert!(
            is_dangerous_download_extension(&upper),
            "expected dangerous: {upper}"
        );
        assert!(
            is_dangerous_download_extension(&trailing),
            "expected dangerous: {trailing}"
        );
        assert!(
            is_dangerous_download_extension(&bidi),
            "expected dangerous: {bidi}"
        );
    }

    for safe in [
        "report.pdf",
        "photo.png",
        "archive.zip",
        "notes.txt",
        "video.mp4",
        "README",
        "my.exe.txt",
    ] {
        assert!(
            !is_dangerous_download_extension(safe),
            "expected safe: {safe}"
        );
    }
}

#[test]
fn navigation_gate_and_file_url_policy_enforce_strict_containment() {
    let default_gate = HelixNavigationGate::default();
    assert_eq!(
        default_gate.evaluate("https://example.com/"),
        NavigationDecision::Allow
    );
    assert_eq!(
        default_gate.evaluate("http://127.0.0.1:8080/ok"),
        NavigationDecision::Allow
    );
    assert_eq!(
        default_gate.evaluate("about:blank"),
        NavigationDecision::Allow
    );
    assert_eq!(
        default_gate.evaluate("helix://newtab"),
        NavigationDecision::InternalPage
    );

    for blocked in [
        "",
        "javascript:alert(1)",
        "  JaVaScRiPt:alert(1)",
        "vbscript:msgbox(1)",
        "data:text/html,<script>alert(1)</script>",
        "data:TEXT/HTML;base64,PHNjcmlwdD4=",
        "file:///C:/Windows/win.ini",
        "ftp://example.com/file",
    ] {
        assert!(
            matches!(default_gate.evaluate(blocked), NavigationDecision::Deny(_)),
            "expected deny for {blocked}"
        );
    }

    assert!(!is_file_url_allowed(
        "file:///C:/Windows/win.ini",
        &SchemePolicy::browser_default()
    ));
    assert!(!is_file_url_allowed(
        "https://example.com/",
        &SchemePolicy::browser_default()
    ));

    // Khi cấu hình AllowedRoots cụ thể, cổng điều hướng vẫn chặn path traversal thoát ra ngoài.
    let base = std::env::temp_dir().join(format!("helix_p15_file_gate_{}", std::process::id()));
    let allowed_dir = base.join("allowed");
    let _ = std::fs::create_dir_all(&allowed_dir);
    let inside = allowed_dir.join("index.html");
    let outside = base.join("secret.txt");
    std::fs::write(&inside, "<h1>ok</h1>").expect("write inside");
    std::fs::write(&outside, "secret").expect("write outside");

    let mut policy = SchemePolicy::browser_default();
    policy.file_access = FileAccessPolicy::allow_directory(&allowed_dir);
    let scoped_gate = HelixNavigationGate::new(policy.clone());

    let to_file_url = |p: &std::path::Path| {
        let norm = p.to_string_lossy().replace('\\', "/");
        format!("file:///{}", norm.trim_start_matches('/'))
    };
    let inside_url = to_file_url(&inside);
    let outside_url = to_file_url(&outside);
    let traversal_url = format!(
        "file:///{}/allowed/../secret.txt",
        base.to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
    );

    assert!(is_file_url_allowed(&inside_url, &policy));
    assert_eq!(scoped_gate.evaluate(&inside_url), NavigationDecision::Allow);
    assert!(!is_file_url_allowed(&outside_url, &policy));
    assert!(matches!(
        scoped_gate.evaluate(&outside_url),
        NavigationDecision::Deny(_)
    ));
    assert!(!is_file_url_allowed(&traversal_url, &policy));
    assert!(matches!(
        scoped_gate.evaluate(&traversal_url),
        NavigationDecision::Deny(_)
    ));

    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(all(windows, feature = "servo-engine"))]
mod win_media_security_tests {
    use std::time::Duration;

    use helix_media::pipe::{
        connect_dual_pipe_verified, is_valid_sddl_sid, unique_local_pipe_name, DualPipeServer,
    };
    use helix_media::protocol::{decode_event, encode_event, MediaEvent};
    use helix_media::{query_current_logon_sid_string, MediaLimits, SelfSecurityReport};

    #[test]
    fn self_security_report_semantics_and_wire_compat_are_unambiguous() {
        let all_blocked = SelfSecurityReport {
            win_temp_write_blocked: true,
            user_profile_write_blocked: true,
            user_profile_read_blocked: true,
            parent_open_all_access_blocked: true,
            child_spawn_blocked: true,
            self_integrity_rid: 0x1000,
            self_is_restricted: true,
            self_in_job: true,
            detail: String::from(
                "il=0x1000 restricted=true in_job=true strict=true no_child=true user_profile_read_blocked=true child_spawn_blocked=true",
            ),
        };
        assert!(all_blocked.all_isolation_probes_blocked());
        let summary = all_blocked.format_summary();
        assert!(summary.contains("user_profile_read_blocked=true"));
        assert!(summary.contains("child_spawn_blocked=true"));
        assert!(summary.contains("win_temp_write_blocked=true"));
        assert!(summary.contains("user_profile_write_blocked=true"));
        assert!(summary.contains("parent_open_all_access_blocked=true"));

        // Đảm bảo round-trip qua protocol.rs không thay đổi định dạng wire.
        let encoded = encode_event(&MediaEvent::SelfSecurityReport(all_blocked.clone()))
            .expect("encode SelfSecurityReport");
        let decoded =
            decode_event(&encoded, &MediaLimits::default()).expect("decode SelfSecurityReport");
        assert_eq!(decoded, MediaEvent::SelfSecurityReport(all_blocked));

        // Nếu bất kỳ cờ `*_blocked` nào là `false` (tức không bị chặn), hàm tổng hợp phải trả `false`.
        let leak_read = SelfSecurityReport {
            win_temp_write_blocked: true,
            user_profile_write_blocked: true,
            user_profile_read_blocked: false,
            parent_open_all_access_blocked: true,
            child_spawn_blocked: true,
            self_integrity_rid: 0x1000,
            self_is_restricted: true,
            self_in_job: true,
            detail: String::new(),
        };
        assert!(!leak_read.all_isolation_probes_blocked());
    }

    #[test]
    fn logon_sid_format_sddl_validation_and_dual_pipe_pid_verification() {
        let logon_sid = query_current_logon_sid_string().expect("query LogonSid");
        assert!(
            logon_sid.starts_with("S-1-5-5-"),
            "expected S-1-5-5-X-Y LogonSid, got {logon_sid}"
        );
        assert!(is_valid_sddl_sid(&logon_sid));

        // Ngăn SDDL injection qua chuỗi SID không hợp lệ.
        assert!(!is_valid_sddl_sid(""));
        assert!(!is_valid_sddl_sid("WD"));
        assert!(!is_valid_sddl_sid("S-1-15-2-1)(A;;GA;;;WD"));
        assert!(!is_valid_sddl_sid("S-1-5-5-0-1;bad"));
        assert!(
            DualPipeServer::create("\\\\.\\pipe\\LOCAL\\helix-bad-sid", Some("S-1-1)(bad"))
                .is_err()
        );

        // Kiểm tra kết nối hợp lệ khớp PID và từ chối PID sai (chống pipe squatting).
        let my_pid = std::process::id();
        let ok_name = unique_local_pipe_name("p15-sec-ok");
        let ok_server = DualPipeServer::create(&ok_name, None).expect("create pipe");
        let ok_name_c = ok_name.clone();
        let ok_srv = std::thread::spawn(move || ok_server.accept().expect("accept ok"));
        let (_cw, _er) =
            connect_dual_pipe_verified(&ok_name_c, Duration::from_secs(3), Some(my_pid))
                .expect("verified connect matching PID");
        let (_sr, _sw, client_pid) = ok_srv.join().expect("join ok");
        assert_eq!(client_pid, my_pid);

        let bad_name = unique_local_pipe_name("p15-sec-badpid");
        let bad_server = DualPipeServer::create(&bad_name, None).expect("create badpid pipe");
        let bad_name_c = bad_name.clone();
        let bad_srv = std::thread::spawn(move || bad_server.accept());
        let wrong_pid = my_pid.wrapping_add(1).max(1);
        let err = connect_dual_pipe_verified(&bad_name_c, Duration::from_secs(3), Some(wrong_pid));
        assert!(err.is_err(), "expected server PID mismatch to be rejected");
        let _ = bad_srv.join();
    }
}
