use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration as StdDuration, Instant};
use tracing::info;

pub mod pam;
pub mod oidc;
pub mod session;
pub mod totp;
pub mod windows;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub nickname: Option<String>,
    pub full_name: Option<String>,
    pub bio: Option<String>,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
    pub role: String, // "admin", "user", "readonly"
    pub home_dir: String,
    pub is_pam: bool,
    pub is_disabled: bool,
    pub allowed_services: String, // JSON array e.g. ["*"] or ["local","smb","s3","upload","download"]
    pub allowed_roots: String,    // JSON array e.g. ["*"] or ["data","storage","home"]
    pub can_install_plugins: bool,
    pub allowed_plugins: String,  // JSON array e.g. ["*"]
    pub blocked_plugins: String,  // JSON array e.g. []
    #[serde(default)]
    pub auth_source: Option<String>,
    #[serde(default)]
    pub shell: Option<String>,
}

impl User {
    pub fn resolve_avatar(&mut self) {
        if self.avatar_url.is_none() || self.avatar_url.as_deref() == Some("") {
            self.avatar_url = resolve_system_avatar(&self.username, &self.home_dir);
        }
    }
}

pub fn resolve_system_avatar(username: &str, home_dir: &str) -> Option<String> {
    #[cfg(unix)]
    {
        use base64::Engine;
        let home_path = std::path::Path::new(home_dir);
        let mut candidates = vec![
            home_path.join(".face"),
            home_path.join(".face.icon"),
            home_path.join(".face.png"),
            home_path.join(".face.jpg"),
            home_path.join(".face.jpeg"),
            home_path.join(".face.svg"),
            home_path.join(".face.webp"),
            home_path.join(".avatar"),
            home_path.join(".avatar.png"),
            home_path.join(".avatar.svg"),
            std::path::PathBuf::from(format!("/var/lib/AccountsService/icons/{}", username)),
        ];

        if !home_dir.contains(username) {
            candidates.push(std::path::PathBuf::from(format!("/home/{}/.face", username)));
            candidates.push(std::path::PathBuf::from(format!("/home/{}/.face.icon", username)));
            candidates.push(std::path::PathBuf::from(format!("/home/{}/.face.png", username)));
            candidates.push(std::path::PathBuf::from(format!("/home/{}/.face.svg", username)));
        }

        for path in &candidates {
            if path.exists() {
                if let Ok(bytes) = std::fs::read(path) {
                    if !bytes.is_empty() && bytes.len() <= 10 * 1024 * 1024 {
                        let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
                        let is_svg = trimmed.starts_with(b"<?xml")
                            || trimmed.starts_with(b"<svg")
                            || (trimmed.len() > 10 && std::str::from_utf8(&trimmed[..std::cmp::min(trimmed.len(), 512)]).map(|s| s.contains("<svg")).unwrap_or(false));

                        let mime = if is_svg {
                            "image/svg+xml"
                        } else if trimmed.starts_with(&[0x89, b'P', b'N', b'G']) {
                            "image/png"
                        } else if trimmed.starts_with(&[0xFF, 0xD8, 0xFF]) {
                            "image/jpeg"
                        } else if trimmed.starts_with(b"RIFF") && trimmed.len() > 12 && &trimmed[8..12] == b"WEBP" {
                            "image/webp"
                        } else if trimmed.starts_with(b"GIF87a") || trimmed.starts_with(b"GIF89a") {
                            "image/gif"
                        } else if trimmed.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
                            "image/x-icon"
                        } else {
                            "image/png"
                        };

                        return Some(format!(
                            "data:{};base64,{}",
                            mime,
                            base64::engine::general_purpose::STANDARD.encode(&bytes)
                        ));
                    }
                }
            }
        }
    }
    #[cfg(windows)]
    {
        let _ = (username, home_dir);
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalMount {
    pub id: i64,
    pub name: String,
    pub protocol: String,
    pub target_uri: String,
    pub options_json: String,
    pub allowed_users: String, // JSON array e.g. ["*"] or ["bolt", "alice"]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiTokenInfo {
    pub id: String,
    pub name: String,
    pub username: String,
    pub token_prefix: String,
    pub role: String,
    pub allowed_roots: String,
    pub expires_at: Option<i64>,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedApiToken {
    pub token: String,
    pub info: ApiTokenInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub role: String,
    pub home_dir: String,
    pub is_pam: bool,
    #[serde(default = "default_allowed_roots_claims")]
    pub allowed_roots: Option<String>,
    #[serde(default)]
    pub token_id: Option<String>,
    pub exp: i64,
    #[serde(default)]
    pub shell: Option<String>,
    /// The user's session generation when this login was issued; a newer generation ends it
    #[serde(default)]
    pub session_gen: i64,
    /// Identifies this one login so logging out can end it
    #[serde(default)]
    pub sid: Option<String>,
    /// The machine that made this login (its own random id). Only that machine knows the
    /// account's session generation, so only it compares `session_gen`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The account must choose a new password first (#205). Every machine that sees this login,
    /// including other Fleet machines, refuses everything except choosing the password.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pwc: bool,
    /// When this login was made (unix seconds); 0 for logins made before this was recorded.
    /// The admin's login lifetime counts from here, so a shorter lifetime also ends older logins.
    #[serde(default)]
    pub iat: i64,
    /// Signed in with a second factor (#206), or made by Brum itself for a scheduled job where no
    /// person signs in. Another Fleet machine where this account has 2FA on refuses logins
    /// without it, so signing in on a machine without 2FA does not get around it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mfa: bool,
}

/// The short-lived "password was right, now the code" step of a sign-in with 2FA (#206).
/// Signed with its own key, so it can never be used as a login.
#[derive(Debug, Serialize, Deserialize)]
struct TwoFactorChallenge {
    sub: String,
    purpose: String,
    session_gen: i64,
    exp: i64,
}

const CHALLENGE_MINUTES: i64 = 5;

/// A user's two-factor record (#206)
#[derive(Debug, Default, Clone)]
pub struct TwoFactor {
    /// The secret in use (encrypted); None when 2FA is off
    pub secret: Option<String>,
    /// A secret being set up, not confirmed yet (encrypted)
    pub pending: Option<String>,
    /// Hashes of the recovery codes not used yet
    pub recovery: Vec<String>,
    /// Time step of the last accepted code (a code works once)
    pub last_step: i64,
}

impl TwoFactor {
    pub fn enabled(&self) -> bool {
        self.secret.is_some()
    }
}

fn default_allowed_roots_claims() -> Option<String> {
    Some("[\"*\"]".to_string())
}

pub struct PooledReadConn {
    conn: Option<Connection>,
    pool: Arc<Mutex<Vec<Connection>>>,
}

impl std::ops::Deref for PooledReadConn {
    type Target = Connection;
    fn deref(&self) -> &Self::Target {
        self.conn.as_ref().expect("Pooled connection must exist")
    }
}

impl Drop for PooledReadConn {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            if let Ok(mut pool) = self.pool.lock() {
                if pool.len() < 16 {
                    pool.push(conn);
                }
            }
        }
    }
}

pub enum ReadConnGuard<'a> {
    Pooled(PooledReadConn),
    Locked(std::sync::MutexGuard<'a, Connection>),
}

impl<'a> std::ops::Deref for ReadConnGuard<'a> {
    type Target = Connection;
    fn deref(&self) -> &Self::Target {
        match self {
            ReadConnGuard::Pooled(p) => p.deref(),
            ReadConnGuard::Locked(l) => l.deref(),
        }
    }
}

/// What the node-local login signing secret is derived for. On Windows it includes a random
/// part kept in the database, made once: a key file copied while older all-users installs left
/// it open to every account no longer helps to make logins (everyone signs in again once).
fn login_signing_purpose(conn: &Connection) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    #[cfg(windows)]
    {
        let salt: Option<String> = conn
            .query_row("SELECT value FROM security_settings WHERE key = 'login_signing_salt'", [], |row| row.get(0))
            .optional()?;
        let salt = match salt {
            Some(s) if !s.trim().is_empty() => s,
            _ => {
                use rand::RngCore;
                let mut bytes = [0u8; 32];
                rand::rngs::OsRng.fill_bytes(&mut bytes);
                let fresh = hex::encode(bytes);
                conn.execute(
                    "INSERT INTO security_settings (key, value) VALUES ('login_signing_salt', ?1)
                     ON CONFLICT(key) DO UPDATE SET value = ?1",
                    params![fresh],
                )?;
                tracing::warn!("Login signing was renewed; everyone signs in again once and API tokens made before must be recreated.");
                fresh
            }
        };
        Ok(format!("login-signing:{}", salt))
    }
    #[cfg(not(windows))]
    {
        // Set once the Fleet key was changed on this machine (it signs with a new key since)
        let salt: Option<String> = conn
            .query_row("SELECT value FROM security_settings WHERE key = 'login_signing_salt'", [], |row| row.get(0))
            .optional()?;
        Ok(match salt {
            Some(s) if !s.trim().is_empty() => format!("login-signing:{}", s),
            _ => "login-signing".to_string(),
        })
    }
}

/// A new signing key for this machine, not in use yet: (what to store, the key). See
/// `AuthManager::use_own_new_key`.
pub fn new_own_signing_key() -> Result<(String, String), String> {
    use rand::RngCore;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let salt = hex::encode(bytes);
    // Derived from the key file, like the first key, so the database never holds it; without a
    // key file the random value itself is the key (kept in the database, as before)
    let key = crate::secrets::derived_secret(&format!("login-signing:{}", salt)).unwrap_or_else(|| salt.clone());
    if key.len() < 32 {
        return Err("Brum could not make a new key".into());
    }
    Ok((salt, key))
}

/// The rules every new password of a Brum account must follow (#205): long enough, not the
/// account name, and not the password it replaces. Passwords already in use keep working.
pub fn check_password_policy(password: &str, username: &str, previous: Option<&str>, min_length: usize) -> Result<(), String> {
    if password.chars().count() < min_length {
        return Err(format!("Password must be at least {} characters", min_length));
    }
    if password.trim().eq_ignore_ascii_case(username.trim()) {
        return Err("Password must not be the username".into());
    }
    if previous == Some(password) {
        return Err("New password must differ from the current one".into());
    }
    Ok(())
}

/// Accounts whose password Brum does not keep: the computer's own accounts (Linux, Windows)
/// and single sign-on accounts. Their password is changed where it is managed.
pub fn password_managed_elsewhere(user: &User) -> bool {
    user.is_pam || matches!(user.auth_source.as_deref(), Some("pam" | "windows" | "oidc"))
}

/// A made-up 20-character password for the built-in admin.
pub fn generate_admin_password() -> String {
    use rand::Rng;
    let charset: &[u8] = b"abcdefghjkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789!@#$%^&*";
    let mut rng = rand::rngs::OsRng;
    (0..20)
        .map(|_| charset[rng.gen_range(0..charset.len())] as char)
        .collect()
}

/// Where the first-login note is, if it is still there.
pub fn first_login_note_path(db_path: &str) -> Option<std::path::PathBuf> {
    crate::logging::credentials_note_dir(db_path)
        .map(|d| d.join("initial_admin_credentials.txt"))
        .filter(|p| p.is_file())
}

pub struct AuthManager {
    db: Arc<Mutex<Connection>>,
    read_pool: Arc<Mutex<Vec<Connection>>>,
    user_status_cache: Arc<Mutex<HashMap<String, (String, bool, i64, Instant)>>>,
    /// This machine's own home folder and allowed folders per account (#193), cached with the status
    user_scope_cache: Arc<Mutex<HashMap<String, (Option<String>, Option<String>)>>>,
    /// #198: where a Fleet login name is linked to an account here: (account, is system account)
    fleet_link_cache: Arc<Mutex<HashMap<String, FleetLinkHit>>>,
    /// #198: logins already written to the Activity Log as linked, so each is written once
    fleet_link_logged: Arc<Mutex<std::collections::HashSet<String>>>,
    db_path: String,
    /// The key logins are signed with. It can change while Brum runs (a Fleet key change).
    jwt_secret: std::sync::RwLock<String>,
    /// On a machine that joined a Fleet: the next Fleet key, handed over by the main Brum and
    /// waiting for its go-ahead (see `crate::tools::fleet_key`)
    pending_secret: std::sync::RwLock<Option<String>>,
    /// Sign-in and locking rules and the live state of this machine's logins (#206)
    sessions: session::Tracker,
    auth_mode: String,
    #[allow(dead_code)]
    pam_service: String,
    cached_pam_service: Arc<std::sync::RwLock<Option<String>>>,
    /// This machine's own random id, stamped into the logins it makes
    machine_id: String,
}

/// #198: a cached link lookup: (linked account and whether it is a system account, when looked up)
type FleetLinkHit = (Option<(String, bool)>, Instant);

pub fn sanitize_roots_json(roots_opt: Option<&str>, role: &str) -> String {
    if let Some(r_str) = roots_opt {
        if let Ok(vec) = serde_json::from_str::<Vec<String>>(r_str) {
            let clean: Vec<String> = vec.into_iter().filter(|s| !s.trim().is_empty()).collect();
            return serde_json::to_string(&clean).unwrap_or_else(|_| "[]".to_string());
        }
        r_str.to_string()
    } else if role.eq_ignore_ascii_case("admin") {
        "[\"*\"]".to_string()
    } else {
        "[]".to_string()
    }
}

