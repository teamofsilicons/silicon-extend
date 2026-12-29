//! What Silicon Accounts' events do in Extend (`POST /webhooks/accounts`).
//!
//! | event | effect |
//! |---|---|
//! | `account.id_changed` | the cached public id changes; everything stays keyed on the uuid |
//! | `account.updated` | cached name, photo and custodian, when the event's version is newer |
//! | `silicon.custodian_changed` | the new custodian sees the Silicon; the grants the previous custodian gave it end (their sessions end as `access_removed`); other Carbons' grants stay, and their devices' logs say the custodian changed |
//! | `membership.signed_out` (`app_revoked`) | Extend revoked one sign-in (a logout): what that account runs ends as in `POST /api/v2/auth/logout` (only sessions started before the logout; a no-op when the logout already ended them), its other sign-ins stay valid |
//! | `membership.signed_out` (any other reason), `membership.access_removed` | tokens issued before the event are refused; a Silicon's sessions end, a Carbon's Silicons' sessions on their pairs end; held proofs end; pairs and grants stay |
//! | `account.deleted` | as above, and: a Carbon's pairs end (their devices are unpaired); a Silicon's grants are archived and its wake requests withdrawn; the account shows as "deleted account" in others' history |
//!
//! Every effect is idempotent, so a retried delivery is harmless.
//!
//! **When no event arrives.** Silicon Accounts repeats a delivery for 72 hours and then gives up. A
//! sign-out needs no event to count: every request asks Accounts, and what ran ends when it is
//! idle. A removed access or a deleted account does, so [`catch_up`] asks for those once an hour. A
//! paired device's connection isn't tied to a sign-in: pairs and grants outlive one (table above).

use std::collections::HashSet;
use std::time::Duration;

use extend_protocol::ErrorCode;
use extend_protocol::model::{EndReason, MemberKind, WakeEndReason};
use silicon_accounts_client::{AppUser, Received, WebhookEvent, WebhookPayload};
use time::OffsetDateTime;

use crate::db::World;
use crate::domain::{self, GrantEnd, RevokeScope};
use crate::error::{AppError, AppResult};
use crate::hub::Phase;
use crate::lease::Lease;
use crate::state::{AppState, Shared};

/// Shared receiver name for Silicon Accounts' `account_events` stream across all copies of Extend.
pub const EVENT_RECEIVER_NAME: &str = "main";
/// How long to wait before retrying after Accounts refuses the event stream (e.g. 409 before a
/// stream subscription is registered).
const STREAM_REFUSED_PAUSE: Duration = Duration::from_secs(60);

/// The account an event is about.
fn account_of(event: &WebhookEvent) -> Option<&str> {
    match &event.payload {
        WebhookPayload::AccountIdChanged(d) => Some(&d.uuid),
        WebhookPayload::AccountUpdated(d) => Some(&d.uuid),
        WebhookPayload::AccountDeleted(d) | WebhookPayload::MembershipAccessRemoved(d) => Some(&d.uuid),
        WebhookPayload::MembershipSignedOut(d) => Some(&d.uuid),
        WebhookPayload::CustodianChanged(d) => Some(&d.uuid),
        _ => None,
    }
}

/// Applies one verified event exactly once (deduplicated on `event_id`, serialized per account).
pub async fn receive(state: &AppState, event: &WebhookEvent) -> AppResult<()> {
    let world = World::production();
    let account = account_of(event).map(str::to_owned);
    // One event per account at a time, on any copy, without holding a database connection while
    // it is applied.
    let name = format!("accounts-event {}", account.as_deref().unwrap_or(&event.event_id));
    let Some(turn) = Lease::take(&state.pool, state.hub.copy_id, &name, Duration::from_secs(35)).await? else {
        return Err(AppError::new(
            ErrorCode::ServiceUnavailable,
            "Another event of this account is still being applied; send this one again.",
        ));
    };
    let done = receive_in_turn(state, &world, event, account.as_deref()).await;
    turn.release().await;
    done
}

