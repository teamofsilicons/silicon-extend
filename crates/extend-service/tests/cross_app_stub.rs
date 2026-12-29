//! Extend at other apps, against HTTP stand-ins: Ting (sent as Extend with an App verification
//! proof; recipients enrolled with their own User verification proof) and Briefcase (a Silicon's
//! files stored, shared and trashed with its User verification proof). No IAM, no Team header.

mod common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{post, put};
use common::*;
use extend_protocol::ErrorCode;
use extend_service::accounts::local::LocalAccounts;
use extend_service::files::{BriefcaseFiles, FileStore as _, NewFile, Recipient, trash_operation_id};
use extend_service::ting::{Notifier as _, TingNotifier};
use serde_json::{Value, json};
use uuid::Uuid;

/// How Ting's server refuses: its status, code and message.
fn ting_refuses(status: u16, code: &str, message: &str) -> Response {
    let body = json!({"error": {"code": code, "message": message}});
    (StatusCode::from_u16(status).unwrap(), axum::Json(body)).into_response()
}

/// Ting's check of a proof (silicon-ting, `auth.rs`): `Bearer sap_…`, and the scope of the path. This
/// is its refusal, if it refuses. The stand-in for Silicon Accounts says which scopes it issued.
fn ting_refuses_proof(accounts: &LocalAccounts, h: &HeaderMap, kind: &str, scope: &str) -> Option<Response> {
    let header = auth(h);
    let token = header.strip_prefix("Bearer ").filter(|t| t.starts_with("sap_"));
    let issued = accounts
        .issued_proofs()
        .iter()
        .any(|p| p["kind"] == kind && p["receiving_app"] == "ting" && p["scopes"] == json!([scope]));
    if issued && token.is_some_and(|t| accounts.proof_valid(t)) {
        return None;
    }
    Some(ting_refuses(
        403,
        "permission_denied",
        "This account or proof cannot perform this operation.",
    ))
}

/// Every call a stand-in got: (path, Authorization, body).
type Calls = Arc<Mutex<Vec<(String, String, Value)>>>;

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    base
}

fn auth(h: &HeaderMap) -> String {
    h.get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}

fn forbidden_headers(h: &HeaderMap) {
    for gone in [
        "x-org-id",
        "x-iam-obo-access-token",
        "x-iam-obo-access-proof",
        "x-testing-application-secret",
    ] {
        assert!(!h.contains_key(gone), "{gone} must not be sent");
    }
}

