//! Live connections, shared by every running copy of the service.
//!
//! A device's socket ends in one copy, but a command for it can arrive at any other. So:
//!
//! - `extend_global.connections` says which copy holds each device's socket. A connection's number
//!   comes from one database sequence: it identifies the connection and says which is newer.
//! - `extend_global.copies` holds one heartbeat per copy. A connection counts only while its copy's
//!   heartbeat is fresh, so a crashed copy's devices never look online for long.
//! - A frame for a device on another copy is put, sealed, into `extend_global.relay`, and `NOTIFY`
//!   carries nothing but "look". The receiving copy deletes what it reads, so a frame is handed
//!   over at most once: a command is never sent twice. Answers come back the same way.
//! - `extend_global.turns` orders the commands of one session across copies.
//!
//! These tables are UNLOGGED: nothing in them outlives the connections they describe, and typed
//! text or a credential never reaches a backup. After a database crash they are empty, and each
//! copy puts its own connections back.
//!
//! Pongs stay in memory. Being online costs no write per device: each copy writes its own heartbeat
//! and, about once a minute, `last_seen_at` for all its devices in one statement.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use extend_protocol::Capability;
use extend_protocol::frames::{CommandOutcome, ServiceFrame};
use extend_protocol::model::MissingCapability;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use sqlx::postgres::PgListener;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::proofs::GrantKey;
use crate::state::Shared;

pub type DeviceKey = (String, String); // (world schema, device id)

/// How recently a connection must have answered a ping for a new one replacing it to count as a
/// take-over (logged as `connection_replaced` on the pair).
pub const LIVE_WITHIN: Duration = Duration::from_secs(30);
/// How often a copy says it is there.
const BEAT_EVERY: Duration = Duration::from_secs(10);
/// A copy that said nothing for this long is gone, and so are its connections (used in SQL).
pub const COPY_GONE_S: i32 = 25;
/// How long a device whose copy stopped counts as coming back: apps reconnect after 0–1 s.
pub const COMING_BACK_S: i32 = 8;
/// How often `last_seen_at` is written for all connected devices of a copy.
const SEEN_EVERY: Duration = Duration::from_secs(60);
/// The relay table is read when `NOTIFY` says so, and at least this often.
const LOOK_EVERY: Duration = Duration::from_secs(30);
/// How long a command's answer waits for the copy that asked. One that missed the `NOTIFY` finds it
/// at its next look, so this is longer than that.
const ANSWER_WAITS: Duration = Duration::from_secs(60);
const _: () = assert!(ANSWER_WAITS.as_secs() > LOOK_EVERY.as_secs() + 10);
/// The channel every copy listens on, besides its own.
const EVERYONE: &str = "extend_all";

#[derive(Debug, Clone, Default)]
pub struct AttachedState {
    pub online: bool,
    pub capabilities: Vec<Capability>,
    pub missing: Vec<MissingCapability>,
}

/// What a device's socket loop is asked to do.
#[derive(Debug)]
pub enum Out {
    Frame(ServiceFrame),
    /// A newer connection took this one's place. `log`: this one was live, and the copy that took
    /// it over doesn't know, so this side logs it.
    Superseded {
        log: bool,
    },
    /// Close so that the app reconnects (never "unpaired", never "superseded").
    Reconnect,
}

/// What access re-check an announcement asks running commands to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecheckTarget {
    Device(String),
    Account(String),
}

/// What other copies announce (ids only, never content).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    SessionEnded(String),
    /// A command in this session finished: the next one may go.
    Turn(String),
    /// Something earlier than the next planned look at the timed work may be due.
    Work,
    /// Notifications may have been missed: look for yourself.
    Look,
    /// Access on a device or for an account may have changed: matching commands re-check now.
    RecheckAccess(RecheckTarget),
}

struct Conn {
    conn_id: i64,
    tx: mpsc::UnboundedSender<Out>,
    /// When this connection last answered a ping.
    last_pong_at: Option<Instant>,
    /// What the app said it can do beyond 1.0 (`hello.features`).
    features: Vec<String>,
    /// Only reports from this connection establish whether its carried devices are online.
    attached: HashMap<DeviceKey, AttachedState>,
    /// Carried devices that were online on the copy this connection moved from. They count as
    /// online until this connection reports them, for at most [`COMING_BACK_S`].
    expected: Vec<String>,
    since: Instant,
}

impl Conn {
    fn online(&self, child: &DeviceKey) -> bool {
        match self.attached.get(child) {
            Some(a) => a.online,
            None => {
                self.since.elapsed() < Duration::from_secs(COMING_BACK_S as u64) && self.expected.contains(&child.1)
            }
        }
    }
    fn attached_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .attached
            .iter()
            .filter(|(_, a)| a.online)
            .map(|((_, id), _)| id.clone())
            .collect();
        ids.sort();
        ids
    }
}

/// A command handed to a socket of this copy that has no answer yet.
struct InFlight {
    key: DeviceKey,
    /// The copy whose request waits for the answer.
    from: Uuid,
    /// Whether it reached the socket. One that didn't surely never ran.
    written: bool,
}

/// How a command ended, as the copy holding the device's socket says it.
#[derive(Debug, Serialize, Deserialize)]
enum Reply {
    Done(CommandOutcome),
    /// The connection ended after the command was sent: it may have run.
    Dropped,
    /// It never reached the device.
    NotDelivered,
}

struct Waiting {
    key: DeviceKey,
    tx: oneshot::Sender<Reply>,
    /// The device's connection moved to another copy: the answer comes from there.
    moved: bool,
}

/// What one copy tells another through the relay table (sealed).
#[derive(Serialize, Deserialize)]
enum Relayed {
    Frame {
        key: DeviceKey,
        conn_id: i64,
        frame: ServiceFrame,
    },
    Command {
        key: DeviceKey,
        conn_id: i64,
        id: Uuid,
        from: Uuid,
        frame: ServiceFrame,
    },
    Answer {
        id: Uuid,
        reply: Reply,
    },
}

#[derive(Default)]
struct Memory {
    conns: HashMap<DeviceKey, Conn>,
    enrollments: HashMap<Uuid, mpsc::UnboundedSender<()>>,
    waiting: HashMap<Uuid, Waiting>,
    in_flight: HashMap<Uuid, InFlight>,
}

#[derive(Debug)]
pub enum SendError {
    Offline,
    Timeout,
    Dropped,
}

/// Where a device's connection is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Here {
        conn_id: i64,
    },
    There {
        conn_id: i64,
        copy: Uuid,
    },
    /// Its copy is stopping or just stopped: the app reconnects to another one in a moment.
    Moving,
    Offline,
}

/// Stopping, step by step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Running,
    /// No new work; sockets without a running command close.
    Stopping,
    /// The time is up: whatever still runs is answered honestly ("it may have run").
    GivingUp,
}

