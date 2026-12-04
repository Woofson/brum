//! Email (#207): the mail server Brum sends from, a test email for admins,
//! "forgot password" links for Brum's own accounts, and security notices.
//!
//! The settings live in Server Settings like the others, but take effect as soon as they are
//! saved: each email reads what is saved at that moment.

use crate::config::{ConfigManager, EmailConfig};
use crate::server::middleware::{extract_claims_or_local, require_admin};
use crate::server::AppState;
use axum::{extract::{ConnectInfo, State}, http::{HeaderMap, StatusCode}, response::Json};
use lettre::message::{header::ContentType, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

type ApiError = (StatusCode, String);

/// How long a "forgot password" link works
pub const RESET_MINUTES: i64 = 30;
/// How long an admin's set-your-password link works
pub const INVITE_HOURS: i64 = 72;
/// How long an email confirmation code works
const CODE_MINUTES: i64 = 15;
/// Wrong tries before a confirmation code stops working
const CODE_TRIES: i64 = 5;
/// Reset emails per account per hour
const RESET_PER_ACCOUNT: usize = 3;
/// Reset requests per network address per hour
const RESET_PER_ADDRESS: usize = 10;

/// The email settings in force right now: config.toml wins over what is saved in Brum.
pub fn current(state: &AppState) -> EmailConfig {
    let file = ConfigManager::read_config_file_table(state.config.server.config_file.as_deref());
    let saved_now = state.auth.saved_config_settings();
    crate::config::saved::compose(file.as_ref(), &saved_now)
        .map(|c| c.email)
        .unwrap_or_else(|_| state.config.email.clone())
}

/// Switched on and filled in enough to send email (codes and notices; links also need `ready`).
pub fn can_send(s: &EmailConfig) -> bool {
    s.enabled && !s.host.trim().is_empty() && !s.from_address.trim().is_empty()
}

/// Switched on and filled in enough to send email with links in it.
pub fn ready(s: &EmailConfig) -> bool {
    s.enabled && !s.host.trim().is_empty() && !s.from_address.trim().is_empty() && !s.public_url.trim().is_empty()
}

/// The start of links in emails, without a trailing slash.
pub fn base_url(s: &EmailConfig) -> String {
    s.public_url.trim().trim_end_matches('/').to_string()
}

/// Whether settings about to be saved can work. Checked before saving.
pub fn check(s: &EmailConfig) -> Result<(), String> {
    let from = s.from_address.trim();
    if !from.is_empty() && from.parse::<lettre::Address>().is_err() {
        return Err("The sender address is not a valid email address".into());
    }
    if s.enabled && (s.host.trim().is_empty() || from.is_empty() || s.public_url.trim().is_empty()) {
        return Err("To switch email on, fill in the mail server, the sender address and Brum's public address".into());
    }
    if !s.username.trim().is_empty() && s.password.is_empty() {
        return Err("The mail server sign-in has a username but no password".into());
    }
    Ok(())
}

fn transport(s: &EmailConfig) -> Result<AsyncSmtpTransport<Tokio1Executor>, String> {
    let host = s.host.trim();
    let builder = match s.security.as_str() {
        "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(host).map_err(|e| e.to_string())?,
        "none" => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host),
        _ => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host).map_err(|e| e.to_string())?,
    };
    let mut builder = builder.port(s.port).timeout(Some(Duration::from_secs(20)));
    if !s.username.trim().is_empty() {
        builder = builder.credentials(Credentials::new(s.username.trim().to_string(), s.password.clone()));
    }
    Ok(builder.build())
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The email itself: plain text plus a simple HTML version with no remote images.
fn build_message(s: &EmailConfig, to: &str, subject: &str, lines: &[String], link: Option<(&str, &str)>) -> Result<Message, String> {
    let from_name = if s.from_name.trim().is_empty() { "Brum" } else { s.from_name.trim() };
    let from = Mailbox::new(
        Some(from_name.to_string()),
        s.from_address.trim().parse().map_err(|_| "The sender address is not valid".to_string())?,
    );
    let to: Mailbox = to.trim().parse().map_err(|_| "The recipient address is not valid".to_string())?;

    let mut text = lines.join("\n\n");
    let mut html_body: String = lines
        .iter()
        .map(|l| format!("<p style=\"margin:0 0 14px\">{}</p>", escape_html(l)))
        .collect();
    if let Some((label, url)) = link {
        text.push_str(&format!("\n\n{}:\n{}", label, url));
        html_body.push_str(&format!(
            "<p style=\"margin:20px 0\"><a href=\"{u}\" style=\"background:#f59e0b;color:#111;padding:10px 18px;border-radius:6px;text-decoration:none;font-weight:600\">{l}</a></p>\
             <p style=\"margin:0 0 14px;color:#666;font-size:12px\">Or copy this address into your browser:<br>{u}</p>",
            u = escape_html(url),
            l = escape_html(label)
        ));
    }
    text.push_str("\n\n-- \nBrum");
    let html = format!(
        "<!doctype html><html><body style=\"font-family:-apple-system,Segoe UI,Roboto,sans-serif;font-size:14px;color:#222;line-height:1.5;max-width:560px\">{}<p style=\"margin-top:24px;color:#888;font-size:12px\">Brum</p></body></html>",
        html_body
    );
    Message::builder()
        .from(from)
        .to(to)
        .subject(subject)
        .multipart(
            MultiPart::alternative()
                .singlepart(SinglePart::builder().header(ContentType::TEXT_PLAIN).body(text))
                .singlepart(SinglePart::builder().header(ContentType::TEXT_HTML).body(html)),
        )
        .map_err(|e| e.to_string())
}

