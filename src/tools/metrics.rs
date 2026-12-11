//! System Dashboard figures (#188): CPU, memory, disks, sensors, networks and the system itself.
//!
//! Measured only when asked, and at most every 1.5 seconds: a second request within that time
//! gets the same figures. Nothing is measured while nobody has the dashboard open. Rates (disk
//! reads and writes, network traffic) are counted since the previous measurement.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sysinfo::{Components, DiskRefreshKind, Disks, Networks, System};

/// Figures younger than this are handed out again instead of measuring anew. Shorter than the
/// fastest refresh (2 s), so each refresh gets new figures.
const CACHE: Duration = Duration::from_millis(1500);

struct Sampler {
    system: System,
    disks: Disks,
    networks: Networks,
    components: Components,
    last: Option<Instant>,
    cached: Option<Value>,
}

static SAMPLER: Mutex<Option<Sampler>> = Mutex::new(None);

/// File systems that are not real disks (snap packages, containers' layers, memory)
const NOT_DISKS: &[&str] = &["squashfs", "overlay", "tmpfs", "devtmpfs", "ramfs", "efivarfs", "nsfs", "fuse.portal"];

/// Network connections that only exist inside the machine
fn hidden_network(name: &str) -> bool {
    name == "lo" || name.starts_with("veth") || name.starts_with("Loopback")
}

/// This machine's figures now. Blocks for a moment on the first call (CPU use needs two looks).
pub fn snapshot() -> Value {
    let mut guard = SAMPLER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = guard.as_ref() {
        if let (Some(at), Some(v)) = (s.last, s.cached.as_ref()) {
            if at.elapsed() < CACHE {
                return v.clone();
            }
        }
    }
    let first = guard.is_none();
    let s = guard.get_or_insert_with(|| Sampler {
        system: System::new(),
        disks: Disks::new_with_refreshed_list(),
        networks: Networks::new_with_refreshed_list(),
        components: Components::new_with_refreshed_list(),
        last: None,
        cached: None,
    });
    if first {
        // CPU use is the change between two looks
        s.system.refresh_cpu_all();
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_millis(250)));
    }
    let now = Instant::now();
    let secs = s.last.map(|l| now.duration_since(l).as_secs_f64()).filter(|d| *d > 0.05);
    s.system.refresh_cpu_all();
    s.system.refresh_memory();
    s.disks.refresh_specifics(true, DiskRefreshKind::everything());
    s.networks.refresh(true);
    s.components.refresh(true);
    let rate = |bytes: u64| secs.map(|d| (bytes as f64 / d).round() as u64);

    let cpus = s.system.cpus();
    let load = System::load_average();
    let cpu = json!({
        "usage": round1(s.system.global_cpu_usage()),
        "cores": cpus.iter().map(|c| round1(c.cpu_usage())).collect::<Vec<_>>(),
        "model": cpus.first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
        "mhz": cpus.iter().map(|c| c.frequency()).max().unwrap_or(0),
        "logical": cpus.len(),
        "physical": System::physical_core_count(),
        "load": if cfg!(windows) { Value::Null } else { json!([round2(load.one), round2(load.five), round2(load.fifteen)]) },
    });

    let memory = json!({
        "total": s.system.total_memory(),
        "used": s.system.used_memory(),
        "available": s.system.available_memory(),
        "swap_total": s.system.total_swap(),
        "swap_used": s.system.used_swap(),
    });

    let mut seen = std::collections::HashSet::new();
    let disks: Vec<Value> = s.disks.list().iter()
        .filter(|d| {
            let fs = d.file_system().to_string_lossy().to_lowercase();
            d.total_space() > 0 && !NOT_DISKS.contains(&fs.as_str())
        })
        // The same disk mounted twice (bind mounts) counts once
        .filter(|d| seen.insert((d.name().to_string_lossy().to_string(), d.total_space())))
        .map(|d| {
            let u = d.usage();
            json!({
                "name": d.name().to_string_lossy(),
                "mount": d.mount_point().to_string_lossy(),
                "fs": d.file_system().to_string_lossy(),
                "kind": format!("{:?}", d.kind()),
                "total": d.total_space(),
                "available": d.available_space(),
                "removable": d.is_removable(),
                "read_rate": rate(u.read_bytes),
                "write_rate": rate(u.written_bytes),
            })
        })
        .collect();

    let mut networks: Vec<Value> = s.networks.list().iter()
        .filter(|(name, _)| !hidden_network(name))
        .map(|(name, n)| json!({
            "name": name,
            "rx_rate": rate(n.received()),
            "tx_rate": rate(n.transmitted()),
            "total_rx": n.total_received(),
            "total_tx": n.total_transmitted(),
            "addresses": n.ip_networks().iter().map(|ip| format!("{}/{}", ip.addr, ip.prefix)).collect::<Vec<_>>(),
            "mac": n.mac_address().to_string(),
        }))
        .collect();
    networks.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));

    let mut sensors: Vec<Value> = s.components.list().iter()
        .filter_map(|c| c.temperature().filter(|t| t.is_finite() && *t > -50.0).map(|t| json!({
            "label": c.label(),
            "temp": round1(t),
            "max": c.max().filter(|m| m.is_finite()).map(round1),
            "critical": c.critical().filter(|m| m.is_finite() && *m > 0.0).map(round1),
        })))
        .collect();
    sensors.sort_by(|a, b| a["label"].as_str().cmp(&b["label"].as_str()));

    let value = json!({
        "at": chrono::Utc::now().timestamp_millis(),
        "machine": {
            "hostname": System::host_name().unwrap_or_default(),
            "os": System::long_os_version().or_else(System::name).unwrap_or_default(),
            "kernel": System::kernel_version().unwrap_or_default(),
            "arch": System::cpu_arch(),
            "uptime": System::uptime(),
            "brum_version": env!("CARGO_PKG_VERSION"),
        },
        "cpu": cpu,
        "memory": memory,
        "disks": disks,
        "networks": networks,
        "sensors": sensors,
        "fans": fans(),
    });
    s.last = Some(now);
    s.cached = Some(value.clone());
    value
}

