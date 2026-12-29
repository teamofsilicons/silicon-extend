//! Extend's notifications through Ting: requests for a device in use, and wake requests.
//!
//! Ting takes Silicon Accounts proofs as `Authorization: Bearer sap_…`:
//! - Extend registers its types with an App verification proof for `ting`, scope `types.manage`
//!   ([`Notifier::register_type`]), each time a copy takes over the timed work;
//! - a recipient is enrolled with a User verification proof for receiving app `ting`, scope
//!   `subscriptions.register`, issued while the recipient uses Extend
//!   ([`Notifier::register_recipient`]);
//! - Extend sends with an App verification proof, scope `tings.send` ([`Notifier::send_frozen`]):
//!   Extend notifies as itself, never as one of the people involved;
//! - recipients are addressed by Silicon Accounts uuid.
//!
//! Ting refuses a body with a field it doesn't know, or a type whose name isn't letters and digits.
//! [`refusal`] has its rules, and the stand-ins refuse the same.
//!
//! Delivery is off unless `SILICON_TING_BACKEND_URL` is set ([`OffNotifier`]). Extend works the same
//! without it: requests and wake requests are on the website, in the CLI and on the device, and
//! the start-up log, `GET /api/v2/accounts` and `GET /api/v2/ting-registration` say so.
//!
//! Bodies are frozen: the first attempt's exact body is stored, and every retry resends it
//! unchanged, because Ting answers `409 idempotency_conflict` when the data under a key changes.
//! Such an answer means Ting already has the Ting, so it counts as delivered.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use extend_protocol::ErrorCode;
use extend_protocol::ting::{self as types, TingType};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::accounts::Principal;
use crate::error::{AppError, AppResult};
use crate::proofs::{ProofStore, TING, TING_SEND_SCOPES, TING_SUBSCRIBE_SCOPES, TING_TYPES_SCOPES};

/// `{app}.deviceRequested`: a Silicon asks to use a device another Silicon is using.
pub const DEVICE_REQUESTED: &str = types::DEVICE_REQUESTED.event;
/// `{app}.deviceWakeRequested`: a Silicon asks its Carbon to wake a device.
pub const WAKE_REQUESTED: &str = types::WAKE_REQUESTED.event;
/// `{app}.deviceWoken`: a device a Silicon asked to wake is awake.
pub const WOKEN: &str = types::WOKEN.event;
/// `{app}.deviceWakeDeclined`: a Carbon turned down a request to wake a device.
pub const WAKE_DECLINED: &str = types::WAKE_DECLINED.event;
/// Every type Extend sends, with the description it is registered with.
pub const ALL_TYPES: [TingType; 4] = types::ALL_TYPES;

/// Why nothing was sent while Ting is off.
pub const OFF: &str = "Not sent: notifications through Ting are off on this Extend server (SILICON_TING_BACKEND_URL is unset). \
                       The recipient sees it on the website, in the CLI and on the device.";

/// Why a Ting stored under another type name isn't sent.
pub const OLD_NAME: &str = "Not sent: it was made before Extend's notifications could reach Ting, and old ones aren't sent later. \
                            The recipient sees it on the website, in the CLI and on the device.";

/// A request for a device in use, as a Ting carries it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DeviceRequestTing<'a> {
    pub request_id: Uuid,
    /// The device, by the recipient's own id for it.
    pub device_id: &'a str,
    /// The recipient's own name for the device.
    pub device_name: &'a str,
    /// The asking Silicon's current public id.
    pub from: &'a str,
    /// The recipient: the Silicon using the device (holder route) or the Carbon who gave it access
    /// (carbon route), by uuid.
    pub to: &'a str,
    /// The holder's session: only on the holder route, where the recipient is that session's Silicon.
    pub session_id: Option<&'a str>,
    pub reason: &'a str,
    pub routed_to: extend_protocol::model::RequestRoute,
    /// Carbon route: the website link to the device's page.
    pub link: Option<String>,
}

