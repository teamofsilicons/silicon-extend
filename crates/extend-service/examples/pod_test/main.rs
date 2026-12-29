//! The other half of `deploy/pods/run.sh`: stand-ins for the services Extend calls, and a client
//! and a device that check the finished image. `TEST` says which test runs: `calls` (every call of
//! the API), `restart` (nothing is lost), `upgrade` (from 4.2.0, and back), `practice` (made-up secrets
//! reach nothing real) or `two-copies`.
//!
//! Copies answer at `COPY1` and `COPY2`, the same one when only one runs. To have a copy stopped,
//! killed or started, it writes a line like `term 1` to `$CTL/ask`, which the script does and removes.

mod calls;
mod keeps;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, ensure};
use axum::body::Body;
use axum::extract::{Form, Path, State};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use extend_service::accounts::api::AccountsApi as _;
use extend_service::accounts::local::LocalAccounts;
use futures::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use uuid::Uuid;

const ISSUER: &str = "https://accounts.example.org";
const APP_SECRET: &str = "sa_app_two_copies";
/// Files above this are zeros, and hashed by nobody here: this program is built without optimizing.
const LARGE: u64 = 64 << 20;
/// More than the memory a copy may use.
const HUGE: u64 = 300 << 20;
const HUGE_SHA256: &str = "17a88af83717f68b8bd97873ffcf022c8aed703416fe9b08e0fa9e3287692bf0";
const POSTMARK_TOKEN: &str = "pm_two_copies";
const WEBHOOK_SECRET: &str = "whsec_two_copies_0123456789";

// ───────────────────────────── Stand-ins ─────────────────────────────

#[derive(Default)]
struct Counted {
    issued: AtomicUsize,
    refreshed: AtomicUsize,
    /// Files Briefcase was told to delete, by the operation's id: the same id again is the same deletion.
    trashed: Mutex<HashMap<String, usize>>,
    tings: AtomicUsize,
    mails: AtomicUsize,
    /// Calls with another secret than Extend's.
    refused: AtomicUsize,
}

struct StandIns {
    accounts: LocalAccounts,
    counted: Counted,
    /// Reserved uploads: name, size, sha256 as announced; and what arrived.
    files: Mutex<HashMap<Uuid, (String, u64, String, bool)>>,
    /// Silicon Contacts: what was saved, by the account's uuid.
    contacts: Mutex<std::collections::BTreeMap<String, Value>>,
    /// Postmark takes no mail at the moment.
    mail_down: AtomicBool,
    /// Briefcase takes its time to delete a file.
    slow: AtomicBool,
}

fn stamp(t: time::OffsetDateTime) -> String {
    t.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn account(a: &extend_service::accounts::local::LocalAccount) -> Value {
    let custodian = a.custodian.as_ref().map(|uuid| json!({"uuid": uuid}));
    json!({"uuid": a.uuid, "id": a.id, "kind": if a.id.starts_with("si:") { "silicon" } else { "carbon" },
           "display_name": a.id, "pfp_url": "", "status": "active", "custodian": custodian})
}

type Stand = State<Arc<StandIns>>;

fn stand_ins(s: Arc<StandIns>) -> Router {
    let with_secret = Router::new()
        .route(
            "/v1/oauth/introspect",
            post(|State(s): Stand, Form(f): Form<HashMap<String, String>>| async move {
                let i = s.accounts.introspect(f.get("token").map_or("", String::as_str)).await;
                match i {
                    Ok(i) => Json(
                        json!({"active": i.active, "sub": i.sub, "client_id": "extend", "token_type": "access_token"}),
                    ),
                    Err(_) => Json(json!({"active": false})),
                }
            }),
        )
        .route(
            "/v1/accounts/{uuid}",
            get(|State(s): Stand, Path(uuid): Path<String>| async move { found(s.accounts.account(&uuid)) }),
        )
        .route(
            "/v1/accounts/by-id/{id}",
            get(|State(s): Stand, Path(id): Path<String>| async move {
                found(s.accounts.account(&LocalAccounts::uuid_for(&id)))
            }),
        )
        .route(
            "/v1/apps/extend/users",
            get(|| async { Json(json!({"items": [], "next_cursor": null})) }),
        )
        .route("/v1/oauth/revoke", post(|| async { Json(json!({})) }))
        .route("/v1/proofs/revoke", post(|| async { Json(json!({})) }))
        .route("/v1/proofs/user-verification", post(issue))
        .route("/v1/proofs/app-verification", post(issue))
        .route("/v1/proofs/refresh", post(refresh))
        .layer(axum::middleware::from_fn_with_state(s.clone(), with_app_secret));
    Router::new()
        .merge(with_secret)
        .route(
            "/.well-known/openid-configuration",
            get(|| async {
                Json(json!({"issuer": ISSUER, "authorization_endpoint": format!("{ISSUER}/authorize"),
                    "token_endpoint": format!("{ISSUER}/v1/oauth/token"), "jwks_uri": format!("{ISSUER}/.well-known/jwks.json")}))
            }),
        )
        .route(
            "/.well-known/jwks.json",
            get(|State(s): Stand| async move { Json(serde_json::to_value(s.accounts.jwks_value()).unwrap_or_default()) }),
        )
        .route("/email", post(postmark))
        .route("/v1/integrations/extend/me", get(organizations))
        .route("/v1/me", get(|| async { Json(json!({})) }))
        .route("/v1/contacts", get(contacts).post(save_contact))
        .route(
            "/v1/contacts/{uuid}",
            get(|State(s): Stand, Path(uuid): Path<String>| async move {
                match s.contacts.lock().unwrap().get(&uuid) {
                    Some(c) => Json(c.clone()).into_response(),
                    None => axum::http::StatusCode::NOT_FOUND.into_response(),
                }
            }),
        )
        .route("/v1/photos/{id}", get(|| async { &b"\x89PNG\r\n\x1a\nphoto"[..] }))
        .route(
            "/v1/tings",
            post(|State(s): Stand| async move {
                s.counted.tings.fetch_add(1, Ordering::SeqCst);
                Json(json!({"id": "tng_1"}))
            }),
        )
        .route(
            "/api/v1/obo/entries/trash",
            post(|State(s): Stand, Json(b): Json<Value>| async move {
                let operation = b["operation_id"].as_str().unwrap_or("").to_owned();
                *s.counted.trashed.lock().unwrap().entry(operation).or_default() += 1;
                if s.slow.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                }
                Json(json!({"state": "trashed"}))
            }),
        )
        .route(
            "/api/v1/obo/files/read",
            post(|State(s): Stand, Json(b): Json<Value>| async move {
                let id: Uuid = b["entry_id"].as_str().and_then(|i| i.parse().ok()).unwrap_or_default();
                let size = s.files.lock().unwrap().get(&id).map(|f| f.1);
                match size {
                    Some(size) => (
                        [("content-type", "image/png".to_owned()), ("content-length", size.to_string())],
                        Body::from_stream(content(size)),
                    )
                        .into_response(),
                    None => axum::http::StatusCode::NOT_FOUND.into_response(),
                }
            }),
        )
        .route(
            "/api/v1/obo/uploads/reserve",
            post(|State(s): Stand, Json(b): Json<Value>| async move {
                let id = b["operation_id"].as_str().and_then(|i| i.parse().ok()).unwrap_or_default();
                s.files.lock().unwrap().insert(
                    id,
                    (
                        b["name"].as_str().unwrap_or("").into(),
                        b["size"].as_u64().unwrap_or(0),
                        b["sha256"].as_str().unwrap_or("").into(),
                        false,
                    ),
                );
                Json(json!({"state": "reserved", "upload_id": id, "capability": "cap"}))
            }),
        )
        .route(
            "/api/v1/obo/uploads/{id}/content",
            put(|State(s): Stand, Path(id): Path<Uuid>, body: Body| async move {
                let (mut hash, mut size) = (Sha256::new(), 0u64);
                let mut body = body.into_data_stream();
                while let Some(Ok(chunk)) = body.next().await {
                    size += chunk.len() as u64;
                    if size <= LARGE {
                        hash.update(&chunk);
                    }
                }
                let sha = if size > LARGE { HUGE_SHA256.to_owned() } else { extend_protocol::ids::hex_lower(&hash.finalize()) };
                let mut files = s.files.lock().unwrap();
                let ok = files.get_mut(&id).is_some_and(|f| {
                    f.3 = f.1 == size && f.2 == sha;
                    f.3
                });
                Json(json!({"state": if ok { "staged" } else { "failed" }, "upload_id": id}))
            }),
        )
        .route(
            "/api/v1/obo/uploads/commit",
            post(|Json(b): Json<Value>| async move {
                Json(json!({"state": "committed", "published_entry_id": b["upload_id"]}))
            }),
        )
        .route(
            "/api/v1/obo/invitations",
            post(|| async { Json(json!({"invitation_id": "inv_1"})) }),
        )
        .with_state(s)
}