/// Busiest programs and Brum itself (#188 step 3), for admins only. Program names and where they
/// run from, never their command lines (those can hold passwords).
struct ProcSampler {
    system: System,
    users: sysinfo::Users,
    last: Option<Instant>,
    cached: Option<(Vec<Value>, Value)>,
}

static PROCS: Mutex<Option<ProcSampler>> = Mutex::new(None);

/// How many of the busiest programs are sent, by CPU and by memory each
const TOP: usize = 15;

/// What is read about each program: CPU, memory, where it runs from and whose it is
fn proc_kind() -> sysinfo::ProcessRefreshKind {
    sysinfo::ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .with_exe(sysinfo::UpdateKind::OnlyIfNotSet)
        .with_user(sysinfo::UpdateKind::OnlyIfNotSet)
}

/// The busiest programs (by CPU and by memory) and Brum's own process
pub fn processes() -> (Vec<Value>, Value) {
    let mut guard = PROCS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, v)) = guard.as_ref().and_then(|p| p.last.zip(p.cached.as_ref())) {
        if at.elapsed() < CACHE {
            return v.clone();
        }
    }
    let first = guard.is_none();
    let p = guard.get_or_insert_with(|| ProcSampler {
        system: System::new(),
        users: sysinfo::Users::new_with_refreshed_list(),
        last: None,
        cached: None,
    });
    if first {
        // A program's CPU use is the change between two looks
        p.system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, proc_kind());
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_millis(250)));
    }
    p.system.refresh_cpu_usage();
    p.system.refresh_memory();
    p.system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, proc_kind());
    let cores = p.system.cpus().len().max(1) as f32;
    let total_mem = p.system.total_memory().max(1) as f64;
    let users = &p.users;
    let row = |proc_: &sysinfo::Process| {
        let user = proc_.user_id().and_then(|u| users.get_user_by_id(u)).map(|u| u.name().to_string());
        json!({
            "pid": proc_.pid().as_u32(),
            "name": proc_.name().to_string_lossy(),
            "exe": proc_.exe().map(|e| e.to_string_lossy().to_string()),
            // Share of the whole machine, so 100 % means every core is busy
            "cpu": round1(proc_.cpu_usage() / cores),
            "memory": proc_.memory(),
            "memory_pct": ((proc_.memory() as f64 / total_mem) * 1000.0).round() / 10.0,
            "user": user,
            "running_for": proc_.run_time(),
        })
    };
    // Threads are listed as programs on Linux; only real programs count
    let all: Vec<&sysinfo::Process> = p.system.processes().values().filter(|x| x.thread_kind().is_none()).collect();
    let mut by_cpu = all.clone();
    by_cpu.sort_by(|a, b| b.cpu_usage().total_cmp(&a.cpu_usage()));
    let mut by_mem = all.clone();
    by_mem.sort_by_key(|x| std::cmp::Reverse(x.memory()));
    let mut seen = std::collections::HashSet::new();
    let top: Vec<Value> = by_cpu.iter().take(TOP).chain(by_mem.iter().take(TOP))
        .filter(|x| seen.insert(x.pid()))
        .map(|x| row(x))
        .collect();
    let me = sysinfo::get_current_pid().ok().and_then(|pid| p.system.process(pid)).map(&row).unwrap_or(Value::Null);
    let result = (top, json!({ "process": me, "programs": all.len() }));
    p.last = Some(Instant::now());
    p.cached = Some(result.clone());
    result
}