/// Send one email. The error is the mail server's own answer, for the admin to act on.
pub async fn send_mail(s: &EmailConfig, to: &str, subject: &str, lines: &[String], link: Option<(&str, &str)>) -> Result<(), String> {
    let message = build_message(s, to, subject, lines, link)?;
    transport(s)?.send(message).await.map(|_| ()).map_err(|e| e.to_string())
}

#[derive(Deserialize)]
pub struct TestRequest {
    pub to: Option<String>,
}

/// Admin: send a test email with the saved settings (to the admin's own address unless another is given).
pub async fn handle_test_email(State(state): State<AppState>, headers: HeaderMap, Json(req): Json<TestRequest>) -> Result<Json<Value>, ApiError> {
    let claims = extract_claims_or_local(&state, &headers)?;
    require_admin(&claims)?;
    let own = state.auth.get_user_by_username(&claims.sub).ok().flatten().and_then(|u| u.email);
    let to = req
        .to
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .or(own.filter(|e| !e.trim().is_empty()))
        .ok_or((StatusCode::BAD_REQUEST, "Enter an address to send the test email to".to_string()))?;
    let s = current(&state);
    if s.host.trim().is_empty() || s.from_address.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Save the mail server and the sender address first".into()));
    }
    let lines = vec![
        "This is a test email from Brum.".to_string(),
        "If you can read this, Brum can send email.".to_string(),
    ];
    send_mail(&s, &to, "Brum test email", &lines, None)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, format!("Sending failed: {}", e)))?;
    crate::tools::activity::record(&claims.sub, "test email sent", &to, "", true);
    tracing::info!("{} sent a test email", claims.sub);
    Ok(Json(json!({ "success": true, "message": format!("Test email sent to {}", to) })))
}

// ---------------- Security notices ----------------

/// What happened to an account, for a security notice
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notice {
    PasswordChanged,
    PasswordResetByAdmin,
    PasswordResetByLink,
    TwoFactorOff,
    TwoFactorResetByAdmin,
    RecoveryCodesRenewed,
    /// Sent to the old address
    EmailChanged,
}