pub struct Hub {
    /// This copy.
    pub copy_id: Uuid,
    pool: PgPool,
    key: GrantKey,
    memory: Mutex<Memory>,
    /// One reader of the relay at a time, so frames are handed over in the order they were sent.
    reading: tokio::sync::Mutex<()>,
    events: broadcast::Sender<Event>,
    phase: watch::Sender<Phase>,
}

/// Stops waiting for a command's answer when the request that asked is gone.
struct Waiter<'a> {
    hub: &'a Hub,
    id: Uuid,
    /// The relay frame that may still be undelivered.
    frame: Option<i64>,
}

impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        self.hub.memory().waiting.remove(&self.id);
        if let Some(frame) = self.frame {
            let pool = self.hub.pool.clone();
            tokio::spawn(async move {
                let _ = sqlx::query("DELETE FROM extend_global.relay WHERE frame_id = $1")
                    .bind(frame)
                    .execute(&pool)
                    .await;
            });
        }
    }
}

/// A command's turn in its session; the next one goes when this is dropped.
pub struct Turn {
    pool: PgPool,
    events: broadcast::Sender<Event>,
    session: String,
    ticket: i64,
}

impl Drop for Turn {
    fn drop(&mut self) {
        let (pool, events) = (self.pool.clone(), self.events.clone());
        let (session, ticket) = (std::mem::take(&mut self.session), self.ticket);
        tokio::spawn(async move {
            let sql = "WITH mine AS (DELETE FROM extend_global.turns WHERE ticket = $1 RETURNING session)
                 SELECT pg_notify($2, 'turn ' || session) FROM mine
                  WHERE EXISTS (SELECT 1 FROM extend_global.turns t WHERE t.session = mine.session AND t.ticket <> $1)";
            for wait_ms in [0, 200, 1_000, 5_000] {
                tokio::time::sleep(Duration::from_millis(wait_ms)).await;
                match sqlx::query(sql).bind(ticket).bind(EVERYONE).execute(&pool).await {
                    Ok(_) | Err(sqlx::Error::PoolClosed) => break,
                    Err(e) => tracing::warn!(error = %e, "giving a session's turn back failed; trying again"),
                }
            }
            let _ = events.send(Event::Turn(session));
        });
    }
}

fn channel_of(copy: Uuid) -> String {
    format!("extend_copy_{}", copy.simple())
}

/// Tells every copy to read an account again.
pub async fn announce_account(pool: &PgPool, uuid: &str) {
    if let Err(e) = sqlx::query("SELECT pg_notify($1, $2)")
        .bind(EVERYONE)
        .bind(format!("account {uuid}"))
        .execute(pool)
        .await
    {
        tracing::warn!(error = %e, "telling the other copies that an account changed failed");
    }
}

impl Hub {
    pub fn new(pool: PgPool, key: Option<&GrantKey>) -> Self {
        // Without a key (development only: production refuses to start) the frames are sealed with
        // a fixed one, so the code path is the same everywhere.
        let key = key.map_or_else(
            || GrantKey::derived_from(b"extend development, no key set", "extend-relay"),
            |k| k.derive("extend-relay"),
        );
        Self {
            copy_id: Uuid::new_v4(),
            pool,
            key,
            memory: Mutex::default(),
            reading: tokio::sync::Mutex::default(),
            events: broadcast::channel(1024).0,
            phase: watch::Sender::new(Phase::Running),
        }
    }

    /// Never held across an await.
    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    // ───────────── Connections ─────────────