/// Alice manages the organization "studio"; nobody else is in one.
async fn organizations(State(s): Stand, headers: axum::http::HeaderMap) -> Response {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let who = s
        .accounts
        .introspect(token)
        .await
        .ok()
        .filter(|i| i.active)
        .and_then(|i| i.sub);
    let Some(uuid) = who else {
        return axum::http::StatusCode::UNAUTHORIZED.into_response();
    };
    let manages = uuid == LocalAccounts::uuid_for("c:alice");
    let (orgs, targets) = if manages {
        (
            json!([{"org_id": "studio", "name": "Studio", "capabilities": {"owner": true, "admin": true}}]),
            json!([{"org_id": "studio", "id": "studio/design", "type": "team", "name": "Design"}]),
        )
    } else {
        (json!([]), json!([]))
    };
    Json(json!({"account_uuid": uuid, "organizations": orgs, "groups": [], "share_targets": targets})).into_response()
}

/// Postmark sends a mail only for the right token.
async fn postmark(State(s): Stand, headers: axum::http::HeaderMap) -> Response {
    let refuse = |status: u16, code: i64| {
        let status = axum::http::StatusCode::from_u16(status).unwrap_or_default();
        (status, Json(json!({"ErrorCode": code, "Message": "no"}))).into_response()
    };
    if s.mail_down.load(Ordering::SeqCst) {
        return refuse(503, 100);
    }
    if headers
        .get("x-postmark-server-token")
        .is_none_or(|t| t != POSTMARK_TOKEN)
    {
        return refuse(401, 10);
    }
    s.counted.mails.fetch_add(1, Ordering::SeqCst);
    Json(json!({"ErrorCode": 0, "Message": "OK"})).into_response()
}

async fn contacts(State(s): Stand) -> Json<Value> {
    let all: Vec<Value> = s.contacts.lock().unwrap().values().cloned().collect();
    Json(json!({"total": all.len(), "items": all}))
}

async fn save_contact(State(s): Stand, Json(b): Json<Value>) -> Response {
    let uuid = b["id"].as_str().unwrap_or("").to_owned();
    let Some(a) = s.accounts.account(&uuid) else {
        return axum::http::StatusCode::NOT_FOUND.into_response();
    };
    let contact =
        json!({"account": account(&a), "name": b["name"], "trust": b["trust"], "blocked": false, "photo_id": null});
    s.contacts.lock().unwrap().insert(uuid, contact.clone());
    Json(contact).into_response()
}

fn found(a: Option<extend_service::accounts::local::LocalAccount>) -> Response {
    match a {
        Some(a) => Json(account(&a)).into_response(),
        None => (
            axum::http::StatusCode::NOT_FOUND,
            Json(json!({"error": {"code": "not_found", "message": "no account"}})),
        )
            .into_response(),
    }
}

/// Silicon Accounts answers an app only with its own secret.
async fn with_app_secret(State(s): Stand, r: axum::extract::Request, next: axum::middleware::Next) -> Response {
    use base64::Engine as _;
    let want = base64::engine::general_purpose::STANDARD.encode(format!("extend:{APP_SECRET}"));
    if r.headers().get("authorization").and_then(|v| v.to_str().ok()) == Some(&format!("Basic {want}")) {
        return next.run(r).await;
    }
    s.counted.refused.fetch_add(1, Ordering::SeqCst);
    (
        axum::http::StatusCode::UNAUTHORIZED,
        Json(json!({"error": {"code": "invalid_client", "message": "bad credentials"}})),
    )
        .into_response()
}