impl Notice {
    fn subject(self) -> &'static str {
        match self {
            Notice::PasswordChanged | Notice::PasswordResetByAdmin | Notice::PasswordResetByLink => "Your Brum password was changed",
            Notice::TwoFactorOff | Notice::TwoFactorResetByAdmin => "Two-factor sign-in was turned off on your Brum account",
            Notice::RecoveryCodesRenewed => "New recovery codes for your Brum account",
            Notice::EmailChanged => "The email address of your Brum account was changed",
        }
    }
    fn what(self) -> &'static str {
        match self {
            Notice::PasswordChanged => "The password was changed",
            Notice::PasswordResetByAdmin => "An administrator reset the password",
            Notice::PasswordResetByLink => "The password was reset with a link from an email",
            Notice::TwoFactorOff => "Two-factor sign-in was turned off",
            Notice::TwoFactorResetByAdmin => "An administrator turned two-factor sign-in off",
            Notice::RecoveryCodesRenewed => "New two-factor recovery codes were made; the old ones no longer work",
            Notice::EmailChanged => "The email address was changed; emails from Brum now go to the new address",
        }
    }
}

fn notice_lines(s: &EmailConfig, user: &crate::auth::User, notice: Notice) -> Vec<String> {
    let name = user.full_name.clone().or(user.nickname.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| user.username.clone());
    let mut lines = vec![
        format!("Hello {},", name),
        format!("{} on your Brum account ({}).", notice.what(), user.username),
        format!("Time: {}", chrono::Local::now().format("%Y-%m-%d %H:%M (UTC%:z)")),
    ];
    if !s.public_url.trim().is_empty() {
        lines.push(format!("Brum: {}", base_url(s)));
    }
    lines.push("If this was you, there is nothing to do. If not, contact your administrator straight away.".into());
    lines
}

/// Emails a security notice to the account's address (or `to`, for a changed address) in the
/// background, when email is set up and there is an address. Never holds up the change itself.
pub fn notify(state: &AppState, user: &crate::auth::User, notice: Notice, to: Option<&str>) {
    let s = current(state);
    if !can_send(&s) {
        return;
    }
    let Some(to) = to.map(str::to_string).or_else(|| user.email.clone()).map(|t| t.trim().to_string()).filter(|t| t.contains('@')) else { return };
    let lines = notice_lines(&s, user, notice);
    let username = user.username.clone();
    tokio::spawn(async move {
        match send_mail(&s, &to, notice.subject(), &lines, None).await {
            Ok(()) => tracing::info!(username = %username, "Security notice sent: {:?}", notice),
            Err(e) => tracing::warn!(username = %username, "Could not send the security notice ({:?}): {}", notice, e),
        }
    });
}

/// Same as `notify`, by account name (after the change, so the newest details are used)
pub fn notify_by_name(state: &AppState, username: &str, notice: Notice) {
    if let Some(user) = state.auth.get_user_by_username(username).ok().flatten() {
        notify(state, &user, notice, None);
    }
}

/// A changed address: the old one hears about it. Addresses are compared without case and spaces.
pub fn notify_email_changed(state: &AppState, before: &crate::auth::User, new_email: Option<&str>) {
    let norm = |e: Option<&str>| e.map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty());
    let old = norm(before.email.as_deref());
    if old.is_some() && old != norm(new_email) {
        notify(state, before, Notice::EmailChanged, before.email.as_deref());
    }
}

// ---------------- Forgot password ----------------

/// Whether this machine offers "forgot password": sign-in on and email ready.
pub fn reset_available(state: &AppState) -> bool {
    state.config.server.enable_auth && !state.config.server.standalone && ready(&current(state))
}

fn new_token() -> String {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).expect("random numbers from the system");
    base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, b)
}

fn token_hash(token: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(token.trim().as_bytes()))
}

/// An account that may get password links by email: Brum's own, not disabled, with a
/// confirmed address
fn can_reset(state: &AppState, user: &crate::auth::User) -> bool {
    !user.is_disabled
        && !crate::auth::password_managed_elsewhere(user)
        && user.email.as_deref().map(|e| e.contains('@')).unwrap_or(false)
        && state.auth.email_confirmed(&user.username)
}

fn client_ip(state: &AppState, headers: &HeaderMap, peer: Option<ConnectInfo<std::net::SocketAddr>>) -> String {
    crate::server::middleware::resolve_client_ip(headers, peer.map(|c| c.0), &state.config.server.trusted_proxies)
}

