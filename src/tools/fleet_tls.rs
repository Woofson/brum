//! Fleet machines over https (#210 phase 3).
//!
//! Every connection from this Brum to another Brum (proxied requests, terminals, copies,
//! comparing folders, backups, pairing) checks the other machine's certificate here:
//!
//! - A certificate browsers trust anyway (Let's Encrypt, `tailscale cert`) is accepted.
//! - Otherwise, for example Brum's own certificate, only a certificate whose fingerprint this
//!   Brum remembers for that machine's address is accepted. Fingerprints are remembered when
//!   machines pair with a code, or when an admin trusts one in Manage Fleet after comparing it.
//! - An unknown or changed certificate is refused, never accepted quietly. The refusal names
//!   the fingerprint, and Manage Fleet offers to trust it.
//!
//! Remembered fingerprints are kept per address (host name or IP) in Brum's database.

use rusqlite::{params, Connection};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

/// A remembered certificate: Brum accepts `fingerprint` from `host`
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Pin {
    pub host: String,
    pub fingerprint: String,
    /// The Fleet machine it belongs to (its id), if known
    pub machine: String,
    pub trusted_at: i64,
    pub trusted_by: String,
}

struct Store {
    db_path: Option<String>,
    pins: RwLock<Vec<Pin>>,
}

static STORE: OnceLock<Store> = OnceLock::new();

/// Certificates refused lately, per host: (fingerprint, whether another one was remembered)
static REFUSED: OnceLock<Mutex<HashMap<String, (String, bool)>>> = OnceLock::new();

fn store() -> &'static Store {
    STORE.get_or_init(|| Store { db_path: None, pins: RwLock::new(Vec::new()) })
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS fleet_certificates (
            host TEXT NOT NULL,
            fingerprint TEXT NOT NULL,
            machine TEXT NOT NULL DEFAULT '',
            trusted_at INTEGER NOT NULL,
            trusted_by TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (host, fingerprint)
        );",
    )
}

/// Loads the remembered certificates of the database at `db_path`
pub fn init(db_path: &str) {
    if db_path.is_empty() || db_path == ":memory:" || STORE.get().is_some() {
        return;
    }
    let pins = match Connection::open(db_path).and_then(|c| migrate(&c).map(|_| c)) {
        Ok(conn) => conn
            .prepare("SELECT host, fingerprint, machine, trusted_at, trusted_by FROM fleet_certificates")
            .and_then(|mut s| {
                s.query_map([], |r| Ok(Pin { host: r.get(0)?, fingerprint: r.get(1)?, machine: r.get(2)?, trusted_at: r.get(3)?, trusted_by: r.get(4)? }))
                    .map(|rows| rows.filter_map(Result::ok).collect())
            })
            .unwrap_or_default(),
        Err(e) => {
            tracing::warn!("Fleet certificates: cannot open the database: {}", e);
            Vec::new()
        }
    };
    let _ = STORE.set(Store { db_path: Some(db_path.to_string()), pins: RwLock::new(pins) });
}

pub fn pins() -> Vec<Pin> {
    store().pins.read().map(|p| p.clone()).unwrap_or_default()
}

/// The host of a web address, as certificates name it: lower case, without brackets or port
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map(|(_, a)| a).unwrap_or(authority);
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next()?
    } else {
        authority.split(':').next()?
    };
    let host = host.trim().to_lowercase();
    (!host.is_empty()).then_some(host)
}

/// Normalises a fingerprint as typed or copied: AB:CD:… in upper case
pub fn normalize_fingerprint(fp: &str) -> Option<String> {
    let hex: String = fp.chars().filter(|c| c.is_ascii_hexdigit()).map(|c| c.to_ascii_uppercase()).collect();
    if hex.len() != 64 {
        return None;
    }
    Some(hex.as_bytes().chunks(2).map(|p| std::str::from_utf8(p).unwrap_or("")).collect::<Vec<_>>().join(":"))
}

