//! #207 step 3: security notices by email, the email address set by admins, and a notice to
//! the old address when it changes. Notices go out in the background and never hold up the
//! change itself.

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
        Self::start_with(with_email, None).await
    }

    /// `mail_port`: send to this port instead of the test's mail server (a broken one)
    async fn start_with(with_email: bool, mail_port_override: Option<u16>) -> Self {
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
                "email.port": mail_port_override.unwrap_or(mail_port),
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


impl Brum {
    async fn dana(&self) -> String {
        login(&self.c, &self.base, "dana", DANA_PASS).await.unwrap()
    }
    /// Messages sent to `to`, waiting for at least `n` of them
    async fn mail_to(&self, to: &str, n: usize) -> Vec<String> {
        for _ in 0..100 {
            if self.inbox.lock().unwrap().iter().filter(|m| m.to_lowercase().contains(&format!("to: {}", to.to_lowercase()))).count() >= n {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.inbox.lock().unwrap().iter().filter(|m| m.to_lowercase().contains(&format!("to: {}", to.to_lowercase()))).cloned().collect()
    }
    async fn admin_set_email(&self, user: &str, email: &str, token: &str) -> (u16, Value) {
        post(&self.c, format!("{}/api/auth/users/{user}", self.base), Some(token),
            json!({ "role": "user", "allowed_services": [], "home_dir": self._dir.path(), "email": email })).await
    }
}

fn plain(mail: &str) -> String {
    mail.replace("=\n", "").replace("=3D", "=")
}

#[tokio::test]
async fn changing_your_password_sends_a_notice() {
    let b = Brum::start(true).await;
    let t = b.dana().await;
    let (st, body) = post(&b.c, format!("{}/api/auth/password", b.base), Some(&t),
        json!({ "current_password": DANA_PASS, "new_password": NEW_PASS })).await;
    assert_eq!(st, 200, "{body}");
    let mails = b.mail_to("dana@example.com", 1).await;
    assert_eq!(mails.len(), 1);
    let m = plain(&mails[0]);
    assert!(m.contains("Your Brum password was changed"), "{m}");
    assert!(m.contains("The password was changed on your Brum account (dana)"), "{m}");
    assert!(m.contains("If this was you, there is nothing to do"), "{m}");
    assert!(m.contains("Brum: https://brum.example.com"), "{m}");
}

#[tokio::test]
async fn no_notice_without_email_or_without_an_address() {
    let b = Brum::start(false).await;
    let t = b.dana().await;
    let (st, _) = post(&b.c, format!("{}/api/auth/password", b.base), Some(&t),
        json!({ "current_password": DANA_PASS, "new_password": NEW_PASS })).await;
    assert_eq!(st, 200);
    assert!(b.wait_mail(0).await.is_empty(), "email is off");

    let b = Brum::start(true).await;
    b.add_user("frida", None).await;
    let t = login(&b.c, &b.base, "frida", DANA_PASS).await.unwrap();
    let (st, _) = post(&b.c, format!("{}/api/auth/password", b.base), Some(&t),
        json!({ "current_password": DANA_PASS, "new_password": NEW_PASS })).await;
    assert_eq!(st, 200);
    assert!(b.wait_mail(0).await.is_empty(), "frida has no address");
}

#[tokio::test]
async fn a_broken_mail_server_does_not_stop_the_change() {
    let b = Brum::start_with(true, Some(1)).await;
    let t = b.dana().await;
    let (st, body) = post(&b.c, format!("{}/api/auth/password", b.base), Some(&t),
        json!({ "current_password": DANA_PASS, "new_password": NEW_PASS })).await;
    assert_eq!(st, 200, "{body}");
    assert!(login(&b.c, &b.base, "dana", NEW_PASS).await.is_some());
}

#[tokio::test]
async fn admin_password_reset_and_link_reset_send_notices() {
    let b = Brum::start(true).await;
    let (st, body) = post(&b.c, format!("{}/api/auth/users/dana/password", b.base), Some(&b.admin),
        json!({ "mode": "set", "password": NEW_PASS, "must_change": false })).await;
    assert_eq!(st, 200, "{body}");
    let m = plain(&b.mail_to("dana@example.com", 1).await[0]);
    assert!(m.contains("An administrator reset the password"), "{m}");

    b.forgot("dana").await;
    let mails = b.mail_to("dana@example.com", 2).await;
    let token = token_in(&mails[1]);
    assert_eq!(b.complete(&token, "AnotherNewPass789!").await.0, 200);
    let mails = b.mail_to("dana@example.com", 3).await;
    assert_eq!(mails.len(), 3);
    assert!(plain(&mails[2]).contains("The password was reset with a link from an email"));
}

#[tokio::test]
async fn two_factor_changes_send_notices() {
    let b = Brum::start(true).await;
    let t = b.dana().await;
    let (_, setup) = post(&b.c, format!("{}/api/auth/2fa/setup", b.base), Some(&t), json!({})).await;
    let secret = setup["secret"].as_str().unwrap().to_string();
    let (st, body) = post(&b.c, format!("{}/api/auth/2fa/enable", b.base), Some(&t), json!({ "code": totp::current_code(&secret).unwrap() })).await;
    assert_eq!(st, 200, "{body}");
    let codes: Vec<String> = body["recovery_codes"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
    assert!(b.mail_to("dana@example.com", 0).await.is_empty(), "turning it on needs no notice");

    // New recovery codes (with a recovery code, so the time-based code is not used twice)
    let (st, body) = post(&b.c, format!("{}/api/auth/2fa/recovery-codes", b.base), Some(&t), json!({ "password": DANA_PASS, "code": codes[0] })).await;
    assert_eq!(st, 200, "{body}");
    let codes: Vec<String> = body["recovery_codes"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
    assert!(plain(&b.mail_to("dana@example.com", 1).await[0]).contains("New two-factor recovery codes were made"));

    // Turned off by dana
    let (st, body) = post(&b.c, format!("{}/api/auth/2fa/disable", b.base), Some(&t), json!({ "password": DANA_PASS, "code": codes[0] })).await;
    assert_eq!(st, 200, "{body}");
    let mails = b.mail_to("dana@example.com", 2).await;
    assert!(plain(&mails[1]).contains("Two-factor sign-in was turned off on your Brum account (dana)"), "{}", plain(&mails[1]));

    // Turned on again, then reset by an admin
    let t = b.dana().await;
    let (_, setup) = post(&b.c, format!("{}/api/auth/2fa/setup", b.base), Some(&t), json!({})).await;
    let secret = setup["secret"].as_str().unwrap().to_string();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (st, body) = post(&b.c, format!("{}/api/auth/2fa/enable", b.base), Some(&t), json!({ "code": totp::current_code(&secret).unwrap() })).await;
    assert_eq!(st, 200, "{body}");
    let (st, body) = post(&b.c, format!("{}/api/auth/users/dana/2fa/reset", b.base), Some(&b.admin), json!({})).await;
    assert_eq!(st, 200, "{body}");
    let mails = b.mail_to("dana@example.com", 3).await;
    assert!(plain(&mails[2]).contains("An administrator turned two-factor sign-in off"));
}

#[tokio::test]
async fn a_changed_address_tells_the_old_one() {
    let b = Brum::start(true).await;
    let t = b.dana().await;

    // The same address in other letters is no change
    let (st, _) = post(&b.c, format!("{}/api/auth/profile", b.base), Some(&t), json!({ "email": " DANA@example.com " })).await;
    assert_eq!(st, 200);
    assert!(b.mail_to("dana@example.com", 0).await.is_empty());

    // Not an address: refused, nothing changes
    let (st, _) = post(&b.c, format!("{}/api/auth/profile", b.base), Some(&t), json!({ "email": "not an address" })).await;
    assert_eq!(st, 400);

    let (st, _) = post(&b.c, format!("{}/api/auth/profile", b.base), Some(&t), json!({ "email": "dana.new@example.com" })).await;
    assert_eq!(st, 200);
    let old = b.mail_to("dana@example.com", 1).await;
    assert_eq!(old.len(), 1);
    let m = plain(&old[0]);
    assert!(m.contains("The email address of your Brum account was changed"), "{m}");
    assert!(!m.contains("dana.new@example.com"), "the new address is not told to the old one");
    assert!(b.mail_to("dana.new@example.com", 0).await.is_empty());
}

#[tokio::test]
async fn admins_can_set_an_address_and_users_cannot_set_others() {
    let b = Brum::start(true).await;
    b.add_user("frida", None).await;

    let (st, body) = b.admin_set_email("frida", "frida@example.com", &b.admin).await;
    assert_eq!(st, 200, "{body}");
    let users: Value = b.c.get(format!("{}/api/auth/users", b.base)).bearer_auth(&b.admin).send().await.unwrap().json().await.unwrap();
    let frida = users.as_array().unwrap().iter().find(|u| u["username"] == "frida").unwrap();
    assert_eq!(frida["email"], json!("frida@example.com"));
    assert!(b.mail_to("frida@example.com", 0).await.is_empty(), "a first address is no change to report");

    // "Forgot password" works for frida now
    b.forgot("frida").await;
    assert_eq!(b.mail_to("frida@example.com", 1).await.len(), 1);

    // An admin's change tells the old address
    let (st, _) = b.admin_set_email("dana", "dana2@example.com", &b.admin).await;
    assert_eq!(st, 200);
    assert!(plain(&b.mail_to("dana@example.com", 1).await[0]).contains("The email address of your Brum account was changed"));

    // A bad address changes nothing at all
    let (st, _) = post(&b.c, format!("{}/api/auth/users/dana", b.base), Some(&b.admin),
        json!({ "role": "readonly", "allowed_services": [], "home_dir": b._dir.path(), "email": "nope" })).await;
    assert_eq!(st, 400);
    let users: Value = b.c.get(format!("{}/api/auth/users", b.base)).bearer_auth(&b.admin).send().await.unwrap().json().await.unwrap();
    let dana = users.as_array().unwrap().iter().find(|u| u["username"] == "dana").unwrap();
    assert_eq!(dana["role"], json!("user"));
    assert_eq!(dana["email"], json!("dana2@example.com"));

    // A normal user cannot set someone else's address
    let t = login(&b.c, &b.base, "dana", DANA_PASS).await.unwrap();
    let (st, _) = b.admin_set_email("frida", "evil@example.com", &t).await;
    assert_eq!(st, 403);
}
