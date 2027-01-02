---
name: logica-delegate
description: How an orchestrating session briefs worker agents on Logica - brief template, standing rules, worktree isolation, limits and report format. Use when about to spawn subagents or split a task between agents.
---

# Briefing worker agents

Agents in `.claude/agents/` already carry the repository rules (`logica-worker`, `logica-architect`,
`logica-investigator`, `logica-verifier`, `logica-bench`, `logica-ui`, `logica-docs`), so a brief
can be short. Use a general agent only for something none of them covers.

## Limits

- **At most ten agents at once.** That is a ceiling, not a target: only independent work runs in
  parallel, dependent work in turn.
- **Isolation:** every agent that edits files runs with `isolation: "worktree"`, never in the main
  checkout. Agents never touch `.claude/worktrees/` of others.
- **Model:** Sonnet by default; Opus only for hard design work (`logica-architect`, a store or
  format redesign, a gateware timing problem).
- **One agent on the analyser at a time**, only `logica-bench`, never while a hardware soak runs.
- Build with `-j 4` (`cargo build -j 4`, `cargo test -j 4`), or with `-j 2` when more than three
  agents run: they share one Mac (10 cores, 16 GB). **At the end the agent deletes its own
  worktree's `target` folder** (`rm -rf target` inside its worktree, never anywhere else).
- **Build server:** a full Rust check before a push and the checks of the window can run there in the
  cases `logica-verify` names ("On this Mac or on the build server"); builds after an edit stay here.
  One full check at a time: it takes all 8 cores that runs get, and FPGA builds go first.

## Brief template

```
Goal: <one sentence: what is true when you are done>
Issue / branch: <#n, branch name per CONTRIBUTING.md> (or: read-only, change nothing)
Start from: <files and docs to read first, with paths; what is ruled out already>
Scope: <what to change; what NOT to touch>
Done when: <checks that must pass; tests that must exist>
Standing rules: read CLAUDE.md first. Never push to main, force-push, delete a remote branch or
  tag. Header at most 72 characters, measured. Noreply git identity. CHANGELOG entry or
  no-changelog. No vendor material, no FNIRSI captures, no bitstreams. Never touch USB devices,
  bootloader or PWM outputs unless this brief says so. Server builds and simulations go into the
  pds-build project felix-homelab/logica, nothing into felix-homelab/logica-ci.
Limits: -j 4 (-j 2 when more than three agents run); delete target at the end; do not wait on
  CI, watch it in the background.
Report: at most 150 words: what changed (file paths), what was verified by tests / by eye / could
  not run, the PR number, anything left open.
```

## After they report

Reports are claims, not proof. For a PR, run `logica-verify` (or the `logica-verifier` agent) on the
branch before merging. Check that the agent's summary matches the diff (`git diff --stat`). Merge
only through `logica-pr` rules. Hand the maintainer a short overview: what merged, what is open,
what needs hardware or a decision.
