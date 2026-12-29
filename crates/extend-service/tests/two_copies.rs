//! Two running copies of the service on one database, as in production: a device's connection is
//! on one of them, and everything has to work through the other one too.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::*;
use extend_protocol::DeviceOs;
use extend_protocol::frames::ServiceFrame;
use extend_protocol::model::{EndReason, EnrollmentCreate};
use extend_service::config::Tuning;
use extend_service::hub::{AttachedState, Hub, Out};
use futures::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use silicon_extend_client::Client;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use uuid::Uuid;

/// One copy, on a runtime of its own, so it can be killed without a goodbye.
struct Copy {
    env: Env,
    runtime: Option<tokio::runtime::Runtime>,
    served: Option<tokio::task::JoinHandle<anyhow::Result<()>>>,
}

impl Copy {
    /// As `kill -9`: everything stops where it is, nothing is said or tidied up.
    fn kill(&mut self) {
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_background();
        }
    }
    /// As `SIGTERM`.
    fn stop(&self) {
        self.env.state.hub.begin_stop();
    }
    async fn stopped(&mut self, within: Duration) {
        tokio::time::timeout(within, self.served.take().unwrap())
            .await
            .expect("the copy stops in time")
            .unwrap()
            .unwrap();
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        self.kill();
    }
}

async fn copies() -> [Copy; 2] {
    let (url, data) = database("copies").await;
    // Both know the same Silicon Accounts, by one name.
    let issuer = "http://127.0.0.1:9/dev/accounts";
    let accounts = Arc::new(extend_service::accounts::local::LocalAccounts::new(issuer, "extend"));
    let pool = extend_service::db::connect(&url).await.unwrap();
    extend_service::migrate(&pool).await.unwrap();
    pool.close().await;
    let mut out = Vec::new();
    for _ in 0..2 {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (url, data, accounts) = (url.clone(), data.clone(), accounts.clone());
        let (state, base, served) = runtime
            .spawn(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                let mut cfg = config(url, addr, data, Tuning::default());
                cfg.accounts_issuer = Some(issuer.into());
                let state = extend_service::build_with(cfg, Some(accounts)).await.unwrap();
                seed_accounts(&state);
                let served = tokio::spawn(extend_service::serve_on(listener, state.clone()));
                (state, format!("http://{addr}"), served)
            })
            .await
            .unwrap();
        out.push(Copy {
            env: Env {
                client: Client::connect(&base).await.unwrap(),
                // The test's own look at the shared database.
                pool: extend_service::db::connect(&state.cfg.database_url).await.unwrap(),
                base,
                state,
            },
            runtime: Some(runtime),
            served: Some(served),
        });
    }
    out.try_into().ok().unwrap()
}

/// What a scripted device does with a command.
#[derive(Clone, Default)]
struct Script {
    /// Takes this long.
    takes: Duration,
    /// Sends a file to this copy, and names it in its answer.
    file_to: Option<String>,
    /// How many commands run on the device now, and the most there ever were.
    running: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
    ran: Arc<std::sync::Mutex<Vec<String>>>,
}

/// A device that runs commands beside its socket, as the computer apps do.
struct Device {
    seen: mpsc::UnboundedReceiver<Value>,
    /// Closes the socket when the device is dropped.
    _open: mpsc::UnboundedSender<Value>,
}

