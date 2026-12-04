//! Two-factor authentication (#206): the code step of signing in, and turning 2FA on and off
//! for one's own account. Brum accounts and Linux/Windows accounts can use it; accounts that
//! sign in through single sign-on (OIDC) get 2FA from their identity provider.

use axum::{
    extract::{ConnectInfo, Path as AxumPath, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::Response,
    Json,
};
use serde::Deserialize;
use serde_json::json;

use crate::auth::User;
use crate::server::auth_handlers::{account_guard_key, account_guard_try, is_request_secure_peer, login_response};
use crate::server::middleware::{extract_claims_or_local, resolve_client_ip};
use crate::server::AppState;

type ApiResult<T> = Result<T, (StatusCode, String)>;

/// Accounts that use Brum's own 2FA: all but single sign-on accounts
pub fn uses_brum_2fa(user: &User) -> bool {
    user.auth_source.as_deref() != Some("oidc")
}

// ---------------- Remembered browsers ----------------

/// The cookie that lets this browser skip the code for one account (one per account and Brum)
fn device_cookie_name(headers: &HeaderMap, username: &str) -> String {
    use sha2::{Digest, Sha256};
    let user = hex::encode(Sha256::digest(username.trim().to_lowercase().as_bytes()));
    let own = crate::server::session_cookie::cookie_name(headers);
    format!("brum_device_{}_{}", own.trim_start_matches("brum_session_"), &user[..12])
}

/// This browser's remembered-device key for the account, if it has one
pub fn device_key(headers: &HeaderMap, username: &str) -> Option<String> {
    let wanted = format!("{}=", device_cookie_name(headers, username));
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|pair| pair.trim().strip_prefix(&wanted).map(|v| v.trim().to_string()))
}

/// Whether this browser may skip the code for the account
pub fn device_remembered(state: &AppState, headers: &HeaderMap, username: &str) -> bool {
    state.auth.device_remembered(username, device_key(headers, username).as_deref())
}

/// A short description of the browser, from its User-Agent, for the device list
fn device_label(headers: &HeaderMap) -> String {
    let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
    let browser = if ua.contains("Edg/") { "Edge" }
        else if ua.contains("OPR/") { "Opera" }
        else if ua.contains("Firefox/") { "Firefox" }
        else if ua.contains("Chrome/") || ua.contains("Chromium/") { "Chrome" }
        else if ua.contains("Safari/") { "Safari" }
        else { "Browser" };
    let os = if ua.contains("Android") { "Android" }
        else if ua.contains("iPhone") || ua.contains("iPad") { "iOS" }
        else if ua.contains("Windows") { "Windows" }
        else if ua.contains("Mac OS") { "macOS" }
        else if ua.contains("CrOS") { "ChromeOS" }
        else if ua.contains("Linux") { "Linux" }
        else { "unknown system" };
    format!("{browser} on {os}")
}

fn attach_device_cookie(resp: &mut Response, headers: &HeaderMap, username: &str, key: &str, days: u32, secure: bool) {
    let value = format!(
        "{}={}; Path=/api/auth; HttpOnly; SameSite=Strict; Max-Age={}{}",
        device_cookie_name(headers, username), key, days as u64 * 86400, if secure { "; Secure" } else { "" }
    );
    if let Ok(hv) = HeaderValue::from_str(&value) {
        resp.headers_mut().append(header::SET_COOKIE, hv);
    }
}

/// Wrong codes allowed per account before a pause
const CODE_TRIES: usize = 5;
const CODE_WINDOW_SECS: u64 = 300;

fn code_guard_key(username: &str) -> String {
    format!("2fa:user:{}", username.trim().to_lowercase())
}

/// Checks a code (or recovery code) with the brake on guessing and a note in the activity log
/// when it is refused. `during` says what it was for (sign-in, unlock, turning 2FA off...).
pub fn check_code_guarded(state: &AppState, username: &str, code: &str, during: &str) -> ApiResult<String> {
    let key = code_guard_key(username);
    state.rate_limiter.check_and_record(&key, CODE_TRIES, CODE_WINDOW_SECS).map_err(|retry_after| {
        let minutes = retry_after.div_ceil(60);
        (StatusCode::TOO_MANY_REQUESTS, format!("Too many wrong codes. Try again in {} minute{}.", minutes, if minutes == 1 { "" } else { "s" }))
    })?;
    match state.auth.check_second_factor(username, code) {
        Ok(note) => {
            state.rate_limiter.reset(&key);
            Ok(note)
        }
        Err(e) => {
            tracing::warn!(username = %username, during, "Two-factor code refused");
            crate::tools::activity::record(username, "two-factor code refused", during, &e, false);
            Err((StatusCode::UNAUTHORIZED, e))
        }
    }
}

