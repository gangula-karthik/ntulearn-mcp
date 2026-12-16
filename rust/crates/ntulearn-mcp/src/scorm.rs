//! SCORM/AICC completion for Rustici-engine content (the Library-style
//! e-learning modules).
//!
//! NTULearn hosts SCORM packages in a Rustici SCORM Engine deployment. A
//! package's gradebook column is driven by AICC tracking: the player posts
//! `command=PutParam` to `ProcessAiccRequest.jsp` with the registration's
//! session id, and the gradebook updates within seconds. That is exactly
//! what this module replays — the same launch chain the browser player
//! runs, minus the content walk:
//!
//! 1. GET  `{engine}/delivery?action=launchPackage&content_id=…&course_id=…`
//!    → HTML page with the `launchForm` (action + hidden inputs).
//! 2. POST the form fields → lands on `defaultui/player/modern.html?{query}`.
//! 3. GET  `{engine}/PlayerConfiguration.jsp?{query minus playerConfUrl,
//!    plus player=modern}` → the player's JS config, which carries
//!    `RSCP_CFG.aiccResultsPage` (the full ProcessAiccRequest.jsp URL) and
//!    the registration GUIDs; the LAST quoted GUID is the AICC session id.
//! 4. POST `command=GetParam` (read) to confirm the session, then
//!    `command=PutParam` with `[Core] Lesson_Status=C / Score=… / Time=…`.
//!
//! The session id is persistent per registration, so a dry run that stops
//! after GetParam leaves no trace beyond the launch itself (which the
//! engine records as an access either way).
//!
//! Every request carries only the BbRouter cookie, and only to the NTULearn
//! origin (the engine runs on the same host).

use serde_json::{json, Value};

use crate::AppState;

/// Default Rustici engine path on this NTULearn deployment. The hash suffix
/// is deployment-specific; overridable via the tool's `engine_path` arg.
pub const DEFAULT_ENGINE_PATH: &str = "webapps/scor-scormengine-BB5dcb73f79ba4c";

/// A resolved AICC endpoint: where PutParam goes and with which session.
pub struct AiccTarget {
    pub aicc_url: String,
    pub session_id: String,
    /// Registration identifier from the launch (e.g. `_6236459_1-_2304180_1`).
    pub registration: String,
}

/// Extract an attribute value from a tag string (`attr="value"`), tolerating
/// either quote style and any attribute order. Searches for `attr` followed
/// by `=` directly (no formatted needle allocation per call — this runs once
/// per hidden input in the launch form).
fn tag_attr(tag: &str, attr: &str) -> Option<String> {
    let mut from = 0usize;
    let idx = loop {
        let i = tag[from..].find(attr)? + from;
        if tag[i + attr.len()..].starts_with('=') {
            break i;
        }
        from = i + 1;
    };
    let rest = &tag[idx + attr.len() + 1..];
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let end = rest[1..].find(quote)? + 1;
    Some(rest[1..end].to_string())
}

