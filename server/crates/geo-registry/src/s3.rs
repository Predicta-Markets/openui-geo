//! S3 access for managed files and host-supplied `s3://` sources, through `object_store`.
//!
//! One client per bucket, built from the same settings as the managed bucket. The endpoint is
//! operator configuration (`GEO_S3_ENDPOINT_URL`); it is never resolved from a request.

use std::path::Path;
use std::sync::Arc;

use object_store::aws::AmazonS3Builder;
use object_store::path::Path as ObjectPath;
use object_store::{ObjectStore, PutPayload};

use crate::{Dataset, FileStore, RegistryError};

/// Connection settings for S3 storage. All four keys must be set for managed storage.
#[derive(Clone)]
pub struct S3Settings {
    pub endpoint_url: Option<String>,
    /// The managed bucket: boundary tiles are written under `boundaries/`.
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

/// Managed storage in the configured bucket. `remove` deletes the object a dataset names.
pub struct S3FileStore {
    settings: S3Settings,
    client: Arc<dyn ObjectStore>,
}

impl S3FileStore {
    pub fn new(settings: S3Settings) -> Result<Self, RegistryError> {
        let client = client(&settings, &settings.bucket)?;
        Ok(Self { settings, client })
    }

    pub fn settings(&self) -> &S3Settings {
        &self.settings
    }
}

/// Splits `s3://bucket/key` into the bucket and the key.
pub fn split_s3_url(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("s3://")?;
    let (bucket, key) = rest.split_once('/')?;
    (!bucket.is_empty() && !key.is_empty()).then_some((bucket, key))
}

#[async_trait::async_trait]
impl FileStore for S3FileStore {
    async fn remove(&self, dataset: &Dataset) -> Result<(), String> {
        self.remove_location(&dataset.location)
            .await
            .map_err(|e| e.to_string())
    }

    async fn put(&self, key: &str, path: &Path) -> Result<String, RegistryError> {
        let bytes = tokio::fs::read(path)
            .await
            .map_err(|e| RegistryError::Store(format!("reading {}: {e}", path.display())))?;
        self.client
            .put(&ObjectPath::from(key), PutPayload::from(bytes))
            .await
            .map_err(|e| RegistryError::Store(format!("uploading {key}: {e}")))?;
        Ok(format!("s3://{}/{key}", self.settings.bucket))
    }

    async fn fetch(&self, location: &str, dest: &Path) -> Result<(), RegistryError> {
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
            .map_err(|e| RegistryError::Unavailable(format!("reading {location}: {e}")))?;
        let mut stream = got.into_stream();
        let mut out = tokio::fs::File::create(dest)
            .await
            .map_err(|e| RegistryError::Store(format!("creating {}: {e}", dest.display())))?;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk
                .map_err(|e| RegistryError::Unavailable(format!("reading {location}: {e}")))?;
            out.write_all(&chunk)
                .await
                .map_err(|e| RegistryError::Store(format!("writing {}: {e}", dest.display())))?;
        }
        out.flush()
            .await
            .map_err(|e| RegistryError::Store(format!("writing {}: {e}", dest.display())))?;
        Ok(())
    }

    async fn remove_location(&self, location: &str) -> Result<(), RegistryError> {
        let (bucket, key) = split_s3_url(location)
            .ok_or_else(|| RegistryError::Store(format!("not an s3 location: {location}")))?;
        let client = if bucket == self.settings.bucket {
            self.client.clone()
        } else {
            client(&self.settings, bucket)?
        };
        match client.delete(&ObjectPath::from(key)).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(e) => Err(RegistryError::Store(format!("deleting {location}: {e}"))),
        }
    }
}