/// Uses the sign-in limit for the address: link checks are tries like passwords are
fn address_try(state: &AppState, ip: &str) -> Result<(), ApiError> {
    state.rate_limiter.check_and_record(&format!("login:{}", ip), 10, 60).map_err(|wait| {
        (StatusCode::TOO_MANY_REQUESTS, format!("Too many tries from this address. Try again in {} seconds.", wait))
    })
}

/// Why a password link is sent: the person asked ("reset"), an admin set up a new account
/// ("invite"), or an admin sent one to an existing account ("admin")
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LinkKind {
    Reset,
    Invite,
    Admin,
}

impl LinkKind {
    fn purpose(self) -> &'static str {
        match self {
            LinkKind::Reset => "reset",
            LinkKind::Invite => "invite",
            LinkKind::Admin => "admin",
        }
    }
    fn seconds(self) -> i64 {
        match self {
            LinkKind::Reset => RESET_MINUTES * 60,
            LinkKind::Invite | LinkKind::Admin => INVITE_HOURS * 3600,
        }
    }
}

/// Makes a password link for the account and emails it.
pub async fn send_password_link(state: &AppState, user: &crate::auth::User, kind: LinkKind) -> Result<(), String> {
    let s = current(state);
    if !ready(&s) {
        return Err("Email is not set up".into());
    }
    let to = user.email.clone().filter(|e| e.contains('@')).ok_or("This account has no email address")?;
    let token = new_token();
    let expires = chrono::Utc::now().timestamp() + kind.seconds();
    state.auth.create_password_reset(&token_hash(&token), &user.username, kind.purpose(), expires).map_err(|e| e.to_string())?;
    // The part after # never leaves the browser, so the secret stays out of server and proxy logs
    let url = format!("{}/#reset={}", base_url(&s), token);
    let name = user.full_name.clone().or(user.nickname.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| user.username.clone());
    let (subject, lines, label) = match kind {
        LinkKind::Reset => (
            "Reset your Brum password",
            vec![
                format!("Hello {},", name),
                format!("Someone asked to reset the password of your Brum account ({}).", user.username),
                format!("Use the button below to choose a new password. The link works once, for {} minutes.", RESET_MINUTES),
                "If you did not ask for this, ignore this email: your password stays the same.".to_string(),
            ],
            "Choose a new password",
        ),
        LinkKind::Invite => (
            "Choose your Brum password",
            vec![
                format!("Hello {},", name),
                format!("An administrator has set up a Brum account for you. Your username is: {}", user.username),
                format!("Use the button below to choose your password. The link works once, for {} hours.", INVITE_HOURS),
            ],
            "Choose your password",
        ),
        LinkKind::Admin => (
            "Choose a new Brum password",
            vec![
                format!("Hello {},", name),
                format!("An administrator sent you a link to choose a new password for your Brum account ({}).", user.username),
                format!("Use the button below. The link works once, for {} hours. Until you use it, your current password keeps working.", INVITE_HOURS),
            ],
            "Choose a new password",
        ),
    };
    send_mail(&s, &to, subject, &lines, Some((label, &url))).await
}

/// Public: whether the login page shows "Forgot password?".
pub async fn handle_reset_status(State(state): State<AppState>) -> Json<Value> {
    Json(json!({ "available": reset_available(&state), "minutes": RESET_MINUTES }))
}

#[derive(Deserialize)]
pub struct ForgotRequest {
    /// Username or email address
    pub login: String,
}

