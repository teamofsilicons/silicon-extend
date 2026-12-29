//! Nothing that was saved gets lost: not when the only copy is stopped or killed in the middle of
//! work and starts again with nothing kept, and not on the way from 4.2.0 to this version and back.

use std::collections::BTreeMap;

use super::*;

/// What somebody saved, and how the API shows it.
struct Saved {
    device: String,
    key: String,
    session: String,
    /// A pairing screen that waits: its enrollment, its secret and its code.
    waiting: (String, String, String),
    files: Vec<String>,
    /// The device's history, in the database: the API shows it in pages.
    history: Vec<Uuid>,
    /// (whose sign-in, path) and the answer.
    shown: Vec<(&'static str, String, Value)>,
}

fn data(kind: &str, data: Value) -> Option<Value> {
    Some(json!({"type": kind, "data": data}))
}

fn text(v: &Value) -> anyhow::Result<String> {
    Ok(v.as_str().with_context(|| format!("a text, not {v}"))?.to_owned())
}

/// A call that has to go well.
async fn must(t: &Test, who: &str, method: &str, path: &str, body: Option<Value>) -> anyhow::Result<Value> {
    let (status, answer) = t.api(0, method, path, &t.token(who)?, body).await?;
    ensure!(
        (200..300).contains(&status),
        "{who} {method} {path}: {status} {}",
        hidden(&answer)
    );
    Ok(answer)
}

/// The same without a person: a device's own calls.
async fn must_as(t: &Test, auth: &str, method: &str, path: &str, body: Option<Value>) -> anyhow::Result<Value> {
    let (status, answer) = call(&t.http, &t.copies[0], method, path, auth, body).await?;
    ensure!(
        (200..300).contains(&status),
        "{method} {path}: {status} {}",
        hidden(&answer)
    );
    Ok(answer)
}

async fn enroll(t: &Test) -> anyhow::Result<(String, String, String)> {
    let e = must_as(
        t,
        "",
        "POST",
        "/api/v1/enrollments",
        data("enrollment", json!({"os": "macos", "app_version": "1.2.0"})),
    )
    .await?;
    let secret = format!("Extend-Enrollment {}", text(&e["data"]["enrollment_secret"])?);
    Ok((
        text(&e["data"]["enrollment_id"])?,
        secret,
        text(&e["data"]["pairing_code"])?,
    ))
}

/// Sends a small file from the device; its id.
async fn a_file(t: &Test, session: &str) -> anyhow::Result<String> {
    let path = format!("/api/v2/sessions/{session}/commands");
    let r = must(
        t,
        "si:chef",
        "POST",
        &path,
        Some(command("screenshot", &["0".into(), "70000".into()])),
    )
    .await?;
    text(&r["data"]["files"][0]["file_id"])
}

/// Pairs what shows this code, and lets it connect; its id and its key.
async fn pair(
    t: &Test,
    app: &Arc<Device>,
    who: &str,
    mut claim: Value,
    (enrollment, secret, code): (String, String, String),
) -> anyhow::Result<(String, String)> {
    claim["pairing_code"] = json!(code);
    let paired = must(t, who, "POST", "/api/v2/pairings", data("pairing", claim)).await?;
    let state = must_as(t, &secret, "GET", &format!("/api/v1/enrollments/{enrollment}"), None).await?;
    let key = text(&state["data"]["device_credential"])?;
    tokio::spawn(super::device(
        app.clone(),
        t.copies.clone(),
        Balancer::both(),
        key.clone(),
        t.http.clone(),
    ));
    app.connected().await?;
    Ok((text(&paired["data"]["device_id"])?, key))
}

/// Pairs a device and uses it, so that most tables have something in them.
async fn fill(t: &Test, device_app: &Arc<Device>) -> anyhow::Result<Saved> {
    let claim = json!({"name": "Mac", "silicon_ids": ["si:chef"]});
    let (device, key) = pair(t, device_app, "c:alice", claim, enroll(t).await?).await?;

    let of = format!("/api/v2/devices/{device}");
    must(
        t,
        "c:alice",
        "PATCH",
        &of,
        data("device", json!({"name": "Alice's Mac", "pair_ttl_days": 30})),
    )
    .await?;
    must(t, "c:alice", "PUT", &format!("{of}/access/si:sous"), None).await?;
    must(
        t,
        "c:alice",
        "PUT",
        "/api/v2/contacts/connection",
        data("connection", json!({"enabled": true})),
    )
    .await?;
    let old = must(
        t,
        "si:chef",
        "POST",
        "/api/v2/sessions",
        data("session", json!({"device_id": device})),
    )
    .await?;
    let old = text(&old["data"]["session_id"])?;
    a_file(t, &old).await?;
    must(t, "si:chef", "POST", &format!("/api/v2/sessions/{old}/end"), None).await?;
    let s = must(
        t,
        "si:chef",
        "POST",
        "/api/v2/sessions",
        data("session", json!({"device_id": device})),
    )
    .await?;
    let session = text(&s["data"]["session_id"])?;
    let files = vec![a_file(t, &session).await?, a_file(t, &session).await?];
    must(t, "si:chef", "POST", &format!("/api/v2/files/{}/keep", files[0]), None).await?;
    let reason = json!({"reason": "Five minutes, please."});
    must(t, "si:sous", "POST", &format!("{of}/requests"), data("request", reason)).await?;

    let mut saved = Saved {
        waiting: enroll(t).await?,
        shown: Vec::new(),
        history: Vec::new(),
        device,
        key,
        session,
        files,
    };
    saved.look(t).await?;
    Ok(saved)
}

async fn history(t: &Test) -> anyhow::Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar("SELECT id FROM extend.activity")
        .fetch_all(&t.db())
        .await?)
}

