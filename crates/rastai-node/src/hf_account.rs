//! The Hugging Face account calls the daemon makes in-process (platform flow 1.4: the HF client lives in rastai-node,
//! and the daemon calls it because it holds the secrets): `hf_whoami` verifies a token for `hf.login`, and
//! `read_hub_license` and `probe_license_access` answer `hf.license.check`.
//!
//! How the Hub's answers map (flow 1.4, orchestrator decisions of 2026-10-14 and -15 on issue #74): 401 is
//! `RRS-N3007`; 429, 5xx or a connection that fails is `RRS-N3014` (nothing changed, try again), never `RRS-N3007`;
//! any 3xx on whoami or the metadata is `RRS-N3015`, because those are API calls the Hub answers itself. On the
//! license probe, a HEAD on one file the metadata lists (an LFS file when there is one), a redirect whose Location
//! leaves the Hub's host means access granted: the Hub redirects a file to its CDN only after its access check, and
//! that redirect is never followed. Redirects that stay on the Hub (a renamed repository, say) are followed as the
//! downloader follows them, and the answer at their end decides. A 403 is "not accepted yet", which the caller
//! answers with `accepted: false`.
//!
//! Every answer is read through the streaming client with a cap (`HUB_ANSWER_LIMIT_BYTES`): an answer past it is
//! `RRS-N3014`, so a broken or hostile endpoint can't grow the daemon's memory.
//!
//! The token goes in the Authorization header of a request to the Hub and nowhere else: no error, reason or log here
//! holds it, and `HttpRequest`'s Debug prints the header redacted.

use serde::Deserialize;
use serde_json::Value;

use rastai_transport::error::TransportError;
use rastai_transport::http_client::{EgressTag, HttpRequest, HttpTarget, next_body_chunk, open_response_stream};

use crate::downloads::{
    HF_REDIRECT_LIMIT, HubAccess, RepoListing, Route, header_value, listing_path, parse_listing, percent_encode,
    route_for_location,
};
use crate::error::NodeError;
use crate::hf_cache;

/// The egress purpose of the daemon's own Hub API requests: whoami, repository metadata and the license probe
/// (contracts 7.3 and 15.7).
pub const HF_API_EGRESS_PURPOSE: &str = "hf_api";
/// The Hub's "who am I" endpoint: the account a token belongs to.
pub const HF_WHOAMI_PATH: &str = "/api/whoami-v2";
/// The file the license probe asks for when the metadata lists none: most model repositories have one, and a gated
/// repository gates every file.
pub const HF_LICENSE_PROBE_FILE: &str = "config.json";
/// The most bytes of one Hub answer the daemon reads; whoami and a model's metadata are far smaller.
pub const HUB_ANSWER_LIMIT_BYTES: usize = 4 * 1024 * 1024;
/// The model page a license link falls back to (orchestrator decision 1 of 2026-10-14).
pub const HF_MODEL_PAGE_PREFIX: &str = "https://huggingface.co/";
/// The most bytes of a license id (several joined with ", ") a Hub answer or a `download.finished` keeps (contracts
/// 4.4 and 6.6, M2-19).
pub const LICENSE_LIMIT_BYTES: usize = 256;
/// The bidirectional overrides and isolates a license loses with the control characters: text shown never reorders
/// what follows it (contracts 4.4).
const BIDI_CONTROLS: &[(char, char)] = &[('\u{202A}', '\u{202E}'), ('\u{2066}', '\u{2069}')];
const LICENSE_SEPARATOR: &str = ", ";
const HUB_ACCOUNT_TIMEOUT_MS: u64 = 30_000;
const MAIN_BRANCH: &str = "main";
const BEARER_PREFIX: &str = "Bearer ";
const WHOAMI_REQUEST: &str = "whoami";
const HTTP_OK: u16 = 200;
const HTTP_UNAUTHORIZED: u16 = 401;
const HTTP_FORBIDDEN: u16 = 403;
const HTTP_NOT_FOUND: u16 = 404;
const HTTP_TOO_MANY_REQUESTS: u16 = 429;
const UNPARSED_ANSWER_REASON: &str = "its answer didn't parse";
const TOO_LARGE_ANSWER_REASON: &str = "its answer passed 4 MiB";
const LOCATION_HEADER: &str = "location";
/// The metadata query that lists each file with its LFS details, as the download's listing asks.
const BLOBS_QUERY: &str = "?blobs=true";
/// The longest `license_link` kept as a URL (contracts 6.6).
const LICENSE_URL_LIMIT_BYTES: usize = 2048;
const HTTPS_PREFIX: &str = "https://";
const COMMIT_HEX_DIGITS: usize = 40;
const NOT_A_COMMIT_REASON: &str = "it isn't a commit of 40 lowercase hex characters";

