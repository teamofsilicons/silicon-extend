//! Health, version negotiation, contract discovery, and where Extend's accounts come from.

use std::{
    collections::BTreeMap,
    fs,
    process::Command,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use axum::extract::{MatchedPath, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json, extract::Request, middleware::Next};
use extend_protocol::account::AccountsInfo;
use extend_protocol::model::VersionInfo;
use extend_protocol::{API_VERSION_HEADER, ErrorCode, SUPPORTED_VERSIONS_HEADER};

use super::ok;
use crate::error::{AppError, AppResult};
use crate::state::{AppState, Shared};
use crate::versions::{Lifecycle, Registry, path_major};

/// `/live`: the process runs. Asks nobody.
pub async fn live() -> StatusCode {
    StatusCode::NO_CONTENT
}

/// `/healthz`: the process runs, with the status expected by the load balancer.
pub async fn healthz() -> StatusCode {
    StatusCode::OK
}

static STARTED: OnceLock<Instant> = OnceLock::new();
static REQUESTS_TOTAL: AtomicU64 = AtomicU64::new(0);
static REQUESTS_BY_ENDPOINT: OnceLock<Mutex<BTreeMap<String, u64>>> = OnceLock::new();

/// Counts requests for `/health` metrics, excluding the metrics request itself.
pub async fn count_requests(request: Request, next: Next) -> axum::response::Response {
    STARTED.get_or_init(Instant::now);
    let endpoint = request
        .extensions()
        .get::<MatchedPath>()
        .map(|matched| matched.as_str().to_owned())
        .unwrap_or_else(|| "<unmatched>".to_owned());
    if !matches!(endpoint.as_str(), "/health" | "/healthz" | "/readyz") {
        REQUESTS_TOTAL.fetch_add(1, Ordering::Relaxed);
        let mut by_endpoint = REQUESTS_BY_ENDPOINT
            .get_or_init(|| Mutex::new(BTreeMap::new()))
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *by_endpoint.entry(endpoint).or_default() += 1;
    }
    next.run(request).await
}

/// `/health`: a small process and request snapshot for operators.
pub async fn health() -> impl axum::response::IntoResponse {
    Json(snapshot())
}

fn snapshot() -> serde_json::Value {
    let by_endpoint = REQUESTS_BY_ENDPOINT
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .map(|values| values.clone())
        .unwrap_or_default();
    let (memory_used, memory_total) = memory();
    let (storage_used, storage_total) = storage();
    serde_json::json!({
        "status": "ok", "service": "silicon-extend",
        "uptime_seconds": STARTED.get_or_init(Instant::now).elapsed().as_secs(),
        "memory": {"used_bytes": memory_used, "total_bytes": memory_total},
        "storage": {"used_bytes": storage_used, "total_bytes": storage_total},
        "requests_total": REQUESTS_TOTAL.load(Ordering::Relaxed),
        "requests_by_endpoint": by_endpoint,
        "process": {"pid": std::process::id()}
    })
}

fn memory() -> (Option<u64>, Option<u64>) {
    let used = fs::read_to_string("/proc/self/status").ok().and_then(|status| {
        status.lines().find_map(|line| {
            line.strip_prefix("VmRSS:")?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
                .map(|kb| kb * 1024)
        })
    });
    let total = fs::read_to_string("/proc/meminfo").ok().and_then(|info| {
        info.lines().find_map(|line| {
            line.strip_prefix("MemTotal:")?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
                .map(|kb| kb * 1024)
        })
    });
    (used, total)
}

fn storage() -> (Option<u64>, Option<u64>) {
    let Ok(output) = Command::new("df").args(["-kP", "/"]).output() else {
        return (None, None);
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let Some(line) = stdout.lines().nth(1) else {
        return (None, None);
    };
    let mut fields = line.split_whitespace();
    let total = fields
        .nth(1)
        .and_then(|value| value.parse::<u64>().ok())
        .map(|kb| kb * 1024);
    let used = fields
        .next()
        .and_then(|value| value.parse::<u64>().ok())
        .map(|kb| kb * 1024);
    (used, total)
}

#[cfg(test)]
mod health_tests {
    #[test]
    fn health_snapshot_has_stable_fields() {
        let value = super::snapshot();
        for key in [
            "status",
            "service",
            "uptime_seconds",
            "memory",
            "storage",
            "requests_total",
            "requests_by_endpoint",
            "process",
        ] {
            assert!(value.get(key).is_some(), "missing {key}");
        }
    }
}

/// `/ready`: this copy can take requests: its database answers, and it isn't stopping. Never asks
/// Silicon Accounts: a problem there must not take every copy out.
pub async fn ready(State(state): State<Shared>) -> Response {
    match not_ready(&state).await {
        None => StatusCode::NO_CONTENT.into_response(),
        Some(why) => (StatusCode::SERVICE_UNAVAILABLE, why).into_response(),
    }
}

/// `/readyz`: the load balancer's readiness probe, with a 200 for a ready copy.
pub async fn readyz(State(state): State<Shared>) -> Response {
    match not_ready(&state).await {
        None => (StatusCode::OK, "ok").into_response(),
        Some(why) => (StatusCode::SERVICE_UNAVAILABLE, why).into_response(),
    }
}

/// Why this copy can't take requests; `None` when it can.
pub async fn not_ready(state: &AppState) -> Option<String> {
    if state.hub.phase() != crate::hub::Phase::Running {
        return Some("stopping".into());
    }
    sqlx::query("SELECT 1 FROM extend_global.schema_versions LIMIT 1")
        .execute(&state.pool)
        .await
        .err()
        .map(|e| format!("database unavailable: {e}"))
}

pub async fn negotiate(Extension(versions): Extension<Arc<Registry>>, headers: HeaderMap) -> AppResult<Response> {
    // A client too old to send the header predates every major after 1.
    let raw = headers
        .get(SUPPORTED_VERSIONS_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("1");
    let theirs: Vec<u32> = raw.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    let ours = versions.negotiable();
    let Some(agreed) = theirs.iter().copied().filter(|v| ours.contains(v)).max() else {
        // A client that only speaks retired majors is told why and what to do.
        if let Some(m) = theirs
            .iter()
            .filter_map(|v| versions.majors().iter().find(|m| m.api_version == *v).cloned())
            .filter(|m| m.state == Lifecycle::Sunset)
            .max_by_key(|m| m.api_version)
        {
            let theirs_list = theirs.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
            let mut resp = versions
                .sunset_error(
                    &m,
                    &format!("Extend no longer offers it. This client speaks only {theirs_list}."),
                )
                .into_response();
            resp.headers_mut()
                .insert("vary", HeaderValue::from_static(SUPPORTED_VERSIONS_HEADER));
            return Ok(resp);
        }
        return Err(AppError::new(
            ErrorCode::ApiVersionUnsupported,
            format!("No API version in common: the client supports {theirs:?}, Extend supports {ours:?}."),
        )
        .hint("Update the CLI with `silicon-apps update extend` (install it with `silicon-apps install extend`).")
        .details(serde_json::json!({"client": theirs, "service": ours})));
    };
    let mut resp = ok(
        "version",
        VersionInfo {
            api_version: agreed,
            supported: ours,
            service_version: env!("CARGO_PKG_VERSION").into(),
            deprecated: versions.deprecated(),
        },
    );
    resp.headers_mut().insert(API_VERSION_HEADER, HeaderValue::from(agreed));
    resp.headers_mut()
        .insert("vary", HeaderValue::from_static(SUPPORTED_VERSIONS_HEADER));
    if let Some(m) = versions.major(agreed) {
        for (name, value) in versions.deprecation_headers(&m) {
            resp.headers_mut().insert(name, value);
        }
    }
    Ok(resp)
}

/// The compatibility matrix, built from the lifecycle state and configuration (see
/// `crate::versions`): every major with its state, and the client, CLI and app versions that work.
pub async fn contracts(
    State(state): State<Shared>,
    Extension(versions): Extension<Arc<Registry>>,
    uri: Uri,
) -> Response {
    ok(
        "contracts",
        versions.matrix(&state.cfg.device_app_min_version, path_major(uri.path())),
    )
}

/// `GET /api/v2/accounts` (no sign-in): Extend's app id and where to sign in.
pub async fn accounts(State(state): State<Shared>) -> Response {
    ok(
        "accounts",
        AccountsInfo::new(
            state.cfg.app_id.clone(),
            state.accounts.issuer.clone(),
            state.cfg.public_url.clone(),
            state.cfg.website_url.clone(),
            state.cfg.docs_url.clone(),
            state.cfg.repository_url.clone(),
            state.notifier.enabled(),
        ),
    )
}
