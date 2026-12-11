//! Sign-in and locking rules set by admins (#206 step 1), enforced by the server.
//!
//! - How long a login lasts at most (`login_hours`), counted from the sign-in.
//! - Locking the screen after a while without use; a locked login can only unlock or sign out.
//! - Signing out after a longer while without use, also when the login is locked and also
//!   when the browser was closed.
//! - Optionally no locking while the user has copies or moves running.
//!
//! "Use" is what the browser reports (typing, clicking) through `/api/auth/activity`; requests
//! the page makes on its own (polling the task list and so on) do not count. Idle times live in
//! memory, so a restart starts them again. Locks are also saved in the database (see
//! `AuthManager`) so a restart does not unlock anything.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

/// The admin's rules. Stored in `security_settings`, apart from `login_hours`, which is the
/// `server.session_duration_hours` setting.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SessionRules {
    /// A login ends this many hours after signing in
    pub login_hours: u64,
    /// Lock after `lock_minutes` without use
    pub auto_lock_enabled: bool,
    #[serde(rename = "auto_lock_minutes")]
    pub lock_minutes: u32,
    /// Sign out after this many hours without use; 0 = never
    #[serde(rename = "session_timeout_hours")]
    pub idle_signout_hours: u32,
    /// Wait with locking while the user has copies or moves running
    #[serde(rename = "lock_prevented_by_tasks")]
    pub lock_waits_for_copies: bool,
    /// Roles whose accounts must use two-factor authentication (#206 step 3)
    pub require_2fa_roles: Vec<String>,
    /// Also ask for the code when unlocking the lock screen
    pub lock_requires_2fa: bool,
    /// Days a browser may skip the code after "remember this device"; 0 = off
    pub remember_2fa_days: u32,
    /// What each role is asked about an email address (#207): "off", "remind" or "require".
    /// Only applies while email is set up.
    pub email_rules: std::collections::BTreeMap<String, String>,
}

/// The choices for `email_rules`
pub const EMAIL_RULES: [&str; 3] = ["off", "remind", "require"];

fn default_email_rules() -> std::collections::BTreeMap<String, String> {
    ROLES.iter().map(|r| (r.to_string(), "remind".to_string())).collect()
}

pub const ROLES: [&str; 3] = ["admin", "user", "readonly"];

impl Default for SessionRules {
    fn default() -> Self {
        Self {
            login_hours: 72,
            auto_lock_enabled: true,
            lock_minutes: 15,
            idle_signout_hours: 8,
            lock_waits_for_copies: true,
            require_2fa_roles: Vec::new(),
            lock_requires_2fa: false,
            remember_2fa_days: 0,
            email_rules: default_email_rules(),
        }
    }
}

pub const MAX_LOGIN_HOURS: u64 = 8760;

impl SessionRules {
    /// Check values from the admin form; returns a message for the first problem
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=MAX_LOGIN_HOURS).contains(&self.login_hours) {
            return Err(format!("Sign-ins must last between 1 and {MAX_LOGIN_HOURS} hours"));
        }
        if !(1..=1440).contains(&self.lock_minutes) {
            return Err("Locking must happen after 1 to 1440 minutes".into());
        }
        if self.idle_signout_hours as u64 > MAX_LOGIN_HOURS {
            return Err(format!("Signing out when idle must be between 0 (never) and {MAX_LOGIN_HOURS} hours"));
        }
        if let Some(r) = self.require_2fa_roles.iter().find(|r| !ROLES.contains(&r.as_str())) {
            return Err(format!("Unknown role '{r}'"));
        }
        if self.remember_2fa_days > 90 {
            return Err("Remembering a device must be between 0 (off) and 90 days".into());
        }
        for (role, rule) in &self.email_rules {
            if !ROLES.contains(&role.as_str()) {
                return Err(format!("Unknown role '{role}'"));
            }
            if !EMAIL_RULES.contains(&rule.as_str()) {
                return Err(format!("The email rule for {role} must be off, remind or require"));
            }
        }
        Ok(())
    }

    /// "off", "remind" or "require" for a role; Remind when the admin has not chosen
    pub fn email_rule(&self, role: &str) -> &str {
        self.email_rules
            .iter()
            .find(|(r, _)| r.eq_ignore_ascii_case(role))
            .map(|(_, v)| v.as_str())
            .unwrap_or("remind")
    }

    pub fn requires_2fa(&self, role: &str) -> bool {
        self.require_2fa_roles.iter().any(|r| r.eq_ignore_ascii_case(role))
    }
}

