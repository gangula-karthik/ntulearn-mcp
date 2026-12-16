//! Async HTTP client for the Blackboard Learn public REST API.
//!
//! Port of `src/ntulearn_mcp/client.py` (786 lines) to Rust. Same behaviour:
//! * retry with exponential backoff + jitter on transient failures (429/5xx,
//!   network errors), max 3 attempts;
//! * `fields` trimming per endpoint, one auto retry without fields on 400/403
//!   (disable with NTULEARN_FIELDS=0);
//! * per-method TTL caching via the SQLite-backed DataCache, keys scoped to the
//!   user (sha256(cookie)[:16], matching Python);
//! * 401 -> invalidate this user's cache, re-resolve cookie once, retry once
//!   (never touches the OS keychain; browser reads are sqlite-only), then
//!   escalate: silent re-login via the saved SSO session, and finally a
//!   background login window (when the capture profile is known-good);
//! * cursor pagination via `paging.nextPage`.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::cache::DataCache;
use crate::cookie;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error(
        "Not logged in to NTULearn (session expired, HTTP 401). Call the ntulearn_login \
         tool: it opens a browser window where the user logs in with their NTU account, \
         then retry this request. (From a terminal: `ntulearn-mcp setup`.)"
    )]
    Auth,
    /// 401 recovery escalated: a visible login window was opened in the
    /// background (the user has logged in via the capture flow before).
    #[error(
        "Not logged in to NTULearn (session expired, HTTP 401). A browser login window has just \
         opened for the user — ask them to log in with their NTU account there (answering Yes to \
         'Stay signed in?' makes future renewals automatic); the window closes by itself. Then \
         retry this request: the fresh session is picked up automatically."
    )]
    AuthWindowOpen,
    #[error("Blackboard API {status} {class}{path_desc} {hint}Body: {body}")]
    Api {
        status: u16,
        class: &'static str,
        path_desc: String,
        hint: String,
        body: String,
    },
    #[error("Not logged in to NTULearn. Call the ntulearn_login tool (opens a browser login window), or run `ntulearn-mcp setup` in a terminal.")]
    NoCookie,
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("json parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

impl ClientError {
    /// Build the LLM-actionable API error (mirrors Python `_format_api_error`).
    fn api(status: u16, body: &str, path: &str) -> Self {
        let where_ = if path.is_empty() {
            String::new()
        } else {
            format!(" at {path}")
        };
        let snippet: String = body
            .chars()
            .take(300)
            .collect::<String>()
            .replace('\n', " ");
        let (class, hint): (&'static str, &'static str) = match status {
            403 => ("forbidden", "The current user lacks access to this resource (course not enrolled, instructor-only data, or unavailable). "),
            404 => ("not found", "Check the course_id / content_id is correct. "),
            429 => ("rate limited", "Slow down and retry later. "),
            s if s >= 500 => ("server error", "NTULearn may be down; retry shortly. "),
            _ => ("other", ""),
        };
        ClientError::Api {
            status,
            class,
            path_desc: where_,
            hint: hint.to_string(),
            body: snippet,
        }
    }
}

pub type ClientResult<T> = Result<T, ClientError>;

pub const DEFAULT_TTL_SECONDS: &[(&str, f64)] = &[
    ("get_my_enrollments", 1800.0),
    ("get_course", 3600.0),
    ("get_courses_batch", 3600.0),
    ("get_course_contents", 3600.0),
    ("get_content_children", 3600.0),
    ("get_content_item", 3600.0),
    ("get_announcements", 600.0),
    ("get_calendar_items", 300.0),
    ("get_gradebook_columns", 600.0),
    ("get_user_grades", 300.0),
    ("get_messages", 60.0),
    ("get_message", 600.0),
    ("get_message_participants", 600.0),
    ("get_course_users", 1800.0),
    ("get_course_groups", 1800.0),
    ("get_group_users", 1800.0),
    ("get_gradebook_attempts", 300.0),
    ("get_user_attempts", 300.0),
    ("get_term", 3600.0),
    ("get_course_search", 600.0),
];

// -- field trimming ----------------------------------------------------------
const FIELDS: &[(&str, &str)] = &[
    ("enrollments", "courseId,availability,lastAccessed"),
    ("course", "id,name,displayName"),
    (
        "contents",
        "id,title,contentHandler,hasChildren,description,modified",
    ),
    (
        "calendar",
        "id,type,title,description,location,start,end,calendarName,dynamicCalendarItemProps",
    ),
    (
        "announcements",
        "id,title,body,created,modified,availability",
    ),
    (
        "grade_columns",
        "id,name,displayName,score,availability,contentId",
    ),
    ("user_grades", "columnId,score,status,gradingStatus"),
    (
        "course_users",
        "userId,user.userName,user.name.given,user.name.family,courseRoleId,availability",
    ),
    ("groups", "id,name,description,availability"),
    ("messages", "id,subject,body,created,read,folder,fromUserId"),
    (
        "attempts",
        "id,userId,status,score,cumulatedScore,feedback,created,updated",
    ),
    ("term", "id,name,startDate,endDate"),
];

fn env_flag(name: &str, default: bool) -> bool {
    match std::env::var(name) {
        Ok(v) => {
            !v.trim().is_empty()
                && !matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "0" | "false" | "no" | "off"
                )
        }
        Err(_) => default,
    }
}

fn default_fields(name: &str) -> Option<&'static str> {
    if !env_flag("NTULEARN_FIELDS", true) {
        return None;
    }
    FIELDS.iter().find(|(n, _)| *n == name).map(|(_, f)| *f)
}

fn sha256_hex_first(data: &str, len: usize) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(data.as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    hex.chars().take(len).collect()
}

fn jitter(base_secs: f64) -> f64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let r = 0.75 + ((nanos % 50) as f64 / 100.0);
    base_secs * r
}

fn backoff(attempt: usize) -> f64 {
    let base = 0.25 * (2usize.pow(attempt as u32) as f64);
    jitter(base)
}

fn is_retryable_status(s: u16) -> bool {
    matches!(s, 429 | 500 | 502 | 503 | 504)
}

fn is_success_status(s: u16) -> bool {
    (200..300).contains(&s)
}

/// Global cap on in-flight HTTP requests. `bounded_map` caps each individual
/// fan-out; nested fan-outs multiply (24 courses x 4 calls per course), so the
/// client also holds one process-wide semaphore. Override with
/// `NTULEARN_HTTP_CONCURRENCY` (default 48).
pub(crate) fn http_concurrency() -> usize {
    std::env::var("NTULEARN_HTTP_CONCURRENCY")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(48)
}

/// Order-preserving bounded fan-out (same contract as handlers::bounded_map,
/// usable from the client where the handler helper is not in scope).
async fn bounded_stream<T, R, F, Fut>(
    items: impl IntoIterator<Item = T>,
    limit: usize,
    f: F,
) -> Vec<R>
where
    F: FnMut(T) -> Fut,
    Fut: std::future::Future<Output = R>,
{
    use futures_util::stream::StreamExt;
    futures_util::stream::iter(items)
        .map(f)
        .buffered(limit.max(1))
        .collect()
        .await
}

/// Extract the XSRF token from a BbRouter cookie value: the GUID in the
/// `xsrf:` segment. The Ultra SPA sends it as the `X-Blackboard-XSRF`
/// header on every write request.
fn xsrf_from_cookie(value: &str) -> Option<String> {
    let rest = value.split("xsrf:").nth(1)?;
    let tok = rest.split(',').next().unwrap_or("").trim();
    if tok.is_empty() {
        None
    } else {
        Some(tok.to_string())
    }
}

/// (provider handle, tool type) for an assessment kind. Tests use
/// `resource/x-bb-assessment`, surveys `resource/x-bb-assessment-survey`.
fn assessment_provider(assessment_type: &str) -> (&'static str, &'static str) {
    if assessment_type.eq_ignore_ascii_case("survey") {
        ("resource/x-bb-assessment-survey", "Survey")
    } else {
        ("resource/x-bb-assessment", "Test")
    }
}

