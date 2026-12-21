// Checks GitHub for a newer iDeviceX release. Runs only when the user selects the version number;
// it sends one request to api.github.com and nothing is downloaded or installed.

use serde::Serialize;
use std::time::Duration;

pub const REPOSITORY: &str = "TariqMK/iDeviceX";
pub const LATEST_URL: &str = "https://api.github.com/repos/TariqMK/iDeviceX/releases/latest";
pub const RELEASES_PAGE: &str = "https://github.com/TariqMK/iDeviceX/releases";
const TIMEOUT: Duration = Duration::from_secs(10);
const CERTIFICATE_MESSAGE: &str = "Can't check GitHub's security certificate. Check the computer's date and time, and any antivirus or VPN that inspects web traffic.";

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Case {
    Newer,
    UpToDate,
    DevBuild,
    BranchBuild,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub url: String,
    pub notes: String,
    pub case: Case,
    pub headline: String,
    pub detail: String,
}

/// "v1.2.3" or "1.2.3" as numbers. Anything else, such as "0.0.0-dev" or a branch build, is None.
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let t = text.trim();
    let t = t.strip_prefix('v').unwrap_or(t);
    let mut parts = t.split('.');
    let mut next = || -> Option<u64> {
        let p = parts.next()?;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        p.parse().ok()
    };
    let v = (next()?, next()?, next()?);
    if parts.next().is_some() {
        return None;
    }
    Some(v)
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    matches!((parse_version(latest), parse_version(current)), (Some(l), Some(c)) if l > c)
}

/// A branch build's version: "X.Y.Z-label.N".
fn is_branch_build(v: &str) -> bool {
    let v = v.trim().strip_prefix('v').unwrap_or(v.trim());
    let Some((base, rest)) = v.split_once('-') else {
        return false;
    };
    let Some((label, n)) = rest.rsplit_once('.') else {
        return false;
    };
    parse_version(base).is_some()
        && !label.is_empty()
        && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !n.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
}

fn tagged(v: &str) -> String {
    if v.starts_with('v') { v.to_string() } else { format!("v{v}") }
}

/// Builds the result from GitHub's answer. `current` is the running version without "v".
pub fn parse_release(data: &serde_json::Value, current: &str) -> Result<UpdateInfo, String> {
    let unreadable = || "GitHub sent an answer iDeviceX can't read. Try again later.".to_string();
    let obj = data.as_object().ok_or_else(unreadable)?;
    let latest = obj
        .get("tag_name")
        .and_then(|t| t.as_str())
        .filter(|t| parse_version(t).is_some())
        .ok_or_else(unreadable)?
        .trim()
        .to_string();
    let url = obj
        .get("html_url")
        .and_then(|u| u.as_str())
        .filter(|u| u.starts_with("https://"))
        .unwrap_or(RELEASES_PAGE)
        .to_string();
    let notes = obj.get("body").and_then(|b| b.as_str()).unwrap_or("").trim().to_string();
    let case = if is_branch_build(current) {
        Case::BranchBuild
    } else if parse_version(current).is_none() {
        Case::DevBuild
    } else if is_newer(&latest, current) {
        Case::Newer
    } else {
        Case::UpToDate
    };
    let (headline, detail) = summary(&case, &tagged(current), &tagged(&latest));
    Ok(UpdateInfo {
        current: current.to_string(),
        latest,
        url,
        notes,
        case,
        headline,
        detail,
    })
}

/// The dialog's headline and detail text.
pub fn summary(case: &Case, current: &str, latest: &str) -> (String, String) {
    match case {
        Case::Newer => (
            format!("iDeviceX {latest} is available."),
            format!("You have {current}. Open the release page to download the new version."),
        ),
        Case::UpToDate => ("iDeviceX is up to date.".into(), format!("{current} is the latest release.")),
        Case::DevBuild => (
            "This is a development build.".into(),
            format!("You are running {current}. The latest release is {latest}."),
        ),
        Case::BranchBuild => (
            "This is a test build.".into(),
            format!("You are running {current}. The latest release is {latest}."),
        ),
    }
}