/// What it got, or `{"closed": code}` at the end.
impl Device {
    async fn connect(copy: &Env, credential: &str, hello: Value, script: Script) -> Device {
        let mut req = copy
            .client
            .ws_url("/api/v1/device/connect")
            .into_client_request()
            .unwrap();
        let auth = format!("Extend-Device {credential}");
        req.headers_mut().insert("authorization", auth.parse().unwrap());
        let (mut ws, _) = tokio_tungstenite::connect_async(req).await.expect("device socket");
        ws.send(Message::Text(hello.to_string().into())).await.unwrap();
        let (seen_tx, seen) = mpsc::unbounded_channel();
        let (out, mut outbox) = mpsc::unbounded_channel::<Value>();
        let answers = out.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    v = outbox.recv() => {
                        let Some(v) = v else { break };
                        if ws.send(Message::Text(v.to_string().into())).await.is_err() { break }
                    }
                    m = ws.next() => {
                        let v: Value = match m {
                            Some(Ok(Message::Text(t))) => serde_json::from_str(&t).unwrap(),
                            Some(Ok(Message::Close(c))) => {
                                let _ = seen_tx.send(json!({"closed": c.map(|c| u16::from(c.code))}));
                                break;
                            }
                            None | Some(Err(_)) => {
                                let _ = seen_tx.send(json!({"closed": 1006}));
                                break;
                            }
                            _ => continue,
                        };
                        if v["type"] == "ping" {
                            let pong = json!({"type": "pong", "nonce": v["nonce"]});
                            let _ = ws.send(Message::Text(pong.to_string().into())).await;
                        }
                        if v["type"] == "command" {
                            tokio::spawn(run(v.clone(), script.clone(), auth.clone(), answers.clone()));
                        }
                        let _ = seen_tx.send(v);
                    }
                }
            }
        });
        let mut d = Device { seen, _open: out };
        // The service answers pings after it registered the connection.
        d.wait("ping").await;
        d
    }

    async fn wait(&mut self, kind: &str) -> Value {
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let v = self.seen.recv().await.expect("the device's socket");
                if v["type"] == kind || (kind == "closed" && v["closed"].is_number()) {
                    return v;
                }
                assert!(!v["closed"].is_number(), "closed while waiting for {kind}: {v}");
            }
        })
        .await
        .unwrap_or_else(|_| panic!("no {kind} came"))
    }

    fn nothing_but_pings(&mut self) {
        while let Ok(v) = self.seen.try_recv() {
            assert!(
                v["type"] != "superseded" && v["type"] != "unpaired" && !v["closed"].is_number(),
                "unexpected: {v}"
            );
        }
    }
}

