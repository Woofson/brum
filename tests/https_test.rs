//! Brum serving HTTPS itself (#210 phase 1). The certificates are test-only (tests/fixtures/tls).

use brum::config::AppConfig;
use brum::start_background_server;
use reqwest::StatusCode;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::tempdir;

const ADMIN_PASS: &str = "AdminSecretPass123!";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tls").join(name)
}

fn config_in(dir: &Path, cert: &str, key: &str) -> AppConfig {
    let mut config = AppConfig::default();
    config.server.host = "127.0.0.1".to_string();
    config.server.port = 0;
    config.server.database_path = dir.join("brum_test.db").to_string_lossy().to_string();
    config.server.enable_auth = true;
    config.auth.default_admin_user = "admin".to_string();
    config.auth.default_admin_pass = ADMIN_PASS.to_string();
    config.plugins.directory = dir.join("plugins").to_string_lossy().to_string();
    config.plugins.user_directory = dir.join("user_plugins").to_string_lossy().to_string();
    // Copies, so the renewal test can replace them
    std::fs::copy(fixture(cert), dir.join("cert.pem")).unwrap();
    std::fs::copy(fixture(key), dir.join("key.pem")).unwrap();
    config.server.tls_cert = dir.join("cert.pem").to_string_lossy().to_string();
    config.server.tls_key = dir.join("key.pem").to_string_lossy().to_string();
    config
}

fn https_client() -> reqwest::Client {
    let ca = reqwest::Certificate::from_pem(&std::fs::read(fixture("ca.pem")).unwrap()).unwrap();
    reqwest::Client::builder()
        .add_root_certificate(ca)
        .tls_info(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

fn login_cookie(resp: &reqwest::Response) -> String {
    resp.headers().get_all("set-cookie").iter().filter_map(|v| v.to_str().ok())
        .find(|c| c.starts_with("brum_session_")).expect("login cookie").to_string()
}

async fn served_certificate(port: u16) -> Vec<u8> {
    // A new client each time, so a new connection shows the certificate in use now
    let resp = https_client().get(format!("https://localhost:{port}/api/health")).send().await.unwrap();
    resp.extensions().get::<reqwest::tls::TlsInfo>().and_then(|t| t.peer_certificate()).expect("certificate").to_vec()
}

fn der_of(name: &str) -> Vec<u8> {
    let pem = std::fs::read_to_string(fixture(name)).unwrap();
    let b64: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64).unwrap()
}

#[tokio::test]
async fn https_is_served_and_logins_are_secure() {
    let dir = tempdir().unwrap();
    let (port, _) = start_background_server(config_in(dir.path(), "a-cert.pem", "a-key.pem")).await.expect("starts with HTTPS");
    let c = https_client();

    let health = c.get(format!("https://localhost:{port}/api/health")).send().await.unwrap();
    assert_eq!(health.status(), StatusCode::OK);
    let login = c.post(format!("https://localhost:{port}/api/auth/login"))
        .json(&json!({ "username": "admin", "password": ADMIN_PASS })).send().await.unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    assert!(login_cookie(&login).contains("; Secure"), "cookie over https is Secure");

    // This machine itself may still use plain http (local tools, health checks)
    let plain = reqwest::Client::new();
    assert_eq!(plain.get(format!("http://127.0.0.1:{port}/api/health")).send().await.unwrap().status(), StatusCode::OK);
    // ...and cannot pretend it came over https
    let login = plain.post(format!("http://127.0.0.1:{port}/api/auth/login"))
        .header("x-brum-served-tls", "1")
        .json(&json!({ "username": "admin", "password": ADMIN_PASS })).send().await.unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    assert!(!login_cookie(&login).contains("Secure"), "plain http login is not marked as https");

    // HSTS is off unless asked for
    let health = c.get(format!("https://localhost:{port}/api/health")).send().await.unwrap();
    assert!(health.headers().get("strict-transport-security").is_none());
}

#[tokio::test]
async fn hsts_when_asked_for() {
    let dir = tempdir().unwrap();
    let mut config = config_in(dir.path(), "a-cert.pem", "a-key.pem");
    config.server.hsts = true;
    let (port, _) = start_background_server(config).await.unwrap();
    let health = https_client().get(format!("https://localhost:{port}/api/health")).send().await.unwrap();
    assert_eq!(health.headers().get("strict-transport-security").unwrap(), "max-age=31536000");
    // Never on plain http
    let plain = reqwest::get(format!("http://127.0.0.1:{port}/api/health")).await.unwrap();
    assert!(plain.headers().get("strict-transport-security").is_none());
}

#[tokio::test]
async fn renewed_certificates_are_picked_up_without_a_restart() {
    brum::server::tls::set_renewal_check_for_tests(Duration::from_secs(1));
    let dir = tempdir().unwrap();
    let (port, _) = start_background_server(config_in(dir.path(), "a-cert.pem", "a-key.pem")).await.unwrap();
    assert_eq!(served_certificate(port).await, der_of("a-cert.pem"));

    // A half-done renewal (new certificate, old key) keeps the old certificate
    tokio::time::sleep(Duration::from_millis(1100)).await;
    std::fs::copy(fixture("b-cert.pem"), dir.path().join("cert.pem")).unwrap();
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(served_certificate(port).await, der_of("a-cert.pem"));

    // Once the key is there too, the new certificate is used
    std::fs::copy(fixture("b-key.pem"), dir.path().join("key.pem")).unwrap();
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(served_certificate(port).await, der_of("b-cert.pem"));
}

#[tokio::test]
async fn a_wrong_key_stops_the_start() {
    let dir = tempdir().unwrap();
    let err = start_background_server(config_in(dir.path(), "a-cert.pem", "b-key.pem")).await.err().expect("refused");
    assert!(err.to_string().contains("does not belong"), "{err}");

    let dir = tempdir().unwrap();
    let mut config = config_in(dir.path(), "a-cert.pem", "a-key.pem");
    config.server.tls_key.clear();
    let err = start_background_server(config).await.err().expect("refused");
    assert!(err.to_string().contains("both"), "{err}");
}
