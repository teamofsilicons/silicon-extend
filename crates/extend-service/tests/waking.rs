//! 1.1: whether a device is awake, wake requests, and Extend's Tings (test_plan 11–15).
//! Awake is information plus the wake flow, never a gate.

mod common;

use common::*;
use extend_protocol::DeviceOs;
use serde_json::{Value, json};
use uuid::Uuid;

async fn owner_view(env: &Env, token: &str, id: &str) -> Value {
    api(env, "GET", &format!("/api/v2/devices/{id}"), token, None).await.1["data"].clone()
}

async fn wake_row(env: &Env, wake_id: &str) -> (String, Option<String>, Option<String>, Option<String>) {
    sqlx::query_as(
        "SELECT state, end_reason, ting_delivery, answer_ting FROM extend.wake_requests WHERE wake_id = $1::uuid",
    )
    .bind(wake_id)
    .fetch_one(&env.pool)
    .await
    .unwrap()
}

// ───────────── 11: reporting awake ─────────────

#[tokio::test]
async fn awake_reports_update_the_physical_device_in_order() {
    let env = start().await;
    let alice = login(&env, "c:alice").await;
    let bob = login(&env, "c:bob").await;
    let (d, cred) = pair(&env, &alice, DeviceOs::Android, "Pixel", &[]).await;
    let a = App::connect(&env, &cred, hello(DeviceOs::Android, "1.1.0")).await;
    let (d2, cred2) = pair_another(&env, &cred, &bob, &[]).await;
    let b = App::connect(&env, &cred2, hello(DeviceOs::Android, "1.1.0")).await;
    let run = Uuid::new_v4();
    a.send(awake_frame(false, Some("screen_off"), None, run, 5));
    eventually("alice reading screen off", || async {
        owner_view(&env, &alice, &d).await["sleep_state"] == "screen_off"
    })
    .await;
    // One instance: bob's pair reads the same.
    let v = owner_view(&env, &bob, &d2).await;
    assert_eq!(
        (v["awake"].as_bool(), v["sleep_state"].as_str()),
        (Some(false), Some("screen_off"))
    );
    assert!(v["awake_changed_at"].is_string());
    // A lower seq in the same run is ignored; a duplicate changes nothing.
    b.send(awake_frame(true, None, Some(true), run, 4));
    b.send(awake_frame(false, Some("screen_off"), None, run, 5));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(owner_view(&env, &alice, &d).await["awake"], false);
    // A new run is applied whatever its seq.
    b.send(awake_frame(false, Some("locked"), None, Uuid::new_v4(), 1));
    eventually("a new run applied", || async {
        owner_view(&env, &alice, &d).await["sleep_state"] == "locked"
    })
    .await;
    // bob's pair reconnects while alice's is connected: the state isn't reset.
    drop(b);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let _b = App::connect(&env, &cred2, hello(DeviceOs::Android, "1.1.0")).await;
    assert_eq!(owner_view(&env, &alice, &d).await["awake"], false);
    // Every socket gone: offline reads null, with the last state seen.
    drop(a);
    drop(_b);
    eventually("offline", || async {
        owner_view(&env, &alice, &d).await["online"] == false
    })
    .await;
    let v = owner_view(&env, &alice, &d).await;
    assert!(v.get("awake").is_none());
    assert_eq!(v["last_sleep_state"], "locked");
    // The first socket back resets it to unknown.
    let _a = App::connect(&env, &cred, hello(DeviceOs::Android, "1.1.0")).await;
    let v = owner_view(&env, &alice, &d).await;
    assert!(v.get("awake").is_none(), "{v}");
}

// ───────────── 12–14: wake requests ─────────────