/// What the rules decided for one request
#[derive(Debug, Clone, PartialEq)]
pub enum SessionStatus {
    Active,
    Locked,
    /// The login has ended; the text says why
    Ended(&'static str),
}

/// What happened when a login was checked, for the caller to save
#[derive(Debug, PartialEq)]
pub enum Change {
    None,
    /// The login was just locked by the idle rule
    Locked,
    /// The login just ended by the idle rule
    SignedOut,
}

/// Live state of the logins this machine made
#[derive(Default)]
pub struct Tracker {
    rules: RwLock<SessionRules>,
    last_use: Mutex<HashMap<String, Instant>>,
    locked: Mutex<HashSet<String>>,
}

impl Tracker {
    pub fn new(rules: SessionRules, locked: impl IntoIterator<Item = String>) -> Self {
        Self { rules: RwLock::new(rules), last_use: Mutex::default(), locked: Mutex::new(locked.into_iter().collect()) }
    }

    pub fn rules(&self) -> SessionRules {
        self.rules.read().map(|r| r.clone()).unwrap_or_default()
    }

    pub fn set_rules(&self, rules: SessionRules) {
        if let Ok(mut r) = self.rules.write() {
            *r = rules;
        }
    }

    pub fn login_hours(&self) -> u64 {
        self.rules.read().map(|r| r.login_hours).unwrap_or(72)
    }

    /// Apply the rules to a login made here. `issued_at` is the sign-in time (0 for logins made
    /// before this was recorded; their own expiry still applies). `copies_running` is asked only
    /// when it matters.
    pub fn check(&self, sid: &str, issued_at: i64, now: i64, copies_running: impl FnOnce() -> bool) -> (SessionStatus, Change) {
        let rules = self.rules();
        if issued_at > 0 && now - issued_at > rules.login_hours as i64 * 3600 {
            return (SessionStatus::Ended("Your sign-in has expired. Please sign in again."), Change::None);
        }
        let idle = {
            let mut map = self.last_use.lock().unwrap_or_else(|e| e.into_inner());
            map.entry(sid.to_string()).or_insert_with(Instant::now).elapsed()
        };
        if rules.idle_signout_hours > 0 && idle > Duration::from_secs(rules.idle_signout_hours as u64 * 3600) {
            self.forget(sid);
            return (SessionStatus::Ended("You were signed out after a while without use. Please sign in again."), Change::SignedOut);
        }
        let mut locked = self.locked.lock().unwrap_or_else(|e| e.into_inner());
        if locked.contains(sid) {
            return (SessionStatus::Locked, Change::None);
        }
        if rules.auto_lock_enabled
            && idle > Duration::from_secs(rules.lock_minutes as u64 * 60)
            && !(rules.lock_waits_for_copies && copies_running())
        {
            locked.insert(sid.to_string());
            return (SessionStatus::Locked, Change::Locked);
        }
        (SessionStatus::Active, Change::None)
    }

    /// The user did something. Ignored while locked: only unlocking counts then.
    /// Logins used within this time (#188)
    pub fn active_within(&self, within: Duration) -> usize {
        self.last_use.lock().unwrap_or_else(|e| e.into_inner()).values().filter(|t| t.elapsed() <= within).count()
    }

    pub fn touch(&self, sid: &str) {
        if self.is_locked(sid) {
            return;
        }
        self.last_use.lock().unwrap_or_else(|e| e.into_inner()).insert(sid.to_string(), Instant::now());
    }

    pub fn is_locked(&self, sid: &str) -> bool {
        self.locked.lock().unwrap_or_else(|e| e.into_inner()).contains(sid)
    }

    /// Returns true when the login was not locked before
    pub fn lock(&self, sid: &str) -> bool {
        self.locked.lock().unwrap_or_else(|e| e.into_inner()).insert(sid.to_string())
    }

    /// Unlock after the password was checked; the idle time starts again
    pub fn unlock(&self, sid: &str) {
        self.locked.lock().unwrap_or_else(|e| e.into_inner()).remove(sid);
        self.last_use.lock().unwrap_or_else(|e| e.into_inner()).insert(sid.to_string(), Instant::now());
    }

    /// The login ended (signed out): drop what is kept about it
    pub fn forget(&self, sid: &str) {
        self.locked.lock().unwrap_or_else(|e| e.into_inner()).remove(sid);
        self.last_use.lock().unwrap_or_else(|e| e.into_inner()).remove(sid);
    }

