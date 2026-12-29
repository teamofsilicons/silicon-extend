//! A call names its API version itself, so nothing is asked first. Only a refusal about versions
//! makes the client ask the service what it speaks.

use std::sync::{Arc, Mutex};

use silicon_extend_client::Client;
use silicon_extend_client::protocol::ErrorCode;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

/// Answers each `(path, status, body)`, and notes the request lines it got.
async fn service(answers: &'static [(&'static str, u16, &'static str)]) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let noted = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                if socket.read(&mut byte).await.unwrap_or(0) == 0 {
                    break;
                }
                head.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&head).into_owned();
            let path = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
            noted.lock().unwrap().push(head.to_ascii_lowercase());
            let (_, status, body) = answers.iter().find(|a| a.0 == path).expect("a known path");
            let answer = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    });
    (base, seen)
}

#[tokio::test]
async fn a_call_carries_its_version_and_asks_for_nothing_first() {
    let (base, seen) = service(&[(
        "/v1/me",
        403,
        r#"{"type":"error","data":{"code":"no_access","message":"No."}}"#,
    )])
    .await;
    let client = Client::builder(&base).build().unwrap();
    let e = client.authed("token").me().await.unwrap_err();
    // Another refusal comes back as it is, without a question.
    assert_eq!(client.explain(e).await.code(), ErrorCode::NoAccess);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].contains("silicon-extend-api-version: 2"), "{seen:?}");
}

#[tokio::test]
async fn a_refusal_about_versions_is_explained_by_the_service() {
    let (base, seen) = service(&[
        (
            "/v1/me",
            400,
            r#"{"type":"error","data":{"code":"api_version_unsupported","message":"Refused."}}"#,
        ),
        (
            "/api/version",
            400,
            r#"{"type":"error","data":{"code":"api_version_unsupported","message":"No API version in common.","hint":"Update the CLI."}}"#,
        ),
    ])
    .await;
    let client = Client::builder(&base).build().unwrap();
    let e = client.authed("token").me().await.unwrap_err();
    let e = client.explain(e).await;
    assert_eq!(e.api().unwrap().message, "No API version in common.");
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_service_from_before_these_addresses_is_named_as_the_reason() {
    let (base, _) = service(&[
        (
            "/v1/me",
            404,
            r#"{"type":"error","data":{"code":"unknown_command","message":"No such endpoint in the Extend API."}}"#,
        ),
        (
            "/api/version",
            200,
            r#"{"type":"version","data":{"api_version":2,"supported":[1,2],"service_version":"4.2.0"}}"#,
        ),
    ])
    .await;
    let client = Client::builder(&base).build().unwrap();
    let e = client.authed("token").me().await.unwrap_err();
    let e = client.explain(e).await;
    assert_eq!(e.code(), ErrorCode::ApiVersionUnsupported);
    assert!(e.api().unwrap().message.contains("4.2.0"), "{e}");
}
