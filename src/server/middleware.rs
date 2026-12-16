use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use parking_lot::Mutex;
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::{Json, Response},
};
use crate::server::AppState;

#[derive(Debug, Clone)]
pub struct RateLimiter {
    attempts: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self {
            attempts: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Check if key is currently rate limited without recording an attempt
    pub fn check(&self, key: &str, max_attempts: usize, window_secs: u64) -> Result<(), u64> {
        let mut map = self.attempts.lock();
        let now = Instant::now();
        let window = std::time::Duration::from_secs(window_secs);

        if let Some(entry) = map.get_mut(key) {
            entry.retain(|&t| now.duration_since(t) < window);
            if entry.len() >= max_attempts {
                let oldest = entry[0];
                let elapsed = now.duration_since(oldest);
                let retry_after = if elapsed < window {
                    (window - elapsed).as_secs().max(1)
                } else {
                    1
                };
                return Err(retry_after);
            }
        }
        Ok(())
    }

    /// Record an attempt under key with bounded map capacity and automatic pruning
    pub fn record(&self, key: &str, window_secs: u64) {
        let mut map = self.attempts.lock();
        let now = Instant::now();
        let window = std::time::Duration::from_secs(window_secs);

        // Opportunistic pruning to prevent memory exhaustion under rotating keys
        if map.len() > 1024 {
            map.retain(|_, timestamps| {
                timestamps.retain(|&t| now.duration_since(t) < window);
                !timestamps.is_empty()
            });
            if map.len() >= 5000 {
                let excess = map.len() - 4000;
                let keys_to_remove: Vec<String> = map.keys().take(excess).cloned().collect();
                for k in keys_to_remove {
                    map.remove(&k);
                }
            }
        }

        let entry = map.entry(key.to_string()).or_insert_with(Vec::new);
        entry.retain(|&t| now.duration_since(t) < window);
        entry.push(now);
    }

    pub fn check_and_record(&self, key: &str, max_attempts: usize, window_secs: u64) -> Result<(), u64> {
        let mut map = self.attempts.lock();
        let now = Instant::now();
        let window = std::time::Duration::from_secs(window_secs);

        // Opportunistic pruning to prevent memory exhaustion
        if map.len() > 1024 {
            map.retain(|_, timestamps| {
                timestamps.retain(|&t| now.duration_since(t) < window);
                !timestamps.is_empty()
            });
            if map.len() >= 5000 {
                let excess = map.len() - 4000;
                let keys_to_remove: Vec<String> = map.keys().take(excess).cloned().collect();
                for k in keys_to_remove {
                    map.remove(&k);
                }
            }
        }

        let entry = map.entry(key.to_string()).or_insert_with(Vec::new);
        entry.retain(|&t| now.duration_since(t) < window);

        if entry.len() >= max_attempts {
            let oldest = entry[0];
            let elapsed = now.duration_since(oldest);
            let retry_after = if elapsed < window {
                (window - elapsed).as_secs().max(1)
            } else {
                1
            };
            return Err(retry_after);
        }

        entry.push(now);
        Ok(())
    }

    pub fn reset(&self, key: &str) {
        let mut map = self.attempts.lock();
        map.remove(key);
    }

    pub fn len(&self) -> usize {
        self.attempts.lock().len()
    }
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

pub async fn security_headers_middleware(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();

    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        axum::http::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::X_FRAME_OPTIONS,
        axum::http::HeaderValue::from_static("SAMEORIGIN"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        axum::http::HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        header::HeaderName::from_static("x-xss-protection"),
        axum::http::HeaderValue::from_static("1; mode=block"),
    );
    headers.insert(
        header::HeaderName::from_static("permissions-policy"),
        axum::http::HeaderValue::from_static("geolocation=(), microphone=(), camera=()"),
    );
    // Pages that set a stricter policy of their own (the public share page) keep it.
    // Scripts: only Brum's own files (no inline script or inline event handlers, see #152).
    // Images: Brum's own, plus OpenStreetMap tiles for the Media Inspector map.
    headers.entry(header::CONTENT_SECURITY_POLICY).or_insert(
        axum::http::HeaderValue::from_static(
            "default-src 'self' 'unsafe-inline' data: blob: ws: wss:; script-src 'self'; \
             img-src 'self' data: blob: https://*.tile.openstreetmap.org; \
             object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'self';"
        ),
    );

    resp
}

#[allow(dead_code)]
pub fn require_admin(claims: &crate::auth::Claims) -> Result<(), (StatusCode, String)> {
    if !claims.role.eq_ignore_ascii_case("admin") && !claims.role.eq_ignore_ascii_case("root") {
        return Err((
            StatusCode::FORBIDDEN,
            "Forbidden: Administrative privileges required".to_string(),
        ));
    }
    Ok(())
}

pub fn require_write(claims: &crate::auth::Claims) -> Result<(), (StatusCode, String)> {
    if claims.role.eq_ignore_ascii_case("readonly") {
        return Err((
            StatusCode::FORBIDDEN,
            "Forbidden: Write operations not permitted for read-only user".to_string(),
        ));
    }
    Ok(())
}

pub fn is_public_route(path: &str) -> bool {
    // Non-API routes are frontend SPA routes and embedded static assets
    if !path.starts_with("/api/") {
        return true;
    }

    if path == "/api/health"
        || path == "/api/system/status"
        || path == "/api/config"
        || path == "/api/auth/login"
        || path == "/api/auth/login/2fa"
        || path == "/api/auth/password-reset"
        || path == "/api/auth/password-reset/request"
        || path == "/api/auth/password-reset/check"
        || path == "/api/auth/password-reset/complete"
        || path == "/api/auth/unlock"
        || path == "/api/auth/oidc/config"
        || path == "/api/auth/oidc/login"
        || path == "/api/auth/oidc/callback"
        || path == "/api/auth/logout"
        || path == "/api/public/fleet/join"
        || path == "/api/public/fleet/key"
        || path == "/api/public/https-certificate"
    {
        return true;
    }

    if path.starts_with("/api/public/shares/") || path.starts_with("/share/") {
        return true;
    }

    if path.starts_with("/api/auth/avatar/") {
        return true;
    }

    // Chewtoy files below a signed address: the handler checks the signature
    // (`/api/plugins/<id>/files/<signature>/...`)
    let parts: Vec<&str> = path.splitn(6, '/').collect();
    if parts.len() == 6 && parts[1] == "api" && parts[2] == "plugins" && parts[4] == "files" {
        return true;
    }

    false
}

/// Blocks requests that change something when another site's page makes the browser send them.
/// Sibling services under the same domain count as other sites. Requests that carry their own
/// `Authorization` header (scripts, API tokens, Fleet) are not ambient and pass.
pub async fn cross_site_guard(
    State(state): State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
    let safe_method = matches!(*req.method(), axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS);
    if safe_method || req.headers().contains_key(header::AUTHORIZATION) || is_same_origin_request(req.headers(), &state) {
        return Ok(next.run(req).await);
    }
    let client_ip = resolve_client_ip(req.headers(), None, &state.config.server.trusted_proxies);
    tracing::warn!(
        client_ip = %client_ip,
        path = %req.uri().path(),
        origin = %req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()).unwrap_or("-"),
        "Blocked cross-site request"
    );
    Err((
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({
            "error": "Cross-site request blocked",
            "code": "CROSS_SITE_BLOCKED"
        })),
    ))
}

/// Whether a browser on one of Brum's own pages sent this request. Used only to choose a log level:
/// browsers mark every request with `Sec-Fetch-Site`; older ones send `Origin` on fetches.
fn is_from_brum_page(headers: &HeaderMap) -> bool {
    match headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        Some(site) => site == "same-origin",
        None => headers.get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|o| origin_matches_host(o, headers)),
    }
}

/// Token rejections that happen in normal use: the login or API token simply expired,
/// or the session was ended (logout elsewhere, password change)
fn is_routine_token_rejection(err: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    if let Some(jwt) = err.downcast_ref::<jsonwebtoken::errors::Error>() {
        return matches!(jwt.kind(), jsonwebtoken::errors::ErrorKind::ExpiredSignature);
    }
    let msg = err.to_string();
    msg == "API token expired" || msg.starts_with("Session has ended")
}

/// Whether the browser says this request comes from Brum's own pages (or from an origin the admin trusts)
pub fn is_same_origin_request(headers: &HeaderMap, state: &AppState) -> bool {
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    let trusted_origin = origin.is_some_and(|o| {
        origin_matches_host(o, headers) || crate::server::terminal::is_ws_origin_allowed(o, headers, state)
    });
    // Modern browsers label every request; "none" means the user typed the address or used a bookmark
    if let Some(site) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        return matches!(site, "same-origin" | "none") || trusted_origin;
    }
    match origin {
        Some(_) => trusted_origin,
        // No browser markers at all: not a browser (curl, scripts), so no cookie was sent behind anyone's back
        None => true,
    }
}

fn origin_matches_host(origin: &str, headers: &HeaderMap) -> bool {
    let origin_host = origin.trim_end_matches('/').split_once("://").map(|(_, h)| h).unwrap_or("");
    headers.get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|host| !origin_host.is_empty() && origin_host.eq_ignore_ascii_case(host.trim()))
}

/// Safely percent-decodes a URL-encoded string without panicking on malformed sequences.
pub(crate) fn percent_decode(s: &str) -> String {
    let bytes_in = s.as_bytes();
    let mut bytes_out = Vec::with_capacity(bytes_in.len());
    let mut i = 0;
    while i < bytes_in.len() {
        if bytes_in[i] == b'%' && i + 2 < bytes_in.len() {
            let h1 = match bytes_in[i + 1] {
                b'0'..=b'9' => Some(bytes_in[i + 1] - b'0'),
                b'a'..=b'f' => Some(bytes_in[i + 1] - b'a' + 10),
                b'A'..=b'F' => Some(bytes_in[i + 1] - b'A' + 10),
                _ => None,
            };
            let h2 = match bytes_in[i + 2] {
                b'0'..=b'9' => Some(bytes_in[i + 2] - b'0'),
                b'a'..=b'f' => Some(bytes_in[i + 2] - b'a' + 10),
                b'A'..=b'F' => Some(bytes_in[i + 2] - b'A' + 10),
                _ => None,
            };
            if let (Some(d1), Some(d2)) = (h1, h2) {
                bytes_out.push((d1 << 4) | d2);
                i += 3;
                continue;
            }
        }
        bytes_out.push(bytes_in[i]);
        i += 1;
    }
    String::from_utf8_lossy(&bytes_out).to_string()
}

/// What an account that must choose a new password may still do: choose it, sign out, and what
/// the page needs to show the "Choose a new password" box (#205)
fn allowed_before_new_password(path: &str, method: &axum::http::Method) -> bool {
    matches!(path, "/api/auth/password" | "/api/auth/logout" | "/api/auth/me" | "/api/system/status" | "/api/health")
        || (method == axum::http::Method::GET && matches!(path, "/api/config" | "/api/user/preferences"))
}