/// Trusts `fingerprint` for every address of a machine. Certificates remembered before for that
/// machine are forgotten, so an old certificate stops working when a new one is trusted.
pub fn trust(machine: &str, urls: &[String], fingerprint: &str, by: &str) -> Result<(), String> {
    let fingerprint = normalize_fingerprint(fingerprint).ok_or("That is not a SHA-256 fingerprint")?;
    let hosts: Vec<String> = urls.iter().filter(|u| u.starts_with("https://")).filter_map(|u| host_of(u)).collect();
    if hosts.is_empty() {
        return Err("The machine has no https address".into());
    }
    let now = chrono::Utc::now().timestamp();
    let s = store();
    if let Some(db) = &s.db_path {
        let conn = Connection::open(db).map_err(|e| e.to_string())?;
        migrate(&conn).map_err(|e| e.to_string())?;
        if !machine.is_empty() {
            conn.execute("DELETE FROM fleet_certificates WHERE machine = ?1", params![machine]).map_err(|e| e.to_string())?;
        }
        for host in &hosts {
            conn.execute(
                "INSERT OR REPLACE INTO fleet_certificates (host, fingerprint, machine, trusted_at, trusted_by) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![host, fingerprint, machine, now, by],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    if let Ok(mut pins) = s.pins.write() {
        if !machine.is_empty() {
            pins.retain(|p| p.machine != machine);
        }
        pins.retain(|p| !(hosts.contains(&p.host) && p.fingerprint == fingerprint));
        for host in hosts {
            pins.push(Pin { host, fingerprint: fingerprint.clone(), machine: machine.to_string(), trusted_at: now, trusted_by: by.to_string() });
        }
    }
    if let Ok(mut r) = REFUSED.get_or_init(Default::default).lock() {
        r.retain(|_, (fp, _)| *fp != fingerprint);
    }
    Ok(())
}

/// Forgets the certificates remembered for a machine (when it is removed from the Fleet)
pub fn forget_machine(machine: &str) {
    if machine.is_empty() {
        return;
    }
    let s = store();
    if let Some(db) = &s.db_path {
        if let Ok(conn) = Connection::open(db) {
            let _ = migrate(&conn);
            let _ = conn.execute("DELETE FROM fleet_certificates WHERE machine = ?1", params![machine]);
        }
    }
    if let Ok(mut pins) = s.pins.write() {
        pins.retain(|p| p.machine != machine);
    }
}

/// The certificate last refused from this host, and whether another one was remembered for it
pub fn refused(host: &str) -> Option<(String, bool)> {
    REFUSED.get_or_init(Default::default).lock().ok()?.get(host).cloned()
}

// ---------------- Checking certificates ----------------

fn provider() -> Arc<CryptoProvider> {
    static P: OnceLock<Arc<CryptoProvider>> = OnceLock::new();
    P.get_or_init(|| Arc::new(rustls::crypto::ring::default_provider())).clone()
}

fn public_verifier() -> Arc<WebPkiServerVerifier> {
    static V: OnceLock<Arc<WebPkiServerVerifier>> = OnceLock::new();
    V.get_or_init(|| {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider()).build().expect("certificate roots")
    })
    .clone()
}

fn host_name(name: &ServerName<'_>) -> String {
    match name {
        ServerName::DnsName(d) => d.as_ref().to_lowercase(),
        ServerName::IpAddress(ip) => std::net::IpAddr::from(*ip).to_string(),
        _ => String::new(),
    }
}

/// Accepts publicly trusted certificates, and otherwise only the ones remembered for the host
#[derive(Debug)]
struct FleetVerifier;

/// Accepts exactly one certificate (pairing, before the machine is known)
#[derive(Debug)]
struct ExactVerifier(String);

/// Accepts any certificate (only to read it; nothing is sent over such a connection)
#[derive(Debug)]
struct ReadOnlyVerifier;

fn signature_methods() -> Vec<SignatureScheme> {
    provider().signature_verification_algorithms.supported_schemes()
}

macro_rules! verify_signatures {
    () => {
        fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls12_signature(message, cert, dss, &provider().signature_verification_algorithms)
        }
        fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls13_signature(message, cert, dss, &provider().signature_verification_algorithms)
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            signature_methods()
        }
    };
}

impl ServerCertVerifier for FleetVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if public_verifier().verify_server_cert(end_entity, intermediates, server_name, ocsp, now).is_ok() {
            return Ok(ServerCertVerified::assertion());
        }
        let host = host_name(server_name);
        let fp = crate::server::tls::fingerprint(end_entity.as_ref());
        let known: Vec<String> = pins().into_iter().filter(|p| p.host == host).map(|p| p.fingerprint).collect();
        if known.contains(&fp) {
            return Ok(ServerCertVerified::assertion());
        }
        let changed = !known.is_empty();
        if let Ok(mut r) = REFUSED.get_or_init(Default::default).lock() {
            r.insert(host.clone(), (fp.clone(), changed));
        }
        tracing::warn!(
            "Fleet: refused the certificate of {host} ({}): fingerprint {fp}. If it is right, trust it in Manage Fleet.",
            if changed { "it changed since it was trusted" } else { "not trusted yet" }
        );
        Err(rustls::Error::General(if changed {
            format!("The certificate of {host} changed since it was trusted (now {fp}). If that is expected, trust the new one in Manage Fleet.")
        } else {
            format!("The certificate of {host} is not trusted yet ({fp}). Compare it and trust it in Manage Fleet.")
        }))
    }
    verify_signatures!();
}

