//! DPAPI-encrypted password vault with strict HTTPS exact-origin matching.
//!
//! Strictly enforces `#![forbid(unsafe_code)]`, zero plaintext persistence on disk, redacted
//! `Debug` formatting, Private/Guest zero-write guarantees, RFC 4180 CSV export/import without
//! regexes, and OS-level encryption via `helix_sandbox::dpapi_protect` / `dpapi_unprotect`.

#![forbid(unsafe_code)]

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{compiler_fence, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::user_data::{atomic_write_text, escape_field, unescape_field};

/// Maximum number of saved credentials in a single [`PasswordVault`].
pub const MAX_VAULT_ENTRIES: usize = 1_000;
/// Maximum number of "Never save for this origin" entries persisted in a vault.
pub const MAX_NEVER_ORIGINS: usize = 500;
/// Maximum allowed byte size of an encrypted `vault.enc` file (8 MiB).
pub const MAX_STORE_FILE_BYTES: usize = crate::user_data::MAX_STORE_FILE_BYTES;
/// Header line written at the start of every `vault.enc` file.
pub const VAULT_FILE_HEADER: &str = "HELIX_VAULT_V1";
/// Mandatory user-facing warning required before exporting plaintext CSV passwords.
pub const CSV_EXPORT_SECURITY_WARNING: &str = "WARNING: Exporting passwords creates an UNENCRYPTED plaintext CSV file readable by anyone with file access. Store it securely and delete it immediately after use.";

const VAULT_DATA_HEADER: &str = "HELIX_VAULT_DATA_V1";
const MAX_VAULT_PLAINTEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_ORIGIN_URL_LEN: usize = 2_048;

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn domain_entropy(profile_id: &str) -> Vec<u8> {
    format!("helix-browser:vault:v1:{profile_id}").into_bytes()
}

fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        *b = 0;
    }
    compiler_fence(Ordering::SeqCst);
}

fn zeroize_string(s: &mut String) {
    let cap = s.capacity();
    s.clear();
    for _ in 0..cap {
        s.push('\0');
    }
    compiler_fence(Ordering::SeqCst);
    s.clear();
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

fn decode_hex(hex: &str) -> Result<Vec<u8>, String> {
    let clean = hex.trim();
    if clean.is_empty() || !clean.len().is_multiple_of(2) {
        return Err(String::from("invalid hex ciphertext length"));
    }
    let bytes = clean.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(String::from("invalid hex digit in vault ciphertext")),
    }
}

/// Strictly normalizes an HTTPS origin to `https://<host>` or `https://<host>:<port>`.
///
/// Rejects `http://`, `file://`, `javascript:`, `data:`, `about:`, non-HTTPS schemes, userinfo
/// (`https://user@host`, `https://@host`), control characters, and malformed URLs. Default port
/// `:443` is stripped while non-default ports are preserved so origins match strictly on
/// `(scheme, host, effective_port)`.
pub fn normalize_https_origin(raw_url: &str) -> Result<String, String> {
    if raw_url.len() > MAX_ORIGIN_URL_LEN {
        return Err(String::from("origin URL exceeds maximum length"));
    }
    if raw_url.chars().any(char::is_control) {
        return Err(String::from("origin URL must not contain control characters"));
    }
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err(String::from("origin URL must not be empty"));
    }
    let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| {
            let prefix = trimmed.get(..8)?;
            if prefix.eq_ignore_ascii_case("https://") {
                trimmed.get(8..)
            } else {
                None
            }
        })
    else {
        return Err(String::from("only https:// origins are allowed in password vault"));
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.contains('@') {
        return Err(String::from("origin URL must not contain userinfo"));
    }
    if authority.contains('\\') {
        return Err(String::from("origin URL authority must not contain backslashes"));
    }

    let parsed = url::Url::parse(trimmed).map_err(|e| format!("invalid origin URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err(String::from("only https:// origins are allowed in password vault"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(String::from("origin URL must not contain userinfo"));
    }
    let Some(host) = parsed.host_str() else {
        return Err(String::from("origin URL must contain a valid host"));
    };
    if host.is_empty() {
        return Err(String::from("origin URL host must not be empty"));
    }
    let port = parsed.port_or_known_default().unwrap_or(443);
    if port == 443 {
        Ok(format!("https://{host}"))
    } else {
        Ok(format!("https://{host}:{port}"))
    }
}

/// Metadata-only view of a saved credential (never exposes the password).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialSummary {
    /// Monotonic credential identifier within the vault.
    pub id: u64,
    /// Strictly normalized `https://` origin.
    pub origin: String,
    /// Account username or email.
    pub username: String,
    /// Creation timestamp (Unix epoch ms).
    pub created_at_ms: u64,
    /// Last modification timestamp (Unix epoch ms).
    pub updated_at_ms: u64,
}