#[tokio::test]
async fn asking_to_wake_a_device() {
    let env = start().await;
    let ting = env.state.local_ting.clone().unwrap();
    let alice = login(&env, "c:alice").await;
    let chef = login(&env, "si:chef").await;
    let sous = login(&env, "si:sous").await;
    let scout = login(&env, "si:scout").await;
    let rover = login(&env, "si:rover").await;
    let (d, cred) = pair(&env, &alice, DeviceOs::Android, "Pixel", &["si:chef", "si:sous"]).await;
    grant(&env, &alice, &d, "si:scout").await;
    // Offline: accepted, device_notice offline.
    let (s, w) = wake(&env, &chef, &d, "Need the OTP screen").await;
    assert_eq!(s, 201, "{w}");
    assert_eq!(
        (w["data"]["device_notice"].as_str(), w["data"]["state"].as_str()),
        (Some("offline"), Some("open"))
    );
    assert_eq!(
        (
            w["data"]["from"].as_str(),
            w["data"]["from_uuid"].as_str(),
            w["data"]["to"].as_str()
        ),
        (Some("si:chef"), Some(uuid("si:chef").as_str()), Some("c:alice"))
    );
    assert!(w["data"].get("team").is_none(), "{w}");
    let wid = w["data"]["wake_id"].as_str().unwrap().to_owned();
    // The Carbon Ting: to alice (by uuid), naming chef, key wake:{id}:1.
    let t = ting.sent_of("deviceWakeRequested").await;
    assert_eq!(t.len(), 1);
    assert_eq!(
        (t[0]["for"].as_str(), t[0]["data"]["from"].as_str()),
        (Some(uuid("c:alice").as_str()), Some("si:chef"))
    );
    assert_eq!(t[0]["key"], format!("wake:{wid}:1"));
    assert!(
        t[0]["data"]["summary"]
            .as_str()
            .unwrap()
            .contains("si:chef asks you to wake Pixel")
    );
    // Checks: silicon_only, no access, reason bounds.
    let (s, _) = wake(&env, &alice, &d, "x").await;
    assert_eq!(s, 403);
    let (s, e) = wake(&env, &rover, &d, "x").await;
    assert_eq!(
        (s, e["data"]["code"].as_str()),
        (404, Some("device_not_found")),
        "a Silicon without a grant doesn't see the device: {e}"
    );
    let (s, _) = wake(&env, &sous, &d, "   ").await;
    assert_eq!(s, 422);
    // Asking again within 5 minutes: 429 with its own request only.
    let (s, e) = wake(&env, &chef, &d, "again").await;
    assert_eq!((s, e["data"]["code"].as_str()), (429, Some("rate_limited")));
    assert_eq!(e["data"]["details"]["wake_request"]["wake_id"], wid.as_str());
    // After 5 minutes: refreshed (200), asks 2.
    sqlx::query(
        "UPDATE extend.wake_requests SET last_asked_at = now() - interval '6 minutes' WHERE wake_id = $1::uuid",
    )
    .bind(&wid)
    .execute(&env.pool)
    .await
    .unwrap();
    let (s, r) = wake(&env, &chef, &d, "still need it").await;
    assert_eq!(
        (s, r["data"]["asks"].as_i64(), r["data"]["reason"].as_str()),
        (200, Some(2), Some("still need it"))
    );
    // Collapse: another asker on the same pair within 15 minutes is covered, whoever looks after it.
    for (who, reason) in [(&sous, "me too"), (&scout, "scout needs it")] {
        let (s, r) = wake(&env, who, &d, reason).await;
        assert_eq!(s, 201, "{r}");
        assert_eq!(
            (r["data"]["ting"].as_str(), r["data"]["ting_covered_by"].as_str()),
            (Some("covered"), Some(wid.as_str()))
        );
    }
    assert_eq!(
        ting.sent_of("deviceWakeRequested").await.len(),
        1,
        "one Carbon Ting per pair every 15 minutes"
    );
    // The owner sees every request on her pair; a Silicon only its own.
    let (_, all) = api(
        &env,
        "GET",
        &format!("/api/v2/devices/{d}/wake-requests?state=open"),
        &alice,
        None,
    )
    .await;
    assert_eq!(all["data"]["items"].as_array().unwrap().len(), 3);
    let (_, own) = api(&env, "GET", &format!("/api/v2/devices/{d}/wake-requests"), &scout, None).await;
    assert_eq!(own["data"]["items"].as_array().unwrap().len(), 1);
    // The app connects: it gets the open requests; a 1.1 app on an awake device refuses asks.
    let app = App::connect(&env, &cred, hello(DeviceOs::Android, "1.1.0")).await;
    let frames = app.of("wake_request");
    assert_eq!(frames.len(), 3, "{frames:?}");
    assert!(frames.iter().all(|f| f["side"].as_str().is_some_and(|s| s.len() == 16)));
    app.send(awake_frame(true, None, None, Uuid::new_v4(), 1));
    // That wake (input unknown) resolves every open request on the device, each with its own Ting.
    eventually("every request woken", || async {
        wake_row(&env, &wid).await.0 == "woken"
    })
    .await;
    eventually("woken Tings", || async { ting.sent_of("deviceWoken").await.len() == 3 }).await;
    let woken = ting.sent_of("deviceWoken").await;
    let scout_t = woken.iter().find(|t| t["for"] == uuid("si:scout").as_str()).unwrap();
    assert_eq!(scout_t["data"]["now"], "free");
    assert!(
        scout_t["data"]["next"]
            .as_str()
            .unwrap()
            .starts_with(&format!("extend session new {d}"))
    );
    // The body names no one.
    assert!(!scout_t["data"].to_string().contains("si:chef") && !scout_t["data"].to_string().contains("c:alice"));
    let (s, e) = wake(&env, &chef, &d, "one more").await;
    assert_eq!(
        (s, e["data"]["code"].as_str()),
        (409, Some("conflict")),
        "already awake: {e}"
    );
    assert!(e["data"]["hint"].as_str().unwrap().contains("session new"));
    // Idempotent replay of an ask.
    app.send(awake_frame(false, Some("screen_off"), None, Uuid::new_v4(), 1));
    eventually("asleep again", || async {
        owner_view(&env, &alice, &d).await["awake"] == false
    })
    .await;
    let ask = |key: &'static str| {
        let (env, chef, d) = (&env, chef.clone(), d.clone());
        async move {
            let r = reqwest::Client::new()
                .post(format!("{}/api/v2/devices/{d}/wake-requests", env.base))
                .bearer_auth(&chef)
                .header("idempotency-key", key)
                .json(&json!({"type": "wake_request", "data": {"reason": "after woken"}}))
                .send()
                .await
                .unwrap();
            (
                r.status().as_u16(),
                r.headers().get("idempotency-replayed").is_some(),
                r.json::<Value>().await.unwrap(),
            )
        }
    };
    let (s1, replay1, w1) = ask("wake-idem-0001").await;
    let (s2, replay2, w2) = ask("wake-idem-0001").await;
    assert_eq!(
        (s1, s2, replay1, replay2),
        (201, 201, false, true),
        "allowed at once after woken, and replayed"
    );
    assert_eq!(w1["data"]["wake_id"], w2["data"]["wake_id"]);
    assert_eq!(w1["data"]["device_notice"], "sent");
}