/// What an account that must set up 2FA may still do (#206): set it up, sign out, and what the
/// page needs to show the setup box
fn allowed_before_two_factor_setup(path: &str, method: &axum::http::Method) -> bool {
    matches!(path, "/api/auth/2fa" | "/api/auth/2fa/setup" | "/api/auth/2fa/enable" | "/api/auth/lock" | "/api/auth/activity")
        || allowed_before_new_password(path, method)
}

/// What an account that must add and confirm an email address may still do (#207)
fn allowed_before_email(path: &str, method: &axum::http::Method) -> bool {
    // Two-factor setup comes first when both are required
    matches!(path, "/api/auth/email" | "/api/auth/email/code" | "/api/auth/email/confirm")
        || allowed_before_two_factor_setup(path, method)
}

/// What a locked login may still do (#206): unlock, sign out, lock again, and what the page
/// needs to show the lock screen
fn allowed_while_locked(path: &str) -> bool {
    matches!(path, "/api/auth/unlock" | "/api/auth/lock" | "/api/auth/logout" | "/api/auth/me" | "/api/system/status" | "/api/health" | "/api/config")
}

pub async fn auth_middleware(
    State(state): State<AppState>,
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
    let path = req.uri().path().to_string();

    // 1. Loopback Token Handshake for Private Per-User Desktop Instances
    let mut query_has_instance_token = false;
    let provided_instance_token = {
        let headers = req.headers();
        let from_header = headers
            .get("x-brum-instance-token")
            .or_else(|| headers.get("x-instance-token"))
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string());

        let from_cookie = headers
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|cookie_str| {
                for pair in cookie_str.split(';') {
                    let pair = pair.trim();
                    if let Some(tok) = pair.strip_prefix("brum_instance_token=") {
                        return Some(tok.trim().to_string());
                    }
                }
                None
            });

        let from_query = req.uri().query().and_then(|q| {
            for pair in q.split('&') {
                if let Some(tok) = pair.strip_prefix("instance_token=") {
                    query_has_instance_token = true;
                    return Some(tok.trim().to_string());
                }
            }
            None
        });

        from_header.or(from_cookie).or(from_query)
    };

    if let Some(ref inst) = state.instance_info {
        if !crate::instance::is_loopback_host(&state.config.server.host) {
            tracing::warn!("Instance token rejected: server is not bound to a loopback address");
            return Err((
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": "Access denied: Instance tokens are only valid on loopback bindings"
                })),
            ));
        }

        let is_valid_token = provided_instance_token.as_deref().map_or(false, |tok| {
            use subtle::ConstantTimeEq;
            bool::from(tok.as_bytes().ct_eq(inst.instance_token.as_bytes()))
        });

        if is_valid_token {
            let home_dir = dirs::home_dir()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| "/".to_string());
            let claims = crate::auth::Claims {
                sub: inst.owner.clone(),
                role: "admin".to_string(),
                home_dir,
                is_pam: false,
                allowed_roots: Some("[\"*\"]".to_string()),
                token_id: None,
                exp: 9999999999,
                shell: None,
                session_gen: 0,
                sid: None,
                origin: None,
                pwc: false,
                iat: 0,
                mfa: false,
            };
            req.extensions_mut().insert(claims);

            let mut resp = next.run(req).await;
            if query_has_instance_token {
                let cookie_val = format!(
                    "brum_instance_token={}; Path=/; HttpOnly; SameSite=Lax; Max-Age=31536000",
                    inst.instance_token
                );
                if let Ok(hv) = axum::http::HeaderValue::from_str(&cookie_val) {
                    resp.headers_mut().insert(axum::http::header::SET_COOKIE, hv);
                }
            }
            return Ok(resp);
        }

        // Token invalid or missing on private per-user instance:
        // Allow public discovery and login endpoints, but block all protected data
        if is_public_route(&path) {
            return Ok(next.run(req).await);
        }

        return Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "Unauthorized loopback access: instance token missing or invalid",
                "owner": inst.owner
            })),
        ));
    }

    // 2. Standalone desktop or auth-disabled instances bypass auth checks with local admin claims
    if !state.config.server.enable_auth || state.config.server.standalone {
        // Login off on a network address is only allowed behind a login-handling proxy:
        // anyone reaching Brum around that proxy is turned away
        if !state.config.server.standalone && !crate::instance::is_loopback_host(&state.config.server.host) {
            let peer = req.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|ci| ci.0.ip());
            let via_proxy = peer.is_some_and(|ip| {
                ip.is_loopback() || is_ip_trusted(&ip.to_string(), &state.config.server.trusted_proxies)
            });
            if !via_proxy {
                tracing::warn!(peer = ?peer, path = %path, "Rejected request that bypassed the trusted proxy while login is off");
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({
                        "error": "Login is off on this server; it only accepts requests through its trusted proxy",
                        "code": "PROXY_REQUIRED"
                    })),
                ));
            }
        }
        let current_user = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "user".to_string());
        let home_dir = dirs::home_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| "/".to_string());
        let claims = crate::auth::Claims {
            sub: current_user,
            role: "admin".to_string(),
            home_dir,
            is_pam: false,
            allowed_roots: Some("[\"*\"]".to_string()),
            token_id: None,
            exp: 9999999999,
            shell: None,
            session_gen: 0,
            sid: None,
            origin: None,
            pwc: false,
            iat: 0,
            mfa: false,
        };
        req.extensions_mut().insert(claims);
        return Ok(next.run(req).await);
    }

    let is_pub = is_public_route(&path);

    // 2. Collect candidate tokens in prioritized order.
    // On WebSocket upgrade requests, the browser cannot attach custom Authorization headers
    // and sends ambient cookies automatically. If ambient cookies are stale, an explicit
    // client-provided query token (?token=... or ?cd_token=...) MUST take precedence over cookies.
    // In all cases, multiple candidate tokens are tried so a stale cookie does not block a valid token.
    let is_ws_upgrade = path.starts_with("/api/ws/")
        || path.contains("/api/ws/")
        || path == "/api/terminal/ws"
        || path.ends_with("/api/terminal/ws")
        || path.ends_with("/ws")
        || req.headers().get(header::UPGRADE)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.eq_ignore_ascii_case("websocket"))
            .unwrap_or(false);

    let mut query_token = None;
    if let Some(q) = req.uri().query() {
        for pair in q.split('&') {
            if let Some(tok) = pair.strip_prefix("token=").or_else(|| pair.strip_prefix("cd_token=")) {
                let trimmed = tok.trim();
                if !trimmed.is_empty() && trimmed != "undefined" && trimmed != "null" {
                    query_token = Some(trimmed.to_string());
                    break;
                }
            }
        }
    }

    let mut candidates: Vec<String> = Vec::new();

    // A. Explicit Authorization header (Bearer ...)
    if let Some(h) = req.headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer ").or_else(|| Some(h)))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && *s != "undefined" && *s != "null")
    {
        let decoded = percent_decode(h);
        if decoded != h {
            candidates.push(decoded);
        }
        candidates.push(h.to_string());
    }

    // B. Query parameter (prioritized before ambient cookies on WebSocket upgrade requests)
    if is_ws_upgrade {
        if let Some(ref tok) = query_token {
            let decoded = percent_decode(tok);
            if decoded != *tok {
                candidates.push(decoded);
            }
            candidates.push(tok.clone());
        }
    }

    // C. Login cookie: this Brum's own first, then the older shared name
    candidates.extend(crate::server::session_cookie::tokens_from_cookies(req.headers()));

    // Other requests never take a token from the address: addresses end up in proxy logs,
    // browser history and Referer headers. The browser's login cookie covers downloads and media.

    let client_ip = resolve_client_ip(req.headers(), None, &state.config.server.trusted_proxies);
    let origin_str = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()).unwrap_or("-");

    let mut last_err = None;
    let mut verified_claims = None;

    let mut verified_token = None;
    for candidate in &candidates {
        match state.auth.verify_token(candidate) {
            Ok(claims) => {
                verified_claims = Some(claims);
                verified_token = Some(candidate.clone());
                break;
            }
            Err(err) => {
                last_err = Some(err);
            }
        }
    }

    if let Some(claims) = verified_claims {
        tracing::debug!(
            client_ip = %client_ip,
            user = %claims.sub,
            role = %claims.role,
            origin = %origin_str,
            path = %path,
            "Request authenticated"
        );
        // A browser signed in with its login cookie sends no Authorization header. Handlers that
        // read the header still see the verified login. This stays inside the server: the
        // cross-site guard has already run, and the header is never sent back to the browser.
        if !req.headers().contains_key(header::AUTHORIZATION) {
            if let Some(hv) = verified_token.and_then(|t| axum::http::HeaderValue::from_str(&format!("Bearer {t}")).ok()) {
                req.headers_mut().insert(header::AUTHORIZATION, hv);
            }
        }
        // #205: an account that must choose a new password can do nothing else first. The login
        // carries the mark, so other Fleet machines refuse too; API tokens are checked here.
        let must_change = claims.pwc || (claims.token_id.is_some() && state.auth.must_change_password(&claims.sub));
        if must_change && !allowed_before_new_password(&path, req.method()) && !is_pub {
            return Err((
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": "You must choose a new password before continuing",
                    "code": "password_change_required"
                })),
            ));
        }
        // #206: an account whose role must use 2FA sets it up first. API tokens of such an account
        // wait too; a login made with a code on another Fleet machine already has a second factor.
        if !must_change && !is_pub && !allowed_before_two_factor_setup(&path, req.method()) && state.auth.needs_two_factor_setup(&claims) {
            return Err((
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": "Set up two-factor authentication before continuing",
                    "code": "two_factor_setup_required"
                })),
            ));
        }
        // #207: an account whose role must have a confirmed email address adds one first
        if !must_change && !is_pub && !allowed_before_email(&path, req.method())
            && state.auth.needs_email(&claims, || crate::server::email::can_send(&crate::server::email::current(&state)))
        {
            return Err((
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": "Add and confirm your email address before continuing",
                    "code": "email_required"
                })),
            ));
        }
        // #206: the admin's sign-in and locking rules (login lifetime, lock and sign out when idle)
        let tasks = state.tasks.clone();
        let user = claims.sub.clone();
        match state.auth.check_session(&claims, move || tasks.has_running_for(&user)) {
            crate::auth::session::SessionStatus::Ended(why) => {
                if is_pub {
                    // Public pages work without a login
                    return Ok(next.run(req).await);
                }
                return Err((
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({ "error": why, "code": "session_expired" })),
                ));
            }
            crate::auth::session::SessionStatus::Locked if !is_pub && !allowed_while_locked(&path) => {
                return Err((
                    StatusCode::LOCKED,
                    Json(serde_json::json!({ "error": "The screen is locked. Unlock it to continue.", "code": "session_locked" })),
                ));
            }
            _ => {}
        }
        req.extensions_mut().insert(claims);
        return Ok(next.run(req).await);
    }

    if let Some(err) = last_err {
        if is_pub {
            tracing::trace!(
                client_ip = %client_ip,
                path = %path,
                origin = %origin_str,
                "Public route accessed with unverified token"
            );
            Ok(next.run(req).await)
        } else {
            // An expired or ended session is routine; a forged, foreign or revoked token is not
            if is_routine_token_rejection(err.as_ref()) {
                tracing::info!(
                    client_ip = %client_ip,
                    path = %path,
                    origin = %origin_str,
                    reason = %err,
                    "Request with an expired session"
                );
            } else {
                tracing::warn!(
                    client_ip = %client_ip,
                    path = %path,
                    origin = %origin_str,
                    error = %err,
                    "Unauthorized request: invalid token"
                );
            }
            Err((
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "error": format!("Unauthorized: {}", err),
                    "code": "UNAUTHORIZED"
                })),
            ))
        }
    } else {
        if is_pub {
            tracing::trace!(
                client_ip = %client_ip,
                path = %path,
                origin = %origin_str,
                "Public route accessed"
            );
            Ok(next.run(req).await)
        } else {
            // Brum's own page asking while nobody is logged in (session check on refresh) is routine;
            // the same request from anywhere else (bots, scripts, probes) is worth a look
            if is_from_brum_page(req.headers()) {
                tracing::info!(
                    client_ip = %client_ip,
                    path = %path,
                    origin = %origin_str,
                    "Request from Brum's page while not logged in"
                );
            } else {
                tracing::warn!(
                    client_ip = %client_ip,
                    path = %path,
                    origin = %origin_str,
                    "Unauthorized request: authentication credentials missing"
                );
            }
            Err((
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "error": "Unauthorized: Authentication required",
                    "code": "UNAUTHORIZED"
                })),
            ))
        }
    }
}