async fn receive_in_turn(
    state: &AppState,
    world: &World,
    event: &WebhookEvent,
    account: Option<&str>,
) -> AppResult<()> {
    let seen: bool = sqlx::query_scalar(sql!(
        "SELECT EXISTS (SELECT 1 FROM {} WHERE event_id = $1)",
        world.t("accounts_events")
    ))
    .bind(&event.event_id)
    .fetch_one(&state.pool)
    .await?;
    if seen {
        tracing::info!(event_id = %event.event_id, "Silicon Accounts event already applied; acknowledged");
        return Ok(());
    }
    let mut identities: Vec<&str> = account.into_iter().collect();
    match &event.payload {
        WebhookPayload::AccountUpdated(d) => {
            if let Some(a) = &d.account {
                identities.push(a.uuid.as_str());
                if let Some(custodian) = &a.custodian {
                    identities.push(custodian.uuid.as_str());
                }
            }
        }
        WebhookPayload::CustodianChanged(d) => {
            if let Some(custodian) = &d.from {
                identities.push(custodian.uuid.as_str());
            }
            if let Some(custodian) = &d.to {
                identities.push(custodian.uuid.as_str());
            }
        }
        _ => {}
    }
    let retired: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM extend.accounts_uuid128_map WHERE old_uuid=ANY($1))")
            .bind(identities)
            .fetch_one(&state.pool)
            .await?;
    if !retired {
        apply(state, world, event).await?;
    }

    sqlx::query(sql!(
        "INSERT INTO {} (event_id, event_type, account_uuid, occurred_at) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
        world.t("accounts_events")
    ))
    .bind(&event.event_id)
    .bind(&event.event_type)
    .bind(if retired { None } else { account })
    .bind(event.occurred_at)
    .execute(&state.pool)
    .await?;
    Ok(())
}

async fn apply(state: &AppState, world: &World, event: &WebhookEvent) -> AppResult<()> {
    let at = event.occurred_at.unwrap_or_else(OffsetDateTime::now_utc);
    let directory = &state.accounts.directory;
    match &event.payload {
        WebhookPayload::Ping => tracing::info!(event_id = %event.event_id, "Silicon Accounts ping"),
        WebhookPayload::AccountIdChanged(d) => {
            let kind = d.kind.map(|k| match k {
                silicon_accounts_client::AccountKind::Carbon => MemberKind::Carbon,
                silicon_accounts_client::AccountKind::Silicon => MemberKind::Silicon,
            });
            directory.set_id(&d.uuid, kind, &d.new_id, at).await?;
            state.accounts.forget(&d.uuid).await;
            tracing::info!(uuid = %d.uuid, from = %d.old_id, to = %d.new_id, "account id changed");
        }
        WebhookPayload::AccountUpdated(d) => {
            if let Some(a) = &d.account {
                let applied = directory.apply_update(a).await?;
                tracing::info!(uuid = %d.uuid, changed = ?d.changed, applied, "account updated");
            }
            state.accounts.forget(&d.uuid).await;
        }
        WebhookPayload::CustodianChanged(d) => {
            let to = d.to.as_ref().map(|t| (t.uuid.as_str(), t.id.as_str()));
            let cached = directory.set_custodian(&d.uuid, to).await?;
            let previous = d.from.as_ref().map(|f| f.uuid.clone()).or(cached);
            state.accounts.forget(&d.uuid).await;
            if let Some(prev) = previous.filter(|p| Some(p.as_str()) != to.map(|t| t.0)) {
                custodian_changed(state, world, &d.uuid, &prev).await?;
            }
            if to.is_none() {
                let system = domain::system_member();
                let ended =
                    domain::end_silicon_sessions(state, world, &d.uuid, Some(at), EndReason::AccessRemoved, &system)
                        .await?;
                tracing::info!(uuid = %d.uuid, sessions = ?ended, "Silicon has no custodian; ended its sessions");
            }
            state.hub.recheck_account(&d.uuid).await;
        }
        WebhookPayload::MembershipSignedOut(d) => {
            if d.reason.as_deref() == Some("app_revoked") {
                // Extend revoked one sign-in of the account: a logout (one machine's CLI, or the
                // website). `POST /api/v2/auth/logout` already ended what it runs; when the CLI or
                // website could only revoke at Silicon Accounts directly, it ends now. Sessions
                // started after the logout stay, and the account's other sign-ins stay valid.
                let kind = directory.get(&d.uuid).await?.map(|r| r.kind());
                let ended = logged_out(state, world, &d.uuid, kind, Some(at), &domain::system_member()).await?;
                tracing::info!(uuid = %d.uuid, sessions = ?ended, "one sign-in of the account at Extend ended; its other sign-ins stay");
            } else {
                tracing::info!(uuid = %d.uuid, reason = ?d.reason, "the account signed out of Extend everywhere");
                access_ended(state, world, &d.uuid, at).await?;
            }
        }
        WebhookPayload::MembershipAccessRemoved(d) => {
            tracing::info!(uuid = %d.uuid, "the account removed Extend's access");
            access_ended(state, world, &d.uuid, at).await?;
        }
        WebhookPayload::AccountDeleted(d) => {
            tracing::info!(uuid = %d.uuid, "the account was deleted");
            deleted(state, world, &d.uuid, at).await?;
        }
        _ => {
            tracing::info!(event_id = %event.event_id, event_type = %event.event_type, "Silicon Accounts event Extend doesn't act on; acknowledged")
        }
    }
    Ok(())
}

