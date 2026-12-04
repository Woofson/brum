//! HTTPS served by Brum itself (#210).
//!
//! `server.https` picks how: "off", "self-signed" (a certificate Brum makes for this machine
//! and keeps next to its database) or "certificate" (your own files in `server.tls_cert` and
//! `server.tls_key`). Brum answers HTTPS on its usual port. Plain http on the same port is sent
//! on to https, except from this machine itself (`localhost`), which browsers already treat as
//! secure and which local tools and health checks use. Renewed certificate files (certbot,
//! acme.sh, Tailscale) are picked up within a minute, without a restart. A reverse proxy in
//! front of Brum keeps working as before.

use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{header, HeaderMap, HeaderValue, Request, Response, StatusCode},
    Router,
};
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};
use tokio_rustls::TlsAcceptor;
use tower::Service;

/// Set by Brum on requests that came in over its own HTTPS. Any copy sent by a client is removed
/// first (with HTTPS on and off), so it cannot be faked.
const SERVED_OVER_TLS: &str = "x-brum-served-tls";

/// How often the certificate files are checked for renewals (seconds)
static RENEWAL_CHECK_SECS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(60);

/// Check for renewed certificate files more often (tests)
#[doc(hidden)]
pub fn set_renewal_check_for_tests(every: Duration) {
    RENEWAL_CHECK_SECS.store(every.as_secs().max(1), Ordering::Relaxed);
}

/// Brum's own certificate lasts this long. 825 days is the longest Apple devices accept for a
/// certificate someone chose to trust.
const SELF_SIGNED_DAYS: i64 = 825;
/// A new one is made at start-up when the old one has less than this left
const RENEW_WITHIN_DAYS: i64 = 30;

const SELF_SIGNED_CERT: &str = "brum-https-cert.pem";
const SELF_SIGNED_KEY: &str = "brum-https-key.pem";
const SELF_SIGNED_INFO: &str = "brum-https.json";

/// Whether this request reached Brum over Brum's own HTTPS
pub fn request_came_over_tls(headers: &HeaderMap) -> bool {
    headers.contains_key(SERVED_OVER_TLS)
}

/// Added to every request while Brum serves HTTPS: the setup in use, for the status page and
/// "make a new certificate"
#[derive(Clone)]
pub struct Serving(pub Arc<Tls>);

/// How Brum serves HTTPS
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Off,
    SelfSigned,
    Certificate,
}

impl Mode {
    pub fn of(config: &crate::config::AppConfig) -> Result<Mode, String> {
        match config.server.https.trim().to_ascii_lowercase().as_str() {
            "" | "off" | "false" | "no" => Ok(Mode::Off),
            "self-signed" | "selfsigned" => Ok(Mode::SelfSigned),
            "certificate" | "files" | "on" | "true" => Ok(Mode::Certificate),
            other => Err(format!("https = \"{other}\" is not known; use \"off\", \"self-signed\" or \"certificate\"")),
        }
    }
}

/// The certificate in use, swapped when the files are renewed
#[derive(Debug)]
struct Certificate {
    current: RwLock<Arc<CertifiedKey>>,
}

impl ResolvesServerCert for Certificate {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.current.read().ok().map(|c| c.clone())
    }
}

pub struct Tls {
    acceptor: TlsAcceptor,
    certificate: Arc<Certificate>,
    mode: Mode,
    cert_path: PathBuf,
    key_path: PathBuf,
    hsts: bool,
}

/// Reads the certificate chain and key, and checks that they belong together
fn load(cert_path: &Path, key_path: &Path) -> Result<CertifiedKey, String> {
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert_path)
        .map_err(|e| format!("Cannot read the certificate {}: {}", cert_path.display(), e))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("The certificate {} is not a valid PEM file: {}", cert_path.display(), e))?;
    if certs.is_empty() {
        return Err(format!("No certificate found in {} (expected a PEM file starting with -----BEGIN CERTIFICATE-----)", cert_path.display()));
    }
    let key = PrivateKeyDer::from_pem_file(key_path)
        .map_err(|e| format!("Cannot read the private key {}: {}", key_path.display(), e))?;
    let signing_key = rustls::crypto::ring::default_provider()
        .key_provider
        .load_private_key(key)
        .map_err(|e| format!("The private key {} cannot be used: {}", key_path.display(), e))?;
    let certified = CertifiedKey::new(certs, signing_key);
    certified.keys_match().map_err(|_| {
        format!("The private key {} does not belong to the certificate {}", key_path.display(), cert_path.display())
    })?;
    Ok(certified)
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Warns when other accounts on this machine can read the private key
fn check_key_permissions(key_path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(key_path) {
            if meta.permissions().mode() & 0o004 != 0 {
                tracing::warn!(
                    "Every account on this machine can read the HTTPS private key {}. Limit it with: chmod 600 (or 640 with a group for Brum)",
                    key_path.display()
                );
            }
        }
    }
    #[cfg(not(unix))]
    let _ = key_path;
}

