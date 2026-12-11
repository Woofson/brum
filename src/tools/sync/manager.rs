//! Saved backups, schedules, run history with per-file logs, and restore.

use super::engine::{self, JobSpec, LogEntry, Mode, Progress, RunCounts, STAMP_FORMAT, VERSIONS_DIR};
use super::exclude::Exclusions;
use super::store::{join_rel, safe_rel, DirItem, FileMeta, Listing, LocalStore, Store, PART_SUFFIX};
use crate::tools::tasks::TaskManager;
use chrono::{Local, NaiveDateTime, TimeZone, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tracing::{error, info, warn};
use uuid::Uuid;

fn default_true() -> bool {
    true
}
fn default_mode() -> String {
    "versions".into()
}
fn default_retention() -> u32 {
    30
}
fn default_log_days() -> u32 {
    90
}
fn default_schedule() -> String {
    "manual".into()
}
fn default_interval() -> u32 {
    5
}
fn default_transfer() -> String {
    "builtin".into()
}

/// A saved backup
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupProfile {
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// The (first) folder to back up
    pub source_dir: String,
    /// All folders to back up; each gets its own subfolder in the backup when there are several
    #[serde(default)]
    pub sources: Vec<String>,
    pub dest_dir: String,
    /// "copy", "versions" or "two_way"
    #[serde(default = "default_mode")]
    pub profile_mode: String,
    /// Never remove files from the backup, even when they are gone from the source
    #[serde(default)]
    pub never_remove: bool,
    /// Rewrite only the changed parts of large files
    #[serde(default = "default_true")]
    pub block_delta: bool,
    /// Read each copy back and compare it with the original
    #[serde(default = "default_true")]
    pub verify_checksum: bool,
    /// Folder at the destination that keeps old versions; empty means `.brum-versions`
    #[serde(default)]
    pub archive_dir: Option<String>,
    /// Days to keep old versions; 0 keeps them forever
    #[serde(default = "default_retention")]
    pub retention_days: u32,
    /// "manual", "interval" or "daily"
    #[serde(default = "default_schedule")]
    pub schedule_type: String,
    #[serde(default = "default_interval")]
    pub schedule_interval_mins: u32,
    /// "HH:MM" for daily backups
    #[serde(default)]
    pub schedule_time: Option<String>,
    #[serde(default)]
    pub webhook_url: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub last_run: Option<i64>,
    #[serde(default)]
    pub last_status: Option<String>,
    #[serde(default)]
    pub last_result: Option<String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub exclusions: Option<String>,
    /// Brum user who made it; backups from before owners existed are admin-only
    #[serde(default)]
    pub owner: Option<String>,
    /// Days to keep run logs
    #[serde(default = "default_log_days")]
    pub log_retention_days: u32,
    /// When the last run started (used by the schedule, so a running backup is never started twice)
    #[serde(default)]
    pub last_started: Option<i64>,
    /// Address of the Fleet machine for fleet:// destinations; set by the server when saving
    #[serde(default, skip_deserializing)]
    pub dest_endpoint: Option<String>,
    /// Git collections: the remote to push to (optional)
    #[serde(default)]
    pub git_remote: Option<String>,
    /// Git collections: push after every saved version
    #[serde(default)]
    pub git_push: bool,
    /// Git collections: files to store encrypted (patterns, one per line)
    #[serde(default)]
    pub git_encrypt: Option<String>,
    /// Git collections: the passphrase that unlocks the key of the encrypted files. Kept here
    /// (sealed), never in the repository. Accepted from the browser, never sent back.
    #[serde(default, skip_serializing)]
    pub git_passphrase: Option<String>,
    /// Who does the copying: "builtin" (Brum) or "rsync"
    #[serde(default = "default_transfer")]
    pub transfer: String,
    /// Password for a remote source (SFTP). Accepted from the browser, never sent back.
    #[serde(default, skip_serializing)]
    pub source_password: Option<String>,
    /// Password for a remote destination (SFTP). Accepted from the browser, never sent back.
    #[serde(default, skip_serializing)]
    pub dest_password: Option<String>,
}

impl BackupProfile {
    /// Every folder this backup copies from
    pub fn all_sources(&self) -> Vec<String> {
        let list: Vec<String> = self.sources.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        if list.is_empty() { vec![self.source_dir.clone()] } else { list }
    }
    pub fn is_multi_source(&self) -> bool {
        self.all_sources().len() > 1
    }
    pub fn mode(&self) -> Mode {
        Mode::parse(&self.profile_mode).0
    }
    pub fn versions_dir(&self) -> String {
        self.archive_dir
            .as_deref()
            .map(|d| d.trim().trim_matches('/'))
            .filter(|d| !d.is_empty() && !d.contains(".."))
            .unwrap_or(VERSIONS_DIR)
            .to_string()
    }
}

/// One backup or restore run
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRecord {
    pub id: String,
    pub profile_id: String,
    pub profile_name: String,
    /// "backup" or "restore"
    pub kind: String,
    /// "manual" or "schedule"
    pub trigger: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    /// "running", "ok", "warning", "failed", "cancelled", "nothing" (already up to date)
    pub status: String,
    #[serde(flatten)]
    pub counts: RunCounts,
    pub warnings: u64,
    pub duration_ms: u64,
    /// Plain one-line summary, or why it failed
    pub message: Option<String>,
}

/// One line of a run's per-file log
#[derive(Debug, Clone, Serialize)]
pub struct RunFile {
    pub seq: i64,
    pub path: String,
    pub action: String,
    pub size: u64,
    pub ok: bool,
    pub detail: Option<String>,
}

/// What is running right now for a backup
#[derive(Debug, Clone, Serialize)]
pub struct RunningInfo {
    pub run_id: String,
    pub kind: String,
    pub started_at: i64,
    #[serde(flatten)]
    pub progress: Progress,
}

struct Running {
    run_id: String,
    kind: String,
    started_at: i64,
    progress: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
}

/// A backup as the window shows it
#[derive(Debug, Clone, Serialize)]
pub struct ProfileView {
    #[serde(flatten)]
    pub profile: BackupProfile,
    /// A password is saved for the remote source / destination (the password itself is never sent)
    pub has_source_password: bool,
    pub has_dest_password: bool,
    pub has_git_passphrase: bool,
    pub running: Option<RunningInfo>,
    pub next_run: Option<i64>,
    pub last: Option<RunRecord>,
    pub last_success_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewResult {
    pub summary: engine::PlanSummary,
    pub items: Vec<engine::PlanItem>,
    pub total_items: usize,
    pub warnings: Vec<String>,
    pub total_warnings: usize,
    /// Git collections: files that look like passwords or keys and are not encrypted
    #[serde(default)]
    pub sensitive: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RestorePoint {
    /// "latest" or the dated folder name
    pub id: String,
    pub label: String,
    pub when: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RestoreRequest {
    #[serde(default = "latest")]
    pub point: String,
    /// Files and folders inside the backup; empty restores everything
    #[serde(default)]
    pub items: Vec<String>,
    /// "separate" (default), "original" or "folder"
    #[serde(default = "separate")]
    pub target: String,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub confirm_overwrite: bool,
    #[serde(default)]
    pub dry_run: bool,
}
fn latest() -> String {
    "latest".into()
}
fn separate() -> String {
    "separate".into()
}

#[derive(Debug, Clone, Serialize)]
pub struct RestorePreview {
    pub files: u64,
    pub bytes: u64,
    /// Existing files at the target that would be replaced
    pub overwrites: u64,
    pub target_path: String,
    pub needs_confirmation: bool,
    pub run_id: Option<String>,
    /// Where each file lands (the first `PREVIEW_ITEMS`)
    pub items: Vec<RestoreItem>,
    /// Files Brum may not write; they are skipped and listed in the log
    pub skipped: Vec<RestoreItem>,
}

/// Files listed one by one in a restore preview
const PREVIEW_ITEMS: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreItem {
    /// Path inside the backup
    pub path: String,
    /// Where it is written
    pub to: String,
    /// An existing file there is replaced
    #[serde(default)]
    pub replaces: bool,
}

/// One tracked item of a collection opened on this machine
#[derive(Debug, Clone, Serialize)]
pub struct OpenedItem {
    /// Where it was on the machine that saved it
    pub original: String,
    /// Where it goes on this machine
    pub path: String,
    pub in_repository: String,
}

/// Whether Brum may create or replace `path`: it writes a temporary file beside it and renames it,
/// so the nearest folder that exists on the way must be writable
#[cfg(unix)]
fn can_write(path: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let mut dir = path.parent();
    while let Some(d) = dir {
        if d.exists() {
            let Ok(c) = std::ffi::CString::new(d.as_os_str().as_bytes()) else { return false };
            return unsafe { libc::access(c.as_ptr(), libc::W_OK) } == 0;
        }
        dir = d.parent();
    }
    false
}
#[cfg(not(unix))]
fn can_write(_path: &std::path::Path) -> bool {
    true
}

const PROFILE_COLUMNS: &str = "id, name, source_dir, dest_dir, profile_mode, block_delta, verify_checksum, archive_dir, retention_days, schedule_type, schedule_interval_mins, schedule_time, webhook_url, enabled, last_run, last_status, last_result, created_at, exclusions, owner, never_remove, log_retention_days, last_started, source_password, dest_password, transfer, dest_endpoint, sources, git_remote, git_push, git_encrypt, git_passphrase";
const RUN_COLUMNS: &str = "id, profile_id, profile_name, kind, trigger, started_at, finished_at, status, copied, updated, removed, versions_kept, failed, bytes, warnings, duration_ms, message";

fn profile_from_row(row: &rusqlite::Row) -> rusqlite::Result<BackupProfile> {
    Ok(BackupProfile {
        id: row.get(0)?,
        name: row.get(1)?,
        source_dir: row.get(2)?,
        dest_dir: row.get(3)?,
        profile_mode: row.get(4)?,
        block_delta: row.get::<_, i64>(5)? == 1,
        verify_checksum: row.get::<_, i64>(6)? == 1,
        archive_dir: row.get(7)?,
        retention_days: row.get::<_, i64>(8)?.max(0) as u32,
        schedule_type: row.get(9)?,
        schedule_interval_mins: row.get::<_, i64>(10)?.max(1) as u32,
        schedule_time: row.get(11)?,
        webhook_url: row.get(12)?,
        enabled: row.get::<_, i64>(13)? == 1,
        last_run: row.get(14)?,
        last_status: row.get(15)?,
        last_result: row.get(16)?,
        created_at: row.get(17)?,
        exclusions: row.get(18)?,
        owner: row.get(19)?,
        never_remove: row.get::<_, Option<i64>>(20)?.unwrap_or(0) == 1,
        log_retention_days: row.get::<_, Option<i64>>(21)?.unwrap_or(90).max(1) as u32,
        last_started: row.get(22)?,
        source_password: crate::secrets::open_opt(row.get(23)?),
        dest_password: crate::secrets::open_opt(row.get(24)?),
        transfer: row.get::<_, Option<String>>(25)?.unwrap_or_else(default_transfer),
        dest_endpoint: row.get(26)?,
        sources: row.get::<_, Option<String>>(27)?.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default(),
        git_remote: row.get(28)?,
        git_push: row.get::<_, Option<i64>>(29)?.unwrap_or(0) == 1,
        git_encrypt: row.get(30)?,
        git_passphrase: crate::secrets::open_opt(row.get(31)?),
    })
}

fn run_from_row(row: &rusqlite::Row) -> rusqlite::Result<RunRecord> {
    let n = |i: usize| -> rusqlite::Result<u64> { Ok(row.get::<_, Option<i64>>(i)?.unwrap_or(0).max(0) as u64) };
    Ok(RunRecord {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        profile_name: row.get(2)?,
        kind: row.get(3)?,
        trigger: row.get(4)?,
        started_at: row.get(5)?,
        finished_at: row.get(6)?,
        status: row.get(7)?,
        counts: RunCounts { copied: n(8)?, updated: n(9)?, removed: n(10)?, versions_kept: n(11)?, failed: n(12)?, bytes: n(13)? },
        warnings: n(14)?,
        duration_ms: n(15)?,
        message: row.get(16)?,
    })
}

/// Opens the place a backup path points at: a local (or mounted) folder, or an SFTP address
pub fn store_for(path: &str, password: Option<&str>, endpoint: Option<&str>, sftp: &crate::config::SftpConfig) -> Result<Arc<dyn Store>, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("No folder chosen".into());
    }
    let lower = path.to_lowercase();
    if lower.starts_with("sftp://") || lower.starts_with("ssh://") {
        return Ok(Arc::new(super::sftp_store::SftpStore::new(path, password, sftp)?));
    }
    if lower.starts_with("rclone://") {
        return Ok(Arc::new(super::rclone_store::RcloneStore::new(path)?));
    }
    if lower.starts_with("proton://") {
        // For Proton Drive the "password" is the Brum user whose Proton login is used (see with_fleet_login)
        let user = password.filter(|u| !u.trim().is_empty()).ok_or("This backup has no owner, so it has no Proton login to use")?;
        return Ok(Arc::new(super::proton_store::ProtonStore::new(path, user)?));
    }
    if lower.starts_with("fleet://") {
        let endpoint = endpoint.ok_or("A Fleet machine can only be where backups are kept, not what is backed up")?;
        return Ok(Arc::new(super::fleet_store::FleetStore::new(path, endpoint, password)?));
    }
    if path.contains("://") {
        let scheme = path.split("://").next().unwrap_or_default();
        return Err(format!("{scheme}:// places are not supported for backups. Use a folder on this machine, a mounted share, SFTP (sftp://), an rclone remote (rclone://), a Fleet machine (fleet://) or Proton Drive (proton://)."));
    }
    Ok(Arc::new(LocalStore::new(path)))
}

/// What a backup copies from: its folder, or several folders each under its own name
fn source_store(p: &BackupProfile, sftp: &crate::config::SftpConfig) -> Result<Arc<dyn Store>, String> {
    let sources = p.all_sources();
    if p.mode() == Mode::Git {
        let home = dirs::home_dir().map(|h| h.to_string_lossy().to_string());
        return Ok(Arc::new(super::store::MirrorStore::new(&sources, home.as_deref())));
    }
    if sources.len() == 1 {
        return store_for(&p.source_dir, p.source_password.as_deref(), None, sftp);
    }
    let names = super::store::source_names(&sources);
    let parts = names.into_iter().zip(sources.iter()).map(|(name, path)| Ok((name, store_for(path, None, None, sftp)?))).collect::<Result<Vec<_>, String>>()?;
    Ok(Arc::new(super::store::MultiStore::new(parts)))
}

/// `sftp://user:secret@host/path` becomes `sftp://user@host/path`, with the secret kept as the password
fn move_password_out_of_address(path: &mut String, password: &mut Option<String>) {
    let Some((scheme, rest)) = path.split_once("://") else { return };
    let Some((userinfo, host_path)) = rest.rsplit_once('@') else { return };
    if host_path.contains('/') && userinfo.contains('/') {
        return; // the "@" belongs to the path, not to a login
    }
    if let Some((user, secret)) = userinfo.split_once(':') {
        if !secret.is_empty() {
            *password = Some(crate::vfs::sftp::percent_decode(secret));
        }
        *path = format!("{scheme}://{user}@{host_path}");
    }
}

/// A git collection's key for its encrypted files, unlocked with the saved passphrase. With
/// `create`, a collection with a passphrase but no key yet gets one (written into the repository).
fn collection_cipher(p: &BackupProfile, create: bool) -> Result<Option<Arc<super::crypt::Cipher>>, String> {
    let Some(pass) = p.git_passphrase.as_deref().filter(|x| !x.is_empty()) else { return Ok(None) };
    let repo = std::path::Path::new(&p.dest_dir);
    match super::crypt::KeyFile::read(repo)? {
        Some(kf) => Ok(Some(Arc::new(kf.unlock(pass)?))),
        None if create => {
            let (kf, cipher) = super::crypt::KeyFile::create(pass, encrypt_list(p))?;
            kf.write(repo)?;
            Ok(Some(Arc::new(cipher)))
        }
        None => Ok(None),
    }
}

/// The "encrypt" patterns of a collection, one per entry
fn encrypt_list(p: &BackupProfile) -> Vec<String> {
    p.git_encrypt.as_deref().unwrap_or("").split(['\n', ',', ';']).map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect()
}

/// A collection's repository (or a saved version) seen with its encrypted files decrypted
fn collection_view(p: &BackupProfile, store: Arc<dyn Store>, cipher: Option<Arc<super::crypt::Cipher>>, working_folder: bool) -> Arc<dyn Store> {
    let patterns = Exclusions::parse(p.git_encrypt.as_deref().unwrap_or(""));
    Arc::new(super::crypt::CryptStore::new(store, cipher, patterns, working_folder))
}

fn spec_for(p: &BackupProfile, sftp: &crate::config::SftpConfig) -> Result<JobSpec, String> {
    let (mode, implied_never_remove) = Mode::parse(&p.profile_mode);
    let mut dest = store_for(&p.dest_dir, p.dest_password.as_deref(), p.dest_endpoint.as_deref(), sftp)?;
    if mode == Mode::Git {
        dest = collection_view(p, dest, collection_cipher(p, false)?, true);
    }
    Ok(JobSpec {
        source: source_store(p, sftp)?,
        dest,
        mode,
        never_remove: (p.never_remove || implied_never_remove) && mode != Mode::TwoWay,
        verify: p.verify_checksum,
        partial_updates: p.block_delta,
        exclusions: Exclusions::parse(p.exclusions.as_deref().unwrap_or("")),
        versions_dir: p.versions_dir(),
        retention_days: p.retention_days,
    })
}

/// Same place, ignoring a trailing slash
fn same_path(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// Checks that make sense before saving or previewing a backup
pub fn check_paths(p: &BackupProfile) -> Result<(), String> {
    let sources = p.all_sources();
    if p.mode() == Mode::Git {
        if p.dest_dir.contains("://") {
            return Err("A git collection is kept in a folder on this machine. Push it to a remote to have a copy elsewhere.".into());
        }
        if let Some(s) = sources.iter().find(|s| s.contains("://")) {
            return Err(format!("A git collection tracks files and folders on this machine ({s} is not)"));
        }
        if p.transfer == "rsync" {
            return Err("A git collection is copied by Brum, not rsync".into());
        }
    }
    if sources.len() > 1 {
        if p.mode() == Mode::TwoWay {
            return Err("Keeping two folders the same works with one folder at a time. Use Copy, Copy and keep old versions, or a git collection for several folders.".into());
        }
        if p.transfer == "rsync" {
            return Err("rsync works with one folder at a time. Choose Brum's own copier for several folders.".into());
        }
        for (i, a) in sources.iter().enumerate() {
            if a.contains("://") {
                return Err(format!("With several folders, each must be a folder on this machine or a mounted share ({a} is not)"));
            }
            for b in sources.iter().skip(i + 1) {
                let (a2, b2) = (a.trim_end_matches('/'), b.trim_end_matches('/'));
                if b2.starts_with(&format!("{a2}/")) || a2.starts_with(&format!("{b2}/")) {
                    return Err(format!("{b} and {a}: one folder is inside the other, so it would be backed up twice"));
                }
            }
        }
        for src in &sources {
            let mut one = p.clone();
            one.sources = vec![src.clone()];
            one.source_dir = src.clone();
            check_paths(&one)?;
        }
        return Ok(());
    }
    let (s, d) = (p.source_dir.trim_end_matches('/'), p.dest_dir.trim_end_matches('/'));
    if s.is_empty() || d.is_empty() {
        return Err("Choose both what to back up and where to keep it".into());
    }
    if same_path(s, d) {
        return Err("What to back up and where to keep it are the same folder".into());
    }
    if d.starts_with(&format!("{s}/")) {
        return Err("The backup cannot be kept inside the folder it backs up".into());
    }
    if s.starts_with(&format!("{d}/")) && p.mode() == Mode::TwoWay {
        return Err("One folder cannot be inside the other for two-way sync".into());
    }
    Ok(())
}

#[derive(Clone)]
pub struct BackupManager {
    db: Arc<Mutex<Connection>>,
    running: Arc<Mutex<HashMap<String, Running>>>,
    /// Host key checking for SFTP locations, from Brum's storage settings
    sftp: Arc<crate::config::SftpConfig>,
    /// Makes a short-lived login for a user, for Fleet machines that have no token of their own
    login_minter: Arc<std::sync::OnceLock<LoginMinter>>,
}

pub type LoginMinter = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

impl BackupManager {
    pub fn new(db: Arc<Mutex<Connection>>) -> Result<Self, String> {
        {
            let conn = db.lock().map_err(|e| e.to_string())?;
            Self::migrate(&conn).map_err(|e| format!("Backup tables: {e}"))?;
        }
        Ok(Self { db, running: Arc::new(Mutex::new(HashMap::new())), sftp: Arc::new(crate::config::SftpConfig::default()), login_minter: Arc::new(std::sync::OnceLock::new()) })
    }

    /// For Fleet machines without a token: log in as the backup's owner, the way the Fleet proxy
    /// logs in as the person using it (this works where the machines accept each other's logins)
    pub fn set_login_minter(&self, f: impl Fn(&str) -> Option<String> + Send + Sync + 'static) {
        let _ = self.login_minter.set(Arc::new(f));
    }

    /// The backup with a login for its Fleet destination filled in when it has none of its own
    fn with_fleet_login(&self, p: &BackupProfile) -> BackupProfile {
        let mut p = p.clone();
        // Proton Drive uses the owner's own Proton login; older backups without an owner use admin's
        if p.dest_dir.to_lowercase().starts_with("proton://") {
            p.dest_password = Some(p.owner.clone().unwrap_or_else(|| "admin".to_string()));
            return p;
        }
        if p.dest_dir.to_lowercase().starts_with("fleet://") && p.dest_password.as_deref().unwrap_or("").trim().is_empty() {
            if let (Some(owner), Some(mint)) = (p.owner.as_deref(), self.login_minter.get()) {
                p.dest_password = mint(owner);
            }
        }
        p
    }

    /// Uses Brum's SFTP settings (host key checking, known hosts file) for remote locations
    pub fn with_sftp_config(mut self, cfg: crate::config::SftpConfig) -> Self {
        self.sftp = Arc::new(cfg);
        self
    }

    fn migrate(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS backup_profiles (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                source_dir TEXT NOT NULL,
                dest_dir TEXT NOT NULL,
                profile_mode TEXT NOT NULL,
                block_delta INTEGER DEFAULT 1,
                verify_checksum INTEGER DEFAULT 1,
                archive_dir TEXT,
                retention_days INTEGER DEFAULT 30,
                schedule_type TEXT DEFAULT 'manual',
                schedule_interval_mins INTEGER DEFAULT 60,
                schedule_time TEXT,
                webhook_url TEXT,
                enabled INTEGER DEFAULT 1,
                last_run INTEGER,
                last_status TEXT,
                last_result TEXT,
                created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS backup_runs (
                id TEXT PRIMARY KEY,
                profile_id TEXT NOT NULL,
                profile_name TEXT NOT NULL,
                kind TEXT NOT NULL DEFAULT 'backup',
                trigger TEXT NOT NULL DEFAULT 'manual',
                started_at INTEGER NOT NULL,
                finished_at INTEGER,
                status TEXT NOT NULL,
                copied INTEGER DEFAULT 0,
                updated INTEGER DEFAULT 0,
                removed INTEGER DEFAULT 0,
                versions_kept INTEGER DEFAULT 0,
                failed INTEGER DEFAULT 0,
                bytes INTEGER DEFAULT 0,
                warnings INTEGER DEFAULT 0,
                duration_ms INTEGER DEFAULT 0,
                message TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_backup_runs_profile ON backup_runs(profile_id, started_at);
            CREATE TABLE IF NOT EXISTS backup_run_files (
                run_id TEXT NOT NULL,
                seq INTEGER NOT NULL,
                path TEXT NOT NULL,
                action TEXT NOT NULL,
                size INTEGER DEFAULT 0,
                ok INTEGER DEFAULT 1,
                detail TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_backup_run_files_run ON backup_run_files(run_id, seq);
            CREATE TABLE IF NOT EXISTS backup_state (
                profile_id TEXT NOT NULL,
                path TEXT NOT NULL,
                size INTEGER NOT NULL,
                mtime INTEGER NOT NULL,
                PRIMARY KEY (profile_id, path)
            );",
        )?;

        let mut have: Vec<String> = Vec::new();
        {
            let mut stmt = conn.prepare("PRAGMA table_info(backup_profiles)")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            for r in rows.flatten() {
                have.push(r);
            }
        }
        for (col, def) in [
            ("exclusions", "TEXT"),
            ("owner", "TEXT"),
            ("never_remove", "INTEGER DEFAULT 0"),
            ("log_retention_days", "INTEGER DEFAULT 90"),
            ("last_started", "INTEGER"),
            ("source_password", "TEXT"),
            ("dest_password", "TEXT"),
            ("transfer", "TEXT DEFAULT 'builtin'"),
            ("dest_endpoint", "TEXT"),
            ("sources", "TEXT"),
            ("git_remote", "TEXT"),
            ("git_push", "INTEGER DEFAULT 0"),
            ("git_encrypt", "TEXT"),
            ("git_passphrase", "TEXT"),
        ] {
            if !have.iter().any(|c| c == col) {
                conn.execute(&format!("ALTER TABLE backup_profiles ADD COLUMN {col} {def}"), [])?;
            }
        }

        // Old tool's modes and schedules, in today's words
        conn.execute_batch(
            "UPDATE backup_profiles SET profile_mode = 'copy', never_remove = 1 WHERE profile_mode IN ('contribute', 'additive');
             UPDATE backup_profiles SET profile_mode = 'copy', source_dir = dest_dir, dest_dir = source_dir WHERE profile_mode = 'mirror_right_to_left';
             UPDATE backup_profiles SET profile_mode = 'copy' WHERE profile_mode IN ('echo', 'mirror', 'mirror_left_to_right', '1way');
             UPDATE backup_profiles SET profile_mode = 'versions' WHERE profile_mode IN ('subscribe', 'archive', 'versioning');
             UPDATE backup_profiles SET profile_mode = 'two_way' WHERE profile_mode IN ('synchronize', 'sync', 'bidirectional_newer', '2way');
             UPDATE backup_profiles SET schedule_type = 'interval', schedule_interval_mins = 5 WHERE schedule_type = 'realtime';",
        )?;

        // Old history becomes runs (once); the old table is left in place
        let old_history: bool = conn
            .query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'backup_history'", [], |_| Ok(true))
            .optional()?
            .unwrap_or(false);
        if old_history {
            conn.execute(
                "INSERT OR IGNORE INTO backup_runs (id, profile_id, profile_name, kind, trigger, started_at, finished_at, status, copied, updated, removed, versions_kept, bytes, duration_ms, message)
                 SELECT id, profile_id, profile_name, 'backup', 'manual', started_at, finished_at,
                        CASE status WHEN 'success' THEN 'ok' ELSE status END,
                        files_copied, files_updated, files_deleted, files_archived, bytes_transferred, duration_ms, error_message
                 FROM backup_history",
                [],
            )?;
        }

        // Passwords saved before they were encrypted
        let plain: Vec<(String, Option<String>, Option<String>)> = conn
            .prepare("SELECT id, source_password, dest_password FROM backup_profiles")
            .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|m| m.flatten().collect()))
            .unwrap_or_default();
        for (id, sp, dp) in plain {
            let seal = |v: &Option<String>| v.as_deref().filter(|x| !x.is_empty() && !crate::secrets::is_sealed(x)).map(crate::secrets::seal);
            let (ns, nd) = (seal(&sp), seal(&dp));
            if ns.is_some() || nd.is_some() {
                conn.execute(
                    "UPDATE backup_profiles SET source_password = COALESCE(?1, source_password), dest_password = COALESCE(?2, dest_password) WHERE id = ?3",
                    params![ns, nd, id],
                )?;
            }
        }

        // Runs that were going when Brum stopped
        conn.execute(
            "UPDATE backup_runs SET status = 'failed', message = 'Brum stopped during this run' WHERE status = 'running'",
            [],
        )?;
        Ok(())
    }

    // ---------------- Profiles ----------------

    pub fn list_profiles(&self) -> Vec<BackupProfile> {
        let Ok(conn) = self.db.lock() else { return Vec::new() };
        let sql = format!("SELECT {PROFILE_COLUMNS} FROM backup_profiles ORDER BY name COLLATE NOCASE");
        let Ok(mut stmt) = conn.prepare(&sql) else { return Vec::new() };
        let rows = stmt.query_map([], profile_from_row);
        rows.map(|r| r.flatten().collect()).unwrap_or_default()
    }

    pub fn get_profile(&self, id: &str) -> Option<BackupProfile> {
        let conn = self.db.lock().ok()?;
        conn.query_row(&format!("SELECT {PROFILE_COLUMNS} FROM backup_profiles WHERE id = ?1"), params![id], profile_from_row)
            .optional()
            .ok()
            .flatten()
    }

    pub fn save_profile(&self, mut p: BackupProfile) -> Result<BackupProfile, String> {
        p.name = p.name.trim().to_string();
        if p.name.is_empty() {
            return Err("Give the backup a name".into());
        }
        p.profile_mode = Mode::parse(&p.profile_mode).0.as_str().to_string();
        if !matches!(p.schedule_type.as_str(), "manual" | "interval" | "daily") {
            p.schedule_type = "manual".into();
        }
        if p.schedule_type == "daily" {
            let t = p.schedule_time.clone().unwrap_or_default();
            if chrono::NaiveTime::parse_from_str(&t, "%H:%M").is_err() {
                return Err("Choose a time of day for the daily backup".into());
            }
        }
        p.schedule_interval_mins = p.schedule_interval_mins.clamp(1, 7 * 24 * 60);
        // One list of sources; the first is also kept as source_dir
        let mut list: Vec<String> = Vec::new();
        for src in p.all_sources() {
            if !list.iter().any(|x| same_path(x, &src)) {
                list.push(src);
            }
        }
        if let Some(first) = list.first() {
            p.source_dir = first.clone();
        }
        p.sources = list;
        move_password_out_of_address(&mut p.source_dir, &mut p.source_password);
        move_password_out_of_address(&mut p.dest_dir, &mut p.dest_password);
        // Only remote places have passwords
        if !p.source_dir.contains("://") {
            p.source_password = None;
        }
        if !p.dest_dir.contains("://") {
            p.dest_password = None;
        }
        if !p.dest_dir.to_lowercase().starts_with("fleet://") {
            p.dest_endpoint = None;
        }
        check_paths(&p)?;
        if p.transfer != "rsync" {
            p.transfer = default_transfer();
        }
        let existing = if p.id.is_empty() { None } else { self.get_profile(&p.id) };
        if p.id.is_empty() {
            p.id = Uuid::new_v4().to_string();
        }
        if let Some(old) = &existing {
            p.created_at = old.created_at;
            p.last_run = old.last_run;
            p.last_status = old.last_status.clone();
            p.last_result = old.last_result.clone();
            p.last_started = old.last_started;
            // The browser never sees saved passwords; an empty field keeps them while the place stays the same
            if p.source_password.as_deref().unwrap_or("").is_empty() && same_path(&old.source_dir, &p.source_dir) {
                p.source_password = old.source_password.clone();
            }
            if p.dest_password.as_deref().unwrap_or("").is_empty() && same_path(&old.dest_dir, &p.dest_dir) {
                p.dest_password = old.dest_password.clone();
            }
            if p.dest_endpoint.is_none() && same_path(&old.dest_dir, &p.dest_dir) {
                p.dest_endpoint = old.dest_endpoint.clone();
            }
            if p.git_passphrase.as_deref().unwrap_or("").is_empty() && same_path(&old.dest_dir, &p.dest_dir) {
                p.git_passphrase = old.git_passphrase.clone();
            }
            // A different pair of folders starts a two-way sync from scratch
            if !same_path(&old.source_dir, &p.source_dir) || !same_path(&old.dest_dir, &p.dest_dir) || old.mode() != p.mode() {
                self.clear_state(&p.id);
            }
        } else {
            p.created_at = Utc::now().timestamp();
        }
        if p.transfer == "rsync" {
            super::rsync::check(&p.dest_dir, p.dest_password.as_deref(), &p.source_dir, p.mode())?;
        }
        // Encryption: a passphrase for encrypted files; a new one locks the same key again
        let mut new_key_file = None;
        p.git_encrypt = p.git_encrypt.as_deref().map(str::trim).filter(|e| !e.is_empty() && p.mode() == Mode::Git).map(String::from);
        if p.mode() != Mode::Git {
            p.git_passphrase = None;
        }
        let pass = p.git_passphrase.clone().filter(|x| !x.is_empty());
        if p.git_encrypt.is_some() && pass.is_none() {
            return Err("Choose a passphrase for the encrypted files".into());
        }
        if let Some(new) = &pass {
            if new.chars().count() < 8 {
                return Err("The passphrase needs at least 8 characters".into());
            }
            if let Some(kf) = super::crypt::KeyFile::read(std::path::Path::new(&p.dest_dir))? {
                let old = existing.as_ref().and_then(|o| o.git_passphrase.clone()).filter(|x| !x.is_empty() && x != new);
                match old {
                    // Changed: the old passphrase unlocks the key, the new one locks it
                    Some(old) => new_key_file = Some((kf.relock(&old, new)?, kf)),
                    // Unchanged, or the first one for an existing repository: it must fit
                    None => {
                        kf.unlock(new)?;
                    }
                }
            }
        }
        if let Some((kf, _)) = &new_key_file {
            kf.write(std::path::Path::new(&p.dest_dir))?;
        }
        let conn = self.db.lock().map_err(|e| e.to_string())?;
        conn.execute(
            &format!(
                "INSERT INTO backup_profiles ({PROFILE_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, source_dir = excluded.source_dir, dest_dir = excluded.dest_dir,
                   profile_mode = excluded.profile_mode, block_delta = excluded.block_delta, verify_checksum = excluded.verify_checksum,
                   archive_dir = excluded.archive_dir, retention_days = excluded.retention_days, schedule_type = excluded.schedule_type,
                   schedule_interval_mins = excluded.schedule_interval_mins, schedule_time = excluded.schedule_time,
                   webhook_url = excluded.webhook_url, enabled = excluded.enabled, exclusions = excluded.exclusions,
                   owner = excluded.owner, never_remove = excluded.never_remove, log_retention_days = excluded.log_retention_days,
                   source_password = excluded.source_password, dest_password = excluded.dest_password, transfer = excluded.transfer, dest_endpoint = excluded.dest_endpoint, sources = excluded.sources,
                   git_remote = excluded.git_remote, git_push = excluded.git_push, git_encrypt = excluded.git_encrypt, git_passphrase = excluded.git_passphrase"
            ),
            params![
                p.id,
                p.name,
                p.source_dir,
                p.dest_dir,
                p.profile_mode,
                p.block_delta as i64,
                p.verify_checksum as i64,
                p.archive_dir,
                p.retention_days as i64,
                p.schedule_type,
                p.schedule_interval_mins as i64,
                p.schedule_time,
                p.webhook_url,
                p.enabled as i64,
                p.last_run,
                p.last_status,
                p.last_result,
                p.created_at,
                p.exclusions,
                p.owner,
                p.never_remove as i64,
                p.log_retention_days.max(1) as i64,
                p.last_started,
                crate::secrets::seal_opt(p.source_password.as_deref()),
                crate::secrets::seal_opt(p.dest_password.as_deref()),
                p.transfer,
                p.dest_endpoint,
                serde_json::to_string(&p.sources).unwrap_or_else(|_| "[]".into()),
                p.git_remote,
                p.git_push as i64,
                p.git_encrypt,
                crate::secrets::seal_opt(p.git_passphrase.as_deref()),
            ],
        )
        .map_err(|e| {
            // Not saved: the key stays locked with the old passphrase
            if let Some((_, old_kf)) = &new_key_file {
                let _ = old_kf.write(std::path::Path::new(&p.dest_dir));
            }
            format!("Could not save the backup: {e}")
        })?;
        Ok(p)
    }

    /// Removes the backup's settings, history and sync memory. The backed-up files stay where they are.
    pub fn delete_profile(&self, id: &str) -> Result<(), String> {
        if self.is_running(id) {
            return Err("Stop the running backup first".into());
        }
        let conn = self.db.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM backup_run_files WHERE run_id IN (SELECT id FROM backup_runs WHERE profile_id = ?1)", params![id]).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM backup_runs WHERE profile_id = ?1", params![id]).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM backup_state WHERE profile_id = ?1", params![id]).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM backup_profiles WHERE id = ?1", params![id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// A git collection made from an existing repository (copied from another machine, or cloned),
    /// with its tracked items remapped to this machine: `home/...` into the current home, `root/...`
    /// to the same full path. Not saved yet; the caller checks access and saves it.
    pub fn collection_from_repo(&self, repo: &str, name: Option<&str>, passphrase: Option<&str>) -> Result<(BackupProfile, Vec<OpenedItem>, Vec<String>), String> {
        let repo_path = std::path::Path::new(repo);
        if !repo_path.join(".git").exists() {
            return Err("This folder is not a git repository".into());
        }
        let (manifest_name, entries) = super::git_repo::read_manifest(repo_path)?;
        if let Some(other) = self.list_profiles().into_iter().find(|p| same_path(&p.dest_dir, repo)) {
            return Err(format!("This collection is already open in Brum as \"{}\"", other.name));
        }
        // Encrypted files: the passphrase must unlock their key
        let passphrase = passphrase.map(str::trim).filter(|x| !x.is_empty());
        let key_file = super::crypt::KeyFile::read(repo_path)?;
        if let Some(kf) = &key_file {
            let pass = passphrase.ok_or("This collection has encrypted files. Enter its passphrase.")?;
            kf.unlock(pass)?;
        }
        let home = dirs::home_dir().map(|h| h.to_string_lossy().to_string());
        let mut items = Vec::new();
        let mut left_out = Vec::new();
        for (original, in_repo) in entries {
            match super::store::unmirror(&in_repo, home.as_deref()) {
                Some(path) if !items.iter().any(|i: &OpenedItem| i.path == path) => items.push(OpenedItem { original, path, in_repository: in_repo }),
                Some(_) => {}
                None => left_out.push(format!("{in_repo}: not a place Brum can restore to")),
            }
        }
        if items.is_empty() {
            return Err("None of the files or folders in this collection can be placed on this machine".into());
        }
        let name = name.map(str::trim).filter(|n| !n.is_empty()).map(String::from).unwrap_or_else(|| {
            if manifest_name.trim().is_empty() {
                repo_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Collection".into())
            } else {
                manifest_name.trim().to_string()
            }
        });
        let sources: Vec<String> = items.iter().map(|i| i.path.clone()).collect();
        let profile: BackupProfile = serde_json::from_value(serde_json::json!({
            "name": name,
            "source_dir": sources[0],
            "sources": sources,
            "dest_dir": repo,
            "profile_mode": "git",
            "schedule_type": "manual",
            "git_remote": super::git_repo::remote_url(repo_path),
            "git_encrypt": key_file.as_ref().map(|kf| kf.patterns.join("\n")).filter(|x| !x.is_empty()),
            "git_passphrase": key_file.as_ref().and(passphrase),
        }))
        .map_err(|e| e.to_string())?;
        Ok((profile, items, left_out))
    }

    /// Pauses or resumes the schedule; returns whether it is now active
    pub fn toggle_profile(&self, id: &str) -> Result<bool, String> {
        let conn = self.db.lock().map_err(|e| e.to_string())?;
        conn.execute("UPDATE backup_profiles SET enabled = 1 - enabled WHERE id = ?1", params![id]).map_err(|e| e.to_string())?;
        conn.query_row("SELECT enabled FROM backup_profiles WHERE id = ?1", params![id], |r| r.get::<_, i64>(0))
            .map(|v| v == 1)
            .map_err(|e| e.to_string())
    }

    pub fn view(&self, p: BackupProfile) -> ProfileView {
        let running = self.running_info(&p.id);
        // The card describes the backup itself; restores are listed in History
        let last = self.list_runs(Some(&p.id), 20).into_iter().find(|r| r.kind == "backup");
        let last_success_at = self.db.lock().ok().and_then(|c| {
            c.query_row(
                "SELECT MAX(COALESCE(finished_at, started_at)) FROM backup_runs WHERE profile_id = ?1 AND kind = 'backup' AND status IN ('ok', 'warning', 'nothing')",
                params![p.id],
                |r| r.get::<_, Option<i64>>(0),
            )
            .ok()
            .flatten()
        });
        let next_run = if p.enabled { next_due(&p) } else { None };
        let has_source_password = p.source_password.as_deref().is_some_and(|x| !x.is_empty());
        let has_dest_password = p.dest_password.as_deref().is_some_and(|x| !x.is_empty());
        let has_git_passphrase = p.git_passphrase.as_deref().is_some_and(|x| !x.is_empty());
        ProfileView { profile: p, has_source_password, has_dest_password, has_git_passphrase, running, next_run, last, last_success_at }
    }

    // ---------------- Running ----------------

    /// How many backups are running right now (#188)
    pub fn running_count(&self) -> usize {
        self.running.lock().map(|m| m.len()).unwrap_or(0)
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.running.lock().map(|m| m.contains_key(id)).unwrap_or(false)
    }

    pub fn running_info(&self, id: &str) -> Option<RunningInfo> {
        let map = self.running.lock().ok()?;
        let r = map.get(id)?;
        let progress = r.progress.lock().map(|p| p.clone()).unwrap_or_default();
        Some(RunningInfo { run_id: r.run_id.clone(), kind: r.kind.clone(), started_at: r.started_at, progress })
    }

    /// Asks a running backup or restore to stop; a long rclone step is interrupted at once
    pub fn stop(&self, id: &str) -> bool {
        match self.running.lock().ok().and_then(|m| m.get(id).map(|r| r.cancel.clone())) {
            Some(c) => {
                c.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    /// Claims the right to run; fails when this backup is already running
    fn claim(&self, id: &str, kind: &str) -> Result<(String, Arc<Mutex<Progress>>, Arc<AtomicBool>), String> {
        let mut map = self.running.lock().map_err(|e| e.to_string())?;
        if let Some(r) = map.get(id) {
            return Err(if r.kind == "restore" { "A restore is running for this backup".into() } else { "This backup is already running".into() });
        }
        let run_id = Uuid::new_v4().to_string();
        let progress = Arc::new(Mutex::new(Progress { phase: "checking".into(), ..Default::default() }));
        let cancel = Arc::new(AtomicBool::new(false));
        map.insert(id.to_string(), Running { run_id: run_id.clone(), kind: kind.to_string(), started_at: Utc::now().timestamp(), progress: progress.clone(), cancel: cancel.clone() });
        Ok((run_id, progress, cancel))
    }

    fn release(&self, id: &str) {
        if let Ok(mut map) = self.running.lock() {
            map.remove(id);
        }
    }

    /// Starts a backup in the background; returns the run id
    pub fn start_backup(&self, id: &str, trigger: &str, tasks: Arc<TaskManager>) -> Result<String, String> {
        let p = self.get_profile(id).ok_or("Backup not found")?;
        let spec = spec_for(&self.with_fleet_login(&p), &self.sftp)?;
        let (run_id, progress, cancel) = self.claim(id, "backup")?;
        let started_at = Utc::now().timestamp();
        if let Err(e) = self.insert_run(&run_id, &p, "backup", trigger, started_at) {
            self.release(id);
            return Err(e);
        }
        if let Ok(conn) = self.db.lock() {
            let _ = conn.execute("UPDATE backup_profiles SET last_started = ?1 WHERE id = ?2", params![started_at, p.id]);
        }
        info!("Backup '{}' started ({})", p.name, trigger);
        let mgr = self.clone();
        let rid = run_id.clone();
        tokio::spawn(async move {
            let p2 = p.clone();
            let mgr2 = mgr.clone();
            let rid2 = rid.clone();
            let p3 = p.clone();
            let record = tokio::task::spawn_blocking(move || {
                let rec = mgr2.run_backup(&p2, spec, &rid2, progress, cancel, tasks);
                // What the backup wrote into a local folder belongs to the backup's owner (#208).
                hand_to_owner(&p3, &[p3.dest_dir.clone()]);
                rec
            }).await;
            mgr.release(&p.id);
            match record {
                Ok(rec) => mgr.notify(&p, &rec).await,
                Err(e) => error!("Backup '{}' crashed: {e}", p.name),
            }
        });
        Ok(run_id)
    }

    fn run_backup(&self, p: &BackupProfile, mut spec: JobSpec, run_id: &str, progress: Arc<Mutex<Progress>>, cancel: Arc<AtomicBool>, tasks: Arc<TaskManager>) -> RunRecord {
        let clock = Instant::now();
        let mut rec = self.get_run(run_id).unwrap_or_else(|| blank_run(run_id, p, "backup", "manual"));
        let state = (spec.mode == Mode::TwoWay).then(|| self.load_state(&p.id));
        let mut log = LogWriter::new(self.db.clone(), run_id);

        if spec.mode == Mode::Git {
            let ready = super::git_repo::ensure_repo(std::path::Path::new(&p.dest_dir)).and_then(|_| {
                // The key for encrypted files, made on the first run that needs one
                if p.git_passphrase.as_deref().is_some_and(|x| !x.is_empty()) {
                    let raw = store_for(&p.dest_dir, None, None, &self.sftp)?;
                    spec.dest = collection_view(p, raw, collection_cipher(p, true)?, true);
                }
                Ok(())
            });
            if let Err(e) = ready {
                rec.status = "failed".into();
                rec.message = Some(e);
                return self.finish_run(rec, clock, &mut log, p);
            }
        }

        spec.source.watch_cancel(cancel.clone());
        spec.dest.watch_cancel(cancel.clone());
        let plan = match engine::plan(&spec, state.as_ref(), &cancel) {
            Ok(plan) => plan,
            Err(e) => {
                rec.status = if cancel.load(Ordering::Relaxed) { "cancelled".into() } else { "failed".into() };
                rec.message = Some(if rec.status == "cancelled" { "Stopped".into() } else { e });
                return self.finish_run(rec, clock, &mut log, p);
            }
        };
        for w in plan.warnings.iter() {
            log.warning(w);
        }
        rec.warnings = plan.warnings.len() as u64;

        if plan.items.is_empty() {
            rec.status = "nothing".into();
            rec.message = Some(format!("Already up to date ({} files checked)", plan.summary.source_files));
            if spec.mode == Mode::Git {
                self.git_save(p, &mut rec, &mut log);
            }
            if let Some(s) = engine::execute(&spec, &plan, state.as_ref(), &|_| {}, &mut |e| log.push(e), &cancel).ok().and_then(|o| o.new_state) {
                self.save_state(&p.id, &s);
            }
            return self.finish_run(rec, clock, &mut log, p);
        }

        let task_id = tasks.sync_create_task(&format!("Backup: {}", p.name), "backup", &spec.source.label(), &spec.dest.label(), plan.summary.bytes);
        if let Some(owner) = &p.owner {
            tasks.set_owner(&task_id, owner);
        }
        let _stop_watch = TaskStopWatch::start(tasks.clone(), task_id.clone(), cancel.clone());
        let speed_clock = Instant::now();
        let report = |pr: Progress| {
            if tasks.sync_is_cancelled(&task_id) {
                cancel.store(true, Ordering::Relaxed);
            }
            let secs = speed_clock.elapsed().as_secs_f64().max(0.001);
            tasks.sync_update_stream_progress(&task_id, pr.current.as_deref(), 0, 0, pr.files_done, pr.files_total.max(1), pr.bytes_done, (pr.bytes_done as f64 / secs) as u64);
            if let Ok(mut g) = progress.lock() {
                *g = pr;
            }
        };
        if p.transfer == "rsync" && spec.mode != Mode::TwoWay {
            let job = super::rsync::RsyncJob {
                source_dir: &p.source_dir,
                dest_dir: &p.dest_dir,
                dest_password: p.dest_password.as_deref(),
                mode: spec.mode,
                never_remove: spec.never_remove,
                exclusions: p.exclusions.as_deref().unwrap_or(""),
                versions_dir: &spec.versions_dir,
                expected_files: plan.items.len() as u64,
                expected_bytes: plan.summary.bytes,
            };
            match super::rsync::run(&job, &report, &mut |e| log.push(e), cancel.clone()) {
                Ok((counts, warnings)) => {
                    for w in &warnings {
                        log.warning(w);
                    }
                    rec.warnings += warnings.len() as u64;
                    rec.counts = counts;
                    if spec.mode == Mode::Versions && spec.retention_days > 0 {
                        engine::prune_versions(spec.dest.as_ref(), &spec.versions_dir, spec.retention_days, &mut |e| log.push(e));
                    }
                    rec.status = if rec.counts.failed > 0 || rec.warnings > 0 { "warning".into() } else { "ok".into() };
                    rec.message = Some(format!("{} (with rsync)", summary_line(&rec, false)));
                    tasks.sync_complete_task(&task_id);
                }
                Err(e) if e == "Cancelled" => {
                    rec.status = "cancelled".into();
                    rec.message = Some("Stopped".into());
                    tasks.sync_fail_task(&task_id, "Stopped");
                }
                Err(e) => {
                    rec.status = "failed".into();
                    rec.message = Some(format!("rsync: {e}"));
                    tasks.sync_fail_task(&task_id, &e);
                }
            }
            return self.finish_run(rec, clock, &mut log, p);
        }
        match engine::execute(&spec, &plan, state.as_ref(), &report, &mut |e| log.push(e), &cancel) {
            Ok(outcome) => {
                rec.counts = outcome.counts;
                if let Some(s) = outcome.new_state {
                    self.save_state(&p.id, &s);
                }
                rec.status = if outcome.cancelled {
                    "cancelled".into()
                } else if rec.counts.failed > 0 || rec.warnings > 0 {
                    "warning".into()
                } else {
                    "ok".into()
                };
                rec.message = Some(summary_line(&rec, outcome.cancelled));
                if spec.mode == Mode::Git && !outcome.cancelled {
                    self.git_save(p, &mut rec, &mut log);
                }
                if outcome.cancelled {
                    tasks.sync_fail_task(&task_id, "Stopped");
                } else {
                    tasks.sync_complete_task(&task_id);
                }
            }
            Err(e) => {
                rec.status = "failed".into();
                rec.message = Some(e.clone());
                tasks.sync_fail_task(&task_id, &e);
            }
        }
        self.finish_run(rec, clock, &mut log, p)
    }

    fn finish_run(&self, mut rec: RunRecord, clock: Instant, log: &mut LogWriter, p: &BackupProfile) -> RunRecord {
        log.close();
        rec.finished_at = Some(Utc::now().timestamp());
        rec.duration_ms = clock.elapsed().as_millis() as u64;
        if let Ok(conn) = self.db.lock() {
            let c = &rec.counts;
            let _ = conn.execute(
                "UPDATE backup_runs SET finished_at = ?2, status = ?3, copied = ?4, updated = ?5, removed = ?6, versions_kept = ?7, failed = ?8, bytes = ?9, warnings = ?10, duration_ms = ?11, message = ?12 WHERE id = ?1",
                params![rec.id, rec.finished_at, rec.status, c.copied as i64, c.updated as i64, c.removed as i64, c.versions_kept as i64, c.failed as i64, c.bytes as i64, rec.warnings as i64, rec.duration_ms as i64, rec.message],
            );
            if rec.kind == "backup" {
                let _ = conn.execute(
                    "UPDATE backup_profiles SET last_run = ?1, last_status = ?2, last_result = ?3 WHERE id = ?4",
                    params![rec.started_at, rec.status, rec.message, p.id],
                );
            }
        }
        match rec.status.as_str() {
            "failed" => warn!("{} '{}' failed: {}", rec.kind, p.name, rec.message.as_deref().unwrap_or("")),
            _ => info!("{} '{}': {}", rec.kind, p.name, rec.message.as_deref().unwrap_or(&rec.status)),
        }
        rec
    }

    /// Git collections: writes the manifest, saves a version, and pushes when asked
    fn git_save(&self, p: &BackupProfile, rec: &mut RunRecord, log: &mut LogWriter) {
        let repo = std::path::Path::new(&p.dest_dir);
        let home = dirs::home_dir().map(|h| h.to_string_lossy().to_string());
        let items: Vec<(String, String)> = p.all_sources().iter().map(|s| (s.clone(), super::store::mirror_name(s, home.as_deref()))).collect();
        let result = (|| -> Result<Option<String>, String> {
            super::git_repo::write_manifest(repo, &p.name, &items)?;
            if let Some(mut kf) = super::crypt::KeyFile::read(repo)? {
                let list = encrypt_list(p);
                if kf.patterns != list {
                    kf.patterns = list;
                    kf.write(repo)?;
                }
            }
            super::git_repo::set_remote(repo, p.git_remote.as_deref())?;
            let what = rec.message.clone().unwrap_or_default();
            super::git_repo::commit(repo, &format!("{} (saved by Brum)", if rec.status == "nothing" { "Collection settings".to_string() } else { what }), p.owner.as_deref().unwrap_or("brum"))
        })();
        let mut extra = Vec::new();
        match result {
            Ok(Some(id)) => {
                extra.push(format!("saved as version {id}"));
                if rec.status == "nothing" {
                    rec.status = "ok".into();
                }
                log.push(LogEntry { path: String::new(), action: "version".into(), size: 0, ok: true, detail: Some(format!("Saved as version {id}")) });
                if p.git_push && p.git_remote.as_deref().is_some_and(|r| !r.trim().is_empty()) {
                    match super::git_repo::push(repo) {
                        Ok(msg) => {
                            extra.push("pushed".into());
                            log.push(LogEntry { path: String::new(), action: "push".into(), size: 0, ok: true, detail: Some(msg) });
                        }
                        Err(e) => {
                            rec.status = "warning".into();
                            extra.push("push failed".into());
                            log.push(LogEntry { path: String::new(), action: "push".into(), size: 0, ok: false, detail: Some(e) });
                        }
                    }
                }
            }
            Ok(None) => {}
            Err(e) => {
                rec.status = "failed".into();
                extra.push(format!("could not save a version: {e}"));
                log.push(LogEntry { path: String::new(), action: "version".into(), size: 0, ok: false, detail: Some(e) });
            }
        }
        if !extra.is_empty() {
            rec.message = Some(format!("{} · {}", rec.message.clone().unwrap_or_default(), extra.join(" · ")));
        }
    }

    /// Pushes a git collection's saved versions to its remote, in the background; logged like a run
    pub fn start_push(&self, id: &str) -> Result<String, String> {
        let p = self.get_profile(id).ok_or("Backup not found")?;
        if p.mode() != Mode::Git {
            return Err("Only git collections can be pushed".into());
        }
        if p.git_remote.as_deref().map(str::trim).unwrap_or("").is_empty() {
            return Err("Set a remote for this collection first (Edit → Remote)".into());
        }
        let (run_id, _progress, _cancel) = self.claim(id, "push")?;
        let started_at = Utc::now().timestamp();
        if let Err(e) = self.insert_run(&run_id, &p, "push", "manual", started_at) {
            self.release(id);
            return Err(e);
        }
        let mgr = self.clone();
        let rid = run_id.clone();
        tokio::spawn(async move {
            let mgr2 = mgr.clone();
            let p2 = p.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let clock = Instant::now();
                let mut rec = mgr2.get_run(&rid).unwrap_or_else(|| blank_run(&rid, &p2, "push", "manual"));
                let mut log = LogWriter::new(mgr2.db.clone(), &rid);
                let repo = std::path::Path::new(&p2.dest_dir);
                let res = super::git_repo::set_remote(repo, p2.git_remote.as_deref()).and_then(|_| super::git_repo::push(repo));
                match res {
                    Ok(msg) => {
                        rec.status = "ok".into();
                        log.push(LogEntry { path: String::new(), action: "push".into(), size: 0, ok: true, detail: Some(msg.clone()) });
                        rec.message = Some(msg);
                    }
                    Err(e) => {
                        rec.status = "failed".into();
                        log.push(LogEntry { path: String::new(), action: "push".into(), size: 0, ok: false, detail: Some(e.clone()) });
                        rec.message = Some(format!("Push failed: {e}"));
                    }
                }
                mgr2.finish_run(rec, clock, &mut log, &p2)
            })
            .await;
            mgr.release(&p.id);
        });
        Ok(run_id)
    }

    async fn notify(&self, p: &BackupProfile, rec: &RunRecord) {
        let Some(url) = p.webhook_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) else { return };
        if rec.status == "nothing" {
            return;
        }
        let payload = serde_json::json!({
            "event": if rec.status == "failed" { "backup_failed" } else { "backup_completed" },
            "kind": rec.kind,
            "profile_id": p.id,
            "profile_name": p.name,
            "status": rec.status,
            "message": rec.message,
            "files_copied": rec.counts.copied,
            "files_updated": rec.counts.updated,
            "files_removed": rec.counts.removed,
            "files_failed": rec.counts.failed,
            "bytes": rec.counts.bytes,
            "duration_ms": rec.duration_ms,
            "timestamp": rec.finished_at,
        });
        let _ = reqwest::Client::new().post(url).json(&payload).timeout(Duration::from_secs(5)).send().await;
    }

    // ---------------- Preview ----------------

    /// What a backup would do now, without changing anything
    pub fn preview(&self, p: &BackupProfile) -> Result<PreviewResult, String> {
        check_paths(p)?;
        let spec = spec_for(&self.with_fleet_login(p), &self.sftp)?;
        let state = if spec.mode == Mode::TwoWay {
            self.get_profile(&p.id)
                .filter(|old| same_path(&old.source_dir, &p.source_dir) && same_path(&old.dest_dir, &p.dest_dir) && old.mode() == Mode::TwoWay)
                .map(|_| self.load_state(&p.id))
        } else {
            None
        };
        let mut plan = engine::plan(&spec, state.as_ref(), &AtomicBool::new(false))?;
        let mut sensitive = Vec::new();
        if spec.mode == Mode::Git {
            // Things to know before they go into a repository that may be pushed
            let pushed = p.git_remote.as_deref().is_some_and(|r| !r.trim().is_empty());
            let encrypt = Exclusions::parse(p.git_encrypt.as_deref().unwrap_or(""));
            let mut notes = Vec::new();
            for (rel, m) in &plan.source_files {
                if super::git_repo::looks_sensitive(rel) && !super::crypt::wants(&encrypt, rel) {
                    sensitive.push(rel.clone());
                    if pushed {
                        notes.push(format!("Looks like a password or key, and this collection is pushed to a remote: {rel}"));
                    }
                }
                if m.size > 50 * 1024 * 1024 {
                    notes.push(format!("Very large file ({}), every changed version is kept in the repository: {rel}", format_bytes(m.size)));
                }
            }
            notes.append(&mut plan.warnings);
            plan.warnings = notes;
        }
        const MAX_ITEMS: usize = 2000;
        const MAX_WARNINGS: usize = 200;
        Ok(PreviewResult {
            summary: plan.summary,
            total_items: plan.items.len(),
            items: plan.items.into_iter().take(MAX_ITEMS).collect(),
            total_warnings: plan.warnings.len(),
            warnings: plan.warnings.into_iter().take(MAX_WARNINGS).collect(),
            sensitive: sensitive.into_iter().take(MAX_WARNINGS).collect(),
        })
    }

    // ---------------- Two-way memory ----------------

    fn load_state(&self, id: &str) -> Listing {
        let mut out = Listing::new();
        let Ok(conn) = self.db.lock() else { return out };
        let Ok(mut stmt) = conn.prepare("SELECT path, size, mtime FROM backup_state WHERE profile_id = ?1") else { return out };
        if let Ok(rows) = stmt.query_map(params![id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))) {
            for (path, size, mtime) in rows.flatten() {
                out.insert(path, FileMeta { size: size.max(0) as u64, mtime });
            }
        }
        out
    }

    fn save_state(&self, id: &str, state: &Listing) {
        let Ok(mut conn) = self.db.lock() else { return };
        let Ok(tx) = conn.transaction() else { return };
        let _ = tx.execute("DELETE FROM backup_state WHERE profile_id = ?1", params![id]);
        if let Ok(mut stmt) = tx.prepare("INSERT INTO backup_state (profile_id, path, size, mtime) VALUES (?1, ?2, ?3, ?4)") {
            for (path, m) in state {
                let _ = stmt.execute(params![id, path, m.size as i64, m.mtime]);
            }
        }
        let _ = tx.commit();
    }

    fn clear_state(&self, id: &str) {
        if let Ok(conn) = self.db.lock() {
            let _ = conn.execute("DELETE FROM backup_state WHERE profile_id = ?1", params![id]);
        }
    }

    // ---------------- History and logs ----------------

    fn insert_run(&self, run_id: &str, p: &BackupProfile, kind: &str, trigger: &str, started_at: i64) -> Result<(), String> {
        let conn = self.db.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO backup_runs (id, profile_id, profile_name, kind, trigger, started_at, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running')",
            params![run_id, p.id, p.name, kind, trigger, started_at],
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    }

    pub fn get_run(&self, run_id: &str) -> Option<RunRecord> {
        let conn = self.db.lock().ok()?;
        conn.query_row(&format!("SELECT {RUN_COLUMNS} FROM backup_runs WHERE id = ?1"), params![run_id], run_from_row).optional().ok().flatten()
    }

    pub fn list_runs(&self, profile_id: Option<&str>, limit: usize) -> Vec<RunRecord> {
        let Ok(conn) = self.db.lock() else { return Vec::new() };
        let lim = limit.clamp(1, 500) as i64;
        let result = match profile_id {
            Some(pid) => conn
                .prepare(&format!("SELECT {RUN_COLUMNS} FROM backup_runs WHERE profile_id = ?1 ORDER BY started_at DESC LIMIT ?2"))
                .and_then(|mut s| s.query_map(params![pid, lim], run_from_row).map(|r| r.flatten().collect())),
            None => conn
                .prepare(&format!("SELECT {RUN_COLUMNS} FROM backup_runs ORDER BY started_at DESC LIMIT ?1"))
                .and_then(|mut s| s.query_map(params![lim], run_from_row).map(|r| r.flatten().collect())),
        };
        result.unwrap_or_default()
    }

    /// Per-file log lines of a run; `problems_only` keeps failures and warnings
    pub fn run_files(&self, run_id: &str, offset: usize, limit: usize, problems_only: bool) -> (Vec<RunFile>, u64) {
        let Ok(conn) = self.db.lock() else { return (Vec::new(), 0) };
        let filter = if problems_only { " AND (ok = 0 OR action = 'warning')" } else { "" };
        let total: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM backup_run_files WHERE run_id = ?1{filter}"), params![run_id], |r| r.get(0))
            .unwrap_or(0);
        let rows = conn
            .prepare(&format!("SELECT seq, path, action, size, ok, detail FROM backup_run_files WHERE run_id = ?1{filter} ORDER BY seq LIMIT ?2 OFFSET ?3"))
            .and_then(|mut s| {
                s.query_map(params![run_id, limit.clamp(1, 5000) as i64, offset as i64], |r| {
                    Ok(RunFile { seq: r.get(0)?, path: r.get(1)?, action: r.get(2)?, size: r.get::<_, i64>(3)?.max(0) as u64, ok: r.get::<_, i64>(4)? == 1, detail: r.get(5)? })
                })
                .map(|r| r.flatten().collect())
            })
            .unwrap_or_default();
        (rows, total.max(0) as u64)
    }

    /// The whole log of a run as plain text, for downloading
    pub fn run_log_text(&self, run_id: &str) -> Option<String> {
        let rec = self.get_run(run_id)?;
        let when = |t: i64| Local.timestamp_opt(t, 0).single().map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default();
        let mut out = String::new();
        out.push_str(&format!("{} of \"{}\"\n", if rec.kind == "restore" { "Restore" } else { "Backup" }, rec.profile_name));
        out.push_str(&format!("Started:  {} ({})\n", when(rec.started_at), rec.trigger));
        if let Some(f) = rec.finished_at {
            out.push_str(&format!("Finished: {}\n", when(f)));
        }
        out.push_str(&format!("Result:   {}\n", rec.status));
        if let Some(m) = &rec.message {
            out.push_str(&format!("Summary:  {m}\n"));
        }
        out.push('\n');
        let mut offset = 0;
        loop {
            let (rows, _) = self.run_files(run_id, offset, 5000, false);
            if rows.is_empty() {
                break;
            }
            offset += rows.len();
            for r in rows {
                let mark = if r.ok { "    " } else { "FAIL" };
                let detail = r.detail.map(|d| format!("  ({d})")).unwrap_or_default();
                out.push_str(&format!("{mark} {:<12} {}{}\n", action_words(&r.action), r.path, detail));
            }
        }
        Some(out)
    }

    /// Removes run logs older than each backup's log retention
    pub fn prune_logs(&self) {
        let profiles = self.list_profiles();
        let Ok(conn) = self.db.lock() else { return };
        for p in profiles {
            let limit = Utc::now().timestamp() - p.log_retention_days.max(1) as i64 * 86400;
            let _ = conn.execute(
                "DELETE FROM backup_run_files WHERE run_id IN (SELECT id FROM backup_runs WHERE profile_id = ?1 AND started_at < ?2 AND status != 'running')",
                params![p.id, limit],
            );
            let _ = conn.execute("DELETE FROM backup_runs WHERE profile_id = ?1 AND started_at < ?2 AND status != 'running'", params![p.id, limit]);
        }
    }

    // ---------------- Restore ----------------

    /// "Latest" plus every dated folder of old versions
    pub fn restore_points(&self, p: &BackupProfile) -> Result<Vec<RestorePoint>, String> {
        let p = &self.with_fleet_login(p);
        let dest = store_for(&p.dest_dir, p.dest_password.as_deref(), p.dest_endpoint.as_deref(), &self.sftp)?;
        let last_ok = self.view(p.clone()).last_success_at;
        let mut points = vec![RestorePoint { id: "latest".into(), label: "Latest backup".into(), when: last_ok }];
        if p.mode() == Mode::Git {
            for v in super::git_repo::versions(std::path::Path::new(&p.dest_dir), 500) {
                points.push(RestorePoint { label: format!("Version {}: {}", &v.id[..7.min(v.id.len())], v.message.trim_end_matches(" (saved by Brum)")), id: v.id, when: Some(v.time) });
            }
            return Ok(points);
        }
        if let Ok(entries) = dest.list_dir(&p.versions_dir()) {
            let mut dated: Vec<RestorePoint> = entries
                .into_iter()
                .filter(|e| e.is_dir)
                .filter_map(|e| {
                    let when = NaiveDateTime::parse_from_str(&e.name, STAMP_FORMAT).ok()?;
                    let ts = Local.from_local_datetime(&when).single()?.timestamp();
                    Some(RestorePoint { label: format!("Old versions saved {}", when.format("%Y-%m-%d %H:%M")), id: e.name, when: Some(ts) })
                })
                .collect();
            dated.sort_by(|a, b| b.when.cmp(&a.when));
            points.extend(dated);
        }
        Ok(points)
    }

    fn point_base(&self, p: &BackupProfile, point: &str) -> Result<String, String> {
        if point == "latest" || point.is_empty() || p.mode() == Mode::Git {
            return Ok(String::new());
        }
        if NaiveDateTime::parse_from_str(point, STAMP_FORMAT).is_err() {
            return Err("Unknown restore point".into());
        }
        Ok(join_rel(&p.versions_dir(), point))
    }

    /// Where a restore point's files are read from: the backup itself, or a saved git version
    fn point_store(&self, p: &BackupProfile, point: &str) -> Result<Arc<dyn Store>, String> {
        if p.mode() == Mode::Git {
            let cipher = collection_cipher(p, false)?;
            if point != "latest" && !point.is_empty() {
                let version = Arc::new(super::git_repo::GitVersionStore::new(std::path::Path::new(&p.dest_dir), point)?);
                return Ok(collection_view(p, version, cipher, false));
            }
            let raw = store_for(&p.dest_dir, None, None, &self.sftp)?;
            return Ok(collection_view(p, raw, cipher, true));
        }
        store_for(&p.dest_dir, p.dest_password.as_deref(), p.dest_endpoint.as_deref(), &self.sftp)
    }

    /// Things in a backup folder that are Brum's own, never shown or restored
    fn is_internal(p: &BackupProfile, rel: &str) -> bool {
        let versions = p.versions_dir();
        rel.ends_with(PART_SUFFIX)
            || rel == versions
            || rel.starts_with(&format!("{versions}/"))
            || (p.mode() == Mode::Git && super::git_repo::is_own_file(rel))
    }

    /// One folder level inside a restore point
    pub fn browse(&self, p: &BackupProfile, point: &str, path: &str) -> Result<Vec<DirItem>, String> {
        let p = &self.with_fleet_login(p);
        let dest = self.point_store(p, point)?;
        let base = self.point_base(p, point)?;
        let rel = safe_rel(path)?;
        let at_top = base.is_empty() && rel.is_empty();
        let versions = p.versions_dir();
        let items = dest.list_dir(&join_rel(&base, &rel))?;
        Ok(items
            .into_iter()
            .filter(|i| !i.name.ends_with(PART_SUFFIX))
            .filter(|i| !(at_top && (i.name == versions || versions.starts_with(&format!("{}/", i.name)) || Self::is_internal(p, &i.name))))
            .collect())
    }

    /// Default "separate folder" for a restore: next to the original, with the date in its name
    pub fn default_restore_folder(p: &BackupProfile) -> String {
        let src = p.source_dir.trim_end_matches('/');
        let (parent, name) = src.rsplit_once('/').unwrap_or(("", src));
        let stamp = Local::now().format("%Y-%m-%d %H%M");
        // Several folders are restored together, under the backup's name
        let safe_backup_name: String = p.name.chars().map(|c| if c == '/' || c == '\\' { '-' } else { c }).collect();
        let name = if p.is_multi_source() || p.mode() == Mode::Git { safe_backup_name.as_str() } else { name };
        let name = if name.is_empty() { "Backup" } else { name };
        format!("{parent}/{name} (restored {stamp})")
    }

    /// Restores files from a backup into `target_path` (already checked by the caller).
    /// Into the original folder, existing files are only replaced with `confirm_overwrite`.
    pub fn restore(&self, p: &BackupProfile, req: &RestoreRequest, target_path: &str, tasks: Arc<TaskManager>) -> Result<RestorePreview, String> {
        let with_login = self.with_fleet_login(p);
        let p = &with_login;
        let dest = self.point_store(p, &req.point)?;
        // Restoring into the original place of a remote source uses that place's password
        let target_password = same_path(target_path, &p.source_dir).then(|| p.source_password.as_deref()).flatten();
        let target = if (p.is_multi_source() || p.mode() == Mode::Git) && same_path(target_path, &p.source_dir) {
            source_store(p, &self.sftp)?
        } else {
            store_for(target_path, target_password, None, &self.sftp)?
        };
        let base = self.point_base(p, &req.point)?;
        let skip = |rel: &str, _d: bool| rel.ends_with(PART_SUFFIX) || (base.is_empty() && Self::is_internal(p, rel));
        let cancel_none = AtomicBool::new(false);
        let mut warnings = Vec::new();

        // Files to restore, keyed by their path inside the backup
        let mut files = Listing::new();
        if req.items.is_empty() {
            files = dest.list(&base, &skip, &cancel_none, &mut warnings)?;
        } else {
            for item in &req.items {
                let item = safe_rel(item)?;
                if item.is_empty() {
                    files.extend(dest.list(&base, &skip, &cancel_none, &mut warnings)?);
                    continue;
                }
                let full = join_rel(&base, &item);
                if dest.is_dir(&full) {
                    for (rel, m) in dest.list(&full, &|r, d| skip(&join_rel(&item, r), d), &cancel_none, &mut warnings)? {
                        files.insert(join_rel(&item, &rel), m);
                    }
                } else if let Some(m) = dest.stat(&full) {
                    files.insert(item, m);
                }
            }
        }
        if files.is_empty() {
            return Err("Nothing to restore here".into());
        }
        // Files that are already exactly as in the backup need no restoring
        let before = files.len();
        // Git does not keep file times, so for saved versions equal sizes are checked by content
        let git_version = p.mode() == Mode::Git && req.point != "latest" && !req.point.is_empty();
        files.retain(|rel, m| match target.stat(rel) {
            Some(t) if t.same_as(m) => false,
            Some(t) if git_version && t.size == m.size => {
                super::store::checksum(dest.as_ref(), &join_rel(&base, rel)).ok() != super::store::checksum(target.as_ref(), rel).ok()
            }
            _ => true,
        });
        let already_same = (before - files.len()) as u64;
        if files.is_empty() {
            return Err(format!("All {before} files are already exactly as in the backup; nothing to restore"));
        }
        // Where each file lands; files Brum may not write there are skipped, not attempted
        let landing = |rel: &str| target.local_path(rel).map(|lp| lp.to_string_lossy().to_string()).unwrap_or_else(|| join_rel(target_path, rel));
        let mut skipped = Vec::new();
        files.retain(|rel, _| {
            let ok = target.local_path(rel).map(|lp| can_write(&lp)).unwrap_or(true);
            if !ok {
                skipped.push(RestoreItem { path: rel.clone(), to: landing(rel), replaces: false });
            }
            ok
        });
        if files.is_empty() {
            return Err(format!("Brum has no permission to write any of these files ({}, for example {})", plural(skipped.len() as u64, "file", "files"), skipped[0].to));
        }
        let mut overwrites = 0u64;
        let mut items = Vec::new();
        for rel in files.keys() {
            let replaces = target.stat(rel).is_some();
            overwrites += replaces as u64;
            if items.len() < PREVIEW_ITEMS {
                items.push(RestoreItem { path: rel.clone(), to: landing(rel), replaces });
            }
        }
        let mut preview = RestorePreview {
            files: files.len() as u64,
            bytes: files.values().map(|m| m.size).sum(),
            overwrites,
            target_path: target_path.to_string(),
            needs_confirmation: overwrites > 0 && !req.confirm_overwrite,
            run_id: None,
            items: if req.dry_run || overwrites > 0 && !req.confirm_overwrite { items } else { Vec::new() },
            skipped: skipped.clone(),
        };
        if req.dry_run || preview.needs_confirmation {
            return Ok(preview);
        }

        let (run_id, progress, cancel) = self.claim(&p.id, "restore")?;
        let started_at = Utc::now().timestamp();
        if let Err(e) = self.insert_run(&run_id, p, "restore", "manual", started_at) {
            self.release(&p.id);
            return Err(e);
        }
        preview.run_id = Some(run_id.clone());
        let (mgr, p, base, verify) = (self.clone(), p.clone(), base, p.verify_checksum);
        let total_bytes = preview.bytes;
        let target_label = if p.mode() == Mode::Git && same_path(target_path, &p.source_dir) { "their original places".to_string() } else { target_path.to_string() };
        let warn_list = warnings;
        // Where restored files land: the chosen folder, or each source's own folder (#208).
        let mut restored_into = vec![target_path.to_string()];
        if same_path(target_path, &p.source_dir) {
            restored_into.extend(p.all_sources().iter().map(|s| s.to_string()));
        }
        tokio::spawn(async move {
            let mgr2 = mgr.clone();
            let p2 = p.clone();
            let res = tokio::task::spawn_blocking(move || {
                let clock = Instant::now();
                let mut rec = mgr2.get_run(&run_id).unwrap_or_else(|| blank_run(&run_id, &p2, "restore", "manual"));
                let mut log = LogWriter::new(mgr2.db.clone(), &run_id);
                for w in &warn_list {
                    log.warning(w);
                }
                for s in &skipped {
                    log.push(LogEntry { path: s.path.clone(), action: "skip".into(), size: 0, ok: false, detail: Some(format!("No permission to write {}; skipped", s.to)) });
                }
                rec.warnings = (warn_list.len() + skipped.len()) as u64;
                let task_id = tasks.sync_create_task(&format!("Restore: {}", p2.name), "restore", &dest.label(), &target_label, total_bytes);
                if let Some(o) = &p2.owner {
                    tasks.set_owner(&task_id, o);
                }
                let mut pr = Progress { phase: "restoring".into(), files_total: files.len() as u64, bytes_total: total_bytes, ..Default::default() };
                let mut stopped = false;
                dest.watch_cancel(cancel.clone());
                target.watch_cancel(cancel.clone());
                let _stop_watch = TaskStopWatch::start(tasks.clone(), task_id.clone(), cancel.clone());
                if let Err(e) = target.ensure_root() {
                    rec.status = "failed".into();
                    rec.message = Some(e.clone());
                    tasks.sync_fail_task(&task_id, &e);
                    return mgr2.finish_run(rec, clock, &mut log, &p2);
                }
                for (rel, meta) in &files {
                    if cancel.load(Ordering::Relaxed) || tasks.sync_is_cancelled(&task_id) {
                        stopped = true;
                        break;
                    }
                    pr.current = Some(rel.clone());
                    if let Ok(mut g) = progress.lock() {
                        *g = pr.clone();
                    }
                    tasks.sync_update_stream_progress(&task_id, Some(rel), 0, meta.size, pr.files_done, pr.files_total, pr.bytes_done, 0);
                    let existed = target.stat(rel).is_some();
                    match restore_one(dest.as_ref(), &join_rel(&base, rel), target.as_ref(), rel, *meta, verify, &cancel) {
                        Ok(bytes) => {
                            rec.counts.copied += 1;
                            rec.counts.bytes += bytes;
                            log.push(LogEntry { path: rel.clone(), action: "restore".into(), size: meta.size, ok: true, detail: existed.then(|| "replaced the existing file".to_string()) });
                        }
                        Err(e) if e == "Cancelled" => {
                            stopped = true;
                            break;
                        }
                        Err(e) => {
                            rec.counts.failed += 1;
                            log.push(LogEntry { path: rel.clone(), action: "restore".into(), size: meta.size, ok: false, detail: Some(e) });
                        }
                    }
                    pr.files_done += 1;
                    pr.bytes_done += meta.size;
                }
                hand_to_owner(&p2, &restored_into);
                rec.status = if stopped { "cancelled".into() } else if rec.counts.failed > 0 || rec.warnings > 0 { "warning".into() } else { "ok".into() };
                rec.message = Some(format!(
                    "{}{} restored to {}{}{}{}",
                    if stopped { "Stopped: " } else { "" },
                    plural(rec.counts.copied, "file", "files"),
                    target_label,
                    if rec.counts.failed > 0 { format!(", {} failed", rec.counts.failed) } else { String::new() },
                    if skipped.is_empty() { String::new() } else { format!(", {} skipped (no permission)", skipped.len()) },
                    if already_same > 0 { format!(" ({already_same} already up to date)") } else { String::new() }
                ));
                if stopped {
                    tasks.sync_fail_task(&task_id, "Stopped");
                } else {
                    tasks.sync_complete_task(&task_id);
                }
                mgr2.finish_run(rec, clock, &mut log, &p2)
            })
            .await;
            mgr.release(&p.id);
            match res {
                Ok(rec) => mgr.notify(&p, &rec).await,
                Err(e) => error!("Restore for '{}' crashed: {e}", p.name),
            }
        });
        Ok(preview)
    }

    // ---------------- Schedule ----------------

    /// Checks every 15 seconds which backups are due; one run per backup at a time
    pub fn start_scheduler(self: Arc<Self>, task_manager: Arc<TaskManager>) {
        tokio::spawn(async move {
            tracing::debug!("Backup & Sync scheduler started");
            let mut tick = tokio::time::interval(Duration::from_secs(15));
            let mut last_prune = Instant::now() - Duration::from_secs(3600);
            loop {
                tick.tick().await;
                let now = Utc::now().timestamp();
                for p in self.list_profiles() {
                    if p.enabled && !self.is_running(&p.id) && next_due(&p).is_some_and(|due| due <= now) {
                        if let Err(e) = self.start_backup(&p.id, "schedule", task_manager.clone()) {
                            // Record why, once per due time, so a failing schedule is visible in History
                            warn!("Scheduled backup '{}' could not start: {e}", p.name);
                            if let Ok(conn) = self.db.lock() {
                                let _ = conn.execute("UPDATE backup_profiles SET last_started = ?1 WHERE id = ?2", params![now, p.id]);
                            }
                            let run_id = Uuid::new_v4().to_string();
                            if self.insert_run(&run_id, &p, "backup", "schedule", now).is_ok() {
                                let mut rec = blank_run(&run_id, &p, "backup", "schedule");
                                rec.started_at = now;
                                rec.status = "failed".into();
                                rec.message = Some(e);
                                let mut log = LogWriter::new(self.db.clone(), &run_id);
                                self.finish_run(rec, Instant::now(), &mut log, &p);
                            }
                        }
                    }
                }
                if last_prune.elapsed() >= Duration::from_secs(3600) {
                    last_prune = Instant::now();
                    self.prune_logs();
                }
            }
        });
    }
}

/// When a backup should run next (None for manual ones)
pub fn next_due(p: &BackupProfile) -> Option<i64> {
    let last = p.last_started.unwrap_or(0);
    match p.schedule_type.as_str() {
        "interval" => Some(if last == 0 { p.created_at } else { last + p.schedule_interval_mins.max(1) as i64 * 60 }),
        "daily" => {
            let t = chrono::NaiveTime::parse_from_str(p.schedule_time.as_deref()?, "%H:%M").ok()?;
            let since = last.max(p.created_at);
            let since_local = Local.timestamp_opt(since, 0).single()?;
            let mut day = since_local.date_naive();
            loop {
                let slot = Local.from_local_datetime(&day.and_time(t)).earliest()?.timestamp();
                if slot > since {
                    return Some(slot);
                }
                day = day.succ_opt()?;
            }
        }
        _ => None,
    }
}

fn blank_run(id: &str, p: &BackupProfile, kind: &str, trigger: &str) -> RunRecord {
    RunRecord {
        id: id.to_string(),
        profile_id: p.id.clone(),
        profile_name: p.name.clone(),
        kind: kind.into(),
        trigger: trigger.into(),
        started_at: Utc::now().timestamp(),
        finished_at: None,
        status: "running".into(),
        counts: RunCounts::default(),
        warnings: 0,
        duration_ms: 0,
        message: None,
    }
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub fn format_bytes(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{b} B") } else { format!("{v:.1} {}", UNITS[u]) }
}

fn summary_line(rec: &RunRecord, stopped: bool) -> String {
    let c = &rec.counts;
    let mut parts = Vec::new();
    if c.copied > 0 {
        parts.push(format!("copied {}", plural(c.copied, "file", "files")));
    }
    if c.updated > 0 {
        parts.push(format!("updated {}", c.updated));
    }
    if c.removed > 0 {
        parts.push(format!("removed {}", c.removed));
    }
    if c.bytes > 0 {
        parts.push(format_bytes(c.bytes));
    }
    if c.failed > 0 {
        parts.push(format!("{} failed", c.failed));
    }
    if rec.warnings > 0 {
        parts.push(plural(rec.warnings, "warning", "warnings"));
    }
    let body = if parts.is_empty() { "nothing changed".to_string() } else { parts.join(", ") };
    let mut s = if stopped { format!("Stopped: {body}") } else { body };
    if let Some(first) = s.get(0..1) {
        s = first.to_uppercase() + &s[1..];
    }
    s
}

fn action_words(a: &str) -> &str {
    match a {
        "copy" => "copied",
        "update" => "updated",
        "remove" => "removed",
        "copy_back" => "copied back",
        "update_back" => "updated back",
        "remove_back" => "removed back",
        "restore" => "restored",
        "prune" => "cleaned up",
        "warning" => "warning",
        other => other,
    }
}

/// Passes Stop from the task panel to a run's Stop flag while the run lasts, also while one
/// long step (a big rclone copy) is under way and no progress is being reported
struct TaskStopWatch(Arc<AtomicBool>);

impl TaskStopWatch {
    fn start(tasks: Arc<TaskManager>, task_id: String, cancel: Arc<AtomicBool>) -> Self {
        let alive = Arc::new(AtomicBool::new(true));
        let still = alive.clone();
        std::thread::spawn(move || {
            while still.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                if tasks.sync_is_cancelled(&task_id) {
                    cancel.store(true, Ordering::Relaxed);
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
        Self(alive)
    }
}

impl Drop for TaskStopWatch {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

fn restore_one(from: &dyn Store, from_rel: &str, to: &dyn Store, to_rel: &str, meta: FileMeta, verify: bool, cancel: &AtomicBool) -> Result<u64, String> {
    let (part, bytes) = engine::copy_to_part(from, from_rel, to, to_rel, meta, verify, &mut |_| !cancel.load(Ordering::Relaxed))?;
    to.rename(&part, to_rel).map_err(|e| {
        let _ = to.remove_file(&part);
        e
    })?;
    // Decrypted secrets are readable by their owner only
    #[cfg(unix)]
    if from.is_encrypted(from_rel) {
        if let Some(lp) = to.local_path(to_rel) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(lp, std::fs::Permissions::from_mode(0o600));
        }
    }
    Ok(bytes)
}

/// Writes per-file log lines to the database in batches
struct LogWriter {
    db: Arc<Mutex<Connection>>,
    run_id: String,
    seq: i64,
    buf: Vec<LogEntry>,
    warnings_logged: usize,
    warnings_hidden: usize,
}

impl LogWriter {
    const MAX_WARNINGS: usize = 1000;

    fn new(db: Arc<Mutex<Connection>>, run_id: &str) -> Self {
        Self { db, run_id: run_id.to_string(), seq: 0, buf: Vec::new(), warnings_logged: 0, warnings_hidden: 0 }
    }

    fn push(&mut self, e: LogEntry) {
        self.buf.push(e);
        if self.buf.len() >= 500 {
            self.flush();
        }
    }

    fn warning(&mut self, text: &str) {
        if self.warnings_logged >= Self::MAX_WARNINGS {
            self.warnings_hidden += 1;
            return;
        }
        self.warnings_logged += 1;
        let (path, detail) = match text.split_once(": ") {
            Some((what, rest)) => (rest.to_string(), what.to_string()),
            None => (String::new(), text.to_string()),
        };
        self.push(LogEntry { path, action: "warning".into(), size: 0, ok: true, detail: Some(detail) });
    }

    /// Writes what is left, with a note about warnings that were too many to list
    fn close(&mut self) {
        if self.warnings_hidden > 0 {
            let more = std::mem::take(&mut self.warnings_hidden);
            self.buf.push(LogEntry { path: String::new(), action: "warning".into(), size: 0, ok: true, detail: Some(format!("{more} more warnings not listed")) });
        }
        self.flush();
    }

    fn flush(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        let Ok(mut conn) = self.db.lock() else { return };
        let Ok(tx) = conn.transaction() else { return };
        if let Ok(mut stmt) = tx.prepare("INSERT INTO backup_run_files (run_id, seq, path, action, size, ok, detail) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)") {
            for e in self.buf.drain(..) {
                self.seq += 1;
                let _ = stmt.execute(params![self.run_id, self.seq, e.path, e.action, e.size as i64, e.ok as i64, e.detail]);
            }
        }
        let _ = tx.commit();
    }
}

impl Drop for LogWriter {
    fn drop(&mut self) {
        self.close();
    }
}

/// Hand files a backup or restore created in local folders to the backup's owner, when
/// Brum runs as root and the owner has their own Linux account (#208). Only inside folders
/// that already belong to that account; see `vfs::ownership`.
fn hand_to_owner(p: &BackupProfile, paths: &[String]) {
    let owner = p.owner.as_deref().and_then(crate::vfs::ownership::for_user);
    if owner.is_none() {
        return;
    }
    for path in paths.iter().filter(|x| !x.trim().is_empty() && !x.contains("://")) {
        let local = crate::vfs::local::LocalFs::resolve_local_path(path.trim());
        crate::vfs::ownership::adopt_with_parents(&local, owner);
        crate::vfs::ownership::adopt(&local, owner);
    }
}