/// The message for a failed request, from its HTTP status (None when GitHub couldn't be reached).
pub fn error_message(status: Option<u16>, reason: &str) -> String {
    match status {
        Some(404) => "No iDeviceX releases are published yet.".into(),
        Some(403) | Some(429) => "GitHub limits how often it can be checked. Try again in an hour.".into(),
        Some(code) => format!("GitHub answered with error {code}. Try again later."),
        None => format!("Can't reach GitHub: {reason}. Check the internet connection."),
    }
}

/// Asks GitHub for the latest release. Certificates are checked by the operating system.
pub async fn check(current: &str) -> Result<UpdateInfo, String> {
    fetch(LATEST_URL, current).await
}

async fn fetch(url: &str, current: &str) -> Result<UpdateInfo, String> {
    // reqwest is built without its own crypto library; use ring, which the app already has.
    // rustls marks ring as lacking post-quantum key exchange; classic TLS is fine for this one request.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .user_agent(format!("iDeviceX/{current}"))
        .build()
        .map_err(|e| error_message(None, &e.to_string()))?;
    let resp = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| request_error(&e))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(error_message(Some(status.as_u16()), ""));
    }
    let body = resp.bytes().await.map_err(|e| request_error(&e))?;
    let data: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| "GitHub sent an answer iDeviceX can't read. Try again later.".to_string())?;
    parse_release(&data, current)
}

/// The message for a request that got no answer. A refused certificate gets its own, because the
/// internet connection isn't the problem.
fn request_error(e: &reqwest::Error) -> String {
    if is_certificate_error(e) {
        return CERTIFICATE_MESSAGE.into();
    }
    error_message(None, &reason(e))
}

/// Whether the system refused the site's certificate, looking through every cause of the error.
fn is_certificate_error(e: &(dyn std::error::Error + 'static)) -> bool {
    let mut cause = Some(e);
    while let Some(err) = cause {
        if matches!(err.downcast_ref::<rustls::Error>(), Some(rustls::Error::InvalidCertificate(_))) {
            return true;
        }
        // An io::Error's source() skips the error it wraps, so ask for that one directly.
        cause = match err.downcast_ref::<std::io::Error>().and_then(|io| io.get_ref()) {
            Some(inner) => Some(inner),
            None => err.source(),
        };
    }
    false
}

/// The deepest cause of a request error, which is the useful part ("dns error", "timed out").
fn reason(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        return "the request timed out".into();
    }
    let mut src: &dyn std::error::Error = e;
    while let Some(next) = src.source() {
        src = next;
    }
    src.to_string()
}

