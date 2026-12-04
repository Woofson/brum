//! #207 step 4: confirmed email addresses (a 6-digit code), the admin's per-role rule (off,
//! remind, require), set-your-password links for new accounts, "email a link" from an admin,
//! and the admin's overview of accounts without an address.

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
        c.server.jwt_secret = "email-confirm-test-secret-0123456789abcdef".into();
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
            json!({ "username": name, "password": DANA_PASS, "role": "user", "home_dir": self._dir.path(), "must_change_password": false, "email": email })).await;
        assert_eq!(st, 200, "{body}");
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
    async fn get(&self, path: &str, token: &str) -> (u16, Value) {
        let resp = self.c.get(format!("{}{path}", self.base)).bearer_auth(token).send().await.unwrap();
        let st = resp.status().as_u16();
        let text = resp.text().await.unwrap();
        (st, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }
    async fn p(&self, path: &str, token: Option<&str>, body: Value) -> (u16, Value) {
        post(&self.c, format!("{}{path}", self.base), token, body).await
    }
    async fn login_full(&self, user: &str, pass: &str) -> Value {
        let (st, v) = self.p("/api/auth/login", None, json!({ "username": user, "password": pass })).await;
        assert_eq!(st, 200, "{v}");
        v
    }
    async fn set_rules(&self, rules: Value) {
        let (_, mut cur) = self.get("/api/auth/security-settings", &self.admin).await;
        cur["email_rules"] = rules;
        let (st, body) = self.p("/api/auth/security-settings", Some(&self.admin), cur).await;
        assert_eq!(st, 200, "{body}");
    }
}

/// The 6-digit code in the last message
fn code_in(mail: &str) -> String {
    let subject = mail.lines().find(|l| l.starts_with("Subject:")).expect("a subject");
    subject.trim_start_matches("Subject:").trim().chars().take(6).collect()
}

#[tokio::test]
async fn a_typed_address_counts_once_confirmed_with_the_code() {
    let b = Brum::start(true).await;
    b.add_user("erin", None).await;
    let t = login(&b.c, &b.base, "erin", DANA_PASS).await.unwrap();
    let (_, st) = b.get("/api/auth/email", &t).await;
    assert_eq!(st["confirmed"], json!(false));
    assert_eq!(st["rule"], json!("remind"), "Remind by default once email is on");

    // Typed in the profile: saved, but no reset links until confirmed
    let (s, body) = b.p("/api/auth/profile", Some(&t), json!({ "email": "erin@example.com" })).await;
    assert_eq!(s, 200, "{body}");
    let before = b.wait_mail(0).await.len();
    b.forgot("erin").await;
    assert_eq!(b.wait_mail(before).await.len(), before, "no link to an address nobody confirmed");

    // Ask for a code; a wrong one is refused, the right one confirms
    let (s, body) = b.p("/api/auth/email/code", Some(&t), json!({ "email": "erin@example.com" })).await;
    assert_eq!(s, 200, "{body}");
    let mails = b.wait_mail(before + 1).await;
    let mail = mails.last().unwrap();
    assert!(mail.contains("erin@example.com"));
    let code = code_in(mail);
    assert_eq!(code.len(), 6);
    assert!(code.chars().all(|c| c.is_ascii_digit()));
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let (s, _) = b.p("/api/auth/email/confirm", Some(&t), json!({ "code": wrong })).await;
    assert_eq!(s, 400);
    let (s, body) = b.p("/api/auth/email/confirm", Some(&t), json!({ "code": code })).await;
    assert_eq!(s, 200, "{body}");
    let (_, st) = b.get("/api/auth/email", &t).await;
    assert_eq!(st["confirmed"], json!(true));

    // Now "forgot password" works for it
    let n = b.wait_mail(0).await.len();
    b.forgot("erin").await;
    assert_eq!(b.wait_mail(n + 1).await.len(), n + 1);

    // Changing it again in the profile makes it unconfirmed again
    let (s, _) = b.p("/api/auth/profile", Some(&t), json!({ "email": "erin2@example.com" })).await;
    assert_eq!(s, 200);
    let (_, st) = b.get("/api/auth/email", &t).await;
    assert_eq!(st["confirmed"], json!(false));
}

#[tokio::test]
async fn too_many_wrong_codes_stop_the_code() {
    let b = Brum::start(true).await;
    b.add_user("erin", None).await;
    let t = login(&b.c, &b.base, "erin", DANA_PASS).await.unwrap();
    b.p("/api/auth/email/code", Some(&t), json!({ "email": "erin@example.com" })).await;
    let mails = b.wait_mail(1).await;
    let code = code_in(mails.last().unwrap());
    let wrong = if code == "000000" { "111111" } else { "000000" };
    for _ in 0..5 {
        b.p("/api/auth/email/confirm", Some(&t), json!({ "code": wrong })).await;
    }
    let (s, body) = b.p("/api/auth/email/confirm", Some(&t), json!({ "code": code })).await;
    assert_eq!(s, 400, "the right code no longer works after five wrong ones: {body}");
}