/// Makes `call` while Ting takes 5 s for every send, and says how many Tings of `event` there are
/// a moment later.
async fn while_ting_is_slow(
    ting: &extend_service::ting::LocalNotifier,
    event: &str,
    call: impl Future<Output = (u16, Value)>,
) -> usize {
    let held = ting.sent.lock().await;
    let ((status, body), ()) = tokio::join!(call, async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        drop(held);
    });
    assert!((200..300).contains(&status), "{status} {body}");
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    ting.sent_of(event).await.len()
}

/// The timed work looks for waiting Tings every 2 s here. One that the request itself is still
/// sending is not sent a second time.
#[tokio::test]
async fn a_ting_being_sent_is_left_alone_by_the_timed_work() {
    let env = start().await;
    let ting = env.state.local_ting.clone().unwrap();
    let alice = login(&env, "c:alice").await;
    let chef = login(&env, "si:chef").await;
    let sous = login(&env, "si:sous").await;
    let (d, cred) = pair(&env, &alice, DeviceOs::Android, "Pixel", &["si:chef", "si:sous"]).await;

    let asked = while_ting_is_slow(&ting, "deviceWakeRequested", wake(&env, &chef, &d, "An OTP")).await;
    assert_eq!(asked, 1);

    let path = format!("/api/v2/devices/{d}/wake-requests/answer");
    let no = json!({"type": "wake_answer", "data": {"answer": "declined"}});
    let declined = while_ting_is_slow(&ting, "deviceWakeDeclined", api(&env, "POST", &path, &alice, Some(no))).await;
    assert_eq!(declined, 1);

    let _app = App::connect(&env, &cred, hello(DeviceOs::Android, "1.1.0")).await;
    let (s, held) = session(&env, &chef, &d).await;
    assert_eq!(s, 201, "{held}");
    let path = format!("/api/v2/devices/{d}/requests");
    let ask = json!({"type": "request", "data": {"reason": "My turn"}});
    let requested = while_ting_is_slow(&ting, "deviceRequested", api(&env, "POST", &path, &sous, Some(ask))).await;
    assert_eq!(requested, 1);
}

