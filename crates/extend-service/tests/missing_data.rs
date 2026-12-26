//! Installed apps forget their pairing for good after one 401, 403 or 404 to a device call. So a
//! server that can't know (no data in its database, no database at all) must never give one.
mod common;

use common::Env;
use extend_protocol::ids;
use uuid::Uuid;

/// What every call a device makes answers to this key.
async fn answers(env: &Env, authorization: &str) -> Vec<(String, u16, String)> {
    let artifact = format!("/api/v1/device/artifacts/{}", Uuid::now_v7());
    let calls = [
        ("GET", "/api/v1/device"),
        ("PATCH", "/api/v1/device"),
        ("POST", "/api/v1/device/stop"),
        ("POST", "/api/v1/device/enrollments"),
        ("PATCH", "/api/v1/device/attachments/7c1e09ab"),
        ("PUT", artifact.as_str()),
        ("GET", "/api/v1/device/connect"),
        ("DELETE", "/api/v1/device"),
    ];
    let mut all = Vec::new();
    for (method, path) in calls {
        let answer = reqwest::Client::new()
            .request(method.parse().unwrap(), format!("{}{path}", env.base))
            .header("authorization", authorization)
            // Asks for a WebSocket where there is one; the answer comes before the upgrade.
            .header("connection", "upgrade")
            .header("upgrade", "websocket")
            .header("sec-websocket-version", "13")
            .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")
            .header("x-content-sha256", "00")
            .header("x-file-name", "a.png")
            .header("content-type", "application/json")
            .body(r#"{"in_use_indicator":"hidden"}"#)
            .send()
            .await
            .unwrap();
        let status = answer.status().as_u16();
        all.push((
            format!("{method} {path}"),
            status,
            answer.text().await.unwrap_or_default(),
        ));
    }
    all
}

fn a_key() -> String {
    format!("Extend-Device {}", ids::new_secret(ids::DEVICE_CREDENTIAL_PREFIX))
}

async fn ready(env: &Env) -> u16 {
    reqwest::get(format!("{}/readyz", env.base))
        .await
        .unwrap()
        .status()
        .as_u16()
}

#[tokio::test]
async fn a_database_without_any_device_doesnt_unpair_the_ones_that_ask() {
    let env = common::start().await;
    let key = a_key();
    for (call, status, text) in answers(&env, &key).await {
        assert_eq!(status, 503, "{call}: {text}");
        assert!(text.contains("stays paired"), "{call}: {text}");
    }
    // A key that isn't one says nothing about the data.
    for (call, status, text) in answers(&env, "Extend-Device nonsense").await {
        assert_eq!(status, 401, "{call}: {text}");
    }

    // With another device in it the data is there, so this key is no longer paired.
    let alice = common::login(&env, "c:alice").await;
    let (device_id, theirs) = common::pair(&env, &alice, extend_protocol::DeviceOs::Macos, "Mac", &[]).await;
    for (call, status, text) in answers(&env, &key).await {
        assert_eq!(status, 401, "{call}: {text}");
    }

    // A removed device is still a row: its own key gets the 401 that makes its app start again.
    let (status, text) = common::api(&env, "DELETE", &format!("/api/v2/devices/{device_id}"), &alice, None).await;
    assert_eq!(status, 204, "{text}");
    for (call, status, text) in answers(&env, &format!("Extend-Device {theirs}")).await {
        assert_eq!(status, 401, "{call}: {text}");
    }
}

#[tokio::test]
async fn without_its_database_no_device_is_unpaired() {
    let env = common::start().await;
    let alice = common::login(&env, "c:alice").await;
    let (_, theirs) = common::pair(&env, &alice, extend_protocol::DeviceOs::Macos, "Mac", &[]).await;
    assert_eq!(ready(&env).await, 204);

    let admin = std::env::var("EXTEND_TEST_ADMIN_URL")
        .unwrap_or_else(|_| "postgres://extend:extend@127.0.0.1:5440/postgres".into());
    let name = env.pool.connect_options().get_database().unwrap().to_owned();
    let mut admin = <sqlx::PgConnection as sqlx::Connection>::connect(&admin).await.unwrap();
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP DATABASE {name} WITH (FORCE)")))
        .execute(&mut admin)
        .await
        .unwrap();

    assert_eq!(ready(&env).await, 503);
    for key in [
        format!("Extend-Device {theirs}"),
        a_key(),
        "Extend-Device nonsense".into(),
    ] {
        for (call, status, text) in answers(&env, &key).await {
            assert!(status >= 500, "{call} with {key:.20}: {status} {text}");
        }
    }
    let waiting = reqwest::Client::new()
        .get(format!("{}/api/v1/enrollments/{}", env.base, Uuid::now_v7()))
        .header(
            "authorization",
            format!("Extend-Enrollment {}", ids::new_secret(ids::ENROLLMENT_SECRET_PREFIX)),
        )
        .send()
        .await
        .unwrap();
    assert!(waiting.status().is_server_error(), "{}", waiting.status());
}

#[tokio::test]
async fn a_database_without_its_tables_unpairs_nobody() {
    // Never migrated: the server doesn't start at all.
    let (url, data) = common::database("empty").await;
    let config = common::config(url, "127.0.0.1:9".parse().unwrap(), data, Default::default());
    let refused = extend_service::build(config).await.err().expect("it must not start");
    assert!(refused.to_string().contains("migrate"), "{refused:#}");

    // The tables go while it runs.
    let env = common::start().await;
    let alice = common::login(&env, "c:alice").await;
    let (_, theirs) = common::pair(&env, &alice, extend_protocol::DeviceOs::Macos, "Mac", &[]).await;
    sqlx::query("DROP SCHEMA extend CASCADE")
        .execute(&env.pool)
        .await
        .unwrap();
    for key in [format!("Extend-Device {theirs}"), a_key()] {
        for (call, status, text) in answers(&env, &key).await {
            assert!(status >= 500, "{call}: {status} {text}");
        }
    }
}