// ---------------- Reading certificates ----------------

/// The SHA-256 fingerprint browsers show, as AB:CD:...
pub fn fingerprint(der: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(der).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

/// One DER element: (tag, contents, rest)
fn der_next(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, mut rest) = rest.split_first()?;
    let len = if first < 0x80 {
        first as usize
    } else {
        let n = (first & 0x7f) as usize;
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        let len = rest[..n].iter().fold(0usize, |acc, &b| (acc << 8) | b as usize);
        rest = &rest[n..];
        len
    };
    (rest.len() >= len).then(|| (tag, &rest[..len], &rest[len..]))
}

fn der_time(tag: u8, value: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(value).ok()?.trim_end_matches('Z');
    let full = match tag {
        // UTCTime: YYMMDDHHMMSS; years 50-99 are 19xx
        0x17 if text.len() >= 12 => {
            let yy: u32 = text[..2].parse().ok()?;
            format!("{}{}", if yy >= 50 { 19 } else { 20 }, text)
        }
        // GeneralizedTime: YYYYMMDDHHMMSS
        0x18 if text.len() >= 14 => text.to_string(),
        _ => return None,
    };
    chrono::NaiveDateTime::parse_from_str(&full[..14], "%Y%m%d%H%M%S").ok().map(|t| t.and_utc().timestamp())
}

/// When a certificate stops being valid (seconds since 1970), read from its DER form
pub fn not_after(der: &[u8]) -> Option<i64> {
    let (_, cert, _) = der_next(der)?; // Certificate
    let (_, tbs, _) = der_next(cert)?; // TBSCertificate
    let mut rest = tbs;
    let (tag, _, r) = der_next(rest)?;
    if tag == 0xa0 {
        rest = r; // [0] version
    }
    let (_, _, r) = der_next(rest)?; // serial
    let (_, _, r) = der_next(r)?; // signature algorithm
    let (_, _, r) = der_next(r)?; // issuer
    let (_, validity, _) = der_next(r)?;
    let (_, _, after) = der_next(validity)?; // notBefore
    let (tag, value, _) = der_next(after)?;
    der_time(tag, value)
}

fn first_certificate(path: &Path) -> Option<Vec<u8>> {
    CertificateDer::pem_file_iter(path).ok()?.next()?.ok().map(|c| c.as_ref().to_vec())
}

// ---------------- Brum's own certificate ----------------

/// What Brum noted when it made its own certificate
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SelfSignedInfo {
    pub names: Vec<String>,
    pub made_at: i64,
    pub expires_at: i64,
}

fn data_dir(config: &crate::config::AppConfig) -> PathBuf {
    crate::logging::credentials_note_dir(&config.server.database_path).unwrap_or_else(|| PathBuf::from("."))
}

pub fn self_signed_paths(config: &crate::config::AppConfig) -> (PathBuf, PathBuf, PathBuf) {
    let dir = data_dir(config);
    (dir.join(SELF_SIGNED_CERT), dir.join(SELF_SIGNED_KEY), dir.join(SELF_SIGNED_INFO))
}

pub fn self_signed_info(config: &crate::config::AppConfig) -> Option<SelfSignedInfo> {
    serde_json::from_str(&std::fs::read_to_string(self_signed_paths(config).2).ok()?).ok()
}

/// The address this machine uses to reach `target` (no packet is sent)
fn route_address(target: &str) -> Option<IpAddr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect(target).ok()?;
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// Interfaces of containers and virtual machines on this host: their addresses come and go,
/// and nobody opens Brum through them
fn is_bridge(name: &str) -> bool {
    ["docker", "br-", "veth", "virbr", "lxcbr", "lxdbr", "cni", "flannel", "podman", "vmnet", "vboxnet"].iter().any(|p| name.starts_with(p))
}