#[tokio::test]
async fn wake_rules_mute_holders_limits_and_redaction() {
    let env = start().await;
    let ting = env.state.local_ting.clone().unwrap();
    let alice = login(&env, "c:alice").await;
    let bob = login(&env, "c:bob").await;
    let chef = login(&env, "si:chef").await;
    let sous = login(&env, "si:sous").await;
    let scout = login(&env, "si:scout").await;
    let (d, cred) = pair(&env, &alice, DeviceOs::Android, "Pixel", &["si:chef", "si:sous"]).await;
    grant(&env, &alice, &d, "si:scout").await;
    let a = App::connect(&env, &cred, hello(DeviceOs::Android, "1.1.0")).await;
    let (d2, cred2) = pair_another(&env, &cred, &bob, &["si:chef"]).await;
    let b = App::connect(&env, &cred2, hello(DeviceOs::Android, "1.1.0")).await;
    a.send(awake_frame(false, Some("screen_off"), None, Uuid::new_v4(), 1));
    eventually("asleep", || async {
        owner_view(&env, &alice, &d).await["awake"] == false
    })
    .await;
    // Muted for the pair, then for one Silicon on it.
    let (s, _) = api(
        &env,
        "PUT",
        &format!("/api/v2/devices/{d}/wake-settings"),
        &alice,
        Some(json!({"type": "wake_settings", "data": {"muted": true}})),
    )
    .await;
    assert_eq!(s, 200);
    let (s, e) = wake(&env, &chef, &d, "x").await;
    assert_eq!(s, 409);
    assert!(
        e["data"]["message"]
            .as_str()
            .unwrap()
            .contains("c:alice has turned off wake requests for Pixel"),
        "{e}"
    );
    let _ = api(
        &env,
        "PUT",
        &format!("/api/v2/devices/{d}/wake-settings"),
        &alice,
        Some(json!({"type": "wake_settings", "data": {"muted": false}})),
    )
    .await;
    let (s, view) = api(
        &env,
        "PUT",
        &format!("/api/v2/devices/{d}/wake-settings"),
        &alice,
        Some(json!({"type": "wake_settings", "data": {"muted": true, "silicon_id": "si:scout"}})),
    )
    .await;
    assert_eq!(
        (s, view["data"]["silicons_muted"][0]["silicon_id"].as_str()),
        (200, Some("si:scout"))
    );
    assert!(view["data"]["silicons_muted"][0].get("team").is_none(), "{view}");
    assert_eq!(wake(&env, &scout, &d, "x").await.0, 409);
    let (s, _) = api(
        &env,
        "PUT",
        &format!("/api/v2/devices/{d}/wake-settings"),
        &alice,
        Some(json!({"type": "wake_settings", "data": {"muted": true, "silicon_id": "si:nobody"}})),
    )
    .await;
    assert_eq!(s, 422);
    // The device sounds once per 15 minutes across pairs.
    let (_, w1) = wake(&env, &chef, &d, "first").await;
    let f1 = a.wait("wake_request", |f| f["wake_id"] == w1["data"]["wake_id"]).await;
    assert_eq!(
        (f1["alert"].as_bool(), f1["silicon_id"].as_str()),
        (Some(true), Some("si:chef"))
    );
    // Through the second pair while open through the first: 409 naming its own.
    let (s, e) = wake(&env, &chef, &d2, "second pair").await;
    assert_eq!(s, 409);
    assert!(
        e["data"]["message"]
            .as_str()
            .unwrap()
            .contains(w1["data"]["wake_id"].as_str().unwrap())
    );
    let (_, w2) = wake(&env, &sous, &d, "second asker").await;
    let f2 = a.wait("wake_request", |f| f["wake_id"] == w2["data"]["wake_id"]).await;
    assert_eq!(f2["alert"], false);
    // Another side's session: the device's frames lose the Silicon and reason; the side differs.
    let _ = api(
        &env,
        "DELETE",
        &format!(
            "/api/v2/devices/{d}/wake-requests/{}",
            w1["data"]["wake_id"].as_str().unwrap()
        ),
        &chef,
        None,
    )
    .await;
    a.clear();
    let (s, sess) = session(&env, &chef, &d2).await;
    assert_eq!(s, 201, "{sess}");
    let started = b.wait("session_started", |_| true).await;
    let redacted = a.wait("wake_request", |f| f["wake_id"] == w2["data"]["wake_id"]).await;
    assert!(
        redacted.get("silicon_id").is_none() && redacted.get("reason").is_none(),
        "{redacted}"
    );
    assert_ne!(redacted["side"], started["side"]);
    assert_eq!(f2["side"], redacted["side"], "the request's side stays");
    // A same-side ask carries the session's side tag (its cancelled request was 5+ minutes ago).
    sqlx::query("UPDATE extend.wake_requests SET last_asked_at = now() - interval '6 minutes' WHERE from_id = $1")
        .bind(uuid("si:chef"))
        .execute(&env.pool)
        .await
        .unwrap();
    let (s, own) = wake(&env, &chef, &d2, "the holder may ask").await;
    assert_eq!(s, 201, "{own}");
    let f = b.wait("wake_request", |f| f["wake_id"] == own["data"]["wake_id"]).await;
    assert_eq!(f["side"], started["side"]);
    // Another side can't ask while it's held.
    let (s, e) = wake(&env, &scout, &d, "x").await;
    let _ = api(
        &env,
        "PUT",
        &format!("/api/v2/devices/{d}/wake-settings"),
        &alice,
        Some(json!({"type": "wake_settings", "data": {"muted": false, "silicon_id": "si:scout"}})),
    )
    .await;
    let (s2, e2) = wake(&env, &scout, &d, "x").await;
    assert_eq!(
        (s, s2, e2["data"]["code"].as_str()),
        (409, 409, Some("device_in_use")),
        "{e} {e2}"
    );
    assert!(!e2.to_string().contains("si:chef"));
    // The session ends: frames follow again.
    a.clear();
    let _ = api(
        &env,
        "POST",
        &format!("/api/v2/sessions/{}/end", sess["data"]["session_id"].as_str().unwrap()),
        &chef,
        None,
    )
    .await;
    let back = a.wait("wake_request", |f| f["wake_id"] == w2["data"]["wake_id"]).await;
    assert_eq!(back["silicon_id"], "si:sous");
    // The 7th Carbon Ting in an hour is deferred: the owner sees deferred, the Silicon pending.
    sqlx::query("UPDATE extend.wake_requests SET ting_sent_at = now() - interval '5 minutes', ting_delivery = 'delivered' WHERE to_id = $1")
        .bind(uuid("c:alice"))
        .execute(&env.pool)
        .await
        .unwrap();
    for i in 0..5 {
        sqlx::query(
            "INSERT INTO extend.wake_requests (wake_id, device_id, instance_id, from_id, to_id, reason, expires_at, state,
                 wake_detectable, device_notice, ting_delivery, ting_sent_at)
             SELECT gen_random_uuid(), device_id, instance_id, $2, $3, 'old', now(), 'expired', true, 'sent', 'delivered', now() - interval '10 minutes'
             FROM extend.devices WHERE device_id = $1",
        )
        .bind(&d)
        .bind(format!("Old{i}"))
        .bind(uuid("c:alice"))
        .execute(&env.pool)
        .await
        .unwrap();
    }
    let before = ting.sent_of("deviceWakeRequested").await.len();
    sqlx::query("UPDATE extend.wake_requests SET ting_sent_at = now() - interval '20 minutes' WHERE ting_sent_at > now() - interval '15 minutes'")
        .execute(&env.pool)
        .await
        .unwrap();
    let (s, deferred) = wake(&env, &scout, &d, "seventh").await;
    assert_eq!(s, 201, "never refused because of the hourly limit: {deferred}");
    assert_eq!(
        deferred["data"]["ting"], "pending",
        "a Silicon sees deferred as pending"
    );
    assert_eq!(ting.sent_of("deviceWakeRequested").await.len(), before);
    let (_, owner) = api(
        &env,
        "GET",
        &format!("/api/v2/devices/{d}/wake-requests?state=open"),
        &alice,
        None,
    )
    .await;
    let mine = owner["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["wake_id"] == deferred["data"]["wake_id"])
        .unwrap()
        .clone();
    assert_eq!(mine["ting"], "deferred");
    // The window frees: the scheduler sends it.
    sqlx::query(
        "UPDATE extend.wake_requests SET ting_sent_at = now() - interval '2 hours' WHERE ting_sent_at IS NOT NULL",
    )
    .execute(&env.pool)
    .await
    .unwrap();
    extend_service::scheduler::wake_upkeep(&env.state, &extend_service::db::World::production())
        .await
        .unwrap();
    assert_eq!(ting.sent_of("deviceWakeRequested").await.len(), before + 1);
}

