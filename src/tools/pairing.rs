//! Joining the Fleet with a pairing code (#193).
//!
//! On the main Brum an admin asks for a code: eight characters, usable once, valid for ten
//! minutes. The new machine sends the code (with its name and addresses) to the main Brum,
//! which answers with the secret it signs logins with. From then on both machines accept each
//! other's logins, and each lists the other as a Fleet machine. Paired machines are kept in
//! Brum's database, and the new machine keeps the Fleet secret in `fleet-secret.key` next to
//! its database.
//!
//! The same list also holds machines an admin added by hand (#195, role "manual"): with an
//! address, maybe an API token (kept encrypted), start folders, colour and tags, like a
//! `[[fleet.nodes]]` entry in `config.toml`, but changeable in Manage Fleet without a restart.

use crate::config::FleetNodeConfig;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

/// How long a code can be used
pub const CODE_LIFETIME: Duration = Duration::from_secs(10 * 60);
/// After this many wrong codes within ten minutes, every open code is cancelled
const MAX_WRONG_CODES: u32 = 10;
/// Easy to read out and type: no 0/O, 1/I/L
const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
pub const SECRET_FILE: &str = "fleet-secret.key";

struct Code {
    expires: Instant,
    created_by: String,
    /// The machine that used it
    joined: Option<String>,
}

#[derive(Default)]
struct Codes {
    open: HashMap<String, Code>,
    wrong: u32,
    wrong_since: Option<Instant>,
}

static CODES: OnceLock<Mutex<Codes>> = OnceLock::new();

fn codes() -> &'static Mutex<Codes> {
    CODES.get_or_init(|| Mutex::new(Codes::default()))
}

/// `ABCD-EFGH` → `ABCDEFGH`, ignoring case, spaces and dashes
pub fn normalize(code: &str) -> String {
    code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect()
}

pub fn display(code: &str) -> String {
    if code.len() == 8 {
        format!("{}-{}", &code[..4], &code[4..])
    } else {
        code.to_string()
    }
}

/// A new code, made by `by` (an admin)
pub fn new_code(by: &str) -> String {
    use rand::Rng;
    let mut rng = rand::rngs::OsRng;
    let code: String = (0..8).map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char).collect();
    if let Ok(mut c) = codes().lock() {
        let now = Instant::now();
        c.open.retain(|_, v| v.expires > now || v.joined.is_some() && v.expires + CODE_LIFETIME > now);
        c.open.insert(code.clone(), Code { expires: now + CODE_LIFETIME, created_by: by.to_string(), joined: None });
    }
    code
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CodeStatus {
    Waiting { seconds_left: u64 },
    Joined { machine: String },
    Expired,
}

pub fn status(code: &str) -> CodeStatus {
    let code = normalize(code);
    let Ok(c) = codes().lock() else { return CodeStatus::Expired };
    match c.open.get(&code) {
        Some(Code { joined: Some(m), .. }) => CodeStatus::Joined { machine: m.clone() },
        Some(v) if v.expires > Instant::now() => CodeStatus::Waiting { seconds_left: v.expires.saturating_duration_since(Instant::now()).as_secs() },
        _ => CodeStatus::Expired,
    }
}

