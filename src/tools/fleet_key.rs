//! Changing the Fleet key: locking a machine out of the Fleet.
//!
//! Every machine in a Fleet signs and checks logins with one shared key (see `pairing`). Taking
//! a machine off the list does not take that key back, so to lock a machine out the main Brum
//! changes the key and hands the new one to every machine still on its list. The removed
//! machine never gets it, so nothing it signs is accepted any more.
//!
//! The handover is in two steps, so no machine is left behind half-way:
//! 1. **offer**: the main Brum sends the new key, encrypted with the current one, to each
//!    machine. Each keeps it as the *next* key (`fleet-secret.next`) and keeps using the
//!    current key.
//! 2. **commit**: the main Brum switches, then tells each machine to switch, in a message
//!    signed with the new key. A machine that misses this message switches anyway the first
//!    time it sees a login signed with the next key.
//!
//! Every message carries a signature made with a key both sides hold (HMAC-SHA256), a time and a
//! one-time value, so it cannot be forged without the key or replayed later. The new key travels
//! encrypted with the current one (AES-256-GCM). A machine that still has the current key (one
//! being locked out) and can read the traffic between the machines could read it too: over
//! plain http that is unavoidable, so Fleets on untrusted networks should use HTTPS.

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// The next Fleet key, kept next to `fleet-secret.key` until the main Brum's go-ahead
pub const NEXT_FILE: &str = "fleet-secret.next";
/// How far a message's time may be from this machine's clock
const MAX_AGE_SECS: i64 = 300;

/// A signed message between Fleet machines about the Fleet key
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    /// "check" (main → machine: are you there, with this key?), "offer", "commit", or "ask"
    /// (machine → main: is my key still the Fleet's key?)
    pub kind: String,
    pub ts: i64,
    pub nonce: String,
    /// JSON text, signed as it is
    pub payload: String,
    pub mac: String,
}

fn mac_hex(key: &str, kind: &str, ts: i64, nonce: &str, payload: &str) -> String {
    use hmac::{Hmac, Mac};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key.as_bytes()).expect("HMAC takes any key size");
    for part in ["brum-fleet-key", kind, &ts.to_string(), nonce, payload] {
        mac.update(part.as_bytes());
        mac.update(&[0]);
    }
    hex::encode(mac.finalize().into_bytes())
}