#[tokio::test]
async fn answering_ending_and_no_gate() {
    let env = start().await;
    let ting = env.state.local_ting.clone().unwrap();
    let alice = login(&env, "c:alice").await;
    let bob = login(&env, "c:bob").await;
    let chef = login(&env, "si:chef").await;
    let sous = login(&env, "si:sous").await;
    let scout = login(&env, "si:scout").await;
    let (d, cred) = pair(&env, &alice, DeviceOs::Android, "Pixel", &["si:sous"]).await;
    grant(&env, &alice, &d, "si:scout").await;
    let a = App::connect(&env, &cred, hello(DeviceOs::Android, "1.1.0")).await;
    let (d2, cred2) = pair_another(&env, &cred, &bob, &["si:chef"]).await;
    a.send(awake_frame(false, Some("locked"), None, Uuid::new_v4(), 1));
    eventually("locked", || async {
        owner_view(&env, &alice, &d).await["awake"] == false
    })
    .await;
    let (_, ws) = wake(&env, &sous, &d, "a").await;
    let (_, wg) = wake(&env, &scout, &d, "b").await;
    let (_, wc) = wake(&env, &chef, &d2, "c").await;
    // input_seen false resolves nothing; it is logged on the pairs with open requests.
    a.send(awake_frame(true, None, Some(false), Uuid::new_v4(), 1));
    eventually("woke_without_input logged", || async {
        activity(&env, &d).await.iter().any(|x| x.0 == "woke_without_input")
    })
    .await;
    assert_eq!(wake_row(&env, ws["data"]["wake_id"].as_str().unwrap()).await.0, "open");
    a.send(awake_frame(false, Some("locked"), None, Uuid::new_v4(), 1));
    // Decline: only alice's pair; the Silicons told, naming alice.
    let (s, dec) = api(
        &env,
        "POST",
        &format!("/api/v2/devices/{d}/wake-requests/answer"),
        &alice,
        Some(json!({"type": "wake_answer", "data": {"answer": "declined", "wake_ids": [ws["data"]["wake_id"]]}})),
    )
    .await;
    assert_eq!(s, 200, "{dec}");
    assert_eq!(dec["data"]["ended"].as_array().unwrap().len(), 1);
    assert_eq!(
        wake_row(&env, ws["data"]["wake_id"].as_str().unwrap()).await.0,
        "declined"
    );
    let declined = ting.sent_of("deviceWakeDeclined").await;
    assert_eq!(declined[0]["for"], uuid("si:sous"));
    assert!(
        declined[0]["data"]["summary"]
            .as_str()
            .unwrap()
            .contains("c:alice turned down")
    );
    // A wake id not on the pair: 422.
    let (s, _) = api(
        &env,
        "POST",
        &format!("/api/v2/devices/{d}/wake-requests/answer"),
        &alice,
        Some(json!({"type": "wake_answer", "data": {"answer": "declined", "wake_ids": [wc["data"]["wake_id"]]}})),
    )
    .await;
    assert_eq!(s, 422);
    // "It's awake" is a fact about the whole device: every open request on it ends, in every
    // pair; the answer lists only the Carbon's own pair's.
    let (s, woke) = api(
        &env,
        "POST",
        &format!("/api/v2/devices/{d}/wake-requests/answer"),
        &alice,
        Some(json!({"type":"wake_answer","data":{"answer":"woken"}})),
    )
    .await;
    assert_eq!(s, 200, "{woke}");
    assert_eq!(woke["data"]["ended"].as_array().unwrap().len(), 1);
    assert_eq!(wake_row(&env, wg["data"]["wake_id"].as_str().unwrap()).await.0, "woken");
    assert_eq!(wake_row(&env, wc["data"]["wake_id"].as_str().unwrap()).await.0, "woken");
    let (s, _) = api(
        &env,
        "POST",
        &format!("/api/v2/devices/{d2}/wake-requests/answer"),
        &bob,
        Some(json!({"type":"wake_answer","data":{"answer":"woken"}})),
    )
    .await;
    assert_eq!(s, 409, "nothing is open on bob's pair any more");
    let woken = ting.sent_of("deviceWoken").await;
    let chef_t = woken.iter().find(|t| t["for"] == uuid("si:chef").as_str()).unwrap();
    let scout_t = woken.iter().find(|t| t["for"] == uuid("si:scout").as_str()).unwrap();
    assert_eq!(
        (
            chef_t["data"]["woken_by"].as_str(),
            scout_t["data"]["woken_by"].as_str()
        ),
        (Some("carbon"), Some("carbon"))
    );
    assert!(
        !chef_t.to_string().contains("c:alice") && !chef_t.to_string().contains("c:bob"),
        "a woken Ting never names who confirmed: {chef_t}"
    );
    // On bob's pair the log says Extend, never alice.
    let bob_log = activity(&env, &d2).await;
    let confirmed = bob_log
        .iter()
        .find(|x| x.0 == "wake_confirmed")
        .expect("logged on bob's pair");
    assert_eq!(confirmed.1, "extend");
    // Nothing open: 409.
    let (s, _) = api(
        &env,
        "POST",
        &format!("/api/v2/devices/{d}/wake-requests/answer"),
        &alice,
        Some(json!({"type": "wake_answer", "data": {"answer": "woken"}})),
    )
    .await;
    assert_eq!(s, 409);

    // Session start: unknown awake withdraws the starter's request; not awake keeps it. (sous's
    // declined request was less than 5 minutes ago; asking again waits for that.)
    sqlx::query("UPDATE extend.wake_requests SET last_asked_at = now() - interval '6 minutes'")
        .execute(&env.pool)
        .await
        .unwrap();
    let (_, w) = wake(&env, &sous, &d, "again").await;
    let wid = w["data"]["wake_id"].as_str().unwrap().to_owned();
    let (s, sess) = session(&env, &sous, &d).await;
    assert_eq!(s, 201, "no gate: a session starts on a device that isn't awake");
    assert_eq!(wake_row(&env, &wid).await.0, "open");
    // No gate: commands run; a failing one carries the wake hint.
    let sid = sess["data"]["session_id"].as_str().unwrap().to_owned();
    a.fail_commands.store(true, std::sync::atomic::Ordering::Relaxed);
    let (s, r) = api(
        &env,
        "POST",
        &format!("/api/v2/sessions/{sid}/commands"),
        &sous,
        Some(json!({"type": "command", "data": {"command": "screenshot", "args": []}})),
    )
    .await;
    assert_eq!(s, 200, "{r}");
    let warnings = r["data"]["warnings"].to_string();
    assert!(
        warnings.contains("isn't awake (locked") && warnings.contains(&format!("extend device wake {d}")),
        "{warnings}"
    );
    let (s, r) = api(
        &env,
        "POST",
        &format!("/api/v2/sessions/{sid}/commands"),
        &sous,
        Some(json!({"type": "command", "data": {"command": "terminal", "args": ["run", "ls"]}})),
    )
    .await;
    assert_eq!(s, 422);
    assert!(r["data"]["hint"].as_str().unwrap().contains("isn't awake"), "{r}");
    let _ = api(&env, "POST", &format!("/api/v2/sessions/{sid}/end"), &sous, None).await;
    // Cancel, revoke, unpair: each withdraws with its reason.
    let (s, _) = api(
        &env,
        "DELETE",
        &format!("/api/v2/devices/{d}/wake-requests/{wid}"),
        &sous,
        None,
    )
    .await;
    assert_eq!(s, 204);
    assert_eq!(wake_row(&env, &wid).await.1.as_deref(), Some("cancelled"));
    let (s, _) = api(
        &env,
        "DELETE",
        &format!("/api/v2/devices/{d}/wake-requests/{wid}"),
        &sous,
        None,
    )
    .await;
    assert_eq!(s, 409);
    let (_, w) = wake(&env, &scout, &d, "revoke me").await;
    let _ = api(
        &env,
        "DELETE",
        &format!("/api/v2/devices/{d}/access/si:scout"),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        wake_row(&env, w["data"]["wake_id"].as_str().unwrap())
            .await
            .1
            .as_deref(),
        Some("access_removed")
    );
    let (_, w) = wake(&env, &chef, &d2, "unpair me").await;
    assert_eq!(device_api(&env, "DELETE", "/api/v1/device", &cred2).await.0, 204);
    assert_eq!(
        wake_row(&env, w["data"]["wake_id"].as_str().unwrap())
            .await
            .1
            .as_deref(),
        Some("device_removed")
    );
    // Expiry (sous cancelled less than 5 minutes ago: aged first).
    sqlx::query("UPDATE extend.wake_requests SET last_asked_at = now() - interval '6 minutes'")
        .execute(&env.pool)
        .await
        .unwrap();
    let (_, w) = wake(&env, &sous, &d, "expire me").await;
    sqlx::query("UPDATE extend.wake_requests SET expires_at = now() - interval '1 second' WHERE wake_id = $1::uuid")
        .bind(w["data"]["wake_id"].as_str().unwrap())
        .execute(&env.pool)
        .await
        .unwrap();
    extend_service::scheduler::wake_upkeep(&env.state, &extend_service::db::World::production())
        .await
        .unwrap();
    assert_eq!(
        wake_row(&env, w["data"]["wake_id"].as_str().unwrap()).await.0,
        "expired"
    );
}

