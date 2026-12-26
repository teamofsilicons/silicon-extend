//! Work that only one running copy does at a time: a row with an end, renewed while the work goes
//! on. Nothing is locked in the database and no connection is held meanwhile. A copy that dies
//! stops renewing, so another one can go on after the lease ran out.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sqlx::PgPool;
use uuid::Uuid;

use crate::error::AppResult;

/// How long a lease lasts without being renewed.
pub const LASTS: Duration = Duration::from_secs(30);

pub struct Lease {
    pool: PgPool,
    name: String,
    token: Uuid,
    held: Arc<AtomicBool>,
    renewing: tokio::task::JoinHandle<()>,
}

impl Lease {
    /// Takes the lease, or says how long the copy that has it may still keep it.
    pub async fn try_take(pool: &PgPool, copy: Uuid, name: &str) -> AppResult<Result<Self, Duration>> {
        let token = Uuid::new_v4();
        let taken = sqlx::query(
            "INSERT INTO extend_global.leases AS l (name, copy_id, token, expires_at)
             VALUES ($1, $2, $3, now() + make_interval(secs => $4))
             ON CONFLICT (name) DO UPDATE SET copy_id = EXCLUDED.copy_id, token = EXCLUDED.token, expires_at = EXCLUDED.expires_at
              WHERE l.expires_at <= now()",
        )
        .bind(name)
        .bind(copy)
        .bind(token)
        .bind(LASTS.as_secs_f64())
        .execute(pool)
        .await?
        .rows_affected()
            == 1;
        if !taken {
            let left: Option<f64> = sqlx::query_scalar(
                "SELECT GREATEST(0, EXTRACT(EPOCH FROM expires_at - now()))::float8 FROM extend_global.leases WHERE name = $1",
            )
            .bind(name)
            .fetch_optional(pool)
            .await?;
            return Ok(Err(Duration::from_secs_f64(left.unwrap_or(0.0))));
        }
        let held = Arc::new(AtomicBool::new(true));
        let renewing = tokio::spawn(renew(pool.clone(), name.to_owned(), token, held.clone()));
        Ok(Ok(Self {
            pool: pool.clone(),
            name: name.to_owned(),
            token,
            held,
            renewing,
        }))
    }

    /// Waits up to `wait` for the lease; `None` when another copy still has it then.
    pub async fn take(pool: &PgPool, copy: Uuid, name: &str, wait: Duration) -> AppResult<Option<Self>> {
        let until = tokio::time::Instant::now() + wait;
        loop {
            match Self::try_take(pool, copy, name).await? {
                Ok(lease) => return Ok(Some(lease)),
                Err(_) if tokio::time::Instant::now() >= until => return Ok(None),
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    }

    /// Whether this copy still has it (its renewals got through).
    pub fn held(&self) -> bool {
        self.held.load(Ordering::Relaxed)
    }

    /// Gives it back at once. (Dropping it does the same in the background.)
    pub async fn release(self) {
        self.renewing.abort();
        give_back(&self.pool, &self.name, self.token).await;
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.renewing.abort();
        let (pool, name, token) = (self.pool.clone(), std::mem::take(&mut self.name), self.token);
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move { give_back(&pool, &name, token).await });
        }
    }
}

async fn give_back(pool: &PgPool, name: &str, token: Uuid) {
    let _ = sqlx::query("DELETE FROM extend_global.leases WHERE name = $1 AND token = $2")
        .bind(name)
        .bind(token)
        .execute(pool)
        .await;
}

async fn renew(pool: PgPool, name: String, token: Uuid, held: Arc<AtomicBool>) {
    let mut last = tokio::time::Instant::now();
    loop {
        tokio::time::sleep(LASTS / 3).await;
        let renewed = sqlx::query(
            "UPDATE extend_global.leases SET expires_at = now() + make_interval(secs => $3) WHERE name = $1 AND token = $2",
        )
        .bind(&name)
        .bind(token)
        .bind(LASTS.as_secs_f64())
        .execute(&pool)
        .await;
        match renewed {
            Ok(r) if r.rows_affected() == 1 => last = tokio::time::Instant::now(),
            // Another copy has it, or a database crash emptied the table.
            Ok(_) => {
                held.store(false, Ordering::Relaxed);
                return;
            }
            Err(e) => {
                tracing::warn!(lease = name, error = %e, "renewing a lease failed");
                if last.elapsed() >= LASTS {
                    held.store(false, Ordering::Relaxed);
                    return;
                }
            }
        }
    }
}
