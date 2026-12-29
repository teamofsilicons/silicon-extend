//! Session and command access checks: organization team changes, membership changes,
//! sign-outs, deletions, custodian changes, event stream replay, and token check caching.

mod common;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use extend_protocol::DeviceOs;
use extend_protocol::model::EnrollmentCreate;
use extend_service::accounts::local::LocalAccounts;
use extend_service::config::{AccountsMode, TingMode, Tuning};
use extend_service::db::World;
use extend_service::files::{DynFiles, FileStore, NewFile, Opened, Stored};
use extend_service::scheduler::{self, Backoff};
use futures::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use uuid::Uuid;

const SECRET: &str = "sa_app_extend_recheck_secret";
const ISSUER: &str = "https://accounts.recheck.example";

#[derive(Clone)]
struct FeedItem {
    cursor: i64,
    event_type: String,
    data: Value,
}

#[derive(Default)]
struct AccountsStub {
    jwks: Vec<Value>,
    inactive: HashSet<String>,
    accounts: HashMap<String, Value>,
    introspect_calls: usize,
    account_events_fail: Option<StatusCode>,
    introspect_fail: Option<StatusCode>,
    /// Events per feed ("account_events" or "sign_outs").
    feeds: HashMap<String, Vec<FeedItem>>,
    next_cursor: i64,
    /// Last acknowledged cursor per (feed, receiver).
    acked: HashMap<(String, String), i64>,
    /// Active receiver names currently connected (for tests to observe).
    connected: HashMap<(String, String), usize>,
    notify: Arc<Notify>,
}

impl AccountsStub {
    fn push_event(&mut self, feed: &str, event_type: &str, data: Value) -> i64 {
        self.next_cursor += 1;
        let cursor = self.next_cursor;
        self.feeds.entry(feed.to_owned()).or_default().push(FeedItem {
            cursor,
            event_type: event_type.to_owned(),
            data,
        });
        self.notify.notify_waiters();
        cursor
    }

    fn emit_account_event(&mut self, event_type: &str, data: Value) -> i64 {
        let now = time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        let envelope = json!({
            "event_id": Uuid::now_v7().to_string(),
            "type": event_type,
            "occurred_at": now,
            "app_id": "extend",
            "data": data,
        });
        self.push_event("account_events", event_type, envelope)
    }

    fn emit_sign_out(&mut self, uuid: &str) -> i64 {
        self.push_event("sign_outs", "signed_out", json!({"account_uuid": uuid}))
    }
}

type SharedAccounts = Arc<Mutex<AccountsStub>>;

#[derive(Default)]
struct OrgsStub {
    contexts: HashMap<String, Value>,
    calls: usize,
    fail: Option<StatusCode>,
    hang: bool,
}

type SharedOrgs = Arc<Mutex<OrgsStub>>;

fn claims_of(token: &str) -> Value {
    let payload = token.split('.').nth(1).unwrap_or_default();
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .unwrap_or_default();
    serde_json::from_slice::<Value>(&bytes).unwrap_or_default()
}

fn check_app_auth(h: &HeaderMap) -> Option<Response> {
    let want = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("extend:{SECRET}"))
    );
    if h.get("authorization").and_then(|v| v.to_str().ok()) == Some(want.as_str()) {
        None
    } else {
        Some(
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error": {"code": "invalid_client", "message": "bad credentials"}})),
            )
                .into_response(),
        )
    }
}

fn accounts_router(stub: SharedAccounts) -> Router {
    Router::new()
        .route(
            "/.well-known/openid-configuration",
            get(|| async {
                Json(json!({
                    "issuer": ISSUER,
                    "authorization_endpoint": format!("{ISSUER}/authorize"),
                    "token_endpoint": format!("{ISSUER}/v1/oauth/token"),
                    "jwks_uri": format!("{ISSUER}/.well-known/jwks.json"),
                }))
            }),
        )
        .route(
            "/.well-known/jwks.json",
            get(|State(s): State<SharedAccounts>| async move {
                let keys = s.lock().unwrap().jwks.clone();
                Json(json!({"keys": keys}))
            }),
        )
        .route(
            "/v1/oauth/introspect",
            post(
                |State(s): State<SharedAccounts>, h: HeaderMap, Form(f): Form<HashMap<String, String>>| async move {
                    if let Some(r) = check_app_auth(&h) {
                        return r;
                    }
                    let mut st = s.lock().unwrap();
                    st.introspect_calls += 1;
                    if let Some(code) = st.introspect_fail {
                        return (
                            code,
                            Json(json!({"error": {"code": "unavailable", "message": "accounts unavailable"}})),
                        )
                            .into_response();
                    }
                    let token = f.get("token").cloned().unwrap_or_default();
                    let claims = claims_of(&token);
                    let sub = claims["sub"].as_str().unwrap_or_default().to_owned();
                    let exp = claims["exp"].as_i64().unwrap_or(0);
                    let now = time::OffsetDateTime::now_utc().unix_timestamp();
                    let active = !sub.is_empty() && exp > now && !st.inactive.contains(&sub);
                    if active {
                        Json(json!({
                            "active": true,
                            "sub": sub,
                            "client_id": "extend",
                            "token_type": "access_token",
                            "exp": exp,
                            "iat": claims["iat"],
                            "fid": claims["fid"],
                        }))
                        .into_response()
                    } else {
                        Json(json!({"active": false})).into_response()
                    }
                },
            ),
        )
        .route(
            "/v1/oauth/revoke",
            post(
                |State(s): State<SharedAccounts>, h: HeaderMap, Form(f): Form<HashMap<String, String>>| async move {
                    if let Some(r) = check_app_auth(&h) {
                        return r;
                    }
                    let token = f.get("token").cloned().unwrap_or_default();
                    let sub = claims_of(&token)["sub"].as_str().unwrap_or_default().to_owned();
                    if !sub.is_empty() {
                        s.lock().unwrap().inactive.insert(sub);
                    }
                    StatusCode::OK.into_response()
                },
            ),
        )
        .route(
            "/v1/accounts/{uuid}",
            get(
                |State(s): State<SharedAccounts>, h: HeaderMap, Path(uuid): Path<String>| async move {
                    if let Some(r) = check_app_auth(&h) {
                        return r;
                    }
                    let st = s.lock().unwrap();
                    match st.accounts.get(&uuid) {
                        Some(a) => Json(a.clone()).into_response(),
                        None => (
                            StatusCode::NOT_FOUND,
                            Json(json!({"error": {"code": "not_found", "message": "no account"}})),
                        )
                            .into_response(),
                    }
                },
            ),
        )
        .route(
            "/v1/accounts/by-id/{id}",
            get(
                |State(s): State<SharedAccounts>, h: HeaderMap, Path(id): Path<String>| async move {
                    if let Some(r) = check_app_auth(&h) {
                        return r;
                    }
                    let st = s.lock().unwrap();
                    match st.accounts.values().find(|a| a["id"] == id.as_str()) {
                        Some(a) => Json(a.clone()).into_response(),
                        None => (
                            StatusCode::NOT_FOUND,
                            Json(json!({"error": {"code": "not_found", "message": "no account"}})),
                        )
                            .into_response(),
                    }
                },
            ),
        )
        .route(
            "/v1/apps/extend/users",
            get(
                |State(s): State<SharedAccounts>, h: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                    if let Some(r) = check_app_auth(&h) {
                        return r;
                    }
                    let status = q.get("status").map(String::as_str).unwrap_or("");
                    let items: Vec<Value> = s
                        .lock()
                        .unwrap()
                        .accounts
                        .values()
                        .filter(|a| a["status"].as_str() == Some(status))
                        .map(|a| json!({"uuid": a["uuid"], "status": a["status"]}))
                        .collect();
                    Json(json!({"items": items, "next_cursor": null})).into_response()
                },
            ),
        )
        .route(
            "/v1/events/stream",
            get(
                |State(s): State<SharedAccounts>, h: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                    if let Some(r) = check_app_auth(&h) {
                        return r;
                    }
                    let feed = q.get("feed").cloned().unwrap_or_else(|| "account_events".into());
                    let receiver = q.get("receiver").cloned().unwrap_or_else(|| "default".into());
                    let (start_after, reset, notify) = {
                        let mut st = s.lock().unwrap();
                        if feed == "account_events"
                            && let Some(code) = st.account_events_fail
                        {
                            return (
                                code,
                                Json(json!({"error": {"code": "stream_subscription_required", "message": "no stream subscription"}})),
                            )
                                .into_response();
                        }
                        let key = (feed.clone(), receiver.clone());
                        *st.connected.entry(key.clone()).or_default() += 1;
                        let latest = st.next_cursor;
                        match st.acked.get(&key).copied() {
                            Some(acked) => (acked, false, st.notify.clone()),
                            None => {
                                st.acked.insert(key, latest);
                                (latest, true, st.notify.clone())
                            }
                        }
                    };
                    let (tx, rx) = mpsc::unbounded_channel::<Result<SseEvent, std::convert::Infallible>>();
                    let _ = tx.send(Ok(SseEvent::default().comment("connected")));
                    if reset {
                        let _ = tx.send(Ok(SseEvent::default()
                            .id(start_after.to_string())
                            .event("reset")
                            .data("{}")));
                    }
                    let stub_bg = s.clone();
                    tokio::spawn(async move {
                        let mut sent_up_to = start_after;
                        let mut sent_ready = false;
                        struct Guard {
                            stub: SharedAccounts,
                            key: (String, String),
                        }
                        impl Drop for Guard {
                            fn drop(&mut self) {
                                let mut st = self.stub.lock().unwrap();
                                if let Some(n) = st.connected.get_mut(&self.key) {
                                    *n = n.saturating_sub(1);
                                }
                            }
                        }
                        let _guard = Guard {
                            stub: stub_bg.clone(),
                            key: (feed.clone(), receiver.clone()),
                        };
                        loop {
                            let items: Vec<FeedItem> = {
                                let st = stub_bg.lock().unwrap();
                                st.feeds
                                    .get(&feed)
                                    .map(|list| list.iter().filter(|i| i.cursor > sent_up_to).cloned().collect())
                                    .unwrap_or_default()
                            };
                            for item in items {
                                sent_up_to = item.cursor;
                                if tx
                                    .send(Ok(SseEvent::default()
                                        .id(item.cursor.to_string())
                                        .event(item.event_type)
                                        .data(item.data.to_string())))
                                    .is_err()
                                {
                                    return;
                                }
                            }
                            if !sent_ready {
                                sent_ready = true;
                                if tx.send(Ok(SseEvent::default().event("ready").data("{}"))).is_err() {
                                    return;
                                }
                            }
                            let notified = notify.notified();
                            tokio::select! {
                                _ = notified => {}
                                _ = tokio::time::sleep(Duration::from_secs(5)) => {
                                    if tx.send(Ok(SseEvent::default().comment("heartbeat"))).is_err() {
                                        return;
                                    }
                                }
                            }
                        }
                    });
                    let stream = futures::stream::unfold(rx, |mut rx| async move {
                        rx.recv().await.map(|item| (item, rx))
                    });
                    Sse::new(stream).into_response()
                },
            ),
        )
        .route(
            "/v1/events/ack",
            post(|State(s): State<SharedAccounts>, h: HeaderMap, Json(body): Json<Value>| async move {
                if let Some(r) = check_app_auth(&h) {
                    return r;
                }
                let feed = body["feed"].as_str().unwrap_or("account_events").to_owned();
                let receiver = body["receiver"].as_str().unwrap_or("default").to_owned();
                let id = body["id"].as_i64().unwrap_or(0);
                s.lock().unwrap().acked.insert((feed, receiver), id);
                StatusCode::NO_CONTENT.into_response()
            }),
        )
        .with_state(stub)
}

