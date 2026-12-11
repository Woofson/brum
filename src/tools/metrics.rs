//! System Dashboard figures (#188): CPU, memory, disks, sensors, networks and the system itself.
//!
//! Measured only when asked, and at most every two seconds: a second request within that time
//! gets the same figures. Nothing is measured while nobody has the dashboard open. Rates (disk
//! reads and writes, network traffic) are counted since the previous measurement.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sysinfo::{Components, DiskRefreshKind, Disks, Networks, System};

/// Figures younger than this are handed out again instead of measuring anew
const CACHE: Duration = Duration::from_secs(2);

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