/// Ting as its server answers (silicon-ting `a589182`): it refuses the wrong header, the wrong scope,
/// a field it doesn't know and a name with a dot in it, and it knows only the types registered.
fn ting(calls: Calls, accounts: Arc<LocalAccounts>) -> Router {
    let known: Arc<Mutex<Vec<Value>>> = Arc::default();
    let (types, for_types, for_subs) = (known.clone(), accounts.clone(), accounts.clone());
    let (c1, c2, c3) = (calls.clone(), calls.clone(), calls);
    Router::new()
        .route(
            "/v1/apps/{app}/types",
            post(
                move |Path(app): Path<String>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
                    c1.lock().unwrap().push(("types".into(), auth(&h), b.clone()));
                    if let Some(no) = ting_refuses_proof(&for_types, &h, "app_verification", "types.manage") {
                        return no;
                    }
                    let name = b["type"].as_str().unwrap_or_default();
                    let tingid = name.strip_prefix(&format!("{app}.")).unwrap_or_default();
                    if tingid.is_empty() || !tingid.bytes().all(|c| c.is_ascii_alphanumeric()) {
                        return ting_refuses(400, "invalid_input", "tingid must be alphanumeric, without nesting.");
                    }
                    let mut fields: Vec<_> = b.as_object().unwrap().keys().cloned().collect();
                    fields.sort();
                    if fields != ["description", "schema", "type"] {
                        return ting_refuses(400, "invalid_input", "Unknown or missing field");
                    }
                    let mut types = types.lock().unwrap();
                    match types.iter().find(|t| t["type"] == b["type"]) {
                        Some(t) if *t != b => {
                            ting_refuses(409, "type_exists", "This type already has a different definition.")
                        }
                        Some(_) => (StatusCode::OK, axum::Json(b)).into_response(),
                        None => {
                            types.push(b.clone());
                            (StatusCode::CREATED, axum::Json(b)).into_response()
                        }
                    }
                },
            ),
        )
        .route(
            "/v1/tings",
            post(move |h: HeaderMap, body: Bytes| async move {
                forbidden_headers(&h);
                let b: Value = serde_json::from_slice(&body).unwrap();
                c2.lock().unwrap().push(("/v1/tings".into(), auth(&h), b.clone()));
                if let Some(why) = extend_service::ting::refusal("extend", &b) {
                    return ting_refuses(400, "invalid_input", &why);
                }
                if let Some(no) = ting_refuses_proof(&accounts, &h, "app_verification", "tings.send") {
                    return no;
                }
                if !known.lock().unwrap().iter().any(|t| t["type"] == b["type"]) {
                    return ting_refuses(404, "not_found", "no type");
                }
                match b["key"].as_str() {
                    Some("again") => ting_refuses(409, "idempotency_conflict", "seen"),
                    Some("not-enrolled") => ting_refuses(403, "recipient_not_registered", "no"),
                    _ => (
                        StatusCode::CREATED,
                        axum::Json(json!({"id": "tng_1", "status": "accepted"})),
                    )
                        .into_response(),
                }
            }),
        )
        .route(
            "/v1/subscriptions",
            post(move |h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
                forbidden_headers(&h);
                c3.lock()
                    .unwrap()
                    .push(("/v1/subscriptions".into(), auth(&h), b.clone()));
                if let Some(no) = ting_refuses_proof(&for_subs, &h, "user_verification", "subscriptions.register") {
                    return no;
                }
                if let Some(k) = b.as_object().unwrap().keys().find(|k| *k != "app_id" && *k != "for") {
                    return ting_refuses(400, "invalid_input", &format!("Unknown field: {k}"));
                }
                // sous switched Extend off in Ting. It stays off, whatever Extend sends.
                let active = b["for"] != uuid("si:sous");
                axum::Json(json!({"id": "sub_1", "app_id": b["app_id"], "for": b["for"], "active": active}))
                    .into_response()
            }),
        )
}

