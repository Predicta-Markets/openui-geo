//! Managed dataset files in S3 or any S3-compatible store (rustfs in dev and CI).
//!
//! Only objects under `datasets/` are written, and `remove` refuses any location outside the
//! configured bucket, so a bad record can never delete a file the server does not own. Reads
//! (`get_to_file`) take the bucket from the URL: hosts register files in their own buckets, and
//! the caller's allowlist (`GEO_ALLOWED_SOURCE_PREFIXES`) decides which ones may be read.

use std::path::Path;

use aws_sdk_s3::Client;
use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region};
use aws_sdk_s3::primitives::ByteStream;
use tokio::io::AsyncWriteExt;

use crate::{Dataset, FileStore, GetError};

/// Key prefix of every object this store writes.
pub const MANAGED_PREFIX: &str = "datasets/";

/// Split an `s3://bucket/key` URL into its bucket and key. Both must be non-empty.
pub fn split_s3(location: &str) -> Result<(String, String), String> {
    let rest = location
        .strip_prefix("s3://")
        .ok_or_else(|| format!("not an s3:// location: {location}"))?;
    let (bucket, key) = rest
        .split_once('/')
        .ok_or_else(|| format!("no key in {location}"))?;
    if bucket.is_empty() {
        return Err(format!("no bucket in {location}"));
    }
    if key.is_empty() {
        return Err(format!("no key in {location}"));
    }
    Ok((bucket.to_string(), key.to_string()))
}

#[derive(Clone)]
pub struct S3FileStore {
    client: Client,
    bucket: String,
}

impl S3FileStore {
    /// `endpoint_url` is set for S3-compatible stores; path-style addressing is used so that
    /// `http://rustfs:9000/<bucket>/<key>` works without DNS for the bucket name.
    pub fn new(
        bucket: &str,
        endpoint_url: Option<&str>,
        region: &str,
        access_key_id: &str,
        secret_access_key: &str,
    ) -> Self {
        let mut conf = aws_sdk_s3::Config::builder()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::new(region.to_string()))
            .credentials_provider(Credentials::new(
                access_key_id,
                secret_access_key,
                None,
                None,
                "geo-server",
            ))
            .force_path_style(true);
        if let Some(url) = endpoint_url {
            conf = conf.endpoint_url(url);
        }
        Self {
            client: Client::from_conf(conf.build()),
            bucket: bucket.to_string(),
        }
    }

    pub fn bucket(&self) -> &str {
        &self.bucket
    }

    /// The `s3://` location of a key in this store's bucket.
    pub fn location_of(&self, key: &str) -> String {
        format!("s3://{}/{}", self.bucket, key)
    }

    /// Split an `s3://bucket/key` location. Only this store's bucket is accepted.
    fn split(&self, location: &str) -> Result<String, String> {
        let (bucket, key) = split_s3(location)?;
        if bucket != self.bucket {
            return Err(format!("{location} is outside the managed bucket"));
        }
        Ok(key)
    }

    /// Create this store's bucket if it does not exist yet (tests only; operators create buckets).
    pub async fn ensure_bucket(&self) -> Result<(), String> {
        let exists = self
            .client
            .head_bucket()
            .bucket(&self.bucket)
            .send()
            .await
            .is_ok();
        if exists {
            return Ok(());
        }
        match self
            .client
            .create_bucket()
            .bucket(&self.bucket)
            .send()
            .await
        {
            Ok(_) => Ok(()),
            // Another test may have created it in the meantime.
            Err(_)
                if self
                    .client
                    .head_bucket()
                    .bucket(&self.bucket)
                    .send()
                    .await
                    .is_ok() =>
            {
                Ok(())
            }
            Err(e) => Err(format!("create bucket {} failed: {e}", self.bucket)),
        }
    }

    /// Keys under `prefix` in the bucket, for tests and operations.
    pub async fn list_keys(&self, prefix: &str) -> Result<Vec<String>, String> {
        let out = self
            .client
            .list_objects_v2()
            .bucket(&self.bucket)
            .prefix(prefix)
            .send()
            .await
            .map_err(|e| format!("list failed: {e}"))?;
        Ok(out
            .contents()
            .iter()
            .filter_map(|o| o.key().map(str::to_string))
            .collect())
    }

    /// Write a test object under any key (tests only; the store itself writes under `datasets/`).
    pub async fn put_test_object(&self, key: &str, path: &Path) -> Result<(), String> {
        let body = ByteStream::from_path(path)
            .await
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        self.client
            .put_object()
            .bucket(&self.bucket)
            .key(key)
            .body(body)
            .send()
            .await
            .map(|_| ())
            .map_err(|e| format!("upload of {key} failed: {e}"))
    }

    async fn delete_location(&self, location: &str) -> Result<(), String> {
        let key = self.split(location)?;
        self.client
            .delete_object()
            .bucket(&self.bucket)
            .key(&key)
            .send()
            .await
            .map_err(|e| format!("delete of {key} failed: {e}"))?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl FileStore for S3FileStore {
    async fn remove(&self, d: &Dataset) -> Result<(), String> {
        self.delete_location(&d.location).await?;
        if let Some(tiles) = &d.tiles_path {
            self.delete_location(tiles).await?;
        }
        Ok(())
    }

    async fn remove_locations(&self, locations: &[String]) -> Result<(), String> {
        for location in locations {
            self.delete_location(location).await?;
        }
        Ok(())
    }

    async fn put_file(&self, key: &str, path: &Path) -> Result<String, String> {
        if !key.starts_with(MANAGED_PREFIX) {
            return Err(format!("managed keys start with {MANAGED_PREFIX}"));
        }
        let body = ByteStream::from_path(path)
            .await
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        self.client
            .put_object()
            .bucket(&self.bucket)
            .key(key)
            .body(body)
            .send()
            .await
            .map_err(|e| format!("upload of {key} failed: {e}"))?;
        Ok(self.location_of(key))
    }

    async fn get_to_file(
        &self,
        location: &str,
        path: &Path,
        max_bytes: u64,
    ) -> Result<u64, GetError> {
        // Any bucket: the caller has already checked `location` against its allowlist.
        let (bucket, key) = split_s3(location).map_err(GetError::Failed)?;
        let out = self
            .client
            .get_object()
            .bucket(&bucket)
            .key(&key)
            .send()
            .await
            .map_err(|e| GetError::Failed(format!("cannot read {location}: {e}")))?;
        let mut body = out.body;
        let mut file = tokio::fs::File::create(path)
            .await
            .map_err(|e| GetError::Failed(format!("cannot write temp file: {e}")))?;
        let mut total: u64 = 0;
        while let Some(chunk) = body
            .try_next()
            .await
            .map_err(|e| GetError::Failed(format!("read of {location} failed: {e}")))?
        {
            total += chunk.len() as u64;
            if total > max_bytes {
                return Err(GetError::TooLarge);
            }
            file.write_all(&chunk)
                .await
                .map_err(|e| GetError::Failed(format!("cannot write temp file: {e}")))?;
        }
        file.flush()
            .await
            .map_err(|e| GetError::Failed(format!("cannot write temp file: {e}")))?;
        Ok(total)
    }
}