impl AuthManager {
    pub fn new(
        db_path: &str,
        jwt_secret: &str,
        session_hours: u64,
        auth_mode: &str,
        pam_service: &str,
        default_admin_user: &str,
        default_admin_pass: &str,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        if let Some(parent) = std::path::Path::new(db_path).parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
                // All-users Windows install: data left in the install folder by earlier versions
                // moves to the shared data folder, which is kept away from other accounts
                crate::win_perms::move_install_folder_data(std::path::Path::new(db_path));
                crate::win_perms::secure_shared_data_dir(parent);
            }
        }
        let conn = Connection::open(db_path)?;
        crate::secrets::init(db_path);
        if let Some(note) = first_login_note_path(db_path) {
            let _ = crate::win_perms::restrict_file_to_owner(&note);
        }

        // High-performance SQLite concurrency and memory pragmas
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -16000;
             PRAGMA busy_timeout = 5000;",
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS users (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                username TEXT UNIQUE NOT NULL,
                password_hash TEXT NOT NULL,
                role TEXT NOT NULL DEFAULT 'user',
                home_dir TEXT NOT NULL DEFAULT '/',
                nickname TEXT,
                full_name TEXT,
                bio TEXT,
                email TEXT,
                avatar_url TEXT,
                allowed_services TEXT DEFAULT '[\"*\"]',
                allowed_roots TEXT DEFAULT '[\"*\"]',
                can_install_plugins INTEGER DEFAULT 0,
                allowed_plugins TEXT DEFAULT '[\"*\"]',
                blocked_plugins TEXT DEFAULT '[]',
                is_pam INTEGER DEFAULT 0,
                is_disabled INTEGER DEFAULT 0,
                shell TEXT,
                created_at TEXT NOT NULL
            )",
            [],
        )?;
        let _ = conn.execute("ALTER TABLE users ADD COLUMN full_name TEXT", []);
        let _ = conn.execute("ALTER TABLE users ADD COLUMN bio TEXT", []);
        // #205: the account must choose a new password at its next sign-in
        let _ = conn.execute("ALTER TABLE users ADD COLUMN must_change_password INTEGER DEFAULT 0", []);

        conn.execute(
            "CREATE TABLE IF NOT EXISTS global_mounts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                protocol TEXT NOT NULL,
                target_uri TEXT NOT NULL,
                options_json TEXT DEFAULT '{}',
                allowed_users TEXT DEFAULT '[\"*\"]',
                created_at TEXT NOT NULL
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS bookmarks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                username TEXT NOT NULL,
                name TEXT NOT NULL,
                protocol TEXT NOT NULL,
                path TEXT NOT NULL,
                password TEXT,
                created_at TEXT NOT NULL
            )",
            [],
        )?;

        // Kept apart from `users` so a deleted and re-created account doesn't revive old logins
        conn.execute(
            "CREATE TABLE IF NOT EXISTS session_generations (
                username TEXT PRIMARY KEY,
                generation INTEGER NOT NULL DEFAULT 0
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS revoked_sessions (
                sid TEXT PRIMARY KEY,
                expires_at INTEGER NOT NULL
            )",
            [],
        )?;

        // Two-factor authentication (#206), for Brum accounts and Linux/Windows accounts alike
        conn.execute(
            "CREATE TABLE IF NOT EXISTS two_factor (
                username TEXT PRIMARY KEY,
                secret TEXT,
                pending TEXT,
                recovery TEXT NOT NULL DEFAULT '[]',
                last_step INTEGER NOT NULL DEFAULT 0,
                enabled_at INTEGER
            )",
            [],
        )?;

        // Browsers that may skip the 2FA code for a while ("remember this device", #206). Only a
        // fingerprint of the browser's key is kept; the key lives in a protected cookie.
        conn.execute(
            "CREATE TABLE IF NOT EXISTS trusted_devices (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                username TEXT NOT NULL,
                key_hash TEXT NOT NULL UNIQUE,
                label TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                last_used_at INTEGER NOT NULL,
                session_gen INTEGER NOT NULL
            )",
            [],
        )?;

        // Codes that confirm an email address (#207): one pending code per account, hashed
        conn.execute(
            "CREATE TABLE IF NOT EXISTS email_codes (
                username TEXT PRIMARY KEY,
                email TEXT NOT NULL,
                code_hash TEXT NOT NULL,
                expires_at INTEGER NOT NULL,
                tries INTEGER NOT NULL DEFAULT 0
            )",
            [],
        )?;

        // Open password reset links (#207): only a hash of each link's secret is kept
        conn.execute(
            "CREATE TABLE IF NOT EXISTS password_resets (
                token_hash TEXT PRIMARY KEY,
                username TEXT NOT NULL,
                purpose TEXT NOT NULL,
                expires_at INTEGER NOT NULL,
                created_at INTEGER NOT NULL
            )",
            [],
        )?;

        // Locked logins (#206): kept so a restart does not unlock them
        conn.execute(
            "CREATE TABLE IF NOT EXISTS locked_sessions (
                sid TEXT PRIMARY KEY,
                expires_at INTEGER NOT NULL
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS security_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            )",
            [],
        )?;

        // Server-wide settings the admin changes in the web page (key/value)
        conn.execute(
            "CREATE TABLE IF NOT EXISTS server_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS shares (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                token TEXT UNIQUE NOT NULL,
                path TEXT NOT NULL,
                name TEXT NOT NULL,
                is_dir INTEGER NOT NULL DEFAULT 0,
                allow_upload INTEGER NOT NULL DEFAULT 0,
                allow_view INTEGER NOT NULL DEFAULT 1,
                allow_download INTEGER NOT NULL DEFAULT 1,
                password_hash TEXT,
                expires_at TEXT,
                created_by TEXT NOT NULL,
                created_at TEXT NOT NULL,
                download_count INTEGER NOT NULL DEFAULT 0,
                max_downloads INTEGER NOT NULL DEFAULT 0,
                allowed_emails TEXT,
                require_email INTEGER NOT NULL DEFAULT 0,
                watermark_enabled INTEGER NOT NULL DEFAULT 0,
                watermark_text TEXT,
                status TEXT NOT NULL DEFAULT 'active'
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS share_access_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                share_id INTEGER NOT NULL,
                token TEXT NOT NULL,
                visitor_email TEXT,
                ip_address TEXT NOT NULL,
                user_agent TEXT,
                action TEXT NOT NULL,
                target_file TEXT,
                accessed_at TEXT NOT NULL,
                FOREIGN KEY(share_id) REFERENCES shares(id) ON DELETE CASCADE
            )",
            [],
        )?;
        let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_share_logs_token ON share_access_logs (token)", []);
        let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_share_logs_share_id ON share_access_logs (share_id)", []);

        // #198: Fleet login names from other machines that act as an account here
        conn.execute(
            "CREATE TABLE IF NOT EXISTS fleet_name_links (
                fleet_name TEXT PRIMARY KEY COLLATE NOCASE,
                username TEXT NOT NULL,
                created_at INTEGER NOT NULL
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS user_preferences (
                username TEXT PRIMARY KEY,
                preferences_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            )",
            [],
        )?;
        // #196 step 5: when each setting was last changed (unix milliseconds, JSON object; "*" is
        // the time the whole copy started), so the newest change wins between Fleet machines
        let _ = conn.execute("ALTER TABLE user_preferences ADD COLUMN key_times TEXT", []);
        // When an account last went back to Brum's defaults here: older settings from other
        // machines are not brought back over the reset
        conn.execute(
            "CREATE TABLE IF NOT EXISTS preference_resets (
                username TEXT PRIMARY KEY,
                reset_at INTEGER NOT NULL
            )",
            [],
        )?;

        crate::tools::tetrion::migrate_legacy_scores_table(&conn);
        conn.execute(
            "CREATE TABLE IF NOT EXISTS tetrion_scores (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                username TEXT NOT NULL,
                player_name TEXT NOT NULL,
                score INTEGER NOT NULL,
                lines_cleared INTEGER NOT NULL,
                level INTEGER NOT NULL,
                duration_seconds INTEGER NOT NULL DEFAULT 0,
                mode TEXT NOT NULL DEFAULT 'marathon',
                created_at TEXT NOT NULL
            )",
            [],
        )?;
        let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_tetrion_scores ON tetrion_scores (score DESC)", []);
        let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_tetrion_user ON tetrion_scores (username)", []);

        conn.execute(
            "CREATE TABLE IF NOT EXISTS api_tokens (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                username TEXT NOT NULL,
                token_prefix TEXT NOT NULL,
                role TEXT NOT NULL,
                allowed_roots TEXT DEFAULT '[\"*\"]',
                expires_at INTEGER,
                created_at INTEGER NOT NULL,
                last_used_at INTEGER
            )",
            [],
        )?;
        let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_api_tokens_user ON api_tokens (username)", []);

        conn.execute(
            "CREATE TABLE IF NOT EXISTS db_notes (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                username TEXT NOT NULL,
                title TEXT NOT NULL,
                content TEXT NOT NULL DEFAULT '',
                category TEXT NOT NULL DEFAULT 'General',
                section TEXT NOT NULL DEFAULT 'Default',
                tags TEXT DEFAULT '[]',
                is_pinned INTEGER NOT NULL DEFAULT 0,
                is_archived INTEGER NOT NULL DEFAULT 0,
                is_encrypted INTEGER NOT NULL DEFAULT 0,
                color TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            )",
            [],
        )?;
        let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_db_notes_user ON db_notes (username)", []);
        let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_db_notes_updated ON db_notes (updated_at DESC)", []);
        let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_db_notes_category ON db_notes (category)", []);

        conn.execute(
            "CREATE TABLE IF NOT EXISTS db_note_attachments (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                note_id INTEGER,
                username TEXT NOT NULL,
                filename TEXT NOT NULL,
                mime_type TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                storage_path TEXT NOT NULL,
                sha256 TEXT,
                created_at TEXT NOT NULL,
                FOREIGN KEY(note_id) REFERENCES db_notes(id) ON DELETE CASCADE
            )",
            [],
        )?;
        let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_db_note_attachments_note ON db_note_attachments (note_id)", []);
        let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_db_note_attachments_user ON db_note_attachments (username)", []);

        // Safe migrations for newly added columns
        let _ = conn.execute("ALTER TABLE users ADD COLUMN nickname TEXT", []);
        let _ = conn.execute("ALTER TABLE users ADD COLUMN email TEXT", []);
        let _ = conn.execute("ALTER TABLE users ADD COLUMN avatar_url TEXT", []);
        let _ = conn.execute("ALTER TABLE users ADD COLUMN allowed_services TEXT DEFAULT '[\"*\"]'", []);
        let _ = conn.execute("ALTER TABLE users ADD COLUMN allowed_roots TEXT DEFAULT '[\"*\"]'", []);
        let _ = conn.execute("ALTER TABLE users ADD COLUMN is_pam INTEGER DEFAULT 0", []);
        let _ = conn.execute("ALTER TABLE users ADD COLUMN is_disabled INTEGER DEFAULT 0", []);
        // #207: addresses saved before confirming existed count as confirmed
        let _ = conn.execute("ALTER TABLE users ADD COLUMN email_confirmed INTEGER DEFAULT 1", []);
        let _ = conn.execute("ALTER TABLE users ADD COLUMN can_install_plugins INTEGER DEFAULT 0", []);
        let _ = conn.execute("ALTER TABLE users ADD COLUMN allowed_plugins TEXT DEFAULT '[\"*\"]'", []);
        let _ = conn.execute("ALTER TABLE users ADD COLUMN blocked_plugins TEXT DEFAULT '[]'", []);
        let _ = conn.execute("ALTER TABLE users ADD COLUMN shell TEXT", []);

        let _ = conn.execute("ALTER TABLE shares ADD COLUMN allow_view INTEGER DEFAULT 1", []);
        let _ = conn.execute("ALTER TABLE shares ADD COLUMN allow_download INTEGER DEFAULT 1", []);
        let _ = conn.execute("ALTER TABLE shares ADD COLUMN allowed_emails TEXT", []);
        let _ = conn.execute("ALTER TABLE shares ADD COLUMN require_email INTEGER DEFAULT 0", []);
        let _ = conn.execute("ALTER TABLE shares ADD COLUMN watermark_enabled INTEGER DEFAULT 0", []);
        let _ = conn.execute("ALTER TABLE shares ADD COLUMN watermark_text TEXT", []);
        let _ = conn.execute("ALTER TABLE shares ADD COLUMN status TEXT DEFAULT 'active'", []);

        seal_stored_secrets(&conn);

        // Login signing secret: the configured one (see ConfigManager, which logs its source at
        // start-up), else derived from the key file
        let effective_jwt_secret: String = if jwt_secret.trim().is_empty() || jwt_secret == crate::config::DEFAULT_JWT_SECRET {
            // Check if /etc/brum/brum.env exists on disk but was empty or commented out
            #[cfg(unix)]
            {
                for env_candidate in &["/etc/brum/brum.env", "/etc/default/brum"] {
                    if let Ok(content) = std::fs::read_to_string(env_candidate) {
                        let has_active_secret = content.lines().any(|l| {
                            let trimmed = l.trim();
                            !trimmed.starts_with('#')
                                && (trimmed.contains("BRUM_JWT_SECRET=") || trimmed.contains("BRUM_JWT_SECRET_FILE="))
                                && !trimmed.ends_with("=\"\"")
                        });
                        if !has_active_secret {
                            tracing::warn!("{} detected, but contains no active BRUM_JWT_SECRET assignment.", env_candidate);
                        }
                    }
                }
            }

            // Derived from the key file, so the database never holds it; an older copy in the
            // database is removed (sessions from before log in again once)
            // A machine that joined a Fleet with a pairing code signs with the Fleet's secret
            if let Some(joined) = crate::tools::pairing::joined_secret(db_path) {
                info!("Login signing secret: from {} (this machine joined a Fleet)", crate::tools::pairing::SECRET_FILE);
                joined
            } else if let Some(derived) = crate::secrets::derived_secret(&login_signing_purpose(&conn)?) {
                let removed = conn.execute("DELETE FROM security_settings WHERE key = 'jwt_secret'", []).unwrap_or(0);
                if removed > 0 {
                    tracing::warn!("Login signing now uses brum-secrets.key; everyone signs in again once.");
                }
                derived
            } else {
            let stored_secret: Option<String> = conn.query_row(
                "SELECT value FROM security_settings WHERE key = 'jwt_secret'",
                [],
                |row| row.get(0),
            ).optional()?;

            match stored_secret {
                Some(s) if !s.trim().is_empty() => {
                    info!("No cluster secret configured (BRUM_JWT_SECRET, BRUM_JWT_SECRET_FILE, jwt_secret or jwt_secret_file); running with node-local persisted secret (standalone mode).");
                    s
                }
                _ => {
                    use rand::RngCore;
                    let mut key_bytes = [0u8; 32];
                    rand::rngs::OsRng.fill_bytes(&mut key_bytes);
                    let gen_secret = hex::encode(key_bytes);
                    conn.execute(
                        "INSERT INTO security_settings (key, value) VALUES ('jwt_secret', ?1)
                         ON CONFLICT(key) DO UPDATE SET value = ?1",
                        params![gen_secret],
                    )?;
                    info!("Generated new 256-bit node-local JWT secret. For fleet trust, configure identical BRUM_JWT_SECRET in /etc/brum/brum.env.");
                    gen_secret
                }
            }
            }
        } else {
            jwt_secret.to_string()
        };

        let machine_id = Self::load_machine_id(&conn)?;
        let rules = session::SessionRules {
            login_hours: session_hours.clamp(1, session::MAX_LOGIN_HOURS),
            ..Self::read_session_rules(&conn)
        };
        conn.execute("DELETE FROM locked_sessions WHERE expires_at < ?1", params![Utc::now().timestamp()])?;
        let locked: Vec<String> = {
            let mut stmt = conn.prepare("SELECT sid FROM locked_sessions")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            rows.filter_map(Result::ok).collect()
        };
        let auth = Self {
            db: Arc::new(Mutex::new(conn)),
            read_pool: Arc::new(Mutex::new(Vec::new())),
            user_status_cache: Arc::new(Mutex::new(HashMap::new())),
            user_scope_cache: Arc::new(Mutex::new(HashMap::new())),
            fleet_link_cache: Arc::new(Mutex::new(HashMap::new())),
            fleet_link_logged: Arc::new(Mutex::new(std::collections::HashSet::new())),
            db_path: db_path.to_string(),
            pending_secret: std::sync::RwLock::new(crate::tools::fleet_key::load_next(db_path)),
            jwt_secret: std::sync::RwLock::new(effective_jwt_secret),
            sessions: session::Tracker::new(rules, locked),
            auth_mode: auth_mode.to_string(),
            pam_service: pam_service.to_string(),
            cached_pam_service: Arc::new(std::sync::RwLock::new(None)),
            machine_id,
        };

        // Seed default admin user if database is empty
        if auth.count_users()? == 0 {
            #[cfg(windows)]
            let def_home = dirs::home_dir()
                .filter(|p| !p.to_string_lossy().eq_ignore_ascii_case("C:\\") && !p.to_string_lossy().eq_ignore_ascii_case("C:/"))
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| format!("C:\\Users\\{}", default_admin_user));
            #[cfg(not(windows))]
            let def_home = dirs::home_dir()
                .filter(|p| p != std::path::Path::new("/"))
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| format!("/home/{}", default_admin_user));

            let (effective_admin_pass, is_generated_pass) = if default_admin_pass.trim().is_empty() || default_admin_pass == "brum" {
                (generate_admin_password(), true)
            } else {
                (default_admin_pass.to_string(), false)
            };

            auth.create_user(default_admin_user, &effective_admin_pass, "admin", &def_home, Some("[\"*\"]"))?;

            if is_generated_pass {
                // A password that was shown on the screen and written to a file is replaced at first sign-in (#205)
                auth.set_must_change_password(default_admin_user, true)?;
                // The password goes to the screen and the one-time note only, never into the log files
                let note = crate::logging::credentials_note_dir(db_path)
                    .and_then(|dir| crate::logging::write_initial_admin_credentials(&dir, default_admin_user, &effective_admin_pass).ok())
                    .map(|p| std::fs::canonicalize(&p).unwrap_or(p));
                println!("\n================================================================================");
                println!(" 🛡️  FIRST ADMIN LOGIN");
                println!("    Username : {}", default_admin_user);
                println!("    Password : {}", effective_admin_pass);
                if let Some(p) = &note {
                    println!("    Saved in : {}", p.display());
                }
                println!("    Brum asks for a new password when you first sign in.");
                if note.is_some() {
                    println!("    The file is removed once you do.");
                }
                println!("================================================================================\n");
                match &note {
                    Some(p) => info!("Created the first admin login '{}'. Its password is in: {}", default_admin_user, p.display()),
                    None => info!("Created the first admin login '{}'; its password is shown above", default_admin_user),
                }
            } else {
                info!("Created the first admin login '{}' with default_admin_pass from config.toml", default_admin_user);
            }
        } else {
            auth.log_first_login_reminders(default_admin_user, default_admin_pass);
        }

        Ok(auth)
    }

    /// On a later start: say where the first-login note still is, and explain when
    /// the config.toml admin password no longer matches (it only applies on first start).
    fn log_first_login_reminders(&self, admin_user: &str, config_pass: &str) {
        if let Some(note) = first_login_note_path(&self.db_path) {
            info!(
                "The first admin password for '{}' is still in: {} (removed once a new password is chosen)",
                admin_user,
                std::fs::canonicalize(&note).unwrap_or(note.clone()).display()
            );
        }
        if config_pass.trim().is_empty() || config_pass == "brum" {
            return;
        }
        let hash: Option<String> = self.db.lock().ok().and_then(|conn| {
            conn.query_row(
                "SELECT password_hash FROM users WHERE username = ?1",
                params![admin_user],
                |row| row.get(0),
            ).optional().ok().flatten()
        });
        let matches = hash
            .as_deref()
            .and_then(|h| PasswordHash::new(h).ok())
            .map(|h| Argon2::default().verify_password(config_pass.as_bytes(), &h).is_ok())
            .unwrap_or(false);
        if !matches {
            info!(
                "default_admin_pass in config.toml is not the password '{}' uses now. It only applies on the very first start; to set a new one, run: brum reset-admin-password",
                admin_user
            );
        }
    }

    /// Gives the built-in admin a new made-up password (creating the account if it is gone),
    /// writes it to the first-login note next to the database and returns it.
    pub fn reset_admin_password(&self, admin_user: &str) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        let pass = generate_admin_password();
        let existing = self.get_user_by_username(admin_user)?;
        match existing {
            Some(u) if u.is_pam => {
                return Err(format!("'{}' is a system account; change its password in the operating system instead", admin_user).into());
            }
            Some(_) => {
                self.update_user_password(admin_user, &pass)?;
                // A disabled admin could not use the new password
                let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
                conn.execute("UPDATE users SET is_disabled = 0, role = 'admin' WHERE username = ?1", params![admin_user])?;
            }
            None => {
                #[cfg(windows)]
                let home = format!("C:\\Users\\{}", admin_user);
                #[cfg(not(windows))]
                let home = format!("/home/{}", admin_user);
                let home = dirs::home_dir().map(|p| p.to_string_lossy().to_string()).unwrap_or(home);
                self.create_user(admin_user, &pass, "admin", &home, Some("[\"*\"]"))?;
            }
        }
        // Shown on the screen and written to a file: chosen anew at the next sign-in (#205)
        self.set_must_change_password(admin_user, true)?;
        if let Some(note_dir) = crate::logging::credentials_note_dir(&self.db_path) {
            crate::logging::write_initial_admin_credentials(&note_dir, admin_user, &pass)?;
        }
        info!("Password for built-in admin '{}' was reset from the command line", admin_user);
        Ok(pass)
    }

    pub fn get_read_conn(&self) -> Result<ReadConnGuard<'_>, Box<dyn std::error::Error + Send + Sync>> {
        if self.db_path == ":memory:" || self.db_path.is_empty() {
            let guard = self.db.lock().map_err(|_| "DB lock poisoned")?;
            return Ok(ReadConnGuard::Locked(guard));
        }

        let mut pool = self.read_pool.lock().map_err(|_| "Read pool lock poisoned")?;
        if let Some(conn) = pool.pop() {
            Ok(ReadConnGuard::Pooled(PooledReadConn {
                conn: Some(conn),
                pool: self.read_pool.clone(),
            }))
        } else {
            let conn = Connection::open(&self.db_path)?;
            conn.execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 PRAGMA temp_store = MEMORY;
                 PRAGMA cache_size = -8000;
                 PRAGMA busy_timeout = 5000;
                 PRAGMA query_only = ON;",
            )?;
            Ok(ReadConnGuard::Pooled(PooledReadConn {
                conn: Some(conn),
                pool: self.read_pool.clone(),
            }))
        }
    }

    pub fn count_users(&self) -> Result<usize, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.get_read_conn()?;
        let mut stmt = conn.prepare("SELECT COUNT(*) FROM users")?;
        let count: i64 = stmt.query_row([], |row| row.get(0))?;
        Ok(count as usize)
    }

    pub fn invalidate_user_cache(&self, username: &str) {
        if let Ok(mut cache) = self.user_status_cache.lock() {
            cache.remove(username);
        }
        if let Ok(mut cache) = self.user_scope_cache.lock() {
            cache.remove(username);
        }
    }

    pub fn invalidate_user_cache_all(&self) {
        if let Ok(mut cache) = self.user_status_cache.lock() {
            cache.clear();
        }
        if let Ok(mut cache) = self.user_scope_cache.lock() {
            cache.clear();
        }
    }

    /// This machine's random id, made once and kept in the database
    fn load_machine_id(conn: &Connection) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        let stored: Option<String> = conn.query_row(
            "SELECT value FROM security_settings WHERE key = 'machine_id'",
            [],
            |row| row.get(0),
        ).optional()?;
        if let Some(id) = stored.filter(|v| !v.trim().is_empty()) {
            return Ok(id);
        }
        use rand::RngCore;
        let mut bytes = [0u8; 16];
        rand::rngs::OsRng.fill_bytes(&mut bytes);
        let id = hex::encode(bytes);
        conn.execute(
            "INSERT INTO security_settings (key, value) VALUES ('machine_id', ?1) ON CONFLICT(key) DO UPDATE SET value = ?1",
            params![id],
        )?;
        Ok(id)
    }

    fn session_generation(&self, username: &str) -> Result<i64, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.get_read_conn()?;
        let generation: Option<i64> = conn.query_row(
            "SELECT generation FROM session_generations WHERE username = ?1",
            params![username],
            |row| row.get(0),
        ).optional()?;
        Ok(generation.unwrap_or(0))
    }

    /// Ends every login the user has (API tokens are revoked separately)
    pub fn end_all_sessions(&self, username: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        {
            let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
            Self::bump_session_generation(&conn, username)?;
        }
        self.invalidate_user_cache(username);
        Ok(())
    }

    fn bump_session_generation(conn: &Connection, username: &str) -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO session_generations (username, generation) VALUES (?1, 1)
             ON CONFLICT(username) DO UPDATE SET generation = generation + 1",
            params![username],
        )
    }

    /// Ends one login, e.g. on logout. The record is dropped once the login would have expired anyway.
    pub fn revoke_session(&self, claims: &Claims) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let Some(ref sid) = claims.sid else { return Ok(()) };
        self.sessions.forget(sid);
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute("DELETE FROM locked_sessions WHERE sid = ?1", params![sid])?;
        conn.execute("DELETE FROM revoked_sessions WHERE expires_at < ?1", params![Utc::now().timestamp()])?;
        conn.execute(
            "INSERT OR IGNORE INTO revoked_sessions (sid, expires_at) VALUES (?1, ?2)",
            params![sid, claims.exp],
        )?;
        Ok(())
    }

    fn is_session_revoked(&self, sid: &str) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.get_read_conn()?;
        let found: Option<i64> = conn.query_row(
            "SELECT 1 FROM revoked_sessions WHERE sid = ?1",
            params![sid],
            |row| row.get(0),
        ).optional()?;
        Ok(found.is_some())
    }

    /// The secret logins are signed with; handed to a machine that joins with a pairing code
    pub fn signing_secret(&self) -> String {
        self.key()
    }

    fn key(&self) -> String {
        self.jwt_secret.read().map(|k| k.clone()).unwrap_or_default()
    }

    /// Switches to a new signing key at once: every login signed with the old one stops working
    pub fn set_signing_secret(&self, key: &str) {
        if let Ok(mut k) = self.jwt_secret.write() {
            *k = key.to_string();
        }
        if let Ok(mut c) = self.user_status_cache.lock() {
            c.clear();
        }
    }

    /// The main Brum (or a machine on its own) starts signing with the new key from
    /// `new_own_signing_key`, now and after restarts
    pub fn use_own_new_key(&self, salt: &str, key: &str) -> Result<(), String> {
        {
            let conn = self.db.lock().map_err(|_| "DB lock poisoned".to_string())?;
            let derived = crate::secrets::derived_secret(&format!("login-signing:{}", salt)).is_some();
            let row = if derived { "login_signing_salt" } else { "jwt_secret" };
            conn.execute(
                "INSERT INTO security_settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
                params![row, salt],
            )
            .map_err(|e| e.to_string())?;
            conn.execute(
                "INSERT INTO security_settings (key, value) VALUES ('fleet_key_changed_at', ?1) ON CONFLICT(key) DO UPDATE SET value = ?1",
                params![Utc::now().timestamp().to_string()],
            )
            .map_err(|e| e.to_string())?;
            // Every machine removed before is locked out now
            conn.execute("DELETE FROM security_settings WHERE key = 'fleet_removed_unlocked'", []).map_err(|e| e.to_string())?;
        }
        self.set_signing_secret(key);
        Ok(())
    }

    /// Machines taken off the Fleet list that still hold the Fleet key: (name, when), until
    /// the key is changed
    pub fn removed_unlocked(&self) -> Vec<(String, i64)> {
        let Ok(conn) = self.get_read_conn() else { return Vec::new() };
        conn.query_row("SELECT value FROM security_settings WHERE key = 'fleet_removed_unlocked'", [], |r| r.get::<_, String>(0))
            .optional()
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default()
    }

    fn save_removed_unlocked(&self, list: &[(String, i64)]) {
        if let Ok(conn) = self.db.lock() {
            let _ = conn.execute(
                "INSERT INTO security_settings (key, value) VALUES ('fleet_removed_unlocked', ?1) ON CONFLICT(key) DO UPDATE SET value = ?1",
                params![serde_json::to_string(list).unwrap_or_else(|_| "[]".into())],
            );
        }
    }

    /// A machine that holds the Fleet key was taken off the list without a key change
    pub fn note_removed_unlocked(&self, name: &str) {
        let mut list = self.removed_unlocked();
        list.retain(|(n, _)| n != name);
        list.push((name.to_string(), Utc::now().timestamp()));
        self.save_removed_unlocked(&list);
    }

    /// The machine joined again with a code, so it belongs to the Fleet once more
    pub fn forget_removed_unlocked(&self, name: &str) {
        let mut list = self.removed_unlocked();
        let before = list.len();
        list.retain(|(n, _)| n != name);
        if list.len() != before {
            self.save_removed_unlocked(&list);
        }
    }

    /// When this machine's Fleet key was last changed (seconds), if ever
    pub fn fleet_key_changed_at(&self) -> Option<i64> {
        let conn = self.get_read_conn().ok()?;
        conn.query_row("SELECT value FROM security_settings WHERE key = 'fleet_key_changed_at'", [], |r| r.get::<_, String>(0))
            .optional()
            .ok()
            .flatten()
            .and_then(|v| v.parse().ok())
    }

    pub fn note_fleet_key_changed(&self) {
        if let Ok(conn) = self.db.lock() {
            let _ = conn.execute(
                "INSERT INTO security_settings (key, value) VALUES ('fleet_key_changed_at', ?1) ON CONFLICT(key) DO UPDATE SET value = ?1",
                params![Utc::now().timestamp().to_string()],
            );
        }
    }

    /// The next Fleet key handed over by the main Brum, not in use yet
    pub fn pending_secret(&self) -> Option<String> {
        self.pending_secret.read().ok().and_then(|p| p.clone())
    }

    pub fn set_pending_secret(&self, key: Option<String>) {
        if let Ok(mut p) = self.pending_secret.write() {
            *p = key;
        }
    }

    /// The main Brum signs with the next key: the change went through, so this machine uses it
    /// too. Returns whether it switched. Covers a go-ahead that never arrived (a network hiccup).
    fn adopt_pending_if_signed(&self, token: &str, validation: &Validation) -> bool {
        let Some(next) = self.pending_secret() else { return false };
        if decode::<Claims>(token, &DecodingKey::from_secret(next.as_bytes()), validation).is_err() {
            return false;
        }
        match crate::tools::fleet_key::adopt_next(&self.db_path) {
            Ok(()) => {
                self.set_signing_secret(&next);
                self.set_pending_secret(None);
                tracing::warn!("Fleet: the main Brum uses the new Fleet key; this machine switched to it too.");
                true
            }
            Err(e) => {
                tracing::warn!("Fleet: cannot switch to the new Fleet key: {}", e);
                false
            }
        }
    }

    pub fn db_path(&self) -> &str {
        &self.db_path
    }

    pub fn db(&self) -> Arc<Mutex<Connection>> {
        self.db.clone()
    }

    pub fn create_user(
        &self,
        username: &str,
        password: &str,
        role: &str,
        home_dir: &str,
        allowed_roots: Option<&str>,
    ) -> Result<User, Box<dyn std::error::Error + Send + Sync>> {
        let salt = SaltString::generate(&mut OsRng);
        let argon2 = Argon2::default();
        let password_hash = argon2
            .hash_password(password.as_bytes(), &salt)
            .map_err(|e| format!("Password hashing failed: {}", e))?
            .to_string();

        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let now = Utc::now().to_rfc3339();
        let roots_json = sanitize_roots_json(allowed_roots, role);

        conn.execute(
            "INSERT INTO users (username, password_hash, role, home_dir, allowed_services, allowed_roots, can_install_plugins, allowed_plugins, blocked_plugins, is_pam, is_disabled, created_at) VALUES (?1, ?2, ?3, ?4, '[\"*\"]', ?5, 0, '[\"*\"]', '[]', 0, 0, ?6)",
            params![username, password_hash, role, home_dir, roots_json, now],
        )?;

        let id = conn.last_insert_rowid();

        let mut user = User {
            id,
            username: username.to_string(),
            nickname: None,
            full_name: None,
            bio: None,
            email: None,
            avatar_url: None,
            role: role.to_string(),
            home_dir: home_dir.to_string(),
            is_pam: false,
            is_disabled: false,
            allowed_services: "[\"*\"]".to_string(),
            allowed_roots: roots_json.to_string(),
            can_install_plugins: false,
            allowed_plugins: "[\"*\"]".to_string(),
            blocked_plugins: "[]".to_string(),
            auth_source: Some("database".to_string()),
            shell: None,
        };
        user.resolve_avatar();
        self.invalidate_user_cache(username);
        Ok(user)
    }

    pub fn create_oidc_user(
        &self,
        username: &str,
        role: &str,
        home_dir: &str,
        allowed_roots: Option<&str>,
    ) -> Result<User, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let now = Utc::now().to_rfc3339();
        let roots_json = sanitize_roots_json(allowed_roots, role);

        conn.execute(
            "INSERT INTO users (username, password_hash, role, home_dir, allowed_services, allowed_roots, can_install_plugins, allowed_plugins, blocked_plugins, is_pam, is_disabled, created_at) VALUES (?1, 'OIDC_MANAGED', ?2, ?3, '[\"*\"]', ?4, 0, '[\"*\"]', '[]', 0, 0, ?5)",
            params![username, role, home_dir, roots_json, now],
        )?;

        let id = conn.last_insert_rowid();

        let mut user = User {
            id,
            username: username.to_string(),
            nickname: None,
            full_name: None,
            bio: None,
            email: None,
            avatar_url: None,
            role: role.to_string(),
            home_dir: home_dir.to_string(),
            is_pam: false,
            is_disabled: false,
            allowed_services: "[\"*\"]".to_string(),
            allowed_roots: roots_json.to_string(),
            can_install_plugins: false,
            allowed_plugins: "[\"*\"]".to_string(),
            blocked_plugins: "[]".to_string(),
            auth_source: Some("oidc".to_string()),
            shell: None,
        };
        user.resolve_avatar();
        self.invalidate_user_cache(username);
        Ok(user)
    }

    pub fn get_user_by_username(&self, username: &str) -> Result<Option<User>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.get_read_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, username, nickname, full_name, bio, email, avatar_url, role, home_dir, is_pam, is_disabled, allowed_services, allowed_roots, can_install_plugins, allowed_plugins, blocked_plugins, password_hash, shell FROM users WHERE username = ?1"
        )?;

        let user = stmt.query_row(params![username], |row| {
            let is_pam = row.get::<_, i64>(9)? != 0;
            let pass_hash: String = row.get::<_, Option<String>>(16)?.unwrap_or_default();
            let auth_source = if pass_hash == "WINDOWS_MANAGED" || (is_pam && cfg!(windows)) {
                Some("windows".to_string())
            } else if pass_hash == "OIDC_MANAGED" {
                Some("oidc".to_string())
            } else if pass_hash == "PAM_MANAGED" || is_pam {
                Some("pam".to_string())
            } else {
                Some("database".to_string())
            };

            let mut u = User {
                id: row.get(0)?,
                username: row.get(1)?,
                nickname: row.get(2)?,
                full_name: row.get(3)?,
                bio: row.get(4)?,
                email: row.get(5)?,
                avatar_url: row.get(6)?,
                role: row.get(7)?,
                home_dir: row.get(8)?,
                is_pam,
                is_disabled: row.get::<_, i64>(10)? != 0,
                allowed_services: row.get::<_, Option<String>>(11)?.unwrap_or_else(|| "[\"*\"]".to_string()),
                allowed_roots: row.get::<_, Option<String>>(12)?.unwrap_or_else(|| "[\"*\"]".to_string()),
                can_install_plugins: row.get::<_, Option<i64>>(13)?.unwrap_or(0) != 0,
                allowed_plugins: row.get::<_, Option<String>>(14)?.unwrap_or_else(|| "[\"*\"]".to_string()),
                blocked_plugins: row.get::<_, Option<String>>(15)?.unwrap_or_else(|| "[]".to_string()),
                auth_source,
                shell: row.get(17)?,
            };
            u.resolve_avatar();
            Ok(u)
        }).optional()?;

        Ok(user)
    }

    pub fn list_users(&self) -> Result<Vec<User>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.get_read_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, username, nickname, full_name, bio, email, avatar_url, role, home_dir, is_pam, is_disabled, allowed_services, allowed_roots, can_install_plugins, allowed_plugins, blocked_plugins, password_hash, shell FROM users ORDER BY username ASC"
        )?;
        let rows = stmt.query_map([], |row| {
            let is_pam = row.get::<_, i64>(9)? != 0;
            let pass_hash: String = row.get::<_, Option<String>>(16)?.unwrap_or_default();
            let auth_source = if pass_hash == "WINDOWS_MANAGED" || (is_pam && cfg!(windows)) {
                Some("windows".to_string())
            } else if pass_hash == "OIDC_MANAGED" {
                Some("oidc".to_string())
            } else if pass_hash == "PAM_MANAGED" || is_pam {
                Some("pam".to_string())
            } else {
                Some("database".to_string())
            };

            let mut u = User {
                id: row.get(0)?,
                username: row.get(1)?,
                nickname: row.get(2)?,
                full_name: row.get(3)?,
                bio: row.get(4)?,
                email: row.get(5)?,
                avatar_url: row.get(6)?,
                role: row.get(7)?,
                home_dir: row.get(8)?,
                is_pam,
                is_disabled: row.get::<_, i64>(10)? != 0,
                allowed_services: row.get::<_, Option<String>>(11)?.unwrap_or_else(|| "[\"*\"]".to_string()),
                allowed_roots: row.get::<_, Option<String>>(12)?.unwrap_or_else(|| "[\"*\"]".to_string()),
                can_install_plugins: row.get::<_, Option<i64>>(13)?.unwrap_or(0) != 0,
                allowed_plugins: row.get::<_, Option<String>>(14)?.unwrap_or_else(|| "[\"*\"]".to_string()),
                blocked_plugins: row.get::<_, Option<String>>(15)?.unwrap_or_else(|| "[]".to_string()),
                auth_source,
                shell: row.get(17)?,
            };
            u.resolve_avatar();
            Ok(u)
        })?;

        let mut users = Vec::new();
        for user in rows {
            users.push(user?);
        }
        Ok(users)
    }

    pub fn sync_pam_user_to_db(
        &self,
        username: &str,
        role: &str,
        home_dir: &str,
    ) -> Result<User, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let now = Utc::now().to_rfc3339();
        let default_hash = if cfg!(windows) { "WINDOWS_MANAGED" } else { "PAM_MANAGED" };

        conn.execute(
            "INSERT INTO users (username, password_hash, role, home_dir, nickname, allowed_services, allowed_roots, is_pam, is_disabled, created_at)
             VALUES (?1, ?2, ?3, ?4, ?1, '[\"*\"]', '[\"*\"]', 1, 0, ?5)
             ON CONFLICT(username) DO UPDATE SET is_pam = 1",
            params![username, default_hash, role, home_dir, now],
        )?;

        drop(conn);
        self.invalidate_user_cache(username);
        let mut user = self.get_user_by_username(username)?
            .ok_or_else(|| format!("Failed to retrieve synced PAM user"))?;
        user.resolve_avatar();
        Ok(user)
    }

    pub fn update_user_profile(
        &self,
        username: &str,
        nickname: Option<&str>,
        full_name: Option<&str>,
        bio: Option<&str>,
        email: Option<&str>,
        avatar_url: Option<&str>,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let affected = conn.execute(
            "UPDATE users SET nickname = ?1, full_name = ?2, bio = ?3, email = ?4, avatar_url = ?5 WHERE username = ?6",
            params![nickname, full_name, bio, email, avatar_url, username],
        )?;
        if affected == 0 {
            let home_dir = dirs::home_dir().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| "/".to_string());
            let _ = conn.execute(
                "INSERT INTO users (username, password_hash, role, home_dir, nickname, full_name, bio, email, avatar_url, allowed_services, allowed_roots, can_install_plugins, allowed_plugins, blocked_plugins, is_pam, is_disabled, created_at)
                 VALUES (?1, '', 'admin', ?2, ?3, ?4, ?5, ?6, ?7, '[\"*\"]', '[\"*\"]', 1, '[\"*\"]', '[]', 1, 0, datetime('now'))",
                params![username, home_dir, nickname, full_name, bio, email, avatar_url],
            );
        }
        self.invalidate_user_cache(username);
        Ok(true)
    }

    /// Sets or removes (None) the account's email address (#207). `confirmed`: an admin set it,
    /// or its owner typed the code sent to it.
    pub fn set_user_email(&self, username: &str, email: Option<&str>, confirmed: bool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute(
            "UPDATE users SET email = ?1, email_confirmed = ?2 WHERE username = ?3",
            params![email, confirmed as i64, username],
        )?;
        conn.execute("DELETE FROM email_codes WHERE username = ?1", params![username])?;
        drop(conn);
        self.invalidate_user_cache(username);
        Ok(())
    }

    /// Marks the account's current address as not confirmed yet (its owner changed it)
    pub fn set_email_unconfirmed(&self, username: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute("UPDATE users SET email_confirmed = 0 WHERE username = ?1", params![username])?;
        conn.execute("DELETE FROM email_codes WHERE username = ?1", params![username])?;
        Ok(())
    }

    /// The account has an address and it is confirmed
    pub fn email_confirmed(&self, username: &str) -> bool {
        self.get_read_conn().ok().and_then(|conn| {
            conn.query_row(
                "SELECT email, COALESCE(email_confirmed, 1) FROM users WHERE username = ?1",
                params![username],
                |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?)),
            ).optional().ok().flatten()
        }).is_some_and(|(e, c)| e.is_some_and(|e| e.contains('@')) && c != 0)
    }

    /// Accounts and whether their address is confirmed: (username, email, confirmed)
    pub fn email_states(&self) -> Vec<(String, Option<String>, bool)> {
        let Ok(conn) = self.get_read_conn() else { return Vec::new() };
        let Ok(mut stmt) = conn.prepare("SELECT username, email, COALESCE(email_confirmed, 1) FROM users ORDER BY username") else { return Vec::new() };
        stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)? != 0)))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Saves a new confirmation code for the account (the earlier one stops working)
    pub fn save_email_code(&self, username: &str, email: &str, code_hash: &str, expires_at: i64) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute(
            "INSERT OR REPLACE INTO email_codes (username, email, code_hash, expires_at, tries) VALUES (?1, ?2, ?3, ?4, 0)",
            params![username, email, code_hash, expires_at],
        )?;
        Ok(())
    }

    /// The pending code of an account: (email, code hash, expires at, tries)
    pub fn email_code(&self, username: &str) -> Option<(String, String, i64, i64)> {
        self.get_read_conn().ok().and_then(|conn| {
            conn.query_row(
                "SELECT email, code_hash, expires_at, tries FROM email_codes WHERE username = ?1",
                params![username],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            ).optional().ok().flatten()
        })
    }

    pub fn count_email_code_try(&self, username: &str) {
        if let Ok(conn) = self.db.lock() {
            let _ = conn.execute("UPDATE email_codes SET tries = tries + 1 WHERE username = ?1", params![username]);
        }
    }

    /// Whether the account must choose a new password before doing anything else (#205)
    pub fn must_change_password(&self, username: &str) -> bool {
        self.get_read_conn().ok().and_then(|conn| {
            conn.query_row(
                "SELECT must_change_password FROM users WHERE username = ?1",
                params![username],
                |row| row.get::<_, Option<i64>>(0),
            ).optional().ok().flatten().flatten()
        }).unwrap_or(0) != 0
    }

    pub fn set_must_change_password(&self, username: &str, on: bool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute("UPDATE users SET must_change_password = ?1 WHERE username = ?2", params![on as i64, username])?;
        Ok(())
    }

    /// Whether this is the account's password now (only for Brum's own accounts)
    pub fn verify_own_password(&self, username: &str, password: &str) -> bool {
        let hash: Option<String> = self.get_read_conn().ok().and_then(|conn| {
            conn.query_row("SELECT password_hash FROM users WHERE username = ?1", params![username], |row| row.get(0))
                .optional().ok().flatten()
        });
        hash.as_deref()
            .and_then(|h| PasswordHash::new(h).ok())
            .map(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
            .unwrap_or(false)
    }

    pub fn update_user_password(
        &self,
        username: &str,
        new_password: &str,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let salt = SaltString::generate(&mut OsRng);
        let argon2 = Argon2::default();
        let password_hash = argon2
            .hash_password(new_password.as_bytes(), &salt)
            .map_err(|e| format!("Password hashing failed: {}", e))?
            .to_string();

        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let affected = conn.execute(
            "UPDATE users SET password_hash = ?1 WHERE username = ?2",
            params![password_hash, username],
        )?;
        Self::bump_session_generation(&conn, username)?;
        // A new password cancels every open reset link of the account (#207)
        conn.execute("DELETE FROM password_resets WHERE username = ?1", params![username])?;
        self.invalidate_user_cache(username);
        Ok(affected > 0)
    }

    /// Saves a new reset link (#207) by the hash of its secret. Older links of the account and
    /// expired links of anyone are dropped, so only the newest link of an account works.
    pub fn create_password_reset(&self, token_hash: &str, username: &str, purpose: &str, expires_at: i64) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let now = Utc::now().timestamp();
        let mut conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM password_resets WHERE username = ?1 OR expires_at < ?2", params![username, now])?;
        tx.execute(
            "INSERT INTO password_resets (token_hash, username, purpose, expires_at, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![token_hash, username, purpose, expires_at, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The account and purpose of a reset link that is still valid
    pub fn find_password_reset(&self, token_hash: &str) -> Result<Option<(String, String)>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.get_read_conn()?;
        Ok(conn
            .query_row(
                "SELECT username, purpose FROM password_resets WHERE token_hash = ?1 AND expires_at >= ?2",
                params![token_hash, Utc::now().timestamp()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// Cancels every open reset link of an account
    pub fn delete_password_resets(&self, username: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute("DELETE FROM password_resets WHERE username = ?1", params![username])?;
        Ok(())
    }

    pub fn update_user_rbac(
        &self,
        username: &str,
        role: &str,
        allowed_services: &str,
        allowed_roots: Option<&str>,
        home_dir: Option<&str>,
        can_install_plugins: Option<bool>,
        allowed_plugins: Option<&str>,
        blocked_plugins: Option<&str>,
        is_disabled: bool,
        shell: Option<Option<&str>>,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let dis_int = if is_disabled { 1 } else { 0 };
        let roots_sanitized = sanitize_roots_json(allowed_roots, role);
        let roots_str = &roots_sanitized;
        let can_inst_int = if can_install_plugins.unwrap_or(false) { 1 } else { 0 };
        let allowed_plugs_str = allowed_plugins.unwrap_or("[\"*\"]");
        let blocked_plugs_str = blocked_plugins.unwrap_or("[]");

        let before: Option<(String, Option<String>, String, i64)> = conn.query_row(
            "SELECT role, allowed_roots, home_dir, is_disabled FROM users WHERE username = ?1",
            params![username],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get::<_, Option<i64>>(3)?.unwrap_or(0))),
        ).optional()?;

        let affected = if let Some(hd) = home_dir {
            conn.execute(
                "UPDATE users SET role = ?1, allowed_services = ?2, allowed_roots = ?3, home_dir = ?4, can_install_plugins = ?5, allowed_plugins = ?6, blocked_plugins = ?7, is_disabled = ?8 WHERE username = ?9",
                params![role, allowed_services, roots_str, hd, can_inst_int, allowed_plugs_str, blocked_plugs_str, dis_int, username],
            )?
        } else {
            conn.execute(
                "UPDATE users SET role = ?1, allowed_services = ?2, allowed_roots = ?3, can_install_plugins = ?4, allowed_plugins = ?5, blocked_plugins = ?6, is_disabled = ?7 WHERE username = ?8",
                params![role, allowed_services, roots_str, can_inst_int, allowed_plugs_str, blocked_plugs_str, dis_int, username],
            )?
        };

        if let Some(shell_opt) = shell {
            let sh_val = shell_opt.map(|s| s.trim()).filter(|s| !s.is_empty());
            conn.execute("UPDATE users SET shell = ?1 WHERE username = ?2", params![sh_val, username])?;
        }

        // Logins carry the user's role and folders, so a change to either ends them
        if let Some((old_role, old_roots, old_home, old_disabled)) = before {
            let access_changed = old_role != role
                || old_roots.as_deref() != Some(roots_str.as_str())
                || home_dir.is_some_and(|hd| hd != old_home)
                || old_disabled != dis_int;
            if access_changed {
                Self::bump_session_generation(&conn, username)?;
            }
        }

        self.invalidate_user_cache(username);
        Ok(affected > 0)
    }

    pub fn delete_user(&self, username: &str) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let affected = conn.execute("DELETE FROM users WHERE username = ?1", params![username])?;
        conn.execute("DELETE FROM two_factor WHERE username = ?1", params![username])?;
        conn.execute("DELETE FROM fleet_name_links WHERE username = ?1", params![username])?;
        conn.execute("DELETE FROM trusted_devices WHERE username = ?1", params![username])?;
        conn.execute("DELETE FROM password_resets WHERE username = ?1", params![username])?;
        conn.execute("DELETE FROM email_codes WHERE username = ?1", params![username])?;
        Self::bump_session_generation(&conn, username)?;
        self.invalidate_user_cache(username);
        Ok(affected > 0)
    }

    /// How many wrong passwords in a row Brum accepts for an account before it pauses,
    /// as (tries, seconds). Brum's own accounts: 10 in 5 minutes. Accounts checked by the
    /// computer (Linux or Windows logins, and names Brum does not know): far fewer, because
    /// the computer counts every failure too and can lock the account itself (Windows 11
    /// after 10 by default, Arch Linux's pam_faillock after 3).
    pub fn wrong_password_limit(&self, username: &str) -> (usize, u64) {
        const OWN_ACCOUNT: (usize, u64) = (10, 300);
        const SYSTEM_ACCOUNT: (usize, u64) = if cfg!(windows) { (3, 900) } else { (2, 900) };
        if self.auth_mode == "builtin" {
            return OWN_ACCOUNT;
        }
        let own = self.db.lock().ok().and_then(|conn| {
            conn.query_row(
                "SELECT is_pam, password_hash FROM users WHERE username = ?1",
                params![username],
                |row| Ok((row.get::<_, Option<i64>>(0)?.unwrap_or(0) != 0, row.get::<_, String>(1)?)),
            ).optional().ok().flatten()
        });
        match own {
            Some((false, hash)) if hash != "PAM_MANAGED" && hash != "WINDOWS_MANAGED" && self.auth_mode == "mixed" => OWN_ACCOUNT,
            _ => SYSTEM_ACCOUNT,
        }
    }

    pub fn authenticate(
        &self,
        username: &str,
        password: &str,
    ) -> Result<User, Box<dyn std::error::Error + Send + Sync>> {
        // 1. If auth mode is mixed or builtin, try builtin DB first
        if self.auth_mode == "builtin" || self.auth_mode == "mixed" {
            let user_res = {
                let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
                let mut stmt = conn.prepare(
                    "SELECT id, username, password_hash, role, home_dir, nickname, full_name, bio, email, avatar_url, allowed_services, allowed_roots, can_install_plugins, allowed_plugins, blocked_plugins, is_pam, is_disabled, shell FROM users WHERE username = ?1"
                )?;
                stmt.query_row(params![username], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, Option<String>>(6)?,
                        row.get::<_, Option<String>>(7)?,
                        row.get::<_, Option<String>>(8)?,
                        row.get::<_, Option<String>>(9)?,
                        row.get::<_, Option<String>>(10)?.unwrap_or_else(|| "[\"*\"]".to_string()),
                        row.get::<_, Option<String>>(11)?.unwrap_or_else(|| "[\"*\"]".to_string()),
                        row.get::<_, Option<i64>>(12)?.unwrap_or(0) != 0,
                        row.get::<_, Option<String>>(13)?.unwrap_or_else(|| "[\"*\"]".to_string()),
                        row.get::<_, Option<String>>(14)?.unwrap_or_else(|| "[]".to_string()),
                        row.get::<_, Option<i64>>(15)?.unwrap_or(0) != 0,
                        row.get::<_, Option<i64>>(16)?.unwrap_or(0) != 0,
                        row.get::<_, Option<String>>(17)?,
                    ))
                }).optional()?
            };

            if let Some((id, uname, hash_str, role, home_dir, nickname, full_name, bio, email, avatar_url, allowed_services, allowed_roots, can_install_plugins, allowed_plugins, blocked_plugins, is_pam, is_disabled, shell)) = user_res {
                if is_disabled {
                    return Err("Account is disabled. Please contact an administrator.".into());
                }

                // Only verify Argon2 if this is a native DB user (not PAM_MANAGED)
                if !is_pam && hash_str != "PAM_MANAGED" {
                    if let Ok(parsed_hash) = PasswordHash::new(&hash_str) {
                        if Argon2::default().verify_password(password.as_bytes(), &parsed_hash).is_ok() {
                            let mut u = User {
                                id,
                                username: uname,
                                nickname,
                                full_name,
                                bio,
                                email,
                                avatar_url,
                                role,
                                home_dir,
                                is_pam,
                                is_disabled,
                                allowed_services,
                                allowed_roots,
                                can_install_plugins,
                                allowed_plugins,
                                blocked_plugins,
                                auth_source: Some("database".to_string()),
                                shell,
                            };
                            u.resolve_avatar();
                            return Ok(u);
                        } else {
                            return Err("Invalid username or password".into());
                        }
                    } else {
                        return Err("Invalid password hash format".into());
                    }
                }
            }
        }

        // 2. If auth mode is mixed or pam, try PAM authentication for system users
        if self.auth_mode == "pam" || self.auth_mode == "mixed" {
            #[cfg(unix)]
            let is_system_user = unsafe {
                if let Ok(c_user) = std::ffi::CString::new(username) {
                    !libc::getpwnam(c_user.as_ptr()).is_null()
                } else {
                    false
                }
            };
            #[cfg(not(unix))]
            let is_system_user = false;

            if is_system_user {
                let mut services: Vec<String> = Vec::new();

                // 1. If we have a verified working PAM service cached in memory, prioritize it
                if let Ok(guard) = self.cached_pam_service.read() {
                    if let Some(ref cached) = *guard {
                        services.push(cached.clone());
                    }
                }

                // 2. Add configured pam_service if not already tried and if exists
                if !services.contains(&self.pam_service) {
                    let path = format!("/etc/pam.d/{}", self.pam_service);
                    if std::path::Path::new(&path).exists() || services.is_empty() {
                        services.push(self.pam_service.clone());
                    }
                }

                // 3. Fallback candidates prioritizing standalone services present in /etc/pam.d/
                for candidate in &["login", "passwd", "common-auth", "sudo", "other"] {
                    let cand_str = candidate.to_string();
                    if !services.contains(&cand_str) {
                        let path = format!("/etc/pam.d/{}", candidate);
                        if std::path::Path::new(&path).exists() {
                            services.push(cand_str);
                        }
                    }
                }

                for svc in services {
                    let attempt = pam::authenticate(&svc, username, password);
                    if let Err(ref failure) = attempt {
                        // A service that checked the password and said no ends the search: every
                        // further try is one more failed login for the machine, which can lock the account.
                        if failure.is_final() {
                            tracing::warn!(service = %svc, reason = %failure, "Linux refused the sign-in; not trying other login services");
                            break;
                        }
                        continue;
                    }
                    {
                        // Cache the verified working PAM service for instantaneous future unlocks
                        if let Ok(mut guard) = self.cached_pam_service.write() {
                            *guard = Some(svc.clone());
                        }

                        let (home_dir, def_role) = get_linux_user_info(username);
                        
                        // Check if this PAM user already has a linked DB record
                        if let Ok(Some(mut existing)) = self.get_user_by_username(username) {
                            if existing.is_disabled {
                                return Err("Account is disabled. Please contact an administrator.".into());
                            }
                            existing.is_pam = true;
                            existing.resolve_avatar();
                            return Ok(existing);
                        }

                        // Auto-link new PAM user to DB profile
                        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
                        let now = Utc::now().to_rfc3339();
                        let _ = conn.execute(
                            "INSERT OR IGNORE INTO users (username, password_hash, role, home_dir, allowed_services, allowed_roots, can_install_plugins, allowed_plugins, blocked_plugins, is_pam, is_disabled, created_at) VALUES (?1, 'PAM_MANAGED', ?2, ?3, '[\"*\"]', '[\"*\"]', 0, '[\"*\"]', '[]', 1, 0, ?4)",
                            params![username, def_role, home_dir, now],
                        );
                        let id = conn.last_insert_rowid();

                        let mut u = User {
                            id,
                            username: username.to_string(),
                            nickname: Some(username.to_string()),
                            full_name: None,
                            bio: None,
                            email: None,
                            avatar_url: None,
                            role: def_role,
                            home_dir,
                            is_pam: true,
                            is_disabled: false,
                            allowed_services: "[\"*\"]".to_string(),
                            allowed_roots: "[\"*\"]".to_string(),
                            can_install_plugins: false,
                            allowed_plugins: "[\"*\"]".to_string(),
                            blocked_plugins: "[]".to_string(),
                            auth_source: Some("pam".to_string()),
                            shell: None,
                        };
                        u.resolve_avatar();
                        return Ok(u);
                    }
                }
            }
        }

        // 2b. Windows Native System Authentication (LogonUserW)
        #[cfg(windows)]
        if self.auth_mode == "pam" || self.auth_mode == "windows" || self.auth_mode == "mixed" {
            if let Ok(win_user) = windows::authenticate_windows_user(username, password) {
                // Check if this Windows user already has an existing DB record with custom profile settings
                if let Ok(Some(mut existing)) = self.get_user_by_username(&win_user.username) {
                    if existing.is_disabled {
                        return Err("Account is disabled. Please contact an administrator.".into());
                    }
                    existing.is_pam = true;
                    existing.auth_source = Some("windows".to_string());
                    existing.resolve_avatar();
                    return Ok(existing);
                }

                // Auto-link new Windows system user to DB profile
                let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
                let now = Utc::now().to_rfc3339();
                let _ = conn.execute(
                    "INSERT OR IGNORE INTO users (username, password_hash, role, home_dir, allowed_services, allowed_roots, can_install_plugins, allowed_plugins, blocked_plugins, is_pam, is_disabled, created_at) VALUES (?1, 'WINDOWS_MANAGED', ?2, ?3, '[\"*\"]', '[\"*\"]', ?4, '[\"*\"]', '[]', 1, 0, ?5)",
                    params![win_user.username, win_user.role, win_user.home_dir, if win_user.can_install_plugins { 1 } else { 0 }, now],
                );
                let id = conn.last_insert_rowid();

                let mut u = User {
                    id,
                    username: win_user.username,
                    nickname: win_user.nickname,
                    full_name: win_user.full_name,
                    bio: win_user.bio,
                    email: win_user.email,
                    avatar_url: win_user.avatar_url,
                    role: win_user.role,
                    home_dir: win_user.home_dir,
                    is_pam: true,
                    is_disabled: false,
                    allowed_services: win_user.allowed_services,
                    allowed_roots: win_user.allowed_roots,
                    can_install_plugins: win_user.can_install_plugins,
                    allowed_plugins: win_user.allowed_plugins,
                    blocked_plugins: win_user.blocked_plugins,
                    auth_source: Some("windows".to_string()),
                    shell: None,
                };
                u.resolve_avatar();
                return Ok(u);
            }
        }

        Err("Invalid username or password".into())
    }

    pub fn generate_token(&self, user: &User) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        self.generate_login(user, false)
    }

    /// A login for a user. `mfa`: the second factor was checked (or Brum makes it for a scheduled
    /// job, where no person signs in), see `Claims::mfa`.
    pub fn generate_login(&self, user: &User, mfa: bool) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        let expiration = Utc::now()
            .checked_add_signed(Duration::hours(self.sessions.login_hours() as i64))
            .expect("valid timestamp")
            .timestamp();

        let sid = {
            use rand::RngCore;
            let mut bytes = [0u8; 16];
            rand::rngs::OsRng.fill_bytes(&mut bytes);
            hex::encode(bytes)
        };
        let claims = Claims {
            sub: user.username.clone(),
            role: user.role.clone(),
            home_dir: user.home_dir.clone(),
            is_pam: user.is_pam,
            allowed_roots: Some(user.allowed_roots.clone()),
            token_id: None,
            exp: expiration,
            shell: user.shell.clone(),
            session_gen: self.session_generation(&user.username)?,
            sid: Some(sid),
            origin: Some(self.machine_id.clone()),
            pwc: self.must_change_password(&user.username),
            iat: Utc::now().timestamp(),
            mfa,
        };

        let token = encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.key().as_bytes()),
        )?;

        Ok(token)
    }

    pub fn mint_token_for_claims(&self, claims: &Claims) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        let mut claims = claims.clone();
        if claims.exp <= Utc::now().timestamp() {
            claims.exp = Utc::now()
                .checked_add_signed(Duration::hours(self.sessions.login_hours() as i64))
                .expect("valid timestamp")
                .timestamp();
        }
        let token = encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.key().as_bytes()),
        )?;
        Ok(token)
    }

    pub fn create_api_token(
        &self,
        username: &str,
        name: &str,
        role: &str,
        allowed_roots: Option<String>,
        expires_in_days: Option<i64>,
    ) -> Result<GeneratedApiToken, Box<dyn std::error::Error + Send + Sync>> {
        let token_id = format!("cdtok_{}", uuid::Uuid::new_v4().simple());
        let now = Utc::now().timestamp();

        let (exp_ts, exp_claim) = match expires_in_days {
            Some(days) if days > 0 => {
                let exp = Utc::now()
                    .checked_add_signed(Duration::days(days))
                    .expect("valid timestamp")
                    .timestamp();
                (Some(exp), exp)
            }
            _ => (None, 4_102_444_800), // Year 2099 far-future timestamp for non-expiring tokens
        };

        let roots = allowed_roots.unwrap_or_else(|| "[\"*\"]".to_string());

        let claims = Claims {
            sub: username.to_string(),
            role: role.to_string(),
            home_dir: "/".to_string(),
            is_pam: false,
            allowed_roots: Some(roots.clone()),
            token_id: Some(token_id.clone()),
            exp: exp_claim,
            shell: None,
            session_gen: 0,
            sid: None,
            origin: None,
            pwc: false,
            iat: 0,
            mfa: false,
        };

        let raw_token = encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.key().as_bytes()),
        )?;

        let prefix = if raw_token.len() > 16 {
            format!("{}...{}", &raw_token[..8], &raw_token[raw_token.len() - 6..])
        } else {
            "cdtok_***".to_string()
        };

        {
            let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
            conn.execute(
                "INSERT INTO api_tokens (id, name, username, token_prefix, role, allowed_roots, expires_at, created_at, last_used_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL)",
                params![
                    token_id,
                    name,
                    username,
                    prefix,
                    role,
                    roots,
                    exp_ts,
                    now
                ],
            )?;
        }

        let info = ApiTokenInfo {
            id: token_id,
            name: name.to_string(),
            username: username.to_string(),
            token_prefix: prefix,
            role: role.to_string(),
            allowed_roots: roots,
            expires_at: exp_ts,
            created_at: now,
            last_used_at: None,
        };

        Ok(GeneratedApiToken {
            token: raw_token,
            info,
        })
    }

    pub fn list_api_tokens(&self, username: Option<&str>) -> Result<Vec<ApiTokenInfo>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let mut tokens = Vec::new();

        if let Some(user) = username {
            let mut stmt = conn.prepare(
                "SELECT id, name, username, token_prefix, role, allowed_roots, expires_at, created_at, last_used_at
                 FROM api_tokens WHERE username = ?1 ORDER BY created_at DESC"
            )?;
            let rows = stmt.query_map(params![user], |row| {
                Ok(ApiTokenInfo {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    username: row.get(2)?,
                    token_prefix: row.get(3)?,
                    role: row.get(4)?,
                    allowed_roots: row.get(5)?,
                    expires_at: row.get(6)?,
                    created_at: row.get(7)?,
                    last_used_at: row.get(8)?,
                })
            })?;
            for r in rows {
                tokens.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, name, username, token_prefix, role, allowed_roots, expires_at, created_at, last_used_at
                 FROM api_tokens ORDER BY created_at DESC"
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(ApiTokenInfo {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    username: row.get(2)?,
                    token_prefix: row.get(3)?,
                    role: row.get(4)?,
                    allowed_roots: row.get(5)?,
                    expires_at: row.get(6)?,
                    created_at: row.get(7)?,
                    last_used_at: row.get(8)?,
                })
            })?;
            for r in rows {
                tokens.push(r?);
            }
        }

        Ok(tokens)
    }

    pub fn revoke_api_token(&self, token_id: &str, username: Option<&str>) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let rows_affected = if let Some(user) = username {
            conn.execute(
                "DELETE FROM api_tokens WHERE id = ?1 AND username = ?2",
                params![token_id, user],
            )?
        } else {
            conn.execute(
                "DELETE FROM api_tokens WHERE id = ?1",
                params![token_id],
            )?
        };

        Ok(rows_affected > 0)
    }

    pub fn verify_token(&self, token: &str) -> Result<Claims, Box<dyn std::error::Error + Send + Sync>> {
        let validation = Validation::default();
        let token_data = match decode::<Claims>(token, &DecodingKey::from_secret(self.key().as_bytes()), &validation) {
            Ok(t) => t,
            Err(e) => {
                if !self.adopt_pending_if_signed(token, &validation) {
                    return Err(e.into());
                }
                decode::<Claims>(token, &DecodingKey::from_secret(self.key().as_bytes()), &validation)?
            }
        };

        let mut claims = token_data.claims;

        // A login made by another Fleet machine carries that machine's view of the account
        let made_here = claims.origin.as_deref().is_none_or(|o| o == self.machine_id);

        // #198: a login from another Fleet machine whose name is linked here acts as the linked
        // account. Only this machine's admins make links; logins made here and API tokens never
        // change, and a real account with the login's name here always wins over a link.
        let mut linked_from: Option<String> = None;
        if !made_here && claims.token_id.is_none() {
            if let Some((target, is_system)) = self.fleet_link_target(&claims.sub) {
                linked_from = Some(std::mem::replace(&mut claims.sub, target));
                claims.is_pam = is_system;
            }
        }

        // 1. If it's a persistent API token with a token_id, check read pool to ensure it's not revoked / expired
        if let Some(ref tid) = claims.token_id {
            let conn = self.get_read_conn()?;
            let token_row: Option<(Option<i64>, String)> = conn.query_row(
                "SELECT expires_at, role FROM api_tokens WHERE id = ?1",
                params![tid],
                |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?;

            match token_row {
                Some((exp_opt, _)) => {
                    if let Some(exp) = exp_opt {
                        if exp > 0 && Utc::now().timestamp() > exp {
                            return Err("API token expired".into());
                        }
                    }
                    drop(conn);
                    // Update last_used_at timestamp on primary connection
                    if let Ok(conn) = self.db.lock() {
                        let _ = conn.execute(
                            "UPDATE api_tokens SET last_used_at = ?1 WHERE id = ?2",
                            params![Utc::now().timestamp(), tid],
                        );
                    }
                }
                None => {
                    return Err("API token has been revoked".into());
                }
            }
        }

        // 2. For user status, check TTL cache first (5 seconds TTL) to eliminate hot-path DB contention
        let now = Instant::now();
        let cached_status = {
            if let Ok(cache) = self.user_status_cache.lock() {
                if let Some((role, is_disabled, generation, cached_at)) = cache.get(&claims.sub) {
                    if now.duration_since(*cached_at) < StdDuration::from_secs(5) {
                        Some((role.clone(), *is_disabled, *generation))
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            }
        };

        // Home folder of a system account that has no record here yet, as this machine sees it
        let mut local_home: Option<String> = None;
        let (db_role, is_disabled, generation) = match cached_status {
            Some(status) => status,
            None => {
                let generation = self.session_generation(&claims.sub)?;
                let conn = self.get_read_conn()?;
                let user_row: Option<(String, bool, Option<String>, Option<String>)> = conn.query_row(
                    "SELECT role, is_disabled, home_dir, allowed_roots FROM users WHERE username = ?1",
                    params![claims.sub],
                    |row| Ok((row.get(0)?, row.get::<_, Option<i64>>(1)?.unwrap_or(0) != 0, row.get(2)?, row.get(3)?)),
                ).optional()?;

                match user_row {
                    Some((role, disabled, home, roots)) => {
                        if let Ok(mut cache) = self.user_status_cache.lock() {
                            cache.insert(claims.sub.clone(), (role.clone(), disabled, generation, now));
                        }
                        if let Ok(mut cache) = self.user_scope_cache.lock() {
                            cache.insert(claims.sub.clone(), (home, roots));
                        }
                        (role, disabled, generation)
                    }
                    None => {
                        if !claims.is_pam {
                            if !made_here {
                                return Err("This account does not exist on this machine".into());
                            }
                            return Err("User account no longer exists".into());
                        }
                        if made_here {
                            (claims.role.clone(), false, generation)
                        } else {
                            // A system account (Linux/Windows login) that never signed in here:
                            // it must exist on this machine, gets the role a sign-in here would
                            // give it, and never more than the machine that made the login gave
                            let (local_role, home) = Self::local_system_account(&claims.sub)
                                .ok_or("This account does not exist on this machine")?;
                            local_home = Some(home);
                            (Self::narrower_role(&claims.role, &local_role), false, generation)
                        }
                    }
                }
            }
        };

        if is_disabled {
            return Err("User account is disabled".into());
        }
        // #206: a login made on another Fleet machine without a second factor does not get in
        // where this account has 2FA on
        if !made_here && claims.token_id.is_none() && !claims.mfa
            && (self.two_factor_enabled(&claims.sub)
                || (self.sessions.rules().requires_2fa(&db_role) && !self.is_single_sign_on(&claims.sub)))
        {
            return Err("This machine asks for a two-factor code for this account. Sign in on it directly, or turn on two-factor authentication where you signed in.".into());
        }
        if claims.token_id.is_none() {
            // A login made by another Fleet machine carries that machine's count; this machine's
            // count for the same name is unrelated, so only the machine that made it compares
            if made_here && claims.session_gen != generation {
                return Err("Session has ended. Please log in again.".into());
            }
            if let Some(ref sid) = claims.sid {
                if self.is_session_revoked(sid)? {
                    return Err("Session has ended. Please log in again.".into());
                }
            }
        }
        claims.role = if claims.token_id.is_some() {
            Self::narrower_role(&claims.role, &db_role)
        } else {
            db_role
        };
        // A login from another Fleet machine carries that machine's folder limits; this machine
        // uses its own settings for the account instead (and changes apply at once here too)
        if claims.token_id.is_none() {
            if let Some((home, roots)) = self.user_scope_cache.lock().ok().and_then(|c| c.get(&claims.sub).cloned()) {
                if let Some(h) = home.filter(|h| !h.trim().is_empty()) {
                    claims.home_dir = h;
                }
                if roots.as_deref().is_some_and(|r| !r.trim().is_empty()) {
                    claims.allowed_roots = roots;
                }
            }
            if let Some(home) = local_home {
                claims.home_dir = home;
                claims.allowed_roots = Some("[\"*\"]".to_string());
            }
        }
        self.apply_owner_scope_to_api_token(&mut claims)?;

        if let Some(from) = linked_from {
            self.log_linked_login(&from, &claims);
        }
        Ok(claims)
    }

    /// #198: the account a Fleet login name is linked to here, with whether it is a system
    /// account. None without a link, or when an account with that name exists here.
    fn fleet_link_target(&self, name: &str) -> Option<(String, bool)> {
        let key = name.to_lowercase();
        let now = Instant::now();
        if let Some((hit, at)) = self.fleet_link_cache.lock().ok().and_then(|c| c.get(&key).cloned()) {
            if now.duration_since(at) < StdDuration::from_secs(5) {
                return hit;
            }
        }
        let found = (|| {
            let conn = self.get_read_conn().ok()?;
            let target: String = conn
                .query_row("SELECT username FROM fleet_name_links WHERE fleet_name = ?1", params![name], |r| r.get(0))
                .optional().ok()??;
            let own_account = conn
                .query_row("SELECT 1 FROM users WHERE username = ?1", params![name], |_| Ok(()))
                .optional().ok()?.is_some();
            if own_account {
                return None;
            }
            let is_system: i64 = conn
                .query_row("SELECT COALESCE(is_pam, 0) FROM users WHERE username = ?1", params![target], |r| r.get(0))
                .optional().ok()??;
            drop(conn);
            if Self::system_account_exists(name) {
                return None;
            }
            Some((target, is_system != 0))
        })();
        if let Ok(mut cache) = self.fleet_link_cache.lock() {
            cache.insert(key, (found.clone(), now));
        }
        found
    }

    /// Whether this computer has an account (Linux or Windows login) with this name
    fn system_account_exists(name: &str) -> bool {
        #[cfg(not(windows))]
        {
            let Ok(c) = std::ffi::CString::new(name) else { return false };
            // SAFETY: c is a valid NUL-terminated string; the result is only tested for null
            !unsafe { libc::getpwnam(c.as_ptr()) }.is_null()
        }
        #[cfg(windows)]
        {
            windows::lookup_windows_account(name).is_some()
        }
    }

    /// Writes a linked Fleet login to the Activity Log, once per login
    fn log_linked_login(&self, from: &str, claims: &Claims) {
        let key = format!("{from}\n{}", claims.sid.clone().unwrap_or_else(|| claims.iat.to_string()));
        let first = self.fleet_link_logged.lock().map(|mut seen| {
            if seen.len() > 10_000 {
                seen.clear();
            }
            seen.insert(key)
        }).unwrap_or(false);
        if first {
            crate::tools::activity::record(
                &claims.sub,
                "fleet login linked",
                from,
                &format!("Fleet login {from} from another Fleet machine acting as {}", claims.sub),
                true,
            );
        }
    }

    /// How many logins to this machine were used within this time (#188)
    pub fn logins_active_within(&self, within: std::time::Duration) -> usize {
        self.sessions.active_within(within)
    }

    /// Whether a login was made by another Fleet machine (not by this one)
    pub fn made_elsewhere(&self, claims: &Claims) -> bool {
        claims.origin.as_deref().is_some_and(|o| o != self.machine_id)
    }

    /// #198: every link here: (Fleet login name, account), sorted by account
    pub fn fleet_name_links(&self) -> Result<Vec<(String, String)>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.get_read_conn()?;
        let mut stmt = conn.prepare("SELECT fleet_name, username FROM fleet_name_links ORDER BY username, fleet_name")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// #198: the Fleet login names that act as `username` here, replacing the earlier ones.
    /// Refused (nothing changes) when a name is not usable; the message says why.
    pub fn set_fleet_names(&self, username: &str, names: &[String]) -> Result<Vec<String>, String> {
        let mut clean: Vec<String> = Vec::new();
        for raw in names {
            let n = raw.trim();
            if n.is_empty() || clean.iter().any(|c| c.eq_ignore_ascii_case(n)) {
                continue;
            }
            if n.chars().count() > 128 || n.chars().any(|c| c.is_control() || c.is_whitespace() || c == ',') {
                return Err(format!("\"{n}\" cannot be an account name."));
            }
            if n.eq_ignore_ascii_case(username) {
                return Err(format!("\"{n}\" is this account's own name; logins with it get in without a link."));
            }
            clean.push(n.to_string());
        }
        if clean.len() > 20 {
            return Err("At most 20 names can be linked to one account.".into());
        }
        let mut conn = self.db.lock().map_err(|_| "Database is busy".to_string())?;
        let exists = |conn: &Connection, name: &str| -> Result<bool, String> {
            conn.query_row("SELECT 1 FROM users WHERE username = ?1 COLLATE NOCASE", params![name], |_| Ok(()))
                .optional().map(|r| r.is_some()).map_err(|e| e.to_string())
        };
        if !exists(&conn, username)? {
            return Err("This account does not exist.".into());
        }
        for n in &clean {
            if exists(&conn, n)? || Self::system_account_exists(n) {
                return Err(format!("\"{n}\" is already an account on this machine, so Fleet logins with that name sign in as it. Link a name that has no account here."));
            }
            let other: Option<String> = conn
                .query_row("SELECT username FROM fleet_name_links WHERE fleet_name = ?1 AND username <> ?2", params![n, username], |r| r.get(0))
                .optional().map_err(|e| e.to_string())?;
            if let Some(other) = other {
                return Err(format!("\"{n}\" is already linked to {other}. A name can be linked to one account only."));
            }
        }
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM fleet_name_links WHERE username = ?1", params![username]).map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp();
        for n in &clean {
            tx.execute("INSERT INTO fleet_name_links (fleet_name, username, created_at) VALUES (?1, ?2, ?3)", params![n, username, now])
                .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        drop(conn);
        if let Ok(mut cache) = self.fleet_link_cache.lock() {
            cache.clear();
        }
        Ok(clean)
    }

    /// A system account of this machine as a direct sign-in here would see it: (role, home folder).
    /// None when no such account exists here.
    fn local_system_account(username: &str) -> Option<(String, String)> {
        #[cfg(not(windows))]
        {
            let name = std::ffi::CString::new(username).ok()?;
            // SAFETY: name is a valid NUL-terminated string; the result is only tested for null
            if unsafe { libc::getpwnam(name.as_ptr()) }.is_null() {
                return None;
            }
            let (home, role) = get_linux_user_info(username);
            Some((role, home))
        }
        #[cfg(windows)]
        {
            // The account must exist here. Without a sign-in Windows cannot tell whether it is an
            // administrator here, so it counts as a user until it signs in on this machine once.
            let home = windows::lookup_windows_account(username)?;
            Some(("user".to_string(), home))
        }
    }

    /// An API token can reduce its owner's role, never raise it
    fn narrower_role(token_role: &str, owner_role: &str) -> String {
        let rank = |r: &str| match r.to_ascii_lowercase().as_str() {
            "admin" => 2,
            "readonly" => 0,
            _ => 1,
        };
        if rank(token_role) < rank(owner_role) { token_role.to_string() } else { owner_role.to_string() }
    }

    /// Folders both the token and its owner may reach; `*` means "no limit of its own"
    fn narrowed_roots(token_roots: Option<&str>, owner_roots: Option<&str>) -> String {
        let parse = |raw: Option<&str>| -> Vec<String> {
            raw.and_then(|json| serde_json::from_str(json).ok()).unwrap_or_default()
        };
        let token = parse(token_roots);
        let owner = parse(owner_roots);
        let is_any = |roots: &[String]| roots.iter().any(|r| r == "*");
        let narrowed: Vec<String> = if is_any(&token) {
            owner
        } else if is_any(&owner) {
            token
        } else {
            token.into_iter().filter(|r| owner.contains(r)).collect()
        };
        serde_json::to_string(&narrowed).unwrap_or_else(|_| "[]".to_string())
    }

    /// API tokens are signed with a home of `/`; they must act within their owner's folders
    fn apply_owner_scope_to_api_token(&self, claims: &mut Claims) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if claims.token_id.is_none() {
            return Ok(());
        }
        let conn = self.get_read_conn()?;
        let owner: Option<(String, Option<String>)> = conn.query_row(
            "SELECT home_dir, allowed_roots FROM users WHERE username = ?1",
            params![claims.sub],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?;
        let (home_dir, owner_roots) = owner.ok_or("User account no longer exists")?;
        claims.home_dir = home_dir;
        claims.allowed_roots = Some(Self::narrowed_roots(claims.allowed_roots.as_deref(), owner_roots.as_deref()));
        Ok(())
    }

    pub fn verify_token_allow_expired(&self, token: &str) -> Result<Claims, Box<dyn std::error::Error + Send + Sync>> {
        let mut validation = Validation::default();
        validation.validate_exp = false;
        let token_data = decode::<Claims>(
            token,
            &DecodingKey::from_secret(self.key().as_bytes()),
            &validation,
        )?;

        let mut claims = token_data.claims;
        let conn = self.get_read_conn()?;

        // If it's a persistent API token with a token_id, check DB to ensure it's not revoked
        if let Some(ref tid) = claims.token_id {
            let token_row: Option<(Option<i64>, String)> = conn.query_row(
                "SELECT expires_at, role FROM api_tokens WHERE id = ?1",
                params![tid],
                |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?;

            if token_row.is_none() {
                return Err("API token has been revoked".into());
            }
        }

        let user_row: Option<(String, bool)> = conn.query_row(
            "SELECT role, is_disabled FROM users WHERE username = ?1",
            params![claims.sub],
            |row| Ok((row.get(0)?, row.get::<_, Option<i64>>(1)?.unwrap_or(0) != 0)),
        ).optional()?;

        if let Some((db_role, is_disabled)) = user_row {
            if is_disabled {
                return Err("User account is disabled".into());
            }
            claims.role = db_role;
        }

        Ok(claims)
    }

    pub fn list_accessible_mounts(
        &self,
        username: &str,
        is_admin: bool,
    ) -> Result<Vec<GlobalMount>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let mut stmt = conn.prepare("SELECT id, name, protocol, target_uri, options_json, allowed_users, created_at FROM global_mounts ORDER BY name ASC")?;
        let rows = stmt.query_map([], |row| {
            Ok(GlobalMount {
                id: row.get(0)?,
                name: row.get(1)?,
                protocol: row.get(2)?,
                target_uri: crate::secrets::open(&row.get::<_, String>(3)?),
                options_json: crate::secrets::open(&row.get::<_, String>(4)?),
                allowed_users: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;

        let mut accessible = Vec::new();
        for r in rows {
            let m = r?;
            if is_admin {
                accessible.push(m);
            } else {
                let allowed: Vec<String> = serde_json::from_str(&m.allowed_users).unwrap_or_else(|_| vec!["*".to_string()]);
                if allowed.contains(&"*".to_string()) || allowed.iter().any(|u| u.eq_ignore_ascii_case(username)) {
                    accessible.push(m);
                }
            }
        }

        Ok(accessible)
    }

    pub fn list_all_mounts(&self) -> Result<Vec<GlobalMount>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let mut stmt = conn.prepare("SELECT id, name, protocol, target_uri, options_json, allowed_users, created_at FROM global_mounts ORDER BY name ASC")?;
        let rows = stmt.query_map([], |row| {
            Ok(GlobalMount {
                id: row.get(0)?,
                name: row.get(1)?,
                protocol: row.get(2)?,
                target_uri: crate::secrets::open(&row.get::<_, String>(3)?),
                options_json: crate::secrets::open(&row.get::<_, String>(4)?),
                allowed_users: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;

        let mut all = Vec::new();
        for r in rows {
            all.push(r?);
        }
        Ok(all)
    }

    pub fn create_or_update_mount(
        &self,
        name: &str,
        protocol: &str,
        target_uri: &str,
        options_json: &str,
        allowed_users: &str,
    ) -> Result<GlobalMount, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let now = Utc::now().to_rfc3339();

        conn.execute(
            "INSERT INTO global_mounts (name, protocol, target_uri, options_json, allowed_users, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![name, protocol, crate::secrets::seal_uri(target_uri), crate::secrets::seal(options_json), allowed_users, now],
        )?;

        let id = conn.last_insert_rowid();

        Ok(GlobalMount {
            id,
            name: name.to_string(),
            protocol: protocol.to_string(),
            target_uri: target_uri.to_string(),
            options_json: options_json.to_string(),
            allowed_users: allowed_users.to_string(),
            created_at: now,
        })
    }

    pub fn delete_mount(&self, id: i64) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute("DELETE FROM global_mounts WHERE id = ?1", params![id])?;
        Ok(())
    }

    // Bookmarks Management
    pub fn list_bookmarks(&self, username: &str) -> Result<Vec<UserBookmark>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.get_read_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, username, name, protocol, path, password, created_at
             FROM bookmarks WHERE username = ?1 OR username = '*' ORDER BY id ASC"
        )?;

        let rows = stmt.query_map(params![username], |row| {
            let pass: Option<String> = crate::secrets::open_opt(row.get(5)?);
            Ok(UserBookmark {
                id: row.get(0)?,
                username: row.get(1)?,
                name: row.get(2)?,
                protocol: row.get(3)?,
                path: crate::secrets::open(&row.get::<_, String>(4)?),
                has_password: pass.is_some() && !pass.as_ref().unwrap().is_empty(),
                password: pass,
                created_at: row.get(6)?,
            })
        })?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn create_bookmark(
        &self,
        username: &str,
        name: &str,
        protocol: &str,
        path: &str,
        password: Option<&str>,
    ) -> Result<UserBookmark, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let now = Utc::now().to_rfc3339();

        conn.execute(
            "INSERT INTO bookmarks (username, name, protocol, path, password, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![username, name, protocol, crate::secrets::seal_uri(path), crate::secrets::seal_opt(password), now],
        )?;

        let id = conn.last_insert_rowid();

        Ok(UserBookmark {
            id,
            username: username.to_string(),
            name: name.to_string(),
            protocol: protocol.to_string(),
            path: path.to_string(),
            has_password: password.is_some() && !password.unwrap().is_empty(),
            password: password.map(|s| s.to_string()),
            created_at: now,
        })
    }

    pub fn delete_bookmark(&self, id: i64, username: &str, is_admin: bool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        if is_admin {
            conn.execute("DELETE FROM bookmarks WHERE id = ?1", params![id])?;
        } else {
            conn.execute("DELETE FROM bookmarks WHERE id = ?1 AND username = ?2", params![id, username])?;
        }
        Ok(())
    }

    // User Preferences Management (Cross-Device Sync)
    pub fn get_user_preferences(&self, username: &str) -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.get_read_conn()?;
        let mut stmt = conn.prepare("SELECT preferences_json FROM user_preferences WHERE username = ?1")?;
        let mut rows = stmt.query(params![username])?;
        if let Some(row) = rows.next()? {
            let json_str: String = row.get(0)?;
            Ok(Some(crate::secrets::open_preferences(&json_str)))
        } else {
            Ok(None)
        }
    }

    pub fn save_user_preferences(&self, username: &str, preferences_json: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        // A whole copy saved by a browser does not count as newer than other machines' changes:
        // a new copy starts at the last reset here (or at 0), an existing one keeps its times
        let times = match Self::read_prefs_row(&conn, username) {
            Some((_, times)) => times,
            None => {
                let reset_at: i64 = conn
                    .query_row("SELECT reset_at FROM preference_resets WHERE username = ?1", params![username], |r| r.get(0))
                    .unwrap_or(0);
                let mut t = serde_json::Map::new();
                t.insert("*".into(), reset_at.into());
                t
            }
        };
        Self::write_prefs_row(&conn, username, preferences_json, &times)
    }

    /// The saved copy and its change times; None when nothing is saved
    fn read_prefs_row(conn: &Connection, username: &str) -> Option<(serde_json::Map<String, serde_json::Value>, serde_json::Map<String, serde_json::Value>)> {
        let (text, times): (String, Option<String>) = conn
            .query_row("SELECT preferences_json, key_times FROM user_preferences WHERE username = ?1", params![username], |r| Ok((r.get(0)?, r.get(1)?)))
            .ok()?;
        let as_map = |t: &str| match serde_json::from_str::<serde_json::Value>(t) {
            Ok(serde_json::Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        Some((as_map(&crate::secrets::open_preferences(&text)), times.as_deref().map(as_map).unwrap_or_default()))
    }

    fn write_prefs_row(conn: &Connection, username: &str, preferences_json: &str, times: &serde_json::Map<String, serde_json::Value>) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let now = Utc::now().to_rfc3339();
        let times = serde_json::to_string(times)?;
        conn.execute(
            "INSERT INTO user_preferences (username, preferences_json, updated_at, key_times)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(username) DO UPDATE SET preferences_json = ?2, updated_at = ?3, key_times = ?4",
            params![username, crate::secrets::seal_preferences(preferences_json), now, times],
        )?;
        Ok(())
    }

    /// Saves only the settings a browser changed (#200): each top-level key in `changes`
    /// replaces that key in the saved copy, a `null` removes it, and every other key stays as
    /// it is. Read and write happen under one lock, so two browsers saving at once both count.
    /// Each changed setting is stamped with the time, for other Fleet machines (#196).
    pub fn merge_user_preferences(&self, username: &str, changes: &serde_json::Map<String, serde_json::Value>) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let (mut merged, mut times) = Self::read_prefs_row(&conn, username).unwrap_or_default();
        let now = Utc::now().timestamp_millis();
        for (key, value) in changes {
            if value.is_null() {
                merged.remove(key);
            } else {
                merged.insert(key.clone(), value.clone());
            }
            times.insert(key.clone(), now.into());
        }
        let text = serde_json::to_string(&serde_json::Value::Object(merged))?;
        Self::write_prefs_row(&conn, username, &text, &times)
    }

    /// #196 step 5: the saved copy with each setting's change time (0 when unknown)
    pub fn preferences_with_times(&self, username: &str) -> Option<(serde_json::Map<String, serde_json::Value>, serde_json::Map<String, serde_json::Value>)> {
        let conn = self.db.lock().ok()?;
        let (prefs, times) = Self::read_prefs_row(&conn, username)?;
        let start = times.get("*").and_then(|v| v.as_i64()).unwrap_or(0);
        let mut out = serde_json::Map::new();
        for key in prefs.keys().chain(times.keys()).filter(|k| k.as_str() != "*") {
            out.insert(key.clone(), times.get(key).and_then(|v| v.as_i64()).unwrap_or(start).into());
        }
        Some((prefs, out))
    }

    /// #196 step 5: takes over the settings from another Fleet machine that changed there later
    /// than here (a `null` removes the setting). Returns the settings that were taken over.
    pub fn merge_newer_preferences(
        &self,
        username: &str,
        changes: &serde_json::Map<String, serde_json::Value>,
        times: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let row = Self::read_prefs_row(&conn, username);
        let existed = row.is_some();
        let (mut merged, mut local_times) = row.unwrap_or_else(|| {
            let reset_at: i64 = conn
                .query_row("SELECT reset_at FROM preference_resets WHERE username = ?1", params![username], |r| r.get(0))
                .unwrap_or(0);
            let mut t = serde_json::Map::new();
            t.insert("*".into(), reset_at.into());
            (serde_json::Map::new(), t)
        });
        let start = local_times.get("*").and_then(|v| v.as_i64()).unwrap_or(0);
        let mut taken = Vec::new();
        for (key, value) in changes {
            if key == "*" {
                continue;
            }
            let Some(theirs) = times.get(key).and_then(|v| v.as_i64()) else { continue };
            let ours = local_times.get(key).and_then(|v| v.as_i64()).unwrap_or(start);
            if theirs <= ours {
                continue;
            }
            if value.is_null() {
                merged.remove(key);
            } else {
                merged.insert(key.clone(), value.clone());
            }
            local_times.insert(key.clone(), theirs.into());
            taken.push(key.clone());
        }
        if !taken.is_empty() || !existed && !merged.is_empty() {
            let text = serde_json::to_string(&serde_json::Value::Object(merged))?;
            Self::write_prefs_row(&conn, username, &text, &local_times)?;
        }
        Ok(taken)
    }

    pub fn reset_user_preferences(&self, username: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute(
            "DELETE FROM user_preferences WHERE username = ?1",
            params![username],
        )?;
        conn.execute(
            "INSERT INTO preference_resets (username, reset_at) VALUES (?1, ?2)
             ON CONFLICT(username) DO UPDATE SET reset_at = ?2",
            params![username, Utc::now().timestamp_millis()],
        )?;
        Ok(())
    }

    // Security Settings
    // ---------------- Two-factor authentication (#206) ----------------

    pub fn two_factor(&self, username: &str) -> TwoFactor {
        let Ok(conn) = self.get_read_conn() else { return TwoFactor::default() };
        conn.query_row(
            "SELECT secret, pending, recovery, last_step FROM two_factor WHERE username = ?1",
            params![username],
            |r| {
                let recovery: String = r.get(2)?;
                Ok(TwoFactor {
                    secret: r.get::<_, Option<String>>(0)?.filter(|s| !s.is_empty()),
                    pending: r.get::<_, Option<String>>(1)?.filter(|s| !s.is_empty()),
                    recovery: serde_json::from_str(&recovery).unwrap_or_default(),
                    last_step: r.get(3)?,
                })
            },
        ).optional().ok().flatten().unwrap_or_default()
    }

    pub fn two_factor_enabled(&self, username: &str) -> bool {
        self.get_read_conn().ok().and_then(|conn| {
            conn.query_row(
                "SELECT 1 FROM two_factor WHERE username = ?1 AND secret IS NOT NULL AND secret != ''",
                params![username],
                |r| r.get::<_, i64>(0),
            ).optional().ok().flatten()
        }).is_some()
    }

    /// Starts setting up 2FA: keeps the new secret (encrypted) until a code confirms it
    pub fn set_two_factor_pending(&self, username: &str, secret: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute(
            "INSERT INTO two_factor (username, pending) VALUES (?1, ?2)
             ON CONFLICT(username) DO UPDATE SET pending = ?2",
            params![username, crate::secrets::seal(secret)],
        )?;
        Ok(())
    }

    /// The secret being set up, readable
    pub fn two_factor_pending_secret(&self, username: &str) -> Option<String> {
        self.two_factor(username).pending.map(|p| crate::secrets::open(&p)).filter(|s| !s.is_empty())
    }

    /// Turns 2FA on with the confirmed secret; returns the recovery codes to show once
    pub fn enable_two_factor(&self, username: &str, step: i64) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
        let (codes, hashes) = totp::generate_recovery_codes();
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let changed = conn.execute(
            "UPDATE two_factor SET secret = pending, pending = NULL, recovery = ?2, last_step = ?3, enabled_at = ?4
             WHERE username = ?1 AND pending IS NOT NULL",
            params![username, serde_json::to_string(&hashes)?, step, Utc::now().timestamp()],
        )?;
        if changed == 0 {
            return Err("Start the setup again".into());
        }
        Ok(codes)
    }

    pub fn disable_two_factor(&self, username: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute("DELETE FROM two_factor WHERE username = ?1", params![username])?;
        Ok(())
    }

    /// New recovery codes (the old ones stop working); returns them to show once
    pub fn renew_recovery_codes(&self, username: &str) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
        let (codes, hashes) = totp::generate_recovery_codes();
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute("UPDATE two_factor SET recovery = ?2 WHERE username = ?1", params![username, serde_json::to_string(&hashes)?])?;
        Ok(codes)
    }

    /// Checks a 6-digit code or a recovery code. A code that works is used up. Returns a note
    /// for the activity log, or why it was refused.
    pub fn check_second_factor(&self, username: &str, input: &str) -> Result<String, String> {
        let tf = self.two_factor(username);
        let Some(sealed) = tf.secret.as_deref() else {
            return Err("Two-factor authentication is not turned on".into());
        };
        let input = input.trim();
        if input.is_empty() {
            return Err("Enter the code from your authenticator app".into());
        }
        let conn = self.db.lock().map_err(|_| "DB lock poisoned".to_string())?;
        if totp::looks_like_recovery_code(input) {
            let hash = totp::hash_recovery_code(input);
            let mut left = tf.recovery.clone();
            let Some(pos) = left.iter().position(|h| *h == hash) else {
                return Err("That code is not valid".into());
            };
            left.remove(pos);
            conn.execute(
                "UPDATE two_factor SET recovery = ?2 WHERE username = ?1",
                params![username, serde_json::to_string(&left).unwrap_or_else(|_| "[]".into())],
            ).map_err(|e| e.to_string())?;
            return Ok(format!("recovery code used, {} left", left.len()));
        }
        let secret = crate::secrets::open(sealed);
        if secret.is_empty() {
            return Err("Brum cannot read the two-factor secret (its encryption key changed). An administrator can reset two-factor authentication for this account.".into());
        }
        match totp::verify_code(&secret, input, tf.last_step) {
            // Only a newer step is saved, so two tries at the same moment cannot both use one code
            Some(step) => match conn.execute(
                "UPDATE two_factor SET last_step = ?2 WHERE username = ?1 AND last_step < ?2",
                params![username, step as i64],
            ) {
                Ok(1) => Ok("authenticator code".into()),
                _ => Err("That code was already used. Wait for the next one.".into()),
            },
            None => Err("That code is not valid".into()),
        }
    }

    /// Whether the account signs in through single sign-on (its identity service handles 2FA)
    pub fn is_single_sign_on(&self, username: &str) -> bool {
        self.get_read_conn().ok().and_then(|conn| {
            conn.query_row("SELECT password_hash FROM users WHERE username = ?1", params![username], |r| r.get::<_, String>(0)).optional().ok().flatten()
        }).is_some_and(|h| h == "OIDC_MANAGED")
    }

    /// The admin requires 2FA for this account's role and it is not set up yet: the login can do
    /// nothing but set it up (a login made with a code on another Fleet machine already has one)
    /// The admin requires a confirmed address for this account's role and it has none (#207).
    /// `email_on` is asked only when it matters (it reads the email settings).
    pub fn needs_email(&self, claims: &Claims, email_on: impl FnOnce() -> bool) -> bool {
        claims.token_id.is_none()
            && self.sessions.rules().email_rule(&claims.role) == "require"
            && self.get_user_by_username(&claims.sub).ok().flatten().is_some()
            && !self.email_confirmed(&claims.sub)
            && !self.is_single_sign_on(&claims.sub)
            && email_on()
    }

    pub fn needs_two_factor_setup(&self, claims: &Claims) -> bool {
        let rules = self.sessions.rules();
        !claims.mfa && rules.requires_2fa(&claims.role) && !self.two_factor_enabled(&claims.sub) && !self.is_single_sign_on(&claims.sub)
    }

    /// Names of the accounts with 2FA on
    pub fn two_factor_usernames(&self) -> std::collections::HashSet<String> {
        let Ok(conn) = self.get_read_conn() else { return Default::default() };
        let Ok(mut stmt) = conn.prepare("SELECT username FROM two_factor WHERE secret IS NOT NULL AND secret != ''") else { return Default::default() };
        stmt.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// An admin turns off someone's 2FA (lost phone): also forgets their remembered browsers and
    /// ends all their logins
    pub fn reset_two_factor(&self, username: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        {
            let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
            conn.execute("DELETE FROM two_factor WHERE username = ?1", params![username])?;
            conn.execute("DELETE FROM trusted_devices WHERE username = ?1", params![username])?;
        }
        self.end_all_sessions(username)
    }

    // ---- Remembered browsers ----

    fn device_key_hash(key: &str) -> String {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(key.trim().as_bytes()))
    }

    /// Remembers this browser; returns the key to keep in its cookie
    pub fn remember_device(&self, username: &str, label: &str) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        use rand::RngCore;
        let mut raw = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut raw);
        let key = hex::encode(raw);
        let generation = self.session_generation(username)?;
        let now = Utc::now().timestamp();
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute(
            "INSERT INTO trusted_devices (username, key_hash, label, created_at, last_used_at, session_gen) VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
            params![username, Self::device_key_hash(&key), label, now, generation],
        )?;
        Ok(key)
    }

    /// Whether this browser's key lets the account skip the code: the admin setting is on, the
    /// browser was remembered within that many days, and the account's logins were not ended
    /// since (password change, reset, disabled).
    pub fn device_remembered(&self, username: &str, key: Option<&str>) -> bool {
        let days = self.sessions.rules().remember_2fa_days;
        let Some(key) = key.map(str::trim).filter(|k| k.len() >= 32) else { return false };
        if days == 0 {
            return false;
        }
        let Ok(generation) = self.session_generation(username) else { return false };
        let since = Utc::now().timestamp() - days as i64 * 86400;
        let Ok(conn) = self.db.lock() else { return false };
        conn.execute(
            "UPDATE trusted_devices SET last_used_at = ?4 WHERE username = ?1 AND key_hash = ?2 AND created_at >= ?3 AND session_gen = ?5",
            params![username, Self::device_key_hash(key), since, Utc::now().timestamp(), generation],
        ).map(|n| n == 1).unwrap_or(false)
    }

    /// The account's remembered browsers that still count: (id, label, remembered at, last used)
    pub fn list_remembered_devices(&self, username: &str) -> Vec<(i64, String, i64, i64)> {
        let days = self.sessions.rules().remember_2fa_days;
        let Ok(generation) = self.session_generation(username) else { return Vec::new() };
        let since = Utc::now().timestamp() - days as i64 * 86400;
        let Ok(conn) = self.get_read_conn() else { return Vec::new() };
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, label, created_at, last_used_at FROM trusted_devices
             WHERE username = ?1 AND created_at >= ?2 AND session_gen = ?3 ORDER BY last_used_at DESC",
        ) else { return Vec::new() };
        stmt.query_map(params![username, since, generation], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Forgets one remembered browser (None: all of them); returns how many
    pub fn forget_devices(&self, username: &str, id: Option<i64>) -> usize {
        let Ok(conn) = self.db.lock() else { return 0 };
        match id {
            Some(id) => conn.execute("DELETE FROM trusted_devices WHERE username = ?1 AND id = ?2", params![username, id]),
            None => conn.execute("DELETE FROM trusted_devices WHERE username = ?1", params![username]),
        }.unwrap_or(0)
    }

    fn challenge_key(&self) -> Vec<u8> {
        use sha2::{Digest, Sha256};
        Sha256::digest(format!("brum-2fa-challenge:{}", self.key()).as_bytes()).to_vec()
    }

    /// After the right password, for an account with 2FA on: the step that waits for the code
    pub fn make_two_factor_challenge(&self, username: &str) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        let claims = TwoFactorChallenge {
            sub: username.to_string(),
            purpose: "2fa".into(),
            session_gen: self.session_generation(username)?,
            exp: (Utc::now() + Duration::minutes(CHALLENGE_MINUTES)).timestamp(),
        };
        Ok(encode(&Header::default(), &claims, &EncodingKey::from_secret(&self.challenge_key()))?)
    }

    /// The account of a valid challenge. It ends early when the account's logins were ended
    /// (password changed, disabled, 2FA reset) in between.
    pub fn verify_two_factor_challenge(&self, token: &str) -> Result<String, String> {
        let expired = || "The sign-in step expired. Please enter your password again.".to_string();
        let data = decode::<TwoFactorChallenge>(token, &DecodingKey::from_secret(&self.challenge_key()), &Validation::default())
            .map_err(|_| expired())?;
        if data.claims.purpose != "2fa" {
            return Err(expired());
        }
        if self.session_generation(&data.claims.sub).map_err(|e| e.to_string())? != data.claims.session_gen {
            return Err(expired());
        }
        Ok(data.claims.sub)
    }

    /// The admin's sign-in and locking rules as they apply right now (#206)
    pub fn session_rules(&self) -> session::SessionRules {
        self.sessions.rules()
    }

    /// The login lifetime in hours, for the login cookie
    pub fn login_hours(&self) -> u64 {
        self.sessions.login_hours()
    }

    fn read_session_rules(conn: &Connection) -> session::SessionRules {
        let d = session::SessionRules::default();
        let get = |key: &str| conn.query_row("SELECT value FROM security_settings WHERE key = ?1", params![key], |r| r.get::<_, String>(0)).ok();
        session::SessionRules {
            login_hours: d.login_hours,
            auto_lock_enabled: get("auto_lock_enabled").map(|v| v == "true").unwrap_or(d.auto_lock_enabled),
            lock_minutes: get("auto_lock_minutes").and_then(|v| v.parse().ok()).unwrap_or(d.lock_minutes),
            idle_signout_hours: get("session_timeout_hours").and_then(|v| v.parse().ok()).unwrap_or(d.idle_signout_hours),
            lock_waits_for_copies: get("lock_prevented_by_tasks").map(|v| v == "true").unwrap_or(d.lock_waits_for_copies),
            require_2fa_roles: get("require_2fa_roles").and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default(),
            lock_requires_2fa: get("lock_requires_2fa").map(|v| v == "true").unwrap_or(d.lock_requires_2fa),
            remember_2fa_days: get("remember_2fa_days").and_then(|v| v.parse().ok()).unwrap_or(d.remember_2fa_days),
            // Roles the admin has not chosen for keep the default (Remind)
            email_rules: {
                let mut rules = d.email_rules.clone();
                if let Some(saved) = get("email_rules").and_then(|v| serde_json::from_str::<std::collections::BTreeMap<String, String>>(&v).ok()) {
                    rules.extend(saved);
                }
                rules
            },
        }
    }

    /// Saves the locking rules and puts all of them (also the lifetime) in force at once.
    /// The lifetime itself is saved by the caller, as the `server.session_duration_hours` setting.
    pub fn set_session_rules(&self, rules: &session::SessionRules) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        rules.validate()?;
        {
            let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
            for (key, value) in [
                ("auto_lock_enabled", rules.auto_lock_enabled.to_string()),
                ("auto_lock_minutes", rules.lock_minutes.to_string()),
                ("session_timeout_hours", rules.idle_signout_hours.to_string()),
                ("lock_prevented_by_tasks", rules.lock_waits_for_copies.to_string()),
                ("require_2fa_roles", serde_json::to_string(&rules.require_2fa_roles)?),
                ("lock_requires_2fa", rules.lock_requires_2fa.to_string()),
                ("remember_2fa_days", rules.remember_2fa_days.to_string()),
                ("email_rules", serde_json::to_string(&rules.email_rules)?),
            ] {
                conn.execute("INSERT OR REPLACE INTO security_settings (key, value) VALUES (?1, ?2)", params![key, value])?;
            }
            // Turning "remember this device" off forgets every remembered browser, so turning
            // it on again later does not bring old ones back
            if rules.remember_2fa_days == 0 {
                conn.execute("DELETE FROM trusted_devices", [])?;
            }
        }
        self.sessions.set_rules(rules.clone());
        Ok(())
    }

    /// Puts a new login lifetime in force (saved elsewhere)
    pub fn set_login_hours(&self, hours: u64) {
        let rules = session::SessionRules { login_hours: hours.clamp(1, session::MAX_LOGIN_HOURS), ..self.sessions.rules() };
        self.sessions.set_rules(rules);
    }

    /// The login id the session rules apply to: a login (not an API token) made by this machine.
    /// Logins from other Fleet machines follow the rules of the machine that made them.
    fn rules_sid<'a>(&self, claims: &'a Claims) -> Option<&'a str> {
        if claims.token_id.is_some() || claims.origin.as_deref().is_some_and(|o| o != self.machine_id) {
            return None;
        }
        claims.sid.as_deref()
    }

    /// Applies the sign-in and locking rules to a verified login. `copies_running` tells whether
    /// the user has copies or moves running (asked only when it matters).
    pub fn check_session(&self, claims: &Claims, copies_running: impl FnOnce() -> bool) -> session::SessionStatus {
        let Some(sid) = self.rules_sid(claims) else { return session::SessionStatus::Active };
        let (status, change) = self.sessions.check(sid, claims.iat, Utc::now().timestamp(), copies_running);
        match change {
            session::Change::Locked => {
                tracing::info!(user = %claims.sub, "Login locked after a while without use");
                self.save_lock(sid, claims.exp);
            }
            session::Change::SignedOut => {
                tracing::info!(user = %claims.sub, "Signed out after a while without use");
                if let Err(e) = self.revoke_session(claims) {
                    tracing::warn!("Could not end an idle login: {}", e);
                }
            }
            session::Change::None => {}
        }
        status
    }

    fn save_lock(&self, sid: &str, expires_at: i64) {
        let res = self.db.lock().map_err(|_| "DB lock poisoned".to_string()).and_then(|conn| {
            conn.execute("INSERT OR REPLACE INTO locked_sessions (sid, expires_at) VALUES (?1, ?2)", params![sid, expires_at])
                .map_err(|e| e.to_string())
        });
        if let Err(e) = res {
            tracing::warn!("Could not save a locked login: {}", e);
        }
    }

    /// Locks this login (the lock screen). Only unlocking or signing out works until then.
    pub fn lock_session(&self, claims: &Claims) {
        if let Some(sid) = self.rules_sid(claims) {
            if self.sessions.lock(sid) {
                self.save_lock(sid, claims.exp);
            }
        }
    }

    /// Unlocks this login after its password was checked
    pub fn unlock_session(&self, claims: &Claims) {
        if let Some(sid) = self.rules_sid(claims) {
            self.sessions.unlock(sid);
            if let Ok(conn) = self.db.lock() {
                let _ = conn.execute("DELETE FROM locked_sessions WHERE sid = ?1", params![sid]);
            }
        }
    }

    pub fn is_session_locked(&self, claims: &Claims) -> bool {
        self.rules_sid(claims).is_some_and(|sid| self.sessions.is_locked(sid))
    }

    /// The user did something in the page: the idle time starts again (not while locked)
    pub fn touch_session(&self, claims: &Claims) {
        if let Some(sid) = self.rules_sid(claims) {
            self.sessions.touch(sid);
        }
    }

    /// A server-wide setting the admin changed in the web page
    pub fn get_server_setting(&self, key: &str) -> Option<String> {
        let conn = self.get_read_conn().ok()?;
        conn.query_row("SELECT value FROM server_settings WHERE key = ?1", params![key], |r| r.get::<_, String>(0)).ok()
    }

    pub fn set_server_setting(&self, key: &str, value: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute("INSERT OR REPLACE INTO server_settings (key, value) VALUES (?1, ?2)", params![key, value])?;
        Ok(())
    }

    pub fn delete_server_setting(&self, key: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute("DELETE FROM server_settings WHERE key = ?1", params![key])?;
        Ok(())
    }

    /// Server settings saved in Brum instead of config.toml (#195), secrets decrypted
    pub fn saved_config_settings(&self) -> std::collections::BTreeMap<String, serde_json::Value> {
        match self.get_read_conn() {
            Ok(conn) => crate::config::saved::read_from_conn(&conn),
            Err(_) => Default::default(),
        }
    }

    /// Saves or removes (None) several server settings at once: all of them or none
    pub fn save_config_settings(&self, changes: &[(String, Option<String>)]) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let mut conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let tx = conn.transaction()?;
        for (key, value) in changes {
            let db_key = format!("{}{}", crate::config::saved::KEY_PREFIX, key);
            match value {
                Some(v) => tx.execute("INSERT OR REPLACE INTO server_settings (key, value) VALUES (?1, ?2)", params![db_key, v])?,
                None => tx.execute("DELETE FROM server_settings WHERE key = ?1", params![db_key])?,
            };
        }
        tx.commit()?;
        Ok(())
    }

    // ---------------- LINK SHARING & ADVANCED SHARING CENTER ----------------
    pub fn create_share(
        &self,
        username: &str,
        path: &str,
        name: &str,
        is_dir: bool,
        allow_upload: bool,
        allow_view: bool,
        allow_download: bool,
        password: Option<&str>,
        expires_at: Option<&str>,
        max_downloads: u64,
        allowed_emails: Option<&str>,
        require_email: bool,
        watermark_enabled: bool,
        watermark_text: Option<&str>,
    ) -> Result<ShareItem, Box<dyn std::error::Error + Send + Sync>> {
        use rand::RngCore;
        let mut token_bytes = [0u8; 16];
        rand::rngs::OsRng.fill_bytes(&mut token_bytes);
        let token = hex::encode(token_bytes);
        let now = Utc::now().to_rfc3339();

        let password_hash = if let Some(pass) = password {
            if !pass.trim().is_empty() {
                let salt = SaltString::generate(&mut OsRng);
                let argon2 = Argon2::default();
                Some(
                    argon2
                        .hash_password(pass.as_bytes(), &salt)
                        .map_err(|e| format!("Password hashing failed: {}", e))?
                        .to_string(),
                )
            } else {
                None
            }
        } else {
            None
        };

        let has_password = password_hash.is_some();
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;

        conn.execute(
            "INSERT INTO shares (token, path, name, is_dir, allow_upload, allow_view, allow_download, password_hash, expires_at, created_by, created_at, download_count, max_downloads, allowed_emails, require_email, watermark_enabled, watermark_text, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, ?12, ?13, ?14, ?15, ?16, 'active')",
            params![
                token,
                path,
                name,
                if is_dir { 1 } else { 0 },
                if allow_upload { 1 } else { 0 },
                if allow_view { 1 } else { 0 },
                if allow_download { 1 } else { 0 },
                password_hash,
                expires_at,
                username,
                now,
                max_downloads as i64,
                allowed_emails,
                if require_email { 1 } else { 0 },
                if watermark_enabled { 1 } else { 0 },
                watermark_text,
            ],
        )?;

        let id = conn.last_insert_rowid();

        Ok(ShareItem {
            id,
            token,
            path: path.to_string(),
            name: name.to_string(),
            is_dir,
            allow_upload,
            allow_view,
            allow_download,
            has_password,
            password_hash: None,
            expires_at: expires_at.map(|s| s.to_string()),
            created_by: username.to_string(),
            created_at: now,
            download_count: 0,
            max_downloads,
            allowed_emails: allowed_emails.map(|s| s.to_string()),
            require_email,
            watermark_enabled,
            watermark_text: watermark_text.map(|s| s.to_string()),
            status: "active".to_string(),
            total_visits: 0,
            total_previews: 0,
        })
    }

    pub fn update_share(
        &self,
        id: i64,
        username: &str,
        is_admin: bool,
        name: &str,
        allow_upload: bool,
        allow_view: bool,
        allow_download: bool,
        new_password: Option<Option<&str>>,
        expires_at: Option<Option<&str>>,
        max_downloads: u64,
        allowed_emails: Option<&str>,
        require_email: bool,
        watermark_enabled: bool,
        watermark_text: Option<&str>,
        status: Option<&str>,
    ) -> Result<ShareItem, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;

        let existing = if is_admin {
            self.get_share_by_id_internal(&conn, id)?
        } else {
            let item = self.get_share_by_id_internal(&conn, id)?;
            if let Some(ref s) = item {
                if s.created_by != username {
                    return Err("Access denied".into());
                }
            }
            item
        }.ok_or("Share not found")?;

        let password_hash = match new_password {
            Some(Some(pass)) if !pass.trim().is_empty() => {
                let salt = SaltString::generate(&mut OsRng);
                let argon2 = Argon2::default();
                Some(Some(
                    argon2
                        .hash_password(pass.as_bytes(), &salt)
                        .map_err(|e| format!("Password hashing failed: {}", e))?
                        .to_string(),
                ))
            }
            Some(None) => Some(None),
            Some(Some(_)) => Some(None),
            None => None,
        };

        let resolved_exp = match expires_at {
            Some(opt) => opt.map(|s| s.to_string()),
            None => existing.expires_at.clone(),
        };

        let resolved_status = status.unwrap_or(&existing.status);

        if let Some(pass_opt) = password_hash {
            conn.execute(
                "UPDATE shares SET name = ?1, allow_upload = ?2, allow_view = ?3, allow_download = ?4, password_hash = ?5, expires_at = ?6, max_downloads = ?7, allowed_emails = ?8, require_email = ?9, watermark_enabled = ?10, watermark_text = ?11, status = ?12 WHERE id = ?13",
                params![
                    name,
                    if allow_upload { 1 } else { 0 },
                    if allow_view { 1 } else { 0 },
                    if allow_download { 1 } else { 0 },
                    pass_opt,
                    resolved_exp,
                    max_downloads as i64,
                    allowed_emails,
                    if require_email { 1 } else { 0 },
                    if watermark_enabled { 1 } else { 0 },
                    watermark_text,
                    resolved_status,
                    id,
                ],
            )?;
        } else {
            conn.execute(
                "UPDATE shares SET name = ?1, allow_upload = ?2, allow_view = ?3, allow_download = ?4, expires_at = ?5, max_downloads = ?6, allowed_emails = ?7, require_email = ?8, watermark_enabled = ?9, watermark_text = ?10, status = ?11 WHERE id = ?12",
                params![
                    name,
                    if allow_upload { 1 } else { 0 },
                    if allow_view { 1 } else { 0 },
                    if allow_download { 1 } else { 0 },
                    resolved_exp,
                    max_downloads as i64,
                    allowed_emails,
                    if require_email { 1 } else { 0 },
                    if watermark_enabled { 1 } else { 0 },
                    watermark_text,
                    resolved_status,
                    id,
                ],
            )?;
        }

        self.get_share_by_id(id)?.ok_or("Failed to fetch updated share".into())
    }

    fn get_share_by_id_internal(&self, conn: &Connection, id: i64) -> Result<Option<ShareItem>, Box<dyn std::error::Error + Send + Sync>> {
        let mut stmt = conn.prepare("SELECT id, token, path, name, is_dir, allow_upload, allow_view, allow_download, password_hash, expires_at, created_by, created_at, download_count, max_downloads, allowed_emails, require_email, watermark_enabled, watermark_text, status FROM shares WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;

        if let Some(r) = rows.next()? {
            let pass_hash: Option<String> = r.get(8)?;
            Ok(Some(ShareItem {
                id: r.get(0)?,
                token: r.get(1)?,
                path: r.get(2)?,
                name: r.get(3)?,
                is_dir: r.get::<_, i64>(4)? == 1,
                allow_upload: r.get::<_, i64>(5)? == 1,
                allow_view: r.get::<_, Option<i64>>(6)?.unwrap_or(1) == 1,
                allow_download: r.get::<_, Option<i64>>(7)?.unwrap_or(1) == 1,
                has_password: pass_hash.is_some(),
                password_hash: pass_hash,
                expires_at: r.get(9)?,
                created_by: r.get(10)?,
                created_at: r.get(11)?,
                download_count: r.get::<_, i64>(12)? as u64,
                max_downloads: r.get::<_, i64>(13)? as u64,
                allowed_emails: r.get(14)?,
                require_email: r.get::<_, Option<i64>>(15)?.unwrap_or(0) == 1,
                watermark_enabled: r.get::<_, Option<i64>>(16)?.unwrap_or(0) == 1,
                watermark_text: r.get(17)?,
                status: r.get::<_, Option<String>>(18)?.unwrap_or_else(|| "active".to_string()),
                total_visits: 0,
                total_previews: 0,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn get_share_by_id(&self, id: i64) -> Result<Option<ShareItem>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let mut item = self.get_share_by_id_internal(&conn, id)?;
        if let Some(ref mut s) = item {
            let mut v_stmt = conn.prepare("SELECT COUNT(1) FROM share_access_logs WHERE share_id = ?1 AND action = 'visit'")?;
            let visits: i64 = v_stmt.query_row(params![id], |r| r.get(0)).unwrap_or(0);
            let mut p_stmt = conn.prepare("SELECT COUNT(1) FROM share_access_logs WHERE share_id = ?1 AND action = 'preview'")?;
            let previews: i64 = p_stmt.query_row(params![id], |r| r.get(0)).unwrap_or(0);
            s.total_visits = visits as u64;
            s.total_previews = previews as u64;
        }
        Ok(item)
    }

    pub fn list_shares(&self, username: &str, is_admin: bool) -> Result<Vec<ShareItem>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.get_read_conn()?;
        let mut list = Vec::new();

        let query = if is_admin {
            "SELECT s.id, s.token, s.path, s.name, s.is_dir, s.allow_upload, s.allow_view, s.allow_download,
                    s.password_hash, s.expires_at, s.created_by, s.created_at, s.download_count, s.max_downloads,
                    s.allowed_emails, s.require_email, s.watermark_enabled, s.watermark_text, s.status,
                    (SELECT COUNT(1) FROM share_access_logs l WHERE l.share_id = s.id AND l.action = 'visit') as visits,
                    (SELECT COUNT(1) FROM share_access_logs l WHERE l.share_id = s.id AND l.action = 'preview') as previews
             FROM shares s ORDER BY s.id DESC"
        } else {
            "SELECT s.id, s.token, s.path, s.name, s.is_dir, s.allow_upload, s.allow_view, s.allow_download,
                    s.password_hash, s.expires_at, s.created_by, s.created_at, s.download_count, s.max_downloads,
                    s.allowed_emails, s.require_email, s.watermark_enabled, s.watermark_text, s.status,
                    (SELECT COUNT(1) FROM share_access_logs l WHERE l.share_id = s.id AND l.action = 'visit') as visits,
                    (SELECT COUNT(1) FROM share_access_logs l WHERE l.share_id = s.id AND l.action = 'preview') as previews
             FROM shares s WHERE s.created_by = ?1 ORDER BY s.id DESC"
        };

        if is_admin {
            let mut stmt = conn.prepare(query)?;
            let rows = stmt.query_map([], |r| {
                let pass_hash: Option<String> = r.get(8)?;
                Ok(ShareItem {
                    id: r.get(0)?,
                    token: r.get(1)?,
                    path: r.get(2)?,
                    name: r.get(3)?,
                    is_dir: r.get::<_, i64>(4)? == 1,
                    allow_upload: r.get::<_, i64>(5)? == 1,
                    allow_view: r.get::<_, Option<i64>>(6)?.unwrap_or(1) == 1,
                    allow_download: r.get::<_, Option<i64>>(7)?.unwrap_or(1) == 1,
                    has_password: pass_hash.is_some(),
                    password_hash: None,
                    expires_at: r.get(9)?,
                    created_by: r.get(10)?,
                    created_at: r.get(11)?,
                    download_count: r.get::<_, i64>(12)? as u64,
                    max_downloads: r.get::<_, i64>(13)? as u64,
                    allowed_emails: r.get(14)?,
                    require_email: r.get::<_, Option<i64>>(15)?.unwrap_or(0) == 1,
                    watermark_enabled: r.get::<_, Option<i64>>(16)?.unwrap_or(0) == 1,
                    watermark_text: r.get(17)?,
                    status: r.get::<_, Option<String>>(18)?.unwrap_or_else(|| "active".to_string()),
                    total_visits: r.get::<_, Option<i64>>(19)?.unwrap_or(0) as u64,
                    total_previews: r.get::<_, Option<i64>>(20)?.unwrap_or(0) as u64,
                })
            })?;
            for r in rows {
                list.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(query)?;
            let rows = stmt.query_map(params![username], |r| {
                let pass_hash: Option<String> = r.get(8)?;
                Ok(ShareItem {
                    id: r.get(0)?,
                    token: r.get(1)?,
                    path: r.get(2)?,
                    name: r.get(3)?,
                    is_dir: r.get::<_, i64>(4)? == 1,
                    allow_upload: r.get::<_, i64>(5)? == 1,
                    allow_view: r.get::<_, Option<i64>>(6)?.unwrap_or(1) == 1,
                    allow_download: r.get::<_, Option<i64>>(7)?.unwrap_or(1) == 1,
                    has_password: pass_hash.is_some(),
                    password_hash: None,
                    expires_at: r.get(9)?,
                    created_by: r.get(10)?,
                    created_at: r.get(11)?,
                    download_count: r.get::<_, i64>(12)? as u64,
                    max_downloads: r.get::<_, i64>(13)? as u64,
                    allowed_emails: r.get(14)?,
                    require_email: r.get::<_, Option<i64>>(15)?.unwrap_or(0) == 1,
                    watermark_enabled: r.get::<_, Option<i64>>(16)?.unwrap_or(0) == 1,
                    watermark_text: r.get(17)?,
                    status: r.get::<_, Option<String>>(18)?.unwrap_or_else(|| "active".to_string()),
                    total_visits: r.get::<_, Option<i64>>(19)?.unwrap_or(0) as u64,
                    total_previews: r.get::<_, Option<i64>>(20)?.unwrap_or(0) as u64,
                })
            })?;
            for r in rows {
                list.push(r?);
            }
        }

        Ok(list)
    }

    pub fn get_share_by_token(&self, token: &str) -> Result<Option<ShareItem>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.get_read_conn()?;
        let mut stmt = conn.prepare("SELECT id, token, path, name, is_dir, allow_upload, allow_view, allow_download, password_hash, expires_at, created_by, created_at, download_count, max_downloads, allowed_emails, require_email, watermark_enabled, watermark_text, status FROM shares WHERE token = ?1")?;
        let mut rows = stmt.query(params![token])?;

        if let Some(r) = rows.next()? {
            let pass_hash: Option<String> = r.get(8)?;
            Ok(Some(ShareItem {
                id: r.get(0)?,
                token: r.get(1)?,
                path: r.get(2)?,
                name: r.get(3)?,
                is_dir: r.get::<_, i64>(4)? == 1,
                allow_upload: r.get::<_, i64>(5)? == 1,
                allow_view: r.get::<_, Option<i64>>(6)?.unwrap_or(1) == 1,
                allow_download: r.get::<_, Option<i64>>(7)?.unwrap_or(1) == 1,
                has_password: pass_hash.is_some(),
                password_hash: pass_hash,
                expires_at: r.get(9)?,
                created_by: r.get(10)?,
                created_at: r.get(11)?,
                download_count: r.get::<_, i64>(12)? as u64,
                max_downloads: r.get::<_, i64>(13)? as u64,
                allowed_emails: r.get(14)?,
                require_email: r.get::<_, Option<i64>>(15)?.unwrap_or(0) == 1,
                watermark_enabled: r.get::<_, Option<i64>>(16)?.unwrap_or(0) == 1,
                watermark_text: r.get(17)?,
                status: r.get::<_, Option<String>>(18)?.unwrap_or_else(|| "active".to_string()),
                total_visits: 0,
                total_previews: 0,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn delete_share(&self, id: i64, username: &str, is_admin: bool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        if is_admin {
            conn.execute("DELETE FROM shares WHERE id = ?1", params![id])?;
        } else {
            conn.execute("DELETE FROM shares WHERE id = ?1 AND created_by = ?2", params![id, username])?;
        }
        Ok(())
    }

    pub fn revoke_share(&self, id: i64, username: &str, is_admin: bool, revoke: bool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let status = if revoke { "revoked" } else { "active" };
        if is_admin {
            conn.execute("UPDATE shares SET status = ?1 WHERE id = ?2", params![status, id])?;
        } else {
            conn.execute("UPDATE shares SET status = ?1 WHERE id = ?2 AND created_by = ?3", params![status, id, username])?;
        }
        Ok(())
    }

    pub fn increment_share_downloads(&self, token: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        conn.execute("UPDATE shares SET download_count = download_count + 1 WHERE token = ?1", params![token])?;
        Ok(())
    }

    pub fn log_share_access(
        &self,
        share_id: i64,
        token: &str,
        visitor_email: Option<&str>,
        ip_address: &str,
        user_agent: Option<&str>,
        action: &str,
        target_file: Option<&str>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO share_access_logs (share_id, token, visitor_email, ip_address, user_agent, action, target_file, accessed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![share_id, token, visitor_email, ip_address, user_agent, action, target_file, now],
        )?;
        Ok(())
    }

    pub fn get_share_logs(
        &self,
        share_id: i64,
        username: &str,
        is_admin: bool,
    ) -> Result<Vec<ShareAccessLog>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|_| "DB lock poisoned")?;
        let mut owner_check = if is_admin {
            conn.prepare("SELECT id FROM shares WHERE id = ?1")?
        } else {
            conn.prepare("SELECT id FROM shares WHERE id = ?1 AND created_by = ?2")?
        };
        let mut check_rows = if is_admin {
            owner_check.query(params![share_id])?
        } else {
            owner_check.query(params![share_id, username])?
        };
        if check_rows.next()?.is_none() {
            return Err("Share not found or access denied".into());
        }

        let mut stmt = conn.prepare(
            "SELECT id, share_id, token, visitor_email, ip_address, user_agent, action, target_file, accessed_at
             FROM share_access_logs WHERE share_id = ?1 ORDER BY id DESC LIMIT 500"
        )?;
        let rows = stmt.query_map(params![share_id], |r| {
            Ok(ShareAccessLog {
                id: r.get(0)?,
                share_id: r.get(1)?,
                token: r.get(2)?,
                visitor_email: r.get(3)?,
                ip_address: r.get(4)?,
                user_agent: r.get(5)?,
                action: r.get(6)?,
                target_file: r.get(7)?,
                accessed_at: r.get(8)?,
            })
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn verify_share_email(&self, token: &str, email: &str) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        if let Some(share) = self.get_share_by_token(token)? {
            if !share.require_email {
                return Ok(true);
            }
            if let Some(ref allowed) = share.allowed_emails {
                let email_clean = email.trim().to_lowercase();
                if email_clean.is_empty() {
                    return Ok(false);
                }
                if let Ok(emails_vec) = serde_json::from_str::<Vec<String>>(allowed) {
                    return Ok(emails_vec.iter().any(|e| {
                        let t = e.trim().to_lowercase();
                        t == email_clean || t == "*"
                    }));
                }
                let split_matches = allowed.split(|c| c == ',' || c == ';' || c == '\n' || c == ' ')
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                    .any(|e| e == email_clean || e == "*");
                return Ok(split_matches);
            }
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn verify_share_password(&self, token: &str, password: &str) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        if let Some(share) = self.get_share_by_token(token)? {
            if let Some(hash_str) = share.password_hash {
                let parsed_hash = PasswordHash::new(&hash_str).map_err(|e| format!("Invalid hash format: {}", e))?;
                Ok(Argon2::default().verify_password(password.as_bytes(), &parsed_hash).is_ok())
            } else {
                Ok(true) // no password required
            }
        } else {
            Ok(false)
        }
    }

    fn share_mac(&self, parts: &[&str]) -> String {
        use hmac::{Hmac, Mac};
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(self.key().as_bytes()).expect("HMAC can take key of any size");
        mac.update(b"brum-share-pass");
        for part in parts {
            mac.update(&[0]);
            mac.update(part.as_bytes());
        }
        hex::encode(mac.finalize().into_bytes())
    }

    /// Signed proof that a visitor entered a share's password. Changing the password voids it.
    pub fn sign_share_pass(&self, token: &str, exp: i64) -> Option<String> {
        let hash = self.get_share_by_token(token).ok()??.password_hash?;
        Some(format!("{}.{}", exp, self.share_mac(&["pass", token, &exp.to_string(), &hash])))
    }

    pub fn verify_share_pass(&self, token: &str, pass: &str) -> bool {
        let Some((exp, mac)) = pass.split_once('.') else { return false };
        let Ok(exp_num) = exp.parse::<i64>() else { return false };
        if exp_num < Utc::now().timestamp() {
            return false;
        }
        let Some(hash) = self.get_share_by_token(token).ok().flatten().and_then(|s| s.password_hash) else { return false };
        use subtle::ConstantTimeEq;
        bool::from(self.share_mac(&["pass", token, exp, &hash]).as_bytes().ct_eq(mac.as_bytes()))
    }

    /// Signed proof that a visitor gave an allowed guest email: `exp.hex(email).mac`
    pub fn sign_share_email(&self, token: &str, email: &str, exp: i64) -> String {
        let email_hex = hex::encode(email.trim().to_lowercase());
        let mac = self.share_mac(&["email", token, &exp.to_string(), &email_hex]);
        format!("{}.{}.{}", exp, email_hex, mac)
    }

    /// The guest email from a signed proof, if the proof is genuine, unexpired and the email is still allowed
    pub fn verify_share_email_pass(&self, token: &str, pass: &str) -> Option<String> {
        let mut it = pass.splitn(3, '.');
        let (exp, email_hex, mac) = (it.next()?, it.next()?, it.next()?);
        if exp.parse::<i64>().ok()? < Utc::now().timestamp() {
            return None;
        }
        use subtle::ConstantTimeEq;
        if !bool::from(self.share_mac(&["email", token, exp, email_hex]).as_bytes().ct_eq(mac.as_bytes())) {
            return None;
        }
        let email = String::from_utf8(hex::decode(email_hex).ok()?).ok()?;
        self.verify_share_email(token, &email).ok()?.then_some(email)
    }

    fn chewtoy_files_mac(&self, plugin_id: &str, exp: &str, user_hex: &str) -> String {
        use hmac::{Hmac, Mac};
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(self.key().as_bytes()).expect("HMAC can take key of any size");
        mac.update(b"brum-chewtoy-files");
        for part in [plugin_id, exp, user_hex] {
            mac.update(&[0]);
            mac.update(part.as_bytes());
        }
        hex::encode(mac.finalize().into_bytes())
    }

    /// Signed address part that lets a sandboxed Chewtoy load its own files without the login
    /// cookie (the browser does not send it from the sandbox): `exp.hex(user).mac`
    pub fn sign_chewtoy_files(&self, plugin_id: &str, username: &str, exp: i64) -> String {
        let user_hex = hex::encode(username);
        let mac = self.chewtoy_files_mac(plugin_id, &exp.to_string(), &user_hex);
        format!("{}.{}.{}", exp, user_hex, mac)
    }

    /// The user a Chewtoy file address was signed for, if it is genuine, unexpired and for this Chewtoy
    pub fn verify_chewtoy_files(&self, plugin_id: &str, sig: &str) -> Option<String> {
        let mut it = sig.splitn(3, '.');
        let (exp, user_hex, mac) = (it.next()?, it.next()?, it.next()?);
        if exp.parse::<i64>().ok()? < Utc::now().timestamp() {
            return None;
        }
        use subtle::ConstantTimeEq;
        if !bool::from(self.chewtoy_files_mac(plugin_id, exp, user_hex).as_bytes().ct_eq(mac.as_bytes())) {
            return None;
        }
        String::from_utf8(hex::decode(user_hex).ok()?).ok()
    }

    // ---------------- PERSISTENT DATABASE NOTES ENGINE ----------------

    pub fn list_db_notes(
        &self,
        username: &str,
        is_admin: bool,
        search: Option<&str>,
        tag: Option<&str>,
        category: Option<&str>,
        section: Option<&str>,
        include_archived: bool,
    ) -> Result<Vec<DbNote>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|e| format!("DB lock error: {}", e))?;

        let mut query = String::from(
            "SELECT id, username, title, content, category, section, tags, is_pinned, is_archived, is_encrypted, color, created_at, updated_at
             FROM db_notes WHERE "
        );
        let mut params_vec: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

        if is_admin {
            query.push_str("(username = ?1 OR ?1 = 'admin')");
            params_vec.push(Box::new(username.to_string()));
        } else {
            query.push_str("username = ?1");
            params_vec.push(Box::new(username.to_string()));
        }

        if !include_archived {
            query.push_str(" AND is_archived = 0");
        }

        if let Some(cat) = category {
            let cat_clean = cat.trim();
            if !cat_clean.is_empty() && cat_clean != "All" {
                let idx = params_vec.len() + 1;
                query.push_str(&format!(" AND category = ?{}", idx));
                params_vec.push(Box::new(cat_clean.to_string()));
            }
        }

        if let Some(sec) = section {
            let sec_clean = sec.trim();
            if !sec_clean.is_empty() && sec_clean != "All" {
                let idx = params_vec.len() + 1;
                query.push_str(&format!(" AND section = ?{}", idx));
                params_vec.push(Box::new(sec_clean.to_string()));
            }
        }

        if let Some(t) = tag {
            let t_clean = t.trim();
            if !t_clean.is_empty() && t_clean != "All" {
                let idx = params_vec.len() + 1;
                query.push_str(&format!(" AND tags LIKE ?{}", idx));
                params_vec.push(Box::new(format!("%\"{}\"%", t_clean)));
            }
        }

        if let Some(s) = search {
            let clean = s.trim();
            if !clean.is_empty() {
                let idx = params_vec.len() + 1;
                query.push_str(&format!(" AND (title LIKE ?{0} OR content LIKE ?{0} OR tags LIKE ?{0})", idx));
                params_vec.push(Box::new(format!("%{}%", clean)));
            }
        }

        query.push_str(" ORDER BY is_pinned DESC, updated_at DESC");

        let mut stmt = conn.prepare(&query)?;
        let param_refs: Vec<&dyn rusqlite::ToSql> = params_vec.iter().map(|b| b.as_ref()).collect();

        let rows = stmt.query_map(param_refs.as_slice(), |row| {
            Ok(DbNote {
                id: row.get(0)?,
                username: row.get(1)?,
                title: row.get(2)?,
                content: row.get(3)?,
                category: row.get(4)?,
                section: row.get(5)?,
                tags: row.get::<_, Option<String>>(6)?.unwrap_or_else(|| "[]".to_string()),
                is_pinned: row.get::<_, i32>(7)? != 0,
                is_archived: row.get::<_, i32>(8)? != 0,
                is_encrypted: row.get::<_, i32>(9)? != 0,
                color: row.get(10)?,
                created_at: row.get(11)?,
                updated_at: row.get(12)?,
                attachments: Vec::new(),
            })
        })?;

        let mut notes = Vec::new();
        for r in rows {
            notes.push(r?);
        }

        // Attach attachments list for each note
        for note in &mut notes {
            if let Ok(mut att_stmt) = conn.prepare(
                "SELECT id, note_id, username, filename, mime_type, size_bytes, storage_path, sha256, created_at
                 FROM db_note_attachments WHERE note_id = ?1 ORDER BY created_at ASC"
            ) {
                if let Ok(att_rows) = att_stmt.query_map(params![note.id], |row| {
                    Ok(DbNoteAttachment {
                        id: row.get(0)?,
                        note_id: row.get(1)?,
                        username: row.get(2)?,
                        filename: row.get(3)?,
                        mime_type: row.get(4)?,
                        size_bytes: row.get(5)?,
                        storage_path: row.get(6)?,
                        sha256: row.get(7)?,
                        created_at: row.get(8)?,
                    })
                }) {
                    for ar in att_rows.flatten() {
                        note.attachments.push(ar);
                    }
                }
            }
        }

        Ok(notes)
    }

    pub fn get_db_note(
        &self,
        id: i64,
        username: &str,
        is_admin: bool,
    ) -> Result<Option<DbNote>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|e| format!("DB lock error: {}", e))?;
        let mut stmt = conn.prepare(
            "SELECT id, username, title, content, category, section, tags, is_pinned, is_archived, is_encrypted, color, created_at, updated_at
             FROM db_notes WHERE id = ?1"
        )?;

        let mut note = stmt.query_row(params![id], |row| {
            Ok(DbNote {
                id: row.get(0)?,
                username: row.get(1)?,
                title: row.get(2)?,
                content: row.get(3)?,
                category: row.get(4)?,
                section: row.get(5)?,
                tags: row.get::<_, Option<String>>(6)?.unwrap_or_else(|| "[]".to_string()),
                is_pinned: row.get::<_, i32>(7)? != 0,
                is_archived: row.get::<_, i32>(8)? != 0,
                is_encrypted: row.get::<_, i32>(9)? != 0,
                color: row.get(10)?,
                created_at: row.get(11)?,
                updated_at: row.get(12)?,
                attachments: Vec::new(),
            })
        }).optional()?;

        if let Some(ref mut n) = note {
            if !is_admin && n.username != username && username != "admin" {
                return Ok(None);
            }
            let mut att_stmt = conn.prepare(
                "SELECT id, note_id, username, filename, mime_type, size_bytes, storage_path, sha256, created_at
                 FROM db_note_attachments WHERE note_id = ?1 ORDER BY created_at ASC"
            )?;
            let att_rows = att_stmt.query_map(params![id], |row| {
                Ok(DbNoteAttachment {
                    id: row.get(0)?,
                    note_id: row.get(1)?,
                    username: row.get(2)?,
                    filename: row.get(3)?,
                    mime_type: row.get(4)?,
                    size_bytes: row.get(5)?,
                    storage_path: row.get(6)?,
                    sha256: row.get(7)?,
                    created_at: row.get(8)?,
                })
            })?;
            for ar in att_rows.flatten() {
                n.attachments.push(ar);
            }
        }

        Ok(note)
    }

    pub fn create_db_note(
        &self,
        username: &str,
        title: &str,
        content: &str,
        category: &str,
        section: &str,
        tags: &str,
        is_pinned: bool,
        is_encrypted: bool,
        color: Option<&str>,
    ) -> Result<DbNote, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|e| format!("DB lock error: {}", e))?;
        let now = chrono::Utc::now().to_rfc3339();
        let cat = if category.trim().is_empty() { "General" } else { category.trim() };
        let sec = if section.trim().is_empty() { "Default" } else { section.trim() };
        let t = if tags.trim().is_empty() { "[]" } else { tags.trim() };

        conn.execute(
            "INSERT INTO db_notes (username, title, content, category, section, tags, is_pinned, is_archived, is_encrypted, color, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, ?10, ?10)",
            params![
                username,
                title,
                content,
                cat,
                sec,
                t,
                if is_pinned { 1 } else { 0 },
                if is_encrypted { 1 } else { 0 },
                color,
                now
            ],
        )?;

        let id = conn.last_insert_rowid();
        Ok(DbNote {
            id,
            username: username.to_string(),
            title: title.to_string(),
            content: content.to_string(),
            category: cat.to_string(),
            section: sec.to_string(),
            tags: t.to_string(),
            is_pinned,
            is_archived: false,
            is_encrypted,
            color: color.map(|c| c.to_string()),
            created_at: now.clone(),
            updated_at: now,
            attachments: Vec::new(),
        })
    }

    pub fn update_db_note(
        &self,
        id: i64,
        username: &str,
        is_admin: bool,
        title: Option<&str>,
        content: Option<&str>,
        category: Option<&str>,
        section: Option<&str>,
        tags: Option<&str>,
        is_pinned: Option<bool>,
        is_archived: Option<bool>,
        color: Option<Option<&str>>,
    ) -> Result<DbNote, Box<dyn std::error::Error + Send + Sync>> {
        let existing = self.get_db_note(id, username, is_admin)?
            .ok_or_else(|| "Note not found or access denied".to_string())?;

        let now = chrono::Utc::now().to_rfc3339();
        let new_title = title.unwrap_or(&existing.title);
        let new_content = content.unwrap_or(&existing.content);
        let new_category = category.unwrap_or(&existing.category);
        let new_section = section.unwrap_or(&existing.section);
        let new_tags = tags.unwrap_or(&existing.tags);
        let new_pinned = is_pinned.unwrap_or(existing.is_pinned);
        let new_archived = is_archived.unwrap_or(existing.is_archived);
        let new_color = match color {
            Some(opt) => opt.map(|c| c.to_string()),
            None => existing.color.clone(),
        };

        let conn = self.db.lock().map_err(|e| format!("DB lock error: {}", e))?;
        conn.execute(
            "UPDATE db_notes SET title = ?1, content = ?2, category = ?3, section = ?4, tags = ?5,
                    is_pinned = ?6, is_archived = ?7, color = ?8, updated_at = ?9
             WHERE id = ?10",
            params![
                new_title,
                new_content,
                new_category,
                new_section,
                new_tags,
                if new_pinned { 1 } else { 0 },
                if new_archived { 1 } else { 0 },
                new_color,
                now,
                id
            ],
        )?;

        drop(conn);
        self.get_db_note(id, username, is_admin)?
            .ok_or_else(|| "Failed to reload updated note".to_string().into())
    }

    pub fn delete_db_note(
        &self,
        id: i64,
        username: &str,
        is_admin: bool,
    ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
        let note = self.get_db_note(id, username, is_admin)?
            .ok_or_else(|| "Note not found or access denied".to_string())?;

        let attachments_to_delete: Vec<String> = note.attachments.into_iter().map(|a| a.storage_path).collect();

        let conn = self.db.lock().map_err(|e| format!("DB lock error: {}", e))?;
        conn.execute("DELETE FROM db_note_attachments WHERE note_id = ?1", params![id])?;
        conn.execute("DELETE FROM db_notes WHERE id = ?1", params![id])?;

        Ok(attachments_to_delete)
    }

    pub fn create_db_note_attachment(
        &self,
        note_id: Option<i64>,
        username: &str,
        filename: &str,
        mime_type: &str,
        size_bytes: i64,
        storage_path: &str,
        sha256: Option<&str>,
    ) -> Result<DbNoteAttachment, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|e| format!("DB lock error: {}", e))?;
        let now = chrono::Utc::now().to_rfc3339();

        conn.execute(
            "INSERT INTO db_note_attachments (note_id, username, filename, mime_type, size_bytes, storage_path, sha256, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                note_id,
                username,
                filename,
                mime_type,
                size_bytes,
                storage_path,
                sha256,
                now
            ],
        )?;

        let id = conn.last_insert_rowid();

        if let Some(nid) = note_id {
            let _ = conn.execute("UPDATE db_notes SET updated_at = ?1 WHERE id = ?2", params![now, nid]);
        }

        Ok(DbNoteAttachment {
            id,
            note_id,
            username: username.to_string(),
            filename: filename.to_string(),
            mime_type: mime_type.to_string(),
            size_bytes,
            storage_path: storage_path.to_string(),
            sha256: sha256.map(|s| s.to_string()),
            created_at: now,
        })
    }

    pub fn get_db_note_attachment(
        &self,
        attachment_id: i64,
        username: &str,
        is_admin: bool,
    ) -> Result<Option<DbNoteAttachment>, Box<dyn std::error::Error + Send + Sync>> {
        let conn = self.db.lock().map_err(|e| format!("DB lock error: {}", e))?;
        let mut stmt = conn.prepare(
            "SELECT id, note_id, username, filename, mime_type, size_bytes, storage_path, sha256, created_at
             FROM db_note_attachments WHERE id = ?1"
        )?;

        let att = stmt.query_row(params![attachment_id], |row| {
            Ok(DbNoteAttachment {
                id: row.get(0)?,
                note_id: row.get(1)?,
                username: row.get(2)?,
                filename: row.get(3)?,
                mime_type: row.get(4)?,
                size_bytes: row.get(5)?,
                storage_path: row.get(6)?,
                sha256: row.get(7)?,
                created_at: row.get(8)?,
            })
        }).optional()?;

        if let Some(ref a) = att {
            if !is_admin && a.username != username && username != "admin" {
                return Ok(None);
            }
        }

        Ok(att)
    }

    pub fn delete_db_note_attachment(
        &self,
        attachment_id: i64,
        username: &str,
        is_admin: bool,
    ) -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
        let att = self.get_db_note_attachment(attachment_id, username, is_admin)?;
        if let Some(a) = att {
            let conn = self.db.lock().map_err(|e| format!("DB lock error: {}", e))?;
            conn.execute("DELETE FROM db_note_attachments WHERE id = ?1", params![attachment_id])?;
            Ok(Some(a.storage_path))
        } else {
            Ok(None)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbNote {
    pub id: i64,
    pub username: String,
    pub title: String,
    pub content: String,
    pub category: String,
    pub section: String,
    pub tags: String,
    pub is_pinned: bool,
    pub is_archived: bool,
    pub is_encrypted: bool,
    pub color: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub attachments: Vec<DbNoteAttachment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbNoteAttachment {
    pub id: i64,
    pub note_id: Option<i64>,
    pub username: String,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: i64,
    pub storage_path: String,
    pub sha256: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareItem {
    pub id: i64,
    pub token: String,
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub allow_upload: bool,
    pub allow_view: bool,
    pub allow_download: bool,
    pub has_password: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password_hash: Option<String>,
    pub expires_at: Option<String>,
    pub created_by: String,
    pub created_at: String,
    pub download_count: u64,
    pub max_downloads: u64,
    pub allowed_emails: Option<String>,
    pub require_email: bool,
    pub watermark_enabled: bool,
    pub watermark_text: Option<String>,
    pub status: String,
    #[serde(default)]
    pub total_visits: u64,
    #[serde(default)]
    pub total_previews: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareAccessLog {
    pub id: i64,
    pub share_id: i64,
    pub token: String,
    pub visitor_email: Option<String>,
    pub ip_address: String,
    pub user_agent: Option<String>,
    pub action: String,
    pub target_file: Option<String>,
    pub accessed_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserBookmark {
    pub id: i64,
    pub username: String,
    pub name: String,
    pub protocol: String,
    pub path: String,
    pub has_password: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    pub created_at: String,
}


pub fn get_linux_user_info(username: &str) -> (String, String) {
    let mut home_dir = dirs::home_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| format!("/home/{}", username));
    let mut is_admin = username == "root" || username.eq_ignore_ascii_case("administrator");

    if let Ok(passwd) = std::fs::read_to_string("/etc/passwd") {
        for line in passwd.lines() {
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() >= 6 && parts[0] == username {
                home_dir = parts[5].to_string();
                break;
            }
        }
    }

    if let Ok(group) = std::fs::read_to_string("/etc/group") {
        for line in group.lines() {
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() >= 4 {
                let grp_name = parts[0];
                let members: Vec<&str> = parts[3].split(',').map(|s| s.trim()).collect();
                if (grp_name == "sudo" || grp_name == "wheel" || grp_name == "admin" || grp_name == "root")
                    && (members.contains(&username) || grp_name == username)
                {
                    is_admin = true;
                }
            }
        }
    }

    let role = if is_admin { "admin".to_string() } else { "user".to_string() };
    (home_dir, role)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn a_generated_first_admin_password_must_be_replaced() {
        let tmp = tempdir().unwrap();
        // No password in config.toml: Brum makes one up and shows it once
        let path = tmp.path().join("gen.db").to_string_lossy().to_string();
        let auth = AuthManager::new(&path, "", 24, "mixed", "login", "admin", "").unwrap();
        assert!(auth.must_change_password("admin"));
        // A password the owner wrote in config.toml is theirs already
        let path = tmp.path().join("own.db").to_string_lossy().to_string();
        let auth = AuthManager::new(&path, "", 24, "mixed", "login", "admin", "Own-Admin-Pass-1").unwrap();
        assert!(!auth.must_change_password("admin"));
        // brum reset-admin-password: shown on the screen, so chosen anew at the next sign-in
        auth.reset_admin_password("admin").unwrap();
        assert!(auth.must_change_password("admin"));
    }

    #[test]
    fn password_rules() {
        assert!(check_password_policy("long-enough-pass", "carol", None, 12).is_ok());
        assert!(check_password_policy("short", "carol", None, 12).is_err());
        assert!(check_password_policy("CarolCarolCarol", "carolcarolcarol", None, 12).is_err());
        assert!(check_password_policy("same-old-password", "carol", Some("same-old-password"), 12).is_err());
    }

    #[test]
    fn computer_checked_accounts_get_fewer_wrong_passwords() {
        let tmp = tempdir().unwrap();
        let system = if cfg!(windows) { (3, 900) } else { (2, 900) };
        let path = tmp.path().join("mixed.db").to_string_lossy().to_string();
        let auth = AuthManager::new(&path, "", 24, "mixed", "login", "admin", "S0me-Admin-Pass!").unwrap();
        assert_eq!(auth.wrong_password_limit("admin"), (10, 300), "Brum's own account");
        assert_eq!(auth.wrong_password_limit("someone-unknown"), system, "may be a Linux or Windows login");
        {
            let db = auth.db();
            let conn = db.lock().unwrap();
            conn.execute(
                "INSERT INTO users (username, password_hash, role, home_dir, is_pam, is_disabled, created_at) VALUES ('linuxer', 'PAM_MANAGED', 'user', '/home/linuxer', 1, 0, '')",
                [],
            ).unwrap();
        }
        assert_eq!(auth.wrong_password_limit("linuxer"), system, "a system login Brum has seen before");

        // Only system logins (pam mode): even Brum's admin row is not checked by Brum
        let path = tmp.path().join("pam.db").to_string_lossy().to_string();
        let auth = AuthManager::new(&path, "", 24, "pam", "login", "admin", "S0me-Admin-Pass!").unwrap();
        assert_eq!(auth.wrong_password_limit("admin"), system);

        // Only Brum's own accounts: nothing reaches the computer
        let path = tmp.path().join("builtin.db").to_string_lossy().to_string();
        let auth = AuthManager::new(&path, "", 24, "builtin", "login", "admin", "S0me-Admin-Pass!").unwrap();
        assert_eq!(auth.wrong_password_limit("someone-unknown"), (10, 300));
    }

    #[test]
    fn node_local_login_secret_is_not_kept_in_the_database() {
        let tmp = tempdir().unwrap();
        let path = tmp.path().join("jwt.db").to_string_lossy().to_string();
        // No configured secret (empty): the node-local one is used
        let open = || AuthManager::new(&path, "", 24, "builtin", "login", "admin", "S0me-Admin-Pass!").unwrap();
        let auth = open();
        let user = auth.get_user_by_username("admin").unwrap().unwrap();
        let token = auth.generate_token(&user).unwrap();
        let stored = |a: &AuthManager| -> i64 {
            let db = a.db();
            let conn = db.lock().unwrap();
            conn.query_row("SELECT COUNT(*) FROM security_settings WHERE key = 'jwt_secret'", [], |r| r.get(0)).unwrap()
        };
        assert_eq!(stored(&auth), 0, "the signing secret must not be in the database");
        // An older version left one behind: it is removed on start
        {
            let db = auth.db();
            let conn = db.lock().unwrap();
            conn.execute("INSERT INTO security_settings (key, value) VALUES ('jwt_secret', 'old-secret-from-the-database')", []).unwrap();
        }
        drop(auth);
        let auth = open();
        assert_eq!(stored(&auth), 0);
        // The same machine keeps the same secret, so logins survive a restart
        assert!(auth.verify_token(&token).is_ok());
    }

    #[test]
    fn fleet_logins_ignore_the_other_machines_session_count() {
        // Two Fleet machines share the signing key but each counts ended sessions on its own
        let tmp = tempdir().unwrap();
        let key = "fleet-shared-secret-0123456789abcdef0123";
        let open = |name: &str| AuthManager::new(&tmp.path().join(name).to_string_lossy(), key, 24, "builtin", "login", "admin", "Main-Admin-Pass-1!").unwrap();
        let main = open("main.db");
        let member = open("member.db");
        assert_ne!(main.machine_id, member.machine_id);
        // The admin password changed twice on the main machine, never on the member
        main.update_user_password("admin", "Changed-Pass-2!").unwrap();
        main.update_user_password("admin", "Changed-Pass-3!").unwrap();
        let user = main.get_user_by_username("admin").unwrap().unwrap();
        let token = main.generate_token(&user).unwrap();
        assert!(main.verify_token(&token).is_ok());
        assert!(member.verify_token(&token).is_ok(), "the member must accept a current login from the main machine");
        // The machine that made a login still ends it when the password changes
        main.update_user_password("admin", "Changed-Pass-4!").unwrap();
        main.user_status_cache.lock().unwrap().clear();
        assert!(main.verify_token(&token).is_err());
        // A login the member made itself still follows the member's own count
        let own = member.generate_token(&member.get_user_by_username("admin").unwrap().unwrap()).unwrap();
        member.update_user_password("admin", "Member-Pass-2!").unwrap();
        member.user_status_cache.lock().unwrap().clear();
        assert!(member.verify_token(&own).is_err());
    }

    #[cfg(not(windows))]
    #[test]
    fn fleet_logins_of_system_accounts_get_this_machines_role() {
        let tmp = tempdir().unwrap();
        let key = "fleet-shared-secret-0123456789abcdef0123";
        let open = |name: &str| AuthManager::new(&tmp.path().join(name).to_string_lossy(), key, 24, "builtin", "login", "admin", "Main-Admin-Pass-1!").unwrap();
        let main = open("main.db");
        let member = open("member.db");
        let login = |user: &str, role: &str| {
            let claims = Claims {
                sub: user.into(), role: role.into(), home_dir: "/elsewhere".into(), is_pam: true,
                allowed_roots: Some("[\"/elsewhere\"]".into()), token_id: None, exp: Utc::now().timestamp() + 3600, iat: 0, mfa: false,
                shell: None, session_gen: 0, sid: Some("s1".into()), origin: Some(main.machine_id.clone()), pwc: false,
            };
            main.mint_token_for_claims(&claims).unwrap()
        };
        // No such account on the member: refused
        assert!(member.verify_token(&login("no-such-account-x7q", "admin")).is_err());
        // "nobody" exists but is no administrator here: admin on the other machine does not carry over
        let c = member.verify_token(&login("nobody", "admin")).unwrap();
        assert_eq!(c.role, "user");
        assert_ne!(c.home_dir, "/elsewhere", "the member uses its own home folder for the account");
        // root is an administrator here, but a login that is only a user stays a user
        assert_eq!(member.verify_token(&login("root", "user")).unwrap().role, "user");
        assert_eq!(member.verify_token(&login("root", "admin")).unwrap().role, "admin");
    }

    // #198: a Fleet login name linked to an account here acts as that account
    #[test]
    fn linked_fleet_names_act_as_the_linked_account() {
        let tmp = tempdir().unwrap();
        let key = "fleet-shared-secret-0123456789abcdef0123";
        let open = |name: &str| AuthManager::new(&tmp.path().join(name).to_string_lossy(), key, 24, "builtin", "login", "admin", "Main-Admin-Pass-1!").unwrap();
        let main = open("main.db");
        let member = open("member.db");
        main.create_user("alexq7", "Long-Password-123!", "admin", "/home/alexq7", Some("[\"*\"]")).unwrap();
        member.create_user("samq7", "Long-Password-456!", "user", "/srv/samq7", Some("[\"/srv/samq7\"]")).unwrap();
        let alex = main.get_user_by_username("alexq7").unwrap().unwrap();
        let from_main = main.generate_login(&alex, false).unwrap();

        // Without a link the member refuses the unknown name
        assert!(member.verify_token(&from_main).is_err());

        // With a link the login acts as samq7 with samq7's role and folders here, never alexq7's
        assert_eq!(member.set_fleet_names("samq7", &[" alexq7 ".into(), "ALEXQ7".into()]).unwrap(), vec!["alexq7".to_string()]);
        let c = member.verify_token(&from_main).unwrap();
        assert_eq!(c.sub, "samq7");
        assert_eq!(c.role, "user", "the role here counts, not the admin role on the other machine");
        assert_eq!(c.home_dir, "/srv/samq7");
        assert_eq!(c.allowed_roots.as_deref(), Some("[\"/srv/samq7\"]"));

        // A login made on the member itself with the linked name is not rewritten (and has no account)
        let own = member.mint_token_for_claims(&Claims { origin: None, ..main.verify_token(&from_main).unwrap() }).unwrap();
        let own_claims = member.verify_token(&own);
        assert!(own_claims.is_err() || own_claims.unwrap().sub == "alexq7");

        // Names that cannot be linked change nothing
        assert!(member.set_fleet_names("samq7", &["samq7".into()]).is_err(), "own name");
        assert!(member.set_fleet_names("samq7", &["admin".into()]).is_err(), "an account here");
        assert!(member.set_fleet_names("samq7", &["root".into()]).is_err() || cfg!(windows), "a system account here");
        assert!(member.set_fleet_names("samq7", &["two words".into()]).is_err(), "not a name");
        member.create_user("ottoq7", "Long-Password-789!", "user", "/srv/ottoq7", None).unwrap();
        assert!(member.set_fleet_names("ottoq7", &["alexq7".into()]).is_err(), "already linked to another account");
        assert!(member.set_fleet_names("nobody-here-q7", &["x9".into()]).is_err(), "no such account");
        assert_eq!(member.fleet_name_links().unwrap(), vec![("alexq7".to_string(), "samq7".to_string())]);

        // A real account with the login's name, made later, wins over the link
        member.create_user("alexq7", "Long-Password-000!", "readonly", "/srv/alexq7", None).unwrap();
        member.fleet_link_cache.lock().unwrap().clear();
        member.user_status_cache.lock().unwrap().clear();
        assert_eq!(member.verify_token(&from_main).unwrap().sub, "alexq7");
        member.delete_user("alexq7").unwrap();
        member.fleet_link_cache.lock().unwrap().clear();
        assert_eq!(member.verify_token(&from_main).unwrap().sub, "samq7");

        // Removing the names, or deleting the account, ends the link
        member.set_fleet_names("samq7", &[]).unwrap();
        assert!(member.verify_token(&from_main).is_err());
        member.set_fleet_names("samq7", &["alexq7".into()]).unwrap();
        member.delete_user("samq7").unwrap();
        member.fleet_link_cache.lock().unwrap().clear();
        assert!(member.fleet_name_links().unwrap().is_empty());
        assert!(member.verify_token(&from_main).is_err());
    }

    // #198: two-factor rules of the linked account apply to the linked login
    #[test]
    fn linked_fleet_logins_follow_the_linked_accounts_two_factor() {
        let tmp = tempdir().unwrap();
        let key = "fleet-shared-secret-0123456789abcdef0123";
        let open = |name: &str| AuthManager::new(&tmp.path().join(name).to_string_lossy(), key, 24, "builtin", "login", "admin", "Main-Admin-Pass-1!").unwrap();
        let main = open("main.db");
        let member = open("member.db");
        main.create_user("alexq8", "Long-Password-123!", "user", "/home/alexq8", None).unwrap();
        member.create_user("samq8", "Long-Password-456!", "user", "/srv/samq8", None).unwrap();
        member.set_fleet_names("samq8", &["alexq8".into()]).unwrap();
        let alex = main.get_user_by_username("alexq8").unwrap().unwrap();
        let rules = session::SessionRules { require_2fa_roles: vec!["user".into()], ..member.sessions.rules() };
        member.sessions.set_rules(rules);
        assert!(member.verify_token(&main.generate_login(&alex, false).unwrap()).is_err(), "no code, 2FA required here");
        assert_eq!(member.verify_token(&main.generate_login(&alex, true).unwrap()).unwrap().sub, "samq8");
    }

    // #196 step 5: settings from other Fleet machines are taken over only when changed later
    #[test]
    fn newer_settings_from_other_machines_win_setting_by_setting() {
        let tmp = tempdir().unwrap();
        let auth = AuthManager::new(&tmp.path().join("p.db").to_string_lossy(), "secret-key-123456789012345678901234", 24, "builtin", "login", "admin", "admin").unwrap();
        let obj = |v: serde_json::Value| v.as_object().unwrap().clone();
        // A whole copy saved by a browser claims no change time
        auth.save_user_preferences("bolt", r#"{"theme":"zink","font_size":13}"#).unwrap();
        let (_, t) = auth.preferences_with_times("bolt").unwrap();
        assert_eq!(t["theme"], 0);
        // A changed setting is stamped now
        auth.merge_user_preferences("bolt", &obj(serde_json::json!({"font_size": 15}))).unwrap();
        let (_, t) = auth.preferences_with_times("bolt").unwrap();
        let stamped = t["font_size"].as_i64().unwrap();
        assert!(stamped > 0);
        // From another machine: the theme changed there later wins, the older font size does not
        let taken = auth.merge_newer_preferences("bolt",
            &obj(serde_json::json!({"theme": "nord", "font_size": 11, "editor_minimap": false})),
            &obj(serde_json::json!({"theme": 5, "font_size": stamped - 1, "editor_minimap": stamped + 1}))).unwrap();
        assert_eq!(taken, vec!["editor_minimap".to_string(), "theme".to_string()]);
        let p: serde_json::Value = serde_json::from_str(&auth.get_user_preferences("bolt").unwrap().unwrap()).unwrap();
        assert_eq!(p["theme"], "nord");
        assert_eq!(p["font_size"], 15);
        assert_eq!(p["editor_minimap"], false);
        // The same again changes nothing; a removal that came later removes it here
        assert!(auth.merge_newer_preferences("bolt", &obj(serde_json::json!({"theme": "nord"})), &obj(serde_json::json!({"theme": 5}))).unwrap().is_empty());
        auth.merge_newer_preferences("bolt", &obj(serde_json::json!({"theme": null})), &obj(serde_json::json!({"theme": stamped + 5}))).unwrap();
        let p: serde_json::Value = serde_json::from_str(&auth.get_user_preferences("bolt").unwrap().unwrap()).unwrap();
        assert!(p.get("theme").is_none());

        // Back to defaults here: settings changed elsewhere before the reset do not come back,
        // later ones do
        auth.reset_user_preferences("bolt").unwrap();
        let reset_at = Utc::now().timestamp_millis();
        auth.save_user_preferences("bolt", r#"{"font_size":13}"#).unwrap();
        assert!(auth.merge_newer_preferences("bolt", &obj(serde_json::json!({"font_size": 18})), &obj(serde_json::json!({"font_size": reset_at - 60_000}))).unwrap().is_empty());
        assert_eq!(auth.merge_newer_preferences("bolt", &obj(serde_json::json!({"font_size": 18})), &obj(serde_json::json!({"font_size": reset_at + 60_000}))).unwrap(), vec!["font_size".to_string()]);

        // An account that never opened Brum here gets the settings straight away
        assert_eq!(auth.merge_newer_preferences("newcomer", &obj(serde_json::json!({"theme": "nord"})), &obj(serde_json::json!({"theme": 7}))).unwrap(), vec!["theme".to_string()]);
        assert!(auth.get_user_preferences("newcomer").unwrap().unwrap().contains("nord"));
    }

    #[test]
    fn saving_only_changed_settings_keeps_the_others() {
        let tmp = tempdir().unwrap();
        let path = tmp.path().join("prefs.db").to_string_lossy().to_string();
        let auth = AuthManager::new(&path, "secret-key-123456789012345678901234", 24, "builtin", "login", "admin", "admin").unwrap();
        let read = || serde_json::from_str::<serde_json::Value>(&auth.get_user_preferences("bolt").unwrap().unwrap()).unwrap();
        let changes = |v: serde_json::Value| v.as_object().unwrap().clone();

        // Nothing saved yet: the changes become the saved copy
        auth.merge_user_preferences("bolt", &changes(serde_json::json!({"theme": "nord", "column_widths": {"name": 300}}))).unwrap();
        assert_eq!(read(), serde_json::json!({"theme": "nord", "column_widths": {"name": 300}}));

        // Another browser changes only the theme: the column widths stay
        auth.merge_user_preferences("bolt", &changes(serde_json::json!({"theme": "dracula"}))).unwrap();
        assert_eq!(read(), serde_json::json!({"theme": "dracula", "column_widths": {"name": 300}}));

        // null removes a setting
        auth.merge_user_preferences("bolt", &changes(serde_json::json!({"theme": null}))).unwrap();
        assert_eq!(read(), serde_json::json!({"column_widths": {"name": 300}}));
    }

    #[test]
    fn stored_passwords_are_encrypted_and_old_ones_converted() {
        let tmp = tempdir().unwrap();
        let db_file = tmp.path().join("secrets.db");
        let path = db_file.to_string_lossy().to_string();
        let open = || AuthManager::new(&path, "secret-key-123456789012345678901234", 24, "builtin", "login", "admin", "admin").unwrap();
        let auth = open();
        // Saved through Brum: unreadable in the database, readable through Brum
        auth.create_bookmark("bolt", "NAS", "smb", "smb://bolt:hunter2@nas/share", Some("pw-bm")).unwrap();
        auth.create_or_update_mount("Box", "sftp", "sftp://u:pw-uri@box:23/", r#"{"pass":"pw-opts"}"#, r#"["*"]"#).unwrap();
        auth.save_user_preferences("bolt", r#"{"fleet_nodes":[{"id":"nas","auth_token":"tok-pref"}]}"#).unwrap();
        // Written the old way (before this fix), straight into the database
        {
            let db = auth.db();
            let conn = db.lock().unwrap();
            conn.execute("INSERT INTO bookmarks (username, name, protocol, path, password, created_at) VALUES ('bolt', 'Old', 'sftp', '/x', 'old-plain', '')", []).unwrap();
        }
        drop(auth);
        let auth = open(); // start-up converts the old one
        let raw = {
            let db = auth.db();
            let conn = db.lock().unwrap();
            let mut all = String::new();
            for sql in ["SELECT COALESCE(group_concat(path || password, '|'), '') FROM bookmarks", "SELECT group_concat(target_uri || options_json, '|') FROM global_mounts", "SELECT group_concat(preferences_json, '|') FROM user_preferences"] {
                all.push_str(&conn.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap());
            }
            all
        };
        for secret in ["hunter2", "pw-bm", "pw-uri", "pw-opts", "tok-pref", "old-plain"] {
            assert!(!raw.contains(secret), "{secret} is readable in the database");
        }
        let bms = auth.list_bookmarks("bolt").unwrap();
        assert_eq!(bms.iter().find(|b| b.name == "NAS").unwrap().password.as_deref(), Some("pw-bm"));
        assert_eq!(bms.iter().find(|b| b.name == "NAS").unwrap().path, "smb://bolt:hunter2@nas/share");
        assert_eq!(bms.iter().find(|b| b.name == "Old").unwrap().password.as_deref(), Some("old-plain"));
        let mounts = auth.list_all_mounts().unwrap();
        assert_eq!(mounts[0].target_uri, "sftp://u:pw-uri@box:23/");
        assert!(mounts[0].options_json.contains("pw-opts"));
        assert!(auth.get_user_preferences("bolt").unwrap().unwrap().contains("tok-pref"));
    }

    #[test]
    fn test_auth_sqlite_wal_pragmas() {
        let tmp = tempdir().unwrap();
        let db_file = tmp.path().join("test_auth.db");
        let auth = AuthManager::new(
            &db_file.to_string_lossy(),
            "secret-key-123456789012345678901234",
            24,
            "builtin",
            "login",
            "admin",
            "admin",
        ).unwrap();
        
        let db = auth.db();
        let conn = db.lock().unwrap();
        
        let journal_mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        assert_eq!(journal_mode.to_uppercase(), "WAL");

        let busy_timeout: i64 = conn.query_row("PRAGMA busy_timeout", [], |r| r.get(0)).unwrap();
        assert_eq!(busy_timeout, 5000);
    }

    #[test]
    fn test_user_preferences_persistence() {
        let tmp = tempdir().unwrap();
        let db_file = tmp.path().join("test_prefs.db");
        let auth = AuthManager::new(
            &db_file.to_string_lossy(),
            "secret-key-123456789012345678901234",
            24,
            "builtin",
            "login",
            "admin",
            "admin",
        ).unwrap();

        // 1. Initial should be None
        let initial = auth.get_user_preferences("admin").unwrap();
        assert!(initial.is_none());

        // 2. Save preferences JSON
        let prefs_json = r#"{"pane_names":["DOWNLOADS","SERVER",null,null],"pane_colors":{"0":"emerald","1":"sky"},"default_layout":"layout-dual-vertical"}"#;
        auth.save_user_preferences("admin", prefs_json).unwrap();

        // 3. Retrieve preferences
        let loaded = auth.get_user_preferences("admin").unwrap();
        assert_eq!(loaded.as_deref(), Some(prefs_json));

        // 4. Update preferences
        let updated_json = r#"{"pane_names":["MEDIA","STORAGE"],"pane_colors":{"0":"purple"}}"#;
        auth.save_user_preferences("admin", updated_json).unwrap();
        let loaded_updated = auth.get_user_preferences("admin").unwrap();
        assert_eq!(loaded_updated.as_deref(), Some(updated_json));

        // 5. Reset preferences
        auth.reset_user_preferences("admin").unwrap();
        let reset_result = auth.get_user_preferences("admin").unwrap();
        assert!(reset_result.is_none());
    }

    #[test]
    fn test_api_token_lifecycle_and_revocation() {
        let tmp = tempdir().unwrap();
        let db_file = tmp.path().join("test_tokens.db");
        let auth = AuthManager::new(
            &db_file.to_string_lossy(),
            "secret-key-123456789012345678901234",
            24,
            "builtin",
            "login",
            "admin",
            "admin",
        ).unwrap();

        // 1. Create API Token
        let gen = auth.create_api_token(
            "admin",
            "Proxmox LXC 104",
            "admin",
            Some("[\"/data\", \"/backup\"]".to_string()),
            Some(90),
        ).unwrap();

        assert!(gen.token.len() > 20);
        assert_eq!(gen.info.name, "Proxmox LXC 104");
        assert_eq!(gen.info.username, "admin");
        assert_eq!(gen.info.role, "admin");

        // 2. List API Tokens
        let tokens = auth.list_api_tokens(Some("admin")).unwrap();
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].id, gen.info.id);

        // 3. Verify API Token
        let claims = auth.verify_token(&gen.token).unwrap();
        assert_eq!(claims.sub, "admin");
        assert_eq!(claims.role, "admin");
        assert_eq!(claims.token_id, Some(gen.info.id.clone()));

        // 4. Revoke API Token
        let revoked = auth.revoke_api_token(&gen.info.id, Some("admin")).unwrap();
        assert!(revoked);

        // 5. Verify Revoked Token Fails
        let verify_res = auth.verify_token(&gen.token);
        assert!(verify_res.is_err());
    }

    #[test]
    fn test_verify_token_allow_expired_for_session_unlock() {
        let tmp = tempdir().unwrap();
        let db_file = tmp.path().join("test_unlock.db");
        let auth = AuthManager::new(
            &db_file.to_string_lossy(),
            "secret-key-123456789012345678901234",
            24,
            "builtin",
            "login",
            "admin",
            "admin",
        ).unwrap();

        let user = auth.get_user_by_username("admin").unwrap().unwrap();
        let token = auth.generate_token(&user).unwrap();

        // 1. Valid token succeeds with both verify_token and verify_token_allow_expired
        let claims = auth.verify_token(&token).unwrap();
        assert_eq!(claims.sub, "admin");

        let claims_allow_exp = auth.verify_token_allow_expired(&token).unwrap();
        assert_eq!(claims_allow_exp.sub, "admin");
    }

    #[test]
    fn test_advanced_sharing_center_lifecycle() {
        let tmp = tempdir().unwrap();
        let db_file = tmp.path().join("test_shares.db");
        let auth = AuthManager::new(
            &db_file.to_string_lossy(),
            "secret-key-123456789012345678901234",
            24,
            "builtin",
            "login",
            "admin",
            "admin",
        ).unwrap();

        // 1. Create Showcase Share
        let share = auth.create_share(
            "admin",
            "/home/user/designs",
            "Architectural Showcase 2026",
            true,
            false,
            true,
            false,
            Some("Secret123"),
            None,
            10,
            Some("client@studio.com, partner@agency.ac"),
            true,
            true,
            Some("CONFIDENTIAL • {email} • {date}"),
        ).unwrap();

        assert_eq!(share.name, "Architectural Showcase 2026");
        assert!(share.allow_view);
        assert!(!share.allow_download);
        assert!(share.watermark_enabled);
        assert!(share.require_email);
        assert!(share.has_password);
        assert_eq!(share.status, "active");

        // 2. Email verification gate
        assert!(auth.verify_share_email(&share.token, "client@studio.com").unwrap());
        assert!(auth.verify_share_email(&share.token, "partner@agency.ac").unwrap());
        assert!(!auth.verify_share_email(&share.token, "intruder@domain.com").unwrap());

        // 3. Password verification gate
        assert!(auth.verify_share_password(&share.token, "Secret123").unwrap());
        assert!(!auth.verify_share_password(&share.token, "WrongPass").unwrap());

        // 4. Access Logging
        auth.log_share_access(share.id, &share.token, Some("client@studio.com"), "192.168.1.50", Some("Mozilla/5.0"), "visit", None).unwrap();
        auth.log_share_access(share.id, &share.token, Some("client@studio.com"), "192.168.1.50", Some("Mozilla/5.0"), "preview", Some("floorplan.png")).unwrap();

        let logs = auth.get_share_logs(share.id, "admin", true).unwrap();
        assert_eq!(logs.len(), 2);
        assert_eq!(logs[0].action, "preview");
        assert_eq!(logs[0].target_file, Some("floorplan.png".to_string()));
        assert_eq!(logs[1].action, "visit");

        // 5. Aggregate metrics
        let fetched = auth.get_share_by_id(share.id).unwrap().unwrap();
        assert_eq!(fetched.total_visits, 1);
        assert_eq!(fetched.total_previews, 1);

        // 6. Revocation
        auth.revoke_share(share.id, "admin", true, true).unwrap();
        let revoked = auth.get_share_by_id(share.id).unwrap().unwrap();
        assert_eq!(revoked.status, "revoked");

        auth.revoke_share(share.id, "admin", true, false).unwrap();
        let reactivated = auth.get_share_by_id(share.id).unwrap().unwrap();
        assert_eq!(reactivated.status, "active");

        // 7. Delete
        auth.delete_share(share.id, "admin", true).unwrap();
        assert!(auth.get_share_by_id(share.id).unwrap().is_none());
    }

    #[test]
    fn test_db_notes_and_attachments_lifecycle() {
        let tmp = tempdir().unwrap();
        let db_file = tmp.path().join("test_notes.db");
        let auth = AuthManager::new(
            &db_file.to_string_lossy(),
            "secret-key-123456789012345678901234",
            24,
            "builtin",
            "login",
            "admin",
            "admin",
        ).unwrap();

        // 1. Create Note
        let note = auth.create_db_note(
            "admin",
            "Architecture Review 2026",
            "# Brum Core Design\n\nDatabase notes with attachments.",
            "Work",
            "Projects",
            "[\"design\", \"architecture\"]",
            true,
            false,
            Some("#f59e0b"),
        ).unwrap();

        assert_eq!(note.title, "Architecture Review 2026");
        assert_eq!(note.category, "Work");
        assert_eq!(note.section, "Projects");
        assert!(note.is_pinned);
        assert!(!note.is_archived);

        // 2. Add Attachment
        let att = auth.create_db_note_attachment(
            Some(note.id),
            "admin",
            "diagram.png",
            "image/png",
            1024,
            "/tmp/diagram.png",
            Some("fake-sha256-hash"),
        ).unwrap();

        assert_eq!(att.filename, "diagram.png");
        assert_eq!(att.note_id, Some(note.id));

        // 3. List and Get Note (with attachments included)
        let fetched = auth.get_db_note(note.id, "admin", true).unwrap().unwrap();
        assert_eq!(fetched.attachments.len(), 1);
        assert_eq!(fetched.attachments[0].filename, "diagram.png");

        let listed = auth.list_db_notes("admin", true, Some("Architecture"), None, None, None, false).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, note.id);

        // 4. Update Note
        let updated = auth.update_db_note(
            note.id,
            "admin",
            true,
            Some("Architecture Review 2026 (Updated)"),
            None,
            None,
            None,
            None,
            Some(false),
            None,
            None,
        ).unwrap();

        assert_eq!(updated.title, "Architecture Review 2026 (Updated)");
        assert!(!updated.is_pinned);

        // 5. Delete Attachment
        let del_att_path = auth.delete_db_note_attachment(att.id, "admin", true).unwrap().unwrap();
        assert_eq!(del_att_path, "/tmp/diagram.png");

        let re_fetched = auth.get_db_note(note.id, "admin", true).unwrap().unwrap();
        assert_eq!(re_fetched.attachments.len(), 0);

        // 6. Delete Note
        let paths = auth.delete_db_note(note.id, "admin", true).unwrap();
        assert_eq!(paths.len(), 0);
        assert!(auth.get_db_note(note.id, "admin", true).unwrap().is_none());
    }

    #[test]
    fn test_user_profile_fields_and_update() {
        let tmp = tempdir().unwrap();
        let db_file = tmp.path().join("test_profile.db");
        let auth = AuthManager::new(
            &db_file.to_string_lossy(),
            "secret-key-123456789012345678901234",
            24,
            "builtin",
            "login",
            "admin",
            "admin",
        ).unwrap();

        // 1. Check default admin profile
        let admin = auth.get_user_by_username("admin").unwrap().unwrap();
        assert_eq!(admin.username, "admin");
        assert!(admin.full_name.is_none());
        assert!(admin.bio.is_none());

        // 2. Update profile fields (username, nickname, full_name, bio, email, avatar_url)
        let ok = auth.update_user_profile(
            "admin",
            Some("Admin Boss"),
            Some("Commander Chief"),
            Some("Lead engineer on CommanderDog project."),
            Some("admin@arf.ac"),
            Some("https://assets.arf.ac/avatars/bolt.webp"),
        ).unwrap();
        assert!(ok);

        // 3. Fetch again and verify persistence
        let fetched = auth.get_user_by_username("admin").unwrap().unwrap();
        assert_eq!(fetched.nickname, Some("Admin Boss".to_string()));
        assert_eq!(fetched.full_name, Some("Commander Chief".to_string()));
        assert_eq!(fetched.bio, Some("Lead engineer on CommanderDog project.".to_string()));
        assert_eq!(fetched.email, Some("admin@arf.ac".to_string()));
        assert_eq!(fetched.avatar_url, Some("https://assets.arf.ac/avatars/bolt.webp".to_string()));
    }

    #[test]
    fn fleet_logins_without_a_code_stay_out_where_2fa_is_on() {
        let tmp = tempdir().unwrap();
        let secret = "secret-key-123456789012345678901234";
        let open = |name: &str| AuthManager::new(&tmp.path().join(name).to_string_lossy(), secret, 24, "builtin", "login", "admin", "admin").unwrap();
        let (a, b) = (open("a.db"), open("b.db"));
        let alice_a = a.create_user("alice", "password123", "user", "/home/alice", None).unwrap();
        b.create_user("alice", "password123", "user", "/home/alice", None).unwrap();
        let plain = a.generate_login(&alice_a, false).unwrap();
        let with_code = a.generate_login(&alice_a, true).unwrap();
        assert!(b.verify_token(&plain).is_ok(), "no 2FA on b: works as before");

        b.set_two_factor_pending("alice", &totp::generate_secret()).unwrap();
        b.enable_two_factor("alice", 0).unwrap();
        b.invalidate_user_cache("alice");
        assert!(b.verify_token(&plain).is_err(), "signed in without a code elsewhere");
        assert!(b.verify_token(&with_code).is_ok());
        // Logins made on b itself follow b's own sign-in, which asked for the code
        let alice_b = b.get_user_by_username("alice").unwrap().unwrap();
        assert!(b.verify_token(&b.generate_token(&alice_b).unwrap()).is_ok());
        // A role that must use 2FA on b: logins from elsewhere need a code even before alice set it up here
        b.disable_two_factor("alice").unwrap();
        b.set_session_rules(&session::SessionRules { require_2fa_roles: vec!["user".into()], ..b.session_rules() }).unwrap();
        b.invalidate_user_cache("alice");
        assert!(b.verify_token(&plain).is_err());
        assert!(b.verify_token(&with_code).is_ok());
        // Deleting the account drops its 2FA
        b.delete_user("alice").unwrap();
        assert!(!b.two_factor_enabled("alice"));
    }

    #[test]
    fn locks_and_rules_survive_a_restart() {
        let tmp = tempdir().unwrap();
        let db = tmp.path().join("locks.db").to_string_lossy().to_string();
        let open = || AuthManager::new(&db, "secret-key-123456789012345678901234", 48, "builtin", "login", "admin", "admin").unwrap();
        let (locked_token, free_token) = {
            let auth = open();
            let user = auth.create_user("alice", "password123", "user", "/home/alice", None).unwrap();
            let locked = auth.generate_token(&user).unwrap();
            let free = auth.generate_token(&user).unwrap();
            let claims = auth.verify_token(&locked).unwrap();
            assert!(claims.iat > 0, "logins record when they were made");
            assert_eq!(claims.exp - claims.iat, 48 * 3600);
            auth.lock_session(&claims);
            assert!(auth.is_session_locked(&claims));
            let rules = session::SessionRules { lock_minutes: 30, idle_signout_hours: 0, ..auth.session_rules() };
            auth.set_session_rules(&rules).unwrap();
            (locked, free)
        };
        let auth = open();
        let locked = auth.verify_token(&locked_token).unwrap();
        let free = auth.verify_token(&free_token).unwrap();
        assert!(auth.is_session_locked(&locked), "a restart does not unlock");
        assert!(!auth.is_session_locked(&free));
        assert_eq!(auth.check_session(&locked, || false), session::SessionStatus::Locked);
        let rules = auth.session_rules();
        assert_eq!((rules.lock_minutes, rules.idle_signout_hours, rules.login_hours), (30, 0, 48));
        // Signing out drops the lock record too
        auth.revoke_session(&locked).unwrap();
        assert!(!auth.is_session_locked(&locked));
        // Logins from another Fleet machine follow that machine's rules
        let mut foreign = free.clone();
        foreign.origin = Some("another-machine".into());
        auth.lock_session(&foreign);
        assert!(!auth.is_session_locked(&foreign));
    }

    #[test]
    fn test_user_status_cache_and_invalidation() {
        let tmp = tempdir().unwrap();
        let db_file = tmp.path().join("test_cache.db");
        let auth = AuthManager::new(
            &db_file.to_string_lossy(),
            "secret-key-123456789012345678901234",
            24,
            "builtin",
            "login",
            "admin",
            "admin",
        ).unwrap();

        let user = auth.create_user("alice", "password123", "user", "/home/alice", None).unwrap();
        let token = auth.generate_token(&user).unwrap();

        // 1. Initial verify populates cache
        let claims = auth.verify_token(&token).unwrap();
        assert_eq!(claims.role, "user");

        // 2. Cache hit returns same role
        let claims2 = auth.verify_token(&token).unwrap();
        assert_eq!(claims2.role, "user");

        // 3. A change that leaves access alone keeps the login
        auth.update_user_rbac("alice", "user", "[\"*\"]", Some("[]"), None, None, None, None, false, Some(Some("/usr/bin/fish"))).unwrap();
        assert!(auth.verify_token(&token).is_ok());
        let user_updated = auth.get_user_by_username("alice").unwrap().unwrap();
        assert_eq!(user_updated.shell.as_deref(), Some("/usr/bin/fish"));

        // 4. A role change ends the login at once; a fresh login carries the new role
        auth.update_user_rbac("alice", "admin", "[\"*\"]", Some("[\"*\"]"), None, None, None, None, false, None).unwrap();
        assert!(auth.verify_token(&token).is_err());
        let relogin = auth.generate_token(&auth.get_user_by_username("alice").unwrap().unwrap()).unwrap();
        assert_eq!(auth.verify_token(&relogin).unwrap().role, "admin");

        // 5. Disable user and verify immediate rejection
        auth.update_user_rbac("alice", "admin", "[\"*\"]", Some("[\"*\"]"), None, None, None, None, true, None).unwrap();
        let err = auth.verify_token(&relogin);
        assert!(err.is_err());
        assert_eq!(err.unwrap_err().to_string(), "User account is disabled");
    }
}

/// Encrypts passwords and tokens stored before encryption existed (runs at every start; cheap when done)
fn seal_stored_secrets(conn: &Connection) {
    use crate::secrets::{is_sealed, seal, seal_preferences, seal_uri};
    let pass_rows: Vec<(i64, Option<String>, String)> = conn
        .prepare("SELECT id, password, path FROM bookmarks")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|m| m.flatten().collect()))
        .unwrap_or_default();
    for (id, pass, path) in pass_rows {
        let new_pass = pass.as_deref().filter(|p| !p.is_empty() && !is_sealed(p)).map(seal);
        let new_path = (!is_sealed(&path)).then(|| seal_uri(&path)).filter(|np| np != &path);
        if new_pass.is_some() || new_path.is_some() {
            let _ = conn.execute(
                "UPDATE bookmarks SET password = COALESCE(?1, password), path = COALESCE(?2, path) WHERE id = ?3",
                rusqlite::params![new_pass, new_path, id],
            );
        }
    }
    let mounts: Vec<(i64, String, String)> = conn
        .prepare("SELECT id, target_uri, options_json FROM global_mounts")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|m| m.flatten().collect()))
        .unwrap_or_default();
    for (id, uri, opts) in mounts {
        let (new_uri, new_opts) = (if is_sealed(&uri) { uri.clone() } else { seal_uri(&uri) }, if is_sealed(&opts) { opts.clone() } else { seal(&opts) });
        if new_uri != uri || new_opts != opts {
            let _ = conn.execute("UPDATE global_mounts SET target_uri = ?1, options_json = ?2 WHERE id = ?3", rusqlite::params![new_uri, new_opts, id]);
        }
    }
    let prefs: Vec<(String, String)> = conn
        .prepare("SELECT username, preferences_json FROM user_preferences")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|m| m.flatten().collect()))
        .unwrap_or_default();
    for (user, json) in prefs {
        let sealed = seal_preferences(&json);
        if sealed != json {
            let _ = conn.execute("UPDATE user_preferences SET preferences_json = ?1 WHERE username = ?2", rusqlite::params![sealed, user]);
        }
    }
}
