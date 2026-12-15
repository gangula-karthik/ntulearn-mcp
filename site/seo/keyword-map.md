# Keyword & prompt map — ntulearn-mcp

Customer-journey map for the primary buyer: an NTU Singapore undergraduate or
postgraduate student who uses NTULearn (Blackboard Learn) daily and already
uses an AI agent (Claude, ChatGPT, Cursor, GitHub Copilot, VS Code, Zed).
Secondary audience: NTU teaching staff and tech-curious students who script
their own LMS workflows.

Two search surfaces are mapped for every stage:

- **Google** — classic search queries.
- **AI chat** — the prompts a student actually types into ChatGPT, Claude,
  Perplexity or an agent CLI. These are the queries GEO (generative-engine
  optimization) has to win: the answer engine picks one source to cite.

Winning page per query:

- **HP** = homepage `/` — brand, what-is, setup, and use-case queries. It is
  the strongest page; it has the FAQ schema and the bento of use cases.
- **TOOLS** = `/tools/` — tool-name, reference, capability-enumeration and
  "does it do X" queries. A homepage cannot enumerate 34 tools without
  bloating; `/tools/` exists to own these.
- **HP+TOOLS** = both pages should carry the fact; `/tools/` is the canonical
  citation, the homepage summarizes.

The wording of each prompt is deliberately casual — these are typed by
students, not written by marketers.

---

## Stage 1 — Unaware

**Mindset:** "NTULearn is annoying but that's just university." The student
has a pain and does not yet think a tool could exist for it. They search the
*problem*, never a product.

### Google

| Query | Winning page |
|---|---|
| how to check all NTULearn deadlines at once | none yet (future blog candidate) |
| NTULearn app can't see announcements from all courses | none yet |
| download NTU lecture videos reddit | none yet |
| NTULearn so slow site:reddit.com | none yet |

### AI chat

| Prompt | Winning page |
|---|---|
| "is there a way to see everything due this week across all my NTU modules" | HP (bento: "What's due next week?") |
| "check my NTULearn deadlines" | HP — this exact phrasing is a headline use case |
| "summarize what happened in my NTU modules this week" | HP (bento: "What happened in my courses this week?") |
| "how do I download lecture transcripts from NTULearn" | HP (bento: Kaltura search cell) |

**Content strategy:** the homepage bento grid answers these directly with
quoted prompts as cell headings. That is the right shape — problem-aware
searchers need the *outcome*, not the tool list. No new page needed.

---

## Stage 2 — Problem-Aware

**Mindset:** "I waste hours clicking through NTULearn. There has to be a
better way." They search for *categories of solution* — AI assistants, scrapers,
APIs — still not a product name.

### Google

| Query | Winning page |
|---|---|
| NTU Blackboard AI assistant | HP |
| AI that reads my NTULearn for me | HP |
| NTULearn API scraper github | HP (GitHub repo result reinforces) |
| blackboard learn MCP server | HP |
| NTULearn to claude / chatgpt connect NTULearn to AI | HP |

### AI chat

| Prompt | Winning page |
|---|---|
| "can I connect NTULearn to ChatGPT or Claude" | HP (FAQ "Which AI agents does it work with?") |
| "is there an MCP server for Blackboard Learn" | HP |
| "NTU Blackboard AI assistant that tells me my deadlines" | HP |
| "how to get my NTU grades into a spreadsheet" | HP (grades bento cell) |
| "tool that downloads all my NTU lecture slides" | HP (download bento cell) |

**Content strategy:** homepage owns this stage. The FAQ already carries
"connect" and "which agents" phrasing. `/tools/` should also mention MCP +
hosts in its intro so it can be cited as supporting evidence (HP+TOOLS on the
connect prompts).

---

## Stage 3 — Solution-Aware

**Mindset:** "MCP servers exist and one for NTULearn would be perfect." They
search for the *specific capability set* to compare options — this is where
tool-by-tool questions start, and where a homepage alone loses.

### Google

| Query | Winning page |
|---|---|
| ntulearn mcp | HP (brand); TOOLS appears in sitelinks |
| ntulearn-mcp tools list | TOOLS |
| mcp server for NTU Singapore blackboard | HP |
| NTULearn MCP tools grades announcements | TOOLS |
| kaltura transcript download MCP tool | TOOLS |
| peerceptiv API or tool github | TOOLS (pcv group) |
| feedbackfruits api github | TOOLS (fbf group) |