/// Services cache: listing them costs more than the other figures and changes seldom
static SERVICES: Mutex<Option<(Instant, Value)>> = Mutex::new(None);

/// The system's services and their state: systemd on Linux, the service list on Windows.
/// `{"supported": false}` where Brum cannot read them (macOS, containers without systemd).
pub fn services() -> Value {
    let mut guard = SERVICES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, v)) = guard.as_ref() {
        if at.elapsed() < Duration::from_secs(10) {
            return v.clone();
        }
    }
    let v = read_services().map(|list| json!({ "supported": true, "list": list }))
        .unwrap_or_else(|| json!({ "supported": false }));
    *guard = Some((Instant::now(), v.clone()));
    v
}

#[cfg(target_os = "linux")]
fn read_services() -> Option<Vec<Value>> {
    let out = std::process::Command::new("systemctl")
        .args(["list-units", "--type=service", "--all", "--no-pager", "--plain", "--no-legend"])
        .output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_systemctl(&String::from_utf8_lossy(&out.stdout)))
}

/// `systemctl list-units --plain --no-legend`: UNIT LOAD ACTIVE SUB DESCRIPTION
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_systemctl(text: &str) -> Vec<Value> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let unit = parts.next()?.trim_start_matches('●');
            let unit = if unit.is_empty() { parts.next()? } else { unit };
            let load = parts.next()?;
            let active = parts.next()?;
            let sub = parts.next()?;
            let description = parts.collect::<Vec<_>>().join(" ");
            if load == "not-found" {
                return None;
            }
            let state = match active {
                "active" if sub == "running" => "running",
                "active" => "done",
                "failed" => "failed",
                "activating" | "reloading" | "deactivating" => "changing",
                _ => "stopped",
            };
            Some(json!({ "name": unit.trim_end_matches(".service"), "description": description, "state": state }))
        })
        .collect()
}