/// Public: email a reset link. The answer is always the same, so it never shows whether an
/// account exists; the email itself is sent in the background.
pub async fn handle_forgot_password(
    State(state): State<AppState>,
    peer: Option<ConnectInfo<std::net::SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<ForgotRequest>,
) -> Result<Json<Value>, ApiError> {
    if !reset_available(&state) {
        return Err((StatusCode::NOT_FOUND, "Password reset by email is not set up on this machine.".into()));
    }
    let answer = Json(json!({
        "success": true,
        "message": "If an account with an email address matches, we have sent it a link to choose a new password. Check your inbox and spam folder."
    }));
    let ip = client_ip(&state, &headers, peer);
    let login = req.login.trim().to_string();
    if login.is_empty() || login.len() > 254 {
        return Ok(answer);
    }
    if state.rate_limiter.check_and_record(&format!("reset:ip:{}", ip), RESET_PER_ADDRESS, 3600).is_err() {
        tracing::warn!(client_ip = %ip, "Too many password reset requests from this address");
        return Ok(answer);
    }
    let user = match state.auth.get_user_by_username(&login).ok().flatten() {
        Some(u) => Some(u),
        None if login.contains('@') => state
            .auth
            .list_users()
            .unwrap_or_default()
            .into_iter()
            .find(|u| u.email.as_deref().map(|e| e.trim().eq_ignore_ascii_case(&login)).unwrap_or(false)),
        None => None,
    };
    let Some(user) = user.filter(|u| can_reset(&state, u)) else { return Ok(answer) };
    if state.rate_limiter.check_and_record(&format!("reset:user:{}", user.username.to_lowercase()), RESET_PER_ACCOUNT, 3600).is_err() {
        tracing::warn!(username = %user.username, "Too many password reset emails for this account");
        return Ok(answer);
    }
    crate::tools::activity::record(&user.username, "password reset requested", &ip, "link sent by email", true);
    tracing::info!(username = %user.username, client_ip = %ip, "Password reset link requested");
    let st = state.clone();
    tokio::spawn(async move {
        if let Err(e) = send_password_link(&st, &user, LinkKind::Reset).await {
            tracing::warn!("Could not send the password reset email: {}", e);
        }
    });
    Ok(answer)
}

#[derive(Deserialize)]
pub struct TokenRequest {
    pub token: String,
}

/// Public: whether a reset link still works, and for which account (so the page can say so
/// before asking for a password). The secret travels in the body, never in the address.
pub async fn handle_reset_check(
    State(state): State<AppState>,
    peer: Option<ConnectInfo<std::net::SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<TokenRequest>,
) -> Result<Json<Value>, ApiError> {
    address_try(&state, &client_ip(&state, &headers, peer))?;
    let found = state.auth.find_password_reset(&token_hash(&req.token)).ok().flatten();
    let user = found.as_ref().and_then(|(name, _)| state.auth.get_user_by_username(name).ok().flatten());
    let purpose = found.as_ref().map(|(_, p)| p.clone()).unwrap_or_default();
    Ok(Json(match user.filter(|u| !u.is_disabled && !crate::auth::password_managed_elsewhere(u)) {
        Some(u) => json!({ "valid": true, "username": u.username, "min_length": state.config.auth.min_password_length, "invite": purpose == "invite" }),
        None => json!({ "valid": false }),
    }))
}

#[derive(Deserialize)]
pub struct ResetRequest {
    pub token: String,
    pub password: String,
}

/// Public: choose a new password with a reset link. The link stops working, every login of
/// the account ends, and two-factor sign-in still applies afterwards.
pub async fn handle_reset_password(
    State(state): State<AppState>,
    peer: Option<ConnectInfo<std::net::SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<ResetRequest>,
) -> Result<Json<Value>, ApiError> {
    let ip = client_ip(&state, &headers, peer);
    address_try(&state, &ip)?;
    let gone = || (StatusCode::BAD_REQUEST, "This link no longer works: it was used already, it is too old, or a newer one was sent. Ask for a new one.".to_string());
    let (username, purpose) = state.auth.find_password_reset(&token_hash(&req.token)).ok().flatten().ok_or_else(gone)?;
    let user = state.auth.get_user_by_username(&username).ok().flatten().ok_or_else(gone)?;
    if user.is_disabled || crate::auth::password_managed_elsewhere(&user) {
        return Err((StatusCode::BAD_REQUEST, "This account cannot change its password here.".into()));
    }
    crate::auth::check_password_policy(&req.password, &user.username, None, state.config.auth.min_password_length)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("{e}.")))?;
    let (auth, name, new_pass) = (state.auth.clone(), user.username.clone(), req.password.clone());
    // Ends every login and cancels every open link of the account
    tokio::task::spawn_blocking(move || auth.update_user_password(&name, &new_pass))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Could not save the password: {e}")))?;
    state.auth.set_must_change_password(&user.username, false).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state.rate_limiter.reset(&crate::server::auth_handlers::account_guard_key(&user.username));
    let invite = purpose == "invite";
    crate::tools::activity::record(&user.username, if invite { "password chosen with an invitation link" } else { "password reset by email" }, &ip, "", true);
    // The link went to the account's address, so following it confirms the address too
    let _ = state.auth.set_user_email(&user.username, user.email.as_deref(), true);
    if !invite {
        notify(&state, &user, Notice::PasswordResetByLink, None);
    }
    tracing::info!(username = %user.username, client_ip = %ip, "Password reset with an email link");
    Ok(Json(json!({ "success": true, "username": user.username, "message": "Password saved. Sign in with your new password." })))
}

