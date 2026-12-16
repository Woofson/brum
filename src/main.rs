pub mod auth;
pub mod config;
pub mod instance;
pub mod logging;
pub mod plugins;
pub mod secrets;
pub mod server;
pub mod tools;
pub mod vfs;
pub mod win_perms;
pub mod tray;

#[cfg(target_os = "windows")]
mod windows_service_runner;

use auth::AuthManager;
use config::ConfigManager;
use server::{create_router, AppState};
use std::sync::Arc;
use tracing::info;

async fn probe_running_brum_server(host: &str, port: u16) -> bool {
    let probe_host = if host == "0.0.0.0" { "127.0.0.1" } else { host };
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(250))
        .build()
    {
        Ok(c) => c,
        Err(_) => return false,
    };

    let status_url = format!("http://{}:{}/api/system/status", probe_host, port);
    if let Ok(resp) = client.get(&status_url).send().await {
        if resp.status().is_success() {
            return true;
        }
    }

    let config_url = format!("http://{}:{}/api/config", probe_host, port);
    if let Ok(resp) = client.get(&config_url).send().await {
        if resp.status().is_success() {
            return true;
        }
    }

    false
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    brum::setup_linux_desktop_env();

    let mut config = ConfigManager::load_all();
    let _log_guard = crate::logging::init_logging(&config.logging);

    println!(r#"
▄▄▄▄· ▄▄▄  ▄• ▄▌• ▌ ▄ ·. 
▐█ ▀█▪▀▄ █·█▪██▌·██ ▐███▪
▐█▀▀█▄▐▀▀▄ █▌▐█▌▐█ ▌▐▌▐█·
██▄▪▐█▐█•█▌▐█▄█▌██ ██▌▐█▌
·▀▀▀▀ .▀  ▀ ▀▀▀ ▀▀  █▪▀▀▀
         by Woofson
"#);

    // Parse CLI Arguments
    let args: Vec<String> = std::env::args().collect();
    let mut is_server_mode = false;
    let mut auto_open = false;
    let mut minimized = false;
    let mut connect_url: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--connect" | "-c" => {
                if i + 1 < args.len() && !args[i + 1].starts_with('-') {
                    let mut target = args[i + 1].clone();
                    if target.chars().all(|c| c.is_ascii_digit()) {
                        target = format!("http://127.0.0.1:{}", target);
                    } else if !target.starts_with("http://") && !target.starts_with("https://") {
                        target = format!("http://{}", target);
                    }
                    connect_url = Some(target);
                    i += 1;
                } else {
                    connect_url = Some(format!("http://127.0.0.1:{}", config.server.port));
                }
            }
            "--windows-service" | "--service" => {
                #[cfg(target_os = "windows")]
                {
                    windows_service_runner::run_as_service()?;
                    return Ok(());
                }
                #[cfg(not(target_os = "windows"))]
                {
                    eprintln!("Windows Service mode is only supported on Windows.");
                    return Ok(());
                }
            }
            "--server" | "--headless" => {
                is_server_mode = true;
                config.server.standalone = false;
            }
            "--standalone" | "-s" => {
                config.server.standalone = true;
                config.server.enable_auth = false;
                if config.server.host == "0.0.0.0" {
                    config.server.host = "127.0.0.1".to_string();
                }
                auto_open = true;
            }
            "--no-auth" => {
                config.server.enable_auth = false;
            }
            "--open" | "-o" => {
                auto_open = true;
            }
            "--port" | "-p" => {
                if i + 1 < args.len() {
                    if let Ok(p) = args[i + 1].parse::<u16>() {
                        config.server.port = p;
                    }
                    i += 1;
                }
            }
            "--host" => {
                if i + 1 < args.len() {
                    config.server.host = args[i + 1].clone();
                    i += 1;
                }
            }
            "service" => {
                if i + 1 < args.len() {
                    let subcmd = args[i + 1].clone();
                    if subcmd == "run" {
                        #[cfg(target_os = "windows")]
                        {
                            windows_service_runner::run_as_service()?;
                            return Ok(());
                        }
                        #[cfg(not(target_os = "windows"))]
                        {
                            is_server_mode = true;
                            config.server.standalone = false;
                        }
                    } else {
                        handle_service_command(&subcmd)?;
                        return Ok(());
                    }
                } else {
                    eprintln!("Usage: brum service [install|uninstall|start|stop|restart|status|run]");
                    return Ok(());
                }
            }
            "join" => {
                // brum join <main Brum address> <code> [--name NAME]
                let rest: Vec<String> = args[i + 1..].to_vec();
                let mut name: Option<String> = None;
                let mut for_user = false;
                let mut positional = Vec::new();
                let mut k = 0;
                while k < rest.len() {
                    if rest[k] == "--user" {
                        for_user = true;
                        k += 1;
                        continue;
                    }
                    if rest[k] == "--name" && k + 1 < rest.len() {
                        name = Some(rest[k + 1].clone());
                        k += 2;
                        continue;
                    }
                    positional.push(rest[k].clone());
                    k += 1;
                }
                // --user only matters on Linux, where the system service needs sudo
                #[cfg(windows)]
                let _ = for_user;
                if positional.len() < 2 {
                    eprintln!("Usage: brum join <main Brum address> <pairing code> [--name NAME] [--user]");
                    eprintln!("Make the code on the main Brum: Fleet manager -> Add machine.");
                    return Ok(());
                }
                if !config.server.jwt_secret_source.is_empty() {
                    eprintln!("This machine already uses a shared secret ({}).", config.server.jwt_secret_source);
                    eprintln!("Remove it to join with a code, or give it the Fleet's secret instead.");
                    return Ok(());
                }
                #[cfg(not(windows))]
                {
                    // SAFETY: geteuid has no preconditions and cannot fail
                    let is_root = unsafe { libc::geteuid() } == 0;
                    // A database named by full path (config file or BRUM_DATABASE_PATH) was chosen on purpose
                    let chosen_db = std::path::Path::new(&config.server.database_path).is_absolute();
                    if !is_root && config::system_service_installed() && !for_user && !chosen_db {
                        let name_arg = name.as_deref().map(|n| format!(" --name \"{n}\"")).unwrap_or_default();
                        eprintln!("The Brum service is installed on this machine. Joining a Fleet changes the service's data, which needs administrator rights.");
                        eprintln!("Run it again with sudo:");
                        eprintln!("    sudo brum join {} {}{}", positional[0], positional[1], name_arg);
                        eprintln!("Then restart the service: sudo systemctl restart brum");
                        eprintln!("To join the Brum you run yourself instead (not the service), add --user.");
                        return Ok(());
                    }
                    if !is_root {
                        println!("Joining with the data of the Brum you run yourself (not the system service):");
                        println!("    {}", config.server.database_path);
                        println!();
                    }
                }
                if cfg!(windows) && !win_perms::is_elevated() {
                    println!("Not running as administrator, so this joins with the data of your own desktop mode:");
                    println!("    {}", config.server.database_path);
                    println!("For the Windows service, run it from a terminal opened as administrator.");
                    println!();
                }
                let auth = AuthManager::new(
                    &config.server.database_path,
                    &config.server.jwt_secret,
                    config.server.session_duration_hours,
                    &config.auth.mode,
                    &config.auth.pam_service,
                    &config.auth.default_admin_user,
                    &config.auth.default_admin_pass,
                )?;
                tools::pairing::init(auth.db_path());
                tools::fleet_tls::init(auth.db_path());
                let my_name = name.unwrap_or_else(|| {
                    if !config.server.server_name.trim().is_empty() { config.server.server_name.clone() } else { server::system_handlers::get_system_hostname() }
                });
                let (main_url, code, db) = (positional[0].clone(), positional[1].clone(), auth.db_path().to_string());
                // When this Brum serves https, the main Brum learns its certificate while pairing
                let own_certificate = server::tls::configured_fingerprint(&config);
                let urls = tools::pairing::own_addresses(config.server.port, &main_url, own_certificate.is_some());
                println!("Joining the Fleet of {} as '{}', reachable at {}", main_url, my_name, urls.join(", "));
                let result = tokio::task::spawn_blocking(move || tools::pairing::join(&main_url, &code, &my_name, urls, &db, own_certificate)).await?;
                match result {
                    Ok(main) => {
                        println!("Joined the Fleet of {}. Both machines now list each other.", main);
                        if instance::is_loopback_host(&config.server.host) {
                            println!("Note: Brum here can only be opened on this machine. So the others can reach it, open Admin Settings -> Server Settings and set 'Can be opened from' to 'Every network this machine is on' (or host = \"0.0.0.0\" in config.toml).");
                        }
                        if cfg!(windows) {
                            println!("Restart Brum on this machine to finish: restart the Brum service (tray icon -> Restart service).");
                        } else {
                            println!("Restart Brum on this machine to finish, for example: sudo systemctl restart brum");
                        }
                        println!("People need an account with the same name on this machine to sign in here.");
                        println!("Keep in mind: whoever is admin on {} is now admin here too, and this machine holds the Fleet key. To leave the Fleet, an admin on {} removes this machine with 'Remove and lock out'.", main, main);
                    }
                    Err(e) => eprintln!("Could not join: {}", e),
                }
                return Ok(());
            }
            "reset-admin-password" => {
                if cfg!(windows) && !win_perms::is_elevated() {
                    println!("Not running as administrator, so this uses the database at:");
                    println!("    {}", config.server.database_path);
                    println!("For the Windows service of an all-users install, run it from a terminal opened as administrator.");
                    println!();
                }
                let auth = AuthManager::new(
                    &config.server.database_path,
                    &config.server.jwt_secret,
                    config.server.session_duration_hours,
                    &config.auth.mode,
                    &config.auth.pam_service,
                    &config.auth.default_admin_user,
                    &config.auth.default_admin_pass,
                )?;
                match auth.reset_admin_password(&config.auth.default_admin_user) {
                    Ok(pass) => {
                        println!("Database : {}", config.server.database_path);
                        println!("Username : {}", config.auth.default_admin_user);
                        println!("Password : {}", pass);
                        if let Some(note) = auth::first_login_note_path(&config.server.database_path) {
                            println!("Also saved in: {}", note.display());
                        }
                        println!("Brum asks for a new password at the next sign-in.");
                    }
                    Err(e) => eprintln!("Could not reset the admin password: {}", e),
                }
                return Ok(());
            }
            "shortcut" => {
                if i + 1 < args.len() {
                    let subcmd = args[i + 1].clone();
                    let with_desktop = args.iter().any(|a| a == "--desktop" || a == "-d" || a == "-Desktop");
                    handle_shortcut_command(&subcmd, with_desktop)?;
                    return Ok(());
                } else {
                    eprintln!("Usage: brum shortcut [install [--desktop] | uninstall]");
                    return Ok(());
                }
            }
            "--minimized" | "--tray-only" => {
                // Desktop mode without opening the browser; on Windows with the tray icon
                auto_open = false;
                minimized = true;
                config.server.standalone = true;
            }
            "tray" => {
                tray::run_command(&args[i + 1..]);
                return Ok(());
            }
            "--version" | "-v" => {
                println!(
                    "Brum v{} (build #{} · commit {} · {} · {})",
                    env!("CARGO_PKG_VERSION"),
                    env!("BRUM_BUILD_NUMBER"),
                    env!("BRUM_BUILD_COMMIT"),
                    env!("BRUM_BUILD_TIMESTAMP"),
                    env!("BRUM_BUILD_TARGET")
                );
                return Ok(());
            }
            "--help" | "-h" => {
                println!("Brum v{} (build #{}) - Multi-Pane Web Environment (File Commander/Manager)", env!("CARGO_PKG_VERSION"), env!("BRUM_BUILD_NUMBER"));
                println!();
                println!("USAGE:");
                println!("    brum [OPTIONS]");
                println!("    brum service [COMMAND]");
                println!("    brum shortcut [COMMAND] [--desktop]");
                println!("    brum reset-admin-password   Give the built-in admin a new password (run on the Brum machine)");
                println!("    brum join <address> <code>  Join the Fleet of another Brum with the code it shows (Fleet manager -> Add machine)");
                println!("                                Linux: run with sudo for the system service; --user joins the Brum you run yourself");
                println!("    brum tray [install|uninstall] [--all-users]   Windows tray icon, and starting it at sign-in");
                println!();
                println!("OPTIONS:");
                println!("    -c, --connect <URL>    Connect desktop GUI/browser directly to an existing or remote Brum server");
                println!("    -s, --standalone       Run in standalone desktop mode (auto-authenticates as local user, opens browser/window)");
                println!("    -o, --open             Automatically open Brum in default web browser / webview");
                println!("    -p, --port <PORT>      Override web server port (default: 3140 or config.toml setting)");
                println!("        --host <HOST>      Override web server bind host (default: 0.0.0.0)");
                println!("        --no-auth          Disable login (only on 127.0.0.1, or behind trusted_proxies that handle login)");
                println!("        --windows-service  Internal entry point for Windows Service Control Manager");
                println!("        --minimized        Start desktop mode without opening the browser (with the tray icon on Windows)");
                println!("    -v, --version          Print version information");
                println!("    -h, --help             Print this help message");
                println!();
                println!("SERVICE COMMANDS:");
                println!("    install                Register Brum as Windows NT Service or systemd user service");
                println!("    uninstall              Remove registered background service");
                println!("    start                  Start background service");
                println!("    stop                   Stop running service");
                println!("    restart                Restart background service");
                println!("    status                 Query service running status");
                println!("    run                    Execute service dispatcher directly");
                println!();
                println!("SHORTCUT COMMANDS:");
                println!("    install [--desktop]    Create Start Menu shortcut (and optional Desktop shortcut)");
                println!("    uninstall              Remove created shortcuts");
                return Ok(());
            }
            _ => {}
        }
        i += 1;
    }

    if config.server.standalone {
        config.server.enable_auth = false;
        if config.server.host == "0.0.0.0" {
            config.server.host = "127.0.0.1".to_string();
        }
        if !is_server_mode {
            auto_open = true;
        }
    }

    if let Some(target_url) = connect_url {
        info!("Connecting Brum client directly to server instance: {}", target_url);
        info!("Opening in default web browser: {}", target_url);
        let _ = open::that(&target_url);
        return Ok(());
    }

    if !is_server_mode && (config.server.standalone || auto_open) {
        if let Some(active_inst) = crate::instance::get_active_user_instance() {
            let existing_url = format!("http://127.0.0.1:{}?instance_token={}", active_inst.port, active_inst.instance_token);
            info!("Detected running user Brum instance on {}. Opening web interface...", existing_url);
            let _ = open::that(&existing_url);
            return Ok(());
        } else if probe_running_brum_server(&config.server.host, config.server.port).await {
            let probe_host = if config.server.host == "0.0.0.0" { "127.0.0.1" } else { &config.server.host };
            let existing_url = format!("http://{}:{}", probe_host, config.server.port);
            info!("Detected existing running Brum server on {}. Opening web interface...", existing_url);
            let _ = open::that(&existing_url);
            return Ok(());
        }
    }

    crate::logging::log_start("Brum");

    if let Err(e) = config.check_login_off_is_safe().and_then(|_| config.check_signing_secret()) {
        eprintln!("{}", e);
        tracing::error!("{}", e);
        std::process::exit(1);
    }

    let auth_mgr = AuthManager::new(
        &config.server.database_path,
        &config.server.jwt_secret,
        config.server.session_duration_hours,
        &config.auth.mode,
        &config.auth.pam_service,
        &config.auth.default_admin_user,
        &config.auth.default_admin_pass,
    )?;

    let task_mgr = tools::tasks::TaskManager::new();
    let tag_mgr = tools::tags::TagManager::new(auth_mgr.db())?;
    let vault_mgr = vfs::vault::VaultManager::new();
    if config.activity.enabled {
        tools::activity::init(auth_mgr.db_path(), config.activity.retention_days);
    }
    tools::pairing::init(auth_mgr.db_path());
    tools::fleet_tls::init(auth_mgr.db_path());
    tools::access::init(auth_mgr.db_path());
    crate::logging::log_fleet_hint(&config, tools::pairing::joined_secret(auth_mgr.db_path()).is_some() || !tools::pairing::list().is_empty());
    let backup_mgr = tools::sync::BackupManager::new(auth_mgr.db())?.with_sftp_config(config.storage.sftp.clone());
    let plugin_mgr = plugins::PluginManager::new(
        config.plugins.resolve_system_directory(),
        config.plugins.resolve_user_directory(),
        config.plugins.allow_user_installs,
        config.plugins.default_policy.clone(),
        config.plugins.global_whitelist.clone(),
        config.plugins.global_blacklist.clone(),
    );
    if config.plugins.enabled {
        plugin_mgr.sync_bundled();
    }
    vfs::compressed_image::start_cache_upkeep(&auth_mgr);

    let backup_mgr_arc = Arc::new(backup_mgr);
    let task_mgr_arc = Arc::new(task_mgr);
    crate::tools::tasks::set_global_task_manager(task_mgr_arc.clone());
    backup_mgr_arc.clone().start_scheduler(task_mgr_arc.clone());

    let auth_mgr_arc = Arc::new(auth_mgr);
    {
        // Backups to Fleet machines without a token log in as the backup's owner, like the Fleet proxy
        let auth = auth_mgr_arc.clone();
        backup_mgr_arc.set_login_minter(move |user: &str| auth.get_user_by_username(user).ok().flatten().and_then(|u| auth.generate_login(&u, true).ok()));
    }
    let oidc_mgr = crate::auth::oidc::OidcManager::new(config.auth.oidc.clone(), auth_mgr_arc.clone());

    let bind_host = if config.server.host.is_empty() {
        "127.0.0.1"
    } else {
        &config.server.host
    };

    let instance_info = if config.server.standalone {
        crate::instance::assert_loopback_bind(bind_host)?;
        let token = crate::instance::generate_instance_token();
        let owner = crate::instance::get_current_os_username();
        Some(Arc::new(crate::instance::UserInstanceInfo {
            pid: std::process::id(),
            port: config.server.port,
            owner,
            instance_token: token,
            started_at: chrono::Utc::now().to_rfc3339(),
        }))
    } else {
        None
    };

    crate::vfs::proton::init(&config.server.database_path, &config.proton);
    crate::vfs::rclone::init(&config.server.database_path, &config.rclone, crate::vfs::rclone::wants_own_config());
    let state = AppState {
        config: Arc::new(config.clone()),
        auth: auth_mgr_arc,
        oidc: Arc::new(oidc_mgr),
        tasks: task_mgr_arc,
        tags: Arc::new(tag_mgr),
        vaults: Arc::new(vault_mgr),
        backup: backup_mgr_arc,
        plugins: Arc::new(plugin_mgr),
        rate_limiter: Arc::new(crate::server::RateLimiter::new()),
        instance_info: instance_info.clone(),
    };

    let app = create_router(state);
    // HTTPS (#210): a problem with the certificate stops the start instead of quietly serving http
    let tls = crate::server::tls::prepare(&config).map_err(Box::<dyn std::error::Error + Send + Sync>::from)?;

    let addr_str = format!("{}:{}", bind_host, config.server.port);
    let listener = match tokio::net::TcpListener::bind(&addr_str).await {
        Ok(l) => l,
        Err(e) if config.server.port != 0 && (config.server.standalone || !is_server_mode) => {
            tracing::warn!(
                "Preferred port {} is unavailable ({}), falling back to dynamic port",
                config.server.port,
                e
            );
            tokio::net::TcpListener::bind(format!("{}:0", bind_host)).await?
        }
        Err(e) => return Err(Box::<dyn std::error::Error + Send + Sync>::from(e)),
    };
    let bound_addr = listener.local_addr()?;
    let bound_port = bound_addr.port();
    config.server.port = bound_port;

    crate::logging::log_running(bound_addr, tls.is_some());
    if config.server.standalone {
        info!("Desktop mode: you are signed in as '{}' automatically", crate::instance::get_current_os_username());
    } else if !config.server.enable_auth {
        info!("Login is off: everyone who opens Brum works as '{}'", crate::instance::get_current_os_username());
    }

    let open_url = if let Some(ref inst) = instance_info {
        let _ = crate::instance::register_user_instance(bound_port, &inst.instance_token);
        format!("http://127.0.0.1:{}?instance_token={}", bound_port, inst.instance_token)
    } else {
        format!("http://127.0.0.1:{}", bound_port)
    };
    let is_standalone = config.server.standalone;
    let should_launch_browser = !is_server_mode && !minimized && (is_standalone || auto_open);
    if minimized && config.desktop.enable_tray {
        tray::spawn_in_process(open_url.clone());
    }

    if should_launch_browser {
        tokio::spawn(async move {
            if let Err(e) = crate::server::tls::serve(listener, app, tls, std::future::pending()).await {
                tracing::error!("Brum server error: {}", e);
            }
        });

        info!("Opening Brum in browser: {}", open_url);
        let u = open_url.clone();
        tokio::spawn(async move {
            let _ = open::that(&u);
        });

        tokio::signal::ctrl_c().await?;
        crate::instance::unregister_user_instance();
        return Ok(());
    } else {
        let res = crate::server::tls::serve(listener, app, tls, std::future::pending()).await;
        crate::instance::unregister_user_instance();
        if let Err(e) = res {
            return Err(Box::<dyn std::error::Error + Send + Sync>::from(e));
        }
    }

    Ok(())
}