/// The `launchForm` of the delivery page: (action, hidden input pairs).
pub(crate) fn parse_launch_form(html: &str) -> Result<(String, Vec<(String, String)>), String> {
    let form_start = html
        .find("<form id=\"launchForm\"")
        .ok_or("SCORM launch page has no launchForm — the content may not be a SCORM package")?;
    let form_end = html[form_start..]
        .find("</form>")
        .map(|i| form_start + i)
        .ok_or("SCORM launchForm is not closed")?;
    let form = &html[form_start..form_end];
    let action = tag_attr(&form[..form.find('>').unwrap_or(form.len())], "action")
        .ok_or("SCORM launchForm has no action attribute")?;
    let mut fields = Vec::with_capacity(4);
    let mut rest = form;
    while let Some(idx) = rest.find("<input") {
        rest = &rest[idx..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        rest = &rest[end..];
        let (Some(name), Some(value)) = (tag_attr(tag, "name"), tag_attr(tag, "value")) else {
            continue;
        };
        fields.push((name, value));
    }
    if fields.is_empty() {
        return Err("SCORM launchForm has no input fields".to_string());
    }
    Ok((action, fields))
}

/// The last single-quoted GUID in the PlayerConfiguration JS — the AICC
/// session id for this registration.
pub(crate) fn last_quoted_guid(text: &str) -> Option<String> {
    // Track the byte range of the last match and allocate only that one
    // GUID at the end, instead of a String per candidate. Byte-wise checks
    // are equivalent here: hex digits and '-' are ASCII, and ASCII bytes
    // never occur inside a multi-byte UTF-8 sequence.
    let mut found: Option<(usize, usize)> = None;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 37 < bytes.len() {
        if bytes[i] == b'\'' {
            // candidate: 36 chars of hex/dash then a closing quote
            let seg = &bytes[i + 1..i + 37];
            let valid = seg
                .iter()
                .enumerate()
                .all(|(p, &b)| {
                    if matches!(p, 8 | 13 | 18 | 23) {
                        b == b'-'
                    } else {
                        b.is_ascii_hexdigit()
                    }
                });
            if valid && bytes[i + 37] == b'\'' {
                found = Some((i + 1, i + 37));
                i += 38;
                continue;
            }
        }
        i += 1;
    }
    found.map(|(s, e)| text[s..e].to_string())
}

/// Process-lifetime HTTP client (same rationale as fbf::shared_api_client):
/// a per-call client throws the connection pool away with every tool call,
/// so each request in the AICC chain paid a cold TCP+TLS handshake to the
/// same host — five handshakes per `complete`. A shared pool handshakes once
/// and keeps the connection warm both across the chain and between tool
/// calls. Client is an Arc handle, so cloning is free.
fn shared_http_client() -> Result<reqwest::Client, String> {
    static SHARED: std::sync::OnceLock<Result<reqwest::Client, String>> =
        std::sync::OnceLock::new();
    match SHARED.get_or_init(|| {
        reqwest::Client::builder()
            .build()
            .map_err(|e| format!("SCORM: reqwest client build failed: {e}"))
    }) {
        Ok(client) => Ok(client.clone()),
        Err(e) => Err(e.clone()),
    }
}

/// Run the launch chain (steps 1–3) and resolve the AICC endpoint + session
/// id for one SCORM content item. All requests are reads. The caller supplies
/// the shared client and the session cookie so a full `complete` fetches the
/// cookie exactly once.
pub async fn resolve(
    state: &AppState,
    http: &reqwest::Client,
    cookie: &str,
    engine_path: &str,
    course_id: &str,
    content_id: &str,
) -> Result<AiccTarget, String> {
    if cookie.is_empty() {
        return Err(
            "Not logged in to NTULearn (no BbRouter session cookie). Call the ntulearn_login \
             tool, then retry."
                .to_string(),
        );
    }
    let base = state.client.base_url().trim_end_matches('/');
    let engine = format!("{base}/{engine_path}");

    // Step 1: the delivery page with the launch form.
    let launch_url = format!(
        "{engine}/delivery?action=launchPackage&content_id={content_id}&course_id={course_id}"
    );
    let page = http
        .get(&launch_url)
        .header("Cookie", format!("BbRouter={cookie}"))
        .send()
        .await
        .map_err(|e| format!("SCORM launch request failed: {e}"))?;
    let status = page.status().as_u16();
    if status == 401 || status == 403 {
        return Err(format!(
            "SCORM launch returned HTTP {status} — the NTULearn session expired. Call \
             ntulearn_login and retry."
        ));
    }
    if status != 200 {
        return Err(format!(
            "SCORM launch returned HTTP {status} for content {content_id} — check the \
             content_id (ntulearn_get_course_contents) and that the item is a SCORM package."
        ));
    }
    let html = page.text().await.unwrap_or_default();
    let (action, fields) = parse_launch_form(&html)?;
    let registration = fields
        .iter()
        .find(|(k, _)| k == "registration")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();

    // Step 2: submit the form; the redirect chain lands on modern.html.
    let landing = http
        .post(format!("{engine}/{action}"))
        .header("Cookie", format!("BbRouter={cookie}"))
        .form(&fields)
        .send()
        .await
        .map_err(|e| format!("SCORM launch form POST failed: {e}"))?;
    if !landing.status().is_success() {
        return Err(format!(
            "SCORM launch form POST returned HTTP {}",
            landing.status().as_u16()
        ));
    }
    let final_url = landing.url().to_string();
    let query = final_url
        .split_once('?')
        .map(|(_, q)| q.to_string())
        .ok_or("SCORM player landing URL has no query string")?;

    // Step 3: PlayerConfiguration — drop playerConfUrl, add player=modern
    // (the pair the real player requests).
    let mut params: Vec<(String, String)> = Vec::new();
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if k != "playerConfUrl" && k != "player" {
            params.push((k.to_string(), v.to_string()));
        }
    }
    params.push(("player".to_string(), "modern".to_string()));
    let pc_query = crate::client::encode_query(&params);
    let pc = http
        .get(format!("{engine}/PlayerConfiguration.jsp?{pc_query}"))
        .header("Cookie", format!("BbRouter={cookie}"))
        .send()
        .await
        .map_err(|e| format!("SCORM PlayerConfiguration request failed: {e}"))?;
    if !pc.status().is_success() {
        return Err(format!(
            "SCORM PlayerConfiguration returned HTTP {}",
            pc.status().as_u16()
        ));
    }
    let cfg = pc.text().await.unwrap_or_default();
    let aicc_url = cfg
        .find("RSCP_CFG.aiccResultsPage")
        .and_then(|i| cfg[i..].find('\'').map(|j| i + j))
        .and_then(|start| {
            let rest = &cfg[start + 1..];
            rest.find('\'').map(|end| rest[..end].to_string())
        })
        .ok_or("SCORM PlayerConfiguration carries no aiccResultsPage URL")?;
    let session_id = last_quoted_guid(&cfg).ok_or(
        "SCORM PlayerConfiguration carries no session GUID — the registration could not be \
         resolved; the package may use a non-AICC tracking mode",
    )?;
    Ok(AiccTarget {
        aicc_url,
        session_id,
        registration,
    })
}

