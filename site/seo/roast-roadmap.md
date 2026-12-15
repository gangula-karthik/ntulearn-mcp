# SEO Roast Roadmap: ntulearn.krtk.app (2026-12-15)

**Verdict:** Nothing is broken. Almost nothing exists. Your robots.txt is exemplary and your one
page is invisible, because a one-URL site with zero backlinks cannot rank for anything except its
own brand name, and even that only once someone links to you.

Checked live today with curl: robots.txt, sitemap.xml, llms.txt, og-image, 404 behavior, rendered
HTML, JSON-LD. Ordered by expected impact.

## Tier: FATAL (blocks any ranking at all)

### 1. The site is one thin page trying to carry the whole keyword surface

You have exactly one indexable URL. The queries that would bring users are long-tail and
transactional: "NTULearn MCP", "NTU Blackboard AI", "check NTU grades with Claude", "NTU lecture
transcript download", "what MCP server for NTULearn". One page cannot hold 6+ distinct intents,
and Google will not rank a single 2k-word page against dedicated ones.

**Fix:** ship `/tools/` - one page per tool or per capability cluster (34 tools collapse into
maybe 10-15 pages: grades, deadlines, files, transcripts, messages, rosters, peer reviews,
login). Each page targets one search intent with real example prompts. The README's tool table is
the content source. This is the single highest-leverage content move and it is already planned.

### 2. Production is stale: live llms.txt contradicts the site and misstates the license

The deployed `https://ntulearn.krtk.app/llms.txt` says **"21 MCP tools"** and **"License: MIT"**.
The homepage and README say 34 tools, and the license is PolyForm Noncommercial. That is not a
wording nit: the file LLMs and agents read first states the wrong license and the wrong product.
Contradictory counts are exactly what makes both Google and LLMs distrust every other number on
the site. The repo's `site/public/llms.txt` is already correct (34 tools, PolyForm) - the
deployment is simply behind the repo.

Also stale: `sitemap.xml` carries `lastmod 2025-09-17`, 15 months old, with `changefreq monthly`
on a page that changed. Google reads a neglected sitemap as a neglected site.

**Fix:** deploy the current repo state today. After that, make the tool count a constant both the
page and llms.txt render from, so they cannot drift again. Refresh `lastmod` on every content
change.

## Tier: REVENUE (indexes, but cannot rank or convert)

### 3. Zero off-page existence (DR 0, no referring domains likely)

A brand-new subdomain with no links. Every directory in `site/seo/submissions/submission-manifest.json`
exists to fix this. MCP registries are unusually good free links because they are exactly where
your audience browses.

**Fix (ordered):** (a) awesome-mcp-servers PR, (b) Official MCP Registry publish, (c) Show HN +
r/mcp + r/ntu launch. Details below under "3 highest-leverage off-page moves".

### 4. og-image is stale

Every directory listing, Discord message, HN comment and share will render `/og-image.png` as the
product's face (it serves fine, 200, 62KB). If it predates the current dither design and the
34-tool reality, you launch with a mismatched ad. Regenerate it from the current design tokens
(charcoal #262624 + terracotta) before any submission wave - this is the asset wave 1 consumes.

### 5. No internal linking structure (blocked on /tools/)

With one page there is nothing to interlink - fine. The moment `/tools/` lands: every tool page
needs a contextual link from the homepage bento cards (each card names a tool - link it), and
cross-links between related tools (grades -> attempts -> CSV export). Nav-only links are not
enough; aim for 3+ in-body links per tool page. Without this, 34 new pages launch as orphans.

## Tier: COMPOUNDING (do while the above ships)

### 6. Built-in product backlink loop

The CLI's output is pasted into forums, issues and READMEs by users. `ntulearn-mcp help` and
`version` should print a plain attribution line - `ntulearn-mcp v0.8.0 - https://ntulearn.krtk.app` -
so every paste becomes a passive brand mention. Costs one line of code, compounds forever.

### 7. The 3 highest-leverage off-page moves

1. **awesome-mcp-servers PR** (draft ready: `submissions/awesome-mcp-servers-pr.md`). The
   canonical list for MCP servers; a merged line gives a dofollow GitHub link, Glama sync, and
   steady discovery by exactly the people searching for MCP servers. Prerequisite: `glama.json`
   in the repo root.
2. **Official MCP Registry publish** (`server.json` + `mcp-publisher`; manifest content ready in
   `submissions/mcp-manifest.json`). One publish auto-syncs the GitHub MCP Registry, Glama,
   mcp.directory and PulseMCP - four to five listings from one action.
3. **Show HN + r/mcp + r/ntu in the same week.** The differentiated story is the 64x token
   comparison and "search every lecture for 'carbon tax'" - not "another MCP server". r/ntu and
   NTU Telegram/Discord groups are where the actual users are; they search "NTULearn AI", not
   "MCP server". Time it after /tools/ pages exist so the landing converts.

## What is fine (leave alone)

- `robots.txt`: default-allow, AI crawlers (GPTBot, ClaudeBot, PerplexityBot) explicitly welcome,
  sitemap referenced. Textbook.
- Unknown URLs return a real 404, not a soft 200.
- Canonical, og/twitter tags, FAQPage + SoftwareApplication JSON-LD, SSR content in HTML - all
  present and correct.
- Title and meta description are specific and honest.

## Fluff (ignore until everything above ships)

- `<meta name="keywords">` is dead weight (harmless, but delete someday).
- FAQ answers could each link to their future /tools/ page once it exists.
