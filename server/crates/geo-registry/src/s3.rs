//! S3 access for managed files and host-supplied `s3://` sources, through `object_store`.
//!
//! One client per bucket, built from the same settings as the managed bucket. The endpoint is
//! operator configuration (`GEO_S3_ENDPOINT_URL`); it is never resolved from a request.
//!
//! Dataset files are written under [`MANAGED_PREFIX`] and boundary tiles under `boundaries/`.
//! `remove` refuses any location outside the configured bucket, so a bad record can never delete a
//! file the server does not own. Reads (`get_to_file`) take the bucket from the URL: hosts register
//! files in their own buckets, and the caller's allowlist (`GEO_ALLOWED_SOURCE_PREFIXES`) decides
//! which ones may be read.

use std::path::Path;
use std::sync::Arc;

use futures::StreamExt;
use object_store::aws::AmazonS3Builder;
use object_store::buffered::BufWriter;
use object_store::path::Path as ObjectPath;
use object_store::{ObjectStore, PutPayload};
use tokio::io::AsyncWriteExt;

use crate::{Dataset, FileStore, GetError, Kind, RegistryError};

/// Key prefix of every dataset file this store writes.
pub const MANAGED_PREFIX: &str = "datasets/";

/// Connection settings for S3 storage. All four keys must be set for managed storage.
#[derive(Clone)]
pub struct S3Settings {
    pub endpoint_url: Option<String>,
    /// The managed bucket: dataset files go under `datasets/`, boundary tiles under `boundaries/`.
    pub bucket: String,
    pub region: String,
    pub access_key_id: String,
    pub secret_access_key: String,
}

impl std::fmt::Debug for S3Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3Settings")
            .field("endpoint_url", &self.endpoint_url)
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("access_key_id", &"<redacted>")
            .field("secret_access_key", &"<redacted>")
            .finish()
    }
}

/// A client for `bucket` with the settings' endpoint and keys.
pub fn client(settings: &S3Settings, bucket: &str) -> Result<Arc<dyn ObjectStore>, RegistryError> {
    let mut b = AmazonS3Builder::new()
        .with_bucket_name(bucket)
        .with_region(&settings.region)
        .with_access_key_id(&settings.access_key_id)
        .with_secret_access_key(&settings.secret_access_key);
    if let Some(endpoint) = &settings.endpoint_url {
        // Path-style addressing: the bucket is not a DNS name on a private endpoint.
        b = b
            .with_endpoint(endpoint)
            .with_allow_http(true)
            .with_virtual_hosted_style_request(false);
    }
    b.build()
        .map(|c| Arc::new(c) as Arc<dyn ObjectStore>)
        .map_err(|e| RegistryError::Unavailable(format!("S3 client: {e}")))
}

/// Splits `s3://bucket/key` into the bucket and the key.
pub fn split_s3_url(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("s3://")?;
    let (bucket, key) = rest.split_once('/')?;
    (!bucket.is_empty() && !key.is_empty()).then_some((bucket, key))
}

/// Managed storage in the configured bucket.
pub struct S3FileStore {
    settings: S3Settings,
    client: Arc<dyn ObjectStore>,
}

impl S3FileStore {
    /// Copies the object to `dest`. With `max_bytes`, stops at that size, removes the partial file and
    /// answers `TooLarge`; the object's own length is checked first so an oversized object is not read.
    async fn fetch_limited(
        &self,
        location: &str,
        dest: &Path,
        max_bytes: Option<u64>,
    ) -> Result<(), RegistryError> {
        use futures::StreamExt;
        use tokio::io::AsyncWriteExt;
        let (bucket, key) = split_s3_url(location)
            .ok_or_else(|| RegistryError::Store(format!("not an s3 location: {location}")))?;
        let client = if bucket == self.settings.bucket {
            self.client.clone()
        } else {
            client(&self.settings, bucket)?
        };
        let got = client
            .get(&ObjectPath::from(key))
            .await
            .map_err(|e| match e {
                // A missing object is not a store failure: callers can tell "no such file" apart.
                object_store::Error::NotFound { .. } => {
                    RegistryError::NotFound(format!("no object at {location}"))
                }
                e => RegistryError::Unavailable(format!("reading {location}: {e}")),
            })?;
        let too_large = || {
            RegistryError::TooLarge(format!(
                "{location} is larger than {} bytes",
                max_bytes.unwrap_or(0)
            ))
        };
        if max_bytes.is_some_and(|max| got.meta.size > max) {
            return Err(too_large());
        }
        let mut stream = got.into_stream();
        let mut written: u64 = 0;
        let mut out = tokio::fs::File::create(dest)
            .await
            .map_err(|e| RegistryError::Store(format!("creating {}: {e}", dest.display())))?;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk
                .map_err(|e| RegistryError::Unavailable(format!("reading {location}: {e}")))?;
            written += chunk.len() as u64;
            if max_bytes.is_some_and(|max| written > max) {
                drop(out);
                let _ = tokio::fs::remove_file(dest).await;
                return Err(too_large());
            }
            out.write_all(&chunk)
                .await
                .map_err(|e| RegistryError::Store(format!("writing {}: {e}", dest.display())))?;
        }
        out.flush()
            .await
            .map_err(|e| RegistryError::Store(format!("writing {}: {e}", dest.display())))?;
        Ok(())
    }

    pub fn new(settings: S3Settings) -> Result<Self, RegistryError> {
        let client = client(&settings, &settings.bucket)?;
        Ok(Self { settings, client })
    }

    pub fn settings(&self) -> &S3Settings {
        &self.settings
    }

    pub fn bucket(&self) -> &str {
        &self.settings.bucket
    }

    /// The `s3://` location of a key in this store's bucket.
    pub fn location_of(&self, key: &str) -> String {
        format!("s3://{}/{key}", self.settings.bucket)
    }

    /// The client for `bucket`: the managed one, or a new one with the same settings.
    fn client_for(&self, bucket: &str) -> Result<Arc<dyn ObjectStore>, RegistryError> {
        if bucket == self.settings.bucket {
            Ok(self.client.clone())
        } else {
            client(&self.settings, bucket)
        }
    }

    /// Keys under `prefix` in the bucket, for tests and operations.
    pub async fn list_keys(&self, prefix: &str) -> Result<Vec<String>, String> {
        let prefix = ObjectPath::from(prefix);
        let mut stream = self.client.list(Some(&prefix));
        let mut keys = Vec::new();
        while let Some(meta) = stream.next().await {
            let meta = meta.map_err(|e| format!("list failed: {e}"))?;
            keys.push(meta.location.to_string());
        }
        Ok(keys)
    }

    /// Writes an object under any key (tests only; registrations write under managed prefixes).
    pub async fn put_test_object(&self, key: &str, path: &Path) -> Result<(), String> {
        self.put(key, path)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Deletes a location in the managed bucket; any other bucket is refused.
    async fn delete_managed(&self, location: &str) -> Result<(), String> {
        let (bucket, _) =
            split_s3_url(location).ok_or_else(|| format!("not an s3 location: {location}"))?;
        if bucket != self.settings.bucket {
            return Err(format!("{location} is outside the managed bucket"));
        }
        self.remove_location(location)
            .await
            .map_err(|e| e.to_string())
    }
}

