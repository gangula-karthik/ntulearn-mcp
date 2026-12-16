# Ultra quiz/survey + SCORM spec — ntulearn-mcp v0.8.0

Reverse-engineered Dec 2026, live-verified end-to-end against the URECA course
`_2716570_1` (user `_2304180_1`): ERIC module quizzes (Epigeum), the Library
E-Learning quizzes, the course survey, and the Library SCORM modules. The five
tools built on this spec are `quiz_questions`, `quiz_start_attempt`,
`quiz_save_answers`, `quiz_submit_attempt`, `scorm_complete`.

## 1. The internal Ultra attempt API

Blackboard's public REST API is read-only for attempts. The Ultra SPA writes
through an **internal** API under `/learn/api/v1/` (no `public`). All calls:

- carry `Cookie: BbRouter={value}`
- carry `X-Blackboard-XSRF: {guid}` — the GUID in the cookie value's `xsrf:`
  segment (`BbRouter` = `expires:…,enckey:…,id:…,…,xsrf:GUID`); the header
  value is the bare GUID, no prefix
- send/expect `Content-Type: application/json`

### Endpoints

```
POST  /learn/api/v1/courses/{c}/gradebook/columns/{col}/attempts
PATCH /learn/api/v1/courses/{c}/gradebook/attempts/{id}
PATCH /learn/api/v1/courses/{c}/gradebook/attempts/{id}/assessment/answers/{questionAttemptId}
GET   /learn/api/v1/courses/{c}/gradebook/attempts/{id}?expand=toolAttemptDetail
```

### Stage (the "Start" button)

`POST` body — `scoreProviderHandle` and the `toolAttemptDetail` key switch
between Test and Survey:

```json
{"stagedAttemptGrades": [],
 "scoreProviderHandle": {"handle": "resource/x-bb-assessment"},
 "status": "IN_PROGRESS",
 "toolAttemptDetail": {"resource/x-bb-assessment": {"type": "Test"}}}
```

Surveys use `resource/x-bb-assessment-survey` / `"type": "Survey"`.

⚠ **Creating an attempt consumes one of the allowed attempts** on
attempt-limited quizzes (the Library quizzes: 3 max, best-of-3), even if it is
never answered. Never pre-create speculatively; `quiz_start_attempt` therefore
defaults to `dry_run=true`.

### Read questions

`GET …/attempts/{id}?expand=toolAttemptDetail`. The provider detail object
holds `questionAttempts[]`, one per question (plus a `presentation` pseudo
question carrying the instructions — skip it). Each has:

- `id` — the **questionAttemptId** (PATCH target), distinct from `questionId`
- `questionType` — `multipleanswer` (covers MC and MA), `eitherOr`, `essay`, …
- `givenAnswer` — bool array aligned to `question.answers[]` for MC/MA; plain
  bool for eitherOr; string for essay
- `automatedFeedback` — present **only when the answer was correct**; this is
  the grading oracle for no-feedback-visible quizzes
- `question` — the full question record; `answerSelectionLimit` (1 for
  single-choice) and `singleCorrectAnswer` matter, and `answers[].position`
  does NOT necessarily match array order — the bool array indexes the ARRAY

The visible question order (`visibleQuestionNumber`) **shuffles per attempt**;
match questions by `questionId` or text, never by number.

### Save one answer

`PATCH …/assessment/answers/{questionAttemptId}` with the SPA's payload — the
question record must be echoed back verbatim:

```json
{"questionType": "multipleanswer",
 "givenAnswer": [true, false, false, false, false],
 "question": {…full question object from the attempt…}}
```

Server-side validation observed: answer count > `answerSelectionLimit` → 400
"The number of selected answers exceeds the answer selection limit."; empty
essay string → 400 "Cannot coerce empty String".

### Submit

`PATCH …/attempts/{id}?autoSubmitted=false&expand=attemptReceipt.lateSubmission`
with the same `toolAttemptDetail` shape, `"status": "NEEDS_GRADING"`,
`"studentSubmission": null`. Auto-graded tests return `displayGrade` and a
`attemptReceipt` (with `lateSubmission` false/true) immediately.

## 2. SCORM/AICC completion (Rustici engine)

Library-style e-learning modules are SCORM packages served by a Rustici engine
deployment at `{BASE}/webapps/scor-scormengine-BB5dcb73f79ba4c` (hash is
deployment-specific — the `engine_path` arg overrides). The gradebook column
follows AICC tracking, so completion is one PutParam away:

1. `GET {engine}/delivery?action=launchPackage&content_id={cid}&course_id={c}`
   → HTML with `<form id="launchForm">` (action + hidden inputs; `&amp;`
   entities post verbatim — they work).
2. `POST` the fields to `{engine}/{action}` → lands on
   `defaultui/player/modern.html?{query}`.
3. `GET {engine}/PlayerConfiguration.jsp?{query minus playerConfUrl, plus
   player=modern}` → JS config. `RSCP_CFG.aiccResultsPage` is the full
   `ProcessAiccRequest.jsp` URL; the **last quoted GUID** in the file is the
   AICC session id (verified via GetParam). Session ids persist per
   registration.
4. `POST` urlencoded to the aicc URL:
   - read: `command=GetParam&version=4.0&session_id={sid}`
   - write: `command=PutParam&version=4.0&session_id={sid}&aicc_data=[Core]\nLesson_Status=C\nScore=100\nTime=00:25:00\n[Core_Lesson]\n`

`error=0` in the PutParam reply means accepted; the gradebook column updates
within seconds.

## 3. Strategy notes (what the tools encode)

- **Feedback oracle**: submit, then re-read the attempt — `automatedFeedback`
  present = correct, absent = wrong. With unlimited attempts this converges
  any fixed-question quiz in ≤ attempts × log(choices).
- **Randomized pools** (the ERIC Track Quiz draws 16 of ~40 per attempt) break
  id-based probing across attempts; probe within one attempt instead, or rely
  on the feedback oracle over repeated attempts.
- **One-page-at-a-time quizzes with no backtracking** (Library quizzes) cannot
  be REST-driven reliably — the UI enforces page order server-side; drive the
  real Ultra UI for those.
- Writes never retry on network error (a create may have been applied
  mid-flight); only 401 gets one silent re-auth retry, since a 401 means the
  request was rejected unprocessed.
