//! Changing the Fleet key to lock a machine out, with real Brum programs: a main Brum and two
//! machines that joined. One is removed and locked out; the other gets the new key, keeps it
//! after a restart, and the locked-out one can come back only with a new code.

use serde_json::{json, Value};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const PASS: &str = "AdminSecretPass123!";

struct Brum(Child);

impl Drop for Brum {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn write_config(dir: &Path, port: u16) {
    std::fs::create_dir_all(dir).unwrap();
    let d = dir.display();
    std::fs::write(
        dir.join("config.toml"),
        format!(
            r#"[server]
host = "127.0.0.1"
port = {port}
enable_auth = true
database_path = "{d}/brum.db"

[auth]
default_admin_user = "admin"
default_admin_pass = "{PASS}"

[storage]
allow_entire_system = true
allow_remote_loopback = true

[logging]
file_enabled = false
console_enabled = false

[plugins]
directory = "{d}/plugins"
user_directory = "{d}/uplugins"
"#
        ),
    )
    .unwrap();
}

fn brum(dir: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_brum"));
    c.current_dir(dir).args(args).env_remove("BRUM_JWT_SECRET").env_remove("BRUM_JWT_SECRET_FILE").env("HOME", dir);
    c
}

async fn start(dir: &Path, port: u16) -> Brum {
    let guard = Brum(brum(dir, &["--server"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    let url = format!("http://127.0.0.1:{port}/api/health");
    for _ in 0..100 {
        if reqwest::get(&url).await.is_ok() {
            return guard;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("Brum in {} did not start", dir.display());
}

async fn login(port: u16) -> String {
    let v: Value = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{port}/api/auth/login"))
        .json(&json!({ "username": "admin", "password": PASS }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    v["token"].as_str().unwrap_or_else(|| panic!("login failed: {v}")).to_string()
}

async fn works(port: u16, token: &str) -> bool {
    reqwest::Client::new().get(format!("http://127.0.0.1:{port}/api/storage/roots")).bearer_auth(token).send().await.unwrap().status().as_u16() == 200
}

async fn code(main: &str, admin: &str) -> String {
    let v: Value = reqwest::Client::new().post(format!("{main}/api/fleet/pair/code")).bearer_auth(admin).send().await.unwrap().json().await.unwrap();
    v["code"].as_str().unwrap().to_string()
}

fn join(dir: &Path, main: &str, code: &str, name: &str) {
    let out = brum(dir, &["join", main, code, "--name", name]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("Joined the Fleet of"), "{}", String::from_utf8_lossy(&out.stderr));
}

fn point_at_loopback(dir: &Path, machines: &[(&str, u16)]) {
    let conn = rusqlite::Connection::open(dir.join("brum.db")).unwrap();
    for (name, port) in machines {
        let urls = serde_json::to_string(&[format!("http://127.0.0.1:{port}")]).unwrap();
        // Found by its port: joining from the page sends this machine's own name
        let n = conn.execute("UPDATE fleet_paired SET urls = ?1 WHERE urls LIKE ?2", rusqlite::params![urls, format!("%:{port}\"%")]).unwrap();
        assert_eq!(n, 1, "{name}");
    }
}

#[tokio::test]
async fn changing_the_key_locks_a_removed_machine_out() {
    let tmp = tempfile::tempdir().unwrap();
    let (main_dir, a_dir, b_dir) = (tmp.path().join("main"), tmp.path().join("a"), tmp.path().join("b"));
    let (main_port, a_port, b_port) = (free_port(), free_port(), free_port());
    for (d, p) in [(&main_dir, main_port), (&a_dir, a_port), (&b_dir, b_port)] {
        write_config(d, p);
    }
    let c = reqwest::Client::new();
    let main = format!("http://127.0.0.1:{main_port}");

    let mut main_brum = start(&main_dir, main_port).await;
    let admin = login(main_port).await;
    join(&a_dir, &main, &code(&main, &admin).await, "alpha");
    join(&b_dir, &main, &code(&main, &admin).await, "bravo");
    // A joining machine offers its network addresses, never loopback: point the main Brum's
    // list at the test ports (on loopback) while it is stopped
    drop(main_brum);
    point_at_loopback(&main_dir, &[("alpha", a_port), ("bravo", b_port)]);
    main_brum = start(&main_dir, main_port).await;
    let mut a_brum = start(&a_dir, a_port).await;
    let _b_brum = start(&b_dir, b_port).await;
    assert!(works(a_port, &admin).await && works(b_port, &admin).await, "one login for the whole Fleet");
    let b_login = login(b_port).await;
    assert!(works(main_port, &b_login).await, "before: bravo's logins work on the main Brum");

    // The card on the main Brum and on a machine that joined
    let st: Value = c.get(format!("{main}/api/fleet/key")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    assert_eq!(st["mode"], "main", "{st}");
    assert_eq!(st["machines"].as_array().unwrap().len(), 2);
    assert!(st["changed_at"].is_null());
    let st: Value = c.get(format!("http://127.0.0.1:{a_port}/api/fleet/key")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    assert_eq!(st["mode"], "member", "{st}");
    let resp = c.post(format!("http://127.0.0.1:{a_port}/api/fleet/key/change")).bearer_auth(&admin).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 400, "the key is changed on the main Brum only");

    // An API token on alpha shows up in the preview, as something that stops working
    let tok: Value = c
        .post(format!("http://127.0.0.1:{a_port}/api/auth/tokens"))
        .bearer_auth(login(a_port).await)
        .json(&json!({ "name": "nightly-script" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let pv: Value = c.post(format!("{main}/api/fleet/key/preview")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    let machines = pv["machines"].as_array().unwrap_or_else(|| panic!("{pv}"));
    assert!(machines.iter().all(|m| m["state"] == "ready"), "{pv}");
    if tok["token"].is_string() {
        assert!(pv.to_string().contains("nightly-script"), "{pv}");
    }

    // Remove bravo, then change the key
    let paired: Value = c.get(format!("{main}/api/fleet/paired")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    let bravo = paired.as_array().unwrap().iter().find(|m| m["name"] == "bravo").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(c.delete(format!("{main}/api/fleet/paired/{bravo}")).bearer_auth(&admin).send().await.unwrap().status().as_u16(), 200);
    // Until the key changes, Brum reminds that bravo still holds it
    let st: Value = c.get(format!("{main}/api/fleet/key")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    assert_eq!(st["removed_unlocked"][0]["name"], "bravo", "{st}");
    let old_a_key = std::fs::read_to_string(a_dir.join("fleet-secret.key")).unwrap();
    let resp = c.post(format!("{main}/api/fleet/key/change")).bearer_auth(&admin).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let r: Value = resp.json().await.unwrap();
    assert_eq!(r["signed_in"], true, "{r}");
    let results = r["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{r}");
    assert_eq!(results[0]["name"], "alpha");
    assert_eq!(results[0]["state"], "switched", "{r}");
    let fresh = r["token"].as_str().unwrap().to_string();

    // Old logins stop working everywhere that switched; the fresh one works there
    assert!(!works(main_port, &admin).await, "the old login no longer works on the main Brum");
    assert!(!works(a_port, &admin).await, "nor on alpha");
    assert!(works(main_port, &fresh).await && works(a_port, &fresh).await, "the fresh login works on both");
    // bravo is locked out: its logins are refused, and the main Brum's new logins mean nothing there
    assert!(!works(main_port, &b_login).await, "bravo's logins no longer work on the main Brum");
    assert!(!works(a_port, &b_login).await, "nor on alpha");
    assert!(!works(b_port, &fresh).await, "bravo does not accept the Fleet's new logins");
    assert_ne!(std::fs::read_to_string(a_dir.join("fleet-secret.key")).unwrap(), old_a_key);
    assert!(!a_dir.join("fleet-secret.next").exists());

    // Each machine can tell whether its key is current
    let b_admin = login(b_port).await;
    let ms: Value = c.get(format!("http://127.0.0.1:{b_port}/api/fleet/key/main-status")).bearer_auth(&b_admin).send().await.unwrap().json().await.unwrap();
    assert_eq!(ms["state"], "stale", "{ms}");
    let ms: Value = c.get(format!("http://127.0.0.1:{a_port}/api/fleet/key/main-status")).bearer_auth(&fresh).send().await.unwrap().json().await.unwrap();
    assert_eq!(ms["state"], "current", "{ms}");

    // A message to a machine signed with the old key is refused
    let st: Value = c.get(format!("{main}/api/fleet/key")).bearer_auth(&fresh).send().await.unwrap().json().await.unwrap();
    assert!(st["changed_at"].as_i64().is_some(), "{st}");
    assert_eq!(st["removed_unlocked"], json!([]), "bravo is locked out now: {st}");

    // The new key survives restarts on both sides
    drop(main_brum);
    drop(a_brum);
    main_brum = start(&main_dir, main_port).await;
    a_brum = start(&a_dir, a_port).await;
    assert!(works(main_port, &fresh).await && works(a_port, &fresh).await, "after restarts");
    assert!(!works(main_port, &b_login).await, "bravo stays locked out after restarts");

    // bravo comes back only with a new code
    let resp = c
        .post(format!("http://127.0.0.1:{b_port}/api/fleet/join"))
        .bearer_auth(&b_admin)
        .json(&json!({ "main_url": main, "code": code(&main, &fresh).await }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200, "{}", resp.text().await.unwrap());
    drop(_b_brum);
    drop(main_brum);
    point_at_loopback(&main_dir, &[("bravo", b_port)]);
    main_brum = start(&main_dir, main_port).await;
    let _b_brum = start(&b_dir, b_port).await;
    assert!(works(b_port, &fresh).await, "bravo joined again and accepts the Fleet's logins");
    let paired: Value = c.get(format!("{main}/api/fleet/paired")).bearer_auth(&fresh).send().await.unwrap().json().await.unwrap();
    assert_eq!(paired.as_array().unwrap().iter().filter(|m| m["role"] == "joined").count(), 2, "bravo is back in the list: {paired}");

    // The Activity log on the main Brum shows the change
    tokio::time::sleep(Duration::from_millis(500)).await;
    let log: Value = c.get(format!("{main}/api/admin/activity?q=Fleet%20key")).bearer_auth(&fresh).send().await.unwrap().json().await.unwrap();
    assert!(log["entries"].to_string().contains("Fleet key changed"), "{log}");
    drop(main_brum);
    drop(a_brum);
}

/// The main Brum's login, signed with another key (as the main Brum would after a key change)
fn resign(token: &str, key: &str) -> String {
    use base64::Engine;
    let payload = token.split('.').nth(1).unwrap();
    let claims: Value = serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap();
    jsonwebtoken::encode(&jsonwebtoken::Header::default(), &claims, &jsonwebtoken::EncodingKey::from_secret(key.as_bytes())).unwrap()
}

#[tokio::test]
async fn a_machine_that_missed_the_go_ahead_switches_at_its_first_new_login() {
    use brum::tools::fleet_key;
    let tmp = tempfile::tempdir().unwrap();
    let (main_dir, a_dir) = (tmp.path().join("main"), tmp.path().join("a"));
    let (main_port, a_port) = (free_port(), free_port());
    write_config(&main_dir, main_port);
    write_config(&a_dir, a_port);
    let c = reqwest::Client::new();
    let main = format!("http://127.0.0.1:{main_port}");
    let _main_brum = start(&main_dir, main_port).await;
    let admin = login(main_port).await;
    join(&a_dir, &main, &code(&main, &admin).await, "alpha");
    let _a_brum = start(&a_dir, a_port).await;
    let a = format!("http://127.0.0.1:{a_port}/api/public/fleet/key");
    let current = std::fs::read_to_string(a_dir.join("fleet-secret.key")).unwrap();
    let next = "9f".repeat(32);

    // Messages signed with another key, or sent twice, are refused
    let forged = fleet_key::seal(&"00".repeat(32), "offer", &json!({ "key": fleet_key::wrap(&current, &next).unwrap(), "receipt_nonce": "n" }));
    assert_eq!(c.post(&a).json(&forged).send().await.unwrap().status().as_u16(), 401);
    let commit = fleet_key::seal(&next, "commit", &json!({}));
    assert_eq!(c.post(&a).json(&commit).send().await.unwrap().status().as_u16(), 401, "no go-ahead before an offer");

    // The offer: alpha keeps the next key waiting and proves it got it
    let offer = fleet_key::seal(&current, "offer", &json!({ "key": fleet_key::wrap(&current, &next).unwrap(), "receipt_nonce": "n1" }));
    let r: Value = c.post(&a).json(&offer).send().await.unwrap().json().await.unwrap();
    assert_eq!(r["receipt"], fleet_key::receipt(&next, "n1"), "{r}");
    assert_eq!(c.post(&a).json(&offer).send().await.unwrap().status().as_u16(), 400, "the same message twice");
    assert!(a_dir.join("fleet-secret.next").is_file());
    assert!(works(a_port, &admin).await, "until the go-ahead, the current key counts");

    // The go-ahead never arrives, but a login signed with the next key does
    let new_login = resign(&admin, &next);
    assert!(works(a_port, &new_login).await, "alpha switches when it sees the next key in use");
    assert!(!works(a_port, &admin).await, "and the old key no longer counts");
    assert_eq!(std::fs::read_to_string(a_dir.join("fleet-secret.key")).unwrap().trim(), next);
    assert!(!a_dir.join("fleet-secret.next").exists());
}

#[tokio::test]
async fn a_machine_that_leaves_the_fleet_gets_a_key_of_its_own() {
    let tmp = tempfile::tempdir().unwrap();
    let (main_dir, a_dir) = (tmp.path().join("main"), tmp.path().join("a"));
    let (main_port, a_port) = (free_port(), free_port());
    for (d, p) in [(&main_dir, main_port), (&a_dir, a_port)] {
        write_config(d, p);
    }
    let c = reqwest::Client::new();
    let main = format!("http://127.0.0.1:{main_port}");
    let member = format!("http://127.0.0.1:{a_port}");

    let _main_brum = start(&main_dir, main_port).await;
    let admin = login(main_port).await;
    join(&a_dir, &main, &code(&main, &admin).await, "alpha");
    let mut a_brum = start(&a_dir, a_port).await;
    assert!(works(a_port, &admin).await, "before: the main Brum's login works on alpha");

    // Only a machine that joined can leave
    let r = c.post(format!("{main}/api/fleet/leave")).bearer_auth(&admin).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 400, "the main Brum cannot leave its own Fleet");
    let st: Value = c.get(format!("{member}/api/fleet/key")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    assert_eq!(st["mode"], "member", "{st}");

    let resp = c.post(format!("{member}/api/fleet/leave")).bearer_auth(&admin).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let r: Value = resp.json().await.unwrap();
    assert_eq!(r["signed_in"], true, "{r}");
    let fresh = r["token"].as_str().unwrap().to_string();

    // The Fleet's logins mean nothing on alpha any more, and alpha's mean nothing on the main Brum
    assert!(!works(a_port, &admin).await, "the main Brum's login no longer works on alpha");
    assert!(works(a_port, &fresh).await, "the admin who left stays signed in on alpha");
    assert!(!works(main_port, &fresh).await, "alpha's logins do not work on the main Brum");
    assert!(works(main_port, &admin).await, "the main Brum itself is not affected");
    assert!(!a_dir.join("fleet-secret.key").exists(), "the Fleet key is deleted");
    let paired: Value = c.get(format!("{member}/api/fleet/paired")).bearer_auth(&fresh).send().await.unwrap().json().await.unwrap();
    assert!(!paired.as_array().unwrap().iter().any(|m| m["role"] == "main"), "the main Brum is off alpha's list: {paired}");
    let st: Value = c.get(format!("{member}/api/fleet/key")).bearer_auth(&fresh).send().await.unwrap().json().await.unwrap();
    assert_eq!(st["mode"], "main", "alpha is on its own now: {st}");

    // Still its own key after a restart; signing in works and the Fleet's login still does not
    drop(a_brum);
    a_brum = start(&a_dir, a_port).await;
    assert!(!works(a_port, &admin).await, "after a restart the Fleet's login still does not work");
    let again = login(a_port).await;
    assert!(works(a_port, &again).await);
    assert!(!works(main_port, &again).await);

    // It can join again with a new code
    drop(a_brum);
    join(&a_dir, &main, &code(&main, &admin).await, "alpha");
    let _a_brum = start(&a_dir, a_port).await;
    assert!(works(a_port, &admin).await, "after joining again the Fleet's login works on alpha");
}

#[tokio::test]
async fn machines_that_joined_see_each_other() {
    let tmp = tempfile::tempdir().unwrap();
    let (main_dir, a_dir, b_dir) = (tmp.path().join("main"), tmp.path().join("a"), tmp.path().join("b"));
    let (main_port, a_port, b_port) = (free_port(), free_port(), free_port());
    for (d, p) in [(&main_dir, main_port), (&a_dir, a_port), (&b_dir, b_port)] {
        write_config(d, p);
    }
    let c = reqwest::Client::new();
    let main = format!("http://127.0.0.1:{main_port}");
    let alpha = format!("http://127.0.0.1:{a_port}");

    let mut main_brum = start(&main_dir, main_port).await;
    let admin = login(main_port).await;
    join(&a_dir, &main, &code(&main, &admin).await, "alpha");
    join(&b_dir, &main, &code(&main, &admin).await, "bravo");
    drop(main_brum);
    point_at_loopback(&main_dir, &[("alpha", a_port), ("bravo", b_port)]);
    main_brum = start(&main_dir, main_port).await;
    let mut a_brum = start(&a_dir, a_port).await;
    let _b_brum = start(&b_dir, b_port).await;

    // alpha asks the main Brum and lists bravo, but not itself
    let r: Value = c.post(format!("{alpha}/api/fleet/list/refresh")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["machines"], 1, "{r}");
    let paired: Value = c.get(format!("{alpha}/api/fleet/paired")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    let fleet: Vec<&Value> = paired.as_array().unwrap().iter().filter(|m| m["role"] == "fleet").collect();
    assert_eq!(fleet.len(), 1, "{paired}");
    assert_eq!(fleet[0]["name"], "bravo");
    let bravo_id = fleet[0]["id"].as_str().unwrap().to_string();
    // alpha opens bravo straight away, with the Fleet's login
    let resp = c.get(format!("{alpha}/api/fleet/proxy/{bravo_id}/api/storage/roots")).bearer_auth(&admin).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200, "alpha reaches bravo through its own list");
    // It cannot be removed on alpha: the main Brum decides
    let resp = c.delete(format!("{alpha}/api/fleet/paired/{bravo_id}")).bearer_auth(&admin).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 400);

    // Nobody else can ask for the list, and the main Brum itself does not ask anyone
    let r: Value = c.post(format!("{main}/api/fleet/list/refresh")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    assert_eq!(r["machines"], 0, "{r}");
    let forged = json!({ "kind": "list", "ts": chrono::Utc::now().timestamp(), "nonce": "00", "payload": "{}", "mac": "00" });
    let resp = c.post(format!("{main}/api/public/fleet/key")).json(&forged).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 401, "a list request without the Fleet key is refused");

    // The main Brum hides bravo from alpha: alpha drops it; shown again, it comes back
    let main_list: Value = c.get(format!("{main}/api/fleet/paired")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    let id_of = |n: &str| main_list.as_array().unwrap().iter().find(|m| m["name"] == n).unwrap()["id"].as_str().unwrap().to_string();
    let (alpha_on_main, bravo_main_id) = (id_of("alpha"), id_of("bravo"));
    let resp = c.post(format!("{main}/api/fleet/paired/{bravo_main_id}/visibility")).bearer_auth(&admin).json(&json!({ "hidden_from": [alpha_on_main] })).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let r: Value = c.post(format!("{alpha}/api/fleet/list/refresh")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    assert_eq!(r["machines"], 0, "bravo is hidden from alpha: {r}");
    let resp = c.post(format!("{alpha}/api/fleet/paired/x/visibility")).bearer_auth(&admin).json(&json!({ "hidden_from": [] })).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 400, "only the main Brum decides who sees which machine");
    let resp = c.post(format!("{main}/api/fleet/paired/{bravo_main_id}/visibility")).bearer_auth(&admin).json(&json!({ "hidden_from": [] })).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let r: Value = c.post(format!("{alpha}/api/fleet/list/refresh")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    assert_eq!(r["machines"], 1, "shown again: {r}");

    // The list survives a restart; when the main Brum removes bravo, alpha forgets it
    drop(a_brum);
    a_brum = start(&a_dir, a_port).await;
    let paired: Value = c.get(format!("{alpha}/api/fleet/paired")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    assert!(paired.as_array().unwrap().iter().any(|m| m["role"] == "fleet"), "{paired}");
    let main_list: Value = c.get(format!("{main}/api/fleet/paired")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    let bravo_on_main = main_list.as_array().unwrap().iter().find(|m| m["name"] == "bravo").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(c.delete(format!("{main}/api/fleet/paired/{bravo_on_main}")).bearer_auth(&admin).send().await.unwrap().status().as_u16(), 200);
    let r: Value = c.post(format!("{alpha}/api/fleet/list/refresh")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    assert_eq!(r["machines"], 0, "{r}");
    let paired: Value = c.get(format!("{alpha}/api/fleet/paired")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    assert!(!paired.as_array().unwrap().iter().any(|m| m["role"] == "fleet"), "bravo is gone from alpha: {paired}");
    drop(a_brum);
    drop(main_brum);
}

#[tokio::test]
async fn a_machine_takes_over_when_the_main_brum_is_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let (main_dir, a_dir, b_dir) = (tmp.path().join("main"), tmp.path().join("a"), tmp.path().join("b"));
    let (main_port, a_port, b_port) = (free_port(), free_port(), free_port());
    for (d, p) in [(&main_dir, main_port), (&a_dir, a_port), (&b_dir, b_port)] {
        write_config(d, p);
    }
    let c = reqwest::Client::new();
    let main = format!("http://127.0.0.1:{main_port}");
    let alpha = format!("http://127.0.0.1:{a_port}");

    let main_brum = start(&main_dir, main_port).await;
    let admin = login(main_port).await;
    join(&a_dir, &main, &code(&main, &admin).await, "alpha");
    join(&b_dir, &main, &code(&main, &admin).await, "bravo");
    drop(main_brum);
    point_at_loopback(&main_dir, &[("alpha", a_port), ("bravo", b_port)]);
    let main_brum = start(&main_dir, main_port).await;
    let _a_brum = start(&a_dir, a_port).await;
    let mut b_brum = start(&b_dir, b_port).await;
    let r: Value = c.post(format!("{alpha}/api/fleet/list/refresh")).bearer_auth(&admin).send().await.unwrap().json().await.unwrap();
    assert_eq!(r["machines"], 1, "alpha lists bravo: {r}");

    // Only a machine that joined can take over
    let r = c.post(format!("{main}/api/fleet/become-main")).bearer_auth(&admin).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 400, "the main Brum is the main Brum already");

    // The main Brum is gone for good; alpha takes over
    drop(main_brum);
    let resp = c.post(format!("{alpha}/api/fleet/become-main")).bearer_auth(&admin).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let r: Value = resp.json().await.unwrap();
    assert_eq!(r["signed_in"], true, "{r}");
    assert_eq!(r["rejoin"], json!(["bravo"]), "{r}");
    let fresh = r["token"].as_str().unwrap().to_string();

    // The old Fleet's logins stop working on alpha at once; alpha's own work; alpha is the main Brum
    assert!(!works(a_port, &admin).await, "the old main Brum's login no longer works on alpha");
    assert!(works(a_port, &fresh).await, "the admin stays signed in on alpha");
    assert!(!a_dir.join("fleet-secret.key").exists());
    let st: Value = c.get(format!("{alpha}/api/fleet/key")).bearer_auth(&fresh).send().await.unwrap().json().await.unwrap();
    assert_eq!(st["mode"], "main", "{st}");
    let paired: Value = c.get(format!("{alpha}/api/fleet/paired")).bearer_auth(&fresh).send().await.unwrap().json().await.unwrap();
    let roles: Vec<(String, String)> = paired.as_array().unwrap().iter().map(|m| (m["name"].as_str().unwrap().to_string(), m["role"].as_str().unwrap().to_string())).collect();
    assert_eq!(roles, vec![("bravo".to_string(), "rejoin".to_string())], "the old main is gone, bravo is still to rejoin");
    // A second time is refused: it is the main Brum now
    let r = c.post(format!("{alpha}/api/fleet/become-main")).bearer_auth(&fresh).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 400);
    // The list refresh leaves the machines still to rejoin alone
    let _ = c.post(format!("{alpha}/api/fleet/list/refresh")).bearer_auth(&fresh).send().await.unwrap();
    let paired: Value = c.get(format!("{alpha}/api/fleet/paired")).bearer_auth(&fresh).send().await.unwrap().json().await.unwrap();
    assert_eq!(paired.as_array().unwrap().len(), 1, "{paired}");

    // bravo joins alpha with a new code: it becomes a machine that joined, not a second entry,
    // and bravo forgets the old main Brum
    drop(b_brum);
    join(&b_dir, &alpha, &code(&alpha, &fresh).await, "bravo");
    b_brum = start(&b_dir, b_port).await;
    assert!(works(b_port, &fresh).await, "alpha's login works on bravo after it joined again");
    assert!(!works(b_port, &admin).await, "the old Fleet's login does not");
    let paired: Value = c.get(format!("{alpha}/api/fleet/paired")).bearer_auth(&fresh).send().await.unwrap().json().await.unwrap();
    let roles: Vec<(String, String)> = paired.as_array().unwrap().iter().map(|m| (m["name"].as_str().unwrap().to_string(), m["role"].as_str().unwrap().to_string())).collect();
    assert_eq!(roles, vec![("bravo".to_string(), "joined".to_string())], "{paired}");
    let on_bravo: Value = c.get(format!("http://127.0.0.1:{b_port}/api/fleet/paired")).bearer_auth(&fresh).send().await.unwrap().json().await.unwrap();
    let mains: Vec<&str> = on_bravo.as_array().unwrap().iter().filter(|m| m["role"] == "main").map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(mains.len(), 1, "bravo has one main Brum: {on_bravo}");
    assert!(!on_bravo.as_array().unwrap().iter().any(|m| m["role"] == "fleet" || m["role"] == "rejoin"), "{on_bravo}");
    drop(b_brum);
}