#[async_trait::async_trait]
impl FileStore for S3FileStore {
    async fn remove(&self, dataset: &Dataset) -> Result<(), String> {
        self.delete_managed(&dataset.location).await?;
        if let Some(tiles) = &dataset.tiles_path {
            self.delete_managed(tiles).await?;
        }
        // A boundary's zone polygons sit next to its tiles; a boundary registered before that
        // file existed has none, and removing a missing object is not an error.
        if dataset.kind == Kind::Boundary
            && let Some(zones) = crate::boundary_register::zones_location(&dataset.location)
        {
            self.delete_managed(&zones).await?;
        }
        Ok(())
    }

    /// Streams the file in parts, so a large upload is never held in memory.
    async fn put(&self, key: &str, path: &Path) -> Result<String, RegistryError> {
        let mut file = tokio::fs::File::open(path)
            .await
            .map_err(|e| RegistryError::Store(format!("reading {}: {e}", path.display())))?;
        let len = file
            .metadata()
            .await
            .map_err(|e| RegistryError::Store(format!("reading {}: {e}", path.display())))?
            .len();
        let object = ObjectPath::from(key);
        if len == 0 {
            // A multipart upload needs at least one part; write empty objects directly.
            self.client
                .put(&object, PutPayload::default())
                .await
                .map_err(|e| RegistryError::Store(format!("uploading {key}: {e}")))?;
        } else {
            let mut writer = BufWriter::new(self.client.clone(), object);
            let copied = tokio::io::copy(&mut file, &mut writer).await;
            if let Err(e) = copied {
                let _ = writer.abort().await;
                return Err(RegistryError::Store(format!("uploading {key}: {e}")));
            }
            writer
                .shutdown()
                .await
                .map_err(|e| RegistryError::Store(format!("uploading {key}: {e}")))?;
        }
        Ok(self.location_of(key))
    }

    async fn fetch(&self, location: &str, dest: &Path) -> Result<(), RegistryError> {
        self.fetch_limited(location, dest, None).await
    }

    async fn fetch_capped(
        &self,
        location: &str,
        dest: &Path,
        max_bytes: u64,
    ) -> Result<(), RegistryError> {
        self.fetch_limited(location, dest, Some(max_bytes)).await
    }

    async fn remove_location(&self, location: &str) -> Result<(), RegistryError> {
        let (bucket, key) = split_s3_url(location)
            .ok_or_else(|| RegistryError::Store(format!("not an s3 location: {location}")))?;
        let client = self.client_for(bucket)?;
        match client.delete(&ObjectPath::from(key)).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(e) => Err(RegistryError::Store(format!("deleting {location}: {e}"))),
        }
    }

    async fn put_file(&self, key: &str, path: &Path) -> Result<String, String> {
        if !key.starts_with(MANAGED_PREFIX) {
            return Err(format!("managed keys start with {MANAGED_PREFIX}"));
        }
        self.put(key, path).await.map_err(|e| e.to_string())
    }

    async fn remove_locations(&self, locations: &[String]) -> Result<(), String> {
        for location in locations {
            self.delete_managed(location).await?;
        }
        Ok(())
    }

    async fn get_to_file(
        &self,
        location: &str,
        path: &Path,
        max_bytes: u64,
    ) -> Result<u64, GetError> {
        // Any bucket: the caller has already checked `location` against its allowlist.
        let (bucket, key) = split_s3_url(location)
            .ok_or_else(|| GetError::Failed(format!("not an s3 location: {location}")))?;
        let client = self
            .client_for(bucket)
            .map_err(|e| GetError::Failed(e.to_string()))?;
        let mut stream = client
            .get(&ObjectPath::from(key))
            .await
            .map_err(|e| GetError::Failed(format!("cannot read {location}: {e}")))?
            .into_stream();
        let mut file = tokio::fs::File::create(path)
            .await
            .map_err(|e| GetError::Failed(format!("cannot write temp file: {e}")))?;
        let mut total: u64 = 0;
        while let Some(chunk) = stream.next().await {
            let chunk =
                chunk.map_err(|e| GetError::Failed(format!("read of {location} failed: {e}")))?;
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