/// The whole `tings.send` body for a request for a device in use.
pub fn request_body(app_id: &str, t: &DeviceRequestTing<'_>) -> Value {
    let data = match t.routed_to {
        extend_protocol::model::RequestRoute::Carbon => json!({
            "request_id": t.request_id,
            "device_id": t.device_id,
            "device_name": t.device_name,
            "from": t.from,
            "reason": t.reason,
            "routed_to": "carbon",
            "summary": format!(
                "{} asks to use {} ({}), which one of your Silicons is using: {}. Stop it with: extend device stop {}",
                t.from, t.device_name, t.device_id, t.reason, t.device_id
            ),
            "stop": format!("extend device stop {}", t.device_id),
            "link": t.link,
        }),
        _ => json!({
            "request_id": t.request_id,
            "device_id": t.device_id,
            "device_name": t.device_name,
            "from": t.from,
            "session_id": t.session_id,
            "reason": t.reason,
            "summary": format!("{} asks to use {} ({}): {}", t.from, t.device_name, t.device_id, t.reason),
            "end_session": t.session_id.map(|s| format!("extend session end {s}")),
            "routed_to": "holder",
        }),
    };
    body(app_id, DEVICE_REQUESTED, t.to, &t.request_id.to_string(), data)
}

/// A whole `tings.send` body of one of Extend's types, for one recipient (uuid).
pub fn body(app_id: &str, ty: &str, recipient: &str, key: &str, data: Value) -> Value {
    json!({
        "type": format!("{app_id}.{ty}"),
        "for": recipient,
        "key": key,
        "data": data,
        "metadata": {},
    })
}

/// The full type name and the recipient (uuid) of a frozen body.
pub fn body_parts(body: &Value) -> (String, String) {
    let s = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
    (s("type"), s("for"))
}

/// The full name of a type with the app id (`extend.deviceWoken`).
pub fn type_name(app_id: &str, ty: &str) -> String {
    format!("{app_id}.{ty}")
}

/// Whether `full_name` is one of the types Extend sends today.
pub fn is_ours(app_id: &str, full_name: &str) -> bool {
    ALL_TYPES.iter().any(|t| t.full_name(app_id) == full_name)
}

/// The texts every Ting of a type carries in its `data`.
fn always_there(event: &str) -> &'static [&'static str] {
    match event {
        DEVICE_REQUESTED => &[
            "request_id",
            "device_id",
            "device_name",
            "from",
            "reason",
            "routed_to",
            "summary",
        ],
        WAKE_REQUESTED => &["wake_id", "device_id", "device_name", "from", "reason", "summary"],
        WOKEN => &["wake_id", "device_id", "device_name", "now", "summary"],
        WAKE_DECLINED => &["wake_id", "device_id", "device_name", "summary"],
        _ => &[],
    }
}

/// How a type is registered. Ting answers 409 to a registered type that comes with another
/// description or schema, so this changes only together with the type's name. New fields in `data`
/// need no change here: the schema names only what is always there.
pub fn definition(app_id: &str, ty: &TingType) -> Value {
    let fields = always_there(ty.event);
    let properties: serde_json::Map<String, Value> = fields
        .iter()
        .map(|f| ((*f).to_owned(), json!({"type": "string"})))
        .collect();
    json!({
        "type": ty.full_name(app_id),
        "description": ty.description,
        "schema": {"type": "object", "required": fields, "properties": properties},
    })
}

/// Why Ting would refuse `body` from `app_id` as invalid, if it would: the checks of Ting's own
/// server (silicon-ting, `validation.rs` and `Store::draft`) and of the schema Extend registers. The
/// stand-ins for development and tests answer with it, so that they take nothing Ting wouldn't.
pub fn refusal(app_id: &str, body: &Value) -> Option<String> {
    const FIELDS: [&str; 8] = [
        "type",
        "data",
        "metadata",
        "for",
        "from",
        "session_id",
        "key",
        "delivery",
    ];
    let Some(fields) = body.as_object() else {
        return Some("Expected a JSON object.".to_owned());
    };
    if let Some(unknown) = fields.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Some(format!("Unknown field: {unknown}"));
    }
    if let Some(missing) = ["type", "data", "key", "for"]
        .iter()
        .find(|k| !fields.contains_key(**k))
    {
        return Some(format!("Missing field: {missing}"));
    }
    for (name, max) in [("type", 255), ("key", 200), ("for", 255)] {
        let text = body[name].as_str().unwrap_or_default();
        if text.is_empty() || text.len() > max || text.chars().any(char::is_control) {
            return Some(format!(
                "{name} must contain 1–{max} UTF-8 bytes without control characters."
            ));
        }
    }
    let (ty, _) = body_parts(body);
    match ty.split_once('.') {
        Some((app, name)) if !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()) => {
            if app != app_id {
                return Some("The type does not belong to the verified app.".to_owned());
            }
            if let Some(missing) = always_there(name).iter().find(|f| !body["data"][**f].is_string()) {
                return Some(format!(
                    "data does not match this notification type's schema ({missing})."
                ));
            }
        }
        _ => {
            return Some("A type must be <app-id>.<tingid>; tingid must be alphanumeric, without nesting.".to_owned());
        }
    }
    if !body["data"].is_object() || fields.get("metadata").is_some_and(|m| !m.is_object()) {
        return Some("data and metadata must be JSON objects.".to_owned());
    }
    None
}

