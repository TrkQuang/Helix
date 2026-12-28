//! Multi-profile registry and ephemeral Guest session isolation for Helix Browser.
//!
//! Strictly enforces `#![forbid(unsafe_code)]`, atomic TSV persistence via
//! [`crate::user_data::atomic_write_text`], strict profile ID validation, and isolated per-profile
//! storage directories under `<root>/profiles/<id>/`.

#![forbid(unsafe_code)]

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::user_data::{
    atomic_write_text, escape_field, unescape_field, UserProfileStore, MAX_STORE_FILE_BYTES,
};

/// Maximum number of persistent profiles allowed in a single [`ProfileRegistry`].
pub const MAX_PROFILES: usize = 32;
/// Maximum byte length of a validated profile ID.
pub const MAX_PROFILE_ID_LEN: usize = 32;
/// Maximum character length of a profile display name.
pub const MAX_PROFILE_NAME_LEN: usize = 64;
/// Maximum character length of a profile avatar glyph/label.
pub const MAX_PROFILE_AVATAR_LEN: usize = 16;
/// Identifier assigned to the initial default profile.
pub const DEFAULT_PROFILE_ID: &str = "default";
/// File name of the atomic profile registry index inside the root user-data directory.
pub const PROFILES_FILE_NAME: &str = "profiles.tsv";
/// File name of the DPAPI-encrypted password vault inside each profile directory.
pub const PROFILE_VAULT_FILE_NAME: &str = "vault.enc";

const PROFILES_HEADER: &str = "HELIX_PROFILES_V1";
static GUEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Visual accent palette selectable per profile.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ProfileAccent {
    /// Helix signature purple (`#7C5CFF`).
    #[default]
    HelixPurple,
    /// Cool indigo (`#6366F1`).
    Indigo,
    /// Calm teal (`#14B8A6`).
    Teal,
    /// Fresh emerald (`#10B981`).
    Emerald,
    /// Warm amber (`#F59E0B`).
    Amber,
    /// Vivid rose (`#F43F5E`).
    Rose,
}

impl ProfileAccent {
    /// All supported accent choices in UI display order.
    pub const fn all() -> &'static [Self] {
        &[
            Self::HelixPurple,
            Self::Indigo,
            Self::Teal,
            Self::Emerald,
            Self::Amber,
            Self::Rose,
        ]
    }

    /// Accent color as an `(r, g, b)` tuple.
    pub const fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::HelixPurple => (0x7C, 0x5C, 0xFF),
            Self::Indigo => (0x63, 0x66, 0xF1),
            Self::Teal => (0x14, 0xB8, 0xA6),
            Self::Emerald => (0x10, 0xB9, 0x81),
            Self::Amber => (0xF5, 0x9E, 0x0B),
            Self::Rose => (0xF4, 0x3F, 0x5E),
        }
    }

    /// Accent color formatted as an uppercase CSS hex string.
    pub const fn hex(self) -> &'static str {
        match self {
            Self::HelixPurple => "#7C5CFF",
            Self::Indigo => "#6366F1",
            Self::Teal => "#14B8A6",
            Self::Emerald => "#10B981",
            Self::Amber => "#F59E0B",
            Self::Rose => "#F43F5E",
        }
    }

    /// Stable serialized identifier persisted in `profiles.tsv`.
    pub const fn label(self) -> &'static str {
        match self {
            Self::HelixPurple => "helix-purple",
            Self::Indigo => "indigo",
            Self::Teal => "teal",
            Self::Emerald => "emerald",
            Self::Amber => "amber",
            Self::Rose => "rose",
        }
    }

    /// Human-readable display label for settings UI.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::HelixPurple => "Helix Purple",
            Self::Indigo => "Indigo",
            Self::Teal => "Teal",
            Self::Emerald => "Emerald",
            Self::Amber => "Amber",
            Self::Rose => "Rose",
        }
    }

    /// Parses a persisted label (case-insensitive), falling back to [`Self::HelixPurple`].
    pub fn from_label(label: &str) -> Self {
        match label.trim().to_ascii_lowercase().as_str() {
            "indigo" => Self::Indigo,
            "teal" => Self::Teal,
            "emerald" => Self::Emerald,
            "amber" => Self::Amber,
            "rose" => Self::Rose,
            _ => Self::HelixPurple,
        }
    }
}

