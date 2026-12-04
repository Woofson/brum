//! HTTPS served by Brum itself (#210 phase 1: your own certificate files).
//!
//! With `server.tls_cert` and `server.tls_key` set, Brum answers HTTPS on its usual port. Plain
//! http on the same port is sent on to https, except from this machine itself (`localhost`),
//! which browsers already treat as secure and which local tools and health checks use.
//! Renewed certificate files (certbot, acme.sh, Tailscale) are picked up within a minute,
//! without a restart. A reverse proxy in front of Brum keeps working as before.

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
use std::convert::Infallible;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};
use tokio_rustls::TlsAcceptor;
use tower::Service;

/// Brum serves HTTPS itself (set once at start-up)
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Set by Brum on requests that came in over its own HTTPS. Any copy sent by a client is removed
/// first, so it cannot be faked.
const SERVED_OVER_TLS: &str = "x-brum-served-tls";

/// How often the certificate files are checked for renewals (seconds)
static RENEWAL_CHECK_SECS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(60);

/// Check for renewed certificate files more often (tests)
#[doc(hidden)]
pub fn set_renewal_check_for_tests(every: Duration) {
    RENEWAL_CHECK_SECS.store(every.as_secs().max(1), Ordering::Relaxed);
}

/// Whether this request reached Brum over Brum's own HTTPS
pub fn request_came_over_tls(headers: &HeaderMap) -> bool {
    ACTIVE.load(Ordering::Relaxed) && headers.contains_key(SERVED_OVER_TLS)
}

/// Whether Brum serves HTTPS itself
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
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

/// Checks certificate settings before they are saved (the config.toml editor), so a typo cannot
/// stop the next start
pub fn check_files(cert: &str, key: &str) -> Result<(), String> {
    let (cert, key) = (cert.trim(), key.trim());
    if cert.is_empty() && key.is_empty() {
        return Ok(());
    }
    if cert.is_empty() || key.is_empty() {
        return Err("HTTPS needs both tls_cert (the certificate) and tls_key (its private key); only one is set".into());
    }
    load(&crate::config::expand_tilde_path(cert), &crate::config::expand_tilde_path(key)).map(|_| ())
}

/// Reads the HTTPS settings. `Ok(None)`: Brum serves plain http. An error stops the start, so
/// Brum never quietly falls back to plain http when HTTPS was asked for.
pub fn prepare(config: &crate::config::AppConfig) -> Result<Option<Arc<Tls>>, String> {
    let cert = config.server.tls_cert.trim();
    let key = config.server.tls_key.trim();
    if cert.is_empty() && key.is_empty() {
        return Ok(None);
    }
    if cert.is_empty() || key.is_empty() {
        return Err("HTTPS needs both tls_cert (the certificate) and tls_key (its private key); only one is set".into());
    }
    if config.server.standalone {
        tracing::info!("Desktop mode stays on http://localhost; tls_cert and tls_key are not used");
        return Ok(None);
    }
    let cert_path = crate::config::expand_tilde_path(cert);
    let key_path = crate::config::expand_tilde_path(key);
    let certified = load(&cert_path, &key_path)?;
    check_key_permissions(&key_path);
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
        cert_path,
        key_path,
        hsts: config.server.hsts,
    })))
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
        return axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
            .with_graceful_shutdown(shutdown)
            .await;
    };
    ACTIVE.store(true, Ordering::Relaxed);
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
        serve_app(TokioIo::new(tls_stream), peer, app, true, tls.hsts).await;
    } else if is_loopback(peer.ip()) {
        serve_app(TokioIo::new(stream), peer, app, false, false).await;
    } else {
        serve_redirect(TokioIo::new(stream)).await;
    }
}

async fn serve_app<I>(io: TokioIo<I>, peer: SocketAddr, app: Router, over_tls: bool, hsts: bool)
where
    I: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let service = hyper::service::service_fn(move |mut req: Request<Incoming>| {
        let mut app = app.clone();
        async move {
            req.headers_mut().remove(SERVED_OVER_TLS);
            if over_tls {
                req.headers_mut().insert(SERVED_OVER_TLS, HeaderValue::from_static("1"));
            }
            req.extensions_mut().insert(ConnectInfo(peer));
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
        assert!(err(&config).contains("both"));
        config.server.tls_key = "/nowhere/key.pem".into();
        assert!(err(&config).contains("Cannot read the certificate"));
        // Desktop mode stays on http
        config.server.standalone = true;
        assert!(matches!(prepare(&config), Ok(None)));
    }

    #[test]
    fn saved_settings_are_checked() {
        let f = |n: &str| format!("{}/tests/fixtures/tls/{}", env!("CARGO_MANIFEST_DIR"), n);
        assert!(check_files("", "").is_ok());
        assert!(check_files(&f("a-cert.pem"), &f("a-key.pem")).is_ok());
        assert!(check_files(&f("a-cert.pem"), "").unwrap_err().contains("both"));
        assert!(check_files(&f("a-cert.pem"), &f("b-key.pem")).unwrap_err().contains("does not belong"));
        assert!(check_files(&f("a-key.pem"), &f("a-key.pem")).unwrap_err().contains("No certificate"));
        assert!(check_files(&f("missing.pem"), &f("a-key.pem")).unwrap_err().contains("Cannot read"));
    }

    #[test]
    fn a_forged_mark_does_not_count_without_tls() {
        let mut headers = HeaderMap::new();
        headers.insert(SERVED_OVER_TLS, HeaderValue::from_static("1"));
        if !active() {
            assert!(!request_came_over_tls(&headers));
        }
    }
}
