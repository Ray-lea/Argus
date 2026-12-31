//! Where releases come from: GitHub, the official mirror or a GitHub proxy,
//! their addresses in each, and what a request that failed there is told as.

use std::borrow::Cow;

use crate::native_runtime::Url;
use crate::settings::{UpdateChannel, UpdateRoute};
use crate::update_signature::SIGNATURE;
use crate::update_transport::Error;
use argus_core::tr;

/// The upstream repository and its official release distribution hosts.
pub(crate) const REPO: &str = "https://github.com/Ray-lea/Argus";
const OFFICIAL_FEEDS: &str = "https://update.argustask.com";
const OFFICIAL_DOWNLOADS: &str = "https://dl.argustask.com";
/// Public GitHub proxies that served release downloads byte for byte when
/// they were picked (2026-10). They come and go; users can enter their own.
pub use argus_app::config::PROXY_PRESETS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ReleaseSource {
    GitHub,
    Official,
    Proxy(String),
}

impl ReleaseSource {
    pub(super) fn label(&self) -> String {
        match self {
            Self::GitHub => "GitHub".into(),
            Self::Official => "argustask.com".into(),
            Self::Proxy(prefix) => Url::parse(prefix)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
                .unwrap_or_else(|| "proxy".into()),
        }
    }

    /// The manifest of `channel`: the one that lists the notes by language
    /// (`split`, from 0.9.0), or the one that carries them (latest.json),
    /// which every release has.
    pub(super) fn manifest(&self, channel: UpdateChannel, split: bool) -> Result<Url, String> {
        let file = match (channel, split) {
            (UpdateChannel::Stable, false) => "latest.json",
            (UpdateChannel::Beta, false) => "beta.json",
            (UpdateChannel::Stable, true) => "latest-v2.json",
            (UpdateChannel::Beta, true) => "beta-v2.json",
        };
        match self {
            Self::Official => via(&format!("{OFFICIAL_FEEDS}/{file}"), None),
            Self::GitHub => via(&format!("{REPO}/releases/latest/download/{file}"), None),
            Self::Proxy(prefix) => via(
                &format!("{REPO}/releases/latest/download/{file}"),
                Some(prefix),
            ),
        }
    }

    pub(super) fn artifact(&self, original: &Url, version: &str) -> Result<Url, String> {
        self.artifact_for(original, version, crate::platform::INSTALLER_ARCH)
    }

    fn artifact_for(&self, original: &Url, version: &str, arch: &str) -> Result<Url, String> {
        let file = file_name_for(version, arch).ok_or_else(|| tr!("updater.invalidVersion"))?;
        let upstream = format!("{REPO}/releases/download/v{version}/{file}");
        let mirror = format!("{OFFICIAL_DOWNLOADS}/v{version}/{file}");
        let github_url = if original.as_str() == mirror {
            upstream.as_str()
        } else {
            original.as_str()
        };
        match self {
            // Direct requests go to GitHub alone: another host a manifest
            // names would learn this computer's address. A proxy's own host
            // stays the one asked.
            Self::GitHub => via(github_url, None)
                .ok()
                .filter(on_github)
                .ok_or_else(|| tr!("updater.addressInvalid")),
            Self::Proxy(prefix) => via(github_url, Some(prefix)),
            Self::Official if github_url == upstream => via(&mirror, None),
            Self::Official => Err(tr!("updater.notFound")),
        }
    }

    /// Another file of release `version` (a language's notes), by its name:
    /// on GitHub, through the proxy, or on the official mirror.
    pub(super) fn release_file(&self, version: &str, name: &str) -> Result<Url, String> {
        let plain = |text: &str| {
            !text.is_empty()
                && text
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_'))
        };
        if !plain(version) || !plain(name) {
            return Err(tr!("updater.invalidVersion"));
        }
        let upstream = format!("{REPO}/releases/download/v{version}/{name}");
        match self {
            Self::GitHub => via(&upstream, None),
            Self::Proxy(prefix) => via(&upstream, Some(prefix)),
            Self::Official => via(&format!("{OFFICIAL_DOWNLOADS}/v{version}/{name}"), None),
        }
    }
}