/// Metadata describing one Helix Browser profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileEntry {
    /// Strict filesystem-safe identifier (`[a-z0-9_-]{1..32}`).
    pub id: String,
    /// User-visible profile display name.
    pub name: String,
    /// Visual accent color.
    pub accent: ProfileAccent,
    /// Short avatar glyph or badge label.
    pub avatar: String,
    /// Creation timestamp (Unix epoch milliseconds).
    pub created_at_ms: u64,
    /// True only for ephemeral guest sessions (never persisted to `profiles.tsv`).
    pub is_guest: bool,
}

/// Isolated storage paths belonging to a single profile directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfilePaths {
    /// Profile root directory (`<root>/profiles/<id>/`).
    pub dir: PathBuf,
    /// Bookmarks store path (`bookmarks.tsv`).
    pub bookmarks: PathBuf,
    /// History store path (`history.tsv`).
    pub history: PathBuf,
    /// Downloads store path (`downloads.tsv`).
    pub downloads: PathBuf,
    /// Browser settings path (`settings.cfg`).
    pub settings: PathBuf,
    /// Shields configuration/stats path (`shields_stats.cfg`).
    pub shields: PathBuf,
    /// Session snapshot path (`session.cfg`).
    pub session: PathBuf,
    /// DPAPI-encrypted password vault path (`vault.enc`).
    pub vault: PathBuf,
}

impl ProfilePaths {
    /// Builds isolated file paths rooted inside `dir`.
    pub fn for_dir(dir: PathBuf) -> Self {
        Self {
            bookmarks: dir.join("bookmarks.tsv"),
            history: dir.join("history.tsv"),
            downloads: dir.join("downloads.tsv"),
            settings: dir.join("settings.cfg"),
            shields: dir.join("shields_stats.cfg"),
            session: dir.join("session.cfg"),
            vault: dir.join(PROFILE_VAULT_FILE_NAME),
            dir,
        }
    }
}

/// Strictly validates a profile identifier against traversal, separators, and Windows reserved
/// device names.
///
/// Allowed format: `[a-z0-9_-]{1..32}`, excluding `CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, and
/// `LPT1`–`LPT9` (case-insensitive).
pub fn validate_profile_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > MAX_PROFILE_ID_LEN {
        return Err(format!(
            "profile id length must be between 1 and {MAX_PROFILE_ID_LEN} bytes"
        ));
    }
    if id.contains("..") || id.contains('/') || id.contains('\\') {
        return Err(String::from("profile id must not contain path traversal or separators"));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return Err(String::from(
            "profile id must contain only lowercase ASCII letters, digits, '_' or '-'",
        ));
    }
    if is_windows_reserved_name(id) {
        return Err(format!("profile id '{id}' is a reserved Windows device name"));
    }
    Ok(())
}

fn is_windows_reserved_name(id: &str) -> bool {
    let upper = id.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            upper.as_str(),
            "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
        )
        || matches!(
            upper.as_str(),
            "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
        )
}

fn sanitize_profile_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(String::from("profile name must not be empty"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(String::from("profile name must not contain control characters"));
    }
    Ok(trimmed.chars().take(MAX_PROFILE_NAME_LEN).collect())
}

fn sanitize_avatar(avatar: &str, fallback_name: &str) -> String {
    let cleaned: String = avatar
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_PROFILE_AVATAR_LEN)
        .collect();
    if !cleaned.is_empty() {
        return cleaned;
    }
    fallback_name
        .chars()
        .find(|c| !c.is_whitespace() && !c.is_control())
        .map_or_else(|| String::from("H"), |c| c.to_string().to_uppercase())
}

