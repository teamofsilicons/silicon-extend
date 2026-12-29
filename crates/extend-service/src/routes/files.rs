//! Files made in sessions: listing, Briefcase links, and keeping a file before it self-destructs.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use extend_protocol::ErrorCode;
use extend_protocol::model::{FileInfo, FileKind};
use futures::StreamExt as _;
use serde::Deserialize;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{decode_cursor, encode_cursor, limit, ok};
use crate::error::{AppError, AppResult};
use crate::files::not_found;
use crate::state::{Auth, Shared};

#[derive(sqlx::FromRow)]
struct FileRow {
    file_id: Uuid,
    device_id: String,
    session_id: Option<String>,
    command_id: Option<Uuid>,
    created_by: String,
    shared_with: Option<String>,
    name: String,
    kind: String,
    content_type: String,
    size_bytes: i64,
    url: String,
    self_destruct_at: Option<OffsetDateTime>,
    permanent: bool,
    created_at: OffsetDateTime,
}

impl FileRow {
    async fn view(self, state: &crate::state::AppState) -> FileInfo {
        let directory = &state.accounts.directory;
        let shared_with = match &self.shared_with {
            Some(u) => Some(directory.public_id(u).await),
            None => None,
        };
        FileInfo {
            file_id: self.file_id,
            name: self.name,
            kind: FileKind::parse(&self.kind),
            content_type: self.content_type,
            size_bytes: self.size_bytes,
            url: self.url,
            self_destruct_at: self.self_destruct_at,
            permanent: self.permanent,
            session_id: self.session_id.and_then(|s| s.parse().ok()),
            device_id: self.device_id.parse().ok(),
            command_id: self.command_id,
            created_by: Some(directory.public_id(&self.created_by).await),
            shared_with,
            created_at: Some(self.created_at),
            team: None,
            created_by_uuid: Some(self.created_by),
            shared_with_uuid: self.shared_with,
        }
    }
}

const COLS: &str = "f.file_id, f.device_id, f.session_id, f.command_id, f.created_by, f.shared_with, f.name, f.kind, f.content_type, f.size_bytes, f.url, f.self_destruct_at, f.permanent, f.created_at";

#[derive(Deserialize)]
pub struct ListQuery {
    session_id: Option<String>,
    device_id: Option<String>,
    kind: Option<String>,
    /// A Silicon the caller looks after (`si:` id or uuid): only the files it made.
    silicon: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

/// Who sees a file (`$1` is the caller's uuid): the Silicon that made it, while it has access to
/// the device; the Carbon who paired the device it was made on; the custodian of the Silicon that
/// made it.
fn who(auth: &Auth, org_ids: &str) -> String {
    let personal = if auth.p.is_silicon() {
        format!(
            "f.created_by = $1 AND EXISTS (SELECT 1 FROM {} a WHERE a.device_id = f.device_id AND a.silicon_id = $1)",
            auth.world.t("device_access")
        )
    } else {
        format!(
            "(EXISTS (SELECT 1 FROM {} d WHERE d.device_id = f.device_id AND d.owner_id = $1)
              OR EXISTS (SELECT 1 FROM {} a WHERE a.uuid = f.created_by AND a.custodian_uuid = $1))",
            auth.world.t("devices"),
            auth.world.t("accounts")
        )
    };
    format!(
        "((({personal}) AND NOT EXISTS(SELECT 1 FROM extend.devices d WHERE d.device_id=f.device_id AND d.owner_id LIKE 'organization:%')) OR (f.device_id=ANY({org_ids}) AND f.created_by=$1))"
    )
}

pub async fn list(State(state): State<Shared>, auth: Auth, Query(q): Query<ListQuery>) -> AppResult<Response> {
    let lim = limit(q.limit)?;
    let before: Option<Uuid> = q
        .cursor
        .as_deref()
        .map(decode_cursor)
        .transpose()?
        .and_then(|c| c.parse().ok());
    let creator = match &q.silicon {
        Some(s) if auth.p.is_carbon() => Some(super::silicons::looked_after(&state, &auth, s).await?.uuid),
        Some(_) => return Err(AppError::invalid("A Silicon lists its own files; leave out ?silicon=.")),
        None => None,
    };
    let rows: Vec<FileRow> = sqlx::query_as(sql!(
        "SELECT {COLS} FROM {} f WHERE {}
           AND (f.self_destruct_at IS NULL OR f.self_destruct_at > now())
           AND ($2::text IS NULL OR f.session_id = $2) AND ($3::text IS NULL OR f.device_id = $3) AND ($4::text IS NULL OR f.kind = $4)
           AND ($5::uuid IS NULL OR f.file_id < $5) AND ($7::text IS NULL OR f.created_by = $7)
         ORDER BY f.file_id DESC LIMIT $6",
        auth.world.t("files"),
        who(&auth,"$8")
    ))
    .bind(auth.p.uuid())
    .bind(&q.session_id)
    .bind(&q.device_id)
    .bind(&q.kind)
    .bind(before)
    .bind(lim + 1)
    .bind(&creator)
    .bind(crate::organizations::visible_ids(&state,&auth.p).await?.0)
    .fetch_all(&state.pool)
    .await?;
    let more = rows.len() as i64 > lim;
    let mut items: Vec<FileInfo> = Vec::new();
    for r in rows.into_iter().take(lim as usize) {
        items.push(r.view(&state).await);
    }
    let next = more.then(|| encode_cursor(&items.last().map(|f| f.file_id.to_string()).unwrap_or_default()));
    Ok(ok("files", serde_json::json!({"items": items, "next_cursor": next})))
}

