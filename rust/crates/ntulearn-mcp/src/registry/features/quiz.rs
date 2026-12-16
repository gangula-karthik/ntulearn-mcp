use crate::handlers;
use crate::mcp::Tool;
use crate::mcp::ToolAnnotations;
use crate::registry::cli_spec::{b, e, i, s, CmdSpec};
use crate::registry::tool;
use crate::registry::ToolDef;
use serde_json::json;

// ---------------------------------------------------------------------
// MCP schemas
// ---------------------------------------------------------------------

fn mcp_quiz_questions() -> Tool {
    Tool::new(
            r####"ntulearn_quiz_questions"####.to_string(),
            r####"Read one quiz/survey attempt's questions with a compact sheet: question text, points, answer choices (plain text in index order — the array position is the choice index you pass back to ntulearn_quiz_save_answers), your current givenAnswer, and automatedFeedback once graded. Works on staged (IN_PROGRESS) and completed attempts. Get the attempt_id from ntulearn_get_gradebook_attempts (or the response of ntulearn_quiz_start_attempt). raw=true returns the full expand payload instead. Example: ntulearn_quiz_questions(course_id='_2716570_1', attempt_id='_34233033_1')"####.to_string(),
            json!({"type":"object","properties":{"course_id":{"type":"string","description":"Blackboard course ID (e.g. _12345_1)","minLength":1,"maxLength":200,"pattern":"^[A-Za-z0-9_\\-:]+$"},"attempt_id":{"type":"string","description":"Attempt ID (e.g. _34233033_1). Find attempts with ntulearn_get_gradebook_attempts.","minLength":1,"maxLength":200,"pattern":"^[A-Za-z0-9_\\-:]+$"},"raw":{"type":"boolean","description":"Return the full expand=toolAttemptDetail payload instead of the distilled question sheet (default false).","default":false},"response_format":{"type":"string","description":"Return format: 'toon' (default; token-optimized, ~40% fewer tokens — best for agents), 'json' (structured) or 'markdown' (human-readable).","enum":["toon","json","markdown"],"default":"toon"}},"required":["course_id","attempt_id"],"additionalProperties":false}),
        )
        .with_annotations(ToolAnnotations {
            title: Some(r####"Quiz attempt questions"####.to_string()),
            read_only_hint: Some(true),
            destructive_hint: Some(false),
            idempotent_hint: Some(true),
            open_world_hint: Some(true),
        })
}

fn mcp_quiz_start_attempt() -> Tool {
    Tool::new(
            r####"ntulearn_quiz_start_attempt"####.to_string(),
            r####"Stage (create) a new attempt on a quiz/survey gradebook column — the same thing the Ultra 'Start' button does; the attempt is then answerable with ntulearn_quiz_save_answers. WARNING: on attempt-limited quizzes creating an attempt CONSUMES one allowed attempt even if never answered — check ntulearn_get_gradebook_attempts first and never pre-create speculatively. dry_run=true (default) shows the request; dry_run=false creates the attempt. Example: ntulearn_quiz_start_attempt(course_id='_2716570_1', column_id='_1228182_1', dry_run=false)"####.to_string(),
            json!({"type":"object","properties":{"course_id":{"type":"string","description":"Blackboard course ID (e.g. _12345_1)","minLength":1,"maxLength":200,"pattern":"^[A-Za-z0-9_\\-:]+$"},"column_id":{"type":"string","description":"Gradebook column ID of the quiz/test/survey (e.g. _1228182_1). Find it with ntulearn_get_gradebook.","minLength":1,"maxLength":200,"pattern":"^[A-Za-z0-9_\\-:]+$"},"assessment_type":{"type":"string","description":"'Test' (default) or 'Survey' — controls the provider handle the Ultra SPA sends.","enum":["Test","Survey"],"default":"Test"},"dry_run":{"type":"boolean","description":"Show the create request WITHOUT sending it (default true). Set false to create the attempt.","default":true},"response_format":{"type":"string","description":"Return format: 'toon' (default; token-optimized, ~40% fewer tokens — best for agents), 'json' (structured) or 'markdown' (human-readable).","enum":["toon","json","markdown"],"default":"toon"}},"required":["course_id","column_id"],"additionalProperties":false}),
        )
        .with_annotations(ToolAnnotations {
            title: Some(r####"Start quiz attempt"####.to_string()),
            read_only_hint: Some(false),
            destructive_hint: Some(false),
            idempotent_hint: Some(false),
            open_world_hint: Some(true),
        })
}

fn mcp_quiz_save_answers() -> Tool {
    Tool::new(
            r####"ntulearn_quiz_save_answers"####.to_string(),
            r####"Save answers on a staged (IN_PROGRESS) quiz/survey attempt. answers is a list of {question, answer}: question matches a question attempt by its exact id or a unique case-insensitive substring of its text; answer is choice indexes like [0,2] (multiple choice/answer), a bool (either-or / true-false), or non-empty text (essay). dry_run=true (default) resolves every question and shows each PATCH without sending. Read the question sheet first with ntulearn_quiz_questions. Example: ntulearn_quiz_save_answers(course_id='_2716570_1', attempt_id='_34233033_1', answers=[{'question':'citation database','answer':[2]},{'question':'What did you learn','answer':'The search techniques were useful.'}], dry_run=false)"####.to_string(),
            json!({"type":"object","properties":{"course_id":{"type":"string","description":"Blackboard course ID (e.g. _12345_1)","minLength":1,"maxLength":200,"pattern":"^[A-Za-z0-9_\\-:]+$"},"attempt_id":{"type":"string","description":"Attempt ID of the staged (IN_PROGRESS) attempt — from ntulearn_quiz_start_attempt or ntulearn_get_gradebook_attempts.","minLength":1,"maxLength":200,"pattern":"^[A-Za-z0-9_\\-:]+$"},"answers":{"type":"array","description":"Answers to save, one per question: {question: question-attempt id or unique text substring, answer: [choice indexes] | true/false | \"essay text\"}.","items":{"type":"object","properties":{"question":{"type":"string","description":"Question attempt id (exact) or unique case-insensitive substring of the question text.","minLength":1,"maxLength":2000},"answer":{"description":"Choice indexes as [0,2] (bool array is derived), a bool for either-or/true-false, or non-empty text for essay."}},"required":["question","answer"],"additionalProperties":false},"minItems":1,"maxItems":100},"dry_run":{"type":"boolean","description":"Resolve every question and show each PATCH WITHOUT sending (default true). Set false to save.","default":true},"response_format":{"type":"string","description":"Return format: 'toon' (default; token-optimized, ~40% fewer tokens — best for agents), 'json' (structured) or 'markdown' (human-readable).","enum":["toon","json","markdown"],"default":"toon"}},"required":["course_id","attempt_id","answers"],"additionalProperties":false}),
        )
        .with_annotations(ToolAnnotations {
            title: Some(r####"Save quiz answers"####.to_string()),
            read_only_hint: Some(false),
            destructive_hint: Some(false),
            idempotent_hint: Some(true),
            open_world_hint: Some(true),
        })
}

fn mcp_quiz_submit_attempt() -> Tool {
    Tool::new(
            r####"ntulearn_quiz_submit_attempt"####.to_string(),
            r####"Submit (finish) a staged quiz/survey attempt — hands it to auto-grading and returns the score where auto-graded. Only submits; it does not save answers (use ntulearn_quiz_save_answers first) and cannot be undone. dry_run=true (default) shows the request; dry_run=false submits. Example: ntulearn_quiz_submit_attempt(course_id='_2716570_1', attempt_id='_34233033_1', dry_run=false)"####.to_string(),
            json!({"type":"object","properties":{"course_id":{"type":"string","description":"Blackboard course ID (e.g. _12345_1)","minLength":1,"maxLength":200,"pattern":"^[A-Za-z0-9_\\-:]+$"},"attempt_id":{"type":"string","description":"Attempt ID of the staged (IN_PROGRESS) attempt to submit.","minLength":1,"maxLength":200,"pattern":"^[A-Za-z0-9_\\-:]+$"},"assessment_type":{"type":"string","description":"'Test' (default) or 'Survey' — controls the provider handle the Ultra SPA sends.","enum":["Test","Survey"],"default":"Test"},"dry_run":{"type":"boolean","description":"Show the submit request WITHOUT sending it (default true). Set false to submit.","default":true},"response_format":{"type":"string","description":"Return format: 'toon' (default; token-optimized, ~40% fewer tokens — best for agents), 'json' (structured) or 'markdown' (human-readable).","enum":["toon","json","markdown"],"default":"toon"}},"required":["course_id","attempt_id"],"additionalProperties":false}),
        )
        .with_annotations(ToolAnnotations {
            title: Some(r####"Submit quiz attempt"####.to_string(),
            ),
            read_only_hint: Some(false),
            destructive_hint: Some(true),
            idempotent_hint: Some(false),
            open_world_hint: Some(true),
        })
}

fn mcp_scorm_complete() -> Tool {
    Tool::new(
            r####"ntulearn_scorm_complete"####.to_string(),
            r####"Mark a SCORM (Rustici engine) content item complete through its AICC endpoint — replays the player's PutParam (Lesson_Status + Score), after which the gradebook column updates within seconds. Use for self-paced e-learning modules whose completion is tracked by visiting. dry_run=true (default) runs the launch chain + GetParam (reads), resolves the AICC session and shows the exact PutParam request WITHOUT sending the completion; dry_run=false sends it. Verify the column afterwards with ntulearn_get_gradebook. Example: ntulearn_scorm_complete(course_id='_2716570_1', content_id='_6236459_1', dry_run=false)"####.to_string(),
            json!({"type":"object","properties":{"course_id":{"type":"string","description":"Blackboard course ID (e.g. _12345_1)","minLength":1,"maxLength":200,"pattern":"^[A-Za-z0-9_\\-:]+$"},"content_id":{"type":"string","description":"Content item ID of the SCORM package (e.g. _6236459_1). Find it with ntulearn_get_course_contents.","minLength":1,"maxLength":200,"pattern":"^[A-Za-z0-9_\\-:]+$"},"score":{"type":"integer","description":"Score to record (0-100, default 100).","minimum":0,"maximum":100,"default":100},"lesson_status":{"type":"string","description":"AICC lesson status code: C=complete (default), I=incomplete, P=passed, F=failed.","enum":["C","I","P","F"],"default":"C"},"time":{"type":"string","description":"Time-on-task to record as HH:MM:SS (default '00:25:00').","default":"00:25:00"},"engine_path":{"type":"string","description":"Rustici engine path on the NTULearn host (default 'webapps/scor-scormengine-BB5dcb73f79ba4c'; override only for a different deployment).","default":"webapps/scor-scormengine-BB5dcb73f79ba4c"},"dry_run":{"type":"boolean","description":"Resolve the AICC session and show the PutParam request WITHOUT sending it (default true). Set false to post the completion.","default":true},"response_format":{"type":"string","description":"Return format: 'toon' (default; token-optimized, ~40% fewer tokens — best for agents), 'json' (structured) or 'markdown' (human-readable).","enum":["toon","json","markdown"],"default":"toon"}},"required":["course_id","content_id"],"additionalProperties":false}),
        )
        .with_annotations(ToolAnnotations {
            title: Some(r####"SCORM module completion"####.to_string()),
            read_only_hint: Some(false),
            destructive_hint: Some(false),
            idempotent_hint: Some(true),
            open_world_hint: Some(true),
        })
}

// ---------------------------------------------------------------------
// CLI command specs
// ---------------------------------------------------------------------

const CMD_QUIZ_QUESTIONS: CmdSpec = CmdSpec {
    short: "quiz_questions",
    alias: "quiz",
    summary: "one attempt's questions + current answers",
    args: &[
        s("course_id", true, "course id"),
        s("attempt_id", true, "attempt id"),
        b("raw", "full expand payload (default false)"),
    ],
    list_key: "questions",
    cols: &["number", "type", "points", "text"],
};

const CMD_QUIZ_START_ATTEMPT: CmdSpec = CmdSpec {
    short: "quiz_start_attempt",
    alias: "quiz-start",
    summary: "stage a quiz attempt (dry-run by default)",
    args: &[
        s("course_id", true, "course id"),
        s("column_id", true, "gradebook column id"),
        e(
            "assessment_type",
            &["Test", "Survey"],
            "Test (default) or Survey",
        ),
        b("dry_run", "resolve + show only (default true)"),
    ],
    list_key: "",
    cols: &[],
};

const CMD_QUIZ_SAVE_ANSWERS: CmdSpec = CmdSpec {
    short: "quiz_save_answers",
    alias: "quiz-ans",
    summary: "save answers on a staged attempt (dry-run by default)",
    args: &[
        s("course_id", true, "course id"),
        s("attempt_id", true, "attempt id"),
        // answers is MCP-array shaped; the CLI accepts one JSON string
        s("answers", true, "JSON array [{question, answer}]"),
        b("dry_run", "resolve + show only (default true)"),
    ],
    list_key: "actions",
    cols: &["url"],
};

const CMD_QUIZ_SUBMIT_ATTEMPT: CmdSpec = CmdSpec {
    short: "quiz_submit_attempt",
    alias: "quiz-submit",
    summary: "submit a staged attempt (dry-run by default)",
    args: &[
        s("course_id", true, "course id"),
        s("attempt_id", true, "attempt id"),
        e(
            "assessment_type",
            &["Test", "Survey"],
            "Test (default) or Survey",
        ),
        b("dry_run", "resolve + show only (default true)"),
    ],
    list_key: "",
    cols: &[],
};

const CMD_SCORM_COMPLETE: CmdSpec = CmdSpec {
    short: "scorm_complete",
    alias: "scorm",
    summary: "mark a SCORM module complete via AICC (dry-run default)",
    args: &[
        s("course_id", true, "course id"),
        s("content_id", true, "scorm content id"),
        i("score", "score to record 0-100 (default 100)"),
        e(
            "lesson_status",
            &["C", "I", "P", "F"],
            "AICC status (default C)",
        ),
        s("time", false, "time-on-task HH:MM:SS (default 00:25:00)"),
        s("engine_path", false, "rustici engine path override"),
        b("dry_run", "resolve + show only (default true)"),
    ],
    list_key: "",
    cols: &[],
};

pub fn tools() -> Vec<ToolDef> {
    vec![
        tool! {
            short: "quiz_questions",
            mcp: mcp_quiz_questions(),
            cli: Some(CMD_QUIZ_QUESTIONS),
            markdown: None,
            handler: handlers::h_quiz_questions,
        },
        tool! {
            short: "quiz_start_attempt",
            mcp: mcp_quiz_start_attempt(),
            cli: Some(CMD_QUIZ_START_ATTEMPT),
            markdown: None,
            handler: handlers::h_quiz_start_attempt,
        },
        tool! {
            short: "quiz_save_answers",
            mcp: mcp_quiz_save_answers(),
            cli: Some(CMD_QUIZ_SAVE_ANSWERS),
            markdown: None,
            handler: handlers::h_quiz_save_answers,
        },
        tool! {
            short: "quiz_submit_attempt",
            mcp: mcp_quiz_submit_attempt(),
            cli: Some(CMD_QUIZ_SUBMIT_ATTEMPT),
            markdown: None,
            handler: handlers::h_quiz_submit_attempt,
        },
        tool! {
            short: "scorm_complete",
            mcp: mcp_scorm_complete(),
            cli: Some(CMD_SCORM_COMPLETE),
            markdown: None,
            handler: handlers::h_scorm_complete,
        },
    ]
}