#[tokio::test]
async fn a_concurrent_ask_never_stays_open_on_an_awake_device() {
    let env = start().await;
    let alice = login(&env, "c:alice").await;
    let sous = login(&env, "si:sous").await;
    let (d, cred) = pair(&env, &alice, DeviceOs::Android, "Pixel", &["si:sous"]).await;
    let a = App::connect(&env, &cred, hello(DeviceOs::Android, "1.1.0")).await;
    let run = Uuid::new_v4();
    for i in 0..8u64 {
        a.send(awake_frame(false, Some("screen_off"), None, run, 2 * i + 1));
        eventually("asleep", || async {
            owner_view(&env, &alice, &d).await["awake"] == false
        })
        .await;
        sqlx::query("UPDATE extend.wake_requests SET last_asked_at = now() - interval '10 minutes'")
            .execute(&env.pool)
            .await
            .unwrap();
        let (env_ref, sous_ref, d_ref) = (&env, sous.clone(), d.clone());
        let ask = async move { wake(env_ref, &sous_ref, &d_ref, "race").await };
        a.send(awake_frame(true, None, Some(true), run, 2 * i + 2));
        let _ = ask.await;
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        let open: i64 = sqlx::query_scalar("SELECT count(*) FROM extend.wake_requests WHERE state = 'open'")
            .fetch_one(&env.pool)
            .await
            .unwrap();
        assert_eq!(open, 0, "round {i}");
    }
}

// ───────────── 15: Ting consent, types and retries ─────────────