fn a_proof(n: usize, app: &Value, scopes: &Value) -> Json<Value> {
    let now = time::OffsetDateTime::now_utc();
    let id = Uuid::now_v7();
    Json(
        json!({"proof_id": format!("prf_{n}_{id}"), "kind": "user_verification", "proof_token": format!("sap_{n}_{id}"),
        "expires_at": stamp(now + time::Duration::minutes(10)), "proof_refresh_token": format!("sapr_{n}_{id}"),
        "refresh_expires_at": stamp(now + time::Duration::days(30)), "issuing_app": "extend",
        "receiving_app": app, "user": Value::Null, "scopes": scopes}),
    )
}

async fn issue(State(s): Stand, Json(b): Json<Value>) -> Json<Value> {
    a_proof(
        s.counted.issued.fetch_add(1, Ordering::SeqCst),
        &b["receiving_app"],
        &b["scopes"],
    )
}

async fn refresh(State(s): Stand) -> Json<Value> {
    let n = s.counted.refreshed.fetch_add(1, Ordering::SeqCst);
    a_proof(n, &json!("briefcase"), &json!(["briefcase.entries.trash"]))
}

/// The bytes of a test file: a pattern, or, of a large one, zeros.
fn content(size: u64) -> impl futures::Stream<Item = std::io::Result<Vec<u8>>> {
    const PIECE: u64 = 249 * 256;
    futures::stream::iter((0..size.div_ceil(PIECE)).map(move |i| {
        let n = PIECE.min(size - i * PIECE);
        Ok((0..n).map(|b| if size > LARGE { 0 } else { (b % 249) as u8 }).collect())
    }))
}

// ───────────────────────────── The client ─────────────────────────────

struct Test {
    s: Arc<StandIns>,
    copies: [String; 2],
    http: reqwest::Client,
    /// The database the server uses now: the upgrade moves from one to another.
    db: Mutex<sqlx::PgPool>,
    ctl: std::path::PathBuf,
}

impl Test {
    fn db(&self) -> sqlx::PgPool {
        self.db.lock().unwrap().clone()
    }

    /// From now on the server uses the database that this variable names.
    async fn uses(&self, variable: &str) -> anyhow::Result<()> {
        let pool = sqlx::PgPool::connect(&std::env::var(variable)?).await?;
        let before = std::mem::replace(&mut *self.db.lock().unwrap(), pool);
        before.close().await;
        Ok(())
    }

    fn token(&self, who: &str) -> anyhow::Result<String> {
        let a = self.s.accounts.ensure(who, None).map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(self.s.accounts.mint(&a, 3000))
    }