#[async_trait]
pub trait Notifier: Send + Sync {
    /// Whether Extend delivers through Ting at all.
    fn enabled(&self) -> bool {
        true
    }
    /// Sends one whole body exactly as given (the first attempt and every retry), as Extend.
    async fn send_frozen(&self, body: &Value) -> AppResult<()>;
    /// Makes one of Extend's types known to Ting, as Extend. Ting may know it already.
    async fn register_type(&self, ty: &TingType) -> AppResult<()>;
    /// Lets Ting deliver Extend's notifications to `recipient` from now on, with the recipient's
    /// own agreement (a proof issued from their live sign-in). `force` re-enrols a recipient who
    /// turned Extend off in Ting ("Turn on").
    async fn register_recipient(&self, recipient: &Principal, force: bool) -> AppResult<()>;
    /// The app id Extend's types are named with.
    fn app_id(&self) -> &str;
}

pub type DynNotifier = Arc<dyn Notifier>;

/// Ting is not configured: nothing is sent, and every attempt says why.
pub struct OffNotifier {
    pub app_id: String,
}

#[async_trait]
impl Notifier for OffNotifier {
    fn enabled(&self) -> bool {
        false
    }
    async fn send_frozen(&self, _body: &Value) -> AppResult<()> {
        Err(AppError::new(ErrorCode::ServiceUnavailable, OFF))
    }
    async fn register_type(&self, _ty: &TingType) -> AppResult<()> {
        Ok(())
    }
    async fn register_recipient(&self, _recipient: &Principal, _force: bool) -> AppResult<()> {
        Ok(())
    }
    fn app_id(&self) -> &str {
        &self.app_id
    }
}

pub struct TingNotifier {
    http: reqwest::Client,
    base_url: String,
    app_id: String,
    proofs: Arc<ProofStore>,
    /// Silicons enrolled by this process (Carbons are recorded in the database).
    registered: tokio::sync::Mutex<HashSet<String>>,
}

impl TingNotifier {
    pub fn new(base_url: String, app_id: String, proofs: Arc<ProofStore>) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(20))
                .user_agent(concat!("silicon-extend/", env!("CARGO_PKG_VERSION")))
                .build()
                .unwrap_or_default(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            app_id,
            proofs,
            registered: Default::default(),
        }
    }

    async fn call(&self, proof: &str, what: &str, path: &str, body: &Value) -> AppResult<Value> {
        let resp = self
            .http
            .post(format!("{}{path}", self.base_url))
            .bearer_auth(proof)
            .json(body)
            .send()
            .await
            .map_err(|e| AppError::unavailable("Ting", format!("{what} could not be sent: {e}")))?;
        let status = resp.status().as_u16();
        let json: Value = resp.json().await.unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            return Ok(json);
        }
        let code = json.pointer("/error/code").and_then(Value::as_str).unwrap_or("");
        if what == "tings.send" && status == 409 && code == "idempotency_conflict" {
            return Ok(json);
        }
        Err(ting_error(
            status,
            &json,
            what,
            &self.app_id,
            body.get("type").and_then(Value::as_str),
        ))
    }
}