/// This machine's IPv4 addresses (home network, VPNs such as Tailscale, NetBird, WireGuard).
/// IPv6 addresses are left out: many change every day. Add them as extra names if needed.
fn interface_addresses() -> Vec<std::net::Ipv4Addr> {
    let mut out = Vec::new();
    #[cfg(unix)]
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) == 0 {
            let mut cur = list;
            while !cur.is_null() {
                let ifa = &*cur;
                if !ifa.ifa_addr.is_null() && i32::from((*ifa.ifa_addr).sa_family) == libc::AF_INET {
                    let name = std::ffi::CStr::from_ptr(ifa.ifa_name).to_string_lossy();
                    let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                    let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                    if !is_bridge(&name) && !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() {
                        out.push(ip);
                    }
                }
                cur = ifa.ifa_next;
            }
            libc::freeifaddrs(list);
        }
    }
    // Elsewhere (and as a fallback): the address of the default route and of a Tailscale route
    for target in ["192.0.2.1:9", "100.100.100.100:9"] {
        if let Some(IpAddr::V4(ip)) = route_address(target) {
            if !out.contains(&ip) {
                out.push(ip);
            }
        }
    }
    out
}

/// The names and addresses Brum's own certificate should cover: this machine's name, its
/// network addresses (home network, VPN), the address it listens on, its name in Brum and the
/// extra names an admin added
pub fn wanted_names(config: &crate::config::AppConfig) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut add = |n: String| {
        let n = n.trim().trim_matches(['[', ']']).to_lowercase();
        if !n.is_empty() && !names.contains(&n) && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '*' | '_')) {
            names.push(n);
        }
    };
    let host = crate::server::system_handlers::get_system_hostname();
    if !host.is_empty() && host != "localhost" {
        add(host.clone());
        if !host.contains('.') {
            add(format!("{host}.local"));
        }
    }
    add("localhost".into());
    add("127.0.0.1".into());
    add("::1".into());
    for ip in interface_addresses() {
        add(ip.to_string());
    }
    if let Ok(ip) = config.server.host.trim().parse::<IpAddr>() {
        if !ip.is_unspecified() {
            add(ip.to_string());
        }
    }
    let name = config.server.server_name.trim();
    if !name.is_empty() && !name.contains(char::is_whitespace) {
        add(name.into());
    }
    for extra in &config.server.tls_names {
        add(extra.clone());
    }
    names
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(path)
            .map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
        f.write_all(text.as_bytes()).map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, text).map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
        let _ = crate::win_perms::restrict_file_to_owner(path);
    }
    Ok(())
}

/// Makes a new certificate for this machine and saves it next to the database
pub fn make_self_signed(config: &crate::config::AppConfig) -> Result<SelfSignedInfo, String> {
    let names = wanted_names(config);
    let mut params = rcgen::CertificateParams::new(names.clone()).map_err(|e| format!("Cannot make a certificate: {e}"))?;
    let host = crate::server::system_handlers::get_system_hostname();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params.distinguished_name.push(rcgen::DnType::CommonName, if host.is_empty() { "Brum".to_string() } else { host });
    params.distinguished_name.push(rcgen::DnType::OrganizationName, "Brum (made by this machine)");
    let now = chrono::Utc::now();
    let ymd = |t: chrono::DateTime<chrono::Utc>| {
        use chrono::Datelike;
        rcgen::date_time_ymd(t.year(), t.month() as u8, t.day() as u8)
    };
    params.not_before = ymd(now - chrono::Duration::days(1));
    params.not_after = ymd(now + chrono::Duration::days(SELF_SIGNED_DAYS));
    params.is_ca = rcgen::IsCa::ExplicitNoCa;
    params.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    let key = rcgen::KeyPair::generate().map_err(|e| format!("Cannot make a key: {e}"))?;
    let cert = params.self_signed(&key).map_err(|e| format!("Cannot make a certificate: {e}"))?;

    let (cert_path, key_path, info_path) = self_signed_paths(config);
    if let Some(dir) = cert_path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Key first: a certificate without its key never becomes the one in use
    write_private(&key_path, &key.serialize_pem())?;
    std::fs::write(&cert_path, cert.pem()).map_err(|e| format!("Cannot write {}: {e}", cert_path.display()))?;
    let info = SelfSignedInfo {
        names,
        made_at: now.timestamp(),
        expires_at: not_after(cert.der().as_ref()).unwrap_or(now.timestamp() + SELF_SIGNED_DAYS * 86400),
    };
    let _ = std::fs::write(&info_path, serde_json::to_string_pretty(&info).unwrap_or_default());
    tracing::info!("Made a new HTTPS certificate for {} (fingerprint {})", info.names.join(", "), fingerprint(cert.der().as_ref()));
    Ok(info)
}