fn read_bounded_registry(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|e| format!("metadata: {e}"))?;
    let max_u64 = u64::try_from(MAX_STORE_FILE_BYTES).unwrap_or(u64::MAX);
    if meta.len() > max_u64 {
        return Err(format!(
            "profiles registry exceeds limit ({} > {MAX_STORE_FILE_BYTES} bytes)",
            meta.len()
        ));
    }
    fs::read_to_string(path).map_err(|e| format!("read profiles registry: {e}"))
}

fn remove_dir_safely(dir: &Path, expected_parent: &Path, expected_name: &str) -> Result<(), String> {
    let meta = match fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("symlink_metadata: {e}")),
    };
    if dir.parent() != Some(expected_parent) || dir.file_name() != Some(OsStr::new(expected_name)) {
        return Err(String::from("refusing to delete directory outside profile root"));
    }
    if meta.file_type().is_symlink() {
        return Err(String::from("refusing to recursively delete symlinked profile directory"));
    }
    if !meta.is_dir() {
        return Err(String::from("profile path is not a directory"));
    }
    fs::remove_dir_all(dir).map_err(|e| format!("remove_dir_all: {e}"))
}

/// Persistent registry managing multiple isolated Helix Browser profiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRegistry {
    root_dir: PathBuf,
    profiles: Vec<ProfileEntry>,
    active_id: String,
}

impl ProfileRegistry {
    /// Loads `<root_dir>/profiles.tsv` or initializes a new registry with a `default` profile.
    pub fn load_or_init(root_dir: PathBuf) -> Result<Self, String> {
        let index_path = root_dir.join(PROFILES_FILE_NAME);
        if !index_path.exists() {
            let entry = ProfileEntry {
                id: String::from(DEFAULT_PROFILE_ID),
                name: String::from("Default"),
                accent: ProfileAccent::HelixPurple,
                avatar: String::from("D"),
                created_at_ms: now_epoch_ms(),
                is_guest: false,
            };
            let reg = Self {
                root_dir,
                profiles: vec![entry],
                active_id: String::from(DEFAULT_PROFILE_ID),
            };
            fs::create_dir_all(reg.profiles_root())
                .map_err(|e| format!("create profiles root: {e}"))?;
            fs::create_dir_all(reg.raw_profile_dir(DEFAULT_PROFILE_ID))
                .map_err(|e| format!("create default profile dir: {e}"))?;
            reg.save()?;
            return Ok(reg);
        }

        let raw = read_bounded_registry(&index_path)?;
        let mut active_id = String::new();
        let mut profiles: Vec<ProfileEntry> = Vec::new();
        for line in raw.lines() {
            if line.is_empty() || line == PROFILES_HEADER {
                continue;
            }
            if let Some(val) = line.strip_prefix("active=") {
                val.trim().clone_into(&mut active_id);
                continue;
            }
            let Some(rest) = line.strip_prefix("profile=") else {
                continue;
            };
            let parts: Vec<&str> = rest.splitn(5, '\t').collect();
            if parts.len() != 5 {
                continue;
            }
            let id = unescape_field(parts[0]);
            if validate_profile_id(&id).is_err() || profiles.iter().any(|p| p.id == id) {
                continue;
            }
            let Ok(name) = sanitize_profile_name(&unescape_field(parts[1])) else {
                continue;
            };
            let accent = ProfileAccent::from_label(&unescape_field(parts[2]));
            let avatar = sanitize_avatar(&unescape_field(parts[3]), &name);
            let created_at_ms = parts[4].parse::<u64>().unwrap_or(0);
            if profiles.len() < MAX_PROFILES {
                profiles.push(ProfileEntry {
                    id,
                    name,
                    accent,
                    avatar,
                    created_at_ms,
                    is_guest: false,
                });
            }
        }

        if profiles.is_empty() {
            profiles.push(ProfileEntry {
                id: String::from(DEFAULT_PROFILE_ID),
                name: String::from("Default"),
                accent: ProfileAccent::HelixPurple,
                avatar: String::from("D"),
                created_at_ms: now_epoch_ms(),
                is_guest: false,
            });
        }
        if !profiles.iter().any(|p| p.id == active_id) {
            active_id.clone_from(&profiles[0].id);
        }

        let reg = Self {
            root_dir,
            profiles,
            active_id,
        };
        let active_dir = reg.raw_profile_dir(&reg.active_id);
        fs::create_dir_all(&active_dir).map_err(|e| format!("create active profile dir: {e}"))?;
        Ok(reg)
    }