async fn visible(state: &Shared, auth: &Auth, file_id: Uuid) -> AppResult<FileRow> {
    sqlx::query_as(sql!(
        "SELECT {COLS} FROM {} f WHERE f.file_id = $2 AND {} AND (f.self_destruct_at IS NULL OR f.self_destruct_at > now())",
        auth.world.t("files"),
        who(auth,"$3")
    ))
    .bind(auth.p.uuid())
    .bind(file_id)
    .bind(crate::organizations::visible_ids(state,&auth.p).await?.0)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(not_found)
}

/// Resolve private display media through the same visibility and Briefcase delegation as a
/// download. Unrelated public URLs remain device-side URLs; no caller-provided URL is fetched.
pub(crate) async fn display_attachment(
    state: &Shared,
    auth: &Auth,
    value: &str,
    kind: &str,
    max_bytes: usize,
) -> AppResult<Option<extend_protocol::model::Attachment>> {
    let id = if let Some(id) = value.strip_prefix("file:") {
        Some(
            id.parse::<Uuid>()
                .map_err(|_| AppError::invalid("Use file:<file_id> with a valid Extend file UUID."))?,
        )
    } else {
        value.parse::<Uuid>().ok()
    };
    let f = if let Some(id) = id {
        visible(state, auth, id).await?
    } else {
        let Ok(url) = url::Url::parse(value) else {
            return Ok(None);
        };
        if !matches!(url.scheme(), "http" | "https") {
            return Ok(None);
        }
        let same_origin = |base: &str| url::Url::parse(base).is_ok_and(|base| base.origin() == url.origin());
        if same_origin(&state.cfg.public_url)
            && let Some(id) = url
                .path()
                .strip_prefix("/api/v2/files/")
                .or_else(|| url.path().strip_prefix("/api/v1/files/"))
                .and_then(|s| s.strip_suffix("/content"))
                .or_else(|| url.path().strip_prefix("/dev/files/"))
        {
            visible(state, auth, id.parse().map_err(|_| not_found())?).await?
        } else {
            let id: Option<(Uuid,)> = sqlx::query_as(sql!(
                "SELECT file_id FROM {} WHERE url = $1 LIMIT 1",
                auth.world.t("files")
            ))
            .bind(value)
            .fetch_optional(&state.pool)
            .await?;
            match id {
                Some((id,)) => visible(state, auth, id).await?,
                None => {
                    if let crate::config::FilesMode::Briefcase { web_url, .. } = &state.cfg.files
                        && same_origin(web_url)
                    {
                        return Err(not_found());
                    }
                    return Ok(None);
                }
            }
        }
    };
    let media_type = f
        .content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !media_type.starts_with(&format!("{kind}/")) {
        return Err(AppError::invalid(format!(
            "{} is {}, not a {kind} file.",
            f.name, f.content_type
        )));
    }
    if f.size_bytes < 0 || f.size_bytes as u64 > max_bytes as u64 {
        return Err(crate::files::too_large(max_bytes));
    }
    let (bytes, _) = state.files.read_bounded(&auth.p, f.file_id, max_bytes).await?;
    // Expiry can pass during a slow read. Never forward a file that self-destructed meanwhile.
    visible(state, auth, f.file_id).await?;
    Ok(Some(extend_protocol::model::Attachment {
        name: format!("extend-{}", Uuid::new_v4()),
        content_type: f.content_type,
        content_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
    }))
}

pub async fn get(State(state): State<Shared>, auth: Auth, Path(file_id): Path<Uuid>) -> AppResult<Response> {
    Ok(ok("file", visible(&state, &auth, file_id).await?.view(&state).await))
}

