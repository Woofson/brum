//! Two-factor authentication (#206 step 2)

use brum::auth::totp;
use brum::config::AppConfig;
use brum::start_background_server;
use reqwest::StatusCode;
use serde_json::{json, Value};
use tempfile::tempdir;

const ADMIN_PASS: &str = "AdminSecretPass123!";

async fn start() -> (String, tempfile::TempDir) {
    let dir = tempdir().expect("Failed to create tempdir");
    let mut config = AppConfig::default();
    config.server.host = "127.0.0.1".to_string();
    config.server.port = 0;
    config.server.database_path = dir.path().join("brum_test.db").to_string_lossy().to_string();
    config.storage.allow_entire_system = true;
    config.server.enable_auth = true;
    config.auth.default_admin_user = "admin".to_string();
    config.auth.default_admin_pass = ADMIN_PASS.to_string();
    config.plugins.directory = dir.path().join("plugins").to_string_lossy().to_string();
    config.plugins.user_directory = dir.path().join("user_plugins").to_string_lossy().to_string();
    let (port, _) = start_background_server(config).await.expect("Failed to start test server");
    (format!("http://127.0.0.1:{}", port), dir)
}

async fn post(c: &reqwest::Client, base: &str, path: &str, token: Option<&str>, body: Value) -> reqwest::Response {
    let mut r = c.post(format!("{base}{path}")).json(&body);
    if let Some(t) = token { r = r.bearer_auth(t); }
    r.send().await.unwrap()
}

async fn login_password(c: &reqwest::Client, base: &str) -> (StatusCode, Value, bool) {
    let resp = post(c, base, "/api/auth/login", None, json!({ "username": "admin", "password": ADMIN_PASS })).await;
    let status = resp.status();
    let cookie = resp.headers().get_all("set-cookie").iter().any(|v| v.to_str().unwrap_or("").contains("Max-Age"));
    (status, resp.json().await.unwrap_or(Value::Null), cookie)
}