impl ServerCertVerifier for ExactVerifier {
    fn verify_server_cert(&self, end_entity: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        if crate::server::tls::fingerprint(end_entity.as_ref()) == self.0 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("The certificate changed during pairing".into()))
        }
    }
    verify_signatures!();
}

impl ServerCertVerifier for ReadOnlyVerifier {
    fn verify_server_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    verify_signatures!();
}

fn config_with(verifier: Arc<dyn ServerCertVerifier>) -> rustls::ClientConfig {
    let mut cfg = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    cfg
}

/// The TLS settings for connections to Fleet machines
pub fn client_config() -> rustls::ClientConfig {
    static C: OnceLock<rustls::ClientConfig> = OnceLock::new();
    C.get_or_init(|| config_with(Arc::new(FleetVerifier))).clone()
}

/// A web client for Fleet machines
pub fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder().use_preconfigured_tls(client_config())
}

/// A blocking web client for Fleet machines
pub fn blocking_builder() -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder().use_preconfigured_tls(client_config())
}

/// A blocking web client that accepts exactly this certificate (pairing)
pub fn blocking_builder_for(fingerprint: &str) -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder().use_preconfigured_tls(config_with(Arc::new(ExactVerifier(fingerprint.to_string()))))
}

/// The TLS connector for terminal connections to Fleet machines
pub fn websocket_connector() -> tokio_tungstenite::Connector {
    tokio_tungstenite::Connector::Rustls(Arc::new(client_config()))
}

// ---------------- Looking at a certificate ----------------

#[derive(Debug, Clone, Serialize)]
pub struct Seen {
    pub host: String,
    pub fingerprint: String,
    /// Browsers trust it without asking (Let's Encrypt and the like)
    pub publicly_trusted: bool,
    /// This Brum remembers it for the host
    pub trusted: bool,
    /// Another certificate is remembered for the host: this one is a change
    pub changed: bool,
    pub expires_at: Option<i64>,
}

/// Connects to an https address only to read its certificate. Nothing is sent over the
/// connection, so any certificate can be looked at safely.
pub async fn look_at(url: &str) -> Result<Seen, String> {
    if !url.starts_with("https://") {
        return Err(format!("{url} does not use https"));
    }
    let host = host_of(url).ok_or("No host in the address")?;
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let port: u16 = authority.rsplit_once(':').filter(|(h, _)| !h.ends_with(']') || authority.starts_with('[')).and_then(|(_, p)| p.parse().ok()).unwrap_or(443);
    let name = ServerName::try_from(host.clone()).map_err(|_| format!("{host} is not a valid name"))?;
    let addr = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    let tcp = tokio::time::timeout(Duration::from_secs(8), tokio::net::TcpStream::connect(&addr))
        .await
        .map_err(|_| format!("{addr} does not answer"))?
        .map_err(|e| format!("Cannot reach {addr}: {e}"))?;
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config_with(Arc::new(ReadOnlyVerifier))));
    let tls = tokio::time::timeout(Duration::from_secs(8), connector.connect(name.clone(), tcp))
        .await
        .map_err(|_| format!("{addr} does not answer over https"))?
        .map_err(|e| format!("{addr} does not answer over https: {e}"))?;
    let chain: Vec<CertificateDer<'static>> = tls.get_ref().1.peer_certificates().map(|c| c.to_vec()).unwrap_or_default();
    let ee = chain.first().ok_or("The machine sent no certificate")?;
    let publicly_trusted = public_verifier().verify_server_cert(ee, &chain[1..], &name, &[], UnixTime::now()).is_ok();
    let fingerprint = crate::server::tls::fingerprint(ee.as_ref());
    let known: Vec<String> = pins().into_iter().filter(|p| p.host == host).map(|p| p.fingerprint).collect();
    Ok(Seen {
        trusted: publicly_trusted || known.contains(&fingerprint),
        changed: !publicly_trusted && !known.is_empty() && !known.contains(&fingerprint),
        expires_at: crate::server::tls::not_after(ee.as_ref()),
        host,
        fingerprint,
        publicly_trusted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_and_fingerprints() {
        assert_eq!(host_of("https://NAS.local:3140/api").as_deref(), Some("nas.local"));
        assert_eq!(host_of("https://[fe80::1]:3140").as_deref(), Some("fe80::1"));
        assert_eq!(host_of("http://10.0.0.5").as_deref(), Some("10.0.0.5"));
        let fp = "ab".repeat(32);
        assert_eq!(normalize_fingerprint(&fp).unwrap(), ["AB"; 32].join(":"));
        assert_eq!(normalize_fingerprint(&["ab"; 32].join(":")).unwrap(), ["AB"; 32].join(":"));
        assert!(normalize_fingerprint("ABCD").is_none());
    }
}