// ---------------- Set-your-password links from admins ----------------

/// Admin: email an account a link to choose a new password (72 hours). The current password
/// keeps working until the link is used.
pub async fn handle_send_password_link(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(username): axum::extract::Path<String>,
) -> Result<Json<Value>, ApiError> {
    let claims = extract_claims_or_local(&state, &headers)?;
    require_admin(&claims)?;
    if !reset_available(&state) {
        return Err((StatusCode::BAD_REQUEST, "Email is not set up on this machine (Server Settings → Email).".into()));
    }
    let user = state.auth.get_user_by_username(&username).ok().flatten().ok_or((StatusCode::NOT_FOUND, "No such account.".to_string()))?;
    if crate::auth::password_managed_elsewhere(&user) {
        return Err((StatusCode::BAD_REQUEST, "This account's password is managed outside Brum.".into()));
    }
    if user.is_disabled {
        return Err((StatusCode::BAD_REQUEST, "This account is disabled.".into()));
    }
    if !can_reset(&state, &user) {
        return Err((StatusCode::BAD_REQUEST, "This account has no confirmed email address. Set one in its Email field first.".into()));
    }
    if state.rate_limiter.check_and_record(&format!("reset:admin:{}", user.username.to_lowercase()), RESET_PER_ACCOUNT, 3600).is_err() {
        return Err((StatusCode::TOO_MANY_REQUESTS, "Three links were sent to this account in the last hour already.".into()));
    }
    send_password_link(&state, &user, LinkKind::Admin)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, format!("Could not send the email: {e}")))?;
    crate::tools::activity::record(&claims.sub, "password link sent", &user.username, "by email, valid 72 hours", true);
    Ok(Json(json!({ "success": true, "message": format!("Link sent to {}. It works for {} hours; until then their current password keeps working.", user.email.unwrap_or_default(), INVITE_HOURS) })))
}

// ---------------- Confirming one's own address ----------------

/// What the page should ask this login about its email address: Some("require"), Some("remind")
/// or None (confirmed already, rule off, email off, single sign-on or an API token)
pub fn ask_for_email(state: &AppState, claims: &crate::auth::Claims) -> Option<&'static str> {
    if claims.token_id.is_some() || state.auth.email_confirmed(&claims.sub) || state.auth.is_single_sign_on(&claims.sub) {
        return None;
    }
    state.auth.get_user_by_username(&claims.sub).ok().flatten()?;
    let rule = match state.auth.session_rules().email_rule(&claims.role) {
        "require" => "require",
        "remind" => "remind",
        _ => return None,
    };
    can_send(&current(state)).then_some(rule)
}

fn code_hash(username: &str, code: &str) -> String {
    token_hash(&format!("{}:{}", username.to_lowercase(), code.trim()))
}

fn signed_in(state: &AppState, headers: &HeaderMap) -> Result<crate::auth::User, ApiError> {
    let claims = extract_claims_or_local(state, headers)?;
    if claims.token_id.is_some() {
        return Err((StatusCode::FORBIDDEN, "An API token cannot change the account's email address.".into()));
    }
    state.auth.get_user_by_username(&claims.sub).ok().flatten().ok_or((StatusCode::NOT_FOUND, "This account is not kept on this machine.".to_string()))
}