/// Turns a Ting refusal into an error that says what happened, why, and what to do. `details`
/// carries `ting_status` and `ting_code`, and `missing_type` when Ting doesn't know the type.
pub fn ting_error(status: u16, body: &Value, what: &str, app_id: &str, ting_type: Option<&str>) -> AppError {
    let code = body.pointer("/error/code").and_then(Value::as_str).unwrap_or("no code");
    let message = body
        .pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or("no details");
    let head = format!("Ting refused {what} ({status} {code}: {message})");
    let type_name = ting_type
        .map(str::to_owned)
        .unwrap_or_else(|| type_name(app_id, DEVICE_REQUESTED));
    let mut details = json!({"ting_status": status, "ting_code": code});
    let err = match (status, code) {
        (403, "recipient_not_registered") => AppError::new(
            ErrorCode::NoAccess,
            format!("{head}: the recipient has not enrolled to receive {app_id}'s notifications in Ting yet."),
        )
        .hint(
            "Extend enrols a Silicon at its next session or wake request, and a Carbon at their next pairing or \
             grant; the notification waits. Either can turn them on now with `extend ting on`.",
        ),
        (404, _) if what == "tings.send" => {
            details["missing_type"] = json!(type_name);
            AppError::new(
                ErrorCode::ServiceUnavailable,
                format!("{head}: Ting doesn't know the app type {type_name}; the notification waits."),
            )
            .hint("Extend registers its types in Ting by itself. If this stays, report it with `extend report`.")
        }
        (401, _) => AppError::new(
            ErrorCode::ServiceUnavailable,
            format!("{head}: Ting did not accept the Silicon Accounts proof Extend sent."),
        )
        .hint("It is retried with a fresh proof; if it keeps failing, report it with `extend report`."),
        (403, _) => AppError::new(
            ErrorCode::NoAccess,
            format!("{head}: Extend is not allowed to do this in Ting."),
        )
        .hint("Trying again doesn't change it; report it with `extend report`."),
        (400, _) => AppError::new(
            ErrorCode::ServiceUnavailable,
            format!("{head}: Ting doesn't take what Extend sent."),
        )
        .hint("Trying again doesn't change it; report it with `extend report`."),
        (429, _) => AppError::new(ErrorCode::RateLimited, format!("{head}: Ting is rate limiting."))
            .hint("It is retried shortly."),
        _ => AppError::unavailable("Ting", head),
    };
    err.details(details)
}