    /// Registers a device socket, replacing (and superseding) any older one for the same device,
    /// on whichever copy it is. The flag says whether the one it replaced on this copy was live: it
    /// answered a ping within [`LIVE_WITHIN`], so something else took over a working connection (a
    /// copied credential, or a second copy of the app), rather than the app reconnecting after a
    /// drop. When the old one is on another copy, that copy knows and logs it.
    pub async fn register(&self, key: DeviceKey) -> AppResult<(i64, mpsc::UnboundedReceiver<Out>, bool)> {
        #[derive(sqlx::FromRow)]
        struct Old {
            conn_id: i64,
            copy_id: Uuid,
            attached: Vec<String>,
            /// It ended because its copy stopped, or its copy is gone.
            moved: bool,
            beat_at: Option<time::OffsetDateTime>,
        }
        let mut tx = self.pool.begin().await?;
        // One registration per device at a time, so the numbers are given in the order they commit.
        sqlx::query("SELECT pg_advisory_xact_lock(7342020, hashtext($1 || '.' || $2))")
            .bind(&key.0)
            .bind(&key.1)
            .execute(&mut *tx)
            .await?;
        let old: Option<Old> = sqlx::query_as(
            "SELECT c.conn_id, c.copy_id, c.attached, p.beat_at,
                    (c.left_at IS NOT NULL OR p.beat_at IS NULL OR p.beat_at <= now() - make_interval(secs => $3)) AS moved
               FROM extend_global.connections c LEFT JOIN extend_global.copies p ON p.copy_id = c.copy_id
              WHERE c.world = $1 AND c.device_id = $2",
        )
        .bind(&key.0)
        .bind(&key.1)
        .bind(f64::from(COPY_GONE_S))
        .fetch_optional(&mut *tx)
        .await?;
        let expected: Vec<String> = match &old {
            Some(o) if o.copy_id != self.copy_id => o.attached.clone(),
            _ => vec![],
        };
        let conn_id: i64 = sqlx::query_scalar(
            "INSERT INTO extend_global.connections (world, device_id, conn_id, copy_id, expected)
             VALUES ($1, $2, nextval('extend_global.connection_ids'), $3, $4)
             ON CONFLICT (world, device_id) DO UPDATE SET conn_id = EXCLUDED.conn_id, copy_id = EXCLUDED.copy_id,
                 features = '{}', attached = '{}', expected = EXCLUDED.expected, connected_at = now(), left_at = NULL
             RETURNING conn_id",
        )
        .bind(&key.0)
        .bind(&key.1)
        .bind(self.copy_id)
        .bind(&expected)
        .fetch_one(&mut *tx)
        .await?;
        // What it carried was last heard of when its old copy last was.
        if let Some(o) = &old
            && !expected.is_empty()
            && key.0 == "extend"
        {
            sqlx::query(
                "UPDATE extend.devices SET last_seen_at = GREATEST(last_seen_at, $2) WHERE device_id = ANY($1) AND host_device_id = $3",
            )
            .bind(&expected)
            .bind(o.beat_at)
            .bind(&key.1)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;

        let (sender, rx) = mpsc::unbounded_channel();
        let mut replaced_live = false;
        {
            let mut m = self.memory();
            match m.conns.get(&key) {
                Some(newer) if newer.conn_id > conn_id => {
                    let _ = sender.send(Out::Superseded { log: false });
                }
                _ => {
                    let conn = Conn {
                        conn_id,
                        tx: sender,
                        last_pong_at: None,
                        features: vec![],
                        attached: HashMap::new(),
                        expected,
                        since: Instant::now(),
                    };
                    if let Some(old) = m.conns.insert(key.clone(), conn) {
                        replaced_live = old.last_pong_at.is_some_and(|t| t.elapsed() <= LIVE_WITHIN);
                        let _ = old.tx.send(Out::Superseded { log: false });
                        m.not_delivered(&key, self.copy_id);
                    }
                }
            }
        }
        if let Some(o) = old
            && o.copy_id != self.copy_id
            && !o.moved
        {
            self.notify(
                &channel_of(o.copy_id),
                &format!("superseded {} {} {}", o.conn_id, key.0, key.1),
            )
            .await;
        }
        Ok((conn_id, rx, replaced_live))
    }

    /// Records a pong on a connection.
    pub fn pong(&self, key: &DeviceKey, conn_id: i64) {
        if let Some(c) = self.memory().conns.get_mut(key)
            && c.conn_id == conn_id
        {
            c.last_pong_at = Some(Instant::now());
        }
    }

    /// Records what a connection's app advertised in its hello.
    pub async fn set_features(&self, key: &DeviceKey, conn_id: i64, features: Vec<String>) {
        {
            let mut m = self.memory();
            let Some(c) = m.conns.get_mut(key).filter(|c| c.conn_id == conn_id) else {
                return;
            };
            if c.features == features {
                return;
            }
            c.features.clone_from(&features);
        }
        self.log_failure(
            "recording what an app can do",
            sqlx::query("UPDATE extend_global.connections SET features = $2 WHERE conn_id = $1")
                .bind(conn_id)
                .bind(&features)
                .execute(&self.pool)
                .await,
        );
    }

    /// Whether the app connected for `key` advertised `feature`. `None` when nothing is connected.
    pub async fn supports(&self, key: &DeviceKey, feature: &str) -> Option<bool> {
        if let Some(c) = self.memory().conns.get(key) {
            return Some(c.features.iter().any(|f| f == feature));
        }
        sqlx::query_scalar(
            "SELECT $3 = ANY(c.features) FROM extend_global.connections c JOIN extend_global.copies p ON p.copy_id = c.copy_id
              WHERE c.world = $1 AND c.device_id = $2 AND c.left_at IS NULL AND p.beat_at > now() - make_interval(secs => $4)",
        )
        .bind(&key.0)
        .bind(&key.1)
        .bind(feature)
        .bind(f64::from(COPY_GONE_S))
        .fetch_optional(&self.pool)
        .await
        .ok()
        .flatten()
    }

    /// Removes a socket if it's still the current one. Returns true when it was. Commands it was
    /// running are answered: "it may have run", or sent again when they never reached it.
    pub async fn unregister(&self, key: &DeviceKey, conn_id: i64) -> bool {
        let replies = {
            let mut m = self.memory();
            if m.conns.get(key).is_none_or(|c| c.conn_id != conn_id) {
                return false;
            }
            m.conns.remove(key);
            m.connection_ended(key)
        };
        for (id, from, reply) in replies {
            self.answer(id, from, reply).await;
        }
        // A stopping copy leaves the row: the app is on its way to another copy.
        let sql = if self.phase() == Phase::Running {
            "DELETE FROM extend_global.connections WHERE conn_id = $1"
        } else {
            "UPDATE extend_global.connections SET left_at = now() WHERE conn_id = $1"
        };
        match sqlx::query(sql).bind(conn_id).execute(&self.pool).await {
            Ok(r) => r.rows_affected() > 0,
            Err(e) => {
                tracing::warn!(error = %e, "recording that a device disconnected failed");
                true
            }
        }
    }

    pub async fn is_connected(&self, key: &DeviceKey) -> bool {
        if self.memory().conns.contains_key(key) {
            return true;
        }
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM extend_global.connections c LEFT JOIN extend_global.copies p ON p.copy_id = c.copy_id
               WHERE c.world = $1 AND c.device_id = $2 AND c.copy_id <> $3
                 AND ((c.left_at IS NULL AND p.beat_at > now() - make_interval(secs => $4))
                      OR c.left_at > now() - make_interval(secs => $5)))",
        )
        .bind(&key.0)
        .bind(&key.1)
        .bind(self.copy_id)
        .bind(f64::from(COPY_GONE_S))
        .bind(f64::from(COMING_BACK_S))
        .fetch_one(&self.pool)
        .await
        .unwrap_or(false)
    }

    /// Whether a device's connection is on this copy, and if so whether it carries `child` online.
    /// `None`: not here; the device's row says what the other copies know.
    pub fn here(&self, route: &DeviceKey, child: Option<&DeviceKey>) -> Option<bool> {
        self.memory()
            .conns
            .get(route)
            .map(|c| child.is_none_or(|child| c.online(child)))
    }

    /// Drops a device's socket (used when its pair ends).
    pub async fn disconnect(&self, key: &DeviceKey) {
        let replies = {
            let mut m = self.memory();
            m.conns.remove(key);
            m.connection_ended(key)
        };
        for (id, from, reply) in replies {
            self.answer(id, from, reply).await;
        }
        self.log_failure(
            "forgetting a connection",
            sqlx::query("DELETE FROM extend_global.connections WHERE world = $1 AND device_id = $2")
                .bind(&key.0)
                .bind(&key.1)
                .execute(&self.pool)
                .await,
        );
    }

    /// Accepts a carried-device report only from the current connection of its host.
    pub async fn set_attached(&self, host: &DeviceKey, conn_id: i64, key: DeviceKey, state: AttachedState) -> bool {
        let online = {
            let mut m = self.memory();
            let Some(conn) = m.conns.get_mut(host).filter(|conn| conn.conn_id == conn_id) else {
                return false;
            };
            let before = conn.attached_ids();
            conn.attached.insert(key.clone(), state);
            conn.expected.retain(|id| *id != key.1);
            let now = conn.attached_ids();
            (before != now).then_some(now)
        };
        // Written only when a carried device comes or goes, not at every report.
        if let Some(ids) = online {
            let written = sqlx::query(
                "UPDATE extend_global.connections SET attached = $2, expected = array_remove(expected, $3) WHERE conn_id = $1",
            )
            .bind(conn_id)
            .bind(&ids)
            .bind(&key.1)
            .execute(&self.pool)
            .await;
            return match written {
                Ok(r) => r.rows_affected() > 0,
                Err(e) => {
                    tracing::warn!(error = %e, "recording a carried device failed");
                    true
                }
            };
        }
        true
    }

    /// What the current connection of `host` on this copy reported about a device it carries.
    pub fn attached(&self, host: &DeviceKey, key: &DeviceKey) -> Option<AttachedState> {
        self.memory()
            .conns
            .get(host)
            .and_then(|conn| conn.attached.get(key))
            .cloned()
    }

    /// The carried devices a connection of this copy reported online.
    pub fn attached_online(&self, key: &DeviceKey, conn_id: i64) -> Vec<String> {
        self.memory()
            .conns
            .get(key)
            .filter(|c| c.conn_id == conn_id)
            .map(Conn::attached_ids)
            .unwrap_or_default()
    }

    // ───────────── Frames ─────────────

    /// Looks up where a device's connection is, and first hands over what other copies sent for
    /// this copy's sockets, so frames keep their order across copies.
    async fn route(&self, key: &DeviceKey) -> AppResult<Route> {
        #[derive(sqlx::FromRow)]
        struct Row {
            conn_id: Option<i64>,
            copy_id: Option<Uuid>,
            moving: bool,
            inbox: bool,
        }
        let row: Row = sqlx::query_as(
            "SELECT c.conn_id, c.copy_id, (c.left_at IS NOT NULL OR COALESCE(p.stopping, false)) AS moving,
                    EXISTS (SELECT 1 FROM extend_global.relay r WHERE r.to_copy = $3) AS inbox
               FROM (SELECT 1) one
               LEFT JOIN extend_global.connections c ON c.world = $1 AND c.device_id = $2
               LEFT JOIN extend_global.copies p ON p.copy_id = c.copy_id
              WHERE c.conn_id IS NULL OR c.copy_id = $3
                 OR (c.left_at IS NULL AND p.beat_at > now() - make_interval(secs => $4))
                 OR c.left_at > now() - make_interval(secs => $5)",
        )
        .bind(&key.0)
        .bind(&key.1)
        .bind(self.copy_id)
        .bind(f64::from(COPY_GONE_S))
        .bind(f64::from(COMING_BACK_S))
        .fetch_optional(&self.pool)
        .await?
        // A connection of a copy that is gone.
        .unwrap_or(Row {
            conn_id: None,
            copy_id: None,
            moving: false,
            inbox: false,
        });
        if row.inbox {
            self.read_relay().await?;
        }
        Ok(match (row.conn_id, row.copy_id) {
            (Some(_), Some(_)) if row.moving => Route::Moving,
            (Some(conn_id), Some(copy)) if copy != self.copy_id => Route::There { conn_id, copy },
            (Some(conn_id), Some(_)) => {
                // Here: unless the socket ended a moment ago.
                match self.memory().conns.get(key) {
                    Some(c) if c.conn_id >= conn_id => Route::Here { conn_id: c.conn_id },
                    _ => Route::Offline,
                }
            }
            // The table was emptied (a database crash) and this copy hasn't put its rows back yet.
            _ => match self.memory().conns.get(key) {
                Some(c) => Route::Here { conn_id: c.conn_id },
                None => Route::Offline,
            },
        })
    }

    /// Sends a frame to a device, on whichever copy its socket is. `true`: handed over.
    pub async fn send(&self, key: &DeviceKey, frame: ServiceFrame) -> bool {
        let route = match self.route(key).await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(error = %e, "finding a device's connection failed; trying this copy's own");
                match self.memory().conns.get(key) {
                    Some(c) => Route::Here { conn_id: c.conn_id },
                    None => return false,
                }
            }
        };
        match route {
            Route::Here { .. } => self
                .memory()
                .conns
                .get(key)
                .is_some_and(|c| c.tx.send(Out::Frame(frame)).is_ok()),
            Route::There { conn_id, copy } => {
                let relayed = Relayed::Frame {
                    key: key.clone(),
                    conn_id,
                    frame,
                };
                match self.relay(copy, &relayed, Duration::from_secs(60)).await {
                    Ok(_) => true,
                    Err(e) => {
                        tracing::warn!(error = %e, "passing a frame to another copy failed");
                        false
                    }
                }
            }
            // A stopping copy still delivers to a socket it keeps for a running command. Otherwise
            // the app is told everything when it reconnects (its greeting).
            Route::Moving => match self.holder_of(key).await {
                Some((conn_id, copy)) if copy != self.copy_id => {
                    let relayed = Relayed::Frame {
                        key: key.clone(),
                        conn_id,
                        frame,
                    };
                    self.relay(copy, &relayed, Duration::from_secs(60)).await.is_ok()
                }
                _ => self
                    .memory()
                    .conns
                    .get(key)
                    .is_some_and(|c| c.tx.send(Out::Frame(frame)).is_ok()),
            },
            Route::Offline => false,
        }
    }

    /// The copy that still holds a device's socket, stopping or not.
    async fn holder_of(&self, key: &DeviceKey) -> Option<(i64, Uuid)> {
        sqlx::query_as(
            "SELECT conn_id, copy_id FROM extend_global.connections WHERE world = $1 AND device_id = $2 AND left_at IS NULL",
        )
        .bind(&key.0)
        .bind(&key.1)
        .fetch_optional(&self.pool)
        .await
        .ok()
        .flatten()
    }

    /// Puts something for another copy into the relay table, sealed, and tells it to look.
    async fn relay(&self, to: Uuid, what: &Relayed, keep: Duration) -> AppResult<i64> {
        let plain = serde_json::to_vec(what).map_err(AppError::internal)?;
        let sealed = self.key.seal(&format!("extend-relay:{to}"), &plain)?;
        let (frame_id, _): (i64, String) = sqlx::query_as(
            "WITH put AS (
                 INSERT INTO extend_global.relay (to_copy, sealed, expires_at)
                 VALUES ($1, $2, now() + make_interval(secs => $3)) RETURNING frame_id)
             SELECT frame_id, pg_notify($4, 'look')::text FROM put",
        )
        .bind(to)
        .bind(sealed)
        .bind(keep.as_secs_f64())
        .bind(channel_of(to))
        .fetch_one(&self.pool)
        .await?;
        Ok(frame_id)
    }

    /// Takes everything other copies left for this one and hands it over, in order. What is taken
    /// is deleted, so nothing is handed over twice.
    pub async fn read_relay(&self) -> AppResult<()> {
        let _one = self.reading.lock().await;
        let mut frames: Vec<(i64, Vec<u8>, bool)> = sqlx::query_as(
            "DELETE FROM extend_global.relay WHERE to_copy = $1 RETURNING frame_id, sealed, expires_at > now()",
        )
        .bind(self.copy_id)
        .fetch_all(&self.pool)
        .await?;
        frames.sort_by_key(|(id, ..)| *id);
        let aad = format!("extend-relay:{}", self.copy_id);
        for (_, sealed, fresh) in frames {
            if !fresh {
                continue;
            }
            let opened = self
                .key
                .open(&aad, &sealed)
                .and_then(|plain| serde_json::from_slice::<Relayed>(&plain).map_err(AppError::internal));
            // Never what is in it: only that it couldn't be read.
            let Ok(relayed) = opened else {
                tracing::error!(
                    "a frame from another copy could not be opened; do all copies have the same EXTEND_DELEGATION_ENCRYPTION_KEY?"
                );
                continue;
            };
            match relayed {
                Relayed::Frame { key, conn_id, frame } => {
                    let mut m = self.memory();
                    if let ServiceFrame::Cancel { id } = &frame {
                        m.in_flight.remove(id);
                    }
                    if let Some(c) = m.conns.get(&key).filter(|c| c.conn_id == conn_id) {
                        let _ = c.tx.send(Out::Frame(frame));
                    }
                }
                Relayed::Command {
                    key,
                    conn_id,
                    id,
                    from,
                    frame,
                } => {
                    if self.phase() != Phase::Running || !self.hand_over(&key, conn_id, id, from, frame) {
                        self.answer(id, from, Reply::NotDelivered).await;
                    }
                }
                Relayed::Answer { id, reply } => self.settle(id, reply),
            }
        }
        Ok(())
    }

    /// Gives a command to a socket of this copy. `false`: that connection isn't here (any more).
    fn hand_over(&self, key: &DeviceKey, conn_id: i64, id: Uuid, from: Uuid, frame: ServiceFrame) -> bool {
        let mut m = self.memory();
        let Some(tx) = m.conns.get(key).filter(|c| c.conn_id == conn_id).map(|c| c.tx.clone()) else {
            return false;
        };
        m.in_flight.insert(
            id,
            InFlight {
                key: key.clone(),
                from,
                written: false,
            },
        );
        if tx.send(Out::Frame(frame)).is_err() {
            m.in_flight.remove(&id);
            return false;
        }
        true
    }

    /// The socket is about to send a command: from here on it may have run.
    pub fn writing(&self, id: Uuid) {
        if let Some(f) = self.memory().in_flight.get_mut(&id) {
            f.written = true;
        }
    }

    /// Whether a command still runs on a device's socket here.
    pub fn busy(&self, key: &DeviceKey) -> bool {
        self.memory().in_flight.values().any(|f| f.key == *key)
    }

    fn settle(&self, id: Uuid, reply: Reply) {
        if let Some(w) = self.memory().waiting.remove(&id) {
            let _ = w.tx.send(reply);
        }
    }

    /// Tells the copy whose request waits how its command ended.
    async fn answer(&self, id: Uuid, to: Uuid, reply: Reply) {
        if to == self.copy_id {
            self.settle(id, reply);
        } else if let Err(e) = self.relay(to, &Relayed::Answer { id, reply }, ANSWER_WAITS).await {
            tracing::error!(command_id = %id, error = %e, "passing a command's answer to another copy failed");
        }
    }

    /// Sends a command to `route` (the device, or its host), on whichever copy its socket is, and
    /// waits for the answer. It is sent again only when it surely never reached the device.
    pub async fn command(
        &self,
        key: &DeviceKey,
        id: Uuid,
        frame: ServiceFrame,
        timeout: Duration,
    ) -> Result<CommandOutcome, SendError> {
        let deadline = tokio::time::Instant::now() + timeout;
        let mut phase = self.phase.subscribe();
        'send: loop {
            let route = match self.route(key).await {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!(command_id = %id, error = %e, "finding a device's connection failed");
                    return Err(SendError::Offline);
                }
            };
            if matches!(route, Route::Offline) {
                return Err(SendError::Offline);
            }
            if matches!(route, Route::Moving) {
                // Really offline devices are reported at once; this one is on its way.
                if tokio::time::Instant::now() >= deadline || *phase.borrow_and_update() == Phase::GivingUp {
                    return Err(SendError::Offline);
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
                continue;
            }
            let (tx, mut rx) = oneshot::channel();
            self.memory().waiting.insert(
                id,
                Waiting {
                    key: key.clone(),
                    tx,
                    moved: false,
                },
            );
            let mut waiter = Waiter {
                hub: self,
                id,
                frame: None,
            };
            let holder = match route {
                Route::There { conn_id, copy } => {
                    let relayed = Relayed::Command {
                        key: key.clone(),
                        conn_id,
                        id,
                        from: self.copy_id,
                        frame: frame.clone(),
                    };
                    let left = deadline.saturating_duration_since(tokio::time::Instant::now());
                    match self.relay(copy, &relayed, left).await {
                        Ok(frame_id) => waiter.frame = Some(frame_id),
                        Err(e) => {
                            tracing::warn!(command_id = %id, error = %e, "passing a command to another copy failed");
                            return Err(SendError::Offline);
                        }
                    }
                    (copy, conn_id)
                }
                Route::Here { conn_id } => {
                    if !self.hand_over(key, conn_id, id, self.copy_id, frame.clone()) {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                    (self.copy_id, conn_id)
                }
                Route::Moving | Route::Offline => unreachable!("handled above"),
            };
            // Only a command that waits for another copy looks at the database every second.
            let mut every_second = tokio::time::interval_at(
                tokio::time::Instant::now() + Duration::from_secs(1),
                Duration::from_secs(1),
            );
            let mut unconnected = 0;
            loop {
                tokio::select! {
                    biased;
                    reply = &mut rx => match reply {
                        Ok(Reply::Done(outcome)) => {
                            waiter.frame = None;
                            return Ok(outcome);
                        }
                        Ok(Reply::NotDelivered) if tokio::time::Instant::now() < deadline => {
                            drop(waiter);
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            continue 'send;
                        }
                        Ok(Reply::NotDelivered) => return Err(SendError::Offline),
                        Ok(Reply::Dropped) | Err(_) => return Err(SendError::Dropped),
                    },
                    _ = tokio::time::sleep_until(deadline) => {
                        self.memory().in_flight.remove(&id);
                        let _ = self.send(key, ServiceFrame::Cancel { id }).await;
                        return Err(SendError::Timeout);
                    }
                    _ = async { let _ = phase.wait_for(|p| *p == Phase::GivingUp).await; } => {
                        return Err(SendError::Dropped);
                    }
                    _ = every_second.tick() => {
                        if waiter.frame.is_none() && !self.memory().waiting.get(&id).is_some_and(|w| w.moved) {
                            continue;
                        }
                        if let Err(e) = self.read_relay().await {
                            tracing::warn!(error = %e, "reading what other copies sent failed");
                            continue;
                        }
                        let Ok(at) = self.whereabouts(key, holder.0, waiter.frame).await else { continue };
                        if at.undelivered && (at.conn_id != Some(holder.1) || !at.alive) {
                            // It moved before the command was picked up. Whoever deletes the frame
                            // decides: we did, so it never ran and goes to the new connection.
                            if self.retract(waiter.frame).await {
                                waiter.frame = None;
                                drop(waiter);
                                continue 'send;
                            }
                        } else if !at.undelivered && !at.alive {
                            return Err(SendError::Dropped);
                        }
                        // Its connection ended and nobody said how: don't wait for the deadline.
                        unconnected = if at.conn_id.is_none() { unconnected + 1 } else { 0 };
                        if unconnected >= 5 {
                            return Err(SendError::Dropped);
                        }
                    }
                }
            }
        }
    }

    async fn retract(&self, frame: Option<i64>) -> bool {
        let Some(frame) = frame else { return false };
        sqlx::query("DELETE FROM extend_global.relay WHERE frame_id = $1")
            .bind(frame)
            .execute(&self.pool)
            .await
            .is_ok_and(|r| r.rows_affected() == 1)
    }

    async fn whereabouts(&self, key: &DeviceKey, holder: Uuid, frame: Option<i64>) -> AppResult<Whereabouts> {
        Ok(sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM extend_global.relay WHERE frame_id = $1) AS undelivered,
                    ($2 = $3 OR EXISTS (SELECT 1 FROM extend_global.copies WHERE copy_id = $2
                                           AND beat_at > now() - make_interval(secs => $6))) AS alive,
                    (SELECT conn_id FROM extend_global.connections WHERE world = $4 AND device_id = $5) AS conn_id",
        )
        .bind(frame)
        .bind(holder)
        .bind(self.copy_id)
        .bind(&key.0)
        .bind(&key.1)
        .bind(f64::from(COPY_GONE_S))
        .fetch_one(&self.pool)
        .await?)
    }

    /// Delivers a device's answer to the request waiting for it, on whichever copy that is.
    /// Answers nobody waits for are dropped, and so is one from another device.
    pub async fn resolve(&self, key: &DeviceKey, outcome: CommandOutcome) {
        let id = outcome.id;
        let known = {
            let mut m = self.memory();
            match m.in_flight.get(&id) {
                Some(f) if f.key != *key => return,
                Some(f) => {
                    let from = f.from;
                    m.in_flight.remove(&id);
                    Some(from)
                }
                None => m.waiting.get(&id).filter(|w| w.key == *key).map(|_| self.copy_id),
            }
        };
        let from = match known {
            Some(from) => Some(from),
            // The device got it on another connection, which may have been on another copy.
            None => sqlx::query_scalar(
                "SELECT copy_id FROM extend_global.waits WHERE command_id = $1 AND world = $2 AND device_id = $3 AND expires_at > now()",
            )
            .bind(id)
            .bind(&key.0)
            .bind(&key.1)
            .fetch_optional(&self.pool)
            .await
            .ok()
            .flatten(),
        };
        if let Some(from) = from {
            self.answer(id, from, Reply::Done(outcome)).await;
        }
    }

    /// Nobody waits for this command's answer any more.
    pub fn abandon(&self, id: Uuid) {
        let mut m = self.memory();
        m.in_flight.remove(&id);
        m.waiting.remove(&id);
    }

    // ───────────── The commands of one session, one at a time ─────────────

    /// Waits for this command's turn: the commands of one session run one at a time, in the order
    /// they arrived, whichever copies they arrived at. Holds no database connection while waiting.
    pub async fn turn(&self, session: &str) -> AppResult<Turn> {
        let mut events = self.events();
        // The number is taken under the session's lock, so numbers commit in order.
        let ticket: i64 = sqlx::query_scalar(
            "WITH one AS MATERIALIZED (SELECT pg_advisory_xact_lock(7342021, hashtext($1)))
             INSERT INTO extend_global.turns (session, ticket, copy_id)
             SELECT $1, nextval('extend_global.connection_ids'), $2 FROM one RETURNING ticket",
        )
        .bind(session)
        .bind(self.copy_id)
        .fetch_one(&self.pool)
        .await?;
        let turn = Turn {
            pool: self.pool.clone(),
            events: self.events.clone(),
            session: session.to_owned(),
            ticket,
        };
        loop {
            // A copy that is gone holds nobody up.
            let first: bool = sqlx::query_scalar(
                "SELECT NOT EXISTS (SELECT 1 FROM extend_global.turns t LEFT JOIN extend_global.copies p ON p.copy_id = t.copy_id
                   WHERE t.session = $1 AND t.ticket < $2
                     AND (t.copy_id = $3 OR p.beat_at > now() - make_interval(secs => $4)))",
            )
            .bind(session)
            .bind(ticket)
            .bind(self.copy_id)
            .bind(f64::from(COPY_GONE_S))
            .fetch_one(&self.pool)
            .await?;
            if first {
                return Ok(turn);
            }
            let next = async {
                loop {
                    match events.recv().await {
                        Ok(Event::Turn(s)) if s == session => break,
                        Ok(Event::Look) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
            };
            let _ = tokio::time::timeout(Duration::from_secs(1), next).await;
        }
    }

    // ───────────── Pairing screens ─────────────

    /// The receiver says "read your row again".
    pub fn register_enrollment(&self, id: Uuid) -> mpsc::UnboundedReceiver<()> {
        let (tx, rx) = mpsc::unbounded_channel();
        self.memory().enrollments.insert(id, tx);
        rx
    }

    pub fn unregister_enrollment(&self, id: Uuid) {
        self.memory().enrollments.remove(&id);
    }

    /// An enrollment was paired: the copy its app is connected to reads the row and tells it.
    pub async fn enrollment_changed(&self, id: Uuid) {
        if let Some(tx) = self.memory().enrollments.get(&id) {
            let _ = tx.send(());
            return;
        }
        self.notify(EVERYONE, &format!("enrollment {id}")).await;
    }

    // ───────────── Announcements ─────────────

    async fn notify(&self, channel: &str, what: &str) {
        self.log_failure(
            "telling the other copies",
            sqlx::query("SELECT pg_notify($1, $2)")
                .bind(channel)
                .bind(what)
                .execute(&self.pool)
                .await,
        );
    }

    /// Tells every copy, this one first, that a session ended.
    pub async fn session_ended(&self, session: &str) {
        let _ = self.events.send(Event::SessionEnded(session.to_owned()));
        self.notify(EVERYONE, &format!("ended {session}")).await;
    }

    /// Tells every copy, this one first, to re-check running commands on `device_id`.
    pub async fn recheck_device(&self, device_id: &str) {
        let _ = self
            .events
            .send(Event::RecheckAccess(RecheckTarget::Device(device_id.to_owned())));
        self.notify(EVERYONE, &format!("recheck device {device_id}")).await;
    }

    /// Tells every copy, this one first, to re-check running commands of `uuid`.
    pub async fn recheck_account(&self, uuid: &str) {
        let _ = self
            .events
            .send(Event::RecheckAccess(RecheckTarget::Account(uuid.to_owned())));
        self.notify(EVERYONE, &format!("recheck account {uuid}")).await;
    }

    /// Something may be due earlier than whoever does the timed work plans to look.
    pub async fn look_for_work(&self) {
        let _ = self.events.send(Event::Work);
        self.notify(EVERYONE, "work").await;
    }

    fn log_failure<T>(&self, what: &str, result: Result<T, sqlx::Error>) {
        if let Err(e) = result
            && !matches!(e, sqlx::Error::PoolClosed)
        {
            tracing::warn!(error = %e, "{what} failed");
        }
    }

    async fn heard(&self, state: &Shared, payload: &str) {
        let mut words = payload.splitn(4, ' ');
        match (words.next(), words.next(), words.next(), words.next()) {
            (Some("look"), ..) => {
                if let Err(e) = self.read_relay().await {
                    tracing::warn!(error = %e, "reading what other copies sent failed");
                }
            }
            (Some("superseded"), Some(conn), Some(world), Some(device)) => {
                if let Ok(conn) = conn.parse() {
                    self.superseded(&(world.to_owned(), device.to_owned()), conn).await;
                }
            }
            (Some("turn"), Some(session), ..) => {
                let _ = self.events.send(Event::Turn(session.to_owned()));
            }
            (Some("ended"), Some(session), ..) => {
                let _ = self.events.send(Event::SessionEnded(session.to_owned()));
            }
            (Some("account"), Some("all"), ..) => state.accounts.directory.forget_all().await,
            (Some("account"), Some(uuid), ..) => {
                state.accounts.directory.forget(uuid).await;
                state.proofs.forget_account(uuid).await;
            }
            (Some("enrollment"), Some(id), ..) => {
                if let Ok(id) = id.parse()
                    && let Some(tx) = self.memory().enrollments.get(&id)
                {
                    let _ = tx.send(());
                }
            }
            (Some("work"), ..) => {
                let _ = self.events.send(Event::Work);
            }
            (Some("recheck"), Some("device"), Some(device), ..) => {
                let _ = self
                    .events
                    .send(Event::RecheckAccess(RecheckTarget::Device(device.to_owned())));
            }
            (Some("recheck"), Some("account"), Some(uuid), ..) => {
                let _ = self
                    .events
                    .send(Event::RecheckAccess(RecheckTarget::Account(uuid.to_owned())));
            }
            _ => {}
        }
    }

    /// A newer connection of the same device is on another copy: exactly `conn_id` ends here.
    async fn superseded(&self, key: &DeviceKey, conn_id: i64) {
        let replies = {
            let mut m = self.memory();
            let Some(old) = m.conns.get(key).filter(|c| c.conn_id == conn_id) else {
                return;
            };
            let log = old.last_pong_at.is_some_and(|t| t.elapsed() <= LIVE_WITHIN);
            let _ = old.tx.send(Out::Superseded { log });
            m.conns.remove(key);
            for w in m.waiting.values_mut().filter(|w| w.key == *key) {
                w.moved = true;
            }
            // One that never reached the old connection goes to the new one. One that did may
            // still be answered there (the computer apps finish what they started).
            let unsent: Vec<(Uuid, Uuid)> = m
                .in_flight
                .iter()
                .filter(|(_, f)| f.key == *key && !f.written)
                .map(|(id, f)| (*id, f.from))
                .collect();
            m.in_flight.retain(|_, f| f.key != *key);
            unsent
        };
        for (id, from) in replies {
            self.answer(id, from, Reply::NotDelivered).await;
        }
    }

    // ───────────── Being there ─────────────

    /// Says this copy is there. `true`: the database didn't know it (a start, or a crash emptied
    /// the table).
    async fn beat(&self) -> AppResult<bool> {
        Ok(sqlx::query_scalar(
            "INSERT INTO extend_global.copies AS c (copy_id, beat_at, stopping) VALUES ($1, now(), $2)
             ON CONFLICT (copy_id) DO UPDATE SET beat_at = now(), stopping = EXCLUDED.stopping
             RETURNING xmax = 0",
        )
        .bind(self.copy_id)
        .bind(self.phase() != Phase::Running)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Compares this copy's sockets with the shared table: puts back what is missing, and ends the
    /// ones a newer connection replaced without this copy hearing of it.
    async fn compare(&self) -> AppResult<()> {
        let mine: Vec<(DeviceKey, i64, Vec<String>, Vec<String>)> = self
            .memory()
            .conns
            .iter()
            .map(|(k, c)| (k.clone(), c.conn_id, c.features.clone(), c.attached_ids()))
            .collect();
        if mine.is_empty() {
            return Ok(());
        }
        let ids: Vec<&str> = mine.iter().map(|(k, ..)| k.1.as_str()).collect();
        let rows: Vec<(String, String, i64)> =
            sqlx::query_as("SELECT world, device_id, conn_id FROM extend_global.connections WHERE device_id = ANY($1)")
                .bind(&ids)
                .fetch_all(&self.pool)
                .await?;
        let known: HashMap<DeviceKey, i64> = rows.into_iter().map(|(w, d, c)| ((w, d), c)).collect();
        for (key, conn_id, features, attached) in mine {
            match known.get(&key) {
                Some(c) if *c > conn_id => self.superseded(&key, conn_id).await,
                Some(_) => {}
                None => {
                    // Only a device that is still paired: one that was removed meanwhile is told to
                    // reconnect, and hears from its refused credential that the pair ended.
                    let paired = key.0 != "extend"
                        || sqlx::query_scalar::<_, bool>(
                            "SELECT EXISTS (SELECT 1 FROM extend.devices WHERE device_id = $1 AND removed_at IS NULL)",
                        )
                        .bind(&key.1)
                        .fetch_one(&self.pool)
                        .await?;
                    if !paired {
                        if let Some(c) = self.memory().conns.get(&key).filter(|c| c.conn_id == conn_id) {
                            let _ = c.tx.send(Out::Reconnect);
                        }
                        continue;
                    }
                    if self.memory().conns.get(&key).is_none_or(|c| c.conn_id != conn_id) {
                        continue;
                    }
                    sqlx::query(
                        "INSERT INTO extend_global.connections (world, device_id, conn_id, copy_id, features, attached)
                         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
                    )
                    .bind(&key.0)
                    .bind(&key.1)
                    .bind(conn_id)
                    .bind(self.copy_id)
                    .bind(&features)
                    .bind(&attached)
                    .execute(&self.pool)
                    .await?;
                    // It ended while its row was written.
                    if self.memory().conns.get(&key).is_none_or(|c| c.conn_id != conn_id) {
                        sqlx::query("DELETE FROM extend_global.connections WHERE conn_id = $1")
                            .bind(conn_id)
                            .execute(&self.pool)
                            .await?;
                    }
                }
            }
        }
        Ok(())
    }

    /// `last_seen_at` for every device connected here and everything they carry, in one statement.
    async fn write_seen(&self) -> AppResult<()> {
        let ids: Vec<String> = self
            .memory()
            .conns
            .iter()
            .filter(|(k, _)| k.0 == "extend")
            .flat_map(|(k, c)| std::iter::once(k.1.clone()).chain(c.attached_ids()))
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        sqlx::query("UPDATE extend.devices SET last_seen_at = now() WHERE device_id = ANY($1)")
            .bind(&ids)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Notifications may have been missed: read, compare, and let everyone waiting look again.
    async fn catch_up(&self, state: &Shared) {
        if let Err(e) = self.read_relay().await {
            tracing::warn!(error = %e, "reading what other copies sent failed");
        }
        if let Err(e) = self.compare().await {
            tracing::warn!(error = %e, "comparing connections with the database failed");
        }
        state.accounts.directory.forget_all().await;
        for tx in self.memory().enrollments.values() {
            let _ = tx.send(());
        }
        let _ = self.events.send(Event::Look);
    }

    // ───────────── Stopping ─────────────

    pub fn phase(&self) -> Phase {
        *self.phase.borrow()
    }

    pub fn phases(&self) -> watch::Receiver<Phase> {
        self.phase.subscribe()
    }

    /// The process was told to stop: no new work from now on. Sockets without a running command
    /// close at once, the others when their command is answered.
    pub fn begin_stop(&self) {
        self.phase.send_if_modified(|p| {
            let first = *p == Phase::Running;
            if first {
                *p = Phase::Stopping;
            }
            first
        });
    }

    pub(crate) fn give_up(&self) {
        self.phase.send_replace(Phase::GivingUp);
    }

    /// Waits until no device socket is left here.
    pub(crate) async fn quiet(&self) {
        while !self.memory().conns.is_empty() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

#[derive(sqlx::FromRow)]
struct Whereabouts {
    undelivered: bool,
    alive: bool,
    conn_id: Option<i64>,
}

impl Memory {
    /// The replies owed for the commands on a connection that ended, and forgets them.
    fn connection_ended(&mut self, key: &DeviceKey) -> Vec<(Uuid, Uuid, Reply)> {
        let ended: Vec<Uuid> = self
            .in_flight
            .iter()
            .filter(|(_, f)| f.key == *key)
            .map(|(id, _)| *id)
            .collect();
        ended
            .into_iter()
            .filter_map(|id| self.in_flight.remove(&id).map(|f| (id, f)))
            .map(|(id, f)| {
                let reply = if f.written { Reply::Dropped } else { Reply::NotDelivered };
                (id, f.from, reply)
            })
            .collect()
    }

    /// Commands of this copy that never reached the connection that was just replaced are sent
    /// again. (One from another copy finds out by itself.)
    fn not_delivered(&mut self, key: &DeviceKey, me: Uuid) {
        let unsent: Vec<Uuid> = self
            .in_flight
            .iter()
            .filter(|(_, f)| f.key == *key && !f.written && f.from == me)
            .map(|(id, _)| *id)
            .collect();
        for id in unsent {
            self.in_flight.remove(&id);
            if let Some(w) = self.waiting.remove(&id) {
                let _ = w.tx.send(Reply::NotDelivered);
            }
        }
    }
}

/// Starts this copy's part in the shared work: its heartbeat, and listening to the other copies.
/// Returns once the copy is known, so a device never connects to one the others would ignore.
pub async fn start(state: Shared) -> anyhow::Result<()> {
    state.hub.beat().await.map_err(|e| anyhow::anyhow!("{}", e.0.message))?;
    let (ready, listening) = oneshot::channel();
    tokio::spawn(listen(state.clone(), ready));
    tokio::spawn(heartbeat(state));
    // Without it a copy still works: it reads the relay table while a command waits.
    let _ = tokio::time::timeout(Duration::from_secs(5), listening).await;
    Ok(())
}

async fn heartbeat(state: Shared) {
    let hub = &state.hub;
    let mut phases = hub.phases();
    let mut last_beat = Instant::now();
    let mut last_seen = Instant::now();
    let mut last_look = Instant::now();
    loop {
        tokio::select! {
            _ = tokio::time::sleep(BEAT_EVERY) => {}
            // Say at once that this copy is stopping, so nothing new is sent to it.
            Ok(()) = phases.changed() => {}
        }
        match hub.beat().await {
            Ok(new) => {
                // Forgotten by the others meanwhile (a database crash, or this copy stood still).
                if new || last_beat.elapsed() > Duration::from_secs(COPY_GONE_S as u64) {
                    hub.catch_up(&state).await;
                }
                last_beat = Instant::now();
            }
            Err(e) => {
                tracing::warn!(error = %e, "this copy's heartbeat failed");
                continue;
            }
        }
        if last_look.elapsed() >= LOOK_EVERY {
            last_look = Instant::now();
            if let Err(e) = hub.read_relay().await {
                tracing::warn!(error = %e, "reading what other copies sent failed");
            }
        }
        if last_seen.elapsed() >= SEEN_EVERY {
            last_seen = Instant::now();
            for result in [hub.write_seen().await, hub.compare().await] {
                if let Err(e) = result {
                    tracing::warn!(error = %e, "device upkeep failed");
                }
            }
        }
    }
}

async fn listen(state: Shared, ready: oneshot::Sender<()>) {
    let mut ready = Some(ready);
    let own = channel_of(state.hub.copy_id);
    loop {
        let started = async {
            let mut listener = PgListener::connect_with(&state.hub.pool).await?;
            listener.listen_all([own.as_str(), EVERYONE]).await?;
            Ok::<_, sqlx::Error>(listener)
        }
        .await;
        let mut listener = match started {
            Ok(l) => l,
            Err(sqlx::Error::PoolClosed) => return,
            Err(e) => {
                tracing::warn!(error = %e, "listening to the other copies failed; trying again");
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        if let Some(ready) = ready.take() {
            let _ = ready.send(());
        }
        state.hub.catch_up(&state).await;
        loop {
            match listener.try_recv().await {
                Ok(Some(n)) => state.hub.heard(&state, n.payload()).await,
                // The connection was lost and made again: something may have been said meanwhile.
                Ok(None) => state.hub.catch_up(&state).await,
                Err(sqlx::Error::PoolClosed) => return,
                Err(e) => {
                    tracing::warn!(error = %e, "listening to the other copies was interrupted");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    break;
                }
            }
        }
    }
}