/// Saved vault credential with a private password field and redacted `Debug` output.
#[derive(Clone, PartialEq, Eq)]
pub struct CredentialEntry {
    /// Monotonic credential identifier within the vault.
    pub id: u64,
    /// Strictly normalized `https://` origin.
    pub origin: String,
    /// Account username or email.
    pub username: String,
    password: String,
    /// Creation timestamp (Unix epoch ms).
    pub created_at_ms: u64,
    /// Last modification timestamp (Unix epoch ms).
    pub updated_at_ms: u64,
}

impl CredentialEntry {
    /// Projects this entry into a password-free [`CredentialSummary`].
    pub fn summary(&self) -> CredentialSummary {
        CredentialSummary {
            id: self.id,
            origin: self.origin.clone(),
            username: self.username.clone(),
            created_at_ms: self.created_at_ms,
            updated_at_ms: self.updated_at_ms,
        }
    }
}

impl fmt::Debug for CredentialEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CredentialEntry")
            .field("id", &self.id)
            .field("origin", &self.origin)
            .field("username", &self.username)
            .field("password", &"[REDACTED]")
            .field("created_at_ms", &self.created_at_ms)
            .field("updated_at_ms", &self.updated_at_ms)
            .finish()
    }
}

/// Save/update prompt state machine presented after login form submission.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum PasswordPromptState {
    /// No pending save or update prompt.
    #[default]
    Idle,
    /// Pending prompt to save a brand-new credential.
    PendingSave {
        /// Strictly normalized HTTPS origin.
        origin: String,
        /// Submitted username.
        username: String,
        /// Submitted password (redacted in `Debug`).
        password: String,
    },
    /// Pending prompt to update an existing credential's password.
    PendingUpdate {
        /// Identifier of the existing entry to update.
        id: u64,
        /// Strictly normalized HTTPS origin.
        origin: String,
        /// Account username.
        username: String,
        /// New password (redacted in `Debug`).
        password: String,
    },
}

impl fmt::Debug for PasswordPromptState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Idle => f.write_str("Idle"),
            Self::PendingSave {
                origin, username, ..
            } => f
                .debug_struct("PendingSave")
                .field("origin", origin)
                .field("username", username)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::PendingUpdate {
                id,
                origin,
                username,
                ..
            } => f
                .debug_struct("PendingUpdate")
                .field("id", id)
                .field("origin", origin)
                .field("username", username)
                .field("password", &"[REDACTED]")
                .finish(),
        }
    }
}

/// Summary returned by [`PasswordVault::import_csv`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct CsvImportReport {
    /// Newly inserted credentials.
    pub imported: usize,
    /// Existing `(origin, username)` credentials updated with a new password.
    pub updated: usize,
    /// Rows skipped due to malformed syntax, missing columns, invalid/non-HTTPS origin, or empty
    /// password.
    pub skipped: usize,
    /// Valid rows skipped because [`MAX_VAULT_ENTRIES`] was reached.
    pub skipped_limit: usize,
}

/// Per-profile DPAPI-encrypted password vault.
pub struct PasswordVault {
    profile_id: String,
    vault_path: PathBuf,
    private_or_guest: bool,
    next_id: u64,
    entries: Vec<CredentialEntry>,
    never_origins: Vec<String>,
    prompt: PasswordPromptState,
}