fn signed_in_user(state: &AppState, headers: &HeaderMap) -> ApiResult<(crate::auth::Claims, User)> {
    if !state.config.server.enable_auth || state.config.server.standalone {
        return Err((StatusCode::BAD_REQUEST, "Sign-in is switched off on this machine, so there is nothing to protect with a code.".into()));
    }
    let claims = extract_claims_or_local(state, headers)?;
    if claims.token_id.is_some() {
        return Err((StatusCode::FORBIDDEN, "An API token cannot change two-factor authentication.".into()));
    }
    let user = state.auth.get_user_by_username(&claims.sub)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or((StatusCode::NOT_FOUND, "This account is not known on this machine.".to_string()))?;
    if !uses_brum_2fa(&user) {
        return Err((StatusCode::BAD_REQUEST, "You sign in through single sign-on; two-factor authentication is set up there.".into()));
    }
    Ok((claims, user))
}

/// Password check for turning 2FA off or making new recovery codes. Wrong passwords count like
/// wrong passwords at sign-in (also for Linux and Windows accounts).
async fn check_password(state: &AppState, username: &str, password: &str) -> ApiResult<()> {
    account_guard_try(state, username).map_err(|m| (StatusCode::TOO_MANY_REQUESTS, m))?;
    let (auth, name, pass) = (state.auth.clone(), username.to_string(), password.to_string());
    let ok = tokio::task::spawn_blocking(move || auth.authenticate(&name, &pass).is_ok())
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if !ok {
        return Err((StatusCode::UNAUTHORIZED, "The password is not right.".into()));
    }
    state.rate_limiter.reset(&account_guard_key(username));
    Ok(())
}

// ---------------- Signing in, second step ----------------

#[derive(Deserialize)]
pub struct LoginCodeRequest {
    pub challenge: String,
    pub code: String,
    /// "Remember this device" was ticked
    #[serde(default)]
    pub remember: bool,
}

pub async fn handle_login_code(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<std::net::SocketAddr>>,
    headers: HeaderMap,
    Json(payload): Json<LoginCodeRequest>,
) -> ApiResult<Response> {
    let peer_addr = connect_info.map(|ci| ci.0);
    let client_ip = resolve_client_ip(&headers, peer_addr, &state.config.server.trusted_proxies);
    if let Err(retry_after) = state.rate_limiter.check_and_record(&format!("login:{}", client_ip), 10, 60) {
        return Err((StatusCode::TOO_MANY_REQUESTS, format!("Too many login attempts. Please retry after {} seconds.", retry_after)));
    }
    let username = state.auth.verify_two_factor_challenge(&payload.challenge).map_err(|e| (StatusCode::UNAUTHORIZED, e))?;
    let mut user = state.auth.get_user_by_username(&username)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .filter(|u| !u.is_disabled)
        .ok_or((StatusCode::UNAUTHORIZED, "The sign-in step expired. Please enter your password again.".to_string()))?;
    let note = check_code_guarded(&state, &user.username, &payload.code, "sign-in")?;
    tracing::info!(username = %user.username, "Signed in with two-factor authentication ({})", note);
    if note.starts_with("recovery") {
        crate::tools::activity::record(&user.username, "signed in with a recovery code", "", &note, true);
    }
    user.resolve_avatar();
    let token = state.auth.generate_login(&user, true)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to create token: {}", e)))?;
    let username = user.username.clone();
    let mut resp = login_response(&state, &headers, peer_addr, token, user);
    // "Remember this device": the browser keeps a random key in a protected cookie
    let days = state.auth.session_rules().remember_2fa_days;
    if payload.remember && days > 0 {
        match state.auth.remember_device(&username, &device_label(&headers)) {
            Ok(key) => {
                let secure = is_request_secure_peer(&headers, peer_addr, &state.config.server.trusted_proxies);
                attach_device_cookie(&mut resp, &headers, &username, &key, days, secure);
                crate::tools::activity::record(&username, "device remembered for two-factor", &device_label(&headers), &format!("{days} days"), true);
            }
            Err(e) => tracing::warn!("Could not remember the device: {}", e),
        }
    }
    Ok(resp)
}

// ---------------- One's own 2FA ----------------

