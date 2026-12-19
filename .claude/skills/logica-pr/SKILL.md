---
name: logica-pr
description: The whole change flow for Logica, from issue and branch to a merged pull request. Use when asked to make a change, open a PR, commit, push, watch CI or merge.
---

# Change flow: issue, branch, commit, PR, CI, merge

Rules are in `CONTRIBUTING.md` and `RELEASING.md`; this is the order to follow.

1. **Issue.** `feature/` and `bugfix/` branches need a GitHub issue first (`gh issue create`,
   labels `type:`, `area:`). `improvement/<desc>` (no behaviour change) needs none.
2. **Branch** from current `main`, never on `main`: `feature/<issue>-<desc>`, `bugfix/<issue>-<desc>`,
   `improvement/<desc>`. Lowercase, digits, `-`, `.`; at most 60 characters in all. Check with
   `bash .github/scripts/check-branch-name.sh <branch>`. `tmp/` branches are never merged.
3. **Change.** One logical change; production code should stay under 400 changed lines
   (`.github/scripts/check-size.sh`). Update the docs the change touches and, if it moves a line,
   `docs/progress.md`, in the same PR.
4. **Checks of what you changed**, before the first push (see `logica-verify` for the full list):
   Rust `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
   `cargo test`; TypeScript `npm run build`, `npm run lint`, `npm test`.
5. **Identity check, before the first commit.** Run `git config user.name; git config user.email`.
   The email must be the repository's GitHub noreply address (ends in `@users.noreply.github.com`).
   If it is the global work address, set the repo-local identity first (`git config user.email ...`
   with the noreply address from `git log -1 --format=%ae main`). Never put a real name or work
   email into a commit, a file or a PR.
6. **Header** `<type>(<scope>)!: <subject>`: types `feat fix perf refactor docs test build ci chore
   revert`; scopes `core protocols formats device engine mcp node cli dla vla firmware gateware
   desktop ui api ops adr deps release`; lowercase subject, no period. **Measure before
   committing**: `printf '%s' "<header>" | wc -c` must print 72 or less. Verify with
   `bash .github/scripts/check-pr-title.sh "<header>"`. The body says why. Substantial AI-written
   content carries a `Co-Authored-By:` footer for the assistant. Every commit must build; fold
   fix-ups in before merging (CI refuses `fixup!`).
7. **CHANGELOG.** Add a user-facing entry under `## [Unreleased]` (present tense, ends with the PR
   number), or give the PR the `no-changelog` label. A breaking change to `.lacap`, the command API
   and MCP, or the CLI gets `!`, a `BREAKING CHANGE:` footer and a `**Breaking:**` entry.
8. **Push and open the PR** (`git push -u origin <branch>`, `gh pr create`), body from
   `.github/pull_request_template.md`: what and why, `Closes #n`, how tested, not verified, breaking
   changes. End the description with the assistant attribution line.
9. **Watch CI in the background** (`gh pr checks --watch` with `run_in_background`; CI takes about
   7 minutes). Never end a turn to wait: start the next piece of work. A failure CI finds is fixed
   by a further commit that builds; until v1.0.0 that is allowed. Bring the branch up to date by
   merging `main` into it.
10. **Merge** with a merge commit when CI is green and the branch is up to date:
    `gh pr merge <n> --merge`. Never squash or rebase merge.

## Never

- Push to `main`; rewrite `main`, `release/*` or a tag; force-push; delete a remote branch.
- Create tags or bump the version (`node scripts/set-version.mjs` only in a `chore(release)` PR by
  the maintainer).
- Commit FNIRSI example captures (`I2C.demo`, `SPI.demo`, `UART.demo`), vendor firmware,
  bitstreams, dumps or disassembly, or `.claude/settings.local.json`.
- A PR that adds or renames a CI job also updates `.github/repo-settings.mjs`.
