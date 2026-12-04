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
    assert_eq!(st, json!({ "available": true, "enabled": false, "recovery_codes_left": 0, "required": false, "remember_days": 0 }));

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

async fn set_rules(c: &reqwest::Client, base: &str, admin: &str, extra: Value) {
    let mut rules: Value = c.get(format!("{base}/api/auth/security-settings")).bearer_auth(admin).send().await.unwrap().json().await.unwrap();
    for (k, v) in extra.as_object().unwrap() {
        rules[k] = v.clone();
    }
    let resp = post(c, base, "/api/auth/security-settings", Some(admin), rules).await;
    assert_eq!(resp.status(), StatusCode::OK, "{:?}", resp.text().await);
}

async fn make_user(c: &reqwest::Client, base: &str, admin: &str, name: &str, role: &str) -> String {
    let created = post(c, base, "/api/auth/users", Some(admin), json!({ "username": name, "password": "UsersPassword123!", "role": role, "must_change_password": false })).await;
    assert!(created.status().is_success());
    let resp = post(c, base, "/api/auth/login", None, json!({ "username": name, "password": "UsersPassword123!" })).await;
    let body: Value = resp.json().await.unwrap();
    body["token"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn required_roles_set_it_up_first() {
    let (base, _dir) = start().await;
    let c = reqwest::Client::new();
    let (_, body, _) = login_password(&c, &base).await;
    let admin = body["token"].as_str().unwrap().to_string();
    let bob = make_user(&c, &base, &admin, "bob", "user").await;

    set_rules(&c, &base, &admin, json!({ "require_2fa_roles": ["user"] })).await;

    // Bob can only set it up now
    let refused = c.get(format!("{base}/api/tasks")).bearer_auth(&bob).send().await.unwrap();
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert_eq!(refused.json::<Value>().await.unwrap()["code"], "two_factor_setup_required");
    let me: Value = c.get(format!("{base}/api/auth/me")).bearer_auth(&bob).send().await.unwrap().json().await.unwrap();
    assert_eq!(me["two_factor_setup_required"], true);
    // A fresh sign-in says so too
    let login: Value = post(&c, &base, "/api/auth/login", None, json!({ "username": "bob", "password": "UsersPassword123!" })).await.json().await.unwrap();
    assert_eq!(login["two_factor_setup_required"], true);
    // The admin role is not affected
    assert_eq!(c.get(format!("{base}/api/tasks")).bearer_auth(&admin).send().await.unwrap().status(), StatusCode::OK);

    let setup: Value = post(&c, &base, "/api/auth/2fa/setup", Some(&bob), json!({})).await.json().await.unwrap();
    let secret = setup["secret"].as_str().unwrap().to_string();
    let on: Value = post(&c, &base, "/api/auth/2fa/enable", Some(&bob), json!({ "code": totp::current_code(&secret).unwrap() })).await.json().await.unwrap();
    let codes = on["recovery_codes"].as_array().unwrap().clone();
    assert_eq!(c.get(format!("{base}/api/tasks")).bearer_auth(&bob).send().await.unwrap().status(), StatusCode::OK);

    // It cannot be turned off while required
    let off = post(&c, &base, "/api/auth/2fa/disable", Some(&bob), json!({ "password": "UsersPassword123!", "code": codes[0] })).await;
    assert_eq!(off.status(), StatusCode::FORBIDDEN);

    // The admin sees who has it and who has not
    let accounts: Value = c.get(format!("{base}/api/auth/2fa/accounts")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    let bob_row = accounts["accounts"].as_array().unwrap().iter().find(|a| a["username"] == "bob").unwrap().clone();
    assert_eq!(bob_row["enabled"], true);
    assert_eq!(bob_row["required"], true);
    assert_eq!(accounts["without"], json!(["admin"]));
    // Regular users may not look
    assert_eq!(c.get(format!("{base}/api/auth/2fa/accounts")).bearer_auth(&bob).send().await.unwrap().status(), StatusCode::FORBIDDEN);

    // Admin reset (lost phone): 2FA off, logins end, set up again at the next sign-in
    let reset = post(&c, &base, "/api/auth/users/bob/2fa/reset", Some(&admin), json!({})).await;
    assert_eq!(reset.status(), StatusCode::OK);
    assert!(reset.json::<Value>().await.unwrap()["message"].as_str().unwrap().contains("set it up again"));
    assert_eq!(c.get(format!("{base}/api/tasks")).bearer_auth(&bob).send().await.unwrap().status(), StatusCode::UNAUTHORIZED);
    let login: Value = post(&c, &base, "/api/auth/login", None, json!({ "username": "bob", "password": "UsersPassword123!" })).await.json().await.unwrap();
    assert!(login["token"].is_string(), "no code asked after the reset");
    assert_eq!(login["two_factor_setup_required"], true);
}

#[tokio::test]
async fn code_on_unlock_when_the_admin_asks() {
    let (base, _dir) = start().await;
    let c = reqwest::Client::new();
    let (token, _, codes) = with_2fa(&c, &base).await;
    set_rules(&c, &base, &token, json!({ "lock_requires_2fa": true })).await;
    post(&c, &base, "/api/auth/lock", Some(&token), json!({})).await;
    let no_code = post(&c, &base, "/api/auth/unlock", Some(&token), json!({ "password": ADMIN_PASS })).await;
    assert_eq!(no_code.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(no_code.json::<Value>().await.unwrap()["code"], "two_factor_required");
    assert_eq!(c.get(format!("{base}/api/tasks")).bearer_auth(&token).send().await.unwrap().status(), StatusCode::LOCKED);
    let ok = post(&c, &base, "/api/auth/unlock", Some(&token), json!({ "password": ADMIN_PASS, "code": codes[0] })).await;
    assert_eq!(ok.status(), StatusCode::OK);
    assert_eq!(c.get(format!("{base}/api/tasks")).bearer_auth(&token).send().await.unwrap().status(), StatusCode::OK);
}

async fn login_with_device(c: &reqwest::Client, base: &str, device: Option<&str>) -> Value {
    let mut r = c.post(format!("{base}/api/auth/login")).json(&json!({ "username": "admin", "password": ADMIN_PASS }));
    if let Some(d) = device { r = r.header("Cookie", d); }
    r.send().await.unwrap().json().await.unwrap()
}

/// Signs in with a code and "remember"; returns (login, the device cookie as name=value)
async fn code_remember(c: &reqwest::Client, base: &str, challenge: &str, code: &str) -> (String, Option<String>) {
    let resp = post(c, base, "/api/auth/login/2fa", None, json!({ "challenge": challenge, "code": code, "remember": true })).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let cookie = resp.headers().get_all("set-cookie").iter().filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("brum_device_")).map(|v| v.to_string());
    if let Some(ref ck) = cookie {
        assert!(ck.contains("HttpOnly") && ck.contains("SameSite=Strict") && ck.contains("Max-Age=2592000"), "{ck}");
    }
    let body: Value = resp.json().await.unwrap();
    (body["token"].as_str().unwrap().to_string(), cookie.map(|ck| ck.split(';').next().unwrap().to_string()))
}

#[tokio::test]
async fn remembered_devices_skip_the_code() {
    let (base, _dir) = start().await;
    let c = reqwest::Client::new();
    let (token, _, codes) = with_2fa(&c, &base).await;

    // Off by default: ticking it does nothing
    let body = login_with_device(&c, &base, None).await;
    assert_eq!(body["remember_days"], 0);
    let (_, cookie) = code_remember(&c, &base, body["challenge"].as_str().unwrap(), &codes[0]).await;
    assert!(cookie.is_none());

    set_rules(&c, &base, &token, json!({ "remember_2fa_days": 30 })).await;
    let body = login_with_device(&c, &base, None).await;
    assert_eq!(body["remember_days"], 30);
    let (fresh, cookie) = code_remember(&c, &base, body["challenge"].as_str().unwrap(), &codes[1]).await;
    let cookie = cookie.expect("device cookie");

    // This browser now signs in with the password alone; another one still needs the code
    let body = login_with_device(&c, &base, Some(&cookie)).await;
    assert!(body["token"].is_string(), "remembered browser skips the code: {body}");
    assert_eq!(login_with_device(&c, &base, None).await["two_factor_required"], true);
    // A made-up key does not work
    let fake = format!("{}={}", cookie.split('=').next().unwrap(), "ab".repeat(32));
    assert_eq!(login_with_device(&c, &base, Some(&fake)).await["two_factor_required"], true);

    // The device list, and forgetting it
    let list: Value = c.get(format!("{base}/api/auth/2fa/devices")).bearer_auth(&fresh).send().await.unwrap().json().await.unwrap();
    let devices = list["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 1);
    let id = devices[0]["id"].as_i64().unwrap();
    assert_eq!(c.delete(format!("{base}/api/auth/2fa/devices/{id}")).bearer_auth(&fresh).send().await.unwrap().status(), StatusCode::OK);
    let body = login_with_device(&c, &base, Some(&cookie)).await;
    assert_eq!(body["two_factor_required"], true, "forgotten browser needs the code again");

    // Turning the setting off forgets every remembered browser
    let (_, cookie) = code_remember(&c, &base, body["challenge"].as_str().unwrap(), &codes[2]).await;
    let cookie = cookie.unwrap();
    assert!(login_with_device(&c, &base, Some(&cookie)).await["token"].is_string());
    set_rules(&c, &base, &fresh, json!({ "remember_2fa_days": 0 })).await;
    set_rules(&c, &base, &fresh, json!({ "remember_2fa_days": 30 })).await;
    assert_eq!(login_with_device(&c, &base, Some(&cookie)).await["two_factor_required"], true, "old browsers do not come back");

    // A remembered browser also skips the code on the lock screen
    set_rules(&c, &base, &fresh, json!({ "lock_requires_2fa": true })).await;
    let body = login_with_device(&c, &base, None).await;
    let (login, cookie) = code_remember(&c, &base, body["challenge"].as_str().unwrap(), &codes[3]).await;
    let cookie = cookie.unwrap();
    post(&c, &base, "/api/auth/lock", Some(&login), json!({})).await;
    let unlocked = c.post(format!("{base}/api/auth/unlock")).bearer_auth(&login).header("Cookie", &cookie)
        .json(&json!({ "password": ADMIN_PASS })).send().await.unwrap();
    assert_eq!(unlocked.status(), StatusCode::OK);
}