fn orgs_router(stub: SharedOrgs) -> Router {
    Router::new()
        .route(
            "/v1/integrations/extend/me",
            get(|State(s): State<SharedOrgs>, h: HeaderMap| async move {
                if s.lock().unwrap().hang {
                    std::future::pending::<()>().await;
                }
                let mut st = s.lock().unwrap();
                st.calls += 1;
                if let Some(code) = st.fail {
                    return (
                        code,
                        Json(json!({"error": {"code": "unavailable", "message": "orgs unavailable"}})),
                    )
                        .into_response();
                }
                let token = h
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.strip_prefix("Bearer "))
                    .unwrap_or("");
                match st.contexts.get(token) {
                    Some(v) => Json(v.clone()).into_response(),
                    None => StatusCode::UNAUTHORIZED.into_response(),
                }
            }),
        )
        .with_state(stub)
}

fn org_context(uuid: &str, in_org: bool, admin: bool, teams: &[&str]) -> Value {
    let orgs = if in_org {
        vec![json!({
            "org_id": "studio",
            "name": "Studio",
            "capabilities": {"owner": admin, "admin": admin}
        })]
    } else {
        vec![]
    };
    let mut groups: Vec<String> = Vec::new();
    if in_org {
        groups.push("organization:studio".into());
        for t in teams {
            groups.push(format!("team:studio/{t}"));
        }
    }
    json!({
        "account_uuid": uuid,
        "organizations": orgs,
        "groups": groups,
        "share_targets": [
            {"org_id": "studio", "id": "studio/design", "type": "team", "name": "Design"},
            {"org_id": "studio", "id": "studio/ops", "type": "team", "name": "Ops"},
        ]
    })
}

fn jwk(signer: &LocalAccounts, kid: &str) -> Value {
    let mut key = serde_json::to_value(signer.jwks_value()).unwrap()["keys"][0].clone();
    key["kid"] = json!(kid);
    key
}

struct Stack {
    env: common::Env,
    accounts_stub: SharedAccounts,
    orgs_stub: SharedOrgs,
    signer: LocalAccounts,
    db_url: String,
    accounts_url: String,
    orgs_url: String,
}

async fn start_stack(tuning: Tuning) -> Stack {
    let accounts_stub: SharedAccounts = Arc::default();
    let orgs_stub: SharedOrgs = Arc::default();
    let signer = LocalAccounts::new(ISSUER, "extend");
    {
        let mut st = accounts_stub.lock().unwrap();
        st.jwks = vec![jwk(&signer, "k1")];
        for (id, custodian) in common::ACCOUNTS {
            let acc = signer.ensure(id, *custodian).unwrap();
            let mut obj = json!({
                "uuid": acc.uuid,
                "kind": match acc.kind { extend_protocol::model::MemberKind::Carbon => "carbon", extend_protocol::model::MemberKind::Silicon => "silicon" },
                "id": acc.id,
                "display_name": acc.display_name,
                "status": "active",
            });
            if let Some(c_id) = custodian {
                let c = signer.ensure(c_id, None).unwrap();
                obj["custodian"] = json!({"uuid": c.uuid, "id": c.id, "kind": "carbon"});
            }
            st.accounts.insert(acc.uuid.clone(), obj);
        }
    }
    let acc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let accounts_url = format!("http://{}", acc_listener.local_addr().unwrap());
    let acc_app = accounts_router(accounts_stub.clone());
    tokio::spawn(async move { axum::serve(acc_listener, acc_app).await.unwrap() });

    let org_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let orgs_url = format!("http://{}", org_listener.local_addr().unwrap());
    let org_app = orgs_router(orgs_stub.clone());
    tokio::spawn(async move { axum::serve(org_listener, org_app).await.unwrap() });

    let (db_url, data) = common::database("recheck").await;
    let env = start_copy(&db_url, data, &accounts_url, &orgs_url, tuning).await;
    Stack {
        env,
        accounts_stub,
        orgs_stub,
        signer,
        db_url,
        accounts_url,
        orgs_url,
    }
}