/// Where the Hub is and the egress tag its requests report under (required for HTTPS, RRS-N3008).
#[derive(Debug, Clone)]
pub struct HubEndpoint {
    pub hub: HttpTarget,
    pub egress: Option<EgressTag>,
}

/// What a repository's metadata says about its license. `license_link` is empty when the model card names none.
/// `probe_file` is the file the license probe asks for: an LFS file the metadata lists, else its first file, else
/// `HF_LICENSE_PROBE_FILE`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HubLicense {
    pub gated: bool,
    pub license: String,
    pub license_link: String,
    pub probe_file: String,
}

/// A Hub answer read whole, within `HUB_ANSWER_LIMIT_BYTES`.
struct HubAnswer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

#[derive(Deserialize)]
struct WhoamiJson {
    name: String,
}

#[derive(Deserialize)]
struct ModelInfoJson {
    /// `false`, or the gating mode ("auto", "manual") of a gated repository; anything but `false` is gated.
    #[serde(default)]
    gated: Value,
    #[serde(default, rename = "cardData")]
    card_data: Option<CardDataJson>,
    #[serde(default)]
    siblings: Vec<SiblingJson>,
}

#[derive(Deserialize)]
struct SiblingJson {
    rfilename: String,
    /// Present for an LFS file when the metadata is asked with `blobs=true`.
    #[serde(default)]
    lfs: Option<Value>,
}

#[derive(Deserialize)]
struct CardDataJson {
    /// A license id, or a list of them.
    #[serde(default)]
    license: Value,
    #[serde(default)]
    license_link: Option<String>,
}

/// The user name of the account `token` belongs to.
pub async fn hf_whoami(endpoint: &HubEndpoint, token: &str) -> Result<String, NodeError> {
    let request = hub_request(endpoint, "GET", HF_WHOAMI_PATH.to_string(), Some(token));
    let response = send_hub_request(request, WHOAMI_REQUEST).await?;
    if response.status != HTTP_OK {
        return Err(api_status_error(response.status, WHOAMI_REQUEST));
    }
    let account: WhoamiJson = serde_json::from_slice(&response.body).map_err(|_| unparsed_answer(WHOAMI_REQUEST))?;
    Ok(account.name)
}

/// Whether `repo_id` is gated and the license its model card names. The token, when there is one, lets a private
/// repository answer.
pub async fn read_hub_license(
    endpoint: &HubEndpoint,
    token: Option<&str>,
    repo_id: &str,
) -> Result<HubLicense, NodeError> {
    check_repo_id(repo_id)?;
    let what = format!("the metadata of {repo_id}");
    let path = format!("/api/models/{}{BLOBS_QUERY}", percent_encode(repo_id, true));
    let response = send_hub_request(hub_request(endpoint, "GET", path, token), &what).await?;
    match response.status {
        HTTP_OK => license_from_body(&response.body, &what),
        HTTP_NOT_FOUND => Err(NodeError::ModelNotFound {
            repository: repo_id.to_string(),
            file_name: String::new(),
        }),
        other => Err(api_status_error(other, &what)),
    }
}