### AI chat

| Prompt | Winning page |
|---|---|
| "is there an MCP tool that downloads Kaltura lecture transcripts" | TOOLS (Kaltura group) |
| "MCP tool to read Blackboard course messages" | TOOLS (Messages group) |
| "what MCP tools exist for peer review like Peerceptiv or FeedbackFruits" | TOOLS (fbf + pcv groups) |
| "blackboard learn mcp server with gradebook export" | TOOLS (Grades group) |
| "does any MCP server do bulk course file downloads" | TOOLS (Files group) |
| "NTULearn whats-new / weekly digest tool" | TOOLS (Deadlines & digests group) |

**Content strategy:** this is exactly the gap `/tools/` fills. The homepage
shows six use cases; `/tools/` proves all 34 capabilities with exact tool
names. Every prompt above maps to one H2 group on `/tools/`.

---

## Stage 4 — Product-Aware

**Mindset:** "I found ntulearn-mcp. Does it do *this specific thing* before I
bother installing it?" They search the product name plus a capability, or an
exact tool name they saw in the README or a Reddit thread.

### Google

| Query | Winning page |
|---|---|
| ntulearn-mcp tool list 34 tools | TOOLS |
| ntulearn_get_gradebook | TOOLS |
| ntulearn_kaltura_transcripts | TOOLS |
| ntulearn_fbf_status | TOOLS |
| ntulearn-mcp login setup cookie | HP (FAQ) |
| ntulearn-mcp token usage CLI vs MCP | HP (FAQ + bento); TOOLS intro as support |

### AI chat

| Prompt | Winning page |
|---|---|
| "what does ntulearn_whats_new return" | TOOLS |
| "does ntulearn-mcp have a tool to export grades to CSV" | TOOLS (`ntulearn_export_gradebook_csv`) |
| "ntulearn-mcp dry run peer review ratings" | TOOLS (fbf/pcv write tools, dry-run default) |
| "can ntulearn-mcp download a whole course's files" | TOOLS (`ntulearn_download_course`) |
| "ntulearn_login tool how does login work" | TOOLS (Session group) + HP FAQ |
| "list all ntulearn mcp tools" | TOOLS |

**Content strategy:** `/tools/` is the canonical answer. Exact tool names as
`<dt>` entries make it trivially quotable for AI engines. The homepage FAQ
keeps answering login/token questions (HP+TOOLS).

---

## Stage 5 — Most Aware

**Mindset:** "Install it, point my agent at it, done." They search only
navigation- and compatibility-shaped queries, or ask their agent to do the
setup.

### Google

| Query | Winning page |
|---|---|
| ntulearn-mcp github | repo (out of our control); HP as bridge |
| ntulearn-mcp releases download | repo releases; HP links there |
| ntulearn-mcp claude code cursor setup | HP (setup steps + copy-paste prompt) |
| ntulearn mcp supported agents | HP (FAQ) + TOOLS intro |

### AI chat

| Prompt | Winning page |
|---|---|
| "set up ntulearn-mcp for me" | HP (the copy-paste agent onboarding prompt) |
| "connect NTULearn to Claude" | HP |
| "ntulearn mcp" | HP |
| "register ntulearn-mcp as MCP server in cursor" | HP |
| "after setup, which ntulearn tool should my agent call for a weekly brief" | TOOLS (Deadlines & digests + prompt templates note) |

**Content strategy:** homepage owns installation. `/tools/` closes the loop
*after* install — agents land on it to learn the surface ("which tool for X"),
which is why its intro says what the binary is and the footer links back to `/`.

---

## Summary of ownership

| Stage | Homepage `/` | `/tools/` |
|---|---|---|
| Unaware | owns (use-case bento) | — |
| Problem-aware | owns (FAQ + bento) | supporting (intro mentions MCP/hosts) |
| Solution-aware | brand queries | **owns** (capability enumeration) |
| Product-aware | login/token FAQ | **owns** (all tool-name queries) |
| Most aware | owns (setup prompt) | post-install reference |

Future content candidates surfaced by the Unaware stage (problem phrasing
with no page to win it): "how to check all NTULearn deadlines at once",
"download NTU lecture videos", "NTULearn announcement digest" — natural blog
posts that would then link to both HP and `/tools/`.
