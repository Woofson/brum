//! Brum serving HTTPS itself (#210 phase 1). The certificates are made while the tests run.

#[path = "support/test_certs.rs"]
mod test_certs;

use brum::config::AppConfig;
use brum::start_background_server;
use reqwest::StatusCode;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::tempdir;

const ADMIN_PASS: &str = "AdminSecretPass123!";

fn fixture(name: &str) -> PathBuf {
    test_certs::test_certificate(name)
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
    config.server.https = "certificate".to_string();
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

fn lenient_client() -> reqwest::Client {
    // Brum's own certificate is not trusted by anyone yet; the test compares fingerprints instead
    reqwest::Client::builder().danger_accept_invalid_certs(true).tls_info(true).build().unwrap()
}

async fn admin_login(c: &reqwest::Client, base: &str) -> String {
    let body: serde_json::Value = c.post(format!("{base}/api/auth/login"))
        .json(&json!({ "username": "admin", "password": ADMIN_PASS })).send().await.unwrap().json().await.unwrap();
    body["token"].as_str().unwrap().to_string()
}

fn fingerprint_of(der: &[u8]) -> String {
    brum::server::tls::fingerprint(der)
}

#[tokio::test]
async fn brums_own_certificate() {
    let dir = tempdir().unwrap();
    let mut config = config_in(dir.path(), "a-cert.pem", "a-key.pem");
    config.server.https = "self-signed".into();
    config.server.tls_cert.clear();
    config.server.tls_key.clear();
    let (port, _) = start_background_server(config).await.expect("starts with its own certificate");
    let base = format!("https://127.0.0.1:{port}");
    let c = lenient_client();

    let resp = c.get(format!("{base}/api/health")).send().await.unwrap();
    let served = resp.extensions().get::<reqwest::tls::TlsInfo>().and_then(|t| t.peer_certificate()).unwrap().to_vec();
    assert!(dir.path().join("brum-https-cert.pem").exists() && dir.path().join("brum-https-key.pem").exists());

    let token = admin_login(&c, &base).await;
    let status: serde_json::Value = c.get(format!("{base}/api/admin/https")).bearer_auth(&token).send().await.unwrap().json().await.unwrap();
    assert_eq!(status["serving"], true);
    assert_eq!(status["mode"], "self-signed");
    assert_eq!(status["this_page_https"], true);
    assert_eq!(status["fingerprint"], fingerprint_of(&served));
    assert!(status["self_signed"]["names"].as_array().unwrap().iter().any(|n| n == "127.0.0.1"));
    assert_eq!(status["self_signed"]["missing"], json!([]));

    // Anyone may download it (every browser gets it anyway); it is the one served
    let pem = c.get(format!("{base}/api/public/https-certificate")).send().await.unwrap().text().await.unwrap();
    assert!(pem.starts_with("-----BEGIN CERTIFICATE-----"));
    let b64: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    assert_eq!(base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64).unwrap(), served);

    // Regular users cannot see or change it
    c.post(format!("{base}/api/auth/users")).bearer_auth(&token)
        .json(&json!({ "username": "bob", "password": "BobsPassword123!", "role": "user", "must_change_password": false })).send().await.unwrap();
    let bob: serde_json::Value = c.post(format!("{base}/api/auth/login")).json(&json!({ "username": "bob", "password": "BobsPassword123!" })).send().await.unwrap().json().await.unwrap();
    let bob = bob["token"].as_str().unwrap();
    assert_eq!(c.get(format!("{base}/api/admin/https")).bearer_auth(bob).send().await.unwrap().status(), StatusCode::FORBIDDEN);
    assert_eq!(c.post(format!("{base}/api/admin/https/new-certificate")).bearer_auth(bob).send().await.unwrap().status(), StatusCode::FORBIDDEN);

    // A new certificate is used at once
    let made: serde_json::Value = c.post(format!("{base}/api/admin/https/new-certificate")).bearer_auth(&token).send().await.unwrap().json().await.unwrap();
    assert_ne!(made["fingerprint"], status["fingerprint"]);
    let fresh = lenient_client().get(format!("{base}/api/health")).send().await.unwrap();
    let now = fresh.extensions().get::<reqwest::tls::TlsInfo>().and_then(|t| t.peer_certificate()).unwrap().to_vec();
    assert_eq!(made["fingerprint"], fingerprint_of(&now));
}

#[tokio::test]
async fn server_settings_refuse_https_that_cannot_work() {
    let dir = tempdir().unwrap();
    let mut config = config_in(dir.path(), "a-cert.pem", "a-key.pem");
    config.server.https = "off".into();
    let (port, _) = start_background_server(config).await.unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let c = reqwest::Client::new();
    let token = admin_login(&c, &base).await;
    // With HTTPS off, a client cannot claim it came over https either
    let forged = c.post(format!("{base}/api/auth/login")).header("x-brum-served-tls", "1")
        .json(&json!({ "username": "admin", "password": ADMIN_PASS })).send().await.unwrap();
    assert!(!login_cookie(&forged).contains("Secure"));
    let status: serde_json::Value = c.get(format!("{base}/api/admin/https")).bearer_auth(&token).send().await.unwrap().json().await.unwrap();
    assert_eq!(status["serving"], false);
    assert_eq!(status["mode"], "off");
    assert_eq!(c.get(format!("{base}/api/public/https-certificate")).send().await.unwrap().status(), StatusCode::NOT_FOUND);

    let save = |changes: serde_json::Value| {
        let c = c.clone();
        let (base, token) = (base.clone(), token.clone());
        async move { c.post(format!("{base}/api/admin/server-settings")).bearer_auth(&token).json(&json!({ "changes": changes })).send().await.unwrap() }
    };
    let refused = save(json!({ "server.https": "certificate", "server.tls_cert": "/nowhere/cert.pem", "server.tls_key": "/nowhere/key.pem" })).await;
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    assert!(refused.text().await.unwrap().contains("Cannot read the certificate"));
    let wrong_pair = save(json!({ "server.https": "certificate", "server.tls_cert": fixture("a-cert.pem"), "server.tls_key": fixture("b-key.pem") })).await;
    assert_eq!(wrong_pair.status(), StatusCode::BAD_REQUEST);

    // Brum's own certificate always works; the change is tried out after the restart
    let ok = save(json!({ "server.https": "self-signed" })).await;
    let status = ok.status();
    let ok_text = ok.text().await.unwrap();
    assert_eq!(status, StatusCode::OK, "{ok_text}");
    let ok: serde_json::Value = serde_json::from_str(&ok_text).unwrap();
    let body = ok;
    assert_eq!(body["restart_needed"], true);
    assert_eq!(body["network_change"]["https"], true);

    // Making the certificate ahead of the restart is allowed now
    let made = c.post(format!("{base}/api/admin/https/new-certificate")).bearer_auth(&token).send().await.unwrap();
    assert_eq!(made.status(), StatusCode::OK);
    assert!(made.json::<serde_json::Value>().await.unwrap()["message"].as_str().unwrap().contains("after the restart"));
}
