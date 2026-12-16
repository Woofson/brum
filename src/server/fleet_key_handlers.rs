//! Changing the Fleet key, to lock removed machines out; the rules are in
//! `crate::tools::fleet_key`.

use crate::server::middleware::{extract_claims_or_local, require_admin};
use crate::server::session_cookie;
use crate::server::AppState;
use crate::tools::fleet_key::{self, Envelope};
use crate::tools::pairing::{self, PairedMachine};
use axum::{
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

type ApiError = (StatusCode, String);

fn bad(e: impl ToString) -> ApiError {
    (StatusCode::BAD_REQUEST, json!({ "error": e.to_string() }).to_string())
}

/// Who holds this machine's Fleet key
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    /// It makes its own key and hands it to machines that join: the key is changed here
    Main,
    /// It joined another Brum's Fleet: the key is changed there
    Member,
    /// The key is set by hand (config.toml or an environment variable): Brum cannot change it
    Configured,
}

fn mode(state: &AppState) -> Mode {
    if !state.config.server.jwt_secret_source.is_empty() {
        Mode::Configured
    } else if pairing::joined_secret(state.auth.db_path()).is_some() {
        Mode::Member
    } else {
        Mode::Main
    }
}

/// Whether this machine makes the Fleet key (machines join it; it is changed here)
pub fn is_main(state: &AppState) -> bool {
    mode(state) == Mode::Main
}

fn joined_machines() -> Vec<PairedMachine> {
    pairing::list().into_iter().filter(|m| m.role == "joined").collect()
}

fn main_machine() -> Option<PairedMachine> {
    pairing::list().into_iter().find(|m| m.role == "main")
}

/// What became of a message to another machine
enum Sent {
    Answer(Value),
    /// It answered, but does not share this machine's key
    KeyMismatch,
    /// Brum there is too old to know about key changes
    OldVersion,
    Failed(String),
    Offline(String),
}

/// Sends a signed message to a machine, trying each of its addresses
async fn send(urls: &[String], env: &Envelope) -> Sent {
    let client = match crate::tools::fleet_tls::client_builder().connect_timeout(Duration::from_secs(5)).timeout(Duration::from_secs(15)).build() {
        Ok(c) => c,
        Err(e) => return Sent::Failed(e.to_string()),
    };
    let mut last = Sent::Offline("no address".into());
    for url in urls {
        let resp = match client.post(format!("{}/api/public/fleet/key", url.trim_end_matches('/'))).json(env).send().await {
            Ok(r) => r,
            Err(e) => {
                last = Sent::Offline(e.to_string());
                continue;
            }
        };
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        return match status.as_u16() {
            200 => Sent::Answer(body),
            401 => Sent::KeyMismatch,
            404 | 405 => Sent::OldVersion,
            _ => Sent::Failed(body.get("error").and_then(|e| e.as_str()).map(String::from).unwrap_or(text)),
        };
    }
    last
}

/// The API tokens on this machine, which stop working when the key changes
fn own_token_names(state: &AppState) -> Vec<String> {
    state.auth.list_api_tokens(None).unwrap_or_default().into_iter().map(|t| format!("{} ({})", t.name, t.username)).collect()
}

// ---------- The page ----------

/// The Fleet key card: who manages the key, when it last changed, which machines share it
pub async fn handle_key_status(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    let claims = extract_claims_or_local(&state, &headers)?;
    require_admin(&claims)?;
    let m = mode(&state);
    let main = main_machine();
    Ok(Json(json!({
        "mode": match m { Mode::Main => "main", Mode::Member => "member", Mode::Configured => "configured" },
        "source": state.config.server.jwt_secret_source,
        "changed_at": state.auth.fleet_key_changed_at(),
        "machines": joined_machines().iter().map(|j| json!({ "id": j.id, "name": j.name })).collect::<Vec<_>>(),
        "main": main.map(|p| json!({ "id": p.id, "name": p.name, "url": p.urls.first() })),
        "pending": state.auth.pending_secret().is_some(),
        "removed_unlocked": state.auth.removed_unlocked().into_iter().map(|(name, at)| json!({ "name": name, "at": at })).collect::<Vec<_>>(),
    })))
}

#[derive(Serialize)]
struct MachineCheck {
    id: String,
    name: String,
    /// "ready", "offline", "old_version", "wrong_key" or "error"
    state: String,
    detail: String,
    api_tokens: Vec<String>,
    joined: Vec<String>,
}

