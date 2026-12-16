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
    use_key_of_own(&state)?;
    for m in pairing::list().into_iter().filter(|m| m.role == "main" || m.role == "fleet") {
        let _ = pairing::remove(&m.id);
        crate::tools::fleet_tls::forget_machine(&m.id);
    }
    crate::tools::activity::record(&claims.sub, "left the Fleet", &main_name, "this machine signs with a key of its own now", true);
    Ok(with_fresh_login(&state, &headers, connect_info, &claims, json!({ "left": main_name })))
}

/// On a machine that joined, when the main Brum is gone for good (#215): this machine makes a
/// Fleet key of its own and becomes the main Brum. The old main Brum is forgotten; the Fleet's
/// other machines stay listed as "rejoin" until each joins here with a new code.
pub async fn handle_become_main(
    State(state): State<AppState>,
    connect_info: Option<ConnectInfo<std::net::SocketAddr>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let claims = extract_claims_or_local(&state, &headers)?;
    require_admin(&claims)?;
    match mode(&state) {
        Mode::Member => {}
        Mode::Main => return Err(bad("This Brum is the main Brum already")),
        Mode::Configured => return Err(bad("The key is set in config.toml or an environment variable; remove it there")),
    }
    let old_main = main_machine().map(|m| m.name).unwrap_or_else(|| "the old main Brum".into());
    use_key_of_own(&state)?;
    let mut rejoin = Vec::new();
    for m in pairing::list() {
        match m.role.as_str() {
            "main" => {
                let _ = pairing::remove(&m.id);
                crate::tools::fleet_tls::forget_machine(&m.id);
            }
            "fleet" => {
                rejoin.push(m.name.clone());
                let _ = pairing::add(PairedMachine { role: "rejoin".into(), paired_by: old_main.clone(), ..m });
            }
            _ => {}
        }
    }
    let detail = if rejoin.is_empty() { "no other machines to join again".to_string() } else { format!("to join again: {}", rejoin.join(", ")) };
    crate::tools::activity::record(&claims.sub, "became the main Brum", &old_main, &detail, true);
    Ok(with_fresh_login(&state, &headers, connect_info, &claims, json!({ "old_main": old_main, "rejoin": rejoin })))
}