/// Over https the new machine does not send the code itself but this proof: the code mixed
/// with the fingerprint of the certificate it saw (#210). Someone listening in learns nothing
/// usable, and a proof made for a different certificate (someone in between) does not match.
pub fn proof(code: &str, fingerprint: &str) -> String {
    use hmac::{Hmac, Mac};
    let mut mac = <Hmac<sha2::Sha256> as Mac>::new_from_slice(normalize(code).as_bytes()).expect("any key length");
    mac.update(b"brum-fleet-join:");
    mac.update(fingerprint.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Uses up a code for the machine `machine`; returns who made it. Every wrong code counts, and
/// too many cancel all open codes, so guessing does not work.
pub fn redeem(code: &str, machine: &str) -> Result<String, String> {
    use subtle::ConstantTimeEq;
    let wanted = normalize(code);
    redeem_where(machine, |k| k.as_bytes().ct_eq(wanted.as_bytes()).into())
}

/// Like `redeem`, with the proof made from the code and this machine's certificate
pub fn redeem_proof(proof_hex: &str, own_fingerprint: &str, machine: &str) -> Result<String, String> {
    use subtle::ConstantTimeEq;
    let given = proof_hex.trim().to_ascii_lowercase();
    redeem_where(machine, |k| proof(k, own_fingerprint).as_bytes().ct_eq(given.as_bytes()).into())
}

fn redeem_where(machine: &str, matches: impl Fn(&str) -> bool) -> Result<String, String> {
    let mut c = codes().lock().map_err(|_| "Busy".to_string())?;
    let now = Instant::now();
    let found = c
        .open
        .iter()
        .find(|(k, v)| v.joined.is_none() && v.expires > now && matches(k))
        .map(|(k, _)| k.clone());
    match found {
        Some(k) => {
            let v = c.open.get_mut(&k).unwrap();
            v.joined = Some(machine.to_string());
            Ok(v.created_by.clone())
        }
        None => {
            if c.wrong_since.is_none_or(|t| now.duration_since(t) > CODE_LIFETIME) {
                c.wrong_since = Some(now);
                c.wrong = 0;
            }
            c.wrong += 1;
            if c.wrong >= MAX_WRONG_CODES {
                c.open.retain(|_, v| v.joined.is_some());
                tracing::warn!("Fleet pairing: {} wrong codes in a short time; all open pairing codes were cancelled", c.wrong);
            }
            Err("The pairing code is wrong or has expired. Make a new one on the main Brum.".to_string())
        }
    }
}

// ---------- Machines paired with this one ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MachineDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_path: Option<String>,
    #[serde(default)]
    pub start_paths: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_accent: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// On the main Brum's entry in a machine that joined: the id the main Brum lists this
    /// machine under, so the Fleet's list it hands out can leave this machine out (#214)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fleet_id: Option<String>,
    /// On the main Brum: machines of the Fleet that are not shown this one in the Fleet's
    /// list (#214). Hidden, not locked: it still accepts the Fleet's logins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_from: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PairedMachine {
    pub id: String,
    pub name: String,
    pub urls: Vec<String>,
    #[serde(default)]
    pub os: String,
    /// "joined" (it joined this Brum), "main" (this Brum joined it), "manual" (added by hand) or
    /// "fleet" (another machine of the Fleet, listed by the main Brum, #214), "rejoin" (on a
    /// machine that became the main Brum: was in the old Fleet, has not joined here yet, #215)
    pub role: String,
    pub paired_at: i64,
    pub paired_by: String,
    /// Start folders, read only, colour and tags (machines added by hand)
    #[serde(default)]
    pub details: MachineDetails,
    /// The API token for this machine, decrypted; never sent to the browser
    #[serde(skip)]
    pub token: Option<String>,
    /// Whether it has a token (for the browser)
    #[serde(default)]
    pub has_token: bool,
}

struct Store {
    db_path: String,
    list: RwLock<Vec<PairedMachine>>,
}

static STORE: OnceLock<Store> = OnceLock::new();

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS fleet_paired (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            urls TEXT NOT NULL,
            os TEXT NOT NULL DEFAULT '',
            role TEXT NOT NULL,
            paired_at INTEGER NOT NULL,
            paired_by TEXT NOT NULL DEFAULT ''
        );",
    )?;
    // Columns for machines added by hand (#195)
    let cols: Vec<String> = conn
        .prepare("PRAGMA table_info(fleet_paired)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(|c| c.ok())
        .collect();
    if !cols.iter().any(|c| c == "details") {
        conn.execute("ALTER TABLE fleet_paired ADD COLUMN details TEXT NOT NULL DEFAULT '{}'", [])?;
    }
    if !cols.iter().any(|c| c == "token") {
        conn.execute("ALTER TABLE fleet_paired ADD COLUMN token TEXT NOT NULL DEFAULT ''", [])?;
    }
    Ok(())
}

fn load(conn: &Connection) -> Vec<PairedMachine> {
    let Ok(mut stmt) = conn.prepare("SELECT id, name, urls, os, role, paired_at, paired_by, details, token FROM fleet_paired ORDER BY name") else { return Vec::new() };
    stmt.query_map([], |r| {
        let urls: String = r.get(2)?;
        let details: String = r.get(7)?;
        let token: String = r.get(8)?;
        let token = Some(crate::secrets::open(&token)).filter(|t| !t.is_empty());
        Ok(PairedMachine {
            id: r.get(0)?,
            name: r.get(1)?,
            urls: serde_json::from_str(&urls).unwrap_or_default(),
            os: r.get(3)?,
            role: r.get(4)?,
            paired_at: r.get(5)?,
            paired_by: r.get(6)?,
            details: serde_json::from_str(&details).unwrap_or_default(),
            has_token: token.is_some(),
            token,
        })
    })
    .map(|rows| rows.filter_map(|r| r.ok()).collect())
    .unwrap_or_default()
}

