//! Personal settings that follow the person to their other Fleet machines (#196 step 5).
//!
//! A change saved here is passed on in the background to every Fleet machine, with a login for
//! the same person (name links on the other machine apply, #198). When Brum opens, it asks the
//! other machines for settings changed there later. The newest change wins, setting by setting.
//! Settings that only make sense on one machine stay where they are.

use std::time::Duration;

use axum::{extract::State, http::{HeaderMap, StatusCode}, Json};
use serde::Deserialize;
use serde_json::{Map, Value};
use tracing::debug;

use crate::auth::Claims;
use crate::server::middleware::extract_claims_or_local;
use crate::server::AppState;

/// Settings that point at things on one machine (its folders, its Fleet list) and stay there
pub const STAY_ON_MACHINE: &[&str] = &[
    "pane_start_paths",
    "pane_nodes",
    "fleet_nodes",
    "quick_destinations",
    "custom_trash_dir",
    "hidden_drives",
];

/// The person's own switch, in Settings → Account; on unless turned off. It follows too, so
/// turning it off on one machine turns it off on the others.
pub const SWITCH: &str = "fleet_settings_follow";

/// How long one machine may take to answer
const MACHINE_TIMEOUT: Duration = Duration::from_secs(4);

fn travels(key: &str) -> bool {
    key != "*" && !STAY_ON_MACHINE.contains(&key)
}

fn only_travelling(map: &Map<String, Value>) -> Map<String, Value> {
    map.iter().filter(|(k, _)| travels(k)).map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// Whether the person lets their settings follow them (saved here; on when never set)
fn switched_on(state: &AppState, username: &str) -> bool {
    state.auth.preferences_with_times(username)
        .and_then(|(prefs, _)| prefs.get(SWITCH).and_then(Value::as_bool))
        .unwrap_or(true)
}

/// The other Fleet machines' addresses; none when the Fleet is off
fn machines(state: &AppState) -> Vec<String> {
    if !state.config.fleet.enabled {
        return Vec::new();
    }
    crate::server::fleet::all_nodes(state)
        .iter()
        .map(crate::server::fleet::fleet_node_address)
        .map(|a| a.trim_end_matches('/').to_string())
        .filter(|a| !a.is_empty())
        .collect()
}

/// A login for the person to send to the other machines, with the same second-factor standing
/// as the login that made the change; None when the account cannot have one
fn login_for(state: &AppState, claims: &Claims) -> Option<String> {
    if claims.token_id.is_some() {
        return None; // API tokens act for scripts, not for a person's settings
    }
    let user = state.auth.get_user_by_username(&claims.sub).ok().flatten()?;
    state.auth.generate_login(&user, claims.mfa).ok()
}

fn client() -> Option<reqwest::Client> {
    crate::tools::fleet_tls::client_builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(MACHINE_TIMEOUT)
        .build()
        .ok()
}

/// Passes settings just changed here on to the other Fleet machines, in the background
pub fn pass_on(state: &AppState, claims: &Claims, changes: &Map<String, Value>) {
    let changes = only_travelling(changes);
    if changes.is_empty() {
        return;
    }
    // Turning the switch off is passed on too, then nothing more
    if !switched_on(state, &claims.sub) && !changes.contains_key(SWITCH) {
        return;
    }
    let targets = machines(state);
    if targets.is_empty() {
        return;
    }
    let Some(token) = login_for(state, claims) else { return };
    let times: Map<String, Value> = state.auth.preferences_with_times(&claims.sub)
        .map(|(_, t)| t.into_iter().filter(|(k, _)| changes.contains_key(k)).collect())
        .unwrap_or_default();
    let body = serde_json::json!({ "changes": changes, "times": times });
    tokio::spawn(async move {
        let Some(client) = client() else { return };
        let sends = targets.into_iter().map(|url| {
            let (client, body, token) = (client.clone(), body.clone(), token.clone());
            async move {
                let r = client.post(format!("{url}/api/user/preferences/fleet")).bearer_auth(&token).json(&body).send().await;
                if let Err(e) = r {
                    debug!(machine = %url, error = %e, "settings not passed on");
                }
            }
        });
        futures_util::future::join_all(sends).await;
    });
}

#[derive(Deserialize)]
pub struct FleetSettings {
    #[serde(default)]
    changes: Map<String, Value>,
    #[serde(default)]
    times: Map<String, Value>,
}

/// Another Fleet machine passes on settings the person changed there
pub async fn handle_receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<FleetSettings>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let claims = extract_claims_or_local(&state, &headers)?;
    let changes = only_travelling(&payload.changes);
    if !switched_on(&state, &claims.sub) && !changes.contains_key(SWITCH) {
        return Ok(Json(serde_json::json!({ "taken": [] })));
    }
    let taken = state.auth.merge_newer_preferences(&claims.sub, &changes, &payload.times)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "taken": taken })))
}

/// The person's settings that follow them, with when each changed, for another Fleet machine
pub async fn handle_send(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, String)> {
    let claims = extract_claims_or_local(&state, &headers)?;
    let (prefs, times) = state.auth.preferences_with_times(&claims.sub).unwrap_or_default();
    let switch = prefs.get(SWITCH).and_then(Value::as_bool).unwrap_or(true);
    Ok(Json(serde_json::json!({
        "follow": switch,
        "changes": only_travelling(&prefs),
        "times": only_travelling(&times),
    })))
}

/// Brum opened: asks the other Fleet machines for settings changed there later than here.
/// Returns the settings taken over; the page applies them.
pub async fn handle_bring_in(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, String)> {
    let claims = extract_claims_or_local(&state, &headers)?;
    let none = || Ok(Json(serde_json::json!({ "taken": [] })));
    if !switched_on(&state, &claims.sub) {
        return none();
    }
    let targets = machines(&state);
    if targets.is_empty() {
        return none();
    }
    let Some(token) = login_for(&state, &claims) else { return none() };
    let Some(client) = client() else { return none() };
    let asks = targets.into_iter().map(|url| {
        let (client, token) = (client.clone(), token.clone());
        async move {
            let resp = client.get(format!("{url}/api/user/preferences/fleet")).bearer_auth(&token).send().await.ok()?;
            if !resp.status().is_success() {
                return None;
            }
            resp.json::<Value>().await.ok()
        }
    });
    let answers = futures_util::future::join_all(asks).await;
    let mut taken: Vec<String> = Vec::new();
    for answer in answers.into_iter().flatten() {
        let changes = answer.get("changes").and_then(Value::as_object).map(only_travelling).unwrap_or_default();
        let times = answer.get("times").and_then(Value::as_object).cloned().unwrap_or_default();
        if let Ok(keys) = state.auth.merge_newer_preferences(&claims.sub, &changes, &times) {
            for k in keys {
                if !taken.contains(&k) {
                    taken.push(k);
                }
            }
        }
    }
    Ok(Json(serde_json::json!({ "taken": taken })))
}
