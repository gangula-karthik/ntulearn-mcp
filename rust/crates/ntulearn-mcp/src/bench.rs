//! `ntulearn-mcp selfbench` — built-in performance harness.
//!
//! Defines the metrics this project hill-climbs on:
//!
//!   * **Token efficiency** — estimated as `chars / 4` (the standard
//!     approximation for tokenizer throughput). Measured for:
//!       - discovery: MCP `tools/list` payload (injected into agent context
//!         every turn) vs the CLI `help` text (read on demand, once)
//!       - task output: the MCP pretty-JSON render vs CLI compact TSV vs
//!         CLI `--json` (compact JSON), over a fixture suite
//!   * **Task latency** — end-to-end dispatch wall time against a local mock
//!     Blackboard API (fixed 25 ms per-request latency, empty SQLite cache =
//!     cold), plus process spawn overhead
//!   * **Concurrency** — the same command suite run sequentially vs through
//!     the concurrent `multi` path
//!   * **Quiz/SCORM paths** — attempt-distill CPU + question-sheet token
//!     size, the save-answers fan-out end-to-end against the mock (1 attempt
//!     GET + N per-answer PATCHes), and SCORM launch parsing
//!
//! Everything is self-contained: the mock server, fixtures, and timing live
//! here, so `selfbench` is reproducible on any machine with zero setup.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Requests served by the mock server (diagnostics for singleflight/concurrency).
static MOCK_REQUESTS: AtomicU64 = AtomicU64::new(0);
static MOCK_ENROLL: AtomicU64 = AtomicU64::new(0);
static MOCK_COURSE: AtomicU64 = AtomicU64::new(0);
static MOCK_OTHER: AtomicU64 = AtomicU64::new(0);
static MOCK_QUIZ_GET: AtomicU64 = AtomicU64::new(0);
static MOCK_QUIZ_PATCH: AtomicU64 = AtomicU64::new(0);

fn mock_requests() -> u64 {
    MOCK_REQUESTS.load(Ordering::Relaxed)
}

fn mock_breakdown() -> String {
    format!(
        "enrollments={} course-gets={} other={} quiz-gets={} answer-patches={}",
        MOCK_ENROLL.load(Ordering::Relaxed),
        MOCK_COURSE.load(Ordering::Relaxed),
        MOCK_OTHER.load(Ordering::Relaxed),
        MOCK_QUIZ_GET.load(Ordering::Relaxed),
        MOCK_QUIZ_PATCH.load(Ordering::Relaxed)
    )
}

use serde_json::{json, Value};

use crate::cli::{self, Invocation};