pub fn extract_claims_or_local(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<crate::auth::Claims, (StatusCode, String)> {
    if !state.config.server.enable_auth || state.config.server.standalone {
        let current_user = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "user".to_string());
        let home_dir = dirs::home_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| "/".to_string());
        return Ok(crate::auth::Claims {
            sub: current_user,
            role: "admin".to_string(),
            home_dir,
            is_pam: false,
            allowed_roots: Some("[\"*\"]".to_string()),
            token_id: None,
            exp: 9999999999,
            shell: None,
            session_gen: 0,
            sid: None,
            origin: None,
            pwc: false,
            iat: 0,
            mfa: false,
        });
    }

    let auth_header = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok());
    if let Some(token_str) = auth_header.and_then(|h| h.strip_prefix("Bearer ").or_else(|| Some(h))) {
        let trimmed = token_str.trim();
        if !trimmed.is_empty() && trimmed != "undefined" && trimmed != "null" {
            if let Ok(claims) = state.auth.verify_token(trimmed) {
                return Ok(claims);
            }
            let decoded = percent_decode(trimmed);
            if decoded != trimmed {
                if let Ok(claims) = state.auth.verify_token(&decoded) {
                    return Ok(claims);
                }
            }
        }
    }

    // Login cookie: this Brum's own first, then the older shared name
    for tok in crate::server::session_cookie::tokens_from_cookies(headers) {
        if let Ok(claims) = state.auth.verify_token(&tok) {
            return Ok(claims);
        }
    }

    Err((StatusCode::UNAUTHORIZED, "Missing authorization token".to_string()))
}

pub fn normalize_path(path: &Path) -> PathBuf {
    let clean = crate::vfs::local::clean_path_buf(path);
    let clean_str = clean.to_string_lossy();
    if clean_str.starts_with(r"\\") || clean_str.starts_with("//") {
        let is_forward = clean_str.starts_with("//");
        let sep = if is_forward { '/' } else { '\\' };
        let prefix = if is_forward { "//" } else { r"\\" };
        let trimmed = clean_str.trim_start_matches(['\\', '/']);
        let mut segments: Vec<&str> = Vec::new();
        for seg in trimmed.split(['\\', '/']) {
            if seg.is_empty() || seg == "." {
                continue;
            } else if seg == ".." {
                segments.pop();
            } else {
                segments.push(seg);
            }
        }
        if segments.is_empty() {
            return PathBuf::from(prefix);
        }
        let joined = segments.join(&sep.to_string());
        return PathBuf::from(format!("{}{}", prefix, joined));
    }

    let mut components = Vec::new();
    for component in clean.components() {
        match component {
            std::path::Component::Prefix(..) => {
                components.clear();
                components.push(component);
            }
            std::path::Component::RootDir => {
                if let Some(std::path::Component::Prefix(..)) = components.first() {
                    components.truncate(1);
                    components.push(component);
                } else {
                    components.clear();
                    components.push(component);
                }
            }
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if let Some(last) = components.last() {
                    if last != &std::path::Component::RootDir && !matches!(last, std::path::Component::Prefix(..)) {
                        components.pop();
                    }
                }
            }
            std::path::Component::Normal(..) => components.push(component),
        }
    }
    if components.len() == 1 && matches!(components.first(), Some(std::path::Component::Prefix(..))) {
        components.push(std::path::Component::RootDir);
    }
    components.into_iter().collect()
}

pub fn sanitize_uploaded_file_name(raw: &str) -> String {
    let clean = raw.trim();
    // Strip Windows drive letter prefix (e.g. "C:", "D:")
    let without_drive = if clean.len() >= 2 && clean.as_bytes()[1] == b':' && clean.as_bytes()[0].is_ascii_alphabetic() {
        &clean[2..]
    } else {
        clean
    };
    // Split on both '/' and '\\' and take the last component
    let filename = without_drive
        .split(|c| c == '/' || c == '\\')
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .last()
        .unwrap_or("upload.bin");

    // Filter out control characters
    let sanitized: String = filename.chars().filter(|c| !c.is_control()).collect();
    if sanitized.is_empty() {
        "upload.bin".to_string()
    } else {
        sanitized
    }
}

pub fn sanitize_uploaded_relative_path(raw: &str) -> String {
    let clean = raw.trim();
    // Strip Windows drive letter prefix (e.g. "C:", "D:")
    let without_drive = if clean.len() >= 2 && clean.as_bytes()[1] == b':' && clean.as_bytes()[0].is_ascii_alphabetic() {
        &clean[2..]
    } else {
        clean
    };

    let mut parts = Vec::new();
    for seg in without_drive.split(|c| c == '/' || c == '\\') {
        let seg_clean = seg.trim();
        if seg_clean.is_empty() || seg_clean == "." || seg_clean == ".." {
            continue;
        }
        // Filter out control characters
        let sanitized: String = seg_clean.chars().filter(|c| !c.is_control()).collect();
        if !sanitized.is_empty() && sanitized != "." && sanitized != ".." {
            parts.push(sanitized);
        }
    }

    if parts.is_empty() {
        "upload.bin".to_string()
    } else {
        parts.join("/")
    }
}

pub fn path_starts_with_case_insensitive(path: &Path, prefix: &Path) -> bool {
    let path = crate::vfs::local::clean_path_buf(path);
    let prefix = crate::vfs::local::clean_path_buf(prefix);

    let path_comps: Vec<_> = path.components().collect();
    let prefix_comps: Vec<_> = prefix.components().collect();

    if prefix_comps.len() > path_comps.len() {
        return false;
    }

    // Check if this is a Windows path (drive prefix or UNC prefix or Windows OS)
    let is_windows_path = cfg!(windows)
        || path_comps.first().map_or(false, |c| match c {
            std::path::Component::Prefix(..) => true,
            std::path::Component::Normal(n) => {
                let s = n.to_string_lossy();
                s.len() == 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1] == b':'
            }
            _ => false,
        })
        || prefix_comps.first().map_or(false, |c| match c {
            std::path::Component::Prefix(..) => true,
            std::path::Component::Normal(n) => {
                let s = n.to_string_lossy();
                s.len() == 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1] == b':'
            }
            _ => false,
        });

    for (p_comp, pre_comp) in path_comps.iter().zip(prefix_comps.iter()) {
        match (p_comp, pre_comp) {
            (std::path::Component::Prefix(p_prefix), std::path::Component::Prefix(pre_prefix)) => {
                let p_kind = p_prefix.kind();
                let pre_kind = pre_prefix.kind();
                match (p_kind, pre_kind) {
                    (std::path::Prefix::Disk(d1), std::path::Prefix::Disk(d2))
                    | (std::path::Prefix::VerbatimDisk(d1), std::path::Prefix::Disk(d2))
                    | (std::path::Prefix::Disk(d1), std::path::Prefix::VerbatimDisk(d2))
                    | (std::path::Prefix::VerbatimDisk(d1), std::path::Prefix::VerbatimDisk(d2)) => {
                        if !d1.eq_ignore_ascii_case(&d2) {
                            return false;
                        }
                    }
                    (std::path::Prefix::UNC(s1, sh1), std::path::Prefix::UNC(s2, sh2))
                    | (std::path::Prefix::VerbatimUNC(s1, sh1), std::path::Prefix::UNC(s2, sh2))
                    | (std::path::Prefix::UNC(s1, sh1), std::path::Prefix::VerbatimUNC(s2, sh2))
                    | (std::path::Prefix::VerbatimUNC(s1, sh1), std::path::Prefix::VerbatimUNC(s2, sh2)) => {
                        if !s1.to_string_lossy().eq_ignore_ascii_case(&s2.to_string_lossy())
                            || !sh1.to_string_lossy().eq_ignore_ascii_case(&sh2.to_string_lossy())
                        {
                            return false;
                        }
                    }
                    _ => {
                        if p_prefix.as_os_str().to_string_lossy().to_ascii_lowercase()
                            != pre_prefix.as_os_str().to_string_lossy().to_ascii_lowercase()
                        {
                            return false;
                        }
                    }
                }
            }
            (std::path::Component::RootDir, std::path::Component::RootDir) => {}
            (std::path::Component::Normal(p_str), std::path::Component::Normal(pre_str)) => {
                if is_windows_path {
                    if !p_str.to_string_lossy().eq_ignore_ascii_case(&pre_str.to_string_lossy()) {
                        return false;
                    }
                } else {
                    if p_str != pre_str {
                        return false;
                    }
                }
            }
            _ => {
                if p_comp != pre_comp {
                    return false;
                }
            }
        }
    }

    true
}

pub fn is_root_path(path: &Path) -> bool {
    let clean = crate::vfs::local::clean_path_buf(path);
    let s = clean.to_string_lossy();
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed == "/" || trimmed == "\\" {
        return true;
    }
    let comps: Vec<_> = clean.components().collect();
    if comps.is_empty() {
        return true;
    }
    let has_normal = comps.iter().any(|c| matches!(c, std::path::Component::Normal(..)));
    if !has_normal {
        return true;
    }
    if trimmed.len() <= 3 && trimmed.as_bytes().get(1) == Some(&b':') {
        return true;
    }
    false
}

/// True when the path is a full path on this system (`/home/bolt` on Linux, `C:\\Users\\bolt`
/// on Windows). A path from the other kind of system is not.
pub fn is_local_absolute_path(path: &str) -> bool {
    Path::new(path.trim()).is_absolute()
}