fn handle_service_command(cmd: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "windows")]
    {
        match cmd {
            "install" => {
                println!("Installing Brum Windows Service via sc.exe...");
                let bin_path = format!("\"{}\" --windows-service", exe.display());
                let status = std::process::Command::new("sc.exe")
                    .args(["create", "Brum", "binPath=", &bin_path, "start=", "auto", "DisplayName=", "Brum Web Service"])
                    .status()?;
                if status.success() {
                    let _ = std::process::Command::new("sc.exe")
                        .args(["description", "Brum", "Multi-Pane Web Environment and Fleet Commander Daemon"])
                        .status();
                    let _ = std::process::Command::new("sc.exe")
                        .args(["failure", "Brum", "reset=", "86400", "actions=", "restart/2000/restart/2000/restart/5000"])
                        .status();
                    println!("Successfully registered Brum Windows Service.");
                } else {
                    eprintln!("Failed to register service. Ensure you are running Command Prompt / PowerShell as Administrator.");
                }
            }
            "uninstall" => {
                println!("Removing Brum Windows Service...");
                let _ = std::process::Command::new("sc.exe").args(["stop", "Brum"]).status();
                let status = std::process::Command::new("sc.exe").args(["delete", "Brum"]).status()?;
                if status.success() {
                    println!("Successfully removed Brum Windows Service.");
                }
            }
            "start" => {
                println!("Starting Brum Windows Service...");
                let status = std::process::Command::new("sc.exe").args(["start", "Brum"]).status()?;
                if status.success() {
                    println!("Service start requested.");
                }
            }
            "stop" => {
                println!("Stopping Brum Windows Service...");
                let status = std::process::Command::new("sc.exe").args(["stop", "Brum"]).status()?;
                if status.success() {
                    println!("Service stop requested.");
                }
            }
            "restart" => {
                println!("Restarting Brum Windows Service...");
                let _ = std::process::Command::new("sc.exe").args(["stop", "Brum"]).status();
                std::thread::sleep(std::time::Duration::from_millis(1500));
                let status = std::process::Command::new("sc.exe").args(["start", "Brum"]).status()?;
                if status.success() {
                    println!("Service restarted.");
                }
            }
            "status" => {
                let _ = std::process::Command::new("sc.exe").args(["query", "Brum"]).status();
            }
            _ => eprintln!("Unknown service command: {}. Available: install, uninstall, start, stop, restart, status, run", cmd),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        match cmd {
            "install" => {
                println!("Creating user systemd service ~/.config/systemd/user/brum.service...");
                if let Some(config_dir) = dirs::config_dir() {
                    let systemd_dir = config_dir.join("systemd/user");
                    std::fs::create_dir_all(&systemd_dir)?;
                    let unit_path = systemd_dir.join("brum.service");
                    let content = format!(
                        "[Unit]\nDescription=Brum Web Commander Server\nAfter=network.target\n\n[Service]\nExecStart=\"{}\" --server\nRestart=always\nRestartSec=5\nEnvironmentFile=-%h/.config/brum/brum.env\nNoNewPrivileges=true\n\n[Install]\nWantedBy=default.target\n",
                        exe.display()
                    );
                    std::fs::write(&unit_path, content)?;
                    println!("Created service unit at {}", unit_path.display());
                    println!("To enable: systemctl --user daemon-reload && systemctl --user enable --now brum");
                }
            }
            "uninstall" => {
                if let Some(config_dir) = dirs::config_dir() {
                    let unit_path = config_dir.join("systemd/user/brum.service");
                    let _ = std::process::Command::new("systemctl").args(["--user", "disable", "--now", "brum"]).status();
                    if unit_path.exists() {
                        let _ = std::fs::remove_file(unit_path);
                    }
                    println!("Brum systemd service uninstalled.");
                }
            }
            "start" => {
                let _ = std::process::Command::new("systemctl").args(["--user", "start", "brum"]).status();
            }
            "stop" => {
                let _ = std::process::Command::new("systemctl").args(["--user", "stop", "brum"]).status();
            }
            "restart" => {
                let _ = std::process::Command::new("systemctl").args(["--user", "restart", "brum"]).status();
            }
            "status" => {
                let _ = std::process::Command::new("systemctl").args(["--user", "status", "brum"]).status();
            }
            _ => eprintln!("Unknown service command: {}. Available: install, uninstall, start, stop, restart, status, run", cmd),
        }
    }
    Ok(())
}