async fn run(command: Value, script: Script, auth: String, answers: mpsc::UnboundedSender<Value>) {
    let now = script.running.fetch_add(1, Ordering::SeqCst) + 1;
    script.most.fetch_max(now, Ordering::SeqCst);
    script
        .ran
        .lock()
        .unwrap()
        .push(command["id"].as_str().unwrap().to_owned());
    tokio::time::sleep(script.takes).await;
    let mut files = vec![];
    if let Some(base) = &script.file_to {
        let bytes = vec![7u8; 6 << 20];
        let upload = command["upload_ids"][0].as_str().unwrap();
        let sha = extend_protocol::ids::hex_lower(&<sha2::Sha256 as sha2::Digest>::digest(&bytes));
        let sent = reqwest::Client::new()
            .put(format!("{base}/api/v1/device/artifacts/{upload}"))
            .header("authorization", auth)
            .header("x-file-name", "shot.png")
            .header("content-type", "image/png")
            .header("x-content-sha256", sha)
            .body(bytes.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(sent.status().as_u16(), 201, "{}", sent.text().await.unwrap());
        files.push(
            json!({"upload_id": upload, "name": "shot.png", "content_type": "image/png",
            "kind": "screenshot", "size_bytes": bytes.len()}),
        );
    }
    script.running.fetch_sub(1, Ordering::SeqCst);
    let _ = answers.send(
        json!({"type": "result", "id": command["id"], "ok": true, "output": {}, "text": "ran",
        "error": null, "files": files}),
    );
}

async fn command(copy: &Env, token: &str, session: &str, args: Value) -> (u16, Value) {
    api(
        copy,
        "POST",
        &format!("/api/v2/sessions/{session}/commands"),
        token,
        Some(json!({"type": "command", "data": args})),
    )
    .await
}

fn click() -> Value {
    json!({"command": "press", "args": ["Enter"], "timeout_ms": 20000})
}

/// A paired computer that si:chef may use.
async fn computer(copy: &Env) -> (String, String, String) {
    let alice = login(copy, "c:alice").await;
    let chef = login(copy, "si:chef").await;
    let (id, credential) = pair(copy, &alice, DeviceOs::Macos, "Mac", &["si:chef"]).await;
    (id, credential, chef)
}

async fn start_session(copy: &Env, token: &str, device: &str) -> String {
    let (status, s) = session(copy, token, device).await;
    assert_eq!(status, 201, "{s}");
    s["data"]["session_id"].as_str().unwrap().to_owned()
}

async fn online(copy: &Env, token: &str, device: &str) -> bool {
    let (status, d) = api(copy, "GET", &format!("/api/v2/devices/{device}"), token, None).await;
    assert_eq!(status, 200, "{d}");
    d["data"]["online"] == true
}

#[tokio::test]
async fn a_command_reaches_a_device_on_the_other_copy_and_its_file_comes_back_through_either() {
    let [a, b] = copies().await;
    let (id, credential, chef) = computer(&a.env).await;
    for file_to in [&a.env.base, &b.env.base] {
        let script = Script {
            file_to: Some(file_to.clone()),
            ..Script::default()
        };
        let mut device = Device::connect(&b.env, &credential, hello(DeviceOs::Macos, "1.1.0"), script.clone()).await;
        eventually("online, as the other copy sees it", || online(&a.env, &chef, &id)).await;
        let s = start_session(&a.env, &chef, &id).await;
        let started = Instant::now();
        let (status, r) = command(&a.env, &chef, &s, click()).await;
        assert_eq!(status, 200, "{r}");
        assert_eq!(r["data"]["ok"], true, "{r}");
        assert_eq!(r["data"]["warnings"], json!([]), "{r}");
        assert_eq!(r["data"]["files"][0]["size_bytes"], 6 << 20, "{r}");
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        assert_eq!(script.ran.lock().unwrap().len(), 1, "never twice");
        let (status, _) = api(&b.env, "POST", &format!("/api/v2/sessions/{s}/end"), &chef, None).await;
        assert!(status == 200 || status == 204, "{status}");
        assert_eq!(device.wait("session_ended").await["session_id"], s.as_str());
        drop(device);
    }
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM extend_global.relay")
        .fetch_one(&a.env.pool)
        .await
        .unwrap();
    assert_eq!(left, 0, "delivered frames are deleted");
}

#[tokio::test]
async fn commands_sent_to_both_copies_at_once_run_one_after_the_other() {
    let [a, b] = copies().await;
    let (id, credential, chef) = computer(&a.env).await;
    let script = Script {
        takes: Duration::from_millis(400),
        ..Script::default()
    };
    let _device = Device::connect(&a.env, &credential, hello(DeviceOs::Macos, "1.1.0"), script.clone()).await;
    let s = start_session(&b.env, &chef, &id).await;
    let all = futures::future::join_all((0..6).map(|i| {
        let copy = if i % 2 == 0 { &a.env } else { &b.env };
        command(copy, &chef, &s, click())
    }))
    .await;
    for (status, r) in all {
        assert_eq!(status, 200, "{r}");
    }
    assert_eq!(script.most.load(Ordering::SeqCst), 1, "two ran at the same time");
    assert_eq!(script.ran.lock().unwrap().len(), 6);
}

#[tokio::test]
async fn a_device_that_moves_to_the_other_copy_has_one_connection_and_is_not_superseded() {
    let [mut a, b] = copies().await;
    let (id, credential, chef) = computer(&a.env).await;
    let mut first = Device::connect(&a.env, &credential, hello(DeviceOs::Macos, "1.1.0"), Script::default()).await;
    // The copied-credential case across copies: the older connection is the one that ends.
    let mut second = Device::connect(&b.env, &credential, hello(DeviceOs::Macos, "1.1.0"), Script::default()).await;
    assert_eq!(first.wait("closed").await["closed"], 4409);
    second.nothing_but_pings();
    let s = start_session(&a.env, &chef, &id).await;
    // Back to the first, which is then told to stop: 1012, never "superseded" or "unpaired".
    let mut third = Device::connect(&a.env, &credential, hello(DeviceOs::Macos, "1.1.0"), Script::default()).await;
    assert_eq!(second.wait("closed").await["closed"], 4409);
    let told = Instant::now();
    a.stop();
    assert_eq!(third.wait("closed").await["closed"], 1012);
    assert!(told.elapsed() < Duration::from_secs(1), "an idle socket closes at once");
    assert_eq!(
        reqwest::get(format!("{}/readyz", a.env.base)).await.unwrap().status(),
        503
    );
    // A command sent while the device is on its way waits for it instead of failing.
    let waiting = command(&b.env, &chef, &s, click());
    let script = Script::default();
    let reconnect = async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        Device::connect(&b.env, &credential, hello(DeviceOs::Macos, "1.1.0"), script.clone()).await
    };
    let ((status, r), mut fourth) = tokio::join!(waiting, reconnect);
    assert_eq!(status, 200, "{r}");
    fourth.nothing_but_pings();
    let counted: Vec<(Uuid,)> = sqlx::query_as("SELECT copy_id FROM extend_global.connections WHERE device_id = $1")
        .bind(&id)
        .fetch_all(&b.env.pool)
        .await
        .unwrap();
    assert_eq!(
        counted,
        vec![(b.env.state.hub.copy_id,)],
        "exactly one connection counts"
    );
    a.stopped(Duration::from_secs(10)).await;
}