/// POST one AICC command (urlencoded form) and return the plain-text reply.
async fn aicc_post(
    http: &reqwest::Client,
    cookie: &str,
    aicc_url: &str,
    fields: &[(&str, &str)],
) -> Result<String, String> {
    let resp = http
        .post(aicc_url)
        .header("Cookie", format!("BbRouter={cookie}"))
        .form(fields)
        .send()
        .await
        .map_err(|e| format!("SCORM AICC request failed: {e}"))?;
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    if status != 200 {
        return Err(format!("SCORM AICC request returned HTTP {status}: {text}"));
    }
    Ok(text)
}

/// Mark one SCORM content item complete: launch → GetParam (read) → PutParam
/// (write). `dry_run = true` resolves everything and shows the exact PutParam
/// request without sending the completion.
pub async fn complete(
    state: &AppState,
    course_id: &str,
    content_id: &str,
    score: i64,
    lesson_status: &str,
    time: &str,
    engine_path: &str,
    dry_run: bool,
) -> Result<Value, String> {
    let cookie = state.client.current_cookie_value().await;
    if cookie.is_empty() {
        return Err(
            "Not logged in to NTULearn (no BbRouter session cookie). Call the ntulearn_login \
              tool, then retry."
                .to_string(),
        );
    }
    let http = shared_http_client()?;
    let target = resolve(state, &http, &cookie, engine_path, course_id, content_id).await?;

    // GetParam confirms the session and reports the current lesson state.
    let get_param = aicc_post(
        &http,
        &cookie,
        &target.aicc_url,
        &[
            ("command", "GetParam"),
            ("version", "4.0"),
            ("session_id", target.session_id.as_str()),
        ],
    )
    .await?;

    let aicc_data = format!(
        "[Core]\nLesson_Status={lesson_status}\nScore={score}\nTime={time}\n[Core_Lesson]\n"
    );
    if dry_run {
        return Ok(json!({
            "dryRun": true,
            "contentId": content_id,
            "registration": target.registration,
            "sessionId": target.session_id,
            "aiccUrl": target.aicc_url,
            "currentLessonStatus": get_param,
            "putParamForm": {
                "command": "PutParam",
                "version": "4.0",
                "session_id": target.session_id,
                "aicc_data": aicc_data,
            },
            "note": "dry run: launch + GetParam ran (reads), the completion was NOT sent",
        }));
    }

    let put_param = aicc_post(
        &http,
        &cookie,
        &target.aicc_url,
        &[
            ("command", "PutParam"),
            ("version", "4.0"),
            ("session_id", target.session_id.as_str()),
            ("aicc_data", aicc_data.as_str()),
        ],
    )
    .await?;
    let ok = put_param.contains("error=0");
    Ok(json!({
        "dryRun": false,
        "contentId": content_id,
        "registration": target.registration,
        "sessionId": target.session_id,
        "lessonStatus": lesson_status,
        "score": score,
        "putParamResponse": put_param,
        "success": ok,
        "note": if ok {
            "completion posted; the gradebook column updates within seconds (verify with ntulearn_get_gradebook)"
        } else {
            "PutParam returned an error — see putParamResponse"
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_attr_any_order_and_either_quote() {
        assert_eq!(
            tag_attr(r#"<input value="v" name="real">"# , "name").as_deref(),
            Some("real")
        );
        // An attribute name that merely contains the needle followed by a
        // non-'=' character is skipped, as with the original search.
        assert_eq!(
            tag_attr(r#"<input namesake="x" name="real">"# , "name").as_deref(),
            Some("real")
        );
        assert_eq!(tag_attr("<input value='v'>", "value").as_deref(), Some("v"));
        assert_eq!(tag_attr(r#"<input value="v">"# , "missing"), None);
    }

    #[test]
    fn last_quoted_guid_takes_final_valid_guid() {
        let js = "a='12345678-1234-1234-1234-123456789012',\
                  b='not-a-guid', c='aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee'";
        assert_eq!(
            last_quoted_guid(js).as_deref(),
            Some("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee")
        );
        assert_eq!(last_quoted_guid("no guids here"), None);
        // Dash positions are enforced, not just hex-looking text.
        assert_eq!(
            last_quoted_guid("'12345678123412341234123456789012'"),
            None
        );
    }
}