/// Loads the paired machines of the database at `db_path`
pub fn init(db_path: &str) {
    if db_path.is_empty() || db_path == ":memory:" || STORE.get().is_some() {
        return;
    }
    let list = match Connection::open(db_path).and_then(|c| migrate(&c).map(|_| c)) {
        Ok(conn) => load(&conn),
        Err(e) => {
            tracing::warn!("Fleet pairing: cannot open the database: {}", e);
            return;
        }
    };
    let _ = STORE.set(Store { db_path: db_path.to_string(), list: RwLock::new(list) });
}

/// Machines moved out of config.toml into this list while Brum runs (#195): the copy Brum read
/// from the file at start-up no longer counts, so changes in Manage Fleet apply at once
static MOVED_FROM_FILE: RwLock<Vec<String>> = RwLock::new(Vec::new());

pub fn mark_moved_from_file(ids: &[String]) {
    if let Ok(mut m) = MOVED_FROM_FILE.write() {
        m.extend(ids.iter().cloned());
    }
}

pub fn moved_from_file(id: &str) -> bool {
    MOVED_FROM_FILE.read().map(|m| m.iter().any(|x| x == id)).unwrap_or(false)
}

pub fn list() -> Vec<PairedMachine> {
    STORE.get().and_then(|s| s.list.read().ok().map(|l| l.clone())).unwrap_or_default()
}