    /// Root directory containing `profiles.tsv` and the `profiles/` subdirectory.
    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    /// Returns all registered persistent profiles.
    pub fn list(&self) -> &[ProfileEntry] {
        &self.profiles
    }

    /// Looks up a profile by identifier.
    pub fn get(&self, id: &str) -> Option<&ProfileEntry> {
        self.profiles.iter().find(|p| p.id == id)
    }

    /// Returns the active profile identifier.
    pub fn active_id(&self) -> &str {
        &self.active_id
    }

    /// Returns the currently active profile entry.
    pub fn active_profile(&self) -> Option<&ProfileEntry> {
        self.get(&self.active_id)
    }

    /// Returns the isolated directory of the currently active profile.
    pub fn active_dir(&self) -> Result<PathBuf, String> {
        self.profile_dir(&self.active_id)
    }

    /// Sets the active profile to `id` and atomically persists `profiles.tsv`.
    pub fn set_active(&mut self, id: &str) -> Result<(), String> {
        validate_profile_id(id)?;
        let Some(entry) = self.profiles.iter().find(|p| p.id == id) else {
            return Err(format!("profile '{id}' does not exist"));
        };
        if entry.is_guest {
            return Err(String::from("guest session cannot be persisted as active profile"));
        }
        let prev = std::mem::replace(&mut self.active_id, id.to_owned());
        if let Err(err) = self.save() {
            self.active_id = prev;
            return Err(err);
        }
        Ok(())
    }

    /// Creates a new isolated profile directory and persists it atomically.
    pub fn create_profile(
        &mut self,
        id: &str,
        name: &str,
        accent: ProfileAccent,
        avatar: &str,
    ) -> Result<ProfileEntry, String> {
        validate_profile_id(id)?;
        if self.profiles.len() >= MAX_PROFILES {
            return Err(format!("maximum number of profiles ({MAX_PROFILES}) reached"));
        }
        if self.profiles.iter().any(|p| p.id == id) {
            return Err(format!("profile '{id}' already exists"));
        }
        let clean_name = sanitize_profile_name(name)?;
        let clean_avatar = sanitize_avatar(avatar, &clean_name);
        let dir = self.raw_profile_dir(id);
        fs::create_dir_all(&dir).map_err(|e| format!("create profile dir: {e}"))?;

        let entry = ProfileEntry {
            id: id.to_owned(),
            name: clean_name,
            accent,
            avatar: clean_avatar,
            created_at_ms: now_epoch_ms(),
            is_guest: false,
        };
        self.profiles.push(entry.clone());
        if let Err(err) = self.save() {
            let _ = self.profiles.pop();
            let _ = remove_dir_safely(&dir, &self.profiles_root(), id);
            return Err(err);
        }
        Ok(entry)
    }

