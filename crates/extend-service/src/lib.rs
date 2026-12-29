//! The Silicon Extend service: pairing, access, sessions and the relay between Silicons and devices.

// Row tuples from sqlx and handlers that thread world/principal/selection through are clearer
// inline than behind one-off aliases or parameter structs.
#![allow(clippy::type_complexity, clippy::too_many_arguments)]

/// Formats a query whose only dynamic parts are schema-qualified table names built by
/// [`db::World::t`] (from UUIDs, never from caller input) and fixed column lists.
macro_rules! sql {
    ($($t:tt)*) => { sqlx::AssertSqlSafe(format!($($t)*)) };
}

pub mod accounts;
pub mod config;
pub mod db;
pub mod delivery;
pub mod domain;
pub mod error;
pub mod files;
pub mod hub;
pub mod identity;
pub mod lease;
pub mod lifecycle;
pub mod organizations;
pub mod proofs;
pub mod routes;
pub mod scheduler;
pub mod state;
pub mod ting;
pub mod uploads;
pub mod versions;
pub mod wake;

use std::sync::Arc;

use config::{AccountsMode, Config, FilesMode, TingMode};
use state::{AppState, Shared};

/// Brings a database up to date: `extend-service migrate`. It runs once for all copies, before
/// they start, and only adds things, so the version still running keeps working.
pub async fn migrate(pool: &sqlx::PgPool) -> anyhow::Result<()> {
    db::migrate_global(pool).await
}

/// Migrates, then builds: for tests and local use, where one program does both.
pub async fn migrate_and_build(cfg: Config) -> anyhow::Result<Shared> {
    let pool = db::connect(&cfg.database_url).await?;
    migrate(&pool).await?;
    pool.close().await;
    build(cfg).await
}

/// Builds the shared state from configuration: connects the database (which `extend-service
/// migrate` brought up to date), and wires Silicon Accounts, Briefcase and Ting (or their local
/// stand-ins).
pub async fn build(cfg: Config) -> anyhow::Result<Shared> {
    build_with(cfg, None).await
}

/// [`build`] with a local Silicon Accounts stand-in of the caller's: tests give two copies the
/// same one, as they share the real one.
pub async fn build_with(
    mut cfg: Config,
    shared_accounts: Option<Arc<accounts::local::LocalAccounts>>,
) -> anyhow::Result<Shared> {
    // More than one rustls crypto provider is compiled in (sqlx uses ring), so pick one for the
    // process before anything opens a TLS connection.
    let _ = rustls::crypto::ring::default_provider().install_default();
    for v in &cfg.obsolete {
        tracing::warn!(
            variable = %v,
            "this variable belonged to an earlier Extend and is no longer read; remove it"
        );
    }
    if cfg.postmark_token.is_some() && cfg.report_recipients.is_empty() {
        tracing::warn!("EXTEND_REPORT_RECIPIENTS names nobody: bug reports are stored, but not emailed");
    }
    let pool = db::connect_with(&cfg.database_url, cfg.tuning.database_connections).await?;
    db::check_migrated(&pool).await?;
    let uploads = match &cfg.tuning.uploads_bucket {
        Some(bucket) => uploads::Uploads::in_bucket(bucket.clone(), cfg.tuning.s3_endpoint.as_deref()).await,
        None => uploads::Uploads::on_disk(cfg.data_dir.join("uploads"))?,
    };
    let (api, local, issuer): (Arc<dyn accounts::api::AccountsApi>, _, _) = match &cfg.accounts {
        AccountsMode::Sdk { app_secret } => {
            let sdk = accounts::api::SdkApi::new(&cfg.accounts_backend_url, &cfg.app_id, app_secret)?;
            let issuer = match &cfg.accounts_issuer {
                Some(issuer) => issuer.clone(),
                None => sdk.issuer().await?,
            };
            (Arc::new(sdk), None, issuer)
        }
        AccountsMode::Local => {
            let issuer = cfg
                .accounts_issuer
                .clone()
                .unwrap_or_else(|| cfg.accounts_backend_url.clone());
            let local =
                shared_accounts.unwrap_or_else(|| Arc::new(accounts::local::LocalAccounts::new(&issuer, &cfg.app_id)));
            (
                local.clone() as Arc<dyn accounts::api::AccountsApi>,
                Some(local),
                issuer,
            )
        }
    };
    let accounts = accounts::Accounts::new(&cfg.app_id, &issuer, api.clone(), local, pool.clone());
    cfg.accounts_issuer = Some(issuer);
    accounts.prefetch().await;
    let proofs = Arc::new(proofs::ProofStore::new(pool.clone(), cfg.delegation_key.clone(), api));
    let files: files::DynFiles = match &cfg.files {
        FilesMode::Briefcase { api_url, web_url } => Arc::new(files::BriefcaseFiles::new(
            api_url.clone(),
            web_url.clone(),
            cfg.app_id.clone(),
            proofs.clone(),
        )),
        FilesMode::Local => Arc::new(files::LocalFiles::new(&cfg.data_dir.join("files"), &cfg.public_url)?),
    };
    let (notifier, local_ting): (ting::DynNotifier, _) = match &cfg.ting {
        TingMode::Off => {
            tracing::warn!(
                "notifications through Ting are off (SILICON_TING_BACKEND_URL is unset): requests and wake requests are shown on the \
                 website, in the CLI and on the device only"
            );
            (
                Arc::new(ting::OffNotifier {
                    app_id: cfg.app_id.clone(),
                }),
                None,
            )
        }
        TingMode::Ting { base_url } => (
            Arc::new(ting::TingNotifier::new(
                base_url.clone(),
                cfg.app_id.clone(),
                proofs.clone(),
            )),
            None,
        ),
        TingMode::Local => {
            let t = Arc::new(ting::LocalNotifier::default());
            (t.clone(), Some(t))
        }
    };
    tracing::info!(
        accounts = %cfg.accounts_backend_url,
        issuer = %accounts.issuer,
        app_id = %cfg.app_id,
        mode = if matches!(cfg.accounts, AccountsMode::Local) { "local stand-in" } else { "silicon accounts" },
        "signing in with Silicon Accounts"
    );
    let hub = hub::Hub::new(pool.clone(), cfg.delegation_key.as_ref());
    Ok(Arc::new(AppState {
        cfg,
        pool,
        accounts,
        proofs,
        files,
        notifier,
        local_ting,
        hub,
        uploads,
        http: reqwest::Client::new(),
        integration_http: reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(4))
            .timeout(std::time::Duration::from_secs(20))
            .build()?,
    }))
}