/// Simulated per-request RTT. Override with `NTULEARN_BENCH_RTT_MS`.
fn mock_latency_ms() -> u64 {
    std::env::var("NTULEARN_BENCH_RTT_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(25)
}

/// Enrolled-course count. Override with `NTULEARN_BENCH_COURSES` to measure
/// the real 44-course load instead of the 6-course smoke fixture.
fn mock_course_count() -> usize {
    std::env::var("NTULEARN_BENCH_COURSES")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(6)
}

fn est_tokens(chars: usize) -> usize {
    chars / 4
}

// ---------------------------------------------------------------------------
// Mock Blackboard API
// ---------------------------------------------------------------------------

/// Questions in the quiz fixture / answers in the save fan-out. Override
/// with `NTULEARN_BENCH_QUIZ_QS`.
fn quiz_question_count() -> usize {
    std::env::var("NTULEARN_BENCH_QUIZ_QS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(40)
}

/// A synthetic `expand=toolAttemptDetail` attempt payload with `n`
/// questions — shape-matched to what the Ultra API returns: HTML-flavored
/// question/answer text, current givenAnswer, automatedFeedback, every
/// 4th question an Essay. Status stays IN_PROGRESS so save-answers runs.
fn fixture_attempt(n: usize) -> Value {
    let question_attempts: Vec<Value> = (1..=n)
        .map(|i| {
            let answers: Vec<Value> = (0..4)
                .map(|k| {
                    json!({
                        "id": format!("_qa{i}a{k}_1"),
                        "answerText": {"rawText": format!(
                            "<p>Choice {k} for question {i}, padded with realistic wording \
                             so the text fields are not trivially small.</p>"
                        )},
                    })
                })
                .collect();
            json!({
                "id": format!("_qa{i}_1"),
                "questionId": format!("_q{i}_1"),
                "visibleQuestionNumber": i,
                "questionType": if i % 4 == 0 { "Essay" } else { "Multiple Choice" },
                "givenAnswer": if i % 3 == 0 {
                    json!([false, true, false, false])
                } else {
                    Value::Null
                },
                "automatedFeedback": {"rawText": format!(
                    "<p>Feedback for question {i}: revisit the lecture notes.</p>"
                )},
                "question": {
                    "id": format!("_q{i}_1"),
                    "points": 2,
                    "questionText": {"rawText": format!(
                        "<p>Question {i}: which statement about topic {i} is correct? \
                         Padded to a realistic length with html markup.</p>"
                    )},
                    "answerSelectionLimit": 1,
                    "answers": answers,
                },
            })
        })
        .collect();
    json!({
        "id": "_34000001_1",
        "status": "IN_PROGRESS",
        "displayGrade": {"score": Value::Null, "grade": Value::Null},
        "toolAttemptDetail": {
            "resource/x-bb-assessment": {
                "possiblePoints": n * 2,
                "timeLimitSeconds": 3600,
                "questionAttempts": question_attempts,
            }
        },
    })
}

fn fixture_courses() -> Vec<Value> {
    (1..=mock_course_count())
        .map(|n| {
            json!({
                "id": format!("_{n}0000{n}_1"),
                "name": format!("SC200{n} Something Something Engineering ({n})"),
                "created": "2026-08-01T00:00:00Z",
                "organization": false,
                "ultraStatus": "Unavailable",
                "availability": { "available": "Yes" }
            })
        })
        .collect()
}

async fn mock_server() -> anyhow::Result<String> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = match listener.accept().await {
                Ok(s) => s,
                Err(_) => continue,
            };
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                // Read the full request: headers first, then Content-Length
                // bytes of body (answer PATCHes carry JSON bodies).
                let mut req_bytes: Vec<u8> = Vec::with_capacity(2048);
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    let n = match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => n,
                    };
                    req_bytes.extend_from_slice(&chunk[..n]);
                    if let Some(i) = req_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i;
                    }
                };
                let head = String::from_utf8_lossy(&req_bytes[..header_end]).to_string();
                let content_length = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            v.trim().parse::<usize>().ok()
                        } else {
                            None
                        }
                    })
                    .unwrap_or(0);
                let total = header_end + 4 + content_length;
                while req_bytes.len() < total {
                    let n = match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    req_bytes.extend_from_slice(&chunk[..n]);
                }
                let req = String::from_utf8_lossy(&req_bytes).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                MOCK_REQUESTS.fetch_add(1, Ordering::Relaxed);
                if std::env::var("NTULEARN_BENCH_TRACE").is_ok() {
                    eprintln!("[mock] GET {path}");
                }
                if path.contains("users/me/courses") {
                    MOCK_ENROLL.fetch_add(1, Ordering::Relaxed);
                } else if path.starts_with("/learn/api/public/v1/courses/")
                    && path
                        .trim_start_matches("/learn/api/public/v1/courses/")
                        .split('?')
                        .next()
                        .unwrap_or("")
                        .split('/')
                        .count()
                        == 1
                {
                    MOCK_COURSE.fetch_add(1, Ordering::Relaxed);
                } else {
                    MOCK_OTHER.fetch_add(1, Ordering::Relaxed);
                }
                // Simulated network RTT.
                tokio::time::sleep(Duration::from_millis(mock_latency_ms())).await;

                let body = if path.starts_with("/learn/api/public/v1/users/me/courses") {
                    let expanded = path.contains("expand=course");
                    let results: Vec<Value> = fixture_courses()
                        .iter()
                        .map(|c| {
                            let mut row = json!({
                                "courseId": c["id"],
                                "role": "S",
                                "lastAccessed": format!("2026-09-0{}T12:00:00Z", 1 + rand_digit(&path)),
                                "availability": {"available": "Yes"}
                            });
                            if expanded {
                                row["course"] = json!({"id": c["id"], "name": c["name"]});
                            }
                            row
                        })
                        .collect();
                    serde_json::to_string(&json!({"results": results, "paging": {}})).unwrap()
                } else if let Some(cid) = path
                    .strip_prefix("/learn/api/public/v1/courses/")
                    .map(|p| p.split('?').next().unwrap_or(p))
                {
                    if cid.contains("/contents") {
                        let course_part = cid.split('/').next().unwrap_or(cid);
                        if cid.contains("/children") {
                            let folder_id = cid
                                .trim_end_matches("/children")
                                .rsplit('/')
                                .next()
                                .unwrap_or("_w");
                            if folder_id.contains("_m") {
                                // 5 files under every module folder.
                                let results: Vec<Value> = (1..=5)
                                    .map(|k| {
                                        json!({
                                            "id": format!("{folder_id}_f{k}"),
                                            "title": format!("Lecture {k} slides"),
                                            "contentHandler": {"id": "resource/x-bb-file"},
                                            "hasChildren": false,
                                            "modified": "2026-09-20T02:00:00Z",
                                            "parentId": folder_id,
                                        })
                                    })
                                    .collect();
                                serde_json::to_string(&json!({"results": results, "paging": {}}))
                                    .unwrap()
                            } else {
                                // 5 module folders under every week folder.
                                let results: Vec<Value> = (1..=5)
                                    .map(|k| {
                                        json!({
                                            "id": format!("{folder_id}_m{k}"),
                                            "title": format!("Module {k}"),
                                            "contentHandler": {"id": "resource/x-bb-folder"},
                                            "hasChildren": true,
                                            "modified": "2026-09-19T02:00:00Z",
                                            "parentId": folder_id,
                                        })
                                    })
                                    .collect();
                                serde_json::to_string(&json!({"results": results, "paging": {}}))
                                    .unwrap()
                            }
                        } else {
                            // 13 week folders at the root.
                            let results: Vec<Value> = (1..=13)
                                .map(|k| {
                                    json!({
                                        "id": format!("{course_part}_w{k}"),
                                        "title": format!("Week {k}"),
                                        "contentHandler": {"id": "resource/x-bb-folder"},
                                        "hasChildren": true,
                                        "modified": "2026-09-18T02:00:00Z",
                                    })
                                })
                                .collect();
                            serde_json::to_string(&json!({"results": results, "paging": {}}))
                                .unwrap()
                        }
                    } else if cid.contains("/announcements") {
                        let course_id = cid.split('/').next().unwrap_or(cid);
                        let results = vec![
                            json!({"id": "_90001_1", "title": "Week 8 lab moved to Lab 3-14", "body": "Please note...", "created": "2026-09-20T02:00:00Z", "courseId": course_id}),
                            json!({"id": "_90002_1", "title": "Assignment 2 released", "body": "Deadline...", "created": "2026-09-19T05:30:00Z", "courseId": course_id}),
                        ];
                        serde_json::to_string(&json!({"results": results, "paging": {}})).unwrap()
                    } else if cid.contains('/') {
                        // Any other course sub-resource: empty list.
                        serde_json::to_string(&json!({"results": [], "paging": {}})).unwrap()
                    } else {
                        let mut courses = fixture_courses();
                        let pick = courses
                            .iter()
                            .find(|c| c["id"].as_str().map(|s| s == cid).unwrap_or(false))
                            .cloned()
                            .unwrap_or_else(|| json!({"id": cid, "name": cid, "availability": {"available": "Yes"}}));
                        let _ = &mut courses;
                        serde_json::to_string(&pick).unwrap()
                    }
                } else if path.starts_with("/learn/api/v1/") {
                    // Quiz/assessment endpoints on the internal Ultra API.
                    if path.contains("/assessment/answers/") {
                        // One per-answer PATCH (quiz_save_answer).
                        MOCK_QUIZ_PATCH.fetch_add(1, Ordering::Relaxed);
                        "{}".to_string()
                    } else {
                        // The attempt expand GET (quiz_get_attempt).
                        MOCK_QUIZ_GET.fetch_add(1, Ordering::Relaxed);
                        serde_json::to_string(&fixture_attempt(quiz_question_count())).unwrap()
                    }
                } else {
                    "{}".to_string()
                };

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    Ok(format!("http://{addr}"))
}