async fn start_copy(
    db_url: &str,
    data: std::path::PathBuf,
    accounts_url: &str,
    orgs_url: &str,
    tuning: Tuning,
) -> common::Env {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let mut cfg = common::config(db_url.to_owned(), addr, data, tuning);
    cfg.accounts = AccountsMode::Sdk {
        app_secret: SECRET.into(),
    };
    cfg.accounts_issuer = None;
    cfg.accounts_backend_url = accounts_url.to_owned();
    cfg.organizations_url = orgs_url.to_owned();
    cfg.ting = TingMode::Local;
    let state = extend_service::migrate_and_build(cfg).await.unwrap();
    let pool = state.pool.clone();
    tokio::spawn(extend_service::serve_on(listener, state.clone()));
    let client = silicon_extend_client::Client::connect(&base).await.unwrap();
    common::Env {
        base,
        pool,
        client,
        state,
    }
}

impl Stack {
    fn mint(&self, id: &str, ttl_s: i64) -> (String, String) {
        let acc = self.signer.ensure(id, common::custodian_of(id)).unwrap();
        let token = self.signer.mint_with(&acc, ttl_s, "extend", ISSUER, "k1");
        (token, acc.uuid)
    }

    fn set_org(&self, token: &str, uuid: &str, in_org: bool, admin: bool, teams: &[&str]) {
        self.orgs_stub
            .lock()
            .unwrap()
            .contexts
            .insert(token.to_owned(), org_context(uuid, in_org, admin, teams));
    }

    async fn pair_org_device(&self, admin_token: &str, name: &str, teams: &[&str]) -> (String, String) {
        let enroll = self
            .env
            .client
            .enroll(&EnrollmentCreate {
                os: DeviceOs::Linux,
                os_version: None,
                model: None,
                app_version: "1.1.0".into(),
                engine_version: None,
            })
            .await
            .unwrap();
        let body = json!({
            "type": "pairing",
            "data": {
                "name": name,
                "organization_id": "studio",
                "team_ids": teams,
                "pairing_code": enroll.pairing_code,
            }
        });
        let (status, device) = common::api(&self.env, "POST", "/api/v2/pairings", admin_token, Some(body)).await;
        assert_eq!(status, 201, "pair {name}: {device}");
        let id = device["data"]["device_id"].as_str().unwrap().to_owned();
        let cred = common::credential_of(&self.env, enroll.enrollment_id, &enroll.enrollment_secret).await;
        (id, cred)
    }
}