fn on_github(url: &Url) -> bool {
    Url::parse(REPO).is_ok_and(|repo| repo.origin() == url.origin())
}

pub(super) fn sources(route: UpdateRoute, proxy: &str) -> Vec<ReleaseSource> {
    match route {
        UpdateRoute::Direct => vec![ReleaseSource::GitHub],
        UpdateRoute::Official => vec![ReleaseSource::Official],
        UpdateRoute::Proxy => vec![ReleaseSource::Proxy(proxy.into())],
        UpdateRoute::Auto => {
            let mut all = vec![
                ReleaseSource::GitHub,
                ReleaseSource::Official,
                ReleaseSource::Proxy(proxy.into()),
            ];
            all.extend(
                PROXY_PRESETS
                    .into_iter()
                    .filter(|preset| *preset != proxy)
                    .map(|preset| ReleaseSource::Proxy(preset.into())),
            );
            all
        }
    }
}

/// `url`, through the proxy prefix `source` if there is one. A prefix that
/// makes no address was written into the settings by hand: Argus saves only
/// those `normalize_proxy` accepts.
fn via(url: &str, source: Option<&str>) -> Result<Url, String> {
    Url::parse(&format!("{}{url}", source.unwrap_or_default())).map_err(|_| match source {
        Some(_) => tr!("updater.proxyInvalid"),
        None => tr!("updater.addressInvalid"),
    })
}

/// Checks that a proxy prefix is an https URL the GitHub URL can follow.
pub fn normalize_proxy(proxy: &str) -> Result<String, String> {
    let proxy = proxy.trim();
    let url = Url::parse(proxy).map_err(|_| tr!("updater.proxyInvalid"))?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err(tr!("updater.proxyNotHttps"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(tr!("updater.proxyQuery"));
    }
    Ok(if proxy.ends_with('/') {
        proxy.to_string()
    } else {
        format!("{proxy}/")
    })
}

/// A version is only ever part of a file name; anything else stays out.
pub(super) fn file_name(version: &str) -> Option<String> {
    file_name_for(version, crate::platform::INSTALLER_ARCH)
}

fn file_name_for(version: &str, arch: &str) -> Option<String> {
    (!version.is_empty()
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')))
    .then(|| format!("Argus_{version}_{arch}-setup.exe"))
}

fn describe(e: &Error) -> String {
    match e {
        Error::Minisign | Error::MissingSignedVersion => {
            tr!("updater.signatureFailed")
        }
        Error::ReleaseNotFound | Error::Prerelease => tr!("updater.notFound"),
        Error::Reqwest(e) => RequestFailure::of(e).text(),
        Error::Interrupted => tr!("updater.interrupted"),
        Error::MirrorRedirect => tr!("settings.update.route.mirrorOnly"),
    }
}

/// What kept a request to a release source from its answer, as far as
/// reqwest tells it: said in the interface's words, never in reqwest's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RequestFailure {
    Timeout,
    /// The server's name did not resolve.
    Dns,
    /// No connection, a failed TLS handshake included: reqwest tells the
    /// two apart only through the TLS crate's own error type.
    Connect,
    /// The server answered with an error status.
    Status(u16),
    /// The answer broke off or could not be read.
    Interrupted,
    Redirects,
    Other,
}

impl RequestFailure {
    fn of(e: &reqwest::Error) -> Self {
        if e.is_timeout() {
            Self::Timeout
        } else if e.is_dns() {
            Self::Dns
        } else if e.is_connect() {
            Self::Connect
        } else if let Some(status) = e.status() {
            Self::Status(status.as_u16())
        } else if e.is_body() || e.is_decode() {
            Self::Interrupted
        } else if e.is_redirect() {
            Self::Redirects
        } else {
            Self::Other
        }
    }

    fn text(self) -> String {
        match self {
            Self::Timeout => tr!("updater.timeout"),
            Self::Dns => tr!("updater.dnsFailed"),
            Self::Connect => tr!("updater.connectFailed"),
            Self::Status(code) => tr!("updater.httpStatus", code = code),
            Self::Interrupted => tr!("updater.interrupted"),
            Self::Redirects => tr!("updater.redirects"),
            Self::Other => tr!("updater.requestFailed"),
        }
    }
}

/// What the log records about an updater error: fixed English words, never
/// the interface text from `describe` (in Chinese it classifies as nothing
/// but "operation failed").
pub(super) fn cause(e: &Error) -> Cow<'static, str> {
    match e {
        _ if signature_error(e) => SIGNATURE.into(),
        Error::ReleaseNotFound => "not found".into(),
        Error::Prerelease => "a prerelease for the stable channel".into(),
        Error::Interrupted => "incomplete update body".into(),
        Error::MirrorRedirect => "mirror redirected".into(),
        Error::Reqwest(e) => format!(
            "http_status={:?}; timeout={}; connect={}; body={}; causes={}",
            e.status().map(|s| s.as_u16()),
            e.is_timeout(),
            e.is_connect(),
            e.is_body(),
            argus_core::diagnostics::error_chain(e)
        )
        .into(),
        other => argus_core::diagnostics::failure(&other.to_string()),
    }
}