fn random_hex(n: usize) -> String {
    use rand::RngCore;
    let mut bytes = vec![0u8; n];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// A message signed with `key`
pub fn seal(key: &str, kind: &str, payload: &Value) -> Envelope {
    let ts = chrono::Utc::now().timestamp();
    let nonce = random_hex(16);
    let payload = payload.to_string();
    let mac = mac_hex(key, kind, ts, &nonce, &payload);
    Envelope { kind: kind.to_string(), ts, nonce, payload, mac }
}

/// One-time values seen recently, so a message cannot be sent twice
fn seen_nonces() -> &'static Mutex<HashMap<String, i64>> {
    static SEEN: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();
    SEEN.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Whether the message was signed with `key` (time and one-time value not checked)
pub fn signed_with(env: &Envelope, key: &str) -> bool {
    use subtle::ConstantTimeEq;
    let expected = mac_hex(key, &env.kind, env.ts, &env.nonce, &env.payload);
    bool::from(expected.as_bytes().ct_eq(env.mac.as_bytes()))
}

/// The message's payload, if it was signed with `key`, is recent and was not seen before
pub fn open(env: &Envelope, key: &str) -> Result<Value, String> {
    if key.len() < 32 || !signed_with(env, key) {
        return Err("key_mismatch".into());
    }
    accept_fresh(env)?;
    serde_json::from_str(&env.payload).map_err(|e| e.to_string())
}

/// Checks the time and one-time value of a message whose signature is already checked
pub fn accept_fresh(env: &Envelope) -> Result<(), String> {
    let now = chrono::Utc::now().timestamp();
    if (now - env.ts).abs() > MAX_AGE_SECS {
        return Err("The clocks of the two machines differ by more than 5 minutes. Set both clocks right and try again.".into());
    }
    let mut seen = seen_nonces().lock().map_err(|_| "busy".to_string())?;
    seen.retain(|_, t| now - *t <= MAX_AGE_SECS * 2);
    if seen.insert(env.nonce.clone(), now).is_some() {
        return Err("This message was already used".into());
    }
    Ok(())
}

fn wrap_cipher(current: &str) -> aes_gcm::Aes256Gcm {
    use aes_gcm::KeyInit;
    use sha2::{Digest, Sha256};
    let k = Sha256::digest(format!("brum-fleet-key-wrap\n{current}").as_bytes());
    aes_gcm::Aes256Gcm::new_from_slice(&k).expect("32-byte key")
}

/// The new key, encrypted with the current one
pub fn wrap(current: &str, new_key: &str) -> Result<String, String> {
    use aes_gcm::aead::Aead;
    use rand::RngCore;
    let mut nonce = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let ct = wrap_cipher(current).encrypt(aes_gcm::Nonce::from_slice(&nonce), new_key.as_bytes()).map_err(|_| "cannot encrypt".to_string())?;
    let mut out = nonce.to_vec();
    out.extend(ct);
    Ok(base64::engine::general_purpose::STANDARD.encode(out))
}

pub fn unwrap(current: &str, wrapped: &str) -> Result<String, String> {
    use aes_gcm::aead::Aead;
    let raw = base64::engine::general_purpose::STANDARD.decode(wrapped.trim()).map_err(|_| "unreadable key".to_string())?;
    if raw.len() < 13 {
        return Err("unreadable key".into());
    }
    let (nonce, ct) = raw.split_at(12);
    let plain = wrap_cipher(current).decrypt(aes_gcm::Nonce::from_slice(nonce), ct).map_err(|_| "unreadable key".to_string())?;
    let key = String::from_utf8(plain).map_err(|_| "unreadable key".to_string())?;
    if key.trim().len() < 32 {
        return Err("The new key is too short".into());
    }
    Ok(key.trim().to_string())
}

/// Proof that a machine got the new key: a value only a holder of `new_key` can make
pub fn receipt(new_key: &str, nonce: &str) -> String {
    mac_hex(new_key, "receipt", 0, nonce, "")
}

// ---------- The next key on a machine that joined ----------

pub fn next_path(db_path: &str) -> Option<PathBuf> {
    crate::tools::pairing::secret_path(db_path).map(|p| p.with_file_name(NEXT_FILE))
}

/// The next Fleet key waiting for the main Brum's go-ahead, if any
pub fn load_next(db_path: &str) -> Option<String> {
    if db_path.is_empty() || db_path == ":memory:" {
        return None;
    }
    let s = std::fs::read_to_string(next_path(db_path)?).ok()?;
    let s = s.trim().to_string();
    (s.len() >= 32).then_some(s)
}

pub fn save_next(db_path: &str, key: &str) -> Result<(), String> {
    let path = next_path(db_path).ok_or("No database folder")?;
    crate::tools::pairing::write_private(&path, key)
}

pub fn clear_next(db_path: &str) {
    if let Some(p) = next_path(db_path) {
        let _ = std::fs::remove_file(p);
    }
}

/// The next key becomes this machine's Fleet key (kept across restarts)
pub fn adopt_next(db_path: &str) -> Result<(), String> {
    let next = load_next(db_path).ok_or("No new Fleet key is waiting")?;
    crate::tools::pairing::save_secret(db_path, &next)?;
    clear_next(db_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "0123456789abcdef0123456789abcdef-old";
    const NEW: &str = "fedcba9876543210fedcba9876543210-new";

    #[test]
    fn messages_need_the_right_key_and_work_once() {
        let env = seal(OLD, "check", &serde_json::json!({ "a": 1 }));
        assert!(open(&env, NEW).is_err(), "another key is refused");
        let mut forged = env.clone();
        forged.payload = r#"{"a":2}"#.into();
        assert!(open(&forged, OLD).is_err(), "a changed message is refused");
        assert_eq!(open(&env, OLD).unwrap()["a"], 1);
        assert!(open(&env, OLD).is_err(), "the same message twice is refused");
        let mut old = seal(OLD, "check", &serde_json::json!({}));
        old.ts -= 3600;
        old.mac = mac_hex(OLD, &old.kind, old.ts, &old.nonce, &old.payload);
        assert!(open(&old, OLD).is_err(), "an old message is refused");
    }

    #[test]
    fn the_new_key_travels_encrypted() {
        let w = wrap(OLD, NEW).unwrap();
        assert!(!w.contains("fedcba"));
        assert_eq!(unwrap(OLD, &w).unwrap(), NEW);
        assert!(unwrap(NEW, &w).is_err(), "only the current key opens it");
        assert_ne!(receipt(NEW, "n1"), receipt(OLD, "n1"));
    }
}