impl fmt::Debug for PasswordVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordVault")
            .field("profile_id", &self.profile_id)
            .field("vault_path", &self.vault_path)
            .field("private_or_guest", &self.private_or_guest)
            .field("entry_count", &self.entries.len())
            .field("never_origin_count", &self.never_origins.len())
            .field("prompt", &self.prompt)
            .finish_non_exhaustive()
    }
}

impl Drop for PasswordVault {
    fn drop(&mut self) {
        for entry in &mut self.entries {
            zeroize_string(&mut entry.password);
        }
        self.clear_prompt_securely();
    }
}

impl PasswordVault {
    /// Opens an encrypted vault for `profile_id` at `vault_path`.
    ///
    /// When `private_or_guest == true`, zero disk reads or writes occur and all mutation/export
    /// operations return an explicit error.
    pub fn open(
        profile_id: &str,
        vault_path: PathBuf,
        private_or_guest: bool,
    ) -> Result<Self, String> {
        let mut vault = Self {
            profile_id: profile_id.to_owned(),
            vault_path,
            private_or_guest,
            next_id: 1,
            entries: Vec::new(),
            never_origins: Vec::new(),
            prompt: PasswordPromptState::Idle,
        };
        if private_or_guest || !vault.vault_path.exists() {
            return Ok(vault);
        }

        let meta = fs::metadata(&vault.vault_path).map_err(|e| format!("vault metadata: {e}"))?;
        let max_u64 = u64::try_from(MAX_STORE_FILE_BYTES).unwrap_or(u64::MAX);
        if meta.len() > max_u64 {
            return Err(format!(
                "vault file exceeds limit ({} > {MAX_STORE_FILE_BYTES} bytes)",
                meta.len()
            ));
        }
        let raw = fs::read_to_string(&vault.vault_path).map_err(|e| format!("read vault: {e}"))?;
        let Some(hex_body) = raw.strip_prefix(VAULT_FILE_HEADER).and_then(|s| {
            s.strip_prefix("\r\n").or_else(|| s.strip_prefix('\n'))
        }) else {
            return Err(String::from("invalid vault file header"));
        };
        let ciphertext = decode_hex(hex_body)?;
        let entropy = domain_entropy(&vault.profile_id);
        let mut plaintext = helix_sandbox::dpapi_unprotect(&ciphertext, &entropy)?;
        let parse_res = match std::str::from_utf8(&plaintext) {
            Ok(text) => vault.parse_plaintext(text),
            Err(e) => Err(format!("vault plaintext is not valid UTF-8: {e}")),
        };
        zeroize_bytes(&mut plaintext);
        parse_res?;
        Ok(vault)
    }

    /// Creates an in-memory ephemeral vault locked into `private_or_guest = true`.
    pub fn new_ephemeral(profile_id: &str) -> Self {
        Self {
            profile_id: profile_id.to_owned(),
            vault_path: PathBuf::new(),
            private_or_guest: true,
            next_id: 1,
            entries: Vec::new(),
            never_origins: Vec::new(),
            prompt: PasswordPromptState::Idle,
        }
    }

    /// Profile identifier used as part of DPAPI domain-separation entropy.
    pub fn profile_id(&self) -> &str {
        &self.profile_id
    }

    /// Target file path for `vault.enc`.
    pub fn vault_path(&self) -> &Path {
        &self.vault_path
    }

    /// Whether this vault is locked to Private/Guest zero-write mode.
    pub const fn is_private_or_guest(&self) -> bool {
        self.private_or_guest
    }

    /// Number of saved credentials.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if no credentials are stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Current save/update prompt state.
    pub const fn prompt_state(&self) -> &PasswordPromptState {
        &self.prompt
    }

    /// List of origins marked "Never save".
    pub fn never_origins(&self) -> &[String] {
        &self.never_origins
    }

