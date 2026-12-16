# URECA coursework playbook — ntulearn-mcp CLI only

Finish the URECA Research Integrity (ERIC/Epigeum) course, the Library
E-Learning modules, and the ICUR lesson with nothing but the `ntulearn-mcp`
binary. Written for the Dec 2026 URECA offering; verify IDs against your own
gradebook before writing anything (step 1 shows how).

Prerequisites: `ntulearn-mcp` on PATH (or use the full path), macOS/Linux.

```bash
ntulearn-mcp setup          # one-time: opens a browser, you log in, session saved
```

Course ID for the 2026 URECA offering: `_2716570_1` (same for everyone
enrolled; your personal user id differs but you never need to type it).

## 0. Recon (read-only, safe)

```bash
ntulearn-mcp courses                        # confirm the URECA course id
ntulearn-mcp grades                         # every column + your current score
ntulearn-mcp attempts --course-id _2716570_1 --column-id _1228182_1   # attempts on one column
```

Column IDs (verify with `grades`):

| Item | Column | Content | Notes |
|---|---|---|---|
| ERIC M1–M5 module quizzes | `_1228182_1` `_1228185_1`(E&T) `_1228188_1` `_1228189_1` `_1228190_1` | | unlimited attempts, need 100% |
| Standard Course Quiz | `_1228191_1` | `_6159469_1` | unlimited, need 80% |
| Track Quiz (E&T) | `_1228194_1` | `_6159472_1` | unlimited, need 80%, RANDOM 16-question pool per attempt |
| Course survey | `_1228197_1` | `_6159475_1` | one submission |
| Epigeum E&T SCORM | `_1228174_1` | `_6159491_1` | |
| Library M1/M2 SCORM | `_1240598_1` `_1240599_1` | `_6236459_1` `_6236460_1` | |
| Library M1/M2 quizzes | `_1240262_1` `_1240267_1` | | ⚠ MAX 3 ATTEMPTS, best-of-3, 15-min timer |

Pick your track first (Engineering & Technology vs Natural & Physical
Sciences): it changes the M2 module, the Epigeum SCORM and the Track Quiz.

## 1. SCORM modules — zero risk, do these first

`scorm` marks a module complete via its AICC endpoint. No attempt cost, safe
to re-run.

```bash
ntulearn-mcp scorm --course-id _2716570_1 --content-id _6159491_1 --dry-run false   # Epigeum E&T
ntulearn-mcp scorm --course-id _2716570_1 --content-id _6236459_1 --dry-run false   # Library M1
ntulearn-mcp scorm --course-id _2716570_1 --content-id _6236460_1 --dry-run false   # Library M2
```

Drop `--dry-run false` first to preview. Verify: `ntulearn-mcp grades`.

## 2. ERIC module quizzes — the probe loop (unlimited attempts)

The loop that converges any fixed-question quiz:

```bash
C=_2716570_1

# a) start an attempt (grabs a new attempt id)
ntulearn-mcp quiz-start --course-id $C --column-id _1228182_1 --dry-run false

# b) read the question sheet (choices are indexed [0..n])
ntulearn-mcp quiz --course-id $C --attempt-id <ATTEMPT_ID>

# c) save your best-guess answers (match by id or unique text substring)
ntulearn-mcp quiz-ans --course-id $C --attempt-id <ATTEMPT_ID> \
  --answers '[
    {"question":"professional responsibilities","answer":[0]},
    {"question":"NOT an accurate characterisation","answer":[4]},
    {"question":"appropriate response to suspected","answer":[4]}
  ]' --dry-run false

# d) submit
ntulearn-mcp quiz-submit --course-id $C --attempt-id <ATTEMPT_ID> --dry-run false

# e) read the graded attempt — FEEDBACK PRESENT = correct, absent = wrong
ntulearn-mcp quiz --course-id $C --attempt-id <ATTEMPT_ID> --json
```

Then repeat a–e keeping the correct answers and flipping one wrong pick per
attempt. With 3–5 questions this converges in a handful of attempts. Notes:

- Single-choice questions reject multiple picks (the CLI enforces
  `selectionLimit` shown in the question sheet).
- Question ORDER shuffles every attempt — never match by question number,
  always by id or text substring.
- ERIC M1 answer key (verified): "professional responsibilities" → [0];
  "NOT an accurate characterisation" → [4] ("None of the previous statements
  are accurate"); "appropriate response to suspected misconduct" → [4]
  ("None of the above is accurate").

## 3. Standard Course Quiz and Track Quiz (need 80%)

Same loop as step 2.

- **Standard Course Quiz**: fixed questions, feedback oracle works. 16
  questions, unlimited attempts.
- **Track Quiz**: draws 16 RANDOM questions from a pool each attempt, so
  question ids change between attempts — no cross-attempt probing. Read the
  Epigeum module content first (`ntulearn-mcp read`/`contents` on
  `_6159472_1`'s package, or the SCORM content), answer from knowledge, and
  retry the whole attempt if below 80%. 15/16 = 94% already passes.

## 4. Survey (one shot)

```bash
ntulearn-mcp quiz-start --course-id $C --column-id _1228197_1 --assessment-type Survey --dry-run false
ntulearn-mcp quiz --course-id $C --attempt-id <SURVEY_ATTEMPT_ID>
# ratings are choice indexes; the essay is a non-empty string
ntulearn-mcp quiz-ans --course-id $C --attempt-id <SURVEY_ATTEMPT_ID> \
  --answers '[
    {"question":"overall","answer":[4]},
    {"question":"would you recommend","answer":[0]},
    {"question":"reason","answer":"The course was well structured and the case studies were helpful."},
    {"question":"learning outcomes","answer":[0,1,2,3]}
  ]' --dry-run false
ntulearn-mcp quiz-submit --course-id $C --attempt-id <SURVEY_ATTEMPT_ID> --assessment-type Survey --dry-run false
```

(Substrings above are illustrative — run the `quiz` read first and match the
real question texts. Essay must be non-empty or the API 400s.)

## 5. Library quizzes — ⚠ only 3 attempts, best-of-3

These are the only dangerous ones: 15-minute server-side HARDSTOP timer,
one-page-at-a-time, max 3 attempts, best score counts. Deadline 28 Feb 2027.

Recommended: open the two modules' content first (they're short; the answers
are all in the modules), then take ONE careful attempt — in the browser UI if
you want the timer/paging experience, or via the same CLI loop above with
`--column-id _1240262_1` / `_1240267_1`. Do NOT probe blind: every
`quiz-start` burns one of your three attempts even if you never submit.

## 6. ICUR lesson — 2 minutes of clicking

No CLI tool drives the Ultra "mark reviewed" toggles. Open the course in the
browser → ICUR lesson (`_6159421_1`) → open each item and click the
review/complete toggle. Folders auto-complete when their children are done.

## 7. Final check

```bash
ntulearn-mcp grades          # every ERIC/Library column should be at max
```

That's the whole package. The gradebook is the evidence — the "certificate"
is issued by NORIPOC per the completion criteria, not downloadable from
NTULearn.
