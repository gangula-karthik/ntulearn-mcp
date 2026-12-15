# PR: add ntulearn-mcp to punkpeye/awesome-mcp-servers

Suggested title: `Add ntulearn-mcp (NTULearn / Blackboard Learn for students)`

## What

Adds [ntulearn-mcp](https://github.com/gangula-karthik/ntulearn-mcp), an MCP server and CLI for
NTULearn, NTU Singapore's Blackboard Learn instance, to the Education section.

## Entry (exact line, README.md)

Insert alphabetically in `### 🎓 Education` between `FabianIMV/voice-coach-mcp` and
`giacomomaria81/scorm-mcp-server`:

```markdown
- [gangula-karthik/ntulearn-mcp](https://github.com/gangula-karthik/ntulearn-mcp) [![gangula-karthik/ntulearn-mcp MCP server](https://glama.ai/mcp/servers/gangula-karthik/ntulearn-mcp/badges/score.svg)](https://glama.ai/mcp/servers/gangula-karthik/ntulearn-mcp) 🦀 🏠 🍎 🪟 🐧 - NTULearn (NTU Singapore's Blackboard Learn) for students: announcements, due dates, grades and attempts, content trees and file downloads, course messages, rosters, Kaltura lecture transcripts and FeedbackFruits/Peerceptiv peer evaluations, in one Rust binary that also works as a token-efficient CLI.
```

Emoji legend used: 🦀 Rust codebase, 🏠 local service (stdio server you run yourself, like the
other LMS entries in this section), 🍎 🪟 🐧 prebuilt binaries for macOS, Windows and Linux.

## Why this fits

- MCP server for a learning management system (Blackboard Learn), same category as the existing
  canvas-mcp, campus-cli (Blackboard, UPC Peru), brightspace-d2l-mcp and itu-mcp entries.
- stdio server with a public GitHub repo, the list's stated scope.
- MIT/PolyForm source-available license (PolyForm Noncommercial 1.0.0), free for students.

## Notes for maintainers

- The repo adds a `glama.json` (`{"maintainers": ["gangula-karthik"]}`) in the same PR so the
  Glama badge resolves and CI passes.
- No UTM/ref parameters anywhere in the entry.
- Description is factual, one sentence, matching the section's style.

## Checklist

- [x] Entry added to `README.md` Education section, alphabetical position
- [x] Entry format matches existing lines (repo link, Glama badge, emoji legend, one-line description)
- [x] `glama.json` added to the target repo
- [ ] English README only (no translations updated)