/// A source that failed: what the dialog says and what the log records.
pub(super) struct Failed {
    pub(super) shown: String,
    pub(super) logged: Cow<'static, str>,
}

impl Failed {
    pub(super) fn of(e: &Error) -> Self {
        Self {
            shown: describe(e),
            logged: cause(e),
        }
    }

    /// A source address that does not parse (a proxy written into the settings
    /// by hand), or a download address the source does not fetch.
    pub(super) fn address(shown: String) -> Self {
        Self {
            shown,
            logged: "invalid update address".into(),
        }
    }
}

/// The failures of several sources as one message.
pub(super) fn join(failures: &[String]) -> String {
    failures
        .iter()
        .cloned()
        .reduce(|first, second| tr!("app.join", first = first, second = second))
        .unwrap_or_default()
}

pub(super) fn signature_error(e: &Error) -> bool {
    matches!(e, Error::Minisign | Error::MissingSignedVersion)
}

#[cfg(test)]
pub(crate) fn fuzz_text(text: &str) {
    if let Ok(proxy) = normalize_proxy(text) {
        let _ = std::hint::black_box(via("https://github.com/a/b", Some(&proxy)));
    }
    let _ = std::hint::black_box((via(text, None), file_name(text)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_follow_the_route() {
        let proxy = "https://example.org/";
        assert_eq!(
            sources(UpdateRoute::Official, proxy),
            vec![ReleaseSource::Official]
        );
        assert!(!UpdateRoute::Official.uses_proxy());
        assert_eq!(
            sources(UpdateRoute::Direct, proxy),
            vec![ReleaseSource::GitHub]
        );
        assert_eq!(
            sources(UpdateRoute::Proxy, proxy),
            vec![ReleaseSource::Proxy(proxy.into())]
        );
        let auto = sources(UpdateRoute::Auto, PROXY_PRESETS[1]);
        assert_eq!(auto[0], ReleaseSource::GitHub);
        assert_eq!(auto[1], ReleaseSource::Official);
        assert_eq!(auto[2], ReleaseSource::Proxy(PROXY_PRESETS[1].into()));
        assert_eq!(auto.len(), 2 + PROXY_PRESETS.len());
    }

    #[test]
    fn proxies_prefix_the_github_url() {
        let url = via(
            "https://github.com/a/b/x.json",
            Some("https://gh-proxy.com/"),
        )
        .unwrap();
        assert_eq!(
            url.as_str(),
            "https://gh-proxy.com/https://github.com/a/b/x.json"
        );
        assert_eq!(
            ReleaseSource::Proxy("https://gh-proxy.com/".into()).label(),
            "gh-proxy.com"
        );
        assert_eq!(ReleaseSource::GitHub.label(), "GitHub");
    }

    /// A proxy written into the settings by hand that makes no address is
    /// told in the interface's words, not the URL parser's.
    #[test]
    fn a_proxy_that_makes_no_address_is_told_as_such() {
        crate::catalog::register();
        let source = ReleaseSource::Proxy("contoso proxy/".into());
        let error = source.manifest(UpdateChannel::Stable, true).unwrap_err();
        assert_eq!(error, tr!("updater.proxyInvalid"));
        assert_ne!(error, "updater.proxyInvalid");
        assert_eq!(source.label(), "proxy");
    }

    /// Every kind of failed request has a text of its own in the interface's
    /// words, an error status with its code, never reqwest's English.
    #[test]
    fn a_failed_request_is_told_in_the_interfaces_words() {
        crate::catalog::register();
        let kinds = [
            RequestFailure::Timeout,
            RequestFailure::Dns,
            RequestFailure::Connect,
            RequestFailure::Status(404),
            RequestFailure::Interrupted,
            RequestFailure::Redirects,
            RequestFailure::Other,
        ];
        let texts = kinds.map(RequestFailure::text);
        for (i, (kind, text)) in kinds.iter().zip(&texts).enumerate() {
            assert!(!text.starts_with("updater."), "{kind:?} has no text");
            assert!(!texts[..i].contains(text), "{kind:?} is told like another");
        }
        assert!(RequestFailure::Status(503).text().contains("503"));
        // A request that cannot be built fails at once, offline.
        let error = reqwest::Client::new()
            .get("not an address")
            .build()
            .unwrap_err();
        assert_eq!(RequestFailure::of(&error), RequestFailure::Other);
        let error = Error::Reqwest(error);
        assert_ne!(describe(&error), error.to_string());
    }

    /// An error status from the server, as a proxy that lacks a file
    /// answers, is told by its code.
    #[test]
    fn an_error_status_is_told_by_its_code() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request);
            stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let error = runtime.block_on(async {
            reqwest::Client::builder()
                .no_proxy()
                .build()
                .unwrap()
                .get(format!("http://{address}/"))
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap_err()
        });
        server.join().unwrap();
        assert_eq!(RequestFailure::of(&error), RequestFailure::Status(404));
    }

    #[test]
    fn mirrored_manifests_and_installers_fall_back_to_the_same_upstream_version() {
        let version = "1.2.3-beta.1";
        for arch in ["x64", "arm64"] {
            let upstream = Url::parse(&format!(
                "{REPO}/releases/download/v{version}/Argus_{version}_{arch}-setup.exe"
            ))
            .unwrap();
            let mirror = ReleaseSource::Official
                .artifact_for(&upstream, version, arch)
                .unwrap();
            assert_eq!(mirror.host_str(), Some("dl.argustask.com"));
            assert_eq!(
                ReleaseSource::GitHub
                    .artifact_for(&mirror, version, arch)
                    .unwrap(),
                upstream
            );
            assert_eq!(
                ReleaseSource::Proxy("https://example.org/".into())
                    .artifact_for(&mirror, version, arch)
                    .unwrap()
                    .as_str(),
                format!("https://example.org/{upstream}")
            );
            assert!(
                ReleaseSource::Official
                    .artifact_for(&upstream, "1.2.2", arch)
                    .is_err()
            );
        }
        for (channel, split, file) in [
            (UpdateChannel::Stable, false, "latest.json"),
            (UpdateChannel::Beta, false, "beta.json"),
            (UpdateChannel::Stable, true, "latest-v2.json"),
            (UpdateChannel::Beta, true, "beta-v2.json"),
        ] {
            assert_eq!(
                ReleaseSource::Official
                    .manifest(channel, split)
                    .unwrap()
                    .as_str(),
                format!("{OFFICIAL_FEEDS}/{file}")
            );
            assert_eq!(
                ReleaseSource::GitHub
                    .manifest(channel, split)
                    .unwrap()
                    .as_str(),
                format!("{REPO}/releases/latest/download/{file}")
            );
        }
    }

    /// A language's notes come from the release of their version, wherever
    /// its installer would; a name or version that is not plain makes no
    /// address.
    #[test]
    fn notes_files_are_asked_where_the_release_is() {
        let (version, name) = ("1.2.3-beta.1", "release-notes.de-DE.json");
        let upstream = format!("{REPO}/releases/download/v{version}/{name}");
        assert_eq!(
            ReleaseSource::GitHub
                .release_file(version, name)
                .unwrap()
                .as_str(),
            upstream
        );
        assert_eq!(
            ReleaseSource::Official
                .release_file(version, name)
                .unwrap()
                .as_str(),
            format!("{OFFICIAL_DOWNLOADS}/v{version}/{name}")
        );
        assert_eq!(
            ReleaseSource::Proxy("https://example.org/".into())
                .release_file(version, name)
                .unwrap()
                .as_str(),
            format!("https://example.org/{upstream}")
        );
        crate::catalog::register();
        for (version, name) in [("1.2.3/../x", name), (version, "a/b.json"), ("", name)] {
            assert!(
                ReleaseSource::GitHub.release_file(version, name).is_err(),
                "{version} {name}"
            );
        }
    }

    /// The direct route connects to GitHub alone. A manifest that names
    /// another host (one a proxy answered with, say) fails on it, before any
    /// request; proxies keep their own host.
    #[test]
    fn a_direct_download_goes_to_github_only() {
        let (version, arch) = ("1.2.3", "x64");
        let file = format!("Argus_{version}_{arch}-setup.exe");
        let upstream = Url::parse(&format!("{REPO}/releases/download/v{version}/{file}")).unwrap();
        let mirror = Url::parse(&format!("{OFFICIAL_DOWNLOADS}/v{version}/{file}")).unwrap();
        for original in [&upstream, &mirror] {
            assert_eq!(
                ReleaseSource::GitHub
                    .artifact_for(original, version, arch)
                    .unwrap(),
                upstream
            );
        }
        let foreign = [
            format!("https://downloads.example.net/v{version}/{file}"),
            format!("https://github.com.example.net/v{version}/{file}"),
            // The mirror, but not this release's entry there.
            format!("{OFFICIAL_DOWNLOADS}/v1.2.2/{file}"),
        ];
        for original in foreign.map(|url| Url::parse(&url).unwrap()) {
            assert!(
                ReleaseSource::GitHub
                    .artifact_for(&original, version, arch)
                    .is_err(),
                "{original}"
            );
            assert!(
                ReleaseSource::Official
                    .artifact_for(&original, version, arch)
                    .is_err()
            );
            let proxied = ReleaseSource::Proxy("https://example.org/".into())
                .artifact_for(&original, version, arch)
                .unwrap();
            assert_eq!(proxied.host_str(), Some("example.org"));
        }
    }

    #[test]
    fn proxy_addresses_are_checked() {
        assert_eq!(
            normalize_proxy(" https://p.example ").unwrap(),
            "https://p.example/"
        );
        assert_eq!(
            normalize_proxy("https://p.example/gh/").unwrap(),
            "https://p.example/gh/"
        );
        assert!(normalize_proxy("http://p.example/").is_err());
        assert!(normalize_proxy("https://p.example/?u=").is_err());
        assert!(normalize_proxy("p.example").is_err());
    }

    #[test]
    fn kept_installers_have_plain_names() {
        assert_eq!(
            file_name_for("0.2.0-beta.1", "x64").as_deref(),
            Some("Argus_0.2.0-beta.1_x64-setup.exe")
        );
        assert_eq!(
            file_name_for("0.2.0-beta.1", "arm64").as_deref(),
            Some("Argus_0.2.0-beta.1_arm64-setup.exe")
        );
        assert_eq!(file_name("../x"), None);
        assert_eq!(file_name("1.0\\x"), None);
        assert_eq!(file_name(""), None);
    }
}