    /// Renames an existing profile and persists `profiles.tsv` atomically.
    pub fn rename_profile(&mut self, id: &str, new_name: &str) -> Result<(), String> {
        validate_profile_id(id)?;
        let clean_name = sanitize_profile_name(new_name)?;
        let Some(idx) = self.profiles.iter().position(|p| p.id == id) else {
            return Err(format!("profile '{id}' does not exist"));
        };
        let prev = std::mem::replace(&mut self.profiles[idx].name, clean_name);
        if let Err(err) = self.save() {
            self.profiles[idx].name = prev;
            return Err(err);
        }
        Ok(())
    }

    /// Updates the accent color for an existing profile and persists `profiles.tsv` atomically.
    pub fn set_accent(&mut self, id: &str, accent: ProfileAccent) -> Result<(), String> {
        validate_profile_id(id)?;
        let Some(idx) = self.profiles.iter().position(|p| p.id == id) else {
            return Err(format!("profile '{id}' does not exist"));
        };
        let prev = std::mem::replace(&mut self.profiles[idx].accent, accent);
        if let Err(err) = self.save() {
            self.profiles[idx].accent = prev;
            return Err(err);
        }
        Ok(())
    }

    /// Updates the avatar badge for an existing profile and persists `profiles.tsv` atomically.
    pub fn set_avatar(&mut self, id: &str, avatar: &str) -> Result<(), String> {
        validate_profile_id(id)?;
        let Some(idx) = self.profiles.iter().position(|p| p.id == id) else {
            return Err(format!("profile '{id}' does not exist"));
        };
        let fallback = self.profiles[idx].name.clone();
        let clean = sanitize_avatar(avatar, &fallback);
        let prev = std::mem::replace(&mut self.profiles[idx].avatar, clean);
        if let Err(err) = self.save() {
            self.profiles[idx].avatar = prev;
            return Err(err);
        }
        Ok(())
    }

    /// Deletes a non-active, non-final profile and safely removes its isolated directory.
    pub fn delete_profile(&mut self, id: &str) -> Result<(), String> {
        validate_profile_id(id)?;
        if id == self.active_id {
            return Err(String::from("cannot delete the currently active profile"));
        }
        if self.profiles.len() <= 1 {
            return Err(String::from("cannot delete the last remaining profile"));
        }
        let Some(idx) = self.profiles.iter().position(|p| p.id == id) else {
            return Err(format!("profile '{id}' does not exist"));
        };
        let dir = self.raw_profile_dir(id);
        let profiles_root = self.profiles_root();
        match fs::symlink_metadata(&dir) {
            Ok(meta) => {
                if dir.parent() != Some(profiles_root.as_path())
                    || dir.file_name() != Some(OsStr::new(id))
                {
                    return Err(String::from("profile directory escapes profiles root"));
                }
                if meta.file_type().is_symlink() {
                    return Err(String::from("refusing to delete symlinked profile directory"));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("symlink_metadata: {e}")),
        }

        let removed = self.profiles.remove(idx);
        if let Err(err) = self.save() {
            self.profiles.insert(idx, removed);
            return Err(err);
        }
        remove_dir_safely(&dir, &profiles_root, id)
    }

    /// Resolves the isolated directory `<root>/profiles/<id>/` for a registered profile.
    pub fn profile_dir(&self, id: &str) -> Result<PathBuf, String> {
        validate_profile_id(id)?;
        if !self.profiles.iter().any(|p| p.id == id) {
            return Err(format!("profile '{id}' does not exist"));
        }
        let dir = self.raw_profile_dir(id);
        if dir.parent() != Some(self.profiles_root().as_path())
            || dir.file_name() != Some(OsStr::new(id))
        {
            return Err(String::from("profile directory escapes profiles root"));
        }
        Ok(dir)
    }

    /// Resolves all isolated store file paths for a registered profile.
    pub fn profile_paths(&self, id: &str) -> Result<ProfilePaths, String> {
        let dir = self.profile_dir(id)?;
        Ok(ProfilePaths::for_dir(dir))
    }

    /// Opens the isolated [`UserProfileStore`] for `id`.
    pub fn open_profile_store(&self, id: &str) -> Result<UserProfileStore, String> {
        let dir = self.profile_dir(id)?;
        Ok(UserProfileStore::open(dir, false))
    }

    /// Atomically serializes non-guest profiles to `<root>/profiles.tsv`.
    pub fn save(&self) -> Result<(), String> {
        let mut out = format!("{PROFILES_HEADER}\nactive={}\n", self.active_id);
        for entry in &self.profiles {
            if entry.is_guest {
                continue;
            }
            out.push_str("profile=");
            out.push_str(&escape_field(&entry.id));
            out.push('\t');
            out.push_str(&escape_field(&entry.name));
            out.push('\t');
            out.push_str(entry.accent.label());
            out.push('\t');
            out.push_str(&escape_field(&entry.avatar));
            out.push('\t');
            out.push_str(&entry.created_at_ms.to_string());
            out.push('\n');
        }
        atomic_write_text(&self.root_dir.join(PROFILES_FILE_NAME), &out)
    }

    fn profiles_root(&self) -> PathBuf {
        self.root_dir.join("profiles")
    }

    fn raw_profile_dir(&self, id: &str) -> PathBuf {
        self.profiles_root().join(id)
    }
}

/// Ephemeral Guest session rooted in `%TEMP%/helix-guest-<pid>-<seq>`.
///
/// Forces `private_mode = true`, never touches `profiles.tsv`, and recursively deletes 100% of its
/// temporary directory on explicit [`Self::cleanup`] and on [`Drop`].
#[derive(Debug)]
pub struct GuestProfileSession {
    id: String,
    dir: PathBuf,
    base_dir: PathBuf,
    private_mode: bool,
    cleaned: bool,
}

impl GuestProfileSession {
    /// Creates a fresh isolated Guest session under the OS temp directory (`%TEMP%` on Windows).
    pub fn start() -> Result<Self, String> {
        Self::start_in(&std::env::temp_dir())
    }

