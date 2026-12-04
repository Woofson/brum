// ==============================================================================
// Brum - Advanced Logging & Diagnostics Engine
// Supports configurable log levels, rolling file rotation, and secure
// headless credential output.
// ==============================================================================

use crate::config::LoggingConfig;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::info;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

static LOGGING_INITIALIZED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Initializes the global tracing subscriber with console output and/or rolling file appenders.
pub fn init_logging(config: &LoggingConfig) -> Option<WorkerGuard> {
    if LOGGING_INITIALIZED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return None;
    }

    // 1. Build EnvFilter from RUST_LOG environment variable or config level
    let target_level = config.level.to_lowercase();
    let filter_directives = match target_level.as_str() {
        "trace" | "strace" => "brum=trace,tower_http=debug",
        "debug" => "brum=debug,tower_http=info",
        "warn" => "brum=warn,tower_http=warn",
        "error" => "brum=error,tower_http=error",
        _ => "brum=info,tower_http=info",
    };

    let (env_filter, active_filter_desc) = match std::env::var("RUST_LOG") {
        Ok(val) if !val.trim().is_empty() => {
            let filter = EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new(filter_directives));
            (filter, format!("RUST_LOG env ('{}')", val.trim()))
        }
        _ => (
            EnvFilter::new(filter_directives),
            format!("config.toml ('{}' -> '{}')", config.level, filter_directives),
        ),
    };

    let (file_layer, guard) = if config.file_enabled {
        let log_dir = config.resolve_log_directory();
        if let Err(e) = fs::create_dir_all(&log_dir) {
            eprintln!("Failed to create log directory '{}': {}", log_dir.display(), e);
            (None, None)
        } else {
            // Housekeeping: clean up old rotated files if max_files is configured
            if config.max_files > 0 {
                cleanup_old_logs(&log_dir, config.max_files);
            }

            let file_appender = match config.rotation.to_lowercase().as_str() {
                "hourly" => tracing_appender::rolling::hourly(&log_dir, "brum.log"),
                "never" => tracing_appender::rolling::never(&log_dir, "brum.log"),
                _ => tracing_appender::rolling::daily(&log_dir, "brum.log"),
            };

            let (non_blocking, worker_guard) = tracing_appender::non_blocking(file_appender);
            let layer = tracing_subscriber::fmt::layer()
                .with_writer(non_blocking)
                .with_ansi(false)
                .with_target(true)
                .with_thread_ids(false);

            (Some(layer), Some(worker_guard))
        }
    } else {
        (None, None)
    };

    // 3. Prepare console layer if console_enabled is true
    let console_layer = if config.console_enabled {
        Some(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stdout)
                .with_ansi(true),
        )
    } else {
        None
    };

    // 4. Register layers with the subscriber registry
    let _ = tracing_subscriber::registry()
        .with(env_filter)
        .with(console_layer)
        .with(file_layer)
        .try_init();

    let _ = active_filter_desc;
    let level = match std::env::var("RUST_LOG") {
        Ok(val) if !val.trim().is_empty() => format!("from RUST_LOG: {}", val.trim()),
        _ => config.level.clone(),
    };
    let summary = if config.file_enabled {
        format!("Logs: {} (level: {})", config.resolve_log_directory().display(), level)
    } else {
        format!("Logs: on screen only (level: {})", level)
    };
    let _ = LOG_SUMMARY.set(summary);

    guard
}

/// Rotates and retains up to `max_files` historical log files in the given directory.
pub fn cleanup_old_logs(log_dir: &Path, max_files: usize) {
    if max_files == 0 {
        return;
    }

    let entries = match fs::read_dir(log_dir) {
        Ok(e) => e,
        Err(_) => return,
    };

    let mut log_files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
                if file_name.starts_with("brum.log") && file_name != "brum.log" {
                    if let Ok(metadata) = entry.metadata() {
                        if let Ok(modified) = metadata.modified() {
                            log_files.push((path, modified));
                        }
                    }
                }
            }
        }
    }

    // Sort oldest first
    log_files.sort_by_key(|(_, time)| *time);

    if log_files.len() > max_files {
        let remove_count = log_files.len() - max_files;
        for (path, _) in log_files.iter().take(remove_count) {
            let _ = fs::remove_file(path);
        }
    }
}