/// A scripted device that holds commands until explicitly released (or cancelled), so tests can
/// withdraw access while a command is in flight.
struct HoldDevice {
    frames: Arc<Mutex<Vec<Value>>>,
    release: Arc<Notify>,
    received_command: Arc<Notify>,
    hold_commands: Arc<std::sync::atomic::AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for HoldDevice {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl HoldDevice {
    async fn connect(env: &common::Env, credential: &str) -> Self {
        let world = World::production();
        let id = extend_service::state::device_by_credential(&env.state, credential)
            .await
            .unwrap()
            .expect("paired device");
        let mut req = env
            .client
            .ws_url("/api/v1/device/connect")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("authorization", format!("Extend-Device {credential}").parse().unwrap());
        let (mut ws, _) = tokio_tungstenite::connect_async(req).await.expect("device socket");
        let hello = common::hello(DeviceOs::Linux, "1.1.0");
        ws.send(Message::Text(hello.to_string().into())).await.unwrap();
        let fence = Uuid::new_v4().as_bytes().to_vec();
        ws.send(Message::Ping(fence.clone().into())).await.unwrap();
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let frames = Arc::new(Mutex::new(Vec::new()));
        let release = Arc::new(Notify::new());
        let received_command = Arc::new(Notify::new());
        let hold_commands = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (f, rel, got, hold) = (
            frames.clone(),
            release.clone(),
            received_command.clone(),
            hold_commands.clone(),
        );
        let task = tokio::spawn(async move {
            let mut ready_tx = Some(ready_tx);
            let mut held: Vec<Value> = Vec::new();
            loop {
                tokio::select! {
                    _ = rel.notified() => {
                        for cmd_id in held.drain(..) {
                            let answer = json!({
                                "type": "result",
                                "id": cmd_id,
                                "ok": true,
                                "output": {},
                                "text": "released",
                                "error": Value::Null,
                                "files": [],
                            });
                            let _ = ws.send(Message::Text(answer.to_string().into())).await;
                        }
                    }
                    m = ws.next() => {
                        let Some(Ok(m)) = m else { break };
                        if let Message::Pong(ref bytes) = m
                            && bytes.as_ref() == fence.as_slice()
                            && let Some(tx) = ready_tx.take()
                        {
                            let _ = tx.send(());
                            continue;
                        }
                        let Message::Text(t) = m else {
                            if matches!(m, Message::Close(_)) { break }
                            continue;
                        };
                        let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                        f.lock().unwrap().push(v.clone());
                        match v["type"].as_str() {
                            Some("ping") => {
                                let _ = ws.send(Message::Text(json!({"type": "pong", "nonce": v["nonce"]}).to_string().into())).await;
                            }
                            Some("command") => {
                                got.notify_waiters();
                                if hold.load(std::sync::atomic::Ordering::SeqCst) {
                                    held.push(v["id"].clone());
                                } else {
                                    let answer = json!({
                                        "type": "result",
                                        "id": v["id"],
                                        "ok": true,
                                        "output": {},
                                        "text": "immediate",
                                        "error": Value::Null,
                                        "files": [],
                                    });
                                    let _ = ws.send(Message::Text(answer.to_string().into())).await;
                                }
                            }
                            Some("cancel") => {
                                held.retain(|id| *id != v["id"]);
                            }
                            _ => {}
                        }
                    }
                }
            }
        });
        tokio::time::timeout(Duration::from_secs(10), async {
            ready_rx.await.unwrap();
            loop {
                let d = extend_service::domain::load_device(&env.state, &world, &id)
                    .await
                    .unwrap()
                    .unwrap();
                if d.state == "ready" && env.state.hub.is_connected(&d.key(&world)).await {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .expect("hold device ready");
        Self {
            frames,
            release,
            received_command,
            hold_commands,
            task,
        }
    }

    fn count(&self, kind: &str) -> usize {
        self.frames.lock().unwrap().iter().filter(|v| v["type"] == kind).count()
    }

    async fn wait_for_commands(&self, want: usize) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.count("command") < want {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "timed out waiting for {want} command frames");
            let _ = tokio::time::timeout(Duration::from_millis(50), self.received_command.notified()).await;
        }
    }

    async fn wait_for_frame(&self, kind: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.count(kind) == 0 {
            assert!(Instant::now() < deadline, "timed out waiting for {kind} frame");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    fn release_all(&self) {
        self.release.notify_waiters();
    }
}

async fn start_session(env: &common::Env, token: &str, device_id: &str) -> String {
    let (s, v) = common::api(
        env,
        "POST",
        "/api/v2/sessions",
        token,
        Some(json!({"type": "session", "data": {"device_id": device_id}})),
    )
    .await;
    assert_eq!(s, 201, "start session: {v}");
    v["data"]["session_id"].as_str().unwrap().to_owned()
}

fn spawn_command(base: &str, token: &str, sid: &str, timeout_ms: u64) -> tokio::task::JoinHandle<(u16, Value)> {
    let url = format!("{base}/api/v2/sessions/{sid}/commands");
    let token = token.to_owned();
    tokio::spawn(async move {
        let resp = reqwest::Client::new()
            .post(url)
            .header("authorization", format!("Bearer {token}"))
            .json(&json!({"type": "command", "data": {"command": "snapshot", "args": [], "timeout_ms": timeout_ms}}))
            .send()
            .await
            .unwrap();
        let status = resp.status().as_u16();
        (status, resp.json().await.unwrap_or(Value::Null))
    })
}

#[tokio::test]
async fn team_removed_ends_running_command_and_keeps_unrelated_sessions() {
    let stack = start_stack(Tuning::default()).await;
    let (alice, alice_u) = stack.mint("c:alice", 1800);
    let (bob, bob_u) = stack.mint("c:bob", 1800);
    let (carol, carol_u) = stack.mint("c:carol", 1800);
    let (chef, chef_u) = stack.mint("si:chef", 1800);
    let (scout, scout_u) = stack.mint("si:scout", 1800);
    stack.set_org(&alice, &alice_u, true, true, &[]);
    stack.set_org(&bob, &bob_u, true, false, &["design"]);
    stack.set_org(&carol, &carol_u, true, false, &["ops"]);
    stack.set_org(&chef, &chef_u, true, false, &["design"]);
    stack.set_org(&scout, &scout_u, true, false, &["design"]);

    let (d1, cred1) = stack.pair_org_device(&alice, "Org box 1", &["design", "ops"]).await;
    let (d2, cred2) = stack.pair_org_device(&alice, "Org box 2", &["design"]).await;
    let dev1 = HoldDevice::connect(&stack.env, &cred1).await;
    let dev2 = HoldDevice::connect(&stack.env, &cred2).await;

    // 1. chef (design only) runs a 60 s command on d1; scout runs a command on d2.
    let sid1 = start_session(&stack.env, &chef, &d1).await;
    let sid2 = start_session(&stack.env, &scout, &d2).await;
    let cmd1 = spawn_command(&stack.env.base, &chef, &sid1, 60_000);
    let cmd2 = spawn_command(&stack.env.base, &scout, &sid2, 60_000);
    dev1.wait_for_commands(1).await;
    dev2.wait_for_commands(1).await;

    // Remove `design` from d1 (leaving `ops`).
    let (s, v) = common::api(
        &stack.env,
        "PUT",
        &format!("/api/v2/devices/{d1}/teams"),
        &alice,
        Some(json!({"type": "team_access", "data": {"team_ids": ["ops"]}})),
    )
    .await;
    assert_eq!(s, 200, "{v}");

    let (status, body) = tokio::time::timeout(Duration::from_secs(4), cmd1)
        .await
        .expect("removing team must end chef's running command at once")
        .unwrap();
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["data"]["code"], "session_ended", "{body}");
    assert_eq!(body["data"]["details"]["end_reason"], "access_removed", "{body}");
    assert_eq!(body["data"]["details"]["may_have_run"], true, "{body}");
    dev1.wait_for_frame("cancel").await;

    // scout on d2 was NOT affected.
    dev2.release_all();
    let (s2, b2) = tokio::time::timeout(Duration::from_secs(4), cmd2)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(s2, 200, "unrelated device session must stay alive: {b2}");

    // 2. carol (in remaining team `ops`) runs on d1 while d1 has ["design", "ops"];
    //    removing `design` must NOT end carol's running command.
    let (s, v) = common::api(
        &stack.env,
        "PUT",
        &format!("/api/v2/devices/{d1}/teams"),
        &alice,
        Some(json!({"type": "team_access", "data": {"team_ids": ["design", "ops"]}})),
    )
    .await;
    assert_eq!(s, 200, "{v}");
    let sid_carol = start_session(&stack.env, &carol, &d1).await;
    let cmd_carol = spawn_command(&stack.env.base, &carol, &sid_carol, 60_000);
    dev1.wait_for_commands(2).await;
    let (s, v) = common::api(
        &stack.env,
        "PUT",
        &format!("/api/v2/devices/{d1}/teams"),
        &alice,
        Some(json!({"type": "team_access", "data": {"team_ids": ["ops"]}})),
    )
    .await;
    assert_eq!(s, 200, "{v}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    dev1.release_all();
    let (sc, bc) = tokio::time::timeout(Duration::from_secs(4), cmd_carol)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sc, 200, "remaining team member's command must finish: {bc}");
    let _ = common::api(
        &stack.env,
        "POST",
        &format!("/api/v2/sessions/{sid_carol}/end"),
        &carol,
        None,
    )
    .await;

    // 3. Idle session: bob (design only) starts an idle session on d1, admin removes design -> ended.
    let (s, _) = common::api(
        &stack.env,
        "PUT",
        &format!("/api/v2/devices/{d1}/teams"),
        &alice,
        Some(json!({"type": "team_access", "data": {"team_ids": ["design"]}})),
    )
    .await;
    assert_eq!(s, 200);
    let sid_bob = start_session(&stack.env, &bob, &d1).await;
    let (s, _) = common::api(
        &stack.env,
        "PUT",
        &format!("/api/v2/devices/{d1}/teams"),
        &alice,
        Some(json!({"type": "team_access", "data": {"team_ids": []}})),
    )
    .await;
    assert_eq!(s, 200);
    let (_, sess) = common::api(&stack.env, "GET", &format!("/api/v2/sessions/{sid_bob}"), &alice, None).await;
    assert_eq!(sess["data"]["state"], "ended", "{sess}");
    assert_eq!(sess["data"]["end_reason"], "access_removed", "{sess}");

    // 4. Admin alice's session on d1 stays alive when teams change.
    let (s, _) = common::api(
        &stack.env,
        "PUT",
        &format!("/api/v2/devices/{d1}/teams"),
        &alice,
        Some(json!({"type": "team_access", "data": {"team_ids": ["design"]}})),
    )
    .await;
    assert_eq!(s, 200);
    let sid_alice = start_session(&stack.env, &alice, &d1).await;
    let cmd_alice = spawn_command(&stack.env.base, &alice, &sid_alice, 60_000);
    dev1.wait_for_commands(3).await;
    let (s, _) = common::api(
        &stack.env,
        "PUT",
        &format!("/api/v2/devices/{d1}/teams"),
        &alice,
        Some(json!({"type": "team_access", "data": {"team_ids": []}})),
    )
    .await;
    assert_eq!(s, 200);
    tokio::time::sleep(Duration::from_millis(300)).await;
    dev1.release_all();
    let (sa, ba) = tokio::time::timeout(Duration::from_secs(4), cmd_alice)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sa, 200, "admin session must stay alive: {ba}");
}

#[tokio::test]
async fn leaving_organization_or_team_ends_running_command_and_uses_one_org_call() {
    let stack = start_stack(Tuning::default()).await;
    let (alice, alice_u) = stack.mint("c:alice", 1800);
    let (bob, bob_u) = stack.mint("c:bob", 1800);
    let (carol, carol_u) = stack.mint("c:carol", 1800);
    stack.set_org(&alice, &alice_u, true, true, &[]);
    stack.set_org(&bob, &bob_u, true, false, &["design"]);
    stack.set_org(&carol, &carol_u, true, false, &["design"]);

    let (d1, cred1) = stack.pair_org_device(&alice, "Org box 1", &["design"]).await;
    let (d2, cred2) = stack.pair_org_device(&alice, "Org box 2", &["design"]).await;
    let dev1 = HoldDevice::connect(&stack.env, &cred1).await;
    let dev2 = HoldDevice::connect(&stack.env, &cred2).await;

    // A quick command on an org device asks Organizations once, not twice.
    let sid1 = start_session(&stack.env, &bob, &d1).await;
    dev1.hold_commands.store(false, std::sync::atomic::Ordering::SeqCst);
    let before_calls = stack.orgs_stub.lock().unwrap().calls;
    let (s, v) = common::api(
        &stack.env,
        "POST",
        &format!("/api/v2/sessions/{sid1}/commands"),
        &bob,
        Some(json!({"type": "command", "data": {"command": "snapshot", "args": []}})),
    )
    .await;
    assert_eq!(s, 200, "{v}");
    let after_calls = stack.orgs_stub.lock().unwrap().calls;
    assert_eq!(
        after_calls - before_calls,
        1,
        "one org command should ask Organizations once"
    );

    // Now hold a 60 s command for bob on d1, and carol on d2; remove bob from team `design`.
    dev1.hold_commands.store(true, std::sync::atomic::Ordering::SeqCst);
    let sid2 = start_session(&stack.env, &carol, &d2).await;
    let cmd_bob = spawn_command(&stack.env.base, &bob, &sid1, 60_000);
    let cmd_carol = spawn_command(&stack.env.base, &carol, &sid2, 60_000);
    dev1.wait_for_commands(2).await;
    dev2.wait_for_commands(1).await;

    stack.set_org(&bob, &bob_u, true, false, &[]);

    let (sb, bb) = tokio::time::timeout(Duration::from_secs(18), cmd_bob)
        .await
        .expect("leaving team must end running command within 15 s")
        .unwrap();
    assert_eq!(sb, 409, "{bb}");
    assert_eq!(bb["data"]["code"], "session_ended", "{bb}");
    assert_eq!(bb["data"]["details"]["end_reason"], "access_removed", "{bb}");
    assert_eq!(bb["data"]["details"]["may_have_run"], true, "{bb}");
    dev1.wait_for_frame("cancel").await;

    // carol's command on d2 is unaffected.
    dev2.release_all();
    let (sc, bc) = tokio::time::timeout(Duration::from_secs(4), cmd_carol)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sc, 200, "carol must stay unaffected: {bc}");

    // Also test leaving the organization completely.
    stack.set_org(&bob, &bob_u, true, false, &["design"]);
    let sid_bob2 = start_session(&stack.env, &bob, &d1).await;
    let cmd_bob2 = spawn_command(&stack.env.base, &bob, &sid_bob2, 60_000);
    dev1.wait_for_commands(3).await;
    stack.set_org(&bob, &bob_u, false, false, &[]);
    let (sb2, bb2) = tokio::time::timeout(Duration::from_secs(18), cmd_bob2)
        .await
        .expect("leaving org must end running command within 15 s")
        .unwrap();
    assert_eq!(sb2, 409, "{bb2}");
    assert_eq!(bb2["data"]["code"], "session_ended", "{bb2}");
    assert_eq!(bb2["data"]["details"]["end_reason"], "access_removed", "{bb2}");
}

#[tokio::test]
async fn unavailable_upstream_cancels_running_command_on_safe_side() {
    let stack = start_stack(Tuning::default()).await;
    let (alice, alice_u) = stack.mint("c:alice", 1800);
    let (bob, bob_u) = stack.mint("c:bob", 1800);
    stack.set_org(&alice, &alice_u, true, true, &[]);
    stack.set_org(&bob, &bob_u, true, false, &["design"]);

    let (d1, cred1) = stack.pair_org_device(&alice, "Org box 1", &["design"]).await;
    let dev1 = HoldDevice::connect(&stack.env, &cred1).await;
    let sid1 = start_session(&stack.env, &bob, &d1).await;
    let cmd = spawn_command(&stack.env.base, &bob, &sid1, 60_000);
    dev1.wait_for_commands(1).await;

    // Organizations stops answering.
    stack.orgs_stub.lock().unwrap().fail = Some(StatusCode::SERVICE_UNAVAILABLE);

    let (status, body) = tokio::time::timeout(Duration::from_secs(18), cmd)
        .await
        .expect("unavailable Organizations must cancel running command on the safe side")
        .unwrap();
    assert_eq!(status, 503, "{body}");
    assert_eq!(body["data"]["code"], "service_unavailable", "{body}");
    assert_eq!(body["data"]["details"]["may_have_run"], true, "{body}");
    dev1.wait_for_frame("cancel").await;
}

#[tokio::test]
async fn an_answer_that_never_comes_cancels_the_command_in_time() {
    let stack = start_stack(Tuning::default()).await;
    let (alice, alice_u) = stack.mint("c:alice", 1800);
    let (bob, bob_u) = stack.mint("c:bob", 1800);
    stack.set_org(&alice, &alice_u, true, true, &[]);
    stack.set_org(&bob, &bob_u, true, false, &["design"]);
    let (d1, cred1) = stack.pair_org_device(&alice, "Org box 1", &["design"]).await;
    let dev1 = HoldDevice::connect(&stack.env, &cred1).await;
    let sid = start_session(&stack.env, &bob, &d1).await;
    let began = Instant::now();
    let cmd = spawn_command(&stack.env.base, &bob, &sid, 60_000);
    dev1.wait_for_commands(1).await;
    // Organizations accepts the question and says nothing.
    stack.orgs_stub.lock().unwrap().hang = true;

    let (status, body) = tokio::time::timeout(Duration::from_secs(20), cmd)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status, 503, "{body}");
    assert!(began.elapsed() < Duration::from_secs(17), "took {:?}", began.elapsed());
    dev1.wait_for_frame("cancel").await;
}

#[tokio::test]
async fn a_late_sign_out_event_spares_sessions_started_since() {
    let stack = start_stack(Tuning::default()).await;
    let (alice, alice_u) = stack.mint("c:alice", 1800);
    let (bob, bob_u) = stack.mint("c:bob", 1800);
    stack.set_org(&alice, &alice_u, true, true, &[]);
    stack.set_org(&bob, &bob_u, true, false, &["design"]);
    let (d1, cred1) = stack.pair_org_device(&alice, "Org box 1", &["design"]).await;
    let (d2, cred2) = stack.pair_org_device(&alice, "Org box 2", &["design"]).await;
    let _dev1 = HoldDevice::connect(&stack.env, &cred1).await;
    let _dev2 = HoldDevice::connect(&stack.env, &cred2).await;
    let before = start_session(&stack.env, &bob, &d1).await;
    let after = start_session(&stack.env, &bob, &d2).await;
    sqlx::query("UPDATE extend.sessions SET started_at = now() - interval '1 hour' WHERE session_id = $1")
        .bind(&before)
        .execute(&stack.env.pool)
        .await
        .unwrap();

    let at = time::OffsetDateTime::now_utc() - time::Duration::minutes(30);
    extend_service::lifecycle::access_ended(&stack.env.state, &World::production(), &bob_u, at)
        .await
        .unwrap();

    let state_of = |sid: String| {
        let pool = stack.env.pool.clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT state FROM extend.sessions WHERE session_id = $1")
                .bind(sid)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(state_of(before).await, "ended");
    assert_eq!(state_of(after).await, "active");
}

#[tokio::test]
async fn carbon_sign_out_and_account_deletion_end_running_command_on_organization_device() {
    let stack = start_stack(Tuning::default()).await;
    let (alice, alice_u) = stack.mint("c:alice", 1800);
    let (bob, bob_u) = stack.mint("c:bob", 1800);
    let (carol, carol_u) = stack.mint("c:carol", 1800);
    let (chef, chef_u) = stack.mint("si:chef", 1800);
    stack.set_org(&alice, &alice_u, true, true, &[]);
    stack.set_org(&bob, &bob_u, true, false, &["design"]);
    stack.set_org(&carol, &carol_u, true, false, &["design"]);
    stack.set_org(&chef, &chef_u, true, false, &["design"]);

    let (d1, cred1) = stack.pair_org_device(&alice, "Org box 1", &["design"]).await;
    let (d2, cred2) = stack.pair_org_device(&alice, "Org box 2", &["design"]).await;
    let dev1 = HoldDevice::connect(&stack.env, &cred1).await;
    let dev2 = HoldDevice::connect(&stack.env, &cred2).await;

    // A. Carbon calls POST /api/v2/auth/logout while running a command on an org device.
    let sid_bob = start_session(&stack.env, &bob, &d1).await;
    let sid_carol = start_session(&stack.env, &carol, &d2).await;
    let cmd_bob = spawn_command(&stack.env.base, &bob, &sid_bob, 60_000);
    let cmd_carol = spawn_command(&stack.env.base, &carol, &sid_carol, 60_000);
    dev1.wait_for_commands(1).await;
    dev2.wait_for_commands(1).await;

    let (ls, lv) = common::api(&stack.env, "POST", "/api/v2/auth/logout", &bob, None).await;
    assert_eq!(ls, 204, "{lv}");

    let (sb, bb) = tokio::time::timeout(Duration::from_secs(4), cmd_bob)
        .await
        .expect("Carbon logout must end their own org device command at once")
        .unwrap();
    assert_eq!(sb, 409, "{bb}");
    assert_eq!(bb["data"]["code"], "session_ended", "{bb}");
    dev1.wait_for_frame("cancel").await;

    // carol's command on d2 is NOT ended.
    dev2.release_all();
    let (sc, bc) = tokio::time::timeout(Duration::from_secs(4), cmd_carol)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sc, 200, "carol's command must not be ended: {bc}");

    // B. Carbon signs out via Accounts event (membership.signed_out).
    stack.accounts_stub.lock().unwrap().inactive.remove(&bob_u);
    let (bob2, _) = stack.mint("c:bob", 1800);
    stack.set_org(&bob2, &bob_u, true, false, &["design"]);
    let sid_bob2 = start_session(&stack.env, &bob2, &d1).await;
    let cmd_bob2 = spawn_command(&stack.env.base, &bob2, &sid_bob2, 60_000);
    let cmd_carol2 = spawn_command(&stack.env.base, &carol, &sid_carol, 60_000);
    dev1.wait_for_commands(2).await;
    dev2.wait_for_commands(2).await;

    assert_eq!(
        common::deliver(
            &stack.env,
            "membership.signed_out",
            json!({"uuid": bob_u, "reason": "user_sign_out"}),
        )
        .await,
        204
    );
    let (sb2, bb2) = tokio::time::timeout(Duration::from_secs(4), cmd_bob2)
        .await
        .expect("Carbon membership.signed_out must end their org command at once")
        .unwrap();
    assert_eq!(sb2, 409, "{bb2}");
    assert_eq!(bb2["data"]["code"], "session_ended", "{bb2}");

    dev2.release_all();
    let (sc2, bc2) = tokio::time::timeout(Duration::from_secs(4), cmd_carol2)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sc2, 200, "{bc2}");

    // C. Carbon account deleted (account.deleted).
    let (dave, dave_u) = stack.mint("c:dave", 1800);
    stack.set_org(&dave, &dave_u, true, false, &["design"]);
    let sid_dave = start_session(&stack.env, &dave, &d1).await;
    let cmd_dave = spawn_command(&stack.env.base, &dave, &sid_dave, 60_000);
    let cmd_carol3 = spawn_command(&stack.env.base, &carol, &sid_carol, 60_000);
    dev1.wait_for_commands(3).await;
    dev2.wait_for_commands(3).await;

    assert_eq!(
        common::deliver(&stack.env, "account.deleted", json!({"uuid": dave_u})).await,
        204
    );
    let (sd, bd) = tokio::time::timeout(Duration::from_secs(4), cmd_dave)
        .await
        .expect("Carbon account.deleted must end their org command at once")
        .unwrap();
    assert_eq!(sd, 409, "{bd}");
    assert_eq!(bd["data"]["code"], "session_ended", "{bd}");

    dev2.release_all();
    let (sc3, bc3) = tokio::time::timeout(Duration::from_secs(4), cmd_carol3)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sc3, 200, "{bc3}");