/// This machine stops using the Fleet's key and signs with a new key of its own
fn use_key_of_own(state: &AppState) -> Result<(), ApiError> {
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
    Ok(())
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
        "check" | "offer" | "ask" | "list" => {
            let payload = match fleet_key::open(&env, &state.auth.signing_secret()) {
                Ok(p) => p,
                Err(e) if e == "key_mismatch" => return refuse(StatusCode::UNAUTHORIZED, "key_mismatch"),
                Err(e) => return refuse(StatusCode::BAD_REQUEST, &e),
            };
            match env.kind.as_str() {
                "ask" => Json(json!({ "ok": true })).into_response(),
                // A machine that joined asks for the Fleet's list; the answer is signed too, so
                // nobody on the way can slip in a machine of their own (#214)
                "list" => {
                    if mode(&state) != Mode::Main {
                        return refuse(StatusCode::CONFLICT, "This machine does not manage a Fleet");
                    }
                    // `open` above checked the signature, the time and that it is new
                    let asker = payload.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let asker_urls: Vec<String> = payload.get("urls").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
                    let machines = fleet_list_for(&asker, &asker_urls);
                    let answer = fleet_key::seal(&state.auth.signing_secret(), "list-answer", &json!({ "machines": machines, "for": env.nonce }));
                    Json(answer).into_response()
                }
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

// ---------- The Fleet's list, shared with every machine that joined (#214) ----------

/// Another machine of the Fleet, as the main Brum hands it on
#[derive(Debug, Clone, Serialize, serde::Deserialize, PartialEq)]
pub struct ListedMachine {
    pub id: String,
    pub name: String,
    pub urls: Vec<String>,
    #[serde(default)]
    pub os: String,
    /// Its https certificate, when the main Brum trusts one for it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
}

/// On the main Brum: every machine that joined, except the one asking and the ones hidden from it
fn fleet_list_for(asker: &str, asker_urls: &[String]) -> Vec<ListedMachine> {
    let pins = crate::tools::fleet_tls::pins();
    let joined = joined_machines();
    // Which machine is asking: by the id it was given, or (older machines) by its addresses
    let who = joined.iter().find(|m| !asker.is_empty() && m.id == asker).or_else(|| joined.iter().find(|m| m.urls.iter().any(|u| asker_urls.contains(u)))).map(|m| m.id.clone()).unwrap_or_default();
    joined
        .into_iter()
        .filter(|m| m.id != who && m.id != asker && !m.urls.iter().any(|u| asker_urls.contains(u)))
        // A machine that cannot be told apart sees only the machines hidden from nobody
        .filter(|m| if who.is_empty() { m.details.hidden_from.is_empty() } else { !m.details.hidden_from.contains(&who) })
        .map(|m| ListedMachine {
            certificate: pins.iter().find(|p| p.machine == m.id).map(|p| p.fingerprint.clone()),
            id: m.id,
            name: m.name,
            urls: m.urls,
            os: m.os,
        })
        .collect()
}

/// On a machine that joined: asks the main Brum for the Fleet's list and keeps it as machines
/// of role "fleet". Returns how many there are. A machine that is not in a Fleet (any more)
/// forgets them.
pub async fn refresh_fleet_list(state: &AppState) -> Result<usize, String> {
    let listed: Vec<PairedMachine> = pairing::list().into_iter().filter(|m| m.role == "fleet").collect();
    let main = match (mode(state), main_machine()) {
        (Mode::Member, Some(m)) => m,
        _ => {
            for m in &listed {
                forget_listed(m);
            }
            return Ok(0);
        }
    };
    // This machine's addresses as it gave them when joining (http or https), so the main
    // Brum leaves it out of the list even when it does not know the id yet
    let port = state.config.server.port;
    let own_urls: Vec<String> = main.urls.first().map(|u| [pairing::own_addresses(port, u, false), pairing::own_addresses(port, u, true)].concat()).unwrap_or_default();
    let ask = fleet_key::seal(&state.auth.signing_secret(), "list", &json!({ "id": main.details.fleet_id.clone().unwrap_or_default(), "urls": own_urls }));
    let answer = match send(&main.urls, &ask).await {
        Sent::Answer(v) => v,
        Sent::KeyMismatch => return Err("This machine's Fleet key is out of date".into()),
        Sent::OldVersion => return Err("The main Brum runs an older Brum".into()),
        Sent::Failed(e) | Sent::Offline(e) => return Err(e),
    };
    let env: Envelope = serde_json::from_value(answer).map_err(|_| "The main Brum sent an older answer".to_string())?;
    if env.kind != "list-answer" {
        return Err("The main Brum sent an older answer".into());
    }
    let payload = fleet_key::open(&env, &state.auth.signing_secret()).map_err(|_| "The list was not signed with the Fleet key".to_string())?;
    // The answer belongs to this question, not an old one played back
    if payload.get("for").and_then(|v| v.as_str()) != Some(ask.nonce.as_str()) {
        return Err("The list does not answer this question".into());
    }
    let machines: Vec<ListedMachine> = payload.get("machines").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    Ok(keep_fleet_list(state, &main, machines))
}

/// Puts the main Brum's list in place: new machines added, changed ones updated, gone ones
/// removed. Machines this Brum lists itself (added by address, config.toml) are left alone.
fn keep_fleet_list(state: &AppState, main: &PairedMachine, machines: Vec<ListedMachine>) -> usize {
    let mine: Vec<PairedMachine> = pairing::list();
    let file = &state.config.fleet.nodes;
    let mut kept = Vec::new();
    for lm in machines.into_iter().take(200) {
        if lm.id.trim().is_empty() || lm.urls.is_empty() || lm.id == main.id {
            continue;
        }
        // The same machine already listed here some other way wins
        let clash = mine.iter().filter(|m| m.role != "fleet").any(|m| m.id == lm.id || m.urls.iter().any(|u| lm.urls.contains(u)))
            || file.iter().any(|n| n.id == lm.id || n.addresses().iter().any(|a| lm.urls.contains(a)));
        if clash {
            continue;
        }
        let old = mine.iter().find(|m| m.role == "fleet" && m.id == lm.id);
        let same = old.is_some_and(|o| o.name == lm.name && o.urls == lm.urls && o.os == lm.os);
        if !same {
            let m = PairedMachine {
                id: lm.id.clone(),
                name: lm.name.chars().take(80).collect(),
                urls: lm.urls.iter().take(8).cloned().collect(),
                os: lm.os.clone(),
                role: "fleet".into(),
                paired_at: old.map(|o| o.paired_at).unwrap_or_else(|| chrono::Utc::now().timestamp()),
                paired_by: main.name.clone(),
                ..Default::default()
            };
            if pairing::add(m).is_err() {
                continue;
            }
            crate::server::fleet::forget_live_address(&lm.id);
            if old.is_none() {
                tracing::info!("Fleet: {} listed {} ({})", main.name, lm.name, lm.urls.join(", "));
            }
        }
        // Its https certificate, as the main Brum trusts it
        if let Some(fp) = &lm.certificate {
            let pinned = crate::tools::fleet_tls::pins().iter().any(|p| p.machine == lm.id && &p.fingerprint == fp);
            if !pinned && lm.urls.iter().any(|u| u.starts_with("https://")) {
                let _ = crate::tools::fleet_tls::trust(&lm.id, &lm.urls, fp, &format!("listed by {}", main.name));
            }
        }
        kept.push(lm.id);
    }
    for m in mine.iter().filter(|m| m.role == "fleet" && !kept.contains(&m.id)) {
        tracing::info!("Fleet: {} no longer lists {}", main.name, m.name);
        forget_listed(m);
    }
    kept.len()
}

fn forget_listed(m: &PairedMachine) {
    let _ = pairing::remove(&m.id);
    crate::tools::fleet_tls::forget_machine(&m.id);
    crate::server::fleet::forget_live_address(&m.id);
}

/// Keeps the Fleet's list up to date on a machine that joined: shortly after start, then
/// every five minutes
pub fn start_list_refresh(state: AppState) {
    let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
    rt.spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        loop {
            if mode(&state) == Mode::Member {
                if let Err(e) = refresh_fleet_list(&state).await {
                    tracing::debug!("Fleet list not refreshed: {e}");
                }
            } else if pairing::list().iter().any(|m| m.role == "fleet") {
                let _ = refresh_fleet_list(&state).await;
            }
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    });
}

/// Fleet Control asks for a fresh list when it opens (admins)
pub async fn handle_list_refresh(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    let claims = extract_claims_or_local(&state, &headers)?;
    require_admin(&claims)?;
    match refresh_fleet_list(&state).await {
        Ok(n) => Ok(Json(json!({ "ok": true, "machines": n }))),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e }))),
    }
}
