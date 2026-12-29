//! Files on their way from a device to Briefcase. A device sends a file to any copy of the
//! service, and the copy that ran the command stores it in Briefcase, so the bytes wait where every
//! copy can read them: an S3 bucket. In development, and on a single server, a folder on disk.
//!
//! Files pass through piece by piece, never whole in memory.

use std::path::PathBuf;

use axum::body::Body;
use bytes::{Bytes, BytesMut};
use extend_protocol::{ErrorCode, ids};
use futures::StreamExt as _;
use futures::stream::BoxStream;
use sha2::{Digest as _, Sha256};
use tokio::io::AsyncWriteExt as _;
use uuid::Uuid;

use crate::error::{AppError, AppResult};

/// S3 takes parts of at least 5 MiB. One part at a time is in memory per upload.
const PART_BYTES: usize = 5 << 20;
/// Uploads passing through at the same time; more wait their turn.
const AT_ONCE: usize = 4;

pub type ByteStream = BoxStream<'static, std::io::Result<Bytes>>;

enum Place {
    Disk(PathBuf),
    S3 { client: aws_sdk_s3::Client, bucket: String },
}

pub struct Uploads {
    place: std::sync::Arc<Place>,
    turns: std::sync::Arc<tokio::sync::Semaphore>,
}

/// A file that arrived whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    pub object: String,
    pub sha256: String,
    pub size: u64,
}

fn failed(doing: &str, e: impl std::fmt::Display) -> AppError {
    tracing::error!(error = %e, "{doing} failed");
    AppError::new(
        ErrorCode::ServiceUnavailable,
        "Extend could not keep the file on its way to Briefcase.",
    )
    .hint("Run the command again.")
}

impl Uploads {
    pub fn on_disk(dir: PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        Ok(Self::at(Place::Disk(dir)))
    }

    /// `endpoint`: another S3 than Amazon's (tests). Who may use the bucket comes from the SDK's
    /// normal chain: in a pod, its role.
    pub async fn in_bucket(bucket: String, endpoint: Option<&str>) -> Self {
        let shared = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
        let mut config = aws_sdk_s3::config::Builder::from(&shared);
        if let Some(endpoint) = endpoint {
            config = config.endpoint_url(endpoint).force_path_style(true);
        }
        Self::at(Place::S3 {
            client: aws_sdk_s3::Client::from_conf(config.build()),
            bucket,
        })
    }

    fn at(place: Place) -> Self {
        Self {
            place: std::sync::Arc::new(place),
            turns: std::sync::Arc::new(tokio::sync::Semaphore::new(AT_ONCE)),
        }
    }

    /// Keeps a file of at most `max` bytes under a name of its own, so a second try at the same
    /// upload never writes over the first. Runs on even when the caller goes away, so a file cut
    /// off in the middle is cleaned up.
    pub async fn receive(&self, upload_id: Uuid, body: Body, max: u64) -> AppResult<Received> {
        let object = format!("uploads/{upload_id}/{}", Uuid::new_v4().simple());
        let (place, turns) = (self.place.clone(), self.turns.clone());
        tokio::spawn(async move {
            let _turn = turns.acquire_owned().await.map_err(AppError::internal)?;
            let received = match &*place {
                Place::Disk(dir) => to_disk(dir, &object, body, max).await,
                Place::S3 { client, bucket } => to_s3(client, bucket, &object, body, max).await,
            };
            if received.is_err() {
                remove(&place, &object).await;
            }
            let (sha256, size) = received?;
            Ok(Received { object, sha256, size })
        })
        .await
        .map_err(AppError::internal)?
    }