    // D. Silicon account deleted (account.deleted).
    let sid_chef = start_session(&stack.env, &chef, &d1).await;
    let cmd_chef = spawn_command(&stack.env.base, &chef, &sid_chef, 60_000);
    dev1.wait_for_commands(4).await;
    assert_eq!(
        common::deliver(&stack.env, "account.deleted", json!({"uuid": chef_u})).await,
        204
    );
    let (sf, bf) = tokio::time::timeout(Duration::from_secs(4), cmd_chef)
        .await
        .expect("Silicon account.deleted must end its org command at once")
        .unwrap();
    assert_eq!(sf, 409, "{bf}");
    assert_eq!(bf["data"]["code"], "session_ended", "{bf}");
}

#[tokio::test]
async fn silicon_custodian_change_ends_running_command_on_organization_device() {
    let stack = start_stack(Tuning::default()).await;
    let (alice, alice_u) = stack.mint("c:alice", 1800);
    let (carol, carol_u) = stack.mint("c:carol", 1800);
    let (dave, dave_u) = stack.mint("c:dave", 1800);
    let (chef, chef_u) = stack.mint("si:chef", 1800);
    stack.set_org(&alice, &alice_u, true, true, &[]);
    stack.set_org(&carol, &carol_u, true, false, &["design"]);
    stack.set_org(&dave, &dave_u, true, false, &[]);
    stack.set_org(&chef, &chef_u, true, false, &["design"]);

    let (d1, cred1) = stack.pair_org_device(&alice, "Org box 1", &["design"]).await;
    let (d2, cred2) = stack.pair_org_device(&alice, "Org box 2", &["design"]).await;
    let dev1 = HoldDevice::connect(&stack.env, &cred1).await;
    let dev2 = HoldDevice::connect(&stack.env, &cred2).await;

    // A. Silicon loses its custodian completely (to: null) -> ends running org command immediately.
    let sid_chef = start_session(&stack.env, &chef, &d1).await;
    let sid_carol = start_session(&stack.env, &carol, &d2).await;
    let cmd_chef = spawn_command(&stack.env.base, &chef, &sid_chef, 60_000);
    let cmd_carol = spawn_command(&stack.env.base, &carol, &sid_carol, 60_000);
    dev1.wait_for_commands(1).await;
    dev2.wait_for_commands(1).await;

    assert_eq!(
        common::deliver(
            &stack.env,
            "silicon.custodian_changed",
            json!({"uuid": chef_u, "from": {"uuid": alice_u, "id": "c:alice"}, "to": null}),
        )
        .await,
        204
    );
    let (sf, bf) = tokio::time::timeout(Duration::from_secs(4), cmd_chef)
        .await
        .expect("losing custodian must end Silicon's org command at once")
        .unwrap();
    assert_eq!(sf, 409, "{bf}");
    assert_eq!(bf["data"]["code"], "session_ended", "{bf}");
    dev1.wait_for_frame("cancel").await;

    dev2.release_all();
    let (sc, bc) = tokio::time::timeout(Duration::from_secs(4), cmd_carol)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sc, 200, "{bc}");

    // B. Custodian changes to dave AND Organizations drops chef -> ends immediately via recheck event (well before 10s).
    let sid_chef2 = start_session(&stack.env, &chef, &d1).await;
    let cmd_chef2 = spawn_command(&stack.env.base, &chef, &sid_chef2, 60_000);
    dev1.wait_for_commands(2).await;
    stack.set_org(&chef, &chef_u, true, false, &[]);
    assert_eq!(
        common::deliver(
            &stack.env,
            "silicon.custodian_changed",
            json!({
                "uuid": chef_u,
                "from": {"uuid": alice_u, "id": "c:alice"},
                "to": {"uuid": dave_u, "id": "c:dave"},
            }),
        )
        .await,
        204
    );
    let (sf2, bf2) = tokio::time::timeout(Duration::from_secs(4), cmd_chef2)
        .await
        .expect("custodian change with lost org access must trigger immediate recheck")
        .unwrap();
    assert_eq!(sf2, 409, "{bf2}");
    assert_eq!(bf2["data"]["code"], "session_ended", "{bf2}");
    assert_eq!(bf2["data"]["details"]["end_reason"], "access_removed", "{bf2}");

    // C. Custodian changes AND Organizations keeps chef -> command completes normally.
    stack.set_org(&chef, &chef_u, true, false, &["design"]);
    let sid_chef3 = start_session(&stack.env, &chef, &d1).await;
    let cmd_chef3 = spawn_command(&stack.env.base, &chef, &sid_chef3, 60_000);
    dev1.wait_for_commands(3).await;
    assert_eq!(
        common::deliver(
            &stack.env,
            "silicon.custodian_changed",
            json!({
                "uuid": chef_u,
                "from": {"uuid": dave_u, "id": "c:dave"},
                "to": {"uuid": alice_u, "id": "c:alice"},
            }),
        )
        .await,
        204
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    dev1.release_all();
    let (sf3, bf3) = tokio::time::timeout(Duration::from_secs(4), cmd_chef3)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        sf3, 200,
        "custodian change with retained org access must keep running: {bf3}"
    );
}