/// The page that opens the bug form with the version and OS filled in.
pub fn report_url(version: &str, os: &str) -> String {
    let enc = |s: &str| -> String {
        s.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
                _ => format!("%{b:02X}"),
            })
            .collect()
    };
    format!(
        "https://github.com/{REPOSITORY}/issues/new?template=bug.yml&version={}&os={}",
        enc(version),
        enc(os)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_and_compares_versions() {
        assert_eq!(parse_version("v2.4.0"), Some((2, 4, 0)));
        assert_eq!(parse_version(" 1.0.10 "), Some((1, 0, 10)));
        assert_eq!(parse_version("0.0.0-dev"), None);
        assert_eq!(parse_version("v1.5.0-new-sync.1"), None);
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert!(is_newer("v0.10.0", "0.9.0"));
        assert!(!is_newer("v0.9.0", "0.10.0"));
        assert!(!is_newer("v1.0.0", "1.0.0"));
        assert!(!is_newer("v1.0.0", "0.0.0-dev"));
    }

    fn release(tag: &str) -> serde_json::Value {
        json!({"tag_name": tag, "html_url": "https://github.com/TariqMK/iDeviceX/releases/tag/v2.5.0", "body": " Notes \n"})
    }

    #[test]
    fn works_out_each_case() {
        let i = parse_release(&release("v2.5.0"), "2.4.0").unwrap();
        assert_eq!(i.case, Case::Newer);
        assert_eq!(i.headline, "iDeviceX v2.5.0 is available.");
        assert_eq!(i.detail, "You have v2.4.0. Open the release page to download the new version.");
        assert_eq!(i.notes, "Notes");
        assert_eq!(parse_release(&release("v2.4.0"), "2.4.0").unwrap().case, Case::UpToDate);
        assert_eq!(parse_release(&release("v2.3.0"), "2.4.0").unwrap().case, Case::UpToDate);
        let dev = parse_release(&release("v2.5.0"), "0.0.0-dev").unwrap();
        assert_eq!(dev.case, Case::DevBuild);
        assert_eq!(dev.detail, "You are running v0.0.0-dev. The latest release is v2.5.0.");
        let branch = parse_release(&release("v2.4.0"), "2.5.0-new-sync.1").unwrap();
        assert_eq!(branch.case, Case::BranchBuild);
        assert_eq!(branch.headline, "This is a test build.");
    }

    #[test]
    fn only_opens_https_release_pages() {
        let mut r = release("v2.5.0");
        r["html_url"] = json!("http://example.com/x");
        assert_eq!(parse_release(&r, "2.4.0").unwrap().url, RELEASES_PAGE);
        r.as_object_mut().unwrap().remove("html_url");
        r.as_object_mut().unwrap().remove("body");
        let i = parse_release(&r, "2.4.0").unwrap();
        assert_eq!(i.url, RELEASES_PAGE);
        assert_eq!(i.notes, "");
    }

    #[test]
    fn rejects_unreadable_answers() {
        let msg = "GitHub sent an answer iDeviceX can't read. Try again later.";
        assert_eq!(parse_release(&json!([]), "1.0.0").unwrap_err(), msg);
        assert_eq!(parse_release(&json!({"tag_name": "nightly"}), "1.0.0").unwrap_err(), msg);
        assert_eq!(parse_release(&json!({"tag_name": 5}), "1.0.0").unwrap_err(), msg);
    }

    #[test]
    fn error_messages() {
        assert_eq!(error_message(Some(404), ""), "No iDeviceX releases are published yet.");
        assert_eq!(error_message(Some(403), ""), "GitHub limits how often it can be checked. Try again in an hour.");
        assert_eq!(error_message(Some(429), ""), "GitHub limits how often it can be checked. Try again in an hour.");
        assert_eq!(error_message(Some(500), ""), "GitHub answered with error 500. Try again later.");
        assert_eq!(
            error_message(None, "dns error"),
            "Can't reach GitHub: dns error. Check the internet connection."
        );
    }

    /// A certificate nobody trusts must be refused by the system's check, and the message must
    /// blame the certificate, not the internet connection.
    #[tokio::test]
    async fn untrusted_certificate_is_refused_with_its_own_message() {
        let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
        let key = rustls::pki_types::PrivateKeyDer::try_from(cert.signing_key.serialize_der()).unwrap();
        #[allow(deprecated)] // See fetch().
        let config = rustls::ServerConfig::builder_with_provider(rustls::crypto::ring::default_provider().into())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.cert.der().clone()], key)
            .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://localhost:{}/", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut tls = rustls::ServerConnection::new(config.into()).unwrap();
            // Fails when the app refuses the certificate, which is what the test wants.
            let _ = tls.complete_io(&mut socket);
        });
        assert_eq!(
            fetch(&url, "1.0.0").await.unwrap_err(),
            "Can't check GitHub's security certificate. Check the computer's date and time, and any antivirus or VPN that inspects web traffic."
        );
    }

    /// Other connection failures still point at the internet connection.
    #[tokio::test]
    async fn refused_connection_blames_the_connection() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let msg = fetch(&format!("https://127.0.0.1:{port}/"), "1.0.0").await.unwrap_err();
        assert!(msg.starts_with("Can't reach GitHub: "), "{msg}");
        assert!(msg.ends_with("Check the internet connection."), "{msg}");
    }

    /// Reaches the real GitHub API, so it needs the internet: cargo test -- --ignored live
    #[tokio::test]
    #[ignore]
    async fn live_check_reaches_github() {
        match check("0.0.0-dev").await {
            Ok(i) => assert_eq!(i.case, Case::DevBuild),
            Err(e) => assert!(!e.starts_with("Can't reach"), "{e}"),
        }
    }

    #[test]
    fn builds_the_report_url() {
        assert_eq!(
            report_url("0.0.0-dev", "macOS 26.1"),
            "https://github.com/TariqMK/iDeviceX/issues/new?template=bug.yml&version=0.0.0-dev&os=macOS%2026.1"
        );
        assert!(report_url("1.2.0", "Windows 11 (10.0.26100)").ends_with("os=Windows%2011%20%2810.0.26100%29"));
    }
}