/// True when the account of `token` may read the repository's files: `probe_file` answered, or redirected off the
/// Hub to its CDN. False on 403: the license isn't accepted yet, or the owner hasn't approved the request. Redirects
/// that stay on the Hub (a path, or the Hub's own address, as a renamed repository answers) are followed the way the
/// downloader follows them (`route_for_location`), up to `HF_REDIRECT_LIMIT`, and the answer at their end decides; a
/// redirect off the Hub is never followed, so the token never leaves it. Still on the Hub after the limit, no
/// Location, or one Rastai doesn't follow is `RRS-N3015`.
pub async fn probe_license_access(
    endpoint: &HubEndpoint,
    token: &str,
    repo_id: &str,
    probe_file: &str,
) -> Result<bool, NodeError> {
    check_repo_id(repo_id)?;
    let what = format!("the license check of {repo_id}");
    let access = HubAccess {
        hub: endpoint.hub.clone(),
        egress: endpoint.egress.clone(),
        token: None,
    };
    let mut route = Route {
        target: endpoint.hub.clone(),
        path: format!(
            "/{}/resolve/{MAIN_BRANCH}/{}",
            percent_encode(repo_id, true),
            percent_encode(probe_file, true)
        ),
        egress: endpoint.egress.clone(),
    };
    for _ in 0..=HF_REDIRECT_LIMIT {
        let answer = send_hub_request(probe_request(&access, &route, token), &what).await?;
        let hop = match answer.status {
            HTTP_OK => ProbeHop::Answered(true),
            HTTP_FORBIDDEN => ProbeHop::Answered(false),
            HTTP_NOT_FOUND => {
                return Err(NodeError::ModelNotFound {
                    repository: repo_id.to_string(),
                    file_name: probe_file.to_string(),
                });
            }
            status if is_redirect(status) => next_probe_hop(&access, &route, &answer.headers, &what)?,
            other => return Err(api_status_error(other, &what)),
        };
        match hop {
            ProbeHop::Answered(granted) => return Ok(granted),
            ProbeHop::Next(next) => route = next,
        }
    }
    Err(NodeError::HubApiRedirect { request: what })
}

/// What one answer of the probe settles: access granted or not, or the next address on the Hub to ask.
enum ProbeHop {
    Answered(bool),
    Next(Route),
}

/// A HEAD on the route, with the token only when the route is the Hub itself.
fn probe_request(access: &HubAccess, route: &Route, token: &str) -> HttpRequest {
    let mut headers = Vec::new();
    if route.target == access.hub {
        headers.push(("Authorization".to_string(), format!("{BEARER_PREFIX}{token}")));
    }
    HttpRequest {
        method: "HEAD".to_string(),
        target: route.target.clone(),
        path: route.path.clone(),
        headers,
        body: Vec::new(),
        timeout_ms: HUB_ACCOUNT_TIMEOUT_MS,
        egress: route.egress.clone(),
    }
}

/// A redirect off the Hub is access granted: the Hub sends a file to its CDN only after its access check, and it
/// isn't followed. One that stays on the Hub is the next hop. No Location, or one the downloader wouldn't follow, is
/// `RRS-N3015`.
fn next_probe_hop(
    access: &HubAccess,
    route: &Route,
    headers: &[(String, String)],
    what: &str,
) -> Result<ProbeHop, NodeError> {
    let not_followed = || NodeError::HubApiRedirect {
        request: what.to_string(),
    };
    let Some(location) = header_value(headers, LOCATION_HEADER) else {
        return Err(not_followed());
    };
    let next = route_for_location(access, route, location).map_err(|_| not_followed())?;
    if next.target == access.hub {
        Ok(ProbeHop::Next(next))
    } else {
        Ok(ProbeHop::Answered(true))
    }
}

/// The plan's Hub request (contracts 6.6 `model.download` step 4): the downloader's listing of `revision` (empty is
/// `main`), with the token when there is one. 401 is `RRS-N3007`, 404 `RRS-N3004`, a redirect `RRS-N3015`, anything
/// else or an answer past `HUB_ANSWER_LIMIT_BYTES` `RRS-N3014`. The listing is checked whole as the node checks it
/// (`RRS-N3017`), and its commit must be 40 lowercase hex characters.
pub async fn read_download_listing(
    endpoint: &HubEndpoint,
    token: Option<&str>,
    repo_id: &str,
    revision: &str,
) -> Result<RepoListing, NodeError> {
    check_repo_id(repo_id)?;
    let what = format!("the file list of {repo_id}");
    let path = listing_path(repo_id, revision);
    let response = send_hub_request(hub_request(endpoint, "GET", path, token), &what).await?;
    match response.status {
        HTTP_OK => listing_from_body(&response.body, repo_id, &what),
        HTTP_NOT_FOUND => Err(NodeError::ModelNotFound {
            repository: repo_id.to_string(),
            file_name: String::new(),
        }),
        other => Err(api_status_error(other, &what)),
    }
}

