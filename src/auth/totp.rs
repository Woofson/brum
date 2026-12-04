//! Two-factor authentication (#206): time-based one-time codes (RFC 6238, the format
//! authenticator apps use), one-time recovery codes, and the setup QR code.
//! The QR code is made here, so the secret never goes to an outside service.

use hmac::{Hmac, Mac};
use rand::RngCore;
use sha1::Sha1;
use sha2::{Digest, Sha256};

/// Seconds per code
const STEP: u64 = 30;
/// Digits per code
const DIGITS: u32 = 6;
/// How many recovery codes a user gets
pub const RECOVERY_CODE_COUNT: usize = 10;

const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn base32_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    let (mut buf, mut bits) = (0u32, 0u32);
    for &b in bytes {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(B32[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(B32[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

fn base32_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut buf, mut bits) = (0u32, 0u32);
    for c in text.chars().filter(|c| !c.is_whitespace() && *c != '=') {
        let v = B32.iter().position(|&x| x as char == c.to_ascii_uppercase())? as u32;
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            out.push(((buf >> (bits - 8)) & 0xff) as u8);
            bits -= 8;
        }
    }
    Some(out)
}

/// A new random secret (160 bits), base32 as authenticator apps expect
pub fn generate_secret() -> String {
    let mut bytes = [0u8; 20];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    base32_encode(&bytes)
}

fn uri_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{:02X}", b),
        })
        .collect()
}

/// The `otpauth://` link inside the setup QR code. `account` is shown in the app, e.g.
/// "alice@nas", so people with several Brum machines can tell the codes apart.
pub fn otpauth_uri(secret: &str, account: &str, issuer: &str) -> String {
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits={}&period={}",
        uri_encode(issuer),
        uri_encode(account),
        secret,
        uri_encode(issuer),
        DIGITS,
        STEP
    )
}

fn code_at(key: &[u8], step: u64) -> u32 {
    let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(&step.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[digest.len() - 1] & 0x0f) as usize;
    let bin = ((digest[offset] as u32 & 0x7f) << 24)
        | ((digest[offset + 1] as u32) << 16)
        | ((digest[offset + 2] as u32) << 8)
        | (digest[offset + 3] as u32);
    bin % 10u32.pow(DIGITS)
}

fn current_step() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / STEP)
        .unwrap_or(0)
}

/// Checks a 6-digit code, allowing one step of clock drift either way. Returns the time step it
/// matched, so the caller can refuse the same code twice: `last_used_step` and older are refused.
pub fn verify_code(secret: &str, code: &str, last_used_step: i64) -> Option<u64> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if code.len() != DIGITS as usize || !code.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let wanted: u32 = code.parse().ok()?;
    let key = base32_decode(secret)?;
    let now = current_step();
    let mut matched = None;
    for step in [now.saturating_sub(1), now, now + 1] {
        // Compare every candidate so timing does not reveal which one matched
        if code_at(&key, step) == wanted && (step as i64) > last_used_step {
            matched = Some(step);
        }
    }
    matched
}

/// The code an authenticator app shows right now for this secret (used by tests)
pub fn current_code(secret: &str) -> Option<String> {
    Some(format!("{:06}", code_at(&base32_decode(secret)?, current_step())))
}

/// The code an app will show in the next 30 seconds (accepted already, for clock drift; tests)
pub fn upcoming_code(secret: &str) -> Option<String> {
    Some(format!("{:06}", code_at(&base32_decode(secret)?, current_step() + 1)))
}