/// Windows: whether a path is inside the Windows folder, where Brum never makes personal folders
fn inside_windows_folder(path: &str) -> bool {
    #[cfg(windows)]
    {
        std::env::var("SystemRoot").map(|root| crate::config::path_is_inside(path, &root)).unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

pub fn resolve_effective_home(claims: &crate::auth::Claims, state: &AppState) -> Option<String> {
    let scheme = state.config.storage.home_fallback_scheme.to_lowercase();
    let is_admin = claims.role.eq_ignore_ascii_case("admin");

    // 1. "roots_only" scheme: Do not inject personal home directory if storage roots are configured
    if scheme == "roots_only" && !state.config.storage.roots.is_empty() {
        return None;
    }

    let raw_home = claims.home_dir.trim();
    // A home folder that is not a full path on this system (for example a Windows path in a
    // login issued by a Windows Fleet node) is not a place on this machine: ignore it rather
    // than creating it as a folder with that literal name
    let raw_home = if raw_home.is_empty() || is_local_absolute_path(raw_home) {
        raw_home
    } else {
        tracing::debug!(user = %claims.sub, home = %raw_home, "Ignoring a home folder that is not a full path on this system");
        ""
    };

    // Sanitize username for template substitution
    let safe_username: String = claims.sub.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.').collect();
    let sub_name = if safe_username.is_empty() { "user" } else { &safe_username };

    // Determine candidate path
    let candidate = if !raw_home.is_empty() && (!is_root_path(Path::new(raw_home)) || state.config.storage.allow_entire_system) {
        raw_home.to_string()
    } else {
        state.config.storage.default_user_home_template.replace("{username}", sub_name)
    };

    let candidate_path = Path::new(&candidate);

    // If candidate path is valid, check if it exists or auto-create it
    if !is_root_path(candidate_path) || state.config.storage.allow_entire_system {
        if candidate_path.is_dir() {
            return Some(candidate);
        }
        if state.config.storage.auto_create_home_dirs && candidate_path.is_absolute() && !inside_windows_folder(&candidate) {
            let _ = std::fs::create_dir_all(candidate_path);
            if candidate_path.is_dir() {
                return Some(candidate);
            }
        }
    }

    // 2. "strict" scheme: Do not fall back
    if scheme == "strict" {
        if candidate_path.is_dir() {
            return Some(candidate);
        }
        return None;
    }

    // 3. "auto" scheme: Graceful fallback cascade
    // Fallback A: First accessible configured storage root
    for root in &state.config.storage.roots {
        let role_ok = root.allowed_roles.is_empty() || root.allowed_roles.iter().any(|r| r.eq_ignore_ascii_case(&claims.role));
        let user_ok = is_admin || claims.allowed_roots.as_deref().map_or(false, |r| r.contains('*') || r.contains(&root.id) || r.contains(&root.path));
        if role_ok && user_ok && Path::new(&root.path).is_dir() {
            return Some(root.path.clone());
        }
    }

    // Fallback B: Container /data directory
    if crate::config::in_container() && Path::new("/data").is_dir() {
        let container_user_dir = format!("/data/users/{}", sub_name);
        if state.config.storage.auto_create_home_dirs {
            let _ = std::fs::create_dir_all(&container_user_dir);
        }
        if Path::new(&container_user_dir).is_dir() {
            return Some(container_user_dir);
        }
        return Some("/data".to_string());
    }

    // Fallback C: Real process user home if accessible and not root
    if let Some(home) = dirs::home_dir() {
        if !is_root_path(&home) && home.is_dir() {
            return Some(home.to_string_lossy().to_string());
        }
    }

    // Fallback D: App local data directory (~/.local/share/brum/users/{username} or %LOCALAPPDATA%/brum/users/{username})
    if let Some(data_dir) = dirs::data_local_dir() {
        let app_user_dir = data_dir.join("brum").join("users").join(sub_name);
        if state.config.storage.auto_create_home_dirs {
            let _ = std::fs::create_dir_all(&app_user_dir);
        }
        if app_user_dir.is_dir() {
            return Some(app_user_dir.to_string_lossy().to_string());
        }
    }

    if candidate_path.is_dir() || state.config.storage.allow_entire_system {
        Some(candidate)
    } else {
        None
    }
}

pub fn is_path_or_canonical_within(target: &Path, root: &Path) -> bool {
    let norm_target = normalize_path(target);
    let norm_root = normalize_path(root);
    if path_starts_with_case_insensitive(&norm_target, &norm_root) {
        let canonical_target = if let Ok(canonical) = target.canonicalize() {
            Some(canonical)
        } else {
            let mut tail_components = Vec::new();
            let mut curr = target;
            while !curr.exists() {
                // If curr exists as a symlink (dangling symlink), resolve its target and enforce boundary checks
                if let Ok(meta) = std::fs::symlink_metadata(curr) {
                    if meta.file_type().is_symlink() {
                        let link_target = match std::fs::read_link(curr) {
                            Ok(t) => t,
                            Err(_) => return false,
                        };

                        let mut resolved = if link_target.is_relative() {
                            curr.parent().map(|p| p.join(&link_target)).unwrap_or(link_target)
                        } else {
                            link_target
                        };

                        // Follow chained symlinks up to max depth 32
                        let mut depth = 0;
                        while depth < 32 {
                            if let Ok(m) = std::fs::symlink_metadata(&resolved) {
                                if m.file_type().is_symlink() {
                                    depth += 1;
                                    if let Ok(next) = std::fs::read_link(&resolved) {
                                        resolved = if next.is_relative() {
                                            resolved.parent().map(|p| p.join(&next)).unwrap_or(next)
                                        } else {
                                            next
                                        };
                                        continue;
                                    } else {
                                        return false;
                                    }
                                }
                            }
                            break;
                        }
                        if depth >= 32 {
                            return false;
                        }

                        // Append any trailing components that followed this dangling symlink
                        for part in tail_components.into_iter().rev() {
                            resolved.push(part);
                        }

                        let resolved_norm = normalize_path(&resolved);
                        let canonical_resolved = if let Ok(can) = resolved_norm.canonicalize() {
                            can
                        } else {
                            let mut d_tail = Vec::new();
                            let mut d_curr = resolved_norm.as_path();
                            while !d_curr.exists() {
                                if let Some(name) = d_curr.file_name() {
                                    d_tail.push(name.to_os_string());
                                } else {
                                    break;
                                }
                                if let Some(parent) = d_curr.parent() {
                                    d_curr = parent;
                                } else {
                                    break;
                                }
                            }
                            if d_curr.exists() {
                                if let Ok(mut can_anc) = d_curr.canonicalize() {
                                    for part in d_tail.into_iter().rev() {
                                        can_anc.push(part);
                                    }
                                    can_anc
                                } else {
                                    crate::vfs::local::clean_path_buf(&resolved_norm)
                                }
                            } else {
                                crate::vfs::local::clean_path_buf(&resolved_norm)
                            }
                        };

                        let canonical_root = root.canonicalize().unwrap_or_else(|_| norm_root.clone());
                        let clean_target = crate::vfs::local::clean_path_buf(&canonical_resolved);
                        let clean_root = crate::vfs::local::clean_path_buf(&canonical_root);
                        return path_starts_with_case_insensitive(&clean_target, &clean_root);
                    }
                }

                if let Some(file_name) = curr.file_name() {
                    tail_components.push(file_name.to_os_string());
                } else {
                    break;
                }
                if let Some(parent) = curr.parent() {
                    curr = parent;
                } else {
                    break;
                }
            }

            if curr.exists() {
                if let Ok(mut canonical_ancestor) = curr.canonicalize() {
                    for part in tail_components.into_iter().rev() {
                        canonical_ancestor.push(part);
                    }
                    Some(canonical_ancestor)
                } else {
                    None
                }
            } else {
                None
            }
        };

        if let Some(canonical_target) = canonical_target {
            let canonical_root = root.canonicalize().unwrap_or_else(|_| norm_root.clone());
            let clean_target = crate::vfs::local::clean_path_buf(&canonical_target);
            let clean_root = crate::vfs::local::clean_path_buf(&canonical_root);
            if !path_starts_with_case_insensitive(&clean_target, &clean_root) {
                return false;
            }
        }
        return true;
    }
    false
}

/// Determines if an IP address belongs to loopback, link-local, cloud metadata, or unspecified ranges.
pub fn is_prohibited_remote_ip(ip: &IpAddr, allow_loopback: bool) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            // Loopback: 127.0.0.0/8
            if !allow_loopback && (octets[0] == 127 || v4.is_loopback()) {
                return true;
            }
            // Link-local / Cloud Metadata: 169.254.0.0/16
            if octets[0] == 169 && octets[1] == 254 {
                return true;
            }
            // Current network / Unspecified: 0.0.0.0/8
            if octets[0] == 0 || v4.is_unspecified() {
                return true;
            }
            // Broadcast: 255.255.255.255
            if v4.is_broadcast() {
                return true;
            }
            false
        }
        IpAddr::V6(v6) => {
            let octets = v6.octets();
            // Loopback: ::1
            if !allow_loopback && v6.is_loopback() {
                return true;
            }
            // Unspecified: ::
            if v6.is_unspecified() {
                return true;
            }
            // Link-local: fe80::/10
            if octets[0] == 0xfe && (octets[1] & 0xc0) == 0x80 {
                return true;
            }
            // IPv4-mapped IPv6 (::ffff:x.x.x.x)
            if octets[0..10] == [0; 10] && octets[10] == 0xff && octets[11] == 0xff {
                let v4 = Ipv4Addr::new(octets[12], octets[13], octets[14], octets[15]);
                return is_prohibited_remote_ip(&IpAddr::V4(v4), allow_loopback);
            }
            // IPv4-compatible IPv6 (::x.x.x.x)
            if octets[0..12] == [0; 12] && (octets[12] != 0 || octets[13] != 0 || octets[14] != 0 || octets[15] > 1) {
                let v4 = Ipv4Addr::new(octets[12], octets[13], octets[14], octets[15]);
                return is_prohibited_remote_ip(&IpAddr::V4(v4), allow_loopback);
            }
            false
        }
    }
}

