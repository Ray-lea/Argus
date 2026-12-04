//! Signed update transport: the manifest, the download and the check of its
//! signatures. Application lifecycle and installation stay in updater.rs.
use crate::update_signature::{Signatures, TrustedKeys, verify_update};
use argus_update_signature::{Arch, Artifact};
use futures_util::StreamExt;
use serde_json::Value;
use std::{fmt, time::Duration};
use url::Url;

#[derive(Debug)]
pub enum Error {
    Minisign,
    MissingSignedVersion,
    ReleaseNotFound,
    Reqwest(reqwest::Error),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reqwest(error) => write!(f, "{error}"),
            Self::ReleaseNotFound => f.write_str(&argus_core::tr!("updater.notFound")),
            _ => f.write_str(&argus_core::tr!("updater.signatureFailed")),
        }
    }
}
impl std::error::Error for Error {}
impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Self::Reqwest(error)
    }
}

#[derive(Clone)]
pub struct Update {
    pub version: String,
    pub date: Option<time::OffsetDateTime>,
    pub signature: String,
    /// The ML-DSA signature, from releases signed with one.
    pub pq_signature: Option<String>,
    pub download_url: Url,
    pub raw_json: Value,
    pub timeout: Option<Duration>,
    keys: TrustedKeys,
}

/// A manifest's entry for one platform: the installer's address and signatures.
pub(crate) struct PlatformEntry {
    pub(crate) signature: String,
    pub(crate) pq_signature: Option<String>,
    pub(crate) url: Url,
}

impl PlatformEntry {
    pub(crate) fn read(platform: &Value) -> Result<Self, Error> {
        let signature = platform["signature"]
            .as_str()
            .ok_or(Error::MissingSignedVersion)?
            .to_owned();
        let url = Url::parse(platform["url"].as_str().ok_or(Error::ReleaseNotFound)?)
            .map_err(|_| Error::ReleaseNotFound)?;
        if url.scheme() != "https" {
            return Err(Error::ReleaseNotFound);
        }
        Ok(Self {
            signature,
            pq_signature: platform["pqSignature"].as_str().map(str::to_owned),
            url,
        })
    }
}
fn client(timeout: Duration) -> Result<reqwest::Client, Error> {
    // Feeds and installers are https; a redirect must not drop to plain http.
    Ok(reqwest::Client::builder()
        .https_only(true)
        .timeout(timeout)
        .user_agent(concat!("Argus/", env!("CARGO_PKG_VERSION")))
        .build()?)
}
pub async fn check(
    endpoint: Url,
    keys: &TrustedKeys,
    timeout: Duration,
) -> Result<Option<Update>, Error> {
    let response = client(timeout)?.get(endpoint).send().await?;
    if response.status() == reqwest::StatusCode::NO_CONTENT {
        return Ok(None);
    }
    let response = response.error_for_status()?;
    if response
        .content_length()
        .is_some_and(|n| n > 2 * 1024 * 1024)
    {
        return Err(Error::ReleaseNotFound);
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if bytes.len() + chunk.len() > 2 * 1024 * 1024 {
            return Err(Error::ReleaseNotFound);
        }
        bytes.extend_from_slice(&chunk);
    }
    let raw: Value = serde_json::from_slice(&bytes).map_err(|_| Error::ReleaseNotFound)?;
    parse_release(raw, keys)
}
fn parse_release(raw: Value, keys: &TrustedKeys) -> Result<Option<Update>, Error> {
    let version = raw["version"]
        .as_str()
        .ok_or(Error::ReleaseNotFound)?
        .trim_start_matches('v')
        .to_owned();
    let remote = semver::Version::parse(&version).map_err(|_| Error::ReleaseNotFound)?;
    if remote <= semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("package version") {
        return Ok(None);
    }
    let platforms = raw.get("platforms").ok_or(Error::ReleaseNotFound)?;
    let platform = crate::platform::update_targets()
        .iter()
        .find_map(|target| platforms.get(target))
        .ok_or(Error::ReleaseNotFound)?;
    let entry = PlatformEntry::read(platform)?;
    let date = raw["pub_date"].as_str().and_then(|s| {
        time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()
    });
    Ok(Some(Update {
        version,
        date,
        signature: entry.signature,
        pq_signature: entry.pq_signature,
        download_url: entry.url,
        raw_json: raw,
        timeout: None,
        keys: keys.clone(),
    }))
}
impl Update {
    pub async fn download(
        &self,
        mut progress: impl FnMut(usize, Option<u64>),
        finished: impl FnOnce(),
    ) -> Result<Vec<u8>, Error> {
        let response = client(self.timeout.unwrap_or(Duration::from_secs(300)))?
            .get(self.download_url.clone())
            .send()
            .await?
            .error_for_status()?;
        let total = response.content_length();
        let mut stream = response.bytes_stream();
        let mut bytes = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            bytes.extend_from_slice(&chunk);
            progress(chunk.len(), total);
        }
        let signatures = Signatures {
            minisign: &self.signature,
            pq: self.pq_signature.as_deref(),
        };
        let artifact = Artifact::Installer(Arch::current());
        verify_update(&bytes, signatures, &self.keys, artifact, &self.version)
            .map_err(|_| Error::Minisign)?;
        finished();
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_manifest_without_a_signed_artifact_cannot_be_offered() {
        // This machine's own platform: on ARM64 an x86_64 entry is no release at all.
        let [platform, _] = crate::platform::update_targets();
        assert!(matches!(
            parse_release(
                serde_json::json!({"version":"999.0.0","platforms":{platform:{"url":"https://example.invalid/update.exe"}}}),
                &TrustedKeys::default()
            ),
            Err(Error::MissingSignedVersion)
        ));
    }
    #[test]
    fn the_post_quantum_signature_comes_with_the_platform_entry() {
        let [platform, _] = crate::platform::update_targets();
        let entry = |extra: Value| {
            let mut fields = serde_json::json!({
                "url": "https://example.invalid/update.exe",
                "signature": "signature",
            });
            fields
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            parse_release(
                serde_json::json!({ "version": "999.0.0", "platforms": { &platform: fields } }),
                &TrustedKeys::default(),
            )
            .unwrap()
            .unwrap()
        };
        let signed = entry(serde_json::json!({ "pqSignature": "pq" }));
        assert_eq!(signed.signature, "signature");
        assert_eq!(signed.pq_signature.as_deref(), Some("pq"));
        // Manifests of releases before it have none.
        assert_eq!(entry(serde_json::json!({})).pq_signature, None);
    }
    #[test]
    fn unsafe_download_schemes_are_rejected() {
        let [platform, _] = crate::platform::update_targets();
        for scheme in ["http", "file", "javascript"] {
            assert!(
                parse_release(
                    serde_json::json!({
                        "version": "999.0.0",
                        "platforms": {
                            &platform: {
                                "url": format!("{scheme}://example.invalid/update"),
                                "signature": "signature"
                            }
                        }
                    }),
                    &TrustedKeys::default()
                )
                .is_err()
            );
        }
    }
}
