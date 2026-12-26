//! The other half of `deploy/pods/two-copies.sh`: stand-ins for Silicon Accounts and Briefcase,
//! and a client and a device that check two running copies of the finished image.
//!
//! Copies answer at `COPY1` and `COPY2`. To have a copy stopped, killed or started, it writes a line
//! like `term 1` to `$CTL/ask`, which the script does and removes.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, ensure};
use axum::body::Body;
use axum::extract::{Form, Path, State};
use axum::http::HeaderMap;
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
const WEBHOOK_SECRET: &str = "whsec_two_copies_0123456789";

// ───────────────────────────── Stand-ins ─────────────────────────────

struct StandIns {
    accounts: LocalAccounts,
    proofs: AtomicUsize,
    /// Reserved uploads: name, size, sha256 as announced; and what arrived.
    files: Mutex<HashMap<Uuid, (String, u64, String, bool)>>,
}

fn stamp(t: time::OffsetDateTime) -> String {
    t.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn account(a: &extend_service::accounts::local::LocalAccount) -> Value {
    json!({"uuid": a.uuid, "id": a.id, "kind": if a.id.starts_with("si:") { "silicon" } else { "carbon" },
           "display_name": a.id, "pfp_url": "", "status": "active"})
}

type Stand = State<Arc<StandIns>>;

fn stand_ins(s: Arc<StandIns>) -> Router {
    Router::new()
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
        .route(
            "/v1/oauth/introspect",
            post(|State(s): Stand, Form(f): Form<HashMap<String, String>>| async move {
                let i = s.accounts.introspect(f.get("token").map_or("", String::as_str)).await;
                match i {
                    Ok(i) => Json(json!({"active": i.active, "sub": i.sub, "client_id": "extend", "token_type": "access_token"})),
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
        .route("/v1/proofs/user-verification", post(proof))
        .route("/v1/proofs/app-verification", post(proof))
        .route("/v1/proofs/refresh", post(proof))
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
                    hash.update(&chunk);
                }
                let sha = extend_protocol::ids::hex_lower(&hash.finalize());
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

async fn proof(State(s): Stand, _h: HeaderMap, Json(b): Json<Value>) -> Json<Value> {
    let n = s.proofs.fetch_add(1, Ordering::Relaxed);
    let now = time::OffsetDateTime::now_utc();
    Json(
        json!({"proof_id": format!("prf_{n}"), "kind": "user_verification", "proof_token": format!("sap_{n}"),
        "expires_at": stamp(now + time::Duration::minutes(10)), "proof_refresh_token": format!("sapr_{n}"),
        "refresh_expires_at": stamp(now + time::Duration::days(30)), "issuing_app": "extend",
        "receiving_app": b["receiving_app"], "user": Value::Null, "scopes": b["scopes"]}),
    )
}

// ───────────────────────────── The client ─────────────────────────────

struct Test {
    s: Arc<StandIns>,
    copies: [String; 2],
    http: reqwest::Client,
    db: sqlx::PgPool,
    ctl: std::path::PathBuf,
}

impl Test {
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
        let r = self
            .http
            .get(format!("{}/readyz", self.copies[copy]))
            .timeout(Duration::from_secs(2))
            .send()
            .await;
        r.is_ok_and(|r| r.status().is_success())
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
    fn pick(&self) -> usize {
        for _ in 0..2 {
            let i = self.turn.fetch_add(1, Ordering::Relaxed) % 2;
            if self.ready[i].load(Ordering::Relaxed) {
                return i;
            }
        }
        0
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
}

async fn device(d: Arc<Device>, copies: [String; 2], lb: Balancer, credential: String, http: reqwest::Client) {
    let (out, mut outbox) = mpsc::unbounded_channel::<Value>();
    let auth = format!("Extend-Device {credential}");
    loop {
        let copy = d.wanted.lock().unwrap().unwrap_or_else(|| lb.pick());
        let url = format!("{}/api/v1/device/connect", copies[copy].replacen("http", "ws", 1));
        let mut req = url.into_client_request().expect("a url");
        req.headers_mut()
            .insert("authorization", auth.parse().expect("a header"));
        if let Ok((mut ws, _)) = tokio_tungstenite::connect_async(req).await {
            d.connections.fetch_add(1, Ordering::SeqCst);
            let os = extend_protocol::DeviceOs::Macos;
            let hello = json!({"type": "hello", "app_version": "1.2.0", "os": "macos", "os_version": "15", "model": "Test",
                "capabilities": os.full_capabilities(), "missing": [], "setup": {"state": "complete", "steps": []}, "features": ["setup_retry"]});
            let _ = ws.send(Message::Text(hello.to_string().into())).await;
            loop {
                tokio::select! {
                    v = outbox.recv() => {
                        let Some(v) = v else { return };
                        if ws.send(Message::Text(v.to_string().into())).await.is_err() { break }
                    }
                    () = tokio::time::sleep(Duration::from_millis(50)), if d.reconnect.load(Ordering::SeqCst) => {
                        d.reconnect.store(false, Ordering::SeqCst);
                        break;
                    }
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
                                tokio::spawn(run(d.clone(), v, copies.clone(), auth.clone(), http.clone(), out.clone()));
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
        let bytes: Vec<u8> = (0..number(1)).map(|i| (i % 249) as u8).collect();
        let upload = c["upload_ids"][0].as_str().unwrap_or("");
        let sent = http
            .put(format!("{}/api/v1/device/artifacts/{upload}", copies[number(0)]))
            .header("authorization", auth)
            .header("x-file-name", "shot.png")
            .header("content-type", "image/png")
            .header(
                "x-content-sha256",
                extend_protocol::ids::hex_lower(&Sha256::digest(&bytes)),
            )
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

fn passed(what: &str) {
    println!("PASS {what}");
}

fn command(name: &str, args: &[String]) -> Value {
    json!({"type": "command", "data": {"command": name, "args": args, "timeout_ms": 60000}})
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let var = |k: &str| std::env::var(k).with_context(|| format!("{k} is not set"));
    let _ = rustls::crypto::ring::default_provider().install_default();
    let s = Arc::new(StandIns {
        accounts: LocalAccounts::new(ISSUER, "extend"),
        proofs: AtomicUsize::new(0),
        files: Mutex::default(),
    });
    for (who, custodian) in [("c:alice", None), ("c:bob", None), ("si:chef", Some("c:alice"))] {
        s.accounts.ensure(who, custodian).map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    let listener = tokio::net::TcpListener::bind(var("STAND_INS")?).await?;
    let app = stand_ins(s.clone());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let t = Arc::new(Test {
        s,
        copies: [var("COPY1")?, var("COPY2")?],
        http: reqwest::Client::new(),
        db: sqlx::PgPool::connect(&var("EXTEND_DATABASE_URL")?).await?,
        ctl: var("CTL")?.into(),
    });
    // The copies ask the stand-ins for the signing keys when they start.
    t.ask("start 1").await?;
    t.ask("start 2").await?;
    t.until_ready(0).await?;
    t.until_ready(1).await?;
    for c in &t.copies {
        for path in ["/healthz", "/readyz", "/live", "/ready"] {
            let r = t.http.get(format!("{c}{path}")).send().await?;
            ensure!(r.status().is_success(), "{c}{path}: {}", r.status());
        }
    }
    let lb = Balancer {
        ready: Arc::new([AtomicBool::new(true), AtomicBool::new(true)]),
        turn: Arc::default(),
    };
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
    let body = json!({"event_id": Uuid::now_v7(), "type": "membership.access_removed", "occurred_at": stamp(time::OffsetDateTime::now_utc()),
        "app_id": "extend", "data": {"uuid": LocalAccounts::uuid_for("c:bob"), "id": "c:bob"}}).to_string();
    let ts = time::OffsetDateTime::now_utc().unix_timestamp();
    let sent = t
        .http
        .post(format!("{}/webhooks/accounts", t.copies[0]))
        .header("content-type", "application/json")
        .header("x-accounts-timestamp", ts.to_string())
        .header(
            "x-accounts-signature",
            silicon_accounts_client::sign_webhook(WEBHOOK_SECRET, ts, body.as_bytes()),
        )
        .body(body)
        .send()
        .await?;
    ensure!(sent.status().as_u16() == 204, "the webhook: {}", sent.status());
    let (st, _) = t.api(1, "GET", "/api/v2/me", &bob, None).await?;
    ensure!(
        st == 401,
        "copy 2 still accepts a sign-in that copy 1 was told ended: {st}"
    );
    passed("1b: a sign-out told to copy 1 counts at copy 2 at once");

    // 2. A message for a connection on copy 1 arrives when copy 2 sends it.
    let d = Arc::new(Device {
        ran: Mutex::default(),
        running: AtomicUsize::new(0),
        most: AtomicUsize::new(0),
        on: Mutex::default(),
        closed: Mutex::default(),
        bad: Mutex::default(),
        connections: AtomicUsize::new(0),
        wanted: Mutex::new(Some(0)),
        reconnect: AtomicBool::new(false),
    });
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
        .fetch_one(&t.db)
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
        .execute(&t.db)
        .await?;
    sqlx::query("SELECT pg_notify('extend_all', 'work')")
        .execute(&t.db)
        .await?;
    let ended = async || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM extend.activity WHERE session_id = $1 AND action = 'session_ended'",
        )
        .bind(&sid)
        .fetch_one(&t.db)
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
    for (copy, why) in [
        (0usize, "asked for at the other copy"),
        (1, "asked for at the copy that stops"),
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
            t.api(from, "POST", &path, &chef, Some(command("wait", &["6000".into()])))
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
            "     told to stop during a 6 s command ({why}): answered, and gone {:?} after it started",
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
    .fetch_one(&t.db)
    .await?;
    ensure!(
        (left, objects) == (0, 0),
        "{left} frames and {objects} uploads were left behind"
    );
    passed("7: no frame and no upload is left behind");
    Ok(())
}