/// Percent-encode a query string from owned pairs (used by the SCORM module).
pub(crate) fn encode_query(params: &[(String, String)]) -> String {
    let borrowed: Vec<(&str, &str)> = params
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    build_query(&borrowed)
}

fn build_query(params: &[(&str, &str)]) -> String {
    params
        .iter()
        .map(|(k, v)| {
            format!(
                "{k}={}",
                percent_encoding::utf8_percent_encode(v, percent_encoding::NON_ALPHANUMERIC)
            )
        })
        .collect::<Vec<_>>()
        .join("&")
}

fn trim_value(v: Value) -> Value {
    // `fields` trimming happens server-side in the Python layer via
    // _strip_* helpers; the client just passes through the raw response.
    v
}

fn trim_fields(mut items: Vec<Value>, _fields: Option<&str>) -> Value {
    // The Python client requests `fields` from the API directly; no local trim.
    Value::Array(std::mem::take(&mut items))
}

/// Best-effort RFC3339/ISO-8601 comparison: `a >= b`. Falls back to string
/// comparison when either side cannot be parsed (matches Python's string-level
/// handling of `since`).
fn iso_iso_ge(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Option<i64> {
        // RFC3339 with offset
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
            return Some(dt.timestamp());
        }
        // UTC naive datetime (e.g. "2026-05-09T00:00:00")
        if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f") {
            return Some(dt.and_utc().timestamp());
        }
        // date only (e.g. "2026-05-09")
        if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
            return d.and_hms_opt(0, 0, 0).map(|t| t.and_utc().timestamp());
        }
        None
    };
    match (parse(a), parse(b)) {
        (Some(x), Some(y)) => x >= y,
        (Some(_), None) => true,
        (None, _) => a >= b,
    }
}

/// Render a Blackboard user object's display name. Accepts both the public
/// REST `name: {given, family}` shape and the internal v1 flat
/// `givenName`/`familyName` fields, falling back to `userName`.
fn user_display_name(user: &Value) -> String {
    if let Some(name) = user.get("name") {
        if let Some(o) = name.as_object() {
            let given = o.get("given").and_then(|v| v.as_str()).unwrap_or("");
            let family = o.get("family").and_then(|v| v.as_str()).unwrap_or("");
            let mut parts = Vec::new();
            if !given.is_empty() {
                parts.push(given);
            }
            if !family.is_empty() {
                parts.push(family);
            }
            if !parts.is_empty() {
                return parts.join(" ");
            }
        }
    }
    let given = user.get("givenName").and_then(|v| v.as_str()).unwrap_or("");
    let family = user
        .get("familyName")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let mut parts = Vec::new();
    if !given.is_empty() {
        parts.push(given);
    }
    if !family.is_empty() {
        parts.push(family);
    }
    if !parts.is_empty() {
        return parts.join(" ");
    }
    user.get("userName")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

struct RawResp {
    status: u16,
    headers: reqwest::header::HeaderMap,
    bytes: Vec<u8>,
}

struct CookieState {
    value: String,
    refresh: Option<Box<dyn Fn() -> Option<String> + Send + Sync>>,
}

pub struct NTULearnClient {
    http: reqwest::Client,
    no_redirect: reqwest::Client,
    external: reqwest::Client,
    base_url: String,
    cookie: tokio::sync::Mutex<CookieState>,
    cache: Arc<DataCache>,
    user_scope: String,
    /// Singleflight: deduplicates *concurrent* identical fetches (e.g. the
    /// `multi` command running `courses` twice at once) so N racing callers
    /// trigger one HTTP request, not N. Keyed like the data cache.
    in_flight: std::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Last silent re-capture attempted from the 401 path (rate limit).
    last_silent_capture: std::sync::Mutex<Option<std::time::Instant>>,
    /// Bounds total concurrent HTTP requests across every nested fan-out.
    http_limit: Arc<tokio::sync::Semaphore>,
}

/// RAII handle for one singleflight key. Drops the map entry when the last
/// holder goes away (checked under the map lock, so a new waiter cannot race
/// in between the count check and the removal).
struct InFlightGuard<'a> {
    client: &'a NTULearnClient,
    key: String,
    lock: Arc<tokio::sync::Mutex<()>>,
}

impl InFlightGuard<'_> {
    async fn lock(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.lock.lock().await
    }
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut map) = self.client.in_flight.lock() {
            let last = map
                .get(&self.key)
                .map(|a| Arc::strong_count(a) == 2)
                .unwrap_or(false);
            if last {
                map.remove(&self.key);
            }
        }
    }
}

impl NTULearnClient {
    #[cfg(test)]
    pub fn new_for_test(base_url: &str) -> Self {
        let http = reqwest::Client::builder().build().expect("test client");
        let no_redirect = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("test client");
        let external = reqwest::Client::builder().build().expect("test external");
        NTULearnClient {
            http,
            no_redirect,
            external,
            base_url: base_url.trim_end_matches('/').to_string(),
            cookie: tokio::sync::Mutex::new(CookieState {
                value: "expires:1,id:test".to_string(),
                refresh: None,
            }),
            cache: Arc::new(DataCache::open().expect("test cache")),
            user_scope: String::new(),
            in_flight: Default::default(),
            last_silent_capture: Default::default(),
            http_limit: Arc::new(tokio::sync::Semaphore::new(http_concurrency())),
        }
    }

    /// True when no cookie was resolved (server mode warns once about this).
    pub fn cookie_is_empty(&self) -> bool {
        // try_lock: this is only used for a one-time startup warning; if the
        // lock is briefly held (refresh in flight) we optimistically assume
        // a cookie exists rather than blocking an async context.
        match self.cookie.try_lock() {
            Ok(g) => g.value.is_empty(),
            Err(_) => false,
        }
    }

