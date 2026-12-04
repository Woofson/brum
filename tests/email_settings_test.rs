//! #207 step 1: email settings in Server Settings and the admin's test email.
//! The settings apply at once (no restart), the mail password is stored encrypted and never
//! sent back, settings that cannot work are refused, and the test email really goes out
//! (to a small mail server inside the test).

use brum::config::AppConfig;
use brum::start_background_server;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tempfile::{tempdir, TempDir};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const ADMIN_PASS: &str = "AdminSecretPass123!";

fn config(dir: &TempDir) -> AppConfig {
    let mut c = AppConfig::default();
    c.server.host = "127.0.0.1".into();
    c.server.port = 0;
    c.server.database_path = dir.path().join("brum.db").to_string_lossy().to_string();
    c.server.enable_auth = true;
    c.server.jwt_secret = "email-settings-test-secret-0123456789abcdef".into();
    c.auth.default_admin_user = "admin".into();
    c.auth.default_admin_pass = ADMIN_PASS.into();
    c.plugins.directory = dir.path().join("plugins").to_string_lossy().to_string();
    c.plugins.user_directory = dir.path().join("uplugins").to_string_lossy().to_string();
    c
}

struct Brum {
    port: u16,
    token: String,
    c: reqwest::Client,
}

impl Brum {
    async fn start(cfg: AppConfig) -> Self {
        let (port, _) = start_background_server(cfg).await.unwrap();
        let c = reqwest::Client::new();
        let token = login(&c, port, "admin", ADMIN_PASS).await;
        Brum { port, token, c }
    }
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.port, path)
    }
    async fn settings(&self) -> Value {
        self.c.get(self.url("/api/admin/server-settings")).bearer_auth(&self.token).send().await.unwrap().json().await.unwrap()
    }
    async fn save(&self, changes: Value) -> (u16, Value) {
        let r = self.c.post(self.url("/api/admin/server-settings")).bearer_auth(&self.token).json(&json!({ "changes": changes })).send().await.unwrap();
        let st = r.status().as_u16();
        let text = r.text().await.unwrap();
        (st, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }
    async fn test_email(&self, token: &str, to: Option<&str>) -> (u16, String) {
        let r = self.c.post(self.url("/api/admin/email/test")).bearer_auth(token).json(&json!({ "to": to })).send().await.unwrap();
        (r.status().as_u16(), r.text().await.unwrap())
    }
}

async fn login(c: &reqwest::Client, port: u16, user: &str, pass: &str) -> String {
    let v: Value = c.post(format!("http://127.0.0.1:{port}/api/auth/login")).json(&json!({ "username": user, "password": pass })).send().await.unwrap().json().await.unwrap();
    v["token"].as_str().unwrap_or_else(|| panic!("{v}")).to_string()
}

fn setting<'a>(all: &'a Value, key: &str) -> &'a Value {
    all["settings"].as_array().unwrap().iter().find(|s| s["key"] == key).unwrap_or_else(|| panic!("no {key}"))
}

/// A tiny mail server that accepts one connection at a time and keeps what it was sent:
/// (the AUTH line, if any, and the message text).
async fn fake_mail_server() -> (u16, Arc<Mutex<Vec<(Option<String>, String)>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let got = Arc::new(Mutex::new(Vec::new()));
    let keep = got.clone();
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else { return };
            let keep = keep.clone();
            tokio::spawn(async move {
                let (r, mut w) = sock.into_split();
                let mut lines = BufReader::new(r).lines();
                let _ = w.write_all(b"220 test ESMTP\r\n").await;
                let (mut auth, mut data, mut in_data) = (None, String::new(), false);
                while let Ok(Some(line)) = lines.next_line().await {
                    if in_data {
                        if line == "." {
                            in_data = false;
                            keep.lock().unwrap().push((auth.clone(), std::mem::take(&mut data)));
                            let _ = w.write_all(b"250 queued\r\n").await;
                        } else {
                            data.push_str(&line);
                            data.push('\n');
                        }
                        continue;
                    }
                    let up = line.to_ascii_uppercase();
                    let reply: &[u8] = if up.starts_with("EHLO") {
                        b"250-test\r\n250 AUTH PLAIN LOGIN\r\n"
                    } else if up.starts_with("AUTH") {
                        auth = Some(line.clone());
                        b"235 ok\r\n"
                    } else if up.starts_with("DATA") {
                        in_data = true;
                        b"354 go\r\n"
                    } else if up.starts_with("QUIT") {
                        let _ = w.write_all(b"221 bye\r\n").await;
                        return;
                    } else {
                        b"250 ok\r\n"
                    };
                    let _ = w.write_all(reply).await;
                }
            });
        }
    });
    (port, got)
}