#[cfg(windows)]
fn read_services() -> Option<Vec<Value>> {
    let out = std::process::Command::new("sc").args(["query", "type=", "service", "state=", "all"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_sc(&String::from_utf8_lossy(&out.stdout)))
}

/// `sc query`: blocks of SERVICE_NAME, DISPLAY_NAME and STATE lines
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_sc(text: &str) -> Vec<Value> {
    let mut list = Vec::new();
    let (mut name, mut display) = (String::new(), String::new());
    for line in text.lines().map(str::trim) {
        if let Some(v) = line.strip_prefix("SERVICE_NAME:") {
            name = v.trim().to_string();
            display.clear();
        } else if let Some(v) = line.strip_prefix("DISPLAY_NAME:") {
            display = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("STATE") {
            let state = if v.contains("RUNNING") { "running" } else if v.contains("PENDING") { "changing" } else { "stopped" };
            if !name.is_empty() {
                list.push(json!({ "name": name, "description": display, "state": state }));
            }
        }
    }
    list
}

#[cfg(not(any(target_os = "linux", windows)))]
fn read_services() -> Option<Vec<Value>> {
    None
}

fn round1(v: f32) -> f64 {
    (v as f64 * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Fan speeds the system shows (Linux: /sys/class/hwmon); empty elsewhere
fn fans() -> Vec<Value> {
    #[cfg(target_os = "linux")]
    {
        let mut out = Vec::new();
        let Ok(dirs) = std::fs::read_dir("/sys/class/hwmon") else { return out };
        for dir in dirs.flatten() {
            let path = dir.path();
            let chip = std::fs::read_to_string(path.join("name")).unwrap_or_default().trim().to_string();
            let Ok(files) = std::fs::read_dir(&path) else { continue };
            for f in files.flatten() {
                let name = f.file_name().to_string_lossy().to_string();
                let Some(n) = name.strip_prefix("fan").and_then(|r| r.strip_suffix("_input")) else { continue };
                let Some(rpm) = std::fs::read_to_string(f.path()).ok().and_then(|t| t.trim().parse::<u64>().ok()) else { continue };
                let label = std::fs::read_to_string(path.join(format!("fan{n}_label")))
                    .map(|l| l.trim().to_string())
                    .unwrap_or_else(|_| format!("{chip} fan {n}"));
                out.push(json!({ "label": label, "rpm": rpm }));
            }
        }
        out
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_are_read_from_systemctl_and_sc() {
        let linux = "ssh.service  loaded active running OpenBSD Secure Shell server\n\
                     ● nginx.service loaded failed failed A high performance web server\n\
                     cron.service loaded active exited Regular background program\n\
                     gone.service not-found inactive dead gone.service\n\
                     backup.service loaded inactive dead Nightly backup\n";
        let l = parse_systemctl(linux);
        let states: Vec<(&str, &str)> = l.iter().map(|v| (v["name"].as_str().unwrap(), v["state"].as_str().unwrap())).collect();
        assert_eq!(states, vec![("ssh", "running"), ("nginx", "failed"), ("cron", "done"), ("backup", "stopped")]);
        assert_eq!(l[0]["description"], "OpenBSD Secure Shell server");
        let windows = "SERVICE_NAME: Spooler\r\nDISPLAY_NAME: Print Spooler\r\n        TYPE               : 110  WIN32_OWN_PROCESS\r\n        STATE              : 4  RUNNING\r\n\r\nSERVICE_NAME: wuauserv\r\nDISPLAY_NAME: Windows Update\r\n        STATE              : 1  STOPPED\r\n";
        let w = parse_sc(windows);
        assert_eq!(w.len(), 2);
        assert_eq!((w[0]["name"].as_str(), w[0]["state"].as_str(), w[0]["description"].as_str()), (Some("Spooler"), Some("running"), Some("Print Spooler")));
        assert_eq!(w[1]["state"], "stopped");
    }

    #[test]
    fn busiest_programs_include_brum_itself() {
        let (top, brum) = processes();
        assert!(!top.is_empty());
        assert!(top.len() <= TOP * 2);
        assert!(brum["process"]["memory"].as_u64().unwrap() > 0, "the test itself is Brum's process here");
        assert!(top.iter().all(|p| p.get("cmd").is_none()), "command lines are never sent");
        #[cfg(unix)]
        assert!(brum["process"]["user"].as_str().is_some_and(|u| !u.is_empty()), "whose program it is");
    }

    #[test]
    fn figures_are_measured_and_cached() {
        let a = snapshot();
        assert!(a["memory"]["total"].as_u64().unwrap() > 0, "every machine has memory");
        assert!(a["cpu"]["logical"].as_u64().unwrap() >= 1);
        assert!(!a["machine"]["brum_version"].as_str().unwrap().is_empty());
        assert!(a["disks"].is_array() && a["networks"].is_array() && a["sensors"].is_array());
        // Asked again at once: the same figures, not a new measurement
        let b = snapshot();
        assert_eq!(a["at"], b["at"]);
    }
}