#[tokio::test]
async fn require_blocks_until_confirmed_remind_does_not() {
    let b = Brum::start(true).await;
    b.add_user("erin", None).await;

    // Remind (the default): asked, but nothing is blocked
    let v = b.login_full("erin", DANA_PASS).await;
    assert_eq!(v["email_ask"], json!("remind"));
    let t = v["token"].as_str().unwrap().to_string();
    let (_, body) = b.get("/api/fs/list?path=/", &t).await;
    assert_ne!(body["code"], json!("email_required"), "{body}");

    // dana's address was set by an admin: confirmed, never asked
    let v = b.login_full("dana", DANA_PASS).await;
    assert!(v.get("email_ask").is_none(), "{v}");

    // Require for standard users
    b.set_rules(json!({ "admin": "off", "user": "require", "readonly": "remind" })).await;
    let v = b.login_full("erin", DANA_PASS).await;
    assert_eq!(v["email_ask"], json!("require"));
    let t = v["token"].as_str().unwrap().to_string();
    let (s, body) = b.get("/api/fs/list?path=/", &t).await;
    assert_eq!(s, 403);
    assert_eq!(body["code"], json!("email_required"));
    let (s, _) = b.get("/api/auth/me", &t).await;
    assert_eq!(s, 200, "the page can still load the account");
    // The admin (rule off) is not blocked
    let (_, body) = b.get("/api/fs/list?path=/", &b.admin).await;
    assert_ne!(body["code"], json!("email_required"), "{body}");

    // Confirming lifts the block
    b.p("/api/auth/email/code", Some(&t), json!({ "email": "erin@example.com" })).await;
    let mails = b.wait_mail(1).await;
    let (s, body) = b.p("/api/auth/email/confirm", Some(&t), json!({ "code": code_in(mails.last().unwrap()) })).await;
    assert_eq!(s, 200, "{body}");
    let (_, body) = b.get("/api/fs/list?path=/", &t).await;
    assert_ne!(body["code"], json!("email_required"), "{body}");
}

#[tokio::test]
async fn without_email_nothing_is_asked_or_blocked() {
    let b = Brum::start(false).await;
    b.add_user("erin", None).await;
    b.set_rules(json!({ "admin": "require", "user": "require", "readonly": "require" })).await;
    let v = b.login_full("erin", DANA_PASS).await;
    assert!(v.get("email_ask").is_none(), "{v}");
    let t = v["token"].as_str().unwrap().to_string();
    let (_, body) = b.get("/api/fs/list?path=/", &t).await;
    assert_ne!(body["code"], json!("email_required"), "{body}");
}

#[tokio::test]
async fn a_new_account_can_be_made_with_a_link_instead_of_a_password() {
    let b = Brum::start(true).await;
    let n = b.wait_mail(0).await.len();
    let (s, body) = b.p("/api/auth/users", Some(&b.admin), json!({
        "username": "fay", "password": "", "role": "user", "home_dir": b._dir.path(),
        "email": "fay@example.com", "invite": true
    })).await;
    assert_eq!(s, 200, "{body}");
    let mails = b.wait_mail(n + 1).await;
    let mail = mails.last().unwrap();
    assert!(mail.contains("fay@example.com"));
    assert!(mail.contains("Choose your Brum password"));
    assert!(mail.contains("72 hours"));

    // Nobody can sign in before the link is used: nobody knows the password
    assert!(login(&b.c, &b.base, "fay", "").await.is_none());

    let token = token_in(mail);
    let check = b.check(&token).await;
    assert_eq!(check["valid"], json!(true));
    assert_eq!(check["invite"], json!(true));
    let (s, body) = b.complete(&token, NEW_PASS).await;
    assert_eq!(s, 200, "{body}");
    let v = b.login_full("fay", NEW_PASS).await;
    assert!(v.get("must_change_password").is_none(), "they just chose it: {v}");
    assert!(v.get("email_ask").is_none(), "the address came from the admin: {v}");
    // No "your password was changed" notice for choosing a first password
    assert_eq!(b.wait_mail(n + 1).await.len(), n + 1);

    // A link cannot be asked for without an address, nor without email set up
    let (s, _) = b.p("/api/auth/users", Some(&b.admin), json!({ "username": "gus", "password": "", "role": "user", "invite": true })).await;
    assert_eq!(s, 400);
    let other = Brum::start(false).await;
    let (s, _) = other.p("/api/auth/users", Some(&other.admin), json!({ "username": "gus", "password": "", "role": "user", "email": "gus@example.com", "invite": true })).await;
    assert_eq!(s, 400);
}

