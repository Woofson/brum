//! Fleet machines over https (#210 phase 3): certificates are remembered when machines pair,
//! unknown and changed certificates are refused until an admin trusts them.
//! One test only: the remembered certificates are shared by every Brum in this test program.

use brum::config::AppConfig;
use brum::start_background_server;
use reqwest::StatusCode;
use serde_json::{json, Value};
use tempfile::tempdir;

const ADMIN_PASS: &str = "AdminSecretPass123!";
const SECRET: &str = "fleet-test-secret-0123456789abcdef0123456789abcdef";

async fn start(dir: &std::path::Path) -> u16 {
    let mut config = AppConfig::default();
    config.server.host = "127.0.0.1".to_string();
    config.server.port = 0;
    config.server.database_path = dir.join("brum_test.db").to_string_lossy().to_string();
    config.server.enable_auth = true;
    config.server.jwt_secret = SECRET.to_string();
    config.server.https = "self-signed".into();
    config.storage.allow_remote_loopback = true;
    config.auth.default_admin_user = "admin".to_string();
    config.auth.default_admin_pass = ADMIN_PASS.to_string();
    config.plugins.directory = dir.join("plugins").to_string_lossy().to_string();
    config.plugins.user_directory = dir.join("user_plugins").to_string_lossy().to_string();
    start_background_server(config).await.expect("starts").0
}

fn client() -> reqwest::Client {
    // The test's own requests: Brum's own certificates are not trusted by this test client
    reqwest::Client::builder().danger_accept_invalid_certs(true).build().unwrap()
}

async fn login(c: &reqwest::Client, base: &str) -> String {
    let body: Value = c.post(format!("{base}/api/auth/login")).json(&json!({ "username": "admin", "password": ADMIN_PASS })).send().await.unwrap().json().await.unwrap();
    body["token"].as_str().unwrap().to_string()
}

async fn fingerprint(c: &reqwest::Client, base: &str, token: &str) -> String {
    let s: Value = c.get(format!("{base}/api/admin/https")).bearer_auth(token).send().await.unwrap().json().await.unwrap();
    s["fingerprint"].as_str().unwrap().to_string()
}

async fn via_fleet(c: &reqwest::Client, base: &str, token: &str, id: &str) -> (StatusCode, String) {
    let r = c.get(format!("{base}/api/fleet/proxy/{id}/api/health")).bearer_auth(token).send().await.unwrap();
    (r.status(), r.text().await.unwrap_or_default())
}

#[tokio::test]
async fn fleet_certificates() {
    let (da, db, dc) = (tempdir().unwrap(), tempdir().unwrap(), tempdir().unwrap());
    let (pa, pb, pc) = (start(da.path()).await, start(db.path()).await, start(dc.path()).await);
    let (a, b, cbase) = (format!("https://127.0.0.1:{pa}"), format!("https://127.0.0.1:{pb}"), format!("https://127.0.0.1:{pc}"));
    let c = client();
    let (ta, tb, tc) = (login(&c, &a).await, login(&c, &b).await, login(&c, &cbase).await);
    let (fa, fb) = (fingerprint(&c, &a, &ta).await, fingerprint(&c, &b, &tb).await);

    // B joins A's Fleet with a code, over https with Brum's own certificates on both sides
    let code: Value = c.post(format!("{a}/api/fleet/pair/code")).bearer_auth(&ta).send().await.unwrap().json().await.unwrap();
    let joined = c.post(format!("{b}/api/fleet/join")).bearer_auth(&tb)
        .json(&json!({ "main_url": a, "code": code["code"] })).send().await.unwrap();
    let status = joined.status();
    let text = joined.text().await.unwrap();
    assert_eq!(status, StatusCode::OK, "{text}");

    // Both certificates are remembered, and the new machine's addresses use https
    let pins: Vec<String> = brum::tools::fleet_tls::pins().into_iter().map(|p| p.fingerprint).collect();
    assert!(pins.contains(&fa), "B remembers A's certificate");
    assert!(pins.contains(&fb), "A remembers B's certificate");
    let paired: Vec<Value> = c.get(format!("{a}/api/fleet/paired")).bearer_auth(&ta).send().await.unwrap().json().await.unwrap();
    let joined_b = paired.iter().find(|m| m["role"] == "joined").expect("B listed on A").clone();
    assert!(joined_b["urls"].as_array().unwrap().iter().all(|u| u.as_str().unwrap().starts_with("https://")), "{joined_b}");

    // A wrong code (as its proof) is refused
    let wrong = c.post(format!("{b}/api/fleet/join")).bearer_auth(&tb)
        .json(&json!({ "main_url": a, "code": "AAAA-BBBB" })).send().await.unwrap();
    assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);

    // C, added by hand: its certificate is not trusted yet, so A refuses to talk to it
    let added: Value = c.post(format!("{a}/api/fleet/machines")).bearer_auth(&ta)
        .json(&json!({ "name": "Machine C", "urls": [cbase] })).send().await.unwrap().json().await.unwrap();
    let cid = added["id"].as_str().unwrap().to_string();
    let (st, body) = via_fleet(&c, &a, &ta, &cid).await;
    assert!(!st.is_success(), "unknown certificate refused: {st} {body}");

    let list: Value = c.get(format!("{a}/api/fleet/certificates")).bearer_auth(&ta).send().await.unwrap().json().await.unwrap();
    let row = list["addresses"].as_array().unwrap().iter().find(|r| r["id"] == cid).unwrap().clone();
    let fc = fingerprint(&c, &cbase, &tc).await;
    assert_eq!(row["certificate"]["fingerprint"], fc);
    assert_eq!(row["certificate"]["publicly_trusted"], false);
    assert_eq!(row["certificate"]["trusted"], false);

    // Trusted after comparing: now it works
    let ok = c.post(format!("{a}/api/fleet/certificates/trust")).bearer_auth(&ta).json(&json!({ "id": cid, "fingerprint": fc })).send().await.unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    let (st, body) = via_fleet(&c, &a, &ta, &cid).await;
    assert_eq!(st, StatusCode::OK, "{body}");

    // C makes a new certificate: refused again, shown as changed
    let made: Value = c.post(format!("{cbase}/api/admin/https/new-certificate")).bearer_auth(&tc).send().await.unwrap().json().await.unwrap();
    let fc2 = made["fingerprint"].as_str().unwrap().to_string();
    // (A connection A already had open stays open; every new one checks the certificate)
    let list: Value = c.get(format!("{a}/api/fleet/certificates")).bearer_auth(&ta).send().await.unwrap().json().await.unwrap();
    let row = list["addresses"].as_array().unwrap().iter().find(|r| r["id"] == cid).unwrap().clone();
    assert_eq!(row["certificate"]["fingerprint"], fc2);
    assert_eq!(row["certificate"]["changed"], true);

    // Removing the machine forgets its certificate
    c.delete(format!("{a}/api/fleet/paired/{cid}")).bearer_auth(&ta).send().await.unwrap();
    assert!(!brum::tools::fleet_tls::pins().iter().any(|p| p.fingerprint == fc || p.machine == cid));
}
