//! #207 step 2: "forgot password" by email for Brum's own accounts.
//! Same answer whether or not an account exists, a link that works once for 30 minutes and is
//! stored only as a hash, limits per account and address, every login ended, two-factor
//! sign-in still asked, and any password change cancelling open links.

use brum::auth::totp;
use brum::config::AppConfig;
use brum::start_background_server;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::{tempdir, TempDir};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const ADMIN_PASS: &str = "AdminSecretPass123!";
const DANA_PASS: &str = "DanaSecretPass123!";
const NEW_PASS: &str = "BrandNewDanaPass456!";

type Inbox = Arc<Mutex<Vec<String>>>;

/// A tiny mail server that keeps every message it is sent
async fn fake_mail_server() -> (u16, Inbox) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let inbox: Inbox = Arc::new(Mutex::new(Vec::new()));
    let keep = inbox.clone();
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else { return };
            let keep = keep.clone();
            tokio::spawn(async move {
                let (r, mut w) = sock.into_split();
                let mut lines = BufReader::new(r).lines();
                let _ = w.write_all(b"220 test ESMTP\r\n").await;
                let (mut data, mut in_data) = (String::new(), false);
                while let Ok(Some(line)) = lines.next_line().await {
                    if in_data {
                        if line == "." {
                            in_data = false;
                            keep.lock().unwrap().push(std::mem::take(&mut data));
                            let _ = w.write_all(b"250 queued\r\n").await;
                        } else {
                            data.push_str(&line);
                            data.push('\n');
                        }
                        continue;
                    }
                    let up = line.to_ascii_uppercase();
                    let reply: &[u8] = if up.starts_with("EHLO") {
                        b"250 test\r\n"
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
    (port, inbox)
}

struct Brum {
    base: String,
    admin: String,
    c: reqwest::Client,
    inbox: Inbox,
    _dir: TempDir,
}

async fn post(c: &reqwest::Client, url: String, token: Option<&str>, body: Value) -> (u16, Value) {
    let mut r = c.post(url).json(&body);
    if let Some(t) = token {
        r = r.bearer_auth(t);
    }
    let resp = r.send().await.unwrap();
    let st = resp.status().as_u16();
    let text = resp.text().await.unwrap();
    (st, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

impl Brum {
    /// A Brum with email set up (or not), and the account dana (dana@example.com)
    async fn start(with_email: bool) -> Self {
        let dir = tempdir().unwrap();
        let mut c = AppConfig::default();
        c.server.host = "127.0.0.1".into();
        c.server.port = 0;
        c.server.database_path = dir.path().join("brum.db").to_string_lossy().to_string();
        c.server.enable_auth = true;
        c.server.jwt_secret = "password-reset-test-secret-0123456789abcdef".into();
        c.auth.default_admin_user = "admin".into();
        c.auth.default_admin_pass = ADMIN_PASS.into();
        c.plugins.directory = dir.path().join("plugins").to_string_lossy().to_string();
        c.plugins.user_directory = dir.path().join("uplugins").to_string_lossy().to_string();
        let (mail_port, inbox) = fake_mail_server().await;
        let (port, _) = start_background_server(c).await.unwrap();
        let base = format!("http://127.0.0.1:{port}");
        let client = reqwest::Client::new();
        let admin = login(&client, &base, "admin", ADMIN_PASS).await.expect("admin signs in");
        if with_email {
            // Set up the way an admin does it: in Server Settings → Email
            let (st, body) = post(&client, format!("{base}/api/admin/server-settings"), Some(&admin), json!({ "changes": {
                "email.enabled": true,
                "email.host": "127.0.0.1",
                "email.port": mail_port,
                "email.security": "none",
                "email.from_address": "brum@example.com",
                "email.public_url": "https://brum.example.com/",
            } })).await;
            assert_eq!(st, 200, "{body}");
        }
        let b = Brum { base, admin, c: client, inbox, _dir: dir };
        b.add_user("dana", Some("dana@example.com")).await;
        b
    }

    async fn add_user(&self, name: &str, email: Option<&str>) {
        let (st, body) = post(&self.c, format!("{}/api/auth/users", self.base), Some(&self.admin),
            json!({ "username": name, "password": DANA_PASS, "role": "user", "home_dir": self._dir.path(), "must_change_password": false })).await;
        assert_eq!(st, 200, "{body}");
        if let Some(e) = email {
            let t = login(&self.c, &self.base, name, DANA_PASS).await.unwrap();
            let (st, body) = post(&self.c, format!("{}/api/auth/profile", self.base), Some(&t), json!({ "email": e })).await;
            assert_eq!(st, 200, "{body}");
        }
    }

    async fn forgot(&self, login: &str) -> (u16, Value) {
        post(&self.c, format!("{}/api/auth/password-reset/request", self.base), None, json!({ "login": login })).await
    }
    async fn check(&self, token: &str) -> Value {
        post(&self.c, format!("{}/api/auth/password-reset/check", self.base), None, json!({ "token": token })).await.1
    }
    async fn complete(&self, token: &str, password: &str) -> (u16, Value) {
        post(&self.c, format!("{}/api/auth/password-reset/complete", self.base), None, json!({ "token": token, "password": password })).await
    }

    /// Waits for the inbox to hold `n` messages (they are sent in the background)
    async fn wait_mail(&self, n: usize) -> Vec<String> {
        for _ in 0..100 {
            if self.inbox.lock().unwrap().len() >= n {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // Give a stray extra message the chance to arrive, so counts are exact
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.inbox.lock().unwrap().clone()
    }
}

/// The token of the last reset link in a message (the text may be quoted-printable)
fn token_in(mail: &str) -> String {
    let plain = mail.replace("=\n", "").replace("=3D", "=");
    let start = plain.rfind("#reset=").expect("a reset link") + "#reset=".len();
    plain[start..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect()
}

async fn login(c: &reqwest::Client, base: &str, user: &str, pass: &str) -> Option<String> {
    let (st, v) = post(c, format!("{base}/api/auth/login"), None, json!({ "username": user, "password": pass })).await;
    if st != 200 {
        return None;
    }
    v["token"].as_str().map(String::from)
}

#[tokio::test]
async fn without_email_there_is_no_forgot_password() {
    let b = Brum::start(false).await;
    let status: Value = b.c.get(format!("{}/api/auth/password-reset", b.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(status["available"], json!(false));
    let (st, _) = b.forgot("dana").await;
    assert_eq!(st, 404);
    assert!(b.wait_mail(0).await.is_empty());
}

#[tokio::test]
async fn a_reset_link_works_once_and_ends_every_login() {
    let b = Brum::start(true).await;
    let status: Value = b.c.get(format!("{}/api/auth/password-reset", b.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(status["available"], json!(true), "public, before sign-in");
    let old_login = login(&b.c, &b.base, "dana", DANA_PASS).await.unwrap();

    // The same answer for an account that exists and one that does not
    let (st_yes, yes) = b.forgot("dana").await;
    let (st_no, no) = b.forgot("nobody-here").await;
    assert_eq!((st_yes, st_no), (200, 200));
    assert_eq!(yes, no);

    let mails = b.wait_mail(1).await;
    assert_eq!(mails.len(), 1, "only the real account got an email");
    let mail = &mails[0];
    assert!(mail.contains("dana@example.com"));
    assert!(mail.contains("Reset your Brum password"));
    let plain = mail.replace("=\n", "").replace("=3D", "=");
    assert!(plain.contains("https://brum.example.com/#reset="), "link starts with the public address, secret after #");
    let token = token_in(mail);
    assert!(token.len() >= 43, "{token}");

    // Only a hash of the secret is in the database
    let db = rusqlite::Connection::open(b._dir.path().join("brum.db")).unwrap();
    let stored: String = db.query_row("SELECT token_hash FROM password_resets", [], |r| r.get(0)).unwrap();
    assert_ne!(stored, token);
    assert!(!stored.contains(&token));

    // The page can check it first
    let check = b.check(&token).await;
    assert_eq!(check["valid"], json!(true));
    assert_eq!(check["username"], json!("dana"));
    assert_eq!(b.check("made-up-token-made-up-token-made-up-token-xx").await["valid"], json!(false));

    // The usual password rules apply
    let (st, body) = b.complete(&token, "short").await;
    assert_eq!(st, 400, "{body}");
    let (st, body) = b.complete(&token, NEW_PASS).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(body["username"], json!("dana"));

    // Every login of the account ended
    let me = b.c.get(format!("{}/api/auth/me", b.base)).bearer_auth(&old_login).send().await.unwrap();
    assert_eq!(me.status().as_u16(), 401);

    // The link works once
    let (st, _) = b.complete(&token, "AnotherNewPass789!").await;
    assert_eq!(st, 400);
    assert_eq!(b.check(&token).await["valid"], json!(false));

    // The new password works, the old one does not
    assert!(login(&b.c, &b.base, "dana", NEW_PASS).await.is_some());
    assert!(login(&b.c, &b.base, "dana", DANA_PASS).await.is_none());
}

#[tokio::test]
async fn the_email_address_works_too_but_not_for_other_kinds_of_accounts() {
    let b = Brum::start(true).await;
    b.add_user("erik", Some("erik@example.com")).await;
    b.add_user("frida", None).await;
    b.add_user("gus", Some("gus@example.com")).await;
    b.add_user("hanna", Some("hanna@example.com")).await;
    let db = rusqlite::Connection::open(b._dir.path().join("brum.db")).unwrap();
    db.execute("UPDATE users SET is_disabled = 1 WHERE username = 'gus'", []).unwrap();
    db.execute("UPDATE users SET is_pam = 1 WHERE username = 'hanna'", []).unwrap();

    let first = b.forgot("ERIK@example.com").await;
    for who in ["frida", "gus", "gus@example.com", "hanna", "hanna@example.com"] {
        // (each account has its own limit, the address allows 10 requests an hour)
        assert_eq!(b.forgot(who).await, first, "same answer for {who}");
    }
    let mails = b.wait_mail(1).await;
    assert_eq!(mails.len(), 1, "no address, disabled and Windows accounts get nothing");
    assert!(mails[0].contains("erik@example.com"));
}

#[tokio::test]
async fn at_most_three_emails_per_account_an_hour() {
    let b = Brum::start(true).await;
    for _ in 0..5 {
        assert_eq!(b.forgot("dana").await.0, 200);
    }
    let mails = b.wait_mail(3).await;
    assert_eq!(mails.len(), 3);
    // Only the newest link works
    let tokens: Vec<String> = mails.iter().map(|m| token_in(m)).collect();
    let mut valid = 0;
    for t in &tokens {
        if b.check(t).await["valid"] == json!(true) {
            valid += 1;
        }
    }
    assert_eq!(valid, 1);
}

#[tokio::test]
async fn at_most_ten_requests_per_address_an_hour() {
    let b = Brum::start(true).await;
    for i in 0..10 {
        b.add_user(&format!("user{i}"), Some(&format!("user{i}@example.com"))).await;
    }
    for i in 0..10 {
        assert_eq!(b.forgot(&format!("user{i}")).await.0, 200);
    }
    // The 11th still gets the same answer but no email
    assert_eq!(b.forgot("dana").await.0, 200);
    let mails = b.wait_mail(10).await;
    assert_eq!(mails.len(), 10);
    assert!(!mails.iter().any(|m| m.contains("dana@example.com")));
}

#[tokio::test]
async fn any_password_change_cancels_open_links() {
    let b = Brum::start(true).await;
    b.forgot("dana").await;
    let token = token_in(&b.wait_mail(1).await[0]);
    assert_eq!(b.check(&token).await["valid"], json!(true));

    // An admin sets a new password: the link stops working
    let (st, body) = post(&b.c, format!("{}/api/auth/users/dana/password", b.base), Some(&b.admin),
        json!({ "mode": "set", "password": NEW_PASS, "must_change": false })).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(b.check(&token).await["valid"], json!(false));
    assert_eq!(b.complete(&token, "AnotherNewPass789!").await.0, 400);
}

#[tokio::test]
async fn two_factor_sign_in_still_applies_after_a_reset() {
    let b = Brum::start(true).await;
    let t = login(&b.c, &b.base, "dana", DANA_PASS).await.unwrap();
    let (_, setup) = post(&b.c, format!("{}/api/auth/2fa/setup", b.base), Some(&t), json!({})).await;
    let secret = setup["secret"].as_str().unwrap().to_string();
    let (st, body) = post(&b.c, format!("{}/api/auth/2fa/enable", b.base), Some(&t), json!({ "code": totp::current_code(&secret).unwrap() })).await;
    assert_eq!(st, 200, "{body}");

    b.forgot("dana").await;
    let token = token_in(&b.wait_mail(1).await[0]);
    assert_eq!(b.complete(&token, NEW_PASS).await.0, 200);

    // The right new password alone is not enough: the code is still asked
    let (st, body) = post(&b.c, format!("{}/api/auth/login", b.base), None, json!({ "username": "dana", "password": NEW_PASS })).await;
    assert_eq!(st, 200, "{body}");
    assert!(body["challenge"].is_string(), "asks for the code: {body}");
    assert!(body["token"].as_str().map(|s| s.is_empty()).unwrap_or(true), "no login yet: {body}");
}