/// Before changing the key: which machines will get it, and what stops working
pub async fn handle_key_preview(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    let claims = extract_claims_or_local(&state, &headers)?;
    require_admin(&claims)?;
    if mode(&state) != Mode::Main {
        return Err(bad("The Fleet key cannot be changed on this machine"));
    }
    let key = state.auth.signing_secret();
    let mut set = tokio::task::JoinSet::new();
    for m in joined_machines() {
        let env = fleet_key::seal(&key, "check", &json!({}));
        set.spawn(async move { (m.clone(), send(&m.urls, &env).await) });
    }
    let mut machines = Vec::new();
    while let Some(Ok((m, sent))) = set.join_next().await {
        let mut c = MachineCheck { id: m.id, name: m.name, state: String::new(), detail: String::new(), api_tokens: vec![], joined: vec![] };
        match sent {
            Sent::Answer(v) => {
                c.state = "ready".into();
                let list = |k: &str| v.get(k).and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                c.api_tokens = list("api_tokens");
                c.joined = list("joined");
            }
            Sent::KeyMismatch => c.state = "wrong_key".into(),
            Sent::OldVersion => c.state = "old_version".into(),
            Sent::Offline(e) => (c.state, c.detail) = ("offline".into(), e),
            Sent::Failed(e) => (c.state, c.detail) = ("error".into(), e),
        }
        machines.push(c);
    }
    machines.sort_by_key(|c| c.name.to_lowercase());
    let manual: Vec<Value> = pairing::list().into_iter().filter(|m| m.role == "manual").map(|m| json!({ "name": m.name, "has_token": m.has_token })).collect();
    Ok(Json(json!({
        "machines": machines,
        "api_tokens": own_token_names(&state),
        "running": state.tasks.running_now().into_iter().map(|(_, name)| name).collect::<Vec<_>>(),
        "manual": manual,
        "file_machines": state.config.fleet.nodes.iter().filter(|n| !pairing::moved_from_file(&n.id)).map(|n| n.name.clone()).collect::<Vec<_>>(),
    })))
}

#[derive(Serialize)]
struct MachineResult {
    id: String,
    name: String,
    /// "switched" (uses the new key), "waiting" (has it; switches at its first new login) or
    /// "missed" (must join again)
    state: String,
    detail: String,
}

/// Changes the Fleet key: hands the new key to the machines on the list, then everyone switches
pub async fn handle_key_change(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<std::net::SocketAddr>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let claims = extract_claims_or_local(&state, &headers)?;
    require_admin(&claims)?;
    match mode(&state) {
        Mode::Main => {}
        Mode::Member => return Err(bad("This machine joined another Brum's Fleet: change the key there")),
        Mode::Configured => return Err(bad(format!("The key is set by hand ({}), so Brum cannot change it", state.config.server.jwt_secret_source))),
    }
    let current = state.auth.signing_secret();
    let (salt, new_key) = crate::auth::new_own_signing_key().map_err(bad)?;

    // 1. Hand the new key to every machine on the list; each keeps it waiting
    let wrapped = fleet_key::wrap(&current, &new_key).map_err(bad)?;
    let mut set = tokio::task::JoinSet::new();
    for m in joined_machines() {
        let nonce = hex::encode(rand::random::<[u8; 16]>());
        let env = fleet_key::seal(&current, "offer", &json!({ "key": wrapped, "receipt_nonce": nonce }));
        let expect = fleet_key::receipt(&new_key, &nonce);
        set.spawn(async move {
            let sent = send(&m.urls, &env).await;
            (m, sent, expect)
        });
    }
    let mut accepted = Vec::new();
    let mut results = Vec::new();
    while let Some(Ok((m, sent, expect))) = set.join_next().await {
        let missed = |detail: String| MachineResult { id: m.id.clone(), name: m.name.clone(), state: "missed".into(), detail };
        match sent {
            Sent::Answer(v) if v.get("receipt").and_then(|r| r.as_str()) == Some(expect.as_str()) => accepted.push(m),
            Sent::Answer(_) => results.push(missed("It did not confirm the new key".into())),
            Sent::KeyMismatch => results.push(missed("It did not have this Fleet's key".into())),
            Sent::OldVersion => results.push(missed("Brum there is older than 1.29".into())),
            Sent::Offline(e) => results.push(missed(format!("Not reachable: {e}"))),
            Sent::Failed(e) => results.push(missed(e)),
        }
    }

    // 2. This machine switches: from now on only the new key counts
    state.auth.use_own_new_key(&salt, &new_key).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": e }).to_string()))?;
    tracing::warn!("Fleet: {} changed the Fleet key; {} machine(s) got the new key", claims.sub, accepted.len());

    // 3. Tell the machines that have it to switch too
    let mut set = tokio::task::JoinSet::new();
    for m in accepted {
        let env = fleet_key::seal(&new_key, "commit", &json!({}));
        set.spawn(async move {
            let sent = send(&m.urls, &env).await;
            (m, sent)
        });
    }
    while let Some(Ok((m, sent))) = set.join_next().await {
        let (st, detail) = match sent {
            Sent::Answer(_) => ("switched", String::new()),
            // It keeps the new key and switches the first time it sees a login signed with it
            _ => ("waiting", "It has the new key and switches at its first sign-in".to_string()),
        };
        results.push(MachineResult { id: m.id, name: m.name, state: st.into(), detail });
    }
    results.sort_by_key(|r| r.name.to_lowercase());
    let missed: Vec<&str> = results.iter().filter(|r| r.state == "missed").map(|r| r.name.as_str()).collect();
    crate::tools::activity::record(
        &claims.sub,
        "Fleet key changed",
        &crate::server::system_handlers::machine_label(&state),
        &if missed.is_empty() { format!("{} machine(s) switched", results.len()) } else { format!("must join again: {}", missed.join(", ")) },
        true,
    );

    // The person who changed it stays signed in here: a fresh login with the new key
    Ok(with_fresh_login(&state, &headers, connect_info, &claims, json!({ "results": results })))
}