fn handle_shortcut_command(action: &str, with_desktop: bool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let exe = std::env::current_exe()?;

    #[cfg(target_os = "windows")]
    {
        let exe_dir = exe.parent().unwrap_or(std::path::Path::new("."));
        match action {
            "install" | "create" => {
                let ico_path = exe_dir.join("brum.ico");
                let ico_arg = if ico_path.exists() {
                    format!("$s.IconLocation = '{}'; ", ico_path.display())
                } else {
                    String::new()
                };

                let ps_script = format!(
                    r#"$w = New-Object -ComObject WScript.Shell;
$p = [System.Environment]::GetFolderPath([System.Environment+SpecialFolder]::Programs);
$d = Join-Path $p 'Brum';
if (-not (Test-Path $d)) {{ New-Item -ItemType Directory -Path $d -Force | Out-Null }};
$s = $w.CreateShortcut((Join-Path $d 'Brum.lnk'));
$s.TargetPath = '{}';
$s.Arguments = '-s';
$s.WorkingDirectory = '{}';
$s.Description = 'Brum - File Commander & Manager (Standalone)';
{}$s.Save();
Write-Host 'Created Start Menu shortcut: ' (Join-Path $d 'Brum.lnk');
if ('{}' -eq 'true') {{
    $desk = [System.Environment]::GetFolderPath([System.Environment+SpecialFolder]::Desktop);
    $ds = $w.CreateShortcut((Join-Path $desk 'Brum.lnk'));
    $ds.TargetPath = '{}';
    $ds.Arguments = '-s';
    $ds.WorkingDirectory = '{}';
    $ds.Description = 'Brum - File Commander & Manager (Standalone)';
    {}$ds.Save();
    Write-Host 'Created Desktop shortcut: ' (Join-Path $desk 'Brum.lnk');
}};"#,
                    exe.display(),
                    exe_dir.display(),
                    ico_arg,
                    if with_desktop { "true" } else { "false" },
                    exe.display(),
                    exe_dir.display(),
                    ico_arg
                );

                let status = std::process::Command::new("powershell.exe")
                    .args(["-NoProfile", "-NonInteractive", "-Command", &ps_script])
                    .status()?;
                if status.success() {
                    println!("Shortcuts created successfully.");
                }
            }
            "uninstall" | "remove" => {
                let ps_script = r#"$p = [System.Environment]::GetFolderPath([System.Environment+SpecialFolder]::Programs);
$d = Join-Path $p 'Brum';
if (Test-Path $d) { Remove-Item -Recurse -Force $d };
$desk = [System.Environment]::GetFolderPath([System.Environment+SpecialFolder]::Desktop);
$deskLink = Join-Path $desk 'Brum.lnk';
if (Test-Path $deskLink) { Remove-Item -Force $deskLink };
Write-Host 'Removed shortcuts.';"#;

                let _ = std::process::Command::new("powershell.exe")
                    .args(["-NoProfile", "-NonInteractive", "-Command", ps_script])
                    .status();
                println!("Shortcuts removed.");
            }
            _ => eprintln!("Unknown shortcut command: {}. Available: install [--desktop], uninstall", action),
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        match action {
            "install" | "create" => {
                if let Some(data_dir) = dirs::data_dir() {
                    let apps_dir = data_dir.join("applications");
                    let _ = std::fs::create_dir_all(&apps_dir)?;
                    let desktop_file = apps_dir.join("brum.desktop");
                    let content = format!(
                        "[Desktop Entry]\nName=Brum\nComment=Multi-Pane Web Environment (File Commander/Manager)\nExec=\"{}\" -s\nTerminal=false\nType=Application\nIcon=brum\nCategories=Utility;FileManager;System;FileTools;\nStartupNotify=true\n",
                        exe.display()
                    );
                    std::fs::write(&desktop_file, &content)?;
                    println!("Created Start Menu / Application shortcut at {}", desktop_file.display());

                    if with_desktop {
                        if let Some(desk_dir) = dirs::desktop_dir() {
                            let desk_file = desk_dir.join("brum.desktop");
                            std::fs::write(&desk_file, &content)?;
                            #[cfg(unix)]
                            {
                                use std::os::unix::fs::PermissionsExt;
                                let _ = std::fs::set_permissions(&desk_file, std::fs::Permissions::from_mode(0o755));
                            }
                            println!("Created Desktop shortcut at {}", desk_file.display());
                        }
                    }
                }
            }
            "uninstall" | "remove" => {
                if let Some(data_dir) = dirs::data_dir() {
                    let desktop_file = data_dir.join("applications/brum.desktop");
                    if desktop_file.exists() {
                        let _ = std::fs::remove_file(desktop_file);
                    }
                }
                if let Some(desk_dir) = dirs::desktop_dir() {
                    let desk_file = desk_dir.join("brum.desktop");
                    if desk_file.exists() {
                        let _ = std::fs::remove_file(desk_file);
                    }
                }
                println!("Desktop shortcuts removed.");
            }
            _ => eprintln!("Unknown shortcut command: {}. Available: install [--desktop], uninstall", action),
        }
    }

    Ok(())
}