#[tokio::test]
async fn a_stopping_copy_finishes_the_command_that_runs_and_the_other_carries_on() {
    for through_the_other in [false, true] {
        let [mut a, b] = copies().await;
        let (id, credential, chef) = computer(&a.env).await;
        let script = Script {
            takes: Duration::from_secs(5),
            ..Script::default()
        };
        let mut device = Device::connect(&a.env, &credential, hello(DeviceOs::Macos, "1.1.0"), script.clone()).await;
        let s = start_session(&a.env, &chef, &id).await;
        let asked = if through_the_other { &b.env } else { &a.env };
        let running = command(asked, &chef, &s, click());
        let stop = async {
            device.wait("command").await;
            a.stop();
            // The socket stays until its command is answered, and closes then.
            let at = Instant::now();
            assert_eq!(device.wait("closed").await["closed"], 1012);
            assert!(at.elapsed() > Duration::from_secs(4), "{:?}", at.elapsed());
        };
        let ((status, r), ()) = tokio::join!(running, stop);
        assert_eq!(status, 200, "{r}");
        a.stopped(Duration::from_secs(5)).await;
        let _again = Device::connect(&b.env, &credential, hello(DeviceOs::Macos, "1.1.0"), Script::default()).await;
        let (status, r) = command(&b.env, &chef, &s, click()).await;
        assert_eq!(status, 200, "{r}");
        assert_eq!(script.ran.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn when_a_copy_dies_its_device_works_on_through_the_other() {
    let [mut a, b] = copies().await;
    let (id, credential, chef) = computer(&b.env).await;
    let script = Script {
        takes: Duration::from_secs(120),
        ..Script::default()
    };
    let _device = Device::connect(&a.env, &credential, hello(DeviceOs::Macos, "1.1.0"), script.clone()).await;
    let s = start_session(&b.env, &chef, &id).await;
    let lost = {
        let (env, chef, s) = (b.env.base.clone(), chef.clone(), s.clone());
        tokio::spawn(async move {
            let r = reqwest::Client::new()
                .post(format!("{env}/api/v2/sessions/{s}/commands"))
                .bearer_auth(chef)
                .json(
                    &json!({"type": "command", "data": {"command": "press", "args": ["Enter"], "timeout_ms": 200000}}),
                )
                .send()
                .await
                .unwrap();
            (r.status().as_u16(), r.json::<Value>().await.unwrap())
        })
    };
    eventually("the command runs", || async { script.ran.lock().unwrap().len() == 1 }).await;
    a.kill();
    let _device = Device::connect(&b.env, &credential, hello(DeviceOs::Macos, "1.1.0"), Script::default()).await;
    // Whoever waited for the lost copy hears honestly that it may have run, long before its time is up.
    let (status, r) = tokio::time::timeout(Duration::from_secs(40), lost)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (status, r["data"]["code"].as_str()),
        (503, Some("device_offline")),
        "{r}"
    );
    assert!(r["data"]["message"].as_str().unwrap().contains("may have run"), "{r}");
    let (status, r) = command(&b.env, &chef, &s, click()).await;
    assert_eq!(status, 200, "{r}");
}

#[tokio::test]
async fn pairing_works_when_the_app_waits_on_one_copy_and_the_code_is_entered_at_the_other() {
    let [a, b] = copies().await;
    let alice = login(&b.env, "c:alice").await;
    let e = a
        .env
        .client
        .enroll(&EnrollmentCreate {
            os: DeviceOs::Macos,
            os_version: None,
            model: None,
            app_version: "1.1.0".into(),
            engine_version: None,
        })
        .await
        .unwrap();
    let mut req = a
        .env
        .client
        .ws_url(&format!("/api/v1/enrollments/{}/connect", e.enrollment_id))
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "authorization",
        format!("Extend-Enrollment {}", e.enrollment_secret).parse().unwrap(),
    );
    let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    let mut next = async || loop {
        let m = tokio::time::timeout(Duration::from_secs(10), ws.next()).await.unwrap();
        let Some(Ok(Message::Text(t))) = m else { continue };
        let v: Value = serde_json::from_str(&t).unwrap();
        if v["type"] != "ping" {
            return v;
        }
    };
    assert_eq!(next().await["pairing_code"], e.pairing_code.to_string());
    let claim = json!({"type": "pairing", "data": {"pairing_code": e.pairing_code, "name": "Mac", "silicon_ids": []}});
    let (status, d) = api(&b.env, "POST", "/api/v2/pairings", &alice, Some(claim)).await;
    assert_eq!(status, 201, "{d}");
    let paired = next().await;
    assert_eq!(paired["type"], "paired", "{paired}");
    assert_eq!(paired["device_id"], d["data"]["device_id"]);
    let credential = paired["device_credential"].as_str().unwrap();
    let (status, _) = device_api(&b.env, "GET", "/api/v1/device", credential).await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn wrong_pairing_codes_count_together_whichever_copy_they_are_sent_to() {
    let [a, b] = copies().await;
    let alice = login(&a.env, "c:alice").await;
    let guess = |i: usize| {
        let copy = if i.is_multiple_of(2) { &a.env } else { &b.env };
        let body =
            json!({"type": "pairing", "data": {"pairing_code": format!("{i:06X}"), "name": "x", "silicon_ids": []}});
        let alice = alice.clone();
        async move { api(copy, "POST", "/api/v2/pairings", &alice, Some(body)).await.1["data"]["code"].clone() }
    };
    // All at the same moment: still no more tries than the limit.
    let all = futures::future::join_all((0..40).map(guess)).await;
    let tried = all.iter().filter(|c| **c == "pairing_code_invalid").count();
    let refused = all.iter().filter(|c| **c == "rate_limited").count();
    assert_eq!((tried, refused), (5, 35), "{all:?}");
}

#[tokio::test]
async fn a_sign_out_told_to_one_copy_counts_at_the_other_at_once() {
    let [a, b] = copies().await;
    let alice = login(&a.env, "c:alice").await;
    for copy in [&a.env, &b.env] {
        assert_eq!(api(copy, "GET", "/api/v2/me", &alice, None).await.0, 200);
    }
    // Tokens name whole seconds: this one was issued before the sign-out.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let gone = deliver(
        &a.env,
        "membership.access_removed",
        json!({"uuid": uuid("c:alice"), "id": "c:alice"}),
    )
    .await;
    assert_eq!(gone, 204);
    assert_eq!(api(&b.env, "GET", "/api/v2/me", &alice, None).await.0, 401);
    assert_eq!(api(&a.env, "GET", "/api/v2/me", &alice, None).await.0, 401);
}

#[tokio::test]
async fn timed_work_happens_once_and_moves_when_its_copy_stops() {
    let [mut a, mut b] = copies().await;
    let (id, credential, chef) = computer(&a.env).await;
    let mut device = Device::connect(&b.env, &credential, hello(DeviceOs::Macos, "1.1.0"), Script::default()).await;
    let ends = async |env: &Env, s: &str| -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM extend.activity WHERE session_id = $1 AND action = 'session_ended'")
            .bind(s)
            .fetch_one(&env.pool)
            .await
            .unwrap()
    };
    for round in 0..2 {
        let s = start_session(&a.env, &chef, &id).await;
        sqlx::query("UPDATE extend.sessions SET idle_ends_at = now() WHERE session_id = $1")
            .bind(&s)
            .execute(&a.env.pool)
            .await
            .unwrap();
        a.env.state.hub.look_for_work().await;
        device.wait("session_ended").await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(ends(&a.env, &s).await, 1, "round {round}");
        let leader: Uuid = sqlx::query_scalar("SELECT copy_id FROM extend_global.leases WHERE name = 'timed-work'")
            .fetch_one(&a.env.pool)
            .await
            .unwrap();
        if round == 0 {
            // The other one takes over at once, not after the lease ran out.
            let (leading, other) = if leader == a.env.state.hub.copy_id {
                (&mut a, b.env.state.hub.copy_id)
            } else {
                (&mut b, a.env.state.hub.copy_id)
            };
            // Keep both able to serve: only the lease moves.
            leading.stop();
            let pool = leading.env.pool.clone();
            eventually("the other copy leads", || async {
                sqlx::query_scalar::<_, Uuid>("SELECT copy_id FROM extend_global.leases WHERE name = 'timed-work'")
                    .fetch_optional(&pool)
                    .await
                    .unwrap()
                    == Some(other)
            })
            .await;
            let left = if other == b.env.state.hub.copy_id { &b } else { &a };
            device = Device::connect(
                &left.env,
                &credential,
                hello(DeviceOs::Macos, "1.1.0"),
                Script::default(),
            )
            .await;
            let s = start_session(&left.env, &chef, &id).await;
            sqlx::query("UPDATE extend.sessions SET idle_ends_at = now() WHERE session_id = $1")
                .bind(&s)
                .execute(&left.env.pool)
                .await
                .unwrap();
            left.env.state.hub.look_for_work().await;
            device.wait("session_ended").await;
            // As above: the entry is written right after the device heard it, and must not come twice.
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(ends(&left.env, &s).await, 1);
            return;
        }
    }
}