fn listing_from_body(body: &[u8], repo_id: &str, what: &str) -> Result<RepoListing, NodeError> {
    let listing = match parse_listing(body, repo_id) {
        Ok(listing) => listing,
        Err(refused @ NodeError::HubAnswerRefused { .. }) => return Err(refused),
        Err(_) => return Err(unparsed_answer(what)),
    };
    let is_commit = listing.commit.len() == COMMIT_HEX_DIGITS
        && listing
            .commit
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if !is_commit {
        return Err(NodeError::HubAnswerRefused {
            repository: repo_id.to_string(),
            name: listing.commit,
            reason: NOT_A_COMMIT_REASON.to_string(),
        });
    }
    Ok(listing)
}

/// The plan's `license_url` (contracts 6.6, "Hub answers are untrusted text"): an `https://` link of at most 2048
/// bytes as it is, whatever its host; a relative path (no scheme) that `is_safe_relative_name` accepts as the file on
/// the Hub at the commit; anything else dropped. Without one, the model page for a gated repository and empty otherwise.
pub fn license_url_of(license_link: &str, repo_id: &str, commit: &str, gated: bool) -> String {
    let is_https = license_link.starts_with(HTTPS_PREFIX)
        && license_link.len() <= LICENSE_URL_LIMIT_BYTES
        && license_link.chars().all(|character| character.is_ascii_graphic());
    if is_https {
        return license_link.to_string();
    }
    // A link with a scheme other than https is no relative path, though its text may pass as one.
    let is_relative_path = !license_link.contains(':') && hf_cache::is_safe_relative_name(license_link);
    if is_relative_path && license_link.len() <= LICENSE_URL_LIMIT_BYTES {
        return format!(
            "{HF_MODEL_PAGE_PREFIX}{repo_id}/blob/{commit}/{}",
            percent_encode(license_link, true)
        );
    }
    if gated {
        return format!("{HF_MODEL_PAGE_PREFIX}{repo_id}");
    }
    String::new()
}

/// The page a user accepts the license on: the model card's link, else the model's own page on the Hub.
pub fn license_page_link(license: &HubLicense, repo_id: &str) -> String {
    if license.license_link.is_empty() {
        format!("{HF_MODEL_PAGE_PREFIX}{repo_id}")
    } else {
        license.license_link.clone()
    }
}

/// A repository id is `name` or `owner/name`, and never a path that leaves the Hub's model routes.
fn check_repo_id(repo_id: &str) -> Result<(), NodeError> {
    let folders = repo_id.split('/').count();
    if !hf_cache::is_safe_relative_name(repo_id) || folders > 2 {
        return Err(NodeError::UnsafeHubPath {
            path: repo_id.to_string(),
        });
    }
    Ok(())
}

fn hub_request(endpoint: &HubEndpoint, method: &str, path: String, token: Option<&str>) -> HttpRequest {
    let mut headers = Vec::new();
    if let Some(token) = token {
        headers.push(("Authorization".to_string(), format!("{BEARER_PREFIX}{token}")));
    }
    HttpRequest {
        method: method.to_string(),
        target: endpoint.hub.clone(),
        path,
        headers,
        body: Vec::new(),
        timeout_ms: HUB_ACCOUNT_TIMEOUT_MS,
        egress: endpoint.egress.clone(),
    }
}