    /// Creates a fresh isolated Guest session under `base_temp_dir`.
    pub fn start_in(base_temp_dir: &Path) -> Result<Self, String> {
        let pid = std::process::id();
        for _ in 0..64 {
            let seq = GUEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir_name = format!("helix-guest-{pid}-{seq}");
            let dir = base_temp_dir.join(&dir_name);
            match fs::create_dir(&dir) {
                Ok(()) => {
                    return Ok(Self {
                        id: dir_name,
                        dir,
                        base_dir: base_temp_dir.to_path_buf(),
                        private_mode: true,
                        cleaned: false,
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("create guest temp dir: {e}")),
            }
        }
        Err(String::from("failed to allocate unique guest session directory"))
    }

    /// Ephemeral identifier (`helix-guest-<pid>-<seq>`).
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Temporary directory allocated for this Guest session.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Always `true` for Guest sessions.
    pub const fn is_private_mode(&self) -> bool {
        self.private_mode
    }

    /// Builds a transient [`ProfileEntry`] marked `is_guest = true`.
    pub fn profile_entry(&self) -> ProfileEntry {
        ProfileEntry {
            id: self.id.clone(),
            name: String::from("Guest"),
            accent: ProfileAccent::Indigo,
            avatar: String::from("G"),
            created_at_ms: now_epoch_ms(),
            is_guest: true,
        }
    }

    /// Recursively removes 100% of the Guest temporary directory. Safe to call repeatedly.
    pub fn cleanup(&mut self) -> Result<(), String> {
        if self.cleaned && !self.dir.exists() {
            return Ok(());
        }
        if !self.id.starts_with("helix-guest-") {
            return Err(String::from("refusing to clean non-guest directory"));
        }
        remove_dir_safely(&self.dir, &self.base_dir, &self.id)?;
        self.cleaned = true;
        Ok(())
    }
}

impl Drop for GuestProfileSession {
    fn drop(&mut self) {
        let _ = self.cleanup();
    }
}