// ───────────────────────────── The hub alone ─────────────────────────────

async fn hub() -> (Hub, sqlx::PgPool) {
    let (url, _) = database("hub").await;
    let pool = extend_service::db::connect(&url).await.unwrap();
    extend_service::migrate(&pool).await.unwrap();
    (Hub::new(pool.clone(), None), pool)
}

fn report(online: bool) -> AttachedState {
    AttachedState {
        online,
        ..Default::default()
    }
}

#[tokio::test]
async fn attached_reports_follow_the_host_connection_generation() {
    let (hub, _) = hub().await;
    let host = ("extend".into(), "host".into());
    let child = ("extend".into(), "child".into());
    let (old, _old_rx, _) = hub.register(host.clone()).await.unwrap();
    assert!(hub.set_attached(&host, old, child.clone(), report(true)).await);
    assert!(hub.attached(&host, &child).unwrap().online);

    let (current, _current_rx, _) = hub.register(host.clone()).await.unwrap();
    assert!(hub.attached(&host, &child).is_none());
    assert!(!hub.set_attached(&host, old, child.clone(), report(true)).await);
    assert!(hub.attached(&host, &child).is_none());
    assert!(hub.set_attached(&host, current, child.clone(), report(false)).await);
    assert!(!hub.set_attached(&host, old, child.clone(), report(true)).await);
    assert!(!hub.attached(&host, &child).unwrap().online);

    assert!(hub.set_attached(&host, current, child.clone(), report(true)).await);
    assert!(!hub.unregister(&host, old).await);
    assert!(hub.attached(&host, &child).unwrap().online);
    assert!(hub.unregister(&host, current).await);
    assert!(hub.attached(&host, &child).is_none());
    assert!(!hub.set_attached(&host, current, child, report(true)).await);
}