#[tokio::test]
async fn sign_out_while_event_receiver_was_away_arrives_after_reconnect() {
    let stack = start_stack(Tuning::default()).await;
    let (alice, alice_u) = stack.mint("c:alice", 1800);
    let (bob, bob_u) = stack.mint("c:bob", 1800);
    let (carol, carol_u) = stack.mint("c:carol", 1800);
    stack.set_org(&alice, &alice_u, true, true, &[]);
    stack.set_org(&bob, &bob_u, true, false, &["design"]);
    stack.set_org(&carol, &carol_u, true, false, &["design"]);

    // Wait until copy 1's EventReceiver has connected to account_events and acknowledged its start.
    common::eventually("account_events receiver connected", || async {
        let st = stack.accounts_stub.lock().unwrap();
        st.connected
            .iter()
            .any(|((feed, _), count)| feed == "account_events" && *count > 0)
            && st.acked.keys().any(|(feed, _)| feed == "account_events")
    })
    .await;

    let (d1, cred1) = stack.pair_org_device(&alice, "Org box 1", &["design"]).await;
    let (d2, cred2) = stack.pair_org_device(&alice, "Org box 2", &["design"]).await;
    let dev1 = HoldDevice::connect(&stack.env, &cred1).await;
    let dev2 = HoldDevice::connect(&stack.env, &cred2).await;
    let sid_bob = start_session(&stack.env, &bob, &d1).await;
    let sid_carol = start_session(&stack.env, &carol, &d2).await;
    drop(dev1);
    drop(dev2);

    // Stop copy 1 completely so no event receiver is connected.
    stack.env.state.hub.begin_stop();
    common::eventually("account_events receiver disconnected", || async {
        let st = stack.accounts_stub.lock().unwrap();
        st.connected
            .iter()
            .filter(|((feed, _), _)| feed == "account_events")
            .all(|(_, count)| *count == 0)
    })
    .await;

    // While the receiver is away, bob signs out in Accounts.
    {
        let mut st = stack.accounts_stub.lock().unwrap();
        st.inactive.insert(bob_u.clone());
        st.emit_account_event(
            "membership.signed_out",
            json!({"uuid": bob_u, "reason": "user_sign_out"}),
        );
    }

    // Start copy 2 against the same database and Accounts stub.
    let copy2 = start_copy(
        &stack.db_url,
        std::env::temp_dir().join(format!("extend_copy2_{}", Uuid::new_v4().simple())),
        &stack.accounts_url,
        &stack.orgs_url,
        Tuning::default(),
    )
    .await;

    // The missed sign-out arrives after reconnect and ends bob's session, leaving carol's active.
    common::eventually("bob's session ended by replayed sign-out", || async {
        let (_, sess) = common::api(&copy2, "GET", &format!("/api/v2/sessions/{sid_bob}"), &alice, None).await;
        sess["data"]["state"] == "ended"
    })
    .await;

    let (_, bob_sess) = common::api(&copy2, "GET", &format!("/api/v2/sessions/{sid_bob}"), &alice, None).await;
    assert_eq!(bob_sess["data"]["state"], "ended", "{bob_sess}");
    let (_, carol_sess) = common::api(&copy2, "GET", &format!("/api/v2/sessions/{sid_carol}"), &alice, None).await;
    assert_eq!(
        carol_sess["data"]["state"], "active",
        "carol's session must stay active: {carol_sess}"
    );

    copy2.state.hub.begin_stop();
}

