//! Sign-in and locking rules enforced by the server (#206 step 1).
//! Idle timing itself is covered by the unit tests in src/auth/session.rs.

use brum::config::AppConfig;
use brum::start_background_server;
use reqwest::StatusCode;
use serde_json::json;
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

async fn login(client: &reqwest::Client, base: &str, user: &str, password: &str) -> String {
    let resp = client
        .post(format!("{}/api/auth/login", base))
        .json(&json!({ "username": user, "password": password }))
        .send().await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value = resp.json().await.unwrap();
    body["token"].as_str().unwrap().to_string()
}

async fn get(client: &reqwest::Client, base: &str, path: &str, token: &str) -> reqwest::Response {
    client.get(format!("{}{}", base, path)).bearer_auth(token).send().await.unwrap()
}

async fn post(client: &reqwest::Client, base: &str, path: &str, token: &str, body: serde_json::Value) -> reqwest::Response {
    client.post(format!("{}{}", base, path)).bearer_auth(token).json(&body).send().await.unwrap()
}

#[tokio::test]
async fn locked_login_can_only_unlock() {
    let (base, _dir) = start().await;
    let client = reqwest::Client::new();
    let other = login(&client, &base, "admin", ADMIN_PASS).await;
    let token = login(&client, &base, "admin", ADMIN_PASS).await;
    assert_eq!(get(&client, &base, "/api/tasks", &token).await.status(), StatusCode::OK);

    assert_eq!(post(&client, &base, "/api/auth/lock", &token, json!({})).await.status(), StatusCode::OK);

    // Everything else is refused with a clear code the page acts on
    let refused = get(&client, &base, "/api/tasks", &token).await;
    assert_eq!(refused.status(), StatusCode::LOCKED);
    let body: serde_json::Value = refused.json().await.unwrap();
    assert_eq!(body["code"], "session_locked");
    assert_eq!(get(&client, &base, "/api/fs/list?path=/", &token).await.status(), StatusCode::LOCKED);

    // The page can still learn who is locked
    let me = get(&client, &base, "/api/auth/me", &token).await;
    assert_eq!(me.status(), StatusCode::OK);
    let me: serde_json::Value = me.json().await.unwrap();
    assert_eq!(me["locked"], true);
    assert_eq!(me["session_rules"]["auto_lock_minutes"], 15);

    // Another login of the same account is not locked
    assert_eq!(get(&client, &base, "/api/tasks", &other).await.status(), StatusCode::OK);

    // A wrong password leaves it locked
    assert_eq!(post(&client, &base, "/api/auth/unlock", &token, json!({ "password": "wrong-password" })).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(get(&client, &base, "/api/tasks", &token).await.status(), StatusCode::LOCKED);

    // The right password unlocks the same login: no new one is made
    let unlocked = post(&client, &base, "/api/auth/unlock", &token, json!({ "password": ADMIN_PASS })).await;
    assert_eq!(unlocked.status(), StatusCode::OK);
    let body: serde_json::Value = unlocked.json().await.unwrap();
    assert_eq!(body["token"].as_str(), Some(token.as_str()), "unlocking keeps the login");
    assert_eq!(get(&client, &base, "/api/tasks", &token).await.status(), StatusCode::OK);
    let me: serde_json::Value = get(&client, &base, "/api/auth/me", &token).await.json().await.unwrap();
    assert_eq!(me["locked"], false);
}

#[tokio::test]
async fn locked_login_can_sign_out() {
    let (base, _dir) = start().await;
    let client = reqwest::Client::new();
    let token = login(&client, &base, "admin", ADMIN_PASS).await;
    post(&client, &base, "/api/auth/lock", &token, json!({})).await;
    assert_eq!(post(&client, &base, "/api/auth/logout", &token, json!({})).await.status(), StatusCode::OK);
    assert_eq!(get(&client, &base, "/api/tasks", &token).await.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn activity_is_reported_and_ignored_while_locked() {
    let (base, _dir) = start().await;
    let client = reqwest::Client::new();
    let token = login(&client, &base, "admin", ADMIN_PASS).await;
    assert_eq!(post(&client, &base, "/api/auth/activity", &token, json!({})).await.status(), StatusCode::OK);
    post(&client, &base, "/api/auth/lock", &token, json!({})).await;
    // Reporting activity does not unlock, and is not allowed while locked
    assert_eq!(post(&client, &base, "/api/auth/activity", &token, json!({})).await.status(), StatusCode::LOCKED);
    assert_eq!(get(&client, &base, "/api/tasks", &token).await.status(), StatusCode::LOCKED);
}

#[tokio::test]
async fn admins_change_the_rules_and_they_apply_at_once() {
    let (base, _dir) = start().await;
    let client = reqwest::Client::new();
    let admin = login(&client, &base, "admin", ADMIN_PASS).await;

    let rules: serde_json::Value = get(&client, &base, "/api/auth/security-settings", &admin).await.json().await.unwrap();
    assert_eq!(rules["login_hours"], 72);
    assert_eq!(rules["auto_lock_enabled"], true);
    assert_eq!(rules["session_timeout_hours"], 8);
    assert_eq!(rules["login_hours_from"], serde_json::Value::Null);

    // A regular user may read but not change them
    let created = post(&client, &base, "/api/auth/users", &admin, json!({
        "username": "bob", "password": "BobsPassword123!", "role": "user", "must_change_password": false
    })).await;
    assert!(created.status().is_success(), "create user: {}", created.status());
    let bob = login(&client, &base, "bob", "BobsPassword123!").await;
    let refused = post(&client, &base, "/api/auth/security-settings", &bob, json!({
        "login_hours": 1, "auto_lock_enabled": false, "auto_lock_minutes": 5, "session_timeout_hours": 0, "lock_prevented_by_tasks": false
    })).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);

    // Nonsense is refused
    let bad = post(&client, &base, "/api/auth/security-settings", &admin, json!({
        "login_hours": 0, "auto_lock_enabled": true, "auto_lock_minutes": 15, "session_timeout_hours": 8, "lock_prevented_by_tasks": true
    })).await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    let saved = post(&client, &base, "/api/auth/security-settings", &admin, json!({
        "login_hours": 24, "auto_lock_enabled": false, "auto_lock_minutes": 30, "session_timeout_hours": 0, "lock_prevented_by_tasks": false
    })).await;
    assert_eq!(saved.status(), StatusCode::OK);

    let rules: serde_json::Value = get(&client, &base, "/api/auth/security-settings", &admin).await.json().await.unwrap();
    assert_eq!(rules["login_hours"], 24);
    assert_eq!(rules["auto_lock_enabled"], false);
    assert_eq!(rules["auto_lock_minutes"], 30);
    assert_eq!(rules["session_timeout_hours"], 0);

    // A new sign-in already gets the new lifetime, without a restart
    let resp = client.post(format!("{}/api/auth/login", base))
        .json(&json!({ "username": "admin", "password": ADMIN_PASS }))
        .send().await.unwrap();
    let cookie = resp.headers().get_all("set-cookie").iter()
        .filter_map(|v| v.to_str().ok())
        .find(|c| c.contains("Max-Age"))
        .expect("login cookie")
        .to_string();
    assert!(cookie.contains("Max-Age=86400"), "cookie lasts 24 hours: {cookie}");

    // Server Settings knows the lifetime was saved in Brum
    let ss: serde_json::Value = get(&client, &base, "/api/admin/server-settings", &admin).await.json().await.unwrap();
    let entry = ss["settings"].as_array().expect("settings list").iter()
        .find(|s| s["key"] == "server.session_duration_hours").expect("setting listed").clone();
    assert_eq!(entry["value"], 24);
    assert_eq!(entry["restart_needed"], false);
}