    /// Pretend the last use was `ago` back (tests)
    #[cfg(test)]
    pub fn set_idle(&self, sid: &str, ago: Duration) {
        self.last_use.lock().unwrap().insert(sid.to_string(), Instant::now() - ago);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> SessionRules {
        SessionRules::default()
    }

    #[test]
    fn locks_after_idle_and_unlocks() {
        let t = Tracker::new(rules(), Vec::new());
        assert_eq!(t.check("a", 0, 0, || false).0, SessionStatus::Active);
        t.set_idle("a", Duration::from_secs(16 * 60));
        assert_eq!(t.check("a", 0, 0, || false), (SessionStatus::Locked, Change::Locked));
        assert_eq!(t.check("a", 0, 0, || false), (SessionStatus::Locked, Change::None));
        t.touch("a"); // ignored while locked
        assert!(t.is_locked("a"));
        t.unlock("a");
        assert_eq!(t.check("a", 0, 0, || false).0, SessionStatus::Active);
    }

    #[test]
    fn copies_hold_off_the_lock() {
        let t = Tracker::new(rules(), Vec::new());
        t.set_idle("a", Duration::from_secs(16 * 60));
        assert_eq!(t.check("a", 0, 0, || true).0, SessionStatus::Active);
        t.set_rules(SessionRules { lock_waits_for_copies: false, ..rules() });
        assert_eq!(t.check("a", 0, 0, || true).0, SessionStatus::Locked);
    }

    #[test]
    fn auto_lock_off() {
        let t = Tracker::new(SessionRules { auto_lock_enabled: false, ..rules() }, Vec::new());
        t.set_idle("a", Duration::from_secs(60 * 60));
        assert_eq!(t.check("a", 0, 0, || false).0, SessionStatus::Active);
    }

    #[test]
    fn signs_out_after_long_idle_even_when_locked() {
        let t = Tracker::new(rules(), vec!["a".to_string()]);
        assert_eq!(t.check("a", 0, 0, || false).0, SessionStatus::Locked);
        t.set_idle("a", Duration::from_secs(9 * 3600));
        let (status, change) = t.check("a", 0, 0, || false);
        assert!(matches!(status, SessionStatus::Ended(_)));
        assert_eq!(change, Change::SignedOut);
        t.set_rules(SessionRules { idle_signout_hours: 0, ..rules() });
        t.set_idle("b", Duration::from_secs(100 * 3600));
        assert_eq!(t.check("b", 0, 0, || false).0, SessionStatus::Locked, "never signs out, still locks");
    }

    #[test]
    fn lifetime_counts_from_sign_in() {
        let t = Tracker::new(rules(), Vec::new());
        let now = 1_000_000;
        assert_eq!(t.check("a", now - 71 * 3600, now, || false).0, SessionStatus::Active);
        assert!(matches!(t.check("a", now - 73 * 3600, now, || false).0, SessionStatus::Ended(_)));
        // A shorter lifetime applies to logins made before the change
        t.set_rules(SessionRules { login_hours: 1, ..rules() });
        assert!(matches!(t.check("b", now - 2 * 3600, now, || false).0, SessionStatus::Ended(_)));
        // Old logins without a sign-in time rely on their own expiry
        assert_eq!(t.check("c", 0, now, || false).0, SessionStatus::Active);
    }

    #[test]
    fn validation() {
        assert!(rules().validate().is_ok());
        assert!(SessionRules { login_hours: 0, ..rules() }.validate().is_err());
        assert!(SessionRules { lock_minutes: 0, ..rules() }.validate().is_err());
        assert!(SessionRules { idle_signout_hours: 0, ..rules() }.validate().is_ok());
        assert!(SessionRules { require_2fa_roles: vec!["root".into()], ..rules() }.validate().is_err());
        assert!(SessionRules { remember_2fa_days: 91, ..rules() }.validate().is_err());
        let r = SessionRules { require_2fa_roles: vec!["admin".into()], ..rules() };
        assert!(r.requires_2fa("admin") && !r.requires_2fa("user"));
        // Rules saved before step 3 load with the new parts off
        let old: SessionRules = serde_json::from_str(r#"{"login_hours":24}"#).unwrap();
        assert!(old.require_2fa_roles.is_empty() && !old.lock_requires_2fa && old.remember_2fa_days == 0);
    }
}