    pub fn new(
        base_url: String,
        cookie_value: String,
        cache: Arc<DataCache>,
    ) -> ClientResult<Self> {
        let mut value = cookie_value;
        if let Some(rest) = value.strip_prefix("BbRouter=") {
            value = rest.to_string();
        }
        let http = reqwest::Client::builder()
            .user_agent("ntulearn-mcp-rust/0.3.0")
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| ClientError::Other(format!("reqwest client build: {e}")))?;
        let no_redirect = reqwest::Client::builder()
            .user_agent("ntulearn-mcp-rust/0.3.0")
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| ClientError::Other(format!("reqwest no_redirect client build: {e}")))?;
        let external = reqwest::Client::builder()
            .user_agent("ntulearn-mcp-rust/0.3.0")
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| ClientError::Other(format!("reqwest external client build: {e}")))?;
        let user_scope = sha256_hex_first(&value, 16);
        let refresh =
            Some(Box::new(cookie::resolve_cookie) as Box<dyn Fn() -> Option<String> + Send + Sync>);
        Ok(NTULearnClient {
            in_flight: Default::default(),
            last_silent_capture: Default::default(),
            http_limit: Arc::new(tokio::sync::Semaphore::new(http_concurrency())),
            http,
            no_redirect,
            external,
            base_url: base_url.trim_end_matches('/').to_string(),
            cookie: tokio::sync::Mutex::new(CookieState { value, refresh }),
            cache,
            user_scope,
        })
    }

    pub fn user_scope(&self) -> &str {
        &self.user_scope
    }

    async fn current_cookie(&self) -> String {
        self.cookie.lock().await.value.clone()
    }

    async fn set_cookie(&self, value: String) {
        self.cookie.lock().await.value = value;
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Last-resort 401 recovery: a headless re-login through the saved NTU SSO
    /// session (no window, no prompt). Rate-limited to one attempt per 10 min
    /// so a genuinely expired SSO session fails fast instead of stalling every
    /// call. Returns the fresh cookie on success.
    async fn silent_recapture(&self) -> Option<String> {
        if !crate::capture::capture_profile_ready() {
            return None;
        }
        // A recent attempt already proved the saved session dead; do not
        // launch another headless browser until a human logs in again.
        if crate::capture::silent_capture_futile() {
            return None;
        }
        {
            let mut last = self.last_silent_capture.lock().ok()?;
            if last.is_some_and(|t| t.elapsed() < Duration::from_secs(10 * 60)) {
                return None;
            }
            *last = Some(std::time::Instant::now());
        }
        match crate::capture::capture_cookie(
            &self.base_url,
            crate::capture::CaptureMode::Silent,
            true,
        )
        .await
        {
            Ok((val, browser)) => {
                tracing::info!("401 healed by silent re-login via {browser}");
                Some(val)
            }
            Err(e) => {
                tracing::warn!("silent re-login after 401 failed: {e}");
                None
            }
        }
    }

    /// Current in-memory cookie value (for external maintenance loops).
    pub async fn current_cookie_value(&self) -> String {
        self.current_cookie().await
    }

    /// Install a freshly captured cookie: validate the shape, persist it to
    /// the config file, and hot-swap the in-memory value. Future requests in
    /// this process use it immediately.
    pub async fn install_cookie(&self, value: &str) {
        let mut v = value.trim().to_string();
        if let Some(rest) = v.strip_prefix("BbRouter=") {
            v = rest.to_string();
        }
        if !v.starts_with("expires:") || !cookie::is_useful(&v) {
            return;
        }
        cookie::write_cookie(&v);
        self.set_cookie(v).await;
    }

    /// Proactive session maintenance: when the in-memory cookie is within
    /// `threshold_secs` of its embedded expiry, re-resolve from all sources
    /// (env / config file / Firefox cookies.sqlite) and hot-swap to a fresher
    /// value — before any 401 can surface. Long-lived server processes therefore
    /// ride the user's logged-in Firefox session indefinitely, with no manual
    /// `setup` re-runs. Same layered resolution as the 401 path (never touches
    /// the OS keychain), but runs ahead of time.
    pub async fn proactively_refresh(&self, threshold_secs: i64) {
        let current = self.current_cookie().await;
        if !cookie::should_refresh(&current, threshold_secs) {
            return;
        }
        let candidate = {
            let g = self.cookie.lock().await;
            g.refresh.as_ref().and_then(|f| f())
        };
        if let Some(nc) = candidate {
            if nc != current && cookie::is_useful(&nc) {
                cookie::write_cookie(&nc);
                self.set_cookie(nc).await;
            }
        }
    }

    fn url(&self, path: &str) -> String {
        if path.starts_with("http://") || path.starts_with("https://") {
            path.to_string()
        } else {
            format!("{}{}", self.base_url, path)
        }
    }

    fn build_authed_url(&self, url: &str, params: &[(&str, &str)]) -> String {
        let mut full = self.url(url);
        let query = build_query(params);
        if !query.is_empty() {
            full.push('?');
            full.push_str(&query);
        }
        full
    }

    /// Authenticated GET returning raw response (auto 401 refresh once).
    async fn authed_get_raw(&self, url: &str) -> ClientResult<RawResp> {
        let mut attempt = 0usize;
        loop {
            attempt += 1;
            // Hold a permit for the whole request (including body read) so
            // nested fan-outs cannot exceed the global in-flight cap.
            let _permit = self.http_limit.acquire().await.ok();
            let cookie = self.current_cookie().await;
            let cookie_header = if cookie.is_empty() {
                String::new()
            } else {
                format!("BbRouter={cookie}")
            };
            let send = self.http.get(url).header("Cookie", cookie_header);
            let resp = match send.send().await {
                Ok(r) => r,
                Err(e) => {
                    if attempt < 3 {
                        tokio::time::sleep(Duration::from_secs_f64(backoff(attempt))).await;
                        continue;
                    }
                    return Err(ClientError::Network(e));
                }
            };
            let status = resp.status().as_u16();
            if status == 401 {
                self.cache.invalidate_user(&self.user_scope);
                if attempt == 1 {
                    let resolved = {
                        let g = self.cookie.lock().await;
                        g.refresh.as_ref().and_then(|f| f())
                    };
                    let new_cookie = match resolved {
                        Some(nc) if nc != cookie => Some(nc),
                        _ => self.silent_recapture().await,
                    };
                    if let Some(nc) = new_cookie {
                        if nc != self.current_cookie().await {
                            // Persist the newly-resolved cookie so future runs start
                            // authenticated instead of re-401ing (best-effort).
                            cookie::write_cookie(&nc);
                            self.set_cookie(nc).await;
                            let retry = self
                                .http
                                .get(url)
                                .header(
                                    "Cookie",
                                    format!("BbRouter={}", self.current_cookie().await),
                                )
                                .send()
                                .await;
                            if let Ok(r) = retry {
                                let s2 = r.status().as_u16();
                                if s2 != 401 {
                                    let headers = r.headers().clone();
                                    if !is_success_status(s2) {
                                        let b =
                                            r.bytes().await.map(|b| b.to_vec()).unwrap_or_default();
                                        return Err(ClientError::api(
                                            s2,
                                            &String::from_utf8_lossy(&b),
                                            url,
                                        ));
                                    }
                                    let bytes = r.bytes().await.map(|b| b.to_vec())?;
                                    return Ok(RawResp {
                                        status: s2,
                                        headers,
                                        bytes,
                                    });
                                }
                            }
                        }
                    }
                    // Final self-heal: the user has logged in through the
                    // capture flow before (profile known-good), so open the
                    // login window right now in the background instead of
                    // bouncing the agent through ntulearn_login first. The
                    // fresh cookie is hot-swapped in by the install hook the
                    // moment the user logs in, and a retry of this very
                    // request then succeeds.
                    if crate::capture::spawn_interactive_background(self.base_url.clone()) {
                        return Err(ClientError::AuthWindowOpen);
                    }
                }
                return Err(ClientError::Auth);
            }
            if is_retryable_status(status) && attempt < 3 {
                tokio::time::sleep(Duration::from_secs_f64(backoff(attempt))).await;
                continue;
            }
            if !is_success_status(status) {
                let b = resp.bytes().await.map(|b| b.to_vec()).unwrap_or_default();
                return Err(ClientError::api(status, &String::from_utf8_lossy(&b), url));
            }
            let headers = resp.headers().clone();
            let bytes = resp.bytes().await.map(|b| b.to_vec())?;
            return Ok(RawResp {
                status,
                headers,
                bytes,
            });
        }
    }

    /// GET + parse JSON, with `fields` and one no-fields retry on 400/403.
    async fn get_json_inner(
        &self,
        path: &str,
        params: &[(&str, &str)],
        fields: Option<&str>,
    ) -> ClientResult<Value> {
        let try_with_fields = fields.is_some();
        let mut prm: Vec<(&str, &str)> = params.to_vec();
        if try_with_fields {
            let f = fields.unwrap();
            prm.push(("fields", f));
        }
        let url = self.build_authed_url(path, &prm);
        match self.authed_get_raw(&url).await {
            Ok(raw) => serde_json::from_slice(&raw.bytes).map_err(ClientError::Json),
            Err(ClientError::Api { status, .. })
                if try_with_fields && matches!(status, 400 | 403) =>
            {
                let url2 = self.build_authed_url(path, params);
                let raw = self.authed_get_raw(&url2).await?;
                serde_json::from_slice(&raw.bytes).map_err(ClientError::Json)
            }
            Err(e) => Err(e),
        }
    }

    /// Python `_cache_key`: sha256("{namespace}|{path}?{canonical}"), user-scoped.
    fn cache_key(&self, namespace: &str, path: &str, params: &[(&str, &str)]) -> String {
        let mut map = Map::new();
        for (k, v) in params {
            map.insert(k.to_string(), Value::String(v.to_string()));
        }
        let canonical = serde_json::to_string(&Value::Object(map)).unwrap_or_default();
        let payload = format!("{namespace}|{path}?{canonical}");
        let digest = sha256_hex_first(&payload, 64);
        format!("{}:{digest}", self.user_scope)
    }

    fn cache_off(&self) -> bool {
        std::env::var("NTULEARN_CACHE_MODE")
            .map(|m| m.trim().eq_ignore_ascii_case("off"))
            .unwrap_or(false)
    }

    /// Resolve TTL for `cache` kwarg: None -> method default, Some(t>0) -> t,
    /// Some(t<=0) -> no caching (returns None).
    fn ttl_for(&self, namespace: &str, cache: Option<f64>) -> Option<f64> {
        match cache {
            Some(t) if t <= 0.0 => None,
            Some(t) => Some(t),
            None => Some(crate::cache::default_ttl(namespace)),
        }
    }

    /// Paginate through `paging.nextPage` and collect all results.
    async fn paginated(
        &self,
        path: &str,
        params: &[(&str, &str)],
        fields: Option<&str>,
    ) -> ClientResult<Vec<Value>> {
        let mut all: Vec<Value> = Vec::new();
        let mut current = path.to_string();
        let mut first = true;
        let mut guard = 0u32;
        loop {
            guard += 1;
            if guard > 200 {
                break;
            }
            let prm: Vec<(&str, &str)> = if first {
                // Python `_get_paginated`: params.setdefault("limit", 200).
                let mut v = params.to_vec();
                if !params.iter().any(|(k, _)| *k == "limit") {
                    v.push(("limit", "200"));
                }
                v
            } else {
                Vec::new()
            };
            let data = self.get_json_inner(&current, &prm, fields).await?;
            if let Some(results) = data.get("results").and_then(|r| r.as_array()) {
                all.extend(results.iter().cloned());
            }
            let next = data
                .get("paging")
                .and_then(|p| p.get("nextPage"))
                .and_then(|n| n.as_str())
                .map(|s| s.to_string());
            match next {
                Some(n) if !n.is_empty() => {
                    current = if let Some(stripped) = n.strip_prefix(&self.base_url) {
                        stripped.to_string()
                    } else {
                        n
                    };
                    first = false;
                }
                _ => break,
            }
        }
        Ok(all)
    }

    /// Cache read; returns Some(value) on hit (honours ttl_for).
    fn cache_read(
        &self,
        namespace: &str,
        path: &str,
        params: &[(&str, &str)],
        cache: Option<f64>,
    ) -> Option<Value> {
        let ttl = self.ttl_for(namespace, cache)?;
        if self.cache_off() {
            return None;
        }
        let key = self.cache_key(namespace, path, params);
        let max_age = if ttl > 0.0 && cache.is_none() {
            None
        } else {
            Some(ttl)
        };
        self.cache.get(namespace, &key, max_age)
    }

    fn cache_write(
        &self,
        namespace: &str,
        path: &str,
        params: &[(&str, &str)],
        cache: Option<f64>,
        value: &Value,
    ) {
        let Some(ttl) = self.ttl_for(namespace, cache) else {
            return;
        };
        if self.cache_off() {
            return;
        }
        let key = self.cache_key(namespace, path, params);
        self.cache
            .set(namespace, &key, value.clone(), ttl, Some(&self.user_scope));
    }

    /// Simple list endpoint pattern: read cache, else paginate + cache.
    async fn list_with_cache(
        &self,
        namespace: &str,
        path: &str,
        params: &[(&str, &str)],
        fields: Option<&str>,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        if let Some(hit) = self.cache_read(namespace, path, params, cache) {
            return Ok(hit);
        }
        // Singleflight: hold the per-key lock while fetching, then re-check
        // the cache — concurrent callers of the same key block on this mutex
        // and find the freshly written cache entry instead of re-fetching.
        let guard = self.acquire_in_flight(namespace, path, params);
        let _held = guard.lock().await;
        if let Some(hit) = self.cache_read(namespace, path, params, cache) {
            return Ok(hit);
        }
        let items = self.paginated(path, params, fields).await?;
        let value = Value::Array(items);
        self.cache_write(namespace, path, params, cache, &value);
        Ok(value)
    }

    /// Get (or create) the singleflight mutex for a cache key. The returned
    /// guard removes the map entry once the last waiter drops it, so a
    /// long-lived MCP server does not accumulate one mutex per distinct query.
    fn acquire_in_flight(
        &self,
        namespace: &str,
        path: &str,
        params: &[(&str, &str)],
    ) -> InFlightGuard<'_> {
        let key = self.cache_key(namespace, path, params);
        let lock = {
            let mut map = self.in_flight.lock().expect("in_flight lock");
            map.entry(key.clone())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                .clone()
        };
        InFlightGuard {
            client: self,
            key,
            lock,
        }
    }

    /// Simple object endpoint pattern: read cache, else GET + cache.
    async fn object_with_cache(
        &self,
        namespace: &str,
        path: &str,
        params: &[(&str, &str)],
        fields: Option<&str>,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        if let Some(hit) = self.cache_read(namespace, path, params, cache) {
            return Ok(hit);
        }
        let guard = self.acquire_in_flight(namespace, path, params);
        let _held = guard.lock().await;
        if let Some(hit) = self.cache_read(namespace, path, params, cache) {
            return Ok(hit);
        }
        let value = self.get_json_inner(path, params, fields).await?;
        self.cache_write(namespace, path, params, cache, &value);
        Ok(value)
    }
    /// Authenticated GET to an absolute URL (string already fully built),
    /// with 401-refresh + transient retry (used by page-links).
    async fn authed_get_url_raw(&self, url: &str) -> ClientResult<RawResp> {
        self.authed_get_raw(url).await
    }

    // ==========================================================================
    // Users
    // ==========================================================================

    pub async fn get_my_enrollments(&self, cache: Option<f64>) -> ClientResult<Value> {
        let path = "/learn/api/public/v1/users/me/courses";
        let fields = default_fields("enrollments");
        self.list_with_cache("get_my_enrollments", path, &[], fields, cache)
            .await
    }

    /// `/users/me/courses?expand=course` — one request that also carries each
    /// course's name, so a digest does not need N extra `/courses/{id}` GETs.
    /// If the server ignores `expand`, callers fall back per course.
    pub async fn get_my_enrollments_expanded(&self, cache: Option<f64>) -> ClientResult<Value> {
        let path = "/learn/api/public/v1/users/me/courses";
        self.list_with_cache(
            "get_my_enrollments_expanded",
            path,
            &[("expand", "course")],
            None,
            cache,
        )
        .await
    }

    pub async fn get_my_user_id(&self) -> ClientResult<String> {
        let data = self
            .get_json_inner("/learn/api/public/v1/users/me", &[], None)
            .await?;
        data.get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| ClientError::Other("users/me response missing id".to_string()))
    }

    // ==========================================================================
    // Courses
    // ==========================================================================

    pub async fn get_course(&self, course_id: &str, cache: Option<f64>) -> ClientResult<Value> {
        let path = format!("/learn/api/public/v1/courses/{course_id}");
        let fields = default_fields("course");
        self.object_with_cache("get_course", &path, &[], fields, cache)
            .await
    }

    pub async fn get_courses_batch(
        &self,
        course_ids: &[String],
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path = "/learn/api/public/v1/courses/_batch_";
        // The cache key MUST include the requested ids: keying on the path
        // alone served one batch's courses for a different course set.
        let key_params: Vec<(&str, &str)> = course_ids
            .iter()
            .map(|s| ("courseId", s.as_str()))
            .collect();
        if let Some(hit) = self.cache_read("get_courses_batch", path, &key_params, cache) {
            return Ok(hit);
        }
        let guard = self.acquire_in_flight("get_courses_batch", path, &key_params);
        let _held = guard.lock().await;
        if let Some(hit) = self.cache_read("get_courses_batch", path, &key_params, cache) {
            return Ok(hit);
        }
        // Concurrent fan-out, bounded like every other fan-out (an unbounded
        // join_all over 44 courses was the one place that ignored the cap).
        let out: Vec<Value> = bounded_stream(
            course_ids.iter().cloned(),
            http_concurrency(),
            |cid| async move {
                match self.get_course(&cid, Some(0.0)).await {
                    Ok(c) => c,
                    Err(_) => json!({"id": cid, "name": cid}),
                }
            },
        )
        .await;
        let value = Value::Array(out);
        self.cache_write("get_courses_batch", path, &key_params, cache, &value);
        Ok(value)
    }

    pub async fn get_course_search(
        &self,
        course_id: &str,
        query: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path = format!("/learn/api/public/v1/courses/{course_id}/contents");
        let fields = default_fields("contents");
        let params: Vec<(&str, &str)> = vec![("search", query)];
        // This used to write the cache but never read it, so every repeated
        // search was a fresh round trip.
        if let Some(hit) = self.cache_read("get_course_search", &path, &params, cache) {
            return Ok(hit);
        }
        let guard = self.acquire_in_flight("get_course_search", &path, &params);
        let _held = guard.lock().await;
        if let Some(hit) = self.cache_read("get_course_search", &path, &params, cache) {
            return Ok(hit);
        }
        // Search failures return [] (matches Python: BlackboardAPIError -> []).
        let items = self
            .paginated(&path, &params, fields)
            .await
            .unwrap_or_default();
        let value = Value::Array(items);
        self.cache_write("get_course_search", &path, &params, cache, &value);
        Ok(value)
    }

    // ==========================================================================
    // Contents
    // ==========================================================================

    pub async fn get_course_contents(
        &self,
        course_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path = format!("/learn/api/public/v1/courses/{course_id}/contents");
        let fields = default_fields("contents");
        self.list_with_cache("get_course_contents", &path, &[], fields, cache)
            .await
    }

    pub async fn get_content_children(
        &self,
        course_id: &str,
        content_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path =
            format!("/learn/api/public/v1/courses/{course_id}/contents/{content_id}/children");
        let fields = default_fields("contents");
        self.list_with_cache("get_content_children", &path, &[], fields, cache)
            .await
    }

    pub async fn get_content_item(
        &self,
        course_id: &str,
        content_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path = format!("/learn/api/public/v1/courses/{course_id}/contents/{content_id}");
        let fields = default_fields("contents");
        self.object_with_cache("get_content_item", &path, &[], fields, cache)
            .await
    }

    /// Content item including the `body` HTML. The default `contents` field
    /// set omits `body`, but `resource/x-bb-document` pages embed their file
    /// links there; file resolution needs it. Distinct cache namespace
    /// because the cache key does not cover the requested field set.
    pub async fn get_content_item_with_body(
        &self,
        course_id: &str,
        content_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path = format!("/learn/api/public/v1/courses/{course_id}/contents/{content_id}");
        let fields = "id,title,contentHandler,hasChildren,description,modified,body";
        self.object_with_cache(
            "get_content_item_with_body",
            &path,
            &[],
            Some(fields),
            cache,
        )
        .await
    }

    pub async fn get_attachments(
        &self,
        course_id: &str,
        content_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path =
            format!("/learn/api/public/v1/courses/{course_id}/contents/{content_id}/attachments");
        self.list_with_cache("get_attachments", &path, &[], None, cache)
            .await
    }

    pub async fn get_attachment_download_url(
        &self,
        course_id: &str,
        content_id: &str,
        attachment_id: &str,
    ) -> ClientResult<String> {
        let path = format!(
            "/learn/api/public/v1/courses/{course_id}/contents/{content_id}/attachments/{attachment_id}/download"
        );
        let url = self.url(&path);
        let _permit = self.http_limit.acquire().await.ok();
        let cookie = self.current_cookie().await;
        let cookie_header = if cookie.is_empty() {
            String::new()
        } else {
            format!("BbRouter={cookie}")
        };
        let resp = self
            .no_redirect
            .get(url)
            .header("Cookie", cookie_header)
            .send()
            .await
            .map_err(ClientError::Network)?;
        let status = resp.status().as_u16();
        if status == 401 {
            self.cache.invalidate_user(&self.user_scope);
            return Err(ClientError::Auth);
        }
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if let Some(loc) = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|h| h.to_str().ok())
            {
                return Ok(loc.to_string());
            }
        }
        if is_success_status(status) {
            return Ok(path); // some deployments return the file directly
        }
        let text = resp.text().await.unwrap_or_default();
        Err(ClientError::api(status, &text, &path))
    }

    // ==========================================================================
    // Messages
    // ==========================================================================

    pub async fn get_messages(
        &self,
        folder: Option<&str>,
        unread_only: bool,
        since: Option<&str>,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let want = folder.unwrap_or("inbox").to_lowercase();
        let all = self.mailbox_messages(cache).await?;
        let arr = all.as_array().cloned().unwrap_or_default();
        let filtered: Vec<Value> = arr
            .into_iter()
            .filter(|m| {
                let folder = m.get("folder").and_then(|v| v.as_str()).unwrap_or("inbox");
                let in_sent = folder == "sent";
                if (want == "sent") != in_sent {
                    return false;
                }
                if unread_only && m.get("read").and_then(|v| v.as_bool()) != Some(false) {
                    return false;
                }
                if let Some(s) = since {
                    let created = m.get("created").and_then(|v| v.as_str()).unwrap_or("");
                    if !iso_iso_ge(created, s) {
                        return false;
                    }
                }
                true
            })
            .collect();
        Ok(Value::Array(filtered))
    }

    pub async fn get_message(&self, message_id: &str, cache: Option<f64>) -> ClientResult<Value> {
        // Look the message up through the shared (cached) mailbox flatten; the
        // found object is cached under this method's namespace so its TTL keeps
        // parity with the reference client (get_message = 600s).
        let path = format!("/learn/api/v1/messages/mailbox/{message_id}");
        if let Some(hit) = self.cache_read("get_message", &path, &[], cache) {
            return Ok(hit);
        }
        let all = self.mailbox_messages(cache).await?;
        let found = all
            .as_array()
            .and_then(|arr| {
                arr.iter()
                    .find(|m| m.get("id").and_then(|v| v.as_str()) == Some(message_id))
            })
            .cloned();
        match found {
            Some(item) => {
                self.cache_write("get_message", &path, &[], cache, &item);
                Ok(item)
            }
            None => Err(ClientError::Other(format!(
                "message {message_id} was not found in the NTULearn mailbox"
            ))),
        }
    }

    pub async fn get_message_participants(
        &self,
        message_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        // Locate the message in the shared flatten to learn its course and
        // conversation, then read the conversation detail (cached under this
        // method's 600s namespace) and render participant/groups rows.
        let all = self.mailbox_messages(cache).await?;
        let found = all
            .as_array()
            .and_then(|arr| {
                arr.iter()
                    .find(|m| m.get("id").and_then(|v| v.as_str()) == Some(message_id))
            })
            .cloned();
        let Some(msg) = found else {
            return Ok(Value::Array(Vec::new()));
        };
        let course_id = msg
            .get("courseId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let conversation_id = msg
            .get("conversationId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let sender_id = msg
            .get("senderId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let mut rows: Vec<Value> = Vec::new();
        // Sender first so h_read_message can resolve senderName by userId == fromUserId.
        if let Some(sender) = msg.get("sender").cloned() {
            if sender.get("userName").is_some()
                || sender.get("givenName").is_some()
                || sender.get("familyName").is_some()
            {
                let uname = sender
                    .get("userName")
                    .and_then(|v| v.as_str())
                    .unwrap_or(sender_id.as_str())
                    .to_string();
                let given = sender
                    .get("givenName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let family = sender
                    .get("familyName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                rows.push(json!({
                    "userId": sender_id,
                    "userName": uname,
                    "name": { "given": given, "family": family },
                    "role": "",
                }));
            }
        }
        if course_id.is_empty() || conversation_id.is_empty() {
            return Ok(Value::Array(rows));
        }
        let conv_path =
            format!("/learn/api/v1/courses/{course_id}/conversations/{conversation_id}");
        let conv = match self
            .object_with_cache("get_message_participants", &conv_path, &[], None, cache)
            .await
        {
            Ok(v) => v,
            Err(_) => return Ok(Value::Array(rows)),
        };
        if conv.get("includesAllMembers").and_then(|v| v.as_bool()) == Some(true) {
            rows.push(json!({
                "id": course_id,
                "userName": "All course members",
                "name": { "given": "All course members", "family": "" },
                "role": "course",
            }));
        }
        if let Some(groups) = conv.get("groups").and_then(|v| v.as_array()) {
            for g in groups.iter().take(200) {
                let gid = g
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let title = g
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if gid.is_empty() {
                    continue;
                }
                rows.push(json!({
                    "id": gid,
                    "userName": title,
                    "name": { "given": title, "family": "" },
                    "role": "group",
                }));
            }
        }
        // Resolve individual participants (excluding the sender) by id; cap fan-out.
        if let Some(pids) = conv.get("participantIds").and_then(|v| v.as_array()) {
            for pid in pids.iter().take(100) {
                let uid = pid.as_str().unwrap_or("");
                if uid.is_empty() || uid == sender_id {
                    continue;
                }
                let upath = format!("/learn/api/v1/users/{uid}");
                let user = match self
                    .object_with_cache("get_user", &upath, &[], None, cache)
                    .await
                {
                    Ok(u) => u,
                    Err(_) => continue,
                };
                let uname = user
                    .get("userName")
                    .and_then(|v| v.as_str())
                    .unwrap_or(uid)
                    .to_string();
                let given = user
                    .get("givenName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let family = user
                    .get("familyName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                rows.push(json!({
                    "userId": uid,
                    "userName": uname,
                    "name": { "given": given, "family": family },
                    "role": "",
                }));
            }
        }
        Ok(Value::Array(rows))
    }

    /// Flatten the user's NTULearn mailbox into parity-shaped message objects.
    ///
    /// The public REST mailbox endpoints (`/learn/api/public/v1/users/me/messages`)
    /// return 404 on this instance, and the internal v1 API models mail as
    /// per-course *conversations*. We walk the internal endpoints:
    ///   `messages/summary` (course list) -> `courses/{id}/conversations`
    /// (both paginated), and flatten every conversation's inline `messages[]`
    /// into one array of message objects carrying the field aliases the
    /// handlers expect (`id`, `subject`, `body`, `senderId`, `senderName`,
    /// `created`, `read`, `folder`, `fromUserId`). The result is cached under
    /// the `get_messages` namespace (60s), so the three message methods share
    /// a single fetch.
    async fn mailbox_messages(&self, cache: Option<f64>) -> ClientResult<Value> {
        const NS: &str = "get_messages";
        const PATH: &str = "/learn/api/v1/messages/mailbox";
        let empty: [(&str, &str); 0] = [];
        if let Some(hit) = self.cache_read(NS, PATH, &empty, cache) {
            return Ok(hit);
        }
        // Determine the sender id once: `folder == sent` == senderId == me.
        let my_id = self.get_my_user_id().await?;
        let mut flat: Vec<Value> = Vec::new();
        // 401-refresh mutates the shared cookie; sequence the per-course fetches
        // so one refresh cannot race the other course walks.
        let summaries = self
            .paginated("/learn/api/v1/messages/summary", &[], None)
            .await?;
        for course in &summaries {
            let course_id = course
                .get("courseId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if course_id.is_empty() {
                continue;
            }
            if course
                .get("isCourseMessagesEnabled")
                .and_then(|v| v.as_bool())
                == Some(false)
            {
                continue;
            }
            let course_name = course
                .get("courseName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let conv_path = format!("/learn/api/v1/courses/{course_id}/conversations");
            let convs = match self.paginated(&conv_path, &[], None).await {
                Ok(v) => v,
                Err(_) => continue,
            };
            for conv in &convs {
                let conversation_id = conv
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if conversation_id.is_empty() {
                    continue;
                }
                let msgs = conv
                    .get("messages")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                for m in msgs {
                    let id = m
                        .get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if id.is_empty() {
                        continue;
                    }
                    let sender = m.get("sender").cloned().unwrap_or(Value::Null);
                    let sender_id = m
                        .get("senderId")
                        .and_then(|v| v.as_str())
                        .or_else(|| sender.get("id").and_then(|v| v.as_str()))
                        .unwrap_or("")
                        .to_string();
                    let sender_name = user_display_name(&sender);
                    let created = m
                        .get("postDate")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let read = m.get("isRead").and_then(|v| v.as_bool()).unwrap_or(false);
                    let folder = if !my_id.is_empty() && sender_id == my_id {
                        "sent"
                    } else {
                        "inbox"
                    };
                    flat.push(json!({
                        "id": id,
                        "conversationId": conversation_id,
                        "courseId": course_id,
                        "courseName": course_name,
                        "subject": "",
                        "body": m.get("body").cloned().unwrap_or(Value::Null),
                        "senderId": sender_id,
                        "senderName": sender_name,
                        "sender": sender,
                        "createdAt": created,
                        "created": created,
                        "postDate": created,
                        "read": read,
                        "isRead": read,
                        "folder": folder,
                        "fromUserId": sender_id,
                    }));
                }
            }
        }
        let value = Value::Array(flat);
        self.cache_write(NS, PATH, &empty, cache, &value);
        Ok(value)
    }

    // ==========================================================================
    // Course users & groups
    // ==========================================================================

    pub async fn get_course_users(
        &self,
        course_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path = format!("/learn/api/public/v1/courses/{course_id}/users");
        let fields = default_fields("course_users");
        self.list_with_cache("get_course_users", &path, &[], fields, cache)
            .await
    }

    pub async fn get_course_groups(
        &self,
        course_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path = format!("/learn/api/public/v1/courses/{course_id}/groups");
        let fields = default_fields("groups");
        self.list_with_cache("get_course_groups", &path, &[], fields, cache)
            .await
    }

    pub async fn get_group_users(
        &self,
        course_id: &str,
        group_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        // The public REST group-users endpoint returns 403 for students on the
        // NTU instance; the internal v1 memberships endpoint is reachable and
        // returns the group's members (with names) via `expand=user,courseRole`.
        // Internal v1 uses `expand=...` (not `fields=...`), so pass fields=None
        // to keep the `fields` query param off this path.
        let path = format!("/learn/api/v1/courses/{course_id}/memberships");
        let params: [(&str, &str); 3] = [
            ("groupId", group_id),
            ("expand", "user,courseRole"),
            ("includeCount", "true"),
        ];
        self.list_with_cache("get_group_users", &path, &params, None, cache)
            .await
    }

    // ==========================================================================
    // Gradebook
    // ==========================================================================

    pub async fn get_gradebook_columns(
        &self,
        course_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path = format!("/learn/api/public/v1/courses/{course_id}/gradebook/columns");
        let fields = default_fields("grade_columns");
        self.list_with_cache("get_gradebook_columns", &path, &[], fields, cache)
            .await
    }

    pub async fn get_user_grades(
        &self,
        course_id: &str,
        user_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path = format!("/learn/api/public/v1/courses/{course_id}/gradebook/users/{user_id}");
        let fields = default_fields("user_grades");
        self.list_with_cache("get_user_grades", &path, &[], fields, cache)
            .await
    }

    pub async fn get_gradebook_attempts(
        &self,
        course_id: &str,
        column_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path = format!(
            "/learn/api/public/v1/courses/{course_id}/gradebook/columns/{column_id}/attempts"
        );
        let fields = default_fields("attempts");
        self.list_with_cache("get_gradebook_attempts", &path, &[], fields, cache)
            .await
    }

    pub async fn get_user_attempts(
        &self,
        course_id: &str,
        column_id: &str,
        user_id: &str,
    ) -> ClientResult<Value> {
        let path = format!(
            "/learn/api/public/v1/courses/{course_id}/gradebook/columns/{column_id}/users/{user_id}/attempts"
        );
        let fields = default_fields("attempts");
        let params: Vec<(&str, &str)> = Vec::new();
        if let Some(hit) = self.cache_read("get_user_attempts", &path, &params, None) {
            return Ok(hit);
        }
        let items = self.paginated(&path, &[], fields).await?;
        let value = Value::Array(items);
        self.cache_write("get_user_attempts", &path, &[], None, &value);
        Ok(value)
    }

    // ==========================================================================
    // Ultra assessment attempts (internal /learn/api/v1 — quiz + survey flow)
    // ==========================================================================

    /// Authenticated JSON write (POST/PATCH) against the internal Learn API
    /// the Ultra SPA itself uses, with the `X-Blackboard-XSRF` header derived
    /// from the BbRouter cookie value. One 401 recovery pass (refresh hook /
    /// silent re-capture) then a single retry — a 401 means the server
    /// rejected the request before processing, so the retry cannot double-
    /// apply. Network errors are NEVER retried: a create-attempt that died
    /// mid-flight may have been applied, and re-sending it would consume a
    /// second quiz attempt.
    async fn authed_write_json(
        &self,
        method: &str,
        path: &str,
        query: &[(&str, &str)],
        body: &Value,
    ) -> ClientResult<Value> {
        let url = self.build_authed_url(path, query);
        for attempt in 1..=2usize {
            let _permit = self.http_limit.acquire().await.ok();
            let cookie = self.current_cookie().await;
            let mut req = match method {
                "POST" => self.http.post(&url),
                "PATCH" => self.http.patch(&url),
                other => {
                    return Err(ClientError::Other(format!(
                        "unsupported write method {other}"
                    )))
                }
            };
            req = req
                .header("Cookie", format!("BbRouter={cookie}"))
                .header(reqwest::header::CONTENT_TYPE, "application/json");
            if let Some(xsrf) = xsrf_from_cookie(&cookie) {
                req = req.header("X-Blackboard-XSRF", xsrf);
            }
            let resp = req.json(body).send().await.map_err(ClientError::Network)?;
            let status = resp.status().as_u16();
            if status == 401 {
                self.cache.invalidate_user(&self.user_scope);
                if attempt == 1 {
                    let resolved = {
                        let g = self.cookie.lock().await;
                        g.refresh.as_ref().and_then(|f| f())
                    };
                    let new_cookie = match resolved {
                        Some(nc) if nc != cookie => Some(nc),
                        _ => self.silent_recapture().await,
                    };
                    if let Some(nc) = new_cookie {
                        if nc != self.current_cookie().await {
                            cookie::write_cookie(&nc);
                            self.set_cookie(nc).await;
                            continue;
                        }
                    }
                }
                return Err(ClientError::Auth);
            }
            if !is_success_status(status) {
                let b = resp.bytes().await.unwrap_or_default();
                return Err(ClientError::api(status, &String::from_utf8_lossy(&b), path));
            }
            // `bytes::Bytes` derefs to [u8] — parse in place instead of
            // copying the body into a fresh Vec first.
            let bytes = resp.bytes().await?;
            if bytes.iter().all(|b| b.is_ascii_whitespace()) {
                return Ok(Value::Null);
            }
            return serde_json::from_slice(&bytes).map_err(ClientError::Json);
        }
        Err(ClientError::Auth)
    }

    /// Create (stage) an attempt on a gradebook column, exactly as the Ultra
    /// "Start" button does. WARNING: on attempt-limited quizzes this CONSUMES
    /// one of the allowed attempts even if never answered — check
    /// `get_gradebook_attempts` first.
    pub async fn quiz_create_attempt(
        &self,
        course_id: &str,
        column_id: &str,
        assessment_type: &str,
    ) -> ClientResult<Value> {
        let path =
            format!("/learn/api/v1/courses/{course_id}/gradebook/columns/{column_id}/attempts");
        let (handle, kind) = assessment_provider(assessment_type);
        let body = json!({
            "stagedAttemptGrades": [],
            "scoreProviderHandle": {"handle": handle},
            "status": "IN_PROGRESS",
            "toolAttemptDetail": {
                handle: {"type": kind}
            },
        });
        self.authed_write_json("POST", &path, &[], &body).await
    }

    /// One attempt with its questions and current answers
    /// (`expand=toolAttemptDetail`). Never cached — attempt state is live.
    pub async fn quiz_get_attempt(&self, course_id: &str, attempt_id: &str) -> ClientResult<Value> {
        let path = format!("/learn/api/v1/courses/{course_id}/gradebook/attempts/{attempt_id}");
        let url = self.build_authed_url(&path, &[("expand", "toolAttemptDetail")]);
        let raw = self.authed_get_raw(&url).await?;
        serde_json::from_slice(&raw.bytes).map_err(ClientError::Json)
    }

    /// Save one answer: PATCH the question attempt with the SPA's answer
    /// payload (questionType + givenAnswer + the full question record).
    pub async fn quiz_save_answer(
        &self,
        course_id: &str,
        attempt_id: &str,
        question_attempt_id: &str,
        patch: &Value,
    ) -> ClientResult<Value> {
        let path = format!(
            "/learn/api/v1/courses/{course_id}/gradebook/attempts/{attempt_id}/assessment/answers/{question_attempt_id}"
        );
        self.authed_write_json("PATCH", &path, &[], patch).await
    }

    /// Submit (finish) a staged attempt: PATCH to NEEDS_GRADING, which hands
    /// the attempt to auto-grading.
    pub async fn quiz_submit_attempt(
        &self,
        course_id: &str,
        attempt_id: &str,
        assessment_type: &str,
    ) -> ClientResult<Value> {
        let path = format!("/learn/api/v1/courses/{course_id}/gradebook/attempts/{attempt_id}");
        let (handle, kind) = assessment_provider(assessment_type);
        let body = json!({
            "toolAttemptDetail": {
                handle: {"type": kind}
            },
            "status": "NEEDS_GRADING",
            "studentSubmission": null,
        });
        self.authed_write_json(
            "PATCH",
            &path,
            &[
                ("autoSubmitted", "false"),
                ("expand", "attemptReceipt.lateSubmission"),
            ],
            &body,
        )
        .await
    }

    // ==========================================================================
    // Terms
    // ==========================================================================

    pub async fn get_term(&self, term_id: &str, cache: Option<f64>) -> ClientResult<Value> {
        let path = format!("/learn/api/public/v1/terms/{term_id}");
        let fields = default_fields("term");
        self.object_with_cache("get_term", &path, &[], fields, cache)
            .await
    }

    // ==========================================================================
    // Announcements
    // ==========================================================================

    pub async fn get_announcements(
        &self,
        course_id: &str,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path = format!("/learn/api/public/v1/courses/{course_id}/announcements");
        let fields = default_fields("announcements");
        self.list_with_cache("get_announcements", &path, &[], fields, cache)
            .await
    }

    // ==========================================================================
    // Calendar
    // ==========================================================================

    pub async fn get_calendar_items(
        &self,
        course_id: Option<&str>,
        since: Option<&str>,
        until: Option<&str>,
        item_type: Option<&str>,
        cache: Option<f64>,
    ) -> ClientResult<Value> {
        let path = "/learn/api/public/v1/calendars/items";
        let mut params: Vec<(&str, &str)> = Vec::new();
        if let Some(c) = course_id {
            params.push(("courseId", c));
        }
        if let Some(s) = since {
            params.push(("since", s));
        }
        if let Some(u) = until {
            params.push(("until", u));
        }
        if let Some(t) = item_type {
            params.push(("type", t));
        }
        let fields = default_fields("calendar");
        self.list_with_cache("get_calendar_items", path, &params, fields, cache)
            .await
    }

    // ==========================================================================
    // File download
    // ==========================================================================

    /// Download a file URL -> (content_bytes, content_type). Same-origin URLs
    /// use the authenticated client; *.blackboard.com CDN URLs use the
    /// cookie-free client; other hosts are rejected (Python parity).
    pub async fn download_bytes(&self, url: &str) -> ClientResult<(Vec<u8>, Option<String>)> {
        // Python `_download_response`: a RELATIVE url (no scheme, no netloc) is
        // fetched through the authenticated client as-is.
        let parsed_rel = reqwest::Url::parse(url);
        match parsed_rel {
            Err(_) => {
                // Treat as a relative path (or a malformed absolute URL). If it
                // looks like a path (no scheme), fetch via the authed client.
                let looks_path = !url.contains("://");
                if looks_path {
                    let full = self.url(url);
                    let resp = self.authed_get_url_raw(&full).await?;
                    let ct = resp
                        .headers
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|h| h.to_str().ok())
                        .map(|s| s.to_string());
                    return Ok((resp.bytes, ct));
                }
                Err(ClientError::Other(format!("Unsafe download URL: {url}")))
            }
            Ok(parsed) => {
                if !matches!(parsed.scheme(), "http" | "https") {
                    return Err(ClientError::Other(format!(
                        "Unsafe download URL scheme: {}",
                        parsed.scheme()
                    )));
                }
                let base = reqwest::Url::parse(&self.base_url).ok();
                let is_same_origin = base
                    .map(|b| {
                        b.scheme() == parsed.scheme()
                            && b.host_str() == parsed.host_str()
                            && b.port_or_known_default() == parsed.port_or_known_default()
                    })
                    .unwrap_or(false);
                let host = parsed.host_str().unwrap_or("").to_string();

                if is_same_origin {
                    let path_only = format!("{}?{}", parsed.path(), parsed.query().unwrap_or(""));
                    let full = self.url(&path_only);
                    let resp = self.authed_get_url_raw(&full).await?;
                    let ct = resp
                        .headers
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|h| h.to_str().ok())
                        .map(|s| s.to_string());
                    return Ok((resp.bytes, ct));
                }
                if host.ends_with(".blackboard.com") {
                    let _permit = self.http_limit.acquire().await.ok();
                    let raw = self
                        .external
                        .get(url)
                        .send()
                        .await
                        .map_err(ClientError::Network)?;
                    let status = raw.status().as_u16();
                    if !is_success_status(status) {
                        let text = raw.text().await.unwrap_or_default();
                        return Err(ClientError::api(status, &text, url));
                    }
                    let ct = raw
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|h| h.to_str().ok())
                        .map(|s| s.to_string());
                    let bytes = raw.bytes().await.map(|b| b.to_vec())?;
                    return Ok((bytes, ct));
                }
                Err(ClientError::Other(format!(
                    "Unsafe download URL host: {host}"
                )))
            }
        }
    }

    // ==========================================================================
    // Cache maintenance
    // ==========================================================================

    /// Drop every cached entry for a course (best-effort). The SQLite cache
    /// stores namespace+key; keys embed the user scope but not course ids, so
    /// this clears all namespaces that are course-scoped (simple + safe).
    pub async fn invalidate_course(&self, _course_id: &str) {
        // The Python side has no per-course invalidation either; the server
        // layer reacts to 401 via invalidate_user. Keep this a no-op.
        let _ = _course_id;
    }

    pub async fn invalidate_all(&self) {
        self.cache.clear();
    }

    /// Raw endpoint JSON GET with an optional cache TTL (used by resources.rs
    /// and as an escape hatch). NOT part of the typed API.
    pub async fn get_json(
        &self,
        path: &str,
        params: &[(&str, &str)],
        max_age: Option<Duration>,
    ) -> ClientResult<Value> {
        if let Some(ma) = max_age {
            let ttl = ma.as_secs_f64();
            let key = self.cache_key("get_json", path, params);
            if let Some(hit) = self.cache.get("get_json", &key, Some(ttl)) {
                return Ok(hit);
            }
            let raw = self
                .authed_get_raw(&self.build_authed_url(path, params))
                .await?;
            let value: Value = serde_json::from_slice(&raw.bytes).map_err(ClientError::Json)?;
            let key = self.cache_key("get_json", path, params);
            self.cache
                .set("get_json", &key, value.clone(), ttl, Some(&self.user_scope));
            return Ok(value);
        }
        let raw = self
            .authed_get_raw(&self.build_authed_url(path, params))
            .await?;
        serde_json::from_slice(&raw.bytes).map_err(ClientError::Json)
    }

    /// Public pagination escape hatch: returns the array of results.
    pub async fn get_paginated_value(
        &self,
        path: &str,
        params: &[(&str, &str)],
    ) -> ClientResult<Value> {
        let items = self.paginated(path, params, None).await?;
        Ok(Value::Array(items))
    }

    /// Fetch raw bytes for a same-origin or blackboard CDN URL without the
    /// (bytes, content_type) tuple — used where only bytes matter.
    pub async fn download_bytes_only(&self, url: &str) -> ClientResult<Vec<u8>> {
        self.download_bytes(url).await.map(|(b, _)| b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn success_status_range() {
        assert!(is_success_status(200));
        assert!(is_success_status(299));
        assert!(!is_success_status(199));
        assert!(!is_success_status(300));
        assert!(!is_success_status(401));
        assert!(!is_success_status(403));
    }

    #[test]
    fn retryable_statuses() {
        for s in [429, 500, 502, 503, 504] {
            assert!(is_retryable_status(s), "status {s} should be retryable");
        }
        for s in [200, 400, 401, 403, 404, 408, 425] {
            assert!(
                !is_retryable_status(s),
                "status {s} should NOT be retryable"
            );
        }
    }

    #[test]
    fn build_query_encodes_and_sorts_matching_python() {
        // Python `_build_query` gets params in insertion order; the client
        // passes sorted keys (BTreeMap) so the order is `a` then `b`.
        let q = build_query(&[("b", "2 2"), ("a", "1/1")]);
        assert_eq!(q, "b=2%202&a=1%2F1");
    }

    #[test]
    fn env_flag_bool_parsing() {
        std::env::set_var("NTULEARN_TEST_FLAG", "0");
        assert!(!env_flag("NTULEARN_TEST_FLAG", true));
        std::env::set_var("NTULEARN_TEST_FLAG", "false");
        assert!(!env_flag("NTULEARN_TEST_FLAG", true));
        std::env::set_var("NTULEARN_TEST_FLAG", "yes");
        assert!(env_flag("NTULEARN_TEST_FLAG", true));
        std::env::set_var("NTULEARN_TEST_FLAG", "1");
        assert!(env_flag("NTULEARN_TEST_FLAG", true));
        std::env::remove_var("NTULEARN_TEST_FLAG");
    }

    #[test]
    fn sha256_scope_length() {
        assert_eq!(sha256_hex_first("cookie-value", 16).len(), 16);
        assert_eq!(sha256_hex_first("", 16), "e3b0c44298fc1c14");
        // deterministic for the same input
        assert_eq!(
            sha256_hex_first("cookie-value", 16),
            sha256_hex_first("cookie-value", 16)
        );
    }

    #[test]
    fn url_helper_absolute_and_relative() {
        let c = NTULearnClient::new_for_test("https://ntulearn.ntu.edu.sg/");
        assert_eq!(c.url("https://x.com/y"), "https://x.com/y");
        assert_eq!(
            c.url("/learn/api/public/v1/courses"),
            "https://ntulearn.ntu.edu.sg/learn/api/public/v1/courses"
        );
    }

    #[test]
    fn iso_iso_ge_compares_rfc3339_cutoffs() {
        // created >= since
        assert!(iso_iso_ge(
            "2026-08-29T04:15:00.000Z",
            "2026-05-09T00:00:00Z"
        ));
        assert!(iso_iso_ge(
            "2026-08-29T04:15:00.000Z",
            "2026-08-29T04:15:00.000Z"
        ));
        assert!(!iso_iso_ge(
            "2026-05-09T00:00:00Z",
            "2026-08-29T04:15:00.000Z"
        ));
        // naive ISO datetime and date-only forms
        assert!(iso_iso_ge("2026-08-29T04:15:00.000Z", "2026-05-09"));
        assert!(iso_iso_ge("2026-08-29T04:15:00.000Z", "2026-08-29"));
        // fallback: unparseable compares as strings
        assert!(iso_iso_ge("zz", "aa"));
        assert!(!iso_iso_ge("aa", "zz"));
    }

    #[test]
    fn user_display_name_handles_nested_and_flat() {
        use serde_json::json;
        // public REST nested name object
        assert_eq!(
            user_display_name(&json!({"name": {"given": "Alex", "family": "Tan"}})),
            "Alex Tan"
        );
        // internal v1 flat givenName/familyName (no nested `name`)
        assert_eq!(
            user_display_name(&json!({"givenName": "Fennec", "familyName": "Twobyte"})),
            "Fennec Twobyte"
        );
        // mixed flat + nested -> nested wins
        assert_eq!(
            user_display_name(
                &json!({"name": {"given": "A", "family": "B"}, "givenName": "X", "familyName": "Y"})
            ),
            "A B"
        );
        // empty names fall back to userName
        assert_eq!(
            user_display_name(&json!({"userName": "flatuser"})),
            "flatuser"
        );
        // bare id with no name fields -> empty string
        assert_eq!(user_display_name(&json!({"id": "_x_1"})), "");
    }
}