/// Brum's own certificate, made when there is none, it cannot be read, or it runs out soon
fn ensure_self_signed(config: &crate::config::AppConfig) -> Result<(PathBuf, PathBuf), String> {
    let (cert_path, key_path, _) = self_signed_paths(config);
    let usable = load(&cert_path, &key_path).is_ok()
        && first_certificate(&cert_path)
            .and_then(|der| not_after(&der))
            .is_some_and(|t| t - chrono::Utc::now().timestamp() > RENEW_WITHIN_DAYS * 86400);
    if !usable {
        if cert_path.exists() {
            tracing::warn!("Brum's HTTPS certificate runs out soon or cannot be read; making a new one. Browsers that trusted the old one ask again.");
        }
        make_self_signed(config)?;
    }
    Ok((cert_path, key_path))
}

/// Checks certificate settings before they are saved (the config.toml editor, Server
/// Settings), so a typo cannot stop the next start
pub fn check_settings(config: &crate::config::AppConfig) -> Result<(), String> {
    match Mode::of(config)? {
        Mode::Certificate => check_files(&config.server.tls_cert, &config.server.tls_key),
        _ => Ok(()),
    }
}

/// Checks that certificate files can be used
pub fn check_files(cert: &str, key: &str) -> Result<(), String> {
    let (cert, key) = (cert.trim(), key.trim());
    if cert.is_empty() || key.is_empty() {
        return Err("HTTPS with your own certificate needs both tls_cert (the certificate) and tls_key (its private key)".into());
    }
    load(&crate::config::expand_tilde_path(cert), &crate::config::expand_tilde_path(key)).map(|_| ())
}

/// Reads the HTTPS settings. `Ok(None)`: Brum serves plain http. An error stops the start, so
/// Brum never quietly falls back to plain http when HTTPS was asked for.
pub fn prepare(config: &crate::config::AppConfig) -> Result<Option<Arc<Tls>>, String> {
    let mode = Mode::of(config)?;
    if mode == Mode::Off {
        if !config.server.tls_cert.trim().is_empty() || !config.server.tls_key.trim().is_empty() {
            tracing::warn!("tls_cert / tls_key are set but https is \"off\"; set https = \"certificate\" to use them");
        }
        return Ok(None);
    }
    if config.server.standalone {
        tracing::info!("Desktop mode stays on http://localhost; the HTTPS settings are not used");
        return Ok(None);
    }
    let (cert_path, key_path) = match mode {
        Mode::SelfSigned => ensure_self_signed(config)?,
        _ => {
            check_files(&config.server.tls_cert, &config.server.tls_key)?;
            (crate::config::expand_tilde_path(config.server.tls_cert.trim()), crate::config::expand_tilde_path(config.server.tls_key.trim()))
        }
    };
    let certified = load(&cert_path, &key_path)?;
    check_key_permissions(&key_path);
    if let Some(der) = certified.cert.first() {
        let days = not_after(der.as_ref()).map(|t| (t - chrono::Utc::now().timestamp()) / 86400);
        tracing::info!("HTTPS certificate fingerprint (SHA-256): {}", fingerprint(der.as_ref()));
        match days {
            Some(d) if d < 0 => tracing::warn!("The HTTPS certificate {} has run out; browsers will refuse it", cert_path.display()),
            Some(d) if d < 14 => tracing::warn!("The HTTPS certificate {} runs out in {d} days", cert_path.display()),
            _ => {}
        }
    }
    let certificate = Arc::new(Certificate { current: RwLock::new(Arc::new(certified)) });
    let mut server_config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("HTTPS cannot start: {e}"))?
        .with_no_client_auth()
        .with_cert_resolver(certificate.clone());
    server_config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Some(Arc::new(Tls {
        acceptor: TlsAcceptor::from(Arc::new(server_config)),
        certificate,
        mode,
        cert_path,
        key_path,
        hsts: config.server.hsts,
    })))
}

