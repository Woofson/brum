//! Email (#207): the mail server Brum sends from, and a test email for admins.
//! Password reset links and security notices build on this.
//!
//! The settings live in Server Settings like the others, but take effect as soon as they are
//! saved: each email reads what is saved at that moment.

use crate::config::{ConfigManager, EmailConfig};
use crate::server::middleware::{extract_claims_or_local, require_admin};
use crate::server::AppState;
use axum::{extract::State, http::{HeaderMap, StatusCode}, response::Json};
use lettre::message::{header::ContentType, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

type ApiError = (StatusCode, String);

/// The email settings in force right now: config.toml wins over what is saved in Brum.
pub fn current(state: &AppState) -> EmailConfig {
    let file = ConfigManager::read_config_file_table(state.config.server.config_file.as_deref());
    let saved_now = state.auth.saved_config_settings();
    crate::config::saved::compose(file.as_ref(), &saved_now)
        .map(|c| c.email)
        .unwrap_or_else(|_| state.config.email.clone())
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
    fn message_has_text_and_html_without_remote_images() {
        let m = build_message(&filled(), "a@example.com", "Hi", &["Line <one>".into()], Some(("Open", "https://x/?a=1&b=2"))).unwrap();
        let raw = String::from_utf8(m.formatted()).unwrap();
        assert!(raw.contains("text/plain") && raw.contains("text/html"));
        assert!(raw.contains("Line &lt;one&gt;"), "HTML is escaped");
        assert!(!raw.contains("<img"));
        assert!(raw.contains("From: Brum <brum@example.com>"));
    }
}