    /// The bytes of a kept file; `None` when it isn't there.
    pub async fn open(&self, object: &str) -> AppResult<Option<ByteStream>> {
        match &*self.place {
            Place::Disk(dir) => match tokio::fs::File::open(dir.join(on_disk(object))).await {
                Ok(f) => Ok(Some(read_file(f))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(failed("opening an upload", e)),
            },
            Place::S3 { client, bucket } => match client.get_object().bucket(bucket).key(object).send().await {
                Ok(o) => Ok(Some(read_file(o.body.into_async_read()))),
                Err(e) if e.as_service_error().is_some_and(|e| e.is_no_such_key()) => Ok(None),
                Err(e) => Err(failed("reading an upload", aws_sdk_s3::error::DisplayErrorContext(e))),
            },
        }
    }

    /// Whether it is gone. If not, whoever remembers it has to go on remembering it.
    pub async fn remove(&self, object: &str) -> bool {
        remove(&self.place, object).await
    }
}

fn on_disk(object: &str) -> String {
    object.trim_start_matches("uploads/").replace('/', ".")
}

pub(crate) fn read_file(r: impl tokio::io::AsyncRead + Send + Unpin + 'static) -> ByteStream {
    futures::stream::unfold(Some(r), |r| async move {
        use tokio::io::AsyncReadExt as _;
        let mut r = r?;
        let mut buf = BytesMut::with_capacity(64 << 10);
        match r.read_buf(&mut buf).await {
            Ok(0) => None,
            Ok(_) => Some((Ok(buf.freeze()), Some(r))),
            Err(e) => Some((Err(e), None)),
        }
    })
    .boxed()
}

async fn remove(place: &Place, object: &str) -> bool {
    match place {
        Place::Disk(dir) => {
            let removed = tokio::fs::remove_file(dir.join(on_disk(object))).await;
            removed.is_ok() || removed.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        }
        Place::S3 { client, bucket } => {
            let removed = client.delete_object().bucket(bucket).key(object).send().await;
            if let Err(e) = &removed {
                tracing::warn!(error = %aws_sdk_s3::error::DisplayErrorContext(e), "deleting an upload failed; it is tried again");
            }
            removed.is_ok()
        }
    }
}

/// Counts and hashes what passes.
struct Passing {
    hash: Sha256,
    size: u64,
    max: u64,
}

impl Passing {
    fn new(max: u64) -> Self {
        Self {
            hash: Sha256::new(),
            size: 0,
            max,
        }
    }
    fn take(&mut self, chunk: Result<Bytes, axum::Error>) -> AppResult<Bytes> {
        let chunk = chunk.map_err(|e| AppError::invalid(format!("The file was cut off while it was sent: {e}")))?;
        self.size += chunk.len() as u64;
        if self.size > self.max {
            return Err(AppError::new(ErrorCode::PayloadTooLarge, "Files are limited to 1 GiB."));
        }
        self.hash.update(&chunk);
        Ok(chunk)
    }
    fn done(self) -> (String, u64) {
        (ids::hex_lower(&self.hash.finalize()), self.size)
    }
}

async fn to_disk(dir: &std::path::Path, object: &str, body: Body, max: u64) -> AppResult<(String, u64)> {
    let mut file = tokio::fs::File::create(dir.join(on_disk(object)))
        .await
        .map_err(|e| failed("writing an upload", e))?;
    let mut passing = Passing::new(max);
    let mut body = body.into_data_stream();
    while let Some(chunk) = body.next().await {
        let chunk = passing.take(chunk)?;
        file.write_all(&chunk)
            .await
            .map_err(|e| failed("writing an upload", e))?;
    }
    file.flush().await.map_err(|e| failed("writing an upload", e))?;
    Ok(passing.done())
}

async fn to_s3(
    client: &aws_sdk_s3::Client,
    bucket: &str,
    object: &str,
    body: Body,
    max: u64,
) -> AppResult<(String, u64)> {
    use aws_sdk_s3::error::DisplayErrorContext as Why;
    use aws_sdk_s3::types::{CompletedMultipartUpload, CompletedPart};
    let mut passing = Passing::new(max);
    let mut body = body.into_data_stream();
    let mut buffer = BytesMut::new();
    let mut more = true;
    while more && buffer.len() < PART_BYTES {
        match body.next().await {
            Some(chunk) => buffer.extend_from_slice(&passing.take(chunk)?),
            None => more = false,
        }
    }
    if !more {
        client
            .put_object()
            .bucket(bucket)
            .key(object)
            .body(buffer.freeze().into())
            .send()
            .await
            .map_err(|e| failed("keeping an upload", Why(e)))?;
        return Ok(passing.done());
    }
    let started = client
        .create_multipart_upload()
        .bucket(bucket)
        .key(object)
        .send()
        .await
        .map_err(|e| failed("starting an upload", Why(e)))?;
    let id = started
        .upload_id()
        .ok_or_else(|| failed("starting an upload", "S3 gave no upload id"))?
        .to_owned();
    let sent = async {
        let mut parts = Vec::new();
        loop {
            while more && buffer.len() < PART_BYTES {
                match body.next().await {
                    Some(chunk) => buffer.extend_from_slice(&passing.take(chunk)?),
                    None => more = false,
                }
            }
            if buffer.is_empty() {
                break;
            }
            let number = i32::try_from(parts.len() + 1).map_err(AppError::internal)?;
            let part = client
                .upload_part()
                .bucket(bucket)
                .key(object)
                .upload_id(&id)
                .part_number(number)
                .body(buffer.split().freeze().into())
                .send()
                .await
                .map_err(|e| failed("keeping part of an upload", Why(e)))?;
            parts.push(
                CompletedPart::builder()
                    .part_number(number)
                    .set_e_tag(part.e_tag().map(str::to_owned))
                    .build(),
            );
        }
        client
            .complete_multipart_upload()
            .bucket(bucket)
            .key(object)
            .upload_id(&id)
            .multipart_upload(CompletedMultipartUpload::builder().set_parts(Some(parts)).build())
            .send()
            .await
            .map_err(|e| failed("finishing an upload", Why(e)))?;
        AppResult::Ok(())
    }
    .await;
    if let Err(e) = sent {
        let _ = client
            .abort_multipart_upload()
            .bucket(bucket)
            .key(object)
            .upload_id(&id)
            .send()
            .await;
        return Err(e);
    }
    Ok(passing.done())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn read(u: &Uploads, object: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let mut s = u.open(object).await.unwrap().unwrap();
        while let Some(c) = s.next().await {
            out.extend_from_slice(&c.unwrap());
        }
        out
    }

    /// The same checks for the folder and, when `EXTEND_TEST_S3_ENDPOINT` names one, for S3.
    async fn check(u: Uploads) {
        for size in [0usize, 10, PART_BYTES, PART_BYTES * 2 + 17] {
            let bytes: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            let chunks: Vec<std::io::Result<Bytes>> =
                bytes.chunks(70_001).map(|c| Ok(Bytes::copy_from_slice(c))).collect();
            let id = Uuid::now_v7();
            let got = u
                .receive(id, Body::from_stream(futures::stream::iter(chunks)), 1 << 30)
                .await
                .unwrap();
            assert_eq!(got.size, size as u64);
            assert_eq!(got.sha256, ids::hex_lower(&Sha256::digest(&bytes)));
            assert!(read(&u, &got.object).await == bytes, "{size} bytes came back different");
            u.remove(&got.object).await;
            assert!(u.open(&got.object).await.unwrap().is_none());
        }
        // Too large, and cut off in the middle: refused, and nothing stays.
        let e = u
            .receive(Uuid::now_v7(), Body::from(vec![1u8; 11]), 10)
            .await
            .unwrap_err();
        assert_eq!(e.code(), ErrorCode::PayloadTooLarge);
        let cut: Vec<std::io::Result<Bytes>> = vec![
            Ok(Bytes::from(vec![1u8; PART_BYTES + 5])),
            Err(std::io::Error::other("gone")),
        ];
        let e = u
            .receive(Uuid::now_v7(), Body::from_stream(futures::stream::iter(cut)), 1 << 30)
            .await
            .unwrap_err();
        assert_eq!(e.code(), ErrorCode::InvalidInput);
    }

    #[tokio::test]
    async fn files_pass_through_the_folder() {
        let dir = std::env::temp_dir().join(format!("extend_uploads_{}", Uuid::new_v4().simple()));
        check(Uploads::on_disk(dir.clone()).unwrap()).await;
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            0,
            "refused files leave nothing"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn files_pass_through_s3() {
        let Ok(endpoint) = std::env::var("EXTEND_TEST_S3_ENDPOINT") else {
            assert!(std::env::var_os("CI").is_none(), "CI must set EXTEND_TEST_S3_ENDPOINT");
            eprintln!("not tested: EXTEND_TEST_S3_ENDPOINT is unset");
            return;
        };
        let _ = rustls::crypto::ring::default_provider().install_default();
        let bucket = std::env::var("EXTEND_TEST_S3_BUCKET").unwrap_or_else(|_| "extend-test".into());
        check(Uploads::in_bucket(bucket, Some(&endpoint)).await).await;
    }
}