#[tokio::test]
async fn attached_reports_are_isolated_by_host_and_world() {
    let (hub, _) = hub().await;
    let host = ("extend".into(), "host".into());
    let other_host = ("extend".into(), "other-host".into());
    let test_host = ("extend_test_a".into(), "host".into());
    let child = ("extend".into(), "child".into());
    let test_child = ("extend_test_a".into(), "child".into());
    let (id, _rx, _) = hub.register(host.clone()).await.unwrap();
    let (other_id, _other_rx, _) = hub.register(other_host.clone()).await.unwrap();
    let (test_id, _test_rx, _) = hub.register(test_host.clone()).await.unwrap();
    assert!(hub.set_attached(&host, id, child.clone(), report(true)).await);
    assert!(hub.attached(&other_host, &child).is_none());
    assert!(hub.attached(&test_host, &test_child).is_none());
    assert!(hub.attached(&host, &test_child).is_none());
    assert!(!hub.set_attached(&other_host, id, child.clone(), report(true)).await);
    assert!(
        hub.set_attached(&other_host, other_id, child.clone(), report(false))
            .await
    );
    assert!(
        hub.set_attached(&test_host, test_id, test_child.clone(), report(true))
            .await
    );
    assert!(!hub.attached(&other_host, &child).unwrap().online);
    assert!(hub.attached(&host, &child).unwrap().online);
    hub.disconnect(&host).await;
    assert!(hub.attached(&host, &child).is_none());
    assert!(hub.attached(&test_host, &test_child).unwrap().online);
    assert!(!hub.attached(&other_host, &child).unwrap().online);
}