    /// Encrypts and atomically saves the entire vault (credentials + `never_origins`) to disk.
    pub fn save(&self) -> Result<(), String> {
        self.ensure_writable()?;
        let mut plaintext = self.serialize_plaintext().into_bytes();
        if plaintext.len() > MAX_VAULT_PLAINTEXT_BYTES {
            let len = plaintext.len();
            zeroize_bytes(&mut plaintext);
            return Err(format!(
                "vault plaintext exceeds limit ({len} > {MAX_VAULT_PLAINTEXT_BYTES} bytes)"
            ));
        }
        let entropy = domain_entropy(&self.profile_id);
        let encrypt_res = helix_sandbox::dpapi_protect(&plaintext, &entropy);
        zeroize_bytes(&mut plaintext);
        let ciphertext = encrypt_res?;
        let payload = format!("{VAULT_FILE_HEADER}\n{}\n", encode_hex(&ciphertext));
        atomic_write_text(&self.vault_path, &payload)
    }

    /// Inserts or updates a credential for `url` and `username`, persisting immediately.
    pub fn upsert(&mut self, url: &str, username: &str, password: &str) -> Result<u64, String> {
        self.ensure_writable()?;
        let origin = normalize_https_origin(url)?;
        let clean_user = validate_username(username)?;
        if password.is_empty() {
            return Err(String::from("password must not be empty"));
        }
        let now = now_epoch_ms();

        if let Some(idx) = self
            .entries
            .iter()
            .position(|e| e.origin == origin && e.username == clean_user)
        {
            let prev_pw = std::mem::replace(&mut self.entries[idx].password, password.to_owned());
            let prev_ts = std::mem::replace(&mut self.entries[idx].updated_at_ms, now);
            let id = self.entries[idx].id;
            if let Err(err) = self.save() {
                let mut rolled = std::mem::replace(&mut self.entries[idx].password, prev_pw);
                zeroize_string(&mut rolled);
                self.entries[idx].updated_at_ms = prev_ts;
                return Err(err);
            }
            let mut old = prev_pw;
            zeroize_string(&mut old);
            return Ok(id);
        }

        if self.entries.len() >= MAX_VAULT_ENTRIES {
            return Err(format!("vault capacity reached ({MAX_VAULT_ENTRIES} entries)"));
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.entries.push(CredentialEntry {
            id,
            origin,
            username: clean_user,
            password: password.to_owned(),
            created_at_ms: now,
            updated_at_ms: now,
        });
        if let Err(err) = self.save() {
            if let Some(mut popped) = self.entries.pop() {
                zeroize_string(&mut popped.password);
            }
            return Err(err);
        }
        Ok(id)
    }

    /// Removes the credential with `id` and persists the updated vault.
    pub fn delete(&mut self, id: u64) -> Result<bool, String> {
        self.ensure_writable()?;
        let Some(idx) = self.entries.iter().position(|e| e.id == id) else {
            return Ok(false);
        };
        let mut removed = self.entries.remove(idx);
        if let Err(err) = self.save() {
            self.entries.insert(idx, removed);
            return Err(err);
        }
        zeroize_string(&mut removed.password);
        Ok(true)
    }

    /// Returns metadata-only summaries for all saved credentials.
    pub fn list_summaries(&self) -> Vec<CredentialSummary> {
        self.entries.iter().map(CredentialEntry::summary).collect()
    }

    /// Returns metadata-only summaries strictly matching the normalized HTTPS origin of `url`.
    ///
    /// Invalid URLs, `http://` pages, userinfo URLs, subdomain mismatches, and port mismatches
    /// always return an empty `Vec`.
    pub fn matching_for_origin(&self, url: &str) -> Vec<CredentialSummary> {
        let Ok(origin) = normalize_https_origin(url) else {
            return Vec::new();
        };
        self.entries
            .iter()
            .filter(|e| e.origin == origin)
            .map(CredentialEntry::summary)
            .collect()
    }

    /// Reveals the plaintext password for `id` only when `confirmed == true`.
    pub fn reveal_password(&self, id: u64, confirmed: bool) -> Result<String, String> {
        if !confirmed {
            return Err(String::from("explicit confirmation required to reveal password"));
        }
        let Some(entry) = self.entries.iter().find(|e| e.id == id) else {
            return Err(format!("credential '{id}' not found"));
        };
        Ok(entry.password.clone())
    }

    /// Returns `true` if `url`'s normalized HTTPS origin is on the "Never save" list.
    pub fn is_never_origin(&self, url: &str) -> bool {
        let Ok(origin) = normalize_https_origin(url) else {
            return false;
        };
        self.never_origins.iter().any(|o| o == &origin)
    }

    /// Removes `url`'s normalized HTTPS origin from the "Never save" list and persists.
    pub fn remove_never_origin(&mut self, url: &str) -> Result<bool, String> {
        self.ensure_writable()?;
        let origin = normalize_https_origin(url)?;
        let Some(idx) = self.never_origins.iter().position(|o| o == &origin) else {
            return Ok(false);
        };
        let removed = self.never_origins.remove(idx);
        if let Err(err) = self.save() {
            self.never_origins.insert(idx, removed);
            return Err(err);
        }
        Ok(true)
    }

    /// Handles a login form submission, updating [`Self::prompt_state`] when saving or updating
    /// is appropriate.
    ///
    /// Always returns `Ok(false)` with zero prompts in Private/Guest mode or for "Never" origins.
    pub fn notify_form_submitted(
        &mut self,
        url: &str,
        username: &str,
        password: &str,
    ) -> Result<bool, String> {
        if self.private_or_guest {
            self.clear_prompt_securely();
            return Ok(false);
        }
        let origin = normalize_https_origin(url)?;
        let clean_user = validate_username(username)?;
        if password.is_empty() || self.never_origins.iter().any(|o| o == &origin) {
            return Ok(false);
        }
        self.clear_prompt_securely();
        if let Some(existing) = self
            .entries
            .iter()
            .find(|e| e.origin == origin && e.username == clean_user)
        {
            if existing.password == password {
                return Ok(false);
            }
            self.prompt = PasswordPromptState::PendingUpdate {
                id: existing.id,
                origin,
                username: clean_user,
                password: password.to_owned(),
            };
        } else {
            self.prompt = PasswordPromptState::PendingSave {
                origin,
                username: clean_user,
                password: password.to_owned(),
            };
        }
        Ok(true)
    }

    /// Accepts the currently pending save/update prompt and persists encrypted credentials.
    pub fn prompt_save(&mut self) -> Result<Option<u64>, String> {
        self.ensure_writable()?;
        let pending = std::mem::take(&mut self.prompt);
        match pending {
            PasswordPromptState::Idle => Ok(None),
            PasswordPromptState::PendingSave {
                origin,
                username,
                mut password,
            }
            | PasswordPromptState::PendingUpdate {
                origin,
                username,
                mut password,
                ..
            } => {
                let res = self.upsert(&origin, &username, &password);
                zeroize_string(&mut password);
                res.map(Some)
            }
        }
    }

    /// Rejects saving for the pending prompt's origin and persists it encrypted in `vault.enc`.
    pub fn prompt_never_for_origin(&mut self) -> Result<Option<String>, String> {
        self.ensure_writable()?;
        let pending = std::mem::take(&mut self.prompt);
        let origin = match pending {
            PasswordPromptState::Idle => return Ok(None),
            PasswordPromptState::PendingSave {
                origin,
                mut password,
                ..
            }
            | PasswordPromptState::PendingUpdate {
                origin,
                mut password,
                ..
            } => {
                zeroize_string(&mut password);
                origin
            }
        };
        if !self.never_origins.iter().any(|o| o == &origin) {
            if self.never_origins.len() >= MAX_NEVER_ORIGINS {
                return Err(format!(
                    "never-save origin limit reached ({MAX_NEVER_ORIGINS})"
                ));
            }
            self.never_origins.push(origin.clone());
            if let Err(err) = self.save() {
                let _ = self.never_origins.pop();
                return Err(err);
            }
        }
        Ok(Some(origin))
    }

    /// Dismisses any pending password prompt without writing to disk.
    pub fn prompt_dismiss(&mut self) {
        self.clear_prompt_securely();
    }

    /// Exports saved credentials as RFC 4180 CSV only when `confirmed_warning == true`.
    pub fn export_csv(&self, confirmed_warning: bool) -> Result<String, String> {
        if self.private_or_guest {
            return Err(String::from(
                "CSV export is disabled in Private/Guest mode",
            ));
        }
        if !confirmed_warning {
            return Err(format!(
                "explicit confirmation required before export: {CSV_EXPORT_SECURITY_WARNING}"
            ));
        }
        let mut out = String::from("url,username,password\n");
        for entry in &self.entries {
            out.push_str(&csv_escape_field(&entry.origin));
            out.push(',');
            out.push_str(&csv_escape_field(&entry.username));
            out.push(',');
            out.push_str(&csv_escape_field(&entry.password));
            out.push('\n');
        }
        Ok(out)
    }

    /// Imports credentials from RFC 4180 CSV text using a zero-regex parser.
    ///
    /// Strictly enforces `https://` exact-origin normalization, skips malformed/non-HTTPS rows,
    /// and respects [`MAX_VAULT_ENTRIES`].
    pub fn import_csv(&mut self, csv_text: &str) -> Result<CsvImportReport, String> {
        self.ensure_writable()?;
        if csv_text.len() > MAX_STORE_FILE_BYTES {
            return Err(format!(
                "CSV import payload exceeds limit ({} > {MAX_STORE_FILE_BYTES} bytes)",
                csv_text.len()
            ));
        }
        let rows = parse_csv_records(csv_text)?;
        let mut report = CsvImportReport::default();
        let now = now_epoch_ms();
        let mut modified = false;

        for (row_idx, row) in rows.into_iter().enumerate() {
            if row.len() == 1 && row[0].trim().is_empty() {
                continue;
            }
            if row_idx == 0 && is_csv_header(&row) {
                continue;
            }
            if row.len() < 3 {
                report.skipped += 1;
                continue;
            }
            let Ok(origin) = normalize_https_origin(&row[0]) else {
                report.skipped += 1;
                continue;
            };
            let Ok(username) = validate_username(&row[1]) else {
                report.skipped += 1;
                continue;
            };
            let password = &row[2];
            if password.is_empty() {
                report.skipped += 1;
                continue;
            }
            if let Some(existing) = self
                .entries
                .iter_mut()
                .find(|e| e.origin == origin && e.username == username)
            {
                let mut old = std::mem::replace(&mut existing.password, password.clone());
                zeroize_string(&mut old);
                existing.updated_at_ms = now;
                report.updated += 1;
                modified = true;
                continue;
            }
            if self.entries.len() >= MAX_VAULT_ENTRIES {
                report.skipped_limit += 1;
                continue;
            }
            let id = self.next_id;
            self.next_id = self.next_id.saturating_add(1);
            self.entries.push(CredentialEntry {
                id,
                origin,
                username,
                password: password.clone(),
                created_at_ms: now,
                updated_at_ms: now,
            });
            report.imported += 1;
            modified = true;
        }

        if modified {
            self.save()?;
        }
        Ok(report)
    }

    fn ensure_writable(&self) -> Result<(), String> {
        if self.private_or_guest {
            return Err(String::from(
                "password vault writes are disabled in Private/Guest mode",
            ));
        }
        Ok(())
    }

    fn clear_prompt_securely(&mut self) {
        let old = std::mem::take(&mut self.prompt);
        if let PasswordPromptState::PendingSave { mut password, .. }
        | PasswordPromptState::PendingUpdate { mut password, .. } = old
        {
            zeroize_string(&mut password);
        }
    }

    fn serialize_plaintext(&self) -> String {
        let mut out = format!("{VAULT_DATA_HEADER}\n");
        for origin in &self.never_origins {
            out.push_str("never=");
            out.push_str(&escape_field(origin));
            out.push('\n');
        }
        for entry in &self.entries {
            out.push_str("cred=");
            out.push_str(&entry.id.to_string());
            out.push('\t');
            out.push_str(&escape_field(&entry.origin));
            out.push('\t');
            out.push_str(&escape_field(&entry.username));
            out.push('\t');
            out.push_str(&escape_field(&entry.password));
            out.push('\t');
            out.push_str(&entry.created_at_ms.to_string());
            out.push('\t');
            out.push_str(&entry.updated_at_ms.to_string());
            out.push('\n');
        }
        out
    }

    fn parse_plaintext(&mut self, text: &str) -> Result<(), String> {
        let mut saw_header = false;
        let mut entries = Vec::new();
        let mut never_origins = Vec::new();
        let mut next_id = 1_u64;

        for line in text.lines() {
            if line.is_empty() {
                continue;
            }
            if !saw_header {
                if line != VAULT_DATA_HEADER {
                    return Err(String::from("invalid decrypted vault payload header"));
                }
                saw_header = true;
                continue;
            }
            if let Some(raw_origin) = line.strip_prefix("never=") {
                if let Ok(origin) = normalize_https_origin(&unescape_field(raw_origin)) {
                    if !never_origins.contains(&origin) && never_origins.len() < MAX_NEVER_ORIGINS {
                        never_origins.push(origin);
                    }
                }
            } else if let Some(rest) = line.strip_prefix("cred=") {
                let parts: Vec<&str> = rest.splitn(6, '\t').collect();
                if parts.len() != 6 {
                    continue;
                }
                let Ok(id) = parts[0].parse::<u64>() else {
                    continue;
                };
                let Ok(origin) = normalize_https_origin(&unescape_field(parts[1])) else {
                    continue;
                };
                let Ok(username) = validate_username(&unescape_field(parts[2])) else {
                    continue;
                };
                let password = unescape_field(parts[3]);
                if password.is_empty() {
                    continue;
                }
                let created_at_ms = parts[4].parse::<u64>().unwrap_or(0);
                let updated_at_ms = parts[5].parse::<u64>().unwrap_or(created_at_ms);
                next_id = next_id.max(id.saturating_add(1));
                if entries.len() < MAX_VAULT_ENTRIES {
                    entries.push(CredentialEntry {
                        id,
                        origin,
                        username,
                        password,
                        created_at_ms,
                        updated_at_ms,
                    });
                }
            }
        }

        if !saw_header {
            return Err(String::from("decrypted vault payload is missing header"));
        }
        self.entries = entries;
        self.never_origins = never_origins;
        self.next_id = next_id;
        Ok(())
    }
}

fn validate_username(username: &str) -> Result<String, String> {
    let trimmed = username.trim();
    if trimmed.chars().any(char::is_control) {
        return Err(String::from("username must not contain control characters"));
    }
    Ok(trimmed.to_owned())
}

fn csv_escape_field(field: &str) -> String {
    if field.contains([',', '"', '\r', '\n']) {
        let mut out = String::with_capacity(field.len() + 2);
        out.push('"');
        for ch in field.chars() {
            if ch == '"' {
                out.push('"');
            }
            out.push(ch);
        }
        out.push('"');
        out
    } else {
        field.to_owned()
    }
}

fn is_csv_header(row: &[String]) -> bool {
    if row.len() < 3 {
        return false;
    }
    let col0 = row[0].trim().to_ascii_lowercase();
    let col1 = row[1].trim().to_ascii_lowercase();
    let col2 = row[2].trim().to_ascii_lowercase();
    matches!(col0.as_str(), "url" | "origin") && col1 == "username" && col2 == "password"
}

fn parse_csv_records(input: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut field_started = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    let _ = chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        match ch {
            '"' if !field_started => {
                in_quotes = true;
                field_started = true;
            }
            ',' => {
                row.push(std::mem::take(&mut field));
                field_started = false;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                field_started = false;
            }
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                field_started = false;
            }
            other => {
                field.push(other);
                field_started = true;
            }
        }
    }

    if in_quotes {
        return Err(String::from("unterminated quoted field in CSV input"));
    }
    if field_started || !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}