/// Signed in: the account's address, whether it is confirmed, and what the admin asks for
pub async fn handle_email_status(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    let user = signed_in(&state, &headers)?;
    let sso = state.auth.is_single_sign_on(&user.username);
    let rule = if sso { "off".to_string() } else { state.auth.session_rules().email_rule(&user.role).to_string() };
    let on = can_send(&current(&state));
    let pending = state.auth.email_code(&user.username).filter(|(_, _, exp, _)| *exp >= chrono::Utc::now().timestamp()).map(|(e, ..)| e);
    Ok(Json(json!({
        "email": user.email,
        "confirmed": state.auth.email_confirmed(&user.username),
        "rule": if on { rule } else { "off".into() },
        "email_on": on,
        "sso": sso,
        "code_sent_to": pending,
        "code_minutes": CODE_MINUTES,
    })))
}

#[derive(Deserialize)]
pub struct CodeRequest {
    pub email: String,
}

/// Signed in: save the address (not confirmed yet when it is new) and email a 6-digit code to it
pub async fn handle_send_email_code(State(state): State<AppState>, headers: HeaderMap, Json(req): Json<CodeRequest>) -> Result<Json<Value>, ApiError> {
    let user = signed_in(&state, &headers)?;
    if state.auth.is_single_sign_on(&user.username) {
        return Err((StatusCode::BAD_REQUEST, "Your address comes from single sign-on.".into()));
    }
    let s = current(&state);
    if !can_send(&s) {
        return Err((StatusCode::BAD_REQUEST, "Email is not set up on this machine.".into()));
    }
    let email = req.email.trim().to_string();
    if email.len() > 254 || email.parse::<lettre::Address>().is_err() {
        return Err((StatusCode::BAD_REQUEST, "That email address is not valid.".into()));
    }
    let same = user.email.as_deref().map(|e| e.trim().eq_ignore_ascii_case(&email)).unwrap_or(false);
    if same && state.auth.email_confirmed(&user.username) {
        return Ok(Json(json!({ "success": true, "confirmed": true, "message": "This address is confirmed already." })));
    }
    if state.rate_limiter.check_and_record(&format!("emailcode:{}", user.username.to_lowercase()), 5, 3600).is_err() {
        return Err((StatusCode::TOO_MANY_REQUESTS, "Five codes were sent in the last hour. Try again later.".into()));
    }
    if !same {
        state.auth.set_user_email(&user.username, Some(&email), false).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        crate::tools::activity::record(&user.username, "email address changed", "", "not confirmed yet", true);
        notify_email_changed(&state, &user, Some(&email));
    }
    let code = format!("{:06}", rand::Rng::gen_range(&mut rand::rngs::OsRng, 0..1_000_000u32));
    let expires = chrono::Utc::now().timestamp() + CODE_MINUTES * 60;
    state.auth.save_email_code(&user.username, &email, &code_hash(&user.username, &code), expires).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let lines = vec![
        format!("Your code to confirm this address for the Brum account {}:", user.username),
        code.clone(),
        format!("Type it into Brum. It works for {} minutes.", CODE_MINUTES),
        "If you did not ask for this, ignore this email.".to_string(),
    ];
    send_mail(&s, &email, &format!("{} is your Brum confirmation code", code), &lines, None)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, format!("Could not send the code: {e}")))?;
    Ok(Json(json!({ "success": true, "confirmed": false, "message": format!("A code was sent to {email}. It works for {CODE_MINUTES} minutes.") })))
}

#[derive(Deserialize)]
pub struct ConfirmCodeRequest {
    pub code: String,
}