/// What changes by itself while nothing is lost.
const MOVES: &[&str] = &[
    "online",
    "last_seen_at",
    "awake",
    "sleep_state",
    "idle_ends_at",
    "last_activity_at",
    "last_used_at",
    "pair_expires_at",
    "version",
    "next_cursor",
];

/// A session can end or receive commands while the restart rounds are in progress. Its identity
/// and row must remain, while these lifecycle fields are expected to move.
const SESSION_MOVES: &[&str] = &["command_count", "last_command_at"];

/// Whether everything in `before` is still in `now`, which may have more. The first difference.
fn missing(at: &str, before: &Value, now: &Value) -> Option<String> {
    match (before, now) {
        (Value::Object(b), Value::Object(n)) => {
            let moves = if b.contains_key("session_id") {
                SESSION_MOVES
            } else {
                MOVES
            };
            b.iter()
                .filter(|(k, _)| !MOVES.contains(&k.as_str()) && !moves.contains(&k.as_str()))
                .find_map(|(k, v)| match n.get(k) {
                    Some(now) => missing(&format!("{at}.{k}"), v, now),
                    None if v.is_null() => None,
                    None => Some(format!("{at}.{k} is gone, it was {v}")),
                })
        }
        (Value::Array(b), Value::Array(n)) => b.iter().enumerate().find_map(|(i, v)| {
            let there = n.iter().any(|now| missing("", v, now).is_none());
            (!there).then(|| format!("{at}[{i}] is gone: {v}; there is {now}"))
        }),
        _ if before == now => None,
        _ => Some(format!("{at} was {before} and is {now}")),
    }
}

impl Saved {
    /// Writes down how the API shows everything now.
    async fn look(&mut self, t: &Test) -> anyhow::Result<()> {
        let of = format!("/api/v2/devices/{}", self.device);
        let mut paths = vec![
            ("c:alice", of.clone()),
            ("c:alice", format!("{of}/access")),
            ("c:alice", format!("{of}/setup")),
            ("c:alice", format!("{of}/requests")),
            ("c:alice", "/api/v2/devices".into()),
            ("c:alice", "/api/v2/silicons".into()),
            ("c:alice", "/api/v2/silicons/si:chef/grants".into()),
            ("c:alice", "/api/v2/contacts/connection".into()),
            ("si:chef", "/api/v2/devices".into()),
            ("si:chef", "/api/v2/sessions".into()),
            ("si:chef", format!("/api/v2/sessions/{}", self.session)),
            ("si:chef", "/api/v2/files?limit=100".into()),
            ("si:sous", "/api/v2/requests".into()),
        ];
        paths.extend(self.files.iter().map(|f| ("si:chef", format!("/api/v2/files/{f}"))));
        self.history = history(t).await?;
        self.shown.clear();
        for (who, path) in paths {
            let answer = must(t, who, "GET", &path, None).await?;
            self.shown.push((who, path, answer));
        }
        Ok(())
    }