#[tokio::test]
async fn ting_is_sent_as_extend_and_recipients_enrol_with_their_own_proof() {
    let env = start().await;
    let calls: Calls = Arc::default();
    let base = serve(ting(calls.clone(), env.state.accounts.local.clone().unwrap())).await;
    let ting = TingNotifier::new(base, "extend".into(), env.state.proofs.clone());
    let body = |key: &str| {
        extend_service::ting::body(
            "extend",
            "deviceWoken",
            &uuid("si:chef"),
            key,
            json!({"wake_id": "w", "device_id": "d", "device_name": "Pixel", "now": "free", "summary": "Pixel is awake."}),
        )
    };
    // Ting knows none of Extend's types until Extend registers them.
    let e = ting.send_frozen(&body("too-early")).await.unwrap_err();
    assert_eq!(
        extend_service::ting::missing_type(&e).as_deref(),
        Some("extend.deviceWoken")
    );
    for _ in 0..2 {
        for ty in &extend_service::ting::ALL_TYPES {
            ting.register_type(ty).await.unwrap();
        }
    }
    // A type Ting has with another description stays as it is, and Extend goes on.
    let other = extend_protocol::ting::TingType {
        description: "Another description",
        ..extend_protocol::ting::WOKEN
    };
    ting.register_type(&other).await.unwrap();
    ting.send_frozen(&body("first")).await.unwrap();
    // Ting already has it (a retry after a lost answer): delivered.
    ting.send_frozen(&body("again")).await.unwrap();
    let e = ting.send_frozen(&body("not-enrolled")).await.unwrap_err();
    assert!(extend_service::ting::not_registered(&e), "{e:?}");
    // What Ting refuses is said as it is.
    let mut old = body("old");
    old["type"] = json!("extend.device.woken");
    let e = ting.send_frozen(&old).await.unwrap_err();
    assert!(e.0.message.contains("400 invalid_input"), "{e:?}");
    // One App verification proof, for Ting, to send: reused for every send.
    let local = env.accounts();
    let sends: Vec<_> = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.0 == "/v1/tings")
        .cloned()
        .collect();
    assert_eq!(sends.len(), 5);
    assert!(
        sends
            .iter()
            .all(|c| c.1 == sends[0].1 && c.1.starts_with("Bearer sap_")),
        "{sends:?}"
    );
    let issued: Vec<(Value, Value, Value)> = local
        .issued_proofs()
        .iter()
        .map(|p| (p["kind"].clone(), p["receiving_app"].clone(), p["scopes"].clone()))
        .collect();
    let app = |scope: &str| (json!("app_verification"), json!("ting"), json!([scope]));
    assert_eq!(issued, [app("tings.send"), app("types.manage")]);
    // Enrolling chef: chef's own proof, addressed by uuid.
    let token = login(&env, "si:chef").await;
    let chef = env.state.accounts.authenticate(&token).await.unwrap();
    ting.register_recipient(&chef, false).await.unwrap();
    let (_, proof, sub) = calls
        .lock()
        .unwrap()
        .iter()
        .find(|c| c.0 == "/v1/subscriptions")
        .cloned()
        .unwrap();
    assert_eq!(sub, json!({"app_id": "extend", "for": uuid("si:chef")}));
    assert!(proof.starts_with("Bearer sap_") && proof != sends[0].1);
    let user = local
        .issued_proofs()
        .into_iter()
        .find(|p| p["kind"] == "user_verification")
        .unwrap();
    assert_eq!(
        (user["receiving_app"].as_str(), user["user"].as_str()),
        (Some("ting"), Some(uuid("si:chef").as_str()))
    );
    // Once per process for a Silicon (a Carbon's enrolment is recorded in the database).
    ting.register_recipient(&chef, false).await.unwrap();
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.0 == "/v1/subscriptions")
            .count(),
        1
    );
    // Whoever switched Extend off in Ting hears where to switch it on.
    let token = login(&env, "si:sous").await;
    let sous = env.state.accounts.authenticate(&token).await.unwrap();
    let e = ting.register_recipient(&sous, true).await.unwrap_err();
    assert_eq!(e.code(), ErrorCode::Conflict);
    assert!(
        e.0.message.contains("turned Extend's notifications off in Ting"),
        "{e:?}"
    );
}

#[derive(Default)]
struct Briefcase {
    calls: Vec<(String, String, Value)>,
}