#[tokio::test]
async fn token_checker_reuses_read_checks_and_asks_live_on_writes() {
    let stack = start_stack(Tuning::default()).await;
    let (alice, alice_u) = stack.mint("c:alice", 1800);
    let (carol, carol_u) = stack.mint("c:carol", 1800);
    stack.set_org(&alice, &alice_u, true, true, &[]);
    stack.set_org(&carol, &carol_u, true, false, &[]);

    // First read checks Accounts and connects the sign_outs stream.
    let (s, v) = common::api(&stack.env, "GET", "/api/v2/devices", &alice, None).await;
    assert_eq!(s, 200, "{v}");
    common::eventually("sign_outs receiver connected", || async {
        let st = stack.accounts_stub.lock().unwrap();
        st.connected
            .iter()
            .any(|((feed, _), count)| feed == "sign_outs" && *count > 0)
    })
    .await;
    let after_first = stack.accounts_stub.lock().unwrap().introspect_calls;
    assert_eq!(after_first, 1);

    // 20 repeated reads reuse the remembered check: 0 extra questions to Accounts.
    for _ in 0..20 {
        let (s, v) = common::api(&stack.env, "GET", "/api/v2/devices", &alice, None).await;
        assert_eq!(s, 200, "{v}");
    }
    let after_reads = stack.accounts_stub.lock().unwrap().introspect_calls;
    assert_eq!(
        after_reads, 1,
        "20 GET requests should reuse the check (got {after_reads} introspect calls)"
    );

    // carol also caches her token.
    let (s, _) = common::api(&stack.env, "GET", "/api/v2/devices", &carol, None).await;
    assert_eq!(s, 200);
    let after_carol = stack.accounts_stub.lock().unwrap().introspect_calls;
    assert_eq!(after_carol, 2);

    // A write asks Accounts live.
    let (s, v) = common::api(&stack.env, "PUT", "/api/v2/ting-registration", &alice, None).await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(stack.accounts_stub.lock().unwrap().introspect_calls, 3);

    // When sign_outs announces alice signed out, her cached read stops working at once.
    {
        let mut st = stack.accounts_stub.lock().unwrap();
        st.inactive.insert(alice_u.clone());
        st.emit_sign_out(&alice_u);
    }
    common::eventually("alice read refused after sign_outs event", || async {
        common::api(&stack.env, "GET", "/api/v2/devices", &alice, None).await.0 == 401
    })
    .await;

    // carol's read still works with no extra introspect call.
    let before_carol2 = stack.accounts_stub.lock().unwrap().introspect_calls;
    let (s, _) = common::api(&stack.env, "GET", "/api/v2/devices", &carol, None).await;
    assert_eq!(s, 200);
    assert_eq!(stack.accounts_stub.lock().unwrap().introspect_calls, before_carol2);
}

