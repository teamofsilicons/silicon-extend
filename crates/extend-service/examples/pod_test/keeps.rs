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
    ensure!((200..300).contains(&status), "{who} {method} {path}: {status} {answer}");
    Ok(answer)
}

/// The same without a person: a device's own calls.
async fn must_as(t: &Test, auth: &str, method: &str, path: &str, body: Option<Value>) -> anyhow::Result<Value> {
    let (status, answer) = call(&t.http, &t.copies[0], method, path, auth, body).await?;
    ensure!((200..300).contains(&status), "{method} {path}: {status} {answer}");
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

/// Pairs a device and uses it, so that most tables have something in them.
async fn fill(t: &Test, device_app: &Arc<Device>) -> anyhow::Result<Saved> {
    let (enrollment, secret, code) = enroll(t).await?;
    let claim = json!({"pairing_code": code, "name": "Mac", "silicon_ids": ["si:chef"]});
    let paired = must(t, "c:alice", "POST", "/api/v2/pairings", data("pairing", claim)).await?;
    let device = text(&paired["data"]["device_id"])?;
    let state = must_as(t, &secret, "GET", &format!("/api/v1/enrollments/{enrollment}"), None).await?;
    let key = text(&state["data"]["device_credential"])?;
    tokio::spawn(super::device(
        device_app.clone(),
        t.copies.clone(),
        Balancer::both(),
        key.clone(),
        t.http.clone(),
    ));
    device_app.connected().await?;

    let of = format!("/api/v2/devices/{device}");
    must(
        t,
        "c:alice",
        "PATCH",
        &of,
        data("device", json!({"name": "Alice's Mac", "pair_ttl_days": 90})),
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
        device,
        key,
        session,
        files,
    };
    saved.look(t).await?;
    Ok(saved)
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
    "version",
    "next_cursor",
];

/// Whether everything in `before` is still in `now`, which may have more. The first difference.
fn missing(at: &str, before: &Value, now: &Value) -> Option<String> {
    match (before, now) {
        (Value::Object(b), Value::Object(n)) => {
            b.iter()
                .filter(|(k, _)| !MOVES.contains(&k.as_str()))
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
            ("c:alice", format!("{of}/activity?limit=100")),
            ("c:alice", format!("{of}/requests")),
            ("c:alice", "/api/v2/devices".into()),
            ("c:alice", "/api/v2/silicons".into()),
            ("c:alice", "/api/v2/silicons/si:chef/grants".into()),
            ("c:alice", "/api/v2/contacts/connection".into()),
            ("si:chef", "/api/v2/devices".into()),
            ("si:chef", "/api/v2/sessions".into()),
            ("si:chef", format!("/api/v2/sessions/{}", self.session)),
            ("si:chef", "/api/v2/files".into()),
            ("si:sous", "/api/v2/requests".into()),
        ];
        paths.extend(self.files.iter().map(|f| ("si:chef", format!("/api/v2/files/{f}"))));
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
        let own = must_as(t, &format!("Extend-Device {}", self.key), "GET", "/api/v1/device", None).await?;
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

async fn work(t: &Arc<Test>, saved: &Saved, w: &Arc<Work>) -> anyhow::Result<Vec<tokio::task::JoinHandle<()>>> {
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

pub async fn restart(t: &Arc<Test>) -> anyhow::Result<()> {
    t.ask("start 1").await?;
    t.until_ready(0).await?;
    let d = Device::new(None);
    let mut saved = fill(t, &d).await?;
    for (how, gently) in [("SIGTERM", true), ("kill -9", false)] {
        let w = Arc::new(Work::default());
        let logged = async || {
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM extend.activity WHERE session_id = $1 AND command IS NOT NULL",
            )
            .bind(&saved.session)
            .fetch_one(&t.db)
            .await
        };
        let before = logged().await?;
        let going = work(t, &saved, &w).await?;
        tokio::time::sleep(Duration::from_secs(4)).await;
        let at = Instant::now();
        t.ask(if gently { "term 1" } else { "kill 1" }).await?;
        for g in going {
            g.await?;
        }
        t.ask(if gently { "gone 1" } else { "dead 1" }).await?;
        let gone = at.elapsed();
        t.ask("start 1").await?;
        t.until_ready(0).await?;
        println!("     {how}: gone after {gone:?}, ready again after {:?}", at.elapsed());

        // What was answered is saved: names, files, and what ran.
        let (names, files, ran) = (
            w.names.lock().unwrap().clone(),
            w.files.lock().unwrap().clone(),
            w.commands.load(Ordering::SeqCst),
        );
        ensure!(
            names.len() > 5 && files.len() > 2 && ran > 5,
            "too little work: {names:?} {files:?} {ran}"
        );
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
        let now = logged().await?;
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
        saved.files.extend(files);
        // The name is the one thing the work changed on purpose.
        for (_, path, before) in &mut saved.shown {
            rename(path, before, &saved.device, &name);
        }
        saved.still_there(t, &d).await?;
        saved.look(t).await?;
        passed(&format!(
            "{how} in the middle of work, a start with nothing kept: everything is there, and the device is back with its old key"
        ));
    }
    Ok(())
}

/// The device's name changed: wherever it is shown, but not in its history.
fn rename(path: &str, v: &mut Value, device: &str, name: &str) {
    if path.contains("/activity") {
        return;
    }
    match v {
        Value::Object(o) => {
            if o.get("device_id").is_some_and(|d| d == device) {
                for key in ["name", "device_name"] {
                    if let Some(n) = o.get_mut(key) {
                        *n = json!(name);
                    }
                }
            }
            for v in o.values_mut() {
                rename(path, v, device, name);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| rename(path, v, device, name)),
        _ => {}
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

pub async fn upgrade(t: &Arc<Test>) -> anyhow::Result<()> {
    // 4.2.0 makes the database and somebody uses it.
    t.ask("old 1").await?;
    t.until_ready(0).await?;
    let d = Device::new(None);
    let mut saved = fill(t, &d).await?;
    d.away.store(true, Ordering::SeqCst);
    t.ask("term 1").await?;
    t.ask("dead 1").await?;

    let before = everything(&t.db, &BTreeMap::new()).await?;
    let filled = before.values().filter(|t| t.1 > 0).count();
    ensure!(
        before.len() > 15 && filled > 10,
        "{filled} of {} tables have rows",
        before.len()
    );
    t.ask("migrate").await?;
    let after = everything(&t.db, &before).await?;
    for (name, (_, rows, sum)) in &before {
        let Some((_, now, changed)) = after.get(name) else {
            anyhow::bail!("the table {name} is gone");
        };
        if (rows, sum) != (now, changed) {
            // The one thing `migrate` writes into an old table: how far the database is.
            println!("     changed by migrate: {name}, {rows} rows before, {now} after");
            ensure!(
                name == "extend_global.schema_versions" && now >= rows,
                "{name} was changed"
            );
        }
    }
    println!(
        "     {} old tables ({filled} with rows, {} rows in all), {} new ones",
        before.len(),
        before.values().map(|t| t.1).sum::<i64>(),
        after.len() - before.len()
    );
    passed("migrate on a database filled by 4.2.0: every old table has the same rows with the same content");
    let once = everything(&t.db, &BTreeMap::new()).await?;
    t.ask("migrate").await?;
    ensure!(
        once == everything(&t.db, &BTreeMap::new()).await?,
        "a second migrate changed something"
    );
    passed("a second migrate changes nothing");

    // The new version, the old one again, and the new one again: each reads what the others wrote.
    for (start, what) in [
        ("start 1", "this version on 4.2.0's data"),
        ("old 1", "the way back: 4.2.0 on the migrated database"),
        ("start 1", "this version again, after 4.2.0 wrote"),
    ] {
        t.ask(start).await?;
        t.until_ready(0).await?;
        d.away.store(false, Ordering::SeqCst);
        saved.still_there(t, &d).await.with_context(|| what.to_owned())?;
        saved.files.push(a_file(t, &saved.session).await?);
        let name = json!({"name": format!("Mac after {} files", saved.files.len())});
        must(
            t,
            "c:alice",
            "PATCH",
            &format!("/api/v2/devices/{}", saved.device),
            data("device", name),
        )
        .await?;
        saved.look(t).await?;
        d.away.store(true, Ordering::SeqCst);
        t.ask("term 1").await?;
        t.ask("dead 1").await?;
        passed(&format!(
            "{what}: everything is there, the device connects with its old key and works, and new things are saved"
        ));
    }
    Ok(())
}