/// Validates whether a remote hostname/IP targets internal infrastructure (anti-SSRF check).
pub fn is_prohibited_remote_host(host: &str, allow_loopback: bool) -> bool {
    let clean_host = host
        .trim()
        .trim_matches('[')
        .trim_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();

    if clean_host.is_empty() {
        return true;
    }

    // 1. Hostname checks for loopback and cloud metadata
    if !allow_loopback && (clean_host == "localhost" || clean_host.ends_with(".localhost")) {
        return true;
    }
    if clean_host == "metadata.google.internal"
        || clean_host.ends_with(".metadata.google.internal")
        || clean_host == "instance-data"
        || clean_host.ends_with(".instance-data")
    {
        return true;
    }

    // 2. Direct IP parsing (standard IPv4 / IPv6)
    if let Ok(ip) = clean_host.parse::<IpAddr>() {
        return is_prohibited_remote_ip(&ip, allow_loopback);
    }

    // 3. Decimal integer notation (e.g. 2130706433 -> 127.0.0.1)
    if let Ok(num) = clean_host.parse::<u32>() {
        let v4 = Ipv4Addr::from(num);
        return is_prohibited_remote_ip(&IpAddr::V4(v4), allow_loopback);
    }

    // 4. Hex / Octal dotted IPv4 parsing (e.g. 0177.0.0.1, 0x7f.0.0.1)
    let parts: Vec<&str> = clean_host.split('.').collect();
    if parts.len() == 4 {
        let mut octets = [0u8; 4];
        let mut parsed_all = true;
        for (i, p) in parts.iter().enumerate() {
            let val = if p.starts_with("0x") || p.starts_with("0X") {
                u8::from_str_radix(&p[2..], 16).ok()
            } else if p.starts_with('0') && p.len() > 1 {
                u8::from_str_radix(&p[1..], 8).ok()
            } else {
                p.parse::<u8>().ok()
            };
            if let Some(v) = val {
                octets[i] = v;
            } else {
                parsed_all = false;
                break;
            }
        }
        if parsed_all {
            let v4 = Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3]);
            if is_prohibited_remote_ip(&IpAddr::V4(v4), allow_loopback) {
                return true;
            }
        }
    }

    // 5. DNS resolution check (detect domains resolving to loopback/metadata targets)
    if let Ok(addrs) = (clean_host.as_str(), 80).to_socket_addrs() {
        for addr in addrs {
            if is_prohibited_remote_ip(&addr.ip(), allow_loopback) {
                return true;
            }
        }
    }

    false
}

/// Extracts the scheme and target host from a remote network URI.
/// Returns Some((scheme, host)) if the path starts with a recognized network protocol.
pub fn extract_remote_scheme_host(raw_path: &str) -> Option<(String, String)> {
    let (scheme, remainder) = raw_path.split_once("://")?;
    let scheme_lower = scheme.to_ascii_lowercase();
    match scheme_lower.as_str() {
        "sftp" | "ssh" | "rclone" | "fleet" | "smb" | "samba" | "webdav" | "webdavs" | "s3" | "s3s" | "nfs" | "http" | "https" => {}
        _ => return None,
    }

    let authority = remainder.split(['/', '?', '#']).next().unwrap_or(remainder);
    let host_port = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);

    let host = if host_port.starts_with('[') {
        if let Some(end_bracket) = host_port.find(']') {
            &host_port[1..end_bracket]
        } else {
            host_port
        }
    } else if let Some(colon_idx) = host_port.find(':') {
        &host_port[..colon_idx]
    } else {
        host_port
    };

    Some((scheme_lower, host.trim().to_string()))
}

/// What one entry of a person's allowed folders grants in cloud storage (rclone)
enum RcloneGrant {
    All,
    /// One remote or a folder in it, as a canonical `rclone://remote/path`
    Within(String),
    None,
}

fn rclone_root_grant(root: &str) -> RcloneGrant {
    let r = root.trim();
    if r == "remote" || r == "*://*" || r.eq_ignore_ascii_case("rclone") || r.eq_ignore_ascii_case("rclone://*") {
        return RcloneGrant::All;
    }
    if r.len() > 9 && r[..9].eq_ignore_ascii_case("rclone://") {
        if let Ok(Some(l)) = crate::vfs::rclone::parse(r) {
            return RcloneGrant::Within(l.uri());
        }
    }
    RcloneGrant::None
}

/// Whether this person may use cloud storage (rclone) at all
pub fn rclone_any_allowed(claims: &crate::auth::Claims) -> bool {
    if claims.role.eq_ignore_ascii_case("admin") {
        return true;
    }
    let roots: Vec<String> = claims.allowed_roots.as_deref().and_then(|json| serde_json::from_str(json).ok()).unwrap_or_default();
    roots.iter().any(|r| !matches!(rclone_root_grant(r), RcloneGrant::None))
}

/// Whether this person may open (part of) a remote, for the list of remotes at `rclone://`
pub fn rclone_remote_allowed(claims: &crate::auth::Claims, remote: &str) -> bool {
    if claims.role.eq_ignore_ascii_case("admin") {
        return true;
    }
    let roots: Vec<String> = claims.allowed_roots.as_deref().and_then(|json| serde_json::from_str(json).ok()).unwrap_or_default();
    let top = format!("rclone://{remote}");
    roots.iter().any(|r| match rclone_root_grant(r) {
        RcloneGrant::All => true,
        RcloneGrant::Within(root) => root == top || root.starts_with(&format!("{top}/")),
        RcloneGrant::None => false,
    })
}

/// Returns the on-disk file behind a vault://, archive:// or image:// path
fn virtual_container_file(raw_path: &str) -> Option<String> {
    if raw_path.starts_with("archive://") {
        return Some(crate::vfs::archive::ArchiveHandler::normalize_archive_path(raw_path).1);
    }
    let rest = raw_path.strip_prefix("vault://").or_else(|| raw_path.strip_prefix("image://"))?;
    Some(rest.split_once('#').map_or(rest, |(file, _)| file).to_string())
}

/// Validates a caller-supplied trash folder; the admin-configured folder is trusted as-is
pub fn validate_custom_trash_dir(
    state: &AppState,
    headers: &HeaderMap,
    requested: Option<&str>,
    is_write: bool,
) -> Result<Option<String>, (StatusCode, String)> {
    let requested = match requested.map(str::trim).filter(|s| !s.is_empty()) {
        Some(dir) => dir,
        None => return Ok(None),
    };
    if state.config.paranoid.custom_trash_dir.as_deref() == Some(requested) {
        return Ok(Some(requested.to_string()));
    }
    validate_path_access(state, headers, requested, is_write).map(Some)
}

/// Checks that the signed-in person may read (or change) `raw_path`, and returns it as a full
/// path on this machine. Changing a folder is refused when a folder rule protects something
/// inside it (#193).
pub fn validate_path_access(
    state: &AppState,
    headers: &HeaderMap,
    raw_path: &str,
    is_write: bool,
) -> Result<String, (StatusCode, String)> {
    let path = validate_path_access_inner(state, headers, raw_path, is_write)?;
    if is_write && !path.contains("://") {
        let claims = extract_claims_or_local(state, headers)?;
        if let Some(rule) = protected_below(state, &claims.sub, &claims.role, Path::new(&path), true) {
            return Err((StatusCode::FORBIDDEN, format!("Access denied: {} is {} for you (folder rule on this machine), so the folder around it cannot be changed as a whole", rule.path, rule.access.describe())));
        }
    }
    Ok(path)
}

/// Like `validate_path_access`, for reading a whole folder at once (copying, packing,
/// downloading, backing up): refused when it holds a folder the person may not read
pub fn validate_tree_access(state: &AppState, headers: &HeaderMap, raw_path: &str, is_write: bool) -> Result<String, (StatusCode, String)> {
    let path = validate_path_access(state, headers, raw_path, is_write)?;
    if !path.contains("://") {
        let claims = extract_claims_or_local(state, headers)?;
        if let Some(rule) = protected_below(state, &claims.sub, &claims.role, Path::new(&path), false) {
            return Err((StatusCode::FORBIDDEN, format!("Access denied: this folder holds {}, which a folder rule on this machine keeps you out of", rule.path)));
        }
    }
    Ok(path)
}

/// A folder rule for this person on something strictly inside `path` that keeps them out
/// (or, with `for_write`, from changing it). Admins have none.
pub fn protected_below(state: &AppState, user: &str, role: &str, path: &Path, for_write: bool) -> Option<crate::tools::access::Rule> {
    if role.eq_ignore_ascii_case("admin") {
        return None;
    }
    let path = normalize_path(path);
    let candidates: Vec<crate::tools::access::Rule> = crate::tools::access::with_saved(|saved| {
        state.config.access.rules.iter().chain(saved.iter())
            .filter(|r| {
                let rp = normalize_path(Path::new(r.path.trim()));
                rp != path && is_path_or_canonical_within(&rp, &path)
            })
            .cloned()
            .collect()
    });
    // Each of those folders is decided by its own most specific rule for this person
    candidates.into_iter().find_map(|c| {
        let rp = normalize_path(Path::new(c.path.trim()));
        let decided = crate::tools::access::with_saved(|saved| {
            crate::tools::access::decide(state.config.access.rules.iter().chain(saved.iter()), &rp, user, role, |p, root| is_path_or_canonical_within(p, &normalize_path(root))).cloned()
        })?;
        use crate::tools::access::Access;
        let blocks = if for_write { decided.access != Access::Write } else { decided.access == Access::None };
        blocks.then_some(decided)
    })
}

/// For results of a walk (search, compare): false when a folder rule keeps this person out
pub fn readable_by_rules(state: &AppState, user: &str, role: &str, path: &Path) -> bool {
    if role.eq_ignore_ascii_case("admin") || (state.config.access.rules.is_empty() && crate::tools::access::with_saved(|s| s.is_empty())) {
        return true;
    }
    let path = normalize_path(path);
    crate::tools::access::with_saved(|saved| {
        crate::tools::access::decide(state.config.access.rules.iter().chain(saved.iter()), &path, user, role, |p, root| is_path_or_canonical_within(p, &normalize_path(root)))
            .map(|r| r.access != crate::tools::access::Access::None)
            .unwrap_or(true)
    })
}