/// Cancels a file's self-destruct: the Silicon that made it, or its custodian.
pub async fn keep(State(state): State<Shared>, auth: Auth, Path(file_id): Path<Uuid>) -> AppResult<Response> {
    let f = visible(&state, &auth, file_id).await?;
    let custodian = auth.p.is_carbon()
        && state
            .accounts
            .directory
            .is_custodian(auth.p.uuid(), &f.created_by)
            .await;
    if f.created_by != auth.p.uuid() && !custodian {
        let maker = state.accounts.directory.public_id(&f.created_by).await;
        return Err(AppError::new(
            ErrorCode::NotSessionOwner,
            format!("Only {maker} (the Silicon that made it) or its custodian can make this file permanent."),
        ));
    }
    if f.permanent {
        return Err(AppError::new(
            ErrorCode::NotSelfDestructing,
            "This file is already permanent.",
        ));
    }
    sqlx::query(sql!(
        "UPDATE {} SET permanent = true, self_destruct_at = NULL WHERE file_id = $1",
        auth.world.t("files")
    ))
    .bind(file_id)
    .execute(&state.pool)
    .await?;
    Ok(ok("file", visible(&state, &auth, file_id).await?.view(&state).await))
}

/// Which bytes of a file a `Range` header asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteRange {
    /// No usable range (none, several, or malformed): the whole file.
    Full,
    /// First and last byte, inclusive.
    Part(u64, u64),
    /// A range that starts past the end of the file.
    Unsatisfiable,
}

/// Reads a single `bytes=` range (RFC 9110 section 14.2). Several ranges, other units and malformed
/// ranges are ignored (the whole file is served), which the RFC allows.
pub fn byte_range(value: &str, total: u64) -> ByteRange {
    let Some(spec) = value.trim().strip_prefix("bytes=") else {
        return ByteRange::Full;
    };
    if spec.contains(',') {
        return ByteRange::Full;
    }
    let Some((first, last)) = spec.trim().split_once('-') else {
        return ByteRange::Full;
    };
    let (first, last) = (first.trim(), last.trim());
    if first.is_empty() {
        // The last N bytes.
        return match last.parse::<u64>() {
            Ok(0) => ByteRange::Unsatisfiable,
            Ok(_) if total == 0 => ByteRange::Unsatisfiable,
            Ok(n) => ByteRange::Part(total - n.min(total), total - 1),
            Err(_) => ByteRange::Full,
        };
    }
    let Ok(start) = first.parse::<u64>() else {
        return ByteRange::Full;
    };
    let end = if last.is_empty() {
        None
    } else {
        match last.parse::<u64>() {
            Ok(e) if e >= start => Some(e),
            _ => return ByteRange::Full,
        }
    };
    if start >= total {
        return ByteRange::Unsatisfiable;
    }
    ByteRange::Part(start, end.unwrap_or(u64::MAX).min(total - 1))
}

/// `attachment` with the file's name, as plain ASCII and as RFC 8187 UTF-8.
pub fn content_disposition(name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| {
            if (c.is_ascii_graphic() && c != '"' && c != '\\') || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut encoded = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// A file's bytes (`GET /api/v2/files/{file_id}/content`), for the Silicon that made it, the
/// Carbon who owns its device, and the Silicon's custodian. They are read from Briefcase as the caller, so Briefcase's own
/// sharing applies too. One `Range: bytes=` range is honoured (206, or 416 past the end).
pub async fn content(
    State(state): State<Shared>,
    auth: Auth,
    Path(file_id): Path<Uuid>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let f = visible(&state, &auth, file_id).await?;
    // Read through Briefcase as the caller, so Briefcase's own sharing applies too.
    let file = match state.files.open(&auth.p, file_id).await {
        Ok(found) => found,
        Err(e)
            if auth.p.is_carbon()
                && f.shared_with.is_none()
                && matches!(e.code(), ErrorCode::NoAccess | ErrorCode::FileNotFound) =>
        {
            let maker = state.accounts.directory.public_id(&f.created_by).await;
            return Err(e.hint(format!(
                "Sharing {} with you failed when it was made, so Briefcase won't let you read it. Ask {maker} to share it with you in Briefcase.",
                f.name
            )));
        }
        Err(e) => return Err(e),
    };
    let content_type = if f.content_type.trim().is_empty() {
        file.content_type
    } else {
        f.content_type.clone()
    };
    let total = file.size.unwrap_or(f.size_bytes.unsigned_abs());
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map_or(ByteRange::Full, |v| byte_range(v, total));
    let (status, first, length, content_range) = match range {
        ByteRange::Full => (StatusCode::OK, 0, total, None),
        ByteRange::Part(first, last) => (
            StatusCode::PARTIAL_CONTENT,
            first,
            last - first + 1,
            Some(format!("bytes {first}-{last}/{total}")),
        ),
        ByteRange::Unsatisfiable => {
            let mut resp = AppError::invalid(format!(
                "The requested range starts past the end of {}, which is {total} bytes.",
                f.name
            ))
            .hint("Ask for a range inside the file, or leave out the Range header to get all of it.")
            .into_response();
            *resp.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{total}")) {
                resp.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return Ok(resp);
        }
    };
    let body = axum::body::Body::from_stream(part(file.stream, first, length));
    let mut resp = (status, body).into_response();
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&content_type).unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    if let Ok(v) = HeaderValue::from_str(&content_disposition(&f.name)) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    if let Some(r) = content_range.and_then(|r| HeaderValue::from_str(&r).ok()) {
        h.insert(header::CONTENT_RANGE, r);
    }
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    // Files are whatever a device made: never let a browser run one in Extend's origin.
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'"),
    );
    Ok(resp)
}