/// The fingerprint of the certificate Brum serves when it starts with these settings (for
/// `brum join`, which runs without the server). None when HTTPS is off or not set up yet.
pub fn configured_fingerprint(config: &crate::config::AppConfig) -> Option<String> {
    if config.server.standalone {
        return None;
    }
    let path = match Mode::of(config).ok()? {
        Mode::Off => return None,
        Mode::SelfSigned => {
            ensure_self_signed(config).ok()?;
            self_signed_paths(config).0
        }
        Mode::Certificate => crate::config::expand_tilde_path(config.server.tls_cert.trim()),
    };
    first_certificate(&path).map(|der| fingerprint(&der))
}

impl Tls {
/// The certificate served right now (DER, the first of the chain)
pub fn served_certificate(&self) -> Option<Vec<u8>> {
    let current = self.certificate.current.read().ok()?;
    current.cert.first().map(|c| c.as_ref().to_vec())
}

/// The certificate chain served right now, as PEM (for devices that want to trust it)
pub fn served_certificate_pem(&self) -> Option<String> {
    let current = self.certificate.current.read().ok()?;
    let mut out = String::new();
    for c in current.cert.iter() {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(c.as_ref());
        out.push_str("-----BEGIN CERTIFICATE-----\n");
        for line in b64.as_bytes().chunks(64) {
            out.push_str(std::str::from_utf8(line).unwrap_or(""));
            out.push('\n');
        }
        out.push_str("-----END CERTIFICATE-----\n");
    }
    Some(out)
}

pub fn mode(&self) -> Mode {
    self.mode
}

pub fn cert_path(&self) -> &Path {
    &self.cert_path
}

/// Re-reads the certificate files now (after Brum made a new certificate)
pub fn reload_now(&self) -> Result<(), String> {
    let certified = load(&self.cert_path, &self.key_path)?;
    if let Ok(mut current) = self.certificate.current.write() {
        *current = Arc::new(certified);
    }
    Ok(())
}
}

/// Picks up renewed certificate files. A broken renewal (for example the key written a moment
/// after the certificate) keeps the old certificate until the files are right.
async fn watch_for_renewals(tls: Arc<Tls>) {
    let mut seen = (modified(&tls.cert_path), modified(&tls.key_path));
    let mut warned = false;
    loop {
        tokio::time::sleep(Duration::from_secs(RENEWAL_CHECK_SECS.load(Ordering::Relaxed))).await;
        let now = (modified(&tls.cert_path), modified(&tls.key_path));
        if now == seen {
            continue;
        }
        match load(&tls.cert_path, &tls.key_path) {
            Ok(certified) => {
                if let Ok(mut current) = tls.certificate.current.write() {
                    *current = Arc::new(certified);
                }
                tracing::info!("HTTPS certificate renewed from {}", tls.cert_path.display());
                seen = now;
                warned = false;
            }
            Err(e) if !warned => {
                tracing::warn!("The changed HTTPS certificate is not used yet: {}. The previous one stays in use.", e);
                warned = true;
            }
            Err(_) => {}
        }
    }
}

fn is_loopback(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(v6.is_loopback(), |v4| v4.is_loopback()),
    }
}

