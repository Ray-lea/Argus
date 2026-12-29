//! Signed update transport: the manifest, the download and the check of its
//! signatures. Application lifecycle and installation stay in updater.rs.
use crate::update_signature::{Signatures, TrustedKeys, verify_update};
use argus_update_signature::{Arch, Artifact};
use futures_util::{Stream, StreamExt};
use serde_json::Value;
use std::{fmt, time::Duration};
use url::Url;

mod partial;
#[cfg(test)]
mod resume_tests;
pub(crate) use partial::Partial;

#[derive(Clone, Copy)]
pub(crate) struct Policy {
    pub(crate) mirror_only: bool,
    pub(crate) automatic: bool,
}

// Both x64 and ARM64 release installers fit comfortably below 512 MiB.
const MAX_INSTALLER_BYTES: usize = 512 * 1024 * 1024;

#[derive(Debug)]
pub enum Error {
    Minisign,
    MissingSignedVersion,
    ReleaseNotFound,
    /// A prerelease in the manifest of a channel without them: the source
    /// sent the beta channel's.
    Prerelease,
    Reqwest(reqwest::Error),
    Interrupted,
    MirrorRedirect,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reqwest(error) => write!(f, "{error}"),
            Self::Interrupted => f.write_str(&argus_core::tr!("updater.interrupted")),
            Self::MirrorRedirect => {
                f.write_str(&argus_core::tr!("settings.update.route.mirrorOnly"))
            }
            Self::ReleaseNotFound | Self::Prerelease => {
                f.write_str(&argus_core::tr!("updater.notFound"))
            }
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
fn client(timeout: Duration, policy: Policy) -> Result<reqwest::Client, Error> {
    // Feeds and installers are https; a redirect must not drop to plain http.
    configured(reqwest::Client::builder().https_only(true), timeout, policy)
}

fn configured(
    mut builder: reqwest::ClientBuilder,
    timeout: Duration,
    policy: Policy,
) -> Result<reqwest::Client, Error> {
    if policy.mirror_only {
        // A mirror may redirect to GitHub when its daily allowance runs out.
        // Stop before a request (including a conditional one) leaves the mirror.
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    Ok(builder
        .connect_timeout(Duration::from_secs(if policy.automatic { 5 } else { 15 }))
        .read_timeout(Duration::from_secs(if policy.automatic { 10 } else { 30 }))
        .timeout(timeout)
        .user_agent(concat!("Argus/", env!("CARGO_PKG_VERSION")))
        .build()?)
}
/// The most of a manifest that is read; installed copies stop there too.
const MAX_MANIFEST_BYTES: usize = 2 * 1024 * 1024;

/// Whether the source answered that it has no such file (HTTP 404), as for
/// the split manifest of a release before it.
pub fn not_found(error: &Error) -> bool {
    matches!(error, Error::Reqwest(e) if e.status() == Some(reqwest::StatusCode::NOT_FOUND))
}

/// The body at `url`, up to `limit` bytes; `None` for an empty answer (204).
pub async fn fetch(
    url: Url,
    timeout: Duration,
    limit: usize,
    policy: Policy,
) -> Result<Option<Vec<u8>>, Error> {
    let response = client(timeout, policy)?.get(url).send().await?;
    if response.status().is_redirection() && policy.mirror_only {
        return Err(Error::MirrorRedirect);
    }
    if response.status() == reqwest::StatusCode::NO_CONTENT {
        return Ok(None);
    }
    let response = response.error_for_status()?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(Error::ReleaseNotFound);
    }
    let total = response.content_length();
    read_installer(total, response.bytes_stream(), limit, |_, _| {})
        .await
        .map(Some)
}

/// The release `endpoint`'s manifest offers, if newer than this copy.
/// `prereleases`: whether the channel takes them (beta).
pub async fn check(
    endpoint: Url,
    keys: &TrustedKeys,
    timeout: Duration,
    prereleases: bool,
    policy: Policy,
) -> Result<Option<Update>, Error> {
    let Some(bytes) = fetch(endpoint, timeout, MAX_MANIFEST_BYTES, policy).await? else {
        return Ok(None);
    };
    let raw: Value = serde_json::from_slice(&bytes).map_err(|_| Error::ReleaseNotFound)?;
    let installed = semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("package version");
    parse_release(raw, keys, &installed, prereleases)
}
fn parse_release(
    raw: Value,
    keys: &TrustedKeys,
    installed: &semver::Version,
    prereleases: bool,
) -> Result<Option<Update>, Error> {
    let version = raw["version"]
        .as_str()
        .ok_or(Error::ReleaseNotFound)?
        .trim_start_matches('v')
        .to_owned();
    let remote = semver::Version::parse(&version).map_err(|_| Error::ReleaseNotFound)?;
    // Whatever its version: a manifest sent for the wrong channel says
    // nothing about this one's releases, while nothing newer would end the
    // check here and withdraw a kept installer.
    if !prereleases && !remote.pre.is_empty() {
        return Err(Error::Prerelease);
    }
    if remote <= *installed {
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
/// Reads a body of at most `limit` bytes, refusing a larger advertised
/// length before reading and a larger body before reporting the chunk.
async fn read_installer<B: AsRef<[u8]>>(
    total: Option<u64>,
    mut stream: impl Stream<Item = Result<B, reqwest::Error>> + Unpin,
    limit: usize,
    mut progress: impl FnMut(usize, Option<u64>),
) -> Result<Vec<u8>, Error> {
    if total.is_some_and(|length| length > limit as u64) {
        return Err(Error::ReleaseNotFound);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        let chunk = chunk.as_ref();
        if chunk.len() > limit - bytes.len() {
            return Err(Error::ReleaseNotFound);
        }
        bytes
            .try_reserve(chunk.len())
            .map_err(|_| Error::ReleaseNotFound)?;
        bytes.extend_from_slice(chunk);
        progress(chunk.len(), total);
    }
    Ok(bytes)
}

impl Update {
    fn verified(&self, bytes: &[u8]) -> bool {
        let signatures = Signatures {
            minisign: &self.signature,
            pq: self.pq_signature.as_deref(),
        };
        let artifact = Artifact::Installer(Arch::current());
        verify_update(bytes, signatures, &self.keys, artifact, &self.version).is_ok()
    }

    pub(crate) async fn download(
        &self,
        part: &mut Partial,
        policy: Policy,
        progress: impl FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, Error> {
        let client = client(self.timeout.unwrap_or(Duration::from_secs(300)), policy)?;
        self.download_with(&client, part, policy, progress).await
    }

    async fn download_with(
        &self,
        client: &reqwest::Client,
        part: &mut Partial,
        policy: Policy,
        mut progress: impl FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, Error> {
        if part.complete() {
            if self.verified(&part.bytes) {
                return Ok(std::mem::take(&mut part.bytes));
            }
            part.clear();
        }
        let mut restarted = false;
        let mut retried = false;
        loop {
            let before = part.len();
            let plan = part.request(&self.download_url);
            let response = plan
                .apply(
                    client
                        .get(self.download_url.clone())
                        .header(reqwest::header::ACCEPT_ENCODING, "identity"),
                )
                .send()
                .await?;
            let status = response.status();
            if status.is_redirection() && policy.mirror_only {
                return Err(Error::MirrorRedirect);
            }
            if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && before != 0 && !restarted {
                part.clear();
                restarted = true;
                continue;
            }
            let response = response.error_for_status()?;
            let resumed = status == reqwest::StatusCode::PARTIAL_CONTENT;
            let total =
                match plan.validate(part, status, response.headers(), response.content_length()) {
                    Ok(total) => total,
                    Err(Error::Interrupted) if resumed && before != 0 && !restarted => {
                        part.clear();
                        restarted = true;
                        continue;
                    }
                    Err(e) => return Err(e),
                };
            let mut body = part.begin(plan, response.headers(), total, resumed);
            progress(part.len() as u64, total);
            let mut stream = response.bytes_stream();
            let result = loop {
                match stream.next().await {
                    Some(Ok(chunk)) => {
                        if let Err(e) = body.append(part, &chunk) {
                            break Err(e);
                        }
                        progress(part.len() as u64, total);
                    }
                    Some(Err(error)) => break Err(Error::Reqwest(error)),
                    None if body.finished(part) => break Ok(()),
                    None => break Err(Error::Interrupted),
                }
            };
            drop(body);
            if let Err(e) = result {
                // Give a broken transfer one immediate retry. Prefer another
                // source on a stall rather than spending another timeout here.
                if !retried
                    && part.len() > before
                    && !matches!(&e,Error::Reqwest(r) if r.is_timeout())
                {
                    retried = true;
                    continue;
                }
                if resumed && matches!(e, Error::Interrupted) && !restarted {
                    part.clear();
                    restarted = true;
                    continue;
                }
                return Err(e);
            }
            if self.verified(&part.bytes) {
                return Ok(std::mem::take(&mut part.bytes));
            }
            part.clear();
            // A damaged local prefix must not condemn a valid release.
            if !resumed || restarted {
                return Err(Error::Minisign);
            }
            restarted = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_installer_length_is_rejected_before_reading_the_body() {
        let mut polled = false;
        let stream = futures_util::stream::iter([Ok([1u8])]).inspect(|_| polled = true);
        let result = smol::block_on(read_installer(
            Some(MAX_INSTALLER_BYTES as u64 + 1),
            stream,
            MAX_INSTALLER_BYTES,
            |_, _| {},
        ));
        assert!(matches!(result, Err(Error::ReleaseNotFound)));
        assert!(!polled);
    }

    #[test]
    fn streamed_installer_enforces_the_limit_before_reporting_a_chunk() {
        for total in [None, Some(2)] {
            let chunks = [Ok([1, 2]), Ok([3, 4]), Ok([5, 6])];
            let mut progress = Vec::new();
            let result = smol::block_on(read_installer(
                total,
                futures_util::stream::iter(chunks),
                4,
                |size, advertised| progress.push((size, advertised)),
            ));
            assert!(matches!(result, Err(Error::ReleaseNotFound)));
            assert_eq!(progress, [(2, total), (2, total)]);
        }
        let chunks = futures_util::stream::iter([Ok([1, 2]), Ok([3, 4])]);
        let bytes = smol::block_on(read_installer(Some(4), chunks, 4, |_, _| {})).unwrap();
        assert_eq!(bytes, [1, 2, 3, 4]);
    }

    /// This copy's version, as `check` reads it.
    fn installed() -> semver::Version {
        semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap()
    }

    #[test]
    fn a_manifest_without_a_signed_artifact_cannot_be_offered() {
        // This machine's own platform: on ARM64 an x86_64 entry is no release at all.
        let [platform, _] = crate::platform::update_targets();
        assert!(matches!(
            parse_release(
                serde_json::json!({"version":"999.0.0","platforms":{platform:{"url":"https://example.invalid/update.exe"}}}),
                &TrustedKeys::default(),
                &installed(),
                false
            ),
            Err(Error::MissingSignedVersion)
        ));
    }

    /// The stable channel's manifest naming a prerelease came for the beta
    /// channel: it fails the source whether that prerelease is below, equal
    /// to or above this copy, never meaning nothing newer. Releases count by
    /// version alone, and the beta channel takes prereleases.
    #[test]
    fn a_prerelease_fails_the_stable_channel_whatever_its_version() {
        let [platform, _] = crate::platform::update_targets();
        let installed = semver::Version::parse("1.2.0-beta.2").unwrap();
        let parse = |version: &str, prereleases: bool| {
            parse_release(
                serde_json::json!({
                    "version": version,
                    "platforms": {
                        &platform: {
                            "url": "https://example.invalid/update.exe",
                            "signature": "signature"
                        }
                    }
                }),
                &TrustedKeys::default(),
                &installed,
                prereleases,
            )
        };
        let (stable, beta) = (false, true);
        for version in ["1.2.0-beta.1", "1.2.0-beta.2", "1.2.0-beta.3"] {
            assert!(
                matches!(parse(version, stable), Err(Error::Prerelease)),
                "{version}"
            );
        }
        assert!(matches!(parse("1.2.0-beta.2", beta), Ok(None)));
        let offered = parse("1.2.0-beta.3", beta).unwrap().unwrap();
        assert_eq!(offered.version, "1.2.0-beta.3");
        for prereleases in [stable, beta] {
            assert!(matches!(parse("1.1.0", prereleases), Ok(None)));
            assert_eq!(
                parse("1.2.0", prereleases).unwrap().unwrap().version,
                "1.2.0"
            );
        }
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
                &installed(),
                false,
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
                    &TrustedKeys::default(),
                    &installed(),
                    false
                )
                .is_err()
            );
        }
    }
}

#[cfg(test)]
mod fuzz {
    use super::parse_release;

    /// A manifest from GitHub, a mirror or the proxy the user typed.
    #[test]
    fn fuzz_update_manifests() {
        let keys = crate::update_signature::tests::keys(None, false);
        let entry = serde_json::json!({"signature": "c2ln", "pqSignature": "cHE=", "url": "https://example.com/a.exe"});
        let manifest = serde_json::json!({
            "version": "v99.0.0-beta.1", "pub_date": "2026-12-04T14:32:05Z",
            "platforms": {"windows-x86_64": entry, "windows-x86_64-nsis": entry, "windows-aarch64": entry},
            "argus": {"releaseNotes": "{}", "signature": "c2ln", "pqSignature": null},
            "notes": ["zh-CN", "en-US", "de-DE"],
        });
        let installed = semver::Version::parse("0.9.1").unwrap();
        argus_fuzz::Fuzz::new("host-update-manifests", [manifest.to_string()])
            .json()
            .words(&[
                "99999999999999999999",
                "1.0.0+",
                "https://",
                "file:///",
                "9999-12-31T23:59:59Z",
                "null",
            ])
            .run(|input| {
                if let Ok(raw) = serde_json::from_slice::<serde_json::Value>(input) {
                    for prereleases in [false, true] {
                        let _ = std::hint::black_box(parse_release(
                            raw.clone(),
                            &keys,
                            &installed,
                            prereleases,
                        ));
                    }
                    crate::updater::fuzz_manifest(raw);
                }
                crate::updater::fuzz_text(&String::from_utf8_lossy(input));
            });
    }
}