#[tokio::test]
async fn email_settings_apply_at_once_and_the_password_stays_secret() {
    let dir = tempdir().unwrap();
    let b = Brum::start(config(&dir)).await;

    // Off by default
    let all = b.settings().await;
    assert_eq!(setting(&all, "email.enabled")["value"], json!(false));
    assert_eq!(setting(&all, "email.port")["value"], json!(587));
    assert_eq!(setting(&all, "email.security")["value"], json!("starttls"));

    let (st, body) = b.save(json!({
        "email.enabled": true,
        "email.host": "smtp.example.com",
        "email.username": "brum@example.com",
        "email.password": "mail-pass-very-secret",
        "email.from_address": "brum@example.com",
        "email.public_url": "https://brum.example.com",
    })).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(body["restart_needed"], json!(false), "email needs no restart: {body}");

    let all = b.settings().await;
    assert_eq!(setting(&all, "email.password")["value"], json!("********"));
    assert!(!all.to_string().contains("mail-pass-very-secret"));
    for key in ["email.enabled", "email.host", "email.password", "email.public_url"] {
        assert_eq!(setting(&all, key)["restart_needed"], json!(false), "{key}");
    }

    // Not readable in the database file itself
    let conn = rusqlite::Connection::open(dir.path().join("brum.db")).unwrap();
    let stored: String = conn.query_row("SELECT value FROM server_settings WHERE key = 'config:email.password'", [], |r| r.get(0)).unwrap();
    assert!(!stored.contains("mail-pass-very-secret"), "{stored}");

    // Nor in the settings the page reads at start-up
    let cfg: Value = b.c.get(b.url("/api/config")).bearer_auth(&b.token).send().await.unwrap().json().await.unwrap_or(Value::Null);
    assert!(!cfg.to_string().contains("mail-pass-very-secret"));
}

#[tokio::test]
async fn email_settings_that_cannot_work_are_refused() {
    let dir = tempdir().unwrap();
    let b = Brum::start(config(&dir)).await;

    let (st, body) = b.save(json!({ "email.enabled": true, "email.host": "smtp.example.com" })).await;
    assert_eq!(st, 400, "switched on without a sender or public address: {body}");

    let (st, body) = b.save(json!({ "email.from_address": "not an address" })).await;
    assert_eq!(st, 400, "{body}");

    let (st, body) = b.save(json!({ "email.public_url": "brum.example.com" })).await;
    assert_eq!(st, 400, "public address without http(s): {body}");

    let (st, body) = b.save(json!({ "email.security": "ssl3" })).await;
    assert_eq!(st, 400, "{body}");

    let (st, body) = b.save(json!({ "email.username": "me@example.com" })).await;
    assert_eq!(st, 400, "username without a password: {body}");

    // Nothing of the refused saves stuck
    let all = b.settings().await;
    assert_eq!(setting(&all, "email.enabled")["value"], json!(false));
    assert_eq!(setting(&all, "email.host")["value"], json!(""));
}

#[tokio::test]
async fn the_test_email_goes_out_and_only_admins_can_send_it() {
    let dir = tempdir().unwrap();
    let b = Brum::start(config(&dir)).await;
    let (mail_port, got) = fake_mail_server().await;

    // Nothing saved yet
    let (st, body) = b.test_email(&b.token, Some("someone@example.com")).await;
    assert_eq!(st, 400, "{body}");

    let (st, body) = b.save(json!({
        "email.host": "127.0.0.1",
        "email.port": mail_port,
        "email.security": "none",
        "email.username": "mailuser",
        "email.password": "mailpass",
        "email.from_name": "Our Brum",
        "email.from_address": "brum@example.com",
    })).await;
    assert_eq!(st, 200, "{body}");

    // A normal user cannot send it
    let st = b.c.post(b.url("/api/auth/users")).bearer_auth(&b.token)
        .json(&json!({ "username": "dana", "password": "DanaSecretPass123!", "role": "user", "home_dir": dir.path() })).send().await.unwrap().status();
    assert_eq!(st.as_u16(), 200);
    let dana = login(&b.c, b.port, "dana", "DanaSecretPass123!").await;
    let (st, _) = b.test_email(&dana, Some("someone@example.com")).await;
    assert_eq!(st, 403);
    assert!(got.lock().unwrap().is_empty());

    // The admin can, and it arrives with the saved sign-in
    let (st, body) = b.test_email(&b.token, Some("someone@example.com")).await;
    assert_eq!(st, 200, "{body}");
    let mails = got.lock().unwrap().clone();
    assert_eq!(mails.len(), 1);
    let (auth, text) = &mails[0];
    assert!(auth.is_some(), "signed in at the mail server");
    assert!(text.contains("someone@example.com"), "{text}");
    assert!(text.contains("Our Brum"), "{text}");
    assert!(text.contains("Brum test email"), "{text}");
    assert!(text.contains("text/plain") && text.contains("text/html"), "{text}");

    // Without an address and without one on the account: asked for one
    let (st, body) = b.test_email(&b.token, None).await;
    assert_eq!(st, 400, "{body}");

    // A mail server that cannot be reached: the reason comes back
    let (st, _) = b.save(json!({ "email.port": 1 })).await;
    assert_eq!(st, 200);
    let (st, body) = b.test_email(&b.token, Some("someone@example.com")).await;
    assert_eq!(st, 502, "{body}");
    assert!(body.contains("Sending failed"), "{body}");
}