/// A Fleet id from a machine name: `My NAS` → `my-nas`, unique among `taken`
pub fn make_id(name: &str, taken: &[String]) -> String {
    let mut base: String = name.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    while base.contains("--") {
        base = base.replace("--", "-");
    }
    let base = base.trim_matches('-').to_string();
    let base = if base.is_empty() { "machine".to_string() } else { base };
    let mut id = base.clone();
    let mut n = 2;
    while taken.iter().any(|t| t == &id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// Adds a machine (or replaces the one with the same addresses or id)
pub fn add(mut m: PairedMachine) -> Result<(), String> {
    let store = STORE.get().ok_or("Pairing is not available")?;
    let conn = Connection::open(&store.db_path).map_err(|e| e.to_string())?;
    migrate(&conn).map_err(|e| e.to_string())?;
    m.token = m.token.filter(|t| !t.is_empty());
    m.has_token = m.token.is_some();
    let sealed = m.token.as_deref().map(crate::secrets::seal).unwrap_or_default();
    conn.execute(
        "INSERT OR REPLACE INTO fleet_paired (id, name, urls, os, role, paired_at, paired_by, details, token) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![m.id, m.name, serde_json::to_string(&m.urls).unwrap_or_default(), m.os, m.role, m.paired_at, m.paired_by, serde_json::to_string(&m.details).unwrap_or_else(|_| "{}".into()), sealed],
    )
    .map_err(|e| e.to_string())?;
    if let Ok(mut l) = store.list.write() {
        l.retain(|x| x.id != m.id);
        l.push(m);
        l.sort_by_key(|m| m.name.to_lowercase());
    }
    Ok(())
}

pub fn remove(id: &str) -> Result<bool, String> {
    let store = STORE.get().ok_or("Pairing is not available")?;
    let conn = Connection::open(&store.db_path).map_err(|e| e.to_string())?;
    let n = conn.execute("DELETE FROM fleet_paired WHERE id = ?1", params![id]).map_err(|e| e.to_string())?;
    if let Ok(mut l) = store.list.write() {
        l.retain(|x| x.id != id);
    }
    Ok(n > 0)
}

impl PairedMachine {
    /// As a Fleet machine, like an entry in `config.toml`
    pub fn to_node(&self) -> FleetNodeConfig {
        let d = &self.details;
        FleetNodeConfig {
            id: self.id.clone(),
            name: self.name.clone(),
            url: self.urls.first().cloned().unwrap_or_default(),
            urls: self.urls.iter().skip(1).cloned().collect(),
            token: self.token.clone(),
            start_path: d.start_path.clone(),
            start_paths: d.start_paths.clone(),
            read_only: d.read_only,
            color_accent: d.color_accent.clone(),
            tags: if self.role == "manual" { d.tags.clone() } else { vec!["paired".to_string()] },
        }
    }

    /// A machine added by hand from a `[[fleet.nodes]]` entry
    pub fn from_node(n: &FleetNodeConfig, by: &str) -> Self {
        PairedMachine {
            id: n.id.clone(),
            name: n.name.clone(),
            urls: n.addresses(),
            role: "manual".into(),
            paired_at: chrono::Utc::now().timestamp(),
            paired_by: by.to_string(),
            details: MachineDetails {
                start_path: n.start_path.clone(),
                start_paths: n.start_paths.clone(),
                read_only: n.read_only,
                color_accent: n.color_accent.clone(),
                tags: n.tags.clone(),
                fleet_id: None,
                hidden_from: Vec::new(),
            },
            has_token: n.token.as_deref().is_some_and(|t| !t.is_empty()),
            token: n.token.clone().filter(|t| !t.is_empty()),
            ..Default::default()
        }
    }
}

// ---------- The Fleet secret on a machine that joined ----------

pub fn secret_path(db_path: &str) -> Option<PathBuf> {
    crate::logging::credentials_note_dir(db_path).map(|d| d.join(SECRET_FILE))
}

/// The Fleet secret this machine got when it joined, if any
pub fn joined_secret(db_path: &str) -> Option<String> {
    let s = std::fs::read_to_string(secret_path(db_path)?).ok()?;
    let s = s.trim().to_string();
    (s.len() >= 32).then_some(s)
}

/// Keeps the Fleet secret next to the database, readable only by Brum
pub fn save_secret(db_path: &str, secret: &str) -> Result<PathBuf, String> {
    let path = secret_path(db_path).ok_or("No database folder")?;
    write_private(&path, secret)?;
    // A new Fleet secret replaces any key change that was still waiting
    crate::tools::fleet_key::clear_next(db_path);
    Ok(path)
}

/// Writes a file only Brum can read
pub fn write_private(path: &std::path::Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(path).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(true).open(path).map_err(|e| e.to_string())?;
        crate::win_perms::restrict_file_to_owner(path).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ---------- The new machine's side ----------

#[derive(Debug, Serialize, Deserialize)]
pub struct JoinRequest {
    /// The pairing code (over http, or when the main Brum's certificate is publicly trusted)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub code: String,
    /// Instead of the code: `proof(code, fingerprint of the main Brum's certificate)` (#210)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
    /// The new machine's own certificate, when it serves https, so the main Brum trusts it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
    pub name: String,
    pub urls: Vec<String>,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub version: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct JoinAnswer {
    pub secret: String,
    /// The id the main Brum lists the new machine under (#214)
    #[serde(default)]
    pub id: String,
    /// The main Brum's name and system, so the new machine can list it
    pub name: String,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub version: String,
}

/// The addresses other machines can reach this Brum on: its name, and the network address it
/// uses towards the main Brum
pub fn own_addresses(port: u16, main_url: &str, https: bool) -> Vec<String> {
    let mut out = Vec::new();
    let scheme = if https { "https" } else { "http" };
    let host = crate::server::system_handlers::get_system_hostname();
    if !host.is_empty() && host != "localhost" {
        out.push(format!("{scheme}://{}:{}", host.to_lowercase(), port));
    }
    if let Some((_, h)) = crate::server::middleware::extract_remote_scheme_host(main_url) {
        let target_port = main_url.rsplit(':').next().and_then(|p| p.trim_end_matches('/').parse::<u16>().ok()).unwrap_or(80);
        if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
            if sock.connect((h.trim_matches(['[', ']']), target_port)).is_ok() {
                if let Ok(local) = sock.local_addr() {
                    let ip = local.ip();
                    if !ip.is_unspecified() && !ip.is_loopback() {
                        out.push(match ip {
                            std::net::IpAddr::V6(v6) => format!("{scheme}://[{v6}]:{port}"),
                            v4 => format!("{scheme}://{v4}:{port}"),
                        });
                    }
                }
            }
        }
    }
    out.dedup();
    out
}

/// Joins the Fleet of the Brum at `main_url` with `code`: asks it for the Fleet secret, keeps
/// the secret next to this machine's database and lists the main Brum as a Fleet machine.
/// Returns the main Brum's name. Brum must restart afterwards to sign logins with the secret.
pub fn join(main_url: &str, code: &str, my_name: &str, my_urls: Vec<String>, db_path: &str, my_certificate: Option<String>) -> Result<String, String> {
    let main_url = main_url.trim().trim_end_matches('/').to_string();
    let main_url = if main_url.starts_with("http://") || main_url.starts_with("https://") { main_url } else { format!("http://{main_url}") };
    let mut body = JoinRequest {
        code: code.to_string(),
        proof: None,
        certificate: my_certificate,
        name: my_name.to_string(),
        urls: my_urls,
        os: std::env::consts::OS.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    };
    // Over https with a certificate nobody vouches for (Brum's own): look at it, send a proof
    // made from it instead of the code, and talk only to that exact certificate (#210)
    let mut main_certificate = None;
    let client = if main_url.starts_with("https://") {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        let seen = rt.block_on(crate::tools::fleet_tls::look_at(&main_url))?;
        if seen.publicly_trusted {
            crate::tools::fleet_tls::blocking_builder()
        } else {
            body.proof = Some(proof(code, &seen.fingerprint));
            body.code.clear();
            main_certificate = Some(seen.fingerprint.clone());
            crate::tools::fleet_tls::blocking_builder_for(&seen.fingerprint)
        }
    } else {
        reqwest::blocking::Client::builder()
    }
    .timeout(Duration::from_secs(20))
    .build()
    .map_err(|e| e.to_string())?;
    let resp = client.post(format!("{main_url}/api/public/fleet/join")).json(&body).send().map_err(|e| format!("Cannot reach {main_url}: {e}"))?;
    let status = resp.status();
    let text = resp.text().unwrap_or_default();
    if !status.is_success() {
        let msg = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|v| v.get("error").and_then(|e| e.as_str()).map(String::from)).unwrap_or(text);
        return Err(match status.as_u16() {
            404 => format!("{main_url} does not offer pairing (Brum 1.23 or newer is needed there)"),
            _ => msg,
        });
    }
    let answer: JoinAnswer = serde_json::from_str(&text).map_err(|_| "The main Brum sent an answer Brum cannot read".to_string())?;
    if answer.secret.trim().len() < 32 {
        return Err("The main Brum sent no usable Fleet secret".into());
    }
    save_secret(db_path, answer.secret.trim())?;
    let taken: Vec<String> = list().into_iter().map(|m| m.id).collect();
    let existing = list().into_iter().find(|m| m.urls.iter().any(|u| u == &main_url));
    let id = existing.map(|m| m.id).unwrap_or_else(|| make_id(&answer.name, &taken));
    // The main Brum proved it knows the code for this certificate: remember it
    if let Some(fp) = &main_certificate {
        crate::tools::fleet_tls::trust(&id, std::slice::from_ref(&main_url), fp, "pairing")?;
    }
    // A machine is in one Fleet: an earlier main Brum and its list are forgotten (#215)
    for m in list().into_iter().filter(|m| m.id != id && matches!(m.role.as_str(), "main" | "fleet" | "rejoin")) {
        let _ = remove(&m.id);
        crate::tools::fleet_tls::forget_machine(&m.id);
    }
    add(PairedMachine {
        id,
        name: answer.name.clone(),
        urls: vec![main_url],
        os: answer.os,
        role: "main".into(),
        paired_at: chrono::Utc::now().timestamp(),
        paired_by: String::new(),
        details: MachineDetails { fleet_id: Some(answer.id.clone()).filter(|i| !i.is_empty()), ..Default::default() },
        ..Default::default()
    })?;
    Ok(answer.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_work_once_and_resist_guessing() {
        let code = new_code("admin");
        assert_eq!(code.len(), 8);
        assert!(code.bytes().all(|b| ALPHABET.contains(&b)));
        assert!(matches!(status(&code), CodeStatus::Waiting { .. }));
        // Typed in lower case with a dash
        assert_eq!(redeem(&display(&code).to_lowercase(), "nas").unwrap(), "admin");
        assert_eq!(status(&code), CodeStatus::Joined { machine: "nas".into() });
        assert!(redeem(&code, "again").is_err(), "a code works once");
        // Over https: a proof made from the code and the certificate, once, only for that certificate
        let code = new_code("admin");
        let fp = "AB:CD";
        assert!(redeem_proof(&proof(&code, "OTHER"), fp, "x").is_err(), "a proof for another certificate fails");
        assert_eq!(redeem_proof(&proof(&display(&code).to_lowercase(), fp), fp, "nas").unwrap(), "admin");
        assert!(redeem_proof(&proof(&code, fp), fp, "again").is_err(), "a code works once");
        // Ten wrong codes cancel every open code
        let other = new_code("admin");
        for _ in 0..MAX_WRONG_CODES {
            let _ = redeem("WRONG123", "x");
        }
        assert!(redeem(&other, "late").is_err());
    }

    #[test]
    fn ids_from_names() {
        assert_eq!(make_id("My NAS", &[]), "my-nas");
        assert_eq!(make_id("my nas!", &["my-nas".into()]), "my-nas-2");
        assert_eq!(make_id("  ", &[]), "machine");
    }
}