/// Serves the app on the listener: over HTTPS when `tls` is given, otherwise plain http as before.
/// Returns when `shutdown` completes.
pub async fn serve(
    listener: tokio::net::TcpListener,
    app: Router,
    tls: Option<Arc<Tls>>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let Some(tls) = tls else {
        // Plain http: a client's copy of the HTTPS mark is removed
        let app = app.layer(axum::middleware::map_request(|mut req: Request<Body>| async move {
            req.headers_mut().remove(SERVED_OVER_TLS);
            req
        }));
        return axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
            .with_graceful_shutdown(shutdown)
            .await;
    };
    tokio::spawn(watch_for_renewals(tls.clone()));
    tokio::pin!(shutdown);
    loop {
        let (stream, peer) = tokio::select! {
            _ = &mut shutdown => return Ok(()),
            accepted = listener.accept() => match accepted {
                Ok(pair) => pair,
                Err(e) => {
                    // Out of file handles and the like: wait a moment instead of spinning
                    tracing::debug!("Accepting a connection failed: {}", e);
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        let _ = stream.set_nodelay(true);
        tokio::spawn(handle_connection(stream, peer, app.clone(), tls.clone()));
    }
}

async fn handle_connection(stream: tokio::net::TcpStream, peer: SocketAddr, app: Router, tls: Arc<Tls>) {
    // The first byte tells HTTPS (a TLS handshake starts with 0x16) from plain http
    let mut first = [0u8; 1];
    match tokio::time::timeout(Duration::from_secs(30), stream.peek(&mut first)).await {
        Ok(Ok(1)) => {}
        _ => return,
    }
    if first[0] == 0x16 {
        let Ok(Ok(tls_stream)) = tokio::time::timeout(Duration::from_secs(30), tls.acceptor.accept(stream)).await else {
            return;
        };
        serve_app(TokioIo::new(tls_stream), peer, app, tls.clone(), true).await;
    } else if is_loopback(peer.ip()) {
        serve_app(TokioIo::new(stream), peer, app, tls.clone(), false).await;
    } else {
        serve_redirect(TokioIo::new(stream)).await;
    }
}

async fn serve_app<I>(io: TokioIo<I>, peer: SocketAddr, app: Router, tls: Arc<Tls>, over_tls: bool)
where
    I: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let hsts = over_tls && tls.hsts;
    let service = hyper::service::service_fn(move |mut req: Request<Incoming>| {
        let mut app = app.clone();
        let tls = tls.clone();
        async move {
            req.headers_mut().remove(SERVED_OVER_TLS);
            if over_tls {
                req.headers_mut().insert(SERVED_OVER_TLS, HeaderValue::from_static("1"));
            }
            req.extensions_mut().insert(ConnectInfo(peer));
            req.extensions_mut().insert(Serving(tls));
            let mut resp = app.call(req).await?;
            if hsts {
                resp.headers_mut().insert(header::STRICT_TRANSPORT_SECURITY, HeaderValue::from_static("max-age=31536000"));
            }
            Ok::<_, Infallible>(resp)
        }
    });
    let _ = hyper::server::conn::http1::Builder::new().serve_connection(io, service).with_upgrades().await;
}

/// The https address for a plain-http request, from its Host header
fn https_location(headers: &HeaderMap, uri: &axum::http::Uri) -> Option<String> {
    let host = headers.get(header::HOST)?.to_str().ok()?.trim();
    let ok = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']' | '_'));
    if !ok {
        return None;
    }
    let path = uri.path_and_query().map(|p| p.as_str()).unwrap_or("/");
    Some(format!("https://{host}{path}"))
}

async fn serve_redirect<I>(io: TokioIo<I>)
where
    I: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let service = hyper::service::service_fn(|req: Request<Incoming>| async move {
        let resp = match https_location(req.headers(), req.uri()) {
            // 308 keeps the method and body, so scripts that POST are sent on correctly too
            Some(location) => Response::builder()
                .status(StatusCode::PERMANENT_REDIRECT)
                .header(header::LOCATION, location)
                .body(Body::from("This Brum uses https.\n")),
            None => Response::builder().status(StatusCode::BAD_REQUEST).body(Body::from("This Brum uses https.\n")),
        };
        Ok::<_, Infallible>(resp.unwrap_or_default())
    });
    let _ = hyper::server::conn::http1::Builder::new().serve_connection(io, service).await;
}