/// Makes the recovery codes: (codes to show the user once, hashes to store)
pub fn generate_recovery_codes() -> (Vec<String>, Vec<String>) {
    const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let limit = 256 - (256 % ALPHABET.len());
    let mut codes: Vec<String> = Vec::with_capacity(RECOVERY_CODE_COUNT);
    while codes.len() < RECOVERY_CODE_COUNT {
        let mut raw = String::with_capacity(10);
        let mut buf = [0u8; 1];
        while raw.len() < 10 {
            rand::rngs::OsRng.fill_bytes(&mut buf);
            if (buf[0] as usize) < limit {
                raw.push(ALPHABET[buf[0] as usize % ALPHABET.len()] as char);
            }
        }
        let code = format!("{}-{}", &raw[..5], &raw[5..]);
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    let hashes = codes.iter().map(|c| hash_recovery_code(c)).collect();
    (codes, hashes)
}

/// The stored form of a recovery code (case, spaces and dashes ignored)
pub fn hash_recovery_code(code: &str) -> String {
    let normal: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect();
    hex::encode(Sha256::digest(normal.as_bytes()))
}

/// Whether the input looks like a recovery code rather than a 6-digit code
pub fn looks_like_recovery_code(input: &str) -> bool {
    input.chars().filter(|c| c.is_ascii_alphanumeric()).count() == 10
}

/// The setup QR code as a small SVG (black on white)
pub fn qr_svg(text: &str) -> Option<String> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    Some(
        code.render::<qrcode::render::svg::Color>()
            .min_dimensions(200, 200)
            .dark_color(qrcode::render::svg::Color("#000000"))
            .light_color(qrcode::render::svg::Color("#ffffff"))
            .build(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_reference_codes() {
        // RFC 6238 test secret "12345678901234567890" (SHA-1); 8-digit vectors cut to 6 digits
        let key = b"12345678901234567890";
        assert_eq!(code_at(key, 59 / STEP), 287082);
        assert_eq!(code_at(key, 1111111109 / STEP), 81804);
        assert_eq!(code_at(key, 1234567890 / STEP), 5924);
    }

    #[test]
    fn base32_round_trip() {
        assert_eq!(base32_encode(b"Hello!\xde\xad\xbe\xef"), "JBSWY3DPEHPK3PXP");
        assert_eq!(base32_decode("JBSWY3DPEHPK3PXP").unwrap(), b"Hello!\xde\xad\xbe\xef");
        assert_eq!(base32_decode("jbsw y3dp ehpk 3pxp").unwrap(), b"Hello!\xde\xad\xbe\xef");
        assert!(base32_decode("not base32!").is_none());
        let s = generate_secret();
        assert_eq!(s.len(), 32);
        assert_eq!(base32_decode(&s).unwrap().len(), 20);
    }

    #[test]
    fn current_code_verifies_once() {
        let secret = generate_secret();
        let key = base32_decode(&secret).unwrap();
        let code = format!("{:06}", code_at(&key, current_step()));
        let step = verify_code(&secret, &code, 0).expect("valid code");
        assert!(verify_code(&secret, &code, step as i64).is_none(), "replay refused");
        assert!(verify_code(&secret, "12345", 0).is_none());
        assert!(verify_code(&secret, "abcdef", 0).is_none());
    }

    #[test]
    fn recovery_codes_hash_loosely() {
        let (codes, hashes) = generate_recovery_codes();
        assert_eq!(codes.len(), RECOVERY_CODE_COUNT);
        assert_eq!(hash_recovery_code(&codes[0].to_uppercase().replace('-', " ")), hashes[0]);
        assert!(looks_like_recovery_code(&codes[0]));
        assert!(!looks_like_recovery_code("123456"));
    }

    #[test]
    fn qr_and_link() {
        let uri = otpauth_uri("JBSWY3DPEHPK3PXP", "alice@nas", "Brum");
        assert!(uri.starts_with("otpauth://totp/Brum:alice%40nas?secret=JBSWY3DPEHPK3PXP&issuer=Brum"));
        assert!(qr_svg(&uri).unwrap().contains("<svg"));
    }

    #[test]
    fn current_code_helper() {
        let s = generate_secret();
        assert!(verify_code(&s, &current_code(&s).unwrap(), 0).is_some());
    }
}