/// The person who changed the key stays signed in: a fresh login signed with the key now in use
fn with_fresh_login(
    state: &AppState,
    headers: &HeaderMap,
    connect_info: Option<ConnectInfo<std::net::SocketAddr>>,
    claims: &crate::auth::Claims,
    mut body: Value,
) -> Response {
    body["signed_in"] = json!(false);
    let fresh = if claims.token_id.is_none() {
        state.auth.get_user_by_username(&claims.sub).ok().flatten().and_then(|u| state.auth.generate_login(&u, claims.mfa).ok())
    } else {
        None
    };
    let mut resp_token = None;
    if let Some(token) = fresh {
        body["signed_in"] = json!(true);
        if !session_cookie::wants_cookie_only(headers) {
            body["token"] = json!(token.clone());
        }
        resp_token = Some(token);
    }
    let mut resp = Json(body).into_response();
    if let Some(token) = resp_token {
        let secure = crate::server::auth_handlers::is_request_secure_peer(headers, connect_info.map(|c| c.0), &state.config.server.trusted_proxies);
        session_cookie::attach_login_cookie(resp.headers_mut(), headers, &token, state.auth.login_hours() * 3600, secure);
    }
    resp
}

/// A machine that joined leaves the Fleet: the main Brum goes off its list, the Fleet key is
/// deleted and it signs with a new key of its own, so no login or token from the Fleet works
/// here any more. Machines added by hand stay.
pub async fn handle_leave(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<std::net::SocketAddr>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let claims = extract_claims_or_local(&state, &headers)?;
    require_admin(&claims)?;
    match mode(&state) {
        Mode::Member => {}
        Mode::Main => return Err(bad("This Brum did not join another Brum's Fleet")),
        Mode::Configured => return Err(bad("The key is set in config.toml or an environment variable; remove it there")),
    }
    let main = main_machine();
    let main_name = main.as_ref().map(|m| m.name.clone()).unwrap_or_else(|| "the main Brum".into());

    // A new key first: if that fails, nothing has changed
    let (salt, key) = crate::auth::new_own_signing_key().map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    state.auth.use_own_new_key(&salt, &key).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    state.auth.set_pending_secret(None);
    let db = state.auth.db_path();
    if let Some(path) = pairing::secret_path(db) {
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Could not delete {}: {e}", path.display())))?;
        }
    }
    fleet_key::clear_next(db);
    for m in pairing::list().into_iter().filter(|m| m.role == "main") {
        let _ = pairing::remove(&m.id);
        crate::tools::fleet_tls::forget_machine(&m.id);
    }
    crate::tools::activity::record(&claims.sub, "left the Fleet", &main_name, "this machine signs with a key of its own now", true);
    Ok(with_fresh_login(&state, &headers, connect_info, &claims, json!({ "left": main_name })))
}