pub async fn handle_two_factor_status(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let claims = extract_claims_or_local(&state, &headers)?;
    let available = state.config.server.enable_auth && !state.config.server.standalone
        && state.auth.get_user_by_username(&claims.sub).ok().flatten().is_some_and(|u| uses_brum_2fa(&u));
    let tf = state.auth.two_factor(&claims.sub);
    let rules = state.auth.session_rules();
    Ok(Json(json!({
        "available": available,
        "enabled": tf.enabled(),
        "recovery_codes_left": if tf.enabled() { tf.recovery.len() } else { 0 },
        "required": available && rules.requires_2fa(&claims.role),
        "remember_days": rules.remember_2fa_days,
    })))
}

/// Starts the setup: a new secret, as a QR code and as text to type in
pub async fn handle_two_factor_setup(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let (_, user) = signed_in_user(&state, &headers)?;
    if state.auth.two_factor_enabled(&user.username) {
        return Err((StatusCode::CONFLICT, "Two-factor authentication is already on.".into()));
    }
    let secret = crate::auth::totp::generate_secret();
    state.auth.set_two_factor_pending(&user.username, &secret).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let machine = crate::server::system_handlers::machine_label(&state);
    let uri = crate::auth::totp::otpauth_uri(&secret, &format!("{}@{}", user.username, machine), "Brum");
    Ok(Json(json!({
        "secret": secret,
        "otpauth_uri": uri,
        "qr_svg": crate::auth::totp::qr_svg(&uri),
    })))
}

#[derive(Deserialize)]
pub struct CodeRequest {
    pub code: String,
}

/// Confirms the setup with a code from the app; returns the recovery codes, shown once
pub async fn handle_two_factor_enable(State(state): State<AppState>, headers: HeaderMap, Json(payload): Json<CodeRequest>) -> ApiResult<Json<serde_json::Value>> {
    let (_, user) = signed_in_user(&state, &headers)?;
    if state.auth.two_factor_enabled(&user.username) {
        return Err((StatusCode::CONFLICT, "Two-factor authentication is already on.".into()));
    }
    let key = code_guard_key(&user.username);
    state.rate_limiter.check_and_record(&key, CODE_TRIES, CODE_WINDOW_SECS)
        .map_err(|_| (StatusCode::TOO_MANY_REQUESTS, "Too many wrong codes. Try again in a few minutes.".to_string()))?;
    let secret = state.auth.two_factor_pending_secret(&user.username).ok_or((StatusCode::BAD_REQUEST, "Start the setup again.".to_string()))?;
    let step = crate::auth::totp::verify_code(&secret, &payload.code, 0).ok_or((
        StatusCode::UNAUTHORIZED,
        "That code is not valid. Check that the time on your phone is right and type the newest code.".to_string(),
    ))?;
    state.rate_limiter.reset(&key);
    let codes = state.auth.enable_two_factor(&user.username, step as i64).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    crate::tools::activity::record(&user.username, "two-factor authentication turned on", "", "", true);
    Ok(Json(json!({ "enabled": true, "recovery_codes": codes })))
}

#[derive(Deserialize)]
pub struct ConfirmRequest {
    pub password: String,
    pub code: String,
}

/// Turns 2FA off; needs the password and a current code
pub async fn handle_two_factor_disable(State(state): State<AppState>, headers: HeaderMap, Json(payload): Json<ConfirmRequest>) -> ApiResult<Json<serde_json::Value>> {
    let (_, user) = signed_in_user(&state, &headers)?;
    if !state.auth.two_factor_enabled(&user.username) {
        return Err((StatusCode::BAD_REQUEST, "Two-factor authentication is not on.".into()));
    }
    if state.auth.session_rules().requires_2fa(&user.role) {
        return Err((StatusCode::FORBIDDEN, "Your administrator requires two-factor authentication for your account, so it cannot be turned off.".into()));
    }
    check_password(&state, &user.username, &payload.password).await?;
    check_code_guarded(&state, &user.username, &payload.code, "turning two-factor authentication off")?;
    state.auth.disable_two_factor(&user.username).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state.auth.forget_devices(&user.username, None);
    crate::tools::activity::record(&user.username, "two-factor authentication turned off", "", "", true);
    crate::server::email::notify(&state, &user, crate::server::email::Notice::TwoFactorOff, None);
    Ok(Json(json!({ "enabled": false })))
}