/// The `length` bytes of `stream` from `first` on, piece by piece.
fn part(
    stream: crate::uploads::ByteStream,
    first: u64,
    length: u64,
) -> impl futures::Stream<Item = std::io::Result<bytes::Bytes>> {
    futures::stream::unfold(Some((stream, first, length)), |state| async move {
        let (mut stream, mut skip, left) = state?;
        if left == 0 {
            return None;
        }
        loop {
            let mut chunk = match stream.next().await? {
                Ok(chunk) => chunk,
                Err(e) => return Some((Err(e), None)),
            };
            let skipped = usize::try_from(skip).unwrap_or(usize::MAX).min(chunk.len());
            let _ = chunk.split_to(skipped);
            skip -= skipped as u64;
            chunk.truncate(usize::try_from(left).unwrap_or(usize::MAX));
            if !chunk.is_empty() {
                let left = left - chunk.len() as u64;
                return Some((Ok(chunk), Some((stream, skip, left))));
            }
        }
    })
}

/// Serves a file kept on local disk (development and tests only).
pub async fn local_file(State(state): State<Shared>, Path(file_id): Path<Uuid>) -> Response {
    match state.files.read_local(file_id).await {
        Some((bytes, ct)) => {
            let mut resp = (StatusCode::OK, bytes).into_response();
            if let Ok(v) = HeaderValue::from_str(&ct) {
                resp.headers_mut().insert("content-type", v);
            }
            resp
        }
        None => not_found().into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_part_of_a_stream_has_exactly_its_bytes() {
        let whole: Vec<u8> = (0..=99).collect();
        for (first, length) in [(0u64, 100u64), (0, 1), (7, 7), (13, 40), (99, 1), (0, 0)] {
            let pieces: Vec<_> = whole.chunks(7).map(|c| Ok(bytes::Bytes::copy_from_slice(c))).collect();
            let got: Vec<u8> = part(futures::stream::iter(pieces).boxed(), first, length)
                .map(|c: std::io::Result<bytes::Bytes>| c.unwrap().to_vec())
                .concat()
                .await;
            assert_eq!(
                got,
                whole[first as usize..(first + length) as usize],
                "{first} {length}"
            );
        }
    }

    #[test]
    fn reads_one_byte_range() {
        use ByteRange::*;
        assert_eq!(byte_range("bytes=0-3", 10), Part(0, 3));
        assert_eq!(byte_range("bytes=4-", 10), Part(4, 9));
        assert_eq!(byte_range("bytes=-3", 10), Part(7, 9));
        assert_eq!(byte_range("bytes=-30", 10), Part(0, 9));
        assert_eq!(byte_range("bytes=2-99", 10), Part(2, 9));
        assert_eq!(byte_range("bytes=10-", 10), Unsatisfiable);
        assert_eq!(byte_range("bytes=-0", 10), Unsatisfiable);
        assert_eq!(byte_range("bytes=0-", 0), Unsatisfiable);
        // Ignored: several ranges, other units, nonsense, last before first.
        assert_eq!(byte_range("bytes=0-1,4-5", 10), Full);
        assert_eq!(byte_range("items=0-1", 10), Full);
        assert_eq!(byte_range("bytes=x-1", 10), Full);
        assert_eq!(byte_range("bytes=5-2", 10), Full);
    }

    #[test]
    fn names_the_file_for_download() {
        assert_eq!(
            content_disposition("shot.png"),
            "attachment; filename=\"shot.png\"; filename*=UTF-8''shot.png"
        );
        assert_eq!(
            content_disposition("a \"b\" é.txt"),
            "attachment; filename=\"a _b_ _.txt\"; filename*=UTF-8''a%20%22b%22%20%C3%A9.txt"
        );
    }
}