fn validate_path_access_inner(
    state: &AppState,
    headers: &HeaderMap,
    raw_path: &str,
    is_write: bool,
) -> Result<String, (StatusCode, String)> {
    let claims = extract_claims_or_local(state, headers)?;
    let user_role = claims.role.as_str();
    let effective_home_opt = resolve_effective_home(&claims, state);
    let mut allowed_roots: Vec<String> = claims.allowed_roots.as_deref()
        .and_then(|json| serde_json::from_str(json).ok())
        .unwrap_or_default();
    allowed_roots.retain(|r| !r.trim().is_empty());

    if user_role.eq_ignore_ascii_case("readonly") && is_write {
        return Err((StatusCode::FORBIDDEN, "Read-only users cannot modify or delete files".to_string()));
    }

    // Proton Drive: the user's own signed-in account; same rule as other remote storage, no host to check
    if raw_path.len() >= 9 && raw_path[..9].eq_ignore_ascii_case("proton://") {
        let allowed = user_role.eq_ignore_ascii_case("admin")
            || allowed_roots.iter().any(|r| {
                let r = r.trim();
                r == "remote" || r == "*://*" || r.eq_ignore_ascii_case("proton") || r.eq_ignore_ascii_case("proton://*") || (!r.is_empty() && raw_path.starts_with(r))
            });
        if !allowed {
            return Err((StatusCode::FORBIDDEN, "Access denied: Proton Drive is restricted to administrators or users allowed 'remote' or 'proton'".to_string()));
        }
        return Ok(raw_path.to_string());
    }

    // Cloud storage through rclone (#189): a remote is one account shared by the install, so the
    // same rule as other remote storage, and a remote name is not a network address to check.
    // Access can be narrowed to one remote or folder (`rclone://jotta` or `rclone://jotta/Photos`).
    if raw_path.len() >= 9 && raw_path[..9].eq_ignore_ascii_case("rclone://") {
        let loc = crate::vfs::rclone::parse(raw_path).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
        let canonical = match &loc {
            Some(l) => l.uri(),
            None => "rclone://".to_string(),
        };
        let allowed = user_role.eq_ignore_ascii_case("admin")
            || allowed_roots.iter().any(|r| match rclone_root_grant(r) {
                RcloneGrant::All => true,
                RcloneGrant::Within(root) => canonical == root || canonical.starts_with(&format!("{root}/")),
                RcloneGrant::None => false,
            });
        // The list of remotes itself: anyone with access to at least one of them
        let lists_remotes = loc.is_none() && !is_write && allowed_roots.iter().any(|r| !matches!(rclone_root_grant(r), RcloneGrant::None));
        if !allowed && !lists_remotes {
            return Err((StatusCode::FORBIDDEN, "Access denied: cloud storage (rclone) is restricted to administrators or users allowed 'remote', 'rclone' or that remote".to_string()));
        }
        return Ok(canonical);
    }

    // 1. Remote network scheme check: enforce admin or explicit entitlement authorization, plus anti-SSRF protections
    if let Some((scheme, host)) = extract_remote_scheme_host(raw_path) {
        let is_admin = user_role.eq_ignore_ascii_case("admin");
        let has_explicit_remote_perm = allowed_roots.iter().any(|r| {
            let r_clean = r.trim();
            if r_clean.is_empty() {
                return false;
            }
            r_clean == "remote"
                || r_clean == "*://*"
                || r_clean.eq_ignore_ascii_case(&scheme)
                || r_clean.eq_ignore_ascii_case(&format!("{}://*", scheme))
                || raw_path.starts_with(r_clean)
        });

        if !is_admin && !has_explicit_remote_perm {
            return Err((
                StatusCode::FORBIDDEN,
                format!("Access denied: Remote network scheme '{}' is restricted to administrators or explicitly authorized users", scheme),
            ));
        }

        let allow_loopback = state.config.storage.allow_remote_loopback;
        if is_prohibited_remote_host(&host, allow_loopback) {
            return Err((
                StatusCode::FORBIDDEN,
                format!("Access denied: Remote destination '{}' is a prohibited loopback, link-local, or cloud metadata target", host),
            ));
        }

        return Ok(raw_path.to_string());
    }

    // 2. Local virtual schemes (vault://, archive://, image://, trash://)
    if raw_path.starts_with("trash://") {
        return Ok(raw_path.to_string());
    }

    // Brum's built-in manuals: read-only help pages that every user may read
    if raw_path.starts_with("manual://") {
        if is_write {
            return Err((StatusCode::FORBIDDEN, "Built-in manuals are read-only".to_string()));
        }
        return Ok(raw_path.to_string());
    }

    // Containers are only as accessible as the file that backs them
    if let Some(container) = virtual_container_file(raw_path) {
        validate_path_access(state, headers, &container, is_write)?;
        return Ok(raw_path.to_string());
    }

    let default_home = effective_home_opt.as_deref().unwrap_or("/");

    let expanded = if raw_path == "~" {
        default_home.to_string()
    } else if let Some(stripped) = raw_path.strip_prefix("~/") {
        Path::new(default_home).join(stripped).to_string_lossy().to_string()
    } else if let Some(stripped) = raw_path.strip_prefix(r"~\") {
        Path::new(default_home).join(stripped).to_string_lossy().to_string()
    } else {
        #[cfg(windows)]
        {
            if (raw_path == "/" || raw_path == "\\") && default_home != "/" {
                default_home.to_string()
            } else if (raw_path.starts_with('/') || raw_path.starts_with('\\'))
                && raw_path.len() >= 3
                && raw_path.as_bytes()[1].is_ascii_alphabetic()
                && raw_path.as_bytes()[2] == b':'
            {
                raw_path[1..].to_string()
            } else {
                raw_path.to_string()
            }
        }
        #[cfg(not(windows))]
        {
            if (raw_path.starts_with('/') || raw_path.starts_with('\\'))
                && raw_path.len() >= 3
                && raw_path.as_bytes()[1].is_ascii_alphabetic()
                && raw_path.as_bytes()[2] == b':'
            {
                raw_path[1..].to_string()
            } else {
                raw_path.to_string()
            }
        }
    };

    let normalized = normalize_path(Path::new(&expanded));
    let norm_str = normalized.to_string_lossy().to_string();
    let is_admin = user_role.eq_ignore_ascii_case("admin");

    // Folder rules on this machine (#193): the most specific one for this person decides, before
    // the account's own folders. Admins are not limited by them.
    if !is_admin {
        let config_rules = &state.config.access.rules;
        let decided = crate::tools::access::with_saved(|saved| {
            crate::tools::access::decide(config_rules.iter().chain(saved.iter()), &normalized, &claims.sub, user_role, |p, root| {
                is_path_or_canonical_within(p, &normalize_path(root))
            })
            .cloned()
        });
        if let Some(rule) = decided {
            use crate::tools::access::Access;
            match rule.access {
                Access::None => {
                    return Err((StatusCode::FORBIDDEN, format!("Access denied: a folder rule on this machine gives you no access to {}", rule.path)));
                }
                Access::Read if is_write => {
                    return Err((StatusCode::FORBIDDEN, format!("Access denied: {} is read only for you (folder rule on this machine)", rule.path)));
                }
                _ => {
                    // A rule grants access, but a read-only storage root stays read-only
                    if is_write {
                        if let Some(root) = state.config.storage.roots.iter().find(|r| r.read_only && is_path_or_canonical_within(&normalized, &normalize_path(Path::new(&r.path)))) {
                            return Err((StatusCode::FORBIDDEN, format!("Storage root '{}' is configured as read-only", root.name)));
                        }
                    }
                    return Ok(norm_str);
                }
            }
        }
    }

    // Unrestricted system root access if enabled in config AND user has permission
    let allow_system = state.config.storage.allow_entire_system
        && (is_admin || allowed_roots.contains(&"*".to_string()) || allowed_roots.contains(&"/".to_string()));
    if allow_system {
        return Ok(norm_str);
    }

    // Permit user within their designated home directory (if resolved and home is not root or allow_entire_system is enabled)
    if let Some(ref effective_home) = effective_home_opt {
        let norm_home = normalize_path(Path::new(effective_home));
        if (!is_root_path(&norm_home) || state.config.storage.allow_entire_system)
            && is_path_or_canonical_within(&normalized, &norm_home)
        {
            return Ok(norm_str);
        }
    }

    // Check configured storage roots
    for root in &state.config.storage.roots {
        let role_ok = root.allowed_roles.is_empty() || root.allowed_roles.iter().any(|r| r.eq_ignore_ascii_case(user_role));
        let user_ok = is_admin || allowed_roots.contains(&"*".to_string()) || allowed_roots.contains(&root.id) || allowed_roots.contains(&root.path);

        if role_ok && user_ok {
            let norm_root = normalize_path(Path::new(&root.path));
            if is_path_or_canonical_within(&normalized, &norm_root) {
                if is_write && root.read_only {
                    return Err((StatusCode::FORBIDDEN, format!("Storage root '{}' is configured as read-only", root.name)));
                }
                return Ok(norm_str);
            }
        }
    }

    Err((
        StatusCode::FORBIDDEN,
        format!("Access denied: Path '{}' is outside your authorized storage roots", raw_path),
    ))
}

pub fn expand_tilde(path_str: &str) -> String {
    crate::config::expand_tilde_path(path_str)
        .to_string_lossy()
        .to_string()
}

