# Proof knowledge base — ntulearn-mcp

Atomic fact cards for every number and claim the site makes. Source of truth:
`README.md` at the repo root (commit as of 2026-12-15), plus verified repo
state. Future content (blog posts, comparisons, changelogs) must cite these
cards, not invent numbers. When the README changes, update the card here first,
then propagate to the pages listed in **Cite on**.

Format per card: ID · fact · exact source wording where quoted · where it comes
from · pages that may use it.

---

## Card P-01 — Tool count

- **Fact:** ntulearn-mcp registers **34 MCP tools**, plus **2 prompt
  templates** (`ntulearn-weekly-brief`, `ntulearn-assignment-triage`) and
  **1 course resource URI** (`ntulearn://courses/{course_id}`).
- **Source:** README, "MCP tools (34)" section and closing paragraph.
- **Verification:** 34 `ntulearn_*` tool names in the README table; 33 defined
  under `rust/crates/ntulearn-mcp/src/registry/` + `ntulearn_login`.
- **Cite on:** homepage (prose + FAQ), `/tools/` (H1 and intro).

## Card P-02 — Token math (CLI vs MCP)

- **Fact:** MCP hosts inject every tool's schema into context every turn —
  **about 8.8k tokens for 34 tools**. The same binary as a CLI prints compact
  output in **a few hundred tokens**: `courses` for 6 courses ≈ **100 tokens**
  vs ≈ **450** as an MCP tool result. Measured by the built-in `selfbench`:
  discovery **11.3x** cheaper, task output **4.5x** cheaper, a 10-turn
  conversation **~65x cheaper** (marketed as "about 64x fewer tokens").
- **Source:** README, "Why the CLI: about 64x fewer tokens".
- **Cite on:** homepage (bento token cell + FAQ), `/tools/` intro may
  reference the CLI note.

## Card P-03 — Latency / concurrency

- **Fact:** HTTP fan-out is concurrent — **48 requests in flight**,
  singleflight-deduped, SQLite-cached. `whats_new` across 6 courses takes
  **60 ms instead of 703 ms**; a **403-node** content tree walks in
  **0.13 s instead of 2.3 s**.
- **Source:** README, "Why the CLI" (final paragraph). Default concurrency 48
  confirmed in the configuration table (`NTULEARN_HTTP_CONCURRENCY`).
- **Cite on:** blog/perf posts; do **not** clutter the homepage or `/tools/`.

## Card P-04 — Login flow

- **Fact:** `ntulearn-mcp setup` opens NTULearn in a dedicated browser window,
  waits for the login, validates live, saves the session — "no copy-paste, no
  devtools". The `BbRouter` session cookie is resolved in order:
  `NTULEARN_COOKIE` env var → config file → Firefox `cookies.sqlite`
  (read-only). **No keychain access, ever.** NTULearn cookies (~3 h) renew via
  headless re-login through the saved NTU SSO session; if SSO ended, a login
  window opens by itself. No Chromium browser → one-time paste fallback. No
  terminal → agent calls the `ntulearn_login` tool.
- **Source:** README, "Quick start", "Authentication".
- **Cite on:** homepage FAQ, `/tools/` Session group.

## Card P-05 — License & price

- **Fact:** Free for personal, educational and other **noncommercial** use
  under the **PolyForm Noncommercial License 1.0.0**. Unofficial — not
  affiliated with NTU Singapore, Anthropic Inc., or Blackboard Learn.
- **Source:** README, "Disclaimer" + LICENSE; homepage FAQ repeats it.
- **Cite on:** homepage FAQ + footer, `/tools/` footer.

## Card P-06 — Supported hosts

- **Fact:** Works with any MCP host: **Claude Desktop, Claude Code, ChatGPT,
  Cursor, GitHub Copilot, VS Code, Zed, Cline**, and any LLM agent; the same
  binary doubles as a CLI.
- **Source:** README intro + "What you can do with it"; homepage FAQ.
- **Cite on:** homepage (logo row + FAQ), `/tools/` intro.

## Card P-07 — Distribution & build

- **Fact:** One small self-contained **Rust binary** — no Python, no pip, no
  virtualenv. Release binary ≈ **5.7 MB**, ~**64 s** cold build, **213 unit
  tests**. Prebuilt macOS/Linux/Windows binaries with minisign-verified
  checksums on GitHub Releases; new releases auto-install by default.
- **Source:** README, "Development", "Updates", homepage FAQ.
- **Cite on:** homepage steps, blog posts, changelog.

## Card P-08 — LTI integrations

- **Fact:** Kaltura, FeedbackFruits and Peerceptiv are invisible to the plain
  Blackboard REST API — ntulearn-mcp launches each provider's **LTI 1.3**
  chain with the existing session and talks to the provider's API directly.
  Kaltura: captions as `.vtt` + `.txt` with word counts; MP4 download from the
  open CDN (a 540p lecture ≈ **150 MB**, originals to **1.7 GB**). fbf/pcv:
  status, deadlines, reviews given (received 403s / "not yet released" until
  the instructor publishes). All write tools default to `dry_run=true`.
- **Source:** README, "LTI integrations: Kaltura, FeedbackFruits, Peerceptiv"
  + tool table.
- **Cite on:** `/tools/` (Kaltura, fbf, pcv groups), blog posts.

## Card P-09 — Output formats

- **Fact:** Read-only tools default to the token-optimized **TOON** format
  (Token-Oriented Object Notation, 40% smaller than pretty JSON, MCP default
  since v0.7.2); every MCP tool also accepts `response_format='json'` or
  `'markdown'`. CLI flags: `--fields`, `--limit`, `--offset`, `--max-chars`,
  `--full`, `--json`, `--md`, `--toon`; every MCP tool argument works as a
  kebab-case flag.
- **Source:** README, tool-table closing note + "CLI reference".
- **Cite on:** `/tools/` footnote, developer blog posts.

## Card P-10 — Identity & URLs

- **Fact:** ntulearn-mcp is an MCP server and agent-first CLI for
  **NTULearn**, Nanyang Technological University's Blackboard Learn instance
  (default base URL `https://ntulearn.ntu.edu.sg`, configurable via
  `NTULEARN_BASE_URL`). Website <https://ntulearn.krtk.app>; repo
  <https://github.com/gangula-karthik/ntulearn-mcp>; author Karthik Gangula.
- **Source:** README title/intro + configuration table.
- **Cite on:** every page's head/footer/schema.

## Card P-11 — Aggregation default

- **Fact:** "Most tools aggregate across all your enrolled courses by default
  — you rarely pass course IDs." `ntulearn_list_courses` is the entry point
  for course IDs.
- **Source:** README, "MCP tools (34)" intro.
- **Cite on:** `/tools/` intro, homepage prose.

## Card P-12 — Privacy boundary

- **Fact:** "Your cookie stays local and is sent only to
  ntulearn.ntu.edu.sg — never share it." The capture browser runs with a
  mock keychain and never the real browser profile. Driving the LMS with your
  session cookie may be inconsistent with NTU's acceptable use policy; use at
  your own risk; don't run it for someone else.
- **Source:** README, "Authentication" + "Disclaimer".
- **Cite on:** homepage prose, `/tools/` footnote if space allows.