/// Serves until the process is told to stop (`SIGTERM`, as a pod is, or Ctrl-C).
pub async fn serve(state: Shared) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(state.cfg.bind).await?;
    let stopping = state.clone();
    tokio::spawn(async move {
        told_to_stop().await;
        tracing::info!("told to stop: no new work, waiting for what still runs");
        stopping.hub.begin_stop();
    });
    serve_on(listener, state).await
}

async fn told_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Serves on an already-bound listener (tests bind port 0).
pub async fn serve_on(listener: tokio::net::TcpListener, state: Shared) -> anyhow::Result<()> {
    let versions = versions::Registry::start(state.pool.clone(), versions::Policy::from_env()?).await?;
    serve_versioned(listener, state, versions).await
}

/// How long a stopping copy still accepts plain requests: the load balancer needs a moment to
/// hear that it isn't ready any more, and a request sent meanwhile must not be refused.
const STILL_ACCEPTING: std::time::Duration = std::time::Duration::from_secs(3);

/// [`serve_on`] with an API version registry the caller started (tests inject a deprecation
/// policy, extra majors and a clock). Returns once this copy was told to stop
/// ([`hub::Hub::begin_stop`]) and nothing runs in it any more.
pub async fn serve_versioned(
    listener: tokio::net::TcpListener,
    state: Shared,
    versions: Arc<versions::Registry>,
) -> anyhow::Result<()> {
    hub::start(state.clone()).await?;
    let timed = scheduler::spawn(state.clone());
    let events_stream = lifecycle::spawn_receiver(state.clone());
    versions.spawn_upkeep();
    tracing::info!(addr = %state.cfg.bind, environment = ?state.cfg.environment, copy = %state.hub.copy_id, "Silicon Extend service listening");
    let app = routes::router(state.clone(), versions).into_make_service_with_connect_info::<std::net::SocketAddr>();
    let mut phases = state.hub.phases();
    let mut stopping = state.hub.phases();
    let limit = std::time::Duration::from_secs(state.cfg.tuning.stop_limit_s);
    let work = async {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = phases.wait_for(|p| *p != hub::Phase::Running).await;
                tokio::time::sleep(STILL_ACCEPTING).await;
            })
            .await?;
        // Devices whose command was asked for at another copy.
        state.hub.quiet().await;
        anyhow::Ok(())
    };
    let too_long = async {
        let _ = stopping.wait_for(|p| *p != hub::Phase::Running).await;
        // The last seconds are for telling whoever still waits what happened.
        tokio::time::sleep(limit.saturating_sub(std::time::Duration::from_secs(5))).await;
        tracing::warn!(
            "commands still run after {} s; answering them with what is known",
            limit.as_secs()
        );
        state.hub.give_up();
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    };
    tokio::select! {
        done = work => done?,
        () = too_long => {}
    }
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), timed).await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), events_stream).await;
    tracing::info!("stopped");
    Ok(())
}