#[tokio::test]
async fn a_silicons_files_go_to_its_briefcase_with_its_own_proof() {
    let env = start().await;
    let state: Arc<Mutex<Briefcase>> = Arc::default();
    let entry = Uuid::now_v7();
    let upload = Uuid::now_v7();
    let record = |s: &Arc<Mutex<Briefcase>>, path: &str, h: &HeaderMap, b: Value| {
        forbidden_headers(h);
        s.lock().unwrap().calls.push((path.to_owned(), auth(h), b));
    };
    let app = Router::new()
        .route("/api/v1/obo/uploads/reserve", post(move |State(s): State<Arc<Mutex<Briefcase>>>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
            record(&s, "reserve", &h, b);
            axum::Json(json!({"state": "reserved", "upload_id": upload, "capability": "cap-1"}))
        }))
        .route("/api/v1/obo/uploads/{id}/content", put(move |State(s): State<Arc<Mutex<Briefcase>>>, h: HeaderMap, Path(id): Path<Uuid>, body: Bytes| async move {
            assert_eq!(id, upload);
            // Briefcase's transfer: the capability, and the drive (the Silicon's uuid) it belongs
            // to; never a proof or a token.
            assert_eq!(h["x-briefcase-upload-capability"], "cap-1");
            assert_eq!(h["x-org-id"], uuid("si:chef").as_str());
            assert!(!h.contains_key("authorization"), "no credential on the transfer");
            s.lock().unwrap().calls.push(("content".into(), auth(&h), json!({"bytes": body.len()})));
            axum::Json(json!({"state": "staged", "upload_id": upload}))
        }))
        .route("/api/v1/obo/uploads/commit", post(move |State(s): State<Arc<Mutex<Briefcase>>>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
            record(&s, "commit", &h, b);
            axum::Json(json!({"state": "committed", "published_entry_id": entry}))
        }))
        .route("/api/v1/obo/invitations", post(move |State(s): State<Arc<Mutex<Briefcase>>>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
            record(&s, "invitations", &h, b);
            axum::Json(json!({"invitation_id": "inv_1"}))
        }))
        .route("/api/v1/obo/entries/trash", post(move |State(s): State<Arc<Mutex<Briefcase>>>, h: HeaderMap, axum::Json(b): axum::Json<Value>| async move {
            record(&s, "trash", &h, b);
            Response::from(StatusCode::NO_CONTENT.into_response())
        }))
        .with_state(state.clone());
    let base = serve(app).await;
    let files = BriefcaseFiles::new(
        base,
        "https://briefcase.example".into(),
        "extend".into(),
        env.state.proofs.clone(),
    );
    let chef = env
        .state
        .accounts
        .authenticate(&login(&env, "si:chef").await)
        .await
        .unwrap();
    // Without a proof held for chef (it never used Extend since), trashing waits.
    let e = files.destroy(&uuid("si:chef"), entry).await.unwrap_err();
    assert_eq!(e.code(), ErrorCode::ServiceUnavailable);
    let alice = uuid("c:alice");
    let stored = files
        .store(
            &chef,
            NewFile {
                operation_id: Uuid::now_v7(),
                name: "shot.png",
                content_type: "image/png",
                bytes: b"\x89PNG".to_vec().into(),
                owner_carbon: Some(Recipient {
                    uuid: &alice,
                    id: "c:alice",
                }),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (stored.file_id, stored.shared_with.as_deref()),
        (entry, Some(alice.as_str()))
    );
    assert!(
        stored.url.starts_with(&format!(
            "https://briefcase.example/org/{}/apps/extend/shot-",
            uuid("si:chef")
        )),
        "{}",
        stored.url
    );
    let calls = state.lock().unwrap().calls.clone();
    let order: Vec<&str> = calls.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(order, vec!["reserve", "content", "commit", "invitations"]);
    let proof = &calls[0].1;
    assert!(proof.starts_with("Proof sap_"), "{proof}");
    assert!(
        calls.iter().filter(|c| c.0 != "content").all(|c| &c.1 == proof),
        "one proof for the whole store"
    );
    assert_eq!(
        calls[3].2["invitation"]["principal"],
        json!({"type": "carbon", "id": alice})
    );
    assert_eq!(calls[3].2["invitation"]["access"], json!(["read", "update"]));
    // The proof is chef's, for Briefcase, with exactly the scopes Extend uses there.
    let issued = env.accounts().issued_proofs();
    assert_eq!(issued.len(), 1);
    assert_eq!(issued[0]["user"], uuid("si:chef"));
    assert_eq!(
        issued[0]["scopes"],
        json!(extend_service::proofs::BRIEFCASE_WRITE_SCOPES)
    );
    // Self-destruct later, with the proof Extend keeps: the same trash operation every retry.
    files.destroy(&uuid("si:chef"), entry).await.unwrap();
    let trash = state
        .lock()
        .unwrap()
        .calls
        .iter()
        .find(|c| c.0 == "trash")
        .cloned()
        .unwrap();
    assert_eq!(
        trash.2,
        json!({"operation_id": trash_operation_id(entry), "entry_id": entry})
    );
    assert_eq!(&trash.1, proof);
}