    async fn api(
        &self,
        copy: usize,
        method: &str,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> anyhow::Result<(u16, Value)> {
        call(
            &self.http,
            &self.copies[copy],
            method,
            path,
            &format!("Bearer {token}"),
            body,
        )
        .await
    }

    /// Asks the script for something and waits until it is done.
    async fn ask(&self, what: &str) -> anyhow::Result<()> {
        let file = self.ctl.join("ask");
        std::fs::write(self.ctl.join("ask.new"), format!("{what}\n"))?;
        std::fs::rename(self.ctl.join("ask.new"), &file)?;
        let at = Instant::now();
        while file.exists() {
            ensure!(at.elapsed() < Duration::from_secs(60), "the script didn't do {what:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok(())
    }

    async fn ready(&self, copy: usize) -> bool {
        // 4.2.0, which the upgrade starts from, knows only the second name.
        for path in ["/readyz", "/ready"] {
            let r = self
                .http
                .get(format!("{}{path}", self.copies[copy]))
                .timeout(Duration::from_secs(2))
                .send()
                .await;
            if r.is_ok_and(|r| r.status().is_success()) {
                return true;
            }
        }
        false
    }

    /// An event from Silicon Accounts about `who`, signed with `secret`; the answer's status.
    async fn webhook(&self, copy: usize, secret: &str, who: &str) -> anyhow::Result<u16> {
        let body = json!({"event_id": Uuid::now_v7(), "type": "membership.access_removed", "occurred_at": stamp(time::OffsetDateTime::now_utc()),
            "app_id": "extend", "data": {"uuid": LocalAccounts::uuid_for(who), "id": who}}).to_string();
        let ts = time::OffsetDateTime::now_utc().unix_timestamp();
        let sent = self
            .http
            .post(format!("{}/webhooks/accounts", self.copies[copy]))
            .header("content-type", "application/json")
            .header("x-accounts-timestamp", ts.to_string())
            .header(
                "x-accounts-signature",
                silicon_accounts_client::sign_webhook(secret, ts, body.as_bytes()),
            )
            .body(body)
            .send()
            .await?;
        Ok(sent.status().as_u16())
    }

    async fn until_ready(&self, copy: usize) -> anyhow::Result<()> {
        let at = Instant::now();
        while !self.ready(copy).await {
            ensure!(
                at.elapsed() < Duration::from_secs(60),
                "copy {} never got ready",
                copy + 1
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(())
    }
}

async fn call(
    http: &reqwest::Client,
    base: &str,
    method: &str,
    path: &str,
    auth: &str,
    body: Option<Value>,
) -> anyhow::Result<(u16, Value)> {
    let mut r = http
        .request(method.parse()?, format!("{base}{path}"))
        .header("authorization", auth);
    if let Some(b) = body {
        r = r.json(&b);
    }
    let r = r.send().await?;
    let status = r.status().as_u16();
    Ok((status, r.json().await.unwrap_or(Value::Null)))
}

/// Which copies a load balancer would send to: it asks `/readyz` once a second.
#[derive(Clone)]
struct Balancer {
    ready: Arc<[AtomicBool; 2]>,
    turn: Arc<AtomicUsize>,
}

impl Balancer {
    fn both() -> Self {
        Self {
            ready: Arc::new([AtomicBool::new(true), AtomicBool::new(true)]),
            turn: Arc::default(),
        }
    }
    fn pick(&self) -> usize {
        // It counts once per pick: with two, another caller can count in between, and this one gets
        // the copy that isn't ready twice.
        let i = self.turn.fetch_add(1, Ordering::Relaxed) % 2;
        if self.ready[i].load(Ordering::Relaxed) {
            i
        } else {
            1 - i
        }
    }
    async fn see(&self, t: &Test) {
        for i in 0..2 {
            self.ready[i].store(t.ready(i).await, Ordering::Relaxed);
        }
    }
}

// ───────────────────────────── The device ─────────────────────────────

/// A computer app: runs commands beside its socket, answers over the current one, and connects
/// again 0–1 s after its connection ended, as the released apps do.
struct Device {
    ran: Mutex<Vec<String>>,
    running: AtomicUsize,
    most: AtomicUsize,
    on: Mutex<Option<usize>>,
    /// Closed with these codes; and frames that must never come.
    closed: Mutex<Vec<u16>>,
    bad: Mutex<Vec<String>>,
    connections: AtomicUsize,
    /// The copy it connects to; `None`: whichever the balancer picks.
    wanted: Mutex<Option<usize>>,
    reconnect: AtomicBool,
    /// Switched off: it stays away once its connection ended.
    away: AtomicBool,
    setup: Mutex<Value>,
    /// The key the server gave it in place of the one it paired with.
    new_key: Mutex<Option<String>>,
}

impl Device {
    fn new(wanted: Option<usize>) -> Arc<Self> {
        Arc::new(Self {
            ran: Mutex::default(),
            running: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
            on: Mutex::default(),
            closed: Mutex::default(),
            bad: Mutex::default(),
            connections: AtomicUsize::new(0),
            wanted: Mutex::new(wanted),
            reconnect: AtomicBool::new(false),
            away: AtomicBool::new(false),
            setup: Mutex::new(json!({"state": "complete", "steps": []})),
            new_key: Mutex::default(),
        })
    }

    /// How it signs in: with `paired`, the key it paired with, or the one that replaced it.
    fn signs_in(&self, paired: &str) -> String {
        let key = self.new_key.lock().unwrap().clone();
        format!("Extend-Device {}", key.as_deref().unwrap_or(paired))
    }

    async fn told_to_reconnect(&self) {
        while !self.reconnect.swap(false, Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn connected(&self) -> anyhow::Result<()> {
        eventually("the device connects", Duration::from_secs(20), async || {
            self.on.lock().unwrap().is_some()
        })
        .await
    }
}

async fn device(d: Arc<Device>, copies: [String; 2], lb: Balancer, credential: String, http: reqwest::Client) {
    let (out, mut outbox) = mpsc::unbounded_channel::<Value>();
    loop {
        while d.away.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let copy = d.wanted.lock().unwrap().unwrap_or_else(|| lb.pick());
        let url = format!("{}/api/v1/device/connect", copies[copy].replacen("http", "ws", 1));
        let mut req = url.into_client_request().expect("a url");
        req.headers_mut()
            .insert("authorization", d.signs_in(&credential).parse().expect("a header"));
        if let Ok((mut ws, _)) = tokio_tungstenite::connect_async(req).await {
            d.connections.fetch_add(1, Ordering::SeqCst);
            let os = extend_protocol::DeviceOs::Macos;
            let hello = json!({"type": "hello", "app_version": "1.2.0", "os": "macos", "os_version": "15", "model": "Test",
                "capabilities": os.full_capabilities(), "missing": [], "setup": *d.setup.lock().unwrap(), "features": ["setup_retry"]});
            let _ = ws.send(Message::Text(hello.to_string().into())).await;
            loop {
                tokio::select! {
                    v = outbox.recv() => {
                        let Some(v) = v else { return };
                        if ws.send(Message::Text(v.to_string().into())).await.is_err() { break }
                    }
                    // It looks all the time: on an idle connection the next message can be 15 s away.
                    () = d.told_to_reconnect() => break,
                    m = ws.next() => {
                        let v: Value = match m {
                            Some(Ok(Message::Text(t))) => serde_json::from_str(&t).unwrap_or_default(),
                            Some(Ok(Message::Close(c))) => {
                                d.closed.lock().unwrap().push(c.map_or(1005, |c| u16::from(c.code)));
                                break;
                            }
                            None | Some(Err(_)) => { d.closed.lock().unwrap().push(1006); break }
                            _ => continue,
                        };
                        match v["type"].as_str().unwrap_or("") {
                            "ping" => {
                                *d.on.lock().unwrap() = Some(copy);
                                let _ = ws.send(Message::Text(json!({"type": "pong", "nonce": v["nonce"]}).to_string().into())).await;
                            }
                            "command" => {
                                let auth = d.signs_in(&credential);
                                tokio::spawn(run(d.clone(), v, copies.clone(), auth, http.clone(), out.clone()));
                            }
                            // Kept first, then confirmed, as the apps do.
                            "credential" => {
                                *d.new_key.lock().unwrap() = v["device_credential"].as_str().map(str::to_owned);
                                let _ = ws.send(Message::Text(json!({"type": "credential_saved"}).to_string().into())).await;
                            }
                            k @ ("superseded" | "unpaired") => d.bad.lock().unwrap().push(k.to_owned()),
                            _ => {}
                        }
                    }
                }
            }
            *d.on.lock().unwrap() = None;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

/// `wait <ms>` takes that long; `screenshot <copy> <bytes>` sends a file to that copy.
async fn run(
    d: Arc<Device>,
    c: Value,
    copies: [String; 2],
    auth: String,
    http: reqwest::Client,
    out: mpsc::UnboundedSender<Value>,
) {
    let now = d.running.fetch_add(1, Ordering::SeqCst) + 1;
    d.most.fetch_max(now, Ordering::SeqCst);
    d.ran.lock().unwrap().push(c["id"].as_str().unwrap_or("").to_owned());
    let number = |i: usize| c["args"][i].as_str().and_then(|a| a.parse::<usize>().ok()).unwrap_or(0);
    let mut files = vec![];
    if c["command"] == "screenshot" {
        let size = number(1) as u64;
        let bytes: Vec<u8> = if size > LARGE {
            vec![0; number(1)]
        } else {
            (0..number(1)).map(|i| (i % 249) as u8).collect()
        };
        let sha = if size > LARGE {
            HUGE_SHA256.to_owned()
        } else {
            extend_protocol::ids::hex_lower(&Sha256::digest(&bytes))
        };
        let upload = c["upload_ids"][0].as_str().unwrap_or("");
        let sent = http
            .put(format!("{}/api/v1/device/artifacts/{upload}", copies[number(0)]))
            .header("authorization", auth)
            .header("x-file-name", "shot.png")
            .header("content-type", "image/png")
            .header("x-content-sha256", sha)
            .body(bytes)
            .send()
            .await;
        match sent {
            Ok(r) if r.status().as_u16() == 201 => files.push(json!({"upload_id": upload, "name": "shot.png",
                "content_type": "image/png", "kind": "screenshot", "size_bytes": number(1)})),
            Ok(r) => {
                let status = r.status();
                eprintln!(
                    "the upload was refused: {status} {}",
                    r.text().await.unwrap_or_default()
                );
            }
            Err(e) => eprintln!("the upload failed: {e}"),
        }
    } else {
        tokio::time::sleep(Duration::from_millis(number(0) as u64)).await;
    }
    d.running.fetch_sub(1, Ordering::SeqCst);
    let _ = out.send(json!({"type": "result", "id": c["id"], "ok": true, "output": {}, "text": "ran", "error": null, "files": files}));
}

async fn eventually(what: &str, within: Duration, check: impl AsyncFn() -> bool) -> anyhow::Result<()> {
    let at = Instant::now();
    while !check().await {
        ensure!(at.elapsed() < within, "{what}: not within {within:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}

/// An answer as it may be printed: without what is secret, though here it's all made up.
fn hidden(v: &Value) -> Value {
    match v {
        Value::Object(o) => o
            .iter()
            .map(|(k, v)| {
                let secret = ["secret", "credential", "token", "code_verifier", "pairing_code"];
                let v = if v.is_string() && secret.iter().any(|s| k.contains(s)) {
                    json!("hidden")
                } else {
                    hidden(v)
                };
                (k.clone(), v)
            })
            .collect(),
        Value::Array(a) => a.iter().map(hidden).collect(),
        v => v.clone(),
    }
}

fn passed(what: &str) {
    println!("PASS {what}");
}

fn command(name: &str, args: &[String]) -> Value {
    json!({"type": "command", "data": {"command": name, "args": args, "timeout_ms": 180000}})
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let var = |k: &str| std::env::var(k).with_context(|| format!("{k} is not set"));
    let _ = rustls::crypto::ring::default_provider().install_default();
    let s = Arc::new(StandIns {
        accounts: LocalAccounts::new(ISSUER, "extend"),
        counted: Counted::default(),
        files: Mutex::default(),
        contacts: Mutex::default(),
        mail_down: AtomicBool::new(false),
        slow: AtomicBool::new(false),
    });
    for (who, custodian) in [
        ("c:alice", None),
        ("c:bob", None),
        ("c:dave", None),
        ("si:chef", Some("c:alice")),
        ("si:sous", Some("c:alice")),
        ("si:stray", Some("c:bob")),
    ] {
        s.accounts.ensure(who, custodian).map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    let listener = tokio::net::TcpListener::bind(var("STAND_INS")?).await?;
    let app = stand_ins(s.clone());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let t = Arc::new(Test {
        s,
        copies: [var("COPY1")?, var("COPY2")?],
        http: reqwest::Client::new(),
        db: Mutex::new(sqlx::PgPool::connect(&var("EXTEND_DATABASE_URL")?).await?),
        ctl: var("CTL")?.into(),
    });
    match var("TEST")?.as_str() {
        "calls" => calls::run(&t).await,
        "restart" => keeps::restart(&t).await,
        "upgrade" => keeps::upgrade(&t).await,
        "practice" => keeps::practice_copy(&t).await,
        "two-copies" => two_copies(t).await,
        other => anyhow::bail!("there is no test {other:?}"),
    }
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn two_copies(t: Arc<Test>) -> anyhow::Result<()> {
    // The copies ask the stand-ins for the signing keys when they start.
    t.ask("start 1").await?;
    t.ask("start 2").await?;
    t.until_ready(0).await?;
    t.until_ready(1).await?;
    for c in &t.copies {
        for path in ["/healthz", "/readyz"] {
            let r = t.http.get(format!("{c}{path}")).send().await?;
            ensure!(r.status().is_success(), "{c}{path}: {}", r.status());
        }
    }
    tokio::time::sleep(Duration::from_secs(15)).await;
    t.ask("idle 1").await?;
    let lb = Balancer::both();
    let (alice, bob, chef) = (t.token("c:alice")?, t.token("c:bob")?, t.token("si:chef")?);

    // 1. What one copy saves, the other reads at once.
    let (st, e) = call(
        &t.http,
        &t.copies[0],
        "POST",
        "/api/v1/enrollments",
        "",
        Some(json!({"type": "enrollment", "data": {"os": "macos", "app_version": "1.2.0"}})),
    )
    .await?;
    ensure!(st == 201, "enrolling: {st} {e}");
    let e = &e["data"];
    let (st, p) = t.api(1, "POST", "/api/v2/pairings", &alice,
        Some(json!({"type": "pairing", "data": {"pairing_code": e["pairing_code"], "name": "Mac", "silicon_ids": ["si:chef"]}}))).await?;
    ensure!(st == 201, "pairing at the other copy: {st} {p}");
    let id = p["data"]["device_id"].as_str().context("a device id")?.to_owned();
    let (st, seen) = t.api(0, "GET", &format!("/api/v2/devices/{id}"), &alice, None).await?;
    ensure!(st == 200 && seen["data"]["name"] == "Mac", "{st} {seen}");
    let secret = format!("Extend-Enrollment {}", e["enrollment_secret"].as_str().unwrap_or(""));
    let (st, paired) = call(
        &t.http,
        &t.copies[0],
        "GET",
        &format!("/api/v1/enrollments/{}", e["enrollment_id"].as_str().unwrap_or("")),
        &secret,
        None,
    )
    .await?;
    ensure!(st == 200, "{st} {paired}");
    let credential = paired["data"]["device_credential"]
        .as_str()
        .context("a credential")?
        .to_owned();
    passed("1a: a device paired at copy 2 is there at copy 1 at once, and its app gets its key at copy 1");
    for copy in 0..2 {
        let (st, me) = t.api(copy, "GET", "/api/v2/me", &bob, None).await?;
        ensure!(st == 200, "{st} {me}");
    }
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let told = t.webhook(0, WEBHOOK_SECRET, "c:bob").await?;
    ensure!(told == 204, "the webhook: {told}");
    let (st, _) = t.api(1, "GET", "/api/v2/me", &bob, None).await?;
    ensure!(
        st == 401,
        "copy 2 still accepts a sign-in that copy 1 was told ended: {st}"
    );
    passed("1b: a sign-out told to copy 1 counts at copy 2 at once");

    // 2. A message for a connection on copy 1 arrives when copy 2 sends it.
    let d = Device::new(Some(0));
    tokio::spawn(device(
        d.clone(),
        t.copies.clone(),
        lb.clone(),
        credential.clone(),
        t.http.clone(),
    ));
    let on = |copy: usize| {
        let d = d.clone();
        async move || *d.on.lock().unwrap() == Some(copy)
    };
    eventually("the device on copy 1", Duration::from_secs(10), on(0)).await?;
    let session = async |copy: usize| -> anyhow::Result<String> {
        let (st, s) = t
            .api(
                copy,
                "POST",
                "/api/v2/sessions",
                &chef,
                Some(json!({"type": "session", "data": {"device_id": id}})),
            )
            .await?;
        ensure!(st == 201, "a session: {st} {s}");
        Ok(s["data"]["session_id"].as_str().context("a session id")?.to_owned())
    };
    let sid = session(1).await?;
    let path = format!("/api/v2/sessions/{sid}/commands");
    for upload_to in [0usize, 1] {
        let at = Instant::now();
        let size = 25 << 20;
        let (st, r) = t
            .api(
                1,
                "POST",
                &path,
                &chef,
                Some(command("screenshot", &[upload_to.to_string(), size.to_string()])),
            )
            .await?;
        ensure!(st == 200 && r["data"]["ok"] == true, "{st} {r}");
        ensure!(
            r["data"]["files"][0]["size_bytes"] == size,
            "the file didn't arrive: {r}"
        );
        println!(
            "     a command at copy 2 for a device on copy 1, with 25 MiB sent to copy {}: {:?}",
            upload_to + 1,
            at.elapsed()
        );
    }
    ensure!(
        t.s.files.lock().unwrap().values().all(|f| f.3),
        "a file arrived changed at Briefcase"
    );
    passed("2a: commands cross copies, and files come back through either one and reach Briefcase unchanged");

    // A file larger than all the memory a copy may use, there and back.
    let at = Instant::now();
    let (st, r) = t
        .api(
            1,
            "POST",
            &path,
            &chef,
            Some(command("screenshot", &["0".into(), HUGE.to_string()])),
        )
        .await?;
    ensure!(st == 200 && r["data"]["files"][0]["size_bytes"] == HUGE, "{st} {r}");
    println!("     300 MiB from the device into Briefcase: {:?}", at.elapsed());
    let huge = format!(
        "/api/v2/files/{}/content",
        r["data"]["files"][0]["file_id"].as_str().unwrap_or("")
    );
    for copy in 0..2 {
        let at = Instant::now();
        let r = t
            .http
            .get(format!("{}{huge}", t.copies[copy]))
            .bearer_auth(&chef)
            .send()
            .await?;
        ensure!(
            r.status().as_u16() == 200 && r.content_length() == Some(HUGE),
            "{:?}",
            r.headers()
        );
        let (mut body, mut size) = (r.bytes_stream(), 0u64);
        while let Some(chunk) = body.next().await {
            size += chunk?.len() as u64;
        }
        ensure!(size == HUGE, "{size} bytes came");
        println!("     300 MiB downloaded through copy {}: {:?}", copy + 1, at.elapsed());
    }
    let r = t
        .http
        .get(format!("{}{huge}", t.copies[0]))
        .bearer_auth(&chef)
        .header("range", "bytes=314572000-")
        .send()
        .await?;
    ensure!(
        r.status().as_u16() == 206 && r.headers()["content-range"] == "bytes 314572000-314572799/314572800",
        "{:?}",
        r.headers()
    );
    ensure!(r.bytes().await?.len() == 800, "a part of another length");
    t.ask("peak 1").await?;
    t.ask("peak 2").await?;
    passed("2a: a file larger than a copy's memory passes through, both ways");
    let mut took = Vec::new();
    for i in 0..40 {
        let at = Instant::now();
        let (st, r) = t
            .api(i % 2, "POST", &path, &chef, Some(command("wait", &["0".into()])))
            .await?;
        ensure!(st == 200, "{st} {r}");
        took.push((i % 2, at.elapsed()));
    }
    for (copy, name) in [(0, "same copy"), (1, "other copy")] {
        let mut v: Vec<Duration> = took.iter().filter(|t| t.0 == copy).map(|t| t.1).collect();
        v.sort();
        println!(
            "     an empty command, device on the {name}: median {:?}, slowest {:?}",
            v[v.len() / 2],
            v[v.len() - 1]
        );
    }
    d.most.store(0, Ordering::SeqCst);
    let both = futures::future::join_all(
        (0..6).map(|i| t.api(i % 2, "POST", &path, &chef, Some(command("wait", &["200".into()])))),
    )
    .await;
    for r in both {
        let (st, r) = r?;
        ensure!(st == 200, "{st} {r}");
    }
    ensure!(
        d.most.load(Ordering::SeqCst) == 1,
        "two commands of one session ran at the same time"
    );
    passed("2b: commands of one session sent to both copies at the same moment run one after the other");

    // The device moves to copy 2: one connection counts, and nobody is told it was taken over.
    *d.wanted.lock().unwrap() = Some(1);
    d.reconnect.store(true, Ordering::SeqCst);
    eventually("the device on copy 2", Duration::from_secs(10), on(1)).await?;
    let (st, r) = t
        .api(0, "POST", &path, &chef, Some(command("wait", &["0".into()])))
        .await?;
    ensure!(st == 200, "{st} {r}");
    let counted: i64 = sqlx::query_scalar("SELECT count(*) FROM extend_global.connections WHERE device_id = $1")
        .bind(&id)
        .fetch_one(&t.db())
        .await?;
    ensure!(
        counted == 1 && d.bad.lock().unwrap().is_empty(),
        "{counted} connections, {:?}",
        d.bad.lock().unwrap()
    );
    passed("2c: a device that moves to the other copy has one connection, and is not told it was replaced");

    // 3. Timed work happens once.
    sqlx::query("UPDATE extend.sessions SET idle_ends_at = now() WHERE session_id = $1")
        .bind(&sid)
        .execute(&t.db())
        .await?;
    sqlx::query("SELECT pg_notify('extend_all', 'work')")
        .execute(&t.db())
        .await?;
    let ended = async || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM extend.activity WHERE session_id = $1 AND action = 'session_ended'",
        )
        .bind(&sid)
        .fetch_one(&t.db())
        .await
        .unwrap_or(0)
    };
    eventually("the idle session ends", Duration::from_secs(5), async || {
        ended().await > 0
    })
    .await?;
    tokio::time::sleep(Duration::from_secs(2)).await;
    ensure!(ended().await == 1, "it ended {} times", ended().await);
    passed("3: an idle session is ended once, by one copy");

    // 4. A stop in the middle of requests: none fails, the other carries on.
    let sid = session(0).await?;
    let path = format!("/api/v2/sessions/{sid}/commands");
    let (failed, done, go) = (
        Arc::new(Mutex::new(Vec::<String>::new())),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(true)),
    );
    let watch = {
        let (t, lb, go) = (t.clone(), lb.clone(), go.clone());
        tokio::spawn(async move {
            while go.load(Ordering::Relaxed) {
                lb.see(&t).await;
                tokio::time::sleep(Duration::from_secs(1)).await
            }
        })
    };
    let mut load = Vec::new();
    for _ in 0..8 {
        let (t, lb, go, failed, done, alice, path) = (
            t.clone(),
            lb.clone(),
            go.clone(),
            failed.clone(),
            done.clone(),
            alice.clone(),
            format!("/api/v2/devices/{id}"),
        );
        load.push(tokio::spawn(async move {
            while go.load(Ordering::Relaxed) {
                match t.api(lb.pick(), "GET", &path, &alice, None).await {
                    Ok((200, _)) => {
                        done.fetch_add(1, Ordering::Relaxed);
                    }
                    other => failed.lock().unwrap().push(format!("{other:?}")),
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }));
    }
    // The device's command runs on the copy that is told to stop.
    // The first one takes longer than the 25 s most programs have for stopping.
    for (copy, why, ms) in [
        (0usize, "asked for at the other copy", 30_000),
        (1, "asked for at the copy that stops", 6000),
    ] {
        *d.wanted.lock().unwrap() = Some(copy);
        if *d.on.lock().unwrap() != Some(copy) {
            d.reconnect.store(true, Ordering::SeqCst);
        }
        eventually("the device on the copy that stops", Duration::from_secs(15), on(copy)).await?;
        d.closed.lock().unwrap().clear();
        let before = d.ran.lock().unwrap().len();
        let at = Instant::now();
        let ask = async {
            let from = if copy == 0 { 1 } else { copy };
            t.api(from, "POST", &path, &chef, Some(command("wait", &[ms.to_string()])))
                .await
        };
        let stop = async {
            eventually("the command runs", Duration::from_secs(10), async || {
                d.ran.lock().unwrap().len() > before
            })
            .await?;
            *d.wanted.lock().unwrap() = None;
            t.ask(&format!("term {}", copy + 1)).await
        };
        let (r, s) = tokio::join!(ask, stop);
        s?;
        let (st, r) = r?;
        ensure!(
            st == 200 && r["data"]["ok"] == true,
            "a running command, {why}: {st} {r}"
        );
        t.ask(&format!("gone {}", copy + 1)).await?;
        println!(
            "     told to stop during a command of {} s ({why}): answered, and gone {:?} after it started",
            ms / 1000,
            at.elapsed()
        );
        ensure!(
            d.closed.lock().unwrap().first() == Some(&1012),
            "closed with {:?}",
            d.closed.lock().unwrap()
        );
        eventually(
            "the device on the copy that stays",
            Duration::from_secs(10),
            on(1 - copy),
        )
        .await?;
        let (st, r) = t
            .api(1 - copy, "POST", &path, &chef, Some(command("wait", &["0".into()])))
            .await?;
        ensure!(st == 200, "the copy that stays carries on: {st} {r}");
        t.ask(&format!("start {}", copy + 1)).await?;
        t.until_ready(copy).await?;
        lb.see(&t).await;
    }
    go.store(false, Ordering::Relaxed);
    futures::future::join_all(load).await;
    watch.await?;
    {
        let failed = failed.lock().unwrap();
        println!(
            "     {} requests during two stops and two starts, {} failed",
            done.load(Ordering::Relaxed),
            failed.len()
        );
        ensure!(failed.is_empty(), "{:?}", &failed[..failed.len().min(5)]);
    }
    ensure!(d.bad.lock().unwrap().is_empty(), "{:?}", d.bad.lock().unwrap());
    passed("4: SIGTERM in the middle of requests: none fails, the other copy carries on");

    // A copy is killed: its device works on through the other one.
    *d.wanted.lock().unwrap() = Some(0);
    if *d.on.lock().unwrap() != Some(0) {
        d.reconnect.store(true, Ordering::SeqCst);
    }
    eventually("the device on copy 1", Duration::from_secs(10), on(0)).await?;
    *d.wanted.lock().unwrap() = Some(1);
    t.ask("kill 1").await?;
    let at = Instant::now();
    eventually("the device on copy 2", Duration::from_secs(10), on(1)).await?;
    let (st, r) = t
        .api(1, "POST", &path, &chef, Some(command("wait", &["0".into()])))
        .await?;
    ensure!(st == 200, "{st} {r}");
    println!("     killed: the next command ran {:?} later", at.elapsed());
    passed("5: kill -9 of a copy: its device comes back on the other one and works");

    // 6. Both start again with nothing kept.
    let ran = d.ran.lock().unwrap().clone();
    let mut once = ran.clone();
    once.sort();
    once.dedup();
    ensure!(once.len() == ran.len(), "a command ran twice");
    t.ask("term 2").await?;
    t.ask("gone 2").await?;
    t.ask("start 1").await?;
    t.ask("start 2").await?;
    t.until_ready(0).await?;
    t.until_ready(1).await?;
    eventually("the device again, with the key it had", Duration::from_secs(20), on(1)).await?;
    for copy in 0..2 {
        let (st, seen) = t
            .api(copy, "GET", &format!("/api/v2/devices/{id}"), &alice, None)
            .await?;
        ensure!(st == 200 && seen["data"]["online"] == true, "{st} {seen}");
        let (st, r) = t
            .api(copy, "POST", &path, &chef, Some(command("wait", &["0".into()])))
            .await?;
        ensure!(st == 200, "the session goes on: {st} {r}");
    }
    passed("6: both copies start again from nothing, and everything is there");
    let (left, objects): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM extend_global.relay), (SELECT count(*) FROM extend_global.upload_objects)",
    )
    .fetch_one(&t.db())
    .await?;
    ensure!(
        (left, objects) == (0, 0),
        "{left} frames and {objects} uploads were left behind"
    );
    passed("7: no frame and no upload is left behind");
    Ok(())
}

/// Every table of Extend's own schema: how many rows, and a checksum of what is in them.
async fn tables(db: &sqlx::PgPool) -> anyhow::Result<std::collections::BTreeMap<String, (i64, String)>> {
    let names: Vec<String> =
        sqlx::query_scalar("SELECT tablename::text FROM pg_tables WHERE schemaname = 'extend' ORDER BY 1")
            .fetch_all(db)
            .await?;
    let mut out = std::collections::BTreeMap::new();
    for name in names {
        // A dead copy's last heartbeat is recovered by the timed work; every other device field is stable here.
        let fingerprint = if name == "devices" {
            "(to_jsonb(t) - 'last_seen_at')::text"
        } else {
            "t::text"
        };
        let sql = format!(
            "SELECT count(*), COALESCE(md5(string_agg({fingerprint}, '|' ORDER BY {fingerprint} COLLATE \"C\")), '') FROM extend.\"{name}\" t"
        );
        out.insert(name, sqlx::query_as(sqlx::AssertSqlSafe(sql)).fetch_one(db).await?);
    }
    Ok(out)
}

/// Waits until the timed work ran once more: it removes a counter that ran out.
async fn timed_work_ran(db: &sqlx::PgPool) -> anyhow::Result<()> {
    let key = format!("test {}", Uuid::now_v7());
    sqlx::query("INSERT INTO extend_global.limits (key, hits, mark, forget_at) VALUES ($1, '{}', gen_random_uuid(), now() - interval '1 second')")
        .bind(&key).execute(db).await?;
    eventually("the timed work", Duration::from_secs(75), async || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM extend_global.limits WHERE key = $1")
            .bind(&key)
            .fetch_one(db)
            .await
            .is_ok_and(|n| n == 0)
    })
    .await
}

/// A practice copy: the new server on a copy of the real database, with stand-ins for the secrets
/// (`practice_stand_ins` in deploy/pod.yaml), while the real server still runs. Whatever is due,
/// it must not touch a file, a proof or a Ting that belong to the real one.
async fn practice(t: &Test, device: &str) -> anyhow::Result<()> {
    let due = sqlx::query("UPDATE extend.files SET self_destruct_at = now() - interval '1 hour' WHERE NOT permanent")
        .execute(&t.db())
        .await?
        .rows_affected();
    let proofs = sqlx::query("UPDATE extend.proof_grants SET token_expires_at = now() - interval '1 hour'")
        .execute(&t.db())
        .await?
        .rows_affected();
    ensure!(
        due >= 3 && proofs >= 1,
        "nothing to prove it with: {due} files, {proofs} proofs"
    );
    sqlx::query("INSERT INTO extend.requests (request_id, device_id, team, from_id, to_id, reason, ting_body) VALUES ($1, $2, '', $3, $4, 'please', '{}')")
        .bind(Uuid::now_v7()).bind(device).bind(LocalAccounts::uuid_for("si:chef")).bind(LocalAccounts::uuid_for("c:alice"))
        .execute(&t.db()).await?;
    let c = &t.s.counted;
    let deleted = || c.trashed.lock().unwrap().len();
    let count = || {
        let [a, b, d, e] = [&c.issued, &c.refreshed, &c.tings, &c.mails].map(|n| n.load(Ordering::SeqCst));
        [a, b, deleted(), d, e]
    };
    let mail_due = "UPDATE extend_global.report_mails SET next_at = now() - interval '1 hour'";
    let mails = sqlx::query(mail_due).execute(&t.db()).await?.rows_affected();
    ensure!(mails == 1, "{mails} mails wait");
    let (before, calls) = (tables(&t.db()).await?, count());
    t.ask("practice 1").await?;
    t.until_ready(0).await?;
    // Twice: at the start, and once more later.
    timed_work_ran(&t.db()).await?;
    timed_work_ran(&t.db()).await?;
    ensure!(t.ready(0).await, "the practice copy is not ready any more");
    ensure!(
        count() == calls,
        "it reached something real: {calls:?} became {:?}",
        count()
    );
    let after = tables(&t.db()).await?;
    for (name, (rows, sum)) in &before {
        let now = &after[name];
        ensure!(now.0 >= *rows, "{name} lost rows: {rows} became {}", now.0);
        ensure!(
            !["files", "proof_grants", "devices", "access"].contains(&name.as_str()) || now.1 == *sum,
            "{name} was changed"
        );
    }
    println!(
        "     {due} files, {proofs} proofs, a Ting and a mail were due; Accounts refused it {} times",
        c.refused.load(Ordering::SeqCst)
    );
    let waits: i64 = sqlx::query_scalar("SELECT count(*) FROM extend_global.report_mails")
        .fetch_one(&t.db())
        .await?;
    ensure!(waits == 1, "the mail that waits was forgotten");
    passed("a practice copy starts, and deletes, refreshes, sends, mails and forgets nothing");

    // With the real values the same work does happen, so the check above could have failed.
    t.ask("term 1").await?;
    t.ask("gone 1").await?;
    sqlx::query(mail_due).execute(&t.db()).await?;
    t.ask("start 1").await?;
    eventually(
        "the files and the mail that were due",
        Duration::from_secs(60),
        async || {
            deleted() as u64 == due
                && c.refreshed.load(Ordering::SeqCst) > calls[1]
                && c.mails.load(Ordering::SeqCst) == calls[4] + 1
        },
    )
    .await?;
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM extend.files WHERE NOT permanent")
        .fetch_one(&t.db())
        .await?;
    ensure!(left == 0, "{left} files are still listed");
    passed("with the real values the same files are deleted, with a refreshed proof, and the mail goes out once");
    Ok(())
}