/// Writes initial dynamic administrative credentials to a dedicated credentials discovery file.
/// This allows headless service administrators (Windows Service, Docker, systemd) to discover the
/// one-time generated password without needing interactive terminal access.
/// The first start-up lines: the version, then where the settings and logs are
pub fn log_start(what: &str) {
    info!(
        "{} v{} (build #{}, {}, {})",
        what,
        env!("CARGO_PKG_VERSION"),
        env!("BRUM_BUILD_NUMBER"),
        env!("BRUM_BUILD_COMMIT"),
        env!("BRUM_BUILD_TARGET")
    );
    info!("Settings: {} · {}", crate::config::ConfigManager::settings_location(), log_summary());
}

/// Where to open Brum once it listens (0.0.0.0 is not an address anyone can open)
pub fn log_running(addr: std::net::SocketAddr, https: bool) {
    let port = addr.port();
    let scheme = if https { "https" } else { "http" };
    if addr.ip().is_unspecified() {
        let host = crate::server::system_handlers::get_system_hostname();
        info!("Brum is running: open {scheme}://localhost:{} (from other devices: {scheme}://{}:{})", port, host, port);
    } else if addr.ip().is_loopback() {
        info!("Brum is running: open {scheme}://localhost:{} (this machine only)", port);
    } else {
        info!("Brum is running: open {scheme}://{}", addr);
    }
    if https {
        info!("HTTPS is on: plain http from other devices is sent to https; this machine may still use http://localhost");
    }
}

/// Fleet machines are set up, but nothing lets them sign you in to each other
pub fn log_fleet_hint(config: &crate::config::AppConfig, paired: bool) {
    let needs_secret = config.fleet.nodes.iter().any(|n| n.token.as_deref().unwrap_or("").trim().is_empty());
    if needs_secret && config.server.jwt_secret_source.is_empty() && !paired {
        info!("Fleet: machines can't sign you in to each other without a shared secret. See the Configuration manual, \"Shared Cluster Secret\".");
    }
}

/// Where the logs go and how detailed they are, in one line for the start-up messages
static LOG_SUMMARY: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn log_summary() -> String {
    LOG_SUMMARY.get().cloned().unwrap_or_else(|| "Logs: off".to_string())
}

pub fn write_initial_admin_credentials(
    log_dir: &Path,
    username: &str,
    password: &str,
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(log_dir)?;
    let target = log_dir.join("initial_admin_credentials.txt");

    let now = chrono::Utc::now().to_rfc3339();
    let content = format!(
        "================================================================================\n\
         🛡️  BRUM INITIAL ADMINISTRATIVE CREDENTIALS\n\
        ================================================================================\n\
         Generated : {}\n\
         Username  : {}\n\
         Password  : {}\n\n\
         SECURITY NOTICE:\n\
         - Sign in with it: Brum then asks you to choose a new password.\n\
         - Alternatively, log in with any local Windows / Linux Administrator account.\n\
         - Brum removes this file once the password has been changed.\n\
        ================================================================================\n",
        now, username, password
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&target)?;
        file.write_all(content.as_bytes())?;
    }
    #[cfg(not(unix))]
    {
        use std::io::Write;
        // Lock it to Brum's account before the password goes in
        let mut file = fs::OpenOptions::new().create(true).write(true).truncate(true).open(&target)?;
        crate::win_perms::restrict_file_to_owner(&target).map_err(std::io::Error::other)?;
        file.write_all(content.as_bytes())?;
    }

    Ok(target)
}

/// Folder for the credentials note: beside the database, so each Brum on a machine has its own.
/// `None` for in-memory databases.
pub fn credentials_note_dir(db_path: &str) -> Option<PathBuf> {
    if db_path.is_empty() || db_path == ":memory:" {
        return None;
    }
    let parent = Path::new(db_path).parent().filter(|p| !p.as_os_str().is_empty());
    Some(parent.map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(".")))
}

/// Automatically removes the initial administrative credentials file once the admin
/// has performed their first successful login or updated their password.
pub fn cleanup_initial_admin_credentials(db_path: &str) {
    // Older versions wrote the note into the shared log folder
    let legacy_dir = crate::config::LoggingConfig::default().resolve_log_directory();
    for dir in credentials_note_dir(db_path).into_iter().chain(std::iter::once(legacy_dir)) {
        let target = dir.join("initial_admin_credentials.txt");
        if target.is_file() {
            if let Err(e) = fs::remove_file(&target) {
                tracing::warn!("Failed to remove initial admin credentials file: {}", e);
            } else {
                tracing::info!("Initial administrative credentials file cleaned up successfully.");
            }
        }
    }
}
