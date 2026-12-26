//! Health, version negotiation, contract discovery, and where Extend's accounts come from.

use std::sync::Arc;

use axum::Extension;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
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