/// Evaluates whether an IP address matches the trusted proxies whitelist,
/// supporting both exact IP matches (e.g. "127.0.0.1", "::1") and CIDR subnets (e.g. "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16").
pub fn is_ip_trusted(ip_str: &str, trusted_proxies: &[String]) -> bool {
    let clean_ip = ip_str.trim();
    if clean_ip.is_empty() {
        return false;
    }
    let target_ip: std::net::IpAddr = match clean_ip.parse() {
        Ok(ip) => ip,
        Err(_) => return false,
    };

    for proxy in trusted_proxies {
        let p = proxy.trim();
        if p.is_empty() {
            continue;
        }
        if p.eq_ignore_ascii_case(clean_ip) {
            return true;
        }
        if let Some((cidr_ip_str, prefix_str)) = p.split_once('/') {
            if let Ok(prefix) = prefix_str.parse::<u8>() {
                match (target_ip, cidr_ip_str.trim().parse::<std::net::IpAddr>()) {
                    (std::net::IpAddr::V4(t4), Ok(std::net::IpAddr::V4(c4))) => {
                        if prefix <= 32 {
                            let mask = if prefix == 0 { 0 } else { !0u32 << (32 - prefix) };
                            if (u32::from(t4) & mask) == (u32::from(c4) & mask) {
                                return true;
                            }
                        }
                    }
                    (std::net::IpAddr::V6(t6), Ok(std::net::IpAddr::V6(c6))) => {
                        if prefix <= 128 {
                            let mask = if prefix == 0 { 0 } else { !0u128 << (128 - prefix) };
                            if (u128::from(t6) & mask) == (u128::from(c6) & mask) {
                                return true;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    false
}

fn find_rightmost_untrusted_ip<'a>(
    forwarded: &'a str,
    trusted_proxies: &[String],
) -> Option<&'a str> {
    for raw in forwarded.rsplit(',') {
        let ip = raw.trim();
        if ip.is_empty() {
            continue;
        }
        if !is_ip_trusted(ip, trusted_proxies) {
            return Some(ip);
        }
    }
    None
}

pub fn resolve_client_ip(
    headers: &HeaderMap,
    peer_addr: Option<std::net::SocketAddr>,
    trusted_proxies: &[String],
) -> String {
    if let Some(peer) = peer_addr {
        let peer_ip = peer.ip().to_string();
        let is_trusted = is_ip_trusted(&peer_ip, trusted_proxies);

        if is_trusted {
            if let Some(forwarded) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
                if let Some(client_ip) = find_rightmost_untrusted_ip(forwarded, trusted_proxies) {
                    return client_ip.to_string();
                }
            }
            if let Some(real_ip) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
                let trimmed = real_ip.trim();
                let is_real_trusted = is_ip_trusted(trimmed, trusted_proxies);
                if !trimmed.is_empty() && !is_real_trusted {
                    return trimmed.to_string();
                }
            }
        }
        return peer_ip;
    }

    // Fallback when peer socket address is not directly provided (e.g. unit tests)
    if !trusted_proxies.is_empty() {
        if let Some(forwarded) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            if let Some(client_ip) = find_rightmost_untrusted_ip(forwarded, trusted_proxies) {
                return client_ip.to_string();
            }
        }
        if let Some(real_ip) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
            let trimmed = real_ip.trim();
            let is_real_trusted = is_ip_trusted(trimmed, trusted_proxies);
            if !trimmed.is_empty() && !is_real_trusted {
                return trimmed.to_string();
            }
        }
    }
    "127.0.0.1".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn rclone_access_grants() {
        let user = |role: &str, roots: &str| crate::auth::Claims {
            sub: "u".into(),
            role: role.into(),
            home_dir: "/home/u".into(),
            is_pam: false,
            allowed_roots: Some(roots.into()),
            token_id: None,
            exp: 0,
            shell: None,
            session_gen: 0,
            sid: None,
            origin: None,
            pwc: false,
            iat: 0,
            mfa: false,
        };
        assert!(rclone_remote_allowed(&user("admin", "[]"), "jotta"));
        assert!(rclone_remote_allowed(&user("user", r#"["remote"]"#), "jotta"));
        assert!(rclone_remote_allowed(&user("user", r#"["rclone"]"#), "jotta"));
        // One remote, or a folder in it, shows that remote only
        let one = user("user", r#"["rclone://jotta/Photos"]"#);
        assert!(rclone_remote_allowed(&one, "jotta"));
        assert!(!rclone_remote_allowed(&one, "jottaX"));
        assert!(!rclone_remote_allowed(&one, "box"));
        assert!(rclone_any_allowed(&one));
        // Everyday local access does not reach cloud storage
        let plain = user("user", r#"["*"]"#);
        assert!(!rclone_any_allowed(&plain));
        assert!(!rclone_remote_allowed(&plain, "jotta"));
        match rclone_root_grant("rclone://jotta/Photos/") {
            RcloneGrant::Within(r) => assert_eq!(r, "rclone://jotta/Photos"),
            _ => panic!("expected a folder grant"),
        }
        assert!(matches!(rclone_root_grant("rclone://jotta/../x"), RcloneGrant::None));
    }

    #[test]
    fn test_percent_decode_basic() {
        assert_eq!(percent_decode(""), "");
        assert_eq!(percent_decode("simple_token_123"), "simple_token_123");
        assert_eq!(percent_decode("hello%20world"), "hello world");
        assert_eq!(percent_decode("foo%2Bbar%3Dbaz%2Fqux"), "foo+bar=baz/qux");
        assert_eq!(percent_decode("token%2Ewith%2Edots"), "token.with.dots");
    }

    #[test]
    fn test_percent_decode_malformed() {
        assert_eq!(percent_decode("%"), "%");
        assert_eq!(percent_decode("%2"), "%2");
        assert_eq!(percent_decode("%zz"), "%zz");
        assert_eq!(percent_decode("test%2Gextra"), "test%2Gextra");
    }

    fn create_test_state(config: crate::config::AppConfig) -> AppState {
        let auth = crate::auth::AuthManager::new(
            &config.server.database_path,
            &config.server.jwt_secret,
            config.server.session_duration_hours,
            &config.auth.mode,
            &config.auth.pam_service,
            &config.auth.default_admin_user,
            &config.auth.default_admin_pass,
        ).unwrap();
        let db = auth.db();
        let auth_arc = Arc::new(auth);
        let task_mgr = Arc::new(crate::tools::tasks::TaskManager::new());
        let tag_mgr = Arc::new(crate::tools::tags::TagManager::new(db.clone()).unwrap());
        let vault_mgr = Arc::new(crate::vfs::vault::VaultManager::new());
        let backup_mgr = Arc::new(crate::tools::sync::BackupManager::new(db).unwrap());
        let plugin_mgr = Arc::new(crate::plugins::PluginManager::new(
            std::path::PathBuf::from("/tmp/system_plugins"),
            std::path::PathBuf::from("/tmp/user_plugins"),
            false,
            "allow_all".to_string(),
            vec!["*".to_string()],
            vec![],
        ));
        let oidc_mgr = Arc::new(crate::auth::oidc::OidcManager::new(config.auth.oidc.clone(), auth_arc.clone()));
        AppState {
            config: Arc::new(config),
            auth: auth_arc,
            oidc: oidc_mgr,
            tasks: task_mgr,
            tags: tag_mgr,
            vaults: vault_mgr,
            backup: backup_mgr,
            plugins: plugin_mgr,
            rate_limiter: Arc::new(crate::server::RateLimiter::new()),
            instance_info: None,
        }
    }

    #[test]
    fn test_extract_claims_or_local_and_percent_decoding() {
        let mut config = crate::config::AppConfig::default();
        let tmp = tempfile::tempdir().unwrap();
        config.server.database_path = tmp.path().join("mid_test.db").to_string_lossy().to_string();

        let state = create_test_state(config);
        let user = state.auth.create_user(
            "bob",
            "secretpass",
            "admin",
            "/home/bob",
            Some("[\"*\"]"),
        ).unwrap();
        let token = state.auth.generate_token(&user).unwrap();

        // 1. Missing token -> Err
        let headers_empty = HeaderMap::new();
        assert!(extract_claims_or_local(&state, &headers_empty).is_err());

        // 2. Authorization header -> Ok
        let mut headers_auth = HeaderMap::new();
        headers_auth.insert(header::AUTHORIZATION, format!("Bearer {}", token).parse().unwrap());
        let claims = extract_claims_or_local(&state, &headers_auth).unwrap();
        assert_eq!(claims.sub, "bob");

        // 3. Percent-encoded authorization header -> Ok
        let mut headers_encoded = HeaderMap::new();
        let enc_token = token.replace('.', "%2E");
        headers_encoded.insert(header::AUTHORIZATION, format!("Bearer {}", enc_token).parse().unwrap());
        let claims = extract_claims_or_local(&state, &headers_encoded).unwrap();
        assert_eq!(claims.sub, "bob");

        // 4. Stale cookie + valid Authorization header -> Ok
        let mut headers_stale = HeaderMap::new();
        headers_stale.insert(header::AUTHORIZATION, format!("Bearer {}", token).parse().unwrap());
        headers_stale.insert(header::COOKIE, "cd_token=stale_invalid_signature".parse().unwrap());
        let claims = extract_claims_or_local(&state, &headers_stale).unwrap();
        assert_eq!(claims.sub, "bob");
    }

    struct PermissionFixture {
        _tmp: tempfile::TempDir,
        state: AppState,
        user_headers: HeaderMap,
        readonly_headers: HeaderMap,
        own_file: String,
        readonly_file: String,
        secret_file: String,
        secret_dir: String,
    }

    fn bearer(token: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::AUTHORIZATION, format!("Bearer {}", token).parse().unwrap());
        headers
    }

    fn permission_fixture() -> PermissionFixture {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let user_home = base.join("alice");
        let readonly_home = base.join("reader");
        let secret_dir = base.join("private");
        for dir in [&user_home, &readonly_home, &secret_dir] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let own_file = user_home.join("own.txt");
        let readonly_file = readonly_home.join("own.txt");
        let secret_file = secret_dir.join("secret.txt");
        std::fs::write(&own_file, "mine").unwrap();
        std::fs::write(&readonly_file, "mine").unwrap();
        std::fs::write(&secret_file, "top secret").unwrap();

        let mut config = crate::config::AppConfig::default();
        config.server.database_path = base.join("perm.db").to_string_lossy().to_string();
        config.server.enable_auth = true;
        config.server.standalone = false;
        config.storage.allow_entire_system = false;
        config.storage.roots = vec![];
        config.paranoid.custom_trash_dir = None;
        let state = create_test_state(config);

        let user = state.auth.create_user("alice", "secretpass", "user", user_home.to_str().unwrap(), Some("[]")).unwrap();
        let reader = state.auth.create_user("reader", "secretpass", "readonly", readonly_home.to_str().unwrap(), Some("[]")).unwrap();
        let user_headers = bearer(&state.auth.generate_token(&user).unwrap());
        let readonly_headers = bearer(&state.auth.generate_token(&reader).unwrap());

        PermissionFixture {
            state,
            user_headers,
            readonly_headers,
            own_file: own_file.to_string_lossy().to_string(),
            readonly_file: readonly_file.to_string_lossy().to_string(),
            secret_file: secret_file.to_string_lossy().to_string(),
            secret_dir: secret_dir.to_string_lossy().to_string(),
            _tmp: tmp,
        }
    }

    #[track_caller]
    fn assert_forbidden<T>(result: Result<T, (StatusCode, String)>) {
        match result {
            Err((status, _)) => assert_eq!(status, StatusCode::FORBIDDEN),
            Ok(_) => panic!("request should have been refused"),
        }
    }

    fn body<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    #[tokio::test]
    async fn test_tools_refuse_paths_outside_the_users_folders() {
        use crate::server::share_handlers as sh;
        use crate::server::tool_handlers as th;
        use axum::extract::{Query, State};
        use axum::response::Json;
        use serde_json::json;

        let f = permission_fixture();
        let st = || State(f.state.clone());
        let h = || f.user_headers.clone();
        let secret = f.secret_file.as_str();
        let dir = f.secret_dir.as_str();
        let own = f.own_file.as_str();

        // Reading
        assert_forbidden(th::handle_logviewer_tail(st(), h(), Query(body(json!({ "path": secret })))).await);
        assert_forbidden(th::handle_search(st(), h(), Json(body(json!({ "path": dir, "query": "secret" })))).await);
        assert_forbidden(th::handle_duplicates_scan(st(), h(), Json(body(json!({ "paths": [dir] })))).await);
        assert_forbidden(th::handle_duplicates_scan(st(), h(), Json(body(json!({})))).await);
        assert_forbidden(th::handle_metadata_read(st(), h(), Query(body(json!({ "path": secret })))).await);
        assert_forbidden(th::handle_notes_decrypt(st(), h(), Json(body(json!({ "path": secret })))).await);
        assert_forbidden(th::handle_notes_versions(st(), h(), axum::extract::Query(body(json!({ "path": secret })))).await);
        assert_forbidden(th::handle_notes_info(st(), h(), axum::extract::Query(body(json!({ "folder": dir })))).await);
        assert_forbidden(th::handle_paranoid_dry_run(st(), h(), Json(body(json!({ "action": "delete", "sources": [secret] })))).await);
        assert_forbidden(th::handle_split_file(st(), h(), Json(body(json!({ "source_path": secret, "chunk_size_mb": 1 })))).await);
        assert_forbidden(th::handle_combine_files(st(), h(), Json(body(json!({ "parts": [secret], "dest_path": format!("{}.out", own) })))).await);
        assert_forbidden(th::handle_convert_file(st(), h(), Json(body(json!({ "source_path": secret, "target_format": "base64" })))).await);
        assert_forbidden(th::handle_git_status(st(), h(), Query(body(json!({ "path": dir })))).await);
        assert_forbidden(th::handle_git_log(st(), h(), Query(body(json!({ "path": dir })))).await);
        assert_forbidden(th::handle_git_diff(st(), h(), Query(body(json!({ "path": dir })))).await);
        assert_forbidden(th::handle_trash_items(st(), h(), Query(body(json!({ "custom_trash_dir": dir })))).await);
        assert_forbidden(crate::server::fs_handlers::handle_get_file_tags(st(), h(), Query(body(json!({ "path": secret })))).await);

        // Writing, including tools that send their output somewhere else
        assert_forbidden(th::handle_duplicates_clean(st(), h(), Json(body(json!({ "files": [secret], "permanent": true })))).await);
        assert_forbidden(th::handle_duplicates_clean(st(), h(), Json(body(json!({ "files": [own], "custom_trash_dir": dir })))).await);
        assert_forbidden(th::handle_metadata_update(st(), h(), Json(body(json!({ "path": secret, "title": "x" })))).await);
        assert_forbidden(th::handle_metadata_batch(st(), h(), Json(body(json!({ "files": [secret], "artist": "x" })))).await);
        assert_forbidden(th::handle_notes_save_version(st(), h(), Json(body(json!({ "path": secret })))).await);
        assert_forbidden(th::handle_notes_encrypt(st(), h(), Json(body(json!({ "path": secret, "content": "x" })))).await);
        assert_forbidden(th::handle_notes_create_note(st(), h(), Json(body(json!({ "section_path": dir, "title": "x" })))).await);
        assert_forbidden(th::handle_notes_section_encrypt(st(), h(), Json(body(json!({ "path": dir, "passphrase": "x" })))).await);
        assert_forbidden(th::handle_notes_notebook_decrypt(st(), h(), Json(body(json!({ "path": dir, "passphrase": "x" })))).await);
        assert_forbidden(th::handle_split_file(st(), h(), Json(body(json!({ "source_path": own, "dest_dir": dir, "chunk_size_mb": 1 })))).await);
        assert_forbidden(th::handle_combine_files(st(), h(), Json(body(json!({ "parts": [own], "dest_path": format!("{}/out", dir) })))).await);
        assert_forbidden(th::handle_convert_file(st(), h(), Json(body(json!({ "source_path": own, "target_format": "base64", "output_path": format!("{}/out", dir) })))).await);
        assert_forbidden(th::handle_git_commit(st(), h(), Json(body(json!({ "path": dir, "message": "x" })))).await);
        assert_forbidden(th::handle_git_push(st(), h(), Json(body(json!({ "path": dir })))).await);
        assert_forbidden(th::handle_trash_empty(st(), h(), Json(body(json!({ "custom_trash_dir": dir })))).await);
        assert_forbidden(crate::server::fs_handlers::handle_set_tags(st(), h(), Json(body(json!({ "paths": [secret], "add_tags": ["x"] })))).await);

        // Publishing
        assert_forbidden(sh::handle_create_share(st(), h(), Json(body(json!({ "path": secret, "is_dir": false })))).await);

        assert_eq!(std::fs::read_to_string(secret).unwrap(), "top secret");

        // The user's own files keep working
        assert!(th::handle_logviewer_tail(st(), h(), Query(body(json!({ "path": own })))).await.is_ok());
        assert!(th::handle_git_status(st(), h(), Query(body(json!({ "path": Path::new(own).parent().unwrap() })))).await.is_ok());
    }

    #[tokio::test]
    async fn test_readonly_users_cannot_change_their_own_files() {
        use crate::server::share_handlers as sh;
        use crate::server::tool_handlers as th;
        use axum::extract::State;
        use axum::response::Json;
        use serde_json::json;

        let f = permission_fixture();
        let st = || State(f.state.clone());
        let h = || f.readonly_headers.clone();
        let own = f.readonly_file.as_str();
        let home = Path::new(own).parent().unwrap().to_string_lossy().to_string();

        assert_forbidden(th::handle_duplicates_clean(st(), h(), Json(body(json!({ "files": [own], "permanent": true })))).await);
        assert_forbidden(th::handle_metadata_update(st(), h(), Json(body(json!({ "path": own, "title": "x" })))).await);
        assert_forbidden(th::handle_notes_encrypt(st(), h(), Json(body(json!({ "path": own, "content": "x" })))).await);
        assert_forbidden(th::handle_git_commit(st(), h(), Json(body(json!({ "path": home, "message": "x" })))).await);
        assert_forbidden(th::handle_syncthing_scan(st(), h(), Json(body(json!({})))).await);
        assert_forbidden(crate::server::fs_handlers::handle_set_tags(st(), h(), Json(body(json!({ "paths": [own], "add_tags": ["x"] })))).await);
        assert_forbidden(sh::handle_create_share(st(), h(), Json(body(json!({ "path": own, "is_dir": false, "allow_upload": true })))).await);
        assert!(sh::handle_create_share(st(), h(), Json(body(json!({ "path": own, "is_dir": false })))).await.is_ok());
    }

    #[test]
    fn test_virtual_paths_follow_the_permissions_of_their_backing_file() {
        let f = permission_fixture();
        let check = |path: String, headers: &HeaderMap, write: bool| validate_path_access(&f.state, headers, &path, write);

        for scheme in ["archive", "image", "vault"] {
            assert_forbidden(check(format!("{}://{}#inner", scheme, f.secret_file), &f.user_headers, false));
            assert!(check(format!("{}://{}#inner", scheme, f.own_file), &f.user_headers, false).is_ok());
        }
        // Encoded and doubled prefixes must not slip past the check
        let encoded = f.secret_file.replace('/', "%2F");
        assert_forbidden(check(format!("archive://{}#", encoded), &f.user_headers, false));
        assert_forbidden(check(format!("archive://archive://{}#", f.secret_file), &f.user_headers, false));
        assert_forbidden(check(format!("vault://archive://{}#", f.secret_file), &f.user_headers, false));

        // Read-only users may look inside but not change a container
        assert!(check(format!("archive://{}#", f.readonly_file), &f.readonly_headers, false).is_ok());
        assert_forbidden(check(format!("archive://{}#", f.readonly_file), &f.readonly_headers, true));
    }

    #[test]
    fn test_api_tokens_never_exceed_their_owner() {
        let f = permission_fixture();
        let auth = &f.state.auth;

        // Asking for admin and every folder must not widen a normal user's reach
        let wide = auth.create_api_token("alice", "wide", "admin", Some("[\"*\"]".to_string()), None).unwrap();
        let headers = bearer(&wide.token);
        let claims = auth.verify_token(&wide.token).unwrap();
        assert_eq!(claims.role, "user");
        assert_ne!(claims.home_dir, "/");
        assert_forbidden(validate_path_access(&f.state, &headers, &f.secret_file, false));
        assert!(validate_path_access(&f.state, &headers, &f.own_file, false).is_ok());

        // A token can be narrower than its owner
        let admin = auth.create_user("root2", "secretpass", "admin", "/", Some("[\"*\"]")).unwrap();
        let readonly = auth.create_api_token(&admin.username, "ro", "readonly", None, None).unwrap();
        assert_eq!(auth.verify_token(&readonly.token).unwrap().role, "readonly");
    }

    #[tokio::test]
    async fn test_public_share_page_has_no_inline_file_handlers() {
        let response = crate::server::share_handlers::handle_public_share_page(
            axum::extract::Path("token".to_string()),
        ).await;
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let html = String::from_utf8_lossy(&bytes);
        assert!(!html.contains(r#"onclick="openFilePreview"#));
        assert!(!html.contains(r#"alt="${f.name}""#));
        assert!(html.contains("replace(/'/g, '&#39;')"));
    }

    #[tokio::test]
    async fn test_public_share_page_scripts_are_local_and_carry_the_nonce() {
        let response = crate::server::share_handlers::handle_public_share_page(
            axum::extract::Path("token".to_string()),
        ).await;
        let csp = response.headers().get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()).unwrap().to_string();
        let nonce = csp.split("'nonce-").nth(1).and_then(|r| r.split('\'').next()).unwrap().to_string();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let html = String::from_utf8_lossy(&bytes);
        let tags: Vec<&str> = html.match_indices("<script").map(|(i, _)| &html[i..i + html[i..].find('>').unwrap()]).collect();
        assert!(!tags.is_empty());
        for tag in tags {
            assert!(tag.contains(&format!("nonce=\"{nonce}\"")), "script without the page nonce: {tag}");
            assert!(!tag.contains("http://") && !tag.contains("https://"), "script loaded from outside Brum: {tag}");
        }
    }

    #[test]
    fn test_bundled_libraries_are_embedded() {
        for path in [
            "assets/vendor/mermaid.min.js",
            "assets/vendor/three.min.js",
            "assets/vendor/leaflet/leaflet.js",
            "assets/vendor/leaflet/leaflet.css",
            "assets/vendor/leaflet/images/marker-icon.png",
            "assets/boot.js",
        ] {
            assert!(crate::server::Asset::get(path).is_some(), "{path} is not embedded in the binary");
        }
    }

    fn headers_with(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, axum::http::HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn requests_from_brums_own_page_are_recognised() {
        // Modern browsers label requests from the site's own page
        assert!(is_from_brum_page(&headers_with(&[("sec-fetch-site", "same-origin")])));
        // Bots and scripts send no label, or a foreign one
        assert!(!is_from_brum_page(&headers_with(&[])));
        assert!(!is_from_brum_page(&headers_with(&[("sec-fetch-site", "cross-site")])));
        assert!(!is_from_brum_page(&headers_with(&[("sec-fetch-site", "none")])));
        // Older browsers: Origin matching the host
        assert!(is_from_brum_page(&headers_with(&[("host", "brum.example:3140"), ("origin", "https://brum.example:3140")])));
        assert!(!is_from_brum_page(&headers_with(&[("host", "brum.example:3140"), ("origin", "https://evil.example")])));
    }

    #[test]
    fn expired_and_ended_sessions_are_routine_forged_tokens_are_not() {
        use jsonwebtoken::{encode, EncodingKey, Header};
        let claims = serde_json::json!({ "sub": "u", "role": "user", "exp": 1_000_000 });
        let expired = encode(&Header::default(), &claims, &EncodingKey::from_secret(b"right")).unwrap();
        let check = |secret: &[u8]| -> Box<dyn std::error::Error + Send + Sync> {
            Box::new(jsonwebtoken::decode::<serde_json::Value>(
                &expired,
                &jsonwebtoken::DecodingKey::from_secret(secret),
                &jsonwebtoken::Validation::default(),
            ).unwrap_err())
        };
        assert!(is_routine_token_rejection(check(b"right").as_ref()), "expired login");
        assert!(!is_routine_token_rejection(check(b"wrong").as_ref()), "forged or foreign token");
        let msg = |m: &str| -> Box<dyn std::error::Error + Send + Sync> { m.into() };
        assert!(is_routine_token_rejection(msg("API token expired").as_ref()));
        assert!(is_routine_token_rejection(msg("Session has ended. Please log in again.").as_ref()));
        assert!(!is_routine_token_rejection(msg("API token has been revoked").as_ref()));
        assert!(!is_routine_token_rejection(msg("User account is disabled").as_ref()));
        assert!(!is_routine_token_rejection(msg("User account no longer exists").as_ref()));
        let garbage = jsonwebtoken::decode::<serde_json::Value>("not.a.token", &jsonwebtoken::DecodingKey::from_secret(b"x"), &jsonwebtoken::Validation::default()).unwrap_err();
        assert!(!is_routine_token_rejection(&garbage), "damaged token");
    }
}