/// On a machine that joined: whether its key is still the Fleet's key, asked of the main Brum
pub async fn handle_key_main_status(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    let claims = extract_claims_or_local(&state, &headers)?;
    require_admin(&claims)?;
    let Some(main) = main_machine() else {
        return Ok(Json(json!({ "state": "none" })));
    };
    let env = fleet_key::seal(&state.auth.signing_secret(), "ask", &json!({}));
    let st = match send(&main.urls, &env).await {
        Sent::Answer(_) => "current",
        Sent::KeyMismatch => "stale",
        Sent::OldVersion => "old_version",
        Sent::Offline(_) | Sent::Failed(_) => "offline",
    };
    Ok(Json(json!({ "state": st, "main": { "id": main.id, "name": main.name, "url": main.urls.first() } })))
}

// ---------- Between machines ----------

fn refuse(status: StatusCode, msg: &str) -> Response {
    (status, Json(json!({ "error": msg }))).into_response()
}

/// Messages from other Fleet machines about the key. Public, but each must be signed with a key
/// this machine holds.
pub async fn handle_key_message(State(state): State<AppState>, Json(env): Json<Envelope>) -> Response {
    let db_path = state.auth.db_path().to_string();
    match env.kind.as_str() {
        // The go-ahead is signed with the next key, which only the Fleet's machines hold
        "commit" => {
            let Some(next) = state.auth.pending_secret() else {
                return refuse(StatusCode::UNAUTHORIZED, "key_mismatch");
            };
            if !fleet_key::signed_with(&env, &next) {
                return refuse(StatusCode::UNAUTHORIZED, "key_mismatch");
            }
            if let Err(e) = fleet_key::accept_fresh(&env) {
                return refuse(StatusCode::BAD_REQUEST, &e);
            }
            if let Err(e) = fleet_key::adopt_next(&db_path) {
                return refuse(StatusCode::INTERNAL_SERVER_ERROR, &e);
            }
            state.auth.set_signing_secret(&next);
            state.auth.set_pending_secret(None);
            state.auth.note_fleet_key_changed();
            let main = main_machine().map(|m| m.name).unwrap_or_else(|| "the main Brum".into());
            crate::tools::activity::record("Fleet", "Fleet key changed", &main, "this machine switched to the new key", true);
            tracing::warn!("Fleet: {} changed the Fleet key; this machine switched to it", main);
            Json(json!({ "ok": true })).into_response()
        }
        "check" | "offer" | "ask" => {
            let payload = match fleet_key::open(&env, &state.auth.signing_secret()) {
                Ok(p) => p,
                Err(e) if e == "key_mismatch" => return refuse(StatusCode::UNAUTHORIZED, "key_mismatch"),
                Err(e) => return refuse(StatusCode::BAD_REQUEST, &e),
            };
            match env.kind.as_str() {
                "ask" => Json(json!({ "ok": true })).into_response(),
                "check" => Json(json!({
                    "name": crate::server::system_handlers::machine_label(&state),
                    "version": env!("CARGO_PKG_VERSION"),
                    "api_tokens": own_token_names(&state),
                    "joined": joined_machines().into_iter().map(|m| m.name).collect::<Vec<_>>(),
                }))
                .into_response(),
                _ => {
                    // Only a machine that joined takes a new key from the main Brum
                    if mode(&state) != Mode::Member {
                        return refuse(StatusCode::CONFLICT, "This machine does not take its key from another Brum");
                    }
                    let (Some(wrapped), Some(nonce)) = (payload.get("key").and_then(|v| v.as_str()), payload.get("receipt_nonce").and_then(|v| v.as_str())) else {
                        return refuse(StatusCode::BAD_REQUEST, "incomplete");
                    };
                    let next = match fleet_key::unwrap(&state.auth.signing_secret(), wrapped) {
                        Ok(k) => k,
                        Err(e) => return refuse(StatusCode::BAD_REQUEST, &e),
                    };
                    if let Err(e) = fleet_key::save_next(&db_path, &next) {
                        return refuse(StatusCode::INTERNAL_SERVER_ERROR, &e);
                    }
                    state.auth.set_pending_secret(Some(next.clone()));
                    Json(json!({ "receipt": fleet_key::receipt(&next, nonce) })).into_response()
                }
            }
        }
        _ => refuse(StatusCode::BAD_REQUEST, "unknown message"),
    }
}