#[tokio::test]
async fn short_lived_token_refused_before_org_command_start() {
    let stack = start_stack(Tuning::default()).await;
    let (alice, alice_u) = stack.mint("c:alice", 1800);
    let (bob_long, bob_u) = stack.mint("c:bob", 1800);
    let (bob_short, _) = stack.mint("c:bob", 20);
    stack.set_org(&alice, &alice_u, true, true, &[]);
    stack.set_org(&bob_long, &bob_u, true, false, &["design"]);
    stack.set_org(&bob_short, &bob_u, true, false, &["design"]);

    let (d1, cred1) = stack.pair_org_device(&alice, "Org box 1", &["design"]).await;
    let dev1 = HoldDevice::connect(&stack.env, &cred1).await;
    dev1.hold_commands.store(false, std::sync::atomic::Ordering::SeqCst);
    let sid = start_session(&stack.env, &bob_long, &d1).await;

    // A token with 20 s left is refused before a 60 s command runs on an org device.
    let (s, e) = common::api(
        &stack.env,
        "POST",
        &format!("/api/v2/sessions/{sid}/commands"),
        &bob_short,
        Some(json!({"type": "command", "data": {"command": "snapshot", "args": [], "timeout_ms": 60_000}})),
    )
    .await;
    assert_eq!((s, e["data"]["code"].as_str()), (401, Some("token_expired")), "{e}");
    assert_eq!(dev1.count("command"), 0, "device must never receive the command");

    // A fresh token succeeds.
    let (s, v) = common::api(
        &stack.env,
        "POST",
        &format!("/api/v2/sessions/{sid}/commands"),
        &bob_long,
        Some(json!({"type": "command", "data": {"command": "snapshot", "args": [], "timeout_ms": 60_000}})),
    )
    .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(dev1.count("command"), 1);
}

struct AlwaysFailFiles;

#[async_trait::async_trait]
impl FileStore for AlwaysFailFiles {
    async fn store(
        &self,
        _silicon: &extend_service::accounts::Principal,
        _file: NewFile<'_>,
    ) -> extend_service::error::AppResult<Stored> {
        unimplemented!()
    }
    async fn destroy(&self, _creator: &str, file_id: Uuid) -> extend_service::error::AppResult<()> {
        Err(extend_service::error::AppError::new(
            extend_protocol::ErrorCode::ServiceUnavailable,
            format!("Extend holds no Briefcase proof for file {file_id}."),
        )
        .hint("Delete it in Briefcase or wait for the Silicon to sign in again."))
    }
    async fn open(
        &self,
        _reader: &extend_service::accounts::Principal,
        _file_id: Uuid,
    ) -> extend_service::error::AppResult<Opened> {
        unimplemented!()
    }
}

#[tokio::test]
async fn self_destruct_backs_off_daily_and_notifies_carbon_in_activity() {
    let world = World::production();
    let file_id = Uuid::now_v7();
    let mut backoff = Backoff::default();
    let mut max_wait = Duration::ZERO;
    for _ in 0..15 {
        let (_, wait) = backoff.failed(&world, file_id);
        max_wait = max_wait.max(wait);
    }
    assert_eq!(
        max_wait,
        Duration::from_secs(86_400),
        "failed file deletions should back off to daily (86400 s), got {max_wait:?}"
    );

    let (url, data) = common::database("file_backoff").await;
    let state = extend_service::migrate_and_build(common::config(
        url,
        "127.0.0.1:9".parse().unwrap(),
        data,
        Tuning::default(),
    ))
    .await
    .unwrap();
    let mut inner = Arc::try_unwrap(state).ok().expect("unique state");
    inner.files = Arc::new(AlwaysFailFiles) as DynFiles;
    let state = Arc::new(inner);
    common::seed_accounts(&state);
    sqlx::query(
        "INSERT INTO extend.devices (device_id, team, owner_id, name, os, credential_digest, state)
         VALUES ('0a1b2c3d', '', $1, 'Pixel', 'android', 'd1', 'ready')",
    )
    .bind(common::uuid("c:alice"))
    .execute(&state.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO extend.files (file_id, device_id, created_by, name, kind, content_type, size_bytes, url, self_destruct_at)
         VALUES ($1, '0a1b2c3d', $2, 'shot.png', 'screenshot', 'image/png', 4, 'http://files.test/x', now() - interval '1 minute')",
    )
    .bind(file_id)
    .bind(common::uuid("si:chef"))
    .execute(&state.pool)
    .await
    .unwrap();
    let mut immediate = Backoff::new(Duration::ZERO, Duration::ZERO);
    assert_eq!(
        scheduler::self_destruct(&state, &world, &mut immediate).await.unwrap(),
        0
    );
    // Repeated failure must not spam duplicate rows.
    assert_eq!(
        scheduler::self_destruct(&state, &world, &mut immediate).await.unwrap(),
        0
    );
    let rows: Vec<(String, Value)> = sqlx::query_as(
        "SELECT action, details FROM extend.activity WHERE device_id = '0a1b2c3d' AND action = 'file_delete_pending'",
    )
    .fetch_all(&state.pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 1, "Carbon should be told once in device activity: {rows:?}");
    assert_eq!(rows[0].1["file_id"], file_id.to_string());
}

#[tokio::test]
async fn waiting_for_turn_counts_toward_recheck_window() {
    let stack = start_stack(Tuning::default()).await;
    let (alice, alice_u) = stack.mint("c:alice", 1800);
    let (bob, bob_u) = stack.mint("c:bob", 1800);
    stack.set_org(&alice, &alice_u, true, true, &[]);
    stack.set_org(&bob, &bob_u, true, false, &["design"]);

    let (d1, cred1) = stack.pair_org_device(&alice, "Org box 1", &["design"]).await;
    let dev1 = HoldDevice::connect(&stack.env, &cred1).await;
    let sid = start_session(&stack.env, &bob, &d1).await;

    // Command 1 holds the session's turn; command 2 waits behind it.
    let cmd1 = spawn_command(&stack.env.base, &bob, &sid, 60_000);
    dev1.wait_for_commands(1).await;
    let cmd2 = spawn_command(&stack.env.base, &bob, &sid, 60_000);
    tokio::time::sleep(Duration::from_millis(300)).await;
    tokio::time::sleep(Duration::from_secs(11)).await;
    stack.set_org(&bob, &bob_u, true, false, &[]);
    // Command 2 was let in 11 s ago: access is asked again before the device hears of it.
    dev1.release_all();
    let _ = tokio::time::timeout(Duration::from_secs(10), cmd1).await;
    let (s2, b2) = tokio::time::timeout(Duration::from_secs(10), cmd2)
        .await
        .expect("cmd2 must finish")
        .unwrap();
    assert_ne!(
        s2, 200,
        "cmd2 must not succeed after access was lost while waiting for turn: {b2}"
    );
    assert_eq!(dev1.count("command"), 1, "cmd2 must never be sent to the device");
}