#[cfg(test)]
#[path = "../../tests/support/test_certs.rs"]
mod test_certs;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_includes_mapped_addresses() {
        assert!(is_loopback("127.0.0.1".parse().unwrap()));
        assert!(is_loopback("::1".parse().unwrap()));
        assert!(is_loopback("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!is_loopback("192.168.1.5".parse().unwrap()));
        assert!(!is_loopback("::ffff:192.168.1.5".parse().unwrap()));
    }

    #[test]
    fn redirect_keeps_host_port_and_path() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_static("nas.local:3140"));
        let uri: axum::http::Uri = "/files?path=%2Fhome".parse().unwrap();
        assert_eq!(https_location(&h, &uri).unwrap(), "https://nas.local:3140/files?path=%2Fhome");
        h.insert(header::HOST, HeaderValue::from_static("[fe80::1]:3140"));
        assert_eq!(https_location(&h, &"/".parse().unwrap()).unwrap(), "https://[fe80::1]:3140/");
        h.insert(header::HOST, HeaderValue::from_static("evil.example/x"));
        assert!(https_location(&h, &uri).is_none());
        assert!(https_location(&HeaderMap::new(), &uri).is_none());
    }

    #[test]
    fn half_settings_are_refused() {
        let err = |c: &crate::config::AppConfig| prepare(c).err().unwrap_or_default();
        let mut config = crate::config::AppConfig::default();
        assert!(matches!(prepare(&config), Ok(None)));
        config.server.tls_cert = "/nowhere/cert.pem".into();
        // Files alone do not turn it on
        assert!(matches!(prepare(&config), Ok(None)));
        config.server.https = "certificate".into();
        assert!(err(&config).contains("both"));
        config.server.tls_key = "/nowhere/key.pem".into();
        assert!(err(&config).contains("Cannot read the certificate"));
        // Desktop mode stays on http
        config.server.standalone = true;
        assert!(matches!(prepare(&config), Ok(None)));
    }

    #[test]
    fn saved_settings_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        super::test_certs::write_test_certificates(dir.path());
        let f = |n: &str| dir.path().join(n).to_string_lossy().to_string();
        assert!(check_files("", "").is_err());
        assert!(check_files(&f("a-cert.pem"), &f("a-key.pem")).is_ok());
        assert!(check_files(&f("a-cert.pem"), "").unwrap_err().contains("both"));
        assert!(check_files(&f("a-cert.pem"), &f("b-key.pem")).unwrap_err().contains("does not belong"));
        assert!(check_files(&f("a-key.pem"), &f("a-key.pem")).unwrap_err().contains("No certificate"));
        assert!(check_files(&f("missing.pem"), &f("a-key.pem")).unwrap_err().contains("Cannot read"));
    }

    #[test]
    fn unknown_mode_is_refused() {
        let mut config = crate::config::AppConfig::default();
        config.server.https = "maybe".into();
        assert!(prepare(&config).err().unwrap_or_default().contains("not known"));
    }

    #[test]
    fn own_certificate_is_made_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = crate::config::AppConfig::default();
        config.server.database_path = dir.path().join("brum.db").to_string_lossy().to_string();
        config.server.tls_names = vec!["files.home.arpa".into(), "bad name".into()];
        config.server.https = "self-signed".into();
        let first = prepare(&config).unwrap().expect("https");
        let (cert, key, _) = self_signed_paths(&config);
        assert_eq!(first.cert_path, cert);
        let der = first_certificate(&cert).unwrap();
        let days = (not_after(&der).unwrap() - chrono::Utc::now().timestamp()) / 86400;
        assert!((820..=826).contains(&days), "{days}");
        let info = self_signed_info(&config).unwrap();
        assert!(info.names.contains(&"localhost".to_string()) && info.names.contains(&"127.0.0.1".to_string()));
        assert!(info.names.contains(&"files.home.arpa".to_string()) && !info.names.iter().any(|n| n.contains(' ')));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // A second start keeps the same certificate
        prepare(&config).unwrap();
        assert_eq!(first_certificate(&cert).unwrap(), der);
        // A broken file is replaced
        std::fs::write(&cert, "garbage").unwrap();
        prepare(&config).unwrap();
        assert_ne!(first_certificate(&cert).unwrap(), der);
    }

    #[test]
    fn expiry_is_read_from_certificates() {
        let dir = tempfile::tempdir().unwrap();
        super::test_certs::write_test_certificates(dir.path());
        let t = not_after(&first_certificate(&dir.path().join("a-cert.pem")).unwrap()).unwrap();
        // The test certificates last until 2126
        assert!(t > 4_000_000_000, "{t}");
        assert_eq!(der_time(0x17, b"491231235959Z"), Some(2524607999));
        assert_eq!(der_time(0x17, b"500101000000Z"), Some(-631152000));
        assert!(not_after(b"\x30\x03\x02\x01").is_none());
        assert_eq!(fingerprint(&[0, 255]).len(), 32 * 3 - 1);
    }

}
