//! Bug reports (emailed through Postmark). Extend records no telemetry.

use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use extend_protocol::model::{ReportInput, ReportReceipt};
use uuid::Uuid;

use super::{Body, hash_json, idempotent};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, Auth, Shared};

async fn postmark(state: &AppState, report: &ReportInput, id: Uuid, member: &str) -> Result<(), String> {
    let token = state
        .cfg
        .postmark_token
        .as_deref()
        .ok_or("no Postmark token configured")?;
    if state.cfg.report_recipients.is_empty() {
        return Err("EXTEND_REPORT_RECIPIENTS names nobody".into());
    }
    let body = serde_json::json!({
        "From": "bugs@teamofsilicons.com",
        "To": state.cfg.report_recipients.join(","),
        "Subject": format!("[Silicon Extend] Bug report from {member}"),
        "TextBody": format!(
            "Report {id}\nFrom: {member}\nClient: {}\nPR: {}\n\n{}\n\nContext:\n{}",
            report.client_version,
            report.pr.as_deref().unwrap_or("(none)"),
            report.message,
            serde_json::to_string_pretty(&report.context).unwrap_or_default()
        ),
        "TrackOpens": false,
        "TrackLinks": "None",
        "MessageStream": "outbound",
        "Metadata": {"report_id": id.to_string(), "app": "silicon-extend"},
    });
    let resp = state
        .http
        .post(format!("{}/email", state.cfg.postmark_url))
        .header("X-Postmark-Server-Token", token)
        .header("Accept", "application/json")
        .json(&body)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if v.get("ErrorCode").and_then(serde_json::Value::as_i64) == Some(0) {
        Ok(())
    } else {
        Err(v.to_string())
    }
}

/// How often a report's mail is tried again: after 30 s, then 5 and 30 minutes later.
const MAIL_TRIES: i32 = 3;

/// Mails the reports Postmark didn't take at first. Part of the timed work, so one copy does it,
/// and a restart forgets nothing. A mail is taken off the list before it is tried and comes back when
/// that fails: a copy that dies in that moment means a mail less, never two. The report stays stored.
pub async fn mail_again(state: &AppState, world: &crate::db::World) -> AppResult<()> {
    #[derive(sqlx::FromRow)]
    struct Due {
        report_id: Uuid,
        shown: String,
        tries: i32,
        message: String,
        pr: Option<String>,
        client_version: String,
        context: Option<serde_json::Value>,
    }
    loop {
        let due: Option<Due> = sqlx::query_as(sql!(
            "WITH due AS (
                 DELETE FROM extend_global.report_mails WHERE report_id =
                        (SELECT report_id FROM extend_global.report_mails WHERE next_at <= now() ORDER BY next_at LIMIT 1 FOR UPDATE SKIP LOCKED)
                 RETURNING report_id, shown, tries)
             SELECT due.report_id, due.shown, due.tries, r.message, r.pr, r.client_version, r.context
               FROM due JOIN {} r ON r.report_id = due.report_id",
            world.t("reports")
        ))
        .fetch_optional(&state.pool)
        .await?;
        let Some(d) = due else { return Ok(()) };
        let report = ReportInput {
            message: d.message,
            pr: d.pr,
            client_version: d.client_version,
            context: d.context.unwrap_or_default(),
        };
        let Err(e) = postmark(state, &report, d.report_id, &d.shown).await else {
            continue;
        };
        let tries = d.tries + 1;
        tracing::warn!(report_id = %d.report_id, tries, error = %e, "mailing a bug report failed again; the report stays stored");
        if tries < MAIL_TRIES {
            sqlx::query(
                "INSERT INTO extend_global.report_mails (report_id, shown, tries, next_at)
                 VALUES ($1, $2, $3, now() + CASE $3 WHEN 1 THEN interval '5 minutes' ELSE interval '30 minutes' END)",
            )
            .bind(d.report_id)
            .bind(&d.shown)
            .bind(tries)
            .execute(&state.pool)
            .await?;
        }
    }
}

pub async fn report(
    State(state): State<Shared>,
    auth: Auth,
    headers: HeaderMap,
    Body(input): Body<ReportInput>,
) -> AppResult<Response> {
    let n = input.message.chars().count();
    if n == 0 || n > 60_000 {
        return Err(AppError::invalid(format!(
            "A report message must be 1–60000 characters; it is {n}."
        )));
    }
    if let Some(pr) = &input.pr
        && !(pr.starts_with("https://") || pr.starts_with("http://"))
    {
        return Err(AppError::invalid(
            "--pr must be a link to the pull request, like https://github.com/teamofsilicons/silicon-extend/pull/12.",
        ));
    }
    let hash = hash_json(&input);
    let st = state.clone();
    let world = auth.world.clone();
    let member = auth.p.uuid().to_owned();
    // The report email names the reporter by id, with the uuid that stays the same.
    let shown = format!("{} ({})", auth.p.public_id(), auth.p.uuid());
    idempotent(
        &state,
        &auth.world,
        auth.p.uuid(),
        "reports",
        &headers,
        &hash,
        || async move {
            // A replay is not a new report and must not consume the hourly quota.
            st.rate_limit(
                format!("report:{}", member),
                10,
                Duration::from_secs(3600),
                "bug reports",
            )
            .await?;
            let id = Uuid::now_v7();
            let notification = if st.cfg.postmark_token.is_none() || st.cfg.report_recipients.is_empty() {
                tracing::warn!(report_id = %id, "no Postmark token or nobody to mail; report stored but not emailed");
                "simulated"
            } else {
                match postmark(&st, &input, id, &shown).await {
                    Ok(()) => "sent",
                    Err(e) => {
                        tracing::warn!(report_id = %id, error = %e, "Postmark failed; the timed work tries again");
                        "queued"
                    }
                }
            };
            sqlx::query(sql!(
                "WITH report AS (
                 INSERT INTO {} (report_id, member_id, message, pr, client_version, context, notification)
                 VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING report_id, notification)
             INSERT INTO extend_global.report_mails (report_id, shown, next_at)
             SELECT report_id, $8, now() + interval '30 seconds' FROM report WHERE notification = 'queued'",
                world.t("reports")
            ))
            .bind(id)
            .bind(&member)
            .bind(&input.message)
            .bind(&input.pr)
            .bind(&input.client_version)
            .bind(&input.context)
            .bind(notification)
            .bind(&shown)
            .execute(&st.pool)
            .await?;
            let receipt = ReportReceipt {
                report_id: id,
                notification: notification.into(),
                repository_url: st.cfg.repository_url.clone(),
            };
            Ok((
                StatusCode::ACCEPTED,
                "report",
                serde_json::to_value(receipt).map_err(AppError::internal)?,
            ))
        },
    )
    .await
}