/// New recovery codes (the old ones stop working); needs the password and a current code
pub async fn handle_two_factor_recovery_codes(State(state): State<AppState>, headers: HeaderMap, Json(payload): Json<ConfirmRequest>) -> ApiResult<Json<serde_json::Value>> {
    let (_, user) = signed_in_user(&state, &headers)?;
    if !state.auth.two_factor_enabled(&user.username) {
        return Err((StatusCode::BAD_REQUEST, "Two-factor authentication is not on.".into()));
    }
    check_password(&state, &user.username, &payload.password).await?;
    check_code_guarded(&state, &user.username, &payload.code, "new recovery codes")?;
    let codes = state.auth.renew_recovery_codes(&user.username).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    crate::tools::activity::record(&user.username, "new two-factor recovery codes", "", "the old ones no longer work", true);
    crate::server::email::notify(&state, &user, crate::server::email::Notice::RecoveryCodesRenewed, None);
    Ok(Json(json!({ "recovery_codes": codes })))
}


// ---------------- Remembered browsers of one's own account ----------------

pub async fn handle_list_devices(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let claims = extract_claims_or_local(&state, &headers)?;
    let devices: Vec<_> = state.auth.list_remembered_devices(&claims.sub).into_iter()
        .map(|(id, label, created, used)| json!({ "id": id, "label": label, "remembered_at": created, "last_used_at": used }))
        .collect();
    Ok(Json(json!({ "remember_days": state.auth.session_rules().remember_2fa_days, "devices": devices })))
}

pub async fn handle_forget_device(State(state): State<AppState>, headers: HeaderMap, AxumPath(id): AxumPath<i64>) -> ApiResult<Json<serde_json::Value>> {
    let claims = extract_claims_or_local(&state, &headers)?;
    let n = state.auth.forget_devices(&claims.sub, Some(id));
    if n == 0 {
        return Err((StatusCode::NOT_FOUND, "That device is not remembered.".into()));
    }
    crate::tools::activity::record(&claims.sub, "remembered device forgotten", "", "one device", true);
    Ok(Json(json!({ "forgotten": n })))
}

pub async fn handle_forget_all_devices(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let claims = extract_claims_or_local(&state, &headers)?;
    let n = state.auth.forget_devices(&claims.sub, None);
    crate::tools::activity::record(&claims.sub, "remembered device forgotten", "", &format!("all ({n})"), true);
    Ok(Json(json!({ "forgotten": n })))
}

// ---------------- Admin ----------------

fn require_admin(state: &AppState, headers: &HeaderMap) -> ApiResult<crate::auth::Claims> {
    let claims = extract_claims_or_local(state, headers)?;
    if claims.role != "admin" {
        return Err((StatusCode::FORBIDDEN, "Only administrators can do this.".into()));
    }
    Ok(claims)
}

/// Who has 2FA, for the user list and the list of accounts without it
pub async fn handle_two_factor_accounts(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    require_admin(&state, &headers)?;
    let with = state.auth.two_factor_usernames();
    let rules = state.auth.session_rules();
    let users = state.auth.list_users().map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let accounts: Vec<_> = users.iter().map(|u| {
        let available = uses_brum_2fa(u);
        json!({
            "username": u.username,
            "available": available,
            "enabled": with.contains(&u.username),
            "required": available && rules.requires_2fa(&u.role),
            "disabled": u.is_disabled,
            "remembered_devices": state.auth.list_remembered_devices(&u.username).len(),
        })
    }).collect();
    let without: Vec<_> = users.iter()
        .filter(|u| !u.is_disabled && uses_brum_2fa(u) && !with.contains(&u.username))
        .map(|u| u.username.clone())
        .collect();
    Ok(Json(json!({ "accounts": accounts, "without": without })))
}

/// Turns off someone's 2FA (lost phone); also forgets their remembered browsers and ends their logins
pub async fn handle_reset_user_two_factor(State(state): State<AppState>, headers: HeaderMap, AxumPath(username): AxumPath<String>) -> ApiResult<Json<serde_json::Value>> {
    let claims = require_admin(&state, &headers)?;
    if !state.auth.two_factor_enabled(&username) && state.auth.list_remembered_devices(&username).is_empty() {
        return Err((StatusCode::BAD_REQUEST, format!("{username} has no two-factor authentication to reset.")));
    }
    state.auth.reset_two_factor(&username).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    crate::tools::activity::record(&claims.sub, "two-factor authentication reset", &username, "their logins ended", true);
    crate::server::email::notify_by_name(&state, &username, crate::server::email::Notice::TwoFactorResetByAdmin);
    let again = if state.auth.session_rules().requires_2fa(
        &state.auth.get_user_by_username(&username).ok().flatten().map(|u| u.role).unwrap_or_default(),
    ) { " They set it up again at their next sign-in." } else { "" };
    Ok(Json(json!({ "message": format!("Two-factor authentication is off for {username}, and their logins have ended.{again}") })))
}
