// Event-loop adapter for native controls.
use super::*;
use crate::chrome::{ChromeHitTarget as Hit, Command, Page};
use crate::user_data::Appearance;
use winit::event::MouseButton;

impl HelixServoWindowApp {
    pub(super) fn dimensions(&self) -> (f32, f32) {
        let scale = self.scale() as f32;
        self.window.as_ref().map_or((1280., 760.), |win| {
            let size = win.inner_size();
            (size.width as f32 / scale, size.height as f32 / scale)
        })
    }
    pub(super) fn timing(&mut self, kind: &'static str) {
        if self.timing_enabled {
            self.pending_timing = Some((kind, Instant::now()));
        }
    }
    pub(super) fn redraw(&self) {
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }
    pub(super) fn appearance(&mut self) {
        self.chrome.light = match self.profile.settings.theme {
            Appearance::Light => true,
            Appearance::Dark => false,
            Appearance::System => self.system_light,
        };
        self.chrome.show_bookmarks_bar = self.profile.settings.bookmarks_bar;
        self.chrome.recompute_height();
        self.chrome.shelf = self
            .profile
            .bookmarks
            .list()
            .iter()
            .rev()
            .take(32)
            .map(|b| {
                (
                    if b.title.is_empty() {
                        b.url.clone()
                    } else {
                        b.title.clone()
                    },
                    b.url.clone(),
                )
            })
            .collect();
    }
    pub(super) fn reset_focus(&mut self) {
        self.chrome.dismiss_suggestions();
        self.chrome.close_shields_panel();
        self.chrome.overlay = ActiveOverlay::None;
        self.chrome.address_focused = false;
        self.chrome.address_selected_all = false;
        self.chrome.settings_input_focused = false;
        self.chrome.settings_preedit = None;
        self.chrome.settings_preedit_cursor = None;
        self.chrome.keyboard_focus = None;
        self.chrome.focus_zone = crate::chrome::FocusZone::WebContent;
        self.chrome.tooltip = false;
        self.chrome.hovered = None;
        self.focus = FocusTarget::WebContent;
        if let Some(sh) = &self.shell {
            sh.set_content_focused(true);
            sh.tabs.sync_chrome(&mut self.chrome);
        }
        self.redraw();
    }
    pub(super) fn show_page(&mut self, page: Page) {
        if self.chrome.find_bar_open {
            self.chrome.close_find_bar();
            self.sync_resize();
        }
        self.timing("menu");
        self.reset_focus();
        self.focus = FocusTarget::BrowserChrome;
        self.chrome.overlay = ActiveOverlay::MainMenu;
        self.sync_profiles_and_vault_views();
        if let Some(sh) = &self.shell {
            sh.set_content_focused(false);
            self.chrome.panel.build_with_views(
                page,
                &self.profile,
                &self.chrome.tabs,
                self.chrome.active_tab,
                sh.tabs.closed_tab_count() > 0,
                &self.chrome.profiles_view,
                &self.chrome.vault_view,
                &self.chrome.settings_input_target,
                &self.chrome.settings_input_text,
                self.chrome.settings_preedit.as_deref(),
            );
        }
        self.sync_a11y_tree_and_notify(EVENT_OBJECT_STATECHANGE, 0);
    }
    pub(super) fn command(&mut self, ev: &ActiveEventLoop, cmd: Command) {
        use Command::*;
        if let Open(page) = cmd {
            self.show_page(page);
            return;
        }
        let previous = self.chrome.panel.page;
        self.reset_focus();
        let Some(sh) = &mut self.shell else { return };
        match cmd {
            Dismiss | Open(_) => {}
            Shortcut(key) => self.apply_shortcut(ev, key),
            Visit(url) => self.apply_chrome_action(ev, ChromeAction::NavigateUrl(url)),
            Window(private) => {
                // A second process uses a separate profile so its session file cannot
                // overwrite the original window's state on shutdown.
                if let Ok(exe) = std::env::current_exe() {
                    let mut child = std::process::Command::new(exe);
                    child.arg("--new-window");
                    if private {
                        child.arg("--private");
                    } else {
                        let name = format!(
                            "Window-{}-{}",
                            std::process::id(),
                            self.launch_start.elapsed().as_nanos()
                        );
                        child
                            .arg("--user-data-dir")
                            .arg(self.profile.profile_dir.join(name));
                    }
                    if let Err(e) = child.spawn() {
                        if self.config.verbose || std::env::var_os("HELIX_LOG").is_some() {
                            eprintln!("Window launch failed: {e}");
                        }
                        self.chrome.status_message = Some(format!("Window launch failed: {e}"));
                    }
                }
            }
            Pin(id) | Duplicate(id) | Close(id) | CloseOthers(id) | CloseRight(id) => {
                let Some(i) = self.chrome.tabs.iter().position(|t| t.id == id) else {
                    return;
                };
                let tab = crate::ServoTabId(id);
                match cmd {
                    Pin(_) => {
                        sh.tabs.toggle_pin(tab);
                    }
                    Duplicate(_) => {
                        let _ = sh.open_tab(&self.chrome.tabs[i].url, true);
                    }
                    Close(_) => {
                        if sh.close_tab(tab).is_none() {
                            let _ = sh.open_tab(NEW_TAB_URL, true);
                        }
                    }
                    _ => {
                        sh.select_tab(tab, true);
                        for (j, t) in self.chrome.tabs.iter().enumerate().rev() {
                            if !t.pinned && j != i && (j > i || matches!(cmd, CloseOthers(_))) {
                                sh.close_tab(crate::ServoTabId(t.id));
                            }
                        }
                    }
                }
                sh.tabs.sync_chrome(&mut self.chrome);
                sh.set_active_zoom(self.profile.settings.zoom_factor());
                self.last_rgba = None;
                self.shields_dirty = true;
            }
            ForgetHistory => {
                self.profile.history.clear();
                let _ = self.profile.save_history();
                self.show_page(Page::History);
            }
            ClearDownloads => {
                let _ = self.downloads.clear_completed();
                self.downloads.sync_to_store(&mut self.profile.downloads);
                let _ = self.downloads.save_to_profile_dir();
                let _ = self.profile.save_downloads();
                self.show_page(Page::Downloads);
            }
            DownloadStart(url) => {
                match self.downloads.start(&url) {
                    Ok(id) => {
                        self.chrome.status_message = Some(format!("Downloading (#{id})"));
                    }
                    Err(err) => {
                        self.chrome.status_message = Some(format!("Download blocked: {err}"));
                    }
                }
                self.downloads.sync_to_store(&mut self.profile.downloads);
                self.show_page(Page::Downloads);
            }
            DownloadPause(id) => {
                let _ = self.downloads.pause(id);
                self.downloads.sync_to_store(&mut self.profile.downloads);
                self.show_page(Page::Downloads);
            }
            DownloadResume(id) => {
                let _ = self.downloads.resume(id);
                self.downloads.sync_to_store(&mut self.profile.downloads);
                self.show_page(Page::Downloads);
            }
            DownloadCancel(id) => {
                let _ = self.downloads.cancel(id);
                self.downloads.sync_to_store(&mut self.profile.downloads);
                self.show_page(Page::Downloads);
            }
            DownloadRetry(id) => {
                let _ = self.downloads.retry(id);
                self.downloads.sync_to_store(&mut self.profile.downloads);
                self.show_page(Page::Downloads);
            }
            DownloadOpen(id) => {
                if let Err(err) = self.downloads.open_file(id) {
                    self.chrome.status_message = Some(format!("Open failed: {err}"));
                }
            }
            DownloadReveal(id) => {
                if let Err(err) = self.downloads.reveal_in_explorer(id) {
                    self.chrome.status_message = Some(format!("Reveal failed: {err}"));
                }
            }
            ImportBookmarksHtml => {
                let filters = vec![
                    (String::from("HTML Bookmarks"), String::from("*.html;*.htm")),
                    (String::from("All files"), String::from("*.*")),
                ];
                if let Some(paths) =
                    helix_sandbox::open_file_picker_dialog("Import Bookmarks HTML", &filters, false)
                {
                    if let Some(path) = paths.first() {
                        match std::fs::read_to_string(path) {
                            Ok(html) => {
                                let rep = crate::chrome::bookmarks_html::import_bookmarks_html(
                                    &mut self.profile.bookmarks,
                                    &html,
                                );
                                let _ = self.profile.save_bookmarks();
                                self.appearance();
                                self.chrome.bookmarks_count = self.profile.bookmarks.len();
                                self.chrome.status_message = Some(format!(
                                    "Imported {} bookmark(s) ({} skipped, {} rejected)",
                                    rep.imported, rep.duplicates_skipped, rep.rejected
                                ));
                            }
                            Err(err) => {
                                self.chrome.status_message = Some(format!("Import failed: {err}"));
                            }
                        }
                    }
                }
            }
            ExportBookmarksHtml => {
                let html =
                    crate::chrome::bookmarks_html::export_bookmarks_html(&self.profile.bookmarks);
                let out_path = self
                    .profile
                    .settings
                    .download_dir
                    .join("helix-bookmarks-export.html");
                match crate::user_data::atomic_write_text(&out_path, &html) {
                    Ok(()) => {
                        self.chrome.status_message =
                            Some(format!("Exported to {}", out_path.display()));
                    }
                    Err(err) => {
                        self.chrome.status_message = Some(format!("Export failed: {err}"));
                    }
                }
            }
            Reclaim => sh.reclaim_memory(),
            ToggleHttpsOnly => {
                let s = sh.shields();
                let next = !s.config().https_only_enabled;
                let _ = s.set_https_only_enabled(next);
                self.chrome.status_message = Some(format!(
                    "HTTPS-Only {}",
                    if next { "enabled" } else { "disabled" }
                ));
            }
            Toggle3pCookies => {
                let s = sh.shields();
                let next = !s.config().block_third_party_cookies;
                let _ = s.set_block_third_party_cookies(next);
                sh.sync_network_privacy_flags();
                self.chrome.status_message = Some(format!(
                    "Block 3P cookies {}",
                    if next { "enabled" } else { "disabled" }
                ));
            }
            ToggleReferrerTrim => {
                let s = sh.shields();
                let next = !s.config().trim_cross_origin_referrer;
                let _ = s.set_trim_cross_origin_referrer(next);
                sh.sync_network_privacy_flags();
                self.chrome.status_message = Some(format!(
                    "Referrer trimming {}",
                    if next { "enabled" } else { "disabled" }
                ));
            }
            ToggleStripTracking => {
                let s = sh.shields();
                let next = !s.config().strip_tracking_params;
                let _ = s.set_strip_tracking_params(next);
                self.chrome.status_message = Some(format!(
                    "Tracking-param stripping {}",
                    if next { "enabled" } else { "disabled" }
                ));
            }
            ToggleAbpvn => {
                let s = sh.shields();
                let next = !s.config().abpvn_enabled;
                let _ = s.set_abpvn_enabled(next);
                self.shields_dirty = true;
                self.chrome.status_message = Some(format!(
                    "ABPVN Vietnamese list {}",
                    if next { "enabled" } else { "disabled" }
                ));
            }
            ToggleMemorySaver => {
                self.profile.settings.memory_saver_enabled =
                    !self.profile.settings.memory_saver_enabled;
                let _ = self.profile.save_settings();
                self.chrome.status_message = Some(format!(
                    "Memory Saver {}",
                    if self.profile.settings.memory_saver_enabled {
                        "enabled"
                    } else {
                        "disabled"
                    }
                ));
            }
            ClearAllData => {
                self.profile.history.clear();
                let _ = self.profile.save_history();
                let _ = self.downloads.clear_completed();
                self.downloads.sync_to_store(&mut self.profile.downloads);
                let _ = self.profile.save_downloads();
                sh.clear_browsing_cache();
                self.chrome.status_message =
                    Some(String::from("Cleared history, downloads list, and cache"));
            }
            ToggleSidebar => {
                self.chrome.sidebar.toggle();
                self.chrome.sidebar.sync_from_profile(&self.profile);
                self.redraw();
            }
            ProfileCreate => {
                if let Some(ref mut reg) = self.profile_registry {
                    let next_num = reg.list().len() + 1;
                    let id = format!("profile-{next_num}");
                    let name = format!("Profile {next_num}");
                    let accents = ProfileAccent::all();
                    let accent = accents[(next_num - 1) % accents.len()];
                    let avatar = next_num.to_string();
                    match reg.create_profile(&id, &name, accent, &avatar) {
                        Ok(_) => {
                            self.chrome.status_message = Some(format!("Created profile '{name}'"));
                        }
                        Err(err) => {
                            self.chrome.status_message =
                                Some(format!("Profile create failed: {err}"));
                        }
                    }
                }
                self.show_page(Page::Profile);
            }
            ProfileOpenWindow(id) => {
                if validate_profile_id(&id).is_ok() {
                    if let Ok(exe) = std::env::current_exe() {
                        let mut child = std::process::Command::new(exe);
                        child.arg("--new-window").arg("--profile").arg(&id);
                        if let Some(ref dir) = self.config.user_data_dir {
                            child.arg("--user-data-dir").arg(dir);
                        }
                        if let Err(err) = child.spawn() {
                            self.chrome.status_message =
                                Some(format!("Open profile failed: {err}"));
                        }
                    }
                }
            }
            ProfileRenameStart(id) => {
                let current_name = self
                    .profile_registry
                    .as_ref()
                    .and_then(|r| r.get(&id))
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                self.chrome.settings_input_target =
                    crate::chrome::settings_panel::SettingsInputTarget::ProfileRename(id);
                self.chrome.settings_input_text = current_name;
                self.chrome.settings_input_focused = true;
                self.chrome.settings_preedit = None;
                self.show_page(Page::Profile);
                self.sync_ime_focus();
            }
            ProfileCycleAccent(id) => {
                if let Some(ref mut reg) = self.profile_registry {
                    if let Some(cur) = reg.get(&id).map(|p| p.accent) {
                        let all = ProfileAccent::all();
                        let idx = all.iter().position(|&a| a == cur).unwrap_or(0);
                        let next = all[(idx + 1) % all.len()];
                        let _ = reg.set_accent(&id, next);
                    }
                }
                self.show_page(Page::Profile);
            }
            ProfileDelete(id) => {
                if let Some(ref mut reg) = self.profile_registry {
                    match reg.delete_profile(&id) {
                        Ok(()) => {
                            self.chrome.status_message = Some(format!("Deleted profile '{id}'"));
                        }
                        Err(err) => {
                            self.chrome.status_message =
                                Some(format!("Delete profile failed: {err}"));
                        }
                    }
                }
                self.show_page(Page::Profile);
            }
            OpenGuestWindow => {
                if let Ok(exe) = std::env::current_exe() {
                    if let Err(err) = std::process::Command::new(exe).arg("--guest").spawn() {
                        self.chrome.status_message =
                            Some(format!("Guest window failed: {err}"));
                    }
                }
            }
            TogglePasswordManager => {
                if !self.vault.is_private_or_guest() {
                    let next = !self.profile.settings.password_manager_enabled;
                    self.profile.settings.password_manager_enabled = next;
                    self.config.password_manager_enabled = next;
                    let _ = self.profile.save_settings();
                    self.chrome.status_message = Some(format!(
                        "Password Vault {}",
                        if next { "enabled" } else { "disabled" }
                    ));
                }
                self.show_page(Page::Passwords);
            }
            VaultSearchStart => {
                self.chrome.settings_input_target =
                    crate::chrome::settings_panel::SettingsInputTarget::VaultSearch;
                self.chrome.settings_input_text = self.vault_search_query.clone();
                self.chrome.settings_input_focused = true;
                self.chrome.settings_preedit = None;
                self.show_page(Page::Passwords);
                self.sync_ime_focus();
            }
            VaultSearchClear => {
                self.vault_search_query.clear();
                self.chrome.settings_input_text.clear();
                self.chrome.settings_input_target =
                    crate::chrome::settings_panel::SettingsInputTarget::None;
                self.chrome.settings_input_focused = false;
                self.show_page(Page::Passwords);
                self.sync_ime_focus();
            }
            VaultReveal(id) => {
                if self.vault_revealed_id == Some(id) {
                    self.vault_revealed_id = None;
                } else if self.vault.reveal_password(id, true).is_ok() {
                    self.vault_revealed_id = Some(id);
                }
                self.show_page(Page::Passwords);
            }
            VaultDelete(id) => {
                if self.vault_revealed_id == Some(id) {
                    self.vault_revealed_id = None;
                }
                match self.vault.delete(id) {
                    Ok(true) => {
                        self.chrome.status_message = Some(String::from("Deleted saved login"));
                    }
                    Ok(false) => {}
                    Err(err) => {
                        self.chrome.status_message = Some(format!("Vault delete failed: {err}"));
                    }
                }
                self.show_page(Page::Passwords);
            }
            VaultExportCsvAsk => {
                self.vault_export_warning_pending = true;
                self.chrome.status_message = Some(CSV_EXPORT_SECURITY_WARNING.to_owned());
                self.show_page(Page::Passwords);
            }
            VaultExportCsvCancel => {
                self.vault_export_warning_pending = false;
                self.show_page(Page::Passwords);
            }
            VaultExportCsvConfirm => {
                if !self.vault_export_warning_pending {
                    self.chrome.status_message =
                        Some(String::from("CSV export requires warning confirmation"));
                    self.show_page(Page::Passwords);
                    return;
                }
                self.vault_export_warning_pending = false;
                match self.vault.export_csv(true) {
                    Ok(csv) => {
                        let filters = vec![
                            (String::from("CSV Passwords"), String::from("*.csv")),
                            (String::from("All files"), String::from("*.*")),
                        ];
                        if let Some(out_path) = helix_sandbox::save_file_dialog(
                            "Export Passwords CSV (Unencrypted)",
                            "helix-passwords-export.csv",
                            Some("csv"),
                            &filters,
                        ) {
                            let is_symlink = std::fs::symlink_metadata(&out_path)
                                .is_ok_and(|m| m.file_type().is_symlink());
                            if is_symlink {
                                self.chrome.status_message = Some(String::from(
                                    "CSV export blocked: refusing to overwrite symlink",
                                ));
                            } else {
                                match crate::user_data::atomic_write_text(&out_path, &csv) {
                                    Ok(()) => {
                                        self.chrome.status_message = Some(format!(
                                            "Exported plaintext CSV to {}",
                                            out_path.display()
                                        ));
                                    }
                                    Err(err) => {
                                        self.chrome.status_message =
                                            Some(format!("CSV export write failed: {err}"));
                                    }
                                }
                            }
                        } else {
                            self.chrome.status_message =
                                Some(String::from("CSV export cancelled"));
                        }
                    }
                    Err(err) => {
                        self.chrome.status_message = Some(format!("CSV export failed: {err}"));
                    }
                }
                self.show_page(Page::Passwords);
            }
            VaultImportCsv => {
                let filters = vec![
                    (String::from("CSV Passwords"), String::from("*.csv")),
                    (String::from("All files"), String::from("*.*")),
                ];
                if let Some(paths) =
                    helix_sandbox::open_file_picker_dialog("Import Passwords CSV", &filters, false)
                {
                    if let Some(path) = paths.first() {
                        let max_bytes = crate::user_data::MAX_STORE_FILE_BYTES;
                        let read_res = (|| -> Result<String, String> {
                            use std::io::Read as _;
                            let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
                            let limit = u64::try_from(max_bytes)
                                .unwrap_or(u64::MAX)
                                .saturating_add(1);
                            let mut buf = Vec::new();
                            f.take(limit)
                                .read_to_end(&mut buf)
                                .map_err(|e| e.to_string())?;
                            if buf.len() > max_bytes {
                                return Err(format!(
                                    "CSV file exceeds {max_bytes} byte limit"
                                ));
                            }
                            String::from_utf8(buf).map_err(|e| e.to_string())
                        })();
                        match read_res {
                            Ok(csv) => match self.vault.import_csv(&csv) {
                                Ok(rep) => {
                                    self.chrome.status_message = Some(format!(
                                        "Imported {} login(s) ({} updated, {} skipped, {} over limit)",
                                        rep.imported, rep.updated, rep.skipped, rep.skipped_limit
                                    ));
                                }
                                Err(err) => {
                                    self.chrome.status_message =
                                        Some(format!("CSV import failed: {err}"));
                                }
                            },
                            Err(err) => {
                                self.chrome.status_message =
                                    Some(format!("CSV read failed: {err}"));
                            }
                        }
                    }
                }
                self.show_page(Page::Passwords);
            }
            VaultPromptSave => {
                match self.vault.prompt_save() {
                    Ok(Some(_)) => {
                        self.chrome.status_message = Some(String::from("Saved login to vault"));
                    }
                    Ok(None) => {}
                    Err(err) => {
                        self.chrome.status_message = Some(format!("Vault save failed: {err}"));
                    }
                }
                self.show_page(Page::Passwords);
            }
            VaultPromptNever => {
                match self.vault.prompt_never_for_origin() {
                    Ok(Some(origin)) => {
                        self.chrome.status_message =
                            Some(format!("Never save passwords for {origin}"));
                    }
                    Ok(None) => {}
                    Err(err) => {
                        self.chrome.status_message = Some(format!("Vault update failed: {err}"));
                    }
                }
                self.show_page(Page::Passwords);
            }
            VaultPromptDismiss => {
                self.vault.prompt_dismiss();
                self.show_page(Page::Passwords);
            }
            VaultRemoveNever(origin) => {
                let _ = self.vault.remove_never_origin(&origin);
                self.show_page(Page::Passwords);
            }
            SetDefaultBrowser => {
                self.trigger_set_default_browser();
                self.show_page(previous);
            }
            ToggleCheckUpdatesOptIn => {
                self.trigger_toggle_check_updates();
                self.show_page(previous);
            }
            CheckUpdatesNow => {
                self.trigger_check_updates_now();
                self.show_page(previous);
            }
            ExportDiagnosticsBundle => {
                self.trigger_export_diagnostics_bundle();
            }
            OpenInternalPage(url) => {
                self.open_internal_page_in_active_tab(&url);
            }
            _ => {
                let settings = &mut self.profile.settings;
                match cmd {
                    SetTheme(choice) => settings.theme = choice,
                    Search(engine) => settings.search_engine = engine,
                    Restore => settings.restore_session = !settings.restore_session,
                    Home(current) => {
                        let url = &self.chrome.active_url;
                        if current && !crate::user_data::valid_homepage(url) {
                            return;
                        }
                        settings.homepage = if current {
                            url.clone()
                        } else {
                            NEW_TAB_URL.into()
                        };
                        settings.restore_session = false;
                    }
                    _ => return,
                }
                self.appearance();
                self.show_page(previous);
                if let Err(err) = self.profile.save_settings() {
                    if self.config.verbose || std::env::var_os("HELIX_LOG").is_some() {
                        eprintln!("Settings write failed: {err}");
                    }
                    self.chrome.status_message = Some(format!("Settings save failed: {err}"));
                }
            }
        }
    }
    pub(super) fn chrome_key(
        &mut self,
        ev: &ActiveEventLoop,
        key: &KeyCode,
        logical: &Key,
        mods: Modifiers,
    ) -> bool {
        let (w, h) = self.dimensions();
        if mods.ctrl && !mods.alt {
            if let KeyCode::Character(s) = key {
                match s.to_ascii_lowercase().as_str() {
                    "h" => self.show_page(Page::History),
                    "j" => self.show_page(Page::Downloads),
                    "o" if mods.shift => self.show_page(Page::Bookmarks),
                    "n" => self.command(ev, Command::Window(mods.shift)),
                    "u" => self.dispatch_context_menu_cmd(
                        ev,
                        crate::chrome::context_menu::ContextMenuCmd::ViewSource,
                    ),
                    "s" => self.dispatch_context_menu_cmd(
                        ev,
                        crate::chrome::context_menu::ContextMenuCmd::SavePage,
                    ),
                    "e" if mods.shift => {
                        self.chrome.sidebar.toggle();
                        self.chrome.sidebar.sync_from_profile(&self.profile);
                        self.redraw();
                    }
                    "," => self.show_page(Page::Settings),
                    _ => return false,
                }
                return true;
            }
        }
        if mods.ctrl && mods.shift && matches!(key, KeyCode::Delete) {
            self.show_page(Page::ClearHistory);
            return true;
        }
        if matches!(logical, Key::Named(NamedKey::F10)) {
            if self.chrome.overlay == ActiveOverlay::MainMenu {
                self.reset_focus()
            } else {
                self.show_page(Page::Menu)
            }
            return true;
        }
        if matches!(logical, Key::Named(NamedKey::F6)) {
            let forward = !mods.shift;
            let next_zone = self
                .chrome
                .cycle_focus_zone(forward, self.devtools.open, w, h);
            match next_zone {
                crate::chrome::FocusZone::WebContent => {
                    self.focus = FocusTarget::WebContent;
                    self.devtools.focused_input = DevToolsInputFocus::None;
                    if let Some(sh) = &self.shell {
                        sh.set_content_focused(true);
                    }
                }
                crate::chrome::FocusZone::DevTools => {
                    self.focus = FocusTarget::BrowserChrome;
                    self.devtools.focused_input = DevToolsInputFocus::Console;
                    if let Some(sh) = &self.shell {
                        sh.set_content_focused(false);
                    }
                }
                _ => {
                    self.focus = FocusTarget::BrowserChrome;
                    self.devtools.focused_input = DevToolsInputFocus::None;
                    if let Some(sh) = &self.shell {
                        sh.set_content_focused(false);
                    }
                }
            }
            self.sync_ime_focus();
            self.sync_a11y_tree_and_notify(EVENT_OBJECT_FOCUS, 0);
            self.redraw();
            return true;
        }
        if self.chrome.overlay == ActiveOverlay::MainMenu
            && self.chrome.settings_input_focused
            && !mods.ctrl
            && !mods.alt
        {
            match key {
                KeyCode::Escape => {
                    self.chrome.settings_input_focused = false;
                    self.chrome.settings_input_target =
                        crate::chrome::settings_panel::SettingsInputTarget::None;
                    self.chrome.settings_preedit = None;
                    self.chrome.settings_preedit_cursor = None;
                    self.rebuild_open_panel();
                    self.sync_ime_focus();
                    self.redraw();
                    return true;
                }
                KeyCode::Enter => {
                    match self.chrome.settings_input_target.clone() {
                        crate::chrome::settings_panel::SettingsInputTarget::ProfileRename(id) => {
                            let new_name = self.chrome.settings_input_text.trim().to_owned();
                            if !new_name.is_empty() {
                                if let Some(ref mut reg) = self.profile_registry {
                                    let _ = reg.rename_profile(&id, &new_name);
                                }
                            }
                            self.chrome.settings_input_target =
                                crate::chrome::settings_panel::SettingsInputTarget::None;
                            self.chrome.settings_input_focused = false;
                        }
                        crate::chrome::settings_panel::SettingsInputTarget::VaultSearch => {
                            self.vault_search_query
                                .clone_from(&self.chrome.settings_input_text);
                        }
                        crate::chrome::settings_panel::SettingsInputTarget::None => {}
                    }
                    self.chrome.settings_preedit = None;
                    self.chrome.settings_preedit_cursor = None;
                    self.rebuild_open_panel();
                    self.sync_ime_focus();
                    self.redraw();
                    return true;
                }
                KeyCode::Backspace => {
                    self.chrome.settings_input_text.pop();
                    if matches!(
                        self.chrome.settings_input_target,
                        crate::chrome::settings_panel::SettingsInputTarget::VaultSearch
                    ) {
                        self.vault_search_query
                            .clone_from(&self.chrome.settings_input_text);
                    }
                    self.rebuild_open_panel();
                    self.redraw();
                    return true;
                }
                KeyCode::Space => {
                    if self.chrome.settings_input_text.chars().count() < 128 {
                        self.chrome.settings_input_text.push(' ');
                        if matches!(
                            self.chrome.settings_input_target,
                            crate::chrome::settings_panel::SettingsInputTarget::VaultSearch
                        ) {
                            self.vault_search_query
                                .clone_from(&self.chrome.settings_input_text);
                        }
                        self.rebuild_open_panel();
                        self.redraw();
                    }
                    return true;
                }
                KeyCode::Character(s) => {
                    let clean = crate::ime::normalize_input_text(s);
                    if !clean.is_empty()
                        && self.chrome.settings_input_text.chars().count() + clean.chars().count()
                            <= 128
                    {
                        self.chrome.settings_input_text.push_str(&clean);
                        if matches!(
                            self.chrome.settings_input_target,
                            crate::chrome::settings_panel::SettingsInputTarget::VaultSearch
                        ) {
                            self.vault_search_query
                                .clone_from(&self.chrome.settings_input_text);
                        }
                        self.rebuild_open_panel();
                        self.redraw();
                    }
                    return true;
                }
                _ => {}
            }
        }
        if self.chrome.overlay == ActiveOverlay::MainMenu {
            match key {
                KeyCode::Escape => self.reset_focus(),
                KeyCode::ArrowLeft => {
                    if let Some(page) = self.chrome.panel.back() {
                        self.show_page(page)
                    } else {
                        self.reset_focus()
                    }
                }
                KeyCode::Enter | KeyCode::Space | KeyCode::ArrowRight => {
                    if let Some(act) = self.chrome.panel.selected() {
                        self.apply_chrome_action(ev, act);
                    }
                }
                KeyCode::ArrowDown | KeyCode::ArrowUp | KeyCode::Tab => {
                    self.chrome.hovered = None;
                    self.chrome
                        .panel
                        .step_focus(!mods.shift && *key != KeyCode::ArrowUp, w, h);
                }
                _ => {}
            }
            self.redraw();
            return true;
        }
        if *key == KeyCode::Tab
            && !mods.ctrl
            && !mods.alt
            && (self.focus == FocusTarget::BrowserChrome || self.chrome.is_new_tab)
        {
            self.chrome.move_focus_in_zone(!mods.shift, w, h);
            self.focus = FocusTarget::BrowserChrome;
            self.redraw();
            return true;
        }
        if self.chrome.keyboard_focus.is_some() && matches!(key, KeyCode::Enter | KeyCode::Space) {
            if let Some(act) = self.chrome.activate_focus(w, h) {
                self.apply_chrome_action(ev, act);
            }
            return true;
        }
        if *key == KeyCode::Escape && self.chrome.keyboard_focus.is_some() {
            self.reset_focus();
            return true;
        }
        if matches!(key, KeyCode::Enter)
            && self.chrome.find_bar_open
            && !self.chrome.address_focused
        {
            self.find_index = self.find_index.wrapping_add(1);
            self.start_find();
            return true;
        }
        if self.chrome.is_new_tab
            && !self.chrome.address_focused
            && !self.chrome.find_bar_open
            && self.chrome.overlay == ActiveOverlay::None
            && !mods.ctrl
            && !mods.alt
            && matches!(key, KeyCode::Character(_))
        {
            self.chrome.focus_address_bar();
        }
        if self.chrome.address_focused {
            self.timing("address");
        }
        false
    }
    pub(super) fn start_find(&mut self) {
        self.find_rx = self
            .shell
            .as_ref()
            .and_then(|sh| sh.find_text(&self.chrome.find_query, self.find_index));
        self.chrome.find_status = if self.find_rx.is_some() {
            "Searching…"
        } else {
            "No page"
        }
        .into();
        self.redraw();
    }
    pub(super) fn chrome_click(&mut self, ev: &ActiveEventLoop, button: MouseButton) {
        let (w, h) = self.dimensions();
        let (x, y) = (
            (self.cursor_phys.0 / self.scale()) as f32,
            (self.cursor_phys.1 / self.scale()) as f32,
        );
        let hit = self.chrome.hit_test(w, h, x, y);
        self.chrome.tooltip = false;
        self.hover_start = Instant::now();
        if let Some(Hit::Tab(i) | Hit::TabClose(i)) = hit {
            if button == MouseButton::Right {
                let tab_info = &self.chrome.tabs[i];
                let can_reopen = self
                    .shell
                    .as_ref()
                    .is_some_and(|s| s.tabs.closed_tab_count() > 0);
                let kind = crate::chrome::context_menu::ContextMenuKind::Tab {
                    tab_index: i,
                    pinned: tab_info.pinned,
                    muted: false,
                    has_other_tabs: self.chrome.tabs.len() > 1,
                    has_right_tabs: i + 1 < self.chrome.tabs.len(),
                    can_reopen_closed: can_reopen,
                    in_group: false,
                };
                self.chrome.context_menu.open_menu(
                    kind,
                    x,
                    y,
                    self.profile.settings.search_engine.label(),
                );
                self.redraw();
                return;
            }
            if button == MouseButton::Middle {
                self.apply_chrome_action(ev, ChromeAction::CloseTab(i));
                return;
            }
        }
        if hit == Some(Hit::AddressBar) && button == MouseButton::Right {
            self.chrome.focus_address_bar();
            let has_clip = crate::engine::read_clipboard_text().is_some_and(|s| !s.is_empty());
            let kind = crate::chrome::context_menu::ContextMenuKind::AddressBar {
                has_text: !self.chrome.address_text.is_empty(),
                has_clipboard: has_clip,
            };
            self.chrome.context_menu.open_menu(
                kind,
                x,
                y,
                self.profile.settings.search_engine.label(),
            );
            self.redraw();
            return;
        }
        if button != MouseButton::Left {
            return;
        }
        if self.chrome.find_bar_open && y < DEFAULT_CHROME_HEIGHT {
            self.chrome.close_find_bar();
            self.sync_resize();
        }
        self.chrome.pressed = hit;
        self.press_x = x;
        self.focus = FocusTarget::BrowserChrome;
        if let Some(sh) = &self.shell {
            sh.set_content_focused(false);
        }
        let before = self.chrome.overlay;
        if let Some(act) = self.chrome.handle_click(w, h, x, y) {
            let bookmark = act == ChromeAction::ToggleBookmark;
            if matches!(act, ChromeAction::SelectTab(_)) {
                self.timing("switch");
            }
            if matches!(act, ChromeAction::FindQueryChanged(_)) {
                self.find_index = self.find_index.wrapping_add(1);
                self.start_find();
                return;
            }
            self.apply_chrome_action(ev, act);
            if bookmark && !self.chrome.is_new_tab {
                self.show_page(Page::Bookmark);
            }
        }
        if self.chrome.overlay == ActiveOverlay::None && !self.chrome.address_focused {
            if before != ActiveOverlay::None {
                self.reset_focus();
            } else {
                self.focus = FocusTarget::WebContent;
                if let Some(sh) = &self.shell {
                    sh.set_content_focused(true);
                }
            }
        }
        self.redraw();
    }
    pub(super) fn drag(&mut self, x: f32, hit: Option<Hit>, w: f32) {
        if (self.press_x - x).abs() < 4. {
            return;
        }
        match (self.chrome.pressed, hit) {
            (Some(Hit::AddressBar), _) if self.chrome.address_focused => {
                self.chrome.drag_address(w, x);
                self.redraw();
            }
            (Some(Hit::Tab(from)), Some(Hit::Tab(to) | Hit::TabClose(to))) if from != to => {
                if let Some(sh) = &mut self.shell {
                    if sh.tabs.reorder_tab(from, to) {
                        sh.tabs.sync_chrome(&mut self.chrome);
                        self.chrome.pressed = Some(Hit::Tab(self.chrome.active_tab));
                        self.press_x = x;
                        self.redraw();
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn open_internal_page_in_active_tab(&mut self, url: &str) {
        let Some(kind) = crate::diagnostics_page::InternalPageKind::from_url(url) else {
            return;
        };
        if let Some(ref mut shell) = self.shell {
            if let Some(id) = shell.tabs.active_tab_id() {
                if let Some(tab) = shell.tabs.get_mut(id) {
                    self.crashed_tabs.remove(&tab.id.0);
                    tab.nav.url = String::from(kind.url());
                    tab.nav.title = String::from(kind.title());
                    tab.nav.is_internal_page = true;
                }
            }
            shell.tabs.sync_chrome(&mut self.chrome);
            shell.set_content_focused(false);
        }
        self.chrome.active_url = String::from(kind.url());
        self.chrome.address_text = String::from(kind.url());
        self.chrome.active_title = String::from(kind.title());
        self.focus = FocusTarget::BrowserChrome;
        self.sync_internal_and_crash_view();
        self.redraw();
    }

    pub(super) fn sync_internal_and_crash_view(&mut self) {
        let active_id = self
            .shell
            .as_ref()
            .and_then(|s| s.tabs.active_tab_id())
            .map(|id| id.0);
        self.chrome.tab_crash = active_id.and_then(|id| self.crashed_tabs.get(&id).cloned());
        self.chrome.active_tab_crashed = self.chrome.tab_crash.is_some();
        let kind = crate::diagnostics_page::InternalPageKind::from_url(&self.chrome.active_url);
        self.chrome.internal_page = match kind {
            Some(
                k @ (crate::diagnostics_page::InternalPageKind::About
                | crate::diagnostics_page::InternalPageKind::Diagnostics),
            ) => Some(k),
            _ => None,
        };
        self.chrome.about_info = crate::diagnostics_page::AboutPageInfo {
            gpu_adapter: self.gpu_adapter_name.clone(),
            wmf_hw_decode_status: self.wmf_hw_decode_label.clone(),
            default_browser_registered: self.default_browser_registered,
            check_updates_opt_in: self.profile.settings.check_updates_opt_in,
            update_status: self.update_status_text.clone(),
            ..crate::diagnostics_page::AboutPageInfo::default()
        };
        if matches!(
            self.chrome.internal_page,
            Some(crate::diagnostics_page::InternalPageKind::Diagnostics)
        ) {
            self.chrome.diagnostics_snapshot = self.collect_diagnostics_snapshot();
        }
    }

    pub(super) fn collect_diagnostics_snapshot(
        &self,
    ) -> crate::diagnostics_page::DiagnosticsSnapshot {
        let root_pid = helix_sandbox::current_pid();
        let mut processes = Vec::new();
        if let Some(m) = helix_sandbox::query_process_memory_detailed(root_pid) {
            processes.push(crate::diagnostics_page::ProcessMemEntry {
                pid: root_pid,
                role: String::from("browser"),
                private_bytes: m.private_bytes,
                working_set_bytes: m.working_set_bytes,
            });
        }
        for cpid in helix_sandbox::enumerate_child_pids(root_pid) {
            if let Some(m) = helix_sandbox::query_process_memory_detailed(cpid) {
                processes.push(crate::diagnostics_page::ProcessMemEntry {
                    pid: cpid,
                    role: String::from("child"),
                    private_bytes: m.private_bytes,
                    working_set_bytes: m.working_set_bytes,
                });
            }
        }
        let open_tab_urls = self
            .shell
            .as_ref()
            .map(|s| {
                s.tabs
                    .tabs()
                    .iter()
                    .map(|t| t.nav.url.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        crate::diagnostics_page::DiagnosticsSnapshot {
            helix_version: String::from(crate::diagnostics_page::HELIX_VERSION_LABEL),
            servo_version: String::from(crate::diagnostics_page::SERVO_VERSION_LABEL),
            os_arch: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            render_backend: String::from(self.config.rendering_mode.label()),
            gpu_adapter: self.gpu_adapter_name.clone(),
            wmf_hw_decode_status: self.wmf_hw_decode_label.clone(),
            sandbox_summary: String::from(crate::diagnostics_page::SANDBOX_SUMMARY_LABEL),
            tab_count: open_tab_urls.len(),
            active_tab_url: Some(self.chrome.active_url.clone()),
            open_tab_urls,
            processes,
            recent_logs: self.console_lines.clone(),
            shields_session_blocked: self.chrome.shields_panel.session_blocked_count,
            shields_active_rules: self.chrome.shields_panel.active_rules,
            private_or_guest: self.profile.private_mode || self.config.guest_mode,
            ..crate::diagnostics_page::DiagnosticsSnapshot::default()
        }
    }

    pub(super) fn trigger_set_default_browser(&mut self) {
        let Ok(exe) = std::env::current_exe() else {
            self.chrome.status_message = Some(String::from("Không xác định được đường dẫn exe"));
            return;
        };
        let icon = exe
            .parent()
            .map(|d| d.join("helix.ico"))
            .filter(|p| p.exists())
            .unwrap_or_else(|| exe.clone());
        match helix_sandbox::os_integration::register_default_browser_hkcu(&exe, &icon) {
            Ok(()) => {
                self.default_browser_registered = true;
                let _ = helix_sandbox::os_integration::open_windows_default_apps_settings();
                self.chrome.status_message =
                    Some(String::from("Đã đăng ký HKCU — chọn Helix trong Cài đặt Windows"));
            }
            Err(err) => {
                self.chrome.status_message =
                    Some(format!("Đăng ký trình duyệt mặc định lỗi: {err}"));
            }
        }
        self.sync_internal_and_crash_view();
        self.redraw();
    }

    pub(super) fn trigger_toggle_check_updates(&mut self) {
        self.profile.settings.check_updates_opt_in = !self.profile.settings.check_updates_opt_in;
        let _ = self.profile.save_settings();
        self.update_status_text = if self.profile.settings.check_updates_opt_in {
            String::from("Đã bật — chỉ kiểm tra HTTPS read-only")
        } else {
            String::from("Tắt (chỉ kiểm tra khi bật tùy chọn)")
        };
        self.chrome.status_message = Some(self.update_status_text.clone());
        self.sync_internal_and_crash_view();
        self.redraw();
    }

    pub(super) fn trigger_check_updates_now(&mut self) {
        if self.update_check_rx.is_some() {
            return;
        }
        self.update_status_text = String::from("Đang kiểm tra cập nhật (HTTPS read-only)...");
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_check_rx = Some(rx);
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let res = crate::update_check::check_updates_https(
                crate::update_check::DEFAULT_UPDATE_MANIFEST_URL,
                crate::diagnostics_page::HELIX_VERSION_LABEL,
            );
            let _ = tx.send(res);
            let _ = proxy.send_event(ShellWakeEvent::EngineReady);
        });
        self.sync_internal_and_crash_view();
        self.redraw();
    }

    pub(super) fn trigger_export_diagnostics_bundle(&mut self) {
        let snap = self.collect_diagnostics_snapshot();
        let filters = vec![
            (String::from("JSON Diagnostics"), String::from("*.json")),
            (String::from("All files"), String::from("*.*")),
        ];
        if let Some(out_path) = helix_sandbox::save_file_dialog(
            "Xuất gói báo lỗi an toàn",
            "helix-diagnostics-safe.json",
            Some("json"),
            &filters,
        ) {
            match crate::diagnostics_page::export_diagnostic_bundle(&out_path, &snap, "") {
                Ok(bytes) => {
                    let msg = format!("Đã xuất báo lỗi an toàn ({bytes} byte)");
                    self.chrome.diagnostics_status = Some(msg.clone());
                    self.chrome.status_message = Some(msg);
                }
                Err(err) => {
                    let msg = format!("Xuất báo lỗi thất bại: {err}");
                    self.chrome.diagnostics_status = Some(msg.clone());
                    self.chrome.status_message = Some(msg);
                }
            }
            self.redraw();
        }
    }
}