fn rand_digit(seed: &str) -> usize {
    (seed.len() % 5) + 1
}

// ---------------------------------------------------------------------------
// Fixture payloads (shape-matched to handler outputs)
// ---------------------------------------------------------------------------

fn suite_payloads() -> Vec<(&'static str, String, Value)> {
    let courses: Vec<Value> = fixture_courses()
        .iter()
        .enumerate()
        .map(|(i, c)| {
            json!({
                "courseId": c["id"],
                "title": c["name"],
                "available": "Yes",
                "lastAccessed": format!("2026-09-1{}T09:00:00Z", i)
            })
        })
        .collect();
    let contents: Vec<Value> = (1..=10)
        .map(|n| {
            json!({
                "id": format!("_{n}1234{n}_1"),
                "title": if n % 2 == 0 { format!("Week {n} Lecture Slides") } else { format!("Week {n} Folder") },
                "type": if n % 2 == 0 { "resource/x-bb-file" } else { "resource/x-bb-folder" },
                "hasChildren": n % 2 == 1,
                "parentId": Value::Null,
                "created": "2026-08-30T00:00:00Z",
                "modified": "2026-09-01T00:00:00Z",
                "description": "Long description that nobody asked for, padded to look realistic for measurement purposes."
            })
        })
        .collect();
    let announcements: Vec<Value> = (1..=5)
        .map(|n| {
            json!({
                "id": format!("_{n}77{n}_1"),
                "courseId": "_100001_1",
                "title": format!("Announcement number {n} about the upcoming tutorial"),
                "created": format!("2026-09-1{n}T08:00:00Z"),
                "body": "Body text which is moderately long and contains details about the announcement that the agent may or may not need to read in full."
            })
        })
        .collect();
    let columns: Vec<Value> = (1..=8)
        .map(|n| {
            json!({
                "courseId": "_100001_1",
                "id": format!("_col{n}_1"),
                "name": format!("Assessment {n}"),
                "score": Value::Null,
                "status": "Needs Grading",
                "dueDate": format!("2026-10-0{n}T23:59:00Z"),
                "pointsPossible": 100.0,
                "externalGrade": n == 8
            })
        })
        .collect();
    vec![
        (
            "courses",
            "courses".to_string(),
            json!({
                "courses": courses, "total": 6, "count": 6, "offset": 0, "limit": 50,
                "hasMore": false, "nextOffset": Value::Null
            }),
        ),
        (
            "contents",
            "contents _100001_1".to_string(),
            json!({
                "items": contents, "total": 10, "count": 10, "offset": 0, "limit": 50,
                "hasMore": false, "nextOffset": Value::Null
            }),
        ),
        (
            "announcements",
            "announcements --course-ids _100001_1".to_string(),
            json!({
                "announcements": announcements, "total": 5, "count": 5, "offset": 0, "limit": 50,
                "hasMore": false, "nextOffset": Value::Null
            }),
        ),
        (
            "grades",
            "grades --course-ids _100001_1".to_string(),
            json!({
                "columns": columns, "total": 8, "count": 8, "offset": 0, "limit": 50,
                "hasMore": false, "nextOffset": Value::Null
            }),
        ),
    ]
}