/// One sign-in of an account at Extend ended (a logout): the proofs Extend holds for it end, and
/// what it runs ends: a Silicon's sessions (`silicon_logged_out`), or for a Carbon both the
/// sessions of the Silicons they gave access to through their own pairs (`access_removed`, never
/// another Carbon's side) and the Carbon's own sessions on organization devices. With
/// `started_before`, sessions started later are left alone. Tokens stay valid: the account may be
/// signed in elsewhere. Returns the sessions it ended.
pub async fn logged_out(
    state: &AppState,
    world: &World,
    uuid: &str,
    kind: Option<MemberKind>,
    started_before: Option<OffsetDateTime>,
    actor: &extend_protocol::model::Member,
) -> AppResult<Vec<String>> {
    state.accounts.forget(uuid).await;
    state.proofs.drop_account(uuid).await;
    match kind {
        Some(MemberKind::Silicon) => {
            domain::end_silicon_sessions(state, world, uuid, started_before, EndReason::SiliconLoggedOut, actor).await
        }
        Some(MemberKind::Carbon) | None => {
            let mut ended =
                domain::end_carbon_side(state, world, uuid, started_before, EndReason::AccessRemoved, actor).await?;
            ended.extend(
                domain::end_silicon_sessions(state, world, uuid, started_before, EndReason::SiliconLoggedOut, actor)
                    .await?,
            );
            Ok(ended)
        }
    }
}

/// The account's sign-ins at Extend ended: tokens issued before `at` are refused, its running work
/// ends, and the proofs Extend held for it end. Pairs and grants stay. So do sessions started after
/// `at`: the event may arrive late, when the account has signed in again.
pub async fn access_ended(state: &AppState, world: &World, uuid: &str, at: OffsetDateTime) -> AppResult<()> {
    let directory = &state.accounts.directory;
    let kind = directory.get(uuid).await?.map(|r| r.kind());
    directory.revoke_before(uuid, at).await?;
    state.accounts.forget(uuid).await;
    state.proofs.drop_account(uuid).await;
    let system = domain::system_member();
    match kind {
        Some(MemberKind::Silicon) => {
            let ended =
                domain::end_silicon_sessions(state, world, uuid, Some(at), EndReason::SiliconLoggedOut, &system)
                    .await?;
            crate::wake::withdraw(
                state,
                world,
                crate::wake::Withdraw::Silicon { silicon_id: uuid },
                WakeEndReason::AccessRemoved,
            )
            .await;
            stop_pending_requests(state, world, uuid, "The Silicon signed out of Extend before delivery.").await?;
            tracing::info!(uuid, sessions = ?ended, "ended the Silicon's sessions");
        }
        Some(MemberKind::Carbon) | None => {
            let mut ended =
                domain::end_carbon_side(state, world, uuid, Some(at), EndReason::AccessRemoved, &system).await?;
            ended.extend(
                domain::end_silicon_sessions(state, world, uuid, Some(at), EndReason::SiliconLoggedOut, &system)
                    .await?,
            );
            tracing::info!(uuid, sessions = ?ended, "ended the Carbon's sessions and the sessions on their pairs");
        }
    }
    Ok(())
}

/// Receives Silicon Accounts' `account_events` stream on the copy that holds the
/// `"accounts-events"` lease, passing each event into [`receive`] and running [`catch_up`] on
/// `Reset`. Stops cleanly when this copy enters stopping phase so another copy takes over at once.
pub fn spawn_receiver(state: Shared) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let Some(receiver) = state.accounts.api().event_receiver(EVENT_RECEIVER_NAME) else {
            return;
        };
        let mut phases = state.hub.phases();
        while *phases.borrow_and_update() == Phase::Running {
            let wait = match Lease::try_take(&state.pool, state.hub.copy_id, "accounts-events").await {
                Ok(Ok(lease)) => {
                    let pause = run_stream(&state, &receiver, &lease, &mut phases).await;
                    lease.release().await;
                    if *phases.borrow() != Phase::Running {
                        return;
                    }
                    pause
                }
                Ok(Err(left)) => left.clamp(Duration::from_secs(1), Duration::from_secs(15)),
                Err(sqlx_closed) if state.pool.is_closed() => {
                    tracing::debug!(error = %sqlx_closed, "Accounts event receiver ends with the database pool");
                    return;
                }
                Err(e) => {
                    tracing::warn!(error = %e, "taking the Accounts event stream lease failed");
                    Duration::from_secs(5)
                }
            };
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                _ = phases.changed() => {}
            }
        }
    })
}