/// Signed in: confirm the address with the code from the email
pub async fn handle_confirm_email(State(state): State<AppState>, headers: HeaderMap, Json(req): Json<ConfirmCodeRequest>) -> Result<Json<Value>, ApiError> {
    let user = signed_in(&state, &headers)?;
    let gone = |m: &str| (StatusCode::BAD_REQUEST, m.to_string());
    let (email, hash, expires, tries) = state.auth.email_code(&user.username).ok_or_else(|| gone("No code is waiting. Ask for a new one."))?;
    if expires < chrono::Utc::now().timestamp() {
        return Err(gone("The code is too old. Ask for a new one."));
    }
    if tries >= CODE_TRIES {
        return Err(gone("Too many wrong codes. Ask for a new one."));
    }
    if !user.email.as_deref().map(|e| e.trim().eq_ignore_ascii_case(email.trim())).unwrap_or(false) {
        return Err(gone("The address was changed since the code was sent. Ask for a new one."));
    }
    if code_hash(&user.username, &req.code.replace([' ', '-'], "")) != hash {
        state.auth.count_email_code_try(&user.username);
        return Err((StatusCode::BAD_REQUEST, "That code is not right.".into()));
    }
    state.auth.set_user_email(&user.username, Some(email.trim()), true).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    crate::tools::activity::record(&user.username, "email address confirmed", "", "", true);
    Ok(Json(json!({ "success": true, "confirmed": true, "message": "Address confirmed." })))
}

// ---------------- The admin's overview ----------------

/// Admin: whether email works and which accounts lack a confirmed address
pub async fn handle_email_accounts(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    let claims = extract_claims_or_local(&state, &headers)?;
    require_admin(&claims)?;
    let s = current(&state);
    let users = state.auth.list_users().unwrap_or_default();
    let states = state.auth.email_states();
    let mut without = Vec::new();
    let mut unconfirmed = Vec::new();
    let mut confirmed = Vec::new();
    for u in users.iter().filter(|u| !u.is_disabled && !crate::auth::password_managed_elsewhere(u)) {
        let Some((_, email, is_confirmed)) = states.iter().find(|(n, ..)| n == &u.username) else { continue };
        match email.as_deref().filter(|e| e.contains('@')) {
            None => without.push(u.username.clone()),
            Some(_) if !is_confirmed => unconfirmed.push(u.username.clone()),
            Some(_) => confirmed.push(u.username.clone()),
        }
    }
    Ok(Json(json!({
        "can_send": can_send(&s),
        "ready": ready(&s),
        "without": without,
        "unconfirmed": unconfirmed,
        "confirmed": confirmed,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled() -> EmailConfig {
        EmailConfig {
            enabled: true,
            host: "smtp.example.com".into(),
            from_address: "brum@example.com".into(),
            public_url: "https://brum.example.com/".into(),
            ..Default::default()
        }
    }

    #[test]
    fn off_by_default_and_ready_only_when_complete() {
        assert!(!ready(&EmailConfig::default()));
        let mut s = filled();
        assert!(ready(&s));
        assert_eq!(base_url(&s), "https://brum.example.com");
        s.public_url.clear();
        assert!(!ready(&s));
        s = filled();
        s.enabled = false;
        assert!(!ready(&s));
    }

    #[test]
    fn check_refuses_settings_that_cannot_work() {
        assert!(check(&EmailConfig::default()).is_ok(), "off and empty is fine");
        assert!(check(&filled()).is_ok());
        let mut s = filled();
        s.from_address = "not an address".into();
        assert!(check(&s).is_err());
        s = filled();
        s.host.clear();
        assert!(check(&s).is_err(), "switched on without a mail server");
        s = filled();
        s.username = "me".into();
        assert!(check(&s).is_err(), "username without password");
        s.password = "pw".into();
        assert!(check(&s).is_ok());
    }

    #[test]
    fn tokens_are_random_and_only_their_hash_is_kept() {
        let a = new_token();
        assert_ne!(a, new_token());
        assert!(a.len() >= 43, "256 bits");
        assert_eq!(token_hash(&a), token_hash(&format!(" {} ", a)));
        assert_eq!(token_hash(&a).len(), 64);
        assert!(!token_hash(&a).contains(&a));
    }

    #[test]
    fn message_has_text_and_html_without_remote_images() {
        let m = build_message(&filled(), "a@example.com", "Hi", &["Line <one>".into()], Some(("Open", "https://x/?a=1&b=2"))).unwrap();
        let raw = String::from_utf8(m.formatted()).unwrap();
        assert!(raw.contains("text/plain") && raw.contains("text/html"));
        assert!(raw.contains("Line &lt;one&gt;"), "HTML is escaped");
        assert!(!raw.contains("<img"));
        assert!(raw.contains("From: Brum <brum@example.com>"));
    }
}