#[tokio::test]
async fn ting_types_and_enrolments() {
    let env = start().await;
    let ting = env.state.local_ting.clone().unwrap();
    let alice = login(&env, "c:alice").await;
    let scout = login(&env, "si:scout").await;
    let (d, _) = pair(&env, &alice, DeviceOs::Android, "Pixel", &[]).await;
    // Pairing enrolled alice, by her Silicon Accounts uuid, to receive Extend's notifications.
    let alice_uuid = uuid("c:alice");
    eventually("alice enrolled", || async {
        ting.registered.lock().await.contains(&alice_uuid)
    })
    .await;
    grant(&env, &alice, &d, "si:scout").await;
    // Ting doesn't know wake_requested: recorded, and shown with what to do.
    ting.set_missing("deviceWakeRequested", true);
    let (s, w) = wake(&env, &scout, &d, "need it").await;
    assert_eq!(s, 201, "{w}");
    let (_, owner) = api(&env, "GET", &format!("/api/v2/devices/{d}/wake-requests"), &alice, None).await;
    let err = owner["data"]["items"][0]["ting_last_error"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        err.contains("Ting doesn't know the app type extend.deviceWakeRequested")
            && err.contains("Extend registers its types in Ting by itself"),
        "{err}"
    );
    let (_, reg) = api(&env, "GET", "/api/v2/ting-registration", &alice, None).await;
    assert_eq!(reg["data"]["missing_types"], json!(["extend.deviceWakeRequested"]));
    assert_eq!(
        (
            reg["data"]["status"].as_str(),
            reg["data"]["member"].as_str(),
            reg["data"]["member_uuid"].as_str()
        ),
        (Some("on"), Some("c:alice"), Some(alice_uuid.as_str()))
    );
    assert_eq!(reg["data"]["delivery_enabled"], true);
    assert!(reg["data"].get("team").is_none(), "one enrolment per account: {reg}");
    // Turning notifications on doesn't register app types: Extend does that when it starts.
    let (_, reg) = api(&env, "PUT", "/api/v2/ting-registration", &alice, None).await;
    assert_eq!(reg["data"]["missing_types"], json!(["extend.deviceWakeRequested"]));
    // Once Ting knows the type, a later delivery clears the observation.
    ting.set_missing("deviceWakeRequested", false);
    sqlx::query("UPDATE extend.wake_requests SET ting_next_at = now() - interval '1 second'")
        .execute(&env.pool)
        .await
        .unwrap();
    extend_service::scheduler::wake_upkeep(&env.state, &extend_service::db::World::production())
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM extend.ting_types")
        .fetch_one(&env.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn ting_consent_is_respected() {
    let env = start().await;
    let ting = env.state.local_ting.clone().unwrap();
    ting.require_registration
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let alice = login(&env, "c:alice").await;
    let bob = login(&env, "c:bob").await;
    let sous = login(&env, "si:sous").await;
    let chef = login(&env, "si:chef").await;
    let (d, cred) = pair(&env, &alice, DeviceOs::Android, "Pixel", &["si:sous"]).await;
    let _a = App::connect(&env, &cred, hello(DeviceOs::Android, "1.1.0")).await;
    let (d2, _) = pair_another(&env, &cred, &bob, &["si:chef"]).await;
    let _ = session(&env, &sous, &d).await;
    // alice turned Extend off in Ting: a refusal after she was enrolled reads "off".
    let alice_uuid = uuid("c:alice");
    eventually("alice enrolled", || async {
        ting.registered.lock().await.contains(&alice_uuid)
    })
    .await;
    ting.registered.lock().await.retain(|m| m != &alice_uuid);
    // chef asks on bob's pair: the request goes to alice, who gave sous access.
    let (_, r) = api(
        &env,
        "POST",
        &format!("/api/v2/devices/{d2}/requests"),
        &chef,
        Some(json!({"type": "request", "data": {"reason": "please"}})),
    )
    .await;
    assert_eq!(
        (r["data"]["delivery"].as_str(), r["data"]["routed_to"].as_str()),
        (Some("pending"), Some("carbon")),
        "{r}"
    );
    let (_, reg) = api(&env, "GET", "/api/v2/ting-registration", &alice, None).await;
    assert_eq!(reg["data"]["status"], "off", "{reg}");
    // A second grant doesn't enrol her again.
    grant(&env, &alice, &d, "si:chef").await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!ting.registered.lock().await.contains(&alice_uuid));
    // "Turn on" does, twice in one process, and the waiting request goes.
    for _ in 0..2 {
        let (s, reg) = api(&env, "PUT", "/api/v2/ting-registration", &alice, None).await;
        assert_eq!((s, reg["data"]["status"].as_str()), (200, Some("on")), "{reg}");
    }
    let rid = r["data"]["request_id"].as_str().unwrap().to_owned();
    eventually("the request delivered after Turn on", || async {
        ting.sent_of("deviceRequested")
            .await
            .iter()
            .any(|t| t["key"] == rid.as_str() && t["for"] == alice_uuid.as_str())
    })
    .await;
    // A Carbon never enrolled: pending, with why, never "off".
    let carol = login(&env, "c:carol").await;
    let (_, reg) = api(&env, "GET", "/api/v2/ting-registration", &carol, None).await;
    assert_eq!(
        (reg["data"]["status"].as_str(), reg["data"]["last_error"].as_str()),
        (
            Some("pending"),
            Some("Not enrolled yet: Extend enrols you at your next use of Extend.")
        )
    );
}

/// Ting refused enrolments while Extend asked with the wrong scope. A Carbon it refused is enrolled
/// at their next grant, without having to press "Turn on".
#[tokio::test]
async fn a_carbon_whose_enrolment_was_refused_is_enrolled_at_the_next_grant() {
    let env = start().await;
    let ting = env.state.local_ting.clone().unwrap();
    let alice = login(&env, "c:alice").await;
    let alice_uuid = uuid("c:alice");
    sqlx::query("INSERT INTO extend.ting_enrolments (account_uuid, last_error) VALUES ($1, 'Ting refused it')")
        .bind(&alice_uuid)
        .execute(&env.pool)
        .await
        .unwrap();
    let _ = pair(&env, &alice, DeviceOs::Android, "Pixel", &["si:sous"]).await;
    eventually("alice enrolled", || async {
        ting.registered.lock().await.contains(&alice_uuid)
    })
    .await;
    eventually("no error is left", || async {
        let (_, reg) = api(&env, "GET", "/api/v2/ting-registration", &alice, None).await;
        reg["data"]["status"] == "on" && reg["data"].get("last_error").is_none_or(serde_json::Value::is_null)
    })
    .await;
}

/// Every stored body keeps the name it was made with. The names before Ting took them are never sent
/// again, so nothing that waited arrives long after it was asked.
#[tokio::test]
async fn tings_stored_under_an_old_name_never_go_out() {
    let state = state_only().await;
    let world = extend_service::db::World::production();
    let ting = state.local_ting.clone().unwrap();
    sqlx::query("INSERT INTO extend.devices (device_id, owner_id, name, os, state) VALUES ('0a1b2c3d', $1, 'Pixel', 'android', 'ready')")
        .bind(uuid("c:alice"))
        .execute(&state.pool)
        .await
        .unwrap();
    let body = |ty: &str, key: &str| json!({"type": ty, "for": uuid("si:chef"), "for_id": "si:chef", "key": key, "metadata": {}, "data": {}});
    sqlx::query(
        "INSERT INTO extend.requests (request_id, device_id, from_id, to_id, session_id, reason, attempts, routed_to, ting_body)
         VALUES ($1, '0a1b2c3d', $2, $3, 'a3f', 'please', 1, 'holder', $4)",
    )
    .bind(Uuid::now_v7())
    .bind(uuid("si:sous"))
    .bind(uuid("si:chef"))
    .bind(body("extend.device.requested", "old-1"))
    .execute(&state.pool)
    .await
    .unwrap();
    // A wake request that ended and whose answer still waited.
    sqlx::query(
        "INSERT INTO extend.wake_requests (wake_id, device_id, instance_id, from_id, to_id, reason, expires_at, state, ended_at,
                                           wake_detectable, device_notice, answer_ting, answer_ting_body)
         VALUES ($1, '0a1b2c3d', $2, $3, $4, 'please', now(), 'woken', now(), false, 'offline', 'pending', $5)",
    )
    .bind(Uuid::now_v7())
    .bind(Uuid::now_v7())
    .bind(uuid("si:sous"))
    .bind(uuid("c:alice"))
    .bind(body("extend.device.woken", "old-2"))
    .execute(&state.pool)
    .await
    .unwrap();
    for _ in 0..2 {
        extend_service::scheduler::retry_requests(&state, &world).await.unwrap();
        extend_service::scheduler::wake_upkeep(&state, &world).await.unwrap();
    }
    assert!(ting.sent.lock().await.is_empty(), "{:?}", ting.sent.lock().await);
    let (request, why): (String, Option<String>) = sqlx::query_as("SELECT delivery, last_error FROM extend.requests")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(
        (request.as_str(), why.as_deref()),
        ("failed", Some(extend_service::ting::OLD_NAME))
    );
    let answer: Option<String> = sqlx::query_scalar("SELECT answer_ting FROM extend.wake_requests")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(answer.as_deref(), Some("failed"));
}