/// The full type name Ting doesn't know, when that is why a send failed.
pub fn missing_type(e: &AppError) -> Option<String> {
    e.0.details
        .get("missing_type")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// Whether a send failed because the recipient hasn't enrolled Extend in Ting (or turned it off).
pub fn not_registered(e: &AppError) -> bool {
    e.0.details.get("ting_code").and_then(Value::as_str) == Some("recipient_not_registered")
}

#[async_trait]
impl Notifier for TingNotifier {
    async fn send_frozen(&self, body: &Value) -> AppResult<()> {
        let proof = self.proofs.for_app(TING, TING_SEND_SCOPES).await?;
        self.call(&proof, "tings.send", "/v1/tings", body).await.map(|_| ())
    }

    async fn register_type(&self, ty: &TingType) -> AppResult<()> {
        let proof = self.proofs.for_app(TING, TING_TYPES_SCOPES).await?;
        let path = format!("/v1/apps/{}/types", self.app_id);
        let definition = definition(&self.app_id, ty);
        match self.call(&proof, "types.manage", &path, &definition).await {
            // Ting has the type with another description or schema. It takes Tings of it.
            Err(e) if e.0.details.get("ting_code").and_then(Value::as_str) == Some("type_exists") => {
                tracing::warn!(ty = ty.event, "Ting knows this type with another description or schema");
                Ok(())
            }
            other => other.map(|_| ()),
        }
    }

    async fn register_recipient(&self, recipient: &Principal, force: bool) -> AppResult<()> {
        if recipient.is_silicon() && !force && self.registered.lock().await.contains(&recipient.uuid) {
            return Ok(());
        }
        let proof = self.proofs.for_user(recipient, TING, TING_SUBSCRIBE_SCOPES).await?;
        let body = json!({"app_id": self.app_id, "for": recipient.uuid});
        let grant = self
            .call(&proof, "subscriptions.register", "/v1/subscriptions", &body)
            .await?;
        if grant.get("active").and_then(Value::as_bool) == Some(false) {
            // Whoever switched an app off in Ting is the only one who can switch it on again.
            return Err(AppError::new(
                ErrorCode::Conflict,
                format!("{} has turned Extend's notifications off in Ting.", recipient.id),
            )
            .hint("Turn them on again in Ting, in its settings for Extend."));
        }
        if recipient.is_silicon() {
            self.registered.lock().await.insert(recipient.uuid.clone());
        }
        Ok(())
    }

    fn app_id(&self) -> &str {
        &self.app_id
    }
}

/// Records Tings without sending them anywhere (development and tests). It refuses what Ting would
/// refuse ([`refusal`]). Tests can make it answer with an injected missing type, an unenrolled
/// recipient, or as unreachable.
#[derive(Default)]
pub struct LocalNotifier {
    /// Every first Ting accepted: `{"type", "for", "key", "data"}`. Keys are
    /// idempotent like the real Ting service, so a concurrent retry does not add a notification.
    pub sent: tokio::sync::Mutex<Vec<Value>>,
    /// Recipients enrolled (uuids), once each.
    pub registered: tokio::sync::Mutex<Vec<String>>,
    /// Full type names Ting answers 404 for.
    pub missing: std::sync::Mutex<HashSet<String>>,
    /// Answer `recipient_not_registered` for recipients never enrolled.
    pub require_registration: AtomicBool,
    /// Answer every send with a 503, as an unreachable Ting.
    pub unavailable: AtomicBool,
}

impl LocalNotifier {
    /// The recorded Tings of one type (by its event, `deviceWoken`).
    pub async fn sent_of(&self, event: &str) -> Vec<Value> {
        self.sent
            .lock()
            .await
            .iter()
            .filter(|t| t["type"].as_str().is_some_and(|ty| ty.ends_with(event)))
            .cloned()
            .collect()
    }

    /// Makes Ting answer 404 for `event` (or answer again, with `false`).
    pub fn set_missing(&self, event: &str, missing: bool) {
        let key = type_name("extend", event);
        let mut m = self.missing.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if missing {
            m.insert(key);
        } else {
            m.remove(&key);
        }
    }

    fn refuse(status: u16, code: &str, message: &str, body: &Value) -> AppError {
        let (ty, _) = body_parts(body);
        ting_error(
            status,
            &json!({"error": {"code": code, "message": message}}),
            "tings.send",
            "extend",
            Some(&ty),
        )
    }
}

#[async_trait]
impl Notifier for LocalNotifier {
    async fn send_frozen(&self, body: &Value) -> AppResult<()> {
        let (ty, recipient) = body_parts(body);
        if self.unavailable.load(Ordering::Relaxed) {
            return Err(AppError::unavailable(
                "Ting",
                "the local stand-in is set to be unreachable",
            ));
        }
        if let Some(why) = refusal("extend", body) {
            return Err(Self::refuse(400, "invalid_input", &why, body));
        }
        if self
            .missing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&ty)
        {
            return Err(Self::refuse(404, "not_found", "local Ting stand-in", body));
        }
        if self.require_registration.load(Ordering::Relaxed) && !self.registered.lock().await.contains(&recipient) {
            return Err(Self::refuse(
                403,
                "recipient_not_registered",
                "local Ting stand-in",
                body,
            ));
        }
        let mut sent = self.sent.lock().await;
        if body
            .get("key")
            .is_some_and(|key| sent.iter().any(|old| old.get("key") == Some(key)))
        {
            return Ok(());
        }
        tracing::info!(to = recipient, ty, "local Ting: sent");
        sent.push(json!({
            "type": ty,
            "for": recipient,
            "key": body.get("key"),
            "data": body.get("data"),
        }));
        Ok(())
    }

    async fn register_type(&self, ty: &TingType) -> AppResult<()> {
        let name = ty.full_name("extend");
        let unknown = self
            .missing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&name);
        if unknown || self.unavailable.load(Ordering::Relaxed) {
            return Err(AppError::unavailable(
                "Ting",
                "the local stand-in is set to take no types",
            ));
        }
        Ok(())
    }

    async fn register_recipient(&self, recipient: &Principal, _force: bool) -> AppResult<()> {
        if self.unavailable.load(Ordering::Relaxed) {
            return Err(AppError::unavailable(
                "Ting",
                "the local stand-in is set to be unreachable",
            ));
        }
        let mut registered = self.registered.lock().await;
        if !registered.contains(&recipient.uuid) {
            tracing::info!(recipient = recipient.id, "local Ting: recipient enrolled");
            registered.push(recipient.uuid.clone());
        }
        Ok(())
    }

    fn app_id(&self) -> &str {
        "extend"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn local_notifier_accepts_one_notification_per_key() {
        let notifier = LocalNotifier::default();
        let body = json!({
            "type": "extend.deviceWakeRequested",
            "for": "carbon-uuid",
            "key": "wake:test:1",
            "data": {"wake_id": "w", "device_id": "d", "device_name": "Pixel", "from": "si:chef", "reason": "r", "summary": "s"}
        });
        let (first, second) = tokio::join!(notifier.send_frozen(&body), notifier.send_frozen(&body));
        first.unwrap();
        second.unwrap();
        assert_eq!(notifier.sent.lock().await.len(), 1);
    }

    #[test]
    fn refusals_say_what_why_and_what_to_do() {
        let body = json!({"error":{"code":"recipient_not_registered","message":"The app does not have permission to notify this recipient."}});
        let e = ting_error(403, &body, "tings.send", "extend", None);
        assert_eq!(e.code(), ErrorCode::NoAccess);
        assert!(
            e.0.message.contains("the recipient has not enrolled") && e.0.message.contains("recipient_not_registered"),
            "{}",
            e.0.message
        );
        assert!(not_registered(&e));
        let e = ting_error(
            404,
            &json!({"error":{"code":"not_found","message":"Not found."}}),
            "tings.send",
            "extend",
            Some("extend.deviceWakeRequested"),
        );
        assert!(e.0.message.contains("extend.deviceWakeRequested"));
        assert_eq!(missing_type(&e).as_deref(), Some("extend.deviceWakeRequested"));
        assert_eq!(
            ting_error(502, &Value::Null, "tings.send", "extend", None).code(),
            ErrorCode::ServiceUnavailable
        );
    }

    /// What Ting's own server refuses. The system test found the first two in what Extend sent.
    #[test]
    fn the_stand_ins_refuse_what_ting_refuses() {
        let good = || {
            let data: serde_json::Map<String, Value> = always_there(WOKEN)
                .iter()
                .map(|f| ((*f).to_owned(), json!("x")))
                .collect();
            body("extend", WOKEN, "B0bUuid1", "woken:1", Value::Object(data))
        };
        assert_eq!(refusal("extend", &good()), None);
        let with = |field: &str, value: Value| {
            let mut b = good();
            b[field] = value;
            refusal("extend", &b).unwrap_or_else(|| panic!("{field} was taken: {b}"))
        };
        assert!(with("type", json!("extend.device.woken")).contains("must be alphanumeric"));
        assert!(with("type", json!("extend.device_woken")).contains("must be alphanumeric"));
        assert!(with("type", json!("deviceWoken")).contains("must be alphanumeric"));
        assert!(with("type", json!("ting.deviceWoken")).contains("does not belong"));
        assert_eq!(with("for_id", json!("c:bob")), "Unknown field: for_id");
        assert!(with("key", json!("k".repeat(201))).starts_with("key must contain"));
        assert!(with("data", json!({"wake_id": "x"})).contains("schema (device_id)"));
        assert!(with("metadata", json!([])).contains("JSON objects"));
        let mut b = good();
        b.as_object_mut().unwrap().remove("for");
        assert_eq!(refusal("extend", &b).as_deref(), Some("Missing field: for"));
    }

    #[test]
    fn types_are_registered_with_what_every_ting_carries() {
        for ty in ALL_TYPES {
            let d = definition("extend", &ty);
            assert!(is_ours("extend", d["type"].as_str().unwrap()), "{d}");
            assert_eq!(d["description"], ty.description);
            let required = d["schema"]["required"].as_array().unwrap();
            assert!(!required.is_empty(), "{d}");
            for f in required {
                assert_eq!(d["schema"]["properties"][f.as_str().unwrap()]["type"], "string", "{d}");
            }
        }
        for old in ["extend.device.requested", "extend.device.woken", "deviceWoken", ""] {
            assert!(!is_ours("extend", old), "{old}");
        }
    }

    #[test]
    fn request_bodies_address_recipients_by_uuid_and_carry_no_other_side() {
        let t = DeviceRequestTing {
            request_id: Uuid::nil(),
            device_id: "0d44e1f2",
            device_name: "Family TV",
            from: "si:chef",
            to: "B0bUuid1",
            session_id: None,
            reason: "OTP",
            routed_to: extend_protocol::model::RequestRoute::Carbon,
            link: Some("https://extend.teamofsilicons.com/devices/0d44e1f2".into()),
        };
        let b = request_body("extend", &t);
        assert_eq!(b["for"], "B0bUuid1");
        assert_eq!(refusal("extend", &b), None, "{b}");
        assert_eq!(b["data"]["from"], "si:chef");
        assert!(b.get("org_id").is_none());
        assert_eq!(
            b["data"]["summary"],
            "si:chef asks to use Family TV (0d44e1f2), which one of your Silicons is using: OTP. Stop it with: extend device stop 0d44e1f2"
        );
        for gone in ["session_id", "end_session", "team"] {
            assert!(b["data"].get(gone).is_none(), "{gone}: {b}");
        }
    }
}