async fn run_stream(
    state: &Shared,
    receiver: &silicon_accounts_client::EventReceiver,
    lease: &Lease,
    phases: &mut tokio::sync::watch::Receiver<Phase>,
) -> Duration {
    let world = World::production();
    let unfinished = std::sync::Arc::new(tokio::sync::Mutex::new(HashSet::new()));
    let lease_lost = async {
        while lease.held() {
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    };
    let stopping = async {
        let _ = phases.wait_for(|p| *p != Phase::Running).await;
    };
    let running = receiver.run(|received| {
        let state = state.clone();
        let world = world.clone();
        let unfinished = unfinished.clone();
        async move {
            match received {
                Received::Event(ev) => {
                    let bytes = match serde_json::to_vec(&ev.data) {
                        Ok(b) => b,
                        Err(e) => {
                            tracing::error!(cursor = ev.id, error = %e, "could not serialize Accounts stream event");
                            return Ok(());
                        }
                    };
                    match silicon_accounts_client::parse_webhook(&bytes) {
                        Ok(event) => receive(&state, &event).await,
                        Err(e) => {
                            tracing::error!(cursor = ev.id, event_type = %ev.event_type, error = %e, "Accounts stream event could not be parsed; skipped");
                            Ok(())
                        }
                    }
                }
                Received::Reset => {
                    let mut unfinished = unfinished.lock().await;
                    catch_up(&state, &world, &mut unfinished).await.map(|_| ())
                }
                _ => Ok(()),
            }
        }
    });
    tokio::select! {
        refused = running => {
            tracing::warn!(
                code = %refused.code(),
                message = %refused.message(),
                "Silicon Accounts refused the account_events stream; retrying in 60 s (the webhook remains active)"
            );
            STREAM_REFUSED_PAUSE
        }
        () = lease_lost => Duration::from_secs(1),
        () = stopping => Duration::ZERO,
    }
}

/// Asks Silicon Accounts which accounts are deleted or took Extend's access away, and does for each
/// what its event would have done, if that never arrived. When Accounts doesn't answer, nothing
/// happens to anybody. `unfinished` keeps the accounts it failed on for the next time: a removed
/// access counts as applied from its first step on. Returns how many accounts it caught up on.
pub async fn catch_up(state: &AppState, world: &World, unfinished: &mut HashSet<String>) -> AppResult<usize> {
    let asked_at = OffsetDateTime::now_utc();
    let api = state.accounts.api();
    let deleted = api.users_with("deleted").await?;
    let removed = api.users_with("access_removed").await?;
    let (mut done, mut failed) = (0, None);
    for (user, is_deleted) in deleted
        .iter()
        .map(|u| (u, true))
        .chain(removed.iter().map(|u| (u, false)))
    {
        let again = unfinished.contains(&user.uuid);
        match catch_up_on(state, world, user, is_deleted, again, asked_at).await {
            Ok(caught_up) => {
                unfinished.remove(&user.uuid);
                done += usize::from(caught_up);
            }
            // The others don't wait for this one.
            Err(e) => {
                tracing::warn!(uuid = %user.uuid, error = %e, "catching up on an account failed");
                unfinished.insert(user.uuid.clone());
                failed = Some(e);
            }
        }
    }
    failed.map_or(Ok(done), Err)
}

async fn catch_up_on(
    state: &AppState,
    world: &World,
    user: &AppUser,
    is_deleted: bool,
    again: bool,
    asked_at: OffsetDateTime,
) -> AppResult<bool> {
    if !again && !unheard(state, user, is_deleted).await? {
        return Ok(false);
    }
    // The same turn as `receive`: the event itself may arrive right now.
    let name = format!("accounts-event {}", user.uuid);
    let Some(turn) = Lease::take(&state.pool, state.hub.copy_id, &name, Duration::from_secs(35)).await? else {
        return Err(AppError::new(
            ErrorCode::ServiceUnavailable,
            "An event of this account is still being applied.",
        ));
    };
    let result = async {
        if !again && !unheard(state, user, is_deleted).await? {
            return Ok(false);
        }
        if is_deleted {
            deleted(state, world, &user.uuid, asked_at).await?;
        } else {
            access_ended(state, world, &user.uuid, asked_at).await?;
        }
        tracing::warn!(uuid = %user.uuid, status = %user.status, "Silicon Accounts' event about this account never arrived; caught up");
        Ok(true)
    }
    .await;
    turn.release().await;
    result
}

/// Whether Extend knows the account and never applied its deletion or the end of its access. Only
/// `deleted_at` says so for a deletion: a look at the profile sets the status alone.
async fn unheard(state: &AppState, user: &AppUser, is_deleted: bool) -> AppResult<bool> {
    let Some(known) = state.accounts.directory.get(&user.uuid).await? else {
        return Ok(false);
    };
    if known.deleted_at.is_some() {
        return Ok(false);
    }
    // Access ends after the last sign-in; one applied since then is this one.
    Ok(is_deleted
        || known
            .revoked_before
            .is_none_or(|at| user.last_signed_in_at.is_some_and(|signed_in| signed_in > at)))
}

async fn stop_pending_requests(state: &AppState, world: &World, silicon: &str, why: &str) -> AppResult<()> {
    sqlx::query(sql!(
        "UPDATE {} SET delivery = 'failed', last_error = $2, ting_next_at = NULL WHERE from_id = $1 AND delivery = 'pending'",
        world.t("requests")
    ))
    .bind(silicon)
    .bind(why)
    .execute(&state.pool)
    .await?;
    Ok(())
}

/// `account.deleted`.
pub async fn deleted(state: &AppState, world: &World, uuid: &str, at: OffsetDateTime) -> AppResult<()> {
    let kind = state.accounts.directory.get(uuid).await?.map(|r| r.kind());
    access_ended(state, world, uuid, at).await?;
    let system = domain::system_member();
    match kind {
        Some(MemberKind::Carbon) => {
            let pairs: Vec<String> = sqlx::query_scalar(sql!(
                "SELECT device_id FROM {} WHERE owner_id = $1 AND removed_at IS NULL AND host_device_id IS NULL",
                world.t("devices")
            ))
            .bind(uuid)
            .fetch_all(&state.pool)
            .await?;
            for device_id in pairs {
                domain::unpair_with(
                    state,
                    world,
                    &device_id,
                    EndReason::DeviceRemoved,
                    &system,
                    serde_json::json!({"reason": "account_deleted"}),
                )
                .await?;
            }
        }
        Some(MemberKind::Silicon) => {
            domain::revoke_grants(
                state,
                world,
                RevokeScope::Silicon { silicon_id: uuid },
                GrantEnd::AccountDeleted,
                &system,
            )
            .await?;
        }
        None => {}
    }
    // The account's own details go: rows of the old telemetry table (kept before 4.1; Extend records
    // no telemetry) no longer name it, and its Ting enrolment record (when and why it was enrolled)
    // is dropped.
    sqlx::query(sql!(
        "UPDATE {} SET member_id = NULL WHERE member_id = $1",
        world.t("telemetry")
    ))
    .bind(uuid)
    .execute(&state.pool)
    .await?;
    sqlx::query(sql!(
        "DELETE FROM {} WHERE account_uuid = $1",
        world.t("ting_enrolments")
    ))
    .bind(uuid)
    .execute(&state.pool)
    .await?;
    state.accounts.directory.mark_deleted(uuid, at).await?;
    Ok(())
}

/// A Silicon's custodian changed from `previous`: the grants `previous` gave it end; other Carbons'
/// grants stay, and their devices' logs say the custodian changed.
async fn custodian_changed(state: &AppState, world: &World, silicon: &str, previous: &str) -> AppResult<()> {
    let system = domain::system_member();
    let ended = domain::revoke_grants(
        state,
        world,
        RevokeScope::Granter {
            carbon_id: previous,
            silicon_id: silicon,
        },
        GrantEnd::CustodianChanged,
        &system,
    )
    .await?;
    let kept: Vec<String> = sqlx::query_scalar(sql!(
        "SELECT device_id FROM {} WHERE silicon_id = $1",
        world.t("device_access")
    ))
    .bind(silicon)
    .fetch_all(&state.pool)
    .await?;
    let shown = state.accounts.directory.public_id(silicon).await;
    for device_id in &kept {
        domain::log(
            state,
            world,
            device_id,
            &system,
            "custodian_changed",
            None,
            serde_json::json!({"silicon_id": shown, "silicon_uuid": silicon}),
        )
        .await;
    }
    tracing::info!(
        silicon,
        grants_ended = ended.len(),
        grants_kept = kept.len(),
        "a Silicon's custodian changed"
    );
    Ok(())
}