/// What passes between copies can't be read in the database, and a frame for another key's holder
/// is never handed over.
#[tokio::test]
async fn frames_between_copies_are_sealed_and_kept_out_of_the_log_of_the_database() {
    let (one, pool) = hub().await;
    let other = Hub::new(pool.clone(), None);
    let key = ("extend".to_owned(), "dev".to_owned());
    sqlx::query(
        "INSERT INTO extend_global.copies (copy_id, beat_at, stopping) VALUES ($1, now(), false), ($2, now(), false)",
    )
    .bind(one.copy_id)
    .bind(other.copy_id)
    .execute(&pool)
    .await
    .unwrap();
    let (_, mut rx, _) = other.register(key.clone()).await.unwrap();
    let secret = "a-credential-nobody-may-see";
    let frame = |s: &str| ServiceFrame::SessionEnded {
        target: None,
        session_id: extend_protocol::SessionId::from_parts(0, 3),
        reason: EndReason::parse(s).unwrap_or(EndReason::IdleTimeout),
    };
    assert!(
        one.send(
            &key,
            ServiceFrame::Credential {
                device_credential: secret.to_owned().into()
            }
        )
        .await
    );
    assert!(one.send(&key, frame("idle_timeout")).await);
    let rows: Vec<(Vec<u8>, String)> = sqlx::query_as(
        "SELECT sealed, (SELECT relpersistence::text FROM pg_class WHERE oid = 'extend_global.relay'::regclass) FROM extend_global.relay ORDER BY frame_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    for (sealed, kept) in &rows {
        assert!(
            !sealed.windows(secret.len()).any(|w| w == secret.as_bytes()),
            "readable"
        );
        assert!(!String::from_utf8_lossy(sealed).contains("credential"), "readable");
        assert_eq!(kept, "u", "UNLOGGED: never in a backup or a replica");
    }
    other.read_relay().await.unwrap();
    // In order, once, and gone from the table.
    assert!(
        matches!(rx.try_recv(), Ok(Out::Frame(ServiceFrame::Credential { device_credential })) if device_credential.expose() == secret)
    );
    assert!(matches!(
        rx.try_recv(),
        Ok(Out::Frame(ServiceFrame::SessionEnded { .. }))
    ));
    other.read_relay().await.unwrap();
    assert!(rx.try_recv().is_err());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM extend_global.relay")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_report_whose_mail_failed_is_mailed_by_the_timed_work() {
    let state = state_only().await;
    let world = extend_service::db::World::production();
    let (due, old) = (Uuid::now_v7(), Uuid::now_v7());
    for id in [due, old] {
        sqlx::query(
            "INSERT INTO extend.reports (report_id, member_id, message, client_version, notification)
             VALUES ($1, 'someone', 'it broke', '4.2.0', 'queued')",
        )
        .bind(id)
        .execute(&state.pool)
        .await
        .unwrap();
    }
    sqlx::query("INSERT INTO extend_global.report_mails (report_id, shown, next_at) VALUES ($1, 'c:alice', now())")
        .bind(due)
        .execute(&state.pool)
        .await
        .unwrap();
    // No Postmark token here, so every try fails. A report from before this table is left alone.
    for tries in 1..=3 {
        extend_service::routes::ops::mail_again(&state, &world).await.unwrap();
        // Not due again yet: nothing happens.
        extend_service::routes::ops::mail_again(&state, &world).await.unwrap();
        let left: Vec<(Uuid, i32)> = sqlx::query_as("SELECT report_id, tries FROM extend_global.report_mails")
            .fetch_all(&state.pool)
            .await
            .unwrap();
        assert_eq!(left, if tries < 3 { vec![(due, tries)] } else { vec![] });
        sqlx::query("UPDATE extend_global.report_mails SET next_at = now()")
            .execute(&state.pool)
            .await
            .unwrap();
    }
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM extend.reports")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(stored, 2, "the reports themselves stay");
}