/// Signs in, turns 2FA on; returns (login, secret, recovery codes)
async fn with_2fa(c: &reqwest::Client, base: &str) -> (String, String, Vec<String>) {
    let (_, body, _) = login_password(c, base).await;
    let token = body["token"].as_str().unwrap().to_string();
    let setup: Value = post(c, base, "/api/auth/2fa/setup", Some(&token), json!({})).await.json().await.unwrap();
    let secret = setup["secret"].as_str().unwrap().to_string();
    assert!(setup["qr_svg"].as_str().unwrap().contains("<svg"));
    assert!(setup["otpauth_uri"].as_str().unwrap().starts_with("otpauth://totp/Brum:admin%40"));
    let enabled = post(c, base, "/api/auth/2fa/enable", Some(&token), json!({ "code": totp::current_code(&secret).unwrap() })).await;
    assert_eq!(enabled.status(), StatusCode::OK);
    let enabled: Value = enabled.json().await.unwrap();
    let codes: Vec<String> = enabled["recovery_codes"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
    assert_eq!(codes.len(), 10);
    (token, secret, codes)
}

#[tokio::test]
async fn sign_in_asks_for_the_code() {
    let (base, _dir) = start().await;
    let c = reqwest::Client::new();

    // Without 2FA nothing changes
    let (status, body, _) = login_password(&c, &base).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["token"].is_string());
    let token = body["token"].as_str().unwrap().to_string();
    let st: Value = c.get(format!("{base}/api/auth/2fa")).bearer_auth(&token).send().await.unwrap().json().await.unwrap();
    assert_eq!(st, json!({ "available": true, "enabled": false, "recovery_codes_left": 0 }));

    // A wrong code at setup does not turn it on
    let setup: Value = post(&c, &base, "/api/auth/2fa/setup", Some(&token), json!({})).await.json().await.unwrap();
    assert!(setup["secret"].is_string());
    assert_eq!(post(&c, &base, "/api/auth/2fa/enable", Some(&token), json!({ "code": "000000" })).await.status(), StatusCode::UNAUTHORIZED);

    let (_, secret, codes) = with_2fa(&c, &base).await;

    // The right password alone gives no login and no cookie
    let (status, body, cookie) = login_password(&c, &base).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["two_factor_required"], true);
    assert!(body.get("token").is_none() && !cookie, "no login before the code");
    let challenge = body["challenge"].as_str().unwrap().to_string();

    // The code step can never be used as a login
    let as_login = c.get(format!("{base}/api/tasks")).bearer_auth(&challenge).send().await.unwrap();
    assert_eq!(as_login.status(), StatusCode::UNAUTHORIZED);

    // Wrong code, then the right one
    assert_eq!(post(&c, &base, "/api/auth/login/2fa", None, json!({ "challenge": challenge, "code": "123456" })).await.status(), StatusCode::UNAUTHORIZED);
    let code = totp::upcoming_code(&secret).unwrap();
    let ok = post(&c, &base, "/api/auth/login/2fa", None, json!({ "challenge": challenge, "code": code })).await;
    assert_eq!(ok.status(), StatusCode::OK);
    let ok: Value = ok.json().await.unwrap();
    let login = ok["token"].as_str().unwrap().to_string();
    assert_eq!(ok["user"]["username"], "admin");
    assert_eq!(c.get(format!("{base}/api/tasks")).bearer_auth(&login).send().await.unwrap().status(), StatusCode::OK);
    let me: Value = c.get(format!("{base}/api/auth/me")).bearer_auth(&login).send().await.unwrap().json().await.unwrap();
    assert_eq!(me["two_factor_enabled"], true);

    // The same code does not work twice
    let (_, body, _) = login_password(&c, &base).await;
    let challenge = body["challenge"].as_str().unwrap().to_string();
    assert_eq!(post(&c, &base, "/api/auth/login/2fa", None, json!({ "challenge": challenge, "code": code })).await.status(), StatusCode::UNAUTHORIZED);

    // A recovery code works once, typed loosely
    let loose = codes[0].to_uppercase().replace('-', " ");
    assert_eq!(post(&c, &base, "/api/auth/login/2fa", None, json!({ "challenge": challenge, "code": loose })).await.status(), StatusCode::OK);
    let (_, body, _) = login_password(&c, &base).await;
    let challenge = body["challenge"].as_str().unwrap().to_string();
    assert_eq!(post(&c, &base, "/api/auth/login/2fa", None, json!({ "challenge": challenge, "code": codes[0] })).await.status(), StatusCode::UNAUTHORIZED);
    let st: Value = c.get(format!("{base}/api/auth/2fa")).bearer_auth(&login).send().await.unwrap().json().await.unwrap();
    assert_eq!(st["recovery_codes_left"], 9);

    // A made-up step is refused
    assert_eq!(post(&c, &base, "/api/auth/login/2fa", None, json!({ "challenge": "not-a-challenge", "code": codes[1] })).await.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn guessing_codes_is_paused() {
    let (base, _dir) = start().await;
    let c = reqwest::Client::new();
    let (_, _, codes) = with_2fa(&c, &base).await;
    let (_, body, _) = login_password(&c, &base).await;
    let challenge = body["challenge"].as_str().unwrap().to_string();
    for _ in 0..5 {
        assert_eq!(post(&c, &base, "/api/auth/login/2fa", None, json!({ "challenge": challenge, "code": "111111" })).await.status(), StatusCode::UNAUTHORIZED);
    }
    // Even a good code waits now
    assert_eq!(post(&c, &base, "/api/auth/login/2fa", None, json!({ "challenge": challenge, "code": codes[0] })).await.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn turning_off_and_new_recovery_codes_need_password_and_code() {
    let (base, _dir) = start().await;
    let c = reqwest::Client::new();
    let (token, _, codes) = with_2fa(&c, &base).await;

    // New recovery codes: the old ones stop working
    assert_eq!(post(&c, &base, "/api/auth/2fa/recovery-codes", Some(&token), json!({ "password": "wrong-password", "code": codes[0] })).await.status(), StatusCode::UNAUTHORIZED);
    let renewed = post(&c, &base, "/api/auth/2fa/recovery-codes", Some(&token), json!({ "password": ADMIN_PASS, "code": codes[0] })).await;
    assert_eq!(renewed.status(), StatusCode::OK);
    let renewed: Value = renewed.json().await.unwrap();
    let fresh: Vec<String> = renewed["recovery_codes"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
    assert_eq!(fresh.len(), 10);
    assert_eq!(post(&c, &base, "/api/auth/2fa/disable", Some(&token), json!({ "password": ADMIN_PASS, "code": codes[1] })).await.status(), StatusCode::UNAUTHORIZED, "old codes are gone");

    // Turning off needs both
    assert_eq!(post(&c, &base, "/api/auth/2fa/disable", Some(&token), json!({ "password": ADMIN_PASS, "code": "" })).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(post(&c, &base, "/api/auth/2fa/disable", Some(&token), json!({ "password": ADMIN_PASS, "code": fresh[0] })).await.status(), StatusCode::OK);
    let (status, body, _) = login_password(&c, &base).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["token"].is_string(), "password alone works again");
}

#[tokio::test]
async fn unlocking_an_ended_login_asks_for_the_code() {
    let (base, _dir) = start().await;
    let c = reqwest::Client::new();
    let (token, _, codes) = with_2fa(&c, &base).await;

    // A locked login that still works unlocks with the password (a code on unlock is a later option)
    post(&c, &base, "/api/auth/lock", Some(&token), json!({})).await;
    assert_eq!(post(&c, &base, "/api/auth/unlock", Some(&token), json!({ "password": ADMIN_PASS })).await.status(), StatusCode::OK);

    // An ended login: unlocking is signing in again, so the code is needed
    post(&c, &base, "/api/auth/logout", Some(&token), json!({})).await;
    let no_code = post(&c, &base, "/api/auth/unlock", None, json!({ "password": ADMIN_PASS, "username": "admin" })).await;
    assert_eq!(no_code.status(), StatusCode::UNAUTHORIZED);
    let body: Value = no_code.json().await.unwrap();
    assert_eq!(body["code"], "two_factor_required");
    assert_eq!(post(&c, &base, "/api/auth/unlock", None, json!({ "password": ADMIN_PASS, "username": "admin", "code": "999999" })).await.status(), StatusCode::UNAUTHORIZED);
    let ok = post(&c, &base, "/api/auth/unlock", None, json!({ "password": ADMIN_PASS, "username": "admin", "code": codes[0] })).await;
    assert_eq!(ok.status(), StatusCode::OK);
    let ok: Value = ok.json().await.unwrap();
    let fresh = ok["token"].as_str().unwrap();
    assert_eq!(c.get(format!("{base}/api/tasks")).bearer_auth(fresh).send().await.unwrap().status(), StatusCode::OK);
}