#[tokio::test]
async fn requests_waiting_from_before_the_move_fail_with_why() {
    let state = state_only().await;
    let world = extend_service::db::World::production();
    sqlx::query("INSERT INTO extend.devices (device_id, team, owner_id, name, os, state) VALUES ('0a1b2c3d', 'acme', 'c:alice', 'Pixel', 'android', 'ready')")
        .execute(&state.pool)
        .await
        .unwrap();
    // A row as 1.0.0 inserts it: no Ting body, addressed through a Team.
    sqlx::query(
        "INSERT INTO extend.requests (request_id, device_id, team, from_id, to_id, session_id, reason) VALUES ($1, '0a1b2c3d', 'acme', 'si:sous', 'si:chef', 'a3f', 'from 1.0')",
    )
    .bind(Uuid::now_v7())
    .execute(&state.pool)
    .await
    .unwrap();
    extend_service::scheduler::retry_requests(&state, &world).await.unwrap();
    let (delivery, error): (String, Option<String>) =
        sqlx::query_as("SELECT delivery, last_error FROM extend.requests")
            .fetch_one(&state.pool)
            .await
            .unwrap();
    assert_eq!(
        (delivery.as_str(), error.as_deref()),
        (
            "failed",
            Some("Not delivered: Extend moved to Silicon Accounts before it was delivered.")
        )
    );
    assert!(
        state
            .local_ting
            .clone()
            .unwrap()
            .sent_of("deviceRequested")
            .await
            .is_empty()
    );
    let logged: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM extend.activity WHERE device_id = '0a1b2c3d' AND action = 'request_failed'",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(logged, 1);
}