/// A device that left a stopping copy was last seen then, however long that copy ran on for others.
/// Only when a copy died without a goodbye does its own last sign of life count.
#[tokio::test]
async fn a_device_was_last_seen_when_it_left_and_not_when_its_copy_ended() {
    let env = start().await;
    let alice = login(&env, "c:alice").await;
    for (said_goodbye, seen_ago) in [(true, 40.0), (false, 30.0)] {
        let (device, _) = pair(&env, &alice, DeviceOs::Macos, "Mac", &[]).await;
        let copy = Uuid::now_v7();
        sqlx::query("UPDATE extend.devices SET last_seen_at = now() - interval '40 seconds' WHERE device_id = $1")
            .bind(&device)
            .execute(&env.pool)
            .await
            .unwrap();
        sqlx::query(
            "WITH gone AS (
                 INSERT INTO extend_global.copies (copy_id, beat_at, stopping) VALUES ($1, now() - interval '30 seconds', $3))
             INSERT INTO extend_global.connections (world, device_id, conn_id, copy_id, left_at)
             VALUES ('extend', $2, nextval('extend_global.connection_ids'), $1, CASE WHEN $3 THEN now() - interval '40 seconds' END)",
        )
        .bind(copy)
        .bind(&device)
        .bind(said_goodbye)
        .execute(&env.pool)
        .await
        .unwrap();
        eventually("the copy that is gone holds no connection", || async {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM extend_global.connections WHERE copy_id = $1")
                .bind(copy)
                .fetch_one(&env.pool)
                .await
                .unwrap()
                == 0
        })
        .await;
        let ago: f64 = sqlx::query_scalar(
            "SELECT extract(epoch FROM (SELECT beat_at FROM extend_global.copies WHERE copy_id = $2) + interval '30 seconds' - last_seen_at)::float8
               FROM extend.devices WHERE device_id = $1",
        )
        .bind(&device)
        .bind(copy)
        .fetch_one(&env.pool)
        .await
        .unwrap();
        assert!(
            (ago - seen_ago).abs() < 2.0,
            "goodbye {said_goodbye}: last seen {ago} s before"
        );
    }
}
