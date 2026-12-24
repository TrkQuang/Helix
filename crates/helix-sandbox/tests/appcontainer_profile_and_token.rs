//! Milestone 13.2.2 & 13.2.3 verification tests for `AppContainerProfile`,
//! `AppContainerProcessSpawner`, and independent kernel token inspection.

#[cfg(windows)]
mod win_tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use helix_core::OriginGenerator;
    use helix_sandbox::{
        inspect_current_process_sandbox, AppContainerError, AppContainerProcessSpawner,
        AppContainerProfile, AppContainerProfileConfig, ContentProcessSpawnRequest, SandboxConfig,
    };
    use helix_security::RendererCapabilities;

    #[test]
    fn rejects_invalid_profile_names() {
        for bad in ["", "bad name with spaces", "bad/slash", &"a".repeat(65)] {
            let cfg = AppContainerProfileConfig {
                profile_name: bad.to_owned(),
                ..AppContainerProfileConfig::helix_renderer()
            };
            assert!(matches!(
                AppContainerProfile::ensure(cfg),
                Err(AppContainerError::InvalidProfileName(_))
            ));
        }
    }

    #[test]
    fn browser_process_is_not_in_appcontainer() {
        let insp = inspect_current_process_sandbox().expect("inspect self");
        assert!(!insp.is_app_container);
        assert!(insp.app_container_sid.is_none());
        assert!(insp.integrity_level_rid >= 0x2000);
    }

    #[test]
    fn spawns_real_appcontainer_child_and_verifies_kernel_token() {
        let profile_name = format!("Helix.Test.AppContainer.{}", std::process::id());
        let base_dir = std::env::temp_dir().join(format!("helix-ac-unit-{}", std::process::id()));
        let cfg = AppContainerProfileConfig {
            profile_name: profile_name.clone(),
            display_name: String::from("Helix AppContainer Unit Test"),
            description: String::from("Temporary disposable test profile"),
            capabilities: Vec::new(),
            scoped_temp_dir: Some(base_dir.join("temp")),
            scoped_cache_dir: Some(base_dir.join("cache")),
        };

        let profile = AppContainerProfile::ensure(cfg).expect("AppContainerProfile::ensure");
        assert!(
            profile.identity().sid_string.starts_with("S-1-15-2-"),
            "unexpected AppContainer SID: {}",
            profile.identity().sid_string
        );
        let (temp_dir, cache_dir) = profile
            .prepare_scoped_directories()
            .expect("prepare_scoped_directories");
        let scoped_temp = temp_dir.unwrap();
        let scoped_cache = cache_dir.unwrap();
        assert!(scoped_temp.is_dir());
        assert!(scoped_cache.is_dir());

        // Spawn a harmless Windows system utility (`sort.exe` blocks waiting for stdin with zero network).
        // Windows `CreateProcessW` with `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES` requires
        // `LOCALAPPDATA` in a custom environment block (otherwise fails with ERROR_ENVVAR_NOT_FOUND 203).
        let sys_dir = PathBuf::from(r"C:\Windows\System32");
        let exe = sys_dir.join("sort.exe");
        let mut gen = OriginGenerator::new();
        let origin = gen.new_opaque();
        let sb_cfg = SandboxConfig::web_renderer(RendererCapabilities::web_renderer(origin));
        let req = ContentProcessSpawnRequest {
            executable: exe,
            args: Vec::new(),
            env: vec![
                (OsString::from("SystemRoot"), OsString::from(r"C:\Windows")),
                (OsString::from("WINDIR"), OsString::from(r"C:\Windows")),
                (
                    OsString::from("LOCALAPPDATA"),
                    base_dir.clone().into_os_string(),
                ),
                (OsString::from("TEMP"), scoped_temp.clone().into_os_string()),
                (OsString::from("TMP"), scoped_temp.into_os_string()),
            ],
            working_dir: None,
            inherited_handles: Vec::new(),
            sandbox_config: sb_cfg,
        };

        let mut proc = AppContainerProcessSpawner::spawn(&profile, &req)
            .expect("AppContainerProcessSpawner::spawn");
        assert_eq!(profile.live_child_count(), 1);

        let insp = proc.inspect_sandbox().expect("inspect child token");
        assert!(insp.is_app_container, "TokenIsAppContainer must be true");
        assert_eq!(
            insp.app_container_sid.as_deref(),
            Some(profile.identity().sid_string.as_str())
        );
        assert_eq!(insp.integrity_level_rid, 0x1000, "integrity must be Low");
        assert!(
            insp.capability_sids.is_empty(),
            "zero-network renderer must have 0 capabilities, got {:?}",
            insp.capability_sids
        );
        assert!(
            insp.enabled_privilege_names
                .iter()
                .all(|p| p == "SeChangeNotifyPrivilege"),
            "unexpected enabled privileges in AppContainer token: {:?}",
            insp.enabled_privilege_names
        );
        assert!(insp.in_job_object, "child must belong to Job Object");

        // Terminate & clean up cleanly.
        proc.terminate(0);
        drop(proc);
        assert_eq!(profile.live_child_count(), 0);

        // Reuse profile by name produces identical SID.
        let reused = AppContainerProfile::ensure(AppContainerProfileConfig {
            profile_name,
            display_name: String::from("Helix AppContainer Unit Test"),
            description: String::from("Reuse check"),
            capabilities: Vec::new(),
            scoped_temp_dir: None,
            scoped_cache_dir: None,
        })
        .expect("reuse profile");
        assert_eq!(reused.identity().sid_string, profile.identity().sid_string);
        drop(reused);
        profile
            .try_delete_profile()
            .expect("delete disposable test profile");
        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn refuses_profile_deletion_while_child_alive() {
        let profile_name = format!("Helix.Test.InUse.{}", std::process::id());
        let profile = AppContainerProfile::ensure(AppContainerProfileConfig {
            profile_name: profile_name.clone(),
            display_name: String::from("Helix InUse Test"),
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
            executable: PathBuf::from(r"C:\Windows\System32\sort.exe"),
            args: Vec::new(),
            env: vec![
                (OsString::from("SystemRoot"), OsString::from(r"C:\Windows")),
                (
                    OsString::from("LOCALAPPDATA"),
                    std::env::temp_dir().into_os_string(),
                ),
            ],
            working_dir: None,
            inherited_handles: Vec::new(),
            sandbox_config: sb_cfg,
        };
        let mut child = AppContainerProcessSpawner::spawn(&profile, &req).expect("spawn");
        assert_eq!(profile.live_child_count(), 1);
        assert!(profile.try_delete_profile().is_err());

        child.terminate(0);
        drop(child);

        let cleanup = AppContainerProfile::ensure(AppContainerProfileConfig {
            profile_name,
            display_name: String::from("Helix InUse Test"),
            description: String::from("Disposable"),
            capabilities: Vec::new(),
            scoped_temp_dir: None,
            scoped_cache_dir: None,
        })
        .expect("reopen for cleanup");
        cleanup.try_delete_profile().expect("cleanup delete");
    }
}