#[tokio::test]
async fn an_admin_link_keeps_the_old_password_until_used() {
    let b = Brum::start(true).await;
    let old_login = login(&b.c, &b.base, "dana", DANA_PASS).await.unwrap();
    let n = b.wait_mail(0).await.len();
    let (s, body) = b.p("/api/auth/users/dana/password-link", Some(&b.admin), json!({})).await;
    assert_eq!(s, 200, "{body}");
    let mails = b.wait_mail(n + 1).await;
    let mail = mails.last().unwrap().clone();
    assert!(mail.contains("Choose a new Brum password"));

    // Still works: the old password and the open login
    assert!(login(&b.c, &b.base, "dana", DANA_PASS).await.is_some());
    let (s, _) = b.get("/api/auth/me", &old_login).await;
    assert_eq!(s, 200);

    // Only admins send links
    let (s, _) = b.p("/api/auth/users/dana/password-link", Some(&old_login), json!({})).await;
    assert_eq!(s, 403);

    // Using it ends the logins and sends the notice
    let (s, body) = b.complete(&token_in(&mail), NEW_PASS).await;
    assert_eq!(s, 200, "{body}");
    assert!(login(&b.c, &b.base, "dana", DANA_PASS).await.is_none());
    let (s, _) = b.get("/api/auth/me", &old_login).await;
    assert_eq!(s, 401);
    let mails = b.wait_mail(n + 2).await;
    assert!(mails.last().unwrap().contains("Your Brum password was changed"));

    // Three an hour per account
    for _ in 0..3 {
        b.p("/api/auth/users/dana/password-link", Some(&b.admin), json!({})).await;
    }
    let (s, _) = b.p("/api/auth/users/dana/password-link", Some(&b.admin), json!({})).await;
    assert_eq!(s, 429);
}

#[tokio::test]
async fn no_admin_link_to_an_unconfirmed_address() {
    let b = Brum::start(true).await;
    b.add_user("erin", None).await;
    let t = login(&b.c, &b.base, "erin", DANA_PASS).await.unwrap();
    b.p("/api/auth/profile", Some(&t), json!({ "email": "erin@example.com" })).await;
    let (s, _) = b.p("/api/auth/users/erin/password-link", Some(&b.admin), json!({})).await;
    assert_eq!(s, 400);
}

#[tokio::test]
async fn the_admin_sees_who_lacks_an_address() {
    let b = Brum::start(true).await;
    b.add_user("erin", None).await;
    b.add_user("finn", None).await;
    let t = login(&b.c, &b.base, "finn", DANA_PASS).await.unwrap();
    b.p("/api/auth/profile", Some(&t), json!({ "email": "finn@example.com" })).await;
    let (s, d) = b.get("/api/admin/email/accounts", &b.admin).await;
    assert_eq!(s, 200, "{d}");
    assert_eq!(d["can_send"], json!(true));
    assert_eq!(d["ready"], json!(true));
    let without: Vec<&str> = d["without"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
    assert!(without.contains(&"erin") && without.contains(&"admin"), "{d}");
    assert!(!without.contains(&"dana"));
    assert_eq!(d["unconfirmed"], json!(["finn"]));
    assert!(d["confirmed"].as_array().unwrap().contains(&json!("dana")));
    let (s, _) = b.get("/api/admin/email/accounts", &t).await;
    assert_eq!(s, 403, "admins only");

    let off = Brum::start(false).await;
    let (_, d) = off.get("/api/admin/email/accounts", &off.admin).await;
    assert_eq!(d["can_send"], json!(false));
}

#[tokio::test]
async fn unknown_email_rules_are_refused() {
    let b = Brum::start(true).await;
    let (_, mut cur) = b.get("/api/auth/security-settings", &b.admin).await;
    cur["email_rules"] = json!({ "user": "always" });
    let (s, _) = b.p("/api/auth/security-settings", Some(&b.admin), cur.clone()).await;
    assert_eq!(s, 400);
    cur["email_rules"] = json!({ "wizard": "off" });
    let (s, _) = b.p("/api/auth/security-settings", Some(&b.admin), cur).await;
    assert_eq!(s, 400);
}

#[tokio::test]
async fn two_factor_setup_comes_before_the_email_address() {
    let b = Brum::start(true).await;
    b.add_user("erin", None).await;
    let (_, mut cur) = b.get("/api/auth/security-settings", &b.admin).await;
    cur["require_2fa_roles"] = json!(["user"]);
    cur["email_rules"] = json!({ "user": "require" });
    let (s, body) = b.p("/api/auth/security-settings", Some(&b.admin), cur).await;
    assert_eq!(s, 200, "{body}");
    let t = login(&b.c, &b.base, "erin", DANA_PASS).await.unwrap();
    let (s, body) = b.p("/api/auth/2fa/setup", Some(&t), json!({})).await;
    assert_ne!(body["code"], json!("email_required"), "{s} {body}");
    assert_eq!(s, 200, "{body}");
    let (_, body) = b.get("/api/fs/list?path=/", &t).await;
    assert_eq!(body["code"], json!("two_factor_setup_required"));
}