fn parse_invocation_or_panic(cmd: &str) -> Invocation {
    let toks: Vec<String> = cmd.split_whitespace().map(|s| s.to_string()).collect();
    cli::parse_invocation(&toks[0], &toks[1..]).expect("bench invocation")
}

// ---------------------------------------------------------------------------
// Bench driver
// ---------------------------------------------------------------------------

pub async fn run(verbose: bool) -> i32 {
    println!("ntulearn-mcp selfbench — token + latency benchmark");
    println!(
        "token estimate: chars/4 | mock RTT: {} ms/req | {} courses | cold SQLite cache\n",
        mock_latency_ms(),
        mock_course_count()
    );

    // ---- 1. Discovery cost: MCP schema injection vs CLI help -------------
    let mut tools: Vec<crate::mcp::Tool> =
        crate::registry::all().iter().map(|d| d.tool.clone()).collect();
    tools.push(crate::tools::login_tool());
    let mcp_catalog = serde_json::to_string(&json!({
        "tools": tools.iter().map(|t| json!({
            "name": t.name,
            "description": t.description,
            "inputSchema": t.input_schema,
        })).collect::<Vec<_>>()
    }))
    .unwrap_or_default();
    let help = cli::help_text();
    println!("[discovery] (injected/read per conversation)");
    println!(
        "  MCP tools/list payload : {:>7} chars ≈ {:>6} tok (every turn, all 26 tools)",
        mcp_catalog.len(),
        est_tokens(mcp_catalog.len())
    );
    println!(
        "  CLI `help` text        : {:>7} chars ≈ {:>6} tok (on demand, once)",
        help.len(),
        est_tokens(help.len())
    );
    println!(
        "  CLI discovery saving   : {:>6.1}x fewer tokens",
        mcp_catalog.len() as f64 / help.len() as f64
    );

    // ---- 2. Output cost: MCP pretty JSON vs CLI compact ------------------
    println!("\n[task output] fixture suite (4 representative payloads)");
    let mut mcp_total = 0usize;
    let mut cli_total = 0usize;
    let mut raw_total = 0usize;
    let mut toon_total = 0usize;
    for (name, cmd, payload) in suite_payloads() {
        let inv = parse_invocation_or_panic(&cmd);
        let mcp_pretty = serde_json::to_string_pretty(&payload).unwrap_or_default();
        let cli_compact = cli::render_compact(&inv, &payload);
        let cli_raw = serde_json::to_string(&payload).unwrap_or_default();
        let toon = crate::toon::encode(&payload);
        mcp_total += mcp_pretty.len();
        cli_total += cli_compact.len();
        raw_total += cli_raw.len();
        toon_total += toon.len();
        if verbose {
            println!("  {name:<14} mcp-json {:>6} ch | cli-tsv {:>6} ch | cli-json {:>6} ch | toon {:>6} ch", mcp_pretty.len(), cli_compact.len(), cli_raw.len(), toon.len());
        }
    }
    println!(
        "  MCP json (pretty) total : {:>6} chars ≈ {:>5} tok",
        mcp_total,
        est_tokens(mcp_total)
    );
    println!(
        "  MCP/CLI toon total      : {:>6} chars ≈ {:>5} tok",
        toon_total,
        est_tokens(toon_total)
    );
    println!(
        "  CLI --json total        : {:>6} chars ≈ {:>5} tok",
        raw_total,
        est_tokens(raw_total)
    );
    println!(
        "  CLI compact TSV total   : {:>6} chars ≈ {:>5} tok",
        cli_total,
        est_tokens(cli_total)
    );
    println!(
        "  compact vs MCP json     : {:>5.1}x smaller",
        mcp_total as f64 / cli_total.max(1) as f64
    );
    println!(
        "  toon vs MCP json        : {:>5.1}x smaller",
        mcp_total as f64 / toon_total.max(1) as f64
    );
    println!(
        "  note: chars/4 underestimates dense JSON by ~25%; measured with\n       tiktoken o200k_base the TOON saving is 40% on this suite (52% on large\n       uniform lists) — see README \"TOON output\" for the full table"
    );

    // ---- 3. Latency against the local mock API ---------------------------
    let base_url = match mock_server().await {
        Ok(u) => u,
        Err(e) => {
            eprintln!("mock server failed: {e}");
            return 1;
        }
    };

    // Isolated temp cache dir so every timed run is cold.
    let cache_root = std::env::temp_dir().join(format!(
        "ntulearn-bench-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    ));
    std::fs::create_dir_all(&cache_root).ok();

    let build_cold_state = || async {
        let dir = cache_root.join(format!(
            "c{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).ok();
        std::env::set_var("NTULEARN_CACHE_DIR", &dir);
        std::env::set_var("NTULEARN_BASE_URL", &base_url);
        crate::build_state().await.expect("state")
    };

    println!(
        "\n[latency] end-to-end dispatch, cold cache, mock RTT {} ms",
        mock_latency_ms()
    );
    let inv = parse_invocation_or_panic("courses");
    let mut cold: Vec<Duration> = Vec::new();
    for run in 0..3 {
        let state = build_cold_state().await;
        let t0 = Instant::now();
        let out = cli::run_one(&state, &inv).await.expect("courses run");
        let dt = t0.elapsed();
        cold.push(dt);
        if verbose && run == 0 {
            println!("  courses output ({} chars):\n{}", out.len(), out);
        }
        println!("  courses cold run {}      : {:>7.1?}", run + 1, dt);
    }
    println!("  courses cold median     : {:>7.1?}", cold[1]);

    // Warm cache (same state, same command).
    let warm_state = build_cold_state().await;
    let _ = cli::run_one(&warm_state, &inv).await;
    let t0 = Instant::now();
    let _ = cli::run_one(&warm_state, &inv).await;
    println!("  courses warm (cached)   : {:>7.1?}", t0.elapsed());

    // ---- 3b. All-courses fan-out latency ----------------------------------
    // These commands fan out one request per enrolled course (announcements)
    // or four per course (whats_new digest). Bounded-concurrency fan-out
    // (handlers.rs) is what this section hill-climbs on.
    println!(
        "\n[fan-out] all-courses commands, cold cache, {} mock courses",
        mock_course_count()
    );
    for cmd in ["announcements", "whats_new"] {
        let inv = parse_invocation_or_panic(cmd);
        let mut dts: Vec<Duration> = Vec::new();
        let mut reqs = 0;
        for _ in 0..3 {
            let state = build_cold_state().await;
            let before = mock_requests();
            let t0 = Instant::now();
            let _ = cli::run_one(&state, &inv).await;
            dts.push(t0.elapsed());
            reqs = mock_requests() - before;
        }
        println!(
            "  {cmd:<14} cold median: {:>7.1?}  ({reqs} HTTP reqs)",
            dts[1]
        );
    }

    // ---- 3c. Content-tree walk -------------------------------------------
    // 13 week folders, 5 files each. The old sequential DFS paid one RTT per
    // folder (~14 waves); the level-parallel walk pays one per level (3).
    println!("\n[tree] content tree walk, cold cache (13 weeks x 5 modules x 5 files)");
    for cmd in ["tree --course-id _100001_1 --max-depth 5"] {
        let inv = parse_invocation_or_panic(cmd);
        let mut dts: Vec<Duration> = Vec::new();
        let mut reqs = 0;
        for _ in 0..3 {
            let state = build_cold_state().await;
            let before = mock_requests();
            let t0 = Instant::now();
            let _ = cli::run_one(&state, &inv).await.expect("tree run");
            dts.push(t0.elapsed());
            reqs = mock_requests() - before;
        }
        // Compact rendering only shows the top level, so check the payload.
        let check_state = build_cold_state().await;
        let payload = crate::handlers::dispatch_value(&check_state, "get_content_tree", &inv.args)
            .await
            .expect("tree payload");
        let total = payload
            .get("totalNodes")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        println!(
            "  {cmd:<40} cold median: {:>7.1?}  ({total} nodes, {reqs} HTTP reqs)",
            dts[1]
        );
        assert_eq!(total, 403, "tree walk missed nodes (expected 13+65+325)");
    }

    // ---- 3d. Quiz/SCORM tool paths ----------------------------------------
    // The ruler for quiz/SCORM hillclimbs: distill CPU, question-sheet
    // token size, the save-answers fan-out end-to-end (1 attempt GET +
    // N per-answer PATCHes through the client's concurrency machinery),
    // and SCORM launch parsing.
    println!("\n[quiz] attempt distill (60-question fixture, 200 iterations)");
    let att60 = fixture_attempt(60);
    let t0 = Instant::now();
    for _ in 0..200 {
        std::hint::black_box(crate::handlers::distill_attempt(std::hint::black_box(&att60)));
    }
    let distill_per = t0.elapsed() / 200;
    let sheet = crate::handlers::distill_attempt(&att60);
    let raw_chars = serde_json::to_string(&att60).unwrap_or_default().len();
    let sheet_chars = serde_json::to_string(&sheet).unwrap_or_default().len();
    println!("  distill 60 questions   : {:>7.1?}/iter", distill_per);
    println!(
        "  question sheet         : {:>7} chars ≈ {:>6} tok (raw expand {} ch — {:.1}x smaller)",
        sheet_chars,
        est_tokens(sheet_chars),
        raw_chars,
        raw_chars as f64 / sheet_chars as f64
    );

    println!("\n[quiz] scorm parse (launch form + player config, 200 iterations)");
    let launch_html = "<html><body><form id=\"launchForm\" action=\"delivery/PlayerLink.asp\" \
                       method=\"post\"><input type=\"hidden\" name=\"registration\" \
                       value=\"_6236459_1-_2304180_1\"/><input type=\"hidden\" \
                       name=\"packageId\" value=\"12345\"/><input type=\"hidden\" \
                       name=\"courseId\" value=\"_2716570_1\"/><input type=\"hidden\" \
                       name=\"playerVersion\" value=\"modern\"/></form></body></html>";
    let pc_js = "var RSCP_CFG = {aiccResultsPage: 'https://ntulearn.example.edu/webapps/\
                 scor-scormengine-BB5dcb73f79ba4c/ProcessAiccRequest.jsp', sessionId: \
                 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee', confId: \
                 '12345678-1234-1234-1234-123456789012'};";
    // Validate the fixtures parse (the timed loop must measure the real
    // path, not an early Err return).
    assert!(crate::scorm::parse_launch_form(launch_html).is_ok());
    assert!(crate::scorm::last_quoted_guid(pc_js).is_some());
    let t0 = Instant::now();
    for _ in 0..200 {
        let _ = std::hint::black_box(crate::scorm::parse_launch_form(std::hint::black_box(launch_html)));
        std::hint::black_box(crate::scorm::last_quoted_guid(std::hint::black_box(pc_js)));
    }
    println!("  parse chain            : {:>7.1?}/iter", t0.elapsed() / 200);

    let n = quiz_question_count();
    println!(
        "\n[quiz] quiz_save_answers end-to-end, {n} answers, cold cache, mock RTT {} ms",
        mock_latency_ms()
    );
    // Even questions resolved by exact id, odd ones by text substring —
    // both resolution paths a real caller uses. Every 4th question is an
    // Essay in the fixture, so it gets text answers.
    let answers: Vec<Value> = (1..=n)
        .map(|i| {
            let question = if i % 2 == 0 {
                json!(format!("_qa{i}_1"))
            } else {
                json!(format!("question {i}: which"))
            };
            let answer = if i % 4 == 0 {
                json!(format!("Essay answer for question {i}, padded to a realistic length."))
            } else {
                json!([(i % 4) as u64])
            };
            json!({"question": question, "answer": answer})
        })
        .collect();
    let save_args = json!({
        "course_id": "_100001_1",
        "attempt_id": "_34000001_1",
        "answers": answers,
        "dry_run": false,
    });
    let mut dts: Vec<Duration> = Vec::new();
    let mut reqs = 0u64;
    for _ in 0..3 {
        let state = build_cold_state().await;
        let before = mock_requests();
        let t0 = Instant::now();
        let out = crate::handlers::dispatch_value(&state, "quiz_save_answers", &save_args)
            .await
            .expect("quiz save run");
        dts.push(t0.elapsed());
        reqs = mock_requests() - before;
        assert_eq!(
            out["saved"].as_u64(),
            Some(n as u64),
            "quiz save lost answers (fixture or fan-out broke)"
        );
    }
    println!(
        "  save {n:<3} answers (median): {:>7.1?}  ({reqs} HTTP reqs: {})",
        dts[1],
        mock_breakdown()
    );

    // ---- 4. Concurrency: sequential vs multi -----------------------------
    println!("\n[concurrency] 4 commands, cold cache each");
    let cmds = [
        "courses",
        "courses --limit 3",
        "announcements --course-ids _100001_1",
        "courses --include-disabled",
    ];
    let invs: Vec<Invocation> = cmds.iter().map(|c| parse_invocation_or_panic(c)).collect();

    // Sequential: separate cold state per command (fresh process equivalent).
    let t0 = Instant::now();
    for inv in &invs {
        let state = build_cold_state().await;
        let _ = cli::run_one(&state, inv).await;
    }
    let seq = t0.elapsed();
    println!("  sequential (4 procs)    : {:>7.1?}", seq);

    // Concurrent multi: one state, JoinSet.
    let state = build_cold_state().await;
    let reqs_before = mock_requests();
    let t0 = Instant::now();
    let mut set = tokio::task::JoinSet::new();
    for inv in &invs {
        let state = state.clone();
        let inv = inv.clone();
        set.spawn(async move { cli::run_one(&state, &inv).await });
    }
    while set.join_next().await.is_some() {}
    let par = t0.elapsed();
    let reqs = mock_requests() - reqs_before;
    println!(
        "  multi (1 proc, joined)  : {:>7.1?}  ({} HTTP reqs: {})",
        par,
        reqs,
        mock_breakdown()
    );
    println!(
        "  speedup                 : {:>6.2}x",
        seq.as_secs_f64() / par.as_secs_f64()
    );

    // ---- 5. Process spawn overhead ---------------------------------------
    let exe = std::env::current_exe().unwrap_or_default();
    let t0 = Instant::now();
    for _ in 0..5 {
        let _ = tokio::process::Command::new(&exe)
            .arg("help")
            .output()
            .await;
    }
    println!(
        "\n[spawn] `help` via subprocess, 5x mean: {:>7.1?}",
        t0.elapsed() / 5
    );

    // ---- 6. Headline metric ----------------------------------------------
    // Agent Efficiency Score: estimated context tokens a 10-turn conversation
    // spends on discovery + one pass of the 4-task suite, CLI vs MCP.
    let mcp_conv = est_tokens(mcp_catalog.len()) * 10 + est_tokens(mcp_total);
    let cli_conv = est_tokens(help.len()) + est_tokens(cli_total);
    println!("\n[headline] Agent Efficiency Score (10-turn conversation, 4-task suite)");
    println!(
        "  MCP  : discovery {} x10 turns + output {} = ~{} tok",
        est_tokens(mcp_catalog.len()),
        est_tokens(mcp_total),
        mcp_conv
    );
    println!(
        "  CLI  : help once + output {} = ~{} tok",
        est_tokens(cli_total),
        cli_conv
    );
    println!(
        "  CLI is {:.1}x more token-efficient",
        mcp_conv as f64 / cli_conv as f64
    );
    let _ = verbose;

    // Cleanup bench caches (best effort).
    let _ = std::fs::remove_dir_all(&cache_root);
    0
}