    /// Everything is there as it was; the device works again with the key it had.
    async fn still_there(&self, t: &Test, d: &Device) -> anyhow::Result<()> {
        d.connected().await?;
        for (who, path, before) in &self.shown {
            let now = must(t, who, "GET", path, None).await?;
            if let Some(lost) = missing("", before, &now) {
                anyhow::bail!("{who} GET {path}: {lost}");
            }
        }
        let now: std::collections::HashSet<Uuid> = history(t).await?.into_iter().collect();
        let lost = self.history.iter().filter(|id| !now.contains(id)).count();
        ensure!(
            !self.history.is_empty() && lost == 0,
            "{lost} entries of the history are gone"
        );
        for file in &self.files {
            let r = t
                .http
                .get(format!("{}/api/v2/files/{file}/content", t.copies[0]))
                .bearer_auth(t.token("si:chef")?)
                .send()
                .await?;
            ensure!(r.status().as_u16() == 200, "the bytes of file {file}: {}", r.status());
            ensure!(r.bytes().await?.len() == 70000, "file {file} has another length");
        }
        let (id, secret, code) = &self.waiting;
        let screen = must_as(t, secret, "GET", &format!("/api/v1/enrollments/{id}"), None).await?;
        ensure!(
            screen["data"]["pairing_code"] == **code,
            "the pairing screen that waits: {screen}"
        );
        let own = must_as(t, &d.signs_in(&self.key), "GET", "/api/v1/device", None).await?;
        ensure!(own["data"]["device_id"] == *self.device, "the device's own view: {own}");
        ensure!(
            d.bad.lock().unwrap().is_empty() && !d.closed.lock().unwrap().iter().any(|c| [4401, 4409].contains(c)),
            "the device was told {:?}, and closed with {:?}",
            d.bad.lock().unwrap(),
            d.closed.lock().unwrap()
        );
        let path = format!("/api/v2/sessions/{}/commands", self.session);
        let r = must(t, "si:chef", "POST", &path, Some(command("wait", &["0".into()]))).await?;
        ensure!(r["data"]["ok"] == true, "a command in the same session: {r}");
        let ran = d.ran.lock().unwrap().clone();
        let mut once = ran.clone();
        once.sort();
        once.dedup();
        ensure!(once.len() == ran.len(), "a command ran twice");
        Ok(())
    }
}

/// Work that goes on until the server is gone. Everything it was told was saved is written down.
#[derive(Default)]
struct Work {
    names: Mutex<Vec<String>>,
    files: Mutex<Vec<String>>,
    commands: AtomicUsize,
    /// Answers that were neither good nor "not now".
    failed: Mutex<Vec<String>>,
}

/// A refusal before the server took the request: it isn't there, or says it is stopping.
fn not_taken(r: &anyhow::Result<(u16, Value)>) -> bool {
    match r {
        Ok((status, _)) => *status == 503,
        Err(e) => e
            .downcast_ref::<reqwest::Error>()
            .is_some_and(reqwest::Error::is_connect),
    }
}