/// The whole answer, read within `HUB_ANSWER_LIMIT_BYTES` and the request's timeout. A connection that failed or
/// timed out, or an answer past the cap, is a Hub out of reach (RRS-N3014). A refused egress tag keeps its own code:
/// it is a bug, not a busy Hub.
async fn send_hub_request(request: HttpRequest, what: &str) -> Result<HubAnswer, NodeError> {
    let timeout = std::time::Duration::from_millis(request.timeout_ms);
    let timeout_ms = request.timeout_ms;
    let read = match tokio::time::timeout(timeout, read_capped_answer(request)).await {
        Ok(read) => read,
        Err(_) => Err(TransportError::TimedOut { timeout_ms }),
    };
    match read {
        Ok(Some(answer)) => Ok(answer),
        Ok(None) => Err(NodeError::HubUnavailable {
            request: what.to_string(),
            reason: TOO_LARGE_ANSWER_REASON.to_string(),
        }),
        Err(error) => Err(hub_transport_error(error, what)),
    }
}

/// The whole answer, or None as soon as its body passes `HUB_ANSWER_LIMIT_BYTES`.
async fn read_capped_answer(request: HttpRequest) -> Result<Option<HubAnswer>, TransportError> {
    let mut stream = open_response_stream(request).await?;
    let mut body = Vec::new();
    while let Some(chunk) = next_body_chunk(&mut stream).await? {
        if body.len() + chunk.len() > HUB_ANSWER_LIMIT_BYTES {
            return Ok(None);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Some(HubAnswer {
        status: stream.status,
        headers: stream.headers,
        body,
    }))
}

fn hub_transport_error(error: TransportError, what: &str) -> NodeError {
    match error {
        TransportError::ConnectionFailed { reason } => NodeError::HubUnavailable {
            request: what.to_string(),
            reason,
        },
        TransportError::TimedOut { timeout_ms } => NodeError::HubUnavailable {
            request: what.to_string(),
            reason: format!("no answer within {timeout_ms} ms"),
        },
        other => NodeError::Transport(other),
    }
}

/// A status an API call didn't expect. Only 401 says the token is wrong; a busy or broken Hub says nothing about it.
fn api_status_error(status: u16, what: &str) -> NodeError {
    if status == HTTP_UNAUTHORIZED {
        return NodeError::HfTokenRejected;
    }
    if is_redirect(status) {
        return NodeError::HubApiRedirect {
            request: what.to_string(),
        };
    }
    let reason = if status == HTTP_TOO_MANY_REQUESTS {
        format!("it answered {status}, too many requests")
    } else {
        format!("it answered {status}")
    };
    NodeError::HubUnavailable {
        request: what.to_string(),
        reason,
    }
}

fn is_redirect(status: u16) -> bool {
    (300..400).contains(&status)
}

fn unparsed_answer(what: &str) -> NodeError {
    NodeError::HubUnavailable {
        request: what.to_string(),
        reason: UNPARSED_ANSWER_REASON.to_string(),
    }
}

fn license_from_body(body: &[u8], what: &str) -> Result<HubLicense, NodeError> {
    let info: ModelInfoJson = serde_json::from_slice(body).map_err(|_| unparsed_answer(what))?;
    let gated = gated_from_answer(&info.gated);
    let (license, license_link) = match info.card_data {
        Some(card) => (
            license_from_answer(&card.license),
            card.license_link.unwrap_or_default(),
        ),
        None => (String::new(), String::new()),
    };
    Ok(HubLicense {
        gated,
        license,
        license_link,
        probe_file: probe_file(&info.siblings),
    })
}

/// An LFS file the metadata lists (the Hub redirects it to the CDN once access is granted), else the first file
/// listed, else `HF_LICENSE_PROBE_FILE`. A repository without `config.json` (GGUF only, say) still has a file to ask.
fn probe_file(siblings: &[SiblingJson]) -> String {
    let lfs_file = siblings.iter().find(|sibling| sibling.lfs.is_some());
    match lfs_file.or(siblings.first()) {
        Some(sibling) => sibling.rfilename.clone(),
        None => HF_LICENSE_PROBE_FILE.to_string(),
    }
}

/// Whether a Hub answer's `gated` says the repository is gated: anything but `false` (contracts 4.4), so an answer
/// without the field, `null`, `true` or a gating mode ("auto", "manual") is gated. It fails closed: a gated reading
/// sends the user through the license step, which the Hub enforces anyway.
pub fn gated_from_answer(gated: &Value) -> bool {
    !matches!(gated, Value::Bool(false))
}

/// A model card's `license` as text: an id, or a list of them joined with ", ", cleaned by `clean_license`.
pub fn license_from_answer(license: &Value) -> String {
    let text = match license {
        Value::String(text) => text.clone(),
        Value::Array(items) => {
            let names: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
            names.join(LICENSE_SEPARATOR)
        }
        _ => String::new(),
    };
    clean_license(&text)
}

/// A license as untrusted text to show: control characters and bidirectional overrides removed, then cut to
/// `LICENSE_LIMIT_BYTES` at a character boundary (contracts 4.4). The daemon cuts a node's `download.finished` again
/// with it.
pub fn clean_license(text: &str) -> String {
    let mut cleaned = String::new();
    for character in text.chars() {
        if character.is_control() || is_bidi_control(character) {
            continue;
        }
        if cleaned.len() + character.len_utf8() > LICENSE_LIMIT_BYTES {
            break;
        }
        cleaned.push(character);
    }
    cleaned
}

fn is_bidi_control(character: char) -> bool {
    BIDI_CONTROLS
        .iter()
        .any(|(first, last)| (*first..=*last).contains(&character))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    // Contracts 6.6: an https link is kept whatever its host, a safe relative path is the file at the commit, anything
    // else is dropped; a gated repository without one gets its model page.
    #[test]
    fn a_license_link_becomes_a_url_only_by_the_rule() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let url = |link: &str, gated: bool| license_url_of(link, "acme/tiny", commit, gated);
        assert_eq!(url("https://example.org/license", false), "https://example.org/license");
        assert_eq!(
            url("LICENSE.md", false),
            format!("https://huggingface.co/acme/tiny/blob/{commit}/LICENSE.md")
        );
        for dropped in [
            "http://example.org/l",
            "javascript:alert(1)",
            "../LICENSE",
            "/etc/passwd",
            "a\\b",
            "",
        ] {
            assert_eq!(url(dropped, false), "", "{dropped}");
        }
        assert_eq!(url("", true), "https://huggingface.co/acme/tiny");
        assert_eq!(
            url(&format!("https://e.org/{}", "a".repeat(2048)), true),
            "https://huggingface.co/acme/tiny"
        );
    }

    // Control characters and the bidirectional overrides go; the rest is cut to 256 bytes at a character boundary.
    #[test]
    fn a_license_is_cleaned_and_cut() {
        assert_eq!(clean_license("mit\u{202E}\u{2066}\n\u{7}x"), "mitx");
        let long = "é".repeat(200);
        let cut = clean_license(&long);
        assert_eq!(cut.len(), 256);
        assert!(cut.chars().all(|character| character == 'é'));
        let listed = serde_json::json!(["mit", "apache-2.0"]);
        assert_eq!(license_from_answer(&listed), "mit, apache-2.0");
    }

    #[test]
    fn gated_is_anything_but_false() {
        assert!(!gated_from_answer(&serde_json::json!(false)));
        for gated in [
            Value::Null,
            serde_json::json!(true),
            serde_json::json!("manual"),
            serde_json::json!("auto"),
            serde_json::json!(""),
            serde_json::json!(0),
            serde_json::json!({}),
        ] {
            assert!(gated_from_answer(&gated), "{gated}");
        }
        // An answer without the field reads as null, so it is gated too.
        let absent: ModelInfoJson = serde_json::from_slice(br#"{"cardData": {"license": "mit"}}"#).unwrap();
        assert!(gated_from_answer(&absent.gated));
    }

    #[test]
    fn only_a_401_says_the_token_is_wrong() {
        assert_eq!(api_status_error(401, "whoami").code(), "RRS-N3007");
        for busy_or_broken in [429, 500, 502, 503] {
            assert_eq!(api_status_error(busy_or_broken, "whoami").code(), "RRS-N3014");
        }
        for redirect in [301, 302, 307, 308] {
            let refused = api_status_error(redirect, "whoami");
            assert_eq!(refused.code(), crate::error::CODE_HUB_API_REDIRECT);
            assert_ne!(refused.code(), "RRS-N3013", "N3013 is a file download's redirect only");
        }
    }

    #[test]
    fn the_license_link_falls_back_to_the_model_page() {
        let mut license = HubLicense {
            gated: true,
            license: "gemma".to_string(),
            license_link: String::new(),
            probe_file: HF_LICENSE_PROBE_FILE.to_string(),
        };
        assert_eq!(
            license_page_link(&license, "google/gemma-3-1b-it"),
            "https://huggingface.co/google/gemma-3-1b-it"
        );
        license.license_link = "https://ai.google.dev/gemma/terms".to_string();
        assert_eq!(
            license_page_link(&license, "google/gemma-3-1b-it"),
            license.license_link
        );
    }

    #[test]
    fn the_metadata_gives_gated_and_the_license() {
        let body = br#"{"gated": "manual", "cardData": {"license": "gemma", "license_link": "https://x"}}"#;
        let license = license_from_body(body, "m").unwrap();
        assert!(license.gated);
        assert_eq!(
            (license.license.as_str(), license.license_link.as_str()),
            ("gemma", "https://x")
        );
        let open = license_from_body(
            br#"{"gated": false, "cardData": {"license": ["mit", "apache-2.0"]}}"#,
            "m",
        )
        .unwrap();
        assert!(!open.gated);
        assert_eq!(open.license, "mit, apache-2.0");
        assert_eq!(license_from_body(b"not json", "m").unwrap_err().code(), "RRS-N3014");
    }

    #[test]
    fn the_probe_asks_for_an_lfs_file_then_the_first_file_then_config_json() {
        let with_lfs = br#"{"siblings": [{"rfilename": ".gitattributes"}, {"rfilename": "model.gguf", "lfs": {}}]}"#;
        assert_eq!(license_from_body(with_lfs, "m").unwrap().probe_file, "model.gguf");
        let plain_only = br#"{"siblings": [{"rfilename": "README.md"}, {"rfilename": "tokenizer.json"}]}"#;
        assert_eq!(license_from_body(plain_only, "m").unwrap().probe_file, "README.md");
        let none_listed = br#"{"gated": "auto"}"#;
        assert_eq!(
            license_from_body(none_listed, "m").unwrap().probe_file,
            HF_LICENSE_PROBE_FILE
        );
    }

    #[test]
    fn a_redirect_off_the_hub_grants_access_and_one_on_it_is_the_next_hop() {
        let hub = HttpTarget::Https {
            host: "huggingface.co".to_string(),
            port: 443,
        };
        let access = HubAccess {
            hub: hub.clone(),
            egress: None,
            token: None,
        };
        let route = Route {
            target: hub.clone(),
            path: "/org/name/resolve/main/model.gguf".to_string(),
            egress: None,
        };
        let located = |location: &str| vec![("Location".to_string(), location.to_string())];
        let cdn = located("https://cdn-lfs.huggingface.co/repos/ab/cd/file");
        assert!(matches!(
            next_probe_hop(&access, &route, &cdn, "probe"),
            Ok(ProbeHop::Answered(true))
        ));
        for staying in [
            "https://huggingface.co/new/name/resolve/main/x",
            "/new/name/resolve/main/x",
        ] {
            let Ok(ProbeHop::Next(next)) = next_probe_hop(&access, &route, &located(staying), "probe") else {
                panic!("{staying} is the next hop on the Hub");
            };
            assert_eq!(
                (next.target, next.path.as_str()),
                (hub.clone(), "/new/name/resolve/main/x")
            );
        }
        for refused in [located("http://127.0.0.1:9/x"), located("ftp://x"), Vec::new()] {
            let Err(error) = next_probe_hop(&access, &route, &refused, "probe") else {
                panic!("{refused:?} is not followed");
            };
            assert_eq!(error.code(), crate::error::CODE_HUB_API_REDIRECT);
        }
    }

    #[test]
    fn a_repo_id_that_leaves_the_model_routes_is_refused() {
        assert!(check_repo_id("google/gemma-3-1b-it").is_ok());
        assert!(check_repo_id("gpt2").is_ok());
        for unsafe_id in ["../api", "a/b/c", "", "a/../../b"] {
            assert!(check_repo_id(unsafe_id).is_err(), "{unsafe_id}");
        }
    }
}