async fn work(
    t: &Arc<Test>,
    saved: &Saved,
    w: &Arc<Work>,
    commands_too: bool,
) -> anyhow::Result<Vec<tokio::task::JoinHandle<()>>> {
    let (alice, chef) = (t.token("c:alice")?, t.token("si:chef")?);
    let device = format!("/api/v2/devices/{}", saved.device);
    let commands = format!("/api/v2/sessions/{}/commands", saved.session);
    let names = {
        let (t, w) = (t.clone(), w.clone());
        tokio::spawn(async move {
            for n in 0.. {
                let name = format!("Mac {n}");
                let r = t
                    .api(0, "PATCH", &device, &alice, data("device", json!({"name": name})))
                    .await;
                match &r {
                    Ok((200, _)) => {
                        w.names.lock().unwrap().push(name);
                        tokio::time::sleep(Duration::from_millis(150)).await;
                    }
                    _ => {
                        // It may have been saved, or not.
                        w.names.lock().unwrap().push(format!("?{name}"));
                        if !not_taken(&r) {
                            w.failed.lock().unwrap().push(format!("renaming: {r:?}"));
                        }
                        break;
                    }
                }
            }
        })
    };
    if !commands_too {
        return Ok(vec![names]);
    }
    let runs = {
        let (t, w) = (t.clone(), w.clone());
        tokio::spawn(async move {
            for n in 0usize.. {
                let what = if n % 3 == 0 {
                    command("screenshot", &["0".into(), "70000".into()])
                } else {
                    command("wait", &["5".into()])
                };
                let r = t.api(0, "POST", &commands, &chef, Some(what)).await;
                match &r {
                    Ok((200, a)) if a["data"]["ok"] == true => {
                        w.commands.fetch_add(1, Ordering::SeqCst);
                        if let Some(id) = a["data"]["files"][0]["file_id"].as_str() {
                            w.files.lock().unwrap().push(id.to_owned());
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    _ => {
                        if !not_taken(&r) {
                            w.failed.lock().unwrap().push(format!("a command: {r:?}"));
                        }
                        break;
                    }
                }
            }
        })
    };
    Ok(vec![names, runs])
}

/// What was going on when the server was stopped or killed.
#[derive(Clone, Copy, PartialEq)]
enum During {
    SmallWork,
    Command,
    Upload,
    /// A command that takes longer than a stopping server may wait.
    LongCommand,
}

pub async fn restart(t: &Arc<Test>) -> anyhow::Result<()> {
    t.ask("start 1").await?;
    t.until_ready(0).await?;
    let d = Device::new(None);
    let mut saved = fill(t, &d).await?;
    for (how, during, what) in [
        ("term", During::SmallWork, "SIGTERM in the middle of work"),
        (
            "term",
            During::LongCommand,
            "SIGTERM during a command that takes too long",
        ),
        ("kill", During::Command, "SIGKILL during a command and the timed work"),
        ("kill", During::Upload, "SIGKILL during an upload"),
    ] {
        round(t, &d, &mut saved, how, during)
            .await
            .with_context(|| what.to_owned())?;
        passed(&format!(
            "{what}, then a start with nothing kept: everything saved is there, nothing happened twice, and the device is back with its old key"
        ));
    }
    Ok(())
}

async fn round(t: &Arc<Test>, d: &Arc<Device>, saved: &mut Saved, how: &str, during: During) -> anyhow::Result<()> {
    let gently = how == "term";
    let w = Arc::new(Work::default());
    let answered = "SELECT count(*) FROM extend.activity WHERE session_id = $1 AND command IS NOT NULL";
    let before: i64 = sqlx::query_scalar(answered)
        .bind(&saved.session)
        .fetch_one(&t.db())
        .await?;

    // Files that are due to be deleted, and a bug report whose mail has to go out again.
    let mut due = Vec::new();
    let mails = t.s.counted.mails.load(Ordering::SeqCst);
    let deleted = t.s.counted.trashed.lock().unwrap().len();
    if during == During::Command {
        for _ in 0..12 {
            due.push(a_file(t, &saved.session).await?);
        }
        a_mail_that_waits(t).await?;
        t.s.slow.store(true, Ordering::SeqCst);
        let ids: Vec<Uuid> = due.iter().map(|id| id.parse()).collect::<Result<_, _>>()?;
        sqlx::query("UPDATE extend.files SET self_destruct_at = now() - interval '1 hour' WHERE file_id = ANY($1)")
            .bind(&ids)
            .execute(&t.db())
            .await?;
        sqlx::query("UPDATE extend_global.report_mails SET next_at = now() - interval '1 hour'")
            .execute(&t.db())
            .await?;
    }

    let going = work(t, saved, &w, during == During::SmallWork).await?;
    let long = match during {
        During::SmallWork => None,
        During::LongCommand => Some(command("wait", &["45000".into()])),
        // The timed work looks once a minute, and the command must still run then.
        During::Command => Some(command("wait", &["120000".into()])),
        During::Upload => Some(command("screenshot", &["0".into(), HUGE.to_string()])),
    };
    let long = if let Some(command) = long {
        let ran = d.ran.lock().unwrap().len();
        let (t2, path, chef) = (
            t.clone(),
            format!("/api/v2/sessions/{}/commands", saved.session),
            t.token("si:chef")?,
        );
        let asked = tokio::spawn(async move { t2.api(0, "POST", &path, &chef, Some(command)).await });
        eventually("the command runs", Duration::from_secs(10), async || {
            d.ran.lock().unwrap().len() > ran
        })
        .await?;
        let cut_id: Uuid = d.ran.lock().unwrap()[ran].parse()?;
        Some((asked, cut_id))
    } else {
        None
    };
    match during {
        During::SmallWork => tokio::time::sleep(Duration::from_secs(4)).await,
        // In the middle of deleting: some are gone, some are not.
        During::Command => {
            sqlx::query("SELECT pg_notify('extend_all', 'work')")
                .execute(&t.db())
                .await?;
            eventually("the timed work deletes files", Duration::from_secs(60), async || {
                t.s.counted.trashed.lock().unwrap().len() >= deleted + 4
            })
            .await?;
        }
        During::Upload | During::LongCommand => tokio::time::sleep(Duration::from_millis(400)).await,
    }

    let at = Instant::now();
    t.ask(&format!("{how} 1")).await?;
    for g in going {
        g.await?;
    }
    let cut_id = if let Some((asked, cut_id)) = long {
        let answer = asked.await?;
        ensure!(
            !matches!(&answer, Ok((200, _))),
            "a command that was cut off was answered as if it went well: {answer:?}"
        );
        Some(cut_id)
    } else {
        None
    };
    t.ask(if gently { "gone 1" } else { "dead 1" }).await?;
    let gone = at.elapsed();
    // 20 s for commands in this test (deploy/pods/run.sh), 5 for the timed work.
    ensure!(gone < Duration::from_secs(27), "it took {gone:?} to stop");
    let cut = t.s.counted.trashed.lock().unwrap().len() - deleted;
    if during == During::Command {
        ensure!(cut < due.len(), "all files were deleted before the end came");
    }
    t.s.slow.store(false, Ordering::SeqCst);
    t.ask("start 1").await?;
    t.until_ready(0).await?;
    println!("     gone after {gone:?}, ready again after {:?}", at.elapsed());

    // What was answered is saved: names, files, and what ran.
    let (names, files, ran) = (
        w.names.lock().unwrap().clone(),
        w.files.lock().unwrap().clone(),
        w.commands.load(Ordering::SeqCst),
    );
    ensure!(names.len() > 2, "too little work: {names:?}");
    if during == During::SmallWork {
        ensure!(files.len() > 2 && ran > 5, "too little work: {files:?} {ran}");
    }
    if gently {
        let failed = w.failed.lock().unwrap();
        ensure!(
            failed.is_empty(),
            "a request that was taken wasn't answered: {failed:?}"
        );
    }
    let shown = must(t, "c:alice", "GET", &format!("/api/v2/devices/{}", saved.device), None).await?;
    let name = text(&shown["data"]["name"])?;
    let known: Vec<&str> = names.iter().rev().take(2).map(|n| n.trim_start_matches('?')).collect();
    ensure!(
        known.contains(&name.as_str()),
        "the name is {name:?}, the last ones saved were {known:?}"
    );
    let now: i64 = sqlx::query_scalar(answered)
        .bind(&saved.session)
        .fetch_one(&t.db())
        .await?;
    let ran = ran + due.len();
    ensure!(
        now - before >= ran as i64,
        "{ran} commands were answered, {} are in the log",
        now - before
    );
    println!(
        "     {} names, {} files and {ran} commands were saved in the middle of it",
        names.len(),
        files.len()
    );

    if during == During::Command {
        // The rest is deleted now, each file once: the one that was cut off is asked for with the same id.
        eventually("the rest of the files", Duration::from_secs(75), async || {
            t.s.counted.trashed.lock().unwrap().len() == deleted + due.len()
                && t.s.counted.mails.load(Ordering::SeqCst) == mails + 1
        })
        .await?;
        tokio::time::sleep(Duration::from_secs(3)).await;
        let again: usize = t.s.counted.trashed.lock().unwrap().values().map(|n| n - 1).sum();
        let mailed = t.s.counted.mails.load(Ordering::SeqCst) - mails;
        ensure!(again <= 1 && mailed == 1, "{again} deletions repeated, {mailed} mails");
        let path = format!("/api/v2/files/{}", due[0]);
        let (status, _) = t.api(0, "GET", &path, &t.token("si:chef")?, None).await?;
        ensure!(status == 404, "a deleted file still shows: {status}");
        println!(
            "     {cut} of {} files were deleted before the end, the rest after it, {again} asked for again with the same id; 1 mail",
            due.len()
        );
    }
    saved.files.extend(files);
    // The name is the one thing the work changed on purpose.
    let device = saved.device.clone();
    for (_, _, before) in &mut saved.shown {
        rename(before, &device, &name);
    }
    saved.still_there(t, d).await?;
    if during == During::Upload {
        // Only that a file was announced is left in the database, and goes once nobody can be sending it any
        // more. What S3 has of it is removed by the bucket's own rule (deploy/pods/README.md).
        let cut_id = cut_id.context("the upload command had no id")?;
        let (reserved, received): (i64, i64) = sqlx::query_as(
            "SELECT count(*), count(*) FILTER (WHERE received) FROM extend.uploads WHERE command_id = $1",
        )
        .bind(cut_id)
        .fetch_one(&t.db())
        .await?;
        ensure!(
            (reserved, received) == (4, 0),
            "the cut-off command reserved {reserved} uploads, {received} were received"
        );
        let n =
            sqlx::query("UPDATE extend.uploads SET expires_at = now() - interval '20 minutes' WHERE command_id = $1")
                .bind(cut_id)
                .execute(&t.db())
                .await?
                .rows_affected();
        ensure!(n == 4, "{n} uploads were cut off, not 4");
        eventually(
            "the rest of the upload is deleted",
            Duration::from_secs(75),
            async || {
                let left: Result<i64, _> =
                    sqlx::query_scalar("SELECT count(*) FROM extend.uploads WHERE command_id = $1")
                        .bind(cut_id)
                        .fetch_one(&t.db())
                        .await;
                left.is_ok_and(|n| n == 0)
            },
        )
        .await?;
    }
    eventually(
        "nothing is left between the copies and no file is in transit",
        Duration::from_secs(120),
        async || {
            let counts: Result<(i64, i64), _> = sqlx::query_as(
                "SELECT (SELECT count(*) FROM extend_global.relay), (SELECT count(*) FROM extend_global.upload_objects)",
            )
            .fetch_one(&t.db())
            .await;
            counts.is_ok_and(|counts| counts == (0, 0))
        },
    )
    .await?;
    saved.waiting = enroll(t).await?;
    saved.look(t).await
}

/// A bug report that Postmark didn't take when it was sent.
async fn a_mail_that_waits(t: &Test) -> anyhow::Result<()> {
    t.s.mail_down.store(true, Ordering::SeqCst);
    let report = json!({"message": "A test.", "client_version": "4.2.0"});
    let r = must(t, "c:alice", "POST", "/api/v2/reports", data("report", report)).await?;
    t.s.mail_down.store(false, Ordering::SeqCst);
    ensure!(r["data"]["notification"] == "queued", "{r}");
    Ok(())
}

/// Files, a proof, a Ting and a mail are due, and a copy with made-up secrets starts.
pub async fn practice_copy(t: &Arc<Test>) -> anyhow::Result<()> {
    t.ask("start 1").await?;
    t.until_ready(0).await?;
    let d = Device::new(None);
    let saved = fill(t, &d).await?;
    a_file(t, &saved.session).await?;
    a_mail_that_waits(t).await?;
    d.away.store(true, Ordering::SeqCst);
    t.ask("term 1").await?;
    t.ask("gone 1").await?;
    super::practice(t, &saved.device).await
}

/// The device's name changed: wherever a device is shown, but not a file's own name.
fn rename(v: &mut Value, device: &str, name: &str) {
    match v {
        Value::Object(o) => {
            if o.get("file_id").is_none() && o.get("device_id").is_some_and(|d| d == device) {
                for key in ["name", "device_name"] {
                    if let Some(n) = o.get_mut(key) {
                        *n = json!(name);
                    }
                }
            }
            for v in o.values_mut() {
                rename(v, device, name);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| rename(v, device, name)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renaming_a_device_does_not_change_file_metadata() {
        let mut value = serde_json::json!({
            "items": [
                {"device_id": "d", "name": "old"},
                {"device_id": "d", "file_id": "f", "name": "shot.png"}
            ]
        });
        rename(&mut value, "d", "new");
        assert_eq!(value["items"][0]["name"], "new");
        assert_eq!(value["items"][1]["name"], "shot.png");
    }
}

/// A table's columns, how many rows it has and a checksum of what is in those columns.
type Table = (Vec<String>, i64, String);

/// Every table of Extend, each with `only` the columns it had before when it was there before.
async fn everything(db: &sqlx::PgPool, only: &BTreeMap<String, Table>) -> anyhow::Result<BTreeMap<String, Table>> {
    let found: Vec<(String, Vec<String>)> = sqlx::query_as(
        "SELECT format('%I.%I', table_schema, table_name), array_agg(column_name::text ORDER BY ordinal_position)
           FROM information_schema.columns WHERE table_schema LIKE 'extend%' GROUP BY 1",
    )
    .fetch_all(db)
    .await?;
    let mut all = BTreeMap::new();
    for (name, columns) in found {
        let columns = only.get(&name).map_or(columns, |t| t.0.clone());
        let list: Vec<String> = columns.iter().map(|c| format!("\"{c}\"")).collect();
        let sql = format!(
            "SELECT count(*), COALESCE(md5(string_agg(r::text, '|' ORDER BY r::text COLLATE \"C\")), '')
               FROM (SELECT {} FROM {name}) r",
            list.join(", ")
        );
        let (rows, sum): (i64, String) = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .fetch_one(db)
            .await
            .with_context(|| format!("reading {name}: a column of it is gone?"))?;
        all.insert(name, (columns, rows, sum));
    }
    Ok(all)
}

/// A table of `before` that isn't the same in `now`.
fn changed(before: &BTreeMap<String, Table>, now: &BTreeMap<String, Table>) -> Vec<String> {
    before
        .iter()
        .filter(|(name, (_, rows, sum))| now.get(*name).is_none_or(|(_, r, s)| (r, s) != (rows, sum)))
        .map(|(name, (_, rows, _))| format!("{name} ({rows} rows, now {:?})", now.get(name).map(|t| t.1)))
        .collect()
}

/// Copies the whole database to the other Postgres, and uses that one: `over` to the new one, `back` to the old one.
async fn moved(t: &Test, way: &str) -> anyhow::Result<()> {
    let before = everything(&t.db(), &BTreeMap::new()).await?;
    t.ask(&format!("move {way}")).await?;
    t.uses(if way == "over" {
        "EXTEND_DATABASE_URL"
    } else {
        "OLD_DATABASE_URL"
    })
    .await?;
    let lost = changed(&before, &everything(&t.db(), &before).await?);
    ensure!(lost.is_empty(), "not the same after moving {way}: {lost:?}");
    Ok(())
}

/// A session on this device, a file from it, and the end of the session.
async fn works(t: &Test, who: &str, device: &str) -> anyhow::Result<()> {
    let s = must(
        t,
        who,
        "POST",
        "/api/v2/sessions",
        data("session", json!({"device_id": device})),
    )
    .await?;
    let session = text(&s["data"]["session_id"])?;
    let shot = command("screenshot", &["0".into(), "70000".into()]);
    let r = must(
        t,
        who,
        "POST",
        &format!("/api/v2/sessions/{session}/commands"),
        Some(shot),
    )
    .await?;
    text(&r["data"]["files"][0]["file_id"])?;
    must(t, who, "POST", &format!("/api/v2/sessions/{session}/end"), None).await?;
    Ok(())
}

async fn stopped(t: &Test, devices: &[&Arc<Device>]) -> anyhow::Result<()> {
    for d in devices {
        d.away.store(true, Ordering::SeqCst);
    }
    t.ask("term 1").await?;
    t.ask("dead 1").await
}

pub async fn upgrade(t: &Arc<Test>) -> anyhow::Result<()> {
    // 4.2.0 makes the database, on the Postgres it runs on, and somebody uses it.
    t.uses("OLD_DATABASE_URL").await?;
    t.ask("old 1").await?;
    t.until_ready(0).await?;
    let d = Device::new(None);
    let mut saved = fill(t, &d).await?;
    stopped(t, &[&d]).await?;

    moved(t, "over").await?;
    let before = everything(&t.db(), &BTreeMap::new()).await?;
    let filled = before.values().filter(|t| t.1 > 0).count();
    ensure!(
        before.len() > 15 && filled > 10,
        "{filled} of {} tables have rows",
        before.len()
    );
    passed("4.2.0's database copied to the new Postgres: every table has the same rows with the same content");
    t.ask("migrate").await?;
    let after = everything(&t.db(), &before).await?;
    // The one thing `migrate` writes into an old table: how far the database is.
    let versions = "extend_global.schema_versions";
    let wrong: Vec<String> = changed(&before, &after)
        .into_iter()
        .filter(|c| !c.starts_with(versions))
        .collect();
    ensure!(wrong.is_empty(), "migrate changed {wrong:?}");
    ensure!(after[versions].1 >= before[versions].1, "migrate forgot a version");
    let once = everything(&t.db(), &BTreeMap::new()).await?;
    println!(
        "     {} old tables ({filled} with rows, {} rows in all), {} new ones",
        before.len(),
        before.values().map(|t| t.1).sum::<i64>(),
        once.len() - before.len()
    );
    passed("migrate on a database filled by 4.2.0: every old table has the same rows with the same content");
    t.ask("migrate").await?;
    ensure!(
        once == everything(&t.db(), &BTreeMap::new()).await?,
        "a second migrate changed something"
    );
    passed("a second migrate changes nothing");

    // The old server stopped a day ago, and Alice's pairing had an hour left then.
    let stop = time::OffsetDateTime::now_utc() - time::Duration::days(1);
    let left = "SELECT extract(epoch FROM last_activity_at + make_interval(days => pair_ttl_days) - now())::float8
                  FROM extend.devices WHERE device_id = $1";
    let used_at: time::OffsetDateTime =
        sqlx::query_scalar("SELECT last_activity_at FROM extend.devices WHERE device_id = $1")
            .bind(&saved.device)
            .fetch_one(&t.db())
            .await?;
    sqlx::query(
        "UPDATE extend.devices SET last_activity_at = $2 + interval '1 hour' - make_interval(days => pair_ttl_days)
          WHERE device_id = $1",
    )
    .bind(&saved.device)
    .bind(stop)
    .execute(&t.db())
    .await?;
    let before = everything(&t.db(), &BTreeMap::new()).await?;
    let hours = async || -> anyhow::Result<f64> {
        let s: f64 = sqlx::query_scalar(left).bind(&saved.device).fetch_one(&t.db()).await?;
        Ok(s / 3600.0)
    };
    ensure!(hours().await? < -22.0, "the pairing had not run out");
    t.ask(&format!("pause {}", stamp(stop))).await?;
    let now = hours().await?;
    ensure!((0.9..1.1).contains(&now), "the pairing has {now} hours left, not one");
    let wrong: Vec<String> = changed(&before, &everything(&t.db(), &BTreeMap::new()).await?)
        .into_iter()
        .filter(|c| !c.starts_with("extend.devices "))
        .collect();
    ensure!(wrong.is_empty(), "giving the time back changed {wrong:?}");
    passed("a pairing that ran out while Extend was away gets its time back; 4.2.0's own database is refused");

    // This version on 4.2.0's data. Its first round of timed work ends the pairings that ran out.
    t.ask("start 1").await?;
    t.until_ready(0).await?;
    d.away.store(false, Ordering::SeqCst);
    d.connected().await?;
    timed_work_ran(&t.db()).await?;
    let paired: i64 =
        sqlx::query_scalar("SELECT count(*) FROM extend.devices WHERE device_id = $1 AND removed_at IS NULL")
            .bind(&saved.device)
            .fetch_one(&t.db())
            .await?;
    ensure!(paired == 1, "the pairing ended although it got its time back");
    passed("the server that starts then keeps that pairing");
    // From here on it is compared with what 4.2.0 showed, its days left too.
    sqlx::query("UPDATE extend.devices SET last_activity_at = $2 WHERE device_id = $1")
        .bind(&saved.device)
        .bind(used_at)
        .execute(&t.db())
        .await?;
    saved.still_there(t, &d).await?;
    used(t, &mut saved).await?;
    passed("this version on 4.2.0's data: everything is there, the device connects with its old key and works");

    // What only the new database knows: a device paired here, and keys replaced here. That happens when
    // a session ends on a computer that two people paired.
    let (bobs, new) = (Device::new(None), Device::new(None));
    let more = must_as(t, &d.signs_in(&saved.key), "POST", "/api/v1/device/enrollments", None).await?;
    let more = &more["data"];
    let shows = (
        text(&more["enrollment_id"])?,
        format!("Extend-Enrollment {}", text(&more["enrollment_secret"])?),
        text(&more["pairing_code"])?,
    );
    let (bobs_id, bobs_key) = pair(t, &bobs, "c:bob", json!({"name": "Bob's Mac"}), shows).await?;
    let claim = json!({"name": "Second Mac", "silicon_ids": ["si:sous"]});
    let (new_id, _) = pair(t, &new, "c:alice", claim, enroll(t).await?).await?;
    works(t, "si:sous", &new_id).await?;
    must(
        t,
        "si:chef",
        "POST",
        &format!("/api/v2/sessions/{}/end", saved.session),
        None,
    )
    .await?;
    for (app, id) in [(&d, &saved.device), (&bobs, &bobs_id)] {
        eventually("the key is replaced", Duration::from_secs(15), async || {
            let Some(key) = app.new_key.lock().unwrap().clone() else {
                return false;
            };
            let counts: Option<(Option<String>, Option<String>)> = sqlx::query_as(
                "SELECT credential_digest, next_credential_digest FROM extend.devices WHERE device_id = $1",
            )
            .bind(id)
            .fetch_optional(&t.db())
            .await
            .unwrap_or_default();
            counts == Some((Some(extend_protocol::ids::secret_digest(&key)), None))
        })
        .await?;
    }
    for old in [&saved.key, &bobs_key] {
        let (status, _) = call(
            &t.http,
            &t.copies[0],
            "GET",
            "/api/v1/device",
            &format!("Extend-Device {old}"),
            None,
        )
        .await?;
        ensure!(status == 401, "a key that was replaced still works: {status}");
    }
    let s = data("session", json!({"device_id": saved.device}));
    let s = must(t, "si:chef", "POST", "/api/v2/sessions", s).await?;
    saved.session = text(&s["data"]["session_id"])?;
    used(t, &mut saved).await?;
    let all = [&d, &bobs, &new];
    stopped(t, &all).await?;

    // The way back: the new database is copied back, and 4.2.0 starts on the copy. Then over again.
    for (way, start, what) in [
        ("back", "old 1", "the way back: 4.2.0 on a copy of the new database"),
        ("over", "start 1", "this version again, on what 4.2.0 wrote since"),
    ] {
        moved(t, way).await?;
        if way == "over" {
            t.ask("migrate").await?;
        }
        t.ask(start).await?;
        t.until_ready(0).await?;
        for app in all {
            app.away.store(false, Ordering::SeqCst);
        }
        let step = async {
            for app in all {
                app.connected().await?;
            }
            saved.still_there(t, &d).await?;
            used(t, &mut saved).await?;
            works(t, "si:sous", &new_id).await
        };
        step.await.with_context(|| what.to_owned())?;
        for app in all {
            let closed = app.closed.lock().unwrap().clone();
            ensure!(
                !closed.contains(&4401),
                "a device was told that it isn't paired: {closed:?}"
            );
        }
        stopped(t, &all).await?;
        passed(&format!(
            "{what}: everything is there; a device connects with the key that was replaced, and so does one that was paired later"
        ));
    }
    Ok(())
}

/// Changes a few things, and writes down how everything looks then.
async fn used(t: &Test, saved: &mut Saved) -> anyhow::Result<()> {
    saved.files.push(a_file(t, &saved.session).await?);
    let name = json!({"name": format!("Mac after {} files", saved.files.len())});
    let path = format!("/api/v2/devices/{}", saved.device);
    must(t, "c:alice", "PATCH", &path, data("device", name)).await?;
    saved.look(t).await
}
